//! Round 4 (`nostavio-port-fixes.md` §3.4, D5): the assembly filled against the real renderer's
//! page count (`nv_render::page_test`). A bank with three jobs and four projects against a
//! fictional posting fills the page (the last line in the bottom tenth) and stays on one page;
//! the current job is present; an unconfirmed bullet never appears; the layouts are bounded and
//! the whole assembly is timed on the demo bank. Every person, employer and project is invented.
#![cfg(feature = "typst")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nv_core::tailor::max_fit_tests;
use nv_core::*;
use nv_render::{PageFill, Renderer, TemplateRef, TypstRenderer, page_test};

fn renderer() -> TypstRenderer {
    TypstRenderer::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates")).unwrap()
}

/// The renderer, counting its layouts.
struct Counting {
    inner: TypstRenderer,
    layouts: AtomicUsize,
}

impl Renderer for Counting {
    fn render(&self, doc: &ResumeDoc, t: &TemplateRef) -> nv_render::Result<nv_render::Rendered> {
        self.inner.render(doc, t)
    }
    fn render_letter(
        &self,
        l: &nv_render::LetterDoc,
        t: &TemplateRef,
    ) -> nv_render::Result<nv_render::Rendered> {
        self.inner.render_letter(l, t)
    }
    fn measure(&self, doc: &ResumeDoc, t: &TemplateRef) -> Option<nv_render::Result<PageFill>> {
        self.layouts.fetch_add(1, Ordering::SeqCst);
        self.inner.measure(doc, t)
    }
}

fn bullet(id: &str, text: String, confirmed: bool) -> NoteBullet {
    NoteBullet {
        id: id.into(),
        text,
        verified: true,
        confirmed,
        origin: BulletOrigin::User,
    }
}

/// Bullets of one and two printed lines, so the page can be filled closely.
fn bullets(prefix: &str, what: &str, n: usize) -> Vec<NoteBullet> {
    (0..n)
        .map(|i| {
            let text = if i % 2 == 0 {
                format!(
                    "Rebuilt the {what} path so {} regional depots publish schedules without manual exports, cutting the nightly run from {}0 minutes to {}.",
                    i + 3,
                    i + 5,
                    i + 2
                )
            } else {
                format!("Cut {what} alert noise by {}0% with one shared runbook.", i + 2)
            };
            bullet(&format!("{prefix}-{i}"), text, true)
        })
        .collect()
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
        link: if kind == NoteKind::Project {
            format!("{id}.example")
        } else {
            String::new()
        },
        tech: tech.iter().map(|t| t.to_string()).collect(),
        bullets,
        ..ProjectNote::default()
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

fn workspace() -> WorkspaceView {
    use SkillCategory::*;
    let mut hg = note(
        "harrowgate",
        "Harrowgate Logistics",
        NoteKind::Job,
        &["Rust", "Kafka"],
        bullets("hg", "Rust and Kafka routing", 6),
    );
    hg.bullets.push(bullet(
        "hg-proposed",
        "Led the Kubernetes migration of every Rust and Kafka routing service.".into(),
        false,
    ));
    let notes = vec![
        hg,
        note(
            "pellmont",
            "Pellmont Bank",
            NoteKind::Job,
            &["Go", "PostgreSQL"],
            bullets("pm", "Go and PostgreSQL ledger", 6),
        ),
        note(
            "orrin",
            "Orrin Studio",
            NoteKind::Job,
            &["PHP"],
            bullets("or", "PHP storefront", 5),
        ),
        note(
            "tidepool",
            "Tidepool",
            NoteKind::Project,
            &["Rust", "Kafka"],
            bullets("tp", "Rust stream replay", 4),
        ),
        note(
            "lanternfish",
            "Lanternfish",
            NoteKind::Project,
            &["Go"],
            bullets("lf", "Go command-line", 4),
        ),
        note(
            "quarry",
            "Quarry",
            NoteKind::Project,
            &["PostgreSQL"],
            bullets("qy", "PostgreSQL migration", 4),
        ),
        note(
            "sketchbook",
            "Sketchbook",
            NoteKind::Project,
            &[],
            bullets("sb", "drawing", 4),
        ),
    ];
    WorkspaceView {
        identity: Identity {
            name: "Marlow Teague".into(),
            email: "marlow@teague.example".into(),
            phone: "555-0199".into(),
            github: "github.com/marlow-teague-example".into(),
            education: vec![Education {
                school: "Lakemont Institute".into(),
                degree: "BS Computer Science".into(),
                dates: "2015 – 2019".into(),
                location: "Portland, OR".into(),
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
            skill("Rust", Languages),
            skill("Go", Languages),
            skill("PHP", Languages),
            skill("Python", Languages),
            skill("SQL", Languages),
            skill("React", FrameworksLibraries),
            skill("Tokio", FrameworksLibraries),
            skill("PostgreSQL", Database),
            skill("Kafka", Database),
            skill("Redis", Database),
            skill("Docker", ToolsPlatforms),
            skill("Terraform", ToolsPlatforms),
            skill("Git", ToolsPlatforms),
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

fn plan(ws: &WorkspaceView, t: &Target, settings: &Settings, r: &dyn Renderer) -> TailorPlan {
    let aliases = AliasTable::with_skills(&ws.skills);
    let template = TemplateRef::jake();
    let fit = page_test(r, &template);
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

#[test]
fn three_jobs_and_four_projects_fill_one_page_to_its_bottom_tenth() {
    let ws = workspace();
    let r = Counting {
        inner: renderer(),
        layouts: AtomicUsize::new(0),
    };
    let settings = Settings {
        gap_fill: GapFill::Off,
        ..Settings::default()
    };
    renderer()
        .measure_doc(&ResumeDoc::default(), &TemplateRef::jake())
        .unwrap();
    let started = Instant::now();
    let p = plan(&ws, &target(), &settings, &r);
    let took = started.elapsed();
    // A debug build lays out several times slower than the app's release build.
    let bound = Duration::from_secs(if cfg!(debug_assertions) { 10 } else { 2 });
    assert!(took < bound, "{took:?}");
    let m = renderer()
        .measure_doc(&p.doc, &TemplateRef::jake())
        .unwrap();
    assert_eq!(m.pages, 1, "{m:?}");
    assert!(
        m.bottom >= 0.9,
        "the last line ends at {:.3} of the page",
        m.bottom
    );
    // The current job is present, first.
    assert_eq!(p.doc.experience[0].note_id, "harrowgate");
    // The unconfirmed bullet never appears.
    assert!(
        !p.doc
            .experience
            .iter()
            .flat_map(|e| &e.bullets)
            .any(|b| b.id == "hg-proposed")
    );
    // The real PDF agrees: one page.
    let pdf = renderer().render(&p.doc, &TemplateRef::jake()).unwrap();
    assert_eq!(pdf.pages, 1);
    // The layouts are bounded.
    let n: usize = ws.notes.iter().map(|n| n.bullets.len()).sum();
    let used = r.layouts.load(Ordering::SeqCst);
    assert!(
        used <= max_fit_tests(n),
        "{used} layouts, bound {}",
        max_fit_tests(n)
    );
    eprintln!(
        "assembly: {used} layouts (bound {}) in {took:?}, last line at {:.3} of the page",
        max_fit_tests(n),
        m.bottom
    );
}

#[test]
fn the_rules_switched_off_still_give_one_page() {
    let ws = workspace();
    let r = renderer();
    for assembly in [
        AssemblyRules {
            fill_page: false,
            ..AssemblyRules::default()
        },
        AssemblyRules {
            keep_current_jobs: false,
            ..AssemblyRules::default()
        },
        AssemblyRules {
            max_bullets_per_entry: 2,
            ..AssemblyRules::default()
        },
        AssemblyRules {
            fill_skill_lines: false,
            ..AssemblyRules::default()
        },
    ] {
        let settings = Settings {
            assembly,
            gap_fill: GapFill::Off,
            ..Settings::default()
        };
        let p = plan(&ws, &target(), &settings, &r);
        let m = r.measure_doc(&p.doc, &TemplateRef::jake()).unwrap();
        assert_eq!(m.pages, 1, "{assembly:?}");
        for e in p.doc.experience.iter().chain(&p.doc.projects) {
            assert!(e.bullets.len() <= usize::from(assembly.max_bullets_per_entry));
        }
    }
}

/// The whole assembly on the demo bank against the real renderer, timed: under the spec's two
/// seconds, even in a debug build (the time is printed).
#[test]
fn a_full_assembly_on_the_demo_bank_is_quick() {
    let ws = nv_core::demo::workspace();
    let r = renderer();
    // Warm the fonts and the template once, as the running host has.
    r.measure_doc(&ws.versions[0].doc, &TemplateRef::jake())
        .unwrap();
    for board in ["fernway", "saltmarsh", "halden"] {
        let p = ws.postings.iter().find(|p| p.key.board == board).unwrap();
        let t = nv_core::facts::target_of(p, ws.now);
        let started = Instant::now();
        let plan = plan(&ws.view, &t, &ws.settings, &r);
        let took = started.elapsed();
        eprintln!("assembly on the demo bank ({board}): {took:?}");
        assert!(took < Duration::from_secs(2), "{took:?}");
        let m = r.measure_doc(&plan.doc, &TemplateRef::jake()).unwrap();
        assert_eq!(m.pages, 1);
    }
}
