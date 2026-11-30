//! One real `claude -p` run, ignored by default (it uses the signed-in user's plan). It records
//! the true stream-json shapes of an MCP tool call that goes through the permission prompt tool.
//!
//! Run by hand only: `NV_RECORD_OUT=<file> cargo test -p nv-agent --test real_cli -- --ignored`.
//! Trivial prompt, the small model, no built-in tools, no Chrome.
#![allow(clippy::unwrap_used)] // test code: helpers fail loudly

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use nv_agent::{
    ClaudeCli, HostTools, McpServer, RunSpec, Task, ToolCall, sidecar_path, stdin_message,
};

#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);

impl HostTools for Recorder {
    fn call<'a>(
        &'a self,
        _application_id: &'a str,
        call: ToolCall,
    ) -> BoxFuture<'a, nv_agent::Result<String>> {
        let name = match &call {
            ToolCall::PageRead => "page_read",
            _ => "other",
        };
        if let Ok(mut v) = self.0.lock() {
            v.push(name.to_string());
        }
        Box::pin(async move { Ok("No form is open (test). Field list is empty.".to_string()) })
    }
}

#[tokio::test]
#[ignore = "makes a real Claude Code run"]
async fn record_one_mcp_tool_call() {
    let out_path = std::env::var("NV_RECORD_OUT").expect("set NV_RECORD_OUT");
    let cli = ClaudeCli::discover().expect("claude");
    let host = Arc::new(Recorder::default());
    let server = McpServer::start(host.clone(), "app-test".into())
        .await
        .expect("mcp");
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("run");
    std::fs::create_dir_all(&cwd).unwrap();
    let mut spec = RunSpec::for_task(
        Task::FillUnknownFields,
        "Call the tool mcp__nostavio__page_read once, then reply with the single word ok".into(),
        "haiku",
        uuid::Uuid::new_v4().to_string(),
        cwd.clone(),
        Some(server.endpoint.clone()),
    );
    // Leave the tool off the allowlist so the call must go through --permission-prompt-tool.
    spec.allowed_tools.clear();
    spec.json_schema = None;
    std::fs::write(
        sidecar_path(&cwd, "mcp.json"),
        server.endpoint.config_json.as_bytes(),
    )
    .unwrap();
    let mut cmd = tokio::process::Command::new(&cli.path);
    cmd.args(spec.args())
        .current_dir(&cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in nv_agent::RUN_ENV {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().unwrap();
    {
        use tokio::io::AsyncWriteExt;
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all(stdin_message(&spec.prompt).as_bytes())
            .await
            .unwrap();
    }
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(240),
        child.wait_with_output(),
    )
    .await
    .expect("timeout")
    .unwrap();
    std::fs::write(&out_path, &output.stdout).unwrap();
    std::fs::write(format!("{out_path}.stderr"), &output.stderr).unwrap();
    let calls = host.0.lock().unwrap().clone();
    std::fs::write(format!("{out_path}.calls"), calls.join("\n")).unwrap();
    assert!(output.status.success(), "exit {:?}", output.status.code());
}
