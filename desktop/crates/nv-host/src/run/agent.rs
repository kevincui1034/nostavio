//! Claude Code runs: one task run ([`run_task`]), usage reporting, and the browser task with
//! the host's MCP tools ([`fill_agent`], [`Tools`]).
//!
//! Lockdown is `RunSpec::for_task`'s: text tasks get no tools at all; the fill task gets only
//! the host's MCP tools, bound to one application and its tab. The agent sees one saved answer
//! per lookup; the résumé and the bank never enter its context. Each run gets a fresh, empty
//! folder under `runs/`, deleted when the run ends.

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use nv_agent::task_mode::{
    TaskEnd, TaskModeSpec, extract_json, retry_prompt, run_task_mode, usage_step,
};
use nv_agent::{
    AgentError, AgentEvent, AuthMethod, FillUnknownFieldsInput, FillUnknownFieldsOutput, HostTools,
    McpEndpoint, McpServer, NarrativeAnswerInput, NarrativeAnswerOutput, RunSpec, Task, ToolCall,
    UploadWhich, build_prompt, check_fill, check_narrative_answer, parse_output,
};
use nv_browser::FieldKind;
use nv_core::{
    AgentKind, AiUseKind, AnswerMode, AppEvent, Application, BrowserAgent, Confidence,
    FormQuestion, FormQuestionType, Need, NeedKind, ResumeVersion, RowSource, RowState, StepUsage,
    Target, WorkspaceView,
};
use nv_proto::ClaudeStatus;
use serde_json::Value;
use tokio::sync::watch;

use crate::ctx::HostCtx;
use crate::run::util::{new_id, publish_usage, uuid};

/// What one run reported at its end.
#[derive(Debug, Clone, Default)]
pub struct RunResult {
    pub structured: Option<Value>,
    pub usage: StepUsage,
    pub cost_usd: Option<f64>,
    pub is_error: bool,
    /// Round 6: the agent that ran it (Claude Code unless a use was set to another).
    pub agent: AgentKind,
    /// Round 6: the run's final text (another agent's answer is read from it).
    pub text: String,
}

/// Run one task to its result. The run folder is created empty and removed afterwards.
/// Errors carry no task input or output.
pub async fn run_task(
    ctx: &Arc<HostCtx>,
    task: Task,
    prompt: String,
    model: &str,
    mcp: Option<McpEndpoint>,
    cancel: Option<watch::Receiver<bool>>,
) -> Result<RunResult, String> {
    run_task_with(
        ctx,
        task,
        prompt,
        model,
        mcp,
        cancel,
        BrowserDrive::NostavioTools,
    )
    .await
}

/// [`run_task`] for the browser task, with the agent that drives the page.
pub async fn run_task_with(
    ctx: &Arc<HostCtx>,
    task: Task,
    prompt: String,
    model: &str,
    mcp: Option<McpEndpoint>,
    cancel: Option<watch::Receiver<bool>>,
    drive: BrowserDrive,
) -> Result<RunResult, String> {
    let auth = ctx
        .services
        .system
        .claude_ready()
        .ok_or_else(|| "Claude Code is not available on this PC.".to_string())?;
    let cwd = ctx.data.runs().join(uuid());
    std::fs::create_dir_all(&cwd)
        .map_err(|e| format!("Cannot create the run folder: {}", e.kind()))?;
    let spec = run_spec(task, prompt, model, uuid(), cwd.clone(), mcp, auth, drive);
    let result = collect(ctx, spec, task, cancel).await;
    if let Err(e) = std::fs::remove_dir_all(&cwd) {
        tracing::warn!(
            task = task.name(),
            "cannot remove the run folder: {}",
            e.kind()
        );
    }
    result
}

/// How a run ended, for the sandbox's call record.
fn end_word(r: &Result<RunResult, String>) -> String {
    match r {
        Ok(r) if r.is_error => "error".into(),
        Ok(_) => "finished".into(),
        Err(e) if e.contains("in time") => "timedOut".into(),
        Err(e) if e.contains("was stopped") => "cancelled".into(),
        Err(e) => format!("failed: {e}"),
    }
}

/// The sandbox's call record of the host's judgement of an answer (`--sandbox-agent` only;
/// nothing anywhere else).
pub(crate) fn note_verdict<O>(ctx: &Arc<HostCtx>, task: Task, out: &Result<O, Unusable>) {
    let v = match out {
        Ok(_) => "passed".to_string(),
        Err(Unusable::NoResult) => "noResult".to_string(),
        Err(Unusable::Invalid(why)) => format!("rejected: {why}"),
    };
    ctx.services.agents.call_verdict(task, &v);
}

async fn collect(
    ctx: &Arc<HostCtx>,
    spec: RunSpec,
    task: Task,
    cancel: Option<watch::Receiver<bool>>,
) -> Result<RunResult, String> {
    let agents = &ctx.services.agents;
    let rec = agents.call_started(task, AgentKind::Claude, &spec.model, &spec.prompt);
    let args = if rec.is_some() {
        spec.args()
    } else {
        Vec::new()
    };
    let mut model = String::new();
    let out = collect_run(ctx, spec, task, cancel, &mut model).await;
    agents.call_ended(rec, |c| {
        c.end = end_word(&out);
        c.model_reported = model;
        c.args = args;
        if let Ok(r) = &out {
            c.usage = r.usage;
            c.cost_usd = r.cost_usd;
        }
    });
    out
}

async fn collect_run(
    ctx: &Arc<HostCtx>,
    spec: RunSpec,
    task: Task,
    cancel: Option<watch::Receiver<bool>>,
    init_model: &mut String,
) -> Result<RunResult, String> {
    let mut handle = ctx.deps.agent.run(spec).map_err(|e| match e {
        AgentError::NotFound => "Claude Code is not available on this PC.".to_string(),
        other => format!("Claude Code could not start: {}", kind_of(&other)),
    })?;
    let mut cancel = cancel;
    let deadline = tokio::time::sleep(task.timeout() + Duration::from_secs(5));
    tokio::pin!(deadline);
    let mut result: Option<RunResult> = None;
    loop {
        tokio::select! {
            ev = handle.events.next() => match ev {
                Some(AgentEvent::Result { usage, cost_usd, structured, is_error, text }) => {
                    // The final event; the stream ends when the CLI exits (the runner gives it
                    // a grace period, then ends it).
                    result = Some(RunResult {
                        structured,
                        usage,
                        cost_usd,
                        is_error,
                        agent: AgentKind::Claude,
                        text,
                    });
                }
                Some(AgentEvent::Error { .. }) => {
                    tracing::info!(task = task.name(), "Claude Code reported an error event");
                }
                Some(AgentEvent::Init { model, .. }) => *init_model = model,
                Some(_) => {}
                None => break,
            },
            _ = &mut deadline => {
                handle.cancel();
                return Err("Claude Code did not finish in time.".into());
            }
            changed = async {
                match cancel.as_mut() {
                    Some(c) => { let _ = c.wait_for(|v| *v).await; }
                    None => std::future::pending::<()>().await,
                }
            } => {
                let () = changed;
                handle.cancel();
                return Err("The run was stopped.".into());
            }
        }
    }
    result.ok_or_else(|| "Claude Code ended without a result.".to_string())
}

/// Which agent drives the page in a fill run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserDrive {
    /// The host's own MCP tools over its DevTools channel (the default).
    NostavioTools,
    /// The settings ask for the experimental Claude in Chrome. Round 8 (B2): it is not used for
    /// form runs: its tools act in the user's own Chrome (any tab, any site), where the host's
    /// submit gate, site pin and field checks do not exist, so no allow-list of its actions
    /// could keep a submit, a navigation or another tab's content out of a run. The host's own
    /// tools drive the page (no `--chrome`), and the host's permission tool refuses every
    /// Claude in Chrome tool should one be offered anyway.
    ClaudeInChrome,
    /// The settings ask for Claude in Chrome, but the sign-in cannot use it (it needs a Claude
    /// subscription): the host's own tools drive the page.
    Fallback,
}

/// The decision, from the setting and the Claude Code status (pure).
pub fn browser_drive(setting: BrowserAgent, claude: &ClaudeStatus) -> BrowserDrive {
    match setting {
        BrowserAgent::NostavioTools => BrowserDrive::NostavioTools,
        BrowserAgent::ClaudeInChrome if claude.chrome_capable == Some(true) => {
            BrowserDrive::ClaudeInChrome
        }
        BrowserAgent::ClaudeInChrome => BrowserDrive::Fallback,
    }
}

impl BrowserDrive {
    /// One line for the application log and `sys.status` (`ChromeStatus::browser_agent_note`).
    pub fn note(self) -> Option<&'static str> {
        match self {
            BrowserDrive::NostavioTools => None,
            BrowserDrive::ClaudeInChrome => Some(
                "Claude in Chrome is not used for forms: it would act in your own Chrome, where Nostavio's submit gate, site check and field checks do not exist. Nostavio's own tools fill the form.",
            ),
            BrowserDrive::Fallback => Some(
                "Claude in Chrome needs a Claude subscription sign-in; Nostavio's own tools fill the form instead.",
            ),
        }
    }
}

/// The run's spec: the task's lockdown and the sign-in method. Round 8 (B2): never Chrome,
/// whatever `drive` says (see [`BrowserDrive::ClaudeInChrome`]); `drive` only picks the note.
#[allow(clippy::too_many_arguments)]
pub fn run_spec(
    task: Task,
    prompt: String,
    model: &str,
    session_id: String,
    cwd: std::path::PathBuf,
    mcp: Option<McpEndpoint>,
    auth: AuthMethod,
    drive: BrowserDrive,
) -> RunSpec {
    let _ = drive;
    RunSpec::for_task(task, prompt, model, session_id, cwd, mcp).with_auth_method(auth)
}

/// The current decision for `sys.status` (`None` when the host's own tools are asked for).
pub fn browser_agent_note(ctx: &Arc<HostCtx>) -> Option<String> {
    let setting = ctx.store().ok()?.get_settings().ok()?.browser_agent;
    let claude = ctx.services.system.claude_status();
    browser_drive(setting, &claude).note().map(str::to_string)
}

fn kind_of(e: &AgentError) -> &'static str {
    match e {
        AgentError::NotFound => "not found",
        AgentError::Spawn(_) => "spawn failed",
        AgentError::Parse(_) => "unreadable output",
        AgentError::Exit { .. } => "it exited early",
        AgentError::Schema(_) => "output did not fit",
        AgentError::Cancelled => "cancelled",
        AgentError::Mcp(_) => "tool server",
        AgentError::Repo(_) => "repository",
        AgentError::Io(_) => "file error",
    }
}

/// Record a run's usage in the ledger, publish `usage.updated`, and return the event that
/// reports it to the application (`UsageReported`). `application_id: None` for bank work.
/// The step carries the agent ([`nv_agent::task_mode::usage_step`]: the task's own name on
/// Claude Code, `<task>.<agent>` on another).
pub fn usage_event(
    ctx: &Arc<HostCtx>,
    application_id: Option<&str>,
    task: Task,
    r: &RunResult,
) -> AppEvent {
    record_usage(ctx, application_id, task, r);
    AppEvent::UsageReported {
        step: usage_step(task, r.agent),
        usage: r.usage,
        cost_usd: r.cost_usd,
    }
}

/// Ledger row plus `usage.updated`.
pub fn record_usage(ctx: &Arc<HostCtx>, application_id: Option<&str>, task: Task, r: &RunResult) {
    let step = usage_step(task, r.agent);
    if let Ok(store) = ctx.store()
        && let Err(e) = store.record_usage(application_id, &step, ctx.now(), r.usage, r.cost_usd)
    {
        tracing::warn!(task = task.name(), "recording usage: {e}");
    }
    publish_usage(ctx);
}

// ---------------------------------------------------------------- round 6: any agent

/// Round 6: one task run on `agent`. Claude Code: [`run_task_with`], unchanged. Any other: its
/// task mode ([`nv_agent::task_mode::run_task_mode`]) in an empty folder under `runs/`, the
/// prompt on stdin, the model from `AutomationSettings::models` by the size of `claude_model`,
/// the task's deadline. The answer comes back as text (`RunResult::text`); a run that did not
/// finish is `is_error`. Errors are one sentence (a signed-out agent's is the need's sentence).
#[allow(clippy::too_many_arguments)]
pub async fn run_on(
    ctx: &Arc<HostCtx>,
    agent: AgentKind,
    use_: AiUseKind,
    task: Task,
    prompt: String,
    claude_model: &str,
    mcp: Option<McpEndpoint>,
    cancel: Option<watch::Receiver<bool>>,
) -> Result<RunResult, String> {
    if agent == AgentKind::Claude {
        return run_task(ctx, task, prompt, claude_model, mcp, cancel).await;
    }
    use crate::services::automation as auto;
    // Round 6, sandbox only (`--sandbox-fill-agent`: the real agent for the form task;
    // `--sandbox-agent`: for every task).
    let sandbox_fill = ctx.services.agents.sandbox_fill_launcher(agent, task);
    let keep_stream = sandbox_fill.is_some();
    let Some(launcher) = sandbox_fill.or_else(|| ctx.services.agents.launcher(agent)) else {
        return Err(auto::missing_sentence(agent, use_));
    };
    let settings = ctx
        .store()
        .ok()
        .and_then(|s| s.get_settings().ok())
        .unwrap_or_default();
    let model = auto::model_for(&settings, agent, claude_model);
    let rec = ctx.services.agents.call_started(
        task,
        agent,
        model.as_deref().unwrap_or_default(),
        &prompt,
    );
    let spec = TaskModeSpec {
        kind: agent,
        launcher,
        task,
        prompt,
        model,
        mcp,
        output_schema: true,
        timeout: task.timeout(),
        runs_dir: ctx.data.runs(),
        secrets: vec![ctx.token.clone()],
        keep_stream,
    };
    let mut cancel = cancel;
    let stop = async move {
        match cancel.as_mut() {
            Some(c) => {
                let _ = c.wait_for(|v| *v).await;
            }
            None => std::future::pending::<()>().await,
        }
    };
    let out = run_task_mode(spec, stop).await.map_err(|e| match e {
        AgentError::NotFound => auto::missing_sentence(agent, use_),
        other => format!(
            "{} could not start: {}",
            agent.short_name(),
            kind_of(&other)
        ),
    });
    ctx.services.agents.call_ended(rec, |c| match &out {
        Ok(o) => {
            c.end = match &o.end {
                TaskEnd::Finished => "finished".into(),
                TaskEnd::Failed { .. } => "failed".into(),
                TaskEnd::SignedOut { .. } => "signedOut".into(),
                TaskEnd::TimedOut => "timedOut".into(),
                TaskEnd::Cancelled => "cancelled".into(),
                TaskEnd::Crashed { code, .. } => format!("crashed ({code:?})"),
            };
            c.usage = o.usage;
            c.cost_usd = o.cost_usd;
            c.args = o.args.clone();
            c.raw_usage = raw_usage(agent, &o.stream);
        }
        Err(e) => c.end = format!("failed: {e}"),
    });
    let out = out?;
    if keep_stream && task == Task::FillUnknownFields {
        ctx.services
            .agents
            .record_sandbox_fill(crate::services::agents::FillTranscript {
                args: out.args.clone(),
                stream: out.stream.clone(),
                usage: out.usage,
                end: format!("{:?}", out.end),
                text: out.text.clone(),
            });
    }
    let name = agent.short_name();
    let result = RunResult {
        structured: None,
        usage: out.usage,
        cost_usd: out.cost_usd,
        is_error: !out.finished(),
        agent,
        text: out.text.clone(),
    };
    match out.end {
        TaskEnd::Finished | TaskEnd::Failed { .. } | TaskEnd::Crashed { .. } => {
            if !out.finished() {
                tracing::info!(task = task.name(), agent = %agent, "the task run did not finish");
            }
            Ok(result)
        }
        TaskEnd::SignedOut { .. } => {
            ctx.services.agents.mark_signed_out(agent);
            Err(auto::signed_out_sentence(agent, use_))
        }
        TaskEnd::TimedOut => Err(format!("{name} did not finish in time.")),
        TaskEnd::Cancelled => Err("The run was stopped.".into()),
    }
}

/// The CLI's own usage objects in a kept stream, as printed: Codex `turn.completed.usage`,
/// OpenCode `step_finish.part.tokens`, Gemini `result.stats`.
fn raw_usage(agent: AgentKind, stream: &[String]) -> Vec<Value> {
    stream
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter_map(|v| {
            let (kind, field) = match agent {
                AgentKind::Codex => ("turn.completed", &v["usage"]),
                AgentKind::Opencode => ("step_finish", &v["part"]["tokens"]),
                AgentKind::Gemini => ("result", &v["stats"]),
                AgentKind::Claude => ("result", &v["usage"]),
            };
            (v["type"] == kind && !field.is_null()).then(|| field.clone())
        })
        .collect()
}

/// Why a run's answer was not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unusable {
    /// The run gave no answer at all (an error result, no structured output).
    NoResult,
    /// The answer failed the task's checks; the message says which (the call site's own words).
    Invalid(String),
}

/// A task run's validated answer and every run it took (one, or two after a retry), for usage.
#[derive(Debug)]
pub struct Checked<O> {
    pub runs: Vec<RunResult>,
    pub out: Result<O, Unusable>,
}

/// Round 6, the one host-side function that turns an agent's answer into the task's validated
/// structure, whatever the agent. `check` is the call site's own validation (the schema through
/// `parse_output`, then the task's honesty checks), returning its own message on failure.
///
/// * Claude Code: its `--json-schema` output, checked once, exactly as before round 6 (the CLI
///   enforces the schema itself; no second run).
/// * Any other agent: the JSON object in its final text ([`extract_json`]); on a failed check
///   (or no object) ONE more run with the rejection appended to the prompt
///   ([`nv_agent::task_mode::retry_prompt`]); still failing, the use's rule-only path (the call
///   site), and the log says why.
#[allow(clippy::too_many_arguments)]
pub async fn run_checked<O, F>(
    ctx: &Arc<HostCtx>,
    agent: AgentKind,
    use_: AiUseKind,
    task: Task,
    prompt: String,
    claude_model: &str,
    mcp: Option<McpEndpoint>,
    cancel: Option<watch::Receiver<bool>>,
    check: F,
) -> Result<Checked<O>, String>
where
    F: Fn(&Value) -> Result<O, String>,
{
    if agent == AgentKind::Claude {
        let r = run_on(ctx, agent, use_, task, prompt, claude_model, mcp, cancel).await?;
        let out = match r.structured.as_ref().filter(|_| !r.is_error) {
            None => Err(Unusable::NoResult),
            Some(v) => check(v).map_err(Unusable::Invalid),
        };
        note_verdict(ctx, task, &out);
        return Ok(Checked { runs: vec![r], out });
    }
    let judge = |r: &RunResult| -> Result<O, Unusable> {
        if r.is_error {
            return Err(Unusable::NoResult);
        }
        let v = extract_json(&r.text)
            .ok_or_else(|| Unusable::Invalid("the reply held no JSON object".to_string()))?;
        check(&v).map_err(Unusable::Invalid)
    };
    let first = run_on(
        ctx,
        agent,
        use_,
        task,
        prompt.clone(),
        claude_model,
        mcp.clone(),
        cancel.clone(),
    )
    .await?;
    let out = judge(&first);
    note_verdict(ctx, task, &out);
    let mut runs = vec![first];
    let out = match out {
        Err(Unusable::Invalid(why)) => {
            tracing::info!(task = task.name(), agent = %agent, "the answer failed its checks; asking once more");
            match run_on(
                ctx,
                agent,
                use_,
                task,
                retry_prompt(&prompt, &why),
                claude_model,
                mcp,
                cancel,
            )
            .await
            {
                Ok(second) => {
                    let out = judge(&second);
                    note_verdict(ctx, task, &out);
                    runs.push(second);
                    out
                }
                Err(e) => {
                    tracing::info!(task = task.name(), agent = %agent, "the retry did not run: {e}");
                    Err(Unusable::Invalid(why))
                }
            }
        }
        other => other,
    };
    if let Err(e) = &out {
        tracing::info!(
            task = task.name(),
            agent = %agent,
            "the answer was not used ({}); the rules' path takes over",
            match e {
                Unusable::NoResult => "no result".to_string(),
                Unusable::Invalid(m) => m.chars().take(200).collect(),
            }
        );
    }
    Ok(Checked { runs, out })
}

/// A field label from the form, normalised for comparison.
fn same_label(a: &str, b: &str) -> bool {
    let n = |s: &str| {
        s.trim()
            .trim_end_matches(['*', ':', '?'])
            .trim()
            .to_lowercase()
    };
    n(a) == n(b)
}

/// `RunFillAgent`: the agent places the fields code could not, through the host's tools.
/// Round 7: only fields whose label code could not read, or that code could not set (the
/// narrowed task: each field's ref and, where code holds it, its value; `run::fill` keeps them,
/// `RunLoop::agent_target`). When no agent can run, the gate holds it, or the agent fails,
/// each field becomes a need to fill it in the takeover view (`run::fill::takeover_need`).
pub async fn fill_agent(
    ctx: &Arc<HostCtx>,
    app: &Application,
    fields: Vec<String>,
) -> Vec<AppEvent> {
    let rl = &ctx.services.runloop;
    // Round 6: the use's agent (Claude Code, when nothing else is chosen, only when ready).
    if !crate::services::automation::usable_now(ctx, AiUseKind::UnknownFields) {
        return takeovers(ctx, &fields);
    }
    // Round 5: the one AI gate; held, each field is asked of the user (said in the log).
    if !crate::services::ai_use::decide_in_run(
        ctx,
        &app.id,
        crate::services::ai_use::AiCall::UnknownFields,
        &fields.join(", "),
    )
    .await
    {
        return takeovers(ctx, &fields);
    }
    // A chosen agent that cannot run now raises a need; `Continue without it`: the questions.
    let Some(agent) =
        crate::services::automation::agent_in_run(ctx, &app.id, AiUseKind::UnknownFields).await
    else {
        return takeovers(ctx, &fields);
    };
    let settings = ctx
        .store()
        .ok()
        .and_then(|s| s.get_settings().ok())
        .unwrap_or_default();
    let cancel = rl.cancel_token(&app.id);
    let targets: Vec<nv_agent::tasks::FieldTarget> = fields
        .iter()
        .map(|l| {
            rl.agent_target(&app.id, l)
                .unwrap_or_else(|| nv_agent::tasks::FieldTarget {
                    label: l.clone(),
                    ..Default::default()
                })
        })
        .collect();
    let tools = Arc::new(Tools {
        ctx: ctx.clone(),
        application_id: app.id.clone(),
        cancel: cancel.clone(),
        targets: targets.clone(),
    });
    let server = match McpServer::start(tools, app.id.clone()).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(app = %app.id, "the tool server did not start: {e}");
            return takeovers(ctx, &fields);
        }
    };
    let input = FillUnknownFieldsInput {
        application_id: app.id.clone(),
        fields: fields.clone(),
        portal: app.posting.portal.to_string(),
        // Step and site notes are supplied by the wizard driver (area E).
        step: None,
        notes: vec![],
        targets,
    };
    // Round 7: the narrowed prompt (the targets and this portal's playbook only).
    let prompt = nv_agent::build_fill_prompt(&input);
    rl.log_line(
        ctx,
        &app.id,
        "agent",
        &format!(
            "Asked the agent to set {} field{} code could not place (no readable label, or a widget that did not take the value).",
            fields.len(),
            if fields.len() == 1 { "" } else { "s" }
        ),
    )
    .await;
    let drive = browser_drive(settings.browser_agent, &ctx.services.system.claude_status());
    if agent == AgentKind::Claude
        && let Some(note) = drive.note()
    {
        rl.log_line(ctx, &app.id, "agent", note).await;
    }
    rl.set_agent_active(&app.id, true);
    let run = fill_run(
        ctx,
        agent,
        prompt,
        &settings,
        drive,
        server.endpoint.clone(),
        cancel,
    )
    .await;
    server.stop();
    drop(server);
    rl.set_agent_active(&app.id, false);
    match run {
        Ok((runs, parsed)) => {
            let usage: Vec<AppEvent> = runs
                .iter()
                .map(|r| usage_event(ctx, Some(&app.id), Task::FillUnknownFields, r))
                .collect();
            match parsed {
                Some(out) => {
                    let out = check_fill(&input, out);
                    let answers = out
                        .filled
                        .iter()
                        .map(|f| nv_core::Answer {
                            question: f.label.clone(),
                            answer: f.value.clone(),
                            words: u32::try_from(f.value.split_whitespace().count())
                                .unwrap_or(u32::MAX),
                            confidence: Confidence::Ok,
                            submitted: false,
                            field_ref: Some(f.field_ref.clone()),
                            library_id: None,
                            source: RowSource::None,
                            section: nv_core::FillSection::Questions,
                            rule: None,
                            rule_note: None,
                            options: Vec::new(),
                        })
                        .collect();
                    let left: Vec<String> = fields
                        .iter()
                        .filter(|f| !out.filled.iter().any(|x| same_label(&x.label, f)))
                        .filter(|f| !out.asked.iter().any(|x| same_label(x, f)))
                        .cloned()
                        .collect();
                    if left.is_empty() {
                        let mut ev = vec![AppEvent::AgentFinished { answers }];
                        ev.extend(usage);
                        ev
                    } else {
                        // The agent left required fields: the user fills them in the takeover
                        // view.
                        let mut ev = takeovers(ctx, &left);
                        ev.extend(usage);
                        ev
                    }
                }
                None => {
                    tracing::info!(app = %app.id, "the fill agent returned no usable result");
                    let mut ev = takeovers(ctx, &fields);
                    ev.extend(usage);
                    ev
                }
            }
        }
        Err(e) => {
            tracing::info!(app = %app.id, "the fill agent did not run: {e}");
            takeovers(ctx, &fields)
        }
    }
}

/// Round 7: each field as a need to fill it in the takeover view.
fn takeovers(ctx: &Arc<HostCtx>, labels: &[String]) -> Vec<AppEvent> {
    labels
        .iter()
        .map(|l| crate::run::fill::takeover_need(ctx, l))
        .collect()
}

/// One fill run on `agent` with the host's tool server: its runs (for usage) and the answer if
/// it was usable (`parse_output` passed; `check_fill` is the caller's). Claude Code exactly as
/// before round 6 (`drive`, `--json-schema`, one run); another agent through [`run_checked`]
/// (the host's own tools only, never Chrome's; one retry on an unusable answer).
async fn fill_run(
    ctx: &Arc<HostCtx>,
    agent: AgentKind,
    prompt: String,
    settings: &nv_core::Settings,
    drive: BrowserDrive,
    endpoint: McpEndpoint,
    cancel: watch::Receiver<bool>,
) -> Result<(Vec<RunResult>, Option<FillUnknownFieldsOutput>), String> {
    let parse = |v: &Value| {
        parse_output::<FillUnknownFieldsOutput>(Task::FillUnknownFields, v)
            .map_err(|e| e.to_string())
    };
    if agent == AgentKind::Claude {
        let r = run_task_with(
            ctx,
            Task::FillUnknownFields,
            prompt,
            &settings.small_model,
            Some(endpoint),
            Some(cancel),
            drive,
        )
        .await?;
        let judged = match r.structured.as_ref().filter(|_| !r.is_error) {
            None => Err(Unusable::NoResult),
            Some(v) => parse(v).map_err(Unusable::Invalid),
        };
        note_verdict(ctx, Task::FillUnknownFields, &judged);
        return Ok((vec![r], judged.ok()));
    }
    let checked = run_checked(
        ctx,
        agent,
        AiUseKind::UnknownFields,
        Task::FillUnknownFields,
        prompt,
        &settings.small_model,
        Some(endpoint),
        Some(cancel),
        parse,
    )
    .await?;
    Ok((checked.runs, checked.out.ok()))
}

/// The facts a written answer may use in automatic mode: the user's own cover points, their
/// self-introduction, and what the selected résumé version says (headings, roles, bullets).
/// Nothing else from the bank.
pub fn narrative_facts(ws: &WorkspaceView, version: Option<&ResumeVersion>) -> Vec<String> {
    let plain = |s: &str| s.replace("**", "").trim().to_string();
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    for c in &ws.bank.cover {
        push(plain(&c.skeleton));
    }
    push(plain(&ws.identity.self_intro));
    if let Some(v) = version {
        for e in v.doc.experience.iter().chain(&v.doc.projects) {
            let head = [e.sub.trim(), e.heading.trim(), e.dates.trim()]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(", ");
            push(head);
            for b in &e.bullets {
                push(plain(&b.text));
            }
        }
    }
    out
}

/// Automatic mode: one written (narrative) answer from the user's own material, checked with
/// `check_narrative_answer`. `Ok((answer, usage))` with a non-empty answer (one usage event per
/// run: one on Claude Code, two after another agent's retry), or why not (the caller asks the
/// user instead). Fact questions never come here.
pub async fn narrative_answer(
    ctx: &Arc<HostCtx>,
    app: &Application,
    question: &str,
    ws: &WorkspaceView,
    version: Option<&ResumeVersion>,
    model: &str,
) -> Result<(String, Vec<AppEvent>), String> {
    let input = NarrativeAnswerInput {
        question: question.trim().to_string(),
        company: app.company.clone(),
        facts: narrative_facts(ws, version),
        voice: ws.voice.clone(),
        max_words: None,
    };
    if input.facts.is_empty() {
        return Err("no material to answer from".into());
    }
    let prompt = build_prompt(Task::NarrativeAnswer, &input);
    // Round 6: the use's agent (Claude Code when nothing else is chosen); a blocked choice
    // raises its need, `Continue without it` asks the user the question instead.
    let agent = crate::services::automation::agent_in_run(ctx, &app.id, AiUseKind::WrittenAnswers)
        .await
        .ok_or_else(|| "no agent can write it now".to_string())?;
    let cancel = ctx.services.runloop.cancel_token(&app.id);
    let checked = run_checked(
        ctx,
        agent,
        AiUseKind::WrittenAnswers,
        Task::NarrativeAnswer,
        prompt,
        model,
        None,
        Some(cancel),
        |v| {
            parse_output::<NarrativeAnswerOutput>(Task::NarrativeAnswer, v)
                .map_err(|e| e.to_string())
                .and_then(|o| check_narrative_answer(&input, o).map_err(|e| e.to_string()))
        },
    )
    .await?;
    let usage: Vec<AppEvent> = checked
        .runs
        .iter()
        .map(|r| usage_event(ctx, Some(&app.id), Task::NarrativeAnswer, r))
        .collect();
    match checked.out {
        Ok(o) if !o.answer.trim().is_empty() => Ok((o.answer, usage)),
        Ok(_) => Err("the material was not enough".into()),
        Err(Unusable::NoResult) => Err("no result".into()),
        Err(Unusable::Invalid(e)) => Err(e),
    }
}

/// What one wizard step's agent run did.
#[derive(Debug, Default)]
pub struct StepAgent {
    /// What it placed (`check_fill`ed).
    pub answers: Vec<nv_core::Answer>,
    /// Labels it neither placed nor asked about: the user is asked.
    pub left: Vec<String>,
    /// Its usage (`UsageReported`), to report after the step's outcome.
    pub usage: Vec<AppEvent>,
}

/// Round 3 (§5.3): the agent for one wizard step, only for the fields `decide` could not place
/// (`AskAgent`). Its input carries the step kind and at most 12 accepted notes for this portal and
/// company site, inside the data fence (`build_fill_prompt`, one byte-stable prefix per portal).
/// Its proposed notes are stored `Proposed`. Its `click` presses only toggles and a repeater's add
/// and delete controls (`Tools::control_role`). No step allowance is armed while it runs.
pub async fn wizard_fill_agent(
    ctx: &Arc<HostCtx>,
    app: &Application,
    targets: Vec<nv_agent::tasks::FieldTarget>,
    step: nv_core::wizard::StepKind,
    tenant: &str,
) -> StepAgent {
    let fields: Vec<String> = targets.iter().map(|t| t.label.clone()).collect();
    let rl = &ctx.services.runloop;
    if fields.is_empty() {
        return StepAgent::default();
    }
    if !crate::services::automation::usable_now(ctx, AiUseKind::UnknownFields) {
        return StepAgent {
            left: fields,
            ..StepAgent::default()
        };
    }
    // Round 5: the one AI gate; held, each field is asked of the user (said in the log).
    if !crate::services::ai_use::decide_in_run(
        ctx,
        &app.id,
        crate::services::ai_use::AiCall::UnknownFields,
        &fields.join(", "),
    )
    .await
    {
        return StepAgent {
            left: fields,
            ..StepAgent::default()
        };
    }
    let Some(agent) =
        crate::services::automation::agent_in_run(ctx, &app.id, AiUseKind::UnknownFields).await
    else {
        return StepAgent {
            left: fields,
            ..StepAgent::default()
        };
    };
    let settings = ctx
        .store()
        .ok()
        .and_then(|s| s.get_settings().ok())
        .unwrap_or_default();
    let cancel = rl.cancel_token(&app.id);
    let tools = Arc::new(Tools {
        ctx: ctx.clone(),
        application_id: app.id.clone(),
        cancel: cancel.clone(),
        targets: targets.clone(),
    });
    let server = match McpServer::start(tools, app.id.clone()).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(app = %app.id, "the tool server did not start: {e}");
            return StepAgent {
                left: fields,
                ..StepAgent::default()
            };
        }
    };
    let input = FillUnknownFieldsInput {
        application_id: app.id.clone(),
        fields: fields.clone(),
        portal: app.posting.portal.to_string(),
        step: Some(step),
        notes: crate::services::portal_notes::replay(ctx, app.posting.portal, tenant),
        // Round 7: the narrowed task (each field's ref; `build_fill_prompt` names only these).
        targets,
    };
    let prompt = nv_agent::build_fill_prompt(&input);
    let drive = browser_drive(settings.browser_agent, &ctx.services.system.claude_status());
    rl.set_agent_active(&app.id, true);
    let run = fill_run(
        ctx,
        agent,
        prompt,
        &settings,
        drive,
        server.endpoint.clone(),
        cancel,
    )
    .await;
    server.stop();
    drop(server);
    rl.set_agent_active(&app.id, false);
    let (runs, parsed) = match run {
        Ok(r) => r,
        Err(e) => {
            tracing::info!(app = %app.id, "the step's agent did not run: {e}");
            return StepAgent {
                left: fields,
                ..StepAgent::default()
            };
        }
    };
    let usage: Vec<AppEvent> = runs
        .iter()
        .map(|r| usage_event(ctx, Some(&app.id), Task::FillUnknownFields, r))
        .collect();
    let Some(out) = parsed else {
        tracing::info!(app = %app.id, "the step's agent returned no usable result");
        return StepAgent {
            left: fields,
            usage,
            ..StepAgent::default()
        };
    };
    let out = check_fill(&input, out);
    crate::services::portal_notes::propose(ctx, app.posting.portal, tenant, &app.id, &out.notes);
    let answers = out
        .filled
        .iter()
        .map(|f| nv_core::Answer {
            question: f.label.clone(),
            answer: f.value.clone(),
            words: u32::try_from(f.value.split_whitespace().count()).unwrap_or(u32::MAX),
            confidence: Confidence::Ok,
            submitted: false,
            field_ref: Some(f.field_ref.clone()),
            library_id: None,
            source: RowSource::None,
            section: nv_core::FillSection::Questions,
            rule: None,
            rule_note: None,
            options: Vec::new(),
        })
        .collect();
    let left = fields
        .iter()
        .filter(|f| !out.filled.iter().any(|x| same_label(&x.label, f)))
        .filter(|f| !out.asked.iter().any(|x| same_label(x, f)))
        .cloned()
        .collect();
    StepAgent {
        answers,
        left,
        usage,
    }
}

/// Each label as a `Question` need with the form's own options.
pub async fn questions_for(
    ctx: &Arc<HostCtx>,
    app: &Application,
    labels: &[String],
) -> Vec<AppEvent> {
    let outline = match ctx.services.runloop.tab_for(&app.id) {
        Some(tab) => ctx.deps.browser.read_form(&tab).await.ok(),
        None => None,
    };
    labels
        .iter()
        .map(|l| {
            let options = outline
                .as_ref()
                .and_then(|o| o.fields.iter().find(|f| same_label(&f.label, l)))
                .map(|f| f.options.clone())
                .unwrap_or_default();
            AppEvent::NeedRaised {
                need: Need {
                    id: new_id("need"),
                    kind: NeedKind::Question,
                    prompt: l.clone(),
                    field_label: Some(l.clone()),
                    options,
                    created: ctx.now(),
                    version_id: None,
                    required: false,
                    suggestion: None,
                    remember: None,
                },
            }
        })
        .collect()
}

/// The host's tools for one application's run.
pub struct Tools {
    pub ctx: Arc<HostCtx>,
    pub application_id: String,
    pub cancel: watch::Receiver<bool>,
    /// Round 8 (B5): the fields this run was asked to fill. `answer_lookup` answers for these
    /// labels only, whatever label the agent sends.
    pub targets: Vec<nv_agent::tasks::FieldTarget>,
}

/// What `answer_lookup` says for a label that is not one of the run's own fields.
pub const LOOKUP_REFUSED: &str =
    "refused: answer_lookup answers only for the fields this run was asked to fill";

/// Buttons the agent may never click: the host submits.
pub fn is_submit_label(label: &str) -> bool {
    let l = label.to_lowercase();
    [
        "submit", "apply", "send", "finish", "complete", "confirm", "done",
    ]
    .iter()
    .any(|w| l.split(|c: char| !c.is_alphanumeric()).any(|x| x == *w))
}

fn is_password(label: &str, name: &str) -> bool {
    let l = format!("{} {}", label, name).to_lowercase();
    l.contains("password") || l.contains("passcode")
}

impl Tools {
    async fn lookup(&self, asked: &str) -> Result<String, AgentError> {
        // Round 8 (B5): one of the run's own fields (by its label, or by its ref), never any
        // label the agent sends (a page could talk it into asking for anything on file).
        let Some(target) = self.targets.iter().find(|t| {
            same_label(&t.label, asked) || (!t.field_ref.is_empty() && t.field_ref == asked.trim())
        }) else {
            return Err(AgentError::Mcp(LOOKUP_REFUSED.into()));
        };
        let label = target.label.as_str();
        let ctx = &self.ctx;
        let app = ctx
            .services
            .runloop
            .load(ctx, &self.application_id)
            .map_err(|_| AgentError::Mcp("the application is gone".into()))?;
        // An answer the user gave for this application wins.
        if let Some(a) = app
            .answers
            .iter()
            .find(|a| a.source == RowSource::User && same_label(&a.question, label))
        {
            return Ok(a.answer.clone());
        }
        let (ws, target, version, mode) = {
            let store = ctx.store().map_err(|_| AgentError::Mcp("store".into()))?;
            let ws = store
                .workspace_view()
                .map_err(|_| AgentError::Mcp("store".into()))?;
            let target = store
                .target(&app.posting)
                .ok()
                .flatten()
                .unwrap_or_default();
            let version = app
                .version_id
                .as_deref()
                .and_then(|v| store.version(v).ok().flatten());
            let mode = store
                .get_settings()
                .map(|s| s.answers)
                .unwrap_or(AnswerMode::SemiManual);
            (ws, target, version, mode)
        };
        // The field as the page shows it (its kind and options), when it is there.
        let field = match ctx.services.runloop.tab_for(&app.id) {
            Some(tab) => ctx
                .deps
                .browser
                .read_form(&tab)
                .await
                .ok()
                .and_then(|o| o.fields.into_iter().find(|f| same_label(&f.label, label))),
            None => None,
        };
        let q = FormQuestion {
            id: "lookup".into(),
            label: label.to_string(),
            required: true,
            kind: field
                .as_ref()
                .map(|f| crate::run::fill::question_kind(f.kind, !f.options.is_empty()))
                .unwrap_or(FormQuestionType::Text),
            options: field.map(|f| f.options).unwrap_or_default(),
        };
        let one = Target {
            form_questions: vec![q],
            ..target
        };
        let plan = nv_core::build_fill_plan(&ws, &one, version.as_ref(), mode);
        // One row, one answer: never a profile dump.
        let value = plan
            .rows
            .first()
            .filter(|r| r.state == RowState::Ready && r.source != RowSource::None)
            .and_then(|r| r.to_answer())
            .map(|a| a.answer)
            .unwrap_or_default();
        Ok(value)
    }

    async fn ask(
        &self,
        question: String,
        kind: NeedKind,
        options: Vec<String>,
    ) -> Result<String, AgentError> {
        let ctx = &self.ctx;
        let need = Need {
            id: new_id("need"),
            kind,
            prompt: crate::run::confirm::short(question.trim(), 300),
            field_label: (kind == NeedKind::Question || kind == NeedKind::Consent)
                .then(|| question.trim().to_string()),
            options,
            created: ctx.now(),
            version_id: None,
            required: kind == NeedKind::Consent,
            suggestion: None,
            remember: None,
        };
        let rx = ctx
            .services
            .runloop
            .wait_for_answer(&self.application_id, &need.id);
        let applied = ctx
            .services
            .runloop
            .apply_id(
                ctx,
                &self.application_id,
                AppEvent::NeedRaised { need: need.clone() },
            )
            .await;
        match applied {
            Ok((app, None)) if app.needs.iter().any(|n| n.id == need.id) => {}
            _ => {
                ctx.services.runloop.drop_waiter(&need.id);
                return Err(AgentError::Mcp(
                    "the question could not be asked now".into(),
                ));
            }
        }
        let mut cancel = self.cancel.clone();
        tokio::select! {
            v = rx => v.map_err(|_| AgentError::Mcp("the question was withdrawn".into())),
            _ = cancel.wait_for(|v| *v) => Err(AgentError::Cancelled),
        }
    }

    /// The role the pure model gives the control (or field) with this ref on the page the tab
    /// shows now: the step is read (`read_step`) and classified with the portal's profile
    /// (`classify_step`, then `classify_control`). A repeater's add and delete refs are controls
    /// even when the page lists them only on the repeater; a custom dropdown field is a toggle
    /// (it opens a list). Anything else (a native input, a checkbox, an unknown ref) is `None`.
    async fn role_of(&self, field_ref: &str) -> Option<nv_core::wizard::ControlRole> {
        use nv_core::wizard::{
            ControlRole, StepControl, StepFieldKind, classify_control, classify_step,
        };
        let ctx = &self.ctx;
        let app = ctx.services.runloop.load(ctx, &self.application_id).ok()?;
        let tab = ctx.services.runloop.tab_for(&self.application_id)?;
        let o = ctx.deps.browser.read_step(&tab).await.ok()?;
        let p = nv_core::portal::profile(app.posting.portal);
        let kind = classify_step(p, &o);
        if let Some(c) = o.controls.iter().find(|c| c.field_ref == field_ref) {
            return Some(classify_control(p, kind, &o, c));
        }
        let on_repeater = o.repeaters.iter().any(|r| {
            r.add_ref.as_deref() == Some(field_ref) || r.delete_refs.iter().any(|d| d == field_ref)
        });
        if on_repeater {
            let c = StepControl {
                field_ref: field_ref.to_string(),
                label: String::new(),
                enabled: true,
                in_form: true,
            };
            return Some(classify_control(p, kind, &o, &c));
        }
        o.fields
            .iter()
            .find(|f| f.field_ref == field_ref && f.kind == StepFieldKind::Combobox)
            .map(|_| ControlRole::Toggle)
    }

    /// The application's tab, once the user hands it back and (round 8, B3) while it is on the
    /// posting's site: off it, the run waits here with one need until the tab is back.
    async fn tab(&self) -> Result<nv_browser::TabId, AgentError> {
        self.ctx
            .services
            .runloop
            .wait_resumed(&self.application_id, self.cancel.clone())
            .await
            .map_err(|_| AgentError::Cancelled)?;
        let tab = self
            .ctx
            .services
            .runloop
            .tab_for(&self.application_id)
            .ok_or_else(|| AgentError::Mcp("this application has no open tab".into()))?;
        crate::run::site::wait_on_site(&self.ctx, &self.application_id, &tab, self.cancel.clone())
            .await
            .map_err(|_| AgentError::Cancelled)?;
        Ok(tab)
    }
}

fn browser_err(e: nv_browser::BrowserError) -> AgentError {
    AgentError::Mcp(match e {
        nv_browser::BrowserError::NoSuchField(r) => format!("no field with ref {r}"),
        nv_browser::BrowserError::NoSuchTab => "the tab is gone".into(),
        nv_browser::BrowserError::OffSite { host, .. } => format!(
            "the form moved to {host}: nothing was read or typed there; call page_read again"
        ),
        other => other.to_string(),
    })
}

impl HostTools for Tools {
    fn control_role<'a>(
        &'a self,
        application_id: &'a str,
        field_ref: &'a str,
    ) -> BoxFuture<'a, Option<nv_core::wizard::ControlRole>> {
        Box::pin(async move {
            if application_id != self.application_id {
                return None;
            }
            self.role_of(field_ref).await
        })
    }

    fn call<'a>(
        &'a self,
        application_id: &'a str,
        call: ToolCall,
    ) -> BoxFuture<'a, nv_agent::Result<String>> {
        Box::pin(async move {
            if application_id != self.application_id {
                return Err(AgentError::Mcp("wrong application".into()));
            }
            let ctx = &self.ctx;
            let b = &ctx.deps.browser;
            match call {
                ToolCall::AnswerLookup { field_label } => self.lookup(&field_label).await,
                ToolCall::AskUser {
                    question,
                    kind,
                    options,
                } => self.ask(question, kind, options).await,
                ToolCall::Report { stage, text } => {
                    // The agent's own words may carry form values; the log never does.
                    let _ = text;
                    let summary = format!(
                        "The agent reported progress ({}).",
                        stage.label().to_lowercase()
                    );
                    ctx.services
                        .runloop
                        .log_line(ctx, &self.application_id, "agent", &summary)
                        .await;
                    Ok("ok".into())
                }
                ToolCall::PageRead => {
                    let tab = self.tab().await?;
                    b.read_form(&tab)
                        .await
                        .map(|o| o.to_text())
                        .map_err(browser_err)
                }
                ToolCall::FieldSet { field_ref, value } => {
                    let tab = self.tab().await?;
                    let outline = b.read_form(&tab).await.map_err(browser_err)?;
                    let field = outline
                        .fields
                        .iter()
                        .find(|f| f.field_ref == field_ref)
                        .ok_or_else(|| AgentError::Mcp(format!("no field with ref {field_ref}")))?;
                    if is_password(&field.label, &field.name) {
                        return Err(AgentError::Mcp(
                            "refused: Nostavio never types a password; ask the user (signIn)"
                                .into(),
                        ));
                    }
                    if field.kind == FieldKind::Other || field.kind == FieldKind::File {
                        return Err(AgentError::Mcp(
                            "that ref is not a text or choice field".into(),
                        ));
                    }
                    b.set_field(&tab, &field_ref, &value)
                        .await
                        .map_err(browser_err)?;
                    let after = b.read_form(&tab).await.map_err(browser_err)?;
                    Ok(after
                        .fields
                        .into_iter()
                        .find(|f| f.field_ref == field_ref)
                        .map(|f| f.value)
                        .unwrap_or_default())
                }
                ToolCall::FileUpload { field_ref, which } => {
                    let tab = self.tab().await?;
                    let app = ctx
                        .services
                        .runloop
                        .load(ctx, &self.application_id)
                        .map_err(|_| AgentError::Mcp("the application is gone".into()))?;
                    let ws = ctx
                        .store()
                        .ok()
                        .and_then(|s| s.workspace_view().ok())
                        .unwrap_or_default();
                    let path = match which {
                        UploadWhich::Resume => {
                            crate::run::tailor::upload_resume_path(ctx, &app, &ws)
                        }
                        UploadWhich::CoverLetter => {
                            crate::run::tailor::upload_letter_path(ctx, &app, &ws)
                        }
                    };
                    // Round 8 (B1): the agent names which file, never a path; the host's own
                    // file, from this application's own folder only.
                    let file = crate::run::tailor::prepared(ctx, &app, &path).map_err(|_| {
                        AgentError::Mcp("that file is not prepared for this application".into())
                    })?;
                    let name = file.file_name();
                    b.upload(&tab, &field_ref, file)
                        .await
                        .map_err(browser_err)?;
                    Ok(name)
                }
                ToolCall::Click { field_ref } => {
                    let tab = self.tab().await?;
                    // The MCP server forwards a click only for a toggle or a row's add or delete
                    // control (`control_role`); checked again here, on the page as it is now.
                    let role = self.role_of(&field_ref).await;
                    if !role.is_some_and(|r| nv_agent::mcp::CLICKABLE_ROLES.contains(&r)) {
                        ctx.services
                            .runloop
                            .log_line(
                                ctx,
                                &self.application_id,
                                "agent",
                                "Refused a click on a step or submit control.",
                            )
                            .await;
                        return Err(AgentError::Mcp(nv_agent::mcp::CLICK_REFUSED.into()));
                    }
                    let app = ctx
                        .services
                        .runloop
                        .load(ctx, &self.application_id)
                        .map_err(|_| AgentError::Mcp("the application is gone".into()))?;
                    if crate::run::wizard::is_wizard(&app) {
                        b.click(&tab, &field_ref).await.map_err(browser_err)?;
                        return Ok("clicked".into());
                    }
                    let outline = b.read_form(&tab).await.map_err(browser_err)?;
                    let field = outline
                        .fields
                        .iter()
                        .find(|f| f.field_ref == field_ref)
                        .ok_or_else(|| AgentError::Mcp(format!("no field with ref {field_ref}")))?;
                    if field.kind == FieldKind::Other && is_submit_label(&field.label) {
                        ctx.services
                            .runloop
                            .log_line(
                                ctx,
                                &self.application_id,
                                "agent",
                                "Refused a click on a submit button.",
                            )
                            .await;
                        return Err(AgentError::Mcp(
                            "refused: submitting is the host's; call request_submit".into(),
                        ));
                    }
                    b.click(&tab, &field_ref).await.map_err(browser_err)?;
                    Ok("clicked".into())
                }
                ToolCall::RequestSubmit => {
                    ctx.services
                        .runloop
                        .log_line(
                            ctx,
                            &self.application_id,
                            "agent",
                            "The agent reported the form ready.",
                        )
                        .await;
                    Ok("waiting for approval: nothing is sent until the user approves".into())
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude(chrome: Option<bool>) -> ClaudeStatus {
        ClaudeStatus {
            found: true,
            signed_in: Some(true),
            chrome_capable: chrome,
            ..ClaudeStatus::default()
        }
    }

    #[test]
    fn the_browser_agent_decision() {
        use BrowserAgent as B;
        use BrowserDrive as D;
        assert_eq!(
            browser_drive(B::NostavioTools, &claude(Some(true))),
            D::NostavioTools
        );
        assert_eq!(
            browser_drive(B::ClaudeInChrome, &claude(Some(true))),
            D::ClaudeInChrome
        );
        assert_eq!(
            browser_drive(B::ClaudeInChrome, &claude(Some(false))),
            D::Fallback
        );
        assert_eq!(browser_drive(B::ClaudeInChrome, &claude(None)), D::Fallback);
        assert_eq!(D::NostavioTools.note(), None);
        assert!(D::Fallback.note().unwrap().contains("subscription"));
        // The note says plainly what this mode does and does not do.
        let note = D::ClaudeInChrome.note().unwrap();
        assert!(note.contains("not used for forms"), "{note}");
        assert!(!note.contains("still holds"), "{note}");
    }

    #[test]
    fn the_fill_run_arguments_per_drive() {
        let spec = |drive, auth| {
            run_spec(
                Task::FillUnknownFields,
                build_prompt(Task::FillUnknownFields, &serde_json::json!({})),
                "haiku",
                "s".into(),
                std::env::temp_dir().join("nv-run"),
                None,
                auth,
                drive,
            )
            .args()
        };
        // Claude in Chrome is never used for a form run, whatever the setting and the sign-in:
        // it would act in the user's own Chrome, where the submit gate and the site pin do not
        // exist. No `--chrome`, and none of its tools allowed.
        for (drive, auth) in [
            (BrowserDrive::ClaudeInChrome, AuthMethod::Subscription),
            (BrowserDrive::NostavioTools, AuthMethod::Subscription),
            (BrowserDrive::Fallback, AuthMethod::ApiKey),
            (BrowserDrive::ClaudeInChrome, AuthMethod::ApiKey),
        ] {
            let a = spec(drive, auth);
            assert!(a.iter().any(|x| x == "--no-chrome"), "{drive:?}");
            assert!(!a.iter().any(|x| x == "--chrome"), "{drive:?}");
            assert!(
                !a.iter().any(|x| x.contains("claude-in-chrome")),
                "{drive:?}"
            );
            let allowed = a
                .iter()
                .position(|x| x == "--allowedTools")
                .and_then(|i| a.get(i + 1))
                .cloned()
                .unwrap_or_default();
            assert!(allowed.contains("mcp__nostavio__"), "{allowed}");
        }
        // A text task never gets Chrome.
        let text = run_spec(
            Task::NarrativeAnswer,
            String::new(),
            "haiku",
            "s".into(),
            std::env::temp_dir(),
            None,
            AuthMethod::Subscription,
            BrowserDrive::ClaudeInChrome,
        );
        assert!(!text.chrome);
    }

    #[test]
    fn narrative_facts_are_the_users_own_material_only() {
        let ws = nv_core::demo::workspace().view;
        let facts = narrative_facts(&ws, None);
        assert!(!facts.is_empty());
        for c in &ws.bank.cover {
            assert!(facts.contains(&c.skeleton.replace("**", "").trim().to_string()));
        }
        assert!(facts.iter().all(|f| !f.contains("**")));
        // No library answers and no profile facts (salary, authorization) are in it.
        for a in &ws.library {
            assert!(!facts.contains(&a.answer), "{}", a.question);
        }
    }
}
