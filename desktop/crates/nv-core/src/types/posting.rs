//! Postings, the parsed target, ranking inputs and outputs.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{Seniority, Timestamp};

/// Applicant-tracking system behind a posting.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Portal {
    Greenhouse,
    Lever,
    Ashby,
    Workable,
    Workday,
    Phenom,
    Icims,
    /// The vendor careers-site family (`/careers/JobDetail/...`). A working name: the vendor
    /// is inferred from URL shape and is unconfirmed.
    Avature,
    /// Oracle Recruiting Cloud (`*.fa.*.oraclecloud.com/hcmUI/CandidateExperience/...`).
    Oracle,
    /// `jobs.smartrecruiters.com/{company}/{id}-slug`. Wire name `smartrecruiters`.
    SmartRecruiters,
    #[default]
    Other,
}

impl Portal {
    pub const ALL: [Portal; 11] = [
        Portal::Greenhouse,
        Portal::Lever,
        Portal::Ashby,
        Portal::Workable,
        Portal::Workday,
        Portal::Phenom,
        Portal::Icims,
        Portal::Avature,
        Portal::Oracle,
        Portal::SmartRecruiters,
        Portal::Other,
    ];

    /// Lower-case wire name, e.g. `greenhouse`.
    pub fn as_str(self) -> &'static str {
        match self {
            Portal::Greenhouse => "greenhouse",
            Portal::Lever => "lever",
            Portal::Ashby => "ashby",
            Portal::Workable => "workable",
            Portal::Workday => "workday",
            Portal::Phenom => "phenom",
            Portal::Icims => "icims",
            Portal::Avature => "avature",
            Portal::Oracle => "oracle",
            Portal::SmartRecruiters => "smartrecruiters",
            Portal::Other => "other",
        }
    }

    /// Display name, e.g. `Greenhouse`.
    pub fn label(self) -> &'static str {
        match self {
            Portal::Greenhouse => "Greenhouse",
            Portal::Lever => "Lever",
            Portal::Ashby => "Ashby",
            Portal::Workable => "Workable",
            Portal::Workday => "Workday",
            Portal::Phenom => "Phenom",
            Portal::Icims => "iCIMS",
            Portal::Avature => "Avature",
            Portal::Oracle => "Oracle",
            Portal::SmartRecruiters => "SmartRecruiters",
            Portal::Other => "Other",
        }
    }

    /// Boards with a public API the feed reads (Greenhouse, Lever, Ashby).
    pub fn has_public_board(self) -> bool {
        matches!(self, Portal::Greenhouse | Portal::Lever | Portal::Ashby)
    }
}

impl fmt::Display for Portal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PostingKeyError {
    #[error("posting key needs three parts `portal:board:id`: {0}")]
    Shape(String),
    #[error("unknown portal `{0}`")]
    Portal(String),
}

impl FromStr for Portal {
    type Err = PostingKeyError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Portal::ALL
            .into_iter()
            .find(|p| p.as_str() == s)
            .ok_or_else(|| PostingKeyError::Portal(s.to_string()))
    }
}

/// Canonical dedupe key: a pasted link and a feed result for the same job resolve to one key.
/// Displays and serializes as `greenhouse:acme:12345` (board and id never contain `:`;
/// any extra `:` stays in the id).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
// On the wire it is the string `greenhouse:acme:12345`.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
pub struct PostingKey {
    pub portal: Portal,
    /// Board slug (Greenhouse board token, Lever site, Ashby board), lower case.
    pub board: String,
    /// The board's own posting id.
    pub id: String,
}

impl PostingKey {
    pub fn new(portal: Portal, board: impl Into<String>, id: impl Into<String>) -> PostingKey {
        PostingKey {
            portal,
            board: board.into(),
            id: id.into(),
        }
    }
}

impl fmt::Display for PostingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.portal, self.board, self.id)
    }
}

impl FromStr for PostingKey {
    type Err = PostingKeyError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.splitn(3, ':');
        let (Some(portal), Some(board), Some(id)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(PostingKeyError::Shape(s.to_string()));
        };
        if board.is_empty() || id.is_empty() {
            return Err(PostingKeyError::Shape(s.to_string()));
        }
        Ok(PostingKey {
            portal: portal.parse()?,
            board: board.to_string(),
            id: id.to_string(),
        })
    }
}

impl Serialize for PostingKey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PostingKey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Renamed from `BlockerKind` to free the word "blocker".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PostingFlagKind {
    Clearance,
    Citizenship,
    Country,
    Experience,
    Onsite,
    Stale,
    Closed,
}

/// Something in a posting that may rule it out (renamed from `Blocker`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PostingFlag {
    pub kind: PostingFlagKind,
    pub note: String,
    /// `true`: never auto-apply.
    pub hard: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FormQuestionType {
    #[default]
    Text,
    Longtext,
    Select,
    Multiselect,
    File,
    Boolean,
}

/// A real form field when the portal exposes it (Greenhouse `questions=true`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FormQuestion {
    /// Field name on the form (Greenhouse `name`), stable per posting.
    pub id: String,
    pub label: String,
    pub required: bool,
    #[serde(rename = "type")]
    pub kind: FormQuestionType,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WorkMode {
    Remote,
    Hybrid,
    Onsite,
}

impl WorkMode {
    /// `Remote`, `Hybrid`, `On-site`.
    pub fn label(self) -> &'static str {
        match self {
            WorkMode::Remote => "Remote",
            WorkMode::Hybrid => "Hybrid",
            WorkMode::Onsite => "On-site",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Direction {
    #[default]
    Same,
    StepUp,
    Different,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "UPPERCASE")]
pub enum Currency {
    #[default]
    Usd,
    Eur,
    Gbp,
}

/// Role, place, mode and pay preferences used by `rank` (port of `src/lib/jobs/types.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub direction: Direction,
    /// 1 to [`Preferences::MAX_ROLES`] (10) desired titles.
    pub roles: Vec<String>,
    /// Up to [`Preferences::MAX_LOCATIONS`] (10) places.
    pub locations: Vec<String>,
    pub work_modes: Vec<WorkMode>,
    pub relocate: bool,
    /// Annual, in `currency`.
    pub salary_min: Option<u64>,
    pub currency: Currency,
    pub authorized_in: Vec<String>,
    pub needs_sponsorship: bool,
    /// Round 4: the levels the user wants (`Entry`, `Mid`...). Empty (the default) means
    /// "infer them from my experience" (the bank's jobs).
    pub levels: Vec<Seniority>,
}

impl Preferences {
    /// The most desired titles (round 4; was 3).
    pub const MAX_ROLES: usize = 10;
    /// The most places (round 4; was 3).
    pub const MAX_LOCATIONS: usize = 10;
}

/// Compensation as posted, plus the numbers when they could be read.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Comp {
    /// Display form, e.g. `$150K – $185K`.
    pub display: String,
    pub low: Option<u64>,
    pub high: Option<u64>,
    pub currency: Option<Currency>,
}

/// One posting from a board or a pasted link.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Posting {
    pub key: PostingKey,
    pub company: String,
    pub role: String,
    pub location: String,
    pub work_mode: Option<WorkMode>,
    pub posted: Option<Timestamp>,
    pub comp: Option<Comp>,
    /// The posting page.
    pub url: String,
    /// The application form, when different from `url`.
    pub apply_url: String,
    /// Plain text (HTML already converted). May be empty in list results.
    pub description: String,
    pub questions: Vec<FormQuestion>,
    /// `true` when `questions` came from the portal (so an empty list means "no questions").
    #[serde(default)]
    pub questions_known: bool,
    pub fetched_at: Timestamp,

    // Round 3 (every field defaults, so stored rows and old frames still parse).
    /// When the board says the posting last changed.
    #[serde(default)]
    pub updated: Option<Timestamp>,
    /// The board's department, as written (`Engineering`).
    #[serde(default)]
    pub department: String,
    /// The board's team, as written (`Platform`).
    #[serde(default)]
    pub team: String,
    /// The board's employment type, as written (`Full-time`, `FullTime`, `Contract`).
    #[serde(default)]
    pub employment_raw: String,
    /// The board's country field, as written (`US`, `United States`).
    #[serde(default)]
    pub country_raw: String,
    /// The employer's requisition number when the board shows one (`R-10422`).
    #[serde(default)]
    pub requisition_id: String,
    /// The posting's language when the board says (`en`); empty when unknown.
    #[serde(default)]
    pub language: String,
    /// Every office the board lists for it, `location` first.
    #[serde(default)]
    pub offices: Vec<String>,
    /// Pay ranges by location or level when the board gives more than one (`comp` is the first).
    #[serde(default)]
    pub comp_tiers: Vec<Comp>,
}

/// A public board the feed reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardRef {
    pub portal: Portal,
    /// Board token / site slug.
    pub board: String,
    /// Display name of the employer.
    pub company: String,
    /// The employer's own registrable domain (`fernway.example`), for its icon. Set by the user
    /// on the host PC, by the starter list, or found by the host; never by a paired device.
    #[serde(default)]
    pub domain: Option<String>,
}

/// One of the user's skills found in a posting, spelled as the posting spells it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkillHit {
    pub skill_id: String,
    pub spelled: String,
}

/// The overlap between the user's confirmed skills and a posting. Drives ranking reasons
/// and tailoring.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkillOverlap {
    pub have: Vec<SkillHit>,
    /// Posting keywords from the must-have sections no confirmed skill covers.
    pub missing_must: Vec<String>,
    /// Posting keywords from nice-to-have sections no confirmed skill covers.
    pub missing_nice: Vec<String>,
}

/// A posting after hard rules and scoring (port of `rank.ts` `curate`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RankedPosting {
    pub posting: Posting,
    /// 1 to 4, shown as fit bars.
    pub fit: u8,
    /// Raw score behind `fit` (0 to 100).
    pub score: f64,
    /// At most 3 short phrases, e.g. `Title match`, `Remote`, `Rust`.
    pub reasons: Vec<String>,
    pub overlap: SkillOverlap,
    pub flags: Vec<PostingFlag>,
    pub age_days: Option<u32>,
}

/// The parsed posting the tailor works from (`targets/<company>-<role>.md`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Target {
    /// `<company>-<role>` slug.
    pub id: String,
    pub created: Timestamp,
    /// The posting this target was parsed from, when known.
    pub posting: Option<PostingKey>,
    pub company: String,
    pub role: String,
    /// Posting URL or `pasted`.
    pub source: String,
    pub portal: Portal,
    pub location: String,
    pub work_mode: Option<WorkMode>,
    pub posted: Option<Timestamp>,
    pub comp: String,
    pub tech: Vec<String>,
    pub tools: Vec<String>,
    pub domains: Vec<String>,
    pub summary: String,
    pub must_haves: Vec<String>,
    pub keywords: Vec<String>,
    pub nice_to_haves: Vec<String>,
    /// Essay prompts found in the posting text.
    pub questions: Vec<String>,
    /// Real form fields when the portal exposes them.
    pub form_questions: Vec<FormQuestion>,
    /// Renamed from `blockers`.
    pub flags: Vec<PostingFlag>,
    pub raw: String,
    pub tailoring_notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum JobType {
    Fullstack,
    Frontend,
    Backend,
    DataScience,
    MlAi,
    Devtools,
    Mobile,
    #[default]
    Other,
}
