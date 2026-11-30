//! Round 5 addendum (`nostavio-chat-permissions.md` §9): chats on Codex CLI, OpenCode and
//! Gemini CLI through the host, against `fake-agent-chat-host` copies found by the host's own
//! detection on a temp PATH (never the real CLIs, never the real PATH). The agent list, a chat
//! that changes model and then agent (the divider, a fresh session), declined and failed
//! turns, the prompt byte for byte on stdin, `chat.decide` refused for an agent without
//! cards, a chat whose agent is gone, a paired device, the per-agent preset flags, the
//! terminal. Fictional content only.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

mod chat_support;

use std::path::PathBuf;
use std::time::Duration;

use chat_support::*;
use nv_agent::chat::detect::DetectEnv;
use nv_core::{AgentInfo, AgentKind, Chat, ChatItemBody, ChatState, ToolStatus, TurnStatus};
use nv_host::ctx::Principal;
use nv_proto::{AgentPermsView, ErrorCode, TermSession};
use serde_json::{Value, json};

fn fake_agent() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-agent-chat-host"))
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// A chat host whose PATH (for detection only) holds the three fake agents.
struct AgentHost {
    h: ChatHost,
    bin: tempfile::TempDir,
}

impl AgentHost {
    async fn new() -> AgentHost {
        let h = chat_host().await;
        let bin = tempfile::tempdir().unwrap();
        for n in ["codex", "opencode", "gemini"] {
            std::fs::copy(fake_agent(), bin.path().join(exe(n))).unwrap();
        }
        let a = AgentHost { h, bin };
        a.detect().await;
        a
    }

    async fn detect(&self) -> Vec<AgentInfo> {
        let ctx = &self.h.host.ctx;
        ctx.services
            .agents
            .detect_with(
                ctx,
                DetectEnv::only_path(self.bin.path().as_os_str().to_owned()),
            )
            .await
    }

    async fn new_chat(&self, agent: &str, model: &str) -> Chat {
        let v = self
            .h
            .local(
                "chat.new",
                json!({ "cwd": self.h.cwd(), "agent": agent, "model": model }),
            )
            .await;
        serde_json::from_value(v).unwrap()
    }

    fn runs_of(&self, agent: &str) -> Vec<Value> {
        runs(&self.h.records())
            .into_iter()
            .filter(|r| r["agent"] == agent)
            .collect()
    }
}

fn args(run: &Value) -> Vec<String> {
    run["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn the_detected_agents_are_listed_with_what_they_can_do() {
    let a = AgentHost::new().await;
    let list: Vec<AgentInfo> =
        serde_json::from_value(a.h.local("agents.list", json!({})).await).unwrap();
    assert_eq!(
        list.iter().map(|x| x.kind).collect::<Vec<_>>(),
        AgentKind::ALL,
        "Claude Code (the chats' test double) and the three fakes"
    );
    let codex = &list[1];
    assert_eq!(codex.version.as_deref(), Some("0.160.0"));
    assert!(!codex.caps.permission_cards && codex.caps.tool_cards);
    assert!(list[0].caps.permission_cards);
    assert!(list[3].note.is_some(), "Gemini's terms caution");
    let refreshed: Vec<AgentInfo> =
        serde_json::from_value(a.h.local("agents.refresh", json!({})).await).unwrap();
    assert_eq!(refreshed, list, "a test host never probes the real PATH");
    // The flags each detected agent gets from the current preset (Usual by default).
    let perms: AgentPermsView =
        serde_json::from_value(a.h.local("agent_perms.get", json!({})).await).unwrap();
    let flags = |k: AgentKind| {
        perms
            .agents
            .iter()
            .find(|f| f.agent == k)
            .map(|f| f.flags.clone())
            .unwrap()
    };
    assert_eq!(
        flags(AgentKind::Codex),
        [
            "--sandbox",
            "workspace-write",
            "-c",
            "approval_policy=\"never\""
        ]
    );
    assert!(flags(AgentKind::Opencode).is_empty());
    assert_eq!(flags(AgentKind::Gemini), ["--approval-mode", "auto_edit"]);
    assert_eq!(flags(AgentKind::Claude)[0], "--settings");
    a.h.shutdown().await;
}

#[tokio::test]
async fn a_chat_changes_model_then_agent() {
    let a = AgentHost::new().await;
    let h = &a.h;
    // A model the agent does not list is refused.
    let e = h
        .call(
            &Principal::Local,
            "chat.new",
            json!({ "cwd": h.cwd(), "agent": "codex", "model": "gpt-not-listed" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    let chat = a.new_chat("codex", "gpt-fake-1").await;
    assert_eq!(chat.agent, AgentKind::Codex);
    assert!(chat.session_id.is_empty(), "Codex names its own session");
    h.send(&chat.id, "tool", "").await;
    let v = h.wait_idle(&chat.id, 1).await;
    let bodies: Vec<&ChatItemBody> = v.items.iter().map(|i| &i.body).collect();
    assert!(
        matches!(bodies[1], ChatItemBody::Tool { status: ToolStatus::Done, summary, .. } if summary == "cargo test --quiet")
    );
    assert!(
        matches!(bodies[2], ChatItemBody::Assistant { text, done: true } if text.contains("tide tests pass"))
    );
    assert_eq!(footer(&v).0, TurnStatus::Done);
    assert_eq!(footer(&v).2, 2520);
    assert_eq!(v.chat.session_id, "0199a213-81c0-7800-8aa1-bbab2a035a53");
    assert_eq!(v.read_only, None);
    let first = &a.runs_of("codex")[0];
    assert!(args(first).windows(2).any(|w| w == ["-m", "gpt-fake-1"]));
    assert!(!args(first).contains(&"resume".to_string()));
    // Usage is recorded under chat, with the agent in the step.
    let steps = h
        .host
        .ctx
        .store()
        .unwrap()
        .usage_by_step(nv_core::Timestamp::from_unix(0))
        .unwrap();
    assert!(
        steps
            .iter()
            .any(|(s, n, t)| s == "chat.codex" && *n == 1 && *t == 2520),
        "{steps:?}"
    );

    // The model from the next turn.
    let m = h
        .local("chat.set_model", json!({ "id": chat.id, "model": "" }))
        .await;
    assert_eq!(m["model"], "");
    h.send(&chat.id, "plain", "").await;
    h.wait_idle(&chat.id, 2).await;
    let second = &a.runs_of("codex")[1];
    assert!(!args(second).contains(&"-m".to_string()));
    assert!(
        args(second)
            .windows(2)
            .any(|w| w == ["resume", "0199a213-81c0-7800-8aa1-bbab2a035a53"]),
        "the same session"
    );

    // Another agent: a divider, a fresh session, the transcript kept.
    let c = h
        .local(
            "chat.set_agent",
            json!({ "id": chat.id, "agent": "gemini", "model": "flash" }),
        )
        .await;
    assert_eq!(c["agent"], "gemini");
    assert_eq!(c["sessionId"], "");
    let v = h.view(&chat.id).await;
    let divider = v.items.last().unwrap();
    assert_eq!(
        divider.body,
        ChatItemBody::Divider {
            text: "CONTINUED WITH GEMINI CLI · STARTS FRESH".into()
        }
    );
    assert!(
        v.items
            .iter()
            .filter(|i| matches!(i.body, ChatItemBody::User { .. }))
            .count()
            == 2
    );
    h.send(&chat.id, "plain", "").await;
    let v = h.wait_idle(&chat.id, 3).await;
    let g = &a.runs_of("gemini")[0];
    assert!(!args(g).contains(&"--resume".to_string()), "starts fresh");
    assert!(args(g).windows(2).any(|w| w == ["-m", "flash"]));
    assert!(v.items.iter().any(|i| matches!(&i.body, ChatItemBody::Assistant { text, .. } if text == "Tide tables are cached per station (fictional).")));
    assert_eq!(v.chat.session_id, "a1b2c3d4-e5f6-7890-abcd-ef1234567890");
    h.send(&chat.id, "plain", "").await;
    h.wait_idle(&chat.id, 4).await;
    let g2 = &a.runs_of("gemini")[1];
    assert!(
        args(g2)
            .windows(2)
            .any(|w| w == ["--resume", "a1b2c3d4-e5f6-7890-abcd-ef1234567890"])
    );
    // The picker remembers the last choice.
    let s = h.local("settings.get", json!({})).await;
    assert_eq!(s["chat"]["defaultAgent"], "gemini");
    assert_eq!(s["chat"]["defaultModels"]["gemini"], "flash");
    assert_eq!(s["chat"]["defaultModels"]["codex"], "");
    a.h.shutdown().await;
}

#[tokio::test]
async fn declined_and_failed_turns() {
    let a = AgentHost::new().await;
    let h = &a.h;
    let codex = a.new_chat("codex", "").await;
    h.send(&codex.id, "declined", "").await;
    let v = h.wait_idle(&codex.id, 1).await;
    let card = v
        .items
        .iter()
        .find_map(|i| match &i.body {
            ChatItemBody::Tool { status, output, .. } => Some((*status, output.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!(card.0, ToolStatus::Denied);
    assert_eq!(card.1, "CODEX DID NOT RUN THIS · NOT ALLOWED IN THIS MODE");
    assert_eq!(footer(&v).0, TurnStatus::Done);

    // Round 5 correction: a command the sandbox refused arrives `failed` with an
    // access-denied message; under `Usual` (the default preset) it stays a failed step with the
    // quiet mode line, and the footer shows the cached input apart, counted once.
    h.send(&codex.id, "sandboxed", "").await;
    let v = h.wait_idle(&codex.id, 2).await;
    let card = v
        .items
        .iter()
        .rev()
        .find_map(|i| match &i.body {
            ChatItemBody::Tool { status, output, .. } => Some((*status, output.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!(card.0, ToolStatus::Failed);
    assert!(
        card.1
            .starts_with("CODEX COULD NOT DO THIS IN THIS MODE\nSet-Content : Access to the path"),
        "{}",
        card.1
    );
    let cached = v.items.iter().rev().find_map(|i| match &i.body {
        ChatItemBody::TurnEnd { tokens, cached, .. } => Some((*tokens, *cached)),
        _ => None,
    });
    assert_eq!(cached, Some((2520, Some(2000))));

    let oc = a
        .new_chat("opencode", "demo-provider/tidewatch-small")
        .await;
    h.send(&oc.id, "exit", "").await;
    let v = h.wait_idle(&oc.id, 1).await;
    let (status, message, _) = footer(&v);
    assert_eq!(status, TurnStatus::Failed);
    assert!(message.unwrap().contains("private server stopped"));
    assert_eq!(
        v.chat.session_id, "ses_fake01",
        "the session it reported is kept"
    );
    h.send(&oc.id, "plain", "").await;
    let v = h.wait_idle(&oc.id, 2).await;
    assert_eq!(
        footer(&v).0,
        TurnStatus::Done,
        "OpenCode's turn ends at exit 0"
    );
    assert_eq!(footer(&v).2, 435);
    let run = &a.runs_of("opencode")[1];
    assert!(
        args(run)
            .windows(2)
            .any(|w| w == ["--session", "ses_fake01"])
    );
    assert_eq!(
        run["pwd"].as_str().map(|p| p.to_lowercase()),
        Some(h.cwd().to_lowercase())
    );

    let gem = a.new_chat("gemini", "").await;
    h.send(&gem.id, "fail", "").await;
    let v = h.wait_idle(&gem.id, 1).await;
    let (status, message, _) = footer(&v);
    assert_eq!(status, TurnStatus::Failed);
    assert!(message.unwrap().contains("Quota"));
    let codex2 = a.new_chat("codex", "").await;
    h.send(&codex2.id, "crash", "").await;
    let v = h.wait_idle(&codex2.id, 1).await;
    let (status, message, _) = footer(&v);
    assert_eq!(status, TurnStatus::Failed);
    assert!(
        message.unwrap().contains("broke on purpose"),
        "the CLI's own last words"
    );
    a.h.shutdown().await;
}

/// §9.5 through the host: the message reaches the agent byte for byte on stdin, and is in no
/// argument.
#[tokio::test]
async fn the_message_goes_on_stdin_byte_for_byte() {
    let a = AgentHost::new().await;
    let h = &a.h;
    for agent in ["codex", "opencode", "gemini"] {
        let chat = a.new_chat(agent, "").await;
        let text = format!(
            "{}\nSay \"hi\" & echo %USERPROFILE% ^| calc > x.txt\nline 'two' `three` $env:PATH\n",
            h.prompt("plain", "")
        );
        h.local("chat.send", json!({ "id": chat.id, "text": text }))
            .await;
        h.wait_idle(&chat.id, 1).await;
        let run = a.runs_of(agent).pop().unwrap();
        assert_eq!(run["prompt"].as_str(), Some(text.as_str()), "{agent}");
        for piece in [
            "\"hi\"",
            "%USERPROFILE%",
            "^|",
            "line 'two'",
            "Tell me about",
        ] {
            assert!(
                !args(&run).iter().any(|x| x.contains(piece)),
                "{agent}: {piece}"
            );
        }
        let names: Vec<String> = run["envNames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_str().unwrap().to_uppercase())
            .collect();
        assert!(
            !names
                .iter()
                .any(|n| n.starts_with("NV_") || n.starts_with("NOSTAVIO")),
            "{agent}: {names:?}"
        );
    }
    a.h.shutdown().await;
}

#[tokio::test]
async fn decide_is_refused_for_an_agent_without_cards() {
    let a = AgentHost::new().await;
    let chat = a.new_chat("codex", "").await;
    let e =
        a.h.call(
            &Principal::Local,
            "chat.decide",
            json!({ "requestId": "perm-none", "decision": "allow", "chatId": chat.id }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(
        e.message.contains("raises no permission cards"),
        "{}",
        e.message
    );
    // Without the chat, an unknown request is simply not waiting (as before).
    let e =
        a.h.call(
            &Principal::Local,
            "chat.decide",
            json!({ "requestId": "perm-none", "decision": "allow" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    a.h.shutdown().await;
}

#[tokio::test]
async fn a_chat_whose_agent_is_gone_is_read_only() {
    let a = AgentHost::new().await;
    let h = &a.h;
    let chat = a.new_chat("opencode", "").await;
    // OpenCode is uninstalled: detection no longer finds it.
    std::fs::remove_file(a.bin.path().join(exe("opencode"))).unwrap();
    let list = a.detect().await;
    assert!(!list.iter().any(|x| x.kind == AgentKind::Opencode));
    let v = h.view(&chat.id).await;
    let why = v.read_only.unwrap();
    assert!(why.contains("OpenCode is no longer found"), "{why}");
    let e = h
        .call(
            &Principal::Local,
            "chat.send",
            json!({ "id": chat.id, "text": "hello" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Unavailable);
    let e = h
        .call(
            &Principal::Local,
            "chat.open_terminal",
            json!({ "id": chat.id }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Unavailable);
    let e = h
        .call(
            &Principal::Local,
            "chat.new",
            json!({ "cwd": h.cwd(), "agent": "opencode" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Unavailable);
    // It can continue on an agent that is here.
    let c = h
        .local(
            "chat.set_agent",
            json!({ "id": chat.id, "agent": "claude", "model": "sonnet" }),
        )
        .await;
    assert_eq!(c["agent"], "claude");
    assert!(
        !c["sessionId"].as_str().unwrap().is_empty(),
        "Claude Code's session is named up front"
    );
    assert_eq!(h.view(&chat.id).await.read_only, None);
    a.h.shutdown().await;
}

#[tokio::test]
async fn a_paired_device_lists_agents_and_starts_a_chat_on_one() {
    let a = AgentHost::new().await;
    let h = &a.h;
    // A folder this PC has used for a chat already (a device picks among those).
    let local = a.new_chat("claude", "sonnet").await;
    let dev = Principal::Device("dev-1".into());
    let list = h.call(&dev, "agents.list", json!({})).await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 4);
    for agent in ["codex", "opencode", "gemini"] {
        let c: Chat = serde_json::from_value(
            h.call(
                &dev,
                "chat.new",
                json!({ "cwd": local.cwd, "agent": agent }),
            )
            .await
            .unwrap(),
        )
        .unwrap();
        assert_eq!(c.agent.as_str(), agent);
        h.call(
            &dev,
            "chat.send",
            json!({ "id": c.id, "text": h.prompt("plain", "") }),
        )
        .await
        .unwrap();
        let v = h.wait_idle(&c.id, 1).await;
        assert_eq!(footer(&v).0, TurnStatus::Done, "{agent}");
        h.call(&dev, "chat.set_model", json!({ "id": c.id, "model": "" }))
            .await
            .unwrap();
    }
    h.call(&dev, "agents.refresh", json!({})).await.unwrap();
    a.h.shutdown().await;
}

#[tokio::test]
async fn open_in_terminal_runs_the_agents_own_resume() {
    let a = AgentHost::new().await;
    let h = &a.h;
    let chat = a.new_chat("codex", "").await;
    // No session yet: nothing to open.
    let e = h
        .call(
            &Principal::Local,
            "chat.open_terminal",
            json!({ "id": chat.id }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Conflict);
    h.send(&chat.id, "plain", "").await;
    h.wait_idle(&chat.id, 1).await;
    let term: TermSession = serde_json::from_value(
        h.local("chat.open_terminal", json!({ "id": chat.id }))
            .await,
    )
    .unwrap();
    assert!(term.alive);
    assert!(term.title.starts_with("Codex CLI"));
    // The fake prints and exits, the shell runs `exit`: the chat is unlocked again.
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if h.view(&chat.id).await.chat.state == ChatState::Idle {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "still locked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    a.h.shutdown().await;
}
