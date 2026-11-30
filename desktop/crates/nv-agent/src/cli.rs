//! Finding the installed `claude` CLI, its version, and its sign-in state.
//!
//! Sign-in comes only from `claude auth status --json`, the CLI's own documented status command
//! ("Show authentication status as JSON ... Exits with code 0 if logged in, 1 if not", CLI
//! reference). Nostavio never opens a credential file, the keychain, or a token. Only the
//! `loggedIn`, `authMethod` and `subscriptionType` fields are read; the rest of the output (it
//! includes the account email and organisation) is dropped unread and never logged.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::{AgentError, AuthMethod, ClaudeCli, LoginStatus, Result};

const VERSION_TIMEOUT: Duration = Duration::from_secs(20);
const STATUS_TIMEOUT: Duration = Duration::from_secs(30);
/// `CREATE_NO_WINDOW`: no console window flashes up when the host (a GUI-less process) runs the
/// CLI.
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A `std` command with no console window on Windows; in a process group of its own on Unix
/// (so a probe that runs out of time is stopped with everything it started).
pub(crate) fn quiet_command(program: &Path) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    crate::proc_group::own_group_std(&mut c);
    c
}

/// Names tried in each folder, in order.
fn binary_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    }
}

/// The usual install folders beyond PATH: the native installer (`~/.local/bin`), npm's global
/// folder, WinGet links, Scoop shims, and the older `~/.claude/local` install; on Unix also
/// [`unix_tool_dirs`] (Homebrew, `/usr/local/bin`, the node managers' folders).
pub fn usual_install_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    if let Some(home) = home.as_ref().map(PathBuf::from) {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".claude").join("local"));
        dirs.push(home.join("scoop").join("shims"));
        dirs.push(home.join(".npm-global").join("bin"));
    }
    if cfg!(unix) {
        for d in unix_tool_dirs(home.as_deref().map(Path::new)) {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        dirs.push(appdata.join("npm"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("Microsoft").join("WinGet").join("Links"));
        dirs.push(local.join("Programs").join("claude"));
        dirs.push(local.join("Programs").join("Claude Code"));
    }
    dirs
}

/// Where agent CLIs land on a Mac (and on Linux) beyond PATH, in the order tried: Homebrew on
/// Apple silicon and on Intel (`/opt/homebrew/bin`, `/usr/local/bin`), the user's own
/// `~/.local/bin`, npm's user prefix, Bun, Volta, pnpm and Yarn's global folders, then each
/// Node version nvm and fnm installed (newest first). Only absolute folders. An app opened from
/// Finder sees none of these on its PATH unless the login shell's PATH was captured
/// (`nv_host::login_path`); this list is the fallback.
pub fn unix_tool_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin"]
        .iter()
        .map(PathBuf::from)
        .collect();
    if let Some(h) = home.filter(|h| h.is_absolute()) {
        for rel in [
            ".local/bin",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            "Library/pnpm",
            ".local/share/pnpm",
            ".yarn/bin",
        ] {
            dirs.push(rel.split('/').fold(h.to_path_buf(), |p, s| p.join(s)));
        }
        let nvm = h.join(".nvm").join("versions").join("node");
        dirs.extend(node_versions(&nvm).into_iter().map(|v| v.join("bin")));
        for fnm in [
            h.join("Library")
                .join("Application Support")
                .join("fnm")
                .join("node-versions"),
            h.join(".local")
                .join("share")
                .join("fnm")
                .join("node-versions"),
        ] {
            dirs.extend(
                node_versions(&fnm)
                    .into_iter()
                    .map(|v| v.join("installation").join("bin")),
            );
        }
    }
    dirs
}

/// The version folders (`v22.11.0`) under a node manager's folder, newest first.
fn node_versions(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    sort_versions_newest_first(&mut names);
    names.into_iter().take(8).map(|n| root.join(n)).collect()
}

/// `v22.11.0`, `v20.9.1`, `v9.0.0`: newest first by their numbers (a name without numbers
/// last).
pub fn sort_versions_newest_first(names: &mut [String]) {
    let key = |n: &str| -> Vec<u64> {
        n.trim_start_matches(['v', 'V'])
            .split('.')
            .map_while(|p| p.parse().ok())
            .collect()
    };
    names.sort_by(|a, b| key(b).cmp(&key(a)).then_with(|| a.cmp(b)));
}

/// Candidate binaries: each PATH folder, then `extra` folders.
pub fn candidates(path_var: Option<&OsStr>, extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path_var
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    dirs.extend(extra.iter().cloned());
    let mut out = Vec::new();
    for d in dirs {
        for name in binary_names() {
            let p = d.join(name);
            if p.is_file() && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// npm's `claude.cmd` shim runs `"%dp0%\node_modules\@anthropic-ai\claude-code\bin\claude.exe"`.
/// Running that `.exe` directly avoids `cmd.exe` argument re-parsing. `None` when the file is not
/// such a shim or the target does not exist.
pub fn resolve_cmd_shim(cmd: &Path) -> Option<PathBuf> {
    let is_cmd = cmd
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    if !is_cmd {
        return None;
    }
    let meta = std::fs::metadata(cmd).ok()?;
    if meta.len() > 64 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(cmd).ok()?;
    let re = regex::Regex::new(r#""%~?dp0%?\\?([^"%]+?\.exe)""#).ok()?;
    let rel = re
        .captures(&text)?
        .get(1)?
        .as_str()
        .trim_start_matches(['\\', '/']);
    let base = cmd.parent()?;
    let target = rel
        .split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .fold(base.to_path_buf(), |p, part| p.join(part));
    target.is_file().then_some(target)
}

/// `2.1.322 (Claude Code)` -> `2.1.322`.
pub fn parse_version(output: &str) -> Option<String> {
    let re = regex::Regex::new(r"\b(\d+\.\d+\.\d+)\b").ok()?;
    re.captures(output)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

/// Read the sign-in state from `claude auth status --json` output. Only `loggedIn`,
/// `authMethod` and `subscriptionType` are looked at.
pub fn parse_auth_status(stdout: &str, exit_code: Option<i32>) -> LoginStatus {
    match serde_json::from_str::<Value>(stdout.trim()) {
        Ok(v) => match v.get("loggedIn").and_then(Value::as_bool) {
            Some(true) => LoginStatus::SignedIn {
                plan: v
                    .get("subscriptionType")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                method: v
                    .get("authMethod")
                    .and_then(Value::as_str)
                    .map_or(AuthMethod::Unknown, AuthMethod::from_status),
            },
            Some(false) => LoginStatus::SignedOut,
            None => LoginStatus::Unknown,
        },
        // Documented: exit code 1 when not logged in.
        Err(_) if exit_code == Some(1) => LoginStatus::SignedOut,
        Err(_) => LoginStatus::Unknown,
    }
}

/// Run a short command with a deadline; returns (stdout, exit code). Stderr is discarded.
fn run_short(program: &Path, args: &[&str], timeout: Duration) -> Result<(String, Option<i32>)> {
    let mut child = quiet_command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => AgentError::NotFound,
            _ => AgentError::Spawn(e.to_string()),
        })?;
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut s = String::new();
        if let Some(out) = stdout.as_mut() {
            let _ = out.take(1024 * 1024).read_to_string(&mut s);
        }
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if start.elapsed() > timeout {
            #[cfg(unix)]
            crate::proc_group::kill_tree(child.id());
            let _ = child.kill();
            let _ = child.wait();
            return Err(AgentError::Spawn(format!(
                "`{}` did not answer within {}s",
                args.join(" "),
                timeout.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let out = reader.join().unwrap_or_default();
    Ok((out, status.code()))
}

impl ClaudeCli {
    pub(crate) fn discover_impl() -> Result<ClaudeCli> {
        let path_var = std::env::var_os("PATH");
        Self::discover_from(path_var.as_deref(), &usual_install_dirs())
    }

    /// Discovery over an explicit PATH value and extra folders (testable form of `discover`).
    pub fn discover_from(path_var: Option<&OsStr>, extra_dirs: &[PathBuf]) -> Result<ClaudeCli> {
        let mut last_err = AgentError::NotFound;
        for p in candidates(path_var, extra_dirs) {
            let p = resolve_cmd_shim(&p).unwrap_or(p);
            match ClaudeCli::at(p) {
                Ok(cli) => return Ok(cli),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    pub(crate) fn at_impl(path: PathBuf) -> Result<ClaudeCli> {
        if !path.is_file() {
            return Err(AgentError::NotFound);
        }
        let path = resolve_cmd_shim(&path).unwrap_or(path);
        let (out, code) = run_short(&path, &["--version"], VERSION_TIMEOUT)?;
        let version = parse_version(&out).ok_or_else(|| {
            AgentError::Spawn(format!(
                "`--version` gave no version (exit {code:?}): {}",
                out.trim().chars().take(80).collect::<String>()
            ))
        })?;
        Ok(ClaudeCli { path, version })
    }

    pub(crate) fn login_status_impl(&self) -> Result<LoginStatus> {
        let (out, code) = run_short(&self.path, &["auth", "status", "--json"], STATUS_TIMEOUT)?;
        Ok(parse_auth_status(&out, code))
    }

    /// The `(major, minor, patch)` triple, when the version string has one.
    pub fn version_triple(&self) -> Option<(u32, u32, u32)> {
        let mut it = self.version.split('.').map(|p| p.parse::<u32>().ok());
        Some((it.next()??, it.next()??, it.next()??))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(
            parse_version("2.1.322 (Claude Code)\n").as_deref(),
            Some("2.1.322")
        );
        assert_eq!(parse_version("nothing"), None);
        let cli = ClaudeCli {
            path: PathBuf::from("x"),
            version: "2.1.322".into(),
        };
        assert_eq!(cli.version_triple(), Some((2, 1, 322)));
    }

    #[test]
    fn auth_status_reads_only_three_fields() {
        let out = r#"{"loggedIn":true,"authMethod":"claude.ai","email":"someone@example.com","subscriptionType":"max"}"#;
        assert_eq!(
            parse_auth_status(out, Some(0)),
            LoginStatus::SignedIn {
                plan: Some("max".into()),
                method: AuthMethod::Subscription,
            }
        );
        for (value, method) in [
            ("oauth_token", AuthMethod::Subscription),
            ("api_key", AuthMethod::ApiKey),
            ("api_key_helper", AuthMethod::ApiKeyHelper),
            ("third_party", AuthMethod::ThirdParty),
            ("something_new", AuthMethod::Unknown),
        ] {
            let out = format!(r#"{{"loggedIn":true,"authMethod":"{value}"}}"#);
            assert_eq!(
                parse_auth_status(&out, Some(0)),
                LoginStatus::SignedIn { plan: None, method },
                "{value}"
            );
        }
        assert_eq!(
            parse_auth_status(r#"{"loggedIn":true}"#, Some(0)),
            LoginStatus::SignedIn {
                plan: None,
                method: AuthMethod::Unknown
            }
        );
        assert_eq!(
            parse_auth_status(r#"{"loggedIn":false,"authMethod":"none"}"#, Some(1)),
            LoginStatus::SignedOut
        );
        assert_eq!(
            parse_auth_status("Not logged in", Some(1)),
            LoginStatus::SignedOut
        );
        assert_eq!(parse_auth_status("???", Some(0)), LoginStatus::Unknown);
        assert_eq!(
            parse_auth_status(r#"{"other":1}"#, Some(0)),
            LoginStatus::Unknown
        );
    }

    #[test]
    fn npm_shim_resolves_to_the_exe() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir
            .path()
            .join("node_modules")
            .join("@anthropic-ai")
            .join("claude-code")
            .join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("claude.exe"), b"x").unwrap();
        let shim = dir.path().join("claude.cmd");
        std::fs::write(
            &shim,
            "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n",
        )
        .unwrap();
        assert_eq!(resolve_cmd_shim(&shim), Some(bin.join("claude.exe")));
        let other = dir.path().join("other.cmd");
        std::fs::write(&other, "@echo hi\r\n").unwrap();
        assert_eq!(resolve_cmd_shim(&other), None);
    }

    #[test]
    fn mac_install_folders() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        for v in ["v20.9.1", "v22.11.0", "v9.0.0", "system"] {
            std::fs::create_dir_all(h.join(".nvm/versions/node").join(v).join("bin")).unwrap();
        }
        std::fs::create_dir_all(
            h.join("Library/Application Support/fnm/node-versions/v22.1.0/installation/bin"),
        )
        .unwrap();
        let d = unix_tool_dirs(Some(h));
        assert_eq!(d[0], Path::new("/opt/homebrew/bin"));
        assert_eq!(d[1], Path::new("/usr/local/bin"));
        for want in [
            h.join(".local").join("bin"),
            h.join(".bun").join("bin"),
            h.join(".volta").join("bin"),
            h.join(".npm-global").join("bin"),
            h.join("Library").join("pnpm"),
        ] {
            assert!(d.contains(&want), "{want:?} not in {d:?}");
        }
        let nvm = h.join(".nvm").join("versions").join("node");
        let pos = |v: &str| d.iter().position(|p| *p == nvm.join(v).join("bin"));
        assert!(pos("v22.11.0") < pos("v20.9.1") && pos("v20.9.1") < pos("v9.0.0"));
        assert!(pos("v9.0.0").is_some());
        assert!(
            d.contains(
                &h.join("Library")
                    .join("Application Support")
                    .join("fnm")
                    .join("node-versions")
                    .join("v22.1.0")
                    .join("installation")
                    .join("bin")
            )
        );
        // No home, or a relative one: only the system folders.
        assert_eq!(unix_tool_dirs(None).len(), 2);
        assert_eq!(unix_tool_dirs(Some(Path::new("relative"))).len(), 2);
        let mut v = vec![
            "v9.0.0".to_string(),
            "v22.11.0".into(),
            "x".into(),
            "v22.2.0".into(),
        ];
        sort_versions_newest_first(&mut v);
        assert_eq!(v, ["v22.11.0", "v22.2.0", "v9.0.0", "x"]);
    }

    #[test]
    fn candidates_follow_path_order() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let name = binary_names()[0];
        std::fs::write(b.path().join(name), b"x").unwrap();
        std::fs::write(a.path().join(name), b"x").unwrap();
        let path = std::env::join_paths([a.path(), b.path()]).unwrap();
        let c = candidates(Some(&path), &[]);
        assert_eq!(c.first(), Some(&a.path().join(name)));
        assert_eq!(c.len(), 2);
        assert!(candidates(None, &[]).is_empty());
    }
}
