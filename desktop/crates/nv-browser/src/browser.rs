//! [`ChromeBrowser`]: the real [`Browser`] over one DevTools connection.
//!
//! One event pump reads every event from the connection and handles the parts that must not
//! wait: the submit gate (`Fetch.requestPaused`), child targets (frames, workers and popups are
//! held at start until the gate is on in them), screencast frames and acks, dialogs,
//! navigation, and closed tabs. Commands run in the caller's task.
//!
//! Round 8: every page-script call runs in an isolated world ([`WORLD`], created with
//! `Page.createIsolatedWorld` on the tab's main frame for the document it shows at that call,
//! so it is re-created after every navigation). The page's own scripts cannot replace a global
//! or a DOM method it uses, nor see its state. Before each read, fill, press or upload the
//! tab's top-level URL is read from DevTools (`Page.getFrameTree`) and checked against the
//! tab's [`SitePin`]; the call then runs in the context made for that same document, so a
//! navigation in between makes it fail instead of acting on the next page.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::BoxFuture;
use nv_core::Portal;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::gate::{self, GateRequest, GateVerdict};
use crate::keys;
use crate::{
    Browser, BrowserError, BrowserEvent, Cdp, CdpEvent, Chrome, ChromeBrowser, ChromeLaunch,
    FieldKind, FillReport, FillValue, FormField, FormOutline, PageInput, PageText, PointerButton,
    PreparedFile, Result, SitePin, TabId, off_site,
};

const FORM_JS: &str = include_str!("form.js");
/// The isolated world the page script runs in (one per document, re-created on navigation).
pub const WORLD: &str = "nostavio-forms";
const LOAD_WAIT: Duration = Duration::from_secs(30);
const SCRIPT_WAIT: Duration = Duration::from_secs(15);
/// Time for a page framework to re-render after values are set, before reading them back.
const SETTLE: Duration = Duration::from_millis(300);
/// Screencast frame-rate cap (frames are acked no faster than this).
const MAX_FPS: u64 = 15;
const MAX_CAST_SIDE: u32 = 2560;
/// Screencast JPEG quality: text on a form must stay crisp in the takeover window.
const CAST_QUALITY: u32 = 85;

#[derive(Default)]
struct State {
    tabs: HashMap<TabId, Tab>,
    /// Every session (tab, its frames, workers and popups) to the tab it belongs to.
    sessions: HashMap<String, TabId>,
    apps: HashMap<String, TabId>,
    /// Targets Nostavio is attaching to itself (their `attachedToTarget` is ours to keep).
    attaching: std::collections::HashSet<String>,
    /// Popup sessions opened by our tabs, to their target ids.
    popups: HashMap<String, String>,
    /// Round 8: the pin the host recorded per application ([`Browser::pin_sites`]).
    pins: HashMap<String, SitePin>,
}

struct Tab {
    session: String,
    application_id: String,
    top_url: String,
    /// Round 8: the sites this tab may show while it is read or filled, and the only ones a
    /// held request may spend `allowance` on.
    pin: SitePin,
    /// Gated requests this tab may still let through (0 or 1).
    allowance: u32,
    /// Round 3: the tab's gate policy (`set_gate_policy`).
    policy: gate::GatePolicy,
    /// Round 3: the live step allowance (`allow_step`), if any.
    step: Option<StepAllowance>,
    /// Round 3: a non-empty policy was set or a step allowance armed on this tab. Only then do
    /// held step-save-looking requests raise `StepBlocked` (instead of today's `SubmitBlocked`).
    wizard: bool,
    cast: Option<Cast>,
    buttons: i64,
    modifiers: i64,
    click_count: u8,
}

/// A step allowance: until when, how many more requests, and the site it was armed on.
struct StepAllowance {
    until: Instant,
    left: u32,
    site: String,
}

impl StepAllowance {
    fn live_for(&self, url: &str, now: Instant) -> bool {
        self.left > 0 && now <= self.until && !self.site.is_empty() && site_of_url(url) == self.site
    }
}

/// The site (`gate::site_of`) of a URL's host; empty for a URL without one.
fn site_of_url(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(gate::site_of))
        .unwrap_or_default()
}

struct Cast {
    min_interval: Duration,
    next_ack: Instant,
    seq: u64,
}

pub(crate) struct Inner {
    cdp: Cdp,
    state: Mutex<State>,
    subscribers: Mutex<Vec<mpsc::UnboundedSender<BrowserEvent>>>,
    extra_patterns: Mutex<Vec<String>>,
    /// Loopback-only mode: every request off `127.0.0.1` is failed.
    loopback_only: AtomicBool,
}

/// Aborts the event pump when the browser handle is dropped.
pub(crate) struct PumpGuard(tokio::task::JoinHandle<()>);

impl Drop for PumpGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Inner {
    fn emit(&self, e: BrowserEvent) {
        if let Ok(mut subs) = self.subscribers.lock() {
            subs.retain(|s| s.unbounded_send(e.clone()).is_ok());
        }
    }

    fn with_state<R>(&self, f: impl FnOnce(&mut State) -> R) -> Result<R> {
        let mut s = self
            .state
            .lock()
            .map_err(|_| BrowserError::DevTools("browser state poisoned".into()))?;
        Ok(f(&mut s))
    }

    fn tab_of_session(&self, session: &str) -> Option<TabId> {
        self.state.lock().ok()?.sessions.get(session).cloned()
    }

    fn remove_tab(&self, tab: &TabId) -> bool {
        let removed = self
            .with_state(|s| {
                let t = s.tabs.remove(tab)?;
                s.sessions.retain(|_, v| v != tab);
                if s.apps.get(&t.application_id) == Some(tab) {
                    s.apps.remove(&t.application_id);
                }
                Some(())
            })
            .ok()
            .flatten()
            .is_some();
        if removed {
            self.emit(BrowserEvent::TabClosed { tab: tab.clone() });
        }
        removed
    }

    fn spawn_call(self: &Arc<Self>, method: &'static str, params: Value, session: Option<String>) {
        let cdp = self.cdp.clone();
        tokio::spawn(async move {
            if let Err(e) = cdp.call(method, params, session.as_deref()).await {
                tracing::debug!(method, error = %e, "DevTools call from the pump failed");
            }
        });
    }

    fn handle(self: &Arc<Self>, ev: CdpEvent) {
        match ev.method.as_str() {
            "Fetch.requestPaused" => self.on_paused(&ev),
            "Target.attachedToTarget" => self.on_attached(&ev),
            "Target.detachedFromTarget" => {
                if let Some(sid) = ev.params.get("sessionId").and_then(Value::as_str) {
                    let main = self
                        .with_state(|s| {
                            s.popups.remove(sid);
                            let tab = s.sessions.remove(sid)?;
                            s.tabs.get(&tab).filter(|t| t.session == sid).map(|_| tab)
                        })
                        .ok()
                        .flatten();
                    if let Some(tab) = main {
                        self.remove_tab(&tab);
                    }
                }
            }
            "Target.targetDestroyed" => {
                if let Some(id) = ev.params.get("targetId").and_then(Value::as_str) {
                    self.remove_tab(&TabId(id.to_string()));
                }
            }
            "Page.screencastFrame" => self.on_frame(&ev),
            "Network.responseReceived" => self.on_response(&ev),
            "Page.javascriptDialogOpening" => {
                if let Some(tab) = ev
                    .session_id
                    .as_deref()
                    .and_then(|s| self.tab_of_session(s))
                {
                    let message = ev
                        .params
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    self.emit(BrowserEvent::Dialog { tab, message });
                }
            }
            "Page.frameNavigated" => {
                let frame = &ev.params["frame"];
                if frame.get("parentId").is_some() {
                    return;
                }
                let url = frame
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let tab = ev.session_id.as_deref().and_then(|sid| {
                    self.with_state(|s| {
                        let tab = s.sessions.get(sid)?.clone();
                        let t = s.tabs.get_mut(&tab).filter(|t| t.session == sid)?;
                        t.top_url = url.clone();
                        // A step allowance never follows the tab to another site.
                        if t.step.as_ref().is_some_and(|a| a.site != site_of_url(&url)) {
                            t.step = None;
                        }
                        Some(tab)
                    })
                    .ok()
                    .flatten()
                });
                if let Some(tab) = tab {
                    self.emit(BrowserEvent::Navigated { tab, url });
                }
            }
            "Page.navigatedWithinDocument" => {
                let (Some(sid), Some(frame), Some(url)) = (
                    ev.session_id.as_deref(),
                    ev.params.get("frameId").and_then(Value::as_str),
                    ev.params.get("url").and_then(Value::as_str),
                ) else {
                    return;
                };
                let tab = self
                    .with_state(|s| {
                        let tab = s.sessions.get(sid)?.clone();
                        let t = s.tabs.get_mut(&tab).filter(|t| t.session == sid)?;
                        (tab.0 == frame).then(|| {
                            t.top_url = url.to_string();
                            tab
                        })
                    })
                    .ok()
                    .flatten();
                if let Some(tab) = tab {
                    self.emit(BrowserEvent::Navigated {
                        tab,
                        url: url.to_string(),
                    });
                }
            }
            _ => {}
        }
    }

    fn on_paused(self: &Arc<Self>, ev: &CdpEvent) {
        let p = &ev.params;
        let Some(request_id) = p.get("requestId").and_then(Value::as_str) else {
            return;
        };
        let session = ev.session_id.clone();
        let req = &p["request"];
        let url = req.get("url").and_then(Value::as_str).unwrap_or("");
        let method = req.get("method").and_then(Value::as_str).unwrap_or("GET");
        let resource_type = p
            .get("resourceType")
            .and_then(Value::as_str)
            .unwrap_or("Other");
        if self.loopback_only.load(Ordering::SeqCst) && !crate::loopback_url(url) {
            // Before the gate: nothing leaves this PC, GET or not, allowance or not.
            tracing::warn!(
                resource_type,
                "loopback-only: refused a request off this PC"
            );
            let reason = if resource_type.eq_ignore_ascii_case("Document") {
                "Aborted"
            } else {
                "BlockedByClient"
            };
            self.spawn_call(
                "Fetch.failRequest",
                json!({ "requestId": request_id, "errorReason": reason }),
                session,
            );
            return;
        }
        let content_type = req.get("headers").and_then(Value::as_object).and_then(|h| {
            h.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                .and_then(|(_, v)| v.as_str())
        });
        let extra = self
            .extra_patterns
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();

        // Read the body only when it can matter (a non-GET request); never logged.
        let reads = !matches!(
            method.to_ascii_uppercase().as_str(),
            "GET" | "HEAD" | "OPTIONS"
        );
        let body = if reads {
            gate::body_of(req, content_type)
        } else {
            gate::PausedBody::None
        };

        enum Decision {
            Continue,
            /// A step save: passes, reported by method and path shape only.
            Step(TabId),
            /// Held; `true` when it is a step-save-looking request on a wizard tab
            /// (`StepBlocked`), `false` for a submit or a tab not in a wizard (`SubmitBlocked`).
            Block(Option<TabId>, bool),
            Allow(TabId),
        }
        let now = Instant::now();
        let decision = self
            .with_state(|s| {
                let tab = session
                    .as_deref()
                    .and_then(|sid| s.sessions.get(sid))
                    .cloned();
                let none = gate::GatePolicy::default();
                let (top, policy) = tab
                    .as_ref()
                    .and_then(|t| s.tabs.get(t))
                    .map(|t| (t.top_url.clone(), t.policy.clone()))
                    .unwrap_or_else(|| (String::new(), none));
                let request = GateRequest {
                    url,
                    method,
                    resource_type,
                    content_type,
                    top_url: &top,
                };
                // The verdict without any step allowance; a live one only turns today's
                // heuristics into a step save (the spec's rule 3), never a submit.
                let verdict = gate::classify_paused(&request, &body, &extra, &policy, false);
                let entry = tab.clone().and_then(|t| s.tabs.get_mut(&t).map(|x| (t, x)));
                match (verdict, entry) {
                    (GateVerdict::Pass, _) => Decision::Continue,
                    (GateVerdict::StepSave, Some((t, _))) => Decision::Step(t),
                    (GateVerdict::StepSave, None) => Decision::Continue,
                    (GateVerdict::Gate(reason), Some((t, x))) => {
                        let live = gate::is_heuristic(reason)
                            && x.step.as_ref().is_some_and(|a| {
                                a.live_for(url, now) && site_of_url(&top) == a.site
                            });
                        if live {
                            if let Some(a) = x.step.as_mut() {
                                a.left = a.left.saturating_sub(1);
                            }
                            return Decision::Step(t);
                        }
                        tracing::info!(?reason, resource_type, "submit gate holding a request");
                        if x.allowance > 0 && gate::allowance_applies(&x.pin, url) {
                            x.allowance -= 1;
                            Decision::Allow(t)
                        } else {
                            if x.allowance > 0 {
                                // Round 8 (B4b): another site's request never spends it.
                                tracing::warn!(
                                    resource_type,
                                    "a held request to another site; the submit allowance waits for the site's own"
                                );
                            }
                            let step = gate::is_heuristic(reason) && x.wizard;
                            Decision::Block(Some(t), step)
                        }
                    }
                    (GateVerdict::Gate(reason), None) => {
                        tracing::info!(?reason, resource_type, "submit gate holding a request");
                        Decision::Block(None, false)
                    }
                }
            })
            // Fail closed if the state is unusable.
            .unwrap_or(Decision::Block(None, false));

        let id = json!(request_id);
        match decision {
            Decision::Continue => {
                self.spawn_call("Fetch.continueRequest", json!({ "requestId": id }), session)
            }
            Decision::Step(tab) => {
                self.spawn_call("Fetch.continueRequest", json!({ "requestId": id }), session);
                self.emit(BrowserEvent::StepPassed {
                    tab,
                    method: method.to_ascii_uppercase(),
                    path_shape: gate::path_shape(url),
                });
            }
            Decision::Allow(tab) => {
                self.spawn_call("Fetch.continueRequest", json!({ "requestId": id }), session);
                self.emit(BrowserEvent::SubmitAllowed {
                    tab,
                    url: url.to_string(),
                });
            }
            Decision::Block(tab, step) => {
                // A navigation failed with BlockedByClient commits Chrome's error page and the
                // filled form is lost; Aborted cancels the navigation and leaves the page as it
                // was. Subresource requests (fetch, XHR, beacons) get BlockedByClient.
                let reason = if resource_type.eq_ignore_ascii_case("Document") {
                    "Aborted"
                } else {
                    "BlockedByClient"
                };
                self.spawn_call(
                    "Fetch.failRequest",
                    json!({ "requestId": id, "errorReason": reason }),
                    session.clone(),
                );
                if reason == "Aborted" {
                    self.close_empty_popup(session.as_deref());
                }
                if let Some(tab) = tab {
                    self.emit(if step {
                        BrowserEvent::StepBlocked {
                            tab,
                            url: url.to_string(),
                        }
                    } else {
                        BrowserEvent::SubmitBlocked {
                            tab,
                            url: url.to_string(),
                        }
                    });
                }
            }
        }
    }

    /// `AuthFailed` for a 401 or 403 on a same-site XHR or fetch (the session may be stale).
    fn on_response(self: &Arc<Self>, ev: &CdpEvent) {
        let p = &ev.params;
        let kind = p.get("type").and_then(Value::as_str).unwrap_or("");
        if !(kind.eq_ignore_ascii_case("XHR") || kind.eq_ignore_ascii_case("Fetch")) {
            return;
        }
        let status = p
            .pointer("/response/status")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as u16;
        if status != 401 && status != 403 {
            return;
        }
        let url = p
            .pointer("/response/url")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(sid) = ev.session_id.as_deref() else {
            return;
        };
        let tab = self
            .with_state(|s| {
                let tab = s.sessions.get(sid)?.clone();
                let top = s.tabs.get(&tab)?.top_url.clone();
                let site = site_of_url(url);
                (!site.is_empty() && site == site_of_url(&top)).then_some(tab)
            })
            .ok()
            .flatten();
        if let Some(tab) = tab {
            self.emit(BrowserEvent::AuthFailed { tab, status });
        }
    }

    /// A popup whose first navigation (a form post into a new window) was blocked is an empty
    /// window left in front of the tab; close it so the tab is in front again. A popup that has
    /// loaded a page of its own is left alone.
    fn close_empty_popup(self: &Arc<Self>, session: Option<&str>) {
        let Some(target) = session.and_then(|sid| {
            self.with_state(|s| s.popups.get(sid).cloned())
                .ok()
                .flatten()
        }) else {
            return;
        };
        let cdp = self.cdp.clone();
        tokio::spawn(async move {
            let Ok(info) = cdp
                .call("Target.getTargetInfo", json!({ "targetId": target }), None)
                .await
            else {
                return;
            };
            let url = info
                .pointer("/targetInfo/url")
                .and_then(Value::as_str)
                .unwrap_or("");
            if url.is_empty() || url == "about:blank" {
                let _ = cdp
                    .call("Target.closeTarget", json!({ "targetId": target }), None)
                    .await;
            }
        });
    }

    fn on_attached(self: &Arc<Self>, ev: &CdpEvent) {
        let p = &ev.params;
        let Some(child) = p
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return;
        };
        let waiting = p
            .get("waitingForDebugger")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let info = &p["targetInfo"];
        let opener = info.get("openerId").and_then(Value::as_str);
        let target = info.get("targetId").and_then(Value::as_str).unwrap_or("");
        // Our own `attachToTarget` also announces itself here; it is never held at start. (The
        // auto-attached session for our new tab is held, and is resumed and dropped below.)
        if ev.session_id.is_none() && !waiting {
            let ours = self
                .with_state(|s| {
                    s.attaching.contains(target)
                        || s.tabs
                            .get(&TabId(target.to_string()))
                            .is_some_and(|t| t.session == child)
                })
                .unwrap_or(false);
            if ours {
                return;
            }
        }
        // A child of one of our tabs: a frame or worker (attached on the tab's session), or a
        // popup the tab opened (attached at browser level, with the tab as opener).
        let owner = match ev.session_id.as_deref() {
            Some(parent) => self.tab_of_session(parent),
            None => opener.and_then(|o| {
                self.with_state(|s| {
                    let t = TabId(o.to_string());
                    s.tabs.contains_key(&t).then_some(t)
                })
                .ok()
                .flatten()
            }),
        };
        match owner {
            Some(tab) => {
                let popup = ev.session_id.is_none();
                let _ = self.with_state(|s| {
                    s.sessions.insert(child.clone(), tab);
                    if popup {
                        s.popups.insert(child.clone(), target.to_string());
                    }
                });
                let inner = self.clone();
                tokio::spawn(async move {
                    inner.arm_session(&child, waiting).await;
                    if waiting {
                        let _ = inner
                            .cdp
                            .call("Runtime.runIfWaitingForDebugger", json!({}), Some(&child))
                            .await;
                    }
                });
            }
            None if ev.session_id.is_none() => {
                // Not ours (our own new tab before it is registered, or a tab the user opened):
                // let it run and step away.
                let cdp = self.cdp.clone();
                tokio::spawn(async move {
                    if waiting {
                        let _ = cdp
                            .call("Runtime.runIfWaitingForDebugger", json!({}), Some(&child))
                            .await;
                    }
                    let _ = cdp
                        .call(
                            "Target.detachFromTarget",
                            json!({ "sessionId": child }),
                            None,
                        )
                        .await;
                });
            }
            None => {
                if waiting {
                    self.spawn_call("Runtime.runIfWaitingForDebugger", json!({}), Some(child));
                }
            }
        }
    }

    /// Turn the gate on in a session and hold its own children the same way. `Fetch.enable`
    /// and auto-attach are handled in the browser process and answer even while the target is
    /// held at start; the service-worker bypass needs the renderer, so for a held target it is
    /// sent without waiting (it lands when the target resumes).
    async fn arm_session(self: &Arc<Self>, session: &str, held: bool) {
        // Loopback-only mode pauses every request (scripts, images and fonts too) so each one
        // can be checked against `127.0.0.1`.
        let patterns: Vec<Value> = if self.loopback_only.load(Ordering::SeqCst) {
            vec![json!({ "urlPattern": "*", "requestStage": "Request" })]
        } else {
            gate::FETCH_RESOURCE_TYPES
                .iter()
                .map(|t| json!({ "urlPattern": "*", "resourceType": t, "requestStage": "Request" }))
                .collect()
        };
        if let Err(e) = self
            .cdp
            .call(
                "Fetch.enable",
                json!({ "patterns": patterns }),
                Some(session),
            )
            .await
        {
            tracing::debug!(error = %e, "Fetch.enable not available on a child session");
        }
        let _ = self
            .cdp
            .call(
                "Target.setAutoAttach",
                json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
                Some(session),
            )
            .await;
        let bypass = json!({ "bypass": true });
        if held {
            self.spawn_call(
                "Network.setBypassServiceWorker",
                bypass,
                Some(session.to_string()),
            );
        } else {
            let _ = self
                .cdp
                .call("Network.setBypassServiceWorker", bypass, Some(session))
                .await;
        }
    }

    fn on_frame(self: &Arc<Self>, ev: &CdpEvent) {
        let Some(sid) = ev.session_id.clone() else {
            return;
        };
        let p = &ev.params;
        let Some(cast_session) = p.get("sessionId").and_then(Value::as_i64) else {
            return;
        };
        let now = Instant::now();
        let info = self
            .with_state(|s| {
                let tab = s.sessions.get(&sid)?.clone();
                let t = s.tabs.get_mut(&tab)?;
                let c = t.cast.as_mut()?;
                c.seq += 1;
                let ack_at = c.next_ack.max(now);
                c.next_ack = ack_at + c.min_interval;
                Some((tab, c.seq, ack_at))
            })
            .ok()
            .flatten();
        let ack = json!({ "sessionId": cast_session });
        let Some((tab, seq, ack_at)) = info else {
            // Screencast stopped or tab gone: ack anyway so Chrome is not left waiting.
            self.spawn_call("Page.screencastFrameAck", ack, Some(sid));
            return;
        };
        let jpeg = p
            .get("data")
            .and_then(Value::as_str)
            .and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok())
            .unwrap_or_default();
        let meta = &p["metadata"];
        let dim = |k: &str| meta.get(k).and_then(Value::as_f64).unwrap_or(0.0).round() as u32;
        self.emit(BrowserEvent::Frame {
            tab,
            jpeg,
            width: dim("deviceWidth"),
            height: dim("deviceHeight"),
            frame_seq: seq,
        });
        let cdp = self.cdp.clone();
        tokio::spawn(async move {
            tokio::time::sleep_until(ack_at.into()).await;
            let _ = cdp.call("Page.screencastFrameAck", ack, Some(&sid)).await;
        });
    }
}

async fn pump(inner: Arc<Inner>, mut events: mpsc::UnboundedReceiver<CdpEvent>) {
    while let Some(ev) = events.next().await {
        inner.handle(ev);
    }
    let tabs: Vec<TabId> = inner
        .with_state(|s| s.tabs.keys().cloned().collect())
        .unwrap_or_default();
    for t in tabs {
        inner.remove_tab(&t);
    }
}

/// A field as the page script reports it, with what `fill_known` needs to match by name.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageField {
    field_ref: String,
    label: String,
    name: String,
    kind: FieldKind,
    required: bool,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    value: String,
    #[serde(default)]
    id: String,
    /// Names this field answers to (`name`, `id`, and for Greenhouse the API names behind
    /// `job_application[...]` and `answers_attributes`).
    #[serde(default)]
    keys: Vec<String>,
    /// Raw values behind `value` (option values for selects, radios, checkboxes).
    #[serde(default)]
    raw: Vec<String>,
    /// Round 8: a different label only assistive tech hears (`form.js`).
    #[serde(default)]
    label_differs: bool,
}

impl PageField {
    fn public(&self) -> FormField {
        FormField {
            field_ref: self.field_ref.clone(),
            label: self.label.clone(),
            name: self.name.clone(),
            kind: self.kind,
            required: self.required,
            options: self.options.clone(),
            value: self.value.clone(),
            label_differs: self.label_differs,
        }
    }
}

#[derive(Debug, Deserialize)]
struct PageOutline {
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    fields: Vec<PageField>,
}

/// Bounds on what `read_step` carries (the page script applies them too).
const STEP_TEXT_MAX: usize = 200;
const STEP_LIST_MAX: usize = 40;
const STEP_FIELDS_MAX: usize = 200;
const STEP_CONTROLS_MAX: usize = 80;
const STEP_OPTIONS_MAX: usize = 300;

/// A step as the page script reports it (`form.js` op `step`).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PageStep {
    url: String,
    title: String,
    headings: Vec<String>,
    progress: Option<(u8, u8)>,
    fields: Vec<PageStepField>,
    controls: Vec<PageControl>,
    repeaters: Vec<PageRepeater>,
    errors: Vec<String>,
    busy: bool,
    has_password: bool,
    captcha: bool,
    banners: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PageStepField {
    field_ref: String,
    label: String,
    name: String,
    kind: String,
    required: bool,
    options: Vec<String>,
    value: String,
    group: String,
    repeater: Option<String>,
    row: Option<u16>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PageControl {
    field_ref: String,
    label: String,
    enabled: bool,
    in_form: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PageRepeater {
    id: String,
    heading: String,
    kind: String,
    rows: u16,
    add_ref: Option<String>,
    delete_refs: Vec<String>,
}

fn step_field_kind(k: &str) -> nv_core::wizard::StepFieldKind {
    use nv_core::wizard::StepFieldKind as K;
    match k {
        "text" => K::Text,
        "textarea" => K::Textarea,
        "select" => K::Select,
        "combobox" => K::Combobox,
        "checkbox" => K::Checkbox,
        "radio" => K::Radio,
        "date" => K::Date,
        "file" => K::File,
        "password" => K::Password,
        _ => K::Other,
    }
}

fn repeater_kind(k: &str) -> nv_core::wizard::RepeaterKind {
    use nv_core::wizard::RepeaterKind as K;
    match k {
        "experience" => K::Experience,
        "education" => K::Education,
        "language" => K::Language,
        "website" => K::Website,
        _ => K::Other,
    }
}

fn texts(v: Vec<String>, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in v {
        let t = crate::cut(&t, STEP_TEXT_MAX);
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
        if out.len() >= max {
            break;
        }
    }
    out
}

impl PageStep {
    fn outline(self) -> nv_core::wizard::StepOutline {
        use nv_core::wizard::{Repeater, StepControl, StepField, StepOutline};
        let has_password = self.has_password || self.fields.iter().any(|f| f.kind == "password");
        StepOutline {
            url: self.url,
            title: crate::cut(&self.title, STEP_TEXT_MAX),
            headings: texts(self.headings, STEP_LIST_MAX),
            progress: self.progress.filter(|(n, of)| *n >= 1 && n <= of),
            fields: self
                .fields
                .into_iter()
                .take(STEP_FIELDS_MAX)
                .map(|f| StepField {
                    field_ref: f.field_ref,
                    label: crate::cut(&f.label, STEP_TEXT_MAX),
                    name: f.name,
                    kind: step_field_kind(&f.kind),
                    required: f.required,
                    options: f.options.into_iter().take(STEP_OPTIONS_MAX).collect(),
                    value: f.value,
                    group: crate::cut(&f.group, STEP_TEXT_MAX),
                    repeater: f.repeater,
                    row: f.row,
                })
                .collect(),
            controls: self
                .controls
                .into_iter()
                .take(STEP_CONTROLS_MAX)
                .map(|c| StepControl {
                    field_ref: c.field_ref,
                    label: crate::cut(&c.label, STEP_TEXT_MAX),
                    enabled: c.enabled,
                    in_form: c.in_form,
                })
                .collect(),
            repeaters: self
                .repeaters
                .into_iter()
                .take(STEP_LIST_MAX)
                .map(|r| Repeater {
                    id: r.id,
                    heading: crate::cut(&r.heading, STEP_TEXT_MAX),
                    kind: repeater_kind(&r.kind),
                    rows: r.rows,
                    add_ref: r.add_ref,
                    delete_refs: r.delete_refs,
                })
                .collect(),
            errors: texts(self.errors, STEP_LIST_MAX),
            busy: self.busy,
            has_password,
            captcha: self.captcha,
            banners: texts(self.banners, STEP_LIST_MAX * 2),
        }
    }
}

fn truthy(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "true" | "yes" | "y" | "1" | "on" | "checked" | "x"
    )
}

fn split_multi(v: &str) -> Vec<String> {
    v.split('|')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn base_name(v: &str) -> String {
    Path::new(v)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| v.to_string())
}

/// Does the value on the page match what was asked for?
fn value_matches(f: &PageField, wanted: &str) -> bool {
    let eq = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    match f.kind {
        FieldKind::Text | FieldKind::Textarea | FieldKind::Other => {
            f.value.replace("\r\n", "\n") == wanted.replace("\r\n", "\n")
        }
        FieldKind::Select | FieldKind::Radio => {
            let want = split_multi(wanted);
            let have = split_multi(&f.value);
            let raw: Vec<String> = f.raw.iter().map(|r| r.trim().to_lowercase()).collect();
            if want.len() <= 1 {
                eq(&f.value, wanted) || f.raw.iter().any(|r| eq(r, wanted))
            } else {
                want.len() == have.len() && want.iter().all(|w| have.contains(w) || raw.contains(w))
            }
        }
        FieldKind::Checkbox => {
            if f.options.is_empty() {
                let want = truthy(wanted) || (eq(wanted, &f.label) && !wanted.trim().is_empty());
                want == (f.value == "true")
            } else {
                let want = split_multi(wanted);
                let have = split_multi(&f.value);
                let raw: Vec<String> = f.raw.iter().map(|r| r.trim().to_lowercase()).collect();
                want.len() == have.len() && want.iter().all(|w| have.contains(w) || raw.contains(w))
            }
        }
        FieldKind::File => {
            let want = base_name(wanted);
            f.value.split(" | ").any(|n| n == want)
        }
    }
}

fn find_by_name<'a>(fields: &'a [PageField], portal: Portal, name: &str) -> Option<&'a PageField> {
    let inputs = || fields.iter().filter(|f| f.kind != FieldKind::Other);
    inputs()
        .find(|f| f.name == name)
        .or_else(|| inputs().find(|f| !f.id.is_empty() && f.id == name))
        .or_else(|| {
            // Greenhouse forms name their inputs `job_application[...]`; its API names them
            // `first_name`, `question_<id>`, ...
            (portal == Portal::Greenhouse || portal == Portal::Other)
                .then(|| inputs().find(|f| f.keys.iter().any(|k| k == name)))
                .flatten()
        })
        .or_else(|| inputs().find(|f| f.name.trim_end_matches("[]") == name))
}

fn script_error(v: &Value) -> Option<&str> {
    v.get("error").and_then(Value::as_str)
}

/// The page as text for `page_text`: URL, title, headings and confirmation-looking blocks,
/// the start of the body text, and a visible CAPTCHA frame. Never field values.
const PAGE_TEXT_JS: &str = r#"(() => {
  const seen = (el) => { const r = el.getBoundingClientRect(); const s = getComputedStyle(el);
    return r.width > 30 && r.height > 30 && s.visibility !== 'hidden' && s.display !== 'none'; };
  // Live regions first (an in-page form says "Application submitted" there), then headings.
  const pick = (sel) => Array.from(document.querySelectorAll(sel))
    .map((h) => (h.innerText || '').trim()).filter((t) => t);
  const hs = pick('[role=status],[role=alert],[aria-live]')
    .concat(pick('h1,h2,h3,[role=heading],.confirmation,.thank-you,#application_confirmation'))
    .filter((t, i, a) => a.indexOf(t) === i).slice(0, 6);
  const body = document.body ? document.body.innerText.slice(0, 1500) : '';
  const captcha = Array.from(document.querySelectorAll('iframe')).some((f) => {
    const s = ((f.getAttribute('src') || '') + ' ' + (f.getAttribute('title') || '')).toLowerCase();
    const known = s.includes('recaptcha') || s.includes('hcaptcha') || s.includes('turnstile') || s.includes('challenge');
    return known && !s.includes('size=invisible') && seen(f);
  });
  return { url: location.href, title: document.title, headings: hs, text: body, captcha: captcha };
})()"#;

impl ChromeBrowser {
    pub async fn start(launch: ChromeLaunch) -> Result<ChromeBrowser> {
        Self::start_with_args(launch, &[]).await
    }

    /// [`ChromeBrowser::start`] with extra Chrome flags (see [`Chrome::launch_with_args`]),
    /// e.g. [`crate::LOOPBACK_ONLY_ARGS`].
    pub async fn start_with_args(launch: ChromeLaunch, extra: &[String]) -> Result<ChromeBrowser> {
        let chrome = Chrome::launch_with_args(&launch, extra).await?;
        match Self::connect(&chrome.browser_ws).await {
            Ok((inner, pump)) => Ok(ChromeBrowser {
                chrome,
                inner,
                _pump: pump,
            }),
            Err(e) => {
                let _ = chrome.shutdown().await;
                Err(e)
            }
        }
    }

    /// Drive an already launched (or attached) [`Chrome`].
    pub async fn from_chrome(chrome: Chrome) -> Result<ChromeBrowser> {
        let (inner, pump) = Self::connect(&chrome.browser_ws).await?;
        Ok(ChromeBrowser {
            chrome,
            inner,
            _pump: pump,
        })
    }

    async fn connect(browser_ws: &str) -> Result<(Arc<Inner>, PumpGuard)> {
        let cdp = Cdp::connect(browser_ws).await?;
        let events = cdp.events();
        let inner = Arc::new(Inner {
            cdp: cdp.clone(),
            state: Mutex::new(State::default()),
            subscribers: Mutex::new(Vec::new()),
            extra_patterns: Mutex::new(Vec::new()),
            loopback_only: AtomicBool::new(false),
        });
        let pump = PumpGuard(tokio::spawn(pump(inner.clone(), events)));
        cdp.call(
            "Target.setDiscoverTargets",
            json!({ "discover": true }),
            None,
        )
        .await?;
        // Every new page is held at start, so a popup one of our tabs opens has the gate on
        // before its first request.
        cdp.call(
            "Target.setAutoAttach",
            json!({
                "autoAttach": true,
                "waitForDebuggerOnStart": true,
                "flatten": true,
                "filter": [{ "type": "page" }]
            }),
            None,
        )
        .await?;
        Ok((inner, pump))
    }

    /// Close every tab and the browser, then make sure no browser process is left.
    pub async fn shutdown(self) -> Result<()> {
        let ChromeBrowser {
            chrome,
            inner,
            _pump,
        } = self;
        let _ = inner
            .cdp
            .call_timeout("Browser.close", json!({}), None, Duration::from_secs(5))
            .await;
        inner.cdp.close();
        drop(_pump);
        chrome.shutdown().await
    }

    /// Add submit endpoint patterns (same syntax as [`crate::submit_patterns`]) on top of the
    /// built-in Greenhouse and Lever ones, for every tab. Patterns only ever add blocking.
    pub fn add_submit_patterns(&self, patterns: &[&str]) {
        if let Ok(mut p) = self.inner.extra_patterns.lock() {
            p.extend(patterns.iter().map(|s| s.to_string()));
        }
    }

    /// Loopback-only mode (the host's sandbox): `open` and `navigate` refuse any URL but
    /// `127.0.0.1` ([`crate::loopback_url`]), and every request a tab, frame, worker or popup
    /// makes off `127.0.0.1` is failed before the submit gate sees it. Turn it on before the
    /// first tab is opened (tabs armed earlier pause only the gate's resource types). Launch
    /// with [`crate::LOOPBACK_ONLY_ARGS`] as well, so Chrome's own services stay off the
    /// network.
    pub fn set_loopback_only(&self, on: bool) {
        self.inner.loopback_only.store(on, Ordering::SeqCst);
    }

    pub fn loopback_only(&self) -> bool {
        self.inner.loopback_only.load(Ordering::SeqCst)
    }

    fn check_target(&self, url: &str) -> Result<()> {
        check_url(url)?;
        if self.loopback_only() && !crate::loopback_url(url) {
            return Err(BrowserError::DevTools(
                "loopback-only: refusing to open a page off this PC".into(),
            ));
        }
        Ok(())
    }

    /// Accept or dismiss the JavaScript dialog open in a tab (a [`BrowserEvent::Dialog`]).
    pub async fn handle_dialog(
        &self,
        tab: &TabId,
        accept: bool,
        prompt_text: Option<&str>,
    ) -> Result<()> {
        let session = self.session(tab)?;
        let mut params = json!({ "accept": accept });
        if let Some(t) = prompt_text {
            params["promptText"] = json!(t);
        }
        self.inner
            .cdp
            .call("Page.handleJavaScriptDialog", params, Some(&session))
            .await
            .map(|_| ())
    }

    /// Evaluate an expression in the tab's page and return its value (JSON). For the host's
    /// confirmation checks and for tests; values are never logged.
    pub async fn eval(&self, tab: &TabId, expression: &str) -> Result<Value> {
        let session = self.session(tab)?;
        let r = self.evaluate(&session, expression, true).await?;
        Ok(r.get("value").cloned().unwrap_or(Value::Null))
    }

    /// Navigate a tab and wait for its load event (the gate stays on).
    pub async fn navigate(&self, tab: &TabId, url: &str) -> Result<()> {
        self.check_target(url)?;
        let session = self.session(tab)?;
        self.navigate_session(&session, url).await
    }

    /// Reload a tab and wait for its load event. The gate stays on and no allowance comes back.
    pub async fn reload(&self, tab: &TabId) -> Result<()> {
        let session = self.session(tab)?;
        let mut events = self.inner.cdp.events();
        self.inner
            .cdp
            .call(
                "Page.reload",
                json!({ "ignoreCache": true }),
                Some(&session),
            )
            .await?;
        wait_load(&mut events, &session).await;
        Ok(())
    }

    fn session(&self, tab: &TabId) -> Result<String> {
        self.inner
            .with_state(|s| s.tabs.get(tab).map(|t| t.session.clone()))?
            .ok_or(BrowserError::NoSuchTab)
    }

    async fn evaluate(&self, session: &str, expression: &str, by_value: bool) -> Result<Value> {
        self.evaluate_in(session, None, expression, by_value).await
    }

    /// `Runtime.evaluate` in `context` (an isolated world's), or the page's main world.
    async fn evaluate_in(
        &self,
        session: &str,
        context: Option<i64>,
        expression: &str,
        by_value: bool,
    ) -> Result<Value> {
        let mut params = json!({
            "expression": expression,
            "returnByValue": by_value,
            "awaitPromise": true,
        });
        if let Some(c) = context {
            params["contextId"] = json!(c);
        }
        let r = match self
            .inner
            .cdp
            .call_timeout("Runtime.evaluate", params, Some(session), SCRIPT_WAIT)
            .await
        {
            Ok(r) => r,
            // The document this context was made for is gone (a navigation in between).
            Err(BrowserError::Cdp { message, .. })
                if context.is_some() && message.contains("context") =>
            {
                return Err(BrowserError::FormChanged(
                    "the page changed while it was read".into(),
                ));
            }
            Err(e) => return Err(e),
        };
        if let Some(ex) = r.get("exceptionDetails") {
            let text = ex
                .pointer("/exception/description")
                .or_else(|| ex.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("exception");
            let first = text.lines().next().unwrap_or(text);
            return Err(BrowserError::DevTools(format!(
                "page script failed: {first}"
            )));
        }
        Ok(r.get("result").cloned().unwrap_or(Value::Null))
    }

    /// The isolated world on the document the tab's main frame shows now.
    async fn world_on(&self, tab: &TabId, session: &str) -> Result<i64> {
        let r = self
            .inner
            .cdp
            .call(
                "Page.createIsolatedWorld",
                json!({ "frameId": tab.0, "worldName": WORLD, "grantUniveralAccess": false }),
                Some(session),
            )
            .await?;
        r.get("executionContextId")
            .and_then(Value::as_i64)
            .ok_or_else(|| BrowserError::DevTools("no isolated world for the page".into()))
    }

    /// The tab's top-level URL as DevTools reports it (`Page.getFrameTree`), never as the page
    /// says.
    async fn top_url(&self, session: &str) -> Result<String> {
        let r = self
            .inner
            .cdp
            .call("Page.getFrameTree", json!({}), Some(session))
            .await?;
        Ok(r.pointer("/frameTree/frame/url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string())
    }

    fn pin_of(&self, tab: &TabId) -> Result<SitePin> {
        self.inner
            .with_state(|s| s.tabs.get(tab).map(|t| t.pin.clone()))?
            .ok_or(BrowserError::NoSuchTab)
    }

    /// The page for form work: the isolated world made for the document the tab shows, after
    /// that document's URL passed the tab's pin. The world comes first: a navigation after the
    /// check destroys it, so nothing runs on the next page.
    async fn page(&self, tab: &TabId) -> Result<Page> {
        let session = self.session(tab)?;
        let context = self.world_on(tab, &session).await?;
        let url = self.top_url(&session).await?;
        if !self.pin_of(tab)?.allows(&url) {
            return Err(off_site(&url));
        }
        Ok(Page { session, context })
    }

    /// The isolated world without the pin (the page's text for the confirmation checks, the
    /// takeover's focus question): reads that never type and never reach the agent.
    async fn world(&self, tab: &TabId) -> Result<Page> {
        let session = self.session(tab)?;
        let context = self.world_on(tab, &session).await?;
        Ok(Page { session, context })
    }

    /// Run one page-script op in the page's isolated world; `Ok` is the op's JSON result.
    async fn op(&self, page: &Page, op: &str, a: Value, b: Value) -> Result<Value> {
        let expr = format!("({FORM_JS})({},{a},{b})", json!(op));
        let r = self
            .evaluate_in(&page.session, Some(page.context), &expr, true)
            .await?;
        Ok(r.get("value").cloned().unwrap_or(Value::Null))
    }

    async fn outline(&self, page: &Page) -> Result<PageOutline> {
        let v = self.op(page, "outline", Value::Null, Value::Null).await?;
        serde_json::from_value(v)
            .map_err(|e| BrowserError::DevTools(format!("unexpected outline shape: {e}")))
    }

    async fn navigate_session(&self, session: &str, url: &str) -> Result<()> {
        let mut events = self.inner.cdp.events();
        let r = self
            .inner
            .cdp
            .call("Page.navigate", json!({ "url": url }), Some(session))
            .await?;
        if let Some(err) = r
            .get("errorText")
            .and_then(Value::as_str)
            .filter(|e| !e.is_empty())
        {
            return Err(BrowserError::DevTools(format!("navigation failed: {err}")));
        }
        wait_load(&mut events, session).await;
        Ok(())
    }

    async fn mouse_click(&self, session: &str, x: f64, y: f64) -> Result<()> {
        let cdp = &self.inner.cdp;
        let base = json!({ "x": x, "y": y });
        let ev = |ty: &str, buttons: i64| {
            let mut e = base.clone();
            e["type"] = json!(ty);
            e["button"] = json!(if ty == "mouseMoved" { "none" } else { "left" });
            e["buttons"] = json!(buttons);
            e["clickCount"] = json!(if ty == "mouseMoved" { 0 } else { 1 });
            e
        };
        cdp.call(
            "Input.dispatchMouseEvent",
            ev("mouseMoved", 0),
            Some(session),
        )
        .await?;
        cdp.call(
            "Input.dispatchMouseEvent",
            ev("mousePressed", 1),
            Some(session),
        )
        .await?;
        cdp.call(
            "Input.dispatchMouseEvent",
            ev("mouseReleased", 0),
            Some(session),
        )
        .await?;
        Ok(())
    }

    /// Scroll a field (or one of its options) into view and click its centre with a trusted
    /// pointer event.
    async fn click_point(&self, page: &Page, field_ref: &str, index: i64) -> Result<()> {
        let mut p = self
            .op(page, "point", json!(field_ref), json!(index))
            .await?;
        if p.get("hidden").and_then(Value::as_bool) == Some(true) {
            // A background tab does not render, and trusted input waits for frames.
            self.inner
                .cdp
                .call("Page.bringToFront", json!({}), Some(&page.session))
                .await?;
            tokio::time::sleep(Duration::from_millis(100)).await;
            p = self
                .op(page, "point", json!(field_ref), json!(index))
                .await?;
        }
        match script_error(&p) {
            Some("nosuch") => return Err(BrowserError::NoSuchField(field_ref.to_string())),
            Some(_) => {
                return Err(BrowserError::FormChanged(format!(
                    "`{field_ref}` has nothing visible to click"
                )));
            }
            None => {}
        }
        if p.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(BrowserError::FormChanged(format!(
                "`{field_ref}` is covered by another element"
            )));
        }
        let (Some(x), Some(y)) = (
            p.get("x").and_then(Value::as_f64),
            p.get("y").and_then(Value::as_f64),
        ) else {
            return Err(BrowserError::DevTools("point without coordinates".into()));
        };
        self.mouse_click(&page.session, x, y).await
    }

    async fn set_on(&self, page: &Page, tab: &TabId, field_ref: &str, value: &str) -> Result<()> {
        let plan = self
            .op(page, "plan", json!(field_ref), json!(value))
            .await?;
        match script_error(&plan) {
            Some("nosuch") => return Err(BrowserError::NoSuchField(field_ref.to_string())),
            // The user types passwords, always (nothing was set).
            Some("password") => return Err(BrowserError::PasswordField(field_ref.to_string())),
            Some("nooption") => {
                return Err(BrowserError::FormChanged(format!(
                    "`{field_ref}` has no option matching the value"
                )));
            }
            Some(_) => {
                return Err(BrowserError::FormChanged(format!(
                    "`{field_ref}` does not take a value"
                )));
            }
            None => {}
        }
        if plan.get("done").is_some() {
            return Ok(());
        }
        if plan.get("file").is_some() {
            // Round 8 (B1): a value is never a path. Only `upload` attaches a file, and only one
            // the host prepared for this application.
            return Err(BrowserError::FileField(field_ref.to_string()));
        }
        if plan.get("combobox").is_some() {
            // A nested picker takes `Category > Option` (each level clicked in turn) or the leaf
            // alone (its category is opened first). Clicks only: no typing, no Enter.
            let whole = plan.get("whole").and_then(Value::as_bool) == Some(true);
            let path: Vec<&str> = if !whole && value.contains(" > ") {
                value.split(" > ").map(str::trim).collect()
            } else {
                vec![value]
            };
            self.click_point(page, field_ref, -1).await?;
            for seg in path {
                if let Err(e) = self.pick_option(page, field_ref, seg).await {
                    let _ = self
                        .input(
                            tab,
                            PageInput::Key {
                                key: "Escape".into(),
                                down: true,
                                shift: false,
                                ctrl: false,
                                alt: false,
                                meta: false,
                            },
                        )
                        .await;
                    return Err(e);
                }
            }
            return Ok(());
        }
        if let Some(clicks) = plan.get("clicks").and_then(Value::as_array) {
            for i in clicks.iter().filter_map(Value::as_i64) {
                self.click_point(page, field_ref, i).await?;
            }
            return Ok(());
        }
        Err(BrowserError::DevTools(
            "unexpected plan from the page".into(),
        ))
    }

    /// Click the open listbox's option matching `text`, opening the group that holds it first
    /// when it is nested (at most three levels).
    async fn pick_option(&self, page: &Page, field_ref: &str, text: &str) -> Result<()> {
        let mut opened = 0;
        let mut last = Value::Null;
        for _ in 0..14 {
            tokio::time::sleep(Duration::from_millis(80)).await;
            last = self
                .op(page, "optionPoint", json!(field_ref), json!(text))
                .await?;
            if script_error(&last) == Some("closed") {
                continue;
            }
            if script_error(&last).is_none()
                && last.get("ok").and_then(Value::as_bool) == Some(true)
                && last.get("expand").and_then(Value::as_bool) == Some(true)
                && opened < 3
            {
                opened += 1;
                let (x, y) = (
                    last.get("x").and_then(Value::as_f64).unwrap_or(0.0),
                    last.get("y").and_then(Value::as_f64).unwrap_or(0.0),
                );
                self.mouse_click(&page.session, x, y).await?;
                tokio::time::sleep(Duration::from_millis(120)).await;
                continue;
            }
            break;
        }
        if script_error(&last).is_some()
            || last.get("ok").and_then(Value::as_bool) != Some(true)
            || last.get("expand").and_then(Value::as_bool) == Some(true)
        {
            return Err(BrowserError::FormChanged(format!(
                "`{field_ref}` did not offer an option matching the value"
            )));
        }
        let (x, y) = (
            last.get("x").and_then(Value::as_f64).unwrap_or(0.0),
            last.get("y").and_then(Value::as_f64).unwrap_or(0.0),
        );
        self.mouse_click(&page.session, x, y).await
    }

    /// Click a step control (a button or a link-button from `read_step`) by its ref, with a
    /// trusted pointer event at its centre. Never a key press (no Enter), never a field: a ref
    /// that is not a control is refused. What may be clicked is the host's decision.
    pub async fn click_control(&self, tab: &TabId, control_ref: &str) -> Result<()> {
        let page = self.page(tab).await?;
        let is = self
            .op(&page, "isControl", json!(control_ref), Value::Null)
            .await?;
        match script_error(&is) {
            Some("nosuch") => return Err(BrowserError::NoSuchField(control_ref.to_string())),
            Some(_) => {
                return Err(BrowserError::FormChanged(format!(
                    "`{control_ref}` is not a button or a link"
                )));
            }
            None => {}
        }
        self.click_point(&page, control_ref, -1).await
    }

    /// The one place a file reaches a page (`DOM.setFileInputFiles`): a [`PreparedFile`] (checked
    /// by the host's folders when it was built), into an element DevTools itself says is an
    /// `<input type=file>`.
    async fn upload_on(&self, page: &Page, field_ref: &str, file: &PreparedFile) -> Result<()> {
        let session = page.session.as_str();
        let expr = format!("({FORM_JS})(\"elem\",{},null)", json!(field_ref));
        let obj = self
            .evaluate_in(session, Some(page.context), &expr, false)
            .await?;
        let object_id = obj.get("objectId").and_then(Value::as_str);
        let (Some(object_id), Some("node")) =
            (object_id, obj.get("subtype").and_then(Value::as_str))
        else {
            if let Some(id) = object_id {
                let _ = self
                    .inner
                    .cdp
                    .call(
                        "Runtime.releaseObject",
                        json!({ "objectId": id }),
                        Some(session),
                    )
                    .await;
            }
            return Err(BrowserError::NoSuchField(field_ref.to_string()));
        };
        let release = || async {
            let _ = self
                .inner
                .cdp
                .call(
                    "Runtime.releaseObject",
                    json!({ "objectId": object_id }),
                    Some(session),
                )
                .await;
        };
        // DevTools' own view of the node: an INPUT whose type attribute is `file`.
        let node = self
            .inner
            .cdp
            .call(
                "DOM.describeNode",
                json!({ "objectId": object_id }),
                Some(session),
            )
            .await;
        let is_file = node.as_ref().is_ok_and(|n| is_file_input(&n["node"]));
        if !is_file {
            release().await;
            return Err(BrowserError::FormChanged(format!(
                "`{field_ref}` is not a file input"
            )));
        }
        let set = self
            .inner
            .cdp
            .call(
                "DOM.setFileInputFiles",
                json!({ "files": [file.path().to_string_lossy()], "objectId": object_id }),
                Some(session),
            )
            .await;
        release().await;
        set?;
        let want = file.file_name();
        let state = self.op(page, "file", json!(field_ref), Value::Null).await?;
        let attached = state
            .get("names")
            .and_then(Value::as_array)
            .is_some_and(|n| n.iter().any(|n| n.as_str() == Some(want.as_str())));
        if !attached {
            return Err(BrowserError::FormChanged(format!(
                "the file did not attach to `{field_ref}`"
            )));
        }
        if state.get("shown").and_then(Value::as_bool) != Some(true) {
            tracing::info!(
                field = field_ref,
                "file attached; the page does not show its name"
            );
        }
        Ok(())
    }

    async fn create_tab(&self, application_id: &str, pin: SitePin) -> Result<(TabId, String)> {
        let cdp = &self.inner.cdp;
        let r = cdp
            .call("Target.createTarget", json!({ "url": "about:blank" }), None)
            .await?;
        let target = r
            .get("targetId")
            .and_then(Value::as_str)
            .ok_or_else(|| BrowserError::DevTools("createTarget returned no target".into()))?
            .to_string();
        let tab = TabId(target.clone());
        self.inner
            .with_state(|s| s.attaching.insert(target.clone()))?;
        let attached = cdp.attach(&target).await;
        let session = match attached {
            Ok(s) => s,
            Err(e) => {
                let _ = self.inner.with_state(|s| s.attaching.remove(&target));
                return Err(e);
            }
        };
        self.inner.with_state(|s| {
            s.attaching.remove(&target);
            s.sessions.insert(session.clone(), tab.clone());
            s.tabs.insert(
                tab.clone(),
                Tab {
                    session: session.clone(),
                    application_id: application_id.to_string(),
                    top_url: "about:blank".into(),
                    pin: pin.clone(),
                    allowance: 0,
                    policy: gate::GatePolicy::default(),
                    step: None,
                    wizard: false,
                    cast: None,
                    buttons: 0,
                    modifiers: 0,
                    click_count: 1,
                },
            );
            s.apps.insert(application_id.to_string(), tab.clone());
        })?;
        // The gate goes on before the tab loads anything.
        self.inner.arm_session(&session, false).await;
        cdp.call("Page.enable", json!({}), Some(&session)).await?;
        // Every tab is laid out at one landscape desktop size, whatever the size or place of
        // the browser's own window (a window on a portrait screen gave a tall, narrow page that
        // the takeover window could only draw small). Set once, before anything loads: never
        // changed mid-run, so an employer's form is never laid out again under the user.
        let (w, h) = crate::TAB_VIEWPORT;
        if let Err(e) = cdp
            .call(
                "Emulation.setDeviceMetricsOverride",
                json!({ "width": w, "height": h, "deviceScaleFactor": 0, "mobile": false }),
                Some(&session),
            )
            .await
        {
            tracing::debug!(error = %e, "the tab keeps the window's size");
        }
        // Responses, for `AuthFailed` (a 401 or 403 on a same-site XHR or fetch). The gate does
        // not depend on it.
        if let Err(e) = cdp.call("Network.enable", json!({}), Some(&session)).await {
            tracing::debug!(error = %e, "Network.enable failed; no AuthFailed events");
        }
        Ok((tab, session))
    }
}

/// DevTools' `DOM.Node` is an `<input>` whose `type` attribute is `file`.
fn is_file_input(node: &Value) -> bool {
    let name = node.get("nodeName").and_then(Value::as_str).unwrap_or("");
    let attrs: Vec<&str> = node
        .get("attributes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    name.eq_ignore_ascii_case("INPUT")
        && attrs.chunks(2).any(|kv| {
            kv.len() == 2
                && kv[0].eq_ignore_ascii_case("type")
                && kv[1].trim().eq_ignore_ascii_case("file")
        })
}

/// One page for form work: the tab's session and the isolated world's context on the document
/// it was made for.
struct Page {
    session: String,
    context: i64,
}

fn check_url(url: &str) -> Result<()> {
    let u = url::Url::parse(url).map_err(|_| BrowserError::DevTools("not a URL".into()))?;
    match u.scheme() {
        "http" | "https" => Ok(()),
        "about" if url == "about:blank" => Ok(()),
        _ => Err(BrowserError::DevTools(
            "only http, https and about:blank".into(),
        )),
    }
}

async fn wait_load(events: &mut mpsc::UnboundedReceiver<CdpEvent>, session: &str) {
    let wait = async {
        while let Some(ev) = events.next().await {
            if ev.method == "Page.loadEventFired" && ev.session_id.as_deref() == Some(session) {
                return;
            }
        }
    };
    if tokio::time::timeout(LOAD_WAIT, wait).await.is_err() {
        tracing::info!("no load event yet; continuing with the page as it is");
    }
}

fn button_name(b: PointerButton) -> (&'static str, i64) {
    match b {
        PointerButton::Left => ("left", 1),
        PointerButton::Right => ("right", 2),
        PointerButton::Middle => ("middle", 4),
    }
}

impl Browser for ChromeBrowser {
    fn open<'a>(&'a self, application_id: &'a str, url: &'a str) -> BoxFuture<'a, Result<TabId>> {
        Box::pin(async move {
            self.check_target(url)?;
            let recorded = self
                .inner
                .with_state(|s| s.pins.get(application_id).cloned())?;
            let host = url::Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .unwrap_or_default();
            let existing = Browser::tab_for(self, application_id).and_then(|t| {
                self.inner
                    .with_state(|s| {
                        let x = s.tabs.get_mut(&t)?;
                        if let Some(p) = &recorded {
                            x.pin = p.clone();
                        }
                        x.allowance = 0;
                        x.step = None;
                        Some((t.clone(), x.session.clone(), x.pin.clone()))
                    })
                    .ok()
                    .flatten()
            });
            let (tab, session) = match existing {
                // Round 8: the application's own tab never goes off its pin.
                Some((_, _, pin)) if !pin.allows_host(&host) => return Err(off_site(url)),
                Some((t, s, _)) => (t, s),
                None => {
                    let pin = recorded.unwrap_or_else(|| SitePin::for_apply(url, Portal::Other));
                    if !pin.allows_host(&host) {
                        return Err(off_site(url));
                    }
                    self.create_tab(application_id, pin).await?
                }
            };
            self.navigate_session(&session, url).await?;
            Ok(tab)
        })
    }

    fn read_form<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<FormOutline>> {
        Box::pin(async move {
            let page = self.page(tab).await?;
            let o = self.outline(&page).await?;
            Ok(FormOutline {
                url: o.url,
                title: o.title,
                fields: o.fields.iter().map(PageField::public).collect(),
            })
        })
    }

    fn fill_known<'a>(
        &'a self,
        tab: &'a TabId,
        portal: Portal,
        values: Vec<FillValue>,
    ) -> BoxFuture<'a, Result<FillReport>> {
        Box::pin(async move {
            let page = self.page(tab).await?;
            let before = self.outline(&page).await?;
            let mut report = FillReport::default();
            let mut placed: Vec<(String, String, FieldKind, String)> = Vec::new();
            for v in values {
                let Some(f) = find_by_name(&before.fields, portal, &v.name) else {
                    report.missing.push(v.name);
                    continue;
                };
                let (field_ref, kind) = (f.field_ref.clone(), f.kind);
                match self.set_on(&page, tab, &field_ref, &v.value).await {
                    Ok(()) => report.set.push(v.name.clone()),
                    Err(BrowserError::NoSuchField(_)) => {
                        report.missing.push(v.name);
                        continue;
                    }
                    Err(
                        e @ (BrowserError::DevTools(_)
                        | BrowserError::Timeout(_)
                        | BrowserError::OffSite { .. }),
                    ) => {
                        return Err(e);
                    }
                    Err(e) => tracing::info!(field = %field_ref, error = %e, "value not set"),
                }
                placed.push((v.name, field_ref, kind, v.value));
            }
            tokio::time::sleep(SETTLE).await;
            // Read back on the page as it is now (checked against the pin again).
            let page = self.page(tab).await?;
            let after = self.outline(&page).await?;
            for (name, field_ref, kind, wanted) in placed {
                let now = after
                    .fields
                    .iter()
                    .find(|f| f.field_ref == field_ref)
                    .or_else(|| {
                        find_by_name(&after.fields, portal, &name).filter(|f| f.kind == kind)
                    });
                match now {
                    None => report.missing.push(name),
                    Some(f) if value_matches(f, &wanted) => report.verified.push(name),
                    Some(f) => report.mismatched.push((name, f.value.clone())),
                }
            }
            Ok(report)
        })
    }

    fn set_field<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let page = self.page(tab).await?;
            self.set_on(&page, tab, field_ref, value).await
        })
    }

    fn upload<'a>(
        &'a self,
        tab: &'a TabId,
        field_ref: &'a str,
        file: PreparedFile,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let page = self.page(tab).await?;
            self.upload_on(&page, field_ref, &file).await
        })
    }

    fn click<'a>(&'a self, tab: &'a TabId, field_ref: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let page = self.page(tab).await?;
            self.click_point(&page, field_ref, -1).await
        })
    }

    fn allow_submit<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.inner
                .with_state(|s| s.tabs.get_mut(tab).map(|t| t.allowance = 1))?
                .ok_or(BrowserError::NoSuchTab)
        })
    }

    fn start_screencast<'a>(
        &'a self,
        tab: &'a TabId,
        max_width: u32,
        max_height: u32,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let session = self.session(tab)?;
            let w = if max_width == 0 { 1280 } else { max_width }.clamp(64, MAX_CAST_SIDE);
            let h = if max_height == 0 { 800 } else { max_height }.clamp(64, MAX_CAST_SIDE);
            self.inner.with_state(|s| {
                if let Some(t) = s.tabs.get_mut(tab) {
                    t.cast = Some(Cast {
                        min_interval: Duration::from_millis(1000 / MAX_FPS),
                        next_ack: Instant::now(),
                        seq: 0,
                    });
                }
            })?;
            // Only a front tab renders frames.
            self.inner
                .cdp
                .call("Page.bringToFront", json!({}), Some(&session))
                .await?;
            self.inner
                .cdp
                .call(
                    "Page.startScreencast",
                    json!({
                        "format": "jpeg",
                        "quality": CAST_QUALITY,
                        "maxWidth": w,
                        "maxHeight": h,
                        "everyNthFrame": 1
                    }),
                    Some(&session),
                )
                .await
                .map(|_| ())
        })
    }

    fn stop_screencast<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let session = self.session(tab)?;
            self.inner.with_state(|s| {
                if let Some(t) = s.tabs.get_mut(tab) {
                    t.cast = None;
                }
            })?;
            self.inner
                .cdp
                .call("Page.stopScreencast", json!({}), Some(&session))
                .await
                .map(|_| ())
        })
    }

    fn input<'a>(&'a self, tab: &'a TabId, input: PageInput) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let session = self.session(tab)?;
            let cdp = &self.inner.cdp;
            let (buttons, modifiers, clicks) = self
                .inner
                .with_state(|s| {
                    s.tabs
                        .get(tab)
                        .map(|t| (t.buttons, t.modifiers, t.click_count))
                })?
                .ok_or(BrowserError::NoSuchTab)?;
            let held = |b: i64| -> &'static str {
                if b & 1 != 0 {
                    "left"
                } else if b & 2 != 0 {
                    "right"
                } else if b & 4 != 0 {
                    "middle"
                } else {
                    "none"
                }
            };
            let update = |f: &dyn Fn(&mut Tab)| {
                let _ = self.inner.with_state(|s| s.tabs.get_mut(tab).map(f));
            };
            // A mouse event's own modifier flags, plus any key still held from `Key` input.
            let with = |shift, ctrl, alt, meta| modifiers | keys::modifiers(shift, ctrl, alt, meta);
            let params = match input {
                PageInput::MouseMove {
                    x,
                    y,
                    shift,
                    ctrl,
                    alt,
                    meta,
                } => json!({
                    "type": "mouseMoved", "x": x, "y": y, "button": held(buttons),
                    "buttons": buttons, "modifiers": with(shift, ctrl, alt, meta)
                }),
                PageInput::MouseDown {
                    x,
                    y,
                    button,
                    clicks,
                    shift,
                    ctrl,
                    alt,
                    meta,
                } => {
                    let (name, bit) = button_name(button);
                    let now = buttons | bit;
                    let count = clicks.max(1);
                    update(&|t: &mut Tab| {
                        t.buttons = now;
                        t.click_count = count;
                    });
                    json!({
                        "type": "mousePressed", "x": x, "y": y, "button": name,
                        "buttons": now, "clickCount": count,
                        "modifiers": with(shift, ctrl, alt, meta)
                    })
                }
                PageInput::MouseUp {
                    x,
                    y,
                    button,
                    shift,
                    ctrl,
                    alt,
                    meta,
                } => {
                    let (name, bit) = button_name(button);
                    let now = buttons & !bit;
                    update(&|t: &mut Tab| t.buttons = now);
                    json!({
                        "type": "mouseReleased", "x": x, "y": y, "button": name,
                        "buttons": now, "clickCount": clicks,
                        "modifiers": with(shift, ctrl, alt, meta)
                    })
                }
                PageInput::Wheel {
                    x,
                    y,
                    dx,
                    dy,
                    shift,
                    ctrl,
                    alt,
                    meta,
                } => json!({
                    "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy,
                    "button": "none", "buttons": buttons,
                    "modifiers": with(shift, ctrl, alt, meta)
                }),
                PageInput::Key {
                    key,
                    down,
                    shift,
                    ctrl,
                    alt,
                    meta,
                } => {
                    let m = keys::modifiers(shift, ctrl, alt, meta);
                    update(&|t: &mut Tab| t.modifiers = m);
                    let info = keys::key_info(&key);
                    let typing = down && info.text.is_some() && !ctrl && !alt && !meta;
                    let ty = match (down, typing) {
                        (false, _) => "keyUp",
                        (true, true) => "keyDown",
                        (true, false) => "rawKeyDown",
                    };
                    let mut p = json!({
                        "type": ty, "key": info.key, "code": info.code,
                        "windowsVirtualKeyCode": info.vk, "nativeVirtualKeyCode": info.vk,
                        "modifiers": m
                    });
                    if typing && let Some(text) = info.text {
                        p["text"] = json!(text);
                        p["unmodifiedText"] = json!(text);
                    }
                    p
                }
                PageInput::Text { text } => {
                    return cdp
                        .call("Input.insertText", json!({ "text": text }), Some(&session))
                        .await
                        .map(|_| ());
                }
            };
            let method = if params["type"]
                .as_str()
                .is_some_and(|t| t.starts_with("key") || t == "rawKeyDown")
            {
                "Input.dispatchKeyEvent"
            } else {
                "Input.dispatchMouseEvent"
            };
            cdp.call(method, params, Some(&session)).await.map(|_| ())
        })
    }

    fn handle_dialog<'a>(
        &'a self,
        tab: &'a TabId,
        accept: bool,
        prompt_text: Option<String>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            ChromeBrowser::handle_dialog(self, tab, accept, prompt_text.as_deref()).await
        })
    }

    fn close<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if !self.inner.with_state(|s| s.tabs.contains_key(tab))? {
                return Err(BrowserError::NoSuchTab);
            }
            let r = self
                .inner
                .cdp
                .call("Target.closeTarget", json!({ "targetId": tab.0 }), None)
                .await;
            self.inner.remove_tab(tab);
            r.map(|_| ())
        })
    }

    fn subscribe(&self) -> mpsc::UnboundedReceiver<BrowserEvent> {
        let (tx, rx) = mpsc::unbounded();
        if let Ok(mut subs) = self.inner.subscribers.lock() {
            subs.push(tx);
        }
        rx
    }

    fn page_text<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<PageText>> {
        Box::pin(async move {
            // The isolated world (the page cannot fake what this reads), without the pin: the
            // confirmation of an approved submit may show on another page; nothing is typed.
            let w = self.world(tab).await?;
            let v = self
                .evaluate_in(&w.session, Some(w.context), PAGE_TEXT_JS, true)
                .await?
                .get("value")
                .cloned()
                .unwrap_or(Value::Null);
            let text = |k: &str| {
                v.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            Ok(PageText {
                url: text("url"),
                title: text("title"),
                headings: v
                    .get("headings")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                text: text("text"),
                captcha: v.get("captcha").and_then(Value::as_bool).unwrap_or(false),
            }
            .bounded())
        })
    }

    fn tab_for(&self, application_id: &str) -> Option<TabId> {
        self.inner
            .with_state(|s| s.apps.get(application_id).cloned())
            .ok()
            .flatten()
    }

    /// Round 3: the tab's gate patterns (`gate::classify_paused` applies them to every paused
    /// request from now on). A policy can only add submit patterns and step-save patterns.
    fn set_gate_policy<'a>(
        &'a self,
        tab: &'a TabId,
        policy: gate::GatePolicy,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.inner
                .with_state(|s| {
                    s.tabs.get_mut(tab).map(|t| {
                        t.wizard |= !policy.is_empty();
                        t.policy = policy;
                    })
                })?
                .ok_or(BrowserError::NoSuchTab)
        })
    }

    /// Round 3: for `window`, at most `max_requests` requests that only today's heuristics hold
    /// (a form post, a form body, a same-site submit-looking path) pass as step saves, on the
    /// site the tab shows now. Arming again replaces the previous allowance. Never a submit.
    fn allow_step<'a>(
        &'a self,
        tab: &'a TabId,
        window: std::time::Duration,
        max_requests: u32,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.inner
                .with_state(|s| {
                    s.tabs.get_mut(tab).map(|t| {
                        t.wizard = true;
                        t.step = Some(StepAllowance {
                            until: Instant::now() + window,
                            left: max_requests,
                            site: site_of_url(&t.top_url),
                        });
                    })
                })?
                .ok_or(BrowserError::NoSuchTab)
        })
    }

    /// Round 3: the step as the page shows it (`form.js` `step`), same-origin frames included.
    fn read_step<'a>(
        &'a self,
        tab: &'a TabId,
    ) -> BoxFuture<'a, Result<nv_core::wizard::StepOutline>> {
        Box::pin(async move {
            let page = self.page(tab).await?;
            let v = self.op(&page, "step", Value::Null, Value::Null).await?;
            let page: PageStep = serde_json::from_value(v)
                .map_err(|e| BrowserError::DevTools(format!("unexpected step shape: {e}")))?;
            Ok(page.outline())
        })
    }

    /// Takeover: what has keyboard focus (through open shadow roots and same-origin frames) is
    /// a control a Space presses, not a text entry ([`FOCUS_IS_CONTROL_JS`]).
    fn focus_is_control<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            // The isolated world: the page cannot fake what has focus (a Space counted as a press
            // arms the takeover allowance).
            let w = self.world(tab).await?;
            let v = self
                .evaluate_in(&w.session, Some(w.context), FOCUS_IS_CONTROL_JS, true)
                .await?;
            Ok(v.get("value").and_then(Value::as_bool).unwrap_or(false))
        })
    }

    fn pin_sites(&self, application_id: &str, pin: SitePin) {
        let _ = self.inner.with_state(|s| {
            s.pins.insert(application_id.to_string(), pin.clone());
            if let Some(t) = s.apps.get(application_id).cloned()
                && let Some(x) = s.tabs.get_mut(&t)
            {
                x.pin = pin;
            }
        });
    }

    fn site_check<'a>(&'a self, tab: &'a TabId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let session = self.session(tab)?;
            let url = self.top_url(&session).await?;
            if self.pin_of(tab)?.allows(&url) {
                Ok(())
            } else {
                Err(off_site(&url))
            }
        })
    }
}

/// `true` when the focused element is a control a Space presses: a button, a link, a
/// non-text `input` (checkbox, radio, button, submit, file, ...), a `select`, a `summary`, or an
/// element whose role is one of those. Anything that takes text (a text `input`, a `textarea`,
/// an editable element, a combobox or search box), the page itself, or nothing: `false`.
const FOCUS_IS_CONTROL_JS: &str = r#"(() => {
  let e = document.activeElement;
  for (let i = 0; i < 8 && e; i++) {
    if (e.shadowRoot && e.shadowRoot.activeElement) { e = e.shadowRoot.activeElement; continue; }
    if (e.tagName === 'IFRAME' || e.tagName === 'FRAME') {
      let d = null;
      try { d = e.contentDocument; } catch (_) { d = null; }
      if (d && d.activeElement) { e = d.activeElement; continue; }
    }
    break;
  }
  if (!e || !e.tagName || e === e.ownerDocument.body || e === e.ownerDocument.documentElement) return false;
  if (e.isContentEditable) return false;
  const tag = e.tagName.toUpperCase();
  if (tag === 'TEXTAREA') return false;
  if (tag === 'INPUT') {
    const t = (e.getAttribute('type') || 'text').toLowerCase();
    return ['button', 'submit', 'reset', 'checkbox', 'radio', 'image', 'file', 'color', 'range'].indexOf(t) >= 0;
  }
  if (tag === 'BUTTON' || tag === 'SELECT' || tag === 'SUMMARY') return true;
  if (tag === 'A' && e.hasAttribute('href')) return true;
  const role = (e.getAttribute('role') || '').toLowerCase().trim();
  return ['button', 'link', 'checkbox', 'radio', 'switch', 'tab', 'menuitem', 'menuitemcheckbox',
    'menuitemradio', 'option', 'treeitem'].indexOf(role) >= 0;
})()"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn pf(kind: FieldKind, value: &str, options: &[&str], raw: &[&str]) -> PageField {
        PageField {
            field_ref: "f1".into(),
            label: "I agree".into(),
            name: "x".into(),
            kind,
            required: false,
            options: options.iter().map(|s| s.to_string()).collect(),
            value: value.into(),
            id: String::new(),
            keys: vec![],
            raw: raw.iter().map(|s| s.to_string()).collect(),
            label_differs: false,
        }
    }

    #[test]
    fn read_back_rules() {
        assert!(value_matches(
            &pf(FieldKind::Text, "Juno", &[], &[]),
            "Juno"
        ));
        assert!(!value_matches(
            &pf(FieldKind::Text, "juno", &[], &[]),
            "Juno"
        ));
        assert!(value_matches(
            &pf(FieldKind::Textarea, "a\nb", &[], &[]),
            "a\r\nb"
        ));
        assert!(value_matches(
            &pf(FieldKind::Select, "Yes", &["Yes", "No"], &["1"]),
            "yes"
        ));
        assert!(value_matches(
            &pf(FieldKind::Select, "Yes", &["Yes", "No"], &["1"]),
            "1"
        ));
        assert!(!value_matches(
            &pf(FieldKind::Select, "No", &["Yes", "No"], &["0"]),
            "Yes"
        ));
        assert!(value_matches(
            &pf(FieldKind::Checkbox, "true", &[], &[]),
            "yes"
        ));
        assert!(value_matches(
            &pf(FieldKind::Checkbox, "", &[], &[]),
            "false"
        ));
        assert!(value_matches(
            &pf(FieldKind::Checkbox, "true", &[], &[]),
            "I agree"
        ));
        assert!(value_matches(
            &pf(
                FieldKind::Checkbox,
                "Rust | Go",
                &["Rust", "Go", "C"],
                &["rust", "go"]
            ),
            "go|rust"
        ));
        assert!(value_matches(
            &pf(FieldKind::File, "cv.pdf", &[], &[]),
            r"C:\runs\cv.pdf"
        ));
    }

    #[test]
    fn finds_greenhouse_names() {
        let mut a = pf(FieldKind::Text, "", &[], &[]);
        a.name = "job_application[first_name]".into();
        a.keys = vec!["job_application[first_name]".into(), "first_name".into()];
        let mut b = pf(FieldKind::Text, "", &[], &[]);
        b.name = "job_application[answers_attributes][0][text_value]".into();
        b.keys = vec![b.name.clone(), "question_4001".into()];
        let fields = vec![a, b];
        assert!(find_by_name(&fields, Portal::Greenhouse, "first_name").is_some());
        assert!(find_by_name(&fields, Portal::Greenhouse, "question_4001").is_some());
        assert!(find_by_name(&fields, Portal::Lever, "question_4001").is_none());
        assert!(find_by_name(&fields, Portal::Greenhouse, "email").is_none());
    }

    #[test]
    fn urls_are_checked() {
        assert!(check_url("http://127.0.0.1:1/x").is_ok());
        assert!(check_url("about:blank").is_ok());
        assert!(check_url("file:///C:/x").is_err());
        assert!(check_url("javascript:alert(1)").is_err());
    }
}
