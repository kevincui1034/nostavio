//! Detection against `fake-agent-chat` copies on a temp PATH (never the real CLIs, never the
//! real PATH): present, absent, hung past the limit, a `.cmd` shim resolved without `cmd.exe`
//! (to an `.exe`, and to `node` with its script), a version line that does not parse,
//! OpenCode 1, sign-in and model lists. Fictional content only.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: helpers fail loudly

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use nv_agent::chat::detect::*;
use nv_core::{AgentKind, SignedIn};
use serde_json::{Value, json};

fn fake() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-agent-chat"))
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn config(dir: &Path, v: Value) {
    std::fs::write(dir.join("fake-agent.json"), v.to_string()).unwrap();
}

fn probes(path: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| {
            v["probe"].as_array().map(|a| {
                a.iter()
                    .map(|x| x.as_str().unwrap_or("").to_string())
                    .collect()
            })
        })
        .collect()
}

fn env_for(dirs: &[&Path]) -> DetectEnv {
    let path: OsString = std::env::join_paths(dirs).unwrap();
    DetectEnv::only_path(path)
}

#[test]
fn present_absent_and_signed_in() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(fake(), dir.path().join(exe("codex"))).unwrap();
    let rec = dir.path().join("probes.jsonl");
    config(dir.path(), json!({ "codex": { "record": rec } }));
    let d = detect(AgentKind::Codex, &env_for(&[dir.path()])).unwrap();
    assert_eq!(d.info.kind, AgentKind::Codex);
    assert_eq!(d.info.name, "Codex CLI");
    assert_eq!(d.info.version.as_deref(), Some("0.160.0"));
    assert_eq!(d.info.signed_in, SignedIn::Yes);
    assert_eq!(
        d.info
            .models
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["", "gpt-fake-1"]
    );
    assert_eq!(d.info.models[1].label, "GPT Fake 1");
    assert!(d.info.can_start && d.info.note.is_none());
    assert!(!d.info.caps.permission_cards);
    assert_eq!(d.launcher.program, dir.path().join(exe("codex")));
    assert_eq!(
        probes(&rec),
        [
            vec!["--version".to_string()],
            vec!["login".into(), "status".into()],
            vec!["debug".into(), "models".into(), "--bundled".into()],
        ],
        "the documented checks only: no turn, no model call"
    );
    // Absent: only the folders given are searched.
    let empty = tempfile::tempdir().unwrap();
    assert!(detect(AgentKind::Codex, &env_for(&[empty.path()])).is_none());
    assert!(detect(AgentKind::Gemini, &env_for(&[dir.path()])).is_none());
    // Signed out, and a model list that is not JSON: the built-in list.
    config(
        dir.path(),
        json!({ "codex": { "login": 1, "models": "not json" } }),
    );
    let d = detect(AgentKind::Codex, &env_for(&[dir.path()])).unwrap();
    assert_eq!(d.info.signed_in, SignedIn::No);
    assert_eq!(d.info.models[1].id, CODEX_MODELS[0]);
    assert_eq!(d.info.models.len(), CODEX_MODELS.len() + 1);
}

#[test]
fn a_hung_agent_is_not_offered() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(fake(), dir.path().join(exe("gemini"))).unwrap();
    config(dir.path(), json!({ "gemini": { "hang": "version" } }));
    let mut env = env_for(&[dir.path()]);
    env.version_timeout = Duration::from_millis(1500);
    let start = Instant::now();
    assert!(detect(AgentKind::Gemini, &env).is_none());
    assert!(
        start.elapsed() < Duration::from_secs(12),
        "{:?}",
        start.elapsed()
    );
    // A sign-in check that hangs is `unknown`, not a missing agent.
    config(dir.path(), json!({ "opencode": { "hang": "auth" } }));
    std::fs::copy(fake(), dir.path().join(exe("opencode"))).unwrap();
    env.check_timeout = Duration::from_millis(1500);
    let d = detect(AgentKind::Opencode, &env).unwrap();
    assert_eq!(d.info.signed_in, SignedIn::Unknown);
    assert!(d.info.can_start);
}

#[cfg(windows)]
#[test]
fn cmd_shims_are_resolved_without_cmd_exe() {
    // An npm shim that launches node with the package's script (Gemini CLI's shape).
    let dir = tempfile::tempdir().unwrap();
    let script = dir
        .path()
        .join("node_modules")
        .join("@google")
        .join("gemini-cli")
        .join("dist")
        .join("index-gemini.js");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, b"// fictional").unwrap();
    std::fs::copy(fake(), dir.path().join("node.exe")).unwrap();
    std::fs::write(
        dir.path().join("gemini.cmd"),
        "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@google\\gemini-cli\\dist\\index-gemini.js\" %*\r\n",
    )
    .unwrap();
    let rec = dir.path().join("probes.jsonl");
    config(dir.path(), json!({ "gemini": { "record": rec } }));
    let d = detect(AgentKind::Gemini, &env_for(&[dir.path()])).unwrap();
    assert_eq!(d.launcher.program, dir.path().join("node.exe"));
    assert_eq!(d.launcher.prefix, [script.to_string_lossy().into_owned()]);
    assert_eq!(d.info.version.as_deref(), Some("0.30.0"));
    assert_eq!(d.info.signed_in, SignedIn::Unknown, "no documented check");
    assert_eq!(
        d.info
            .models
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["", "auto", "pro", "flash", "flash-lite"]
    );
    assert!(d.info.note.as_deref().is_some_and(|n| n.contains("terms")));
    assert_eq!(probes(&rec), [vec!["--version".to_string()]]);

    // A shim that launches its own `.exe` (Codex CLI's npm package, say).
    let dir2 = tempfile::tempdir().unwrap();
    let bin = dir2.path().join("node_modules\\@openai\\codex\\bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(fake(), bin.join("codex.exe")).unwrap();
    std::fs::write(
        dir2.path().join("codex.cmd"),
        "@ECHO off\r\n\"%~dp0\\node_modules\\@openai\\codex\\bin\\codex.exe\"   %*\r\n",
    )
    .unwrap();
    let d = detect(AgentKind::Codex, &env_for(&[dir2.path()])).unwrap();
    assert_eq!(d.launcher.program, bin.join("codex.exe"));
    assert!(d.launcher.prefix.is_empty());

    // A shim that names nothing that exists is not offered (it would need cmd.exe).
    let dir3 = tempfile::tempdir().unwrap();
    std::fs::write(
        dir3.path().join("opencode.cmd"),
        "@echo off\r\nexit /b 0\r\n",
    )
    .unwrap();
    assert!(detect(AgentKind::Opencode, &env_for(&[dir3.path()])).is_none());
}

#[test]
fn versions_that_do_not_read_and_opencode_1() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(fake(), dir.path().join(exe("gemini"))).unwrap();
    std::fs::copy(fake(), dir.path().join(exe("opencode"))).unwrap();
    let rec = dir.path().join("probes.jsonl");
    config(
        dir.path(),
        json!({
            "gemini": { "version": "gemini (fictional build)" },
            "opencode": { "version": "opencode 1.0.180", "record": rec },
        }),
    );
    let env = env_for(&[dir.path()]);
    let g = detect(AgentKind::Gemini, &env).unwrap();
    assert_eq!(g.info.version, None, "detected, version unknown");
    assert!(g.info.can_start);
    let o = detect(AgentKind::Opencode, &env).unwrap();
    assert_eq!(o.info.version.as_deref(), Some("1.0.180"));
    assert!(!o.info.can_start);
    assert_eq!(o.info.note.as_deref(), Some(OPENCODE_V1_NOTE));
    assert_eq!(
        probes(&rec),
        [vec!["--version".to_string()]],
        "no v2 checks on v1"
    );
    // OpenCode 2: signed in (an integration is connected) and its models.
    config(dir.path(), json!({ "opencode": { "record": rec } }));
    let o = detect(AgentKind::Opencode, &env).unwrap();
    assert!(o.info.can_start && o.info.note.is_none());
    assert_eq!(o.info.signed_in, SignedIn::Yes);
    assert_eq!(
        o.info
            .models
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        [
            "",
            "demo-provider/tidewatch-large",
            "demo-provider/tidewatch-small"
        ]
    );
    let all = probes(&rec);
    assert!(all.contains(&vec![
        "auth".to_string(),
        "list".into(),
        "--format".into(),
        "json".into(),
        "--standalone".into()
    ]));
    assert!(all.contains(&vec!["models".to_string(), "--standalone".into()]));
    config(dir.path(), json!({ "opencode": { "auth": [] } }));
    assert_eq!(
        detect(AgentKind::Opencode, &env).unwrap().info.signed_in,
        SignedIn::No
    );
    // An OpenCode whose version does not read is not offered.
    config(
        dir.path(),
        json!({ "opencode": { "version": "dev build" } }),
    );
    let o = detect(AgentKind::Opencode, &env).unwrap();
    assert!(!o.info.can_start);
    assert_eq!(o.info.note.as_deref(), Some(OPENCODE_UNKNOWN_NOTE));
}

#[test]
fn all_at_once_in_picker_order() {
    let dir = tempfile::tempdir().unwrap();
    for n in ["gemini", "codex", "opencode"] {
        std::fs::copy(fake(), dir.path().join(exe(n))).unwrap();
    }
    let all = detect_all(&AgentKind::ALL, &env_for(&[dir.path()]));
    assert_eq!(
        all.iter().map(|d| d.info.kind).collect::<Vec<_>>(),
        [AgentKind::Codex, AgentKind::Opencode, AgentKind::Gemini],
        "Claude Code has its own probe"
    );
}

/// Unix (the macOS port): npm's global `bin` links to the package's script, whose first line
/// is `#!/usr/bin/env node`; it is started as `node <script>` (never through a shell), and a
/// shell-script wrapper is not started at all.
#[cfg(unix)]
#[test]
fn npm_scripts_are_started_as_node_and_the_script() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path();
    std::fs::copy(fake(), bin.join("node")).unwrap();
    let script = bin.join("gemini");
    std::fs::write(&script, "#!/usr/bin/env node\n// fictional\n").unwrap();
    let rec = bin.join("probes.jsonl");
    config(bin, json!({ "gemini": { "record": rec } }));
    let d = detect(AgentKind::Gemini, &env_for(&[bin])).unwrap();
    assert_eq!(d.launcher.program, bin.join("node"));
    assert_eq!(d.launcher.prefix, [script.to_string_lossy().into_owned()]);
    assert_eq!(d.info.version.as_deref(), Some("0.30.0"));
    assert_eq!(probes(&rec), [vec!["--version".to_string()]]);
    // A wrapper that is a shell script: not offered.
    std::fs::write(&script, "#!/bin/sh\nexec node \"$0.js\" \"$@\"\n").unwrap();
    assert!(detect(AgentKind::Gemini, &env_for(&[bin])).is_none());
}
