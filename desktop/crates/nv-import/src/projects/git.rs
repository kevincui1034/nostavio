//! A project's git facts, read-only: the commit count, this PC's identity's share and the first
//! and last commit (one `git log`, no network, a short timeout), and the remote (read from
//! `.git/config` as text, so it works without git installed), with any credentials stripped.
//!
//! `git` runs with its arguments as an array (never through a shell), with
//! `-c core.fsmonitor=false -c log.showSignature=false` so a repository's own config cannot make
//! the read run a program, `GIT_TERMINAL_PROMPT=0` and `GIT_OPTIONAL_LOCKS=0`. No git installed,
//! a repository without commits, one git refuses (another owner) or one that takes too long:
//! no history, never an error.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::GitIdentity;

/// How long one git command may take.
pub const GIT_TIMEOUT: Duration = Duration::from_secs(8);
/// The most output read from git (bytes); a longer history is read up to here.
const MAX_GIT_OUTPUT: u64 = 8 * 1024 * 1024;

/// What git says about a repository's history.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct History {
    pub commits: u32,
    /// Commits by this PC's identity, when one was given.
    pub mine: Option<u32>,
    /// Author times (seconds since 1970) of the oldest and the newest commit.
    pub first: Option<i64>,
    pub last: Option<i64>,
}

#[cfg(windows)]
fn quiet(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn quiet(_cmd: &mut Command) {}

/// The `git` to run. Windows and Linux: `git`, found on PATH by the system, as always. macOS (the
/// port): the first `git` on PATH that is not Apple's stub, the stub only when the command line
/// developer tools are installed (`xcode-select -p`; `nv_core::repo::choose_git`), so nothing
/// ever opens the "install the developer tools" dialog; `None` when there is no such git (no
/// history, as with no git installed). Checked at most once a minute. Unverified on a Mac.
pub fn git_program() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        mac_git()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Some(std::path::PathBuf::from("git"))
    }
}

#[cfg(target_os = "macos")]
fn mac_git() -> Option<std::path::PathBuf> {
    use std::sync::Mutex;
    type Cached = Option<(Instant, Option<std::path::PathBuf>)>;
    static CACHE: Mutex<Cached> = Mutex::new(None);
    if let Ok(c) = CACHE.lock()
        && let Some((at, v)) = c.as_ref()
        && at.elapsed() < Duration::from_secs(60)
    {
        return v.clone();
    }
    let path = std::env::var("PATH").unwrap_or_default();
    let found = nv_core::repo::git_on_path(&path, &|p| p.is_file());
    let v = nv_core::repo::choose_git(&found, &mut || {
        let mut cmd = Command::new("/usr/bin/xcode-select");
        cmd.arg("-p")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        run_command(cmd, Duration::from_secs(3)).is_some_and(|(ok, out)| {
            nv_core::repo::developer_tools_present(ok, &String::from_utf8_lossy(&out), &|p| {
                p.is_file()
            })
        })
    });
    if let Ok(mut c) = CACHE.lock() {
        *c = Some((Instant::now(), v.clone()));
    }
    v
}

/// Run a program with a time limit, stdout captured (capped), stderr dropped. `None` when it
/// cannot start, fails, or runs out of time.
pub fn run_capped(
    program: &Path,
    args: &[&str],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Option<(bool, Vec<u8>)> {
    let mut cmd = Command::new(program);
    quiet(&mut cmd);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    run_command(cmd, timeout)
}

/// [`run_capped`] for a prepared command.
pub fn run_command(mut cmd: Command, timeout: Duration) -> Option<(bool, Vec<u8>)> {
    let mut child = cmd.spawn().ok()?;
    let mut out = child.stdout.take();
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(o) = out.as_mut() {
            let _ = o.take(MAX_GIT_OUTPUT).read_to_end(&mut buf);
        }
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {}
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let buf = reader.join().unwrap_or_default();
    Some((status.success(), buf))
}

/// The history of the repository at `folder` (which holds its own `.git`), or `None`. The git
/// folder is named outright, so a broken `.git` never makes git look in a parent folder.
pub fn history(folder: &Path, me: Option<&GitIdentity>) -> Option<History> {
    let mut git_dir = std::ffi::OsString::from("--git-dir=");
    git_dir.push(folder.join(".git"));
    let mut work_tree = std::ffi::OsString::from("--work-tree=");
    work_tree.push(folder);
    let mut cmd = Command::new(git_program()?);
    quiet(&mut cmd);
    cmd.arg("--no-pager")
        .arg(git_dir)
        .arg(work_tree)
        .env("GIT_CEILING_DIRECTORIES", folder)
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "log.showSignature=false",
            "log",
            "--no-color",
            "--format=%at%x1f%ae%x1f%an",
            "HEAD",
            "--",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (ok, out) = run_command(cmd, GIT_TIMEOUT)?;
    if !ok {
        return None;
    }
    parse_log(&String::from_utf8_lossy(&out), me)
}

/// `git log --format=%at%x1f%ae%x1f%an` read into a [`History`]; `None` when it lists nothing.
pub fn parse_log(out: &str, me: Option<&GitIdentity>) -> Option<History> {
    let me_email = me
        .map(|m| m.email.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty());
    let me_name = me
        .map(|m| m.name.trim().to_lowercase())
        .filter(|n| !n.is_empty());
    let mut h = History::default();
    let mut mine = 0u32;
    for line in out.lines() {
        let mut f = line.split('\u{1f}');
        let (Some(at), Some(email), Some(name)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let Ok(at) = at.trim().parse::<i64>() else {
            continue;
        };
        h.commits = h.commits.saturating_add(1);
        h.first = Some(h.first.map_or(at, |x| x.min(at)));
        h.last = Some(h.last.map_or(at, |x| x.max(at)));
        let by_email = me_email
            .as_deref()
            .is_some_and(|e| e == email.trim().to_ascii_lowercase());
        let by_name = me_name
            .as_deref()
            .is_some_and(|n| n == name.trim().to_lowercase());
        if by_email || by_name {
            mine = mine.saturating_add(1);
        }
    }
    if h.commits == 0 {
        return None;
    }
    if me_email.is_some() || me_name.is_some() {
        h.mine = Some(mine);
    }
    Some(h)
}

/// The share of `mine` in `total`, 0 to 100, rounded.
pub fn share(mine: u32, total: u32) -> u8 {
    if total == 0 {
        return 0;
    }
    let pct = (u64::from(mine) * 100 + u64::from(total) / 2) / u64::from(total);
    u8::try_from(pct.min(100)).unwrap_or(100)
}

/// The remote's URL from a repository's `.git/config` (`origin` first, else the first remote),
/// credentials stripped. Read as text: no git needed. `None` without one.
pub fn remote_of(folder: &Path) -> Option<String> {
    let config = folder.join(".git").join("config");
    let meta = std::fs::symlink_metadata(&config).ok()?;
    if !meta.is_file() || meta.len() > 256 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(&config).ok()?;
    remote_in_config(&text).map(|u| strip_credentials(&u))
}

/// The `url` of `[remote "origin"]`, else of the first remote, in a git config file's text.
pub fn remote_in_config(text: &str) -> Option<String> {
    let mut section: Option<String> = None;
    let mut first: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            section = line.strip_prefix("[remote").map(|r| {
                r.trim()
                    .trim_end_matches(']')
                    .trim()
                    .trim_matches('"')
                    .to_string()
            });
            continue;
        }
        let Some(name) = section.as_deref() else {
            continue;
        };
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if !k.trim().eq_ignore_ascii_case("url") {
            continue;
        }
        let url = v.trim().trim_matches('"').to_string();
        if url.is_empty() {
            continue;
        }
        if name == "origin" {
            return Some(url);
        }
        if first.is_none() {
            first = Some(url);
        }
    }
    first
}

/// A remote URL without credentials: no user or password in an `http(s)://` URL (a token is
/// often the user part), no password anywhere, no query or fragment. `git@host:path` and
/// `ssh://git@host/path` keep their `git` user (not a secret).
pub fn strip_credentials(url: &str) -> String {
    let u = url.trim();
    let u = u.split(['?', '#']).next().unwrap_or(u);
    if let Some((scheme, rest)) = u.split_once("://") {
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let host = match authority.rsplit_once('@') {
            Some((user, host)) => {
                let keep_user =
                    scheme.eq_ignore_ascii_case("ssh") && !user.contains(':') && user == "git";
                if keep_user {
                    format!("git@{host}")
                } else {
                    host.to_string()
                }
            }
            None => authority.to_string(),
        };
        return format!("{scheme}://{host}{path}");
    }
    // scp-like `user@host:path`: a password cannot be written here; keep `git@` only.
    if let Some((user, rest)) = u.split_once('@')
        && rest.contains(':')
        && !user.contains('/')
    {
        if user == "git" {
            return u.to_string();
        }
        return rest.to_string();
    }
    u.to_string()
}

/// A page to open for a remote: `https://host/owner/repo` for `http(s)`, `ssh` and scp-like
/// remotes (no `.git`); `None` for a local path or `file://` remote (never shown).
pub fn browse_link(remote: &str) -> Option<String> {
    let r = strip_credentials(remote);
    let (host, path) = if let Some(rest) = r
        .strip_prefix("https://")
        .or_else(|| r.strip_prefix("http://"))
        .or_else(|| r.strip_prefix("ssh://"))
        .or_else(|| r.strip_prefix("git://"))
    {
        let rest = rest.strip_prefix("git@").unwrap_or(rest);
        let (h, p) = rest.split_once('/')?;
        (h.split(':').next().unwrap_or(h).to_string(), p.to_string())
    } else if r.contains("://") {
        return None;
    } else if let Some((h, p)) = r.strip_prefix("git@").unwrap_or(&r).split_once(':') {
        if h.contains('/') || h.contains('\\') || h.len() <= 1 {
            return None; // a Windows drive or a local path
        }
        (h.to_string(), p.to_string())
    } else {
        return None;
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    if host.is_empty() || path.is_empty() || !host.contains('.') {
        return None;
    }
    Some(format!("https://{host}/{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_stripped() {
        assert_eq!(
            strip_credentials("https://juno:ghp_FAKE1234@github.com/juno-marsh/tidewatch.git"),
            "https://github.com/juno-marsh/tidewatch.git"
        );
        assert_eq!(
            strip_credentials("https://oauth2:tok@gitlab.example.com/a/b.git?private_token=x"),
            "https://gitlab.example.com/a/b.git"
        );
        assert_eq!(
            strip_credentials("git@github.com:juno-marsh/kelp.git"),
            "git@github.com:juno-marsh/kelp.git"
        );
        assert_eq!(
            strip_credentials("ssh://git@host.example:2222/x/y.git"),
            "ssh://git@host.example:2222/x/y.git"
        );
        assert_eq!(
            strip_credentials("ssh://deploy:pw@host.example/x/y.git"),
            "ssh://host.example/x/y.git"
        );
    }

    #[test]
    fn browse_links() {
        assert_eq!(
            browse_link("git@github.com:juno-marsh/kelp.git").as_deref(),
            Some("https://github.com/juno-marsh/kelp")
        );
        assert_eq!(
            browse_link("https://tok@github.com/juno-marsh/tidewatch.git").as_deref(),
            Some("https://github.com/juno-marsh/tidewatch")
        );
        assert_eq!(browse_link("C:/repos/x.git"), None);
        assert_eq!(browse_link("file:///srv/x.git"), None);
        assert_eq!(browse_link("../other"), None);
    }

    #[test]
    fn config_remotes() {
        let cfg = "[core]\n\tbare = false\n[remote \"upstream\"]\n\turl = https://a.example/u.git\n[remote \"origin\"]\n\turl = https://b.example/o.git\n";
        assert_eq!(
            remote_in_config(cfg).as_deref(),
            Some("https://b.example/o.git")
        );
        let one = "[remote \"fork\"]\n url = git@c.example:f.git\n";
        assert_eq!(
            remote_in_config(one).as_deref(),
            Some("git@c.example:f.git")
        );
        assert_eq!(remote_in_config("[core]\n"), None);
    }

    #[test]
    fn log_shares() {
        let me = GitIdentity {
            name: "Juno Marsh".into(),
            email: "JUNO@example.com".into(),
        };
        let log = "1700000300\u{1f}juno@example.com\u{1f}Juno Marsh\n1700000200\u{1f}rook@example.com\u{1f}Rook\n1700000100\u{1f}other@example.com\u{1f}juno marsh\n";
        let h = parse_log(log, Some(&me)).unwrap_or_default();
        assert_eq!(h.commits, 3);
        assert_eq!(h.mine, Some(2));
        assert_eq!(h.first, Some(1_700_000_100));
        assert_eq!(h.last, Some(1_700_000_300));
        assert_eq!(share(2, 3), 67);
        assert_eq!(parse_log(log, None).and_then(|h| h.mine), None);
        assert_eq!(parse_log("", Some(&me)), None);
    }
}
