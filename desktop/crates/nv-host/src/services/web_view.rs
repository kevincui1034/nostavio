//! Web view (`plans/nostavio-web-view-link.md`; §2 is the frozen contract with the website, this
//! is the host's side of it, §4 the desktop app). One switch, off by default. Off: the host makes
//! no request to the website at all and queues nothing. Turning it on links this PC to the
//! user's account on the website: the user signs in there and confirms a code; the PC is then
//! connected by itself, through the existing status upload. Turning it off disconnects.
//!
//! The link, as the host does it:
//!
//! 1. `website.link_start`: a token `nvs_` + base64url (no padding) of 32 bytes from the OS
//!    random source, held in memory only; `POST {site}/api/link/start` with `{ token_hash }`
//!    (SHA-256 hex), `pc_name` (this PC's name, at most 40 characters), `app_version`. A
//!    `200` gives the code, the page to open (`verify_url`, which must be on the site's own
//!    origin), the expiry and the interval: Web view is `linking`.
//! 2. `POST {site}/api/link/poll` with `Authorization: Bearer <token>` every `interval`
//!    seconds, never past the expiry; `429` and `503` (and a network failure) back off (the
//!    wait doubles, at most a minute, `Retry-After` honoured), still bounded by the expiry.
//! 3. `approved`: the token is stored under the status upload's own key
//!    ([`status_upload::TOKEN_KV`]) and `status_url` (same origin as the site) becomes
//!    `Settings::status_upload_url`, so the existing upload sends from then on, unchanged; the
//!    account and the PC's name as the website has them are kept ([`LINK_KV`], no secret). Web
//!    view is `on`. `denied`, `410`, an unknown `401` and the expiry end it (`off` with a plain
//!    line); a hostile or unknown answer ends it as `failing` with a plain line.
//! 4. At start and once a day the host asks `poll` again (only while linked): `approved` keeps
//!    it on (and notices a GitHub name added later), `401` turns Web view off with a plain line.
//! 5. `website.unlink`: `POST {site}/api/link/unlink` with the token, then the token, the status
//!    address, the outbox and the link record are forgotten whatever the website answered.
//!    `website.link_cancel` forgets a pending link (and sends one `unlink` with its token, in
//!    case the user pressed `Connect` on the website at that moment).
//!
//! Transport: HTTPS only (plain HTTP only to a loopback address, and only when the test
//! configuration allows it, as the status upload), redirects never followed, 15-second
//! timeouts, answers at most [`MAX_BODY`] bytes, parsed strictly (an unknown `state`, an
//! address off the site's origin, a code of the wrong shape: refused). A host under test reaches
//! only a loopback stand-in; a sandbox or demo host never contacts a site at all.
//!
//! A restart while linking: the pending link (its token, code, page and expiry) is kept in the
//! store under its own key ([`PENDING_KV`]; never in a log, the status or an event; deleted on
//! approval, denial, expiry, cancel and unlink), and the host polls again at start until the
//! expiry, so a `Connect` pressed while the app was closed is found by the first poll. Only a
//! link that expired while the app was closed reads `off` with [`RESTARTED`]. After linking, a
//! restart keeps it on (the token is in the store).
//!
//! The code and the page to open are never in `sys.status` or an event (a paired device or a
//! bare local-token connection sees only that linking is in progress): only `website.link_start`
//! and `website.link_view`, both for the real window on the host PC, return them.
//!
//! GitHub: the `github_login` (checked against GitHub's rules for user names) that arrives with
//! the link's FIRST approval, with `Settings::github_on_connect` on, runs the existing GitHub
//! import for that name (rules only, public repositories, nothing written) once; what it finds
//! waits for the window's import review (`import.take_found`, `import.found`), which says where
//! the name came from (`FoundImport::from`). A failure is a log line (tried again at the next
//! re-check). Security round (H7): a later re-check that shows ANOTHER name never looks it up by
//! itself (the website chose it, not the user): the name waits in the status
//! (`WebViewStatus::github_offer`, kept under [`GITHUB_OFFER_KV`]) for Settings' one quiet line,
//! and only the real window on the host PC answers it (`website.github_offer`: `Look up`, or
//! `Not now`, which is remembered for that name under [`GITHUB_DECLINED_KV`]).
//!
//! Lines the website gives to show (the account, the PC's name) are refused when they hold a
//! control character or a Unicode format character (category Cf: zero-width and bidirectional
//! controls, tags...), and this PC's name is sent without them ([`is_format_char`]).
//!
//! The token, its hash and the code never appear in a log line, an error or an event; the token
//! is stored only under [`status_upload::TOKEN_KV`]; the hash is never stored.
//!
//! Owner: nv-host.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use nv_core::{EntryKind, Timestamp};
use nv_proto::{
    ErrorCode, Event, FoundImport, ImportGithubParams, LinkStartResult, PendingLink, ProtoError,
    StatusUploadState, WebViewState, WebViewStatus,
};
use rand::TryRng as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, watch};

use crate::ctx::{HostCtx, store_err};
use crate::services::net::{has_test_overrides, test_overrides};
use crate::services::status_upload::{self, url_allowed};

/// The link as the website has it: `{ site, account, pcName, linkedAt }`. No secret.
pub const LINK_KV: &str = "web_view.link";
/// The plain line Web view shows while off (denied, expired, disconnected on the website).
pub const PROBLEM_KV: &str = "web_view.problem";
/// While linking: the pending link (`{ token, site, userCode, verifyUrl, expiresAt,
/// intervalSecs }`), so a restart resumes it. The only key besides the upload's that ever holds
/// a token, and only until the link ends.
pub const PENDING_KV: &str = "web_view.pending";
/// GitHub user names already looked up (lower case, JSON array).
pub const GITHUB_DONE_KV: &str = "web_view.github_done";
/// A GitHub name a re-check showed, waiting for the user's answer (the name as the site gave it).
pub const GITHUB_OFFER_KV: &str = "web_view.github_offer";
/// GitHub names the user answered `Not now` to (lower case, JSON array).
pub const GITHUB_DECLINED_KV: &str = "web_view.github_declined";
/// Projects found on GitHub, waiting for the window's import review (JSON array of
/// [`FoundImport`]).
pub const FOUND_KV: &str = "import.found";

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The largest answer read from the website.
pub const MAX_BODY: usize = 16 * 1024;
pub const RECHECK_EVERY: Duration = Duration::from_secs(86_400);
/// After a re-check that could not reach the website.
pub const RETRY_EVERY: Duration = Duration::from_secs(3_600);
/// The longest wait between two polls while backing off.
pub const MAX_BACKOFF: Duration = Duration::from_secs(60);
pub const MAX_PC_NAME: usize = 40;
/// The longest expiry and interval a website may give (the contract says 600 and 5).
pub const MAX_EXPIRES_SECS: u64 = 3_600;
pub const MAX_INTERVAL_SECS: u64 = 60;
/// Found GitHub batches kept for the window at most.
pub const MAX_FOUND: usize = 3;

// ---------------------------------------------------------------- sentences

pub const NO_ADDRESS: &str = "Give the website's address first.";
/// Where a looked-up GitHub name came from (the review shows it under its title).
pub const FROM_FIRST_APPROVAL: &str =
    "The GitHub name your website account gave when this PC was connected.";
pub const FROM_LATER_CHECK: &str =
    "A GitHub name your website account showed later. You chose to look it up in Settings.";
/// `website.github_offer` with nothing waiting.
pub const NO_GITHUB_OFFER: &str = "There is no GitHub name waiting for an answer.";
pub const BAD_ADDRESS: &str = "The website's address must start with https://.";
pub const NOT_HERE: &str = "A sandbox or demo PC never connects to a website.";
pub const TEST_HOST: &str = "A test host connects only to a stand-in on this PC.";
pub const ALREADY_ON: &str = "Web view is already on.";
pub const UNREACHABLE: &str =
    "Nostavio could not reach the website. Check the address and the connection, then try again.";
pub const NOT_READY: &str = "The website cannot connect PCs right now. Try again later.";
pub const SITE_TROUBLE: &str = "The website had a problem. Try again later.";
pub const REFUSED: &str = "The website did not accept the request to connect this PC.";
pub const OFF_ORIGIN: &str =
    "The website gave an address on another site, so Nostavio stopped the link.";
pub const UNKNOWN_ANSWER: &str =
    "The website answered in a way Nostavio does not know, so it stopped the link.";
pub const TOO_LONG: &str = "The website's answer was too long, so Nostavio stopped the link.";
pub const REDIRECTED: &str =
    "The website tried to send Nostavio somewhere else, so it stopped the link.";
pub const DENIED: &str =
    "The code was marked Not mine on the website, so this PC was not connected.";
pub const EXPIRED: &str =
    "The code expired before this PC was connected. Turn Web view on again for a new code.";
pub const FORGOTTEN: &str =
    "The website no longer knows this code. Turn Web view on again for a new code.";
pub const RESTARTED: &str =
    "The code expired while Nostavio was closed. Turn Web view on again for a new code.";
pub const DISCONNECTED: &str = "This PC was disconnected on the website, so Web view is off.";
pub const NOT_UNLINKED: &str = "Nostavio could not reach the website, so this PC may still be listed there. Disconnect it on the website.";
pub const NOT_SAVED: &str = "Nostavio could not save the connection on this PC. Try again.";
pub const NOT_SENDING: &str =
    "The website did not take the latest update. Nostavio will keep trying.";

/// The website's own token for this PC. Never printed.
#[derive(Clone)]
struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// A new token: `nvs_` + base64url without padding (43 characters) of 32 bytes from the OS
/// random source.
fn new_token() -> Result<Secret, ProtoError> {
    let mut bytes = [0u8; 32];
    rand::rngs::SysRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| ProtoError::internal("this PC's random number source did not answer"))?;
    let t = format!("nvs_{}", URL_SAFE_NO_PAD.encode(bytes));
    bytes.fill(0);
    Ok(Secret(t))
}

/// SHA-256 of the token, 64 lower-case hex characters (what `start` sends).
fn token_hash(t: &Secret) -> String {
    hex::encode(Sha256::digest(t.0.as_bytes()))
}

/// GitHub's rules for a user name: 1 to 39 characters, ASCII letters, digits and single
/// hyphens, never first or last.
pub fn github_login_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 39
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
}

/// `ABCD-EFGH`: eight letters or digits in two groups.
pub fn user_code_ok(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 9
        && b[4] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// Unicode general category Cf (format characters), as of Unicode 16: the soft hyphen, the
/// Arabic and Syriac marks, the Mongolian vowel separator, zero-width spaces and joiners, the
/// left-to-right and right-to-left marks, embeddings, overrides and isolates, word joiners and
/// invisible operators, the byte-order mark, interlinear annotation marks, and the Brahmi,
/// Kaithi, Egyptian, shorthand, musical and tag format characters. Invisible on the page, so a
/// line holding one can read as something it is not.
pub fn is_format_char(c: char) -> bool {
    matches!(
        u32::from(c),
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// A control or a format character ([`is_format_char`]).
fn hidden(c: char) -> bool {
    c.is_control() || is_format_char(c)
}

/// This PC's name as the website is told it: control and format characters dropped, trimmed,
/// at most [`MAX_PC_NAME`] characters, `This PC` when nothing is left.
pub fn pc_name_of(host_name: &str) -> String {
    let clean: String = host_name.chars().filter(|c| !hidden(*c)).collect();
    let cut: String = clean.trim().chars().take(MAX_PC_NAME).collect();
    let cut = cut.trim().to_string();
    if cut.is_empty() {
        "This PC".to_string()
    } else {
        cut
    }
}

/// `https://site.example[:port]` of an address (`None` for anything not http(s) with a host,
/// or with a user name or password in it).
pub fn origin_of(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url.trim()).ok()?;
    if !u.username().is_empty() || u.password().is_some() || u.host_str().is_none() {
        return None;
    }
    match u.scheme() {
        "https" | "http" => Some(u.origin().ascii_serialization()),
        _ => None,
    }
}

/// An address the website gave is on its own origin (and allowed by the upload's rule).
pub fn on_site(url: &str, site: &str, allow_loopback_http: bool) -> bool {
    url.len() <= 2048
        && url_allowed(url, allow_loopback_http)
        && origin_of(url).is_some_and(|o| o == site)
}

fn is_loopback_origin(origin: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(origin) else {
        return false;
    };
    let host = u.host_str().unwrap_or("");
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost")
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// A line the website gave to show (an account, a PC's name): non-empty, no control or format
/// characters, at most `max` characters.
fn plain_line(s: &str, max: usize) -> Option<String> {
    let t = s.trim();
    (!t.is_empty() && t.chars().count() <= max && !t.chars().any(hidden)).then(|| t.to_string())
}

// ---------------------------------------------------------------- answers

/// One answer from the website, read within the cap.
struct Reply {
    status: u16,
    body: Vec<u8>,
    retry_after: Option<u64>,
}

/// Why no usable answer came.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Fail {
    /// Not reached (connection, timeout).
    Network,
    /// An answer that is refused as it is (a redirect, too long).
    Refused(&'static str),
}

#[derive(Debug, Deserialize)]
struct StartAnswer {
    user_code: String,
    verify_url: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Debug, Deserialize)]
struct PollAnswer {
    state: String,
    #[serde(default)]
    status_url: Option<String>,
    #[serde(default)]
    pc_name: Option<String>,
    #[serde(default)]
    account: Option<String>,
    #[serde(default)]
    github_login: Option<String>,
}

/// A checked `approved` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Approved {
    status_url: String,
    pc_name: String,
    account: String,
    /// `None` too when the name did not pass GitHub's rules (logged, never used).
    github_login: Option<String>,
}

/// What one `poll` answer means.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PollOutcome {
    Pending,
    Approved(Approved),
    Denied,
    Expired,
    /// `401`: unknown or disconnected.
    Unknown,
    /// `429`, `503`, another server error or no answer: ask again later.
    Busy(Option<u64>),
    /// A hostile or unknown answer: stop, with this sentence.
    Stop(&'static str),
}

/// What a `start` answer means.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StartOutcome {
    Started {
        user_code: String,
        verify_url: String,
        expires_in: u64,
        interval: u64,
    },
    Failed(String),
}

fn wait_words(secs: u64) -> String {
    if secs >= 90 {
        let m = secs.div_ceil(60);
        format!("{m} minutes")
    } else if secs == 1 {
        "1 second".to_string()
    } else {
        format!("{secs} seconds")
    }
}

fn read_start(reply: Result<Reply, Fail>, site: &str, loopback: bool) -> StartOutcome {
    let r = match reply {
        Ok(r) => r,
        Err(Fail::Network) => return StartOutcome::Failed(UNREACHABLE.into()),
        Err(Fail::Refused(s)) => return StartOutcome::Failed(s.into()),
    };
    match r.status {
        200 => {}
        429 => {
            let wait = r.retry_after.map_or("a minute".to_string(), wait_words);
            return StartOutcome::Failed(format!(
                "The website asked Nostavio to wait before connecting again. Try again in about {wait}."
            ));
        }
        503 => return StartOutcome::Failed(NOT_READY.into()),
        500..=599 => return StartOutcome::Failed(SITE_TROUBLE.into()),
        _ => return StartOutcome::Failed(REFUSED.into()),
    }
    let Ok(a) = serde_json::from_slice::<StartAnswer>(&r.body) else {
        return StartOutcome::Failed(UNKNOWN_ANSWER.into());
    };
    if !user_code_ok(&a.user_code)
        || !(1..=MAX_EXPIRES_SECS).contains(&a.expires_in)
        || !(1..=MAX_INTERVAL_SECS).contains(&a.interval)
    {
        return StartOutcome::Failed(UNKNOWN_ANSWER.into());
    }
    if !on_site(&a.verify_url, site, loopback) {
        return StartOutcome::Failed(OFF_ORIGIN.into());
    }
    StartOutcome::Started {
        user_code: a.user_code,
        verify_url: a.verify_url,
        expires_in: a.expires_in,
        interval: a.interval,
    }
}

fn read_poll(reply: Result<Reply, Fail>, site: &str, loopback: bool) -> PollOutcome {
    let r = match reply {
        Ok(r) => r,
        Err(Fail::Network) => return PollOutcome::Busy(None),
        Err(Fail::Refused(s)) => return PollOutcome::Stop(s),
    };
    match r.status {
        200 => {}
        410 => return PollOutcome::Expired,
        401 => return PollOutcome::Unknown,
        429 | 503 => return PollOutcome::Busy(r.retry_after),
        500..=599 => return PollOutcome::Busy(None),
        _ => return PollOutcome::Stop(REFUSED),
    }
    let Ok(a) = serde_json::from_slice::<PollAnswer>(&r.body) else {
        return PollOutcome::Stop(UNKNOWN_ANSWER);
    };
    match a.state.as_str() {
        "pending" => PollOutcome::Pending,
        "denied" => PollOutcome::Denied,
        "approved" => {
            let (Some(url), Some(pc), Some(account)) = (a.status_url, a.pc_name, a.account) else {
                return PollOutcome::Stop(UNKNOWN_ANSWER);
            };
            if !on_site(&url, site, loopback) {
                return PollOutcome::Stop(OFF_ORIGIN);
            }
            let (Some(pc_name), Some(account)) =
                (plain_line(&pc, MAX_PC_NAME), plain_line(&account, 254))
            else {
                return PollOutcome::Stop(UNKNOWN_ANSWER);
            };
            let github_login = match a.github_login {
                Some(g) if github_login_ok(&g) => Some(g),
                Some(_) => {
                    tracing::warn!(
                        "web view: the website sent a GitHub user name that is not one; it is not used"
                    );
                    None
                }
                None => None,
            };
            PollOutcome::Approved(Approved {
                status_url: url.trim().to_string(),
                pc_name,
                account,
                github_login,
            })
        }
        _ => PollOutcome::Stop(UNKNOWN_ANSWER),
    }
}

// ---------------------------------------------------------------- the service

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkRecord {
    site: String,
    account: String,
    pc_name: String,
    linked_at: Timestamp,
    /// The GitHub name the link's first approval gave (the only one looked up by itself).
    /// `None` for a link made before the security round, or one given without a name.
    #[serde(default)]
    github_login: Option<String>,
}

/// The pending link as stored ([`PENDING_KV`]). Never printed.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingRecord {
    token: String,
    site: String,
    user_code: String,
    verify_url: String,
    expires_at: Timestamp,
    interval_secs: u64,
}

impl std::fmt::Debug for PendingRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PendingRecord(<redacted>)")
    }
}

struct Pending {
    round: u64,
    token: Secret,
    site: String,
    user_code: String,
    verify_url: String,
    expires_at: Timestamp,
    interval: Duration,
    /// The back-off line while the website is busy.
    waiting: Option<String>,
    cancel: Arc<Notify>,
}

#[derive(Default)]
struct Inner {
    round: u64,
    pending: Option<Pending>,
    /// The last link attempt failed (this PC is not connected): the sentence.
    failed: Option<String>,
    /// Connected, but the last re-check met an answer it refused.
    recheck_problem: Option<String>,
}

#[derive(Default)]
pub struct WebView {
    inner: Mutex<Inner>,
    /// One user action (start, cancel, unlink) or re-check at a time.
    op: tokio::sync::Mutex<()>,
    client: OnceLock<Option<reqwest::Client>>,
    shutdown: OnceLock<watch::Receiver<bool>>,
    recheck_soon: Notify,
    /// GitHub look-ups running now (lower-case names).
    github_running: Mutex<BTreeSet<String>>,
}

/// What a re-check did, for the loop's next wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recheck {
    /// Not linked through Web view (nothing was sent).
    NotLinked,
    Done,
    /// The website could not be reached or was busy.
    Retry,
}

fn publish_status(ctx: &Arc<HostCtx>) {
    if let Ok(status) = crate::reads::sys_status(ctx) {
        crate::run::util::publish(ctx, Event::SysUpdated(status));
    }
}

fn kv_get_json<T: serde::de::DeserializeOwned>(ctx: &HostCtx, key: &str) -> Option<T> {
    let raw = ctx.store().ok()?.kv_get(key).ok().flatten()?;
    serde_json::from_str(&raw).ok()
}

fn kv_put_json<T: Serialize>(ctx: &HostCtx, key: &str, v: &T) -> Result<(), ProtoError> {
    let json = serde_json::to_string(v).map_err(|e| ProtoError::internal(e.to_string()))?;
    ctx.store()?.kv_set(key, &json).map_err(store_err)
}

fn kv_del(ctx: &HostCtx, key: &str) {
    if let Ok(store) = ctx.store()
        && let Err(e) = store.kv_delete(key)
    {
        tracing::warn!("web view: cannot clear {key}: {e}");
    }
}

fn set_problem(ctx: &HostCtx, problem: Option<&str>) {
    match problem {
        Some(p) => {
            if let Ok(store) = ctx.store()
                && let Err(e) = store.kv_set(PROBLEM_KV, p)
            {
                tracing::warn!("web view: cannot keep the line to show: {e}");
            }
        }
        None => kv_del(ctx, PROBLEM_KV),
    }
}

impl WebView {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `sys.status.webView` now.
    pub fn status(&self, ctx: &HostCtx) -> WebViewStatus {
        if ctx.sandbox || ctx.demo {
            return WebViewStatus::default();
        }
        let recheck_problem = {
            let inner = self.lock();
            if let Some(p) = &inner.pending {
                return WebViewStatus {
                    state: WebViewState::Linking,
                    expires_at: Some(p.expires_at),
                    problem: p.waiting.clone(),
                    ..WebViewStatus::default()
                };
            }
            if let Some(f) = &inner.failed {
                return WebViewStatus {
                    state: WebViewState::Failing,
                    problem: Some(f.clone()),
                    ..WebViewStatus::default()
                };
            }
            inner.recheck_problem.clone()
        };
        let upload = ctx.services.status_upload.state(ctx);
        if upload == StatusUploadState::Off {
            let problem = ctx
                .store()
                .ok()
                .and_then(|s| s.kv_get(PROBLEM_KV).ok().flatten());
            return WebViewStatus {
                problem,
                ..WebViewStatus::default()
            };
        }
        let link: Option<LinkRecord> = kv_get_json(ctx, LINK_KV);
        let problem = if upload == StatusUploadState::Failing {
            Some(NOT_SENDING.to_string())
        } else {
            recheck_problem
        };
        WebViewStatus {
            state: if problem.is_some() {
                WebViewState::Failing
            } else {
                WebViewState::On
            },
            account: link.as_ref().map(|l| l.account.clone()),
            pc_name: link.as_ref().map(|l| l.pc_name.clone()),
            last_sent_at: ctx.services.status_upload.last_sent(ctx),
            problem,
            github_offer: link.as_ref().and_then(|_| {
                ctx.store()
                    .ok()
                    .and_then(|s| s.kv_get(GITHUB_OFFER_KV).ok().flatten())
            }),
            ..WebViewStatus::default()
        }
    }

    fn client(&self) -> Option<&reqwest::Client> {
        self.client
            .get_or_init(|| {
                reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(REQUEST_TIMEOUT)
                    .connect_timeout(REQUEST_TIMEOUT)
                    .user_agent(concat!("nostavio-host/", env!("CARGO_PKG_VERSION")))
                    .build()
                    .map_err(|e| tracing::warn!("web view: cannot build the client: {e}"))
                    .ok()
            })
            .as_ref()
    }

    /// One POST to the website. The token (if any) goes only in the `Authorization` header and
    /// is never part of what is logged or returned.
    async fn post(
        &self,
        url: &str,
        bearer: Option<&Secret>,
        body: Option<Vec<u8>>,
    ) -> Result<Reply, Fail> {
        let Some(client) = self.client() else {
            return Err(Fail::Network);
        };
        let mut req = client
            .post(url)
            .header(reqwest::header::ACCEPT, "application/json");
        if let Some(t) = bearer {
            req = req.bearer_auth(&t.0);
        }
        req = match body {
            Some(b) => req
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(b),
            None => req.header(reqwest::header::CONTENT_LENGTH, "0"),
        };
        let mut res = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                tracing::info!("web view: the website was not reached: {}", e.without_url());
                return Err(Fail::Network);
            }
        };
        let status = res.status().as_u16();
        if (300..400).contains(&status) {
            tracing::warn!(
                status,
                "web view: the website answered with a redirect; not followed"
            );
            return Err(Fail::Refused(REDIRECTED));
        }
        let retry_after = res
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        if res.content_length().is_some_and(|n| n > MAX_BODY as u64) {
            tracing::warn!(
                status,
                "web view: the website's answer is too long; refused"
            );
            return Err(Fail::Refused(TOO_LONG));
        }
        let mut out = Vec::new();
        loop {
            match res.chunk().await {
                Ok(Some(chunk)) => {
                    if out.len() + chunk.len() > MAX_BODY {
                        tracing::warn!(
                            status,
                            "web view: the website's answer is too long; refused"
                        );
                        return Err(Fail::Refused(TOO_LONG));
                    }
                    out.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::info!(
                        "web view: the website's answer did not arrive whole: {}",
                        e.without_url()
                    );
                    return Err(Fail::Network);
                }
            }
        }
        Ok(Reply {
            status,
            body: out,
            retry_after,
        })
    }

    fn refuse_here(ctx: &HostCtx) -> Result<(), ProtoError> {
        if ctx.sandbox || ctx.demo {
            return Err(ProtoError::new(ErrorCode::Unavailable, NOT_HERE));
        }
        Ok(())
    }

    /// Plain HTTP to loopback is allowed (test configuration only).
    fn loopback(ctx: &HostCtx) -> bool {
        test_overrides(&ctx.data.root).allow_loopback_http
    }

    /// The website's origin, checked: the address set (or the build's), https (loopback http
    /// under a test configuration), and on a host under test only a loopback stand-in.
    fn site_from(ctx: &HostCtx, address: &str) -> Result<String, ProtoError> {
        let address = address.trim();
        if address.is_empty() {
            return Err(ProtoError::bad_request(NO_ADDRESS));
        }
        if !url_allowed(address, Self::loopback(ctx)) {
            return Err(ProtoError::bad_request(BAD_ADDRESS));
        }
        let origin = origin_of(address).ok_or_else(|| ProtoError::bad_request(BAD_ADDRESS))?;
        if has_test_overrides(&ctx.data.root) && !is_loopback_origin(&origin) {
            return Err(ProtoError::new(ErrorCode::Unavailable, TEST_HOST));
        }
        Ok(origin)
    }

    fn site(ctx: &HostCtx) -> Result<String, ProtoError> {
        let settings = ctx.store()?.get_settings().map_err(store_err)?;
        Self::site_from(ctx, &settings.site_url_or_default())
    }

    fn poll_wait(ctx: &HostCtx, interval: Duration) -> Duration {
        test_overrides(&ctx.data.root)
            .web_view_poll_every
            .unwrap_or(interval)
    }

    /// `website.link_view`: the pending link's code, page and expiry (the real window only).
    pub fn link_view(&self, ctx: &HostCtx) -> Option<PendingLink> {
        if ctx.sandbox || ctx.demo {
            return None;
        }
        self.lock().pending.as_ref().map(|p| PendingLink {
            user_code: p.user_code.clone(),
            verify_url: p.verify_url.clone(),
            expires_at: p.expires_at,
        })
    }

    fn start_result(&self, ctx: &HostCtx) -> LinkStartResult {
        LinkStartResult {
            web_view: self.status(ctx),
            link: self.link_view(ctx),
        }
    }

    /// `website.link_start`.
    pub async fn link_start(&self, ctx: &Arc<HostCtx>) -> Result<LinkStartResult, ProtoError> {
        Self::refuse_here(ctx)?;
        let _op = self.op.lock().await;
        {
            let inner = self.lock();
            if let Some(p) = &inner.pending
                && p.expires_at > ctx.now()
            {
                // Linking already: the same code, no second request.
                drop(inner);
                return Ok(self.start_result(ctx));
            }
        }
        if status_upload::upload_url(ctx).is_some() && status_upload::token(ctx).is_some() {
            return Err(ProtoError::conflict(ALREADY_ON));
        }
        let site = Self::site(ctx)?;
        let token = new_token()?;
        let body = serde_json::to_vec(&serde_json::json!({
            "token_hash": token_hash(&token),
            "pc_name": pc_name_of(&ctx.host_name),
            "app_version": env!("CARGO_PKG_VERSION"),
        }))
        .map_err(|e| ProtoError::internal(e.to_string()))?;
        {
            let mut inner = self.lock();
            inner.failed = None;
            inner.recheck_problem = None;
        }
        set_problem(ctx, None);
        let reply = self
            .post(&format!("{site}/api/link/start"), None, Some(body))
            .await;
        match read_start(reply, &site, Self::loopback(ctx)) {
            StartOutcome::Started {
                user_code,
                verify_url,
                expires_in,
                interval,
            } => {
                let record = PendingRecord {
                    token: token.0.clone(),
                    site,
                    user_code,
                    verify_url,
                    expires_at: ctx.now().add_secs(expires_in as i64),
                    interval_secs: interval,
                };
                drop(token);
                if let Err(e) = kv_put_json(ctx, PENDING_KV, &record) {
                    tracing::warn!("web view: cannot keep the pending link: {}", e.message);
                }
                tracing::info!(expires_in, interval, "web view: waiting for the sign-in");
                self.resume(ctx, record);
            }
            StartOutcome::Failed(sentence) => {
                tracing::info!("web view: the link did not start: {sentence}");
                self.lock().failed = Some(sentence);
            }
        }
        publish_status(ctx);
        Ok(self.start_result(ctx))
    }

    /// Hold `record` as the pending link and poll for it.
    fn resume(&self, ctx: &Arc<HostCtx>, record: PendingRecord) {
        let round = {
            let mut inner = self.lock();
            inner.round += 1;
            let round = inner.round;
            inner.pending = Some(Pending {
                round,
                token: Secret(record.token),
                site: record.site,
                user_code: record.user_code,
                verify_url: record.verify_url,
                expires_at: record.expires_at,
                interval: Duration::from_secs(record.interval_secs),
                waiting: None,
                cancel: Arc::new(Notify::new()),
            });
            round
        };
        tokio::spawn(poll_loop(ctx.clone(), round));
    }

    /// `website.link_cancel`: forget the pending link (or a failed one).
    pub async fn link_cancel(&self, ctx: &Arc<HostCtx>) -> Result<WebViewStatus, ProtoError> {
        Self::refuse_here(ctx)?;
        let _op = self.op.lock().await;
        let taken = self.take_pending();
        self.lock().failed = None;
        kv_del(ctx, PENDING_KV);
        set_problem(ctx, None);
        publish_status(ctx);
        if let Some(p) = taken {
            tracing::info!("web view: the pending link was cancelled");
            // In case the user pressed Connect on the website just now: disconnect it there.
            let ctx2 = ctx.clone();
            tokio::spawn(async move {
                let svc = &ctx2.services.web_view;
                let _ = svc
                    .post(&format!("{}/api/link/unlink", p.site), Some(&p.token), None)
                    .await;
            });
        }
        Ok(self.status(ctx))
    }

    /// Take the pending link (bumping the generation so its poll loop stops).
    fn take_pending(&self) -> Option<Pending> {
        let mut inner = self.lock();
        inner.round += 1;
        let p = inner.pending.take();
        if let Some(p) = &p {
            p.cancel.notify_waiters();
            p.cancel.notify_one();
        }
        p
    }

    /// `website.unlink`: tell the website, then forget everything whatever it answered.
    pub async fn unlink(&self, ctx: &Arc<HostCtx>) -> Result<WebViewStatus, ProtoError> {
        Self::refuse_here(ctx)?;
        let op = self.op.lock().await;
        if let Some(p) = self.take_pending() {
            // Linking: as Cancel.
            drop(op);
            kv_del(ctx, PENDING_KV);
            let ctx2 = ctx.clone();
            tokio::spawn(async move {
                let svc = &ctx2.services.web_view;
                let _ = svc
                    .post(&format!("{}/api/link/unlink", p.site), Some(&p.token), None)
                    .await;
            });
            self.lock().failed = None;
            set_problem(ctx, None);
            publish_status(ctx);
            return Ok(self.status(ctx));
        }
        self.lock().failed = None;
        let token = status_upload::token(ctx);
        let upload = status_upload::upload_url(ctx);
        let link: Option<LinkRecord> = kv_get_json(ctx, LINK_KV);
        let mut problem = None;
        if let Some(token) = token.map(Secret) {
            // The site the link was made with, else the address set; the token is sent only
            // to the origin the status address is on (a token pasted by hand for another
            // address never goes to this site).
            let address = match &link {
                Some(l) => Ok(l.site.clone()),
                None => ctx
                    .store()
                    .and_then(|s| s.get_settings().map_err(store_err))
                    .map(|s| s.site_url_or_default()),
            };
            let site = address.ok().and_then(|a| Self::site_from(ctx, &a).ok());
            let same = match (&site, &upload) {
                (Some(site), Some(url)) => on_site(url, site, Self::loopback(ctx)),
                (Some(_), None) => link.is_some(),
                _ => false,
            };
            if let (Some(site), true) = (site, same) {
                let reply = self
                    .post(&format!("{site}/api/link/unlink"), Some(&token), None)
                    .await;
                match reply {
                    Ok(r) if (200..300).contains(&r.status) || r.status == 401 => {
                        tracing::info!("web view: disconnected on the website");
                    }
                    Ok(r) => {
                        tracing::info!(
                            status = r.status,
                            "web view: the website did not confirm the disconnect"
                        );
                        problem = Some(NOT_UNLINKED);
                    }
                    Err(_) => problem = Some(NOT_UNLINKED),
                }
            }
        }
        self.turn_off(ctx, problem)?;
        Ok(self.status(ctx))
    }

    /// Forget the token, the status address, the outbox, the link record and the last-sent
    /// time; show `problem` while off.
    fn turn_off(&self, ctx: &Arc<HostCtx>, problem: Option<&str>) -> Result<(), ProtoError> {
        let svc = &ctx.services.status_upload;
        svc.set_token(ctx, "")?;
        {
            let store = ctx.store()?;
            let mut settings = store.get_settings().map_err(store_err)?;
            if settings.status_upload_url.is_some() {
                settings.status_upload_url = None;
                store
                    .set_settings(&settings, ctx.now())
                    .map_err(store_err)?;
            }
        }
        svc.clear_outbox(ctx)?;
        svc.forget_last_sent(ctx);
        kv_del(ctx, LINK_KV);
        kv_del(ctx, GITHUB_OFFER_KV);
        kv_del(ctx, GITHUB_DECLINED_KV);
        set_problem(ctx, problem);
        {
            let mut inner = self.lock();
            inner.recheck_problem = None;
            inner.failed = None;
        }
        tracing::info!("web view: off");
        publish_status(ctx);
        Ok(())
    }

    /// End the pending link `round` (if it is still the one): off with `problem` kept, or
    /// failing with it.
    fn finish(&self, ctx: &Arc<HostCtx>, round: u64, problem: &str, failing: bool) {
        {
            let mut inner = self.lock();
            if inner.pending.as_ref().is_none_or(|p| p.round != round) {
                return;
            }
            inner.pending = None;
            if failing {
                inner.failed = Some(problem.to_string());
            }
        }
        kv_del(ctx, PENDING_KV);
        if !failing {
            set_problem(ctx, Some(problem));
        }
        tracing::info!("web view: the link ended: {problem}");
        publish_status(ctx);
    }

    /// The website approved the pending link `round`: store the token and the address, so the
    /// status upload sends from now on.
    fn approve(&self, ctx: &Arc<HostCtx>, round: u64, a: Approved) {
        let pending = {
            let mut inner = self.lock();
            match inner.pending.take_if(|p| p.round == round) {
                Some(p) => p,
                None => return,
            }
        };
        let saved = save_link(ctx, &pending, &a);
        kv_del(ctx, PENDING_KV);
        if let Err(e) = saved {
            tracing::warn!("web view: the connection could not be saved: {}", e.message);
            let _ = ctx.services.status_upload.set_token(ctx, "");
            self.lock().failed = Some(NOT_SAVED.to_string());
            let ctx2 = ctx.clone();
            tokio::spawn(async move {
                let svc = &ctx2.services.web_view;
                let _ = svc
                    .post(
                        &format!("{}/api/link/unlink", pending.site),
                        Some(&pending.token),
                        None,
                    )
                    .await;
            });
            publish_status(ctx);
            return;
        }
        set_problem(ctx, None);
        tracing::info!("web view: on");
        ctx.services.status_upload.nudge();
        publish_status(ctx);
        // The name that arrives with the first approval is the user's own: looked up.
        self.github_maybe(ctx, a.github_login, FROM_FIRST_APPROVAL, false);
    }

    /// A poll answered `approved` for a link that was cancelled meanwhile: disconnect it.
    async fn unlink_stray(&self, site: &str, token: &Secret) {
        let _ = self
            .post(&format!("{site}/api/link/unlink"), Some(token), None)
            .await;
    }

    /// The re-check (at start and once a day): only while linked through Web view.
    pub async fn recheck(&self, ctx: &Arc<HostCtx>) -> Recheck {
        if ctx.sandbox || ctx.demo {
            return Recheck::NotLinked;
        }
        let _op = self.op.lock().await;
        let Some(link) = kv_get_json::<LinkRecord>(ctx, LINK_KV) else {
            return Recheck::NotLinked;
        };
        let (Some(token), Some(url)) = (status_upload::token(ctx), status_upload::upload_url(ctx))
        else {
            return Recheck::NotLinked;
        };
        let Ok(site) = Self::site_from(ctx, &link.site) else {
            tracing::warn!("web view: the linked website's address is not usable; not checked");
            return Recheck::NotLinked;
        };
        let loopback = Self::loopback(ctx);
        if !on_site(&url, &site, loopback) {
            // The status address was changed by hand to another site: the token is not sent
            // to the linked site's check.
            tracing::info!("web view: the status address is on another site; not checked");
            return Recheck::NotLinked;
        }
        let token = Secret(token);
        let reply = self
            .post(&format!("{site}/api/link/poll"), Some(&token), None)
            .await;
        match read_poll(reply, &site, loopback) {
            PollOutcome::Approved(a) => {
                let mut changed = self.lock().recheck_problem.take().is_some();
                if a.status_url != url {
                    if let Ok(store) = ctx.store()
                        && let Ok(mut s) = store.get_settings()
                    {
                        s.status_upload_url = Some(a.status_url.clone());
                        if let Err(e) = store.set_settings(&s, ctx.now()) {
                            tracing::warn!("web view: cannot update the status address: {e}");
                        }
                    }
                    changed = true;
                }
                if a.account != link.account || a.pc_name != link.pc_name {
                    let next = LinkRecord {
                        account: a.account.clone(),
                        pc_name: a.pc_name.clone(),
                        ..link.clone()
                    };
                    if let Err(e) = kv_put_json(ctx, LINK_KV, &next) {
                        tracing::warn!("web view: cannot update the link: {}", e.message);
                    }
                    changed = true;
                }
                if changed {
                    publish_status(ctx);
                }
                self.github_seen(ctx, &link, a.github_login);
                Recheck::Done
            }
            PollOutcome::Unknown => {
                tracing::info!("web view: the website no longer knows this PC; turning off");
                if let Err(e) = self.turn_off(ctx, Some(DISCONNECTED)) {
                    tracing::warn!("web view: cannot turn off: {}", e.message);
                }
                Recheck::Done
            }
            PollOutcome::Busy(_) => {
                tracing::info!("web view: the re-check did not reach the website; later");
                Recheck::Retry
            }
            PollOutcome::Stop(sentence) => {
                tracing::warn!("web view: the re-check's answer was refused: {sentence}");
                self.lock().recheck_problem = Some(sentence.to_string());
                publish_status(ctx);
                Recheck::Retry
            }
            PollOutcome::Pending | PollOutcome::Denied | PollOutcome::Expired => {
                tracing::info!("web view: an unexpected re-check answer; kept as it is");
                Recheck::Retry
            }
        }
    }

    /// A re-check's GitHub name (H7). The first approval's name is tried again when its look-up
    /// never finished; any other name is never looked up by itself: it waits for the user's
    /// answer in Settings (unless it was looked up before, answered `Not now`, or the look-up on
    /// connect is switched off).
    fn github_seen(&self, ctx: &Arc<HostCtx>, link: &LinkRecord, login: Option<String>) {
        let Some(login) = login.filter(|l| github_login_ok(l)) else {
            return;
        };
        let key = login.to_ascii_lowercase();
        if link.github_login.as_deref().map(str::to_ascii_lowercase) == Some(key.clone()) {
            self.github_maybe(ctx, Some(login), FROM_FIRST_APPROVAL, false);
            return;
        }
        let on = ctx
            .store()
            .ok()
            .and_then(|s| s.get_settings().ok())
            .is_some_and(|s| s.github_on_connect);
        let done: Vec<String> = kv_get_json(ctx, GITHUB_DONE_KV).unwrap_or_default();
        let declined: Vec<String> = kv_get_json(ctx, GITHUB_DECLINED_KV).unwrap_or_default();
        let waiting = ctx
            .store()
            .ok()
            .and_then(|s| s.kv_get(GITHUB_OFFER_KV).ok().flatten());
        if !on
            || done.contains(&key)
            || declined.contains(&key)
            || waiting.as_deref().map(str::to_ascii_lowercase) == Some(key.clone())
        {
            return;
        }
        match ctx.store().map(|s| s.kv_set(GITHUB_OFFER_KV, &login)) {
            Ok(Ok(())) => {
                tracing::info!(
                    "web view: the website shows another GitHub name; not looked up, the user is asked"
                );
                publish_status(ctx);
            }
            _ => tracing::warn!("web view: cannot keep the GitHub name to ask about"),
        }
    }

    /// `website.github_offer` (host PC only, H7): `Look up` the waiting name (its review says it
    /// came from a later check), or `Not now` (remembered for that name).
    pub async fn github_offer(
        &self,
        ctx: &Arc<HostCtx>,
        p: nv_proto::GithubOfferParams,
    ) -> Result<WebViewStatus, ProtoError> {
        Self::refuse_here(ctx)?;
        let waiting = ctx.store()?.kv_get(GITHUB_OFFER_KV).map_err(store_err)?;
        let Some(login) = waiting.filter(|l| github_login_ok(l)) else {
            kv_del(ctx, GITHUB_OFFER_KV);
            return Err(ProtoError::not_found(NO_GITHUB_OFFER));
        };
        kv_del(ctx, GITHUB_OFFER_KV);
        if p.look_up {
            tracing::info!("web view: the user chose to look up the GitHub name a check showed");
            self.github_maybe(ctx, Some(login), FROM_LATER_CHECK, true);
        } else {
            let mut declined: Vec<String> =
                kv_get_json(ctx, GITHUB_DECLINED_KV).unwrap_or_default();
            let key = login.to_ascii_lowercase();
            if !declined.contains(&key) {
                declined.push(key);
                kv_put_json(ctx, GITHUB_DECLINED_KV, &declined)?;
            }
            tracing::info!("web view: the user did not look up the GitHub name a check showed");
        }
        publish_status(ctx);
        Ok(self.status(ctx))
    }

    /// Web view: look a GitHub user up once (rules only, nothing written). `from` is the review's
    /// line saying where the name came from; `asked`: the user pressed `Look up` (the look-up on
    /// connect being off does not stop it).
    fn github_maybe(
        &self,
        ctx: &Arc<HostCtx>,
        login: Option<String>,
        from: &'static str,
        asked: bool,
    ) {
        let Some(login) = login else { return };
        if !github_login_ok(&login) {
            return;
        }
        let on = asked
            || ctx
                .store()
                .ok()
                .and_then(|s| s.get_settings().ok())
                .is_some_and(|s| s.github_on_connect);
        if !on {
            tracing::debug!("web view: the GitHub look-up is switched off");
            return;
        }
        let key = login.to_ascii_lowercase();
        let done: Vec<String> = kv_get_json(ctx, GITHUB_DONE_KV).unwrap_or_default();
        if done.contains(&key) {
            return;
        }
        if has_test_overrides(&ctx.data.root) && !ctx.services.import.has_github_stand_in() {
            tracing::info!("web view: a test host never reaches GitHub; the look-up is skipped");
            return;
        }
        {
            let mut running = self
                .github_running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !running.insert(key.clone()) {
                return;
            }
        }
        let ctx = ctx.clone();
        tokio::spawn(async move {
            let r = ctx
                .services
                .import
                .read_github(
                    &ctx,
                    ImportGithubParams {
                        user: login.clone(),
                        private: false,
                    },
                )
                .await;
            let svc = &ctx.services.web_view;
            match r {
                Ok(batch) => {
                    svc.mark_github_done(&ctx, &key);
                    let projects = batch
                        .entries
                        .iter()
                        .filter(|e| e.kind == EntryKind::Project)
                        .count();
                    if projects > 0 {
                        tracing::info!(
                            projects,
                            "web view: projects found on GitHub; waiting for the review"
                        );
                        svc.keep_found(&ctx, &login, batch, from);
                        crate::run::util::publish(&ctx, Event::ImportFound { user: login });
                    } else {
                        tracing::info!("web view: no public projects found on GitHub");
                    }
                }
                Err(e) if e.code == ErrorCode::NotFound => {
                    svc.mark_github_done(&ctx, &key);
                    tracing::info!("web view: that GitHub user was not found");
                }
                Err(e) => {
                    tracing::info!(
                        "web view: the GitHub look-up did not finish (tried again at the next check): {}",
                        e.message
                    );
                }
            }
            svc.github_running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&key);
        });
    }

    fn mark_github_done(&self, ctx: &HostCtx, key: &str) {
        let mut done: Vec<String> = kv_get_json(ctx, GITHUB_DONE_KV).unwrap_or_default();
        if !done.iter().any(|d| d == key) {
            done.push(key.to_string());
            if let Err(e) = kv_put_json(ctx, GITHUB_DONE_KV, &done) {
                tracing::warn!(
                    "web view: cannot remember the GitHub look-up: {}",
                    e.message
                );
            }
        }
    }

    fn keep_found(&self, ctx: &HostCtx, user: &str, batch: nv_core::ImportBatch, from: &str) {
        let mut found: Vec<FoundImport> = kv_get_json(ctx, FOUND_KV).unwrap_or_default();
        found.retain(|f| !f.user.eq_ignore_ascii_case(user));
        found.push(FoundImport {
            user: user.to_string(),
            title: format!("Projects found on GitHub for {user}"),
            batch,
            at: ctx.now(),
            from: from.to_string(),
        });
        let excess = found.len().saturating_sub(MAX_FOUND);
        found.drain(..excess);
        if let Err(e) = kv_put_json(ctx, FOUND_KV, &found) {
            tracing::warn!("web view: cannot keep the projects found: {}", e.message);
        }
    }

    /// `website.set_token` (`Connect by hand`) replaced the token: the link made through Web
    /// view is no longer the one in use, so it is never re-checked with the new token.
    pub fn forget_link_record(&self, ctx: &HostCtx) {
        kv_del(ctx, LINK_KV);
        self.lock().recheck_problem = None;
    }

    /// `import.take_found`: what the GitHub look-up found, handed over once.
    pub fn take_found(&self, ctx: &HostCtx) -> Result<Vec<FoundImport>, ProtoError> {
        let found: Vec<FoundImport> = kv_get_json(ctx, FOUND_KV).unwrap_or_default();
        if !found.is_empty() {
            ctx.store()?.kv_delete(FOUND_KV).map_err(store_err)?;
        }
        Ok(found)
    }

    /// Start the re-check loop and say what a restart in the middle of a link did (called once
    /// at host start).
    pub(crate) fn boot(&self, ctx: &Arc<HostCtx>, shutdown: watch::Receiver<bool>) {
        let _ = self.shutdown.set(shutdown.clone());
        if ctx.sandbox || ctx.demo {
            return;
        }
        let stored = ctx
            .store()
            .ok()
            .and_then(|s| s.kv_get(PENDING_KV).ok().flatten());
        if let Some(raw) = stored {
            match serde_json::from_str::<PendingRecord>(&raw) {
                Ok(r) if r.expires_at > ctx.now() && Self::site_from(ctx, &r.site).is_ok() => {
                    tracing::info!(
                        "web view: a link was pending when the host stopped; waiting for it again"
                    );
                    self.resume(ctx, r);
                }
                Ok(_) => {
                    kv_del(ctx, PENDING_KV);
                    set_problem(ctx, Some(RESTARTED));
                    tracing::info!("web view: a link pending when the host stopped has expired");
                }
                Err(_) => kv_del(ctx, PENDING_KV),
            }
        }
        tokio::spawn(recheck_loop(ctx.clone(), shutdown));
    }

    /// Ask for a re-check now (tests, and the window's `Try again` later).
    pub fn recheck_soon(&self) {
        self.recheck_soon.notify_one();
    }

    fn shutdown_rx(&self) -> Option<watch::Receiver<bool>> {
        self.shutdown.get().cloned()
    }
}

/// Store what an approval gives: the token under the upload's key, the status address, the
/// link record.
fn save_link(ctx: &HostCtx, pending: &Pending, a: &Approved) -> Result<(), ProtoError> {
    ctx.services
        .status_upload
        .set_token(ctx, &pending.token.0)?;
    {
        let store = ctx.store()?;
        let mut settings = store.get_settings().map_err(store_err)?;
        settings.status_upload_url = Some(a.status_url.clone());
        store
            .set_settings(&settings, ctx.now())
            .map_err(store_err)?;
    }
    kv_put_json(
        ctx,
        LINK_KV,
        &LinkRecord {
            site: pending.site.clone(),
            account: a.account.clone(),
            pc_name: a.pc_name.clone(),
            linked_at: ctx.now(),
            github_login: a.github_login.clone(),
        },
    )
}

async fn recheck_loop(ctx: Arc<HostCtx>, mut shutdown: watch::Receiver<bool>) {
    let o = test_overrides(&ctx.data.root);
    let every = o.web_view_recheck_every.unwrap_or(RECHECK_EVERY);
    let retry = o.web_view_retry_every.unwrap_or(RETRY_EVERY);
    let mut wait = Duration::ZERO;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = ctx.services.web_view.recheck_soon.notified() => {}
            _ = shutdown.changed() => return,
        }
        if *shutdown.borrow() {
            return;
        }
        let r = tokio::select! {
            r = ctx.services.web_view.recheck(&ctx) => r,
            _ = shutdown.changed() => return,
        };
        wait = if r == Recheck::Retry { retry } else { every };
    }
}

async fn poll_loop(ctx: Arc<HostCtx>, round: u64) {
    let svc = &ctx.services.web_view;
    let Some(mut shutdown) = svc.shutdown_rx() else {
        return;
    };
    let loopback = WebView::loopback(&ctx);
    let mut wait: Option<Duration> = None;
    loop {
        let (cancel, expires_at, base, site, token) = {
            let inner = svc.lock();
            match &inner.pending {
                Some(p) if p.round == round => (
                    p.cancel.clone(),
                    p.expires_at,
                    WebView::poll_wait(&ctx, p.interval),
                    p.site.clone(),
                    p.token.clone(),
                ),
                _ => return,
            }
        };
        let left = expires_at.secs_since(ctx.now());
        if left <= 0 {
            svc.finish(&ctx, round, EXPIRED, false);
            return;
        }
        let pause = wait
            .unwrap_or(base)
            .min(Duration::from_secs(left.unsigned_abs()));
        tokio::select! {
            _ = tokio::time::sleep(pause) => {}
            _ = cancel.notified() => return,
            _ = shutdown.changed() => return,
        }
        if *shutdown.borrow() {
            return;
        }
        if svc.lock().pending.as_ref().is_none_or(|p| p.round != round) {
            return;
        }
        if expires_at.secs_since(ctx.now()) <= 0 {
            svc.finish(&ctx, round, EXPIRED, false);
            return;
        }
        let reply = svc
            .post(&format!("{site}/api/link/poll"), Some(&token), None)
            .await;
        match read_poll(reply, &site, loopback) {
            PollOutcome::Pending => {
                wait = None;
                let cleared = {
                    let mut inner = svc.lock();
                    inner
                        .pending
                        .as_mut()
                        .filter(|p| p.round == round)
                        .and_then(|p| p.waiting.take())
                        .is_some()
                };
                if cleared {
                    publish_status(&ctx);
                }
            }
            PollOutcome::Approved(a) => {
                let ours = svc
                    .lock()
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.round == round);
                if ours {
                    svc.approve(&ctx, round, a);
                } else {
                    svc.unlink_stray(&site, &token).await;
                }
                return;
            }
            PollOutcome::Denied => {
                svc.finish(&ctx, round, DENIED, false);
                return;
            }
            PollOutcome::Expired => {
                svc.finish(&ctx, round, EXPIRED, false);
                return;
            }
            PollOutcome::Unknown => {
                svc.finish(&ctx, round, FORGOTTEN, false);
                return;
            }
            PollOutcome::Busy(retry_after) => {
                let doubled = wait.unwrap_or(base).saturating_mul(2);
                let asked = retry_after.map(Duration::from_secs).unwrap_or_default();
                let next = doubled.max(asked).min(MAX_BACKOFF).max(base);
                wait = Some(next);
                let line = format!(
                    "The website is busy. Nostavio will ask again in {}.",
                    wait_words(next.as_secs().max(1))
                );
                {
                    let mut inner = svc.lock();
                    if let Some(p) = inner.pending.as_mut().filter(|p| p.round == round) {
                        p.waiting = Some(line);
                    }
                }
                tracing::info!(
                    wait_secs = next.as_secs(),
                    "web view: the website is busy; backing off"
                );
                publish_status(&ctx);
            }
            PollOutcome::Stop(sentence) => {
                svc.finish(&ctx, round, sentence, true);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "https://nostavio.example";

    fn reply(status: u16, body: &str) -> Result<Reply, Fail> {
        Ok(Reply {
            status,
            body: body.as_bytes().to_vec(),
            retry_after: None,
        })
    }

    #[test]
    fn the_token_has_the_contract_shape_and_its_hash_is_sha256_hex() {
        let t = new_token().unwrap();
        assert!(t.0.starts_with("nvs_"));
        let rest = &t.0[4..];
        assert_eq!(rest.len(), 43);
        assert!(
            rest.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_eq!(URL_SAFE_NO_PAD.decode(rest).unwrap().len(), 32);
        let h = token_hash(&t);
        assert_eq!(h.len(), 64);
        assert!(
            h.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_ne!(new_token().unwrap().0, t.0, "fresh every time");
        assert_eq!(format!("{t:?}"), "<redacted>");
        // A known value: SHA-256 of `abc`.
        assert_eq!(
            token_hash(&Secret("abc".into())),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn github_names_follow_githubs_rules() {
        for ok in ["juno-marsh", "a", "A1", &"x".repeat(39)] {
            assert!(github_login_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "-juno",
            "juno-",
            "ju--no",
            "ju_no",
            "ju.no",
            "juno/../x",
            "ju no",
            &"x".repeat(40),
            "jüno",
        ] {
            assert!(!github_login_ok(bad), "{bad}");
        }
    }

    /// H9b: a line the website gives to show is refused when it holds a format character
    /// (zero-width, bidirectional, tag) as well as a control character; this PC's name is sent
    /// without them.
    #[test]
    fn format_characters_are_refused_in_lines_and_dropped_from_the_pc_name() {
        for bad in [
            "juno\u{200B}@example.com",
            "juno@example.com\u{202E}moc.live",
            "\u{2066}juno@example.com\u{2069}",
            "juno@exam\u{00AD}ple.com",
            "juno@example.com\u{FEFF}",
            "juno\u{E0041}@example.com",
            "juno\u{7}@example.com",
        ] {
            assert_eq!(plain_line(bad, 254), None, "{bad:?}");
        }
        assert_eq!(
            plain_line(" juno@example.com ", 254).as_deref(),
            Some("juno@example.com")
        );
        assert_eq!(plain_line("Jünö Marsh", 254).as_deref(), Some("Jünö Marsh"));
        assert_eq!(pc_name_of("STUDIO\u{200D}-\u{202E}PC"), "STUDIO-PC");
        assert_eq!(pc_name_of("\u{200B}\u{200C}"), "This PC");
        for c in [
            '\u{200B}',
            '\u{200F}',
            '\u{202A}',
            '\u{2069}',
            '\u{FEFF}',
            '\u{E007F}',
        ] {
            assert!(is_format_char(c), "{c:?}");
        }
        for c in ['a', ' ', '\u{00E9}', '\u{4E2D}', '\u{1F30A}', '-'] {
            assert!(!is_format_char(c), "{c:?}");
        }
        // An approved answer with a hidden character in the account is refused whole.
        let site = "https://nostavio.example";
        let body = r#"{"state":"approved","status_url":"https://nostavio.example/api/status","pc_name":"STUDIO-PC","account":"juno@example.com\u200e"}"#;
        assert!(!matches!(
            read_poll(reply(200, body), site, false),
            PollOutcome::Approved(_)
        ));
    }

    #[test]
    fn codes_names_and_origins() {
        assert!(user_code_ok("ABCD-EFGH") && user_code_ok("K7QX-4MRN"));
        for bad in [
            "abcd-efgh",
            "ABCDEFGH",
            "ABCD-EFG",
            "ABCD_EFGH",
            "ABCD-EFGHI",
        ] {
            assert!(!user_code_ok(bad), "{bad}");
        }
        assert_eq!(pc_name_of("  STUDIO\u{7}-PC \n"), "STUDIO-PC");
        assert_eq!(pc_name_of(""), "This PC");
        assert_eq!(pc_name_of(&"m".repeat(90)).chars().count(), MAX_PC_NAME);
        assert_eq!(
            origin_of("https://Nostavio.example/app?x=1").as_deref(),
            Some(SITE)
        );
        assert_eq!(
            origin_of("http://127.0.0.1:5123/x").as_deref(),
            Some("http://127.0.0.1:5123")
        );
        assert_eq!(origin_of("https://u:p@nostavio.example/"), None);
        assert_eq!(origin_of("ftp://nostavio.example/"), None);
        assert!(on_site("https://nostavio.example/api/status", SITE, false));
        assert!(!on_site("https://evil.example/api/status", SITE, false));
        assert!(!on_site(
            "https://nostavio.example.evil.example/",
            SITE,
            false
        ));
        assert!(!on_site(
            "https://nostavio.example:8443/api/status",
            SITE,
            false
        ));
        assert!(!on_site("http://nostavio.example/api/status", SITE, false));
        assert!(!on_site(
            "https://user@nostavio.example/api/status",
            SITE,
            false
        ));
    }

    #[test]
    fn start_answers_are_read_strictly() {
        let good = r#"{"user_code":"ABCD-EFGH","verify_url":"https://nostavio.example/app/connect?code=ABCD-EFGH","expires_in":600,"interval":5}"#;
        assert!(matches!(
            read_start(reply(200, good), SITE, false),
            StartOutcome::Started {
                interval: 5,
                expires_in: 600,
                ..
            }
        ));
        let off = good.replace("https://nostavio.example/", "https://evil.example/");
        assert_eq!(
            read_start(reply(200, &off), SITE, false),
            StartOutcome::Failed(OFF_ORIGIN.into())
        );
        for bad in [
            r#"{"user_code":"abcd","verify_url":"https://nostavio.example/","expires_in":600,"interval":5}"#,
            r#"{"user_code":"ABCD-EFGH","verify_url":"https://nostavio.example/","expires_in":0,"interval":5}"#,
            r#"{"user_code":"ABCD-EFGH","verify_url":"https://nostavio.example/","expires_in":600,"interval":0}"#,
            r#"{"user_code":"ABCD-EFGH","verify_url":"https://nostavio.example/","expires_in":"600","interval":5}"#,
            "not json",
        ] {
            assert_eq!(
                read_start(reply(200, bad), SITE, false),
                StartOutcome::Failed(UNKNOWN_ANSWER.into()),
                "{bad}"
            );
        }
        assert_eq!(
            read_start(reply(503, ""), SITE, false),
            StartOutcome::Failed(NOT_READY.into())
        );
        assert_eq!(
            read_start(reply(400, ""), SITE, false),
            StartOutcome::Failed(REFUSED.into())
        );
        let busy = Ok(Reply {
            status: 429,
            body: Vec::new(),
            retry_after: Some(120),
        });
        assert!(
            matches!(read_start(busy, SITE, false), StartOutcome::Failed(s) if s.contains("about 2 minutes"))
        );
        assert_eq!(
            read_start(Err(Fail::Network), SITE, false),
            StartOutcome::Failed(UNREACHABLE.into())
        );
        assert_eq!(
            read_start(Err(Fail::Refused(REDIRECTED)), SITE, false),
            StartOutcome::Failed(REDIRECTED.into())
        );
    }

    #[test]
    fn poll_answers_are_read_strictly() {
        assert_eq!(
            read_poll(reply(200, r#"{"state":"pending"}"#), SITE, false),
            PollOutcome::Pending
        );
        assert_eq!(
            read_poll(reply(200, r#"{"state":"denied"}"#), SITE, false),
            PollOutcome::Denied
        );
        assert_eq!(
            read_poll(reply(410, r#"{"state":"expired"}"#), SITE, false),
            PollOutcome::Expired
        );
        assert_eq!(read_poll(reply(401, ""), SITE, false), PollOutcome::Unknown);
        assert_eq!(
            read_poll(reply(503, ""), SITE, false),
            PollOutcome::Busy(None)
        );
        assert_eq!(
            read_poll(reply(200, r#"{"state":"maybe"}"#), SITE, false),
            PollOutcome::Stop(UNKNOWN_ANSWER)
        );
        assert_eq!(
            read_poll(reply(404, ""), SITE, false),
            PollOutcome::Stop(REFUSED)
        );
        let ok = r#"{"state":"approved","status_url":"https://nostavio.example/api/status","pc_name":"STUDIO-PC","account":"juno@example.com","github_login":"juno-marsh"}"#;
        assert_eq!(
            read_poll(reply(200, ok), SITE, false),
            PollOutcome::Approved(Approved {
                status_url: "https://nostavio.example/api/status".into(),
                pc_name: "STUDIO-PC".into(),
                account: "juno@example.com".into(),
                github_login: Some("juno-marsh".into()),
            })
        );
        let no_gh = ok.replace(r#""juno-marsh""#, "null");
        assert!(matches!(
            read_poll(reply(200, &no_gh), SITE, false),
            PollOutcome::Approved(Approved {
                github_login: None,
                ..
            })
        ));
        let bad_gh = ok.replace("juno-marsh", "../../etc");
        assert!(matches!(
            read_poll(reply(200, &bad_gh), SITE, false),
            PollOutcome::Approved(Approved {
                github_login: None,
                ..
            })
        ));
        let off = ok.replace("https://nostavio.example/api", "https://evil.example/api");
        assert_eq!(
            read_poll(reply(200, &off), SITE, false),
            PollOutcome::Stop(OFF_ORIGIN)
        );
        let missing = r#"{"state":"approved","pc_name":"STUDIO-PC","account":"juno@example.com"}"#;
        assert_eq!(
            read_poll(reply(200, missing), SITE, false),
            PollOutcome::Stop(UNKNOWN_ANSWER)
        );
        let control = ok.replace("STUDIO-PC", "STUDIO\\u0007PC");
        assert_eq!(
            read_poll(reply(200, &control), SITE, false),
            PollOutcome::Stop(UNKNOWN_ANSWER)
        );
    }

    #[test]
    fn sentences_are_plain() {
        for s in [
            NO_ADDRESS,
            BAD_ADDRESS,
            NOT_HERE,
            TEST_HOST,
            ALREADY_ON,
            UNREACHABLE,
            NOT_READY,
            SITE_TROUBLE,
            REFUSED,
            OFF_ORIGIN,
            UNKNOWN_ANSWER,
            TOO_LONG,
            REDIRECTED,
            DENIED,
            EXPIRED,
            FORGOTTEN,
            RESTARTED,
            DISCONNECTED,
            NOT_UNLINKED,
            NOT_SAVED,
            NOT_SENDING,
        ] {
            assert!(!s.contains('\u{2014}'), "{s}");
            assert!(s.ends_with('.'), "{s}");
        }
    }
}
