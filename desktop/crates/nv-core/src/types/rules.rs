//! Round 5 (`nostavio-round5-build.md` §2.2, `nostavio-import-simplify.md` §6): the import's rules
//! as data the user sees and changes (Settings, `RULES`).
//!
//! The built-in tables are the defaults ([`EffectiveRules`], assembled by the host from
//! `nv_core::lexicon` and `nv-import`'s tables). The stored [`RuleSet`] holds only the user's
//! differences: per table, entries added and built-in entries removed. `rules.export` /
//! `rules.import` move a whole [`RuleSet`] as one JSON file. (`MatchRules` and `AssemblyRules`
//! from round 4 stay in `Settings` and are shown on the same page.)

use serde::{Deserialize, Serialize};

use super::Seniority;

/// A table's differences from the built-in one: entries the user added, and built-in entries
/// the user removed. Empty: the built-in table as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct TableEdits<T> {
    pub add: Vec<T>,
    pub remove: Vec<T>,
}

impl<T> Default for TableEdits<T> {
    fn default() -> Self {
        TableEdits {
            add: Vec::new(),
            remove: Vec::new(),
        }
    }
}

impl<T> TableEdits<T> {
    /// No differences.
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }
}

/// Another spelling counted as a skill (`Postgres` → `PostgreSQL`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AliasRule {
    pub alias: String,
    pub skill: String,
}

/// A package ecosystem the dependency table knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Ecosystem {
    Npm,
    #[serde(rename = "pypi")]
    PyPi,
    Crates,
    Go,
    /// Maven and Gradle coordinates (`group:artifact`).
    Maven,
    #[serde(rename = "nuget")]
    NuGet,
    #[serde(rename = "rubygems")]
    RubyGems,
    Pub,
    Composer,
    /// Elixir's packages (`mix.exs`). Round 5, area B (additive: older rule sets load unchanged).
    Hex,
}

/// A dependency that means a skill (`npm`, `next` → Next.js). `pattern` is the package name,
/// or a prefix ending in `*` (`@aws-sdk/*`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DependencySkill {
    pub ecosystem: Ecosystem,
    pub pattern: String,
    pub skill: String,
}

/// A file or folder whose presence means a skill (`Dockerfile` → Docker, `.github/workflows/`
/// → GitHub Actions, `*.tf` → Terraform, `*.ipynb` → Jupyter). A trailing `/` names a folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct MarkerSkill {
    pub marker: String,
    pub skill: String,
}

/// A word in a title that names a level (`Sr.` → Senior).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LevelWord {
    pub word: String,
    pub level: Seniority,
}

/// The sections a résumé reader sorts lines into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ResumeSection {
    Contact,
    Summary,
    Experience,
    Education,
    Projects,
    Skills,
    Certifications,
    Languages,
    /// A heading the reader recognises and skips (`References`, `Interests`).
    Other,
}

/// A heading word and the section it starts (`Work History` → Experience).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HeadingWord {
    pub word: String,
    pub section: ResumeSection,
}

/// Where `Find my projects` looks (`import-simplify` §7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ScanMode {
    /// Documents, Desktop, the user's source folders, and `folders`.
    #[default]
    UsualPlaces,
    /// Only `folders`.
    PickedFolders,
}

/// How the project finder scans. Host-PC-only: a paired device may not change it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ScanRules {
    pub mode: ScanMode,
    /// Host folders the user added (or picked).
    pub folders: Vec<String>,
    /// Levels below each root, default [`ScanRules::DEFAULT_DEPTH`], at most
    /// [`ScanRules::MAX_DEPTH`].
    pub depth: u8,
    /// Folder names skipped beyond the built-in ones (dependency and build folders).
    pub skip: Vec<String>,
}

impl ScanRules {
    pub const DEFAULT_DEPTH: u8 = 2;
    pub const MAX_DEPTH: u8 = 4;
}

impl Default for ScanRules {
    fn default() -> Self {
        ScanRules {
            mode: ScanMode::default(),
            folders: Vec::new(),
            depth: ScanRules::DEFAULT_DEPTH,
            skip: Vec::new(),
        }
    }
}

/// Round 7 (`nostavio-direct-answers.md` §2): what a form question asks about, as the direct
/// answers read it (`nv_core::direct::classify`). Only `willingness` may ever be answered
/// favourably; a `fact` is never guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum QuestionKind {
    /// What the user is willing to do (on call, travel, overtime, a background check).
    Willingness,
    /// Covered by a preference or a profile rule (start date, relocation, work mode).
    Preference,
    /// A statement of fact about the person (right to work, a degree, a licence, a conviction).
    Fact,
    /// Voluntary self-identification (gender, race or ethnicity, veteran status, disability).
    SelfId,
    /// Terms, a privacy notice, an accuracy attestation.
    Consent,
    /// Free text (the written-answers path).
    Written,
    /// Anything else: asked.
    Other,
}

/// One wording rule of the question kinds (`RuleSet::answer_kinds`): a question whose words
/// hold `pattern` is of `kind`. `topic` names what it is about (`rightToWork`, `start`,
/// `disability`; empty for a general willingness wording).
///
/// A pattern is words, matched against the question as `answers::normalize_question` writes it
/// (lower case, punctuation and the filler words `a`, `an`, `the`, `please` gone): `*` stands
/// for up to four words, a word ending in `*` for any word it begins (`licen*`: licence,
/// license, licensed).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct KindPattern {
    pub kind: QuestionKind,
    #[serde(default)]
    pub topic: String,
    pub pattern: String,
}

/// A willingness topic Automatic mode answers for the user (`RuleSet::willingness_topics`):
/// the wordings that ask it (`positive`: "Are you open to working on call?"; `negative`: "Do
/// you have any restriction on working on call?"), the favourable answer to each, and the
/// option sets it understands. Answered only when the question matches one wording, holds no
/// other negation, and the field's options are exactly one of `option_sets` (compared
/// without case and punctuation); the answer is the option whose text is the favourable one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WillingnessTopic {
    /// Stable id (`onCall`); the rule id of an answer it chose is `willingness.<id>`.
    pub id: String,
    /// As the window shows it (`On-call rotation`).
    pub name: String,
    pub positive: Vec<String>,
    #[serde(default)]
    pub negative: Vec<String>,
    /// The answer to a positive wording (`Yes`).
    pub favourable: String,
    /// The answer to a negative wording (`No`).
    #[serde(default)]
    pub favourable_negative: String,
    /// The option sets it answers (`[["Yes", "No"]]`).
    pub option_sets: Vec<Vec<String>>,
}

/// The user's differences from the built-in rules (stored; `rules.get / set / export / import`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct RuleSet {
    /// Words read as skills (the vocabulary).
    pub skill_words: TableEdits<String>,
    pub aliases: TableEdits<AliasRule>,
    /// Words read as topics (rank bullets, never counted as skills).
    pub topics: TableEdits<String>,
    pub dependency_skills: TableEdits<DependencySkill>,
    pub marker_skills: TableEdits<MarkerSkill>,
    pub level_words: TableEdits<LevelWord>,
    pub resume_headings: TableEdits<HeadingWord>,
    /// Date shapes the résumé reader accepts beyond the built-in ones (`MMM YYYY`, `MM/YYYY`).
    pub date_formats: TableEdits<String>,
    /// `None`: the built-in scan rules (stored), or "leave them as they are" (`rules.set`,
    /// `rules.import`). A paired device may only send `None`.
    pub scan: Option<ScanRules>,
    /// Round 7: the question kinds' wordings. A built-in `fact` wording cannot be removed
    /// (`rules.set` refuses it, and the engine applies the built-in ones whatever is stored).
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub answer_kinds: TableEdits<KindPattern>,
    /// Round 7: the willingness topics Automatic mode answers.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub willingness_topics: TableEdits<WillingnessTopic>,
    /// Round 7: how alike a saved question must be to count as the same, in percent
    /// (`direct::similarity`); `None`: the built-in [`EffectiveRules::DEFAULT_SIMILARITY`].
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub answer_similarity: Option<u8>,
}

/// One table of the rules, for `rules.reset`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RuleTable {
    SkillWords,
    Aliases,
    Topics,
    DependencySkills,
    MarkerSkills,
    LevelWords,
    ResumeHeadings,
    DateFormats,
    /// Host-PC-only.
    Scan,
    /// Round 7: the question kinds' wordings.
    AnswerKinds,
    /// Round 7: the willingness topics.
    WillingnessTopics,
    /// Round 7: the similarity threshold.
    AnswerSimilarity,
}

impl RuleTable {
    pub const ALL: [RuleTable; 12] = [
        RuleTable::SkillWords,
        RuleTable::Aliases,
        RuleTable::Topics,
        RuleTable::DependencySkills,
        RuleTable::MarkerSkills,
        RuleTable::LevelWords,
        RuleTable::ResumeHeadings,
        RuleTable::DateFormats,
        RuleTable::Scan,
        RuleTable::AnswerKinds,
        RuleTable::WillingnessTopics,
        RuleTable::AnswerSimilarity,
    ];
}

/// The rules in force: every table whole (built-in with the user's differences applied). What
/// the readers and the finder take.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct EffectiveRules {
    pub skill_words: Vec<String>,
    pub aliases: Vec<AliasRule>,
    pub topics: Vec<String>,
    pub dependency_skills: Vec<DependencySkill>,
    pub marker_skills: Vec<MarkerSkill>,
    pub level_words: Vec<LevelWord>,
    pub resume_headings: Vec<HeadingWord>,
    pub date_formats: Vec<String>,
    pub scan: ScanRules,
    /// Round 7: the question kinds' wordings in force.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub answer_kinds: Vec<KindPattern>,
    /// Round 7: the willingness topics in force.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub willingness_topics: Vec<WillingnessTopic>,
    /// Round 7: the similarity threshold in force, in percent.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub answer_similarity: u8,
}

impl EffectiveRules {
    /// The built-in similarity threshold (percent).
    pub const DEFAULT_SIMILARITY: u8 = 85;
    /// The lowest threshold `rules.set` accepts.
    pub const MIN_SIMILARITY: u8 = 70;
}

/// How two entries of one table are compared when the user's lists apply: the entry's words in
/// lower case with surrounding space trimmed (`Postgres` and ` postgres` are one entry).
pub trait RuleEntry: Clone {
    fn rule_key(&self) -> String;
}

fn key_of(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl RuleEntry for String {
    fn rule_key(&self) -> String {
        key_of(self)
    }
}

impl RuleEntry for AliasRule {
    fn rule_key(&self) -> String {
        format!("{}\u{1f}{}", key_of(&self.alias), key_of(&self.skill))
    }
}

impl RuleEntry for DependencySkill {
    fn rule_key(&self) -> String {
        format!(
            "{:?}\u{1f}{}\u{1f}{}",
            self.ecosystem,
            key_of(&self.pattern),
            key_of(&self.skill)
        )
    }
}

impl RuleEntry for MarkerSkill {
    fn rule_key(&self) -> String {
        format!(
            "{}\u{1f}{}",
            key_of(&self.marker.replace('\\', "/")),
            key_of(&self.skill)
        )
    }
}

impl RuleEntry for LevelWord {
    fn rule_key(&self) -> String {
        format!("{}\u{1f}{:?}", key_of(&self.word), self.level)
    }
}

impl RuleEntry for HeadingWord {
    fn rule_key(&self) -> String {
        format!("{}\u{1f}{:?}", key_of(&self.word), self.section)
    }
}

impl RuleEntry for KindPattern {
    fn rule_key(&self) -> String {
        format!(
            "{:?}\u{1f}{}\u{1f}{}",
            self.kind,
            key_of(&self.topic),
            key_of(&self.pattern)
        )
    }
}

impl RuleEntry for WillingnessTopic {
    /// The whole topic: a changed topic (removed, then added again) is a new entry.
    fn rule_key(&self) -> String {
        if key_of(&self.id).is_empty() {
            return String::new();
        }
        let list = |v: &[String]| {
            v.iter()
                .map(|s| key_of(s))
                .collect::<Vec<_>>()
                .join("\u{1e}")
        };
        let sets = self
            .option_sets
            .iter()
            .map(|s| list(s))
            .collect::<Vec<_>>()
            .join("\u{1d}");
        format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
            key_of(&self.id),
            key_of(&self.name),
            list(&self.positive),
            list(&self.negative),
            key_of(&self.favourable),
            key_of(&self.favourable_negative),
            sets
        )
    }
}

impl<T: RuleEntry> TableEdits<T> {
    /// `builtin` with these differences: every built-in entry the user removed is dropped (by
    /// [`RuleEntry::rule_key`]), then every added entry not already there is appended, in the
    /// order the user added them. An entry that is empty after trimming is never added.
    pub fn apply(&self, builtin: &[T]) -> Vec<T> {
        let removed: std::collections::HashSet<String> =
            self.remove.iter().map(RuleEntry::rule_key).collect();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut out: Vec<T> = Vec::with_capacity(builtin.len() + self.add.len());
        for e in builtin.iter().chain(self.add.iter()) {
            let k = e.rule_key();
            if k.replace('\u{1f}', "").trim().is_empty() || removed.contains(&k) {
                continue;
            }
            if seen.insert(k) {
                out.push(e.clone());
            }
        }
        out
    }
}

impl RuleSet {
    /// The rules in force: `builtin` with this set's differences applied (each table: built-in
    /// entries minus `remove`, plus `add`, see [`TableEdits::apply`]; `scan` replaced when set,
    /// its depth held to [`ScanRules::MAX_DEPTH`]).
    pub fn effective(&self, builtin: &EffectiveRules) -> EffectiveRules {
        let scan = match &self.scan {
            Some(s) => ScanRules {
                depth: s.depth.min(ScanRules::MAX_DEPTH),
                ..s.clone()
            },
            None => builtin.scan.clone(),
        };
        EffectiveRules {
            skill_words: self.skill_words.apply(&builtin.skill_words),
            aliases: self.aliases.apply(&builtin.aliases),
            topics: self.topics.apply(&builtin.topics),
            dependency_skills: self.dependency_skills.apply(&builtin.dependency_skills),
            marker_skills: self.marker_skills.apply(&builtin.marker_skills),
            level_words: self.level_words.apply(&builtin.level_words),
            resume_headings: self.resume_headings.apply(&builtin.resume_headings),
            date_formats: self.date_formats.apply(&builtin.date_formats),
            scan,
            answer_kinds: self.answer_kinds.apply(&builtin.answer_kinds),
            willingness_topics: self.willingness_topics.apply(&builtin.willingness_topics),
            answer_similarity: self
                .answer_similarity
                .map(|t| t.clamp(EffectiveRules::MIN_SIMILARITY, 100))
                .unwrap_or(builtin.answer_similarity),
        }
    }

    /// This set with `tables` back to the built-in ones (no differences).
    pub fn reset(&self, tables: &[RuleTable]) -> RuleSet {
        let mut s = self.clone();
        let all = tables.is_empty();
        for t in RuleTable::ALL {
            if !(all || tables.contains(&t)) {
                continue;
            }
            match t {
                RuleTable::SkillWords => s.skill_words = TableEdits::default(),
                RuleTable::Aliases => s.aliases = TableEdits::default(),
                RuleTable::Topics => s.topics = TableEdits::default(),
                RuleTable::DependencySkills => s.dependency_skills = TableEdits::default(),
                RuleTable::MarkerSkills => s.marker_skills = TableEdits::default(),
                RuleTable::LevelWords => s.level_words = TableEdits::default(),
                RuleTable::ResumeHeadings => s.resume_headings = TableEdits::default(),
                RuleTable::DateFormats => s.date_formats = TableEdits::default(),
                RuleTable::Scan => s.scan = None,
                RuleTable::AnswerKinds => s.answer_kinds = TableEdits::default(),
                RuleTable::WillingnessTopics => s.willingness_topics = TableEdits::default(),
                RuleTable::AnswerSimilarity => s.answer_similarity = None,
            }
        }
        s
    }

    /// Whether the posting reading (and so the ranking) can differ between the two sets: the
    /// skill words, their aliases or the topics changed.
    pub fn affects_scoring(&self, other: &RuleSet) -> bool {
        self.skill_words != other.skill_words
            || self.aliases != other.aliases
            || self.topics != other.topics
    }

    /// Whether this set changes the scan rules (refused from a paired device).
    pub fn touches_scan(&self) -> bool {
        self.scan.is_some()
    }
}

/// `rules.get` (and the result of every rules change): the stored differences, the built-in
/// tables, and the rules in force.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct RulesView {
    pub set: RuleSet,
    pub builtin: EffectiveRules,
    pub effective: EffectiveRules,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use serde_json::json;

    #[test]
    fn an_empty_or_partial_set_loads_as_no_differences() {
        let s: RuleSet = serde_json::from_str("{}").unwrap();
        assert_eq!(s, RuleSet::default());
        assert!(s.skill_words.is_empty() && s.scan.is_none() && !s.touches_scan());
        let p: RuleSet = serde_json::from_value(
            json!({ "aliases": { "add": [{ "alias": "pg", "skill": "PostgreSQL" }] } }),
        )
        .unwrap();
        assert_eq!(p.aliases.add[0].skill, "PostgreSQL");
        assert!(p.aliases.remove.is_empty());
    }

    #[test]
    fn scan_rules_default_two_levels_in_the_usual_places() {
        let s: ScanRules = serde_json::from_str("{}").unwrap();
        assert_eq!(s.mode, ScanMode::UsualPlaces);
        assert_eq!(s.depth, 2);
        let set: RuleSet =
            serde_json::from_value(json!({ "scan": { "mode": "pickedFolders" } })).unwrap();
        assert!(set.touches_scan());
        assert_eq!(set.scan.unwrap().depth, ScanRules::DEFAULT_DEPTH);
    }

    #[test]
    fn effective_is_the_builtin_until_area_c() {
        let builtin = EffectiveRules {
            skill_words: vec!["Rust".into()],
            ..EffectiveRules::default()
        };
        assert_eq!(RuleSet::default().effective(&builtin), builtin);
    }

    #[test]
    fn effective_applies_removes_then_adds_on_every_table() {
        let builtin = EffectiveRules {
            skill_words: vec!["Rust".into(), "Kafka".into(), "Go".into()],
            aliases: vec![AliasRule {
                alias: "Postgres".into(),
                skill: "PostgreSQL".into(),
            }],
            topics: vec!["fintech".into()],
            dependency_skills: vec![DependencySkill {
                ecosystem: Ecosystem::Npm,
                pattern: "next".into(),
                skill: "Next.js".into(),
            }],
            marker_skills: vec![MarkerSkill {
                marker: "Dockerfile".into(),
                skill: "Docker".into(),
            }],
            level_words: vec![LevelWord {
                word: "Sr.".into(),
                level: Seniority::Senior,
            }],
            resume_headings: vec![HeadingWord {
                word: "Experience".into(),
                section: ResumeSection::Experience,
            }],
            date_formats: vec!["MMM YYYY".into()],
            scan: ScanRules::default(),
            answer_kinds: Vec::new(),
            willingness_topics: Vec::new(),
            answer_similarity: EffectiveRules::DEFAULT_SIMILARITY,
        };
        let set = RuleSet {
            skill_words: TableEdits {
                add: vec!["Phlebotomy".into(), " rust ".into()],
                remove: vec!["kafka".into()],
            },
            aliases: TableEdits {
                add: vec![AliasRule {
                    alias: "pg".into(),
                    skill: "PostgreSQL".into(),
                }],
                remove: vec![],
            },
            topics: TableEdits {
                add: vec!["maritime".into()],
                remove: vec!["FinTech".into()],
            },
            dependency_skills: TableEdits {
                add: vec![],
                remove: builtin.dependency_skills.clone(),
            },
            marker_skills: TableEdits {
                add: vec![MarkerSkill {
                    marker: "*.ipynb".into(),
                    skill: "Jupyter".into(),
                }],
                remove: vec![],
            },
            level_words: TableEdits {
                add: vec![LevelWord {
                    word: "Snr".into(),
                    level: Seniority::Senior,
                }],
                remove: vec![],
            },
            resume_headings: TableEdits {
                add: vec![HeadingWord {
                    word: "Where I worked".into(),
                    section: ResumeSection::Experience,
                }],
                remove: vec![],
            },
            date_formats: TableEdits {
                add: vec!["  ".into()],
                remove: vec![],
            },
            scan: Some(ScanRules {
                mode: ScanMode::PickedFolders,
                folders: vec!["D:\\work".into()],
                depth: 9,
                skip: vec![],
            }),
            answer_kinds: TableEdits::default(),
            willingness_topics: TableEdits::default(),
            answer_similarity: None,
        };
        let e = set.effective(&builtin);
        assert_eq!(
            e.skill_words,
            ["Rust", "Go", "Phlebotomy"],
            "removed, added once"
        );
        assert_eq!(e.aliases.len(), 2);
        assert_eq!(e.topics, ["maritime"]);
        assert!(e.dependency_skills.is_empty());
        assert_eq!(e.marker_skills.len(), 2);
        assert_eq!(e.level_words.len(), 2);
        assert_eq!(e.resume_headings[1].word, "Where I worked");
        assert_eq!(e.date_formats, ["MMM YYYY"], "a blank entry is never added");
        assert_eq!(e.scan.mode, ScanMode::PickedFolders);
        assert_eq!(e.scan.depth, ScanRules::MAX_DEPTH);
        // Reset per table, then all.
        let r = set.reset(&[RuleTable::SkillWords, RuleTable::Scan]);
        assert!(r.skill_words.is_empty() && r.scan.is_none());
        assert!(!r.topics.is_empty());
        assert!(set.affects_scoring(&r));
        assert_eq!(set.reset(&[]), RuleSet::default());
        let only_scan = RuleSet {
            scan: Some(ScanRules::default()),
            ..RuleSet::default()
        };
        assert!(!only_scan.affects_scoring(&RuleSet::default()));
    }

    #[test]
    fn ecosystems_on_the_wire() {
        let d = DependencySkill {
            ecosystem: Ecosystem::PyPi,
            pattern: "torch".into(),
            skill: "PyTorch".into(),
        };
        assert_eq!(serde_json::to_value(&d).unwrap()["ecosystem"], "pypi");
        assert_eq!(serde_json::to_value(Ecosystem::NuGet).unwrap(), "nuget");
        assert_eq!(serde_json::to_value(Ecosystem::Npm).unwrap(), "npm");
    }
}
