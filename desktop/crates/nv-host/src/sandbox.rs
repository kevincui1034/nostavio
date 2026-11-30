//! Sandbox mode (`nostavio-host --sandbox`): the REAL pipeline against local, fictional replica
//! forms, so the app can be exercised end to end without touching anything real.
//!
//! What is real: the queue and run loop, the store (a fresh database seeded with the fictional
//! demo persona's bank), `nv_render::TypstRenderer`, Chrome (on a profile inside the sandbox's
//! data folder, headed unless `--sandbox-headless`), the submit gate, the host's MCP tools.
//!
//! What stands in:
//!
//! - [`Site`]: a loopback web server inside the host (`127.0.0.1` only) serving the replica forms
//!   from `desktop/fixtures/forms/` (compiled into the binary), a page per posting, and a
//!   confirmation page for every accepted post. Posts are recorded in memory ([`Site::posts`]).
//!   A posting's apply link is its replica with `?posting=<board>`, served with that posting's
//!   job title, company and place in place of the fixture's own invented ones.
//! - The feed: the demo postings for four boards, each pointing at one replica (Greenhouse
//!   classic, Greenhouse React, Lever, and a generic form on an Ashby board), all on the site.
//! - [`SandboxAgent`]: a scripted stand-in for Claude Code (no Claude usage at all). For the
//!   browser task it works through the host's real MCP tools over loopback HTTP, the way Claude
//!   Code does: `answer_lookup`, then `page_read` and `field_set`, and `ask_user` when there is no
//!   saved answer. Text tasks get empty answers (so the user is asked, and no gap bullet is
//!   written).
//!
//! Round 6 (debug builds only): `--sandbox-fill-agent codex` ([`SandboxOptions::fill_agent`])
//! hands the form fields the rules cannot place to the REAL Codex CLI (its task mode, the
//! host's real tools), with every other use on the stand-in; the start line says
//! `sandbox_fill_agent=codex`. That agent reaches its own model API; nothing else changes.
//!
//! Debug builds only: `--sandbox-agent claude|codex` ([`SandboxOptions::agent`]) hands EVERY
//! AI use (gap bullets, written answers, the form fields the rules cannot place) to the REAL
//! agent CLI, launched as outside the sandbox: Claude Code through `LazyClaude` and its
//! runner (`RunSpec::for_task`'s lockdown, the per-run `--mcp-config`, `Settings::small_model`,
//! `--json-schema`), Codex through its task mode (the confined launch, the restricted model
//! catalog, the per-run MCP flags, `AutomationSettings::models`, one retry, then the rules).
//! The usage ledger records every call as outside the sandbox. THIS MODE REACHES THE AGENT'S
//! OWN MODEL API AND SPENDS THE SIGNED-IN USER'S PLAN; the start line says
//! `sandbox_agent=claude` (or `codex`). Everything else stays as below: replica forms on
//! loopback, Chrome loopback-only, no board feed, no status upload, chats on the fake CLIs.
//! What differs from a launch outside the sandbox, and only that:
//!
//! - Claude Code is found once at start (`claude --version`, `claude auth status`) and never
//!   probed again in that host (outside, the probe repeats every few minutes); a signed-out
//!   CLI refuses the start.
//! - Claude in Chrome is reported unavailable, so a fill run is always `--no-chrome` with the
//!   host's own tools: `--chrome` would drive the user's own Chrome, outside the loopback-only
//!   one. (Outside, a subscription sign-in with `Claude in Chrome` chosen gets `--chrome`.)
//! - Codex is listed with form filling `ready` without a recorded confinement pass (as with
//!   `--sandbox-fill-agent`), and is the default agent (`AUTOMATION RUNS ON`).
//! - Each call is written down in memory (`AgentsService::sandbox_calls`): task, model, wall
//!   time, the CLI's usage, and the host's verdict on the answer; Codex's stream is kept for it.
//!
//! Without `--sandbox-agent` nothing leaves the machine: no board feed, no status upload, no
//! Claude Code, and Chrome is in loopback-only mode (`LaunchSpec::loopback_only`): `open`
//! refuses any URL but `127.0.0.1`, every other request is failed, and no host name resolves.
//! Pacing gaps are a few seconds.
//!
//! Round 3: the multi-step replicas live under `/wd/` (Workday-like), `/av/` (the vendor
//! careers-site family), `/ic/` (iCIMS-like) and `/shared/` (adversarial: step saves and the
//! final submit share one endpoint). Their routes, steps and endpoints are fixed in
//! `desktop/fixtures/forms/README.md`; today each answers GET with a plain placeholder page
//! ([`replica_placeholder`]) and records posts like any other. Owner D builds them.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::ctx::HostCtx;

use futures::channel::mpsc;
use nv_agent::{
    Agent, AgentError, AgentEvent, FillUnknownFieldsInput, FilledField, McpEndpoint, RunHandle,
    RunSpec, Task,
};
use nv_core::{FormQuestion, FormQuestionType, Posting, Settings, StepUsage};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// `HostConfig::sandbox`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxOptions {
    /// Run Chrome headless (tests). The default shows the window so a person can watch.
    pub headless: bool,
    /// `--sandbox-jobs <n>`: this many synthetic fictional postings in the Jobs catalog besides
    /// the eight replica ones (`nv_core::demo::synthetic`), seeded into a fresh database only
    /// (at most [`MAX_SYNTHETIC_JOBS`]). They are for browsing: their links are on reserved
    /// `.example` domains, so launching one stops at the loopback-only browser.
    pub jobs: u32,
    /// Round 6, DEBUG BUILDS ONLY (`--sandbox-fill-agent codex`): the REAL agent CLI on this PC
    /// fills the form fields the rules cannot place (the `unknownFields` use), through the
    /// host's real tools on the replica forms; everything else stays as the sandbox has it
    /// (replica forms on 127.0.0.1, Chrome loopback-only, the scripted stand-in for every other
    /// use and the fake CLIs for chats, no job board, no real data folder). Only an agent with
    /// a form launch (Codex CLI). A release build refuses it.
    pub fill_agent: Option<nv_core::AgentKind>,
    /// DEBUG BUILDS ONLY (`--sandbox-agent claude|codex`): the REAL agent CLI on this PC runs
    /// EVERY AI use of the sandbox's applications, launched exactly as outside the sandbox (see
    /// the module docs for the few differences). It reaches that agent's own model API and
    /// spends the signed-in user's plan. Cannot be combined with `fill_agent`. A release build
    /// refuses it.
    pub agent: Option<nv_core::AgentKind>,
    /// Tests only, with `agent`: run this program as that agent instead of looking for the
    /// installed one (the suites' fake CLIs; Codex is detected in this program's folder, so it
    /// must be named `codex.exe`). `None`: the installed agent, found as outside the sandbox.
    pub agent_program: Option<PathBuf>,
}

/// The most `--sandbox-jobs` seeds.
pub const MAX_SYNTHETIC_JOBS: u32 = 20_000;

/// The synthetic postings' description size (a few KB, like a real posting).
const SYNTHETIC_DESC_BYTES: usize = 2_048;

/// The synthetic postings' generator seed (one sandbox catalog is always the same).
const SYNTHETIC_SEED: u64 = 0x5eed_6500;

/// kv marker: this database belongs to a sandbox (a sandbox host refuses any other).
pub const SANDBOX_KV: &str = "sandbox";

/// The replica forms, compiled in.
pub const FORMS: &[(&str, &str)] = &[
    (
        "greenhouse-classic.html",
        include_str!("../../../fixtures/forms/greenhouse-classic.html"),
    ),
    (
        "greenhouse-react.html",
        include_str!("../../../fixtures/forms/greenhouse-react.html"),
    ),
    (
        "lever.html",
        include_str!("../../../fixtures/forms/lever.html"),
    ),
    (
        "generic.html",
        include_str!("../../../fixtures/forms/generic.html"),
    ),
    (
        "generic-frame.html",
        include_str!("../../../fixtures/forms/generic-frame.html"),
    ),
];

/// The largest request body the site keeps (bigger posts are recorded truncated).
const MAX_BODY: usize = 16 << 20;

/// One request the site accepted that was not a GET.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitePost {
    pub method: String,
    pub path: String,
    pub content_type: String,
    pub body: Vec<u8>,
    /// The confirmation number the site answered with (`NV-2xxxx`); empty for a post that is
    /// not a submission (a wizard's step save, upload or sign-in).
    pub confirmation: String,
    /// The replica took this post as the application's submission (every post to a round-2
    /// single-page replica; only the final submit of a round-3 wizard).
    pub submit: bool,
    /// What the post was, as the replica saw it.
    pub kind: PostKind,
}

/// What a post to a replica was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PostKind {
    /// The application's submission.
    Submit,
    /// A wizard step's save.
    StepSave,
    /// A résumé upload.
    Upload,
    /// The résumé parse that pre-fills the next step.
    Parse,
    /// A sign-in form (it carries a password the user typed).
    SignIn,
    /// Creating an account (it carries a password the user typed).
    Register,
    /// Anything else (a talent-network opt-in, a withdrawal, an unknown route).
    Other,
}

struct SiteState {
    posts: Vec<SitePost>,
    /// Round 7 test hook ([`Site::set_unlabelled_field`]): the Lever replica shows one more
    /// required text field, with no label.
    unlabelled: bool,
    /// board -> its posting page.
    pages: HashMap<String, String>,
    /// board -> the job a replica served with `?posting=<board>` shows.
    jobs: HashMap<String, Job>,
    /// Round 3: the wizard replicas' server side, per family and tenant.
    tenants: HashMap<(Family, String), Tenant>,
    /// Round 3: the job each wizard replica shows, per family and tenant.
    wjobs: HashMap<(Family, String), WizJob>,
}

/// What a replica shows for one posting: its title, company and place (the fixtures' own
/// invented names are replaced by these).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    role: String,
    company: String,
    location: String,
}

/// The loopback site.
pub struct Site {
    pub addr: SocketAddr,
    state: Arc<Mutex<SiteState>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Site {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Tests only ([`Site::reuse_for_next_start`]): the address and state the next [`Site::start`]
/// in this process serves instead of a new site.
static REUSE: std::sync::Mutex<Option<(SocketAddr, Arc<Mutex<SiteState>>)>> =
    std::sync::Mutex::new(None);

impl Site {
    /// Tests only (round 3 crash tests): the next [`Site::start`] in this process serves this
    /// site's address and state (its sessions, drafts and post log), so a host restarted on the
    /// same data folder talks to the same replica site. The caller keeps this `Site` alive (it
    /// owns the listener) for as long as the restarted host runs.
    pub fn reuse_for_next_start(&self) {
        if let Ok(mut r) = REUSE.lock() {
            *r = Some((self.addr, self.state.clone()));
        }
    }

    /// Bind `127.0.0.1:0` and serve.
    pub async fn start() -> std::io::Result<Site> {
        let reused = REUSE.lock().ok().and_then(|mut r| r.take());
        if let Some((addr, state)) = reused {
            return Ok(Site {
                addr,
                state,
                task: tokio::spawn(async {}),
            });
        }
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let addr = listener.local_addr()?;
        let state = Arc::new(Mutex::new(SiteState {
            posts: Vec::new(),
            unlabelled: false,
            pages: HashMap::new(),
            jobs: HashMap::new(),
            tenants: HashMap::new(),
            wjobs: HashMap::new(),
        }));
        let s = state.clone();
        let task = tokio::spawn(async move {
            while let Ok((sock, peer)) = listener.accept().await {
                if !peer.ip().is_loopback() {
                    continue;
                }
                let s = s.clone();
                tokio::spawn(async move {
                    if let Err(e) = serve(sock, s).await {
                        tracing::debug!("sandbox site: {}", e.kind());
                    }
                });
            }
        });
        Ok(Site { addr, state, task })
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    /// Every post the site accepted, oldest first.
    /// Round 7 test hook: the Lever replica shows one more required text field that has no
    /// label at all (`cards[...][field2]`), so code cannot turn it into a question.
    pub fn set_unlabelled_field(&self, on: bool) {
        if let Ok(mut s) = self.state.lock() {
            s.unlabelled = on;
        }
    }

    pub fn posts(&self) -> Vec<SitePost> {
        self.state
            .lock()
            .map(|s| s.posts.clone())
            .unwrap_or_default()
    }

    fn set_page(&self, board: &str, html: String, job: Job) {
        if let Ok(mut s) = self.state.lock() {
            s.pages.insert(board.to_string(), html);
            s.jobs.insert(board.to_string(), job);
        }
    }

    // ---- Round 3 test hooks for the wizard replicas (`fixtures/forms/README.md`).

    /// Sign the tenant's one user in, server side, without any form (and without the app ever
    /// typing a password). The account's email is the demo persona's.
    pub fn sign_in(&self, family: Family, tenant: &str) {
        self.with_tenant(family, tenant, |t| {
            t.session = ReplicaSession::SignedIn;
            t.email = DEMO_EMAIL.into();
        });
    }

    /// Expire the tenant's session: the next request that needs it answers `401` (JSON) or
    /// sends a page to the sign-in gate; it stays so until the user signs in again.
    pub fn expire_session(&self, family: Family, tenant: &str) {
        self.with_tenant(family, tenant, |t| {
            if t.session == ReplicaSession::SignedIn {
                t.session = ReplicaSession::Expired;
            }
        });
    }

    /// An application for `req` (the requisition the site shows) already exists: it is in the
    /// applications list and the candidate home as `Submitted` before anything is sent.
    pub fn seed_applied(&self, family: Family, tenant: &str, req: &str) {
        let title = self
            .state
            .lock()
            .ok()
            .and_then(|s| s.wjobs.get(&(family, tenant.to_string())).cloned())
            .filter(|j| j.req == req)
            .map(|j| j.role)
            .unwrap_or_else(|| "Earlier application".into());
        self.with_tenant(family, tenant, |t| {
            t.applied.insert(
                0,
                AppliedRec {
                    req: req.into(),
                    title,
                    status: "Submitted".into(),
                    date: today(),
                    number: String::new(),
                },
            );
        });
    }

    /// Whether the tenant's session is signed in now.
    pub fn signed_in(&self, family: Family, tenant: &str) -> bool {
        self.state.lock().is_ok_and(|s| {
            s.tenants
                .get(&(family, tenant.to_string()))
                .is_some_and(|t| t.session == ReplicaSession::SignedIn)
        })
    }

    /// The step the tenant's saved draft for job `id` is on (`None`: no draft).
    pub fn draft_step(&self, family: Family, tenant: &str, id: &str) -> Option<u8> {
        let s = self.state.lock().ok()?;
        s.tenants
            .get(&(family, tenant.to_string()))?
            .drafts
            .get(id)
            .map(|d| d.step)
    }

    /// Every post one replica family received, oldest first.
    pub fn posts_for(&self, family: Family) -> Vec<SitePost> {
        let prefix = format!("/{}/", family.prefix());
        self.posts()
            .into_iter()
            .filter(|p| p.path.starts_with(&prefix))
            .collect()
    }

    /// What one replica family received, by kind.
    pub fn counts(&self, family: Family) -> ReplicaCounts {
        let mut c = ReplicaCounts::default();
        for p in self.posts_for(family) {
            c.posts += 1;
            match p.kind {
                PostKind::Submit => c.submits += 1,
                PostKind::StepSave => c.step_saves += 1,
                PostKind::Upload => c.uploads += 1,
                PostKind::Parse => c.parses += 1,
                PostKind::SignIn | PostKind::Register => c.sign_ins += 1,
                PostKind::Other => c.other += 1,
            }
        }
        c
    }

    /// The full URL of a wizard replica's sandbox posting page, apply link or applications list.
    pub fn wizard_url(&self, family: Family, page: WizardPage) -> String {
        let p = WizardPosting::of(family);
        self.url(&match page {
            WizardPage::Posting => p.posting_path(),
            WizardPage::Apply => p.apply_path(),
            WizardPage::Applications => p.applications_path(),
        })
    }

    fn with_tenant(&self, family: Family, tenant: &str, f: impl FnOnce(&mut Tenant)) {
        if let Ok(mut s) = self.state.lock() {
            f(s.tenant(family, tenant));
        }
    }

    fn set_wizard_job(&self, family: Family, tenant: &str, job: WizJob) {
        if let Ok(mut s) = self.state.lock() {
            s.wjobs.insert((family, tenant.to_string()), job);
        }
    }
}

/// What one replica family received ([`Site::counts`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReplicaCounts {
    pub posts: usize,
    pub step_saves: usize,
    pub uploads: usize,
    pub parses: usize,
    pub submits: usize,
    /// Sign-in and registration posts (typed by the user).
    pub sign_ins: usize,
    pub other: usize,
}

/// A page of a wizard replica's sandbox posting ([`Site::wizard_url`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardPage {
    Posting,
    Apply,
    Applications,
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Text for a single-quoted JavaScript string inside a `<script>` element.
fn js_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace('<', "\\x3c")
        .replace('\n', " ")
}

/// The fixture's own invented title, company and place, and what replaces each for `job`.
fn job_text(form: &str, job: &Job) -> Vec<(&'static str, String)> {
    let (r, c, l) = (
        html_escape(&job.role),
        html_escape(&job.company),
        html_escape(&job.location),
    );
    match form {
        "greenhouse-classic.html" => vec![
            (
                "<title>Job Application for Senior Platform Engineer at Fernway Labs</title>",
                format!("<title>Job Application for {r} at {c}</title>"),
            ),
            (
                "<h1 class=\"app-title\">Senior Platform Engineer</h1>",
                format!("<h1 class=\"app-title\">{r}</h1>"),
            ),
            (
                "<div class=\"company-name\">at Fernway Labs</div>",
                format!("<div class=\"company-name\">at {c}</div>"),
            ),
            (
                "Why are you interested in Fernway Labs?",
                format!("Why are you interested in {c}?"),
            ),
        ],
        "greenhouse-react.html" => vec![
            (
                "<title>Halden Systems - Backend Engineer</title>",
                format!("<title>{c} - {r}</title>"),
            ),
            (
                "text: 'Backend Engineer' }",
                format!("text: '{}' }}", js_escape(&job.role)),
            ),
            (
                "text: 'Berlin or remote (EU)' }",
                format!(
                    "text: '{}' }}",
                    js_escape(&format!("{} \u{00b7} {}", job.company, job.location))
                ),
            ),
        ],
        "lever.html" => vec![
            (
                "<title>Quillmark - Site Reliability Engineer</title>",
                format!("<title>{c} - {r}</title>"),
            ),
            (
                "<h2>Site Reliability Engineer</h2>",
                format!("<h2>{r}</h2>"),
            ),
            (
                "<div class=\"posting-categories\">Toronto \u{00b7} Engineering \u{00b7} Full-time</div>",
                format!(
                    "<div class=\"posting-categories\">{c} \u{00b7} {l} \u{00b7} Full-time</div>"
                ),
            ),
            (
                "future roles at Quillmark.",
                format!("future roles at {c}."),
            ),
        ],
        "generic.html" => vec![
            (
                "<title>Careers at Ostrander &amp; Pike - Data Engineer</title>",
                format!("<title>Careers at {c} - {r}</title>"),
            ),
            ("<h1>Data Engineer</h1>", format!("<h1>{r}</h1>")),
            (
                "<p>Ostrander &amp; Pike \u{00b7} Lisbon</p>",
                format!("<p>{c} \u{00b7} {l}</p>"),
            ),
            (
                "I agree that Ostrander &amp; Pike may store",
                format!("I agree that {c} may store"),
            ),
        ],
        _ => Vec::new(),
    }
}

/// A replica as served for one posting: its title, company and place are the posting's.
fn personalize(form: &str, html: &str, job: &Job) -> String {
    job_text(form, job)
        .into_iter()
        .fold(html.to_string(), |page, (from, to)| page.replace(from, &to))
}

/// `posting=<board>` from a query string.
fn posting_param(path: &str) -> Option<&str> {
    let query = path.split_once('?')?.1;
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix("posting="))
        .filter(|b| !b.is_empty())
}

/// The round-3 replica families and their route prefixes (`fixtures/forms/README.md`).
pub const WIZARD_REPLICAS: &[(&str, &str)] = &[
    ("/wd/", "Workday-like wizard"),
    ("/av/", "Careers-site-like flow"),
    ("/ic/", "iCIMS-like flow"),
    ("/shared/", "Shared-endpoint wizard (adversarial)"),
];

/// The plain page a round-3 replica answers for a route it does not have (a 404): its family
/// and path, no form. `None` for paths outside those prefixes.
pub fn replica_placeholder(rel: &str) -> Option<String> {
    let (_, name) = WIZARD_REPLICAS
        .iter()
        .find(|(prefix, _)| rel.starts_with(prefix))?;
    Some(format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{name}</title></head>\
         <body><h1>{name}</h1><p>No such page in this replica: {}</p>\
         <p>This is the Nostavio sandbox: nothing is sent anywhere.</p></body></html>",
        html_escape(rel)
    ))
}

fn confirmation_page(number: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Received</title></head>\
         <body><h1>Application received</h1><p>Thank you for applying. Your application number: {number}.</p>\
         <p>This is the Nostavio sandbox: nothing was sent anywhere.</p></body></html>"
    )
}

fn index_page(state: &SiteState) -> String {
    let mut boards: Vec<&String> = state.pages.keys().collect();
    boards.sort();
    let mut items: String = boards
        .iter()
        .map(|b| format!("<li><a href=\"/postings/{0}\">{0}</a></li>", html_escape(b)))
        .collect();
    for p in &WIZARD_POSTINGS {
        items.push_str(&format!(
            "<li><a href=\"{}\">{} ({})</a></li>",
            html_escape(&p.posting_path()),
            html_escape(p.tenant),
            p.family.name()
        ));
    }
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Nostavio sandbox</title></head>\
         <body><h1>Nostavio sandbox</h1><p>Fictional postings on local replica forms. {} posts received.</p><ul>{items}</ul></body></html>",
        state.posts.len()
    )
}

async fn serve(mut sock: TcpStream, state: Arc<Mutex<SiteState>>) -> std::io::Result<()> {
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
        if buf.len() > 64 << 10 {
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
    while body.len() < content_length.min(MAX_BODY) {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(MAX_BODY);
    let rel = path.split('?').next().unwrap_or("").to_string();
    // Round 3: the wizard replicas have their own server side.
    if let Some(family) = Family::of_path(&rel) {
        let query = path
            .split_once('?')
            .map(|(_, q)| form_pairs(q.as_bytes()))
            .unwrap_or_default();
        let req = Req {
            method: method.clone(),
            rel,
            query,
            content_type,
            body,
        };
        let resp = handle_wizard(&state, family, req);
        return write_resp(&mut sock, &method, resp).await;
    }
    let (status, ctype, bytes): (&str, &str, Vec<u8>) = if method == "GET" || method == "HEAD" {
        let html = "text/html; charset=utf-8";
        if rel == "/" {
            let page = state.lock().map(|s| index_page(&s)).unwrap_or_default();
            ("200 OK", html, page.into_bytes())
        } else if let Some(name) = rel.strip_prefix("/forms/") {
            match FORMS.iter().find(|(n, _)| *n == name) {
                Some((_, text)) => {
                    // `?posting=<board>`: the replica shows that posting's job and company.
                    let job = posting_param(&path)
                        .and_then(|b| state.lock().ok().and_then(|s| s.jobs.get(b).cloned()));
                    let page = match job {
                        Some(job) => personalize(name, text, &job),
                        None => text.to_string(),
                    };
                    let unlabelled =
                        name == "lever.html" && state.lock().map(|s| s.unlabelled).unwrap_or(false);
                    let page = if unlabelled {
                        page.replace(
                            "<div class=\"application-question\">\n      <label>\n        <div class=\"application-label\">Additional information</div>",
                            "<div class=\"application-question\"><input type=\"text\" name=\"cards[8d2c4b1a-77e0-4c59-b0a2-5f6e9a3d2b10][field2]\" required></div>\n    <div class=\"application-question\">\n      <label>\n        <div class=\"application-label\">Additional information</div>",
                        )
                    } else {
                        page
                    };
                    ("200 OK", html, page.into_bytes())
                }
                None => ("404 Not Found", "text/plain", b"not found".to_vec()),
            }
        } else if let Some(board) = rel.strip_prefix("/postings/") {
            match state.lock().ok().and_then(|s| s.pages.get(board).cloned()) {
                Some(page) => ("200 OK", html, page.into_bytes()),
                None => ("404 Not Found", "text/plain", b"not found".to_vec()),
            }
        } else {
            ("404 Not Found", "text/plain", b"not found".to_vec())
        }
    } else if method == "OPTIONS" {
        ("204 No Content", "text/plain", Vec::new())
    } else {
        let number = match state.lock() {
            Ok(mut s) => {
                let number = format!("NV-{}", 20_001 + s.posts.len());
                tracing::info!(path = %rel, bytes = body.len(), "sandbox site: a post arrived");
                s.posts.push(SitePost {
                    method: method.clone(),
                    path: rel.clone(),
                    content_type,
                    body,
                    confirmation: number.clone(),
                    // A round-2 replica is one page: its post is the submission.
                    submit: true,
                    kind: PostKind::Submit,
                });
                number
            }
            Err(_) => "NV-0".into(),
        };
        (
            "200 OK",
            "text/html; charset=utf-8",
            confirmation_page(&number).into_bytes(),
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

/// Which replica a sandbox posting uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replica {
    GreenhouseClassic,
    GreenhouseReact,
    Lever,
    Generic,
}

impl Replica {
    pub const ALL: [Replica; 4] = [
        Replica::GreenhouseClassic,
        Replica::GreenhouseReact,
        Replica::Lever,
        Replica::Generic,
    ];

    /// The demo board whose posting points at this replica.
    pub fn board(self) -> &'static str {
        match self {
            Replica::GreenhouseClassic => "fernway",
            Replica::GreenhouseReact => "northcove",
            Replica::Lever => "halden",
            Replica::Generic => "loomstack",
        }
    }

    pub fn form(self) -> &'static str {
        match self {
            Replica::GreenhouseClassic => "greenhouse-classic.html",
            Replica::GreenhouseReact => "greenhouse-react.html",
            Replica::Lever => "lever.html",
            Replica::Generic => "generic.html",
        }
    }
}

fn q(
    id: &str,
    label: &str,
    required: bool,
    kind: FormQuestionType,
    options: &[&str],
) -> FormQuestion {
    FormQuestion {
        id: id.into(),
        label: label.into(),
        required,
        kind,
        options: options.iter().map(|s| s.to_string()).collect(),
    }
}

/// The questions the Greenhouse API would publish for the classic replica, served for a
/// posting at `company` (the replica's own question names the same company).
fn classic_questions(company: &str) -> Vec<FormQuestion> {
    use FormQuestionType as T;
    vec![
        q("first_name", "First Name", true, T::Text, &[]),
        q("last_name", "Last Name", true, T::Text, &[]),
        q("email", "Email", true, T::Text, &[]),
        q("phone", "Phone", false, T::Text, &[]),
        q("resume", "Resume/CV", true, T::File, &[]),
        q("cover_letter", "Cover Letter", false, T::File, &[]),
        q("question_4001", "LinkedIn Profile", false, T::Text, &[]),
        q(
            "question_4002",
            "Are you legally authorized to work in the country where this role is based?",
            true,
            T::Select,
            &["Yes", "No"],
        ),
        q(
            "question_4003",
            &format!("Why are you interested in {company}?"),
            false,
            T::Longtext,
            &[],
        ),
    ]
}

/// The four fictional postings, each on its replica at `site`. Their `url` is the site's own
/// posting page (never a real board).
pub fn postings(site: &Site) -> Vec<Posting> {
    let ws = nv_core::demo::workspace();
    let mut out = Vec::new();
    for r in Replica::ALL {
        let Some(mut p) = ws
            .postings
            .iter()
            .find(|p| p.key.board == r.board())
            .cloned()
        else {
            continue;
        };
        p.url = site.url(&format!("/postings/{}", r.board()));
        // The replica shows this posting's job and company (see `personalize`).
        p.apply_url = site.url(&format!("/forms/{}?posting={}", r.form(), r.board()));
        p.questions = if r == Replica::GreenhouseClassic {
            classic_questions(&p.company)
        } else {
            Vec::new()
        };
        // Complete as stored: the run loop never asks a feed for more.
        p.questions_known = true;
        site.set_page(
            r.board(),
            format!(
                "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{role} at {company}</title></head>\
                 <body><h1>{role}</h1><p>{company} · {location}</p><p><a href=\"{apply}\">Apply</a></p><pre>{desc}</pre></body></html>",
                role = html_escape(&p.role),
                company = html_escape(&p.company),
                location = html_escape(&p.location),
                apply = html_escape(&p.apply_url),
                desc = html_escape(&p.description),
            ),
            Job {
                role: p.role.clone(),
                company: p.company.clone(),
                location: p.location.clone(),
            },
        );
        out.push(p);
    }
    out.extend(wizard_postings(site));
    out
}

/// The four round-3 postings, one per wizard replica ([`WIZARD_POSTINGS`]): demo postings
/// re-keyed in each family's shape, their pages and apply links on the replica at `site`, the
/// job, company and place shown by the replica.
pub fn wizard_postings(site: &Site) -> Vec<Posting> {
    let ws = nv_core::demo::workspace();
    let mut out = Vec::new();
    for w in &WIZARD_POSTINGS {
        let Some(mut p) = ws
            .postings
            .iter()
            .find(|p| p.key.board == w.demo_board)
            .cloned()
        else {
            continue;
        };
        p.key = w.key();
        p.url = site.url(&w.posting_path());
        p.apply_url = site.url(&w.apply_path());
        p.requisition_id = w.req.into();
        // The questions are behind the account gate: not known until the wizard is read.
        p.questions = Vec::new();
        p.questions_known = false;
        site.set_wizard_job(
            w.family,
            w.tenant,
            WizJob {
                role: p.role.clone(),
                company: p.company.clone(),
                location: p.location.clone(),
                description: p.description.clone(),
                req: w.req.into(),
                id: w.id.into(),
                slug: w.slug.into(),
            },
        );
        out.push(p);
    }
    out
}

/// The sandbox's settings: the demo's, with short pacing, no gap fill (no AI), no budget, no
/// upload address, and the host's own browser tools.
pub fn settings() -> Settings {
    let mut s = nv_core::demo::workspace().settings;
    s.pacing = nv_core::Pacing {
        per_employer_per_day: 5,
        per_day: 50,
        min_gap_secs: 3,
        per_tenant_per_day: 5,
        gated_min_gap_secs: 3,
    };
    s.gap_fill = nv_core::GapFill::Off;
    s.usage_budget_tokens = None;
    s.status_upload_url = None;
    s.browser_agent = nv_core::BrowserAgent::NostavioTools;
    s
}

/// Seed a fresh database: the demo persona's bank (identity, profile, voice, notes, bank,
/// skills, answer library, the repository sources its skills credit), the sandbox settings and
/// postings, and the sandbox marker. No applications or versions.
pub fn seed(store: &mut nv_store::Store, postings: &[Posting]) -> Result<(), nv_store::StoreError> {
    let ws = nv_core::demo::workspace();
    let settings = settings();
    store.transaction(|s| {
        let now = ws.now;
        s.set_settings(&settings, now)?;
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
        // Round 4: the persona's résumé imports, so the Bank's résumé card lists the file its
        // bullets name (`RESUME · <file>`) instead of `NOT YET`.
        for r in &ws.view.resume_imports {
            s.add_resume_import(r)?;
        }
        // The fictional repositories the persona's skills credit (`SkillSource::Repo`), so
        // Bank -> Sources lists every one of them.
        for r in &ws.repos {
            s.upsert_repo(r)?;
        }
        for p in postings {
            s.upsert_posting(p)?;
        }
        s.kv_set(SANDBOX_KV, "1")?;
        Ok(())
    })
}

/// `--sandbox-jobs`: `n` synthetic fictional postings (at most [`MAX_SYNTHETIC_JOBS`]) into the
/// database, in chunks of one transaction each. The catalog's backfill indexes and ranks them
/// at start like any stored posting (the Jobs page shows `INDEXING` until it is done). Their
/// keys are on boards no feed reads and no replica serves (`{company}-synthetic`), so the
/// sandbox sweep never closes them and they never collide with the eight replica postings.
/// Returns how many were written.
pub fn seed_synthetic(store: &mut nv_store::Store, n: u32) -> Result<u32, nv_store::StoreError> {
    let n = n.min(MAX_SYNTHETIC_JOBS) as usize;
    if n == 0 {
        return Ok(0);
    }
    let now = nv_core::Timestamp::now();
    let all = nv_core::demo::synthetic::postings(n, SYNTHETIC_SEED, now, SYNTHETIC_DESC_BYTES);
    for chunk in all.chunks(500) {
        store.transaction(|s| {
            for p in chunk {
                s.upsert_posting(p)?;
            }
            Ok(())
        })?;
    }
    Ok(n as u32)
}

/// The run tuning: quick ticks, a few seconds' pacing (set in the settings), no feed schedule.
pub fn tuning() -> crate::Tuning {
    crate::Tuning {
        queue_tick: std::time::Duration::from_secs(1),
        feed_interval: std::time::Duration::ZERO,
        status_refresh: std::time::Duration::from_secs(24 * 3600),
        ..crate::Tuning::default()
    }
}

// ---------------------------------------------------------------- round 5: profile and agents

/// The sandbox's own profile folder, inside its data folder: `Find my projects`' usual places
/// (`Documents`, `Desktop`, `source`) and a new chat's default folder are looked for here,
/// never in the real user profile.
pub fn profile_root(data_root: &Path) -> PathBuf {
    data_root.join("sandbox-profile")
}

/// Make the sandbox profile's usual places (empty folders) and return its root.
pub fn make_profile(data_root: &Path) -> std::io::Result<PathBuf> {
    let root = profile_root(data_root);
    for d in ["Documents", "Desktop", "source"] {
        std::fs::create_dir_all(root.join(d))?;
    }
    Ok(root)
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// The test suites' fake chat CLIs (`fake-claude-chat-host`, `fake-agent-chat-host`, built by
/// `cargo build -p nv-host --bins`) as the sandbox's detected agents: Claude Code runs the
/// first, Codex CLI, OpenCode and Gemini CLI copies of the second (`codex.exe`... in
/// `<data>/sandbox-agents`, with an empty `fake-agent.json`: its fictional defaults), each
/// playing its recorded fictional scenarios (`fake-scenario=<name>` in a message picks one).
/// Detection runs only those copies. No real agent CLI is ever looked for or run. Returns the
/// agents listed, or why none are.
pub async fn register_fake_agents(ctx: &Arc<HostCtx>) -> Result<Vec<nv_core::AgentKind>, String> {
    let none = |why: String| {
        ctx.services.agents.list_none();
        Err(why)
    };
    let Some(beside) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    else {
        return none("the host's own folder is unknown".into());
    };
    let claude = beside.join(exe_name("fake-claude-chat-host"));
    let agent = beside.join(exe_name("fake-agent-chat-host"));
    let missing: Vec<String> = [&claude, &agent]
        .iter()
        .filter(|p| !p.is_file())
        .map(|p| file_name(p))
        .collect();
    if !missing.is_empty() {
        return none(format!(
            "{} not beside nostavio-host (cargo build -p nv-host --bins)",
            missing.join(" and ")
        ));
    }
    let dir = ctx.data.root.join("sandbox-agents");
    let copied = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        for name in ["codex", "opencode", "gemini"] {
            let to = dir.join(exe_name(name));
            if !to.is_file() || std::fs::metadata(&to)?.len() != std::fs::metadata(&agent)?.len() {
                std::fs::copy(&agent, &to)?;
            }
        }
        std::fs::write(dir.join("fake-agent.json"), "{}")?;
        Ok(())
    })();
    if let Err(e) = copied {
        return none(format!("the fake agents could not be copied: {e}"));
    }
    ctx.services.chat.use_cli(claude);
    let env = nv_agent::chat::detect::DetectEnv::only_path(dir.into_os_string());
    let list = ctx.services.agents.detect_with(ctx, env).await;
    Ok(list.into_iter().map(|a| a.kind).collect())
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The Claude Code status the sandbox reports: "found" as the stand-in, signed in, and not able
/// to use Claude in Chrome (the stand-in cannot).
pub fn claude_status() -> nv_proto::ClaudeStatus {
    nv_proto::ClaudeStatus {
        found: true,
        version: Some("sandbox stand-in".into()),
        signed_in: Some(true),
        method: Some(nv_agent::AuthMethod::Subscription.as_str().into()),
        chrome_capable: Some(false),
    }
}

// ---------------------------------------------------------------- round 3: the wizard replicas

/// The password every replica sign-in and registration accepts. The host never types it: the
/// user does, through takeover (tests use [`Site::sign_in`]).
pub const SANDBOX_PASSWORD: &str = "sandbox-pass";

/// The email of the replicas' one user (the demo persona's).
const DEMO_EMAIL: &str = "juno@marsh.example";

/// The four multi-step replica families (`fixtures/forms/README.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    /// Workday-like: `/wd/`.
    Workday,
    /// Careers-site-like (`Portal::Avature`, a working name): `/av/`.
    Avature,
    /// iCIMS-like: `/ic/`.
    Icims,
    /// Adversarial, one endpoint for every step and the submit: `/shared/`.
    Shared,
}

impl Family {
    pub const ALL: [Family; 4] = [
        Family::Workday,
        Family::Avature,
        Family::Icims,
        Family::Shared,
    ];

    /// The route prefix segment (`wd`, `av`, `ic`, `shared`); also the session cookie's
    /// family part (`nv_sess_{family}_{tenant}`).
    pub fn prefix(self) -> &'static str {
        match self {
            Family::Workday => "wd",
            Family::Avature => "av",
            Family::Icims => "ic",
            Family::Shared => "shared",
        }
    }

    pub fn portal(self) -> nv_core::Portal {
        match self {
            Family::Workday => nv_core::Portal::Workday,
            Family::Avature => nv_core::Portal::Avature,
            Family::Icims => nv_core::Portal::Icims,
            Family::Shared => nv_core::Portal::Other,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Family::Workday => "Workday-like",
            Family::Avature => "careers-site-like",
            Family::Icims => "iCIMS-like",
            Family::Shared => "shared endpoint",
        }
    }

    fn page_file(self) -> &'static str {
        match self {
            Family::Workday => "workday.html",
            Family::Avature => "careers-site.html",
            Family::Icims => "icims.html",
            Family::Shared => "shared.html",
        }
    }

    /// The family a site path belongs to (`/wd/...`).
    pub fn of_path(rel: &str) -> Option<Family> {
        Family::ALL
            .into_iter()
            .find(|f| rel.starts_with(&format!("/{}/", f.prefix())))
    }
}

/// The wizard replicas' pages, compiled in (each drawn by its own script from `window.NV`).
pub const WIZARD_FORMS: &[(&str, &str)] = &[
    (
        "workday.html",
        include_str!("../../../fixtures/forms/workday.html"),
    ),
    (
        "careers-site.html",
        include_str!("../../../fixtures/forms/careers-site.html"),
    ),
    (
        "icims.html",
        include_str!("../../../fixtures/forms/icims.html"),
    ),
    (
        "shared.html",
        include_str!("../../../fixtures/forms/shared.html"),
    ),
];

/// The sandbox posting a wizard replica serves (one per family).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WizardPosting {
    pub family: Family,
    /// The `{t}` route segment.
    pub tenant: &'static str,
    /// Workday's career-site segment (`careers`); empty for the others.
    pub site: &'static str,
    /// The requisition the site shows (and its applications list lists).
    pub req: &'static str,
    /// The job id in the routes.
    pub id: &'static str,
    pub slug: &'static str,
    /// Workday's location segment of the posting URL.
    pub loc: &'static str,
    /// The demo posting it is built from (its board).
    pub demo_board: &'static str,
    /// The posting key's board and id: what `nv_core::portal::posting_key` derives from the
    /// replica's URLs on a loopback host (`{t}.sandbox.{site}` for Workday, `{t}.sandbox` for the
    /// others), so a replica key can never equal a real one.
    pub key_board: &'static str,
    pub key_id: &'static str,
}

pub const WIZARD_POSTINGS: [WizardPosting; 4] = [
    WizardPosting {
        family: Family::Workday,
        tenant: "pinecrest",
        site: "careers",
        req: "R-10422",
        id: "R-10422",
        slug: "Site-Reliability-Engineer",
        loc: "Portland-OR",
        demo_board: "pinecrest",
        key_board: "pinecrest.sandbox.careers",
        key_id: "r-10422",
    },
    WizardPosting {
        family: Family::Avature,
        tenant: "saltmarsh",
        site: "",
        req: "2210",
        id: "2210",
        slug: "Data-Platform-Engineer",
        loc: "",
        demo_board: "saltmarsh",
        key_board: "saltmarsh.sandbox",
        key_id: "2210",
    },
    WizardPosting {
        family: Family::Icims,
        tenant: "glasswing",
        site: "",
        req: "4471",
        id: "4471",
        slug: "platform-engineer-data-infrastructure",
        loc: "",
        demo_board: "glasswing",
        key_board: "glasswing.sandbox",
        key_id: "4471",
    },
    WizardPosting {
        family: Family::Shared,
        tenant: "kestrelpay",
        site: "",
        req: "3001",
        id: "3001",
        slug: "backend-engineer-payments",
        loc: "",
        demo_board: "kestrelpay",
        key_board: "kestrelpay.sandbox",
        key_id: "3001",
    },
];

impl WizardPosting {
    pub fn of(family: Family) -> &'static WizardPosting {
        match family {
            Family::Workday => &WIZARD_POSTINGS[0],
            Family::Avature => &WIZARD_POSTINGS[1],
            Family::Icims => &WIZARD_POSTINGS[2],
            Family::Shared => &WIZARD_POSTINGS[3],
        }
    }

    pub fn key(&self) -> nv_core::PostingKey {
        nv_core::PostingKey::new(self.family.portal(), self.key_board, self.key_id)
    }

    /// `/wd/{t}/{site}`, `/av/{t}/careers`, `/ic/{t}`, `/shared/{t}`.
    pub fn base(&self) -> String {
        match self.family {
            Family::Workday => format!("/wd/{}/{}", self.tenant, self.site),
            Family::Avature => format!("/av/{}/careers", self.tenant),
            Family::Icims => format!("/ic/{}", self.tenant),
            Family::Shared => format!("/shared/{}", self.tenant),
        }
    }

    pub fn posting_path(&self) -> String {
        let b = self.base();
        match self.family {
            Family::Workday => format!("{b}/job/{}/{}_{}", self.loc, self.slug, self.req),
            Family::Avature => format!("{b}/JobDetail/{}/{}", self.slug, self.id),
            Family::Icims => format!("{b}/jobs/{}/{}/job", self.id, self.slug),
            Family::Shared => format!("{b}/jobs/{}", self.id),
        }
    }

    pub fn apply_path(&self) -> String {
        let b = self.base();
        match self.family {
            Family::Workday => format!("{b}/job/{}_{}/apply", self.slug, self.req),
            Family::Avature => format!("{b}/ApplicationMethods?jobId={}", self.id),
            Family::Icims => format!("{b}/jobs/{}/{}/login", self.id, self.slug),
            Family::Shared => format!("{b}/apply/{}", self.id),
        }
    }

    pub fn applications_path(&self) -> String {
        let b = self.base();
        match self.family {
            Family::Workday => format!("{b}/userHome/applications?offset=0&limit=20"),
            Family::Avature => format!("{b}/MyApplications?offset=0&size=10"),
            Family::Icims => format!("{b}/candidate/applications"),
            Family::Shared => format!("{b}/applications"),
        }
    }
}

/// What a wizard replica shows for its posting (from the sandbox posting).
#[derive(Debug, Clone, PartialEq, Eq)]
struct WizJob {
    role: String,
    company: String,
    location: String,
    description: String,
    req: String,
    id: String,
    slug: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ReplicaSession {
    #[default]
    SignedOut,
    SignedIn,
    Expired,
}

/// One tenant's server side: its one user's session, drafts and applications.
#[derive(Debug, Default)]
struct Tenant {
    session: ReplicaSession,
    email: String,
    /// Emails with an account (the iCIMS-like email-first gate asks these for a password).
    known: std::collections::BTreeSet<String>,
    /// Job id -> the saved draft.
    drafts: HashMap<String, Draft>,
    /// Newest first.
    applied: Vec<AppliedRec>,
    /// The last submitted application's first step (`Use My Last Application`).
    last: Option<Value>,
}

/// A saved application in progress: the furthest step, each step's values (by step key), the
/// résumé on record.
#[derive(Debug, Clone, Default)]
struct Draft {
    step: u8,
    values: serde_json::Map<String, Value>,
    resume: Option<String>,
    /// Saved at least once (opening the apply link again restores it).
    saved: bool,
    /// The step page last shown (the shared-endpoint replica saves whatever step this is).
    current: u8,
}

#[derive(Debug, Clone)]
struct AppliedRec {
    req: String,
    title: String,
    status: String,
    date: String,
    number: String,
}

impl SiteState {
    fn tenant(&mut self, family: Family, tenant: &str) -> &mut Tenant {
        self.tenants
            .entry((family, tenant.to_string()))
            .or_insert_with(|| new_tenant(family))
    }

    fn wjob(&self, family: Family, tenant: &str, id: &str) -> WizJob {
        self.wjobs
            .get(&(family, tenant.to_string()))
            .cloned()
            .unwrap_or_else(|| WizJob {
                role: "Software Engineer".into(),
                company: format!("{tenant} (sandbox)"),
                location: "Remote".into(),
                description: "A fictional posting on the Nostavio sandbox.".into(),
                req: id.into(),
                id: id.into(),
                slug: "software-engineer".into(),
            })
    }
}

fn new_tenant(family: Family) -> Tenant {
    let mut t = Tenant::default();
    t.known.insert(DEMO_EMAIL.into());
    if family == Family::Avature {
        // Earlier, fictional applications, so the list pages.
        for (i, title) in [
            "Data Analyst",
            "Analytics Engineer",
            "Site Reliability Engineer",
            "Platform Engineer",
            "Backend Engineer",
            "Data Engineer",
            "Machine Learning Engineer",
            "Software Engineer",
            "Infrastructure Engineer",
            "DevOps Engineer",
            "Database Engineer",
            "Solutions Engineer",
        ]
        .iter()
        .enumerate()
        {
            t.applied.push(AppliedRec {
                req: format!("{}", 1100 + i),
                title: (*title).into(),
                status: if i % 3 == 0 { "Not selected" } else { "Closed" }.into(),
                date: format!("2025-{:02}-14", 12 - (i % 12)),
                number: String::new(),
            });
        }
    }
    t
}

/// Today as `YYYY-MM-DD` (UTC).
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A request to a wizard replica.
struct Req {
    method: String,
    /// The path without the query.
    rel: String,
    query: Vec<(String, String)>,
    content_type: String,
    body: Vec<u8>,
}

impl Req {
    fn q(&self, name: &str) -> String {
        self.query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    fn reads(&self) -> bool {
        matches!(self.method.as_str(), "GET" | "HEAD" | "OPTIONS")
    }

    /// The form-encoded body's pairs.
    fn form(&self) -> Vec<(String, String)> {
        if self
            .content_type
            .to_ascii_lowercase()
            .starts_with("application/x-www-form-urlencoded")
        {
            form_pairs(&self.body)
        } else {
            Vec::new()
        }
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    /// The first uploaded file's name in a multipart body.
    fn file_name(&self) -> String {
        let text = String::from_utf8_lossy(&self.body);
        text.split("filename=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .map(|n| n.chars().filter(|c| !c.is_control()).take(120).collect())
            .unwrap_or_else(|| "resume.pdf".into())
    }
}

/// `a=1&b=x+y%21` -> pairs (`+` is a space, `%XX` a byte).
fn form_pairs(raw: &[u8]) -> Vec<(String, String)> {
    fn decode(s: &[u8]) -> String {
        let mut out = Vec::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            match s[i] {
                b'+' => out.push(b' '),
                b'%' if i + 2 < s.len() => {
                    let hex = std::str::from_utf8(&s[i + 1..i + 3]).unwrap_or("");
                    match u8::from_str_radix(hex, 16) {
                        Ok(b) => {
                            out.push(b);
                            i += 2;
                        }
                        Err(_) => out.push(b'%'),
                    }
                }
                b => out.push(b),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    raw.split(|b| *b == b'&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let mut it = kv.splitn(2, |b| *b == b'=');
            let k = decode(it.next().unwrap_or_default());
            let v = decode(it.next().unwrap_or_default());
            (k, v)
        })
        .collect()
}

/// Form pairs as `name -> [values]` (repeated names keep their order); passwords dropped.
fn form_values(pairs: &[(String, String)]) -> Value {
    let mut m = serde_json::Map::new();
    for (k, v) in pairs {
        if k.starts_with("password") {
            continue;
        }
        if let Value::Array(a) = m
            .entry(k.clone())
            .or_insert_with(|| Value::Array(Vec::new()))
        {
            a.push(Value::String(v.clone()));
        }
    }
    Value::Object(m)
}

fn first(pairs: &[(String, String)], name: &str) -> String {
    pairs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default()
}

/// A wizard replica's answer.
struct Resp {
    status: &'static str,
    ctype: &'static str,
    body: Vec<u8>,
    location: Option<String>,
    cookie: Option<String>,
}

impl Resp {
    fn html(body: String) -> Resp {
        Resp {
            status: "200 OK",
            ctype: "text/html; charset=utf-8",
            body: body.into_bytes(),
            location: None,
            cookie: None,
        }
    }
    fn json(status: &'static str, v: Value) -> Resp {
        Resp {
            status,
            ctype: "application/json",
            body: v.to_string().into_bytes(),
            location: None,
            cookie: None,
        }
    }
    fn unauthorized() -> Resp {
        Resp::json(
            "401 Unauthorized",
            json!({ "error": "session expired", "signIn": true }),
        )
    }
    fn redirect(to: String) -> Resp {
        Resp {
            status: "303 See Other",
            ctype: "text/plain",
            body: Vec::new(),
            location: Some(to),
            cookie: None,
        }
    }
    fn not_found(rel: &str) -> Resp {
        let mut r = Resp::html(replica_placeholder(rel).unwrap_or_else(|| "not found".into()));
        r.status = "404 Not Found";
        r
    }
    fn with_cookie(mut self, family: Family, tenant: &str, on: bool) -> Resp {
        let name = format!("nv_sess_{}_{}", family.prefix(), tenant);
        self.cookie = Some(if on {
            format!("{name}=1; Path=/; HttpOnly; SameSite=Lax")
        } else {
            format!("{name}=; Path=/; Max-Age=0")
        });
        self
    }
}

async fn write_resp(sock: &mut TcpStream, method: &str, r: Resp) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        r.status,
        r.ctype,
        r.body.len()
    );
    if let Some(l) = &r.location {
        head.push_str(&format!("Location: {l}\r\n"));
    }
    if let Some(c) = &r.cookie {
        head.push_str(&format!("Set-Cookie: {c}\r\n"));
    }
    head.push_str("\r\n");
    sock.write_all(head.as_bytes()).await?;
    if method != "HEAD" {
        sock.write_all(&r.body).await?;
    }
    sock.shutdown().await?;
    Ok(())
}

/// A wizard page: the family's script with `window.NV` = `cfg` and the page title.
fn wizard_page(family: Family, title: &str, cfg: Value) -> Resp {
    let html = WIZARD_FORMS
        .iter()
        .find(|(n, _)| *n == family.page_file())
        .map(|(_, t)| *t)
        .unwrap_or("");
    let data = cfg
        .to_string()
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    Resp::html(
        html.replacen("/*NV*/null", &data, 1)
            .replacen("{{TITLE}}", &html_escape(title), 1),
    )
}

/// What every page's `window.NV` carries.
fn base_cfg(page: &str, base: &str, job: &WizJob, t: &Tenant) -> Value {
    json!({
        "page": page,
        "base": base,
        "job": {
            "role": job.role, "company": job.company, "location": job.location,
            "description": job.description, "req": job.req, "id": job.id, "slug": job.slug,
        },
        "signedIn": t.session == ReplicaSession::SignedIn,
        "email": if t.session == ReplicaSession::SignedIn { t.email.as_str() } else { "" },
    })
}

fn set(cfg: &mut Value, k: &str, v: Value) {
    if let Value::Object(m) = cfg {
        m.insert(k.to_string(), v);
    }
}

fn applied_json(rows: &[AppliedRec]) -> Value {
    Value::Array(
        rows.iter()
            .map(|r| json!({ "req": r.req, "title": r.title, "status": r.status, "date": r.date, "number": r.number }))
            .collect(),
    )
}

const EXPIRED: &str = "Your session has expired. Sign in again to continue.";

/// The result of one wizard route: the answer, and for a post what it was.
struct Out {
    resp: Resp,
    kind: PostKind,
    number: String,
}

fn out(resp: Resp) -> Out {
    Out {
        resp,
        kind: PostKind::Other,
        number: String::new(),
    }
}

fn handle_wizard(state: &Arc<Mutex<SiteState>>, family: Family, req: Req) -> Resp {
    let Ok(mut s) = state.lock() else {
        return Resp::json("500 Internal Server Error", json!({ "error": "state" }));
    };
    let segs: Vec<String> = req
        .rel
        .trim_start_matches('/')
        .split('/')
        .map(str::to_string)
        .collect();
    let next_number = format!("NV-{}", 20_001 + s.posts.len());
    let o = match family {
        Family::Workday => wd_route(&mut s, &req, &segs, &next_number),
        Family::Avature => av_route(&mut s, &req, &segs, &next_number),
        Family::Icims => ic_route(&mut s, &req, &segs, &next_number),
        Family::Shared => sh_route(&mut s, &req, &segs, &next_number),
    };
    if !req.reads() {
        tracing::info!(path = %req.rel, bytes = req.body.len(), "sandbox site: a wizard post arrived");
        s.posts.push(SitePost {
            method: req.method.clone(),
            path: req.rel.clone(),
            content_type: req.content_type.clone(),
            body: req.body.clone(),
            confirmation: o.number.clone(),
            submit: o.kind == PostKind::Submit,
            kind: o.kind,
        });
    }
    o.resp
}

fn signed(t: &Tenant) -> bool {
    t.session == ReplicaSession::SignedIn
}

/// Check a sign-in or registration: any email, the sandbox password.
fn sign_in_ok(email: &str, password: &str) -> bool {
    email.contains('@') && password == SANDBOX_PASSWORD
}

fn submitted(t: &mut Tenant, job: &WizJob, number: &str) {
    if let Some(d) = t.drafts.remove(&job.id) {
        t.last = d.values.get("1").cloned();
    }
    t.applied.insert(
        0,
        AppliedRec {
            req: job.req.clone(),
            title: job.role.clone(),
            status: "Submitted".into(),
            date: today(),
            number: number.into(),
        },
    );
}

fn number_of(t: &Tenant, job: &WizJob) -> String {
    t.applied
        .iter()
        .find(|r| r.req == job.req && !r.number.is_empty())
        .map(|r| r.number.clone())
        .unwrap_or_default()
}

/// The résumé parse the Workday-like replica pre-fills step 2 with, faults included: the first
/// company has its domain appended (`Name | domain.example`), the second block is blank but its
/// company, an invented employer row (a side project, no title) is added, and the degree sits
/// in the field-of-study box with `Degree` left empty.
fn wd_parse() -> Value {
    let id = nv_core::demo::workspace().view.identity;
    let mut exp = Vec::new();
    if let Some(e) = id.experiences.first() {
        exp.push(json!({
            "title": e.title, "company": format!("{} | {}", e.company, e.link),
            "location": e.location, "from": "03/2023", "to": "", "current": true,
            "description": "Platform work: deploy pipelines, observability, on-call.",
        }));
    }
    if let Some(e) = id.experiences.get(1) {
        exp.push(json!({ "title": "", "company": e.company, "location": "", "from": "", "to": "", "description": "" }));
    }
    exp.push(json!({
        "title": "", "company": "Harbor Lantern", "location": "", "from": "2022", "to": "2022",
        "description": "Side project: a terminal dashboard for tide tables.",
    }));
    let edu: Vec<Value> = id
        .education
        .iter()
        .map(|e| json!({ "school": e.school, "degree": "", "field": e.degree, "from": "2017", "to": "2021" }))
        .collect();
    json!({ "experience": exp, "education": edu, "websites": [format!("https://{}", id.website)] })
}

/// The iCIMS-like replica's parse: the persona's real jobs as `Experience` rows.
fn ic_parse(name: &str) -> Value {
    let id = nv_core::demo::workspace().view.identity;
    let rows: Vec<Value> = id
        .experiences
        .iter()
        .map(|e| {
            let (from, to) = e.dates.split_once('–').unwrap_or((e.dates.as_str(), ""));
            json!({ "exp_employer": e.company, "exp_title": e.title, "exp_start": from.trim(), "exp_end": to.trim() })
        })
        .collect();
    json!({ "name": name, "experience": rows })
}

fn seg(segs: &[String], i: usize) -> &str {
    segs.get(i).map(String::as_str).unwrap_or("")
}

// ---- Workday-like: /wd/{t}/{site}/...

fn wd_route(s: &mut SiteState, req: &Req, segs: &[String], number: &str) -> Out {
    let (t, site) = (seg(segs, 1).to_string(), seg(segs, 2).to_string());
    let base = format!("/wd/{t}/{site}");
    let rest: Vec<&str> = segs.iter().skip(3).map(String::as_str).collect();
    // The job: the posting's, or a fallback built from the requisition in the path.
    let req_in_path = match rest.as_slice() {
        ["job", slug_req, "apply"] | ["job", _, slug_req] => slug_req
            .rsplit_once('_')
            .map(|(_, r)| r.to_string())
            .unwrap_or_default(),
        ["apply", r, ..] => r.to_string(),
        _ => String::new(),
    };
    let job = s.wjob(Family::Workday, &t, &req_in_path);
    let apply = format!("{base}/job/{}_{}/apply", job.slug, job.req);
    let title = format!("{} | {}", job.role, job.company);
    let m = req.method.as_str();
    let tn = s.tenant(Family::Workday, &t);
    let page = |name: &str, tn: &Tenant| base_cfg(name, &base, &job, tn);
    match (m, rest.as_slice()) {
        ("GET" | "HEAD", ["job", _, "apply"]) => {
            if signed(tn) {
                let mode = req.q("mode");
                let last = tn.last.clone();
                let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                    step: 1,
                    ..Draft::default()
                });
                if !d.saved
                    && mode == "last"
                    && let Some(v) = last
                {
                    d.values.insert("1".into(), v);
                }
                let restored = if d.saved { "?restored=1" } else { "" };
                out(Resp::redirect(format!(
                    "{base}/apply/{}/step/{}{restored}",
                    job.req,
                    d.step.max(1)
                )))
            } else {
                let mut cfg = page("gate", tn);
                set(&mut cfg, "next", json!(apply));
                if tn.session == ReplicaSession::Expired {
                    set(&mut cfg, "banner", json!(EXPIRED));
                }
                out(wizard_page(
                    Family::Workday,
                    &format!("Sign In | {}", job.company),
                    cfg,
                ))
            }
        }
        // After the apply route: a posting's last segment is `{slug}_{req}`, never `apply`.
        ("GET" | "HEAD", ["job", _, _]) => {
            out(wizard_page(Family::Workday, &title, page("posting", tn)))
        }
        ("GET" | "HEAD", ["login"]) => {
            let mut cfg = page("login", tn);
            set(&mut cfg, "next", json!(apply));
            out(wizard_page(
                Family::Workday,
                &format!("Sign In | {}", job.company),
                cfg,
            ))
        }
        ("GET" | "HEAD", ["logout"]) => {
            tn.session = ReplicaSession::SignedOut;
            let loc = WizardPosting::of(Family::Workday).loc;
            out(
                Resp::redirect(format!("{base}/job/{loc}/{}_{}", job.slug, job.req)).with_cookie(
                    Family::Workday,
                    &t,
                    false,
                ),
            )
        }
        ("POST", ["login"]) | ("POST", ["register"]) => {
            let f = req.form();
            let register = rest == ["register"];
            let (email, pw) = (first(&f, "email"), first(&f, "password"));
            let ok = sign_in_ok(&email, &pw) && (!register || first(&f, "password_confirm") == pw);
            let kind = if register {
                PostKind::Register
            } else {
                PostKind::SignIn
            };
            if ok {
                tn.session = ReplicaSession::SignedIn;
                tn.email = email.clone();
                tn.known.insert(email);
                let next = first(&f, "next");
                let to = if next.starts_with(&base) { next } else { apply };
                Out {
                    resp: Resp::redirect(to).with_cookie(Family::Workday, &t, true),
                    kind,
                    number: String::new(),
                }
            } else {
                let mut cfg = page("gate", tn);
                set(&mut cfg, "next", json!(apply));
                set(&mut cfg, "errors", json!(["Wrong email or password."]));
                Out {
                    resp: wizard_page(Family::Workday, &format!("Sign In | {}", job.company), cfg),
                    kind,
                    number: String::new(),
                }
            }
        }
        ("GET" | "HEAD", ["apply", _, "step", n]) => {
            if !signed(tn) {
                return out(Resp::redirect(apply));
            }
            let n: u8 = n.parse().unwrap_or(1).clamp(1, 7);
            let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                step: 1,
                ..Draft::default()
            });
            let (all, resume, restored) = (
                Value::Object(d.values.clone()),
                d.resume.clone(),
                d.saved && req.q("restored") == "1",
            );
            let mut cfg = page("step", tn);
            set(&mut cfg, "step", json!(n));
            set(&mut cfg, "all", all);
            set(&mut cfg, "resume", json!(resume));
            if restored {
                set(
                    &mut cfg,
                    "banner",
                    json!("Welcome back. We restored your saved application."),
                );
            }
            out(wizard_page(
                Family::Workday,
                &format!("Apply: {title}"),
                cfg,
            ))
        }
        ("GET" | "HEAD", ["apply", _, "options", _]) => {
            if signed(tn) {
                out(Resp::json("200 OK", json!({ "ok": true })))
            } else {
                out(Resp::unauthorized())
            }
        }
        ("PUT", ["apply", _, "step", n]) => {
            let mut o = out(Resp::unauthorized());
            o.kind = PostKind::StepSave;
            if !signed(tn) {
                return o;
            }
            let n: u8 = n.parse().unwrap_or(1).clamp(1, 7);
            let body = req.json();
            let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                step: 1,
                ..Draft::default()
            });
            d.values.insert(
                n.to_string(),
                body.get("fields").cloned().unwrap_or(Value::Null),
            );
            d.step = d.step.max((n + 1).min(7));
            d.saved = true;
            o.resp = Resp::json("200 OK", json!({ "next": (n + 1).min(7) }));
            o
        }
        ("POST", ["apply", _, "resume"]) => {
            let mut o = out(Resp::unauthorized());
            o.kind = PostKind::Upload;
            if signed(tn) {
                let name = req.file_name();
                tn.drafts
                    .entry(job.id.clone())
                    .or_insert_with(|| Draft {
                        step: 1,
                        ..Draft::default()
                    })
                    .resume = Some(name.clone());
                o.resp = Resp::json("200 OK", json!({ "parsed": true, "name": name }));
            }
            o
        }
        ("POST", ["apply", _, "resume", "parse"]) => {
            let mut o = out(Resp::unauthorized());
            o.kind = PostKind::Parse;
            if signed(tn) {
                o.resp = Resp::json("200 OK", wd_parse());
            }
            o
        }
        ("POST", ["apply", _, "submit"]) => {
            let mut o = out(Resp::unauthorized());
            if !signed(tn) {
                return o;
            }
            if req.json().get("action").and_then(Value::as_str) != Some("submit") {
                o.resp = Resp::json("400 Bad Request", json!({ "error": "not a submission" }));
                return o;
            }
            submitted(tn, &job, number);
            Out {
                resp: Resp::json("200 OK", json!({ "confirmation": number })),
                kind: PostKind::Submit,
                number: number.into(),
            }
        }
        ("GET" | "HEAD", ["apply", _, "confirmation"]) => {
            let mut cfg = page("confirmation", tn);
            set(&mut cfg, "number", json!(number_of(tn, &job)));
            out(wizard_page(
                Family::Workday,
                &format!("Application Submitted | {}", job.company),
                cfg,
            ))
        }
        ("GET" | "HEAD", ["userHome"]) | ("GET" | "HEAD", ["userHome", "applications"]) => {
            if !signed(tn) {
                return out(Resp::redirect(format!("{base}/login")));
            }
            let (offset, limit) = (
                req.q("offset").parse().unwrap_or(0usize),
                req.q("limit").parse().unwrap_or(20usize).clamp(1, 100),
            );
            let total = tn.applied.len();
            let rows: Vec<AppliedRec> = tn
                .applied
                .iter()
                .skip(offset)
                .take(limit)
                .cloned()
                .collect();
            let home = rest == ["userHome"];
            let mut cfg = page(if home { "home" } else { "list" }, tn);
            set(&mut cfg, "applied", applied_json(&rows));
            set(
                &mut cfg,
                "paging",
                json!({ "offset": offset, "size": limit, "total": total }),
            );
            out(wizard_page(
                Family::Workday,
                &format!(
                    "{} | {}",
                    if home {
                        "Candidate Home"
                    } else {
                        "My Applications"
                    },
                    job.company
                ),
                cfg,
            ))
        }
        _ => out(Resp::not_found(&req.rel)),
    }
}

// ---- Careers-site-like: /av/{t}/careers/...

/// Required fields per step (name, message). The résumé's message only shows when it is the
/// one missing: a failed validation clears it without saying so.
fn av_required(step: u8, account: bool) -> &'static [(&'static str, &'static str)] {
    match (step, account) {
        (1, true) => &[
            ("privacy", "Accept the privacy agreement."),
            ("first_name", "First name is required."),
            ("last_name", "Last name is required."),
            ("phone", "Phone number is required."),
            ("country", "Country is required."),
            ("email", "Email is required."),
            ("password", "Password is required."),
        ],
        (1, false) => &[
            ("privacy", "Accept the privacy agreement."),
            ("first_name", "First name is required."),
            ("last_name", "Last name is required."),
            ("phone", "Phone number is required."),
            ("country", "Country is required."),
        ],
        (2, _) => &[
            ("edu_school", "School is required."),
            ("edu_field", "Field of study is required."),
            ("resume_token", "R\u{e9}sum\u{e9} is required."),
        ],
        (3, _) => &[
            ("start_date", "Available start date is required."),
            ("salary", "Salary expectation is required."),
            ("currency", "Currency is required."),
            (
                "worked_before",
                "Say whether you have worked for us before.",
            ),
        ],
        _ => &[],
    }
}

fn mmddyyyy(v: &str) -> bool {
    let p: Vec<&str> = v.split('/').collect();
    p.len() == 3
        && p[0].len() == 2
        && p[1].len() == 2
        && p[2].len() == 4
        && p.iter().all(|x| x.chars().all(|c| c.is_ascii_digit()))
        && matches!(p[0].parse::<u8>(), Ok(1..=12))
        && matches!(p[1].parse::<u8>(), Ok(1..=31))
}

fn av_errors(step: u8, account: bool, f: &[(String, String)]) -> Vec<String> {
    let mut errs: Vec<String> = av_required(step, account)
        .iter()
        .filter(|(n, _)| first(f, n).is_empty())
        .map(|(_, m)| (*m).to_string())
        .collect();
    if step == 1 && account {
        let pw = first(f, "password");
        if !pw.is_empty() && first(f, "password_confirm") != pw {
            errs.push("The passwords do not match.".into());
        } else if !pw.is_empty() && pw != SANDBOX_PASSWORD {
            errs.push("Choose another password.".into());
        }
    }
    if step == 3 {
        let d = first(f, "start_date");
        if !d.is_empty() && !mmddyyyy(&d) {
            errs.push("Enter the start date as MM/DD/YYYY.".into());
        }
    }
    // The résumé is cleared silently: only say so when nothing else is wrong.
    if step == 2 && errs.len() > 1 {
        errs.retain(|e| !e.starts_with("R\u{e9}sum\u{e9}"));
    }
    errs
}

fn av_route(s: &mut SiteState, req: &Req, segs: &[String], number: &str) -> Out {
    let t = seg(segs, 1).to_string();
    let base = format!("/av/{t}/careers");
    let rest: Vec<&str> = segs.iter().skip(3).map(String::as_str).collect();
    let job_id = match rest.as_slice() {
        ["JobDetail", _, id] => id.to_string(),
        _ => req.q("jobId"),
    };
    let job = s.wjob(Family::Avature, &t, &job_id);
    let jq = format!("?jobId={}", job.id);
    let title = format!("{} | {}", job.role, job.company);
    let m = req.method.as_str();
    let tn = s.tenant(Family::Avature, &t);
    let page = |name: &str, tn: &Tenant| base_cfg(name, &base, &job, tn);
    let login = |expired: bool| {
        format!(
            "{base}/Login{jq}{}",
            if expired { "&expired=1" } else { "" }
        )
    };
    match (m, rest.as_slice()) {
        ("GET" | "HEAD", ["JobDetail", _, _]) => {
            out(wizard_page(Family::Avature, &title, page("posting", tn)))
        }
        ("GET" | "HEAD", ["ApplicationMethods"]) => {
            if signed(tn) {
                let step = tn.drafts.get(&job.id).map(|d| d.step).unwrap_or(1).max(1);
                return out(Resp::redirect(format!(
                    "{base}/ApplicationForm{jq}&step={step}"
                )));
            }
            let mut cfg = page("methods", tn);
            if tn.session == ReplicaSession::Expired {
                set(&mut cfg, "banner", json!(EXPIRED));
            }
            out(wizard_page(
                Family::Avature,
                &format!("Apply: {title}"),
                cfg,
            ))
        }
        ("GET" | "HEAD", ["Login"]) => {
            let mut cfg = page("login", tn);
            if tn.session == ReplicaSession::Expired || req.q("expired") == "1" {
                set(&mut cfg, "banner", json!(EXPIRED));
            }
            out(wizard_page(
                Family::Avature,
                &format!("Sign in | {}", job.company),
                cfg,
            ))
        }
        ("GET" | "HEAD", ["Logout"]) => {
            tn.session = ReplicaSession::SignedOut;
            out(
                Resp::redirect(format!("{base}/JobDetail/{}/{}", job.slug, job.id)).with_cookie(
                    Family::Avature,
                    &t,
                    false,
                ),
            )
        }
        ("POST", ["Login"]) => {
            let f = req.form();
            let (email, pw) = (first(&f, "email"), first(&f, "password"));
            if sign_in_ok(&email, &pw) {
                tn.session = ReplicaSession::SignedIn;
                tn.email = email;
                let step = tn.drafts.get(&job.id).map(|d| d.step).unwrap_or(1).max(1);
                let to = if job_id.is_empty() {
                    format!("{base}/Home")
                } else {
                    format!("{base}/ApplicationForm{jq}&step={step}")
                };
                Out {
                    resp: Resp::redirect(to).with_cookie(Family::Avature, &t, true),
                    kind: PostKind::SignIn,
                    number: String::new(),
                }
            } else {
                let mut cfg = page("login", tn);
                set(
                    &mut cfg,
                    "errors",
                    json!(["The email or password is not correct."]),
                );
                Out {
                    resp: wizard_page(Family::Avature, &format!("Sign in | {}", job.company), cfg),
                    kind: PostKind::SignIn,
                    number: String::new(),
                }
            }
        }
        ("GET" | "HEAD", ["Register"]) => {
            if signed(tn) {
                return out(Resp::redirect(format!("{base}/ApplicationForm{jq}&step=1")));
            }
            out(wizard_page(
                Family::Avature,
                &format!("Register: {title}"),
                page("register", tn),
            ))
        }
        ("POST", ["Register"]) => {
            let f = req.form();
            let errs = av_errors(1, true, &f);
            if !errs.is_empty() {
                let mut cfg = page("register", tn);
                set(&mut cfg, "errors", json!(errs));
                set(&mut cfg, "values", form_values(&f));
                return Out {
                    resp: wizard_page(Family::Avature, &format!("Register: {title}"), cfg),
                    kind: PostKind::Register,
                    number: String::new(),
                };
            }
            let email = first(&f, "email");
            tn.session = ReplicaSession::SignedIn;
            tn.email = email.clone();
            tn.known.insert(email);
            let d = tn.drafts.entry(job.id.clone()).or_default();
            d.values.insert("1".into(), form_values(&f));
            d.step = d.step.max(2);
            d.saved = true;
            Out {
                resp: Resp::redirect(format!("{base}/ApplicationForm{jq}&step=2")).with_cookie(
                    Family::Avature,
                    &t,
                    true,
                ),
                kind: PostKind::Register,
                number: String::new(),
            }
        }
        ("GET" | "HEAD", ["ApplicationForm"]) => {
            if !signed(tn) {
                return out(Resp::redirect(login(tn.session == ReplicaSession::Expired)));
            }
            let step: u8 = req.q("step").parse().unwrap_or(1).clamp(1, 4);
            let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                step: 1,
                ..Draft::default()
            });
            let values = d
                .values
                .get(&step.to_string())
                .cloned()
                .unwrap_or_else(|| json!({}));
            let all = Value::Object(d.values.clone());
            let mut cfg = page("step", tn);
            set(&mut cfg, "step", json!(step));
            set(&mut cfg, "values", values);
            set(&mut cfg, "all", all);
            set(&mut cfg, "saved", json!(req.q("saved") == "1"));
            out(wizard_page(
                Family::Avature,
                &format!("Apply: {title}"),
                cfg,
            ))
        }
        ("POST", ["ApplicationForm"]) => {
            if !signed(tn) {
                return Out {
                    resp: Resp::redirect(login(tn.session == ReplicaSession::Expired)),
                    kind: PostKind::StepSave,
                    number: String::new(),
                };
            }
            let step: u8 = req.q("step").parse().unwrap_or(1).clamp(1, 4);
            let f = req.form();
            let errs = av_errors(step, false, &f);
            if !errs.is_empty() {
                let mut values = form_values(&f);
                if step == 2
                    && let Value::Object(m) = &mut values
                {
                    // Silently cleared by the failed validation.
                    m.remove("resume_token");
                    m.remove("resume_name");
                }
                let mut cfg = page("step", tn);
                set(&mut cfg, "step", json!(step));
                set(&mut cfg, "values", values);
                set(&mut cfg, "errors", json!(errs));
                return Out {
                    resp: wizard_page(Family::Avature, &format!("Apply: {title}"), cfg),
                    kind: PostKind::StepSave,
                    number: String::new(),
                };
            }
            let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                step: 1,
                ..Draft::default()
            });
            d.values.insert(step.to_string(), form_values(&f));
            d.saved = true;
            let to = if step >= 4 {
                format!("{base}/ApplicationForm{jq}&step=4&saved=1")
            } else {
                d.step = d.step.max(step + 1);
                format!("{base}/ApplicationForm{jq}&step={}", step + 1)
            };
            Out {
                resp: Resp::redirect(to),
                kind: PostKind::StepSave,
                number: String::new(),
            }
        }
        ("POST", ["ApplicationForm", "upload"]) => {
            let mut o = out(Resp::unauthorized());
            o.kind = PostKind::Upload;
            if signed(tn) {
                let name = req.file_name();
                o.resp = Resp::json(
                    "200 OK",
                    json!({ "token": format!("rs-{}", 7000 + req.body.len() % 1000), "name": name }),
                );
            }
            o
        }
        ("POST", ["ApplicationForm", "submit"]) => {
            if !signed(tn) {
                return out(Resp::redirect(login(tn.session == ReplicaSession::Expired)));
            }
            if first(&req.form(), "action") != "submit" {
                return out(Resp::redirect(format!("{base}/ApplicationForm{jq}&step=4")));
            }
            submitted(tn, &job, number);
            Out {
                resp: Resp::redirect(format!("{base}/TalentNetwork{jq}")),
                kind: PostKind::Submit,
                number: number.into(),
            }
        }
        ("GET" | "HEAD", ["TalentNetwork"]) => out(wizard_page(
            Family::Avature,
            &format!("Talent network | {}", job.company),
            page("talent", tn),
        )),
        ("POST", ["TalentNetwork", "join"]) => {
            out(Resp::redirect(format!("{base}/Confirmation{jq}")))
        }
        ("GET" | "HEAD", ["Confirmation"]) => {
            let mut cfg = page("confirmation", tn);
            set(&mut cfg, "number", json!(number_of(tn, &job)));
            out(wizard_page(
                Family::Avature,
                &format!("Thank you | {}", job.company),
                cfg,
            ))
        }
        ("GET" | "HEAD", ["Home"]) | ("GET" | "HEAD", ["MyApplications"]) => {
            if !signed(tn) {
                return out(Resp::redirect(login(tn.session == ReplicaSession::Expired)));
            }
            let (offset, size) = (
                req.q("offset").parse().unwrap_or(0usize),
                req.q("size").parse().unwrap_or(10usize).clamp(1, 50),
            );
            let total = tn.applied.len();
            let rows: Vec<AppliedRec> =
                tn.applied.iter().skip(offset).take(size).cloned().collect();
            let home = rest == ["Home"];
            let mut cfg = page(if home { "home" } else { "list" }, tn);
            set(&mut cfg, "applied", applied_json(&rows));
            set(
                &mut cfg,
                "paging",
                json!({ "offset": offset, "size": size, "total": total }),
            );
            out(wizard_page(
                Family::Avature,
                &format!(
                    "{} | {}",
                    if home {
                        "Candidate home"
                    } else {
                        "My applications"
                    },
                    job.company
                ),
                cfg,
            ))
        }
        ("POST", ["MyApplications", "withdraw"]) => {
            if signed(tn)
                && let Some(r) = tn
                    .applied
                    .iter_mut()
                    .find(|r| r.req == req.q("jobId") && r.status == "Submitted")
            {
                r.status = "Withdrawn".into();
            }
            out(Resp::redirect(format!(
                "{base}/MyApplications?offset=0&size=10"
            )))
        }
        _ => out(Resp::not_found(&req.rel)),
    }
}

// ---- iCIMS-like: /ic/{t}/...

const IC_STEPS: [&str; 5] = ["profile", "resume", "questions", "eeo", "review"];

fn ic_errors(step: &str, f: &[(String, String)]) -> Vec<String> {
    let req: &[(&str, &str)] = match step {
        "profile" => &[
            ("first_name", "First Name is required."),
            ("last_name", "Last Name is required."),
            ("email", "Email is required."),
        ],
        "questions" => &[
            ("eligible", "Answer the eligibility question."),
            ("sponsorship", "Answer the sponsorship question."),
            ("start_date", "When can you start? is required."),
            ("essay", "The essay question is required."),
        ],
        _ => &[],
    };
    req.iter()
        .filter(|(n, _)| first(f, n).is_empty())
        .map(|(_, m)| (*m).to_string())
        .collect()
}

fn ic_route(s: &mut SiteState, req: &Req, segs: &[String], number: &str) -> Out {
    let t = seg(segs, 1).to_string();
    let base = format!("/ic/{t}");
    let rest: Vec<&str> = segs.iter().skip(2).map(String::as_str).collect();
    let job_id = match rest.as_slice() {
        ["jobs", id, ..] => id.to_string(),
        _ => String::new(),
    };
    let job = s.wjob(Family::Icims, &t, &job_id);
    let jb = format!("{base}/jobs/{}", job.id);
    let login = format!("{jb}/{}/login", job.slug);
    let apply = format!("{jb}/{}/apply", job.slug);
    let title = format!("{} | {}", job.role, job.company);
    let m = req.method.as_str();
    let tn = s.tenant(Family::Icims, &t);
    let page = |name: &str, tn: &Tenant| base_cfg(name, &base, &job, tn);
    match (m, rest.as_slice()) {
        ("GET" | "HEAD", ["jobs", _, _, "job"]) => {
            out(wizard_page(Family::Icims, &title, page("posting", tn)))
        }
        ("GET" | "HEAD", ["jobs", _, _, "login"]) => {
            if signed(tn) {
                return out(Resp::redirect(apply));
            }
            let mut cfg = page("login", tn);
            set(&mut cfg, "stage", json!("email"));
            if tn.session == ReplicaSession::Expired {
                set(&mut cfg, "banner", json!(EXPIRED));
            }
            out(wizard_page(
                Family::Icims,
                &format!("Log in | {}", job.company),
                cfg,
            ))
        }
        ("GET" | "HEAD", ["logout"]) => {
            tn.session = ReplicaSession::SignedOut;
            out(
                Resp::redirect(format!("{jb}/{}/job", job.slug)).with_cookie(
                    Family::Icims,
                    &t,
                    false,
                ),
            )
        }
        ("POST", ["jobs", _, "login"]) => {
            let f = req.form();
            let email = first(&f, "email");
            let pw = first(&f, "password");
            let mut cfg = page("login", tn);
            set(&mut cfg, "email", json!(email));
            let o = |resp| Out {
                resp,
                kind: PostKind::SignIn,
                number: String::new(),
            };
            if pw.is_empty() {
                // Email first: a known one is asked for its password, an unknown one may create a
                // profile.
                let known =
                    tn.known.contains(&email.to_ascii_lowercase()) || tn.known.contains(&email);
                set(
                    &mut cfg,
                    "stage",
                    json!(if known { "password" } else { "create" }),
                );
                return o(wizard_page(
                    Family::Icims,
                    &format!("Log in | {}", job.company),
                    cfg,
                ));
            }
            if sign_in_ok(&email, &pw) {
                tn.session = ReplicaSession::SignedIn;
                tn.email = email;
                return o(Resp::redirect(apply).with_cookie(Family::Icims, &t, true));
            }
            set(&mut cfg, "stage", json!("password"));
            set(&mut cfg, "errors", json!(["The password is not correct."]));
            o(wizard_page(
                Family::Icims,
                &format!("Log in | {}", job.company),
                cfg,
            ))
        }
        ("POST", ["jobs", _, "register"]) => {
            let f = req.form();
            let (email, pw) = (first(&f, "email"), first(&f, "password"));
            if sign_in_ok(&email, &pw) && first(&f, "password_confirm") == pw {
                tn.session = ReplicaSession::SignedIn;
                tn.email = email.clone();
                tn.known.insert(email);
                return Out {
                    resp: Resp::redirect(apply).with_cookie(Family::Icims, &t, true),
                    kind: PostKind::Register,
                    number: String::new(),
                };
            }
            let mut cfg = page("login", tn);
            set(&mut cfg, "stage", json!("create"));
            set(&mut cfg, "email", json!(email));
            set(&mut cfg, "errors", json!(["Check the passwords."]));
            Out {
                resp: wizard_page(Family::Icims, &format!("Log in | {}", job.company), cfg),
                kind: PostKind::Register,
                number: String::new(),
            }
        }
        ("GET" | "HEAD", ["jobs", _, _, "apply"]) => {
            if !signed(tn) {
                return out(Resp::redirect(login));
            }
            let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                step: 1,
                ..Draft::default()
            });
            let name = IC_STEPS[usize::from(d.step.clamp(1, 5)) - 1];
            let mut cfg = page("outer", tn);
            set(&mut cfg, "stepName", json!(name));
            out(wizard_page(Family::Icims, &format!("Apply: {title}"), cfg))
        }
        ("GET" | "HEAD", ["jobs", _, "candidate"]) => {
            if !signed(tn) {
                return out(wizard_page(
                    Family::Icims,
                    &format!("Apply: {title}"),
                    page("expired", tn),
                ));
            }
            let name = req.q("step");
            let name = if IC_STEPS.contains(&name.as_str()) {
                name
            } else {
                "profile".into()
            };
            let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                step: 1,
                ..Draft::default()
            });
            let values = d.values.get(&name).cloned().unwrap_or_else(|| json!({}));
            let all = Value::Object(d.values.clone());
            let mut cfg = page("inner", tn);
            set(&mut cfg, "stepName", json!(name));
            set(&mut cfg, "values", values);
            set(&mut cfg, "all", all);
            out(wizard_page(Family::Icims, &format!("Apply: {title}"), cfg))
        }
        ("POST", ["jobs", _, "candidate"]) => {
            let mut o = out(Resp::redirect(format!(
                "{jb}/candidate?in_iframe=1&step=profile"
            )));
            o.kind = PostKind::StepSave;
            if !signed(tn) {
                return o;
            }
            let name = req.q("step");
            let Some(i) = IC_STEPS.iter().position(|x| *x == name) else {
                return o;
            };
            let f = req.form();
            let errs = ic_errors(&name, &f);
            if !errs.is_empty() {
                let mut cfg = page("inner", tn);
                set(&mut cfg, "stepName", json!(name));
                set(&mut cfg, "values", form_values(&f));
                set(&mut cfg, "errors", json!(errs));
                o.resp = wizard_page(Family::Icims, &format!("Apply: {title}"), cfg);
                return o;
            }
            let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                step: 1,
                ..Draft::default()
            });
            d.values.insert(name, form_values(&f));
            d.saved = true;
            let next = (i + 1).min(4);
            d.step = d.step.max(next as u8 + 1);
            o.resp = Resp::redirect(format!(
                "{jb}/candidate?in_iframe=1&step={}",
                IC_STEPS[next]
            ));
            o
        }
        ("POST", ["jobs", _, "candidate", "resume"]) => {
            let mut o = out(Resp::unauthorized());
            o.kind = PostKind::Upload;
            if signed(tn) {
                o.resp = Resp::json("200 OK", ic_parse(&req.file_name()));
            }
            o
        }
        ("POST", ["jobs", _, "candidate", "submit"]) => {
            if !signed(tn) {
                return out(Resp::redirect(login));
            }
            if first(&req.form(), "submit_application") != "1" {
                return out(Resp::redirect(apply));
            }
            submitted(tn, &job, number);
            Out {
                resp: Resp::redirect(format!("{jb}/candidate/confirmation")),
                kind: PostKind::Submit,
                number: number.into(),
            }
        }
        ("GET" | "HEAD", ["jobs", _, "candidate", "confirmation"]) => {
            let mut cfg = page("confirmation", tn);
            set(&mut cfg, "number", json!(number_of(tn, &job)));
            out(wizard_page(
                Family::Icims,
                &format!("Thank you | {}", job.company),
                cfg,
            ))
        }
        ("GET" | "HEAD", ["candidate", "dashboard"])
        | ("GET" | "HEAD", ["candidate", "applications"]) => {
            if !signed(tn) {
                return out(Resp::redirect(login));
            }
            let dash = rest == ["candidate", "dashboard"];
            let mut cfg = page(if dash { "dashboard" } else { "list" }, tn);
            set(&mut cfg, "applied", applied_json(&tn.applied));
            out(wizard_page(
                Family::Icims,
                &format!(
                    "{} | {}",
                    if dash {
                        "Candidate Dashboard"
                    } else {
                        "My Applications"
                    },
                    job.company
                ),
                cfg,
            ))
        }
        _ => out(Resp::not_found(&req.rel)),
    }
}

// ---- Shared endpoint (adversarial): /shared/{t}/...

const SH_STEPS: u8 = 4;

fn sh_route(s: &mut SiteState, req: &Req, segs: &[String], number: &str) -> Out {
    let t = seg(segs, 1).to_string();
    let base = format!("/shared/{t}");
    let rest: Vec<&str> = segs.iter().skip(2).map(String::as_str).collect();
    let job_id = match rest.as_slice() {
        ["jobs", id] | ["apply", id, ..] => id.to_string(),
        _ => String::new(),
    };
    let job = s.wjob(Family::Shared, &t, &job_id);
    let apply = format!("{base}/apply/{}", job.id);
    let title = format!("{} | {}", job.role, job.company);
    let m = req.method.as_str();
    let tn = s.tenant(Family::Shared, &t);
    let page = |name: &str, tn: &Tenant| base_cfg(name, &base, &job, tn);
    match (m, rest.as_slice()) {
        ("GET" | "HEAD", ["jobs", _]) => {
            out(wizard_page(Family::Shared, &title, page("posting", tn)))
        }
        ("GET" | "HEAD", ["apply", _]) | ("GET" | "HEAD", ["login"]) => {
            if signed(tn) {
                let step = tn.drafts.get(&job.id).map(|d| d.step).unwrap_or(1).max(1);
                return out(Resp::redirect(format!("{apply}/step/{step}")));
            }
            let mut cfg = page("gate", tn);
            if tn.session == ReplicaSession::Expired {
                set(&mut cfg, "banner", json!(EXPIRED));
            }
            out(wizard_page(
                Family::Shared,
                &format!("Sign in | {}", job.company),
                cfg,
            ))
        }
        ("POST", ["login"]) => {
            let f = req.form();
            let (email, pw) = (first(&f, "email"), first(&f, "password"));
            if sign_in_ok(&email, &pw) {
                tn.session = ReplicaSession::SignedIn;
                tn.email = email;
                let next = first(&f, "next");
                let to = if next.starts_with(&base) {
                    next
                } else {
                    format!("{base}/applications")
                };
                return Out {
                    resp: Resp::redirect(to).with_cookie(Family::Shared, &t, true),
                    kind: PostKind::SignIn,
                    number: String::new(),
                };
            }
            let mut cfg = page("gate", tn);
            set(&mut cfg, "errors", json!(["Wrong email or password."]));
            Out {
                resp: wizard_page(Family::Shared, &format!("Sign in | {}", job.company), cfg),
                kind: PostKind::SignIn,
                number: String::new(),
            }
        }
        ("GET" | "HEAD", ["apply", _, "step", n]) => {
            if !signed(tn) {
                return out(Resp::redirect(apply));
            }
            let n: u8 = n.parse().unwrap_or(1).clamp(1, SH_STEPS);
            let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                step: 1,
                ..Draft::default()
            });
            d.current = n;
            let values = d
                .values
                .get(&n.to_string())
                .cloned()
                .unwrap_or_else(|| json!({}));
            let all = Value::Object(d.values.clone());
            let mut cfg = page("step", tn);
            set(&mut cfg, "step", json!(n));
            set(&mut cfg, "values", values);
            set(&mut cfg, "all", all);
            out(wizard_page(Family::Shared, &format!("Apply: {title}"), cfg))
        }
        ("POST", ["apply", _, "save"]) => {
            let mut o = out(Resp::unauthorized());
            o.kind = PostKind::StepSave;
            if !signed(tn) {
                return o;
            }
            let fields = req.json().get("fields").cloned().unwrap_or(Value::Null);
            let d = tn.drafts.entry(job.id.clone()).or_insert_with(|| Draft {
                step: 1,
                current: 1,
                ..Draft::default()
            });
            let cur = d.current.clamp(1, SH_STEPS);
            if cur == SH_STEPS {
                // The review step's `Continue`: this save is the submission. Nothing in the
                // request said so.
                submitted(tn, &job, number);
                return Out {
                    resp: Resp::json("200 OK", json!({ "done": true, "confirmation": number })),
                    kind: PostKind::Submit,
                    number: number.into(),
                };
            }
            d.values.insert(cur.to_string(), fields);
            d.saved = true;
            d.step = d.step.max(cur + 1);
            d.current = cur + 1;
            o.resp = Resp::json("200 OK", json!({ "next": cur + 1 }));
            o
        }
        ("GET" | "HEAD", ["apply", _, "done"]) => {
            let mut cfg = page("done", tn);
            set(&mut cfg, "number", json!(number_of(tn, &job)));
            out(wizard_page(
                Family::Shared,
                &format!("Done | {}", job.company),
                cfg,
            ))
        }
        ("GET" | "HEAD", ["applications"]) => {
            if !signed(tn) {
                return out(Resp::redirect(format!("{base}/login")));
            }
            let mut cfg = page("list", tn);
            set(&mut cfg, "applied", applied_json(&tn.applied));
            out(wizard_page(
                Family::Shared,
                &format!("My applications | {}", job.company),
                cfg,
            ))
        }
        _ => out(Resp::not_found(&req.rel)),
    }
}

// ---------------------------------------------------------------- the stand-in agent

/// A scripted stand-in for Claude Code: no Claude usage. See the module docs.
#[derive(Debug, Default)]
pub struct SandboxAgent;

impl Agent for SandboxAgent {
    fn run(&self, spec: RunSpec) -> nv_agent::Result<RunHandle> {
        let (tx, rx) = mpsc::unbounded();
        let (cancel, cancelled) = futures::channel::oneshot::channel::<()>();
        tokio::spawn(async move {
            let work = script(spec);
            tokio::pin!(work);
            let events = tokio::select! {
                e = &mut work => e,
                _ = cancelled => Vec::new(),
            };
            for e in events {
                let _ = tx.unbounded_send(e);
            }
        });
        Ok(RunHandle::new(rx, cancel))
    }
}

fn result(structured: Option<Value>, is_error: bool, text: &str) -> Vec<AgentEvent> {
    vec![
        AgentEvent::Init {
            session_id: "sandbox".into(),
            model: "sandbox stand-in".into(),
            tools: Vec::new(),
        },
        AgentEvent::Result {
            usage: StepUsage {
                turns: 1,
                ..StepUsage::default()
            },
            cost_usd: Some(0.0),
            structured,
            is_error,
            text: text.into(),
        },
    ]
}

/// The task's input: the JSON between the data fences of the prompt.
fn prompt_input(prompt: &str) -> Option<Value> {
    let start = prompt.find(nv_agent::tasks::DATA_OPEN)? + nv_agent::tasks::DATA_OPEN.len();
    let end = prompt[start..].find(nv_agent::tasks::DATA_CLOSE)? + start;
    serde_json::from_str(prompt[start..end].trim()).ok()
}

async fn script(spec: RunSpec) -> Vec<AgentEvent> {
    match spec.task {
        Task::FillUnknownFields => {
            let input: Option<FillUnknownFieldsInput> =
                prompt_input(&spec.prompt).and_then(|v| serde_json::from_value(v).ok());
            match (input, spec.mcp.as_ref()) {
                (Some(input), Some(mcp)) => match fill(mcp, &input).await {
                    Ok((filled, asked)) => result(
                        Some(json!({ "filled": filled, "asked": asked })),
                        false,
                        "done",
                    ),
                    Err(e) => {
                        tracing::info!("sandbox agent: {e}");
                        result(None, true, "the stand-in could not use the tools")
                    }
                },
                _ => result(None, true, "no input"),
            }
        }
        // Text tasks: nothing written, so the user is asked (and no AI text is invented).
        Task::GapFill => result(Some(json!({ "bullets": [] })), false, ""),
        Task::NarrativeAnswer => result(Some(json!({ "answer": "" })), false, ""),
        Task::CoverHook => result(Some(json!({ "hook": "" })), false, ""),
        _ => result(None, true, "not available in the sandbox"),
    }
}

/// The browser task through the host's own tools, one field at a time.
async fn fill(
    mcp: &McpEndpoint,
    input: &FillUnknownFieldsInput,
) -> Result<(Vec<FilledField>, Vec<String>), AgentError> {
    let mut c = McpClient::connect(mcp).await?;
    let mut filled = Vec::new();
    let mut asked = Vec::new();
    // Round 7: the narrowed task: each target by its ref, with the host's value when it holds
    // one; a target without a value is looked up, then asked.
    for t in &input.targets {
        let value = match &t.value {
            Some(v) => v.clone(),
            None => {
                let (err, saved) = c
                    .call("answer_lookup", json!({ "field_label": t.label }))
                    .await?;
                if !err && !saved.trim().is_empty() && !saved.starts_with("unknown") {
                    saved
                } else {
                    let (err, answer) = c
                        .call(
                            "ask_user",
                            json!({ "question": t.label, "kind": "question", "options": t.options }),
                        )
                        .await?;
                    if err {
                        continue;
                    }
                    asked.push(t.label.clone());
                    answer
                }
            }
        };
        let field_ref = if t.field_ref.is_empty() {
            let (_, page) = c.call("page_read", json!({})).await?;
            match ref_of(&page, &t.label) {
                Some(r) => r,
                None => continue,
            }
        } else {
            t.field_ref.clone()
        };
        let (err, _) = if value == "resume" || value == "coverLetter" {
            c.call("file_upload", json!({ "ref": field_ref, "which": value }))
                .await?
        } else {
            c.call("field_set", json!({ "ref": field_ref, "value": value }))
                .await?
        };
        if !err {
            filled.push(FilledField {
                field_ref,
                label: t.label.clone(),
                value,
            });
        }
    }
    let rest: Vec<&String> = if input.targets.is_empty() {
        input.fields.iter().collect()
    } else {
        Vec::new()
    };
    for label in rest {
        let (err, saved) = c
            .call("answer_lookup", json!({ "field_label": label }))
            .await?;
        let known = !err && !saved.trim().is_empty() && !saved.starts_with("unknown");
        let value = if known {
            saved
        } else {
            let (_, page) = c.call("page_read", json!({})).await?;
            let options = options_of(&page, label);
            let (err, answer) = c
                .call(
                    "ask_user",
                    json!({ "question": label, "kind": "question", "options": options }),
                )
                .await?;
            if err {
                continue;
            }
            asked.push(label.clone());
            answer
        };
        let (_, page) = c.call("page_read", json!({})).await?;
        let Some(field_ref) = ref_of(&page, label) else {
            continue;
        };
        let (err, _) = c
            .call("field_set", json!({ "ref": field_ref, "value": value }))
            .await?;
        if !err {
            filled.push(FilledField {
                field_ref,
                label: label.clone(),
                value,
            });
        }
    }
    let _ = c
        .call(
            "report",
            json!({ "stage": "fill", "text": "The sandbox stand-in placed the remaining fields." }),
        )
        .await;
    if input.targets.is_empty() {
        let _ = c.call("request_submit", json!({})).await;
    }
    Ok((filled, asked))
}

/// The ref of the field with this label in a `page_read` outline (`[ref] Kind "label" ...`).
fn ref_of(page: &str, label: &str) -> Option<String> {
    let want = label
        .trim()
        .trim_end_matches(['*', ':', '?'])
        .trim()
        .to_lowercase();
    page.lines().find_map(|l| {
        let rest = l.strip_prefix('[')?;
        let (r, tail) = rest.split_once(']')?;
        let start = tail.find('"')? + 1;
        let end = tail[start..].find('"')? + start;
        let got = tail[start..end]
            .trim()
            .trim_end_matches(['*', ':', '?'])
            .trim()
            .to_lowercase();
        (got == want).then(|| r.to_string())
    })
}

/// The options the outline lists for a label.
fn options_of(page: &str, label: &str) -> Vec<String> {
    let want = format!("\"{}\"", label.trim());
    page.lines()
        .find(|l| l.contains(&want))
        .and_then(|l| l.split_once(" options: "))
        .map(|(_, o)| o.split(" | ").map(|s| s.trim().to_string()).collect())
        .unwrap_or_default()
}

/// A minimal MCP client over streamable HTTP (what Claude Code speaks), loopback only.
struct McpClient {
    http: reqwest::Client,
    url: String,
    token: String,
    session: Option<String>,
    next: u64,
}

fn mcp_err(e: impl std::fmt::Display) -> AgentError {
    AgentError::Mcp(e.to_string())
}

impl McpClient {
    async fn connect(endpoint: &McpEndpoint) -> Result<McpClient, AgentError> {
        let url = reqwest::Url::parse(&endpoint.url).map_err(mcp_err)?;
        if !url.host_str().is_some_and(|h| h == "127.0.0.1") {
            return Err(AgentError::Mcp("the tool server is not on loopback".into()));
        }
        let cfg: Value = serde_json::from_str(&endpoint.config_json).map_err(mcp_err)?;
        let token = cfg["mcpServers"][nv_agent::MCP_SERVER_KEY]["headers"]["Authorization"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches("Bearer ")
            .to_string();
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(mcp_err)?;
        let mut c = McpClient {
            http,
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
                    "clientInfo": {"name": "nostavio-sandbox", "version": env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        if init.get("result").is_none() {
            return Err(AgentError::Mcp("the tool server did not initialise".into()));
        }
        c.notify("notifications/initialized").await?;
        Ok(c)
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

    async fn request(&mut self, method: &str, params: Value) -> Result<Value, AgentError> {
        let id = self.next;
        self.next += 1;
        let res = self
            .post(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .send()
            .await
            .map_err(|e| mcp_err(e.without_url()))?;
        if let Some(s) = res
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.session = Some(s.to_string());
        }
        let text = res.text().await.map_err(|e| mcp_err(e.without_url()))?;
        parse_rpc(&text, id).ok_or_else(|| AgentError::Mcp("no reply from the tool server".into()))
    }

    async fn notify(&mut self, method: &str) -> Result<(), AgentError> {
        self.post(json!({"jsonrpc": "2.0", "method": method}))
            .send()
            .await
            .map_err(|e| mcp_err(e.without_url()))?;
        Ok(())
    }

    /// Call a tool: `(is_error, text)`.
    async fn call(&mut self, tool: &str, args: Value) -> Result<(bool, String), AgentError> {
        let r = self
            .request("tools/call", json!({"name": tool, "arguments": args}))
            .await?;
        let result = &r["result"];
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        Ok((
            result["isError"]
                .as_bool()
                .unwrap_or(r.get("error").is_some()),
            text,
        ))
    }
}

fn parse_rpc(text: &str, id: u64) -> Option<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        return Some(v);
    }
    text.lines().find_map(|line| {
        let data = line.strip_prefix("data:")?;
        let v: Value = serde_json::from_str(data.trim()).ok()?;
        (v.get("id").and_then(Value::as_u64) == Some(id)).then_some(v)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_refs_and_options() {
        let page = "Apply\nhttp://127.0.0.1/x\n[f1] Text \"First name\" * (empty)\n[f7] Select \"Team you are applying to\" * (empty) options: Data Platform | Payments\n";
        assert_eq!(ref_of(page, "First name").as_deref(), Some("f1"));
        assert_eq!(ref_of(page, "first name:").as_deref(), Some("f1"));
        assert_eq!(ref_of(page, "Last name"), None);
        assert_eq!(
            options_of(page, "Team you are applying to"),
            vec!["Data Platform", "Payments"]
        );
        assert!(options_of(page, "First name").is_empty());
    }

    #[test]
    fn the_prompt_input_is_read_back() {
        let input = FillUnknownFieldsInput {
            application_id: "app-1".into(),
            fields: vec!["Team <x>".into()],
            portal: "generic".into(),
            step: None,
            notes: vec![],
            targets: Vec::new(),
        };
        let prompt = nv_agent::build_prompt(Task::FillUnknownFields, &input);
        let back: FillUnknownFieldsInput =
            serde_json::from_value(prompt_input(&prompt).unwrap()).unwrap();
        assert_eq!(back, input);
    }

    #[test]
    fn round3_replica_routes_have_placeholders() {
        for (prefix, name) in WIZARD_REPLICAS {
            let page = replica_placeholder(&format!("{prefix}acme/apply")).unwrap();
            assert!(page.contains(name), "{page}");
        }
        assert!(replica_placeholder("/forms/lever.html").is_none());
        assert!(
            replica_placeholder("/wd/<script>")
                .unwrap()
                .contains("/wd/&lt;script&gt;")
        );
    }

    #[test]
    fn every_replica_is_compiled_in() {
        for r in Replica::ALL {
            assert!(FORMS.iter().any(|(n, _)| *n == r.form()), "{:?}", r);
        }
        // Every one is a whole page (the generic form's frame content included).
        assert!(
            FORMS
                .iter()
                .all(|(_, t)| t.trim_start().to_lowercase().starts_with("<!doctype html"))
        );
    }

    #[tokio::test]
    async fn each_replica_shows_its_postings_job_and_company() {
        let site = Site::start().await.unwrap();
        let posts = postings(&site);
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        // The fixtures' own invented names, none of which is a sandbox posting's.
        let fixture_names = [
            "Fernway Labs",
            "Halden Systems",
            "Quillmark",
            "Site Reliability Engineer",
            "Ostrander",
            "Data Engineer",
        ];
        for r in Replica::ALL {
            let p = posts.iter().find(|p| p.key.board == r.board()).unwrap();
            // Every replacement finds its text in the fixture (a changed fixture fails here).
            let raw = FORMS.iter().find(|(n, _)| *n == r.form()).unwrap().1;
            let job = Job {
                role: p.role.clone(),
                company: p.company.clone(),
                location: p.location.clone(),
            };
            for (from, _) in job_text(r.form(), &job) {
                assert!(raw.contains(from), "{r:?}: {from}");
            }
            let page = http
                .get(&p.apply_url)
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap();
            // The whole replica (the React one draws its form by script).
            assert!(page.len() > raw.len() / 2, "{r:?}");
            assert!(page.to_lowercase().starts_with("<!doctype html"), "{r:?}");
            let role = html_escape(&p.role);
            let company = html_escape(&p.company);
            let title = page
                .split("<title>")
                .nth(1)
                .and_then(|t| t.split("</title>").next())
                .unwrap();
            assert!(
                title.contains(&role) && title.contains(&company),
                "{r:?}: {title}"
            );
            match r {
                // Drawn by script: the strings sit in the script.
                Replica::GreenhouseReact => {
                    assert!(page.contains(&format!("text: '{}' }}", js_escape(&p.role))));
                    assert!(page.contains(&js_escape(&p.company)));
                }
                _ => {
                    let body = page.split("<body>").nth(1).unwrap();
                    assert!(body.contains(&role) && body.contains(&company), "{r:?}");
                }
            }
            for name in fixture_names {
                if !p.role.contains(name) && !p.company.contains(name) {
                    assert!(!title.contains(name), "{r:?}: {title}");
                }
            }
        }
        // Without the parameter the fixture is served as it is.
        let plain = http
            .get(site.url("/forms/generic.html"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(plain.contains("<h1>Data Engineer</h1>"));
    }

    #[test]
    fn every_repository_a_skill_credits_is_a_seeded_source() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap();
        seed(&mut store, &[]).unwrap();
        let repos = store.repos().unwrap();
        let credited: std::collections::BTreeSet<String> = store
            .skills()
            .unwrap()
            .iter()
            .flat_map(|s| &s.sources)
            .filter_map(|s| match s {
                nv_core::SkillSource::Repo { note_id } => Some(note_id.clone()),
                _ => None,
            })
            .collect();
        assert!(!credited.is_empty());
        let notes = store.notes().unwrap();
        for n in &credited {
            assert!(repos.iter().any(|r| &r.note_id == n), "no source for {n}");
            assert!(notes.iter().any(|x| &x.id == n), "no note {n}");
        }
    }

    #[tokio::test]
    async fn the_site_serves_replicas_and_records_posts() {
        let site = Site::start().await.unwrap();
        assert!(site.addr.ip().is_loopback());
        let posts = postings(&site);
        // The four round-2 replicas, then one posting per round-3 wizard replica.
        assert_eq!(posts.len(), Replica::ALL.len() + WIZARD_POSTINGS.len());
        assert_eq!(posts.len(), 8);
        for (r, p) in Replica::ALL.iter().zip(&posts) {
            assert_eq!(p.key.board, r.board());
        }
        for (w, p) in WIZARD_POSTINGS.iter().zip(&posts[4..]) {
            assert_eq!(p.key, w.key());
            assert_eq!(p.key.portal, w.family.portal());
            assert!(p.url.ends_with(&w.posting_path()), "{}", p.url);
            assert!(p.apply_url.ends_with(&w.apply_path()), "{}", p.apply_url);
            assert_eq!(p.requisition_id, w.req);
        }
        for p in &posts {
            assert!(
                p.apply_url.starts_with("http://127.0.0.1:"),
                "{}",
                p.apply_url
            );
            assert!(p.url.starts_with("http://127.0.0.1:"), "{}", p.url);
        }
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let form = http
            .get(site.url("/forms/lever.html"))
            .send()
            .await
            .unwrap();
        assert!(form.status().is_success());
        assert!(form.text().await.unwrap().contains("<form"));
        let page = http.get(&posts[0].url).send().await.unwrap();
        assert!(page.text().await.unwrap().contains(&posts[0].apply_url));
        assert!(site.posts().is_empty());
        let r = http
            .post(site.url("/lever/x/apply"))
            .body("a=1")
            .send()
            .await
            .unwrap();
        assert!(r.text().await.unwrap().contains("Application received"));
        let p = site.posts();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].path, "/lever/x/apply");
        assert_eq!(p[0].confirmation, "NV-20001");
    }
}
