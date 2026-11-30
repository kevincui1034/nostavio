//! Helpers for the periphery tests: hosts on temp folders with the device listener on
//! loopback, clients, raw sockets, and waiting for events.

#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)] // test helpers

use std::net::SocketAddr;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use nv_host::services::net::{Limits, TestOverrides, set_test_overrides};
use nv_host::{HostConfig, RunningHost, start};
use nv_proto::*;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub const WAIT: Duration = Duration::from_secs(20);

/// Overrides for tests: the device listener on `127.0.0.1:<random>`, and a failure backoff
/// that tests other than the limits test never reach.
pub fn loopback_overrides() -> TestOverrides {
    TestOverrides {
        device_bind: Some("127.0.0.1:0".parse().unwrap()),
        limits: Some(Limits {
            fail_threshold: 1000,
            ..Limits::default()
        }),
        supervise_every: Some(Duration::from_millis(200)),
        ..TestOverrides::default()
    }
}

pub async fn host_on(dir: &std::path::Path, o: TestOverrides, demo: bool) -> RunningHost {
    set_test_overrides(dir, o);
    let host = start(HostConfig {
        data_dir: Some(dir.to_path_buf()),
        demo,
        port: 0,
        ..HostConfig::default()
    })
    .await
    .unwrap();
    // A test host reaches nothing outside the process (no board API, no `claude`, no icons).
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    host
}

pub async fn host(o: TestOverrides) -> (tempfile::TempDir, RunningHost) {
    let dir = tempfile::tempdir().unwrap();
    let h = host_on(dir.path(), o, false).await;
    (dir, h)
}

pub fn token(host: &RunningHost) -> String {
    LocalEndpoint::read(&host.endpoint_path()).unwrap().token
}

pub fn no_reconnect() -> ClientOptions {
    ClientOptions {
        reconnect: false,
        call_timeout: Duration::from_secs(20),
        ..ClientOptions::default()
    }
}

pub async fn local(host: &RunningHost) -> (Client, EventStream) {
    Client::connect_with(
        &host.addr.to_string(),
        Auth::LocalToken(token(host)),
        no_reconnect(),
    )
    .await
    .unwrap()
}

/// The device listener's address (after `pair.start`).
pub fn device_addr(host: &RunningHost) -> SocketAddr {
    host.ctx
        .services
        .net
        .device_addr()
        .expect("device listener")
}

/// The next event matching `f`, within [`WAIT`].
pub async fn next_event<F: Fn(&Event) -> bool>(events: &mut EventStream, f: F) -> EventEnvelope {
    tokio::time::timeout(WAIT, async {
        loop {
            match events.next().await {
                Some(StreamItem::Event(e)) if f(&e.event) => return e,
                Some(_) => continue,
                None => panic!("event stream ended"),
            }
        }
    })
    .await
    .expect("timed out waiting for an event")
}

/// Pair a new device through `addr` (accepting it from `local`). Returns its client, stream,
/// id and key.
pub async fn pair_device(
    host: &RunningHost,
    local: &Client,
    local_events: &mut EventStream,
    name: &str,
) -> (Client, EventStream, String, ed25519_dalek::SigningKey) {
    let code = local
        .call::<methods::PairStart>(Empty {})
        .await
        .unwrap()
        .code;
    let addr = device_addr(host).to_string();
    let key = auth::generate_device_key();
    let auth = Auth::Pair {
        code,
        device_name: name.into(),
        kind: nv_core::DeviceKind::Iphone,
        key: key.clone(),
    };
    let dev = tokio::spawn(async move { Client::connect_with(&addr, auth, no_reconnect()).await });
    let req = next_event(local_events, |e| matches!(e, Event::PairRequested { .. })).await;
    let Event::PairRequested { pairing_id, .. } = req.event else {
        unreachable!()
    };
    let r = local
        .call::<methods::PairConfirm>(PairConfirmParams {
            pairing_id,
            accept: true,
        })
        .await
        .unwrap();
    let device = r.device.expect("device stored");
    let (client, events) = dev.await.unwrap().unwrap();
    assert_eq!(
        client.welcome().unwrap().device_id.as_deref(),
        Some(device.id.as_str())
    );
    (client, events, device.id, key)
}

// ---------------------------------------------------------------- raw sockets

pub type Raw = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub async fn raw(addr: &str) -> Raw {
    tokio_tungstenite::connect_async(format!("ws://{addr}/"))
        .await
        .unwrap()
        .0
}

pub async fn raw_send(ws: &mut Raw, id: u64, method: &str, params: Value) {
    let f = Frame::Req {
        id,
        method: method.into(),
        params,
    };
    ws.send(Message::text(encode(&f).unwrap())).await.unwrap();
}

/// The next frame (skipping pings), or `None` when the socket closed.
pub async fn raw_next(ws: &mut Raw) -> Option<Frame> {
    loop {
        match tokio::time::timeout(WAIT, ws.next()).await.ok()? {
            Some(Ok(Message::Text(t))) => return Some(decode(t.as_str()).unwrap()),
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return None,
            Some(Ok(_)) => continue,
        }
    }
}

/// Send a request and wait for its response, collecting events that arrive first.
pub async fn raw_call(
    ws: &mut Raw,
    id: u64,
    method: &str,
    params: Value,
) -> (Result<Value, ProtoError>, Vec<EventEnvelope>) {
    raw_send(ws, id, method, params).await;
    let mut events = Vec::new();
    loop {
        match raw_next(ws).await.expect("socket closed") {
            Frame::Res {
                id: rid,
                ok,
                result,
                error,
            } if rid == id => {
                let r = if ok {
                    Ok(result.unwrap_or(Value::Null))
                } else {
                    Err(error.unwrap())
                };
                return (r, events);
            }
            Frame::Evt { seq, at, event } => events.push(EventEnvelope { seq, at, event }),
            _ => {}
        }
    }
}

/// A raw local connection, authenticated and subscribed.
pub async fn raw_local(host: &RunningHost) -> Raw {
    let mut ws = raw(&host.addr.to_string()).await;
    let (r, _) = raw_call(
        &mut ws,
        1,
        "hello",
        json!({ "proto": PROTO_VERSION, "client": {"name":"t","version":"0","platform":"test"}, "token": token(host) }),
    )
    .await;
    r.unwrap();
    let (r, _) = raw_call(&mut ws, 2, "subscribe", json!({})).await;
    r.unwrap();
    ws
}

// ---------------------------------------------------------------- processes

/// Whether a process id is running (Windows `tasklist`).
#[cfg(windows)]
pub fn process_alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .any(|l| l.split(',').nth(1) == Some(&format!("\"{pid}\"")))
}

/// Whether a process id is running (Unix, the macOS port: `ps -o stat= -p <pid>` prints
/// nothing once it is gone; a zombie, `Z`, has ended too).
#[cfg(unix)]
pub fn process_alive(pid: u32) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

/// Wait until `pid` is gone (up to 10 s).
pub async fn wait_gone(pid: u32) -> bool {
    for _ in 0..100 {
        if !process_alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}
