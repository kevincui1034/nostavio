//! A minimal DevTools protocol client over WebSocket (flattened sessions). Owner: nv-browser.
//!
//! One connection to the browser endpoint carries every tab: `Target.attachToTarget` with
//! `flatten: true` returns a session id, and commands for that tab carry it. Responses are
//! matched to requests by id; everything else is an event, fanned out to every receiver from
//! [`Cdp::events`]. When the socket closes, pending calls fail with
//! [`BrowserError::DevTools`] and every event receiver ends.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::channel::mpsc;
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc as tmpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use crate::BrowserError;

/// How long a command may take before [`Cdp::call`] gives up.
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// An event from the browser or a tab session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CdpEvent {
    pub method: String,
    pub params: Value,
    pub session_id: Option<String>,
}

type Reply = std::result::Result<Value, BrowserError>;

#[derive(Default)]
struct Shared {
    pending: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
    subscribers: Mutex<Vec<mpsc::UnboundedSender<CdpEvent>>>,
    closed: AtomicBool,
}

impl Shared {
    fn fail_all(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Ok(mut p) = self.pending.lock() {
            for (_, tx) in p.drain() {
                let _ = tx.send(Err(BrowserError::DevTools("connection closed".into())));
            }
        }
        if let Ok(mut s) = self.subscribers.lock() {
            s.clear();
        }
    }

    fn dispatch(&self, text: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(text) else {
            tracing::warn!("DevTools sent a frame that is not JSON");
            return;
        };
        if let Some(id) = msg.get("id").and_then(Value::as_u64) {
            let tx = self.pending.lock().ok().and_then(|mut p| p.remove(&id));
            let Some(tx) = tx else { return };
            let reply = match msg.get("error") {
                Some(err) => Err(BrowserError::Cdp {
                    code: err.get("code").and_then(Value::as_i64).unwrap_or(0),
                    message: err
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown error")
                        .to_string(),
                }),
                None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = tx.send(reply);
        } else if let Some(method) = msg.get("method").and_then(Value::as_str) {
            let event = CdpEvent {
                method: method.to_string(),
                params: msg.get("params").cloned().unwrap_or(Value::Null),
                session_id: msg
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            };
            if let Ok(mut subs) = self.subscribers.lock() {
                subs.retain(|s| s.unbounded_send(event.clone()).is_ok());
            }
        }
    }
}

/// One connection to the browser endpoint. Cheap to clone; clones share the connection.
#[derive(Clone)]
pub struct Cdp {
    shared: Arc<Shared>,
    out: tmpsc::UnboundedSender<Message>,
    next_id: Arc<AtomicU64>,
}

impl std::fmt::Debug for Cdp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cdp")
            .field("closed", &self.is_closed())
            .finish()
    }
}

impl Cdp {
    pub async fn connect(browser_ws: &str) -> crate::Result<Cdp> {
        if !is_loopback_ws(browser_ws) {
            return Err(BrowserError::DevTools(
                "the DevTools endpoint must be on loopback".into(),
            ));
        }
        let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(256 << 20))
            .max_frame_size(Some(256 << 20));
        let connect = tokio_tungstenite::connect_async_with_config(browser_ws, Some(config), true);
        let (ws, _) = tokio::time::timeout(CONNECT_TIMEOUT, connect)
            .await
            .map_err(|_| BrowserError::Timeout("the DevTools connection"))?
            .map_err(|e| BrowserError::DevTools(e.to_string()))?;
        let (mut sink, mut stream) = ws.split();
        let shared = Arc::new(Shared::default());
        let (out, mut out_rx) = tmpsc::unbounded_channel::<Message>();

        tokio::spawn(async move {
            while let Some(msg) = out_rx.recv().await {
                let close = matches!(msg, Message::Close(_));
                if sink.send(msg).await.is_err() || close {
                    break;
                }
            }
            let _ = sink.close().await;
        });

        let reader_shared = shared.clone();
        tokio::spawn(async move {
            while let Some(msg) = stream.next().await {
                match msg {
                    Ok(Message::Text(text)) => reader_shared.dispatch(text.as_str()),
                    Ok(Message::Binary(bytes)) => {
                        if let Ok(text) = std::str::from_utf8(&bytes) {
                            reader_shared.dispatch(text);
                        }
                    }
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            reader_shared.fail_all();
        });

        Ok(Cdp {
            shared,
            out,
            next_id: Arc::new(AtomicU64::new(1)),
        })
    }

    /// Send a command (optionally on a tab session) and wait for its result.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
    ) -> crate::Result<Value> {
        self.call_timeout(method, params, session_id, DEFAULT_CALL_TIMEOUT)
            .await
    }

    /// [`Cdp::call`] with its own timeout.
    pub async fn call_timeout(
        &self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
        timeout: Duration,
    ) -> crate::Result<Value> {
        if self.is_closed() {
            return Err(BrowserError::DevTools("connection closed".into()));
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session_id {
            msg["sessionId"] = Value::String(s.to_string());
        }
        let (tx, rx) = oneshot::channel();
        self.shared
            .pending
            .lock()
            .map_err(|_| BrowserError::DevTools("client state poisoned".into()))?
            .insert(id, tx);
        if self.out.send(Message::text(msg.to_string())).is_err() {
            self.forget(id);
            return Err(BrowserError::DevTools("connection closed".into()));
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => Err(BrowserError::DevTools("connection closed".into())),
            Err(_) => {
                self.forget(id);
                Err(BrowserError::Timeout("a DevTools response"))
            }
        }
    }

    fn forget(&self, id: u64) {
        if let Ok(mut p) = self.shared.pending.lock() {
            p.remove(&id);
        }
    }

    /// Attach to a target with `flatten: true`; returns the session id.
    pub async fn attach(&self, target_id: &str) -> crate::Result<String> {
        let r = self
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
                None,
            )
            .await?;
        r.get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| BrowserError::DevTools("attachToTarget returned no session".into()))
    }

    /// A new receiver of every event from now on.
    pub fn events(&self) -> mpsc::UnboundedReceiver<CdpEvent> {
        let (tx, rx) = mpsc::unbounded();
        if !self.is_closed()
            && let Ok(mut subs) = self.shared.subscribers.lock()
        {
            subs.push(tx);
        }
        rx
    }

    /// `true` once the socket has closed.
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }

    /// Close the socket (the browser keeps running).
    pub fn close(&self) {
        let _ = self.out.send(Message::Close(None));
    }
}

/// `ws://127.0.0.1:<port>/...` or `ws://[::1]:<port>/...` only.
fn is_loopback_ws(ws: &str) -> bool {
    let Ok(u) = url::Url::parse(ws) else {
        return false;
    };
    if u.scheme() != "ws" {
        return false;
    }
    match u.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_endpoints() {
        assert!(is_loopback_ws("ws://127.0.0.1:9222/devtools/browser/x"));
        assert!(is_loopback_ws("ws://[::1]:9222/devtools/browser/x"));
        assert!(!is_loopback_ws("ws://192.168.1.4:9222/devtools/browser/x"));
        assert!(!is_loopback_ws("wss://127.0.0.1:9222/x"));
        assert!(!is_loopback_ws("not a url"));
    }

    #[test]
    fn dispatch_maps_errors_and_events() {
        let shared = Shared::default();
        let (tx, mut rx) = oneshot::channel();
        shared.pending.lock().unwrap().insert(7, tx);
        shared.dispatch(r#"{"id":7,"error":{"code":-32601,"message":"'X.y' wasn't found"}}"#);
        match rx.try_recv().unwrap() {
            Err(BrowserError::Cdp { code, message }) => {
                assert_eq!(code, -32601);
                assert!(message.contains("wasn't found"));
            }
            other => panic!("{other:?}"),
        }
        let (etx, mut erx) = mpsc::unbounded();
        shared.subscribers.lock().unwrap().push(etx);
        shared.dispatch(
            r#"{"method":"Page.loadEventFired","params":{"timestamp":1},"sessionId":"S"}"#,
        );
        let e = erx.try_recv().unwrap();
        assert_eq!(e.method, "Page.loadEventFired");
        assert_eq!(e.session_id.as_deref(), Some("S"));
        shared.fail_all();
        assert!(erx.try_recv().is_err());
    }
}
