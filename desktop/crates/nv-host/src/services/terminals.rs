//! General terminals with portable-pty (ConPTY on Windows). PowerShell 7 (`pwsh`) when present,
//! else Windows PowerShell; `cmd` on request. On a Mac (the macOS port, unverified there): the
//! user's login shell (`$SHELL`, else `/bin/zsh`) started as a login shell ([`unix_shell`]).
//! The working folder defaults to the user's home. The host itself can start a session on a
//! program of its own choosing in place of a shell ([`Terminals::run`], first run's installer:
//! `services::setup`); no client can.
//!
//! Sessions belong to the host: they survive the window closing and clients disconnecting.
//! Output is read by one thread per session, numbered by byte offset, kept in a bounded
//! in-memory buffer ([`RING_MAX`]), appended to the stored scrollback (trimmed to
//! [`STORE_MAX`]) and broadcast as [`TermChunk`]s. The server turns chunks into ephemeral
//! `term.output` events per connection and answers `term.attach` in stream order, so attach plus
//! stream has no gap and no duplicate (see `server.rs`).
//!
//! `term.close` kills the process tree (`taskkill /T /F`; on Unix the shell's process group and
//! its descendants, `nv_agent::proc_group::kill_tree`), waits for the session to end and
//! forgets it. When a shell exits on its own the session stays listed as ended (with
//! `term.closed` and its exit code) until closed. `shutdown` kills every session at host exit;
//! after a restart those sessions are listed as ended with their scrollback readable.
//!
//! Terminal contents are never logged.
//!
//! Owner: nv-host.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use nv_core::Timestamp;
use nv_proto::{
    Empty, Event, ProtoError, TermAttachResult, TermIdParams, TermInputParams, TermOpenParams,
    TermResizeParams, TermSession,
};
use nv_store::TermSessionRow;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::broadcast;

use crate::ctx::{HostCtx, store_err};

// The screen model lives in the window (`nv-app::term`); the host keeps raw bytes.
use vt100 as _;

/// Output kept in memory per live session (what `term.attach` returns).
pub const RING_MAX: usize = 512 << 10;
/// Output kept in the store per session.
pub const STORE_MAX: usize = 512 << 10;
/// Trim the stored scrollback after this many new bytes.
const TRIM_EVERY: u64 = 64 << 10;
/// Largest `term.input` accepted.
pub const MAX_INPUT: usize = 64 << 10;
/// Output chunks the broadcast holds before a slow connection lags (and re-reads the ring).
const CHUNK_CAPACITY: usize = 1024;
/// How long `term.close` and `shutdown` wait for a killed session to end.
const END_WAIT: Duration = Duration::from_secs(5);
const DEFAULT_COLS: u16 = 100;
const DEFAULT_ROWS: u16 = 30;
const MAX_SIDE: u16 = 1000;

/// One piece of a session's output: `data` starts at byte `offset` of the session's output.
#[derive(Debug, Clone)]
pub struct TermChunk {
    pub session_id: Arc<str>,
    pub offset: u64,
    pub data: Arc<[u8]>,
}

struct Output {
    /// The newest bytes, at most `RING_MAX`.
    ring: VecDeque<u8>,
    /// Total bytes ever produced; the ring ends here.
    end: u64,
}

struct SessionState {
    cols: u16,
    rows: u16,
    alive: bool,
    exit_code: Option<i32>,
    /// The host killed it at shutdown: its exit code says nothing about the shell.
    killed: bool,
    /// The reader finished and the stored row says closed.
    done: bool,
    /// `term.close` dropped the session: the reader must not write it back to the store.
    forgotten: bool,
}

struct Session {
    id: Arc<str>,
    title: String,
    created: Timestamp,
    pid: Option<u32>,
    output: Mutex<Output>,
    state: Mutex<SessionState>,
    ended: Condvar,
    input: Mutex<Option<std_mpsc::Sender<Vec<u8>>>>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

impl Session {
    fn info(&self) -> TermSession {
        let (cols, rows, alive, exit_code) = self
            .state
            .lock()
            .map(|s| (s.cols, s.rows, s.alive, s.exit_code))
            .unwrap_or((0, 0, false, None));
        TermSession {
            id: self.id.to_string(),
            title: self.title.clone(),
            cols,
            rows,
            created: self.created,
            alive,
            exit_code: if alive { None } else { exit_code },
        }
    }

    fn alive(&self) -> bool {
        self.state.lock().map(|s| s.alive).unwrap_or(false)
    }

    /// Kill the shell and everything it started.
    fn kill_tree(&self) {
        if let Some(pid) = self.pid {
            kill_process_tree(pid);
        }
        if let Ok(mut k) = self.killer.lock() {
            let _ = k.kill();
        }
    }

    /// Wait until the reader finished (blocking).
    fn wait_done(&self, limit: Duration) -> bool {
        let Ok(guard) = self.state.lock() else {
            return false;
        };
        match self.ended.wait_timeout_while(guard, limit, |s| !s.done) {
            Ok((s, _)) => s.done,
            Err(_) => false,
        }
    }
}

#[cfg(windows)]
fn kill_process_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(crate::services::net::CREATE_NO_WINDOW)
        .status();
}

/// Unix: the pseudo terminal started the shell in a session and process group of its own
/// (`setsid`), so the group id is the shell's pid; the group goes, then every descendant the
/// process table showed (an interactive shell puts each job in a group of its own).
#[cfg(unix)]
fn kill_process_tree(pid: u32) {
    nv_agent::proc_group::kill_tree(pid);
}

#[cfg(not(any(windows, unix)))]
fn kill_process_tree(_pid: u32) {}

pub struct Terminals {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    chunks: broadcast::Sender<TermChunk>,
}

impl Default for Terminals {
    fn default() -> Self {
        let (chunks, _) = broadcast::channel(CHUNK_CAPACITY);
        Terminals {
            sessions: Mutex::new(HashMap::new()),
            chunks,
        }
    }
}

fn find_on_path(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(exe))
        .find(|p| p.is_file())
}

/// Login shells a Mac terminal may start from `$SHELL` (anything else: `/bin/zsh`).
pub const LOGIN_SHELLS: &[&str] = &["zsh", "bash", "sh", "fish", "dash", "ksh", "tcsh", "csh"];

/// The shell a terminal starts on Unix (the macOS port), with its default title. `None`, `""`
/// or `login`: the user's login shell, `$SHELL` when it is an absolute path to an existing
/// file named in [`LOGIN_SHELLS`], else `/bin/zsh` (macOS's default), else `/bin/bash`, else
/// `/bin/sh`; it is started as a login shell ([`login_args`]). `pwsh`: PowerShell 7 when it is
/// installed. Windows PowerShell and `cmd` do not exist there. Pure: `is_file` stands for the
/// file system.
pub fn unix_shell(
    choice: Option<&str>,
    shell_env: Option<&Path>,
    path_var: Option<&std::ffi::OsStr>,
    is_file: &dyn Fn(&Path) -> bool,
) -> Result<(PathBuf, &'static str), ProtoError> {
    let choice = choice.map(|s| s.trim().to_ascii_lowercase());
    let unavailable = |what: &str| {
        ProtoError::new(
            nv_proto::ErrorCode::Unavailable,
            format!("{what} was not found on the host"),
        )
    };
    match choice.as_deref() {
        None | Some("") | Some("login") => {
            // `has_root`: an absolute path on Unix (and the same test of these strings on
            // Windows, where the logic is tested).
            let from_env = shell_env.filter(|s| {
                s.has_root()
                    && s.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| LOGIN_SHELLS.contains(&n))
                    && is_file(s)
            });
            let program = from_env
                .map(Path::to_path_buf)
                .or_else(|| {
                    ["/bin/zsh", "/bin/bash", "/bin/sh"]
                        .iter()
                        .map(PathBuf::from)
                        .find(|p| is_file(p))
                })
                .ok_or_else(|| unavailable("A shell"))?;
            let title = match program.file_name().and_then(|n| n.to_str()) {
                Some("zsh") => "zsh",
                Some("bash") => "bash",
                Some("fish") => "fish",
                _ => "Shell",
            };
            Ok((program, title))
        }
        Some("pwsh") => path_var
            .map(|p| std::env::split_paths(p).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.has_root())
            .map(|d| d.join("pwsh"))
            .find(|p| is_file(p))
            .map(|p| (p, "PowerShell"))
            .ok_or_else(|| unavailable("PowerShell 7")),
        Some("powershell") => Err(unavailable("Windows PowerShell")),
        Some("cmd") => Err(unavailable("cmd")),
        Some(_) => Err(ProtoError::bad_request(
            "shell must be login, pwsh, powershell or cmd",
        )),
    }
}

/// The arguments a terminal's shell starts with: `-NoLogo` for PowerShell; on Unix `-l` for a
/// login shell (`zsh -l`, `bash -l`, `fish -l`: the user's profile runs, as in Terminal).
pub fn login_args(program: &Path) -> &'static [&'static str] {
    let exe = program
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if exe == "pwsh.exe" || exe == "powershell.exe" || (cfg!(unix) && exe == "pwsh") {
        &["-NoLogo"]
    } else if cfg!(unix) && LOGIN_SHELLS.contains(&exe.as_str()) {
        &["-l"]
    } else {
        &[]
    }
}

/// The program for a `shell` choice. `None`: PowerShell 7 if installed, else Windows
/// PowerShell. Only these shells are offered. On Unix: [`unix_shell`].
pub fn resolve_shell(choice: Option<&str>) -> Result<(PathBuf, &'static str), ProtoError> {
    if cfg!(unix) {
        let shell = std::env::var_os("SHELL");
        let path = std::env::var_os("PATH");
        return unix_shell(
            choice,
            shell.as_deref().map(Path::new),
            path.as_deref(),
            &|p| p.is_file(),
        );
    }
    let choice = choice
        .map(|s| s.trim().to_ascii_lowercase())
        .map(|s| s.strip_suffix(".exe").map(str::to_string).unwrap_or(s));
    let pwsh = || {
        find_on_path("pwsh.exe").or_else(|| {
            let pf = std::env::var_os("ProgramFiles").map(PathBuf::from)?;
            let p = pf.join("PowerShell").join("7").join("pwsh.exe");
            p.is_file().then_some(p)
        })
    };
    let windows_powershell = || {
        find_on_path("powershell.exe").or_else(|| {
            let root = std::env::var_os("SystemRoot").map(PathBuf::from)?;
            let p = root
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe");
            p.is_file().then_some(p)
        })
    };
    let unavailable = |what: &str| {
        ProtoError::new(
            nv_proto::ErrorCode::Unavailable,
            format!("{what} was not found on the host"),
        )
    };
    match choice.as_deref() {
        None | Some("") => pwsh()
            .map(|p| (p, "PowerShell"))
            .or_else(|| windows_powershell().map(|p| (p, "Windows PowerShell")))
            .ok_or_else(|| unavailable("PowerShell")),
        Some("pwsh") => pwsh()
            .map(|p| (p, "PowerShell"))
            .ok_or_else(|| unavailable("PowerShell 7")),
        Some("powershell") => windows_powershell()
            .map(|p| (p, "Windows PowerShell"))
            .ok_or_else(|| unavailable("Windows PowerShell")),
        Some("cmd") => find_on_path("cmd.exe")
            .map(|p| (p, "Command Prompt"))
            .ok_or_else(|| unavailable("cmd")),
        Some(_) => Err(ProtoError::bad_request(
            "shell must be pwsh, powershell or cmd",
        )),
    }
}

fn home_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf())
}

fn size(cols: u16, rows: u16) -> Result<(u16, u16), ProtoError> {
    let cols = if cols == 0 { DEFAULT_COLS } else { cols };
    let rows = if rows == 0 { DEFAULT_ROWS } else { rows };
    if cols > MAX_SIDE || rows > MAX_SIDE {
        return Err(ProtoError::bad_request("terminal size out of range"));
    }
    Ok((cols, rows))
}

fn row_of(s: &Session, closed: Option<Timestamp>) -> TermSessionRow {
    let (cols, rows, exit_code) = s
        .state
        .lock()
        .map(|st| (st.cols, st.rows, st.exit_code))
        .unwrap_or((DEFAULT_COLS, DEFAULT_ROWS, None));
    TermSessionRow {
        id: s.id.to_string(),
        title: s.title.clone(),
        cols,
        rows,
        created: s.created,
        exit_code: closed.and(exit_code),
        closed,
    }
}

/// A session this host is not running: ended, with the exit code recorded when it ended (if
/// any).
fn stored_info(row: TermSessionRow) -> TermSession {
    TermSession {
        id: row.id,
        title: row.title,
        cols: row.cols,
        rows: row.rows,
        created: row.created,
        alive: false,
        exit_code: row.exit_code,
    }
}

fn not_found(id: &str) -> ProtoError {
    ProtoError::not_found(format!("terminal session {id}"))
}

impl Terminals {
    /// A receiver of every live output chunk from now on.
    pub fn subscribe_output(&self) -> broadcast::Receiver<TermChunk> {
        self.chunks.subscribe()
    }

    fn get(&self, id: &str) -> Option<Arc<Session>> {
        self.sessions.lock().ok().and_then(|m| m.get(id).cloned())
    }

    /// At host start: sessions stored as open belong to an earlier run and have ended.
    pub fn recover(&self, ctx: &HostCtx) {
        let Ok(store) = ctx.store() else { return };
        let rows = match store.term_sessions() {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("cannot list stored terminal sessions: {e}");
                return;
            }
        };
        let live: Vec<String> = self
            .sessions
            .lock()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        let now = ctx.now();
        for mut row in rows {
            if row.closed.is_none() && !live.contains(&row.id) {
                row.closed = Some(now);
                if let Err(e) = store.upsert_term_session(&row) {
                    tracing::warn!("cannot mark a terminal session ended: {e}");
                }
            }
        }
    }

    pub async fn list(&self, ctx: &Arc<HostCtx>) -> Result<Vec<TermSession>, ProtoError> {
        let rows = ctx.store()?.term_sessions().map_err(store_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            match self.get(&row.id) {
                Some(s) => out.push(s.info()),
                None => out.push(stored_info(row)),
            }
        }
        // Open first, then newest first (the store's order, with live state applied).
        out.sort_by(|a, b| b.alive.cmp(&a.alive).then(b.created.cmp(&a.created)));
        Ok(out)
    }

    pub async fn open(
        &self,
        ctx: &Arc<HostCtx>,
        p: TermOpenParams,
    ) -> Result<TermSession, ProtoError> {
        let (cols, rows) = size(p.cols, p.rows)?;
        let (program, default_title) = resolve_shell(p.shell.as_deref())?;
        let cwd = match p.cwd.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            Some(c) => {
                let c = PathBuf::from(c);
                if !c.is_dir() {
                    return Err(ProtoError::bad_request(
                        "the working folder does not exist on the host",
                    ));
                }
                Some(c)
            }
            None => home_dir(),
        };
        let title = p
            .title
            .map(|t| {
                t.chars()
                    .filter(|c| !c.is_control())
                    .take(64)
                    .collect::<String>()
            })
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| default_title.to_string());
        let args = login_args(&program)
            .iter()
            .map(|a| (*a).to_string())
            .collect();
        self.start(ctx, program, args, cwd, title, cols, rows).await
    }

    /// A terminal the host starts on a program of its own choosing instead of an interactive
    /// shell (first run's installer): `program` with exactly `args`, in the user's home folder.
    /// The session ends when the program does, and is listed, attached and closed like any
    /// other. Never reachable from the wire: `term.open` only offers the shells
    /// ([`resolve_shell`]).
    pub async fn run(
        &self,
        ctx: &Arc<HostCtx>,
        program: PathBuf,
        args: Vec<String>,
        title: &str,
    ) -> Result<TermSession, ProtoError> {
        let (cols, rows) = size(0, 0)?;
        self.start(
            ctx,
            program,
            args,
            home_dir(),
            title.to_string(),
            cols,
            rows,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)] // one session's whole description
    async fn start(
        &self,
        ctx: &Arc<HostCtx>,
        program: PathBuf,
        args: Vec<String>,
        cwd: Option<PathBuf>,
        title: String,
        cols: u16,
        rows: u16,
    ) -> Result<TermSession, ProtoError> {
        let id: Arc<str> = Arc::from(format!("term-{}", uuid::Uuid::new_v4().simple()));
        let now = ctx.now();

        let spawn_id = id.clone();
        let spawned = tokio::task::spawn_blocking(move || {
            spawn_pty(&program, &args, cwd.as_deref(), cols, rows)
        })
        .await
        .map_err(|_| ProtoError::internal("terminal spawn task failed"))??;
        let Spawned {
            master,
            reader,
            writer,
            child,
            killer,
            pid,
        } = spawned;

        let (input_tx, input_rx) = std_mpsc::channel::<Vec<u8>>();
        let session = Arc::new(Session {
            id: spawn_id,
            title,
            created: now,
            pid,
            output: Mutex::new(Output {
                ring: VecDeque::new(),
                end: 0,
            }),
            state: Mutex::new(SessionState {
                cols,
                rows,
                alive: true,
                exit_code: None,
                killed: false,
                done: false,
                forgotten: false,
            }),
            ended: Condvar::new(),
            input: Mutex::new(Some(input_tx)),
            master: Mutex::new(Some(master)),
            killer: Mutex::new(killer),
        });
        if let Err(e) = ctx.store()?.upsert_term_session(&row_of(&session, None)) {
            session.kill_tree();
            return Err(store_err(e));
        }
        if let Ok(mut m) = self.sessions.lock() {
            m.insert(id.to_string(), session.clone());
        }

        let (exit_tx, exit_rx) = std_mpsc::channel::<Option<i32>>();
        let spawn_thread = |name: String, f: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new().name(name).spawn(f)
        };
        // Writer: input in order.
        let r1 = spawn_thread(
            "nv-term-in".into(),
            Box::new(move || write_input(writer, input_rx)),
        );
        // Waiter: exit code, then close the pseudo console so the reader sees the end.
        let s2 = session.clone();
        let r2 = spawn_thread(
            "nv-term-wait".into(),
            Box::new(move || wait_child(child, &s2, exit_tx)),
        );
        // Reader: output to ring, store and broadcast; at the end, `term.closed`.
        let s3 = session.clone();
        let ctx3 = ctx.clone();
        let chunks = self.chunks.clone();
        let r3 = spawn_thread(
            "nv-term-out".into(),
            Box::new(move || read_output(&ctx3, &s3, reader, &chunks, exit_rx)),
        );
        if r1.is_err() || r2.is_err() || r3.is_err() {
            session.kill_tree();
            return Err(ProtoError::internal("cannot start the terminal threads"));
        }
        tracing::info!(session = %id, "terminal opened");
        Ok(session.info())
    }

    /// `term.attach` outside an event stream: the scrollback only.
    pub async fn attach(
        &self,
        ctx: &Arc<HostCtx>,
        p: TermIdParams,
    ) -> Result<TermAttachResult, ProtoError> {
        self.attach_at(ctx, &p.session_id).map(|(r, _)| r)
    }

    /// The scrollback and the output offset it ends at. The server's forwarder calls this in
    /// stream order and continues the stream from that offset.
    pub fn attach_at(
        &self,
        ctx: &HostCtx,
        session_id: &str,
    ) -> Result<(TermAttachResult, u64), ProtoError> {
        if let Some(s) = self.get(session_id) {
            let (bytes, end) = {
                let out = s
                    .output
                    .lock()
                    .map_err(|_| ProtoError::internal("terminal state poisoned"))?;
                (out.ring.iter().copied().collect::<Vec<u8>>(), out.end)
            };
            return Ok((
                TermAttachResult {
                    session: s.info(),
                    scrollback: nv_proto::Bytes(bytes),
                    offset: end,
                },
                end,
            ));
        }
        let store = ctx.store()?;
        let row = store
            .term_sessions()
            .map_err(store_err)?
            .into_iter()
            .find(|r| r.id == session_id)
            .ok_or_else(|| not_found(session_id))?;
        let bytes = store.scrollback(session_id, STORE_MAX).map_err(store_err)?;
        // This host never ran the session: its whole output is unknown, so the offset is the
        // stored scrollback's length (no more output follows).
        let offset = bytes.len() as u64;
        Ok((
            TermAttachResult {
                offset,
                session: stored_info(row),
                scrollback: nv_proto::Bytes(bytes),
            },
            // An ended session produces no more output.
            u64::MAX,
        ))
    }

    /// Output from offset `from` to the end (from the ring's start if `from` is older), and the
    /// end offset. `None` for a session not running in this host.
    pub fn read_from(&self, session_id: &str, from: u64) -> Option<(Vec<u8>, u64)> {
        let s = self.get(session_id)?;
        let out = s.output.lock().ok()?;
        let start = out.end - out.ring.len() as u64;
        let skip = usize::try_from(from.saturating_sub(start)).ok()?;
        let bytes = out.ring.iter().skip(skip).copied().collect();
        Some((bytes, out.end))
    }

    pub async fn input(&self, ctx: &Arc<HostCtx>, p: TermInputParams) -> Result<Empty, ProtoError> {
        let _ = ctx;
        if p.data.0.len() > MAX_INPUT {
            return Err(ProtoError::bad_request("input too large"));
        }
        let s = self
            .get(&p.session_id)
            .ok_or_else(|| not_found(&p.session_id))?;
        if !s.alive() {
            return Err(ProtoError::conflict("the terminal session has ended"));
        }
        let sent = s
            .input
            .lock()
            .ok()
            .and_then(|i| i.as_ref().map(|tx| tx.send(p.data.0).is_ok()))
            .unwrap_or(false);
        if sent {
            Ok(Empty {})
        } else {
            Err(ProtoError::conflict("the terminal session has ended"))
        }
    }

    pub async fn resize(
        &self,
        ctx: &Arc<HostCtx>,
        p: TermResizeParams,
    ) -> Result<Empty, ProtoError> {
        let (cols, rows) = size(p.cols, p.rows)?;
        let s = self
            .get(&p.session_id)
            .ok_or_else(|| not_found(&p.session_id))?;
        {
            let master = s
                .master
                .lock()
                .map_err(|_| ProtoError::internal("terminal state poisoned"))?;
            let Some(m) = master.as_ref() else {
                return Err(ProtoError::conflict("the terminal session has ended"));
            };
            m.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|_| ProtoError::internal("cannot resize the terminal"))?;
        }
        if let Ok(mut st) = s.state.lock() {
            st.cols = cols;
            st.rows = rows;
        }
        if s.alive()
            && let Err(e) = ctx.store()?.upsert_term_session(&row_of(&s, None))
        {
            tracing::warn!("cannot store a terminal size: {e}");
        }
        Ok(Empty {})
    }

    /// Kill the session's process tree (if running), wait for it to end, and forget it.
    pub async fn close(&self, ctx: &Arc<HostCtx>, p: TermIdParams) -> Result<Empty, ProtoError> {
        let id = p.session_id;
        let session = self.get(&id);
        match session {
            Some(s) => {
                let s2 = s.clone();
                let done = tokio::task::spawn_blocking(move || {
                    s2.kill_tree();
                    s2.wait_done(END_WAIT)
                })
                .await
                .unwrap_or(false);
                if !done {
                    tracing::warn!(session = %id, "terminal did not end in time after kill");
                }
                if let Ok(mut st) = s.state.lock() {
                    st.forgotten = true;
                }
                if let Ok(mut m) = self.sessions.lock() {
                    m.remove(&id);
                }
            }
            None => {
                let exists = ctx
                    .store()?
                    .term_sessions()
                    .map_err(store_err)?
                    .iter()
                    .any(|r| r.id == id);
                if !exists {
                    return Err(not_found(&id));
                }
            }
        }
        match ctx.store()?.remove_term_session(&id) {
            Ok(()) | Err(nv_store::StoreError::NotFound { .. }) => {}
            Err(e) => return Err(store_err(e)),
        }
        tracing::info!(session = %id, "terminal closed");
        Ok(Empty {})
    }

    /// Kill every session at host shutdown (scrollback is already stored; the sessions are
    /// listed as ended after a restart).
    pub async fn shutdown(&self, ctx: &Arc<HostCtx>) {
        let _ = ctx;
        let all: Vec<Arc<Session>> = self
            .sessions
            .lock()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        if all.is_empty() {
            return;
        }
        let _ = tokio::task::spawn_blocking(move || {
            for s in &all {
                if s.alive() {
                    if let Ok(mut st) = s.state.lock() {
                        st.killed = true;
                    }
                    s.kill_tree();
                }
            }
            for s in &all {
                s.wait_done(END_WAIT);
            }
        })
        .await;
    }

    /// Process ids of the live sessions' shells (tests check none survive).
    pub fn shell_pids(&self) -> Vec<u32> {
        self.sessions
            .lock()
            .map(|m| {
                m.values()
                    .filter(|s| s.alive())
                    .filter_map(|s| s.pid)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The shell's process id of one session.
    pub fn pid_of(&self, session_id: &str) -> Option<u32> {
        self.get(session_id).and_then(|s| s.pid)
    }

    /// A session this host is running right now, as `term.list` shows it; `None` once it has
    /// ended or was closed.
    pub fn running(&self, session_id: &str) -> Option<TermSession> {
        self.get(session_id).filter(|s| s.alive()).map(|s| s.info())
    }
}

struct Spawned {
    master: Box<dyn MasterPty + Send>,
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    pid: Option<u32>,
}

fn spawn_pty(
    program: &Path,
    args: &[String],
    cwd: Option<&Path>,
    cols: u16,
    rows: u16,
) -> Result<Spawned, ProtoError> {
    let pty = native_pty_system();
    let pair = pty
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|_| ProtoError::internal("cannot open a pseudo terminal"))?;
    let mut cmd = CommandBuilder::new(program);
    for a in args {
        cmd.arg(a);
    }
    if let Some(c) = cwd {
        cmd.cwd(c);
    }
    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|_| ProtoError::internal("cannot start the shell"))?;
    drop(pair.slave);
    let pid = child.process_id();
    let killer = child.clone_killer();
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|_| ProtoError::internal("cannot read the terminal"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|_| ProtoError::internal("cannot write to the terminal"))?;
    Ok(Spawned {
        master: pair.master,
        reader,
        writer,
        child,
        killer,
        pid,
    })
}

fn write_input(mut writer: Box<dyn Write + Send>, rx: std_mpsc::Receiver<Vec<u8>>) {
    while let Ok(data) = rx.recv() {
        if writer
            .write_all(&data)
            .and_then(|_| writer.flush())
            .is_err()
        {
            return;
        }
    }
}

fn wait_child(
    mut child: Box<dyn portable_pty::Child + Send + Sync>,
    s: &Session,
    exit: std_mpsc::Sender<Option<i32>>,
) {
    let code = child
        .wait()
        .ok()
        .map(|st| i32::try_from(st.exit_code()).unwrap_or(i32::MAX));
    let _ = exit.send(code);
    // Let the last output drain, then close the pseudo console: the reader then sees EOF.
    std::thread::sleep(Duration::from_millis(150));
    if let Ok(mut m) = s.master.lock() {
        m.take();
    }
    if let Ok(mut i) = s.input.lock() {
        i.take();
    }
}

fn read_output(
    ctx: &HostCtx,
    s: &Session,
    mut reader: Box<dyn Read + Send>,
    chunks: &broadcast::Sender<TermChunk>,
    exit: std_mpsc::Receiver<Option<i32>>,
) {
    let mut buf = vec![0u8; 16 << 10];
    let mut since_trim: u64 = 0;
    let mut cursor_answered = false;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let data: Arc<[u8]> = Arc::from(&buf[..n]);
        // ConPTY starts by asking where the cursor is (`ESC[6n`, it inherits the cursor) and
        // draws nothing until it hears back. The session is new, so the answer is row 1, col 1;
        // answering here keeps the shell alive with no client attached.
        if !cursor_answered && data.windows(4).any(|w| w == b"\x1b[6n") {
            cursor_answered = true;
            if let Ok(i) = s.input.lock()
                && let Some(tx) = i.as_ref()
            {
                let _ = tx.send(b"\x1b[1;1R".to_vec());
            }
        }
        if let Ok(mut out) = s.output.lock() {
            let offset = out.end;
            out.end += n as u64;
            out.ring.extend(data.iter().copied());
            let excess = out.ring.len().saturating_sub(RING_MAX);
            out.ring.drain(..excess);
            // Under the lock, so chunks go out in offset order.
            let _ = chunks.send(TermChunk {
                session_id: s.id.clone(),
                offset,
                data: data.clone(),
            });
        }
        if let Ok(store) = ctx.store() {
            if let Err(e) = store.append_scrollback(&s.id, ctx.now(), &data) {
                tracing::debug!(session = %s.id, "cannot store scrollback: {e}");
            }
            since_trim += n as u64;
            if since_trim >= TRIM_EVERY {
                since_trim = 0;
                let _ = store.trim_scrollback(&s.id, STORE_MAX);
            }
        }
    }
    let exit_code = exit.recv_timeout(END_WAIT).ok().flatten();
    let (forgotten, exit_code) = {
        let Ok(mut st) = s.state.lock() else { return };
        st.alive = false;
        // Killed at host exit: the code is the kill's, not the shell's; record it as unknown.
        st.exit_code = if st.killed { None } else { exit_code };
        (st.forgotten, st.exit_code)
    };
    if !forgotten && let Ok(store) = ctx.store() {
        let _ = store.trim_scrollback(&s.id, STORE_MAX);
        if let Err(e) = store.upsert_term_session(&row_of(s, Some(ctx.now()))) {
            tracing::warn!(session = %s.id, "cannot mark a terminal session ended: {e}");
        }
    }
    if let Err(e) = ctx.bus.publish(
        Event::TermClosed {
            session_id: s.id.to_string(),
            exit_code,
        },
        ctx.now(),
    ) {
        tracing::warn!("cannot publish term.closed: {e}");
    }
    if let Ok(mut st) = s.state.lock() {
        st.done = true;
    }
    s.ended.notify_all();
    tracing::info!(session = %s.id, "terminal ended");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exists(list: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |p: &Path| list.iter().any(|x| Path::new(x) == p)
    }

    #[test]
    fn the_mac_terminal_is_the_login_shell() {
        let all = exists(&["/bin/zsh", "/bin/bash", "/bin/sh", "/opt/homebrew/bin/fish"]);
        let pick = |shell: Option<&str>| unix_shell(None, shell.map(Path::new), None, &all);
        assert_eq!(
            pick(Some("/bin/bash")).unwrap(),
            (PathBuf::from("/bin/bash"), "bash")
        );
        assert_eq!(
            pick(Some("/opt/homebrew/bin/fish")).unwrap(),
            (PathBuf::from("/opt/homebrew/bin/fish"), "fish")
        );
        // No $SHELL, a relative one, one that does not exist, one that is not a login shell:
        // macOS's default.
        for odd in [
            None,
            Some("zsh"),
            Some("/usr/local/bin/zsh"),
            Some("/usr/bin/python3"),
            Some("/Applications/Evil.app/Contents/MacOS/sh-helper"),
        ] {
            assert_eq!(
                pick(odd).unwrap(),
                (PathBuf::from("/bin/zsh"), "zsh"),
                "{odd:?}"
            );
        }
        let only_sh = exists(&["/bin/sh"]);
        assert_eq!(
            unix_shell(Some("login"), None, None, &only_sh).unwrap(),
            (PathBuf::from("/bin/sh"), "Shell")
        );
        assert!(unix_shell(None, None, None, &exists(&[])).is_err());
        // PowerShell 7 only from an absolute PATH folder; the Windows shells do not exist.
        let pwsh = exists(&["/usr/local/bin/pwsh"]);
        let path = std::env::join_paths(["relative", "/usr/local/bin"]).unwrap();
        assert_eq!(
            unix_shell(Some("pwsh"), None, Some(&path), &pwsh).unwrap(),
            (Path::new("/usr/local/bin").join("pwsh"), "PowerShell")
        );
        assert!(unix_shell(Some("pwsh"), None, None, &pwsh).is_err());
        for windows_only in ["powershell", "cmd"] {
            let e = unix_shell(Some(windows_only), None, None, &all).unwrap_err();
            assert_eq!(e.code, nv_proto::ErrorCode::Unavailable, "{windows_only}");
        }
        assert!(unix_shell(Some("ksh93 -c x"), None, None, &all).is_err());
    }

    #[test]
    fn shells_start_as_login_shells_on_unix_only() {
        assert_eq!(login_args(Path::new(r"C:\pwsh\pwsh.exe")), ["-NoLogo"]);
        assert_eq!(login_args(Path::new("powershell.exe")), ["-NoLogo"]);
        assert!(login_args(Path::new("cmd.exe")).is_empty());
        let zsh = login_args(Path::new("/bin/zsh"));
        if cfg!(unix) {
            assert_eq!(zsh, ["-l"]);
            assert_eq!(login_args(Path::new("/opt/homebrew/bin/fish")), ["-l"]);
            assert_eq!(login_args(Path::new("/usr/local/bin/pwsh")), ["-NoLogo"]);
        } else {
            assert!(zsh.is_empty(), "Windows starts no login shell");
        }
    }
}
