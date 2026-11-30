//! What the host knows about this PC: Claude Code (found, version, signed in, how, Chrome
//! capable) and Chrome (found, version, profile ready). Cached; refreshed on a timer and on
//! demand in the background, so `sys.status` never waits for a probe.
//!
//! Also holds the run-time tuning (timeouts, ticks) and the lazily started Chrome.
//!
//! Owner: nv-host (core).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use nv_agent::{AuthMethod, ClaudeCli, LoginStatus};
use nv_proto::{ChromeStatus, ClaudeStatus, Event};

use crate::ctx::HostCtx;
use crate::run::chrome::LazyChrome;
use crate::run::claude::SharedCli;

/// Timeouts and ticks. Tests shorten them.
#[derive(Debug, Clone)]
pub struct Tuning {
    /// How often the queue looks for the next application (it is also woken on every change).
    pub queue_tick: Duration,
    /// After the submit click: how long to wait for the gate to see the submit request.
    pub submit_signal_timeout: Duration,
    /// After the request went through: how long to wait for the site's confirmation.
    pub confirm_timeout: Duration,
    /// On a portal without a known filler the user submits; how long to watch for it.
    pub user_submit_timeout: Duration,
    /// Feed sweep interval; zero turns the schedule off (`roles.refresh` still works).
    pub feed_interval: Duration,
    /// A stored ranking older than this is refreshed at start.
    pub feed_stale: Duration,
    /// Claude Code and Chrome probes.
    pub status_refresh: Duration,
    /// At most this many started applications wait for the user before the queue holds off.
    pub max_parked: usize,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            queue_tick: Duration::from_secs(15),
            submit_signal_timeout: Duration::from_secs(45),
            confirm_timeout: Duration::from_secs(90),
            user_submit_timeout: Duration::from_secs(30 * 60),
            feed_interval: Duration::from_secs(3 * 3600),
            feed_stale: Duration::from_secs(4 * 3600),
            status_refresh: Duration::from_secs(5 * 60),
            max_parked: 5,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ClaudeState {
    status: ClaudeStatus,
    method: AuthMethod,
    checked: Option<Instant>,
}

#[derive(Default)]
pub struct System {
    tuning: OnceLock<Tuning>,
    /// The CLI discovery found; shared with `LazyClaude`.
    cli: SharedCli,
    claude: RwLock<ClaudeState>,
    /// The status was injected (tests, demo): never probe.
    fixed: AtomicBool,
    refreshing: AtomicBool,
    chrome_cache: Mutex<Option<(ChromeStatus, Instant)>>,
    chrome: OnceLock<Arc<LazyChrome>>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

impl System {
    pub fn tuning(&self) -> Tuning {
        self.tuning.get().cloned().unwrap_or_default()
    }

    pub fn set_tuning(&self, t: Tuning) {
        let _ = self.tuning.set(t);
    }

    pub fn shared_cli(&self) -> SharedCli {
        self.cli.clone()
    }

    /// The real browser, when the host drives Chrome itself.
    pub fn chrome(&self) -> Option<Arc<LazyChrome>> {
        self.chrome.get().cloned()
    }

    pub fn set_chrome(&self, c: Arc<LazyChrome>) {
        let _ = self.chrome.set(c);
    }

    /// A fixed Claude Code status (tests, demo); discovery never runs.
    pub fn fix_claude(&self, status: ClaudeStatus) {
        let method = status
            .method
            .as_deref()
            .map(|m| match m {
                "subscription" => AuthMethod::Subscription,
                "apiKey" => AuthMethod::ApiKey,
                "apiKeyHelper" => AuthMethod::ApiKeyHelper,
                "thirdParty" => AuthMethod::ThirdParty,
                _ => AuthMethod::Unknown,
            })
            .unwrap_or_default();
        if let Ok(mut c) = self.claude.write() {
            *c = ClaudeState {
                status,
                method,
                checked: Some(Instant::now()),
            };
        }
        self.fixed.store(true, Ordering::SeqCst);
    }

    /// Sandbox only (`--sandbox-agent claude`, debug builds): the Claude Code CLI found at start
    /// runs this host's tasks. Its sign-in is read once (`claude auth status`, as the probe
    /// does), then the status is fixed: discovery never runs again in this host (so a test
    /// that hands in the fake CLI never reaches the real one). Claude in Chrome is reported
    /// unavailable: the sandbox's browser is the loopback-only Chrome, and `--chrome` would
    /// drive the user's own Chrome instead.
    pub async fn use_claude_cli(&self, cli: ClaudeCli) -> ClaudeStatus {
        let probe = cli.clone();
        let login = tokio::task::spawn_blocking(move || probe.login_status())
            .await
            .ok();
        let (signed_in, method) = match login {
            Some(Ok(LoginStatus::SignedIn { method, .. })) => (Some(true), method),
            Some(Ok(LoginStatus::SignedOut)) => (Some(false), AuthMethod::Unknown),
            _ => (None, AuthMethod::Unknown),
        };
        let status = ClaudeStatus {
            found: true,
            version: Some(cli.version.clone()),
            signed_in,
            method: (signed_in == Some(true)).then(|| method.as_str().to_string()),
            chrome_capable: Some(false),
        };
        if let Ok(mut slot) = self.cli.write() {
            *slot = Some(cli);
        }
        if let Ok(mut c) = self.claude.write() {
            *c = ClaudeState {
                status: status.clone(),
                method,
                checked: Some(Instant::now()),
            };
        }
        self.fixed.store(true, Ordering::SeqCst);
        status
    }

    /// The cached Claude Code status.
    pub fn claude_status(&self) -> ClaudeStatus {
        self.claude
            .read()
            .map(|c| c.status.clone())
            .unwrap_or_default()
    }

    /// Claude Code can run a task now: found, and not known to be signed out.
    pub fn claude_ready(&self) -> Option<AuthMethod> {
        let c = self.claude.read().ok()?;
        (c.status.found && c.status.signed_in != Some(false)).then_some(c.method)
    }

    /// Start the probes (first one now, then on the timer). Does nothing when the status is
    /// fixed.
    pub fn start(&self, ctx: &Arc<HostCtx>) {
        if self.fixed.load(Ordering::SeqCst) {
            return;
        }
        let every = self.tuning().status_refresh.max(Duration::from_secs(30));
        let c = ctx.clone();
        let task = tokio::spawn(async move {
            loop {
                c.services.system.refresh(&c).await;
                tokio::time::sleep(every).await;
            }
        });
        if let Ok(mut t) = self.tasks.lock() {
            t.push(task);
        }
    }

    pub fn stop(&self) {
        if let Ok(mut t) = self.tasks.lock() {
            for h in t.drain(..) {
                h.abort();
            }
        }
    }

    /// Refresh in the background when the cache is older than a minute (on demand from
    /// `sys.status`); never waits.
    pub fn refresh_soon(&self, ctx: &Arc<HostCtx>) {
        if self.fixed.load(Ordering::SeqCst) {
            return;
        }
        let stale = self
            .claude
            .read()
            .map(|c| {
                c.checked
                    .is_none_or(|t| t.elapsed() > Duration::from_secs(60))
            })
            .unwrap_or(true);
        if stale {
            let c = ctx.clone();
            tokio::spawn(async move { c.services.system.refresh(&c).await });
        }
    }

    /// Probe Claude Code now (one at a time). Runs `claude --version` and `claude auth status`
    /// on a blocking thread; never reads credentials.
    pub async fn refresh(&self, ctx: &Arc<HostCtx>) {
        if self.fixed.load(Ordering::SeqCst) || self.refreshing.swap(true, Ordering::SeqCst) {
            return;
        }
        let probed = tokio::task::spawn_blocking(probe_claude).await;
        self.refreshing.store(false, Ordering::SeqCst);
        let Ok((cli, state)) = probed else { return };
        let changed = self
            .claude
            .read()
            .map(|c| c.status != state.status)
            .unwrap_or(true);
        if let Ok(mut slot) = self.cli.write() {
            *slot = cli;
        }
        if let Ok(mut c) = self.claude.write() {
            *c = state;
        }
        if changed && let Ok(status) = crate::reads::sys_status(ctx) {
            crate::run::util::publish(ctx, Event::SysUpdated(status));
        }
    }

    /// Chrome: found, version, the dedicated profile exists. Cheap file checks, cached 30 s.
    pub fn chrome_status(&self, ctx: &Arc<HostCtx>) -> ChromeStatus {
        if let Ok(c) = self.chrome_cache.lock()
            && let Some((s, at)) = c.as_ref()
            && at.elapsed() < Duration::from_secs(30)
        {
            return s.clone();
        }
        let profile = ctx.data.chrome_profile();
        let s = probe_chrome(&profile);
        if let Ok(mut c) = self.chrome_cache.lock() {
            *c = Some((s.clone(), Instant::now()));
        }
        s
    }

    /// Forget the cached Chrome status (after the profile was created).
    pub fn invalidate_chrome(&self) {
        if let Ok(mut c) = self.chrome_cache.lock() {
            *c = None;
        }
    }
}

fn probe_claude() -> (Option<ClaudeCli>, ClaudeState) {
    let now = Some(Instant::now());
    let cli = match ClaudeCli::discover() {
        Ok(c) => c,
        Err(e) => {
            tracing::info!("Claude Code not available: {e}");
            return (
                None,
                ClaudeState {
                    status: ClaudeStatus::default(),
                    method: AuthMethod::Unknown,
                    checked: now,
                },
            );
        }
    };
    let (signed_in, method) = match cli.login_status() {
        Ok(LoginStatus::SignedIn { method, .. }) => (Some(true), method),
        Ok(LoginStatus::SignedOut) => (Some(false), AuthMethod::Unknown),
        Ok(LoginStatus::Unknown) | Err(_) => (None, AuthMethod::Unknown),
    };
    let status = ClaudeStatus {
        found: true,
        version: Some(cli.version.clone()),
        signed_in,
        method: (signed_in == Some(true)).then(|| method.as_str().to_string()),
        chrome_capable: (signed_in == Some(true)).then(|| method.chrome_capable()),
    };
    (
        Some(cli),
        ClaudeState {
            status,
            method,
            checked: now,
        },
    )
}

fn probe_chrome(profile: &Path) -> ChromeStatus {
    let profile_ready = std::fs::read_dir(profile)
        .map(|mut d| d.next().is_some())
        .unwrap_or(false);
    match nv_browser::find_chrome() {
        Ok(exe) => ChromeStatus {
            found: true,
            version: chrome_version(&exe),
            profile_ready,
            browser_agent_note: None,
        },
        Err(_) => ChromeStatus {
            found: false,
            version: None,
            profile_ready,
            browser_agent_note: None,
        },
    }
}

/// Chrome keeps each installed version in a folder named after it beside `chrome.exe`
/// (`Application\157.0.7400.12\`); the highest one is the version that runs. On a Mac (the
/// port): [`bundle_version`] of the app the program sits in.
fn chrome_version(exe: &Path) -> Option<String> {
    if cfg!(target_os = "macos") {
        return bundle_version(exe);
    }
    let dir = exe.parent()?;
    let mut best: Option<(Vec<u32>, String)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let parts: Option<Vec<u32>> = name.split('.').map(|p| p.parse().ok()).collect();
        if let Some(parts) = parts
            && parts.len() == 4
            && e.path().is_dir()
            && best.as_ref().is_none_or(|(b, _)| parts > *b)
        {
            best = Some((parts, name));
        }
    }
    best.map(|(_, n)| n)
}

/// The largest `Info.plist` read.
const MAX_PLIST: u64 = 1024 * 1024;

/// A Mac app's version: `CFBundleShortVersionString` from the `Info.plist` of the bundle whose
/// program `exe` is (`Google Chrome.app/Contents/MacOS/Google Chrome` ->
/// `Google Chrome.app/Contents/Info.plist`), when it reads as a version (digits and dots).
pub fn bundle_version(exe: &Path) -> Option<String> {
    use std::io::Read;
    let contents = exe.parent()?.parent()?;
    let mut bytes = Vec::new();
    std::fs::File::open(contents.join("Info.plist"))
        .ok()?
        .take(MAX_PLIST)
        .read_to_end(&mut bytes)
        .ok()?;
    plist_string(&bytes, "CFBundleShortVersionString").filter(|v| {
        (1..=32).contains(&v.len())
            && v.chars().all(|c| c.is_ascii_digit() || c == '.')
            && !v.starts_with('.')
    })
}

/// The string value of a top-level `key` in a property list, XML or binary (`bplist00`).
/// `None` when it is not there, not a string, or the list does not read. Bounds-checked
/// throughout: any byte slice is safe to give it.
pub fn plist_string(bytes: &[u8], key: &str) -> Option<String> {
    if bytes.starts_with(b"bplist00") {
        binary_plist_string(bytes, key)
    } else {
        xml_plist_string(std::str::from_utf8(bytes).ok()?, key)
    }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// XML: the `<string>` right after `<key>key</key>` (whitespace and comments between).
fn xml_plist_string(text: &str, key: &str) -> Option<String> {
    let tag = format!("<key>{key}</key>");
    let at = text.find(&tag)? + tag.len();
    let mut rest = text[at..].trim_start();
    while let Some(after) = rest.strip_prefix("<!--") {
        rest = after[after.find("-->")? + 3..].trim_start();
    }
    let value = rest.strip_prefix("<string>")?;
    let end = value.find("</string>")?;
    Some(xml_unescape(&value[..end]))
}

/// Binary property list: the trailer, the offset table, the top dictionary, its keys.
fn binary_plist_string(b: &[u8], key: &str) -> Option<String> {
    let be = |s: &[u8]| -> Option<u64> {
        (!s.is_empty() && s.len() <= 8)
            .then(|| s.iter().fold(0u64, |a, x| (a << 8) | u64::from(*x)))
    };
    let trailer = b.get(b.len().checked_sub(32)?..)?;
    let off_size = usize::from(trailer[6]);
    let ref_size = usize::from(trailer[7]);
    let count = usize::try_from(be(&trailer[8..16])?).ok()?;
    let top = usize::try_from(be(&trailer[16..24])?).ok()?;
    let table = usize::try_from(be(&trailer[24..32])?).ok()?;
    if !(1..=8).contains(&off_size) || !(1..=8).contains(&ref_size) || count > 1 << 20 {
        return None;
    }
    let offset_of = |obj: usize| -> Option<usize> {
        if obj >= count {
            return None;
        }
        let at = table.checked_add(obj.checked_mul(off_size)?)?;
        usize::try_from(be(b.get(at..at.checked_add(off_size)?)?)?).ok()
    };
    // An object's marker and its length (a 0xF length is an int object that follows).
    let head = |at: usize| -> Option<(u8, usize, usize)> {
        let m = *b.get(at)?;
        let info = usize::from(m & 0x0F);
        if info != 0x0F {
            return Some((m >> 4, info, at + 1));
        }
        let im = *b.get(at + 1)?;
        if im >> 4 != 0x1 {
            return None;
        }
        let n = 1usize << (im & 0x0F);
        let len = usize::try_from(be(b.get(at + 2..at + 2 + n)?)?).ok()?;
        Some((m >> 4, len, at + 2 + n))
    };
    let string_at = |obj: usize| -> Option<String> {
        let (kind, len, start) = head(offset_of(obj)?)?;
        match kind {
            0x5 => {
                let s = b.get(start..start.checked_add(len)?)?;
                s.is_ascii()
                    .then(|| String::from_utf8_lossy(s).into_owned())
            }
            0x6 => {
                let s = b.get(start..start.checked_add(len.checked_mul(2)?)?)?;
                let units: Vec<u16> = s
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                String::from_utf16(&units).ok()
            }
            _ => None,
        }
    };
    let (kind, n, start) = head(offset_of(top)?)?;
    if kind != 0xD || n > count {
        return None;
    }
    let ref_at = |i: usize| -> Option<usize> {
        let at = start.checked_add(i.checked_mul(ref_size)?)?;
        usize::try_from(be(b.get(at..at.checked_add(ref_size)?)?)?).ok()
    };
    for i in 0..n {
        if string_at(ref_at(i)?).as_deref() == Some(key) {
            return string_at(ref_at(n + i)?);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key>
	<string>Fictional &amp; Browser</string>
	<key>CFBundleShortVersionString</key>
	<!-- a comment -->
	<string>157.0.7400.12</string>
	<key>LSMinimumSystemVersion</key>
	<string>12.0</string>
</dict>
</plist>
"#;

    /// A binary property list: one top dictionary of `pairs`, ASCII or UTF-16 strings, one-byte
    /// offsets and references (what `plutil -convert binary1` writes for a small list).
    fn bplist(pairs: &[(&str, &str)], utf16_values: bool) -> Vec<u8> {
        let mut objects: Vec<Vec<u8>> = Vec::new();
        let n = pairs.len();
        let mut dict = vec![0xD0 | u8::try_from(n).unwrap()];
        dict.extend((0..n).map(|i| u8::try_from(1 + i).unwrap()));
        dict.extend((0..n).map(|i| u8::try_from(1 + n + i).unwrap()));
        objects.push(dict);
        // A marker with its length: in the low nibble, or 0xF and a one-byte int after.
        let marker = |kind: u8, len: usize| -> Vec<u8> {
            let len = u8::try_from(len).unwrap();
            if len < 15 {
                vec![(kind << 4) | len]
            } else {
                vec![(kind << 4) | 0x0F, 0x10, len]
            }
        };
        let ascii = |s: &str| {
            let mut o = marker(0x5, s.len());
            o.extend(s.as_bytes());
            o
        };
        for (k, _) in pairs {
            objects.push(ascii(k));
        }
        for (_, v) in pairs {
            if utf16_values {
                let units: Vec<u16> = v.encode_utf16().collect();
                let mut o = marker(0x6, units.len());
                for u in units {
                    o.extend(u.to_be_bytes());
                }
                objects.push(o);
            } else {
                objects.push(ascii(v));
            }
        }
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for o in &objects {
            offsets.push(u8::try_from(out.len()).unwrap());
            out.extend(o);
        }
        let table = out.len();
        out.extend(&offsets);
        let mut trailer = vec![0u8; 6];
        trailer.push(1); // offset size
        trailer.push(1); // reference size
        trailer.extend(u64::try_from(objects.len()).unwrap().to_be_bytes());
        trailer.extend(0u64.to_be_bytes()); // top object
        trailer.extend(u64::try_from(table).unwrap().to_be_bytes());
        out.extend(trailer);
        out
    }

    #[test]
    fn info_plists_are_read_in_both_forms() {
        let xml = XML.as_bytes();
        assert_eq!(
            plist_string(xml, "CFBundleShortVersionString").as_deref(),
            Some("157.0.7400.12")
        );
        assert_eq!(
            plist_string(xml, "CFBundleName").as_deref(),
            Some("Fictional & Browser")
        );
        assert_eq!(plist_string(xml, "Missing"), None);
        let pairs = [
            ("CFBundleName", "Fictional"),
            ("CFBundleShortVersionString", "157.0.7400.12"),
        ];
        for utf16 in [false, true] {
            let b = bplist(&pairs, utf16);
            assert_eq!(
                plist_string(&b, "CFBundleShortVersionString").as_deref(),
                Some("157.0.7400.12"),
                "utf16 {utf16}"
            );
            assert_eq!(plist_string(&b, "Nope"), None);
        }
    }

    #[test]
    fn broken_plists_read_as_nothing() {
        let good = bplist(&[("CFBundleShortVersionString", "1.2.3")], false);
        // Every truncation and every single-byte change: no panic, and never a wrong value.
        for cut in 0..good.len() {
            let v = plist_string(&good[..cut], "CFBundleShortVersionString");
            assert!(v.is_none() || v.as_deref() == Some("1.2.3"), "cut {cut}");
        }
        for i in 0..good.len() {
            for x in [0x00, 0x0F, 0x1F, 0x5F, 0xDF, 0xFF] {
                let mut b = good.clone();
                b[i] = x;
                let _ = plist_string(&b, "CFBundleShortVersionString");
            }
        }
        assert_eq!(plist_string(b"bplist00", "x"), None);
        assert_eq!(plist_string(b"\xff\xfe not text", "x"), None);
        assert_eq!(
            plist_string(
                b"<key>CFBundleShortVersionString</key><integer>3</integer>",
                "CFBundleShortVersionString"
            ),
            None
        );
    }

    #[test]
    fn a_mac_bundle_version_comes_from_its_info_plist() {
        let app = tempfile::tempdir().unwrap();
        let contents = app.path().join("Google Chrome.app").join("Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        let exe = contents.join("MacOS").join("Google Chrome");
        std::fs::write(&exe, b"fictional").unwrap();
        assert_eq!(bundle_version(&exe), None, "no Info.plist");
        std::fs::write(contents.join("Info.plist"), XML).unwrap();
        assert_eq!(bundle_version(&exe).as_deref(), Some("157.0.7400.12"));
        std::fs::write(
            contents.join("Info.plist"),
            bplist(&[("CFBundleShortVersionString", "157.0 beta; rm")], false),
        )
        .unwrap();
        assert_eq!(bundle_version(&exe), None, "not a version");
    }
}
