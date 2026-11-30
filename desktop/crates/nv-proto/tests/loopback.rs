//! The client against a tiny in-test host on loopback: token auth, device challenge, typed calls,
//! events, and reconnect with `subscribe { since }` replaying exactly what was missed.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use nv_core::Timestamp;
use nv_proto::auth::{generate_device_key, public_key_b64, verify_challenge};
use nv_proto::*;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

const TOKEN: &str = "secret-token";
const NONCE: [u8; 32] = [7; 32];

fn evt(seq: u64) -> EventEnvelope {
    EventEnvelope {
        seq,
        at: Timestamp::from_unix(1_795_165_200 + seq as i64),
        event: Event::RolesUpdated {
            total: seq as u32,
            boards: 8,
            updated_at: Timestamp::from_unix(1_795_165_200),
        },
    }
}

fn welcome(device_id: Option<String>) -> Welcome {
    Welcome {
        host_name: "TEST".into(),
        host_version: "0".into(),
        proto: PROTO_VERSION,
        device_id,
        head_seq: 0,
        demo: true,
        sandbox: false,
    }
}

/// Connection 1 sends event 1 then drops; connection 2 replays everything after `since`.
async fn serve(listener: TcpListener, device_pk: String) {
    let conns = Arc::new(AtomicU32::new(0));
    loop {
        let Ok((tcp, _)) = listener.accept().await else {
            return;
        };
        let n = conns.fetch_add(1, Ordering::SeqCst) + 1;
        let device_pk = device_pk.clone();
        tokio::spawn(async move {
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let journal = [evt(1), evt(2)];
            while let Some(Ok(Message::Text(text))) = ws.next().await {
                let Frame::Req { id, method, params } = decode(text.as_str()).unwrap() else {
                    continue;
                };
                let reply = match method.as_str() {
                    "hello" => {
                        let p = parse_params::<methods::Hello>(params).unwrap();
                        if p.token.as_deref() == Some(TOKEN) {
                            Frame::ok::<methods::Hello>(id, &HelloResult::Welcome(welcome(None)))
                                .unwrap()
                        } else if p.device_id.is_some() {
                            Frame::ok::<methods::Hello>(
                                id,
                                &HelloResult::Challenge {
                                    nonce: Bytes(NONCE.to_vec()),
                                },
                            )
                            .unwrap()
                        } else {
                            Frame::err(id, ProtoError::unauthorized("bad token"))
                        }
                    }
                    "prove" => {
                        let p = parse_params::<methods::Prove>(params).unwrap();
                        if verify_challenge(&device_pk, &NONCE, p.signature.as_slice()) {
                            Frame::ok::<methods::Prove>(id, &welcome(Some("dev-1".into()))).unwrap()
                        } else {
                            Frame::err(id, ProtoError::unauthorized("bad signature"))
                        }
                    }
                    "subscribe" => {
                        let p = parse_params::<methods::Subscribe>(params).unwrap();
                        let since = p.since.unwrap_or(0);
                        let replay: Vec<_> = if n == 1 {
                            vec![]
                        } else {
                            journal.iter().filter(|e| e.seq > since).cloned().collect()
                        };
                        let res = Frame::ok::<methods::Subscribe>(
                            id,
                            &SubscribeResult {
                                head_seq: 2,
                                replay: replay.len() as u32,
                                refetch: false,
                            },
                        )
                        .unwrap();
                        ws.send(Message::text(encode(&res).unwrap())).await.unwrap();
                        for e in replay {
                            ws.send(Message::text(encode(&Frame::event(e)).unwrap()))
                                .await
                                .unwrap();
                        }
                        if n == 1 {
                            ws.send(Message::text(encode(&Frame::event(evt(1))).unwrap()))
                                .await
                                .unwrap();
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            return; // drop the connection
                        }
                        continue;
                    }
                    "sys.status" => Frame::ok::<methods::SysStatus>(
                        id,
                        &HostStatus {
                            host_name: "TEST".into(),
                            demo: true,
                            ..Default::default()
                        },
                    )
                    .unwrap(),
                    other => Frame::err(id, ProtoError::not_implemented(other)),
                };
                ws.send(Message::text(encode(&reply).unwrap()))
                    .await
                    .unwrap();
            }
        });
    }
}

async fn next_event(stream: &mut EventStream) -> StreamItem {
    tokio::time::timeout(Duration::from_secs(10), stream.next())
        .await
        .expect("timed out")
        .expect("stream ended")
}

#[tokio::test]
async fn token_auth_calls_events_and_reconnect() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve(listener, String::new()));

    let (client, mut stream) = Client::connect(&addr, Auth::LocalToken(TOKEN.into()))
        .await
        .unwrap();
    assert_eq!(client.welcome().unwrap().host_name, "TEST");

    let mut seqs = Vec::new();
    let mut states = Vec::new();
    while seqs.len() < 2 {
        match next_event(&mut stream).await {
            StreamItem::Event(e) => seqs.push(e.seq),
            StreamItem::State(s) => states.push(s),
            StreamItem::Refetch => panic!("nothing was pruned"),
        }
    }
    // Event 1 arrived live on connection 1; event 2 was replayed after reconnect; no duplicate.
    assert_eq!(seqs, vec![1, 2]);
    assert!(matches!(states[0], ConnState::Connected(_)));
    assert!(
        states
            .iter()
            .any(|s| matches!(s, ConnState::Reconnecting { .. })),
        "{states:?}"
    );
    assert!(
        matches!(states.last(), Some(ConnState::Connected(_))),
        "{states:?}"
    );

    let status = client.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert!(status.demo);
    let err = client
        .call::<methods::TermOpen>(TermOpenParams::default())
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotImplemented));

    // Untyped calls (the Tauri bridge): JSON in, JSON out, host errors kept.
    let value = client
        .call_value("sys.status", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(value["hostName"], "TEST");
    assert_eq!(value["demo"], true);
    let err = client
        .call_value("term.open", serde_json::json!({ "cols": 80, "rows": 24 }))
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotImplemented));
    let err = client
        .call_value("no.such", serde_json::Value::Null)
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::UnknownMethod));
    client.close();
}

#[tokio::test]
async fn bad_token_is_fatal() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve(listener, String::new()));
    let err = Client::connect(&addr, Auth::LocalToken("wrong".into()))
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Auth(_)), "{err:?}");
    assert!(err.is_fatal());
}

#[tokio::test]
async fn device_challenge() {
    let key = generate_device_key();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve(listener, public_key_b64(&key)));
    let (client, _stream) = Client::connect(
        &addr,
        Auth::Device {
            device_id: "dev-1".into(),
            key,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        client.welcome().unwrap().device_id.as_deref(),
        Some("dev-1")
    );

    let wrong = generate_device_key();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve(listener, public_key_b64(&generate_device_key())));
    let err = Client::connect(
        &addr2,
        Auth::Device {
            device_id: "dev-1".into(),
            key: wrong,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ClientError::Auth(_)));
}

/// A host whose journal was pruned past the client's `since` (connection 2 says `refetch`), or
/// that refuses every connection as revoked.
async fn serve_pruned_or_revoked(listener: TcpListener, revoked: bool) {
    let mut n = 0;
    loop {
        let Ok((tcp, _)) = listener.accept().await else {
            return;
        };
        n += 1;
        let first = n == 1;
        tokio::spawn(async move {
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            while let Some(Ok(Message::Text(text))) = ws.next().await {
                let Frame::Req { id, method, .. } = decode(text.as_str()).unwrap() else {
                    continue;
                };
                let reply = match method.as_str() {
                    "hello" if revoked => Frame::err(
                        id,
                        ProtoError::new(ErrorCode::Revoked, "this device was revoked"),
                    ),
                    "hello" => {
                        Frame::ok::<methods::Hello>(id, &HelloResult::Welcome(welcome(None)))
                            .unwrap()
                    }
                    "subscribe" => {
                        let res = Frame::ok::<methods::Subscribe>(
                            id,
                            &SubscribeResult {
                                head_seq: 40,
                                replay: 0,
                                refetch: !first,
                            },
                        )
                        .unwrap();
                        ws.send(Message::text(encode(&res).unwrap())).await.unwrap();
                        if first {
                            ws.send(Message::text(encode(&Frame::event(evt(1))).unwrap()))
                                .await
                                .unwrap();
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            return;
                        }
                        // Live events after the refetch are delivered.
                        ws.send(Message::text(encode(&Frame::event(evt(41))).unwrap()))
                            .await
                            .unwrap();
                        continue;
                    }
                    other => Frame::err(id, ProtoError::not_implemented(other)),
                };
                ws.send(Message::text(encode(&reply).unwrap()))
                    .await
                    .unwrap();
            }
        });
    }
}

#[tokio::test]
async fn a_pruned_journal_asks_the_client_to_refetch() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve_pruned_or_revoked(listener, false));
    let (client, mut stream) = Client::connect(&addr, Auth::LocalToken(TOKEN.into()))
        .await
        .unwrap();
    let mut items = Vec::new();
    loop {
        let item = next_event(&mut stream).await;
        let done = matches!(&item, StreamItem::Event(e) if e.seq == 41);
        items.push(item);
        if done {
            break;
        }
    }
    let refetch = items
        .iter()
        .position(|i| matches!(i, StreamItem::Refetch))
        .expect("a refetch after the reconnect");
    assert!(
        matches!(
            items[refetch - 1],
            StreamItem::State(ConnState::Connected(_))
        ),
        "{items:?}"
    );
    assert_eq!(
        items
            .iter()
            .filter(|i| matches!(i, StreamItem::Refetch))
            .count(),
        1
    );
    client.close();
}

#[tokio::test]
async fn a_revoked_device_closes_with_its_code() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve_pruned_or_revoked(listener, true));
    let rt = tokio::runtime::Handle::current();
    let (_client, mut stream) = Client::spawn(
        &rt,
        &addr,
        Auth::LocalToken(TOKEN.into()),
        ClientOptions::default(),
    );
    match next_event(&mut stream).await {
        StreamItem::State(ConnState::Closed { code, error }) => {
            assert_eq!(code, Some(ErrorCode::Revoked));
            assert!(error.is_some());
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn unreachable_host_fails_first_connect() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    drop(listener);
    let err = Client::connect(&addr, Auth::LocalToken(TOKEN.into()))
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Connect(_)), "{err:?}");
}

/// Answers every request after `delay`: a host whose work takes longer than the client's
/// default call timeout.
async fn serve_slowly(listener: TcpListener, delay: Duration) {
    loop {
        let Ok((tcp, _)) = listener.accept().await else {
            return;
        };
        tokio::spawn(async move {
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            while let Some(Ok(Message::Text(text))) = ws.next().await {
                let Frame::Req { id, method, .. } = decode(text.as_str()).unwrap() else {
                    continue;
                };
                let reply = match method.as_str() {
                    "hello" => {
                        Frame::ok::<methods::Hello>(id, &HelloResult::Welcome(welcome(None)))
                            .unwrap()
                    }
                    "subscribe" => Frame::ok::<methods::Subscribe>(
                        id,
                        &SubscribeResult {
                            head_seq: 0,
                            replay: 0,
                            refetch: false,
                        },
                    )
                    .unwrap(),
                    "sys.status" => {
                        tokio::time::sleep(delay).await;
                        Frame::ok::<methods::SysStatus>(id, &HostStatus::default()).unwrap()
                    }
                    "bank.import_resume" => {
                        tokio::time::sleep(delay).await;
                        Frame::ok::<methods::BankImportResume>(id, &Empty {}).unwrap()
                    }
                    other => Frame::err(id, ProtoError::not_implemented(other)),
                };
                if ws
                    .send(Message::text(encode(&reply).unwrap()))
                    .await
                    .is_err()
                {
                    return;
                }
            }
        });
    }
}

#[tokio::test]
async fn a_long_method_outlives_the_default_call_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve_slowly(listener, Duration::from_millis(1800)));
    let opts = ClientOptions {
        call_timeout: Duration::from_millis(600),
        reconnect: false,
        ..ClientOptions::default()
    };
    let (client, _stream) = Client::connect_with(&addr, Auth::LocalToken(TOKEN.into()), opts)
        .await
        .unwrap();
    // A method without its own limit times out at the client's default...
    let started = std::time::Instant::now();
    let err = client
        .call::<methods::SysStatus>(Empty {})
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Timeout), "{err:?}");
    assert!(
        started.elapsed() < Duration::from_millis(1700),
        "{:?}",
        started.elapsed()
    );
    // ...one that runs a Claude Code task waits for its own, longer limit.
    assert!(<methods::BankImportResume as Method>::TIMEOUT.unwrap() > Duration::from_secs(60));
    client
        .call::<methods::BankImportResume>(ImportResumeParams {
            path: "fixtures/resume.pdf".into(),
        })
        .await
        .unwrap();
    client.close();
}
