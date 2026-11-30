//! The `RebuildTemplate` prompt tells the model how a Typst template receives the résumé. This
//! checks that contract against the real renderer: a minimal template written only from what the
//! prompt says renders the demo résumé through `nv_render::TypstRenderer`. All data is fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use nv_agent::Task;
use nv_agent::tasks::{RebuildTemplateInput, RebuildTemplateOutput, check_rebuild_template};
use nv_render::{Engine, Renderer, TemplateRef, TypstRenderer, pdf_text};

/// Written from the prompt's contract alone: the field names, the item and run shapes, and the
/// fonts it lists.
const MINIMAL: &str = r#"#let doc = sys.inputs.at("doc", default: (name: "", contact: (), education: (), experience: (), projects: (), skills: ()))
#set page(paper: "us-letter", margin: 0.5in)
#set text(font: "Latin Modern Roman", size: 10pt)
#let item(i) = if i.kind == "text" { text(i.text) } else { link(i.url, i.text) }
#let runs(b) = for r in b { if r.bold { strong(r.text) } else { text(r.text) } }
#align(center, text(size: 20pt, doc.name))
#for line in doc.contact [ #align(center, line.map(item).join(" | ")) ]
#if doc.education.len() > 0 [
  == Education
  #for e in doc.education [
    #text(e.school) #h(1fr) #text(e.dates) \
    #text(e.degree) #if e.coursework != "" [ \ #text(e.coursework) ]
  ]
]
#for (title, entries) in (("Experience", doc.experience), ("Projects", doc.projects)) [
  #if entries.len() > 0 [
    == #title
    #for e in entries [
      #strong(e.heading) #text(e.sub) #h(1fr) #text(e.dates) #if e.link != none [ #item(e.link) ]
      #list(..e.bullets.map(runs))
    ]
  ]
]
#if doc.skills.len() > 0 [
  == Skills
  #for l in doc.skills [ #strong(l.category): #text(l.items) \ ]
]
"#;

#[test]
fn the_prompt_states_the_renderers_contract() {
    let p = Task::RebuildTemplate.prompt_prefix();
    for needle in [
        r#"sys.inputs.at("doc""#,
        "doc.contact",
        "(text: string, kind:",
        "url: string",
        "doc.education",
        "coursework: string",
        "doc.experience and doc.projects",
        "link: none",
        "a run is (text: string",
        "bold: bool",
        "doc.skills",
        "items: string",
        "Latin Modern Roman",
        "options.full_line_bullets",
    ] {
        assert!(p.contains(needle), "the prompt does not say `{needle}`");
    }
    // The old, wrong contract is gone.
    assert!(!p.contains("sys.inputs.resume"));
    assert!(!p.contains("json(bytes"));
}

#[test]
fn a_template_written_to_the_prompt_renders() {
    // It passes the content checks the host runs on the model's answer.
    let checked = check_rebuild_template(
        &RebuildTemplateInput {
            resume_text: "Sample Person\nEXPERIENCE\nSample role at a sample employer\n".into(),
        },
        RebuildTemplateOutput {
            typst_source: MINIMAL.into(),
        },
    )
    .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let renderer = TypstRenderer::new(dir.path().to_path_buf()).unwrap();
    let template = TemplateRef {
        id: "rebuilt-sample".into(),
        engine: Engine::Typst,
        source: Some(checked.typst_source),
        full_line_bullets: false,
    };
    let ws = nv_core::demo::workspace();
    let doc = &ws.versions[0].doc;
    let out = renderer.render(doc, &template).unwrap();
    assert_eq!(out.pages, 1);
    let text = pdf_text(&out.pdf).unwrap();
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains(&doc.name), "{flat}");
    assert!(flat.contains(&doc.experience[0].heading), "{flat}");
    assert!(flat.contains(&doc.skills[0].category), "{flat}");
    // A bullet's runs are printed as text, bold markers removed.
    let first_bullet = doc.experience[0].bullets[0].text.replace("**", "");
    let start: String = first_bullet
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(flat.contains(&start), "missing `{start}` in {flat}");
}
