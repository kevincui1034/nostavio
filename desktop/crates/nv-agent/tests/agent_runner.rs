//! Codex CLI, OpenCode and Gemini CLI turns end to end against `fake-agent-chat` (copies named
//! after each agent): the exact argument arrays, the prompt on stdin byte for byte and nowhere
//! in the arguments, first and resumed turns, a declined command, a failure by exit code,
//! streamed deltas, unknown and malformed lines, a crash, stop, and what is refused before a
//! process starts. Fictional content only; never a real agent CLI.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: helpers fail loudly

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use nv_agent::chat::*;
use nv_core::{AgentKind, ChatItemBody, PermPreset, ToolStatus, TurnStatus};
use serde_json::Value;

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

/// A folder holding a copy of the fake named after the agent, and a chat folder.
struct Bench {
    bin: tempfile::TempDir,
    folder: tempfile::TempDir,
}

impl Bench {
    fn new() -> Bench {
        let bin = tempfile::tempdir().unwrap();
        for n in ["codex", "opencode", "gemini", "node"] {
            std::fs::copy(fake(), bin.path().join(exe(n))).unwrap();
        }
        Bench {
            bin,
            folder: tempfile::tempdir().unwrap(),
        }
    }

    fn launcher(&self, kind: AgentKind) -> Launcher {
        Launcher::direct(self.bin.path().join(exe(kind.as_str())))
    }

    fn record(&self) -> PathBuf {
        self.folder.path().join("record.jsonl")
    }

    fn records(&self) -> Vec<Value> {
        std::fs::read_to_string(self.record())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    fn prompt(&self, scenario: &str) -> String {
        format!(
            "Tell me about the tides. fake-scenario={scenario} fake-record={};",
            self.record().to_string_lossy()
        )
    }

    fn spec(&self, kind: AgentKind, scenario: &str, session: Option<&str>) -> AgentTurnSpec {
        AgentTurnSpec {
            kind,
            launcher: self.launcher(kind),
            cwd: self.folder.path().to_path_buf(),
            session: session.map(str::to_string),
            model: None,
            preset: PermPreset::Usual,
            prompt: self.prompt(scenario),
            secrets: vec![],
        }
    }
}

struct Turn {
    outputs: Vec<TurnOutput>,
    cwd: String,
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
        let mut t = TurnItems::new(&self.cwd);
        for (i, e) in self.events().iter().enumerate() {
            t.apply(e, i as u64);
        }
        t
    }

    fn bodies(&self) -> Vec<ChatItemBody> {
        let t = self.items();
        (0..t.len()).filter_map(|i| t.get(i).cloned()).collect()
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

async fn turn(spec: &AgentTurnSpec) -> Turn {
    Turn {
        outputs: collect(start_agent_turn(spec).unwrap()).await,
        cwd: spec.cwd.to_string_lossy().into_owned(),
    }
}

fn args_of(rec: &Value) -> Vec<String> {
    rec["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn codex_first_turn_then_resumed() {
    let b = Bench::new();
    let mut first = b.spec(AgentKind::Codex, "tool", None);
    first.model = Some("gpt-6.2-sol".into());
    let t = turn(&first).await;
    assert_eq!(t.exit().code, Some(0));
    let session = t
        .events()
        .iter()
        .find_map(|e| match e {
            ChatEvent::Init { session_id, .. } => Some(session_id.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(session, "0199a213-81c0-7800-8aa1-bbab2a035a53");
    let bodies = t.bodies();
    assert!(
        matches!(&bodies[0], ChatItemBody::Tool { status: ToolStatus::Done, summary, output, .. } if summary == "cargo test --quiet" && output.contains("3 passed"))
    );
    assert!(
        matches!(&bodies[1], ChatItemBody::Assistant { text, done: true } if text.contains("tide tests pass"))
    );
    let cwd = b.folder.path().to_string_lossy().into_owned();
    let rec = &b.records()[0];
    assert_eq!(
        args_of(rec),
        [
            "exec",
            "--json",
            "--skip-git-repo-check",
            "-C",
            cwd.as_str(),
            "-m",
            "gpt-6.2-sol",
            "--sandbox",
            "workspace-write",
            "-c",
            "approval_policy=\"never\"",
            "-",
        ]
    );
    let mut later = b.spec(AgentKind::Codex, "plain", Some(&session));
    later.preset = PermPreset::Everything;
    let t2 = turn(&later).await;
    assert_eq!(t2.exit().code, Some(0));
    let rec = &b.records()[1];
    assert_eq!(
        args_of(rec),
        [
            "exec",
            "--json",
            "--skip-git-repo-check",
            "-C",
            cwd.as_str(),
            "--dangerously-bypass-approvals-and-sandbox",
            "resume",
            session.as_str(),
            "-",
        ]
    );
    // Usage of the turn arrives on the final event.
    assert!(t2.events().iter().any(|e| matches!(e, ChatEvent::Result { usage, is_error: false, .. } if usage.total_tokens() == 2520)));
}

#[tokio::test]
async fn a_declined_codex_command_is_a_declined_card() {
    let b = Bench::new();
    let mut s = b.spec(AgentKind::Codex, "declined", None);
    s.preset = PermPreset::Ask;
    let t = turn(&s).await;
    match &t.bodies()[0] {
        ChatItemBody::Tool {
            status,
            output,
            summary,
            ..
        } => {
            assert_eq!(*status, ToolStatus::Denied);
            assert_eq!(summary, "rm -rf build");
            assert_eq!(output, "CODEX DID NOT RUN THIS · NOT ALLOWED IN THIS MODE");
        }
        other => panic!("{other:?}"),
    }
    let args = args_of(&b.records()[0]);
    let i = args.iter().position(|a| a == "--sandbox").unwrap();
    assert_eq!(args[i + 1], "read-only");
}

#[tokio::test]
async fn opencode_turns_end_at_exit_and_fail_by_exit_code() {
    let b = Bench::new();
    let mut s = b.spec(AgentKind::Opencode, "plain", None);
    s.model = Some("demo-provider/tidewatch-large".into());
    let t = turn(&s).await;
    assert_eq!(t.exit().code, Some(0));
    assert!(!t.exit().got_result, "OpenCode has no final event");
    let bodies = t.bodies();
    assert!(
        matches!(&bodies[0], ChatItemBody::Assistant { text, .. } if text == "Tide tables are cached per station (fictional).")
    );
    let usage: u64 = t
        .events()
        .iter()
        .filter_map(|e| match e {
            ChatEvent::Usage { usage, .. } => Some(usage.total_tokens()),
            _ => None,
        })
        .sum();
    assert_eq!(usage, 435);
    let rec = &b.records()[0];
    assert_eq!(
        args_of(rec),
        [
            "run",
            "--standalone",
            "--format",
            "json",
            "-m",
            "demo-provider/tidewatch-large"
        ]
    );
    assert_eq!(
        rec["pwd"].as_str().map(PathBuf::from),
        Some(b.folder.path().to_path_buf()),
        "OpenCode takes PWD before the process folder"
    );
    // Resumed with the session it reported, Everything adds --auto.
    let mut later = b.spec(AgentKind::Opencode, "exit", Some("ses_fake01"));
    later.preset = PermPreset::Everything;
    let t = turn(&later).await;
    assert_eq!(t.exit().code, Some(2));
    assert!(t.exit().last_message.contains("private server stopped"));
    assert_eq!(
        args_of(&b.records()[1]),
        [
            "run",
            "--standalone",
            "--format",
            "json",
            "--session",
            "ses_fake01",
            "--auto"
        ]
    );
    // Its own error event, then exit 1.
    let t = turn(&b.spec(AgentKind::Opencode, "fail", None)).await;
    assert_eq!(t.exit().code, Some(1));
    assert!(t.events().iter().any(
        |e| matches!(e, ChatEvent::ApiError { message } if message.contains("Model not found"))
    ));
    // A rejected permission reads as declined.
    let t = turn(&b.spec(AgentKind::Opencode, "declined", None)).await;
    assert!(
        matches!(&t.bodies()[0], ChatItemBody::Tool { status: ToolStatus::Denied, output, .. } if output.starts_with("OPENCODE DID NOT RUN THIS"))
    );
}

#[tokio::test]
async fn gemini_streams_deltas_and_resumes() {
    let b = Bench::new();
    let mut s = b.spec(AgentKind::Gemini, "plain", None);
    s.model = Some("flash".into());
    s.preset = PermPreset::Ask;
    let t = turn(&s).await;
    assert_eq!(t.exit().code, Some(0));
    let deltas = t
        .events()
        .iter()
        .filter(|e| matches!(e, ChatEvent::TextDelta { .. }))
        .count();
    assert_eq!(deltas, 3);
    let mut items = t.items();
    items.finish(TurnStatus::Done, 10, 0, None, 10);
    assert!(
        matches!(items.get(0), Some(ChatItemBody::Assistant { text, done: true }) if text == "Tide tables are cached per station (fictional).")
    );
    assert_eq!(
        args_of(&b.records()[0]),
        [
            "--output-format",
            "stream-json",
            "--skip-trust",
            "-m",
            "flash",
            "--approval-mode",
            "default",
            "-p",
            "",
        ]
    );
    let later = b.spec(
        AgentKind::Gemini,
        "declined",
        Some("a1b2c3d4-e5f6-7890-abcd-ef1234567890"),
    );
    let t = turn(&later).await;
    assert!(matches!(
        &t.bodies()[0],
        ChatItemBody::Tool {
            status: ToolStatus::Denied,
            ..
        }
    ));
    let args = args_of(&b.records()[1]);
    assert!(
        args.windows(2)
            .any(|w| w == ["--resume", "a1b2c3d4-e5f6-7890-abcd-ef1234567890"])
    );
    assert!(
        args.windows(2)
            .any(|w| w == ["--approval-mode", "auto_edit"])
    );
    let t = turn(&b.spec(AgentKind::Gemini, "fail", None)).await;
    assert_eq!(t.exit().code, Some(1));
    assert!(t.events().iter().any(
        |e| matches!(e, ChatEvent::Result { is_error: true, text, .. } if text.contains("Quota"))
    ));
}

/// §9.5: the user's message reaches every agent byte for byte on stdin and never appears in
/// its arguments, whatever it holds.
#[tokio::test]
async fn hostile_prompts_arrive_on_stdin_byte_for_byte() {
    let b = Bench::new();
    for kind in [AgentKind::Codex, AgentKind::Opencode, AgentKind::Gemini] {
        let hostile = "Say \"hi\" & echo %PATH% ^& calc | more > out.txt\r\nline two 'quoted' `tick` $env:X\n\t-- end --";
        let mut s = b.spec(kind, "plain", None);
        s.prompt = format!("{}\n{hostile}", s.prompt);
        let t = turn(&s).await;
        assert_eq!(t.exit().code, Some(0), "{kind}");
        let recs = b.records();
        let rec = recs
            .iter()
            .rev()
            .find(|r| r["agent"] == kind.as_str())
            .unwrap();
        assert_eq!(rec["prompt"].as_str(), Some(s.prompt.as_str()), "{kind}");
        assert_eq!(rec["promptOnStdin"], true);
        let args = args_of(rec);
        for piece in [
            "\"hi\"",
            "%PATH%",
            "^&",
            "line two",
            "Tell me about",
            "fake-scenario",
        ] {
            assert!(
                !args.iter().any(|a| a.contains(piece)),
                "{kind}: {piece} in {args:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_node_launched_agent_gets_its_script_first() {
    let b = Bench::new();
    let script = b
        .folder
        .path()
        .join("node_modules/@google/gemini-cli/dist/gemini.js");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, b"// fictional").unwrap();
    let mut s = b.spec(AgentKind::Gemini, "tool", None);
    s.launcher = Launcher {
        program: b.bin.path().join(exe("node")),
        prefix: vec![script.to_string_lossy().into_owned()],
    };
    let t = turn(&s).await;
    assert_eq!(t.exit().code, Some(0));
    assert!(
        matches!(&t.bodies()[0], ChatItemBody::Tool { status: ToolStatus::Done, summary, .. } if summary == "README.md")
    );
    let rec = &b.records()[0];
    assert_eq!(rec["agent"], "gemini");
    assert_eq!(
        args_of(rec)[0],
        "--output-format",
        "node got the script, the agent the rest"
    );
}

#[tokio::test]
async fn malformed_lines_and_crashes() {
    let b = Bench::new();
    for kind in [AgentKind::Codex, AgentKind::Opencode, AgentKind::Gemini] {
        let t = turn(&b.spec(kind, "malformed", None)).await;
        assert_eq!(t.exit().code, Some(0), "{kind}");
        assert!(t.exit().skipped >= 1, "{kind}");
        assert!(
            t.bodies().iter().any(
                |i| matches!(i, ChatItemBody::Assistant { text, .. } if text.contains("Still here"))
            ),
            "{kind}"
        );
    }
    let t = turn(&b.spec(AgentKind::Codex, "crash", None)).await;
    assert_eq!(t.exit().code, Some(3));
    assert!(t.exit().last_message.contains("broke on purpose"));
    assert!(!t.exit().got_result);
}

#[tokio::test]
async fn stop_kills_the_turn() {
    let b = Bench::new();
    let mut run = start_agent_turn(&b.spec(AgentKind::Codex, "long", None)).unwrap();
    // Wait for the command card, then stop.
    loop {
        match tokio::time::timeout(Duration::from_secs(30), run.output.next()).await {
            Ok(Some(TurnOutput::Event(ChatEvent::ToolStart { .. }))) => break,
            Ok(Some(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    run.stop();
    let rest = collect(run).await;
    match rest.last() {
        Some(TurnOutput::Exit(e)) => assert!(e.stopped),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn refused_before_a_process_starts() {
    let b = Bench::new();
    let mut s = b.spec(AgentKind::Codex, "plain", None);
    s.model = Some("gpt & calc".into());
    assert!(s.args().is_none());
    assert!(start_agent_turn(&s).is_err());
    let mut s = b.spec(AgentKind::Codex, "plain", Some("x; calc"));
    assert!(s.args().is_none(), "a session id that is not plain");
    s.session = None;
    let shim = b.bin.path().join("codex.cmd");
    std::fs::write(&shim, "@echo off\r\n").unwrap();
    s.launcher = Launcher::direct(shim);
    assert!(start_agent_turn(&s).is_err(), "never through cmd.exe");
    s.launcher = Launcher::direct(PathBuf::from("codex.exe"));
    assert!(start_agent_turn(&s).is_err(), "never a relative program");
    assert!(b.records().is_empty());
}

#[test]
fn the_claude_turn_keeps_its_own_spec() {
    // The seam: Claude Code's adapter builds no stdin turn; its terminal resumes.
    let a = adapter(AgentKind::Claude);
    assert!(
        a.turn_args(&AgentTurnArgs {
            cwd: Path::new("C:/x"),
            resume: None,
            model: None,
            preset: PermPreset::Usual,
        })
        .is_none()
    );
    assert_eq!(a.terminal_args("s-1"), ["--resume", "s-1"]);
    assert!(
        a.preset_flags(PermPreset::Ask)
            .contains(&"--settings".to_string())
    );
    assert!(a.caps().permission_cards);
    for k in [AgentKind::Codex, AgentKind::Opencode, AgentKind::Gemini] {
        assert!(!adapter(k).caps().permission_cards);
    }
}
