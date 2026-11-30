//! Round 4 correction (item 1): the assembly on a bank shaped like the port test's real one,
//! against the real renderer (Jake's template). Every person, employer, project and posting
//! here is invented.
//!
//! The shape: three jobs (two current, one a short internship), four projects (one made by a
//! repository scan whose bullets are all still proposed), 19 bullets, a posting whose keywords
//! match only some entries. The database came from the previous version, so one current job's
//! note has no line in the identity's jobs list (its second import replaced the identity).
//!
//! What is asserted: the page fills to its bottom tenth and stays on one page; every bullet and
//! entry left out is unconfirmed (proposed, `(verify)`, or naming an unconfirmed skill), past
//! the user's per-entry cap, or would not have fitted (checked by adding it to the result and
//! laying it out again). The demo bank (the sandbox's persona) does not have the material to
//! reach the bottom tenth: the plan says so (`ran_out_of_material`).
#![cfg(feature = "typst")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use nv_core::*;
use nv_render::{TemplateRef, TypstRenderer, page_test};

fn renderer() -> TypstRenderer {
    TypstRenderer::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates")).unwrap()
}

fn b(id: &str, text: &str, confirmed: bool, origin: BulletOrigin) -> NoteBullet {
    NoteBullet {
        id: id.into(),
        text: text.into(),
        verified: true,
        confirmed,
        origin,
    }
}

fn r() -> BulletOrigin {
    BulletOrigin::Resume {
        file: "fenwick_resume.pdf".into(),
    }
}

fn repo() -> BulletOrigin {
    BulletOrigin::Repo {
        source_id: "repo-kelp-notes".into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn note(
    id: &str,
    name: &str,
    kind: NoteKind,
    role: &str,
    dates: &str,
    tech: &[&str],
    bullets: Vec<NoteBullet>,
    source: SourceKind,
) -> ProjectNote {
    ProjectNote {
        id: id.into(),
        name: name.into(),
        kind,
        role: role.into(),
        dates: dates.into(),
        link: if kind == NoteKind::Project {
            format!("code.example/fenwick/{id}")
        } else {
            String::new()
        },
        tech: tech.iter().map(|t| t.to_string()).collect(),
        bullets,
        source: NoteSource {
            kind: source,
            reference: "imported resume".into(),
            last_synced: None,
        },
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
        location: "Tacoma, WA".into(),
        link: String::new(),
    }
}

/// The bank as the previous version left it: the current job at Fernhollow has its note (five
/// confirmed bullets) but no line in `identity.experiences`.
fn damaged() -> WorkspaceView {
    use SkillCategory::*;
    let notes = vec![
        note(
            "fernhollow",
            "Fernhollow Analytics",
            NoteKind::Job,
            "AI Engineer",
            "Jan 2025 – Present",
            &["Python", "LLM APIs", "RAG", "PostgreSQL"],
            vec![
                b(
                    "fernhollow-1",
                    "Built a retrieval pipeline over 40,000 support articles with LLM APIs and RAG, answering 70% of tier-one tickets without a human handoff and cutting the median first reply from nine hours to four minutes.",
                    true,
                    r(),
                ),
                b(
                    "fernhollow-2",
                    "Wrote an evaluation harness in Python that scores every prompt change against 600 labelled questions before it ships, so a regression is caught in review instead of by a customer.",
                    true,
                    r(),
                ),
                b(
                    "fernhollow-3",
                    "Moved embeddings from a hosted index to PostgreSQL with pgvector, cutting the monthly bill by 60% at the same recall and removing one vendor from the incident path.",
                    true,
                    r(),
                ),
                b(
                    "fernhollow-4",
                    "Added request tracing and cost dashboards so each of the five product teams sees its own model spend by the day and can set its own alerts.",
                    true,
                    r(),
                ),
                b(
                    "fernhollow-5",
                    "Ran weekly reviews of failed answers with the support leads and turned them into 120 new test cases for the harness.",
                    true,
                    r(),
                ),
            ],
            SourceKind::Import,
        ),
        note(
            "brackenridge",
            "Brackenridge Co-op",
            NoteKind::Job,
            "Software Engineer (part-time)",
            "Sep 2024 – Present",
            &["TypeScript", "React", "Node.js"],
            vec![
                b(
                    "brackenridge-1",
                    "Rebuilt the member portal in TypeScript and React, taking the sign-up flow from eleven steps to four and lifting completed sign-ups by a third in the first month.",
                    true,
                    r(),
                ),
                b(
                    "brackenridge-2",
                    "Wrote a Node.js job that reconciles 3,000 monthly payments against the bank export and flags every mismatch to the treasurer by morning.",
                    true,
                    r(),
                ),
                b(
                    "brackenridge-3",
                    "Set up preview deployments for every pull request so the volunteer reviewers try each change in a browser before it merges.",
                    true,
                    r(),
                ),
                b(
                    "brackenridge-4",
                    "Cut page load time on the events calendar from 4.1 seconds to 0.9 by caching the venue lookups and lazy-loading the map.",
                    true,
                    r(),
                ),
            ],
            SourceKind::Import,
        ),
        note(
            "lumenfield",
            "Lumenfield Labs",
            NoteKind::Job,
            "Software Engineering Intern",
            "Jun 2024 – Aug 2024",
            &["Java", "Spring"],
            vec![
                b(
                    "lumenfield-1",
                    "Added pagination and filtering to the inventory service in Java and Spring, used by four internal tools and the warehouse handhelds.",
                    true,
                    r(),
                ),
                b(
                    "lumenfield-2",
                    "Wrote integration tests for the order endpoints that caught two double-charge bugs before the holiday release.",
                    true,
                    r(),
                ),
                b(
                    "lumenfield-3",
                    "Documented the service's error codes and on-call checks for the team that took it over after the internship.",
                    true,
                    r(),
                ),
            ],
            SourceKind::Import,
        ),
        // Made by connecting a folder; every bullet still proposed.
        note(
            "kelp-notes",
            "kelp-notes",
            NoteKind::Project,
            "",
            "",
            &["Python", "SQLite"],
            vec![
                b(
                    "kelp-notes-r1-1",
                    "Indexes markdown notes into a local search database with incremental updates.",
                    false,
                    repo(),
                ),
                b(
                    "kelp-notes-r1-2",
                    "Syncs notes between two folders and marks conflicts for review.",
                    false,
                    repo(),
                ),
            ],
            SourceKind::Local,
        ),
        note(
            "orbit-cards",
            "Orbit Cards",
            NoteKind::Project,
            "Creator",
            "2024",
            &["Python", "FastAPI"],
            vec![
                b(
                    "orbit-cards-1",
                    "Built a spaced-repetition flashcard service in Python with a scheduler that adapts review gaps to each answer and keeps a full history per card.",
                    true,
                    r(),
                ),
                b(
                    "orbit-cards-2",
                    "Generated practice cards from lecture slides with LLM APIs, with every card checked by a person before it is used.",
                    true,
                    r(),
                ),
            ],
            SourceKind::Import,
        ),
        note(
            "tallyho",
            "Tallyho",
            NoteKind::Project,
            "Creator",
            "2023",
            &["Go"],
            vec![
                b(
                    "tallyho-1",
                    "Wrote a command-line expense splitter in Go that settles a trip's debts in the fewest transfers.",
                    true,
                    r(),
                ),
                // Names a skill only the folder scan proposed: held back until it is confirmed.
                b(
                    "tallyho-2",
                    "Kept each trip in a single SQLite file so a group can share it by message.",
                    true,
                    r(),
                ),
            ],
            SourceKind::Import,
        ),
        note(
            "pinewood",
            "Pinewood Board",
            NoteKind::Project,
            "Creator",
            "2023",
            &["C++"],
            vec![b(
                "pinewood-1",
                "Programmed a model-railway controller in C++ that runs six trains on one track without a collision.",
                true,
                r(),
            )],
            SourceKind::Import,
        ),
    ];
    WorkspaceView {
        identity: Identity {
            name: "Marlow Fenwick".into(),
            email: "marlow@fenwick.example".into(),
            phone: "555-0142".into(),
            github: "code.example/fenwick".into(),
            linkedin: "linkedin.example/in/fenwick".into(),
            education: vec![Education {
                school: "Cedar Hollow University".into(),
                degree: "BS Computer Science".into(),
                dates: "Sep 2020 – May 2024".into(),
                location: "Tacoma, WA".into(),
                ..Education::default()
            }],
            coursework: vec![
                "Machine Learning".into(),
                "Databases".into(),
                "Operating Systems".into(),
            ],
            // The damage: no line for Fernhollow.
            experiences: vec![
                job(
                    "brackenridge",
                    "Brackenridge Co-op",
                    "Software Engineer (part-time)",
                    "Sep 2024 – Present",
                ),
                job(
                    "lumenfield",
                    "Lumenfield Labs",
                    "Software Engineering Intern",
                    "Jun 2024 – Aug 2024",
                ),
            ],
            ..Identity::default()
        },
        notes,
        skills: vec![
            skill("Python", Languages, true),
            skill("TypeScript", Languages, true),
            skill("Java", Languages, true),
            skill("Go", Languages, true),
            skill("C++", Languages, true),
            skill("SQL", Languages, true),
            skill("React", FrameworksLibraries, true),
            skill("Node.js", FrameworksLibraries, true),
            skill("Spring", FrameworksLibraries, true),
            skill("PostgreSQL", Database, true),
            skill("LLM APIs", ToolsPlatforms, true),
            skill("RAG", ToolsPlatforms, true),
            skill("Git", ToolsPlatforms, true),
            skill("Docker", ToolsPlatforms, true),
            // Proposed by the folder scan, never confirmed.
            skill("SQLite", Database, false),
        ],
        ..WorkspaceView::default()
    }
}

/// The bank after the host's repair at open (`pair_experiences`).
fn repaired() -> WorkspaceView {
    let mut ws = damaged();
    let added = nv_core::merge::pair_experiences(&mut ws.identity, &ws.notes);
    assert_eq!(added.len(), 1);
    ws
}

/// Keywords that match only some entries (Fernhollow and Orbit Cards; nothing in the
/// internship, the part-time job, Tallyho or Pinewood).
fn posting() -> Target {
    parse_posting(
        "AI Engineer at Quarrywell\n\nWe build search for county records.\n\nRequirements\n- Python\n- LLM experience and RAG\n- PostgreSQL\n\nNice to have\n- Kubernetes\n- observability\n",
        &ParseHints {
            company: Some("Quarrywell".into()),
            role: Some("AI Engineer".into()),
            ..ParseHints::default()
        },
    )
}

fn settings() -> Settings {
    Settings {
        gap_fill: GapFill::Off,
        ..Settings::default()
    }
}

fn plan(ws: &WorkspaceView, t: &Target, settings: &Settings) -> TailorPlan {
    let r = renderer();
    let aliases = AliasTable::with_skills(&ws.skills);
    let template = TemplateRef::jake();
    let fit = page_test(&r, &template);
    plan_tailor_fit(
        &TailorInput {
            ws,
            target: t,
            versions: &[],
            settings,
            aliases: &aliases,
        },
        &fit,
    )
}

fn in_doc(doc: &ResumeDoc, bullet_id: &str) -> bool {
    doc.experience
        .iter()
        .chain(&doc.projects)
        .flat_map(|e| &e.bullets)
        .any(|b| b.id == bullet_id)
}

/// `doc` with `bullet` added under its note's entry (a new entry when the note is not on the
/// page yet: under experience for a job, else under projects).
fn with_bullet(
    doc: &ResumeDoc,
    ws: &WorkspaceView,
    n: &ProjectNote,
    bullet: &NoteBullet,
) -> ResumeDoc {
    let mut d = doc.clone();
    let rb = ResumeBullet {
        id: bullet.id.clone(),
        text: bullet.text.clone(),
        note_id: n.id.clone(),
        bank_id: None,
    };
    let held = d
        .experience
        .iter_mut()
        .chain(d.projects.iter_mut())
        .find(|e| e.note_id == n.id);
    match held {
        Some(e) => e.bullets.push(rb),
        None => {
            let entry = ResumeEntry {
                note_id: n.id.clone(),
                heading: n.name.clone(),
                sub: n.role.clone(),
                dates: n.dates.clone(),
                link: n.link.clone(),
                bullets: vec![rb],
                ..ResumeEntry::default()
            };
            if ws.identity.experiences.iter().any(|e| e.id == n.id) {
                d.experience.push(entry);
            } else {
                d.projects.push(entry);
            }
        }
    }
    d
}

/// Why each bullet of the bank is not on the page; panics on one left out for no reason. Another
/// wording of a bullet its entry has on the page (`tailor::near_duplicate` at `variety`) is a
/// reason.
fn check_left_out(ws: &WorkspaceView, p: &TailorPlan, cap: usize, variety: u8) {
    let r = renderer();
    let unconfirmed_skills: Vec<String> = ws
        .skills
        .iter()
        .filter(|s| !s.confirmed)
        .map(|s| s.name.to_lowercase())
        .collect();
    for n in &ws.notes {
        let entry = p
            .doc
            .experience
            .iter()
            .chain(&p.doc.projects)
            .find(|e| e.note_id == n.id);
        let on_page = entry.map_or(0, |e| e.bullets.len());
        for bl in &n.bullets {
            if in_doc(&p.doc, &bl.id) {
                assert!(bl.confirmed && bl.verified, "{} on the page", bl.id);
                continue;
            }
            let names_unconfirmed = unconfirmed_skills
                .iter()
                .any(|s| hits(&bl.text.to_lowercase(), s));
            if !bl.confirmed || !bl.verified || names_unconfirmed {
                continue;
            }
            let another_wording = entry.is_some_and(|e| {
                e.bullets
                    .iter()
                    .any(|x| nv_core::tailor::near_duplicate(&x.text, &bl.text, variety))
            });
            if another_wording {
                continue;
            }
            if on_page >= cap {
                continue;
            }
            let m = r
                .measure_doc(&with_bullet(&p.doc, ws, n, bl), &TemplateRef::jake())
                .unwrap();
            assert!(
                m.pages > 1,
                "{} ({}) was left out but fits (last line at {:.3})",
                bl.id,
                n.name,
                m.bottom
            );
        }
    }
}

#[test]
fn the_damaged_bank_leaves_out_the_current_job_until_it_is_paired() {
    let ws = damaged();
    let p = plan(&ws, &posting(), &settings());
    assert!(
        !p.doc.experience.iter().any(|e| e.note_id == "fernhollow"),
        "the unpaired job cannot be on the page"
    );
    let m = renderer()
        .measure_doc(&p.doc, &TemplateRef::jake())
        .unwrap();
    eprintln!(
        "damaged bank: last line at {:.3}, fill {:?}",
        m.bottom, p.fill
    );
    // Without the job the bank runs out well above the bottom tenth, and says so.
    assert!(m.bottom < 0.9);
    assert!(p.fill.ran_out_of_material, "{:?}", p.fill);

    let ws = repaired();
    let line = ws
        .identity
        .experiences
        .iter()
        .find(|e| e.id == "fernhollow")
        .unwrap();
    assert_eq!(line.company, "Fernhollow Analytics");
    assert_eq!(line.title, "AI Engineer");
    assert_eq!(line.dates, "Jan 2025 – Present");
    // The newest job first.
    assert_eq!(ws.identity.experiences[0].id, "fernhollow");
    let p = plan(&ws, &posting(), &settings());
    assert_eq!(p.doc.experience[0].note_id, "fernhollow");
    assert_eq!(p.doc.experience[0].bullets.len(), 4, "capped at four");
}

#[test]
fn the_real_shaped_bank_fills_the_page_to_its_bottom_tenth() {
    let ws = repaired();
    let s = settings();
    let p = plan(&ws, &posting(), &s);
    let m = renderer()
        .measure_doc(&p.doc, &TemplateRef::jake())
        .unwrap();
    for e in p.doc.experience.iter().chain(&p.doc.projects) {
        eprintln!("  {} {}", e.heading, e.bullets.len());
    }
    eprintln!(
        "real-shaped bank: last line at {:.3}, fill {:?}, left off {:?}",
        m.bottom, p.fill, p.left_off
    );
    assert_eq!(m.pages, 1);
    assert!(m.bottom >= 0.9, "the last line ends at {:.3}", m.bottom);
    assert!(!p.fill.ran_out_of_material);
    assert_eq!(p.fill.bottom_pct, Some((m.bottom * 100.0).round() as u8));
    // Every current job is in; the proposed project is not.
    for id in ["fernhollow", "brackenridge"] {
        assert!(p.doc.experience.iter().any(|e| e.note_id == id), "{id}");
    }
    assert!(!p.doc.projects.iter().any(|e| e.note_id == "kelp-notes"));
    assert_eq!(p.fill.unconfirmed, 2);
    assert_eq!(p.fill.names_unconfirmed_skill, 1);
    // Item 5: `LLM` is held by the confirmed `LLM APIs`; item 6: `observability` is a topic.
    assert!(
        !p.coverage.missing.iter().any(|k| k == "LLM"),
        "{:?}",
        p.coverage
    );
    assert!(
        !p.coverage
            .missing
            .iter()
            .chain(&p.coverage.covered)
            .any(|k| k.eq_ignore_ascii_case("observability")),
        "{:?}",
        p.coverage
    );
    assert!(p.coverage.missing.iter().any(|k| k == "Kubernetes"));
    let read = nv_core::skills::posting_skills(
        &ws.skills,
        &posting(),
        &nv_core::skills::KeywordRules::of_skills(&ws.skills),
    );
    assert!(
        !read.overlap.missing_must.iter().any(|k| k == "LLM"),
        "{:?}",
        read.overlap
    );
    assert!(
        p.left_off
            .iter()
            .any(|l| l.contains("names SQLite, not a confirmed skill")),
        "{:?}",
        p.left_off
    );
    check_left_out(
        &ws,
        &p,
        usize::from(s.assembly.max_bullets_per_entry),
        s.assembly.variety,
    );
    assert_eq!(
        p.fill.near_duplicates, 0,
        "no bullet here is another's wording"
    );
    // The real PDF agrees: one page.
    let pdf = nv_render::Renderer::render(&renderer(), &p.doc, &TemplateRef::jake()).unwrap();
    assert_eq!(pdf.pages, 1);
}

/// The same bank after a notes-folder import that brought other wordings of two bullets (each
/// written for a different target): each entry keeps one wording, the room goes to the next
/// bullets, and the page still ends in its bottom tenth.
#[test]
fn the_real_shaped_bank_with_variants_keeps_one_wording_and_fills_the_page() {
    let mut ws = repaired();
    let variants: [(&str, &str, &str); 3] = [
        (
            "fernhollow",
            "fernhollow-1b",
            "Built a retrieval pipeline over 40,000 support articles in Python and PostgreSQL that answers 70% of tier-one tickets without a handoff.",
        ),
        (
            "fernhollow",
            "fernhollow-1c",
            "Built a retrieval pipeline over 40,000 support articles that answers most tier-one tickets on its own, cutting first replies to minutes.",
        ),
        (
            "brackenridge",
            "brackenridge-1b",
            "Rebuilt the member portal's sign-up flow in React, from eleven steps to four, lifting completed sign-ups by a third.",
        ),
    ];
    for (note, id, text) in variants {
        let n = ws.notes.iter_mut().find(|n| n.id == note).unwrap();
        n.bullets.push(b(id, text, true, r()));
    }
    let s = settings();
    let p = plan(&ws, &posting(), &s);
    let m = renderer()
        .measure_doc(&p.doc, &TemplateRef::jake())
        .unwrap();
    for e in p.doc.experience.iter().chain(&p.doc.projects) {
        eprintln!("  {} {}", e.heading, e.bullets.len());
    }
    eprintln!(
        "bank with variants: last line at {:.3}, fill {:?}, left off {:?}",
        m.bottom, p.fill, p.left_off
    );
    assert_eq!(m.pages, 1);
    assert!(m.bottom >= 0.9, "the last line ends at {:.3}", m.bottom);
    assert!(!p.fill.ran_out_of_material);
    assert_eq!(p.fill.near_duplicates, 3, "{:?}", p.fill);
    let families: [(&str, &[&str]); 2] = [
        (
            "fernhollow",
            &["fernhollow-1", "fernhollow-1b", "fernhollow-1c"],
        ),
        ("brackenridge", &["brackenridge-1", "brackenridge-1b"]),
    ];
    for (note, family) in families {
        let e = p.doc.experience.iter().find(|e| e.note_id == note).unwrap();
        let n = e
            .bullets
            .iter()
            .filter(|b| family.contains(&b.id.as_str()))
            .count();
        assert_eq!(n, 1, "{note}: one wording of the accomplishment");
    }
    assert_eq!(
        p.left_off
            .iter()
            .filter(|l| l.ends_with("(another wording of a higher-ranked bullet)"))
            .count(),
        3,
        "{:?}",
        p.left_off
    );
    check_left_out(
        &ws,
        &p,
        usize::from(s.assembly.max_bullets_per_entry),
        s.assembly.variety,
    );
    let pdf = nv_render::Renderer::render(&renderer(), &p.doc, &TemplateRef::jake()).unwrap();
    assert_eq!(pdf.pages, 1);
}

/// The sandbox's persona: every eligible bullet fits at four per entry and the page ends above
/// the bottom tenth. The plan says it ran out, and why: one bullet past the cap, three proposed,
/// one `(verify)`.
#[test]
fn the_demo_bank_says_it_ran_out_of_confirmed_material() {
    let demo = nv_core::demo::workspace();
    let s = Settings {
        gap_fill: GapFill::Off,
        ..demo.settings.clone()
    };
    for board in ["fernway", "northcove", "halden", "loomstack"] {
        let post = demo.postings.iter().find(|p| p.key.board == board).unwrap();
        let t = nv_core::facts::target_of(post, demo.now);
        let p = plan(&demo.view, &t, &s);
        let m = renderer()
            .measure_doc(&p.doc, &TemplateRef::jake())
            .unwrap();
        eprintln!(
            "demo {board}: last line at {:.3}, fill {:?}",
            m.bottom, p.fill
        );
        assert_eq!(m.pages, 1);
        if m.bottom < 0.9 {
            assert!(p.fill.ran_out_of_material, "{board}: {:?}", p.fill);
        }
        assert_eq!(p.fill.did_not_fit, 0, "{board}");
        assert_eq!(p.fill.over_cap, 1, "{board}");
        assert_eq!(p.fill.unconfirmed, 3, "{board}");
        assert_eq!(p.fill.unverified, 1, "{board}");
        check_left_out(
            &demo.view,
            &p,
            usize::from(s.assembly.max_bullets_per_entry),
            s.assembly.variety,
        );
        assert_eq!(p.fill.near_duplicates, 0, "{board}");
        // The cap is what binds: at five a job, the one bullet past it goes in too.
        let five = Settings {
            assembly: AssemblyRules {
                max_bullets_per_entry: 5,
                ..s.assembly
            },
            ..s.clone()
        };
        let p5 = plan(&demo.view, &t, &five);
        let m5 = renderer()
            .measure_doc(&p5.doc, &TemplateRef::jake())
            .unwrap();
        eprintln!("demo {board} at five a job: last line at {:.3}", m5.bottom);
        assert_eq!(p5.fill.over_cap, 0, "{board}");
        assert_eq!(m5.pages, 1);
        assert!(m5.bottom > m.bottom, "{board}");
    }
}
