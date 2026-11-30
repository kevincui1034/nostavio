//! nv-render: résumé and letter to PDF, and the checks run on the PDF (build spec section 6).
//!
//! - [`TypstRenderer`] (feature `typst`, on by default): Typst as a library, fonts bundled,
//!   `templates/jake.typ` reproduces Jake Gutierrez's template (MIT; keep the credit).
//! - [`LatexRenderer`]: emits `.tex` with the Jake preamble verbatim (port `tex.ts`) and runs
//!   `pdflatex` when it exists. The fallback.
//! - [`FakeRenderer`]: deterministic stand-in so the host runs before the real ones exist.
//! - [`verify`]: pages, the ATS character scan, keyword coverage from the PDF's extracted text.
//! - [`fit_one_page`]: drop the lowest-scoring bullet until the page fits.
//!
//! Owner: nv-render.
//!
//! The Typst templates read the document as data from `sys.inputs` (see `templates/jake.typ`
//! for the shape), never as markup, so user text renders literally whatever it contains.

use std::path::PathBuf;

use nv_core::{AliasTable, DraftChecks, ResumeDoc};
use sha2::{Digest, Sha256};

pub mod content;
mod fit;
pub mod latex;
#[cfg(feature = "typst")]
mod typst_render;

pub use fit::{FitCut, next_cut};
pub use latex::{tex_escape, tex_inline};
#[cfg(feature = "typst")]
pub use typst_render::{COVER_TYP, JAKE_TYP};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("template `{0}` not found")]
    TemplateNotFound(String),
    #[error("template compile failed: {0}")]
    Compile(String),
    #[error("pdflatex is not installed")]
    PdflatexMissing,
    #[error("pdflatex failed (exit {code:?}): {log_tail}")]
    Latex { code: Option<i32>, log_tail: String },
    #[error("cannot read the PDF: {0}")]
    Pdf(String),
    #[error("does not fit one page after trimming ({pages} pages)")]
    DoesNotFit { pages: u32 },
    /// This renderer cannot draw a page as an image (only Typst can).
    #[error("this renderer cannot draw a PNG preview")]
    NoRaster,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, RenderError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Engine {
    Typst,
    Latex,
}

/// Which template to render with.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TemplateRef {
    /// `jake`, or a rebuilt custom layout's id.
    pub id: String,
    pub engine: Engine,
    /// The template source for a rebuilt custom layout; `None` for the bundled ones.
    pub source: Option<String>,
    /// Bullets run the full line width (no hanging indent): the user's choice when approving a
    /// rebuilt layout. Passed to Typst templates as `sys.inputs.options.full_line_bullets`;
    /// `jake` ignores it.
    pub full_line_bullets: bool,
}

impl TemplateRef {
    /// The default template (Typst).
    pub fn jake() -> TemplateRef {
        TemplateRef {
            id: "jake".into(),
            engine: Engine::Typst,
            source: None,
            full_line_bullets: false,
        }
    }

    pub fn jake_latex() -> TemplateRef {
        TemplateRef {
            id: "jake".into(),
            engine: Engine::Latex,
            source: None,
            full_line_bullets: false,
        }
    }
}

/// A rendered document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub pdf: Vec<u8>,
    pub pages: u32,
    /// The Typst or LaTeX source that produced it.
    pub source: String,
}

impl Rendered {
    /// `ResumeVersion::pdf_sha256`.
    pub fn sha256_hex(&self) -> String {
        hex::encode(Sha256::digest(&self.pdf))
    }
}

/// A cover letter's content (the body comes from `nv_core::assemble_letter`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LetterDoc {
    pub name: String,
    pub contact: Vec<String>,
    /// Display form, e.g. `November 20, 2026`.
    pub date: String,
    pub company: String,
    pub role: String,
    pub body: String,
}

/// How a document lays out (round 4: the page test the assembly fills against).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageFill {
    pub pages: u32,
    /// The baseline of the lowest line of text on the last page, as a share of the page's
    /// height (0 at the top, 1 at the bottom edge). 0 when the page has no text.
    pub bottom: f64,
}

impl PageFill {
    pub fn fits_one_page(&self) -> bool {
        self.pages <= 1
    }
}

pub trait Renderer: Send + Sync {
    fn render(&self, doc: &ResumeDoc, template: &TemplateRef) -> Result<Rendered>;
    fn render_letter(&self, letter: &LetterDoc, template: &TemplateRef) -> Result<Rendered>;
    /// Lay `doc` out and measure it, without producing a PDF (round 4: the assembly's page
    /// test). `None`: this renderer cannot measure for real (the caller estimates instead);
    /// only [`TypstRenderer`] measures.
    fn measure(&self, doc: &ResumeDoc, template: &TemplateRef) -> Option<Result<PageFill>> {
        let _ = (doc, template);
        None
    }
    /// The first page as PNG, `scale` pixels per point (2.0 is about 144 dpi; clamped to
    /// 0.25..=8). Only [`TypstRenderer`] draws; the others answer [`RenderError::NoRaster`].
    fn render_png(&self, doc: &ResumeDoc, template: &TemplateRef, scale: f32) -> Result<Vec<u8>> {
        let _ = (doc, template, scale);
        Err(RenderError::NoRaster)
    }
}

/// The assembly's page test (round 4, `nv_core::tailor::PageFit`) for `renderer` and
/// `template`: "does this document still fit on one page?" by the renderer's own layout when it
/// can measure ([`Renderer::measure`]), else the engine's line estimate. A layout error reads as
/// "does not fit" for that document only (the assembly skips that addition and tries the next).
/// Its `bottom` is the measured last line ([`PageFill::bottom`]), or the estimate's share of the
/// page when the renderer cannot measure.
pub fn page_test<'a>(renderer: &'a dyn Renderer, template: &'a TemplateRef) -> RenderFit<'a> {
    RenderFit { renderer, template }
}

/// The page test [`page_test`] returns.
pub struct RenderFit<'a> {
    renderer: &'a dyn Renderer,
    template: &'a TemplateRef,
}

impl nv_core::tailor::PageFit for RenderFit<'_> {
    fn fits(&self, doc: &ResumeDoc) -> bool {
        match self.renderer.measure(doc, self.template) {
            Some(Ok(m)) => m.fits_one_page(),
            Some(Err(e)) => {
                tracing::warn!(error = %e, "page test: layout failed");
                false
            }
            None => nv_core::tailor::EstimateFit.fits(doc),
        }
    }

    fn bottom(&self, doc: &ResumeDoc) -> Option<f64> {
        match self.renderer.measure(doc, self.template) {
            Some(Ok(m)) => Some(m.bottom),
            Some(Err(_)) => None,
            None => nv_core::tailor::EstimateFit.bottom(doc),
        }
    }
}

/// Checks on a rendered PDF: page count, the ATS scan of its extracted text, and keyword
/// coverage recomputed from that text (as `jd-match.mjs coverage` does).
///
/// `unverified` is left at 0: a PDF cannot say which bullets were held back. The host fills it
/// from the workspace and the plan's doc after verifying:
/// `checks.unverified = nv_core::tailor::held_back_unverified(&ws, &plan.doc)`.
/// An unreadable PDF gives `pages: None`, `ats_clean: false` and the stray `unreadable`.
pub fn verify(pdf: &[u8], keywords: &[String], aliases: &AliasTable) -> DraftChecks {
    let pages = page_count(pdf).ok();
    let text = match pdf_text(pdf) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(error = %e, "verify: cannot extract text");
            return DraftChecks {
                ats_clean: false,
                strays: vec!["unreadable".into()],
                pages,
                fits_one_page: pages.map(|p| p == 1),
                unverified: 0,
                coverage: None,
                fill: None,
            };
        }
    };
    let (ats_clean, strays) = ats_scan(&text);
    DraftChecks {
        ats_clean,
        strays,
        pages,
        fits_one_page: pages.map(|p| p == 1),
        unverified: 0,
        coverage: Some(nv_core::coverage(keywords, &text, aliases)),
        fill: None,
    }
}

/// The PDF's text, in reading order (pdf-extract). A panic inside the extractor (it has a few
/// on malformed input) is caught and reported as `RenderError::Pdf`.
pub fn pdf_text(pdf: &[u8]) -> Result<String> {
    if !pdf.starts_with(b"%PDF-") || pdf.starts_with(b"%PDF-FAKE") {
        return Err(RenderError::Pdf("not a PDF".into()));
    }
    match std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(pdf)) {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(e)) => Err(RenderError::Pdf(e.to_string())),
        Err(_) => Err(RenderError::Pdf("text extraction failed".into())),
    }
}

/// Page count (lopdf).
pub fn page_count(pdf: &[u8]) -> Result<u32> {
    let doc = lopdf::Document::load_mem(pdf).map_err(|e| RenderError::Pdf(e.to_string()))?;
    u32::try_from(doc.get_pages().len()).map_err(|_| RenderError::Pdf("page count".into()))
}

/// ATS rule from `format.md`: extracted text is ASCII plus U+2022, U+2013, U+2014 only.
/// Returns `(clean, strays)` with strays as distinct `U+XXXX` in first-seen order.
pub fn ats_scan(text: &str) -> (bool, Vec<String>) {
    let mut strays: Vec<String> = Vec::new();
    for c in text.chars() {
        let ok = c.is_ascii() || matches!(c, '\u{2022}' | '\u{2013}' | '\u{2014}');
        if !ok {
            let code = format!("U+{:04X}", c as u32);
            if !strays.contains(&code) {
                strays.push(code);
            }
        }
    }
    (strays.is_empty(), strays)
}

/// Render; while it is over one page, drop the lowest-value material and render again.
/// Returns the trimmed doc, its render, and what was left off (bullet ids, `project:<note>`,
/// `coursework`), in the order it was dropped.
///
/// "Lowest value" is decided from the doc alone, deterministically ([`next_cut`]): bullets later
/// in an entry go before earlier ones and later entries before earlier ones, and the sections
/// give way in this order:
///
/// 1. project bullets beyond each project's first (last project first);
/// 2. whole projects from the third on (last first);
/// 3. the coursework line;
/// 4. job bullets beyond 3 per job (last job first);
/// 5. the remaining projects (last first);
/// 6. job bullets beyond 2 per job (last job first).
///
/// So a real job never drops below 3 bullets while a project bullet, a third project or the
/// coursework line can go first, and never below 2 at all. If it still does not fit,
/// `RenderError::DoesNotFit`.
pub fn fit_one_page(
    doc: ResumeDoc,
    renderer: &dyn Renderer,
    template: &TemplateRef,
) -> Result<(ResumeDoc, Rendered, Vec<String>)> {
    fit::fit_one_page(doc, renderer, template)
}

/// Typst as a library with bundled fonts.
#[cfg(feature = "typst")]
pub struct TypstRenderer {
    /// Folder holding `jake.typ`, `cover.typ` (the repo's `desktop/templates`, or bundled).
    pub templates_dir: PathBuf,
}

/// `.tex` with the Jake preamble, compiled by `pdflatex` when present.
pub struct LatexRenderer {
    pub pdflatex: Option<PathBuf>,
    /// Scratch folder for `.tex`/`.log`/`.aux` files.
    pub work_dir: PathBuf,
}

/// Deterministic stand-in: the "PDF" is a `%PDF-FAKE` header plus the doc's plain text, always
/// one page. Not a real PDF; never shown to a user or uploaded.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeRenderer;

impl Renderer for FakeRenderer {
    fn render(&self, doc: &ResumeDoc, _template: &TemplateRef) -> Result<Rendered> {
        let text = nv_core::tailor::doc_text(doc);
        Ok(Rendered {
            pdf: format!("%PDF-FAKE\n{}\n{text}", doc.name).into_bytes(),
            pages: 1,
            source: text,
        })
    }

    fn render_letter(&self, letter: &LetterDoc, _template: &TemplateRef) -> Result<Rendered> {
        Ok(Rendered {
            pdf: format!("%PDF-FAKE\n{}\n{}", letter.name, letter.body).into_bytes(),
            pages: 1,
            source: letter.body.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ats_scan_flags_smart_quotes_only() {
        assert_eq!(ats_scan("Plain • text – with — dashes"), (true, vec![]));
        let (clean, strays) = ats_scan("\u{201C}quoted\u{201D} \u{201C}");
        assert!(!clean);
        assert_eq!(strays, vec!["U+201C", "U+201D"]);
    }

    #[test]
    fn fake_renderer_is_deterministic() {
        let ws = nv_core::demo::workspace();
        let a = FakeRenderer
            .render(&ws.versions[0].doc, &TemplateRef::jake())
            .unwrap();
        let b = FakeRenderer
            .render(&ws.versions[0].doc, &TemplateRef::jake())
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(a.pages, 1);
        assert_eq!(a.sha256_hex().len(), 64);
    }
}
