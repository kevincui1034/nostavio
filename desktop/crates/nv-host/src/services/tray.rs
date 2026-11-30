//! The tray icon, owned by the host (GPUI has none): Open Nostavio, Pause queue / Resume queue,
//! Quit. It runs on its own thread with a Win32 message loop; menu clicks are read on that
//! thread after each dispatched message, and anything touching the host runs on the tokio
//! runtime that started it.
//!
//! - Open Nostavio: brings an open Nostavio window to the front, else starts `nostavio.exe`
//!   from beside this binary (with `--data-dir` when the host uses a non-default folder).
//! - Pause queue / Resume queue: `Queue::set_paused`; the label follows the queue's state.
//! - Quit: sends `true` on the quit switch; `main` shuts the host down cleanly.
//!
//! The icon is drawn in code: an ivory (#f7f5ee) rounded square with a faint ink edge and an
//! ink (#152d3b) "N" on it, so it shows on a dark taskbar as well as a light one; drawn at 16, 24
//! and 32 px (the size nearest above the system's small-icon size is used), anti-aliased by 4x4
//! supersampling. No tray in `--demo`, with `--no-tray`, or under tests
//! (only `main` starts it).
//!
//! Owner: nv-host.

use std::sync::Arc;

use crate::ctx::HostCtx;

/// Keeps the tray icon alive; dropping it removes the icon and ends its thread.
pub struct TrayHandle {
    #[cfg(windows)]
    thread_id: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        #[cfg(windows)]
        imp::post_quit(self.thread_id);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// Ink, the theme's text colour.
pub const INK: [u8; 3] = [0x15, 0x2d, 0x3b];
/// Ivory, the theme's window colour: the tile behind the glyph, so the icon shows on a dark
/// taskbar as well as a light one.
pub const IVORY: [u8; 3] = [0xf7, 0xf5, 0xee];
/// The sizes the icon is drawn at (small-icon sizes at 100%, 150% and 200% scale).
pub const ICON_SIZES: [u32; 3] = [16, 24, 32];
pub const ICON_SIZE: u32 = 32;

/// The drawn size for a small-icon metric (`SM_CXSMICON`): the smallest drawn size at least
/// that large (Windows scales down more cleanly than up), else the largest.
pub fn icon_size_for(metric: u32) -> u32 {
    ICON_SIZES
        .iter()
        .copied()
        .find(|s| *s >= metric)
        .unwrap_or(ICON_SIZE)
}

/// The tray icon's pixels (RGBA, `size` square, not premultiplied): an ivory rounded square
/// with a faint ink edge (so it also reads on a light taskbar) and the ink "N" on it,
/// anti-aliased by 4x4 supersampling.
pub fn icon_rgba_sized(size: u32) -> Vec<u8> {
    let n = size.max(1) as usize;
    let s = n as f32;
    // The tile: the whole canvas, corners rounded.
    let radius = s * 0.22;
    let edge = (s / 16.0).max(1.0);
    let in_tile = |x: f32, y: f32, inset: f32| -> bool {
        let (lo, hi) = (inset, s - inset);
        if x < lo || x >= hi || y < lo || y >= hi {
            return false;
        }
        let r = (radius - inset).max(0.0);
        let cx = x.clamp(lo + r, hi - r);
        let cy = y.clamp(lo + r, hi - r);
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    };
    // The glyph box and stroke, as fractions of the size (the 32 px proportions).
    let (left, right, top, bottom) = (s * 0.25, s * 0.75, s * 0.2, s * 0.8);
    let stem = (s * 0.14).max(2.0);
    let in_glyph = |x: f32, y: f32| -> bool {
        if !(top..bottom).contains(&y) || !(left..right).contains(&x) {
            return false;
        }
        if x < left + stem || x >= right - stem {
            return true; // the two stems
        }
        // The diagonal from the top of the left stem to the bottom of the right stem.
        let t = (y - top) / (bottom - top);
        let cx = left + stem * 0.5 + t * (right - left - stem);
        (x - cx).abs() < stem * 0.62
    };
    const SS: usize = 4;
    let mut px = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            // Premultiplied sums over the subsamples.
            let (mut r, mut g, mut b, mut a) = (0f32, 0f32, 0f32, 0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = x as f32 + (sx as f32 + 0.5) / SS as f32;
                    let fy = y as f32 + (sy as f32 + 0.5) / SS as f32;
                    if !in_tile(fx, fy, 0.0) {
                        continue;
                    }
                    let (c, alpha) = if in_glyph(fx, fy) {
                        (INK, 1.0)
                    } else if in_tile(fx, fy, edge) {
                        (IVORY, 1.0)
                    } else {
                        // The edge ring: ivory with a little ink.
                        (mix(IVORY, INK, 0.35), 1.0)
                    };
                    r += f32::from(c[0]) * alpha;
                    g += f32::from(c[1]) * alpha;
                    b += f32::from(c[2]) * alpha;
                    a += alpha;
                }
            }
            let i = (y * n + x) * 4;
            if a > 0.0 {
                px[i] = (r / a).round() as u8;
                px[i + 1] = (g / a).round() as u8;
                px[i + 2] = (b / a).round() as u8;
                px[i + 3] = ((a / (SS * SS) as f32) * 255.0).round() as u8;
            }
        }
    }
    px
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (f32::from(x) * (1.0 - t) + f32::from(y) * t).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// The icon at [`ICON_SIZE`].
pub fn icon_rgba() -> Vec<u8> {
    icon_rgba_sized(ICON_SIZE)
}

/// Show the tray icon. `None` when there is no desktop session or the icon cannot be made.
/// Picking Quit sends `true` on `quit`.
pub fn start(ctx: &Arc<HostCtx>, quit: tokio::sync::watch::Sender<bool>) -> Option<TrayHandle> {
    #[cfg(windows)]
    {
        imp::start(ctx, quit)
    }
    #[cfg(not(windows))]
    {
        let _ = (ctx, quit);
        None
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::sync::Arc;
    use std::sync::mpsc;

    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIconBuilder};
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, EnumWindows, GetMessageW, GetSystemMetrics, GetWindowTextW, IsIconic,
        IsWindowVisible, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SM_CXSMICON,
        SW_RESTORE, SetForegroundWindow, ShowWindow, TranslateMessage, WM_QUIT, WM_USER,
    };

    use super::{TrayHandle, icon_rgba_sized, icon_size_for};
    use crate::ctx::HostCtx;

    pub(super) fn post_quit(thread_id: u32) {
        // SAFETY: posting a message to a thread id; fails harmlessly if the thread is gone.
        unsafe {
            PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
        }
    }

    pub(super) fn start(
        ctx: &Arc<HostCtx>,
        quit: tokio::sync::watch::Sender<bool>,
    ) -> Option<TrayHandle> {
        let rt = tokio::runtime::Handle::try_current().ok()?;
        let ctx = ctx.clone();
        let (ready_tx, ready_rx) = mpsc::channel::<Option<u32>>();
        let join = std::thread::Builder::new()
            .name("nv-tray".into())
            .spawn(move || run(ctx, rt, quit, ready_tx))
            .ok()?;
        match ready_rx.recv() {
            Ok(Some(thread_id)) => Some(TrayHandle {
                thread_id,
                join: Some(join),
            }),
            _ => {
                let _ = join.join();
                None
            }
        }
    }

    fn run(
        ctx: Arc<HostCtx>,
        rt: tokio::runtime::Handle,
        quit: tokio::sync::watch::Sender<bool>,
        ready: mpsc::Sender<Option<u32>>,
    ) {
        // SAFETY: plain Win32 calls on this thread; `msg` is a valid out-pointer.
        let thread_id = unsafe {
            let mut msg: MSG = std::mem::zeroed();
            // Creates this thread's message queue so PostThreadMessageW reaches it.
            PeekMessageW(
                &mut msg,
                std::ptr::null_mut(),
                WM_USER,
                WM_USER,
                PM_NOREMOVE,
            );
            GetCurrentThreadId()
        };
        let open = MenuItem::new("Open Nostavio", true, None);
        let pause = MenuItem::new(pause_label(&ctx), true, None);
        let quit_item = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        let built = menu
            .append(&open)
            .and_then(|_| menu.append(&pause))
            .and_then(|_| menu.append(&PredefinedMenuItem::separator()))
            .and_then(|_| menu.append(&quit_item));
        if built.is_err() {
            tracing::warn!("cannot build the tray menu");
            let _ = ready.send(None);
            return;
        }
        // SAFETY: a plain metric query.
        let metric = unsafe { GetSystemMetrics(SM_CXSMICON) };
        let size = icon_size_for(u32::try_from(metric).unwrap_or(0));
        let icon = match Icon::from_rgba(icon_rgba_sized(size), size, size) {
            Ok(i) => i,
            Err(e) => {
                tracing::warn!("cannot make the tray icon: {e}");
                let _ = ready.send(None);
                return;
            }
        };
        let tray = match TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Nostavio")
            .with_icon(icon)
            .build()
        {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("cannot show the tray icon: {e}");
                let _ = ready.send(None);
                return;
            }
        };
        let _ = ready.send(Some(thread_id));
        tracing::info!("tray icon shown");

        let menu_events = MenuEvent::receiver();
        loop {
            // SAFETY: standard message loop on the thread that owns the tray window.
            let got = unsafe {
                let mut msg: MSG = std::mem::zeroed();
                let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
                if r > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                r
            };
            if got <= 0 {
                break; // WM_QUIT or an error
            }
            while let Ok(ev) = menu_events.try_recv() {
                if ev.id == *open.id() {
                    let ctx = ctx.clone();
                    rt.spawn_blocking(move || open_window(&ctx));
                } else if ev.id == *pause.id() {
                    let paused = !ctx.services.queue.is_paused();
                    let c = ctx.clone();
                    rt.spawn(async move { c.services.queue.set_paused(&c, paused) });
                    pause.set_text(if paused {
                        "Resume queue"
                    } else {
                        "Pause queue"
                    });
                } else if ev.id == *quit_item.id() {
                    tracing::info!("Quit from the tray");
                    let _ = quit.send(true);
                }
            }
            pause.set_text(pause_label(&ctx));
        }
        drop(tray);
    }

    fn pause_label(ctx: &HostCtx) -> &'static str {
        if ctx.services.queue.is_paused() {
            "Resume queue"
        } else {
            "Pause queue"
        }
    }

    /// Bring an open Nostavio window forward, or start the window program.
    fn open_window(ctx: &HostCtx) {
        if focus_existing() {
            return;
        }
        let Ok(me) = std::env::current_exe() else {
            return;
        };
        let exe = me.with_file_name("nostavio.exe");
        if !exe.is_file() {
            tracing::warn!("nostavio.exe is not beside the host; cannot open the window");
            return;
        }
        let mut cmd = std::process::Command::new(exe);
        let default = crate::paths::default_data_dir().ok();
        if default.as_deref() != Some(ctx.data.root.as_path()) {
            cmd.arg("--data-dir").arg(&ctx.data.root);
        }
        if let Err(e) = cmd.spawn() {
            tracing::warn!("cannot start the window: {}", e.kind());
        }
    }

    fn is_main_window(title: &str) -> bool {
        title == "Nostavio" || (title.starts_with("Nostavio · ") && !title.ends_with("Takeover"))
    }

    unsafe extern "system" fn each_window(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
        let mut buf = [0u16; 256];
        // SAFETY: `buf` holds 256 u16s; `lparam` is the `*mut HWND` passed to EnumWindows.
        unsafe {
            let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if n > 0 && IsWindowVisible(hwnd) != 0 {
                let len = usize::try_from(n).unwrap_or(0).min(buf.len());
                let title = String::from_utf16_lossy(&buf[..len]);
                if is_main_window(&title) {
                    *(lparam as *mut HWND) = hwnd;
                    return 0;
                }
            }
        }
        1
    }

    fn focus_existing() -> bool {
        let mut found: HWND = std::ptr::null_mut();
        // SAFETY: the callback writes at most one HWND into `found`, which outlives the call.
        unsafe {
            EnumWindows(Some(each_window), &mut found as *mut HWND as LPARAM);
            if found.is_null() {
                return false;
            }
            if IsIconic(found) != 0 {
                ShowWindow(found, SW_RESTORE);
            }
            SetForegroundWindow(found);
        }
        true
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn window_titles() {
            assert!(super::is_main_window("Nostavio"));
            assert!(super::is_main_window("Nostavio · STUDIO-PC"));
            assert!(!super::is_main_window("Nostavio · Fernway · Takeover"));
            assert!(!super::is_main_window("Notepad"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_an_ink_glyph_on_an_ivory_tile_at_every_size() {
        for size in ICON_SIZES {
            let px = icon_rgba_sized(size);
            let n = size as usize;
            assert_eq!(px.len(), n * n * 4);
            let at = |x: usize, y: usize| {
                let i = (y * n + x) * 4;
                [px[i], px[i + 1], px[i + 2], px[i + 3]]
            };
            assert_eq!(at(0, 0)[3], 0, "{size}: the rounded corner is transparent");
            // The tile is opaque ivory away from the glyph and the edge.
            let tile = at(n / 2, n / 10 + 1);
            assert_eq!(tile[3], 255, "{size}");
            assert_eq!(tile[..3], IVORY, "{size}");
            // The stems and the diagonal are opaque ink.
            let stem_x = (n as f32 * 0.25 + (n as f32 * 0.14).max(2.0) / 2.0) as usize;
            assert_eq!(
                at(stem_x, n / 2),
                [INK[0], INK[1], INK[2], 255],
                "{size}: left stem"
            );
            assert_eq!(
                at(n - 1 - stem_x, n / 2),
                [INK[0], INK[1], INK[2], 255],
                "{size}"
            );
            // Every opaque pixel is either ink, ivory or a blend of the two: never black or
            // transparent-looking, so it reads on a dark taskbar.
            let lum = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
            let ivory_px = px
                .chunks(4)
                .filter(|p| p[3] == 255 && p[..3] == IVORY)
                .count();
            assert!(ivory_px > n * n / 3, "{size}: mostly ivory");
            assert!(
                px.chunks(4).all(|p| p[3] == 0
                    || lum([p[0], p[1], p[2], p[3]]) >= lum([INK[0], INK[1], INK[2], 0]))
            );
        }
        assert_eq!(icon_rgba().len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
    }

    #[test]
    fn icon_size_follows_the_small_icon_metric() {
        assert_eq!(icon_size_for(16), 16);
        assert_eq!(icon_size_for(20), 24);
        assert_eq!(icon_size_for(24), 24);
        assert_eq!(icon_size_for(32), 32);
        assert_eq!(icon_size_for(40), 32);
        assert_eq!(icon_size_for(0), 16);
    }
}
