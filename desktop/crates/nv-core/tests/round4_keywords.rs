//! Round 4 (`nostavio-port-fixes.md` §3.1, D1): what counts as a skill in a posting. A term is a
//! keyword only when it is in the built-in vocabulary, one of the user's confirmed skills or
//! aliases, or one of `extra_keywords`; never an ignored word, the employer's own name or a stop
//! word, and never because of its capitals or its place in a list. Every posting, person and
//! company here is invented.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::skills::{KeywordRules, posting_keywords, posting_skills, skills_in_posting_with};
use nv_core::*;

fn skill(name: &str, aliases: &[&str]) -> Skill {
    Skill {
        id: nv_core::skills::skill_id(name),
        name: name.into(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
        category: SkillCategory::ToolsPlatforms,
        sources: vec![SkillSource::User],
        confirmed: true,
    }
}

fn posting(company: &str, text: &str) -> Target {
    parse_posting(
        text,
        &ParseHints {
            company: Some(company.into()),
            role: Some("Applied AI Engineer".into()),
            ..ParseHints::default()
        },
    )
}

/// The port test's shape, invented: prose naming people and other companies, capitalised
/// words mid-sentence, lists of names.
const QUILLFERN: &str = "Applied AI Engineer at Quillfern

Quillfern is named after the astronomer Hester Quillon. Our founders studied the papers of \
Ambrose Talwick and Corvina Ashgrove, and we have partnered with Brightloom Labs and Vantrell \
Systems on research. Quillfern Labs builds Code review tools.

Requirements
- Shipped LLM features with RAG and embeddings over vector databases
- PyTorch for fine-tuning, and evals of model quality
- Comfortable with UI work, APIs, Systems thinking and Software design
- Python and Postgres
- Experience with Claude Code or similar agents

Nice to have
- Kafka
- Worked with Hester Quillon's open archive in Berlin, March onwards
";

fn kws(t: &Target, rules: &KeywordRules<'_>) -> Vec<String> {
    posting_keywords(t, rules)
}

#[test]
fn people_and_other_companies_named_in_prose_are_not_keywords() {
    let t = posting("Quillfern", QUILLFERN);
    let k = kws(&t, &KeywordRules::default());
    for name in [
        "Hester",
        "Quillon",
        "Ambrose",
        "Talwick",
        "Corvina",
        "Ashgrove",
        "Brightloom",
        "Vantrell",
        "Labs",
    ] {
        assert!(
            !k.iter()
                .any(|x| x.to_lowercase().contains(&name.to_lowercase())),
            "{name} in {k:?}"
        );
    }
    // Generic words, months and places are stop words, whatever their capitals.
    for stop in [
        "UI", "APIs", "Systems", "Software", "Code", "March", "Berlin",
    ] {
        assert!(!k.iter().any(|x| x == stop), "{stop} in {k:?}");
    }
    // The vocabulary gaps the port test showed are filled.
    for term in [
        "LLM",
        "RAG",
        "embeddings",
        "vector databases",
        "PyTorch",
        "fine-tuning",
        "evals",
        "Python",
        "Postgres",
        "Kafka",
    ] {
        assert!(k.iter().any(|x| x == term), "{term} not in {k:?}");
    }
}

#[test]
fn the_employers_own_name_is_not_a_keyword() {
    // An employer whose name is also a vocabulary term.
    let t = posting(
        "Snowflake",
        "Requirements\n- Snowflake and dbt pipelines\n- SQL\n",
    );
    let k = kws(&t, &KeywordRules::default());
    assert!(!k.iter().any(|x| x == "Snowflake"), "{k:?}");
    assert!(k.iter().any(|x| x == "dbt") && k.iter().any(|x| x == "SQL"));
    // Company suffixes do not hide it.
    let t = posting(
        "Snowflake, Inc.",
        "Requirements\n- Snowflake and dbt pipelines\n",
    );
    assert!(
        !kws(&t, &KeywordRules::default())
            .iter()
            .any(|x| x == "Snowflake")
    );
    // The same word at another employer is a skill.
    let t = posting("Quillfern", "Requirements\n- Snowflake and dbt pipelines\n");
    assert!(
        kws(&t, &KeywordRules::default())
            .iter()
            .any(|x| x == "Snowflake")
    );
}

#[test]
fn code_in_claude_code_is_not_a_keyword_on_its_own() {
    let t = posting("Quillfern", QUILLFERN);
    let k = kws(&t, &KeywordRules::default());
    assert!(!k.iter().any(|x| x.eq_ignore_ascii_case("code")), "{k:?}");
    assert!(!k.iter().any(|x| x == "Claude Code"), "{k:?}");
    // `Claude` the product is a vocabulary term.
    assert!(k.iter().any(|x| x == "Claude"), "{k:?}");
}

#[test]
fn a_user_skill_outside_the_vocabulary_is_found() {
    let t = posting(
        "Quillfern",
        "Requirements\n- Fernscript tooling for our build\n- Rust\n",
    );
    assert!(
        !kws(&t, &KeywordRules::default())
            .iter()
            .any(|x| x == "Fernscript")
    );
    let skills = vec![skill("Fernscript", &["fern-script"]), skill("Rust", &[])];
    let rules = KeywordRules::of_skills(&skills);
    assert!(kws(&t, &rules).iter().any(|x| x == "Fernscript"));
    let read = posting_skills(&skills, &t, &rules);
    assert_eq!(read.must.len(), 2);
    assert!(read.must.iter().all(|a| a.by.is_some()));
    // An alias of the user's skill is found too, spelled as the posting spells it.
    let t = posting("Quillfern", "Requirements\n- fern-script services\n");
    assert!(kws(&t, &rules).iter().any(|x| x == "fern-script"));
    // A proposed (unconfirmed) skill is not vocabulary: the engine never uses it.
    let proposed = vec![Skill {
        confirmed: false,
        ..skill("Fernscript", &[])
    }];
    let t = posting("Quillfern", "Requirements\n- Fernscript tooling\n");
    assert!(
        !kws(&t, &KeywordRules::of_skills(&proposed))
            .iter()
            .any(|x| x == "Fernscript")
    );
}

#[test]
fn an_ignored_word_is_not_a_keyword_and_an_extra_word_is() {
    let t = posting("Quillfern", QUILLFERN);
    let skills = vec![skill("Kafka", &[]), skill("Python", &[])];
    let rules = MatchRules {
        ignored_keywords: vec!["kafka".into(), "postgresql".into()],
        extra_keywords: vec!["model quality".into(), "agents".into()],
        ..MatchRules::default()
    };
    let r = KeywordRules::new(&skills, &rules);
    let k = kws(&t, &r);
    assert!(!k.iter().any(|x| x == "Kafka"), "{k:?}");
    // Ignoring `postgresql` ignores its accepted spelling `Postgres` too.
    assert!(!k.iter().any(|x| x == "Postgres"), "{k:?}");
    assert!(k.iter().any(|x| x == "model quality"), "{k:?}");
    assert!(k.iter().any(|x| x == "agents"), "{k:?}");
    // An ignored skill is neither had nor missing.
    let o = skills_in_posting_with(&skills, &t, &r);
    assert!(!o.have.iter().any(|h| h.skill_id == "kafka"), "{o:?}");
    assert!(!o.missing_nice.iter().any(|m| m == "Kafka"));
    // An extra word the user asks for overrides the built-in stop list.
    let ui = MatchRules {
        extra_keywords: vec!["UI".into()],
        ..MatchRules::default()
    };
    assert!(
        kws(&t, &KeywordRules::new(&[], &ui))
            .iter()
            .any(|x| x == "UI")
    );
}

#[test]
fn aliases_map_both_ways() {
    let a = AliasTable::builtin();
    for (x, y) in [
        ("Postgres", "PostgreSQL"),
        ("JS", "JavaScript"),
        ("ML", "machine learning"),
        ("LLM", "large language model"),
        ("Golang", "Go"),
        ("k8s", "Kubernetes"),
    ] {
        assert!(a.same(x, y), "{x} -> {y}");
        assert!(a.same(y, x), "{y} -> {x}");
    }
    // A posting writing the other spelling is covered by the user's skill.
    let skills = vec![skill("PostgreSQL", &[]), skill("LLM", &[])];
    let t = posting(
        "Quillfern",
        "Requirements\n- Postgres in production\n- Large language model products\n",
    );
    let read = posting_skills(&skills, &t, &KeywordRules::of_skills(&skills));
    assert_eq!(read.must.len(), 2, "{:?}", read.must);
    assert!(read.must.iter().all(|m| m.by.is_some()), "{:?}", read.must);
}

#[test]
fn the_match_sheet_reads_the_posting_as_the_score_does() {
    let ws = nv_core::demo::workspace();
    let p = ws
        .postings
        .iter()
        .find(|p| p.key.board == "fernway")
        .unwrap();
    let rules = MatchRules::default();
    let view = nv_core::facts::skills_view_for(p, &ws.view.skills, &rules, ws.now);
    let ctx =
        nv_core::rank::MatchContext::new(&ws.settings.preferences, &ws.view.skills, &rules, None);
    let (b, _, _) = nv_core::rank::breakdown_with(p, &JobFacts::default(), &ctx, ws.now);
    let had = view.must.iter().filter(|m| m.have).count();
    assert!(
        b.skills
            .note
            .starts_with(&format!("{had} of {} required", view.must.len())),
        "{} vs {view:?}",
        b.skills.note
    );
}
