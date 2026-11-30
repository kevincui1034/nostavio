//! Child processes in a group of their own, stopped as a whole (the macOS port, audit sites 7
//! and 30).
//!
//! - Unix: every agent CLI, probe and helper the host starts through this module gets its own
//!   process group at spawn ([`own_group`]: `process_group(0)`, so the group id is the child's
//!   pid; a terminal's shell gets one from the pseudo terminal's `setsid`). [`kill_tree`] reads
//!   the process table first (`ps -A -o pid= -o ppid=`), then sends `SIGKILL` to the group and
//!   to every process that descended from the child in that snapshot: a descendant that left
//!   the group (an interactive shell's jobs, a browser, anything that called `setsid`) is still
//!   reached through its parent chain. A descendant started after the snapshot is reached only
//!   through the group.
//! - Windows: nothing here is used to spawn or kill. The call sites keep their own
//!   `taskkill /PID <pid> /T /F` (null stdio, no console window), exactly as before; [`own_group`]
//!   does nothing there.
//!
//! [`parse_ps`] and [`descendants`] are pure and tested on every platform; the Unix wrappers
//! that call the system are as thin as they can be.

use std::collections::{HashMap, HashSet};

/// Start a `std` command in a process group of its own (Unix); nothing on Windows.
pub fn own_group_std(cmd: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = cmd;
}

/// Start a tokio command in a process group of its own (Unix); nothing on Windows.
pub fn own_group(cmd: &mut tokio::process::Command) {
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(not(unix))]
    let _ = cmd;
}

/// `ps -A -o pid= -o ppid=` output as `(pid, parent pid)` pairs. Lines that are not two
/// numbers are skipped (a header, a truncated line).
pub fn parse_ps(text: &str) -> Vec<(u32, u32)> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let pid = w.next()?.parse().ok()?;
            let ppid = w.next()?.parse().ok()?;
            w.next().is_none().then_some((pid, ppid))
        })
        .collect()
}

/// Every process below `root` in `table` (children, their children...), nearest first, each
/// once. `root` itself is never in it, nor pid 0 or 1, even when the table is odd (a cycle, a
/// process listed as its own parent).
pub fn descendants(table: &[(u32, u32)], root: u32) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for &(pid, ppid) in table {
        if pid != ppid {
            children.entry(ppid).or_default().push(pid);
        }
    }
    let mut out = Vec::new();
    let mut seen: HashSet<u32> = HashSet::from([root, 0, 1]);
    let mut queue = vec![root];
    while let Some(p) = queue.pop() {
        for &c in children.get(&p).map(Vec::as_slice).unwrap_or_default() {
            if seen.insert(c) {
                out.push(c);
                queue.insert(0, c);
            }
        }
    }
    out
}

/// The process table as `(pid, parent pid)`, or `None` when `ps` cannot be run.
#[cfg(unix)]
fn process_table() -> Option<Vec<(u32, u32)>> {
    let ps = if std::path::Path::new("/bin/ps").is_file() {
        "/bin/ps"
    } else {
        "ps"
    };
    let out = std::process::Command::new(ps)
        .args(["-A", "-o", "pid=", "-o", "ppid="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    Some(parse_ps(&String::from_utf8_lossy(&out.stdout)))
}

/// Kill `pid`'s process group and everything that descended from `pid` (blocking: it runs
/// `ps` once). Never this process, its own group, pid 0 or 1.
#[cfg(unix)]
#[allow(unsafe_code)] // killpg, kill and getpgrp: plain integers in, nothing borrowed.
pub fn kill_tree(pid: u32) {
    let me = std::process::id();
    let Ok(group) = i32::try_from(pid) else {
        return;
    };
    if group <= 1 || pid == me {
        return;
    }
    let below = process_table()
        .map(|t| descendants(&t, pid))
        .unwrap_or_default();
    // SAFETY: getpgrp takes nothing and cannot fail.
    let own_group = unsafe { libc::getpgrp() };
    if group != own_group {
        // SAFETY: sends a signal to a process group by number; no memory is passed.
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
    for d in below {
        let Ok(p) = i32::try_from(d) else { continue };
        if p > 1 && d != me {
            // SAFETY: sends a signal to one process by number; no memory is passed.
            unsafe {
                libc::kill(p, libc::SIGKILL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_process_table_reads_defensively() {
        let text = "  PID  PPID\n    1     0\n  412     1\n  900   412\n  901   900\n garbage\n 77\n 5 6 7\n";
        assert_eq!(parse_ps(text), [(1, 0), (412, 1), (900, 412), (901, 900)]);
        assert!(parse_ps("").is_empty());
    }

    #[test]
    fn descendants_follow_parents_not_groups() {
        // 900 is the child; 901 and 902 its children; 903 a grandchild that made its own
        // session (still found by its parent); 950 unrelated; 412 the host.
        let table = [
            (1, 0),
            (412, 1),
            (900, 412),
            (901, 900),
            (902, 900),
            (903, 902),
            (950, 1),
        ];
        assert_eq!(descendants(&table, 900), [901, 902, 903]);
        assert!(descendants(&table, 950).is_empty());
        // Never the root, init or the scheduler, whatever the table says.
        let odd = [(900, 900), (1, 900), (0, 900), (5, 900), (900, 5)];
        assert_eq!(descendants(&odd, 900), [5]);
        // The host's own ancestors are never below a child.
        assert!(!descendants(&table, 900).contains(&412));
    }
}
