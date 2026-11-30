//! Who may do what around a chat: a bare local-token connection (over a real socket) cannot
//! approve anything; the window is recognised by its process (an in-process client is the
//! host itself); a paired device reads, sends and answers cards but never sets the
//! permissions, presses `Always allow` or types a folder path; `agent_perms` validation and
//! its document; the folders a chat may not use.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

mod chat_support;

use chat_support::*;
use nv_core::{AgentPerms, ChatItemBody, PermPreset, settings_document};
use nv_host::ctx::Principal;
use nv_host::rpc::{BRIDGE_ONLY, BRIDGE_ONLY_EXTRA};
use nv_host::server::peer::{BridgeCheck, set_bridge_check};
use nv_proto::*;
use serde_json::json;

async fn local_client(h: &ChatHost) -> (Client, EventStream) {
    let ep = LocalEndpoint::read(&h.host.endpoint_path()).unwrap();
    Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap()
}

async fn call(
    c: &Client,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, ProtoError> {
    c.call_value(method, params).await.map_err(|e| match e {
        ClientError::Remote(p) | ClientError::Auth(p) => p,
        other => ProtoError::internal(other.to_string()),
    })
}

#[tokio::test]
async fn a_bare_local_token_connection_approves_nothing() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    set_bridge_check(data.path(), BridgeCheck::TrustNone);
    let h = host_on(data, folder).await;
    let (c, _events) = local_client(&h).await;
    for m in BRIDGE_ONLY.iter().chain(BRIDGE_ONLY_EXTRA) {
        let params = match *m {
            "apps.approve_submit" => json!({ "applicationId": "app-1" }),
            "sessions.set_trust" => json!({ "domain": "example.invalid", "trusted": true }),
            "agent_perms.set" => json!({ "perms": { "preset": "everything" } }),
            "chat.decide" => json!({ "requestId": "perm-1", "decision": "allow" }),
            "batch.approve" => json!({ "grantId": "g-1" }),
            "pair.confirm" => json!({ "deviceId": "d-1", "accept": true }),
            _ => json!({}),
        };
        let err = call(&c, m, params).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Forbidden, "{m}: {err}");
    }
    // Everything else works as for the window.
    for (m, p) in [
        ("sys.status", json!({})),
        ("chat.list", json!({})),
        ("agent_perms.get", json!({})),
        (
            "apps.list",
            json!({ "filter": "all", "page": 0, "size": 0 }),
        ),
    ] {
        let r = call(&c, m, p).await;
        assert!(r.is_ok(), "{m}: {r:?}");
    }
    // The permissions did not change.
    let perms = h.host.ctx.store().unwrap().agent_perms().unwrap();
    assert_eq!(perms.preset, PermPreset::Usual);
    c.close();
    h.shutdown().await;
}

#[tokio::test]
async fn an_in_process_client_is_the_host_itself_and_counts_as_the_bridge() {
    // The default check (the peer process): this test process is the host's own process.
    let h = chat_host().await;
    let (c, _events) = local_client(&h).await;
    let err = call(
        &c,
        "chat.decide",
        json!({ "requestId": "perm-none", "decision": "deny" }),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound, "reached the service: {err}");
    let v = call(
        &c,
        "agent_perms.set",
        json!({ "perms": { "preset": "ask" } }),
    )
    .await
    .unwrap();
    assert_eq!(v["perms"]["preset"], "ask");
    c.close();
    h.shutdown().await;
}

// macOS: type-checked only (the libproc lookup); unverified on a Mac.
#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn the_peer_process_of_a_loopback_connection_is_found() {
    use nv_host::server::peer::{exe_of, owning_pid, same_file};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let client = tokio::net::TcpStream::connect(addr).await.unwrap();
    let (server_side, peer) = listener.accept().await.unwrap();
    let local = server_side.local_addr().unwrap();
    assert_eq!(peer, client.local_addr().unwrap());
    let pid = owning_pid(peer, local).expect("the owner of the client port");
    assert_eq!(pid, std::process::id());
    let exe = exe_of(pid).unwrap();
    assert!(same_file(&exe, &std::env::current_exe().unwrap()));
    // A port nobody owns.
    let nobody: std::net::SocketAddr = "127.0.0.1:1".parse().unwrap();
    assert_eq!(owning_pid(nobody, local), None);
    // The window this host would trust sits beside it and is not this test binary.
    let window = nv_host::server::peer::window_exe().unwrap();
    assert!(window.ends_with(if cfg!(windows) {
        "nostavio.exe"
    } else {
        "nostavio"
    }));
    assert!(!same_file(&window, &exe));
}

#[tokio::test]
async fn a_paired_device_reads_sends_and_decides_but_never_sets_or_types_a_folder() {
    let h = chat_host().await;
    let dev = Principal::Device("dev-1".into());
    let chat = h.new_chat().await;
    // Reads.
    assert!(h.call(&dev, "chat.list", json!({})).await.is_ok());
    assert!(
        h.call(&dev, "chat.get", json!({ "id": chat.id }))
            .await
            .is_ok()
    );
    assert!(h.call(&dev, "agent_perms.get", json!({})).await.is_ok());
    // Sends, and answers a card (Allow), but not Always.
    h.call(
        &dev,
        "chat.send",
        json!({ "id": chat.id, "text": h.prompt("permission", "") }),
    )
    .await
    .unwrap();
    let card = h.wait_card(&chat.id).await;
    let ChatItemBody::Permission { request_id, .. } = &card.body else {
        unreachable!()
    };
    let always = h
        .call(
            &dev,
            "chat.decide",
            json!({ "requestId": request_id, "decision": "always" }),
        )
        .await
        .unwrap_err();
    assert_eq!(always.code, ErrorCode::Forbidden);
    let ok = h
        .call(
            &dev,
            "chat.decide",
            json!({ "requestId": request_id, "decision": "allow" }),
        )
        .await
        .unwrap();
    assert_eq!(ok["body"]["decision"], "allow");
    h.wait_idle(&chat.id, 1).await;
    // Never the permissions.
    let set = h
        .call(
            &dev,
            "agent_perms.set",
            json!({ "perms": { "preset": "everything" } }),
        )
        .await
        .unwrap_err();
    assert_eq!(set.code, ErrorCode::Forbidden);
    // A typed folder is refused; one of this PC's recent chat folders is fine.
    let other = tempfile::tempdir().unwrap();
    let typed = h
        .call(
            &dev,
            "chat.new",
            json!({ "cwd": other.path().to_string_lossy() }),
        )
        .await
        .unwrap_err();
    assert_eq!(typed.code, ErrorCode::Forbidden);
    let recent = h
        .call(&dev, "chat.new", json!({ "cwd": h.cwd().to_uppercase() }))
        .await
        .unwrap();
    assert_eq!(recent["cwd"], h.cwd());
    h.shutdown().await;
}

#[tokio::test]
async fn agent_perms_validate_and_show_the_exact_document() {
    let h = chat_host().await;
    let v = h.local("agent_perms.get", json!({})).await;
    let perms: AgentPerms = serde_json::from_value(v["perms"].clone()).unwrap();
    assert_eq!(perms, AgentPerms::default());
    assert_eq!(
        v["document"],
        settings_document(&perms, "<the chat's folder>", &h.data_dir())
    );
    assert!(v["managedPolicy"].is_boolean());

    // always_denied is not settable; prefixes trimmed and deduplicated.
    let sent = json!({ "perms": {
        "preset": "usual",
        "allowedCommands": ["  git   status ", "git status", "make lint", ""],
        "alwaysDenied": []
    }});
    let v = h.local("agent_perms.set", sent).await;
    assert_eq!(
        v["perms"]["allowedCommands"],
        json!(["git status", "make lint"])
    );
    assert_eq!(
        v["perms"]["alwaysDenied"].as_array().unwrap().len(),
        nv_core::ALWAYS_DENIED.len()
    );
    for bad in ["npm run *", "x)", "rm (y)"] {
        let e = h
            .call(
                &Principal::Local,
                "agent_perms.set",
                json!({ "perms": { "allowedCommands": [bad] } }),
            )
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{bad}");
    }
    // A bare local-token caller in process: refused by the router.
    let e = h
        .call(
            &Principal::BareLocal,
            "agent_perms.set",
            json!({ "perms": {} }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    h.shutdown().await;
}

#[tokio::test]
async fn a_chat_folder_must_exist_and_never_be_the_data_folder() {
    let h = chat_host().await;
    let refuse = |cwd: String, code: ErrorCode| {
        let h = &h;
        async move {
            let e = h
                .call(&Principal::Local, "chat.new", json!({ "cwd": cwd }))
                .await
                .unwrap_err();
            assert_eq!(e.code, code, "{cwd}: {e}");
        }
    };
    refuse(h.data_dir(), ErrorCode::Forbidden).await;
    let inside = h.data.path().join("chats-inside");
    std::fs::create_dir_all(&inside).unwrap();
    refuse(inside.to_string_lossy().into_owned(), ErrorCode::Forbidden).await;
    refuse(
        h.folder
            .path()
            .join("missing")
            .to_string_lossy()
            .into_owned(),
        ErrorCode::BadRequest,
    )
    .await;
    refuse(
        h.folder
            .path()
            .join("src")
            .join("tides.rs")
            .to_string_lossy()
            .into_owned(),
        ErrorCode::BadRequest,
    )
    .await;
    refuse("relative\\folder".into(), ErrorCode::BadRequest).await;
    refuse(String::new(), ErrorCode::BadRequest).await;
    // A credential folder (only when this PC has one; never created by the test).
    if let Some(home) = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()) {
        let ssh = home.join(".ssh");
        if ssh.is_dir() {
            refuse(ssh.to_string_lossy().into_owned(), ErrorCode::Forbidden).await;
        }
    }
    let bad_model = h
        .call(
            &Principal::Local,
            "chat.new",
            json!({ "cwd": h.cwd(), "model": "sonnet && calc" }),
        )
        .await
        .unwrap_err();
    assert_eq!(bad_model.code, ErrorCode::BadRequest);
    h.shutdown().await;
}
