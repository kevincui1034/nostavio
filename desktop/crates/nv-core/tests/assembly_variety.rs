//! Variety (after a notes-folder import): a bank may hold several wordings of one
//! accomplishment, written for different targets. Within one entry the assembly keeps only the
//! wording ranked highest for the posting (`AssemblyRules::variety`, `tailor::near_duplicate`),
//! counts the others (`FillReport::near_duplicates`) and gives their room to the next
//! candidates. Every person, employer, project and posting here is invented.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::tailor::{estimate_lines, near_duplicate};
use nv_core::*;

fn bullet(id: &str, text: &str) -> NoteBullet {
    NoteBullet {
        id: id.into(),
        text: text.into(),
        verified: true,
        confirmed: true,
        origin: BulletOrigin::User,
    }
}

fn skill(name: &str, cat: SkillCategory) -> Skill {
    Skill {
        id: nv_core::skills::skill_id(name),
        name: name.into(),
        aliases: Vec::new(),
        category: cat,
        sources: vec![SkillSource::Resume],
        confirmed: true,
    }
}

/// Three wordings of one accomplishment (each aimed at a different stack).
const VARIANT_WEB: &str = "Built a full-stack AI platform for freight brokers on Next.js, TypeScript and PostgreSQL that matches 2,000 loads a day to carriers.";
const VARIANT_PY: &str = "Built a full-stack AI platform for freight brokers with Python and FastAPI, matching 2,000 loads a day to carriers in under a minute.";
const VARIANT_JVM: &str = "Built a full-stack AI platform for freight brokers in Kotlin and Spring that matches two thousand loads a day to the right carriers.";

/// One current job (three variants and two unrelated bullets) and three projects of three
/// different bullets each.
fn workspace() -> WorkspaceView {
    use SkillCategory::*;
    let job = ProjectNote {
        id: "corrie".into(),
        name: "Corrie Freightworks".into(),
        kind: NoteKind::Job,
        dates: "Mar 2024 – Present".into(),
        tech: vec!["TypeScript".into(), "Python".into(), "Kotlin".into()],
        bullets: vec![
            bullet("corrie-web", VARIANT_WEB),
            bullet("corrie-py", VARIANT_PY),
            bullet("corrie-jvm", VARIANT_JVM),
            bullet(
                "corrie-oncall",
                "Ran the on-call rotation for six engineers and cut pages per week from forty to nine with better alert thresholds.",
            ),
            bullet(
                "corrie-mentor",
                "Mentored two interns through their first production releases, pairing on reviews and writing the onboarding guide they used.",
            ),
        ],
        ..ProjectNote::default()
    };
    let project = |id: &str, name: &str, texts: [&str; 3]| ProjectNote {
        id: id.into(),
        name: name.into(),
        kind: NoteKind::Project,
        role: "Sole developer".into(),
        dates: "2023".into(),
        bullets: texts
            .iter()
            .enumerate()
            .map(|(i, t)| bullet(&format!("{id}-{i}"), t))
            .collect(),
        ..ProjectNote::default()
    };
    let notes = vec![
        job,
        project(
            "gullwing",
            "Gullwing",
            [
                "Wrote a tide-table scraper in Python that keeps twelve harbour feeds current every ten minutes for the marina's booking page.",
                "Stored three years of readings in PostgreSQL with a partition per month so the yearly chart loads in under a second.",
                "Drew the harbour map as an SVG layer that the dock staff update from a tablet without a developer.",
            ],
        ),
        project(
            "lumen-quay",
            "Lumen Quay",
            [
                "Designed a TypeScript widget kit that four volunteer sites share, with one theme file per site and visual tests for each.",
                "Cut the kit's bundle from 310 kB to 85 kB by splitting the date picker and the charts into lazy chunks.",
                "Published the kit with release notes and a changelog that the volunteers read before every upgrade.",
            ],
        ),
        project(
            "kettle-rock",
            "Kettle Rock",
            [
                "Built a FastAPI service that turns a club's paper race results into a searchable season table within an hour of the race.",
                "Read handwritten times from photos with a small OCR step and a manual check queue for anything below 90% confidence.",
                "Sent each runner their result and season rank by email the same evening, with an unsubscribe link that works.",
            ],
        ),
    ];
    WorkspaceView {
        identity: Identity {
            name: "Ilse Marrow".into(),
            email: "ilse@marrow.example".into(),
            education: vec![Education {
                school: "Wexcombe College".into(),
                degree: "BS Computer Science".into(),
                dates: "2016 – 2020".into(),
                ..Education::default()
            }],
            experiences: vec![ExperienceEntry {
                id: "corrie".into(),
                company: "Corrie Freightworks".into(),
                title: "Software Engineer".into(),
                dates: "Mar 2024 – Present".into(),
                location: "Halifax, NS".into(),
                link: String::new(),
            }],
            ..Identity::default()
        },
        notes,
        skills: vec![
            skill("TypeScript", Languages),
            skill("Python", Languages),
            skill("Kotlin", Languages),
            skill("Next.js", FrameworksLibraries),
            skill("FastAPI", FrameworksLibraries),
            skill("Spring", FrameworksLibraries),
            skill("PostgreSQL", Database),
        ],
        ..WorkspaceView::default()
    }
}

fn posting(requirements: &[&str]) -> Target {
    let lines: String = requirements.iter().map(|r| format!("- {r}\n")).collect();
    parse_posting(
        &format!("Software Engineer at Brindle Lane\n\nRequirements\n{lines}"),
        &ParseHints {
            company: Some("Brindle Lane".into()),
            role: Some("Software Engineer".into()),
            ..ParseHints::default()
        },
    )
}

fn plan(ws: &WorkspaceView, t: &Target, rules: AssemblyRules, fit: &dyn PageFit) -> TailorPlan {
    let aliases = AliasTable::with_skills(&ws.skills);
    let settings = Settings {
        assembly: rules,
        gap_fill: GapFill::Off,
        ..Settings::default()
    };
    plan_tailor_fit(
        &TailorInput {
            ws,
            target: t,
            versions: &[],
            settings: &settings,
            aliases: &aliases,
        },
        fit,
    )
}

fn job_ids(p: &TailorPlan) -> Vec<&str> {
    p.doc
        .experience
        .iter()
        .find(|e| e.note_id == "corrie")
        .map(|e| e.bullets.iter().map(|b| b.id.as_str()).collect())
        .unwrap_or_default()
}

fn all_ids(p: &TailorPlan) -> Vec<&str> {
    p.doc
        .experience
        .iter()
        .chain(&p.doc.projects)
        .flat_map(|e| e.bullets.iter().map(|b| b.id.as_str()))
        .collect()
}

const VARIANTS: [&str; 3] = ["corrie-web", "corrie-py", "corrie-jvm"];

/// Content-word Jaccard in percent (as `near_duplicate` counts it).
fn content_jaccard(a: &str, b: &str) -> usize {
    use std::collections::BTreeSet;
    let sa: BTreeSet<String> = nv_core::text::content_tokens(a).into_iter().collect();
    let sb: BTreeSet<String> = nv_core::text::content_tokens(b).into_iter().collect();
    sa.intersection(&sb).count() * 100 / sa.union(&sb).count()
}

/// Round 6: wordings that share the technologies more than the words. Three wordings of "built
/// a full-stack platform on the same three technologies" collapse to one; two different
/// features built with the same stack stay (their content words overlap under 25%).
#[test]
fn near_duplicates_by_the_same_stack() {
    let w1 = "Built a full-stack booking platform for freight brokers on React, Node.js and PostgreSQL, used by 40 brokerages.";
    let w2 = "Delivered the brokers' load booking product end to end on PostgreSQL, React and Node.js, replacing their spreadsheets.";
    let w3 = "Using Node.js, React and PostgreSQL, shipped a full-stack load booking platform where brokers work without phone calls.";
    for (a, b) in [(w1, w2), (w1, w3), (w2, w3)] {
        let j = content_jaccard(a, b);
        assert!((25..45).contains(&j), "{j}%: only the new rule decides");
        let (ka, kb) = (
            nv_core::tailor::vocabulary_skills(a),
            nv_core::tailor::vocabulary_skills(b),
        );
        assert!(ka.len() >= nv_core::tailor::SAME_STACK_MIN_SKILLS, "{ka:?}");
        assert_eq!(ka, kb);
        assert!(near_duplicate(a, b, 45), "{a} / {b}");
    }
    let d1 = "Built a carrier reliability scoring service on React, Node.js and PostgreSQL that ranks 3,000 trucking companies by late deliveries.";
    let d2 = "Wrote an invoice export for the finance team with React, Node.js and PostgreSQL so monthly closes take one afternoon instead of three days.";
    assert!(content_jaccard(d1, d2) < 25, "{}", content_jaccard(d1, d2));
    assert_eq!(
        nv_core::tailor::vocabulary_skills(d1),
        nv_core::tailor::vocabulary_skills(d2)
    );
    assert!(
        !near_duplicate(d1, d2, 45),
        "different features on one stack both stay"
    );
    // Two shared skills are not a stack; 0 still switches every rule off.
    let t1 = "Built a booking platform for freight brokers on React and PostgreSQL, used by 40 brokerages.";
    let t2 = "Delivered the brokers' load booking product end to end on PostgreSQL and React, replacing spreadsheets.";
    assert!(!near_duplicate(t1, t2, 45));
    assert!(!near_duplicate(w1, w2, 0));
}

#[test]
fn near_duplicates_by_opening_words_or_by_overlap() {
    // The same first six content words.
    assert!(near_duplicate(VARIANT_WEB, VARIANT_PY, 45));
    assert!(near_duplicate(VARIANT_WEB, VARIANT_JVM, 45));
    // The same words in another order (no shared opening): by the token overlap.
    let a = "Cut the dispatch API's p95 latency from 800 ms to 120 ms by caching carrier lookups in Redis.";
    let b = "By caching carrier lookups in **Redis**, cut the dispatch API's p95 latency from 800 ms to 120 ms.";
    assert!(near_duplicate(a, b, 45));
    // Two different accomplishments.
    let c = "Ran the on-call rotation for six engineers and cut pages per week from forty to nine.";
    assert!(!near_duplicate(a, c, 45));
    assert!(!near_duplicate(VARIANT_WEB, c, 45));
    // 0 switches the rule off; 100 asks for the same words (or the same opening).
    assert!(!near_duplicate(VARIANT_WEB, VARIANT_PY, 0));
    assert!(!near_duplicate(a, b, 0));
    assert!(near_duplicate(a, b, 100));
    // Bold and case do not matter.
    assert!(near_duplicate(
        "Moved the **billing** jobs onto a shared queue.",
        "moved the billing jobs onto a shared queue",
        100
    ));
    // Nothing to compare.
    assert!(!near_duplicate("", "", 45));
}

#[test]
fn one_variant_and_the_two_other_bullets() {
    let ws = workspace();
    let roomy = |_: &ResumeDoc| true;
    let p = plan(
        &ws,
        &posting(&["TypeScript and Next.js", "PostgreSQL"]),
        AssemblyRules::default(),
        &roomy,
    );
    let ids = job_ids(&p);
    let variants: Vec<&&str> = ids.iter().filter(|i| VARIANTS.contains(i)).collect();
    assert_eq!(variants.len(), 1, "{ids:?}");
    assert!(ids.contains(&"corrie-oncall"), "{ids:?}");
    assert!(ids.contains(&"corrie-mentor"), "{ids:?}");
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert_eq!(p.fill.near_duplicates, 2, "{:?}", p.fill);
    // Under the cap of four, so nothing is over it: the skipped ones are counted only once.
    assert_eq!(p.fill.over_cap, 0, "{:?}", p.fill);
    let lines: Vec<&String> = p
        .left_off
        .iter()
        .filter(|l| l.ends_with("(another wording of a higher-ranked bullet)"))
        .collect();
    assert_eq!(lines.len(), 2, "{:?}", p.left_off);
    assert!(lines.iter().all(|l| l.starts_with("Corrie Freightworks: ")));
    // Every project bullet is different: none is skipped.
    for id in ["gullwing", "lumen-quay", "kettle-rock"] {
        let e = p.doc.projects.iter().find(|e| e.note_id == id).unwrap();
        assert_eq!(e.bullets.len(), 3, "{id}");
    }
}

#[test]
fn the_variant_follows_the_posting() {
    let ws = workspace();
    let roomy = |_: &ResumeDoc| true;
    let cases: [(&[&str], &str); 3] = [
        (&["TypeScript and Next.js", "PostgreSQL"], "corrie-web"),
        (&["Python", "FastAPI"], "corrie-py"),
        (&["Kotlin", "Spring"], "corrie-jvm"),
    ];
    for (reqs, want) in cases {
        let p = plan(&ws, &posting(reqs), AssemblyRules::default(), &roomy);
        let ids = job_ids(&p);
        let chosen: Vec<&str> = ids
            .iter()
            .copied()
            .filter(|i| VARIANTS.contains(i))
            .collect();
        assert_eq!(chosen, [want], "{reqs:?}: {ids:?}");
    }
}

#[test]
fn variety_zero_keeps_every_wording() {
    let ws = workspace();
    let roomy = |_: &ResumeDoc| true;
    let p = plan(
        &ws,
        &posting(&["TypeScript and Next.js", "PostgreSQL"]),
        AssemblyRules {
            variety: 0,
            ..AssemblyRules::default()
        },
        &roomy,
    );
    let ids = job_ids(&p);
    // As before the rule: the cap of four, best first, so the variants crowd in.
    assert_eq!(ids.len(), 4, "{ids:?}");
    assert!(
        ids.iter().filter(|i| VARIANTS.contains(i)).count() >= 2,
        "{ids:?}"
    );
    assert_eq!(p.fill.near_duplicates, 0);
    assert_eq!(p.fill.over_cap, 1);
    assert!(
        !p.left_off.iter().any(|l| l.contains("another wording")),
        "{:?}",
        p.left_off
    );
    // An old settings file (no `variety`) gets the default, the rule on.
    let old: AssemblyRules = serde_json::from_str(
        r#"{"fillPage":true,"keepCurrentJobs":true,"maxBulletsPerEntry":4,"fillSkillLines":true}"#,
    )
    .unwrap();
    assert_eq!(old.variety, 45);
    // And an old plan's fill report (no `nearDuplicates`) reads as none.
    let fill: FillReport =
        serde_json::from_str(r#"{"ranOutOfMaterial":false,"didNotFit":1}"#).unwrap();
    assert_eq!(fill.near_duplicates, 0);
}

#[test]
fn the_freed_room_goes_to_the_next_candidates() {
    let ws = workspace();
    let t = posting(&["TypeScript and Next.js", "PostgreSQL"]);
    // A page with room for the job and only part of the projects.
    let budget = 36.0;
    let tight = |d: &ResumeDoc| estimate_lines(d) <= budget;
    let off = plan(
        &ws,
        &t,
        AssemblyRules {
            variety: 0,
            ..AssemblyRules::default()
        },
        &tight,
    );
    let on = plan(&ws, &t, AssemblyRules::default(), &tight);
    assert!(off.fill.did_not_fit > 0, "the page binds: {:?}", off.fill);
    let project_bullets =
        |p: &TailorPlan| -> usize { p.doc.projects.iter().map(|e| e.bullets.len()).sum() };
    // The two variants' lines went to project bullets that did not fit before.
    assert!(
        project_bullets(&on) > project_bullets(&off),
        "{} vs {}",
        project_bullets(&on),
        project_bullets(&off)
    );
    let gained: Vec<&str> = all_ids(&on)
        .into_iter()
        .filter(|i| !all_ids(&off).contains(i))
        .collect();
    assert!(gained.iter().all(|i| !VARIANTS.contains(i)), "{gained:?}");
    assert!(
        gained.iter().any(|i| !i.starts_with("corrie")),
        "a project bullet came in: {gained:?}"
    );
    assert_eq!(
        job_ids(&on).iter().filter(|i| VARIANTS.contains(i)).count(),
        1
    );
    // Still full: every remaining candidate was tried and the next one does not fit.
    let lines = estimate_lines(&on.doc);
    assert!(lines <= budget, "{lines}");
    assert!(on.fill.did_not_fit > 0, "{:?}", on.fill);
    assert!(!on.fill.ran_out_of_material, "{:?}", on.fill);
}
