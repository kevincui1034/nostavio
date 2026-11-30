//! A résumé file's text (area A), from bytes: PDF through `pdf-extract` (as nv-agent's
//! `extract_resume_text` does), DOCX by reading `word/document.xml` through [`crate::zip`],
//! plain text by decoding. Bounded by [`Limits`]; the text is capped at [`MAX_TEXT_CHARS`].
//!
//! nv-agent keeps its own path-based copy for the AI import (`import.read_with_ai`); this one
//! works on bytes so an uploaded file never touches the disk, and its DOCX reading keeps list
//! paragraphs as bullets (a `•` in front), which the rules need.
//!
//! Security round (H3): `pdf-extract` has no time or memory limit of its own, so the host never
//! runs it in its own process: [`document_text_with`] takes the PDF step from the caller (the
//! host's short-lived child process with a time and memory cap, which calls [`pdf_text`]).
//! [`document_text`] runs it here, for this crate's own tests and tools.

use crate::text::{Xml, XmlTokens, decode, decode_entities, looks_like_text, xml_attr};
use crate::zip::Zip;
use crate::{ImportError, Limits};

/// The longest text returned (a two-page résumé is about 8,000 characters).
pub const MAX_TEXT_CHARS: usize = 60_000;

/// What kind of file the bytes are, by content first and the name second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Pdf,
    Docx,
    Text,
}

/// The kind of a résumé file, or `None` when it is none we read.
pub fn kind_of(bytes: &[u8], file_name: &str) -> Option<DocKind> {
    let ext = file_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if bytes.starts_with(b"%PDF") {
        return Some(DocKind::Pdf);
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return Some(DocKind::Docx);
    }
    match ext.as_str() {
        "pdf" => Some(DocKind::Pdf),
        "docx" => Some(DocKind::Docx),
        "txt" | "md" | "text" => Some(DocKind::Text),
        _ => None,
    }
}

/// The text of a résumé file, tidied (blank runs collapsed, ends trimmed) and capped. An empty
/// string when the file has no text (a scanned image); an error when it cannot be read.
pub fn document_text(
    bytes: &[u8],
    file_name: &str,
    limits: &Limits,
) -> Result<String, ImportError> {
    document_text_with(bytes, file_name, limits, &pdf_text)
}

/// A PDF's raw text, the step [`document_text_with`] leaves to its caller.
pub type PdfReader<'a> = &'a (dyn Fn(&[u8]) -> Result<String, ImportError> + Sync);

/// [`document_text`] with the PDF step done by `pdf` (the host: in a child process). The size
/// cap is checked before `pdf` is asked.
pub fn document_text_with(
    bytes: &[u8],
    file_name: &str,
    limits: &Limits,
    pdf: PdfReader<'_>,
) -> Result<String, ImportError> {
    if bytes.len() as u64 > limits.max_file_bytes {
        return Err(ImportError::TooLarge("the file is over the size limit"));
    }
    let raw = match kind_of(bytes, file_name) {
        Some(DocKind::Pdf) => pdf(bytes)?,
        Some(DocKind::Docx) => docx_text(bytes, limits)?,
        Some(DocKind::Text) => {
            let t = decode(bytes);
            if !looks_like_text(&t) {
                return Err(ImportError::Unreadable("it is not a text file".into()));
            }
            t
        }
        None => {
            return Err(ImportError::Unsupported(
                "only PDF, Word (.docx) and plain-text résumés are read".into(),
            ));
        }
    };
    Ok(tidy(&raw))
}

/// A PDF's raw text through `pdf-extract`, in THIS process (no limit but the size cap the
/// caller checked): the host calls it only inside its child process.
pub fn pdf_text(bytes: &[u8]) -> Result<String, ImportError> {
    // pdf-extract can panic on malformed files; a bad upload must not take the host down.
    let bytes = bytes.to_vec();
    match std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&bytes)) {
        Ok(Ok(s)) => Ok(s),
        Ok(Err(_)) | Err(_) => Err(ImportError::Unreadable(
            "the PDF could not be parsed".into(),
        )),
    }
}

fn docx_text(bytes: &[u8], limits: &Limits) -> Result<String, ImportError> {
    let mut zip = Zip::open(bytes, limits).map_err(|e| match e {
        ImportError::Unreadable(_) => ImportError::Unreadable("the Word file is damaged".into()),
        other => other,
    })?;
    let xml = zip
        .read_named("word/document.xml")?
        .ok_or_else(|| ImportError::Unreadable("the Word file has no document".into()))?;
    Ok(wordml_text(&String::from_utf8_lossy(&xml)))
}

/// WordprocessingML to plain text: `w:t` runs, tabs, breaks, one line per paragraph; a list
/// paragraph (numbering, or a list or bullet style) starts with `• `.
pub fn wordml_text(xml: &str) -> String {
    let mut out = String::new();
    let mut in_text = false;
    let mut para = String::new();
    let mut listed = false;
    for tok in XmlTokens::new(xml) {
        match tok {
            Xml::Text(t) if in_text => para.push_str(&decode_entities(t)),
            Xml::Text(_) => {}
            Xml::Start { name, attrs, empty } => match name {
                "w:p" if !empty => {
                    para.clear();
                    listed = false;
                }
                "w:t" if !empty => in_text = true,
                "w:tab" => para.push('\t'),
                "w:br" | "w:cr" => para.push('\n'),
                "w:numPr" => listed = true,
                "w:pStyle" => {
                    let style = xml_attr(attrs, "w:val").unwrap_or_default().to_lowercase();
                    if style.contains("list") || style.contains("bullet") {
                        listed = true;
                    }
                }
                _ => {}
            },
            Xml::End { name } => match name {
                "w:t" => in_text = false,
                "w:p" => {
                    if listed && !para.trim().is_empty() {
                        out.push_str("• ");
                    }
                    out.push_str(&para);
                    out.push('\n');
                    para.clear();
                    listed = false;
                }
                "w:tc" => para.push('\t'),
                _ => {}
            },
        }
    }
    if !para.is_empty() {
        out.push_str(&para);
    }
    out
}

/// Collapse runs of blank lines and trailing spaces; cap the length.
pub fn tidy(s: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in s.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    let out = out.trim().to_string();
    if out.chars().count() > MAX_TEXT_CHARS {
        out.chars().take(MAX_TEXT_CHARS).collect()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_lists_become_bullets() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Jordan Example</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t xml:space="preserve">Built &amp; shipped</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="ListBullet"/></w:pPr><w:r><w:t>Led</w:t></w:r></w:p></w:body></w:document>"#;
        assert_eq!(
            wordml_text(xml),
            "Jordan Example\n• Built & shipped\n• Led\n"
        );
    }

    #[test]
    fn kinds_and_limits() {
        assert_eq!(kind_of(b"%PDF-1.4", "x.bin"), Some(DocKind::Pdf));
        assert_eq!(kind_of(b"hello", "cv.txt"), Some(DocKind::Text));
        assert_eq!(kind_of(b"hello", "cv.rtf"), None);
        let small = Limits {
            max_file_bytes: 4,
            ..Limits::default()
        };
        assert!(matches!(
            document_text(b"hello", "cv.txt", &small),
            Err(ImportError::TooLarge(_))
        ));
        assert!(matches!(
            document_text(b"%PDF-1.4 nothing", "cv.pdf", &Limits::default()),
            Err(ImportError::Unreadable(_))
        ));
        assert_eq!(tidy("a  \n\n\n\nb\n"), "a\n\nb");
    }
}
