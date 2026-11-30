//! The bank: themes, proven bullets, cover-letter points, skills, the answer library,
//! connected repositories, and the read view the engine works from.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::{ApplicationProfile, Identity, ProjectNote, Timestamp, Voice};

/// A matching theme (`bank.md`): trigger words in a posting point at the projects that prove it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    pub id: String,
    pub triggers: Vec<String>,
    /// One line on which proof point to lead with.
    pub anchor: String,
    /// Note ids.
    pub projects: Vec<String>,
}

/// A proven bullet, reusable verbatim (only its bold is re-aimed).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BankBullet {
    pub id: String,
    /// Note id the bullet traces to.
    pub project: String,
    pub themes: Vec<String>,
    pub text: String,
    /// Draft or version id that produced it, or `import`.
    pub source: String,
    pub template: String,
    /// Keywords this bullet is known to support (grows by `harvest`).
    #[serde(default)]
    pub keywords: Vec<String>,
}

/// A cover-letter paragraph keyed by theme.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CoverPoint {
    pub id: String,
    pub themes: Vec<String>,
    pub skeleton: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Bank {
    pub themes: Vec<Theme>,
    pub bullets: Vec<BankBullet>,
    pub cover: Vec<CoverPoint>,
    /// theme id -> skills category label -> items (as in `bank.md`).
    pub skills: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

/// The résumé's skills-section groups (Jake's template order).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum SkillCategory {
    #[serde(rename = "Languages")]
    Languages,
    #[serde(rename = "Frameworks/Libraries")]
    FrameworksLibraries,
    #[serde(rename = "Database")]
    Database,
    #[default]
    #[serde(rename = "Tools/Platforms")]
    ToolsPlatforms,
}

impl SkillCategory {
    pub const ALL: [SkillCategory; 4] = [
        SkillCategory::Languages,
        SkillCategory::FrameworksLibraries,
        SkillCategory::Database,
        SkillCategory::ToolsPlatforms,
    ];

    /// The label printed on the résumé, e.g. `Frameworks/Libraries`.
    pub fn label(self) -> &'static str {
        match self {
            SkillCategory::Languages => "Languages",
            SkillCategory::FrameworksLibraries => "Frameworks/Libraries",
            SkillCategory::Database => "Database",
            SkillCategory::ToolsPlatforms => "Tools/Platforms",
        }
    }

    /// Inverse of `label` (exact match).
    pub fn from_label(label: &str) -> Option<SkillCategory> {
        SkillCategory::ALL.into_iter().find(|c| c.label() == label)
    }
}

impl fmt::Display for SkillCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Why Nostavio believes the user has a skill.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SkillSource {
    /// Extracted from the imported résumé and confirmed.
    Resume,
    /// Added by the user in settings.
    User,
    /// Proposed by a repository scan of that note's repository.
    Repo { note_id: String },
}

/// One of the user's skills. Only `confirmed` skills are ever used by the engine.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    /// Slug of the canonical name, e.g. `postgresql`.
    pub id: String,
    /// Canonical spelling, e.g. `PostgreSQL`.
    pub name: String,
    /// Accepted spellings counted as the same skill, e.g. `Postgres`.
    pub aliases: Vec<String>,
    pub category: SkillCategory,
    pub sources: Vec<SkillSource>,
    /// A repository-proposed skill is `false` until the user confirms it.
    pub confirmed: bool,
}

/// Spellings counted as one skill. Keys and values are lower case.
/// `text::AliasTable::builtin()` carries the `jd-match.mjs` variant table; `with_skills`
/// adds each confirmed skill's aliases.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AliasTable {
    /// keyword (lower case) -> other spellings (lower case).
    pub variants: BTreeMap<String, Vec<String>>,
}

/// Where a library answer applies.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum AnswerScope {
    #[default]
    Global,
    /// ISO country name or code as the user wrote it.
    Country(String),
    /// Employer name as the posting spells it.
    Employer(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AnswerKind {
    /// A short fact (start date, notice period).
    #[default]
    Fact,
    /// Prose written once, approved, reused.
    Narrative,
}

/// A saved screening answer, matched by normalized question wording.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LibraryAnswer {
    pub id: String,
    /// `answers::normalize_question(question)`.
    pub question_norm: String,
    pub question: String,
    pub answer: String,
    pub scope: AnswerScope,
    pub kind: AnswerKind,
    pub confirmed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RepoKind {
    #[default]
    Local,
    Github,
}

/// A connected repository and the note it feeds.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RepoSource {
    pub id: String,
    /// Local path or clone URL.
    pub source: String,
    pub kind: RepoKind,
    /// The project note this repository feeds. Round 4: it may be a note the résumé import
    /// made (a project can have a résumé origin and a repository source at once); the
    /// repository's bullets land in it as proposed (`NoteBullet::confirmed == false`).
    pub note_id: String,
    pub added: Timestamp,
    pub last_synced: Option<Timestamp>,
    /// Commit the note was built from; a sync is skipped when HEAD is unchanged.
    pub head: String,
}

/// One résumé import (shown on the first-run card, the résumé card and in Sources). Round 4:
/// the bank keeps every import (`WorkspaceView::resume_imports`), newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeImport {
    /// File name only, never the full path.
    pub file_name: String,
    pub imported_at: Timestamp,
    /// Round 4: notes (jobs and projects) this import added to the bank. 0 when not known
    /// (an import recorded before round 4 counts the notes it left).
    #[serde(default)]
    pub notes_added: u32,
    /// Round 4: bullets this import added (to new or existing notes). 0 when not known.
    #[serde(default)]
    pub bullets_added: u32,
}

/// Everything the engine reads about the user, assembled by the store. Owned, cloneable.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceView {
    pub identity: Identity,
    pub profile: ApplicationProfile,
    pub voice: Voice,
    pub notes: Vec<ProjectNote>,
    pub bank: Bank,
    pub skills: Vec<Skill>,
    pub library: Vec<LibraryAnswer>,
    /// Round 4: every résumé import, newest first; empty before the first one. Replaces the
    /// single `resumeImport` (an old value carrying only that reads as an empty list).
    #[serde(default)]
    pub resume_imports: Vec<ResumeImport>,
}

impl WorkspaceView {
    /// Confirmed skills only: the only ones the engine may use.
    pub fn confirmed_skills(&self) -> impl Iterator<Item = &Skill> {
        self.skills.iter().filter(|s| s.confirmed)
    }

    pub fn note(&self, id: &str) -> Option<&ProjectNote> {
        self.notes.iter().find(|n| n.id == id)
    }

    /// The newest résumé import, `None` before the first one.
    pub fn last_resume_import(&self) -> Option<&ResumeImport> {
        self.resume_imports.first()
    }
}
