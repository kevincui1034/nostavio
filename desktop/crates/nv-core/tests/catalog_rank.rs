//! The catalog's scorer (round 3, §4.2): hard-rule rows kept with a note, duplicates, the level
//! line, freshness buckets and the stability rule. Fictional postings only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::rank::{
    MatchContext, ScoreInput, breakdown, breakdown_with, freshness_bucket, hard_rule_noted,
    needs_rescore, rank_sig, score_all,
};
use nv_core::*;

fn now() -> Timestamp {
    Timestamp::parse("2026-11-20T09:00:00Z").unwrap()
}

fn job(id: &str, f: impl FnOnce(&mut Posting)) -> Posting {
    let mut p = Posting {
        key: PostingKey::new(Portal::Greenhouse, "wrenfield", id),
        company: "Wrenfield".into(),
        role: "Platform Engineer".into(),
        location: "Remote (US)".into(),
        work_mode: Some(WorkMode::Remote),
        posted: Some(now().add_secs(-30 * 3600)),
        description: "We run Kubernetes and Terraform.\n\nRequirements\n- 5+ years with Go".into(),
        ..Posting::default()
    };
    f(&mut p);
    p
}

fn prefs() -> Preferences {
    Preferences {
        roles: vec!["Senior Platform Engineer".into()],
        locations: vec!["Seattle, WA".into()],
        work_modes: vec![WorkMode::Remote],
        salary_min: Some(150_000),
        currency: Currency::Usd,
        needs_sponsorship: true,
        ..Preferences::default()
    }
}

fn skills() -> Vec<Skill> {
    ["Kubernetes", "Go"]
        .iter()
        .map(|n| Skill {
            id: nv_core::skills::skill_id(n),
            name: n.to_string(),
            aliases: Vec::new(),
            category: SkillCategory::ToolsPlatforms,
            sources: vec![SkillSource::Resume],
            confirmed: true,
        })
        .collect()
}

fn score(postings: &[Posting]) -> Vec<nv_core::rank::JobScore> {
    let facts = JobFacts::default();
    let rows: Vec<ScoreInput<'_>> = postings
        .iter()
        .map(|posting| ScoreInput {
            posting,
            facts: &facts,
        })
        .collect();
    score_all(&rows, &prefs(), &skills(), now())
}

#[test]
fn hard_rule_rows_are_kept_with_a_short_note() {
    let onsite = job("1", |p| p.work_mode = Some(WorkMode::Onsite));
    let refuses = job("2", |p| {
        p.description.push_str("\nWe do not sponsor visas.");
    });
    let low = job("3", |p| {
        p.comp = Some(Comp {
            display: "$90K – $120K".into(),
            low: Some(90_000),
            high: Some(120_000),
            currency: Some(Currency::Usd),
        })
    });
    let fine = job("4", |_| {});
    let all = [onsite, refuses, low, fine];
    let f = JobFacts::default();
    let notes: Vec<Option<(HardRule, String)>> = all
        .iter()
        .map(|p| hard_rule_noted(p, &f, &prefs()))
        .collect();
    assert_eq!(
        notes,
        vec![
            Some((HardRule::Mode, "On-site only".to_string())),
            Some((HardRule::Sponsorship, "No sponsorship".to_string())),
            Some((
                HardRule::Salary,
                "Top of range below your minimum".to_string()
            )),
            None,
        ]
    );
    let scores = score(&all);
    assert_eq!(scores.len(), 4, "nothing is dropped");
    assert_eq!(scores[0].hard_rule, Some(HardRule::Mode));
    assert_eq!(scores[0].hard_note, "On-site only");
    assert!(scores[0].score > 0.0, "a ruled-out row is still scored");
    assert_eq!(scores[3].hard_rule, None);
    assert_eq!(scores[3].hard_note, "");
    // `rank` drops the same three.
    let ranked = rank(&all, &prefs(), &skills(), now());
    assert_eq!(ranked.len(), 1);
    assert_eq!(ranked[0].posting.key.id, "4");
    assert_eq!(ranked[0].score, scores[3].score);
}

#[test]
fn duplicates_point_at_the_best_ranked_copy() {
    // Same role, company and place (spelled differently): one group.
    let a = job("10", |p| p.posted = Some(now().add_secs(-200 * 3600)));
    let b = job("11", |p| p.role = "Platform  engineer".into());
    let c = job("12", |p| p.location = "remote (us)".into());
    // Another place: its own group.
    let d = job("13", |p| p.location = "Denver, CO".into());
    // An eligible copy beats a better-scored ruled-out one.
    let e = job("14", |p| {
        p.role = "Data Engineer".into();
        p.location = "Denver, CO".into();
        p.work_mode = Some(WorkMode::Onsite);
        p.posted = Some(now());
    });
    let f = job("15", |p| {
        p.role = "Data Engineer".into();
        p.location = "Denver, CO".into();
        p.work_mode = None;
        p.posted = Some(now().add_secs(-300 * 3600));
        p.description = "Data work.".into();
    });
    let scores = score(&[a, b, c, d, e, f]);
    // b and c are fresher than a: one of them is canonical, by score then key.
    let canon = scores[1].key.clone();
    assert_eq!(scores[1].dup_of, None);
    assert_eq!(scores[0].dup_of.as_ref(), Some(&canon));
    assert_eq!(scores[2].dup_of.as_ref(), Some(&canon));
    assert_eq!(scores[3].dup_of, None);
    assert_eq!(scores[4].hard_rule, Some(HardRule::Mode));
    assert!(scores[4].score > scores[5].score);
    assert_eq!(scores[4].dup_of.as_ref(), Some(&scores[5].key));
    assert_eq!(scores[5].dup_of, None);
}

/// Round 4 replaces the round-3 level line (the title's x0.75 penalty reported, never added):
/// `level` is now a part of its own, and every part plus `base` sums to the total.
#[test]
fn the_breakdown_lists_every_part_and_sums_to_the_total() {
    let p = job("20", |_| {});
    let facts = JobFacts {
        seniority: Some(Seniority::Mid),
        ..JobFacts::default()
    };
    let (b, reasons, overlap) = breakdown(&p, &facts, &prefs(), &skills(), now());
    // "Platform Engineer" for "Senior Platform Engineer": 0.8 x 0.75 = 0.6 of 40.
    assert!((b.title.points - 24.0).abs() < 1e-9, "{}", b.title.points);
    assert_eq!(b.title.max, 40.0);
    assert_eq!(b.title.note, "Close title; Senior asked, not in the title");
    // The posting reads Senior (5+ years, the title silent); no level is known for the user.
    assert_eq!((b.level.points, b.level.max), (10.0, 10.0));
    assert_eq!(b.level.note, "Senior; any level");
    let sum = b.title.points
        + b.skills.points
        + b.mode.points
        + b.location.points
        + b.level.points
        + b.freshness.points
        + b.base;
    assert!((sum - b.total).abs() <= 0.005 + 1e-9);
    // Go is required (and had); Kubernetes and Terraform are named outside the requirements.
    assert_eq!(b.skills.note, "1 of 1 required, 1 of 2 preferred");
    assert_eq!((b.skills.points, b.skills.max), (20.0, 20.0));
    assert_eq!(b.mode.note, "Remote");
    assert_eq!(b.location.note, "Remote");
    assert_eq!(b.freshness.note, "Posted 1d ago");
    assert_eq!(b.base, 5.0);
    assert_eq!(b.scored_at, now());
    assert_eq!(overlap.have.len(), 2);
    assert!(reasons.contains(&"Remote".to_string()));
    let exact = job("21", |p| p.role = "Senior Platform Engineer".into());
    let mut wants = prefs();
    wants.levels = vec![Seniority::Senior];
    let rules = MatchRules::default();
    let ctx = MatchContext::new(&wants, &[], &rules, None);
    let (b, _, _) = breakdown_with(&exact, &JobFacts::default(), &ctx, now());
    assert_eq!(b.level.points, 10.0);
    assert_eq!(b.level.note, "Senior, a level you want");
    assert_eq!(b.title.note, "Exact title");
    wants.levels = vec![Seniority::Mid];
    let ctx = MatchContext::new(&wants, &[], &rules, None);
    let (b, _, _) = breakdown_with(&exact, &JobFacts::default(), &ctx, now());
    assert_eq!(b.level.points, 5.0);
    assert_eq!(b.level.note, "Senior, one level from yours");
}

#[test]
fn freshness_buckets_at_24_72_and_168_hours() {
    let h = |hours: i64| Some(now().add_secs(-hours * 3600));
    assert_eq!(freshness_bucket(h(0), now()), 0);
    assert_eq!(freshness_bucket(h(24), now()), 0);
    assert_eq!(freshness_bucket(h(25), now()), 1);
    assert_eq!(freshness_bucket(h(72), now()), 1);
    assert_eq!(freshness_bucket(h(73), now()), 2);
    assert_eq!(freshness_bucket(h(168), now()), 2);
    assert_eq!(freshness_bucket(h(169), now()), 3);
    assert_eq!(freshness_bucket(None, now()), 3);
    // A posting dated in the future counts as new.
    assert_eq!(freshness_bucket(h(-5), now()), 0);
}

#[test]
fn rescore_only_on_content_signature_or_bucket_change() {
    let sig = rank_sig(&prefs(), &skills());
    let posted = Some(now().add_secs(-10 * 3600));
    let scored = Some(now());
    // Same everything, an hour later: kept.
    let later = now().add_secs(3600);
    assert!(!needs_rescore(false, &sig, &sig, posted, scored, later));
    // Crossing 24 h: rescored.
    let next_day = now().add_secs(15 * 3600);
    assert!(needs_rescore(false, &sig, &sig, posted, scored, next_day));
    // Content changed, or the signature changed, or never scored.
    assert!(needs_rescore(true, &sig, &sig, posted, scored, later));
    assert!(needs_rescore(false, "old", &sig, posted, scored, later));
    assert!(needs_rescore(false, &sig, &sig, posted, None, later));
    // No date: the bucket never changes.
    assert!(!needs_rescore(
        false,
        &sig,
        &sig,
        None,
        scored,
        now().add_secs(90 * 86_400)
    ));
    // The signature follows preferences and confirmed skills only.
    let mut p2 = prefs();
    p2.relocate = true;
    assert_ne!(rank_sig(&p2, &skills()), sig);
    let mut s2 = skills();
    s2.push(Skill {
        confirmed: false,
        ..s2[0].clone()
    });
    s2[2].id = "unconfirmed".into();
    assert_eq!(rank_sig(&prefs(), &s2), sig);
}

#[test]
fn score_all_is_deterministic_and_keeps_input_order() {
    let all: Vec<Posting> = (0..12)
        .map(|i| {
            job(&format!("{}", 100 + i), |p| {
                p.role = format!("Platform Engineer {}", i % 4)
            })
        })
        .collect();
    let a = score(&all);
    let b = score(&all);
    assert_eq!(a, b);
    assert!(a.iter().zip(&all).all(|(s, p)| s.key == p.key));
    assert_eq!(a.iter().filter(|s| s.dup_of.is_none()).count(), 4);
}
