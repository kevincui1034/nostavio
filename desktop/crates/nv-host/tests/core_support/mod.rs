//! Helpers for the host-core tests: a loopback server for the fictional form replicas that
//! records every non-GET request, a headless Chrome profile guard, a scripted Claude Code
//! stand-in (with a raw MCP client for the host's tools), a multi-tab fake browser, and hosts on
//! temp folders seeded with the fictional demo bank.
//!
//! Nothing here reaches outside 127.0.0.1, runs the real `claude`, or touches a real profile.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)] // test helpers

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::channel::mpsc;
use futures::future::BoxFuture;
use nv_agent::{Agent, AgentEvent, McpEndpoint, RunHandle, RunSpec, Task};
use nv_browser::{
    Browser, BrowserEvent, FieldKind, FillReport, FillValue, FormField, FormOutline, PageInput,
    PageText, TabId,
};
use nv_core::{Application, Portal, Posting, Settings, StepUsage};
use nv_host::{BrowserChoice, HostConfig, Inject, RunningHost, Tuning, start_with};
use nv_proto::{Auth, Client, EventStream, LocalEndpoint};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub const WAIT: Duration = Duration::from_secs(60);

/// At most this many Chromes per test binary at once.
pub static CHROME_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

// ---------------------------------------------------------------- the form server

#[derive(Debug, Clone)]
pub struct Posted {
    pub method: String,
    pub path: String,
    pub content_type: String,
    pub body: Vec<u8>,
}

pub struct FormServer {
    pub addr: SocketAddr,
    posts: Arc<Mutex<Vec<Posted>>>,
    pages: Arc<Mutex<HashMap<String, String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FormServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/forms")
}

/// What every accepted POST answers: a confirmation page in the shape replicas use.
pub const CONFIRMATION_PAGE: &str = "<!doctype html><title>Received</title><h1>Application received</h1><p>Thank you for applying. Your application number: NV-10042.</p>";

impl FormServer {
    pub async fn start() -> FormServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let posts = Arc::new(Mutex::new(Vec::new()));
        let pages = Arc::new(Mutex::new(HashMap::new()));
        let (p, g) = (posts.clone(), pages.clone());
        let task = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else {
                    break;
                };
                let (p, g) = (p.clone(), g.clone());
                tokio::spawn(async move {
                    let _ = serve(sock, p, g).await;
                });
            }
        });
        FormServer {
            addr,
            posts,
            pages,
            task,
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    /// A replica from `desktop/fixtures/forms/`.
    pub fn form(&self, file: &str) -> String {
        self.url(&format!("/forms/{file}"))
    }

    /// Serve an inline page at `/pages/<name>`.
    pub fn add_page(&self, name: &str, html: &str) -> String {
        self.pages
            .lock()
            .unwrap()
            .insert(name.to_string(), html.to_string());
        self.url(&format!("/pages/{name}"))
    }

    pub fn posts(&self) -> Vec<Posted> {
        self.posts.lock().unwrap().clone()
    }

    pub async fn wait_posts(&self, n: usize, timeout: Duration) -> Vec<Posted> {
        let start = std::time::Instant::now();
        loop {
            let p = self.posts();
            if p.len() >= n || start.elapsed() > timeout {
                return p;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

async fn serve(
    mut sock: TcpStream,
    posts: Arc<Mutex<Vec<Posted>>>,
    pages: Arc<Mutex<HashMap<String, String>>>,
) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 1 << 20 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let path = first.next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    let mut content_type = String::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("content-type") {
                content_type = v.trim().to_string();
            }
        }
    }
    let mut body = buf[head_end..].to_vec();
    while body.len() < content_length {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    let (status, ctype, bytes): (&str, &str, Vec<u8>) = if method == "GET" || method == "HEAD" {
        let rel = path.split('?').next().unwrap_or("");
        if let Some(name) = rel.strip_prefix("/pages/") {
            match pages.lock().unwrap().get(name) {
                Some(h) => ("200 OK", "text/html; charset=utf-8", h.as_bytes().to_vec()),
                None => ("404 Not Found", "text/plain", b"not found".to_vec()),
            }
        } else {
            match rel.strip_prefix("/forms/") {
                Some(name)
                    if !name.contains("..") && !name.contains('/') && !name.contains('\\') =>
                {
                    match std::fs::read(fixtures_dir().join(name)) {
                        Ok(b) => ("200 OK", "text/html; charset=utf-8", b),
                        Err(_) => ("404 Not Found", "text/plain", b"not found".to_vec()),
                    }
                }
                _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
            }
        }
    } else {
        posts.lock().unwrap().push(Posted {
            method: method.clone(),
            path: path.clone(),
            content_type,
            body,
        });
        (
            "200 OK",
            "text/html; charset=utf-8",
            CONFIRMATION_PAGE.as_bytes().to_vec(),
        )
    };
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    sock.write_all(resp.as_bytes()).await?;
    if method != "HEAD" {
        sock.write_all(&bytes).await?;
    }
    sock.shutdown().await?;
    Ok(())
}

// ---------------------------------------------------------------- Chrome

pub fn chrome_available() -> bool {
    match nv_browser::find_chrome() {
        Ok(_) => true,
        Err(_) => {
            eprintln!("SKIPPED: Chrome was not found on this machine");
            false
        }
    }
}

/// A temp Chrome profile; whatever still runs on it at drop is killed, then it is removed.
pub struct ProfileGuard {
    dir: Option<tempfile::TempDir>,
}

impl ProfileGuard {
    pub fn new() -> ProfileGuard {
        ProfileGuard {
            dir: Some(
                tempfile::Builder::new()
                    .prefix("nv-host-core-chrome-")
                    .tempdir()
                    .unwrap(),
            ),
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.as_ref().unwrap().path().to_path_buf()
    }

    pub fn processes(&self) -> Vec<u32> {
        nv_browser::profile_processes(&self.path()).unwrap_or_default()
    }
}

impl Drop for ProfileGuard {
    fn drop(&mut self) {
        if let Some(d) = self.dir.take() {
            let _ = nv_browser::kill_profile_processes(d.path());
            let path = d.path().to_path_buf();
            if d.close().is_err() {
                std::thread::sleep(Duration::from_millis(500));
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
}

// ---------------------------------------------------------------- a scripted Claude Code

type Script = dyn Fn(RunSpec) -> BoxFuture<'static, Vec<AgentEvent>> + Send + Sync;

/// Records every run and answers it with what `script` returns for the spec.
pub struct ScriptedAgent {
    pub runs: Mutex<Vec<RunSpec>>,
    script: Box<Script>,
}

impl ScriptedAgent {
    pub fn new(
        script: impl Fn(RunSpec) -> BoxFuture<'static, Vec<AgentEvent>> + Send + Sync + 'static,
    ) -> Arc<ScriptedAgent> {
        Arc::new(ScriptedAgent {
            runs: Mutex::new(Vec::new()),
            script: Box::new(script),
        })
    }

    pub fn run_count(&self) -> usize {
        self.runs.lock().unwrap().len()
    }

    pub fn tasks(&self) -> Vec<Task> {
        self.runs.lock().unwrap().iter().map(|r| r.task).collect()
    }
}

impl Agent for ScriptedAgent {
    fn run(&self, spec: RunSpec) -> nv_agent::Result<RunHandle> {
        self.runs.lock().unwrap().push(spec.clone());
        let fut = (self.script)(spec);
        let (tx, rx) = mpsc::unbounded();
        tokio::spawn(async move {
            for e in fut.await {
                let _ = tx.unbounded_send(e);
            }
        });
        let (cancel, _) = futures::channel::oneshot::channel();
        Ok(RunHandle::new(rx, cancel))
    }
}

/// The final event of a run.
pub fn result(structured: Option<Value>, usage: StepUsage) -> Vec<AgentEvent> {
    vec![
        AgentEvent::Init {
            session_id: "s".into(),
            model: "fake".into(),
            tools: Vec::new(),
        },
        AgentEvent::Result {
            usage,
            cost_usd: Some(0.0),
            structured,
            is_error: false,
            text: String::new(),
        },
    ]
}

pub fn tokens(n: u64) -> StepUsage {
    StepUsage {
        input: n,
        output: 0,
        cache_read: 0,
        cache_write: 0,
        turns: 1,
    }
}

/// A minimal MCP client over streamable HTTP (what Claude Code does), for the fake agent.
pub struct McpClient {
    http: reqwest::Client,
    url: String,
    token: String,
    session: Option<String>,
    next: u64,
}

impl McpClient {
    pub async fn connect(endpoint: &McpEndpoint) -> McpClient {
        let cfg: Value = serde_json::from_str(&endpoint.config_json).unwrap();
        let token = cfg["mcpServers"]["nostavio"]["headers"]["Authorization"]
            .as_str()
            .unwrap()
            .trim_start_matches("Bearer ")
            .to_string();
        let mut c = McpClient {
            http: reqwest::Client::new(),
            url: endpoint.url.clone(),
            token,
            session: None,
            next: 1,
        };
        let init = c
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": {"name": "fake-claude", "version": "1"}
                }),
            )
            .await;
        assert!(init.get("result").is_some(), "initialize: {init}");
        c.notify("notifications/initialized").await;
        c
    }

    fn post(&self, body: Value) -> reqwest::RequestBuilder {
        let mut r = self
            .http
            .post(&self.url)
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .body(body.to_string());
        if let Some(s) = &self.session {
            r = r.header("Mcp-Session-Id", s);
        }
        r
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        let res = self
            .post(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .send()
            .await
            .unwrap();
        if let Some(s) = res.headers().get("mcp-session-id") {
            self.session = Some(s.to_str().unwrap().to_string());
        }
        let text = res.text().await.unwrap();
        parse_rpc(&text, id)
    }

    async fn notify(&mut self, method: &str) {
        let _ = self
            .post(json!({"jsonrpc": "2.0", "method": method}))
            .send()
            .await
            .unwrap();
    }

    /// Call a tool; returns (is_error, text).
    pub async fn call(&mut self, tool: &str, args: Value) -> (bool, String) {
        let r = self
            .request("tools/call", json!({"name": tool, "arguments": args}))
            .await;
        let result = &r["result"];
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        (result["isError"].as_bool().unwrap_or(false), text)
    }
}

fn parse_rpc(text: &str, id: u64) -> Value {
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        return v;
    }
    for line in text.lines() {
        if let Some(data) = line.strip_prefix("data:")
            && let Ok(v) = serde_json::from_str::<Value>(data.trim())
            && v.get("id").and_then(Value::as_u64) == Some(id)
        {
            return v;
        }
    }
    panic!("no JSON-RPC reply in: {text}");
}

// ---------------------------------------------------------------- a multi-tab fake browser

struct FakeTab {
    form: FormOutline,
    allowance: u32,
}

/// Several tabs, each with its own form (by URL, else the default form). Clicking the submit
/// button sends the submit through the gate exactly like the real one: with an allowance it is
/// let through (`SubmitAllowed`, counted in `posts`) and the page turns into a confirmation;
/// without one it is blocked (`SubmitBlocked`).
pub struct MultiFake {
    pub forms: Mutex<HashMap<String, FormOutline>>,
    pub default_form: Mutex<FormOutline>,
    tabs: Mutex<HashMap<TabId, FakeTab>>,
    next: AtomicU64,
    subs: Mutex<Vec<mpsc::UnboundedSender<BrowserEvent>>>,
    pub posts: AtomicU32,
    pub blocked: AtomicU32,
    pub opened: AtomicU32,
    /// A click on the submit button never returns (a host "crash" mid-submit).
    pub hang_submit_click: AtomicBool,
    pub dialogs: Mutex<Vec<(bool, Option<String>)>>,
    /// Application -> its latest tab.
    apps: Mutex<HashMap<String, TabId>>,
}

pub fn field(
    r: &str,
    name: &str,
    label: &str,
    kind: FieldKind,
    required: bool,
    options: &[&str],
) -> FormField {
    FormField {
        field_ref: r.into(),
        label: label.into(),
        name: name.into(),
        kind,
        required,
        options: options.iter().map(|s| s.to_string()).collect(),
        value: String::new(),
        label_differs: false,
    }
}

/// A Greenhouse-shaped form whose field names are the API names.
pub fn greenhouse_like() -> FormOutline {
    FormOutline {
        url: String::new(),
        title: "Apply".into(),
        fields: vec![
            field("f1", "first_name", "First Name", FieldKind::Text, true, &[]),
            field("f2", "last_name", "Last Name", FieldKind::Text, true, &[]),
            field("f3", "email", "Email", FieldKind::Text, true, &[]),
            field("f4", "resume", "Resume/CV", FieldKind::File, true, &[]),
            field("b1", "", "Submit Application", FieldKind::Other, false, &[]),
        ],
    }
}

impl MultiFake {
    pub fn new(default_form: FormOutline) -> Arc<MultiFake> {
        Arc::new(MultiFake {
            forms: Mutex::new(HashMap::new()),
            default_form: Mutex::new(default_form),
            tabs: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            subs: Mutex::new(Vec::new()),
            posts: AtomicU32::new(0),
            blocked: AtomicU32::new(0),
            opened: AtomicU32::new(0),
            hang_submit_click: AtomicBool::new(false),
            dialogs: Mutex::new(Vec::new()),
            apps: Mutex::new(HashMap::new()),
        })
    }

    fn emit(&self, e: BrowserEvent) {
        self.subs
            .lock()
            .unwrap()
            .retain(|s| s.unbounded_send(e.clone()).is_ok());
    }

    pub fn tab_form(&self, tab: &TabId) -> Option<FormOutline> {
        self.tabs.lock().unwrap().get(tab).map(|t| t.form.clone())
    }

    pub fn open_tabs(&self) -> usize {
        self.tabs.lock().unwrap().len()
    }

    /// The page opens a JavaScript dialog.
    pub fn dialog(&self, tab: &TabId, message: &str) {
        self.emit(BrowserEvent::Dialog {
            tab: tab.clone(),
            message: message.into(),
        });
    }

    fn with_tab<R>(&self, tab: &TabId, f: impl FnOnce(&mut FakeTab) -> R) -> nv_browser::Result<R> {
        self.tabs
            .lock()
            .unwrap()
            .get_mut(tab)
            .map(f)
            .ok_or(nv_browser::BrowserError::NoSuchTab)
    }
}

impl Browser for MultiFake {
    fn open<'a>(
        &'a self,
        application_id: &'a str,
        url: &'a str,
    ) -> BoxFuture<'a, nv_browser::Result<TabId>> {
        let tab = TabId(format!("tab-{}", self.next.fetch_add(1, Ordering::SeqCst)));
        self.apps
            .lock()
            .unwrap()
            .insert(application_id.to_string(), tab.clone());
        let mut form = self
            .forms
            .lock()
            .unwrap()
            .get(url)
            .cloned()
            .unwrap_or_else(|| self.default_form.lock().unwrap().clone());
        form.url = url.to_string();
        self.tabs
            .lock()
            .unwrap()
            .insert(tab.clone(), FakeTab { form, allowance: 0 });
        self.opened.fetch_add(1, Ordering::SeqCst);
        self.emit(BrowserEvent::Navigated {
            tab: tab.clone(),
            url: url.to_string(),
        });
        Box::pin(async move { Ok(tab) })
    }

    fn read_form<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<FormOutline>> {
        let r = self.with_tab(tab, |t| t.form.clone());
        Box::pin(async move { r })
    }

    fn fill_known<'a>(
        &'a self,
        tab: &'a TabId,
        _portal: Portal,
        values: Vec<FillValue>,
    ) -> BoxFuture<'a, nv_browser::Result<FillReport>> {
        let r = self.with_tab(tab, |t| {
            let mut report = FillReport::default();
            for v in values {
                match t
                    .form
                    .fields
                    .iter_mut()
                    .find(|f| f.name == v.name && f.kind != FieldKind::Other)
                {
                    Some(f) => {
                        f.value = v.value.clone();
                        report.set.push(v.name.clone());
                        report.verified.push(v.name);
                    }
                    None => report.missing.push(v.name),
                }
            }
            report
        });
        Box::pin(async move { r })
    }

    fn set_field<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        let r = self
            .with_tab(tab, |t| {
                match t.form.fields.iter_mut().find(|f| f.field_ref == field_ref) {
                    Some(f) => {
                        f.value = value.to_string();
                        Ok(())
                    }
                    None => Err(nv_browser::BrowserError::NoSuchField(field_ref.into())),
                }
            })
            .and_then(|x| x);
        Box::pin(async move { r })
    }

    fn upload<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        file: nv_browser::PreparedFile,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        let name = file.file_name();
        let exists = file.path().is_file();
        let r = self
            .with_tab(tab, |t| {
                match t
                    .form
                    .fields
                    .iter_mut()
                    .find(|f| f.field_ref == field_ref && f.kind == FieldKind::File)
                {
                    Some(f) if exists => {
                        f.value = name;
                        Ok(())
                    }
                    _ => Err(nv_browser::BrowserError::NoSuchField(field_ref.into())),
                }
            })
            .and_then(|x| x);
        Box::pin(async move { r })
    }

    fn click<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        let is_submit = self
            .with_tab(tab, |t| {
                t.form.fields.iter().any(|f| {
                    f.field_ref == field_ref
                        && f.kind == FieldKind::Other
                        && f.label.to_lowercase().contains("submit")
                })
            })
            .unwrap_or(false);
        if is_submit && self.hang_submit_click.load(Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        if is_submit {
            let passed = self
                .with_tab(tab, |t| {
                    let ok = t.allowance > 0;
                    if ok {
                        t.allowance = 0;
                        t.form.url = format!("{}/confirmation", t.form.url.trim_end_matches('/'));
                        t.form.title = "Application received".into();
                        t.form.fields.clear();
                    }
                    ok
                })
                .unwrap_or(false);
            let url = self
                .with_tab(tab, |t| t.form.url.clone())
                .unwrap_or_default();
            if passed {
                self.posts.fetch_add(1, Ordering::SeqCst);
                self.emit(BrowserEvent::SubmitAllowed {
                    tab: tab.clone(),
                    url: url.clone(),
                });
                self.emit(BrowserEvent::Navigated {
                    tab: tab.clone(),
                    url,
                });
            } else {
                self.blocked.fetch_add(1, Ordering::SeqCst);
                self.emit(BrowserEvent::SubmitBlocked {
                    tab: tab.clone(),
                    url,
                });
            }
        }
        Box::pin(async { Ok(()) })
    }

    fn allow_submit<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        let r = self.with_tab(tab, |t| t.allowance = 1);
        Box::pin(async move { r })
    }

    fn start_screencast<'a>(
        &'a self,
        _tab: &'a TabId,
        _w: u32,
        _h: u32,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn stop_screencast<'a>(&'a self, _tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn input<'a>(
        &'a self,
        _tab: &'a TabId,
        _input: PageInput,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn handle_dialog<'a>(
        &'a self,
        _tab: &'a TabId,
        accept: bool,
        prompt_text: Option<String>,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.dialogs.lock().unwrap().push((accept, prompt_text));
        Box::pin(async { Ok(()) })
    }

    fn close<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.apps.lock().unwrap().retain(|_, t| t != tab);
        let had = self.tabs.lock().unwrap().remove(tab).is_some();
        if had {
            self.emit(BrowserEvent::TabClosed { tab: tab.clone() });
        }
        Box::pin(async move {
            if had {
                Ok(())
            } else {
                Err(nv_browser::BrowserError::NoSuchTab)
            }
        })
    }

    fn subscribe(&self) -> mpsc::UnboundedReceiver<BrowserEvent> {
        let (tx, rx) = mpsc::unbounded();
        self.subs.lock().unwrap().push(tx);
        rx
    }

    /// The tab's URL and title (a confirmation after an allowed submit); no headings or text.
    fn page_text<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<PageText>> {
        let r = self.with_tab(tab, |t| PageText {
            url: t.form.url.clone(),
            title: t.form.title.clone(),
            ..PageText::default()
        });
        Box::pin(async move { r })
    }

    fn tab_for(&self, application_id: &str) -> Option<TabId> {
        self.apps.lock().unwrap().get(application_id).cloned()
    }
}

// ---------------------------------------------------------------- hosts

/// Fast ticks and short submit timeouts; no scheduled feed sweep.
pub fn quick() -> Tuning {
    Tuning {
        queue_tick: Duration::from_millis(150),
        submit_signal_timeout: Duration::from_secs(15),
        confirm_timeout: Duration::from_secs(15),
        user_submit_timeout: Duration::from_secs(15),
        feed_interval: Duration::ZERO,
        feed_stale: Duration::from_secs(3600),
        status_refresh: Duration::from_secs(3600),
        max_parked: 5,
    }
}

/// Test settings: the demo's, without pacing, gap fill or a budget unless a test sets them.
pub fn test_settings() -> Settings {
    let mut s = nv_core::demo::workspace().settings;
    s.pacing = nv_core::Pacing {
        per_employer_per_day: 0,
        per_day: 0,
        min_gap_secs: 0,
        per_tenant_per_day: 0,
        gated_min_gap_secs: 0,
    };
    s.gap_fill = nv_core::GapFill::Off;
    s.usage_budget_tokens = None;
    s
}

/// Write the fictional demo bank (identity, profile, notes, bank, skills, answer library) and
/// `settings` into a fresh database in `dir`. No postings, applications or versions.
pub fn seed(dir: &Path, settings: &Settings) {
    let ws = nv_core::demo::workspace();
    let mut store = nv_store::Store::open(&dir.join(nv_store::DB_FILE)).unwrap();
    store
        .transaction(|s| {
            let now = ws.now;
            s.set_settings(settings, now)?;
            s.set_identity(&ws.view.identity, now)?;
            s.set_profile(&ws.view.profile, now)?;
            s.set_voice(&ws.view.voice, now)?;
            for n in &ws.view.notes {
                s.upsert_note(n, now)?;
            }
            s.set_bank(&ws.view.bank)?;
            for sk in &ws.view.skills {
                s.upsert_skill(sk)?;
            }
            for a in &ws.view.library {
                s.upsert_answer(a)?;
            }
            Ok(())
        })
        .unwrap();
}

/// A demo posting by board, pointed at `apply_url`, with these form questions.
pub fn demo_posting(
    board: &str,
    apply_url: &str,
    questions: Vec<nv_core::FormQuestion>,
) -> Posting {
    let ws = nv_core::demo::workspace();
    let mut p = ws
        .postings
        .into_iter()
        .find(|p| p.key.board == board)
        .unwrap();
    // The board's own link shape, so a pasted link resolves to the posting's key.
    p.url = match p.key.portal {
        Portal::Greenhouse => format!(
            "https://boards.greenhouse.io/{}/jobs/{}",
            p.key.board, p.key.id
        ),
        Portal::Lever => format!("https://jobs.lever.co/{}/{}", p.key.board, p.key.id),
        Portal::Ashby => format!("https://jobs.ashbyhq.com/{}/{}", p.key.board, p.key.id),
        _ => p.url,
    };
    assert_eq!(
        nv_core::posting_key(&p.url).as_ref(),
        Some(&p.key),
        "{}",
        p.url
    );
    p.apply_url = apply_url.to_string();
    p.questions_known = !questions.is_empty();
    p.questions = questions;
    p
}

pub fn q(
    id: &str,
    label: &str,
    required: bool,
    kind: nv_core::FormQuestionType,
    options: &[&str],
) -> nv_core::FormQuestion {
    nv_core::FormQuestion {
        id: id.into(),
        label: label.into(),
        required,
        kind,
        options: options.iter().map(|s| s.to_string()).collect(),
    }
}

pub struct TestHost {
    pub host: RunningHost,
    pub client: Client,
    pub events: EventStream,
}

pub async fn start_host(dir: &Path, inject: Inject) -> TestHost {
    let host = start_with(
        HostConfig {
            data_dir: Some(dir.to_path_buf()),
            demo: false,
            port: 0,
            ..HostConfig::default()
        },
        inject,
    )
    .await
    .unwrap();
    // A test host reaches nothing outside the process (no board API, no `claude`, no icons).
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    let (client, events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();
    TestHost {
        host,
        client,
        events,
    }
}

/// Inject a browser, a feed, an agent, the quick tuning and a signed-in Claude Code.
pub fn inject(
    browser: BrowserChoice,
    feed: Arc<dyn nv_feed::Feed>,
    agent: Arc<dyn Agent>,
) -> Inject {
    Inject {
        feed: Some(feed),
        agent: Some(agent),
        browser: Some(browser),
        renderer: None,
        claude: Some(Inject::signed_in_claude()),
        tuning: Some(quick()),
    }
}

impl TestHost {
    pub fn app(&self, id: &str) -> Application {
        self.host
            .ctx
            .store()
            .unwrap()
            .application(id)
            .unwrap()
            .unwrap()
    }

    /// Poll the stored application until `pred` holds.
    pub async fn wait_app(
        &self,
        id: &str,
        what: &str,
        pred: impl Fn(&Application) -> bool,
    ) -> Application {
        let start = std::time::Instant::now();
        loop {
            let a = self.app(id);
            if pred(&a) {
                return a;
            }
            if start.elapsed() > WAIT {
                let log: Vec<String> = a
                    .log
                    .iter()
                    .map(|l| format!("{}: {}", l.op, l.summary))
                    .collect();
                panic!(
                    "timed out waiting for {what}; app is {:?}/{:?} needs {:?}\n{}",
                    a.status,
                    a.stage,
                    a.needs.iter().map(|n| n.kind).collect::<Vec<_>>(),
                    log.join("\n")
                );
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }

    /// Stop the host and wait until nothing holds its context (so the store's file is closed
    /// and the temp folder can be removed on Windows).
    pub async fn shutdown(self) {
        let weak = Arc::downgrade(&self.host.ctx);
        let store = Arc::downgrade(&self.host.ctx.store);
        self.client.close();
        drop(self.events);
        self.host.shutdown().await;
        let start = std::time::Instant::now();
        while weak.strong_count() > 0 || store.strong_count() > 0 {
            if start.elapsed() > Duration::from_secs(10) {
                eprintln!(
                    "WARNING: the host context is still held {} times, the store {} times",
                    weak.strong_count(),
                    store.strong_count()
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// A temp folder whose removal is retried (Windows can hold a just-closed file for a moment).
pub struct TempData(Option<tempfile::TempDir>);

pub fn temp() -> TempData {
    TempData(Some(
        tempfile::Builder::new()
            .prefix("nv-host-core-")
            .tempdir()
            .unwrap(),
    ))
}

impl TempData {
    pub fn path(&self) -> &Path {
        self.0.as_ref().unwrap().path()
    }
}

impl Drop for TempData {
    fn drop(&mut self) {
        let Some(d) = self.0.take() else { return };
        let path = d.path().to_path_buf();
        if d.close().is_ok() {
            return;
        }
        for _ in 0..25 {
            std::thread::sleep(Duration::from_millis(200));
            if std::fs::remove_dir_all(&path).is_ok() || !path.exists() {
                return;
            }
        }
        eprintln!("WARNING: could not remove {}", path.display());
    }
}

/// The application's log as `op: summary` lines.
pub fn log_lines(a: &Application) -> Vec<String> {
    a.log
        .iter()
        .map(|l| format!("{}: {}", l.op, l.summary))
        .collect()
}

// ---------------------------------------------------------------- a feed whose boards change

/// Serves whatever postings it holds now.
#[derive(Default)]
pub struct SwapFeed {
    pub postings: Mutex<Vec<Posting>>,
    pub lists: AtomicU32,
}

impl SwapFeed {
    pub fn new(p: Vec<Posting>) -> Arc<SwapFeed> {
        Arc::new(SwapFeed {
            postings: Mutex::new(p),
            lists: AtomicU32::new(0),
        })
    }

    pub fn set(&self, p: Vec<Posting>) {
        *self.postings.lock().unwrap() = p;
    }
}

impl nv_feed::Feed for SwapFeed {
    fn list_board<'a>(
        &'a self,
        board: &'a nv_core::BoardRef,
    ) -> BoxFuture<'a, nv_feed::Result<Vec<Posting>>> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        let found = self
            .postings
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.key.portal == board.portal && p.key.board == board.board)
            .cloned()
            .collect();
        Box::pin(async move { Ok(found) })
    }

    fn fetch_posting<'a>(
        &'a self,
        key: &'a nv_core::PostingKey,
    ) -> BoxFuture<'a, nv_feed::Result<Posting>> {
        let found = self
            .postings
            .lock()
            .unwrap()
            .iter()
            .find(|p| &p.key == key)
            .cloned();
        Box::pin(async move { found.ok_or_else(|| nv_feed::FeedError::NotFound(key.clone())) })
    }
}
