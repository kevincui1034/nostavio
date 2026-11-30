//! The peer check on macOS (port phase A2, audit sites 1 and 2): the same property as the
//! Windows lookup in `peer.rs`. At `hello`, find the process holding the client end of the
//! loopback TCP connection and compare its executable with the `nostavio` window binary beside
//! this host.
//!
//! How, with libproc (`<libproc.h>`, `<sys/proc_info.h>`):
//!
//! 1. `proc_listpids(PROC_UID_ONLY, geteuid())`: this user's processes (the window runs as the
//!    same user; other users' processes cannot be read without root anyway).
//! 2. For each, `proc_pidinfo(PROC_PIDLISTFDS)`: its open descriptors; for each socket,
//!    `proc_pidfdinfo(PROC_PIDFDSOCKETINFO)`: a `struct socket_fdinfo`.
//! 3. A TCP socket whose local address and port are the client's and whose foreign address and
//!    port are the host's end ([`owner_of`]; the host's own accepted socket is the reversed pair
//!    and never matches).
//! 4. `proc_pidpath` of the one process found.
//!
//! The rules ([`principal_for`]): exactly one process may hold the socket, and its open socket
//! must not be shared (`PROC_FP_SHARED` clear: the kernel sets it when the open file has more
//! than one reference: another descriptor in any process, one in flight over a Unix socket, a
//! fileport). Without that second rule a program could connect, start the real `nostavio` with
//! the socket inherited, put its own copy aside (send it to itself over a socket pair, or keep
//! it as a fileport), let the host see `nostavio` alone, then take its copy back. The host's
//! own pid is the bridge, as on Windows (in-process clients). Every failure, a list that may be
//! cut short, an unexpected value, two holders or a shared socket is
//! [`Principal::BareLocal`]; nothing here is `Local` by default. A process or descriptor that
//! is gone between the list and the read (`ESRCH`, `EBADF`) is skipped: it cannot hold the
//! socket any more, and a socket shared with it shows as shared in the holder that remains.
//!
//! Not in phase A2: a code-signature check on the process found (its designated requirement
//! against the app's, which needs a signed build and a Mac: phase B). Until then the macOS
//! check is path-based only, the same strength as the Windows check today.
//!
//! The layouts are declared here by hand (the `libc` crate has `proc_fdinfo`, `vinfo_stat`,
//! `PROC_PIDLISTFDS`, `PROX_FDTYPE_SOCKET` and the functions, but not `socket_fdinfo` and the
//! structures inside it, nor `PROC_PIDFDSOCKETINFO`, `SOCKINFO_TCP`, `INI_IPV4`/`INI_IPV6`,
//! `PROC_UID_ONLY` or `PROC_FP_SHARED`). They mirror `<sys/proc_info.h>` (the macOS SDK copy
//! shipped with zig 0.14.1, `lib/libc/include/any-macos-any/sys/proc_info.h`, "Copyright (c)
//! 2005-2020 Apple Inc."), with fixed-width types only, so the layout is the same on every
//! 64-bit target. The `const` assertions below hold the sizes and offsets that header gives
//! (computed with `zig cc -target aarch64-macos` and `-target x86_64-macos`: both identical);
//! they are evaluated by every build, the Windows one and the macOS type-check included.
//!
//! Everything but the module `sys` is portable and tested on Windows. Unverified on a Mac.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::ctx::Principal;

// ---------------------------------------------------------------- layouts (sys/proc_info.h)

/// `struct proc_fileinfo`.
#[repr(C)]
#[allow(dead_code)] // layout only: read through the offsets below
struct ProcFileinfo {
    fi_openflags: u32,
    fi_status: u32,
    fi_offset: i64,
    fi_type: i32,
    fi_guardflags: u32,
}

/// `struct vinfo_stat`.
#[repr(C)]
#[allow(dead_code)]
struct VinfoStat {
    vst_dev: u32,
    vst_mode: u16,
    vst_nlink: u16,
    vst_ino: u64,
    vst_uid: u32,
    vst_gid: u32,
    vst_atime: i64,
    vst_atimensec: i64,
    vst_mtime: i64,
    vst_mtimensec: i64,
    vst_ctime: i64,
    vst_ctimensec: i64,
    vst_birthtime: i64,
    vst_birthtimensec: i64,
    vst_size: i64,
    vst_blocks: i64,
    vst_blksize: i32,
    vst_flags: u32,
    vst_gen: u32,
    vst_rdev: u32,
    vst_qspare: [i64; 2],
}

/// `struct sockbuf_info`.
#[repr(C)]
#[allow(dead_code)]
struct SockbufInfo {
    sbi_cc: u32,
    sbi_hiwat: u32,
    sbi_mbcnt: u32,
    sbi_mbmax: u32,
    sbi_lowat: u32,
    sbi_flags: i16,
    sbi_timeo: i16,
}

/// The anonymous `insi_v6` member of `struct in_sockinfo`.
#[repr(C)]
#[allow(dead_code)]
struct InsiV6 {
    in6_hlim: u8,
    in6_cksum: i32,
    in6_ifindex: u16,
    in6_hops: i16,
}

/// `struct in_sockinfo`. `insi_faddr` and `insi_laddr` are unions of `struct in4in6_addr`
/// (three padding words, then the IPv4 address) and `struct in6_addr`, both 16 bytes with
/// 4-byte alignment.
#[repr(C)]
#[allow(dead_code)]
struct InSockinfo {
    /// Foreign port: the `u_short` in network byte order, widened to `int`.
    insi_fport: i32,
    /// Local port, the same way.
    insi_lport: i32,
    insi_gencnt: u64,
    insi_flags: u32,
    insi_flow: u32,
    /// `INI_IPV4` and/or `INI_IPV6`.
    insi_vflag: u8,
    insi_ip_ttl: u8,
    rfu_1: u32,
    insi_faddr: [u32; 4],
    insi_laddr: [u32; 4],
    insi_v4: u8,
    insi_v6: InsiV6,
}

/// `struct tcp_sockinfo`.
#[repr(C)]
#[allow(dead_code)]
struct TcpSockinfo {
    tcpsi_ini: InSockinfo,
    tcpsi_state: i32,
    tcpsi_timer: [i32; 4],
    tcpsi_mss: i32,
    tcpsi_flags: u32,
    rfu_1: u32,
    tcpsi_tp: u64,
}

/// The `soi_proto` union of `struct socket_info`: `pri_tcp` at offset 0, padded to the
/// largest member (`struct un_sockinfo`, 528 bytes).
#[repr(C)]
#[allow(dead_code)]
struct SoiProto {
    pri_tcp: TcpSockinfo,
    _rest: [u8; UN_SOCKINFO_SIZE - size_of::<TcpSockinfo>()],
}

/// `sizeof(struct un_sockinfo)` (two `uint64_t`, two 255-byte address unions, padded to 8).
const UN_SOCKINFO_SIZE: usize = 528;

/// `struct socket_info`.
#[repr(C)]
#[allow(dead_code)]
struct SocketInfo {
    soi_stat: VinfoStat,
    soi_so: u64,
    soi_pcb: u64,
    soi_type: i32,
    soi_protocol: i32,
    soi_family: i32,
    soi_options: i16,
    soi_linger: i16,
    soi_state: i16,
    soi_qlen: i16,
    soi_incqlen: i16,
    soi_qlimit: i16,
    soi_timeo: i16,
    soi_error: u16,
    soi_oobmark: u32,
    soi_rcv: SockbufInfo,
    soi_snd: SockbufInfo,
    soi_kind: i32,
    rfu_1: u32,
    soi_proto: SoiProto,
}

/// `struct socket_fdinfo`: what `proc_pidfdinfo(PROC_PIDFDSOCKETINFO)` writes.
#[repr(C)]
#[allow(dead_code)]
struct SocketFdinfo {
    pfi: ProcFileinfo,
    psi: SocketInfo,
}

/// `PROC_PIDFDSOCKETINFO_SIZE`.
pub(crate) const SOCKET_FDINFO_SIZE: usize = size_of::<SocketFdinfo>();

const OFF_STATUS: usize = std::mem::offset_of!(SocketFdinfo, pfi.fi_status);
const OFF_FAMILY: usize = std::mem::offset_of!(SocketFdinfo, psi.soi_family);
const OFF_KIND: usize = std::mem::offset_of!(SocketFdinfo, psi.soi_kind);
const OFF_IN: usize = std::mem::offset_of!(SocketFdinfo, psi.soi_proto.pri_tcp.tcpsi_ini);
const OFF_FPORT: usize = OFF_IN + std::mem::offset_of!(InSockinfo, insi_fport);
const OFF_LPORT: usize = OFF_IN + std::mem::offset_of!(InSockinfo, insi_lport);
const OFF_VFLAG: usize = OFF_IN + std::mem::offset_of!(InSockinfo, insi_vflag);
const OFF_FADDR: usize = OFF_IN + std::mem::offset_of!(InSockinfo, insi_faddr);
const OFF_LADDR: usize = OFF_IN + std::mem::offset_of!(InSockinfo, insi_laddr);

// The values `<sys/proc_info.h>` gives (zig cc, aarch64-macos and x86_64-macos).
const _: () = {
    assert!(size_of::<ProcFileinfo>() == 24);
    assert!(size_of::<VinfoStat>() == 136);
    assert!(size_of::<SockbufInfo>() == 24);
    assert!(size_of::<InSockinfo>() == 80);
    assert!(size_of::<TcpSockinfo>() == 120);
    assert!(size_of::<SoiProto>() == UN_SOCKINFO_SIZE);
    assert!(size_of::<SocketInfo>() == 768);
    assert!(SOCKET_FDINFO_SIZE == 792);
    assert!(OFF_STATUS == 4);
    assert!(std::mem::offset_of!(SocketFdinfo, psi) == 24);
    assert!(std::mem::offset_of!(SocketInfo, soi_type) == 152);
    assert!(std::mem::offset_of!(SocketInfo, soi_protocol) == 156);
    assert!(std::mem::offset_of!(SocketInfo, soi_family) == 160);
    assert!(std::mem::offset_of!(SocketInfo, soi_rcv) == 184);
    assert!(std::mem::offset_of!(SocketInfo, soi_kind) == 232);
    assert!(std::mem::offset_of!(SocketInfo, soi_proto) == 240);
    assert!(std::mem::offset_of!(InSockinfo, insi_fport) == 0);
    assert!(std::mem::offset_of!(InSockinfo, insi_lport) == 4);
    assert!(std::mem::offset_of!(InSockinfo, insi_vflag) == 24);
    assert!(std::mem::offset_of!(InSockinfo, insi_faddr) == 32);
    assert!(std::mem::offset_of!(InSockinfo, insi_laddr) == 48);
    assert!(std::mem::offset_of!(InSockinfo, insi_v4) == 64);
    assert!(std::mem::offset_of!(InSockinfo, insi_v6) == 68);
    assert!(std::mem::offset_of!(TcpSockinfo, tcpsi_state) == 80);
    assert!(std::mem::offset_of!(TcpSockinfo, tcpsi_tp) == 112);
};

/// `PROC_UID_ONLY` (`proc_listpids`).
pub(crate) const PROC_UID_ONLY: u32 = 4;
/// `PROC_PIDFDSOCKETINFO` (`proc_pidfdinfo` flavor).
pub(crate) const PROC_PIDFDSOCKETINFO: i32 = 3;
/// `SOCKINFO_TCP` (`soi_kind`).
const SOCKINFO_TCP: i32 = 2;
/// `INI_IPV4`, `INI_IPV6` (`insi_vflag`).
const INI_IPV4: u8 = 0x1;
const INI_IPV6: u8 = 0x2;
/// `PROC_FP_SHARED` (`fi_status`): the open file has more than one reference.
const PROC_FP_SHARED: u32 = 1;
/// `AF_INET`, `AF_INET6` on Darwin.
const AF_INET: i32 = 2;
const AF_INET6: i32 = 30;

// ---------------------------------------------------------------- decoding (pure)

/// A TCP socket as one process holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TcpSocket {
    pub local: SocketAddr,
    pub foreign: SocketAddr,
    /// `PROC_FP_SHARED`: some other reference to the same open socket exists.
    pub shared: bool,
}

/// What one `socket_fdinfo` holds, for the lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decoded {
    /// Not a TCP socket (Unix, UDP, a kernel socket...): not looked at further.
    NotTcp,
    Tcp(TcpSocket),
}

/// A value the header does not allow: the whole check fails closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unexpected;

fn i32_at(buf: &[u8], at: usize) -> Result<i32, Unexpected> {
    buf.get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map(i32::from_ne_bytes)
        .ok_or(Unexpected)
}

fn u32_at(buf: &[u8], at: usize) -> Result<u32, Unexpected> {
    i32_at(buf, at).map(|v| v as u32)
}

/// A port stored as `int` holding the `u_short` in network byte order.
fn port_at(buf: &[u8], at: usize) -> Result<u16, Unexpected> {
    let raw = i32_at(buf, at)?;
    let net = u16::try_from(raw).map_err(|_| Unexpected)?;
    Ok(u16::from_be(net))
}

/// The 16-byte address union: `in6_addr`, or `in4in6_addr` (the IPv4 address in its last four
/// bytes) when only `INI_IPV4` is set.
fn addr_at(buf: &[u8], at: usize, vflag: u8) -> Result<IpAddr, Unexpected> {
    let bytes: [u8; 16] = buf
        .get(at..at + 16)
        .and_then(|b| b.try_into().ok())
        .ok_or(Unexpected)?;
    match (vflag & INI_IPV4 != 0, vflag & INI_IPV6 != 0) {
        (true, false) => Ok(IpAddr::V4(Ipv4Addr::new(
            bytes[12], bytes[13], bytes[14], bytes[15],
        ))),
        // An IPv6 socket; with both set, a dual-stack socket (its address is the IPv6 form,
        // an IPv4 peer as `::ffff:a.b.c.d`).
        (_, true) => Ok(IpAddr::V6(Ipv6Addr::from(bytes))),
        (false, false) => Err(Unexpected),
    }
}

/// Read one `struct socket_fdinfo` as `proc_pidfdinfo` wrote it (`buf` exactly
/// [`SOCKET_FDINFO_SIZE`] bytes).
pub(crate) fn decode_socket_fdinfo(buf: &[u8]) -> Result<Decoded, Unexpected> {
    if buf.len() != SOCKET_FDINFO_SIZE {
        return Err(Unexpected);
    }
    if i32_at(buf, OFF_KIND)? != SOCKINFO_TCP {
        return Ok(Decoded::NotTcp);
    }
    let family = i32_at(buf, OFF_FAMILY)?;
    if family != AF_INET && family != AF_INET6 {
        return Err(Unexpected);
    }
    let vflag = *buf.get(OFF_VFLAG).ok_or(Unexpected)?;
    let local = SocketAddr::new(addr_at(buf, OFF_LADDR, vflag)?, port_at(buf, OFF_LPORT)?);
    let foreign = SocketAddr::new(addr_at(buf, OFF_FADDR, vflag)?, port_at(buf, OFF_FPORT)?);
    let shared = u32_at(buf, OFF_STATUS)? & PROC_FP_SHARED != 0;
    Ok(Decoded::Tcp(TcpSocket {
        local,
        foreign,
        shared,
    }))
}

// ---------------------------------------------------------------- matching (pure)

/// One TCP socket and the process holding it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeldSocket {
    pub pid: u32,
    pub socket: TcpSocket,
}

/// Who holds the client end of a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    Nobody,
    /// One process; `shared` when its socket has another reference (or the process holds it
    /// under two descriptors).
    One {
        pid: u32,
        shared: bool,
    },
    /// Two or more processes hold it.
    Ambiguous,
}

/// An address compared by IP and port only, an IPv4-mapped IPv6 address as IPv4.
fn canon(a: SocketAddr) -> (IpAddr, u16) {
    let ip = match a.ip() {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    (ip, a.port())
}

/// The process holding the client end of the connection from `peer` (the client's address as
/// the host sees it) to `local` (the host's end): a socket whose local end is `peer` and whose
/// foreign end is `local`, as the Windows lookup reads its table. The host's accepted socket
/// (local `local`, foreign `peer`) is the reversed pair and does not match.
pub(crate) fn owner_of(sockets: &[HeldSocket], peer: SocketAddr, local: SocketAddr) -> Owner {
    let (peer, local) = (canon(peer), canon(local));
    let mut found: Option<(u32, bool)> = None;
    for s in sockets {
        if canon(s.socket.local) != peer || canon(s.socket.foreign) != local {
            continue;
        }
        found = match found {
            None => Some((s.pid, s.socket.shared)),
            // The same process under a second descriptor: a second reference.
            Some((pid, _)) if pid == s.pid => Some((pid, true)),
            Some(_) => return Owner::Ambiguous,
        };
    }
    match found {
        None => Owner::Nobody,
        Some((pid, shared)) => Owner::One { pid, shared },
    }
}

/// The decision: the bridge only when one process holds an unshared client socket and that
/// process is this host or the window binary beside it. `is_window` is asked only then.
pub(crate) fn principal_for(
    owner: Owner,
    host_pid: u32,
    is_window: impl FnOnce(u32) -> bool,
) -> Principal {
    match owner {
        Owner::One { pid, shared: false } if pid == host_pid || is_window(pid) => Principal::Local,
        _ => Principal::BareLocal,
    }
}

// ---------------------------------------------------------------- the system calls

/// The lookup through libproc: thin wrappers, every result checked; `None` is "fail closed".
#[cfg(target_os = "macos")]
pub(crate) mod sys {
    use std::ffi::c_void;
    use std::path::PathBuf;

    use super::{HeldSocket, PROC_PIDFDSOCKETINFO, PROC_UID_ONLY, SOCKET_FDINFO_SIZE};

    /// Lists are read again with a larger buffer this many times before giving up.
    const TRIES: usize = 5;

    /// What one per-process or per-descriptor call gave.
    enum Read<T> {
        Got(T),
        /// The process or descriptor is gone (`ESRCH`, `EBADF`).
        Gone,
    }

    #[allow(unsafe_code)] // Writes this thread's errno through the pointer libc returns.
    fn clear_errno() {
        // SAFETY: `__error()` returns this thread's errno slot, always valid to write.
        unsafe { *libc::__error() = 0 };
    }

    fn errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    fn gone(err: i32) -> bool {
        err == libc::ESRCH || err == libc::EBADF
    }

    /// This user's processes (`proc_listpids(PROC_UID_ONLY, geteuid())`). `None` on failure or
    /// when the list may have been cut short every time.
    #[allow(unsafe_code)] // Two libproc calls into a buffer this function owns and sizes.
    fn user_pids() -> Option<Vec<i32>> {
        // SAFETY: plain call, no pointers.
        let uid = unsafe { libc::geteuid() };
        // SAFETY: a null buffer asks for the size only.
        let need = unsafe { libc::proc_listpids(PROC_UID_ONLY, uid, std::ptr::null_mut(), 0) };
        let mut cap = usize::try_from(need).ok()?.div_ceil(4) + 64;
        for _ in 0..TRIES {
            let mut buf = vec![0i32; cap];
            let bytes = i32::try_from(buf.len() * 4).ok()?;
            // SAFETY: `buf` holds `bytes` bytes; the call writes at most that many.
            let got = unsafe {
                libc::proc_listpids(PROC_UID_ONLY, uid, buf.as_mut_ptr().cast::<c_void>(), bytes)
            };
            let got = usize::try_from(got).ok()?;
            if got == 0 || got % 4 != 0 {
                return None;
            }
            if got < buf.len() * 4 {
                buf.truncate(got / 4);
                buf.retain(|&p| p > 0);
                return Some(buf);
            }
            cap *= 2; // full: there may have been more
        }
        None
    }

    /// The descriptors of `pid` that are sockets.
    #[allow(unsafe_code)] // libproc calls into a buffer this function owns and sizes.
    fn socket_fds(pid: i32) -> Option<Read<Vec<i32>>> {
        const ENTRY: usize = size_of::<libc::proc_fdinfo>();
        clear_errno();
        // SAFETY: a null buffer asks for the size only.
        let need =
            unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
        if need <= 0 {
            return gone(errno()).then_some(Read::Gone);
        }
        let mut cap = usize::try_from(need).ok()?.div_ceil(ENTRY) + 32;
        for _ in 0..TRIES {
            let mut buf = vec![
                libc::proc_fdinfo {
                    proc_fd: 0,
                    proc_fdtype: 0
                };
                cap
            ];
            let bytes = i32::try_from(buf.len() * ENTRY).ok()?;
            clear_errno();
            // SAFETY: `buf` holds `bytes` bytes of `proc_fdinfo`; the call writes at most that.
            let got = unsafe {
                libc::proc_pidinfo(
                    pid,
                    libc::PROC_PIDLISTFDS,
                    0,
                    buf.as_mut_ptr().cast::<c_void>(),
                    bytes,
                )
            };
            if got <= 0 {
                return gone(errno()).then_some(Read::Gone);
            }
            let got = usize::try_from(got).ok()?;
            if got % ENTRY != 0 {
                return None;
            }
            if got < buf.len() * ENTRY {
                buf.truncate(got / ENTRY);
                let fds = buf
                    .iter()
                    .filter(|f| f.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32)
                    .map(|f| f.proc_fd)
                    .collect();
                return Some(Read::Got(fds));
            }
            cap *= 2;
        }
        None
    }

    /// `proc_pidfdinfo(PROC_PIDFDSOCKETINFO)` of one descriptor, as bytes.
    #[allow(unsafe_code)] // One libproc call into a buffer of exactly the struct's size.
    fn socket_info(pid: i32, fd: i32) -> Option<Read<Vec<u8>>> {
        // u64 words keep the buffer aligned for the structure's 8-byte fields.
        let mut words = vec![0u64; SOCKET_FDINFO_SIZE.div_ceil(8)];
        let size = i32::try_from(SOCKET_FDINFO_SIZE).ok()?;
        clear_errno();
        // SAFETY: `words` holds at least `size` bytes; the call writes at most `size`.
        let got = unsafe {
            libc::proc_pidfdinfo(
                pid,
                fd,
                PROC_PIDFDSOCKETINFO,
                words.as_mut_ptr().cast::<c_void>(),
                size,
            )
        };
        if got <= 0 {
            return gone(errno()).then_some(Read::Gone);
        }
        if usize::try_from(got).ok()? != SOCKET_FDINFO_SIZE {
            return None;
        }
        let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        bytes.truncate(SOCKET_FDINFO_SIZE);
        Some(Read::Got(bytes))
    }

    /// Every TCP socket of this user's processes. `None` (fail closed) on any failure other
    /// than a process or descriptor that went away, on a list that may be cut short, or on a
    /// value the header does not allow.
    pub fn tcp_sockets() -> Option<Vec<HeldSocket>> {
        let mut out = Vec::new();
        for pid in user_pids()? {
            let Read::Got(fds) = socket_fds(pid)? else {
                continue;
            };
            for fd in fds {
                let Read::Got(buf) = socket_info(pid, fd)? else {
                    continue;
                };
                match super::decode_socket_fdinfo(&buf) {
                    Ok(super::Decoded::Tcp(socket)) => out.push(HeldSocket {
                        pid: u32::try_from(pid).ok()?,
                        socket,
                    }),
                    Ok(super::Decoded::NotTcp) => {}
                    Err(super::Unexpected) => return None,
                }
            }
        }
        Some(out)
    }

    /// A process's executable (`proc_pidpath`).
    #[allow(unsafe_code)] // One libproc call into a buffer this function owns.
    pub fn exe_path(pid: u32) -> Option<PathBuf> {
        use std::os::unix::ffi::OsStringExt;
        let pid = i32::try_from(pid).ok()?;
        let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let size = u32::try_from(buf.len()).ok()?;
        // SAFETY: `buf` holds `size` bytes; the call writes at most that many and returns the
        // path's length.
        let got = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast::<c_void>(), size) };
        let len = usize::try_from(got)
            .ok()
            .filter(|&n| n > 0 && n < buf.len())?;
        buf.truncate(len);
        if buf.contains(&0) {
            return None;
        }
        Some(PathBuf::from(std::ffi::OsString::from_vec(buf)))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn addr(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    fn held(pid: u32, local: &str, foreign: &str, shared: bool) -> HeldSocket {
        HeldSocket {
            pid,
            socket: TcpSocket {
                local: addr(local),
                foreign: addr(foreign),
                shared,
            },
        }
    }

    const HOST: u32 = 500;
    const PEER: &str = "127.0.0.1:52001";
    const LISTENER: &str = "127.0.0.1:7420";

    /// The host's own accepted socket: local is the listener, foreign the client.
    fn accepted() -> HeldSocket {
        held(HOST, LISTENER, PEER, false)
    }

    #[test]
    fn which_process_holds_the_client_end() {
        let (peer, local) = (addr(PEER), addr(LISTENER));
        let other = held(77, "127.0.0.1:52002", LISTENER, false);
        let browser = held(88, "192.0.2.4:52001", "198.51.100.9:443", false);
        let cases: Vec<(&str, Vec<HeldSocket>, Owner)> = vec![
            ("no socket at all", vec![], Owner::Nobody),
            (
                "the window's socket",
                vec![accepted(), other, held(42, PEER, LISTENER, false), browser],
                Owner::One {
                    pid: 42,
                    shared: false,
                },
            ),
            (
                "only the reversed pair (the host's accepted end) never matches",
                vec![accepted(), other],
                Owner::Nobody,
            ),
            (
                "the reversed pair held by another process does not match either",
                vec![held(42, LISTENER, PEER, false)],
                Owner::Nobody,
            ),
            (
                "the same ports on another address do not match",
                vec![held(42, "127.0.0.2:52001", LISTENER, false)],
                Owner::Nobody,
            ),
            (
                "the right local end to another port does not match",
                vec![held(42, PEER, "127.0.0.1:7421", false)],
                Owner::Nobody,
            ),
            (
                "an IPv4-mapped socket matches the IPv4 connection",
                vec![held(
                    42,
                    "[::ffff:127.0.0.1]:52001",
                    "[::ffff:127.0.0.1]:7420",
                    false,
                )],
                Owner::One {
                    pid: 42,
                    shared: false,
                },
            ),
            (
                "IPv6 loopback is not IPv4 loopback",
                vec![held(42, "[::1]:52001", "[::1]:7420", false)],
                Owner::Nobody,
            ),
            (
                "one socket held by two processes is ambiguous",
                vec![
                    held(42, PEER, LISTENER, true),
                    held(43, PEER, LISTENER, true),
                ],
                Owner::Ambiguous,
            ),
            (
                "even when neither says it is shared",
                vec![
                    held(42, PEER, LISTENER, false),
                    held(43, PEER, LISTENER, false),
                ],
                Owner::Ambiguous,
            ),
            (
                "the kernel's shared mark is kept",
                vec![held(42, PEER, LISTENER, true)],
                Owner::One {
                    pid: 42,
                    shared: true,
                },
            ),
            (
                "one process under two descriptors is shared",
                vec![
                    held(42, PEER, LISTENER, false),
                    held(42, PEER, LISTENER, false),
                ],
                Owner::One {
                    pid: 42,
                    shared: true,
                },
            ),
            (
                "an in-process client: the host holds both ends",
                vec![accepted(), held(HOST, PEER, LISTENER, false)],
                Owner::One {
                    pid: HOST,
                    shared: false,
                },
            ),
        ];
        for (name, sockets, want) in cases {
            assert_eq!(owner_of(&sockets, peer, local), want, "{name}");
        }
        // The host may see its client as IPv4-mapped too.
        assert_eq!(
            owner_of(
                &[held(42, PEER, LISTENER, false)],
                addr("[::ffff:127.0.0.1]:52001"),
                addr("[::ffff:127.0.0.1]:7420")
            ),
            Owner::One {
                pid: 42,
                shared: false
            }
        );
    }

    #[test]
    fn only_one_unshared_holder_that_is_the_host_or_the_window_is_the_bridge() {
        let window = |pid: u32| pid == 42;
        let one = |pid, shared| Owner::One { pid, shared };
        assert_eq!(
            principal_for(one(42, false), HOST, window),
            Principal::Local
        );
        assert_eq!(
            principal_for(one(HOST, false), HOST, window),
            Principal::Local
        );
        for owner in [
            one(42, true),
            one(HOST, true),
            one(77, false),
            Owner::Ambiguous,
            Owner::Nobody,
        ] {
            assert_eq!(
                principal_for(owner, HOST, window),
                Principal::BareLocal,
                "{owner:?}"
            );
        }
        // The executable is looked at only for one unshared holder that is not the host.
        let mut asked = Vec::new();
        for owner in [
            Owner::Nobody,
            Owner::Ambiguous,
            one(42, true),
            one(HOST, false),
            one(9, false),
        ] {
            let _ = principal_for(owner, HOST, |p| {
                asked.push(p);
                false
            });
        }
        assert_eq!(asked, vec![9]);
    }

    /// A `socket_fdinfo` as the kernel writes it, from the header's offsets.
    fn fdinfo(
        kind: i32,
        family: i32,
        vflag: u8,
        local: ([u8; 16], u16),
        foreign: ([u8; 16], u16),
        status: u32,
    ) -> Vec<u8> {
        let mut b = vec![0u8; SOCKET_FDINFO_SIZE];
        let put = |b: &mut Vec<u8>, at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(&mut b, OFF_STATUS, &status.to_ne_bytes());
        put(&mut b, OFF_KIND, &kind.to_ne_bytes());
        put(&mut b, OFF_FAMILY, &family.to_ne_bytes());
        put(&mut b, OFF_VFLAG, &[vflag]);
        put(&mut b, OFF_LADDR, &local.0);
        put(&mut b, OFF_FADDR, &foreign.0);
        // `inp_lport` is a network-order u_short widened to int.
        let port = |p: u16| i32::from(p.to_be()).to_ne_bytes();
        put(&mut b, OFF_LPORT, &port(local.1));
        put(&mut b, OFF_FPORT, &port(foreign.1));
        b
    }

    fn v4(a: [u8; 4]) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[12..].copy_from_slice(&a);
        b
    }

    #[test]
    fn a_socket_fdinfo_is_read_at_the_headers_offsets() {
        let lo = [127, 0, 0, 1];
        let buf = fdinfo(
            SOCKINFO_TCP,
            AF_INET,
            INI_IPV4,
            (v4(lo), 52001),
            (v4(lo), 7420),
            0,
        );
        assert_eq!(
            decode_socket_fdinfo(&buf),
            Ok(Decoded::Tcp(TcpSocket {
                local: addr("127.0.0.1:52001"),
                foreign: addr("127.0.0.1:7420"),
                shared: false,
            }))
        );
        // Other status bits (close-on-exec) are not "shared".
        let buf = fdinfo(SOCKINFO_TCP, AF_INET, INI_IPV4, (v4(lo), 1), (v4(lo), 2), 2);
        assert!(matches!(decode_socket_fdinfo(&buf), Ok(Decoded::Tcp(s)) if !s.shared));
        let buf = fdinfo(SOCKINFO_TCP, AF_INET, INI_IPV4, (v4(lo), 1), (v4(lo), 2), 3);
        assert!(matches!(decode_socket_fdinfo(&buf), Ok(Decoded::Tcp(s)) if s.shared));
        // A dual-stack IPv6 socket talking to an IPv4 peer.
        let mapped = Ipv4Addr::new(127, 0, 0, 1).to_ipv6_mapped().octets();
        let buf = fdinfo(
            SOCKINFO_TCP,
            AF_INET6,
            INI_IPV4 | INI_IPV6,
            (mapped, 52001),
            (mapped, 7420),
            0,
        );
        let Ok(Decoded::Tcp(s)) = decode_socket_fdinfo(&buf) else {
            panic!("a dual-stack socket");
        };
        assert_eq!(canon(s.local), canon(addr("127.0.0.1:52001")));
        // IPv6 only.
        let one = Ipv6Addr::LOCALHOST.octets();
        let buf = fdinfo(SOCKINFO_TCP, AF_INET6, INI_IPV6, (one, 9), (one, 10), 0);
        assert!(
            matches!(decode_socket_fdinfo(&buf), Ok(Decoded::Tcp(s)) if s.local == addr("[::1]:9"))
        );
        // Ports above 255 prove the byte order (52001 = 0xCB21).
        let buf = fdinfo(
            SOCKINFO_TCP,
            AF_INET,
            INI_IPV4,
            (v4(lo), 0xCB21),
            (v4(lo), 443),
            0,
        );
        let Ok(Decoded::Tcp(s)) = decode_socket_fdinfo(&buf) else {
            panic!("tcp");
        };
        assert_eq!((s.local.port(), s.foreign.port()), (52001, 443));
    }

    #[test]
    fn anything_unexpected_fails_closed_and_other_sockets_are_skipped() {
        let lo = (v4([127, 0, 0, 1]), 1);
        // Not TCP (SOCKINFO_IN is UDP, SOCKINFO_UN a Unix socket): skipped, whatever else holds.
        for kind in [0, 1, 3, 4, 5, 6, 7] {
            assert_eq!(
                decode_socket_fdinfo(&fdinfo(kind, 0, 0, lo, lo, 0)),
                Ok(Decoded::NotTcp),
                "{kind}"
            );
        }
        // A TCP socket of another family, or with no address version.
        assert_eq!(
            decode_socket_fdinfo(&fdinfo(SOCKINFO_TCP, 1, INI_IPV4, lo, lo, 0)),
            Err(Unexpected)
        );
        assert_eq!(
            decode_socket_fdinfo(&fdinfo(SOCKINFO_TCP, AF_INET, 0, lo, lo, 0)),
            Err(Unexpected)
        );
        // A port outside 0..=65535.
        let mut bad = fdinfo(SOCKINFO_TCP, AF_INET, INI_IPV4, lo, lo, 0);
        bad[OFF_LPORT..OFF_LPORT + 4].copy_from_slice(&70_000i32.to_ne_bytes());
        assert_eq!(decode_socket_fdinfo(&bad), Err(Unexpected));
        bad[OFF_LPORT..OFF_LPORT + 4].copy_from_slice(&(-1i32).to_ne_bytes());
        assert_eq!(decode_socket_fdinfo(&bad), Err(Unexpected));
        // A short or long buffer.
        let ok = fdinfo(SOCKINFO_TCP, AF_INET, INI_IPV4, lo, lo, 0);
        assert_eq!(decode_socket_fdinfo(&ok[..ok.len() - 1]), Err(Unexpected));
        assert_eq!(
            decode_socket_fdinfo(&[ok.clone(), vec![0]].concat()),
            Err(Unexpected)
        );
        assert_eq!(decode_socket_fdinfo(&[]), Err(Unexpected));
    }
}
