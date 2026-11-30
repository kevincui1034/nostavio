//! `FillForm`: open the application's tab, read the form, plan the fill with
//! `nv_core::build_fill_plan`, fill by code (`fill_known` by field name on Greenhouse and Lever,
//! `set_field` by ref elsewhere), upload the résumé (and the assembled letter where the form has
//! a slot), read back, and report `FormFilled`.
//!
//! Fields the plan marks needs-you become `Question` needs with the form's own options; a
//! required consent becomes a `Consent` need; a sign-in wall or a CAPTCHA becomes a `SignIn` or
//! `Captcha` need (the host never types a password and never creates an account). Fields with
//! unfamiliar wording, and fields code could not place, go to the agent.
//!
//! Written (narrative) questions with no library answer: in `AnswerMode::Automatic` the
//! `NarrativeAnswer` task drafts one from the user's own cover points, self-introduction and the
//! selected version's facts (`run::agent::narrative_answer`), checked by
//! `check_narrative_answer`, placed with `Confidence::Low` and listed in the log; when it cannot,
//! the user is asked. In `SemiManual` the user is always asked. Fact questions are never
//! answered by AI in any mode.

use std::sync::Arc;

use nv_agent::tasks::FieldTarget;
use nv_browser::{FieldKind, FillValue, FormField, FormOutline, TabId};
use nv_core::answers::{CONSENT_TICKED, LEFT_UNTICKED};
use nv_core::{
    AppEvent, Application, FillRow, FillSection, FormQuestion, FormQuestionType, Need, NeedKind,
    Portal, RowSource, RowState, Target,
};

use crate::ctx::HostCtx;
use crate::run::site;
use crate::run::tailor::{
    apply_url, prepared, template_ref, upload_letter_path, upload_resume_path,
};
use crate::run::util::new_id;

/// The most times one application's form is filled before the host gives up on it.
pub const MAX_FILLS: u32 = 8;

/// Portals with a known-form filler and known submit endpoints.
pub fn has_known_filler(p: Portal) -> bool {
    matches!(p, Portal::Greenhouse | Portal::Lever)
}

/// The form question kind for a page field.
pub fn question_kind(kind: FieldKind, has_options: bool) -> FormQuestionType {
    match kind {
        FieldKind::Text | FieldKind::Other => FormQuestionType::Text,
        FieldKind::Textarea => FormQuestionType::Longtext,
        FieldKind::Select | FieldKind::Radio => FormQuestionType::Select,
        FieldKind::Checkbox if has_options => FormQuestionType::Multiselect,
        FieldKind::Checkbox => FormQuestionType::Boolean,
        FieldKind::File => FormQuestionType::File,
    }
}

fn norm_label(s: &str) -> String {
    s.trim()
        .trim_end_matches(['*', ':', '?'])
        .trim()
        .to_lowercase()
}

/// The page field a planned row fills: by ref, by name, or by Greenhouse's API name.
fn field_for<'a>(outline: &'a FormOutline, row: &FillRow, by_ref: bool) -> Option<&'a FormField> {
    let inputs = || outline.fields.iter().filter(|f| f.kind != FieldKind::Other);
    if by_ref {
        return inputs().find(|f| f.field_ref == row.id);
    }
    inputs()
        .find(|f| f.name == row.id)
        .or_else(|| {
            inputs().find(|f| {
                f.name == format!("job_application[{}]", row.id)
                    || f.name.trim_end_matches("[]") == row.id
            })
        })
        .or_else(|| inputs().find(|f| norm_label(&f.label) == norm_label(&row.label)))
}

/// A sign-in wall: a password field on the page.
fn sign_in_wall(outline: &FormOutline) -> bool {
    outline.fields.iter().any(|f| {
        let s = format!("{} {}", f.label, f.name).to_lowercase();
        f.kind == FieldKind::Text && (s.contains("password") || s.contains("passcode"))
    })
}

/// A CAPTCHA in the outline (a field or button naming one).
fn captcha_in_outline(outline: &FormOutline) -> bool {
    outline.fields.iter().any(|f| {
        let s = format!("{} {}", f.label, f.name).to_lowercase();
        s.contains("captcha") || s.contains("verify you are human") || s.contains("i'm not a robot")
    })
}

/// A visible CAPTCHA challenge frame (reCAPTCHA checkbox or challenge, hCaptcha, Turnstile),
/// from `Browser::page_text`. Greenhouse's invisible reCAPTCHA has no visible frame and does
/// not count.
async fn captcha_frame(ctx: &Arc<HostCtx>, tab: &TabId) -> bool {
    ctx.deps
        .browser
        .page_text(tab)
        .await
        .map(|p| p.captcha)
        .unwrap_or(false)
}

fn need(
    ctx: &Arc<HostCtx>,
    kind: NeedKind,
    prompt: String,
    label: Option<String>,
    options: Vec<String>,
    required: bool,
) -> AppEvent {
    AppEvent::NeedRaised {
        need: Need {
            id: new_id("need"),
            kind,
            prompt,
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

/// Round 7: the question need for a row the plan could not answer, asked directly: the form's
/// own label and options, the suggestion when the plan has one (always one of the options),
/// and where `Remember this` keeps the answer.
pub fn question_need(ctx: &Arc<HostCtx>, row: &FillRow, options: Vec<String>) -> AppEvent {
    let mut ev = need(
        ctx,
        NeedKind::Question,
        row.label.clone(),
        Some(row.label.clone()),
        options,
        row.required,
    );
    if let AppEvent::NeedRaised { need } = &mut ev {
        need.suggestion = row
            .suggestion
            .clone()
            .filter(|s| need.options.is_empty() || need.options.iter().any(|o| o == s));
        need.remember = row.remember.clone();
    }
    ev
}

/// Round 7: a field the host hands over (to the agent, or to the user in the takeover view):
/// one whose label it could not read, or one it could not set after its own retries.
fn target_of(f: Option<&FormField>, label: &str, value: Option<String>) -> FieldTarget {
    let readable = nv_core::direct::readable_label(label);
    FieldTarget {
        label: match f {
            Some(f) if !readable => nv_agent::tasks::unlabelled(&f.field_ref),
            _ => label.to_string(),
        },
        field_ref: f.map(|f| f.field_ref.clone()).unwrap_or_default(),
        value,
        options: f.map(|f| f.options.clone()).unwrap_or_default(),
    }
}

/// Round 7: the need for a field nobody could place by code or by the agent: the user fills it
/// in the takeover view, then presses `Done` (the fill runs again and reads it).
pub fn takeover_need(ctx: &Arc<HostCtx>, label: &str) -> AppEvent {
    let prompt = if label.starts_with("(no label)") || !nv_core::direct::readable_label(label) {
        "A required field on this form has no label Nostavio can read. Fill this one yourself in the takeover view, then press Done.".to_string()
    } else {
        format!(
            "Nostavio could not set \"{}\". Fill this one yourself in the takeover view, then press Done.",
            crate::run::confirm::short(label.trim(), 120)
        )
    };
    need(ctx, NeedKind::StepHelp, prompt, None, Vec::new(), false)
}

/// A written question with no recorded answer (automatic mode drafts these).
fn narrative(row: &FillRow, kind: FormQuestionType) -> bool {
    row.state == RowState::NeedsYou
        && row.section == FillSection::Questions
        && row.source == RowSource::None
        && kind == FormQuestionType::Longtext
}

/// The value to put on the page for a planned answer.
fn page_value(row: &FillRow, field: Option<&FormField>) -> String {
    let v = row.value.trim();
    let is_box = field.is_some_and(|f| f.kind == FieldKind::Checkbox && f.options.is_empty());
    if v == CONSENT_TICKED || (is_box && v.eq_ignore_ascii_case(nv_core::CONSENT_AGREE)) {
        "true".to_string()
    } else {
        v.to_string()
    }
}

fn value_matches(page: &str, wanted: &str, kind: FieldKind) -> bool {
    let (p, w) = (page.trim(), wanted.trim());
    match kind {
        FieldKind::Checkbox => {
            let truthy = |s: &str| {
                matches!(
                    s.to_lowercase().as_str(),
                    "true" | "yes" | "on" | "1" | "checked"
                )
            };
            truthy(p) == truthy(w) || p.eq_ignore_ascii_case(w)
        }
        FieldKind::File => p.split(" | ").any(|n| n == w),
        _ => p.replace("\r\n", "\n") == w.replace("\r\n", "\n") || p.eq_ignore_ascii_case(w),
    }
}

/// `FillForm`. A portal family with a wizard (Workday, the vendor careers sites, iCIMS...) goes
/// to the round-3 driver (`run::wizard`); every other form takes the single-page path below,
/// unchanged.
pub async fn fill_form(ctx: &Arc<HostCtx>, app: &Application, version_id: &str) -> Vec<AppEvent> {
    if crate::run::wizard::is_wizard(app) {
        return crate::run::wizard::fill_wizard(ctx, app, version_id).await;
    }
    match fill_inner(ctx, app, version_id, false).await {
        Ok(events) => events,
        Err(reason) => {
            crate::run::note_failure(ctx, app);
            vec![AppEvent::Stop { reason }]
        }
    }
}

/// The single-page fill. `refill`: the rule pass of [`refill_as_approved`] (code only: no agent,
/// no drafted answer, no question asked, nothing recorded on the application; the letter already
/// written is uploaded as it is): it reports `FormFilled` with what it placed whatever is left.
async fn fill_inner(
    ctx: &Arc<HostCtx>,
    app: &Application,
    version_id: &str,
    refill: bool,
) -> Result<Vec<AppEvent>, String> {
    let rl = &ctx.services.runloop;
    if !refill && rl.count_fill(&app.id) > MAX_FILLS {
        return Err(format!(
            "The form kept needing another pass; stopped after {MAX_FILLS} tries. Fill it by taking over the tab."
        ));
    }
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
    let url = apply_url(app, posting.as_ref());
    let mut tab = rl
        .ensure_tab(ctx, app, &url)
        .await
        .map_err(|e| format!("Could not open the application form: {e}"))?;
    let b = &ctx.deps.browser;
    // Round 8 (B3): off the posting's site nothing is read or typed; the run waits with one
    // need, and goes on once the tab is back (`run::site`).
    let away = |e: &nv_browser::BrowserError| -> Option<Result<Vec<AppEvent>, String>> {
        site::off_site(e)?;
        Some(if refill {
            Err("the form is not on the posting's site".to_string())
        } else {
            Ok(site::moved(ctx, &app.id, e).into_iter().collect())
        })
    };
    if let Err(e) = b.site_check(&tab).await
        && let Some(r) = away(&e)
    {
        return r;
    }

    // The form, once it has fields (a page may still be rendering). A tab that vanished with
    // its browser is opened again, once.
    let mut outline = FormOutline::default();
    let mut reopened = false;
    for attempt in 0..6 {
        outline = match b.read_form(&tab).await {
            Ok(o) => o,
            Err(nv_browser::BrowserError::NoSuchTab) if !reopened => {
                reopened = true;
                rl.forget_tab(&app.id);
                tab = rl
                    .ensure_tab(ctx, app, &url)
                    .await
                    .map_err(|e| format!("Could not open the application form: {e}"))?;
                match b.read_form(&tab).await {
                    Ok(o) => o,
                    Err(e) => {
                        if let Some(r) = away(&e) {
                            return r;
                        }
                        return Err(format!("Could not read the application form: {e}"));
                    }
                }
            }
            Err(e) => {
                if let Some(r) = away(&e) {
                    return r;
                }
                return Err(format!("Could not read the application form: {e}"));
            }
        };
        if outline.fields.iter().any(|f| f.kind != FieldKind::Other) || attempt == 5 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    }

    // Walls first: nothing is typed on a sign-in or CAPTCHA page.
    if refill && (sign_in_wall(&outline) || captcha_in_outline(&outline)) {
        return Err("the form now asks for a sign-in or shows a CAPTCHA".into());
    }
    if sign_in_wall(&outline) {
        return Ok(vec![need(
            ctx,
            NeedKind::SignIn,
            "This site asks you to sign in or create an account. Take over the tab and do it yourself; Nostavio never types a password or creates an account.".into(),
            None,
            Vec::new(),
            false,
        )]);
    }
    if captcha_in_outline(&outline) || captcha_frame(ctx, &tab).await {
        return Ok(vec![need(
            ctx,
            NeedKind::Captcha,
            "The form shows a CAPTCHA. Take over the tab and solve it.".into(),
            None,
            Vec::new(),
            false,
        )]);
    }

    // The user took the tab over: stop here; the hand back runs the fill again.
    let paused = || {
        let p = rl.is_paused(&app.id);
        if p {
            rl.interrupt(
                &app.id,
                nv_core::Effect::FillForm {
                    version_id: version_id.to_string(),
                },
            );
        }
        p
    };
    if paused() {
        return Ok(Vec::new());
    }
    let portal = app.posting.portal;
    let by_name = has_known_filler(portal);
    let use_api_questions = portal == Portal::Greenhouse && !target.form_questions.is_empty();
    // Round 7: a field found only on the page is turned into a question (its label, kind,
    // options, required) and planned like a published one; a required, empty field whose label
    // cannot be read is the agent's (or the user's, in the takeover view).
    let mut unreadable: Vec<FormField> = Vec::new();
    let mut page_question = |f: &FormField| -> Option<FormQuestion> {
        let kind = question_kind(f.kind, !f.options.is_empty());
        if kind == FormQuestionType::File {
            return Some(FormQuestion {
                id: f.field_ref.clone(),
                label: f.label.clone(),
                required: f.required,
                kind,
                options: Vec::new(),
            });
        }
        let q = nv_core::direct::question_from_page(
            &f.field_ref,
            &f.label,
            f.required,
            kind,
            &f.options,
        );
        if q.is_none() && f.required && f.value.trim().is_empty() {
            unreadable.push(f.clone());
        }
        q
    };
    let mut questions: Vec<FormQuestion> = if use_api_questions {
        target.form_questions.clone()
    } else {
        outline
            .fields
            .iter()
            .filter(|f| f.kind != FieldKind::Other)
            .filter_map(&mut page_question)
            .collect()
    };
    // Greenhouse: required page fields its published questions do not list, planned the same
    // way (by their page ref).
    let mut extra_refs: std::collections::HashSet<String> = std::collections::HashSet::new();
    if use_api_questions {
        let listed = Target {
            form_questions: questions.clone(),
            ..target.clone()
        };
        let listed_plan = nv_core::build_fill_plan(&ws, &listed, Some(&version), settings.answers);
        for f in &outline.fields {
            if f.kind == FieldKind::Other
                || f.kind == FieldKind::File
                || !f.required
                || !f.value.trim().is_empty()
            {
                continue;
            }
            let covered = listed_plan
                .rows
                .iter()
                .any(|r| field_for(&outline, r, false).is_some_and(|x| x.field_ref == f.field_ref));
            if !covered && let Some(q) = page_question(f) {
                extra_refs.insert(q.id.clone());
                questions.push(q);
            }
        }
    }
    let kinds: std::collections::HashMap<String, FormQuestionType> =
        questions.iter().map(|q| (q.id.clone(), q.kind)).collect();
    let form = Target {
        form_questions: questions.clone(),
        ..target.clone()
    };
    let answer_rules = crate::services::rules::answer_rules(ctx);
    let direct = nv_core::DirectAnswers {
        rules: &answer_rules,
        settings: &settings.answers_for_you,
    };
    let mut plan = nv_core::build_fill_plan_direct(
        &ws,
        &form,
        Some(&version),
        settings.answers,
        Some(ctx.now()),
        &[],
        Some(&direct),
    );
    let rows_by_ref = !use_api_questions;
    let by_ref = |row: &FillRow| rows_by_ref || extra_refs.contains(&row.id);

    // What the user already answered for this application fills its rows.
    for row in &mut plan.rows {
        if matches!(
            row.state,
            RowState::NeedsYou | RowState::Blank | RowState::Consent
        ) && let Some(a) = app.answers.iter().find(|a| {
            a.source == RowSource::User && norm_label(&a.question) == norm_label(&row.label)
        }) {
            row.value = a.answer.clone();
            row.state = RowState::Ready;
            row.source = RowSource::User;
        }
    }

    // Round 6: each use on its own agent (Claude Code when nothing else is chosen, only when it
    // is ready: as before).
    let agent_ok = crate::services::automation::usable_now(ctx, nv_core::AiUseKind::UnknownFields);
    let writer_ok =
        crate::services::automation::usable_now(ctx, nv_core::AiUseKind::WrittenAnswers);
    // Round 5: the one AI gate. `Follow` is the answer mode, as before (Automatic drafts, Ask me
    // asks the user); `Never` asks the user and says why in the log.
    let narrative_gate =
        crate::services::ai_use::gate(&settings, crate::services::ai_use::AiCall::WrittenAnswers);
    let auto_narrative = writer_ok && narrative_gate == nv_core::AiGate::Run;
    let mut narrative_held = false;
    let mut narratives: Vec<(FillRow, Option<FormField>)> = Vec::new();
    let mut needs: Vec<AppEvent> = Vec::new();
    // Round 7: the fields handed over (to the agent when AI use allows, else to the user in the
    // takeover view): whose label could not be read, or that code could not set.
    let mut handed: Vec<FieldTarget> = unreadable
        .iter()
        .map(|f| target_of(Some(f), &f.label, None))
        .collect();
    let mut placed: Vec<(FillRow, Option<FormField>)> = Vec::new();
    let mut resume_rows: Vec<FillRow> = Vec::new();
    let mut cover_rows: Vec<FillRow> = Vec::new();
    for row in &plan.rows {
        let field = field_for(&outline, row, by_ref(row)).cloned();
        let kind = kinds.get(&row.id).copied().unwrap_or_default();
        if kind == FormQuestionType::File || row.section == FillSection::Documents {
            let l = row.label.to_lowercase();
            if l.contains("cover") {
                cover_rows.push(row.clone());
            } else {
                resume_rows.push(row.clone());
            }
            continue;
        }
        match row.state {
            RowState::Ready | RowState::Review if row.value != LEFT_UNTICKED => {
                if row.to_answer().is_some() {
                    placed.push((row.clone(), field));
                }
            }
            RowState::NeedsYou => {
                if auto_narrative && narrative(row, kind) {
                    narratives.push((row.clone(), field));
                } else {
                    narrative_held |= writer_ok
                        && narrative_gate == nv_core::AiGate::Skip
                        && narrative(row, kind);
                    // The form's own options, without a placeholder (`Select ...`).
                    let options = field
                        .as_ref()
                        .map(|f| {
                            nv_core::direct::real_options(&f.options)
                                .into_iter()
                                .cloned()
                                .collect::<Vec<_>>()
                        })
                        .filter(|o| !o.is_empty())
                        .unwrap_or_else(|| {
                            questions
                                .iter()
                                .find(|q| q.id == row.id)
                                .map(|q| q.options.clone())
                                .unwrap_or_default()
                        });
                    // Round 7: asked directly, never handed to the agent.
                    needs.push(question_need(ctx, row, options));
                }
            }
            RowState::Consent if row.required || field.as_ref().is_some_and(|f| f.required) => {
                let options = field
                    .as_ref()
                    .map(|f| f.options.clone())
                    .unwrap_or_default();
                needs.push(need(
                    ctx,
                    NeedKind::Consent,
                    row.label.clone(),
                    Some(row.label.clone()),
                    options,
                    true,
                ));
            }
            _ => {}
        }
    }
    if narrative_held && !refill {
        ctx.services
            .runloop
            .log_line(
                ctx,
                &app.id,
                "aiUse",
                crate::services::ai_use::skip_sentence(nv_core::AiUseKind::WrittenAnswers),
            )
            .await;
    }

    // Place what code can.
    if paused() {
        return Ok(Vec::new());
    }
    let mut answers = Vec::new();
    if by_name {
        let mut values = Vec::new();
        let mut names: Vec<(String, FillRow, Option<FormField>)> = Vec::new();
        for (row, field) in &placed {
            let name = if use_api_questions && !extra_refs.contains(&row.id) {
                row.id.clone()
            } else {
                match field {
                    Some(f) if !f.name.is_empty() => f.name.clone(),
                    _ => {
                        handed.push(target_of(
                            field.as_ref(),
                            &row.label,
                            Some(page_value(row, field.as_ref())),
                        ));
                        continue;
                    }
                }
            };
            values.push(FillValue {
                name: name.clone(),
                value: page_value(row, field.as_ref()),
            });
            names.push((name, row.clone(), field.clone()));
        }
        if !values.is_empty() {
            let report = match b.fill_known(&tab, portal, values).await {
                Ok(r) => r,
                Err(e) => {
                    if let Some(r) = away(&e) {
                        return r;
                    }
                    return Err(format!("Could not fill the form: {e}"));
                }
            };
            for (name, row, field) in names {
                if report.verified.contains(&name) {
                    if let Some(a) = row.to_answer() {
                        answers.push(with_options(a, &questions, &row.id));
                    }
                } else if row.required {
                    let v = page_value(&row, field.as_ref());
                    handed.push(target_of(field.as_ref(), &row.label, Some(v)));
                }
            }
        }
    } else {
        let mut wanted: Vec<(String, String, FillRow)> = Vec::new();
        for (row, field) in &placed {
            let Some(f) = field else {
                if row.required {
                    handed.push(target_of(None, &row.label, Some(page_value(row, None))));
                }
                continue;
            };
            if paused() {
                return Ok(Vec::new());
            }
            let v = page_value(row, Some(f));
            match b.set_field(&tab, &f.field_ref, &v).await {
                Ok(()) => wanted.push((f.field_ref.clone(), v, row.clone())),
                Err(e) if site::off_site(&e).is_some() => {
                    if let Some(r) = away(&e) {
                        return r;
                    }
                }
                Err(e) => {
                    tracing::info!(app = %app.id, field = %f.field_ref, "value not set: {e}");
                    if row.required {
                        handed.push(target_of(Some(f), &row.label, Some(v.clone())));
                    }
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let after = match b.read_form(&tab).await {
            Ok(o) => o,
            Err(e) => {
                if let Some(r) = away(&e) {
                    return r;
                }
                return Err(format!("Could not read the form back: {e}"));
            }
        };
        for (r, v, row) in wanted {
            match after.fields.iter().find(|f| f.field_ref == r) {
                Some(f) if value_matches(&f.value, &v, f.kind) => {
                    if let Some(a) = row.to_answer() {
                        answers.push(with_options(a, &questions, &row.id));
                    }
                }
                found if row.required => handed.push(target_of(found, &row.label, Some(v))),
                _ => {}
            }
        }
    }

    // Automatic mode: draft the written answers, once the other needs are answered (a pass
    // that ends in a question keeps nothing it placed, so drafting now would be paid twice; the
    // run loop also keeps each draft for the application).
    let mut usage_events: Vec<AppEvent> = Vec::new();
    if needs.is_empty() && !refill {
        for (row, field) in &narratives {
            if paused() {
                return Ok(Vec::new());
            }
            let draft = match rl.draft_for(&app.id, &row.label) {
                Some(d) => Ok(d),
                None => {
                    match crate::run::agent::narrative_answer(
                        ctx,
                        app,
                        &row.label,
                        &ws,
                        Some(&version),
                        &settings.small_model,
                    )
                    .await
                    {
                        Ok((text, usage)) => {
                            usage_events.extend(usage);
                            rl.remember_draft(&app.id, &row.label, &text);
                            Ok(text)
                        }
                        Err(e) => Err(e),
                    }
                }
            };
            let placed_ok = match &draft {
                Ok(text) => {
                    place_one(
                        ctx,
                        &tab,
                        portal,
                        by_name,
                        use_api_questions,
                        row,
                        field.as_ref(),
                        text,
                    )
                    .await
                }
                Err(_) => false,
            };
            match draft {
                Ok(text) if placed_ok => {
                    answers.push(nv_core::Answer {
                        question: row.label.clone(),
                        answer: text.clone(),
                        words: u32::try_from(text.split_whitespace().count()).unwrap_or(u32::MAX),
                        confidence: nv_core::Confidence::Low,
                        submitted: false,
                        field_ref: field.as_ref().map(|f| f.field_ref.clone()),
                        library_id: None,
                        source: RowSource::Draft,
                        section: FillSection::Questions,
                        rule: None,
                        rule_note: None,
                        options: Vec::new(),
                    });
                    rl.log_line(
                        ctx,
                        &app.id,
                        "answer",
                        &format!(
                            "Wrote an answer to \"{}\" from your own material (automatic mode, low confidence; check it before approving).",
                            crate::run::confirm::short(row.label.trim(), 120)
                        ),
                    )
                    .await;
                }
                other => {
                    if let Err(e) = &other {
                        tracing::info!(app = %app.id, "no automatic answer: {e}");
                    }
                    needs.push(need(
                        ctx,
                        NeedKind::Question,
                        row.label.clone(),
                        Some(row.label.clone()),
                        Vec::new(),
                        row.required,
                    ));
                }
            }
        }
    }

    // The résumé.
    if paused() {
        return Ok(Vec::new());
    }
    let resume_path = upload_resume_path(ctx, app, &ws);
    if !resume_path.is_file() {
        // The copy written at render time is gone (or the name changed): write it again the
        // same way, posting keywords included, so the upload is the résumé that was shown.
        crate::run::tailor::write_upload_copy(
            ctx,
            app,
            &ws,
            &version,
            &app.overlay,
            &template_ref(ctx, &settings.template),
        )
        .await?;
    }
    let resume_name = resume_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut file_fields: Vec<&FormField> = outline
        .fields
        .iter()
        .filter(|f| f.kind == FieldKind::File)
        .collect();
    let resume_field = resume_rows
        .iter()
        .find_map(|r| field_for(&outline, r, by_ref(r)))
        .or_else(|| {
            file_fields.iter().copied().find(|f| {
                let l = format!("{} {}", f.label, f.name).to_lowercase();
                l.contains("resume")
                    || l.contains("résumé")
                    || l.contains(" cv")
                    || l.starts_with("cv")
            })
        })
        .cloned();
    if let Some(f) = &resume_field {
        if !value_matches(&f.value, &resume_name, FieldKind::File) {
            let up = match prepared(ctx, app, &resume_path) {
                Ok(file) => b.upload(&tab, &f.field_ref, file).await,
                Err(e) => Err(e),
            };
            match up {
                Ok(()) => {}
                Err(e) if site::off_site(&e).is_some() => {
                    if let Some(r) = away(&e) {
                        return r;
                    }
                }
                Err(e) => {
                    tracing::info!(app = %app.id, "résumé upload failed: {e}");
                    handed.push(target_of(Some(f), &f.label, Some("resume".into())));
                }
            }
        }
        answers.push(file_answer(&f.label, &resume_name, &f.field_ref));
        file_fields.retain(|x| x.field_ref != f.field_ref);
    } else if resume_rows.iter().any(|r| r.required) {
        handed.extend(
            resume_rows
                .iter()
                .filter(|r| r.required)
                .map(|r| target_of(None, &r.label, Some("resume".into()))),
        );
    }

    // The cover letter, where the form has a slot for one: assembled, no AI.
    let cover_field = cover_rows
        .iter()
        .find_map(|r| field_for(&outline, r, by_ref(r)))
        .or_else(|| {
            file_fields.iter().copied().find(|f| {
                format!("{} {}", f.label, f.name)
                    .to_lowercase()
                    .contains("cover")
            })
        })
        .cloned();
    let mut letter_text = None;
    if let Some(f) = &cover_field {
        // A refill uploads the letter written for the approved form (its date included).
        let written = upload_letter_path(ctx, app, &ws);
        let letter = if refill && written.is_file() {
            Ok((written, app.cover_letter.clone().unwrap_or_default()))
        } else {
            prepare_letter(ctx, app, &ws, &target, &settings.template).await
        };
        match letter {
            Ok((path, text)) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let up = if value_matches(&f.value, &name, FieldKind::File) {
                    Ok(())
                } else {
                    match prepared(ctx, app, &path) {
                        Ok(file) => b.upload(&tab, &f.field_ref, file).await,
                        Err(e) => Err(e),
                    }
                };
                if let Err(e) = &up
                    && let Some(r) = away(e)
                {
                    return r;
                }
                if let Err(e) = up {
                    tracing::info!(app = %app.id, "letter upload failed: {e}");
                    if f.required {
                        handed.push(target_of(Some(f), &f.label, Some("coverLetter".into())));
                    }
                }
                answers.push(file_answer(&f.label, &name, &f.field_ref));
                letter_text = Some(text);
            }
            Err(e) => {
                tracing::info!(app = %app.id, "no cover letter: {e}");
                if f.required {
                    handed.push(target_of(Some(f), &f.label, Some("coverLetter".into())));
                }
            }
        }
    }
    if let Some(text) = letter_text.filter(|_| !refill) {
        rl.patch(ctx, &app.id, |a| a.cover_letter = Some(text))
            .await;
    }

    if use_api_questions {
        // Required page fields still not covered (neither published nor read as a question).
        for f in &outline.fields {
            if f.kind == FieldKind::Other
                || f.kind == FieldKind::File
                || !f.required
                || !f.value.trim().is_empty()
                || handed.iter().any(|t| t.field_ref == f.field_ref)
            {
                continue;
            }
            let covered = plan.rows.iter().any(|r| {
                field_for(&outline, r, by_ref(r)).is_some_and(|x| x.field_ref == f.field_ref)
            });
            if !covered {
                handed.push(target_of(Some(f), &f.label, None));
            }
        }
    }

    if refill {
        // The rule pass of a refill: what it placed; the approved values follow by code.
        return Ok(vec![AppEvent::FormFilled {
            answers,
            unknown_fields: Vec::new(),
        }]);
    }
    // The outcome first, then the usage (a budget need must not swallow the outcome).
    if !needs.is_empty() {
        needs.extend(usage_events);
        return Ok(needs);
    }
    let mut seen = std::collections::HashSet::new();
    handed.retain(|t| seen.insert(t.label.clone()));
    if !agent_ok && !handed.is_empty() {
        // No agent can run here: the user fills each in the takeover view.
        let mut ev: Vec<AppEvent> = handed
            .iter()
            .map(|t| takeover_need(ctx, &t.label))
            .collect();
        ev.extend(usage_events);
        return Ok(ev);
    }
    log_answered_for_you(ctx, app, &answers).await;
    let unknown: Vec<String> = handed.iter().map(|t| t.label.clone()).collect();
    rl.set_agent_targets(&app.id, handed);
    let mut ev = vec![AppEvent::FormFilled {
        answers,
        unknown_fields: unknown,
    }];
    ev.extend(usage_events);
    Ok(ev)
}

/// Round 7: an answer chosen for the user carries the field's options (the submit review offers
/// the others).
fn with_options(mut a: nv_core::Answer, questions: &[FormQuestion], id: &str) -> nv_core::Answer {
    if a.source == RowSource::AnsweredForYou
        && let Some(q) = questions.iter().find(|q| q.id == id)
    {
        a.options = nv_core::direct::real_options(&q.options)
            .into_iter()
            .cloned()
            .collect();
    }
    a
}

/// Round 7 correction: at the submit of an approved single-page form, with `outline` read just
/// before the click, each answer Automatic mode chose joins the library at its scope only when
/// its field holds exactly that value (a value the user changed on the site is never saved as
/// theirs). One log line for what was kept, one per answer that was not.
pub async fn keep_standing(ctx: &Arc<HostCtx>, app: &Application, outline: &FormOutline) {
    let rl = &ctx.services.runloop;
    let mut kept = 0usize;
    for a in app
        .answers
        .iter()
        .filter(|a| a.source == RowSource::AnsweredForYou && !a.answer.trim().is_empty())
    {
        let row = FillRow {
            id: a.field_ref.clone().unwrap_or_default(),
            label: a.question.clone(),
            ..FillRow::default()
        };
        let field = field_for(outline, &row, true).or_else(|| field_for(outline, &row, false));
        let standing = field
            .is_some_and(|f| value_matches(&f.value, &page_value(&row_of(a), Some(f)), f.kind));
        if !standing {
            rl.log_line(
                ctx,
                &app.id,
                "answer",
                &format!(
                    "Did not keep \"{}\" in your saved answers: the form held another value when it was sent.",
                    crate::run::confirm::short(a.question.trim(), 120)
                ),
            )
            .await;
            continue;
        }
        let scope = crate::services::runloop::answer_scope(ctx, app, &a.question);
        match crate::services::runloop::save_answer(ctx, &a.question, &a.answer, &scope) {
            Ok(()) => kept += 1,
            Err(e) => {
                tracing::warn!(app = %app.id, "keeping an answer chosen for you: {}", e.message)
            }
        }
    }
    if kept > 0 {
        crate::run::util::publish_bank(ctx);
        rl.log_line(
            ctx,
            &app.id,
            "answer",
            &format!(
                "Kept {kept} answer{} chosen for you in your saved answers (the form sent them as chosen).",
                if kept == 1 { "" } else { "s" }
            ),
        )
        .await;
    }
}

fn row_of(a: &nv_core::Answer) -> FillRow {
    FillRow {
        value: a.answer.clone(),
        ..FillRow::default()
    }
}

/// Round 7: one log line per answer Automatic mode chose on this form (the question and the
/// rule in plain words, never the value).
pub async fn log_answered_for_you(
    ctx: &Arc<HostCtx>,
    app: &Application,
    answers: &[nv_core::Answer],
) {
    for a in answers
        .iter()
        .filter(|a| a.source == RowSource::AnsweredForYou)
    {
        // A line already written for this question on an earlier pass is not written again.
        let line = format!(
            "Answered \"{}\" for you. {}",
            crate::run::confirm::short(a.question.trim(), 120),
            a.rule_note.as_deref().unwrap_or("Automatic mode's rule.")
        );
        if app.log.iter().any(|l| l.summary == line) {
            continue;
        }
        ctx.services
            .runloop
            .log_line(ctx, &app.id, "answer", &line)
            .await;
    }
}

/// Round 7 (`apps.edit_answer`): change one answer the open form holds, before approval: the
/// field it went into (by its ref, else its name, else its label) gets `value` (on a choice
/// field, the option with that text) and is read back. Returns the value as placed. A multi-step
/// form is refused: its field sits on an earlier step.
pub async fn edit_on_page(
    ctx: &Arc<HostCtx>,
    app: &Application,
    answer: &nv_core::Answer,
    value: &str,
) -> Result<String, String> {
    if crate::run::wizard::is_wizard(app) {
        return Err("On this site the answer sits on an earlier step. Take over the tab to change it there.".into());
    }
    let tab = ctx
        .services
        .runloop
        .tab_for(&app.id)
        .ok_or_else(|| "The form is not open any more.".to_string())?;
    let b = &ctx.deps.browser;
    let outline = b
        .read_form(&tab)
        .await
        .map_err(|e| format!("Could not read the form: {e}"))?;
    let row = FillRow {
        id: answer.field_ref.clone().unwrap_or_default(),
        label: answer.question.clone(),
        value: value.to_string(),
        state: RowState::Ready,
        required: true,
        ..FillRow::default()
    };
    let field = field_for(&outline, &row, true)
        .or_else(|| field_for(&outline, &row, false))
        .cloned()
        .ok_or_else(|| "That field is not on the form any more.".to_string())?;
    let value = if field.options.is_empty() {
        value.to_string()
    } else {
        field
            .options
            .iter()
            .find(|o| o.trim().eq_ignore_ascii_case(value.trim()))
            .cloned()
            .ok_or_else(|| "That is not one of the form's options.".to_string())?
    };
    let portal = app.posting.portal;
    let by_name = has_known_filler(portal) && !field.name.is_empty();
    let row = FillRow {
        id: field.field_ref.clone(),
        value: value.clone(),
        ..row
    };
    if place_one(
        ctx,
        &tab,
        portal,
        by_name,
        false,
        &row,
        Some(&field),
        &value,
    )
    .await
    {
        Ok(value)
    } else {
        Err("The form did not take that value. Take over the tab to set it.".into())
    }
}

/// After a host restart, at the approved submit of a single-page form whose tab is gone: open
/// the form and fill it again to match the approved application EXACTLY, by code only (no agent
/// call, no question). The rule pass runs first ([`fill_inner`] in refill mode); then every stored
/// answer that has a field and a value is set by code (the option with that exact text on a
/// choice field, the text itself elsewhere, the stored file on an upload), overriding the rule
/// pass where they differ; then the whole form is read back and compared with what was approved.
/// `Ok` (the tab) only on an exact match; otherwise the labels of the fields that differ (no
/// values), and nothing may be sent.
pub async fn refill_as_approved(
    ctx: &Arc<HostCtx>,
    app: &Application,
) -> Result<TabId, Vec<String>> {
    let Some(version) = app.version_id.clone() else {
        return Err(vec!["(the résumé version is missing)".into()]);
    };
    let rule = match fill_inner(ctx, app, &version, true).await {
        Ok(events) => events.into_iter().find_map(|e| match e {
            AppEvent::FormFilled { answers, .. } => Some(answers),
            _ => None,
        }),
        Err(why) => {
            tracing::info!(app = %app.id, "the refill's rule pass failed: {why}");
            return Err(vec![format!("({why})")]);
        }
    };
    let Some(rule) = rule else {
        return Err(vec!["(the refill was interrupted)".into()]);
    };
    let Some(tab) = ctx.services.runloop.tab_for(&app.id) else {
        return Err(vec!["(the form's tab closed)".into()]);
    };
    let differ = set_as_approved(ctx, app, &tab, &rule).await;
    if differ.is_empty() {
        Ok(tab)
    } else {
        Err(differ)
    }
}

/// The page field a stored answer went into: by its ref, else by its name, else by its label.
fn field_of_answer<'a>(outline: &'a FormOutline, a: &nv_core::Answer) -> Option<&'a FormField> {
    let row = FillRow {
        id: a.field_ref.clone().unwrap_or_default(),
        label: a.question.clone(),
        ..FillRow::default()
    };
    let by_ref = (!row.id.is_empty())
        .then(|| field_for(outline, &row, true))
        .flatten();
    by_ref.or_else(|| field_for(outline, &row, false))
}

/// Add `label` to the refill's differences, once.
fn note(differ: &mut Vec<String>, label: String) {
    if !differ.contains(&label) {
        differ.push(label);
    }
}

/// A field's label for the refill's log line (never its value).
fn field_name_for_log(f: &FormField) -> String {
    if nv_core::direct::readable_label(&f.label) {
        crate::run::confirm::short(f.label.trim(), 80)
    } else {
        nv_agent::tasks::unlabelled(&f.field_ref)
    }
}

/// The refill's exact pass (see [`refill_as_approved`]): the labels that differ, empty on an
/// exact match.
async fn set_as_approved(
    ctx: &Arc<HostCtx>,
    app: &Application,
    tab: &TabId,
    rule: &[nv_core::Answer],
) -> Vec<String> {
    let b = &ctx.deps.browser;
    let mut differ: Vec<String> = Vec::new();
    let outline = match b.read_form(tab).await {
        Ok(o) => o,
        Err(e) => return vec![format!("(the form could not be read: {e})")],
    };
    let ws = ctx
        .store()
        .ok()
        .and_then(|s| s.workspace_view().ok())
        .unwrap_or_default();
    let resume = upload_resume_path(ctx, app, &ws);
    let letter = upload_letter_path(ctx, app, &ws);
    let file_name = |p: &std::path::Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    // (field ref, its label for the log, the value the approval holds).
    let mut wanted: Vec<(String, String, String)> = Vec::new();
    for a in app.answers.iter().filter(|a| !a.answer.trim().is_empty()) {
        let Some(f) = field_of_answer(&outline, a).cloned() else {
            if a.field_ref.is_some() {
                note(
                    &mut differ,
                    crate::run::confirm::short(a.question.trim(), 80),
                );
            }
            continue;
        };
        let label = field_name_for_log(&f);
        if wanted.iter().any(|(r, _, _)| *r == f.field_ref) {
            // Two approved answers for one field: they must agree.
            let v = page_value(&row_of(a), Some(&f));
            if !wanted
                .iter()
                .any(|(r, _, w)| *r == f.field_ref && value_matches(w, &v, f.kind))
            {
                note(&mut differ, label);
            }
            continue;
        }
        if f.kind == FieldKind::File {
            let name = a.answer.trim();
            let path = if name == file_name(&resume) {
                resume.clone()
            } else if name == file_name(&letter) {
                letter.clone()
            } else {
                note(&mut differ, label);
                continue;
            };
            if !value_matches(&f.value, name, FieldKind::File) {
                if !path.is_file() {
                    note(&mut differ, label);
                    continue;
                }
                let up = match prepared(ctx, app, &path) {
                    Ok(file) => b.upload(tab, &f.field_ref, file).await,
                    Err(e) => Err(e),
                };
                if let Err(e) = up {
                    tracing::info!(app = %app.id, field = %f.field_ref, "refill upload failed: {e}");
                }
            }
            wanted.push((f.field_ref.clone(), label, name.to_string()));
            continue;
        }
        let mut v = page_value(&row_of(a), Some(&f));
        if matches!(f.kind, FieldKind::Select | FieldKind::Radio) && !f.options.is_empty() {
            // The option with exactly that text (the page's own spelling of it).
            match f.options.iter().find(|o| o.trim() == v.trim()).or_else(|| {
                f.options
                    .iter()
                    .find(|o| o.trim().eq_ignore_ascii_case(v.trim()))
            }) {
                Some(o) => v = o.clone(),
                None => {
                    note(&mut differ, label);
                    continue;
                }
            }
        }
        if !value_matches(&f.value, &v, f.kind)
            && let Err(e) = b.set_field(tab, &f.field_ref, &v).await
        {
            tracing::info!(app = %app.id, field = %f.field_ref, "refill set failed: {e}");
        }
        wanted.push((f.field_ref.clone(), label, v));
    }
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let after = match b.read_form(tab).await {
        Ok(o) => o,
        Err(e) => return vec![format!("(the form could not be read back: {e})")],
    };
    // Every approved value stands.
    for (r, label, v) in &wanted {
        match after.fields.iter().find(|f| &f.field_ref == r) {
            Some(f) if value_matches(&f.value, v, f.kind) => {}
            _ => note(&mut differ, label.clone()),
        }
    }
    let approved = |r: &str| wanted.iter().any(|(x, _, _)| x == r);
    // Nothing the approval did not hold: no required field left empty (the form asks for
    // something new), and no value the rule pass placed in a field the approval did not fill.
    for f in after
        .fields
        .iter()
        .filter(|f| f.kind != FieldKind::Other && !approved(&f.field_ref))
    {
        if f.required && f.value.trim().is_empty() {
            note(&mut differ, field_name_for_log(f));
        }
    }
    for a in rule {
        if let Some(f) = field_of_answer(&after, a)
            && !approved(&f.field_ref)
            && !f.value.trim().is_empty()
        {
            note(&mut differ, field_name_for_log(f));
        }
    }
    differ
}

/// Put one value into one field and read it back: by name on a known form, else by ref.
#[allow(clippy::too_many_arguments)]
async fn place_one(
    ctx: &Arc<HostCtx>,
    tab: &TabId,
    portal: Portal,
    by_name: bool,
    use_api_questions: bool,
    row: &FillRow,
    field: Option<&FormField>,
    value: &str,
) -> bool {
    let b = &ctx.deps.browser;
    if by_name {
        let name = if use_api_questions {
            row.id.clone()
        } else {
            match field {
                Some(f) if !f.name.is_empty() => f.name.clone(),
                _ => return false,
            }
        };
        let values = vec![FillValue {
            name: name.clone(),
            value: value.to_string(),
        }];
        return b
            .fill_known(tab, portal, values)
            .await
            .is_ok_and(|r| r.verified.contains(&name));
    }
    let Some(f) = field else { return false };
    if b.set_field(tab, &f.field_ref, value).await.is_err() {
        return false;
    }
    match b.read_form(tab).await {
        Ok(after) => after
            .fields
            .iter()
            .find(|x| x.field_ref == f.field_ref)
            .is_some_and(|x| value_matches(&x.value, value, x.kind)),
        Err(_) => false,
    }
}

fn file_answer(label: &str, name: &str, field_ref: &str) -> nv_core::Answer {
    nv_core::Answer {
        question: label.to_string(),
        answer: name.to_string(),
        words: 1,
        confidence: nv_core::Confidence::Ok,
        submitted: false,
        field_ref: Some(field_ref.to_string()),
        library_id: None,
        source: RowSource::Draft,
        section: FillSection::Documents,
        rule: None,
        rule_note: None,
        options: Vec::new(),
    }
}

/// The assembled letter (`nv_core::assemble_letter`, no AI) rendered with the cover template
/// into this application's upload folder.
async fn prepare_letter(
    ctx: &Arc<HostCtx>,
    app: &Application,
    ws: &nv_core::WorkspaceView,
    target: &Target,
    template: &str,
) -> Result<(std::path::PathBuf, String), String> {
    let body = nv_core::assemble_letter(ws, target, None);
    let letter = nv_render::LetterDoc {
        name: ws.identity.name.clone(),
        contact: [
            ws.identity.email.clone(),
            ws.identity.phone.clone(),
            ws.identity.location.clone(),
        ]
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect(),
        date: letter_date(ctx.now()),
        company: target.company.clone(),
        role: target.role.clone(),
        body: body.clone(),
    };
    let t = template_ref(ctx, template);
    let r = ctx.deps.renderer.clone();
    let rendered = tokio::task::spawn_blocking(move || r.render_letter(&letter, &t))
        .await
        .map_err(|_| "the renderer stopped".to_string())?
        .map_err(|e| format!("rendering failed: {e}"))?;
    let path = upload_letter_path(ctx, app, ws);
    crate::run::tailor::write_file(&path, &rendered.pdf)?;
    Ok((path, body))
}

fn letter_date(t: nv_core::Timestamp) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let d = t.inner().date();
    let m = MONTHS[(u8::from(d.month()) as usize).saturating_sub(1) % 12];
    format!("{m} {}, {}", d.day(), d.year())
}
