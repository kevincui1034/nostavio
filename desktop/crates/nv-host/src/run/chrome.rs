//! [`LazyChrome`]: the real browser on the dedicated profile, started on first need and shut
//! down cleanly on exit. It is a [`Browser`] itself, so the host holds it as
//! `ctx.deps.browser` from the start; nothing launches until a method needs a tab.
//!
//! Events: every subscriber gets its own receiver, created at any time (also before Chrome
//! runs); one forwarder per Chrome instance copies its events to all of them.
//!
//! Round 8 (B3): the pins the host records ([`Browser::pin_sites`]) are kept here too, so a pin
//! set before Chrome starts reaches it; and outside the sandbox an apply link whose host is, or
//! resolves to, an address on this PC, its network or a link-local range is refused before
//! Chrome is started or the page opened ([`public_target`]). A headless Chrome outside the
//! sandbox in a debug build is a test's (the real host always shows its window): its loopback
//! replicas are allowed.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::BoxFuture;
use nv_browser::{
    Browser, BrowserError, BrowserEvent, ChromeBrowser, ChromeLaunch, FillReport, FillValue,
    FormOutline, PageInput, PageText, PreparedFile, SitePin, TabId,
};
use nv_core::Portal;
use serde_json::Value;

/// How to launch Chrome.
#[derive(Debug, Clone)]
pub struct LaunchSpec {
    /// `None`: `nv_browser::find_chrome()` at launch time.
    pub exe: Option<PathBuf>,
    pub profile_dir: PathBuf,
    /// Loopback replica tests only; the real host runs a visible window.
    pub headless: bool,
    /// Sandbox mode: Chrome may load nothing but `127.0.0.1` (`open` refuses any other URL,
    /// every other request is failed, and Chrome's own background traffic is off). See
    /// `ChromeBrowser::set_loopback_only`.
    pub loopback_only: bool,
}

type Subscribers = Arc<Mutex<Vec<mpsc::UnboundedSender<BrowserEvent>>>>;

pub struct LazyChrome {
    spec: LaunchSpec,
    running: tokio::sync::Mutex<Option<Arc<ChromeBrowser>>>,
    /// The same browser as `running`, readable without waiting (`tab_for`).
    current: Mutex<Option<Arc<ChromeBrowser>>>,
    subscribers: Subscribers,
    forwarder: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Round 8: the pin recorded per application (handed to Chrome when a tab opens).
    pins: Mutex<HashMap<String, SitePin>>,
}

impl LazyChrome {
    pub fn new(spec: LaunchSpec) -> LazyChrome {
        LazyChrome {
            spec,
            running: tokio::sync::Mutex::new(None),
            current: Mutex::new(None),
            subscribers: Arc::new(Mutex::new(Vec::new())),
            forwarder: Mutex::new(None),
            pins: Mutex::new(HashMap::new()),
        }
    }

    /// Round 8: apply links must be public sites: outside the sandbox, except a test's headless
    /// Chrome in a debug build (its pages are loopback replicas).
    fn public_only(&self) -> bool {
        !self.spec.loopback_only && !(cfg!(debug_assertions) && self.spec.headless)
    }

    pub fn profile_dir(&self) -> &std::path::Path {
        &self.spec.profile_dir
    }

    /// Chrome is running now.
    pub async fn is_running(&self) -> bool {
        self.running.lock().await.is_some()
    }

    /// The running browser, launching it on first use.
    pub async fn get(&self) -> nv_browser::Result<Arc<ChromeBrowser>> {
        let mut slot = self.running.lock().await;
        if let Some(b) = slot.as_ref() {
            return Ok(b.clone());
        }
        let exe = match &self.spec.exe {
            Some(p) => p.clone(),
            None => nv_browser::find_chrome()?,
        };
        std::fs::create_dir_all(&self.spec.profile_dir)?;
        let started = std::time::Instant::now();
        let launch = ChromeLaunch {
            exe,
            profile_dir: self.spec.profile_dir.clone(),
            headless: self.spec.headless,
        };
        let b = if self.spec.loopback_only {
            let extra: Vec<String> = nv_browser::LOOPBACK_ONLY_ARGS
                .iter()
                .map(|s| s.to_string())
                .collect();
            let b = ChromeBrowser::start_with_args(launch, &extra).await?;
            // Before the first tab, so every tab is armed for it.
            b.set_loopback_only(true);
            Arc::new(b)
        } else {
            Arc::new(ChromeBrowser::start(launch).await?)
        };
        tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            headless = self.spec.headless,
            "Chrome started on the dedicated profile"
        );
        let mut rx = b.subscribe();
        let subs = self.subscribers.clone();
        let fwd = tokio::spawn(async move {
            while let Some(e) = rx.next().await {
                if let Ok(mut s) = subs.lock() {
                    s.retain(|tx| tx.unbounded_send(e.clone()).is_ok());
                }
            }
        });
        if let Ok(mut f) = self.forwarder.lock()
            && let Some(old) = f.replace(fwd)
        {
            old.abort();
        }
        *slot = Some(b.clone());
        self.set_current(Some(b.clone()));
        Ok(b)
    }

    fn set_current(&self, b: Option<Arc<ChromeBrowser>>) {
        if let Ok(mut c) = self.current.lock() {
            *c = b;
        }
    }

    /// The running browser, never launching it.
    async fn running(&self) -> nv_browser::Result<Arc<ChromeBrowser>> {
        self.running
            .lock()
            .await
            .clone()
            .ok_or(BrowserError::NoSuchTab)
    }

    /// Evaluate an expression in a tab (the posting text). Only when Chrome already runs;
    /// values are never logged.
    pub async fn eval(&self, tab: &TabId, expression: &str) -> nv_browser::Result<Value> {
        self.running().await?.eval(tab, expression).await
    }

    /// A call failed because the DevTools connection is gone (Chrome crashed or was closed):
    /// forget this instance, so the next call launches Chrome again (or attaches to the one
    /// still running on the profile).
    async fn guard<T>(&self, r: nv_browser::Result<T>) -> nv_browser::Result<T> {
        if matches!(&r, Err(BrowserError::DevTools(m)) if m == "connection closed") {
            let gone = self.running.lock().await.take();
            self.set_current(None);
            if let Ok(mut f) = self.forwarder.lock()
                && let Some(h) = f.take()
            {
                h.abort();
            }
            if gone.is_some() {
                tracing::warn!(
                    "the DevTools connection to Chrome closed; it starts again on next use"
                );
            }
        }
        r
    }

    /// Close every tab and the browser. Waits briefly for calls in flight; whatever still runs
    /// on the profile afterwards is killed.
    pub async fn shutdown(&self) {
        let taken = self.running.lock().await.take();
        self.set_current(None);
        if let Ok(mut f) = self.forwarder.lock()
            && let Some(h) = f.take()
        {
            h.abort();
        }
        let Some(mut arc) = taken else { return };
        for _ in 0..40 {
            match Arc::try_unwrap(arc) {
                Ok(b) => {
                    if let Err(e) = b.shutdown().await {
                        tracing::warn!("Chrome shutdown: {e}");
                    }
                    return;
                }
                Err(still) => {
                    arc = still;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
        drop(arc);
        let dir = self.spec.profile_dir.clone();
        let _ = tokio::task::spawn_blocking(move || nv_browser::kill_profile_processes(&dir)).await;
        tracing::warn!("Chrome was busy at shutdown; its processes were ended");
    }
}

impl Browser for LazyChrome {
    fn open<'a>(
        &'a self,
        application_id: &'a str,
        url: &'a str,
    ) -> BoxFuture<'a, nv_browser::Result<TabId>> {
        Box::pin(async move {
            // The sandbox's own check, before Chrome is even started (the browser refuses
            // the same URLs again, and fails every request off 127.0.0.1).
            if self.spec.loopback_only && !nv_browser::loopback_url(url) {
                tracing::error!("sandbox: refused to open a page off this PC");
                return Err(BrowserError::DevTools(
                    "sandbox: only pages on 127.0.0.1 can be opened".into(),
                ));
            }
            if self.public_only() {
                public_target(url).await?;
            }
            let b = self.get().await?;
            let pin = self
                .pins
                .lock()
                .ok()
                .and_then(|p| p.get(application_id).cloned());
            if let Some(pin) = pin {
                b.pin_sites(application_id, pin);
            }
            let r = b.open(application_id, url).await;
            self.guard(r).await
        })
    }

    fn read_form<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<FormOutline>> {
        Box::pin(async move {
            let r = self.get().await?.read_form(tab).await;
            self.guard(r).await
        })
    }

    fn fill_known<'a>(
        &'a self,
        tab: &'a TabId,
        portal: Portal,
        values: Vec<FillValue>,
    ) -> BoxFuture<'a, nv_browser::Result<FillReport>> {
        Box::pin(async move {
            let r = self.get().await?.fill_known(tab, portal, values).await;
            self.guard(r).await
        })
    }

    fn set_field<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self.get().await?.set_field(tab, field_ref, value).await;
            self.guard(r).await
        })
    }

    fn upload<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        file: PreparedFile,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self.get().await?.upload(tab, field_ref, file).await;
            self.guard(r).await
        })
    }

    fn click<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self.get().await?.click(tab, field_ref).await;
            self.guard(r).await
        })
    }

    fn allow_submit<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self.get().await?.allow_submit(tab).await;
            self.guard(r).await
        })
    }

    fn start_screencast<'a>(
        &'a self,
        tab: &'a TabId,
        max_width: u32,
        max_height: u32,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self
                .get()
                .await?
                .start_screencast(tab, max_width, max_height)
                .await;
            self.guard(r).await
        })
    }

    fn stop_screencast<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self.get().await?.stop_screencast(tab).await;
            self.guard(r).await
        })
    }

    fn input<'a>(
        &'a self,
        tab: &'a TabId,
        input: PageInput,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self.get().await?.input(tab, input).await;
            self.guard(r).await
        })
    }

    fn handle_dialog<'a>(
        &'a self,
        tab: &'a TabId,
        accept: bool,
        prompt_text: Option<String>,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let b = self.get().await?;
            let r = Browser::handle_dialog(b.as_ref(), tab, accept, prompt_text).await;
            self.guard(r).await
        })
    }

    fn close<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            // Closing never launches Chrome.
            let b = self.running.lock().await.clone();
            match b {
                Some(b) => b.close(tab).await,
                None => Err(BrowserError::NoSuchTab),
            }
        })
    }

    fn subscribe(&self) -> mpsc::UnboundedReceiver<BrowserEvent> {
        let (tx, rx) = mpsc::unbounded();
        if let Ok(mut s) = self.subscribers.lock() {
            s.push(tx);
        }
        rx
    }

    fn page_text<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<PageText>> {
        Box::pin(async move {
            // Reading a page never launches Chrome.
            let r = self.running().await?.page_text(tab).await;
            self.guard(r).await
        })
    }

    fn tab_for(&self, application_id: &str) -> Option<TabId> {
        let b = self.current.lock().ok()?.clone()?;
        Browser::tab_for(b.as_ref(), application_id)
    }

    // Round 3: forwarded as they are (never launching Chrome for a tab it does not have).

    fn set_gate_policy<'a>(
        &'a self,
        tab: &'a TabId,
        policy: nv_browser::GatePolicy,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self.running().await?.set_gate_policy(tab, policy).await;
            self.guard(r).await
        })
    }

    fn allow_step<'a>(
        &'a self,
        tab: &'a TabId,
        window: std::time::Duration,
        max_requests: u32,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self
                .running()
                .await?
                .allow_step(tab, window, max_requests)
                .await;
            self.guard(r).await
        })
    }

    fn read_step<'a>(
        &'a self,
        tab: &'a TabId,
    ) -> BoxFuture<'a, nv_browser::Result<nv_core::wizard::StepOutline>> {
        Box::pin(async move {
            let r = self.running().await?.read_step(tab).await;
            self.guard(r).await
        })
    }

    fn focus_is_control<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<bool>> {
        Box::pin(async move {
            let r = self.running().await?.focus_is_control(tab).await;
            self.guard(r).await
        })
    }

    fn pin_sites(&self, application_id: &str, pin: SitePin) {
        if let Ok(mut p) = self.pins.lock() {
            p.insert(application_id.to_string(), pin.clone());
        }
        let b = self.current.lock().ok().and_then(|c| c.clone());
        if let Some(b) = b {
            b.pin_sites(application_id, pin);
        }
    }

    fn site_check<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        Box::pin(async move {
            let r = self.running().await?.site_check(tab).await;
            self.guard(r).await
        })
    }
}

/// Round 8 (B3): `url`'s host is a public address, or a name that resolves only to public
/// addresses (`nv_feed::icon::is_public_ip`): not this PC (`127.0.0.0/8`, `::1`, `localhost`),
/// not its network (`10/8`, `172.16/12`, `192.168/16`, `100.64/10`, `fc00::/7`), not link-local
/// (`169.254/16`, `fe80::/10`). A name that does not resolve is left to the browser (it fails
/// there). The check runs before Chrome is started and before the page is opened; Chrome
/// resolves the name again itself, so a name that changes its answer in between is not caught.
pub async fn public_target(url: &str) -> nv_browser::Result<()> {
    let Ok(u) = reqwest::Url::parse(url) else {
        return Ok(()); // the browser refuses what is not a URL
    };
    let Some(host) = u.host_str() else {
        return Ok(());
    };
    let refused = |what: &str| Err(BrowserError::PrivateAddress(what.to_string()));
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return if nv_feed::icon::is_public_ip(ip) {
            Ok(())
        } else {
            refused(&ip.to_string())
        };
    }
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    if name == "localhost" || name.ends_with(".localhost") {
        return refused(&name);
    }
    let port = u.port_or_known_default().unwrap_or(443);
    match tokio::net::lookup_host((name.as_str(), port)).await {
        Ok(addrs) => {
            let addrs: Vec<std::net::SocketAddr> = addrs.collect();
            if addrs.iter().any(|a| !nv_feed::icon::is_public_ip(a.ip())) {
                refused(&name)
            } else {
                Ok(())
            }
        }
        Err(_) => Ok(()),
    }
}
