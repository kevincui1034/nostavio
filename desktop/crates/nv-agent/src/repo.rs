//! Repository scan, IO half: read manifests, count extensions, the user's own commit subjects and
//! dates, and the README. `nv_core::detect_tech` does the pure half. Source code is never read
//! into a prompt, and nothing is ever written into the repository.
//!
//! Round 4 (D8): a folder that is not a git repository, or a repository with no commits yet, is
//! scanned from its files alone (no history: `head` and `commits` empty). Every scan carries a
//! [`RepoScan::fingerprint`] of what it read, so a sync of a folder without history can tell
//! whether anything changed without running the summary again.
//!
//! `git` runs with its arguments as an array (never through a shell), with
//! `-c core.fsmonitor=false -c log.showSignature=false` so a hostile repository's own config
//! cannot make the read run a program, and `--author=<value> --fixed-strings` so the author is
//! one literal argument that cannot become an option or a regular expression.
//!
//! Owner: nv-agent.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use nv_core::{ManifestFile, Timestamp};

use crate::AgentError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitInfo {
    pub at: Timestamp,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoScan {
    /// HEAD commit; a sync is skipped when unchanged (`RepoSource::head`). Empty for a folder
    /// without git or a repository without commits.
    pub head: String,
    pub manifests: Vec<ManifestFile>,
    /// Extension (no dot, lower case) -> file count, ignoring vendored and build folders.
    pub extensions: BTreeMap<String, u32>,
    /// `git log --author=<author>` subjects and dates, newest first.
    pub commits: Vec<CommitInfo>,
    pub readme: String,
    /// `files-<16 hex>`: FNV-1a over every file path the walk visited, the manifests read and
    /// the README, i.e. everything the scan's result is built from. Equal fingerprints mean
    /// the scan would read the same thing again.
    pub fingerprint: String,
    /// Round 4 correction (item 7): the oldest and the newest modification time of the files
    /// the walk visited, the project's dates when it has no history of the user's commits.
    pub first_change: Option<Timestamp>,
    pub last_change: Option<Timestamp>,
}

impl RepoScan {
    /// Whether there was anything to read: a README, a manifest, or a counted source file.
    pub fn has_project_files(&self) -> bool {
        !self.readme.trim().is_empty() || !self.manifests.is_empty() || !self.extensions.is_empty()
    }
}

/// FNV-1a, 64 bits: stable across builds and platforms (unlike `DefaultHasher`).
#[derive(Clone, Copy)]
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
        // A separator, so `ab` + `c` differs from `a` + `bc`.
        self.0 ^= 0xff;
        self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
    }
}

/// Most manifests read.
pub const MAX_MANIFESTS: usize = 40;
/// Longest manifest kept (bytes).
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
/// Longest README kept (bytes).
pub const MAX_README_BYTES: usize = 16 * 1024;
/// Most commits read.
pub const MAX_COMMITS: usize = 500;
/// Most files visited while counting extensions.
pub const MAX_FILES: usize = 50_000;
const MAX_DEPTH: usize = 24;
const GIT_TIMEOUT: Duration = Duration::from_secs(60);

/// Folders never walked: VCS data, dependencies, build output, caches.
const SKIP_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".cache",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
    "coverage",
    "obj",
    ".gradle",
    "Pods",
    "DerivedData",
    ".idea",
    ".vs",
    ".vscode",
];

/// Extensions of binary or generated files, not counted.
const SKIP_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "ico", "bmp", "webp", "avif", "tif", "tiff", "psd", "mp3", "mp4",
    "wav", "ogg", "mov", "avi", "webm", "woff", "woff2", "ttf", "otf", "eot", "zip", "gz", "tgz",
    "bz2", "xz", "7z", "rar", "jar", "war", "exe", "dll", "so", "dylib", "a", "lib", "o", "obj",
    "pdb", "class", "pyc", "pyo", "wasm", "bin", "dat", "db", "sqlite", "pdf", "lock", "map",
    "min", "snap", "log",
];

fn is_manifest(rel: &str, name: &str) -> bool {
    const NAMES: &[&str] = &[
        "package.json",
        "cargo.toml",
        "requirements.txt",
        "pyproject.toml",
        "pipfile",
        "go.mod",
        "gemfile",
        "composer.json",
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "settings.gradle",
        "dockerfile",
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yml",
        "compose.yaml",
        ".gitlab-ci.yml",
        "deno.json",
        "pubspec.yaml",
        "package.swift",
        "mix.exs",
        "environment.yml",
        "vercel.json",
        "netlify.toml",
        "fly.toml",
        "serverless.yml",
    ];
    let lower = name.to_ascii_lowercase();
    NAMES.contains(&lower.as_str())
        || lower.ends_with(".csproj")
        || lower.starts_with("dockerfile.")
        || ((lower.ends_with(".yml") || lower.ends_with(".yaml"))
            && rel.to_ascii_lowercase().starts_with(".github/workflows/"))
}

/// The first `max` bytes of a file, cut on a character boundary.
fn read_capped(path: &Path, max: usize) -> std::io::Result<String> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(path)?
        .take(max as u64)
        .read_to_end(&mut buf)?;
    let mut s = String::from_utf8_lossy(&buf).into_owned();
    if s.len() > max {
        let mut cut = max;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
    Ok(s)
}

/// An author filter git can take as one literal argument.
pub fn validate_author(author: &str) -> crate::Result<&str> {
    let a = author.trim();
    if a.is_empty() || a.chars().count() > 200 || a.chars().any(char::is_control) {
        return Err(AgentError::Repo(
            "the author must be a git name or email on one line".into(),
        ));
    }
    Ok(a)
}

/// The `git` to run. Windows and Linux: `git`, found on PATH by the system, as always. macOS (the
/// port): the first `git` on PATH that is not Apple's stub, the stub only when the command line
/// developer tools are installed (`xcode-select -p`), so nothing ever opens the "install the
/// developer tools" dialog; `None` when there is no such git (callers then say git is not
/// installed). Checked at most once a minute. Unverified on a Mac.
pub fn git_program() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        mac_git()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Some(PathBuf::from("git"))
    }
}

#[cfg(target_os = "macos")]
fn mac_git() -> Option<PathBuf> {
    use std::sync::Mutex;
    static CACHE: Mutex<Option<(Instant, Option<PathBuf>)>> = Mutex::new(None);
    if let Ok(c) = CACHE.lock()
        && let Some((at, v)) = c.as_ref()
        && at.elapsed() < Duration::from_secs(60)
    {
        return v.clone();
    }
    let path = std::env::var("PATH").unwrap_or_default();
    let found = nv_core::repo::git_on_path(&path, &|p| p.is_file());
    let v = nv_core::repo::choose_git(&found, &mut || {
        std::process::Command::new("/usr/bin/xcode-select")
            .arg("-p")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .is_ok_and(|o| {
                nv_core::repo::developer_tools_present(
                    o.status.success(),
                    &String::from_utf8_lossy(&o.stdout),
                    &|p| p.is_file(),
                )
            })
    });
    if let Ok(mut c) = CACHE.lock() {
        *c = Some((Instant::now(), v.clone()));
    }
    v
}

fn git(path: &Path, args: &[&str]) -> crate::Result<String> {
    let program = git_program().ok_or_else(|| AgentError::Repo("git is not installed".into()))?;
    let mut cmd = crate::cli::quiet_command(&program);
    cmd.arg("--no-pager")
        .arg("-C")
        .arg(path)
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "log.showSignature=false",
        ])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => AgentError::Repo("git is not installed".into()),
        _ => AgentError::Repo(format!("cannot run git: {e}")),
    })?;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let out_t = std::thread::spawn(move || {
        use std::io::Read;
        let mut b = Vec::new();
        if let Some(o) = out.as_mut() {
            let _ = o.take(16 * 1024 * 1024).read_to_end(&mut b);
        }
        b
    });
    let err_t = std::thread::spawn(move || {
        use std::io::Read;
        let mut b = Vec::new();
        if let Some(e) = err.as_mut() {
            let _ = e.take(64 * 1024).read_to_end(&mut b);
        }
        b
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if start.elapsed() > GIT_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AgentError::Repo("git did not finish in time".into()));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = out_t.join().unwrap_or_default();
    let err = err_t.join().unwrap_or_default();
    if !status.success() {
        let msg = String::from_utf8_lossy(&err);
        let first = msg.lines().next().unwrap_or("git failed").trim();
        return Err(AgentError::Repo(first.chars().take(200).collect()));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// `git rev-parse HEAD`.
pub fn repo_head(path: &Path) -> crate::Result<String> {
    if !path.is_dir() {
        return Err(AgentError::Repo("not a folder".into()));
    }
    let out = git(path, &["rev-parse", "--verify", "HEAD"])?;
    let head = out.trim().to_string();
    if head.len() < 40 || !head.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AgentError::Repo("no commits yet".into()));
    }
    Ok(head)
}

/// The user's own commits, newest first.
fn commits(path: &Path, author: &str) -> crate::Result<Vec<CommitInfo>> {
    let author_arg = format!("--author={author}");
    let max = MAX_COMMITS.to_string();
    let out = git(
        path,
        &[
            "log",
            "--no-merges",
            "--no-color",
            "--fixed-strings",
            &author_arg,
            "--format=%aI%x1f%s",
            "-n",
            &max,
            "HEAD",
            "--",
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (at, subject) = l.split_once('\u{1f}')?;
            Some(CommitInfo {
                at: Timestamp::parse(at).ok()?,
                subject: subject.trim().chars().take(200).collect(),
            })
        })
        .collect())
}

struct Walk {
    manifests: Vec<(usize, String, PathBuf)>,
    extensions: BTreeMap<String, u32>,
    readme: Option<PathBuf>,
    visited: usize,
    /// Every visited file's relative path, in walk order (which is deterministic).
    paths: Fnv,
    /// The oldest and newest modification time of a visited file (seconds since 1970).
    first: Option<i64>,
    last: Option<i64>,
}

fn walk(root: &Path) -> std::io::Result<Walk> {
    let mut w = Walk {
        manifests: Vec::new(),
        extensions: BTreeMap::new(),
        readme: None,
        visited: 0,
        paths: Fnv::new(),
        first: None,
        last: None,
    };
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    while let Some((dir, rel, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if w.visited >= MAX_FILES {
                return Ok(w);
            }
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            // Never follow links: a link could point outside the repository.
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if depth < MAX_DEPTH && !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push((e.path(), child_rel, depth + 1));
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            w.visited += 1;
            w.paths.write(child_rel.as_bytes());
            if let Some(t) = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| i64::try_from(d.as_secs()).ok())
            {
                w.first = Some(w.first.map_or(t, |f| f.min(t)));
                w.last = Some(w.last.map_or(t, |l| l.max(t)));
            }
            if depth == 0 && w.readme.is_none() {
                let lower = name.to_ascii_lowercase();
                if lower == "readme" || lower.starts_with("readme.") {
                    w.readme = Some(e.path());
                }
            }
            if is_manifest(&child_rel, &name) {
                w.manifests.push((depth, child_rel.clone(), e.path()));
            }
            if let Some(ext) = Path::new(&name).extension().and_then(|x| x.to_str()) {
                let ext = ext.to_ascii_lowercase();
                if !SKIP_EXTS.contains(&ext.as_str()) && ext.len() <= 12 {
                    *w.extensions.entry(ext).or_insert(0) += 1;
                }
            }
        }
    }
    Ok(w)
}

/// Whether `path` has git history: HEAD resolves to a commit. A folder without git, a
/// repository without commits, and a PC without git all read as `None` (the reason is logged,
/// the path included, never file contents).
pub fn history_head(path: &Path) -> Option<String> {
    match repo_head(path) {
        Ok(h) => Some(h),
        Err(e) => {
            tracing::info!(path = %path.display(), "no git history, reading the files alone: {e}");
            None
        }
    }
}

/// Scan a local folder. `author`: the user's git name or email, used (and checked) only when the
/// folder has git history; a folder without git or without commits is scanned from its files
/// alone and `author` is not read.
pub fn scan_repo(path: &Path, author: &str) -> crate::Result<RepoScan> {
    if !path.is_dir() {
        return Err(AgentError::Repo("not a folder".into()));
    }
    let head = history_head(path);
    let author = match head {
        Some(_) => Some(validate_author(author)?),
        None => None,
    };
    let w = walk(path)?;
    let mut fp = w.paths;
    let mut found = w.manifests;
    // Shallow first, then by path: the root manifests matter most.
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let manifests: Vec<ManifestFile> = found
        .into_iter()
        .take(MAX_MANIFESTS)
        .filter_map(|(_, rel, p)| {
            read_capped(&p, MAX_MANIFEST_BYTES)
                .ok()
                .map(|contents| ManifestFile {
                    path: rel,
                    contents,
                })
        })
        .collect();
    let readme = match w.readme {
        Some(p) => read_capped(&p, MAX_README_BYTES).unwrap_or_default(),
        None => String::new(),
    };
    for m in &manifests {
        fp.write(m.path.as_bytes());
        fp.write(m.contents.as_bytes());
    }
    fp.write(readme.as_bytes());
    let commits = match author {
        Some(a) => commits(path, a)?,
        None => Vec::new(),
    };
    Ok(RepoScan {
        head: head.unwrap_or_default(),
        manifests,
        extensions: w.extensions,
        commits,
        readme,
        fingerprint: format!("files-{:016x}", fp.0),
        first_change: w.first.map(Timestamp::from_unix),
        last_change: w.last.map(Timestamp::from_unix),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_names() {
        assert!(is_manifest("package.json", "package.json"));
        assert!(is_manifest("crates/x/Cargo.toml", "Cargo.toml"));
        assert!(is_manifest(".github/workflows/ci.yml", "ci.yml"));
        assert!(!is_manifest("config/ci.yml", "ci.yml"));
        assert!(is_manifest("api/Api.csproj", "Api.csproj"));
        assert!(!is_manifest("src/main.rs", "main.rs"));
    }

    #[test]
    fn authors() {
        assert!(validate_author("Jordan Example <jordan@example.com>").is_ok());
        assert!(validate_author("--output=x").is_ok()); // passed as `--author=--output=x`
        assert!(validate_author("").is_err());
        assert!(validate_author("a\nb").is_err());
    }
}
