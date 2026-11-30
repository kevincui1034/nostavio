//! Render the fictional demo résumé (and a demo letter) with both engines, for the side-by-side
//! comparison. Dev tool, not shipped.
//!
//! ```sh
//! cargo run -p nv-render --example compare -- <out_dir> [version_id]
//! ```
//!
//! Writes `<id>-typst.pdf`, `<id>-latex.pdf`, `<id>.tex`, `letter-typst.pdf`,
//! `letter-latex.pdf` and prints timings to stderr.

use std::path::PathBuf;
use std::time::Instant;

use nv_render::{
    LatexRenderer, LetterDoc, Renderer, TemplateRef, TypstRenderer, page_count, verify,
};

fn demo_letter(ws: &nv_core::demo::DemoWorkspace) -> LetterDoc {
    let id = &ws.view.identity;
    LetterDoc {
        name: id.name.clone(),
        contact: vec![
            id.phone.clone(),
            id.email.clone(),
            id.linkedin.clone(),
            id.github.clone(),
            id.website.clone(),
        ],
        date: "November 20, 2026".into(),
        company: "Fernway".into(),
        role: "Senior Platform Engineer".into(),
        body: [
            "I'm a platform engineer applying for the Senior Platform Engineer role on Fernway's infrastructure team. Fernway's routing product is the kind of system I like working on: lots of small services that have to stay fast and boring under load.",
            "Most of my work has centred on owning systems end to end. At Brightwater Freight I moved our services onto a shared deploy platform and spent a lot of time on the parts nobody sees, like alerts that page the right person and runbooks that make a 3am page short. I've learned that the hard part is rarely the code; it's making the system easy to reason about when something goes wrong.",
            "I write mostly Rust and Go, and I'm comfortable in Kubernetes, Terraform and PostgreSQL. More than anything, I want to work on a team that treats reliability as a product feature. Thank you for considering my application, and I'd welcome the chance to talk further.",
        ]
        .join("\n\n"),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "render-out".into()));
    let version = args.next().unwrap_or_else(|| "v-platform".into());
    std::fs::create_dir_all(&out)?;
    let ws = nv_core::demo::workspace();
    let v = ws
        .version(&version)
        .ok_or_else(|| format!("no demo version {version}"))?;
    let doc = &v.doc;
    let templates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates");
    let aliases = nv_core::AliasTable::with_skills(&ws.view.skills);
    let keywords: Vec<String> = doc
        .skills
        .iter()
        .flat_map(|s| s.items.iter().cloned())
        .collect();

    let t0 = Instant::now();
    let typst = TypstRenderer::new(templates)?;
    let first = typst.render(doc, &TemplateRef::jake())?;
    let cold = t0.elapsed();
    let t1 = Instant::now();
    let runs = 5;
    for _ in 0..runs {
        typst.render(doc, &TemplateRef::jake())?;
    }
    let warm = t1.elapsed() / runs;
    std::fs::write(out.join(format!("{version}-typst.pdf")), &first.pdf)?;
    let checks = verify(&first.pdf, &keywords, &aliases);
    eprintln!(
        "typst: {} page(s), {} bytes, cold {:?}, warm {:?}, ats_clean {}, strays {:?}, coverage {:?}",
        first.pages,
        first.pdf.len(),
        cold,
        warm,
        checks.ats_clean,
        checks.strays,
        checks.coverage.as_ref().map(|c| c.label())
    );

    std::fs::write(
        out.join(format!("{version}.tex")),
        LatexRenderer::emit_tex(doc),
    )?;
    let latex = LatexRenderer::discover(std::env::temp_dir().join("nv-render-compare"));
    let t2 = Instant::now();
    match latex.render(doc, &TemplateRef::jake_latex()) {
        Ok(r) => {
            let took = t2.elapsed();
            std::fs::write(out.join(format!("{version}-latex.pdf")), &r.pdf)?;
            let c = verify(&r.pdf, &keywords, &aliases);
            eprintln!(
                "latex: {} page(s), {} bytes, {:?}, ats_clean {}, strays {:?}, coverage {:?}",
                page_count(&r.pdf)?,
                r.pdf.len(),
                took,
                c.ats_clean,
                c.strays,
                c.coverage.as_ref().map(|c| c.label())
            );
        }
        Err(e) => eprintln!("latex: {e}"),
    }

    let letter = demo_letter(&ws);
    let tl = Instant::now();
    let lt = typst.render_letter(&letter, &TemplateRef::jake())?;
    eprintln!("typst letter: {} page(s), {:?}", lt.pages, tl.elapsed());
    std::fs::write(out.join("letter-typst.pdf"), &lt.pdf)?;
    std::fs::write(
        out.join("letter.tex"),
        LatexRenderer::emit_letter_tex(&letter),
    )?;
    match latex.render_letter(&letter, &TemplateRef::jake_latex()) {
        Ok(r) => {
            eprintln!("latex letter: {} page(s)", r.pages);
            std::fs::write(out.join("letter-latex.pdf"), &r.pdf)?;
        }
        Err(e) => eprintln!("latex letter: {e}"),
    }
    Ok(())
}
