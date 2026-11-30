//! Résumé documents, versions, and the tailoring ladder's inputs and outputs.

use serde::{Deserialize, Serialize};

use super::{AliasTable, Education, Settings, Target, Timestamp, WorkspaceView};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeBullet {
    /// Source bullet id: a `NoteBullet` id, a `BankBullet` id, or a `GapBullet` id.
    pub id: String,
    /// `**bold**` markers allowed.
    pub text: String,
    pub note_id: String,
    pub bank_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeEntry {
    pub note_id: String,
    /// Company or project name.
    pub heading: String,
    /// Role title.
    pub sub: String,
    pub dates: String,
    pub location: String,
    pub link: String,
    pub bullets: Vec<ResumeBullet>,
}

/// `Education & { coursework }` from `types.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeEducation {
    pub school: String,
    pub degree: String,
    pub dates: String,
    pub location: String,
    pub coursework: Vec<String>,
}

impl From<&Education> for ResumeEducation {
    fn from(e: &Education) -> Self {
        ResumeEducation {
            school: e.school.clone(),
            degree: e.degree.clone(),
            dates: e.dates.clone(),
            location: e.location.clone(),
            coursework: Vec::new(),
        }
    }
}

/// One line of the skills section, e.g. `Languages: Rust, Go`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkillLine {
    /// A `SkillCategory` label.
    pub category: String,
    pub items: Vec<String>,
}

/// The résumé as structured content; templates turn it into a page.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeDoc {
    pub name: String,
    /// Phone, email, links.
    pub contact: Vec<String>,
    pub education: Vec<ResumeEducation>,
    pub experience: Vec<ResumeEntry>,
    pub projects: Vec<ResumeEntry>,
    pub skills: Vec<SkillLine>,
}

/// Which of a posting's keywords a text contains. Never presented as a score.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    /// 0 to 100, rounded.
    pub pct: u8,
    pub covered: Vec<String>,
    pub missing: Vec<String>,
}

impl Coverage {
    /// Number of keywords considered (`covered + missing`).
    pub fn total(&self) -> usize {
        self.covered.len() + self.missing.len()
    }

    /// `14 OF 17 KEYWORDS`.
    pub fn label(&self) -> String {
        format!("{} OF {} KEYWORDS", self.covered.len(), self.total())
    }
}

/// Checks on a rendered draft.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DraftChecks {
    /// Extracted text is ASCII plus U+2022, U+2013, U+2014 only.
    pub ats_clean: bool,
    /// Offending code points, e.g. `U+201C`.
    pub strays: Vec<String>,
    /// From a real render; `None` before rendering.
    pub pages: Option<u32>,
    pub fits_one_page: Option<bool>,
    /// `(verify)` bullets held back.
    pub unverified: u32,
    /// Coverage recomputed from the PDF's extracted text; `None` before rendering.
    #[serde(default)]
    pub coverage: Option<Coverage>,
    /// Round 4 correction: how the assembly filled the page (the plan's [`FillReport`]), set by
    /// the host when it renders a new version; `None` for a reused version and for versions
    /// stored before.
    #[serde(default)]
    pub fill: Option<FillReport>,
}

/// How the assembly filled the page (round 4 correction, `TailorPlan::fill`). The window shows
/// `RAN OUT OF CONFIRMED MATERIAL` when [`FillReport::ran_out_of_material`] is set, with the
/// counts of what the bank holds that the rules kept off the page.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FillReport {
    /// Every bullet and entry the rules allow is on the page and the page still has room (its
    /// last line ends above the bottom tenth, or the page test cannot measure): the bank ran out
    /// of confirmed material before the page was full. Never set with `fill_page` off.
    pub ran_out_of_material: bool,
    /// Where the last line ends, in percent of the page's height (0 the top, 100 the bottom
    /// edge), when the page test can measure; `None` when it cannot.
    pub bottom_pct: Option<u8>,
    /// Bullets and entries left off because the next addition of each would not fit.
    pub did_not_fit: u32,
    /// Bullets the user has not confirmed (proposed by an import or a repository).
    pub unconfirmed: u32,
    /// Confirmed bullets still marked `(verify)`.
    pub unverified: u32,
    /// Confirmed bullets naming a skill the user has not confirmed.
    pub names_unconfirmed_skill: u32,
    /// Confirmed bullets past `AssemblyRules::max_bullets_per_entry` in their entry.
    pub over_cap: u32,
    /// Confirmed bullets left off because each is a near-duplicate of a higher-ranked bullet
    /// of the same entry (another wording of the same accomplishment;
    /// `AssemblyRules::variety`).
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub near_duplicates: u32,
}

/// The rung of the cheapest-step ladder that produced a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum TailorStep {
    /// An approved version reused unchanged. No AI.
    #[default]
    Reuse,
    /// A new version assembled from confirmed material by code. No AI.
    Assemble,
    /// Assembled plus at most two small-model bullets for must-have gaps.
    GapFill,
    /// A full rewrite the user asked for.
    Rewrite,
}

impl TailorStep {
    /// `REUSED`, `ASSEMBLED`, `GAPS FILLED`, `REWRITTEN`.
    pub fn label(self) -> &'static str {
        match self {
            TailorStep::Reuse => "REUSED",
            TailorStep::Assemble => "ASSEMBLED",
            TailorStep::GapFill => "GAPS FILLED",
            TailorStep::Rewrite => "REWRITTEN",
        }
    }

    /// Steps 1 and 2 use no AI.
    pub fn used_ai(self) -> bool {
        matches!(self, TailorStep::GapFill | TailorStep::Rewrite)
    }
}

/// An approved (or awaiting approval) résumé. Contains only confirmed material, so it is
/// reusable across postings.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeVersion {
    pub id: String,
    pub created: Timestamp,
    pub template: String,
    pub doc: ResumeDoc,
    /// Ordered `ResumeBullet::id`s, as placed in `doc`.
    pub bullet_ids: Vec<String>,
    /// Keywords this version's text covers (lower-case-insensitive, as the posting spelled them).
    pub covered: Vec<String>,
    pub approved_at: Option<Timestamp>,
    /// A fact it was built on changed (`tailor::mark_stale`).
    pub stale: bool,
    pub pdf_path: Option<String>,
    pub pdf_sha256: Option<String>,
    pub checks: DraftChecks,
    pub step: TailorStep,
}

impl ResumeVersion {
    pub fn is_approved(&self) -> bool {
        self.approved_at.is_some()
    }

    /// Note ids the version's entries are built on.
    pub fn note_ids(&self) -> impl Iterator<Item = &str> {
        self.doc
            .experience
            .iter()
            .chain(self.doc.projects.iter())
            .map(|e| e.note_id.as_str())
    }
}

/// Posting keywords added to the skills section under `AllPostingKeywords`. Per application,
/// never stored on a version, listed at approval.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct KeywordOverlay {
    pub added: Vec<String>,
}

/// A must-have keyword a confirmed skill covers and a note supports, but no bullet says.
/// The host sends it, and nothing else, to the small model.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GapRequest {
    pub keyword: String,
    pub note_id: String,
    /// The few relevant confirmed facts (note summary, tech, bullet texts).
    pub facts: Vec<String>,
    /// Round 5 correction: the page was full when this was asked for, so the gap bullet takes
    /// the place of this lower-ranked bullet (one that names no posting keyword) when it is
    /// placed. `None`: the page had room. Never sent to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub replaces: Option<String>,
}

/// A bullet written for a `GapRequest` and approved by the user. `id` is assigned by the host.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GapBullet {
    pub id: String,
    pub keyword: String,
    pub note_id: String,
    pub text: String,
}

/// What `plan_tailor` decided. Never calls AI; `gap_requests` say what the host should ask for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TailorPlan {
    pub step: TailorStep,
    /// The reused version (`Reuse`), else `None` until the host stores the new version.
    pub version_id: Option<String>,
    pub doc: ResumeDoc,
    pub coverage: Coverage,
    /// Keywords no confirmed skill covers.
    pub gaps: Vec<String>,
    /// At most 2, only when `gap_fill = MustHavesOnly`.
    pub gap_requests: Vec<GapRequest>,
    pub overlay: KeywordOverlay,
    /// Strong material that did not fit.
    pub left_off: Vec<String>,
    /// Round 4 correction: how the page filled (default for a reused version).
    #[serde(default)]
    pub fill: FillReport,
    /// Round 5 correction: why gap bullets were or were not asked for, in one or two sentences
    /// (the application's log says it). `None` for a reused version. Boxed so the plan (and
    /// the run's effects that carry it) stays small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub gap_note: Option<Box<String>>,
}

/// Everything `plan_tailor` reads. Borrowed; build it on the stack.
#[derive(Debug, Clone, Copy)]
pub struct TailorInput<'a> {
    pub ws: &'a WorkspaceView,
    pub target: &'a Target,
    /// All stored versions; the ladder filters approved, non-stale, active-template ones.
    pub versions: &'a [ResumeVersion],
    /// `skill_matching`, `gap_fill`, `reuse_slack`, `template`.
    pub settings: &'a Settings,
    pub aliases: &'a AliasTable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Confidence {
    #[default]
    Ok,
    Low,
    NeedsYou,
}

/// Where a form value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RowSource {
    Identity,
    Profile,
    /// The résumé or letter file.
    Draft,
    /// The answer library.
    Library,
    /// The user answered it for this application (a `Question` or `Consent` need).
    User,
    #[default]
    None,
    /// Round 7: chosen by Automatic mode's own rules (a willingness topic, the form's decline
    /// option on self-identification, a preference for a wording the rules did not know, a
    /// close saved answer to a willingness question); `Answer::rule` names the rule. Listed
    /// under `ANSWERED FOR YOU` in the submit review.
    AnsweredForYou,
}

/// The form section a field belongs to, in screen order.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FillSection {
    Documents,
    Contact,
    Education,
    WorkHistory,
    Eligibility,
    Logistics,
    #[default]
    Questions,
    VoluntarySelfId,
    Consents,
}

/// One answer in an application's form, as filled or to be filled.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub question: String,
    pub answer: String,
    pub words: u32,
    pub confidence: Confidence,
    pub submitted: bool,
    /// The form field it went into (`FormQuestion::id` or a browser field ref).
    #[serde(default)]
    pub field_ref: Option<String>,
    /// The library answer it came from.
    #[serde(default)]
    pub library_id: Option<String>,
    /// Where the value came from (`FillRow::source`, or `User` for an answered need).
    #[serde(default)]
    pub source: RowSource,
    /// The form section (`FillRow::section`).
    #[serde(default)]
    pub section: FillSection,
    /// Round 7: the rule that chose it (`source = AnsweredForYou`): `willingness.<topic>`,
    /// `selfId.decline`, `preference.<topic>`, `similar`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub rule: Option<String>,
    /// Round 7: that rule in plain words (`Willingness (On-call rotation): the favourable
    /// answer.`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub rule_note: Option<String>,
    /// Round 7: the field's options, on an answer chosen for the user (so the submit review can
    /// offer the others); empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub options: Vec<String>,
}
