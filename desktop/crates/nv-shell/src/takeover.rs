//! The takeover window and its frames. Owned by the Takeover area (`takeover/*`,
//! `nv-shell/src/takeover*.rs`).
//!
//! - [`open`]: one window per application, labelled `takeover-<id>`, loading the same page at
//!   `#/takeover/<id>`; asking again focuses it. Its title ends in `Takeover` (the host's tray
//!   tells the main window from it by that). Closing it hands the tab back
//!   (`tab.takeover_end`), whatever the page managed to do first.
//! - [`Frames`]: `takeover_frames` registers a channel per application; `tab.frame` events go
//!   only there, newest first: frames arriving while one is being sent collapse into the latest.
//!
//! A frame message is raw bytes ([`frame_message`]): a 16-byte header, little-endian
//! `width: u32`, `height: u32`, `frame_seq: u64`, then the JPEG. The page parses it in
//! `ui/src/takeover/frames.ts` (`parseFrameMessage`).
//!
//! Streams never cross: a sink belongs to one application id and the host tags every frame with
//! its application. A sink is dropped when its window is destroyed and when its page starts
//! loading again (a reload registers a fresh one); a restarted screencast counts from 1 again,
//! which a sink accepts.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::json;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::webview::PageLoadEvent;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::state::{BridgeError, Shell};

/// `takeover-<id>`, with the id cut to the characters a window label allows.
pub fn label(application_id: &str) -> String {
    let safe: String = application_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    format!("takeover-{safe}")
}

/// The takeover windows open now: label -> application id.
static OPEN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn open_windows() -> MutexGuard<'static, BTreeMap<String, String>> {
    OPEN.lock().unwrap_or_else(|p| p.into_inner())
}

/// The main window is going away: hand every open takeover back (waiting up to 3 s, so the
/// calls land before the process exits), then close those windows so the app can exit.
pub fn close_all(shell: &Arc<Shell>) {
    let open: Vec<(String, String)> = std::mem::take(&mut *open_windows()).into_iter().collect();
    if open.is_empty() {
        return;
    }
    if !shell.demo {
        let ends = open
            .iter()
            .map(|(_, id)| shell.call("tab.takeover_end", json!({ "applicationId": id })));
        let done = shell.rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(3), futures::future::join_all(ends)).await
        });
        if done.is_err() {
            tracing::warn!("handing back on exit took too long");
        }
    }
    for (label, _) in open {
        if let Some(w) = shell.app.get_webview_window(&label) {
            let _ = w.destroy();
        }
    }
}

/// The takeover window's inner size (logical pixels): the tab's page (`nv_browser::TAB_VIEWPORT`,
/// 1280 x 720) at 1:1, plus the 64px bar and the page's 8px margin on the sky
/// (`ui/src/takeover/takeover.tsx` `PAD`), so the employer's text is as large as in a browser.
const TAKEOVER_SIZE: (f64, f64) = (1280.0 + 16.0, 720.0 + 64.0 + 16.0);

/// A screen smaller than [`TAKEOVER_SIZE`]: the window shrinks to fit it (the page is then drawn
/// a little smaller, letterboxed) and is centred. Measured against the monitor's work area on
/// every system (port phase A2, audit site 25: without the taskbar on Windows, without the menu
/// bar and the Dock on macOS).
fn fit_to_screen(window: &tauri::WebviewWindow) {
    let Ok(Some(m)) = window.current_monitor() else {
        return;
    };
    let scale = m.scale_factor().max(0.5);
    let work = m.work_area().size.to_logical::<f64>(scale);
    if let Some((w, h)) = fitted_size(work.width, work.height) {
        let _ = window.set_size(tauri::LogicalSize::new(w, h));
        let _ = window.center();
    }
}

/// The takeover window's size for a work area (logical px), `None` when [`TAKEOVER_SIZE`] fits.
/// It leaves 32px across and 48px down for the window's own edges and some air (on a Windows
/// screen with a 48px taskbar, the same room as the earlier `screen - 96`); never smaller than
/// the window's minimum, 640 x 480.
fn fitted_size(work_w: f64, work_h: f64) -> Option<(f64, f64)> {
    let (w, h) = (work_w - 32.0, work_h - 48.0);
    (w < TAKEOVER_SIZE.0 || h < TAKEOVER_SIZE.1).then(|| {
        (
            TAKEOVER_SIZE.0.min(w).max(640.0),
            TAKEOVER_SIZE.1.min(h).max(480.0),
        )
    })
}

/// Open (or focus) the takeover window for an application.
pub fn open(
    shell: &Arc<Shell>,
    application_id: &str,
    company: Option<&str>,
) -> Result<(), BridgeError> {
    let app = &shell.app;
    let label = label(application_id);
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return Ok(());
    }
    let title = match company.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => format!("Nostavio · {c} · Takeover"),
        None => "Nostavio · Takeover".to_string(),
    };
    let id: String = application_id.chars().take(200).collect();
    // The route travels in the boot script: a `#` in the window URL would be read as a path.
    let route = format!("#/takeover/{}", encode(&id));
    let shell_load = shell.clone();
    let id_load = id.clone();
    // Round 4: frameless like the main window; the page draws the title bar (macOS: the
    // system frame, `frame::apply`).
    let window = crate::frame::apply(WebviewWindowBuilder::new(
        app,
        &label,
        WebviewUrl::App("index.html".into()),
    ))
    .title(title)
    .inner_size(TAKEOVER_SIZE.0, TAKEOVER_SIZE.1)
    .min_inner_size(640.0, 480.0)
    .initialization_script(crate::boot_script(shell.demo, &label, Some(&route), &[]))
    // A reload's old channel is gone: drop its sink until the new page registers one.
    .on_page_load(move |_, payload| {
        if payload.event() == PageLoadEvent::Started {
            shell_load.frames.remove(&id_load);
        }
    })
    .build()
    .map_err(|e| BridgeError::new(nv_proto::ErrorCode::Internal, e.to_string()))?;
    fit_to_screen(&window);
    open_windows().insert(label.clone(), id.clone());
    let shell2 = shell.clone();
    let seen = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Destroyed => {
            open_windows().remove(&label);
            shell2.frames.remove(&id);
            hand_back(&shell2, &id);
        }
        // Minimised: the page stops drawing frames until it is restored.
        WindowEvent::Resized(_) => crate::follow_minimise(&seen),
        _ => {}
    });
    Ok(())
}

/// Closing the window gives control back. Safe to repeat: the host ignores a second end.
fn hand_back(shell: &Arc<Shell>, application_id: &str) {
    if shell.demo {
        return;
    }
    let shell2 = shell.clone();
    let id = application_id.to_string();
    shell.rt.spawn(async move {
        if let Err(e) = shell2
            .call("tab.takeover_end", json!({ "applicationId": id }))
            .await
        {
            tracing::info!("tab.takeover_end on close: {}", e.message);
        }
    });
}

/// Percent-encode an id for the hash route.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// One channel message: the 16-byte header (little-endian `width`, `height`, `seq`), then the
/// JPEG.
pub fn frame_message(width: u32, height: u32, seq: u64, jpeg: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(16 + jpeg.len());
    msg.extend_from_slice(&width.to_le_bytes());
    msg.extend_from_slice(&height.to_le_bytes());
    msg.extend_from_slice(&seq.to_le_bytes());
    msg.extend_from_slice(jpeg);
    msg
}

struct Sink {
    channel: Channel<InvokeResponseBody>,
    last_seq: u64,
    /// The newest frame not yet sent.
    pending: Option<Vec<u8>>,
    sending: bool,
}

/// Frame channels by application id.
#[derive(Default)]
pub struct Frames {
    sinks: Arc<Mutex<HashMap<String, Sink>>>,
}

fn lock(m: &Mutex<HashMap<String, Sink>>) -> MutexGuard<'_, HashMap<String, Sink>> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Frames {
    pub fn register(&self, application_id: &str, channel: Channel<InvokeResponseBody>) {
        lock(&self.sinks).insert(
            application_id.to_string(),
            Sink {
                channel,
                last_seq: 0,
                pending: None,
                sending: false,
            },
        );
    }

    pub fn remove(&self, application_id: &str) {
        lock(&self.sinks).remove(application_id);
    }

    /// A `tab.frame` event. Older frames than the last one sent are dropped, except a `1`: the
    /// screencast restarted (after a reconnect) and counts again.
    pub fn push(&self, application_id: &str, jpeg: Vec<u8>, width: u32, height: u32, seq: u64) {
        let start = {
            let mut sinks = lock(&self.sinks);
            let Some(sink) = sinks.get_mut(application_id) else {
                return;
            };
            if seq > 1 && seq <= sink.last_seq {
                return;
            }
            sink.last_seq = seq;
            sink.pending = Some(frame_message(width, height, seq, &jpeg));
            !std::mem::replace(&mut sink.sending, true)
        };
        if start {
            let sinks = self.sinks.clone();
            let id = application_id.to_string();
            // Off the stream's task: sending a large frame never delays the other events.
            std::thread::spawn(move || {
                loop {
                    let (channel, msg) = {
                        let mut map = lock(&sinks);
                        let Some(sink) = map.get_mut(&id) else {
                            return;
                        };
                        match sink.pending.take() {
                            Some(m) => (sink.channel.clone(), m),
                            None => {
                                sink.sending = false;
                                return;
                            }
                        }
                    };
                    if channel.send(InvokeResponseBody::Raw(msg)).is_err() {
                        lock(&sinks).remove(&id);
                        return;
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::mpsc;
    use std::time::Duration;

    /// The header the page's `parseFrameMessage` reads.
    fn parse(msg: &[u8]) -> Option<(u32, u32, u64, &[u8])> {
        if msg.len() < 16 {
            return None;
        }
        let w = u32::from_le_bytes(msg[0..4].try_into().ok()?);
        let h = u32::from_le_bytes(msg[4..8].try_into().ok()?);
        let seq = u64::from_le_bytes(msg[8..16].try_into().ok()?);
        Some((w, h, seq, &msg[16..]))
    }

    /// A channel that hands each raw message to the test.
    fn channel() -> (Channel<InvokeResponseBody>, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel();
        let ch = Channel::new(move |body| {
            if let InvokeResponseBody::Raw(bytes) = body {
                let _ = tx.send(bytes);
            }
            Ok(())
        });
        (ch, rx)
    }

    fn next(rx: &mpsc::Receiver<Vec<u8>>) -> Option<Vec<u8>> {
        rx.recv_timeout(Duration::from_secs(2)).ok()
    }

    fn seq_of(msg: Option<Vec<u8>>) -> Option<u64> {
        msg.and_then(|m| parse(&m).map(|f| f.2))
    }

    #[test]
    fn the_frame_header_is_16_bytes_little_endian_then_the_jpeg() {
        let msg = frame_message(1280, 800, (1 << 40) + 7, &[0xff, 0xd8, 1, 2]);
        assert_eq!(msg.len(), 20);
        assert_eq!(&msg[..8], &[0x00, 0x05, 0, 0, 0x20, 0x03, 0, 0]);
        assert_eq!(
            parse(&msg),
            Some((1280, 800, (1 << 40) + 7, &[0xff, 0xd8, 1, 2][..]))
        );
        assert_eq!(parse(&msg[..15]), None);
    }

    #[test]
    fn two_applications_never_cross_streams() {
        let frames = Frames::default();
        let (a, rx_a) = channel();
        let (b, rx_b) = channel();
        frames.register("app-a", a);
        frames.register("app-b", b);
        frames.push("app-a", b"AAA".to_vec(), 1280, 800, 1);
        frames.push("app-b", b"BBB".to_vec(), 640, 400, 1);
        frames.push("app-c", b"CCC".to_vec(), 640, 400, 1); // nobody watches app-c
        let got_a = next(&rx_a).expect("a frame for a");
        let got_b = next(&rx_b).expect("a frame for b");
        assert_eq!(parse(&got_a).map(|f| f.3), Some(&b"AAA"[..]));
        assert_eq!(parse(&got_b).map(|f| (f.0, f.3)), Some((640, &b"BBB"[..])));
        assert!(rx_a.recv_timeout(Duration::from_millis(150)).is_err());
        assert!(rx_b.recv_timeout(Duration::from_millis(150)).is_err());
    }

    #[test]
    fn stale_frames_are_dropped_and_a_restart_counts_again() {
        let frames = Frames::default();
        let (ch, rx) = channel();
        frames.register("app", ch);
        frames.push("app", b"5".to_vec(), 1, 1, 5);
        assert_eq!(seq_of(next(&rx)), Some(5));
        frames.push("app", b"4".to_vec(), 1, 1, 4); // older: dropped
        frames.push("app", b"5".to_vec(), 1, 1, 5); // repeated: dropped
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
        frames.push("app", b"1".to_vec(), 1, 1, 1); // the screencast restarted
        assert_eq!(seq_of(next(&rx)), Some(1));
        frames.push("app", b"2".to_vec(), 1, 1, 2);
        assert_eq!(seq_of(next(&rx)), Some(2));
    }

    #[test]
    fn a_removed_sink_gets_nothing_more() {
        let frames = Frames::default();
        let (ch, rx) = channel();
        frames.register("app", ch);
        frames.remove("app");
        frames.push("app", b"x".to_vec(), 1, 1, 1);
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
    }

    #[test]
    fn frames_arriving_while_one_is_sent_collapse_into_the_newest() {
        // A channel that is slow to take the first message.
        let (tx, rx) = mpsc::channel::<u64>();
        let ch = Channel::new(move |body| {
            if let InvokeResponseBody::Raw(bytes) = body {
                let seq = parse(&bytes).map(|f| f.2).unwrap_or(0);
                if seq == 1 {
                    std::thread::sleep(Duration::from_millis(200));
                }
                let _ = tx.send(seq);
            }
            Ok(())
        });
        let frames = Frames::default();
        frames.register("app", ch);
        frames.push("app", vec![1], 1, 1, 1);
        std::thread::sleep(Duration::from_millis(50));
        for seq in 2..=6u64 {
            frames.push("app", vec![seq as u8], 1, 1, seq);
        }
        let mut got = Vec::new();
        while let Ok(seq) = rx.recv_timeout(Duration::from_millis(600)) {
            got.push(seq);
        }
        assert_eq!(
            got,
            vec![1, 6],
            "only the newest frame waits behind the one being sent"
        );
    }

    #[test]
    fn the_window_shrinks_only_to_a_work_area_too_small_for_it() {
        // 1920 x 1080 less a 48px taskbar; a 1512 x 982 MacBook less its menu bar (and no Dock).
        assert_eq!(fitted_size(1920.0, 1032.0), None);
        assert_eq!(fitted_size(1512.0, 949.0), None);
        // 1366 x 768 less the taskbar: the width fits, the height does not.
        assert_eq!(fitted_size(1366.0, 720.0), Some((1296.0, 672.0)));
        // A 1280 x 800 Mac less its menu bar and a 70px Dock.
        assert_eq!(fitted_size(1280.0, 697.0), Some((1248.0, 649.0)));
        // Never below the minimum.
        assert_eq!(fitted_size(600.0, 400.0), Some((640.0, 480.0)));
        // The size that fits exactly.
        assert_eq!(
            fitted_size(TAKEOVER_SIZE.0 + 32.0, TAKEOVER_SIZE.1 + 48.0),
            None
        );
    }

    #[test]
    fn labels_and_routes_are_safe() {
        assert_eq!(label("app-kestrel"), "takeover-app-kestrel");
        assert_eq!(label("a b/c"), "takeover-a_b_c");
        assert_eq!(encode("app-1 x"), "app-1%20x");
    }
}
