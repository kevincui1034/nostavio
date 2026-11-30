//! Round 4 (`nostavio-port-fixes.md` §3.2, §3.3, D2 to D4): the score and the rule-outs pinned
//! on three fictional personas (a new graduate, a mid-level engineer, a staff engineer) and a
//! handful of fictional postings. Every person, employer and place name here is invented.
//!
//! The table (`TABLE`) is the pinned behaviour: one line per persona and posting, the rule-out
//! with its note, or the fit and the score. Print the current table with
//! `NV_PERSONA_PRINT=1 cargo test -p nv-core --features demo --test round4_personas -- --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::experience::years_of_experience;
use nv_core::rank::{MatchContext, breakdown_with, hard_rule_with, posting_level, rank_with};
use nv_core::*;

fn now() -> Timestamp {
    Timestamp::parse("2026-11-20T12:00:00Z").unwrap()
}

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

fn job(company: &str, title: &str, dates: &str) -> ExperienceEntry {
    ExperienceEntry {
        id: nv_core::jd::slug(company),
        company: company.into(),
        title: title.into(),
        dates: dates.into(),
        ..ExperienceEntry::default()
    }
}

struct Persona {
    name: &'static str,
    prefs: Preferences,
    skills: Vec<Skill>,
    years: Option<f64>,
}

fn persona(
    name: &'static str,
    roles: &[&str],
    modes: &[WorkMode],
    skills: &[&str],
    jobs: Vec<ExperienceEntry>,
) -> Persona {
    let identity = Identity {
        name: name.into(),
        education: vec![Education {
            school: "Lakemont Institute".into(),
            degree: "BS Computer Science".into(),
            dates: "2022 – 2026".into(),
            ..Education::default()
        }],
        experiences: jobs,
        ..Identity::default()
    };
    Persona {
        name,
        prefs: Preferences {
            roles: roles.iter().map(|r| r.to_string()).collect(),
            locations: vec!["Austin, TX".into()],
            work_modes: modes.to_vec(),
            authorized_in: vec!["United States".into()],
            ..Preferences::default()
        },
        skills: skills.iter().map(|s| skill(s)).collect(),
        years: years_of_experience(&identity, &[], now()),
    }
}

fn graduate() -> Persona {
    persona(
        "graduate",
        &["Software Engineer"],
        &[],
        &["Python", "React", "PostgreSQL", "Git"],
        vec![job(
            "Pebblework",
            "Software Engineering Intern",
            "Jun 2025 – Aug 2025",
        )],
    )
}

fn mid() -> Persona {
    persona(
        "mid",
        &["Software Engineer", "Backend Engineer"],
        &[],
        &["Python", "Go", "PostgreSQL", "Kafka", "Docker"],
        vec![job(
            "Larkspur Freight",
            "Software Engineer",
            "Jan 2023 – Present",
        )],
    )
}

fn staff() -> Persona {
    persona(
        "staff",
        &["Staff Software Engineer", "Principal Engineer"],
        &[WorkMode::Remote],
        &["Go", "Kubernetes", "PostgreSQL", "Terraform", "Kafka"],
        vec![
            job("Copperline", "Senior Software Engineer", "2014 – 2019"),
            job("Halvard Grid", "Staff Engineer", "Jan 2020 – Present"),
        ],
    )
}

fn posting(
    id: &str,
    company: &str,
    role: &str,
    location: &str,
    mode: Option<WorkMode>,
    description: &str,
) -> Posting {
    Posting {
        key: PostingKey::new(Portal::Greenhouse, nv_core::jd::slug(company), id),
        company: company.into(),
        role: role.into(),
        location: location.into(),
        work_mode: mode,
        posted: Some(now().add_secs(-30 * 3600)),
        url: format!(
            "https://boards.greenhouse.io/{}/jobs/{id}",
            nv_core::jd::slug(company)
        ),
        description: description.into(),
        ..Posting::default()
    }
}

fn postings() -> Vec<Posting> {
    vec![
        posting(
            "1",
            "Mirefield",
            "Staff Software Engineer",
            "Remote (US)",
            Some(WorkMode::Remote),
            "Requirements\n- 10+ years building distributed systems\n- Go\n- Kubernetes\n- PostgreSQL\n",
        ),
        posting(
            "2",
            "Tallowmere",
            "Software Engineer, Early Career",
            "Austin, TX",
            Some(WorkMode::Hybrid),
            "Requirements\n- Python\n- React\n- Git\n",
        ),
        posting(
            "3",
            "Tallowmere",
            "Senior Software Engineer",
            "Austin, TX",
            Some(WorkMode::Hybrid),
            "Requirements\n- Python\n- React\n- Git\n",
        ),
        posting(
            "4",
            "Brackwater",
            "Software Engineer",
            "Austin, TX",
            Some(WorkMode::Onsite),
            "Requirements\n- Python\n- Rust\n- Kafka\n- Terraform\n",
        ),
        posting(
            "5",
            "Ostwind",
            "Software Engineer",
            "Berlin, Germany",
            Some(WorkMode::Hybrid),
            "Requirements\n- Python\n- Go\n",
        ),
        posting(
            "6",
            "Ostwind",
            "Backend Engineer",
            "Berlin, Germany; Remote (US)",
            Some(WorkMode::Remote),
            "Requirements\n- Python\n- Go\n",
        ),
    ]
}

fn outcome(p: &Posting, who: &Persona, rules: &MatchRules) -> String {
    let ctx = MatchContext::new(&who.prefs, &who.skills, rules, who.years);
    match hard_rule_with(p, &ctx) {
        Some((rule, note)) => format!("ruled {rule:?}: {note}"),
        None => {
            let (b, _, _) = breakdown_with(p, &JobFacts::default(), &ctx, now());
            format!("fit {} score {:.2}", b.fit, b.total)
        }
    }
}

fn table() -> String {
    let rules = MatchRules::default();
    let mut out = String::new();
    for who in [graduate(), mid(), staff()] {
        for p in postings() {
            out.push_str(&format!(
                "{} | {} {} | {}\n",
                who.name,
                p.company,
                p.role,
                outcome(&p, &who, &rules)
            ));
        }
    }
    out
}

/// Expected: one line per persona and posting.
const TABLE: &str = "\
graduate | Mirefield Staff Software Engineer | ruled Experience: Asks 10+ years
graduate | Tallowmere Software Engineer, Early Career | fit 4 score 89.50
graduate | Tallowmere Senior Software Engineer | fit 4 score 84.50
graduate | Brackwater Software Engineer | fit 3 score 73.50
graduate | Ostwind Software Engineer | ruled Country: In Germany, where you are not authorised
graduate | Ostwind Backend Engineer | fit 2 score 40.50
mid | Mirefield Staff Software Engineer | ruled Experience: Asks 10+ years
mid | Tallowmere Software Engineer, Early Career | fit 4 score 76.17
mid | Tallowmere Senior Software Engineer | fit 4 score 76.17
mid | Brackwater Software Engineer | fit 4 score 78.50
mid | Ostwind Software Engineer | ruled Country: In Germany, where you are not authorised
mid | Ostwind Backend Engineer | fit 4 score 78.50
staff | Mirefield Staff Software Engineer | fit 4 score 98.50
staff | Tallowmere Software Engineer, Early Career | ruled Mode: Hybrid only
staff | Tallowmere Senior Software Engineer | ruled Mode: Hybrid only
staff | Brackwater Software Engineer | ruled Mode: On-site only
staff | Ostwind Software Engineer | ruled Mode: Hybrid only
staff | Ostwind Backend Engineer | fit 3 score 67.50
";

#[test]
fn the_persona_table_is_pinned() {
    let got = table();
    if std::env::var_os("NV_PERSONA_PRINT").is_some() {
        eprintln!("{got}");
        return;
    }
    let want: Vec<&str> = TABLE.lines().collect();
    let got: Vec<&str> = got.lines().collect();
    assert_eq!(got, want);
}

#[test]
fn years_and_levels_of_the_personas() {
    let g = graduate();
    assert!(
        (g.years.unwrap() - 1.5 / 12.0).abs() < 1e-9,
        "{:?}",
        g.years
    );
    assert!(mid().years.unwrap() > 3.0 && mid().years.unwrap() < 4.5);
    assert!(staff().years.unwrap() > 12.0);
    let ps = postings();
    assert_eq!(posting_level(&ps[0]), Some(Seniority::Staff));
    // "Early Career" reads Entry (round 3 read it as Mid), and the title wins over a body years
    // figure.
    assert_eq!(posting_level(&ps[1]), Some(Seniority::Entry));
    let mut early = ps[1].clone();
    early.description = format!("{}\n- 4+ years of experience\n", early.description);
    assert_eq!(posting_level(&early), Some(Seniority::Entry));
    for title in [
        "New Grad Software Engineer",
        "Software Engineer, New Graduate",
        "University Grad, Backend",
        "Graduate Programme 2027",
        "Entry-Level Analyst",
        "Junior Developer",
        "Associate Engineer",
    ] {
        assert_eq!(
            nv_core::facts::seniority_of(title, Some(6)),
            Some(Seniority::Entry),
            "{title}"
        );
    }
    for title in [
        "Software Engineering Intern",
        "Data Internship",
        "Co-op, Firmware",
    ] {
        assert_eq!(
            nv_core::facts::seniority_of(title, None),
            Some(Seniority::Intern),
            "{title}"
        );
    }
}

#[test]
fn a_staff_posting_asking_ten_years_is_ruled_out_for_the_graduate_and_tops_the_staff_list() {
    let rules = MatchRules::default();
    let ps = postings();
    let g = graduate();
    let ctx = MatchContext::new(&g.prefs, &g.skills, &rules, g.years);
    assert_eq!(
        hard_rule_with(&ps[0], &ctx),
        Some((HardRule::Experience, "Asks 10+ years".to_string()))
    );
    // With the experience rule off, the level rule still rules it out.
    let no_gap = MatchRules {
        experience_gap_years: None,
        ..MatchRules::default()
    };
    let ctx = MatchContext::new(&g.prefs, &g.skills, &no_gap, g.years);
    assert_eq!(
        hard_rule_with(&ps[0], &ctx),
        Some((HardRule::Level, "Staff role, above your level".to_string()))
    );
    // Both off: kept, with no level marks.
    let neither = MatchRules {
        experience_gap_years: None,
        rule_out_levels: false,
        ..MatchRules::default()
    };
    let ctx = MatchContext::new(&g.prefs, &g.skills, &neither, g.years);
    assert_eq!(hard_rule_with(&ps[0], &ctx), None);
    let (b, _, _) = breakdown_with(&ps[0], &JobFacts::default(), &ctx, now());
    assert_eq!(b.level.points, 0.0);
    assert_eq!(b.level.note, "Staff, beyond your levels");

    let s = staff();
    let ctx = MatchContext::new(&s.prefs, &s.skills, &rules, s.years);
    let ranked = rank_with(&ps, &ctx, now());
    assert_eq!(ranked[0].posting.key.id, "1");
    assert_eq!(ranked[0].fit, 4);
}

#[test]
fn early_career_ranks_above_senior_for_the_graduate() {
    let g = graduate();
    let rules = MatchRules::default();
    let ctx = MatchContext::new(&g.prefs, &g.skills, &rules, g.years);
    let ps = postings();
    let ranked = rank_with(&ps[1..3], &ctx, now());
    assert_eq!(
        ranked
            .iter()
            .map(|r| r.posting.key.id.as_str())
            .collect::<Vec<_>>(),
        ["2", "3"]
    );
    let (early, _, _) = breakdown_with(&ps[1], &JobFacts::default(), &ctx, now());
    let (senior, _, _) = breakdown_with(&ps[2], &JobFacts::default(), &ctx, now());
    assert_eq!(early.level.note, "Entry, a level you want");
    assert_eq!(senior.level.note, "Senior, one level from yours");
    assert_eq!(early.level.points, 10.0);
    assert_eq!(senior.level.points, 5.0);
}

#[test]
fn one_of_four_required_skills_scores_a_quarter_of_the_skills_weight() {
    let g = graduate();
    let rules = MatchRules::default();
    let ctx = MatchContext::new(&g.prefs, &g.skills, &rules, g.years);
    let (b, _, _) = breakdown_with(&postings()[3], &JobFacts::default(), &ctx, now());
    assert_eq!(b.skills.note, "1 of 4 required");
    assert_eq!(b.skills.max, 20.0);
    assert!((b.skills.points - 5.0).abs() < 1e-9, "{}", b.skills.points);
    // D3: five matched skills no longer give full marks when most required ones are missing.
    let many: Vec<Skill> = ["Python", "Go", "Java", "Ruby", "Swift"]
        .map(skill)
        .to_vec();
    let p = posting(
        "9",
        "Brackwater",
        "Software Engineer",
        "Austin, TX",
        None,
        "We use Go, Java, Ruby and Swift.\n\nRequirements\n- Python\n- Rust\n- Kafka\n- Terraform\n- Elixir\n",
    );
    let ctx = MatchContext::new(&g.prefs, &many, &rules, g.years);
    let (b, _, o) = breakdown_with(&p, &JobFacts::default(), &ctx, now());
    assert_eq!(o.have.len(), 5);
    assert_eq!(b.skills.note, "1 of 5 required, 4 of 4 preferred");
    assert!(
        (b.skills.points - 20.0 * (0.2 + 0.1)).abs() < 1e-9,
        "{}",
        b.skills.points
    );
}

#[test]
fn a_posting_outside_the_work_countries_is_ruled_out_unless_the_rule_is_off_or_it_is_remote_for_the_user()
 {
    let g = graduate();
    let ps = postings();
    let on = MatchRules::default();
    let ctx = MatchContext::new(&g.prefs, &g.skills, &on, g.years);
    assert_eq!(
        hard_rule_with(&ps[4], &ctx),
        Some((
            HardRule::Country,
            "In Germany, where you are not authorised".to_string()
        ))
    );
    // Remote for the user's country: kept.
    assert_eq!(hard_rule_with(&ps[5], &ctx), None);
    // The rule off: kept.
    let off = MatchRules {
        rule_out_other_countries: false,
        ..MatchRules::default()
    };
    let ctx = MatchContext::new(&g.prefs, &g.skills, &off, g.years);
    assert_eq!(hard_rule_with(&ps[4], &ctx), None);
    // Remote everywhere: kept; no country stated: kept; no work countries known: kept.
    let mut anywhere = ps[4].clone();
    anywhere.location = "Remote (Worldwide)".into();
    anywhere.work_mode = Some(WorkMode::Remote);
    let ctx = MatchContext::new(&g.prefs, &g.skills, &on, g.years);
    assert_eq!(hard_rule_with(&anywhere, &ctx), None);
    let mut silent = ps[4].clone();
    silent.location = "Remote".into();
    assert_eq!(hard_rule_with(&silent, &ctx), None);
    let unknown = Preferences {
        authorized_in: Vec::new(),
        ..g.prefs.clone()
    };
    let ctx = MatchContext::new(&unknown, &g.skills, &on, g.years);
    assert_eq!(hard_rule_with(&ps[4], &ctx), None);
}

#[test]
fn changing_a_weight_moves_the_score_the_expected_way_and_the_parts_still_sum() {
    let g = graduate();
    let ps = postings();
    let base = MatchRules::default();
    let heavy_skills = MatchRules {
        weights: ScoreWeights {
            skills: 60,
            ..ScoreWeights::default()
        },
        ..MatchRules::default()
    };
    let score = |p: &Posting, r: &MatchRules| {
        let ctx = MatchContext::new(&g.prefs, &g.skills, r, g.years);
        breakdown_with(p, &JobFacts::default(), &ctx, now()).0
    };
    // Every required skill had: more weight on skills raises the score.
    let (a, b) = (score(&ps[1], &base), score(&ps[1], &heavy_skills));
    assert!(b.total > a.total, "{} -> {}", a.total, b.total);
    // One of four: more weight on skills lowers it.
    let (a, b) = (score(&ps[3], &base), score(&ps[3], &heavy_skills));
    assert!(b.total < a.total, "{} -> {}", a.total, b.total);
    // The weights are scaled to 100: skills is now 60 of 140.
    assert!(
        (b.skills.max - 60.0 * 100.0 / 140.0).abs() < 0.01,
        "{}",
        b.skills.max
    );
    for r in [&base, &heavy_skills] {
        for p in &ps {
            let b = score(p, r);
            let parts = [
                &b.title,
                &b.skills,
                &b.mode,
                &b.location,
                &b.level,
                &b.freshness,
            ];
            let sum: f64 = parts.iter().map(|x| x.points).sum::<f64>() + b.base;
            assert!(
                (sum - b.total).abs() <= 0.005 + 1e-9,
                "{sum} vs {}",
                b.total
            );
            let maxes: f64 = parts.iter().map(|x| x.max).sum::<f64>() + b.base;
            assert!((maxes - 100.0).abs() <= 0.03, "{maxes}");
            assert!(parts.iter().all(|x| x.points <= x.max + 1e-9));
        }
    }
    // All weights zero reads as the defaults.
    let zero = MatchRules {
        weights: ScoreWeights {
            title: 0,
            skills: 0,
            mode: 0,
            location: 0,
            level: 0,
            freshness: 0,
            base: 0,
        },
        ..MatchRules::default()
    };
    assert_eq!(score(&ps[1], &zero), score(&ps[1], &base));
}

#[test]
fn the_ranking_signature_follows_the_rules_and_the_experience_boundaries() {
    let g = graduate();
    let rules = MatchRules::default();
    let sig = |r: &MatchRules, y: Option<f64>| {
        nv_core::rank::rank_sig_with(&MatchContext::new(&g.prefs, &g.skills, r, y))
    };
    let a = sig(&rules, Some(0.2));
    // A few more months inside the same band: the same signature (no rescore).
    assert_eq!(sig(&rules, Some(0.4)), a);
    // Crossing a whole year the experience rule compares, or a band: a new one.
    assert_ne!(sig(&rules, Some(1.1)), a);
    assert_ne!(sig(&rules, Some(2.5)), a);
    let off = MatchRules {
        rule_out_levels: false,
        ..MatchRules::default()
    };
    assert_ne!(sig(&off, Some(0.2)), a);
}
