//! Round 4 (`nostavio-port-fixes.md` §3.4, D5): the assembly fills the page in rank order
//! against a page test, keeps the current job, never uses an unconfirmed bullet, bolds only real
//! keywords, and each `AssemblyRules` switch changes the result as described. The page test here
//! is a fake (the line estimate with a counter, or a tighter budget); the real renderer's version
//! is in `nv-render/tests/assembly_fit.rs`. Every person, employer and project is invented.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::Cell;

use nv_core::tailor::{PAGE_BUDGET, doc_text, estimate_lines, max_fit_tests};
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

fn note(
    id: &str,
    name: &str,
    kind: NoteKind,
    tech: &[&str],
    bullets: Vec<NoteBullet>,
) -> ProjectNote {
    ProjectNote {
        id: id.into(),
        name: name.into(),
        kind,
        role: if kind == NoteKind::Project {
            "Sole developer".into()
        } else {
            String::new()
        },
        dates: "2024".into(),
        tech: tech.iter().map(|t| t.to_string()).collect(),
        bullets,
        ..ProjectNote::default()
    }
}

fn skill(name: &str, cat: SkillCategory, confirmed: bool) -> Skill {
    Skill {
        id: nv_core::skills::skill_id(name),
        name: name.into(),
        aliases: Vec::new(),
        category: cat,
        sources: vec![SkillSource::Resume],
        confirmed,
    }
}

fn job(id: &str, company: &str, title: &str, dates: &str) -> ExperienceEntry {
    ExperienceEntry {
        id: id.into(),
        company: company.into(),
        title: title.into(),
        dates: dates.into(),
        location: "Portland, OR".into(),
        link: String::new(),
    }
}

/// An entry's bullet `i` (0 to 4): five different accomplishments of about the same length
/// (not wordings of one, which the assembly keeps only one of).
fn b(prefix: &str, i: usize, what: &str) -> NoteBullet {
    let (many, few) = (i + 4, i + 2);
    let text = match i % 5 {
        0 => format!(
            "Built the {what} service number {i} that cut the nightly batch from {many}0 minutes to {few} for the operations floor."
        ),
        1 => format!(
            "Ran on call for the {what} service and closed {many} incident reviews with fixes shipped inside the same sprint."
        ),
        2 => format!(
            "Wrote load tests for the {what} path that caught {few} memory leaks in staging before the spring release went out."
        ),
        3 => format!(
            "Moved the {what} jobs onto a shared queue so {many} product teams could schedule their own work without a ticket."
        ),
        _ => format!(
            "Documented the {what} runbooks so that new hires could resolve the {few} most common pager alerts on their own."
        ),
    };
    bullet(&format!("{prefix}-{i}"), &text)
}

/// Three jobs (the first current) and four projects; one unconfirmed bullet; one proposed
/// skill.
fn workspace() -> WorkspaceView {
    use SkillCategory::*;
    let mut harrowgate = note(
        "harrowgate",
        "Harrowgate Logistics",
        NoteKind::Job,
        &["Rust", "Kafka"],
        (0..5)
            .map(|i| b("hg", i, "Rust and Kafka routing"))
            .collect(),
    );
    harrowgate.bullets.push(NoteBullet {
        confirmed: false,
        ..bullet(
            "hg-proposed",
            "Led the **Kubernetes** migration of every Rust and Kafka routing service.",
        )
    });
    let pellmont = note(
        "pellmont",
        "Pellmont Bank",
        NoteKind::Job,
        &["Go", "PostgreSQL"],
        (0..5)
            .map(|i| b("pm", i, "Go and PostgreSQL ledger"))
            .collect(),
    );
    let orrin = note(
        "orrin",
        "Orrin Studio",
        NoteKind::Job,
        &["PHP"],
        (0..4).map(|i| b("or", i, "PHP storefront")).collect(),
    );
    let projects = vec![
        note(
            "tidepool",
            "Tidepool",
            NoteKind::Project,
            &["Rust", "Kafka"],
            (0..3)
                .map(|i| b("tp", i, "Rust and Kafka stream replay"))
                .collect(),
        ),
        note(
            "lanternfish",
            "Lanternfish",
            NoteKind::Project,
            &["Go"],
            (0..3).map(|i| b("lf", i, "Go command-line")).collect(),
        ),
        note(
            "quarry",
            "Quarry",
            NoteKind::Project,
            &["PostgreSQL"],
            (0..3).map(|i| b("qy", i, "PostgreSQL migration")).collect(),
        ),
        note(
            "sketchbook",
            "Sketchbook",
            NoteKind::Project,
            &[],
            (0..3).map(|i| b("sb", i, "drawing")).collect(),
        ),
    ];
    let mut notes = vec![harrowgate, pellmont, orrin];
    notes.extend(projects);
    WorkspaceView {
        identity: Identity {
            name: "Marlow Teague".into(),
            email: "marlow@teague.example".into(),
            education: vec![Education {
                school: "Lakemont Institute".into(),
                degree: "BS Computer Science".into(),
                dates: "2015 – 2019".into(),
                ..Education::default()
            }],
            coursework: vec!["Distributed Systems".into(), "Databases".into()],
            experiences: vec![
                job(
                    "harrowgate",
                    "Harrowgate Logistics",
                    "Software Engineer",
                    "Mar 2024 – Present",
                ),
                job(
                    "pellmont",
                    "Pellmont Bank",
                    "Backend Engineer",
                    "Jun 2021 – Feb 2024",
                ),
                job(
                    "orrin",
                    "Orrin Studio",
                    "Junior Developer",
                    "Jul 2019 – May 2021",
                ),
            ],
            ..Identity::default()
        },
        notes,
        skills: vec![
            skill("Rust", Languages, true),
            skill("Go", Languages, true),
            skill("PHP", Languages, true),
            skill("Python", Languages, true),
            skill("SQL", Languages, true),
            skill("React", FrameworksLibraries, true),
            skill("Tokio", FrameworksLibraries, true),
            skill("PostgreSQL", Database, true),
            skill("Kafka", Database, true),
            skill("Redis", Database, true),
            skill("Docker", ToolsPlatforms, true),
            skill("Terraform", ToolsPlatforms, true),
            skill("Git", ToolsPlatforms, true),
            skill("Kubernetes", ToolsPlatforms, false),
        ],
        ..WorkspaceView::default()
    }
}

fn target() -> Target {
    parse_posting(
        "Backend Engineer at Fennick\n\nRequirements\n- Rust and Kafka in production\n- Go services on PostgreSQL\n- Kubernetes\n\nNice to have\n- Terraform\n",
        &ParseHints {
            company: Some("Fennick".into()),
            role: Some("Backend Engineer".into()),
            ..ParseHints::default()
        },
    )
}

fn settings(rules: AssemblyRules) -> Settings {
    Settings {
        assembly: rules,
        gap_fill: GapFill::Off,
        ..Settings::default()
    }
}

fn plan_with(ws: &WorkspaceView, rules: AssemblyRules, fit: &dyn PageFit) -> TailorPlan {
    let aliases = AliasTable::with_skills(&ws.skills);
    plan_tailor_fit(
        &TailorInput {
            ws,
            target: &target(),
            versions: &[],
            settings: &settings(rules),
            aliases: &aliases,
        },
        fit,
    )
}

fn ids(doc: &ResumeDoc) -> Vec<String> {
    doc.experience
        .iter()
        .chain(&doc.projects)
        .flat_map(|e| e.bullets.iter().map(|b| b.id.clone()))
        .collect()
}

fn entry_ids(entries: &[ResumeEntry]) -> Vec<&str> {
    entries.iter().map(|e| e.note_id.as_str()).collect()
}

#[test]
fn the_page_fills_in_rank_order_and_the_current_job_is_kept() {
    let ws = workspace();
    let calls = Cell::new(0usize);
    let fit = |d: &ResumeDoc| {
        calls.set(calls.get() + 1);
        estimate_lines(d) <= PAGE_BUDGET
    };
    let p = plan_with(&ws, AssemblyRules::default(), &fit);
    let lines = estimate_lines(&p.doc);
    assert!(lines <= PAGE_BUDGET, "{lines}");
    // Full: the last addition left less room than any further bullet (two lines) and an entry.
    assert!(lines > PAGE_BUDGET - 4.0, "{lines}");
    assert_eq!(p.doc.experience[0].note_id, "harrowgate");
    // Projects in rank order: the relevant ones all in, the irrelevant one only where its
    // shorter lines still fit, last.
    let projects = entry_ids(&p.doc.projects);
    assert_eq!(
        projects[..3],
        ["tidepool", "lanternfish", "quarry"],
        "{projects:?}"
    );
    assert!(projects.len() == 3 || projects[3] == "sketchbook");
    // Every relevant entry has its core (three a job, two a project) before anything else.
    for e in p.doc.experience.iter().filter(|e| e.note_id != "orrin") {
        assert!(
            e.bullets.len() >= 3,
            "{} has {}",
            e.heading,
            e.bullets.len()
        );
    }
    for e in p.doc.projects.iter().take(3) {
        assert!(
            e.bullets.len() >= 2,
            "{} has {}",
            e.heading,
            e.bullets.len()
        );
    }
    for e in p.doc.experience.iter().chain(&p.doc.projects) {
        assert!(
            e.bullets.len() <= 4,
            "{} has {}",
            e.heading,
            e.bullets.len()
        );
    }
    // The page tests are bounded.
    let bullets: usize = ws.notes.iter().map(|n| n.bullets.len()).sum();
    assert!(
        calls.get() <= max_fit_tests(bullets),
        "{} tests",
        calls.get()
    );
    assert!(calls.get() >= 2);
    // Deterministic.
    assert_eq!(p, plan_with(&ws, AssemblyRules::default(), &fit));
}

#[test]
fn an_unconfirmed_bullet_never_appears_in_any_mode() {
    let ws = workspace();
    for fill_page in [true, false] {
        for keep_current_jobs in [true, false] {
            for fill_skill_lines in [true, false] {
                for max_bullets_per_entry in [1, 4, 9] {
                    let rules = AssemblyRules {
                        fill_page,
                        keep_current_jobs,
                        max_bullets_per_entry,
                        fill_skill_lines,
                        ..AssemblyRules::default()
                    };
                    let p = plan_with(&ws, rules, &tailor::EstimateFit);
                    assert!(
                        !ids(&p.doc).contains(&"hg-proposed".to_string()),
                        "{rules:?}"
                    );
                    // Nor the unconfirmed skill it names, anywhere.
                    assert!(!hits(&doc_text(&p.doc), "Kubernetes"), "{rules:?}");
                    assert!(p.gaps.contains(&"Kubernetes".to_string()), "{rules:?}");
                }
            }
        }
    }
}

#[test]
fn fill_page_off_stops_at_the_core() {
    let ws = workspace();
    let on = plan_with(&ws, AssemblyRules::default(), &tailor::EstimateFit);
    let off = plan_with(
        &ws,
        AssemblyRules {
            fill_page: false,
            ..AssemblyRules::default()
        },
        &tailor::EstimateFit,
    );
    assert!(ids(&off.doc).len() < ids(&on.doc).len());
    assert!(off.doc.experience.iter().all(|e| e.bullets.len() <= 3));
    assert!(off.doc.projects.iter().all(|e| e.bullets.len() <= 2));
    assert!(off.doc.projects.len() <= 3);
    assert!(estimate_lines(&off.doc) < estimate_lines(&on.doc));
}

#[test]
fn keep_current_jobs_off_lets_an_irrelevant_current_job_go() {
    let mut ws = workspace();
    // The current job's bullets say nothing the posting asks for.
    let hg = ws.notes.iter_mut().find(|n| n.id == "harrowgate").unwrap();
    hg.tech.clear();
    for (i, x) in hg.bullets.iter_mut().filter(|b| b.confirmed).enumerate() {
        x.text =
            format!("Organised the quarterly planning offsite number {i} for the depot teams.");
    }
    // A tight page: room for a few entries only.
    let tight = |d: &ResumeDoc| estimate_lines(d) <= 34.0;
    let kept = plan_with(&ws, AssemblyRules::default(), &tight);
    assert!(entry_ids(&kept.doc.experience).contains(&"harrowgate"));
    let off = plan_with(
        &ws,
        AssemblyRules {
            keep_current_jobs: false,
            ..AssemblyRules::default()
        },
        &tight,
    );
    assert!(
        !entry_ids(&off.doc.experience).contains(&"harrowgate"),
        "{:?}",
        entry_ids(&off.doc.experience)
    );
    assert!(
        off.left_off
            .iter()
            .any(|l| l == "Harrowgate Logistics (job not selected)")
    );
}

#[test]
fn max_bullets_per_entry_caps_every_entry() {
    let ws = workspace();
    for cap in [1u8, 2, 3] {
        let p = plan_with(
            &ws,
            AssemblyRules {
                max_bullets_per_entry: cap,
                ..AssemblyRules::default()
            },
            &tailor::EstimateFit,
        );
        for e in p.doc.experience.iter().chain(&p.doc.projects) {
            assert!(
                e.bullets.len() <= usize::from(cap),
                "{cap}: {} has {}",
                e.heading,
                e.bullets.len()
            );
        }
        // A smaller cap leaves room for more entries, never fewer of the jobs.
        assert_eq!(p.doc.experience.len(), 3, "{cap}");
    }
}

#[test]
fn fill_skill_lines_adds_the_users_other_confirmed_skills_and_keeps_every_category() {
    let ws = workspace();
    let on = plan_with(&ws, AssemblyRules::default(), &tailor::EstimateFit);
    let line = |p: &TailorPlan, cat: &str| {
        p.doc
            .skills
            .iter()
            .find(|l| l.category == cat)
            .map(|l| l.items.clone())
            .unwrap_or_default()
    };
    // The posting's skills come first in each line.
    let langs = line(&on, "Languages");
    assert!(langs[..2].contains(&"Rust".to_string()) && langs[..2].contains(&"Go".to_string()));
    // Then the user's other confirmed skills: Python is neither asked for nor evidenced.
    assert!(line(&on, "Languages").contains(&"Python".to_string()));
    assert!(line(&on, "Frameworks/Libraries").contains(&"React".to_string()));
    assert!(line(&on, "Tools/Platforms").contains(&"Git".to_string()));
    assert_eq!(on.doc.skills.len(), 4, "every category with a skill");
    let off = plan_with(
        &ws,
        AssemblyRules {
            fill_skill_lines: false,
            ..AssemblyRules::default()
        },
        &tailor::EstimateFit,
    );
    assert!(!line(&off, "Languages").contains(&"Python".to_string()));
    assert!(line(&off, "Languages").contains(&"Rust".to_string()));
    // Never an unconfirmed skill.
    for p in [&on, &off] {
        assert!(
            !p.doc
                .skills
                .iter()
                .flat_map(|l| &l.items)
                .any(|i| i == "Kubernetes")
        );
    }
}

/// Round 4 correction: after the longest fitting run, every later addition is tried (the old
/// search tried eight and stopped). An entry whose every layout fails (as if the renderer could
/// not lay it out) is skipped; everything after it still goes in.
#[test]
fn every_remaining_addition_is_tried_after_one_does_not_fit() {
    let ws = workspace();
    let calls = Cell::new(0usize);
    let fit = |d: &ResumeDoc| {
        calls.set(calls.get() + 1);
        !d.experience.iter().any(|e| e.note_id == "pellmont")
    };
    let p = plan_with(&ws, AssemblyRules::default(), &fit);
    assert!(!entry_ids(&p.doc.experience).contains(&"pellmont"));
    for n in ws.notes.iter().filter(|n| n.id != "pellmont") {
        let usable = n.bullets.iter().filter(|b| b.confirmed).count().min(4);
        let on = p
            .doc
            .experience
            .iter()
            .chain(&p.doc.projects)
            .find(|e| e.note_id == n.id)
            .map_or(0, |e| e.bullets.len());
        assert_eq!(on, usable, "{}", n.id);
    }
    // Pellmont's four candidates did not fit; nothing else was left out for room.
    assert_eq!(p.fill.did_not_fit, 4, "{:?}", p.fill);
    assert!(!p.fill.ran_out_of_material);
    let bullets: usize = ws.notes.iter().map(|n| n.bullets.len()).sum();
    assert!(
        calls.get() <= max_fit_tests(bullets),
        "{} tests",
        calls.get()
    );
}

/// Round 4 correction: whether a bullet is proposed is read from its own note. A repository's
/// proposal in another note that copies a confirmed bullet's text word for word never hides
/// the confirmed one.
#[test]
fn a_proposal_elsewhere_with_the_same_text_does_not_hide_a_confirmed_bullet() {
    let mut ws = workspace();
    let copied = ws.notes.iter().find(|n| n.id == "quarry").unwrap().bullets[0].clone();
    ws.notes.push(ProjectNote {
        id: "quarry-repo".into(),
        name: "quarry-tools".into(),
        kind: NoteKind::Project,
        bullets: vec![NoteBullet {
            id: "quarry-repo-r1-1".into(),
            confirmed: false,
            origin: BulletOrigin::Repo {
                source_id: "repo-quarry".into(),
            },
            ..copied.clone()
        }],
        ..ProjectNote::default()
    });
    let roomy = |_: &ResumeDoc| true;
    let p = plan_with(&ws, AssemblyRules::default(), &roomy);
    assert!(ids(&p.doc).contains(&copied.id), "{:?}", ids(&p.doc));
    assert!(!ids(&p.doc).contains(&"quarry-repo-r1-1".to_string()));
    assert!(!entry_ids(&p.doc.projects).contains(&"quarry-repo"));
}

/// Round 4 correction: the plan says how the page filled. A roomy page with every candidate in
/// ran out of material; the counts say what the rules kept off.
#[test]
fn the_plan_says_when_the_bank_ran_out() {
    let ws = workspace();
    let roomy = |_: &ResumeDoc| true;
    let p = plan_with(&ws, AssemblyRules::default(), &roomy);
    assert!(p.fill.ran_out_of_material, "{:?}", p.fill);
    assert_eq!(p.fill.did_not_fit, 0);
    assert_eq!(p.fill.unconfirmed, 1, "hg-proposed");
    // Harrowgate and Pellmont hold five confirmed bullets each, one past the cap of four.
    assert_eq!(p.fill.over_cap, 2);
    // The estimate measures: a full page did not run out.
    let full = plan_with(&ws, AssemblyRules::default(), &tailor::EstimateFit);
    assert!(!full.fill.ran_out_of_material, "{:?}", full.fill);
    assert!(
        full.fill.bottom_pct.is_some_and(|b| b >= 90),
        "{:?}",
        full.fill
    );
    // With fill_page off the core is the plan, never "ran out".
    let off = plan_with(
        &ws,
        AssemblyRules {
            fill_page: false,
            ..AssemblyRules::default()
        },
        &roomy,
    );
    assert!(!off.fill.ran_out_of_material);
}

/// Round 4 correction (item 6): topics (`infrastructure`, `observability`, `distributed
/// systems`) rank the bullets, but they are never required or missing skills, never counted in
/// the résumé's coverage and never bolded.
#[test]
fn topics_rank_bullets_but_are_never_missing_skills() {
    let mut ws = workspace();
    let sb = ws.notes.iter_mut().find(|n| n.id == "sketchbook").unwrap();
    sb.bullets[0].text =
        "Added observability to the drawing sync with one trace per stroke.".into();
    let t = parse_posting(
        "Platform Engineer at Fennick\n\nRequirements\n- Distributed systems and infrastructure experience\n- Observability\n- Rust\n- Kubernetes\n",
        &ParseHints {
            company: Some("Fennick".into()),
            role: Some("Platform Engineer".into()),
            ..ParseHints::default()
        },
    );
    let aliases = AliasTable::with_skills(&ws.skills);
    let roomy = |_: &ResumeDoc| true;
    let p = plan_tailor_fit(
        &TailorInput {
            ws: &ws,
            target: &t,
            versions: &[],
            settings: &settings(AssemblyRules::default()),
            aliases: &aliases,
        },
        &roomy,
    );
    let topics = ["infrastructure", "observability", "distributed systems"];
    let all: Vec<&String> = p
        .coverage
        .covered
        .iter()
        .chain(&p.coverage.missing)
        .collect();
    for topic in topics {
        assert!(
            !all.iter().any(|k| k.eq_ignore_ascii_case(topic)),
            "{topic} in {:?}",
            p.coverage
        );
        assert!(!p.gaps.iter().any(|k| k.eq_ignore_ascii_case(topic)));
    }
    // Real skills still count: Rust is covered, Kubernetes (only proposed) is missing.
    assert!(
        p.coverage.covered.iter().any(|k| k == "Rust"),
        "{:?}",
        p.coverage
    );
    assert!(
        p.coverage.missing.iter().any(|k| k == "Kubernetes"),
        "{:?}",
        p.coverage
    );
    // Nor in the job's skills: never required, never missing.
    let read = nv_core::skills::posting_skills(
        &ws.skills,
        &t,
        &nv_core::skills::KeywordRules::of_skills(&ws.skills),
    );
    for topic in topics {
        assert!(
            !read
                .must
                .iter()
                .any(|a| a.keyword.eq_ignore_ascii_case(topic))
        );
        assert!(
            !read
                .overlap
                .missing_must
                .iter()
                .any(|k| k.eq_ignore_ascii_case(topic))
        );
    }
    // The topic ranks the bullet: Sketchbook (observability work) now comes before the
    // projects the posting finds nothing in.
    let projects = entry_ids(&p.doc.projects);
    let at = |id: &str| projects.iter().position(|x| *x == id).unwrap();
    assert!(at("sketchbook") < at("lanternfish"), "{projects:?}");
    assert!(at("sketchbook") < at("quarry"), "{projects:?}");
    // Not bolded.
    for b in p.doc.projects.iter().flat_map(|e| &e.bullets) {
        assert!(
            !b.text.to_lowercase().contains("**observability**"),
            "{}",
            b.text
        );
    }
}

#[test]
fn bold_goes_only_on_real_keywords() {
    let mut ws = workspace();
    // A bullet whose own bold is on a word that is no skill.
    let qy = ws.notes.iter_mut().find(|n| n.id == "quarry").unwrap();
    qy.bullets[0].text = "Moved the **whole archive** onto PostgreSQL with no downtime.".into();
    // A page with room for everything, so every bullet is seen.
    let roomy = |_: &ResumeDoc| true;
    let p = plan_with(&ws, AssemblyRules::default(), &roomy);
    let k = target_keywords(&target());
    for e in p.doc.experience.iter().chain(&p.doc.projects) {
        for b in &e.bullets {
            for (i, part) in b.text.split("**").enumerate() {
                if i % 2 == 1 {
                    assert!(
                        k.iter().any(|kw| kw.eq_ignore_ascii_case(part))
                            && !nv_core::lexicon::is_domain(part),
                        "{part} bold in {}",
                        b.text
                    );
                }
            }
        }
    }
    let moved = p
        .doc
        .projects
        .iter()
        .flat_map(|e| &e.bullets)
        .find(|b| b.id == "qy-0")
        .unwrap();
    assert_eq!(
        moved.text,
        "Moved the whole archive onto **PostgreSQL** with no downtime."
    );
}
