//! Untrusted files in a short-lived child process (security round, H3).
//!
//! A résumé PDF (the rules reader's text, and the AI import's), and the Typst an agent wrote
//! when a template is rebuilt, are parsed or laid out by libraries with no time or memory limit
//! of their own. A hostile file, or a paired device's upload, could make them run forever or
//! take all the memory and kill the host. So the host never does that work in its own process:
//! it starts ITS OWN EXECUTABLE again with a hidden subcommand ([`FLAG`]: `nostavio-host
//! --nv-child <job> <memory bytes> <seconds>`), hands the input on stdin, reads the answer on
//! stdout, and the child exits after the one job ([`main_if_child`] runs before anything
//! else in `main.rs`).
//!
//! Limits ([`Caps`]): the input's size is checked BEFORE the child starts; then a wall-clock
//! limit (the parent kills the child when it passes) and a memory limit:
//!
//! - Windows: the child is created suspended, put in a job object (`KILL_ON_JOB_CLOSE`, a
//!   per-process memory limit, one active process so it cannot start another, a CPU-time
//!   limit, `DIE_ON_UNHANDLED_EXCEPTION`) and only then resumed. It inherits exactly two
//!   handles, its stdin and stdout pipes (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`), no stderr, no
//!   console, an environment of `SystemRoot` only, the temp folder as its working folder.
//! - Unix (the macOS port): a plain spawn (every file the host opens is close-on-exec, so it
//!   inherits its three standard descriptors only: the two pipes and `/dev/null`), an empty
//!   environment; the child sets its own address-space limit (`RLIMIT_AS`) and CPU limit
//!   (`RLIMIT_CPU`) before it reads a byte, and the parent's wall-clock limit kills it. Whether
//!   macOS enforces `RLIMIT_AS` is unverified (no Mac here); the time limit holds everywhere.
//!
//! A limit or a failure is a plain sentence to the user ([`sentence`]), never a crash.
//!
//! Debug builds only, for the tests: an input holding [`DEBUG_HANG`] makes the child wait
//! forever (the time limit), one holding [`DEBUG_ALLOC`] makes it take memory until it fails
//! (the memory limit). Release builds ignore both.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::ctx::HostCtx;

/// The hidden subcommand.
pub const FLAG: &str = "--nv-child";

/// Debug builds: an input holding this makes the child hang (tests of the time limit).
pub const DEBUG_HANG: &[u8] = b"NV-DEBUG-CHILD-HANG";
/// Debug builds: an input holding this makes the child take memory until it fails.
pub const DEBUG_ALLOC: &[u8] = b"NV-DEBUG-CHILD-ALLOC";

const MIB: usize = 1024 * 1024;

/// The one job a child does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// A PDF's raw text (`nv_import::extract::pdf_text`): input the PDF, output the text.
    PdfText,
    /// The AI import's résumé text (`nv_agent::extract_resume_text`): input the file's path
    /// (the parent checked its size), output the text.
    ResumeText,
    /// A rebuilt template's preview: input [`PreviewIn`] as JSON, output [`PreviewOut`].
    TemplatePreview,
}

impl Job {
    pub fn name(self) -> &'static str {
        match self {
            Job::PdfText => "pdf-text",
            Job::ResumeText => "resume-text",
            Job::TemplatePreview => "template-preview",
        }
    }

    fn from_name(s: &str) -> Option<Job> {
        [Job::PdfText, Job::ResumeText, Job::TemplatePreview]
            .into_iter()
            .find(|j| j.name() == s)
    }

    /// The limits in force for this job.
    pub fn caps(self) -> Caps {
        match self {
            Job::PdfText => Caps {
                input_bytes: 20 * MIB,
                output_bytes: 8 * MIB,
                time: Duration::from_secs(30),
                memory: 512 * MIB as u64,
            },
            Job::ResumeText => Caps {
                input_bytes: 32 * 1024,
                output_bytes: 8 * MIB,
                time: Duration::from_secs(30),
                memory: 512 * MIB as u64,
            },
            Job::TemplatePreview => Caps {
                input_bytes: 4 * MIB,
                output_bytes: 64 * MIB,
                time: Duration::from_secs(60),
                memory: 1024 * MIB as u64,
            },
        }
    }
}

/// One job's limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    /// The input, checked before the child starts.
    pub input_bytes: usize,
    /// The answer read back at most (more: the child is stopped).
    pub output_bytes: usize,
    /// Wall clock, from the start of the child.
    pub time: Duration,
    /// Windows: committed memory of the process (job object); Unix: its address space.
    pub memory: u64,
}

/// The longest template source a rebuild may render (a full résumé template is a few KiB).
pub const MAX_TEMPLATE_SOURCE: usize = 512 * 1024;

/// What a child run ended in.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChildError {
    #[error("the input is over its size limit")]
    TooLarge,
    #[error("the child passed its time limit")]
    TimedOut,
    #[error("the child passed its memory limit")]
    OutOfMemory,
    /// The job's own plain sentence (a file that is not a PDF, a template that does not
    /// compile).
    #[error("{0}")]
    Refused(String),
    /// It could not start, crashed, or answered nothing usable.
    #[error("the child failed")]
    Failed,
}

/// The plain sentence the user reads for a failed `job`.
pub fn sentence(job: Job, e: &ChildError) -> String {
    let (what, it) = match job {
        Job::PdfText | Job::ResumeText => ("Reading that file", "that file"),
        Job::TemplatePreview => ("Drawing the rebuilt layout", "the rebuilt layout"),
    };
    match e {
        ChildError::TooLarge => match job {
            Job::TemplatePreview => "The rebuilt layout is too large to draw.".to_string(),
            _ => format!(
                "That file is too large to read: at most {} MB.",
                job.caps().input_bytes / MIB
            ),
        },
        ChildError::TimedOut => {
            format!("{what} took too long, so Nostavio stopped it. Try another copy of it.")
        }
        ChildError::OutOfMemory => format!(
            "{what} needed too much memory, so Nostavio stopped it. Try another copy of it."
        ),
        ChildError::Refused(s) => s.clone(),
        ChildError::Failed => format!("Nostavio could not read {it} safely."),
    }
}

/// The limits for `job` on this host (a test configuration may shorten them).
pub fn caps_for(ctx: &HostCtx, job: Job) -> Caps {
    let o = crate::services::net::test_overrides(&ctx.data.root);
    let mut c = job.caps();
    if let Some(t) = o.child_time_limit {
        c.time = t;
    }
    if let Some(m) = o.child_memory_limit {
        c.memory = m;
    }
    c
}

/// The template preview's input.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewIn {
    pub doc: nv_core::ResumeDoc,
    pub source: String,
    pub scale: f32,
}

/// The template preview's answer: the PDF, its pages, and the first page as PNG (empty when
/// the renderer cannot draw).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewOut {
    pub pdf: nv_proto::Bytes,
    pub pages: u32,
    pub png: nv_proto::Bytes,
}

// ---------------------------------------------------------------- the parent

/// The host's own executable: this process when it is `nostavio-host`. In a debug build, the
/// host's tests run in a test binary below `target/<profile>` (`deps/`, or
/// `build/nv-host/<hash>/out/`), and cargo builds `nostavio-host` for them in
/// `target/<profile>`: the first one found walking up from the test binary.
pub fn child_exe() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let name = if cfg!(windows) {
        "nostavio-host.exe"
    } else {
        "nostavio-host"
    };
    if me.file_name().is_some_and(|n| n == name) {
        return Some(me);
    }
    #[cfg(debug_assertions)]
    for d in me.ancestors().skip(1).take(6) {
        let p = d.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Run `job` on `input` in a child process within `caps`. Blocking (callers use
/// `spawn_blocking`).
pub fn run(job: Job, input: &[u8], caps: Caps) -> Result<Vec<u8>, ChildError> {
    if input.len() > caps.input_bytes {
        return Err(ChildError::TooLarge);
    }
    let Some(exe) = child_exe() else {
        tracing::warn!("the host's own executable was not found; nothing parsed");
        return Err(ChildError::Failed);
    };
    let args = [
        FLAG.to_string(),
        job.name().to_string(),
        caps.memory.to_string(),
        caps.time.as_secs().max(1).to_string(),
    ];
    let ended = platform::run(&exe, &args, input, caps)?;
    let out = ended.output;
    match out.split_first() {
        Some((b'O', rest)) if ended.success => Ok(rest.to_vec()),
        Some((b'E', rest)) => Err(ChildError::Refused(
            String::from_utf8_lossy(rest).chars().take(400).collect(),
        )),
        _ => {
            tracing::info!(job = job.name(), "a child process ended without an answer");
            Err(ChildError::Failed)
        }
    }
}

/// What a finished child left: whether it exited with 0, and its answer.
struct Ended {
    success: bool,
    output: Vec<u8>,
}

/// Read at most `cap` bytes plus one (so "more than the cap" is seen).
fn read_capped(mut r: impl Read, cap: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = r
        .by_ref()
        .take(u64::try_from(cap).unwrap_or(u64::MAX).saturating_add(1))
        .read_to_end(&mut out);
    out
}

#[cfg(windows)]
#[allow(unsafe_code)] // Win32 process creation with a handle list, a job object and its limits.
mod platform {
    use std::fs::File;
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use std::path::Path;
    use std::time::Instant;

    use windows_sys::Win32::Foundation::{
        HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_LIMIT_PROCESS_TIME,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
        InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
        STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    };

    use super::{Caps, ChildError, Ended, read_capped};

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// One argument as `CommandLineToArgvW` reads it back.
    fn quote(arg: &str, out: &mut String) {
        if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
            out.push_str(arg);
            return;
        }
        out.push('"');
        let mut backslashes = 0;
        for c in arg.chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                    out.push('"');
                    backslashes = 0;
                }
                c => {
                    out.extend(std::iter::repeat_n('\\', backslashes));
                    out.push(c);
                    backslashes = 0;
                }
            }
        }
        out.extend(std::iter::repeat_n('\\', backslashes * 2));
        out.push('"');
    }

    /// A pipe: (read end, write end), both owned; `child_reads` makes the read end the one the
    /// child inherits (else the write end).
    fn pipe(child_reads: bool) -> Result<(OwnedHandle, OwnedHandle), ChildError> {
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: 1,
        };
        let mut r: HANDLE = std::ptr::null_mut();
        let mut w: HANDLE = std::ptr::null_mut();
        // SAFETY: two out-pointers to locals and a valid SECURITY_ATTRIBUTES.
        if unsafe { CreatePipe(&mut r, &mut w, &sa, 0) } == 0 {
            return Err(ChildError::Failed);
        }
        // SAFETY: both handles were just created by CreatePipe and are owned from here on.
        let (r, w) = unsafe {
            (
                OwnedHandle::from_raw_handle(r as RawHandle),
                OwnedHandle::from_raw_handle(w as RawHandle),
            )
        };
        // The parent's end is never inheritable.
        let ours = if child_reads { &w } else { &r };
        // SAFETY: a handle owned above.
        if unsafe { SetHandleInformation(ours.as_raw_handle() as HANDLE, HANDLE_FLAG_INHERIT, 0) }
            == 0
        {
            return Err(ChildError::Failed);
        }
        Ok((r, w))
    }

    /// A job object with the child's limits, closed (and the child killed) when dropped.
    fn job(caps: &Caps) -> Result<OwnedHandle, ChildError> {
        // SAFETY: no attributes, no name.
        let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if h.is_null() {
            return Err(ChildError::Failed);
        }
        // SAFETY: a handle CreateJobObjectW just returned, owned from here on.
        let job = unsafe { OwnedHandle::from_raw_handle(h as RawHandle) };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
            | JOB_OBJECT_LIMIT_PROCESS_TIME;
        info.BasicLimitInformation.ActiveProcessLimit = 1;
        // CPU time in 100 ns units: the wall-clock limit plus a little.
        let cpu = caps
            .time
            .as_secs()
            .saturating_add(5)
            .saturating_mul(10_000_000);
        info.BasicLimitInformation.PerProcessUserTimeLimit = i64::try_from(cpu).unwrap_or(i64::MAX);
        info.ProcessMemoryLimit = usize::try_from(caps.memory).unwrap_or(usize::MAX);
        // SAFETY: `info` is the structure this information class names, of its exact size.
        let ok = unsafe {
            SetInformationJobObject(
                job.as_raw_handle() as HANDLE,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(ChildError::Failed);
        }
        Ok(job)
    }

    /// The job's peak committed memory of one process.
    fn peak_memory(job: &OwnedHandle) -> usize {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: `info` is the structure this information class names, of its exact size.
        let ok = unsafe {
            QueryInformationJobObject(
                job.as_raw_handle() as HANDLE,
                JobObjectExtendedLimitInformation,
                (&raw mut info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            0
        } else {
            info.PeakProcessMemoryUsed
        }
    }

    pub(super) fn run(
        exe: &Path,
        args: &[String],
        input: &[u8],
        caps: Caps,
    ) -> Result<Ended, ChildError> {
        let (child_in, our_in) = pipe(true)?;
        let (our_out, child_out) = pipe(false)?;
        let job = job(&caps)?;

        // Exactly the two pipe ends are inherited.
        let inherit: [HANDLE; 2] = [
            child_in.as_raw_handle() as HANDLE,
            child_out.as_raw_handle() as HANDLE,
        ];
        let mut size: usize = 0;
        // SAFETY: the documented size query (null list, one attribute).
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        let mut list_buf = vec![0u64; size.div_ceil(8).max(1)];
        let list: LPPROC_THREAD_ATTRIBUTE_LIST = list_buf.as_mut_ptr().cast();
        // SAFETY: `list` points at `size` bytes (rounded up to whole u64s).
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
            return Err(ChildError::Failed);
        }
        // SAFETY: `inherit` outlives the attribute list's use (CreateProcessW below).
        let ok = unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                inherit.as_ptr().cast(),
                std::mem::size_of_val(&inherit),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            // SAFETY: initialised above.
            unsafe { DeleteProcThreadAttributeList(list) };
            return Err(ChildError::Failed);
        }

        // SAFETY: an all-zero STARTUPINFOEXW is valid; the fields used are set below.
        let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = inherit[0];
        si.StartupInfo.hStdOutput = inherit[1];
        si.StartupInfo.hStdError = std::ptr::null_mut();
        si.lpAttributeList = list;

        let mut line = String::new();
        quote(&exe.to_string_lossy(), &mut line);
        for a in args {
            line.push(' ');
            quote(a, &mut line);
        }
        let mut cmd: Vec<u16> = line.encode_utf16().chain(std::iter::once(0)).collect();
        let app = wide(exe.as_os_str());
        // The environment: SystemRoot only (some system libraries need it).
        let mut env: Vec<u16> = Vec::new();
        if let Some(root) = std::env::var_os("SystemRoot") {
            env.extend("SystemRoot=".encode_utf16());
            env.extend(root.encode_wide());
            env.push(0);
        }
        env.push(0);
        env.push(0);
        let cwd = wide(std::env::temp_dir().as_os_str());
        let mut pi = PROCESS_INFORMATION {
            hProcess: std::ptr::null_mut(),
            hThread: std::ptr::null_mut(),
            dwProcessId: 0,
            dwThreadId: 0,
        };
        // SAFETY: every pointer is to a live, nul-terminated buffer above; the startup info is
        // the extended one with its attribute list; handles are inherited from the list only.
        let created = unsafe {
            CreateProcessW(
                app.as_ptr(),
                cmd.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_SUSPENDED
                    | CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                cwd.as_ptr(),
                &si.StartupInfo,
                &mut pi,
            )
        };
        // SAFETY: initialised above, no longer used.
        unsafe { DeleteProcThreadAttributeList(list) };
        drop(list_buf);
        if created == 0 {
            tracing::warn!(
                "cannot start the host's child process: {}",
                std::io::Error::last_os_error().kind()
            );
            return Err(ChildError::Failed);
        }
        // SAFETY: both handles CreateProcessW returned, owned from here on.
        let (process, thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(pi.hProcess as RawHandle),
                OwnedHandle::from_raw_handle(pi.hThread as RawHandle),
            )
        };
        // The child's ends are the child's now.
        drop(child_in);
        drop(child_out);
        // Into the job before it runs a single instruction of its own.
        // SAFETY: two live handles.
        if unsafe {
            AssignProcessToJobObject(
                job.as_raw_handle() as HANDLE,
                process.as_raw_handle() as HANDLE,
            )
        } == 0
        {
            // SAFETY: the suspended child, never resumed.
            unsafe { TerminateProcess(process.as_raw_handle() as HANDLE, 1) };
            return Err(ChildError::Failed);
        }
        // SAFETY: the child's main thread, suspended above.
        if unsafe { ResumeThread(thread.as_raw_handle() as HANDLE) } == u32::MAX {
            return Err(ChildError::Failed);
        }
        drop(thread);

        let started = Instant::now();
        let input = input.to_vec();
        let writer = std::thread::spawn(move || {
            let mut f = File::from(our_in);
            let _ = f.write_all(&input);
        });
        let cap = caps.output_bytes;
        let reader = std::thread::spawn(move || read_capped(File::from(our_out), cap));
        let ms = u32::try_from(caps.time.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: a live process handle.
        let waited = unsafe { WaitForSingleObject(process.as_raw_handle() as HANDLE, ms) };
        let timed_out = waited == WAIT_TIMEOUT;
        if waited != WAIT_OBJECT_0 {
            // SAFETY: the live job; every process in it ends.
            unsafe { TerminateJobObject(job.as_raw_handle() as HANDLE, 1) };
        }
        let mut code: u32 = 1;
        // SAFETY: a live process handle and a local out-parameter.
        unsafe { GetExitCodeProcess(process.as_raw_handle() as HANDLE, &mut code) };
        let peak = peak_memory(&job);
        drop(job);
        let output = reader.join().unwrap_or_default();
        let _ = writer.join();
        tracing::debug!(
            ms = started.elapsed().as_millis() as u64,
            code,
            peak,
            "a child process ended"
        );
        if timed_out {
            return Err(ChildError::TimedOut);
        }
        if output.len() > caps.output_bytes {
            return Err(ChildError::Failed);
        }
        let limit = usize::try_from(caps.memory).unwrap_or(usize::MAX);
        if code != 0 && peak >= limit / 10 * 9 {
            return Err(ChildError::OutOfMemory);
        }
        Ok(Ended {
            success: code == 0,
            output,
        })
    }
}

#[cfg(unix)]
mod platform {
    use std::io::Write;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::{Caps, ChildError, Ended, read_capped};

    pub(super) fn run(
        exe: &Path,
        args: &[String],
        input: &[u8],
        caps: Caps,
    ) -> Result<Ended, ChildError> {
        let mut child = Command::new(exe)
            .args(args)
            .env_clear()
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ChildError::Failed)?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ChildError::Failed);
        };
        let input = input.to_vec();
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
        let cap = caps.output_bytes;
        let reader = std::thread::spawn(move || read_capped(stdout, cap));
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if started.elapsed() >= caps.time => break None,
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break None,
            }
        };
        let Some(status) = status else {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            let _ = writer.join();
            return Err(ChildError::TimedOut);
        };
        let output = reader.join().unwrap_or_default();
        let _ = writer.join();
        if output.len() > caps.output_bytes {
            return Err(ChildError::Failed);
        }
        {
            use std::os::unix::process::ExitStatusExt;
            // SIGXCPU: the CPU limit the child set on itself.
            if status.signal() == Some(libc::SIGXCPU) {
                return Err(ChildError::TimedOut);
            }
        }
        Ok(Ended {
            success: status.success(),
            output,
        })
    }
}

#[cfg(not(any(windows, unix)))]
mod platform {
    use std::path::Path;

    use super::{Caps, ChildError, Ended};

    pub(super) fn run(_: &Path, _: &[String], _: &[u8], _: Caps) -> Result<Ended, ChildError> {
        Err(ChildError::Failed)
    }
}

// ---------------------------------------------------------------- the child

/// `nostavio-host --nv-child <job> <memory> <secs>`: do the one job and give the exit code.
/// `None` when this process is not a child (the host starts as usual). Called first thing in
/// `main`, before logging, the runtime or any thread.
pub fn main_if_child() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(FLAG) {
        return None;
    }
    let job = args.next().as_deref().and_then(Job::from_name);
    let memory: u64 = args.next().and_then(|m| m.parse().ok()).unwrap_or(0);
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(30);
    let Some(job) = job else {
        return Some(2);
    };
    limit_self(memory, secs);
    let cap = job.caps().input_bytes;
    let mut input = Vec::new();
    let _ = std::io::stdin()
        .lock()
        .take(u64::try_from(cap).unwrap_or(u64::MAX).saturating_add(1))
        .read_to_end(&mut input);
    if input.len() > cap {
        return Some(answer(Err("The input is too large.".to_string())));
    }
    #[cfg(debug_assertions)]
    debug_switches(&input);
    let r = std::panic::catch_unwind(|| do_job(job, &input));
    match r {
        Ok(out) => Some(answer(out)),
        Err(_) => Some(3),
    }
}

/// Write the answer (`O` and the payload, or `E` and a sentence); the exit code.
fn answer(r: Result<Vec<u8>, String>) -> i32 {
    let mut out = std::io::stdout().lock();
    let ok = match &r {
        Ok(payload) => out.write_all(b"O").and_then(|_| out.write_all(payload)),
        Err(s) => out
            .write_all(b"E")
            .and_then(|_| out.write_all(s.as_bytes())),
    };
    let _ = out.flush();
    match (ok, r) {
        (Ok(()), Ok(_)) => 0,
        (Ok(()), Err(_)) => 1,
        (Err(_), _) => 4,
    }
}

fn do_job(job: Job, input: &[u8]) -> Result<Vec<u8>, String> {
    match job {
        Job::PdfText => nv_import::extract::pdf_text(input)
            .map(String::into_bytes)
            .map_err(|e| e.to_string()),
        Job::ResumeText => {
            let path = std::str::from_utf8(input).map_err(|_| "Not a path.".to_string())?;
            nv_agent::extract_resume_text(Path::new(path))
                .map(String::into_bytes)
                .map_err(|e| e.to_string())
        }
        Job::TemplatePreview => {
            let p: PreviewIn =
                serde_json::from_slice(input).map_err(|_| "Not a preview.".to_string())?;
            preview(&p).map(|o| serde_json::to_vec(&o).unwrap_or_default())
        }
    }
}

/// The rebuilt template's preview, as `bank.rebuild_template` drew it in the host before.
fn preview(p: &PreviewIn) -> Result<PreviewOut, String> {
    use nv_render::Renderer as _;
    let renderer = nv_render::TypstRenderer::new(std::env::temp_dir())
        .map_err(|e| format!("the rebuilt template does not render: {e}"))?;
    let template = nv_render::TemplateRef {
        id: "rebuilt".into(),
        engine: nv_render::Engine::Typst,
        source: Some(p.source.clone()),
        full_line_bullets: false,
    };
    let rendered = renderer
        .render(&p.doc, &template)
        .map_err(|e| format!("the rebuilt template does not render: {e}"))?;
    let png = renderer
        .render_png(&p.doc, &template, p.scale)
        .unwrap_or_default();
    Ok(PreviewOut {
        pdf: nv_proto::Bytes(rendered.pdf),
        pages: rendered.pages,
        png: nv_proto::Bytes(png),
    })
}

/// Unix: the child's own address-space and CPU limits, before it reads its input. Windows: the
/// parent's job object holds them.
#[cfg(unix)]
#[allow(unsafe_code)] // two setrlimit calls on this process.
fn limit_self(memory: u64, secs: u64) {
    let set = |what, value: u64| {
        let lim = libc::rlimit {
            rlim_cur: value as libc::rlim_t,
            rlim_max: value as libc::rlim_t,
        };
        // SAFETY: a plain system call with a valid structure.
        unsafe { libc::setrlimit(what, &lim) };
    };
    if memory > 0 {
        set(libc::RLIMIT_AS, memory);
    }
    set(libc::RLIMIT_CPU, secs.saturating_add(5));
    set(libc::RLIMIT_CORE, 0);
}

#[cfg(not(unix))]
fn limit_self(_memory: u64, _secs: u64) {}

/// Debug builds only: the tests' switches ([`DEBUG_HANG`], [`DEBUG_ALLOC`]).
#[cfg(debug_assertions)]
fn debug_switches(input: &[u8]) {
    let has = |m: &[u8]| input.windows(m.len()).any(|w| w == m);
    if has(DEBUG_HANG) {
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    if has(DEBUG_ALLOC) {
        let mut held: Vec<Vec<u8>> = Vec::new();
        loop {
            let mut v = vec![0u8; 16 * MIB];
            for i in (0..v.len()).step_by(4096) {
                v[i] = 1;
            }
            held.push(v);
            std::hint::black_box(&held);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_and_sentences() {
        for j in [Job::PdfText, Job::ResumeText, Job::TemplatePreview] {
            assert_eq!(Job::from_name(j.name()), Some(j));
            for e in [
                ChildError::TooLarge,
                ChildError::TimedOut,
                ChildError::OutOfMemory,
                ChildError::Failed,
            ] {
                let s = sentence(j, &e);
                assert!(s.ends_with('.') && !s.contains("child"), "{s}");
            }
        }
        assert_eq!(
            sentence(Job::PdfText, &ChildError::TooLarge),
            "That file is too large to read: at most 20 MB."
        );
        assert_eq!(Job::from_name("rm"), None);
        assert!(Job::TemplatePreview.caps().memory > Job::PdfText.caps().memory);
    }

    #[test]
    fn an_input_over_its_cap_never_starts_a_child() {
        let caps = Caps {
            input_bytes: 4,
            ..Job::PdfText.caps()
        };
        assert_eq!(
            run(Job::PdfText, b"%PDF-1.7", caps),
            Err(ChildError::TooLarge)
        );
    }
}
