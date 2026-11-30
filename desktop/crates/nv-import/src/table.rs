//! Tables (area A): CSV text and XLSX workbooks to rows of cells, and Markdown tables.
//!
//! Every cell is text. Nothing is evaluated: a CSV cell is its characters; an XLSX formula
//! cell is its formula's text with `=` in front (never the cached result, never run), and is
//! marked so the reader can say so. Day cells of a workbook (a date number format) are read
//! as `YYYY-MM-DD`.

use crate::dates::excel_serial_day;
use crate::text::{Xml, XmlTokens, decode_entities, xml_attr};
use crate::zip::Zip;
use crate::{ImportError, Limits};

/// One cell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    /// An XLSX formula (its text is the formula, with `=`), or a CSV cell starting with `=`.
    pub formula: bool,
}

impl Cell {
    pub fn text(s: impl Into<String>) -> Cell {
        let text: String = s.into();
        let formula = text.trim_start().starts_with('=');
        Cell { text, formula }
    }
}

/// One sheet (a CSV file is one sheet named after nothing).
#[derive(Debug, Clone, Default)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<Cell>>,
}

/// The delimiter a CSV text uses: the one of `,` `;` `\t` `|` seen most often, outside
/// quotes, over the first lines.
fn sniff_delimiter(text: &str) -> u8 {
    let mut counts = [0usize; 4];
    let cands = *b",;\t|";
    let mut in_quotes = false;
    let mut lines = 0;
    for b in text.bytes() {
        match b {
            b'"' => in_quotes = !in_quotes,
            b'\n' if !in_quotes => {
                lines += 1;
                if lines >= 20 {
                    break;
                }
            }
            _ if !in_quotes => {
                if let Some(i) = cands.iter().position(|c| *c == b) {
                    counts[i] += 1;
                }
            }
            _ => {}
        }
    }
    let best = counts
        .iter()
        .enumerate()
        .max_by_key(|(i, c)| (**c, std::cmp::Reverse(*i)))
        .map_or(0, |(i, _)| i);
    if counts[best] == 0 { b',' } else { cands[best] }
}

/// CSV text to rows. Records of any length; quoting and line breaks inside quotes as RFC 4180.
pub fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(sniff_delimiter(text))
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for rec in rdr.records() {
        match rec {
            Ok(r) => rows.push(r.iter().map(|c| c.to_string()).collect()),
            // A broken record (a stray quote) ends the reading; what came before stands.
            Err(_) => break,
        }
    }
    rows
}

/// A CSV file as one sheet.
pub fn csv_sheet(text: &str) -> Sheet {
    Sheet {
        name: String::new(),
        rows: csv_rows(text)
            .into_iter()
            .map(|r| r.into_iter().map(Cell::text).collect())
            .collect(),
    }
}

/// `A`→0, `B`→1, `AA`→26: the column of a cell reference (`C7`).
fn column_of(reference: &str) -> Option<usize> {
    let letters: String = reference
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let mut n = 0usize;
    for c in letters.chars() {
        n = n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    Some(n - 1)
}

/// The text of every `<t>` inside the XML between tokens, joined.
fn shared_strings(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    let mut in_t = false;
    let mut in_rph = false;
    for tok in XmlTokens::new(xml) {
        match tok {
            Xml::Start {
                name: "si", empty, ..
            } => {
                if empty {
                    out.push(String::new());
                } else {
                    cur = Some(String::new());
                }
            }
            Xml::End { name: "si" } => out.push(cur.take().unwrap_or_default()),
            Xml::Start { name: "rPh", .. } => in_rph = true,
            Xml::End { name: "rPh" } => in_rph = false,
            Xml::Start {
                name: "t", empty, ..
            } => in_t = !empty,
            Xml::End { name: "t" } => in_t = false,
            Xml::Text(t) if in_t && !in_rph => {
                if let Some(c) = cur.as_mut() {
                    c.push_str(&decode_entities(t));
                }
            }
            _ => {}
        }
    }
    out
}

/// Which cell styles (by index) show a day: built-in date formats 14–22 and 45–47, and custom
/// formats whose code has a day, month or year part outside quotes.
fn date_styles(styles: &str) -> Vec<bool> {
    let mut custom: Vec<(u32, bool)> = Vec::new();
    let mut xfs: Vec<bool> = Vec::new();
    let mut in_xfs = false;
    for tok in XmlTokens::new(styles) {
        match tok {
            Xml::Start {
                name: "numFmt",
                attrs,
                ..
            } => {
                let id = xml_attr(attrs, "numFmtId").and_then(|v| v.parse().ok());
                let code = xml_attr(attrs, "formatCode").unwrap_or_default();
                if let Some(id) = id {
                    custom.push((id, format_is_date(&code)));
                }
            }
            Xml::Start {
                name: "cellXfs",
                empty,
                ..
            } => in_xfs = !empty,
            Xml::End { name: "cellXfs" } => in_xfs = false,
            Xml::Start {
                name: "xf", attrs, ..
            } if in_xfs => {
                let id: u32 = xml_attr(attrs, "numFmtId")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let is_date =
                    matches!(id, 14..=22 | 45..=47) || custom.iter().any(|(c, d)| *c == id && *d);
                xfs.push(is_date);
            }
            _ => {}
        }
    }
    xfs
}

fn format_is_date(code: &str) -> bool {
    let mut quoted = false;
    let mut bracket = false;
    for c in code.chars() {
        match c {
            '"' => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            'd' | 'D' | 'y' | 'Y' | 'm' | 'M' if !quoted && !bracket => return true,
            _ => {}
        }
    }
    false
}

/// The rows of one worksheet's XML.
fn sheet_rows(xml: &str, strings: &[String], dates: &[bool], date1904: bool) -> Vec<Vec<Cell>> {
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut row: Vec<Cell> = Vec::new();
    let mut row_no: Option<usize> = None;
    // The cell being read.
    let mut col = 0usize;
    let mut kind = String::new();
    let mut style = 0usize;
    let mut value = String::new();
    let mut formula = String::new();
    let mut has_formula = false;
    let mut inline = String::new();
    let mut in_v = false;
    let mut in_f = false;
    let mut in_t = false;
    let mut next_col = 0usize;
    for tok in XmlTokens::new(xml) {
        match tok {
            Xml::Start {
                name: "row",
                attrs,
                empty,
            } => {
                row = Vec::new();
                next_col = 0;
                let r: Option<usize> = xml_attr(attrs, "r").and_then(|v| v.parse().ok());
                if let Some(r) = r {
                    // Rows the sheet leaves out are empty rows.
                    let want = r.saturating_sub(1);
                    while rows.len() < want && rows.len() < 1_000_000 {
                        rows.push(Vec::new());
                    }
                }
                row_no = r;
                if empty {
                    rows.push(Vec::new());
                }
            }
            Xml::End { name: "row" } => {
                rows.push(std::mem::take(&mut row));
                let _ = row_no.take();
            }
            Xml::Start {
                name: "c",
                attrs,
                empty,
            } => {
                col = xml_attr(attrs, "r")
                    .and_then(|r| column_of(&r))
                    .unwrap_or(next_col);
                kind = xml_attr(attrs, "t").unwrap_or_default();
                style = xml_attr(attrs, "s")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                value.clear();
                formula.clear();
                inline.clear();
                has_formula = false;
                if empty {
                    next_col = col + 1;
                }
            }
            Xml::Start {
                name: "f", empty, ..
            } => {
                has_formula = true;
                in_f = !empty;
            }
            Xml::End { name: "f" } => in_f = false,
            Xml::Start {
                name: "v", empty, ..
            } => in_v = !empty,
            Xml::End { name: "v" } => in_v = false,
            Xml::Start {
                name: "t", empty, ..
            } => in_t = !empty,
            Xml::End { name: "t" } => in_t = false,
            Xml::Text(t) => {
                if in_f {
                    formula.push_str(&decode_entities(t));
                } else if in_v {
                    value.push_str(&decode_entities(t));
                } else if in_t {
                    inline.push_str(&decode_entities(t));
                }
            }
            Xml::End { name: "c" } => {
                let cell = if has_formula {
                    Cell {
                        text: format!("={formula}"),
                        formula: true,
                    }
                } else {
                    let text = match kind.as_str() {
                        "s" => value
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| strings.get(i).cloned())
                            .unwrap_or_default(),
                        "inlineStr" => inline.clone(),
                        "b" => if value.trim() == "1" { "TRUE" } else { "FALSE" }.to_string(),
                        "e" => String::new(),
                        _ => {
                            let v = value.trim();
                            match v.parse::<f64>() {
                                Ok(n) if dates.get(style).copied().unwrap_or(false) => {
                                    excel_serial_day(n, date1904).unwrap_or_else(|| v.to_string())
                                }
                                _ => v.to_string(),
                            }
                        }
                    };
                    Cell {
                        text,
                        formula: false,
                    }
                };
                if col < 16_384 {
                    while row.len() < col {
                        row.push(Cell::default());
                    }
                    if row.len() == col {
                        row.push(cell);
                    }
                }
                next_col = col + 1;
            }
            _ => {}
        }
    }
    rows
}

/// Resolve a relationship target against `xl/`.
fn sheet_path(target: &str) -> String {
    let t = target.trim_start_matches('/');
    if t.starts_with("xl/") {
        t.to_string()
    } else {
        format!("xl/{t}")
    }
}

/// An XLSX workbook's sheets, in workbook order.
pub fn xlsx_sheets(bytes: &[u8], limits: &Limits) -> Result<Vec<Sheet>, ImportError> {
    let mut zip = Zip::open(bytes, limits)?;
    let workbook = zip
        .read_named("xl/workbook.xml")?
        .ok_or_else(|| ImportError::Unreadable("the workbook has no sheets list".into()))?;
    let workbook = String::from_utf8_lossy(&workbook).into_owned();
    let rels = zip
        .read_named("xl/_rels/workbook.xml.rels")?
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let strings = zip
        .read_named("xl/sharedStrings.xml")?
        .map(|b| shared_strings(&String::from_utf8_lossy(&b)))
        .unwrap_or_default();
    let dates = zip
        .read_named("xl/styles.xml")?
        .map(|b| date_styles(&String::from_utf8_lossy(&b)))
        .unwrap_or_default();
    let mut date1904 = false;
    let mut listed: Vec<(String, String)> = Vec::new();
    for tok in XmlTokens::new(&workbook) {
        if let Xml::Start { name, attrs, .. } = tok {
            match name {
                "workbookPr" => {
                    let v = xml_attr(attrs, "date1904").unwrap_or_default();
                    date1904 = v == "1" || v == "true";
                }
                "sheet" => {
                    let n = xml_attr(attrs, "name").unwrap_or_default();
                    let id = xml_attr(attrs, "r:id").unwrap_or_default();
                    listed.push((n, id));
                }
                _ => {}
            }
        }
    }
    let mut targets: Vec<(String, String)> = Vec::new();
    for tok in XmlTokens::new(&rels) {
        if let Xml::Start {
            name: "Relationship",
            attrs,
            ..
        } = tok
        {
            let id = xml_attr(attrs, "Id").unwrap_or_default();
            let target = xml_attr(attrs, "Target").unwrap_or_default();
            targets.push((id, target));
        }
    }
    let mut sheets = Vec::new();
    for (i, (name, id)) in listed.iter().enumerate() {
        let path = targets
            .iter()
            .find(|(rid, _)| rid == id)
            .map(|(_, t)| sheet_path(t))
            .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", i + 1));
        let Some(xml) = zip.read_named(&path)? else {
            continue;
        };
        let rows = sheet_rows(&String::from_utf8_lossy(&xml), &strings, &dates, date1904);
        sheets.push(Sheet {
            name: name.clone(),
            rows,
        });
    }
    if sheets.is_empty() {
        return Err(ImportError::Unreadable("the workbook has no sheets".into()));
    }
    Ok(sheets)
}

/// The Markdown tables in `text`: each a header row and its body rows (the `---` row dropped).
/// A table is consecutive lines that start with `|`.
pub fn markdown_tables(text: &str) -> Vec<Vec<Vec<String>>> {
    let mut tables = Vec::new();
    let mut cur: Vec<Vec<String>> = Vec::new();
    for line in text.lines().chain(std::iter::once("")) {
        let t = line.trim();
        if t.starts_with('|') {
            let inner = t.trim_start_matches('|');
            let inner = inner.strip_suffix('|').unwrap_or(inner);
            let cells: Vec<String> = split_pipes(inner);
            let is_rule = cells
                .iter()
                .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
            if !is_rule {
                cur.push(cells);
            }
        } else if !cur.is_empty() {
            tables.push(std::mem::take(&mut cur));
        }
    }
    tables
}

/// Split a table row on `|`, keeping `\|` as a character.
fn split_pipes(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '|' => out.push(std::mem::take(&mut cur).trim().to_string()),
            c => cur.push(c),
        }
    }
    out.push(cur.trim().to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_with_quotes_and_semicolons() {
        let rows = csv_rows("a;b;c\n\"x;1\";\"line\nbreak\";z\n");
        assert_eq!(rows[0], vec!["a", "b", "c"]);
        assert_eq!(rows[1], vec!["x;1", "line\nbreak", "z"]);
        assert_eq!(sniff_delimiter("a\tb\tc\n1\t2\t3"), b'\t');
    }

    #[test]
    fn columns_and_markdown() {
        assert_eq!(column_of("A1"), Some(0));
        assert_eq!(column_of("AB12"), Some(27));
        let t = markdown_tables("x\n| A | B |\n|---|:-:|\n| 1 | 2 \\| 3 |\n\ny\n| C |\n");
        assert_eq!(t.len(), 2);
        assert_eq!(t[0][1], vec!["1", "2 | 3"]);
        assert!(
            format_is_date("yyyy-mm-dd") && !format_is_date("0.00") && !format_is_date("\"day\"0")
        );
    }

    #[test]
    fn worksheet_cells() {
        let xml = r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="inlineStr"><is><t>Inline</t></is></c></row><row r="3"><c r="A3" s="1"><v>46095</v></c><c r="B3"><f>HYPERLINK("https://x.example")</f><v>x</v></c></row></sheetData></worksheet>"#;
        let rows = sheet_rows(xml, &["Company".into()], &[false, true], false);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0][0].text, "Company");
        assert_eq!(rows[0][1].text, "");
        assert_eq!(rows[0][2].text, "Inline");
        assert!(rows[1].is_empty());
        assert_eq!(rows[2][0].text, "2026-03-14");
        assert!(rows[2][1].formula && rows[2][1].text.starts_with("=HYPERLINK"));
    }
}
