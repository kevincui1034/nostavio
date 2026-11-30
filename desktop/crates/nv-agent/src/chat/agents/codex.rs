//! Codex CLI (`codex exec --json`, its non-interactive mode; the event shapes are its
//! `exec_events.rs`).
//!
//! ```text
//! codex exec --json --skip-git-repo-check -C <folder> [-m <model>] <preset flags> -
//! codex exec --json --skip-git-repo-check -C <folder> [-m <model>] <preset flags> resume <id> -
//! ```
//! The prompt is read from stdin (`-`). Flags go before `resume` (not all are global).
//! Presets: `Ask` `--sandbox read-only`; `Usual` `--sandbox workspace-write -c
//! approval_policy="never"`; `Everything` `--dangerously-bypass-approvals-and-sandbox`.
//!
//! Events: `thread.started` (the session id), `turn.started`, `item.started` / `item.updated`
//! / `item.completed` (`agent_message` whole text; `reasoning` not shown; `command_execution`
//! with command, aggregated output, exit code and status, `declined` among them;
//! `file_change`; `mcp_tool_call`; `web_search`; `todo_list`; `collab_tool_call`; `error`),
//! `turn.completed` (usage), `turn.failed` and `error`. Anything else is skipped.
//!
//! Round 5 correction (a real turn on Codex 0.172): a command the read-only sandbox refused
//! arrives as `status: failed` with an access-denied message, not as `declined`. It stays a
//! failed step; under `Ask` or `Usual` its output then starts with the quiet line
//! `CODEX COULD NOT DO THIS IN THIS MODE`. Usage: `input_tokens` already holds the cached
//! input (`cached_input_tokens`), so the cached part is taken out of `input` and kept in
//! `cache_read`: every token is counted once.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::Path;

use nv_core::{AgentKind, PermPreset, StepUsage, ToolStatus, ToolVerb};
use serde_json::Value;

use super::{
    AgentAdapter, AgentTurnArgs, TaskArgs, blocked_output, declined_output, reads_as_access_denied,
    str_of, u64_of,
};
use crate::Result;
use crate::chat::items::{MAX_SUMMARY, compact, one_line, shown_path};
use crate::chat::parse::{ChatEvent, LineParser, json_line};

pub struct CodexAdapter;

impl AgentAdapter for CodexAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::Codex
    }

    fn turn_args(&self, t: &AgentTurnArgs<'_>) -> Option<Vec<String>> {
        let mut a: Vec<String> = vec![
            "exec".into(),
            "--json".into(),
            "--skip-git-repo-check".into(),
            "-C".into(),
            t.cwd.to_string_lossy().into_owned(),
        ];
        if let Some(m) = t.model {
            a.push("-m".into());
            a.push(m.to_string());
        }
        a.extend(self.preset_flags(t.preset));
        if let Some(id) = t.resume {
            a.push("resume".into());
            a.push(id.to_string());
        }
        a.push("-".into());
        Some(a)
    }

    fn parser(&self, cwd: &str) -> Box<dyn LineParser> {
        Box::new(CodexLines::new(cwd))
    }

    fn parser_in(&self, cwd: &str, preset: PermPreset) -> Box<dyn LineParser> {
        Box::new(CodexLines::new(cwd).in_preset(preset))
    }

    fn terminal_args(&self, session: &str) -> Vec<String> {
        vec!["resume".into(), session.into()]
    }

    fn npm_package(&self) -> Option<(&'static str, &'static str)> {
        Some(("@openai/codex", "codex"))
    }

    /// Round 6, task mode (flags confirmed in `codex exec --help` of Codex CLI 0.172.0):
    ///
    /// ```text
    /// codex exec --json --ephemeral --ignore-user-config --ignore-rules --skip-git-repo-check
    ///            --sandbox read-only -C <empty folder> <CODEX_TASK_OFF overrides>
    ///            -c model_catalog_json='<the run's restricted catalog>'
    ///            [-m <model>] [--output-schema <file>] [<the host's MCP server>] -
    /// ```
    ///
    /// `--ignore-user-config` leaves `$CODEX_HOME/config.toml` out ("auth still uses
    /// `CODEX_HOME`", so the user's sign-in keeps working); `--ignore-rules` leaves the user's
    /// and the project's execpolicy rules out; `--ephemeral` writes no session files. Approvals
    /// are `never` (an action that would need one is refused, never granted), the sandbox is
    /// read-only, `AGENTS.md` files are not read, and every built-in tool is off
    /// ([`CODEX_TASK_OFF`] and the restricted catalog, [`restrict_codex_catalog`]): without the
    /// catalog Codex 0.172's models run in "code mode" (`functions.exec`, a JavaScript cell that
    /// reaches `apply_patch` and the other nested tools) whatever the feature flags say, so a
    /// run without a catalog is never built. For the form task the host's server is the only MCP
    /// server (`mcp_servers.nostavio.*`), exposing only `tools`; its bearer token is read from
    /// the variable `token_env` in the run's environment.
    fn task_args(&self, t: &TaskArgs<'_>) -> Option<Vec<String>> {
        let catalog = toml_literal_path(t.model_catalog?)?;
        let mut a: Vec<String> = [
            "exec",
            "--json",
            "--ephemeral",
            "--ignore-user-config",
            "--ignore-rules",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "-C",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        a.push(t.cwd.to_string_lossy().into_owned());
        for o in CODEX_TASK_OFF {
            a.push("-c".into());
            a.push((*o).to_string());
        }
        a.push("-c".into());
        a.push(format!("model_catalog_json={catalog}"));
        if let Some(m) = t.model {
            a.push("-m".into());
            a.push(m.to_string());
        }
        if let Some(f) = t.output_schema {
            a.push("--output-schema".into());
            a.push(f.to_string_lossy().into_owned());
        }
        if let Some(mcp) = &t.mcp {
            if !loopback_mcp_url(mcp.url) || !plain_word(mcp.token_env) {
                return None;
            }
            if mcp.tools.is_empty() || !mcp.tools.iter().all(|x| plain_word(x)) {
                return None;
            }
            let tools = mcp
                .tools
                .iter()
                .map(|x| format!("\"{x}\""))
                .collect::<Vec<_>>()
                .join(",");
            let s = crate::mcp::SERVER_NAME;
            for o in [
                format!("mcp_servers.{s}.url=\"{}\"", mcp.url),
                format!("mcp_servers.{s}.bearer_token_env_var=\"{}\"", mcp.token_env),
                format!("mcp_servers.{s}.enabled_tools=[{tools}]"),
                format!("mcp_servers.{s}.required=true"),
                // Hardening round (a real run): Codex 0.172 asks before calling an MCP tool
                // without read-only annotations, and `approval_policy="never"` refuses the
                // question, so every host tool call was refused and no form could be filled.
                // The host's own tools are the run's whole job (and guarded by the host:
                // clicks by role, submit by the user's approval); everything else stays refused.
                format!("mcp_servers.{s}.default_tools_approval_mode=\"approve\""),
                format!("mcp_servers.{s}.startup_timeout_sec=30"),
                // `ask_user` waits for the user; the run's own deadline still holds.
                format!("mcp_servers.{s}.tool_timeout_sec=1800"),
            ] {
                a.push("-c".into());
                a.push(o);
            }
        }
        a.push("-".into());
        Some(a)
    }

    fn takes_output_schema(&self) -> bool {
        true
    }

    fn takes_run_mcp(&self) -> bool {
        true
    }

    fn task_catalog_args(&self) -> Option<&'static [&'static str]> {
        Some(&["debug", "models", "--bundled"])
    }

    /// The catalog is read under an empty `CODEX_HOME` of its own: no user config, no sign-in
    /// and no cache are involved, and `--bundled` reads nothing from the network.
    fn task_catalog_env(&self, home: &Path) -> Vec<(OsString, OsString)> {
        vec![("CODEX_HOME".into(), home.as_os_str().to_os_string())]
    }

    fn restrict_catalog(&self, raw: &str, model: Option<&str>) -> Option<String> {
        restrict_codex_catalog(raw, model)
    }
}

/// Round 6: the `-c` overrides every Codex task run gets (documented keys of the Codex config
/// reference and the feature names `codex features list` shows; each value is TOML).
/// Everything that could act outside the conversation is off. The hardening round (a real run
/// listed `functions.exec`, `apply_patch` and more under the first list) added every feature
/// below `features.goals`, and `tools.experimental_request_user_input`; the catalog
/// ([`restrict_codex_catalog`]) removes the tools these cannot.
pub const CODEX_TASK_OFF: &[&str] = &[
    "approval_policy=\"never\"",
    "web_search=\"disabled\"",
    "project_doc_max_bytes=0",
    "features.shell_tool=false",
    "features.multi_agent=false",
    "features.apps=false",
    "features.hooks=false",
    "features.memories=false",
    "features.goals=false",
    "features.view_image=false",
    "features.multi_agent_v2=false",
    "features.plugins=false",
    "features.remote_plugin=false",
    "features.tool_suggest=false",
    "features.image_generation=false",
    "features.sleep_tool=false",
    "features.code_mode=false",
    "features.code_mode_only=false",
    "features.send_message_to_user_async=false",
    "features.request_permissions_tool=false",
    "features.standalone_web_search=false",
    "features.browser_use=false",
    "features.computer_use=false",
    "tools.experimental_request_user_input.enabled=false",
    "skills.bundled.enabled=false",
    "skills.include_instructions=false",
];

/// The fields the run's catalog sets on every model, and why (Codex 0.172.0's tool plan,
/// `core/src/tools/spec_plan.rs`): a model's catalog entry, not the feature flags, decides
/// these tools.
///
/// | Field | Value | Removes |
/// |---|---|---|
/// | `tool_mode` | `null` | code mode: `functions.exec` (a JavaScript cell that calls every nested tool, `apply_patch` and `exec_command` among them) and `functions.wait` |
/// | `apply_patch_tool_type` | `null` | `apply_patch` (file edits) |
/// | `shell_type` | `"disabled"` | `exec_command` / `write_stdin` (also off by `features.shell_tool`) |
/// | `experimental_supported_tools` | `[]` | `clock.sleep`, `clock__curr_time`, `request_user_input_async`, `send_message_to_user_async` |
/// | `multi_agent_version` | `null` | the `collaboration.*` sub-agent tools |
/// | `supports_search_tool` | `false` | `tool_search` (MCP tools behind a search) |
/// | `node_repl_disabled` | `true` | the model's Node REPL |
pub const CODEX_CATALOG_RESTRICTIONS: &[(&str, &str)] = &[
    ("tool_mode", "null"),
    ("apply_patch_tool_type", "null"),
    ("shell_type", "\"disabled\""),
    ("experimental_supported_tools", "[]"),
    ("multi_agent_version", "null"),
    ("supports_search_tool", "false"),
    ("node_repl_disabled", "true"),
];

/// The run's model catalog from `codex debug models --bundled` (`{ "models": [ {...}, ... ] }`):
/// every model with [`CODEX_CATALOG_RESTRICTIONS`] applied, and, when the run names a model
/// the catalog does not list, a restricted copy of the first entry under that name (so a model
/// Codex would otherwise describe with its own defaults gets the same restrictions). `None`
/// when the output is not such a catalog: the run is then not started.
pub fn restrict_codex_catalog(raw: &str, model: Option<&str>) -> Option<String> {
    let mut v: Value = serde_json::from_str(raw.trim()).ok()?;
    let models = v.get_mut("models")?.as_array_mut()?;
    if models.is_empty() || !models.iter().all(Value::is_object) {
        return None;
    }
    let set = |m: &mut Value| -> Option<()> {
        let o = m.as_object_mut()?;
        for (k, json) in CODEX_CATALOG_RESTRICTIONS {
            o.insert((*k).to_string(), serde_json::from_str(json).ok()?);
        }
        Some(())
    };
    if let Some(slug) = model.map(str::trim).filter(|s| !s.is_empty())
        && !models
            .iter()
            .any(|m| m.get("slug").and_then(Value::as_str) == Some(slug))
    {
        let mut copy = models.first()?.clone();
        let o = copy.as_object_mut()?;
        o.insert("slug".into(), Value::String(slug.to_string()));
        o.insert("display_name".into(), Value::String(slug.to_string()));
        models.push(copy);
    }
    for m in models.iter_mut() {
        set(m)?;
    }
    serde_json::to_string(&v).ok()
}

/// A path as a TOML literal string (`'C:\...'`) for a `-c` value; `None` when it cannot be one
/// (a `'`, a control character, not valid Unicode).
fn toml_literal_path(p: &Path) -> Option<String> {
    let s = p.to_str()?;
    if s.is_empty() || s.contains('\'') || s.chars().any(char::is_control) {
        return None;
    }
    Some(format!("'{s}'"))
}

/// `http://127.0.0.1:<port>/mcp` and nothing else (the host's own loopback server).
fn loopback_mcp_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://127.0.0.1:") else {
        return false;
    };
    let Some(port) = rest.strip_suffix("/mcp") else {
        return false;
    };
    !port.is_empty() && port.len() <= 5 && port.chars().all(|c| c.is_ascii_digit())
}

/// A name that may stand inside a TOML string on a command line: letters, digits, `_`.
fn plain_word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Codex's JSONL, one turn.
pub struct CodexLines {
    cwd: String,
    /// Items whose card is open.
    started: HashSet<String>,
    /// The chat's preset (`None`: not known, no mode note).
    preset: Option<PermPreset>,
}

impl CodexLines {
    pub fn new(cwd: &str) -> CodexLines {
        CodexLines {
            cwd: cwd.to_string(),
            started: HashSet::new(),
            preset: None,
        }
    }

    /// The parser for a chat under `preset`.
    pub fn in_preset(mut self, preset: PermPreset) -> CodexLines {
        self.preset = Some(preset);
        self
    }

    /// A failed command's output: under a sandboxed mode (`Ask`, `Usual`) an access-denied
    /// message gets the quiet line that says the mode would not let it.
    fn failed_output(&self, output: String) -> String {
        let sandboxed = matches!(self.preset, Some(PermPreset::Ask | PermPreset::Usual));
        if sandboxed && reads_as_access_denied(&output) {
            blocked_output(AgentKind::Codex, &output)
        } else {
            output
        }
    }

    fn start(
        &mut self,
        id: &str,
        tool: &str,
        verb: ToolVerb,
        summary: String,
        input: String,
    ) -> ChatEvent {
        self.started.insert(id.to_string());
        ChatEvent::ToolStart {
            id: id.to_string(),
            tool: tool.to_string(),
            verb,
            summary,
            input,
        }
    }

    /// The card's start for an item (what it shows before it finishes).
    fn card(&mut self, id: &str, kind: &str, item: &Value) -> Option<ChatEvent> {
        let ev = match kind {
            "command_execution" => {
                let cmd = str_of(item, &["command"]);
                self.start(
                    id,
                    "command_execution",
                    ToolVerb::Ran,
                    one_line(cmd, MAX_SUMMARY),
                    cmd.to_string(),
                )
            }
            "file_change" => {
                let changes: Vec<(String, String)> = item
                    .get("changes")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|c| {
                                (
                                    str_of(c, &["kind"]).to_string(),
                                    str_of(c, &["path"]).to_string(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let all_added = !changes.is_empty() && changes.iter().all(|(k, _)| k == "add");
                let summary = match changes.as_slice() {
                    [(_, p)] => one_line(&shown_path(p, &self.cwd), MAX_SUMMARY),
                    many => format!("{} files", many.len()),
                };
                let input = changes
                    .iter()
                    .map(|(k, p)| format!("{k} {}", shown_path(p, &self.cwd)))
                    .collect::<Vec<_>>()
                    .join("\n");
                let verb = if all_added {
                    ToolVerb::Wrote
                } else {
                    ToolVerb::Edited
                };
                self.start(id, "file_change", verb, summary, input)
            }
            "mcp_tool_call" => {
                let server = str_of(item, &["server"]);
                let tool = str_of(item, &["tool"]);
                let args = item.get("arguments").cloned().unwrap_or(Value::Null);
                self.start(
                    id,
                    &format!("mcp__{server}__{tool}"),
                    ToolVerb::Other,
                    one_line(&format!("{server} · {tool}"), MAX_SUMMARY),
                    compact(&args),
                )
            }
            "web_search" => {
                let q = str_of(item, &["query"]);
                self.start(
                    id,
                    "web_search",
                    ToolVerb::SearchedWeb,
                    format!("\"{}\"", one_line(q, MAX_SUMMARY - 2)),
                    q.to_string(),
                )
            }
            "todo_list" => {
                let (summary, list) = todo(item);
                self.start(id, "todo_list", ToolVerb::Other, summary, list)
            }
            "collab_tool_call" => {
                let tool = str_of(item, &["tool"]);
                let prompt = str_of(item, &["prompt"]);
                self.start(
                    id,
                    "collab_tool_call",
                    ToolVerb::Other,
                    one_line(&format!("agents · {tool}"), MAX_SUMMARY),
                    prompt.to_string(),
                )
            }
            _ => return None,
        };
        Some(ev)
    }

    fn item(&mut self, phase: &str, item: &Value) -> Vec<ChatEvent> {
        let id = str_of(item, &["id"]).to_string();
        let kind = str_of(item, &["type"]);
        match kind {
            "agent_message" => {
                if phase == "item.completed" {
                    let text = str_of(item, &["text"]);
                    if !text.is_empty() {
                        return vec![ChatEvent::AssistantText {
                            text: text.to_string(),
                        }];
                    }
                }
                return Vec::new();
            }
            // Reasoning summaries are not shown.
            "reasoning" => return Vec::new(),
            // A non-fatal error: kept for a failed turn's message, not shown.
            "error" => {
                let message = str_of(item, &["message"]);
                return if message.is_empty() {
                    Vec::new()
                } else {
                    vec![ChatEvent::ApiError {
                        message: message.to_string(),
                    }]
                };
            }
            _ => {}
        }
        if id.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if !self.started.contains(&id) {
            match self.card(&id, kind, item) {
                Some(ev) => out.push(ev),
                None => return out,
            }
        }
        match phase {
            "item.updated" => {
                let progress = match kind {
                    "command_execution" => {
                        Some((None, str_of(item, &["aggregated_output"]).to_string()))
                    }
                    "todo_list" => {
                        let (summary, list) = todo(item);
                        Some((Some(summary), list))
                    }
                    _ => None,
                };
                if let Some((summary, output)) = progress {
                    out.push(ChatEvent::ToolProgress {
                        id: id.clone(),
                        summary,
                        output,
                    });
                }
            }
            "item.completed" => {
                self.started.remove(&id);
                out.push(self.end(&id, kind, item));
            }
            _ => {}
        }
        out
    }

    fn end(&self, id: &str, kind: &str, item: &Value) -> ChatEvent {
        let status_word = str_of(item, &["status"]);
        let (status, output) = match kind {
            "command_execution" => {
                let output = str_of(item, &["aggregated_output"]).to_string();
                let code = item.get("exit_code").and_then(Value::as_i64);
                match status_word {
                    "declined" => (
                        ToolStatus::Denied,
                        declined_output(AgentKind::Codex, &output),
                    ),
                    "failed" => (ToolStatus::Failed, self.failed_output(output)),
                    _ if code.is_some_and(|c| c != 0) => {
                        (ToolStatus::Failed, self.failed_output(output))
                    }
                    _ => (ToolStatus::Done, output),
                }
            }
            "file_change" => {
                let lines = item
                    .get("changes")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|c| {
                                let verb = match str_of(c, &["kind"]) {
                                    "add" => "added",
                                    "delete" => "deleted",
                                    _ => "updated",
                                };
                                format!("{verb} {}", shown_path(str_of(c, &["path"]), &self.cwd))
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let status = if status_word == "failed" {
                    ToolStatus::Failed
                } else {
                    ToolStatus::Done
                };
                (status, lines)
            }
            "mcp_tool_call" => {
                let error = item
                    .get("error")
                    .map(|e| str_of(e, &["message"]))
                    .unwrap_or("");
                if status_word == "failed" || !error.is_empty() {
                    (ToolStatus::Failed, error.to_string())
                } else {
                    let text = item
                        .get("result")
                        .and_then(|r| r.get("content"))
                        .and_then(Value::as_array)
                        .map(|blocks| {
                            blocks
                                .iter()
                                .filter_map(|b| b.get("text").and_then(Value::as_str))
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default();
                    (ToolStatus::Done, text)
                }
            }
            "web_search" => (ToolStatus::Done, String::new()),
            "todo_list" => (ToolStatus::Done, todo(item).1),
            _ => {
                if status_word == "failed" {
                    (ToolStatus::Failed, String::new())
                } else {
                    (ToolStatus::Done, String::new())
                }
            }
        };
        ChatEvent::ToolEnd {
            id: id.to_string(),
            status,
            output,
            ms: None,
        }
    }
}

/// A to-do list's summary (`Plan · 2 of 5 done`) and its lines (`[x] ...`).
fn todo(item: &Value) -> (String, String) {
    let items: Vec<(bool, String)> = item
        .get("items")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|t| {
                    (
                        t.get("completed").and_then(Value::as_bool).unwrap_or(false),
                        str_of(t, &["text"]).to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let done = items.iter().filter(|(d, _)| *d).count();
    let lines = items
        .iter()
        .map(|(d, t)| format!("[{}] {t}", if *d { "x" } else { " " }))
        .collect::<Vec<_>>()
        .join("\n");
    (format!("Plan · {done} of {} done", items.len()), lines)
}

/// `turn.completed.usage`: input includes the cached input.
fn usage(v: &Value) -> StepUsage {
    let input = u64_of(v, &["input_tokens"]);
    let cached = u64_of(v, &["cached_input_tokens"]);
    StepUsage {
        input: input.saturating_sub(cached),
        output: u64_of(v, &["output_tokens"]),
        cache_read: cached,
        cache_write: u64_of(v, &["cache_write_input_tokens"]),
        turns: 1,
    }
}

impl LineParser for CodexLines {
    fn parse(&mut self, line: &str) -> Result<Vec<ChatEvent>> {
        let Some(v) = json_line(line)? else {
            return Ok(Vec::new());
        };
        let kind = str_of(&v, &["type"]);
        Ok(match kind {
            "thread.started" => {
                let id = str_of(&v, &["thread_id"]);
                if id.is_empty() {
                    Vec::new()
                } else {
                    vec![ChatEvent::Init {
                        session_id: id.to_string(),
                        model: String::new(),
                    }]
                }
            }
            "item.started" | "item.updated" | "item.completed" => match v.get("item") {
                Some(item) => self.item(kind, item),
                None => Vec::new(),
            },
            "turn.completed" => vec![ChatEvent::Result {
                session_id: String::new(),
                usage: v.get("usage").map(usage).unwrap_or_default(),
                cost_usd: None,
                is_error: false,
                text: String::new(),
                duration_ms: None,
            }],
            "turn.failed" => {
                let message = v
                    .get("error")
                    .map(|e| str_of(e, &["message"]))
                    .unwrap_or("")
                    .to_string();
                vec![ChatEvent::Result {
                    session_id: String::new(),
                    usage: StepUsage::default(),
                    cost_usd: None,
                    is_error: true,
                    text: if message.is_empty() {
                        "Codex CLI reported that the turn failed.".into()
                    } else {
                        message
                    },
                    duration_ms: None,
                }]
            }
            "error" => {
                let message = str_of(&v, &["message"]);
                if message.is_empty() {
                    Vec::new()
                } else {
                    vec![ChatEvent::ApiError {
                        message: message.to_string(),
                    }]
                }
            }
            // turn.started and anything new.
            _ => Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use nv_core::PermPreset;

    const CWD: &str = "C:\\Users\\demo\\code\\tidewatch";

    fn all(lines: &[&str]) -> Vec<ChatEvent> {
        let mut p = CodexLines::new(CWD);
        lines.iter().flat_map(|l| p.parse(l).unwrap()).collect()
    }

    #[test]
    fn argv_per_preset_first_and_resumed() {
        let a = CodexAdapter;
        let cwd = Path::new(CWD);
        let first = a
            .turn_args(&AgentTurnArgs {
                cwd,
                resume: None,
                model: Some("gpt-6.2-sol"),
                preset: PermPreset::Usual,
            })
            .unwrap();
        assert_eq!(
            first,
            [
                "exec",
                "--json",
                "--skip-git-repo-check",
                "-C",
                CWD,
                "-m",
                "gpt-6.2-sol",
                "--sandbox",
                "workspace-write",
                "-c",
                "approval_policy=\"never\"",
                "-",
            ]
        );
        let later = a
            .turn_args(&AgentTurnArgs {
                cwd,
                resume: Some("0199a213-81c0-7800-8aa1-bbab2a035a53"),
                model: None,
                preset: PermPreset::Ask,
            })
            .unwrap();
        assert_eq!(
            later,
            [
                "exec",
                "--json",
                "--skip-git-repo-check",
                "-C",
                CWD,
                "--sandbox",
                "read-only",
                "resume",
                "0199a213-81c0-7800-8aa1-bbab2a035a53",
                "-",
            ]
        );
        assert_eq!(
            a.preset_flags(PermPreset::Everything),
            ["--dangerously-bypass-approvals-and-sandbox"]
        );
        assert_eq!(a.terminal_args("t-1"), ["resume", "t-1"]);
    }

    #[test]
    fn a_turn_with_a_command_and_a_message() {
        let ev = all(&[
            r#"{"type":"thread.started","thread_id":"0199a213-81c0-7800-8aa1-bbab2a035a53"}"#,
            r#"{"type":"turn.started"}"#,
            r#"{"type":"item.started","item":{"id":"item_0","type":"reasoning","text":"thinking about tides"}}"#,
            r#"{"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"cargo test --quiet","aggregated_output":"","exit_code":null,"status":"in_progress"}}"#,
            r#"{"type":"item.updated","item":{"id":"item_1","type":"command_execution","command":"cargo test --quiet","aggregated_output":"running 3 tests","exit_code":null,"status":"in_progress"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"cargo test --quiet","aggregated_output":"test result: ok. 3 passed (fictional)","exit_code":0,"status":"completed"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"The tide tests pass."}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":2400,"cached_input_tokens":2000,"output_tokens":120,"reasoning_output_tokens":30}}"#,
        ]);
        assert!(
            matches!(&ev[0], ChatEvent::Init { session_id, .. } if session_id.starts_with("0199a213"))
        );
        assert!(
            matches!(&ev[1], ChatEvent::ToolStart { verb: ToolVerb::Ran, summary, .. } if summary == "cargo test --quiet")
        );
        assert!(
            matches!(&ev[2], ChatEvent::ToolProgress { output, .. } if output == "running 3 tests")
        );
        assert!(matches!(
            &ev[3],
            ChatEvent::ToolEnd {
                status: ToolStatus::Done,
                ..
            }
        ));
        assert!(
            matches!(&ev[4], ChatEvent::AssistantText { text } if text == "The tide tests pass.")
        );
        match &ev[5] {
            ChatEvent::Result {
                usage, is_error, ..
            } => {
                assert!(!is_error);
                assert_eq!(
                    (usage.input, usage.cache_read, usage.output),
                    (400, 2000, 120)
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(ev.len(), 6);
    }

    #[test]
    fn a_declined_command_reads_as_codex_refusing_it() {
        let ev = all(&[
            r#"{"type":"item.started","item":{"id":"item_3","type":"command_execution","command":"rm -rf build","aggregated_output":"","exit_code":null,"status":"in_progress"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_3","type":"command_execution","command":"rm -rf build","aggregated_output":"","exit_code":null,"status":"declined"}}"#,
            // Completed with no start seen: the card opens and closes at once.
            r#"{"type":"item.completed","item":{"id":"item_4","type":"command_execution","command":"curl example.com","aggregated_output":"blocked by policy","exit_code":null,"status":"declined"}}"#,
        ]);
        match &ev[1] {
            ChatEvent::ToolEnd { status, output, .. } => {
                assert_eq!(*status, ToolStatus::Denied);
                assert_eq!(output, "CODEX DID NOT RUN THIS · NOT ALLOWED IN THIS MODE");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(&ev[2], ChatEvent::ToolStart { .. }));
        assert!(
            matches!(&ev[3], ChatEvent::ToolEnd { status: ToolStatus::Denied, output, .. } if output.ends_with("blocked by policy"))
        );
    }

    /// Codex 0.172 reports a command its read-only sandbox refused as `failed` with an
    /// access-denied message (fictional paths). It stays failed; under `Ask` and `Usual` the
    /// output starts with the quiet mode line, under `Everything` (no sandbox) it does not, and
    /// an ordinary failure never gets it.
    #[test]
    fn a_command_the_sandbox_refused_stays_failed_with_the_mode_note() {
        let lines = [
            r#"{"type":"item.completed","item":{"id":"c1","type":"command_execution","command":"Set-Content notes.md 'x'","aggregated_output":"Set-Content : Access to the path 'C:\\Users\\demo\\code\\tidewatch\\notes.md' is denied.","exit_code":1,"status":"failed"}}"#,
            r#"{"type":"item.completed","item":{"id":"c2","type":"command_execution","command":"touch a.txt","aggregated_output":"touch: cannot touch 'a.txt': Permission denied","exit_code":1,"status":"completed"}}"#,
            r#"{"type":"item.completed","item":{"id":"c3","type":"command_execution","command":"cargo test","aggregated_output":"test result: FAILED. 1 failed (fictional)","exit_code":101,"status":"failed"}}"#,
        ];
        let ends = |preset: Option<PermPreset>| -> Vec<(ToolStatus, String)> {
            let mut p = match preset {
                Some(x) => CodexLines::new(CWD).in_preset(x),
                None => CodexLines::new(CWD),
            };
            lines
                .iter()
                .flat_map(|l| p.parse(l).unwrap())
                .filter_map(|e| match e {
                    ChatEvent::ToolEnd { status, output, .. } => Some((status, output)),
                    _ => None,
                })
                .collect()
        };
        for preset in [PermPreset::Ask, PermPreset::Usual] {
            let e = ends(Some(preset));
            assert_eq!(e.len(), 3);
            assert_eq!(
                e[0].0,
                ToolStatus::Failed,
                "a failed step, not a denied card"
            );
            assert!(
                e[0].1
                    .starts_with("CODEX COULD NOT DO THIS IN THIS MODE\nSet-Content : Access"),
                "{preset:?}: {}",
                e[0].1
            );
            assert_eq!(e[1].0, ToolStatus::Failed);
            assert!(e[1].1.starts_with("CODEX COULD NOT DO THIS IN THIS MODE\n"));
            assert_eq!(e[2].0, ToolStatus::Failed);
            assert!(!e[2].1.contains("IN THIS MODE"), "an ordinary failure");
        }
        for preset in [Some(PermPreset::Everything), None] {
            assert!(
                ends(preset)
                    .iter()
                    .all(|(s, o)| *s == ToolStatus::Failed && !o.contains("IN THIS MODE")),
                "{preset:?}"
            );
        }
        // The adapter builds the parser for the chat's preset.
        let mut p = CodexAdapter.parser_in(CWD, PermPreset::Ask);
        let ev = p.parse(lines[0]).unwrap();
        assert!(ev.iter().any(|e| matches!(
            e,
            ChatEvent::ToolEnd { output, .. }
                if output.starts_with("CODEX COULD NOT DO THIS IN THIS MODE")
        )));
    }

    /// The real two-step turn's usage (about 61,000 input tokens, 48,000 of them cached): the
    /// cached part is kept apart and every token counted once in the total.
    #[test]
    fn cached_input_is_counted_once() {
        let ev = all(&[
            r#"{"type":"turn.completed","usage":{"input_tokens":61240,"cached_input_tokens":48128,"output_tokens":912,"reasoning_output_tokens":300}}"#,
        ]);
        match &ev[0] {
            ChatEvent::Result { usage, .. } => {
                assert_eq!(usage.input, 61_240 - 48_128);
                assert_eq!(usage.cache_read, 48_128);
                assert_eq!(usage.output, 912);
                assert_eq!(usage.total_tokens(), 61_240 + 912, "no token twice");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn files_mcp_search_todo_and_failures() {
        let ev = all(&[
            r#"{"type":"item.completed","item":{"id":"f1","type":"file_change","changes":[{"path":"C:\\Users\\demo\\code\\tidewatch\\src\\a.rs","kind":"update"}],"status":"completed"}}"#,
            r#"{"type":"item.completed","item":{"id":"f2","type":"file_change","changes":[{"path":"a.md","kind":"add"},{"path":"b.md","kind":"add"}],"status":"failed"}}"#,
            r#"{"type":"item.started","item":{"id":"m1","type":"mcp_tool_call","server":"tides","tool":"lookup","arguments":{"station":"Harbour"},"result":null,"error":null,"status":"in_progress"}}"#,
            r#"{"type":"item.completed","item":{"id":"m1","type":"mcp_tool_call","server":"tides","tool":"lookup","arguments":{"station":"Harbour"},"result":{"content":[{"type":"text","text":"high water 06:12"}],"structured_content":null},"error":null,"status":"completed"}}"#,
            r#"{"type":"item.started","item":{"id":"w1","type":"web_search","query":"harbour tide tables","action":{"type":"search"}}}"#,
            r#"{"type":"item.completed","item":{"id":"t1","type":"todo_list","items":[{"text":"Read the tables","completed":true},{"text":"Fix the offset","completed":false}]}}"#,
            r#"{"type":"item.completed","item":{"id":"e1","type":"error","message":"model fell back (fictional)"}}"#,
            r#"{"type":"turn.failed","error":{"message":"stream disconnected (fictional)"}}"#,
        ]);
        assert!(
            matches!(&ev[0], ChatEvent::ToolStart { verb: ToolVerb::Edited, summary, .. } if summary == "src/a.rs")
        );
        assert!(
            matches!(&ev[1], ChatEvent::ToolEnd { status: ToolStatus::Done, output, .. } if output == "updated src/a.rs")
        );
        assert!(
            matches!(&ev[2], ChatEvent::ToolStart { verb: ToolVerb::Wrote, summary, .. } if summary == "2 files")
        );
        assert!(matches!(
            &ev[3],
            ChatEvent::ToolEnd {
                status: ToolStatus::Failed,
                ..
            }
        ));
        assert!(
            matches!(&ev[4], ChatEvent::ToolStart { tool, summary, .. } if tool == "mcp__tides__lookup" && summary == "tides · lookup")
        );
        assert!(
            matches!(&ev[5], ChatEvent::ToolEnd { output, .. } if output == "high water 06:12")
        );
        assert!(matches!(
            &ev[6],
            ChatEvent::ToolStart {
                verb: ToolVerb::SearchedWeb,
                ..
            }
        ));
        assert!(
            matches!(&ev[7], ChatEvent::ToolStart { summary, .. } if summary == "Plan · 1 of 2 done")
        );
        assert!(
            matches!(&ev[8], ChatEvent::ToolEnd { output, .. } if output.contains("[x] Read the tables"))
        );
        assert!(matches!(&ev[9], ChatEvent::ApiError { .. }));
        assert!(
            matches!(&ev[10], ChatEvent::Result { is_error: true, text, .. } if text.contains("stream disconnected"))
        );
    }

    /// The run's catalog: every model gets the restrictions (fields of the real 0.172 catalog,
    /// fictional models); a model the catalog does not list gets a restricted copy; anything
    /// that is not a catalog is refused, so the run is not started.
    #[test]
    fn the_run_catalog_restricts_every_model() {
        let raw = r#"{"models":[
            {"slug":"gpt-fake-1","display_name":"GPT Fake 1","tool_mode":"code_mode_only","apply_patch_tool_type":"freeform","shell_type":"unified_exec","experimental_supported_tools":["clock","request_user_input_async","send_message_to_user_async"],"multi_agent_version":"v2","supports_search_tool":true,"node_repl_disabled":false,"context_window":272000},
            {"slug":"gpt-fake-2","display_name":"GPT Fake 2","tool_mode":null,"apply_patch_tool_type":"freeform","shell_type":"unified_exec","experimental_supported_tools":[]}
        ]}"#;
        let check = |m: &Value| {
            assert_eq!(m["tool_mode"], Value::Null);
            assert_eq!(m["apply_patch_tool_type"], Value::Null);
            assert_eq!(m["shell_type"], "disabled");
            assert_eq!(m["experimental_supported_tools"], serde_json::json!([]));
            assert_eq!(m["multi_agent_version"], Value::Null);
            assert_eq!(m["supports_search_tool"], false);
            assert_eq!(m["node_repl_disabled"], true);
        };
        let v: Value = serde_json::from_str(&restrict_codex_catalog(raw, None).unwrap()).unwrap();
        let models = v["models"].as_array().unwrap();
        assert_eq!(models.len(), 2);
        models.iter().for_each(check);
        assert_eq!(models[0]["context_window"], 272000, "other fields kept");
        // A listed model: no copy. An unlisted one: a restricted copy under its name.
        let listed: Value =
            serde_json::from_str(&restrict_codex_catalog(raw, Some("gpt-fake-2")).unwrap())
                .unwrap();
        assert_eq!(listed["models"].as_array().unwrap().len(), 2);
        let other: Value =
            serde_json::from_str(&restrict_codex_catalog(raw, Some("gpt-other")).unwrap()).unwrap();
        let m = other["models"].as_array().unwrap();
        assert_eq!(m.len(), 3);
        assert_eq!(m[2]["slug"], "gpt-other");
        check(&m[2]);
        for bad in [
            "",
            "not json",
            "[]",
            r#"{"models":[]}"#,
            r#"{"models":[1]}"#,
            r#"{"x":1}"#,
        ] {
            assert_eq!(restrict_codex_catalog(bad, None), None, "{bad}");
        }
        // The catalog goes on the command line as a TOML literal string; a path that cannot
        // be one refuses the run.
        assert_eq!(
            toml_literal_path(Path::new("C:\\data\\runs\\r1.models.json")).as_deref(),
            Some("'C:\\data\\runs\\r1.models.json'")
        );
        assert_eq!(
            toml_literal_path(Path::new("C:\\it's\\r1.models.json")),
            None
        );
        let no_catalog = TaskArgs {
            cwd: Path::new(CWD),
            model: None,
            output_schema: None,
            model_catalog: None,
            mcp: None,
        };
        assert_eq!(
            CodexAdapter.task_args(&no_catalog),
            None,
            "never without the catalog"
        );
    }

    #[test]
    fn unknown_and_malformed_lines() {
        let mut p = CodexLines::new(CWD);
        for line in [
            r#"{"type":"turn.started"}"#,
            r#"{"type":"something.new","x":1}"#,
            r#"{"type":"item.started","item":{"id":"z","type":"brand_new_item"}}"#,
            r#"{"type":"item.completed"}"#,
            r#"{"no_type":true}"#,
            "",
        ] {
            assert!(p.parse(line).unwrap().is_empty(), "{line}");
        }
        let e = p.parse("secret words {").unwrap_err();
        assert!(!e.to_string().contains("secret"));
    }
}
