//! Résumé text for `ImportResume`: PDF through `pdf-extract`, DOCX by reading
//! `word/document.xml` out of the ZIP container. Bounded: the file size, the inflated XML size and
//! the returned text are all capped. The text is data for a prompt; it is never logged.

use std::io::Read;
use std::path::Path;

/// Largest résumé file accepted.
pub const MAX_RESUME_BYTES: u64 = 10 * 1024 * 1024;
/// Longest text returned (a two-page résumé is about 8,000 characters).
pub const MAX_RESUME_TEXT_CHARS: usize = 60_000;
/// Largest inflated `word/document.xml` accepted (guards against ZIP bombs).
const MAX_DOCX_XML_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ExtractError {
    #[error("the file is larger than {} MB", MAX_RESUME_BYTES / (1024 * 1024))]
    TooLarge,
    #[error("only PDF and DOCX résumés can be imported")]
    Unsupported,
    #[error("cannot read the PDF: {0}")]
    Pdf(String),
    #[error("cannot read the DOCX: {0}")]
    Docx(String),
    #[error("the document has no text (a scanned image?)")]
    Empty,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<ExtractError> for crate::AgentError {
    fn from(e: ExtractError) -> Self {
        match e {
            ExtractError::Io(io) => crate::AgentError::Io(io),
            other => crate::AgentError::Parse(other.to_string()),
        }
    }
}

/// The text of a PDF or DOCX résumé, whitespace tidied and capped at
/// [`MAX_RESUME_TEXT_CHARS`].
pub fn extract_resume_text(path: &Path) -> Result<String, ExtractError> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_RESUME_BYTES {
        return Err(ExtractError::TooLarge);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let bytes = std::fs::read(path)?;
    let raw = match ext.as_str() {
        "pdf" => pdf_text(&bytes)?,
        "docx" => docx_text(&bytes)?,
        _ => {
            // Sniff the content when the extension is missing or wrong.
            if bytes.starts_with(b"%PDF") {
                pdf_text(&bytes)?
            } else if bytes.starts_with(b"PK\x03\x04") {
                docx_text(&bytes)?
            } else {
                return Err(ExtractError::Unsupported);
            }
        }
    };
    let text = tidy(&raw);
    if text.trim().is_empty() {
        return Err(ExtractError::Empty);
    }
    Ok(text)
}

fn pdf_text(bytes: &[u8]) -> Result<String, ExtractError> {
    // pdf-extract can panic on malformed files; a bad upload must not take the host down.
    match std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes)) {
        Ok(Ok(s)) => Ok(s),
        Ok(Err(e)) => Err(ExtractError::Pdf(e.to_string())),
        Err(_) => Err(ExtractError::Pdf("the PDF could not be parsed".into())),
    }
}

/// Collapse runs of blank lines and trailing spaces; cap the length.
fn tidy(s: &str) -> String {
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
    if out.chars().count() > MAX_RESUME_TEXT_CHARS {
        out.chars().take(MAX_RESUME_TEXT_CHARS).collect()
    } else {
        out
    }
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(i)?,
        *b.get(i + 1)?,
        *b.get(i + 2)?,
        *b.get(i + 3)?,
    ]))
}

/// One entry's bytes from a ZIP archive, by name. Stored and deflated entries only.
pub(crate) fn zip_entry(bytes: &[u8], wanted: &str, max: u64) -> Result<Vec<u8>, ExtractError> {
    let bad = |m: &str| ExtractError::Docx(m.to_string());
    // End of central directory: the last `PK\x05\x06` within the final 64 KiB + 22 bytes.
    let start = bytes.len().saturating_sub(65_557);
    let eocd = (start..bytes.len().saturating_sub(21))
        .rev()
        .find(|&i| bytes.get(i..i + 4) == Some(b"PK\x05\x06"))
        .ok_or_else(|| bad("not a ZIP file"))?;
    let count = usize::from(u16_at(bytes, eocd + 10).ok_or_else(|| bad("truncated"))?);
    let mut p = u32_at(bytes, eocd + 16).ok_or_else(|| bad("truncated"))? as usize;
    for _ in 0..count.min(10_000) {
        if bytes.get(p..p + 4) != Some(b"PK\x01\x02") {
            return Err(bad("damaged central directory"));
        }
        let method = u16_at(bytes, p + 10).ok_or_else(|| bad("truncated"))?;
        let csize = u32_at(bytes, p + 20).ok_or_else(|| bad("truncated"))? as usize;
        let name_len = usize::from(u16_at(bytes, p + 28).ok_or_else(|| bad("truncated"))?);
        let extra_len = usize::from(u16_at(bytes, p + 30).ok_or_else(|| bad("truncated"))?);
        let comment_len = usize::from(u16_at(bytes, p + 32).ok_or_else(|| bad("truncated"))?);
        let local = u32_at(bytes, p + 42).ok_or_else(|| bad("truncated"))? as usize;
        let name = bytes
            .get(p + 46..p + 46 + name_len)
            .ok_or_else(|| bad("truncated"))?;
        if name == wanted.as_bytes() {
            if bytes.get(local..local + 4) != Some(b"PK\x03\x04") {
                return Err(bad("damaged entry"));
            }
            let lname = usize::from(u16_at(bytes, local + 26).ok_or_else(|| bad("truncated"))?);
            let lextra = usize::from(u16_at(bytes, local + 28).ok_or_else(|| bad("truncated"))?);
            let data_at = local + 30 + lname + lextra;
            let data = bytes
                .get(data_at..data_at + csize)
                .ok_or_else(|| bad("truncated entry"))?;
            let mut out = Vec::new();
            match method {
                0 => out.extend_from_slice(data),
                8 => {
                    flate2::read::DeflateDecoder::new(data)
                        .take(max + 1)
                        .read_to_end(&mut out)
                        .map_err(|_| bad("cannot inflate"))?;
                }
                _ => return Err(bad("unsupported compression")),
            }
            if out.len() as u64 > max {
                return Err(bad("document too large"));
            }
            return Ok(out);
        }
        p += 46 + name_len + extra_len + comment_len;
    }
    Err(bad("no word/document.xml"))
}

fn docx_text(bytes: &[u8]) -> Result<String, ExtractError> {
    let xml = zip_entry(bytes, "word/document.xml", MAX_DOCX_XML_BYTES)?;
    Ok(wordml_text(&String::from_utf8_lossy(&xml)))
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// WordprocessingML to plain text: `w:t` runs, tabs, breaks, and one line per paragraph.
pub(crate) fn wordml_text(xml: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    let mut in_text = false;
    while let Some(lt) = rest.find('<') {
        if in_text {
            out.push_str(&decode_entities(&rest[..lt]));
        }
        let Some(gt) = rest[lt..].find('>') else {
            break;
        };
        let tag = &rest[lt + 1..lt + gt];
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        let closing = tag.starts_with('/');
        let self_closing = tag.ends_with('/');
        match name {
            "w:t" if !closing && !self_closing => in_text = true,
            "w:t" if closing => in_text = false,
            "w:tab" if !closing => out.push('\t'),
            "w:br" | "w:cr" if !closing => out.push('\n'),
            "w:p" if closing => out.push('\n'),
            _ => {}
        }
        rest = &rest[lt + gt + 1..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A minimal DOCX: one deflated `word/document.xml`.
    pub(crate) fn make_docx(xml: &str) -> Vec<u8> {
        let mut enc =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(xml.as_bytes()).unwrap();
        let data = enc.finish().unwrap();
        let name = b"word/document.xml";
        let mut z = Vec::new();
        // local header
        z.extend_from_slice(b"PK\x03\x04");
        z.extend_from_slice(&[20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        z.extend_from_slice(&0u32.to_le_bytes()); // crc (not checked)
        z.extend_from_slice(&(data.len() as u32).to_le_bytes());
        z.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(name);
        z.extend_from_slice(&data);
        let cd = z.len();
        z.extend_from_slice(b"PK\x01\x02");
        z.extend_from_slice(&[20, 0, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        z.extend_from_slice(&0u32.to_le_bytes());
        z.extend_from_slice(&(data.len() as u32).to_le_bytes());
        z.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        z.extend_from_slice(&[0, 0, 0, 0]);
        z.extend_from_slice(&0u32.to_le_bytes()); // local header offset
        z.extend_from_slice(name);
        let cd_len = z.len() - cd;
        z.extend_from_slice(b"PK\x05\x06");
        z.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0]);
        z.extend_from_slice(&(cd_len as u32).to_le_bytes());
        z.extend_from_slice(&(cd as u32).to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z
    }

    #[test]
    fn docx_paragraphs_and_entities() {
        let xml = r#"<?xml version="1.0"?><w:document><w:body><w:p><w:r><w:t>Jordan Example</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Built &amp; shipped </w:t></w:r><w:r><w:tab/><w:t>Rust &lt;2024&gt;</w:t></w:r></w:p></w:body></w:document>"#;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("cv.docx");
        std::fs::write(&p, make_docx(xml)).unwrap();
        let text = extract_resume_text(&p).unwrap();
        assert_eq!(text, "Jordan Example\nBuilt & shipped \tRust <2024>");
    }

    /// A one-page PDF with one line of Helvetica text, xref offsets computed.
    fn make_pdf(text: &str) -> Vec<u8> {
        let stream = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_string(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes(),
        );
        for off in offsets {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdf_text() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("cv.pdf");
        std::fs::write(&p, make_pdf("Jordan Example Backend Engineer")).unwrap();
        let text = extract_resume_text(&p).unwrap();
        assert!(text.contains("Jordan Example Backend Engineer"), "{text:?}");
        // Sniffed by content when the extension is missing.
        let q = dir.path().join("upload");
        std::fs::write(&q, make_pdf("Sniffed")).unwrap();
        assert!(extract_resume_text(&q).unwrap().contains("Sniffed"));
    }

    #[test]
    fn limits_and_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("cv.txt");
        std::fs::write(&p, "plain").unwrap();
        assert!(matches!(
            extract_resume_text(&p),
            Err(ExtractError::Unsupported)
        ));
        let big = dir.path().join("big.pdf");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(MAX_RESUME_BYTES + 1).unwrap();
        assert!(matches!(
            extract_resume_text(&big),
            Err(ExtractError::TooLarge)
        ));
        let broken = dir.path().join("broken.pdf");
        std::fs::write(&broken, b"%PDF-1.4 not really").unwrap();
        assert!(matches!(
            extract_resume_text(&broken),
            Err(ExtractError::Pdf(_))
        ));
        let notzip = dir.path().join("x.docx");
        std::fs::write(&notzip, b"nope").unwrap();
        assert!(matches!(
            extract_resume_text(&notzip),
            Err(ExtractError::Docx(_))
        ));
    }

    #[test]
    fn tidy_caps_and_collapses() {
        assert_eq!(tidy("a  \n\n\n\nb\n"), "a\n\nb");
        let long = "x".repeat(MAX_RESUME_TEXT_CHARS + 50);
        assert_eq!(tidy(&long).chars().count(), MAX_RESUME_TEXT_CHARS);
    }
}
