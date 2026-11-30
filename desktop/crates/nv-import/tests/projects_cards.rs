//! Fact cards of the fictional projects: golden output per project
//! (`desktop/fixtures/import/projects/golden/*.json`; `NV_BLESS=1` rewrites them), the batch
//! `read` builds, git history with this PC's identity, and the safety rules: no file content in
//! any card, secret-looking files never read, credentials stripped from remotes.

#![allow(clippy::unwrap_used)]

mod projects_support;

use std::path::Path;
use std::process::Command;

use nv_core::{EntryKind, ImportSource, ScanRules, Timestamp};
use nv_import::Limits;
use nv_import::projects::{self, GitIdentity, card_skills, read_project, roots};
use projects_support::{EXPECTED, FIXED_MTIME, Profile, fixtures, has_git, rules};
use serde_json::json;

fn golden_of(home: &Path, project: &str) -> serde_json::Value {
    let r = rules(ScanRules::default());
    let mut read = read_project(&home.join(project), &r, None, &Limits::default()).unwrap();
    read.card.folder = None; // a temp path
    json!({
        "name": read.name,
        "summary": read.summary,
        "skills": card_skills(&read.card),
        "card": read.card,
    })
}

#[test]
fn golden_fact_card_per_fixture_project() {
    let p = Profile::new();
    let home = p.home();
    let dir = fixtures().join("golden");
    let bless = std::env::var_os("NV_BLESS").is_some();
    let mut failures = Vec::new();
    for project in EXPECTED {
        let got = golden_of(&home, project);
        let file = dir.join(format!("{}.json", project.rsplit('/').next().unwrap()));
        let text = serde_json::to_string_pretty(&got).unwrap() + "\n";
        if bless {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&file, &text).unwrap();
            continue;
        }
        let want = std::fs::read_to_string(&file)
            .unwrap_or_else(|_| panic!("no golden file {}", file.display()));
        let want: serde_json::Value = serde_json::from_str(&want).unwrap();
        if want != got {
            failures.push(format!("{project}:\n{text}"));
        }
    }
    assert!(
        failures.is_empty(),
        "cards differ:\n{}",
        failures.join("\n")
    );
}

#[test]
fn key_facts_of_a_few_cards() {
    let p = Profile::new();
    let home = p.home();
    let r = rules(ScanRules::default());
    let l = Limits::default();
    let tide = read_project(&home.join("Documents/GitHub/tidewatch"), &r, None, &l).unwrap();
    assert_eq!(tide.name, "Tidewatch");
    assert!(tide.summary.starts_with("A tide-table dashboard"));
    for s in [
        "Next.js",
        "React",
        "Prisma",
        "PostgreSQL",
        "TypeScript",
        "Tailwind",
        "Vitest",
        "Docker",
        "GitHub Actions",
    ] {
        assert!(
            tide.card.stack.contains(&s.to_string()),
            "{s}: {:?}",
            tide.card.stack
        );
    }
    // Minified, lock and secret files are not counted; the languages are the source's.
    assert_eq!(tide.card.languages[0].language, "TypeScript");
    assert_eq!(tide.card.languages[0].files, 4);
    assert!(
        !tide
            .card
            .languages
            .iter()
            .any(|x| x.language == "JavaScript")
    );
    assert_eq!(
        tide.card.remote.as_deref(),
        Some("https://github.com/juno-marsh/tidewatch.git")
    );
    assert_eq!(
        tide.card.first_change,
        Some(Timestamp::from_unix(FIXED_MTIME as i64))
    );
    assert_eq!(tide.card.commits, None);
    // The monorepo is one project; its packages' manifests feed its stack.
    let shoals = read_project(&home.join("code/monorepo-shoals"), &r, None, &l).unwrap();
    for s in [
        "React",
        "Vite",
        "Express",
        "Node.js",
        "PostgreSQL",
        "Turborepo",
        "ESLint",
    ] {
        assert!(shoals.card.stack.contains(&s.to_string()), "{s}");
    }
    assert!(!shoals.card.stack.contains(&"MongoDB".to_string())); // from node_modules
    assert_eq!(
        shoals.card.manifests,
        vec![
            "package.json",
            "packages/api/package.json",
            "packages/web/package.json"
        ]
    );
    // A vendored tree is not read.
    let harbor = read_project(&home.join("source/repos/harbor-cli"), &r, None, &l).unwrap();
    assert!(!harbor.card.stack.contains(&"Gin".to_string()));
    assert!(!harbor.card.stack.contains(&"Stripe".to_string())); // `// indirect`
    assert_eq!(harbor.card.manifests, vec!["go.mod"]);
    // No README: the manifest names the project.
    let ledger = read_project(&home.join("source/repos/ledgerline"), &r, None, &l).unwrap();
    assert_eq!(ledger.name, "Ledgerline");
    assert_eq!(ledger.summary, "A double-entry ledger served over HTTP");
    // No README, no manifest name: the folder name made readable.
    let tally = read_project(&home.join("projects/dotnet-fsharp-tally"), &r, None, &l).unwrap();
    assert_eq!(tally.name, "Dotnet Fsharp Tally");
    // The infra project's remote loses its password.
    let reef = read_project(&home.join("code/infra-reef"), &r, None, &l).unwrap();
    assert_eq!(
        reef.card.remote.as_deref(),
        Some("ssh://git.example.org/reef/infra.git")
    );
    for s in ["Terraform", "Kubernetes", "Helm"] {
        assert!(reef.card.stack.contains(&s.to_string()), "{s}");
    }
}

#[test]
fn the_batch_lists_every_project_with_its_skills() {
    let p = Profile::new();
    let home = p.home();
    let r = rules(ScanRules::default());
    let batch = projects::read(&roots(&home, &r.scan), &r, None, &Limits::default()).unwrap();
    assert_eq!(batch.source, ImportSource::Projects);
    assert_eq!(batch.entries.len(), EXPECTED.len());
    assert_eq!(batch.reader.reader, "projects");
    assert_eq!(batch.reader.score, 100, "{:?}", batch.not_imported);
    for e in &batch.entries {
        assert_eq!(e.kind, EntryKind::Project);
        assert!(e.bullets.is_empty());
        assert!(e.facts.is_some());
        assert_eq!(e.dates, "Mar 2024", "{}", e.name);
        assert!(!e.name.is_empty());
    }
    let tide = batch
        .entries
        .iter()
        .find(|e| e.name == "Tidewatch")
        .unwrap();
    assert_eq!(tide.link, "https://github.com/juno-marsh/tidewatch");
    let pg = batch
        .skills
        .iter()
        .find(|s| s.name == "PostgreSQL")
        .unwrap();
    assert!(pg.seen_in.len() >= 5, "{:?}", pg.seen_in);
    assert!(pg.seen_in.contains(&"Tidewatch".to_string()));
    assert_eq!(pg.category, Some(nv_core::SkillCategory::Database));
    // Every proposed skill is a vocabulary term.
    for s in &batch.skills {
        assert!(nv_core::lexicon::is_skill_term(&s.name), "{}", s.name);
    }
}

#[test]
fn no_file_content_and_no_secret_reaches_a_card() {
    let p = Profile::new();
    let home = p.home();
    let r = rules(ScanRules::default());
    let batch = projects::read(&roots(&home, &r.scan), &r, None, &Limits::default()).unwrap();
    let all = serde_json::to_string(&batch).unwrap();
    for needle in [
        "CANARY-CONTENT",
        "CANARY-SECRET",
        "CANARYTOKEN",
        "ghp_",
        "hunter2",
        "deploy:",
        "PrismaClient",
        "Math.min",
    ] {
        assert!(!all.contains(needle), "{needle} reached the batch");
    }
    // Secret-looking files are not counted or listed.
    let tide = batch
        .entries
        .iter()
        .find(|e| e.name == "Tidewatch")
        .unwrap();
    let card = tide.facts.as_ref().unwrap();
    assert!(
        !card
            .manifests
            .iter()
            .any(|m| m.contains("credentials") || m.contains(".env"))
    );
}

#[test]
fn git_history_gives_commits_and_this_pcs_share() {
    if !has_git() {
        // No git installed is not an error: the card has no history.
        let p = Profile::new();
        let r = rules(ScanRules::default());
        let card = projects::fact_card(
            &p.home().join("source/repos/ledgerline"),
            &r,
            None,
            &Limits::default(),
        )
        .unwrap();
        assert_eq!(card.commits, None);
        eprintln!("git is not installed here; only the no-git case was checked");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("ledgerline");
    projects_support::copy_tree(&fixtures().join("tree/source/repos/ledgerline"), &repo);
    let empty_cfg = tmp.path().join("empty.gitconfig");
    std::fs::write(&empty_cfg, "").unwrap();
    let hooks = tmp.path().join("no-hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let git = |args: &[&str], author: Option<(&str, &str)>, at: Option<&str>| {
        let mut c = Command::new("git");
        c.current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", &empty_cfg)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.com",
            ])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .arg("-c")
            .arg(format!("core.hooksPath={}", hooks.display()))
            .args(args);
        if let Some((n, e)) = author {
            c.env("GIT_AUTHOR_NAME", n).env("GIT_AUTHOR_EMAIL", e);
        }
        if let Some(t) = at {
            c.env("GIT_AUTHOR_DATE", t).env("GIT_COMMITTER_DATE", t);
        }
        let out = c.output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"], None, None);
    let commits = [
        ("Juno Marsh", "juno@example.com", "2024-02-03T10:00:00Z"),
        ("Juno Marsh", "juno@example.com", "2024-05-06T10:00:00Z"),
        ("Rook Ellery", "rook@example.com", "2024-07-08T10:00:00Z"),
        ("juno marsh", "JUNO@example.com", "2025-01-09T10:00:00Z"),
    ];
    for (i, (n, e, at)) in commits.iter().enumerate() {
        std::fs::write(repo.join(format!("src/step{i}.rs")), "pub fn s() {}\n").unwrap();
        git(&["add", "-A"], None, None);
        git(&["commit", "-q", "-m", "step"], Some((n, e)), Some(at));
    }
    git(
        &[
            "remote",
            "add",
            "origin",
            "https://juno:FAKE-PASS@github.com/juno-marsh/ledgerline.git",
        ],
        None,
        None,
    );
    let me = GitIdentity {
        name: "Juno Marsh".into(),
        email: "juno@example.com".into(),
    };
    let r = rules(ScanRules::default());
    let card = projects::fact_card(&repo, &r, Some(&me), &Limits::default()).unwrap();
    assert_eq!(card.commits, Some(4));
    assert_eq!(card.your_share, Some(75));
    assert_eq!(
        card.first_change,
        Timestamp::parse("2024-02-03T10:00:00Z").ok()
    );
    assert_eq!(
        card.last_change,
        Timestamp::parse("2025-01-09T10:00:00Z").ok()
    );
    assert_eq!(
        card.remote.as_deref(),
        Some("https://github.com/juno-marsh/ledgerline.git")
    );
    // Without an identity: the count, no share.
    let card = projects::fact_card(&repo, &r, None, &Limits::default()).unwrap();
    assert_eq!((card.commits, card.your_share), (Some(4), None));
    // A broken `.git` gives no history and never a parent's.
    let broken = tmp.path().join("broken");
    std::fs::create_dir_all(broken.join(".git")).unwrap();
    std::fs::write(broken.join("go.mod"), "module x\n").unwrap();
    let card = projects::fact_card(&broken, &r, Some(&me), &Limits::default()).unwrap();
    assert_eq!(card.commits, None);
}
