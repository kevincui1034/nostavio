//! The agent adapter seam (`nostavio-chat-permissions.md` §9): one small module per agent CLI
//! a chat can run on. Each says how a turn's argument list is built (first or resumed turn,
//! folder, model, preset), how the prompt is delivered (always on stdin for the three below;
//! Claude Code keeps its own [`super::ChatTurnSpec`]), how its stream becomes [`ChatEvent`]s,
//! the `Open in terminal` command, and what it can do here ([`AgentCaps`]).
//!
//! | | Claude Code | Codex CLI | OpenCode | Gemini CLI |
//! |---|---|---|---|---|
//! | Turn | `claude -p …` ([`super::ChatTurnSpec`]) | `codex exec --json …  -` | `opencode run --standalone --format json` | `gemini --output-format stream-json … -p ""` |
//! | Session | `result.session_id` | `thread.started.thread_id` | `sessionID` on every line | `init.session_id` |
//! | Ends | `result` | `turn.completed` / `turn.failed` | process exit | `result` |
//!
//! The process side (spawn, clean environment, stdin, kill-tree, limits) is shared:
//! [`super::start_agent_turn`].

mod claude;
mod codex;
mod gemini;
mod opencode;

use std::ffi::OsString;
use std::path::Path;

use nv_core::{AgentCaps, AgentKind, PermPreset, PresetNotes, ToolStatus, ToolVerb};
use serde_json::Value;

use super::items::{MAX_SUMMARY, one_line, shown_path};
use super::parse::{ChatEvent, LineParser};

pub use claude::ClaudeAdapter;
pub use codex::{
    CODEX_CATALOG_RESTRICTIONS, CODEX_TASK_OFF, CodexAdapter, CodexLines, restrict_codex_catalog,
};
pub use gemini::{GeminiAdapter, GeminiLines};
pub use opencode::{OpencodeAdapter, OpencodeLines, opencode_major};

/// One turn of an agent whose prompt goes on stdin.
#[derive(Debug, Clone, Copy)]
pub struct AgentTurnArgs<'a> {
    /// The chat's folder (the process runs there too).
    pub cwd: &'a Path,
    /// The session to continue; `None` starts a new one.
    pub resume: Option<&'a str>,
    /// The model flag's value; `None` keeps the agent's own default.
    pub model: Option<&'a str>,
    pub preset: PermPreset,
}

/// What Nostavio knows about running one agent CLI in a chat.
pub trait AgentAdapter: Sync {
    fn kind(&self) -> AgentKind;

    fn caps(&self) -> AgentCaps {
        self.kind().caps()
    }

    fn preset_notes(&self) -> PresetNotes {
        self.kind().preset_notes()
    }

    /// The exact flags the preset adds to a turn (shown in Settings, `agent_perms.get`):
    /// `nv_core::AgentKind::preset_flags`, the one table.
    fn preset_flags(&self, preset: PermPreset) -> Vec<String> {
        self.kind().preset_flags(preset)
    }

    /// A turn's argument list (after the launcher's prefix); the prompt goes on stdin. `None`
    /// for Claude Code, whose turn is a [`super::ChatTurnSpec`] (its settings document and
    /// permission tool).
    fn turn_args(&self, t: &AgentTurnArgs<'_>) -> Option<Vec<String>>;

    /// This turn's stream reader (`cwd`: paths on cards are shown relative to it).
    fn parser(&self, cwd: &str) -> Box<dyn LineParser>;

    /// This turn's stream reader for a chat under `preset` (round 5 correction: Codex marks a
    /// step its sandbox refused by the mode). The others read the same under every preset.
    fn parser_in(&self, cwd: &str, preset: PermPreset) -> Box<dyn LineParser> {
        let _ = preset;
        self.parser(cwd)
    }

    /// `Open in terminal`: the arguments that continue `session` interactively.
    fn terminal_args(&self, session: &str) -> Vec<String>;

    /// Variables a turn sets on top of the clean environment.
    fn turn_env(&self, _cwd: &Path) -> Vec<(OsString, OsString)> {
        Vec::new()
    }

    /// The turn has no final event: it ends when the process exits (non-zero: failed).
    fn ends_at_exit(&self) -> bool {
        false
    }

    /// The npm package and bin name, for resolving a shim that cannot be read.
    fn npm_package(&self) -> Option<(&'static str, &'static str)>;

    // ---- round 6: task mode (`nostavio-automation-agents.md` §4.1), beside the chat turn.

    /// How this agent runs one of Nostavio's own tasks: Claude Code through the automation
    /// runner's [`crate::RunSpec`] (its lockdown unchanged), the others through
    /// [`AgentAdapter::task_args`] and [`crate::task_mode::run_task_mode`].
    fn task_mode(&self) -> TaskMode {
        TaskMode::Stdin
    }

    /// One task run's argument list (after the launcher's prefix): one turn, never resumed,
    /// the prompt on stdin, the most restricted mode the agent has, in an empty folder. `None`
    /// when the agent's task mode is not this (Claude Code) or the run cannot be built (a form
    /// task on an agent that cannot be given Nostavio's tools for one run).
    fn task_args(&self, _t: &TaskArgs<'_>) -> Option<Vec<String>> {
        None
    }

    /// Variables a task run sets on top of the clean environment.
    fn task_env(&self, cwd: &Path) -> Vec<(OsString, OsString)> {
        self.turn_env(cwd)
    }

    /// The agent takes the task's JSON schema as a file for its final answer (a help: the host
    /// validates every answer itself).
    fn takes_output_schema(&self) -> bool {
        false
    }

    /// The agent can be given the host's MCP server for one run only, through its own
    /// per-invocation flags (never a user file): the form task can be built for it.
    fn takes_run_mcp(&self) -> bool {
        false
    }

    /// Round 6 hardening: the arguments that print the installed CLI's own model catalog, when
    /// its task runs need a restricted copy of it ([`AgentAdapter::restrict_catalog`]; Codex:
    /// the catalog, not the feature flags, decides a model's built-in tools). `None`: no
    /// catalog.
    fn task_catalog_args(&self) -> Option<&'static [&'static str]> {
        None
    }

    /// Variables the catalog is read with, on top of the clean environment (`home`: an empty
    /// folder made for it and removed after).
    fn task_catalog_env(&self, _home: &Path) -> Vec<(OsString, OsString)> {
        Vec::new()
    }

    /// The run's catalog from what [`AgentAdapter::task_catalog_args`] printed, `model` being
    /// the run's model flag. `None`: it does not read, and the run is not started.
    fn restrict_catalog(&self, _raw: &str, _model: Option<&str>) -> Option<String> {
        None
    }
}

/// How an agent runs a task ([`AgentAdapter::task_mode`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskMode {
    /// Claude Code: `claude -p` with the automation lockdown ([`crate::RunSpec::args`]), run by
    /// [`crate::ClaudeRunner`] (or the host's `Agent`).
    ClaudeRunSpec,
    /// The prompt on stdin, [`AgentAdapter::task_args`], read by the chat parser.
    Stdin,
}

/// The host's MCP server for a form task run, as an agent's per-run flags name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskMcp<'a> {
    /// `http://127.0.0.1:<port>/mcp`.
    pub url: &'a str,
    /// The variable holding the bearer token (set in the run's environment only; the token is
    /// never on a command line).
    pub token_env: &'a str,
    /// The only tools exposed.
    pub tools: &'a [&'a str],
}

/// One task run, as the adapter builds its argument list.
#[derive(Debug, Clone)]
pub struct TaskArgs<'a> {
    /// The run's empty folder.
    pub cwd: &'a Path,
    /// `None`: the agent's own default model.
    pub model: Option<&'a str>,
    /// The JSON schema file for the final answer, when the agent takes one.
    pub output_schema: Option<&'a Path>,
    /// The run's restricted model catalog ([`AgentAdapter::restrict_catalog`]), for an agent
    /// that needs one (Codex builds no run without it).
    pub model_catalog: Option<&'a Path>,
    /// The form task's tool server; `None` for text tasks.
    pub mcp: Option<TaskMcp<'a>>,
}

static CLAUDE: ClaudeAdapter = ClaudeAdapter;
static CODEX: CodexAdapter = CodexAdapter;
static OPENCODE: OpencodeAdapter = OpencodeAdapter;
static GEMINI: GeminiAdapter = GeminiAdapter;

/// The adapter of `kind`.
pub fn adapter(kind: AgentKind) -> &'static dyn AgentAdapter {
    match kind {
        AgentKind::Claude => &CLAUDE,
        AgentKind::Codex => &CODEX,
        AgentKind::Opencode => &OPENCODE,
        AgentKind::Gemini => &GEMINI,
    }
}

/// A session id an agent reported, safe to pass back on its command line: letters, digits and
/// `._:-`, at most 200 characters.
pub fn valid_session_id(s: &str) -> bool {
    let n = s.chars().count();
    (1..=200).contains(&n)
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c))
}

// ---------------------------------------------------------------- shared reading helpers

pub(crate) fn str_of<'a>(v: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .unwrap_or("")
}

pub(crate) fn u64_of(v: &Value, keys: &[&str]) -> u64 {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(Value::as_u64))
        .unwrap_or(0)
}

/// A tool card's verb, summary and exact input by plain rules, from the tool's name (any
/// agent's spelling) and its input object.
pub(crate) fn plain_card(tool: &str, input: &Value, cwd: &str) -> (ToolVerb, String, String) {
    let t = tool.to_ascii_lowercase();
    let path = || {
        str_of(
            input,
            &[
                "file_path",
                "filePath",
                "absolute_path",
                "path",
                "dir_path",
                "notebook_path",
            ],
        )
        .to_string()
    };
    let rel = |p: &str| one_line(&shown_path(p, cwd), MAX_SUMMARY);
    let quoted = |q: &str| format!("\"{}\"", one_line(q, MAX_SUMMARY - 2));
    match t.as_str() {
        "bash" | "shell" | "run_shell_command" | "powershell" | "command" => {
            let cmd = str_of(input, &["command", "cmd"]);
            (ToolVerb::Ran, one_line(cmd, MAX_SUMMARY), cmd.to_string())
        }
        "read" | "read_file" | "read_many_files" | "view" => {
            let p = path();
            (ToolVerb::Read, rel(&p), p)
        }
        "edit" | "multiedit" | "replace" | "patch" | "apply_patch" | "edit_file" => {
            let p = path();
            (ToolVerb::Edited, rel(&p), p)
        }
        "write" | "write_file" | "create_file" => {
            let p = path();
            (ToolVerb::Wrote, rel(&p), p)
        }
        "glob" | "grep" | "list" | "ls" | "list_directory" | "search_file_content" | "find" => {
            let pattern = str_of(input, &["pattern", "query", "path", "dir_path"]);
            (ToolVerb::Searched, quoted(pattern), pattern.to_string())
        }
        "websearch" | "web_search" | "google_web_search" => {
            let q = str_of(input, &["query", "q"]);
            (ToolVerb::SearchedWeb, quoted(q), q.to_string())
        }
        "webfetch" | "web_fetch" | "fetch" => {
            let url = str_of(input, &["url", "prompt"]);
            let shown = url
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            (
                ToolVerb::Fetched,
                one_line(shown, MAX_SUMMARY),
                url.to_string(),
            )
        }
        _ => (
            ToolVerb::Other,
            one_line(tool, MAX_SUMMARY),
            super::items::compact(input),
        ),
    }
}

/// A tool card from a name and input.
pub(crate) fn start_event(id: &str, tool: &str, input: &Value, cwd: &str) -> ChatEvent {
    let (verb, summary, input) = plain_card(tool, input, cwd);
    ChatEvent::ToolStart {
        id: id.to_string(),
        tool: tool.to_string(),
        verb,
        summary,
        input,
    }
}

/// Whether a tool's error reads as the agent's own refusal under its mode (a permission it
/// rejected), not a failure of the tool. Plain words only; unknown shapes read as failures.
pub(crate) fn reads_as_refusal(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    let about = [
        "permission",
        "approval",
        "policy",
        "not allowed",
        "confirmation",
    ];
    let refused = ["reject", "denied", "deny", "declin", "not allowed", "refus"];
    about.iter().any(|a| t.contains(a)) && refused.iter().any(|r| t.contains(r))
}

/// Output that reads as the operating system or a sandbox refusing access (`Access is
/// denied.`, `Permission denied`, `Operation not permitted`, `Read-only file system`,
/// PowerShell's `UnauthorizedAccessException`, `EACCES`, `EPERM`).
pub(crate) fn reads_as_access_denied(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    [
        "access is denied",
        "access denied",
        "permission denied",
        "operation not permitted",
        "read-only file system",
        "unauthorizedaccess",
        "eacces",
        "eperm",
    ]
    .iter()
    .any(|w| t.contains(w))
        || (t.contains("access to the path") && t.contains("denied"))
}

/// The output of a step that failed because the mode would not let it: the quiet line, then
/// what it said.
pub(crate) fn blocked_output(kind: AgentKind, said: &str) -> String {
    let said = said.trim();
    if said.is_empty() {
        kind.blocked_line()
    } else {
        format!("{}\n{said}", kind.blocked_line())
    }
}

/// The output of a card the agent refused: the plain line, then what it said.
pub(crate) fn declined_output(kind: AgentKind, said: &str) -> String {
    let said = said.trim();
    if said.is_empty() {
        kind.declined_line()
    } else {
        format!("{}\n{said}", kind.declined_line())
    }
}

/// The end of a card that ended in an error: `denied` when it reads as a refusal.
pub(crate) fn error_end(kind: AgentKind, id: &str, error: &str, ms: Option<u64>) -> ChatEvent {
    if reads_as_refusal(error) {
        ChatEvent::ToolEnd {
            id: id.to_string(),
            status: ToolStatus::Denied,
            output: declined_output(kind, error),
            ms,
        }
    } else {
        ChatEvent::ToolEnd {
            id: id.to_string(),
            status: ToolStatus::Failed,
            output: error.to_string(),
            ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_cards_across_spellings() {
        let cwd = "C:\\Users\\demo\\code\\tidewatch";
        let (v, s, _) = plain_card(
            "read_file",
            &json!({"absolute_path": "C:\\Users\\demo\\code\\tidewatch\\src\\a.rs"}),
            cwd,
        );
        assert_eq!((v, s.as_str()), (ToolVerb::Read, "src/a.rs"));
        let (v, s, i) = plain_card("bash", &json!({"command": "cargo test"}), cwd);
        assert_eq!(
            (v, s.as_str(), i.as_str()),
            (ToolVerb::Ran, "cargo test", "cargo test")
        );
        let (v, s, _) = plain_card("google_web_search", &json!({"query": "tide tables"}), cwd);
        assert_eq!((v, s.as_str()), (ToolVerb::SearchedWeb, "\"tide tables\""));
        let (v, s, _) = plain_card("brand_new", &json!({"x": 1}), cwd);
        assert_eq!((v, s.as_str()), (ToolVerb::Other, "brand_new"));
        assert!(reads_as_refusal(
            "This non-interactive run cannot ask the user for permission, so the request was rejected."
        ));
        assert!(!reads_as_refusal("No such file or directory"));
        assert!(valid_session_id("0199a213-81c0-7800-8aa1-bbab2a035a53"));
        assert!(valid_session_id("ses_4f2a9c"));
        assert!(!valid_session_id("x; calc"));
        assert!(!valid_session_id(""));
    }
}
