//! The application state machine. Every transition is a pure function of (state, event, now):
//! `step` returns the new application and the effects the host must carry out. The host runs
//! each effect and feeds the outcome back as the next event. Anything that needs a fresh id or
//! IO (a need, a version, a proof) is an `Effect` going out and an `AppEvent` coming back.
//!
//! The run loop (build spec section 11):
//! `Started` -> `ReadPosting` -> `PostingRead` -> `PlanTailor` -> `Planned`
//! -> (`RequestGapFill` -> `GapsFilled`) -> `RenderVersion` -> `Rendered`
//! -> (new version: `RaiseNeed(ApproveVersion)` ... `VersionApproved`)
//! -> `FillForm` -> `FormFilled` -> (`RunFillAgent` -> `AgentFinished`)
//! -> `RaiseNeed(ApproveSubmit)` ... `SubmitApproved` -> `WriteSubmitIntent` -> `IntentWritten`
//! -> `AllowSubmit` -> `SubmitConfirmed` (-> `RecordProof`, `Submitted`) or `SubmitUnconfirmed`
//! (-> `Uncertain`). A restart that finds an intent without a proof sends
//! `Recovered { intent_without_proof: true }` -> `Uncertain`. Nothing retries by itself.
//!
//! Owner: nv-core engine. The enums are the host's contract: change them only as a cross-crate
//! change.
//!
//! # Transition table
//!
//! Any (status, event) pair not listed is IGNORED: the application is returned unchanged except
//! for `updated = now` and one log line `Ignored <event>: <why>.` (op `ignored`), with no effects.
//! `updated = now` on every step. `UploadStatus` is appended when the run starts, whenever the
//! stage changes, and when the status becomes Submitted, Uncertain or Stopped. "drive(E)" means E is emitted, unless the tab
//! is taken over: then E is withheld (logged as op `held`) and re-emitted on `TakeoverEnded`.
//! Browser-driving effects are `ReadPosting`, `FillForm` and `RunFillAgent` (all via drive).
//!
//! ```text
//! STATUS / stage              EVENT                       -> STATUS / stage, EFFECTS
//! --------------------------  --------------------------  ----------------------------------------
//! Queued                      Started                     -> Working/Read; drive(ReadPosting)
//! Working/Read                PostingRead                 -> Working/Tailor; PlanTailor
//! Working/Read                ReadFailed                  -> Stopped; ReleaseTab, StartNext
//! Working/Tailor (unplanned)  Planned, gap requests       -> same; RequestGapFill
//! Working/Tailor (unplanned)  Planned, no gap requests    -> same; RenderVersion
//! Working/Tailor (planned)    GapsFilled                  -> same; RenderVersion
//! Working/Tailor (planned)    Rendered, is_new            -> same (version set); RaiseNeed(ApproveVersion)
//! Working/Tailor (planned)    Rendered, reused            -> Working/Fill; drive(FillForm)
//! Working/Tailor              RenderFailed                -> Stopped; ReleaseTab, StartNext
//! Working|NeedsYou/Tailor     VersionApproved (its id)    -> Working/Fill; ClearNeed*, ApproveVersion,
//!   (version awaiting)                                       drive(FillForm)   [NeedsYou/Fill if other
//!                                                            needs are open; FillForm when they clear]
//! Working/Fill                FormFilled, unknown fields  -> same; drive(RunFillAgent)
//! Working/Fill                FormFilled, none unknown    -> ReadyToSubmit/Submit; RaiseNeed(ApproveSubmit)
//! Working/Fill                AgentFinished | ReadyToSubmit -> ReadyToSubmit/Submit; RaiseNeed(ApproveSubmit)
//! Working|NeedsYou|ReadyToSub NeedRaised (other kinds)    -> NeedsYou; need recorded
//! Submitting                  NeedRaised (other kinds)    -> Submitting; need recorded
//! awaiting version approval   NeedRaised(ApproveVersion)  -> NeedsYou; need recorded (one at a time)
//! ReadyToSubmit|NeedsYou/Sub  NeedRaised(ApproveSubmit)   -> unchanged status; need recorded (one)
//! NeedsYou|Submitting         NeedAnswered(Question)      -> ClearNeed, SaveAnswer (only when
//!                                                            `save`); answer recorded; then "return"
//! NeedsYou|Submitting         NeedAnswered(Consent, AGREE or one of its options)
//!                                                         -> ClearNeed; answer recorded; "return"
//! NeedsYou|Submitting         NeedAnswered(Consent, SKIP) -> optional: ClearNeed; "return".
//!                                                            required: as Stop (a clear reason)
//! NeedsYou|Submitting         NeedAnswered(Budget, CONTINUE) -> ClearNeed, budget_ack; "return"
//! NeedsYou|Submitting         NeedAnswered(Budget, STOP)  -> as Stop
//! NeedsYou|Submitting         NeedAnswered(Captcha|SignIn|SystemDialog|SubmitYourself, any value)
//!                                                         -> ClearNeed; then "return"
//! awaiting version approval   NeedAnswered(ApproveVersion)-> as VersionApproved for the need's
//!                                                            version_id (else app.version_id)
//! any                         NeedAnswered(ApproveSubmit) -> IGNORED (approval is SubmitApproved only)
//! ReadyToSubmit, not taken    SubmitApproved              -> Submitting/Submit; ClearNeed(approve),
//!   over                                                     WriteSubmitIntent
//! Submitting, no intent yet   IntentWritten (this app)    -> Submitting; AllowSubmit
//!   ... while taken over      IntentWritten (this app)    -> Uncertain; ClearNeed*, ReleaseTab, StartNext
//! Submitting                  SubmitConfirmed             -> Submitted; RecordProof, ClearNeed*,
//!                                                            ReleaseTab, StartNext
//! Submitting                  SubmitUnconfirmed           -> Uncertain; ClearNeed*, ReleaseTab, StartNext
//! Uncertain                   Reconciled, submitted       -> Submitted; RecordProof (when given)
//! Uncertain                   Reconciled, not submitted   -> Stopped ("not submitted")
//! any                         UsageReported               -> unchanged status; usage added; when
//!                                                            the total passes `budget_tokens`, the
//!                                                            status holds a tab, no Budget need is
//!                                                            open and not budget_ack:
//!                                                            RaiseNeed(Budget)
//! Queued|Working|NeedsYou|    Stop                        -> Stopped; ClearNeed*, ReleaseTab,
//!   ReadyToSubmit                                            StartNext (not from Queued)
//! Submitting                  Stop                        -> Uncertain (the intent may exist);
//!                                                            ClearNeed*, ReleaseTab, StartNext
//! Uncertain                   Stop                        -> Uncertain; ReleaseTab
//! Stopped                     Retry                       -> Queued/Read (run state cleared); StartNext
//! Working|NeedsYou|ReadyToSub TakeoverStarted (not taken) -> unchanged; PauseAutomation
//!   |Submitting
//! same, taken over            TakeoverEnded               -> unchanged; ResumeAutomation, then the
//!                                                            withheld effect (Working only)
//! all but Submitted|Uncertain Recovered(intent, no proof) -> Uncertain; ClearNeed*, ReleaseTab, StartNext
//! Submitting, intent written  Recovered(no intent)        -> Uncertain (our own record says intent)
//! Submitting, no intent       Recovered(no intent)        -> ReadyToSubmit; RaiseNeed(ApproveSubmit)
//! Working                     Recovered(no intent)        -> Working; the stage's effect again
//!                                                            (via drive: held if taken over)
//! Queued|NeedsYou|ReadyToSub  Recovered(no intent)        -> unchanged (ApproveSubmit re-raised if gone)
//! ReadyToSubmit, not taken    FillAgain                   -> Working/Fill; ClearNeed(approve),
//!   over, no other need,                                     drive(FillForm)
//!   version set
//! ```
//!
//! `FillAgain` withdraws an open submit approval because the form it was given for is gone (the
//! host restarted and a multi-step site must be walked again): the fill runs again and a fresh
//! `ApproveSubmit` follows when the form is ready, as after any fill. It never writes an intent
//! or allows a submit, and it is the one event besides `Retry` that moves the stage back.
//!
//! Round 3 (`nostavio-jobs-portals-build.md` §4.7): multi-step, account-gated portals. The
//! approval path above does not change; these rows never emit `WriteSubmitIntent` or
//! `AllowSubmit`.
//!
//! ```text
//! STATUS / stage              EVENT                       -> STATUS / stage, EFFECTS
//! --------------------------  --------------------------  ----------------------------------------
//! Working/Fill                StepFilled { progress, answers }
//!                                                         -> same; app.wizard = progress, answers
//!                                                            merged, one log line; no effects
//! Working/Fill                StepReached { progress }    -> same; app.wizard = progress (the step
//!                                                            the tab shows now), one log line; no
//!                                                            effects
//! Working/Read|Fill           DuplicateFound { evidence } -> Stopped, stop_code = AlreadyApplied;
//!   NeedsYou (any stage)                                     ClearNeed*, ReleaseTab, StartNext
//! Working|NeedsYou|ReadyToSub UnexpectedSubmit { evidence }
//!                                                         -> Uncertain; ClearNeed*, ReleaseTab, StartNext
//! NeedsYou|Submitting         NeedAnswered(StepHelp, any value)
//!                                                         -> ClearNeed; then "return" (Fill ->
//!                                                            drive(FillForm): the driver re-reads
//!                                                            whatever step the tab is on)
//! Queued                      Started                     -> as above; also stop_code and wizard cleared
//! Stopped                     Retry                       -> as above; also stop_code and wizard cleared
//! ```
//!
//! Every other (status, round-3 event) pair is IGNORED like any unlisted pair. In particular a
//! `DuplicateFound` while ReadyToSubmit, Submitting, Submitted or Uncertain and an
//! `UnexpectedSubmit` while Submitting (an approved submission), Submitted or Uncertain change
//! nothing.
//!
//! "return" after a need: if needs other than ApproveSubmit remain, stay NeedsYou. Otherwise go
//! back to where the need interrupted: stage Submit -> ReadyToSubmit (re-raise ApproveSubmit if it
//! is not open); else Working and re-emit the stage's effect: Read -> drive(ReadPosting), Tailor
//! without a version -> PlanTailor (plan cleared; `plan_tailor` is deterministic and free),
//! Tailor awaiting approval -> RaiseNeed(ApproveVersion) if not open, Fill -> drive(FillForm)
//! (code re-fills, now with the saved answer). In Submitting nothing is re-emitted.
//!
//! Safety, by construction and by test: `WriteSubmitIntent` is only emitted for `SubmitApproved`
//! in ReadyToSubmit; `AllowSubmit` only for the first `IntentWritten` after that approval while
//! Submitting. Every way out of Submitting other than Submitted goes to Uncertain, except a
//! restart whose journal and run state both show no intent (back to ReadyToSubmit for a fresh
//! approval). Uncertain leaves only through `Reconciled`. Nothing in Uncertain or Submitted
//! emits `ReadPosting`, `FillForm`, `RunFillAgent`, `WriteSubmitIntent` or `AllowSubmit`.
//!
//! A form the host does not submit itself raises `SubmitYourself` while Submitting, and the
//! status STAYS Submitting (the intent is written and one submit is let through; a stop or a
//! restart must still end in Uncertain). What the user sees is derived from it:
//! `Application::shown_status` reads `NeedsYou` while that need is open, and every display and
//! count uses it.
//!
//! # Run state
//!
//! `step` keeps what it must remember in explicit fields of `Application`, never in the log:
//! `taken_over` (set by `TakeoverStarted`, cleared by `TakeoverEnded`, `Started` and whenever
//! the tab is released; `Recovered` keeps a takeover's pause, and the host then sends
//! `TakeoverEnded` for a takeover whose tab did not survive the restart),
//! `intent_written` (cleared by `SubmitApproved`, set by `IntentWritten`), `held` (effects
//! withheld during the current takeover) and `budget_ack`. The log is display-only: the host
//! may trim or drop it without changing what `step` does.
//!
//! # Answers to non-question needs
//!
//! `Budget` takes [`BUDGET_CONTINUE`] or [`BUDGET_STOP`]; `Consent` takes [`CONSENT_AGREE`]
//! (or one of the need's options) or [`CONSENT_SKIP`]. Any other value is ignored. Captcha,
//! sign-in, system-dialog, submit-yourself and step-help needs take any value ("done").
//!
//! The host turns each `RaiseNeed` into a `NeedRaised` before it feeds the application its next
//! event; the "is one already open" checks (ApproveSubmit, Budget) rely on it.

use serde::{Deserialize, Serialize};

use crate::types::{
    Answer, AppStatus, Application, Confidence, DraftChecks, FillSection, GapRequest,
    KeywordOverlay, LogEntry, Need, NeedKind, PostingKey, Proof, RowSource, Stage, StepUsage,
    StopCode, SubmitIntent, TailorPlan, Target, Timestamp, WizardProgress,
};

/// Something that happened to one application.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AppEvent {
    /// The queue picked this application (pacing allowed it).
    Started,
    /// The posting's text and form are known.
    PostingRead {
        target: Target,
    },
    ReadFailed {
        reason: String,
    },
    /// `plan_tailor` ran on the current workspace.
    Planned {
        plan: TailorPlan,
    },
    /// Gap bullets came back and were applied to the plan (`apply_gap_bullets`).
    GapsFilled {
        plan: TailorPlan,
    },
    /// The host stored the plan's doc as a version (or reused one) and rendered and verified it.
    Rendered {
        version_id: String,
        checks: DraftChecks,
        /// `false` for a reused, already approved version.
        is_new: bool,
    },
    RenderFailed {
        reason: String,
    },
    VersionApproved {
        version_id: String,
    },
    /// Code filled the fields it could place; `unknown_fields` are labels it could not.
    FormFilled {
        answers: Vec<Answer>,
        unknown_fields: Vec<String>,
    },
    /// The agent handled the unknown fields.
    AgentFinished {
        answers: Vec<Answer>,
    },
    /// The host created a need (id assigned by the host) in response to `Effect::RaiseNeed`,
    /// or the browser/agent reported one (CAPTCHA, sign-in, consent, system dialog).
    NeedRaised {
        need: Need,
    },
    /// The user answered a need. `value` is the answer text or chosen option, or one of the
    /// well-known values for budget and consent needs ([`BUDGET_CONTINUE`]...). `save`: the
    /// user ticked "save" on a question, so the answer goes to the library.
    NeedAnswered {
        need_id: String,
        value: String,
        #[serde(default)]
        save: bool,
    },
    /// Every field is placed; submission needs approval next.
    ReadyToSubmit,
    /// The user approved this submission, or a live grant covers it.
    SubmitApproved {
        grant_id: Option<String>,
    },
    /// The host wrote the submit intent to the journal.
    IntentWritten {
        intent: SubmitIntent,
    },
    /// The site's own signal confirmed the submission.
    SubmitConfirmed {
        proof: Proof,
    },
    /// No confirmation signal was seen.
    SubmitUnconfirmed {
        reason: String,
    },
    /// The user settled an uncertain submission by checking the site.
    Reconciled {
        submitted: bool,
        proof: Option<Proof>,
    },
    /// Claude Code reported usage for a step. `step` raises `NeedKind::Budget` when the total
    /// passes the budget it is given.
    UsageReported {
        step: String,
        usage: StepUsage,
        cost_usd: Option<f64>,
    },
    Stop {
        reason: String,
    },
    Retry,
    TakeoverStarted,
    TakeoverEnded,
    /// The host restarted and found this application mid-run.
    Recovered {
        intent_without_proof: bool,
    },
    /// Round 3: the wizard driver finished one step (durable per step).
    StepFilled {
        progress: WizardProgress,
        answers: Vec<Answer>,
    },
    /// Round 3 correction: the wizard driver reached a step (the one the tab shows now, before
    /// it is filled): where the application stands (`STEP 1 OF 7 · MY INFORMATION`, the step's
    /// own button), so a need raised on it names it. One log line, no effect.
    StepReached {
        progress: WizardProgress,
    },
    /// Round 3: the company site's applications list already has this requisition.
    DuplicateFound {
        evidence: String,
    },
    /// Round 3: the gate saw what looks like a submission that was never approved.
    UnexpectedSubmit {
        evidence: String,
    },
    /// The form an open submit approval was given for is gone (the host restarted; a
    /// multi-step site must be walked again): withdraw the approval and fill the form again. A
    /// fresh `ApproveSubmit` follows when it is ready.
    FillAgain,
}

/// Something the host must do for one application.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Effect {
    /// Fetch the posting through the feed (known board), else read it in the browser.
    ReadPosting {
        key: PostingKey,
        url: String,
    },
    /// Run `plan_tailor` with the current workspace and the stored target.
    PlanTailor,
    /// Ask the small model (nv-agent `GapFill`) for these bullets; nothing else is sent.
    RequestGapFill {
        requests: Vec<GapRequest>,
    },
    /// Store `plan.doc` as a new version (or use `plan.version_id`), render, verify.
    RenderVersion {
        plan: TailorPlan,
    },
    /// Create a `Need` with a fresh id (copying these fields), then send `AppEvent::NeedRaised`.
    RaiseNeed {
        kind: NeedKind,
        prompt: String,
        field_label: Option<String>,
        options: Vec<String>,
        /// Set for `ApproveVersion`.
        #[serde(default)]
        version_id: Option<String>,
    },
    /// Tell clients a need is gone (`need.cleared`).
    ClearNeed {
        need_id: String,
    },
    /// Mark a version approved (`approved_at = now`) and harvest it into the bank.
    ApproveVersion {
        version_id: String,
    },
    /// Open the apply page and fill known fields by code with this version attached.
    FillForm {
        version_id: String,
    },
    /// Run the agent (nv-agent `FillUnknownFields`) for fields code could not place.
    RunFillAgent {
        fields: Vec<String>,
    },
    /// Save a confirmed answer to the library (the user ticked "save"). Round 7: `scope` is
    /// the question need's `remember` (where the window said it is remembered); `None`: the
    /// host's own choice for the question (`direct::remember_scope`).
    SaveAnswer {
        question: String,
        answer: String,
        #[serde(default)]
        scope: Option<crate::types::AnswerScope>,
    },
    /// Write a `SubmitIntent` to the journal, then send `AppEvent::IntentWritten`.
    WriteSubmitIntent {
        grant_id: Option<String>,
    },
    /// Let the gated submit request through, then watch for the site's confirmation.
    AllowSubmit,
    /// Store the proof (receipt) with the application.
    RecordProof {
        proof: Proof,
    },
    /// Pause or resume automation on the tab (takeover, a need that requires the tab).
    PauseAutomation,
    ResumeAutomation,
    /// Hand the tab back and free the single active slot.
    ReleaseTab,
    /// The queue may start the next application.
    StartNext,
    /// Upload `id, employer, role, stage, timestamp` when a status URL is set.
    UploadStatus,
}

// ---------------------------------------------------------------------------------------------
// Well-known answer values for needs that are not questions.

/// Budget need: keep going past the usage budget (asked once per application).
pub const BUDGET_CONTINUE: &str = "continue";
/// Budget need: stop the application (as `AppEvent::Stop`).
pub const BUDGET_STOP: &str = "stop";
/// Consent need: the user agrees; the box is ticked.
pub const CONSENT_AGREE: &str = "agree";
/// Consent need: the user does not agree. A required consent then stops the application.
pub const CONSENT_SKIP: &str = "skip";

// ---------------------------------------------------------------------------------------------
// Log ops (display only).

const OP_START: &str = "start";
const OP_READ: &str = "read";
const OP_TAILOR: &str = "tailor";
const OP_RENDER: &str = "render";
const OP_APPROVE: &str = "approve";
const OP_FILL: &str = "fill";
const OP_AGENT: &str = "agent";
const OP_NEED: &str = "need";
const OP_ANSWER: &str = "answer";
/// The submission was approved (entering Submitting).
const OP_SUBMIT: &str = "submit";
const OP_INTENT: &str = "intent";
const OP_CONFIRM: &str = "confirm";
const OP_RECONCILE: &str = "reconcile";
const OP_USAGE: &str = "usage";
const OP_STOP: &str = "stop";
const OP_RETRY: &str = "retry";
const OP_TAKEOVER: &str = "takeover";
const OP_HANDBACK: &str = "handback";
/// A browser effect withheld during takeover.
const OP_HELD: &str = "held";
/// A restart. It does not end a takeover: automation stays paused until the hand back.
const OP_RECOVER: &str = "recover";
const OP_IGNORED: &str = "ignored";
/// Round 3: one wizard step finished.
const OP_STEP: &str = "step";
/// Round 3: the company site already has an application for this requisition.
const OP_DUPLICATE: &str = "duplicate";
/// Round 3: a submission nobody approved.
const OP_UNEXPECTED: &str = "unexpected";
/// An approved form filled again from the start (`FillAgain`).
pub const OP_REFILL: &str = "refill";

/// Evidence text for a log bullet: one line, at most `max` characters.
fn evidence_line(s: &str, max: usize) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        one
    } else {
        let mut out: String = one.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn kind_label(k: NeedKind) -> &'static str {
    match k {
        NeedKind::Question => "question",
        NeedKind::ApproveVersion => "version approval",
        NeedKind::ApproveSubmit => "submit approval",
        NeedKind::Captcha => "CAPTCHA",
        NeedKind::SignIn => "sign-in",
        NeedKind::SystemDialog => "system dialog",
        NeedKind::Budget => "budget",
        NeedKind::Consent => "consent",
        NeedKind::SubmitYourself => "submit it yourself",
        NeedKind::StepHelp => "step help",
    }
}

fn event_name(e: &AppEvent) -> &'static str {
    match e {
        AppEvent::Started => "start",
        AppEvent::PostingRead { .. } => "posting read",
        AppEvent::ReadFailed { .. } => "read failure",
        AppEvent::Planned { .. } => "plan",
        AppEvent::GapsFilled { .. } => "gap bullets",
        AppEvent::Rendered { .. } => "render",
        AppEvent::RenderFailed { .. } => "render failure",
        AppEvent::VersionApproved { .. } => "version approval",
        AppEvent::FormFilled { .. } => "form fill",
        AppEvent::AgentFinished { .. } => "agent result",
        AppEvent::NeedRaised { .. } => "need",
        AppEvent::NeedAnswered { .. } => "answer",
        AppEvent::ReadyToSubmit => "ready to submit",
        AppEvent::SubmitApproved { .. } => "submit approval",
        AppEvent::IntentWritten { .. } => "submit intent",
        AppEvent::SubmitConfirmed { .. } => "confirmation",
        AppEvent::SubmitUnconfirmed { .. } => "missing confirmation",
        AppEvent::Reconciled { .. } => "reconcile",
        AppEvent::UsageReported { .. } => "usage",
        AppEvent::Stop { .. } => "stop",
        AppEvent::Retry => "retry",
        AppEvent::TakeoverStarted => "takeover",
        AppEvent::TakeoverEnded => "hand back",
        AppEvent::Recovered { .. } => "recovery",
        AppEvent::StepFilled { .. } => "step filled",
        AppEvent::StepReached { .. } => "step reached",
        AppEvent::DuplicateFound { .. } => "duplicate",
        AppEvent::UnexpectedSubmit { .. } => "unexpected submit",
        AppEvent::FillAgain => "fill again",
    }
}

/// The status keeps a browser tab (so a takeover means something).
fn holds_tab(s: AppStatus) -> bool {
    matches!(
        s,
        AppStatus::Working | AppStatus::NeedsYou | AppStatus::ReadyToSubmit | AppStatus::Submitting
    )
}

/// The user controls the tab right now.
fn taken_over(app: &Application) -> bool {
    holds_tab(app.status) && app.taken_over
}

fn has_need(app: &Application, kind: NeedKind) -> bool {
    app.needs.iter().any(|n| n.kind == kind)
}

/// Needs that keep the application in NeedsYou (an open ApproveSubmit does not).
fn blocking_needs(app: &Application) -> bool {
    app.needs.iter().any(|n| n.kind != NeedKind::ApproveSubmit)
}

fn awaiting_version_approval(app: &Application) -> bool {
    matches!(app.status, AppStatus::Working | AppStatus::NeedsYou)
        && app.stage == Stage::Tailor
        && app.version_id.is_some()
}

fn same_option(value: &str, options: &[String]) -> bool {
    let v = value.trim().to_lowercase();
    options.iter().any(|o| o.trim().to_lowercase() == v)
}

/// Replace answers to the same question (case-insensitive), keep the rest in order.
fn merge_answers(into: &mut Vec<Answer>, new: Vec<Answer>) {
    for a in new {
        let key = a.question.trim().to_lowercase();
        match into
            .iter_mut()
            .find(|x| x.question.trim().to_lowercase() == key)
        {
            Some(x) => *x = a,
            None => into.push(a),
        }
    }
}

fn user_answer(question: &str, value: &str, section: FillSection) -> Answer {
    Answer {
        question: question.to_string(),
        answer: value.to_string(),
        words: u32::try_from(value.split_whitespace().count()).unwrap_or(u32::MAX),
        confidence: Confidence::Ok,
        submitted: false,
        field_ref: None,
        library_id: None,
        source: RowSource::User,
        section,
        rule: None,
        rule_note: None,
        options: Vec::new(),
    }
}

fn is_value(value: &str, well_known: &str) -> bool {
    value.trim().eq_ignore_ascii_case(well_known)
}

fn tokens_label(n: u64) -> String {
    if n >= 10_000 {
        format!("{}K", n / 1_000)
    } else {
        n.to_string()
    }
}

/// Why an event was ignored, for the log line.
struct Ignore(&'static str);

type Outcome = Result<(), Ignore>;

fn require(ok: bool, why: &'static str) -> Outcome {
    if ok { Ok(()) } else { Err(Ignore(why)) }
}

struct Machine {
    app: Application,
    effects: Vec<Effect>,
    now: Timestamp,
    budget_tokens: Option<u64>,
}

impl Machine {
    fn log(&mut self, op: &str, summary: impl Into<String>, bullets: Vec<String>) {
        self.app.log.push(LogEntry {
            at: self.now,
            stage: Some(self.app.stage),
            op: op.to_string(),
            summary: summary.into(),
            bullets,
        });
    }

    fn emit(&mut self, e: Effect) {
        self.effects.push(e);
    }

    /// Emit a browser-driving effect, or hold it while the user has the tab.
    fn drive(&mut self, e: Effect) {
        if !taken_over(&self.app) {
            self.emit(e);
            return;
        }
        let summary = match &e {
            Effect::ReadPosting { .. } => "Held the posting read until hand back.",
            Effect::RunFillAgent { .. } => "Held the agent until hand back.",
            _ => "Held the form fill until hand back.",
        };
        self.app.held.push(e);
        self.log(OP_HELD, summary, Vec::new());
    }

    fn raise(&mut self, kind: NeedKind, prompt: String) {
        self.emit(Effect::RaiseNeed {
            kind,
            prompt,
            field_label: None,
            options: Vec::new(),
            version_id: None,
        });
    }

    fn raise_version_approval(&mut self) {
        self.emit(Effect::RaiseNeed {
            kind: NeedKind::ApproveVersion,
            prompt: approve_version_prompt(),
            field_label: None,
            options: Vec::new(),
            version_id: self.app.version_id.clone(),
        });
    }

    /// The tab is handed back (the application no longer holds it): no takeover remains.
    fn release_tab(&mut self) {
        self.app.taken_over = false;
        self.app.held.clear();
        self.emit(Effect::ReleaseTab);
    }

    fn submit_prompt(&self) -> String {
        let c = self.app.company.trim();
        if c.is_empty() {
            "Submit this application?".to_string()
        } else {
            format!("Submit to {c}?")
        }
    }

    /// Remove needs matching `pred`, telling clients.
    fn clear_needs(&mut self, pred: impl Fn(&Need) -> bool) {
        let (gone, kept): (Vec<Need>, Vec<Need>) = std::mem::take(&mut self.app.needs)
            .into_iter()
            .partition(|n| pred(n));
        self.app.needs = kept;
        for n in gone {
            self.emit(Effect::ClearNeed { need_id: n.id });
        }
    }

    fn enter_ready(&mut self) {
        self.app.status = AppStatus::ReadyToSubmit;
        self.app.stage = Stage::Submit;
        if !has_need(&self.app, NeedKind::ApproveSubmit) {
            let p = self.submit_prompt();
            self.raise(NeedKind::ApproveSubmit, p);
        }
    }

    fn enter_uncertain(&mut self) {
        self.app.status = AppStatus::Uncertain;
        self.app.stop_reason = None;
        self.clear_needs(|_| true);
        self.release_tab();
        self.emit(Effect::StartNext);
    }

    fn enter_stopped(&mut self, reason: &str) {
        let was_active = self.app.status != AppStatus::Queued;
        self.app.status = AppStatus::Stopped;
        let r = reason.trim();
        self.app.stop_reason = Some(if r.is_empty() { "Stopped." } else { r }.to_string());
        self.clear_needs(|_| true);
        self.release_tab();
        if was_active {
            self.emit(Effect::StartNext);
        }
    }

    /// `AppEvent::Stop`, also reached by a budget "stop" and a skipped required consent.
    fn stop(&mut self, reason: &str) -> Outcome {
        use AppStatus as S;
        match self.app.status {
            S::Submitted | S::Stopped => return Err(Ignore("already finished")),
            S::Uncertain => {
                self.log(
                    OP_STOP,
                    "Stopped; the submission still needs checking.",
                    Vec::new(),
                );
                self.release_tab();
            }
            S::Submitting => {
                self.log(OP_STOP, "Stopped mid-submit; check the site.", Vec::new());
                self.enter_uncertain();
            }
            S::Queued | S::Working | S::NeedsYou | S::ReadyToSubmit => {
                self.log(OP_STOP, "Stopped the run.", Vec::new());
                self.enter_stopped(reason);
            }
        }
        Ok(())
    }

    /// Raise the budget need when the total is past the budget: once, until the user answers
    /// (an open need blocks a second one; "continue" sets `budget_ack`; after "stop" and a
    /// retry, the next report over the budget asks again).
    fn check_budget(&mut self) {
        let Some(budget) = self.budget_tokens else {
            return;
        };
        let after = self.app.usage.total_tokens();
        if after <= budget
            || self.app.budget_ack
            || has_need(&self.app, NeedKind::Budget)
            || !holds_tab(self.app.status)
        {
            return;
        }
        self.emit(Effect::RaiseNeed {
            kind: NeedKind::Budget,
            prompt: format!(
                "This application passed the usage budget ({} of {} tokens). Continue?",
                tokens_label(after),
                tokens_label(budget)
            ),
            field_label: None,
            options: vec![BUDGET_CONTINUE.to_string(), BUDGET_STOP.to_string()],
            version_id: None,
        });
    }

    fn reset_plan(&mut self) {
        self.app.tailor_step = None;
        self.app.coverage = None;
        self.app.gaps.clear();
        self.app.overlay = KeywordOverlay::default();
    }

    /// Working again: re-emit what the current stage was waiting on.
    fn resume_stage(&mut self) {
        match self.app.stage {
            Stage::Read => {
                let e = Effect::ReadPosting {
                    key: self.app.posting.clone(),
                    url: self.app.url.clone(),
                };
                self.drive(e);
            }
            Stage::Tailor => match self.app.version_id {
                None => {
                    self.reset_plan();
                    self.emit(Effect::PlanTailor);
                }
                Some(_) => {
                    if !has_need(&self.app, NeedKind::ApproveVersion) {
                        self.raise_version_approval();
                    }
                }
            },
            Stage::Fill => {
                if let Some(v) = self.app.version_id.clone() {
                    self.drive(Effect::FillForm { version_id: v });
                }
            }
            Stage::Submit => self.enter_ready(),
        }
    }

    /// After a need is answered: stay NeedsYou while others block, else go back.
    fn return_after_need(&mut self) {
        if self.app.status != AppStatus::NeedsYou || blocking_needs(&self.app) {
            return;
        }
        if self.app.stage == Stage::Submit {
            self.enter_ready();
        } else {
            self.app.status = AppStatus::Working;
            self.resume_stage();
        }
    }

    fn approve_version(&mut self, version_id: &str) -> Outcome {
        require(
            awaiting_version_approval(&self.app),
            "no version is awaiting approval",
        )?;
        require(
            self.app.version_id.as_deref() == Some(version_id),
            "a different version is awaiting approval",
        )?;
        self.clear_needs(|n| n.kind == NeedKind::ApproveVersion);
        self.emit(Effect::ApproveVersion {
            version_id: version_id.to_string(),
        });
        self.app.stage = Stage::Fill;
        self.log(OP_APPROVE, "Approved the résumé version.", Vec::new());
        if self.app.status == AppStatus::NeedsYou && blocking_needs(&self.app) {
            return Ok(()); // FillForm follows when the other needs clear
        }
        self.app.status = AppStatus::Working;
        self.drive(Effect::FillForm {
            version_id: version_id.to_string(),
        });
        Ok(())
    }

    fn apply(&mut self, event: AppEvent) -> Outcome {
        use AppStatus as S;
        let status = self.app.status;
        let working_at = |stage: Stage| status == S::Working && self.app.stage == stage;
        match event {
            AppEvent::Started => {
                require(status == S::Queued, "not queued")?;
                self.app.status = S::Working;
                self.app.stage = Stage::Read;
                self.app.stop_reason = None;
                self.app.stop_code = None;
                self.app.wizard = None;
                self.app.taken_over = false;
                self.app.held.clear();
                self.log(OP_START, "Started the run.", Vec::new());
                let e = Effect::ReadPosting {
                    key: self.app.posting.clone(),
                    url: self.app.url.clone(),
                };
                self.drive(e);
            }
            AppEvent::PostingRead { target } => {
                require(working_at(Stage::Read), "not reading the posting")?;
                for (field, value) in [
                    (&mut self.app.company, &target.company),
                    (&mut self.app.role, &target.role),
                    (&mut self.app.location, &target.location),
                ] {
                    if !value.trim().is_empty() {
                        *field = value.trim().to_string();
                    }
                }
                self.app.stage = Stage::Tailor;
                self.reset_plan();
                let flags = target
                    .flags
                    .iter()
                    .map(|f| {
                        let kind = serde_json::to_value(f.kind)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_string))
                            .unwrap_or_default();
                        if f.hard {
                            format!("Flag: {kind} (hard)")
                        } else {
                            format!("Flag: {kind}")
                        }
                    })
                    .collect();
                let fields = target.form_questions.len();
                let summary = if fields > 0 {
                    format!("Read the posting and its {fields} form fields.")
                } else {
                    "Read the posting.".to_string()
                };
                self.log(OP_READ, summary, flags);
                self.emit(Effect::PlanTailor);
            }
            AppEvent::ReadFailed { reason } => {
                require(working_at(Stage::Read), "not reading the posting")?;
                self.log(OP_READ, "Failed to read the posting.", Vec::new());
                self.enter_stopped(&reason);
            }
            AppEvent::Planned { plan } => {
                require(working_at(Stage::Tailor), "not tailoring")?;
                require(
                    self.app.tailor_step.is_none() && self.app.version_id.is_none(),
                    "already planned",
                )?;
                self.app.tailor_step = Some(plan.step);
                self.app.coverage = Some(plan.coverage.clone());
                self.app.gaps = plan.gaps.clone();
                self.app.overlay = plan.overlay.clone();
                let label = plan.coverage.label();
                // Round 5 correction: the log says why gap bullets were or were not asked for.
                let why = plan
                    .gap_note
                    .as_deref()
                    .map(|w| w.trim())
                    .filter(|w| !w.is_empty())
                    .map(|w| format!(" {w}"))
                    .unwrap_or_default();
                if plan.gap_requests.is_empty() {
                    let summary = format!(
                        "Planned: {}, {label}.{why}",
                        plan.step.label().to_lowercase()
                    );
                    self.log(OP_TAILOR, summary, Vec::new());
                    self.emit(Effect::RenderVersion { plan });
                } else {
                    let n = plan.gap_requests.len();
                    let summary = format!("Planned: assembled, {n} gap bullets requested.{why}");
                    let keywords = plan
                        .gap_requests
                        .iter()
                        .map(|g| g.keyword.clone())
                        .collect();
                    self.log(OP_TAILOR, summary, keywords);
                    self.emit(Effect::RequestGapFill {
                        requests: plan.gap_requests,
                    });
                }
            }
            AppEvent::GapsFilled { plan } => {
                require(working_at(Stage::Tailor), "not tailoring")?;
                require(
                    self.app.tailor_step.is_some() && self.app.version_id.is_none(),
                    "no plan is waiting for gap bullets",
                )?;
                self.app.tailor_step = Some(plan.step);
                self.app.coverage = Some(plan.coverage.clone());
                self.app.gaps = plan.gaps.clone();
                self.app.overlay = plan.overlay.clone();
                let summary = format!("Filled the gaps, {}.", plan.coverage.label());
                self.log(OP_TAILOR, summary, Vec::new());
                self.emit(Effect::RenderVersion { plan });
            }
            AppEvent::Rendered {
                version_id,
                checks,
                is_new,
            } => {
                require(working_at(Stage::Tailor), "not tailoring")?;
                require(
                    self.app.tailor_step.is_some() && self.app.version_id.is_none(),
                    "no plan is waiting for a render",
                )?;
                require(!version_id.trim().is_empty(), "no version id")?;
                self.app.version_id = Some(version_id.clone());
                if let Some(c) = &checks.coverage {
                    self.app.coverage = Some(c.clone());
                }
                let bullets = render_bullets(&checks);
                if is_new {
                    self.log(OP_RENDER, "Rendered a new version for approval.", bullets);
                    self.raise_version_approval();
                } else {
                    self.app.stage = Stage::Fill;
                    self.log(OP_RENDER, "Reused an approved version.", bullets);
                    self.drive(Effect::FillForm { version_id });
                }
            }
            AppEvent::RenderFailed { reason } => {
                require(working_at(Stage::Tailor), "not tailoring")?;
                self.log(OP_RENDER, "Failed to render the résumé.", Vec::new());
                self.enter_stopped(&reason);
            }
            AppEvent::VersionApproved { version_id } => self.approve_version(&version_id)?,
            AppEvent::FormFilled {
                answers,
                unknown_fields,
            } => {
                require(working_at(Stage::Fill), "not filling the form")?;
                let placed = answers.len();
                merge_answers(&mut self.app.answers, answers);
                let mut unknown: Vec<String> = Vec::new();
                for f in unknown_fields {
                    let f = f.trim().to_string();
                    if !f.is_empty() && !unknown.contains(&f) {
                        unknown.push(f);
                    }
                }
                if unknown.is_empty() {
                    self.log(
                        OP_FILL,
                        format!("Filled {placed} fields by code."),
                        Vec::new(),
                    );
                    self.enter_ready();
                } else {
                    let summary = format!(
                        "Filled {placed} fields by code; {} for the agent.",
                        unknown.len()
                    );
                    self.log(OP_FILL, summary, unknown.clone());
                    self.drive(Effect::RunFillAgent { fields: unknown });
                }
            }
            AppEvent::AgentFinished { answers } => {
                require(working_at(Stage::Fill), "not filling the form")?;
                let summary = format!("Agent placed {} fields code could not.", answers.len());
                merge_answers(&mut self.app.answers, answers);
                self.log(OP_AGENT, summary, Vec::new());
                self.enter_ready();
            }
            AppEvent::ReadyToSubmit => {
                require(working_at(Stage::Fill), "not filling the form")?;
                self.log(OP_FILL, "Placed every field.", Vec::new());
                self.enter_ready();
            }
            AppEvent::NeedRaised { need } => self.need_raised(need)?,
            AppEvent::NeedAnswered {
                need_id,
                value,
                save,
            } => self.need_answered(&need_id, &value, save)?,
            AppEvent::SubmitApproved { grant_id } => {
                require(status == S::ReadyToSubmit, "not ready to submit")?;
                require(
                    !taken_over(&self.app),
                    "the tab is taken over; hand it back first",
                )?;
                require(!blocking_needs(&self.app), "a need is open")?;
                self.app.status = S::Submitting;
                self.app.stage = Stage::Submit;
                if grant_id.is_some() {
                    self.app.grant_id = grant_id.clone();
                }
                self.clear_needs(|n| n.kind == NeedKind::ApproveSubmit);
                self.app.intent_written = false;
                let summary = if grant_id.is_some() {
                    "Approved the submission by batch grant."
                } else {
                    "Approved the submission."
                };
                self.log(OP_SUBMIT, summary, Vec::new());
                self.emit(Effect::WriteSubmitIntent { grant_id });
            }
            AppEvent::IntentWritten { intent } => {
                require(status == S::Submitting, "not submitting")?;
                require(!self.app.intent_written, "an intent was already written")?;
                require(
                    intent.application_id == self.app.id,
                    "the intent is for another application",
                )?;
                self.app.intent_written = true;
                if taken_over(&self.app) {
                    self.log(
                        OP_INTENT,
                        "Wrote the submit intent while the tab was taken over.",
                        Vec::new(),
                    );
                    self.enter_uncertain();
                } else {
                    self.log(
                        OP_INTENT,
                        "Wrote the submit intent; allowed the submit.",
                        Vec::new(),
                    );
                    self.emit(Effect::AllowSubmit);
                }
            }
            AppEvent::SubmitConfirmed { proof } => {
                require(status == S::Submitting, "not submitting")?;
                self.app.status = S::Submitted;
                for a in &mut self.app.answers {
                    a.submitted = true;
                }
                self.app.proof = Some(proof.clone());
                self.log(OP_CONFIRM, "Confirmed by the site.", Vec::new());
                self.emit(Effect::RecordProof { proof });
                self.clear_needs(|_| true);
                self.release_tab();
                self.emit(Effect::StartNext);
            }
            AppEvent::SubmitUnconfirmed { .. } => {
                require(status == S::Submitting, "not submitting")?;
                self.log(
                    OP_CONFIRM,
                    "Saw no confirmation; check the site.",
                    Vec::new(),
                );
                self.enter_uncertain();
            }
            AppEvent::Reconciled { submitted, proof } => {
                require(status == S::Uncertain, "not uncertain")?;
                if submitted {
                    self.app.status = S::Submitted;
                    for a in &mut self.app.answers {
                        a.submitted = true;
                    }
                    self.app.proof = proof.clone();
                    self.log(
                        OP_RECONCILE,
                        "Marked submitted after checking the site.",
                        Vec::new(),
                    );
                    if let Some(p) = proof {
                        self.emit(Effect::RecordProof { proof: p });
                    }
                } else {
                    self.app.status = S::Stopped;
                    self.app.stop_reason = Some("Not submitted (checked on the site).".into());
                    self.log(
                        OP_RECONCILE,
                        "Marked not submitted after checking the site.",
                        Vec::new(),
                    );
                }
            }
            AppEvent::UsageReported {
                step,
                usage,
                cost_usd,
            } => {
                let step = if step.trim().is_empty() {
                    "other".to_string()
                } else {
                    step.trim().to_string()
                };
                self.app.usage.add(&step, usage, cost_usd);
                let summary = format!(
                    "Recorded {} tokens for {step}.",
                    tokens_label(usage.total_tokens())
                );
                self.log(OP_USAGE, summary, Vec::new());
                self.check_budget();
            }
            AppEvent::Stop { reason } => self.stop(&reason)?,
            AppEvent::Retry => {
                require(status == S::Stopped, "not stopped")?;
                let app = &mut self.app;
                app.status = S::Queued;
                app.stage = Stage::Read;
                app.version_id = None;
                app.needs.clear();
                app.answers.clear();
                app.cover_letter = None;
                app.proof = None;
                app.stop_reason = None;
                app.stop_code = None;
                app.wizard = None;
                app.taken_over = false;
                app.held.clear();
                // A new run: no intent is written for it yet (an earlier run's intent, if
                // any, was resolved before the application could stop).
                app.intent_written = false;
                self.reset_plan();
                self.log(OP_RETRY, "Queued again from the start.", Vec::new());
                self.emit(Effect::StartNext);
            }
            AppEvent::TakeoverStarted => {
                require(holds_tab(status), "no tab to take over")?;
                require(!taken_over(&self.app), "already taken over")?;
                self.app.taken_over = true;
                self.app.held.clear();
                self.log(
                    OP_TAKEOVER,
                    "Took over the tab; automation paused.",
                    Vec::new(),
                );
                self.emit(Effect::PauseAutomation);
            }
            AppEvent::TakeoverEnded => {
                require(taken_over(&self.app), "not taken over")?;
                self.app.taken_over = false;
                let held = std::mem::take(&mut self.app.held);
                self.log(
                    OP_HANDBACK,
                    "Handed the tab back; automation resumed.",
                    Vec::new(),
                );
                self.emit(Effect::ResumeAutomation);
                if let Some(last) = held.into_iter().last()
                    && self.app.status == S::Working
                {
                    match last {
                        Effect::RunFillAgent { fields }
                            if self.app.stage == Stage::Fill && !fields.is_empty() =>
                        {
                            self.emit(Effect::RunFillAgent { fields });
                        }
                        // Anything else: what the current stage waits on, recomputed.
                        _ => self.resume_stage(),
                    }
                }
            }
            AppEvent::Recovered {
                intent_without_proof: true,
            } => {
                require(status != S::Submitted, "already confirmed")?;
                require(status != S::Uncertain, "already uncertain")?;
                self.log(
                    OP_RECOVER,
                    "Restarted; found a submit intent without proof.",
                    Vec::new(),
                );
                self.enter_uncertain();
            }
            AppEvent::Recovered {
                intent_without_proof: false,
            } => match status {
                S::Uncertain | S::Submitted | S::Stopped => {
                    return Err(Ignore("nothing to resume"));
                }
                S::Submitting => {
                    let written = self.app.intent_written;
                    self.log(OP_RECOVER, "Restarted mid-submit.", Vec::new());
                    if written {
                        self.enter_uncertain();
                    } else {
                        self.enter_ready();
                    }
                }
                S::Working => {
                    self.log(OP_RECOVER, "Restarted; resuming this stage.", Vec::new());
                    self.resume_stage();
                }
                S::ReadyToSubmit => {
                    self.log(OP_RECOVER, "Restarted; waiting for approval.", Vec::new());
                    self.enter_ready();
                }
                S::Queued | S::NeedsYou => {
                    self.log(OP_RECOVER, "Restarted; nothing to resume.", Vec::new());
                }
            },
            // Round 3 (§4.7).
            AppEvent::StepFilled { progress, answers } => {
                require(working_at(Stage::Fill), "not filling the form")?;
                let summary = match progress.of {
                    Some(of) => format!("Filled step {} of {of}.", progress.step),
                    None => format!("Filled step {}.", progress.step),
                };
                merge_answers(&mut self.app.answers, answers);
                self.app.wizard = Some(progress);
                self.log(OP_STEP, summary, Vec::new());
            }
            AppEvent::StepReached { progress } => {
                require(working_at(Stage::Fill), "not filling the form")?;
                let summary = match progress.of {
                    Some(of) => format!("On step {} of {of}.", progress.step),
                    None => format!("On step {}.", progress.step),
                };
                self.app.wizard = Some(progress);
                self.log(OP_STEP, summary, Vec::new());
            }
            AppEvent::DuplicateFound { evidence } => {
                let ok = (status == S::Working
                    && matches!(self.app.stage, Stage::Read | Stage::Fill))
                    || status == S::NeedsYou;
                require(ok, "not reading or filling")?;
                self.log(
                    OP_DUPLICATE,
                    "The company site already lists an application for this job.",
                    vec![evidence_line(&evidence, 160)],
                );
                self.enter_stopped("Already applied: the company site lists this job.");
                self.app.stop_code = Some(StopCode::AlreadyApplied);
            }
            AppEvent::UnexpectedSubmit { evidence } => {
                require(
                    matches!(status, S::Working | S::NeedsYou | S::ReadyToSubmit),
                    "no unapproved submission can be pending",
                )?;
                self.log(
                    OP_UNEXPECTED,
                    "The site shows a submission nobody approved; check the site.",
                    vec![evidence_line(&evidence, 160)],
                );
                self.enter_uncertain();
            }
            AppEvent::FillAgain => {
                require(status == S::ReadyToSubmit, "not ready to submit")?;
                require(
                    !taken_over(&self.app),
                    "the tab is taken over; hand it back first",
                )?;
                require(!blocking_needs(&self.app), "a need is open")?;
                let Some(v) = self.app.version_id.clone() else {
                    return Err(Ignore("no résumé version"));
                };
                self.clear_needs(|n| n.kind == NeedKind::ApproveSubmit);
                self.app.status = S::Working;
                self.app.stage = Stage::Fill;
                self.log(
                    OP_REFILL,
                    "The app restarted since the form was filled: opening it again from its link and walking it to the review. You approve it again there.",
                    Vec::new(),
                );
                self.drive(Effect::FillForm { version_id: v });
            }
        }
        Ok(())
    }

    fn need_raised(&mut self, mut need: Need) -> Outcome {
        use AppStatus as S;
        require(!need.id.trim().is_empty(), "the need has no id")?;
        require(
            !self.app.needs.iter().any(|n| n.id == need.id),
            "the need is already open",
        )?;
        let status = self.app.status;
        let next = match need.kind {
            NeedKind::ApproveVersion => {
                require(
                    awaiting_version_approval(&self.app),
                    "no version is awaiting approval",
                )?;
                require(
                    !has_need(&self.app, NeedKind::ApproveVersion),
                    "an approval is already open",
                )?;
                require(
                    need.version_id.is_none() || need.version_id == self.app.version_id,
                    "the approval is for a different version",
                )?;
                need.version_id = self.app.version_id.clone();
                S::NeedsYou
            }
            NeedKind::ApproveSubmit => {
                require(
                    status == S::ReadyToSubmit
                        || (status == S::NeedsYou && self.app.stage == Stage::Submit),
                    "not ready to submit",
                )?;
                require(
                    !has_need(&self.app, NeedKind::ApproveSubmit),
                    "an approval is already open",
                )?;
                status
            }
            _ => match status {
                S::Working | S::NeedsYou | S::ReadyToSubmit => S::NeedsYou,
                S::Submitting => S::Submitting,
                _ => return Err(Ignore("the application is not running")),
            },
        };
        let summary = format!("Raised a need: {}.", kind_label(need.kind));
        self.app.needs.push(need);
        self.app.status = next;
        self.log(OP_NEED, summary, Vec::new());
        Ok(())
    }

    fn need_answered(&mut self, need_id: &str, value: &str, save: bool) -> Outcome {
        let Some(need) = self.app.needs.iter().find(|n| n.id == need_id).cloned() else {
            return Err(Ignore("no such open need"));
        };
        let value = value.trim();
        let question = need
            .field_label
            .clone()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or_else(|| need.prompt.clone());
        match need.kind {
            NeedKind::ApproveSubmit => Err(Ignore("a submission is approved only by approval")),
            NeedKind::ApproveVersion => {
                let v = need
                    .version_id
                    .clone()
                    .or_else(|| self.app.version_id.clone())
                    .unwrap_or_default();
                self.approve_version(&v)
            }
            NeedKind::Question => {
                require(!value.is_empty(), "the answer is empty")?;
                require(
                    need.options.is_empty() || same_option(value, &need.options),
                    "the answer is not one of the options",
                )?;
                self.clear_needs(|n| n.id == need_id);
                if save {
                    self.emit(Effect::SaveAnswer {
                        question: question.clone(),
                        answer: value.to_string(),
                        scope: need.remember.clone(),
                    });
                }
                let a = user_answer(&question, value, FillSection::Questions);
                merge_answers(&mut self.app.answers, vec![a]);
                self.log(OP_ANSWER, "Answered a question.", Vec::new());
                self.return_after_need();
                Ok(())
            }
            NeedKind::Consent => {
                if is_value(value, CONSENT_SKIP) {
                    if need.required {
                        self.log(OP_ANSWER, "Skipped a required consent.", Vec::new());
                        return self.stop(
                            "You skipped a required consent, so this application cannot be sent.",
                        );
                    }
                    self.clear_needs(|n| n.id == need_id);
                    self.log(OP_ANSWER, "Skipped an optional consent.", Vec::new());
                    self.return_after_need();
                    return Ok(());
                }
                let agreed = if is_value(value, CONSENT_AGREE) {
                    CONSENT_AGREE.to_string()
                } else {
                    // A consent shown as a select: the option that says yes.
                    require(
                        !value.is_empty() && same_option(value, &need.options),
                        "a consent takes agree or skip",
                    )?;
                    value.to_string()
                };
                self.clear_needs(|n| n.id == need_id);
                let a = user_answer(&question, &agreed, FillSection::Consents);
                merge_answers(&mut self.app.answers, vec![a]);
                self.log(OP_ANSWER, "Agreed to a consent.", Vec::new());
                self.return_after_need();
                Ok(())
            }
            NeedKind::Budget => {
                if is_value(value, BUDGET_STOP) {
                    self.log(OP_ANSWER, "Chose to stop at the usage budget.", Vec::new());
                    return self.stop("Stopped at the usage budget.");
                }
                require(
                    is_value(value, BUDGET_CONTINUE),
                    "a budget need takes continue or stop",
                )?;
                self.app.budget_ack = true;
                self.clear_needs(|n| n.id == need_id);
                self.log(OP_ANSWER, "Continued past the usage budget.", Vec::new());
                self.return_after_need();
                Ok(())
            }
            // Round 3 (§4.7): step help returns to the fill like the other "done" needs; the
            // driver then re-reads whatever step the tab is on.
            NeedKind::Captcha
            | NeedKind::SignIn
            | NeedKind::SystemDialog
            | NeedKind::SubmitYourself
            | NeedKind::StepHelp => {
                self.clear_needs(|n| n.id == need_id);
                let summary = format!("Cleared a need: {}.", kind_label(need.kind));
                self.log(OP_ANSWER, summary, Vec::new());
                self.return_after_need();
                Ok(())
            }
        }
    }
}

fn approve_version_prompt() -> String {
    "Approve the new résumé version?".to_string()
}

fn render_bullets(checks: &DraftChecks) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = checks.pages {
        out.push(if p == 1 {
            "1 page".to_string()
        } else {
            format!("{p} pages")
        });
    }
    if !checks.ats_clean {
        out.push(format!("{} stray characters", checks.strays.len()));
    }
    if checks.unverified > 0 {
        out.push(format!(
            "{} unverified bullets held back",
            checks.unverified
        ));
    }
    if let Some(c) = &checks.coverage {
        out.push(c.label());
    }
    out
}

/// Apply one event. Pure: the same `(app, event, now, budget_tokens)` always gives the same
/// result. Appends a `LogEntry` (display only; no personal data), updates `status`, `stage`,
/// `needs`, the run state and `updated = now`. Events that do not apply in the current status
/// are ignored with a log line, not a panic. `budget_tokens` is `Settings::usage_budget_tokens`
/// (`None`: no budget). See the transition table at the top of this module.
pub fn step(
    app: &Application,
    event: AppEvent,
    now: Timestamp,
    budget_tokens: Option<u64>,
) -> (Application, Vec<Effect>) {
    let name = event_name(&event);
    let mut m = Machine {
        app: app.clone(),
        effects: Vec::new(),
        now,
        budget_tokens,
    };
    match m.apply(event) {
        Ok(()) => {
            let mut out = m.app;
            let mut effects = m.effects;
            out.updated = now;
            let finished = matches!(
                out.status,
                AppStatus::Submitted | AppStatus::Uncertain | AppStatus::Stopped
            );
            let started = app.status == AppStatus::Queued && out.status == AppStatus::Working;
            if out.stage != app.stage || started || (out.status != app.status && finished) {
                effects.push(Effect::UploadStatus);
            }
            (out, effects)
        }
        Err(Ignore(why)) => {
            let mut out = app.clone();
            out.updated = now;
            out.log.push(LogEntry {
                at: now,
                stage: Some(out.stage),
                op: OP_IGNORED.to_string(),
                summary: format!("Ignored {name}: {why}."),
                bullets: Vec::new(),
            });
            (out, Vec::new())
        }
    }
}
