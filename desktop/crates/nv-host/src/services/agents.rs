//! Round 5 addendum (`nostavio-chat-permissions.md` §9.2, §9.4, §9.5): the agent CLIs on this
//! PC, for the chat picker. `agents.list` (any client), `agents.refresh`; event
//! `agents.updated` (ephemeral: re-read with `agents.list`).
//!
//! - Claude Code comes from the existing probe (`services::system`: found, version, signed in);
//!   its models are its aliases plus the last one chosen in a chat.
//! - Codex CLI, OpenCode and Gemini CLI come from `nv_agent::chat::detect` (PATH and each
//!   tool's install folder, an npm shim resolved to its real program, `--version` within three
//!   seconds, the documented sign-in check, the model list). Only detected agents are listed.
//! - Cached; refreshed on `agents.refresh` and on the status timer, one refresh at a time, on a
//!   blocking thread. Probing runs only in a host that discovers the real Claude Code too
//!   (never in tests, never in the demo: the demo lists `nv_core::demo::agents()`).
//! - How each detected agent is started ([`Launcher`]) stays in the host; clients see
//!   [`AgentInfo`] only.
//!
//! Owner: round 5 addendum (chat backend).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use nv_agent::chat::Launcher;
use nv_agent::chat::detect::{DetectEnv, Detected, detect_all};
use nv_core::{AgentInfo, AgentKind, ModelChoice, SignedIn};
use nv_proto::{Event, ProtoError};

use crate::ctx::HostCtx;
use crate::run::util::publish;

/// Claude Code's model aliases the picker offers (after `Default`, the user's own setting).
pub const CLAUDE_MODELS: &[(&str, &str)] =
    &[("sonnet", "Sonnet"), ("opus", "Opus"), ("haiku", "Haiku")];

#[derive(Debug, Clone)]
struct Entry {
    info: AgentInfo,
    /// `None` in the demo (listed, never started).
    launcher: Option<Launcher>,
}

#[derive(Default)]
pub struct AgentsService {
    /// Codex CLI, OpenCode, Gemini CLI as last detected (Claude Code is computed live).
    found: RwLock<Vec<Entry>>,
    /// The demo's Claude Code entry (the system probe is fixed there too).
    demo_claude: RwLock<Option<AgentInfo>>,
    /// Detection may run programs on this PC (the real host only).
    probing: AtomicBool,
    refreshing: AtomicBool,
    last_published: Mutex<Option<Vec<AgentInfo>>>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// The sandbox without its fake agents: nothing is listed, not even Claude Code's stand-in.
    none: AtomicBool,
    /// Round 6, sandbox only (`--sandbox-fill-agent`, debug builds): the REAL agent that fills
    /// the form fields the rules cannot place; every other use and every chat keep the
    /// sandbox's stand-ins.
    sandbox_fill: RwLock<Option<Entry>>,
    /// Every fill run that agent made in this sandbox (its whole stream), for the end-to-end
    /// test's checks.
    fill_runs: Mutex<Vec<FillTranscript>>,
    /// `--sandbox-agent` (debug builds): the sandbox's real agent runs EVERY task, not only the
    /// form task (`sandbox_fill` holds it when it is not Claude Code).
    sandbox_every_task: AtomicBool,
    /// `--sandbox-agent`: every agent call of this sandbox is written down ([`AgentCall`]).
    recording: AtomicBool,
    calls: Mutex<Vec<AgentCall>>,
    /// When the first recorded call started.
    first_call: Mutex<Option<std::time::Instant>>,
}

/// Sandbox only (`--sandbox-agent`, debug builds): one call to an agent, as the host made it, in
/// order. The token numbers are the ones the CLI reported for that call (`usage`, the same value
/// the usage ledger records); `raw_usage` keeps the CLI's own usage objects where the host reads
/// its stream line by line (Codex: each `turn.completed.usage`). Kept in memory only, for the
/// cost measurement (`tests/application_cost.rs`).
#[derive(Debug, Clone)]
pub struct AgentCall {
    /// 1, 2, ... in the order the calls started.
    pub seq: u32,
    pub task: nv_agent::Task,
    pub agent: AgentKind,
    /// The model the call asked for (`--model` / `-m`; empty: the agent's own default).
    pub model_asked: String,
    /// The model the agent said it ran (Claude Code's `system/init`; empty when not reported).
    pub model_reported: String,
    /// Milliseconds after the first recorded call started.
    pub started_ms: u64,
    pub wall_ms: u64,
    pub usage: nv_core::StepUsage,
    pub cost_usd: Option<f64>,
    /// `running` until it ends; then `finished`, `error`, `timedOut`, `cancelled`...
    pub end: String,
    /// The second run of a use after its first answer was rejected (`task_mode::retry_prompt`).
    pub retry: bool,
    /// How the host judged the answer: `passed`, `rejected: <why>`, `noResult`; empty when the
    /// call site does not judge one (or the call did not finish).
    pub verdict: String,
    /// The CLI's own usage objects for the call, as printed (Codex: `turn.completed.usage`).
    pub raw_usage: Vec<serde_json::Value>,
    /// The form task: the field labels handed to the agent, and the wizard step (if any).
    pub fields: Vec<String>,
    pub wizard_step: String,
    /// The argument list as run (never the prompt or a token).
    pub args: Vec<String>,
}

impl Default for AgentCall {
    fn default() -> Self {
        AgentCall {
            seq: 0,
            task: nv_agent::Task::FillUnknownFields,
            agent: AgentKind::default(),
            model_asked: String::new(),
            model_reported: String::new(),
            started_ms: 0,
            wall_ms: 0,
            usage: nv_core::StepUsage::default(),
            cost_usd: None,
            end: String::new(),
            retry: false,
            verdict: String::new(),
            raw_usage: Vec::new(),
            fields: Vec::new(),
            wizard_step: String::new(),
            args: Vec::new(),
        }
    }
}

/// The JSON between a task prompt's data fences.
fn data_block(prompt: &str) -> Option<serde_json::Value> {
    let open = nv_agent::tasks::DATA_OPEN;
    let start = prompt.find(open)? + open.len();
    let end = prompt[start..].find(nv_agent::tasks::DATA_CLOSE)? + start;
    serde_json::from_str(prompt[start..end].trim()).ok()
}

/// The use a task counts under (`AI USE`), for the call record.
pub fn use_of_task(task: nv_agent::Task) -> nv_core::AiUseKind {
    use nv_agent::Task as T;
    use nv_core::AiUseKind as U;
    match task {
        T::ImportResume => U::ImportFallback,
        T::GapFill => U::GapFill,
        T::SummariseRepo | T::DraftBullets => U::DraftBullets,
        T::CoverHook => U::CoverPolish,
        T::NarrativeAnswer => U::WrittenAnswers,
        T::RebuildTemplate => U::TemplateRebuild,
        T::FillUnknownFields => U::UnknownFields,
    }
}

/// Round 6, sandbox only: one fill run of the real agent, as it happened.
#[derive(Debug, Clone, Default)]
pub struct FillTranscript {
    /// The argument list (no prompt, no token).
    pub args: Vec<String>,
    /// Every line the agent printed on stdout.
    pub stream: Vec<String>,
    pub usage: nv_core::StepUsage,
    /// How it ended (`Finished`, `TimedOut`...).
    pub end: String,
    /// Its final message.
    pub text: String,
}

impl AgentsService {
    /// The real host: detection may run each agent's `--version` and status checks.
    pub fn enable_probing(&self) {
        self.probing.store(true, Ordering::SeqCst);
    }

    /// Tests: these agents are detected (never probes).
    pub fn fix(&self, detected: Vec<Detected>) {
        let entries = detected
            .into_iter()
            .map(|d| Entry {
                info: d.info,
                launcher: Some(d.launcher),
            })
            .collect();
        if let Ok(mut f) = self.found.write() {
            *f = entries;
        }
        self.probing.store(false, Ordering::SeqCst);
    }

    /// No agent is listed on this host (the sandbox when its fake CLIs are missing).
    pub fn list_none(&self) {
        self.none.store(true, Ordering::SeqCst);
        if let Ok(mut f) = self.found.write() {
            f.clear();
        }
        self.probing.store(false, Ordering::SeqCst);
    }

    /// Round 6, sandbox only (`--sandbox-fill-agent`): `detected` (the real agent on this PC)
    /// runs the form-filling use, and only that: it is listed in place of the sandbox's fake of
    /// the same kind, with form filling `ready` for this sandbox (that is the option's point:
    /// the end-to-end proof before a confinement pass offers it anywhere else), while chats and
    /// every text use keep the fake ([`AgentsService::launcher`] is unchanged).
    pub fn set_sandbox_fill(&self, detected: Detected) {
        if let Ok(mut f) = self.sandbox_fill.write() {
            *f = Some(Entry {
                info: detected.info,
                launcher: Some(detected.launcher),
            });
        }
    }

    /// Sandbox only (`--sandbox-agent`, debug builds): `detected` (the real agent on this PC, or
    /// the test's fake) runs EVERY task, through the same task mode as outside the sandbox. It
    /// is listed in place of the sandbox's fake of the same kind, with form filling `ready` for
    /// this sandbox as with [`AgentsService::set_sandbox_fill`]; chats keep the fake.
    pub fn set_sandbox_agent(&self, detected: Detected) {
        self.set_sandbox_fill(detected);
        self.sandbox_every_task.store(true, Ordering::SeqCst);
    }

    /// The program a task run of `task` on `kind` starts: the sandbox's real agent (for the form
    /// task, or for every task with `--sandbox-agent`) when one is set, else `None` (the caller
    /// uses [`AgentsService::launcher`]).
    pub fn sandbox_fill_launcher(&self, kind: AgentKind, task: nv_agent::Task) -> Option<Launcher> {
        if task != nv_agent::Task::FillUnknownFields
            && !self.sandbox_every_task.load(Ordering::SeqCst)
        {
            return None;
        }
        self.sandbox_fill
            .read()
            .ok()?
            .as_ref()
            .filter(|e| e.info.kind == kind)
            .and_then(|e| e.launcher.clone())
    }

    /// Sandbox only: keep one fill run of the real agent.
    pub fn record_sandbox_fill(&self, t: FillTranscript) {
        if let Ok(mut r) = self.fill_runs.lock() {
            r.push(t);
        }
    }

    /// Sandbox only: every fill run of the real agent so far, oldest first.
    pub fn sandbox_fill_runs(&self) -> Vec<FillTranscript> {
        self.fill_runs.lock().map(|r| r.clone()).unwrap_or_default()
    }

    /// Sandbox only (`--sandbox-agent`): write down every agent call from now on.
    pub fn record_calls(&self) {
        self.recording.store(true, Ordering::SeqCst);
    }

    /// A call starts: its record (`end: running`), or `None` when nothing is recorded. The
    /// prompt is read for the retry marker and, for the form task, the field labels and the
    /// wizard step; it is not kept.
    pub fn call_started(
        &self,
        task: nv_agent::Task,
        agent: AgentKind,
        model_asked: &str,
        prompt: &str,
    ) -> Option<u32> {
        if !self.recording.load(Ordering::SeqCst) {
            return None;
        }
        let now = std::time::Instant::now();
        let first = self
            .first_call
            .lock()
            .map(|mut f| *f.get_or_insert(now))
            .unwrap_or(now);
        let (mut fields, mut wizard_step) = (Vec::new(), String::new());
        if task == nv_agent::Task::FillUnknownFields
            && let Some(input) = data_block(prompt)
        {
            fields = input["fields"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            wizard_step = match &input["step"] {
                serde_json::Value::Null => String::new(),
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
        }
        let mut calls = self.calls.lock().ok()?;
        let seq = u32::try_from(calls.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        calls.push(AgentCall {
            seq,
            task,
            agent,
            model_asked: model_asked.to_string(),
            started_ms: u64::try_from(now.duration_since(first).as_millis()).unwrap_or(u64::MAX),
            end: "running".into(),
            retry: prompt.contains("REJECTED BY NOSTAVIO'S CHECKS"),
            fields,
            wizard_step,
            ..AgentCall::default()
        });
        Some(seq)
    }

    /// A recorded call ended: `f` fills in what it reported (its wall time is set here).
    pub fn call_ended(&self, seq: Option<u32>, f: impl FnOnce(&mut AgentCall)) {
        let Some(seq) = seq else { return };
        let first = self.first_call.lock().ok().and_then(|f| *f);
        if let Ok(mut calls) = self.calls.lock()
            && let Some(c) = calls.iter_mut().find(|c| c.seq == seq)
        {
            if let Some(first) = first {
                let end_ms = u64::try_from(first.elapsed().as_millis()).unwrap_or(u64::MAX);
                c.wall_ms = end_ms.saturating_sub(c.started_ms);
            }
            f(c);
        }
    }

    /// The call site judged the answer of the latest ended call of `task` that has no verdict
    /// yet (one application runs at a time in the measurement).
    pub fn call_verdict(&self, task: nv_agent::Task, verdict: &str) {
        if !self.recording.load(Ordering::SeqCst) {
            return;
        }
        if let Ok(mut calls) = self.calls.lock()
            && let Some(c) = calls
                .iter_mut()
                .rev()
                .find(|c| c.task == task && c.verdict.is_empty() && c.end != "running")
        {
            c.verdict = verdict.chars().take(300).collect();
        }
    }

    /// Sandbox only: every recorded call so far, in the order they started.
    pub fn sandbox_calls(&self) -> Vec<AgentCall> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// The demo PC: every agent listed (fictional versions), none started.
    pub fn fix_demo(&self) {
        let mut all = nv_core::demo::agents();
        let claude = all
            .iter()
            .position(|a| a.kind == AgentKind::Claude)
            .map(|i| all.remove(i));
        if let Ok(mut c) = self.demo_claude.write() {
            *c = claude;
        }
        if let Ok(mut f) = self.found.write() {
            *f = all
                .into_iter()
                .map(|info| Entry {
                    info,
                    launcher: None,
                })
                .collect();
        }
        self.probing.store(false, Ordering::SeqCst);
    }

    /// Start the timer (first refresh now, then with the status probes). Nothing when probing
    /// is off.
    pub fn start(&self, ctx: &Arc<HostCtx>) {
        if !self.probing.load(Ordering::SeqCst) {
            return;
        }
        let every = ctx
            .services
            .system
            .tuning()
            .status_refresh
            .max(Duration::from_secs(30));
        let c = ctx.clone();
        let task = tokio::spawn(async move {
            loop {
                c.services.agents.refresh_now(&c).await;
                tokio::time::sleep(every).await;
            }
        });
        if let Ok(mut t) = self.tasks.lock() {
            t.push(task);
        }
    }

    pub fn stop(&self) {
        if let Ok(mut t) = self.tasks.lock() {
            for h in t.drain(..) {
                h.abort();
            }
        }
    }

    /// Claude Code's entry: from the system probe (or the demo), or because chats run a test
    /// double (`ChatService::use_cli`).
    fn claude(&self, ctx: &HostCtx) -> Option<AgentInfo> {
        if let Some(d) = self.demo_claude.read().ok().and_then(|c| c.clone()) {
            return Some(d);
        }
        let status = ctx.services.system.claude_status();
        let stand_in = ctx.services.chat.has_cli_override();
        if !status.found && !stand_in {
            return None;
        }
        let kind = AgentKind::Claude;
        let mut models = vec![ModelChoice {
            id: String::new(),
            label: "Default".into(),
        }];
        models.extend(CLAUDE_MODELS.iter().map(|(id, label)| ModelChoice {
            id: (*id).into(),
            label: (*label).into(),
        }));
        let last = ctx
            .store()
            .ok()
            .and_then(|s| s.get_settings().ok())
            .and_then(|s| s.chat.default_models.get(&kind).cloned())
            .unwrap_or_default();
        if !last.trim().is_empty()
            && crate::services::chat::claude_model_ok(&last)
            && !models.iter().any(|m| m.id == last)
        {
            models.push(ModelChoice {
                id: last.clone(),
                label: last,
            });
        }
        Some(AgentInfo {
            kind,
            name: kind.display_name().into(),
            version: status
                .version
                .clone()
                .or_else(|| stand_in.then(|| "test".into())),
            signed_in: match status.signed_in {
                Some(true) => SignedIn::Yes,
                Some(false) => SignedIn::No,
                None => SignedIn::Unknown,
            },
            models,
            default_model: String::new(),
            caps: kind.caps(),
            preset_notes: kind.preset_notes(),
            note: None,
            can_start: true,
            tasks: kind.task_caps(),
            check: None,
        })
    }

    /// Every detected agent, in the picker's order.
    pub fn infos(&self, ctx: &HostCtx) -> Vec<AgentInfo> {
        let fill = self
            .sandbox_fill
            .read()
            .ok()
            .and_then(|f| f.as_ref().map(|e| e.info.clone()));
        let mut out: Vec<AgentInfo> = Vec::new();
        if !self.none.load(Ordering::SeqCst) {
            out.extend(self.claude(ctx));
            if let Ok(f) = self.found.read() {
                out.extend(f.iter().map(|e| e.info.clone()));
            }
        }
        if let Some(f) = &fill {
            out.retain(|a| a.kind != f.kind);
            out.push(f.clone());
        }
        out.sort_by_key(|a| a.kind);
        // Round 6: form filling is offered on an agent whose confinement probes passed on its
        // installed version (Codex CLI).
        if let Ok(store) = ctx.store() {
            crate::services::automation::apply_probe_passes(&store, &mut out);
        }
        // Sandbox only: the real fill agent fills this sandbox's replica forms.
        if let Some(f) = &fill
            && let Some(i) = out.iter_mut().find(|a| a.kind == f.kind)
        {
            i.tasks.form_fill = nv_core::Capability::ready();
        }
        out
    }

    /// Publish `agents.updated` now (a recorded confinement pass changed a capability).
    pub fn publish_now(&self, ctx: &Arc<HostCtx>) {
        let list = self.infos(ctx);
        self.publish_if_changed(ctx, &list, true);
    }

    /// Round 6: a task run found the agent signed out (its own failure said so): the cached
    /// state says so until the next detection, so the next run raises the need first.
    pub fn mark_signed_out(&self, kind: AgentKind) {
        if let Ok(mut f) = self.found.write()
            && let Some(e) = f.iter_mut().find(|e| e.info.kind == kind)
        {
            e.info.signed_in = SignedIn::No;
        }
    }

    /// One detected agent.
    pub fn info(&self, ctx: &HostCtx, kind: AgentKind) -> Option<AgentInfo> {
        self.infos(ctx).into_iter().find(|a| a.kind == kind)
    }

    /// How to start a detected agent (not Claude Code: `ChatService` knows its CLI).
    pub fn launcher(&self, kind: AgentKind) -> Option<Launcher> {
        self.found
            .read()
            .ok()?
            .iter()
            .find(|e| e.info.kind == kind)
            .and_then(|e| e.launcher.clone())
    }

    /// `agents.list`.
    pub async fn list(&self, ctx: &Arc<HostCtx>) -> Result<Vec<AgentInfo>, ProtoError> {
        Ok(self.infos(ctx))
    }

    /// `agents.refresh`: look again now (when this host probes), publish `agents.updated`,
    /// return the list. Claude Code is looked for again too (its own probe, `services::system`,
    /// which otherwise waits for its timer): `Check again` right after an install or a sign-in
    /// must see it. `sys.updated` follows when its state changed.
    pub async fn refresh(&self, ctx: &Arc<HostCtx>) -> Result<Vec<AgentInfo>, ProtoError> {
        if self.probing.load(Ordering::SeqCst) {
            tokio::join!(self.refresh_now(ctx), ctx.services.system.refresh(ctx));
        }
        let list = self.infos(ctx);
        self.publish_if_changed(ctx, &list, true);
        Ok(list)
    }

    /// Detect over `env` now and keep the result (the real host's refresh, and tests with a
    /// temp PATH). One at a time; a refresh already running is not repeated.
    pub async fn detect_with(&self, ctx: &Arc<HostCtx>, env: DetectEnv) -> Vec<AgentInfo> {
        if self.refreshing.swap(true, Ordering::SeqCst) {
            return self.infos(ctx);
        }
        let found = tokio::task::spawn_blocking(move || detect_all(&AgentKind::ALL, &env)).await;
        self.refreshing.store(false, Ordering::SeqCst);
        if let Ok(found) = found
            && let Ok(mut f) = self.found.write()
        {
            *f = found
                .into_iter()
                .map(|d| Entry {
                    info: d.info,
                    launcher: Some(d.launcher),
                })
                .collect();
        }
        let list = self.infos(ctx);
        self.publish_if_changed(ctx, &list, false);
        list
    }

    async fn refresh_now(&self, ctx: &Arc<HostCtx>) {
        let env = DetectEnv::from_process(vec![ctx.token.clone()]);
        self.detect_with(ctx, env).await;
    }

    fn publish_if_changed(&self, ctx: &Arc<HostCtx>, list: &[AgentInfo], always: bool) {
        let changed = self
            .last_published
            .lock()
            .map(|mut last| {
                let changed = last.as_deref() != Some(list);
                *last = Some(list.to_vec());
                changed
            })
            .unwrap_or(true);
        if changed || always {
            publish(ctx, Event::AgentsUpdated(list.to_vec()));
        }
    }
}
