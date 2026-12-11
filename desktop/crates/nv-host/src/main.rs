//! `nostavio-host`: the background process.
//!
//! ```text
//! nostavio-host [--data-dir <dir>] [--demo] [--port <n>] [--no-tray]
//! nostavio-host --sandbox [--sandbox-headless] [--sandbox-jobs <n>] [--data-dir <dir>]
//!               [--sandbox-fill-agent codex | --sandbox-agent claude|codex]   (debug builds only)
//! ```
//!
//! Stops cleanly on Ctrl+C, on closing its console, on Windows logoff or shutdown, on `SIGTERM`
//! and `SIGHUP` (Unix), and on the tray's Quit. Logs go to stderr and, once the data folder is known, to `logs\host.log` in it
//! (rotated at 10 MB). Log lines carry ids, counts and error kinds, never personal data,
//! terminal contents, frames, keystrokes, codes, tokens or keys.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use clap::Parser;
use nv_host::HostConfig;

#[derive(Debug, Parser)]
#[command(
    name = "nostavio-host",
    version,
    about = "Nostavio host: runs applications on this PC"
)]
struct Args {
    /// Data folder (default: %LOCALAPPDATA%\Nostavio; with --demo, a fresh temp folder).
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Seed the fictional demo workspace into a fresh database (no tray icon).
    #[arg(long)]
    demo: bool,
    /// Loopback port (0: any free port; the port is written to host.json).
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// Do not show the tray icon.
    #[arg(long)]
    no_tray: bool,
    /// Sandbox: the real pipeline against local, fictional replica forms on 127.0.0.1, with a
    /// scripted stand-in for Claude Code. Nothing leaves this PC. A fresh temp data folder
    /// unless --data-dir names one (never the real one). No tray icon.
    #[arg(long, conflicts_with = "demo")]
    sandbox: bool,
    /// With --sandbox: run Chrome headless (tests); by default its window shows.
    #[arg(long, requires = "sandbox")]
    sandbox_headless: bool,
    /// With --sandbox, on a fresh data folder: also seed this many synthetic fictional postings
    /// into the Jobs catalog (at most 20000), for browsing at scale. The eight replica postings
    /// stay the ones to launch.
    #[arg(
        long,
        requires = "sandbox",
        default_value_t = 0,
        value_parser = clap::value_parser!(u32).range(0..=i64::from(nv_host::sandbox::MAX_SYNTHETIC_JOBS))
    )]
    sandbox_jobs: u32,
    /// DEBUG BUILDS ONLY (round 6), with --sandbox: the REAL agent CLI on this PC (only
    /// `codex`) fills the form fields the rules cannot place, through the host's tools on the
    /// replica forms; every other use stays on the stand-in. It uses that agent's own plan.
    #[cfg(debug_assertions)]
    #[arg(long, requires = "sandbox", value_name = "AGENT", value_parser = ["codex"])]
    sandbox_fill_agent: Option<String>,
    /// DEBUG BUILDS ONLY, with --sandbox: the REAL agent CLI on this PC (`claude` or `codex`)
    /// runs EVERY AI use, launched exactly as outside the sandbox. It reaches that agent's own
    /// model API and spends the signed-in user's plan. Replica forms, loopback-only Chrome.
    #[cfg(debug_assertions)]
    #[arg(
        long,
        requires = "sandbox",
        conflicts_with = "sandbox_fill_agent",
        value_name = "AGENT",
        value_parser = ["claude", "codex"]
    )]
    sandbox_agent: Option<String>,
    /// DEBUG BUILDS ONLY (round 6): record a passing confinement probe report (written by
    /// `nv-agent`'s ignored `agent_confinement` tests) in the data folder, then exit. The
    /// report must say every probe passed; it offers that agent version for form filling.
    #[cfg(debug_assertions)]
    #[arg(long, value_name = "REPORT_JSON")]
    record_probe: Option<PathBuf>,
    /// DEBUG BUILDS ONLY (Web view's joint test with the website): with --data-dir (never the
    /// real one), Web view may reach a website on this PC over plain http
    /// (`http://localhost:3000`), and the host runs as a test host does: the demo's fictional
    /// postings instead of job boards, no agent CLI, a fake browser, no GitHub. A website off
    /// this PC is refused.
    #[cfg(debug_assertions)]
    #[arg(long, requires = "data_dir", conflicts_with_all = ["demo", "sandbox"])]
    web_view_local_site: bool,
}

/// `--web-view-local-site` (debug builds): a test configuration for this data folder only.
#[cfg(debug_assertions)]
fn web_view_local_site(args: &Args) -> anyhow::Result<()> {
    if !args.web_view_local_site {
        return Ok(());
    }
    let Some(dir) = &args.data_dir else {
        anyhow::bail!("--web-view-local-site needs --data-dir");
    };
    let real = nv_host::paths::default_data_dir()?;
    let norm = |p: &Path| {
        std::path::absolute(p)
            .map(|a| {
                a.to_string_lossy()
                    .trim_end_matches(['\\', '/'])
                    .to_lowercase()
            })
            .unwrap_or_default()
    };
    if norm(dir) == norm(&real) {
        anyhow::bail!("--web-view-local-site never runs on the real data folder");
    }
    nv_host::services::net::set_test_overrides(
        dir,
        nv_host::services::net::TestOverrides {
            allow_loopback_http: true,
            ..Default::default()
        },
    );
    tracing::info!(
        "WEB VIEW LOCAL SITE: Web view may reach a website on this PC only; no job board, agent, browser or GitHub"
    );
    Ok(())
}

/// `--record-probe <report.json>` (debug builds only): the store's probe pass, nothing else.
#[cfg(debug_assertions)]
fn record_probe(data_dir: Option<PathBuf>, report: &Path) -> anyhow::Result<()> {
    let root = match data_dir {
        Some(d) => d,
        None => nv_host::paths::default_data_dir()?,
    };
    let data = nv_host::paths::DataDir::create(root)?;
    let store = nv_store::Store::open(&data.db())?;
    let text = std::fs::read_to_string(report)?;
    let v: serde_json::Value = serde_json::from_str(&text)?;
    match nv_host::services::automation::record_from_report(&store, &v, nv_core::Timestamp::now()) {
        Ok((kind, version)) => {
            tracing::info!("recorded the confinement probe pass for {kind} {version}");
            Ok(())
        }
        Err(e) => anyhow::bail!("not recorded: {e}"),
    }
}

/// `--sandbox-fill-agent` (debug builds; `None` in a release build, which has no such flag).
fn sandbox_fill_agent(args: &Args) -> Option<nv_core::AgentKind> {
    #[cfg(debug_assertions)]
    {
        args.sandbox_fill_agent
            .as_deref()
            .filter(|a| *a == "codex")
            .map(|_| nv_core::AgentKind::Codex)
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = args;
        None
    }
}

/// `--sandbox-agent` (debug builds; `None` in a release build, which has no such flag).
fn sandbox_agent(args: &Args) -> Option<nv_core::AgentKind> {
    #[cfg(debug_assertions)]
    {
        match args.sandbox_agent.as_deref() {
            Some("claude") => Some(nv_core::AgentKind::Claude),
            Some("codex") => Some(nv_core::AgentKind::Codex),
            _ => None,
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = args;
        None
    }
}

/// Rotate the log file at this size.
const LOG_ROTATE_BYTES: u64 = 10 << 20;

/// The log file: `host.log`, moved to `host.log.1` (replacing the last one) when it passes the
/// limit, at start and while the host runs. A host left running for weeks therefore keeps at
/// most two files of that size.
#[derive(Default)]
struct LogFile {
    file: Option<File>,
    path: Option<PathBuf>,
    /// Bytes in the file now.
    written: u64,
}

impl LogFile {
    /// Open (or go on with) `host.log` in `logs`, rotating first when it is over `limit`.
    fn open(logs: &Path, limit: u64) -> std::io::Result<LogFile> {
        let path = logs.join("host.log");
        let mut log = LogFile {
            file: None,
            written: std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
            path: Some(path),
        };
        if log.written > limit {
            log.rotate();
        }
        log.reopen()?;
        Ok(log)
    }

    fn reopen(&mut self) -> std::io::Result<()> {
        if let Some(path) = &self.path {
            self.file = Some(OpenOptions::new().create(true).append(true).open(path)?);
        }
        Ok(())
    }

    /// Move the file aside. It is closed first (Windows does not rename an open file); if the
    /// move fails the same file is gone on with, and the next write tries again.
    fn rotate(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.file = None;
        if std::fs::rename(&path, path.with_extension("log.1")).is_ok() {
            self.written = 0;
        }
    }

    /// Never logs (this is the log's own writer); a failure only loses the line.
    fn write(&mut self, buf: &[u8], limit: u64) {
        if self.path.is_none() {
            return;
        }
        if self.written > limit {
            self.rotate();
        }
        if self.file.is_none() && self.reopen().is_err() {
            return;
        }
        if let Some(f) = self.file.as_mut()
            && f.write_all(buf).is_ok()
        {
            self.written += buf.len() as u64;
        }
    }
}

/// Log output: stderr always, plus the log file once it is attached.
#[derive(Clone, Default)]
struct Sink {
    file: Arc<Mutex<LogFile>>,
}

struct SinkWriter {
    file: Arc<Mutex<LogFile>>,
}

impl Write for SinkWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Ok(mut f) = self.file.lock() {
            f.write(buf, LOG_ROTATE_BYTES);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Ok(mut f) = self.file.lock()
            && let Some(f) = f.file.as_mut()
        {
            let _ = f.flush();
        }
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Sink {
    type Writer = SinkWriter;
    fn make_writer(&'a self) -> SinkWriter {
        SinkWriter {
            file: self.file.clone(),
        }
    }
}

impl Sink {
    fn attach(&self, logs: &Path) {
        match LogFile::open(logs, LOG_ROTATE_BYTES) {
            Ok(log) => {
                if let Ok(mut slot) = self.file.lock() {
                    *slot = log;
                }
            }
            Err(e) => tracing::warn!("cannot open the log file: {}", e.kind()),
        }
    }
}

/// Resolves when Windows asks the process to stop (console closed, logoff, shutdown).
#[cfg(windows)]
async fn system_stop() -> &'static str {
    use tokio::signal::windows::{ctrl_close, ctrl_logoff, ctrl_shutdown};
    let (close, logoff, shutdown) = (ctrl_close(), ctrl_logoff(), ctrl_shutdown());
    match (close, logoff, shutdown) {
        (Ok(mut c), Ok(mut l), Ok(mut s)) => tokio::select! {
            _ = c.recv() => "console closed",
            _ = l.recv() => "logoff",
            _ = s.recv() => "system shutdown",
        },
        _ => std::future::pending().await,
    }
}

/// Resolves when the system asks the process to stop (the macOS port): `SIGTERM` (logout,
/// shutdown, `kill`, launchd) or `SIGHUP` (its terminal closed). The same clean shutdown as
/// Ctrl+C and the Windows console events follows. Unverified on a Mac.
#[cfg(unix)]
async fn system_stop() -> &'static str {
    use tokio::signal::unix::{SignalKind, signal};
    match (
        signal(SignalKind::terminate()),
        signal(SignalKind::hangup()),
    ) {
        (Ok(mut term), Ok(mut hup)) => tokio::select! {
            _ = term.recv() => "SIGTERM",
            _ = hup.recv() => "SIGHUP",
        },
        _ => std::future::pending().await,
    }
}

#[cfg(not(any(windows, unix)))]
async fn system_stop() -> &'static str {
    std::future::pending().await
}

fn main() -> anyhow::Result<()> {
    // Security round (H3): `nostavio-host --nv-child <job> ...` is the host's own short-lived
    // child for one untrusted file (a PDF's text, a template's preview); it does that job and
    // exits, before logging, the runtime or any thread.
    if let Some(code) = nv_host::services::import::child::main_if_child() {
        std::process::exit(code);
    }
    let sink = Sink::default();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_ansi(false)
        .with_writer(sink.clone())
        .init();
    let args = Args::parse();
    #[cfg(debug_assertions)]
    if let Some(report) = &args.record_probe {
        return record_probe(args.data_dir.clone(), report);
    }
    #[cfg(debug_assertions)]
    web_view_local_site(&args)?;
    // Security round (H9j): the data folder (and so `host.json` with the local token) for this
    // user only where the platform lets us say so (`server::private`). The demo's folder is a
    // fresh temp folder of its own.
    if !args.demo {
        let dir = match &args.data_dir {
            Some(d) => Some(d.clone()),
            None if !args.sandbox => nv_host::paths::default_data_dir().ok(),
            None => None,
        };
        if let Some(d) = dir {
            nv_host::server::private::restrict_data_dir(&d);
        }
    }
    let fill_agent = sandbox_fill_agent(&args);
    let agent = sandbox_agent(&args);
    // macOS: the login shell's PATH, once, before any other thread exists (an app opened from
    // Finder has launchd's minimal PATH; `nv_host::login_path`).
    #[cfg(target_os = "macos")]
    nv_host::login_path::apply_at_start();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("nv-host")
        .build()?;
    rt.block_on(async move {
        let config = HostConfig {
            data_dir: args.data_dir,
            demo: args.demo,
            port: args.port,
            sandbox: args.sandbox.then_some(nv_host::sandbox::SandboxOptions {
                headless: args.sandbox_headless,
                jobs: args.sandbox_jobs,
                fill_agent,
                agent,
                agent_program: None,
            }),
        };
        // `--web-view-local-site` (debug builds): the demo's fictional postings instead of an
        // empty feed, so an application can be added and move on (and send its status line).
        #[cfg(debug_assertions)]
        let inject = nv_host::Inject {
            feed: args
                .web_view_local_site
                .then(|| std::sync::Arc::new(nv_feed::FakeFeed::demo()) as _),
            ..Default::default()
        };
        #[cfg(not(debug_assertions))]
        let inject = nv_host::Inject::default();
        let host = nv_host::start_with(config, inject).await?;
        sink.attach(&host.ctx.data.logs());
        tracing::info!(
            version = env!("CARGO_PKG_VERSION"),
            demo = args.demo,
            sandbox = args.sandbox,
            "nostavio-host started"
        );
        if let Some(site) = &host.sandbox_site
            && (host.outside.sandbox_agent || host.outside.fill_agent)
        {
            tracing::info!(
                data = %host.ctx.data.root.display(),
                site = %site.url("/"),
                "SANDBOX: fictional postings on local replica forms; the REAL agent CLI reaches its own model API on the signed-in user's plan"
            );
        } else if let Some(site) = &host.sandbox_site {
            tracing::info!(
                data = %host.ctx.data.root.display(),
                site = %site.url("/"),
                "SANDBOX: fictional postings on local replica forms; nothing leaves this PC"
            );
        }
        let quit = host.shutdown_sender();
        let mut quit_rx = quit.subscribe();
        let tray = if args.no_tray || args.demo || args.sandbox {
            None
        } else {
            nv_host::services::tray::start(&host.ctx, quit)
        };
        tokio::select! {
            r = tokio::signal::ctrl_c() => {
                r?;
                tracing::info!("Ctrl+C: shutting down");
            }
            why = system_stop() => tracing::info!("{why}: shutting down"),
            _ = quit_rx.changed() => tracing::info!("quit requested"),
        }
        drop(tray);
        host.shutdown().await;
        anyhow::Ok(())
    })
}

#[cfg(test)]
mod log_tests {
    use super::*;

    fn size(p: &Path) -> u64 {
        std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
    }

    #[test]
    fn the_log_rotates_while_the_host_runs() {
        let dir = tempfile::tempdir().unwrap();
        let (now, old) = (dir.path().join("host.log"), dir.path().join("host.log.1"));
        let mut log = LogFile::open(dir.path(), 100).unwrap();
        let line = [b'x'; 60];

        log.write(&line, 100);
        log.write(&line, 100);
        // Over the limit now; the next line starts a new file.
        assert_eq!((size(&now), old.exists()), (120, false));
        log.write(&line, 100);
        assert_eq!((size(&now), size(&old)), (60, 120));

        // The next rotation replaces the last one: never more than two files.
        log.write(&line, 100);
        log.write(&line, 100);
        assert_eq!((size(&now), size(&old)), (60, 120));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_large_log_is_rotated_at_start_and_a_small_one_is_gone_on_with() {
        let dir = tempfile::tempdir().unwrap();
        let (now, old) = (dir.path().join("host.log"), dir.path().join("host.log.1"));
        std::fs::write(&now, [b'x'; 50]).unwrap();
        let mut log = LogFile::open(dir.path(), 100).unwrap();
        log.write(b"more", 100);
        assert_eq!((size(&now), old.exists()), (54, false));
        drop(log);

        std::fs::write(&now, [b'x'; 150]).unwrap();
        let mut log = LogFile::open(dir.path(), 100).unwrap();
        log.write(b"new", 100);
        assert_eq!((size(&now), size(&old)), (3, 150));
    }

    #[test]
    fn a_sink_with_no_file_attached_writes_nothing() {
        let mut log = LogFile::default();
        log.write(b"early line", 100);
        assert!(log.file.is_none());
    }
}
