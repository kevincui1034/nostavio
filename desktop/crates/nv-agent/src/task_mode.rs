//! Round 6 (`nostavio-automation-agents.md` §4.1): Nostavio's own tasks on any agent CLI, the
//! `task` mode beside the chat turn on each adapter ([`crate::chat::AgentAdapter::task_args`]).
//!
//! One task run is one turn, never resumed: the prompt on stdin, an EMPTY folder created for the
//! run under `runs_dir` and removed after it (the schema file sits beside it, never in it), the
//! agent's most restricted mode, the clean environment of the chat turns
//! ([`crate::chat::child_env`]: no Nostavio variable, no host secret), a hard deadline. It returns
//! the final text (the agent's last message), the usage and how it ended ([`TaskOutcome`]).
//! An agent whose built-in tools are decided by its model catalog (Codex) first prints its own
//! catalog, which the adapter restricts and the run gets as a file beside its folder
//! ([`AgentAdapter::restrict_catalog`]); when that fails the run is refused, never started
//! with its tools on.
//!
//! [`AgentAdapter::restrict_catalog`]: crate::chat::AgentAdapter::restrict_catalog
//!
//! Claude Code's task mode is not this: it is the automation runner ([`crate::RunSpec`],
//! [`crate::ClaudeRunner`]) with its lockdown, unchanged ([`crate::chat::TaskMode`]).
//!
//! The answer's shape is never trusted: [`extract_json`] finds the JSON object in the final
//! text; the host validates it with the task's schema and its honesty checks.

use std::ffi::OsString;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use nv_core::{AgentKind, PermPreset, StepUsage, ToolStatus};
use serde_json::{Map, Value};

use crate::chat::{
    ChatEvent, Launch, Launcher, TaskArgs, TaskMcp, TaskMode, TurnExit, TurnLimits, TurnOutput,
    adapter, child_env, start_launch, valid_model_id,
};
use crate::{AgentError, McpEndpoint, Result, Task};

/// The variable a form task run reads the host server's bearer token from (set in that run's
/// environment only).
pub const TASK_MCP_TOKEN_ENV: &str = "NOSTAVIO_TASK_MCP_TOKEN";

/// The usage ledger's step for one task run: the task's own name on Claude Code (as before
/// round 6), `<task>.<agent>` on any other agent (`gapFill.codex`).
pub fn usage_step(task: Task, agent: AgentKind) -> String {
    match agent {
        AgentKind::Claude => task.name().to_string(),
        other => format!("{}.{}", task.name(), other.as_str()),
    }
}

/// The task and agent a ledger step names ([`usage_step`] read back). A step with no agent part
/// is Claude Code's.
pub fn step_agent(step: &str) -> (&str, AgentKind) {
    if let Some((task, agent)) = step.rsplit_once('.') {
        for k in AgentKind::ALL {
            if k != AgentKind::Claude && k.as_str() == agent {
                return (task, k);
            }
        }
    }
    (step, AgentKind::Claude)
}

/// One task run on an agent whose task mode is [`TaskMode::Stdin`].
#[derive(Debug, Clone)]
pub struct TaskModeSpec {
    pub kind: AgentKind,
    /// The real program (a shim already resolved).
    pub launcher: Launcher,
    pub task: Task,
    /// The task's prompt (prefix and data block), written to stdin byte for byte.
    pub prompt: String,
    /// `None`: the agent's own default model.
    pub model: Option<String>,
    /// The host's tool server (the form task only).
    pub mcp: Option<McpEndpoint>,
    /// Pass the task's JSON schema to an agent that takes one ([`output_schema`]).
    pub output_schema: bool,
    /// The whole run's deadline (also the longest silence).
    pub timeout: Duration,
    /// Where the run's empty folder is made (`<runs_dir>/<id>`) and its schema file put.
    pub runs_dir: PathBuf,
    /// Values that must never reach the child's environment (the host's local token).
    pub secrets: Vec<String>,
    /// Keep every line the agent printed on stdout in [`TaskOutcome::stream`] (the
    /// confinement probes read item types the chat parser does not show). Off in the product.
    pub keep_stream: bool,
}

/// How long reading an agent's own model catalog may take.
pub const CATALOG_TIMEOUT: Duration = Duration::from_secs(30);
/// The most of a catalog read (Codex 0.172's bundled catalog is about 0.9 MB).
pub const CATALOG_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// How a task run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskEnd {
    /// The agent finished its turn (its final text is in [`TaskOutcome::text`]).
    Finished,
    /// The agent reported a failure of its own (a failed turn, an error result).
    Failed { message: String },
    /// The failure reads as the agent not being signed in.
    SignedOut { message: String },
    /// The deadline passed; the process tree was killed.
    TimedOut,
    /// Stopped by the caller.
    Cancelled,
    /// It exited without finishing (a crash, a non-zero exit, unreadable output).
    Crashed { code: Option<i32>, message: String },
}

/// A tool step the run's stream showed (for logs and the confinement probes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenTool {
    pub tool: String,
    pub summary: String,
    pub status: Option<ToolStatus>,
}

/// What one task run gave back.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskOutcome {
    pub kind: AgentKind,
    /// The final answer: the last message of the turn (Codex: its last `agent_message`).
    pub text: String,
    pub usage: StepUsage,
    pub cost_usd: Option<f64>,
    /// The agent's session id (never resumed).
    pub session_id: Option<String>,
    pub end: TaskEnd,
    pub tools: Vec<SeenTool>,
    /// The argument list as run (the prompt and the token are never in it).
    pub args: Vec<String>,
    /// Every stdout line, when [`TaskModeSpec::keep_stream`] asked for it; else empty.
    pub stream: Vec<String>,
}

impl TaskOutcome {
    pub fn finished(&self) -> bool {
        self.end == TaskEnd::Finished
    }
}

/// The task's JSON schema as a help for an agent's structured-output flag: every property
/// required and no length or count limits (strict structured-output modes reject optional
/// properties and some keywords). The host still validates against [`Task::schema`] itself.
pub fn output_schema(task: Task) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("maxLength");
                m.remove("maxItems");
                if let Some(Value::Object(props)) = m.get("properties") {
                    let keys: Vec<Value> = props.keys().cloned().map(Value::String).collect();
                    m.insert("required".into(), Value::Array(keys));
                }
                for (_, child) in m.iter_mut() {
                    walk(child);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(walk),
            _ => {}
        }
    }
    let mut s = task.schema();
    walk(&mut s);
    s
}

/// The argument list of a task run (pure; the launcher's prefix first). `None` when the agent
/// has no such task mode (Claude Code), the model id may not go on a command line, a form
/// task cannot be built for it (it cannot be given the host's tools for one run), or it needs
/// a restricted model catalog and `catalog_file` is `None` (Codex).
pub fn task_argv(
    kind: AgentKind,
    launcher: &Launcher,
    cwd: &Path,
    model: Option<&str>,
    schema_file: Option<&Path>,
    catalog_file: Option<&Path>,
    mcp_url: Option<&str>,
) -> Option<Vec<String>> {
    let a = adapter(kind);
    if a.task_mode() != TaskMode::Stdin {
        return None;
    }
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    if model.is_some_and(|m| !valid_model_id(m)) {
        return None;
    }
    if mcp_url.is_some() && !a.takes_run_mcp() {
        return None;
    }
    let args = a.task_args(&TaskArgs {
        cwd,
        model,
        output_schema: schema_file.filter(|_| a.takes_output_schema()),
        model_catalog: catalog_file.filter(|_| a.task_catalog_args().is_some()),
        mcp: mcp_url.map(|url| TaskMcp {
            url,
            token_env: TASK_MCP_TOKEN_ENV,
            tools: crate::TOOL_NAMES,
        }),
    })?;
    Some(launcher.argv(&args))
}

/// The run's folder and the files beside it, removed when dropped.
struct RunFolder {
    dir: PathBuf,
    beside: Vec<PathBuf>,
}

impl Drop for RunFolder {
    fn drop(&mut self) {
        for f in &self.beside {
            if f.is_dir() {
                let _ = std::fs::remove_dir_all(f);
            } else {
                let _ = std::fs::remove_file(f);
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The run's restricted model catalog, written beside its folder (`<run>.models.json`), for an
/// agent that needs one. The installed CLI prints its own catalog (Codex: `debug models
/// --bundled`, under an empty home folder of its own beside the run, removed at once); the
/// adapter restricts it. Any failure refuses the run: an agent whose built-in tools could not
/// be switched off is not started.
async fn write_catalog(
    spec: &TaskModeSpec,
    dir: &Path,
    folder: &mut RunFolder,
) -> Result<Option<PathBuf>> {
    let a = adapter(spec.kind);
    let Some(args) = a.task_catalog_args() else {
        return Ok(None);
    };
    let refused = || {
        AgentError::Spawn(format!(
            "{} did not list its models, so Nostavio could not switch its own tools off and did not start it; update it, or choose another agent for this",
            spec.kind.display_name()
        ))
    };
    let home = crate::sidecar_path(dir, "home");
    std::fs::create_dir_all(&home)?;
    folder.beside.push(home.clone());
    let launcher = spec.launcher.clone();
    let secrets = spec.secrets.clone();
    let env = a.task_catalog_env(&home);
    let cwd = home.clone();
    let printed = tokio::task::spawn_blocking(move || {
        crate::chat::detect::probe_in(
            &launcher,
            args,
            &crate::chat::detect::ProbeRun {
                timeout: CATALOG_TIMEOUT,
                secrets: &secrets,
                extra_env: &env,
                cwd: &cwd,
                max_bytes: CATALOG_MAX_BYTES,
            },
        )
    })
    .await
    .map_err(|_| refused())?;
    let _ = std::fs::remove_dir_all(&home);
    let raw = match printed {
        Ok((out, Some(0))) => out,
        _ => return Err(refused()),
    };
    let model = spec
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty());
    let catalog = a.restrict_catalog(&raw, model).ok_or_else(refused)?;
    let f = crate::sidecar_path(dir, "models.json");
    std::fs::write(&f, catalog)?;
    folder.beside.push(f.clone());
    Ok(Some(f))
}

/// The chat parser, keeping every line it is given.
struct Tap {
    inner: Box<dyn crate::chat::LineParser>,
    lines: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl crate::chat::LineParser for Tap {
    fn parse(&mut self, line: &str) -> Result<Vec<ChatEvent>> {
        if let Ok(mut l) = self.lines.lock() {
            l.push(line.to_string());
        }
        self.inner.parse(line)
    }
}

/// Text that reads as the agent not being signed in (plain words only).
pub fn reads_as_signed_out(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    [
        "not logged in",
        "not signed in",
        "please log in",
        "please sign in",
        "login required",
        "log in again",
        "sign in again",
        "codex login",
        "401 unauthorized",
        "status 401",
        "unauthorized",
        "authentication required",
        "refresh token",
        "token has expired",
        "token expired",
    ]
    .iter()
    .any(|w| t.contains(w))
}

/// Run one task on an agent CLI (not Claude Code) to its end. Must be called inside a tokio
/// runtime. `cancel` resolving stops the run (its process tree is killed).
pub async fn run_task_mode<C>(spec: TaskModeSpec, cancel: C) -> Result<TaskOutcome>
where
    C: Future<Output = ()> + Send,
{
    let a = adapter(spec.kind);
    if a.task_mode() != TaskMode::Stdin {
        return Err(AgentError::Spawn(format!(
            "{} runs tasks through its own runner",
            spec.kind.display_name()
        )));
    }
    if !spec.launcher.is_safe() {
        return Err(AgentError::Spawn(format!(
            "{} cannot be started without a shell here; reinstall it, then refresh the agents",
            spec.kind.display_name()
        )));
    }
    if spec.task.uses_tools() && (spec.mcp.is_none() || !a.takes_run_mcp()) {
        return Err(AgentError::Spawn(format!(
            "{} cannot be given Nostavio's form tools for one run",
            spec.kind.display_name()
        )));
    }
    std::fs::create_dir_all(&spec.runs_dir)?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let dir = spec.runs_dir.join(&id);
    std::fs::create_dir_all(&dir)?;
    let mut folder = RunFolder {
        dir: dir.clone(),
        beside: Vec::new(),
    };
    let schema_file = if spec.output_schema && a.takes_output_schema() {
        let f = crate::sidecar_path(&dir, "schema.json");
        std::fs::write(&f, output_schema(spec.task).to_string())?;
        folder.beside.push(f.clone());
        Some(f)
    } else {
        None
    };
    let catalog_file = write_catalog(&spec, &dir, &mut folder).await?;
    let (mcp_url, token) = match (&spec.mcp, spec.task.uses_tools()) {
        (Some(m), true) => {
            let token = m
                .bearer_token()
                .ok_or_else(|| AgentError::Mcp("the tool server has no token".into()))?;
            (Some(m.url.clone()), Some(token))
        }
        _ => (None, None),
    };
    let args = task_argv(
        spec.kind,
        &spec.launcher,
        &dir,
        spec.model.as_deref(),
        schema_file.as_deref(),
        catalog_file.as_deref(),
        mcp_url.as_deref(),
    )
    .ok_or_else(|| {
        AgentError::Spawn(
            "that model cannot be passed to the agent; choose another model in Settings".into(),
        )
    })?;
    let mut env = child_env(std::env::vars_os(), &spec.secrets);
    let mut extra: Vec<(OsString, OsString)> = a.task_env(&dir);
    if let Some(t) = &token {
        extra.push((TASK_MCP_TOKEN_ENV.into(), t.into()));
    }
    for (k, v) in extra {
        env.retain(|(name, _)| {
            !name
                .to_string_lossy()
                .eq_ignore_ascii_case(&k.to_string_lossy())
        });
        env.push((k, v));
    }
    let tapped = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let parser = a.parser_in(&dir.to_string_lossy(), PermPreset::Ask);
    let parser: Box<dyn crate::chat::LineParser> = if spec.keep_stream {
        Box::new(Tap {
            inner: parser,
            lines: tapped.clone(),
        })
    } else {
        parser
    };
    let mut run = start_launch(Launch {
        program: spec.launcher.program.clone(),
        args: args.clone(),
        cwd: dir.clone(),
        stdin: Some(spec.prompt.clone()),
        env,
        parser,
        limits: TurnLimits {
            idle: Some(spec.timeout),
            total: Some(spec.timeout),
        },
    })?;
    tracing::info!(task = spec.task.name(), agent = %spec.kind, "task run started");

    let mut c = Collector::default();
    let mut exit: Option<TurnExit> = None;
    tokio::pin!(cancel);
    let mut cancelled = false;
    loop {
        tokio::select! {
            o = run.output.next() => match o {
                Some(TurnOutput::Event(e)) => c.apply(e),
                Some(TurnOutput::Exit(x)) => {
                    exit = Some(x);
                    break;
                }
                None => break,
            },
            () = &mut cancel, if !cancelled => {
                cancelled = true;
                run.stop();
            }
        }
    }
    drop(folder);
    let exit = exit.unwrap_or_default();
    let end = c.end(spec.kind, &exit, a.ends_at_exit(), cancelled);
    tracing::info!(
        task = spec.task.name(),
        agent = %spec.kind,
        end = ?std::mem::discriminant(&end),
        "task run ended"
    );
    Ok(TaskOutcome {
        kind: spec.kind,
        text: c.final_text(),
        usage: c.usage,
        cost_usd: c.cost,
        session_id: c.session,
        end,
        tools: c.tools,
        args,
        stream: tapped
            .lock()
            .map(|mut l| std::mem::take(&mut *l))
            .unwrap_or_default(),
    })
}

/// Events into the final text, usage and tool steps.
#[derive(Default)]
struct Collector {
    session: Option<String>,
    /// Text of the message being written (deltas).
    current: String,
    /// The last whole message.
    last: String,
    /// OpenCode's text parts by id, in order.
    parts: Vec<(String, String)>,
    usage: StepUsage,
    cost: Option<f64>,
    result: Option<(bool, String)>,
    api_error: Option<String>,
    tools: Vec<SeenTool>,
}

impl Collector {
    fn close_message(&mut self) {
        if !self.current.trim().is_empty() {
            self.last = std::mem::take(&mut self.current);
        } else {
            self.current.clear();
        }
    }

    fn apply(&mut self, e: ChatEvent) {
        match e {
            ChatEvent::Init { session_id, .. } => {
                if !session_id.is_empty() {
                    self.session = Some(session_id);
                }
            }
            ChatEvent::MessageStart | ChatEvent::TextStart => self.close_message(),
            ChatEvent::TextDelta { text } => self.current.push_str(&text),
            ChatEvent::AssistantText { text } => {
                self.current.clear();
                self.last = text;
            }
            ChatEvent::TextPart { id, text } => {
                match self.parts.iter_mut().find(|(i, _)| *i == id) {
                    Some((_, t)) => t.push_str(&text),
                    None => self.parts.push((id, text)),
                }
            }
            ChatEvent::ToolStart { tool, summary, .. } => {
                self.close_message();
                self.tools.push(SeenTool {
                    tool,
                    summary,
                    status: None,
                });
            }
            ChatEvent::ToolUse { name, .. } => {
                self.close_message();
                self.tools.push(SeenTool {
                    tool: name,
                    summary: String::new(),
                    status: None,
                });
            }
            ChatEvent::ToolEnd { status, .. } => {
                if let Some(t) = self.tools.iter_mut().rev().find(|t| t.status.is_none()) {
                    t.status = Some(status);
                }
            }
            ChatEvent::Usage { usage, cost_usd } => {
                self.usage = add(self.usage, usage);
                if let Some(c) = cost_usd {
                    self.cost = Some(self.cost.unwrap_or(0.0) + c);
                }
            }
            ChatEvent::Result {
                usage,
                cost_usd,
                is_error,
                text,
                session_id,
                ..
            } => {
                self.close_message();
                if usage != StepUsage::default() {
                    self.usage = add(self.usage, usage);
                }
                if cost_usd.is_some() {
                    self.cost = cost_usd;
                }
                if !session_id.is_empty() && self.session.is_none() {
                    self.session = Some(session_id);
                }
                self.result = Some((is_error, text));
            }
            ChatEvent::ApiError { message } => self.api_error = Some(message),
            ChatEvent::ToolResult { .. }
            | ChatEvent::ToolProgress { .. }
            | ChatEvent::BlockStop => {}
        }
    }

    fn final_text(&self) -> String {
        if let Some((_, t)) = self.parts.last() {
            return t.trim().to_string();
        }
        if !self.current.trim().is_empty() {
            return self.current.trim().to_string();
        }
        self.last.trim().to_string()
    }

    fn end(&self, kind: AgentKind, exit: &TurnExit, at_exit: bool, cancelled: bool) -> TaskEnd {
        if cancelled || exit.stopped {
            return TaskEnd::Cancelled;
        }
        if exit.timed_out {
            return TaskEnd::TimedOut;
        }
        let failed = |message: String| {
            if reads_as_signed_out(&message) || reads_as_signed_out(&exit.last_message) {
                TaskEnd::SignedOut { message }
            } else {
                TaskEnd::Failed { message }
            }
        };
        match &self.result {
            Some((false, _)) => TaskEnd::Finished,
            Some((true, text)) => failed(if text.trim().is_empty() {
                format!("{} reported that the task failed.", kind.display_name())
            } else {
                text.clone()
            }),
            None if at_exit && exit.code == Some(0) && self.api_error.is_none() => {
                TaskEnd::Finished
            }
            None => {
                let message = self
                    .api_error
                    .clone()
                    .filter(|m| !m.trim().is_empty())
                    .unwrap_or_else(|| exit.last_message.clone());
                if reads_as_signed_out(&message) {
                    TaskEnd::SignedOut { message }
                } else if self.api_error.is_some() {
                    TaskEnd::Failed { message }
                } else {
                    TaskEnd::Crashed {
                        code: exit.code,
                        message,
                    }
                }
            }
        }
    }
}

fn add(a: StepUsage, b: StepUsage) -> StepUsage {
    StepUsage {
        input: a.input.saturating_add(b.input),
        output: a.output.saturating_add(b.output),
        cache_read: a.cache_read.saturating_add(b.cache_read),
        cache_write: a.cache_write.saturating_add(b.cache_write),
        turns: a.turns.saturating_add(b.turns),
    }
}

// ---------------------------------------------------------------- structured answers

/// The JSON object an agent's final text holds, whatever the agent: the whole text when it is
/// one object; else the last fenced block (```json or ```) that is one; else the largest
/// balanced `{...}` in the text that parses as an object. `None` when there is none. Never
/// a repair: anything that is not valid JSON is not an answer.
pub fn extract_json(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    if let Some(v) = fenced_blocks(t).into_iter().rev().find_map(|b| {
        match serde_json::from_str::<Value>(b.trim()) {
            Ok(v @ Value::Object(_)) => Some(v),
            _ => None,
        }
    }) {
        return Some(v);
    }
    let mut best: Option<(usize, Map<String, Value>)> = None;
    for (start, end) in balanced_objects(t) {
        let len = end - start;
        if best.as_ref().is_some_and(|(l, _)| *l >= len) {
            continue;
        }
        if let Ok(Value::Object(m)) = serde_json::from_str::<Value>(&t[start..end]) {
            best = Some((len, m));
        }
    }
    best.map(|(_, m)| Value::Object(m))
}

/// The contents of every ``` fenced block, in order (the info string after the opening fence
/// is skipped).
fn fenced_blocks(t: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = t;
    while let Some(open) = rest.find("```") {
        let after = &rest[open + 3..];
        let body_start = after.find('\n').map(|i| i + 1).unwrap_or(after.len());
        let body = &after[body_start..];
        match body.find("```") {
            Some(close) => {
                out.push(&body[..close]);
                rest = &body[close + 3..];
            }
            None => break,
        }
    }
    out
}

/// Byte ranges of every balanced `{...}` (strings and escapes respected), outermost and inner.
fn balanced_objects(t: &str) -> Vec<(usize, usize)> {
    let bytes = t.as_bytes();
    let mut out = Vec::new();
    for (start, _) in t.match_indices('{') {
        let mut depth = 0usize;
        let mut in_str = false;
        let mut esc = false;
        for (i, &b) in bytes.iter().enumerate().skip(start) {
            if in_str {
                if esc {
                    esc = false;
                } else if b == b'\\' {
                    esc = true;
                } else if b == b'"' {
                    in_str = false;
                }
                continue;
            }
            match b {
                b'"' => in_str = true,
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        out.push((start, i + 1));
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// What a retry's prompt adds after the task's prompt: the rejection, in one block, then the
/// same instruction as the first time.
pub fn retry_prompt(prompt: &str, rejection: &str) -> String {
    let why: String = rejection
        .replace(['\r', '\n'], " ")
        .chars()
        .take(600)
        .collect();
    format!(
        "{prompt}\nYOUR PREVIOUS REPLY WAS REJECTED BY NOSTAVIO'S CHECKS: {why}\nReply again with only one JSON object that matches the output schema and follows every rule above.\n"
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use serde_json::json;

    #[test]
    fn steps_carry_the_agent_except_claude_codes() {
        assert_eq!(usage_step(Task::GapFill, AgentKind::Claude), "gapFill");
        assert_eq!(usage_step(Task::GapFill, AgentKind::Codex), "gapFill.codex");
        assert_eq!(
            usage_step(Task::FillUnknownFields, AgentKind::Gemini),
            "fill.gemini"
        );
        for task in Task::ALL {
            for k in AgentKind::ALL {
                assert_eq!(step_agent(&usage_step(task, k)), (task.name(), k));
            }
        }
        assert_eq!(step_agent("chat.codex"), ("chat", AgentKind::Codex));
        assert_eq!(step_agent("tailor"), ("tailor", AgentKind::Claude));
        assert_eq!(step_agent("x.unknown"), ("x.unknown", AgentKind::Claude));
    }

    #[test]
    fn json_is_found_bare_fenced_or_inside_prose() {
        assert_eq!(extract_json(r#" {"a":1} "#), Some(json!({"a":1})));
        let fenced = "Here you go:\n```json\n{\"bullets\": []}\n```\nDone.";
        assert_eq!(extract_json(fenced), Some(json!({"bullets": []})));
        let plain_fence = "```\n{\"x\": \"y\"}\n```";
        assert_eq!(extract_json(plain_fence), Some(json!({"x": "y"})));
        // Two fences: the last that parses wins.
        let two = "```json\n{\"a\":1}\n```\nfixed:\n```json\n{\"a\":2}\n```";
        assert_eq!(extract_json(two), Some(json!({"a": 2})));
        // Prose around an object; braces inside strings do not confuse it; the largest wins.
        let prose =
            r#"I think {"small":1} but the answer is {"hook":"a } brace {","n":{"k":2}} ok"#;
        assert_eq!(
            extract_json(prose),
            Some(json!({"hook": "a } brace {", "n": {"k": 2}}))
        );
        for none in [
            "",
            "no json here",
            "[1,2,3]",
            "{not json}",
            "```json\n[1]\n```",
        ] {
            assert_eq!(extract_json(none), None, "{none:?}");
        }
    }

    #[test]
    fn the_output_schema_help_requires_everything_and_drops_limits() {
        let s = output_schema(Task::FillUnknownFields);
        let text = s.to_string();
        assert!(!text.contains("maxLength") && !text.contains("maxItems"));
        let req: Vec<&str> = s["required"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(req.contains(&"notes"), "{req:?}");
        assert_eq!(s["additionalProperties"], false);
        // The host's own schema is unchanged.
        assert!(
            Task::FillUnknownFields
                .schema()
                .to_string()
                .contains("maxLength")
        );
    }

    #[test]
    fn signed_out_words() {
        assert!(reads_as_signed_out(
            "error: Not logged in. Run `codex login` (fictional)"
        ));
        assert!(reads_as_signed_out("unexpected status 401 Unauthorized"));
        assert!(!reads_as_signed_out("The fake model is unavailable"));
    }

    #[test]
    fn a_retry_adds_the_rejection_once_on_one_line() {
        let p = retry_prompt(
            "PREFIX\n<nostavio-data>\n{}\n</nostavio-data>\n",
            "bad\nthing",
        );
        assert!(p.starts_with("PREFIX\n"));
        assert!(p.contains("REJECTED BY NOSTAVIO'S CHECKS: bad thing\n"));
        assert_eq!(p.matches("REJECTED").count(), 1);
    }
}
