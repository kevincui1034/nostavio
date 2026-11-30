//! Round 5, the AI switches (`nostavio-round5-build.md` §2.4): `ai_use.get`, `ai_use.set`, and
//! [`gate`], the one function every Claude Code call in the host passes through.
//!
//! Each call site names itself ([`AiCall`]); the gate maps it to its use (`AiUseKind`) and reads
//! the switch: `Run` proceeds, `Ask` asks, `Skip` takes the rule-only path.
//!
//! * A switch at `Follow` resolves as `nv_core::resolve` says (`Ask` under "Ask me", `Run` under
//!   "Automatic"), **except** at a call that existed before the switches did (round 4), where
//!   `Follow` keeps exactly what round 4 did: the résumé import, the template rebuild and a
//!   repository's summary ran when the user pressed for them, gap filling and the fill agent ran
//!   in the background (gap filling stays off while `Settings::gap_fill` is `Off`), and written
//!   answers already followed the answer mode. So with every switch at `Follow` nothing changes
//!   from round 4 ([`AiCall::round4_follow`]); the new calls (`import.read_with_ai`,
//!   `import.draft_bullets`) follow the answer mode, as the user decided on 2026-11-24.
//! * `Ask` on a request-style method ([`request_gate`]) is refused with `conflict` and
//!   `data: { aiUse, gate: "ask" }` unless the request carries `confirm: true`; the round 4
//!   methods whose params cannot carry `confirm` (`bank.import_resume`, `bank.rebuild_template`)
//!   take the press of their button as the yes. In a run ([`ask_in_run`]) `Ask` raises a
//!   question worded for the use and waits for it.
//! * `Skip` is said in a sentence (request methods) or in the application's log (in a run), and
//!   the rule-only path runs: a field becomes a question to the user, the résumé stays as
//!   assembled, a repository is connected without a summary.
//!
//! `ai_use.get` counts today's runs and tokens per use from the usage ledger by the step names
//! each use records ([`steps_of`]).
//!
//! Owner: round 5, area C.

use std::sync::Arc;

use nv_agent::task_mode::step_agent;
use nv_core::{
    AgentKind, AgentUseToday, AiGate, AiPosition, AiUseKind, AiUseToday, AiUseView, AppEvent,
    GapFill, Need, NeedKind, Settings,
};
use nv_proto::{AiUseSetParams, ErrorCode, ProtoError};
use serde_json::json;

use crate::ctx::{HostCtx, store_err};
use crate::run::util::new_id;

/// Every place the host calls Claude Code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiCall {
    /// `bank.import_resume` (round 4): the one large pass on a résumé.
    BankImportResume,
    /// `import.read_with_ai` (round 5): the same pass when the rules could not read a résumé.
    ReadWithAi,
    /// `repos.connect` / `repos.sync` (round 4): one summary with proposed bullets.
    RepoSummary,
    /// `import.draft_bullets` (round 5): bullets from fact cards, one batched run.
    DraftBullets,
    /// Tailoring (round 4): at most two gap bullets.
    GapFill,
    /// Filling (round 4): the agent for fields no rule or saved answer covers (single-page forms
    /// and wizard steps).
    UnknownFields,
    /// Filling (round 4): a new written question.
    WrittenAnswers,
    /// `bank.rebuild_template` (round 4).
    TemplateRebuild,
}

impl AiCall {
    pub const ALL: [AiCall; 8] = [
        AiCall::BankImportResume,
        AiCall::ReadWithAi,
        AiCall::RepoSummary,
        AiCall::DraftBullets,
        AiCall::GapFill,
        AiCall::UnknownFields,
        AiCall::WrittenAnswers,
        AiCall::TemplateRebuild,
    ];

    /// The use this call counts under in `AI USE`.
    pub fn kind(self) -> AiUseKind {
        match self {
            AiCall::BankImportResume | AiCall::ReadWithAi => AiUseKind::ImportFallback,
            AiCall::RepoSummary | AiCall::DraftBullets => AiUseKind::DraftBullets,
            AiCall::GapFill => AiUseKind::GapFill,
            AiCall::UnknownFields => AiUseKind::UnknownFields,
            AiCall::WrittenAnswers => AiUseKind::WrittenAnswers,
            AiCall::TemplateRebuild => AiUseKind::TemplateRebuild,
        }
    }

    /// What `Follow` means at a call that predates the switches: what round 4 did. `None` for the
    /// round 5 calls and for written answers (which already followed the answer mode).
    pub fn round4_follow(self, settings: &Settings) -> Option<AiGate> {
        match self {
            AiCall::BankImportResume
            | AiCall::RepoSummary
            | AiCall::UnknownFields
            | AiCall::TemplateRebuild => Some(AiGate::Run),
            AiCall::GapFill if settings.gap_fill == GapFill::Off => Some(AiGate::Skip),
            AiCall::GapFill => Some(AiGate::Run),
            AiCall::ReadWithAi | AiCall::DraftBullets | AiCall::WrittenAnswers => None,
        }
    }

    /// A round 4 request whose params cannot carry `confirm`: its button press is the yes.
    /// (`bank.rebuild_template` carries `confirm` since round 5, as the import methods do.)
    fn press_is_the_yes(self) -> bool {
        matches!(self, AiCall::BankImportResume)
    }
}

/// The one gate (see the module rules). Pure.
pub fn gate(settings: &Settings, call: AiCall) -> AiGate {
    let kind = call.kind();
    if settings.ai_use.position(kind) == AiPosition::Follow
        && let Some(g) = call.round4_follow(settings)
    {
        return g;
    }
    settings.ai_gate(kind)
}

/// [`gate`] under the stored settings (the defaults when they cannot be read).
pub fn gate_now(ctx: &Arc<HostCtx>, call: AiCall) -> AiGate {
    let settings = ctx
        .store()
        .ok()
        .and_then(|s| s.get_settings().ok())
        .unwrap_or_default();
    gate(&settings, call)
}

/// The use's wire name (`importFallback`...).
pub fn use_name(kind: AiUseKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// What is asked before a run of this use.
pub fn ask_sentence(kind: AiUseKind) -> &'static str {
    match kind {
        AiUseKind::ImportFallback => {
            "Read this résumé with Claude? It is one Claude Code run on your plan."
        }
        AiUseKind::DraftBullets => {
            "Draft bullets with Claude from these projects' fact cards? It is one small-model run; no file leaves your PC."
        }
        AiUseKind::GapFill => {
            "Let Claude write up to two bullets for the posting's must-have keywords from your confirmed facts?"
        }
        AiUseKind::CoverPolish => "Polish this cover letter with Claude?",
        AiUseKind::UnknownFields => {
            "Let Claude fill the fields the rules could not place? Otherwise each one is asked of you."
        }
        AiUseKind::WrittenAnswers => "Let Claude draft this written answer from your own material?",
        AiUseKind::TemplateRebuild => {
            "Rebuild this template with Claude? It is one Claude Code run."
        }
    }
}

/// What the app does instead when the use is `Never`.
pub fn skip_sentence(kind: AiUseKind) -> &'static str {
    match kind {
        AiUseKind::ImportFallback => {
            "Claude is switched off for reading résumés (AI USE). The rules' reading stands; fix it in the review."
        }
        AiUseKind::DraftBullets => {
            "Claude is switched off for drafting bullets (AI USE). The projects keep their skills; type their bullets yourself."
        }
        AiUseKind::GapFill => {
            "Claude is switched off for gap bullets (AI USE); the résumé stays as assembled."
        }
        AiUseKind::CoverPolish => {
            "Claude is switched off for polishing letters (AI USE); the letter stays as assembled."
        }
        AiUseKind::UnknownFields => {
            "Claude is switched off for unknown fields (AI USE); each one is asked of you."
        }
        AiUseKind::WrittenAnswers => {
            "Claude is switched off for written answers (AI USE); the question is asked of you."
        }
        AiUseKind::TemplateRebuild => {
            "Claude is switched off for rebuilding templates (AI USE); the template stays as it is."
        }
    }
}

/// The usage-ledger steps (`Task::name`) each use records.
pub fn steps_of(kind: AiUseKind) -> &'static [&'static str] {
    match kind {
        AiUseKind::ImportFallback => &["importResume"],
        AiUseKind::DraftBullets => &["draftBullets", "summariseRepo"],
        AiUseKind::GapFill => &["gapFill"],
        AiUseKind::CoverPolish => &["coverHook"],
        AiUseKind::UnknownFields => &["fill"],
        AiUseKind::WrittenAnswers => &["narrativeAnswer"],
        AiUseKind::TemplateRebuild => &["rebuildTemplate"],
    }
}

/// Round 6: a sentence worded for the agent that runs the use (`Polish this cover letter with
/// Codex?`). Claude Code's (and an unknown agent's) wording is unchanged.
pub fn for_agent(sentence: &str, agent: Option<AgentKind>) -> String {
    match agent {
        Some(k) if k != AgentKind::Claude => sentence
            .replace("Claude Code", k.short_name())
            .replace("Claude", k.short_name()),
        _ => sentence.to_string(),
    }
}

fn refusal(ctx: &Arc<HostCtx>, kind: AiUseKind, g: AiGate) -> ProtoError {
    let (msg, gate) = match g {
        AiGate::Ask => (ask_sentence(kind), "ask"),
        _ => (skip_sentence(kind), "skip"),
    };
    let msg = for_agent(
        msg,
        crate::services::automation::resolve_now(ctx, kind).agent(),
    );
    ProtoError::new(ErrorCode::Conflict, msg).with_data(json!({
        "aiUse": use_name(kind),
        "gate": gate,
    }))
}

/// A request-style call: `Ok` to go ahead; `Ask` without `confirm` and `Skip` are refused with
/// `conflict` (`data: { aiUse, gate }`, the message says what to do or what happens instead).
pub fn request_gate(ctx: &Arc<HostCtx>, call: AiCall, confirm: bool) -> Result<(), ProtoError> {
    let kind = call.kind();
    match gate_now(ctx, call) {
        AiGate::Run => Ok(()),
        AiGate::Ask if confirm || call.press_is_the_yes() => Ok(()),
        g => {
            tracing::info!(use_ = %use_name(kind), ?g, "an AI call was held by its switch");
            Err(refusal(ctx, kind, g))
        }
    }
}

/// In a run: the gate for `call`, asking the user when it says `Ask` (a question worded for the
/// use, with `detail`, answered `Yes, let Claude` or `No`). `true`: call Claude. Skips are
/// written to the application's log.
pub async fn decide_in_run(ctx: &Arc<HostCtx>, app_id: &str, call: AiCall, detail: &str) -> bool {
    let kind = call.kind();
    match gate_now(ctx, call) {
        AiGate::Run => true,
        AiGate::Skip => {
            ctx.services
                .runloop
                .log_line(ctx, app_id, "aiUse", skip_sentence(kind))
                .await;
            false
        }
        AiGate::Ask => {
            let yes = ask_in_run(ctx, app_id, kind, detail).await;
            if !yes {
                ctx.services
                    .runloop
                    .log_line(
                        ctx,
                        app_id,
                        "aiUse",
                        "You chose not to call Claude here; the rules' result stands.",
                    )
                    .await;
            }
            yes
        }
    }
}

/// The answer that lets Claude run in [`ask_in_run`].
pub const ASK_YES: &str = "Yes, let Claude";
/// The answer that keeps the rules' result.
pub const ASK_NO: &str = "No";

/// Raise one question for the use and wait for the user's answer (or the run's end). `true`
/// when the answer is [`ASK_YES`].
pub async fn ask_in_run(ctx: &Arc<HostCtx>, app_id: &str, kind: AiUseKind, detail: &str) -> bool {
    let rl = &ctx.services.runloop;
    let agent = crate::services::automation::resolve_now(ctx, kind).agent();
    let asked = for_agent(ask_sentence(kind), agent);
    let prompt = if detail.trim().is_empty() {
        asked
    } else {
        format!("{asked} ({})", detail.trim())
    };
    let need = Need {
        id: new_id("need"),
        kind: NeedKind::Question,
        prompt: crate::run::confirm::short(&prompt, 300),
        field_label: None,
        options: vec![ASK_YES.to_string(), ASK_NO.to_string()],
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
        v = rx => v.is_ok_and(|v| v.trim().eq_ignore_ascii_case(ASK_YES)),
        _ = cancel.wait_for(|v| *v) => false,
    }
}

#[derive(Default)]
pub struct AiUseService {}

impl AiUseService {
    fn view(&self, ctx: &Arc<HostCtx>) -> Result<AiUseView, ProtoError> {
        // Round 6: which agent runs each use now (read before the store is held).
        let agents = ctx.services.agents.infos(ctx);
        let store = ctx.store()?;
        let settings = store.get_settings().map_err(store_err)?;
        let since = crate::local_day::local_day_start(ctx.now());
        let steps = store.usage_by_step(since).map_err(store_err)?;
        let cached = store.cached_by_step(since).map_err(store_err)?;
        // A ledger step is `<task>` on Claude Code and `<task>.<agent>` on the others.
        let of_use = |k: AiUseKind, step: &str| steps_of(k).contains(&step_agent(step).0);
        let today = AiUseKind::ALL
            .iter()
            .map(|k| {
                let (runs, tokens) = steps
                    .iter()
                    .filter(|(s, _, _)| of_use(*k, s))
                    .fold((0u32, 0u64), |(r, t), (_, n, tok)| {
                        (r.saturating_add(*n), t.saturating_add(*tok))
                    });
                let of_cache: u64 = cached
                    .iter()
                    .filter(|(s, _)| of_use(*k, s))
                    .fold(0u64, |t, (_, c)| t.saturating_add(*c));
                let by_agent = AgentKind::ALL
                    .iter()
                    .filter_map(|a| {
                        let (r, t) = steps
                            .iter()
                            .filter(|(s, _, _)| of_use(*k, s) && step_agent(s).1 == *a)
                            .fold((0u32, 0u64), |(r, t), (_, n, tok)| {
                                (r.saturating_add(*n), t.saturating_add(*tok))
                            });
                        (r > 0).then_some(AgentUseToday {
                            agent: *a,
                            runs: r,
                            tokens: t,
                        })
                    })
                    .collect();
                let resolved =
                    crate::services::automation::resolve(&settings.automation, *k, &agents);
                let problem = match &resolved {
                    crate::services::automation::Resolved::Blocked { sentence, .. } => {
                        Some(sentence.clone())
                    }
                    _ => None,
                };
                AiUseToday {
                    kind: *k,
                    runs,
                    tokens,
                    cached: (of_cache > 0).then_some(of_cache),
                    agent: resolved.agent(),
                    problem,
                    by_agent,
                }
            })
            .collect();
        Ok(AiUseView {
            ai_use: settings.ai_use,
            answers: settings.answers,
            today,
        })
    }

    pub async fn get(&self, ctx: &Arc<HostCtx>) -> Result<AiUseView, ProtoError> {
        self.view(ctx)
    }

    pub async fn set(
        &self,
        ctx: &Arc<HostCtx>,
        p: AiUseSetParams,
    ) -> Result<AiUseView, ProtoError> {
        {
            let store = ctx.store()?;
            let mut settings = store.get_settings().map_err(store_err)?;
            settings.ai_use = p.ai_use;
            store
                .set_settings(&settings, ctx.now())
                .map_err(store_err)?;
        }
        self.view(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::AnswerMode;

    /// With every switch at `Follow`, each round 4 call does what round 4 did, under both answer
    /// modes; the round 5 calls follow the answer mode.
    #[test]
    fn follow_keeps_round_4() {
        for answers in [AnswerMode::SemiManual, AnswerMode::Automatic] {
            let s = Settings {
                answers,
                ..Settings::default()
            };
            assert_eq!(gate(&s, AiCall::BankImportResume), AiGate::Run);
            assert_eq!(gate(&s, AiCall::RepoSummary), AiGate::Run);
            assert_eq!(gate(&s, AiCall::GapFill), AiGate::Run);
            assert_eq!(gate(&s, AiCall::UnknownFields), AiGate::Run);
            assert_eq!(gate(&s, AiCall::TemplateRebuild), AiGate::Run);
            let mode = if answers == AnswerMode::Automatic {
                AiGate::Run
            } else {
                AiGate::Ask
            };
            assert_eq!(gate(&s, AiCall::WrittenAnswers), mode);
            assert_eq!(gate(&s, AiCall::ReadWithAi), mode);
            assert_eq!(gate(&s, AiCall::DraftBullets), mode);
            let off = Settings {
                gap_fill: GapFill::Off,
                ..s.clone()
            };
            assert_eq!(gate(&off, AiCall::GapFill), AiGate::Skip);
        }
    }

    /// A switch set by the user wins at every call, under both answer modes.
    #[test]
    fn a_set_switch_wins_everywhere() {
        for answers in [AnswerMode::SemiManual, AnswerMode::Automatic] {
            for call in AiCall::ALL {
                for (pos, want) in [
                    (AiPosition::Ask, AiGate::Ask),
                    (AiPosition::Automatic, AiGate::Run),
                    (AiPosition::Never, AiGate::Skip),
                ] {
                    let mut s = Settings {
                        answers,
                        ..Settings::default()
                    };
                    s.ai_use.set(call.kind(), pos);
                    assert_eq!(gate(&s, call), want, "{call:?} {pos:?} {answers:?}");
                }
            }
        }
        for k in AiUseKind::ALL {
            assert!(!ask_sentence(k).is_empty() && !skip_sentence(k).is_empty());
            assert!(!steps_of(k).is_empty());
            assert!(!use_name(k).is_empty());
        }
    }
}
