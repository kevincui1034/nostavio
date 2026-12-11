//! `nostavio`: the window. Tauri 2 around the React UI in `desktop/ui`; a client of the host.
//!
//! ```text
//! nostavio                           attach to this PC's host (starts it if needed)
//! nostavio --data-dir <dir>          ... using that data folder's host.json
//! nostavio --connect <addr>          a paired PC with that address
//! nostavio --demo [--<flag> <value>] fictional demo data in the page, no host; other flags
//!                                    reach the page as demo state flags (`--state needs`)
//! ```
//!
//! The bridge contract (design spec section 4) is in [`commands`]; the connection in
//! [`state`]; terminals in [`term`]; the takeover window in [`takeover`]; files and links in
//! [`files`].
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod commands;
mod files;
mod frame;
mod hosts;
mod keyring;
mod relaunch;
mod state;
mod takeover;
mod term;
mod updates;

use std::collections::BTreeMap;
use std::path::PathBuf;

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

use crate::hosts::ActiveHost;
use crate::state::Shell;

/// The main window's label.
pub const MAIN: &str = "main";

/// The main window's first route: Home. The window cannot tell a returning user from a new one
/// before the host answers, so the page decides once the host's status is in: a PC whose first
/// run is not finished goes on to boarding (`ui/src/home/landing.ts`). Only an empty hash takes
/// this route, so a reload keeps the place it was on; the takeover window names its own.
pub const MAIN_ROUTE: &str = "#/home";

const USAGE: &str = "\
nostavio [--demo] [--connect <addr>] [--data-dir <dir>] [--<flag> <value>]

  --demo              fictional demo data in the page, no host
  --connect <addr>    a paired PC (host:port)
  --data-dir <dir>    this PC's host data folder (default %LOCALAPPDATA%\\Nostavio)
  --<flag> [value]    with --demo: the page's demo state flags (see desktop/ui/README.md)";

#[derive(Debug, Default)]
struct Args {
    demo: bool,
    connect: Option<String>,
    data_dir: Option<PathBuf>,
    /// Flags the window does not know, for the page (demo states).
    flags: BTreeMap<String, String>,
}

/// Parse the command line. Unknown `--flags` never fail: they go into `flags`.
fn parse_args(raw: impl IntoIterator<Item = String>) -> anyhow::Result<Option<Args>> {
    let mut args = Args::default();
    let mut it = raw.into_iter().peekable();
    while let Some(a) = it.next() {
        let Some(name) = a.strip_prefix("--") else {
            anyhow::bail!("unexpected argument `{a}`\n\n{USAGE}");
        };
        let (name, inline) = match name.split_once('=') {
            Some((n, v)) => (n.to_string(), Some(v.to_string())),
            None => (name.to_string(), None),
        };
        match name.as_str() {
            "help" | "h" => return Ok(None),
            "demo" => args.demo = true,
            "connect" | "data-dir" => {
                let value = inline.or_else(|| {
                    if it.peek().is_some_and(|n| !n.starts_with("--")) {
                        it.next()
                    } else {
                        None
                    }
                });
                let Some(v) = value else {
                    anyhow::bail!("--{name} needs a value\n\n{USAGE}");
                };
                if name == "connect" {
                    args.connect = Some(v);
                } else {
                    args.data_dir = Some(PathBuf::from(v));
                }
            }
            _ => {
                let v = inline
                    .or_else(|| {
                        if it.peek().is_some_and(|n| !n.starts_with("--")) {
                            it.next()
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default();
                args.flags.insert(name, v);
            }
        }
    }
    Ok(Some(args))
}

/// The system this window runs on, for the page (`boot.platform`): its frame (macOS: the native
/// traffic lights, no drawn controls), keys (Cmd or Ctrl) and shortcut labels.
pub const PLATFORM: &str = if cfg!(target_os = "macos") {
    "macos"
} else if cfg!(windows) {
    "windows"
} else {
    "linux"
};

/// Runs before the page's own scripts in every window: tells the page which transport to use
/// (`demo`), its window label, a route to open, the system it runs on, and demo flags. Nothing
/// secret goes here.
pub fn boot_script(
    demo: bool,
    label: &str,
    route: Option<&str>,
    flags: &[(String, String)],
) -> String {
    let boot = serde_json::json!({
        "demo": demo,
        "label": label,
        "route": route,
        "platform": PLATFORM,
        "flags": flags.iter().cloned().collect::<BTreeMap<_, _>>(),
    });
    format!(
        "Object.defineProperty(window, '__NOSTAVIO__', {{ value: Object.freeze({boot}), writable: false }});"
    )
}

/// WebView2 keeps rendering a minimised window (the page stays `visible`, so every animation
/// and frame loop keeps running). Its guidance is for the host to make the controller invisible
/// while minimised: the page then reads `hidden`, frames and timers stop, and it all resumes on
/// restore. Called on every resize (minimise and restore both resize). Elsewhere nothing is done:
/// WKWebView is expected to report `hidden` for a minimised window by itself (unverified on a
/// Mac; port phase B checks it).
#[allow(unsafe_code)] // One COM call on the WebView2 controller (no pointers of ours).
pub fn follow_minimise(window: &tauri::WebviewWindow) {
    let visible = !window.is_minimized().unwrap_or(false);
    #[cfg(windows)]
    {
        let _ = window.with_webview(move |w| {
            // SAFETY: a plain COM call on the controller Tauri hands us, on its own thread.
            unsafe {
                let _ = w.controller().SetIsVisible(visible);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = visible;
}

/// Which host to start on: `--connect <addr>` picks a saved PC with that address; otherwise
/// this PC.
fn initial_host(args: &Args) -> ActiveHost {
    let Some(addr) = &args.connect else {
        return ActiveHost::ThisPc;
    };
    let wanted = hosts::check_addr(addr).unwrap_or_else(|_| addr.clone());
    hosts::load()
        .into_iter()
        .find(|h| !h.revoked && (h.addr == wanted || &h.addr == addr))
        .map(|h| h.active())
        .unwrap_or_else(|| {
            tracing::warn!("no paired PC at that address; pair it from the host switcher");
            ActiveHost::ThisPc
        })
}

/// Round 5: the host treats this binary's connections as the window (nv-host `server::peer`).
/// These WebView2 variables would let another program of the same user start it with its page
/// open to remote control (remote debugging, a script debugger, another browser build or
/// profile), so they are cleared before the webview starts. Defence in depth only: a program
/// of the same user can still automate the window itself.
const WEBVIEW2_OVERRIDES: &[&str] = &[
    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
    "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
    "WEBVIEW2_USER_DATA_FOLDER",
    "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
];

/// Debug builds keep these two (the README's live walkthroughs open the page's DevTools port
/// with them, on a profile folder of their own); release builds clear them as well.
const DEBUG_KEEPS: &[&str] = &[
    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
    "WEBVIEW2_USER_DATA_FOLDER",
];

/// The variables cleared at start in this build.
fn cleared_overrides() -> Vec<&'static str> {
    WEBVIEW2_OVERRIDES
        .iter()
        .copied()
        .filter(|n| !(cfg!(debug_assertions) && DEBUG_KEEPS.contains(n)))
        .collect()
}

#[allow(unsafe_code)] // `remove_var`, first thing in `main`, before any other thread exists.
fn clear_webview_overrides() {
    for name in cleared_overrides() {
        if std::env::var_os(name).is_some() {
            // SAFETY: single-threaded here (called before logging, Tauri or any runtime).
            unsafe { std::env::remove_var(name) };
        }
    }
}

fn main() -> anyhow::Result<()> {
    clear_webview_overrides();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let Some(args) = parse_args(std::env::args().skip(1))? else {
        eprintln!("{USAGE}");
        return Ok(());
    };
    let host = initial_host(&args);
    let flags: Vec<(String, String)> = args.flags.clone().into_iter().collect();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // In-app updates: driven only by the shell's own `update_*` commands (`updates.rs`);
        // no `updater:*` permission reaches the page.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::host_call,
            commands::host_state,
            commands::host_list,
            commands::host_switch,
            commands::host_forget,
            commands::host_pair,
            commands::host_pair_cancel,
            commands::pick_file,
            commands::pick_files,
            commands::open_pdf,
            commands::open_path,
            commands::open_url,
            commands::save_file,
            commands::term_attach,
            commands::term_detach,
            commands::takeover_open,
            commands::takeover_frames,
            commands::update_state,
            commands::update_check,
            commands::update_download,
            commands::update_cancel,
            commands::update_install,
        ])
        .setup(move |app| {
            let shell = Shell::new(app.handle().clone(), args.demo, args.data_dir.clone())?;
            // H9f: PDFs an earlier run left in the window's temp folder go at start.
            files::clear_stale(shell.files.out_dir(), files::STALE_AFTER);
            app.manage(shell.clone());
            app.manage(std::sync::Arc::new(updates::Updates::new(app.handle())));
            // Round 4: frameless; the page draws the title bar (`frame`; macOS: the system
            // frame with the traffic lights over the page's bar).
            let main = frame::apply(WebviewWindowBuilder::new(
                app,
                MAIN,
                WebviewUrl::App("index.html".into()),
            ))
            .title("Nostavio")
            .inner_size(1440.0, 900.0)
            .min_inner_size(1100.0, 700.0)
            .center()
            .initialization_script(boot_script(args.demo, MAIN, Some(MAIN_ROUTE), &flags))
            .build()?;
            // Closing the main window hands back any takeover and closes it: the app exits.
            let shell_close = shell.clone();
            let main_seen = main.clone();
            main.on_window_event(move |event| match event {
                tauri::WindowEvent::Destroyed => {
                    takeover::close_all(&shell_close);
                    // H9f: the PDFs this window wrote go with it.
                    shell_close.files.remove_written();
                }
                tauri::WindowEvent::Resized(_) => follow_minimise(&main_seen),
                _ => {}
            });
            shell.switch(host.clone());
            Ok(())
        })
        .run(tauri::generate_context!())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Args {
        parse_args(s.split_whitespace().map(String::from))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    #[test]
    fn known_and_unknown_flags() {
        let a = parse("--demo --state needs --needs=budget,consent --solo --data-dir C:\\tmp\\x");
        assert!(a.demo);
        assert_eq!(a.data_dir, Some(PathBuf::from("C:\\tmp\\x")));
        assert_eq!(a.flags.get("state").map(String::as_str), Some("needs"));
        assert_eq!(
            a.flags.get("needs").map(String::as_str),
            Some("budget,consent")
        );
        assert_eq!(a.flags.get("solo").map(String::as_str), Some(""));
        assert!(parse_args(["--connect".to_string()]).is_err());
        assert!(parse_args(["stray".to_string()]).is_err());
        assert!(matches!(parse_args(["--help".to_string()]), Ok(None)));
    }

    #[test]
    fn the_boot_script_carries_no_secrets_and_is_valid_json() {
        let s = boot_script(
            true,
            "main",
            Some("#/deck"),
            &[("state".into(), "needs".into())],
        );
        assert!(s.contains("\"demo\":true"));
        assert!(s.contains("\"route\":\"#/deck\""));
        assert!(!s.to_lowercase().contains("token"));
    }

    #[test]
    fn the_page_is_told_the_system_it_runs_on() {
        let s = boot_script(false, MAIN, Some(MAIN_ROUTE), &[]);
        let want = if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(windows) {
            "windows"
        } else {
            "linux"
        };
        assert_eq!(PLATFORM, want);
        assert!(s.contains(&format!("\"platform\":\"{want}\"")), "{s}");
    }

    #[test]
    fn the_main_window_lands_on_home() {
        assert_eq!(MAIN_ROUTE, "#/home");
        let s = boot_script(false, MAIN, Some(MAIN_ROUTE), &[]);
        assert!(s.contains("\"route\":\"#/home\""), "{s}");
        assert!(s.contains("\"label\":\"main\""), "{s}");
        // The takeover window keeps naming its own route.
        let t = boot_script(false, "takeover-app-x", Some("#/takeover/app-x"), &[]);
        assert!(t.contains("\"route\":\"#/takeover/app-x\""), "{t}");
    }

    #[test]
    fn the_webview_switches_that_open_the_page_to_control_are_cleared() {
        for name in [
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
            "WEBVIEW2_USER_DATA_FOLDER",
        ] {
            assert!(WEBVIEW2_OVERRIDES.contains(&name), "{name}");
        }
        // Always cleared; the two a live walkthrough needs are kept in debug builds only.
        let cleared = cleared_overrides();
        for name in [
            "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
            "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
        ] {
            assert!(cleared.contains(&name), "{name}");
        }
        for name in DEBUG_KEEPS {
            assert_eq!(cleared.contains(name), !cfg!(debug_assertions), "{name}");
        }
    }
}
