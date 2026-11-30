//! The WebSocket server: accept on loopback and (while pairing is enabled) on the Tailscale
//! address, admit within the limits in [`crate::services::net`], authenticate each connection,
//! then route requests and forward events.
//!
//! Per connection: a reader loop (this task), a writer task draining a bounded queue
//! ([`OutQueue`], at most [`Limits::max_out_queue`] frames: a client that cannot keep up is
//! closed with a reason) plus a one-frame slot for `tab.frame` (a newer frame replaces one not
//! yet sent, so a slow connection never queues more than one), one task per request (so a slow
//! call never blocks the socket; at most [`Limits::max_in_flight`] at once, more are answered
//! `rate_limited`), and after `subscribe` one forwarder task: replay from the journal, then
//! live events from the bus deduplicated by seq, merged with terminal output.
//!
//! # Browsers (security round, H1)
//!
//! Every browser sends `Origin` on a WebSocket handshake; the window's Rust bridge and the
//! paired-PC client (`nv_proto::Client`, tungstenite's request: `Host`, `Connection`, `Upgrade`,
//! `Sec-WebSocket-Version`, `Sec-WebSocket-Key`, nothing else) send none. So both listeners
//! refuse, with `403` and before a single frame, any handshake that carries `Origin`
//! ([`origin_refused`]): a web page's script that finds the port gets nowhere. A future phone
//! client must not send `Origin` either. One unauthenticated loopback slot is kept for the
//! window's own process ([`crate::services::net::Admission::admit_window`]), and `pair.begin` is
//! refused on the loopback listener ([`PAIR_ON_DEVICE_LISTENER`]): pairing is only ever done from
//! a device, on the device listener, so a wrong code typed on this PC never voids a code shown
//! for a device.
//!
//! # Terminal output without gaps or duplicates
//!
//! Terminal output does not travel on the bus. Each chunk carries its byte offset in the
//! session's output ([`crate::services::terminals::TermChunk`]); the forwarder remembers, per
//! session, the offset it has delivered up to and trims or drops anything before it. A
//! `term.attach` on a subscribed connection is answered BY THE FORWARDER, in stream order: it
//! takes the scrollback snapshot (which ends at offset N), sends the response, and from then on
//! delivers only bytes from N. So on the socket, every `term.output` for that session before
//! the attach response is covered by the scrollback and every one after it continues exactly
//! where the scrollback ends. The wire also carries the offsets (`term.output.offset` is the
//! offset of the chunk's first byte, `TermAttachResult::offset` the offset just past the
//! scrollback), so a client may either apply frames in socket order (drop the session's output
//! until the attach response, then append; the window's `TermScreen::attaching` does this) or
//! place each chunk by its offset and drop what it already has. `term.closed` is published after
//! the session's last chunk, and the forwarder prefers terminal output over bus events, so it
//! never overtakes that output.
//!
//! Before authentication: only `hello`, `prove`, `pair.begin`, within the size cap and the idle
//! timeout. `pair.begin` runs in its own task (it waits for the host user) and lifts the idle
//! timeout while it waits. On the device listener the local token is refused.
//!
//! Round 5: a connection with the right local token is the window ([`Principal::Local`]) only
//! when [`peer`] recognises the process at its other end; otherwise it is
//! [`Principal::BareLocal`] (read-only for `rpc::BRIDGE_ONLY`).

pub mod peer;
pub mod private;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use std::sync::atomic::{AtomicBool, AtomicUsize};

use futures::channel::mpsc;
use futures::stream::SplitSink;
use futures::{SinkExt, StreamExt};
use nv_proto::auth::tokens_match;
use nv_proto::{
    Bytes, ErrorCode, Event, EventEnvelope, Frame, HelloResult, Method, PROTO_VERSION, ProtoError,
    SubscribeResult, Welcome, decode, encode, methods, parse_params,
};
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, broadcast, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::protocol::frame::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use crate::ctx::{HostCtx, Principal};
use crate::reads::host_version;
use crate::rpc::{self, Caller, ConnInfo};
use crate::services::net::{Admission, Limits, Net, PreAuthPermit, Refusal, is_tailscale_ip};
use crate::services::pairing::AuthFail;
use crate::services::terminals::TermChunk;

/// Security round (H1): `pair.begin` on the loopback listener. Pairing is done from the other
/// device, on this PC's Tailscale address; a wrong code typed here never counts against the code.
pub const PAIR_ON_DEVICE_LISTENER: &str =
    "Pair from the other device, on this PC's Tailscale address.";

/// Most journal events replayed per `subscribe`.
pub const MAX_REPLAY: u32 = 10_000;
/// A single socket write that takes longer than this ends the connection.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// The close reason a client that could not keep up reads.
pub const TOO_SLOW: &str =
    "The host closed this connection: it could not keep up with the updates.";
/// The answer to a request beyond [`Limits::max_in_flight`].
pub const TOO_MANY_REQUESTS: &str = "Too many requests at once on this connection.";

/// The answer to a handshake that carries `Origin` (a browser's script).
fn origin_refused() -> ErrorResponse {
    let mut r = ErrorResponse::new(Some(
        "Nostavio's host does not take connections from web pages.".to_string(),
    ));
    *r.status_mut() = StatusCode::FORBIDDEN;
    r
}

/// Whether a handshake is refused: any `Origin` header, on either listener.
pub fn refuses_handshake(req: &Request) -> bool {
    req.headers().contains_key("origin")
}

/// Which listener a connection came in on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenerKind {
    /// `127.0.0.1`: the local window (token) and devices.
    Loopback,
    /// The Tailscale address: devices only.
    Device,
}

/// The latest `tab.frame` waiting for one connection. Putting a frame replaces one not yet
/// sent, so at most one frame is ever queued per connection.
#[derive(Default)]
pub struct FrameSlot {
    latest: std::sync::Mutex<Option<Frame>>,
    notify: Notify,
    dropped: AtomicU64,
}

impl FrameSlot {
    pub fn put(&self, frame: Frame) {
        if let Ok(mut l) = self.latest.lock()
            && l.replace(frame).is_some()
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        self.notify.notify_one();
    }

    fn take(&self) -> Option<Frame> {
        self.latest.lock().ok().and_then(|mut l| l.take())
    }

    /// Frames replaced before they were sent (the connection was slower than the screencast).
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// What the writer task sends.
#[allow(clippy::large_enum_variant)] // messages; boxing would only complicate matching
enum Out {
    Frame(Frame),
    Ping,
}

/// The connection's outgoing queue, bounded at [`Limits::max_out_queue`] frames. A frame that
/// would go past the bound is not queued: the connection is marked too slow, the reader loop
/// ends it and the writer sends a close frame with [`TOO_SLOW`].
#[derive(Clone)]
struct OutQueue {
    tx: mpsc::UnboundedSender<Out>,
    len: Arc<AtomicUsize>,
    max: usize,
    slow: Arc<AtomicBool>,
    /// Wakes the reader loop (it ends the connection).
    slow_notify: Arc<Notify>,
    /// Wakes the writer (it sends the close frame).
    wake_writer: Arc<Notify>,
}

impl OutQueue {
    fn new(max: usize) -> (OutQueue, mpsc::UnboundedReceiver<Out>) {
        let (tx, rx) = mpsc::unbounded();
        (
            OutQueue {
                tx,
                len: Arc::new(AtomicUsize::new(0)),
                max,
                slow: Arc::new(AtomicBool::new(false)),
                slow_notify: Arc::new(Notify::new()),
                wake_writer: Arc::new(Notify::new()),
            },
            rx,
        )
    }

    /// Queue `o`; `false` when the connection is gone or too slow.
    fn push(&self, o: Out) -> bool {
        if self.slow.load(Ordering::SeqCst) {
            return false;
        }
        if self.len.fetch_add(1, Ordering::SeqCst) >= self.max {
            self.len.fetch_sub(1, Ordering::SeqCst);
            if !self.slow.swap(true, Ordering::SeqCst) {
                tracing::warn!("closing a connection that cannot keep up with its updates");
            }
            self.slow_notify.notify_one();
            self.wake_writer.notify_one();
            return false;
        }
        if self.tx.unbounded_send(o).is_err() {
            self.len.fetch_sub(1, Ordering::SeqCst);
            return false;
        }
        true
    }

    fn frame(&self, f: Frame) -> bool {
        self.push(Out::Frame(f))
    }

    fn is_slow(&self) -> bool {
        self.slow.load(Ordering::SeqCst)
    }
}

/// The loopback server. Also the first code that runs after the host binds, so it starts the
/// periphery that must be up before any client: terminal recovery, the device-listener
/// supervisor and the status-upload outbox.
pub async fn serve(ctx: Arc<HostCtx>, listener: TcpListener, shutdown: watch::Receiver<bool>) {
    ctx.services.terminals.recover(&ctx);
    // Round 5: a chat turn that ran when the host stopped is marked stopped.
    ctx.services.chat.recover(&ctx);
    ctx.services.net.boot(&ctx, shutdown.clone());
    ctx.services.status_upload.boot(&ctx, shutdown.clone());
    // Web view: the re-check (only while linked) and what a restart mid-link did.
    ctx.services.web_view.boot(&ctx, shutdown.clone());
    let stop = shutdown.clone();
    accept_loop(ctx, listener, ListenerKind::Loopback, shutdown, stop).await;
}

fn peer_allowed(kind: ListenerKind, peer: IpAddr, local: Option<IpAddr>) -> bool {
    match kind {
        ListenerKind::Loopback => peer.is_loopback(),
        // A loopback-bound device listener exists only under a test configuration.
        ListenerKind::Device => {
            is_tailscale_ip(peer) || (peer.is_loopback() && local.is_some_and(|l| l.is_loopback()))
        }
    }
}

fn admission(ctx: &HostCtx, kind: ListenerKind) -> &Arc<Admission> {
    match kind {
        ListenerKind::Loopback => &ctx.services.net.loopback,
        ListenerKind::Device => &ctx.services.net.device,
    }
}

/// Accept connections until `shutdown` or `stop` turns true. Boxed: a request on a connection
/// can start the device listener, whose task is this loop again.
pub fn accept_loop(
    ctx: Arc<HostCtx>,
    listener: TcpListener,
    kind: ListenerKind,
    shutdown: watch::Receiver<bool>,
    stop: watch::Receiver<bool>,
) -> futures::future::BoxFuture<'static, ()> {
    Box::pin(accept_loop_inner(ctx, listener, kind, shutdown, stop))
}

async fn accept_loop_inner(
    ctx: Arc<HostCtx>,
    listener: TcpListener,
    kind: ListenerKind,
    mut shutdown: watch::Receiver<bool>,
    mut stop: watch::Receiver<bool>,
) {
    let local = listener.local_addr().ok().map(|a| a.ip());
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((tcp, peer)) => {
                    if !peer_allowed(kind, peer.ip(), local) {
                        tracing::warn!(?kind, "refusing a connection from outside the allowed range");
                        continue;
                    }
                    let limits = Net::limits(&ctx);
                    let adm = admission(&ctx, kind);
                    let permit = match adm.admit(peer.ip(), &limits) {
                        Ok(p) => p,
                        // Every ordinary loopback slot is held: the window's own process may
                        // still take the slot kept for it (H1).
                        Err(Refusal::TooManyUnauthenticated)
                            if kind == ListenerKind::Loopback && is_the_window(&ctx, &tcp) =>
                        {
                            match adm.admit_window(peer.ip()) {
                                Ok(p) => p,
                                Err(why) => {
                                    tracing::debug!(?kind, ?why, "dropping a connection at accept");
                                    continue;
                                }
                            }
                        }
                        Err(why) => {
                            tracing::debug!(?kind, ?why, "dropping a connection at accept");
                            continue;
                        }
                    };
                    let _ = tcp.set_nodelay(true);
                    tokio::spawn(handle(
                        ctx.clone(),
                        tcp,
                        peer.ip(),
                        kind,
                        permit,
                        limits,
                        shutdown.clone(),
                        stop.clone(),
                    ));
                }
                Err(e) => {
                    tracing::warn!("accept failed: {}", e.kind());
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            },
            _ = shutdown.changed() => break,
            _ = stop.changed() => break,
        }
    }
}

/// The process at the other end of a loopback connection is the real window (the peer check
/// `hello` uses for the local token; in-process clients, the host's own tests, count too).
fn is_the_window(ctx: &HostCtx, tcp: &TcpStream) -> bool {
    match (tcp.peer_addr(), tcp.local_addr()) {
        (Ok(peer), Ok(local)) => peer::classify(&ctx.data.root, peer, local) == Principal::Local,
        _ => false,
    }
}

/// `subscribe` asks the forwarder for things that must be ordered with the stream.
enum FwdCmd {
    Attach { req_id: u64, session_id: String },
}

struct Conn {
    id: u64,
    kind: ListenerKind,
    peer: IpAddr,
    /// The client's address and the host's end of the connection (who the peer process is).
    sock: Option<(SocketAddr, SocketAddr)>,
    principal: Option<Principal>,
    /// Device id and the nonce issued by `hello`, awaiting `prove`.
    challenge: Option<(String, Bytes)>,
    forwarder: Option<JoinHandle<()>>,
    fwd: Option<mpsc::UnboundedSender<FwdCmd>>,
    out: OutQueue,
    frames: Arc<FrameSlot>,
    /// Held until authenticated (counts against the unauthenticated caps).
    permit: Option<PreAuthPermit>,
    limits: Limits,
    /// Requests running now (at most [`Limits::max_in_flight`]).
    in_flight: Arc<tokio::sync::Semaphore>,
}

impl Conn {
    fn send(&self, frame: Frame) {
        let _ = self.out.frame(frame);
    }

    fn reply(&self, id: u64, r: Result<Value, ProtoError>) {
        self.send(match r {
            Ok(v) => Frame::ok_value(id, v),
            Err(e) => Frame::err(id, e),
        });
    }

    fn caller(&self, principal: Principal) -> Caller {
        Caller {
            principal,
            conn: Some(ConnInfo {
                id: self.id,
                frames: self.frames.clone(),
            }),
        }
    }

    fn authenticated(&mut self, ctx: &HostCtx, principal: Principal) {
        if let Principal::Device(d) = &principal {
            ctx.conns.set_device(self.id, d.clone());
        }
        self.principal = Some(principal);
        self.permit = None;
        admission(ctx, self.kind).record_success(self.peer);
    }

    fn failed(&self, ctx: &HostCtx, f: &AuthFail) {
        // Loopback is exempt: see `services::net`.
        if f.strike && self.kind == ListenerKind::Device {
            admission(ctx, self.kind).record_failure(self.peer, &self.limits);
        }
    }
}

type Ws = WebSocketStream<TcpStream>;
type PairTask = JoinHandle<(u64, Result<Welcome, AuthFail>)>;

#[allow(clippy::too_many_arguments)] // one connection's whole context
async fn handle(
    ctx: Arc<HostCtx>,
    tcp: TcpStream,
    peer: IpAddr,
    kind: ListenerKind,
    permit: PreAuthPermit,
    limits: Limits,
    mut shutdown: watch::Receiver<bool>,
    mut stop: watch::Receiver<bool>,
) {
    let sock = tcp.peer_addr().ok().zip(tcp.local_addr().ok());
    let config = WebSocketConfig::default()
        .max_message_size(Some(limits.max_message_bytes))
        .max_frame_size(Some(limits.max_message_bytes));
    // H1: a handshake with `Origin` (a browser) is refused before a single frame.
    // The callback's type is tungstenite's (`Result<Response, ErrorResponse>`).
    #[allow(clippy::result_large_err)]
    let check = |req: &Request, res: Response| {
        if refuses_handshake(req) {
            tracing::info!(
                ?kind,
                "refusing a WebSocket handshake from a web page (Origin)"
            );
            Err(origin_refused())
        } else {
            Ok(res)
        }
    };
    let ws = match tokio::time::timeout(
        limits.pre_auth_timeout,
        tokio_tungstenite::accept_hdr_async_with_config(tcp, check, Some(config)),
    )
    .await
    {
        Ok(Ok(ws)) => ws,
        Ok(Err(e)) => {
            tracing::debug!("websocket handshake failed: {e}");
            return;
        }
        Err(_) => {
            tracing::debug!("websocket handshake timed out");
            return;
        }
    };
    let (sink, mut stream) = ws.split();
    let (out_tx, out_rx) = OutQueue::new(limits.max_out_queue.max(1));
    let frames = Arc::new(FrameSlot::default());
    let writer = tokio::spawn(write_loop(sink, out_rx, frames.clone(), out_tx.clone()));
    let slow = out_tx.slow_notify.clone();
    let (conn_id, mut kill) = ctx.conns.register(None);
    let mut conn = Conn {
        id: conn_id,
        kind,
        peer,
        sock,
        principal: None,
        challenge: None,
        forwarder: None,
        fwd: None,
        out: out_tx,
        frames,
        permit: Some(permit),
        limits: limits.clone(),
        in_flight: Arc::new(tokio::sync::Semaphore::new(limits.max_in_flight)),
    };

    let deadline = tokio::time::Instant::now() + limits.pre_auth_timeout;
    let mut pair_task: Option<PairTask> = None;
    let mut ping = tokio::time::interval(limits.ping_every);
    ping.reset();
    let mut last_heard = Instant::now();

    loop {
        tokio::select! {
            msg = stream.next() => {
                last_heard = Instant::now();
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        if conn.principal.is_none() && text.len() > limits.max_pre_auth_bytes {
                            tracing::debug!(conn = conn.id, "closing: oversized message before authentication");
                            break;
                        }
                        if !on_text(&ctx, &mut conn, &mut pair_task, text.as_str()).await {
                            break;
                        }
                    }
                    Some(Ok(Message::Binary(_))) if conn.principal.is_none() => break,
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(e)) => {
                        tracing::debug!(conn = conn.id, "read failed: {e}");
                        break;
                    }
                    Some(Ok(_)) => {} // pings, pongs, binary after auth
                }
            }
            joined = join_pair(&mut pair_task) => {
                pair_task = None;
                if let Some((id, r)) = joined {
                    match r {
                        Ok(w) => {
                            if let Some(d) = w.device_id.clone() {
                                conn.authenticated(&ctx, Principal::Device(d));
                            }
                            conn.reply(id, to_value(&w));
                        }
                        Err(f) => {
                            conn.failed(&ctx, &f);
                            conn.reply(id, Err(f.error));
                        }
                    }
                }
            }
            _ = tokio::time::sleep_until(deadline), if conn.principal.is_none() && pair_task.is_none() => {
                tracing::debug!(conn = conn.id, "closing: no authentication in time");
                break;
            }
            _ = ping.tick(), if conn.principal.is_some() => {
                if last_heard.elapsed() >= limits.dead_after {
                    tracing::debug!(conn = conn.id, "closing: no answer to keepalive");
                    break;
                }
                let _ = conn.out.push(Out::Ping);
            }
            _ = slow.notified() => {
                tracing::debug!(conn = conn.id, "closing: the client cannot keep up");
                break;
            }
            _ = shutdown.changed() => break,
            _ = stop.changed() => break,
            _ = kill.changed() => {
                tracing::info!(conn = conn.id, "closing a revoked device's connection");
                conn.send(Frame::err(
                    0,
                    ProtoError::new(ErrorCode::Revoked, "this device was revoked on the host"),
                ));
                break;
            }
        }
    }

    if let Some(t) = pair_task.take() {
        t.abort();
    }
    if let Some(f) = conn.forwarder.take() {
        f.abort();
    }
    ctx.services.takeover.connection_closed(&ctx, conn.id).await;
    if let Some(Principal::Device(d)) = &conn.principal {
        ctx.services.pairing.on_disconnect(&ctx, d);
    }
    ctx.conns.unregister(conn.id);
    drop(conn); // closes the queue; the writer sends Close and ends
    let abort = writer.abort_handle();
    if tokio::time::timeout(Duration::from_secs(2), writer)
        .await
        .is_err()
    {
        // A client that reads nothing: the socket is dropped now, not after the send timeout.
        abort.abort();
    }
}

async fn join_pair(t: &mut Option<PairTask>) -> Option<(u64, Result<Welcome, AuthFail>)> {
    match t {
        Some(h) => h.await.ok(),
        None => std::future::pending().await,
    }
}

async fn write_loop(
    mut sink: SplitSink<Ws, Message>,
    mut rx: mpsc::UnboundedReceiver<Out>,
    frames: Arc<FrameSlot>,
    queue: OutQueue,
) {
    loop {
        if queue.is_slow() {
            let close = CloseFrame {
                code: CloseCode::Again,
                reason: TOO_SLOW.into(),
            };
            let _ = tokio::time::timeout(
                Duration::from_secs(1),
                sink.send(Message::Close(Some(close))),
            )
            .await;
            return;
        }
        let frame = tokio::select! {
            biased;
            o = rx.next() => match o {
                Some(o) => {
                    queue.len.fetch_sub(1, Ordering::SeqCst);
                    match o {
                        Out::Frame(f) => Some(f),
                        Out::Ping => {
                            if send(&mut sink, Message::Ping(Vec::new().into())).await.is_err() {
                                return;
                            }
                            continue;
                        }
                    }
                }
                None => break,
            },
            _ = queue.wake_writer.notified() => continue,
            _ = frames.notify.notified() => frames.take(),
        };
        let Some(frame) = frame else { continue };
        match encode(&frame) {
            Ok(text) => {
                if send(&mut sink, Message::text(text)).await.is_err() {
                    return;
                }
            }
            Err(e) => tracing::error!("cannot encode a frame: {e}"),
        }
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), sink.send(Message::Close(None))).await;
}

async fn send(sink: &mut SplitSink<Ws, Message>, m: Message) -> Result<(), ()> {
    match tokio::time::timeout(SEND_TIMEOUT, sink.send(m)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

/// One text frame. Returns `false` to close the connection.
async fn on_text(
    ctx: &Arc<HostCtx>,
    conn: &mut Conn,
    pair_task: &mut Option<PairTask>,
    text: &str,
) -> bool {
    let (id, method, params) = match decode(text) {
        Ok(Frame::Req { id, method, params }) => (id, method, params),
        Ok(_) => return true, // clients send only requests
        Err(e) => {
            tracing::debug!("unreadable frame: {e}");
            // Garbage before authentication is not worth keeping a socket open for.
            return conn.principal.is_some();
        }
    };

    let Some(who) = conn.principal.clone() else {
        if let Err(e) = rpc::authorize(None, &method, &params) {
            conn.reply(id, Err(e));
            return true;
        }
        // H1: pairing only ever comes from a device, on the device listener; a code typed on
        // this PC is not checked, so it can never void a code shown for a device.
        if method == methods::PairBegin::NAME && conn.kind == ListenerKind::Loopback {
            tracing::info!("refusing pair.begin on the loopback listener");
            conn.reply(
                id,
                Err(ProtoError::new(
                    ErrorCode::Forbidden,
                    PAIR_ON_DEVICE_LISTENER,
                )),
            );
            return true;
        }
        if pair_task.is_some() {
            conn.reply(
                id,
                Err(ProtoError::bad_request("a pairing is waiting for the host")),
            );
            return true;
        }
        if method == methods::PairBegin::NAME {
            match parse_params::<methods::PairBegin>(params) {
                Ok(p) => {
                    let ctx = ctx.clone();
                    *pair_task = Some(tokio::spawn(async move {
                        let r = ctx.services.pairing.begin(&ctx, p).await;
                        (id, r)
                    }));
                }
                Err(e) => conn.reply(id, Err(e)),
            }
            return true;
        }
        let r = authenticate(ctx, conn, &method, params).await;
        match r {
            Ok(v) => conn.reply(id, Ok(v)),
            Err(f) => {
                conn.failed(ctx, &f);
                conn.reply(id, Err(f.error));
            }
        }
        return true;
    };

    if let Principal::Device(d) = &who
        && ctx.services.pairing.is_revoked(d)
    {
        conn.reply(
            id,
            Err(ProtoError::new(
                ErrorCode::Revoked,
                "this device was revoked on the host",
            )),
        );
        return false;
    }
    if let Err(e) = rpc::authorize(Some(&who), &method, &params) {
        conn.reply(id, Err(e));
        return true;
    }
    if method == methods::Subscribe::NAME {
        match parse_params::<methods::Subscribe>(params) {
            Ok(p) => {
                if let Some(f) = conn.forwarder.take() {
                    f.abort();
                }
                let (fwd_tx, fwd_rx) = mpsc::unbounded();
                conn.fwd = Some(fwd_tx);
                conn.forwarder = Some(tokio::spawn(forward(
                    ctx.clone(),
                    conn.out.clone(),
                    id,
                    p.since,
                    who.is_local(),
                    fwd_rx,
                )));
            }
            Err(e) => conn.reply(id, Err(e)),
        }
        return true;
    }
    if method == methods::TermAttach::NAME
        && let Some(fwd) = &conn.fwd
    {
        match parse_params::<methods::TermAttach>(params) {
            Ok(p) => {
                let cmd = FwdCmd::Attach {
                    req_id: id,
                    session_id: p.session_id,
                };
                if fwd.unbounded_send(cmd).is_err() {
                    conn.reply(id, Err(ProtoError::internal("the event stream ended")));
                }
            }
            Err(e) => conn.reply(id, Err(e)),
        }
        return true;
    }

    // H9i: a bounded number of requests at once per connection.
    let Ok(running) = conn.in_flight.clone().try_acquire_owned() else {
        conn.reply(
            id,
            Err(ProtoError::new(ErrorCode::RateLimited, TOO_MANY_REQUESTS)),
        );
        return true;
    };
    let ctx = ctx.clone();
    let out = conn.out.clone();
    let caller = conn.caller(who);
    tokio::spawn(async move {
        let r = rpc::dispatch_as(&ctx, &caller, &method, params).await;
        drop(running);
        if let Err(e) = &r
            && e.code == ErrorCode::Internal
        {
            tracing::error!(%method, "internal error: {}", e.message);
        }
        let _ = out.frame(match r {
            Ok(v) => Frame::ok_value(id, v),
            Err(e) => Frame::err(id, e),
        });
    });
    true
}

pub(crate) fn welcome(ctx: &HostCtx, device_id: Option<String>) -> Result<Welcome, ProtoError> {
    Ok(Welcome {
        host_name: ctx.host_name.clone(),
        host_version: host_version().into(),
        proto: PROTO_VERSION,
        device_id,
        head_seq: ctx
            .bus
            .head_seq()
            .map_err(|e| ProtoError::internal(e.to_string()))?,
        demo: ctx.demo,
        sandbox: ctx.sandbox,
    })
}

fn to_value<T: serde::Serialize>(v: &T) -> Result<Value, ProtoError> {
    serde_json::to_value(v).map_err(|e| ProtoError::internal(e.to_string()))
}

/// `hello` (local token, or device id -> challenge) and `prove`.
async fn authenticate(
    ctx: &Arc<HostCtx>,
    conn: &mut Conn,
    method: &str,
    params: Value,
) -> Result<Value, AuthFail> {
    match method {
        "hello" => {
            let p = parse_params::<methods::Hello>(params)?;
            if p.proto != PROTO_VERSION {
                return Err(ProtoError::new(
                    ErrorCode::ProtoMismatch,
                    format!("host speaks protocol {PROTO_VERSION}, client {}", p.proto),
                )
                .into());
            }
            if let Some(token) = p.token {
                if conn.kind != ListenerKind::Loopback {
                    return Err(AuthFail::strike(ProtoError::unauthorized(
                        "the local token is not accepted on this address",
                    )));
                }
                if !tokens_match(&token, &ctx.token) {
                    return Err(AuthFail::strike(ProtoError::unauthorized("bad token")));
                }
                // Round 5: the token alone is not the window.
                let principal = match conn.sock {
                    Some((peer, local)) => peer::classify(&ctx.data.root, peer, local),
                    None => Principal::BareLocal,
                };
                conn.authenticated(ctx, principal);
                return Ok(to_value(&HelloResult::Welcome(welcome(ctx, None)?))?);
            }
            let Some(device_id) = p.device_id else {
                return Err(AuthFail::strike(ProtoError::unauthorized(
                    "hello needs a token or a device id",
                )));
            };
            let nonce = ctx.services.pairing.challenge(ctx, &device_id).await?;
            conn.challenge = Some((device_id, nonce.clone()));
            Ok(to_value(&HelloResult::Challenge { nonce })?)
        }
        "prove" => {
            let p = parse_params::<methods::Prove>(params)?;
            let Some((device_id, nonce)) = conn.challenge.take() else {
                return Err(AuthFail::strike(ProtoError::unauthorized(
                    "prove without a challenge",
                )));
            };
            let w = ctx
                .services
                .pairing
                .prove(ctx, &device_id, &nonce, &p.signature)
                .await?;
            conn.authenticated(ctx, Principal::Device(device_id.clone()));
            // A revocation between the check and `set_device` would have missed this socket.
            if ctx.services.pairing.is_revoked(&device_id) {
                return Err(ProtoError::new(ErrorCode::Revoked, "this device was revoked").into());
            }
            Ok(to_value(&w)?)
        }
        _ => Err(ProtoError::unauthorized("send hello first").into()),
    }
}

/// Per session: the output offset this connection has delivered up to.
#[derive(Default)]
struct TermCursor(HashMap<String, u64>);

impl TermCursor {
    /// The part of `c` this connection has not seen yet, with the offset of its first byte.
    fn admit(&mut self, c: &TermChunk) -> Option<(u64, Vec<u8>)> {
        let end = c.offset + c.data.len() as u64;
        let pos = self.0.entry(c.session_id.to_string()).or_insert(c.offset);
        if end <= *pos {
            return None;
        }
        let first = (*pos).max(c.offset);
        let skip = usize::try_from(first - c.offset).unwrap_or(usize::MAX);
        *pos = end;
        c.data.get(skip..).map(|d| (first, d.to_vec()))
    }
}

fn term_event(ctx: &HostCtx, session_id: &str, offset: u64, data: Vec<u8>) -> Frame {
    Frame::event(EventEnvelope {
        seq: 0,
        at: ctx.now(),
        event: Event::TermOutput {
            session_id: session_id.to_string(),
            data: Bytes(data),
            offset,
        },
    })
}

/// Whether a bus event goes to this connection.
fn wanted(env: &EventEnvelope, local: bool) -> bool {
    match &env.event {
        // The confirm prompt is for the host PC's window only.
        Event::PairRequested { .. } => local,
        // Never on the bus (frames go to the controller only; output is merged below).
        Event::TabFrame { .. } | Event::TermOutput { .. } => false,
        _ => true,
    }
}

/// `subscribe`: reply, replay what was missed, then stream live events and terminal output.
async fn forward(
    ctx: Arc<HostCtx>,
    out: OutQueue,
    req_id: u64,
    since: Option<u64>,
    local: bool,
    mut cmds: mpsc::UnboundedReceiver<FwdCmd>,
) {
    let send = |f: Frame| out.frame(f);
    // Subscribe to the bus and the terminals before reading the journal so nothing falls in
    // between.
    let mut rx = ctx.bus.subscribe();
    let mut term_rx = ctx.services.terminals.subscribe_output();
    let head = match ctx.bus.head_seq() {
        Ok(h) => h,
        Err(e) => {
            send(Frame::err(req_id, ProtoError::internal(e.to_string())));
            return;
        }
    };
    let replay = match since {
        Some(s) if s < head => match ctx.bus.replay(s, MAX_REPLAY) {
            Ok(r) => r,
            Err(e) => {
                send(Frame::err(req_id, ProtoError::internal(e.to_string())));
                return;
            }
        },
        _ => Vec::new(),
    };
    // A `since` older than the journal's oldest kept event: the replay cannot be complete.
    let refetch = match since {
        Some(s) => match ctx.store() {
            Ok(store) => store.missed_pruned(s).unwrap_or(true),
            Err(_) => true,
        },
        None => false,
    };
    let replay: Vec<EventEnvelope> = replay.into_iter().filter(|e| wanted(e, local)).collect();
    let res = SubscribeResult {
        head_seq: head,
        replay: replay.len() as u32,
        refetch,
    };
    match Frame::ok::<methods::Subscribe>(req_id, &res) {
        Ok(f) => {
            send(f);
        }
        Err(e) => {
            tracing::error!("cannot encode subscribe result: {e}");
            return;
        }
    }
    let mut last = head;
    for env in replay {
        last = last.max(env.seq);
        if !send(Frame::event(env)) {
            return;
        }
    }
    let mut cursor = TermCursor::default();
    let mut term_open = true;
    loop {
        tokio::select! {
            biased;
            cmd = cmds.next() => match cmd {
                Some(FwdCmd::Attach { req_id, session_id }) => {
                    let frame = match ctx.services.terminals.attach_at(&ctx, &session_id) {
                        Ok((res, end)) => {
                            cursor.0.insert(session_id, end);
                            match Frame::ok::<methods::TermAttach>(req_id, &res) {
                                Ok(f) => f,
                                Err(e) => Frame::err(req_id, ProtoError::internal(e.to_string())),
                            }
                        }
                        Err(e) => Frame::err(req_id, e),
                    };
                    if !send(frame) {
                        return;
                    }
                }
                None => return,
            },
            chunk = term_rx.recv(), if term_open => match chunk {
                Ok(c) => {
                    if let Some((offset, data)) = cursor.admit(&c)
                        && !send(term_event(&ctx, &c.session_id, offset, data))
                    {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    // Fell behind: re-read what this connection missed from each session's buffer.
                    let positions: Vec<(String, u64)> =
                        cursor.0.iter().map(|(k, v)| (k.clone(), *v)).collect();
                    for (sid, pos) in positions {
                        if let Some((data, end)) = ctx.services.terminals.read_from(&sid, pos) {
                            cursor.0.insert(sid.clone(), end);
                            let offset = end - data.len() as u64;
                            if !data.is_empty() && !send(term_event(&ctx, &sid, offset, data)) {
                                return;
                            }
                        }
                    }
                }
                Err(broadcast::error::RecvError::Closed) => term_open = false,
            },
            ev = rx.recv() => match ev {
                Ok(env) => {
                    if env.seq != 0 {
                        if env.seq <= last {
                            continue;
                        }
                        last = env.seq;
                    }
                    if wanted(&env, local) && !send(Frame::event(env)) {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    // Fell behind the bus: catch up from the journal.
                    match ctx.bus.replay(last, MAX_REPLAY) {
                        Ok(missed) => {
                            for env in missed {
                                last = last.max(env.seq);
                                if wanted(&env, local) && !send(Frame::event(env)) {
                                    return;
                                }
                            }
                        }
                        Err(e) => {
                            tracing::error!("replay after lag failed: {e}");
                            return;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(offset: u64, data: &[u8]) -> TermChunk {
        TermChunk {
            session_id: Arc::from("t"),
            offset,
            data: Arc::from(data),
        }
    }

    #[test]
    fn cursor_trims_and_drops() {
        let mut c = TermCursor::default();
        assert_eq!(c.admit(&chunk(0, b"abc")), Some((0, b"abc".to_vec())));
        assert_eq!(c.admit(&chunk(0, b"abc")), None, "duplicate");
        assert_eq!(c.admit(&chunk(3, b"de")), Some((3, b"de".to_vec())));
        // Attach snapshot ended at 7: a chunk straddling it is trimmed, and its offset says so.
        c.0.insert("t".into(), 7);
        assert_eq!(c.admit(&chunk(5, b"fgh")), Some((7, b"h".to_vec())));
        assert_eq!(c.admit(&chunk(8, b"")), None);
    }

    #[test]
    fn a_handshake_with_origin_is_refused() {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let plain = "ws://127.0.0.1:1/".into_client_request().unwrap();
        assert!(!refuses_handshake(&plain), "what nv_proto::Client sends");
        for (name, value) in [
            ("Origin", "https://evil.example"),
            ("origin", "null"),
            ("ORIGIN", "http://localhost:5173"),
        ] {
            let mut req = "ws://127.0.0.1:1/".into_client_request().unwrap();
            req.headers_mut().insert(name, value.parse().unwrap());
            assert!(refuses_handshake(&req), "{name}: {value}");
        }
        assert_eq!(origin_refused().status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn the_out_queue_is_bounded() {
        let (q, mut rx) = OutQueue::new(2);
        assert!(q.push(Out::Ping) && q.push(Out::Ping));
        assert!(!q.push(Out::Ping), "the third is past the bound");
        assert!(q.is_slow());
        assert!(!q.push(Out::Ping), "nothing more once slow");
        assert!(rx.try_recv().is_ok(), "the two queued frames are there");
    }

    #[test]
    fn peers_are_filtered_per_listener() {
        let lo: IpAddr = [127, 0, 0, 1].into();
        let ts: IpAddr = [100, 70, 1, 2].into();
        let lan: IpAddr = [192, 168, 1, 3].into();
        assert!(peer_allowed(ListenerKind::Loopback, lo, Some(lo)));
        assert!(!peer_allowed(ListenerKind::Loopback, ts, Some(lo)));
        assert!(peer_allowed(ListenerKind::Device, ts, Some(ts)));
        assert!(!peer_allowed(ListenerKind::Device, lan, Some(ts)));
        assert!(!peer_allowed(ListenerKind::Device, lo, Some(ts)));
        assert!(peer_allowed(ListenerKind::Device, lo, Some(lo)));
    }
}
