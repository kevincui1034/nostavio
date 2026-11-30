//! `TypstRenderer`: Typst as a library, fonts bundled in the binary.
//!
//! The document reaches the template as data in `sys.inputs` (a Typst dictionary built here),
//! never as markup, so user text containing `#`, `*`, `_`, `$`, `@`, `<`, `\` or backticks is
//! printed literally. `**bold**` is split into runs before it gets there.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use nv_core::{ResumeDoc, ResumeEntry};
use sha2::{Digest, Sha256};
use typst::diag::{FileError, FileResult};
use typst::foundations::{Array, Bytes, Dict, IntoValue, Str, Value};
use typst::syntax::{FileId, Source};
use typst_as_lib::TypstEngine;
use typst_as_lib::conversions::IntoFileId;
use typst_as_lib::file_resolver::FileResolver;

use crate::content::{
    ContactItem, ContactKind, Run, bold_runs, contact_lines, letter_parts, link_item,
};
use crate::{
    LetterDoc, PageFill, RenderError, Rendered, Renderer, Result, TemplateRef, TypstRenderer,
};

/// `templates/jake.typ`, the built-in fallback when `templates_dir` has no `jake.typ`.
pub const JAKE_TYP: &str = include_str!("../../../templates/jake.typ");
/// `templates/cover.typ`, the built-in letter.
pub const COVER_TYP: &str = include_str!("../../../templates/cover.typ");

/// Latin Modern Roman (GUST Font License), the OpenType Computer Modern that pdflatex's
/// cmr9/cmr10/cmr12/cmcsc10 correspond to, at the optical sizes Jake's template uses.
static FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/lmroman10-regular.otf"),
    include_bytes!("../assets/fonts/lmroman10-bold.otf"),
    include_bytes!("../assets/fonts/lmroman10-italic.otf"),
    include_bytes!("../assets/fonts/lmroman10-bolditalic.otf"),
    include_bytes!("../assets/fonts/lmroman9-regular.otf"),
    include_bytes!("../assets/fonts/lmroman9-bold.otf"),
    include_bytes!("../assets/fonts/lmroman9-italic.otf"),
    include_bytes!("../assets/fonts/lmroman12-regular.otf"),
    include_bytes!("../assets/fonts/lmroman12-bold.otf"),
    include_bytes!("../assets/fonts/lmromancaps10-regular.otf"),
];

/// Template sources by file id. Each render registers its template under a name derived from
/// the source's hash, so concurrent renders with different templates never collide, and an
/// unchanged template keeps Typst's incremental cache warm.
#[derive(Default)]
struct Sources(Mutex<HashMap<FileId, Source>>);

impl Sources {
    fn register(&self, text: &str) -> FileId {
        let hash = hex::encode(&Sha256::digest(text.as_bytes())[..8]);
        let id = format!("/t-{hash}.typ").as_str().into_file_id();
        if let Ok(mut map) = self.0.lock() {
            map.entry(id)
                .or_insert_with(|| Source::new(id, text.to_string()));
        }
        id
    }
}

impl FileResolver for Sources {
    fn resolve_binary(&self, id: FileId) -> FileResult<Cow<'_, Bytes>> {
        Err(FileError::NotFound(id.vpath().get_without_slash().into()))
    }

    fn resolve_source(&self, id: FileId) -> FileResult<Cow<'_, Source>> {
        let map = self
            .0
            .lock()
            .map_err(|_| FileError::Other(Some("template store poisoned".into())))?;
        map.get(&id)
            .cloned()
            .map(Cow::Owned)
            .ok_or_else(|| FileError::NotFound(id.vpath().get_without_slash().into()))
    }
}

/// The engine and its template store, built once per process (font parsing and Typst's
/// standard library are the expensive part, and they do not depend on the renderer).
struct TypstState {
    engine: TypstEngine,
    sources: Arc<Sources>,
}

static STATE: OnceLock<TypstState> = OnceLock::new();

fn state() -> &'static TypstState {
    STATE.get_or_init(TypstState::new)
}

impl TypstState {
    fn new() -> TypstState {
        let sources = Arc::new(Sources::default());
        let engine = TypstEngine::builder()
            .fonts(FONTS.iter().copied())
            .add_file_resolver(sources.clone())
            // Keep compiled layouts for a few renders, so `fit_one_page` re-renders are warm.
            .comemo_evict_max_age(Some(10))
            .build();
        TypstState { engine, sources }
    }
}

fn s(v: &str) -> Value {
    Str::from(v).into_value()
}

fn dict(pairs: Vec<(&str, Value)>) -> Value {
    let mut d = Dict::new();
    for (k, v) in pairs {
        d.insert(k.into(), v);
    }
    d.into_value()
}

fn array(items: impl IntoIterator<Item = Value>) -> Value {
    items.into_iter().collect::<Array>().into_value()
}

/// Bold runs with every whitespace character as a plain space: the templates break lines at
/// spaces (TeX-style), so a tab or newline must not hide inside a "word".
fn runs(text: &str) -> Value {
    let text: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    array(
        bold_runs(text.trim())
            .into_iter()
            .map(|Run { text, bold }| dict(vec![("text", s(&text)), ("bold", bold.into_value())])),
    )
}

fn contact(item: &ContactItem) -> Value {
    let kind = match item.kind {
        ContactKind::Text => "text",
        ContactKind::Email => "email",
        ContactKind::Link => "link",
    };
    dict(vec![
        ("text", s(&item.text)),
        ("kind", s(kind)),
        ("url", s(&item.url)),
    ])
}

fn entry(e: &ResumeEntry) -> Value {
    dict(vec![
        ("heading", s(&e.heading)),
        ("sub", s(&e.sub)),
        ("dates", s(&e.dates)),
        ("location", s(&e.location)),
        (
            "link",
            link_item(&e.link).map_or(Value::None, |l| contact(&l)),
        ),
        ("bullets", array(e.bullets.iter().map(|b| runs(&b.text)))),
    ])
}

/// `sys.inputs.doc`: the data contract every résumé template reads.
pub(crate) fn doc_value(doc: &ResumeDoc) -> Value {
    dict(vec![
        ("name", s(&doc.name)),
        (
            "contact",
            array(
                contact_lines(&doc.contact)
                    .iter()
                    .map(|l| array(l.iter().map(contact))),
            ),
        ),
        (
            "education",
            array(doc.education.iter().map(|e| {
                dict(vec![
                    ("school", s(&e.school)),
                    ("degree", s(&e.degree)),
                    ("dates", s(&e.dates)),
                    ("location", s(&e.location)),
                    ("coursework", s(&e.coursework.join(", "))),
                ])
            })),
        ),
        ("experience", array(doc.experience.iter().map(entry))),
        ("projects", array(doc.projects.iter().map(entry))),
        (
            "skills",
            array(doc.skills.iter().filter(|l| !l.items.is_empty()).map(|l| {
                dict(vec![
                    ("category", s(&l.category)),
                    ("items", s(&l.items.join(", "))),
                ])
            })),
        ),
    ])
}

/// `sys.inputs.letter`: the data contract of a letter template.
pub(crate) fn letter_value(letter: &LetterDoc) -> Value {
    let parts = letter_parts(&letter.body);
    let contact_items: Vec<Value> = contact_lines(&letter.contact)
        .iter()
        .flatten()
        .map(contact)
        .collect();
    dict(vec![
        ("name", s(&letter.name)),
        ("contact", array(contact_items)),
        ("date", s(&letter.date)),
        ("company", s(&letter.company)),
        ("role", s(&letter.role)),
        ("salutation", s(&parts.salutation)),
        (
            "paragraphs",
            array(parts.paragraphs.iter().map(|p| runs(p))),
        ),
        ("closing", s(&parts.closing)),
    ])
}

impl TypstRenderer {
    /// A renderer reading templates from `templates_dir` (missing files fall back to the
    /// built-in `jake` and `cover`). The first call in a process also loads the fonts.
    pub fn new(templates_dir: PathBuf) -> Result<TypstRenderer> {
        state();
        Ok(TypstRenderer { templates_dir })
    }

    /// The template source for `id`: `templates_dir/<id>.typ`, else the built-in copy.
    fn template_text(
        &self,
        template: &TemplateRef,
        builtin: Option<&'static str>,
    ) -> Result<String> {
        if let Some(src) = &template.source {
            return Ok(src.clone());
        }
        let safe = !template.id.is_empty()
            && template
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        if safe {
            let path = self.templates_dir.join(format!("{}.typ", template.id));
            if let Ok(text) = std::fs::read_to_string(&path) {
                return Ok(text);
            }
        }
        builtin
            .map(str::to_string)
            .ok_or_else(|| RenderError::TemplateNotFound(template.id.clone()))
    }

    /// Lay out `source` with `sys.inputs.<key> = value` and `sys.inputs.options`.
    fn layout(
        &self,
        source: &str,
        key: &str,
        value: Value,
        template: &TemplateRef,
    ) -> Result<typst_layout::PagedDocument> {
        let st = state();
        let id = st.sources.register(source);
        let mut inputs = Dict::new();
        inputs.insert(key.into(), value);
        inputs.insert("options".into(), options_value(template));
        let warned = st.engine.compile_with_input(id, inputs);
        warned
            .output
            .map_err(|e| RenderError::Compile(e.to_string()))
    }

    /// The first page of `doc` in `template`, as PNG (`scale` pixels per point). Without the
    /// `png` feature: [`RenderError::NoRaster`].
    pub fn render_png(
        &self,
        doc: &ResumeDoc,
        template: &TemplateRef,
        scale: f32,
    ) -> Result<Vec<u8>> {
        let builtin = (template.id == "jake").then_some(JAKE_TYP);
        let source = self.template_text(template, builtin)?;
        let laid = self.layout(&source, "doc", doc_value(doc), template)?;
        let page = laid
            .pages()
            .first()
            .ok_or_else(|| RenderError::Compile("the document has no page".into()))?;
        let scale = if scale.is_finite() {
            scale.clamp(0.25, 8.0)
        } else {
            2.0
        };
        rasterise(page, scale)
    }

    /// Lay `doc` out in `template` and measure it: the page count and how far down the last
    /// page the text reaches. No PDF is made, so this is the cheap page test the assembly runs.
    pub fn measure_doc(&self, doc: &ResumeDoc, template: &TemplateRef) -> Result<PageFill> {
        let builtin = (template.id == "jake").then_some(JAKE_TYP);
        let source = self.template_text(template, builtin)?;
        let laid = self.layout(&source, "doc", doc_value(doc), template)?;
        let pages = u32::try_from(laid.pages().len()).unwrap_or(u32::MAX);
        let bottom = laid.pages().last().map_or(0.0, |p| {
            let h = p.frame.height().to_pt();
            if h > 0.0 {
                (lowest_text(&p.frame, 0.0).unwrap_or(0.0) / h).clamp(0.0, 1.0)
            } else {
                0.0
            }
        });
        Ok(PageFill { pages, bottom })
    }

    fn compile(
        &self,
        source: String,
        key: &str,
        value: Value,
        template: &TemplateRef,
    ) -> Result<Rendered> {
        let doc = self.layout(&source, key, value, template)?;
        let options = typst_pdf::PdfOptions {
            // Same input, same bytes: a fixed document id, and no creation date.
            ident: typst::foundations::Smart::Custom(format!("nostavio-{key}")),
            ..Default::default()
        };
        // `typst_pdf::pdf` fixes the document type (`typst_layout::PagedDocument`).
        let pdf = typst_pdf::pdf(&doc, &options).map_err(|diags| {
            RenderError::Compile(
                diags
                    .iter()
                    .map(|d| d.message.to_string())
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        })?;
        let pages = u32::try_from(doc.pages().len()).unwrap_or(u32::MAX);
        Ok(Rendered { pdf, pages, source })
    }
}

/// The baseline of the lowest text in `frame` (points from the top), its groups' offsets added.
fn lowest_text(frame: &typst::layout::Frame, dy: f64) -> Option<f64> {
    use typst::layout::FrameItem;
    let mut low: Option<f64> = None;
    for (pos, item) in frame.items() {
        let y = match item {
            FrameItem::Text(_) => Some(dy + pos.y.to_pt()),
            FrameItem::Group(g) => {
                lowest_text(&g.frame, dy + pos.y.to_pt() + g.transform.ty.to_pt())
            }
            _ => None,
        };
        if let Some(y) = y {
            low = Some(low.map_or(y, |l: f64| l.max(y)));
        }
    }
    low
}

#[cfg(feature = "png")]
fn rasterise(page: &typst_layout::Page, scale: f32) -> Result<Vec<u8>> {
    let options = typst_render::RenderOptions {
        pixel_per_pt: typst::utils::Scalar::new(f64::from(scale)),
        ..Default::default()
    };
    typst_render::render(page, &options)
        .encode_png()
        .map_err(|e| RenderError::Compile(format!("PNG encoding: {e}")))
}

#[cfg(not(feature = "png"))]
fn rasterise(page: &typst_layout::Page, scale: f32) -> Result<Vec<u8>> {
    let _ = (page, scale);
    Err(RenderError::NoRaster)
}

/// `sys.inputs.options`: per-template choices, as data (`full_line_bullets: bool`).
fn options_value(template: &TemplateRef) -> Value {
    dict(vec![(
        "full_line_bullets",
        Value::Bool(template.full_line_bullets),
    )])
}

impl Renderer for TypstRenderer {
    fn render(&self, doc: &ResumeDoc, template: &TemplateRef) -> Result<Rendered> {
        let builtin = (template.id == "jake").then_some(JAKE_TYP);
        let source = self.template_text(template, builtin)?;
        self.compile(source, "doc", doc_value(doc), template)
    }

    fn render_png(&self, doc: &ResumeDoc, template: &TemplateRef, scale: f32) -> Result<Vec<u8>> {
        TypstRenderer::render_png(self, doc, template, scale)
    }

    fn measure(&self, doc: &ResumeDoc, template: &TemplateRef) -> Option<Result<PageFill>> {
        Some(self.measure_doc(doc, template))
    }

    /// Letters use `cover.typ` unless the template ref carries its own source or names a
    /// letter template that exists in `templates_dir`.
    fn render_letter(&self, letter: &LetterDoc, template: &TemplateRef) -> Result<Rendered> {
        let letter_ref = if template.source.is_some() {
            template.clone()
        } else {
            let id = if template.id == "jake" {
                "cover".to_string()
            } else {
                template.id.clone()
            };
            TemplateRef {
                id,
                engine: template.engine,
                source: None,
                full_line_bullets: template.full_line_bullets,
            }
        };
        let source = self.template_text(&letter_ref, Some(COVER_TYP))?;
        self.compile(source, "letter", letter_value(letter), &letter_ref)
    }
}
