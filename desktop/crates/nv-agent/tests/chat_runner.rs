//! The chat runner end to end against `fake-claude-chat`: one process per turn, the stream
//! parsed into items, the permission tool asked over MCP, stop, crash, malformed lines, an
//! error result, the child's environment. Fictional content only; never the real CLI.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: helpers fail loudly

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use nv_agent::chat::*;
use nv_core::{ChatItemBody, ToolStatus, ToolVerb, TurnStatus};
use serde_json::{Value, json};

fn fake() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-claude-chat"))
}

fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

struct Turn {
    outputs: Vec<TurnOutput>,
    records: Vec<Value>,
    dir: tempfile::TempDir,
}

impl Turn {
    fn exit(&self) -> &TurnExit {
        match self.outputs.last() {
            Some(TurnOutput::Exit(e)) => e,
            other => panic!("no exit: {other:?}"),
        }
    }

    fn events(&self) -> Vec<ChatEvent> {
        self.outputs
            .iter()
            .filter_map(|o| match o {
                TurnOutput::Event(e) => Some(e.clone()),
                TurnOutput::Exit(_) => None,
            })
            .collect()
    }

    fn items(&self) -> TurnItems {
        let mut t = TurnItems::new(&self.dir.path().to_string_lossy());
        for (i, e) in self.events().iter().enumerate() {
            t.apply(e, i as u64);
        }
        t
    }
}

fn read_records(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn spec(dir: &Path, scenario: &str, session: ChatSession, extra: &str) -> ChatTurnSpec {
    let rec = dir.join("record.jsonl");
    let settings = nv_core::settings_document(
        &nv_core::AgentPerms::default(),
        &dir.to_string_lossy(),
        "C:\\Users\\demo\\AppData\\Local\\Nostavio",
    );
    ChatTurnSpec {
        cli: fake(),
        cwd: dir.to_path_buf(),
        session,
        settings: settings.to_string(),
        mcp_config: dir.join("none.mcp.json"),
        model: Some("sonnet".into()),
        prompt: format!(
            "Tell me about the tides. fake-scenario={scenario} fake-record={}; {extra}",
            fwd(&rec)
        ),
        secrets: vec![env!("CARGO_MANIFEST_DIR").to_string()],
    }
}

async fn collect(mut run: ChatRun) -> Vec<TurnOutput> {
    let mut out = Vec::new();
    let deadline = tokio::time::sleep(Duration::from_secs(60));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            o = run.output.next() => match o {
                Some(o) => {
                    let end = matches!(o, TurnOutput::Exit(_));
                    out.push(o);
                    if end { break; }
                }
                None => break,
            },
            _ = &mut deadline => panic!("the turn did not end"),
        }
    }
    out
}

async fn run(scenario: &str, session: ChatSession) -> Turn {
    let dir = tempfile::tempdir().unwrap();
    let s = spec(dir.path(), scenario, session, "");
    let outputs = collect(start_turn(&s).unwrap()).await;
    let records = read_records(&dir.path().join("record.jsonl"));
    Turn {
        outputs,
        records,
        dir,
    }
}

#[tokio::test]
async fn a_plain_turn_streams_text_and_ends_with_the_result() {
    let t = run(
        "plain",
        ChatSession::New("4b1d0c3e-0000-4000-8000-00000000a001".into()),
    )
    .await;
    let exit = t.exit();
    assert_eq!(exit.code, Some(0));
    assert!(exit.got_result && !exit.stopped);
    let rec = &t.records[0];
    assert_eq!(rec["sessionId"], "4b1d0c3e-0000-4000-8000-00000000a001");
    assert_eq!(rec["resume"], Value::Null);
    assert_eq!(rec["partial"], true);
    assert_eq!(rec["promptOnStdin"], false);
    assert!(rec["settings"]["permissions"]["deny"].is_array());
    assert_eq!(
        Path::new(rec["cwd"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        t.dir.path().canonicalize().unwrap()
    );
    // The secret's variable never reached the child.
    let names: Vec<&str> = rec["envNames"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(!names.contains(&"CARGO_MANIFEST_DIR"), "{names:?}");
    assert!(
        !names
            .iter()
            .any(|n| n.to_ascii_uppercase().starts_with("NV_"))
    );
    // Deltas grew one assistant item, the whole block confirmed it.
    let mut items = t.items();
    let dirty = items.take_dirty();
    assert_eq!(
        dirty,
        [(
            0,
            ChatItemBody::Assistant {
                text: "Tide tables are cached per station.".into(),
                done: true
            }
        )]
    );
    assert_eq!(
        items.session(),
        Some("4b1d0c3e-0000-4000-8000-00000000a001")
    );
    let usage = t.events().iter().find_map(|e| match e {
        ChatEvent::Result { usage, .. } => Some(usage.total_tokens()),
        _ => None,
    });
    assert_eq!(usage, Some(646));
}

#[tokio::test]
async fn a_later_turn_resumes_and_a_long_prompt_goes_on_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = spec(
        dir.path(),
        "plain",
        ChatSession::Resume("sess-7".into()),
        "",
    );
    s.prompt.push_str(&"tide ".repeat(MAX_ARG_PROMPT / 4));
    collect(start_turn(&s).unwrap()).await;
    let rec = &read_records(&dir.path().join("record.jsonl"))[0];
    assert_eq!(rec["resume"], "sess-7");
    assert_eq!(rec["sessionId"], Value::Null);
    assert_eq!(rec["promptOnStdin"], true);
    assert!(
        rec["prompt"]
            .as_str()
            .unwrap()
            .starts_with("Tell me about the tides.")
    );
}

#[tokio::test]
async fn a_tool_call_opens_and_closes_a_card() {
    let t = run("tool", ChatSession::New("s-tool".into())).await;
    let items = t.items();
    match items.get(0).unwrap() {
        ChatItemBody::Tool {
            tool,
            verb,
            status,
            summary,
            output,
            ms,
            ..
        } => {
            assert_eq!(tool, "Read");
            assert_eq!(*verb, ToolVerb::Read);
            assert_eq!(*status, ToolStatus::Done);
            assert_eq!(summary, "src/tides.rs");
            assert!(output.contains("harbour_offset"));
            assert!(ms.is_some());
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        items.get(1),
        Some(ChatItemBody::Assistant { done: true, .. })
    ));
}

/// Answers every request with `answer` and keeps what it was asked.
struct Asker {
    answer: PermissionAnswer,
    asked: Mutex<Vec<PermissionRequest>>,
    unreadable: Mutex<Vec<Value>>,
}

impl PermissionAsk for Asker {
    fn ask(&self, request: PermissionRequest) -> BoxFuture<'static, PermissionAnswer> {
        self.asked.lock().unwrap().push(request);
        let a = self.answer.clone();
        Box::pin(async move {
            // The decision takes a moment, as a person would.
            tokio::time::sleep(Duration::from_millis(200)).await;
            a
        })
    }

    fn unreadable(&self, raw: &Value) {
        self.unreadable.lock().unwrap().push(raw.clone());
    }
}

async fn permission_turn(answer: PermissionAnswer, shape: &str) -> (Turn, Arc<Asker>) {
    let asker = Arc::new(Asker {
        answer,
        asked: Mutex::new(Vec::new()),
        unreadable: Mutex::new(Vec::new()),
    });
    let server = PermissionServer::start(asker.clone(), ECHO_UPDATED_INPUT)
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut s = spec(
        dir.path(),
        "permission",
        ChatSession::New("s-perm".into()),
        &format!("fake-shape={shape}"),
    );
    s.mcp_config = dir.path().join("chat.mcp.json");
    std::fs::write(&s.mcp_config, &server.endpoint.config_json).unwrap();
    let outputs = collect(start_turn(&s).unwrap()).await;
    let records = read_records(&dir.path().join("record.jsonl"));
    drop(server);
    (
        Turn {
            outputs,
            records,
            dir,
        },
        asker,
    )
}

#[tokio::test]
async fn the_permission_tool_is_asked_over_mcp_and_allow_runs_the_tool() {
    let (t, asker) = permission_turn(PermissionAnswer::Allow, "flat").await;
    assert_eq!(t.exit().code, Some(0), "{:?}", t.exit());
    let asked = asker.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].tool, "Bash");
    assert_eq!(asked[0].input["command"], "make lint");
    assert_eq!(asked[0].tool_use_id.as_deref(), Some("toolu_fake_2"));
    // The CLI got the documented answer (with the input echoed).
    let decision = t.records.iter().find_map(|r| r.get("decision")).unwrap();
    assert_eq!(
        decision,
        &json!({"behavior": "allow", "updatedInput": {"command": "make lint", "description": "Check the style"}})
    );
    let items = t.items();
    assert!(matches!(
        items.get(0),
        Some(ChatItemBody::Tool {
            status: ToolStatus::Done,
            ..
        })
    ));
}

#[tokio::test]
async fn deny_reaches_the_cli_with_its_message_and_a_nested_shape_is_read() {
    let (t, asker) = permission_turn(
        PermissionAnswer::Deny {
            message: "The user said no (fictional).".into(),
        },
        "nested",
    )
    .await;
    assert_eq!(asker.asked.lock().unwrap()[0].tool, "Bash");
    let decision = t.records.iter().find_map(|r| r.get("decision")).unwrap();
    assert_eq!(
        decision,
        &json!({"behavior": "deny", "message": "The user said no (fictional)."})
    );
    // Without the denial known the card is a failure; with it, the card closes as denied.
    assert!(matches!(
        t.items().get(0),
        Some(ChatItemBody::Tool {
            status: ToolStatus::Failed,
            ..
        })
    ));
    let mut again = TurnItems::new(&t.dir.path().to_string_lossy());
    again.mark_denied(Some("toolu_fake_2"), "Bash", &json!({}));
    for (i, e) in t.events().iter().enumerate() {
        again.apply(e, i as u64);
    }
    assert!(matches!(
        again.get(0),
        Some(ChatItemBody::Tool {
            status: ToolStatus::Denied,
            ..
        })
    ));
}

#[tokio::test]
async fn a_request_without_a_tool_name_is_denied_without_asking() {
    let (t, asker) = permission_turn(PermissionAnswer::Allow, "none").await;
    assert!(asker.asked.lock().unwrap().is_empty());
    assert_eq!(
        asker.unreadable.lock().unwrap().as_slice(),
        [json!({"something": "else"})]
    );
    let decision = t.records.iter().find_map(|r| r.get("decision")).unwrap();
    assert_eq!(decision["behavior"], "deny");
    assert!(
        decision["message"]
            .as_str()
            .unwrap()
            .contains("could not tell which tool")
    );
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
/// (`Z`) has ended too.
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

#[tokio::test]
async fn stop_kills_the_process_tree_and_keeps_what_arrived() {
    let dir = tempfile::tempdir().unwrap();
    let s = spec(dir.path(), "long", ChatSession::New("s-long".into()), "");
    let mut run = start_turn(&s).unwrap();
    // Wait for the text and the grandchild.
    let mut got = Vec::new();
    let rec = dir.path().join("record.jsonl");
    let grandchild = loop {
        tokio::select! {
            o = run.output.next() => got.push(o.unwrap()),
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
        if let Some(pid) = read_records(&rec)
            .iter()
            .find_map(|r| r["grandchildPid"].as_u64())
        {
            break pid;
        }
    };
    run.stop();
    got.extend(collect(run).await);
    let Some(TurnOutput::Exit(exit)) = got.last() else {
        panic!("{got:?}")
    };
    assert!(exit.stopped);
    assert!(!exit.got_result);
    assert!(got.iter().any(|o| matches!(
        o,
        TurnOutput::Event(ChatEvent::TextDelta { text }) if text.contains("tide tables")
    )));
    {
        let mut dead = false;
        for _ in 0..100 {
            if !alive(grandchild) {
                dead = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(dead, "grandchild {grandchild} survived the stop");
    }
}

#[tokio::test]
async fn a_crash_ends_with_the_clis_own_last_words() {
    let t = run("crash", ChatSession::New("s-crash".into())).await;
    let exit = t.exit();
    assert_eq!(exit.code, Some(3));
    assert!(!exit.got_result && !exit.stopped);
    assert!(
        exit.last_message.contains("the fake broke on purpose"),
        "{exit:?}"
    );
    assert!(exit.last_message.chars().count() <= MAX_LAST_MESSAGE + 1);
    // What arrived before the crash is kept.
    let items = t.items();
    assert!(matches!(
        items.get(0),
        Some(ChatItemBody::Assistant { text, done: false }) if text == "Half a sen"
    ));
}

#[tokio::test]
async fn malformed_and_unknown_lines_are_skipped_not_fatal() {
    let t = run("malformed", ChatSession::New("s-bad".into())).await;
    let exit = t.exit();
    assert_eq!(exit.code, Some(0));
    assert!(exit.got_result);
    assert_eq!(exit.skipped, 1);
    let mut items = t.items();
    let d = items.take_dirty();
    assert_eq!(
        d,
        [(
            0,
            ChatItemBody::Assistant {
                text: "Still here.".into(),
                done: true
            }
        )]
    );
    let footer = items.finish(TurnStatus::Done, 10, 646, None, 10);
    assert_eq!(footer, 1);
}

#[tokio::test]
async fn an_error_result_carries_its_message() {
    let t = run("error", ChatSession::New("s-err".into())).await;
    assert_eq!(t.exit().code, Some(1));
    let items = t.items();
    assert_eq!(
        items.api_error(),
        Some("The fake model refused (fictional).")
    );
}
