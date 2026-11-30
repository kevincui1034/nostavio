//! The jobs catalog's wire methods (round 3, §3, §5.5): `jobs.search`, `jobs.points`,
//! `jobs.get`, `jobs.mark`, `jobs.seen`, and the catalog status `sys.status` carries.
//!
//! Reads run on the host's read-only connection (`HostCtx::reader`), never on the main store's
//! lock, so a search completes while the sweep writes; marks are written on the main one.
//! `jobs.get` builds the detail: the description's sections, the required and preferred skills
//! marked against the user's confirmed skills (round 4: read under `Settings::match_rules`, the
//! same reading the score's skills part counts), the stored score breakdown, the company's
//! other roles, the application on it, and the form's question coverage (labels and states
//! only).
//!
//! Owner: A (catalog).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use nv_core::{
    AnswerMode, CatalogStatus, JobCard, JobDetail, JobPoint, PostingKey, QuestionCoverage, Target,
    WorkspaceView,
};
use nv_proto::{
    Empty, Event, JOB_POINTS_MAX, JOBS_MARK_MAX, JOBS_PAGE_MAX, JobKeyParams, JobsMarkParams,
    JobsPage, JobsPointsParams, JobsSearchParams, ProtoError,
};
use nv_store::{JobQuery, Store};

use crate::ctx::{HostCtx, store_err};
use crate::run::util::publish;

/// `jobs.search`'s page size when the caller gives 0.
pub const DEFAULT_JOBS_PAGE: u32 = 50;
/// The company's other open roles `jobs.get` lists.
pub const SIBLINGS_MAX: u32 = 8;

#[derive(Default)]
pub struct JobsService {
    catalog: Mutex<CatalogStatus>,
    /// Bumps whenever search results may differ (`CatalogStatus::rev`, `JobsPage::rev`).
    rev: AtomicU64,
    /// The read connection was sized for catalog reads.
    tuned: AtomicBool,
}

/// The form's question coverage (area C's `coverage::question_coverage`), behind one seam.
fn coverage_of(ws: &WorkspaceView, target: &Target, mode: AnswerMode) -> Vec<QuestionCoverage> {
    nv_core::coverage::question_coverage(ws, target, mode)
}

impl JobsService {
    /// The catalog's work in progress, for `sys.status`.
    pub fn catalog_status(&self) -> CatalogStatus {
        let mut s = self.catalog.lock().map(|c| *c).unwrap_or_default();
        s.rev = self.rev.load(Ordering::SeqCst);
        s
    }

    /// Set the catalog's state and progress (the sweep, the backfill, the ranking pass). The
    /// caller publishes `sys.updated` when it wants clients to see it.
    pub fn set_catalog(&self, status: CatalogStatus) {
        if let Ok(mut c) = self.catalog.lock() {
            // The latest `roles.refresh` is [`JobsService::set_refresh`]'s; progress keeps it.
            let refresh = c.refresh;
            *c = status;
            c.refresh = refresh;
        }
    }

    /// Record the latest `roles.refresh` (round 4 correction). The caller publishes
    /// `sys.updated`.
    pub fn set_refresh(&self, run: nv_core::RefreshRun) {
        if let Ok(mut c) = self.catalog.lock() {
            c.refresh = run;
        }
    }

    /// The catalog changed: a new revision. Returns it.
    pub fn bump_rev(&self) -> u64 {
        self.rev.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The read connection, sized for catalog reads on first use.
    fn reader<'a>(&self, ctx: &'a Arc<HostCtx>) -> Result<MutexGuard<'a, Store>, ProtoError> {
        let reader = ctx.reader()?;
        if !self.tuned.swap(true, Ordering::SeqCst)
            && let Err(e) = reader.tune_for_catalog_reads()
        {
            tracing::warn!("sizing the catalog reader: {e}");
        }
        Ok(reader)
    }

    /// `jobs.search`: one page, the total, and the facets when asked.
    pub async fn search(
        &self,
        ctx: &Arc<HostCtx>,
        p: JobsSearchParams,
    ) -> Result<JobsPage, ProtoError> {
        let limit = match p.limit {
            0 => DEFAULT_JOBS_PAGE,
            n => n.min(JOBS_PAGE_MAX),
        };
        let reader = self.reader(ctx)?;
        let seen = reader.jobs_seen().map_err(store_err)?;
        let q = JobQuery {
            query: p.query,
            filters: p.filters,
            sort: p.sort,
            offset: p.offset,
            limit,
            now: ctx.now(),
            seen,
        };
        let (rows, total) = reader.search_jobs(&q).map_err(store_err)?;
        let facets = if p.facets {
            Some(reader.job_facets(&q).map_err(store_err)?)
        } else {
            None
        };
        let updated_at = reader.ranking_updated_at().map_err(store_err)?;
        // Round 5: applied before, worked out now from the history and the tracker.
        let applied = crate::services::import::applied_index(&reader)?;
        drop(reader);
        Ok(JobsPage {
            items: rows
                .iter()
                .map(|r| {
                    let mut c = r.card(seen);
                    crate::services::import::mark_applied(&mut c, &applied);
                    c
                })
                .collect(),
            total,
            offset: p.offset,
            limit,
            facets,
            rev: self.rev.load(Ordering::SeqCst),
            updated_at,
        })
    }

    /// `jobs.points`: the field drawing's dots for a query (at most `JOB_POINTS_MAX`).
    pub async fn points(
        &self,
        ctx: &Arc<HostCtx>,
        p: JobsPointsParams,
    ) -> Result<Vec<JobPoint>, ProtoError> {
        let reader = self.reader(ctx)?;
        let seen = reader.jobs_seen().map_err(store_err)?;
        let q = JobQuery {
            query: p.query,
            filters: p.filters,
            now: ctx.now(),
            seen,
            ..JobQuery::default()
        };
        reader.job_points(&q, JOB_POINTS_MAX).map_err(store_err)
    }

    /// `jobs.get`: everything the job detail shows. Reading a job never rescores it.
    pub async fn get(&self, ctx: &Arc<HostCtx>, p: JobKeyParams) -> Result<JobDetail, ProtoError> {
        let reader = self.reader(ctx)?;
        let seen = reader.jobs_seen().map_err(store_err)?;
        let row = reader
            .job(&p.key)
            .map_err(store_err)?
            .ok_or_else(|| ProtoError::not_found(format!("job {}", p.key)))?;
        let posting = reader
            .posting(&p.key)
            .map_err(store_err)?
            .ok_or_else(|| ProtoError::not_found(format!("posting {}", p.key)))?;
        let siblings = reader.siblings(&p.key, SIBLINGS_MAX).map_err(store_err)?;
        let ws = reader.workspace_view().map_err(store_err)?;
        let settings = reader.get_settings().map_err(store_err)?;
        // Round 5: the RULES page's skill words count as keyword rules.
        let settings = crate::services::rules::engine_settings(&reader, settings);
        let mode = settings.answers;
        let stored_target = reader.target(&p.key).map_err(store_err)?;
        // Round 5: applied before, worked out now from the history and the tracker.
        let applied = crate::services::import::applied_index(&reader)?;
        drop(reader);

        // The application's own parsed posting when there is one; else this posting, with the
        // form's questions when the board exposes them.
        let target = match stored_target {
            Some(t) => t,
            None => {
                let mut t = nv_core::facts::target_of(&posting, ctx.now());
                t.form_questions = posting.questions.clone();
                t
            }
        };
        let questions = coverage_of(&ws, &target, mode);
        // Round 4: the required and preferred skills under the user's keyword rules, read from
        // the posting as the score reads it, so the MATCH sheet and the stored breakdown agree.
        let skills =
            nv_core::facts::skills_view_for(&posting, &ws.skills, &settings.match_rules, ctx.now());
        let mut card = row.card(seen);
        crate::services::import::mark_applied(&mut card, &applied);
        Ok(JobDetail {
            card,
            url: posting.url.clone(),
            apply_url: posting.apply_url.clone(),
            sections: nv_core::facts::sections_of(&posting.description),
            facts: row.facts.clone(),
            skills,
            breakdown: row.matched.breakdown.clone(),
            questions_known: posting.questions_known,
            questions,
            siblings: siblings.iter().map(|s| s.card(seen)).collect(),
            application: row.application.clone(),
        })
    }

    /// `jobs.mark`: the same mark on up to `JOBS_MARK_MAX` jobs (one transaction); their cards
    /// after it, also published as `jobs.marked`. Marks on keys the catalog does not hold are
    /// kept (they apply if the posting is listed later) and return no card.
    pub async fn mark(
        &self,
        ctx: &Arc<HostCtx>,
        p: JobsMarkParams,
    ) -> Result<Vec<JobCard>, ProtoError> {
        if p.keys.is_empty() {
            return Err(ProtoError::bad_request("jobs.mark needs at least one key"));
        }
        if p.keys.len() > JOBS_MARK_MAX {
            return Err(ProtoError::bad_request(format!(
                "jobs.mark takes at most {JOBS_MARK_MAX} keys"
            )));
        }
        let mut keys: Vec<PostingKey> = Vec::with_capacity(p.keys.len());
        for k in p.keys {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        let now = ctx.now();
        {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    for k in &keys {
                        s.set_mark(k, p.mark, now)?;
                    }
                    Ok(())
                })
                .map_err(store_err)?;
        }
        let cards = {
            let reader = self.reader(ctx)?;
            let seen = reader.jobs_seen().map_err(store_err)?;
            let mut cards = Vec::with_capacity(keys.len());
            for k in &keys {
                if let Some(row) = reader.job(k).map_err(store_err)? {
                    cards.push(row.card(seen));
                }
            }
            cards
        };
        self.bump_rev();
        publish(
            ctx,
            Event::JobsMarked {
                cards: cards.clone(),
            },
        );
        Ok(cards)
    }

    /// `jobs.seen`: the user looked at the Jobs page now; later first sightings are new.
    pub async fn seen(&self, ctx: &Arc<HostCtx>) -> Result<Empty, ProtoError> {
        let now = ctx.now();
        let counts = {
            let store = ctx.store()?;
            store.set_jobs_seen(now).map_err(store_err)?;
            (
                store.jobs_count().map_err(store_err)?,
                store.jobs_new_count().map_err(store_err)?,
            )
        };
        let rev = self.bump_rev();
        publish(
            ctx,
            Event::JobsUpdated {
                total: counts.0,
                new: counts.1,
                rev,
                updated_at: now,
            },
        );
        Ok(Empty {})
    }
}
