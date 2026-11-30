//! Web view (`plans/nostavio-web-view-link.md`) against a loopback stand-in of the Nostavio
//! website implementing the frozen contract (§2) exactly: `start`, `poll`, `unlink` and the
//! status upload's `/api/status`. Link then approve; cancel; expiry; denied; `429` and `503`
//! with back-off; the upload right after approval; unlink; a later `401`; a second
//! `link_start`; restarts; no request at all while off; the sandbox and the demo never call;
//! hostile answers; bridge-only enforcement; the GitHub look-up once (a stubbed GitHub).
//!
//! Nothing here reaches outside 127.0.0.1. Fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

mod periphery_util;

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write as _};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures::StreamExt;
use nv_host::RunningHost;
use nv_host::ctx::Principal;
use nv_host::server::peer::{BridgeCheck, set_bridge_check};
use nv_host::services::net::{TestOverrides, set_test_overrides};
use nv_host::services::status_upload::{OUTBOX_KV, TOKEN_KV};
use nv_host::services::web_view::{
    self, DENIED, DISCONNECTED, EXPIRED, FOUND_KV, GITHUB_DONE_KV, LINK_KV, NOT_HERE, OFF_ORIGIN,
    PENDING_KV, PROBLEM_KV, REDIRECTED, RESTARTED, TOO_LONG, UNKNOWN_ANSWER,
};
use nv_proto::*;
use periphery_util::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

// ---------------------------------------------------------------- logs

/// Every log line of this test binary (tracing at TRACE), to prove no secret is ever logged.
#[derive(Clone)]
struct LogBuf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn logs() -> &'static Arc<Mutex<Vec<u8>>> {
    static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    LOGS.get_or_init(|| {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let w = LogBuf(buf.clone());
        // Everything at TRACE (reqwest and hyper included) but tungstenite's frame dumps, which
        // print the wire itself: the status the window is sent carries the code by design.
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new(
                "trace,tungstenite=info,tokio_tungstenite=info",
            ))
            .with_ansi(false)
            .with_writer(move || w.clone())
            .try_init();
        buf
    })
}

fn log_text() -> String {
    String::from_utf8_lossy(&logs().lock().unwrap()).to_string()
}

// ---------------------------------------------------------------- the stand-in website

fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// One request the stand-in saw.
#[derive(Debug, Clone)]
struct Seen {
    route: String,
    auth: Option<String>,
    body: Vec<u8>,
    at: Instant,
}

impl Seen {
    fn token(&self) -> Option<&str> {
        self.auth.as_deref().and_then(|a| a.strip_prefix("Bearer "))
    }
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

/// A scripted answer for the next request to a route.
#[derive(Debug, Clone)]
struct Canned {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn canned(status: u16, body: &str) -> Canned {
    Canned {
        status,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    }
}

#[derive(Debug, Clone)]
enum Decision {
    Approve {
        account: String,
        github: Option<String>,
    },
    Deny,
}

struct SitePending {
    code: String,
    pc_name: String,
    expires: Instant,
    decision: Option<Decision>,
}

struct Pc {
    account: String,
    github: Option<String>,
    pc_name: String,
}

struct SiteState {
    pending: HashMap<String, SitePending>,
    pcs: HashMap<String, Pc>,
    canned: HashMap<String, VecDeque<Canned>>,
    expires_in: u64,
    interval: u64,
    codes: u32,
    lines: Vec<(Option<String>, Value)>,
}

/// The website as §2 has it, on 127.0.0.1.
struct Site {
    base: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    st: Arc<Mutex<SiteState>>,
}

impl Site {
    async fn start() -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let st = Arc::new(Mutex::new(SiteState {
            pending: HashMap::new(),
            pcs: HashMap::new(),
            canned: HashMap::new(),
            expires_in: 600,
            interval: 5,
            codes: 0,
            lines: Vec::new(),
        }));
        let (seen2, st2, base2) = (seen.clone(), st.clone(), base.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut tcp, _)) = listener.accept().await else {
                    return;
                };
                let (seen, st, base) = (seen2.clone(), st2.clone(), base2.clone());
                tokio::spawn(async move {
                    let mut buf = Vec::new();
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
                    let mut lines = head.lines();
                    let first = lines.next().unwrap_or("").to_string();
                    let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                    let headers: Vec<(String, String)> = lines
                        .filter_map(|l| l.split_once(':'))
                        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                        .collect();
                    let len: usize = headers
                        .iter()
                        .find(|(k, _)| k == "content-length")
                        .and_then(|(_, v)| v.parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + len {
                        let mut chunk = [0u8; 4096];
                        match tcp.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let body = buf[head_end..head_end + len].to_vec();
                    let auth = headers
                        .iter()
                        .find(|(k, _)| k == "authorization")
                        .map(|(_, v)| v.clone());
                    let route = path.split('?').next().unwrap_or("").to_string();
                    seen.lock().unwrap().push(Seen {
                        route: route.clone(),
                        auth: auth.clone(),
                        body: body.clone(),
                        at: Instant::now(),
                    });
                    let answer = {
                        let mut st = st.lock().unwrap();
                        handle(&base, &mut st, &route, auth.as_deref(), &body)
                    };
                    let mut out = format!(
                        "HTTP/1.1 {} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                        answer.status,
                        answer.body.len()
                    );
                    for (k, v) in &answer.headers {
                        out.push_str(&format!("{k}: {v}\r\n"));
                    }
                    out.push_str("\r\n");
                    let mut bytes = out.into_bytes();
                    bytes.extend_from_slice(&answer.body);
                    let _ = tcp.write_all(&bytes).await;
                    let _ = tcp.shutdown().await;
                });
            }
        });
        Site { base, seen, st }
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
    fn count(&self, route: &str) -> usize {
        self.seen().iter().filter(|s| s.route == route).count()
    }
    fn total(&self) -> usize {
        self.seen().len()
    }
    fn push(&self, route: &str, c: Canned) {
        self.st
            .lock()
            .unwrap()
            .canned
            .entry(route.to_string())
            .or_default()
            .push_back(c);
    }
    fn set_timing(&self, expires_in: u64, interval: u64) {
        let mut st = self.st.lock().unwrap();
        st.expires_in = expires_in;
        st.interval = interval;
    }
    /// The user pressed `Connect` (signed in as `account`) or `Not mine` on the website.
    fn decide(&self, code: &str, d: Decision) {
        let mut st = self.st.lock().unwrap();
        let link = st
            .pending
            .values_mut()
            .find(|p| p.code == code)
            .expect("a pending link with that code");
        link.decision = Some(d);
    }
    fn approve(&self, code: &str, github: Option<&str>) {
        self.decide(
            code,
            Decision::Approve {
                account: "juno@example.com".into(),
                github: github.map(str::to_string),
            },
        );
    }
    /// The website's account now shows another GitHub name (or none) for every linked PC.
    fn set_github(&self, github: Option<&str>) {
        for pc in self.st.lock().unwrap().pcs.values_mut() {
            pc.github = github.map(str::to_string);
        }
    }
    /// `Disconnect` on the website for every PC.
    fn disconnect_all(&self) {
        self.st.lock().unwrap().pcs.clear();
    }
    fn connected(&self) -> usize {
        self.st.lock().unwrap().pcs.len()
    }
    fn lines(&self) -> Vec<(Option<String>, Value)> {
        self.st.lock().unwrap().lines.clone()
    }
}

fn hash_of(auth: Option<&str>) -> Option<String> {
    auth.and_then(|a| a.strip_prefix("Bearer ")).map(sha256_hex)
}

fn json_answer(status: u16, v: Value) -> Canned {
    canned(status, &v.to_string())
}

fn approved(base: &str, pc: &Pc) -> Canned {
    json_answer(
        200,
        json!({
            "state": "approved",
            "status_url": format!("{base}/api/status"),
            "pc_name": pc.pc_name,
            "account": pc.account,
            "github_login": pc.github,
        }),
    )
}

/// §2, exactly (and a scripted answer first when one is queued for the route).
fn handle(base: &str, st: &mut SiteState, route: &str, auth: Option<&str>, body: &[u8]) -> Canned {
    if let Some(c) = st.canned.get_mut(route).and_then(VecDeque::pop_front) {
        return c;
    }
    match route {
        "/api/link/start" => {
            let Ok(v) = serde_json::from_slice::<Value>(body) else {
                return canned(400, "{}");
            };
            let hash = v["token_hash"].as_str().unwrap_or("");
            let pc = v["pc_name"].as_str().unwrap_or("");
            let version = v["app_version"].as_str().unwrap_or("");
            let hash_ok = hash.len() == 64
                && hash
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
            let pc_ok = (1..=40).contains(&pc.chars().count());
            if !hash_ok || !pc_ok || version.is_empty() || auth.is_some() {
                return canned(400, "{}");
            }
            st.codes += 1;
            let code = format!("TEST-{:04}", st.codes);
            st.pending.insert(
                hash.to_string(),
                SitePending {
                    code: code.clone(),
                    pc_name: pc.to_string(),
                    expires: Instant::now() + Duration::from_secs(st.expires_in),
                    decision: None,
                },
            );
            json_answer(
                200,
                json!({
                    "user_code": code,
                    "verify_url": format!("{base}/app/connect?code={code}"),
                    "expires_in": st.expires_in,
                    "interval": st.interval,
                }),
            )
        }
        "/api/link/poll" => {
            let Some(h) = hash_of(auth) else {
                return canned(401, "{}");
            };
            if let Some(pc) = st.pcs.get(&h) {
                return approved(base, pc);
            }
            let Some(p) = st.pending.get(&h) else {
                return canned(401, "{}");
            };
            if Instant::now() >= p.expires {
                st.pending.remove(&h);
                return json_answer(410, json!({ "state": "expired" }));
            }
            match p.decision.clone() {
                None => json_answer(200, json!({ "state": "pending" })),
                Some(Decision::Deny) => {
                    st.pending.remove(&h);
                    json_answer(200, json!({ "state": "denied" }))
                }
                Some(Decision::Approve { account, github }) => {
                    let link = st.pending.remove(&h).unwrap();
                    let pc = Pc {
                        account,
                        github,
                        pc_name: link.pc_name,
                    };
                    let a = approved(base, &pc);
                    st.pcs.insert(h, pc);
                    a
                }
            }
        }
        "/api/link/unlink" => {
            if let Some(h) = hash_of(auth) {
                st.pcs.remove(&h);
            }
            canned(200, "{}")
        }
        "/api/status" => match hash_of(auth) {
            Some(h) if st.pcs.contains_key(&h) => {
                let line = serde_json::from_slice(body).unwrap_or(Value::Null);
                st.lines.push((auth.map(str::to_string), line));
                canned(200, "{}")
            }
            _ => canned(401, "{}"),
        },
        _ => canned(404, "{}"),
    }
}

// ---------------------------------------------------------------- a stubbed GitHub

/// A loopback stand-in for GitHub's API with the recorded fictional answers (the import's own
/// tests serve the same file: `fixtures/import/projects/github/juno-marsh.json`).
struct GithubStandIn {
    base: String,
    hits: Arc<Mutex<Vec<String>>>,
}

fn github_stand_in() -> GithubStandIn {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/import/projects/github/juno-marsh.json");
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let routes = doc["routes"].as_object().unwrap().clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits: Arc<Mutex<Vec<String>>> = Arc::default();
    let hits2 = hits.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
            }
            hits2.lock().unwrap().push(path.clone());
            let mut extra: Vec<(String, String)> =
                vec![("x-ratelimit-remaining".into(), "50".into())];
            let (status, body) = match routes.get(&path) {
                Some(route) => {
                    if let Some(hs) = route.get("headers").and_then(|h| h.as_object()) {
                        for (k, v) in hs {
                            extra.push((k.clone(), v.as_str().unwrap().to_string()));
                        }
                    }
                    let status = route.get("status").and_then(|s| s.as_u64()).unwrap_or(200);
                    let body = match (route.get("json"), route.get("text")) {
                        (Some(j), _) => j.to_string(),
                        (None, Some(t)) => t.as_str().unwrap().to_string(),
                        _ => String::new(),
                    };
                    (status as u16, body)
                }
                None => (404, r#"{"message":"Not Found"}"#.to_string()),
            };
            let mut out = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            for (k, v) in &extra {
                out.push_str(&format!("{k}: {v}\r\n"));
            }
            out.push_str("\r\n");
            out.push_str(&body);
            let _ = stream.write_all(out.as_bytes());
            let _ = stream.flush();
        }
    });
    GithubStandIn { base, hits }
}

// ---------------------------------------------------------------- hosts

/// What `website.link_start` gave the window.
#[derive(Debug)]
struct Started {
    state: WebViewState,
    user_code: Option<String>,
    verify_url: Option<String>,
    expires_at: Option<nv_core::Timestamp>,
    problem: Option<String>,
}

fn overrides() -> TestOverrides {
    TestOverrides {
        allow_loopback_http: true,
        upload_retry_base: Some(Duration::from_millis(20)),
        upload_manual: true,
        web_view_poll_every: Some(Duration::from_millis(60)),
        web_view_recheck_every: Some(Duration::from_secs(3_600)),
        web_view_retry_every: Some(Duration::from_secs(3_600)),
        ..loopback_overrides()
    }
}

struct T {
    host: RunningHost,
    client: Client,
    events: Arc<Mutex<Vec<String>>>,
}

impl T {
    async fn on(dir: &std::path::Path, site: &Site) -> T {
        T::on_with(dir, site, overrides()).await
    }

    async fn on_with(dir: &std::path::Path, site: &Site, o: TestOverrides) -> T {
        logs();
        let host = host_on(dir, o, false).await;
        let (client, mut stream) = local(&host).await;
        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let ev = events.clone();
        tokio::spawn(async move {
            while let Some(item) = stream.next().await {
                if let StreamItem::Event(e) = item {
                    ev.lock()
                        .unwrap()
                        .push(serde_json::to_string(&e.event).unwrap());
                }
            }
        });
        let t = T {
            host,
            client,
            events,
        };
        t.set_site_in_store(&site.base);
        t
    }

    fn set_site_in_store(&self, base: &str) {
        let store = self.host.ctx.store().unwrap();
        let mut s = store.get_settings().unwrap();
        s.site_url = base.to_string();
        store.set_settings(&s, self.host.ctx.now()).unwrap();
    }

    async fn set_site(&self, base: &str) {
        let s = self
            .client
            .call::<methods::SettingsGet>(Empty {})
            .await
            .unwrap();
        self.client
            .call::<methods::SettingsSet>(SettingsSetParams {
                settings: nv_core::Settings {
                    site_url: base.to_string(),
                    ..s
                },
            })
            .await
            .unwrap();
    }

    /// `website.link_start` as the window: the state and the pending link it returns.
    async fn start(&self) -> Started {
        let r = self
            .client
            .call::<methods::WebsiteLinkStart>(Empty {})
            .await
            .unwrap();
        assert_eq!(
            r.link.as_ref().map(|l| l.expires_at),
            r.link.as_ref().and(r.web_view.expires_at),
            "the same expiry in the status and the link"
        );
        Started {
            state: r.web_view.state,
            user_code: r.link.as_ref().map(|l| l.user_code.clone()),
            verify_url: r.link.as_ref().map(|l| l.verify_url.clone()),
            expires_at: r.web_view.expires_at,
            problem: r.web_view.problem,
        }
    }
    /// `website.link_view` as the window.
    async fn link_view(&self) -> Option<PendingLink> {
        self.client
            .call::<methods::WebsiteLinkView>(Empty {})
            .await
            .unwrap()
    }
    async fn cancel(&self) -> WebViewStatus {
        self.client
            .call::<methods::WebsiteLinkCancel>(Empty {})
            .await
            .unwrap()
    }
    async fn unlink(&self) -> WebViewStatus {
        self.client
            .call::<methods::WebsiteUnlink>(Empty {})
            .await
            .unwrap()
    }
    async fn status(&self) -> WebViewStatus {
        self.client
            .call::<methods::SysStatus>(Empty {})
            .await
            .unwrap()
            .web_view
    }
    fn kv(&self, key: &str) -> Option<String> {
        self.host.ctx.store().unwrap().kv_get(key).unwrap()
    }
    fn upload_url(&self) -> Option<String> {
        self.host
            .ctx
            .store()
            .unwrap()
            .get_settings()
            .unwrap()
            .status_upload_url
    }
    async fn wait_state(&self, want: WebViewState) -> WebViewStatus {
        let end = Instant::now() + WAIT;
        loop {
            let s = self.status().await;
            if s.state == want {
                return s;
            }
            assert!(
                Instant::now() < end,
                "still {:?}, wanted {want:?}: {s:?}",
                s.state
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }
    /// The whole store's text as far as this feature writes it: every key it uses, the
    /// settings and the event journal.
    fn stored_text(&self, except_token: bool) -> String {
        let store = self.host.ctx.store().unwrap();
        let mut out = String::new();
        for k in [
            LINK_KV,
            PROBLEM_KV,
            PENDING_KV,
            GITHUB_DONE_KV,
            FOUND_KV,
            OUTBOX_KV,
            nv_host::services::status_upload::LAST_SENT_KV,
        ] {
            out.push_str(&store.kv_get(k).unwrap().unwrap_or_default());
        }
        if !except_token {
            out.push_str(&store.kv_get(TOKEN_KV).unwrap().unwrap_or_default());
        }
        out.push_str(&serde_json::to_string(&store.get_settings().unwrap()).unwrap());
        for e in store.events_since(0, 100_000).unwrap() {
            out.push_str(&format!("{e:?}"));
        }
        out
    }
    async fn shutdown(self) {
        self.client.close();
        self.host.shutdown().await;
    }
}

/// None of these may appear in a status, an event, a log line or the store (but the token's own
/// key).
async fn assert_secret_nowhere(t: &T, secrets: &[&str]) {
    let status =
        serde_json::to_string(&t.client.call::<methods::SysStatus>(Empty {}).await.unwrap())
            .unwrap();
    let settings = serde_json::to_string(
        &t.client
            .call::<methods::SettingsGet>(Empty {})
            .await
            .unwrap(),
    )
    .unwrap();
    let events = t.events.lock().unwrap().join("\n");
    let stored = t.stored_text(true);
    let logs = log_text();
    for s in secrets {
        assert!(!s.is_empty());
        assert!(!status.contains(s), "in sys.status");
        assert!(!settings.contains(s), "in settings");
        assert!(!events.contains(s), "in an event");
        assert!(!stored.contains(s), "in the store");
        assert!(!logs.contains(s), "in a log line");
    }
}

fn app() -> nv_core::Application {
    nv_core::Application {
        id: "app-web-1".into(),
        company: "Fernway".into(),
        role: "Platform Engineer".into(),
        location: "Remote".into(),
        url: "https://boards.example/fernway/1".into(),
        stage: nv_core::Stage::Fill,
        status: nv_core::AppStatus::Working,
        updated: nv_core::Timestamp::from_unix(1_795_165_200),
        ..Default::default()
    }
}

async fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Link and approve (no GitHub name): the token the host holds afterwards.
async fn link(t: &T, site: &Site, github: Option<&str>) -> String {
    let s = t.start().await;
    assert_eq!(s.state, WebViewState::Linking, "{s:?}");
    site.approve(s.user_code.as_deref().unwrap(), github);
    t.wait_state(WebViewState::On).await;
    t.kv(TOKEN_KV).unwrap()
}

// ---------------------------------------------------------------- the tests

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn link_approve_upload_and_unlink() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    assert_eq!(t.status().await, WebViewStatus::default(), "off by default");

    let s = t.start().await;
    assert_eq!(s.state, WebViewState::Linking);
    let code = s.user_code.clone().unwrap();
    assert_eq!(code, "TEST-0001");
    assert_eq!(
        s.verify_url.as_deref(),
        Some(format!("{}/app/connect?code={code}", site.base).as_str())
    );
    let left = s.expires_at.unwrap().secs_since(nv_core::Timestamp::now());
    assert!((590..=600).contains(&left), "{left}");
    assert!(t.kv(PENDING_KV).is_some());
    assert_eq!(
        t.kv(TOKEN_KV),
        None,
        "the token is stored under the upload's key only on approval"
    );

    // `start`: exactly the three fields, no Authorization.
    let start = site.seen()[0].clone();
    assert_eq!(start.route, "/api/link/start");
    assert!(start.auth.is_none());
    let body = start.json();
    let mut keys: Vec<&str> = body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["app_version", "pc_name", "token_hash"]);
    assert_eq!(body["app_version"], env!("CARGO_PKG_VERSION"));
    let hash = body["token_hash"].as_str().unwrap().to_string();

    // Polls carry the bearer token and no body.
    until("a poll", || site.count("/api/link/poll") >= 2).await;
    let polls: Vec<Seen> = site
        .seen()
        .into_iter()
        .filter(|s| s.route == "/api/link/poll")
        .collect();
    let token = polls[0].token().unwrap().to_string();
    assert!(
        polls
            .iter()
            .all(|p| p.token() == Some(token.as_str()) && p.body.is_empty())
    );
    assert_eq!(sha256_hex(&token), hash, "the hash sent is the token's");
    assert!(token.starts_with("nvs_") && token.len() == 47);

    site.approve(&code, None);
    let on = t.wait_state(WebViewState::On).await;
    assert_eq!(on.account.as_deref(), Some("juno@example.com"));
    assert_eq!(
        on.pc_name.as_deref(),
        Some(body["pc_name"].as_str().unwrap())
    );
    assert_eq!(on.problem.as_deref(), None);
    assert_eq!(
        t.kv(TOKEN_KV).as_deref(),
        Some(token.as_str()),
        "the upload's own key"
    );
    assert_eq!(t.upload_url(), Some(format!("{}/api/status", site.base)));
    assert_eq!(t.kv(PENDING_KV), None);
    assert!(t.kv(LINK_KV).is_some());

    // The existing upload works right away, unchanged.
    let up = &t.host.ctx.services.status_upload;
    up.report(&t.host.ctx, &app());
    let r = up.sweep(&t.host.ctx).await;
    assert_eq!(r.sent, 1, "{r:?}");
    let lines = site.lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(
        lines[0].0.as_deref(),
        Some(format!("Bearer {token}").as_str())
    );
    let mut fields: Vec<&str> = lines[0]
        .1
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        [
            "application_id",
            "employer",
            "role",
            "stage",
            "status",
            "timestamp"
        ]
    );
    assert!(t.status().await.last_sent_at.is_some());
    assert_secret_nowhere(&t, &[&token, &hash]).await;

    // Off: the website is told, then everything is forgotten.
    up.report(&t.host.ctx, &app());
    assert_eq!(up.pending(&t.host.ctx).len(), 1);
    let off = t.unlink().await;
    assert_eq!(off.state, WebViewState::Off);
    assert_eq!(off.problem, None);
    let unlink = site
        .seen()
        .into_iter()
        .find(|s| s.route == "/api/link/unlink")
        .unwrap();
    assert_eq!(unlink.token(), Some(token.as_str()));
    assert_eq!(site.connected(), 0);
    assert_eq!(t.kv(TOKEN_KV), None);
    assert_eq!(t.upload_url(), None);
    assert!(up.pending(&t.host.ctx).is_empty(), "the outbox is dropped");
    assert_eq!(t.kv(LINK_KV), None);
    assert_eq!(t.status().await, WebViewStatus::default());
    // Nothing more is sent.
    let before = site.total();
    up.report(&t.host.ctx, &app());
    up.sweep(&t.host.ctx).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(site.total(), before);
    assert_secret_nowhere(&t, &[&token, &hash]).await;
    // The code is shown in the status while linking (that is its job), but never logged or
    // stored.
    assert!(!log_text().contains(&code));
    assert!(!t.stored_text(false).contains(&code));
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_window_with_older_settings_never_clears_the_link() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    // The window read the settings before the link (no status address)...
    let old = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    assert_eq!(old.status_upload_url, None);
    link(&t, &site, None).await;
    // ...and saves something else with that copy: the address stays Web view's.
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams {
            settings: nv_core::Settings {
                github_on_connect: false,
                ..old
            },
        })
        .await
        .unwrap();
    assert_eq!(t.upload_url(), Some(format!("{}/api/status", site.base)));
    assert_eq!(t.status().await.state, WebViewState::On);
    let up = &t.host.ctx.services.status_upload;
    up.report(&t.host.ctx, &app());
    assert_eq!(up.sweep(&t.host.ctx).await.sent, 1);
    // Off: the address is the window's again.
    t.unlink().await;
    let s = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams {
            settings: nv_core::Settings {
                status_upload_url: Some("https://dash.example/api/status".into()),
                ..s
            },
        })
        .await
        .unwrap();
    assert_eq!(
        t.upload_url().as_deref(),
        Some("https://dash.example/api/status")
    );
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unlink_forgets_even_when_the_website_does_not_answer() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    link(&t, &site, None).await;
    site.push("/api/link/unlink", canned(500, "{}"));
    let off = t.unlink().await;
    assert_eq!(off.state, WebViewState::Off);
    assert_eq!(off.problem.as_deref(), Some(web_view::NOT_UNLINKED));
    assert_eq!((t.kv(TOKEN_KV), t.upload_url()), (None, None));
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancel_forgets_the_link_and_stops_polling() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    t.start().await;
    until("a poll", || site.count("/api/link/poll") >= 1).await;
    let s = t.cancel().await;
    assert_eq!(s, WebViewStatus::default());
    assert_eq!(t.kv(PENDING_KV), None);
    // One unlink with the pending token (a Connect pressed at that moment is undone), then
    // nothing more.
    until("the unlink", || site.count("/api/link/unlink") == 1).await;
    let polls = site.count("/api/link/poll");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(site.count("/api/link/poll"), polls, "no poll after cancel");
    let unlink = site
        .seen()
        .into_iter()
        .find(|s| s.route == "/api/link/unlink")
        .unwrap();
    let start = site.seen()[0].json();
    assert_eq!(
        sha256_hex(unlink.token().unwrap()),
        start["token_hash"].as_str().unwrap()
    );
    assert_eq!(t.kv(TOKEN_KV), None);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_code_turns_it_off_with_a_plain_line() {
    let site = Site::start().await;
    site.set_timing(1, 1);
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    t.start().await;
    let s = t.wait_state(WebViewState::Off).await;
    assert_eq!(s.problem.as_deref(), Some(EXPIRED));
    assert_eq!(t.kv(PENDING_KV), None);
    assert_eq!(t.kv(TOKEN_KV), None);
    let polls = site.count("/api/link/poll");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        site.count("/api/link/poll"),
        polls,
        "no poll past the expiry"
    );
    // Starting again clears the line and gives a new code.
    let again = t.start().await;
    assert_eq!(again.state, WebViewState::Linking);
    assert_eq!(again.problem, None);
    assert_eq!(again.user_code.as_deref(), Some("TEST-0002"));
    t.cancel().await;
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_website_says_expired() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    site.push(
        "/api/link/poll",
        json_answer(410, json!({ "state": "expired" })),
    );
    t.start().await;
    let s = t.wait_state(WebViewState::Off).await;
    assert_eq!(s.problem.as_deref(), Some(EXPIRED));
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn not_mine_on_the_website_turns_it_off() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    let s = t.start().await;
    site.decide(s.user_code.as_deref().unwrap(), Decision::Deny);
    let s = t.wait_state(WebViewState::Off).await;
    assert_eq!(s.problem.as_deref(), Some(DENIED));
    assert_eq!((t.kv(TOKEN_KV), t.upload_url()), (None, None));
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn busy_answers_back_off_within_the_expiry() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    // `start` itself: 503 and 429 are plain failures the user can retry.
    site.push("/api/link/start", canned(503, "{}"));
    let s = t.start().await;
    assert_eq!(s.state, WebViewState::Failing);
    assert_eq!(s.problem.as_deref(), Some(web_view::NOT_READY));
    let mut busy = canned(429, "{}");
    busy.headers.push(("retry-after".into(), "30".into()));
    site.push("/api/link/start", busy);
    let s = t.start().await;
    assert_eq!(s.state, WebViewState::Failing);
    assert!(
        s.problem
            .as_deref()
            .unwrap()
            .contains("Try again in about 30 seconds"),
        "{s:?}"
    );
    assert_eq!(t.cancel().await, WebViewStatus::default());

    // `poll`: 503, 503, then 429 asking for one second; the waits grow; then it links.
    site.push("/api/link/poll", canned(503, "{}"));
    site.push("/api/link/poll", canned(503, "{}"));
    let mut slow = canned(429, "{}");
    slow.headers.push(("retry-after".into(), "1".into()));
    site.push("/api/link/poll", slow);
    let s = t.start().await;
    until("four polls", || site.count("/api/link/poll") >= 4).await;
    let busy_line = t.status().await;
    assert_eq!(busy_line.state, WebViewState::Linking);
    let at: Vec<Instant> = site
        .seen()
        .into_iter()
        .filter(|x| x.route == "/api/link/poll")
        .map(|x| x.at)
        .collect();
    let gaps: Vec<Duration> = at.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps[0] >= Duration::from_millis(110), "doubled: {gaps:?}");
    assert!(
        gaps[1] >= Duration::from_millis(220),
        "doubled again: {gaps:?}"
    );
    assert!(
        gaps[2] >= Duration::from_millis(950),
        "Retry-After honoured: {gaps:?}"
    );
    site.approve(s.user_code.as_deref().unwrap(), None);
    let on = t.wait_state(WebViewState::On).await;
    assert_eq!(on.problem, None);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_website_line_while_busy_is_shown() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let o = TestOverrides {
        web_view_poll_every: Some(Duration::from_millis(400)),
        ..overrides()
    };
    let t = T::on_with(dir.path(), &site, o).await;
    site.push("/api/link/poll", canned(503, "{}"));
    t.start().await;
    until("one poll", || site.count("/api/link/poll") >= 1).await;
    let end = Instant::now() + WAIT;
    loop {
        let s = t.status().await;
        if let Some(p) = s.problem {
            assert!(
                p.starts_with("The website is busy. Nostavio will ask again in"),
                "{p}"
            );
            assert_eq!(s.state, WebViewState::Linking);
            break;
        }
        assert!(Instant::now() < end);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    t.cancel().await;
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_link_start_while_linking_sends_nothing_new() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    let a = t.start().await;
    let b = t.start().await;
    assert_eq!(a.user_code, b.user_code);
    assert_eq!(a.expires_at, b.expires_at);
    assert_eq!(site.count("/api/link/start"), 1);
    // While on, a start is refused in a sentence and sends nothing.
    site.approve(a.user_code.as_deref().unwrap(), None);
    t.wait_state(WebViewState::On).await;
    let e = t
        .client
        .call::<methods::WebsiteLinkStart>(Empty {})
        .await
        .unwrap_err();
    assert!(e.to_string().contains(web_view::ALREADY_ON), "{e}");
    assert_eq!(site.count("/api/link/start"), 1);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_later_401_turns_web_view_off() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    link(&t, &site, None).await;
    let svc = &t.host.ctx.services.web_view;
    // Still connected on the website: the re-check keeps it on.
    assert_eq!(svc.recheck(&t.host.ctx).await, web_view::Recheck::Done);
    assert_eq!(t.status().await.state, WebViewState::On);
    // `Disconnect` on the website: the next re-check turns it off with a plain line.
    site.disconnect_all();
    t.host
        .ctx
        .services
        .status_upload
        .report(&t.host.ctx, &app());
    assert_eq!(svc.recheck(&t.host.ctx).await, web_view::Recheck::Done);
    let s = t.status().await;
    assert_eq!(s.state, WebViewState::Off);
    assert_eq!(s.problem.as_deref(), Some(DISCONNECTED));
    assert_eq!((t.kv(TOKEN_KV), t.upload_url()), (None, None));
    assert!(
        t.host
            .ctx
            .services
            .status_upload
            .pending(&t.host.ctx)
            .is_empty()
    );
    // Off: the re-check sends nothing more.
    let before = site.total();
    assert_eq!(svc.recheck(&t.host.ctx).await, web_view::Recheck::NotLinked);
    assert_eq!(site.total(), before);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_mid_link_resumes_it_and_then_it_is_approved() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    let s = t.start().await;
    let code = s.user_code.unwrap();
    // The pending link is kept under its own key (its token too), and nowhere else.
    let stored = t.kv(PENDING_KV).unwrap();
    let token = site
        .seen()
        .into_iter()
        .find_map(|x| x.token().map(str::to_string));
    t.shutdown().await;

    let t = T::on(dir.path(), &site).await;
    let s = t.status().await;
    assert_eq!(s.state, WebViewState::Linking, "resumed");
    assert_eq!(s.problem, None);
    let view = t.link_view().await.unwrap();
    assert_eq!(view.user_code, code, "the same code again");
    until("a poll after the restart", || {
        site.count("/api/link/poll") >= 1
    })
    .await;
    let polled = site
        .seen()
        .into_iter()
        .find(|x| x.route == "/api/link/poll")
        .unwrap();
    assert!(
        stored.contains(polled.token().unwrap()),
        "the stored token is the one polled"
    );
    if let Some(token) = token {
        assert_eq!(polled.token(), Some(token.as_str()));
    }
    site.approve(&code, None);
    let on = t.wait_state(WebViewState::On).await;
    assert_eq!(on.account.as_deref(), Some("juno@example.com"));
    assert_eq!(t.kv(PENDING_KV), None, "deleted on approval");
    assert!(t.kv(TOKEN_KV).is_some());
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connect_pressed_while_the_app_was_closed_is_found_at_start() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    let code = t.start().await.user_code.unwrap();
    t.shutdown().await;
    // The user presses Connect on the website while Nostavio is closed.
    site.approve(&code, None);
    let t = T::on(dir.path(), &site).await;
    let on = t.wait_state(WebViewState::On).await;
    assert_eq!(on.account.as_deref(), Some("juno@example.com"));
    assert_eq!(on.problem, None);
    assert_eq!(t.kv(PENDING_KV), None);
    assert_eq!(site.connected(), 1, "no PC left dangling on the website");
    let up = &t.host.ctx.services.status_upload;
    up.report(&t.host.ctx, &app());
    assert_eq!(up.sweep(&t.host.ctx).await.sent, 1);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_code_that_expired_while_the_app_was_closed_says_so() {
    let site = Site::start().await;
    site.set_timing(2, 1);
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    t.start().await;
    t.shutdown().await;
    tokio::time::sleep(Duration::from_millis(2_300)).await;
    let before = site.total();
    let t = T::on(dir.path(), &site).await;
    let s = t.status().await;
    assert_eq!(s.state, WebViewState::Off);
    assert_eq!(s.problem.as_deref(), Some(RESTARTED));
    assert_eq!((t.kv(TOKEN_KV), t.kv(PENDING_KV)), (None, None));
    assert_eq!(t.link_view().await, None);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        site.total(),
        before,
        "nothing was sent for a code already expired"
    );
    // A new start clears the line.
    assert_eq!(t.start().await.problem, None);
    t.cancel().await;
    assert_eq!(t.kv(PENDING_KV), None, "deleted on cancel");
    t.shutdown().await;
}

/// Correction 1: a paired device and a bare local-token connection see that linking is in
/// progress, never the code or the page, by any method or event.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_window_ever_gets_the_code() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    // A bare local-token connection over a real socket, subscribed to every event (the window's
    // client above connected first, as the bridge).
    set_bridge_check(dir.path(), BridgeCheck::TrustNone);
    let mut bare = raw_local(&t.host).await;
    let s = t.start().await;
    let code = s.user_code.clone().unwrap();
    let verify = s.verify_url.clone().unwrap();
    assert_eq!(t.link_view().await.unwrap().user_code, code);
    let device = Principal::Device("dev-1".into());
    for who in [&device, &Principal::BareLocal] {
        let st = nv_host::rpc::dispatch(&t.host.ctx, who, "sys.status", json!({}))
            .await
            .unwrap();
        assert_eq!(st["webView"]["state"], "linking", "{who:?} sees linking");
        let text = st.to_string();
        assert!(!text.contains(&code) && !text.contains(&verify), "{who:?}");
        for m in ["website.link_view", "website.link_start"] {
            let e = nv_host::rpc::dispatch(&t.host.ctx, who, m, json!({}))
                .await
                .unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden, "{m} {who:?}");
            assert!(!e.message.contains(&code));
        }
    }
    // Over the socket: status and link_view, then every event that arrived meanwhile.
    let (r, mut seen) = raw_call(&mut bare, 10, "sys.status", json!({})).await;
    let st = r.unwrap();
    assert_eq!(st["webView"]["state"], "linking");
    let (r, more) = raw_call(&mut bare, 11, "website.link_view", json!({})).await;
    seen.extend(more);
    assert_eq!(r.unwrap_err().code, ErrorCode::Forbidden);
    // Let the poll loop publish more (a busy line), then read what the socket got.
    site.push("/api/link/poll", canned(503, "{}"));
    until("a busy poll", || site.count("/api/link/poll") >= 2).await;
    let (r, more) = raw_call(&mut bare, 12, "sys.status", json!({})).await;
    seen.extend(more);
    r.unwrap();
    let all = serde_json::to_string(&seen.iter().map(|e| &e.event).collect::<Vec<_>>()).unwrap()
        + &st.to_string();
    assert!(!all.contains(&code) && !all.contains(&verify));
    // Nor in what the window's own events carry.
    let events = t.events.lock().unwrap().join("\n");
    assert!(!events.contains(&code) && !events.contains(&verify));
    t.cancel().await;
    t.shutdown().await;
}

/// Correction 3: where status is sent is set by the window on the host PC only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_window_sets_where_status_is_sent() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    let current = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    let device = Principal::Device("dev-1".into());
    for who in [&device, &Principal::BareLocal] {
        for next in [
            nv_core::Settings {
                site_url: "http://127.0.0.1:9/".into(),
                ..current.clone()
            },
            nv_core::Settings {
                status_upload_url: Some("https://elsewhere.example/api/status".into()),
                ..current.clone()
            },
        ] {
            let e = nv_host::rpc::dispatch(
                &t.host.ctx,
                who,
                "settings.set",
                json!({ "settings": next }),
            )
            .await
            .unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden, "{who:?}");
            assert_eq!(e.message, nv_host::reads::SITE_SETTINGS_HOST_ONLY);
        }
        // Any other change, with those two as they are, is saved as before.
        let other = nv_core::Settings {
            github_on_connect: false,
            ..current.clone()
        };
        nv_host::rpc::dispatch(
            &t.host.ctx,
            who,
            "settings.set",
            json!({ "settings": other }),
        )
        .await
        .unwrap();
        let e = nv_host::rpc::dispatch(
            &t.host.ctx,
            who,
            "website.set_token",
            json!({ "token": "nvs_fictional" }),
        )
        .await
        .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{who:?}");
    }
    let after = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    assert_eq!(after.site_url, current.site_url);
    assert_eq!(after.status_upload_url, current.status_upload_url);
    assert_eq!(t.kv(TOKEN_KV), None);
    // The window itself still sets both.
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams {
            settings: nv_core::Settings {
                status_upload_url: Some("https://dash.example/api/status".into()),
                ..after
            },
        })
        .await
        .unwrap();
    assert_eq!(
        t.upload_url().as_deref(),
        Some("https://dash.example/api/status")
    );
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_after_linking_stays_on() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    let token = link(&t, &site, None).await;
    t.shutdown().await;
    let polls = site.count("/api/link/poll");

    let t = T::on(dir.path(), &site).await;
    // The at-start re-check asks once and keeps it on.
    until("the at-start re-check", || {
        site.count("/api/link/poll") == polls + 1
    })
    .await;
    let s = t.status().await;
    assert_eq!(s.state, WebViewState::On);
    assert_eq!(s.account.as_deref(), Some("juno@example.com"));
    assert_eq!(t.kv(TOKEN_KV).as_deref(), Some(token.as_str()));
    let last = site.seen().last().cloned().unwrap();
    assert_eq!(last.token(), Some(token.as_str()));
    t.shutdown().await;
}

/// Off means off: with Web view off the host makes no request to the website and queues nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_request_at_all_while_off() {
    let site = Site::start().await;
    let gh = github_stand_in();
    let dir = tempfile::tempdir().unwrap();
    let o = TestOverrides {
        upload_manual: false,
        upload_sweep_every: Some(Duration::from_millis(50)),
        web_view_recheck_every: Some(Duration::from_millis(50)),
        web_view_retry_every: Some(Duration::from_millis(50)),
        ..overrides()
    };
    let t = T::on_with(dir.path(), &site, o).await;
    t.host.ctx.services.import.use_github_api(&gh.base);
    let ctx = &t.host.ctx;
    let up = &ctx.services.status_upload;
    // Everything that could send: the re-check (now and on its timer), the upload, cancel and
    // unlink while off.
    for _ in 0..3 {
        assert_eq!(
            ctx.services.web_view.recheck(ctx).await,
            web_view::Recheck::NotLinked
        );
        up.report(ctx, &app());
        assert!(up.pending(ctx).is_empty(), "nothing is queued");
        up.sweep(ctx).await;
        assert_eq!(t.cancel().await, WebViewStatus::default());
        assert_eq!(t.unlink().await, WebViewStatus::default());
    }
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(site.total(), 0, "{:?}", site.seen());
    assert!(gh.hits.lock().unwrap().is_empty());
    assert_eq!(t.status().await, WebViewStatus::default());
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_demo_and_the_sandbox_never_call() {
    let site = Site::start().await;
    // The demo.
    let dir = tempfile::tempdir().unwrap();
    logs();
    let host = host_on(dir.path(), overrides(), true).await;
    {
        let store = host.ctx.store().unwrap();
        let mut s = store.get_settings().unwrap();
        s.site_url = site.base.clone();
        store.set_settings(&s, host.ctx.now()).unwrap();
    }
    for m in [
        "website.link_start",
        "website.link_cancel",
        "website.unlink",
    ] {
        let e = nv_host::rpc::dispatch(&host.ctx, &Principal::Local, m, json!({}))
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Unavailable, "{m}");
        assert_eq!(e.message, NOT_HERE);
    }
    assert_eq!(
        host.ctx.services.web_view.status(&host.ctx),
        WebViewStatus::default()
    );
    assert_eq!(
        host.ctx.services.web_view.recheck(&host.ctx).await,
        web_view::Recheck::NotLinked
    );
    host.shutdown().await;

    // The sandbox (the loopback rule allowed, so only the sandbox refusal can stop it).
    let dir = tempfile::tempdir().unwrap();
    set_test_overrides(
        dir.path(),
        TestOverrides {
            allow_loopback_http: true,
            ..TestOverrides::default()
        },
    );
    let host = nv_host::start(nv_host::HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        sandbox: Some(nv_host::sandbox::SandboxOptions {
            headless: true,
            ..Default::default()
        }),
        ..nv_host::HostConfig::default()
    })
    .await
    .unwrap();
    {
        let store = host.ctx.store().unwrap();
        let mut s = store.get_settings().unwrap();
        s.site_url = site.base.clone();
        store.set_settings(&s, host.ctx.now()).unwrap();
    }
    for m in [
        "website.link_start",
        "website.link_cancel",
        "website.unlink",
    ] {
        let e = nv_host::rpc::dispatch(&host.ctx, &Principal::Local, m, json!({}))
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Unavailable, "{m}");
        assert_eq!(e.message, NOT_HERE);
    }
    let st = nv_host::reads::sys_status(&host.ctx).unwrap();
    assert_eq!(st.web_view, WebViewStatus::default());
    host.shutdown().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(site.total(), 0, "neither ever called the website");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hostile_answers_are_refused() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;

    // `start` gives a page on another site: refused, nothing polled, nothing opened.
    site.push(
        "/api/link/start",
        json_answer(
            200,
            json!({ "user_code": "ABCD-EFGH", "verify_url": "https://evil.example/app/connect?code=ABCD-EFGH", "expires_in": 600, "interval": 5 }),
        ),
    );
    let s = t.start().await;
    assert_eq!(s.state, WebViewState::Failing);
    assert_eq!(s.problem.as_deref(), Some(OFF_ORIGIN));
    assert_eq!((s.verify_url, s.user_code), (None, None));

    // An answer too long.
    site.push("/api/link/start", canned(200, &" ".repeat(64 * 1024)));
    let s = t.start().await;
    assert_eq!(s.problem.as_deref(), Some(TOO_LONG));

    // A redirect elsewhere is not followed: the other server sees nothing.
    let other = Site::start().await;
    let mut moved = canned(307, "{}");
    moved
        .headers
        .push(("location".into(), format!("{}/api/link/start", other.base)));
    site.push("/api/link/start", moved);
    let s = t.start().await;
    assert_eq!(s.problem.as_deref(), Some(REDIRECTED));
    assert_eq!(other.total(), 0);

    // `poll` with a state the contract does not have.
    site.push(
        "/api/link/poll",
        json_answer(200, json!({ "state": "maybe" })),
    );
    let s = t.start().await;
    assert_eq!(s.state, WebViewState::Linking);
    let s = t.wait_state(WebViewState::Failing).await;
    assert_eq!(s.problem.as_deref(), Some(UNKNOWN_ANSWER));

    // `approved` with a status address on another site: refused, the token is never stored.
    site.push(
        "/api/link/poll",
        json_answer(
            200,
            json!({ "state": "approved", "status_url": "https://evil.example/api/status", "pc_name": "STUDIO-PC", "account": "juno@example.com", "github_login": null }),
        ),
    );
    t.start().await;
    let s = t.wait_state(WebViewState::Failing).await;
    assert_eq!(s.problem.as_deref(), Some(OFF_ORIGIN));
    assert_eq!((t.kv(TOKEN_KV), t.upload_url()), (None, None));
    assert_eq!(other.total(), 0);
    let polls = site.count("/api/link/poll");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(site.count("/api/link/poll"), polls, "stopped");

    // A redirect on the re-check, once linked, is refused too and keeps the old address.
    assert_eq!(t.cancel().await, WebViewStatus::default());
    link(&t, &site, None).await;
    let mut moved = canned(302, "{}");
    moved
        .headers
        .push(("location".into(), format!("{}/api/link/poll", other.base)));
    site.push("/api/link/poll", moved);
    let svc = &t.host.ctx.services.web_view;
    assert_eq!(svc.recheck(&t.host.ctx).await, web_view::Recheck::Retry);
    let s = t.status().await;
    assert_eq!(s.state, WebViewState::Failing);
    assert_eq!(s.problem.as_deref(), Some(REDIRECTED));
    assert_eq!(t.upload_url(), Some(format!("{}/api/status", site.base)));
    assert_eq!(other.total(), 0);
    // The next good answer clears it.
    assert_eq!(svc.recheck(&t.host.ctx).await, web_view::Recheck::Done);
    assert_eq!(t.status().await.state, WebViewState::On);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_address_is_checked_and_asked_for() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    // Empty (the build's default is empty today): the window asks; nothing is sent.
    t.set_site("").await;
    let s = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    assert_eq!(s.site_url, nv_core::DEFAULT_SITE_URL);
    let e = t
        .client
        .call::<methods::WebsiteLinkStart>(Empty {})
        .await
        .unwrap_err();
    assert!(e.to_string().contains(web_view::NO_ADDRESS), "{e}");
    // Not https: refused when saved.
    let s = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    let e = t
        .client
        .call::<methods::SettingsSet>(SettingsSetParams {
            settings: nv_core::Settings {
                site_url: "http://nostavio.example".into(),
                ..s.clone()
            },
        })
        .await
        .unwrap_err();
    assert!(e.to_string().contains(web_view::BAD_ADDRESS), "{e}");
    // An https address off this PC: a test host never reaches it.
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams {
            settings: nv_core::Settings {
                site_url: "https://nostavio.example".into(),
                ..s
            },
        })
        .await
        .unwrap();
    let e = t
        .client
        .call::<methods::WebsiteLinkStart>(Empty {})
        .await
        .unwrap_err();
    assert!(e.to_string().contains(web_view::TEST_HOST), "{e}");
    assert_eq!(site.total(), 0);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_window_on_this_pc_links() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    let device = Principal::Device("dev-1".into());
    for m in [
        "website.link_start",
        "website.link_cancel",
        "website.unlink",
    ] {
        for who in [&device, &Principal::BareLocal] {
            let e = nv_host::rpc::dispatch(&t.host.ctx, who, m, json!({}))
                .await
                .unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden, "{m} {who:?}");
        }
    }
    assert_eq!(site.total(), 0);
    // A paired device reads the state and takes found projects like the window.
    let v = nv_host::rpc::dispatch(&t.host.ctx, &device, "import.take_found", json!({}))
        .await
        .unwrap();
    assert_eq!(v, json!([]));
    t.shutdown().await;

    // Over a real socket, a local-token connection that is not the window is refused too.
    let dir = tempfile::tempdir().unwrap();
    set_bridge_check(dir.path(), BridgeCheck::TrustNone);
    let t = T::on(dir.path(), &site).await;
    for m in [
        "website.link_start",
        "website.link_cancel",
        "website.unlink",
    ] {
        let e = t.client.call_value(m, json!({})).await.unwrap_err();
        let ClientError::Remote(p) = e else {
            panic!("{m}: {e}")
        };
        assert_eq!(p.code, ErrorCode::Forbidden, "{m}");
    }
    assert_eq!(site.total(), 0);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_github_projects_are_looked_up_once() {
    let site = Site::start().await;
    let gh = github_stand_in();
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    t.host.ctx.services.import.use_github_api(&gh.base);
    let bank_before =
        serde_json::to_string(&t.client.call::<methods::BankGet>(Empty {}).await.unwrap()).unwrap();
    link(&t, &site, Some("juno-marsh")).await;
    until("the import.found event", || {
        t.events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.contains("\"import.found\"") && e.contains("juno-marsh"))
    })
    .await;
    let hits = gh.hits.lock().unwrap().len();
    assert!(hits > 0);
    assert!(gh.hits.lock().unwrap().iter().all(|p| p.starts_with('/')));
    let found = t
        .client
        .call::<methods::ImportTakeFound>(Empty {})
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].title, "Projects found on GitHub for juno-marsh");
    assert_eq!(found[0].from, web_view::FROM_FIRST_APPROVAL);
    assert_eq!(
        found[0].batch.source,
        nv_core::ImportSource::GitHub {
            user: "juno-marsh".into()
        }
    );
    assert!(
        found[0]
            .batch
            .entries
            .iter()
            .any(|e| e.kind == nv_core::EntryKind::Project)
    );
    // Handed over once; the bank is untouched until the review is applied.
    assert!(
        t.client
            .call::<methods::ImportTakeFound>(Empty {})
            .await
            .unwrap()
            .is_empty()
    );
    let bank_after =
        serde_json::to_string(&t.client.call::<methods::BankGet>(Empty {}).await.unwrap()).unwrap();
    assert_eq!(bank_before, bank_after, "nothing added unreviewed");
    // It goes into the existing review as any GitHub batch does.
    let review = t
        .client
        .call::<methods::ImportReviewBatches>(ImportReviewParams {
            batches: vec![found[0].batch.clone()],
        })
        .await
        .unwrap();
    assert!(!review.rows.is_empty());

    // The re-check answers with the same name: no second look-up.
    let svc = &t.host.ctx.services.web_view;
    assert_eq!(svc.recheck(&t.host.ctx).await, web_view::Recheck::Done);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(gh.hits.lock().unwrap().len(), hits, "once per name");
    assert!(t.kv(GITHUB_DONE_KV).unwrap().contains("juno-marsh"));
    // No AI was asked for anything.
    let usage = t.client.call::<methods::UsageGet>(Empty {}).await.unwrap();
    assert_eq!(usage.total.total_tokens(), 0);
    t.shutdown().await;
}

/// H7: a GitHub name that a later re-check shows (the website chose it, not the user) is never
/// looked up by itself: it waits in the status for Settings' line, only the real window on the
/// host PC answers it, and `Not now` is remembered for that name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_later_github_name_is_asked_about_never_looked_up() {
    let site = Site::start().await;
    let gh = github_stand_in();
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    t.host.ctx.services.import.use_github_api(&gh.base);
    link(&t, &site, None).await;
    assert_eq!(t.status().await.github_offer, None);
    // The website's account now names a GitHub user.
    site.set_github(Some("juno-marsh"));
    let svc = &t.host.ctx.services.web_view;
    assert_eq!(svc.recheck(&t.host.ctx).await, web_view::Recheck::Done);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        gh.hits.lock().unwrap().is_empty(),
        "not looked up by itself"
    );
    assert_eq!(t.kv(FOUND_KV), None);
    assert_eq!(t.status().await.github_offer.as_deref(), Some("juno-marsh"));
    // A paired device or a bare local-token connection cannot answer it.
    for who in [Principal::Device("dev-1".into()), Principal::BareLocal] {
        let e = nv_host::rpc::dispatch(
            &t.host.ctx,
            &who,
            "website.github_offer",
            json!({ "lookUp": true }),
        )
        .await
        .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{who:?}");
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(gh.hits.lock().unwrap().is_empty());
    // The window on the host PC: `Not now`. Gone, and not raised again for that name.
    let s = t
        .client
        .call::<methods::WebsiteGithubOffer>(GithubOfferParams { look_up: false })
        .await
        .unwrap();
    assert_eq!(s.github_offer, None);
    assert_eq!(svc.recheck(&t.host.ctx).await, web_view::Recheck::Done);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(t.status().await.github_offer, None);
    assert!(gh.hits.lock().unwrap().is_empty());
    // Nothing waiting: a plain refusal.
    let e = t
        .client
        .call::<methods::WebsiteGithubOffer>(GithubOfferParams { look_up: true })
        .await
        .unwrap_err();
    assert!(e.to_string().contains(web_view::NO_GITHUB_OFFER), "{e}");
    t.shutdown().await;
}

/// H7: `Look up` on a later name runs the same look-up, and the review says where the name
/// came from; a link's first approval with a name and a re-check showing the same name never
/// asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn looking_up_a_later_github_name_says_where_it_came_from() {
    let site = Site::start().await;
    let gh = github_stand_in();
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    t.host.ctx.services.import.use_github_api(&gh.base);
    link(&t, &site, None).await;
    site.set_github(Some("juno-marsh"));
    let svc = &t.host.ctx.services.web_view;
    svc.recheck(&t.host.ctx).await;
    assert_eq!(t.status().await.github_offer.as_deref(), Some("juno-marsh"));
    let s = t
        .client
        .call::<methods::WebsiteGithubOffer>(GithubOfferParams { look_up: true })
        .await
        .unwrap();
    assert_eq!(s.github_offer, None);
    until("the import.found event", || {
        t.events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.contains("\"import.found\"") && e.contains("juno-marsh"))
    })
    .await;
    let found = t
        .client
        .call::<methods::ImportTakeFound>(Empty {})
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].from, web_view::FROM_LATER_CHECK);
    assert!(!gh.hits.lock().unwrap().is_empty());
    t.shutdown().await;

    // A first approval that names the user: looked up, never asked about, also at a re-check.
    let site = Site::start().await;
    let gh = github_stand_in();
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    t.host.ctx.services.import.use_github_api(&gh.base);
    link(&t, &site, Some("juno-marsh")).await;
    until("the first approval's look-up", || {
        t.kv(GITHUB_DONE_KV)
            .is_some_and(|d| d.contains("juno-marsh"))
    })
    .await;
    let svc = &t.host.ctx.services.web_view;
    svc.recheck(&t.host.ctx).await;
    assert_eq!(t.status().await.github_offer, None);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_github_look_up_can_be_switched_off() {
    let site = Site::start().await;
    let gh = github_stand_in();
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    t.host.ctx.services.import.use_github_api(&gh.base);
    let s = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    assert!(s.github_on_connect, "on by default");
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams {
            settings: nv_core::Settings {
                github_on_connect: false,
                ..s
            },
        })
        .await
        .unwrap();
    link(&t, &site, Some("juno-marsh")).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(gh.hits.lock().unwrap().is_empty());
    assert_eq!(t.kv(FOUND_KV), None);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_test_host_without_a_github_stand_in_never_reaches_github() {
    let site = Site::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = T::on(dir.path(), &site).await;
    link(&t, &site, Some("juno-marsh")).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(t.kv(FOUND_KV), None);
    assert_eq!(t.kv(GITHUB_DONE_KV), None, "not remembered: it never ran");
    assert!(log_text().contains("a test host never reaches GitHub"));
    t.shutdown().await;
}
