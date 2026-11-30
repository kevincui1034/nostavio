//! Real renders of the fictional demo résumé (Typst always; LaTeX when `pdflatex` exists).
#![allow(clippy::unwrap_used)] // test helpers outside #[test] fns

use std::path::PathBuf;

use nv_core::{AliasTable, ResumeBullet, ResumeDoc, ResumeEntry};
use nv_render::{
    LatexRenderer, LetterDoc, RenderError, Renderer, TemplateRef, ats_scan, fit_one_page,
    page_count, pdf_text, verify,
};

fn templates_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates")
}

fn demo_doc() -> (ResumeDoc, AliasTable) {
    let ws = nv_core::demo::workspace();
    let doc = ws.versions[0].doc.clone();
    (doc, AliasTable::with_skills(&ws.view.skills))
}

fn skills_of(doc: &ResumeDoc) -> Vec<String> {
    doc.skills
        .iter()
        .flat_map(|s| s.items.iter().cloned())
        .collect()
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

#[cfg(feature = "typst")]
mod typst_engine {
    use super::*;
    use nv_render::TypstRenderer;

    fn renderer() -> TypstRenderer {
        TypstRenderer::new(templates_dir()).unwrap()
    }

    #[test]
    fn demo_renders_one_page_and_passes_verify() {
        let (doc, aliases) = demo_doc();
        let r = renderer().render(&doc, &TemplateRef::jake()).unwrap();
        assert_eq!(r.pages, 1);
        assert_eq!(page_count(&r.pdf).unwrap(), 1);
        let keywords = skills_of(&doc);
        let checks = verify(&r.pdf, &keywords, &aliases);
        assert_eq!(checks.pages, Some(1));
        assert_eq!(checks.fits_one_page, Some(true));
        assert!(checks.ats_clean, "strays: {:?}", checks.strays);
        let cov = checks.coverage.unwrap();
        assert!(cov.missing.is_empty(), "missing: {:?}", cov.missing);
        assert_eq!(cov.pct, 100);
    }

    #[test]
    fn pdf_text_round_trip_finds_every_skill_and_heading() {
        let (doc, _) = demo_doc();
        let r = renderer().render(&doc, &TemplateRef::jake()).unwrap();
        let text = pdf_text(&r.pdf).unwrap();
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        for skill in skills_of(&doc) {
            assert!(
                flat.contains(&skill),
                "skill `{skill}` not in the text layer"
            );
        }
        for e in doc.experience.iter().chain(doc.projects.iter()) {
            assert!(flat.contains(&e.heading), "{}", e.heading);
        }
        assert!(!text.contains("**"), "bold markers leaked");
        // Words are separated by real spaces, not run together.
        assert!(flat.contains("cutting a typical deploy from 25 minutes to 4"));
        assert!(ats_scan(&text).0);
    }

    #[test]
    fn same_doc_same_bytes() {
        let (doc, _) = demo_doc();
        let a = renderer().render(&doc, &TemplateRef::jake()).unwrap();
        let b = renderer().render(&doc, &TemplateRef::jake()).unwrap();
        assert_eq!(a.sha256_hex(), b.sha256_hex());
    }

    #[test]
    fn hostile_text_renders_literally() {
        let hostile = [
            "#set page(width: 1cm) #pagebreak() #panic(\"x\")",
            "*not bold* _not emph_ `not raw` $x^2 + y_1$",
            "@not-a-ref <not-a-label> \\backslash \\n = heading",
            "100% & C# {braces} ~tilde^ | pipe // not a comment /* nor this */",
            "#{ \"code\" } #let x = 1 [brackets] \"quotes\" 'apostrophe'",
        ];
        let mut doc = ResumeDoc {
            name: "Ada #Lovelace_ $1".into(),
            contact: vec!["555-0100".into(), "ada@#mail.example".into()],
            ..ResumeDoc::default()
        };
        doc.experience.push(ResumeEntry {
            note_id: "x".into(),
            heading: "Acme <Corp> & *Sons*".into(),
            sub: "Engineer_#1".into(),
            dates: "2020 - 2021".into(),
            location: "$City".into(),
            link: String::new(),
            bullets: hostile
                .iter()
                .enumerate()
                .map(|(i, t)| ResumeBullet {
                    id: format!("h{i}"),
                    text: (*t).to_string(),
                    note_id: "x".into(),
                    bank_id: None,
                })
                .collect(),
        });
        doc.experience[0].bullets.push(ResumeBullet {
            id: "bold".into(),
            text: "Kept **bold** and a lone ** marker".into(),
            note_id: "x".into(),
            bank_id: None,
        });
        let r = renderer().render(&doc, &TemplateRef::jake()).unwrap();
        assert_eq!(r.pages, 1, "markup must not have been interpreted");
        let text = squash(&pdf_text(&r.pdf).unwrap());
        for h in hostile {
            assert!(text.contains(&squash(h)), "`{h}` not literal in {text}");
        }
        for s in [
            "Ada#Lovelace_$1",
            "Acme<Corp>&*Sons*",
            "Engineer_#1",
            "$City",
        ] {
            assert!(text.contains(s), "`{s}` missing from {text}");
        }
        assert!(text.contains("Keptboldandalone**marker"), "{text}");
    }

    #[test]
    fn overlong_doc_is_trimmed_to_one_page() {
        let (mut doc, _) = demo_doc();
        let pad = |e: &mut ResumeEntry, n: usize| {
            let base = e.bullets.clone();
            let mut i = 0;
            while e.bullets.len() < n {
                let mut b = base[i % base.len()].clone();
                b.id = format!("{}-extra{}", b.id, e.bullets.len());
                e.bullets.push(b);
                i += 1;
            }
        };
        for e in &mut doc.experience {
            pad(e, 10);
        }
        let ws = nv_core::demo::workspace();
        // A third project: the other demo version's projects not already on this one.
        let mut extra = ws.versions[1].doc.projects.clone();
        extra.retain(|p| doc.projects.iter().all(|q| q.note_id != p.note_id));
        doc.projects.extend(extra);
        assert!(doc.projects.len() >= 3);
        for e in &mut doc.projects {
            pad(e, 3);
        }
        let r = renderer();
        let before = r.render(&doc, &TemplateRef::jake()).unwrap();
        assert!(before.pages > 1, "fixture should overflow");
        let (fitted, rendered, dropped) =
            fit_one_page(doc.clone(), &r, &TemplateRef::jake()).unwrap();
        assert_eq!(rendered.pages, 1);
        assert_eq!(page_count(&rendered.pdf).unwrap(), 1);
        assert!(!dropped.is_empty());
        eprintln!("fit_one_page dropped: {dropped:?}");
        // Project bullets go first.
        assert!(dropped[0].contains("-extra"), "{dropped:?}");
        let before_ids: usize = doc
            .experience
            .iter()
            .chain(doc.projects.iter())
            .map(|e| e.bullets.len())
            .sum();
        let after_ids: usize = fitted
            .experience
            .iter()
            .chain(fitted.projects.iter())
            .map(|e| e.bullets.len())
            .sum();
        assert!(after_ids < before_ids);
        for job in &fitted.experience {
            assert!(
                job.bullets.len() >= 3,
                "{} cut to {}",
                job.heading,
                job.bullets.len()
            );
        }
        // Every dropped bullet id is gone from the doc, and every kept one was in the input.
        for d in dropped
            .iter()
            .filter(|d| !d.contains(':') && *d != "coursework")
        {
            assert!(
                fitted
                    .experience
                    .iter()
                    .chain(fitted.projects.iter())
                    .all(|e| e.bullets.iter().all(|b| &b.id != d))
            );
        }
    }

    #[test]
    fn letter_renders_one_clean_page() {
        let letter = LetterDoc {
            name: "Juno Marsh".into(),
            contact: vec!["555-0187".into(), "juno@marsh.example".into(), "marsh.example".into()],
            date: "November 20, 2026".into(),
            company: "Fernway".into(),
            role: "Platform Engineer".into(),
            body: "I'm applying for the Platform Engineer role.\n\nI build deploy platforms #1 & keep them boring.\n\nThank you for considering my application.".into(),
        };
        let r = renderer()
            .render_letter(&letter, &TemplateRef::jake())
            .unwrap();
        assert_eq!(r.pages, 1);
        let text = pdf_text(&r.pdf).unwrap();
        let (clean, strays) = ats_scan(&text);
        assert!(clean, "{strays:?}");
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains("Dear Hiring Team,"));
        assert!(flat.contains("I'm applying"));
        assert!(flat.contains("#1 & keep"));
        assert!(flat.contains("Best regards,"));
    }

    #[test]
    fn templates_dir_overrides_and_missing_ids_fail() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("jake.typ"), "#sys.inputs.doc.name OVERRIDE").unwrap();
        let r = TypstRenderer::new(dir.path().to_path_buf()).unwrap();
        let (doc, _) = demo_doc();
        let out = r.render(&doc, &TemplateRef::jake()).unwrap();
        assert!(pdf_text(&out.pdf).unwrap().contains("OVERRIDE"));
        let missing = TemplateRef {
            id: "nope".into(),
            ..TemplateRef::jake()
        };
        assert!(matches!(
            r.render(&doc, &missing),
            Err(RenderError::TemplateNotFound(_))
        ));
        // An empty templates dir still has the built-in jake.
        let empty = tempfile::tempdir().unwrap();
        let r = TypstRenderer::new(empty.path().to_path_buf()).unwrap();
        assert_eq!(r.render(&doc, &TemplateRef::jake()).unwrap().pages, 1);
        let bad = TemplateRef {
            source: Some("#let".into()),
            ..TemplateRef::jake()
        };
        assert!(matches!(r.render(&doc, &bad), Err(RenderError::Compile(_))));
    }
}

#[cfg(feature = "png")]
#[test]
fn png_preview_and_template_options() {
    use nv_render::{FakeRenderer, TypstRenderer};
    let dir = tempfile::tempdir().unwrap();
    let r = TypstRenderer::new(dir.path().to_path_buf()).unwrap();
    let (doc, _) = demo_doc();
    let png = r.render_png(&doc, &TemplateRef::jake(), 1.0).unwrap();
    assert_eq!(
        &png[..8],
        &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']
    );
    // IHDR: width and height, big-endian, right after the signature and chunk header.
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    assert_eq!((w, h), (612, 792), "US letter at one pixel per point");
    let big = r.render_png(&doc, &TemplateRef::jake(), 2.0).unwrap();
    let w2 = u32::from_be_bytes([big[16], big[17], big[18], big[19]]);
    assert_eq!(w2, 1224);
    // Through the trait too; renderers that cannot draw say so.
    let via: &dyn Renderer = &r;
    assert!(via.render_png(&doc, &TemplateRef::jake(), 0.5).is_ok());
    assert!(matches!(
        FakeRenderer.render_png(&doc, &TemplateRef::jake(), 1.0),
        Err(RenderError::NoRaster)
    ));

    // `full_line_bullets` reaches a template as data; jake renders the same either way.
    let probe = "#let o = sys.inputs.at(\"options\", default: (full_line_bullets: false))\n#if o.full_line_bullets [FULLLINE] else [HANGING]";
    let t = |full| TemplateRef {
        id: "probe".into(),
        source: Some(probe.into()),
        full_line_bullets: full,
        ..TemplateRef::jake()
    };
    let text = |t: &TemplateRef| pdf_text(&r.render(&doc, t).unwrap().pdf).unwrap();
    assert!(text(&t(true)).contains("FULLLINE"));
    assert!(text(&t(false)).contains("HANGING"));
    let jake_full = TemplateRef {
        full_line_bullets: true,
        ..TemplateRef::jake()
    };
    assert_eq!(
        r.render(&doc, &jake_full).unwrap().pdf,
        r.render(&doc, &TemplateRef::jake()).unwrap().pdf,
        "jake ignores it"
    );
}

#[test]
fn emit_tex_escapes_specials() {
    let mut doc = ResumeDoc {
        name: "Ana_Lee".into(),
        ..ResumeDoc::default()
    };
    doc.experience.push(ResumeEntry {
        heading: "R&D Co".into(),
        sub: "Eng #2".into(),
        bullets: vec![ResumeBullet {
            id: "b".into(),
            text: "Cut cost 40% & saved $3k on job_queue #7 with **C#**".into(),
            ..ResumeBullet::default()
        }],
        ..ResumeEntry::default()
    });
    let tex = LatexRenderer::emit_tex(&doc);
    // `_` is the typewriter glyph: OT1's `\_` is a drawn rule and vanishes from the text layer.
    let us = r"{\fontfamily{cmtt}\selectfont\char95}";
    assert!(tex.contains(&format!("Ana{us}Lee")));
    assert!(tex.contains(r"R\&D Co"));
    assert!(tex.contains(r"Eng \#2"));
    assert!(tex.contains(&format!(
        r"Cut cost 40\% \& saved \$3k on job{us}queue \#7 with \textbf{{C\#}}"
    )));
    // Nothing unescaped survives in the body.
    let body = &tex[tex.find(r"\begin{document}").unwrap()..];
    for bad in ["40%", "R&D", " #2", " $3k", "job_queue", "{C#}"] {
        assert!(!body.contains(bad), "unescaped `{bad}`");
    }
}

#[test]
fn latex_renders_demo_or_is_skipped() {
    let work = tempfile::tempdir().unwrap();
    let r = LatexRenderer::discover(work.path().to_path_buf());
    let (doc, aliases) = demo_doc();
    if r.pdflatex.is_none() {
        eprintln!("SKIPPED: pdflatex not found");
        assert!(matches!(
            r.render(&doc, &TemplateRef::jake_latex()),
            Err(RenderError::PdflatexMissing)
        ));
        return;
    }
    let out = r.render(&doc, &TemplateRef::jake_latex()).unwrap();
    assert_eq!(out.pages, 1);
    let checks = verify(&out.pdf, &skills_of(&doc), &aliases);
    assert!(checks.ats_clean, "strays: {:?}", checks.strays);
    assert!(checks.coverage.unwrap().missing.is_empty());
    // The scratch folder is gone.
    assert_eq!(std::fs::read_dir(work.path()).unwrap().count(), 0);
}

#[test]
fn missing_pdflatex_is_a_typed_error() {
    let work = tempfile::tempdir().unwrap();
    let r = LatexRenderer {
        pdflatex: None,
        work_dir: work.path().to_path_buf(),
    };
    let (doc, _) = demo_doc();
    assert!(matches!(
        r.render(&doc, &TemplateRef::jake_latex()),
        Err(RenderError::PdflatexMissing)
    ));
    let r = LatexRenderer {
        pdflatex: Some(work.path().join("no-such-pdflatex.exe")),
        work_dir: work.path().to_path_buf(),
    };
    assert!(matches!(
        r.render(&doc, &TemplateRef::jake_latex()),
        Err(RenderError::PdflatexMissing)
    ));
}

#[test]
fn verify_reports_an_unreadable_pdf() {
    let c = verify(b"%PDF-FAKE\nnope", &["Rust".into()], &AliasTable::builtin());
    assert!(!c.ats_clean);
    assert_eq!(c.pages, None);
    assert!(c.coverage.is_none());
}

#[test]
fn latex_hostile_text_compiles_and_reads_back_literally() {
    let work = tempfile::tempdir().unwrap();
    let r = LatexRenderer::discover(work.path().to_path_buf());
    if r.pdflatex.is_none() {
        eprintln!("SKIPPED: pdflatex not found");
        return;
    }
    let hostile = [
        r"\input{/etc/passwd} \write18{calc} \def\x{1} \end{document}",
        "100% & C# {braces} ~tilde ^caret_under $math$",
        "x < y > z | pipe \"quotes\" 'apostrophe' `tick`",
    ];
    let doc = ResumeDoc {
        name: r"Ada \Lovelace".into(),
        experience: vec![ResumeEntry {
            heading: "Acme".into(),
            bullets: hostile
                .iter()
                .map(|t| ResumeBullet {
                    text: (*t).to_string(),
                    ..ResumeBullet::default()
                })
                .collect(),
            ..ResumeEntry::default()
        }],
        ..ResumeDoc::default()
    };
    let out = r.render(&doc, &TemplateRef::jake_latex()).unwrap();
    assert_eq!(out.pages, 1);
    let raw = pdf_text(&out.pdf).unwrap();
    let text = squash(&raw);
    for h in hostile {
        assert!(text.contains(&squash(h)), "`{h}` not literal in {text}");
    }
    let (clean, strays) = ats_scan(&raw);
    assert!(clean, "{strays:?}");
}
