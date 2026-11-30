//! Tab takeover: one controller at a time across every connection.
//!
//! - `tab.takeover_start`: refused with `ErrorCode::InUse` (message `in use on <name>`, data
//!   `{ "device": <name> }`) while another connection holds control. Otherwise the run loop is
//!   told (`AppEvent::TakeoverStarted`, which pauses automation), the screencast starts, and
//!   each `Frame` of that tab goes as an ephemeral `tab.frame` to the controlling connection
//!   only, through its one-frame slot (a slow connection drops frames; never more than one is
//!   queued).
//! - `tab.input`: accepted only from the controller, mapped field for field to
//!   `nv_browser::PageInput` with its modifiers.
//! - `tab.takeover_end`: stops the screencast and tells the run loop (`TakeoverEnded`, which
//!   resumes automation).
//! - The controller's connection dropping releases control (anyone may take it again, from any
//!   device) but keeps automation paused: `TakeoverEnded` is sent only when someone explicitly
//!   hands back.
//!
//! The tab is the one open for the application in the browser (`Browser::tab_for`); an
//! application without an open tab cannot be taken over. Frames and input are never logged.
//!
//! Owner: nv-host.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use futures::StreamExt;
use nv_browser::{BrowserEvent, PageInput, PointerButton, TabId};
use nv_core::AppEvent;
use nv_proto::{
    AppIdParams, Empty, ErrorCode, Event, EventEnvelope, Frame, MouseButton, ProtoError, TabInput,
    TabInputParams, TakeoverInfo,
};
use tokio::task::JoinHandle;

use crate::ctx::{HostCtx, Principal, store_err};
use crate::rpc::Caller;
use crate::server::FrameSlot;

/// The screencast's largest frame (device pixels): at least the tab's size at a 2x display, so
/// the browser never sends a frame smaller than the window draws it (a sharp page).
pub const CAST_WIDTH: u32 = nv_browser::TAB_VIEWPORT.0 * 2;
pub const CAST_HEIGHT: u32 = nv_browser::TAB_VIEWPORT.1 * 2;

struct Controller {
    application_id: String,
    tab: TabId,
    conn_id: u64,
    /// Shown to others as `in use on <name>`.
    holder: String,
    pump: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct State {
    controller: Option<Controller>,
    /// Applications whose automation this service paused and has not resumed.
    paused: HashSet<String>,
}

#[derive(Default)]
pub struct Takeover {
    state: Mutex<State>,
}

fn poisoned() -> ProtoError {
    ProtoError::internal("takeover state poisoned")
}

fn button(b: MouseButton) -> PointerButton {
    match b {
        MouseButton::Left => PointerButton::Left,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::Right => PointerButton::Right,
    }
}

/// `nv_proto::TabInput` to `nv_browser::PageInput`, field for field.
pub fn page_input(i: TabInput) -> PageInput {
    match i {
        TabInput::MouseMove {
            x,
            y,
            shift,
            ctrl,
            alt,
            meta,
        } => PageInput::MouseMove {
            x,
            y,
            shift,
            ctrl,
            alt,
            meta,
        },
        TabInput::MouseDown {
            x,
            y,
            button: b,
            clicks,
            shift,
            ctrl,
            alt,
            meta,
        } => PageInput::MouseDown {
            x,
            y,
            button: button(b),
            clicks,
            shift,
            ctrl,
            alt,
            meta,
        },
        TabInput::MouseUp {
            x,
            y,
            button: b,
            shift,
            ctrl,
            alt,
            meta,
        } => PageInput::MouseUp {
            x,
            y,
            button: button(b),
            shift,
            ctrl,
            alt,
            meta,
        },
        TabInput::Wheel {
            x,
            y,
            dx,
            dy,
            shift,
            ctrl,
            alt,
            meta,
        } => PageInput::Wheel {
            x,
            y,
            dx,
            dy,
            shift,
            ctrl,
            alt,
            meta,
        },
        TabInput::Key {
            key,
            down,
            shift,
            ctrl,
            alt,
            meta,
        } => PageInput::Key {
            key,
            down,
            shift,
            ctrl,
            alt,
            meta,
        },
        TabInput::Text { text } => PageInput::Text { text },
    }
}

/// The DOM `key` value of the Space bar (`Spacebar` in older engines).
fn is_space(key: &str) -> bool {
    matches!(key, " " | "Spacebar")
}

/// The name others see while `who` holds the tab.
fn holder_name(ctx: &HostCtx, who: &Principal) -> String {
    match who {
        Principal::Local | Principal::BareLocal => ctx.host_name.clone(),
        Principal::Device(id) => ctx
            .store()
            .ok()
            .and_then(|s| s.device(id).ok().flatten())
            .map(|d| d.name)
            .unwrap_or_else(|| "another device".into()),
    }
}

fn in_use(holder: &str) -> ProtoError {
    ProtoError::in_use(format!("the tab is in use on {holder}"))
        .with_data(serde_json::json!({ "device": holder }))
}

/// Tell the run loop. Any failure there fails the takeover call (nothing is swallowed).
async fn tell_runloop(
    ctx: &Arc<HostCtx>,
    application_id: &str,
    event: AppEvent,
) -> Result<(), ProtoError> {
    let app = ctx
        .store()?
        .application(application_id)
        .map_err(store_err)?
        .ok_or_else(|| ProtoError::not_found(format!("application {application_id}")))?;
    ctx.services.runloop.apply(ctx, &app, event).await?;
    Ok(())
}

impl Takeover {
    /// Who holds control now: `(application id, connection id)`.
    pub fn controller(&self) -> Option<(String, u64)> {
        self.state.lock().ok().and_then(|s| {
            s.controller
                .as_ref()
                .map(|c| (c.application_id.clone(), c.conn_id))
        })
    }

    /// Automation is paused by a takeover for this application (until a hand back).
    pub fn is_paused(&self, application_id: &str) -> bool {
        self.state
            .lock()
            .map(|s| s.paused.contains(application_id))
            .unwrap_or(false)
    }

    pub async fn start(
        &self,
        ctx: &Arc<HostCtx>,
        caller: &Caller,
        p: AppIdParams,
    ) -> Result<TakeoverInfo, ProtoError> {
        let Some(conn) = caller.conn.clone() else {
            return Err(ProtoError::bad_request(
                "taking over a tab needs a live connection",
            ));
        };
        let app_id = p.application_id;
        let app = ctx
            .store()?
            .application(&app_id)
            .map_err(store_err)?
            .ok_or_else(|| ProtoError::not_found(format!("application {app_id}")))?;
        let tab =
            ctx.deps.browser.tab_for(&app_id).ok_or_else(|| {
                ProtoError::conflict("this application has no open tab to take over")
            })?;
        // The page's size in CSS pixels until the first frame says it (frames carry their own).
        let info = TakeoverInfo {
            application_id: app_id.clone(),
            width: nv_browser::TAB_VIEWPORT.0,
            height: nv_browser::TAB_VIEWPORT.1,
        };
        // Reserve control (or refuse) before anything slow.
        let already_paused = {
            let mut st = self.state.lock().map_err(|_| poisoned())?;
            if let Some(c) = &st.controller {
                if c.conn_id == conn.id && c.application_id == app_id {
                    return Ok(info);
                }
                return Err(in_use(&c.holder));
            }
            st.controller = Some(Controller {
                application_id: app_id.clone(),
                tab: tab.clone(),
                conn_id: conn.id,
                holder: holder_name(ctx, &caller.principal),
                pump: None,
            });
            st.paused.contains(&app_id) || app.taken_over
        };

        if !already_paused {
            if let Err(e) = tell_runloop(ctx, &app_id, AppEvent::TakeoverStarted).await {
                self.release(conn.id);
                return Err(e);
            }
            if let Ok(mut st) = self.state.lock() {
                st.paused.insert(app_id.clone());
            }
        } else if let Ok(mut st) = self.state.lock() {
            st.paused.insert(app_id.clone());
        }

        // Subscribe before the screencast starts so the first frames are not missed.
        let events = ctx.deps.browser.subscribe();
        let pump = tokio::spawn(pump_frames(
            ctx.clone(),
            events,
            tab.clone(),
            app_id.clone(),
            conn.frames.clone(),
        ));
        if let Err(e) = ctx
            .deps
            .browser
            .start_screencast(&tab, CAST_WIDTH, CAST_HEIGHT)
            .await
        {
            pump.abort();
            self.release(conn.id);
            // Nobody has control: give automation back if this call paused it.
            if !already_paused {
                if let Ok(mut st) = self.state.lock() {
                    st.paused.remove(&app_id);
                }
                let _ = tell_runloop(ctx, &app_id, AppEvent::TakeoverEnded).await;
            }
            tracing::warn!("cannot start the screencast: {e}");
            return Err(ProtoError::new(
                ErrorCode::Unavailable,
                "cannot show the tab: the browser did not start the screencast",
            ));
        }
        let still_ours = {
            let mut st = self.state.lock().map_err(|_| poisoned())?;
            match st.controller.as_mut() {
                Some(c) if c.conn_id == conn.id => {
                    c.pump = Some(pump);
                    true
                }
                _ => {
                    pump.abort();
                    false
                }
            }
        };
        if !still_ours {
            // The connection dropped while starting.
            let _ = ctx.deps.browser.stop_screencast(&tab).await;
            return Err(ProtoError::conflict("control was released while starting"));
        }
        tracing::info!(application = %app_id, "takeover started");
        Ok(info)
    }

    /// Drop the controller if it is `conn_id`; returns it.
    fn release(&self, conn_id: u64) -> Option<Controller> {
        let mut st = self.state.lock().ok()?;
        if st.controller.as_ref().is_some_and(|c| c.conn_id == conn_id) {
            let mut c = st.controller.take()?;
            if let Some(p) = c.pump.take() {
                p.abort();
            }
            return Some(c);
        }
        None
    }

    pub async fn input(
        &self,
        ctx: &Arc<HostCtx>,
        caller: &Caller,
        p: TabInputParams,
    ) -> Result<Empty, ProtoError> {
        let conn_id = caller.conn.as_ref().map(|c| c.id);
        let tab = {
            let st = self.state.lock().map_err(|_| poisoned())?;
            match &st.controller {
                Some(c) if Some(c.conn_id) == conn_id && c.application_id == p.application_id => {
                    c.tab.clone()
                }
                Some(c) => return Err(in_use(&c.holder)),
                None => {
                    return Err(ProtoError::new(
                        ErrorCode::Forbidden,
                        "take over the tab before sending input",
                    ));
                }
            }
        };
        // Round 3 (§5.2): before the user's press reaches the page, the wizard driver keeps (or
        // drops) the short takeover step allowance, so the user's own sign-in, registration and
        // Continue presses go through while a sign-in or step-help need is open.
        // A Space counts as a press only while a button, link or other non-text control has
        // focus in the page (the window sends a plain Space as typed text); typed into a text
        // field it is text. On a control it goes to the page as a real Space key press, so the
        // control acts on it (inserted text would not press it).
        let space_on_control = match &p.input {
            TabInput::Text { text } if text == " " => self.focus_is_control(ctx, &tab).await,
            TabInput::Key {
                key,
                down: true,
                ctrl: false,
                alt: false,
                meta: false,
                ..
            } if is_space(key) => self.focus_is_control(ctx, &tab).await,
            _ => false,
        };
        let press = match &p.input {
            TabInput::MouseDown { .. } => true,
            TabInput::Key { key, down, .. } => {
                *down && matches!(key.as_str(), "Enter" | "NumpadEnter")
            }
            _ => false,
        } || space_on_control;
        if press {
            crate::run::wizard::user_step_allowance(ctx, &p.application_id, &tab).await;
        }
        let inputs = match p.input {
            TabInput::Text { text } if text == " " && space_on_control => {
                let space = |down| PageInput::Key {
                    key: " ".into(),
                    down,
                    shift: false,
                    ctrl: false,
                    alt: false,
                    meta: false,
                };
                vec![space(true), space(false)]
            }
            other => vec![page_input(other)],
        };
        for input in inputs {
            ctx.deps.browser.input(&tab, input).await.map_err(|_| {
                ProtoError::new(ErrorCode::Unavailable, "the tab did not take the input")
            })?;
        }
        Ok(Empty {})
    }

    /// Focus in the tab is on a control a Space presses (any failure reads as text).
    async fn focus_is_control(&self, ctx: &Arc<HostCtx>, tab: &TabId) -> bool {
        ctx.deps
            .browser
            .focus_is_control(tab)
            .await
            .unwrap_or(false)
    }

    /// Hand back. The controller hands back its own takeover; after a dropped controller, any
    /// authorized caller may hand back the paused application.
    pub async fn end(
        &self,
        ctx: &Arc<HostCtx>,
        caller: &Caller,
        p: AppIdParams,
    ) -> Result<Empty, ProtoError> {
        let conn_id = caller.conn.as_ref().map(|c| c.id);
        let app_id = p.application_id;
        let stopped = {
            let mut st = self.state.lock().map_err(|_| poisoned())?;
            match &st.controller {
                Some(c) if c.application_id == app_id && Some(c.conn_id) == conn_id => {
                    st.controller.take().map(|mut c| {
                        if let Some(p) = c.pump.take() {
                            p.abort();
                        }
                        c.tab
                    })
                }
                Some(c) => return Err(in_use(&c.holder)),
                None => None,
            }
        };
        if let Some(tab) = stopped
            && let Err(e) = ctx.deps.browser.stop_screencast(&tab).await
        {
            tracing::debug!("stopping the screencast failed: {e}");
        }
        let was_paused = self
            .state
            .lock()
            .map(|mut st| st.paused.remove(&app_id))
            .unwrap_or(false);
        let stored_pause = ctx
            .store()?
            .application(&app_id)
            .map_err(store_err)?
            .is_some_and(|a| a.taken_over);
        if was_paused || stored_pause {
            tell_runloop(ctx, &app_id, AppEvent::TakeoverEnded).await?;
            tracing::info!(application = %app_id, "handed back; automation resumed");
        }
        Ok(Empty {})
    }

    /// A connection closed. If it held control, control is released (anyone may take it
    /// again) and automation STAYS PAUSED until someone hands back.
    pub async fn connection_closed(&self, ctx: &Arc<HostCtx>, conn_id: u64) {
        if let Some(c) = self.release(conn_id) {
            tracing::info!(application = %c.application_id, "controller left; automation stays paused");
            if let Err(e) = ctx.deps.browser.stop_screencast(&c.tab).await {
                tracing::debug!("stopping the screencast failed: {e}");
            }
        }
    }
}

/// Frames of `tab` to the controller's slot, until aborted.
async fn pump_frames(
    ctx: Arc<HostCtx>,
    mut events: futures::channel::mpsc::UnboundedReceiver<BrowserEvent>,
    tab: TabId,
    application_id: String,
    slot: Arc<FrameSlot>,
) {
    while let Some(ev) = events.next().await {
        if let BrowserEvent::Frame {
            tab: t,
            jpeg,
            width,
            height,
            frame_seq,
        } = ev
            && t == tab
        {
            slot.put(Frame::event(EventEnvelope {
                seq: 0,
                at: ctx.now(),
                event: Event::TabFrame {
                    application_id: application_id.clone(),
                    jpeg: nv_proto::Bytes(jpeg),
                    width,
                    height,
                    frame_seq,
                },
            }));
        }
    }
}
