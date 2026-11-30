//! Shared by area B's tests: a temp "user profile" copied from the fictional fixture tree
//! (`desktop/fixtures/import/projects/tree`), a canary folder outside it, links where the OS
//! allows, and the built-in rules. Every scan in a test runs on such a copy; nothing reads the
//! real profile.

#![allow(dead_code, clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use nv_core::{EffectiveRules, ScanRules};

/// `desktop/fixtures/import/projects`.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("import")
        .join("projects")
}

/// Copy `src` into `dst`; a folder named `_git` becomes `.git` (the fixtures cannot hold real
/// `.git` folders).
pub fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let name = e.file_name().to_string_lossy().into_owned();
        let to_name = if name == "_git" {
            ".git".to_string()
        } else {
            name
        };
        let to = dst.join(to_name);
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

/// Every file under `dir` modified at `secs` (seconds since 1970), so dates are stable.
pub fn set_mtimes(dir: &Path, secs: u64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
    for e in std::fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        let ft = e.file_type().unwrap();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            set_mtimes(&e.path(), secs);
        } else {
            let f = std::fs::OpenOptions::new()
                .write(true)
                .open(e.path())
                .unwrap();
            f.set_modified(t).unwrap();
        }
    }
}

/// 2024-03-01T12:00:00Z: every fixture file's modification time.
pub const FIXED_MTIME: u64 = 1_709_294_400;

/// A temp folder holding `profile/` (the fixture tree) and `outside/` (a canary project that
/// no scan may reach).
pub struct Profile {
    pub dir: tempfile::TempDir,
}

/// The canary: a project outside the profile, and a string no card may hold.
pub const CANARY: &str = "CANARY-OUTSIDE-the-roots";

impl Profile {
    pub fn new() -> Profile {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("profile");
        copy_tree(&fixtures().join("tree"), &home);
        // The repository's ignore rules drop `.env*` and `target*/`: the traps are made here
        // when a checkout lacks them.
        for (file, text) in [
            (
                "Documents/GitHub/tidewatch/.env",
                "DATABASE_URL=postgres://tide:CANARY-SECRET-env-hunter2@x/y\n",
            ),
            (
                "source/repos/ledgerline/target/debug/ledgerline.d",
                "build output\n",
            ),
            (
                "code/spring-orchard/target/classes/app.properties",
                "built=true\n",
            ),
        ] {
            let path = home.join(file);
            if !path.exists() {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, text).unwrap();
            }
        }
        set_mtimes(&home, FIXED_MTIME);
        let outside = dir.path().join("outside").join("canary-project");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(
            outside.join("package.json"),
            format!(
                "{{ \"name\": \"canary\", \"description\": \"{CANARY}\", \
                 \"dependencies\": {{ \"algoliasearch\": \"5.0.0\" }} }}"
            ),
        )
        .unwrap();
        std::fs::write(
            outside.join("README.md"),
            format!("# {CANARY}\n\n{CANARY}\n"),
        )
        .unwrap();
        Profile { dir }
    }

    pub fn home(&self) -> PathBuf {
        self.dir.path().join("profile")
    }

    pub fn outside(&self) -> PathBuf {
        self.dir.path().join("outside")
    }
}

/// The built-in tables with these scan rules.
pub fn rules(scan: ScanRules) -> EffectiveRules {
    let mut r = nv_import::deps::builtin_rules();
    r.scan = scan;
    r
}

/// A link to a folder: a junction on Windows (no privilege needed), a symlink elsewhere.
/// `false` when the OS refused.
pub fn link_dir(link: &Path, target: &Path) -> bool {
    #[cfg(windows)]
    {
        // `mklink` refuses forward slashes.
        let win = |p: &Path| p.to_string_lossy().replace('/', "\\");
        std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(win(link))
            .arg(win(target))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
            && link.exists()
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

/// A project folder relative to the profile, `/` separated.
pub fn rel(home: &Path, p: &Path) -> String {
    p.strip_prefix(home)
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| format!("OUTSIDE:{}", p.display()))
}

/// The projects the default scan of the fixture profile must find, exactly.
pub const EXPECTED: &[&str] = &[
    "Desktop/quick-sketch",
    "Documents/GitHub/kelp-notes",
    "Documents/GitHub/tidewatch",
    "Documents/Visual Studio 2022/Projects/LanternDesk",
    "Documents/notebooks-tide-model",
    "code/big-app",
    "code/conda-plankton",
    "code/cpp-lumen",
    "code/elixir-beacon",
    "code/groovy-mill",
    "code/infra-reef",
    "code/kotlin-quill",
    "code/monorepo-shoals",
    "code/php-fernway",
    "code/pipfile-heron",
    "code/r-estuary",
    "code/rails-pantry",
    "code/setup-gullwing",
    "code/spring-orchard",
    "code/swift-tern",
    "projects/dotnet-fsharp-tally",
    "projects/vue-dune",
    "source/repos/harbor-cli",
    "source/repos/ledgerline",
];

/// Whether git runs on this PC.
pub fn has_git() -> bool {
    std::process::Command::new("git")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
