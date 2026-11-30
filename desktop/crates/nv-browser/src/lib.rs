//! nv-browser: Chrome with the dedicated profile and Nostavio's own DevTools channel
//! (build spec section 9).
//!
//! - [`chrome`]: find Chrome; launch with `--user-data-dir=%LOCALAPPDATA%\Nostavio\chrome-profile`,
//!   `--remote-debugging-port=0` (port read from `DevToolsActivePort`), a visible window.
//! - [`cdp`]: the DevTools protocol client (targets, `Runtime.evaluate`, `DOM.setFileInputFiles`,
//!   `Page.startScreencast` with acks, `Input.dispatch*`, `Fetch.enable`).
//! - [`Browser`]: what the host uses: open a tab, read the form outline (text, no screenshots),
//!   fill known Greenhouse and Lever forms by field name with the native setter and input events
//!   (then verify each value), upload the PDF, the submit gate, takeover screencast and input.
//! - Submit gate ([`gate`] has the rules and their limits): `Fetch.enable` is on in every tab
//!   before its first navigation, and in every frame, worker and popup the tab opens (they are
//!   held at start until it is). Non-GET requests to the known Greenhouse and Lever submit
//!   endpoints, form posts, form-encoded or multipart bodies, and same-site posts to
//!   submit-looking paths are failed (`Fetch.failRequest`: `Aborted` for navigations, so the
//!   filled page stays; `BlockedByClient` otherwise) and raise `BrowserEvent::SubmitBlocked`.
//!   `allow_submit` lets exactly one through (`SubmitAllowed`), then the gate is locked again.
//!   Unknown sites never get an automatic submit; the gate is the backstop.
//! - Field refs are computed from each field's identity (frame, kind, name or id or label), not
//!   stored on the page, so an unchanged page gives the same refs on every read and reload.
//! - [`FakeBrowser`]: an in-memory form for the host and tests.
//! - Round 3 (`nostavio-jobs-portals-build.md` §5.2): a per-tab [`GatePolicy`]
//!   ([`Browser::set_gate_policy`]), the step allowance ([`Browser::allow_step`]) and the step
//!   outline ([`Browser::read_step`]), with `StepPassed`, `StepBlocked` and `AuthFailed` events.
//!   `ChromeBrowser` applies the policy and the step allowance in its gate (`browser.rs`,
//!   `gate::classify_paused`) and reads steps with `form.js` (`step`: fields with their kinds,
//!   groups and repeater rows, controls, repeaters, errors, banners, busy, password and CAPTCHA
//!   flags, same-origin frames included). `set_field` refuses a password field
//!   ([`BrowserError::PasswordField`]). `FakeBrowser` scripts them for the host's wizard driver.
//! - Round 8 (security findings B1, B3, B4): the page script runs in an isolated world (its own
//!   JavaScript globals and DOM wrappers, created for the document the tab shows at each call),
//!   so a page cannot replace what it calls or read its state; every read, fill, press and
//!   upload first checks the tab's top-level URL from DevTools against the application's
//!   [`SitePin`] ([`Browser::pin_sites`]; off it: [`BrowserError::OffSite`], nothing read or
//!   typed); `set_field` never attaches a file ([`BrowserError::FileField`]): only
//!   [`Browser::upload`] does, and only a [`PreparedFile`] (a regular file inside the folders
//!   the host gives, its path checked as text before any file-system call); the one-shot submit
//!   allowance is spent only by a request to the pinned site.
//!
//! Tests use local replicas in `desktop/fixtures/forms/` served on loopback. Never automate a
//! real employer's form in a test or a spike.
//!
//! Owner: nv-browser.

mod browser;
pub mod cdp;
pub mod chrome;
pub mod gate;
mod keys;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::channel::mpsc;
use futures::future::BoxFuture;
use nv_core::Portal;
pub use nv_core::portal::SitePin;
use nv_core::wizard::{StepField, StepFieldKind, StepOutline};
use serde::{Deserialize, Serialize};

pub use gate::{GatePolicy, GateReason, GateVerdict};

pub use cdp::{Cdp, CdpEvent};
pub use chrome::{
    Chrome, ChromeLaunch, find_browser, find_chrome, find_edge, is_default_profile,
    kill_profile_processes, profile_dir, profile_processes,
};

#[derive(Debug, thiserror::Error)]
pub enum BrowserError {
    #[error("Chrome was not found")]
    ChromeNotFound,
    #[error("cannot launch Chrome: {0}")]
    Launch(String),
    #[error("DevTools connection: {0}")]
    DevTools(String),
    #[error("DevTools error {code}: {message}")]
    Cdp { code: i64, message: String },
    #[error("timed out waiting for {0}")]
    Timeout(&'static str),
    #[error("no such tab")]
    NoSuchTab,
    #[error("no such field `{0}`")]
    NoSuchField(String),
    /// The page differs materially from what was expected; ask the user.
    #[error("the form changed: {0}")]
    FormChanged(String),
    /// This browser does not do that (yet).
    #[error("not supported: {0}")]
    Unsupported(&'static str),
    /// Round 3: a password field. The host never types a password; the user does, through
    /// takeover. Nothing was set.
    #[error("`{0}` is a password field: the user types it")]
    PasswordField(String),
    /// Round 8: the tab's page is not on the application's site (or is plain `http` off this
    /// PC): nothing was read or typed. `host` says where it is (`nv_core::portal::shown_host`).
    #[error("the tab is on {host}, not on the application's site")]
    OffSite { host: String, insecure: bool },
    /// Round 8: the field takes a file. A value is never a path: only [`Browser::upload`]
    /// attaches a file. Nothing was set.
    #[error("`{0}` takes a file; use the upload tool")]
    FileField(String),
    /// Round 8: not a file the host prepared for this application (see [`PreparedFile`]).
    /// Nothing was attached.
    #[error("not a file prepared for this application: {0}")]
    UploadRefused(&'static str),
    /// Round 8: outside the sandbox, an address on this PC, its network or a link-local one.
    #[error(
        "{0} is a private address (this PC, its network or link-local); only public sites are opened"
    )]
    PrivateAddress(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, BrowserError>;

/// A tab Nostavio controls (DevTools target id).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TabId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldKind {
    Text,
    Textarea,
    Select,
    Checkbox,
    Radio,
    File,
    Other,
}

/// One field of the page's form outline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormField {
    /// Stable reference for `set_field` / `click` / `upload` (e.g. `f12`).
    pub field_ref: String,
    pub label: String,
    /// The input's `name` attribute.
    pub name: String,
    pub kind: FieldKind,
    pub required: bool,
    pub options: Vec<String>,
    /// Current value. Selects and radios: the chosen option's text; a single checkbox: `true`
    /// or empty; checkbox groups and multi-selects: the chosen options joined by ` | `; file
    /// inputs: the attached file names (empty when none).
    pub value: String,
    /// Round 8 (B5): `label` is the one the user sees, and the field also carries a different
    /// label only assistive tech hears (an `aria-label`, or hidden text it is labelled by).
    #[serde(default)]
    pub label_differs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormOutline {
    pub url: String,
    pub title: String,
    pub fields: Vec<FormField>,
}

impl FormOutline {
    /// The outline as text for the agent's `page_read` (one field per line). Values are not
    /// included, only whether a field is filled.
    pub fn to_text(&self) -> String {
        let mut out = format!("{}\n{}\n", self.title, self.url);
        for f in &self.fields {
            let req = if f.required { " *" } else { "" };
            let state = if f.value.is_empty() {
                "empty"
            } else {
                "filled"
            };
            let options = if f.options.is_empty() {
                String::new()
            } else {
                format!(" options: {}", f.options.join(" | "))
            };
            // The label the user sees; a different hidden one is never shown.
            let differs = if f.label_differs {
                " (its screen-reader label differs; this is the one on screen)"
            } else {
                ""
            };
            out.push_str(&format!(
                "[{}] {:?} \"{}\"{req} ({state}){options}{differs}\n",
                f.field_ref, f.kind, f.label
            ));
        }
        out
    }
}

/// Most characters of visible text [`PageText::text`] carries.
pub const PAGE_TEXT_MAX: usize = 1500;
/// Most headings [`PageText::headings`] carries (each cut to [`PAGE_HEADING_MAX`]).
pub const PAGE_HEADINGS_MAX: usize = 6;
pub const PAGE_HEADING_MAX: usize = 200;

/// What a page shows, as bounded text: the host's confirmation and CAPTCHA checks read this
/// (never a screenshot). Values the user typed into fields are not part of it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageText {
    pub url: String,
    pub title: String,
    /// Live regions (`[role=status]`, `[role=alert]`, `[aria-live]`) first, then `h1`-`h3`,
    /// `[role=heading]` and confirmation-looking blocks, in page order.
    pub headings: Vec<String>,
    /// The start of the page's visible text (at most [`PAGE_TEXT_MAX`] characters).
    pub text: String,
    /// A visible CAPTCHA challenge (reCAPTCHA checkbox or challenge, hCaptcha, Turnstile).
    /// Greenhouse's invisible reCAPTCHA does not count.
    pub captcha: bool,
}

fn cut(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

impl PageText {
    /// Apply the bounds (implementations call this on what the page returned).
    pub fn bounded(mut self) -> PageText {
        self.title = cut(&self.title, PAGE_HEADING_MAX);
        self.headings = self
            .headings
            .iter()
            .map(|h| cut(h, PAGE_HEADING_MAX))
            .filter(|h| !h.is_empty())
            .take(PAGE_HEADINGS_MAX)
            .collect();
        self.text = cut(&self.text, PAGE_TEXT_MAX);
        self
    }

    /// Title, headings and the start of the text, one per line.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for line in std::iter::once(&self.title)
            .chain(&self.headings)
            .chain(std::iter::once(&self.text))
        {
            if !line.trim().is_empty() {
                out.push_str(line.trim());
                out.push('\n');
            }
        }
        out
    }
}

/// Only these URLs may load in loopback-only mode ([`ChromeBrowser::set_loopback_only`]):
/// `http`/`https`/`ws`/`wss` to `127.0.0.1`, and the schemes that never reach a network
/// (`about:`, `data:`, `blob:`).
pub fn loopback_url(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else {
        return false;
    };
    match u.scheme() {
        "about" | "data" | "blob" => true,
        "http" | "https" | "ws" | "wss" => {
            u.host() == Some(url::Host::Ipv4(std::net::Ipv4Addr::LOCALHOST))
        }
        _ => false,
    }
}

/// Chrome flags for loopback-only mode: no name resolves except to `127.0.0.1` (so neither a
/// page nor Chrome's own services can reach another host by name), and Chrome's background
/// traffic (updates, sync, pings, default apps) is off.
pub const LOOPBACK_ONLY_ARGS: &[&str] = &[
    chrome::LOOPBACK_RESOLVER_RULE,
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
    "--disable-default-apps",
    "--disable-domain-reliability",
    "--no-pings",
    "--metrics-recording-only",
];

/// Round 8 (B1): a file the host itself produced for one application, the only thing
/// [`Browser::upload`] attaches. Built only by [`PreparedFile::checked`]:
///
/// 1. the path is checked as text first, before any file-system call that could reach the
///    network ([`plain_local_path`]): no UNC (`\\host\share`), no `\\?\` or `\\.\` prefix, no
///    device name, no drive-relative or relative path, no `..`, no alternate data stream, and
///    it must sit by its text under one of `roots`;
/// 2. then it is canonicalised and must be a regular file inside one of the canonicalised
///    `roots` (a link out of them is refused).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedFile {
    path: PathBuf,
}

impl PreparedFile {
    /// `path` as a prepared file, if it passes the checks above against `roots` (the
    /// application's own uploads folder and the rendered versions folder, from the host).
    pub fn checked(path: &std::path::Path, roots: &[PathBuf]) -> Result<PreparedFile> {
        plain_local_path(path).map_err(BrowserError::UploadRefused)?;
        let roots: Vec<PathBuf> = roots
            .iter()
            .filter(|r| plain_local_path(r).is_ok())
            .cloned()
            .collect();
        if !roots.iter().any(|r| lexically_under(path, r)) {
            return Err(BrowserError::UploadRefused(
                "outside this application's own folders",
            ));
        }
        let canon = std::fs::canonicalize(path)
            .map_err(|_| BrowserError::UploadRefused("the file does not exist"))?;
        let inside = roots.iter().any(|r| {
            std::fs::canonicalize(r).is_ok_and(|root| canon.starts_with(&root) && canon != root)
        });
        if !inside {
            return Err(BrowserError::UploadRefused(
                "outside this application's own folders",
            ));
        }
        let meta = std::fs::metadata(&canon)
            .map_err(|_| BrowserError::UploadRefused("the file does not exist"))?;
        if !meta.is_file() {
            return Err(BrowserError::UploadRefused("not a regular file"));
        }
        Ok(PreparedFile { path: canon })
    }

    /// The canonical path (as `DOM.setFileInputFiles` gets it).
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// The file's name, as the page shows it once attached.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Windows device names (a component with one of these as its stem opens the device).
const DEVICE_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "conin$", "conout$", "clock$", "com1", "com2", "com3", "com4",
    "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7",
    "lpt8", "lpt9",
];

/// Round 8 (B1): `path` is a plain, absolute, local file path, judged from its text alone (no
/// file-system call, so nothing reaches the network). On Windows: a drive letter, a colon and a
/// separator (`C:\...`); never `\\server\share`, `//server/share`, `\\?\`, `\\.\` or `\??\`;
/// never relative or drive-relative (`C:file`, `\file`); no `.` or `..`; no device name (`NUL`,
/// `COM1.txt`); no alternate data stream (`a.pdf:x`); no component ending in a dot or a space;
/// no wildcard. Elsewhere: an absolute path with no `.` or `..`. `Err` says why.
pub fn plain_local_path(path: &std::path::Path) -> std::result::Result<(), &'static str> {
    let Some(s) = path.to_str() else {
        return Err("the path is not plain text");
    };
    if s.is_empty() || s.chars().any(char::is_control) {
        return Err("the path is empty or has control characters");
    }
    if cfg!(windows) {
        let b = s.as_bytes();
        let sep = |c: u8| c == b'\\' || c == b'/';
        if b.len() >= 2 && sep(b[0]) && sep(b[1]) {
            return Err("a network or device path");
        }
        if s.starts_with("\\??\\") {
            return Err("a device path");
        }
        let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && sep(b[2]);
        if !drive {
            return Err("not an absolute path on a drive of this PC");
        }
        for part in s[3..].split(['\\', '/']) {
            if part.is_empty() {
                continue;
            }
            if part == "." || part == ".." {
                return Err("the path has `.` or `..`");
            }
            if part.contains(':') {
                return Err("an alternate data stream or a device path");
            }
            if part.ends_with('.') || part.ends_with(' ') {
                return Err("a name ending in a dot or a space");
            }
            if part
                .chars()
                .any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
            {
                return Err("a name with a wildcard or a reserved character");
            }
            let stem = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_lowercase();
            if DEVICE_NAMES.contains(&stem.as_str()) {
                return Err("a device name");
            }
        }
        Ok(())
    } else {
        if !s.starts_with('/') || s.starts_with("//") {
            return Err("not an absolute local path");
        }
        if s.split('/').any(|p| p == "." || p == "..") {
            return Err("the path has `.` or `..`");
        }
        Ok(())
    }
}

/// `path` sits under `root` by their text (components compared without case on Windows), with
/// at least one component more.
fn lexically_under(path: &std::path::Path, root: &std::path::Path) -> bool {
    let norm = |p: &std::path::Path| -> Vec<String> {
        p.components()
            .filter(|c| !matches!(c, std::path::Component::CurDir))
            .map(|c| {
                let s = c.as_os_str().to_string_lossy().replace('/', "\\");
                if cfg!(windows) {
                    s.to_ascii_lowercase()
                } else {
                    s
                }
            })
            .collect()
    };
    let (p, r) = (norm(path), norm(root));
    !r.is_empty() && p.len() > r.len() && p[..r.len()] == r[..]
}

/// A value for a known form, by field name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillValue {
    pub name: String,
    pub value: String,
}

/// What a known-form fill did. Every value is read back after entry.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillReport {
    pub set: Vec<String>,
    pub verified: Vec<String>,
    /// (name, value actually on the page).
    pub mismatched: Vec<(String, String)>,
    /// Names not found on the page.
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PointerButton {
    Left,
    Middle,
    Right,
}

/// The size (CSS pixels) every application tab is laid out at, set when the tab is created:
/// a landscape desktop page, whatever the browser window's own size. The takeover window draws
/// it at 1:1 at its default size.
pub const TAB_VIEWPORT: (u32, u32) = (1280, 720);

/// Takeover input in screencast CSS pixels (the host maps `nv_proto::TabInput` to this,
/// field for field). Mouse events carry the modifier keys held, as `TabInput` does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PageInput {
    MouseMove {
        x: f32,
        y: f32,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    MouseDown {
        x: f32,
        y: f32,
        button: PointerButton,
        clicks: u8,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    MouseUp {
        x: f32,
        y: f32,
        button: PointerButton,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    Wheel {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    Key {
        key: String,
        down: bool,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    },
    Text {
        text: String,
    },
}

/// Things that happen in a controlled tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BrowserEvent {
    Frame {
        tab: TabId,
        jpeg: Vec<u8>,
        width: u32,
        height: u32,
        frame_seq: u64,
    },
    /// The gate failed a submit request (no live approval).
    SubmitBlocked {
        tab: TabId,
        url: String,
    },
    /// An allowed submit request went through.
    SubmitAllowed {
        tab: TabId,
        url: String,
    },
    Navigated {
        tab: TabId,
        url: String,
    },
    /// A JavaScript dialog or a page asking for something only a person can do.
    Dialog {
        tab: TabId,
        message: String,
    },
    TabClosed {
        tab: TabId,
    },
    /// Round 3: a wizard step's save went through (a `StepSave` verdict). Method and path
    /// shape only (`gate::path_shape`): never a body, a query or a host.
    StepPassed {
        tab: TabId,
        method: String,
        path_shape: String,
    },
    /// Round 3: a request that looked like a step save was held (no live step allowance, or
    /// its cap or window was spent).
    StepBlocked {
        tab: TabId,
        url: String,
    },
    /// Round 3: a same-site request came back 401 or 403 (the session may be stale).
    AuthFailed {
        tab: TabId,
        status: u16,
    },
}

/// Submit endpoints the gate intercepts (URL patterns for `Fetch.enable`). Greenhouse and
/// Lever only; other portals have none and rely on the generic rules in [`gate`]. Only non-GET
/// requests matching these are held, so the host parts may be broad.
pub fn submit_patterns(portal: Portal) -> &'static [&'static str] {
    match portal {
        Portal::Greenhouse => gate::GREENHOUSE_SUBMIT,
        Portal::Lever => gate::LEVER_SUBMIT,
        _ => &[],
    }
}

/// What the host uses. Object-safe; the host holds an `Arc<dyn Browser>`.
pub trait Browser: Send + Sync {
    /// Open `url` in a new tab for an application; the gate is armed from the start.
    fn open<'a>(&'a self, application_id: &'a str, url: &'a str) -> BoxFuture<'a, Result<TabId>>;
    fn read_form<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<FormOutline>>;
    /// Known Greenhouse and Lever forms: set by name, then verify.
    fn fill_known<'a>(
        &'a self,
        tab: &'a TabId,
        portal: Portal,
        values: Vec<FillValue>,
    ) -> BoxFuture<'a, Result<FillReport>>;
    fn set_field<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, Result<()>>;
    /// Attach a file the host prepared for this application ([`PreparedFile`]) to the file input
    /// with this ref (round 8: the one way a file reaches a page; `set_field` never does).
    fn upload<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        file: PreparedFile,
    ) -> BoxFuture<'a, Result<()>>;
    fn click<'a>(&'a self, tab: &'a TabId, field_ref: &'a str) -> BoxFuture<'a, Result<()>>;
    /// Let exactly one gated submit request through for this tab.
    fn allow_submit<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<()>>;
    fn start_screencast<'a>(
        &'a self,
        tab: &'a TabId,
        max_width: u32,
        max_height: u32,
    ) -> BoxFuture<'a, Result<()>>;
    fn stop_screencast<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<()>>;
    fn input<'a>(&'a self, tab: &'a TabId, input: PageInput) -> BoxFuture<'a, Result<()>>;
    /// Accept or dismiss the JavaScript dialog open in a tab (a [`BrowserEvent::Dialog`]);
    /// `prompt_text` answers a `prompt()`.
    fn handle_dialog<'a>(
        &'a self,
        tab: &'a TabId,
        accept: bool,
        prompt_text: Option<String>,
    ) -> BoxFuture<'a, Result<()>>;
    fn close<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<()>>;
    /// A new receiver of every `BrowserEvent` from now on.
    fn subscribe(&self) -> mpsc::UnboundedReceiver<BrowserEvent>;
    /// The page as bounded text: URL, title, headings, the start of the visible text, and
    /// whether a CAPTCHA challenge shows ([`PageText`]).
    fn page_text<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<PageText>>;
    /// The tab currently open for an application (`open` with that id), if any.
    fn tab_for(&self, application_id: &str) -> Option<TabId>;

    // ---- Round 3 (§5.2). Defaults keep every other implementation compiling and safe.

    /// Set the tab's gate patterns for a multi-step portal ([`GatePolicy`]); an empty policy is
    /// today's rules. Never loosens the submit rules: a policy can only add submit patterns and
    /// step-save patterns. Default: accepted and ignored.
    fn set_gate_policy<'a>(
        &'a self,
        _tab: &'a TabId,
        _policy: GatePolicy,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    /// Arm the step allowance: for `window`, at most `max_requests` same-site requests that
    /// match today's heuristics pass as step saves. Never a submit (a known endpoint, a policy
    /// submit pattern or body marker stays gated). Armed only by the host's wizard driver around
    /// an `Advance` control or a file upload. Default: `Unsupported`.
    fn allow_step<'a>(
        &'a self,
        _tab: &'a TabId,
        _window: Duration,
        _max_requests: u32,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Err(BrowserError::Unsupported("step allowance")) })
    }

    /// The current wizard step as an outline (fields, controls, repeaters, errors, progress,
    /// busy, password and CAPTCHA flags, banners). Default: the form outline as fields, with no
    /// controls ([`step_from_form`]).
    fn read_step<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<StepOutline>> {
        Box::pin(async move { Ok(step_from_form(&self.read_form(tab).await?)) })
    }

    /// Round 8 (B3): the sites the application's tab may show while it is read or filled,
    /// recorded before the tab is opened ([`SitePin::for_apply`]). Without one a tab is pinned to
    /// the site of the first URL it opens. Default: accepted and ignored (fakes).
    fn pin_sites(&self, _application_id: &str, _pin: SitePin) {}

    /// Round 8 (B3): `Ok` while the tab's top-level page (as DevTools reports it, not as the
    /// page says) is on its pin and on `https` (or `http` on this PC); else
    /// [`BrowserError::OffSite`]. Default: `Ok`.
    fn site_check<'a>(&'a self, _tab: &'a TabId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    /// Takeover: keyboard focus in the tab's page is on a control that a Space presses (a
    /// button, a link, a checkbox or radio, a select, or an element with such a role), not on
    /// something that takes text. The host counts the user's Space as a press only then, and
    /// sends it as a key press so the control acts on it. Default: `false` (a space is text).
    fn focus_is_control<'a>(&'a self, _tab: &'a TabId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }
}

/// A step outline from a plain form outline: the fields only (no controls, repeaters or flags
/// beyond a password field). The default `read_step`.
pub fn step_from_form(form: &FormOutline) -> StepOutline {
    StepOutline {
        url: form.url.clone(),
        title: form.title.clone(),
        fields: form
            .fields
            .iter()
            .map(|f| StepField {
                field_ref: f.field_ref.clone(),
                label: f.label.clone(),
                name: f.name.clone(),
                kind: match f.kind {
                    FieldKind::Text => StepFieldKind::Text,
                    FieldKind::Textarea => StepFieldKind::Textarea,
                    FieldKind::Select => StepFieldKind::Select,
                    FieldKind::Checkbox => StepFieldKind::Checkbox,
                    FieldKind::Radio => StepFieldKind::Radio,
                    FieldKind::File => StepFieldKind::File,
                    FieldKind::Other => StepFieldKind::Other,
                },
                required: f.required,
                options: f.options.clone(),
                value: f.value.clone(),
                ..StepField::default()
            })
            .collect(),
        ..StepOutline::default()
    }
}

/// The real browser over [`Chrome`] and [`Cdp`]. Construct with [`ChromeBrowser::start`] or
/// [`ChromeBrowser::from_chrome`]; end with [`ChromeBrowser::shutdown`] (dropping it leaves
/// the browser running, which is what a host restart wants).
pub struct ChromeBrowser {
    pub chrome: Chrome,
    inner: Arc<browser::Inner>,
    _pump: browser::PumpGuard,
}

/// An in-memory form: `open` returns tab `fake-1`, `read_form` returns `form`, `set_field` and
/// `fill_known` write values into it. The submit gate behaves like the real one: `allow_submit`
/// arms one allowance, and only a submit request ([`FakeBrowser::simulate_submit`]) that finds
/// it emits `SubmitAllowed`; without one it emits `SubmitBlocked`.
///
/// Round 3, for the wizard driver ([`FakeBrowser::script_steps`]): a queue of step outlines
/// (`read_step` returns the front; [`FakeBrowser::next_step`] moves on, and with
/// [`FakeBrowser::advance_on_click`] a click on one of the step's controls sends a step save
/// and moves on when it passes), the tab's gate policy, recorded `allow_step` calls, and
/// [`FakeBrowser::simulate_request`] / [`FakeBrowser::simulate_step_save`], which apply the
/// spec's verdict order (`gate::classify_with_policy`) with the live allowances.
pub struct FakeBrowser {
    form: Mutex<FormOutline>,
    subscribers: Mutex<Vec<mpsc::UnboundedSender<BrowserEvent>>>,
    /// Submit requests the gate will let through (0 or 1, as in `ChromeBrowser`).
    allowance: Mutex<u32>,
    /// `handle_dialog` calls, in order: `(accept, prompt_text)`.
    dialogs: Mutex<Vec<(bool, Option<String>)>>,
    /// What `page_text` shows beyond the form's URL and title ([`FakeBrowser::set_page`]).
    page: Mutex<PageText>,
    /// Application -> its tab (every application gets the one fake tab).
    apps: Mutex<std::collections::HashMap<String, TabId>>,
    /// Round 3: the wizard script and the step gate.
    wizard: Mutex<FakeWizard>,
    /// Round 8: the tab's pin (set at `open`), and the pins recorded per application.
    pin: Mutex<Option<SitePin>>,
    pins: Mutex<std::collections::HashMap<String, SitePin>>,
}

/// One `allow_step` call, as recorded by [`FakeBrowser`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepAllowance {
    pub tab: TabId,
    pub window: Duration,
    pub max_requests: u32,
}

/// What a simulated request did ([`FakeBrowser::simulate_request`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeOutcome {
    /// Passed as ordinary traffic.
    Passed,
    /// Passed as a step save (`StepPassed` emitted).
    StepPassed,
    /// A submit the one-shot submit allowance let through (`SubmitAllowed` emitted).
    SubmitAllowed,
    /// Held: a step-save-looking request (`StepBlocked`) or a submit (`SubmitBlocked`).
    Blocked(GateReason),
}

/// One request a page sends, for [`FakeBrowser::simulate_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeRequest {
    pub method: String,
    pub url: String,
    /// CDP resource type (`XHR`, `Fetch`, `Document`).
    pub resource_type: String,
    pub content_type: Option<String>,
    pub body: Option<String>,
}

#[derive(Default)]
struct FakeWizard {
    steps: VecDeque<StepOutline>,
    advance_on_click: bool,
    policy: GatePolicy,
    allowances: Vec<StepAllowance>,
    /// The live step allowance: until when, requests left.
    live: Option<(Instant, u32)>,
    clicks: Vec<String>,
}

impl FakeBrowser {
    pub fn new(form: FormOutline) -> FakeBrowser {
        FakeBrowser {
            form: Mutex::new(form),
            subscribers: Mutex::new(Vec::new()),
            allowance: Mutex::new(0),
            dialogs: Mutex::new(Vec::new()),
            page: Mutex::new(PageText::default()),
            apps: Mutex::new(std::collections::HashMap::new()),
            wizard: Mutex::new(FakeWizard::default()),
            pin: Mutex::new(None),
            pins: Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// Round 8: the page moves to `url` by itself (a redirect, a script): the form stays, its
    /// URL changes. Reads and writes off the tab's pin then fail with `OffSite`, as in Chrome.
    pub fn navigate_to(&self, url: &str) {
        if let Ok(mut f) = self.form.lock() {
            f.url = url.to_string();
        }
    }

    /// The tab's pin, if `open` set one.
    pub fn pinned(&self) -> Option<SitePin> {
        self.pin.lock().ok().and_then(|p| p.clone())
    }

    /// Round 8: the form's URL is on the tab's pin (an empty URL, a form no test placed, counts
    /// as on it).
    fn on_site(&self) -> Result<()> {
        let url = self.form().url;
        match self.pinned() {
            Some(pin) if !url.is_empty() && !pin.allows(&url) => Err(off_site(&url)),
            _ => Ok(()),
        }
    }

    // ---- Round 3: the wizard script.

    /// Replace the step queue; `read_step` returns the first until [`FakeBrowser::next_step`].
    pub fn script_steps(&self, steps: Vec<StepOutline>) {
        if let Ok(mut w) = self.wizard.lock() {
            w.steps = steps.into();
        }
    }

    /// Drop the current step; the next one shows. Returns it (`None` when the script ran out).
    pub fn next_step(&self) -> Option<StepOutline> {
        let mut w = self.wizard.lock().ok()?;
        w.steps.pop_front();
        w.steps.front().cloned()
    }

    /// The step `read_step` returns now.
    pub fn current_step(&self) -> Option<StepOutline> {
        self.wizard.lock().ok()?.steps.front().cloned()
    }

    /// When on, `click` on a control of the current step sends a step save to the step's URL
    /// ([`FakeBrowser::simulate_step_save`]) and moves to the next step when it passes.
    pub fn advance_on_click(&self, on: bool) {
        if let Ok(mut w) = self.wizard.lock() {
            w.advance_on_click = on;
        }
    }

    /// Every `allow_step` call so far.
    pub fn step_allowances(&self) -> Vec<StepAllowance> {
        self.wizard
            .lock()
            .map(|w| w.allowances.clone())
            .unwrap_or_default()
    }

    /// Every `click` so far (field refs, in order).
    pub fn clicks(&self) -> Vec<String> {
        self.wizard
            .lock()
            .map(|w| w.clicks.clone())
            .unwrap_or_default()
    }

    /// The tab's gate policy (`set_gate_policy`).
    pub fn gate_policy(&self) -> GatePolicy {
        self.wizard
            .lock()
            .map(|w| w.policy.clone())
            .unwrap_or_default()
    }

    /// Set the policy directly (as `set_gate_policy` would).
    pub fn set_policy(&self, policy: GatePolicy) {
        if let Ok(mut w) = self.wizard.lock() {
            w.policy = policy;
        }
    }

    /// The page sends a request. The spec's order (`gate::classify_with_policy`): a submit
    /// (known endpoint, policy submit, body marker) passes only with the one-shot submit
    /// allowance; a policy step save passes; a heuristic match passes only under a live step
    /// allowance (which it spends); anything else passes. Emits the matching event.
    pub fn simulate_request(&self, tab: &TabId, r: &FakeRequest) -> FakeOutcome {
        let top = self.form().url;
        let (policy, live) = match self.wizard.lock() {
            Ok(mut w) => {
                let live = match w.live {
                    Some((until, left)) if left > 0 && Instant::now() <= until => true,
                    Some(_) => {
                        w.live = None;
                        false
                    }
                    None => false,
                };
                (w.policy.clone(), live)
            }
            Err(_) => (GatePolicy::default(), false),
        };
        let req = gate::GateRequest {
            url: &r.url,
            method: &r.method,
            resource_type: &r.resource_type,
            content_type: r.content_type.as_deref(),
            top_url: &top,
        };
        let same_site = match (url::Url::parse(&r.url), url::Url::parse(&top)) {
            (Ok(a), Ok(b)) => a.host_str().map(gate::site_of) == b.host_str().map(gate::site_of),
            _ => false,
        };
        let verdict =
            gate::classify_with_policy(&req, r.body.as_deref(), &[], &policy, live && same_site);
        match verdict {
            GateVerdict::Pass => FakeOutcome::Passed,
            GateVerdict::StepSave => {
                if let Ok(mut w) = self.wizard.lock()
                    && let Some((_, left)) = w.live.as_mut()
                {
                    *left = left.saturating_sub(1);
                }
                self.emit(BrowserEvent::StepPassed {
                    tab: tab.clone(),
                    method: r.method.to_ascii_uppercase(),
                    path_shape: gate::path_shape(&r.url),
                });
                FakeOutcome::StepPassed
            }
            GateVerdict::Gate(reason) => {
                let submit = matches!(
                    reason,
                    GateReason::KnownEndpoint | GateReason::PolicySubmit | GateReason::SubmitBody
                );
                if submit {
                    if self.simulate_submit_to(tab, &r.url) {
                        FakeOutcome::SubmitAllowed
                    } else {
                        FakeOutcome::Blocked(reason)
                    }
                } else {
                    self.emit(BrowserEvent::StepBlocked {
                        tab: tab.clone(),
                        url: r.url.clone(),
                    });
                    FakeOutcome::Blocked(reason)
                }
            }
        }
    }

    /// A step save to `url`: an XHR `POST` with a multipart body (so today's heuristics see a
    /// form body) carrying `body` (for the policy's markers). See [`FakeBrowser::simulate_request`].
    pub fn simulate_step_save(&self, tab: &TabId, url: &str, body: &str) -> FakeOutcome {
        self.simulate_request(
            tab,
            &FakeRequest {
                method: "POST".into(),
                url: url.into(),
                resource_type: "XHR".into(),
                content_type: Some("multipart/form-data; boundary=fake".into()),
                body: Some(body.into()),
            },
        )
    }

    fn simulate_submit_to(&self, tab: &TabId, url: &str) -> bool {
        // Round 8: the one-shot allowance is spent only by a request to the tab's own site.
        let own = self.pinned().is_none_or(|p| p.allows(url));
        let passed = own
            && self
                .allowance
                .lock()
                .map(|mut a| {
                    let ok = *a > 0;
                    if ok {
                        *a -= 1;
                    }
                    ok
                })
                .unwrap_or(false);
        self.emit(if passed {
            BrowserEvent::SubmitAllowed {
                tab: tab.clone(),
                url: url.to_string(),
            }
        } else {
            BrowserEvent::SubmitBlocked {
                tab: tab.clone(),
                url: url.to_string(),
            }
        });
        passed
    }

    /// What the page shows from now on (`page_text`): headings, text and the CAPTCHA flag as
    /// given; an empty `url` or `title` falls back to the form's.
    pub fn set_page(&self, page: PageText) {
        if let Ok(mut p) = self.page.lock() {
            *p = page;
        }
    }

    /// Replace the form (a new page loaded: a confirmation page, another step).
    pub fn set_form(&self, form: FormOutline) {
        if let Ok(mut f) = self.form.lock() {
            *f = form;
        }
    }

    /// The page sends its submit request (for host tests). Returns whether the gate let it
    /// through: with an allowance from `allow_submit` it is used up and `SubmitAllowed` is
    /// emitted; otherwise the request fails and `SubmitBlocked` is emitted.
    pub fn simulate_submit(&self, tab: &TabId) -> bool {
        let url = self.form().url;
        self.simulate_submit_to(tab, &url)
    }

    /// Every `handle_dialog` call so far: `(accept, prompt_text)`.
    pub fn handled_dialogs(&self) -> Vec<(bool, Option<String>)> {
        self.dialogs.lock().map(|d| d.clone()).unwrap_or_default()
    }

    /// The current form state.
    pub fn form(&self) -> FormOutline {
        self.form.lock().map(|f| f.clone()).unwrap_or_default()
    }

    fn emit(&self, e: BrowserEvent) {
        if let Ok(mut subs) = self.subscribers.lock() {
            subs.retain(|s| s.unbounded_send(e.clone()).is_ok());
        }
    }

    fn set(&self, pred: impl Fn(&FormField) -> bool, value: &str) -> bool {
        let Ok(mut form) = self.form.lock() else {
            return false;
        };
        match form.fields.iter_mut().find(|f| pred(f)) {
            Some(f) => {
                f.value = value.to_string();
                true
            }
            None => false,
        }
    }
}

const FAKE_TAB: &str = "fake-1";

/// The `OffSite` error for a tab showing `url`.
pub fn off_site(url: &str) -> BrowserError {
    BrowserError::OffSite {
        host: nv_core::portal::shown_host(url),
        // Plain `http` off this PC (the loopback replicas are `http` by design).
        insecure: url::Url::parse(url).is_ok_and(|u| {
            u.scheme() == "http" && !u.host_str().is_some_and(nv_core::portal::is_loopback_host)
        }),
    }
}

impl Browser for FakeBrowser {
    fn open<'a>(&'a self, application_id: &'a str, url: &'a str) -> BoxFuture<'a, Result<TabId>> {
        // Round 8: an application's own tab never opens off its pin; a new one is pinned to
        // what the host recorded, else to the site of this URL.
        let known = self
            .apps
            .lock()
            .is_ok_and(|a| a.contains_key(application_id));
        let recorded = self
            .pins
            .lock()
            .ok()
            .and_then(|p| p.get(application_id).cloned());
        let current = if known { self.pinned() } else { None };
        let host_ok = |p: &SitePin| {
            url::Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(|h| p.allows_host(h)))
                .unwrap_or(false)
        };
        if let Some(p) = recorded.as_ref().or(current.as_ref())
            && !host_ok(p)
        {
            let e = off_site(url);
            return Box::pin(async move { Err(e) });
        }
        let pin = recorded
            .or(current)
            .unwrap_or_else(|| SitePin::for_apply(url, Portal::Other));
        if let Ok(mut p) = self.pin.lock() {
            *p = Some(pin);
        }
        if let Ok(mut f) = self.form.lock() {
            f.url = url.to_string();
        }
        if let Ok(mut a) = self.apps.lock() {
            a.insert(application_id.to_string(), TabId(FAKE_TAB.into()));
        }
        Box::pin(async { Ok(TabId(FAKE_TAB.into())) })
    }

    fn read_form<'a>(&'a self, _tab: &'a TabId) -> BoxFuture<'a, Result<FormOutline>> {
        let r = self.on_site().map(|()| self.form());
        Box::pin(async move { r })
    }

    fn fill_known<'a>(
        &'a self,
        _tab: &'a TabId,
        _portal: Portal,
        values: Vec<FillValue>,
    ) -> BoxFuture<'a, Result<FillReport>> {
        if let Err(e) = self.on_site() {
            return Box::pin(async move { Err(e) });
        }
        let mut report = FillReport::default();
        for v in values {
            // Like the real browser: a value never goes into a file input.
            if self.set(|f| f.name == v.name && f.kind != FieldKind::File, &v.value) {
                report.set.push(v.name.clone());
                report.verified.push(v.name);
            } else {
                report.missing.push(v.name);
            }
        }
        Box::pin(async move { Ok(report) })
    }

    fn set_field<'a>(
        &'a self,
        _tab: &'a TabId,
        field_ref: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        if let Err(e) = self.on_site() {
            return Box::pin(async move { Err(e) });
        }
        // Like the real browser: a file input never takes a value (only `upload` attaches).
        let file = self
            .form()
            .fields
            .iter()
            .any(|f| f.field_ref == field_ref && f.kind == FieldKind::File);
        if file {
            return Box::pin(async move { Err(BrowserError::FileField(field_ref.to_string())) });
        }
        // Like the real browser: a password field on the scripted step is never set.
        let password = self.current_step().is_some_and(|s| {
            s.fields
                .iter()
                .any(|f| f.field_ref == field_ref && f.kind == StepFieldKind::Password)
        });
        if password {
            return Box::pin(
                async move { Err(BrowserError::PasswordField(field_ref.to_string())) },
            );
        }
        let ok = self.set(|f| f.field_ref == field_ref, value);
        Box::pin(async move {
            if ok {
                Ok(())
            } else {
                Err(BrowserError::NoSuchField(field_ref.to_string()))
            }
        })
    }

    fn upload<'a>(
        &'a self,
        _tab: &'a TabId,
        field_ref: &'a str,
        file: PreparedFile,
    ) -> BoxFuture<'a, Result<()>> {
        if let Err(e) = self.on_site() {
            return Box::pin(async move { Err(e) });
        }
        let name = file.file_name();
        let ok = self.set(
            |f| f.field_ref == field_ref && f.kind == FieldKind::File,
            &name,
        );
        Box::pin(async move {
            if ok {
                Ok(())
            } else {
                Err(BrowserError::NoSuchField(field_ref.to_string()))
            }
        })
    }

    fn click<'a>(&'a self, tab: &'a TabId, field_ref: &'a str) -> BoxFuture<'a, Result<()>> {
        if let Err(e) = self.on_site() {
            return Box::pin(async move { Err(e) });
        }
        let step = match self.wizard.lock() {
            Ok(mut w) => {
                w.clicks.push(field_ref.to_string());
                w.advance_on_click
                    .then(|| w.steps.front().cloned())
                    .flatten()
                    .filter(|s| s.controls.iter().any(|c| c.field_ref == field_ref))
            }
            Err(_) => None,
        };
        if let Some(step) = step
            && self.simulate_step_save(tab, &step.url, "{}") == FakeOutcome::StepPassed
        {
            self.next_step();
        }
        Box::pin(async { Ok(()) })
    }

    fn allow_submit<'a>(&'a self, _tab: &'a TabId) -> BoxFuture<'a, Result<()>> {
        if let Ok(mut a) = self.allowance.lock() {
            *a = 1;
        }
        Box::pin(async { Ok(()) })
    }

    fn start_screencast<'a>(
        &'a self,
        _tab: &'a TabId,
        _w: u32,
        _h: u32,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn stop_screencast<'a>(&'a self, _tab: &'a TabId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn input<'a>(&'a self, _tab: &'a TabId, _input: PageInput) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn handle_dialog<'a>(
        &'a self,
        _tab: &'a TabId,
        accept: bool,
        prompt_text: Option<String>,
    ) -> BoxFuture<'a, Result<()>> {
        if let Ok(mut d) = self.dialogs.lock() {
            d.push((accept, prompt_text));
        }
        Box::pin(async { Ok(()) })
    }

    fn close<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<()>> {
        if let Ok(mut a) = self.apps.lock() {
            a.retain(|_, t| t != tab);
        }
        self.emit(BrowserEvent::TabClosed { tab: tab.clone() });
        Box::pin(async { Ok(()) })
    }

    fn subscribe(&self) -> mpsc::UnboundedReceiver<BrowserEvent> {
        let (tx, rx) = mpsc::unbounded();
        if let Ok(mut subs) = self.subscribers.lock() {
            subs.push(tx);
        }
        rx
    }

    fn page_text<'a>(&'a self, _tab: &'a TabId) -> BoxFuture<'a, Result<PageText>> {
        let form = self.form();
        let mut page = self.page.lock().map(|p| p.clone()).unwrap_or_default();
        if page.url.is_empty() {
            page.url = form.url;
        }
        if page.title.is_empty() {
            page.title = form.title;
        }
        Box::pin(async move { Ok(page.bounded()) })
    }

    fn tab_for(&self, application_id: &str) -> Option<TabId> {
        self.apps.lock().ok()?.get(application_id).cloned()
    }

    fn set_gate_policy<'a>(
        &'a self,
        _tab: &'a TabId,
        policy: GatePolicy,
    ) -> BoxFuture<'a, Result<()>> {
        self.set_policy(policy);
        Box::pin(async { Ok(()) })
    }

    fn allow_step<'a>(
        &'a self,
        tab: &'a TabId,
        window: Duration,
        max_requests: u32,
    ) -> BoxFuture<'a, Result<()>> {
        if let Ok(mut w) = self.wizard.lock() {
            w.allowances.push(StepAllowance {
                tab: tab.clone(),
                window,
                max_requests,
            });
            w.live = Some((Instant::now() + window, max_requests));
        }
        Box::pin(async { Ok(()) })
    }

    fn read_step<'a>(&'a self, _tab: &'a TabId) -> BoxFuture<'a, Result<StepOutline>> {
        if let Err(e) = self.on_site() {
            return Box::pin(async move { Err(e) });
        }
        let step = self
            .current_step()
            .unwrap_or_else(|| step_from_form(&self.form()));
        Box::pin(async move { Ok(step) })
    }

    fn pin_sites(&self, application_id: &str, pin: SitePin) {
        if let Ok(mut p) = self.pins.lock() {
            p.insert(application_id.to_string(), pin);
        }
    }

    fn site_check<'a>(&'a self, _tab: &'a TabId) -> BoxFuture<'a, Result<()>> {
        let r = self.on_site();
        Box::pin(async move { r })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;

    fn field(r: &str, name: &str, label: &str, kind: FieldKind) -> FormField {
        FormField {
            field_ref: r.into(),
            label: label.into(),
            name: name.into(),
            kind,
            required: true,
            options: vec![],
            value: String::new(),
            label_differs: false,
        }
    }

    #[tokio::test]
    async fn fake_browser_fills_and_gates() {
        let b = FakeBrowser::new(FormOutline {
            url: String::new(),
            title: "Apply".into(),
            fields: vec![
                field("f1", "first_name", "First name", FieldKind::Text),
                field("f2", "resume", "Resume/CV", FieldKind::File),
            ],
        });
        let mut events = b.subscribe();
        let tab = b.open("app-1", "http://127.0.0.1:9/form").await.unwrap();
        let report = b
            .fill_known(
                &tab,
                Portal::Greenhouse,
                vec![
                    FillValue {
                        name: "first_name".into(),
                        value: "Juno".into(),
                    },
                    FillValue {
                        name: "nope".into(),
                        value: "x".into(),
                    },
                ],
            )
            .await
            .unwrap();
        assert_eq!(report.verified, vec!["first_name"]);
        assert_eq!(report.missing, vec!["nope"]);
        let dir = std::env::temp_dir().join(format!("nv-fake-upload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = std::path::absolute(dir.join("junomarsh.pdf")).unwrap();
        std::fs::write(&pdf, b"%PDF-1.4 fictional").unwrap();
        let file = PreparedFile::checked(&pdf, &[std::path::absolute(&dir).unwrap()]).unwrap();
        b.upload(&tab, "f2", file).await.unwrap();
        assert_eq!(b.form().fields[1].value, "junomarsh.pdf");
        // A value never goes into the file input.
        assert!(matches!(
            b.set_field(&tab, "f2", &pdf.to_string_lossy()).await,
            Err(BrowserError::FileField(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(b.set_field(&tab, "f9", "x").await.is_err());
        let text = b.read_form(&tab).await.unwrap().to_text();
        assert!(
            text.contains("[f1] Text \"First name\" * (filled)"),
            "{text}"
        );
        // Like the real gate: no event for the allowance itself, one submit through, the next
        // one blocked again.
        assert!(!b.simulate_submit(&tab), "no allowance yet");
        assert!(matches!(
            events.next().await,
            Some(BrowserEvent::SubmitBlocked { .. })
        ));
        b.allow_submit(&tab).await.unwrap();
        assert!(b.simulate_submit(&tab));
        assert!(matches!(
            events.next().await,
            Some(BrowserEvent::SubmitAllowed { .. })
        ));
        assert!(!b.simulate_submit(&tab), "one allowance, one submit");
        assert!(matches!(
            events.next().await,
            Some(BrowserEvent::SubmitBlocked { .. })
        ));
        b.handle_dialog(&tab, false, Some("No".into()))
            .await
            .unwrap();
        assert_eq!(b.handled_dialogs(), vec![(false, Some("No".to_string()))]);

        // The tab is known by application, and the page reads as text.
        assert_eq!(b.tab_for("app-1"), Some(tab.clone()));
        assert_eq!(b.tab_for("app-2"), None);
        let page = b.page_text(&tab).await.unwrap();
        assert_eq!((page.title.as_str(), page.captcha), ("Apply", false));
        assert_eq!(page.url, "http://127.0.0.1:9/form");
        b.set_page(PageText {
            headings: vec!["Application received".into()],
            text: "x".repeat(PAGE_TEXT_MAX + 50),
            captcha: true,
            ..PageText::default()
        });
        let page = b.page_text(&tab).await.unwrap();
        assert_eq!(page.headings, vec!["Application received"]);
        assert_eq!(page.text.chars().count(), PAGE_TEXT_MAX, "bounded");
        assert!(page.captcha);
        assert!(page.to_text().starts_with("Apply\nApplication received\n"));
        b.close(&tab).await.unwrap();
        assert_eq!(b.tab_for("app-1"), None);
    }

    /// Round 8 (B1): every refused path shape, judged as text before any file-system call, and
    /// a prepared file only inside the host's own folders.
    #[test]
    fn only_prepared_files_inside_the_application_folders() {
        use std::path::{Path, PathBuf};
        let base = std::path::absolute(
            std::env::temp_dir().join(format!("nv-prepared-{}", std::process::id())),
        )
        .unwrap();
        let uploads = base.join("uploads").join("app-1");
        let versions = base.join("versions");
        std::fs::create_dir_all(&uploads).unwrap();
        std::fs::create_dir_all(&versions).unwrap();
        let resume = uploads.join("Juno_Marsh_Resume.pdf");
        std::fs::write(&resume, b"%PDF-1.4 fictional").unwrap();
        let version = versions.join("v-1.pdf");
        std::fs::write(&version, b"%PDF-1.4 fictional").unwrap();
        let secret = base.join("secret.txt");
        std::fs::write(&secret, b"fictional").unwrap();
        let roots = vec![uploads.clone(), versions.clone()];

        let ok = PreparedFile::checked(&resume, &roots).unwrap();
        assert_eq!(ok.file_name(), "Juno_Marsh_Resume.pdf");
        assert!(PreparedFile::checked(&version, &roots).is_ok());

        let root = uploads.to_string_lossy().into_owned();
        let mut refused: Vec<PathBuf> = vec![
            // Outside the folders; a folder; a file that is not there.
            secret.clone(),
            uploads.clone(),
            uploads.join("missing.pdf"),
            uploads.join("..").join("..").join("secret.txt"),
            PathBuf::from("uploads/app-1/Juno_Marsh_Resume.pdf"),
            PathBuf::new(),
        ];
        if cfg!(windows) {
            refused.extend(
                [
                    r"\\nv-test-host.invalid\share\cv.pdf".to_string(),
                    "//nv-test-host.invalid/share/cv.pdf".into(),
                    r"\/nv-test-host.invalid\share\cv.pdf".into(),
                    format!(r"\\?\{}\Juno_Marsh_Resume.pdf", root),
                    r"\\?\UNC\nv-test-host.invalid\share\cv.pdf".into(),
                    r"\\.\C:\cv.pdf".into(),
                    r"\??\C:\cv.pdf".into(),
                    r"C:cv.pdf".into(),
                    r"\cv.pdf".into(),
                    format!(r"{root}\NUL"),
                    format!(r"{root}\com1.pdf"),
                    format!(r"{root}\Juno_Marsh_Resume.pdf:secret"),
                    format!(r"{root}\Juno_Marsh_Resume.pdf."),
                    format!(r"{root}\*.pdf"),
                ]
                .map(PathBuf::from),
            );
        }
        for p in &refused {
            let r = PreparedFile::checked(p, &roots);
            assert!(
                matches!(r, Err(BrowserError::UploadRefused(_))),
                "{} was accepted: {r:?}",
                p.display()
            );
        }
        // The network and device shapes are refused by their text alone.
        if cfg!(windows) {
            for p in [
                r"\\nv-test-host.invalid\share\cv.pdf",
                r"\\?\C:\cv.pdf",
                r"\\.\pipe\x",
                r"C:cv.pdf",
                r"C:\x\aux.txt",
                r"C:\x\a.pdf:stream",
            ] {
                assert!(plain_local_path(Path::new(p)).is_err(), "{p}");
            }
            assert!(plain_local_path(Path::new(r"C:\Users\x\uploads\a.pdf")).is_ok());
        } else {
            assert!(plain_local_path(Path::new("relative/a.pdf")).is_err());
            assert!(plain_local_path(Path::new("/x/../etc/passwd")).is_err());
            assert!(plain_local_path(Path::new("/x/uploads/a.pdf")).is_ok());
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Round 8 (B3, B4b): the fake keeps the pin as the real browser does.
    #[tokio::test]
    async fn the_fake_tab_is_pinned_to_its_site() {
        let b = FakeBrowser::new(FormOutline {
            fields: vec![field("f1", "first_name", "First name", FieldKind::Text)],
            ..FormOutline::default()
        });
        b.pin_sites(
            "app-1",
            SitePin::for_apply("https://careers.fernway.example/apply", Portal::Other),
        );
        let tab = b
            .open("app-1", "https://careers.fernway.example/apply")
            .await
            .unwrap();
        assert!(b.read_form(&tab).await.is_ok());
        b.allow_submit(&tab).await.unwrap();
        // Another site's submit never spends the allowance; the site's own does.
        assert!(!b.simulate_submit_to(&tab, "https://elsewhere.example/apply"));
        b.navigate_to("https://elsewhere.example/apply");
        assert!(matches!(
            b.set_field(&tab, "f1", "Juno").await,
            Err(BrowserError::OffSite { ref host, .. }) if host == "elsewhere.example"
        ));
        assert!(matches!(
            b.site_check(&tab).await,
            Err(BrowserError::OffSite { .. })
        ));
        assert!(
            b.open("app-1", "https://elsewhere.example/x")
                .await
                .is_err()
        );
        b.navigate_to("http://careers.fernway.example/apply");
        assert!(matches!(
            b.read_form(&tab).await,
            Err(BrowserError::OffSite { insecure: true, .. })
        ));
        b.navigate_to("https://jobs.fernway.example/apply");
        assert!(b.read_form(&tab).await.is_ok());
        assert!(b.simulate_submit_to(&tab, "https://api.fernway.example/v1/apply"));
        assert_eq!(b.form().fields[0].value, "");
    }

    #[test]
    fn loopback_only_urls() {
        assert!(loopback_url("http://127.0.0.1:5000/forms/greenhouse.html"));
        assert!(loopback_url("ws://127.0.0.1:9/x"));
        assert!(loopback_url("about:blank"));
        assert!(loopback_url("data:text/html,hi"));
        assert!(!loopback_url("http://localhost:5000/"));
        assert!(!loopback_url("http://127.0.0.2/"));
        assert!(!loopback_url("https://boards.greenhouse.io/x/jobs/1"));
        assert!(!loopback_url("http://127.0.0.1.example.com/"));
        assert!(!loopback_url("file:///C:/x"));
        assert!(!loopback_url("chrome://settings"));
        assert!(!loopback_url("not a url"));
    }

    /// Round 3: the fake's wizard script, step allowance and verdict order.
    #[tokio::test]
    async fn fake_browser_scripts_a_wizard() {
        use nv_core::wizard::StepControl;
        let b = FakeBrowser::new(FormOutline {
            url: "http://127.0.0.1:5000/wd/acme/apply".into(),
            ..FormOutline::default()
        });
        let tab = b
            .open("app-1", "http://127.0.0.1:5000/wd/acme/apply")
            .await
            .unwrap();
        let step = |n: u8| StepOutline {
            url: format!("http://127.0.0.1:5000/wd/acme/apply/step/{n}"),
            title: format!("Step {n}"),
            progress: Some((n, 3)),
            controls: vec![StepControl {
                field_ref: format!("c{n}"),
                label: "Save and Continue".into(),
                enabled: true,
                in_form: true,
            }],
            ..StepOutline::default()
        };
        b.script_steps(vec![step(1), step(2), step(3)]);
        b.advance_on_click(true);
        b.set_gate_policy(
            &tab,
            GatePolicy {
                submit: vec!["http://127.0.0.1:*/wd/*/submit*".into()],
                ..GatePolicy::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(b.read_step(&tab).await.unwrap().title, "Step 1");
        let mut events = b.subscribe();

        // No step allowance: the step save is held and the step stays.
        b.click(&tab, "c1").await.unwrap();
        assert_eq!(b.read_step(&tab).await.unwrap().title, "Step 1");
        assert!(matches!(
            events.next().await,
            Some(BrowserEvent::StepBlocked { .. })
        ));

        // With one: it passes, reported by path shape, and the next step shows.
        b.allow_step(&tab, Duration::from_secs(5), 2).await.unwrap();
        b.click(&tab, "c1").await.unwrap();
        assert_eq!(b.read_step(&tab).await.unwrap().title, "Step 2");
        match events.next().await {
            Some(BrowserEvent::StepPassed {
                method, path_shape, ..
            }) => {
                assert_eq!(method, "POST");
                assert_eq!(path_shape, "/wd/acme/apply/step/{id}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(b.step_allowances().len(), 1);
        assert_eq!(b.clicks(), vec!["c1", "c1"]);

        // A step allowance never passes a submit; only the one-shot submit allowance does.
        let submit = FakeRequest {
            method: "POST".into(),
            url: "http://127.0.0.1:5000/wd/acme/submit".into(),
            resource_type: "XHR".into(),
            content_type: Some("application/json".into()),
            body: Some("{}".into()),
        };
        assert_eq!(
            b.simulate_request(&tab, &submit),
            FakeOutcome::Blocked(GateReason::PolicySubmit)
        );
        b.allow_submit(&tab).await.unwrap();
        assert_eq!(
            b.simulate_request(&tab, &submit),
            FakeOutcome::SubmitAllowed
        );
        assert_eq!(
            b.simulate_request(&tab, &submit),
            FakeOutcome::Blocked(GateReason::PolicySubmit)
        );
        // The cap: one step save left, then held.
        assert_eq!(
            b.simulate_step_save(&tab, "http://127.0.0.1:5000/wd/acme/apply/save", "{}"),
            FakeOutcome::StepPassed
        );
        assert_eq!(
            b.simulate_step_save(&tab, "http://127.0.0.1:5000/wd/acme/apply/save", "{}"),
            FakeOutcome::Blocked(GateReason::FormBody)
        );
    }
}
