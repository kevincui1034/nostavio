//! Helpers for the round-3 wizard tests: a sandbox host (the real pipeline on the loopback
//! replicas, headless Chrome on a temp profile in loopback-only mode, temp data folder) whose
//! browser is wrapped by a [`Recorder`] that writes down every step allowance, every refused
//! password field and every key sent; and a driver that plays the user (approvals, answers,
//! sign-in through the site's own test hook, takeover presses).
//!
//! Everything is fictional and on 127.0.0.1. No Claude Code runs (the sandbox's stand-in agent,
//! or a scripted one), no real site is opened, the real data folder is never used.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)] // test helpers

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::BoxFuture;
use nv_browser::{
    Browser, BrowserError, BrowserEvent, FillReport, FillValue, FormOutline, GatePolicy, PageInput,
    PageText, TabId,
};
use nv_core::wizard::StepOutline;
use nv_core::{AppStatus, Application, NeedKind, Portal, TenantTrust};
use nv_host::run::chrome::{LaunchSpec, LazyChrome};
use nv_host::sandbox::{Family, SandboxOptions, Site, WizardPosting};
use nv_host::{BrowserChoice, HostConfig, Inject, RunningHost, Tuning, start_with};
use nv_proto::*;

pub const LIMIT: Duration = Duration::from_secs(300);

/// At most this many Chromes per test binary at once.
pub static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub fn chrome_available() -> bool {
    match nv_browser::find_chrome() {
        Ok(_) => true,
        Err(_) => {
            eprintln!("SKIPPED: Chrome was not found on this machine");
            false
        }
    }
}

/// One `allow_step` call as the host made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arm {
    pub window: Duration,
    pub max: u32,
}

#[derive(Default, Clone)]
pub struct Log {
    pub arms: Vec<Arm>,
    /// `set_field` calls the browser refused as a password field.
    pub password_sets: u32,
    /// Keys sent to a page (takeover input), as named.
    pub keys: Vec<String>,
    pub submit_allows: u32,
    pub sets: u32,
    pub clicks: u32,
}

/// The real browser (a lazily started headless Chrome, loopback only) with a log.
pub struct Recorder {
    pub inner: Arc<LazyChrome>,
    pub log: Mutex<Log>,
}

impl Recorder {
    /// A copy of the log so far.
    pub fn snapshot(&self) -> Log {
        self.log.lock().unwrap().clone()
    }

    pub fn arms(&self) -> Vec<Arm> {
        self.log.lock().unwrap().arms.clone()
    }
}

impl Browser for Recorder {
    fn open<'a>(&'a self, a: &'a str, url: &'a str) -> BoxFuture<'a, nv_browser::Result<TabId>> {
        assert!(url.starts_with("http://127.0.0.1:"), "only loopback: {url}");
        self.inner.open(a, url)
    }
    fn read_form<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<FormOutline>> {
        self.inner.read_form(tab)
    }
    fn fill_known<'a>(
        &'a self,
        tab: &'a TabId,
        portal: Portal,
        values: Vec<FillValue>,
    ) -> BoxFuture<'a, nv_browser::Result<FillReport>> {
        self.inner.fill_known(tab, portal, values)
    }
    fn set_field<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            self.log.lock().unwrap().sets += 1;
            let r = self.inner.set_field(tab, field_ref, value).await;
            if matches!(r, Err(BrowserError::PasswordField(_))) {
                self.log.lock().unwrap().password_sets += 1;
            }
            r
        })
    }
    fn upload<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        file: nv_browser::PreparedFile,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.upload(tab, field_ref, file)
    }
    fn click<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.log.lock().unwrap().clicks += 1;
        self.inner.click(tab, field_ref)
    }
    fn allow_submit<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.log.lock().unwrap().submit_allows += 1;
        self.inner.allow_submit(tab)
    }
    fn start_screencast<'a>(
        &'a self,
        tab: &'a TabId,
        w: u32,
        h: u32,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.start_screencast(tab, w, h)
    }
    fn stop_screencast<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.stop_screencast(tab)
    }
    fn input<'a>(
        &'a self,
        tab: &'a TabId,
        input: PageInput,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        if let PageInput::Key { key, .. } = &input {
            self.log.lock().unwrap().keys.push(key.clone());
        }
        self.inner.input(tab, input)
    }
    fn handle_dialog<'a>(
        &'a self,
        tab: &'a TabId,
        accept: bool,
        prompt_text: Option<String>,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.handle_dialog(tab, accept, prompt_text)
    }
    fn close<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.close(tab)
    }
    fn subscribe(&self) -> mpsc::UnboundedReceiver<BrowserEvent> {
        self.inner.subscribe()
    }
    fn page_text<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<PageText>> {
        self.inner.page_text(tab)
    }
    fn tab_for(&self, application_id: &str) -> Option<TabId> {
        self.inner.tab_for(application_id)
    }
    fn set_gate_policy<'a>(
        &'a self,
        tab: &'a TabId,
        policy: GatePolicy,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.set_gate_policy(tab, policy)
    }
    fn allow_step<'a>(
        &'a self,
        tab: &'a TabId,
        window: Duration,
        max_requests: u32,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.log.lock().unwrap().arms.push(Arm {
            window,
            max: max_requests,
        });
        self.inner.allow_step(tab, window, max_requests)
    }
    fn read_step<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<StepOutline>> {
        self.inner.read_step(tab)
    }
    fn focus_is_control<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<bool>> {
        self.inner.focus_is_control(tab)
    }
}

/// The gate's events on every tab, counted.
#[derive(Default, Debug, Clone)]
pub struct GateCount {
    pub step_passed: Vec<String>,
    pub step_blocked: Vec<String>,
    pub submit_blocked: Vec<String>,
    pub submit_allowed: Vec<String>,
}

pub struct Rig {
    pub host: Option<RunningHost>,
    pub client: Client,
    pub site: Arc<Site>,
    pub rec: Arc<Recorder>,
    pub gate: Arc<Mutex<GateCount>>,
    pub dir: PathBuf,
    _events: EventStream,
    /// Ends what still runs on this rig's Chrome profile (ours only), also when a test fails.
    _end_chrome: EndChrome,
    _temp: Option<tempfile::TempDir>,
}

pub struct EndChrome(pub PathBuf);

impl Drop for EndChrome {
    fn drop(&mut self) {
        let _ = nv_browser::kill_profile_processes(&self.0);
    }
}

/// The driver's decisions (kinds and labels, never values) on the test's output.
pub fn trace() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("NV_TEST_LOG").unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("nv_host::run::wizard=debug,nv_host=info")
            }),
        )
        .with_test_writer()
        .try_init();
}

pub fn quick() -> Tuning {
    Tuning {
        queue_tick: Duration::from_millis(250),
        submit_signal_timeout: Duration::from_secs(20),
        confirm_timeout: Duration::from_secs(30),
        user_submit_timeout: Duration::from_secs(120),
        feed_interval: Duration::ZERO,
        feed_stale: Duration::from_secs(3600),
        status_refresh: Duration::from_secs(3600),
        max_parked: 5,
    }
}

/// A sandbox host on `dir` (fresh, or an earlier rig's for a restart), its browser recorded.
pub async fn host_on(
    dir: &Path,
    agent: Option<Arc<dyn nv_agent::Agent>>,
) -> (RunningHost, Arc<Recorder>) {
    let chrome = Arc::new(LazyChrome::new(LaunchSpec {
        exe: None,
        profile_dir: dir.join("chrome-profile"),
        headless: true,
        loopback_only: true,
    }));
    let rec = Arc::new(Recorder {
        inner: chrome,
        log: Mutex::new(Log::default()),
    });
    let host = start_with(
        HostConfig {
            data_dir: Some(dir.to_path_buf()),
            sandbox: Some(SandboxOptions {
                headless: true,
                ..Default::default()
            }),
            ..HostConfig::default()
        },
        Inject {
            agent,
            browser: Some(BrowserChoice::Custom(rec.clone())),
            tuning: Some(quick()),
            ..Inject::default()
        },
    )
    .await
    .unwrap();
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    // Test-only fast mode: the pacing waits are zero (sandbox only).
    host.ctx
        .store()
        .unwrap()
        .kv_set(nv_host::run::wizard::FAST_KV, "1")
        .unwrap();
    (host, rec)
}

pub async fn connect(host: &RunningHost) -> (Client, EventStream) {
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap()
}

fn count_gate(rec: &Recorder) -> Arc<Mutex<GateCount>> {
    let gate = Arc::new(Mutex::new(GateCount::default()));
    let g = gate.clone();
    let mut rx = rec.subscribe();
    tokio::spawn(async move {
        while let Some(e) = rx.next().await {
            let mut c = g.lock().unwrap();
            match e {
                BrowserEvent::StepPassed { path_shape, .. } => c.step_passed.push(path_shape),
                BrowserEvent::StepBlocked { url, .. } => c.step_blocked.push(url),
                BrowserEvent::SubmitBlocked { url, .. } => c.submit_blocked.push(url),
                BrowserEvent::SubmitAllowed { url, .. } => c.submit_allowed.push(url),
                _ => {}
            }
        }
    });
    gate
}

impl Rig {
    pub async fn start(agent: Option<Arc<dyn nv_agent::Agent>>) -> Rig {
        trace();
        let temp = tempfile::Builder::new()
            .prefix("nv-wizard-test-")
            .tempdir()
            .unwrap();
        let dir = temp.path().to_path_buf();
        let (host, rec) = host_on(&dir, agent).await;
        let site = host.sandbox_site.clone().unwrap();
        let (client, events) = connect(&host).await;
        let gate = count_gate(&rec);
        let end = EndChrome(dir.join("chrome-profile"));
        Rig {
            host: Some(host),
            client,
            site,
            rec,
            gate,
            dir,
            _events: events,
            _end_chrome: end,
            _temp: Some(temp),
        }
    }

    pub fn host(&self) -> &RunningHost {
        self.host.as_ref().unwrap()
    }

    /// Stop the host (as a crash would leave things: nothing settled), keeping the site.
    pub async fn stop_host(&mut self) {
        let host = self.host.take().unwrap();
        let weak = Arc::downgrade(&host.ctx);
        self.client.close();
        host.shutdown().await;
        self.rec.inner.shutdown().await;
        let start = Instant::now();
        while weak.strong_count() > 0 && start.elapsed() < Duration::from_secs(10) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Start a new host on the same data folder and the same replica site.
    pub async fn restart(&mut self, agent: Option<Arc<dyn nv_agent::Agent>>) {
        self.site.reuse_for_next_start();
        let (host, rec) = host_on(&self.dir, agent).await;
        assert_eq!(host.sandbox_site.as_ref().unwrap().addr, self.site.addr);
        let (client, events) = connect(&host).await;
        self.gate = count_gate(&rec);
        self.rec = rec;
        self.client = client;
        self._events = events;
        self.host = Some(host);
    }

    pub async fn finish(mut self) {
        self.stop_host().await;
        let left =
            nv_browser::profile_processes(&self.dir.join("chrome-profile")).unwrap_or_default();
        assert!(left.is_empty(), "Chrome left on the profile: {left:?}");
    }

    pub fn app(&self, id: &str) -> Application {
        self.host()
            .ctx
            .store()
            .unwrap()
            .application(id)
            .unwrap()
            .unwrap()
    }

    /// Test seam (supervised first run): record an earlier application on this family's
    /// company site, submitted with its confirmation captured, as a watched run leaves it. Only
    /// then may the site's switches be turned on (`sessions.set_trust`); the rule itself is
    /// unchanged. Its posting is another requisition on the same site, so the family's own
    /// posting can still be added.
    pub fn qualify(&self, family: Family) {
        let w = WizardPosting::of(family);
        let key = nv_core::PostingKey::new(family.portal(), w.key_board, "watched-before");
        let at = nv_core::Timestamp::from_unix(1_700_000_000);
        let app = Application {
            id: format!("app-watched-{}", w.tenant),
            posting: key,
            company: "Earlier run".into(),
            role: "Earlier role".into(),
            status: nv_core::AppStatus::Submitted,
            proof: Some(nv_core::Proof {
                confirmation_id: Some("W-1".into()),
                submitted_at: at,
                host: "127.0.0.1".into(),
                resume_file: "resume.pdf".into(),
                answers: Vec::new(),
                fingerprint: "watched".into(),
                headline: "Application received".into(),
                signal: nv_core::ConfirmSignal::Page,
            }),
            created: at,
            updated: at,
            ..Application::default()
        };
        assert_eq!(
            nv_core::portal::tenant_of_key(&app.posting).as_deref(),
            Some(w.tenant),
            "the earlier run is on the family's company site"
        );
        self.host()
            .ctx
            .store()
            .unwrap()
            .upsert_application(&app)
            .unwrap();
    }

    pub async fn set_trust(
        &self,
        family: Family,
        trust: TenantTrust,
    ) -> Result<nv_core::PortalSession, ClientError> {
        let w = WizardPosting::of(family);
        self.client
            .call::<methods::SessionsSetTrust>(SessionTrustParams {
                portal: family.portal(),
                tenant: w.tenant.into(),
                trust,
            })
            .await
    }

    /// Add the family's sandbox posting (as from the Jobs page).
    pub async fn add(&self, family: Family) -> String {
        let key = WizardPosting::of(family).key();
        let added = self
            .client
            .call::<methods::AppsAddPosting>(AddPostingParams {
                keys: vec![key.clone()],
                source: nv_core::AppSource::Jobs,
            })
            .await
            .unwrap();
        assert!(added.rejected.is_empty(), "{:?}", added.rejected);
        added.added[0].id.clone()
    }

    /// Poll until `pred`, playing the user's part on the way: approve the résumé version,
    /// answer questions and consents with fictional answers. Panics on a stop or after LIMIT.
    pub async fn until(
        &self,
        id: &str,
        what: &str,
        pred: impl Fn(&Application) -> bool,
    ) -> Application {
        let start = Instant::now();
        let mut asked: std::collections::HashMap<String, u32> = Default::default();
        let mut answered: std::collections::HashSet<String> = Default::default();
        loop {
            let a = self.app(id);
            if pred(&a) {
                return a;
            }
            assert!(
                start.elapsed() < LIMIT,
                "timed out waiting for {what}: {:?}/{:?} needs {:?}\n{}",
                a.status,
                a.stage,
                a.needs
                    .iter()
                    .map(|n| (n.kind, n.prompt.clone()))
                    .collect::<Vec<_>>(),
                log_of(&a)
            );
            if matches!(a.status, AppStatus::Stopped) {
                panic!(
                    "stopped while waiting for {what}: {:?}\n{}",
                    a.stop_reason,
                    log_of(&a)
                );
            }
            for n in &a.needs {
                match n.kind {
                    NeedKind::ApproveVersion => {
                        let _ = self
                            .client
                            .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                                application_id: a.id.clone(),
                                version_id: n.version_id.clone().or(a.version_id.clone()).unwrap(),
                            })
                            .await;
                    }
                    NeedKind::Question | NeedKind::Consent if answered.insert(n.id.clone()) => {
                        let times = asked.entry(n.prompt.clone()).or_insert(0);
                        *times += 1;
                        assert!(
                            *times <= 4,
                            "asked {:?} {} times
{}",
                            n.prompt,
                            times,
                            log_of(&a)
                        );
                        let value = if n.kind == NeedKind::Consent {
                            nv_core::CONSENT_AGREE.to_string()
                        } else {
                            answer_for(n)
                        };
                        eprintln!(
                            "[user] {:?} {:?} options {:?} -> {:?}",
                            n.kind, n.prompt, n.options, value
                        );
                        let _ = self
                            .client
                            .call::<methods::AppsAnswer>(AnswerParams {
                                application_id: a.id.clone(),
                                need_id: n.id.clone(),
                                value,
                                save: false,
                            })
                            .await;
                    }
                    _ => {}
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    pub async fn answer(&self, id: &str, need_id: &str, value: &str) {
        self.client
            .call::<methods::AppsAnswer>(AnswerParams {
                application_id: id.into(),
                need_id: need_id.into(),
                value: value.into(),
                save: false,
            })
            .await
            .unwrap();
    }

    pub async fn approve_submit(&self, id: &str) {
        self.client
            .call::<methods::AppsApproveSubmit>(AppIdParams {
                application_id: id.into(),
            })
            .await
            .unwrap();
    }

    /// The user's own press during takeover: take the tab over, press the mouse (the host
    /// refreshes its takeover step allowance before the press reaches the page), press the
    /// control whose label is one of `labels` with the same trusted pointer click, wait for the
    /// page, and hand the tab back. Returns the label pressed.
    pub async fn press_as_user(&self, id: &str, labels: &[&str]) -> String {
        self.client
            .call::<methods::TabTakeoverStart>(AppIdParams {
                application_id: id.into(),
            })
            .await
            .unwrap();
        let tab = self.host().ctx.services.runloop.tab_for(id).unwrap();
        let o = self.rec.read_step(&tab).await.unwrap();
        let c = labels
            .iter()
            .find_map(|l| o.controls.iter().find(|c| c.label == *l && c.enabled))
            .unwrap_or_else(|| panic!("none of {labels:?} in {:?}", o.controls))
            .clone();
        for input in [
            TabInput::MouseDown {
                x: 1.0,
                y: 1.0,
                button: MouseButton::Left,
                clicks: 1,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            },
            TabInput::MouseUp {
                x: 1.0,
                y: 1.0,
                button: MouseButton::Left,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            },
        ] {
            self.client
                .call::<methods::TabInput>(TabInputParams {
                    application_id: id.into(),
                    input,
                })
                .await
                .unwrap();
        }
        // The press itself (the person's click on the button).
        self.rec.inner.click(&tab, &c.field_ref).await.unwrap();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(8) {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if let Ok(now) = self.rec.read_step(&tab).await
                && !now.busy
                && (now.progress != o.progress || now.url != o.url)
            {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.client
            .call::<methods::TabTakeoverEnd>(AppIdParams {
                application_id: id.into(),
            })
            .await
            .unwrap();
        c.label
    }

    pub fn set_hold(&self, point: &str) {
        self.host()
            .ctx
            .store()
            .unwrap()
            .kv_set(nv_host::run::wizard::HOLD_KV, point)
            .unwrap();
    }

    pub fn gate(&self) -> GateCount {
        self.gate.lock().unwrap().clone()
    }
}

pub fn need(a: &Application, kind: NeedKind) -> Option<nv_core::Need> {
    a.needs.iter().find(|n| n.kind == kind).cloned()
}

/// A fictional answer a person might type for a question the replicas ask.
pub fn answer_for(n: &nv_core::Need) -> String {
    let l = n.prompt.to_lowercase();
    if let Some(first) = n.options.first() {
        let pick = |w: &str| {
            n.options
                .iter()
                .find(|o| o.to_lowercase().contains(w))
                .cloned()
        };
        if l.contains("degree") {
            return pick("bachelor").unwrap_or_else(|| first.clone());
        }
        if l.contains("sponsor") {
            return pick("no").unwrap_or_else(|| first.clone());
        }
        if l.contains("relocat") || l.contains("worked") || l.contains("previously") {
            return pick("no").unwrap_or_else(|| first.clone());
        }
        return n
            .options
            .iter()
            .find(|o| o.eq_ignore_ascii_case("yes"))
            .or_else(|| {
                n.options.iter().find(|o| {
                    o.to_lowercase().contains("decline")
                        || o.to_lowercase().contains("not wish")
                        || o.to_lowercase().contains("not want")
                })
            })
            .unwrap_or(first)
            .clone();
    }
    if l.contains("accept")
        || l.contains("agree")
        || l.starts_with("i have")
        || l.starts_with("i confirm")
    {
        return "Yes".into();
    }
    if l.contains("date") || l.contains("start") {
        return "12/07/2026".into();
    }
    if l.contains("salary") || l.contains("pay") {
        return "150000".into();
    }
    if l.contains("phone") {
        return "555-0100".into();
    }
    if l.contains("name") {
        return "Juno Marsh".into();
    }
    "A fictional answer for the sandbox.".into()
}

pub fn log_of(a: &Application) -> String {
    let skip = a.log.len().saturating_sub(40);
    a.log
        .iter()
        .skip(skip)
        .map(|l| format!("  {}: {}", l.op, l.summary))
        .collect::<Vec<_>>()
        .join("\n")
}
