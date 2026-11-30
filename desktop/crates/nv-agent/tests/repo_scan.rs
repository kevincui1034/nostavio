//! The repository scan against a temporary git repository made here.
#![allow(clippy::unwrap_used)] // test code: helpers fail loudly

use std::path::Path;
use std::process::Command;

use nv_agent::{AgentError, repo_head, scan_repo};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn commit_as(dir: &Path, name: &str, email: &str, date: &str, msg: &str) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "commit.gpgsign=false"])
        .args([
            "-c",
            &format!("user.name={name}"),
            "-c",
            &format!("user.email={email}"),
        ])
        .args(["commit", "-q", "--allow-empty", "-m", msg])
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn make_repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    git(dir, &["init", "-q", "-b", "main"]);
    write(
        dir,
        "README.md",
        "# Ledgerline\nA tiny double-entry ledger.\n",
    );
    write(
        dir,
        "package.json",
        r#"{"name":"ledgerline","dependencies":{"react":"18.3.1"}}"#,
    );
    write(
        dir,
        "Cargo.toml",
        "[package]\nname = \"ledgerline\"\n[dependencies]\ntokio = \"1\"\n",
    );
    write(dir, "src/main.rs", "fn main() {}\n");
    write(dir, "src/lib.rs", "pub fn f() {}\n");
    write(dir, "src/bin/tool.rs", "fn main() {}\n");
    write(dir, "web/app.ts", "export {}\n");
    write(dir, ".github/workflows/ci.yml", "on: push\n");
    write(dir, "node_modules/react/index.js", "module.exports = {}\n");
    write(dir, "target/debug/build.rs", "fn main() {}\n");
    std::fs::write(dir.join("logo.png"), [0x89, b'P', b'N', b'G']).unwrap();
    git(dir, &["add", "-A"]);
    commit_as(
        dir,
        "Jordan Example",
        "jordan@example.invalid",
        "2024-03-01T10:00:00+00:00",
        "Add the ledger core",
    );
    commit_as(
        dir,
        "Sam Other",
        "sam@example.invalid",
        "2024-03-02T10:00:00+00:00",
        "Fix a typo",
    );
    commit_as(
        dir,
        "Jordan Example",
        "jordan@example.invalid",
        "2024-03-03T10:00:00+00:00",
        "Add CSV export",
    );
    d
}

#[test]
fn scans_manifests_extensions_readme_and_own_commits() {
    let d = make_repo();
    let dir = d.path();
    let status_before = git(dir, &["status", "--porcelain"]);
    let scan = scan_repo(dir, "Jordan Example").unwrap();

    assert_eq!(scan.head, repo_head(dir).unwrap());
    assert_eq!(scan.head, git(dir, &["rev-parse", "HEAD"]).trim());
    let subjects: Vec<&str> = scan.commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, vec!["Add CSV export", "Add the ledger core"]);
    assert_eq!(scan.commits[0].at.date_string(), "2024-03-03");

    let paths: Vec<&str> = scan.manifests.iter().map(|m| m.path.as_str()).collect();
    assert!(paths.contains(&"package.json"), "{paths:?}");
    assert!(paths.contains(&"Cargo.toml"));
    assert!(paths.contains(&".github/workflows/ci.yml"));
    assert!(!paths.iter().any(|p| p.contains("node_modules")));
    assert!(scan.manifests.iter().any(|m| m.contents.contains("tokio")));

    assert_eq!(scan.extensions.get("rs"), Some(&3), "{:?}", scan.extensions);
    assert_eq!(scan.extensions.get("ts"), Some(&1));
    assert_eq!(scan.extensions.get("js"), None, "node_modules is skipped");
    assert_eq!(scan.extensions.get("png"), None, "binaries are not counted");
    assert!(scan.readme.contains("double-entry ledger"));

    // Reading never writes into the repository.
    assert_eq!(git(dir, &["status", "--porcelain"]), status_before);
}

#[test]
fn the_author_cannot_inject_options_or_patterns() {
    let d = make_repo();
    let dir = d.path();
    let evil = dir.join("evil.txt");
    let scan = scan_repo(dir, &format!("--output={}", evil.display())).unwrap();
    assert!(scan.commits.is_empty());
    assert!(!evil.exists());
    // Fixed strings: a regular expression matches nothing.
    let scan = scan_repo(dir, "J.*").unwrap();
    assert!(scan.commits.is_empty());
    // The email works as the author too.
    assert_eq!(
        scan_repo(dir, "sam@example.invalid").unwrap().commits.len(),
        1
    );
    assert!(matches!(
        scan_repo(dir, "line\nbreak"),
        Err(AgentError::Repo(_))
    ));
    assert!(matches!(scan_repo(dir, "  "), Err(AgentError::Repo(_))));
}

/// A fictional project folder with no git at all.
fn make_folder() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write(
        dir,
        "README.md",
        "# Moonrise\nPhases of the moon for a fictional almanac.\n",
    );
    write(
        dir,
        "pyproject.toml",
        "[project]\nname = \"moonrise\"\ndependencies = [\"fastapi\"]\n",
    );
    write(dir, "moonrise/app.py", "print('moon')\n");
    write(dir, "moonrise/phase.py", "PHASES = 8\n");
    d
}

#[test]
fn a_folder_without_git_is_scanned_from_its_files() {
    let d = make_folder();
    let dir = d.path();
    // No author is needed (or checked) without history.
    let scan = scan_repo(dir, "").unwrap();
    assert_eq!(scan.head, "");
    assert!(scan.commits.is_empty());
    assert!(scan.readme.contains("Moonrise"));
    assert_eq!(scan.extensions.get("py"), Some(&2));
    assert!(scan.manifests.iter().any(|m| m.path == "pyproject.toml"));
    assert!(scan.has_project_files());
    assert!(
        scan.fingerprint.starts_with("files-"),
        "{}",
        scan.fingerprint
    );
    assert!(
        !dir.join(".git").exists(),
        "nothing is written into the folder"
    );

    // The fingerprint is stable, ignores a source file's contents (the scan never reads them),
    // and moves when a file appears or a manifest or the README changes.
    let again = scan_repo(dir, "").unwrap();
    assert_eq!(again.fingerprint, scan.fingerprint);
    write(dir, "moonrise/phase.py", "PHASES = 9\n");
    assert_eq!(scan_repo(dir, "").unwrap().fingerprint, scan.fingerprint);
    write(dir, "moonrise/tide.py", "pass\n");
    let added = scan_repo(dir, "").unwrap().fingerprint;
    assert_ne!(added, scan.fingerprint);
    write(dir, "README.md", "# Moonrise\nNow with tides.\n");
    assert_ne!(scan_repo(dir, "").unwrap().fingerprint, added);
}

#[test]
fn a_repository_without_commits_is_scanned_from_its_files() {
    let d = make_folder();
    let dir = d.path();
    git(dir, &["init", "-q"]);
    let scan = scan_repo(dir, "").unwrap();
    assert_eq!(scan.head, "");
    assert!(scan.commits.is_empty());
    assert_eq!(scan.extensions.get("py"), Some(&2));
    assert!(
        !scan.extensions.contains_key("sample"),
        ".git is never walked"
    );
}

#[test]
fn an_empty_folder_has_no_project_files() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("photo.png"), [0x89, b'P', b'N', b'G']).unwrap();
    let scan = scan_repo(d.path(), "").unwrap();
    assert!(!scan.has_project_files());
    assert!(matches!(
        scan_repo(&d.path().join("missing"), "Jordan Example"),
        Err(AgentError::Repo(_))
    ));
}

#[test]
fn not_a_repository() {
    let d = tempfile::tempdir().unwrap();
    assert!(matches!(repo_head(d.path()), Err(AgentError::Repo(_))));
    assert!(matches!(
        repo_head(&d.path().join("missing")),
        Err(AgentError::Repo(_))
    ));
    git(d.path(), &["init", "-q"]);
    assert!(
        matches!(repo_head(d.path()), Err(AgentError::Repo(_))),
        "no commits yet"
    );
}
