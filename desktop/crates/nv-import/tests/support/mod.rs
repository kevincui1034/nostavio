//! Shared by the area A reader tests: fixture paths, golden files, the "never invents" check,
//! and small writers for the real files the readers take (zip, PDF, DOCX, XLSX), so the
//! extraction paths are covered without binary fixtures in the repository.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;

use nv_core::ImportBatch;
use nv_import::text::{never_invents_form, words};

/// `desktop/fixtures/import`.
pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("import")
}

pub fn read_fixture(rel: &str) -> String {
    let p = fixtures().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Compare `value` with `expected/<name>.json`; `NV_IMPORT_WRITE=1` writes it instead.
pub fn golden(name: &str, value: &ImportBatch) {
    let path = fixtures().join("expected").join(format!("{name}.json"));
    let json = serde_json::to_string_pretty(value).unwrap() + "\n";
    if std::env::var("NV_IMPORT_WRITE").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &json).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "no golden file {}; run with NV_IMPORT_WRITE=1 and review it",
            path.display()
        )
    });
    let want = want.replace("\r\n", "\n");
    if want != json {
        // Show the first differing line, then fail.
        for (i, (a, b)) in want.lines().zip(json.lines()).enumerate() {
            if a != b {
                panic!(
                    "{name}: golden differs at line {}:\n  want: {a}\n  got:  {b}",
                    i + 1
                );
            }
        }
        panic!("{name}: golden differs in length");
    }
}

/// Every value a batch carries that a reader copies from its input (names, titles, places,
/// links, bullets, skills, facts, answers, applications, cover points, voice, unplaced).
/// `dates` too, unless `with_dates` is false (a display form the reader composes).
pub fn values(b: &ImportBatch, with_dates: bool) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for f in &b.identity {
        v.push(f.value.clone());
    }
    for e in &b.entries {
        v.extend([
            e.name.clone(),
            e.role.clone(),
            e.summary.clone(),
            e.location.clone(),
            e.link.clone(),
        ]);
        if with_dates {
            v.push(e.dates.clone());
        }
        v.extend(e.bullets.iter().map(|x| x.text.clone()));
        v.extend(e.skills.iter().cloned());
    }
    v.extend(b.skills.iter().map(|s| s.name.clone()));
    for a in &b.applications {
        v.extend([
            a.company.clone(),
            a.role.clone(),
            a.status.clone(),
            a.link.clone(),
        ]);
    }
    for a in &b.answers {
        v.extend([a.question.clone(), a.answer.clone()]);
    }
    v.extend(b.cover_points.iter().cloned());
    v.extend(b.voice.iter().cloned());
    v.extend(b.reader.unplaced.iter().cloned());
    v.retain(|s| !s.is_empty());
    v
}

/// The rule: every value's normal form is a substring of the source's.
pub fn assert_substrings(b: &ImportBatch, source: &str, what: &str) {
    let src = never_invents_form(source);
    for v in values(b, true) {
        assert!(
            src.contains(&never_invents_form(&v)),
            "{what}: {v:?} is not in the source"
        );
    }
}

/// The looser rule for readers that compose a value from several cells (`First Last`,
/// `Spanish (Native)`, `Mar 2021 – Present`, `Location: Remote`): every word of every value
/// is a word of the source, or one of the reader's own `labels`.
pub fn assert_words(b: &ImportBatch, source: &str, labels: &[&str], what: &str) {
    let src: BTreeSet<String> = words(source).into_iter().collect();
    let mut all = values(b, true);
    all.extend(b.applications.iter().map(|a| a.notes.clone()));
    for v in all {
        for w in words(&v) {
            assert!(
                src.contains(&w) || labels.contains(&w.as_str()),
                "{what}: the word {w:?} of {v:?} is not in the source"
            );
        }
    }
}

/// Every file under `dir`, as text, one after another.
pub fn all_text(dir: &std::path::Path) -> String {
    let mut s = String::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            s.push_str(&all_text(&p));
        } else {
            s.push_str(&String::from_utf8_lossy(&std::fs::read(&p).unwrap()));
            s.push('\n');
        }
    }
    s
}

/// The one documented transformation (LaTeX made plain) applied to a source or a value,
/// then the "never invents" form, with inline Markdown marks and a name's hyphens off.
pub fn notes_honest_form(s: &str) -> String {
    let plain = nv_import::notes::plain_latex(s);
    let plain: String = plain
        .replace("[[", "")
        .replace("]]", "")
        .chars()
        .filter(|c| !matches!(c, '`' | '*' | '-' | '_' | '–' | '—'))
        .collect();
    nv_import::text::never_invents_form(&plain)
}

/// Every file of the folder, and each string of every JSON block decoded (the bank's LaTeX
/// is written escaped), as one source.
pub fn notes_source(dir: &std::path::Path) -> String {
    let mut s = all_text(dir);
    fn strings(v: &serde_json::Value, out: &mut String) {
        match v {
            serde_json::Value::String(x) => {
                out.push_str(x);
                out.push('\n');
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
            serde_json::Value::Object(o) => o.values().for_each(|x| strings(x, out)),
            _ => {}
        }
    }
    let text = s.clone();
    for block in text.split("```json").skip(1) {
        if let Some(body) = block.split("```").next()
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(body)
        {
            strings(&v, &mut s);
        }
    }
    s
}

/// The rule: every value the reader emits is, LaTeX made plain on both sides, a substring of
/// the source. A languages fact is checked by its parts (the reader words it `X (spoken: …,
/// written: …)`); dates are a display form and left out (`values(_, false)`).
pub fn assert_notes_honest(b: &nv_core::ImportBatch, dir: &std::path::Path) {
    let src = notes_honest_form(&notes_source(dir));
    let mut vals = values(b, false);
    vals.retain(|v| {
        !b.identity
            .iter()
            .any(|f| f.field == "languages" && f.value == *v)
    });
    for f in b.identity.iter().filter(|f| f.field == "languages") {
        for part in f.value.split(['(', ')', ',']).map(|p| {
            p.trim()
                .trim_start_matches("spoken:")
                .trim_start_matches("written:")
        }) {
            vals.push(part.trim().to_string());
        }
    }
    for v in vals.into_iter().filter(|v| !v.trim().is_empty()) {
        assert!(
            src.contains(&notes_honest_form(&v)),
            "{v:?} is not in the source (normalised: {:?})",
            notes_honest_form(&v)
        );
    }
}

// ---------------------------------------------------------------------------------------
// Writers.

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (!(crc & 1)).wrapping_add(1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// One zip entry to write.
pub struct ZipSpec {
    pub name: String,
    pub data: Vec<u8>,
    pub deflate: bool,
    /// The uncompressed size the directory claims (`None`: the true one).
    pub claim: Option<u32>,
}

impl ZipSpec {
    pub fn new(name: &str, data: impl Into<Vec<u8>>) -> ZipSpec {
        ZipSpec {
            name: name.into(),
            data: data.into(),
            deflate: true,
            claim: None,
        }
    }
}

/// A zip archive of `entries`.
pub fn zip(entries: &[ZipSpec]) -> Vec<u8> {
    let mut z = Vec::new();
    let mut dir = Vec::new();
    for e in entries {
        let (method, body): (u16, Vec<u8>) = if e.deflate {
            let mut enc =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            enc.write_all(&e.data).unwrap();
            (8, enc.finish().unwrap())
        } else {
            (0, e.data.clone())
        };
        let crc = crc32(&e.data);
        let size = e.claim.unwrap_or(e.data.len() as u32);
        let name = e.name.as_bytes();
        let at = z.len() as u32;
        z.extend_from_slice(b"PK\x03\x04");
        z.extend_from_slice(&20u16.to_le_bytes());
        z.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        z.extend_from_slice(&method.to_le_bytes());
        z.extend_from_slice(&[0, 0, 0, 0]); // time, date
        z.extend_from_slice(&crc.to_le_bytes());
        z.extend_from_slice(&(body.len() as u32).to_le_bytes());
        z.extend_from_slice(&size.to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(name);
        z.extend_from_slice(&body);
        dir.extend_from_slice(b"PK\x01\x02");
        dir.extend_from_slice(&20u16.to_le_bytes());
        dir.extend_from_slice(&20u16.to_le_bytes());
        dir.extend_from_slice(&0x0800u16.to_le_bytes());
        dir.extend_from_slice(&method.to_le_bytes());
        dir.extend_from_slice(&[0, 0, 0, 0]);
        dir.extend_from_slice(&crc.to_le_bytes());
        dir.extend_from_slice(&(body.len() as u32).to_le_bytes());
        dir.extend_from_slice(&size.to_le_bytes());
        dir.extend_from_slice(&(name.len() as u16).to_le_bytes());
        dir.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // extra, comment, disk, attrs
        dir.extend_from_slice(&at.to_le_bytes());
        dir.extend_from_slice(name);
    }
    let dir_at = z.len() as u32;
    let dir_len = dir.len() as u32;
    z.extend_from_slice(&dir);
    z.extend_from_slice(b"PK\x05\x06");
    z.extend_from_slice(&[0, 0, 0, 0]);
    z.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    z.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    z.extend_from_slice(&dir_len.to_le_bytes());
    z.extend_from_slice(&dir_at.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z
}

/// WinAnsi bytes of a PDF string, escaped.
fn pdf_string(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for c in s.chars() {
        let b: u8 = match c {
            '–' => 0x96,
            '—' => 0x97,
            '•' => 0x95,
            '’' => 0x92,
            '‘' => 0x91,
            '“' => 0x93,
            '”' => 0x94,
            '·' => 0xB7,
            c if (c as u32) < 0x100 => c as u32 as u8,
            _ => b'?',
        };
        if matches!(b, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(b);
    }
    out
}

/// A one-page PDF: each `(x, y, text)` drawn in Helvetica 10, in the order given (the order a
/// text extractor reads them in).
pub fn pdf(runs: &[(f32, f32, String)], draw_box: bool) -> Vec<u8> {
    let mut stream: Vec<u8> = Vec::new();
    if draw_box {
        stream.extend_from_slice(b"0.5 g 40 40 532 712 re f\n");
    }
    for (x, y, t) in runs {
        stream.extend_from_slice(format!("BT /F1 10 Tf {x} {y} Td (").as_bytes());
        stream.extend_from_slice(&pdf_string(t));
        stream.extend_from_slice(b") Tj ET\n");
    }
    let resources = if runs.is_empty() {
        "<< >>".to_string()
    } else {
        "<< /Font << /F1 5 0 R >> >>".to_string()
    };
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources {resources} >>").into_bytes(),
    ];
    let mut s4 = format!("<< /Length {} >>\nstream\n", stream.len()).into_bytes();
    s4.extend_from_slice(&stream);
    s4.extend_from_slice(b"\nendstream");
    objs.push(s4);
    objs.push(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    );
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A text's lines as PDF runs in one column at `x`, from the top.
pub fn column(text: &str, x: f32) -> Vec<(f32, f32, String)> {
    let mut y = 760.0;
    let mut out = Vec::new();
    for line in text.lines() {
        if !line.trim().is_empty() {
            out.push((x, y, line.to_string()));
        }
        y -= 13.0;
    }
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A DOCX whose paragraphs are `text`'s lines: a `• ` line becomes a numbered (list)
/// paragraph without the glyph, as Word writes bullets; tabs become `w:tab`.
pub fn docx(text: &str) -> Vec<u8> {
    let mut body = String::new();
    for line in text.lines() {
        let (listed, line) = match line.strip_prefix("• ") {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        body.push_str("<w:p>");
        if listed {
            body.push_str("<w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>");
        }
        for (i, part) in line.split('\t').enumerate() {
            if i > 0 {
                body.push_str("<w:r><w:tab/></w:r>");
            }
            if !part.is_empty() {
                body.push_str(&format!(
                    "<w:r><w:rPr><w:sz w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    xml_escape(part)
                ));
            }
        }
        body.push_str("</w:p>");
    }
    let doc = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}<w:sectPr/></w:body></w:document>"
    );
    zip(&[
        ZipSpec::new(
            "[Content_Types].xml",
            "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>",
        ),
        ZipSpec::new("word/document.xml", doc),
    ])
}

/// One XLSX sheet: its name and rows; a cell starting with `=` is written as a formula, one
/// starting with `#d` as a day number in a date format (`#d46095`).
pub struct XlsxSheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    /// Shared strings (as Excel writes) or inline strings.
    pub shared: bool,
}

fn col_name(mut c: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s
}

pub fn xlsx(sheets: &[XlsxSheet]) -> Vec<u8> {
    let mut strings: Vec<String> = Vec::new();
    let mut files: Vec<ZipSpec> = Vec::new();
    let mut wb_sheets = String::new();
    let mut rels = String::new();
    for (i, s) in sheets.iter().enumerate() {
        let mut data = String::new();
        for (r, row) in s.rows.iter().enumerate() {
            data.push_str(&format!("<row r=\"{}\">", r + 1));
            for (c, v) in row.iter().enumerate() {
                if v.is_empty() {
                    continue;
                }
                let at = format!("{}{}", col_name(c), r + 1);
                if let Some(f) = v.strip_prefix('=') {
                    data.push_str(&format!(
                        "<c r=\"{at}\" t=\"str\"><f>{}</f><v>cached</v></c>",
                        xml_escape(f)
                    ));
                } else if let Some(n) = v.strip_prefix("#d") {
                    data.push_str(&format!("<c r=\"{at}\" s=\"1\"><v>{n}</v></c>"));
                } else if s.shared {
                    let idx = strings.iter().position(|x| x == v).unwrap_or_else(|| {
                        strings.push(v.clone());
                        strings.len() - 1
                    });
                    data.push_str(&format!("<c r=\"{at}\" t=\"s\"><v>{idx}</v></c>"));
                } else {
                    data.push_str(&format!(
                        "<c r=\"{at}\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                        xml_escape(v)
                    ));
                }
            }
            data.push_str("</row>");
        }
        files.push(ZipSpec::new(
            &format!("xl/worksheets/sheet{}.xml", i + 1),
            format!("<?xml version=\"1.0\"?><worksheet><sheetData>{data}</sheetData></worksheet>"),
        ));
        wb_sheets.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>",
            xml_escape(&s.name),
            i + 1,
            i + 1
        ));
        rels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{}.xml\"/>",
            i + 1,
            i + 1
        ));
    }
    let sst: String = strings
        .iter()
        .map(|s| format!("<si><t>{}</t></si>", xml_escape(s)))
        .collect();
    files.push(ZipSpec::new(
        "xl/workbook.xml",
        format!("<?xml version=\"1.0\"?><workbook xmlns:r=\"r\"><workbookPr/><sheets>{wb_sheets}</sheets></workbook>"),
    ));
    files.push(ZipSpec::new(
        "xl/_rels/workbook.xml.rels",
        format!("<?xml version=\"1.0\"?><Relationships>{rels}</Relationships>"),
    ));
    files.push(ZipSpec::new(
        "xl/sharedStrings.xml",
        format!(
            "<?xml version=\"1.0\"?><sst count=\"{0}\" uniqueCount=\"{0}\">{sst}</sst>",
            strings.len()
        ),
    ));
    files.push(ZipSpec::new(
        "xl/styles.xml",
        "<?xml version=\"1.0\"?><styleSheet><numFmts count=\"1\"><numFmt numFmtId=\"164\" formatCode=\"d mmm yyyy\"/></numFmts><cellXfs count=\"2\"><xf numFmtId=\"0\"/><xf numFmtId=\"164\" applyNumberFormat=\"1\"/></cellXfs></styleSheet>",
    ));
    zip(&files)
}

/// A small deterministic random source (xorshift), so property tests need no crate.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}
