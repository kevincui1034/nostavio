//! Per-connection limits: message size caps, the cap on unauthenticated connections, the idle
//! timeout before authentication, keepalive after it, and the failure backoff on the device
//! listener.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

mod periphery_util;

use std::time::Duration;

use futures::SinkExt;
use nv_host::services::net::{Limits, TestOverrides};
use nv_proto::*;
use periphery_util::*;
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

fn tight() -> TestOverrides {
    TestOverrides {
        limits: Some(Limits {
            max_message_bytes: 64 << 10,
            max_pre_auth_bytes: 4 << 10,
            max_unauth_total: 3,
            max_unauth_per_ip: 3,
            pre_auth_timeout: Duration::from_millis(700),
            fail_threshold: 3,
            backoff_base: Duration::from_secs(30),
            ping_every: Duration::from_millis(150),
            dead_after: Duration::from_millis(600),
            ..Limits::default()
        }),
        ..loopback_overrides()
    }
}

/// Whether the host closes `ws` within `within` (reading as we go).
async fn closes_within(ws: &mut Raw, within: Duration) -> bool {
    tokio::time::timeout(within, async { while raw_next(ws).await.is_some() {} })
        .await
        .is_ok()
}

#[tokio::test]
async fn oversized_messages_close_the_connection() {
    let (_dir, host) = host(tight()).await;
    // Before authentication: anything over 4 KiB.
    let mut ws = raw(&host.addr.to_string()).await;
    let big = format!(
        r#"{{"t":"req","id":1,"method":"hello","params":{{"pad":"{}"}}}}"#,
        "x".repeat(5 << 10)
    );
    ws.send(Message::text(big)).await.unwrap();
    assert!(closes_within(&mut ws, Duration::from_secs(5)).await);

    // After authentication: anything over 64 KiB.
    let mut ws = raw_local(&host).await;
    let (r, _) = raw_call(&mut ws, 3, "sys.status", json!({})).await;
    assert!(r.is_ok());
    let huge = format!(
        r#"{{"t":"req","id":4,"method":"term.list","params":{{"pad":"{}"}}}}"#,
        "x".repeat(100 << 10)
    );
    ws.send(Message::text(huge)).await.unwrap();
    assert!(closes_within(&mut ws, Duration::from_secs(5)).await);
    // The host is fine.
    let (c, _e) = local(&host).await;
    c.call::<methods::SysStatus>(Empty {}).await.unwrap();
    c.close();
    host.shutdown().await;
}

#[tokio::test]
async fn unauthenticated_connections_are_capped_and_time_out() {
    let (_dir, host) = host(tight()).await;
    // An in-process client is the window's own process, which may also take the one slot kept
    // for the window (security round, H1; `security_round.rs` tests it). Here every client is
    // another program, so only the ordinary caps apply.
    nv_host::server::peer::set_bridge_check(
        &host.ctx.data.root,
        nv_host::server::peer::BridgeCheck::TrustNone,
    );
    let addr = host.addr.to_string();
    let mut idle = Vec::new();
    for _ in 0..3 {
        idle.push(raw(&addr).await);
    }
    // The fourth is dropped at accept (the handshake never completes).
    let fourth = tokio::time::timeout(
        Duration::from_secs(5),
        tokio_tungstenite::connect_async(format!("ws://{addr}/")),
    )
    .await;
    assert!(
        matches!(fourth, Ok(Err(_))),
        "a fourth unauthenticated connection was served"
    );
    // A slow client that never authenticates is closed after the idle timeout.
    for ws in &mut idle {
        assert!(
            closes_within(ws, Duration::from_secs(5)).await,
            "idle pre-auth socket kept"
        );
    }
    // Slots free again: the window can connect.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (c, _e) = local(&host).await;
    c.call::<methods::SysStatus>(Empty {}).await.unwrap();
    // Authenticated connections do not count against the cap.
    let mut more = Vec::new();
    for _ in 0..3 {
        more.push(raw(&addr).await);
    }
    c.call::<methods::SysStatus>(Empty {}).await.unwrap();
    c.close();
    host.shutdown().await;
}

#[tokio::test]
async fn keepalive_keeps_live_clients_and_drops_dead_ones() {
    let (_dir, host) = host(tight()).await;
    // The real client answers pings while it reads: it outlives `dead_after` many times over.
    let (c, _e) = local(&host).await;
    tokio::time::sleep(Duration::from_millis(2000)).await;
    c.call::<methods::SysStatus>(Empty {}).await.unwrap();

    // A client that stops reading never answers: the host closes it.
    let mut ws = raw_local(&host).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(closes_within(&mut ws, Duration::from_secs(5)).await);
    c.close();
    host.shutdown().await;
}

#[tokio::test]
async fn repeated_failures_block_an_address_on_the_device_listener() {
    let (_dir, host) = host(tight()).await;
    let (local, _e) = local(&host).await;
    local.call::<methods::PairStart>(Empty {}).await.unwrap();
    let addr = device_addr(&host).to_string();
    for _ in 0..3 {
        let err = Client::connect_with(
            &addr,
            Auth::Device {
                device_id: "dev-nobody".into(),
                key: auth::generate_device_key(),
            },
            no_reconnect(),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::Unauthorized));
    }
    // Now this address is dropped at accept on the device listener...
    let blocked = tokio::time::timeout(
        Duration::from_secs(5),
        tokio_tungstenite::connect_async(format!("ws://{addr}/")),
    )
    .await;
    assert!(
        matches!(blocked, Ok(Err(_))),
        "a blocked address was served"
    );
    // ...while loopback (the window) is never blocked by device-listener failures.
    let (c, _e2) = periphery_util::local(&host).await;
    c.call::<methods::SysStatus>(Empty {}).await.unwrap();
    c.close();
    local.close();
    host.shutdown().await;
}
