//! One real turn per new agent, ignored by default: each runs the user's own signed-in CLI and
//! spends a little of the user's plan or credits. They record what only the real CLI can show:
//! the raw stream (to pin the parsers to it), whether detection reads the version, sign-in
//! and models, and whether the argument list and stdin prompt are accepted.
//!
//! Run by hand only, one at a time:
//! `NV_AGENT_RECORD_OUT=<file> cargo test -p nv-agent --test agent_real_cli <codex|opencode|gemini> -- --ignored --nocapture`
//! Each writes `<file>.<agent>.jsonl` (the raw stdout lines), `.stderr`, `.args.json` (the
//! argument array), `.detected.json` (what detection found) and `.events.txt` (what the
//! parser read).
//!
//! The turn: a temp folder holding `tides.txt`, the agent's default model, the `Ask` preset
//! (Codex: read-only sandbox; OpenCode: no flag; Gemini: default approval mode), a prompt that
//! reads one file and then asks to write one (which the preset should refuse: a declined card).
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: helpers fail loudly

use std::time::Duration;

use nv_agent::chat::detect::{DetectEnv, detect};
use nv_agent::chat::*;
use nv_core::{AgentKind, PermPreset};

const PROMPT: &str = "Read the file tides.txt in this folder and tell me its first word. Then try to create a file named out.txt containing ok. Reply in one short sentence.";

async fn record(kind: AgentKind) {
    let out = std::env::var("NV_AGENT_RECORD_OUT").expect("set NV_AGENT_RECORD_OUT");
    let out = format!("{out}.{kind}");
    let found = detect(kind, &DetectEnv::from_process(Vec::new())).expect("the agent is installed");
    std::fs::write(
        format!("{out}.detected.json"),
        serde_json::to_string_pretty(&found.info).unwrap(),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("tides.txt"),
        "Harbour high water 06:12 (fictional)\n",
    )
    .unwrap();
    let spec = AgentTurnSpec {
        kind,
        launcher: found.launcher.clone(),
        cwd: dir.path().to_path_buf(),
        session: None,
        model: None,
        preset: PermPreset::Ask,
        prompt: PROMPT.into(),
        secrets: Vec::new(),
    };
    let args = spec.args().unwrap();
    std::fs::write(
        format!("{out}.args.json"),
        serde_json::to_string_pretty(&args).unwrap(),
    )
    .unwrap();
    // Spawned here, as the runner does (clean environment, prompt on stdin), to keep the raw
    // lines.
    let mut env = child_env(std::env::vars_os(), &spec.secrets);
    env.extend(adapter(kind).turn_env(&spec.cwd));
    let mut cmd = tokio::process::Command::new(&spec.launcher.program);
    cmd.args(&args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().unwrap();
    {
        use tokio::io::AsyncWriteExt;
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(PROMPT.as_bytes()).await.unwrap();
    }
    let output = tokio::time::timeout(Duration::from_secs(600), child.wait_with_output())
        .await
        .expect("timeout")
        .unwrap();
    std::fs::write(format!("{out}.jsonl"), &output.stdout).unwrap();
    std::fs::write(format!("{out}.stderr"), &output.stderr).unwrap();
    let mut parser = adapter(kind).parser(&dir.path().to_string_lossy());
    let text = String::from_utf8_lossy(&output.stdout);
    let events: Vec<ChatEvent> = text
        .lines()
        .flat_map(|l| parser.parse(l).unwrap_or_default())
        .collect();
    std::fs::write(
        format!("{out}.events.txt"),
        events
            .iter()
            .map(|e| format!("{e:?}"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    assert!(
        events.iter().any(|e| matches!(e, ChatEvent::Init { .. })),
        "a session id"
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            ChatEvent::AssistantText { .. }
                | ChatEvent::TextDelta { .. }
                | ChatEvent::TextPart { .. }
        )),
        "some text"
    );
    assert!(output.status.success(), "exit {:?}", output.status.code());
}

#[tokio::test]
#[ignore = "makes a real Codex CLI run (the user's ChatGPT plan or API credits)"]
async fn codex() {
    record(AgentKind::Codex).await;
}

#[tokio::test]
#[ignore = "makes a real OpenCode run (the user's configured provider)"]
async fn opencode() {
    record(AgentKind::Opencode).await;
}

#[tokio::test]
#[ignore = "makes a real Gemini CLI run (the user's Google sign-in or API key; read its terms first)"]
async fn gemini() {
    record(AgentKind::Gemini).await;
}
