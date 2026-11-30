//! The deterministic matcher, the skills overlap and the bank (ported from `engine.test.ts`
//! "matcher", "coverage keywords" and "bank"). Fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::bank::{remove_note, seed_bank, theme_for_note};
use nv_core::demo::workspace;
use nv_core::*;

fn target(text: &str) -> Target {
    parse_posting(text, &ParseHints::default())
}

fn skill(name: &str, aliases: &[&str], confirmed: bool) -> Skill {
    Skill {
        id: nv_core::skills::skill_id(name),
        name: name.into(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
        category: SkillCategory::ToolsPlatforms,
        sources: vec![SkillSource::User],
        confirmed,
    }
}

#[test]
fn matches_on_word_boundaries_only() {
    assert!(hits("we render pages", "render"));
    assert!(!hits("we surrender pages", "render"));
    assert!(hits("apis everywhere", "api"));
}

#[test]
fn counts_variants_as_covered_and_reports_gaps() {
    let kws: Vec<String> = ["PostgreSQL", "Kubernetes", "Next.js"]
        .map(String::from)
        .to_vec();
    let c = coverage(
        &kws,
        "Used Postgres and nextjs daily",
        &AliasTable::builtin(),
    );
    assert_eq!(c.covered, vec!["PostgreSQL", "Next.js"]);
    assert_eq!(c.missing, vec!["Kubernetes"]);
    assert_eq!(c.pct, 67);
    assert_eq!(coverage(&[], "anything", &AliasTable::builtin()).pct, 0);
}

#[test]
fn ranks_themes_by_trigger_hits() {
    let ws = workspace();
    let m = match_themes(
        &ws.view.bank,
        "We run Kubernetes on AWS with Terraform, Docker and a deploy pipeline. Some Kafka.",
    );
    assert_eq!(m.themes[0].id, "platform-infra");
    assert_eq!(
        m.themes[0].hits,
        vec!["kubernetes", "terraform", "aws", "deploy", "docker"]
    );
    assert!(
        m.themes
            .windows(2)
            .all(|w| w[0].hits.len() >= w[1].hits.len())
    );
    assert!(m.bullets.iter().any(|b| b.id == "bw-deploys"));
    // Bullet themes are matched themes only.
    let ids: Vec<&str> = m.themes.iter().map(|t| t.id.as_str()).collect();
    assert!(
        m.bullets
            .iter()
            .all(|b| b.themes.iter().all(|t| ids.contains(&t.as_str())))
    );
    assert!(m.cover.contains(&"cover-deploys".to_string()));
    assert_eq!(
        m.skills.get("Tools/Platforms").unwrap()[..4],
        ["Kubernetes", "Terraform", "AWS", "Docker"]
    );
    assert_eq!(match_themes(&ws.view.bank, ""), MatchResult::default());
}

#[test]
fn target_keywords_follow_the_skill_rule() {
    let mut t = target(
        "Requirements\n- Strong Golang and Postgres. Knowledge of Envoy and C++\n- Bachelor degree in Computer Science\n",
    );
    t.keywords = vec!["Event sourcing, CQRS; queues/streams".into()];
    let kws = target_keywords(&t);
    for k in [
        "Postgres",
        "C++",
        "Golang",
        "Envoy",
        "Event sourcing",
        "CQRS",
        "queues",
        "streams",
    ] {
        assert!(kws.iter().any(|x| x == k), "{k} in {kws:?}");
    }
    for not in ["Strong", "Knowledge", "Bachelor", "Computer", "Science"] {
        assert!(!kws.iter().any(|x| x == not), "{not} in {kws:?}");
    }
}

#[test]
fn the_users_skills_are_the_keyword_list() {
    let ws = workspace();
    let t = parse_posting(
        "Backend Engineer at Tessel\n\nRequirements\n- Production Golang services\n- Postgres schema design\n- Pulumi for infrastructure\n- Protocol Buffers\n\nNice to have\n- Snowflake\n- Kubernetes\n",
        &ParseHints::default(),
    );
    let o = skills_in_posting(&ws.view.skills, &t);
    let have: Vec<(&str, &str)> = o
        .have
        .iter()
        .map(|h| (h.skill_id.as_str(), h.spelled.as_str()))
        .collect();
    // Spelled as the posting spells it, in posting order.
    assert_eq!(
        have,
        vec![
            ("go", "Golang"),
            ("postgresql", "Postgres"),
            ("kubernetes", "Kubernetes")
        ]
    );
    assert!(o.missing_must.contains(&"Pulumi".to_string()), "{o:?}");
    // An unconfirmed repository skill never counts as having it.
    assert!(
        o.missing_must.contains(&"Protocol Buffers".to_string()),
        "{o:?}"
    );
    assert!(!o.have.iter().any(|h| h.skill_id == "protocol-buffers"));
    assert_eq!(o.missing_nice, vec!["Snowflake"]);
    // Domain words are not skills.
    assert!(!o.missing_must.iter().any(|k| k == "infrastructure"));
}

#[test]
fn unconfirmed_skills_never_count() {
    let t = target("Requirements\n- Axum services\n");
    let unconfirmed = vec![skill("Axum", &[], false)];
    let o = skills_in_posting(&unconfirmed, &t);
    assert!(o.have.is_empty());
    assert_eq!(o.missing_must, vec!["Axum"]);
    let o = skills_in_posting(&[skill("Axum", &[], true)], &t);
    assert_eq!(o.have.len(), 1);
    assert!(o.missing_must.is_empty());
}

#[test]
fn accepted_spellings_count_as_one_skill() {
    let skills = vec![skill("Kafka", &["Apache Kafka"], true)];
    let t = target("Requirements\n- Apache Kafka at scale\n");
    let o = skills_in_posting(&skills, &t);
    assert_eq!(o.have.len(), 1);
    assert_eq!(o.have[0].spelled, "Apache Kafka");
    assert!(o.missing_must.is_empty(), "{o:?}");
    // English-word skills keep their capitals: "go" the verb is not Go.
    let t = target("Requirements\n- Ready to go the extra mile\n");
    assert!(
        skills_in_posting(&[skill("Go", &[], true)], &t)
            .have
            .is_empty()
    );
    // Odd text.
    let o = skills_in_posting(&skills, &target(""));
    assert_eq!(o, SkillOverlap::default());
}

#[test]
fn seeds_a_theme_per_note_and_is_idempotent() {
    let ws = workspace();
    let seeded = seed_bank(&Bank::default(), &ws.view.notes);
    let ids: Vec<&str> = seeded.themes.iter().map(|t| t.id.as_str()).collect();
    assert!(ids.contains(&"tidewatch"));
    assert_eq!(ids.len(), ws.view.notes.len());
    assert_eq!(seed_bank(&seeded, &ws.view.notes), seeded);
    // Every verified bullet is banked once; the (verify) one never is.
    let verified: usize = ws
        .view
        .notes
        .iter()
        .map(|n| n.bullets.iter().filter(|b| b.verified).count())
        .sum();
    assert_eq!(seeded.bullets.len(), verified);
    assert!(!seeded.bullets.iter().any(|b| b.id == "bw-oncall"));
    let tw = theme_for_note(ws.view.note("tidewatch").unwrap());
    assert!(tw.triggers.contains(&"rust".to_string()));
    assert_eq!(tw.projects, vec!["tidewatch"]);
    // Seeding the demo bank adds note themes but keeps hand-made ones and the banked bullets.
    let grown = seed_bank(&ws.view.bank, &ws.view.notes);
    assert!(grown.themes.iter().any(|t| t.id == "platform-infra"));
    // The demo bank holds every verified bullet but `hm-web`.
    assert_eq!(grown.bullets.len(), ws.view.bank.bullets.len() + 1);
    assert!(grown.bullets.iter().any(|b| b.id == "hm-web"));
}

#[test]
fn removing_a_note_removes_its_material() {
    let ws = workspace();
    let bank = seed_bank(&ws.view.bank, &ws.view.notes);
    let gone = remove_note(&bank, "harbor-map");
    assert!(!gone.themes.iter().any(|t| t.id == "harbor-map"));
    // `mobile` named only harbor-map.
    assert!(!gone.themes.iter().any(|t| t.id == "mobile"));
    assert!(!gone.bullets.iter().any(|b| b.project == "harbor-map"));
    assert!(
        gone.bullets
            .iter()
            .all(|b| !b.themes.iter().any(|t| t == "mobile"))
    );
    assert!(!gone.skills.contains_key("harbor-map"));
    assert!(gone.themes.iter().any(|t| t.id == "frontend-web"));
}

#[test]
fn harvests_shipped_bullets_once() {
    let ws = workspace();
    let mut v = ws.versions[0].clone();
    v.covered = vec!["Kubernetes".into(), "Rust".into(), "Kafka".into()];
    // A bullet the bank has never seen, as an approved gap bullet would be.
    v.doc.experience[0].bullets.push(ResumeBullet {
        id: "gap-1".into(),
        text: "Ran **Kafka** consumer upgrades across 12 clusters with no lost events.".into(),
        note_id: "brightwater".into(),
        bank_id: None,
    });
    let (first, added) = harvest(&ws.view.bank, &v);
    assert_eq!(added, vec!["brightwater-ran-kafka-consumer"]);
    let new = first.bullets.iter().find(|b| b.id == added[0]).unwrap();
    assert_eq!(new.source, v.id);
    assert_eq!(new.keywords, vec!["Kafka"]);
    assert!(new.themes.contains(&"streaming-data".to_string()));
    let (again, added_again) = harvest(&first, &v);
    assert!(added_again.is_empty());
    assert_eq!(again.bullets.len(), first.bullets.len());
    // Existing bullets learn the keywords they covered.
    let deploys = first.bullets.iter().find(|b| b.id == "bw-deploys").unwrap();
    assert!(deploys.keywords.contains(&"Kubernetes".to_string()));
}
