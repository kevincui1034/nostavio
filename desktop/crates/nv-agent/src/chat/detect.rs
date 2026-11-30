//! Finding the agent CLIs on this PC (`nostavio-chat-permissions.md` §9.2, §9.5): Codex CLI,
//! OpenCode and Gemini CLI (Claude Code has its own probe, `crate::cli`).
//!
//! For each: the program on PATH (absolute folders only) or in its documented install folder,
//! never the current directory or a chat's folder; an npm shim resolved to the real program
//! ([`super::launch::launcher_for`]); `--version` with a three-second limit (no answer: not
//! detected); the documented sign-in check where one exists (`codex login status` exit code,
//! `opencode auth list --format json`; Gemini CLI has none: `unknown`); the model list where
//! documented (`opencode models`; `codex debug models --bundled` when it answers in time with
//! JSON, else a short built-in list; Gemini's aliases). Every probe runs with the clean
//! environment, stdin closed, in the system's temp folder, and is killed (its whole tree) at
//! its limit. Nothing is downloaded or installed and no model is called; no agent's own files
//! are read.

use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use nv_core::{AgentInfo, AgentKind, ModelChoice, SignedIn};
use serde_json::Value;

use super::agents::{adapter, opencode_major};
use super::child_env;
use super::launch::{Launcher, launcher_for, path_dirs, valid_model_id};
use crate::{AgentError, Result};

/// `--version`'s limit.
pub const VERSION_TIMEOUT: Duration = Duration::from_secs(3);
/// The sign-in check's and the model list's limit (OpenCode starts a private server for each).
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(6);
/// Most models offered per agent.
pub const MAX_MODELS: usize = 200;

/// Where to look, and the limits (tests point it at a temp PATH and shorten nothing else).
#[derive(Debug, Clone, Default)]
pub struct DetectEnv {
    pub path_var: Option<OsString>,
    pub home: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
    pub version_timeout: Duration,
    pub check_timeout: Duration,
    /// Values that must never reach a probe's environment (the host's local token).
    pub secrets: Vec<String>,
}

impl DetectEnv {
    /// This process's PATH and folders.
    pub fn from_process(secrets: Vec<String>) -> DetectEnv {
        let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
        DetectEnv {
            path_var: std::env::var_os("PATH"),
            home: var("USERPROFILE").or_else(|| var("HOME")),
            appdata: var("APPDATA"),
            local_appdata: var("LOCALAPPDATA"),
            version_timeout: VERSION_TIMEOUT,
            check_timeout: CHECK_TIMEOUT,
            secrets,
        }
    }

    /// Only the given PATH (no install folders): tests.
    pub fn only_path(path_var: OsString) -> DetectEnv {
        DetectEnv {
            path_var: Some(path_var),
            version_timeout: VERSION_TIMEOUT,
            check_timeout: CHECK_TIMEOUT,
            ..DetectEnv::default()
        }
    }
}

/// One agent found, with how to start it (never sent to clients).
#[derive(Debug, Clone, PartialEq)]
pub struct Detected {
    pub info: AgentInfo,
    pub launcher: Launcher,
}

/// The command's name (`codex`, `opencode`, `gemini`, `claude`).
pub fn command_name(kind: AgentKind) -> &'static str {
    kind.as_str()
}

/// The documented install folders beyond PATH.
pub fn install_dirs(kind: AgentKind, env: &DetectEnv) -> Vec<PathBuf> {
    let mut d = Vec::new();
    let npm = env.appdata.as_ref().map(|a| a.join("npm"));
    match kind {
        AgentKind::Codex => {
            // The standalone installer's `CODEX_INSTALL_DIR` default on Windows.
            if let Some(l) = &env.local_appdata {
                d.push(l.join("Programs").join("OpenAI").join("Codex").join("bin"));
            }
            d.extend(npm);
        }
        AgentKind::Opencode => {
            // The install script's folder.
            if let Some(h) = &env.home {
                d.push(h.join(".opencode").join("bin"));
            }
            d.extend(npm);
        }
        AgentKind::Gemini | AgentKind::Claude => d.extend(npm),
    }
    if cfg!(unix) {
        // The macOS port: Homebrew, `~/.local/bin`, npm's user prefix and the node managers'
        // folders (`crate::cli::unix_tool_dirs`), after the agent's own installer folder.
        for p in crate::cli::unix_tool_dirs(env.home.as_deref()) {
            if !d.contains(&p) {
                d.push(p);
            }
        }
    }
    d.into_iter().filter(|p| p.is_absolute()).collect()
}

/// File names tried in each folder, in order.
fn file_names(kind: AgentKind) -> Vec<String> {
    let n = command_name(kind);
    if cfg!(windows) {
        vec![format!("{n}.exe"), format!("{n}.cmd"), format!("{n}.ps1")]
    } else {
        vec![n.to_string()]
    }
}

/// The first candidate (PATH, then the install folders) that starts without a shell.
pub fn find_launcher(kind: AgentKind, env: &DetectEnv) -> Option<Launcher> {
    let mut dirs = path_dirs(env.path_var.as_deref());
    dirs.extend(install_dirs(kind, env));
    let package = adapter(kind).npm_package();
    for d in dirs {
        for name in file_names(kind) {
            let p = d.join(&name);
            if !p.is_file() {
                continue;
            }
            if let Some(l) = launcher_for(&p, package, env.path_var.as_deref())
                && l.is_safe()
            {
                return Some(l);
            }
        }
    }
    None
}

/// Kill a probe and everything it started (Unix: its process group and descendants,
/// [`crate::proc_group::kill_tree`]).
fn kill_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    crate::proc_group::kill_tree(child.id());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("taskkill");
        c.args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(crate::cli::CREATE_NO_WINDOW);
        if let Ok(mut k) = c.spawn() {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                if let Ok(Some(_)) = k.try_wait() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Run `launcher args` with a limit: stdin closed, the clean environment, the temp folder.
/// Returns stdout (at most 1 MB) and the exit code; an error when it could not start or did
/// not finish in time (it is then killed).
pub fn probe(
    launcher: &Launcher,
    args: &[&str],
    timeout: Duration,
    secrets: &[String],
) -> Result<(String, Option<i32>)> {
    probe_in(
        launcher,
        args,
        &ProbeRun {
            timeout,
            secrets,
            extra_env: &[],
            cwd: &std::env::temp_dir(),
            max_bytes: 1024 * 1024,
        },
    )
}

/// How [`probe_in`] runs a program.
pub struct ProbeRun<'a> {
    pub timeout: Duration,
    /// Values that must never reach the child's environment.
    pub secrets: &'a [String],
    /// Variables set on top of the clean environment (a name already there is replaced).
    pub extra_env: &'a [(OsString, OsString)],
    /// The folder it runs in.
    pub cwd: &'a std::path::Path,
    /// The most stdout kept.
    pub max_bytes: u64,
}

/// [`probe`] with its folder, extra variables and output cap chosen by the caller (round 6:
/// Codex's bundled model catalog, read under an empty `CODEX_HOME`, is close to 1 MB).
pub fn probe_in(
    launcher: &Launcher,
    args: &[&str],
    run: &ProbeRun<'_>,
) -> Result<(String, Option<i32>)> {
    let ProbeRun {
        timeout,
        secrets,
        extra_env,
        cwd,
        max_bytes,
    } = *run;
    if !launcher.is_safe() {
        return Err(AgentError::Spawn("not a program Nostavio starts".into()));
    }
    let argv = launcher.argv(&args.iter().map(|s| (*s).to_string()).collect::<Vec<_>>());
    let mut env = child_env(std::env::vars_os(), secrets);
    for (k, v) in extra_env {
        env.retain(|(name, _)| {
            !name
                .to_string_lossy()
                .eq_ignore_ascii_case(&k.to_string_lossy())
        });
        env.push((k.clone(), v.clone()));
    }
    let mut cmd = Command::new(&launcher.program);
    cmd.args(&argv)
        .current_dir(cwd)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::cli::CREATE_NO_WINDOW);
    }
    crate::proc_group::own_group_std(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => AgentError::NotFound,
        _ => AgentError::Spawn(e.to_string()),
    })?;
    let stdout = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(out) = stdout {
            let mut bytes = Vec::new();
            let _ = out.take(max_bytes).read_to_end(&mut bytes);
            s = String::from_utf8_lossy(&bytes).into_owned();
        }
        let _ = tx.send(s);
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {}
            Err(e) => {
                kill_tree(&mut child);
                return Err(AgentError::Spawn(e.to_string()));
            }
        }
        if start.elapsed() > timeout {
            kill_tree(&mut child);
            return Err(AgentError::Spawn(format!(
                "`{}` did not answer within {}s",
                args.join(" "),
                timeout.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // A grandchild still holding stdout must not hold the probe.
    let out = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Ok((out, status.code()))
}

fn default_choice() -> ModelChoice {
    ModelChoice {
        id: String::new(),
        label: "Default".into(),
    }
}

fn choice(id: &str, label: &str) -> ModelChoice {
    ModelChoice {
        id: id.to_string(),
        label: if label.trim().is_empty() {
            id.to_string()
        } else {
            label.trim().to_string()
        },
    }
}

/// The models offered when a list cannot be read: the agent's own default first.
fn with_default(mut models: Vec<ModelChoice>) -> Vec<ModelChoice> {
    let mut seen = std::collections::HashSet::new();
    models.retain(|m| valid_model_id(&m.id) && seen.insert(m.id.clone()));
    models.truncate(MAX_MODELS);
    let mut out = vec![default_choice()];
    out.extend(models);
    out
}

/// Codex CLI's short built-in list (its docs' recommended models, 2026-11-25), used when
/// `codex debug models` does not answer with JSON in time.
pub const CODEX_MODELS: &[&str] = &[
    "gpt-6.2-sol",
    "gpt-6.2-astra",
    "gpt-6.1-terra",
    "gpt-6-luna",
];

/// Gemini CLI's documented model aliases.
pub const GEMINI_MODELS: &[&str] = &["auto", "pro", "flash", "flash-lite"];

/// `codex debug models` output (its shape is not documented: an array, or an object with a
/// `models` array, of strings or objects with `slug` / `id` / `model`, and a display name).
pub fn parse_codex_models(stdout: &str) -> Option<Vec<ModelChoice>> {
    let v: Value = serde_json::from_str(stdout.trim()).ok()?;
    let list = match &v {
        Value::Array(a) => a.clone(),
        Value::Object(m) => m
            .get("models")
            .or_else(|| m.get("data"))
            .and_then(Value::as_array)
            .cloned()?,
        _ => return None,
    };
    let out: Vec<ModelChoice> = list
        .iter()
        .filter_map(|e| match e {
            Value::String(s) => Some(choice(s, s)),
            Value::Object(_) => {
                let id = ["slug", "id", "model"]
                    .iter()
                    .find_map(|k| e.get(*k).and_then(Value::as_str))?;
                let label = ["display_name", "displayName", "name"]
                    .iter()
                    .find_map(|k| e.get(*k).and_then(Value::as_str))
                    .unwrap_or(id);
                Some(choice(id, label))
            }
            _ => None,
        })
        .filter(|m| valid_model_id(&m.id))
        .collect();
    (!out.is_empty()).then_some(out)
}

/// `opencode models`: one `provider/model` per line.
pub fn parse_opencode_models(stdout: &str) -> Vec<ModelChoice> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|l| l.contains('/') && valid_model_id(l))
        .map(|l| choice(l, l))
        .collect()
}

/// `opencode auth list --format json`: the integrations with a connection. Any: signed in.
pub fn parse_opencode_auth(stdout: &str) -> SignedIn {
    match serde_json::from_str::<Value>(stdout.trim()) {
        Ok(Value::Array(a)) if a.is_empty() => SignedIn::No,
        Ok(Value::Array(_)) => SignedIn::Yes,
        _ => SignedIn::Unknown,
    }
}

fn base_info(kind: AgentKind, version: Option<String>) -> AgentInfo {
    AgentInfo {
        kind,
        name: kind.display_name().to_string(),
        version,
        signed_in: SignedIn::Unknown,
        models: vec![default_choice()],
        default_model: String::new(),
        caps: kind.caps(),
        preset_notes: kind.preset_notes(),
        note: kind.caution().map(str::to_string),
        can_start: true,
        tasks: kind.task_caps(),
        check: None,
    }
}

/// What OpenCode 1 reads as (its JSON events are not the ones read here).
pub const OPENCODE_V1_NOTE: &str = "OpenCode 1 is not supported yet; update OpenCode";
/// An OpenCode whose version did not read.
pub const OPENCODE_UNKNOWN_NOTE: &str =
    "Nostavio could not read this OpenCode's version, so it is not offered; update OpenCode";

/// Detect one agent (Codex CLI, OpenCode, Gemini CLI). `None`: not installed, or it did not
/// answer `--version` in time.
pub fn detect(kind: AgentKind, env: &DetectEnv) -> Option<Detected> {
    if kind == AgentKind::Claude {
        return None;
    }
    let launcher = find_launcher(kind, env)?;
    let (out, _code) = match probe(&launcher, &["--version"], env.version_timeout, &env.secrets) {
        Ok(v) => v,
        Err(e) => {
            tracing::info!(agent = %kind, "not offered: {e}");
            return None;
        }
    };
    let version = crate::cli::parse_version(&out);
    let mut info = base_info(kind, version.clone());
    let check = |args: &[&str], t: Duration| probe(&launcher, args, t, &env.secrets);
    match kind {
        AgentKind::Codex => {
            info.signed_in = match check(&["login", "status"], env.check_timeout) {
                Ok((_, Some(0))) => SignedIn::Yes,
                Ok((_, Some(_))) => SignedIn::No,
                _ => SignedIn::Unknown,
            };
            let listed = check(&["debug", "models", "--bundled"], env.version_timeout)
                .ok()
                .filter(|(_, code)| *code == Some(0))
                .and_then(|(out, _)| parse_codex_models(&out));
            info.models = with_default(
                listed.unwrap_or_else(|| CODEX_MODELS.iter().map(|m| choice(m, m)).collect()),
            );
        }
        AgentKind::Opencode => match version.as_deref().and_then(opencode_major) {
            Some(major) if major >= 2 => {
                info.signed_in = match check(
                    &["auth", "list", "--format", "json", "--standalone"],
                    env.check_timeout,
                ) {
                    Ok((out, Some(0))) => parse_opencode_auth(&out),
                    _ => SignedIn::Unknown,
                };
                let listed = check(&["models", "--standalone"], env.check_timeout)
                    .ok()
                    .filter(|(_, code)| *code == Some(0))
                    .map(|(out, _)| parse_opencode_models(&out))
                    .unwrap_or_default();
                info.models = with_default(listed);
            }
            Some(_) => {
                info.note = Some(OPENCODE_V1_NOTE.into());
                info.can_start = false;
            }
            None => {
                info.note = Some(OPENCODE_UNKNOWN_NOTE.into());
                info.can_start = false;
            }
        },
        AgentKind::Gemini => {
            info.models = with_default(GEMINI_MODELS.iter().map(|m| choice(m, m)).collect());
        }
        AgentKind::Claude => return None,
    }
    if !info.can_start {
        // Not a chat agent here, so not an automation agent either.
        let why = info.note.clone().unwrap_or_default();
        info.tasks = nv_core::TaskCaps {
            text: nv_core::Capability::unavailable(&why),
            form_fill: nv_core::Capability::unavailable(&why),
        };
    }
    Some(Detected { info, launcher })
}

/// Detect every agent in `kinds` (Claude Code skipped), at once, in `AgentKind::ALL` order.
pub fn detect_all(kinds: &[AgentKind], env: &DetectEnv) -> Vec<Detected> {
    let handles: Vec<_> = kinds
        .iter()
        .copied()
        .filter(|k| *k != AgentKind::Claude)
        .map(|k| {
            let env = env.clone();
            std::thread::spawn(move || detect(k, &env))
        })
        .collect();
    let mut out: Vec<Detected> = handles
        .into_iter()
        .filter_map(|h| h.join().ok().flatten())
        .collect();
    out.sort_by_key(|d| d.info.kind);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_lists() {
        let codex = parse_codex_models(
            r#"{"models":[{"slug":"gpt-6.2-sol","display_name":"GPT-6.2 Sol"},{"slug":"bad name"},"gpt-6-luna"]}"#,
        );
        assert_eq!(
            codex,
            Some(vec![
                choice("gpt-6.2-sol", "GPT-6.2 Sol"),
                choice("gpt-6-luna", "gpt-6-luna")
            ])
        );
        assert_eq!(parse_codex_models("not json"), None);
        assert_eq!(parse_codex_models("[]"), None);
        let oc = parse_opencode_models("demo-provider/tidewatch-large\n\nnot a model\nx/y z\n");
        assert_eq!(oc, vec![choice("demo-provider/tidewatch-large", "")]);
        assert_eq!(
            parse_opencode_auth(r#"[{"id":"demo","connections":[{}]}]"#),
            SignedIn::Yes
        );
        assert_eq!(parse_opencode_auth("[]"), SignedIn::No);
        assert_eq!(
            parse_opencode_auth("No authenticated integrations"),
            SignedIn::Unknown
        );
        let m = with_default(vec![choice("a", "A"), choice("a", "A"), choice("b c", "")]);
        assert_eq!(m.len(), 2);
        assert!(m[0].id.is_empty());
    }

    #[test]
    fn install_folders() {
        let env = DetectEnv {
            home: Some(PathBuf::from(r"C:\Users\demo")),
            appdata: Some(PathBuf::from(r"C:\Users\demo\AppData\Roaming")),
            local_appdata: Some(PathBuf::from(r"C:\Users\demo\AppData\Local")),
            ..DetectEnv::default()
        };
        if cfg!(windows) {
            let codex = install_dirs(AgentKind::Codex, &env);
            assert!(codex[0].ends_with(r"Programs\OpenAI\Codex\bin"));
            assert!(codex[1].ends_with(r"Roaming\npm"));
            assert!(install_dirs(AgentKind::Opencode, &env)[0].ends_with(r".opencode\bin"));
        }
        let relative = DetectEnv {
            appdata: Some(PathBuf::from("relative")),
            ..DetectEnv::default()
        };
        let got = install_dirs(AgentKind::Gemini, &relative);
        assert!(got.iter().all(|p| p.is_absolute()), "{got:?}");
        if cfg!(windows) {
            assert!(got.is_empty());
        } else {
            // Only the system folders: nothing from the relative APPDATA.
            assert_eq!(got, crate::cli::unix_tool_dirs(None));
        }
    }

    #[test]
    fn mac_install_folders_come_after_the_agents_own() {
        let env = DetectEnv {
            home: Some(PathBuf::from("/Users/robin")),
            ..DetectEnv::default()
        };
        let opencode = install_dirs(AgentKind::Opencode, &env);
        if cfg!(unix) {
            assert_eq!(
                opencode[0],
                std::path::Path::new("/Users/robin/.opencode/bin")
            );
            for want in [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/Users/robin/.local/bin",
                "/Users/robin/.bun/bin",
            ] {
                assert!(opencode.contains(&PathBuf::from(want)), "{want}");
            }
        } else {
            // On Windows the list is what it always was.
            assert!(opencode.iter().all(|p| !p.starts_with("/opt")));
        }
    }
}
