//! Round 5: the user's changes to the engine's word tables (Settings, `RULES`) alter what the
//! engine reads, one test per table: level words (`facts::seniority_of`), aliases
//! (`text::AliasTable`, a posting's keywords) and topics (`lexicon::is_topic`, a posting's
//! topics). Each runs with `tables::with` (this thread only).

use nv_core::AliasTable;
use nv_core::facts::{content_hash, facts_version, seniority_of};
use nv_core::jd::{ParseHints, parse_posting};
use nv_core::skills::{KeywordRules, posting_keywords};
use nv_core::tables::{EngineTables, with};
use nv_core::text::covered;
use nv_core::{AliasRule, LevelWord, RuleSet, Seniority, TableEdits, Timestamp, lexicon};

fn tables(set: RuleSet) -> EngineTables {
    EngineTables::from_rules(&set)
}

fn target(text: &str) -> nv_core::Target {
    parse_posting(
        text,
        &ParseHints {
            company: Some("Fernway".into()),
            role: Some("Backend Engineer".into()),
            now: Timestamp::from_unix(1_790_000_000),
            ..ParseHints::default()
        },
    )
}

#[test]
fn a_level_word_the_user_changes_changes_the_level() {
    assert_eq!(seniority_of("Lead Engineer", None), Some(Seniority::Staff));
    assert_eq!(
        seniority_of("Team Lead, Payments", None),
        Some(Seniority::Staff)
    );
    let set = RuleSet {
        level_words: TableEdits {
            add: vec![LevelWord {
                word: "team lead".into(),
                level: Seniority::Senior,
            }],
            remove: vec![LevelWord {
                word: "lead".into(),
                level: Seniority::Staff,
            }],
        },
        ..RuleSet::default()
    };
    with(tables(set), || {
        assert_eq!(seniority_of("Lead Engineer", None), None, "a removed word");
        assert_eq!(
            seniority_of("Team Lead, Payments", None),
            Some(Seniority::Senior),
            "an added word"
        );
        // The most specific level still wins.
        assert_eq!(
            seniority_of("Principal Team Lead", None),
            Some(Seniority::Principal)
        );
        assert!(facts_version().starts_with("facts-3+"));
    });
    assert_eq!(seniority_of("Lead Engineer", None), Some(Seniority::Staff));
    assert_eq!(facts_version(), "facts-3");
}

#[test]
fn an_alias_the_user_changes_changes_what_is_the_same_skill() {
    assert!(!AliasTable::builtin().same("pg", "PostgreSQL"));
    assert!(AliasTable::builtin().same("golang", "go"));
    let set = RuleSet {
        aliases: TableEdits {
            add: vec![AliasRule {
                alias: "Pg".into(),
                skill: "PostgreSQL".into(),
            }],
            remove: vec![AliasRule {
                alias: "Golang".into(),
                skill: "Go".into(),
            }],
        },
        ..RuleSet::default()
    };
    let text = "We run Pg on our own hardware and write Golang services.";
    let before = posting_keywords(&target(text), &KeywordRules::default());
    assert!(!before.iter().any(|k| k == "Pg"), "{before:?}");
    with(tables(set), || {
        let a = AliasTable::builtin();
        assert!(a.same("pg", "PostgreSQL") && a.same("PostgreSQL", "pg"));
        assert!(!a.same("golang", "go"), "a removed pair");
        assert!(covered("PostgreSQL", text, &a));
        let kws = posting_keywords(&target(text), &KeywordRules::default());
        assert!(kws.iter().any(|k| k == "Pg"), "{kws:?}");
        assert_eq!(
            lexicon::category_of("Pg"),
            lexicon::category_of("PostgreSQL")
        );
    });
}

#[test]
fn a_topic_the_user_changes_changes_what_is_a_topic() {
    assert!(!lexicon::is_topic("maritime"));
    assert!(lexicon::is_topic("payments"));
    let text = "A maritime payments company.";
    assert!(!target(text).domains.iter().any(|d| d == "maritime"));
    let set = RuleSet {
        topics: TableEdits {
            add: vec!["Maritime".into()],
            remove: vec!["payments".into()],
        },
        ..RuleSet::default()
    };
    let posting = nv_core::Posting::default();
    let plain = content_hash(&posting);
    with(tables(set), || {
        assert!(lexicon::is_topic("maritime") && !lexicon::is_topic("payments"));
        let t = target(text);
        assert!(t.domains.iter().any(|d| d == "maritime"), "{:?}", t.domains);
        assert!(!t.domains.iter().any(|d| d == "payments"));
        assert_ne!(content_hash(&posting), plain, "facts are derived again");
    });
    assert_eq!(content_hash(&posting), plain);
}
