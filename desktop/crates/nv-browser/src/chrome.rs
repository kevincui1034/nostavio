//! Find and launch Chrome with the dedicated profile. Owner: nv-browser.
//!
//! - Chrome 136+ only opens the remote debugging port on a non-default `--user-data-dir`; this
//!   module refuses the browsers' default profiles outright.
//! - `--remote-debugging-port=0` lets Chrome pick a free port and write it, with the browser
//!   WebSocket path, to `<profile>\DevToolsActivePort`. Chrome binds that port on `127.0.0.1`
//!   only (checked with `netstat` on Chrome 157); `--remote-debugging-address` is never passed.
//! - No flag that weakens site isolation, web security or certificate checks is ever passed, and
//!   [`Chrome::launch_with_args`] refuses them in extra arguments.
//! - If a Chrome is already running on the profile with its DevTools port open, `launch` attaches
//!   to it instead of failing (see [`Chrome::attached`]).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::{BrowserError, Cdp};

/// Chrome's exit code when it handed its command line to an already running instance.
const EXIT_NOTIFIED_OTHER_PROCESS: i32 = 21;
const PORT_WAIT: Duration = Duration::from_secs(30);
const EXIT_WAIT: Duration = Duration::from_secs(10);
const SWEEP_WAIT: Duration = Duration::from_secs(6);

/// Flags never passed to the dedicated browser (prefix match, case-insensitive).
const REFUSED_FLAGS: &[&str] = &[
    "--disable-web-security",
    "--disable-site-isolation",
    "--disable-features",
    "--ignore-certificate-errors",
    "--ignore-urlfetcher-cert-requests",
    "--allow-insecure-localhost",
    "--allow-running-insecure-content",
    "--remote-debugging-address",
    "--remote-debugging-port",
    "--remote-debugging-pipe",
    "--remote-allow-origins",
    "--user-data-dir",
    "--load-extension",
    "--disable-extensions-except",
    "--no-sandbox",
    "--disable-popup-blocking",
    "--test-type",
    "--unsafely-treat-insecure-origin-as-secure",
    "--user-agent",
    "--proxy-server",
    "--host-resolver-rules",
];

/// The one `--host-resolver-rules` value allowed (it only takes resolution away): no name
/// resolves, except that `127.0.0.1` stays itself. Used by loopback-only mode.
pub const LOOPBACK_RESOLVER_RULE: &str =
    "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1";

/// The dedicated profile: `<data dir>\chrome-profile`. Chrome 136+ only allows the debugging
/// port on a non-default profile; this is that profile.
pub fn profile_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("chrome-profile")
}

/// `chrome.exe` from the usual install locations and the registry `App Paths` key.
pub fn find_chrome() -> crate::Result<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    {
        for var in [
            "LOCALAPPDATA",
            "PROGRAMFILES",
            "ProgramW6432",
            "PROGRAMFILES(X86)",
        ] {
            if let Some(base) = std::env::var_os(var) {
                candidates.push(PathBuf::from(base).join(r"Google\Chrome\Application\chrome.exe"));
            }
        }
        candidates.extend(app_paths("chrome.exe"));
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        candidates.extend(unix_chrome_candidates(home.as_deref()));
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .ok_or(BrowserError::ChromeNotFound)
}

/// Where Chrome is on a Mac (`/Applications`, then the user's own `~/Applications`, where an
/// install without administrator rights goes) and on Linux. Pure.
pub fn unix_chrome_candidates(home: Option<&Path>) -> Vec<PathBuf> {
    const APP: &str = "Google Chrome.app/Contents/MacOS/Google Chrome";
    let mut out = vec![Path::new("/Applications").join(APP)];
    if let Some(h) = home.filter(|h| h.has_root()) {
        out.push(h.join("Applications").join(APP));
    }
    out.extend(
        [
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/opt/google/chrome/chrome",
        ]
        .map(PathBuf::from),
    );
    out
}

/// Edge on a Mac (`/Applications`, then `~/Applications`) and on Linux. Pure.
pub fn unix_edge_candidates(home: Option<&Path>) -> Vec<PathBuf> {
    const APP: &str = "Microsoft Edge.app/Contents/MacOS/Microsoft Edge";
    let mut out = vec![Path::new("/Applications").join(APP)];
    if let Some(h) = home.filter(|h| h.has_root()) {
        out.push(h.join("Applications").join(APP));
    }
    out.push(PathBuf::from("/usr/bin/microsoft-edge"));
    out
}

/// `msedge.exe`, for when the user asks for Edge instead of Chrome.
pub fn find_edge() -> crate::Result<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    {
        for var in [
            "PROGRAMFILES(X86)",
            "PROGRAMFILES",
            "ProgramW6432",
            "LOCALAPPDATA",
        ] {
            if let Some(base) = std::env::var_os(var) {
                candidates.push(PathBuf::from(base).join(r"Microsoft\Edge\Application\msedge.exe"));
            }
        }
        candidates.extend(app_paths("msedge.exe"));
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        candidates.extend(unix_edge_candidates(home.as_deref()));
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .ok_or(BrowserError::ChromeNotFound)
}

/// Chrome, and Edge only when `allow_edge` is set and Chrome is missing.
pub fn find_browser(allow_edge: bool) -> crate::Result<PathBuf> {
    match find_chrome() {
        Ok(p) => Ok(p),
        Err(_) if allow_edge => find_edge(),
        Err(e) => Err(e),
    }
}

/// `HKCU` then `HKLM` `...\App Paths\<exe>` default values (read with `reg query`).
#[cfg(windows)]
fn app_paths(exe: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for hive in ["HKCU", "HKLM"] {
        let key = format!(r"{hive}\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
        let Ok(o) = quiet_output(Command::new("reg").args(["query", &key, "/ve"])).output() else {
            continue;
        };
        let text = String::from_utf8_lossy(&o.stdout);
        for line in text.lines() {
            for ty in ["REG_EXPAND_SZ", "REG_SZ"] {
                if let Some(i) = line.find(ty) {
                    let v = line[i + ty.len()..].trim().trim_matches('"');
                    if !v.is_empty() {
                        out.push(PathBuf::from(expand_env(v)));
                    }
                    break;
                }
            }
        }
    }
    out
}

#[cfg(windows)]
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) => {
                let name = &after[..b];
                out.push_str(&std::env::var(name).unwrap_or_default());
                rest = &after[b + 1..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The browsers' own default profiles, which must never be automated.
fn default_profiles() -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        for sub in [
            r"Google\Chrome\User Data",
            r"Google\Chrome Beta\User Data",
            r"Google\Chrome Dev\User Data",
            r"Google\Chrome SxS\User Data",
            r"Chromium\User Data",
            r"Microsoft\Edge\User Data",
            r"Microsoft\Edge Beta\User Data",
            r"Microsoft\Edge Dev\User Data",
        ] {
            out.push(local.join(sub));
        }
    }
    #[cfg(not(windows))]
    if let Some(home) = std::env::var_os("HOME") {
        out.extend(unix_default_profiles(Path::new(&home)));
    }
    out
}

/// The browsers' own user data folders on a Mac (every Chrome channel, Chrome for Testing,
/// Chromium, every Edge channel) and on Linux, under `home`. Every profile inside one is
/// refused ([`is_default_profile`]). Pure.
pub fn unix_default_profiles(home: &Path) -> Vec<PathBuf> {
    let support = home.join("Library").join("Application Support");
    let mut out: Vec<PathBuf> = [
        "Google/Chrome",
        "Google/Chrome Beta",
        "Google/Chrome Dev",
        "Google/Chrome Canary",
        "Google/Chrome for Testing",
        "Chromium",
        "Microsoft Edge",
        "Microsoft Edge Beta",
        "Microsoft Edge Dev",
        "Microsoft Edge Canary",
    ]
    .iter()
    .map(|rel| rel.split('/').fold(support.clone(), |p, s| p.join(s)))
    .collect();
    let config = home.join(".config");
    out.extend(
        [
            "google-chrome",
            "google-chrome-beta",
            "google-chrome-unstable",
            "chromium",
            "microsoft-edge",
            "microsoft-edge-beta",
            "microsoft-edge-dev",
        ]
        .iter()
        .map(|d| config.join(d)),
    );
    out
}

fn norm_path(p: &Path) -> String {
    let abs = std::fs::canonicalize(p)
        .ok()
        .or_else(|| std::path::absolute(p).ok())
        .unwrap_or_else(|| p.to_path_buf());
    let s = abs.to_string_lossy().replace('/', "\\").to_lowercase();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    s.trim_end_matches('\\').to_string()
}

/// `true` when `dir` is (or is inside) a browser's default user data folder.
pub fn is_default_profile(dir: &Path) -> bool {
    is_among(dir, &default_profiles())
}

/// `dir` is one of `profiles` or inside one (compared resolved, without case).
fn is_among(dir: &Path, profiles: &[PathBuf]) -> bool {
    let d = norm_path(dir);
    profiles.iter().any(|p| {
        let p = norm_path(p);
        d == p || d.starts_with(&format!("{p}\\"))
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChromeLaunch {
    pub exe: PathBuf,
    pub profile_dir: PathBuf,
    /// Only for loopback form-replica tests.
    pub headless: bool,
}

/// A running Chrome with a DevTools endpoint.
#[derive(Debug)]
pub struct Chrome {
    pub port: u16,
    /// `ws://127.0.0.1:<port>/devtools/browser/<id>`.
    pub browser_ws: String,
    /// The browser process this launch started. When Nostavio attached to a Chrome that was
    /// already running on the profile, this is the short-lived launcher that handed off to it
    /// (it has already exited) and [`Chrome::browser_pid`] is the real browser.
    pub child: std::process::Child,
    profile_dir: PathBuf,
    attached: bool,
    browser_pid: u32,
}

impl Chrome {
    /// Launch with `--user-data-dir`, `--remote-debugging-port=0`, wait for `DevToolsActivePort`.
    pub async fn launch(opts: &ChromeLaunch) -> crate::Result<Chrome> {
        Self::launch_with_args(opts, &[]).await
    }

    /// [`Chrome::launch`] with extra command-line flags (window placement and the like). Flags
    /// that weaken security, move the profile or change the debugging endpoint are refused.
    pub async fn launch_with_args(opts: &ChromeLaunch, extra: &[String]) -> crate::Result<Chrome> {
        if is_default_profile(&opts.profile_dir) {
            return Err(BrowserError::Launch(
                "refusing to use the browser's default profile".into(),
            ));
        }
        if let Some(bad) = extra.iter().find(|a| {
            let a = a.to_ascii_lowercase();
            let restricts_only = a == LOOPBACK_RESOLVER_RULE.to_ascii_lowercase();
            (REFUSED_FLAGS.iter().any(|f| a.starts_with(f)) && !restricts_only)
                || !a.starts_with("--")
        }) {
            return Err(BrowserError::Launch(format!("refused flag `{bad}`")));
        }
        if !opts.exe.is_file() {
            return Err(BrowserError::ChromeNotFound);
        }
        std::fs::create_dir_all(&opts.profile_dir)?;

        if let Some(chrome) = Self::try_attach(opts).await {
            return Ok(chrome);
        }
        // Whatever is left is stale (a crash or a kill): Chrome rewrites it on start.
        let port_file = opts.profile_dir.join("DevToolsActivePort");
        let _ = std::fs::remove_file(&port_file);

        let mut cmd = Command::new(&opts.exe);
        cmd.arg(format!("--user-data-dir={}", opts.profile_dir.display()))
            .arg("--remote-debugging-port=0")
            .arg("--no-first-run")
            .arg("--no-default-browser-check");
        if opts.headless {
            cmd.arg("--headless=new").arg("--window-size=1280,900");
        }
        cmd.args(extra).arg("about:blank");
        let mut child = quiet(&mut cmd)
            .spawn()
            .map_err(|e| BrowserError::Launch(e.to_string()))?;

        let started = Instant::now();
        let (port, path) = loop {
            if let Ok(found) = Self::read_devtools_port(&opts.profile_dir) {
                break found;
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(BrowserError::Launch(
                    if status.code() == Some(EXIT_NOTIFIED_OTHER_PROCESS) {
                        "a browser is already running on this profile without its DevTools \
                         port; close it and try again"
                            .to_string()
                    } else {
                        format!("the browser exited at start ({status})")
                    },
                ));
            }
            if started.elapsed() > PORT_WAIT {
                let _ = child.kill();
                let _ = child.wait();
                return Err(BrowserError::Timeout("DevToolsActivePort"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let browser_pid = child.id();
        Ok(Chrome {
            port,
            browser_ws: format!("ws://127.0.0.1:{port}{path}"),
            child,
            profile_dir: opts.profile_dir.clone(),
            attached: false,
            browser_pid,
        })
    }

    /// A Chrome already running on the profile with a live DevTools port.
    async fn try_attach(opts: &ChromeLaunch) -> Option<Chrome> {
        let (port, path) = Self::read_devtools_port(&opts.profile_dir).ok()?;
        let ws = format!("ws://127.0.0.1:{port}{path}");
        let cdp = Cdp::connect(&ws).await.ok()?;
        let version = cdp
            .call_timeout(
                "Browser.getVersion",
                json!({}),
                None,
                Duration::from_secs(5),
            )
            .await
            .ok()?;
        let pid = browser_pid_of(&cdp).await;
        cdp.close();
        let pid = pid?;
        let product = version
            .get("product")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        tracing::info!(%product, "attaching to the browser already running on the profile");
        // `Chrome::child` needs a process: start the launcher with no window; it hands its
        // command line to the running browser (which opens nothing) and exits with code 21.
        let mut child = quiet(
            Command::new(&opts.exe)
                .arg(format!("--user-data-dir={}", opts.profile_dir.display()))
                .arg("--no-startup-window"),
        )
        .spawn()
        .ok()?;
        let started = Instant::now();
        while child.try_wait().ok().flatten().is_none() {
            if started.elapsed() > EXIT_WAIT {
                let _ = child.kill();
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let _ = child.wait();
        Some(Chrome {
            port,
            browser_ws: ws,
            child,
            profile_dir: opts.profile_dir.clone(),
            attached: true,
            browser_pid: pid,
        })
    }

    /// Parse `<profile>\DevToolsActivePort`: line 1 the port, line 2 the browser path.
    pub fn read_devtools_port(profile_dir: &Path) -> crate::Result<(u16, String)> {
        let text = std::fs::read_to_string(profile_dir.join("DevToolsActivePort"))?;
        parse_devtools_port(&text)
    }

    /// `true` when this Chrome was already running and Nostavio attached to it.
    pub fn attached(&self) -> bool {
        self.attached
    }

    /// The browser process id.
    pub fn browser_pid(&self) -> u32 {
        self.browser_pid
    }

    /// The profile folder this browser runs on.
    pub fn profile_dir(&self) -> &Path {
        &self.profile_dir
    }

    /// Close the browser (`Browser.close`), wait for it to exit, then make sure no process is
    /// left on the profile: anything still running after a grace period is killed with its
    /// process tree. Closes an attached browser too (the profile is Nostavio's own).
    pub async fn shutdown(self) -> crate::Result<()> {
        let Chrome {
            browser_ws,
            mut child,
            profile_dir,
            attached,
            browser_pid,
            ..
        } = self;
        if let Ok(cdp) = Cdp::connect(&browser_ws).await {
            let _ = cdp
                .call_timeout("Browser.close", json!({}), None, Duration::from_secs(5))
                .await;
            cdp.close();
        }
        let started = Instant::now();
        loop {
            let exited = if attached {
                !pid_alive(browser_pid).await
            } else {
                child.try_wait().ok().flatten().is_some()
            };
            if exited {
                break;
            }
            if started.elapsed() > EXIT_WAIT {
                tracing::warn!("the browser did not exit; killing its process tree");
                kill_tree(browser_pid).await;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if !attached {
            let _ = child.kill();
        }
        let _ = child.wait();

        // Helpers (crashpad, utility processes) normally follow the browser out within a
        // second or two.
        let started = Instant::now();
        loop {
            let dir = profile_dir.clone();
            let left = tokio::task::spawn_blocking(move || profile_processes(&dir))
                .await
                .map_err(|e| BrowserError::Launch(e.to_string()))??;
            if left.is_empty() {
                break;
            }
            if started.elapsed() > SWEEP_WAIT {
                tracing::warn!(count = left.len(), "killing processes left on the profile");
                for pid in left {
                    kill_tree(pid).await;
                }
                break;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        Ok(())
    }
}

fn parse_devtools_port(text: &str) -> crate::Result<(u16, String)> {
    let mut lines = text.lines().map(str::trim);
    let port = lines
        .next()
        .and_then(|l| l.parse::<u16>().ok())
        .filter(|p| *p != 0);
    let path = lines.next().filter(|p| p.starts_with("/devtools/browser/"));
    match (port, path) {
        (Some(port), Some(path)) => Ok((port, path.to_string())),
        _ => Err(BrowserError::DevTools(
            "malformed DevToolsActivePort".into(),
        )),
    }
}

/// The browser process id, from `SystemInfo.getProcessInfo`.
async fn browser_pid_of(cdp: &Cdp) -> Option<u32> {
    let info = cdp
        .call_timeout(
            "SystemInfo.getProcessInfo",
            json!({}),
            None,
            Duration::from_secs(5),
        )
        .await
        .ok()?;
    info.get("processInfo")?
        .as_array()?
        .iter()
        .find(|p| p.get("type").and_then(Value::as_str) == Some("browser"))?
        .get("id")?
        .as_u64()
        .and_then(|id| u32::try_from(id).ok())
}

fn quiet(cmd: &mut Command) -> &mut Command {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn quiet_output(cmd: &mut Command) -> &mut Command {
    quiet(cmd).stdout(Stdio::piped())
}

/// How long the process list may take. Windows' process service can hang (a broken WMI
/// repository, a machine under load); the lookup then fails instead of blocking its caller.
const LIST_PROCESSES_LIMIT: Duration = Duration::from_secs(10);

/// Run `cmd` (its stdout piped, see [`quiet_output`]) and return what it wrote. A command that
/// has not ended within `limit` is killed and the call fails with `TimedOut`. Blocking.
fn output_within(cmd: &mut Command, limit: Duration) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut child = cmd.spawn()?;
    let mut stdout = child.stdout.take();
    // Read while it runs: a full pipe would otherwise stop the command from ever ending.
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(out) = stdout.as_mut() {
            let _ = out.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            ended => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match ended {
                    Err(e) => e,
                    Ok(_) => std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "the command did not end in time",
                    ),
                });
            }
        }
    }
    Ok(reader.join().unwrap_or_default())
}

/// `true` when `cmdline` runs on the profile `dirs` (one of its spellings).
fn cmdline_uses_profile(cmdline: &str, dirs: &[String]) -> bool {
    let line = cmdline.replace('/', "\\").to_lowercase();
    dirs.iter().filter(|d| !d.is_empty()).any(|d| {
        ["--user-data-dir=", "--user-data-dir=\""]
            .iter()
            .any(|prefix| {
                let needle = format!("{prefix}{d}");
                line.match_indices(&needle).any(|(i, m)| {
                    let rest = &line[i + m.len()..];
                    let rest = rest.strip_prefix('\\').unwrap_or(rest);
                    rest.is_empty() || rest.starts_with('"') || rest.starts_with(' ')
                })
            })
    })
}

/// Ids of every Chrome or Edge process running on `profile_dir` (matched by its
/// `--user-data-dir` argument, so a browser on any other profile is never listed). Blocks for
/// about a second on Windows (it asks WMI through PowerShell).
pub fn profile_processes(profile_dir: &Path) -> crate::Result<Vec<u32>> {
    let given = profile_dir
        .to_string_lossy()
        .replace('/', "\\")
        .to_lowercase()
        .trim_end_matches('\\')
        .to_string();
    let dirs = vec![given, norm_path(profile_dir)];
    if dirs.iter().all(|d| d.len() < 4) {
        return Err(BrowserError::Launch(
            "profile folder is too short to match".into(),
        ));
    }
    let out = list_processes()?;
    Ok(out
        .into_iter()
        .filter(|(_, cmd)| cmdline_uses_profile(cmd, &dirs))
        .map(|(pid, _)| pid)
        .collect())
}

/// Kill every process [`profile_processes`] lists (with its tree). Returns how many were found.
/// Blocking; meant for test guards and crash recovery.
pub fn kill_profile_processes(profile_dir: &Path) -> crate::Result<usize> {
    let pids = profile_processes(profile_dir)?;
    for pid in &pids {
        kill_tree_blocking(*pid);
    }
    Ok(pids.len())
}

#[cfg(windows)]
fn list_processes() -> crate::Result<Vec<(u32, String)>> {
    let script = "Get-CimInstance Win32_Process -Filter \"Name='chrome.exe' OR Name='msedge.exe'\" \
                  | ForEach-Object { \"$($_.ProcessId)`t$($_.CommandLine)\" }";
    let out = output_within(
        quiet_output(Command::new("powershell").args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ])),
        LIST_PROCESSES_LIMIT,
    )?;
    let text = String::from_utf8_lossy(&out);
    Ok(text
        .lines()
        .filter_map(|l| {
            let (pid, cmd) = l.split_once('\t')?;
            Some((pid.trim().parse().ok()?, cmd.to_string()))
        })
        .collect())
}

/// `ps`'s arguments: every process, its pid and whole command line (`-ww`: never cut to the
/// terminal's width, which on a Mac would cut off a long `--user-data-dir`).
pub const PS_ARGS: [&str; 3] = ["-ww", "-eo", "pid=,args="];

/// `ps -ww -eo pid=,args=` output as `(pid, command line)`. Pure.
pub fn parse_ps_args(text: &str) -> Vec<(u32, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim_start();
            let (pid, cmd) = l.split_once(' ')?;
            Some((pid.parse().ok()?, cmd.to_string()))
        })
        .collect()
}

#[cfg(not(windows))]
fn list_processes() -> crate::Result<Vec<(u32, String)>> {
    let out = output_within(
        quiet_output(Command::new("ps").args(PS_ARGS)),
        LIST_PROCESSES_LIMIT,
    )?;
    Ok(parse_ps_args(&String::from_utf8_lossy(&out)))
}

fn kill_tree_blocking(pid: u32) {
    #[cfg(windows)]
    let _ = quiet(Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"])).status();
    #[cfg(not(windows))]
    let _ = quiet(Command::new("kill").args(["-9", &pid.to_string()])).status();
}

async fn kill_tree(pid: u32) {
    let _ = tokio::task::spawn_blocking(move || kill_tree_blocking(pid)).await;
}

async fn pid_alive(pid: u32) -> bool {
    tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            let filter = format!("PID eq {pid}");
            match quiet_output(Command::new("tasklist").args(["/FI", &filter, "/NH", "/FO", "CSV"]))
                .output()
            {
                Ok(o) => String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")),
                Err(_) => false,
            }
        }
        #[cfg(not(windows))]
        {
            quiet(Command::new("kill").args(["-0", &pid.to_string()]))
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        }
    })
    .await
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in command: prints `hi`, or sleeps for 30 seconds.
    fn stand_in(sleeps: bool) -> Command {
        #[cfg(windows)]
        {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-NonInteractive", "-Command"]);
            c.arg(if sleeps { "Start-Sleep 30" } else { "'hi'" });
            c
        }
        #[cfg(not(windows))]
        {
            let mut c = Command::new("sh");
            c.args(["-c", if sleeps { "sleep 30" } else { "echo hi" }]);
            c
        }
    }

    #[test]
    fn a_command_that_ends_gives_its_output() {
        let out =
            output_within(quiet_output(&mut stand_in(false)), Duration::from_secs(60)).unwrap();
        assert_eq!(String::from_utf8_lossy(&out).trim(), "hi");
    }

    #[test]
    fn a_command_that_hangs_is_killed_at_the_limit() {
        let started = Instant::now();
        let err = output_within(
            quiet_output(&mut stand_in(true)),
            Duration::from_millis(1500),
        )
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        // Killed, not waited out.
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn parses_devtools_port() {
        let (port, path) = parse_devtools_port("57713\n/devtools/browser/2aaa623a-710b\n").unwrap();
        assert_eq!(port, 57713);
        assert_eq!(path, "/devtools/browser/2aaa623a-710b");
        assert!(parse_devtools_port("0\n/devtools/browser/x").is_err());
        assert!(parse_devtools_port("57713\n").is_err());
        assert!(parse_devtools_port("abc\n/devtools/browser/x").is_err());
    }

    #[test]
    fn matches_profile_argument_exactly() {
        let dirs = vec![r"c:\tmp\nv\prof1".to_string()];
        assert!(cmdline_uses_profile(
            r#""C:\chrome.exe" --type=renderer --user-data-dir="C:\tmp\nv\prof1" --x"#,
            &dirs
        ));
        assert!(cmdline_uses_profile(
            r#"chrome.exe --user-data-dir=C:\tmp\nv\prof1 --x"#,
            &dirs
        ));
        assert!(cmdline_uses_profile(
            r#"chrome.exe --user-data-dir=C:/tmp/nv/prof1"#,
            &dirs
        ));
        assert!(!cmdline_uses_profile(
            r#"chrome.exe --user-data-dir=C:\tmp\nv\prof10"#,
            &dirs
        ));
        assert!(!cmdline_uses_profile(
            r#"chrome.exe --type=renderer"#,
            &dirs
        ));
    }

    /// The macOS port (a security item): every Chrome channel's, Chromium's and Edge's own
    /// user data folder on a Mac (and Linux) is refused, with every profile inside it and in
    /// any letter case; Nostavio's own profile is not.
    #[test]
    fn refuses_every_mac_default_profile() {
        let home = Path::new("/Users/robin");
        let list = unix_default_profiles(home);
        let support = home.join("Library").join("Application Support");
        let want: Vec<PathBuf> = [
            support.join("Google").join("Chrome"),
            support.join("Google").join("Chrome Beta"),
            support.join("Google").join("Chrome Dev"),
            support.join("Google").join("Chrome Canary"),
            support.join("Google").join("Chrome for Testing"),
            support.join("Chromium"),
            support.join("Microsoft Edge"),
            support.join("Microsoft Edge Beta"),
            support.join("Microsoft Edge Dev"),
            support.join("Microsoft Edge Canary"),
            home.join(".config").join("google-chrome"),
            home.join(".config").join("google-chrome-beta"),
            home.join(".config").join("google-chrome-unstable"),
            home.join(".config").join("chromium"),
            home.join(".config").join("microsoft-edge"),
            home.join(".config").join("microsoft-edge-beta"),
            home.join(".config").join("microsoft-edge-dev"),
        ]
        .into();
        assert_eq!(list, want);
        for p in &want {
            assert!(is_among(p, &list), "{p:?}");
            assert!(is_among(&p.join("Default"), &list), "{p:?}/Default");
            assert!(is_among(&p.join("Profile 3"), &list), "{p:?}/Profile 3");
            let upper = PathBuf::from(p.to_string_lossy().to_uppercase());
            assert!(is_among(&upper, &list), "{upper:?}");
        }
        for fine in [
            support.join("Nostavio").join("chrome-profile"),
            support.join("Google").join("Chrome Helper"),
            support.join("Google"),
            home.to_path_buf(),
        ] {
            assert!(!is_among(&fine, &list), "{fine:?}");
        }
    }

    #[test]
    fn chrome_and_edge_are_looked_for_in_both_applications_folders() {
        let home = Path::new("/Users/robin");
        let c = unix_chrome_candidates(Some(home));
        assert_eq!(
            c[0],
            Path::new("/Applications").join("Google Chrome.app/Contents/MacOS/Google Chrome")
        );
        assert_eq!(
            c[1],
            home.join("Applications")
                .join("Google Chrome.app/Contents/MacOS/Google Chrome")
        );
        assert_eq!(unix_chrome_candidates(None).len(), c.len() - 1);
        let e = unix_edge_candidates(Some(home));
        assert!(e[1].starts_with(home.join("Applications")));
        assert!(
            unix_chrome_candidates(Some(Path::new("relative")))
                .iter()
                .all(|p| p.has_root())
        );
    }

    #[test]
    fn ps_lines_are_read_whole() {
        assert_eq!(PS_ARGS, ["-ww", "-eo", "pid=,args="]);
        let long = format!("--user-data-dir=/Users/robin/{}", "x".repeat(400));
        let text = format!(
            "  412 /Applications/Google Chrome.app/Contents/MacOS/Google Chrome {long} --no-first-run\n 9 /sbin/launchd\nbad line\n\n"
        );
        let got = parse_ps_args(&text);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, 412);
        assert!(got[0].1.ends_with("--no-first-run") && got[0].1.contains(&long));
        assert_eq!(got[1], (9, "/sbin/launchd".to_string()));
    }

    #[cfg(windows)]
    #[test]
    fn refuses_default_profiles() {
        let Some(local) = std::env::var_os("LOCALAPPDATA") else {
            return;
        };
        let local = PathBuf::from(local);
        assert!(is_default_profile(&local.join(r"Google\Chrome\User Data")));
        assert!(is_default_profile(
            &local.join(r"Google\Chrome\User Data\Profile 1")
        ));
        assert!(!is_default_profile(&local.join(r"Nostavio\chrome-profile")));
    }

    #[tokio::test]
    async fn launch_refuses_unsafe_flags_and_default_profile() {
        let opts = ChromeLaunch {
            exe: PathBuf::from("chrome.exe"),
            profile_dir: std::env::temp_dir().join("nv-browser-refuse"),
            headless: true,
        };
        for flag in [
            "--disable-web-security",
            "--remote-debugging-address=0.0.0.0",
            "about:blank",
        ] {
            let r = Chrome::launch_with_args(&opts, &[flag.to_string()]).await;
            assert!(matches!(r, Err(BrowserError::Launch(_))), "{flag}");
        }
        #[cfg(windows)]
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let opts = ChromeLaunch {
                profile_dir: PathBuf::from(local).join(r"Google\Chrome\User Data"),
                ..opts
            };
            assert!(matches!(
                Chrome::launch(&opts).await,
                Err(BrowserError::Launch(_))
            ));
        }
    }
}
