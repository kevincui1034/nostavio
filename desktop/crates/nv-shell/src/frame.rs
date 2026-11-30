//! Round 4 (`nostavio-port-fixes.md` §2.4, §5): the main and takeover windows are frameless.
//! The page draws the title bar and its three controls (minimise, maximise or restore, close);
//! the system keeps the resize edges, the shadow, the rounded corners on Windows 11 and
//! Win+arrow snapping (`decorations(false)` with `shadow(true)`). On macOS (port phase A2) the
//! system draws the frame and its traffic lights instead ([`apply`]).
//!
//! The page may use exactly the window calls that needs, granted to those two windows by
//! `capabilities/frame.json` (`FRAME_PERMISSIONS`, tested); the maximised-state change event is an
//! event listen (`window.json`'s `core:event:allow-listen`).

use tauri::{Manager, Runtime, WebviewWindowBuilder};

/// The window permissions the page holds in the main and takeover windows, and no others
/// (checked against the capability files by the tests below).
#[cfg(test)]
const FRAME_PERMISSIONS: [&str; 6] = [
    "core:window:allow-start-dragging",
    // A double-click on a `data-tauri-drag-region` toggles maximise through this command.
    "core:window:allow-internal-toggle-maximize",
    "core:window:allow-minimize",
    "core:window:allow-toggle-maximize",
    "core:window:allow-close",
    "core:window:allow-is-maximized",
];

/// The window's frame. Windows (and Linux): no system title bar; the system shadow (and with it
/// the resize border and rounded corners); resizable. The caller keeps its own size and minimum
/// size.
///
/// macOS (port phase A2, audit site 24): the system frame with its title bar as a transparent
/// overlay and no title, so the native traffic lights show over the page's own bar; the page
/// draws no window controls there and leaves 78px (`--traffic-lights-inset`) free at the left of its bar
/// (`boot.platform` is `macos`). The lights are placed at [`TRAFFIC_LIGHTS`], centred in the
/// page's 64px bar. Type-checked for macOS (these builder methods exist only there); unverified
/// on a Mac.
pub fn apply<'a, R: Runtime, M: Manager<R>>(
    b: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    #[cfg(target_os = "macos")]
    {
        b.decorations(true)
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true)
            .traffic_light_position(tauri::LogicalPosition::new(
                TRAFFIC_LIGHTS.0,
                TRAFFIC_LIGHTS.1,
            ))
            .resizable(true)
    }
    #[cfg(not(target_os = "macos"))]
    {
        b.decorations(false).shadow(true).resizable(true)
    }
}

/// The page leaves this much room (logical px) at the left of its bars for the traffic lights
/// (`ui/src/theme/tokens.css` `--traffic-lights-inset`; the test below holds them together).
#[cfg(test)]
const TRAFFIC_LIGHTS_INSET: f64 = 78.0;

/// Where the first traffic light sits (logical px from the window's top left): 16px in, and
/// about centred in the 64px bar (the buttons are about 14px tall). Unverified on a Mac.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const TRAFFIC_LIGHTS: (f64, f64) = (16.0, 25.0);

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::FRAME_PERMISSIONS;

    const CAPABILITIES: [(&str, &str); 4] = [
        ("window", include_str!("../capabilities/window.json")),
        ("main", include_str!("../capabilities/main.json")),
        ("takeover", include_str!("../capabilities/takeover.json")),
        ("frame", include_str!("../capabilities/frame.json")),
    ];

    fn strings(v: &Value) -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn the_frame_capability_grants_exactly_the_window_controls() {
        let frame: Value = serde_json::from_str(CAPABILITIES[3].1).unwrap();
        assert_eq!(frame["identifier"], "frame");
        assert_eq!(frame["local"], true);
        assert_eq!(strings(&frame["windows"]), ["main", "takeover-*"]);
        let got: BTreeSet<String> = strings(&frame["permissions"]).into_iter().collect();
        let want: BTreeSet<String> = FRAME_PERMISSIONS.iter().map(|s| s.to_string()).collect();
        assert_eq!(got, want);
        assert_eq!(
            strings(&frame["permissions"]).len(),
            FRAME_PERMISSIONS.len()
        );
    }

    #[test]
    fn no_capability_grants_any_other_window_permission() {
        let allowed: BTreeSet<&str> = FRAME_PERMISSIONS.into_iter().collect();
        for (name, text) in CAPABILITIES {
            let cap: Value = serde_json::from_str(text).unwrap();
            for p in strings(&cap["permissions"]) {
                if p.starts_with("core:window:") || p.starts_with("core:webview:") {
                    assert!(allowed.contains(p.as_str()), "{name} grants {p}");
                }
                assert!(!p.starts_with("core:window:default"), "{name} grants {p}");
            }
        }
        // The change event the maximise glyph follows is an event listen.
        let window: Value = serde_json::from_str(CAPABILITIES[0].1).unwrap();
        assert!(strings(&window["permissions"]).contains(&"core:event:allow-listen".to_string()));
    }

    #[test]
    fn the_traffic_lights_fit_in_the_room_the_page_leaves() {
        let tokens = include_str!("../../../ui/src/theme/tokens.css");
        assert!(
            tokens.contains(&format!(
                "--traffic-lights-inset: {}px;",
                super::TRAFFIC_LIGHTS_INSET
            )),
            "tokens.css and frame.rs name the same inset"
        );
        // Three 14px buttons 20px apart from the first one's left edge, then some air.
        let (x, y) = super::TRAFFIC_LIGHTS;
        assert!(x + 2.0 * 20.0 + 14.0 + 4.0 <= super::TRAFFIC_LIGHTS_INSET);
        assert!((y + 7.0 - 32.0).abs() <= 1.0, "centred in the 64px bar");
    }

    #[test]
    fn every_capability_file_is_registered() {
        let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let listed = strings(&conf["app"]["security"]["capabilities"]);
        for (name, _) in CAPABILITIES {
            assert!(listed.contains(&name.to_string()), "{name}");
        }
        assert_eq!(listed.len(), CAPABILITIES.len());
    }
}
