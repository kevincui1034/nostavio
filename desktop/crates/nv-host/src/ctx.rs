//! Shared host state: the store, the event bus, the live connections, the outside world
//! (feed, agent, browser, renderer behind traits) and the services that own each concern.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use nv_agent::Agent;
use nv_browser::Browser;
use nv_core::Timestamp;
use nv_feed::Feed;
use nv_proto::ProtoError;
use nv_render::Renderer;
use nv_store::Store;
use tokio::sync::watch;

use crate::bus::EventBus;
use crate::paths::DataDir;
use crate::services::Services;

/// Who is on the other end of a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Principal {
    /// The window on this PC (local token), through the shell's bridge: the peer process is the
    /// `nostavio` window beside the host (`server::peer`), or the host itself (in-process
    /// clients), and in-process callers (`rpc::dispatch`, the tray).
    Local,
    /// A paired device.
    Device(String),
    /// Round 5 (`nostavio-chat-permissions.md` §5): a connection that holds the local token but
    /// did not come through the shell's bridge (a script, or a chat's Claude session that read
    /// the token). Read-only for [`crate::rpc::BRIDGE_ONLY`] and
    /// [`crate::rpc::BRIDGE_ONLY_EXTRA`]; otherwise as `Local`. Decided at `hello` by
    /// `server::peer`.
    BareLocal,
}

/// How a connection reached the host (round 5): the kind the chat spec's check needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnKind {
    /// The shell's bridge on this PC (the window).
    Bridge,
    /// A paired device.
    Device,
    /// The local token without the bridge.
    BareToken,
}

impl Principal {
    /// On this PC (the local token, through the bridge or not).
    pub fn is_local(&self) -> bool {
        matches!(self, Principal::Local | Principal::BareLocal)
    }

    pub fn conn_kind(&self) -> ConnKind {
        match self {
            Principal::Local => ConnKind::Bridge,
            Principal::Device(_) => ConnKind::Device,
            Principal::BareLocal => ConnKind::BareToken,
        }
    }
}

/// The outside world, behind traits so the host runs on fakes until the real crates land.
#[derive(Clone)]
pub struct Deps {
    pub feed: Arc<dyn Feed>,
    pub agent: Arc<dyn Agent>,
    pub browser: Arc<dyn Browser>,
    pub renderer: Arc<dyn Renderer>,
}

/// One open connection: the device it authenticated as (if any) and its close switch.
type OpenConn = (Option<String>, watch::Sender<bool>);

/// Live connections, so a revoked device's sockets can be closed at once.
#[derive(Default)]
pub struct Connections {
    next: AtomicU64,
    open: Mutex<HashMap<u64, OpenConn>>,
}

impl Connections {
    /// Register a connection; the receiver turns `true` when it must close.
    pub fn register(&self, device_id: Option<String>) -> (u64, watch::Receiver<bool>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = watch::channel(false);
        if let Ok(mut open) = self.open.lock() {
            open.insert(id, (device_id, tx));
        }
        (id, rx)
    }

    /// Record which device a connection authenticated as.
    pub fn set_device(&self, conn: u64, device_id: String) {
        if let Ok(mut open) = self.open.lock()
            && let Some(entry) = open.get_mut(&conn)
        {
            entry.0 = Some(device_id);
        }
    }

    pub fn unregister(&self, conn: u64) {
        if let Ok(mut open) = self.open.lock() {
            open.remove(&conn);
        }
    }

    /// Close every socket of a device (revocation). Returns how many were closed.
    pub fn close_device(&self, device_id: &str) -> usize {
        let Ok(open) = self.open.lock() else { return 0 };
        let mut closed = 0;
        for (d, tx) in open.values() {
            if d.as_deref() == Some(device_id) {
                let _ = tx.send(true);
                closed += 1;
            }
        }
        closed
    }

    pub fn count(&self) -> usize {
        self.open.lock().map(|o| o.len()).unwrap_or(0)
    }
}

pub struct HostCtx {
    pub data: DataDir,
    pub store: Arc<Mutex<Store>>,
    /// Round 3: a read-only connection to the same database (opened after migration), for
    /// reads that must not wait on the main store's lock (`jobs.search` while the sweep
    /// writes). In-memory stores, and a file that cannot be opened read-only, fall back to
    /// `store` itself.
    pub reader: Arc<Mutex<Store>>,
    pub bus: EventBus,
    /// The local window's token (also in `host.json`).
    pub token: String,
    pub host_name: String,
    pub started_at: Timestamp,
    /// Running on the demo workspace.
    pub demo: bool,
    /// Sandbox mode (`--sandbox`): the real pipeline against the local replica forms only.
    pub sandbox: bool,
    /// Every address the server listens on (`HostStatus::listen_addrs`).
    pub listen_addrs: Vec<String>,
    /// The Tailscale-facing listener (`nv_proto::DEFAULT_PORT`), when one is bound.
    pub tailscale_addr: Option<String>,
    pub conns: Connections,
    pub deps: Deps,
    pub services: Services,
}

impl HostCtx {
    pub fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    /// The store, or an `internal` error if a panic poisoned the lock.
    pub fn store(&self) -> Result<MutexGuard<'_, Store>, ProtoError> {
        self.store
            .lock()
            .map_err(|_| ProtoError::internal("store lock poisoned"))
    }

    /// The read-only connection (see [`HostCtx::reader`]). Never holds the main store's lock
    /// unless it is the fallback.
    pub fn reader(&self) -> Result<MutexGuard<'_, Store>, ProtoError> {
        self.reader
            .lock()
            .map_err(|_| ProtoError::internal("reader lock poisoned"))
    }
}

/// The read connection for a store: a read-only connection to its file, else the store itself.
pub fn open_reader(store: &Arc<Mutex<Store>>) -> Arc<Mutex<Store>> {
    let path = store
        .lock()
        .ok()
        .and_then(|s| s.path().map(|p| p.to_path_buf()));
    match path.map(|p| Store::open_read_only(&p)) {
        Some(Ok(r)) => Arc::new(Mutex::new(r)),
        Some(Err(e)) => {
            tracing::warn!("the read-only connection is unavailable ({e}); reads share the store");
            store.clone()
        }
        None => store.clone(),
    }
}

/// Map store errors onto wire errors (never leaks row contents).
pub fn store_err(e: nv_store::StoreError) -> ProtoError {
    match e {
        nv_store::StoreError::NotFound { kind, id } => {
            ProtoError::not_found(format!("{kind} {id}"))
        }
        nv_store::StoreError::Conflict(m) => ProtoError::conflict(m),
        other => {
            tracing::error!("store: {other}");
            ProtoError::internal("store error")
        }
    }
}
