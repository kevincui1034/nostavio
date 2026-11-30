//! Status upload against a loopback HTTP server: exactly six fields, the bearer token, a stable
//! idempotency key across retries and restarts, the outbox, and nothing sent when off.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

mod periphery_util;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nv_core::Settings;
use nv_host::services::net::TestOverrides;
use nv_host::services::status_upload::TOKEN_KV;
use periphery_util::*;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
struct Seen {
    headers: Vec<(String, String)>,
    body: Value,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// A one-route HTTP/1.1 server answering with the scripted statuses (then 200).
struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

async fn server(script: Vec<u16>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/status", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let script = Arc::new(Mutex::new(VecDeque::from(script)));
    let s2 = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut tcp, _)) = listener.accept().await else {
                return;
            };
            let seen = s2.clone();
            let script = script.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                loop {
                    // Read one request: headers, then Content-Length bytes.
                    let head_end = loop {
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                        let mut chunk = [0u8; 4096];
                        match tcp.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let headers: Vec<(String, String)> = head
                        .lines()
                        .skip(1)
                        .filter_map(|l| l.split_once(':'))
                        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                        .collect();
                    let len: usize = headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, v)| v.parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + len {
                        let mut chunk = [0u8; 4096];
                        match tcp.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let body: Value = serde_json::from_slice(&buf[head_end..head_end + len])
                        .unwrap_or(Value::Null);
                    buf.drain(..head_end + len);
                    seen.lock().unwrap().push(Seen { headers, body });
                    let status = script.lock().unwrap().pop_front().unwrap_or(200);
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\ncontent-length: 2\r\ncontent-type: application/json\r\n\r\n{{}}"
                    );
                    if tcp.write_all(reply.as_bytes()).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    Server { url, seen }
}

fn overrides() -> TestOverrides {
    TestOverrides {
        allow_loopback_http: true,
        upload_retry_base: Some(Duration::from_millis(20)),
        // Sweeps are driven by the test.
        upload_manual: true,
        ..loopback_overrides()
    }
}

fn configure(host: &nv_host::RunningHost, url: Option<&str>, token: &str) {
    let store = host.ctx.store().unwrap();
    let settings = Settings {
        status_upload_url: url.map(str::to_string),
        ..store.get_settings().unwrap()
    };
    store.set_settings(&settings, host.ctx.now()).unwrap();
    drop(store);
    host.ctx
        .services
        .status_upload
        .set_token(&host.ctx, token)
        .unwrap();
}

fn sample_app() -> nv_core::Application {
    nv_core::Application {
        id: "app-test-1".into(),
        company: "Fernway".into(),
        role: "Platform Engineer".into(),
        location: "Remote".into(),
        url: "https://boards.example/fernway/1".into(),
        cover_letter: Some("never sent".into()),
        stage: nv_core::Stage::Fill,
        status: nv_core::AppStatus::Working,
        updated: nv_core::Timestamp::from_unix(1_795_165_200),
        ..Default::default()
    }
}

#[tokio::test]
async fn body_shape_retry_and_idempotency() {
    let srv = server(vec![500]).await;
    let dir = tempfile::tempdir().unwrap();
    let host = host_on(dir.path(), overrides(), false).await;
    configure(&host, Some(&srv.url), "site-token-1");
    let svc = &host.ctx.services.status_upload;
    svc.report(&host.ctx, &sample_app());
    let r = svc.sweep(&host.ctx).await;
    assert_eq!((r.sent, r.left), (1, 0), "{r:?}");

    let seen = srv.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "one 500, then a retry");
    for s in &seen {
        let obj = s.body.as_object().unwrap();
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "application_id",
                "employer",
                "role",
                "stage",
                "status",
                "timestamp"
            ],
            "exactly these six fields"
        );
        assert_eq!(obj["application_id"], "app-test-1");
        assert_eq!(obj["employer"], "Fernway");
        assert_eq!(obj["role"], "Platform Engineer");
        assert_eq!(s.header("authorization"), Some("Bearer site-token-1"));
        assert!(s.header("idempotency-key").is_some());
    }
    assert_eq!(
        seen[0].header("idempotency-key"),
        seen[1].header("idempotency-key"),
        "the retry carries the same key"
    );
    assert_eq!(seen[0].body, seen[1].body);
    assert!(svc.pending(&host.ctx).is_empty());
    host.shutdown().await;
}

#[tokio::test]
async fn outbox_survives_a_restart_with_the_same_key() {
    let failing = server(vec![500; 100]).await;
    let dir = tempfile::tempdir().unwrap();
    let host1 = host_on(dir.path(), overrides(), false).await;
    configure(&host1, Some(&failing.url), "site-token-2");
    host1
        .ctx
        .services
        .status_upload
        .report(&host1.ctx, &sample_app());
    let r = host1.ctx.services.status_upload.sweep(&host1.ctx).await;
    assert_eq!((r.sent, r.left), (0, 1));
    let tried = failing.seen.lock().unwrap().clone();
    assert!(!tried.is_empty());
    let key = tried[0].header("idempotency-key").unwrap().to_string();
    host1.shutdown().await;

    // The dashboard comes back at a new address; the line is still waiting after a restart.
    let ok = server(vec![]).await;
    let host2 = host_on(dir.path(), overrides(), false).await;
    let pending = host2.ctx.services.status_upload.pending(&host2.ctx);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].key, key);
    configure(&host2, Some(&ok.url), "site-token-2");
    let r = host2.ctx.services.status_upload.sweep(&host2.ctx).await;
    assert_eq!(r.sent, 1);
    let seen = ok.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].header("idempotency-key"), Some(key.as_str()));
    host2.shutdown().await;
}

#[tokio::test]
async fn nothing_is_sent_when_off() {
    let srv = server(vec![]).await;
    let (_dir, host) = host(overrides()).await;
    let svc = &host.ctx.services.status_upload;

    // Default settings: no URL.
    svc.set_token(&host.ctx, "site-token-3").unwrap();
    svc.report(&host.ctx, &sample_app());
    assert!(svc.pending(&host.ctx).is_empty());
    svc.sweep(&host.ctx).await;

    // A URL but no token.
    configure(&host, Some(&srv.url), "");
    assert_eq!(host.ctx.store().unwrap().kv_get(TOKEN_KV).unwrap(), None);
    svc.report(&host.ctx, &sample_app());
    assert!(svc.pending(&host.ctx).is_empty());
    svc.sweep(&host.ctx).await;

    // HTTP to a non-loopback host is never used, even in tests.
    configure(
        &host,
        Some("http://dash.example/api/status"),
        "site-token-3",
    );
    svc.report(&host.ctx, &sample_app());
    let r = svc.sweep(&host.ctx).await;
    assert_eq!(r.sent, 0);

    // Turning it off drops what was waiting.
    configure(&host, None, "site-token-3");
    svc.sweep(&host.ctx).await;
    assert!(svc.pending(&host.ctx).is_empty());

    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        srv.seen.lock().unwrap().is_empty(),
        "nothing reached the server"
    );
    host.shutdown().await;
}

#[tokio::test]
async fn a_refused_line_is_dropped_and_the_worker_sends_on_report() {
    let srv = server(vec![422]).await;
    let dir = tempfile::tempdir().unwrap();
    let host = host_on(
        dir.path(),
        TestOverrides {
            upload_sweep_every: Some(Duration::from_millis(100)),
            upload_manual: false,
            ..overrides()
        },
        false,
    )
    .await;
    configure(&host, Some(&srv.url), "site-token-4");
    let svc = &host.ctx.services.status_upload;
    svc.report(&host.ctx, &sample_app());
    let r = svc.sweep(&host.ctx).await;
    assert_eq!((r.sent, r.dropped, r.left), (0, 1, 0));
    // The background worker picks up the next report by itself.
    svc.report(&host.ctx, &sample_app());
    tokio::time::timeout(WAIT, async {
        while srv.seen.lock().unwrap().len() < 2 || !svc.pending(&host.ctx).is_empty() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    host.shutdown().await;
}

#[tokio::test]
async fn the_token_is_set_over_rpc_and_never_read_back() {
    use nv_proto::{Empty, StatusUploadState, WebsiteTokenParams, methods};
    let srv = server(vec![500; 100]).await;
    let dir = tempfile::tempdir().unwrap();
    let host = host_on(dir.path(), overrides(), false).await;
    let (client, _events) = local(&host).await;
    let state = || async {
        client
            .call::<methods::SysStatus>(Empty {})
            .await
            .unwrap()
            .status_upload
    };
    assert_eq!(state().await, StatusUploadState::Off);
    configure(&host, Some(&srv.url), "");
    assert_eq!(
        state().await,
        StatusUploadState::Off,
        "an address but no token"
    );

    client
        .call::<methods::WebsiteSetToken>(WebsiteTokenParams {
            token: "tok-fictional-77".into(),
        })
        .await
        .unwrap();
    assert_eq!(state().await, StatusUploadState::Ready);
    // No read carries the token.
    let status = client.call::<methods::SysStatus>(Empty {}).await.unwrap();
    let settings = client.call::<methods::SettingsGet>(Empty {}).await.unwrap();
    let bank = client.call::<methods::BankGet>(Empty {}).await.unwrap();
    for v in [
        serde_json::to_string(&status).unwrap(),
        serde_json::to_string(&settings).unwrap(),
        serde_json::to_string(&bank).unwrap(),
    ] {
        assert!(!v.contains("tok-fictional-77"));
    }

    // The server keeps failing: the state says so.
    let svc = &host.ctx.services.status_upload;
    svc.report(&host.ctx, &sample_app());
    let r = svc.sweep(&host.ctx).await;
    assert_eq!(r.left, 1);
    assert_eq!(state().await, StatusUploadState::Failing);

    // Clearing the token turns it off.
    client
        .call::<methods::WebsiteSetToken>(WebsiteTokenParams {
            token: String::new(),
        })
        .await
        .unwrap();
    assert_eq!(state().await, StatusUploadState::Off);
    assert_eq!(host.ctx.store().unwrap().kv_get(TOKEN_KV).unwrap(), None);
    client.close();
    host.shutdown().await;
}
