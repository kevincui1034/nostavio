//! The jobs feed and the catalog's writers (round 3, §2.3, §5.5).
//!
//! - **Sweep** (at start when the catalog is stale, on a timer, on `roles.refresh`): the boards
//!   come from the `boards` table (seeded once by the boards service; an empty table falls back
//!   to `Settings::boards`, else the starter list `desktop/fixtures/boards.json`, in memory).
//!   Each board is read through `ctx.deps.feed`; its health is recorded on its row. Postings are
//!   stored; facts are derived (`nv_core::facts`) only for postings whose `content_hash`
//!   changed, off the store lock, and written in chunks of [`CHUNK`]. A board read
//!   successfully closes its postings that are gone (`closed_ms`) and reopens the ones that
//!   came back; queued applications for a closed posting stop with `Posting closed`. Closed
//!   postings past `Settings::catalog.closed_retention_days` are pruned (never one that is saved
//!   or has an application). Then the ranking pass, and `jobs.updated` and `roles.updated`.
//! - **Ranking pass** ([`FeedService::rerank`], debounced 2 s after preferences, confirmed
//!   skills or a bank import change; and after each sweep and the backfill):
//!   `nv_core::rank::score_all_with` over the rows the stability rule picks (content changed,
//!   the ranking signature changed, never scored, or a freshness boundary crossed), off the
//!   lock; duplicates folded over the whole catalog; scores written in chunks. Round 4: under
//!   `Settings::match_rules` and the user's years of experience from the bank's jobs, both part
//!   of the ranking signature (so saving the rules re-ranks through this same path).
//! - **Backfill** (a start task, once per database: kv [`BACKFILL_KEY`]): postings stored before
//!   round 3 get their `jobs` rows in chunks of [`CHUNK`]; the retired `closed_postings` kv list
//!   is folded into `closed_ms` and deleted.
//!
//! The sweep, the ranking pass and the backfill take one async lock (never two at once);
//! searches never wait on it (they read on `HostCtx::reader`). `HostStatus::catalog` reports
//! progress (`Sweeping`, `Indexing` done of total, `Ranking`), each step published as
//! `sys.updated`.
//!
//! The demo workspace is a fixed picture: nothing here runs on it.
//!
//! Owner: nv-host (core); round 3: A (catalog).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nv_core::facts::{content_hash, derive, target_of};
use nv_core::rank::{
    DedupeRow, JobScore, MatchContext, dedupe, needs_rescore, rank_sig_with, score_parsed,
};
use nv_core::{
    AppEvent, AppStatus, BoardRef, CatalogState, CatalogStatus, JobFacts, Posting, PostingKey,
    Timestamp,
};
use nv_proto::{Empty, Event, ProtoError};
use nv_store::{JobWrite, Store, SweepOutcome};

use crate::ctx::{HostCtx, store_err};
use crate::run::util::{apps_in, kv_json, publish};

/// The starter boards, used until the user sets their own.
pub const STARTER_BOARDS: &str = include_str!("../../../../fixtures/boards.json");
/// `kv` key, retired in round 3: posting keys (strings) no longer listed by their boards. The
/// backfill folds it into `jobs.closed_ms` and deletes it.
pub const CLOSED_KEY: &str = "closed_postings";
/// `kv` key: the backfill ran (`1`).
pub const BACKFILL_KEY: &str = "catalog.backfill_done";
/// Postings derived and written per transaction.
pub const CHUNK: usize = 200;
/// Rows scored per pass of the blocking pool.
const SCORE_CHUNK: usize = 2_000;
/// Scores written per transaction.
const WRITE_CHUNK: usize = 2_000;
/// A ranking pass waits this long after the last trigger.
pub const RERANK_DEBOUNCE: Duration = Duration::from_secs(2);
/// `kv` key: the facts version (`nv_core::facts::FACTS_VERSION`) the stored facts were last
/// brought up to by [`FeedService::refresh_stored`].
pub const FACTS_KEY: &str = "catalog.facts_version";
/// Stored postings read, re-derived and written per transaction at start.
const REDERIVE_CHUNK: usize = 2_000;
/// The pure parsing uses at most this many threads.
const MAX_THREADS: usize = 8;

#[derive(Default)]
pub struct FeedService {
    running: AtomicBool,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    backfill_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// The catalog's writers (sweep, ranking pass, backfill) take this one at a time.
    catalog: tokio::sync::Mutex<()>,
    /// The latest rerank request (the debounce keeps only the last).
    rerank_gen: AtomicU64,
}

/// What one ranking pass scores under: the user's preferences, match rules, skills and years
/// of experience from the bank's jobs, and the ranking signature they give.
struct Scoring {
    prefs: nv_core::Preferences,
    rules: nv_core::MatchRules,
    skills: Vec<nv_core::Skill>,
    years: Option<f64>,
    sig: String,
}

impl Scoring {
    fn load(ctx: &Arc<HostCtx>, now: Timestamp) -> Result<Scoring, ProtoError> {
        let store = ctx.store()?;
        let settings = store.get_settings().map_err(store_err)?;
        // Round 5: the RULES page's skill words count as keyword rules.
        let settings = crate::services::rules::engine_settings(&store, settings);
        let identity = store.identity().map_err(store_err)?;
        let notes = store.notes().map_err(store_err)?;
        let skills = store.skills().map_err(store_err)?;
        let years = nv_core::experience::years_of_experience(&identity, &notes, now);
        let sig = rank_sig_with(&MatchContext::new(
            &settings.preferences,
            &skills,
            &settings.match_rules,
            years,
        ));
        Ok(Scoring {
            prefs: settings.preferences,
            rules: settings.match_rules,
            skills,
            years,
            sig,
        })
    }

    fn context(&self) -> MatchContext<'_> {
        MatchContext::new(&self.prefs, &self.skills, &self.rules, self.years)
    }
}

/// One derived posting, ready to write.
struct Derived {
    posting: Posting,
    facts: JobFacts,
    hash: String,
}

fn derive_one(posting: Posting, now: Timestamp) -> Derived {
    let target = target_of(&posting, now);
    let facts = derive(&posting, &target);
    let hash = content_hash(&posting);
    Derived {
        posting,
        facts,
        hash,
    }
}

/// The threads the pure parsing may use (the PC's cores, at most [`MAX_THREADS`]).
fn threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(1, MAX_THREADS)
}

/// `f` over `items` on up to [`threads`] scoped threads, in order. The parsing is pure, so the
/// result is the same as one thread's.
fn par_map<T: Send, U: Send>(items: Vec<T>, f: impl Fn(T) -> U + Sync) -> Vec<U> {
    let n = threads();
    if n <= 1 || items.len() < 64 {
        return items.into_iter().map(f).collect();
    }
    let per = items.len().div_ceil(n);
    let mut chunks: Vec<Vec<T>> = Vec::with_capacity(n);
    let mut it = items.into_iter();
    loop {
        let c: Vec<T> = it.by_ref().take(per).collect();
        if c.is_empty() {
            break;
        }
        chunks.push(c);
    }
    let f = &f;
    std::thread::scope(|s| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|c| s.spawn(move || c.into_iter().map(f).collect::<Vec<U>>()))
            .collect();
        let mut out = Vec::new();
        for h in handles {
            match h.join() {
                Ok(part) => out.extend(part),
                // A panic in the parser is a bug; re-raise it on this thread.
                Err(e) => std::panic::resume_unwind(e),
            }
        }
        out
    })
}

fn derive_all(postings: Vec<Posting>, now: Timestamp) -> Vec<Derived> {
    par_map(postings, |p| derive_one(p, now))
}

/// CPU work off the async workers.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ProtoError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| ProtoError::internal("the catalog worker stopped"))
}

/// Write derived rows in one transaction. `seen`: when the board listed them (`None`: the
/// posting's own fetch time, for the backfill).
fn write_rows(store: &Store, rows: &[Derived], seen: Option<Timestamp>) -> Result<(), ProtoError> {
    let ids: Vec<String> = rows
        .iter()
        .map(|d| nv_core::jd::slug(&d.posting.company))
        .collect();
    let writes: Vec<JobWrite<'_>> = rows
        .iter()
        .zip(&ids)
        .map(|(d, id)| JobWrite {
            posting: &d.posting,
            facts: &d.facts,
            company_id: id,
            content_hash: &d.hash,
            seen: seen.unwrap_or(d.posting.fetched_at),
        })
        .collect();
    store.upsert_jobs(&writes).map_err(store_err)
}

fn board_id(portal: nv_core::Portal, board: &str) -> (nv_core::Portal, String) {
    (portal, board.trim().to_ascii_lowercase())
}

/// The boards this sweep read successfully for the first time: a board in the table with no
/// successful sweep recorded yet, or (boards from the settings or the starter list) one with no
/// row in the catalog yet.
fn first_successful(
    store: &Store,
    report: &nv_feed::SweepReport,
    from_table: bool,
) -> Result<HashSet<(nv_core::Portal, String)>, ProtoError> {
    let recorded: HashMap<(nv_core::Portal, String), bool> = if from_table {
        store
            .boards()
            .map_err(store_err)?
            .into_iter()
            .map(|b| (board_id(b.portal, &b.board), b.last_ok.is_some()))
            .collect()
    } else {
        HashMap::new()
    };
    let mut out = HashSet::new();
    for b in &report.swept {
        let id = board_id(b.portal, &b.board);
        let first = match recorded.get(&id) {
            Some(ok_before) => !ok_before,
            None => !store.board_has_jobs(b.portal, &id.1).map_err(store_err)?,
        };
        if first {
            out.insert(id);
        }
    }
    Ok(out)
}

/// One line for a board's failure (a status, a timeout; never a body).
fn one_line(e: &nv_feed::FeedError) -> String {
    let s = e.to_string();
    let line = s.lines().next().unwrap_or("").trim();
    line.chars().take(160).collect()
}

impl FeedService {
    /// Start the backfill and the scheduled refresh (not on the demo workspace, whose catalog
    /// is fixed).
    pub fn start(&self, ctx: &Arc<HostCtx>) {
        if ctx.demo {
            return;
        }
        let c = ctx.clone();
        let backfill = tokio::spawn(async move {
            if let Err(e) = c.services.feed.backfill(&c).await {
                tracing::warn!("catalog backfill: {}", e.message);
            }
            // Round 4 correction: a catalog stored by an older version (facts version, scorer
            // version, rules) is brought up to date from the stored postings, now.
            match c.services.feed.refresh_stored(&c).await {
                Ok((0, 0)) => {}
                Ok((rederived, rescored)) => {
                    tracing::info!(rederived, rescored, "stored catalog brought up to date")
                }
                Err(e) => tracing::warn!("catalog refresh at start: {}", e.message),
            }
        });
        if let Ok(mut t) = self.backfill_task.lock()
            && let Some(old) = t.replace(backfill)
        {
            old.abort();
        }
        let tuning = ctx.services.system.tuning();
        if tuning.feed_interval.is_zero() {
            return;
        }
        let c = ctx.clone();
        let task = tokio::spawn(async move {
            let stale = c
                .store()
                .ok()
                .and_then(|s| s.ranking_updated_at().ok().flatten())
                .is_none_or(|t| c.now().secs_since(t) > tuning.feed_stale.as_secs() as i64);
            if !stale {
                tokio::time::sleep(tuning.feed_interval).await;
            }
            loop {
                c.services.feed.sweep_once(&c).await;
                tokio::time::sleep(tuning.feed_interval).await;
            }
        });
        if let Ok(mut t) = self.task.lock()
            && let Some(old) = t.replace(task)
        {
            old.abort();
        }
    }

    pub fn shutdown(&self) {
        for slot in [&self.task, &self.backfill_task] {
            if let Ok(mut t) = slot.lock()
                && let Some(h) = t.take()
            {
                h.abort();
            }
        }
    }

    /// `roles.refresh`: start a sweep now in the background (when one is already running, that
    /// one is waited for). Round 4 correction: the start and the end are published as
    /// `HostStatus::catalog.refresh` (`sys.updated`), so the window can show that the refresh
    /// it asked for is running and when it finished.
    pub async fn refresh(&self, ctx: &Arc<HostCtx>) -> Result<Empty, ProtoError> {
        ctx.services.jobs.set_refresh(nv_core::RefreshRun {
            started_at: Some(ctx.now()),
            finished_at: None,
            ok: false,
        });
        self.publish_status(ctx);
        let c = ctx.clone();
        tokio::spawn(async move {
            let feed = &c.services.feed;
            let ok = match feed.sweep_once(&c).await {
                Some(ok) => ok,
                None => {
                    // Another sweep was running: this refresh ends with it.
                    while feed.is_running() {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                    true
                }
            };
            let mut run = c.services.jobs.catalog_status().refresh;
            run.finished_at = Some(c.now());
            run.ok = ok;
            c.services.jobs.set_refresh(run);
            feed.publish_status(&c);
        });
        Ok(Empty {})
    }

    /// A sweep is running (or waiting for the catalog's lock).
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// One sweep, unless one is already running. `Some(true)` when it ran without an error,
    /// `Some(false)` when it failed, `None` when another sweep was running.
    pub async fn sweep_once(&self, ctx: &Arc<HostCtx>) -> Option<bool> {
        if self.running.swap(true, Ordering::SeqCst) {
            return None;
        }
        let started = std::time::Instant::now();
        let r = self.sweep(ctx).await;
        self.idle(ctx);
        self.running.store(false, Ordering::SeqCst);
        match r {
            Ok((total, boards)) => {
                tracing::info!(
                    total,
                    boards,
                    secs = started.elapsed().as_secs(),
                    "feed sweep done"
                );
                Some(true)
            }
            Err(e) => {
                tracing::warn!("feed sweep: {}", e.message);
                Some(false)
            }
        }
    }

    /// Round 4 correction: bring a catalog stored by an older version up to date from the
    /// stored postings, without reading any board. When the stored facts were derived under
    /// another facts version (kv [`FACTS_KEY`]), every stored posting whose `content_hash`
    /// differs is re-derived (in parallel, written [`REDERIVE_CHUNK`] rows per transaction,
    /// `first_seen`, `last_seen` and `closed` untouched); then one ranking pass, which rescores
    /// every row whose ranking signature differs (the scorer version, the rules, the skills).
    /// Progress is published as usual (`Indexing`, then `Ranking`). Run at start after the
    /// backfill. Returns (re-derived, rescored).
    pub async fn refresh_stored(&self, ctx: &Arc<HostCtx>) -> Result<(u32, u32), ProtoError> {
        let _catalog = self.catalog.lock().await;
        let r = self.refresh_stored_locked(ctx).await;
        self.idle(ctx);
        r
    }

    async fn refresh_stored_locked(&self, ctx: &Arc<HostCtx>) -> Result<(u32, u32), ProtoError> {
        let now = ctx.now();
        // Round 5: with the user's word tables in force (`facts::facts_version`).
        let version = nv_core::facts::facts_version();
        let stale = ctx
            .store()?
            .kv_get(FACTS_KEY)
            .map_err(store_err)?
            .as_deref()
            != Some(version.as_str());
        let scoring = Arc::new(Scoring::load(ctx, now)?);
        let mut changed: HashSet<PostingKey> = HashSet::new();
        // Each re-derived posting is scored where it is parsed (once).
        let mut pre: HashMap<PostingKey, JobScore> = HashMap::new();
        if stale {
            let index = ctx.reader()?.catalog_index().map_err(store_err)?;
            let total = index.len() as u32;
            let hashes: HashMap<PostingKey, Option<String>> =
                index.into_iter().map(|r| (r.key, r.content_hash)).collect();
            let keys: Vec<PostingKey> = hashes.keys().cloned().collect();
            let hashes = Arc::new(hashes);
            if total > 0 {
                self.progress(ctx, CatalogState::Indexing, 0, total);
            }
            let mut done = 0u32;
            for chunk in keys.chunks(REDERIVE_CHUNK) {
                let inputs = ctx.reader()?.scoring_inputs(chunk).map_err(store_err)?;
                let held = hashes.clone();
                let sc = scoring.clone();
                let done_rows: Vec<(Derived, JobFacts, JobScore)> = blocking(move || {
                    let ctx = sc.context();
                    par_map(inputs, |(p, old)| {
                        let hash = content_hash(&p);
                        if held
                            .get(&p.key)
                            .and_then(Option::as_deref)
                            .is_some_and(|h| h == hash)
                        {
                            return None;
                        }
                        let target = target_of(&p, now);
                        let facts = derive(&p, &target);
                        let score = score_parsed(&p, &target, &ctx, now);
                        Some((
                            Derived {
                                posting: p,
                                facts,
                                hash,
                            },
                            old,
                            score,
                        ))
                    })
                    .into_iter()
                    .flatten()
                    .collect()
                })
                .await?;
                let mut rows: Vec<Derived> = Vec::with_capacity(done_rows.len());
                let mut olds: Vec<JobFacts> = Vec::with_capacity(done_rows.len());
                for (d, old, s) in done_rows {
                    pre.insert(s.key.clone(), s);
                    rows.push(d);
                    olds.push(old);
                }
                if !rows.is_empty() {
                    let ids: Vec<String> = rows
                        .iter()
                        .map(|d| nv_core::jd::slug(&d.posting.company))
                        .collect();
                    let writes: Vec<(JobWrite<'_>, Option<&JobFacts>)> = rows
                        .iter()
                        .zip(&ids)
                        .zip(&olds)
                        .map(|((d, id), old)| {
                            (
                                JobWrite {
                                    posting: &d.posting,
                                    facts: &d.facts,
                                    company_id: id,
                                    content_hash: &d.hash,
                                    seen: d.posting.fetched_at,
                                },
                                Some(old),
                            )
                        })
                        .collect();
                    ctx.store()?.refresh_job_facts(&writes).map_err(store_err)?;
                    changed.extend(rows.into_iter().map(|d| d.posting.key));
                }
                done += chunk.len() as u32;
                self.progress(ctx, CatalogState::Indexing, done, total);
            }
            ctx.store()?
                .kv_set(FACTS_KEY, &version)
                .map_err(store_err)?;
        }
        let rederived = changed.len() as u32;
        let rescored = self
            .rank_pass_with(ctx, &scoring, &changed, pre, now)
            .await?;
        if rederived > 0 || rescored > 0 {
            ctx.store()?
                .set_ranking_updated_at(now)
                .map_err(store_err)?;
            self.publish_catalog(ctx, now, None);
        }
        Ok((rederived, rescored))
    }

    /// Re-rank the catalog 2 s after the last call (preferences, confirmed skills or the bank
    /// changed). Returns at once; the pass runs in the background. Not on the demo workspace.
    pub fn rerank(&self, ctx: &Arc<HostCtx>) {
        if ctx.demo {
            return;
        }
        let generation = self.rerank_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let c = ctx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(RERANK_DEBOUNCE).await;
            let feed = &c.services.feed;
            if feed.rerank_gen.load(Ordering::SeqCst) != generation {
                return;
            }
            match feed.rerank_now(&c).await {
                Ok(n) => tracing::info!(rescored = n, "catalog re-ranked"),
                Err(e) => tracing::warn!("catalog re-rank: {}", e.message),
            }
        });
    }

    /// One ranking pass now (the debounced [`FeedService::rerank`] calls it). Returns how many
    /// rows were rescored; publishes `jobs.updated` and `roles.updated` when any were.
    pub async fn rerank_now(&self, ctx: &Arc<HostCtx>) -> Result<u32, ProtoError> {
        let _catalog = self.catalog.lock().await;
        let now = ctx.now();
        let n = self.rank_pass(ctx, &HashSet::new(), now).await;
        self.idle(ctx);
        let n = n?;
        if n > 0 {
            ctx.store()?
                .set_ranking_updated_at(now)
                .map_err(store_err)?;
            self.publish_catalog(ctx, now, None);
        }
        Ok(n)
    }

    /// The backfill: postings stored before round 3 get their catalog rows; the retired
    /// `closed_postings` list is folded in. Once per database. Returns how many were indexed.
    pub async fn backfill(&self, ctx: &Arc<HostCtx>) -> Result<u32, ProtoError> {
        let _catalog = self.catalog.lock().await;
        let r = self.backfill_locked(ctx).await;
        self.idle(ctx);
        r
    }

    async fn backfill_locked(&self, ctx: &Arc<HostCtx>) -> Result<u32, ProtoError> {
        let keys = {
            let store = ctx.store()?;
            if store.kv_get(BACKFILL_KEY).map_err(store_err)?.as_deref() == Some("1") {
                return Ok(0);
            }
            store.postings_without_jobs().map_err(store_err)?
        };
        let now = ctx.now();
        let total = keys.len() as u32;
        let mut done = 0u32;
        self.progress(ctx, CatalogState::Indexing, 0, total);
        for chunk in keys.chunks(CHUNK) {
            let postings: Vec<Posting> = {
                let reader = ctx.reader()?;
                let mut out = Vec::with_capacity(chunk.len());
                for k in chunk {
                    if let Some(p) = reader.posting(k).map_err(store_err)? {
                        out.push(p);
                    }
                }
                out
            };
            let rows = blocking(move || derive_all(postings, now)).await?;
            write_rows(&*ctx.store()?, &rows, None)?;
            done += chunk.len() as u32;
            self.progress(ctx, CatalogState::Indexing, done, total);
        }
        // Postings stored before the catalog are its baseline: none of them is new.
        ctx.store()?.mark_jobs_baseline(&keys).map_err(store_err)?;
        // Fold in the retired list of closed postings (closed as of now: the retention starts).
        {
            let store = ctx.store()?;
            let closed: Vec<String> = kv_json(&store, CLOSED_KEY);
            for k in closed.iter().filter_map(|k| k.parse::<PostingKey>().ok()) {
                store.set_job_closed(&k, Some(now)).map_err(store_err)?;
            }
            store.kv_delete(CLOSED_KEY).map_err(store_err)?;
        }
        let changed: HashSet<PostingKey> = keys.into_iter().collect();
        self.rank_pass(ctx, &changed, now).await?;
        {
            let store = ctx.store()?;
            store.kv_set(BACKFILL_KEY, "1").map_err(store_err)?;
            if total > 0 {
                store.set_ranking_updated_at(now).map_err(store_err)?;
            }
        }
        if total > 0 {
            tracing::info!(postings = total, "catalog backfilled");
            self.publish_catalog(ctx, now, None);
        }
        Ok(total)
    }

    /// The boards to read: the `boards` table, else `Settings::boards`, else the starter list.
    /// `true` when they came from the table (their health is recorded there).
    fn boards(&self, ctx: &Arc<HostCtx>) -> Result<(Vec<BoardRef>, bool), ProtoError> {
        if let Err(e) = ctx.services.boards.ensure_seeded(ctx) {
            tracing::warn!("seeding the boards: {}", e.message);
        }
        let store = ctx.store()?;
        let table = store.boards().map_err(store_err)?;
        if !table.is_empty() {
            let boards = table
                .into_iter()
                .map(|b| BoardRef {
                    portal: b.portal,
                    board: b.board,
                    company: b.company,
                    domain: b.domain,
                })
                .collect();
            return Ok((boards, true));
        }
        let settings = store.get_settings().map_err(store_err)?;
        if settings.boards.is_empty() {
            Ok((
                nv_feed::load_boards(STARTER_BOARDS).unwrap_or_default(),
                false,
            ))
        } else {
            Ok((settings.boards, false))
        }
    }

    /// Each board's sweep on its row (open count, or the failure in one line); every board
    /// after it, for `boards.updated`.
    fn record_health(
        &self,
        ctx: &Arc<HostCtx>,
        report: &nv_feed::SweepReport,
        now: Timestamp,
    ) -> Result<Vec<nv_core::BoardStatus>, ProtoError> {
        let store = ctx.store()?;
        let mut open: HashMap<(nv_core::Portal, String), u32> = HashMap::new();
        for p in &report.postings {
            *open
                .entry(board_id(p.key.portal, &p.key.board))
                .or_default() += 1;
        }
        for b in &report.swept {
            let n = open
                .get(&board_id(b.portal, &b.board))
                .copied()
                .unwrap_or(0);
            if let Err(e) =
                store.record_sweep(b.portal, &b.board, &SweepOutcome::Ok { open: n }, now)
            {
                tracing::warn!(portal = %b.portal, board = %b.board, "recording a sweep: {e}");
            }
        }
        for f in &report.failed_boards {
            let outcome = SweepOutcome::Failed {
                error: one_line(&f.error),
            };
            if let Err(e) = store.record_sweep(f.board.portal, &f.board.board, &outcome, now) {
                tracing::warn!(portal = %f.board.portal, board = %f.board.board, "recording a sweep: {e}");
            }
        }
        store.boards().map_err(store_err)
    }

    async fn sweep(&self, ctx: &Arc<HostCtx>) -> Result<(u32, u32), ProtoError> {
        let _catalog = self.catalog.lock().await;
        self.progress(ctx, CatalogState::Sweeping, 0, 0);
        let (boards, from_table) = self.boards(ctx)?;
        let report = nv_feed::sweep(ctx.deps.feed.as_ref(), &boards, ctx.now()).await;
        let now = ctx.now();
        let settings = ctx.store()?.get_settings().map_err(store_err)?;
        // Boards read successfully for the first time (before this sweep records it): what they
        // list now is the catalog's baseline, not new.
        let first_ok = first_successful(&*ctx.store()?, &report, from_table)?;

        // Board health, on the boards' own rows.
        if from_table {
            let boards_now = self.record_health(ctx, &report, now)?;
            // Published with the store's lock released (the journal takes it).
            publish(ctx, Event::BoardsUpdated(boards_now));
        }

        // Store the postings (keeping the questions a pasted link already fetched).
        let mut listed: Vec<Posting> = Vec::with_capacity(report.postings.len());
        {
            let mut store = ctx.store()?;
            for chunk in report.postings.chunks(CHUNK) {
                let merged = store
                    .transaction(|s| {
                        let mut out = Vec::with_capacity(chunk.len());
                        for p in chunk {
                            let mut p = p.clone();
                            if p.questions.is_empty()
                                && let Some(old) = s.posting(&p.key)?
                                && old.questions_known
                            {
                                p.questions = old.questions;
                                p.questions_known = true;
                            }
                            s.upsert_posting(&p)?;
                            out.push(p);
                        }
                        Ok(out)
                    })
                    .map_err(store_err)?;
                listed.extend(merged);
            }
        }

        // Derive only what changed, off the lock, written in chunks.
        let derived = ctx.store()?.derived_hashes().map_err(store_err)?;
        let changed: Vec<Posting> = blocking(move || {
            listed
                .into_iter()
                .filter(|p| {
                    derived
                        .get(&p.key)
                        .and_then(Option::as_deref)
                        .is_none_or(|h| h != content_hash(p))
                })
                .collect()
        })
        .await?;
        let total = changed.len() as u32;
        let mut done = 0u32;
        let mut changed_keys: HashSet<PostingKey> = HashSet::with_capacity(changed.len());
        if total > 0 {
            self.progress(ctx, CatalogState::Indexing, 0, total);
        }
        for chunk in changed.chunks(CHUNK) {
            let postings = chunk.to_vec();
            let rows = blocking(move || derive_all(postings, now)).await?;
            write_rows(&*ctx.store()?, &rows, Some(now))?;
            changed_keys.extend(rows.into_iter().map(|d| d.posting.key));
            done += chunk.len() as u32;
            self.progress(ctx, CatalogState::Indexing, done, total);
        }

        // A board's first successful sweep is the baseline: nothing it lists is new.
        if !first_ok.is_empty() {
            let keys: Vec<PostingKey> = report
                .postings
                .iter()
                .filter(|p| first_ok.contains(&board_id(p.key.portal, &p.key.board)))
                .map(|p| p.key.clone())
                .collect();
            ctx.store()?.mark_jobs_baseline(&keys).map_err(store_err)?;
        }

        // Close what a successfully read board no longer lists; reopen what came back; prune.
        let mut closed_now: Vec<PostingKey> = Vec::new();
        {
            let store = ctx.store()?;
            let mut by_board: HashMap<(nv_core::Portal, String), Vec<PostingKey>> = HashMap::new();
            for p in &report.postings {
                by_board
                    .entry(board_id(p.key.portal, &p.key.board))
                    .or_default()
                    .push(p.key.clone());
            }
            for b in &report.swept {
                let id = board_id(b.portal, &b.board);
                let open = by_board.get(&id).map(Vec::as_slice).unwrap_or(&[]);
                closed_now.extend(
                    store
                        .mark_closed(b.portal, &id.1, open, now)
                        .map_err(store_err)?,
                );
            }
            let days = settings.catalog.closed_retention_days;
            if days > 0 {
                let before = now.add_secs(-i64::from(days) * 86_400);
                let pruned = store.prune_closed(before).map_err(store_err)?;
                if pruned > 0 {
                    tracing::info!(pruned, "closed postings pruned");
                }
            }
        }

        self.rank_pass(ctx, &changed_keys, now).await?;
        ctx.store()?
            .set_ranking_updated_at(now)
            .map_err(store_err)?;
        let roles = self.publish_catalog(ctx, now, Some(boards.len() as u32));

        // Queued applications for a closed posting stop.
        if !closed_now.is_empty() {
            let queued = {
                let store = ctx.store()?;
                apps_in(&store, &[AppStatus::Queued])?
            };
            for app in queued
                .into_iter()
                .filter(|a| closed_now.contains(&a.posting))
            {
                let r = ctx
                    .services
                    .runloop
                    .apply_id(
                        ctx,
                        &app.id,
                        AppEvent::Stop {
                            reason: "Posting closed".into(),
                        },
                    )
                    .await;
                if let Err(e) = r {
                    tracing::warn!(app = %app.id, "stopping for a closed posting: {}", e.message);
                }
            }
        }
        Ok((roles, boards.len() as u32))
    }

    /// The ranking pass: score the rows the stability rule picks (or that `changed` names),
    /// fold duplicates over the whole catalog, write. Returns how many rows were rescored.
    async fn rank_pass(
        &self,
        ctx: &Arc<HostCtx>,
        changed: &HashSet<PostingKey>,
        now: Timestamp,
    ) -> Result<u32, ProtoError> {
        let scoring = Scoring::load(ctx, now)?;
        self.rank_pass_with(ctx, &scoring, changed, HashMap::new(), now)
            .await
    }

    /// [`FeedService::rank_pass`] under `scoring`, with `pre`: rows already scored under it
    /// (a re-derived posting is scored where it is parsed) are taken as they are.
    async fn rank_pass_with(
        &self,
        ctx: &Arc<HostCtx>,
        scoring: &Scoring,
        changed: &HashSet<PostingKey>,
        mut pre: HashMap<PostingKey, JobScore>,
        now: Timestamp,
    ) -> Result<u32, ProtoError> {
        // Round 4: the user's match rules and their years of experience from the bank's jobs.
        let (prefs, rules, skills, years) = (
            scoring.prefs.clone(),
            scoring.rules.clone(),
            scoring.skills.clone(),
            scoring.years,
        );
        let sig = scoring.sig.clone();
        let index = ctx.reader()?.catalog_index().map_err(store_err)?;
        let todo: Vec<PostingKey> = index
            .iter()
            .filter(|r| {
                r.fit == 0
                    || needs_rescore(
                        changed.contains(&r.key),
                        &r.rank_sig,
                        &sig,
                        r.posted,
                        r.scored_at,
                        now,
                    )
            })
            .map(|r| r.key.clone())
            .collect();
        let total = todo.len() as u32;
        let mut fresh: HashMap<PostingKey, JobScore> = HashMap::with_capacity(todo.len());
        if total > 0 {
            self.progress(ctx, CatalogState::Ranking, 0, total);
        }
        // Scored already where they were parsed (round 4 correction: once per posting).
        let rest: Vec<PostingKey> = todo
            .into_iter()
            .filter(|k| match pre.remove(k) {
                Some(s) => {
                    fresh.insert(k.clone(), s);
                    false
                }
                None => true,
            })
            .collect();
        if !fresh.is_empty() {
            self.progress(ctx, CatalogState::Ranking, fresh.len() as u32, total);
        }
        for chunk in rest.chunks(SCORE_CHUNK) {
            let inputs = ctx.reader()?.scoring_inputs(chunk).map_err(store_err)?;
            let (p, r, s) = (prefs.clone(), rules.clone(), skills.clone());
            let scores = blocking(move || {
                let ctx = MatchContext::new(&p, &s, &r, years);
                // The pure scoring over the PC's cores (`dup_of` is folded below, over the
                // whole catalog).
                par_map(inputs, |(posting, _facts)| {
                    score_parsed(&posting, &target_of(&posting, now), &ctx, now)
                })
            })
            .await?;
            fresh.extend(scores.into_iter().map(|s| (s.key.clone(), s)));
            self.progress(ctx, CatalogState::Ranking, fresh.len() as u32, total);
        }

        // Duplicates over every row, with the new scores where there are new scores. A closed
        // row never wins over an open one.
        let rows: Vec<DedupeRow<'_>> = index
            .iter()
            .map(|r| {
                let (eligible, fit, score) = match fresh.get(&r.key) {
                    Some(s) => (s.hard_rule.is_none(), s.fit, s.score),
                    None => (r.hard_rule.is_none(), r.fit, r.score),
                };
                DedupeRow {
                    key: &r.key,
                    role: &r.role,
                    company: &r.company,
                    location: &r.location,
                    eligible: eligible && r.closed.is_none(),
                    fit,
                    score,
                    posted: r.posted,
                }
            })
            .collect();
        let dups = dedupe(&rows);
        let mut out: Vec<JobScore> = Vec::with_capacity(fresh.len());
        let mut moved: Vec<(PostingKey, Option<PostingKey>)> = Vec::new();
        for (r, d) in index.iter().zip(dups) {
            match fresh.remove(&r.key) {
                Some(mut s) => {
                    s.dup_of = d;
                    out.push(s);
                }
                None if r.dup_of != d => moved.push((r.key.clone(), d)),
                None => {}
            }
        }
        for chunk in out.chunks(WRITE_CHUNK) {
            ctx.store()?.set_scores(chunk, &sig).map_err(store_err)?;
        }
        if !moved.is_empty() {
            ctx.store()?.set_dups(&moved).map_err(store_err)?;
        }
        Ok(out.len() as u32 + moved.len() as u32)
    }

    /// A new catalog revision: `jobs.updated` and `roles.updated`. Returns the roles total.
    fn publish_catalog(&self, ctx: &Arc<HostCtx>, now: Timestamp, boards: Option<u32>) -> u32 {
        let rev = ctx.services.jobs.bump_rev();
        let counts = ctx.store().ok().and_then(|s| {
            let total = s.jobs_count().ok()?;
            let new = s.jobs_new_count().ok()?;
            let roles = s.top_jobs(0, 0).ok()?.1;
            let boards = match boards {
                Some(b) => b,
                None => board_count(&s),
            };
            Some((total, new, roles, boards))
        });
        let (total, new, roles, boards) = counts.unwrap_or_default();
        publish(
            ctx,
            Event::JobsUpdated {
                total,
                new,
                rev,
                updated_at: now,
            },
        );
        publish(
            ctx,
            Event::RolesUpdated {
                total: roles,
                boards,
                updated_at: now,
            },
        );
        roles
    }

    /// Set the catalog's progress and tell the clients (`sys.updated`).
    fn progress(&self, ctx: &Arc<HostCtx>, state: CatalogState, done: u32, total: u32) {
        ctx.services.jobs.set_catalog(CatalogStatus {
            state,
            done,
            total,
            rev: 0,
            refresh: nv_core::RefreshRun::default(),
        });
        self.publish_status(ctx);
    }

    /// `sys.updated` with the catalog's state as it is now.
    fn publish_status(&self, ctx: &Arc<HostCtx>) {
        match crate::reads::sys_status(ctx) {
            Ok(status) => publish(ctx, Event::SysUpdated(status)),
            Err(e) => tracing::warn!("catalog status: {}", e.message),
        }
    }

    fn idle(&self, ctx: &Arc<HostCtx>) {
        if ctx.services.jobs.catalog_status().state != CatalogState::Idle {
            self.progress(ctx, CatalogState::Idle, 0, 0);
        }
    }
}

/// How many boards the feed reads: the `boards` table, else `Settings::boards`.
pub fn board_count(store: &Store) -> u32 {
    match store.boards() {
        Ok(b) if !b.is_empty() => b.len() as u32,
        _ => store
            .get_settings()
            .map(|s| s.boards.len() as u32)
            .unwrap_or_default(),
    }
}
