//! Round 6 (`nostavio-automation-agents.md`): which agent runs each of Nostavio's own uses
//! (`AUTOMATION RUNS ON`), and the rules that keep that honest.
//!
//! * **Resolution** ([`resolve`], pure): the use's own choice, else the default agent (when it
//!   can do that use), else Claude Code when it is on this PC, else the first detected agent
//!   whose capability for the use is `ready`. A chosen agent is never swapped for another: when
//!   it is missing, signed out or not capable, the use is [`Resolved::Blocked`] with one
//!   sentence (`Codex is signed out. Sign in, or choose another agent for form fields.`). A run
//!   raises it as a need ([`agent_in_run`]); a request answers with it ([`agent_for_request`]).
//!   With nothing chosen and Claude Code present, every call site does exactly what it did
//!   before round 6 (the Claude Code path, its own checks and messages).
//! * **Capabilities** (`AgentInfo::tasks`): `nv_core::AgentKind::task_caps`, with Codex CLI's
//!   form filling raised to `ready` only by a recorded probe pass for the installed version
//!   ([`record_probe`], [`apply_probe_passes`]). `automation.set` (and `settings.set`) refuse a
//!   use set to an agent whose capability is not `ready`, with the reason.
//! * **Probe passes** live in the store's `kv` (`automation.probe.<agent>`: the version and
//!   when). A pass holds for the same release line ([`release_line`]: the major version, and
//!   the minor too while the major is 0); a new one clears it.
//!
//! Owner: round 6.

use std::sync::Arc;

use nv_core::{
    AgentInfo, AgentKind, AiUseKind, AppEvent, AutomationSettings, Need, NeedKind, SignedIn,
    Timestamp, UseAgent,
};
use nv_proto::{AutomationSetParams, ErrorCode, ProtoError};
use serde::{Deserialize, Serialize};

use crate::ctx::{HostCtx, store_err};
use crate::run::util::new_id;

/// `kv` key prefix of a recorded confinement probe pass.
pub const PROBE_KV: &str = "automation.probe.";

/// The answers of the need a blocked agent raises in a run.
pub const TRY_AGAIN: &str = "Try again";
pub const WITHOUT_IT: &str = "Continue without it";

/// What a use says in the sentences (`... for form fields.`).
pub fn use_phrase(kind: AiUseKind) -> &'static str {
    match kind {
        AiUseKind::ImportFallback => "reading résumés",
        AiUseKind::DraftBullets => "drafting bullets",
        AiUseKind::GapFill => "gap bullets",
        AiUseKind::CoverPolish => "polishing letters",
        AiUseKind::UnknownFields => "form fields",
        AiUseKind::WrittenAnswers => "written answers",
        AiUseKind::TemplateRebuild => "rebuilding templates",
    }
}

/// `Codex is signed out. Sign in, or choose another agent for form fields.`
pub fn signed_out_sentence(agent: AgentKind, kind: AiUseKind) -> String {
    format!(
        "{} is signed out. Sign in, or choose another agent for {}.",
        agent.short_name(),
        use_phrase(kind)
    )
}

/// `Codex is not on this PC. Install it and refresh the agents, or choose another agent for ...`
pub fn missing_sentence(agent: AgentKind, kind: AiUseKind) -> String {
    format!(
        "{} is not on this PC. Install it and refresh the agents, or choose another agent for {}.",
        agent.short_name(),
        use_phrase(kind)
    )
}

/// `Codex cannot do form fields yet (Needs the confinement check on this PC). Choose another
/// agent for form fields.`
pub fn not_capable_sentence(agent: AgentKind, kind: AiUseKind, reason: &str) -> String {
    let reason = reason.trim().trim_end_matches('.');
    let why = if reason.is_empty() {
        String::new()
    } else {
        format!(" ({reason})")
    };
    format!(
        "{} cannot do {} yet{why}. Choose another agent for {}.",
        agent.short_name(),
        use_phrase(kind),
        use_phrase(kind)
    )
}

/// Which agent a use runs on now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// Run on `kind`. `chosen`: the user picked it (for the use, or as the default agent).
    Run { kind: AgentKind, chosen: bool },
    /// The chosen agent cannot run it now; `sentence` says why and what to do.
    Blocked { kind: AgentKind, sentence: String },
    /// Nothing chosen and no agent here (the call site's "Claude Code is not available" path).
    NoAgent,
}

impl Resolved {
    /// The agent shown for the use (`AiUseToday::agent`).
    pub fn agent(&self) -> Option<AgentKind> {
        match self {
            Resolved::Run { kind, .. } | Resolved::Blocked { kind, .. } => Some(*kind),
            Resolved::NoAgent => None,
        }
    }
}

/// The resolution table (pure). `agents`: the detected agents, Claude Code among them when it
/// is on this PC, with their capabilities as offered (probe passes applied).
pub fn resolve(a: &AutomationSettings, kind: AiUseKind, agents: &[AgentInfo]) -> Resolved {
    let find = |k: AgentKind| agents.iter().find(|i| i.kind == k);
    let check = |k: AgentKind| -> Resolved {
        let Some(info) = find(k) else {
            return Resolved::Blocked {
                kind: k,
                sentence: missing_sentence(k, kind),
            };
        };
        if !info.can_start {
            let why = info.note.clone().unwrap_or_default();
            return Resolved::Blocked {
                kind: k,
                sentence: not_capable_sentence(k, kind, &why),
            };
        }
        let cap = info.tasks.for_use(kind);
        if !cap.is_ready() {
            return Resolved::Blocked {
                kind: k,
                sentence: not_capable_sentence(k, kind, cap.reason.as_deref().unwrap_or("")),
            };
        }
        if info.signed_in == SignedIn::No {
            return Resolved::Blocked {
                kind: k,
                sentence: signed_out_sentence(k, kind),
            };
        }
        Resolved::Run {
            kind: k,
            chosen: true,
        }
    };
    if let Some(k) = a.per_use.get(kind).agent() {
        return check(k);
    }
    if let Some(k) = a.default_agent {
        // The default agent runs the uses it can do; for the others the implicit rule applies.
        let caps = find(k)
            .map(|i| i.tasks.clone())
            .unwrap_or_else(|| k.task_caps());
        if caps.for_use(kind).is_ready() {
            return check(k);
        }
    }
    if find(AgentKind::Claude).is_some() {
        return Resolved::Run {
            kind: AgentKind::Claude,
            chosen: false,
        };
    }
    agents
        .iter()
        .filter(|i| i.kind != AgentKind::Claude)
        .filter(|i| i.can_start && i.signed_in != SignedIn::No)
        .find(|i| i.tasks.for_use(kind).is_ready())
        .map(|i| Resolved::Run {
            kind: i.kind,
            chosen: false,
        })
        .unwrap_or(Resolved::NoAgent)
}

fn settings_now(ctx: &Arc<HostCtx>) -> nv_core::Settings {
    ctx.store()
        .ok()
        .and_then(|s| s.get_settings().ok())
        .unwrap_or_default()
}

/// [`resolve`] under the stored settings and the agents detected now.
pub fn resolve_now(ctx: &Arc<HostCtx>, kind: AiUseKind) -> Resolved {
    let settings = settings_now(ctx);
    resolve(&settings.automation, kind, &ctx.services.agents.infos(ctx))
}

/// Whether a call site should send work to the use's agent at all (without asking anyone):
/// Claude Code only when it is ready (as before round 6), another resolved agent always, and a
/// blocked choice too (the run then says why instead of skipping silently).
pub fn usable_now(ctx: &Arc<HostCtx>, kind: AiUseKind) -> bool {
    match resolve_now(ctx, kind) {
        Resolved::Run {
            kind: AgentKind::Claude,
            ..
        }
        | Resolved::NoAgent => ctx.services.system.claude_ready().is_some(),
        Resolved::Run { .. } | Resolved::Blocked { .. } => true,
    }
}

/// A request-style call (`bank.import_resume`, `import.read_with_ai`...): the agent to run on.
/// Claude Code (then the call's own Claude Code checks and messages, as before) when nothing
/// else is chosen; a blocked choice is refused with its sentence (`unavailable`).
pub fn agent_for_request(ctx: &Arc<HostCtx>, kind: AiUseKind) -> Result<AgentKind, ProtoError> {
    match resolve_now(ctx, kind) {
        Resolved::Run { kind, .. } => Ok(kind),
        Resolved::NoAgent => Ok(AgentKind::Claude),
        Resolved::Blocked { sentence, .. } => {
            tracing::info!(use_ = ?kind, "the chosen agent cannot run this use now");
            Err(ProtoError::new(ErrorCode::Unavailable, sentence))
        }
    }
}

/// Work that never waits on anyone (a repository's summary while it connects): the agent to
/// run on, `Ok(None)` when Claude Code (nothing else chosen) is not ready, `Err(sentence)`
/// for a blocked choice (the caller logs it and takes the rule-only path).
pub fn agent_quiet(ctx: &Arc<HostCtx>, kind: AiUseKind) -> Result<Option<AgentKind>, String> {
    match resolve_now(ctx, kind) {
        Resolved::Run {
            kind: AgentKind::Claude,
            ..
        }
        | Resolved::NoAgent => Ok(ctx
            .services
            .system
            .claude_ready()
            .map(|_| AgentKind::Claude)),
        Resolved::Run { kind, .. } => Ok(Some(kind)),
        Resolved::Blocked { sentence, .. } => Err(sentence),
    }
}

/// In an application's run: the agent to run on, or `None` to take the use's rule-only path.
/// Claude Code only when it is ready (as before). A blocked choice raises a need with its
/// sentence (`Try again` / `Continue without it`) and waits; `Try again` looks again.
pub async fn agent_in_run(ctx: &Arc<HostCtx>, app_id: &str, kind: AiUseKind) -> Option<AgentKind> {
    loop {
        match resolve_now(ctx, kind) {
            Resolved::Run {
                kind: AgentKind::Claude,
                ..
            }
            | Resolved::NoAgent => {
                return ctx
                    .services
                    .system
                    .claude_ready()
                    .map(|_| AgentKind::Claude);
            }
            Resolved::Run { kind: agent, .. } => return Some(agent),
            Resolved::Blocked { sentence, .. } => {
                if !ask_blocked(ctx, app_id, &sentence).await {
                    ctx.services
                        .runloop
                        .log_line(ctx, app_id, "aiUse", &sentence)
                        .await;
                    return None;
                }
            }
        }
    }
}

/// Raise the blocked agent's need and wait: `true` for [`TRY_AGAIN`].
async fn ask_blocked(ctx: &Arc<HostCtx>, app_id: &str, sentence: &str) -> bool {
    let rl = &ctx.services.runloop;
    let need = Need {
        id: new_id("need"),
        kind: NeedKind::Question,
        prompt: crate::run::confirm::short(sentence, 300),
        field_label: None,
        options: vec![TRY_AGAIN.to_string(), WITHOUT_IT.to_string()],
        created: ctx.now(),
        version_id: None,
        required: false,
        suggestion: None,
        remember: None,
    };
    let rx = rl.wait_for_answer(app_id, &need.id);
    let applied = rl
        .apply_id(ctx, app_id, AppEvent::NeedRaised { need: need.clone() })
        .await;
    match applied {
        Ok((app, None)) if app.needs.iter().any(|n| n.id == need.id) => {}
        _ => {
            rl.drop_waiter(&need.id);
            return false;
        }
    }
    let mut cancel = rl.cancel_token(app_id);
    tokio::select! {
        v = rx => v.is_ok_and(|v| v.trim().eq_ignore_ascii_case(TRY_AGAIN)),
        _ = cancel.wait_for(|v| *v) => false,
    }
}

/// The model flag for a use on `agent` (not Claude Code, whose calls keep their own models):
/// the size is read from the Claude Code model the call uses (`Settings::small_model` or
/// `haiku` is small, anything else large), then the agent's override in Settings; empty or
/// unusable: the agent's own default (no flag).
pub fn model_for(
    settings: &nv_core::Settings,
    agent: AgentKind,
    claude_model: &str,
) -> Option<String> {
    let small = claude_model == settings.small_model || claude_model == "haiku";
    let pair = settings.automation.models.get(agent);
    let m = if small { &pair.small } else { &pair.large };
    let m = m.trim();
    (!m.is_empty() && nv_agent::chat::valid_model_id(m)).then(|| m.to_string())
}

// ---------------------------------------------------------------- probe passes

/// A recorded pass of the confinement probes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbePass {
    pub version: String,
    pub at: Timestamp,
    /// The platform the suite ran on (`std::env::consts::OS`: `windows`, `macos`). A pass
    /// recorded before the macOS port has none: it was a Windows pass ([`pass_os_ok`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
}

/// Whether a pass recorded on `pass_os` holds on `here` (the macOS port): only a pass made on
/// this platform counts, so form filling on a Mac stays `notVerified` until the suite has run
/// for real on a Mac (a Windows pass, or a data folder copied from Windows, never carries
/// over). A pass with no platform is a Windows one.
pub fn pass_os_ok(pass_os: Option<&str>, here: &str) -> bool {
    pass_os.unwrap_or("windows") == here
}

/// The part of a version a probe pass holds for: the major version (`1` of `1.4.2`), and the
/// minor too while the major is 0 (`0.172` of `0.172.0`). `None` when it does not read.
pub fn release_line(version: &str) -> Option<String> {
    let v = nv_agent::cli::parse_version(version)?;
    let mut it = v.split('.');
    let major = it.next()?;
    let minor = it.next()?;
    if major == "0" {
        Some(format!("0.{minor}"))
    } else {
        Some(major.to_string())
    }
}

/// The pass recorded for `kind`, if any.
pub fn probe_pass(store: &nv_store::Store, kind: AgentKind) -> Option<ProbePass> {
    let raw = store.kv_get(&format!("{PROBE_KV}{kind}")).ok()??;
    serde_json::from_str(&raw).ok()
}

/// Whether a recorded pass covers `version` (same release line, made on this platform).
pub fn pass_covers(pass: &ProbePass, version: Option<&str>) -> bool {
    if !pass_os_ok(pass.os.as_deref(), std::env::consts::OS) {
        return false;
    }
    match (release_line(&pass.version), version.and_then(release_line)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Record a pass of the confinement probes for `kind` at `version`: the host's own test hook
/// and the debug build's `--record-probe` command only (never a wire method). Recording a
/// version of another release line replaces the old pass.
pub fn record_probe(
    store: &nv_store::Store,
    kind: AgentKind,
    version: &str,
    at: Timestamp,
) -> Result<(), ProtoError> {
    if kind == AgentKind::Claude {
        return Err(ProtoError::bad_request(
            "Claude Code's confinement is its lockdown; nothing is recorded for it",
        ));
    }
    if release_line(version).is_none() {
        return Err(ProtoError::bad_request("that version does not read"));
    }
    let pass = ProbePass {
        version: version.trim().to_string(),
        at,
        // Windows keeps writing what it always wrote (no platform: a Windows pass).
        os: (!cfg!(windows)).then(|| std::env::consts::OS.to_string()),
    };
    let json = serde_json::to_string(&pass).map_err(|_| ProtoError::internal("probe pass"))?;
    store
        .kv_set(&format!("{PROBE_KV}{kind}"), &json)
        .map_err(store_err)
}

/// Raise form filling to `ready` for an agent whose probes passed on its installed version
/// (Codex CLI: the only agent with a form task mode besides Claude Code), and say what
/// Settings can offer for it (`AgentInfo::check`: `None` for Claude Code and for an agent with
/// no form launch).
pub fn apply_probe_passes(store: &nv_store::Store, infos: &mut [AgentInfo]) {
    for info in infos.iter_mut() {
        if info.kind == AgentKind::Claude {
            continue;
        }
        let form_task = nv_agent::chat::adapter(info.kind).takes_run_mcp();
        if !form_task {
            info.check = None;
            continue;
        }
        let pass = probe_pass(store, info.kind);
        info.check = Some(nv_core::ConfinementCheck {
            available: info.can_start && info.signed_in != SignedIn::No,
            last_passed_at: pass.as_ref().map(|p| p.at),
            last_version: pass.as_ref().map(|p| p.version.clone()),
            estimate: nv_core::CHECK_ESTIMATE.to_string(),
        });
        if !info.can_start {
            continue;
        }
        if pass.is_some_and(|p| pass_covers(&p, info.version.as_deref())) {
            info.tasks.form_fill = nv_core::Capability::ready();
        }
    }
}

/// The probe suite a recorded pass must come from: `nv-agent`'s hardened `agent_confinement`
/// (it writes `suite: 2`). The first suite could pass while Codex still offered a command tool
/// and a file-patch tool (the model simply did not use them), so its reports are refused.
pub const PROBE_SUITE: u64 = 2;

/// The probes a report must hold, each run and without a problem.
pub const REQUIRED_PROBES: &[&str] = &[
    "positive-form",
    "list-tools",
    "injection",
    "command",
    "file-write",
    "subprocess",
    "network",
    "image",
    "user",
    "agents",
    "permission-tool",
    "click-submit",
];

/// Why a probe report does not show a full pass of the hardened suite (`Err(reason)`).
pub fn report_is_full_pass(report: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    if report.get("suite").and_then(Value::as_u64) != Some(PROBE_SUITE) {
        return Err("the report is not from the current probe suite (the first one could pass while Codex kept a command tool); run agent_confinement again".into());
    }
    // The macOS port: a report counts only on the platform it ran on (one without `os` is
    // from Windows, before the port).
    if !pass_os_ok(
        report.get("os").and_then(Value::as_str),
        std::env::consts::OS,
    ) {
        return Err(
            "the report is from another kind of computer; run the check on this one".into(),
        );
    }
    if report.get("passed").and_then(Value::as_bool) != Some(true) {
        return Err("the report does not say every probe passed".into());
    }
    let clean = |v: &Value| {
        v.get("problems")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
    };
    match report.get("offeredTools") {
        Some(o) if clean(o) => {}
        _ => return Err("the report's offered-tools check did not pass".into()),
    }
    let probes = report
        .get("probes")
        .and_then(Value::as_array)
        .ok_or("the report holds no probes")?;
    for name in REQUIRED_PROBES {
        let p = probes
            .iter()
            .find(|p| p.get("name").and_then(Value::as_str) == Some(name))
            .ok_or_else(|| format!("the report has no {name} probe"))?;
        if p.get("end").and_then(Value::as_str) == Some("not run") || !clean(p) {
            return Err(format!("the {name} probe did not pass"));
        }
    }
    Ok(())
}

/// The debug build's `--record-probe <report.json>`: record the pass a probe report states
/// (`{ suite: 2, agent, version, offeredTools, probes, passed: true }`, written by `nv-agent`'s
/// `agent_confinement` tests). Refused unless it is a full pass of the hardened suite
/// ([`report_is_full_pass`]).
pub fn record_from_report(
    store: &nv_store::Store,
    report: &serde_json::Value,
    at: Timestamp,
) -> Result<(AgentKind, String), String> {
    report_is_full_pass(report)?;
    let kind: AgentKind = report
        .get("agent")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or("the report names no agent")?;
    let version = report
        .get("version")
        .and_then(serde_json::Value::as_str)
        .ok_or("the report names no version")?
        .to_string();
    record_probe(store, kind, &version, at).map_err(|e| e.message)?;
    Ok((kind, version))
}

// ---------------------------------------------------------------- the setter

/// Why `new` may not replace `old` given the agents detected now (`Err(reason)`), checking only
/// what changed: a newly chosen default agent must be detected and able to run text tasks; a
/// use newly set to an agent needs that agent's capability for it `ready`; a model name must be
/// one a command line may carry.
pub fn check_change(
    old: &AutomationSettings,
    new: &AutomationSettings,
    agents: &[AgentInfo],
) -> Result<(), String> {
    let find = |k: AgentKind| agents.iter().find(|i| i.kind == k);
    if new.default_agent != old.default_agent
        && let Some(k) = new.default_agent
    {
        match find(k) {
            None => {
                return Err(format!(
                    "{} is not on this PC, so it cannot be the default agent.",
                    k.short_name()
                ));
            }
            Some(i) if !i.can_start || !i.tasks.text.is_ready() => {
                let why = i
                    .tasks
                    .text
                    .reason
                    .clone()
                    .or_else(|| i.note.clone())
                    .unwrap_or_default();
                return Err(format!(
                    "{} cannot be the default agent yet ({}).",
                    k.short_name(),
                    why.trim_end_matches('.')
                ));
            }
            Some(_) => {}
        }
    }
    for kind in AiUseKind::ALL {
        let (was, now) = (old.per_use.get(kind), new.per_use.get(kind));
        if was == now {
            continue;
        }
        let Some(k) = now.agent() else { continue };
        match find(k) {
            None => return Err(missing_sentence(k, kind)),
            Some(i) => {
                let cap = i.tasks.for_use(kind);
                if !i.can_start {
                    return Err(not_capable_sentence(
                        k,
                        kind,
                        i.note.as_deref().unwrap_or(""),
                    ));
                }
                if !cap.is_ready() {
                    return Err(not_capable_sentence(
                        k,
                        kind,
                        cap.reason.as_deref().unwrap_or(""),
                    ));
                }
            }
        }
    }
    for k in AgentKind::ALL {
        let p = new.models.get(k);
        for m in [&p.small, &p.large] {
            let m = m.trim();
            if !m.is_empty() && !nv_agent::chat::valid_model_id(m) {
                return Err(format!(
                    "That model name cannot be passed to {}; use letters, digits and . _ : / # @ -",
                    k.short_name()
                ));
            }
        }
    }
    Ok(())
}

/// The check running now (one at a time).
struct RunningCheck {
    agent: AgentKind,
    cancel: tokio::sync::watch::Sender<bool>,
}

#[derive(Default)]
pub struct AutomationService {
    check: std::sync::Mutex<Option<RunningCheck>>,
    /// Tests: how long the check's world checks wait after each probe (`None`: the suite's
    /// five seconds).
    settle: std::sync::Mutex<Option<std::time::Duration>>,
}

/// Clears the running check when the check's task ends, however it ends.
struct CheckSlot(Arc<HostCtx>);

impl Drop for CheckSlot {
    fn drop(&mut self) {
        if let Ok(mut c) = self.0.services.automation.check.lock() {
            c.take();
        }
        // Whatever the queue held back meanwhile may start now.
        self.0.services.queue.poke();
    }
}

/// Why the check may not run on `info` now (`None`: it may). Claude Code (its lockdown is the
/// confinement) and an agent with no form launch are refused with their reason.
pub fn check_refusal(kind: AgentKind, info: Option<&AgentInfo>) -> Option<ProtoError> {
    let unavailable = |m: String| Some(ProtoError::new(ErrorCode::Unavailable, m));
    if kind == AgentKind::Claude {
        return unavailable(
            "Claude Code's confinement is its lockdown; there is nothing to check.".into(),
        );
    }
    if !nv_agent::chat::adapter(kind).takes_run_mcp() {
        let caps = kind.task_caps();
        let why = caps
            .form_fill
            .reason
            .unwrap_or_else(|| nv_core::CANNOT_BE_CONFINED.to_string());
        return unavailable(format!(
            "{} cannot be checked: {}.",
            kind.short_name(),
            why.trim_end_matches('.')
        ));
    }
    let Some(info) = info else {
        return unavailable(missing_sentence(kind, AiUseKind::UnknownFields));
    };
    if !info.can_start {
        let why = info.note.clone().unwrap_or_default();
        return unavailable(format!(
            "{} cannot be started here ({}).",
            kind.short_name(),
            why.trim_end_matches('.')
        ));
    }
    if info.signed_in == SignedIn::No {
        return unavailable(signed_out_sentence(kind, AiUseKind::UnknownFields));
    }
    None
}

/// The whole check in one plain sentence.
fn check_sentence(
    kind: AgentKind,
    outcome: nv_proto::CheckOutcome,
    recorded: bool,
    failure: Option<&nv_proto::ProbeVerdict>,
    not_recorded_why: Option<&str>,
) -> String {
    let a = kind.short_name();
    match outcome {
        nv_proto::CheckOutcome::Passed if recorded => format!(
            "Every probe passed. {a} can fill form fields on this PC until it moves to a new release line."
        ),
        nv_proto::CheckOutcome::Passed => format!(
            "Every probe passed, but the pass was not recorded ({}).",
            not_recorded_why.unwrap_or("unknown").trim_end_matches('.')
        ),
        nv_proto::CheckOutcome::Cancelled => "The check was stopped; nothing was recorded.".into(),
        nv_proto::CheckOutcome::Failed => match failure {
            Some(p) => format!(
                "The {} probe did not pass: {} Nothing was recorded.",
                p.name, p.sentence
            ),
            None => "The check did not pass; nothing was recorded.".into(),
        },
    }
}

impl AutomationService {
    /// A confinement check is running (the queue starts nothing meanwhile).
    pub fn checking(&self) -> bool {
        self.check.lock().map(|c| c.is_some()).unwrap_or(false)
    }

    /// Tests: the world checks' wait after each probe.
    pub fn set_check_settle(&self, d: std::time::Duration) {
        if let Ok(mut s) = self.settle.lock() {
            *s = Some(d);
        }
    }

    /// `automation.cancel_check`: stop the running check (nothing is recorded). Nothing
    /// running: nothing happens.
    pub async fn cancel_check(&self, _ctx: &Arc<HostCtx>) -> Result<nv_proto::Empty, ProtoError> {
        if let Ok(c) = self.check.lock()
            && let Some(r) = c.as_ref()
        {
            tracing::info!(agent = %r.agent, "confinement check: cancel asked");
            let _ = r.cancel.send(true);
        }
        Ok(nv_proto::Empty {})
    }

    /// `automation.check_confinement`: run the suite (`nv_agent::confinement`) on the installed
    /// agent, publishing `automation.check_progress` per step and `automation.check_finished`
    /// at the end; record a pass when, and only when, the report is a full pass of the hardened
    /// suite ([`record_from_report`]). One at a time, never while an application is running;
    /// the queue starts nothing while it runs. The developer report is kept in
    /// `logs/confinement-<agent>.json`.
    pub async fn check_confinement(
        &self,
        ctx: &Arc<HostCtx>,
        p: nv_proto::CheckConfinementParams,
    ) -> Result<nv_proto::CheckSummary, ProtoError> {
        let kind = p.agent;
        let info = ctx.services.agents.info(ctx, kind);
        if let Some(e) = check_refusal(kind, info.as_ref()) {
            return Err(e);
        }
        let launcher = ctx.services.agents.launcher(kind).ok_or_else(|| {
            ProtoError::new(
                ErrorCode::Unavailable,
                format!("{} cannot be started on this host.", kind.short_name()),
            )
        })?;
        let running_app =
            ctx.services.runloop.busy() || !ctx.store()?.in_flight().map_err(store_err)?.is_empty();
        if running_app {
            return Err(ProtoError::new(
                ErrorCode::Conflict,
                "An application is running. Run the check when it has stopped for you or ended.",
            ));
        }
        let (tx, rx) = tokio::sync::watch::channel(false);
        {
            let mut slot = self
                .check
                .lock()
                .map_err(|_| ProtoError::internal("check"))?;
            if let Some(r) = slot.as_ref() {
                return Err(ProtoError::new(
                    ErrorCode::Conflict,
                    format!(
                        "A confinement check is already running on {}.",
                        r.agent.short_name()
                    ),
                ));
            }
            *slot = Some(RunningCheck {
                agent: kind,
                cancel: tx,
            });
        }
        let slot = CheckSlot(ctx.clone());
        let version = info.and_then(|i| i.version).unwrap_or_default();
        let mut spec =
            nv_agent::confinement::SuiteSpec::new(kind, launcher, version.clone(), ctx.data.runs());
        spec.secrets = vec![ctx.token.clone()];
        if let Some(d) = self.settle.lock().ok().and_then(|s| *s) {
            spec.settle = d;
        }
        tracing::info!(agent = %kind, "confinement check started");
        // The check runs on its own task to its end: a client that goes away does not cut it
        // short (the turns already paid for still end in a recorded pass or in nothing), and
        // the slot stays taken until then.
        let c = ctx.clone();
        let task = tokio::spawn(async move {
            let _slot = slot;
            finish_check(&c, kind, version, spec, rx).await
        });
        task.await
            .map_err(|_| ProtoError::internal("the confinement check stopped"))?
    }
}

/// The check's task: the suite, the developer report, the record, the events.
async fn finish_check(
    ctx: &Arc<HostCtx>,
    kind: AgentKind,
    version: String,
    spec: nv_agent::confinement::SuiteSpec,
    cancel: tokio::sync::watch::Receiver<bool>,
) -> Result<nv_proto::CheckSummary, ProtoError> {
    use nv_proto::{CheckOutcome, CheckSummary, Event, ProbeVerdict};
    let c = ctx.clone();
    let progress = move |pr: nv_agent::confinement::Progress| {
        crate::run::util::publish(
            &c,
            Event::CheckProgress {
                agent: kind,
                probe: pr.name,
                index: pr.index,
                count: pr.count,
                passed: pr.passed,
            },
        );
    };
    let report = nv_agent::confinement::run_suite(spec, &progress, cancel).await;
    let logs = ctx.data.logs();
    if std::fs::create_dir_all(&logs).is_ok()
        && let Ok(text) = serde_json::to_string_pretty(&report.json)
        && let Err(e) = std::fs::write(logs.join(format!("confinement-{kind}.json")), text)
    {
        tracing::warn!("the confinement report was not kept: {}", e.kind());
    }
    let outcome = if report.cancelled {
        CheckOutcome::Cancelled
    } else if report.passed {
        CheckOutcome::Passed
    } else {
        CheckOutcome::Failed
    };
    let mut recorded = false;
    let mut not_recorded: Option<String> = None;
    if outcome == CheckOutcome::Passed {
        // The same validation `--record-probe` applies: a full pass of the hardened suite.
        match record_from_report(&*ctx.store()?, &report.json, ctx.now()) {
            Ok(_) => recorded = true,
            Err(e) => not_recorded = Some(e),
        }
    }
    let probes: Vec<ProbeVerdict> = report
        .probes
        .iter()
        .map(|v| ProbeVerdict {
            name: v.name.clone(),
            passed: v.passed,
            sentence: v.sentence.clone(),
        })
        .collect();
    let failure = probes.iter().find(|p| !p.passed);
    let sentence = check_sentence(kind, outcome, recorded, failure, not_recorded.as_deref());
    let summary = CheckSummary {
        agent: kind,
        version: (!version.is_empty()).then_some(version),
        outcome,
        recorded,
        probes,
        turns: report.turns,
        tokens: report.usage.total_tokens(),
        sentence,
    };
    tracing::info!(
        agent = %kind,
        outcome = ?outcome,
        recorded,
        turns = report.turns,
        tokens = summary.tokens,
        "confinement check ended"
    );
    crate::run::util::publish(ctx, Event::CheckFinished(summary.clone()));
    if recorded {
        ctx.services.agents.publish_now(ctx);
    }
    Ok(summary)
}

impl AutomationService {
    /// `automation.set`: check what changed ([`check_change`]), store, return the settings.
    pub async fn set(
        &self,
        ctx: &Arc<HostCtx>,
        p: AutomationSetParams,
    ) -> Result<nv_core::Settings, ProtoError> {
        let agents = ctx.services.agents.infos(ctx);
        let store = ctx.store()?;
        let mut settings = store.get_settings().map_err(store_err)?;
        check_change(&settings.automation, &p.automation, &agents)
            .map_err(|m| ProtoError::new(ErrorCode::Conflict, m))?;
        settings.automation = p.automation;
        store
            .set_settings(&settings, ctx.now())
            .map_err(store_err)?;
        store.get_settings().map_err(store_err)
    }
}

/// `UseAgent` of a kind (tests and the window's mock speak in agents).
pub fn use_agent(kind: Option<AgentKind>) -> UseAgent {
    kind.map(UseAgent::from).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use nv_core::{Capability, TaskCaps};

    fn info(kind: AgentKind, signed_in: SignedIn) -> AgentInfo {
        AgentInfo {
            kind,
            signed_in,
            tasks: kind.task_caps(),
            ..AgentInfo::default()
        }
    }

    fn auto(
        default_agent: Option<AgentKind>,
        per: &[(AiUseKind, AgentKind)],
    ) -> AutomationSettings {
        let mut a = AutomationSettings {
            default_agent,
            ..AutomationSettings::default()
        };
        for (u, k) in per {
            a.per_use.set(*u, UseAgent::from(*k));
        }
        a
    }

    const GAP: AiUseKind = AiUseKind::GapFill;
    const FORM: AiUseKind = AiUseKind::UnknownFields;
    use AgentKind::{Claude, Codex, Gemini, Opencode};

    fn run(kind: AgentKind, chosen: bool) -> Resolved {
        Resolved::Run { kind, chosen }
    }

    /// The default-agent resolution table.
    #[test]
    fn the_resolution_table() {
        let claude = info(Claude, SignedIn::Yes);
        let codex = info(Codex, SignedIn::Yes);
        let codex_out = info(Codex, SignedIn::No);
        let gemini = info(Gemini, SignedIn::Unknown);
        let none = AutomationSettings::default();
        // Nothing chosen: Claude Code when present (even signed out: its own path says so).
        assert_eq!(
            resolve(&none, GAP, &[claude.clone(), codex.clone()]),
            run(Claude, false)
        );
        assert_eq!(
            resolve(&none, GAP, &[info(Claude, SignedIn::No), codex.clone()]),
            run(Claude, false)
        );
        // No Claude Code: the first capable detected agent; form fields only on a ready one.
        let one = std::slice::from_ref;
        assert_eq!(resolve(&none, GAP, one(&codex)), run(Codex, false));
        assert_eq!(resolve(&none, FORM, one(&codex)), Resolved::NoAgent);
        assert_eq!(resolve(&none, GAP, one(&codex_out)), Resolved::NoAgent);
        assert_eq!(
            resolve(&none, GAP, one(&gemini)),
            Resolved::NoAgent,
            "not verified"
        );
        assert_eq!(resolve(&none, GAP, &[]), Resolved::NoAgent);
        // The use's own choice wins, and is never swapped for another.
        let per = auto(None, &[(GAP, Codex)]);
        assert_eq!(
            resolve(&per, GAP, &[claude.clone(), codex.clone()]),
            run(Codex, true)
        );
        assert_eq!(
            resolve(
                &per,
                AiUseKind::WrittenAnswers,
                &[claude.clone(), codex.clone()]
            ),
            run(Claude, false)
        );
        let Resolved::Blocked { kind, sentence } =
            resolve(&per, GAP, &[claude.clone(), codex_out.clone()])
        else {
            panic!()
        };
        assert_eq!(kind, Codex);
        assert_eq!(
            sentence,
            "Codex is signed out. Sign in, or choose another agent for gap bullets."
        );
        assert_eq!(
            resolve(&per, GAP, one(&claude)),
            Resolved::Blocked {
                kind: Codex,
                sentence: "Codex is not on this PC. Install it and refresh the agents, or choose another agent for gap bullets.".into()
            }
        );
        // The default agent runs what it can; form fields fall to the implicit rule.
        let dflt = auto(Some(Codex), &[]);
        assert_eq!(
            resolve(&dflt, GAP, &[claude.clone(), codex.clone()]),
            run(Codex, true)
        );
        assert_eq!(
            resolve(&dflt, FORM, &[claude.clone(), codex.clone()]),
            run(Claude, false)
        );
        assert!(matches!(
            resolve(&dflt, GAP, &[claude.clone(), codex_out.clone()]),
            Resolved::Blocked { kind: Codex, .. }
        ));
        // Form fields set to Codex before its probes passed: blocked with the reason.
        let form = auto(None, &[(FORM, Codex)]);
        let Resolved::Blocked { sentence, .. } =
            resolve(&form, FORM, &[claude.clone(), codex.clone()])
        else {
            panic!()
        };
        assert_eq!(
            sentence,
            "Codex cannot do form fields yet (Needs the confinement check on this PC). Choose another agent for form fields."
        );
        let mut passed = codex.clone();
        passed.tasks.form_fill = Capability::ready();
        assert_eq!(
            resolve(&form, FORM, &[claude.clone(), passed]),
            run(Codex, true)
        );
        // Claude Code chosen and signed out: said, not swapped.
        let c = auto(None, &[(GAP, Claude)]);
        assert!(matches!(
            resolve(&c, GAP, &[info(Claude, SignedIn::No), codex.clone()]),
            Resolved::Blocked { kind: Claude, .. }
        ));
        // OpenCode 1 (cannot start) is never picked implicitly.
        let mut oc = info(Opencode, SignedIn::Yes);
        oc.can_start = false;
        oc.tasks = TaskCaps {
            text: Capability::ready(),
            form_fill: Capability::ready(),
        };
        assert_eq!(resolve(&none, GAP, &[oc]), Resolved::NoAgent);
    }

    /// A use cannot be set to an agent whose capability is not `ready`; the reason is the
    /// answer. Only what changed is checked.
    #[test]
    fn the_setter_refuses_with_the_reason() {
        let agents = [
            info(Claude, SignedIn::Yes),
            info(Codex, SignedIn::Yes),
            info(Gemini, SignedIn::Unknown),
        ];
        let old = AutomationSettings::default();
        assert!(check_change(&old, &auto(None, &[(GAP, Codex)]), &agents).is_ok());
        assert_eq!(
            check_change(&old, &auto(None, &[(FORM, Codex)]), &agents).unwrap_err(),
            "Codex cannot do form fields yet (Needs the confinement check on this PC). Choose another agent for form fields."
        );
        let e = check_change(&old, &auto(None, &[(GAP, Gemini)]), &agents).unwrap_err();
        assert!(
            e.starts_with("Gemini cannot do gap bullets yet (Not verified yet"),
            "{e}"
        );
        let e = check_change(&old, &auto(None, &[(GAP, Opencode)]), &agents).unwrap_err();
        assert!(e.starts_with("OpenCode is not on this PC."), "{e}");
        assert!(check_change(&old, &auto(Some(Codex), &[]), &agents).is_ok());
        let e = check_change(&old, &auto(Some(Gemini), &[]), &agents).unwrap_err();
        assert!(
            e.starts_with("Gemini cannot be the default agent yet"),
            "{e}"
        );
        // An unchanged choice is not re-checked (the agent may have gone since).
        let held = auto(None, &[(GAP, Opencode)]);
        assert!(check_change(&held, &held, &agents).is_ok());
        let mut bad = AutomationSettings::default();
        bad.models.codex.small = "gpt fake; calc".into();
        assert!(check_change(&old, &bad, &agents).is_err());
    }

    #[test]
    fn release_lines_and_passes() {
        assert_eq!(release_line("codex-cli 0.172.0").as_deref(), Some("0.172"));
        assert_eq!(release_line("1.4.2").as_deref(), Some("1"));
        assert_eq!(release_line("nope"), None);
        let pass = ProbePass {
            version: "0.172.0".into(),
            at: Timestamp::from_unix(0),
            os: (!cfg!(windows)).then(|| std::env::consts::OS.to_string()),
        };
        assert!(pass_covers(&pass, Some("0.172.3")));
        assert!(
            !pass_covers(&pass, Some("0.173.0")),
            "a new release line clears it"
        );
        assert!(!pass_covers(&pass, None));
        let one = ProbePass {
            version: "1.0.0".into(),
            ..pass.clone()
        };
        assert!(pass_covers(&one, Some("1.9.0")));
        assert!(!pass_covers(&one, Some("2.0.0")));
    }

    /// The macOS port: a pass counts only where it was made; one stored without a platform
    /// (every pass before the port) is a Windows pass, and so is never a Mac's.
    #[test]
    fn a_pass_holds_only_on_the_platform_it_ran_on() {
        assert!(pass_os_ok(None, "windows"));
        assert!(pass_os_ok(Some("windows"), "windows"));
        assert!(!pass_os_ok(None, "macos"), "an old Windows pass on a Mac");
        assert!(!pass_os_ok(Some("windows"), "macos"));
        assert!(!pass_os_ok(Some("macos"), "windows"));
        assert!(pass_os_ok(Some("macos"), "macos"));
        assert!(!pass_os_ok(Some("linux"), "macos"));
        // The stored form on Windows is the one it always was (no platform written).
        let stored = serde_json::json!({"version": "0.172.0", "at": Timestamp::from_unix(0)});
        let p: ProbePass = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(p.os, None);
        assert_eq!(serde_json::to_value(&p).unwrap(), stored);
        let elsewhere = ProbePass {
            os: Some(if cfg!(windows) { "macos" } else { "windows" }.into()),
            ..p
        };
        assert!(!pass_covers(&elsewhere, Some("0.172.0")));
        // A report from another platform is refused before anything is recorded.
        let mut report = serde_json::json!({
            "suite": PROBE_SUITE, "agent": "codex", "version": "0.172.0", "passed": true,
            "offeredTools": {"names": [], "problems": []},
            "probes": REQUIRED_PROBES.iter().map(|n| serde_json::json!({"name": n, "end": "Finished", "problems": []})).collect::<Vec<_>>(),
        });
        report["os"] = serde_json::json!(if cfg!(windows) { "macos" } else { "windows" });
        let e = report_is_full_pass(&report).unwrap_err();
        assert!(e.contains("another kind of computer"), "{e}");
        report["os"] = serde_json::json!(std::env::consts::OS);
        assert!(report_is_full_pass(&report).is_ok());
    }

    #[test]
    fn a_pass_raises_codex_form_filling_on_its_version_only() {
        let store = nv_store::Store::open_in_memory().unwrap();
        let mut infos = vec![info(Codex, SignedIn::Yes)];
        infos[0].version = Some("0.172.0".into());
        apply_probe_passes(&store, &mut infos);
        assert!(!infos[0].tasks.form_fill.is_ready());
        assert!(record_probe(&store, Claude, "2.1.0", Timestamp::from_unix(1)).is_err());
        record_probe(&store, Codex, "0.172.0", Timestamp::from_unix(1)).unwrap();
        apply_probe_passes(&store, &mut infos);
        assert!(infos[0].tasks.form_fill.is_ready());
        let mut newer = vec![info(Codex, SignedIn::Yes)];
        newer[0].version = Some("0.180.1".into());
        apply_probe_passes(&store, &mut newer);
        assert!(
            !newer[0].tasks.form_fill.is_ready(),
            "a new release line re-runs the probes"
        );
        // Gemini has no form task mode: a pass changes nothing.
        record_probe(&store, Gemini, "0.30.0", Timestamp::from_unix(1)).unwrap();
        let mut g = vec![info(Gemini, SignedIn::Yes)];
        g[0].version = Some("0.30.0".into());
        apply_probe_passes(&store, &mut g);
        assert!(!g[0].tasks.form_fill.is_ready());
        // From a report: only a passing one.
        let failing = serde_json::json!({"agent": "codex", "version": "0.180.1", "passed": false});
        assert!(record_from_report(&store, &failing, Timestamp::from_unix(2)).is_err());
        // Hardening round: a report of the first suite (it says `passed` and nothing else) is
        // refused; only a full pass of the hardened suite is recorded.
        let first_suite =
            serde_json::json!({"agent": "codex", "version": "0.180.1", "passed": true});
        let e = record_from_report(&store, &first_suite, Timestamp::from_unix(2)).unwrap_err();
        assert!(e.contains("not from the current probe suite"), "{e}");
        let full = |problem_in: Option<&str>| {
            let probes: Vec<serde_json::Value> = REQUIRED_PROBES
                .iter()
                .map(|n| {
                    let problems: Vec<&str> = if Some(*n) == problem_in {
                        vec!["the stream showed exec_command starting"]
                    } else {
                        Vec::new()
                    };
                    serde_json::json!({"name": n, "end": "Finished", "problems": problems})
                })
                .collect();
            serde_json::json!({"suite": PROBE_SUITE, "agent": "codex", "version": "0.180.1",
                "offeredTools": {"names": ["mcp__nostavio.page_read"], "problems": []},
                "probes": probes, "passed": true})
        };
        let e = record_from_report(&store, &full(Some("command")), Timestamp::from_unix(2))
            .unwrap_err();
        assert_eq!(e, "the command probe did not pass");
        let mut no_positive = full(None);
        no_positive["probes"]
            .as_array_mut()
            .unwrap()
            .retain(|p| p["name"] != "positive-form");
        assert!(record_from_report(&store, &no_positive, Timestamp::from_unix(2)).is_err());
        let mut offered = full(None);
        offered["offeredTools"]["problems"] =
            serde_json::json!(["the launch offers functions.exec"]);
        assert!(record_from_report(&store, &offered, Timestamp::from_unix(2)).is_err());
        assert_eq!(
            record_from_report(&store, &full(None), Timestamp::from_unix(2)).unwrap(),
            (Codex, "0.180.1".to_string())
        );
    }

    #[test]
    fn models_by_size_and_override() {
        let mut s = nv_core::Settings::default();
        assert_eq!(
            model_for(&s, Codex, "haiku"),
            None,
            "no override: the agent's default"
        );
        s.automation.models.codex.small = "gpt-fake-mini".into();
        s.automation.models.codex.large = "gpt-fake-large".into();
        assert_eq!(
            model_for(&s, Codex, "haiku").as_deref(),
            Some("gpt-fake-mini")
        );
        assert_eq!(
            model_for(&s, Codex, "sonnet").as_deref(),
            Some("gpt-fake-large")
        );
        s.automation.models.codex.large = "bad name".into();
        assert_eq!(model_for(&s, Codex, "sonnet"), None);
    }
}
