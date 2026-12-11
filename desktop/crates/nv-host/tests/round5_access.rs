//! Round 5 contract (`nostavio-round5-build.md` §2.5, §2.6; `nostavio-chat-permissions.md` §5,
//! §7): who may call the new methods, enforced in the router now; every new method is routed
//! to its stub; the connection kinds. The bare-token restriction itself is area D's (the
//! `#[ignore]`d placeholder below fails until it lands).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use nv_host::ctx::{ConnKind, Principal};
use nv_host::rpc::{BRIDGE_ONLY, authorize};
use nv_host::{HostConfig, start};
use nv_proto::*;
use serde_json::{Value, json};

fn device() -> Principal {
    Principal::Device("dev-1".into())
}

fn code(who: &Principal, method: &str, params: &Value) -> Option<ErrorCode> {
    authorize(Some(who), method, params).err().map(|e| e.code)
}

fn b64(bytes: &[u8]) -> String {
    Bytes(bytes.to_vec()).to_base64()
}

#[test]
fn a_device_imports_only_files_it_uploads() {
    let upload = b64(b"%PDF-1.7 fictional");
    let allowed = [
        json!({ "source": { "kind": "resume", "file": "cv.pdf" }, "upload": upload }),
        json!({ "source": { "kind": "linkedin", "file": "export.zip" }, "upload": upload }),
        json!({ "source": { "kind": "applications", "file": "t.csv" }, "upload": upload, "columns": { "company": "Company" } }),
    ];
    for p in &allowed {
        assert_eq!(code(&device(), "import.read", p), None, "{p}");
        assert_eq!(code(&Principal::Local, "import.read", p), None, "{p}");
    }
    let refused = [
        // A host path, with or without the bytes.
        json!({ "source": { "kind": "resume", "file": "cv.pdf" }, "path": "C:\\Users\\someone\\cv.pdf" }),
        json!({ "source": { "kind": "resume", "file": "cv.pdf" }, "path": "C:\\cv.pdf", "upload": upload }),
        // Nothing uploaded.
        json!({ "source": { "kind": "resume", "file": "cv.pdf" } }),
        // A folder, the PC's projects, GitHub: never through import.read from a device.
        json!({ "source": { "kind": "notesFolder", "path": "D:\\notes" }, "upload": upload }),
        json!({ "source": { "kind": "projects" }, "upload": upload }),
        json!({ "source": { "kind": "github", "user": "juno" }, "upload": upload }),
        // Unreadable.
        json!({ "source": "resume" }),
    ];
    for p in &refused {
        assert_eq!(
            code(&device(), "import.read", p),
            Some(ErrorCode::Forbidden),
            "{p}"
        );
    }
    // The host PC's window may name host paths and folders.
    for p in &refused[..5] {
        assert_eq!(code(&Principal::Local, "import.read", p), None, "{p}");
    }
    // The résumé fallback: the same file rule.
    let ai_up = json!({ "file": "cv.pdf", "upload": upload });
    let ai_path = json!({ "file": "cv.pdf", "path": "C:\\cv.pdf" });
    assert_eq!(code(&device(), "import.read_with_ai", &ai_up), None);
    assert_eq!(
        code(&device(), "import.read_with_ai", &ai_path),
        Some(ErrorCode::Forbidden)
    );
    assert_eq!(
        code(&Principal::Local, "import.read_with_ai", &ai_path),
        None
    );
    // Scanning the PC is the host PC's alone; GitHub, the review, apply, drafts and history
    // are open to a device.
    assert_eq!(
        code(&device(), "import.find_projects", &json!({})),
        Some(ErrorCode::Forbidden)
    );
    assert_eq!(
        code(&device(), "import.stop_find", &json!({})),
        Some(ErrorCode::Forbidden)
    );
    for (m, p) in [
        ("import.github", json!({ "user": "juno-marsh" })),
        ("import.review", json!({ "batches": [] })),
        ("import.apply", json!({ "review": {} })),
        ("import.draft_bullets", json!({ "noteIds": ["tidewatch"] })),
        ("history.list", json!({})),
        ("history.remove", json!({ "id": "hist-1" })),
    ] {
        assert_eq!(code(&device(), m, &p), None, "{m}");
    }
}

#[test]
fn a_device_never_changes_the_scan_rules() {
    let no_scan = json!({ "rules": { "skillWords": { "add": ["Phlebotomy"] } } });
    let scan = json!({ "rules": { "scan": { "mode": "pickedFolders", "folders": ["D:\\work"] } } });
    assert_eq!(code(&device(), "rules.set", &no_scan), None);
    assert_eq!(
        code(&device(), "rules.set", &scan),
        Some(ErrorCode::Forbidden)
    );
    assert_eq!(
        code(&device(), "rules.set", &json!({})),
        Some(ErrorCode::Forbidden)
    );
    assert_eq!(code(&Principal::Local, "rules.set", &scan), None);

    let tables = json!({ "tables": ["aliases", "dependencySkills"] });
    let every = json!({ "tables": [] });
    let with_scan = json!({ "tables": ["aliases", "scan"] });
    assert_eq!(code(&device(), "rules.reset", &tables), None);
    assert_eq!(
        code(&device(), "rules.reset", &every),
        Some(ErrorCode::Forbidden)
    );
    assert_eq!(
        code(&device(), "rules.reset", &with_scan),
        Some(ErrorCode::Forbidden)
    );
    assert_eq!(code(&Principal::Local, "rules.reset", &every), None);

    let file = |set: Value| json!({ "data": b64(set.to_string().as_bytes()) });
    let plain = file(json!({ "topics": { "add": ["Grid data"] } }));
    let scanning = file(json!({ "scan": { "depth": 3 } }));
    let garbage = json!({ "data": b64(b"not json") });
    assert_eq!(code(&device(), "rules.import", &plain), None);
    assert_eq!(
        code(&device(), "rules.import", &scanning),
        Some(ErrorCode::Forbidden)
    );
    assert_eq!(
        code(&device(), "rules.import", &garbage),
        Some(ErrorCode::Forbidden)
    );
    assert_eq!(code(&Principal::Local, "rules.import", &scanning), None);
    // Reading and exporting the rules, and the AI switches, are open to a device.
    for m in ["rules.get", "rules.export", "ai_use.get"] {
        assert_eq!(code(&device(), m, &json!({})), None, "{m}");
    }
    assert_eq!(code(&device(), "ai_use.set", &json!({ "aiUse": {} })), None);
}

#[test]
fn a_device_chats_and_answers_cards_but_never_sets_the_permissions() {
    for m in [
        "chat.list",
        "chat.get",
        "chat.new",
        "chat.send",
        "chat.stop",
        "chat.decide",
        "chat.rename",
        "chat.remove",
        "chat.open_terminal",
        "chat.release",
        "agent_perms.get",
    ] {
        assert_eq!(code(&device(), m, &json!({})), None, "{m}");
    }
    assert_eq!(
        code(&device(), "agent_perms.set", &json!({ "perms": {} })),
        Some(ErrorCode::Forbidden)
    );
    assert_eq!(
        code(
            &Principal::Local,
            "agent_perms.set",
            &json!({ "perms": {} })
        ),
        None
    );
}

/// Nothing else changes: a bare local-token connection is treated as the window for every
/// method but the bridge-only ones (area D, round 5); the kinds map one to one.
#[test]
fn connection_kinds_default_so_nothing_changes() {
    assert_eq!(Principal::Local.conn_kind(), ConnKind::Bridge);
    assert_eq!(device().conn_kind(), ConnKind::Device);
    assert_eq!(Principal::BareLocal.conn_kind(), ConnKind::BareToken);
    assert!(Principal::BareLocal.is_local() && Principal::Local.is_local());
    assert!(!device().is_local());
    for m in METHOD_NAMES {
        if is_pre_auth(m) || BRIDGE_ONLY.contains(m) || nv_host::rpc::BRIDGE_ONLY_EXTRA.contains(m)
        {
            continue;
        }
        assert_eq!(
            authorize(Some(&Principal::BareLocal), m, &json!({})).is_ok(),
            authorize(Some(&Principal::Local), m, &json!({})).is_ok(),
            "{m}"
        );
    }
    assert_eq!(
        BRIDGE_ONLY,
        [
            "apps.approve_submit",
            "sessions.set_trust",
            "agent_perms.set",
            "chat.decide"
        ]
    );
    for m in BRIDGE_ONLY {
        assert!(METHOD_NAMES.contains(m), "{m}");
    }
    // The methods that would launder a bare connection into an approval, written out (Web
    // view's: linking this PC to an account, reading its code, undoing it, the token by hand;
    // the security round's answer to a GitHub name a re-check showed; installing Claude Code,
    // which takes the user's own click in the window).
    assert_eq!(
        nv_host::rpc::BRIDGE_ONLY_EXTRA,
        [
            "batch.approve",
            "pair.start",
            "pair.confirm",
            "automation.check_confinement",
            "website.link_start",
            "website.link_view",
            "website.link_cancel",
            "website.unlink",
            "website.set_token",
            "website.github_offer",
            "setup.install_claude",
        ]
    );
    for m in nv_host::rpc::BRIDGE_ONLY_EXTRA {
        assert!(METHOD_NAMES.contains(m), "{m}");
        assert_eq!(
            code(&Principal::BareLocal, m, &json!({})),
            Some(ErrorCode::Forbidden),
            "{m}"
        );
    }
}

/// Area D (round 5): a connection that holds only the local token and did not come through the
/// shell's bridge is read-only for the four bridge-only methods (and for the three of
/// `BRIDGE_ONLY_EXTRA` that would launder it into an approval, checked in `chat_access.rs`).
#[test]
fn bare_local_token_may_not_approve_submit_set_trust_set_agent_perms_or_decide() {
    for m in BRIDGE_ONLY {
        assert_eq!(
            code(&Principal::BareLocal, m, &json!({})),
            Some(ErrorCode::Forbidden),
            "{m}"
        );
    }
    for m in ["sys.status", "chat.send", "apps.list", "agent_perms.get"] {
        assert_eq!(code(&Principal::BareLocal, m, &json!({})), None, "{m}");
    }
}

/// Every round 5 method reaches its stub (`not_implemented`, named for its area in the
/// service) with valid params from the window.
#[tokio::test]
async fn every_round5_method_reaches_its_stub() {
    let dir = tempfile::tempdir().unwrap();
    let host = start(HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        demo: true,
        port: 0,
        ..HostConfig::default()
    })
    .await
    .unwrap();
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    let calls = [
        (
            "import.read",
            json!({ "source": { "kind": "resume", "file": "cv.pdf" }, "path": "C:\\nowhere\\cv.pdf" }),
        ),
        (
            "import.read_with_ai",
            json!({ "file": "cv.pdf", "path": "C:\\nowhere\\cv.pdf" }),
        ),
        ("import.review", json!({ "batches": [] })),
        ("import.apply", json!({ "review": {} })),
        ("import.find_projects", json!({})),
        // Nothing is scanning by now: stopping is then nothing at all.
        ("import.stop_find", json!({})),
        ("import.github", json!({ "user": "juno-marsh" })),
        ("import.draft_bullets", json!({ "noteIds": [] })),
        ("history.list", json!({})),
        ("history.remove", json!({ "id": "hist-1" })),
        ("rules.get", json!({})),
        ("rules.set", json!({ "rules": {} })),
        ("rules.reset", json!({ "tables": [] })),
        ("rules.export", json!({})),
        ("rules.import", json!({ "data": b64(b"{}") })),
        ("ai_use.get", json!({})),
        ("ai_use.set", json!({ "aiUse": {} })),
    ];
    // Area C landed: the import, history, rules and AI-use methods are implemented (none
    // answers `not_implemented`; on the demo host none reaches outside the process).
    for (m, p) in calls {
        let r = nv_host::rpc::dispatch(&host.ctx, &Principal::Local, m, p).await;
        if let Err(e) = &r {
            assert_ne!(e.code, ErrorCode::NotImplemented, "{m}: {e}");
        }
    }
    // Area D landed: the chat and permission methods are implemented (none answers
    // `not_implemented`; `chat.remove` is left out so the demo's two chats stay).
    let implemented = [
        ("chat.list", json!({})),
        ("chat.get", json!({ "id": "chat-tidewatch" })),
        ("chat.new", json!({ "cwd": "C:\\nowhere" })),
        (
            "chat.send",
            json!({ "id": "chat-tidewatch", "text": "Hello" }),
        ),
        ("chat.stop", json!({ "id": "chat-tidewatch" })),
        (
            "chat.decide",
            json!({ "requestId": "perm-ledger-1", "decision": "deny" }),
        ),
        (
            "chat.rename",
            json!({ "id": "chat-tidewatch", "title": "Tides" }),
        ),
        ("chat.open_terminal", json!({ "id": "chat-tidewatch" })),
        ("chat.release", json!({ "id": "chat-tidewatch" })),
        ("agent_perms.get", json!({})),
        ("agent_perms.set", json!({ "perms": {} })),
    ];
    for (m, p) in implemented {
        let r = nv_host::rpc::dispatch(&host.ctx, &Principal::Local, m, p).await;
        if let Err(e) = &r {
            assert_ne!(e.code, ErrorCode::NotImplemented, "{m}: {e}");
        }
    }
    // The demo database holds the round 5 rows the window's demo shows.
    {
        let store = host.ctx.store().unwrap();
        assert!(!store.history().unwrap().is_empty());
        assert_eq!(store.chats().unwrap().len(), 2);
        assert!(!store.chat_items("chat-tidewatch").unwrap().is_empty());
    }
    host.shutdown().await;
}
