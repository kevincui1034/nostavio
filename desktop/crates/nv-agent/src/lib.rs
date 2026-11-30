//! nv-agent: runs the user's own, unmodified Claude Code CLI (build spec section 8).
//!
//! - [`ClaudeCli`]: find the binary and version; report sign-in from `claude auth status`, never
//!   by touching credentials.
//! - [`RunSpec`] / [`Agent`]: `claude -p --output-format stream-json --input-format stream-json
//!   --verbose` with `--mcp-config` (only the host's server, `--strict-mcp-config`), a tool
//!   allowlist, `--model`, `--json-schema`, `--session-id`, `--permission-prompt-tool`. Never
//!   `--bare`. Output parsed into [`AgentEvent`]s ([`parse_stream_line`]).
//! - Lockdown ([`RunSpec::args`]): no built-in tool in any task (`--tools ""` plus a deny list);
//!   text tasks get no MCP tools either; the browser task gets only the host's MCP tools (round 8:
//!   Claude in Chrome's tools are never pre-allowed; the host's permission tool refuses each
//!   one). Hooks, slash commands and skills are off, other MCP
//!   servers are ignored, and the user's own settings file is left out unless the user signs in
//!   through it ([`AuthMethod::needs_user_settings`]): Nostavio never removes, disables or
//!   restricts a sign-in method Claude Code supports. A fresh session per run.
//! - [`Task`]: the seven tasks, each with a JSON schema and a fixed prompt prefix (cache hits).
//! - [`mcp`]: the tools the host offers via rmcp over loopback HTTP with a per-run token.
//! - [`repo`]: repository scan (manifests, extensions, the user's commits, README).
//! - [`extract`]: résumé text from PDF or DOCX for `ImportResume`.
//! - [`FakeAgent`]: replays a scripted event list; `fake-claude` (a test binary) replays recorded
//!   stream-json for the real runner.
//! - [`chat`] (round 5): the Chat tab's runner, one `claude -p` per turn with the user's own
//!   settings left in place, the per-session `--settings` document and the permission tool;
//!   `fake-claude-chat` (a test binary) plays its scenarios.
//! - [`task_mode`] (round 6): Nostavio's own tasks on Codex CLI, OpenCode or Gemini CLI, one
//!   turn in an empty folder in the agent's most restricted mode, and [`task_mode::extract_json`]
//!   for their answers. Claude Code's task mode stays [`RunSpec`] and its lockdown.
//! - [`confinement`] (round 6): the confinement check (the hardened probe suite) as library
//!   code: the host runs it from Settings, the ignored `agent_confinement` tests by hand.

pub mod chat;
pub mod cli;
pub mod confinement;
pub mod extract;
pub mod mcp;
pub mod proc_group;
pub mod repo;
mod runner;
mod schema;
pub mod stream;
pub mod task_mode;
pub mod tasks;

use std::path::PathBuf;
use std::time::Duration;

use futures::channel::mpsc;
use nv_core::StepUsage;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use extract::{MAX_RESUME_BYTES, MAX_RESUME_TEXT_CHARS, extract_resume_text};
pub use mcp::{
    HostTools, McpEndpoint, McpServer, PERMISSION_TOOL, SERVER_NAME, TOOL_NAMES, ToolCall,
    UploadWhich, allowed_tool_names, permission_tool_full_name, tool_full_name,
};
pub use repo::{CommitInfo, RepoScan, history_head, repo_head, scan_repo};
pub use runner::{RUN_ENV, sidecar_path, stdin_body, stdin_message};
pub use stream::parse_stream_events;
pub use tasks::*;

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("Claude Code was not found")]
    NotFound,
    #[error("cannot start Claude Code: {0}")]
    Spawn(String),
    #[error("cannot read Claude Code output: {0}")]
    Parse(String),
    #[error("Claude Code exited with {code:?}: {stderr_tail}")]
    Exit {
        code: Option<i32>,
        stderr_tail: String,
    },
    #[error("the task output does not match its schema: {0}")]
    Schema(String),
    #[error("the run was cancelled")]
    Cancelled,
    #[error("MCP server: {0}")]
    Mcp(String),
    #[error("repository: {0}")]
    Repo(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, AgentError>;

/// The installed CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeCli {
    pub path: PathBuf,
    /// `claude --version`, e.g. `2.1.322`.
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LoginStatus {
    SignedIn {
        plan: Option<String>,
        #[serde(default)]
        method: AuthMethod,
    },
    SignedOut,
    /// The CLI did not say.
    Unknown,
}

/// How the user signed in to Claude Code, from `authMethod` in `claude auth status --json`
/// (documented values: `none`, `claude.ai`, `oauth_token`, `api_key`, `api_key_helper`,
/// `third_party`). Only the value's name is read; never a key or token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthMethod {
    /// A Claude subscription (`claude.ai`, or its long-lived `oauth_token`).
    Subscription,
    /// An Anthropic API key (`api_key`).
    ApiKey,
    /// A key from an `apiKeyHelper` script in the user's settings (`api_key_helper`).
    ApiKeyHelper,
    /// Bedrock, Vertex, Foundry or a gateway (`third_party`), usually configured in settings.
    ThirdParty,
    /// Not reported, or a value this build does not know.
    #[default]
    Unknown,
}

impl AuthMethod {
    /// Map `authMethod` from `claude auth status --json`.
    pub fn from_status(value: &str) -> AuthMethod {
        match value.trim().to_ascii_lowercase().as_str() {
            "claude.ai" | "oauth_token" => AuthMethod::Subscription,
            "api_key" => AuthMethod::ApiKey,
            "api_key_helper" => AuthMethod::ApiKeyHelper,
            "third_party" => AuthMethod::ThirdParty,
            _ => AuthMethod::Unknown,
        }
    }

    /// The wire name (`ClaudeStatus::method`): `subscription`, `apiKey`, `apiKeyHelper`,
    /// `thirdParty`, `unknown`.
    pub fn as_str(self) -> &'static str {
        match self {
            AuthMethod::Subscription => "subscription",
            AuthMethod::ApiKey => "apiKey",
            AuthMethod::ApiKeyHelper => "apiKeyHelper",
            AuthMethod::ThirdParty => "thirdParty",
            AuthMethod::Unknown => "unknown",
        }
    }

    /// The sign-in lives in the user's own settings (`apiKeyHelper`, a third-party provider's
    /// `env`), so runs must load `user` settings or that sign-in stops working. `Unknown` loads
    /// them too: a method this build cannot name may live there, and Claude Code's terms for
    /// embedding forbid removing, disabling or restricting any of its sign-in methods.
    pub fn needs_user_settings(self) -> bool {
        matches!(
            self,
            AuthMethod::ApiKeyHelper | AuthMethod::ThirdParty | AuthMethod::Unknown
        )
    }

    /// Claude in Chrome needs a subscription sign-in.
    pub fn chrome_capable(self) -> bool {
        self == AuthMethod::Subscription
    }
}

impl ClaudeCli {
    /// Find `claude` on PATH and the usual install folders; read its version. npm's `claude.cmd`
    /// shim is resolved to the `claude.exe` it runs when possible.
    pub fn discover() -> Result<ClaudeCli> {
        ClaudeCli::discover_impl()
    }

    /// Use a specific binary (tests use the fake replay binary).
    pub fn at(path: PathBuf) -> Result<ClaudeCli> {
        ClaudeCli::at_impl(path)
    }

    /// Signed in or not, from `claude auth status --json` (the CLI's own documented status
    /// command). Never reads or stores credentials; only `loggedIn`, `authMethod` and
    /// `subscriptionType` are read from the output.
    pub fn login_status(&self) -> Result<LoginStatus> {
        self.login_status_impl()
    }
}

/// The host's MCP server name in `--mcp-config` (tools are `mcp__nostavio__<tool>`).
pub const MCP_SERVER_KEY: &str = mcp::SERVER_NAME;
/// `runs/<id>.mcp.json`: the `--mcp-config` file, written beside the run folder for the run.
pub const MCP_CONFIG_SIDECAR: &str = "mcp.json";
/// `runs/<id>.prefix.txt`: the task's fixed prefix, passed with `--append-system-prompt-file`.
pub const PREFIX_SIDECAR: &str = "prefix.txt";
/// Prefix of the Claude in Chrome tools. Round 8 (B2): never in a run's allowlist, whatever
/// the caller asks; with `--chrome` on, each of them still goes to the host's permission tool,
/// which refuses it (they act in the user's own Chrome, where the submit gate, the site pin and
/// the host's field checks do not exist).
pub const CHROME_TOOL_PREFIX: &str = "mcp__claude-in-chrome__";
/// Built-in tools removed from every run, on top of `--tools ""` (a bare name in
/// `--disallowedTools` "removes the matching tools from Claude's context", CLI reference).
pub const DENIED_BUILTIN_TOOLS: &[&str] = &[
    "Bash",
    "PowerShell",
    "Write",
    "Edit",
    "NotebookEdit",
    "Read",
    "Glob",
    "Grep",
    "WebFetch",
    "WebSearch",
    "Agent",
];
/// `--settings` for every run: hooks off even if a managed, user or project file turns them on
/// (command-line settings take precedence over every settings file).
pub const RUN_SETTINGS_JSON: &str = r#"{"disableAllHooks":true}"#;
/// `--setting-sources` when the sign-in does not live in the user's settings.
pub const SETTING_SOURCES: &str = "project,local";
/// `--setting-sources` when it does ([`AuthMethod::needs_user_settings`]).
pub const SETTING_SOURCES_WITH_USER: &str = "user,project,local";

/// One `claude -p` invocation.
#[derive(Debug, Clone, PartialEq)]
pub struct RunSpec {
    pub task: Task,
    /// The task's fixed prefix followed by the input (`tasks::build_prompt`).
    pub prompt: String,
    /// `--model`, e.g. `haiku`.
    pub model: String,
    /// `--session-id`: fresh per application (a UUID).
    pub session_id: String,
    /// The run folder; the only place file tools could touch (none are allowed by default).
    pub cwd: PathBuf,
    /// The host's MCP server for browser tasks; `None` for text tasks.
    pub mcp: Option<McpEndpoint>,
    /// Exact tool names allowed; empty means none.
    pub allowed_tools: Vec<String>,
    /// `--json-schema` for structured tasks.
    pub json_schema: Option<Value>,
    /// `--permission-prompt-tool`, an MCP tool that turns permission asks into `ask_user`.
    pub permission_prompt_tool: Option<String>,
    /// How the user signed in (`LoginStatus::SignedIn::method`); decides `--setting-sources`.
    pub auth_method: AuthMethod,
    /// EXPERIMENTAL. `--chrome` instead of `--no-chrome` for the browser task. Round 8: its tools
    /// are never allowed by the run; each call goes to the host's permission tool and is refused.
    /// The host does not turn it on for form runs (`run::agent::run_spec`).
    pub chrome: bool,
}

/// Tools a task may be allowed at all: the host's MCP tools, only (round 8: never a Claude in
/// Chrome tool, Chrome on or not).
fn tool_is_permitted(task: Task, name: &str) -> bool {
    task.uses_tools()
        && name.starts_with(&format!("mcp__{}__", mcp::SERVER_NAME))
        && !name.starts_with(CHROME_TOOL_PREFIX)
}

impl RunSpec {
    /// The spec Nostavio uses for `task`: the task's schema; for the browser task the host's
    /// tools, its MCP endpoint and the permission prompt tool; for text tasks nothing else.
    pub fn for_task(
        task: Task,
        prompt: String,
        model: impl Into<String>,
        session_id: impl Into<String>,
        cwd: PathBuf,
        mcp: Option<McpEndpoint>,
    ) -> RunSpec {
        let uses = task.uses_tools();
        RunSpec {
            task,
            prompt,
            model: model.into(),
            session_id: session_id.into(),
            cwd,
            mcp: if uses { mcp } else { None },
            allowed_tools: if uses {
                allowed_tool_names()
            } else {
                Vec::new()
            },
            json_schema: Some(task.schema()),
            permission_prompt_tool: uses.then(permission_tool_full_name),
            auth_method: AuthMethod::Unknown,
            chrome: false,
        }
    }

    /// EXPERIMENTAL: the same spec with `--chrome` (browser task only; a no-op for text tasks).
    /// Round 8 (B2): nothing is pre-allowed for it: every Claude in Chrome tool call goes to the
    /// host's permission tool, which refuses it. The host's form runs never call this.
    pub fn with_chrome(mut self) -> RunSpec {
        if self.task.uses_tools() {
            self.chrome = true;
        }
        self
    }

    /// Chrome is on for this run (only ever for the browser task).
    pub fn chrome_on(&self) -> bool {
        self.chrome && self.task.uses_tools()
    }

    /// The same spec for a user signed in by `method` (set it from `login_status`).
    pub fn with_auth_method(mut self, method: AuthMethod) -> RunSpec {
        self.auth_method = method;
        self
    }

    /// `--setting-sources` for this run.
    pub fn setting_sources(&self) -> &'static str {
        if self.auth_method.needs_user_settings() {
            SETTING_SOURCES_WITH_USER
        } else {
            SETTING_SOURCES
        }
    }

    /// The allowlist after lockdown: empty for text tasks; for the browser task only the host's
    /// MCP tools, whatever the caller put in `allowed_tools` (never a Chrome tool).
    pub fn effective_allowed_tools(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in &self.allowed_tools {
            let t = t.trim();
            if tool_is_permitted(self.task, t) && !out.iter().any(|o| o == t) {
                out.push(t.to_string());
            }
        }
        out
    }

    /// `--permission-prompt-tool` after lockdown: only a host tool, only for the browser task.
    pub fn effective_permission_tool(&self) -> Option<&str> {
        self.permission_prompt_tool
            .as_deref()
            .filter(|p| tool_is_permitted(self.task, p))
            .filter(|_| self.mcp.is_some())
    }

    /// The full argument list (lockdown included). Pure, so it is unit-tested. The prompt is not
    /// in it: it goes on stdin. Never `--bare`.
    pub fn args(&self) -> Vec<String> {
        let allowed = self.effective_allowed_tools();
        let chrome = self.chrome_on();
        let mut deny: Vec<&str> = DENIED_BUILTIN_TOOLS.to_vec();
        if !self.task.uses_tools() {
            deny.push("mcp__*");
        }
        let mut a: Vec<String> = [
            "-p",
            "--output-format",
            "stream-json",
            "--input-format",
            "stream-json",
            "--verbose",
            "--model",
            &self.model,
            "--session-id",
            &self.session_id,
            "--no-session-persistence",
            "--setting-sources",
            self.setting_sources(),
            "--settings",
            RUN_SETTINGS_JSON,
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--exclude-dynamic-system-prompt-sections",
            if chrome { "--chrome" } else { "--no-chrome" },
            "--tools",
            "",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        a.push("--disallowedTools".into());
        a.push(deny.join(","));
        a.push("--max-turns".into());
        a.push(self.task.max_turns().to_string());
        if self.task.uses_tools() && self.mcp.is_some() {
            a.push("--mcp-config".into());
            a.push(
                sidecar_path(&self.cwd, MCP_CONFIG_SIDECAR)
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        if !allowed.is_empty() {
            a.push("--allowedTools".into());
            a.push(allowed.join(","));
        }
        match self.effective_permission_tool() {
            Some(p) => {
                a.extend(["--permission-mode".into(), "manual".into()]);
                a.extend(["--permission-prompt-tool".into(), p.to_string()]);
            }
            None => a.extend(["--permission-mode".into(), "dontAsk".into()]),
        }
        if let Some(schema) = &self.json_schema {
            a.push("--json-schema".into());
            a.push(schema.to_string());
        }
        let prefix = self.task.prefix_of(&self.prompt);
        if !prefix.is_empty() && self.prompt.starts_with(prefix) {
            a.push("--append-system-prompt-file".into());
            a.push(
                sidecar_path(&self.cwd, PREFIX_SIDECAR)
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        a
    }
}

/// Parsed stream-json events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AgentEvent {
    Init {
        session_id: String,
        model: String,
        tools: Vec<String>,
    },
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        id: String,
        is_error: bool,
        content: String,
    },
    PermissionAsked {
        tool: String,
        input: Value,
    },
    /// The final event of a run.
    Result {
        usage: StepUsage,
        cost_usd: Option<f64>,
        /// The `--json-schema` output, when requested.
        structured: Option<Value>,
        is_error: bool,
        text: String,
    },
    Error {
        message: String,
    },
}

/// Parse one stream-json line. `Ok(None)` for event types Nostavio ignores. A line with several
/// content blocks yields its first event; [`parse_stream_events`] returns all of them.
pub fn parse_stream_line(line: &str) -> Result<Option<AgentEvent>> {
    Ok(stream::parse_stream_events(line)?.into_iter().next())
}

/// A running task: its events (ending with `Result` or `Error`) and a cancel switch.
pub struct RunHandle {
    pub events: mpsc::UnboundedReceiver<AgentEvent>,
    cancel: Option<futures::channel::oneshot::Sender<()>>,
}

impl RunHandle {
    pub fn new(
        events: mpsc::UnboundedReceiver<AgentEvent>,
        cancel: futures::channel::oneshot::Sender<()>,
    ) -> RunHandle {
        RunHandle {
            events,
            cancel: Some(cancel),
        }
    }

    /// Stop the run (kills the process tree). Dropping the handle does the same.
    pub fn cancel(&mut self) {
        if let Some(c) = self.cancel.take() {
            let _ = c.send(());
        }
    }
}

impl std::fmt::Debug for RunHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunHandle").finish_non_exhaustive()
    }
}

/// Runs tasks. Object-safe; the host holds an `Arc<dyn Agent>`.
pub trait Agent: Send + Sync {
    /// Start a run. Must be called inside a tokio runtime.
    fn run(&self, spec: RunSpec) -> Result<RunHandle>;
}

/// The real runner over `ClaudeCli`.
pub struct ClaudeRunner {
    pub cli: ClaudeCli,
}

impl ClaudeRunner {
    pub fn new(cli: ClaudeCli) -> ClaudeRunner {
        ClaudeRunner { cli }
    }

    /// `run` with an explicit deadline instead of the task's default ([`Task::timeout`]).
    pub fn run_with_timeout(&self, spec: RunSpec, timeout: Duration) -> Result<RunHandle> {
        runner::start(&self.cli, spec, timeout)
    }
}

impl Agent for ClaudeRunner {
    fn run(&self, spec: RunSpec) -> Result<RunHandle> {
        let timeout = spec.task.timeout();
        runner::start(&self.cli, spec, timeout)
    }
}

/// Replays `script` for every run, in order, then closes the stream.
#[derive(Debug, Clone, Default)]
pub struct FakeAgent {
    pub script: Vec<AgentEvent>,
}

impl FakeAgent {
    /// A run that answers `text` and reports `usage`.
    pub fn answering(text: &str, structured: Option<Value>, usage: StepUsage) -> FakeAgent {
        FakeAgent {
            script: vec![
                AgentEvent::Init {
                    session_id: "fake-session".into(),
                    model: "fake".into(),
                    tools: Vec::new(),
                },
                AgentEvent::Text { text: text.into() },
                AgentEvent::Result {
                    usage,
                    cost_usd: Some(0.0),
                    structured,
                    is_error: false,
                    text: text.into(),
                },
            ],
        }
    }
}

impl Agent for FakeAgent {
    fn run(&self, _spec: RunSpec) -> Result<RunHandle> {
        let (tx, rx) = mpsc::unbounded();
        for e in &self.script {
            let _ = tx.unbounded_send(e.clone());
        }
        let (cancel, _) = futures::channel::oneshot::channel();
        Ok(RunHandle::new(rx, cancel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;

    #[tokio::test]
    async fn fake_agent_replays_its_script() {
        let agent = FakeAgent::answering(
            "ok",
            None,
            StepUsage {
                input: 10,
                output: 2,
                ..Default::default()
            },
        );
        let spec = RunSpec {
            task: Task::CoverHook,
            prompt: "reply with the word ok".into(),
            model: "haiku".into(),
            session_id: "s".into(),
            cwd: std::env::temp_dir(),
            mcp: None,
            allowed_tools: Vec::new(),
            json_schema: None,
            permission_prompt_tool: None,
            auth_method: AuthMethod::Subscription,
            chrome: false,
        };
        let mut run = agent.run(spec).unwrap();
        let events: Vec<_> = run.events.by_ref().collect().await;
        assert_eq!(events.len(), 3);
        assert!(matches!(
            events.last(),
            Some(AgentEvent::Result {
                is_error: false,
                ..
            })
        ));
        run.cancel();
        assert!(!Task::GapFill.uses_tools());
        assert!(Task::FillUnknownFields.uses_tools());
    }
}
