//! Round 5 (`nostavio-round5-build.md` §2.1, `nostavio-import-simplify.md` §2 and §4): what an
//! importer returns ([`ImportBatch`]), a project's fact card ([`FactCard`]), the one review list
//! the window shows ([`ImportReview`]), and the past applications kept for the applied-before
//! check ([`PastApplication`], [`AppliedBefore`]).
//!
//! Every reader (`nv-import`) is plain code and returns an [`ImportBatch`]; nothing in a batch is
//! used until the user confirms its row in the review. Readers never guess: whatever they could
//! not place goes to [`ImportBatch::not_imported`] or [`ReaderReport::unplaced`].
//!
//! Every field has a serde default, so a batch or a review from an older build still loads.

use serde::{Deserialize, Serialize};

use super::{AnswerKind, BulletOrigin, NoteKind, Outcome, SkillCategory, Timestamp};

/// A recognised layout of a notes folder (`import-simplify` §2.6, §7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum NotesLayout {
    /// The `resume-tailor` plugin's workspace: `identity.md`, `bank.md`, `projects/`,
    /// `applications.md` or `.csv`, `voice.md`.
    ResumeTailor,
}

/// Where a batch was read from. File names only, never a full path (a notes folder is the one
/// path shown, because the user picked it).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ImportSource {
    /// A résumé (PDF or DOCX).
    Resume { file: String },
    /// The zip LinkedIn gives from "Get a copy of your data".
    #[serde(rename = "linkedin")]
    LinkedIn { file: String },
    /// Project folders found on this PC (`import.find_projects`, by [`super::ScanRules`]).
    Projects,
    /// A GitHub user's repositories (`import.github`).
    #[serde(rename = "github")]
    GitHub { user: String },
    /// A tracker export (CSV or XLSX).
    Applications { file: String },
    /// A folder of notes; `layout` is the layout recognised (`None`: none was).
    NotesFolder {
        path: String,
        #[serde(default)]
        layout: Option<NotesLayout>,
    },
}

impl Default for ImportSource {
    fn default() -> Self {
        ImportSource::Resume {
            file: String::new(),
        }
    }
}

/// One identity or profile fact a reader found (`email`, `phone`, `linkedin`...).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FoundFact {
    /// The camelCase field of `Identity` it fills (`email`, `phone`, `website`, `linkedin`,
    /// `github`, `location`, `name`), or `profile.<field>` for an `ApplicationProfile` field.
    pub field: String,
    pub value: String,
    /// Where it was read, in words (`résumé, contact block`, `identity.md`, `Profile.csv`).
    pub from: String,
}

/// What a found entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    #[default]
    Job,
    Project,
    Education,
}

/// A bullet as read, with where it came from (a résumé bullet carries `Resume { file }`; a
/// notes-folder bullet `User`; a drafted one never appears in a batch).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FoundBullet {
    pub text: String,
    pub origin: BulletOrigin,
    /// Round 5 correction: raw material, not a résumé bullet (a notes folder's working notes,
    /// read from an `Accomplishments` or other free section). The review lists these apart,
    /// under their entry (`FROM YOUR NOTES · NOT RESUME-READY`), unticked; applied, they land
    /// unconfirmed (never used in a résumé) unless the user ticks them.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub proposed: bool,
    /// Round 5 correction: the bullet's themes as its source names them (a notes folder's
    /// `bank.md`); empty otherwise.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub themes: Vec<String>,
}

/// A job, project or education entry as read.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FoundEntry {
    pub kind: EntryKind,
    /// Employer, project or school.
    pub name: String,
    /// Title or degree (a job, education); empty for a project.
    pub role: String,
    /// One line (a project's README line, a job's description when there are no bullets).
    pub summary: String,
    /// Display form, as written (`Jun 2024 – Present`).
    pub dates: String,
    pub location: String,
    pub link: String,
    pub bullets: Vec<FoundBullet>,
    /// Skill names seen in this entry.
    pub skills: Vec<String>,
    /// A project's fact card (projects on this PC, GitHub); `None` otherwise.
    pub facts: Option<FactCard>,
    /// The reader's own confidence in this entry, 0 to 100.
    pub confidence: u8,
}

/// A skill as read, with where it was seen (`résumé`, `4 projects`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FoundSkill {
    pub name: String,
    /// The reader's guess (`None`: the lexicon's, else `Tools/Platforms`, when applied).
    pub category: Option<SkillCategory>,
    /// Each place it was seen, in words (`résumé`, `tidewatch`, `Skills.csv`).
    pub seen_in: Vec<String>,
    /// Round 5 correction: a name the vocabulary does not know (a project note's `tech:` item):
    /// offered unticked, kept proposed unless the user ticks it; the import never confirms it.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub proposed: bool,
}

/// One past application as read from a tracker or a notes folder.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FoundApplication {
    pub company: String,
    pub role: String,
    /// The day applied, `YYYY-MM-DD`, when it could be read.
    pub date: Option<String>,
    /// The status column as written (`Phone screen`, `Ghosted`).
    pub status: String,
    /// The status read as an outcome, when a rule maps it (`Rejected`); `None` otherwise.
    pub outcome: Option<Outcome>,
    pub link: String,
    pub notes: String,
}

/// A standing form answer (from a notes folder's identity file).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FoundAnswer {
    pub question: String,
    pub answer: String,
    pub kind: AnswerKind,
    pub from: String,
    /// Round 5 correction: a pay range the answer's commentary names beside the figure
    /// (`$100,000 to $120,000`), as written; empty otherwise.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub range: String,
}

/// Something a reader saw and did not import, and why. Never guessed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Skipped {
    /// What it was (`notes/ideas.md`, `Certifications.csv`, `a line under AWARDS`).
    pub what: String,
    /// Why, in words (`not a layout we read`, `no date range`).
    pub why: String,
}

/// The reader's account of itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ReaderReport {
    /// Which reader (`resume`, `linkedin`, `applications`, `notes`, `projects`, `github`).
    pub reader: String,
    /// Its own score of the result, 0 to 100 (sections found, dates on every entry, bullets
    /// attached, nothing left over). A low score offers `Read it with Claude Code`.
    pub score: u8,
    /// Lines it could not place, as read.
    pub unplaced: Vec<String>,
    /// The score is under [`ReaderReport::POOR_BELOW`]: a résumé read this poorly offers `Read
    /// it with Claude Code`. Set by the host on every `import.read` ([`ReaderReport::marked`]);
    /// the window reads this flag, never the number.
    pub poor: bool,
}

impl ReaderReport {
    /// A reader's own score under this is a poor read (the one threshold, host and window).
    pub const POOR_BELOW: u8 = 60;

    /// Whether `score` is a poor read.
    pub fn is_poor(&self) -> bool {
        self.score < Self::POOR_BELOW
    }

    /// The report with [`ReaderReport::poor`] set from its score.
    pub fn marked(mut self) -> Self {
        self.poor = self.is_poor();
        self
    }
}

/// A tracker file's columns and the reader's guess for each (`import-simplify` §2.5). The
/// window shows them with drop-downs; `import.read` takes the corrected map back.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ColumnMap {
    /// Each is a header as the file spells it; `None`: no column.
    pub company: Option<String>,
    pub role: Option<String>,
    pub date: Option<String>,
    pub status: Option<String>,
    pub link: Option<String>,
    pub notes: Option<String>,
    /// Round 5 area A addition: the place column (read into `FoundApplication::notes`).
    pub location: Option<String>,
    /// Round 5 area A addition: the pay column (read into `FoundApplication::notes`).
    pub compensation: Option<String>,
    /// Round 5 area A addition: the order of `03/04/2026`-style dates when the file cannot
    /// tell (`Some(true)`: day first). `None`: told by the file, or left unread and reported.
    pub day_first: Option<bool>,
}

/// The columns a tracker file has, and the map the reader used.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ColumnGuess {
    /// Every header, in file order.
    pub headers: Vec<String>,
    pub map: ColumnMap,
    /// Round 5 area A addition: how sure the reader is of each column of `map`, 0 to 100
    /// (100: the caller's own map; 0: no column).
    pub confidence: ColumnConfidence,
}

/// The reader's confidence in each guessed column, 0 to 100 (round 5 area A addition).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ColumnConfidence {
    pub company: u8,
    pub role: u8,
    pub date: u8,
    pub status: u8,
    pub link: u8,
    pub notes: u8,
    pub location: u8,
    pub compensation: u8,
}

/// Everything one reader found in one source.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ImportBatch {
    pub source: ImportSource,
    pub identity: Vec<FoundFact>,
    pub entries: Vec<FoundEntry>,
    pub skills: Vec<FoundSkill>,
    pub applications: Vec<FoundApplication>,
    pub answers: Vec<FoundAnswer>,
    /// Cover-letter points (a notes folder's bank).
    pub cover_points: Vec<String>,
    /// Voice rules (a notes folder's `voice.md`), as written.
    pub voice: Option<String>,
    pub not_imported: Vec<Skipped>,
    pub reader: ReaderReport,
    /// Applications only: the file's columns and the reader's guess (round 5 addition, so the
    /// window can show the column match).
    pub columns: Option<ColumnGuess>,
    /// Round 5 correction: tracker rows that were drafts, never sent (`status: drafted`), so
    /// not applications: skipped and counted here (`n DRAFTS NOT IMPORTED`).
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub drafts_skipped: u32,
}

/// A project's facts, read with plain code (`import-simplify` §2.2).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FactCard {
    /// Languages by file count, most first (generated and vendored files excluded).
    pub languages: Vec<LanguageShare>,
    /// Frameworks, databases and tools, from manifests and marker files through the table.
    pub stack: Vec<String>,
    pub files: u32,
    pub lines: u32,
    pub first_change: Option<Timestamp>,
    pub last_change: Option<Timestamp>,
    /// With git: the commit count.
    pub commits: Option<u32>,
    /// With git: the share of commits by this PC's git identity, 0 to 100.
    pub your_share: Option<u8>,
    pub readme_title: Option<String>,
    /// The README's first paragraph, one line.
    pub readme_line: Option<String>,
    /// Manifest file names found (`package.json`, `Cargo.toml`).
    pub manifests: Vec<String>,
    /// The git remote, when there is one.
    pub remote: Option<String>,
    /// The project folder on the host (`None` for GitHub). Round 5 addition: the note's source
    /// and `Draft bullets` need it.
    pub folder: Option<String>,
}

/// One language of a project and how many of its files are in it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct LanguageShare {
    pub language: String,
    pub files: u32,
}

/// The review list's groups (`import-simplify` §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReviewGroup {
    /// Contact, form answers, voice.
    #[default]
    You,
    /// Jobs, projects, education, cover points.
    Work,
    Skills,
    Applications,
}

/// How a found row compares with what the bank holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReviewState {
    /// Not in the bank.
    #[default]
    New,
    /// Already held, nothing to add.
    Same,
    /// Held, and the row brings new bullets or facts.
    Adds,
    /// Two different values for one fact; both are shown and the user picks.
    Conflict,
}

impl ReviewState {
    /// Whether a row in this state starts ticked: `New` and `Adds` yes; `Same` (nothing to do)
    /// and `Conflict` (the user must choose) no.
    pub fn selected_by_default(self) -> bool {
        matches!(self, ReviewState::New | ReviewState::Adds)
    }
}

/// What a review row carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(clippy::large_enum_variant)] // one row; boxing would only complicate matching
pub enum ReviewItem {
    Fact { fact: FoundFact },
    Entry { entry: FoundEntry },
    Skill { skill: FoundSkill },
    Application { application: FoundApplication },
    Answer { answer: FoundAnswer },
    CoverPoint { text: String },
    Voice { text: String },
}

impl ReviewItem {
    /// The group the row is listed under.
    pub fn group(&self) -> ReviewGroup {
        match self {
            ReviewItem::Fact { .. } | ReviewItem::Answer { .. } | ReviewItem::Voice { .. } => {
                ReviewGroup::You
            }
            ReviewItem::Entry { .. } | ReviewItem::CoverPoint { .. } => ReviewGroup::Work,
            ReviewItem::Skill { .. } => ReviewGroup::Skills,
            ReviewItem::Application { .. } => ReviewGroup::Applications,
        }
    }
}

impl Default for ReviewItem {
    fn default() -> Self {
        ReviewItem::Fact {
            fact: FoundFact::default(),
        }
    }
}

/// One field that differs between the bank and a found row.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewConflict {
    /// `dates`, `role`, `email`...
    pub field: String,
    /// What the bank holds.
    pub held: String,
    /// What was found.
    pub found: String,
    /// The user's choice: `true` takes the found value when the row is applied.
    pub take_found: bool,
}

/// One row of the review list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewRow {
    /// Stable within its review (`row-12`).
    pub id: String,
    pub group: ReviewGroup,
    pub state: ReviewState,
    /// Applied when ticked; starts as [`ReviewState::selected_by_default`].
    pub selected: bool,
    pub item: ReviewItem,
    /// The bank's id this row matches (a note, a skill, a library answer); `None` when `New`.
    pub held_id: Option<String>,
    /// `Adds`: what is new, in words (`+2 BULLETS`, the bullet texts, `link`).
    pub adds: Vec<String>,
    /// `Conflict`: every field that differs.
    pub conflicts: Vec<ReviewConflict>,
    /// Every source the row was found in (`junomarsh_resume.pdf`, `LinkedIn`).
    pub sources: Vec<String>,
    /// The same sources, structured, in the same order (`sources[i]` is `found_in[i]`'s name):
    /// what the window words them by and what applying records, never matched by label.
    pub found_in: Vec<ImportSource>,
    /// A self-identification answer (gender, ethnicity, veteran status, disability, date of
    /// birth): never ticked by default, written to its profile field only when ticked
    /// (`SENSITIVE · TICK TO IMPORT`), and never ticked by a group's `Confirm all`.
    pub sensitive: bool,
    /// Round 5 correction: found but not ready, never ticked by default nor by `Confirm all`.
    /// An entry row: the entry's working notes from a notes folder (`FROM YOUR NOTES · NOT
    /// RESUME-READY`, shown under the row named by `under`). A skill row: a name the vocabulary
    /// does not know. Applied unticked, it is kept proposed (unconfirmed bullets on the entry,
    /// an unconfirmed skill); ticked, the user has confirmed it.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub proposed: bool,
    /// Round 5 correction: the id of the row this one is listed under (a proposed entry row's
    /// entry row), `None` otherwise.
    #[cfg_attr(feature = "ts", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
}

/// One applied job or project row and the note it landed in (`import.apply`'s result).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AppliedNote {
    /// The review row (`row-12`).
    pub row_id: String,
    /// The bank's note.
    pub note_id: String,
    pub kind: NoteKind,
    /// The note is new (this apply made it), not a held one it merged into.
    pub added: bool,
}

/// One review session: one or more batches merged against the bank.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ImportReview {
    /// In group order (`YOU`, `WORK`, `SKILLS`, `APPLICATIONS`), then as found.
    pub rows: Vec<ReviewRow>,
    /// Every batch's `not_imported`, with the source named in `what`.
    pub not_imported: Vec<Skipped>,
    /// Every batch's reader report, in batch order.
    pub readers: Vec<ReaderReport>,
    /// Every batch's source, in batch order (applied rows record where they came from).
    pub sources: Vec<ImportSource>,
    /// Round 5 correction: every batch's [`ImportBatch::drafts_skipped`], summed (`n DRAFTS
    /// NOT IMPORTED`).
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub drafts_skipped: u32,
}

/// A past application kept for the applied-before check (`history` table, round 5 §2.3): an
/// imported tracker row ("applied elsewhere").
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct PastApplication {
    pub id: String,
    pub company: String,
    pub role: String,
    /// The day applied, `YYYY-MM-DD`, when known.
    pub date: Option<String>,
    pub outcome: Option<Outcome>,
    /// The status as the file wrote it.
    pub status: String,
    pub link: String,
    pub notes: String,
    /// The file it came from (name only).
    pub source_file: String,
    /// When it was imported.
    pub added: Timestamp,
}

/// A job's "applied before" mark (`jobs.search` rows and `jobs.get`): a history row or a tracked
/// application has the same company (merge-normalised) and a similar title: token Jaccard ≥
/// [`AppliedBefore::APPLIED_JACCARD`] over the titles' words without stop words (two-letter
/// words such as `AI`, `ML`, `QA`, `UX` kept), or one title's words all inside the other's
/// (round 5 correction). The mark carries the earlier title (`APPLIED BEFORE AS <role>`) so the
/// user judges.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AppliedBefore {
    /// The day, `YYYY-MM-DD`, when known.
    pub date: Option<String>,
    /// The title applied to then.
    pub role: String,
}

impl AppliedBefore {
    /// The least token Jaccard similarity of two titles that counts as the same role when two
    /// imported rows are folded into one application (never merges two different roles).
    pub const TITLE_JACCARD: f64 = 0.8;
    /// The least token Jaccard similarity (stop words out, two-letter words kept) for the
    /// applied-before mark, which only asks (round 5 correction).
    pub const APPLIED_JACCARD: f64 = 0.6;
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use serde_json::json;

    #[test]
    fn rows_start_ticked_by_their_state() {
        assert!(ReviewState::New.selected_by_default());
        assert!(ReviewState::Adds.selected_by_default());
        assert!(!ReviewState::Same.selected_by_default());
        assert!(!ReviewState::Conflict.selected_by_default());
    }

    #[test]
    fn items_fall_in_the_four_groups() {
        let entry = ReviewItem::Entry {
            entry: FoundEntry::default(),
        };
        assert_eq!(entry.group(), ReviewGroup::Work);
        assert_eq!(ReviewItem::default().group(), ReviewGroup::You);
        assert_eq!(
            ReviewItem::Skill {
                skill: FoundSkill::default()
            }
            .group(),
            ReviewGroup::Skills
        );
        assert_eq!(
            ReviewItem::Application {
                application: FoundApplication::default()
            }
            .group(),
            ReviewGroup::Applications
        );
    }

    #[test]
    fn sources_on_the_wire() {
        let v = serde_json::to_value(ImportSource::LinkedIn {
            file: "export.zip".into(),
        })
        .unwrap();
        assert_eq!(v, json!({ "kind": "linkedin", "file": "export.zip" }));
        let g = serde_json::to_value(ImportSource::GitHub {
            user: "juno-marsh".into(),
        })
        .unwrap();
        assert_eq!(g, json!({ "kind": "github", "user": "juno-marsh" }));
        assert_eq!(
            serde_json::to_value(ImportSource::Projects).unwrap(),
            json!({ "kind": "projects" })
        );
        // A notes folder without a layout reads as none recognised.
        let n: ImportSource =
            serde_json::from_value(json!({ "kind": "notesFolder", "path": "D:\\notes" })).unwrap();
        assert_eq!(
            n,
            ImportSource::NotesFolder {
                path: "D:\\notes".into(),
                layout: None
            }
        );
    }

    #[test]
    fn a_sparse_batch_and_review_load_with_defaults() {
        let b: ImportBatch =
            serde_json::from_value(json!({ "source": { "kind": "resume", "file": "a.pdf" } }))
                .unwrap();
        assert!(b.entries.is_empty() && b.columns.is_none());
        assert_eq!(b.reader.score, 0);
        let r: ImportReview =
            serde_json::from_value(json!({ "rows": [{ "id": "row-1" }] })).unwrap();
        assert_eq!(r.rows[0].state, ReviewState::New);
        assert!(!r.rows[0].selected, "absent is not ticked");
        let card: FactCard = serde_json::from_value(json!({ "files": 12 })).unwrap();
        assert_eq!(card.files, 12);
        assert!(card.folder.is_none());
    }

    #[test]
    fn history_rows_round_trip() {
        let p = PastApplication {
            id: "hist-1".into(),
            company: "Brindle Labs".into(),
            role: "Platform Engineer".into(),
            date: Some("2026-03-14".into()),
            outcome: Some(Outcome::Rejected),
            status: "Rejected after screen".into(),
            source_file: "tracker.csv".into(),
            ..PastApplication::default()
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["sourceFile"], "tracker.csv");
        assert_eq!(serde_json::from_value::<PastApplication>(v).unwrap(), p);
    }
}
