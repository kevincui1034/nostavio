//! The run loop for one application (build spec section 11): read posting -> `plan_tailor` ->
//! gap fill if requested -> render and verify -> approval if the version is new -> fill by code
//! -> agent for unknown fields -> `ApproveSubmit` -> submit intent -> allow submit -> confirm ->
//! proof. Each step is `nv_core::step(app, event, now, settings.usage_budget_tokens)`; this
//! module executes the `Effect`s it returns and feeds the outcomes back as `AppEvent`s. It never
//! decides a transition itself.
//!
//! How it runs:
//!
//! - [`RunLoop::apply`] takes the state lock, steps, stores, publishes `app.updated` (and
//!   `need.raised` / `need.cleared`), and carries out the quick effects inline: each
//!   `RaiseNeed` becomes a `NeedRaised` before any other event reaches the application,
//!   `WriteSubmitIntent` is durable before `IntentWritten` is stepped.
//! - Browser and AI work (`ReadPosting`, `RequestGapFill`, `RenderVersion`, `FillForm`,
//!   `RunFillAgent`, `AllowSubmit`) goes to one driver lane, so one application is driven at a
//!   time. Each job runs in its own task: a panic stops that application, not the loop.
//! - Before a job runs it is checked against the stored application (a stop or a takeover in
//!   between drops it; a takeover keeps it for the hand back).
//! - Browser events: a dialog raises `SystemDialog` (answered through `handle_dialog` only after
//!   the user responds); a blocked submit without approval is logged; a tab closed by someone
//!   else stops its application.
//!
//! On start, `recover` turns every intent without proof into
//! `Recovered { intent_without_proof: true }` (-> `Uncertain`) and every other in-flight
//! application into `Recovered { intent_without_proof: false }`, then ends every stored takeover
//! whose tab did not survive the restart (`TakeoverEnded`; the application keeps the waiting
//! state it was in). Nothing retries by itself. It runs once per host.
//!
//! Seams: the takeover service calls [`RunLoop::apply`] with `TakeoverStarted` /
//! `TakeoverEnded` and finds the tab with [`RunLoop::tab_for`].
//!
//! Owner: nv-host (core).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures::StreamExt;
use nv_browser::{BrowserEvent, TabId};
use nv_core::{
    AnswerKind, AnswerScope, AppEvent, AppStatus, Application, Effect, GapBullet, GapRequest,
    LibraryAnswer, LogEntry, Need, NeedKind, Stage, TailorPlan,
};
use nv_proto::{Event, ProtoError};
use tokio::sync::{mpsc, oneshot, watch};

use crate::ctx::{HostCtx, store_err};
use crate::run::util::{new_id, publish, publish_app, publish_bank};

/// One long effect for the driver lane.
struct Job {
    app_id: String,
    effect: Effect,
}

#[derive(Default)]
pub struct RunLoop {
    /// Serialises load-step-store for every application.
    state: tokio::sync::Mutex<()>,
    driver: Mutex<Option<mpsc::UnboundedSender<Job>>>,
    /// Jobs queued or running in the lane.
    busy: AtomicUsize,
    /// Application -> its tab.
    tabs: Mutex<HashMap<String, TabId>>,
    /// Applications whose tab is taken over (automation paused).
    paused: Mutex<HashSet<String>>,
    resumed: tokio::sync::Notify,
    /// A job dropped because the tab was taken over; re-run at the hand back.
    interrupted: Mutex<HashMap<String, Effect>>,
    /// Applications with a fill agent running (the agent's own asks must not restart the fill).
    agent_active: Mutex<HashSet<String>>,
    /// Need id -> (application, the agent waiting for its answer).
    waiters: Mutex<HashMap<String, (String, oneshot::Sender<String>)>>,
    /// Need id -> the tab whose JavaScript dialog it is about.
    dialogs: Mutex<HashMap<String, TabId>>,
    /// Application -> its cancel switch (turned on when its tab is released).
    cancels: Mutex<HashMap<String, watch::Sender<bool>>>,
    /// The last plan per application (gap fill works from it).
    plans: Mutex<HashMap<String, TailorPlan>>,
    gap_cache: Mutex<HashMap<String, GapAnswer>>,
    /// Application -> (question label, automatic-mode draft) written for it this run.
    drafts: Mutex<HashMap<String, Vec<(String, String)>>>,
    fill_counts: Mutex<HashMap<String, u32>>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// The job running in the lane (aborted at shutdown).
    job: Mutex<Option<tokio::task::AbortHandle>>,
    /// Round 3: what the wizard driver remembers per application between passes.
    wizards: Mutex<HashMap<String, crate::run::wizard::WizardMem>>,
    /// Round 3: applications lists read for the duplicate check, per company site
    /// (`pacing::tenant_key`), with when they were read.
    applied: Mutex<HashMap<String, (std::time::Instant, Vec<nv_core::wizard::AppliedRow>)>>,
    /// Round 7: per application, the fields the single-page fill hands to the agent (its ref,
    /// and the value code holds when it has one): what `RunFillAgent`'s labels stand for.
    agent_targets: Mutex<HashMap<String, Vec<nv_agent::tasks::FieldTarget>>>,
    /// `recover` ran for this host (it recovers what the previous host left, once).
    recovered: std::sync::atomic::AtomicBool,
}

/// The log line when recovery ends a takeover whose tab is gone.
pub const TAKEOVER_ENDED_AT_RESTART: &str = "The takeover ended when the app restarted.";
/// The log line with the fresh submit approval after a multi-step form was walked again
/// (`AppEvent::FillAgain`).
pub const FILLED_AGAIN_NOTE: &str =
    "The app restarted, so the form was filled again. Check it and approve.";

/// Gap requests and the bullets the small model wrote for them.
type GapAnswer = (Vec<GapRequest>, Vec<GapBullet>);

/// The application was cancelled while waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

/// The result of applying one event: the application after it (and everything it set off
/// inline), and why the event was ignored, if it was.
pub type Applied = (Application, Option<String>);

impl RunLoop {
    // ------------------------------------------------------------------ lifecycle

    /// Start the driver lane and the browser-event watcher.
    pub fn start(&self, ctx: &Arc<HostCtx>) {
        let (tx, mut rx) = mpsc::unbounded_channel::<Job>();
        if let Ok(mut d) = self.driver.lock() {
            *d = Some(tx);
        }
        let c = ctx.clone();
        let lane = tokio::spawn(async move {
            while let Some(job) = rx.recv().await {
                let rl = &c.services.runloop;
                let id = job.app_id.clone();
                let c2 = c.clone();
                let run = tokio::spawn(async move { c2.services.runloop.run_job(&c2, job).await });
                if let Ok(mut j) = rl.job.lock() {
                    *j = Some(run.abort_handle());
                }
                let events = match run.await {
                    Ok(ev) => ev,
                    Err(e) if e.is_panic() => {
                        tracing::error!(app = %id, "a run-loop job panicked");
                        vec![AppEvent::Stop {
                            reason: "An internal error stopped this application.".into(),
                        }]
                    }
                    Err(_) => Vec::new(),
                };
                for e in events {
                    if let Err(err) = rl.apply_id(&c, &id, e).await {
                        tracing::warn!(app = %id, "applying a job's outcome: {}", err.message);
                    }
                }
                // A job that raced with a stop may have opened a tab for a finished application.
                if let Ok(app) = rl.load(&c, &id)
                    && matches!(
                        app.status,
                        AppStatus::Stopped
                            | AppStatus::Submitted
                            | AppStatus::Uncertain
                            | AppStatus::Queued
                    )
                    && rl.tab_for(&id).is_some()
                {
                    rl.release(&c, &id);
                }
                rl.busy.fetch_sub(1, Ordering::SeqCst);
                c.services.queue.poke();
            }
        });
        let c = ctx.clone();
        let mut events = ctx.deps.browser.subscribe();
        let watcher = tokio::spawn(async move {
            while let Some(e) = events.next().await {
                c.services.runloop.on_browser_event(&c, e).await;
            }
        });
        self.track(lane);
        self.track(watcher);
    }

    /// Stop the lane and every watcher (host shutdown). Nothing is resolved here: a restart
    /// recovers from the store.
    pub fn shutdown(&self) {
        if let Ok(mut d) = self.driver.lock() {
            d.take();
        }
        if let Ok(mut c) = self.cancels.lock() {
            for (_, tx) in c.drain() {
                let _ = tx.send(true);
            }
        }
        if let Ok(mut t) = self.tasks.lock() {
            for h in t.drain(..) {
                h.abort();
            }
        }
        if let Ok(mut j) = self.job.lock()
            && let Some(h) = j.take()
        {
            h.abort();
        }
    }

    pub(crate) fn track(&self, h: tokio::task::JoinHandle<()>) {
        if let Ok(mut t) = self.tasks.lock() {
            t.retain(|x| !x.is_finished());
            t.push(h);
        }
    }

    /// Jobs queued or running in the driver lane.
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst) > 0
    }

    /// Crash recovery at host start. It recovers what the previous host left, once: a second
    /// call on the same host changes nothing.
    pub async fn recover(&self, ctx: &Arc<HostCtx>) -> Result<(), ProtoError> {
        if self.recovered.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let (intents, in_flight) = {
            let store = ctx.store()?;
            (
                store.open_intents().map_err(store_err)?,
                store.in_flight().map_err(store_err)?,
            )
        };
        let mut done: HashSet<String> = HashSet::new();
        for i in intents {
            // Already settled as uncertain (or confirmed): nothing to recover.
            let settled = self
                .load(ctx, &i.application_id)
                .is_ok_and(|a| matches!(a.status, AppStatus::Uncertain | AppStatus::Submitted));
            if !settled && done.insert(i.application_id.clone()) {
                let r = self
                    .apply_id(
                        ctx,
                        &i.application_id,
                        AppEvent::Recovered {
                            intent_without_proof: true,
                        },
                    )
                    .await;
                if let Err(e) = r {
                    tracing::warn!(app = %i.application_id, "recovery: {}", e.message);
                }
            }
        }
        for a in in_flight {
            if done.insert(a.id.clone()) {
                let r = self
                    .apply_id(
                        ctx,
                        &a.id,
                        AppEvent::Recovered {
                            intent_without_proof: false,
                        },
                    )
                    .await;
                if let Err(e) = r {
                    tracing::warn!(app = %a.id, "recovery: {}", e.message);
                }
            }
        }
        self.end_stale_takeovers(ctx).await
    }

    /// A takeover stored when the host stopped has no tab after the restart, so nothing could
    /// hand it back and every browser effect would stay held. End it (the state machine's own
    /// `TakeoverEnded`, after `Recovered` so a held stage effect runs once), and say so; the
    /// application keeps the waiting state it was in, and the normal continue path fills the
    /// form again.
    async fn end_stale_takeovers(&self, ctx: &Arc<HostCtx>) -> Result<(), ProtoError> {
        let taken: Vec<Application> = {
            let store = ctx.store()?;
            crate::run::util::apps_in(
                &store,
                &[
                    AppStatus::Working,
                    AppStatus::NeedsYou,
                    AppStatus::ReadyToSubmit,
                    AppStatus::Submitting,
                ],
            )?
            .into_iter()
            .filter(|a| a.taken_over)
            .collect()
        };
        for a in taken {
            if self.tab_for(&a.id).is_some() {
                continue;
            }
            match self.apply_id(ctx, &a.id, AppEvent::TakeoverEnded).await {
                Ok((_, None)) => {
                    tracing::info!(app = %a.id, "recovery: a takeover without a tab ended");
                    self.log_line(ctx, &a.id, "handback", TAKEOVER_ENDED_AT_RESTART)
                        .await;
                }
                Ok((_, Some(why))) => {
                    tracing::info!(app = %a.id, "recovery: the takeover stays: {why}");
                }
                Err(e) => tracing::warn!(app = %a.id, "recovery: {}", e.message),
            }
        }
        Ok(())
    }

    /// Start one queued application. The run goes on in the background (driver lane) until it
    /// needs the user, is submitted, uncertain or stopped; follow it through `app.updated`.
    pub async fn run(&self, ctx: &Arc<HostCtx>, application_id: &str) -> Result<(), ProtoError> {
        self.apply_id(ctx, application_id, AppEvent::Started)
            .await
            .map(|_| ())
    }

    // ------------------------------------------------------------------ applying events

    /// Apply one event: `nv_core::step`, store, publish, then execute the effects. The stored
    /// application is the truth: `app` names which one.
    pub async fn apply(
        &self,
        ctx: &Arc<HostCtx>,
        app: &Application,
        event: AppEvent,
    ) -> Result<Application, ProtoError> {
        self.apply_id(ctx, &app.id, event).await.map(|(a, _)| a)
    }

    /// The stored application.
    pub fn load(&self, ctx: &Arc<HostCtx>, id: &str) -> Result<Application, ProtoError> {
        ctx.store()?
            .application(id)
            .map_err(store_err)?
            .ok_or_else(|| ProtoError::not_found(format!("application {id}")))
    }

    /// [`RunLoop::apply`] by id, also saying whether the event was ignored.
    pub async fn apply_id(
        &self,
        ctx: &Arc<HostCtx>,
        id: &str,
        event: AppEvent,
    ) -> Result<Applied, ProtoError> {
        let _guard = self.state.lock().await;
        let mut queue: VecDeque<AppEvent> = VecDeque::from([event]);
        let mut first_ignored: Option<Option<String>> = None;
        let mut last: Option<Application> = None;
        while let Some(ev) = queue.pop_front() {
            let cur = self.load(ctx, id)?;
            let budget = ctx
                .store()?
                .get_settings()
                .map_err(store_err)?
                .usage_budget_tokens;
            let now = ctx.now();
            let answered: Option<(String, String)> = match &ev {
                AppEvent::NeedAnswered { need_id, value, .. } => {
                    Some((need_id.clone(), value.clone()))
                }
                _ => None,
            };
            let raised = match &ev {
                AppEvent::NeedRaised { need } => Some(need.clone()),
                _ => None,
            };
            let handed_back = matches!(ev, AppEvent::TakeoverEnded);
            let retried = matches!(ev, AppEvent::Retry);
            let (mut next, effects) = nv_core::step(&cur, ev, now, budget);
            let ignored = (next.log.len() == cur.log.len() + 1)
                .then(|| next.log.last())
                .flatten()
                .filter(|l| l.op == "ignored")
                .map(|l| l.summary.clone());
            // Round 5 correction: a retried application's clock starts from the retry.
            if retried && ignored.is_none() {
                next.run_started = Some(now);
            }
            if first_ignored.is_none() {
                first_ignored = Some(ignored.clone());
            }
            // A step that ends the run (sent, uncertain, stopped) releases the tab BEFORE its
            // state is stored and published: whoever sees `Submitted` (a window, a test reading
            // the store) must never still find the tab held. The other effects keep their
            // order after the store write; none of them needs the tab.
            let effects: Vec<Effect> = if effects.iter().any(|e| matches!(e, Effect::ReleaseTab)) {
                self.release(ctx, id);
                effects
                    .into_iter()
                    .filter(|e| !matches!(e, Effect::ReleaseTab))
                    .collect()
            } else {
                effects
            };
            {
                let store = ctx.store()?;
                store.upsert_application(&next).map_err(store_err)?;
                if let Some(n) = &raised
                    && next.needs.iter().any(|x| x.id == n.id)
                    && let Err(e) = store.record_need(&next.id, n)
                {
                    tracing::warn!(app = %next.id, "recording a need: {e}");
                }
            }
            publish_app(ctx, &next);
            if let Some(n) = raised.filter(|n| next.needs.iter().any(|x| x.id == n.id)) {
                publish(
                    ctx,
                    Event::NeedRaised {
                        application_id: next.id.clone(),
                        need: n,
                    },
                );
            }
            if cur.status != next.status {
                self.on_status_change(ctx, &cur, &next);
            }
            // Round 3: a hand back with a sign-in or step-help need open: read the page the
            // user left and clear the need when it is done (`sessions::after_takeover`).
            if handed_back
                && ignored.is_none()
                && next.status == AppStatus::NeedsYou
                && crate::run::wizard::is_wizard(&next)
                && next
                    .needs
                    .iter()
                    .any(|n| matches!(n.kind, NeedKind::SignIn | NeedKind::StepHelp))
            {
                self.after_hand_back(ctx, &next.id);
            }
            for e in effects {
                self.inline(ctx, &next, e, &mut queue, answered.as_ref())
                    .await;
            }
            last = Some(next);
        }
        let app = match last {
            Some(a) => a,
            None => self.load(ctx, id)?,
        };
        Ok((app, first_ignored.flatten()))
    }

    /// `sessions::after_takeover` in its own task (it applies an event itself).
    fn after_hand_back(&self, ctx: &Arc<HostCtx>, id: &str) {
        let c = ctx.clone();
        let id = id.to_string();
        let h = tokio::spawn(async move {
            crate::services::sessions::after_takeover(&c, &id).await;
        });
        self.track(h);
    }

    fn on_status_change(&self, ctx: &Arc<HostCtx>, before: &Application, after: &Application) {
        if after.status == AppStatus::Working && before.status == AppStatus::Queued {
            ctx.services.awake.set(true);
        }
        // A multi-step form walked again after a restart (`FillAgain`) is ready: the fresh
        // approval comes with one plain note (once per walk; after the approval's own line).
        if after.status == AppStatus::ReadyToSubmit
            && before.status == AppStatus::Working
            && filled_again_unnoted(after)
        {
            let c = ctx.clone();
            let id = after.id.clone();
            tokio::spawn(async move {
                c.services
                    .runloop
                    .log_line(&c, &id, nv_core::flow::OP_REFILL, FILLED_AGAIN_NOTE)
                    .await;
            });
        }
        if after.status == AppStatus::ReadyToSubmit {
            // A live, approved batch grant may cover it.
            let c = ctx.clone();
            let id = after.id.clone();
            tokio::spawn(async move { c.services.queue.batch_check(&c, Some(&id)).await });
        }
        if after.status == AppStatus::Submitted {
            crate::run::note_success(ctx, after);
        }
        // Round 7 correction: an answer chosen for the user joins the library only when the
        // host can show the form sent it as chosen (`run::fill::keep_standing`, single-page forms,
        // just before the submit click). On a multi-step site it is never saved.
        if before.status == AppStatus::ReadyToSubmit
            && after.status == AppStatus::Submitting
            && crate::run::wizard::is_wizard(after)
            && after
                .answers
                .iter()
                .any(|a| a.source == nv_core::RowSource::AnsweredForYou)
        {
            let c = ctx.clone();
            let id = after.id.clone();
            tokio::spawn(async move {
                c.services
                    .runloop
                    .log_line(
                        &c,
                        &id,
                        "answer",
                        "Answers chosen for you on a multi-step site are not saved: what the site holds cannot be read back here, and the rules choose them again next time.",
                    )
                    .await;
            });
        }
        ctx.services.queue.poke();
    }

    /// Carry out one effect now, or hand it to the driver lane.
    async fn inline(
        &self,
        ctx: &Arc<HostCtx>,
        app: &Application,
        effect: Effect,
        queue: &mut VecDeque<AppEvent>,
        answered: Option<&(String, String)>,
    ) {
        match effect {
            Effect::RaiseNeed {
                kind,
                prompt,
                field_label,
                options,
                version_id,
            } => queue.push_back(AppEvent::NeedRaised {
                need: Need {
                    id: new_id("need"),
                    kind,
                    prompt,
                    field_label,
                    options,
                    created: ctx.now(),
                    version_id,
                    required: false,
                    suggestion: None,
                    remember: None,
                },
            }),
            Effect::ClearNeed { need_id } => {
                let answer = answered
                    .filter(|(n, _)| *n == need_id)
                    .map(|(_, v)| v.clone());
                if let Ok(store) = ctx.store()
                    && let Err(e) = store.clear_need(&need_id, answer.as_deref(), ctx.now())
                {
                    tracing::debug!(need = %need_id, "clearing a need: {e}");
                }
                publish(
                    ctx,
                    Event::NeedCleared {
                        application_id: app.id.clone(),
                        need_id: need_id.clone(),
                    },
                );
                // The agent waiting on this question gets the answer (or loses the wait).
                let waiter = self
                    .waiters
                    .lock()
                    .ok()
                    .and_then(|mut w| w.remove(&need_id));
                if let (Some((_, tx)), Some(v)) = (waiter, answer.as_ref()) {
                    let _ = tx.send(v.clone());
                }
                // A dialog is answered on the page only after the user responded.
                let dialog = self
                    .dialogs
                    .lock()
                    .ok()
                    .and_then(|mut d| d.remove(&need_id));
                if let (Some(tab), Some(v)) = (dialog, answer) {
                    let accept = !matches!(
                        v.trim().to_lowercase().as_str(),
                        "dismiss" | "cancel" | "no" | "decline" | "close"
                    );
                    let c = ctx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = c.deps.browser.handle_dialog(&tab, accept, None).await {
                            tracing::info!("answering a dialog: {e}");
                        }
                    });
                }
            }
            Effect::ApproveVersion { version_id } => {
                let r = ctx.store().and_then(|store| {
                    let v = store
                        .approve_version(&version_id, ctx.now())
                        .map_err(store_err)?;
                    let bank = store.bank().map_err(store_err)?;
                    let (next, added) = nv_core::harvest(&bank, &v);
                    store.set_bank(&next).map_err(store_err)?;
                    Ok(added.len())
                });
                match r {
                    Ok(n) => {
                        tracing::info!(app = %app.id, version = %version_id, harvested = n, "version approved");
                        publish_bank(ctx);
                    }
                    Err(e) => tracing::warn!(app = %app.id, "approving the version: {}", e.message),
                }
            }
            Effect::SaveAnswer {
                question,
                answer,
                scope,
            } => {
                let scope = scope.unwrap_or_else(|| answer_scope(ctx, app, &question));
                if let Err(e) = save_answer(ctx, &question, &answer, &scope) {
                    tracing::warn!(app = %app.id, "saving an answer: {}", e.message);
                } else {
                    publish_bank(ctx);
                }
            }
            Effect::WriteSubmitIntent { grant_id } => {
                let written = crate::run::submit::write_intent(ctx, app, grant_id);
                // Round 3: the posting snapshot is frozen once the intent is durable.
                if matches!(written, AppEvent::IntentWritten { .. }) {
                    crate::services::tracking::on_intent(ctx, app);
                }
                queue.push_back(written);
            }
            Effect::RecordProof { proof } => {
                if let Ok(store) = ctx.store() {
                    match store.resolve_intent(&app.id, Some(&proof), ctx.now()) {
                        Ok(()) | Err(nv_store::StoreError::NotFound { .. }) => {}
                        Err(e) => tracing::warn!(app = %app.id, "recording the proof: {e}"),
                    }
                }
                // Round 3: sent, nothing heard yet (unless the user already set an outcome).
                crate::services::tracking::on_proof(ctx, &app.id, proof.submitted_at);
                // A confirmed submission is the company site's watched run: its row's
                // `watched_run` changes (the window then lets the switches be turned on). In its
                // own task: the effects after this one (the tab's release) do not wait for it.
                if crate::run::wizard::tenant_of_app(app).is_some() {
                    let c = ctx.clone();
                    tokio::spawn(async move { crate::services::sessions::publish_sessions(&c) });
                }
            }
            Effect::PauseAutomation => {
                if let Ok(mut p) = self.paused.lock() {
                    p.insert(app.id.clone());
                }
            }
            Effect::ResumeAutomation => {
                if let Ok(mut p) = self.paused.lock() {
                    p.remove(&app.id);
                }
                self.resumed.notify_waiters();
                let again = self
                    .interrupted
                    .lock()
                    .ok()
                    .and_then(|mut i| i.remove(&app.id));
                if let Some(e) = again {
                    self.enqueue(&app.id, e);
                }
            }
            Effect::ReleaseTab => self.release(ctx, &app.id),
            Effect::StartNext => ctx.services.queue.poke(),
            Effect::UploadStatus => ctx.services.status_upload.report(ctx, app),
            Effect::PlanTailor => {
                queue.extend(crate::run::tailor::plan(ctx, app));
            }
            e @ (Effect::FillForm { .. } | Effect::RunFillAgent { .. })
                if self.agent_running(&app.id) =>
            {
                tracing::debug!(app = %app.id, effect = effect_name(&e), "the fill agent is on it");
            }
            long => self.enqueue(&app.id, long),
        }
    }

    fn enqueue(&self, app_id: &str, effect: Effect) {
        let tx = self.driver.lock().ok().and_then(|d| d.clone());
        match tx {
            Some(tx) => {
                self.busy.fetch_add(1, Ordering::SeqCst);
                if tx
                    .send(Job {
                        app_id: app_id.to_string(),
                        effect,
                    })
                    .is_err()
                {
                    self.busy.fetch_sub(1, Ordering::SeqCst);
                }
            }
            None => tracing::warn!(app = %app_id, "the driver lane is not running"),
        }
    }

    /// Run one long job, if it still applies to the stored application.
    async fn run_job(&self, ctx: &Arc<HostCtx>, job: Job) -> Vec<AppEvent> {
        let Ok(app) = self.load(ctx, &job.app_id) else {
            return Vec::new();
        };
        let working_at = |s: Stage| app.status == AppStatus::Working && app.stage == s;
        let fits = match &job.effect {
            Effect::ReadPosting { .. } => working_at(Stage::Read),
            Effect::RequestGapFill { .. } | Effect::RenderVersion { .. } => {
                working_at(Stage::Tailor) && app.version_id.is_none()
            }
            Effect::FillForm { .. } | Effect::RunFillAgent { .. } => working_at(Stage::Fill),
            Effect::AllowSubmit => app.status == AppStatus::Submitting && app.intent_written,
            _ => true,
        };
        if !fits {
            tracing::debug!(app = %app.id, effect = effect_name(&job.effect), "dropped: no longer applies");
            return Vec::new();
        }
        let drives_tab = matches!(
            job.effect,
            Effect::ReadPosting { .. } | Effect::FillForm { .. } | Effect::RunFillAgent { .. }
        );
        if drives_tab && (app.taken_over || self.is_paused(&app.id)) {
            if let Ok(mut i) = self.interrupted.lock() {
                i.insert(app.id.clone(), job.effect);
            }
            return Vec::new();
        }
        match job.effect {
            Effect::ReadPosting { .. } => crate::run::tailor::read_posting(ctx, &app).await,
            Effect::RequestGapFill { requests } => {
                crate::run::tailor::gap_fill(ctx, &app, requests).await
            }
            Effect::RenderVersion { plan } => crate::run::tailor::render(ctx, &app, plan).await,
            Effect::FillForm { version_id } => {
                crate::run::fill::fill_form(ctx, &app, &version_id).await
            }
            Effect::RunFillAgent { fields } => {
                crate::run::agent::fill_agent(ctx, &app, fields).await
            }
            Effect::AllowSubmit => crate::run::submit::allow_submit(ctx, &app).await,
            other => {
                // Quick effects never reach the lane; run them the same way if one does.
                let mut q = VecDeque::new();
                self.inline(ctx, &app, other, &mut q, None).await;
                q.into_iter().collect()
            }
        }
    }

    /// Carry out one effect for `app` and return the first follow-up event. Long effects run
    /// here directly (not in the lane); the caller applies what comes back.
    pub async fn execute(
        &self,
        ctx: &Arc<HostCtx>,
        app: &Application,
        effect: Effect,
    ) -> Result<Option<AppEvent>, ProtoError> {
        let events = match effect {
            Effect::ReadPosting { .. } => crate::run::tailor::read_posting(ctx, app).await,
            Effect::PlanTailor => crate::run::tailor::plan(ctx, app),
            Effect::RequestGapFill { requests } => {
                crate::run::tailor::gap_fill(ctx, app, requests).await
            }
            Effect::RenderVersion { plan } => crate::run::tailor::render(ctx, app, plan).await,
            Effect::FillForm { version_id } => {
                crate::run::fill::fill_form(ctx, app, &version_id).await
            }
            Effect::RunFillAgent { fields } => {
                crate::run::agent::fill_agent(ctx, app, fields).await
            }
            Effect::AllowSubmit => crate::run::submit::allow_submit(ctx, app).await,
            Effect::WriteSubmitIntent { grant_id } => {
                vec![crate::run::submit::write_intent(ctx, app, grant_id)]
            }
            other => {
                let mut q = VecDeque::new();
                self.inline(ctx, app, other, &mut q, None).await;
                q.into_iter().collect()
            }
        };
        Ok(events.into_iter().next())
    }

    // ------------------------------------------------------------------ tabs

    /// The tab open for an application (the takeover service streams it).
    pub fn tab_for(&self, application_id: &str) -> Option<TabId> {
        self.tabs.lock().ok()?.get(application_id).cloned()
    }

    fn app_of_tab(&self, tab: &TabId) -> Option<String> {
        self.tabs
            .lock()
            .ok()?
            .iter()
            .find(|(_, t)| *t == tab)
            .map(|(a, _)| a.clone())
    }

    /// The application's tab, opened on `url` when it has none. Round 8 (B3): before it opens,
    /// the tab's pin is recorded (`run::site::pin_for`: the apply link's site, the posting
    /// page's, the portal's own hosts); every read, fill, press and upload is checked against
    /// it, and the tab never opens off it.
    pub async fn ensure_tab(
        &self,
        ctx: &Arc<HostCtx>,
        app: &Application,
        url: &str,
    ) -> Result<TabId, nv_browser::BrowserError> {
        if let Some(t) = self.tab_for(&app.id) {
            return Ok(t);
        }
        let posting = ctx
            .store()
            .ok()
            .and_then(|s| s.posting(&app.posting).ok().flatten());
        let apply = crate::run::tailor::apply_url(app, posting.as_ref());
        let pin = crate::run::site::pin_for(app, &apply);
        ctx.deps.browser.pin_sites(&app.id, pin);
        let tab = ctx.deps.browser.open(&app.id, url).await?;
        if let Ok(mut t) = self.tabs.lock() {
            t.insert(app.id.clone(), tab.clone());
        }
        Ok(tab)
    }

    /// Keep a job the user's takeover interrupted; the hand back runs it again.
    pub(crate) fn interrupt(&self, app_id: &str, effect: Effect) {
        if let Ok(mut i) = self.interrupted.lock() {
            i.insert(app_id.to_string(), effect);
        }
    }

    /// Forget a tab the browser no longer has (it closed with its browser).
    pub(crate) fn forget_tab(&self, app_id: &str) {
        if let Ok(mut t) = self.tabs.lock() {
            t.remove(app_id);
        }
    }

    /// Hand the tab back: stop what runs for the application and close its tab.
    fn release(&self, ctx: &Arc<HostCtx>, app_id: &str) {
        self.cancel(app_id);
        if let Ok(mut p) = self.paused.lock() {
            p.remove(app_id);
        }
        if let Ok(mut m) = self.plans.lock() {
            m.remove(app_id);
        }
        if let Ok(mut i) = self.interrupted.lock() {
            i.remove(app_id);
        }
        if let Ok(mut f) = self.fill_counts.lock() {
            f.remove(app_id);
        }
        if let Ok(mut d) = self.drafts.lock() {
            d.remove(app_id);
        }
        if let Ok(mut w) = self.wizards.lock() {
            w.remove(app_id);
        }
        if let Ok(mut t) = self.agent_targets.lock() {
            t.remove(app_id);
        }
        let tab = self.tabs.lock().ok().and_then(|mut t| t.remove(app_id));
        if let Some(tab) = tab {
            let c = ctx.clone();
            tokio::spawn(async move {
                if let Err(e) = c.deps.browser.close(&tab).await {
                    tracing::debug!("closing a tab: {e}");
                }
            });
        }
    }

    // ------------------------------------------------------------------ run state

    /// A receiver that turns `true` when the application's tab is released.
    pub fn cancel_token(&self, app_id: &str) -> watch::Receiver<bool> {
        match self.cancels.lock() {
            Ok(mut c) => c
                .entry(app_id.to_string())
                .or_insert_with(|| watch::channel(false).0)
                .subscribe(),
            Err(_) => watch::channel(true).1,
        }
    }

    fn cancel(&self, app_id: &str) {
        if let Ok(mut c) = self.cancels.lock()
            && let Some(tx) = c.remove(app_id)
        {
            let _ = tx.send(true);
        }
    }

    pub fn is_paused(&self, app_id: &str) -> bool {
        self.paused
            .lock()
            .map(|p| p.contains(app_id))
            .unwrap_or(false)
    }

    /// Wait while the user has the tab. `Err` when the application is cancelled.
    pub async fn wait_resumed(
        &self,
        app_id: &str,
        mut cancel: watch::Receiver<bool>,
    ) -> Result<(), Cancelled> {
        loop {
            let notified = self.resumed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.is_paused(app_id) {
                return Ok(());
            }
            if *cancel.borrow() {
                return Err(Cancelled);
            }
            tokio::select! {
                _ = notified => {}
                _ = cancel.wait_for(|v| *v) => return Err(Cancelled),
            }
        }
    }

    pub(crate) fn set_agent_active(&self, app_id: &str, on: bool) {
        if let Ok(mut a) = self.agent_active.lock() {
            if on {
                a.insert(app_id.to_string());
            } else {
                a.remove(app_id);
            }
        }
    }

    fn agent_running(&self, app_id: &str) -> bool {
        self.agent_active
            .lock()
            .map(|a| a.contains(app_id))
            .unwrap_or(false)
    }

    /// A fill agent runs for this application now (no step allowance is armed meanwhile).
    pub(crate) fn agent_is_running(&self, app_id: &str) -> bool {
        self.agent_running(app_id)
    }

    /// Round 3: read or change what the wizard driver remembers for an application (created
    /// empty on first use; dropped when its tab is released).
    pub fn with_wizard<R>(
        &self,
        app_id: &str,
        f: impl FnOnce(&mut crate::run::wizard::WizardMem) -> R,
    ) -> Option<R> {
        let mut w = self.wizards.lock().ok()?;
        Some(f(w.entry(app_id.to_string()).or_default()))
    }

    /// Round 3: a company site's applications list read less than `max_age` ago.
    pub(crate) fn cached_rows(
        &self,
        tenant_key: &str,
        max_age: std::time::Duration,
    ) -> Option<Vec<nv_core::wizard::AppliedRow>> {
        let a = self.applied.lock().ok()?;
        a.get(tenant_key)
            .filter(|(at, _)| at.elapsed() < max_age)
            .map(|(_, rows)| rows.clone())
    }

    pub(crate) fn cache_rows(&self, tenant_key: &str, rows: Vec<nv_core::wizard::AppliedRow>) {
        if let Ok(mut a) = self.applied.lock() {
            a.insert(tenant_key.to_string(), (std::time::Instant::now(), rows));
        }
    }

    /// Forget a company site's cached applications list (after a submission there).
    pub(crate) fn forget_rows(&self, tenant_key: &str) {
        if let Ok(mut a) = self.applied.lock() {
            a.remove(tenant_key);
        }
    }

    /// Register before raising the need: the answer goes to this receiver.
    pub(crate) fn wait_for_answer(&self, app_id: &str, need_id: &str) -> oneshot::Receiver<String> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut w) = self.waiters.lock() {
            w.insert(need_id.to_string(), (app_id.to_string(), tx));
        }
        rx
    }

    pub(crate) fn drop_waiter(&self, need_id: &str) {
        if let Ok(mut w) = self.waiters.lock() {
            w.remove(need_id);
        }
    }

    pub(crate) fn remember_plan(&self, app_id: &str, plan: TailorPlan) {
        if let Ok(mut p) = self.plans.lock() {
            p.insert(app_id.to_string(), plan);
        }
    }

    pub(crate) fn plan_for(&self, app_id: &str) -> Option<TailorPlan> {
        self.plans.lock().ok()?.get(app_id).cloned()
    }

    pub(crate) fn cached_gap_bullets(
        &self,
        app_id: &str,
        requests: &[GapRequest],
    ) -> Option<Vec<GapBullet>> {
        let c = self.gap_cache.lock().ok()?;
        c.get(app_id)
            .filter(|(r, _)| r == requests)
            .map(|(_, b)| b.clone())
    }

    pub(crate) fn cache_gap_bullets(
        &self,
        app_id: &str,
        requests: &[GapRequest],
        bullets: &[GapBullet],
    ) {
        if let Ok(mut c) = self.gap_cache.lock() {
            c.insert(app_id.to_string(), (requests.to_vec(), bullets.to_vec()));
        }
    }

    /// An automatic-mode draft written for this application's question earlier in the run.
    pub(crate) fn draft_for(&self, app_id: &str, label: &str) -> Option<String> {
        let d = self.drafts.lock().ok()?;
        d.get(app_id)?
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, t)| t.clone())
    }

    /// Round 7: the fields this fill hands to the agent (`run::fill`), replacing the last ones.
    pub(crate) fn set_agent_targets(
        &self,
        app_id: &str,
        targets: Vec<nv_agent::tasks::FieldTarget>,
    ) {
        if let Ok(mut t) = self.agent_targets.lock() {
            t.insert(app_id.to_string(), targets);
        }
    }

    /// Round 7: the field the agent is handed under this label, if the fill named one.
    pub(crate) fn agent_target(
        &self,
        app_id: &str,
        label: &str,
    ) -> Option<nv_agent::tasks::FieldTarget> {
        let t = self.agent_targets.lock().ok()?;
        t.get(app_id)?.iter().find(|f| f.label == label).cloned()
    }

    pub(crate) fn remember_draft(&self, app_id: &str, label: &str, text: &str) {
        if let Ok(mut d) = self.drafts.lock() {
            let v = d.entry(app_id.to_string()).or_default();
            v.retain(|(l, _)| l != label);
            v.push((label.to_string(), text.to_string()));
        }
    }

    /// Count one more fill of this application's form; returns the count.
    pub(crate) fn count_fill(&self, app_id: &str) -> u32 {
        match self.fill_counts.lock() {
            Ok(mut f) => {
                let n = f.entry(app_id.to_string()).or_insert(0);
                *n += 1;
                *n
            }
            Err(_) => 0,
        }
    }

    /// Change a display field of the stored application (not its run state) and publish it.
    pub async fn patch(&self, ctx: &Arc<HostCtx>, id: &str, f: impl FnOnce(&mut Application)) {
        let _guard = self.state.lock().await;
        let Ok(mut app) = self.load(ctx, id) else {
            return;
        };
        f(&mut app);
        app.updated = ctx.now();
        let stored = ctx.store().map(|s| s.upsert_application(&app));
        if matches!(stored, Ok(Ok(()))) {
            publish_app(ctx, &app);
        }
    }

    /// One line in the application's log (display only; never a value).
    pub async fn log_line(&self, ctx: &Arc<HostCtx>, id: &str, op: &str, summary: &str) {
        let now = ctx.now();
        let (op, summary) = (op.to_string(), summary.to_string());
        self.patch(ctx, id, move |a| {
            a.log.push(LogEntry {
                at: now,
                stage: Some(a.stage),
                op,
                summary,
                bullets: Vec::new(),
            })
        })
        .await;
    }

    // ------------------------------------------------------------------ browser events

    async fn on_browser_event(&self, ctx: &Arc<HostCtx>, e: BrowserEvent) {
        match e {
            BrowserEvent::Dialog { tab, message } => {
                let Some(app_id) = self.app_of_tab(&tab) else {
                    return;
                };
                let need = Need {
                    id: new_id("need"),
                    kind: nv_core::NeedKind::SystemDialog,
                    prompt: format!(
                        "The page opened a dialog: \"{}\". Answer OK or Cancel.",
                        crate::run::confirm::short(message.trim(), 200)
                    ),
                    field_label: None,
                    options: vec!["OK".into(), "Cancel".into()],
                    created: ctx.now(),
                    version_id: None,
                    required: false,
                    suggestion: None,
                    remember: None,
                };
                if let Ok(mut d) = self.dialogs.lock() {
                    d.insert(need.id.clone(), tab);
                }
                if let Err(err) = self
                    .apply_id(ctx, &app_id, AppEvent::NeedRaised { need })
                    .await
                {
                    tracing::warn!(app = %app_id, "raising a dialog need: {}", err.message);
                }
            }
            BrowserEvent::SubmitBlocked { tab, url } => {
                let Some(app_id) = self.app_of_tab(&tab) else {
                    return;
                };
                let host = reqwest::Url::parse(&url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_string))
                    .unwrap_or_default();
                tracing::info!(app = %app_id, %host, "the gate held a submit request");
                let summary = if host.is_empty() {
                    "The gate held a submit request (no approval).".to_string()
                } else {
                    format!("The gate held a submit request to {host} (no approval).")
                };
                self.log_line(ctx, &app_id, "gate", &summary).await;
            }
            BrowserEvent::TabClosed { tab } => {
                // Tabs the host closes leave the map first, so this is someone else's close.
                let Some(app_id) = self.app_of_tab(&tab) else {
                    return;
                };
                if let Ok(mut t) = self.tabs.lock() {
                    t.remove(&app_id);
                }
                let r = self
                    .apply_id(
                        ctx,
                        &app_id,
                        AppEvent::Stop {
                            reason: "The application's tab was closed.".into(),
                        },
                    )
                    .await;
                if let Err(err) = r {
                    tracing::warn!(app = %app_id, "stopping after a closed tab: {}", err.message);
                }
            }
            BrowserEvent::Navigated { .. } | BrowserEvent::Frame { .. } => {}
            // Round 3 (§5.2): what the gate saw on a wizard's tab.
            BrowserEvent::StepPassed {
                tab,
                method,
                path_shape,
            } => {
                let Some((app, tenant)) = self.wizard_of_tab(ctx, &tab) else {
                    return;
                };
                crate::services::portal_notes::observe_endpoint(
                    ctx,
                    app.posting.portal,
                    &tenant,
                    &app.id,
                    &method,
                    &path_shape,
                );
            }
            BrowserEvent::StepBlocked { tab, url } => {
                let Some((app, _)) = self.wizard_of_tab(ctx, &tab) else {
                    return;
                };
                let host = reqwest::Url::parse(&url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_string))
                    .unwrap_or_default();
                tracing::info!(app = %app.id, %host, "the gate held a step save");
                self.log_line(
                    ctx,
                    &app.id,
                    "gate",
                    "The submit gate held a step save (no step allowance was armed).",
                )
                .await;
            }
            BrowserEvent::AuthFailed { tab, status } => {
                let Some((app, tenant)) = self.wizard_of_tab(ctx, &tab) else {
                    return;
                };
                tracing::info!(app = %app.id, status, "a same-site request was refused: the session may be stale");
                crate::services::sessions::mark_stale(ctx, app.posting.portal, &tenant);
            }
            BrowserEvent::SubmitAllowed { tab, url } => {
                // A company site whose step saves and submit share one path shape, with no
                // body marker to tell them apart, can never continue by itself.
                let Some((app, tenant)) = self.wizard_of_tab(ctx, &tab) else {
                    return;
                };
                let shape = nv_browser::gate::path_shape(&url);
                let portal = app.posting.portal;
                let markers = !nv_core::portal::profile(portal).gate_submit_body.is_empty();
                let shared = crate::services::portal_notes::step_save_shapes(ctx, portal, &tenant)
                    .iter()
                    .any(|(_, s)| *s == shape);
                if shared && !markers {
                    crate::services::sessions::flag_shared_endpoint(ctx, portal, &tenant);
                    self.log_line(
                        ctx,
                        &app.id,
                        "gate",
                        "This company site saves steps and submits through one address: it can never continue by itself.",
                    )
                    .await;
                }
                self.forget_rows(&crate::run::pacing::tenant_key(portal, &tenant));
            }
        }
    }

    /// The wizard application a tab belongs to, with its company site.
    fn wizard_of_tab(&self, ctx: &Arc<HostCtx>, tab: &TabId) -> Option<(Application, String)> {
        let id = self.app_of_tab(tab)?;
        let app = self.load(ctx, &id).ok()?;
        if !crate::run::wizard::is_wizard(&app) {
            return None;
        }
        let tenant = crate::run::wizard::tenant_of_app(&app)?;
        Some((app, tenant))
    }
}

/// The application was filled again (`AppEvent::FillAgain`) and its note has not been written
/// since.
fn filled_again_unnoted(app: &Application) -> bool {
    let Some(i) = app
        .log
        .iter()
        .rposition(|l| l.op == nv_core::flow::OP_REFILL && l.summary != FILLED_AGAIN_NOTE)
    else {
        return false;
    };
    !app.log[i + 1..]
        .iter()
        .any(|l| l.summary == FILLED_AGAIN_NOTE)
}

fn effect_name(e: &Effect) -> &'static str {
    match e {
        Effect::ReadPosting { .. } => "readPosting",
        Effect::PlanTailor => "planTailor",
        Effect::RequestGapFill { .. } => "requestGapFill",
        Effect::RenderVersion { .. } => "renderVersion",
        Effect::RaiseNeed { .. } => "raiseNeed",
        Effect::ClearNeed { .. } => "clearNeed",
        Effect::ApproveVersion { .. } => "approveVersion",
        Effect::FillForm { .. } => "fillForm",
        Effect::RunFillAgent { .. } => "runFillAgent",
        Effect::SaveAnswer { .. } => "saveAnswer",
        Effect::WriteSubmitIntent { .. } => "writeSubmitIntent",
        Effect::AllowSubmit => "allowSubmit",
        Effect::RecordProof { .. } => "recordProof",
        Effect::PauseAutomation => "pauseAutomation",
        Effect::ResumeAutomation => "resumeAutomation",
        Effect::ReleaseTab => "releaseTab",
        Effect::StartNext => "startNext",
        Effect::UploadStatus => "uploadStatus",
    }
}

/// Round 7: where an answer to this question is remembered for this application
/// (`direct::remember_scope` with the rules in force: a fact about the person everywhere, a
/// question naming the employer or the role that employer, a country-bound fact its country).
pub fn answer_scope(ctx: &Arc<HostCtx>, app: &Application, question: &str) -> AnswerScope {
    let rules = crate::services::rules::answer_rules(ctx);
    let c = nv_core::direct::classify(question, &[], nv_core::FormQuestionType::Text, &rules);
    nv_core::direct::remember_scope(
        question,
        &c,
        &app.company,
        &app.role,
        nv_core::answers::location_country(&app.location),
    )
}

/// `SaveAnswer`: the user left "Remember this" on (or approved an answer chosen for them); the
/// answer joins the library (confirmed) at `scope`, replacing an earlier answer worded the same
/// at that scope.
pub(crate) fn save_answer(
    ctx: &Arc<HostCtx>,
    question: &str,
    answer: &str,
    scope: &AnswerScope,
) -> Result<(), ProtoError> {
    let store = ctx.store()?;
    let norm = nv_core::answers::normalize_question(question);
    let existing = store
        .answers_for(&norm)
        .map_err(store_err)?
        .into_iter()
        .find(|a| &a.scope == scope);
    let kind = if answer.split_whitespace().count() > 12 {
        AnswerKind::Narrative
    } else {
        AnswerKind::Fact
    };
    let a = LibraryAnswer {
        id: existing.map(|a| a.id).unwrap_or_else(|| new_id("ans")),
        question_norm: norm,
        question: question.trim().to_string(),
        answer: answer.trim().to_string(),
        scope: scope.clone(),
        kind,
        confirmed: true,
    };
    store.upsert_answer(&a).map_err(store_err)
}
