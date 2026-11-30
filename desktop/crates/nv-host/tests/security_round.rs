//! The security round's regression tests for the host: the loopback listener and browsers
//! (H1), the browser-agent setting (H2), the status line (H8, H9a), the GitHub name (H7) and
//! what `read_inside` serves (H9d). Fictional data only; every host runs on a temp folder.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

mod periphery_util;

use nv_host::ctx::Principal;
use nv_proto::*;
use periphery_util::*;
use serde_json::json;

// ---------------------------------------------------------------- H1

/// A WebSocket handshake to `addr` carrying `Origin` (what every browser sends).
async fn handshake_with_origin(addr: &str, origin: &str) -> Result<Raw, String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut req = format!("ws://{addr}/").into_client_request().unwrap();
    req.headers_mut().insert("Origin", origin.parse().unwrap());
    tokio_tungstenite::connect_async(req)
        .await
        .map(|(ws, _)| ws)
        .map_err(|e| e.to_string())
}

/// H1: a web page's script cannot reach the host. Browsers always send `Origin`; the window's
/// Rust bridge and the paired-PC client (both `nv_proto::Client`) send none. Both listeners
/// refuse any handshake that carries one, before a single frame; without it, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handshake_with_an_origin_is_refused_on_both_listeners() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (local, _events) = local(&host).await;
    local.call::<methods::PairStart>(Empty {}).await.unwrap();
    for addr in [host.addr.to_string(), device_addr(&host).to_string()] {
        for origin in [
            "https://evil.example",
            "http://127.0.0.1:3000",
            "null",
            "tauri://localhost",
        ] {
            let e = handshake_with_origin(&addr, origin).await.err();
            assert!(
                e.as_deref().is_some_and(|e| e.contains("403")),
                "{addr} {origin}: {e:?}"
            );
        }
    }
    // The real clients (no Origin) still connect, on loopback with the token.
    let (again, _) = periphery_util::local(&host).await;
    again.call::<methods::SysStatus>(Empty {}).await.unwrap();
    again.close();
    local.close();
    host.shutdown().await;
}

/// Not a test of its own: [`another_program_cannot_lock_the_window_out`] runs this test binary
/// again as "another program on this PC", which opens loopback connections and holds them
/// without a handshake until its stdin closes.
#[test]
fn zz_slot_holder() {
    use std::io::{Read as _, Write as _};
    let Ok(addr) = std::env::var("NV_SEC_HOLD_ADDR") else {
        return;
    };
    let n: usize = std::env::var("NV_SEC_HOLD_COUNT")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(4);
    let held: Vec<std::net::TcpStream> = (0..n)
        .filter_map(|_| std::net::TcpStream::connect(&addr).ok())
        .collect();
    println!("NV_SEC_HELD {}", held.len());
    let _ = std::io::stdout().flush();
    let _ = std::io::stdin().read(&mut [0u8; 1]);
    drop(held);
}

/// H1: another process holding every unauthenticated loopback slot (all loopback clients are
/// one address) cannot lock the window out: one slot is kept for the window's own process,
/// recognised by the existing peer check (in this test the host's own process is the window,
/// as for every in-process client; the holder is a separate process, so it is not).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_program_cannot_lock_the_window_out() {
    let limits = nv_host::services::net::Limits {
        pre_auth_timeout: std::time::Duration::from_secs(30),
        ..nv_host::services::net::Limits::default()
    };
    let (_dir, host) = host(nv_host::services::net::TestOverrides {
        limits: Some(limits.clone()),
        ..loopback_overrides()
    })
    .await;
    let mut holder = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "zz_slot_holder",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("NV_SEC_HOLD_ADDR", host.addr.to_string())
        .env(
            "NV_SEC_HOLD_COUNT",
            (limits.max_unauth_per_ip + 2).to_string(),
        )
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // Every slot an ordinary client may take is held by the other process.
    let adm = &host.ctx.services.net.loopback;
    let deadline = std::time::Instant::now() + WAIT;
    while adm.unauthenticated() < limits.max_unauth_per_ip && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(adm.unauthenticated(), limits.max_unauth_per_ip);
    // The window still connects, authenticates and works.
    let r = Client::connect_with(
        &host.addr.to_string(),
        Auth::LocalToken(token(&host)),
        no_reconnect(),
    )
    .await;
    let _ = holder.kill();
    let _ = holder.wait();
    let (window, _events) = r.expect("the window connects while the slots are held");
    window.call::<methods::SysStatus>(Empty {}).await.unwrap();
    window.close();
    host.shutdown().await;
}

/// H1: pairing is only ever done from a device, on the device listener. Wrong codes sent to
/// the loopback listener (a page or a program on this PC) are refused there without touching
/// the code, so they cannot void a code shown for a device; the device then pairs as usual.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wrong_codes_on_loopback_cannot_void_a_devices_code() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (local, mut local_events) = local(&host).await;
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
    let key = auth::generate_device_key();
    for i in 0..(nv_host::services::pairing::MAX_CODE_ATTEMPTS + 3) {
        let mut ws = raw(&host.addr.to_string()).await;
        let (r, _) = raw_call(
            &mut ws,
            u64::from(i) + 1,
            "pair.begin",
            json!({
                "proto": PROTO_VERSION,
                "client": { "name": "t", "version": "0", "platform": "test" },
                "code": wrong,
                "deviceName": "Guess",
                "kind": "iphone",
                "publicKey": auth::public_key_b64(&key),
            }),
        )
        .await;
        let e = r.unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{e:?}");
        assert_eq!(e.message, nv_host::server::PAIR_ON_DEVICE_LISTENER);
    }
    assert!(
        host.ctx.services.pairing.has_code(),
        "the code is untouched"
    );
    // The device, on the device listener, with the code shown.
    let addr = device_addr(&host).to_string();
    let device_key = auth::generate_device_key();
    let dev = tokio::spawn(async move {
        Client::connect_with(
            &addr,
            Auth::Pair {
                code,
                device_name: "Fictional phone".into(),
                kind: nv_core::DeviceKind::Iphone,
                key: device_key,
            },
            no_reconnect(),
        )
        .await
    });
    let req = next_event(&mut local_events, |e| {
        matches!(e, Event::PairRequested { .. })
    })
    .await;
    let Event::PairRequested { pairing_id, .. } = req.event else {
        unreachable!()
    };
    local
        .call::<methods::PairConfirm>(PairConfirmParams {
            pairing_id,
            accept: true,
        })
        .await
        .unwrap();
    let (client, _ev) = dev.await.unwrap().unwrap();
    assert!(client.welcome().unwrap().device_id.is_some());
    client.close();
    local.close();
    host.shutdown().await;
}

// ---------------------------------------------------------------- H9i

/// H9i: after authentication, requests beyond the per-connection cap are answered
/// `rate_limited` (the cap is 256 by default; 0 here, so every dispatched request is beyond it).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_beyond_the_cap_are_refused() {
    let (_dir, host) = host(nv_host::services::net::TestOverrides {
        limits: Some(nv_host::services::net::Limits {
            max_in_flight: 0,
            ..nv_host::services::net::Limits::default()
        }),
        ..loopback_overrides()
    })
    .await;
    let mut ws = raw_local(&host).await;
    let (r, _) = raw_call(&mut ws, 3, "sys.status", json!({})).await;
    let e = r.unwrap_err();
    assert_eq!(e.code, ErrorCode::RateLimited);
    assert_eq!(e.message, nv_host::server::TOO_MANY_REQUESTS);
    assert_eq!(nv_host::services::net::Limits::default().max_in_flight, 256);
    host.shutdown().await;
}

/// H9i: a client that reads nothing while updates pile up is dropped once its outgoing queue
/// is full (65,536 frames by default; 64 here), with a close reason for one still reading.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_cannot_keep_up_is_dropped() {
    let (_dir, host) = host(nv_host::services::net::TestOverrides {
        limits: Some(nv_host::services::net::Limits {
            max_out_queue: 64,
            ..nv_host::services::net::Limits::default()
        }),
        ..loopback_overrides()
    })
    .await;
    let mut ws = raw_local(&host).await;
    let before = host.ctx.conns.count();
    // Large ephemeral events (never journaled) until the socket's buffers and the queue fill.
    let big = "x".repeat(60 << 10);
    let deadline = std::time::Instant::now() + WAIT;
    while host.ctx.conns.count() >= before && std::time::Instant::now() < deadline {
        for _ in 0..50 {
            let _ = host
                .ctx
                .bus
                .publish(Event::ImportFound { user: big.clone() }, host.ctx.now());
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(
        host.ctx.conns.count() < before,
        "the slow connection was dropped"
    );
    // Reading now: what was written, then the end of the connection.
    let ended = tokio::time::timeout(WAIT, async {
        loop {
            match futures::StreamExt::next(&mut ws).await {
                Some(Ok(tokio_tungstenite::tungstenite::Message::Close(f))) => {
                    return Some(f.map(|f| f.reason.to_string()));
                }
                Some(Ok(_)) => continue,
                Some(Err(_)) | None => return None,
            }
        }
    })
    .await
    .expect("the connection ended");
    if let Some(Some(reason)) = ended {
        assert_eq!(reason, nv_host::server::TOO_SLOW);
    }
    // The host is fine.
    let (c, _e) = local(&host).await;
    c.call::<methods::SysStatus>(Empty {}).await.unwrap();
    c.close();
    host.shutdown().await;
}

// ---------------------------------------------------------------- H8, H9a

fn upload_overrides() -> nv_host::services::net::TestOverrides {
    nv_host::services::net::TestOverrides {
        allow_loopback_http: true,
        // Sweeps are the test's; nothing is sent here, only queued.
        upload_manual: true,
        ..loopback_overrides()
    }
}

/// Web view on: a status address (nothing listens there; nothing is swept) and a token.
fn upload_on(host: &nv_host::RunningHost) {
    let store = host.ctx.store().unwrap();
    let settings = nv_core::Settings {
        status_upload_url: Some("http://127.0.0.1:9/api/status".into()),
        ..store.get_settings().unwrap()
    };
    store.set_settings(&settings, host.ctx.now()).unwrap();
    drop(store);
    host.ctx
        .services
        .status_upload
        .set_token(&host.ctx, "tok-fictional-sec")
        .unwrap();
}

fn app(stage: nv_core::Stage, status: nv_core::AppStatus) -> nv_core::Application {
    nv_core::Application {
        id: "app-sec-1".into(),
        posting: nv_core::PostingKey::new(nv_core::Portal::Greenhouse, "fernway", "4012399"),
        company: "Fernway".into(),
        role: "Platform Engineer".into(),
        stage,
        status,
        updated: nv_core::Timestamp::from_unix(1_795_165_200),
        ..Default::default()
    }
}

fn queued(host: &nv_host::RunningHost) -> Vec<(nv_core::Stage, nv_core::AppStatus)> {
    host.ctx
        .services
        .status_upload
        .pending(&host.ctx)
        .iter()
        .map(|i| (i.line.stage, i.line.status))
        .collect()
}

/// The status lines queued settle at `n` (the watcher runs on the bus, in its own task).
async fn settle_at(host: &nv_host::RunningHost, n: usize) {
    let deadline = std::time::Instant::now() + WAIT;
    while queued(host).len() < n && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // Long enough for a line that should not come to show up.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
}

/// The application changes in the store and `app.updated` goes out, as the run loop does it.
fn publish(host: &nv_host::RunningHost, a: &nv_core::Application) {
    host.ctx.store().unwrap().upsert_application(a).unwrap();
    host.ctx
        .bus
        .publish(Event::AppUpdated(a.clone()), host.ctx.now())
        .unwrap();
}

/// H8: a line on every change of the (stage, status) pair, also when an application starts
/// waiting for the user within the same stage; one line per pair however often it is
/// reported or published; nothing while Web view is off. (The watcher reads the stored
/// application, so two changes faster than it reads give the newer pair only, never the older
/// one after the newer.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_status_line_for_every_change_of_stage_or_status() {
    use nv_core::{AppStatus, Stage};
    let (_dir, host) = host(upload_overrides()).await;
    let svc = &host.ctx.services.status_upload;

    // Off: nothing, whatever moves.
    publish(&host, &app(Stage::Fill, AppStatus::Working));
    svc.report(&host.ctx, &app(Stage::Fill, AppStatus::Working));
    settle_at(&host, 0).await;
    assert!(queued(&host).is_empty(), "nothing while Web view is off");

    upload_on(&host);
    // The run loop's report (a stage change) and the app's update for the same pair: one line.
    svc.report(&host.ctx, &app(Stage::Fill, AppStatus::Working));
    publish(&host, &app(Stage::Fill, AppStatus::Working));
    settle_at(&host, 1).await;
    assert_eq!(queued(&host), [(Stage::Fill, AppStatus::Working)]);

    // It starts waiting for the user in the same stage: the website must hear it.
    publish(&host, &app(Stage::Fill, AppStatus::NeedsYou));
    settle_at(&host, 2).await;
    assert_eq!(
        queued(&host),
        [
            (Stage::Fill, AppStatus::Working),
            (Stage::Fill, AppStatus::NeedsYou)
        ]
    );
    // The same pair again (another field changed, a repeat report): nothing new.
    let mut noted = app(Stage::Fill, AppStatus::NeedsYou);
    noted.location = "Remote, fictional".into();
    publish(&host, &noted);
    svc.report(&host.ctx, &noted);
    settle_at(&host, 2).await;
    assert_eq!(queued(&host).len(), 2);

    // Back to work in the same stage, then the next stage.
    publish(&host, &app(Stage::Fill, AppStatus::Working));
    settle_at(&host, 3).await;
    publish(&host, &app(Stage::Submit, AppStatus::Working));
    settle_at(&host, 4).await;
    let q = queued(&host);
    assert_eq!(
        q[2..],
        [
            (Stage::Fill, AppStatus::Working),
            (Stage::Submit, AppStatus::Working)
        ]
    );
    // Each line still holds exactly the six fields.
    let item = &svc.pending(&host.ctx)[3];
    let v = serde_json::to_value(&item.line).unwrap();
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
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
        ]
    );
    host.shutdown().await;
}

/// H9a: employer and role are cut to the website's limits (200 and 300 UTF-16 code units) on a
/// character boundary, so a long value is sent, not refused and dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn long_employer_and_role_are_cut_to_the_websites_limits() {
    let (_dir, host) = host(upload_overrides()).await;
    upload_on(&host);
    let mut a = app(nv_core::Stage::Read, nv_core::AppStatus::Working);
    // An emoji is two UTF-16 code units: 150 of them are 300 units.
    a.company = "\u{1F30A}".repeat(150);
    a.role = format!("a{}", "\u{1F30A}".repeat(200));
    host.ctx.services.status_upload.report(&host.ctx, &a);
    let line = host.ctx.services.status_upload.pending(&host.ctx)[0]
        .line
        .clone();
    let units = |s: &str| s.encode_utf16().count();
    assert_eq!(units(&line.employer), 200);
    assert_eq!(line.employer, "\u{1F30A}".repeat(100));
    // `a` then 149 emoji is 299 units: the 150th would cross 300, so it is left out whole.
    assert_eq!(units(&line.role), 299);
    assert!(line.role.starts_with('a') && line.role.ends_with('\u{1F30A}'));
    // Short values are untouched.
    let b = app(nv_core::Stage::Tailor, nv_core::AppStatus::Working);
    host.ctx.services.status_upload.report(&host.ctx, &b);
    let line = host.ctx.services.status_upload.pending(&host.ctx)[1]
        .line
        .clone();
    assert_eq!(
        (line.employer.as_str(), line.role.as_str()),
        ("Fernway", "Platform Engineer")
    );
    host.shutdown().await;
}

// ---------------------------------------------------------------- H3

fn fixture(rel: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

async fn read_resume_upload(
    host: &nv_host::RunningHost,
    bytes: Vec<u8>,
) -> Result<serde_json::Value, ProtoError> {
    nv_host::rpc::dispatch(
        &host.ctx,
        &Principal::Local,
        "import.read",
        json!({
            "source": { "kind": "resume", "file": "cv.pdf" },
            "upload": Bytes(bytes),
        }),
    )
    .await
}

fn child_overrides(
    time: std::time::Duration,
    memory: Option<u64>,
) -> nv_host::services::net::TestOverrides {
    nv_host::services::net::TestOverrides {
        child_time_limit: Some(time),
        child_memory_limit: memory,
        ..loopback_overrides()
    }
}

/// H3: a PDF that keeps the parser busy is stopped at the time limit (2 s here, 30 s by
/// default), in the child process; the user reads a plain sentence and the host goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pdf_that_hangs_is_stopped_at_the_time_limit() {
    use nv_host::services::import::child::{ChildError, DEBUG_HANG, Job, sentence};
    let (_dir, host) = host(child_overrides(std::time::Duration::from_secs(2), None)).await;
    let mut pdf = b"%PDF-1.7\n% ".to_vec();
    pdf.extend_from_slice(DEBUG_HANG);
    let started = std::time::Instant::now();
    let e = read_resume_upload(&host, pdf).await.unwrap_err();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert_eq!(e.message, sentence(Job::PdfText, &ChildError::TimedOut));
    nv_host::rpc::dispatch(&host.ctx, &Principal::Local, "sys.status", json!({}))
        .await
        .unwrap();
    host.shutdown().await;
}

/// H3: a PDF that makes the parser take memory without end is stopped at the memory limit
/// (256 MB here, 512 MB by default): on Windows the job object refuses the memory and the user
/// reads the memory sentence; elsewhere the address-space limit ends the child (a plain
/// sentence too). The host is untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pdf_that_eats_memory_is_stopped_at_the_memory_limit() {
    use nv_host::services::import::child::{ChildError, DEBUG_ALLOC, Job, sentence};
    let (_dir, host) = host(child_overrides(
        std::time::Duration::from_secs(20),
        Some(256 * 1024 * 1024),
    ))
    .await;
    let mut pdf = b"%PDF-1.7\n% ".to_vec();
    pdf.extend_from_slice(DEBUG_ALLOC);
    let e = read_resume_upload(&host, pdf).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    if cfg!(windows) {
        assert_eq!(e.message, sentence(Job::PdfText, &ChildError::OutOfMemory));
    } else {
        assert!(e.message.ends_with('.'), "{}", e.message);
    }
    nv_host::rpc::dispatch(&host.ctx, &Principal::Local, "sys.status", json!({}))
        .await
        .unwrap();
    host.shutdown().await;
}

/// H3: inputs over their caps are refused before any child starts: an upload over 20 MB, a
/// résumé over 10 MB for the AI import, a template source over 512 KiB.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn oversized_inputs_are_refused_before_a_child_starts() {
    use nv_host::services::import::child::{self, ChildError, Job};
    let (dir, host) = host(loopback_overrides()).await;
    let mut big = b"%PDF-1.7\n".to_vec();
    big.resize(21 * 1024 * 1024, b' ');
    let e = read_resume_upload(&host, big).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(e.message.contains("too large"), "{}", e.message);
    let file = dir.path().join("big.pdf");
    let mut f = b"%PDF-1.7\n".to_vec();
    f.resize(11 * 1024 * 1024, b' ');
    std::fs::write(&file, f).unwrap();
    let e = nv_host::services::import::resume_text_in_child(&host.ctx, &file)
        .await
        .unwrap_err();
    assert_eq!(e.message, "That file is too large to read: at most 10 MB.");
    let source = vec![b'x'; child::MAX_TEMPLATE_SOURCE + 1];
    let caps = Job::TemplatePreview.caps();
    let mut input = source.clone();
    input.resize(caps.input_bytes + 1, b' ');
    assert_eq!(
        child::run(Job::TemplatePreview, &input, caps),
        Err(ChildError::TooLarge)
    );
    host.shutdown().await;
}

/// H3: the normal files still work through the child: a real (fictional) résumé PDF through
/// the rules reader and the AI import's extraction, and a template's preview.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn normal_files_work_through_the_child() {
    use nv_host::services::import::child::{self, Job, PreviewIn, PreviewOut};
    let (_dir, host) = host(loopback_overrides()).await;
    let pdf_path = fixture("resume/demo-v-backend-typst.pdf");
    let pdf = std::fs::read(&pdf_path).unwrap();
    let batch = read_resume_upload(&host, pdf).await.unwrap();
    let batch: nv_core::ImportBatch = serde_json::from_value(batch).unwrap();
    assert!(batch.reader.score > 0, "{:?}", batch.reader);
    assert!(!batch.entries.is_empty() || !batch.identity.is_empty());
    let text = nv_host::services::import::resume_text_in_child(&host.ctx, &pdf_path)
        .await
        .unwrap();
    assert!(text.len() > 200, "{text}");
    let doc = nv_core::demo::workspace().versions[0].doc.clone();
    let input = PreviewIn {
        doc,
        source: "#let doc = sys.inputs.doc\n#set page(paper: \"us-letter\")\n#text[#doc.name]\n"
            .into(),
        scale: 1.0,
    };
    let out = child::run(
        Job::TemplatePreview,
        &serde_json::to_vec(&input).unwrap(),
        Job::TemplatePreview.caps(),
    )
    .unwrap();
    let out: PreviewOut = serde_json::from_slice(&out).unwrap();
    assert_eq!(&out.pdf.0[..4], b"%PDF");
    assert_eq!(out.pages, 1);
    assert!(out.png.0.is_empty() || out.png.0.starts_with(&[0x89, b'P', b'N', b'G']));
    // A template that does not compile is the renderer's own sentence, not a crash.
    let bad = PreviewIn {
        source: "#let x = (".into(),
        ..input
    };
    let e = child::run(
        Job::TemplatePreview,
        &serde_json::to_vec(&bad).unwrap(),
        Job::TemplatePreview.caps(),
    )
    .unwrap_err();
    assert!(
        matches!(&e, child::ChildError::Refused(s) if s.starts_with("the rebuilt template does not render")),
        "{e:?}"
    );
    host.shutdown().await;
}

// ---------------------------------------------------------------- H9d

/// H9d: `versions.pdf` serves a rendered version's PDF and nothing else in the data folder,
/// whatever a version row names (the database, `host.json` with the local token, a log, a
/// file outside).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_rendered_versions_and_uploads_are_served() {
    let (dir, host) = host(loopback_overrides()).await;
    let ctx = &host.ctx;
    let versions = dir.path().join("versions");
    std::fs::write(versions.join("ver-ok.pdf"), b"%PDF-1.7 fictional").unwrap();
    std::fs::write(versions.join("ver-text.txt"), b"not a pdf").unwrap();
    std::fs::create_dir_all(dir.path().join("uploads").join("app-1")).unwrap();
    std::fs::write(
        dir.path()
            .join("uploads")
            .join("app-1")
            .join("Juno_Resume.pdf"),
        b"%PDF-1.7",
    )
    .unwrap();
    let serve = |rel: &str| {
        let v = nv_core::ResumeVersion {
            id: format!("ver-{}", rel.len()),
            pdf_path: Some(rel.to_string()),
            ..Default::default()
        };
        ctx.store().unwrap().upsert_version(&v).unwrap();
        nv_host::reads::versions_pdf(ctx, VersionIdParams { version_id: v.id })
    };
    let ok = serve("versions/ver-ok.pdf").unwrap();
    assert_eq!(ok.pdf.0, b"%PDF-1.7 fictional");
    assert!(
        serve("uploads/app-1/Juno_Resume.pdf").is_ok(),
        "an upload copy"
    );
    for bad in [
        "host.json",
        "nostavio.db",
        "logs/host.log",
        "versions/ver-text.txt",
        "versions/../host.json",
        "chrome-profile/Default/Cookies",
        "../outside.pdf",
    ] {
        let e = serve(bad).unwrap_err();
        assert_eq!(e.code, ErrorCode::NotFound, "{bad}");
    }
    host.shutdown().await;
}

// ---------------------------------------------------------------- H2

/// H2: the experimental browser-agent setting is the host PC's decision alone, exactly like
/// where status is sent: a paired device or a bare local-token connection may save every other
/// setting, but not a change to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_window_on_the_host_pc_switches_the_browser_agent() {
    let (_dir, host) = host(loopback_overrides()).await;
    let ctx = &host.ctx;
    let current = nv_host::reads::settings_get(ctx).unwrap();
    assert_eq!(current.browser_agent, nv_core::BrowserAgent::NostavioTools);
    let on = nv_core::Settings {
        browser_agent: nv_core::BrowserAgent::ClaudeInChrome,
        ..current.clone()
    };
    let device = Principal::Device("dev-fictional".into());
    for who in [&device, &Principal::BareLocal] {
        let e = nv_host::rpc::dispatch(ctx, who, "settings.set", json!({ "settings": on }))
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{who:?}");
        assert_eq!(
            e.message,
            nv_host::reads::BROWSER_AGENT_HOST_ONLY,
            "{who:?}"
        );
        assert_eq!(
            nv_host::reads::settings_get(ctx).unwrap().browser_agent,
            nv_core::BrowserAgent::NostavioTools,
            "{who:?}: unchanged"
        );
        // Every other change still saves.
        let other = nv_core::Settings {
            github_on_connect: !current.github_on_connect,
            ..current.clone()
        };
        nv_host::rpc::dispatch(ctx, who, "settings.set", json!({ "settings": other }))
            .await
            .unwrap();
        nv_host::rpc::dispatch(ctx, who, "settings.set", json!({ "settings": current }))
            .await
            .unwrap();
    }
    // The real window on the host PC turns it on, and off again; a device saving other
    // settings with the window's value kept is fine, and cannot turn it off either.
    nv_host::rpc::dispatch(
        ctx,
        &Principal::Local,
        "settings.set",
        json!({ "settings": on }),
    )
    .await
    .unwrap();
    let off = nv_core::Settings {
        browser_agent: nv_core::BrowserAgent::NostavioTools,
        ..on.clone()
    };
    let e = nv_host::rpc::dispatch(ctx, &device, "settings.set", json!({ "settings": off }))
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    let kept = nv_core::Settings {
        github_on_connect: !on.github_on_connect,
        ..on.clone()
    };
    nv_host::rpc::dispatch(ctx, &device, "settings.set", json!({ "settings": kept }))
        .await
        .unwrap();
    nv_host::rpc::dispatch(
        ctx,
        &Principal::Local,
        "settings.set",
        json!({ "settings": off }),
    )
    .await
    .unwrap();
    assert_eq!(
        nv_host::reads::settings_get(ctx).unwrap().browser_agent,
        nv_core::BrowserAgent::NostavioTools
    );
    host.shutdown().await;
}
