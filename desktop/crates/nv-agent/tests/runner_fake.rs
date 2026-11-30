//! `ClaudeRunner` end to end against `fake-claude`, which replays recorded stream-json after
//! reading the prompt from stdin like the real CLI.
#![allow(clippy::unwrap_used)] // test code: helpers fail loudly

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use nv_agent::*;
use serde_json::{Value, json};

fn fake_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-claude"))
}

fn runner() -> ClaudeRunner {
    ClaudeRunner::new(ClaudeCli::at(fake_exe()).unwrap())
}

struct Run {
    events: Vec<AgentEvent>,
    record: Value,
    _dir: tempfile::TempDir,
}

fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn spec_for(dir: &Path, task: Task, scenario: &str) -> RunSpec {
    let rec = dir.join("record.json");
    RunSpec::for_task(
        task,
        format!("fake-scenario={scenario} fake-record={};", fwd(&rec)),
        "haiku",
        uuid::Uuid::new_v4().to_string(),
        dir.join("run"),
        None,
    )
}

async fn collect(mut handle: RunHandle) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    let deadline = tokio::time::sleep(Duration::from_secs(60));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            e = handle.events.next() => match e {
                Some(e) => out.push(e),
                None => break,
            },
            _ = &mut deadline => panic!("run did not finish"),
        }
    }
    out
}

fn read_record(dir: &Path) -> Value {
    std::fs::read_to_string(dir.join("record.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

async fn run(task: Task, scenario: &str) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec_for(dir.path(), task, scenario);
    let events = collect(runner().run(spec).unwrap()).await;
    let record = read_record(dir.path());
    Run {
        events,
        record,
        _dir: dir,
    }
}

fn last_result(
    events: &[AgentEvent],
) -> (&nv_core::StepUsage, Option<f64>, Option<&Value>, bool, &str) {
    match events.last() {
        Some(AgentEvent::Result {
            usage,
            cost_usd,
            structured,
            is_error,
            text,
        }) => (usage, *cost_usd, structured.as_ref(), *is_error, text),
        other => panic!("last event is not a result: {other:?}"),
    }
}

#[tokio::test]
async fn plain_run_replays_the_recorded_shapes() {
    let r = run(Task::CoverHook, "plain").await;
    assert!(
        matches!(&r.events[0], AgentEvent::Init { model, tools, .. } if model == "claude-haiku-5-5" && tools.is_empty())
    );
    assert!(matches!(&r.events[1], AgentEvent::Text { text } if text == "ok"));
    let (usage, cost, structured, is_error, text) = last_result(&r.events);
    assert_eq!(
        (
            usage.input,
            usage.output,
            usage.cache_read,
            usage.cache_write,
            usage.turns
        ),
        (2, 4, 649, 2512, 1)
    );
    assert_eq!(cost, Some(0.00063539));
    assert!(structured.is_none() && !is_error);
    assert_eq!(text, "ok");

    // The prompt arrived on stdin as one stream-json user message, not on the command line.
    let args: Vec<String> = serde_json::from_value(r.record["args"].clone()).unwrap();
    assert_eq!(r.record["stdinLines"], 1);
    assert!(
        r.record["prompt"]
            .as_str()
            .unwrap()
            .starts_with("fake-scenario=plain")
    );
    assert!(!args.iter().any(|a| a.contains("fake-scenario")));
    assert!(args.iter().any(|a| a == "--tools"));
    assert_eq!(r.record["disableClaudeMds"], "1");
    assert_eq!(r.record["disableAutoMemory"], "1");
    // It ran in the (empty) run folder.
    assert!(
        r.record["cwd"]
            .as_str()
            .unwrap()
            .replace('\\', "/")
            .ends_with("/run")
    );
}

#[tokio::test]
async fn structured_run_carries_the_schema_output() {
    let r = run(Task::GapFill, "structured").await;
    assert!(
        r.events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolUse { name, .. } if name == "StructuredOutput"))
    );
    assert!(r.events.iter().any(|e| matches!(e, AgentEvent::ToolResult { content, .. } if content.contains("Structured output provided"))));
    let (usage, _, structured, is_error, _) = last_result(&r.events);
    assert_eq!(structured, Some(&json!({"word": "ok"})));
    assert_eq!(usage.turns, 2);
    assert!(!is_error);
    let args: Vec<String> = serde_json::from_value(r.record["args"].clone()).unwrap();
    let i = args.iter().position(|a| a == "--json-schema").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&args[i + 1]).unwrap(),
        Task::GapFill.schema()
    );
}

#[tokio::test]
async fn tool_use_events() {
    let r = run(Task::FillUnknownFields, "tools").await;
    let names: Vec<&str> = r
        .events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::ToolUse { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        names,
        vec![
            "mcp__nostavio__page_read",
            "mcp__nostavio__answer_lookup",
            "mcp__nostavio__click",
            "StructuredOutput"
        ]
    );
    assert!(r.events.iter().any(|e| matches!(e, AgentEvent::ToolResult { is_error: true, content, .. } if content.contains("request_submit"))));
    assert!(r.events.iter().any(|e| matches!(e, AgentEvent::ToolResult { is_error: false, content, .. } if content == "unknown: ask the user")));
    let (_, _, structured, _, _) = last_result(&r.events);
    let out: FillUnknownFieldsOutput =
        parse_output(Task::FillUnknownFields, structured.unwrap()).unwrap();
    assert_eq!(out.asked, vec!["Earliest start date?"]);
}

#[tokio::test]
async fn error_result_is_final() {
    let r = run(Task::CoverHook, "error").await;
    let (_, _, _, is_error, text) = last_result(&r.events);
    assert!(is_error);
    assert!(text.contains("Not logged in"));
    assert!(
        !r.events
            .iter()
            .any(|e| matches!(e, AgentEvent::Error { .. }))
    );
}

#[tokio::test]
async fn garbage_lines_are_skipped() {
    let r = run(Task::CoverHook, "garbage").await;
    assert_eq!(r.events.len(), 3, "{:?}", r.events);
    assert!(matches!(r.events[0], AgentEvent::Init { .. }));
    assert!(matches!(&r.events[1], AgentEvent::Text { text } if text == "ok"));
    let (usage, ..) = last_result(&r.events);
    assert_eq!(usage.cache_read, 20);
}

#[tokio::test]
async fn crash_reports_exit_code_and_stderr_tail() {
    let r = run(Task::CoverHook, "crash").await;
    match r.events.last() {
        Some(AgentEvent::Error { message }) => {
            assert!(message.contains("Some(3)"), "{message}");
            assert!(message.contains("broke on purpose"), "{message}");
        }
        other => panic!("{other:?}"),
    }
}

#[cfg(windows)]
fn alive(pid: u64) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

/// Unix (the macOS port): `ps -o stat= -p <pid>` prints nothing once it is gone; a zombie
/// (`Z`, killed and not yet reaped) has ended too.
#[cfg(unix)]
fn alive(pid: u64) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

async fn wait_dead(pid: u64) -> bool {
    for _ in 0..50 {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

async fn wait_for_init(handle: &mut RunHandle) {
    let first = tokio::time::timeout(Duration::from_secs(30), handle.events.next())
        .await
        .unwrap();
    assert!(matches!(first, Some(AgentEvent::Init { .. })), "{first:?}");
}

#[tokio::test]
async fn cancel_kills_the_whole_tree() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec_for(dir.path(), Task::CoverHook, "hang");
    let mut handle = runner().run(spec).unwrap();
    wait_for_init(&mut handle).await;
    let grandchild = read_record(dir.path())["grandchildPid"].as_u64();
    handle.cancel();
    let rest = collect(handle).await;
    assert!(
        matches!(rest.as_slice(), [AgentEvent::Error { message }] if message.contains("cancelled")),
        "{rest:?}"
    );
    {
        let pid = grandchild.expect("the fake started a grandchild");
        assert!(wait_dead(pid).await, "grandchild {pid} survived the cancel");
    }
}

#[tokio::test]
async fn timeout_stops_a_hung_run() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec_for(dir.path(), Task::CoverHook, "hang");
    let handle = runner()
        .run_with_timeout(spec, Duration::from_secs(2))
        .unwrap();
    let events = collect(handle).await;
    assert!(matches!(events.first(), Some(AgentEvent::Init { .. })));
    assert!(
        matches!(events.last(), Some(AgentEvent::Error { message }) if message.contains("timed out")),
        "{events:?}"
    );
    {
        let pid = read_record(dir.path())["grandchildPid"].as_u64().unwrap();
        assert!(wait_dead(pid).await);
    }
}

#[tokio::test]
async fn dropping_the_handle_kills_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec_for(dir.path(), Task::CoverHook, "hang");
    let mut handle = runner().run(spec).unwrap();
    wait_for_init(&mut handle).await;
    let grandchild = read_record(dir.path())["grandchildPid"].as_u64();
    drop(handle);
    {
        let pid = grandchild.unwrap();
        assert!(wait_dead(pid).await, "grandchild {pid} survived the drop");
    }
}

#[tokio::test]
async fn sidecars_are_written_beside_the_run_folder_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let mut spec = spec_for(dir.path(), Task::FillUnknownFields, "plain");
    spec.mcp = Some(McpEndpoint {
        url: "http://127.0.0.1:1/mcp".into(),
        config_json: "{\"mcpServers\":{}}".into(),
    });
    // A prompt that starts with the prefix sends the prefix as a file and the rest on stdin.
    spec.prompt = format!("{}{}", Task::FillUnknownFields.prompt_prefix(), spec.prompt);
    let cwd = spec.cwd.clone();
    let events = collect(runner().run(spec).unwrap()).await;
    assert!(matches!(events.last(), Some(AgentEvent::Result { .. })));
    let rec = read_record(dir.path());
    assert!(
        rec["prompt"]
            .as_str()
            .unwrap()
            .starts_with("fake-scenario=plain")
    );
    let args: Vec<String> = serde_json::from_value(rec["args"].clone()).unwrap();
    assert!(args.iter().any(|a| a == "--append-system-prompt-file"));
    assert!(args.iter().any(|a| a == "--mcp-config"));
    assert!(!sidecar_path(&cwd, MCP_CONFIG_SIDECAR).exists());
    assert!(!sidecar_path(&cwd, PREFIX_SIDECAR).exists());
    assert_eq!(
        std::fs::read_dir(&cwd).unwrap().count(),
        0,
        "run folder stays empty"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn runs_through_a_cmd_shim_with_exact_arguments() {
    // A hand-written .cmd that is not an npm shim: it cannot be resolved to the exe, so the
    // runner goes through cmd.exe. The JSON schema, the empty --tools value and the settings
    // JSON must arrive byte for byte.
    let dir = tempfile::tempdir().unwrap();
    let shim = dir.path().join("claude.cmd");
    std::fs::write(&shim, format!("@\"{}\" %*\r\n", fake_exe().display())).unwrap();
    let cli = ClaudeCli::at(shim.clone()).unwrap();
    assert_eq!(cli.path, shim);
    assert_eq!(cli.version, "9.9.9");
    let spec = spec_for(dir.path(), Task::ImportResume, "structured");
    let expected = spec.args();
    let events = collect(ClaudeRunner::new(cli).run(spec).unwrap()).await;
    assert!(
        matches!(events.last(), Some(AgentEvent::Result { .. })),
        "{events:?}"
    );
    let got: Vec<String> = serde_json::from_value(read_record(dir.path())["args"].clone()).unwrap();
    assert_eq!(got, expected);
}

fn copy_fake(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::copy(fake_exe(), &p).unwrap();
    p
}

#[test]
fn discovery_resolves_an_npm_shim() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir
        .path()
        .join("node_modules")
        .join("@anthropic-ai")
        .join("claude-code")
        .join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let exe = copy_fake(
        &bin,
        if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        },
    );
    if cfg!(windows) {
        std::fs::write(
            dir.path().join("claude.cmd"),
            "@ECHO off\r\nSETLOCAL\r\nSET dp0=%~dp0\r\n\"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n",
        )
        .unwrap();
        let path = std::env::join_paths([dir.path()]).unwrap();
        let cli = ClaudeCli::discover_from(Some(&path), &[]).unwrap();
        assert_eq!(cli.path, exe);
        assert_eq!(cli.version, "9.9.9");
    }
    let empty = tempfile::tempdir().unwrap();
    let path = std::env::join_paths([empty.path()]).unwrap();
    assert!(matches!(
        ClaudeCli::discover_from(Some(&path), &[]),
        Err(AgentError::NotFound)
    ));
}

#[test]
fn login_status_from_the_cli_only() {
    for (mode, want) in [
        (
            "in",
            LoginStatus::SignedIn {
                plan: Some("pro".into()),
                method: AuthMethod::Subscription,
            },
        ),
        ("out", LoginStatus::SignedOut),
        ("garbage", LoginStatus::Unknown),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let exe = copy_fake(
            dir.path(),
            if cfg!(windows) {
                "claude.exe"
            } else {
                "claude"
            },
        );
        std::fs::write(dir.path().join("fake-auth.txt"), mode).unwrap();
        let cli = ClaudeCli::at(exe).unwrap();
        assert_eq!(cli.login_status().unwrap(), want, "{mode}");
    }
    assert!(matches!(
        ClaudeCli::at(PathBuf::from("Z:/definitely/not/here/claude.exe")),
        Err(AgentError::NotFound)
    ));
}
