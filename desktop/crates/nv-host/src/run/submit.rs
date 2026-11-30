//! `WriteSubmitIntent` and `AllowSubmit`, and the watch for the site's confirmation.
//!
//! `allow_submit` is called in exactly one place, [`allow_submit`], once per approved
//! submission, after the intent is durably written. On Greenhouse and Lever the host then clicks
//! the form's submit control once (never twice). Elsewhere the host arms the gate and asks the
//! user to take over the tab and submit. Either way the result is decided by the site's own
//! signal: the gate's `SubmitAllowed` for this tab followed by a confirmation page
//! ([`crate::run::confirm`]). No signal in time is `SubmitUnconfirmed` (`Uncertain`), never a
//! retry.
//!
//! Round 3 (wizards, `run::wizard`): the intent's fingerprint also covers the review page's
//! digest. Before anything is armed or clicked, the tab must be on the final step with no error
//! and the review must hash to the intent's fingerprint, else `SubmitUnconfirmed` with nothing
//! clicked; any step allowance is disarmed first.
//!
//! Round 8 (B3, B4b): nothing is armed or clicked while the tab is off the posting's site: the
//! submit waits with one need (`run::site::wait_on_site`) and goes on once the tab is back; and
//! the one-shot allowance is spent only by a request to that site (the browser's gate). The host presses Submit once only when the
//! company site is trusted to submit on approval (`TenantTrust::auto_submit`), else the user
//! does (`SubmitYourself`). Confirmation: the portal's page phrases and URL shapes, then the
//! company site's applications list or candidate home for the requisition (a talent-network
//! prompt is left unanswered), else `Uncertain`.

use std::sync::Arc;

use futures::StreamExt;
use nv_browser::{BrowserEvent, FieldKind, TabId};
use nv_core::{AppEvent, Application, NeedKind, Proof, SubmitIntent};

use crate::ctx::HostCtx;
use crate::run::agent::is_submit_label;
use crate::run::confirm;
use crate::run::fill::has_known_filler;
use crate::run::pacing::{self, PACING_KEY, PaceEntry};
use crate::run::util::{kv_json, kv_put, new_id};

/// The `SubmitYourself` need's prompt: a form the host does not submit itself.
pub const SUBMIT_YOURSELF_PROMPT: &str = "Check the form and submit it.";

/// The résumé file this application uploads, and its SHA-256.
fn resume_file(ctx: &Arc<HostCtx>, app: &Application) -> (String, String) {
    let ws = ctx
        .store()
        .ok()
        .and_then(|s| s.workspace_view().ok())
        .unwrap_or_default();
    let path = crate::run::tailor::upload_resume_path(ctx, app, &ws);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let sha = std::fs::read(&path)
        .map(|b| crate::run::util::sha256_hex(&b))
        .unwrap_or_default();
    (name, sha)
}

/// `WriteSubmitIntent`: durable before anything is allowed. A refused write (an intent is open,
/// or this application was already submitted) never lets a submit through.
pub fn write_intent(ctx: &Arc<HostCtx>, app: &Application, grant_id: Option<String>) -> AppEvent {
    let (_, sha) = resume_file(ctx, app);
    let fingerprint = if crate::run::wizard::is_wizard(app) {
        // Round 3: a wizard's intent also carries the review page's digest as it was when the
        // form was reported filled, so the click is refused if the review changed since.
        let digest = crate::run::wizard::stored_digest(ctx, &app.id).unwrap_or_default();
        confirm::wizard_fingerprint(&sha, &digest, &app.answers)
    } else {
        confirm::fingerprint(&sha, &app.answers)
    };
    let intent = SubmitIntent {
        application_id: app.id.clone(),
        created: ctx.now(),
        fingerprint,
        grant_id,
    };
    let written = match ctx.store() {
        Ok(store) => {
            let r = store.write_intent(&intent);
            if r.is_ok() {
                let mut log: Vec<PaceEntry> = kv_json(&store, PACING_KEY);
                pacing::record(
                    &mut log,
                    PaceEntry {
                        application_id: app.id.clone(),
                        employer: pacing::employer_key(&app.company),
                        at: intent.created,
                    },
                );
                if let Err(e) = kv_put(&store, PACING_KEY, &log) {
                    tracing::warn!("pacing log: {}", e.message);
                }
            }
            r.map_err(|e| e.to_string())
        }
        Err(e) => Err(e.message),
    };
    match written {
        Ok(()) => AppEvent::IntentWritten { intent },
        Err(e) => {
            tracing::warn!(app = %app.id, "submit intent refused: {e}");
            AppEvent::SubmitUnconfirmed {
                reason: "A submit intent already exists for this application; check the site."
                    .into(),
            }
        }
    }
}

/// The grant behind this submission is still live (or the user approved it by hand).
fn approval_still_live(ctx: &Arc<HostCtx>, app: &Application) -> bool {
    let Ok(store) = ctx.store() else { return false };
    let grant = store
        .intent(&app.id)
        .ok()
        .flatten()
        .and_then(|r| r.intent.grant_id);
    match grant {
        None => true,
        Some(g) => {
            let approved: Vec<String> = kv_json(&store, crate::services::queue::BATCH_APPROVED_KEY);
            approved.contains(&g)
                && store
                    .grant(&g)
                    .ok()
                    .flatten()
                    .is_some_and(|gr| gr.covers(&app.id, ctx.now()))
        }
    }
}

/// `AllowSubmit`.
pub async fn allow_submit(ctx: &Arc<HostCtx>, app: &Application) -> Vec<AppEvent> {
    if crate::run::wizard::is_wizard(app) {
        return wizard_allow_submit(ctx, app).await;
    }
    let rl = &ctx.services.runloop;
    let tab = match rl.tab_for(&app.id) {
        Some(t) => t,
        // The host restarted since the form was filled: open it and fill it again by code,
        // exactly as approved. If it no longer matches the approval, nothing is sent.
        None => {
            let cancel = rl.cancel_token(&app.id);
            crate::run::wizard::hold(ctx, &app.id, "refill").await;
            if *cancel.borrow() {
                return Vec::new();
            }
            match refill(ctx, app).await {
                Some(t) => t,
                None => {
                    return vec![AppEvent::SubmitUnconfirmed {
                        reason: "The form could not be filled again as approved; nothing was sent. Settle it as not submitted, then retry.".into(),
                    }];
                }
            }
        }
    };
    if !approval_still_live(ctx, app) {
        return vec![AppEvent::SubmitUnconfirmed {
            reason: "The batch grant was revoked before the submit; nothing was let through. Check the site, then settle it.".into(),
        }];
    }
    // Round 8 (B3): only on the posting's own site.
    if crate::run::site::wait_on_site(ctx, &app.id, &tab, rl.cancel_token(&app.id))
        .await
        .is_err()
    {
        return Vec::new();
    }
    let b = &ctx.deps.browser;
    // Subscribe before arming, so the gate's signal cannot be missed.
    let events = b.subscribe();
    if let Err(e) = b.allow_submit(&tab).await {
        tracing::warn!(app = %app.id, "arming the gate failed: {e}");
        return vec![AppEvent::SubmitUnconfirmed {
            reason: "The submit could not be let through; nothing was clicked.".into(),
        }];
    }
    let tuning = ctx.services.system.tuning();
    let known = has_known_filler(app.posting.portal);
    if known {
        let outline = match b.read_form(&tab).await {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!(app = %app.id, "reading the form before submit: {e}");
                return vec![AppEvent::SubmitUnconfirmed {
                    reason: "The form could not be read before the submit; nothing was clicked."
                        .into(),
                }];
            }
        };
        let button = outline
            .fields
            .iter()
            .filter(|f| f.kind == FieldKind::Other && is_submit_label(&f.label))
            .max_by_key(|f| {
                let l = f.label.to_lowercase();
                (l.contains("submit") as u8) * 2 + (l.contains("application") as u8)
            })
            .cloned();
        let Some(button) = button else {
            return vec![AppEvent::SubmitUnconfirmed {
                reason: "The form's submit button was not found; nothing was clicked.".into(),
            }];
        };
        // Round 7 correction: what the form holds now is what it sends: an answer chosen for
        // the user is saved only when its field holds it.
        crate::run::fill::keep_standing(ctx, app, &outline).await;
        // One click, never a second.
        if let Err(e) = b.click(&tab, &button.field_ref).await {
            tracing::warn!(app = %app.id, "the submit click failed: {e}");
        }
        rl.log_line(
            ctx,
            &app.id,
            "submit",
            "Clicked the form's submit button once.",
        )
        .await;
        spawn_watch(
            ctx,
            app,
            tab,
            events,
            tuning.submit_signal_timeout,
            tuning.confirm_timeout,
        );
        Vec::new()
    } else {
        rl.log_line(
            ctx,
            &app.id,
            "submit",
            "Let one submit through; waiting for you to press the form's submit button.",
        )
        .await;
        spawn_watch(
            ctx,
            app,
            tab,
            events,
            tuning.user_submit_timeout,
            tuning.confirm_timeout,
        );
        vec![AppEvent::NeedRaised {
            need: nv_core::Need {
                id: new_id("need"),
                kind: NeedKind::SubmitYourself,
                // The card's headline (one line, no paragraph); the card itself says
                // "You submit this one." and offers `Take over tab`.
                prompt: SUBMIT_YOURSELF_PROMPT.into(),
                field_label: None,
                options: Vec::new(),
                created: ctx.now(),
                version_id: None,
                required: false,
                suggestion: None,
                remember: None,
            },
        }]
    }
}

/// The refill's log line when the form no longer matches the approval: the fields that differ
/// (labels only, at most six named).
pub fn refill_differs_line(labels: &[String]) -> String {
    let named: Vec<String> = labels.iter().take(6).map(|l| format!("\"{l}\"")).collect();
    let more = labels.len().saturating_sub(named.len());
    let tail = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!(
        "After the restart the form could not be filled again exactly as you approved it; nothing was sent. Differs: {}{tail}.",
        named.join(", ")
    )
}

/// Fill the form again by code, exactly as approved (no agent, no questions,
/// `fill::refill_as_approved`); the tab only when the whole form reads back as approved.
async fn refill(ctx: &Arc<HostCtx>, app: &Application) -> Option<TabId> {
    let rl = &ctx.services.runloop;
    match crate::run::fill::refill_as_approved(ctx, app).await {
        Ok(tab) => {
            rl.log_line(
                ctx,
                &app.id,
                "fill",
                "Filled the form again after a restart; it reads back exactly as you approved it.",
            )
            .await;
            Some(tab)
        }
        Err(labels) => {
            tracing::info!(app = %app.id, differ = labels.len(), "the form did not fill again as approved");
            rl.log_line(ctx, &app.id, "fill", &refill_differs_line(&labels))
                .await;
            None
        }
    }
}

/// Watch for this tab's `SubmitAllowed` and then the confirmation page; apply the outcome.
fn spawn_watch(
    ctx: &Arc<HostCtx>,
    app: &Application,
    tab: TabId,
    events: futures::channel::mpsc::UnboundedReceiver<BrowserEvent>,
    signal_timeout: std::time::Duration,
    confirm_timeout: std::time::Duration,
) {
    let c = ctx.clone();
    let app_id = app.id.clone();
    let cancel = ctx.services.runloop.cancel_token(&app.id);
    let task = tokio::spawn(async move {
        let ctx = c;
        let outcome = watch(
            &ctx,
            &app_id,
            &tab,
            events,
            signal_timeout,
            confirm_timeout,
            cancel,
        )
        .await;
        if let Some(event) = outcome
            && let Err(e) = ctx.services.runloop.apply_id(&ctx, &app_id, event).await
        {
            tracing::warn!(app = %app_id, "applying the submit outcome: {}", e.message);
        }
    });
    ctx.services.runloop.track(task);
}

async fn watch(
    ctx: &Arc<HostCtx>,
    app_id: &str,
    tab: &TabId,
    mut events: futures::channel::mpsc::UnboundedReceiver<BrowserEvent>,
    signal_timeout: std::time::Duration,
    confirm_timeout: std::time::Duration,
    mut cancel: tokio::sync::watch::Receiver<bool>,
) -> Option<AppEvent> {
    // 1. The gate lets the request through.
    let allowed = tokio::time::timeout(signal_timeout, async {
        loop {
            tokio::select! {
                e = events.next() => match e {
                    Some(BrowserEvent::SubmitAllowed { tab: t, .. }) if &t == tab => return Some(true),
                    Some(BrowserEvent::TabClosed { tab: t }) if &t == tab => return Some(false),
                    Some(_) => continue,
                    None => return Some(false),
                },
                _ = cancel.wait_for(|v| *v) => return None,
            }
        }
    })
    .await;
    match allowed {
        Ok(None) => return None, // stopped: the stop already settled the status
        Ok(Some(true)) => {}
        Ok(Some(false)) => {
            return Some(AppEvent::SubmitUnconfirmed {
                reason: "The tab closed before the submit went through; check the site.".into(),
            });
        }
        Err(_) => {
            return Some(AppEvent::SubmitUnconfirmed {
                reason: "No submit request left the form; check the site.".into(),
            });
        }
    }
    // 2. The site confirms.
    let deadline = tokio::time::Instant::now() + confirm_timeout;
    loop {
        if *cancel.borrow() {
            return None;
        }
        if let Some((url, headline, text)) = confirmation(ctx, tab).await {
            let app = ctx.services.runloop.load(ctx, app_id).ok()?;
            return Some(AppEvent::SubmitConfirmed {
                proof: proof(ctx, &app, &url, &headline, &text),
            });
        }
        if tokio::time::Instant::now() >= deadline {
            return Some(AppEvent::SubmitUnconfirmed {
                reason:
                    "The submit went through but the site showed no confirmation; check the site."
                        .into(),
            });
        }
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    }
}

/// `(url, headline, page text)` when the page confirms the submission. Read through
/// `Browser::page_text`, the same way for every browser.
async fn confirmation(ctx: &Arc<HostCtx>, tab: &TabId) -> Option<(String, String, String)> {
    let page = ctx.deps.browser.page_text(tab).await.ok()?;
    confirmation_in(&page)
}

/// The confirmation signal in a page: its headings first, then its title, then the first lines
/// of its text ([`confirm::signal`]).
pub fn confirmation_in(page: &nv_browser::PageText) -> Option<(String, String, String)> {
    let first_lines: String = page.text.lines().take(6).collect::<Vec<_>>().join(" ");
    let mut all: Vec<&str> = page.headings.iter().map(String::as_str).collect();
    all.push(&page.title);
    if !first_lines.is_empty() {
        all.push(&first_lines);
    }
    confirm::signal(&page.url, &all).map(|headline| (page.url.clone(), headline, page.text.clone()))
}

fn proof(ctx: &Arc<HostCtx>, app: &Application, url: &str, headline: &str, text: &str) -> Proof {
    let (resume, sha) = resume_file(ctx, app);
    let host = reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    Proof {
        confirmation_id: confirm::confirmation_id(text)
            .or_else(|| confirm::confirmation_id(headline)),
        submitted_at: ctx.now(),
        host,
        resume_file: resume,
        answers: app.answers.clone(),
        fingerprint: confirm::fingerprint(&sha, &app.answers),
        headline: headline.to_string(),
        signal: nv_core::ConfirmSignal::Page,
    }
}

// ---------------------------------------------------------------------------------------------
// Round 3: wizards (§5.1)

fn unconfirmed(reason: &str) -> Vec<AppEvent> {
    vec![AppEvent::SubmitUnconfirmed {
        reason: reason.into(),
    }]
}

/// `AllowSubmit` on a wizard portal. Before anything is clicked the tab must be on the final
/// step and the review page must hash to the fingerprint stored in the intent; otherwise
/// `SubmitUnconfirmed` and nothing is clicked. No step allowance stays live. Then the one-shot
/// submit allowance is armed (here, once, after approval and the recorded intent): the host
/// presses the site's Submit once only when the company site is trusted to submit on approval
/// (`TenantTrust::auto_submit`); otherwise the user presses it (`SubmitYourself`). The site's own
/// confirmation decides the outcome ([`wizard_watch`]).
async fn wizard_allow_submit(ctx: &Arc<HostCtx>, app: &Application) -> Vec<AppEvent> {
    use nv_core::portal::profile;
    let rl = &ctx.services.runloop;
    let b = &ctx.deps.browser;
    let portal = app.posting.portal;
    let p = profile(portal);
    let tenant = crate::run::wizard::tenant_of_app(app).unwrap_or_default();
    let policy = nv_browser::GatePolicy::from_profile(p);
    let tab = match rl.tab_for(&app.id) {
        Some(t) => t,
        None => {
            // The host restarted since the approval: the site resumes its own draft.
            let posting = ctx
                .store()
                .ok()
                .and_then(|s| s.posting(&app.posting).ok().flatten());
            let url = crate::run::tailor::apply_url(app, posting.as_ref());
            match rl.ensure_tab(ctx, app, &url).await {
                Ok(t) => {
                    let _ = b.set_gate_policy(&t, policy.clone()).await;
                    let _ = crate::run::wizard::read_step_settled(ctx, &t).await;
                    t
                }
                Err(_) => {
                    return unconfirmed(
                        "The application could not be opened again after a restart; nothing was sent. Settle it as not submitted, then retry.",
                    );
                }
            }
        }
    };
    // Round 8 (B3): only on the posting's own site.
    if crate::run::site::wait_on_site(ctx, &app.id, &tab, rl.cancel_token(&app.id))
        .await
        .is_err()
    {
        return Vec::new();
    }
    let _ = b.set_gate_policy(&tab, policy).await;
    let Some(mut o) = crate::run::wizard::read_step_settled(ctx, &tab).await else {
        return unconfirmed("The final step could not be read; nothing was clicked.");
    };
    if !crate::run::wizard::on_final_step(p, &o) && !o.url.is_empty() {
        // A notice left by an earlier press (a held request shows an error): load the page
        // again once (a GET) and look again.
        let _ = b.open(&app.id, &o.url).await;
        let _ = b
            .set_gate_policy(&tab, nv_browser::GatePolicy::from_profile(p))
            .await;
        if let Some(again) = crate::run::wizard::read_step_settled(ctx, &tab).await {
            o = again;
        }
    }
    if !crate::run::wizard::on_final_step(p, &o) {
        return unconfirmed(
            "The application is not on its final step any more; nothing was clicked. Settle it as not submitted, then retry.",
        );
    }
    let Some(control) = crate::run::wizard::submit_control(p, &o).cloned() else {
        return unconfirmed("The final step's submit button is not clear; nothing was clicked.");
    };
    let intent = ctx
        .store()
        .ok()
        .and_then(|s| s.intent(&app.id).ok().flatten())
        .map(|r| r.intent.fingerprint);
    let digest = crate::run::wizard::review_digest(ctx, &tab)
        .await
        .unwrap_or_default();
    let (_, sha) = resume_file(ctx, app);
    let now_fp = confirm::wizard_fingerprint(&sha, &digest, &app.answers);
    if intent.as_deref() != Some(now_fp.as_str()) {
        tracing::info!(app = %app.id, "the review page does not match the approved one");
        return unconfirmed(
            "The review page no longer matches what you approved; nothing was clicked. Settle it as not submitted, then retry.",
        );
    }
    crate::run::wizard::hold(ctx, &app.id, "before_click").await;
    if *rl.cancel_token(&app.id).borrow() {
        return Vec::new();
    }
    crate::run::wizard::disarm_before_submit(ctx, &tab).await;
    // Subscribe before arming, so the gate's signal cannot be missed.
    let events = b.subscribe();
    if let Err(e) = b.allow_submit(&tab).await {
        tracing::warn!(app = %app.id, "arming the gate failed: {e}");
        return unconfirmed("The submit could not be let through; nothing was clicked.");
    }
    let tuning = ctx.services.system.tuning();
    let trust = crate::services::sessions::trust_for(ctx, portal, &tenant);
    if trust.auto_submit {
        // One click, never a second.
        if let Err(e) = b.click(&tab, &control.field_ref).await {
            tracing::warn!(app = %app.id, "the submit click failed: {e}");
        }
        rl.log_line(ctx, &app.id, "submit", "Pressed the site's Submit once.")
            .await;
        crate::run::wizard::hold(ctx, &app.id, "after_click").await;
        spawn_wizard_watch(
            ctx,
            app,
            tab,
            events,
            tuning.submit_signal_timeout,
            tuning.confirm_timeout,
        );
        Vec::new()
    } else {
        rl.log_line(
            ctx,
            &app.id,
            "submit",
            "Let one submit through; waiting for you to press the site's Submit.",
        )
        .await;
        spawn_wizard_watch(
            ctx,
            app,
            tab,
            events,
            tuning.user_submit_timeout,
            tuning.confirm_timeout,
        );
        let site = if tenant.is_empty() {
            "the company site".to_string()
        } else {
            tenant
        };
        let label: String = control.label.chars().take(40).collect();
        vec![AppEvent::NeedRaised {
            need: nv_core::Need {
                id: new_id("need"),
                kind: NeedKind::SubmitYourself,
                prompt: format!("Press {label} on {site} yourself."),
                field_label: None,
                options: Vec::new(),
                created: ctx.now(),
                version_id: None,
                required: false,
                suggestion: None,
                remember: None,
            },
        }]
    }
}

fn spawn_wizard_watch(
    ctx: &Arc<HostCtx>,
    app: &Application,
    tab: TabId,
    events: futures::channel::mpsc::UnboundedReceiver<BrowserEvent>,
    signal_timeout: std::time::Duration,
    confirm_timeout: std::time::Duration,
) {
    let c = ctx.clone();
    let app_id = app.id.clone();
    let cancel = ctx.services.runloop.cancel_token(&app.id);
    let task = tokio::spawn(async move {
        let ctx = c;
        let outcome = wizard_watch(
            &ctx,
            &app_id,
            &tab,
            events,
            signal_timeout,
            confirm_timeout,
            cancel,
        )
        .await;
        if let Some(event) = outcome
            && let Err(e) = ctx.services.runloop.apply_id(&ctx, &app_id, event).await
        {
            tracing::warn!(app = %app_id, "applying the submit outcome: {}", e.message);
        }
    });
    ctx.services.runloop.track(task);
}

/// The gate lets the request through, then the site confirms: the profile's confirmation page
/// phrases and URL shapes first; a talent-network prompt (never joined) or no page signal in a
/// while sends the tab to the company site's applications list or candidate home, which must list
/// the requisition. Otherwise `SubmitUnconfirmed` (`Uncertain`), never a retry.
async fn wizard_watch(
    ctx: &Arc<HostCtx>,
    app_id: &str,
    tab: &TabId,
    mut events: futures::channel::mpsc::UnboundedReceiver<BrowserEvent>,
    signal_timeout: std::time::Duration,
    confirm_timeout: std::time::Duration,
    mut cancel: tokio::sync::watch::Receiver<bool>,
) -> Option<AppEvent> {
    use nv_core::portal::{is_confirmation_url, profile};
    use nv_core::wizard::{StepKind, applied_rows, classify_step, req_matches};
    // 1. The gate lets the request through.
    let allowed = tokio::time::timeout(signal_timeout, async {
        loop {
            tokio::select! {
                e = events.next() => match e {
                    Some(BrowserEvent::SubmitAllowed { tab: t, .. }) if &t == tab => return Some(true),
                    Some(BrowserEvent::TabClosed { tab: t }) if &t == tab => return Some(false),
                    Some(_) => continue,
                    None => return Some(false),
                },
                _ = cancel.wait_for(|v| *v) => return None,
            }
        }
    })
    .await;
    match allowed {
        Ok(None) => return None,
        Ok(Some(true)) => {}
        Ok(Some(false)) => {
            return Some(AppEvent::SubmitUnconfirmed {
                reason: "The tab closed before the submit went through; check the site.".into(),
            });
        }
        Err(_) => {
            return Some(AppEvent::SubmitUnconfirmed {
                reason: "No submit request left the form; check the site.".into(),
            });
        }
    }
    let app = ctx.services.runloop.load(ctx, app_id).ok()?;
    let p = profile(app.posting.portal);
    let b = &ctx.deps.browser;
    // 2. The page's own signal.
    let start = tokio::time::Instant::now();
    let page_wait = confirm_timeout / 3;
    while start.elapsed() < page_wait {
        if *cancel.borrow() {
            return None;
        }
        if let Ok(o) = b.read_step(tab).await
            && !o.busy
        {
            match classify_step(p, &o) {
                StepKind::Confirmation => {
                    let page = b.page_text(tab).await.unwrap_or_default();
                    let phrase = confirmation_in(&page).map(|(_, h, _)| h);
                    let (signal, headline) = match phrase {
                        Some(h) => (nv_core::ConfirmSignal::Page, h),
                        None if is_confirmation_url(p, &o.url) => (
                            nv_core::ConfirmSignal::Url,
                            o.headings
                                .first()
                                .cloned()
                                .unwrap_or_else(|| "Confirmation page".into()),
                        ),
                        None => (
                            nv_core::ConfirmSignal::Page,
                            o.headings.first().cloned().unwrap_or_default(),
                        ),
                    };
                    return Some(AppEvent::SubmitConfirmed {
                        proof: wizard_proof(ctx, &app, &o.url, &headline, &page.text, signal),
                    });
                }
                StepKind::TalentNetwork => {
                    ctx.services
                        .runloop
                        .log_line(
                            ctx,
                            app_id,
                            "submit",
                            "Left the site's talent-network prompt unanswered (declined); checking its applications list.",
                        )
                        .await;
                    break;
                }
                _ => {}
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    }
    // 3. The company site's own list shows the requisition.
    let posting = ctx
        .store()
        .ok()
        .and_then(|s| s.posting(&app.posting).ok().flatten());
    let (req, list) = crate::run::wizard::list_of(&app, posting.as_ref());
    if let Some(url) = list
        && b.open(app_id, &url).await.is_ok()
    {
        let deadline = tokio::time::Instant::now() + confirm_timeout / 2;
        while tokio::time::Instant::now() < deadline {
            if *cancel.borrow() {
                return None;
            }
            if let Some(o) = crate::run::wizard::read_step_settled(ctx, tab).await
                && let Some(row) = applied_rows(p, &o)
                    .into_iter()
                    .find(|r| req_matches(&r.req_id, &req))
            {
                let headline = format!("{} · {}", row.req_id, row.status);
                let page = b.page_text(tab).await.unwrap_or_default();
                return Some(AppEvent::SubmitConfirmed {
                    proof: wizard_proof(
                        ctx,
                        &app,
                        &o.url,
                        &headline,
                        &page.text,
                        confirm::list_signal(&o.url),
                    ),
                });
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }
    Some(AppEvent::SubmitUnconfirmed {
        reason: "The submit went through but the site showed no confirmation and its applications list does not show it yet; check the site.".into(),
    })
}

fn wizard_proof(
    ctx: &Arc<HostCtx>,
    app: &Application,
    url: &str,
    headline: &str,
    text: &str,
    signal: nv_core::ConfirmSignal,
) -> Proof {
    let (resume, sha) = resume_file(ctx, app);
    let digest = crate::run::wizard::stored_digest(ctx, &app.id).unwrap_or_default();
    let host = reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    Proof {
        confirmation_id: confirm::confirmation_id(text)
            .or_else(|| confirm::confirmation_id(headline)),
        submitted_at: ctx.now(),
        host,
        resume_file: resume,
        answers: app.answers.clone(),
        fingerprint: confirm::wizard_fingerprint(&sha, &digest, &app.answers),
        headline: confirm::short(headline.trim(), 200),
        signal,
    }
}

/// The proof for a submission the user confirmed by checking the site (`apps.reconcile`).
pub fn reconciled_proof(
    ctx: &Arc<HostCtx>,
    app: &Application,
    confirmation_id: Option<String>,
) -> Proof {
    let (resume, sha) = resume_file(ctx, app);
    let host = reqwest::Url::parse(&app.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    Proof {
        confirmation_id,
        submitted_at: ctx.now(),
        host,
        resume_file: resume,
        answers: app.answers.clone(),
        fingerprint: confirm::fingerprint(&sha, &app.answers),
        headline: "Confirmed by you on the site.".into(),
        signal: nv_core::ConfirmSignal::User,
    }
}
