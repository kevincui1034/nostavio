//! Reaching a host (ported from the GPUI window's `bridge`). The WebSocket lives on a small
//! tokio runtime of its own (two `nv-bridge` threads); `nv_proto::Client` is built on
//! executor-agnostic channels, so Tauri's commands await it from their own runtime.
//!
//! - [`connect_local`]: this PC's host through `host.json`, starting `nostavio-host` from
//!   beside this executable when none answers;
//! - [`find_local`]: one look at `host.json` without starting anything (a host that restarted
//!   writes a new port and token, so the client's own reconnects cannot find it);
//! - [`connect_remote`]: a paired PC with this device's key;
//! - [`pair`]: pair with another PC using its one-time code, store the new key.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use nv_proto::{Auth, Client, ClientOptions, EventStream, LOCAL_ENDPOINT_FILE, LocalEndpoint};

use crate::keyring;

pub type Connected = Result<(Client, EventStream), String>;

/// A finished pairing: the live connection and what to save about the PC.
pub struct Paired {
    pub client: Client,
    pub events: EventStream,
    pub device_id: String,
    /// The PC's own name (from its welcome).
    pub host_name: String,
}

/// The bridge's runtime.
pub fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("nv-bridge")
        .enable_all()
        .build()
}

/// The host data folder: `--data-dir`, else `%LOCALAPPDATA%\Nostavio`.
pub fn data_dir(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    match explicit {
        Some(d) => Ok(d),
        None => directories::BaseDirs::new()
            .map(|b| b.data_local_dir().join("Nostavio"))
            .ok_or_else(|| "No home folder for this user".to_string()),
    }
}

async fn try_endpoint(path: &Path) -> Option<Connected> {
    let ep = LocalEndpoint::read(path).ok()?;
    match Client::connect_with(
        &ep.addr,
        Auth::LocalToken(ep.token),
        ClientOptions::default(),
    )
    .await
    {
        Ok(c) => Some(Ok(c)),
        Err(e) if e.is_fatal() => Some(Err(e.to_string())),
        Err(_) => None, // stale file or host not up yet
    }
}

/// Try this PC's host through `host.json` once, without starting it. `None` while there is no
/// reachable host.
pub async fn find_local(explicit: Option<PathBuf>) -> Option<Connected> {
    let dir = data_dir(explicit).ok()?;
    try_endpoint(&dir.join(LOCAL_ENDPOINT_FILE)).await
}

/// This PC's host; starts `nostavio-host` (detached, no console) if none answers.
pub async fn connect_local(explicit: Option<PathBuf>) -> Connected {
    let dir = data_dir(explicit.clone())?;
    let endpoint = dir.join(LOCAL_ENDPOINT_FILE);
    if let Some(r) = try_endpoint(&endpoint).await {
        return r;
    }
    start_host(explicit)?;
    // Wait for the host to write host.json and accept.
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Some(r) = try_endpoint(&endpoint).await {
            return r;
        }
    }
    Err("The host did not start".into())
}

/// A paired PC. Never fails up front: an unreachable PC shows as reconnecting, a revoked
/// device as closed (both arrive on the event stream).
pub fn connect_remote(
    rt: &tokio::runtime::Handle,
    addr: &str,
    device_id: String,
    key: SigningKey,
) -> (Client, EventStream) {
    Client::spawn(
        rt,
        addr,
        Auth::Device { device_id, key },
        ClientOptions::default(),
    )
}

/// What this window says it is when pairing (port phase A2: a Mac says `Mac`).
pub fn this_device_kind() -> nv_core::DeviceKind {
    if cfg!(target_os = "macos") {
        nv_core::DeviceKind::Mac
    } else if cfg!(windows) {
        nv_core::DeviceKind::Windows
    } else {
        nv_core::DeviceKind::Other
    }
}

/// Pair with another PC using the one-time code shown on it. Waits (up to five minutes) for
/// that PC's user to accept, then stores the device key in this system's key store
/// ([`keyring`]: the Credential Manager on Windows, the login keychain on macOS).
pub async fn pair(addr: String, code: String, device_name: String) -> Result<Paired, String> {
    let key = nv_proto::auth::generate_device_key();
    let auth = Auth::Pair {
        code,
        device_name,
        kind: this_device_kind(),
        key: key.clone(),
    };
    let (client, events) = Client::connect_with(&addr, auth, ClientOptions::default())
        .await
        .map_err(|e| e.to_string())?;
    match client.welcome() {
        Some(w) if w.device_id.is_some() => {
            let device_id = w.device_id.unwrap_or_default();
            match keyring::store(&device_id, &key.to_bytes()) {
                Ok(()) => Ok(Paired {
                    client,
                    events,
                    device_id,
                    host_name: w.host_name,
                }),
                Err(e) => {
                    client.close();
                    Err(format!("Cannot save the key for that PC: {e}"))
                }
            }
        }
        _ => {
            client.close();
            Err("That PC did not give this device an id".into())
        }
    }
}

/// Start `nostavio-host` from beside this executable, detached and without a console window.
fn start_host(data_dir: Option<PathBuf>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let host = exe.with_file_name(if cfg!(windows) {
        "nostavio-host.exe"
    } else {
        "nostavio-host"
    });
    if !host.exists() {
        return Err(format!("{} not found", host.display()));
    }
    let mut cmd = std::process::Command::new(host);
    if let Some(d) = data_dir {
        cmd.arg("--data-dir").arg(d);
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    // Unix (port phase A2, audit site 20): a process group of its own, so a signal to the
    // window's group (its terminal closing, Ctrl+C on `nostavio`) does not reach the host.
    // Type-checked for macOS; unverified on a Mac.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot start the host: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_window_pairs_as_its_own_system() {
        let want = if cfg!(target_os = "macos") {
            nv_core::DeviceKind::Mac
        } else if cfg!(windows) {
            nv_core::DeviceKind::Windows
        } else {
            nv_core::DeviceKind::Other
        };
        assert_eq!(this_device_kind(), want);
    }
}
