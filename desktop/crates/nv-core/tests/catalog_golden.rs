//! Golden scores (round 3, §4.2 "Same numbers"): every demo posting (the eight feed postings and
//! the 63 catalog postings) scored under four preference sets and two clocks, with the default
//! `MatchRules` and no known experience. It must never change unless `SCORER_VERSION` does.
//! Recorded from the round-2 `rank`; regenerated on purpose in round 4 (`SCORER_VERSION` 2: the
//! new weights and level part, skills by required coverage, the country, experience and level
//! rule-outs, the keyword rule).
//!
//! Regenerate (only with a scorer version bump): `NV_GOLDEN_PRINT=1 cargo test -p nv-core
//! --features demo --test catalog_golden -- --nocapture`, and paste the printed table.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::rank::hard_rule;
use nv_core::*;

fn skill(name: &str) -> Skill {
    Skill {
        id: nv_core::skills::skill_id(name),
        name: name.into(),
        aliases: Vec::new(),
        category: SkillCategory::ToolsPlatforms,
        sources: vec![SkillSource::Resume],
        confirmed: true,
    }
}

/// (name, preferences, skills).
fn prefs_sets() -> Vec<(&'static str, Preferences, Vec<Skill>)> {
    let ws = nv_core::demo::workspace();
    let demo = ws.settings.preferences.clone();
    let designer = Preferences {
        roles: vec!["Senior Product Designer".into(), "Design Lead".into()],
        locations: vec!["Lisbon".into()],
        work_modes: vec![WorkMode::Remote, WorkMode::Hybrid],
        ..Preferences::default()
    };
    let strict = Preferences {
        roles: vec!["Staff Engineer".into(), "Backend Engineer".into()],
        locations: vec!["Berlin, Germany".into(), "London".into()],
        work_modes: Vec::new(),
        relocate: true,
        salary_min: Some(170_000),
        currency: Currency::Usd,
        needs_sponsorship: true,
        ..Preferences::default()
    };
    let onsite = Preferences {
        roles: vec!["Platform Engineer".into()],
        locations: vec!["Seattle, WA".into()],
        work_modes: vec![WorkMode::Onsite],
        ..Preferences::default()
    };
    let designer_skills = ["Figma", "Prototyping", "Design systems", "Accessibility"]
        .map(skill)
        .to_vec();
    let backend_skills = ["Rust", "Go", "PostgreSQL", "Kafka", "Kubernetes", "AWS"]
        .map(skill)
        .to_vec();
    vec![
        ("demo", demo, ws.view.skills.clone()),
        ("designer", designer, designer_skills),
        ("strict", strict, backend_skills.clone()),
        ("onsite", onsite, backend_skills),
    ]
}

fn postings() -> Vec<Posting> {
    let ws = nv_core::demo::workspace();
    ws.postings.iter().chain(&ws.catalog).cloned().collect()
}

fn clocks() -> Vec<(&'static str, Timestamp)> {
    let now = nv_core::demo::demo_now();
    vec![("now", now), ("later", now.add_secs(5 * 86_400 + 3_600))]
}

/// One line per (preferences, clock, posting): the score and fit `rank` gives it alone, or the
/// hard rule it fails; then the order `rank` gives the whole set.
fn table() -> String {
    let mut out = String::new();
    let all = postings();
    for (pname, prefs, skills) in prefs_sets() {
        for (cname, now) in clocks() {
            for p in &all {
                let line = match hard_rule(p, &prefs) {
                    Some(rule) => format!("{pname}|{cname}|{}|ruled {rule:?}", p.key),
                    None => {
                        let r = rank(std::slice::from_ref(p), &prefs, &skills, now);
                        let r = &r[0];
                        format!(
                            "{pname}|{cname}|{}|{:.2}|{}|{}",
                            p.key,
                            r.score,
                            r.fit,
                            r.reasons.join(",")
                        )
                    }
                };
                out.push_str(&line);
                out.push('\n');
            }
            let order: Vec<String> = rank(&all, &prefs, &skills, now)
                .iter()
                .map(|r| r.posting.key.id.clone())
                .collect();
            out.push_str(&format!("{pname}|{cname}|order|{}\n", order.join(" ")));
        }
    }
    out
}

const GOLDEN: &str = include_str!("catalog_golden.txt");

#[test]
fn rank_scores_are_unchanged() {
    let now = table();
    if std::env::var_os("NV_GOLDEN_PRINT").is_some() {
        eprintln!("{now}");
        return;
    }
    let want: Vec<&str> = GOLDEN.lines().filter(|l| !l.is_empty()).collect();
    let got: Vec<&str> = now.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(got.len(), want.len(), "line count");
    for (g, w) in got.iter().zip(&want) {
        assert_eq!(g, w);
    }
}

/// The catalog's scorer gives every row the same score, fit and reasons as `rank` does for the
/// same posting, under every preference set and clock; hard-rule rows keep their rule.
#[test]
fn score_all_and_breakdown_match_the_golden_table() {
    let all = postings();
    let want: Vec<&str> = GOLDEN.lines().filter(|l| !l.is_empty()).collect();
    let mut i = 0;
    for (pname, prefs, skills) in prefs_sets() {
        for (cname, now) in clocks() {
            let facts: Vec<JobFacts> = all
                .iter()
                .map(|p| {
                    let t = parse_posting(&p.description, &ParseHints::default());
                    nv_core::facts::derive(p, &t)
                })
                .collect();
            let rows: Vec<nv_core::rank::ScoreInput<'_>> = all
                .iter()
                .zip(&facts)
                .map(|(posting, facts)| nv_core::rank::ScoreInput { posting, facts })
                .collect();
            let scores = nv_core::rank::score_all(&rows, &prefs, &skills, now);
            assert_eq!(scores.len(), all.len());
            for (p, s) in all.iter().zip(&scores) {
                let line = match s.hard_rule {
                    Some(rule) => format!("{pname}|{cname}|{}|ruled {rule:?}", p.key),
                    None => format!(
                        "{pname}|{cname}|{}|{:.2}|{}|{}",
                        p.key,
                        s.score,
                        s.fit,
                        s.reasons.join(",")
                    ),
                };
                assert_eq!(line, want[i]);
                assert_eq!(s.key, p.key);
                // The breakdown adds up to the score (round 4: level is a part like the others).
                let b = &s.breakdown;
                if s.hard_rule.is_none() {
                    let sum = b.title.points
                        + b.skills.points
                        + b.mode.points
                        + b.location.points
                        + b.level.points
                        + b.freshness.points
                        + b.base;
                    // `total` is the sum rounded to cents, exactly the stored score.
                    assert!(
                        (sum - b.total).abs() <= 0.005 + 1e-9,
                        "{}: {sum} vs {}",
                        p.key,
                        b.total
                    );
                    assert_eq!(b.total, s.score, "{}", p.key);
                    let maxes = b.title.max
                        + b.skills.max
                        + b.mode.max
                        + b.location.max
                        + b.level.max
                        + b.freshness.max
                        + b.base;
                    assert!((maxes - 100.0).abs() < 1e-9, "{maxes}");
                    assert!((0.0..=b.level.max).contains(&b.level.points));
                    assert_eq!(b.fit, s.fit);
                    assert_eq!(b.scored_at, now);
                }
                i += 1;
            }
            // The order line.
            i += 1;
        }
    }
    assert_eq!(i, want.len());
}
