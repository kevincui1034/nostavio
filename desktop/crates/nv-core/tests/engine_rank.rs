//! Ranking (ported from `src/lib/jobs/rank.test.ts`). The keyword part scores against the
//! user's confirmed skills; every posting is direct-apply; there is no 30-result cap.
//! Fictional postings only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicUsize, Ordering};

use nv_core::rank::{HardRule, hard_rule, keyword_label, refuses_sponsorship, title_match};
use nv_core::*;

fn now() -> Timestamp {
    Timestamp::parse("2026-11-16T12:00:00Z").unwrap()
}

static N: AtomicUsize = AtomicUsize::new(0);

/// A posting like `rank.test.ts`'s `job()`: a Product Designer in Lisbon, two days old.
fn job(f: impl FnOnce(&mut Posting)) -> Posting {
    let n = N.fetch_add(1, Ordering::SeqCst) + 1;
    let mut p = Posting {
        key: PostingKey::new(Portal::Greenhouse, "board", format!("{n}")),
        company: format!("Company {n}"),
        role: "Product Designer".into(),
        location: "Lisbon, Portugal".into(),
        posted: Some(now().add_secs(-48 * 3600)),
        url: format!("https://boards.greenhouse.io/board/jobs/{n}"),
        fetched_at: now(),
        ..Posting::default()
    };
    f(&mut p);
    p
}

fn with_id(id: &str) -> impl FnOnce(&mut Posting) + '_ {
    move |p| p.key = PostingKey::new(Portal::Greenhouse, "board", id)
}

fn skill(name: &str, confirmed: bool) -> Skill {
    Skill {
        id: nv_core::skills::skill_id(name),
        name: name.into(),
        aliases: Vec::new(),
        category: SkillCategory::ToolsPlatforms,
        sources: vec![SkillSource::Resume],
        confirmed,
    }
}

/// A designer's confirmed skills (the stand-in for the old resume keyword list).
fn skills() -> Vec<Skill> {
    vec![
        skill("Figma", true),
        skill("Prototyping", true),
        skill("Design systems", true),
        skill("Accessibility", true),
        skill("Usability testing", true),
        skill("Framer", false),
    ]
}

fn base() -> Preferences {
    Preferences {
        roles: vec!["Senior Product Designer".into(), "Design Lead".into()],
        locations: vec!["Lisbon".into()],
        work_modes: vec![WorkMode::Remote, WorkMode::Hybrid],
        ..Preferences::default()
    }
}

fn ids(r: &[RankedPosting]) -> Vec<String> {
    r.iter().map(|x| x.posting.key.id.clone()).collect()
}

#[test]
fn labels() {
    assert_eq!(keyword_label("design systems"), "Design systems");
    assert_eq!(keyword_label("b2b"), "B2B");
    assert_eq!(keyword_label("figma"), "Figma");
}

#[test]
fn wrong_work_mode_only_when_the_posting_states_one() {
    let b = base();
    assert_eq!(
        hard_rule(&job(|p| p.work_mode = Some(WorkMode::Onsite)), &b),
        Some(HardRule::Mode)
    );
    assert_eq!(
        hard_rule(&job(|p| p.work_mode = Some(WorkMode::Remote)), &b),
        None
    );
    assert_eq!(hard_rule(&job(|_| {}), &b), None);
    assert_eq!(
        hard_rule(
            &job(|p| p.work_mode = Some(WorkMode::Onsite)),
            &Preferences::default()
        ),
        None
    );
    // Stated in the location words rather than the field.
    assert_eq!(
        hard_rule(&job(|p| p.location = "On-site, Porto".into()), &b),
        Some(HardRule::Mode)
    );
}

#[test]
fn sponsorship_needed_but_the_text_refuses_it() {
    let needs = Preferences {
        needs_sponsorship: true,
        ..base()
    };
    for text in [
        "We do not offer visa sponsorship.",
        "Unfortunately we cannot provide sponsorship for this role.",
        "Sponsorship is not available.",
        "Candidates must be able to work without sponsorship.",
        "No visa sponsorship.",
        "We are unable to sponsor visas.",
    ] {
        assert!(refuses_sponsorship(text), "{text}");
        let p = job(|p| p.description = text.into());
        assert_eq!(hard_rule(&p, &needs), Some(HardRule::Sponsorship), "{text}");
        assert_eq!(hard_rule(&p, &base()), None, "{text}");
    }
    for text in [
        "We offer visa sponsorship.",
        "Sponsorship available for the right candidate.",
        "",
    ] {
        assert!(!refuses_sponsorship(text), "{text}");
        assert_eq!(
            hard_rule(&job(|p| p.description = text.into()), &needs),
            None
        );
    }
}

#[test]
fn salary_stated_and_below_the_minimum_same_currency_only() {
    let p = Preferences {
        salary_min: Some(70_000),
        currency: Currency::Eur,
        ..base()
    };
    let comp = |low: Option<u64>, high: Option<u64>, c: Currency| {
        job(move |j| {
            j.comp = Some(Comp {
                display: String::new(),
                low,
                high,
                currency: Some(c),
            })
        })
    };
    assert_eq!(
        hard_rule(&comp(None, Some(65_000), Currency::Eur), &p),
        Some(HardRule::Salary)
    );
    assert_eq!(
        hard_rule(&comp(None, Some(70_000), Currency::Eur), &p),
        None
    );
    assert_eq!(
        hard_rule(&comp(Some(60_000), Some(90_000), Currency::Eur), &p),
        None
    );
    assert_eq!(
        hard_rule(&comp(None, Some(65_000), Currency::Usd), &p),
        None
    );
    assert_eq!(hard_rule(&job(|_| {}), &p), None);
    assert_eq!(
        hard_rule(
            &comp(None, Some(65_000), Currency::Eur),
            &Preferences {
                salary_min: None,
                ..p.clone()
            }
        ),
        None
    );
    // Numbers read from the display form, or from a range in the description.
    let shown = job(|j| {
        j.comp = Some(Comp {
            display: "€55K – €65K".into(),
            ..Comp::default()
        })
    });
    assert_eq!(hard_rule(&shown, &p), Some(HardRule::Salary));
    let described = job(|j| j.description = "Pay: €50,000 - €60,000 per year.".into());
    assert_eq!(hard_rule(&described, &p), Some(HardRule::Salary));
}

#[test]
fn rank_drops_everything_failing_a_rule() {
    let out = rank(
        &[
            job(|p| p.work_mode = Some(WorkMode::Onsite)),
            job(with_id("keep")),
        ],
        &base(),
        &skills(),
        now(),
    );
    assert_eq!(ids(&out), vec!["keep"]);
}

#[test]
fn title_match_exact_contained_all_words_some_words() {
    let r = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let senior = r(&["Senior Product Designer"]);
    assert_eq!(title_match("Senior Product Designer", &senior), 1.0);
    assert_eq!(title_match("senior product-designer", &senior), 1.0);
    assert_eq!(
        title_match("Senior Product Designer, Platform", &senior),
        0.9
    );
    assert_eq!(title_match("Product Designer (Senior)", &senior), 0.8);
    assert!(title_match("Product Designer", &senior) < 0.8);
    assert!(title_match("Product Designer", &senior) > 0.0);
    assert_eq!(title_match("Accountant", &senior), 0.0);
    assert_eq!(title_match("Anything", &[]), 0.0);
    assert_eq!(
        title_match("Design Lead", &r(&["Data Analyst", "Design Lead"])),
        1.0
    );
}

#[test]
fn title_match_is_the_strongest_signal() {
    let out = rank(
        &[
            job(|p| {
                p.key.id = "weak".into();
                p.role = "Marketing Manager".into();
                p.work_mode = Some(WorkMode::Remote);
                p.posted = Some(now().add_secs(-2 * 3600));
                p.description = "Design systems, Figma, prototyping and accessibility".into();
            }),
            job(|p| {
                p.key.id = "strong".into();
                p.role = "Senior Product Designer".into();
            }),
        ],
        &base(),
        &skills(),
        now(),
    );
    assert_eq!(ids(&out), vec!["strong", "weak"]);
    assert!(out[0].fit > out[1].fit);
    assert!(out[0].reasons.contains(&"Title match".to_string()));
}

#[test]
fn fit_is_1_to_4_reasons_at_most_three_best_first() {
    let out = rank(
        &[
            job(|p| {
                p.key.id = "best".into();
                p.role = "Design Lead".into();
                p.work_mode = Some(WorkMode::Remote);
                p.posted = Some(now().add_secs(-3 * 3600));
                p.description = "Design systems, Figma, prototyping and accessibility.".into();
            }),
            job(|p| {
                p.key.id = "mid".into();
                p.work_mode = Some(WorkMode::Hybrid);
            }),
            job(|p| {
                p.key.id = "low".into();
                p.role = "Office Manager".into();
                p.location = "Paris".into();
                p.posted = Some(now().add_secs(-400 * 3600));
            }),
        ],
        &base(),
        &skills(),
        now(),
    );
    assert_eq!(ids(&out), vec!["best", "mid", "low"]);
    assert_eq!(out[0].fit, 4);
    assert_eq!(out[2].fit, 1);
    for j in &out {
        assert!((1..=4).contains(&j.fit));
        assert!(j.reasons.len() <= 3);
    }
    // Title, mode, then the user's own skill names as the posting orders them.
    assert_eq!(
        out[0].reasons,
        vec!["Title match", "Remote", "Design systems"]
    );
    assert_eq!(out[0].score, 100.0);
    let have: Vec<&str> = out[0]
        .overlap
        .have
        .iter()
        .map(|h| h.skill_id.as_str())
        .collect();
    assert_eq!(
        have,
        vec!["design-systems", "figma", "prototyping", "accessibility"]
    );
    assert_eq!(out[0].age_days, Some(0));
    assert_eq!(out[2].age_days, Some(16));
}

#[test]
fn only_confirmed_skills_score() {
    let mk = |id: &str, desc: &str| {
        let (id, desc) = (id.to_string(), desc.to_string());
        job(move |p| {
            p.key.id = id;
            p.description = desc;
        })
    };
    let confirmed = mk("confirmed", "Figma and prototyping");
    let unconfirmed = mk("unconfirmed", "Framer and Framer motion");
    let out = rank(&[confirmed, unconfirmed], &base(), &skills(), now());
    let get = |id: &str| out.iter().find(|r| r.posting.key.id == id).unwrap();
    assert_eq!(get("confirmed").overlap.have.len(), 2);
    assert!(get("unconfirmed").overlap.have.is_empty());
    assert!(get("confirmed").score > get("unconfirmed").score);
    assert!(!get("unconfirmed").reasons.iter().any(|r| r == "Framer"));
}

#[test]
fn duplicates_by_key_and_by_title_and_company() {
    let by_key = rank(
        &[
            job(|p| {
                p.key.id = "same".into();
                p.company = "Fernway".into();
                p.role = "Design Lead".into();
            }),
            job(|p| {
                p.key.id = "same".into();
                p.company = "Other".into();
            }),
        ],
        &base(),
        &skills(),
        now(),
    );
    assert_eq!(ids(&by_key), vec!["same"]);
    let pair = |id: &str, company: &str, title: &str| {
        let (id, company, title) = (id.to_string(), company.to_string(), title.to_string());
        job(move |p| {
            p.key.id = id;
            p.company = company;
            p.role = title;
        })
    };
    let by_pair = rank(
        &[
            pair("a", "Fernway", "Design Lead"),
            pair("c", "fernway", "design-lead"),
            pair("d", "Fernway", "Design Lead, Platform"),
            pair("e", "Tessel", "Design Lead"),
        ],
        &base(),
        &skills(),
        now(),
    );
    assert_eq!(by_pair.len(), 3);
    let got = ids(&by_pair);
    assert_eq!(got.iter().filter(|i| *i == "a" || *i == "c").count(), 1);
    assert!(got.contains(&"d".to_string()));
    assert!(got.contains(&"e".to_string()));
}

#[test]
fn a_duplicate_keeps_its_best_scoring_copy() {
    let worse = job(|p| {
        p.key.id = "x".into();
        p.company = "Fernway".into();
        p.role = "Design Lead".into();
        p.posted = Some(now().add_secs(-300 * 3600));
    });
    let better = job(|p| {
        p.key.id = "y".into();
        p.company = "Fernway".into();
        p.role = "Design Lead".into();
        p.posted = Some(now().add_secs(-3600));
    });
    assert_eq!(
        ids(&rank(&[worse, better], &base(), &skills(), now())),
        vec!["y"]
    );
}

#[test]
fn no_thirty_result_cap() {
    let many: Vec<Posting> = (0..80)
        .map(|i| {
            job(|p| {
                p.key.id = format!("m{i}");
                p.role = if i % 2 == 1 {
                    "Design Lead".into()
                } else {
                    "Product Designer".into()
                };
            })
        })
        .collect();
    assert_eq!(rank(&many, &base(), &skills(), now()).len(), 80);
}

#[test]
fn deterministic_and_pure() {
    let titles = ["Design Lead", "Product Designer", "UX Designer"];
    let list: Vec<Posting> = (0..12)
        .map(|i| {
            job(|p| {
                p.key.id = format!("p{i}");
                p.role = titles[i % 3].into();
                p.posted = Some(now().add_secs(-(i as i64) * 7 * 3600));
            })
        })
        .collect();
    let copy = list.clone();
    let mut reversed = list.clone();
    reversed.reverse();
    let a = rank(&list, &base(), &skills(), now());
    assert_eq!(a, rank(&reversed, &base(), &skills(), now()));
    assert_eq!(list, copy);
    // Sorted by fit, then score.
    assert!(
        a.windows(2)
            .all(|w| (w[0].fit, w[0].score) >= (w[1].fit, w[1].score))
    );
}

#[test]
fn maps_the_posting_through() {
    let p = job(|p| {
        p.key.id = "f".into();
        p.work_mode = Some(WorkMode::Hybrid);
        p.apply_url = "https://boards.greenhouse.io/board/jobs/f#app".into();
        p.comp = Some(Comp {
            display: "€72K".into(),
            ..Comp::default()
        });
    });
    let out = rank(std::slice::from_ref(&p), &base(), &skills(), now());
    assert_eq!(out[0].posting, p);
}

#[test]
fn demo_postings_rank_against_demo_skills() {
    let ws = nv_core::demo::workspace();
    let out = rank(
        &ws.postings,
        &ws.settings.preferences,
        &ws.view.skills,
        ws.now,
    );
    // The on-site posting fails the work-mode rule.
    assert!(!out.iter().any(|r| r.posting.key.board == "pinecrest"));
    // Round 4 (D4): the demo user is authorised in the United States and Germany, so the
    // Berlin posting stays; authorised in the United States alone, it is ruled out.
    assert_eq!(out.len(), ws.postings.len() - 1);
    let fernway = out
        .iter()
        .find(|r| r.posting.key.board == "fernway")
        .unwrap();
    assert_eq!(fernway.fit, 4);
    assert_eq!(fernway.reasons, vec!["Title match", "Remote", "Kubernetes"]);
    assert!(fernway.overlap.missing_must.contains(&"Pulumi".to_string()));
    let halden = out
        .iter()
        .find(|r| r.posting.key.board == "halden")
        .unwrap();
    assert!(
        halden
            .flags
            .iter()
            .any(|f| f.kind == PostingFlagKind::Country)
    );
    let halden = &halden.posting;
    let us_only = Preferences {
        authorized_in: vec!["United States".into()],
        ..ws.settings.preferences.clone()
    };
    assert_eq!(
        nv_core::rank::hard_rule_noted(halden, &JobFacts::default(), &us_only),
        Some((
            HardRule::Country,
            "In Germany, where you are not authorised".to_string()
        ))
    );
    let t = nv_core::facts::target_of(halden, ws.now);
    assert!(t.flags.iter().any(|f| f.kind == PostingFlagKind::Country));
}
