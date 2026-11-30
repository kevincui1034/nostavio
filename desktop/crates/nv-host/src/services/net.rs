//! The network edge: where the host listens and who may knock.
//!
//! Two listeners, never more:
//!
//! - **Loopback** (`127.0.0.1:<port>`, bound by `lib.rs`): the window on this PC (local token)
//!   and, for completeness, devices. Only loopback peers are served.
//! - **Device** (`<tailscale ipv4>:7420`, [`nv_proto::DEFAULT_PORT`]): bound ONLY to this
//!   machine's Tailscale address (100.64.0.0/10, found with `tailscale ip -4`), started while
//!   pairing is enabled (a paired device, a live code, or a pairing waiting for confirmation) and
//!   stopped when the last device is revoked. Never `0.0.0.0`, never a LAN address
//!   ([`device_bind_allowed`] guards every bind). Connections on it can only authenticate as a
//!   device: the local token is refused there.
//!
//! # Transport privacy
//!
//! The device listener speaks plain WebSocket (no TLS of its own). Privacy and integrity between
//! two devices rely on Tailscale's WireGuard tunnel, which encrypts and authenticates every packet
//! between the two tailnet nodes. Windows' strong host model plus the bind address mean packets
//! that do not arrive through the Tailscale interface are not delivered to the socket, and the
//! accept loop also drops any peer outside 100.64.0.0/10.
//!
//! What another node on the same tailnet could do: open TCP connections to port 7420 and attempt
//! the handshake. Without a paired device key it can only (a) try pairing codes, limited by the
//! 8-digit code, its 10-minute life, at most 5 wrong tries per code, and the per-address failure
//! backoff below, which still needs the host user to press Accept; (b) hold a few unauthenticated
//! connections open for at most [`Limits::pre_auth_timeout`], capped per address and in total.
//! It cannot read traffic between the host and a paired device (WireGuard) and cannot replay a
//! device's `prove` (nonces are single use and expire). What it could do if the tailnet itself
//! were compromised (a stolen Tailscale node key): the same as any tailnet node, nothing more,
//! because device auth is end to end (Ed25519 challenge) on top of the tunnel.
//!
//! # Limits
//!
//! Per connection: a message size cap (and a tighter one before authentication), an idle timeout
//! before authentication, ping/pong keepalive after it. Per listener: a cap on unauthenticated
//! connections, in total and per address. Device listener only: failed attempts per address
//! (bad code, bad signature, unknown or revoked device, the local token) lead to a doubling
//! backoff during which that address's connections are dropped at accept. Loopback is exempt
//! from the failure backoff: its secret is a 256-bit token that cannot be guessed, and a backoff
//! there would only let another local process lock the window out.
//!
//! Security round (H1): every loopback client is the same address, so another program (or a
//! web page's script) could hold all [`Limits::max_unauth_per_ip`] slots. One more slot is kept
//! for the window: [`Admission::admit_window`], taken only when the ordinary slots are full and
//! the process at the other end is the real window ([`crate::server::peer`]'s check). After
//! authentication: at most [`Limits::max_in_flight`] requests at once per connection, and at most
//! [`Limits::max_out_queue`] frames waiting to be written (a client that cannot keep up is
//! dropped with a close reason). Both are far above what the window ever needs.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nv_proto::{ErrorCode, Event, HostStatus, ProtoError};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::ctx::HostCtx;

/// How long `tailscale ip -4` may take.
pub const TAILSCALE_CLI_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the supervisor checks whether the device listener should run.
pub const SUPERVISE_EVERY: Duration = Duration::from_secs(10);
/// Re-detect the Tailscale address every this many supervisor ticks while listening.
const REDETECT_TICKS: u32 = 6;

// ---------------------------------------------------------------- address selection

/// 100.64.0.0/10: the CGNAT range Tailscale assigns node addresses from.
pub fn is_tailscale_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// A Tailscale IPv4 address, also when written as an IPv4-mapped IPv6 address.
pub fn is_tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => is_tailscale_v4(v),
        IpAddr::V6(v) => v.to_ipv4_mapped().is_some_and(is_tailscale_v4),
    }
}

/// The first Tailscale IPv4 address among an interface's addresses. Everything else (loopback,
/// unspecified, LAN ranges, IPv6) is skipped.
pub fn select_tailscale_addr(candidates: &[IpAddr]) -> Option<Ipv4Addr> {
    candidates.iter().find_map(|ip| match ip {
        IpAddr::V4(v) if is_tailscale_v4(*v) => Some(*v),
        _ => None,
    })
}

/// The address in the output of `tailscale ip -4` (one address per line).
pub fn parse_tailscale_ip_output(out: &str) -> Option<Ipv4Addr> {
    let ips: Vec<IpAddr> = out.lines().filter_map(|l| l.trim().parse().ok()).collect();
    select_tailscale_addr(&ips)
}

/// Whether the device listener may bind `ip`: a Tailscale address; loopback only when a test
/// configuration asks for it. Never unspecified (`0.0.0.0`, `::`), never a LAN address.
pub fn device_bind_allowed(ip: IpAddr, allow_loopback: bool) -> bool {
    if ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    is_tailscale_ip(ip) || (allow_loopback && ip.is_loopback())
}

/// Why there is no Tailscale address to listen on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TailscaleError {
    #[error(
        "Tailscale is not installed on this PC. Install Tailscale and sign in to pair a device"
    )]
    NotInstalled,
    #[error("Tailscale is not connected on this PC. Open Tailscale and sign in to pair a device")]
    NotConnected,
    #[error("Tailscale did not answer in time. Check that Tailscale is running")]
    Timeout,
}

impl From<TailscaleError> for ProtoError {
    fn from(e: TailscaleError) -> ProtoError {
        ProtoError::new(ErrorCode::Unavailable, e.to_string())
    }
}

/// Where Tailscale's command line is on a Mac (and Linux) beyond PATH, in order: inside the app
/// (the Mac App Store and standalone downloads; Tailscale documents running this binary as the
/// CLI), then Homebrew on Apple silicon and Intel, then the system folder. Unverified on a Mac.
pub const UNIX_TAILSCALE: &[&str] = &[
    "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
    "/opt/homebrew/bin/tailscale",
    "/usr/local/bin/tailscale",
    "/usr/bin/tailscale",
];

fn tailscale_exe() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "tailscale.exe"
    } else {
        "tailscale"
    };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if cfg!(unix) {
        return UNIX_TAILSCALE
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file());
    }
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from)?;
    let p = program_files.join("Tailscale").join(name);
    p.is_file().then_some(p)
}

/// This machine's Tailscale IPv4 address, from `tailscale ip -4` (bounded by
/// [`TAILSCALE_CLI_TIMEOUT`]).
pub async fn detect_tailscale() -> Result<Ipv4Addr, TailscaleError> {
    let exe = tailscale_exe().ok_or(TailscaleError::NotInstalled)?;
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(["ip", "-4"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = tokio::time::timeout(TAILSCALE_CLI_TIMEOUT, cmd.output())
        .await
        .map_err(|_| TailscaleError::Timeout)?
        .map_err(|_| TailscaleError::NotInstalled)?;
    if !out.status.success() {
        return Err(TailscaleError::NotConnected);
    }
    parse_tailscale_ip_output(&String::from_utf8_lossy(&out.stdout))
        .ok_or(TailscaleError::NotConnected)
}

/// `CREATE_NO_WINDOW`: helper processes never flash a console window.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ---------------------------------------------------------------- limits

/// Per-connection and per-listener limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Largest WebSocket message (and frame) read from a client.
    pub max_message_bytes: usize,
    /// Largest message accepted before authentication.
    pub max_pre_auth_bytes: usize,
    /// Unauthenticated connections at once, per listener.
    pub max_unauth_total: usize,
    /// Unauthenticated connections at once from one address, per listener.
    pub max_unauth_per_ip: usize,
    /// From accept to an authenticated connection (a pairing waiting for the host user's answer
    /// is exempt once its code was right).
    pub pre_auth_timeout: Duration,
    /// Failed attempts from one address within `fail_window` before it is blocked.
    pub fail_threshold: u32,
    pub fail_window: Duration,
    /// First block; doubles with every further block, up to `backoff_max`.
    pub backoff_base: Duration,
    pub backoff_max: Duration,
    /// Ping an authenticated connection this often.
    pub ping_every: Duration,
    /// Close an authenticated connection that sent nothing (not even a pong) for this long.
    pub dead_after: Duration,
    /// Requests running at once on one authenticated connection; more are answered
    /// `rate_limited` (the window runs a few dozen at most, at start).
    pub max_in_flight: usize,
    /// Frames waiting to be written to one connection; beyond it the connection is closed (a
    /// `subscribe` replays at most `server::MAX_REPLAY`, 10,000).
    pub max_out_queue: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_message_bytes: 1 << 20,
            max_pre_auth_bytes: 16 << 10,
            max_unauth_total: 16,
            max_unauth_per_ip: 4,
            pre_auth_timeout: Duration::from_secs(10),
            fail_threshold: 8,
            fail_window: Duration::from_secs(600),
            backoff_base: Duration::from_secs(30),
            backoff_max: Duration::from_secs(900),
            ping_every: Duration::from_secs(20),
            dead_after: Duration::from_secs(60),
            max_in_flight: 256,
            max_out_queue: 65_536,
        }
    }
}

// ---------------------------------------------------------------- test overrides

/// Test-only configuration, keyed by data folder. Only debug builds can set it
/// ([`set_test_overrides`] does not exist in release builds), and `main.rs` never does: a
/// release host always detects Tailscale, binds only its address, and uses the default limits.
#[derive(Debug, Clone, Default)]
pub struct TestOverrides {
    /// Bind the device listener here instead of `<tailscale ip>:7420` (tests use
    /// `127.0.0.1:0`). Only loopback or a Tailscale address is ever accepted.
    pub device_bind: Option<SocketAddr>,
    /// Behave as if Tailscale were not installed.
    pub no_tailscale: bool,
    pub limits: Option<Limits>,
    pub pair_code_ttl: Option<Duration>,
    pub pair_confirm_timeout: Option<Duration>,
    /// Status upload may POST to `http://127.0.0.1` (a test server).
    pub allow_loopback_http: bool,
    /// Status upload: first retry delay and the outbox sweep interval.
    pub upload_retry_base: Option<Duration>,
    pub upload_sweep_every: Option<Duration>,
    /// Status upload: no background sender (the test calls `sweep`).
    pub upload_manual: bool,
    pub supervise_every: Option<Duration>,
    /// Web view: poll this often instead of the website's `interval` (and back off from it).
    pub web_view_poll_every: Option<Duration>,
    /// Web view: the re-check's period instead of once a day, and its wait after a re-check
    /// that could not reach the website instead of an hour.
    pub web_view_recheck_every: Option<Duration>,
    pub web_view_retry_every: Option<Duration>,
    /// Security round (H3): the child process's wall-clock and memory limits instead of each
    /// job's own (`services::import::child::Job::caps`).
    pub child_time_limit: Option<Duration>,
    pub child_memory_limit: Option<u64>,
}

#[cfg(debug_assertions)]
static OVERRIDES: Mutex<Option<HashMap<PathBuf, TestOverrides>>> = Mutex::new(None);

/// Debug builds only: configure the host that will run on `data_dir`. Call before `start`.
#[cfg(debug_assertions)]
pub fn set_test_overrides(data_dir: &Path, o: TestOverrides) {
    if let Ok(mut map) = OVERRIDES.lock() {
        map.get_or_insert_with(HashMap::new)
            .insert(data_dir.to_path_buf(), o);
    }
}

/// The overrides for a data folder (always the defaults in release builds).
pub fn test_overrides(data_dir: &Path) -> TestOverrides {
    #[cfg(debug_assertions)]
    {
        if let Ok(map) = OVERRIDES.lock()
            && let Some(o) = map.as_ref().and_then(|m| m.get(data_dir))
        {
            return o.clone();
        }
    }
    let _ = data_dir;
    TestOverrides::default()
}

/// A test registered overrides for this data folder, even all-default ones (always false in
/// release builds). Such a host is a test host: it never reaches the network (see `lib.rs`).
#[cfg(debug_assertions)]
pub fn has_test_overrides(data_dir: &Path) -> bool {
    let map = OVERRIDES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.as_ref().is_some_and(|m| m.contains_key(data_dir))
}

/// Release builds: never (tests cannot register overrides there).
#[cfg(not(debug_assertions))]
pub fn has_test_overrides(_data_dir: &Path) -> bool {
    false
}

// ---------------------------------------------------------------- admission

/// Why a connection was dropped at accept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Blocked,
    TooManyUnauthenticated,
}

#[derive(Default)]
struct FailRecord {
    recent: VecDeque<Instant>,
    blocked_until: Option<Instant>,
    blocks: u32,
}

#[derive(Default)]
struct AdmissionState {
    unauth_total: usize,
    unauth_per_ip: HashMap<IpAddr, usize>,
    failures: HashMap<IpAddr, FailRecord>,
    /// The window's own slot (loopback) is taken.
    window_slot: bool,
}

/// Admission control for one listener.
#[derive(Default)]
pub struct Admission {
    state: Mutex<AdmissionState>,
}

/// Counts one unauthenticated connection until dropped (or released at authentication).
pub struct PreAuthPermit {
    adm: Arc<Admission>,
    ip: IpAddr,
    /// The window's own slot ([`Admission::admit_window`]).
    window: bool,
}

impl PreAuthPermit {
    /// This connection holds the window's own slot.
    pub fn is_window_slot(&self) -> bool {
        self.window
    }
}

impl Drop for PreAuthPermit {
    fn drop(&mut self) {
        if let Ok(mut s) = self.adm.state.lock() {
            if self.window {
                s.window_slot = false;
                return;
            }
            s.unauth_total = s.unauth_total.saturating_sub(1);
            if let Some(n) = s.unauth_per_ip.get_mut(&self.ip) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    s.unauth_per_ip.remove(&self.ip);
                }
            }
        }
    }
}

impl Admission {
    /// Admit a new connection from `ip`, or say why not.
    pub fn admit(self: &Arc<Self>, ip: IpAddr, limits: &Limits) -> Result<PreAuthPermit, Refusal> {
        let now = Instant::now();
        let Ok(mut s) = self.state.lock() else {
            return Err(Refusal::TooManyUnauthenticated);
        };
        if let Some(rec) = s.failures.get(&ip)
            && rec.blocked_until.is_some_and(|t| t > now)
        {
            return Err(Refusal::Blocked);
        }
        let per_ip = s.unauth_per_ip.get(&ip).copied().unwrap_or(0);
        if s.unauth_total >= limits.max_unauth_total || per_ip >= limits.max_unauth_per_ip {
            return Err(Refusal::TooManyUnauthenticated);
        }
        s.unauth_total += 1;
        *s.unauth_per_ip.entry(ip).or_insert(0) += 1;
        Ok(PreAuthPermit {
            adm: self.clone(),
            ip,
            window: false,
        })
    }

    /// The one slot kept for the window (loopback), when it is free. The caller has checked that
    /// the process at the other end is the real window; nothing else may take it.
    pub fn admit_window(self: &Arc<Self>, ip: IpAddr) -> Result<PreAuthPermit, Refusal> {
        let Ok(mut s) = self.state.lock() else {
            return Err(Refusal::TooManyUnauthenticated);
        };
        if s.window_slot {
            return Err(Refusal::TooManyUnauthenticated);
        }
        s.window_slot = true;
        Ok(PreAuthPermit {
            adm: self.clone(),
            ip,
            window: true,
        })
    }

    /// One failed authentication attempt from `ip`.
    pub fn record_failure(&self, ip: IpAddr, limits: &Limits) {
        let now = Instant::now();
        let Ok(mut s) = self.state.lock() else { return };
        // Forget addresses that are quiet and unblocked, so the table stays small.
        if s.failures.len() > 1024 {
            s.failures.retain(|_, r| {
                r.blocked_until.is_some_and(|t| t > now)
                    || r.recent
                        .back()
                        .is_some_and(|t| now - *t < limits.fail_window)
            });
        }
        let rec = s.failures.entry(ip).or_default();
        while rec
            .recent
            .front()
            .is_some_and(|t| now - *t >= limits.fail_window)
        {
            rec.recent.pop_front();
        }
        rec.recent.push_back(now);
        if rec.recent.len() as u32 >= limits.fail_threshold.max(1) {
            let factor = 1u32 << rec.blocks.min(16);
            let block = limits
                .backoff_base
                .saturating_mul(factor)
                .min(limits.backoff_max);
            rec.blocked_until = Some(now + block);
            rec.blocks = rec.blocks.saturating_add(1);
            rec.recent.clear();
            tracing::warn!(
                blocked_secs = block.as_secs(),
                "blocking an address after repeated failed attempts"
            );
        }
    }

    /// An address authenticated: its failure history is cleared.
    pub fn record_success(&self, ip: IpAddr) {
        if let Ok(mut s) = self.state.lock() {
            s.failures.remove(&ip);
        }
    }

    /// Whether `ip` is blocked right now.
    pub fn is_blocked(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        self.state
            .lock()
            .map(|s| {
                s.failures
                    .get(&ip)
                    .is_some_and(|r| r.blocked_until.is_some_and(|t| t > now))
            })
            .unwrap_or(false)
    }

    /// Unauthenticated connections held right now.
    pub fn unauthenticated(&self) -> usize {
        self.state.lock().map(|s| s.unauth_total).unwrap_or(0)
    }
}

// ---------------------------------------------------------------- the service

struct DeviceListener {
    addr: SocketAddr,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

/// The network service: admission control for both listeners and the device listener's
/// lifecycle.
#[derive(Default)]
pub struct Net {
    pub loopback: Arc<Admission>,
    pub device: Arc<Admission>,
    /// Serialises starting and stopping the device listener.
    listener: tokio::sync::Mutex<Option<DeviceListener>>,
    /// The device listener's bound address, readable without waiting.
    device_addr: Mutex<Option<SocketAddr>>,
    shutdown: Mutex<Option<watch::Receiver<bool>>>,
    /// The last reason the device listener could not start (shown once per change in the log).
    last_error: Mutex<Option<String>>,
}

impl Net {
    /// The limits in force for this host.
    pub fn limits(ctx: &HostCtx) -> Limits {
        test_overrides(&ctx.data.root).limits.unwrap_or_default()
    }

    /// Called once by the loopback server at start: remember the shutdown switch and start the
    /// supervisor that runs the device listener while pairing is enabled.
    pub(crate) fn boot(&self, ctx: &Arc<HostCtx>, shutdown: watch::Receiver<bool>) {
        if let Ok(mut s) = self.shutdown.lock() {
            *s = Some(shutdown.clone());
        }
        let ctx = ctx.clone();
        tokio::spawn(supervise(ctx, shutdown));
    }

    /// The device listener's address, when it runs.
    pub fn device_addr(&self) -> Option<SocketAddr> {
        self.device_addr.lock().ok().and_then(|a| *a)
    }

    /// Every address the host listens on.
    pub fn listen_addrs(&self, ctx: &HostCtx) -> Vec<String> {
        let mut v = ctx.listen_addrs.clone();
        if let Some(a) = self.device_addr() {
            v.push(a.to_string());
        }
        v
    }

    /// Fill the live listener fields of `sys.status`.
    pub fn patch_status(&self, ctx: &HostCtx, s: &mut HostStatus) {
        s.listen_addrs = self.listen_addrs(ctx);
        s.tailscale_addr = self.device_addr().map(|a| a.to_string());
    }

    async fn wanted_addr(ctx: &HostCtx) -> Result<(SocketAddr, bool), ProtoError> {
        let o = test_overrides(&ctx.data.root);
        if let Some(b) = o.device_bind {
            return Ok((b, true));
        }
        if o.no_tailscale {
            return Err(TailscaleError::NotInstalled.into());
        }
        let ip = detect_tailscale().await?;
        Ok((
            SocketAddr::new(IpAddr::V4(ip), nv_proto::DEFAULT_PORT),
            false,
        ))
    }

    /// Start the device listener if it is not running on this machine's current Tailscale
    /// address. Errors say clearly when Tailscale is absent.
    pub async fn ensure_device_listener(
        &self,
        ctx: &Arc<HostCtx>,
    ) -> Result<SocketAddr, ProtoError> {
        let mut guard = self.listener.lock().await;
        let (want, test_bind) = match Self::wanted_addr(ctx).await {
            Ok(w) => w,
            Err(e) => {
                self.note_error(&e.message);
                return Err(e);
            }
        };
        if let Some(l) = guard.as_ref() {
            let same =
                l.addr.ip() == want.ip() && (want.port() == 0 || l.addr.port() == want.port());
            if same && !l.task.is_finished() {
                return Ok(l.addr);
            }
        }
        if let Some(old) = guard.take() {
            stop_listener(old).await;
            self.set_addr(None);
        }
        if !device_bind_allowed(want.ip(), test_bind) {
            tracing::error!("refusing to bind the device listener outside Tailscale");
            return Err(ProtoError::internal(
                "refusing to listen outside the Tailscale interface",
            ));
        }
        let listener = TcpListener::bind(want).await.map_err(|e| {
            let msg = format!("cannot listen on the Tailscale address: {}", e.kind());
            self.note_error(&msg);
            ProtoError::new(ErrorCode::Unavailable, msg)
        })?;
        let addr = listener
            .local_addr()
            .map_err(|e| ProtoError::internal(format!("listener address: {}", e.kind())))?;
        if !device_bind_allowed(addr.ip(), test_bind) {
            return Err(ProtoError::internal(
                "the device listener is bound outside Tailscale",
            ));
        }
        let shutdown = self
            .shutdown
            .lock()
            .ok()
            .and_then(|s| s.clone())
            .unwrap_or_else(|| watch::channel(false).1);
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(crate::server::accept_loop(
            ctx.clone(),
            listener,
            crate::server::ListenerKind::Device,
            shutdown,
            stop_rx,
        ));
        *guard = Some(DeviceListener {
            addr,
            stop: stop_tx,
            task,
        });
        drop(guard);
        self.set_addr(Some(addr));
        if let Ok(mut e) = self.last_error.lock() {
            *e = None;
        }
        tracing::info!(%addr, "device listener started");
        publish_status(ctx);
        Ok(addr)
    }

    /// Stop the device listener and close its connections.
    pub async fn stop_device_listener(&self, ctx: &Arc<HostCtx>) {
        let old = self.listener.lock().await.take();
        if let Some(old) = old {
            stop_listener(old).await;
            self.set_addr(None);
            tracing::info!("device listener stopped");
            publish_status(ctx);
        }
    }

    fn set_addr(&self, a: Option<SocketAddr>) {
        if let Ok(mut d) = self.device_addr.lock() {
            *d = a;
        }
    }

    fn note_error(&self, msg: &str) {
        if let Ok(mut e) = self.last_error.lock()
            && e.as_deref() != Some(msg)
        {
            tracing::warn!("device listener unavailable: {msg}");
            *e = Some(msg.to_string());
        }
    }
}

async fn stop_listener(l: DeviceListener) {
    let _ = l.stop.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(2), l.task).await;
}

/// Publish `sys.updated` with the current status (listeners changed).
pub fn publish_status(ctx: &Arc<HostCtx>) {
    match crate::reads::sys_status(ctx) {
        Ok(s) => {
            if let Err(e) = ctx.bus.publish(Event::SysUpdated(s), ctx.now()) {
                tracing::warn!("cannot publish sys.updated: {e}");
            }
        }
        Err(e) => tracing::warn!("cannot read the status: {}", e.message),
    }
}

/// Keep the device listener running exactly while pairing is enabled, on the current
/// Tailscale address.
async fn supervise(ctx: Arc<HostCtx>, mut shutdown: watch::Receiver<bool>) {
    let every = test_overrides(&ctx.data.root)
        .supervise_every
        .unwrap_or(SUPERVISE_EVERY);
    let mut tick = tokio::time::interval(every);
    let mut n: u32 = 0;
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = shutdown.changed() => break,
        }
        if *shutdown.borrow() {
            break;
        }
        n = n.wrapping_add(1);
        let net = &ctx.services.net;
        let enabled = ctx.services.pairing.enabled(&ctx);
        match (enabled, net.device_addr().is_some()) {
            (true, false) => {
                let _ = net.ensure_device_listener(&ctx).await;
            }
            (false, true) => net.stop_device_listener(&ctx).await,
            (true, true) if n.is_multiple_of(REDETECT_TICKS) => {
                // Rebinds when Tailscale's address changed; a no-op otherwise.
                let _ = net.ensure_device_listener(&ctx).await;
            }
            _ => {}
        }
    }
    net_shutdown(&ctx).await;
}

async fn net_shutdown(ctx: &Arc<HostCtx>) {
    let old = ctx.services.net.listener.lock().await.take();
    if let Some(old) = old {
        stop_listener(old).await;
        ctx.services.net.set_addr(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
    }

    #[test]
    fn only_tailscale_addresses_are_selected() {
        let candidates = [
            ip("0.0.0.0"),
            ip("127.0.0.1"),
            ip("192.168.1.20"),
            ip("10.0.0.5"),
            ip("172.16.4.4"),
            ip("100.63.255.255"),
            ip("100.128.0.1"),
            ip("fd7a:115c:a1e0::1"),
            ip("100.101.102.103"),
            ip("100.64.0.9"),
        ];
        assert_eq!(
            select_tailscale_addr(&candidates),
            Some(Ipv4Addr::new(100, 101, 102, 103))
        );
        assert_eq!(select_tailscale_addr(&candidates[..8]), None);
        assert!(is_tailscale_v4(Ipv4Addr::new(100, 64, 0, 0)));
        assert!(is_tailscale_v4(Ipv4Addr::new(100, 127, 255, 255)));
        assert!(!is_tailscale_v4(Ipv4Addr::new(100, 128, 0, 0)));
        assert!(!is_tailscale_v4(Ipv4Addr::new(100, 63, 0, 0)));
    }

    #[test]
    fn cli_output_is_parsed() {
        assert_eq!(
            parse_tailscale_ip_output("100.88.1.2\r\n"),
            Some(Ipv4Addr::new(100, 88, 1, 2))
        );
        assert_eq!(parse_tailscale_ip_output("192.168.0.2\n"), None);
        assert_eq!(parse_tailscale_ip_output("Tailscale is stopped.\n"), None);
        assert_eq!(parse_tailscale_ip_output(""), None);
    }

    #[test]
    fn tailscale_is_looked_for_in_the_mac_app_first() {
        assert_eq!(
            UNIX_TAILSCALE[0],
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale"
        );
        assert!(UNIX_TAILSCALE.iter().all(|p| p.starts_with('/')));
        assert!(UNIX_TAILSCALE.contains(&"/opt/homebrew/bin/tailscale"));
    }

    #[test]
    fn binds_are_guarded() {
        assert!(!device_bind_allowed(ip("0.0.0.0"), true));
        assert!(!device_bind_allowed(ip("::"), true));
        assert!(!device_bind_allowed(ip("192.168.1.20"), true));
        assert!(!device_bind_allowed(ip("10.1.1.1"), true));
        assert!(!device_bind_allowed(ip("127.0.0.1"), false));
        assert!(device_bind_allowed(ip("127.0.0.1"), true));
        assert!(device_bind_allowed(ip("100.100.1.1"), false));
        assert!(device_bind_allowed(ip("::ffff:100.100.1.1"), false));
    }

    #[test]
    fn admission_caps_and_backoff() {
        let adm = Arc::new(Admission::default());
        let limits = Limits {
            max_unauth_total: 3,
            max_unauth_per_ip: 2,
            fail_threshold: 2,
            backoff_base: Duration::from_secs(60),
            ..Limits::default()
        };
        let a = ip("100.64.0.1");
        let b = ip("100.64.0.2");
        let p1 = adm.admit(a, &limits);
        let p2 = adm.admit(a, &limits);
        assert!(p1.is_ok() && p2.is_ok());
        assert_eq!(
            adm.admit(a, &limits).err(),
            Some(Refusal::TooManyUnauthenticated)
        );
        let p3 = adm.admit(b, &limits);
        assert!(p3.is_ok());
        assert_eq!(
            adm.admit(b, &limits).err(),
            Some(Refusal::TooManyUnauthenticated),
            "total cap"
        );
        drop(p1);
        assert!(
            adm.admit(b, &limits).is_ok(),
            "a dropped permit frees a slot"
        );
        drop((p2, p3));
        assert_eq!(adm.unauthenticated(), 0);

        // The window's own slot: one at a time, apart from the ordinary caps.
        let full: Vec<PreAuthPermit> = (0..2).filter_map(|_| adm.admit(a, &limits).ok()).collect();
        assert_eq!(full.len(), 2);
        assert!(
            adm.admit(a, &limits).is_err(),
            "the ordinary slots are full"
        );
        let w = adm.admit_window(a).unwrap();
        assert!(w.is_window_slot());
        assert!(adm.admit_window(a).is_err(), "one window slot");
        assert_eq!(adm.unauthenticated(), 2, "not counted as an ordinary slot");
        drop(w);
        let w2 = adm.admit_window(a);
        assert!(w2.is_ok(), "freed when dropped");
        drop((w2, full));
        assert_eq!(adm.unauthenticated(), 0);

        adm.record_failure(a, &limits);
        assert!(!adm.is_blocked(a));
        adm.record_failure(a, &limits);
        assert!(adm.is_blocked(a));
        assert_eq!(adm.admit(a, &limits).err(), Some(Refusal::Blocked));
        assert!(adm.admit(b, &limits).is_ok(), "other addresses unaffected");
        adm.record_success(a);
        assert!(!adm.is_blocked(a));
    }
}
