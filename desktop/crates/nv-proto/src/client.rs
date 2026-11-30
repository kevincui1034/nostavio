//! The async client used by the window (and later the iPhone bridge).
//!
//! One tokio task owns the socket. `Client` is a cheap, cloneable handle; `call` and the
//! `EventStream` use executor-agnostic `futures` channels, so the GPUI side can await them on
//! its own executor while the socket lives on a tokio runtime thread.
//!
//! On a dropped connection the task reconnects with backoff, authenticates again, and sends
//! `subscribe { since: last_seq }` so missed durable events are replayed. Pending calls fail with
//! `ClientError::Disconnected`; they are never resent (a resend could double an action).

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use futures::channel::{mpsc, oneshot};
use futures::{SinkExt, Stream, StreamExt};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::PROTO_VERSION;
use crate::auth::{Auth, public_key_b64, sign_challenge};
use crate::error::{ErrorCode, ProtoError};
use crate::event::EventEnvelope;
use crate::frame::{CodecError, Frame, decode, encode};
use crate::method::{Method, methods};
use crate::wire::{
    ClientInfo, HelloParams, HelloResult, PairBeginParams, ProveParams, SubscribeParams,
    SubscribeResult, Welcome,
};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("cannot reach the host: {0}")]
    Connect(String),
    #[error("websocket error: {0}")]
    WebSocket(String),
    #[error(transparent)]
    Codec(#[from] CodecError),
    /// The host answered with an error.
    #[error(transparent)]
    Remote(ProtoError),
    /// Bad token or signature, revoked device, rejected pairing. Not retried.
    #[error("authentication failed: {0}")]
    Auth(ProtoError),
    #[error("protocol version mismatch: host {host}, client {client}")]
    ProtoMismatch { host: u32, client: u32 },
    /// The connection dropped while the call was in flight (it may or may not have run).
    #[error("not connected to the host")]
    Disconnected,
    #[error("the client was closed")]
    Closed,
    #[error("the call timed out")]
    Timeout,
}

impl ClientError {
    /// Reconnecting will not help.
    pub fn is_fatal(&self) -> bool {
        matches!(
            self,
            ClientError::Auth(_) | ClientError::ProtoMismatch { .. } | ClientError::Closed
        )
    }

    /// The host's error code, when the host answered.
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            ClientError::Remote(e) | ClientError::Auth(e) => Some(e.code),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub client: ClientInfo,
    /// Reconnect after a drop (default true).
    pub reconnect: bool,
    /// Calls without a response after this long fail with `Timeout` (default 30 s).
    pub call_timeout: Duration,
    /// Longest wait between reconnect attempts (default 10 s).
    pub max_backoff: Duration,
}

impl Default for ClientOptions {
    fn default() -> Self {
        ClientOptions {
            client: ClientInfo {
                name: "nostavio".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                platform: std::env::consts::OS.into(),
            },
            reconnect: true,
            call_timeout: Duration::from_secs(30),
            max_backoff: Duration::from_secs(10),
        }
    }
}

/// Connection state changes, interleaved with events on the `EventStream`.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnState {
    Connected(Welcome),
    /// Waiting before attempt `attempt`.
    Reconnecting {
        attempt: u32,
        error: String,
    },
    /// No more events will arrive. `code`: the host's error code when it refused the
    /// connection (`Revoked`, `Unauthorized`, `PairRejected`...), so a client need not match
    /// on the message.
    Closed {
        error: Option<String>,
        code: Option<ErrorCode>,
    },
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)] // messages; boxing would only complicate matching
pub enum StreamItem {
    Event(EventEnvelope),
    State(ConnState),
    /// The host pruned events this client had not seen (`SubscribeResult::refetch`): reload
    /// every piece of state instead of trusting the replay. Follows `State(Connected)`.
    Refetch,
}

/// Events and connection states, in order. Ends after `ConnState::Closed`.
pub struct EventStream {
    rx: mpsc::UnboundedReceiver<StreamItem>,
}

impl std::fmt::Debug for EventStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventStream").finish_non_exhaustive()
    }
}

impl Stream for EventStream {
    type Item = StreamItem;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<StreamItem>> {
        self.rx.poll_next_unpin(cx)
    }
}

type Reply = oneshot::Sender<Result<Value, ClientError>>;

enum Cmd {
    Call {
        id: u64,
        method: &'static str,
        params: Value,
        /// The method's own limit (`Method::TIMEOUT`); `None` is `call_timeout`.
        timeout: Option<Duration>,
        reply: Reply,
    },
    Close,
}

struct Shared {
    next_id: AtomicU64,
    welcome: Mutex<Option<Welcome>>,
}

/// A handle to one host connection. Clone freely.
#[derive(Clone)]
pub struct Client {
    cmd: mpsc::UnboundedSender<Cmd>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

impl Client {
    /// Connect, authenticate and subscribe; fails if the first attempt fails. Must be called
    /// inside a tokio runtime. `addr`: `127.0.0.1:51234` or a `ws://` URL.
    pub async fn connect(addr: &str, auth: Auth) -> Result<(Client, EventStream), ClientError> {
        Client::connect_with(addr, auth, ClientOptions::default()).await
    }

    pub async fn connect_with(
        addr: &str,
        auth: Auth,
        opts: ClientOptions,
    ) -> Result<(Client, EventStream), ClientError> {
        let (first_tx, first_rx) = oneshot::channel();
        let (client, stream) = Client::start(
            &tokio::runtime::Handle::current(),
            addr,
            auth,
            opts,
            Some(first_tx),
        );
        match first_rx.await {
            Ok(Ok(_)) => Ok((client, stream)),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(ClientError::Closed),
        }
    }

    /// Start connecting in the background on `rt` and return at once. Failures and reconnects
    /// arrive as `ConnState` items on the stream. Use this from a UI thread.
    pub fn spawn(
        rt: &tokio::runtime::Handle,
        addr: &str,
        auth: Auth,
        opts: ClientOptions,
    ) -> (Client, EventStream) {
        Client::start(rt, addr, auth, opts, None)
    }

    fn start(
        rt: &tokio::runtime::Handle,
        addr: &str,
        auth: Auth,
        opts: ClientOptions,
        first: Option<oneshot::Sender<Result<Welcome, ClientError>>>,
    ) -> (Client, EventStream) {
        let (cmd_tx, cmd_rx) = mpsc::unbounded();
        let (evt_tx, evt_rx) = mpsc::unbounded();
        let shared = Arc::new(Shared {
            next_id: AtomicU64::new(1),
            welcome: Mutex::new(None),
        });
        let actor = Actor {
            addr: addr.to_string(),
            auth,
            opts,
            shared: shared.clone(),
            cmd_rx,
            evt_tx,
            last_seq: None,
        };
        rt.spawn(actor.run(first));
        (
            Client {
                cmd: cmd_tx,
                shared,
            },
            EventStream { rx: evt_rx },
        )
    }

    /// Call a method and wait for its typed result. Executor-agnostic. Fails with
    /// `ClientError::Timeout` after `M::TIMEOUT`, or `ClientOptions::call_timeout` when the
    /// method sets none.
    pub async fn call<M: Method>(&self, params: M::Params) -> Result<M::Result, ClientError> {
        let params = serde_json::to_value(&params).map_err(CodecError::from)?;
        let (reply, rx) = oneshot::channel();
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        self.cmd
            .unbounded_send(Cmd::Call {
                id,
                method: M::NAME,
                params,
                timeout: M::TIMEOUT,
                reply,
            })
            .map_err(|_| ClientError::Closed)?;
        let value = rx.await.map_err(|_| ClientError::Closed)??;
        serde_json::from_value(value).map_err(|e| ClientError::Codec(CodecError::Json(e)))
    }

    /// Call a method by its wire name with JSON params and get its JSON result, for bridges
    /// that forward calls untyped (the Tauri window passes the page's calls straight through).
    /// A name that is not in [`METHOD_NAMES`](crate::METHOD_NAMES) fails with
    /// `ErrorCode::UnknownMethod` without reaching the host. The method's own timeout applies.
    pub async fn call_value(&self, method: &str, params: Value) -> Result<Value, ClientError> {
        let Some(name) = crate::method::METHOD_NAMES
            .iter()
            .copied()
            .find(|n| *n == method)
        else {
            return Err(ClientError::Remote(ProtoError::new(
                ErrorCode::UnknownMethod,
                format!("unknown method `{method}`"),
            )));
        };
        let (reply, rx) = oneshot::channel();
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        self.cmd
            .unbounded_send(Cmd::Call {
                id,
                method: name,
                params,
                timeout: crate::method::timeout_of(name),
                reply,
            })
            .map_err(|_| ClientError::Closed)?;
        rx.await.map_err(|_| ClientError::Closed)?
    }

    /// The latest `Welcome`, once connected.
    pub fn welcome(&self) -> Option<Welcome> {
        self.shared.welcome.lock().ok().and_then(|w| w.clone())
    }

    /// Close the connection and stop reconnecting.
    pub fn close(&self) {
        let _ = self.cmd.unbounded_send(Cmd::Close);
    }
}

struct Actor {
    addr: String,
    auth: Auth,
    opts: ClientOptions,
    shared: Arc<Shared>,
    cmd_rx: mpsc::UnboundedReceiver<Cmd>,
    evt_tx: mpsc::UnboundedSender<StreamItem>,
    /// Last durable seq seen; `subscribe { since }` on reconnect.
    last_seq: Option<u64>,
}

enum End {
    /// `close()` or every handle dropped.
    Closed,
    Dropped(String),
}

impl Actor {
    async fn run(mut self, mut first: Option<oneshot::Sender<Result<Welcome, ClientError>>>) {
        let mut attempt: u32 = 0;
        loop {
            let error = match self.connect_once().await {
                Ok((ws, welcome, sub)) => {
                    attempt = 0;
                    if sub.refetch {
                        // The replay is incomplete and moot: the client reloads everything.
                        self.last_seq = Some(sub.head_seq);
                    } else if self.last_seq.is_none() {
                        self.last_seq = Some(welcome.head_seq);
                    }
                    if let Ok(mut w) = self.shared.welcome.lock() {
                        *w = Some(welcome.clone());
                    }
                    if let Some(f) = first.take() {
                        let _ = f.send(Ok(welcome.clone()));
                    }
                    self.emit(StreamItem::State(ConnState::Connected(welcome)));
                    if sub.refetch {
                        self.emit(StreamItem::Refetch);
                    }
                    match self.serve(ws).await {
                        End::Closed => {
                            self.emit(StreamItem::State(ConnState::Closed {
                                error: None,
                                code: None,
                            }));
                            return;
                        }
                        End::Dropped(e) => e,
                    }
                }
                Err(e) => {
                    if let Some(f) = first.take() {
                        let _ = f.send(Err(e));
                        return;
                    }
                    if e.is_fatal() || !self.opts.reconnect {
                        self.emit(StreamItem::State(ConnState::Closed {
                            error: Some(e.to_string()),
                            code: e.code(),
                        }));
                        return;
                    }
                    e.to_string()
                }
            };
            if !self.opts.reconnect {
                self.emit(StreamItem::State(ConnState::Closed {
                    error: Some(error),
                    code: None,
                }));
                return;
            }
            attempt = attempt.saturating_add(1);
            self.emit(StreamItem::State(ConnState::Reconnecting {
                attempt,
                error: error.clone(),
            }));
            let backoff = Duration::from_millis(250u64.saturating_mul(1 << attempt.min(6)))
                .min(self.opts.max_backoff);
            if self.wait_offline(backoff).await {
                self.emit(StreamItem::State(ConnState::Closed {
                    error: None,
                    code: None,
                }));
                return;
            }
        }
    }

    fn emit(&self, item: StreamItem) {
        let _ = self.evt_tx.unbounded_send(item);
    }

    fn next_id(&self) -> u64 {
        self.shared.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Sleep while offline, failing calls at once. Returns `true` if the client was closed.
    async fn wait_offline(&mut self, d: Duration) -> bool {
        let sleep = tokio::time::sleep(d);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => return false,
                cmd = self.cmd_rx.next() => match cmd {
                    None | Some(Cmd::Close) => return true,
                    Some(Cmd::Call { reply, .. }) => {
                        let _ = reply.send(Err(ClientError::Disconnected));
                    }
                },
            }
        }
    }

    async fn connect_once(&mut self) -> Result<(Ws, Welcome, SubscribeResult), ClientError> {
        let url = if self.addr.starts_with("ws://") || self.addr.starts_with("wss://") {
            self.addr.clone()
        } else {
            format!("ws://{}/", self.addr)
        };
        let (mut ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|e| ClientError::Connect(e.to_string()))?;

        let welcome = match self.auth.clone() {
            Auth::LocalToken(token) => {
                let hello = HelloParams {
                    proto: PROTO_VERSION,
                    client: self.opts.client.clone(),
                    device_id: None,
                    token: Some(token),
                };
                match self
                    .handshake_call::<methods::Hello>(&mut ws, &hello)
                    .await?
                {
                    HelloResult::Welcome(w) => w,
                    HelloResult::Challenge { .. } => {
                        return Err(ClientError::Auth(ProtoError::unauthorized(
                            "host asked a local client for a device signature",
                        )));
                    }
                }
            }
            Auth::Device { device_id, key } => {
                let hello = HelloParams {
                    proto: PROTO_VERSION,
                    client: self.opts.client.clone(),
                    device_id: Some(device_id),
                    token: None,
                };
                match self
                    .handshake_call::<methods::Hello>(&mut ws, &hello)
                    .await?
                {
                    HelloResult::Welcome(w) => w,
                    HelloResult::Challenge { nonce } => {
                        let prove = ProveParams {
                            signature: sign_challenge(&key, nonce.as_slice()),
                        };
                        self.handshake_call::<methods::Prove>(&mut ws, &prove)
                            .await?
                    }
                }
            }
            Auth::Pair {
                code,
                device_name,
                kind,
                key,
            } => {
                let begin = PairBeginParams {
                    proto: PROTO_VERSION,
                    client: self.opts.client.clone(),
                    code,
                    device_name,
                    kind,
                    public_key: public_key_b64(&key),
                };
                let w = self
                    .handshake_call::<methods::PairBegin>(&mut ws, &begin)
                    .await?;
                if let Some(device_id) = w.device_id.clone() {
                    self.auth = Auth::Device { device_id, key };
                }
                w
            }
        };
        if welcome.proto != PROTO_VERSION {
            return Err(ClientError::ProtoMismatch {
                host: welcome.proto,
                client: PROTO_VERSION,
            });
        }
        let sub = SubscribeParams {
            since: self.last_seq,
        };
        let sub = self
            .handshake_call::<methods::Subscribe>(&mut ws, &sub)
            .await?;
        Ok((ws, welcome, sub))
    }

    /// A call during the handshake, before the serve loop runs. Events arriving meanwhile are
    /// forwarded.
    async fn handshake_call<M: Method>(
        &mut self,
        ws: &mut Ws,
        params: &M::Params,
    ) -> Result<M::Result, ClientError> {
        let id = self.next_id();
        let text = encode(&Frame::request::<M>(id, params)?)?;
        ws.send(Message::text(text))
            .await
            .map_err(|e| ClientError::WebSocket(e.to_string()))?;
        // pair.begin waits for a person on the host; everything else should be quick.
        let limit = if M::NAME == methods::PairBegin::NAME {
            Duration::from_secs(300)
        } else {
            M::TIMEOUT.unwrap_or(self.opts.call_timeout)
        };
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let msg = tokio::time::timeout_at(deadline, ws.next())
                .await
                .map_err(|_| ClientError::Timeout)?;
            let msg = match msg {
                None => return Err(ClientError::Connect("closed during handshake".into())),
                Some(Err(e)) => return Err(ClientError::WebSocket(e.to_string())),
                Some(Ok(m)) => m,
            };
            let Message::Text(text) = msg else { continue };
            match decode(text.as_str())? {
                Frame::Res {
                    id: rid,
                    ok,
                    result,
                    error,
                } if rid == id => {
                    return match crate::frame::parse_result::<M>(ok, result, error) {
                        Ok(r) => Ok(r),
                        Err(e) if is_auth_code(e.code) => Err(ClientError::Auth(e)),
                        Err(e) if e.code == ErrorCode::ProtoMismatch => {
                            Err(ClientError::ProtoMismatch {
                                host: 0,
                                client: PROTO_VERSION,
                            })
                        }
                        Err(e) => Err(ClientError::Remote(e)),
                    };
                }
                Frame::Evt { seq, at, event } => self.forward(seq, at, event),
                _ => {}
            }
        }
    }

    fn forward(&mut self, seq: u64, at: nv_core::Timestamp, event: crate::event::Event) {
        if seq > 0 {
            if self.last_seq.is_some_and(|l| seq <= l) {
                return; // already seen (replay overlap)
            }
            self.last_seq = Some(seq);
        }
        self.emit(StreamItem::Event(EventEnvelope { seq, at, event }));
    }

    async fn serve(&mut self, ws: Ws) -> End {
        let (mut sink, mut stream) = ws.split();
        // id -> (deadline, reply).
        let mut pending: HashMap<u64, (Instant, Reply)> = HashMap::new();
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        let fail_all = |pending: &mut HashMap<u64, (Instant, Reply)>, e: fn() -> ClientError| {
            for (_, (_, reply)) in pending.drain() {
                let _ = reply.send(Err(e()));
            }
        };
        loop {
            tokio::select! {
                cmd = self.cmd_rx.next() => match cmd {
                    None | Some(Cmd::Close) => {
                        let _ = sink.send(Message::Close(None)).await;
                        fail_all(&mut pending, || ClientError::Closed);
                        return End::Closed;
                    }
                    Some(Cmd::Call { id, method, params, timeout, reply }) => {
                        let frame = Frame::Req { id, method: method.to_string(), params };
                        let text = match encode(&frame) {
                            Ok(t) => t,
                            Err(e) => {
                                let _ = reply.send(Err(e.into()));
                                continue;
                            }
                        };
                        if let Err(e) = sink.send(Message::text(text)).await {
                            let _ = reply.send(Err(ClientError::Disconnected));
                            fail_all(&mut pending, || ClientError::Disconnected);
                            return End::Dropped(e.to_string());
                        }
                        let limit = timeout.unwrap_or(self.opts.call_timeout);
                        pending.insert(id, (Instant::now() + limit, reply));
                    }
                },
                msg = stream.next() => {
                    let text = match msg {
                        None => {
                            fail_all(&mut pending, || ClientError::Disconnected);
                            return End::Dropped("the host closed the connection".into());
                        }
                        Some(Err(e)) => {
                            fail_all(&mut pending, || ClientError::Disconnected);
                            return End::Dropped(e.to_string());
                        }
                        Some(Ok(Message::Close(_))) => {
                            fail_all(&mut pending, || ClientError::Disconnected);
                            return End::Dropped("the host closed the connection".into());
                        }
                        Some(Ok(Message::Text(t))) => t,
                        Some(Ok(_)) => continue,
                    };
                    match decode(text.as_str()) {
                        Ok(Frame::Res { id, ok, result, error }) => {
                            if let Some((_, reply)) = pending.remove(&id) {
                                let r = if ok {
                                    Ok(result.unwrap_or(Value::Null))
                                } else {
                                    Err(ClientError::Remote(error.unwrap_or_else(|| {
                                        ProtoError::internal("error response without error")
                                    })))
                                };
                                let _ = reply.send(r);
                            }
                        }
                        Ok(Frame::Evt { seq, at, event }) => self.forward(seq, at, event),
                        Ok(Frame::Req { .. }) => {}
                        Err(e) => tracing::warn!("dropping a frame the client cannot read: {e}"),
                    }
                },
                _ = tick.tick() => {
                    let now = Instant::now();
                    let expired: Vec<u64> = pending
                        .iter()
                        .filter(|(_, (deadline, _))| now > *deadline)
                        .map(|(id, _)| *id)
                        .collect();
                    for id in expired {
                        if let Some((_, reply)) = pending.remove(&id) {
                            let _ = reply.send(Err(ClientError::Timeout));
                        }
                    }
                },
            }
        }
    }
}

fn is_auth_code(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::Unauthorized | ErrorCode::Revoked | ErrorCode::PairRejected
    )
}
