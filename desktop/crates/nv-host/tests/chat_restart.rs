//! A chat across a host restart (a turn that was running is marked stopped; the next turn
//! resumes the session) and the terminal lock (`chat.open_terminal` locks until that terminal
//! ends or `chat.release`). The terminal runs the fake CLI in a real PowerShell.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

mod chat_support;

use std::time::Duration;

use chat_support::*;
use nv_core::{ChatItem, ChatItemBody, ChatState, PermissionDecision, TurnStatus};
use nv_host::ctx::Principal;
use nv_proto::{ErrorCode, TermSession};
use serde_json::json;

#[tokio::test]
async fn a_turn_running_when_the_host_stopped_is_marked_stopped_and_the_chat_resumes() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    h.send(&chat.id, "plain", "").await;
    h.wait_idle(&chat.id, 1).await;
    // As a host that died mid-turn leaves it: turn 2 running, half a reply, a waiting card.
    {
        let store = h.host.ctx.store().unwrap();
        let mut c = store.chat(&chat.id).unwrap().unwrap();
        c.state = ChatState::NeedsYou;
        c.turns = 2;
        store.upsert_chat(&c).unwrap();
        let seq = store.next_chat_seq(&chat.id).unwrap();
        let item = |n: u32, body| ChatItem {
            id: format!("{}-i{}", chat.id, seq + n),
            chat_id: chat.id.clone(),
            seq: seq + n,
            turn: 2,
            body,
            ..ChatItem::default()
        };
        store
            .upsert_chat_items(&[
                item(
                    0,
                    ChatItemBody::User {
                        text: "And the harbour?".into(),
                    },
                ),
                item(
                    1,
                    ChatItemBody::Assistant {
                        text: "The harbour".into(),
                        done: false,
                    },
                ),
                item(
                    2,
                    ChatItemBody::Permission {
                        request_id: "perm-old".into(),
                        tool: "Bash".into(),
                        summary: "Check the style".into(),
                        detail: "make lint".into(),
                        prefix: Some("make lint".into()),
                        decision: None,
                    },
                ),
            ])
            .unwrap();
    }
    let (data, folder) = h.shutdown().await;

    let h = host_on(data, folder).await;
    let v = h.view(&chat.id).await;
    assert_eq!(v.chat.state, ChatState::Idle);
    let turn2: Vec<&ChatItem> = v.items.iter().filter(|i| i.turn == 2).collect();
    assert!(matches!(
        turn2[1].body,
        ChatItemBody::Assistant { done: true, .. }
    ));
    assert!(matches!(
        turn2[2].body,
        ChatItemBody::Permission {
            decision: Some(PermissionDecision::Deny),
            ..
        }
    ));
    let (status, message, _) = footer(&v);
    assert_eq!(status, TurnStatus::Stopped);
    assert!(message.unwrap().contains("host stopped"));
    // The old card cannot be answered.
    let e = h
        .call(
            &Principal::Local,
            "chat.decide",
            json!({ "requestId": "perm-old", "decision": "allow" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);

    // The next turn resumes the same session.
    h.send(&chat.id, "plain", "").await;
    h.wait_idle(&chat.id, 3).await;
    let runs = runs(&h.records());
    assert_eq!(runs.len(), 2);
    assert_eq!(
        arg_after(&runs[1], "--resume"),
        Some(chat.session_id.clone())
    );
    h.shutdown().await;
}

async fn wait_state(h: &ChatHost, chat: &str, want: impl Fn(&ChatState) -> bool) -> ChatState {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let s = h.view(chat).await.chat.state;
        if want(&s) {
            return s;
        }
        assert!(tokio::time::Instant::now() < deadline, "state stayed {s:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn the_terminal_locks_the_chat_until_it_ends() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    h.send(&chat.id, "plain", "").await;
    h.wait_idle(&chat.id, 1).await;

    let term: TermSession = serde_json::from_value(
        h.local("chat.open_terminal", json!({ "id": chat.id }))
            .await,
    )
    .unwrap();
    assert!(term.alive);
    let state = h.view(&chat.id).await.chat.state;
    // Locked (unless the fake already came and went).
    if state != ChatState::Idle {
        assert_eq!(
            state,
            ChatState::InTerminal {
                session_id: term.id.clone()
            }
        );
        let e = h
            .call(
                &Principal::Local,
                "chat.send",
                json!({ "id": chat.id, "text": "hello" }),
            )
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Conflict);
        assert!(e.message.contains("Terminals"), "{}", e.message);
    }
    // The fake exits, the shell runs `exit`: the terminal ends and the chat is unlocked.
    wait_state(&h, &chat.id, |s| *s == ChatState::Idle).await;
    h.shutdown().await;
}

#[tokio::test]
async fn release_brings_the_chat_back_while_the_terminal_still_runs() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    // A session the fake keeps open in the terminal.
    {
        let store = h.host.ctx.store().unwrap();
        let mut c = store.chat(&chat.id).unwrap().unwrap();
        c.session_id = "fake-hold-0000-4000-8000-000000000001".into();
        store.upsert_chat(&c).unwrap();
    }
    let term: TermSession = serde_json::from_value(
        h.local("chat.open_terminal", json!({ "id": chat.id }))
            .await,
    )
    .unwrap();
    assert_eq!(
        h.view(&chat.id).await.chat.state,
        ChatState::InTerminal {
            session_id: term.id.clone()
        }
    );
    // Opening it twice is refused.
    let twice = h
        .call(
            &Principal::Local,
            "chat.open_terminal",
            json!({ "id": chat.id }),
        )
        .await
        .unwrap_err();
    assert_eq!(twice.code, ErrorCode::Conflict);
    // Still locked a moment later: the terminal has not ended.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(matches!(
        h.view(&chat.id).await.chat.state,
        ChatState::InTerminal { .. }
    ));
    let released = h.local("chat.release", json!({ "id": chat.id })).await;
    assert_eq!(released["state"]["kind"], "idle");
    assert!(
        h.host.ctx.services.terminals.pid_of(&term.id).is_some(),
        "release leaves the terminal running"
    );
    h.local("term.close", json!({ "sessionId": term.id })).await;
    h.shutdown().await;
}
