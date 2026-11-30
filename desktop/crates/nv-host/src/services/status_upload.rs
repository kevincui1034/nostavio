//! Status upload to the read-only dashboard. Off by default: nothing is queued or sent unless
//! `Settings::status_upload_url` is set AND the host holds a website token (kv
//! [`TOKEN_KV`]; empty means do not send).
//!
//! Each report POSTs exactly `{ application_id, employer, role, stage, status, timestamp }`
//! ([`StatusLine`]) and nothing else, with `Authorization: Bearer <token>` and an
//! `Idempotency-Key` that is fixed when the line is queued, so retries (and retries after a
//! restart) carry the same key. Lines wait in an outbox in the store (kv [`OUTBOX_KV`]), so a
//! failed upload is retried later and survives a restart. Each sweep tries a line a few times
//! with backoff; a server error or network failure leaves it (and the lines after it, to keep
//! their order) for the next sweep. A 4xx other than 408 and 429 drops the line. HTTPS only;
//! redirects are not followed (the token never goes anywhere else).
//!
//! The token is set with `website.set_token` (local window only) and never returned by any
//! method; `sys.status` shows only [`StatusUploadState`] (`off`, `ready`, `failing`). A sandbox
//! host never queues or sends anything.
//!
//! When a line is queued (security round, H8): on every change of an application's (stage,
//! status) pair. The run loop's `UploadStatus` effect (a stage change, the run's start, its end)
//! calls [`StatusUpload::report`]; besides, a watcher on the event bus ([`StatusUpload::boot`])
//! reads the stored application at each `app.updated` and queues a line when its pair differs
//! from the last one queued for it, so the website hears `NeedsYou` when an application starts
//! waiting within a stage. The two never queue the same pair twice for one change (whichever
//! comes first records the pair; the other sees it), and the watcher reads the stored state, so
//! a late event never queues an older pair after a newer one. Employer and role are cut to the
//! website's limits ([`MAX_EMPLOYER_UNITS`], [`MAX_ROLE_UNITS`] UTF-16 code units) on a
//! character boundary before they are queued.
//!
//! Owner: nv-host.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use nv_core::{AppStatus, Application, Stage, Timestamp};
use nv_proto::{Empty, Event, ProtoError, StatusUploadState, WebsiteTokenParams};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};

use crate::ctx::{HostCtx, store_err};
use crate::services::net::test_overrides;

/// The host's own website token (Bearer). Empty or missing: nothing is sent.
pub const TOKEN_KV: &str = "status_upload.token";
/// Lines waiting to be sent, oldest first (JSON array of [`OutboxItem`]).
pub const OUTBOX_KV: &str = "status_upload.outbox";
/// Web view: when a line last went through (RFC 3339; `LAST SENT 4 MIN AGO`).
pub const LAST_SENT_KV: &str = "status_upload.last_sent";
/// Lines kept at most; the oldest are dropped beyond this.
pub const MAX_OUTBOX: usize = 500;
/// Lines older than this are dropped unsent.
pub const MAX_AGE_SECS: i64 = 7 * 86_400;
/// Tries per line per sweep.
pub const ATTEMPTS_PER_SWEEP: u32 = 3;
pub const RETRY_BASE: Duration = Duration::from_secs(1);
pub const SWEEP_EVERY: Duration = Duration::from_secs(60);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The website's limits for `employer` and `role`, in UTF-16 code units (JavaScript's
/// `String.length`).
pub const MAX_EMPLOYER_UNITS: usize = 200;
pub const MAX_ROLE_UNITS: usize = 300;
/// Applications whose last queued pair is remembered at most (half are forgotten beyond it: at
/// worst one repeated line for those).
const MAX_REMEMBERED: usize = 10_000;

/// `s` cut to at most `max` UTF-16 code units, never inside a character.
pub fn cut_utf16(s: &str, max: usize) -> String {
    let mut units = 0;
    let mut end = 0;
    for (i, c) in s.char_indices() {
        units += c.len_utf16();
        if units > max {
            break;
        }
        end = i + c.len_utf8();
    }
    s[..end].to_string()
}

/// The only thing the dashboard receives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusLine {
    pub application_id: String,
    pub employer: String,
    pub role: String,
    pub stage: Stage,
    pub status: AppStatus,
    pub timestamp: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxItem {
    /// `Idempotency-Key`, fixed at queue time.
    pub key: String,
    pub line: StatusLine,
    pub queued: Timestamp,
}

/// What one sweep did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SweepReport {
    pub sent: usize,
    pub dropped: usize,
    pub left: usize,
}

/// Who queued an application's last pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    /// [`StatusUpload::report`] (the run loop, or a caller that wants a line).
    Report,
    /// The bus watcher.
    Watcher,
}

#[derive(Default)]
pub struct StatusUpload {
    nudge: Notify,
    sweeping: tokio::sync::Mutex<()>,
    client: OnceLock<Option<reqwest::Client>>,
    /// The last sweep left lines for later (or the address is refused).
    failing: AtomicBool,
    /// Per application: the (stage, status) of the last line queued, and who queued it. Held
    /// while a line is queued, so the check and the queueing are one step.
    last: Mutex<HashMap<String, (Stage, AppStatus, By)>>,
}

enum Outcome {
    Sent,
    Drop,
    Retry,
}

fn read_outbox(ctx: &HostCtx) -> Result<Vec<OutboxItem>, ProtoError> {
    let raw = ctx.store()?.kv_get(OUTBOX_KV).map_err(store_err)?;
    Ok(raw
        .and_then(|r| serde_json::from_str(&r).ok())
        .unwrap_or_default())
}

fn write_outbox(ctx: &HostCtx, items: &[OutboxItem]) -> Result<(), ProtoError> {
    let store = ctx.store()?;
    if items.is_empty() {
        return store.kv_delete(OUTBOX_KV).map_err(store_err);
    }
    let json = serde_json::to_string(items).map_err(|e| ProtoError::internal(e.to_string()))?;
    store.kv_set(OUTBOX_KV, &json).map_err(store_err)
}

pub(crate) fn token(ctx: &HostCtx) -> Option<String> {
    let t = ctx.store().ok()?.kv_get(TOKEN_KV).ok().flatten()?;
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

pub(crate) fn upload_url(ctx: &HostCtx) -> Option<String> {
    let url = ctx.store().ok()?.get_settings().ok()?.status_upload_url?;
    let url = url.trim().to_string();
    (!url.is_empty()).then_some(url)
}

/// HTTPS, or (test configuration only) plain HTTP to a loopback address.
pub fn url_allowed(url: &str, allow_loopback_http: bool) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else {
        return false;
    };
    if !u.username().is_empty() || u.password().is_some() {
        return false;
    }
    let host = u.host_str().unwrap_or("");
    match u.scheme() {
        "https" => !host.is_empty(),
        "http" => {
            let bare = host.trim_start_matches('[').trim_end_matches(']');
            allow_loopback_http
                && (bare.eq_ignore_ascii_case("localhost")
                    || bare
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback()))
        }
        _ => false,
    }
}

impl StatusUpload {
    /// What `sys.status` shows: off (no address or no token, or a sandbox host), failing (the
    /// last sweep could not send, or the address is not https), else ready.
    pub fn state(&self, ctx: &HostCtx) -> StatusUploadState {
        let (Some(url), Some(_)) = (upload_url(ctx), token(ctx)) else {
            return StatusUploadState::Off;
        };
        if ctx.sandbox {
            return StatusUploadState::Off;
        }
        let allowed = url_allowed(&url, test_overrides(&ctx.data.root).allow_loopback_http);
        if !allowed || self.failing.load(Ordering::SeqCst) {
            StatusUploadState::Failing
        } else {
            StatusUploadState::Ready
        }
    }

    /// `website.set_token`: store (or, empty, clear) the token, then publish `sys.updated` so
    /// the window shows the new state. The token is never logged or returned.
    pub async fn set_token_rpc(
        &self,
        ctx: &Arc<HostCtx>,
        p: WebsiteTokenParams,
    ) -> Result<Empty, ProtoError> {
        if p.token.len() > 4096 || p.token.chars().any(char::is_control) {
            return Err(ProtoError::bad_request("that is not a website token"));
        }
        self.set_token(ctx, &p.token)?;
        // Web view: a token set by hand replaces the link made through the website.
        ctx.services.web_view.forget_link_record(ctx);
        self.failing.store(false, Ordering::SeqCst);
        tracing::info!(set = !p.token.trim().is_empty(), "website token changed");
        if let Ok(status) = crate::reads::sys_status(ctx) {
            crate::run::util::publish(ctx, Event::SysUpdated(status));
        }
        self.nudge.notify_one();
        Ok(Empty {})
    }

    /// Queue one status line (nothing when no URL or no token is set, or in the sandbox). Every
    /// call queues a line, except that the pair the bus watcher has just queued for this
    /// application is not queued again (the run loop reports the change the watcher saw).
    pub fn report(&self, ctx: &Arc<HostCtx>, app: &Application) {
        self.queue(ctx, app, By::Report);
    }

    /// The bus watcher: a line only when the application's pair changed since the last one.
    fn changed(&self, ctx: &Arc<HostCtx>, app: &Application) {
        self.queue(ctx, app, By::Watcher);
    }

    fn queue(&self, ctx: &Arc<HostCtx>, app: &Application, by: By) {
        if ctx.sandbox || upload_url(ctx).is_none() || token(ctx).is_none() {
            return;
        }
        let mut last = self
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let pair = (app.stage, app.status);
        if let Some(&(stage, status, was)) = last.get(&app.id)
            && (stage, status) == pair
        {
            match (by, was) {
                // The run loop reports what the watcher already queued: once is enough.
                (By::Report, By::Watcher) => {
                    last.insert(app.id.clone(), (stage, status, By::Report));
                    return;
                }
                (By::Watcher, _) => return,
                (By::Report, By::Report) => {}
            }
        }
        let item = OutboxItem {
            key: uuid::Uuid::new_v4().to_string(),
            line: StatusLine {
                application_id: app.id.clone(),
                employer: cut_utf16(&app.company, MAX_EMPLOYER_UNITS),
                role: cut_utf16(&app.role, MAX_ROLE_UNITS),
                stage: app.stage,
                status: app.status,
                timestamp: app.updated,
            },
            queued: ctx.now(),
        };
        let r = read_outbox(ctx).and_then(|mut items| {
            items.push(item);
            let excess = items.len().saturating_sub(MAX_OUTBOX);
            items.drain(..excess);
            write_outbox(ctx, &items)
        });
        match r {
            Ok(()) => {
                if last.len() >= MAX_REMEMBERED {
                    let old: Vec<String> = last.keys().take(MAX_REMEMBERED / 2).cloned().collect();
                    for k in old {
                        last.remove(&k);
                    }
                }
                last.insert(app.id.clone(), (pair.0, pair.1, by));
                drop(last);
                self.nudge.notify_one();
            }
            Err(e) => tracing::warn!("cannot queue a status upload: {}", e.message),
        }
    }

    /// Store the host's website token (empty clears it and stops uploads).
    pub fn set_token(&self, ctx: &HostCtx, token: &str) -> Result<(), ProtoError> {
        let store = ctx.store()?;
        let t = token.trim();
        if t.is_empty() {
            store.kv_delete(TOKEN_KV).map_err(store_err)
        } else {
            store.kv_set(TOKEN_KV, t).map_err(store_err)
        }
    }

    /// Lines waiting in the outbox, oldest first.
    pub fn pending(&self, ctx: &HostCtx) -> Vec<OutboxItem> {
        read_outbox(ctx).unwrap_or_default()
    }

    /// Web view off: drop every line still waiting (they are never sent later by surprise) and
    /// forget the failing mark.
    pub fn clear_outbox(&self, ctx: &HostCtx) -> Result<(), ProtoError> {
        self.failing.store(false, Ordering::SeqCst);
        write_outbox(ctx, &[])
    }

    /// When a status line last went through (`None`: never, or not since it was turned off).
    pub fn last_sent(&self, ctx: &HostCtx) -> Option<Timestamp> {
        let raw = ctx.store().ok()?.kv_get(LAST_SENT_KV).ok().flatten()?;
        Timestamp::parse(&raw).ok()
    }

    /// Forget when a line last went through (Web view turned off).
    pub fn forget_last_sent(&self, ctx: &HostCtx) {
        if let Ok(store) = ctx.store() {
            let _ = store.kv_delete(LAST_SENT_KV);
        }
    }

    /// Wake the sender (Web view just set the address and the token).
    pub fn nudge(&self) {
        self.nudge.notify_one();
    }

    /// Start the bus watcher and the background sender (called once at host start). A sandbox
    /// host starts neither; a test that sweeps by hand (`upload_manual`) has the watcher only.
    pub(crate) fn boot(&self, ctx: &Arc<HostCtx>, shutdown: watch::Receiver<bool>) {
        if ctx.sandbox {
            return;
        }
        tokio::spawn(watch_apps(ctx.clone(), shutdown.clone()));
        if test_overrides(&ctx.data.root).upload_manual {
            return;
        }
        tokio::spawn(run(ctx.clone(), shutdown));
    }

    fn client(&self) -> Option<&reqwest::Client> {
        self.client
            .get_or_init(|| {
                reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(REQUEST_TIMEOUT)
                    .user_agent(concat!("nostavio-host/", env!("CARGO_PKG_VERSION")))
                    .build()
                    .map_err(|e| tracing::warn!("cannot build the upload client: {e}"))
                    .ok()
            })
            .as_ref()
    }

    /// Send what the outbox holds now. One sweep at a time.
    pub async fn sweep(&self, ctx: &Arc<HostCtx>) -> SweepReport {
        let _one = self.sweeping.lock().await;
        let mut report = SweepReport::default();
        let Some(url) = upload_url(ctx) else {
            // Turned off: what was waiting is not sent later by surprise.
            let _ = write_outbox(ctx, &[]);
            return report;
        };
        let items = read_outbox(ctx).unwrap_or_default();
        if items.is_empty() {
            return report;
        }
        let Some(token) = token(ctx) else {
            report.left = items.len();
            return report;
        };
        let o = test_overrides(&ctx.data.root);
        if !url_allowed(&url, o.allow_loopback_http) {
            tracing::warn!("the status upload address is not an https address; nothing sent");
            self.failing.store(true, Ordering::SeqCst);
            report.left = items.len();
            return report;
        }
        let Some(client) = self.client() else {
            report.left = items.len();
            return report;
        };
        let base = o.upload_retry_base.unwrap_or(RETRY_BASE);
        let now = ctx.now();
        let mut finished: Vec<String> = Vec::new();
        let mut stuck = false;
        for item in &items {
            if now.secs_since(item.queued) > MAX_AGE_SECS {
                finished.push(item.key.clone());
                report.dropped += 1;
                continue;
            }
            let mut outcome = Outcome::Retry;
            for attempt in 0..ATTEMPTS_PER_SWEEP {
                if attempt > 0 {
                    tokio::time::sleep(base.saturating_mul(1 << (attempt - 1))).await;
                }
                outcome = post(client, &url, &token, item).await;
                if !matches!(outcome, Outcome::Retry) {
                    break;
                }
            }
            match outcome {
                Outcome::Sent => {
                    finished.push(item.key.clone());
                    report.sent += 1;
                }
                Outcome::Drop => {
                    finished.push(item.key.clone());
                    report.dropped += 1;
                }
                // Keep it and everything after it, in order, for the next sweep.
                Outcome::Retry => {
                    stuck = true;
                    break;
                }
            }
        }
        if report.sent > 0
            && let Ok(store) = ctx.store()
            && let Err(e) = store.kv_set(LAST_SENT_KV, &ctx.now().to_rfc3339())
        {
            tracing::debug!("cannot record the last upload: {e}");
        }
        let was = self.failing.swap(stuck, Ordering::SeqCst);
        if (was != stuck || report.sent > 0)
            && let Ok(status) = crate::reads::sys_status(ctx)
        {
            crate::run::util::publish(ctx, Event::SysUpdated(status));
        }
        // New lines may have been queued meanwhile: remove only what this sweep finished.
        match read_outbox(ctx) {
            Ok(mut now_items) => {
                now_items.retain(|i| !finished.contains(&i.key));
                report.left = now_items.len();
                if let Err(e) = write_outbox(ctx, &now_items) {
                    tracing::warn!("cannot update the upload outbox: {}", e.message);
                }
            }
            Err(e) => tracing::warn!("cannot read the upload outbox: {}", e.message),
        }
        report
    }
}

async fn post(client: &reqwest::Client, url: &str, token: &str, item: &OutboxItem) -> Outcome {
    let body = match serde_json::to_vec(&item.line) {
        Ok(b) => b,
        Err(_) => return Outcome::Drop,
    };
    let r = client
        .post(url)
        .bearer_auth(token)
        .header("Idempotency-Key", &item.key)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await;
    match r {
        Ok(res) => {
            let code = res.status().as_u16();
            match code {
                200..=299 | 409 => Outcome::Sent,
                408 | 429 => Outcome::Retry,
                400..=499 => {
                    tracing::warn!(
                        status = code,
                        "the dashboard refused a status line; dropped"
                    );
                    Outcome::Drop
                }
                _ => {
                    tracing::debug!(status = code, "status upload failed; will retry");
                    Outcome::Retry
                }
            }
        }
        Err(e) => {
            tracing::debug!("status upload failed; will retry: {}", e.without_url());
            Outcome::Retry
        }
    }
}

/// Every `app.updated`: the stored application's pair against the last line queued for it.
async fn watch_apps(ctx: Arc<HostCtx>, mut shutdown: watch::Receiver<bool>) {
    use tokio::sync::broadcast::error::RecvError;
    let mut rx = ctx.bus.subscribe();
    loop {
        let id = tokio::select! {
            ev = rx.recv() => match ev {
                Ok(env) => match env.event {
                    Event::AppUpdated(a) => a.id,
                    _ => continue,
                },
                // Fell behind: the next change of each application is still seen.
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            },
            _ = shutdown.changed() => return,
        };
        if *shutdown.borrow() {
            return;
        }
        let stored = ctx
            .store()
            .ok()
            .and_then(|s| s.application(&id).ok().flatten());
        if let Some(app) = stored {
            ctx.services.status_upload.changed(&ctx, &app);
        }
    }
}

async fn run(ctx: Arc<HostCtx>, mut shutdown: watch::Receiver<bool>) {
    let every = test_overrides(&ctx.data.root)
        .upload_sweep_every
        .unwrap_or(SWEEP_EVERY);
    loop {
        tokio::select! {
            _ = ctx.services.status_upload.nudge.notified() => {}
            _ = tokio::time::sleep(every) => {}
            _ = shutdown.changed() => return,
        }
        if *shutdown.borrow() {
            return;
        }
        let svc = &ctx.services.status_upload;
        tokio::select! {
            _ = svc.sweep(&ctx) => {}
            _ = shutdown.changed() => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_cut_on_a_character_boundary() {
        assert_eq!(cut_utf16("Fernway", 200), "Fernway");
        assert_eq!(cut_utf16("abc", 2), "ab");
        // An emoji is two units: it fits whole or not at all.
        assert_eq!(cut_utf16("a\u{1F30A}", 2), "a");
        assert_eq!(cut_utf16("a\u{1F30A}", 3), "a\u{1F30A}");
        assert_eq!(cut_utf16("\u{e9}\u{e9}", 1), "\u{e9}");
        assert_eq!(cut_utf16("", 5), "");
    }

    #[test]
    fn only_https_or_test_loopback() {
        assert!(url_allowed("https://dash.example/api/status", false));
        assert!(!url_allowed("http://dash.example/api/status", false));
        assert!(!url_allowed("http://dash.example/api/status", true));
        assert!(!url_allowed("http://127.0.0.1:9/x", false));
        assert!(url_allowed("http://127.0.0.1:9/x", true));
        assert!(url_allowed("http://localhost:9/x", true));
        assert!(!url_allowed("https://user:pw@dash.example/", false));
        assert!(!url_allowed("ftp://dash.example/", false));
        assert!(!url_allowed("not a url", false));
    }
}
