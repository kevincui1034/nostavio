//! The login shell's PATH (the macOS port, audit site 44).
//!
//! An app opened from Finder gets launchd's minimal PATH (`/usr/bin:/bin:/usr/sbin:/sbin`), so
//! Homebrew, npm's global folder and the node managers are invisible: no agent CLI, no `node`,
//! no `tailscale`, no TeX. At host start on macOS ([`apply_at_start`], called from `main`
//! before any other thread exists) the user's login shell is asked once for its PATH:
//!
//! - `$SHELL -l -c <PRINT>`: a login shell (it reads the user's own start-up files, as a
//!   terminal would), never interactive (no `-i`, stdin closed), in a process group of its own,
//!   killed with everything it started after [`CAPTURE_TIMEOUT`]. `<PRINT>` is a constant
//!   ([`print_command`]); no text from a job page, a chat or any other source is ever given to
//!   the shell. `$SHELL` must be an absolute path to one of [`CAPTURE_SHELLS`].
//! - The output is read defensively ([`parse_marked_path`]): only what stands between the
//!   markers, absolute entries without control characters, each once, a bounded count.
//! - The result ([`merged_path`]): the login shell's entries, then the process's own, then the
//!   usual Homebrew and user folders ([`FALLBACK_DIRS`]); on any failure the process's PATH plus
//!   those folders. It becomes this process's `PATH`, so every tool lookup and every child
//!   process (agents, probes, terminals, git) sees it.
//!
//! Elsewhere nothing happens. The pure parts are tested on every platform; the capture itself
//! is unverified on a Mac.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Marks the start of the PATH in the shell's output.
pub const START: &str = "__NOSTAVIO_PATH_START__";
/// Marks its end.
pub const END: &str = "__NOSTAVIO_PATH_END__";
/// How long the login shell may take.
pub const CAPTURE_TIMEOUT: Duration = Duration::from_secs(4);
/// The most output read from it.
pub const MAX_OUTPUT: u64 = 256 * 1024;
/// The most PATH entries kept.
pub const MAX_ENTRIES: usize = 256;
/// The longest PATH entry kept.
pub const MAX_ENTRY: usize = 1024;

/// Login shells whose PATH is captured (`csh` and `tcsh` are left out: `-l` must be their only
/// option there).
pub const CAPTURE_SHELLS: &[&str] = &["zsh", "bash", "sh", "dash", "ksh", "fish"];

/// Folders added after the captured PATH (and used when nothing could be captured): Homebrew on
/// Apple silicon and Intel, the system folders, then the user's own `~/.local/bin`.
pub const FALLBACK_DIRS: &[&str] = &[
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
];

/// The shell to ask: `$SHELL` when it is an absolute path named in [`CAPTURE_SHELLS`] (`None`
/// otherwise: the fallback PATH is used).
pub fn capture_shell(shell_env: Option<&Path>) -> Option<PathBuf> {
    let s = shell_env?;
    let name = s.file_name()?.to_str()?;
    (s.has_root() && CAPTURE_SHELLS.contains(&name)).then(|| s.to_path_buf())
}

/// The fixed command line given to `<shell> -l -c`: print the PATH between the markers. fish
/// keeps PATH as a list, so it is joined with `:` there.
pub fn print_command(shell_name: &str) -> String {
    if shell_name == "fish" {
        format!("printf '%s%s%s\\n' '{START}' (string join : $PATH) '{END}'")
    } else {
        format!("printf '%s%s%s\\n' '{START}' \"$PATH\" '{END}'")
    }
}

/// The PATH entries between the last [`START`] and the [`END`] after it (start-up files may
/// print anything before or after). `None` when the markers are missing or nothing usable is
/// between them. Kept: entries that start with `/`, hold no control character and are at most
/// [`MAX_ENTRY`] long, each once, at most [`MAX_ENTRIES`].
pub fn parse_marked_path(stdout: &str) -> Option<Vec<PathBuf>> {
    let from = stdout.rfind(START)? + START.len();
    let rest = &stdout[from..];
    let value = &rest[..rest.find(END)?];
    let mut out: Vec<PathBuf> = Vec::new();
    for e in value.split(':') {
        let ok = e.starts_with('/') && e.len() <= MAX_ENTRY && !e.chars().any(char::is_control);
        let trimmed = e.trim_end_matches('/');
        let p = PathBuf::from(if trimmed.is_empty() { "/" } else { trimmed });
        if ok && !out.contains(&p) {
            out.push(p);
            if out.len() == MAX_ENTRIES {
                break;
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The PATH the host uses: `login` (the captured entries) first, then the process's own
/// absolute entries, then [`FALLBACK_DIRS`] and `~/.local/bin`, each once.
pub fn merged_path(
    login: Option<&[PathBuf]>,
    process: Option<&OsStr>,
    home: Option<&Path>,
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if p.has_root() && !out.contains(&p) {
            out.push(p);
        }
    };
    for p in login.unwrap_or_default() {
        add(p.clone());
    }
    if let Some(proc_path) = process.and_then(OsStr::to_str) {
        for e in proc_path.split(':').filter(|e| !e.is_empty()) {
            add(PathBuf::from(e));
        }
    }
    for d in FALLBACK_DIRS {
        add(PathBuf::from(d));
    }
    if let Some(h) = home.filter(|h| h.has_root()) {
        add(h.join(".local").join("bin"));
    }
    out
}

/// Ask the login shell for its PATH (blocking, at most [`CAPTURE_TIMEOUT`]). `None` on any
/// failure. `Some(false)` in the second place: the output reader did not finish (the caller
/// must then not change the environment).
#[cfg(target_os = "macos")]
fn capture(shell: &Path) -> (Option<Vec<PathBuf>>, bool) {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let name = shell
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_string();
    let mut cmd = Command::new(shell);
    cmd.arg("-l")
        .arg("-c")
        .arg(print_command(&name))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("TERM", "dumb");
    nv_agent::proc_group::own_group_std(&mut cmd);
    let Ok(mut child) = cmd.spawn() else {
        return (None, true);
    };
    let stdout = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(out) = stdout {
            let _ = out.take(MAX_OUTPUT).read_to_end(&mut bytes);
        }
        let _ = tx.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    let start = std::time::Instant::now();
    let finished = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.success(),
            Ok(None) if start.elapsed() < CAPTURE_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                nv_agent::proc_group::kill_tree(child.id());
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let text = rx.recv_timeout(Duration::from_secs(1)).ok();
    let joined = text.is_some() && reader.join().is_ok();
    let parsed = text
        .filter(|_| finished)
        .and_then(|t| parse_marked_path(&t));
    (parsed, joined)
}

/// At host start on macOS, before any other thread exists: capture the login shell's PATH and
/// make the merged PATH this process's own (see the module docs). Logs only counts.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // `set_var` (setenv); see the SAFETY note.
pub fn apply_at_start() {
    let shell_env = std::env::var_os("SHELL");
    let process = std::env::var_os("PATH");
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let (captured, joined) = match capture_shell(shell_env.as_deref().map(Path::new)) {
        Some(shell) => capture(&shell),
        None => (None, true),
    };
    if !joined {
        tracing::warn!("the login shell's output reader did not finish; PATH left as it is");
        return;
    }
    let merged = merged_path(captured.as_deref(), process.as_deref(), home.as_deref());
    let Ok(value) = std::env::join_paths(&merged) else {
        tracing::warn!("the merged PATH could not be joined; PATH left as it is");
        return;
    };
    // SAFETY: called from `main` before the tokio runtime or any other thread is started (the
    // capture's reader thread has been joined above), so nothing reads the environment while
    // it changes.
    unsafe {
        std::env::set_var("PATH", &value);
    }
    tracing::info!(
        captured = captured.as_ref().map_or(0, Vec::len),
        entries = merged.len(),
        "PATH from the login shell"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(v: &[&str]) -> Vec<PathBuf> {
        v.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn only_known_login_shells_are_asked() {
        assert_eq!(
            capture_shell(Some(Path::new("/bin/zsh"))),
            Some(PathBuf::from("/bin/zsh"))
        );
        assert_eq!(
            capture_shell(Some(Path::new("/opt/homebrew/bin/fish"))),
            Some(PathBuf::from("/opt/homebrew/bin/fish"))
        );
        for no in [
            None,
            Some("zsh"),
            Some("bin/bash"),
            Some("/bin/tcsh"),
            Some("/usr/bin/python3"),
            Some("/tmp/zsh-but-not"),
        ] {
            assert_eq!(capture_shell(no.map(Path::new)), None, "{no:?}");
        }
    }

    #[test]
    fn the_command_is_fixed_text() {
        let sh = print_command("zsh");
        assert_eq!(
            sh,
            "printf '%s%s%s\\n' '__NOSTAVIO_PATH_START__' \"$PATH\" '__NOSTAVIO_PATH_END__'"
        );
        assert!(print_command("fish").contains("(string join : $PATH)"));
        // Whatever the name, nothing but the two forms.
        assert_eq!(print_command("$(evil)"), sh);
    }

    #[test]
    fn the_marked_path_is_read_defensively() {
        let out = format!(
            "Last login: fictional\nwelcome!\n{START}/opt/homebrew/bin:/usr/bin:/Users/robin/.local/bin/::relative:/usr/bin:/Users/robin/My Tools/bin:/bad\u{1b}[0m:/{END}\ntrailing noise\n"
        );
        assert_eq!(
            parse_marked_path(&out).unwrap(),
            paths(&[
                "/opt/homebrew/bin",
                "/usr/bin",
                "/Users/robin/.local/bin",
                "/Users/robin/My Tools/bin",
                "/",
            ])
        );
        // The last start marker wins (a start-up file that echoes the command line).
        let twice = format!("{START}/fake{END}\n{START}/real{END}");
        assert_eq!(parse_marked_path(&twice).unwrap(), paths(&["/real"]));
        for bad in [
            String::new(),
            "/usr/bin:/bin".to_string(),
            format!("{START}/usr/bin"),
            format!("{START}{END}"),
            format!("{START}relative:also{END}"),
            format!("{END}{START}"),
        ] {
            assert_eq!(parse_marked_path(&bad), None, "{bad:?}");
        }
        let many = (0..1000)
            .map(|i| format!("/d{i}"))
            .collect::<Vec<_>>()
            .join(":");
        assert_eq!(
            parse_marked_path(&format!("{START}{many}{END}"))
                .unwrap()
                .len(),
            MAX_ENTRIES
        );
        let long = format!("/{}", "a".repeat(MAX_ENTRY));
        assert_eq!(
            parse_marked_path(&format!("{START}{long}:/ok{END}")).unwrap(),
            paths(&["/ok"])
        );
    }

    #[test]
    fn the_merged_path_puts_the_login_shell_first() {
        let login = paths(&[
            "/Users/robin/.nvm/versions/node/v22.11.0/bin",
            "/opt/homebrew/bin",
        ]);
        let finder = OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin");
        let m = merged_path(Some(&login), Some(finder), Some(Path::new("/Users/robin")));
        assert_eq!(
            m,
            paths(&[
                "/Users/robin/.nvm/versions/node/v22.11.0/bin",
                "/opt/homebrew/bin",
                "/usr/bin",
                "/bin",
                "/usr/sbin",
                "/sbin",
                "/opt/homebrew/sbin",
                "/usr/local/bin",
            ])
            .into_iter()
            .chain([Path::new("/Users/robin").join(".local").join("bin")])
            .collect::<Vec<_>>()
        );
        // Nothing captured: the process's PATH, then the usual folders.
        let fb = merged_path(None, Some(finder), None);
        assert_eq!(fb[..4], paths(&["/usr/bin", "/bin", "/usr/sbin", "/sbin"]));
        assert!(fb.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(fb.contains(&PathBuf::from("/usr/local/bin")));
        assert_eq!(merged_path(None, None, None).len(), FALLBACK_DIRS.len());
        // Relative entries never come in.
        let odd = merged_path(None, Some(OsStr::new(".:bin:/ok")), Some(Path::new("rel")));
        assert!(odd.iter().all(|p| p.has_root()));
        assert!(odd.contains(&PathBuf::from("/ok")));
    }
}
