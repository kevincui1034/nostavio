//! The jobs catalog (round 3, §2.2, §5.5): `jobs` rows with their full-text index, the user's
//! marks, search, facets, the field drawing's points, closing and pruning.
//!
//! Owner: A (catalog). Signatures are final.
//!
//! Search runs on the host's read-only connection (`HostCtx.reader`) with bound parameters only:
//! every value the user gives (text, filter values, paging) is a `?N` parameter; the only text
//! put into SQL is this file's own column names and constants. The FTS query is rebuilt from
//! the user's text as quoted tokens with `*` on the last ([`fts_query`]).
//!
//! The catalog's own batch paths ([`Store::upsert_jobs`], [`Store::catalog_index`],
//! [`Store::scoring_inputs`], [`Store::set_dups`], [`Store::top_jobs`]) serve the host's sweep,
//! backfill and ranking pass, which derive and score off the store lock and write in chunks.

use std::collections::HashMap;

use nv_core::rank::JobScore;
use nv_core::{
    AppRef, AppStatus, Currency, Eligibility, EmploymentType, FacetCount, HardRule, JobCard,
    JobCardFacts, JobFacets, JobFacts, JobFilters, JobMarkAction, JobMarks, JobPoint, JobSort,
    JobState, MatchBreakdown, Portal, Posting, PostingKey, Seniority, SkillOverlap, Timestamp,
    WorkMode,
};
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::util::{enum_str, from_json, ms, to_json};
use crate::{Durability, Result, Store};

/// `kv` key: when the user last looked at the Jobs page (`jobs.seen`), Unix ms.
pub const JOBS_SEEN_KEY: &str = "jobs.seen_ms";

/// The most companies one facet lists (by count).
pub const COMPANY_FACET_MAX: usize = 100;

/// What one `jobs` row's `match_json` holds.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobMatch {
    pub breakdown: MatchBreakdown,
    pub reasons: Vec<String>,
    pub overlap: SkillOverlap,
}

/// One posting's derived row, as the catalog writes it.
#[derive(Debug, Clone, Copy)]
pub struct JobWrite<'a> {
    pub posting: &'a Posting,
    pub facts: &'a JobFacts,
    pub company_id: &'a str,
    /// `nv_core::facts::content_hash(posting)`.
    pub content_hash: &'a str,
    /// When the board listed it (sets `last_seen`; `first_seen` on insert).
    pub seen: Timestamp,
}

/// One `jobs` row as read, with the user's marks, the application on it and the company icon.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JobRow {
    /// The `jobs_fts` rowid.
    pub id: i64,
    pub key: PostingKey,
    pub company_id: String,
    pub company: String,
    pub role: String,
    pub location: String,
    pub posted: Option<Timestamp>,
    pub first_seen: Timestamp,
    pub last_seen: Timestamp,
    pub closed: Option<Timestamp>,
    pub fit: u8,
    pub score: f64,
    pub rank_sig: String,
    pub hard_rule: Option<HardRule>,
    pub hard_note: String,
    pub dup_of: Option<PostingKey>,
    pub have: u16,
    pub missing_must: u16,
    pub facts: JobFacts,
    pub matched: JobMatch,
    pub marks: JobMarks,
    pub application: Option<AppRef>,
    pub icon_etag: Option<String>,
    /// Found by its board's first successful sweep, or indexed from postings stored before the
    /// catalog (the backfill): the catalog's baseline, never `new`.
    pub baseline: bool,
}

impl JobRow {
    /// The state precedence: Applied, Added, Hidden, Saved, Viewed (opened, part of the
    /// catalog's baseline, or first seen before `seen`, the last `jobs.seen`), New.
    pub fn state(&self, seen: Option<Timestamp>) -> JobState {
        match &self.application {
            Some(a) if matches!(a.status, AppStatus::Submitting | AppStatus::Submitted) => {
                JobState::Applied
            }
            Some(_) => JobState::Added,
            None if self.marks.hidden.is_some() => JobState::Hidden,
            None if self.marks.saved.is_some() => JobState::Saved,
            None if self.marks.viewed.is_some() => JobState::Viewed,
            None if self.baseline => JobState::Viewed,
            None if seen.is_some_and(|s| self.first_seen <= s) => JobState::Viewed,
            None => JobState::New,
        }
    }

    /// The list card.
    pub fn card(&self, seen: Option<Timestamp>) -> JobCard {
        let f = &self.facts;
        JobCard {
            key: self.key.clone(),
            company: self.company.clone(),
            company_id: self.company_id.clone(),
            icon_etag: self.icon_etag.clone(),
            role: self.role.clone(),
            location: self.location.clone(),
            facts: JobCardFacts {
                seniority: f.seniority,
                employment: f.employment,
                work_mode: f.work_mode,
                country: f.country.clone(),
                comp: f.comp.as_ref().map(|c| c.display.clone()),
                years_min: f.years_min,
            },
            posted: self.posted,
            fit: self.fit,
            score: self.score,
            reasons: self.matched.reasons.clone(),
            have: self.have,
            missing_must: self.missing_must,
            hard_rule: self.hard_rule,
            hard_note: self.hard_note.clone(),
            closed: self.closed.is_some(),
            state: self.state(seen),
            saved: self.marks.saved.is_some(),
            application_id: self.application.as_ref().map(|a| a.id.clone()),
            portal: self.key.portal,
            // Round 5: worked out by the host at query time (area C), never stored.
            applied_before: None,
        }
    }
}

/// A search over the catalog.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JobQuery {
    /// The user's text as typed (`fts_query` makes it safe).
    pub query: String,
    pub filters: JobFilters,
    pub sort: JobSort,
    pub offset: u32,
    /// At most 100.
    pub limit: u32,
    /// For `posted_within_days` and the freshness of `New`.
    pub now: Timestamp,
    /// The last `jobs.seen` (states).
    pub seen: Option<Timestamp>,
}

/// The FTS5 query for the user's text: each token double-quoted (quotes inside doubled), the
/// last with `*` for a prefix match, joined by spaces (AND). `None` for text with no tokens.
pub fn fts_query(text: &str) -> Option<String> {
    let tokens: Vec<String> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '+' || c == '#' || c == '.'))
        .map(|t| t.trim_matches('.'))
        .filter(|t| !t.is_empty())
        .take(12)
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    let (last, rest) = tokens.split_last()?;
    let mut out: Vec<String> = rest.to_vec();
    out.push(format!("{last}*"));
    Some(out.join(" "))
}

/// One row of the catalog's index (`Store::catalog_index`): what the ranking pass needs to
/// decide what to rescore and to fold duplicates, without the JSON documents.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JobIndex {
    pub key: PostingKey,
    pub role: String,
    pub company: String,
    pub location: String,
    pub posted: Option<Timestamp>,
    pub closed: Option<Timestamp>,
    pub hard_rule: Option<HardRule>,
    pub fit: u8,
    pub score: f64,
    pub dup_of: Option<PostingKey>,
    pub rank_sig: String,
    /// `breakdown.scoredAt` of the stored score (`None`: never scored).
    pub scored_at: Option<Timestamp>,
    /// The posting's `content_hash` as stored (the hash the facts were derived from).
    pub content_hash: Option<String>,
}

/// How many columns [`JOB_COLUMNS`] selects (a query's own extra columns come after them).
const JOB_COLUMN_COUNT: usize = 27;

/// The columns every row read selects (in `row_to_job` order).
const JOB_COLUMNS: &str = "j.id, j.key, j.company_id, j.company, j.role, j.location, j.posted_ms,
    j.first_seen_ms, j.last_seen_ms, j.closed_ms, j.fit, j.score, j.rank_sig, j.hard_rule,
    j.hard_note, j.dup_of, j.have_n, j.missing_must_n, j.facts_json, j.match_json,
    m.viewed_ms, m.saved_ms, m.hidden_ms, a.id, a.status, c.icon_etag, j.baseline";

const JOB_JOINS: &str = "FROM jobs j
    LEFT JOIN job_marks m ON m.posting_key = j.key
    LEFT JOIN applications a ON a.posting_key = j.key
    LEFT JOIN companies c ON c.id = j.company_id";

/// The joins a count or a facet needs (no company row).
const COUNT_JOINS: &str = "FROM jobs j
    LEFT JOIN job_marks m ON m.posting_key = j.key
    LEFT JOIN applications a ON a.posting_key = j.key";

fn ts(v: Option<i64>) -> Option<Timestamp> {
    v.map(Timestamp::from_unix_millis)
}

fn parse_enum<T: serde::de::DeserializeOwned>(s: Option<String>) -> Option<T> {
    s.and_then(|s| serde_json::from_value(serde_json::Value::String(s)).ok())
}

/// A row's raw columns (JSON decoded after the statement, so decode errors are scrubbed).
struct RawJob {
    row: JobRow,
    facts_json: String,
    match_json: String,
}

fn row_to_job(r: &Row<'_>) -> rusqlite::Result<RawJob> {
    let key: String = r.get(1)?;
    let key = key.parse().unwrap_or_default();
    let dup: Option<String> = r.get(15)?;
    let app_id: Option<String> = r.get(23)?;
    let app_status: Option<String> = r.get(24)?;
    Ok(RawJob {
        row: JobRow {
            id: r.get(0)?,
            key,
            company_id: r.get(2)?,
            company: r.get(3)?,
            role: r.get(4)?,
            location: r.get(5)?,
            posted: ts(r.get(6)?),
            first_seen: Timestamp::from_unix_millis(r.get(7)?),
            last_seen: Timestamp::from_unix_millis(r.get(8)?),
            closed: ts(r.get(9)?),
            fit: r.get::<_, i64>(10)?.clamp(0, 4) as u8,
            score: r.get(11)?,
            rank_sig: r.get(12)?,
            hard_rule: parse_enum(r.get(13)?),
            hard_note: r.get(14)?,
            dup_of: dup.and_then(|d| d.parse().ok()),
            have: r.get::<_, i64>(16)?.clamp(0, i64::from(u16::MAX)) as u16,
            missing_must: r.get::<_, i64>(17)?.clamp(0, i64::from(u16::MAX)) as u16,
            facts: JobFacts::default(),
            matched: JobMatch::default(),
            marks: JobMarks {
                key: PostingKey::default(),
                viewed: ts(r.get(20)?),
                saved: ts(r.get(21)?),
                hidden: ts(r.get(22)?),
            },
            application: app_id.map(|id| AppRef {
                id,
                status: parse_enum(app_status).unwrap_or_default(),
            }),
            icon_etag: r.get(25)?,
            baseline: r.get::<_, i64>(26)? != 0,
        },
        facts_json: r.get(18)?,
        match_json: r.get(19)?,
    })
}

fn finish(raw: RawJob) -> Result<JobRow> {
    let mut row = raw.row;
    row.facts = from_json(&raw.facts_json)?;
    row.matched = from_json(&raw.match_json)?;
    row.marks.key = row.key.clone();
    Ok(row)
}

/// The text a job is found by (`jobs_fts` columns): role, company, location, team, skills, body.
fn fts_text(p: &Posting, f: &JobFacts) -> [String; 6] {
    let skills: Vec<&str> = f
        .must
        .iter()
        .chain(&f.nice)
        .chain(&f.tech)
        .chain(&f.tools)
        .map(String::as_str)
        .collect();
    [
        p.role.clone(),
        p.company.clone(),
        p.location.clone(),
        if f.team.is_empty() {
            p.team.clone()
        } else {
            f.team.clone()
        },
        skills.join(" "),
        p.description.clone(),
    ]
}

// ---------------------------------------------------------------------------------------------
// Query building: every value is a numbered parameter.

/// Bound parameters for one statement, numbered `?1`, `?2`...
#[derive(Default)]
struct Binds(Vec<Value>);

impl Binds {
    fn push(&mut self, v: Value) -> String {
        self.0.push(v);
        format!("?{}", self.0.len())
    }

    fn text(&mut self, s: impl Into<String>) -> String {
        self.push(Value::Text(s.into()))
    }

    fn int(&mut self, n: i64) -> String {
        self.push(Value::Integer(n))
    }

    /// `(?3, ?4, ?5)`.
    fn list<I: IntoIterator<Item = String>>(&mut self, items: I) -> String {
        let marks: Vec<String> = items.into_iter().map(|s| self.text(s)).collect();
        format!("({})", marks.join(", "))
    }

    fn params(&self) -> rusqlite::ParamsFromIter<std::slice::Iter<'_, Value>> {
        rusqlite::params_from_iter(self.0.iter())
    }
}

/// The filter dimensions that have facets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dim {
    WorkMode,
    Seniority,
    Employment,
    Country,
    Company,
    Portal,
    State,
}

/// `JobState` as SQL, by the precedence `JobRow::state` uses, with the last `jobs.seen` bound.
fn state_expr(b: &mut Binds, seen: Option<Timestamp>) -> String {
    let seen = b.push(seen.map_or(Value::Null, |t| Value::Integer(ms(t))));
    state_sql(&seen)
}

/// `JobState` as SQL. `seen` is a bound parameter.
fn state_sql(seen: &str) -> String {
    format!(
        "CASE WHEN a.status IN ('submitting', 'submitted') THEN 'applied'
              WHEN a.id IS NOT NULL THEN 'added'
              WHEN m.hidden_ms IS NOT NULL THEN 'hidden'
              WHEN m.saved_ms IS NOT NULL THEN 'saved'
              WHEN m.viewed_ms IS NOT NULL THEN 'viewed'
              WHEN j.baseline = 1 THEN 'viewed'
              WHEN {seen} IS NOT NULL AND j.first_seen_ms <= {seen} THEN 'viewed'
              ELSE 'new' END"
    )
}

/// What a query asks for besides its dimensions, prepared once per statement.
struct Prepared {
    text: Option<String>,
    currency: Currency,
}

/// The `WHERE` conditions of a query. `skip` leaves out every listed dimension's own filter;
/// `eligibility: false` leaves out the hard-rule filter (the facets apply them themselves).
fn conditions(
    q: &JobQuery,
    p: &Prepared,
    b: &mut Binds,
    skip: &[Dim],
    eligibility: bool,
    text_in: bool,
) -> Vec<String> {
    let f = &q.filters;
    let mut wh: Vec<String> = Vec::new();
    if text_in && let Some(t) = &p.text {
        let m = b.text(t.clone());
        wh.push(format!(
            "j.id IN (SELECT rowid FROM jobs_fts WHERE jobs_fts MATCH {m})"
        ));
    }
    let on = |d: Dim| !skip.contains(&d);
    if on(Dim::WorkMode) && !f.work_modes.is_empty() {
        let l = b.list(f.work_modes.iter().map(enum_str));
        wh.push(format!("j.work_mode IN {l}"));
    }
    if on(Dim::Seniority) && !f.seniority.is_empty() {
        let l = b.list(f.seniority.iter().map(enum_str));
        wh.push(format!("j.seniority IN {l}"));
    }
    if on(Dim::Employment) && !f.employment.is_empty() {
        let l = b.list(f.employment.iter().map(enum_str));
        wh.push(format!("j.employment IN {l}"));
    }
    if on(Dim::Country) && !f.countries.is_empty() {
        let l = b.list(f.countries.iter().map(|c| c.trim().to_ascii_uppercase()));
        wh.push(format!("j.country IN {l}"));
    }
    if on(Dim::Company) && !f.companies.is_empty() {
        let l = b.list(f.companies.iter().cloned());
        wh.push(format!("j.company_id IN {l}"));
    }
    if on(Dim::Portal) && !f.portals.is_empty() {
        let l = b.list(f.portals.iter().map(|p| p.as_str().to_string()));
        wh.push(format!("j.portal IN {l}"));
    }
    if !f.boards.is_empty() {
        let l = b.list(f.boards.iter().map(|x| x.trim().to_ascii_lowercase()));
        wh.push(format!("j.board IN {l}"));
    }
    if let Some(min) = f.salary_min {
        let v = b.int(i64::try_from(min).unwrap_or(i64::MAX));
        let c = b.text(enum_str(&p.currency));
        wh.push(format!("j.comp_high >= {v} AND j.comp_currency = {c}"));
    }
    if let Some(days) = f.posted_within_days {
        let since = b.int(ms(q.now) - i64::from(days) * 86_400_000);
        wh.push(format!("j.posted_ms >= {since}"));
    }
    if let Some(y) = f.years_max {
        let v = b.int(i64::from(y));
        wh.push(format!("(j.years_min IS NULL OR j.years_min <= {v})"));
    }
    if let Some(fit) = f.min_fit {
        let v = b.int(i64::from(fit));
        wh.push(format!("j.fit >= {v}"));
    }
    if f.sponsorship_ok {
        wh.push("j.sponsorship = 'offers'".into());
    }
    if f.exclude_clearance {
        wh.push("j.clearance = 0".into());
    }
    if eligibility {
        match f.eligibility {
            Eligibility::Eligible => wh.push("j.hard_rule IS NULL".into()),
            Eligibility::OnlyRuledOut => wh.push("j.hard_rule IS NOT NULL".into()),
            Eligibility::All => {}
        }
    }
    // The state rules. Marks and applications are few beside the catalog, so these are
    // subqueries SQLite builds once, not joins on every row; only a list of states needs the
    // joins (`needs_joins`).
    if on(Dim::State) {
        if f.states.is_empty() {
            // Everything but Hidden: a hidden mark, unless an application overrides it.
            wh.push(
                "j.key NOT IN (SELECT posting_key FROM job_marks WHERE hidden_ms IS NOT NULL
                    AND posting_key NOT IN (SELECT posting_key FROM applications))"
                    .into(),
            );
        } else {
            let state = state_expr(b, q.seen);
            let l = b.list(f.states.iter().map(enum_str));
            wh.push(format!("({state}) IN {l}"));
        }
        if f.saved_only {
            wh.push(
                "j.key IN (SELECT posting_key FROM job_marks WHERE saved_ms IS NOT NULL)".into(),
            );
        }
        if f.hide_applied {
            wh.push(
                "j.key NOT IN (SELECT posting_key FROM applications
                    WHERE status IN ('submitting', 'submitted'))"
                    .into(),
            );
        }
    }
    if !f.include_closed {
        wh.push("j.closed_ms IS NULL".into());
    }
    if !f.include_duplicates {
        wh.push("j.dup_of IS NULL".into());
    }
    if wh.is_empty() {
        wh.push("1".into());
    }
    wh
}

/// The query filters on a list of states: its conditions read the marks and the application
/// row by row (`COUNT_JOINS`); otherwise `FROM jobs j` alone serves.
fn needs_joins(q: &JobQuery, skip: &[Dim]) -> bool {
    !skip.contains(&Dim::State) && !q.filters.states.is_empty()
}

fn from_of(q: &JobQuery, skip: &[Dim]) -> &'static str {
    if needs_joins(q, skip) {
        COUNT_JOINS
    } else {
        "FROM jobs j"
    }
}

/// Marks and applications by posting key, read once per facet or points query so the state
/// of each row is worked out in Rust (the precedence of `JobRow::state`).
struct States {
    marks: HashMap<String, (bool, bool, bool)>,
    apps: HashMap<String, String>,
    seen: Option<i64>,
}

impl States {
    fn read(s: &Store, seen: Option<Timestamp>) -> Result<States> {
        let marks = s
            .conn
            .prepare_cached(
                "SELECT posting_key, viewed_ms IS NOT NULL, saved_ms IS NOT NULL,
                        hidden_ms IS NOT NULL FROM job_marks",
            )?
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?
            .collect::<rusqlite::Result<HashMap<String, (bool, bool, bool)>>>()?;
        let apps = s
            .conn
            .prepare_cached("SELECT posting_key, status FROM applications")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<HashMap<String, String>>>()?;
        Ok(States {
            marks,
            apps,
            seen: seen.map(ms),
        })
    }

    /// (state, saved). `baseline`: the row is part of the catalog's baseline (never `new`).
    fn of(&self, key: &str, first_seen_ms: i64, baseline: bool) -> (&'static str, bool) {
        let (viewed, saved, hidden) = self.marks.get(key).copied().unwrap_or_default();
        let state = match self.apps.get(key).map(String::as_str) {
            Some("submitting" | "submitted") => "applied",
            Some(_) => "added",
            None if hidden => "hidden",
            None if saved => "saved",
            None if viewed => "viewed",
            None if baseline => "viewed",
            None if self.seen.is_some_and(|s| first_seen_ms <= s) => "viewed",
            None => "new",
        };
        (state, saved)
    }
}

const BEST: &str = "j.fit DESC, j.score DESC, j.posted_ms DESC, j.key";

fn order_of(sort: JobSort, relevance: bool) -> String {
    match sort {
        JobSort::Relevance if relevance => format!("r.rel, {BEST}"),
        JobSort::Best | JobSort::Relevance => BEST.to_string(),
        // SQLite orders NULL lowest, so `DESC` already puts unknown dates and pay last (and
        // `jobs_posted` serves the newest order as is).
        JobSort::Newest => "j.posted_ms DESC, j.key".to_string(),
        JobSort::Salary => format!("j.comp_high DESC, {BEST}"),
        JobSort::Company => format!("j.company COLLATE NOCASE, {BEST}"),
    }
}

/// Column weights for relevance (role, company, location, team, skills, body).
const BM25: &str = "bm25(jobs_fts, 10.0, 6.0, 2.0, 3.0, 4.0, 1.0)";

/// One facet row (`job_facets`): a job's dimension values and what the other filters need,
/// borrowed from the statement's current row (nothing is copied per row).
struct FacetRow<'r> {
    work_mode: Option<&'r str>,
    seniority: Option<&'r str>,
    employment: Option<&'r str>,
    country: Option<&'r str>,
    company_id: &'r str,
    company: &'r str,
    portal: &'r str,
    state: &'static str,
    saved: bool,
    ruled: bool,
}

/// A text column of the current row, borrowed (`None` for NULL or a non-text value).
fn text_ref<'r>(row: &'r Row<'_>, i: usize) -> rusqlite::Result<Option<&'r str>> {
    Ok(match row.get_ref(i)? {
        rusqlite::types::ValueRef::Text(t) => std::str::from_utf8(t).ok(),
        _ => None,
    })
}

/// Count one value: the label is made only the first time a value is seen.
fn bump(counts: &mut HashMap<String, (String, u32)>, value: &str, label: impl FnOnce() -> String) {
    match counts.get_mut(value) {
        Some(c) => c.1 += 1,
        None => {
            counts.insert(value.to_string(), (label(), 1));
        }
    }
}

/// The filter values of each faceted dimension, as the columns spell them.
struct DimFilters {
    work_mode: Vec<String>,
    seniority: Vec<String>,
    employment: Vec<String>,
    country: Vec<String>,
    company: Vec<String>,
    portal: Vec<String>,
    states: Vec<String>,
    saved_only: bool,
    hide_applied: bool,
}

impl DimFilters {
    fn of(f: &JobFilters) -> DimFilters {
        DimFilters {
            work_mode: f.work_modes.iter().map(enum_str).collect(),
            seniority: f.seniority.iter().map(enum_str).collect(),
            employment: f.employment.iter().map(enum_str).collect(),
            country: f
                .countries
                .iter()
                .map(|c| c.trim().to_ascii_uppercase())
                .collect(),
            company: f.companies.clone(),
            portal: f.portals.iter().map(|p| p.as_str().to_string()).collect(),
            states: f.states.iter().map(enum_str).collect(),
            saved_only: f.saved_only,
            hide_applied: f.hide_applied,
        }
    }

    fn passes(&self, r: &FacetRow<'_>, d: Dim) -> bool {
        let inside = |list: &[String], v: Option<&str>| {
            list.is_empty() || v.is_some_and(|v| list.iter().any(|x| x == v))
        };
        match d {
            Dim::WorkMode => inside(&self.work_mode, r.work_mode),
            Dim::Seniority => inside(&self.seniority, r.seniority),
            Dim::Employment => inside(&self.employment, r.employment),
            Dim::Country => inside(&self.country, r.country),
            Dim::Company => inside(&self.company, Some(r.company_id)),
            Dim::Portal => inside(&self.portal, Some(r.portal)),
            Dim::State => {
                let state_ok = if self.states.is_empty() {
                    r.state != "hidden"
                } else {
                    self.states.iter().any(|s| s == r.state)
                };
                state_ok
                    && (!self.saved_only || r.saved)
                    && (!self.hide_applied || r.state != "applied")
            }
        }
    }

    fn passes_all_but(&self, r: &FacetRow<'_>, but: Option<Dim>) -> bool {
        ALL_DIMS
            .iter()
            .filter(|d| Some(**d) != but)
            .all(|d| self.passes(r, *d))
    }
}

const ALL_DIMS: [Dim; 7] = [
    Dim::WorkMode,
    Dim::Seniority,
    Dim::Employment,
    Dim::Country,
    Dim::Company,
    Dim::Portal,
    Dim::State,
];

/// Count values into facet rows: most first, then by label.
fn facet_counts(counts: HashMap<String, (String, u32)>, max: Option<usize>) -> Vec<FacetCount> {
    let mut out: Vec<FacetCount> = counts
        .into_iter()
        .map(|(value, (label, n))| FacetCount { value, label, n })
        .collect();
    out.sort_by(|a, b| b.n.cmp(&a.n).then_with(|| a.label.cmp(&b.label)));
    if let Some(max) = max {
        out.truncate(max);
    }
    out
}

fn label_of<T: serde::de::DeserializeOwned>(
    value: &str,
    label: impl Fn(T) -> &'static str,
) -> String {
    parse_enum::<T>(Some(value.to_string()))
        .map(|v| label(v).to_string())
        .unwrap_or_else(|| value.to_string())
}

fn state_label(s: &str) -> String {
    match s {
        "new" => "New",
        "viewed" => "Viewed",
        "saved" => "Saved",
        "hidden" => "Hidden",
        "added" => "On the deck",
        "applied" => "Applied",
        other => other,
    }
    .to_string()
}

impl Store {
    fn jobs_where(&self, rows: &str, extra: &str) -> String {
        format!("SELECT {rows} {JOB_JOINS} {extra}")
    }

    /// Size this connection for catalog reads: a page cache that holds the `jobs` table
    /// (64 MiB at most, filled only as pages are read) and memory-mapped reads (256 MiB), so a
    /// search, a count or the facets walk the catalog in memory instead of through the file
    /// on every call. Meant for the host's read-only connection; changes nothing on disk.
    pub fn tune_for_catalog_reads(&self) -> Result<()> {
        self.conn.pragma_update(None, "cache_size", -65_536)?;
        // `mmap_size` answers with the size in effect (0 where the platform has no mmap).
        let _: i64 =
            self.conn
                .pragma_update_and_check(None, "mmap_size", 268_435_456_i64, |r| r.get(0))?;
        Ok(())
    }

    /// The pieces a query needs besides its filters (the user's currency for `salary_min`).
    fn prepare_query(&self, q: &JobQuery) -> Result<Prepared> {
        let currency = if q.filters.salary_min.is_some() {
            self.get_settings()?.preferences.currency
        } else {
            Currency::default()
        };
        Ok(Prepared {
            text: fts_query(&q.query),
            currency,
        })
    }

    /// Insert or update a posting's catalog row and its search text, in one transaction. A new
    /// row gets `first_seen = seen`; an existing one keeps it and its scores, and takes the new
    /// facts. `closed` is cleared (the board lists it). Also stores `content_hash` on the
    /// posting row (the posting itself must already be stored).
    pub fn upsert_job(&self, j: &JobWrite<'_>) -> Result<i64> {
        self.atomic(Durability::Normal, |s| s.write_job(j))
    }

    /// [`Store::upsert_job`] for many rows in one transaction (the sweep's and the backfill's
    /// chunks).
    pub fn upsert_jobs(&self, rows: &[JobWrite<'_>]) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            for j in rows {
                s.write_job(j)?;
            }
            Ok(())
        })
    }

    /// Round 4 correction: facts re-derived from stored postings (a new facts version), for
    /// many rows in ONE transaction: the facts columns, the search text and the posting's
    /// `content_hash`. Unlike [`Store::upsert_jobs`], nothing about when a board listed the
    /// posting changes (`first_seen`, `last_seen`, `closed` and the scores stay; `seen` is not
    /// read), and a key without a catalog row is skipped. Each row may carry the facts stored
    /// before (`old`): when the search text they give is the same as the new facts', the
    /// search index is left as it is (re-indexing a long description is most of a write).
    /// Returns how many rows were updated.
    pub fn refresh_job_facts(&self, rows: &[(JobWrite<'_>, Option<&JobFacts>)]) -> Result<u32> {
        self.atomic(Durability::Normal, |s| {
            let mut n = 0u32;
            for (j, old) in rows {
                if s.refresh_job(j, *old)? {
                    n += 1;
                }
            }
            Ok(n)
        })
    }

    fn refresh_job(&self, j: &JobWrite<'_>, old: Option<&JobFacts>) -> Result<bool> {
        let p = j.posting;
        let f = j.facts;
        let key = p.key.to_string();
        let comp = f.comp.as_ref().or(p.comp.as_ref());
        let updated = self.exec(
            "UPDATE jobs SET company_id = ?2, company = ?3, role = ?4, location = ?5,
                country = ?6, work_mode = ?7, employment = ?8, seniority = ?9, years_min = ?10,
                comp_low = ?11, comp_high = ?12, comp_currency = ?13, department = ?14,
                requisition_id = ?15, posted_ms = ?16, clearance = ?17, sponsorship = ?18,
                facts_json = ?19
             WHERE key = ?1",
            rusqlite::params![
                key,
                j.company_id,
                p.company,
                p.role,
                p.location,
                f.country,
                f.work_mode.map(|m| enum_str(&m)),
                f.employment.map(|e| enum_str(&e)),
                f.seniority.map(|x| enum_str(&x)),
                f.years_min,
                comp.and_then(|c| c.low).map(|v| v as i64),
                comp.and_then(|c| c.high).map(|v| v as i64),
                comp.and_then(|c| c.currency).map(|c| enum_str(&c)),
                f.department,
                f.requisition_id,
                p.posted.map(ms),
                f.clearance,
                f.sponsorship.map(|x| enum_str(&x)),
                to_json(f)?,
            ],
        )?;
        if updated == 0 {
            return Ok(false);
        }
        let text = fts_text(p, f);
        if old.is_none_or(|o| fts_text(p, o) != text) {
            let id = self.int("SELECT id FROM jobs WHERE key = ?1", [&key])?;
            self.exec("DELETE FROM jobs_fts WHERE rowid = ?1", [id])?;
            let [role, company, location, team, skills, body] = text;
            self.exec(
                "INSERT INTO jobs_fts (rowid, role, company, location, team, skills, body)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![id, role, company, location, team, skills, body],
            )?;
        }
        self.exec(
            "UPDATE postings SET content_hash = ?2 WHERE key = ?1",
            (&key, j.content_hash),
        )?;
        Ok(true)
    }

    fn write_job(&self, j: &JobWrite<'_>) -> Result<i64> {
        let p = j.posting;
        let f = j.facts;
        let key = p.key.to_string();
        let comp = f.comp.as_ref().or(p.comp.as_ref());
        self.exec(
            "INSERT INTO jobs (key, portal, board, company_id, company, role, location, country,
                work_mode, employment, seniority, years_min, comp_low, comp_high, comp_currency,
                department, requisition_id, posted_ms, first_seen_ms, last_seen_ms, closed_ms,
                clearance, sponsorship, facts_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                ?18, ?19, ?19, NULL, ?20, ?21, ?22)
             ON CONFLICT (key) DO UPDATE SET
                portal = excluded.portal, board = excluded.board,
                company_id = excluded.company_id, company = excluded.company,
                role = excluded.role, location = excluded.location, country = excluded.country,
                work_mode = excluded.work_mode, employment = excluded.employment,
                seniority = excluded.seniority, years_min = excluded.years_min,
                comp_low = excluded.comp_low, comp_high = excluded.comp_high,
                comp_currency = excluded.comp_currency, department = excluded.department,
                requisition_id = excluded.requisition_id, posted_ms = excluded.posted_ms,
                last_seen_ms = excluded.last_seen_ms, closed_ms = NULL,
                clearance = excluded.clearance, sponsorship = excluded.sponsorship,
                facts_json = excluded.facts_json",
            rusqlite::params![
                key,
                enum_str(&p.key.portal),
                p.key.board,
                j.company_id,
                p.company,
                p.role,
                p.location,
                f.country,
                f.work_mode.map(|m| enum_str(&m)),
                f.employment.map(|e| enum_str(&e)),
                f.seniority.map(|x| enum_str(&x)),
                f.years_min,
                comp.and_then(|c| c.low).map(|v| v as i64),
                comp.and_then(|c| c.high).map(|v| v as i64),
                comp.and_then(|c| c.currency).map(|c| enum_str(&c)),
                f.department,
                f.requisition_id,
                p.posted.map(ms),
                ms(j.seen),
                f.clearance,
                f.sponsorship.map(|x| enum_str(&x)),
                to_json(f)?,
            ],
        )?;
        let id = self.int("SELECT id FROM jobs WHERE key = ?1", [&key])?;
        // Contentless FTS5 with `contentless_delete=1`: the old row goes by rowid.
        self.exec("DELETE FROM jobs_fts WHERE rowid = ?1", [id])?;
        let [role, company, location, team, skills, body] = fts_text(p, f);
        self.exec(
            "INSERT INTO jobs_fts (rowid, role, company, location, team, skills, body)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![id, role, company, location, team, skills, body],
        )?;
        self.exec(
            "UPDATE postings SET content_hash = ?2 WHERE key = ?1",
            (&key, j.content_hash),
        )?;
        Ok(id)
    }

    /// Write scores (one transaction). Rows not in `scores` keep theirs. `rank_sig` is stored on
    /// every row written.
    pub fn set_scores(&self, scores: &[JobScore], rank_sig: &str) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            let mut stmt = s.conn.prepare_cached(
                "UPDATE jobs SET fit = ?2, score = ?3, rank_sig = ?4, hard_rule = ?5,
                    hard_note = ?6, dup_of = ?7, have_n = ?8, missing_must_n = ?9,
                    match_json = ?10
                 WHERE key = ?1",
            )?;
            for sc in scores {
                let m = JobMatch {
                    breakdown: sc.breakdown.clone(),
                    reasons: sc.reasons.clone(),
                    overlap: sc.overlap.clone(),
                };
                stmt.execute(rusqlite::params![
                    sc.key.to_string(),
                    sc.fit,
                    sc.score,
                    rank_sig,
                    sc.hard_rule.map(|h| enum_str(&h)),
                    sc.hard_note,
                    sc.dup_of.as_ref().map(PostingKey::to_string),
                    sc.overlap.have.len() as i64,
                    sc.overlap.missing_must.len() as i64,
                    to_json(&m)?,
                ])?;
            }
            Ok(())
        })
    }

    /// Set `dup_of` alone (the ranking pass's duplicate fold over rows it did not rescore). One
    /// transaction.
    pub fn set_dups(&self, dups: &[(PostingKey, Option<PostingKey>)]) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            let mut stmt = s
                .conn
                .prepare_cached("UPDATE jobs SET dup_of = ?2 WHERE key = ?1")?;
            for (k, d) in dups {
                stmt.execute((k.to_string(), d.as_ref().map(PostingKey::to_string)))?;
            }
            Ok(())
        })
    }

    /// One job with its marks, application and icon.
    pub fn job(&self, key: &PostingKey) -> Result<Option<JobRow>> {
        let sql = self.jobs_where(JOB_COLUMNS, "WHERE j.key = ?1");
        let raw = self
            .conn
            .prepare_cached(&sql)?
            .query_row([key.to_string()], row_to_job)
            .optional()?;
        raw.map(finish).transpose()
    }

    /// One page of jobs and the total matching: the text query (every token, the last as a
    /// prefix), every filter in `JobFilters`, every sort, paging. One read snapshot.
    pub fn search_jobs(&self, q: &JobQuery) -> Result<(Vec<JobRow>, u32)> {
        let limit = q.limit.clamp(1, 100);
        self.read_snapshot(|s| {
            let p = s.prepare_query(q)?;
            if !q.query.trim().is_empty() && p.text.is_none() {
                // Text with no searchable token matches nothing.
                return Ok((Vec::new(), 0));
            }
            let relevance = q.sort == JobSort::Relevance && p.text.is_some();

            let mut b = Binds::default();
            let mut from = from_of(q, &[]).to_string();
            if relevance && let Some(t) = &p.text {
                let m = b.text(t.clone());
                from.push_str(&format!(
                    " JOIN (SELECT rowid AS fid, {BM25} AS rel FROM jobs_fts WHERE jobs_fts MATCH {m}) r ON r.fid = j.id"
                ));
            }
            let cond = conditions(q, &p, &mut b, &[], true, !relevance).join(" AND ");
            let total = s
                .conn
                .prepare_cached(&format!("SELECT count(*) {from} WHERE {cond}"))?
                .query_row(b.params(), |r| r.get::<_, i64>(0))?;

            // Two steps: the page's ids (the sort carries narrow columns only), then the rows.
            let lim = b.int(i64::from(limit));
            let off = b.int(i64::from(q.offset));
            let order = order_of(q.sort, relevance);
            let ids: Vec<i64> = s
                .conn
                .prepare_cached(&format!(
                    "SELECT j.id {from} WHERE {cond} ORDER BY {order} LIMIT {lim} OFFSET {off}"
                ))?
                .query_map(b.params(), |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut one = s
                .conn
                .prepare_cached(&s.jobs_where(JOB_COLUMNS, "WHERE j.id = ?1"))?;
            let mut rows = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(raw) = one.query_row([id], row_to_job).optional()? {
                    rows.push(finish(raw)?);
                }
            }
            Ok((rows, total.clamp(0, i64::from(u32::MAX)) as u32))
        })
    }

    /// Facet counts for a query: each dimension with every other filter applied and its own
    /// ignored; `ruled_out` the jobs a hard rule takes out. Owner: A.
    ///
    /// One scan: the jobs matching every non-faceted filter (text, pay, dates, closed,
    /// duplicates) come back with their dimension values, and each dimension is counted over
    /// the rows that pass all the others.
    pub fn job_facets(&self, q: &JobQuery) -> Result<JobFacets> {
        self.read_snapshot(|s| {
            let p = s.prepare_query(q)?;
            if !q.query.trim().is_empty() && p.text.is_none() {
                return Ok(JobFacets::default());
            }
            let mut b = Binds::default();
            let cond = conditions(q, &p, &mut b, &ALL_DIMS, false, true).join(" AND ");
            let states = States::read(s, q.seen)?;
            let sql = format!(
                "SELECT j.work_mode, j.seniority, j.employment, j.country, j.company_id, j.company,
                        j.portal, j.key, j.first_seen_ms, j.hard_rule IS NOT NULL, j.baseline
                 {} WHERE {cond}",
                from_of(q, &ALL_DIMS)
            );
            let dims = DimFilters::of(&q.filters);
            type Counts = HashMap<String, (String, u32)>;
            let mut counts: [Counts; 7] = Default::default();
            let mut ruled_out = 0u32;
            let mut stmt = s.conn.prepare_cached(&sql)?;
            let mut rows = stmt.query(b.params())?;
            while let Some(row) = rows.next()? {
                let key = text_ref(row, 7)?.unwrap_or("");
                let (state, saved) = states.of(key, row.get(8)?, row.get::<_, i64>(10)? != 0);
                let r = FacetRow {
                    work_mode: text_ref(row, 0)?,
                    seniority: text_ref(row, 1)?,
                    employment: text_ref(row, 2)?,
                    country: text_ref(row, 3)?,
                    company_id: text_ref(row, 4)?.unwrap_or(""),
                    company: text_ref(row, 5)?.unwrap_or(""),
                    portal: text_ref(row, 6)?.unwrap_or(""),
                    state,
                    saved,
                    ruled: row.get(9)?,
                };
                if r.ruled && dims.passes_all_but(&r, None) {
                    ruled_out += 1;
                }
                let eligible = match q.filters.eligibility {
                    Eligibility::Eligible => !r.ruled,
                    Eligibility::OnlyRuledOut => r.ruled,
                    Eligibility::All => true,
                };
                if !eligible {
                    continue;
                }
                for (i, d) in ALL_DIMS.iter().enumerate() {
                    if !dims.passes_all_but(&r, Some(*d)) {
                        continue;
                    }
                    let c = &mut counts[i];
                    match d {
                        Dim::WorkMode => {
                            if let Some(v) = r.work_mode {
                                bump(c, v, || label_of(v, WorkMode::label));
                            }
                        }
                        Dim::Seniority => {
                            if let Some(v) = r.seniority {
                                bump(c, v, || label_of(v, Seniority::label));
                            }
                        }
                        Dim::Employment => {
                            if let Some(v) = r.employment {
                                bump(c, v, || label_of(v, EmploymentType::label));
                            }
                        }
                        Dim::Country => {
                            if let Some(v) = r.country {
                                bump(c, v, || v.to_string());
                            }
                        }
                        Dim::Company => bump(c, r.company_id, || r.company.to_string()),
                        Dim::Portal => bump(c, r.portal, || {
                            r.portal
                                .parse::<Portal>()
                                .map(|p| p.label().to_string())
                                .unwrap_or_else(|_| r.portal.to_string())
                        }),
                        Dim::State => bump(c, r.state, || state_label(r.state)),
                    }
                }
            }
            let [wm, se, em, co, cm, po, st] = counts;
            Ok(JobFacets {
                work_mode: facet_counts(wm, None),
                seniority: facet_counts(se, None),
                employment: facet_counts(em, None),
                country: facet_counts(co, None),
                company: facet_counts(cm, Some(COMPANY_FACET_MAX)),
                portal: facet_counts(po, None),
                state: facet_counts(st, None),
                ruled_out,
            })
        })
    }

    /// Every job matching the query, as dots for the field drawing (at most `max`, best first).
    /// A job with no posted date is placed by when it was first seen.
    pub fn job_points(&self, q: &JobQuery, max: u32) -> Result<Vec<JobPoint>> {
        self.read_snapshot(|s| {
            let p = s.prepare_query(q)?;
            if !q.query.trim().is_empty() && p.text.is_none() {
                return Ok(Vec::new());
            }
            let mut b = Binds::default();
            let cond = conditions(q, &p, &mut b, &[], true, true).join(" AND ");
            let lim = b.int(i64::from(max));
            let states = States::read(s, q.seen)?;
            let sql = format!(
                "SELECT j.key, COALESCE(j.posted_ms, j.first_seen_ms), j.score, j.first_seen_ms,
                        j.baseline
                 {} WHERE {cond} ORDER BY {BEST} LIMIT {lim}",
                from_of(q, &[])
            );
            let now = ms(q.now);
            let mut stmt = s.conn.prepare_cached(&sql)?;
            let points = stmt
                .query_map(b.params(), |r| {
                    let key: String = r.get(0)?;
                    let at: i64 = r.get(1)?;
                    let (state, _) = states.of(&key, r.get(3)?, r.get::<_, i64>(4)? != 0);
                    Ok(JobPoint {
                        key: key.parse().unwrap_or_default(),
                        age_days: ((now - at).max(0) as f64 / 86_400_000.0) as f32,
                        score: r.get::<_, f64>(2)? as f32,
                        state: parse_enum(Some(state.to_string())).unwrap_or_default(),
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(points)
        })
    }

    /// After a successful sweep of one board: every open job of that board not in `open` gets
    /// `closed_ms = at`; a closed one that is listed again is opened (and every listed one is
    /// seen at `at`). Returns the keys closed now. One transaction.
    pub fn mark_closed(
        &self,
        portal: Portal,
        board: &str,
        open: &[PostingKey],
        at: Timestamp,
    ) -> Result<Vec<PostingKey>> {
        let listed: Vec<String> = open.iter().map(PostingKey::to_string).collect();
        let listed = serde_json::to_string(&listed)?;
        let board = board.trim().to_ascii_lowercase();
        self.atomic(Durability::Normal, |s| {
            let mut stmt = s.conn.prepare_cached(
                "UPDATE jobs SET closed_ms = ?3
                 WHERE portal = ?1 AND board = ?2 AND closed_ms IS NULL
                   AND key NOT IN (SELECT value FROM json_each(?4))
                 RETURNING key",
            )?;
            let closed = stmt
                .query_map(
                    rusqlite::params![enum_str(&portal), board, ms(at), listed],
                    |r| r.get::<_, String>(0),
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            s.exec(
                "UPDATE jobs SET closed_ms = NULL, last_seen_ms = ?3
                 WHERE portal = ?1 AND board = ?2
                   AND key IN (SELECT value FROM json_each(?4))",
                rusqlite::params![enum_str(&portal), board, ms(at), listed],
            )?;
            let mut keys: Vec<PostingKey> = closed.iter().filter_map(|k| k.parse().ok()).collect();
            keys.sort();
            Ok(keys)
        })
    }

    /// Delete the postings closed before `before` that have no application and no saved mark
    /// (their `jobs`, `jobs_fts` and `postings` rows; marks stay). Returns how many. One
    /// transaction.
    pub fn prune_closed(&self, before: Timestamp) -> Result<u32> {
        self.atomic(Durability::Normal, |s| {
            let doomed: Vec<(i64, String)> = s
                .conn
                .prepare_cached(
                    "SELECT j.id, j.key FROM jobs j
                     WHERE j.closed_ms IS NOT NULL AND j.closed_ms < ?1
                       AND NOT EXISTS (SELECT 1 FROM applications a WHERE a.posting_key = j.key)
                       AND NOT EXISTS (SELECT 1 FROM job_marks m
                                       WHERE m.posting_key = j.key AND m.saved_ms IS NOT NULL)",
                )?
                .query_map([ms(before)], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            {
                let mut fts = s
                    .conn
                    .prepare_cached("DELETE FROM jobs_fts WHERE rowid = ?1")?;
                let mut job = s.conn.prepare_cached("DELETE FROM jobs WHERE id = ?1")?;
                let mut posting = s
                    .conn
                    .prepare_cached("DELETE FROM postings WHERE key = ?1")?;
                for (id, key) in &doomed {
                    fts.execute([id])?;
                    job.execute([id])?;
                    posting.execute([key])?;
                }
            }
            Ok(doomed.len() as u32)
        })
    }

    /// The company's other open jobs, best first (`limit` at most).
    pub fn siblings(&self, key: &PostingKey, limit: u32) -> Result<Vec<JobRow>> {
        let Some(me) = self.job(key)? else {
            return Ok(Vec::new());
        };
        let sql = self.jobs_where(
            JOB_COLUMNS,
            "WHERE j.company_id = ?1 AND j.key <> ?2 AND j.closed_ms IS NULL AND j.dup_of IS NULL
             ORDER BY j.fit DESC, j.score DESC, j.key LIMIT ?3",
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let raws = stmt
            .query_map(
                rusqlite::params![me.company_id, key.to_string(), limit],
                row_to_job,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        raws.into_iter().map(finish).collect()
    }

    /// The roles list (`roles.list`): open, eligible, scored, not hidden and not a duplicate, in
    /// the catalog's best order, with each posting; and the total.
    pub fn top_jobs(&self, page: u32, size: u32) -> Result<(Vec<(JobRow, Posting)>, u32)> {
        self.read_snapshot(|s| {
            const WHERE: &str = "WHERE j.closed_ms IS NULL AND j.hard_rule IS NULL
                AND j.dup_of IS NULL AND j.rank_sig <> '' AND j.fit > 0
                AND (m.hidden_ms IS NULL OR a.id IS NOT NULL)";
            let total = s.int(&format!("SELECT count(*) {COUNT_JOINS} {WHERE}"), [])?;
            let sql = format!(
                "SELECT {JOB_COLUMNS}, p.json {JOB_JOINS} JOIN postings p ON p.key = j.key
                 {WHERE} ORDER BY {BEST} LIMIT ?1 OFFSET ?2"
            );
            let mut stmt = s.conn.prepare_cached(&sql)?;
            let raws = stmt
                .query_map(
                    rusqlite::params![size, i64::from(page) * i64::from(size)],
                    |r| Ok((row_to_job(r)?, r.get::<_, String>(JOB_COLUMN_COUNT)?)),
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut out = Vec::with_capacity(raws.len());
            for (raw, json) in raws {
                out.push((finish(raw)?, from_json(&json)?));
            }
            Ok((out, total.clamp(0, i64::from(u32::MAX)) as u32))
        })
    }

    /// Every catalog row, slim (no JSON documents but the score's time), for the ranking
    /// pass's decisions: what to rescore and how duplicates fold.
    pub fn catalog_index(&self) -> Result<Vec<JobIndex>> {
        self.read_snapshot(|s| {
            let mut stmt = s.conn.prepare_cached(
                "SELECT j.key, j.role, j.company, j.location, j.posted_ms, j.closed_ms,
                        j.hard_rule, j.fit, j.score, j.dup_of, j.rank_sig,
                        json_extract(j.match_json, '$.breakdown.scoredAt'), p.content_hash
                 FROM jobs j LEFT JOIN postings p ON p.key = j.key",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    let key: String = r.get(0)?;
                    let dup: Option<String> = r.get(9)?;
                    let scored: Option<String> = r.get(11)?;
                    Ok(JobIndex {
                        key: key.parse().unwrap_or_default(),
                        role: r.get(1)?,
                        company: r.get(2)?,
                        location: r.get(3)?,
                        posted: ts(r.get(4)?),
                        closed: ts(r.get(5)?),
                        hard_rule: parse_enum(r.get(6)?),
                        fit: r.get::<_, i64>(7)?.clamp(0, 4) as u8,
                        score: r.get(8)?,
                        dup_of: dup.and_then(|d| d.parse().ok()),
                        rank_sig: r.get(10)?,
                        scored_at: scored
                            .and_then(|t| Timestamp::parse(&t).ok())
                            .filter(|t| t.unix() > 0),
                        content_hash: r.get(12)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// The posting and the stored facts of each key that has a catalog row (in the order
    /// given; keys without one are left out), for scoring.
    pub fn scoring_inputs(&self, keys: &[PostingKey]) -> Result<Vec<(Posting, JobFacts)>> {
        self.read_snapshot(|s| {
            let mut stmt = s.conn.prepare_cached(
                "SELECT p.json, j.facts_json FROM jobs j JOIN postings p ON p.key = j.key
                 WHERE j.key = ?1",
            )?;
            let mut out = Vec::with_capacity(keys.len());
            for k in keys {
                let row = stmt
                    .query_row([k.to_string()], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })
                    .optional()?;
                if let Some((p, f)) = row {
                    out.push((from_json(&p)?, from_json(&f)?));
                }
            }
            Ok(out)
        })
    }

    /// Stored postings with no catalog row yet, or never derived (`content_hash` NULL): the
    /// backfill's work list.
    pub fn postings_without_jobs(&self) -> Result<Vec<PostingKey>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT p.key FROM postings p LEFT JOIN jobs j ON j.key = p.key
             WHERE j.id IS NULL OR p.content_hash IS NULL ORDER BY p.key",
        )?;
        let keys = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(keys.iter().filter_map(|k| k.parse().ok()).collect())
    }

    /// Every stored posting's `content_hash`, where it has a catalog row (`None`: never derived).
    pub fn derived_hashes(&self) -> Result<HashMap<PostingKey, Option<String>>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT p.key, p.content_hash FROM postings p JOIN jobs j ON j.key = p.key",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(k, h)| Some((k.parse().ok()?, h)))
            .collect())
    }

    /// Record what the user did to a job. `Viewed` keeps the first time; `Unsave` and `Unhide`
    /// clear.
    pub fn set_mark(&self, key: &PostingKey, action: JobMarkAction, at: Timestamp) -> Result<()> {
        let col = match action {
            JobMarkAction::Viewed => "viewed_ms = COALESCE(viewed_ms, ?2)",
            JobMarkAction::Save => "saved_ms = ?2",
            JobMarkAction::Unsave => "saved_ms = NULL",
            JobMarkAction::Hide => "hidden_ms = ?2",
            JobMarkAction::Unhide => "hidden_ms = NULL",
        };
        self.atomic(Durability::Normal, |s| {
            s.exec(
                "INSERT INTO job_marks (posting_key) VALUES (?1) ON CONFLICT (posting_key) DO NOTHING",
                [key.to_string()],
            )?;
            s.exec(
                &format!("UPDATE job_marks SET {col} WHERE posting_key = ?1"),
                rusqlite::params![key.to_string(), ms(at)],
            )?;
            Ok(())
        })
    }

    /// The marks of these jobs (every key, marked or not), in the order given.
    pub fn marks(&self, keys: &[PostingKey]) -> Result<Vec<JobMarks>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT viewed_ms, saved_ms, hidden_ms FROM job_marks WHERE posting_key = ?1",
        )?;
        let mut out = Vec::with_capacity(keys.len());
        for k in keys {
            let m = stmt
                .query_row([k.to_string()], |r| {
                    Ok((
                        r.get::<_, Option<i64>>(0)?,
                        r.get::<_, Option<i64>>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                    ))
                })
                .optional()?;
            let (v, s, h) = m.unwrap_or_default();
            out.push(JobMarks {
                key: k.clone(),
                viewed: ts(v),
                saved: ts(s),
                hidden: ts(h),
            });
        }
        Ok(out)
    }

    /// When the user last looked at the Jobs page.
    pub fn jobs_seen(&self) -> Result<Option<Timestamp>> {
        Ok(self
            .kv_get(JOBS_SEEN_KEY)?
            .and_then(|v| v.parse::<i64>().ok())
            .map(Timestamp::from_unix_millis))
    }

    /// `jobs.seen`.
    pub fn set_jobs_seen(&self, at: Timestamp) -> Result<()> {
        self.kv_set(JOBS_SEEN_KEY, &ms(at).to_string())
    }

    /// Open jobs first seen after the last `jobs.seen` (the `NEW` tally and
    /// `jobs.updated.new`): eligible, not a duplicate, not hidden, no application, and not part
    /// of the catalog's baseline.
    pub fn jobs_new_count(&self) -> Result<u32> {
        let seen = self.jobs_seen()?.map(ms);
        let n = self.int(
            "SELECT count(*) FROM jobs j LEFT JOIN job_marks m ON m.posting_key = j.key
             LEFT JOIN applications a ON a.posting_key = j.key
             WHERE j.closed_ms IS NULL AND j.hard_rule IS NULL AND j.dup_of IS NULL
               AND a.id IS NULL AND m.viewed_ms IS NULL AND m.saved_ms IS NULL
               AND m.hidden_ms IS NULL AND j.baseline = 0
               AND (?1 IS NULL OR j.first_seen_ms > ?1)",
            [seen],
        )?;
        Ok(n.clamp(0, i64::from(u32::MAX)) as u32)
    }

    /// Mark rows as the catalog's baseline (never `new`): the postings of a board's first
    /// successful sweep, or the ones indexed by the backfill. Keys without a row are skipped.
    /// One transaction.
    pub fn mark_jobs_baseline(&self, keys: &[PostingKey]) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            let mut stmt = s
                .conn
                .prepare_cached("UPDATE jobs SET baseline = 1 WHERE key = ?1 AND baseline = 0")?;
            for k in keys {
                stmt.execute([k.to_string()])?;
            }
            Ok(())
        })
    }

    /// The catalog holds at least one row (open or closed) of this board.
    pub fn board_has_jobs(&self, portal: Portal, board: &str) -> Result<bool> {
        Ok(self.int(
            "SELECT EXISTS (SELECT 1 FROM jobs WHERE portal = ?1 AND lower(board) = lower(?2))",
            (enum_str(&portal), board),
        )? != 0)
    }

    /// How many jobs the catalog holds (open and closed).
    pub fn jobs_count(&self) -> Result<u32> {
        Ok(self.int("SELECT count(*) FROM jobs", [])? as u32)
    }

    /// Set or clear a job's `closed_ms` directly (the demo seed; folding in the retired
    /// `closed_postings` list).
    pub fn set_job_closed(&self, key: &PostingKey, closed: Option<Timestamp>) -> Result<()> {
        self.exec(
            "UPDATE jobs SET closed_ms = ?2 WHERE key = ?1",
            rusqlite::params![key.to_string(), closed.map(ms)],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_column_count_matches_the_column_list() {
        assert_eq!(JOB_COLUMNS.split(',').count(), JOB_COLUMN_COUNT);
    }

    /// Round 3 correction: a baseline row (its board's first successful sweep, or the backfill)
    /// is never `new`; a later one is new until seen.
    #[test]
    fn a_baseline_row_is_never_new() {
        let s = Store::open_in_memory().unwrap();
        let ws = nv_core::demo::workspace();
        let at = Timestamp::from_unix(1_795_000_000);
        let facts = JobFacts::default();
        let keys: Vec<PostingKey> = ws.postings.iter().take(3).map(|p| p.key.clone()).collect();
        for p in ws.postings.iter().take(3) {
            s.upsert_posting(p).unwrap();
            s.upsert_job(&JobWrite {
                posting: p,
                facts: &facts,
                company_id: "c",
                content_hash: "h",
                seen: at,
            })
            .unwrap();
        }
        assert_eq!(s.jobs_new_count().unwrap(), 3);
        s.mark_jobs_baseline(&keys[..2]).unwrap();
        assert_eq!(s.jobs_new_count().unwrap(), 1);
        let row = |k: &PostingKey| s.job(k).unwrap().unwrap();
        assert!(row(&keys[0]).baseline);
        assert_eq!(row(&keys[0]).state(None), JobState::Viewed);
        assert_eq!(row(&keys[2]).state(None), JobState::New);
        // Marking again, or a key with no row, changes nothing.
        s.mark_jobs_baseline(&[keys[0].clone(), PostingKey::default()])
            .unwrap();
        assert_eq!(s.jobs_new_count().unwrap(), 1);
        assert!(s.board_has_jobs(keys[2].portal, &keys[2].board).unwrap());
        assert!(!s.board_has_jobs(keys[2].portal, "no-such-board").unwrap());
    }

    #[test]
    fn fts_queries_are_quoted_with_a_prefix_on_the_last_token() {
        assert_eq!(fts_query("  "), None);
        assert_eq!(fts_query("rust"), Some("\"rust\"*".to_string()));
        assert_eq!(
            fts_query("senior plat"),
            Some("\"senior\" \"plat\"*".to_string())
        );
        // Operators and quotes cannot escape the quoting.
        assert_eq!(
            fts_query("a\" OR NEAR(x"),
            Some("\"a\" \"OR\" \"NEAR\" \"x\"*".to_string())
        );
        assert_eq!(fts_query("c++ c#"), Some("\"c++\" \"c#\"*".to_string()));
    }

    #[test]
    fn binds_number_every_value() {
        let mut b = Binds::default();
        assert_eq!(b.text("a"), "?1");
        assert_eq!(b.list(["x".to_string(), "y".to_string()]), "(?2, ?3)");
        assert_eq!(b.int(4), "?4");
        assert_eq!(b.0.len(), 4);
    }
}
