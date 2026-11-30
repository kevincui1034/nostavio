//! Keep the PC awake while the queue runs: a sleeping PC stops everything and the phone cannot
//! wake it. Windows `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)`: the system
//! stays awake, the display may still turn off. The request belongs to the thread that made it,
//! so one dedicated thread, alive for the whole process, makes every call. `set(false)` (idle,
//! and at shutdown) clears it; the OS also clears it when the process exits. macOS (the port):
//! a child `caffeinate -i -w <host pid>` ([`caffeinate_args`]), which also ends with the host.
//!
//! Owner: nv-host.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

#[derive(Default)]
pub struct KeepAwake {
    held: AtomicBool,
    tx: Mutex<Option<mpsc::Sender<bool>>>,
}

impl KeepAwake {
    /// Hold or release the wake request.
    pub fn set(&self, awake: bool) {
        if self.held.swap(awake, Ordering::SeqCst) == awake {
            return;
        }
        let Ok(mut tx) = self.tx.lock() else { return };
        if tx.is_none() {
            if !awake {
                return; // never held
            }
            let (t, rx) = mpsc::channel::<bool>();
            let spawned = std::thread::Builder::new()
                .name("nv-awake".into())
                .spawn(move || {
                    while let Ok(on) = rx.recv() {
                        apply(on);
                    }
                    apply(false);
                });
            if spawned.is_err() {
                tracing::warn!("cannot start the keep-awake thread");
                self.held.store(false, Ordering::SeqCst);
                return;
            }
            *tx = Some(t);
        }
        if let Some(t) = tx.as_ref()
            && t.send(awake).is_err()
        {
            *tx = None;
        }
        tracing::info!(awake, "keep-awake");
    }

    /// The wake request is held.
    pub fn is_held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn apply(on: bool) {
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };
    let flags = if on {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: takes flags by value and only changes this thread's execution state.
    let previous = unsafe { SetThreadExecutionState(flags) };
    if previous == 0 {
        tracing::warn!("SetThreadExecutionState failed");
    }
}

/// `caffeinate`'s arguments: prevent idle sleep (`-i`, the display may still sleep, as on
/// Windows) for as long as process `pid` (the host) lives (`-w`), so it ends with the host even
/// when the host is killed.
pub fn caffeinate_args(pid: u32) -> [String; 3] {
    ["-i".into(), "-w".into(), pid.to_string()]
}

/// macOS (the port): a child `/usr/bin/caffeinate -i -w <host pid>` while held; killed when
/// released. Unverified on a Mac.
#[cfg(target_os = "macos")]
fn apply(on: bool) {
    use std::process::{Child, Command, Stdio};
    static CHILD: std::sync::Mutex<Option<Child>> = std::sync::Mutex::new(None);
    let Ok(mut slot) = CHILD.lock() else { return };
    if let Some(mut c) = slot.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    if on {
        match Command::new("/usr/bin/caffeinate")
            .args(caffeinate_args(std::process::id()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => *slot = Some(c),
            Err(e) => tracing::warn!("cannot start caffeinate: {}", e.kind()),
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn apply(_on: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_and_release() {
        let k = KeepAwake::default();
        assert!(!k.is_held());
        k.set(false);
        assert!(!k.is_held());
        k.set(true);
        k.set(true);
        assert!(k.is_held());
        k.set(false);
        assert!(!k.is_held());
    }

    #[test]
    fn caffeinate_follows_the_host() {
        assert_eq!(caffeinate_args(4242), ["-i", "-w", "4242"]);
    }
}
