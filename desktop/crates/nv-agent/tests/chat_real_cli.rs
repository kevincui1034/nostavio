//! One real chat turn, ignored by default (it uses the signed-in user's plan). It records what
//! only the real CLI can show: the raw stream-json of a chat turn and the raw input the
//! permission-prompt tool receives (its shape is not documented), and whether an allow without
//! `updatedInput` is accepted.
//!
//! Run by hand only:
//! `NV_CHAT_RECORD_OUT=<file> cargo test -p nv-agent --test chat_real_cli -- --ignored --nocapture`
//! (`NV_CHAT_ECHO=0` answers `{"behavior":"allow"}` without `updatedInput`). It writes `<file>`
//! (the events), `<file>.permission.jsonl` (each raw permission input), `<file>.stderr`, and
//! `<file>.args.json` (the argument list, the settings document included).
//!
//! The turn: a temp folder, the small model, the `Ask` preset (so a command asks), the prompt
//! below (one Bash command, then one word). Fictional content.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: helpers fail loudly

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use nv_agent::ClaudeCli;
use nv_agent::chat::*;
use serde_json::Value;

struct Recorder(Mutex<Vec<Value>>);

impl PermissionAsk for Recorder {
    fn ask(&self, request: PermissionRequest) -> BoxFuture<'static, PermissionAnswer> {
        self.0.lock().unwrap().push(request.raw);
        Box::pin(async { PermissionAnswer::Allow })
    }

    fn unreadable(&self, raw: &Value) {
        self.0.lock().unwrap().push(raw.clone());
    }
}

#[tokio::test]
#[ignore = "makes a real Claude Code run"]
async fn record_one_chat_turn_with_a_permission_request() {
    let out_path = std::env::var("NV_CHAT_RECORD_OUT").expect("set NV_CHAT_RECORD_OUT");
    let echo = std::env::var("NV_CHAT_ECHO").map_or(ECHO_UPDATED_INPUT, |v| v != "0");
    let cli = ClaudeCli::discover().expect("claude");
    let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
    let server = PermissionServer::start(recorder.clone(), echo)
        .await
        .expect("mcp");
    let dir = tempfile::tempdir().unwrap();
    let side = tempfile::tempdir().unwrap();
    let mcp_config = side.path().join("chat.mcp.json");
    std::fs::write(&mcp_config, &server.endpoint.config_json).unwrap();
    let perms = nv_core::AgentPerms {
        preset: nv_core::PermPreset::Ask,
        ..nv_core::AgentPerms::default()
    };
    let settings = nv_core::settings_document(
        &perms,
        &dir.path().to_string_lossy(),
        &side.path().to_string_lossy(),
    );
    let spec = ChatTurnSpec {
        cli: cli.path.clone(),
        cwd: dir.path().to_path_buf(),
        session: ChatSession::New(uuid::Uuid::new_v4().to_string()),
        settings: settings.to_string(),
        mcp_config,
        model: Some("haiku".into()),
        prompt: "Use the Bash tool once to run exactly: echo tide-check . Then reply with the single word ok.".into(),
        secrets: Vec::new(),
    };
    std::fs::write(
        format!("{out_path}.args.json"),
        serde_json::to_string_pretty(&spec.args()).unwrap(),
    )
    .unwrap();
    // Spawned here, exactly as the runner does, to keep the raw lines.
    assert!(!spec.prompt_on_stdin());
    let mut cmd = tokio::process::Command::new(&spec.cli);
    cmd.args(spec.args())
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(child_env(std::env::vars_os(), &spec.secrets))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let child = cmd.spawn().unwrap();
    let output = tokio::time::timeout(Duration::from_secs(300), child.wait_with_output())
        .await
        .expect("timeout")
        .unwrap();
    std::fs::write(&out_path, &output.stdout).unwrap();
    std::fs::write(format!("{out_path}.stderr"), &output.stderr).unwrap();
    let asked: Vec<String> = recorder
        .0
        .lock()
        .unwrap()
        .iter()
        .map(Value::to_string)
        .collect();
    std::fs::write(format!("{out_path}.permission.jsonl"), asked.join("\n")).unwrap();
    // Every line the parser reads; none may fail the turn.
    let text = String::from_utf8_lossy(&output.stdout);
    let events: usize = text
        .lines()
        .map(|l| parse_chat_line(l).map(|e| e.len()).unwrap_or(0))
        .sum();
    assert!(events > 0);
    assert!(output.status.success(), "exit {:?}", output.status.code());
    assert!(!asked.is_empty(), "no permission request reached the tool");
}
