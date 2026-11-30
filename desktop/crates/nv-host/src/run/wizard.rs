//! The wizard driver for multi-step, account-gated portals (round 3, §5.1). The whole wizard
//! lives inside the existing `FillForm` effect ([`fill_wizard`], called from `run::fill` when the
//! posting's portal family has a wizard, [`is_wizard`]).
//!
//! # The loop
//!
//! Open the apply link directly (never press an `Apply` button), set the tab's gate policy from
//! the portal's static profile (`GatePolicy::from_profile`; never from a learned note), then at
//! most [`MAX_ITERATIONS`] times: read the step (`Browser::read_step`) -> push its signature on
//! arrival -> reconcile the repeaters (`wizard::repeater_actions`) -> plan the step's fields
//! (`build_fill_plan_on(.., today)`) -> `wizard::decide` -> act:
//!
//! - `Fill` / `Correct`: set the fields (a checkbox is ticked by a real click in nv-browser),
//!   upload through an armed allowance, then read again: every value is verified by re-reading
//!   (a value that does not take after three tries becomes a question for the user). An empty
//!   `Fill` waits and reads again; a step busy past 8 seconds marks the session stale and reloads
//!   once.
//! - `AskAgent`: one agent run for the listed fields only (`run::agent::wizard_fill_agent`).
//! - `Advance`: only through [`advance`].
//! - `NeedUser`: the need (every question and consent on the step at once), and return. The
//!   state machine re-emits `FillForm` after the answer; the next pass re-reads whatever step
//!   the tab is on (that is the resume).
//! - `Reload`: once, for a suspected stale session; then sign-in.
//! - `ReadyForSubmit`: the review digest is recorded and `FormFilled` reported; the existing
//!   approval path takes over (`run::submit`).
//! - `AlreadyApplied`: `DuplicateFound`. `Confirmed` with no approval on record:
//!   `UnexpectedSubmit`. `Stuck`: stop with the reason.
//!
//! Each finished step is `StepFilled`, applied at once (durable per step). After a host restart
//! the driver reopens the apply link, finds the site's own draft, skips résumé autofill and
//! re-verifies; code fill is idempotent (a field already holding its value is not touched).
//!
//! # The step allowance
//!
//! The only place in the host that arms `Browser::allow_step` is [`arm_step`] in this file, and
//! it is called from exactly three functions: [`advance`] (a control the pure model classified
//! as `Advance`, one request), the armed upload (a file upload and its parse, two requests), and
//! [`user_step_allowance`] (while the user holds the tab in takeover with a `SignIn` or
//! `StepHelp` need open, refreshed on the user's input, one request; never on a review or final
//! step, never during an agent run). Every allowance is disarmed again as soon as its press or
//! upload is done. A step allowance never passes a submit-pattern or submit-body request (the
//! gate's rule 1); the one-shot submit allowance stays in `run::submit`, after approval and the
//! recorded intent. `tests/wizard_arming.rs` checks the source for any other caller.
//!
//! Round 8 (B4a): on a portal whose final submit has no URL pattern of its own
//! (`PortalProfile::host_steps_allowed`: Oracle, SmartRecruiters, Workable, unknown sites and the
//! `/shared/` replica) the host never arms a step allowance for its own press or upload:
//! `wizard::decide` gives every step's button to the user there, as in a supervised run, and
//! [`advance`] and the armed upload refuse to arm. The user's own presses in the takeover view
//! keep their short allowance ([`user_step_allowance`]).
//!
//! Round 8 (B3): off the posting's site (`run::site`) the pass ends with the off-site need; it
//! runs again once the tab is back.
//!
//! Privacy: field values, answers and page text never reach a log; log lines name steps,
//! counts and kinds only.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nv_browser::{BrowserError, BrowserEvent, GatePolicy, TabId};
use nv_core::answers::{CONSENT_TICKED, normalize_question};
use nv_core::portal::{PortalProfile, applications_url, profile, tenant_of, tenant_of_key};
use nv_core::wizard::{
    AppliedRow, ControlRole, Decision, FieldAction, StepField, StepFieldKind, StepKind,
    StepOutline, UploadFile, WizardState, applied_rows, classify_control, classify_step, decide,
    label_key, repeater_actions, req_matches, session_state, step_signature,
};
use nv_core::{
    Answer, AppEvent, AppStatus, Application, FillPlan, FillSection, FormQuestion,
    FormQuestionType, Need, NeedKind, Portal, Posting, RowSource, RowState, SessionState, Stage,
    Target, TenantTrust, WizardProgress,
};

use crate::ctx::HostCtx;
use crate::run::pacing::{self, Jitter, TENANT_BACKOFF_KEY};
use crate::run::site;
use crate::run::tailor::{apply_url, prepared, upload_resume_path};
use crate::run::util::{kv_json, kv_put, new_id};
use crate::services::sessions;

/// Most reads of one pass before the driver gives the step to the user.
pub const MAX_ITERATIONS: usize = 40;
/// A step busy this long means a stale session (one reload, then sign-in).
pub const BUSY_STALE: Duration = Duration::from_secs(8);
/// The step allowance around an advance press.
pub const ADVANCE_WINDOW: Duration = Duration::from_secs(15);
/// The step allowance around an upload and its parse.
pub const UPLOAD_WINDOW: Duration = Duration::from_secs(20);
/// The step allowance while the user holds the tab (refreshed on each press).
pub const TAKEOVER_WINDOW: Duration = Duration::from_secs(10);
/// The applications list read for the duplicate check is kept this long per company site.
pub const DUP_CACHE: Duration = Duration::from_secs(10 * 60);
/// How long an advance waits for the next step.
const STEP_WAIT: Duration = Duration::from_secs(20);
/// A value that does not take after this many tries is the user's.
const SET_TRIES: u32 = 3;

/// `kv` key prefix: the review page's digest when it was reported ready (`run::submit`).
pub const REVIEW_KEY: &str = "wizard_review:";
/// Sandbox only (`HostCtx::sandbox`): `1` turns every pacing wait to zero (tests).
pub const FAST_KV: &str = "sandbox.fast_pacing";
/// Sandbox only: a test hold point (`after_step:3`, `review_reached`, `before_click`,
/// `after_click`, and `refill` before a single-page form is filled again at its submit): the
/// driver or the submit waits there until the application is cancelled (the host stopped).
pub const HOLD_KV: &str = "sandbox.hold";

/// Portal families that run as a wizard: Workday, the vendor careers sites, iCIMS, Oracle,
/// SmartRecruiters, Workable, and the loopback `/shared/` replica (an `Other` key with a
/// company site). Greenhouse, Lever, Ashby, Phenom and unknown sites keep the single-page path.
pub fn is_wizard(app: &Application) -> bool {
    match app.posting.portal {
        Portal::Workday
        | Portal::Avature
        | Portal::Icims
        | Portal::Oracle
        | Portal::SmartRecruiters
        | Portal::Workable => true,
        Portal::Other => tenant_of_key(&app.posting).is_some(),
        _ => false,
    }
}

/// The company site an application belongs to (`tenant_of_key`, else `tenant_of` its URL).
pub fn tenant_of_app(app: &Application) -> Option<String> {
    tenant_of_key(&app.posting).or_else(|| tenant_of(&app.url))
}

/// What the driver remembers between passes of one application's wizard (in memory; a restart
/// begins again from the page and re-verifies). Cleared when the tab is released.
#[derive(Debug, Clone, Default)]
pub struct WizardMem {
    pub state: WizardState,
    /// The one reload for a suspected stale session was used.
    pub reloaded: bool,
    /// The duplicate check ran for this run.
    pub dup_checked: bool,
    /// The step signature a `StepHelp` need was raised on (a hand back on another step clears it).
    pub help_signature: Option<String>,
    /// Step signatures the agent already ran on (it runs once per step).
    pub agent_ran: Vec<String>,
    /// Step saves the gate held during this application's fill.
    pub blocked: u32,
    /// Field ref -> sets issued on the current step.
    pub sets: HashMap<String, u32>,
    /// Passes so far (seeds the jitter).
    pub passes: u32,
    /// What the agent placed on the current step, reported with the step.
    pub agent_answers: Vec<Answer>,
    /// The step signature the last pass ended on with a need for the user: the pass after the
    /// answer re-reads that step without counting it as another arrival (questions in two
    /// rounds are not a loop).
    pub need_signature: Option<String>,
}

fn fast(ctx: &Arc<HostCtx>) -> bool {
    ctx.sandbox
        && ctx
            .store()
            .ok()
            .and_then(|s| s.kv_get(FAST_KV).ok().flatten())
            .is_some_and(|v| v == "1")
}

/// Sandbox only: wait at a test hold point until the application is cancelled.
pub async fn hold(ctx: &Arc<HostCtx>, app_id: &str, point: &str) {
    if !ctx.sandbox {
        return;
    }
    let set = ctx
        .store()
        .ok()
        .and_then(|s| s.kv_get(HOLD_KV).ok().flatten())
        .is_some_and(|v| v == point);
    if !set {
        return;
    }
    tracing::info!(app = %app_id, point, "sandbox: holding at a test point");
    let cancel = ctx.services.runloop.cancel_token(app_id);
    // Until the application is cancelled, or the test clears the hold.
    loop {
        if *cancel.borrow() {
            return;
        }
        let still = ctx
            .store()
            .ok()
            .and_then(|s| s.kv_get(HOLD_KV).ok().flatten())
            .is_some_and(|v| v == point);
        if !still {
            return;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

/// The one function that arms (or disarms, with a zero window) the tab's step allowance. See
/// the module docs for its three callers.
async fn arm_step(ctx: &Arc<HostCtx>, tab: &TabId, window: Duration, requests: u32, why: &str) {
    match ctx.deps.browser.allow_step(tab, window, requests).await {
        Ok(()) => {
            if requests > 0 {
                tracing::info!(
                    why,
                    requests,
                    ms = window.as_millis() as u64,
                    "step allowance armed"
                );
            }
        }
        Err(e) => tracing::info!(why, "the step allowance could not be set: {e}"),
    }
}

async fn disarm(ctx: &Arc<HostCtx>, tab: &TabId) {
    arm_step(ctx, tab, Duration::ZERO, 0, "disarm").await;
}

/// No step allowance may be live while the one-shot submit allowance is armed (`run::submit`):
/// a live step allowance would pass a heuristic-gated request first.
pub async fn disarm_before_submit(ctx: &Arc<HostCtx>, tab: &TabId) {
    disarm(ctx, tab).await;
}

/// The final step's submit control: in the form, enabled, classified `Submit`; one whose label
/// starts with "submit" first, then any with a submit word, then the only one.
pub fn submit_control<'a>(
    p: &PortalProfile,
    o: &'a StepOutline,
) -> Option<&'a nv_core::wizard::StepControl> {
    let kind = classify_step(p, o);
    let submits: Vec<&nv_core::wizard::StepControl> = o
        .controls
        .iter()
        .filter(|c| {
            c.in_form && c.enabled && classify_control(p, kind, o, c) == ControlRole::Submit
        })
        .collect();
    submits
        .iter()
        .find(|c| {
            label_key(&c.label)
                .split(' ')
                .any(|w| w.starts_with("submit"))
        })
        .or_else(|| {
            submits
                .iter()
                .find(|c| nv_core::wizard::has_submit_word(p, &c.label))
        })
        .or_else(|| (submits.len() == 1).then(|| &submits[0]))
        .copied()
}

/// The application is on its final step (the review or the last of the progress bar), with no
/// error showing.
pub fn on_final_step(p: &PortalProfile, o: &StepOutline) -> bool {
    (classify_step(p, o) == StepKind::Review || is_last(o)) && o.errors.is_empty()
}

/// Read the step once the page settles (for `run::submit`).
pub async fn read_step_settled(ctx: &Arc<HostCtx>, tab: &TabId) -> Option<StepOutline> {
    read_settled(ctx, tab, Duration::from_secs(8)).await
}

/// The requisition and the applications-list URL of an application (for `run::submit`).
pub fn list_of(app: &Application, posting: Option<&Posting>) -> (String, Option<String>) {
    (requisition(app, posting), list_url(app, posting))
}

/// The last step of `progress`.
fn is_last(o: &StepOutline) -> bool {
    o.progress.is_some_and(|(c, t)| t > 0 && c >= t)
}

/// A step the user may not be helped through with a step allowance: the review, the last step
/// of the progress bar, a confirmation.
fn final_step(p: &PortalProfile, o: &StepOutline) -> bool {
    matches!(
        classify_step(p, o),
        StepKind::Review | StepKind::Confirmation
    ) || is_last(o)
}

/// The takeover allowance (§5.2, decision 2): while the USER holds the tab and a `SignIn` or
/// `StepHelp` need is open for this application at the fill stage, arm one request for a short
/// window, so the user's own sign-in, registration and Continue presses go through. Refreshed on
/// each press (`services::takeover` calls this before forwarding a mouse press, Enter, or a
/// Space while a button, link or other non-text control has focus; a space typed into a text
/// field is not a press).
/// Disarmed instead on a review or final step, during an agent run, or when no such need is open.
pub async fn user_step_allowance(ctx: &Arc<HostCtx>, app_id: &str, tab: &TabId) {
    let rl = &ctx.services.runloop;
    let Ok(app) = rl.load(ctx, app_id) else {
        return;
    };
    if !is_wizard(&app) {
        return;
    }
    let open = app
        .needs
        .iter()
        .any(|n| matches!(n.kind, NeedKind::SignIn | NeedKind::StepHelp));
    let mut ok = app.taken_over
        && app.status == AppStatus::NeedsYou
        && app.stage == Stage::Fill
        && open
        && !rl.agent_is_running(app_id);
    if ok {
        let p = profile(app.posting.portal);
        ok = match ctx.deps.browser.read_step(tab).await {
            Ok(o) => !final_step(p, &o),
            Err(_) => false,
        };
    }
    if ok {
        arm_step(ctx, tab, TAKEOVER_WINDOW, 1, "takeover").await;
    } else {
        disarm(ctx, tab).await;
    }
}

// ---------------------------------------------------------------------------------------------
// The step's plan

fn question_kind(f: &StepField) -> FormQuestionType {
    match f.kind {
        StepFieldKind::Textarea => FormQuestionType::Longtext,
        StepFieldKind::Select | StepFieldKind::Radio | StepFieldKind::Combobox => {
            FormQuestionType::Select
        }
        StepFieldKind::Checkbox if !f.options.is_empty() => FormQuestionType::Multiselect,
        StepFieldKind::Checkbox => FormQuestionType::Boolean,
        StepFieldKind::File => FormQuestionType::File,
        _ => FormQuestionType::Text,
    }
}

/// The label a field is planned under: its own, else its name; a file input whose label does
/// not say what it takes borrows its group's heading (`Resume/CV` over `Upload a file`).
fn plan_label(f: &StepField) -> String {
    let own = if f.label.trim().is_empty() {
        f.name.clone()
    } else {
        f.label.clone()
    };
    if f.kind == StepFieldKind::File && !f.group.trim().is_empty() {
        let k = label_key(&own);
        if !["resume", "cv", "cover"]
            .iter()
            .any(|w| k.split(' ').any(|x| x == *w))
        {
            return format!("{} {}", f.group.trim(), own.trim());
        }
    }
    own
}

/// The step's own questions (no repeater rows, no passwords).
fn step_questions(o: &StepOutline) -> Vec<FormQuestion> {
    o.fields
        .iter()
        .filter(|f| {
            f.kind != StepFieldKind::Password && f.repeater.is_none() && !f.field_ref.is_empty()
        })
        .map(|f| FormQuestion {
            id: f.field_ref.clone(),
            label: plan_label(f),
            required: f.required,
            kind: question_kind(f),
            options: f.options.clone(),
        })
        .collect()
}

/// `YYYY-MM-DD`, `MM/DD/YYYY` or `DD/MM/YYYY`: what a date input takes.
fn looks_like_date(v: &str) -> bool {
    let b = v.trim().as_bytes();
    let digits = |r: std::ops::Range<usize>| r.into_iter().all(|i| b[i].is_ascii_digit());
    b.len() == 10
        && ((digits(0..4) && b[4] == b'-' && digits(5..7) && b[7] == b'-' && digits(8..10))
            || (digits(0..2) && b[2] == b'/' && digits(3..5) && b[5] == b'/' && digits(6..10)))
}

/// A date input (`<input type=date>`) whose label does not say "date" (`When can you start?`)
/// is planned as the date it asks for, not the phrase a text box would get ("Two weeks after an
/// offer" never goes into a date input): such questions are planned again with the label
/// marked as a date, and their rows (with their own labels) take those values.
fn date_inputs_take_dates(
    ws: &nv_core::WorkspaceView,
    target: &Target,
    version: &nv_core::ResumeVersion,
    how: &PlanFor<'_>,
    o: &StepOutline,
    plan: &mut FillPlan,
) {
    let dates: Vec<&str> = o
        .fields
        .iter()
        .filter(|f| f.kind == StepFieldKind::Date)
        .map(|f| f.field_ref.as_str())
        .collect();
    let redo: Vec<FormQuestion> = target
        .form_questions
        .iter()
        .filter(|q| dates.contains(&q.id.as_str()))
        .filter(|q| {
            plan.rows
                .iter()
                .any(|r| r.id == q.id && !r.value.trim().is_empty() && !looks_like_date(&r.value))
        })
        .map(|q| FormQuestion {
            label: format!("{} (date)", q.label.trim()),
            ..q.clone()
        })
        .collect();
    if redo.is_empty() {
        return;
    }
    let t = Target {
        form_questions: redo,
        ..target.clone()
    };
    let again = nv_core::answers::build_fill_plan_direct(
        ws,
        &t,
        Some(version),
        how.mode,
        Some(how.today),
        how.synonyms,
        how.direct,
    );
    for row in &mut plan.rows {
        if let Some(d) = again.rows.iter().find(|r| r.id == row.id) {
            let label = std::mem::take(&mut row.label);
            *row = nv_core::FillRow { label, ..d.clone() };
        }
    }
}

fn same_label(a: &str, b: &str) -> bool {
    let n = |s: &str| normalize_question(s);
    let (x, y) = (n(a), n(b));
    !x.is_empty() && x == y
}

/// How a step is planned: the answer mode, today, and the company site's own option names (its
/// accepted `OptionName` notes, `portal_notes::option_synonyms`).
struct PlanFor<'a> {
    mode: nv_core::AnswerMode,
    today: nv_core::Timestamp,
    synonyms: &'a [nv_core::answers::OptionSynonym],
    /// Round 7: the direct answers (`None` in tests that plan as before).
    direct: Option<&'a nv_core::DirectAnswers<'a>>,
}

/// The plan for one step: `build_fill_plan_with` over its fields and the site's option names,
/// with what the user answered for this application placed in the rows it answers.
fn step_plan(
    ws: &nv_core::WorkspaceView,
    target: &Target,
    version: &nv_core::ResumeVersion,
    how: &PlanFor<'_>,
    o: &StepOutline,
    app: &Application,
) -> FillPlan {
    let today = how.today;
    let t = Target {
        form_questions: step_questions(o),
        ..target.clone()
    };
    let mut plan = nv_core::answers::build_fill_plan_direct(
        ws,
        &t,
        Some(version),
        how.mode,
        Some(today),
        how.synonyms,
        how.direct,
    );
    date_inputs_take_dates(ws, &t, version, how, o, &mut plan);
    for row in &mut plan.rows {
        // What the user answered for this application wins (also over a rule's value that the
        // page would not take).
        let Some(a) = app
            .answers
            .iter()
            .rev()
            .find(|a| a.source == RowSource::User && same_label(&a.question, &row.label))
        else {
            continue;
        };
        if row.state == RowState::Consent || a.section == FillSection::Consents {
            if a.answer.eq_ignore_ascii_case(nv_core::CONSENT_AGREE) {
                row.value = CONSENT_TICKED.into();
            } else {
                row.value = a.answer.clone();
            }
        } else {
            row.value = a.answer.clone();
        }
        row.state = RowState::Ready;
        row.source = RowSource::User;
    }
    // A date input takes `YYYY-MM-DD`; a date typed into a text field takes the format the
    // step names (`MM/DD/YYYY` in a label or an error message). The plan says so, so `decide`
    // compares like with like and the corrective pass after a format error fixes it.
    let us_format = o
        .errors
        .iter()
        .chain(o.fields.iter().map(|f| &f.label))
        .any(|t| t.to_ascii_lowercase().contains("mm/dd/yyyy"));
    for row in &mut plan.rows {
        let Some(f) = o.fields.iter().find(|f| f.field_ref == row.id) else {
            continue;
        };
        let key = label_key(&f.label);
        let start_field = key.split(' ').any(|w| w == "start");
        // A start date the rule gave as a phrase ("two weeks after an offer"), on a text field
        // that takes a date: the rule's own date.
        let from_rule = (us_format
            && start_field
            && matches!(f.kind, StepFieldKind::Text | StepFieldKind::Date))
        .then_some(ws.profile.start_rule.as_ref())
        .flatten()
        .map(|r| r.resolve(today, None).date);
        let Some(d) = iso_date(&row.value).or_else(|| from_rule.and_then(|d| iso_date(&d))) else {
            continue;
        };
        let dated = key.split(' ').any(|w| w == "date" || w == "start");
        if us_format
            && dated
            && matches!(f.kind, StepFieldKind::Text | StepFieldKind::Date)
            && let [y, m, dd] = d.split('-').collect::<Vec<_>>()[..]
        {
            row.value = format!("{m}/{dd}/{y}");
        } else if f.kind == StepFieldKind::Date {
            row.value = d;
        }
    }
    plan
}

/// The answers a finished step placed: its fields whose page value is what the plan wanted.
fn step_answers(o: &StepOutline, plan: &FillPlan) -> Vec<Answer> {
    let mut out = Vec::new();
    for f in &o.fields {
        if f.kind == StepFieldKind::Password || f.repeater.is_some() || f.value.trim().is_empty() {
            continue;
        }
        let Some(r) = plan.rows.iter().find(|r| r.id == f.field_ref) else {
            continue;
        };
        if let Some(mut a) = r.to_answer() {
            a.question = plan_label(f);
            a.field_ref = Some(f.field_ref.clone());
            if a.source == RowSource::AnsweredForYou {
                a.options = nv_core::direct::real_options(&f.options)
                    .into_iter()
                    .cloned()
                    .collect();
            }
            if f.kind == StepFieldKind::File {
                a.answer = f.value.clone();
            }
            out.push(a);
        }
    }
    out
}

fn progress_of(p: &PortalProfile, o: &StepOutline, done: u8, tenant: &str) -> WizardProgress {
    let kind = classify_step(p, o);
    WizardProgress {
        step: o.progress.map(|(c, _)| c).unwrap_or(done.saturating_add(1)),
        of: o.progress.map(|(_, t)| t),
        kind,
        label: o
            .headings
            .first()
            .cloned()
            .unwrap_or_default()
            .chars()
            .take(80)
            .collect(),
        tenant: tenant.to_string(),
        press: press_label(p, kind, o),
    }
}

/// The step's own button to go on, in the site's words (`Save and Continue`): the first
/// enabled in-form control the pure model classifies as `Advance`. Empty on a review, the last
/// step or a confirmation (their button is the submit, never named here), or when there is none.
fn press_label(p: &PortalProfile, kind: StepKind, o: &StepOutline) -> String {
    if matches!(kind, StepKind::Review | StepKind::Confirmation) || is_last(o) {
        return String::new();
    }
    o.controls
        .iter()
        .find(|c| c.enabled && c.in_form && classify_control(p, kind, o, c) == ControlRole::Advance)
        .map(|c| {
            let words = c.label.split_whitespace().collect::<Vec<_>>().join(" ");
            words.chars().take(60).collect()
        })
        .unwrap_or_default()
}

/// The page is one of the application's steps (not the posting, the sign-in gate, a
/// confirmation, or a page with neither fields nor a progress bar): where it stands is worth
/// recording (`StepReached`).
fn is_application_step(p: &PortalProfile, o: &StepOutline) -> bool {
    !matches!(
        classify_step(p, o),
        StepKind::Entry | StepKind::AccountGate | StepKind::Confirmation
    ) && !(o.fields.is_empty() && o.progress.is_none())
}

fn need_event(
    ctx: &Arc<HostCtx>,
    kind: NeedKind,
    prompt: &str,
    label: Option<String>,
    options: Vec<String>,
    required: bool,
) -> AppEvent {
    AppEvent::NeedRaised {
        need: Need {
            id: new_id("need"),
            kind,
            prompt: prompt.chars().take(300).collect(),
            field_label: label,
            options,
            created: ctx.now(),
            version_id: None,
            required,
            suggestion: None,
            remember: None,
        },
    }
}

/// Every question and consent the user must answer on this step, at once (one pass per step,
/// so the "same step three times" rule is not spent on questions).
fn step_needs(
    ctx: &Arc<HostCtx>,
    o: &StepOutline,
    plan: &FillPlan,
    want: NeedKind,
    fallback: &str,
) -> Vec<AppEvent> {
    let mut out = Vec::new();
    for f in &o.fields {
        let empty = f.value.trim().is_empty()
            || (f.kind == StepFieldKind::Checkbox
                && f.options.is_empty()
                && !matches!(
                    f.value.trim().to_lowercase().as_str(),
                    "true" | "yes" | "on" | "1"
                ));
        if !f.required || !empty || f.kind == StepFieldKind::Password || f.repeater.is_some() {
            continue;
        }
        let Some(r) = plan.rows.iter().find(|r| r.id == f.field_ref) else {
            continue;
        };
        let label = plan_label(f);
        // Questions and consents together: one pass of needs per step.
        match r.state {
            // Round 7: a field whose label cannot be read is the user's in the takeover view.
            RowState::NeedsYou | RowState::Blank if !readable(f) => {
                out.push(unreadable_need(ctx));
            }
            RowState::NeedsYou | RowState::Blank => {
                let options: Vec<String> = nv_core::direct::real_options(&f.options)
                    .into_iter()
                    .cloned()
                    .collect();
                let mut ev = need_event(
                    ctx,
                    NeedKind::Question,
                    &label,
                    Some(label.clone()),
                    options,
                    true,
                );
                if let AppEvent::NeedRaised { need } = &mut ev {
                    need.suggestion = r
                        .suggestion
                        .clone()
                        .filter(|s| need.options.is_empty() || need.options.iter().any(|o| o == s));
                    need.remember = r.remember.clone();
                }
                out.push(ev);
            }
            RowState::Consent => out.push(need_event(
                ctx,
                NeedKind::Consent,
                &label,
                Some(label.clone()),
                Vec::new(),
                true,
            )),
            _ => {}
        }
    }
    if out.is_empty() {
        out.push(need_event(
            ctx,
            want,
            fallback,
            Some(fallback.to_string()),
            Vec::new(),
            want == NeedKind::Consent,
        ));
    }
    out
}

/// Round 7: code can turn this field into a question (`direct::question_from_page`).
fn readable(f: &StepField) -> bool {
    nv_core::direct::question_from_page(
        &f.field_ref,
        &f.label,
        f.required,
        question_kind(f),
        &f.options,
    )
    .is_some()
}

/// Round 7: a required field on the step whose label cannot be read, when no agent may set it.
fn unreadable_need(ctx: &Arc<HostCtx>) -> AppEvent {
    need_event(
        ctx,
        NeedKind::StepHelp,
        "A required field on this step has no label Nostavio can read. Fill this one yourself in the takeover view, then press Done.",
        None,
        Vec::new(),
        false,
    )
}

// ---------------------------------------------------------------------------------------------
// Reading

/// Read the step, retrying a page that is between documents.
async fn read(ctx: &Arc<HostCtx>, tab: &TabId) -> Result<StepOutline, BrowserError> {
    let mut last = None;
    for _ in 0..8 {
        match ctx.deps.browser.read_step(tab).await {
            Ok(o) => return Ok(o),
            Err(BrowserError::NoSuchTab) => return Err(BrowserError::NoSuchTab),
            Err(e @ BrowserError::OffSite { .. }) => return Err(e),
            Err(e) => last = Some(e),
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    Err(last.unwrap_or(BrowserError::Timeout("the step")))
}

/// Read until the step is not busy (at most `limit`).
async fn read_settled(ctx: &Arc<HostCtx>, tab: &TabId, limit: Duration) -> Option<StepOutline> {
    let start = Instant::now();
    let mut last = None;
    while start.elapsed() < limit {
        if let Ok(o) = ctx.deps.browser.read_step(tab).await {
            if !o.busy && (!o.headings.is_empty() || !o.fields.is_empty() || !o.banners.is_empty())
            {
                return Some(o);
            }
            last = Some(o);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    last
}

fn restored(o: &StepOutline) -> bool {
    o.url.contains("restored=1")
        || o.banners.iter().chain(o.headings.iter()).any(|b| {
            let k = label_key(b);
            k.contains("we restored")
                || k.contains("restored your")
                || k.starts_with("welcome back")
                || k.starts_with("resume on file")
        })
        || o.fields
            .iter()
            .any(|f| label_key(&f.label).starts_with("resume on file"))
}

fn too_many_requests(o: &StepOutline) -> bool {
    std::iter::once(&o.title)
        .chain(o.headings.iter())
        .chain(o.banners.iter())
        .chain(o.errors.iter())
        .any(|t| {
            let k = label_key(t);
            k.contains("too many requests") || k.split(' ').any(|w| w == "429")
        })
}

/// Back the company site off for the day.
fn back_off(ctx: &Arc<HostCtx>, portal: Portal, tenant: &str, why: &str) {
    let Ok(store) = ctx.store() else { return };
    let key = pacing::tenant_key(portal, tenant);
    let mut map: pacing::BackoffMap = kv_json(&store, TENANT_BACKOFF_KEY);
    let next = pacing::tenant_backoff(map.get(&key), ctx.now());
    tracing::info!(portal = %portal, why, until = %next.until, "company site backs off for the day");
    map.insert(key, next);
    let _ = kv_put(&store, TENANT_BACKOFF_KEY, &map);
}

// ---------------------------------------------------------------------------------------------
// The duplicate check

/// What the applications list said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dup {
    /// The requisition is listed (the row as evidence).
    Found(String),
    /// Read, and not listed.
    Clear,
    /// The list shows the sign-in page.
    NotSignedIn,
    /// No list for this portal, or it could not be read.
    Skipped,
}

/// The posting's requisition as the site shows it.
fn requisition(app: &Application, posting: Option<&Posting>) -> String {
    posting
        .map(|p| p.requisition_id.trim().to_string())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| app.posting.id.clone())
}

fn list_url(app: &Application, posting: Option<&Posting>) -> Option<String> {
    let mut candidates = vec![app.url.clone()];
    if let Some(p) = posting {
        candidates.insert(0, p.url.clone());
        candidates.push(p.apply_url.clone());
    }
    candidates
        .iter()
        .filter(|u| !u.trim().is_empty())
        .find_map(|u| applications_url(u))
}

/// One read of the company site's applications list through the browser (cached 10 minutes per
/// company site), parsed by `applied_rows`. Leaves the tab on the list.
pub async fn duplicate_check(
    ctx: &Arc<HostCtx>,
    app: &Application,
    posting: Option<&Posting>,
) -> Dup {
    let rl = &ctx.services.runloop;
    let Some(url) = list_url(app, posting) else {
        rl.log_line(
            ctx,
            &app.id,
            "duplicate",
            "This company site has no applications list Nostavio knows; the duplicate check was skipped.",
        )
        .await;
        return Dup::Skipped;
    };
    let tenant = tenant_of_app(app).unwrap_or_default();
    let portal = app.posting.portal;
    let p = profile(portal);
    let key = pacing::tenant_key(portal, &tenant);
    let rows: Vec<AppliedRow> = match rl.cached_rows(&key, DUP_CACHE) {
        Some(r) => r,
        None => {
            let tab = match rl.ensure_tab(ctx, app, &url).await {
                Ok(t) => t,
                Err(e) => {
                    tracing::info!(app = %app.id, "opening the applications list: {e}");
                    return Dup::Skipped;
                }
            };
            if let Err(e) = ctx.deps.browser.open(&app.id, &url).await {
                tracing::info!(app = %app.id, "opening the applications list: {e}");
                return Dup::Skipped;
            }
            let Some(o) = read_settled(ctx, &tab, Duration::from_secs(8)).await else {
                return Dup::Skipped;
            };
            let state = session_state(p, &o);
            sessions::observe(ctx, portal, &tenant, state, &app.company);
            if state == SessionState::SignedOut
                || state == SessionState::Stale
                || classify_step(p, &o) == StepKind::AccountGate
            {
                return Dup::NotSignedIn;
            }
            let rows = applied_rows(p, &o);
            rl.cache_rows(&key, rows.clone());
            rows
        }
    };
    let req = requisition(app, posting);
    match rows.iter().find(|r| req_matches(&r.req_id, &req)) {
        Some(r) => Dup::Found(
            format!("{} · {}", r.req_id, r.status)
                .chars()
                .take(160)
                .collect(),
        ),
        None => Dup::Clear,
    }
}

/// The Read stage's check (§5.1): when the company site's session is known signed in, one read
/// of its applications list before anything is tailored or filled. `Some(DuplicateFound)` on a
/// match.
pub async fn read_stage_check(ctx: &Arc<HostCtx>, app: &Application) -> Option<AppEvent> {
    if !is_wizard(app) {
        return None;
    }
    let tenant = tenant_of_app(app)?;
    if sessions::state_of(ctx, app.posting.portal, &tenant) != SessionState::SignedIn {
        return None;
    }
    let posting = ctx
        .store()
        .ok()
        .and_then(|s| s.posting(&app.posting).ok().flatten());
    match duplicate_check(ctx, app, posting.as_ref()).await {
        Dup::Found(evidence) => Some(AppEvent::DuplicateFound { evidence }),
        Dup::Clear => {
            ctx.services
                .runloop
                .with_wizard(&app.id, |m| m.dup_checked = true);
            None
        }
        Dup::NotSignedIn | Dup::Skipped => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Acting

/// What an advance did.
enum Pressed {
    /// The next step shows.
    Next,
    /// Still the same step (validation errors, or nothing happened).
    Stayed,
    /// The gate held the step's save.
    Blocked,
    Failed(String),
    /// Round 8: the tab is off the posting's site; nothing was pressed.
    Moved(BrowserError),
}

/// THE advance: press a control the pure model classified as `Advance` (checked again here),
/// with a step allowance of one request armed around the press, by the trusted pointer click
/// (never Enter); then wait until the progress changes and the step is no longer busy (the page
/// may not fire a load event), and disarm.
async fn advance(
    ctx: &Arc<HostCtx>,
    tab: &TabId,
    p: &PortalProfile,
    o: &StepOutline,
    control_ref: &str,
    jitter: &mut Jitter,
) -> Pressed {
    let kind = classify_step(p, o);
    let Some(c) = o.controls.iter().find(|c| c.field_ref == control_ref) else {
        return Pressed::Failed("the step's button is gone".into());
    };
    if classify_control(p, kind, o, c) != ControlRole::Advance || !c.enabled || !c.in_form {
        // Never armed for anything but an Advance control.
        return Pressed::Failed("that control is not the step's Continue".into());
    }
    if !p.host_steps_allowed() {
        // Round 8 (B4a): nothing tells this site's final submit from a step's save.
        return Pressed::Failed("this site's steps are yours to press".into());
    }
    tokio::time::sleep(jitter.advance_gap()).await;
    let b = &ctx.deps.browser;
    // Round 8 (B3): never armed, never pressed, off the posting's site.
    if let Err(e) = b.site_check(tab).await
        && site::off_site(&e).is_some()
    {
        return Pressed::Moved(e);
    }
    let mut events = b.subscribe();
    let before_sig = step_signature(o);
    let before_progress = o.progress;
    arm_step(ctx, tab, ADVANCE_WINDOW, 1, "advance").await;
    let clicked = b.click(tab, control_ref).await;
    if let Err(e) = clicked {
        disarm(ctx, tab).await;
        if site::off_site(&e).is_some() {
            return Pressed::Moved(e);
        }
        return Pressed::Failed(format!("the press did not go through ({})", err_kind(&e)));
    }
    let start = Instant::now();
    let mut blocked = false;
    let mut outcome = Pressed::Stayed;
    while start.elapsed() < STEP_WAIT {
        while let Ok(e) = events.try_recv() {
            if let BrowserEvent::StepBlocked { tab: t, .. } = e
                && &t == tab
            {
                blocked = true;
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        let Ok(now) = b.read_step(tab).await else {
            continue; // between documents
        };
        if now.busy {
            continue;
        }
        let moved = now.progress != before_progress
            || (now.url != o.url && step_signature(&now) != before_sig);
        if moved {
            outcome = Pressed::Next;
            break;
        }
        if blocked {
            outcome = Pressed::Blocked;
            break;
        }
        if (!now.errors.is_empty() || session_state(p, &now) == SessionState::Stale)
            && start.elapsed() > Duration::from_millis(800)
        {
            break;
        }
        if start.elapsed() > Duration::from_secs(6) && step_signature(&now) == before_sig {
            // Nothing happened: the page did not take the press.
            break;
        }
    }
    disarm(ctx, tab).await;
    outcome
}

fn err_kind(e: &BrowserError) -> &'static str {
    match e {
        BrowserError::NoSuchField(_) => "no such control",
        BrowserError::FormChanged(_) => "the page changed",
        BrowserError::PasswordField(_) => "a password field",
        BrowserError::NoSuchTab => "the tab is gone",
        BrowserError::Timeout(_) => "timed out",
        _ => "browser error",
    }
}

/// Upload a file with a step allowance of two requests (the upload and its parse) armed around
/// it; wait for the page to settle, then disarm. Round 8: the file only as a `PreparedFile`
/// (the application's own folders), and no allowance on a portal whose final submit has no
/// pattern (`PortalProfile::host_steps_allowed`): the upload goes on unarmed there (a pre-upload
/// the gate holds leaves the field to the user).
async fn upload_armed(
    ctx: &Arc<HostCtx>,
    app: &Application,
    p: &PortalProfile,
    tab: &TabId,
    field_ref: &str,
    path: std::path::PathBuf,
) -> Result<(), String> {
    let file = prepared(ctx, app, &path).map_err(|e| err_kind(&e).to_string())?;
    let armed = p.host_steps_allowed();
    if armed {
        arm_step(ctx, tab, UPLOAD_WINDOW, 2, "upload").await;
    }
    let r = ctx.deps.browser.upload(tab, field_ref, file).await;
    if r.is_ok() {
        // The upload and the parse run on the page; wait until it is not busy.
        tokio::time::sleep(Duration::from_millis(600)).await;
        let _ = read_settled(ctx, tab, Duration::from_secs(10)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    disarm(ctx, tab).await;
    r.map_err(|e| err_kind(&e).to_string())
}

/// Bring each `Set` into the field's own options. A value the plan or the row reconciliation
/// wants that is not one of a choice field's options (`B.S. in Computer Science` for a `Degree`
/// list) is never forced: the user's own answer for that label is used when it is one of the
/// options, else the field goes to the user (`Err`). A set that would leave the page as it is is
/// dropped (the page already holds it), so a step settles.
fn fit_actions(
    o: &StepOutline,
    acts: Vec<FieldAction>,
    app: &Application,
    mem: &WizardMem,
) -> Result<Vec<FieldAction>, Box<StepField>> {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let mut out = Vec::new();
    for a in acts {
        let FieldAction::Set { field_ref, value } = a else {
            if let FieldAction::Click { field_ref } = &a {
                // A disabled control does nothing, and a press that changed nothing three
                // times is not pressed again on this step.
                let disabled = o
                    .controls
                    .iter()
                    .any(|c| &c.field_ref == field_ref && !c.enabled);
                let spent = mem.sets.get(field_ref).copied().unwrap_or(0) >= SET_TRIES;
                if disabled || spent {
                    continue;
                }
            }
            out.push(a);
            continue;
        };
        let Some(f) = o.fields.iter().find(|f| f.field_ref == field_ref) else {
            continue;
        };
        let choice = matches!(
            f.kind,
            StepFieldKind::Select | StepFieldKind::Radio | StepFieldKind::Combobox
        ) && !f.options.is_empty();
        let value = if !choice || value.is_empty() {
            value
        } else if let Some(opt) = f.options.iter().find(|x| norm(x) == norm(&value)) {
            opt.clone()
        } else if let Some(opt) = app
            .answers
            .iter()
            .rev()
            .filter(|x| x.source == RowSource::User && same_label(&x.question, &plan_label(f)))
            .find_map(|x| f.options.iter().find(|o| norm(o) == norm(&x.answer)))
        {
            opt.clone()
        } else {
            return Err(Box::new(f.clone()));
        };
        if norm(&f.value) == norm(&value) {
            continue;
        }
        out.push(FieldAction::Set { field_ref, value });
    }
    Ok(out)
}

/// `YYYY-MM-DD` from `YYYY-MM-DD`, `YYYY/MM/DD` or the US `MM/DD/YYYY` (the order the replicas'
/// and the persona's forms use; a first part over 12 is read as the day). `None` otherwise.
pub fn iso_date(v: &str) -> Option<String> {
    let parts: Vec<&str> = v.trim().split(['-', '/', '.']).collect();
    if parts.len() != 3
        || !parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let n: Vec<u32> = parts.iter().filter_map(|p| p.parse().ok()).collect();
    if n.len() != 3 {
        return None;
    }
    let (y, m, d) = if parts[0].len() == 4 {
        (n[0], n[1], n[2])
    } else if parts[2].len() == 4 {
        if n[0] > 12 {
            (n[2], n[1], n[0])
        } else {
            (n[2], n[0], n[1])
        }
    } else {
        return None;
    };
    ((1900..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d))
        .then(|| format!("{y:04}-{m:02}-{d:02}"))
}

/// What applying a step's actions came to.
enum Applied {
    Done,
    /// A field did not take after [`SET_TRIES`]: the user answers it.
    Stubborn(StepField),
    /// A file is missing for an upload.
    NoFile(String),
}

#[allow(clippy::too_many_arguments)]
async fn apply_actions(
    ctx: &Arc<HostCtx>,
    app: &Application,
    tab: &TabId,
    p: &PortalProfile,
    o: &StepOutline,
    acts: &[FieldAction],
    mem: &mut WizardMem,
    jitter: &mut Jitter,
    resume: &std::path::Path,
    letter: Option<&std::path::Path>,
) -> Applied {
    let b = &ctx.deps.browser;
    let kind = classify_step(p, o);
    for a in acts {
        match a {
            FieldAction::Set { field_ref, value } => {
                let Some(f) = o.fields.iter().find(|f| &f.field_ref == field_ref) else {
                    continue;
                };
                if f.kind == StepFieldKind::Password {
                    continue; // never: the user types passwords
                }
                let n = mem.sets.entry(field_ref.clone()).or_insert(0);
                *n += 1;
                if *n > SET_TRIES {
                    return Applied::Stubborn(f.clone());
                }
                tokio::time::sleep(jitter.field_gap()).await;
                if let Err(e) = b.set_field(tab, field_ref, value).await {
                    tracing::info!(app = %app.id, kind = err_kind(&e), "a value did not take");
                }
            }
            FieldAction::Upload { field_ref, file } => {
                let path = match file {
                    UploadFile::Resume => resume.to_path_buf(),
                    UploadFile::CoverLetter => match letter {
                        Some(l) => l.to_path_buf(),
                        None => return Applied::NoFile("cover letter".into()),
                    },
                };
                if !path.is_file() {
                    return Applied::NoFile("résumé".into());
                }
                let n = mem.sets.entry(field_ref.clone()).or_insert(0);
                *n += 1;
                if *n > SET_TRIES {
                    if let Some(f) = o.fields.iter().find(|f| &f.field_ref == field_ref) {
                        return Applied::Stubborn(f.clone());
                    }
                    continue;
                }
                tokio::time::sleep(jitter.field_gap()).await;
                if let Err(e) = upload_armed(ctx, app, p, tab, field_ref, path).await {
                    tracing::info!(app = %app.id, kind = %e, "an upload did not take");
                }
            }
            FieldAction::Click { field_ref } => {
                // Only a toggle or a row's add or delete control, as the model says.
                let role = o
                    .controls
                    .iter()
                    .find(|c| &c.field_ref == field_ref)
                    .map(|c| classify_control(p, kind, o, c))
                    .or_else(|| {
                        let on_rep = o.repeaters.iter().any(|r| {
                            r.add_ref.as_deref() == Some(field_ref.as_str())
                                || r.delete_refs.iter().any(|d| d == field_ref)
                        });
                        on_rep.then(|| {
                            classify_control(
                                p,
                                kind,
                                o,
                                &nv_core::wizard::StepControl {
                                    field_ref: field_ref.clone(),
                                    label: String::new(),
                                    enabled: true,
                                    in_form: true,
                                },
                            )
                        })
                    });
                if !matches!(
                    role,
                    Some(ControlRole::AddRow | ControlRole::DeleteRow | ControlRole::Toggle)
                ) {
                    tracing::warn!(app = %app.id, "refused a row click on a control that is not a row control");
                    continue;
                }
                let n = mem.sets.entry(field_ref.clone()).or_insert(0);
                *n += 1;
                if *n > SET_TRIES + 3 {
                    continue;
                }
                tokio::time::sleep(jitter.field_gap()).await;
                if let Err(e) = b.click(tab, field_ref).await {
                    tracing::info!(app = %app.id, kind = err_kind(&e), "a row control did not take");
                }
                // Rows move after one: let the page redraw.
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
    Applied::Done
}

// ---------------------------------------------------------------------------------------------
// The review digest

fn sha(s: &str) -> String {
    crate::run::util::sha256_hex(s.as_bytes())
}

/// A digest of what the review page shows (its headings, progress and visible text, banners and
/// errors left out so a notice does not change it). Never logged.
pub async fn review_digest(ctx: &Arc<HostCtx>, tab: &TabId) -> Option<String> {
    let b = &ctx.deps.browser;
    let o = b.read_step(tab).await.ok()?;
    let page = b.page_text(tab).await.ok()?;
    let mut text = page.text.clone();
    for x in o.banners.iter().chain(o.errors.iter()) {
        if !x.trim().is_empty() {
            text = text.replace(x.trim(), " ");
        }
    }
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let canon = format!(
        "p:{:?}\nh:{}\nt:{}\nf:{}",
        o.progress,
        o.headings.join("/"),
        norm(&text),
        o.fields
            .iter()
            .filter(|f| f.kind != StepFieldKind::Password)
            .map(|f| format!("{}={}", f.label, f.value))
            .collect::<Vec<_>>()
            .join("/")
    );
    Some(sha(&canon)[..32].to_string())
}

/// The digest recorded when the review was reported ready.
pub fn stored_digest(ctx: &Arc<HostCtx>, app_id: &str) -> Option<String> {
    ctx.store()
        .ok()?
        .kv_get(&format!("{REVIEW_KEY}{app_id}"))
        .ok()
        .flatten()
        .filter(|d| !d.is_empty())
}

// ---------------------------------------------------------------------------------------------
// The driver

/// `FillForm` on a wizard portal. Returns the events to feed back; `StepFilled` is applied at
/// once for each finished step.
pub async fn fill_wizard(ctx: &Arc<HostCtx>, app: &Application, version_id: &str) -> Vec<AppEvent> {
    match drive(ctx, app, version_id).await {
        Ok(events) => events,
        Err(reason) => {
            crate::run::note_failure(ctx, app);
            vec![AppEvent::Stop { reason }]
        }
    }
}

async fn drive(
    ctx: &Arc<HostCtx>,
    app: &Application,
    version_id: &str,
) -> Result<Vec<AppEvent>, String> {
    let rl = &ctx.services.runloop;
    let (ws, posting, target, version, settings) = {
        let store = ctx.store().map_err(|e| e.message)?;
        let ws = store.workspace_view().map_err(|e| e.to_string())?;
        let posting = store.posting(&app.posting).map_err(|e| e.to_string())?;
        let target = store.target(&app.posting).map_err(|e| e.to_string())?;
        let version = store
            .version(version_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "The résumé version is missing.".to_string())?;
        let settings = store.get_settings().map_err(|e| e.to_string())?;
        (ws, posting, target, version, settings)
    };
    let target = target
        .or_else(|| {
            posting
                .as_ref()
                .map(|p| crate::run::tailor::target_of(p, ctx.now()))
        })
        .ok_or_else(|| "The posting is not stored.".to_string())?;
    let portal = app.posting.portal;
    let p = profile(portal);
    let tenant = tenant_of_app(app).unwrap_or_default();
    let trust: TenantTrust = sessions::trust_for(ctx, portal, &tenant);
    let mut mem = rl.with_wizard(&app.id, |m| m.clone()).unwrap_or_default();
    mem.state.tenant = tenant.clone();
    mem.passes += 1;
    if app.wizard.is_some() && mem.passes == 1 {
        // A pass after a restart: the site holds a draft of the steps already done.
        mem.state.restored_draft = true;
    }
    let mut jitter = Jitter::seeded(&format!("{}:{}", app.id, mem.passes), fast(ctx));
    let apply = apply_url(app, posting.as_ref());
    let resume = upload_resume_path(ctx, app, &ws);
    if !resume.is_file() {
        crate::run::tailor::write_upload_copy(
            ctx,
            app,
            &ws,
            &version,
            &app.overlay,
            &crate::run::tailor::template_ref(ctx, &settings.template),
        )
        .await?;
    }
    let b = &ctx.deps.browser;
    let policy = GatePolicy::from_profile(p);
    let paused = || {
        let held = rl.is_paused(&app.id);
        if held {
            rl.interrupt(
                &app.id,
                nv_core::Effect::FillForm {
                    version_id: version_id.to_string(),
                },
            );
        }
        held
    };
    let save = |mem: &WizardMem| {
        let m = mem.clone();
        rl.with_wizard(&app.id, move |x| *x = m);
    };

    // The tab: as it is (a resumed need), or the apply link (a first pass, a restart).
    let had_tab = rl.tab_for(&app.id).is_some();
    let tab = rl
        .ensure_tab(ctx, app, &apply)
        .await
        .map_err(|e| format!("Could not open the application: {}", err_kind(&e)))?;
    let _ = b.set_gate_policy(&tab, policy.clone()).await;
    if let Err(e) = b.site_check(&tab).await
        && let Some(ev) = site::moved(ctx, &app.id, &e)
    {
        save(&mem);
        return Ok(vec![ev]);
    }
    let mut first = read(ctx, &tab).await.ok();
    let off_wizard = |o: &StepOutline| {
        let kind = classify_step(p, o);
        kind != StepKind::Confirmation
            && (matches!(kind, StepKind::AccountGate | StepKind::Entry)
                || (o.fields.is_empty() && o.progress.is_none()))
    };
    if had_tab && first.as_ref().is_none_or(off_wizard) {
        // The tab shows the gate (perhaps signed in since), the posting, or another page.
        b.open(&app.id, &apply)
            .await
            .map_err(|e| format!("Could not open the application: {}", err_kind(&e)))?;
        let _ = b.set_gate_policy(&tab, policy.clone()).await;
        first = read_settled(ctx, &tab, Duration::from_secs(8)).await;
    }

    // The duplicate check, once per run, as soon as the site shows a signed-in session.
    if !mem.dup_checked
        && let Some(o) = first.as_ref()
        && session_state(p, o) == SessionState::SignedIn
    {
        match duplicate_check(ctx, app, posting.as_ref()).await {
            Dup::Found(evidence) => {
                save(&mem);
                return Ok(vec![AppEvent::DuplicateFound { evidence }]);
            }
            Dup::Clear => mem.dup_checked = true,
            Dup::NotSignedIn => {}
            Dup::Skipped => mem.dup_checked = true,
        }
        if list_url(app, posting.as_ref()).is_some() {
            b.open(&app.id, &apply)
                .await
                .map_err(|e| format!("Could not open the application: {}", err_kind(&e)))?;
            let _ = b.set_gate_policy(&tab, policy.clone()).await;
            let _ = read_settled(ctx, &tab, Duration::from_secs(8)).await;
        }
    }

    let mut arrive = true;
    let mut busy_since: Option<Instant> = None;
    let mut repeater_passes = 0u32;
    let mut extra: Vec<AppEvent> = Vec::new();
    let mut cur_sig = String::new();
    let mut noop_fills = 0u32;
    // Where the application stands as last recorded (`StepReached`).
    let mut reached = app.wizard.clone();
    // Round 6: the unknown-fields use on its agent (Claude Code when nothing else is chosen,
    // only when it is ready: as before).
    let agent_ok = crate::services::automation::usable_now(ctx, nv_core::AiUseKind::UnknownFields);
    let answer_rules = crate::services::rules::answer_rules(ctx);
    for _ in 0..MAX_ITERATIONS {
        if paused() {
            save(&mem);
            return Ok(extra);
        }
        let o = match read(ctx, &tab).await {
            Ok(o) => o,
            Err(e) => {
                save(&mem);
                if let Some(ev) = site::moved(ctx, &app.id, &e) {
                    let mut out = vec![ev];
                    out.extend(extra);
                    return Ok(out);
                }
                return Err(format!(
                    "Could not read the application step ({}).",
                    err_kind(&e)
                ));
            }
        };
        mem.state.reread_needed = false;
        let state = session_state(p, &o);
        sessions::observe(ctx, portal, &tenant, state, &app.company);
        let sig = step_signature(&o);
        if arrive {
            if mem.need_signature.take().as_deref() != Some(sig.as_str()) {
                mem.state.signatures.push(sig.clone());
            }
            mem.state.advanced_from = None;
            mem.state.corrected = false;
            mem.sets.clear();
            repeater_passes = 0;
            busy_since = None;
            cur_sig = sig.clone();
            arrive = false;
            // Record the step the tab shows now, before anything is filled, so a need raised
            // on it names it (`STEP 1 OF 7 · MY INFORMATION`, `Press "Save and Continue"`).
            if is_application_step(p, &o) {
                let here = progress_of(p, &o, mem.state.steps_done, &tenant);
                if reached.as_ref() != Some(&here) {
                    reached = Some(here.clone());
                    if let Err(e) = rl
                        .apply_id(ctx, &app.id, AppEvent::StepReached { progress: here })
                        .await
                    {
                        tracing::debug!(app = %app.id, "recording the step reached: {}", e.message);
                    }
                }
            }
        }
        if restored(&o) {
            mem.state.restored_draft = true;
        }
        if too_many_requests(&o) {
            back_off(ctx, portal, &tenant, "too many requests");
            save(&mem);
            extra.insert(
                0,
                need_event(
                    ctx,
                    NeedKind::StepHelp,
                    &format!(
                        "{tenant} says too many requests. Nostavio paused this company site for the day; finish this step yourself when it lets you."
                    ),
                    None,
                    Vec::new(),
                    false,
                ),
            );
            return Ok(extra);
        }
        // This company site's own option names (accepted notes for this tenant only).
        let synonyms = crate::services::portal_notes::option_synonyms(ctx, portal, &tenant);
        let direct = nv_core::DirectAnswers {
            rules: &answer_rules,
            settings: &settings.answers_for_you,
        };
        let how = PlanFor {
            mode: settings.answers,
            today: ctx.now(),
            synonyms: &synonyms,
            direct: Some(&direct),
        };
        let mut plan = step_plan(&ws, &target, &version, &how, &o, app);
        if agent_ok {
            // Round 7: only a required field whose label code cannot read is the agent's (a
            // question code can read is asked of the user directly, or answered by Automatic
            // mode's rules): without a plan row `decide` answers `AskAgent` for it.
            plan.rows.retain(|r| {
                let unreadable = o
                    .fields
                    .iter()
                    .any(|f| f.field_ref == r.id && f.kind != StepFieldKind::File && !readable(f));
                !(unreadable && r.state == RowState::NeedsYou && r.source == RowSource::None)
            });
        }
        // A résumé still to upload on this step comes first: its parse fills the repeaters.
        let upload_pending = !mem.state.restored_draft
            && o.fields.iter().any(|f| {
                f.kind == StepFieldKind::File
                    && f.value.trim().is_empty()
                    && plan.rows.iter().any(|r| {
                        r.id == f.field_ref
                            && r.section == FillSection::Documents
                            && matches!(r.state, RowState::Ready | RowState::Review)
                    })
            });
        // Repeaters first (a parse may fill them on any step); one structural click a pass.
        // Never on a CAPTCHA, a stale session, the gate, the review or the confirmation.
        let editable = !o.captcha
            && state != SessionState::Stale
            && !matches!(
                classify_step(p, &o),
                StepKind::Confirmation | StepKind::AccountGate | StepKind::Entry | StepKind::Review
            );
        if editable && !upload_pending && !o.repeaters.is_empty() && !o.busy && repeater_passes < 12
        {
            let acts = match fit_actions(&o, repeater_actions(&o, &ws.identity), app, &mem) {
                Ok(a) => a,
                Err(f) => {
                    mem.need_signature = Some(sig.clone());
                    save(&mem);
                    extra.insert(0, stubborn_need(ctx, &f, &tenant));
                    return Ok(extra);
                }
            };
            if !acts.is_empty() {
                repeater_passes += 1;
                trace_decision(&app.id, &o, &Decision::Correct(acts.clone()));
                match apply_actions(
                    ctx,
                    app,
                    &tab,
                    p,
                    &o,
                    &acts,
                    &mut mem,
                    &mut jitter,
                    &resume,
                    None,
                )
                .await
                {
                    Applied::Stubborn(f) => {
                        mem.need_signature = Some(sig.clone());
                        save(&mem);
                        extra.insert(0, stubborn_need(ctx, &f, &tenant));
                        return Ok(extra);
                    }
                    Applied::Done | Applied::NoFile(_) => {}
                }
                mem.state.reread_needed = true;
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
        }
        let d = decide(p, &mem.state, &o, &plan, trust);
        trace_decision(&app.id, &o, &d);
        match d {
            Decision::Confirmed { headline } => {
                save(&mem);
                // The driver runs before any approval: a confirmation now was not approved.
                extra.insert(
                    0,
                    AppEvent::UnexpectedSubmit {
                        evidence: format!("The site shows its confirmation: {headline}"),
                    },
                );
                return Ok(extra);
            }
            Decision::AlreadyApplied { evidence } => {
                save(&mem);
                extra.insert(0, AppEvent::DuplicateFound { evidence });
                return Ok(extra);
            }
            Decision::Reload => {
                sessions::mark_stale(ctx, portal, &tenant);
                if mem.reloaded {
                    extra.insert(0, sign_in_need(ctx, &mut mem, portal, &tenant, None));
                    save(&mem);
                    return Ok(extra);
                }
                mem.reloaded = true;
                rl.log_line(
                    ctx,
                    &app.id,
                    "fill",
                    "The session looks expired; reloading the step once.",
                )
                .await;
                let here = if o.url.is_empty() {
                    apply.clone()
                } else {
                    o.url.clone()
                };
                let _ = b.open(&app.id, &here).await;
                let _ = b.set_gate_policy(&tab, policy.clone()).await;
                let _ = read_settled(ctx, &tab, Duration::from_secs(8)).await;
                arrive = true;
                continue;
            }
            Decision::NeedUser { kind, prompt } => {
                let events = match kind {
                    NeedKind::SignIn => {
                        vec![sign_in_need(ctx, &mut mem, portal, &tenant, Some(&prompt))]
                    }
                    NeedKind::Captcha => {
                        back_off(ctx, portal, &tenant, "captcha");
                        vec![need_event(ctx, kind, &prompt, None, Vec::new(), false)]
                    }
                    NeedKind::Question | NeedKind::Consent => {
                        step_needs(ctx, &o, &plan, kind, &prompt)
                    }
                    NeedKind::StepHelp => {
                        mem.help_signature = Some(sig.clone());
                        vec![need_event(ctx, kind, &prompt, None, Vec::new(), false)]
                    }
                    other => vec![need_event(ctx, other, &prompt, None, Vec::new(), false)],
                };
                if matches!(
                    kind,
                    NeedKind::Question | NeedKind::Consent | NeedKind::StepHelp
                ) {
                    mem.need_signature = Some(sig.clone());
                }
                save(&mem);
                let mut out = events;
                out.extend(extra);
                return Ok(out);
            }
            Decision::Fill(acts) if acts.is_empty() => {
                if o.busy {
                    let since = *busy_since.get_or_insert_with(Instant::now);
                    if since.elapsed() > BUSY_STALE {
                        sessions::mark_stale(ctx, portal, &tenant);
                        busy_since = None;
                        if mem.reloaded {
                            extra.insert(0, sign_in_need(ctx, &mut mem, portal, &tenant, None));
                            save(&mem);
                            return Ok(extra);
                        }
                        mem.reloaded = true;
                        rl.log_line(
                            ctx,
                            &app.id,
                            "fill",
                            "The step stayed busy; the session may be stale. Reloading it once.",
                        )
                        .await;
                        let here = if o.url.is_empty() {
                            apply.clone()
                        } else {
                            o.url.clone()
                        };
                        let _ = b.open(&app.id, &here).await;
                        let _ = b.set_gate_policy(&tab, policy.clone()).await;
                        arrive = true;
                        continue;
                    }
                } else {
                    busy_since = None;
                }
                tokio::time::sleep(Duration::from_millis(400)).await;
                continue;
            }
            d @ (Decision::Fill(_) | Decision::Correct(_)) => {
                let (acts, correcting) = match d {
                    Decision::Correct(a) => (a, true),
                    Decision::Fill(a) => (a, false),
                    _ => (Vec::new(), false),
                };
                let wanted = acts.len();
                let acts = match fit_actions(&o, acts, app, &mem) {
                    Ok(a) => a,
                    Err(f) => {
                        mem.need_signature = Some(sig.clone());
                        save(&mem);
                        extra.insert(0, stubborn_need(ctx, &f, &tenant));
                        return Ok(extra);
                    }
                };
                if acts.is_empty() && wanted > 0 {
                    // Everything asked for is already on the page as the page writes it, but
                    // the plan still differs: the step is the user's after a few reads.
                    noop_fills += 1;
                    if noop_fills > 3 {
                        mem.help_signature = Some(sig.clone());
                        save(&mem);
                        extra.insert(
                            0,
                            need_event(
                                ctx,
                                NeedKind::StepHelp,
                                "Nostavio could not settle a field on this step. Check it and press the step's button yourself.",
                                None,
                                Vec::new(),
                                false,
                            ),
                        );
                        return Ok(extra);
                    }
                }
                busy_since = None;
                match apply_actions(
                    ctx,
                    app,
                    &tab,
                    p,
                    &o,
                    &acts,
                    &mut mem,
                    &mut jitter,
                    &resume,
                    None,
                )
                .await
                {
                    Applied::Stubborn(f) => {
                        mem.need_signature = Some(sig.clone());
                        save(&mem);
                        extra.insert(0, stubborn_need(ctx, &f, &tenant));
                        return Ok(extra);
                    }
                    Applied::NoFile(what) => {
                        save(&mem);
                        extra.insert(
                            0,
                            need_event(
                                ctx,
                                NeedKind::StepHelp,
                                &format!("Attach your {what} on this step yourself, then press its button."),
                                None,
                                Vec::new(),
                                false,
                            ),
                        );
                        return Ok(extra);
                    }
                    Applied::Done => {}
                }
                if correcting {
                    mem.state.corrected = true;
                    mem.state.advanced_from = None;
                }
                mem.state.reread_needed = true;
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
            Decision::AskAgent { fields } => {
                // Round 7: the narrowed task: each field by its ref, under a label it can
                // report (`(no label) <ref>` when the step shows none code can read).
                let targets: Vec<nv_agent::tasks::FieldTarget> = fields
                    .iter()
                    .filter_map(|r| o.fields.iter().find(|f| &f.field_ref == r))
                    .map(|f| nv_agent::tasks::FieldTarget {
                        label: if readable(f) {
                            plan_label(f)
                        } else {
                            nv_agent::tasks::unlabelled(&f.field_ref)
                        },
                        field_ref: f.field_ref.clone(),
                        value: None,
                        options: f.options.clone(),
                    })
                    .collect();
                let labels: Vec<String> = targets.iter().map(|t| t.label.clone()).collect();
                if mem.agent_ran.contains(&sig) || labels.is_empty() {
                    mem.need_signature = Some(sig.clone());
                    save(&mem);
                    let mut out: Vec<AppEvent> = o
                        .fields
                        .iter()
                        .filter(|f| fields.contains(&f.field_ref))
                        .map(|f| {
                            if !readable(f) {
                                return unreadable_need(ctx);
                            }
                            let l = plan_label(f);
                            need_event(
                                ctx,
                                NeedKind::Question,
                                &l,
                                Some(l.clone()),
                                f.options.clone(),
                                f.required,
                            )
                        })
                        .collect();
                    if out.is_empty() {
                        out.push(need_event(
                            ctx,
                            NeedKind::StepHelp,
                            "Nostavio could not place a field on this step. Fill it yourself, then press the step's button.",
                            None,
                            Vec::new(),
                            false,
                        ));
                    }
                    out.extend(extra);
                    return Ok(out);
                }
                mem.agent_ran.push(sig.clone());
                save(&mem);
                rl.log_line(
                    ctx,
                    &app.id,
                    "agent",
                    &format!(
                        "Asked the agent about {} field{} on this step.",
                        labels.len(),
                        if labels.len() == 1 { "" } else { "s" }
                    ),
                )
                .await;
                let kind = classify_step(p, &o);
                let r =
                    crate::run::agent::wizard_fill_agent(ctx, app, targets, kind, &tenant).await;
                extra.extend(r.usage);
                if !r.left.is_empty() {
                    mem.need_signature = Some(sig.clone());
                    save(&mem);
                    let mut out: Vec<AppEvent> = r
                        .left
                        .iter()
                        .map(|l| {
                            if l.starts_with("(no label)") {
                                return unreadable_need(ctx);
                            }
                            let options = o
                                .fields
                                .iter()
                                .find(|f| same_label(&plan_label(f), l))
                                .map(|f| f.options.clone())
                                .unwrap_or_default();
                            need_event(ctx, NeedKind::Question, l, Some(l.clone()), options, true)
                        })
                        .collect();
                    out.extend(extra);
                    return Ok(out);
                }
                keep_answers(&mut mem, r.answers);
                mem.state.reread_needed = true;
                continue;
            }
            Decision::Advance { control_ref } => {
                let progress = progress_of(p, &o, mem.state.steps_done, &tenant);
                let answers = finish_answers(&mut mem, step_answers(&o, &plan));
                match advance(ctx, &tab, p, &o, &control_ref, &mut jitter).await {
                    Pressed::Next => {
                        mem.state.steps_done = mem.state.steps_done.saturating_add(1);
                        mem.state.advanced_from = Some(cur_sig.clone());
                        mem.blocked = 0;
                        save(&mem);
                        let step = progress.step;
                        apply_step(ctx, app, progress, answers).await;
                        hold(ctx, &app.id, &format!("after_step:{step}")).await;
                        arrive = true;
                        continue;
                    }
                    Pressed::Stayed => {
                        mem.state.advanced_from = Some(sig.clone());
                        keep_answers(&mut mem, answers);
                        continue;
                    }
                    Pressed::Blocked => {
                        mem.blocked += 1;
                        rl.log_line(
                            ctx,
                            &app.id,
                            "gate",
                            "The submit gate held this step's save.",
                        )
                        .await;
                        if mem.blocked >= 2 {
                            mem.help_signature = Some(sig.clone());
                            save(&mem);
                            extra.insert(
                                0,
                                need_event(
                                    ctx,
                                    NeedKind::StepHelp,
                                    "The submit gate held this step's save twice. Take over the tab and press the step's button yourself.",
                                    None,
                                    Vec::new(),
                                    false,
                                ),
                            );
                            return Ok(extra);
                        }
                        keep_answers(&mut mem, answers);
                        continue;
                    }
                    Pressed::Moved(e) => {
                        keep_answers(&mut mem, answers);
                        save(&mem);
                        let mut out: Vec<AppEvent> =
                            site::moved(ctx, &app.id, &e).into_iter().collect();
                        out.extend(extra);
                        return Ok(out);
                    }
                    Pressed::Failed(why) => {
                        mem.help_signature = Some(sig.clone());
                        save(&mem);
                        extra.insert(
                            0,
                            need_event(
                                ctx,
                                NeedKind::StepHelp,
                                &format!("Nostavio could not continue from this step ({why}). Press its button yourself."),
                                None,
                                Vec::new(),
                                false,
                            ),
                        );
                        return Ok(extra);
                    }
                }
            }
            Decision::ReadyForSubmit { .. } => {
                let progress = progress_of(p, &o, mem.state.steps_done, &tenant);
                let answers = finish_answers(&mut mem, step_answers(&o, &plan));
                let digest = review_digest(ctx, &tab).await.unwrap_or_default();
                if let Ok(store) = ctx.store() {
                    let _ = store.kv_set(&format!("{REVIEW_KEY}{}", app.id), &digest);
                }
                save(&mem);
                apply_step(ctx, app, progress, Vec::new()).await;
                rl.log_line(
                    ctx,
                    &app.id,
                    "fill",
                    "Reached the review step; nothing is submitted until you approve.",
                )
                .await;
                hold(ctx, &app.id, "review_reached").await;
                let mut out = vec![AppEvent::FormFilled {
                    answers,
                    unknown_fields: Vec::new(),
                }];
                out.extend(extra);
                return Ok(out);
            }
            Decision::Stuck { reason } => {
                save(&mem);
                let mut out = vec![AppEvent::Stop {
                    reason: format!("Stopped on a step: {reason}"),
                }];
                out.extend(extra);
                return Ok(out);
            }
        }
    }
    mem.help_signature = Some(cur_sig);
    save(&mem);
    let mut out = vec![need_event(
        ctx,
        NeedKind::StepHelp,
        "Nostavio could not finish this step. Finish it yourself and press its button.",
        None,
        Vec::new(),
        false,
    )];
    out.extend(extra);
    Ok(out)
}

/// One debug line per decision: the step's progress, the decision's kind and the labels (or
/// control labels) it is about. Never a value.
fn trace_decision(app_id: &str, o: &StepOutline, d: &Decision) {
    let label = |r: &str| {
        o.fields
            .iter()
            .find(|f| f.field_ref == r)
            .map(|f| {
                let row = f.row.map(|n| format!("#{n}")).unwrap_or_default();
                format!("{}{row}", f.label)
            })
            .or_else(|| {
                o.controls
                    .iter()
                    .find(|c| c.field_ref == r)
                    .map(|c| format!("[{}]", c.label))
            })
            .unwrap_or_else(|| "?".into())
    };
    let what = match d {
        Decision::Fill(a) | Decision::Correct(a) => {
            let refs: Vec<String> = a
                .iter()
                .map(|x| match x {
                    FieldAction::Set { field_ref, .. } => format!("set {}", label(field_ref)),
                    FieldAction::Upload { field_ref, .. } => format!("upload {}", label(field_ref)),
                    FieldAction::Click { field_ref } => format!("click {}", label(field_ref)),
                })
                .collect();
            format!(
                "{} {}",
                if matches!(d, Decision::Correct(_)) {
                    "correct"
                } else {
                    "fill"
                },
                refs.join(", ")
            )
        }
        Decision::AskAgent { fields } => format!(
            "agent {}",
            fields
                .iter()
                .map(|f| label(f))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Decision::NeedUser { kind, .. } => format!("need {kind:?}"),
        Decision::Advance { control_ref } => format!("advance {}", label(control_ref)),
        Decision::ReadyForSubmit { control_ref } => format!("ready {}", label(control_ref)),
        Decision::Reload => "reload".into(),
        Decision::AlreadyApplied { .. } => "already applied".into(),
        Decision::Confirmed { .. } => "confirmed".into(),
        Decision::Stuck { .. } => "stuck".into(),
    };
    tracing::debug!(app = %app_id, progress = ?o.progress, busy = o.busy, errors = o.errors.len(), "wizard: {what}");
}

/// Keep answers placed on the current step until the step is finished (one per label).
fn keep_answers(mem: &mut WizardMem, answers: Vec<Answer>) {
    for a in answers {
        if !mem
            .agent_answers
            .iter()
            .any(|x| same_label(&x.question, &a.question))
        {
            mem.agent_answers.push(a);
        }
    }
}

/// This step's answers: what the page holds as planned, plus what the agent placed on it.
fn finish_answers(mem: &mut WizardMem, mut answers: Vec<Answer>) -> Vec<Answer> {
    for a in std::mem::take(&mut mem.agent_answers) {
        if !answers.iter().any(|x| same_label(&x.question, &a.question)) {
            answers.push(a);
        }
    }
    answers
}

/// Apply `StepFilled` now (durable per step).
async fn apply_step(
    ctx: &Arc<HostCtx>,
    app: &Application,
    progress: WizardProgress,
    answers: Vec<Answer>,
) {
    if let Err(e) = ctx
        .services
        .runloop
        .apply_id(ctx, &app.id, AppEvent::StepFilled { progress, answers })
        .await
    {
        tracing::warn!(app = %app.id, "recording a finished step: {}", e.message);
    }
}

/// The sign-in need, naming the company site and the ask. A second one in one run backs the
/// company site off for the day.
fn sign_in_need(
    ctx: &Arc<HostCtx>,
    mem: &mut WizardMem,
    portal: Portal,
    tenant: &str,
    prompt: Option<&str>,
) -> AppEvent {
    mem.state.sign_in_asks = mem.state.sign_in_asks.saturating_add(1);
    if mem.state.sign_in_asks >= 2 {
        back_off(ctx, portal, tenant, "a second sign-in in one run");
    }
    mem.reloaded = false;
    let site = if tenant.is_empty() {
        "the company site".to_string()
    } else {
        tenant.to_string()
    };
    let text = prompt
        .map(str::to_string)
        .unwrap_or_else(|| format!("Sign in again to {site}: the session expired."));
    need_event(ctx, NeedKind::SignIn, &text, None, Vec::new(), false)
}

/// A value that did not take after three tries: the user answers it (its options, when any).
fn stubborn_need(ctx: &Arc<HostCtx>, f: &StepField, tenant: &str) -> AppEvent {
    let label = plan_label(f);
    if f.kind == StepFieldKind::File {
        return need_event(
            ctx,
            NeedKind::StepHelp,
            &format!(
                "The file for \"{label}\" did not attach on {tenant}. Attach it yourself, then press the step's button."
            ),
            None,
            Vec::new(),
            false,
        );
    }
    need_event(
        ctx,
        NeedKind::Question,
        &label,
        Some(label.clone()),
        f.options.clone(),
        f.required,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_recognised_in_the_shapes_a_date_input_takes() {
        assert!(looks_like_date("2026-12-06"));
        assert!(looks_like_date("12/06/2026"));
        assert!(!looks_like_date("Two weeks after an offer"));
        assert!(!looks_like_date("2026-12-6"));
        assert!(!looks_like_date(""));
    }

    /// Live walkthrough (iCIMS-like replica, `When can you start?` on an `<input type=date>`):
    /// the start rule's phrase was planned for a date input, which never took it, so the user was
    /// asked. The date input gets the rule's date.
    #[test]
    fn a_date_input_without_date_in_its_label_gets_the_start_date() {
        let demo = nv_core::demo::workspace();
        let ws = demo.view;
        assert!(
            ws.profile.start_rule.is_some(),
            "the demo bank has a start rule"
        );
        let field = |r: &str, label: &str, kind: StepFieldKind| StepField {
            field_ref: r.into(),
            label: label.into(),
            kind,
            required: true,
            ..StepField::default()
        };
        let o = StepOutline {
            fields: vec![
                field("start", "When can you start?", StepFieldKind::Date),
                field("notice", "When can you start?", StepFieldKind::Text),
            ],
            ..StepOutline::default()
        };
        let target = Target {
            company: "Glasswing Analytics".into(),
            location: "Tacoma, WA".into(),
            ..Target::default()
        };
        let how = PlanFor {
            mode: nv_core::AnswerMode::SemiManual,
            today: nv_core::Timestamp::parse("2026-11-22").expect("a date"),
            synonyms: &[],
            direct: None,
        };
        let app = Application::default();
        let plan = step_plan(
            &ws,
            &target,
            &nv_core::ResumeVersion::default(),
            &how,
            &o,
            &app,
        );
        let row = |id: &str| plan.rows.iter().find(|r| r.id == id).expect("a row");
        assert!(
            looks_like_date(&row("start").value),
            "{:?}",
            row("start").value
        );
        assert_eq!(row("start").label, "When can you start?");
        assert_eq!(row("start").state, RowState::Ready);
        // A text box keeps the phrase.
        assert!(!looks_like_date(&row("notice").value));
        assert!(!row("notice").value.is_empty());
    }
}
