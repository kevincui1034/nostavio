//! The persistent queue: one active application at a time, site-specific backoff, the pacing
//! rule (`Settings::pacing`), batch grants. Adding a link resolves it to a `PostingKey` first so
//! a pasted link and a feed result land on one application.
//!
//! - The queue order is the store's (`queue_position`); a retried application goes to the back.
//! - The worker starts the next queued application when nothing is being driven (no
//!   application `Working` or `Submitting`, the driver lane idle), fewer than
//!   `Tuning::max_parked` started applications wait for the user, the application's site is
//!   not backing off, and pacing allows one more submission to its employer.
//! - Every user action becomes the `AppEvent` the state machine expects; an action the machine
//!   ignores comes back as a `conflict` error carrying its reason.
//! - Round 3: a link on an account-gated portal (Workday, the vendor careers sites, iCIMS,
//!   Oracle, SmartRecruiters, Workable; keys from `portal::posting_key`) is accepted with a stub
//!   posting (company and role from the URL where it says them), completed by the browser read.
//!   Its company site (`portal::tenant_of_key`) is the unit of pacing: one application per
//!   company site at a time, `per_tenant_per_day`, `gated_min_gap_secs` between starts, and a
//!   day's backoff after a CAPTCHA, a second sign-in demand or "too many requests". Unknown sites
//!   are refused as before.
//! - Batches: `batch.create` stores a named grant for exactly the listed applications;
//!   `batch.approve` makes it live. While live, each covered application that is (or becomes)
//!   `ReadyToSubmit` on a portal with a known-form filler and known submit endpoints
//!   (Greenhouse, Lever) is approved by the grant, paced like any submission. Applications on
//!   other portals are never submitted by a grant. `batch.revoke` stops that at once.
//!
//! Owner: nv-host (core).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nv_core::{
    AppEvent, AppSource, AppStatus, Application, BUDGET_CONTINUE, BUDGET_STOP, CONSENT_AGREE,
    CONSENT_SKIP, Grant, LogEntry, NeedKind, Posting, PostingKey,
};
use nv_proto::{
    AddLinksParams, AddPostingParams, AddResult, AnswerParams, AppIdParams, ApproveVersionParams,
    BatchCreateParams, EditAnswerParams, Event, GrantIdParams, ProtoError, ReconcileParams,
    RejectedLink, StopParams,
};

use crate::ctx::{HostCtx, store_err};
use crate::run::fill::has_known_filler;
use crate::run::pacing::{
    self, BACKOFF_KEY, BackoffMap, PACING_KEY, PaceEntry, TENANT_BACKOFF_KEY, TENANT_STARTS_KEY,
    TenantStart, Verdict,
};
use crate::run::util::{
    apps_in, kv_json, kv_put, new_id, publish, publish_app, site_of, with_listing,
};

/// `kv` key: ids of the grants the user approved (`batch.approve`), still live unless revoked.
pub const BATCH_APPROVED_KEY: &str = "batch_approved";
/// `kv` key: `1` while the queue is paused.
pub const PAUSED_KEY: &str = "queue_paused";

#[derive(Default)]
pub struct Queue {
    paused: AtomicBool,
    wake: tokio::sync::Notify,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// One start decision at a time.
    start_lock: tokio::sync::Mutex<()>,
    /// One batch pass at a time.
    batch_lock: tokio::sync::Mutex<()>,
}

/// Statuses of an application that is started and not finished.
const STARTED: &[AppStatus] = &[
    AppStatus::Working,
    AppStatus::NeedsYou,
    AppStatus::ReadyToSubmit,
    AppStatus::Submitting,
];

impl Queue {
    /// Start the queue worker (picks the next queued application when pacing allows). The demo
    /// workspace starts paused, so its fixed states stay as they are until someone resumes.
    pub fn start(&self, ctx: &Arc<HostCtx>) {
        let paused = ctx.demo
            || ctx
                .store()
                .ok()
                .and_then(|s| s.kv_get(PAUSED_KEY).ok().flatten())
                .is_some_and(|v| v == "1");
        self.paused.store(paused, Ordering::SeqCst);
        let c = ctx.clone();
        let task = tokio::spawn(async move {
            loop {
                let tick = c.services.system.tuning().queue_tick;
                tokio::select! {
                    _ = c.services.queue.wake.notified() => {}
                    _ = tokio::time::sleep(tick) => {}
                }
                c.services.queue.tick(&c).await;
            }
        });
        if let Ok(mut t) = self.task.lock()
            && let Some(old) = t.replace(task)
        {
            old.abort();
        }
        self.poke();
    }

    pub fn shutdown(&self) {
        if let Ok(mut t) = self.task.lock()
            && let Some(h) = t.take()
        {
            h.abort();
        }
    }

    /// Look at the queue now (something changed).
    pub fn poke(&self) {
        self.wake.notify_one();
    }

    async fn tick(&self, ctx: &Arc<HostCtx>) {
        self.batch_check(ctx, None).await;
        if let Err(e) = self.try_start_next(ctx).await {
            tracing::warn!("queue: {}", e.message);
        }
    }

    /// Start the next application that may start now, if nothing is being driven.
    pub async fn try_start_next(&self, ctx: &Arc<HostCtx>) -> Result<Option<String>, ProtoError> {
        let _g = self.start_lock.lock().await;
        let rl = &ctx.services.runloop;
        let tuning = ctx.services.system.tuning();
        let (pick, active) = {
            let store = ctx.store()?;
            let active = !apps_in(&store, &[AppStatus::Working, AppStatus::Submitting])?.is_empty();
            // Round 6: nothing starts while a confinement check runs (it is refused while an
            // application runs, and holds the queue the other way round).
            if self.is_paused() || rl.busy() || active || ctx.services.automation.checking() {
                return {
                    drop(store);
                    ctx.services.awake.set(active || rl.busy());
                    Ok(None)
                };
            }
            let started = apps_in(&store, STARTED)?;
            if started.len() >= tuning.max_parked {
                return Ok(None);
            }
            let settings = store.get_settings().map_err(store_err)?;
            let log: Vec<PaceEntry> = kv_json(&store, PACING_KEY);
            let backoff: BackoffMap = kv_json(&store, BACKOFF_KEY);
            let tenant_backoff: BackoffMap = kv_json(&store, TENANT_BACKOFF_KEY);
            let starts: Vec<TenantStart> = kv_json(&store, TENANT_STARTS_KEY);
            let now = ctx.now();
            let mut pick = None;
            for id in store.queued_ids().map_err(store_err)? {
                let Some(app) = store.application(&id).map_err(store_err)? else {
                    continue;
                };
                if pacing::backing_off(&backoff, &site_of(&app), now).is_some() {
                    continue;
                }
                // Round 3: company sites on account-gated portals: one application at a time,
                // the per-site daily cap, the gap between starts, and the day's backoff.
                if let Some(t) = gated_tenant(&app) {
                    if pacing::backing_off(&tenant_backoff, &t, now).is_some() {
                        continue;
                    }
                    let in_progress = started
                        .iter()
                        .filter(|a| gated_tenant(a).as_deref() == Some(t.as_str()))
                        .count() as u32;
                    if !pacing::check_tenant(&settings.pacing, &starts, &t, in_progress, now)
                        .is_go()
                    {
                        continue;
                    }
                }
                let employer = pacing::employer_key(&app.company);
                let in_progress = started
                    .iter()
                    .filter(|a| pacing::employer_key(&a.company) == employer)
                    .count() as u32;
                if pacing::check(&settings.pacing, &log, &employer, in_progress, now).is_go() {
                    pick = Some(app.id);
                    break;
                }
            }
            (pick, active)
        };
        let Some(id) = pick else {
            ctx.services.awake.set(active);
            return Ok(None);
        };
        let (app, ignored) = rl.apply_id(ctx, &id, AppEvent::Started).await?;
        if ignored.is_none() && app.status == AppStatus::Working {
            ctx.services.awake.set(true);
            tracing::info!(app = %id, "started");
            if let Some(t) = gated_tenant(&app) {
                let store = ctx.store()?;
                let mut starts: Vec<TenantStart> = kv_json(&store, TENANT_STARTS_KEY);
                pacing::record_start(
                    &mut starts,
                    TenantStart {
                        application_id: app.id.clone(),
                        tenant: t,
                        at: ctx.now(),
                    },
                );
                kv_put(&store, TENANT_STARTS_KEY, &starts)?;
            }
            Ok(Some(id))
        } else {
            Ok(None)
        }
    }

    // ------------------------------------------------------------------ adding

    pub async fn add_links(
        &self,
        ctx: &Arc<HostCtx>,
        p: AddLinksParams,
    ) -> Result<AddResult, ProtoError> {
        let mut out = AddResult::default();
        let mut seen: HashMap<PostingKey, Application> = HashMap::new();
        for raw in p.links {
            let link = raw.trim().to_string();
            if link.is_empty() {
                continue;
            }
            let Some(key) = nv_core::posting_key(&link) else {
                let portal = nv_core::detect_portal(&link);
                let reason = if portal == nv_core::Portal::Other {
                    "Not a Greenhouse, Lever or Ashby job link.".to_string()
                } else {
                    format!(
                        "{} links are not supported yet; paste the posting's Greenhouse, Lever or Ashby link.",
                        portal.label()
                    )
                };
                out.rejected.push(RejectedLink {
                    link,
                    reason,
                    applied_before: false,
                });
                continue;
            };
            // The same posting twice in one paste: one application, listed as existing.
            if let Some(a) = seen.get(&key) {
                out.existing.push(a.clone());
                continue;
            }
            match self
                .add_key(
                    ctx,
                    &key,
                    Some(&link),
                    "Added from a pasted link.",
                    p.source,
                )
                .await
            {
                Ok(Added::New(a)) => {
                    seen.insert(key, a.clone());
                    out.added.push(a);
                }
                Ok(Added::Existing(a)) => {
                    seen.insert(key, a.clone());
                    out.existing.push(a);
                }
                Err(reason) => out.rejected.push(RejectedLink {
                    applied_before: reason.ends_with(APPLIED_BEFORE_AGAIN),
                    link,
                    reason,
                }),
            }
        }
        self.poke();
        Ok(out)
    }

    pub async fn add_postings(
        &self,
        ctx: &Arc<HostCtx>,
        p: AddPostingParams,
    ) -> Result<AddResult, ProtoError> {
        let mut out = AddResult::default();
        let mut seen: HashSet<PostingKey> = HashSet::new();
        for key in p.keys {
            if !seen.insert(key.clone()) {
                continue;
            }
            let how = match p.source {
                AppSource::Jobs => "Added from the Jobs page.",
                AppSource::Company => "Added from the company's other roles.",
                _ => "Added from matched roles.",
            };
            match self.add_key(ctx, &key, None, how, p.source).await {
                Ok(Added::New(a)) => out.added.push(a),
                Ok(Added::Existing(a)) => out.existing.push(a),
                Err(reason) => out.rejected.push(RejectedLink {
                    link: key.to_string(),
                    applied_before: reason.ends_with(APPLIED_BEFORE_AGAIN),
                    reason,
                }),
            }
        }
        self.poke();
        Ok(out)
    }

    /// One posting: the existing application for it, or a new queued one.
    async fn add_key(
        &self,
        ctx: &Arc<HostCtx>,
        key: &PostingKey,
        link: Option<&str>,
        how: &str,
        source: AppSource,
    ) -> Result<Added, String> {
        let existing = || -> Result<Option<Application>, String> {
            ctx.store()
                .map_err(|e| e.message)?
                .application_by_posting(key)
                .map_err(|e| e.to_string())
        };
        if let Some(a) = existing()? {
            return Ok(Added::Existing(with_listing(ctx, a)));
        }
        let stored = ctx
            .store()
            .map_err(|e| e.message)?
            .posting(key)
            .map_err(|e| e.to_string())?;
        let posting: Posting = match stored {
            Some(p) => p,
            // Round 3: an account-gated portal has no public board to fetch from: a stub from
            // the link, completed by the browser read in the Read stage.
            None if !key.portal.has_public_board() && link.is_some() => {
                let p = stub_posting(key, link.unwrap_or_default(), ctx.now());
                ctx.store()
                    .map_err(|e| e.message)?
                    .upsert_posting(&p)
                    .map_err(|e| e.to_string())?;
                tracing::info!(posting = %key, "a stub posting for a company-site link");
                p
            }
            None => match ctx.deps.feed.fetch_posting(key).await {
                Ok(p) => {
                    ctx.store()
                        .map_err(|e| e.message)?
                        .upsert_posting(&p)
                        .map_err(|e| e.to_string())?;
                    p
                }
                Err(nv_feed::FeedError::NotFound(_)) => {
                    return Err("That posting is not on its board (closed or removed).".into());
                }
                Err(e) => {
                    tracing::info!(posting = %key, "fetching a posting: {e}");
                    return Err("Could not read that posting from its board.".into());
                }
            },
        };
        // Round 5: a job applied to before (the history, the tracker) asks once when it is
        // launched from the catalog (`apps.add_posting`, where the mark shows): the first launch
        // is refused with the sentence, launching it again applies. A pasted link is the user's
        // own pick and is not asked (as in round 4).
        if link.is_none()
            && let Some(reason) = applied_before_asks(ctx, key, &posting.company, &posting.role)
        {
            return Err(reason);
        }
        let now = ctx.now();
        let app = Application {
            id: new_id("app"),
            posting: key.clone(),
            company: posting.company.clone(),
            role: posting.role.clone(),
            location: posting.location.clone(),
            url: if posting.url.trim().is_empty() {
                link.unwrap_or_default().to_string()
            } else {
                posting.url.clone()
            },
            status: AppStatus::Queued,
            intent_written: false,
            created: now,
            updated: now,
            log: vec![LogEntry {
                at: now,
                stage: None,
                op: "add".into(),
                summary: how.into(),
                bullets: Vec::new(),
            }],
            ..Application::default()
        };
        let stored = ctx.store().map_err(|e| e.message)?.upsert_application(&app);
        match stored {
            Ok(()) => {
                publish_app(ctx, &app);
                // Round 3: its tracking row (with the source) and the posting as it is now.
                crate::services::tracking::on_created(ctx, &app, &posting, source);
                Ok(Added::New(with_listing(ctx, app)))
            }
            Err(nv_store::StoreError::Conflict(_)) => match existing()? {
                Some(a) => Ok(Added::Existing(with_listing(ctx, a))),
                None => Err("Could not add that posting.".into()),
            },
            Err(e) => {
                tracing::warn!("adding an application: {e}");
                Err("Could not add that posting.".into())
            }
        }
    }

    // ------------------------------------------------------------------ user actions

    /// Apply a user's event; an ignored one is a conflict carrying the machine's reason.
    async fn user_event(
        &self,
        ctx: &Arc<HostCtx>,
        id: &str,
        event: AppEvent,
    ) -> Result<Application, ProtoError> {
        let (app, ignored) = ctx.services.runloop.apply_id(ctx, id, event).await?;
        self.poke();
        match ignored {
            Some(why) => Err(ProtoError::conflict(why)),
            None => Ok(with_listing(ctx, app)),
        }
    }

    pub async fn answer(
        &self,
        ctx: &Arc<HostCtx>,
        p: AnswerParams,
    ) -> Result<Application, ProtoError> {
        let app = ctx.services.runloop.load(ctx, &p.application_id)?;
        let need = app
            .needs
            .iter()
            .find(|n| n.id == p.need_id)
            .cloned()
            .ok_or_else(|| ProtoError::not_found(format!("open need {}", p.need_id)))?;
        if need.kind == NeedKind::ApproveSubmit {
            return Err(ProtoError::conflict(
                "a submission is approved with apps.approve_submit",
            ));
        }
        let value = well_known(need.kind, &p.value, &need.options);
        self.user_event(
            ctx,
            &p.application_id,
            AppEvent::NeedAnswered {
                need_id: p.need_id,
                value,
                save: p.save,
            },
        )
        .await
    }

    /// Round 7: `apps.edit_answer`. While the application waits for its submit approval (and
    /// the user does not hold the tab), the answer to `question` is changed on the open form,
    /// read back, recorded as the user's own, remembered at its scope (the correction replaces
    /// what a rule chose) and logged (the question only).
    pub async fn edit_answer(
        &self,
        ctx: &Arc<HostCtx>,
        p: EditAnswerParams,
    ) -> Result<Application, ProtoError> {
        let rl = &ctx.services.runloop;
        let app = rl.load(ctx, &p.application_id)?;
        if app.status != AppStatus::ReadyToSubmit {
            return Err(ProtoError::conflict(
                "An answer can be changed while the application waits for your approval.",
            ));
        }
        if app.taken_over {
            return Err(ProtoError::conflict("Hand the tab back first."));
        }
        let value = p.value.trim();
        if value.is_empty() {
            return Err(ProtoError::bad_request("The answer is empty."));
        }
        let key = |s: &str| s.trim().to_lowercase();
        let answer = app
            .answers
            .iter()
            .find(|a| key(&a.question) == key(&p.question))
            .cloned()
            .ok_or_else(|| ProtoError::not_found(format!("answer to {}", p.question)))?;
        let placed = crate::run::fill::edit_on_page(ctx, &app, &answer, value)
            .await
            .map_err(ProtoError::conflict)?;
        let q = answer.question.clone();
        let v = placed.clone();
        rl.patch(ctx, &app.id, move |x| {
            for a in x.answers.iter_mut().filter(|a| key(&a.question) == key(&q)) {
                a.answer = v.clone();
                a.words = u32::try_from(v.split_whitespace().count()).unwrap_or(u32::MAX);
                a.source = nv_core::RowSource::User;
                a.confidence = nv_core::Confidence::Ok;
                a.rule = None;
                a.rule_note = None;
                a.library_id = None;
            }
        })
        .await;
        let scope = crate::services::runloop::answer_scope(ctx, &app, &answer.question);
        match crate::services::runloop::save_answer(ctx, &answer.question, &placed, &scope) {
            Ok(()) => crate::run::util::publish_bank(ctx),
            Err(e) => tracing::warn!(app = %app.id, "saving a corrected answer: {}", e.message),
        }
        rl.log_line(
            ctx,
            &app.id,
            "answer",
            &format!(
                "You changed the answer to \"{}\" before approving; saved as yours.",
                crate::run::confirm::short(answer.question.trim(), 120)
            ),
        )
        .await;
        let app = rl.load(ctx, &p.application_id)?;
        Ok(with_listing(ctx, app))
    }

    pub async fn approve_version(
        &self,
        ctx: &Arc<HostCtx>,
        p: ApproveVersionParams,
    ) -> Result<Application, ProtoError> {
        let app = ctx.services.runloop.load(ctx, &p.application_id)?;
        if app.version_id.as_deref() != Some(p.version_id.as_str()) {
            return Err(ProtoError::conflict(
                "that version is not the one awaiting approval",
            ));
        }
        self.user_event(
            ctx,
            &p.application_id,
            AppEvent::VersionApproved {
                version_id: p.version_id,
            },
        )
        .await
    }

    /// `apps.approve_submit`. On a multi-step site whose tab is gone (the host restarted since
    /// the form was filled), the approval is NOT used: it was given for a form that has to be
    /// walked again. The application goes back through the step driver (`AppEvent::FillAgain`)
    /// and asks for a fresh approval at the review; a submission only ever follows an approval
    /// given for the form as it stands.
    pub async fn approve_submit(
        &self,
        ctx: &Arc<HostCtx>,
        p: AppIdParams,
    ) -> Result<Application, ProtoError> {
        let rl = &ctx.services.runloop;
        let app = rl.load(ctx, &p.application_id)?;
        if crate::run::wizard::is_wizard(&app)
            && app.status == AppStatus::ReadyToSubmit
            && !app.taken_over
            && rl.tab_for(&app.id).is_none()
        {
            tracing::info!(app = %app.id, "approval with the tab gone: the form is walked again");
            return self
                .user_event(ctx, &p.application_id, AppEvent::FillAgain)
                .await;
        }
        self.user_event(
            ctx,
            &p.application_id,
            AppEvent::SubmitApproved { grant_id: None },
        )
        .await
    }

    pub async fn stop(&self, ctx: &Arc<HostCtx>, p: StopParams) -> Result<Application, ProtoError> {
        let reason = p
            .reason
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| "Stopped by you.".into());
        self.user_event(ctx, &p.application_id, AppEvent::Stop { reason })
            .await
    }

    pub async fn retry(
        &self,
        ctx: &Arc<HostCtx>,
        p: AppIdParams,
    ) -> Result<Application, ProtoError> {
        self.user_event(ctx, &p.application_id, AppEvent::Retry)
            .await
    }

    pub async fn reconcile(
        &self,
        ctx: &Arc<HostCtx>,
        p: ReconcileParams,
    ) -> Result<Application, ProtoError> {
        let app = ctx.services.runloop.load(ctx, &p.application_id)?;
        if app.status != AppStatus::Uncertain {
            return Err(ProtoError::conflict(
                "only an uncertain submission is settled",
            ));
        }
        let event = if p.submitted {
            let proof = crate::run::submit::reconciled_proof(
                ctx,
                &app,
                p.confirmation_id
                    .map(|c| c.trim().to_string())
                    .filter(|c| !c.is_empty()),
            );
            AppEvent::Reconciled {
                submitted: true,
                proof: Some(proof),
            }
        } else {
            match ctx.store()?.resolve_intent(&app.id, None, ctx.now()) {
                Ok(()) | Err(nv_store::StoreError::NotFound { .. }) => {}
                Err(nv_store::StoreError::Conflict(_)) => {
                    return Err(ProtoError::conflict(
                        "the journal holds proof of this submission",
                    ));
                }
                Err(e) => return Err(store_err(e)),
            }
            AppEvent::Reconciled {
                submitted: false,
                proof: None,
            }
        };
        self.user_event(ctx, &p.application_id, event).await
    }

    // ------------------------------------------------------------------ batches

    pub async fn batch_create(
        &self,
        ctx: &Arc<HostCtx>,
        p: BatchCreateParams,
    ) -> Result<Grant, ProtoError> {
        let name = p.name.trim().to_string();
        if name.is_empty() {
            return Err(ProtoError::bad_request("a batch needs a name"));
        }
        let mut ids: Vec<String> = Vec::new();
        for id in p.application_ids {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            return Err(ProtoError::bad_request(
                "a batch needs at least one application",
            ));
        }
        for id in &ids {
            ctx.services.runloop.load(ctx, id)?;
        }
        let grant = Grant {
            id: new_id("grant"),
            name,
            application_ids: ids.clone(),
            created: ctx.now(),
            expires: p.expires,
            revoked: false,
        };
        ctx.store()?.upsert_grant(&grant).map_err(store_err)?;
        for id in &ids {
            let g = grant.id.clone();
            ctx.services
                .runloop
                .patch(ctx, id, move |a| a.grant_id = Some(g))
                .await;
        }
        Ok(grant)
    }

    pub async fn batch_approve(
        &self,
        ctx: &Arc<HostCtx>,
        p: GrantIdParams,
    ) -> Result<Grant, ProtoError> {
        let grant = {
            let store = ctx.store()?;
            let g = store
                .grant(&p.grant_id)
                .map_err(store_err)?
                .ok_or_else(|| ProtoError::not_found(format!("grant {}", p.grant_id)))?;
            if g.revoked {
                return Err(ProtoError::conflict("that batch was revoked"));
            }
            if g.expires.is_some_and(|e| ctx.now() >= e) {
                return Err(ProtoError::conflict("that batch has expired"));
            }
            let mut approved: Vec<String> = kv_json(&store, BATCH_APPROVED_KEY);
            if !approved.contains(&g.id) {
                approved.push(g.id.clone());
                kv_put(&store, BATCH_APPROVED_KEY, &approved)?;
            }
            g
        };
        self.batch_check(ctx, None).await;
        Ok(grant)
    }

    pub async fn batch_revoke(
        &self,
        ctx: &Arc<HostCtx>,
        p: GrantIdParams,
    ) -> Result<Grant, ProtoError> {
        let _g = self.batch_lock.lock().await;
        let store = ctx.store()?;
        let grant = store.revoke_grant(&p.grant_id).map_err(store_err)?;
        let mut approved: Vec<String> = kv_json(&store, BATCH_APPROVED_KEY);
        approved.retain(|g| g != &grant.id);
        kv_put(&store, BATCH_APPROVED_KEY, &approved)?;
        Ok(grant)
    }

    /// Approve, by their live grants, the covered applications that are ready (all, or one).
    pub async fn batch_check(&self, ctx: &Arc<HostCtx>, only: Option<&str>) {
        let _g = self.batch_lock.lock().await;
        let candidates: Vec<(Application, String)> = {
            let Ok(store) = ctx.store() else { return };
            let approved: Vec<String> = kv_json(&store, BATCH_APPROVED_KEY);
            if approved.is_empty() {
                return;
            }
            let grants: Vec<Grant> = store
                .grants()
                .unwrap_or_default()
                .into_iter()
                .filter(|g| approved.contains(&g.id))
                .collect();
            let ready = apps_in(&store, &[AppStatus::ReadyToSubmit]).unwrap_or_default();
            let settings = store.get_settings().unwrap_or_default();
            let mut log: Vec<PaceEntry> = kv_json(&store, PACING_KEY);
            let now = ctx.now();
            let mut out = Vec::new();
            for app in ready {
                if only.is_some_and(|o| o != app.id)
                    || !has_known_filler(app.posting.portal)
                    || app.taken_over
                    || app.needs.iter().any(|n| n.kind != NeedKind::ApproveSubmit)
                {
                    continue;
                }
                let Some(g) = grants.iter().find(|g| g.covers(&app.id, now)) else {
                    continue;
                };
                let employer = pacing::employer_key(&app.company);
                match pacing::check(&settings.pacing, &log, &employer, 0, now) {
                    Verdict::Go => {
                        // Count it now, so a second one in this pass is paced too.
                        pacing::record(
                            &mut log,
                            PaceEntry {
                                application_id: app.id.clone(),
                                employer,
                                at: now,
                            },
                        );
                        out.push((app, g.id.clone()));
                    }
                    Verdict::Wait { why, .. } => {
                        tracing::info!(app = %app.id, why, "batch submission waits for pacing");
                    }
                }
            }
            out
        };
        for (app, grant_id) in candidates {
            let r = ctx
                .services
                .runloop
                .apply_id(
                    ctx,
                    &app.id,
                    AppEvent::SubmitApproved {
                        grant_id: Some(grant_id),
                    },
                )
                .await;
            if let Err(e) = r {
                tracing::warn!(app = %app.id, "batch approval: {}", e.message);
            }
        }
    }

    // ------------------------------------------------------------------ pause

    /// Pause or resume picking new applications (tray, settings).
    pub fn set_paused(&self, ctx: &Arc<HostCtx>, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
        if let Ok(store) = ctx.store() {
            let _ = store.kv_set(PAUSED_KEY, if paused { "1" } else { "0" });
        }
        if let Ok(status) = crate::reads::sys_status(ctx) {
            publish(ctx, Event::SysUpdated(status));
        }
        self.poke();
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
}

enum Added {
    New(Application),
    Existing(Application),
}

/// Round 5: `kv` key: the postings whose applied-before question was asked (each asks once).
pub const APPLIED_ASKED_KEY: &str = "applied_before_asked";

/// Round 5 (§2.3): the launch question for a job applied to before (`Already applied on
/// 2026-03-14 as Platform Engineer. Launch it again to apply anyway.`), the first time only;
/// `None` when the job was not applied to, or the question was already asked. A store failure
/// never blocks a launch.
fn applied_before_asks(
    ctx: &Arc<HostCtx>,
    key: &PostingKey,
    company: &str,
    role: &str,
) -> Option<String> {
    let store = ctx.store().ok()?;
    let found = crate::services::import::applied_index(&store)
        .ok()?
        .find(company, role)?;
    let mut asked: Vec<String> = kv_json(&store, APPLIED_ASKED_KEY);
    let k = key.to_string();
    if asked.contains(&k) {
        return None;
    }
    asked.push(k);
    if let Err(e) = kv_put(&store, APPLIED_ASKED_KEY, &asked) {
        tracing::warn!("recording the applied-before question: {}", e.message);
        return None;
    }
    Some(format!(
        "{} {APPLIED_BEFORE_AGAIN}",
        nv_core::import_review::applied_before_sentence(&found)
    ))
}

/// What the applied-before refusal ends with.
pub const APPLIED_BEFORE_AGAIN: &str = "Launch it again to apply anyway.";

/// The company-site key (`pacing::tenant_key`) of an application on an account-gated portal.
fn gated_tenant(app: &Application) -> Option<String> {
    if !crate::run::wizard::is_wizard(app) {
        return None;
    }
    let t = crate::run::wizard::tenant_of_app(app)?;
    Some(pacing::tenant_key(app.posting.portal, &t))
}

/// `acme-corp` -> `Acme Corp`.
fn title_words(slug: &str) -> String {
    slug.split(['-', '_', '.', '+', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A stub posting for a pasted link on an account-gated portal (Workday, the vendor careers
/// sites, iCIMS, Oracle, SmartRecruiters, Workable): the company and role guessed from the URL
/// where it says them, the original URL kept, the apply link where the family's shape is known.
/// The Read stage completes it in the browser (schema.org `JobPosting`, else the page text);
/// unofficial JSON endpoints are never used.
pub fn stub_posting(key: &PostingKey, link: &str, now: nv_core::Timestamp) -> Posting {
    let url = reqwest::Url::parse(link.trim()).ok();
    let segs: Vec<String> = url
        .as_ref()
        .and_then(|u| {
            u.path_segments()
                .map(|s| s.filter(|x| !x.is_empty()).map(str::to_string).collect())
        })
        .unwrap_or_default();
    let tenant = nv_core::portal::tenant_of_key(key).unwrap_or_else(|| key.board.clone());
    let company = {
        const GENERIC: &[&str] = &[
            "www",
            "careers",
            "career",
            "jobs",
            "job",
            "apply",
            "recruiting",
        ];
        let first = tenant
            .split('.')
            .map(|l| l.trim_start_matches("careers-").trim_start_matches("jobs-"))
            .find(|l| !GENERIC.contains(l) && !l.is_empty())
            .unwrap_or_default()
            .to_string();
        title_words(&first)
    };
    let role = {
        let seg_after = |name: &str, skip: usize| {
            segs.iter()
                .position(|s| s.eq_ignore_ascii_case(name))
                .and_then(|i| segs.get(i + skip))
                .cloned()
        };
        let slug = match key.portal {
            nv_core::Portal::Workday => segs
                .iter()
                .rev()
                .find(|s| s.contains('_') && !s.eq_ignore_ascii_case("apply"))
                .and_then(|s| s.rsplit_once('_').map(|(slug, _)| slug.to_string())),
            nv_core::Portal::Avature => {
                seg_after("JobDetail", 1).filter(|s| !s.chars().all(|c| c.is_ascii_digit()))
            }
            nv_core::Portal::Icims => seg_after("jobs", 2)
                .filter(|s| !matches!(s.as_str(), "job" | "login" | "apply" | "candidate")),
            nv_core::Portal::SmartRecruiters => segs
                .get(1)
                .and_then(|s| s.split_once('-').map(|(_, rest)| rest.to_string())),
            _ => None,
        };
        slug.map(|s| title_words(&s)).unwrap_or_default()
    };
    let apply_url = match (key.portal, url.as_ref()) {
        (nv_core::Portal::Workday, Some(u)) => {
            let origin = u.origin().ascii_serialization();
            let loopback = matches!(u.host_str(), Some("127.0.0.1" | "localhost"));
            let last = segs.last().cloned().unwrap_or_default();
            if last.eq_ignore_ascii_case("apply") {
                format!("{origin}/{}", segs.join("/"))
            } else if loopback && segs.len() >= 6 && segs[0] == "wd" {
                // The loopback replica's apply route drops the location segment.
                format!("{origin}/wd/{}/{}/job/{last}/apply", segs[1], segs[2])
            } else {
                format!("{origin}/{}/apply", segs.join("/"))
            }
        }
        (nv_core::Portal::Avature, Some(u)) => {
            let origin = u.origin().ascii_serialization();
            match segs.iter().position(|s| s.eq_ignore_ascii_case("careers")) {
                Some(i) => format!(
                    "{origin}/{}/ApplicationMethods?jobId={}",
                    segs[..=i].join("/"),
                    key.id
                ),
                None => String::new(),
            }
        }
        (nv_core::Portal::Icims, Some(u)) => {
            let origin = u.origin().ascii_serialization();
            match segs.iter().position(|s| s.eq_ignore_ascii_case("jobs")) {
                Some(i) if segs.len() > i + 2 => {
                    format!("{origin}/{}/login", segs[..i + 3].join("/"))
                }
                _ => String::new(),
            }
        }
        _ => String::new(),
    };
    Posting {
        key: key.clone(),
        company,
        role,
        url: link.trim().to_string(),
        apply_url,
        questions_known: false,
        fetched_at: now,
        requisition_id: key.id.to_uppercase(),
        ..Posting::default()
    }
}

/// The well-known values for budget and consent needs, from the words people use.
fn well_known(kind: NeedKind, value: &str, options: &[String]) -> String {
    let v = value.trim();
    let low = v.to_lowercase();
    match kind {
        NeedKind::Budget => match low.as_str() {
            "continue" | "yes" | "ok" | "keep going" | "go on" => BUDGET_CONTINUE.into(),
            "stop" | "no" | "cancel" => BUDGET_STOP.into(),
            _ => v.into(),
        },
        NeedKind::Consent => {
            if options.iter().any(|o| o.trim().eq_ignore_ascii_case(v)) {
                return v.into();
            }
            match low.as_str() {
                "agree" | "yes" | "true" | "i agree" | "accept" | "ok" => CONSENT_AGREE.into(),
                "skip" | "no" | "false" | "decline" | "disagree" => CONSENT_SKIP.into(),
                _ => v.into(),
            }
        }
        _ => v.into(),
    }
}
