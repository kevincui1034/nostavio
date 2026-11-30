//! Chat turns through the host, driven by the fake CLI: two turns (`--session-id` then
//! `--resume`, the same settings each time), a tool card, permission cards allowed, denied and
//! always allowed (the list grows; the next turn's settings carry it), stop (the process tree
//! dies), a crash, a malformed line, an error result, one turn at a time, the settings
//! document for each preset, usage under `chat`, and the pace of `chat.item`.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

mod chat_support;

use std::time::Duration;

use chat_support::*;
use nv_core::{
    AgentPerms, ChatItemBody, ChatState, PermPreset, PermissionDecision, Timestamp, ToolStatus,
    ToolVerb, TurnStatus, settings_document,
};
use nv_proto::{ErrorCode, Event};
use serde_json::{Value, json};

#[tokio::test]
async fn two_turns_resume_with_the_same_settings_and_record_usage() {
    let h = chat_host().await;
    let since = Timestamp::now();
    let mut bus = h.host.ctx.bus.subscribe();
    let chat = h.new_chat().await;
    assert_eq!(chat.state, ChatState::Idle);
    assert_eq!(chat.turns, 0);
    assert!(!chat.session_id.is_empty());

    let sent = h.send(&chat.id, "plain", "").await;
    assert_eq!(sent.state, ChatState::Running);
    assert!(sent.title.starts_with("Tell me about the tides."));
    let v = h.wait_idle(&chat.id, 1).await;
    assert!(matches!(&v.items[0].body, ChatItemBody::User { text } if text.contains("tides")));
    assert_eq!(
        v.items[1].body,
        ChatItemBody::Assistant {
            text: "Tide tables are cached per station.".into(),
            done: true
        }
    );
    let (status, message, tokens) = footer(&v);
    assert_eq!((status, message, tokens), (TurnStatus::Done, None, 646));
    // Items in order, ids by chat and sequence.
    for (n, i) in v.items.iter().enumerate() {
        assert_eq!(i.seq as usize, n);
        assert_eq!(i.id, format!("{}-i{n}", chat.id));
        assert_eq!(i.turn, 1);
    }

    h.send(&chat.id, "plain", "").await;
    let v2 = h.wait_idle(&chat.id, 2).await;
    assert_eq!(v2.items.len(), 6);
    assert!(v2.items[3..].iter().all(|i| i.turn == 2));

    let runs = runs(&h.records());
    assert_eq!(runs.len(), 2);
    assert_eq!(
        arg_after(&runs[0], "--session-id"),
        Some(chat.session_id.clone())
    );
    assert_eq!(arg_after(&runs[0], "--resume"), None);
    assert_eq!(
        arg_after(&runs[1], "--resume"),
        Some(chat.session_id.clone())
    );
    assert_eq!(arg_after(&runs[1], "--session-id"), None);
    for flag in ["--settings", "--permission-prompt-tool", "--model"] {
        assert_eq!(
            arg_after(&runs[0], flag),
            arg_after(&runs[1], flag),
            "{flag}"
        );
    }
    assert_eq!(
        arg_after(&runs[0], "--permission-prompt-tool").as_deref(),
        Some("mcp__nostavio__decide")
    );
    assert_eq!(arg_after(&runs[0], "--model").as_deref(), Some("sonnet"));
    for r in &runs {
        let mcp = arg_after(r, "--mcp-config").unwrap();
        assert!(mcp.ends_with(".mcp.json"), "{mcp}");
        assert!(
            mcp.starts_with(h.data.path().to_string_lossy().as_ref()),
            "the MCP config lives in the data folder: {mcp}"
        );
        assert!(
            !std::path::Path::new(&mcp).exists(),
            "removed after the turn"
        );
        assert!(!r["promptOnStdin"].as_bool().unwrap());
        assert!(r["partial"].as_bool().unwrap());
        assert_eq!(
            std::fs::canonicalize(r["cwd"].as_str().unwrap()).unwrap(),
            std::fs::canonicalize(h.folder.path()).unwrap()
        );
    }

    // Usage: two rows under `chat`.
    let by_step = h.host.ctx.store().unwrap().usage_by_step(since).unwrap();
    assert!(
        by_step.contains(&("chat".to_string(), 2, 1292)),
        "{by_step:?}"
    );

    // chat.item kept its pace: after the user's own item, events at least ~30 ms apart.
    let mut stamps = Vec::new();
    while let Ok(env) = bus.try_recv() {
        if let Event::ChatItems { chat_id, items } = &env.event
            && *chat_id == chat.id
            && !items
                .iter()
                .all(|i| matches!(i.body, ChatItemBody::User { .. }))
        {
            stamps.push(env.at.unix_millis());
        }
    }
    assert!(stamps.len() >= 2, "{stamps:?}");
    for w in stamps.windows(2) {
        assert!(
            w[1] - w[0] >= 30,
            "chat.item faster than 30 a second: {stamps:?}"
        );
    }
    h.shutdown().await;
}

#[tokio::test]
async fn a_tool_call_becomes_a_card() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    h.send(&chat.id, "tool", "").await;
    let v = h.wait_idle(&chat.id, 1).await;
    let card = v
        .items
        .iter()
        .find_map(|i| match &i.body {
            ChatItemBody::Tool {
                tool,
                verb,
                status,
                summary,
                output,
                ms,
                ..
            } => Some((
                tool.clone(),
                *verb,
                *status,
                summary.clone(),
                output.clone(),
                *ms,
            )),
            _ => None,
        })
        .unwrap();
    assert_eq!(card.0, "Read");
    assert_eq!(card.1, ToolVerb::Read);
    assert_eq!(card.2, ToolStatus::Done);
    assert_eq!(card.3, "src/tides.rs");
    assert!(card.4.contains("harbour_offset"));
    assert!(card.5.is_some());
    assert_eq!(footer(&v).0, TurnStatus::Done);
    h.shutdown().await;
}

fn decision(records: &[Value]) -> Value {
    records
        .iter()
        .find_map(|r| r.get("decision").cloned())
        .expect("the fake recorded the decision")
}

fn tool_status(v: &nv_proto::ChatView) -> ToolStatus {
    v.items
        .iter()
        .find_map(|i| match &i.body {
            ChatItemBody::Tool { status, .. } => Some(*status),
            _ => None,
        })
        .unwrap()
}

#[tokio::test]
async fn a_permission_card_allowed() {
    let h = chat_host().await;
    let mut bus = h.host.ctx.bus.subscribe();
    let chat = h.new_chat().await;
    h.send(&chat.id, "permission", "").await;
    let card = h.wait_card(&chat.id).await;
    match &card.body {
        ChatItemBody::Permission {
            tool,
            summary,
            detail,
            prefix,
            ..
        } => {
            assert_eq!(tool, "Bash");
            assert_eq!(summary, "Check the style");
            assert_eq!(detail, "make lint");
            assert_eq!(prefix.as_deref(), Some("make lint"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(h.view(&chat.id).await.chat.state, ChatState::NeedsYou);
    let ChatItemBody::Permission { request_id, .. } = &card.body else {
        unreachable!()
    };
    let settled = h
        .local(
            "chat.decide",
            json!({ "requestId": request_id, "decision": "allow" }),
        )
        .await;
    assert_eq!(settled["body"]["decision"], "allow");
    let v = h.wait_idle(&chat.id, 1).await;
    assert_eq!(tool_status(&v), ToolStatus::Done);
    assert_eq!(decision(&h.records())["behavior"], "allow");
    // A second answer to the same card is refused.
    let again = h
        .call(
            &nv_host::ctx::Principal::Local,
            "chat.decide",
            json!({ "requestId": request_id, "decision": "deny" }),
        )
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::NotFound);
    // chat.permission: raised, then settled.
    let mut seen = Vec::new();
    while let Ok(env) = bus.try_recv() {
        if let Event::ChatPermission { item, .. } = env.event
            && let ChatItemBody::Permission { decision, .. } = item.body
        {
            seen.push(decision);
        }
    }
    assert_eq!(seen, [None, Some(PermissionDecision::Allow)]);
    h.shutdown().await;
}

#[tokio::test]
async fn a_permission_card_denied() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    h.send(&chat.id, "permission", "").await;
    let card = h.wait_card(&chat.id).await;
    let ChatItemBody::Permission { request_id, .. } = &card.body else {
        unreachable!()
    };
    h.local(
        "chat.decide",
        json!({ "requestId": request_id, "decision": "deny" }),
    )
    .await;
    let v = h.wait_idle(&chat.id, 1).await;
    assert_eq!(tool_status(&v), ToolStatus::Denied);
    let d = decision(&h.records());
    assert_eq!(d["behavior"], "deny");
    assert!(d["message"].as_str().unwrap().contains("denied"));
    assert_eq!(footer(&v).0, TurnStatus::Done);
    h.shutdown().await;
}

#[tokio::test]
async fn always_allow_grows_the_list_and_the_next_turn_carries_it() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    let before: AgentPerms =
        serde_json::from_value(h.local("agent_perms.get", json!({})).await["perms"].clone())
            .unwrap();
    assert!(!before.allowed_commands.contains(&"make lint".to_string()));

    h.send(&chat.id, "permission", "").await;
    let card = h.wait_card(&chat.id).await;
    let ChatItemBody::Permission { request_id, .. } = &card.body else {
        unreachable!()
    };
    h.local(
        "chat.decide",
        json!({ "requestId": request_id, "decision": "always" }),
    )
    .await;
    let v = h.wait_idle(&chat.id, 1).await;
    assert_eq!(tool_status(&v), ToolStatus::Done);
    let view = h.local("agent_perms.get", json!({})).await;
    let after: AgentPerms = serde_json::from_value(view["perms"].clone()).unwrap();
    assert_eq!(
        after.allowed_commands.len(),
        before.allowed_commands.len() + 1
    );
    assert_eq!(
        after.allowed_commands.last().map(String::as_str),
        Some("make lint")
    );
    let allow = view["document"]["permissions"]["allow"].as_array().unwrap();
    assert!(allow.contains(&json!("Bash(make lint *)")));

    // The next turn's --settings carries it.
    h.send(&chat.id, "plain", "").await;
    h.wait_idle(&chat.id, 2).await;
    let runs = runs(&h.records());
    let first: Value = serde_json::from_str(&arg_after(&runs[0], "--settings").unwrap()).unwrap();
    let next: Value = serde_json::from_str(&arg_after(&runs[1], "--settings").unwrap()).unwrap();
    let has = |doc: &Value, rule: &str| {
        doc["permissions"]["allow"]
            .as_array()
            .unwrap()
            .contains(&json!(rule))
    };
    assert!(!has(&first, "Bash(make lint)") && !has(&first, "Bash(make lint *)"));
    assert!(has(&next, "Bash(make lint)") && has(&next, "Bash(make lint *)"));
    assert_eq!(
        next,
        settings_document(&after, &h.cwd(), &h.data_dir()),
        "exactly the document for the stored permissions"
    );
    h.shutdown().await;
}

#[tokio::test]
async fn always_is_refused_for_a_card_without_a_prefix() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    // `rm` never gets a prefix.
    h.send(&chat.id, "permission", "fake-command=rm -rf build;")
        .await;
    let card = h.wait_card(&chat.id).await;
    let ChatItemBody::Permission {
        request_id, prefix, ..
    } = &card.body
    else {
        unreachable!()
    };
    assert_eq!(*prefix, None);
    let err = h
        .call(
            &nv_host::ctx::Principal::Local,
            "chat.decide",
            json!({ "requestId": request_id, "decision": "always" }),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    // Still waiting; deny ends it.
    h.local(
        "chat.decide",
        json!({ "requestId": request_id, "decision": "deny" }),
    )
    .await;
    h.wait_idle(&chat.id, 1).await;
    h.shutdown().await;
}

#[tokio::test]
async fn stop_mid_turn_kills_the_process_tree_and_keeps_what_arrived() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    h.send(&chat.id, "long", "").await;
    let deadline = tokio::time::Instant::now() + WAIT;
    let grandchild = loop {
        if let Some(pid) = h.records().iter().find_map(|r| r["grandchildPid"].as_u64()) {
            break pid;
        }
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(40)).await;
    };
    // One turn at a time: a second message is refused, not queued.
    let busy = h
        .call(
            &nv_host::ctx::Principal::Local,
            "chat.send",
            json!({ "id": chat.id, "text": "and another thing" }),
        )
        .await
        .unwrap_err();
    assert_eq!(busy.code, ErrorCode::Conflict);
    assert!(busy.message.contains("Stop"), "{}", busy.message);

    h.local("chat.stop", json!({ "id": chat.id })).await;
    let v = h.wait_idle(&chat.id, 1).await;
    assert_eq!(footer(&v).0, TurnStatus::Stopped);
    assert!(v.items.iter().any(|i| matches!(
        &i.body,
        ChatItemBody::Assistant { text, done: true } if text.contains("tide tables")
    )));
    assert!(
        wait_dead(grandchild).await,
        "grandchild {grandchild} survived the stop"
    );
    h.shutdown().await;
}

#[tokio::test]
async fn stop_while_a_card_waits_denies_it() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    h.send(&chat.id, "permission", "").await;
    h.wait_card(&chat.id).await;
    h.local("chat.stop", json!({ "id": chat.id })).await;
    let v = h.wait_idle(&chat.id, 1).await;
    assert_eq!(footer(&v).0, TurnStatus::Stopped);
    assert!(v.items.iter().any(|i| matches!(
        i.body,
        ChatItemBody::Permission {
            decision: Some(PermissionDecision::Deny),
            ..
        }
    )));
    assert!(!v.items.iter().any(|i| i.is_waiting_permission()));
    h.shutdown().await;
}

#[tokio::test]
async fn a_crash_a_malformed_line_and_an_error_result() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    h.send(&chat.id, "crash", "").await;
    let v = h.wait_idle(&chat.id, 1).await;
    let (status, message, _) = footer(&v);
    assert_eq!(status, TurnStatus::Failed);
    assert!(
        message
            .as_deref()
            .unwrap()
            .contains("the fake broke on purpose"),
        "{message:?}"
    );
    assert!(v.items.iter().any(|i| matches!(
        &i.body,
        ChatItemBody::Assistant { text, done: true } if text == "Half a sen"
    )));

    h.send(&chat.id, "malformed", "").await;
    let v = h.wait_idle(&chat.id, 2).await;
    assert_eq!(footer(&v).0, TurnStatus::Done);
    assert!(v.items.iter().any(|i| matches!(
        &i.body,
        ChatItemBody::Assistant { text, .. } if text == "Still here."
    )));

    h.send(&chat.id, "error", "").await;
    let v = h.wait_idle(&chat.id, 3).await;
    let (status, message, _) = footer(&v);
    assert_eq!(status, TurnStatus::Failed);
    assert_eq!(
        message.as_deref(),
        Some("The fake model refused (fictional).")
    );
    h.shutdown().await;
}

#[tokio::test]
async fn the_settings_document_passed_is_the_foundations_for_each_preset() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    for (n, preset) in [PermPreset::Ask, PermPreset::Usual, PermPreset::Everything]
        .into_iter()
        .enumerate()
    {
        let perms = AgentPerms {
            preset,
            ..AgentPerms::default()
        };
        let view = h.local("agent_perms.set", json!({ "perms": perms })).await;
        assert_eq!(
            view["document"],
            settings_document(&perms, "<the chat's folder>", &h.data_dir())
        );
        h.send(&chat.id, "plain", "").await;
        h.wait_idle(&chat.id, n as u32 + 1).await;
        let run = runs(&h.records()).pop().unwrap();
        let passed: Value = serde_json::from_str(&arg_after(&run, "--settings").unwrap()).unwrap();
        assert_eq!(passed, run["settings"], "the fake read it as JSON");
        assert_eq!(
            passed,
            settings_document(&perms, &h.cwd(), &h.data_dir()),
            "{preset:?}"
        );
        // The always-denied rules are in every preset: the data folder and the credentials.
        let deny = passed["permissions"]["deny"].as_array().unwrap();
        let data_rule = format!("Read({}/**)", nv_core::rule_path(&h.data_dir()));
        assert!(deny.contains(&json!(data_rule)), "{preset:?}");
        for p in nv_core::ALWAYS_DENIED {
            assert!(
                deny.contains(&json!(format!("Read({p})"))),
                "{preset:?} {p}"
            );
            assert!(
                deny.contains(&json!(format!("Edit({p})"))),
                "{preset:?} {p}"
            );
        }
    }
    h.shutdown().await;
}

/// Round 5: the chat view says whether the folder is still there and which git branch it is on
/// (read from `.git/HEAD`); a chat whose folder is gone refuses a message plainly.
#[tokio::test]
async fn the_view_reports_the_folder_and_its_branch() {
    let h = chat_host().await;
    let chat = h.new_chat().await;
    let v = h.view(&chat.id).await;
    assert!(!v.folder_missing);
    assert_eq!(v.branch, None, "not a repository");
    let git = h.folder.path().join("notes").join(".git");
    std::fs::create_dir_all(&git).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/tide-tables\n").unwrap();
    let sub = h.folder.path().join("notes").display().to_string();
    let c2: nv_core::Chat = serde_json::from_value(
        h.local("chat.new", json!({ "cwd": sub, "model": "" }))
            .await,
    )
    .unwrap();
    assert_eq!(h.view(&c2.id).await.branch.as_deref(), Some("tide-tables"));
    std::fs::remove_dir_all(h.folder.path().join("notes")).unwrap();
    let v = h.view(&c2.id).await;
    assert!(v.folder_missing && v.branch.is_none());
    let e = h
        .call(
            &nv_host::ctx::Principal::Local,
            "chat.send",
            json!({ "id": c2.id, "text": "Are you there?" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    assert_eq!(e.message, nv_host::services::chat::FOLDER_GONE);
    h.shutdown().await;
}
