//! Round 5, the Chat tab's runner (`nostavio-chat-permissions.md` §3, §4): the user's own,
//! unmodified Claude Code, one `claude -p` process per turn in the chat's folder.
//!
//! ```text
//! claude -p --output-format stream-json --verbose --include-partial-messages
//!        --mcp-config <file: the host's per-turn MCP server>
//!        --permission-prompt-tool mcp__nostavio__decide
//!        --settings <inline JSON: nv_core::settings_document>
//!        --session-id <uuid> (first turn) | --resume <id> (later turns)
//!        [--model <model>] "<the user's message>"
//! ```
//!
//! - [`ChatTurnSpec::args`]: the argument list (pure). `--settings`, `--mcp-config` and
//!   `--permission-prompt-tool` are passed on every turn: they are not restored on resume.
//!   `--mcp-config` takes several values, so it never stands right before the prompt.
//! - [`child_env`]: the child's environment: the host's own, minus every Nostavio variable
//!   (`NV_*`, `NOSTAVIO*`), anything holding a host secret, and the markers of an enclosing
//!   Claude Code session. Every sign-in method Claude Code supports keeps working (its
//!   variables pass through untouched).
//! - [`parse_chat_line`] (`parse`): stream-json lines into [`ChatEvent`]s; unknown types and
//!   fields are skipped, never fatal.
//! - [`TurnItems`] (`items`): events into the chat's rendered items (text grows by deltas, a
//!   tool call opens a card, its result closes it, the footer), by plain rules.
//! - [`command_prefix`] (`prefix`): what `Always allow` adds to the allowed commands.
//! - [`PermissionServer`] (`permission`): the `--permission-prompt-tool`, an MCP tool on a
//!   loopback server with a per-turn secret. Its input shape is not documented, so
//!   [`find_request`] reads it defensively.
//! - [`start_turn`] (`process`): spawn, stream, stop (kills the process tree).
//!
//! Never a long-lived process fed over stdin (its input format is not documented).

//!
//! Round 5 addendum (§9): a chat runs on any supported agent CLI. [`agents`] is the adapter
//! seam (one module per agent: argument list, stream parser, terminal command, capabilities);
//! [`AgentTurnSpec`] and [`start_agent_turn`] run a turn of an agent whose prompt goes on
//! stdin; [`launch`] resolves npm shims to the real program and checks model ids; [`detect`]
//! finds the agents on this PC.

pub mod agents;
pub mod detect;
mod items;
pub mod launch;
mod parse;
mod permission;
mod prefix;
mod process;

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use nv_core::{AgentKind, PermPreset};

pub use agents::{
    AgentAdapter, AgentTurnArgs, TaskArgs, TaskMcp, TaskMode, adapter, valid_session_id,
};
pub use items::{
    MAX_EDIT_CHARS, MAX_OUTPUT_CHARS, PermissionCard, TurnItems, cap_text, permission_card,
    tool_card,
};
pub use launch::{Launcher, valid_model_id};
pub use parse::{ChatEvent, ClaudeLines, LineParser, parse_chat_line};
pub use permission::{
    ECHO_UPDATED_INPUT, FoundRequest, PermissionAnswer, PermissionAsk, PermissionRequest,
    PermissionServer, answer_json, find_request,
};
pub use prefix::command_prefix;
pub use process::{
    AGENT_LIMITS, ChatRun, Launch, MAX_LAST_MESSAGE, TurnExit, TurnLimits, TurnOutput,
    start_agent_turn, start_launch, start_turn,
};

/// One turn of Codex CLI, OpenCode or Gemini CLI: the prompt goes on stdin, the preset maps to
/// the agent's own flags ([`AgentAdapter::preset_flags`]).
#[derive(Debug, Clone, PartialEq)]
pub struct AgentTurnSpec {
    pub kind: AgentKind,
    /// The real program (a shim already resolved: [`launch::resolve_shim`]).
    pub launcher: Launcher,
    pub cwd: PathBuf,
    /// The session to continue; `None` starts a new one.
    pub session: Option<String>,
    /// `None` keeps the agent's own default.
    pub model: Option<String>,
    pub preset: PermPreset,
    /// The user's message, written to stdin byte for byte.
    pub prompt: String,
    /// Values that must never reach the child's environment (the host's local token).
    pub secrets: Vec<String>,
}

impl AgentTurnSpec {
    /// The argument array after the program (the launcher's prefix, then the adapter's), or
    /// `None` for an agent whose turns are built elsewhere (Claude Code) or a model or session
    /// id that may not go on a command line. Never contains the prompt.
    pub fn args(&self) -> Option<Vec<String>> {
        let model = self
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty());
        if model.is_some_and(|m| !valid_model_id(m)) {
            return None;
        }
        let session = self.session.as_deref().filter(|s| !s.is_empty());
        if session.is_some_and(|s| !valid_session_id(s)) {
            return None;
        }
        let a = adapter(self.kind).turn_args(&AgentTurnArgs {
            cwd: &self.cwd,
            resume: session,
            model,
            preset: self.preset,
        })?;
        Some(self.launcher.argv(&a))
    }
}

use crate::mcp::SERVER_NAME;

/// The permission tool's name on the chat's MCP server.
pub const PERMISSION_TOOL: &str = "decide";

/// `mcp__nostavio__decide`: the value of `--permission-prompt-tool` (Claude Code names an MCP
/// tool `mcp__<server key in --mcp-config>__<tool>`).
pub fn permission_tool_full_name() -> String {
    format!("mcp__{SERVER_NAME}__{PERMISSION_TOOL}")
}

/// A prompt longer than this goes on stdin as plain text instead of the command line (Windows
/// caps a command line at 32,767 characters, and the settings document shares it).
pub const MAX_ARG_PROMPT: usize = 12_000;

/// Which Claude Code session a turn continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatSession {
    /// The chat's first turn: `--session-id <uuid>` names the new session.
    New(String),
    /// A later turn: `--resume <id>`.
    Resume(String),
}

impl ChatSession {
    pub fn id(&self) -> &str {
        match self {
            ChatSession::New(s) | ChatSession::Resume(s) => s,
        }
    }
}

/// One chat turn.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatTurnSpec {
    /// The user's `claude` (or the test double).
    pub cli: PathBuf,
    /// The chat's folder: the process runs here.
    pub cwd: PathBuf,
    pub session: ChatSession,
    /// `--settings`: the inline settings document (`nv_core::settings_document`), compact JSON.
    pub settings: String,
    /// `--mcp-config`: a file holding [`crate::mcp_config_json`] for the turn's server (the
    /// server's secret never goes on a command line).
    pub mcp_config: PathBuf,
    /// `--model`; `None` keeps the user's own default.
    pub model: Option<String>,
    /// The user's message.
    pub prompt: String,
    /// Values that must never reach the child's environment (the host's local token).
    pub secrets: Vec<String>,
}

impl ChatTurnSpec {
    /// The prompt travels on stdin (plain text) instead of the command line: when it is long,
    /// or when it starts with `-` (it would read as a flag).
    pub fn prompt_on_stdin(&self) -> bool {
        self.prompt.chars().count() > MAX_ARG_PROMPT || self.prompt.trim_start().starts_with('-')
    }

    /// The full argument list. Pure, so it is unit-tested.
    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        // `--mcp-config` is variadic: something with a single value must follow it.
        a.push("--mcp-config".into());
        a.push(self.mcp_config.to_string_lossy().into_owned());
        a.push("--permission-prompt-tool".into());
        a.push(permission_tool_full_name());
        a.push("--settings".into());
        a.push(self.settings.clone());
        match &self.session {
            ChatSession::New(id) => {
                a.push("--session-id".into());
                a.push(id.clone());
            }
            ChatSession::Resume(id) => {
                a.push("--resume".into());
                a.push(id.clone());
            }
        }
        if let Some(m) = self
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            a.push("--model".into());
            a.push(m.to_string());
        }
        if !self.prompt_on_stdin() {
            a.push(self.prompt.clone());
        }
        a
    }
}

/// Variables never passed to a chat's process: Nostavio's own, and the markers an enclosing
/// Claude Code session sets (the host may have been started from one).
fn dropped_name(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.starts_with("NV_")
        || n.starts_with("NOSTAVIO")
        || n == "CLAUDECODE"
        || n == "CLAUDE_CODE_ENTRYPOINT"
}

/// The chat process's environment: `vars` (the host's own) without Nostavio's variables, the
/// enclosing-session markers, and any variable whose value contains one of `secrets`. Nothing
/// is added. Pure.
pub fn child_env<I>(vars: I, secrets: &[String]) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    let secrets: Vec<&str> = secrets
        .iter()
        .map(String::as_str)
        .filter(|s| s.len() >= 8)
        .collect();
    vars.into_iter()
        .filter(|(k, v)| {
            let name = k.to_string_lossy();
            if dropped_name(&name) {
                return false;
            }
            let value = OsStr::to_string_lossy(v);
            !secrets.iter().any(|s| value.contains(s))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn spec(session: ChatSession, prompt: &str) -> ChatTurnSpec {
        ChatTurnSpec {
            cli: PathBuf::from("claude"),
            cwd: PathBuf::from("C:/Users/demo/code/tidewatch"),
            session,
            settings: r#"{"permissions":{"allow":["Read"]}}"#.into(),
            mcp_config: PathBuf::from("C:/data/chats/chat-1.mcp.json"),
            model: Some("sonnet".into()),
            prompt: prompt.into(),
            secrets: vec!["0123456789abcdef".into()],
        }
    }

    #[test]
    fn first_and_later_turns() {
        let first = spec(ChatSession::New("uuid-1".into()), "What changed?").args();
        assert_eq!(
            first,
            [
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--mcp-config",
                "C:/data/chats/chat-1.mcp.json",
                "--permission-prompt-tool",
                "mcp__nostavio__decide",
                "--settings",
                r#"{"permissions":{"allow":["Read"]}}"#,
                "--session-id",
                "uuid-1",
                "--model",
                "sonnet",
                "What changed?",
            ]
        );
        let later = spec(ChatSession::Resume("uuid-1".into()), "And now?").args();
        let i = later.iter().position(|a| a == "--resume").unwrap();
        assert_eq!(later[i + 1], "uuid-1");
        assert!(!later.contains(&"--session-id".to_string()));
        // The same settings, MCP config and permission tool on every turn.
        for flag in ["--settings", "--mcp-config", "--permission-prompt-tool"] {
            let a = first.iter().position(|x| x == flag).unwrap();
            let b = later.iter().position(|x| x == flag).unwrap();
            assert_eq!(first[a + 1], later[b + 1], "{flag}");
        }
        // Never the automation runs' lockdown, never --bare.
        for f in ["--bare", "--tools", "--strict-mcp-config", "--input-format"] {
            assert!(!first.iter().any(|a| a == f), "{f}");
        }
    }

    #[test]
    fn no_model_keeps_the_users_default_and_odd_prompts_go_on_stdin() {
        let mut s = spec(ChatSession::New("u".into()), "hello");
        s.model = Some("  ".into());
        assert!(!s.args().contains(&"--model".to_string()));
        let mut n = spec(ChatSession::New("u".into()), "hello");
        n.model = None;
        assert_eq!(n.args(), s.args());
        assert_eq!(n.args().last().map(String::as_str), Some("hello"));
        let dash = spec(ChatSession::New("u".into()), "--help me with this");
        assert!(dash.prompt_on_stdin());
        assert!(!dash.args().iter().any(|a| a.contains("help me")));
        let long = spec(
            ChatSession::New("u".into()),
            &"x".repeat(MAX_ARG_PROMPT + 1),
        );
        assert!(long.prompt_on_stdin());
        assert_eq!(long.args().last().map(String::as_str), Some("sonnet"));
    }

    #[test]
    fn the_child_gets_no_nostavio_variable_and_no_secret() {
        let vars = vec![
            ("PATH".into(), "C:/bin".into()),
            ("USERPROFILE".into(), "C:/Users/demo".into()),
            ("ANTHROPIC_API_KEY".into(), "sk-fictional".into()),
            ("CLAUDE_CODE_USE_BEDROCK".into(), "1".into()),
            ("NV_RECORD_OUT".into(), "x".into()),
            ("nv_lower".into(), "x".into()),
            ("NOSTAVIO_DATA".into(), "x".into()),
            ("CLAUDECODE".into(), "1".into()),
            ("SOMETHING".into(), "token=0123456789abcdef;".into()),
        ];
        let out = child_env(vars, &["0123456789abcdef".into()]);
        let names: Vec<String> = out
            .iter()
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "PATH",
                "USERPROFILE",
                "ANTHROPIC_API_KEY",
                "CLAUDE_CODE_USE_BEDROCK"
            ]
        );
    }
}
