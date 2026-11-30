//! The jobs catalog (round 3, `nostavio-jobs-portals-build.md` §2.1 and §3): facts derived from
//! a posting, the match breakdown, the list card, the detail, filters, sort and facets.
//!
//! These live in nv-core (not nv-proto) because the store queries by them and the engine
//! produces them; nv-proto carries them on the wire as they are.

use serde::{Deserialize, Serialize};

use super::{
    AppStatus, AppliedBefore, Comp, FormQuestionType, Portal, PostingFlag, PostingKey, RowSource,
    Timestamp, WorkMode,
};

/// The level a posting is written for (and, round 4, a level the user wants:
/// `Preferences::levels`). Round 4: it scores (`MatchBreakdown::level`) and may rule a posting
/// out (`HardRule::Level`, switched by `MatchRules::rule_out_levels`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Seniority {
    Intern,
    Entry,
    Mid,
    Senior,
    Staff,
    Principal,
    Manager,
    Director,
    Executive,
}

impl Seniority {
    pub const ALL: [Seniority; 9] = [
        Seniority::Intern,
        Seniority::Entry,
        Seniority::Mid,
        Seniority::Senior,
        Seniority::Staff,
        Seniority::Principal,
        Seniority::Manager,
        Seniority::Director,
        Seniority::Executive,
    ];

    /// Display word: `Intern`, `Entry`, `Mid`, `Senior`...
    pub fn label(self) -> &'static str {
        match self {
            Seniority::Intern => "Intern",
            Seniority::Entry => "Entry",
            Seniority::Mid => "Mid",
            Seniority::Senior => "Senior",
            Seniority::Staff => "Staff",
            Seniority::Principal => "Principal",
            Seniority::Manager => "Manager",
            Seniority::Director => "Director",
            Seniority::Executive => "Executive",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum EmploymentType {
    FullTime,
    PartTime,
    Contract,
    Internship,
    Temporary,
}

impl EmploymentType {
    pub const ALL: [EmploymentType; 5] = [
        EmploymentType::FullTime,
        EmploymentType::PartTime,
        EmploymentType::Contract,
        EmploymentType::Internship,
        EmploymentType::Temporary,
    ];

    /// `Full-time`, `Part-time`, `Contract`, `Internship`, `Temporary`.
    pub fn label(self) -> &'static str {
        match self {
            EmploymentType::FullTime => "Full-time",
            EmploymentType::PartTime => "Part-time",
            EmploymentType::Contract => "Contract",
            EmploymentType::Internship => "Internship",
            EmploymentType::Temporary => "Temporary",
        }
    }
}

/// What the posting says about visa sponsorship. `None` (on the fact) means it says nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Sponsorship {
    Refuses,
    Offers,
}

/// Why a posting fails the user's preferences (moved from `rank.rs`; `rank::HardRule` re-exports
/// it). A ruled-out job is kept in the catalog with the rule and a note, never dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum HardRule {
    /// Work mode is not one the user accepts.
    Mode,
    /// The user needs sponsorship and the posting refuses it.
    Sponsorship,
    /// The top of the posted range is below the user's minimum (same currency only).
    Salary,
    /// Round 4: the posting asks for more years than the user has plus
    /// `MatchRules::experience_gap_years` (note `Asks 10+ years`).
    Experience,
    /// Round 4: the posting is more than one level above the highest level the user wants
    /// (`MatchRules::rule_out_levels`; note `Staff role, above your level`).
    Level,
    /// Round 4: the posting's work country is stated, is not one the user is authorised in, and
    /// the posting is not open to the user's country (`MatchRules::rule_out_other_countries`;
    /// note `In Germany, where you are not authorised`).
    Country,
}

/// Everything read from one posting without AI (`facts::derive`). A value that cannot be read
/// is `None` or empty; the window prints `NOT STATED`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct JobFacts {
    pub seniority: Option<Seniority>,
    pub employment: Option<EmploymentType>,
    pub years_min: Option<u8>,
    pub years_max: Option<u8>,
    /// ISO 3166-1 alpha-2 (`US`, `DE`).
    pub country: Option<String>,
    /// State, province or region as written (`WA`, `Bavaria`).
    pub region: Option<String>,
    pub work_mode: Option<WorkMode>,
    pub department: String,
    pub team: String,
    pub requisition_id: String,
    pub comp: Option<Comp>,
    pub sponsorship: Option<Sponsorship>,
    pub clearance: bool,
    /// Must-have keywords, as the posting spells them.
    pub must: Vec<String>,
    pub nice: Vec<String>,
    pub tech: Vec<String>,
    pub tools: Vec<String>,
    pub domains: Vec<String>,
    /// Essay prompts written in the posting text.
    pub essay_prompts: Vec<String>,
    pub flags: Vec<PostingFlag>,
    /// The host the application form is on (`boards.greenhouse.io`, `careers.acme.example`).
    pub apply_host: String,
}

/// One term of the score.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MatchPart {
    pub points: f64,
    pub max: f64,
    /// A few words: `Exact title`, `9 of 12 skills`, `Remote`, `Posted 2d ago`.
    pub note: String,
}

/// The score, term by term. Round 4: the weights are `MatchRules::weights` scaled to sum to 100
/// (defaults title 40, skills 20, mode 10, location 10, level 10, freshness 5, base 5); each
/// part's `max` is its scaled weight, and `total` is the sum of every part's points plus `base`
/// (rounded to cents), which is the score `rank` gives.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MatchBreakdown {
    pub title: MatchPart,
    pub skills: MatchPart,
    pub mode: MatchPart,
    pub location: MatchPart,
    pub level: MatchPart,
    pub freshness: MatchPart,
    pub base: f64,
    pub total: f64,
    /// 1 to 4.
    pub fit: u8,
    pub scored_at: Timestamp,
}

/// Where a job stands for the user. Precedence when several hold: Applied, Added, Hidden,
/// Saved, Viewed, New.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    /// Never opened (first seen after the last `jobs.seen`).
    #[default]
    New,
    Viewed,
    Saved,
    Hidden,
    /// On the deck (an application exists, not yet sent).
    Added,
    /// Sent (the application is Submitting or Submitted).
    Applied,
}

/// The few facts a list row shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobCardFacts {
    pub seniority: Option<Seniority>,
    pub employment: Option<EmploymentType>,
    pub work_mode: Option<WorkMode>,
    /// ISO alpha-2.
    pub country: Option<String>,
    /// Short pay display (`$180K`, `$165K – $195K`).
    pub comp: Option<String>,
    pub years_min: Option<u8>,
}

/// One row of the Jobs list.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobCard {
    pub key: PostingKey,
    pub company: String,
    pub company_id: String,
    /// The cached icon's etag (`companies.icons`); `None`: draw the letter tile.
    pub icon_etag: Option<String>,
    pub role: String,
    pub location: String,
    pub facts: JobCardFacts,
    pub posted: Option<Timestamp>,
    /// 1 to 4.
    pub fit: u8,
    pub score: f64,
    /// At most 3 short phrases.
    pub reasons: Vec<String>,
    /// Required skills the user has, and required skills missing.
    pub have: u16,
    pub missing_must: u16,
    pub hard_rule: Option<HardRule>,
    /// Why it is ruled out, one line (`On-site in Portland`).
    pub hard_note: String,
    pub closed: bool,
    pub state: JobState,
    pub saved: bool,
    pub application_id: Option<String>,
    pub portal: Portal,
    /// Round 5 (§2.3): a history row or a tracked application at the same company with the
    /// same or a near-identical title (`APPLIED BEFORE`; launching asks once). `None` when not
    /// (and from a host before round 5). Carried by `jobs.search` rows and `jobs.get`'s card.
    #[serde(default)]
    pub applied_before: Option<AppliedBefore>,
}

/// Which jobs the hard rules let through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Eligibility {
    /// No hard rule fails (the default).
    #[default]
    Eligible,
    All,
    OnlyRuledOut,
}

/// `jobs.search` and `jobs.points` filters. Every list empty means "any". Defaults: eligible
/// only, everything but Hidden, open only, duplicates folded.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct JobFilters {
    pub work_modes: Vec<WorkMode>,
    pub seniority: Vec<Seniority>,
    pub employment: Vec<EmploymentType>,
    /// ISO alpha-2.
    pub countries: Vec<String>,
    /// Company ids.
    pub companies: Vec<String>,
    pub portals: Vec<Portal>,
    /// Board slugs.
    pub boards: Vec<String>,
    /// The top of the posted range is at least this (annual, the user's currency).
    pub salary_min: Option<u64>,
    pub posted_within_days: Option<u32>,
    /// Jobs asking for at most this many years.
    pub years_max: Option<u8>,
    pub min_fit: Option<u8>,
    /// Only jobs whose posting says it sponsors (`Sponsorship stated`).
    pub sponsorship_ok: bool,
    pub exclude_clearance: bool,
    pub eligibility: Eligibility,
    /// Empty: every state but Hidden.
    pub states: Vec<JobState>,
    pub hide_applied: bool,
    pub saved_only: bool,
    pub include_closed: bool,
    pub include_duplicates: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum JobSort {
    /// Fit, then score, then newest, then key.
    #[default]
    Best,
    Newest,
    /// Top of the posted range, highest first; unknown pay last.
    Salary,
    /// Company name A to Z, then best.
    Company,
    /// Text match first (only meaningful with a query; otherwise as Best).
    Relevance,
}

/// One facet value: `Remote 84`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FacetCount {
    /// The filter value as the wire spells it (`remote`, `senior`, `US`, a company id).
    pub value: String,
    pub label: String,
    pub n: u32,
}

/// Counts per filter dimension, each with every other filter applied and its own ignored.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobFacets {
    pub work_mode: Vec<FacetCount>,
    pub seniority: Vec<FacetCount>,
    pub employment: Vec<FacetCount>,
    pub country: Vec<FacetCount>,
    pub company: Vec<FacetCount>,
    pub portal: Vec<FacetCount>,
    pub state: Vec<FacetCount>,
    /// Jobs a hard rule takes out under the current filters (`Show ruled out 37`).
    pub ruled_out: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SectionKind {
    About,
    /// What you will do.
    Do,
    Must,
    Nice,
    Benefits,
    #[default]
    Other,
}

/// One section of a posting's description (`facts::sections_of`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobSection {
    /// As written; empty for the opening paragraphs.
    pub heading: String,
    pub kind: SectionKind,
    pub paragraphs: Vec<String>,
    pub bullets: Vec<String>,
}

/// One required or preferred skill, and whether the user has it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkillMark {
    /// As the posting spells it.
    pub name: String,
    pub have: bool,
    /// The user's own skill that covers it, when different (`Postgres` for `PostgreSQL`).
    pub via: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkillsView {
    pub must: Vec<SkillMark>,
    pub nice: Vec<SkillMark>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CoverageState {
    /// An answer is on file (its source in `QuestionCoverage::source`).
    Covered,
    /// Required and not on file.
    #[default]
    NeedsYou,
    /// A box only the user can agree to.
    Consent,
    /// Optional and not on file.
    Optional,
}

/// One application question and whether the user's facts cover it. Labels and states only,
/// never values (`coverage::question_coverage`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct QuestionCoverage {
    pub label: String,
    pub required: bool,
    pub kind: FormQuestionType,
    pub state: CoverageState,
    /// Where the answer would come from (`Covered` only).
    pub source: Option<RowSource>,
}

/// The application already made for a job.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AppRef {
    pub id: String,
    pub status: AppStatus,
}

/// `jobs.get`: everything the job detail shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobDetail {
    pub card: JobCard,
    /// The posting page (kept as the board gave it; never rebuilt from the key).
    pub url: String,
    pub apply_url: String,
    pub sections: Vec<JobSection>,
    pub facts: JobFacts,
    pub skills: SkillsView,
    pub breakdown: MatchBreakdown,
    /// The board exposes the form's questions (else `NOT KNOWN UNTIL OPENED`).
    pub questions_known: bool,
    pub questions: Vec<QuestionCoverage>,
    /// The company's other open roles, at most 8.
    pub siblings: Vec<JobCard>,
    pub application: Option<AppRef>,
}

/// One dot of the field drawing (`jobs.points`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobPoint {
    pub key: PostingKey,
    pub age_days: f32,
    pub score: f32,
    pub state: JobState,
}

/// `jobs.mark`: what the user did to a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum JobMarkAction {
    Viewed,
    Save,
    Unsave,
    Hide,
    Unhide,
}

/// The user's marks on one job (`job_marks`). Kept across a posting closing and coming back.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobMarks {
    pub key: PostingKey,
    pub viewed: Option<Timestamp>,
    pub saved: Option<Timestamp>,
    pub hidden: Option<Timestamp>,
}

// ---------------------------------------------------------------------------------------------
// Boards and companies (`boards.*`, `companies.*`; owner B)

/// How a board came to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum BoardSource {
    /// `desktop/fixtures/boards.json`.
    #[default]
    Starter,
    /// `Settings::boards` (seeded once from them).
    Settings,
    /// Added in Settings, `BOARDS` (`boards.add`).
    User,
    /// Found through a pasted link.
    Link,
}

/// One board the feed reads, with its sweep health (`boards.list`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardStatus {
    pub portal: Portal,
    pub board: String,
    pub company_id: String,
    pub company: String,
    /// The employer's registrable domain (for its icon).
    pub domain: Option<String>,
    pub source: BoardSource,
    pub added: Timestamp,
    pub last_sweep: Option<Timestamp>,
    pub last_ok: Option<Timestamp>,
    /// One line, no personal data (`Board not found (404)`).
    pub last_error: Option<String>,
    pub last_error_at: Option<Timestamp>,
    /// Open postings at the last good sweep.
    pub open_count: u32,
    /// Sweeps failed in a row.
    pub failures: u32,
}

/// `boards.resolve`: what a careers page link is, for the live preview (`GREENHOUSE · acme`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardCandidate {
    /// `None`: not a board the app reads (`NOT A BOARD WE READ`).
    pub board: Option<super::BoardRef>,
    /// The board is already in the list.
    pub already_added: bool,
    /// Why not, when `board` is `None` (one line).
    pub reason: String,
}

/// Where a company's domain came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DomainSource {
    /// The starter list or `Settings::boards`.
    #[default]
    Starter,
    /// Set on the host PC (`companies.set_domain`, `boards.add` with a domain).
    User,
    /// Read from the board's own data.
    Board,
}

/// Where a company's icon stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum IconState {
    /// Not fetched yet (or no domain): the letter tile.
    #[default]
    None,
    Ready,
    /// The last fetch failed; retried later.
    Failed,
    /// The domain is refused (private address, off the registrable domain): never fetched.
    Refused,
}

/// One employer (`companies`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CompanyInfo {
    /// Stable slug of the display name (`northcove-health`).
    pub id: String,
    pub name: String,
    pub domain: Option<String>,
    pub domain_source: Option<DomainSource>,
    pub icon_state: IconState,
    pub icon_etag: Option<String>,
}

/// The catalog's work in progress (`HostStatus::catalog`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CatalogState {
    #[default]
    Idle,
    Sweeping,
    /// Deriving facts (`INDEXING 3,200 OF 6,500`).
    Indexing,
    Ranking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CatalogStatus {
    pub state: CatalogState,
    pub done: u32,
    pub total: u32,
    /// The catalog's revision: bumps whenever search results may differ.
    pub rev: u64,
    /// Round 4 correction: the latest refresh the user asked for (`roles.refresh`).
    #[serde(default)]
    pub refresh: RefreshRun,
}

/// The latest `roles.refresh` (round 4 correction), so the window can show that a refresh it
/// asked for started and when it finished. `started_at` is `None` until one is asked for after
/// the host started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct RefreshRun {
    /// When the latest `roles.refresh` started.
    pub started_at: Option<Timestamp>,
    /// When it finished; `None` while it runs.
    pub finished_at: Option<Timestamp>,
    /// It finished without an error (a board that could not be read is recorded on its row,
    /// not here).
    pub ok: bool,
}
