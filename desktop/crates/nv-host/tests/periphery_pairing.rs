//! Pairing and device auth end to end, with the real nv-proto client. The device listener is
//! bound to `127.0.0.1:<random>` through the test configuration.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

mod periphery_util;

use std::time::Duration;

use futures::StreamExt;
use nv_core::DeviceKind;
use nv_host::services::net::TestOverrides;
use nv_proto::*;
use periphery_util::*;
use serde_json::json;

fn pair_auth(code: &str, name: &str) -> Auth {
    Auth::Pair {
        code: code.into(),
        device_name: name.into(),
        kind: DeviceKind::Windows,
        key: auth::generate_device_key(),
    }
}

fn code_of(e: &ClientError) -> Option<ErrorCode> {
    e.code()
}

#[tokio::test]
async fn pair_accept_reconnect_and_limits_of_a_device() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (local, mut local_events) = local(&host).await;
    let (dev, mut dev_events, device_id, key) =
        pair_device(&host, &local, &mut local_events, "Test phone").await;

    // Stored with its name, kind and key; device.updated reached the window.
    let devices = local.call::<methods::DevicesList>(Empty {}).await.unwrap();
    let d = devices.iter().find(|d| d.id == device_id).unwrap();
    assert_eq!(d.name, "Test phone");
    assert_eq!(d.kind, DeviceKind::Iphone);
    assert_eq!(d.public_key, auth::public_key_b64(&key));
    assert!(!d.revoked && d.last_seen.is_some());
    next_event(
        &mut local_events,
        |e| matches!(e, Event::DeviceUpdated(d) if d.id == device_id),
    )
    .await;

    // A paired device may use the host...
    let st = dev.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert_eq!(st.host_name, host.ctx.host_name);
    // ...but not pairing control, revocation, or paths on the host's disk.
    for err in [
        dev.call::<methods::PairStart>(Empty {}).await.unwrap_err(),
        dev.call::<methods::DevicesRevoke>(DeviceIdParams {
            device_id: device_id.clone(),
        })
        .await
        .unwrap_err(),
        dev.call::<methods::BankImportResume>(ImportResumeParams {
            path: "C:\\Windows\\win.ini".into(),
        })
        .await
        .unwrap_err(),
        dev.call::<methods::ReposConnect>(RepoConnectParams {
            source: "C:\\code".into(),
            kind: nv_core::RepoKind::Local,
        })
        .await
        .unwrap_err(),
    ] {
        assert_eq!(code_of(&err), Some(ErrorCode::Forbidden), "{err}");
    }

    // A second device; the first device never sees the confirm prompt.
    let (dev2, _e2, device2, _k2) =
        pair_device(&host, &local, &mut local_events, "Second PC").await;
    assert_ne!(device2, device_id);
    assert_eq!(
        local
            .call::<methods::DevicesList>(Empty {})
            .await
            .unwrap()
            .len(),
        2
    );
    let leaked = tokio::time::timeout(Duration::from_millis(300), async {
        while let Some(item) = dev_events.next().await {
            if let StreamItem::Event(e) = item
                && matches!(e.event, Event::PairRequested { .. })
            {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(!leaked, "pair.requested went to a device");
    dev2.close();

    // Reconnect with the device key, over the device listener and over loopback.
    dev.close();
    for addr in [device_addr(&host).to_string(), host.addr.to_string()] {
        let (again, _) = Client::connect_with(
            &addr,
            Auth::Device {
                device_id: device_id.clone(),
                key: key.clone(),
            },
            no_reconnect(),
        )
        .await
        .unwrap();
        assert_eq!(
            again.welcome().unwrap().device_id.as_deref(),
            Some(device_id.as_str())
        );
        again.close();
    }

    // The wrong key for that id, and an unknown id.
    let err = Client::connect_with(
        &device_addr(&host).to_string(),
        Auth::Device {
            device_id: device_id.clone(),
            key: auth::generate_device_key(),
        },
        no_reconnect(),
    )
    .await
    .unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::Unauthorized), "{err}");
    let err = Client::connect_with(
        &device_addr(&host).to_string(),
        Auth::Device {
            device_id: "dev-unknown".into(),
            key: key.clone(),
        },
        no_reconnect(),
    )
    .await
    .unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::Unauthorized), "{err}");

    local.close();
    host.shutdown().await;
}

#[tokio::test]
async fn tampered_signature_and_single_use_nonce() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (local, mut local_events) = local(&host).await;
    let (dev, _ev, device_id, key) = pair_device(&host, &local, &mut local_events, "Phone").await;
    dev.close();
    let addr = device_addr(&host).to_string();
    let hello = json!({
        "proto": PROTO_VERSION,
        "client": {"name":"t","version":"0","platform":"test"},
        "deviceId": device_id,
    });

    // A signature with one bit flipped.
    let mut ws = raw(&addr).await;
    let (r, _) = raw_call(&mut ws, 1, "hello", hello.clone()).await;
    let HelloResult::Challenge { nonce } = serde_json::from_value(r.unwrap()).unwrap() else {
        panic!("expected a challenge")
    };
    let mut sig = auth::sign_challenge(&key, nonce.as_slice());
    sig.0[10] ^= 0x01;
    let (r, _) = raw_call(&mut ws, 2, "prove", json!({ "signature": sig })).await;
    assert_eq!(r.unwrap_err().code, ErrorCode::Unauthorized);
    // The nonce is used up: even the right signature now fails on this connection.
    let good = auth::sign_challenge(&key, nonce.as_slice());
    let (r, _) = raw_call(&mut ws, 3, "prove", json!({ "signature": good })).await;
    assert_eq!(r.unwrap_err().code, ErrorCode::Unauthorized);
    // And a signature over an old nonce does not work on a new connection.
    let mut ws2 = raw(&addr).await;
    let (r, _) = raw_call(&mut ws2, 1, "hello", hello.clone()).await;
    assert!(r.is_ok());
    let (r, _) = raw_call(&mut ws2, 2, "prove", json!({ "signature": good })).await;
    assert_eq!(r.unwrap_err().code, ErrorCode::Unauthorized);
    // Requests before authentication are refused.
    let mut ws3 = raw(&addr).await;
    let (r, _) = raw_call(&mut ws3, 1, "sys.status", json!({})).await;
    assert_eq!(r.unwrap_err().code, ErrorCode::Unauthorized);
    let (r, _) = raw_call(&mut ws3, 2, "no.such", json!({})).await;
    assert_eq!(r.unwrap_err().code, ErrorCode::UnknownMethod);

    local.close();
    host.shutdown().await;
}

#[tokio::test]
async fn reject_wrong_code_expiry_and_reuse() {
    let (_dir, host) = host(TestOverrides {
        pair_code_ttl: Some(Duration::from_millis(800)),
        ..loopback_overrides()
    })
    .await;
    let (local, mut local_events) = local(&host).await;

    // The host user declines.
    let code = local
        .call::<methods::PairStart>(Empty {})
        .await
        .unwrap()
        .code;
    let addr = device_addr(&host).to_string();
    let a2 = addr.clone();
    let c2 = code.clone();
    let dev = tokio::spawn(async move {
        Client::connect_with(&a2, pair_auth(&c2, "Declined"), no_reconnect()).await
    });
    let req = next_event(&mut local_events, |e| {
        matches!(e, Event::PairRequested { .. })
    })
    .await;
    let Event::PairRequested {
        pairing_id,
        device_name,
        ..
    } = req.event
    else {
        unreachable!()
    };
    assert_eq!(device_name, "Declined");
    let r = local
        .call::<methods::PairConfirm>(PairConfirmParams {
            pairing_id: pairing_id.clone(),
            accept: false,
        })
        .await
        .unwrap();
    assert!(r.device.is_none());
    let err = dev.await.unwrap().unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::PairRejected), "{err}");
    // That code was used: it cannot pair anyone else.
    let err = Client::connect_with(&addr, pair_auth(&code, "Reuse"), no_reconnect())
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::PairRejected), "{err}");
    // Answering a finished request is a clean not-found.
    let err = local
        .call::<methods::PairConfirm>(PairConfirmParams {
            pairing_id,
            accept: true,
        })
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::NotFound));

    // Five wrong codes void the code; the right one then fails too.
    let code = local
        .call::<methods::PairStart>(Empty {})
        .await
        .unwrap()
        .code;
    let wrong = if code == "00000000" {
        "11111111"
    } else {
        "00000000"
    };
    for _ in 0..5 {
        let err = Client::connect_with(&addr, pair_auth(wrong, "Guess"), no_reconnect())
            .await
            .unwrap_err();
        assert_eq!(code_of(&err), Some(ErrorCode::PairRejected), "{err}");
    }
    let err = Client::connect_with(&addr, pair_auth(&code, "Late"), no_reconnect())
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::PairRejected), "{err}");

    // An expired code.
    let code = local
        .call::<methods::PairStart>(Empty {})
        .await
        .unwrap()
        .code;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let err = Client::connect_with(&addr, pair_auth(&code, "Slow"), no_reconnect())
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::PairRejected), "{err}");
    assert!(err.to_string().contains("expired"), "{err}");

    assert!(
        local
            .call::<methods::DevicesList>(Empty {})
            .await
            .unwrap()
            .is_empty(),
        "nobody was paired"
    );
    local.close();
    host.shutdown().await;
}

#[tokio::test]
async fn confirm_timeout_rejects_the_device() {
    let (_dir, host) = host(TestOverrides {
        pair_confirm_timeout: Some(Duration::from_millis(500)),
        ..loopback_overrides()
    })
    .await;
    let (local, _local_events) = local(&host).await;
    let code = local
        .call::<methods::PairStart>(Empty {})
        .await
        .unwrap()
        .code;
    let err = Client::connect_with(
        &device_addr(&host).to_string(),
        pair_auth(&code, "Waiting"),
        no_reconnect(),
    )
    .await
    .unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::PairRejected), "{err}");
    assert!(err.to_string().contains("in time"), "{err}");
    local.close();
    host.shutdown().await;
}

#[tokio::test]
async fn revoke_closes_the_socket_and_blocks_reconnect() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (local, mut local_events) = local(&host).await;
    let (keep, _ke, _keep_id, _kk) = pair_device(&host, &local, &mut local_events, "Kept").await;
    let (_d, _de, device_id, key) =
        pair_device(&host, &local, &mut local_events, "Lost phone").await;
    let addr = device_addr(&host).to_string();

    // A reconnecting client, as the window and the phone use.
    let (victim, mut victim_events) = Client::connect(
        &addr,
        Auth::Device {
            device_id: device_id.clone(),
            key: key.clone(),
        },
    )
    .await
    .unwrap();
    victim.call::<methods::SysStatus>(Empty {}).await.unwrap();

    let revoked = local
        .call::<methods::DevicesRevoke>(DeviceIdParams {
            device_id: device_id.clone(),
        })
        .await
        .unwrap();
    assert!(revoked.revoked);
    // The live socket closes at once, and the reconnect is refused as revoked.
    let closed = tokio::time::timeout(WAIT, async {
        while let Some(item) = victim_events.next().await {
            if let StreamItem::State(ConnState::Closed { code, .. }) = item {
                return code;
            }
        }
        None
    })
    .await
    .unwrap();
    assert_eq!(closed, Some(ErrorCode::Revoked));
    assert!(victim.call::<methods::SysStatus>(Empty {}).await.is_err());
    for a in [addr.clone(), host.addr.to_string()] {
        let err = Client::connect_with(
            &a,
            Auth::Device {
                device_id: device_id.clone(),
                key: key.clone(),
            },
            no_reconnect(),
        )
        .await
        .unwrap_err();
        assert_eq!(code_of(&err), Some(ErrorCode::Revoked), "{err}");
    }
    // The revoked key cannot pair again either.
    let code = local
        .call::<methods::PairStart>(Empty {})
        .await
        .unwrap()
        .code;
    let err = Client::connect_with(
        &addr,
        Auth::Pair {
            code,
            device_name: "Again".into(),
            kind: DeviceKind::Iphone,
            key: key.clone(),
        },
        no_reconnect(),
    )
    .await
    .unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::PairRejected), "{err}");
    // The other device is untouched.
    keep.call::<methods::SysStatus>(Empty {}).await.unwrap();
    keep.close();
    local.close();
    host.shutdown().await;
}

#[tokio::test]
async fn listener_stops_with_the_last_device() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (local, mut local_events) = local(&host).await;
    let (dev, _de, device_id, _key) = pair_device(&host, &local, &mut local_events, "Only").await;
    assert!(host.ctx.services.net.device_addr().is_some());
    let addr = device_addr(&host);
    local
        .call::<methods::DevicesRevoke>(DeviceIdParams { device_id })
        .await
        .unwrap();
    assert!(
        host.ctx.services.net.device_addr().is_none(),
        "listener stopped"
    );
    assert!(tokio::net::TcpStream::connect(addr).await.is_err());
    let st = local.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert_eq!(st.tailscale_addr, None);
    assert_eq!(st.listen_addrs, vec![host.addr.to_string()]);
    dev.close();
    local.close();
    host.shutdown().await;
}

#[tokio::test]
async fn the_local_token_is_refused_on_the_device_listener() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (local, _e) = local(&host).await;
    local.call::<methods::PairStart>(Empty {}).await.unwrap();
    let err = Client::connect_with(
        &device_addr(&host).to_string(),
        Auth::LocalToken(token(&host)),
        no_reconnect(),
    )
    .await
    .unwrap_err();
    assert_eq!(code_of(&err), Some(ErrorCode::Unauthorized), "{err}");
    // The same token works on loopback.
    let (again, _) = local_conn(&host).await;
    again.close();
    local.close();
    host.shutdown().await;
}

async fn local_conn(host: &nv_host::RunningHost) -> (Client, EventStream) {
    periphery_util::local(host).await
}
