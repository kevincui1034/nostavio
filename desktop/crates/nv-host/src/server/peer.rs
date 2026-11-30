//! Round 5 (`nostavio-chat-permissions.md` §5): is a local-token connection the window?
//!
//! The local token in `host.json` is readable by every process of the same user,
//! including a chat's Claude session and anything it starts. So the token alone no longer
//! makes a connection the window. At `hello`, the host looks at the other end of the loopback
//! connection: the process that owns the client's TCP port (`GetExtendedTcpTable`), and that
//! process's executable (`QueryFullProcessImageNameW`). The connection is the bridge
//! ([`Principal::Local`]) when that executable is the `nostavio` window binary beside this host
//! (`nostavio.exe` in the host's own folder, compared after resolving both paths), or when the
//! client is this host process itself (in-process clients: the host's own tests). Otherwise it
//! is [`Principal::BareLocal`]: as the window for everything except `rpc::BRIDGE_ONLY` and
//! `rpc::BRIDGE_ONLY_EXTRA`.
//!
//! What this stops: a script or program a chat starts (`curl`, `node`, `python`, `pwsh`...)
//! that read the token, approving a submission, switching a site to automatic, changing what
//! Claude may do, answering its own permission cards, approving a batch, or pairing a device of
//! its own. What it does NOT stop: another program running as the same user can still drive the
//! real window (UI automation, input injection, attaching to or injecting into the window's
//! process, replacing `nostavio.exe` where the install folder is writable by the user, or
//! starting the window with debugging switches; the window clears the WebView2 ones it knows
//! at start). This is defence in depth on top of the deny rules and the ask-by-default of the
//! settings document, not a boundary between processes of one user.
//!
//! Tests: [`set_bridge_check`] (debug builds only) makes a data folder's host treat every
//! local-token connection as the bridge ([`BridgeCheck::TrustAll`]) or as bare
//! ([`BridgeCheck::TrustNone`]). `main.rs` never calls it.
//!
//! macOS (port phase A2): the same property through libproc, in [`macos`] (stricter in one
//! way: the client socket must have exactly one holder and no other reference). Path-based
//! only until phase B adds a code-signature check, as on Windows today. Type-checked for
//! macOS, its pure parts tested on Windows; unverified on a Mac. Linux and every other system
//! still take no local-token connection for the window.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use crate::ctx::Principal;

mod macos;

/// How a host tells the window apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BridgeCheck {
    /// The peer process's executable (every real host).
    #[default]
    PeerProcess,
    /// Tests only: every local-token connection is the bridge.
    TrustAll,
    /// Tests only: no local-token connection is the bridge.
    TrustNone,
}

#[cfg(debug_assertions)]
static OVERRIDES: std::sync::Mutex<Option<std::collections::HashMap<PathBuf, BridgeCheck>>> =
    std::sync::Mutex::new(None);

/// Debug builds only: how the host on `data_dir` recognises the window (call before `start`).
#[cfg(debug_assertions)]
pub fn set_bridge_check(data_dir: &Path, check: BridgeCheck) {
    if let Ok(mut map) = OVERRIDES.lock() {
        map.get_or_insert_with(std::collections::HashMap::new)
            .insert(data_dir.to_path_buf(), check);
    }
}

/// The check for a data folder (always [`BridgeCheck::PeerProcess`] in release builds).
pub fn bridge_check(data_dir: &Path) -> BridgeCheck {
    #[cfg(debug_assertions)]
    {
        if let Ok(map) = OVERRIDES.lock()
            && let Some(c) = map.as_ref().and_then(|m| m.get(data_dir))
        {
            return *c;
        }
    }
    let _ = data_dir;
    BridgeCheck::PeerProcess
}

/// The window binary this host trusts: `nostavio.exe` beside the host's own executable.
pub fn window_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.with_file_name(if cfg!(windows) {
        "nostavio.exe"
    } else {
        "nostavio"
    }))
}

/// The same file, after resolving both paths (case-insensitive on Windows). On Unix the
/// resolved files' device and inode are compared too, so a path spelt in another case on a
/// case-insensitive APFS volume still names the same file.
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => {
            #[cfg(windows)]
            {
                x.to_string_lossy().to_lowercase() == y.to_string_lossy().to_lowercase()
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                x == y
                    || match (std::fs::metadata(&x), std::fs::metadata(&y)) {
                        (Ok(m), Ok(n)) => m.dev() == n.dev() && m.ino() == n.ino(),
                        _ => false,
                    }
            }
            #[cfg(not(any(windows, unix)))]
            {
                x == y
            }
        }
        _ => false,
    }
}

/// Who a connection that sent the right local token is. `peer` is the client's address,
/// `local` the host's end of the connection.
pub fn classify(data_dir: &Path, peer: SocketAddr, local: SocketAddr) -> Principal {
    match bridge_check(data_dir) {
        BridgeCheck::TrustAll => Principal::Local,
        BridgeCheck::TrustNone => Principal::BareLocal,
        BridgeCheck::PeerProcess => by_peer_process(peer, local),
    }
}

#[cfg(windows)]
fn by_peer_process(peer: SocketAddr, local: SocketAddr) -> Principal {
    let Some(pid) = owning_pid(peer, local) else {
        tracing::info!("the process at the other end of a local connection was not found");
        return Principal::BareLocal;
    };
    if pid == std::process::id() {
        return Principal::Local;
    }
    match (exe_of(pid), window_exe()) {
        (Some(exe), Some(window)) if same_file(&exe, &window) => Principal::Local,
        _ => {
            tracing::info!(
                pid,
                "a local-token connection that is not the window: approvals refused"
            );
            Principal::BareLocal
        }
    }
}

/// macOS: the holder of the client socket through libproc ([`macos`]). Any failure is bare.
///
/// NOTE (phase B): path-based only. The process found is not yet checked against the app's
/// code-signature requirement (that needs a signed build and a Mac), so on macOS this is the
/// same strength as the Windows check: whoever can replace `nostavio` beside the host, or
/// start it with code of their own injected (an unsigned build allows `DYLD_*` variables), is
/// the window.
#[cfg(target_os = "macos")]
fn by_peer_process(peer: SocketAddr, local: SocketAddr) -> Principal {
    let Some(sockets) = macos::sys::tcp_sockets() else {
        tracing::info!("the processes' sockets could not all be read: approvals refused");
        return Principal::BareLocal;
    };
    let owner = macos::owner_of(&sockets, peer, local);
    let principal = macos::principal_for(owner, std::process::id(), |pid| {
        matches!(
            (macos::sys::exe_path(pid), window_exe()),
            (Some(exe), Some(window)) if same_file(&exe, &window)
        )
    });
    if principal != Principal::Local {
        tracing::info!(
            ?owner,
            "a local-token connection that is not the window: approvals refused"
        );
    }
    principal
}

/// Neither Windows nor macOS (never shipped): there is no peer lookup, so no local-token
/// connection is taken for the window. Fails closed.
#[cfg(not(any(windows, target_os = "macos")))]
fn by_peer_process(_peer: SocketAddr, _local: SocketAddr) -> Principal {
    Principal::BareLocal
}

/// The process owning the client end (`peer`) of a TCP connection to `local` (IPv4 only;
/// the loopback listener is `127.0.0.1`).
#[cfg(windows)]
#[allow(unsafe_code)] // Two IP Helper calls into a buffer this function owns and bounds-checks.
pub fn owning_pid(peer: SocketAddr, local: SocketAddr) -> Option<u32> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, TCP_TABLE_OWNER_PID_ALL,
    };
    const AF_INET: u32 = 2;
    const NO_ERROR: u32 = 0;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    /// `MIB_TCPROW_OWNER_PID`: six `u32`s.
    const ROW: usize = 24;

    let (SocketAddr::V4(peer), SocketAddr::V4(local)) = (peer, local) else {
        return None;
    };
    let mut size: u32 = 0;
    // u64 words keep the buffer aligned for the table's u32 fields.
    let mut buf: Vec<u64> = Vec::new();
    let mut ok = false;
    for _ in 0..5 {
        let ptr: *mut core::ffi::c_void = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr().cast()
        };
        // SAFETY: `ptr` is null (size query) or points at `buf`, whose length in bytes is at
        // least `size`, the value passed in; the call writes at most `size` bytes.
        let rc =
            unsafe { GetExtendedTcpTable(ptr, &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0) };
        match rc {
            NO_ERROR if !buf.is_empty() => {
                ok = true;
                break;
            }
            NO_ERROR | ERROR_INSUFFICIENT_BUFFER => {
                // The table can grow between calls: leave room.
                let bytes = size as usize + 16 * ROW;
                buf = vec![0u64; bytes.div_ceil(8)];
                size = u32::try_from(buf.len() * 8).ok()?;
            }
            _ => return None,
        }
    }
    if !ok {
        return None;
    }
    let bytes: Vec<u8> = buf.iter().flat_map(|w| w.to_ne_bytes()).collect();
    let filled = (size as usize).min(bytes.len());
    let bytes = &bytes[..filled];
    let n = u32::from_ne_bytes(bytes.get(0..4)?.try_into().ok()?) as usize;
    let u32_at = |row: &[u8], i: usize| -> Option<u32> {
        Some(u32::from_ne_bytes(
            row.get(i * 4..i * 4 + 4)?.try_into().ok()?,
        ))
    };
    for k in 0..n {
        let start = 4 + k * ROW;
        let Some(row) = bytes.get(start..start + ROW) else {
            break;
        };
        // Addresses and ports are in network byte order in memory.
        let local_ip = std::net::Ipv4Addr::new(row[4], row[5], row[6], row[7]);
        let local_port = u16::from_be_bytes([row[8], row[9]]);
        let remote_ip = std::net::Ipv4Addr::new(row[12], row[13], row[14], row[15]);
        let remote_port = u16::from_be_bytes([row[16], row[17]]);
        if local_ip == *peer.ip()
            && local_port == peer.port()
            && remote_ip == *local.ip()
            && remote_port == local.port()
        {
            return u32_at(row, 5);
        }
    }
    None
}

/// macOS: the one process holding the client end, its socket not shared (see [`macos`]);
/// `None` when the lookup fails, nobody or several processes hold it, or it is shared.
#[cfg(target_os = "macos")]
pub fn owning_pid(peer: SocketAddr, local: SocketAddr) -> Option<u32> {
    match macos::owner_of(&macos::sys::tcp_sockets()?, peer, local) {
        macos::Owner::One { pid, shared: false } => Some(pid),
        _ => None,
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn owning_pid(_peer: SocketAddr, _local: SocketAddr) -> Option<u32> {
    None
}

/// A process's executable path.
#[cfg(windows)]
#[allow(unsafe_code)] // One handle, opened for limited query and closed here.
pub fn exe_of(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    // SAFETY: plain call; a null handle means failure.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 32_768];
    let mut len = u32::try_from(buf.len()).ok()?;
    // SAFETY: `buf` holds `len` UTF-16 units; the call writes at most that many and sets
    // `len` to the number written.
    let ok =
        unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
    // SAFETY: `h` is the handle opened above, closed once.
    unsafe {
        CloseHandle(h);
    }
    if ok == 0 {
        return None;
    }
    let len = (len as usize).min(buf.len());
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])))
}

/// macOS: `proc_pidpath`.
#[cfg(target_os = "macos")]
pub fn exe_of(pid: u32) -> Option<PathBuf> {
    macos::sys::exe_path(pid)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn exe_of(_pid: u32) -> Option<PathBuf> {
    None
}
