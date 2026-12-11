//! The window's one connection to a host, and what the page is told about it.
//!
//! [`Shell`] owns the bridge runtime, the active host, the live `nv_proto::Client` and a
//! generation counter (bumped on every switch, so a stream or connect from an older switch is
//! ignored). One pump task per connection turns the client's stream into page events:
//!
//! | Stream item | Page event |
//! |---|---|
//! | `State(..)` | `host://conn` with a [`ConnView`] |
//! | `Refetch` | `host://refetch` (reload everything) |
//! | `Event(term.output)` | bytes on that session's `term_attach` channel only |
//! | `Event(tab.frame)` | the newest frame on that application's `takeover_frames` channel only |
//! | any other `Event` | `host://event` with the `EventEnvelope` |
//!
//! ([`route`] decides, with one arm per event; [`page_may_call`] gates `host_call`.)
//!
//! While this PC's host is down, `host.json` is re-read every 1.5 s and a host found there
//! (restarted on a new port) is swapped in without clearing anything. A remote PC that revokes
//! this device is marked revoked, its key deleted, and the window goes back to this PC.
//!
//! The page never receives a token or a key: tokens stay in `host.json` and the client, keys in
//! the system's key store (`keyring`: the Credential Manager on Windows, the login keychain on
//! macOS).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures::StreamExt;
use nv_proto::{Client, ClientError, ConnState, ErrorCode, Event, EventStream, StreamItem};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

use crate::files::Allowed;
use crate::hosts::{self, ActiveHost, SavedHost};
use crate::takeover::Frames;
use crate::term::Terms;
use crate::{bridge, keyring};

/// Page events.
pub const EVT_EVENT: &str = "host://event";
pub const EVT_CONN: &str = "host://conn";
pub const EVT_REFETCH: &str = "host://refetch";

/// Methods the page may not call through `host_call`: the handshake belongs to the client.
/// Every other name in `nv_proto::METHOD_NAMES` passes straight through (there is no
/// allow-list to keep in step; the client refuses names that are not methods).
const HANDSHAKE: &[&str] = &["hello", "prove", "pair.begin", "subscribe"];

/// Whether the page may call `method` through `host_call`.
pub fn page_may_call(method: &str) -> bool {
    !HANDSHAKE.contains(&method)
}

/// Where a host event goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// `host://event` with the whole `EventEnvelope`.
    Page,
    /// Bytes on that session's `term_attach` channel only.
    Terminal,
    /// The newest frame on that application's `takeover_frames` channel only.
    Takeover,
}

/// The route of every host event. No wildcard arm on purpose: a new `nv_proto::Event` variant
/// does not compile here until someone decides where it goes, so none is dropped silently.
pub fn route(event: &Event) -> Route {
    match event {
        Event::TermOutput { .. } => Route::Terminal,
        Event::TabFrame { .. } => Route::Takeover,
        Event::AppUpdated(_)
        | Event::NeedRaised { .. }
        | Event::NeedCleared { .. }
        | Event::RolesUpdated { .. }
        | Event::BankUpdated(_)
        | Event::UsageUpdated(_)
        | Event::TermClosed { .. }
        | Event::DeviceUpdated(_)
        | Event::PairRequested { .. }
        | Event::SysUpdated(_)
        | Event::JobsUpdated { .. }
        | Event::JobsMarked { .. }
        | Event::BoardsUpdated(_)
        | Event::TrackingUpdated(_)
        | Event::PortalNotesUpdated(_)
        | Event::SessionsUpdated(_)
        | Event::CompanyIconReady { .. }
        // Round 5: the chat list, streamed items (at most 30 a second) and permission cards
        // all go to the page.
        | Event::ChatUpdated(_)
        | Event::ChatItems { .. }
        | Event::ChatPermission { .. }
        // Round 5 addendum: the detected agent CLIs (the chat picker).
        | Event::AgentsUpdated(_)
        // Round 6: the confinement check's progress and its end (Settings).
        | Event::CheckProgress { .. }
        | Event::CheckFinished(_)
        // Web view: projects found on GitHub on connect (the import screen takes them).
        | Event::ImportFound { .. } => Route::Page,
    }
}

/// The connection as the page sees it (`host_state().conn`, `host://conn`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ConnView {
    /// `--demo`: no host; the page uses its mock transport.
    Demo,
    Connecting,
    Connected {
        host_name: String,
        demo: bool,
        sandbox: bool,
    },
    Reconnecting {
        attempt: u32,
        error: String,
    },
    Offline {
        error: String,
        /// The host's code when it refused the connection (`revoked`, `unauthorized`...).
        code: Option<ErrorCode>,
    },
}

/// Which host, without secrets.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HostView {
    Local,
    Remote {
        id: String,
        name: String,
        addr: String,
    },
}

/// `host_state`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostState {
    pub conn: ConnView,
    pub host: HostView,
    /// The host runs `--sandbox` (from its welcome).
    pub sandbox: bool,
    /// `--demo`: the page must use its mock transport.
    pub demo: bool,
    /// The remote PC that last revoked this device (`REVOKED BY THAT PC`), until the next switch.
    pub revoked_by: Option<String>,
}

/// A saved PC as `host_list` returns it (no secrets).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostEntry {
    /// The device id this PC gave the window (the id `host_switch` and `host_forget` take).
    pub id: String,
    pub name: String,
    pub addr: String,
    pub revoked: bool,
    /// The window is attached to it now.
    pub active: bool,
}

/// What a rejected command carries to the page: `{ code, message, data? }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl BridgeError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> BridgeError {
        BridgeError {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn offline() -> BridgeError {
        BridgeError::new(ErrorCode::Unavailable, "Not connected to the host")
    }
}

fn pair_cancelled() -> BridgeError {
    BridgeError::new(ErrorCode::PairRejected, "Pairing cancelled on this PC")
}

impl From<ClientError> for BridgeError {
    fn from(e: ClientError) -> Self {
        match e {
            ClientError::Remote(p) | ClientError::Auth(p) => BridgeError {
                code: p.code,
                message: p.message,
                data: p.data,
            },
            ClientError::Timeout => {
                BridgeError::new(ErrorCode::Timeout, "The host did not answer in time")
            }
            ClientError::Disconnected | ClientError::Closed => BridgeError::offline(),
            ClientError::ProtoMismatch { .. } => {
                BridgeError::new(ErrorCode::ProtoMismatch, e.to_string())
            }
            other => BridgeError::new(ErrorCode::Unavailable, other.to_string()),
        }
    }
}

struct Inner {
    host: ActiveHost,
    client: Option<Client>,
    generation: u64,
    conn: ConnView,
    sandbox: bool,
    revoked_by: Option<String>,
    /// The generation a `host.json` search runs for, if any.
    relocating: Option<u64>,
    /// The pairing attempt in flight, and whether a late answer may still switch.
    pairing: PairGate,
}

/// Pairing attempts with another PC. Every attempt and every Cancel bumps `seq`; an attempt
/// that answers after a newer one began, or after Cancel, is dropped and never switched to.
#[derive(Debug, Default)]
struct PairGate {
    seq: u64,
    task: Option<tokio::task::AbortHandle>,
}

impl PairGate {
    /// A new attempt (an older one still waiting is abandoned). Returns its number.
    fn begin(&mut self, task: tokio::task::AbortHandle) -> u64 {
        self.seq += 1;
        if let Some(older) = self.task.replace(task) {
            older.abort();
        }
        self.seq
    }

    /// The attempt answered: may it switch the window?
    fn finish(&mut self, attempt: u64) -> bool {
        let current = self.seq == attempt;
        if current {
            self.task = None;
        }
        current
    }

    /// Cancel: abort the attempt in flight; whatever it answers is dropped.
    fn cancel(&mut self) {
        self.seq += 1;
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// Managed state: one per app.
pub struct Shell {
    pub rt: tokio::runtime::Runtime,
    pub demo: bool,
    pub data_dir: Option<PathBuf>,
    pub app: AppHandle,
    pub terms: Terms,
    pub frames: Frames,
    pub files: Allowed,
    inner: Mutex<Inner>,
}

impl Shell {
    pub fn new(
        app: AppHandle,
        demo: bool,
        data_dir: Option<PathBuf>,
    ) -> std::io::Result<Arc<Shell>> {
        Ok(Arc::new(Shell {
            rt: bridge::runtime()?,
            demo,
            data_dir,
            app,
            terms: Terms::default(),
            frames: Frames::default(),
            files: Allowed::new(),
            inner: Mutex::new(Inner {
                host: ActiveHost::ThisPc,
                client: None,
                generation: 0,
                conn: if demo {
                    ConnView::Demo
                } else {
                    ConnView::Connecting
                },
                sandbox: false,
                revoked_by: None,
                relocating: None,
                pairing: PairGate::default(),
            }),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves plain data behind; keep going with it.
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn client(&self) -> Option<Client> {
        self.lock().client.clone()
    }

    /// The host the window is attached to (this PC, or a paired one).
    pub fn active_host(&self) -> ActiveHost {
        self.lock().host.clone()
    }

    pub fn state(&self) -> HostState {
        let i = self.lock();
        HostState {
            conn: i.conn.clone(),
            host: match &i.host {
                ActiveHost::ThisPc => HostView::Local,
                ActiveHost::Remote {
                    device_id,
                    name,
                    addr,
                } => HostView::Remote {
                    id: device_id.clone(),
                    name: name.clone(),
                    addr: addr.clone(),
                },
            },
            sandbox: i.sandbox,
            demo: self.demo,
            revoked_by: i.revoked_by.clone(),
        }
    }

    pub fn list(&self) -> Vec<HostEntry> {
        let active = self.lock().host.device_id().map(str::to_string);
        hosts::load()
            .into_iter()
            .map(|h| HostEntry {
                active: active.as_deref() == Some(h.device_id.as_str()),
                id: h.device_id,
                name: h.name,
                addr: h.addr,
                revoked: h.revoked,
            })
            .collect()
    }

    fn set_conn(&self, generation: u64, conn: ConnView) {
        {
            let mut i = self.lock();
            if i.generation != generation {
                return;
            }
            if let ConnView::Connected { sandbox, .. } = &conn {
                i.sandbox = *sandbox;
            }
            i.conn = conn.clone();
        }
        let _ = self.app.emit(EVT_CONN, &conn);
    }

    /// Call a host method for the page.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, BridgeError> {
        if !page_may_call(method) {
            return Err(BridgeError::new(
                ErrorCode::Forbidden,
                format!("{method} belongs to the connection"),
            ));
        }
        if self.demo {
            return Err(BridgeError::new(
                ErrorCode::Unavailable,
                "Demo mode: the page answers from its mock",
            ));
        }
        let client = self.client().ok_or_else(BridgeError::offline)?;
        let params = if params.is_null() {
            Value::Object(Default::default())
        } else {
            params
        };
        let result = client.call_value(method, params).await?;
        if method == "bank.rebuild_template" {
            // The page may open the files the host itself names for the preview, only when
            // that host is this PC (a paired PC's paths are on its own disk; a hostile one could
            // name a network share or a program), and only documents of a good shape.
            let this_pc = matches!(self.active_host(), ActiveHost::ThisPc);
            self.files.allow_from_host(&result, this_pc);
        }
        Ok(result)
    }

    // ------------------------------------------------------------ connecting

    /// Begin on `host` (start-up and every switch). Closes the current connection.
    pub fn switch(self: &Arc<Self>, host: ActiveHost) {
        if self.demo {
            return;
        }
        let (generation, old) = {
            let mut i = self.lock();
            i.generation += 1;
            i.host = host.clone();
            i.conn = ConnView::Connecting;
            i.sandbox = false;
            i.relocating = None;
            (i.generation, i.client.take())
        };
        if let Some(c) = old {
            c.close();
        }
        self.terms.detach_all();
        let _ = self.app.emit(EVT_CONN, &ConnView::Connecting);
        self.set_title(&host);
        match host {
            ActiveHost::ThisPc => {
                let shell = self.clone();
                let data_dir = self.data_dir.clone();
                self.rt.spawn(async move {
                    match bridge::connect_local(data_dir).await {
                        Ok((client, events)) => shell.attach(generation, client, events),
                        Err(error) => {
                            shell.set_conn(generation, ConnView::Offline { error, code: None });
                            shell.relocate(generation);
                        }
                    }
                });
            }
            ActiveHost::Remote {
                device_id, addr, ..
            } => match keyring::load(&device_id) {
                Ok(Some(seed)) => {
                    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
                    let (client, events) =
                        bridge::connect_remote(self.rt.handle(), &addr, device_id, key);
                    self.attach(generation, client, events);
                }
                Ok(None) => self.set_conn(
                    generation,
                    ConnView::Offline {
                        error: "No key for that PC; pair again".into(),
                        code: Some(ErrorCode::Unauthorized),
                    },
                ),
                Err(e) => self.set_conn(
                    generation,
                    ConnView::Offline {
                        error: format!("Cannot read the key for that PC: {e}"),
                        code: None,
                    },
                ),
            },
        }
    }

    /// Pump a live connection's stream into page events. Ignored (and closed) if a newer switch
    /// began.
    pub fn attach(self: &Arc<Self>, generation: u64, client: Client, mut events: EventStream) {
        {
            let mut i = self.lock();
            if i.generation != generation {
                drop(i);
                client.close();
                return;
            }
            i.client = Some(client);
        }
        let shell = self.clone();
        self.rt.spawn(async move {
            while let Some(item) = events.next().await {
                if shell.lock().generation != generation {
                    break;
                }
                shell.on_item(generation, item);
            }
        });
    }

    fn on_item(self: &Arc<Self>, generation: u64, item: StreamItem) {
        match item {
            StreamItem::State(ConnState::Connected(w)) => {
                self.set_conn(
                    generation,
                    ConnView::Connected {
                        host_name: w.host_name,
                        demo: w.demo,
                        sandbox: w.sandbox,
                    },
                );
                self.terms.reattach_all(self);
            }
            StreamItem::State(ConnState::Reconnecting { attempt, error }) => {
                self.terms.detach_all();
                self.set_conn(generation, ConnView::Reconnecting { attempt, error });
                self.relocate(generation);
            }
            StreamItem::State(ConnState::Closed { error, code }) => {
                self.terms.detach_all();
                self.set_conn(
                    generation,
                    ConnView::Offline {
                        error: error.unwrap_or_else(|| "Closed".into()),
                        code,
                    },
                );
                if code == Some(ErrorCode::Revoked) {
                    self.revoked(generation);
                } else {
                    self.relocate(generation);
                }
            }
            StreamItem::Refetch => {
                let _ = self.app.emit(EVT_REFETCH, ());
            }
            StreamItem::Event(env) => {
                if route(&env.event) == Route::Page {
                    let _ = self.app.emit(EVT_EVENT, &env);
                    return;
                }
                match env.event {
                    Event::TermOutput {
                        session_id,
                        data,
                        offset,
                    } => self
                        .terms
                        .output(self, &session_id, offset, data.as_slice()),
                    Event::TabFrame {
                        application_id,
                        jpeg,
                        width,
                        height,
                        frame_seq,
                    } => self
                        .frames
                        .push(&application_id, jpeg.0, width, height, frame_seq),
                    // `route` sends nothing else down a channel.
                    _ => {}
                }
            }
        }
    }

    /// While this PC's host is down, look for it in `host.json` and swap it in.
    fn relocate(self: &Arc<Self>, generation: u64) {
        {
            let mut i = self.lock();
            if i.generation != generation || i.host.is_remote() || i.relocating == Some(generation)
            {
                return;
            }
            i.relocating = Some(generation);
        }
        let shell = self.clone();
        let data_dir = self.data_dir.clone();
        self.rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(1500)).await;
                {
                    let i = shell.lock();
                    let down = matches!(
                        i.conn,
                        ConnView::Reconnecting { .. } | ConnView::Offline { .. }
                    );
                    if i.generation != generation || !down {
                        return;
                    }
                }
                if let Some(Ok((client, events))) = bridge::find_local(data_dir.clone()).await {
                    let next = {
                        let mut i = shell.lock();
                        if i.generation != generation {
                            drop(i);
                            client.close();
                            return;
                        }
                        i.generation += 1;
                        i.relocating = None;
                        if let Some(old) = i.client.take() {
                            old.close();
                        }
                        i.generation
                    };
                    tracing::info!("found this PC's host again");
                    shell.attach(next, client, events);
                    return;
                }
            }
        });
    }

    /// The remote PC revoked this device: forget its key, say so, go back to this PC.
    fn revoked(self: &Arc<Self>, generation: u64) {
        let host = {
            let i = self.lock();
            if i.generation != generation {
                return;
            }
            i.host.clone()
        };
        let ActiveHost::Remote {
            device_id, name, ..
        } = host
        else {
            return;
        };
        let mut saved = hosts::load();
        if let Some(h) = saved.iter_mut().find(|h| h.device_id == device_id) {
            h.revoked = true;
        }
        if let Err(e) = hosts::save(&saved) {
            tracing::warn!("cannot save hosts.json: {e}");
        }
        let _ = keyring::delete(&device_id);
        self.switch(ActiveHost::ThisPc);
        self.lock().revoked_by = Some(name);
        let _ = self.app.emit(EVT_CONN, &self.state().conn);
    }

    /// Switch by id: `"local"` or a saved device id.
    pub fn switch_to(self: &Arc<Self>, id: &str) -> Result<(), BridgeError> {
        self.lock().revoked_by = None;
        if id == "local" {
            self.switch(ActiveHost::ThisPc);
            return Ok(());
        }
        let saved = hosts::load()
            .into_iter()
            .find(|h| h.device_id == id)
            .ok_or_else(|| BridgeError::new(ErrorCode::NotFound, "No saved PC with that id"))?;
        if saved.revoked {
            return Err(BridgeError::new(
                ErrorCode::Revoked,
                "That PC revoked this device",
            ));
        }
        self.switch(saved.active());
        Ok(())
    }

    /// Forget a saved PC and its key; back to this PC if it was in use.
    pub fn forget(self: &Arc<Self>, id: &str) -> Result<(), BridgeError> {
        let mut saved = hosts::load();
        saved.retain(|h| h.device_id != id);
        hosts::save(&saved).map_err(|e| BridgeError::new(ErrorCode::Internal, e))?;
        if let Err(e) = keyring::delete(id) {
            tracing::warn!("cannot remove a device key: {e}");
        }
        if self.lock().host.device_id() == Some(id) {
            self.switch(ActiveHost::ThisPc);
        }
        Ok(())
    }

    /// Pair with another PC, save it and switch to it.
    pub async fn pair(self: &Arc<Self>, addr: &str, code: &str) -> Result<HostEntry, BridgeError> {
        let addr =
            hosts::check_addr(addr).map_err(|e| BridgeError::new(ErrorCode::BadRequest, e))?;
        let code = code.trim().to_string();
        if code.is_empty() {
            return Err(BridgeError::new(
                ErrorCode::BadRequest,
                "Type the code shown on that PC",
            ));
        }
        let name = hosts::this_device_name();
        let task = self.rt.spawn(bridge::pair(addr.clone(), code, name));
        let mine = self.lock().pairing.begin(task.abort_handle());
        let joined = task.await;
        let current = self.lock().pairing.finish(mine);
        let paired = match joined {
            Err(e) if e.is_cancelled() => return Err(pair_cancelled()),
            Err(e) => return Err(BridgeError::new(ErrorCode::Internal, e.to_string())),
            Ok(r) => r.map_err(|e| BridgeError::new(ErrorCode::PairRejected, e))?,
        };
        if !current {
            // Cancelled after that PC accepted: forget the key it gave, keep this PC.
            paired.client.close();
            let _ = keyring::delete(&paired.device_id);
            return Err(pair_cancelled());
        }
        let saved = SavedHost {
            device_id: paired.device_id.clone(),
            name: if paired.host_name.trim().is_empty() {
                addr.clone()
            } else {
                paired.host_name.clone()
            },
            addr: addr.clone(),
            revoked: false,
        };
        let mut list = hosts::load();
        list.retain(|h| h.addr != saved.addr);
        list.push(saved.clone());
        if let Err(e) = hosts::save(&list) {
            tracing::warn!("cannot save hosts.json: {e}");
        }
        // Switch, keeping the live connection pairing opened.
        let generation = {
            let mut i = self.lock();
            i.generation += 1;
            i.host = saved.active();
            i.conn = ConnView::Connecting;
            i.revoked_by = None;
            i.relocating = None;
            if let Some(old) = i.client.take() {
                old.close();
            }
            i.generation
        };
        self.terms.detach_all();
        self.set_title(&saved.active());
        // The stream already holds the welcome (`Connected`), so the pump reports it.
        self.attach(generation, paired.client, paired.events);
        Ok(HostEntry {
            id: saved.device_id,
            name: saved.name,
            addr: saved.addr,
            revoked: false,
            active: true,
        })
    }

    /// `Cancel` on `WAITING FOR THAT PC`: abandon the pairing in flight (its socket closes, so
    /// that PC's request goes nowhere), and make sure a late answer never switches the window.
    pub fn cancel_pair(&self) {
        self.lock().pairing.cancel();
    }

    fn set_title(&self, host: &ActiveHost) {
        let title = match host {
            ActiveHost::ThisPc => "Nostavio".to_string(),
            ActiveHost::Remote { name, .. } => format!("Nostavio · {name}"),
        };
        if let Some(w) = self.app.get_webview_window(crate::MAIN) {
            let _ = w.set_title(&title);
        }
    }
}

#[cfg(test)]
mod bridge_coverage {
    //! Everything in the protocol reaches the page: every method through `host_call`, every
    //! event through `host://event` (or its channel), unchanged.

    use super::{HANDSHAKE, Route, page_may_call, route};
    use nv_proto::{Event, EventEnvelope, METHOD_NAMES, timeout_of};
    use serde_json::{Value, json};
    use std::time::Duration;

    /// Round 3's methods (`nostavio-jobs-portals-build.md` §3), by name: a rename or a removal
    /// in nv-proto shows up here.
    const ROUND3_METHODS: &[&str] = &[
        "jobs.search",
        "jobs.points",
        "jobs.get",
        "jobs.mark",
        "jobs.seen",
        "boards.list",
        "boards.resolve",
        "boards.add",
        "boards.remove",
        "companies.icons",
        "companies.set_domain",
        "tracking.list",
        "tracking.set",
        "apps.snapshot",
        "apps.export",
        "portal_notes.list",
        "portal_notes.decide",
        "portal_notes.add",
        "portal_notes.remove",
        "sessions.list",
        "sessions.set_trust",
    ];

    /// Round 4's methods (`nostavio-port-fixes.md` §2.3).
    const ROUND4_METHODS: &[&str] = &[
        "bank.confirm_skills",
        "bank.dismiss_skills",
        "bank.confirm_bullets",
        "bank.remove_bullet",
    ];

    /// Round 5's methods (`nostavio-round5-build.md` §2.5, `nostavio-chat-permissions.md` §7).
    const ROUND5_METHODS: &[&str] = &[
        "import.read",
        "import.read_with_ai",
        "import.review",
        "import.apply",
        "import.find_projects",
        "import.stop_find",
        "import.github",
        "import.draft_bullets",
        "history.list",
        "history.remove",
        "rules.get",
        "rules.set",
        "rules.reset",
        "rules.export",
        "rules.import",
        "ai_use.get",
        "ai_use.set",
        "chat.list",
        "chat.get",
        "chat.new",
        "chat.send",
        "chat.stop",
        "chat.decide",
        "chat.rename",
        "chat.remove",
        "chat.open_terminal",
        "chat.release",
        "agent_perms.get",
        "agent_perms.set",
        // The addendum (`nostavio-chat-permissions.md` §9.4).
        "agents.list",
        "agents.refresh",
        "chat.set_model",
        "chat.set_agent",
    ];

    /// Round 6's method (`nostavio-automation-agents.md`).
    #[test]
    fn round6_methods_pass() {
        for name in [
            "automation.set",
            "automation.check_confinement",
            "automation.cancel_check",
        ] {
            assert!(
                METHOD_NAMES.contains(&name),
                "{name} is missing from nv-proto"
            );
            assert!(page_may_call(name), "{name}");
        }
        for (kind, data) in [
            (
                "automation.check_progress",
                json!({ "agent": "codex", "probe": "command", "index": 5, "count": 13, "passed": null }),
            ),
            (
                "automation.check_finished",
                json!({ "agent": "codex", "outcome": "passed", "recorded": true, "probes": [], "turns": 12, "tokens": 1, "sentence": "", "version": "0.172.0" }),
            ),
        ] {
            let env = envelope(kind, data);
            assert_eq!(route(&env.event), Route::Page, "{kind}");
            assert_eq!(env.event.name(), kind);
        }
    }

    /// Web view's methods (`nostavio-web-view-link.md` §4) pass, and its event reaches the
    /// page. The host decides who may call them (the window on the host PC only).
    #[test]
    fn web_view_methods_pass() {
        for name in [
            "website.link_start",
            "website.link_view",
            "website.link_cancel",
            "website.unlink",
            "import.take_found",
        ] {
            assert!(
                METHOD_NAMES.contains(&name),
                "{name} is missing from nv-proto"
            );
            assert!(page_may_call(name), "{name}");
        }
        let env = envelope("import.found", json!({ "user": "juno-marsh" }));
        assert_eq!(route(&env.event), Route::Page);
        assert_eq!(env.event.name(), "import.found");
    }

    #[test]
    fn round5_methods_pass_and_chat_events_reach_the_page() {
        for name in ROUND5_METHODS {
            assert!(
                METHOD_NAMES.contains(name),
                "{name} is missing from nv-proto"
            );
            assert!(page_may_call(name), "{name}");
        }
        for (kind, data) in [
            ("chat.updated", json!([])),
            ("chat.item", json!({ "chatId": "chat-1", "items": [] })),
            (
                "chat.permission",
                json!({ "chatId": "chat-1", "item": { "id": "i-1", "chatId": "chat-1" } }),
            ),
            (
                "agents.updated",
                json!([{ "kind": "codex", "name": "Codex CLI" }]),
            ),
        ] {
            let env = envelope(kind, data);
            assert_eq!(route(&env.event), Route::Page, "{kind}");
            assert_eq!(env.event.name(), kind);
        }
    }

    #[test]
    fn every_method_but_the_handshake_passes_host_call() {
        for name in METHOD_NAMES {
            assert_eq!(page_may_call(name), !HANDSHAKE.contains(name), "{name}");
        }
        // The deny-list names real methods, and nothing outside it is refused.
        for name in HANDSHAKE {
            assert!(METHOD_NAMES.contains(name), "{name} is not a method");
        }
        for name in ROUND3_METHODS.iter().chain(ROUND4_METHODS) {
            assert!(
                METHOD_NAMES.contains(name),
                "{name} is missing from nv-proto"
            );
            assert!(page_may_call(name), "{name}");
        }
        // The client waits as long as each method allows (the export and a board's first sweep).
        assert!(timeout_of("apps.export").is_some_and(|t| t >= Duration::from_secs(60)));
        assert!(timeout_of("boards.add").is_some_and(|t| t >= Duration::from_secs(60)));
    }

    /// One envelope of `{ type, data }` as the host sends it.
    fn envelope(kind: &str, data: Value) -> EventEnvelope {
        serde_json::from_value(json!({
            "seq": 42,
            "at": "2026-11-20T09:00:00Z",
            "event": { "type": kind, "data": data },
        }))
        .unwrap_or_else(|e| panic!("{kind}: {e}"))
    }

    fn tracking() -> Value {
        json!({
            "applicationId": "app-fernway", "outcome": null, "outcomeAt": null, "history": [],
            "notes": "", "followUp": null, "source": "jobs", "noReplyDismissedAt": null,
            "noReplyAfter": null,
        })
    }

    #[test]
    fn round3_events_reach_the_page_unchanged() {
        let samples = [
            (
                "jobs.updated",
                json!({ "total": 212, "new": 14, "rev": 7, "updatedAt": "2026-11-20T08:00:00Z" }),
            ),
            ("jobs.marked", json!({ "cards": [] })),
            ("boards.updated", json!([])),
            ("tracking.updated", tracking()),
            ("portal_notes.updated", json!([])),
            ("sessions.updated", json!([])),
            (
                "companies.icon_ready",
                json!({ "companyId": "fernway", "etag": "e1f" }),
            ),
        ];
        for (kind, data) in samples {
            let env = envelope(kind, data.clone());
            assert_eq!(env.event.name(), kind);
            assert_eq!(route(&env.event), Route::Page, "{kind}");
            // What `host://event` carries is the envelope as the host sent it.
            let page = serde_json::to_value(&env).unwrap_or_default();
            assert_eq!(page["event"]["type"], kind);
            assert_eq!(page["event"]["data"], data, "{kind}");
            assert_eq!(page["seq"], 42);
        }
    }

    #[test]
    fn only_terminal_output_and_tab_frames_take_a_channel() {
        let out = envelope(
            "term.output",
            json!({ "sessionId": "t1", "data": "aGk=", "offset": 0 }),
        );
        assert_eq!(route(&out.event), Route::Terminal);
        let frame = envelope(
            "tab.frame",
            json!({ "applicationId": "a", "jpeg": "", "width": 1, "height": 1, "frameSeq": 1 }),
        );
        assert_eq!(route(&frame.event), Route::Takeover);
        let closed = envelope("term.closed", json!({ "sessionId": "t1", "exitCode": 0 }));
        assert_eq!(route(&closed.event), Route::Page);
        assert!(matches!(closed.event, Event::TermClosed { .. }));
    }
}

#[cfg(test)]
mod tests {
    use super::PairGate;
    use std::time::Duration;

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
    }

    #[test]
    fn cancel_aborts_the_waiting_attempt_and_drops_its_answer() {
        rt().block_on(async {
            let mut gate = PairGate::default();
            let task = tokio::spawn(tokio::time::sleep(Duration::from_secs(60)));
            let mine = gate.begin(task.abort_handle());
            gate.cancel();
            assert!(task.await.unwrap_err().is_cancelled());
            assert!(!gate.finish(mine), "a cancelled attempt never switches");
        });
    }

    #[test]
    fn an_answer_after_cancel_is_dropped() {
        rt().block_on(async {
            let mut gate = PairGate::default();
            // That PC accepted: the attempt finished just before Cancel reached the gate.
            let task = tokio::spawn(async { 7 });
            let mine = gate.begin(task.abort_handle());
            assert_eq!(task.await.unwrap(), 7);
            gate.cancel();
            assert!(!gate.finish(mine));
        });
    }

    #[test]
    fn the_newest_attempt_wins_and_an_untouched_one_switches() {
        rt().block_on(async {
            let mut gate = PairGate::default();
            let first = tokio::spawn(tokio::time::sleep(Duration::from_secs(60)));
            let a = gate.begin(first.abort_handle());
            let second = tokio::spawn(async {});
            let b = gate.begin(second.abort_handle());
            assert!(first.await.unwrap_err().is_cancelled());
            second.await.unwrap();
            assert!(!gate.finish(a));
            assert!(gate.finish(b));
        });
    }
}
