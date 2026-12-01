//! nv-host: the `nostavio-host` background process (build spec section 11).
//!
//! `start` opens the data folder, takes the single-instance lock, opens (and for `--demo`
//! seeds) the store, binds the WebSocket server on 127.0.0.1, writes `host.json` (port and
//! local token), and starts the services. `RunningHost::shutdown` stops everything cleanly and
//! removes `host.json`.
//!
//! The outside world (`ctx.deps`): a real host uses `nv_feed::HttpFeed`, the user's Claude Code
//! (found lazily; absence is a status, not a crash), Chrome on the dedicated profile (started on
//! first need, shut down on exit) and `nv_render::TypstRenderer`. [`start_with`] injects fakes
//! (tests); the demo workspace runs on fakes for the feed, the agent and the browser. Sandbox
//! mode ([`sandbox`]) runs the real pipeline on local replica forms with a stand-in agent.
//!
//! Layout: `server` (connections, auth, subscribe), `rpc` (method table), `reads` (methods
//! served from the store), `services/*` (one seam per concern, see `services`), `run` (the work
//! behind the run loop's effects), `bus` (journal + broadcast), `ctx` (shared state), `paths`,
//! `instance`.

pub mod bus;
pub mod ctx;
pub mod instance;
pub mod local_day;
pub mod login_path;
pub mod paths;
pub mod reads;
pub mod rpc;
pub mod run;
pub mod sandbox;
pub mod server;
pub mod services;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Context as _;
use nv_agent::Agent;
use nv_browser::Browser;
use nv_core::Timestamp;
use nv_feed::Feed;
use nv_proto::{ClaudeStatus, LocalEndpoint, PROTO_VERSION};
use nv_render::Renderer;
use nv_store::Store;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::bus::EventBus;
use crate::ctx::{Connections, Deps, HostCtx, open_reader};
use crate::paths::DataDir;
use crate::run::chrome::{LaunchSpec, LazyChrome};
use crate::run::claude::LazyClaude;

// The tray (`services::tray`) is Windows-only until the macOS menu-bar item (port phase B);
// the dependency stays, linked here so the unused-dependency lint is quiet on other targets.
use crate::services::Services;
pub use crate::services::system::Tuning;
#[cfg(not(windows))]
use tray_icon as _;

#[derive(Debug, Clone, Default)]
pub struct HostConfig {
    /// `None`: `%LOCALAPPDATA%\Nostavio` (or a fresh temp folder with `demo` or `sandbox`).
    pub data_dir: Option<PathBuf>,
    /// Seed the demo workspace into a fresh database.
    pub demo: bool,
    /// Loopback port; 0 picks a free one.
    pub port: u16,
    /// Sandbox mode (`--sandbox`): the real pipeline on local replica forms only. Never on the
    /// default data folder, never with `demo`.
    pub sandbox: Option<sandbox::SandboxOptions>,
}

/// Which browser the host drives.
pub enum BrowserChoice {
    /// Chrome, started on first need. `profile_dir: None` is the data folder's dedicated
    /// profile; tests pass a temp folder and `headless: true`.
    Chrome {
        headless: bool,
        profile_dir: Option<PathBuf>,
    },
    /// Any other implementation (fakes).
    Custom(Arc<dyn Browser>),
}

/// Replacements for the real dependencies (tests). Every `None` is the real one (or, on the
/// demo workspace, the demo fake).
#[derive(Default)]
pub struct Inject {
    pub feed: Option<Arc<dyn Feed>>,
    pub agent: Option<Arc<dyn Agent>>,
    pub browser: Option<BrowserChoice>,
    pub renderer: Option<Arc<dyn Renderer>>,
    /// A fixed Claude Code status; discovery never runs. Required with a fake `agent` (the
    /// run loop only calls the agent when the status says Claude Code is ready).
    pub claude: Option<ClaudeStatus>,
    pub tuning: Option<Tuning>,
}

impl Inject {
    /// Nothing reaches outside the process: an empty feed, no Claude Code, a fake browser.
    pub fn offline() -> Inject {
        Inject {
            feed: Some(Arc::new(nv_feed::FakeFeed::default())),
            agent: Some(Arc::new(nv_agent::FakeAgent::default())),
            browser: Some(BrowserChoice::Custom(Arc::new(
                nv_browser::FakeBrowser::new(Default::default()),
            ))),
            renderer: None,
            claude: Some(ClaudeStatus::default()),
            tuning: None,
        }
    }

    /// A signed-in Claude Code status for a fake agent.
    pub fn signed_in_claude() -> ClaudeStatus {
        ClaudeStatus {
            found: true,
            version: Some("test".into()),
            signed_in: Some(true),
            method: Some(nv_agent::AuthMethod::Subscription.as_str().into()),
            chrome_capable: Some(true),
        }
    }
}

pub struct RunningHost {
    pub ctx: Arc<HostCtx>,
    pub addr: SocketAddr,
    /// The sandbox's loopback site (its posts), in sandbox mode.
    pub sandbox_site: Option<Arc<sandbox::Site>>,
    /// What this host reaches outside the process (every test host: nothing).
    pub outside: Outside,
    shutdown: watch::Sender<bool>,
    server: tokio::task::JoinHandle<()>,
    _instance: instance::InstanceGuard,
    /// Keeps a demo temp folder alive for the process lifetime.
    _temp: Option<tempfile::TempDir>,
}

fn host_name() -> String {
    #[cfg(target_os = "macos")]
    if let Some(name) = mac_computer_name() {
        return name;
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "THIS PC".into())
}

/// The longest host name shown, and the cleaner for `scutil --get ComputerName`'s output: both
/// live in `nv_core::names` since phase A2 (the window names itself the same way when pairing).
pub use nv_core::names::{MAX_HOST_NAME, clean_computer_name};

/// The Mac's computer name (`scutil --get ComputerName`, two seconds at most); `None` on any
/// failure (the caller falls back to `THIS PC`). Unverified on a Mac.
#[cfg(target_os = "macos")]
fn mac_computer_name() -> Option<String> {
    use std::process::{Command, Stdio};
    let mut child = Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => break,
            Ok(None) if start.elapsed() < std::time::Duration::from_secs(2) => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    use std::io::Read;
    child
        .stdout
        .take()?
        .take(4096)
        .read_to_string(&mut out)
        .ok()?;
    clean_computer_name(&out)
}

/// A debug-build host whose data folder the periphery tests configured: it must not reach the
/// network or run the user's Claude Code either. Any registered overrides count, including
/// all-default ones (a test that only wants the defaults is still a test).
fn under_test(root: &std::path::Path) -> bool {
    crate::services::net::has_test_overrides(root)
}

/// Which parts of the outside world a host was given (see [`RunningHost::outside`]). Tests
/// assert [`Outside::is_offline`] on every host they start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outside {
    /// The real `nv_feed::HttpFeed` (Greenhouse, Lever and Ashby over HTTPS).
    pub board_feed: bool,
    /// The user's Claude Code, discovered by running the `claude` CLI.
    pub claude_cli: bool,
    /// An icon fetcher the host made itself (the system resolver and HTTPS to company sites).
    pub icon_fetcher: bool,
    /// Round 6, sandbox only (`--sandbox-fill-agent`): a real agent CLI fills form fields (it
    /// reaches its own model API).
    pub fill_agent: bool,
    /// Sandbox only (`--sandbox-agent`, debug builds): a real agent CLI runs every AI use (it
    /// reaches its own model API; Claude Code also sets `claude_cli`).
    pub sandbox_agent: bool,
    /// `Install Claude Code` may run Anthropic's installer (a download from claude.ai) and
    /// `Sign in` may start the user's Claude Code (`services::setup`).
    pub claude_setup: bool,
}

impl Outside {
    /// Nothing outside the process: no board API, no `claude`, no company site.
    pub fn is_offline(&self) -> bool {
        *self == Outside::default()
    }
}

/// The dependencies, real unless injected (the demo uses fakes for the outside world). In the
/// sandbox, Chrome may load nothing but `127.0.0.1`.
fn deps(
    data: &DataDir,
    demo: bool,
    sandbox: bool,
    inject: &mut Inject,
    services: &Services,
) -> (Deps, Outside) {
    let mut outside = Outside::default();
    let offline = !demo && !sandbox && under_test(&data.root);
    if offline {
        let o = Inject::offline();
        inject.feed = inject.feed.take().or(o.feed);
        inject.agent = inject.agent.take().or(o.agent);
        inject.browser = inject.browser.take().or(o.browser);
        inject.claude = inject.claude.take().or(o.claude);
    }
    let feed: Arc<dyn Feed> = match inject.feed.take() {
        Some(f) => f,
        None if demo => Arc::new(nv_feed::FakeFeed::demo()),
        None => match nv_feed::HttpFeed::new() {
            Ok(f) => {
                outside.board_feed = true;
                Arc::new(f)
            }
            Err(e) => {
                tracing::warn!("the board feed is unavailable: {e}");
                Arc::new(nv_feed::FakeFeed::default())
            }
        },
    };
    let agent: Arc<dyn Agent> = match inject.agent.take() {
        Some(a) => a,
        None if demo => Arc::new(nv_agent::FakeAgent::default()),
        None => Arc::new(LazyClaude {
            cli: services.system.shared_cli(),
        }),
    };
    let browser: Arc<dyn Browser> = match inject.browser.take() {
        Some(BrowserChoice::Custom(b)) => b,
        Some(BrowserChoice::Chrome {
            headless,
            profile_dir,
        }) => {
            let c = Arc::new(LazyChrome::new(LaunchSpec {
                exe: None,
                profile_dir: profile_dir.unwrap_or_else(|| data.chrome_profile()),
                headless,
                loopback_only: sandbox,
            }));
            services.system.set_chrome(c.clone());
            c
        }
        None if demo => Arc::new(nv_browser::FakeBrowser::new(Default::default())),
        None => {
            let c = Arc::new(LazyChrome::new(LaunchSpec {
                exe: None,
                profile_dir: data.chrome_profile(),
                headless: false,
                loopback_only: sandbox,
            }));
            services.system.set_chrome(c.clone());
            c
        }
    };
    let renderer: Arc<dyn Renderer> = match inject.renderer.take() {
        Some(r) => r,
        None => match nv_render::TypstRenderer::new(data.templates()) {
            Ok(r) => Arc::new(r),
            Err(e) => {
                tracing::warn!("the Typst renderer is unavailable: {e}");
                Arc::new(nv_render::FakeRenderer)
            }
        },
    };
    if let Some(status) = inject.claude.take() {
        services.system.fix_claude(status);
    } else if sandbox {
        // `--sandbox-agent claude` (the only sandbox without a fixed status): the real Claude
        // Code, found ONCE at start (`System::use_claude_cli`); nothing is probed before that
        // and nothing after. The other agents stay the sandbox's fakes (no probing).
        services.system.fix_claude(ClaudeStatus::default());
        outside.claude_cli = true;
    } else if demo {
        services.system.fix_claude(Inject::signed_in_claude());
        // Round 5 addendum: the demo PC lists every agent (fictional), starts none.
        services.agents.fix_demo();
    } else {
        // Discovery runs `claude --version` and `claude auth status`; round 5 addendum: and
        // the other agent CLIs' `--version` and status checks (`services::agents`).
        outside.claude_cli = true;
        services.agents.enable_probing();
        // And only this host installs Claude Code or opens its sign-in for the user.
        outside.claude_setup = true;
        services.setup.allow_claude_setup();
    }
    if let Some(t) = inject.tuning.take() {
        services.system.set_tuning(t);
    }
    (
        Deps {
            feed,
            agent,
            browser,
            renderer,
        },
        outside,
    )
}

/// The folder is the real `%LOCALAPPDATA%\Nostavio` (compared after resolving both).
fn is_default_data_dir(root: &std::path::Path) -> bool {
    let Ok(default) = paths::default_data_dir() else {
        return false;
    };
    let norm = |p: &std::path::Path| {
        std::path::absolute(p)
            .map(|a| {
                a.to_string_lossy()
                    .trim_end_matches(['\\', '/'])
                    .to_lowercase()
            })
            .unwrap_or_default()
    };
    let (a, b) = (norm(root), norm(&default));
    !a.is_empty() && a == b
}

pub async fn start(config: HostConfig) -> anyhow::Result<RunningHost> {
    start_with(config, Inject::default()).await
}

/// [`start`] with some dependencies replaced (tests, fakes).
pub async fn start_with(config: HostConfig, mut inject: Inject) -> anyhow::Result<RunningHost> {
    let started = std::time::Instant::now();
    let sandbox_opts = config.sandbox.clone();
    if sandbox_opts.is_some() && config.demo {
        anyhow::bail!("--sandbox and --demo cannot be combined");
    }
    // Round 6: the sandbox's real fill agent, debug builds only, an agent with a form launch.
    let fill_agent = sandbox_opts.as_ref().and_then(|o| o.fill_agent);
    if let Some(kind) = fill_agent {
        if !cfg!(debug_assertions) {
            anyhow::bail!("--sandbox-fill-agent is for debug builds only");
        }
        if kind == nv_core::AgentKind::Claude || !nv_agent::chat::adapter(kind).takes_run_mcp() {
            anyhow::bail!(
                "--sandbox-fill-agent takes an agent that can be given the host's tools for one run (codex)"
            );
        }
    }
    // The sandbox's real agent for EVERY AI use, debug builds only: Claude Code (its automation
    // runner and lockdown) or an agent with a form launch (Codex CLI).
    let sandbox_agent = sandbox_opts.as_ref().and_then(|o| o.agent);
    if let Some(kind) = sandbox_agent {
        if !cfg!(debug_assertions) {
            anyhow::bail!("--sandbox-agent is for debug builds only");
        }
        if fill_agent.is_some() {
            anyhow::bail!("--sandbox-agent and --sandbox-fill-agent cannot be combined");
        }
        if kind != nv_core::AgentKind::Claude && !nv_agent::chat::adapter(kind).takes_run_mcp() {
            anyhow::bail!(
                "--sandbox-agent takes Claude Code or an agent that can be given the host's tools for one run (claude, codex)"
            );
        }
    }
    let sandbox_claude = sandbox_agent == Some(nv_core::AgentKind::Claude);
    let temp_prefix = if sandbox_opts.is_some() {
        Some("nostavio-sandbox-")
    } else if config.demo {
        Some("nostavio-demo-")
    } else {
        None
    };
    let (root, temp) = match (&config.data_dir, temp_prefix) {
        (Some(d), _) => (d.clone(), None),
        (None, Some(prefix)) => {
            let t = tempfile::Builder::new()
                .prefix(prefix)
                .tempdir()
                .context("creating the data folder")?;
            (t.path().to_path_buf(), Some(t))
        }
        (None, None) => (paths::default_data_dir()?, None),
    };
    if sandbox_opts.is_some() && is_default_data_dir(&root) {
        anyhow::bail!("the sandbox never runs on the real data folder; pass another --data-dir");
    }
    let data = DataDir::create(root)?;
    let guard = instance::acquire(&data.lock())?;

    let db = data.db();
    if config.demo && db.exists() {
        anyhow::bail!(
            "--demo needs a fresh database; {} already exists",
            db.display()
        );
    }
    let fresh = !db.exists();
    let mut store = Store::open(&db).context("opening the store")?;
    if config.demo {
        store
            .seed_demo(&nv_core::demo::workspace())
            .context("seeding the demo workspace")?;
    }
    let mut sandbox_site = None;
    if sandbox_opts.is_some() {
        let marked = store
            .kv_get(sandbox::SANDBOX_KV)
            .ok()
            .flatten()
            .is_some_and(|v| v == "1");
        if !fresh && !marked {
            anyhow::bail!(
                "--sandbox needs a fresh data folder or an earlier sandbox's; {} is neither",
                db.display()
            );
        }
        let site = Arc::new(
            sandbox::Site::start()
                .await
                .context("starting the sandbox site")?,
        );
        let postings = sandbox::postings(&site);
        let jobs = sandbox_opts.as_ref().map_or(0, |o| o.jobs);
        if fresh {
            sandbox::seed(&mut store, &postings).context("seeding the sandbox")?;
            let n = sandbox::seed_synthetic(&mut store, jobs)
                .context("seeding the synthetic postings")?;
            if n > 0 {
                tracing::info!(postings = n, "sandbox: synthetic postings seeded");
            }
        } else {
            if jobs > 0 {
                tracing::info!(
                    "sandbox: --sandbox-jobs seeds a fresh data folder only; this one keeps its catalog"
                );
            }
            // The site has a new port: point the stored postings at it.
            for p in &postings {
                store
                    .upsert_posting(p)
                    .context("updating the sandbox postings")?;
            }
        }
        let o = sandbox_opts.clone().unwrap_or_default();
        inject.feed = inject
            .feed
            .take()
            .or_else(|| Some(Arc::new(nv_feed::FakeFeed::new(postings.clone()))));
        // `--sandbox-agent claude`: the real Claude Code runner (`LazyClaude`, as outside the
        // sandbox) instead of the stand-in, and no fixed status (it is found at start, below).
        if !sandbox_claude {
            inject.agent = inject
                .agent
                .take()
                .or_else(|| Some(Arc::new(sandbox::SandboxAgent)));
        }
        inject.browser = inject.browser.take().or(Some(BrowserChoice::Chrome {
            headless: o.headless,
            profile_dir: None,
        }));
        if !sandbox_claude {
            inject.claude = inject
                .claude
                .take()
                .or_else(|| Some(sandbox::claude_status()));
        }
        inject.tuning = inject.tuning.take().or_else(|| Some(sandbox::tuning()));
        tracing::info!(site = %site.addr, headless = o.headless, "sandbox: replica forms on loopback");
        sandbox_site = Some(site);
    }
    let sandbox = sandbox_site.is_some();
    let demo = config.demo || store.is_demo().unwrap_or(false);
    // Round 4 correction: a database from an earlier version is repaired once it is open
    // (idempotent; logged as counts only). The demo workspace is a fixed picture.
    if !demo && let Err(e) = services::bank::repair_bank(&mut store, Timestamp::now()) {
        tracing::warn!("repairing the bank: {e}");
    }
    let store = Arc::new(Mutex::new(store));
    // Opened after migration and seeding: a read-only connection never migrates.
    let reader = open_reader(&store);

    let listener = TcpListener::bind(("127.0.0.1", config.port))
        .await
        .context("binding 127.0.0.1")?;
    let addr = listener.local_addr()?;
    let token = nv_proto::auth::new_local_token();

    let services = Services::default();
    let (deps, mut outside) = deps(&data, demo, sandbox, &mut inject, &services);

    let ctx = Arc::new(HostCtx {
        data: data.clone(),
        bus: EventBus::new(store.clone()),
        store,
        reader,
        token: token.clone(),
        host_name: host_name(),
        started_at: Timestamp::now(),
        demo,
        sandbox,
        listen_addrs: vec![addr.to_string()],
        // The Tailscale listener (`nv_proto::DEFAULT_PORT` on the Tailscale interface address,
        // never 0.0.0.0) is the pairing service's to bind; until then only loopback is served.
        tailscale_addr: None,
        conns: Connections::default(),
        deps,
        services,
    });

    // `--sandbox-agent claude` (debug builds): Claude Code is looked for once, as discovery does
    // outside the sandbox (`claude --version`, then `claude auth status`), before anything can
    // probe; the test seam `agent_program` names the program instead (the fake CLI).
    let mut agent_version = String::new();
    if sandbox && sandbox_claude {
        let program = sandbox_opts.as_ref().and_then(|o| o.agent_program.clone());
        let cli = tokio::task::spawn_blocking(move || match program {
            Some(p) => nv_agent::ClaudeCli::at(p),
            None => nv_agent::ClaudeCli::discover(),
        })
        .await
        .map_err(|_| anyhow::anyhow!("--sandbox-agent: looking for Claude Code stopped"))?
        .map_err(|e| anyhow::anyhow!("--sandbox-agent: Claude Code is not usable here: {e}"))?;
        let status = ctx.services.system.use_claude_cli(cli).await;
        if status.signed_in == Some(false) {
            anyhow::bail!("--sandbox-agent: Claude Code is signed out; sign in to it first");
        }
        agent_version = status.version.unwrap_or_default();
        ctx.services.agents.record_calls();
        outside.sandbox_agent = true;
    }

    LocalEndpoint {
        addr: addr.to_string(),
        token,
        pid: std::process::id(),
        host_version: reads::host_version().into(),
        proto: PROTO_VERSION,
    }
    .write(&data.endpoint())
    .context("writing host.json")?;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server = tokio::spawn(server::serve(ctx.clone(), listener, shutdown_rx));

    ctx.services.system.start(&ctx);
    ctx.services.agents.start(&ctx);
    ctx.services.runloop.start(&ctx);
    if demo {
        // The demo's states are a fixed picture: nothing is recovered or resumed.
        tracing::info!("demo workspace: recovery skipped, queue paused");
    } else if let Err(e) = ctx.services.runloop.recover(&ctx).await {
        tracing::warn!("recovery: {}", e.message);
    }
    // Round 3 (owner B): the boards table is seeded once, before the first sweep; icons follow
    // each `jobs.updated` (the demo and the sandbox get the drawn ones instead).
    ctx.services.boards.start(&ctx);
    ctx.services.companies.start(&ctx);
    // A fetcher present right after start is one the service made itself (tests hand theirs
    // in later, on a fake network).
    outside.icon_fetcher = ctx.services.companies.has_fetcher();
    ctx.services.queue.start(&ctx);
    // Round 5: the user's changes to the engine's word tables, before the catalog is read.
    services::rules::install_engine_tables(&ctx, false);
    ctx.services.feed.start(&ctx);
    // Round 5: the sandbox's own profile (the project finder's usual places, a new chat's
    // folder) and its fake agent CLIs; never the real user profile or a real agent.
    let mut sandbox_agents = String::new();
    if sandbox {
        match sandbox::make_profile(&data.root) {
            Ok(profile) => ctx.services.import.use_profile_root(profile),
            Err(e) => tracing::warn!("sandbox: the sandbox profile could not be made: {e}"),
        }
        sandbox_agents = match sandbox::register_fake_agents(&ctx).await {
            Ok(kinds) if kinds.is_empty() => "none".into(),
            Ok(kinds) => kinds
                .iter()
                .map(|k| k.to_string())
                .collect::<Vec<_>>()
                .join(","),
            Err(why) => format!("none ({why})"),
        };
    }
    // Round 6 (debug builds): the real agent for the form fields the rules cannot place.
    let mut fill_line = String::new();
    if sandbox && let Some(kind) = fill_agent {
        let env = nv_agent::chat::detect::DetectEnv::from_process(vec![ctx.token.clone()]);
        let found = tokio::task::spawn_blocking(move || nv_agent::chat::detect::detect(kind, &env))
            .await
            .ok()
            .flatten()
            .with_context(|| format!("--sandbox-fill-agent: {kind} is not installed on this PC"))?;
        tracing::info!(
            agent = %kind,
            version = found.info.version.as_deref().unwrap_or("unknown"),
            "sandbox: the real agent fills the form fields the rules cannot place"
        );
        ctx.services.agents.set_sandbox_fill(found);
        {
            let store = ctx.store().map_err(|e| anyhow::anyhow!(e.message))?;
            let mut settings = store.get_settings().context("reading the settings")?;
            settings.automation.per_use.set(
                nv_core::AiUseKind::UnknownFields,
                nv_core::UseAgent::from(kind),
            );
            store
                .set_settings(&settings, Timestamp::now())
                .context("storing the settings")?;
        }
        outside.fill_agent = true;
        fill_line = kind.to_string();
    }
    // `--sandbox-agent codex` (debug builds): the real Codex CLI (detected as outside the
    // sandbox, or the test seam's program) runs every task through its task mode, and
    // `AUTOMATION RUNS ON` names it for every use (the default agent).
    let mut agent_line = String::new();
    if sandbox && let Some(kind) = sandbox_agent {
        if kind != nv_core::AgentKind::Claude {
            let program = sandbox_opts.as_ref().and_then(|o| o.agent_program.clone());
            let env = match program.as_ref().and_then(|p| p.parent()) {
                Some(dir) => {
                    nv_agent::chat::detect::DetectEnv::only_path(dir.as_os_str().to_os_string())
                }
                None => nv_agent::chat::detect::DetectEnv::from_process(vec![ctx.token.clone()]),
            };
            let found =
                tokio::task::spawn_blocking(move || nv_agent::chat::detect::detect(kind, &env))
                    .await
                    .ok()
                    .flatten()
                    .with_context(|| {
                        format!("--sandbox-agent: {kind} is not installed on this PC")
                    })?;
            if found.info.signed_in == nv_core::SignedIn::No {
                anyhow::bail!("--sandbox-agent: {kind} is signed out; sign in to it first");
            }
            agent_version = found.info.version.clone().unwrap_or_default();
            ctx.services.agents.set_sandbox_agent(found);
            {
                let store = ctx.store().map_err(|e| anyhow::anyhow!(e.message))?;
                let mut settings = store.get_settings().context("reading the settings")?;
                settings.automation.default_agent = Some(kind);
                store
                    .set_settings(&settings, Timestamp::now())
                    .context("storing the settings")?;
            }
            ctx.services.agents.record_calls();
            outside.sandbox_agent = true;
        }
        tracing::info!(
            agent = %kind,
            version = %agent_version,
            "sandbox: the REAL agent runs every AI use and reaches its own model API"
        );
        agent_line = kind.to_string();
    }
    if sandbox {
        // One sweep of the local feed so the roles view lists the sandbox postings (the
        // schedule is off; nothing here reaches the network).
        let c = ctx.clone();
        tokio::spawn(async move { c.services.feed.sweep_once(&c).await });
    }

    tracing::info!(
        %addr,
        demo,
        sandbox,
        board_feed = outside.board_feed,
        claude_cli = outside.claude_cli,
        icon_fetcher = outside.icon_fetcher,
        sandbox_agents = %sandbox_agents,
        sandbox_fill_agent = %fill_line,
        sandbox_agent = %agent_line,
        ms = started.elapsed().as_millis() as u64,
        data = %data.root.display(),
        "nostavio-host listening"
    );
    Ok(RunningHost {
        ctx,
        addr,
        sandbox_site,
        outside,
        shutdown: shutdown_tx,
        server,
        _instance: guard,
        _temp: temp,
    })
}

impl RunningHost {
    pub fn endpoint_path(&self) -> PathBuf {
        self.ctx.data.endpoint()
    }

    /// Ask the host to stop (from the tray's Quit).
    pub fn shutdown_sender(&self) -> watch::Sender<bool> {
        self.shutdown.clone()
    }

    /// Stop accepting, close every connection, stop services, remove `host.json`.
    pub async fn shutdown(self) {
        let _ = self.shutdown.send(true);
        let _ = self.server.await;
        let s = &self.ctx.services;
        s.queue.shutdown();
        s.feed.shutdown();
        s.companies.shutdown();
        s.runloop.shutdown();
        s.system.stop();
        s.agents.stop();
        // Round 5: running chat turns are stopped and record their end.
        s.chat.shutdown().await;
        s.terminals.shutdown(&self.ctx).await;
        if let Some(chrome) = s.system.chrome() {
            chrome.shutdown().await;
        }
        s.awake.set(false);
        // Give connection tasks a moment to send their Close frames.
        for _ in 0..20 {
            if self.ctx.conns.count() == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let _ = std::fs::remove_file(self.ctx.data.endpoint());
        tracing::info!("nostavio-host stopped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_name_is_made_safe_to_show() {
        assert_eq!(
            clean_computer_name("Robin\u{2019}s MacBook Air\n").as_deref(),
            Some("Robin\u{2019}s MacBook Air")
        );
        assert_eq!(
            clean_computer_name("  Harbour\u{1b}[31m Mac \nsecond line\n").as_deref(),
            Some("Harbour[31m Mac")
        );
        assert_eq!(clean_computer_name(""), None);
        assert_eq!(clean_computer_name("\n"), None);
        assert_eq!(clean_computer_name(" \u{7} "), None);
        let long = clean_computer_name(&"m".repeat(200)).unwrap();
        assert_eq!(long.chars().count(), MAX_HOST_NAME);
    }
}
