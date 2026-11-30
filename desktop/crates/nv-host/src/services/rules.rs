//! Round 5, the import's rules as data (`nostavio-round5-build.md` §2.2): `rules.get`,
//! `rules.set`, `rules.reset`, `rules.export`, `rules.import`.
//!
//! * The built-in tables ([`builtin`]): the vocabulary (`nv_core::lexicon`'s four skill tables),
//!   its other spellings (`lexicon::SPELLINGS`) and topics, the dependency and marker tables
//!   (`nv_import::deps`), the level words a title is read by, the résumé reader's heading words and
//!   date shapes, the default scan rules. The stored set holds only the user's differences
//!   (`Store::rule_set`); [`effective`] applies them (`RuleSet::effective`) and is what every
//!   reader and the finder take.
//! * The engine reads the same differences ([`match_rules_in_force`]): a skill word the user
//!   added is a posting keyword, a built-in one the user removed is not (folded into
//!   `MatchRules::extra_keywords` / `ignored_keywords` wherever the engine reads them: the
//!   ranking, `jobs.get`'s skills, tailoring). A change to the skill words, aliases or topics
//!   re-ranks the catalog once.
//! * `rules.set` validates: sizes and characters, and no entry that would make an always-ignored
//!   stop word (`lexicon::is_stop_word`) a skill unless it is one of the user's own
//!   `extra_keywords`. `scan: None` keeps the stored scan rules. The authorization table refuses a
//!   paired device's scan changes (`PairedNoScan`).
//! * `rules.export` / `rules.import`: one JSON document `{ "nostavio": "rules", "version": 1,
//!   "rules": <RuleSet> }`.
//!
//! Owner: round 5, area C.

use std::sync::Arc;

use nv_core::{
    AliasRule, EffectiveRules, LevelWord, MatchRules, RuleSet, RuleTable, RulesView, ScanRules,
    Seniority, Settings, TableEdits, lexicon,
};
use nv_proto::{ExportFile, ProtoError, RulesImportParams, RulesResetParams, RulesSetParams};
use serde::{Deserialize, Serialize};

use crate::ctx::{HostCtx, store_err};

/// The export document's version.
pub const RULES_VERSION: u32 = 1;
/// The most entries one table's add or remove list may hold.
pub const MAX_EDITS: usize = 2_000;
/// The longest entry (a word, a pattern, a folder).
pub const MAX_ENTRY_CHARS: usize = 260;
/// The most folders the scan may name.
pub const MAX_SCAN_FOLDERS: usize = 50;

/// The words a title is read by for its level (`nv_core::facts::seniority_of`'s words, shown as
/// a table).
#[rustfmt::skip]
const LEVEL_WORDS: &[(&str, Seniority)] = &[
    ("intern", Seniority::Intern), ("internship", Seniority::Intern), ("co-op", Seniority::Intern),
    ("junior", Seniority::Entry), ("jr", Seniority::Entry), ("graduate", Seniority::Entry),
    ("new grad", Seniority::Entry), ("early career", Seniority::Entry),
    ("entry level", Seniority::Entry), ("associate", Seniority::Entry), ("I", Seniority::Entry),
    ("II", Seniority::Mid), ("mid level", Seniority::Mid), ("intermediate", Seniority::Mid),
    ("senior", Seniority::Senior), ("sr", Seniority::Senior), ("III", Seniority::Senior),
    ("staff", Seniority::Staff), ("lead", Seniority::Staff),
    ("principal", Seniority::Principal),
    ("manager", Seniority::Manager),
    ("director", Seniority::Director),
    ("vp", Seniority::Executive), ("vice president", Seniority::Executive),
    ("head", Seniority::Executive), ("chief", Seniority::Executive),
];

/// Every built-in table whole.
pub fn builtin() -> EffectiveRules {
    let deps = nv_import::deps::builtin_rules();
    EffectiveRules {
        skill_words: lexicon::all_terms().map(|(t, _)| t.to_string()).collect(),
        aliases: lexicon::SPELLINGS
            .iter()
            .map(|(alias, skill)| AliasRule {
                alias: alias.to_string(),
                skill: skill.to_string(),
            })
            .collect(),
        topics: lexicon::TOPICS.iter().map(|t| t.to_string()).collect(),
        dependency_skills: deps.dependency_skills,
        marker_skills: deps.marker_skills,
        level_words: LEVEL_WORDS
            .iter()
            .map(|(w, l)| LevelWord {
                word: w.to_string(),
                level: *l,
            })
            .collect(),
        resume_headings: nv_import::resume::builtin_headings(),
        date_formats: nv_import::resume::builtin_date_formats(),
        scan: ScanRules::default(),
        answer_kinds: nv_core::direct::builtin_kinds(),
        willingness_topics: nv_core::direct::builtin_topics(),
        answer_similarity: EffectiveRules::DEFAULT_SIMILARITY,
    }
}

/// Round 7: the direct answers' rules in force (the question kinds, the willingness topics,
/// the similarity threshold), compiled; the built-in fact wordings always apply.
pub fn answer_rules(ctx: &HostCtx) -> nv_core::direct::AnswerRules {
    nv_core::direct::AnswerRules::from_effective(&effective(ctx))
}

/// The stored differences (none when they cannot be read: the built-in rules).
pub fn stored(ctx: &HostCtx) -> RuleSet {
    ctx.store()
        .ok()
        .and_then(|s| s.rule_set().ok())
        .unwrap_or_default()
}

/// The rules in force: what every reader and the finder take.
pub fn effective(ctx: &HostCtx) -> EffectiveRules {
    stored(ctx).effective(&builtin())
}

/// Hand the engine the user's changes to its own word tables (level words, aliases, topics;
/// `nv_core::tables`). At start only when there are any (a host with none leaves the built-in
/// tables, and every stored signature, as they are); on every rules change always. Returns
/// whether the tables in force changed.
pub fn install_engine_tables(ctx: &HostCtx, always: bool) -> bool {
    let next = nv_core::tables::EngineTables::from_rules(&stored(ctx));
    let before = nv_core::tables::current();
    if next.is_empty() && !always {
        return false;
    }
    let changed = before.as_deref().cloned().unwrap_or_default() != next;
    nv_core::tables::install(next);
    changed
}

/// `rules` with the rule set's skill-word differences folded in: an added word is one of the
/// user's extra keywords, a removed built-in one an ignored keyword. What the engine reads.
pub fn match_rules_in_force(rules: &MatchRules, set: &RuleSet) -> MatchRules {
    let mut r = rules.clone();
    let has = |list: &[String], w: &str| list.iter().any(|x| x.trim().eq_ignore_ascii_case(w));
    for w in set.skill_words.add.iter().map(|w| w.trim()) {
        if !w.is_empty() && !has(&r.extra_keywords, w) && !has(&set.skill_words.remove, w) {
            r.extra_keywords.push(w.to_string());
        }
    }
    for w in set.skill_words.remove.iter().map(|w| w.trim()) {
        if !w.is_empty() && !has(&r.ignored_keywords, w) {
            r.ignored_keywords.push(w.to_string());
        }
    }
    r
}

/// The settings as the engine reads them (see [`match_rules_in_force`]), from the store.
pub fn engine_settings(store: &nv_store::Store, settings: Settings) -> Settings {
    let set = store.rule_set().unwrap_or_default();
    if set.skill_words.is_empty() {
        return settings;
    }
    Settings {
        match_rules: match_rules_in_force(&settings.match_rules, &set),
        ..settings
    }
}

fn bad(m: impl Into<String>) -> ProtoError {
    ProtoError::bad_request(m)
}

fn check_text(table: &str, s: &str) -> Result<(), ProtoError> {
    let t = s.trim();
    if t.is_empty() {
        return Err(bad(format!("An entry in {table} is empty.")));
    }
    if t.chars().count() > MAX_ENTRY_CHARS {
        return Err(bad(format!(
            "An entry in {table} is longer than {MAX_ENTRY_CHARS} characters."
        )));
    }
    if t.chars().any(char::is_control) {
        return Err(bad(format!(
            "An entry in {table} holds a control character."
        )));
    }
    Ok(())
}

fn check_edits<T>(
    table: &str,
    edits: &TableEdits<T>,
    texts: impl Fn(&T) -> Vec<&str>,
) -> Result<(), ProtoError> {
    if edits.add.len() > MAX_EDITS || edits.remove.len() > MAX_EDITS {
        return Err(bad(format!(
            "{table} may hold at most {MAX_EDITS} additions and {MAX_EDITS} removals."
        )));
    }
    for e in edits.add.iter().chain(edits.remove.iter()) {
        for t in texts(e) {
            check_text(table, t)?;
        }
    }
    Ok(())
}

/// A word that would become a skill: refused when it is a stop word the engine always ignores,
/// unless the user listed it in their own extra keywords.
fn check_skill_word(table: &str, w: &str, extra: &[String]) -> Result<(), ProtoError> {
    let own = extra
        .iter()
        .any(|e| e.trim().eq_ignore_ascii_case(w.trim()));
    if lexicon::is_stop_word(w) && !own {
        return Err(bad(format!(
            "\"{}\" in {table} is a word the app never reads as a skill (a generic word, a month or a place). Add it to MATCHING RULES' extra keywords first if you mean it.",
            w.trim()
        )));
    }
    Ok(())
}

/// Validate a whole set (`rules.set`, `rules.import`).
pub fn validate(set: &RuleSet, settings: &Settings) -> Result<(), ProtoError> {
    let extra = &settings.match_rules.extra_keywords;
    check_edits("skill words", &set.skill_words, |s| vec![s.as_str()])?;
    check_edits("aliases", &set.aliases, |a| vec![&a.alias, &a.skill])?;
    check_edits("topics", &set.topics, |s| vec![s.as_str()])?;
    check_edits("dependency skills", &set.dependency_skills, |d| {
        vec![&d.pattern, &d.skill]
    })?;
    check_edits("marker skills", &set.marker_skills, |m| {
        vec![&m.marker, &m.skill]
    })?;
    check_edits("level words", &set.level_words, |l| vec![l.word.as_str()])?;
    check_edits("résumé headings", &set.resume_headings, |h| {
        vec![h.word.as_str()]
    })?;
    check_edits("date formats", &set.date_formats, |s| vec![s.as_str()])?;
    check_answer_rules(set)?;
    for w in &set.skill_words.add {
        check_skill_word("skill words", w, extra)?;
    }
    for a in &set.aliases.add {
        check_skill_word("aliases", &a.alias, extra)?;
        check_skill_word("aliases", &a.skill, extra)?;
    }
    for d in &set.dependency_skills.add {
        check_skill_word("dependency skills", &d.skill, extra)?;
    }
    for m in &set.marker_skills.add {
        check_skill_word("marker skills", &m.skill, extra)?;
    }
    if let Some(scan) = &set.scan {
        if scan.depth > ScanRules::MAX_DEPTH {
            return Err(bad(format!(
                "The scan goes at most {} levels deep.",
                ScanRules::MAX_DEPTH
            )));
        }
        if scan.folders.len() > MAX_SCAN_FOLDERS || scan.skip.len() > MAX_EDITS {
            return Err(bad(format!(
                "The scan takes at most {MAX_SCAN_FOLDERS} folders."
            )));
        }
        for f in scan.folders.iter().chain(scan.skip.iter()) {
            check_text("the scan", f)?;
        }
    }
    Ok(())
}

/// The most topics, wordings per topic and option sets per topic one set may add.
pub const MAX_TOPIC_WORDINGS: usize = 400;

/// Round 7: the question kinds and the willingness topics. A built-in fact wording cannot be
/// removed (the engine keeps it in force anyway); every wording must compile, and a willingness
/// wording must hold a word of its own (never one that matches every question); a topic needs
/// an id, a name, a favourable answer and an option set that holds it; the similarity threshold
/// is between [`EffectiveRules::MIN_SIMILARITY`] and 100.
fn check_answer_rules(set: &RuleSet) -> Result<(), ProtoError> {
    use nv_core::QuestionKind;
    use nv_core::direct::WordPattern;
    check_edits("question kinds", &set.answer_kinds, |k| {
        vec![k.pattern.as_str()]
    })?;
    for k in &set.answer_kinds.remove {
        if k.kind == QuestionKind::Fact {
            return Err(bad(
                "A fact wording cannot be removed: a fact about you is never answered for you.",
            ));
        }
    }
    for k in &set.answer_kinds.add {
        let Some(w) = WordPattern::parse(&k.pattern) else {
            return Err(bad(format!(
                "\"{}\" in question kinds has no word in it.",
                k.pattern.trim()
            )));
        };
        if k.kind == QuestionKind::Willingness && !w.has_content_word() {
            return Err(bad(format!(
                "\"{}\" is too general a willingness wording: add the topic's own words.",
                k.pattern.trim()
            )));
        }
    }
    let topics = &set.willingness_topics;
    if topics.add.len() > MAX_EDITS || topics.remove.len() > MAX_EDITS {
        return Err(bad(format!(
            "willingness topics may hold at most {MAX_EDITS} additions and {MAX_EDITS} removals."
        )));
    }
    for t in &topics.add {
        for s in [&t.id, &t.name, &t.favourable] {
            check_text("willingness topics", s)?;
        }
        let wordings = t.positive.len() + t.negative.len();
        if t.positive.is_empty() || wordings > MAX_TOPIC_WORDINGS || t.option_sets.is_empty() {
            return Err(bad(format!(
                "The topic \"{}\" needs at least one wording and one option set.",
                t.name.trim()
            )));
        }
        for p in t.positive.iter().chain(t.negative.iter()) {
            check_text("willingness topics", p)?;
            match WordPattern::parse(p) {
                Some(w) if w.has_content_word() => {}
                _ => {
                    return Err(bad(format!(
                        "\"{}\" is too general a wording for the topic \"{}\": add the topic's own words.",
                        p.trim(),
                        t.name.trim()
                    )));
                }
            }
        }
        if !t.negative.is_empty() {
            check_text("willingness topics", &t.favourable_negative)?;
        }
        let norm = nv_core::answers::normalize_question;
        for o in &t.option_sets {
            if o.len() < 2 || o.len() > 12 {
                return Err(bad(format!(
                    "An option set of the topic \"{}\" has two to twelve options.",
                    t.name.trim()
                )));
            }
            for x in o {
                check_text("willingness topics", x)?;
            }
            let holds = |answer: &str| o.iter().any(|x| norm(x) == norm(answer));
            if !holds(&t.favourable) || (!t.negative.is_empty() && !holds(&t.favourable_negative)) {
                return Err(bad(format!(
                    "Each option set of the topic \"{}\" must hold its favourable answer.",
                    t.name.trim()
                )));
            }
        }
    }
    if let Some(n) = set.answer_similarity
        && !(EffectiveRules::MIN_SIMILARITY..=100).contains(&n)
    {
        return Err(bad(format!(
            "The similarity threshold is between {} and 100.",
            EffectiveRules::MIN_SIMILARITY
        )));
    }
    Ok(())
}

/// `rules.export`'s document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesDocument {
    /// Always `rules`.
    pub nostavio: String,
    pub version: u32,
    pub rules: RuleSet,
}

#[derive(Default)]
pub struct RulesService {}

impl RulesService {
    fn view(&self, ctx: &Arc<HostCtx>) -> Result<RulesView, ProtoError> {
        let set = ctx.store()?.rule_set().map_err(store_err)?;
        let builtin = builtin();
        Ok(RulesView {
            effective: set.effective(&builtin),
            builtin,
            set,
        })
    }

    /// Store `next` (its `scan: None` keeps the stored scan rules) and re-rank once when the
    /// posting reading changed.
    fn store_set(&self, ctx: &Arc<HostCtx>, mut next: RuleSet) -> Result<RulesView, ProtoError> {
        let before = {
            let store = ctx.store()?;
            let settings = store.get_settings().map_err(store_err)?;
            validate(&next, &settings)?;
            let before = store.rule_set().map_err(store_err)?;
            if next.scan.is_none() {
                next.scan = before.scan.clone();
            }
            store.set_rule_set(&next, ctx.now()).map_err(store_err)?;
            before
        };
        self.after_change(ctx, &before, &next);
        self.view(ctx)
    }

    /// After the stored set changed: the engine's tables, then once either the stored
    /// postings are read again (level words, aliases, topics: their facts and scores) or the
    /// catalog is re-ranked (skill words).
    fn after_change(&self, ctx: &Arc<HostCtx>, before: &RuleSet, next: &RuleSet) {
        let tables_changed = install_engine_tables(ctx, true);
        if tables_changed && !ctx.demo {
            let c = ctx.clone();
            tokio::spawn(async move {
                match c.services.feed.refresh_stored(&c).await {
                    Ok((rederived, rescored)) => {
                        tracing::info!(rederived, rescored, "rules changed: catalog read again")
                    }
                    Err(e) => tracing::warn!("rules changed: {}", e.message),
                }
            });
        } else if before.affects_scoring(next) {
            ctx.services.feed.rerank(ctx);
        }
    }

    pub async fn get(&self, ctx: &Arc<HostCtx>) -> Result<RulesView, ProtoError> {
        self.view(ctx)
    }

    pub async fn set(
        &self,
        ctx: &Arc<HostCtx>,
        p: RulesSetParams,
    ) -> Result<RulesView, ProtoError> {
        self.store_set(ctx, p.rules)
    }

    pub async fn reset(
        &self,
        ctx: &Arc<HostCtx>,
        p: RulesResetParams,
    ) -> Result<RulesView, ProtoError> {
        let before = ctx.store()?.rule_set().map_err(store_err)?;
        let next = before.reset(&p.tables);
        let resets_scan = p.tables.is_empty() || p.tables.contains(&RuleTable::Scan);
        {
            let store = ctx.store()?;
            store.set_rule_set(&next, ctx.now()).map_err(store_err)?;
        }
        tracing::info!(tables = p.tables.len(), resets_scan, "rules reset");
        self.after_change(ctx, &before, &next);
        self.view(ctx)
    }

    /// The stored set as `nostavio-rules-<date>.json` (`application/json`).
    pub async fn export(&self, ctx: &Arc<HostCtx>) -> Result<ExportFile, ProtoError> {
        let set = ctx.store()?.rule_set().map_err(store_err)?;
        let doc = RulesDocument {
            nostavio: "rules".into(),
            version: RULES_VERSION,
            rules: set,
        };
        let data = serde_json::to_vec_pretty(&doc)
            .map_err(|_| ProtoError::internal("the rules could not be written"))?;
        Ok(ExportFile {
            file_name: format!("nostavio-rules-{}.json", ctx.now().date_string()),
            mime: "application/json".into(),
            data: nv_proto::Bytes(data),
        })
    }

    pub async fn import(
        &self,
        ctx: &Arc<HostCtx>,
        p: RulesImportParams,
    ) -> Result<RulesView, ProtoError> {
        if p.data.0.len() > 8 * 1024 * 1024 {
            return Err(bad("That rules file is too large."));
        }
        let doc: RulesDocument = serde_json::from_slice(&p.data.0)
            .map_err(|_| bad("That is not a rules file this app wrote."))?;
        if doc.nostavio != "rules" {
            return Err(bad("That is not a rules file this app wrote."));
        }
        if doc.version > RULES_VERSION {
            return Err(bad(
                "That rules file is from a newer version of the app; update the app first.",
            ));
        }
        self.store_set(ctx, doc.rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_tables_are_full_and_the_engine_reads_the_word_lists() {
        let b = builtin();
        assert!(b.skill_words.len() > 100);
        assert!(!b.aliases.is_empty() && !b.topics.is_empty());
        assert!(b.dependency_skills.len() > 100 && !b.marker_skills.is_empty());
        assert!(!b.resume_headings.is_empty() && !b.date_formats.is_empty());
        assert!(!b.level_words.is_empty());
        let set = RuleSet {
            skill_words: TableEdits {
                add: vec!["Phlebotomy".into()],
                remove: vec!["Kafka".into()],
            },
            ..RuleSet::default()
        };
        let r = match_rules_in_force(&MatchRules::default(), &set);
        assert_eq!(r.extra_keywords, ["Phlebotomy"]);
        assert_eq!(r.ignored_keywords, ["Kafka"]);
        // A stop word only when it is the user's own extra keyword.
        let stop = RuleSet {
            skill_words: TableEdits {
                add: vec!["software".into()],
                remove: vec![],
            },
            ..RuleSet::default()
        };
        let mut s = Settings::default();
        assert!(validate(&stop, &s).is_err());
        s.match_rules.extra_keywords.push("Software".into());
        assert!(validate(&stop, &s).is_ok());
        assert!(validate(&set, &Settings::default()).is_ok());
    }

    /// Round 7: the answer tables are in the built-in rules and checked on the way in.
    #[test]
    fn the_answer_tables_are_built_in_and_checked() {
        use nv_core::{KindPattern, QuestionKind, WillingnessTopic};
        let b = builtin();
        assert!(b.answer_kinds.iter().any(|k| k.kind == QuestionKind::Fact));
        assert_eq!(b.willingness_topics.len(), 8);
        assert_eq!(b.answer_similarity, EffectiveRules::DEFAULT_SIMILARITY);
        let s = Settings::default();
        let fact = b
            .answer_kinds
            .iter()
            .find(|k| k.kind == QuestionKind::Fact)
            .unwrap()
            .clone();
        let removes_fact = RuleSet {
            answer_kinds: TableEdits {
                add: vec![],
                remove: vec![fact],
            },
            ..RuleSet::default()
        };
        assert!(validate(&removes_fact, &s).is_err(), "a fact wording stays");
        let general = RuleSet {
            answer_kinds: TableEdits {
                add: vec![KindPattern {
                    kind: QuestionKind::Willingness,
                    topic: String::new(),
                    pattern: "are you * willing".into(),
                }],
                remove: vec![],
            },
            ..RuleSet::default()
        };
        assert!(
            validate(&general, &s).is_err(),
            "too general a willingness wording"
        );
        let topic = |favourable: &str, sets: Vec<Vec<String>>| WillingnessTopic {
            id: "lift".into(),
            name: "Lifting".into(),
            positive: vec!["willing * lift* boxes".into()],
            negative: vec![],
            favourable: favourable.into(),
            favourable_negative: String::new(),
            option_sets: sets,
        };
        let with = |t: WillingnessTopic| RuleSet {
            willingness_topics: TableEdits {
                add: vec![t],
                remove: vec![],
            },
            ..RuleSet::default()
        };
        let yn = vec![vec!["Yes".to_string(), "No".to_string()]];
        assert!(validate(&with(topic("Yes", yn.clone())), &s).is_ok());
        assert!(
            validate(&with(topic("Sure", yn)), &s).is_err(),
            "the set must hold the answer"
        );
        assert!(
            validate(&with(topic("Yes", vec![])), &s).is_err(),
            "an option set is needed"
        );
        let low = RuleSet {
            answer_similarity: Some(40),
            ..RuleSet::default()
        };
        assert!(validate(&low, &s).is_err());
        let removed_topic = RuleSet {
            willingness_topics: TableEdits {
                add: vec![],
                remove: vec![b.willingness_topics[0].clone()],
            },
            ..RuleSet::default()
        };
        assert!(
            validate(&removed_topic, &s).is_ok(),
            "a topic may be switched off for good"
        );
        assert_eq!(removed_topic.effective(&b).willingness_topics.len(), 7);
    }
}
