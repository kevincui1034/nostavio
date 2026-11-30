//! A tracker of past applications, CSV or XLSX (`nostavio-import-simplify.md` §2.5; round 5
//! §3 A).
//!
//! The columns are guessed (company, role, date, status, link, location, notes, compensation)
//! from the header words ([`HEADER_WORDS`]) and the cells' shapes, and reported in
//! `ImportBatch::columns` with a confidence each; the caller may pass a corrected
//! [`ColumnMap`], which replaces the guess whole. Rows become `FoundApplication`s: the status
//! as written, an outcome when [`STATUS_WORDS`] maps it (anything else is kept as text in the
//! notes), the day as `YYYY-MM-DD` when it can be read (a `03/04/2026` whose order the file does
//! not tell is reported, not guessed; `ColumnMap::day_first` settles it), the place and the pay
//! in the notes. Formulas are never evaluated: a cell that starts with `=`, `+`, `-` or `@` is
//! text, and an XLSX formula cell is its formula's text (reported in `not_imported`).
//!
//! Owner: round 5, area A.

use nv_core::{
    ColumnConfidence, ColumnGuess, ColumnMap, EffectiveRules, FoundApplication, ImportBatch,
    ImportSource, Outcome, ReaderReport, Skipped,
};
use regex::Regex;
use std::sync::LazyLock;

use crate::dates::{DayRead, order_evidence, read_day};
use crate::table::{Cell, Sheet, csv_sheet, xlsx_sheets};
use crate::text::{decode, looks_like_text, squash, words};
use crate::{ImportError, Limits};

/// A column the reader knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Company,
    Role,
    Date,
    Status,
    Link,
    Location,
    Notes,
    Compensation,
}

impl Field {
    pub const ALL: [Field; 8] = [
        Field::Company,
        Field::Role,
        Field::Date,
        Field::Status,
        Field::Link,
        Field::Location,
        Field::Notes,
        Field::Compensation,
    ];
}

/// Header words for each column (compared as whole words, lower case), most telling first.
#[rustfmt::skip]
pub const HEADER_WORDS: &[(Field, &[&str])] = &[
    (Field::Company, &["company", "company name", "employer", "employer name", "organization",
        "organisation", "org", "firm", "business", "client", "school", "district", "hospital",
        "facility", "agency", "where applied", "who"]),
    (Field::Role, &["role", "position", "title", "job title", "position title", "job", "opening",
        "post", "vacancy", "job role", "role title", "position applied for"]),
    (Field::Date, &["date applied", "applied on", "application date", "applied date", "date",
        "applied", "submitted", "date submitted", "when", "day", "sent"]),
    (Field::Status, &["status", "stage", "outcome", "result", "state", "response", "progress",
        "current status", "application status"]),
    (Field::Link, &["link", "url", "posting", "job link", "posting link", "job url", "listing",
        "website", "href", "job posting", "posting url"]),
    (Field::Location, &["location", "city", "place", "where", "office", "region", "remote",
        "work location"]),
    (Field::Notes, &["notes", "note", "comments", "comment", "details", "remarks", "next steps",
        "contact", "recruiter", "follow up", "follow-up"]),
    (Field::Compensation, &["salary", "compensation", "pay", "comp", "rate", "wage",
        "pay range", "salary range", "base", "expected salary", "salary expectation"]),
];

/// Status words and the outcome each means, checked in this order (an end state wins over a
/// step on the way: `Phone screen, then rejected` is rejected).
#[rustfmt::skip]
pub const STATUS_WORDS: &[(Outcome, &[&str])] = &[
    (Outcome::Withdrawn, &["withdrawn", "withdrew", "pulled out", "pulled application",
        "i declined", "declined offer", "offer declined", "not interested", "cancelled",
        "canceled"]),
    (Outcome::Rejected, &["rejected", "rejection", "not selected", "not moving forward",
        "unsuccessful", "turned down", "position filled", "role filled", "denied",
        "no longer considered", "closed", "regret", "not a fit", "no offer", "declined by company"]),
    (Outcome::NoReply, &["no reply", "no response", "ghosted", "never heard back", "never heard",
        "no answer", "radio silence", "silence", "no news", "nothing heard"]),
    (Outcome::Offer, &["offer", "offered", "offer received", "accepted", "hired", "signed"]),
    (Outcome::Interviewing, &["interview", "interviewing", "interviews", "interviewed",
        "phone screen", "screen", "screening", "onsite", "on site", "final round", "technical",
        "take home", "assessment", "recruiter call", "hr call", "call scheduled", "second round",
        "first round", "panel", "in process", "in progress"]),
    (Outcome::Waiting, &["applied", "submitted", "sent", "application sent", "in review",
        "under review", "pending", "waiting", "awaiting", "received", "open", "active"]),
];

fn phrase_in(hay: &[String], phrase: &str) -> bool {
    let p = words(phrase);
    if p.is_empty() || p.len() > hay.len() {
        return false;
    }
    hay.windows(p.len()).any(|w| w == p.as_slice())
}

/// The outcome a status means, when a rule maps it.
pub fn outcome_of(status: &str) -> Option<Outcome> {
    let w = words(status);
    if w.is_empty() {
        return None;
    }
    STATUS_WORDS
        .iter()
        .find(|(_, phrases)| phrases.iter().any(|p| phrase_in(&w, p)))
        .map(|(o, _)| *o)
}

/// How well a header names `field`: 95 for an exact phrase, 75 when it holds one, else 0.
fn header_score(header: &str, field: Field) -> u8 {
    let w = words(header);
    if w.is_empty() {
        return 0;
    }
    let Some((_, phrases)) = HEADER_WORDS.iter().find(|(f, _)| *f == field) else {
        return 0;
    };
    let mut best = 0u8;
    for (i, p) in phrases.iter().enumerate() {
        let pw = words(p);
        let rank = u8::try_from(i.min(10)).unwrap_or(10);
        if pw == w {
            best = best.max(98 - rank);
        } else if phrase_in(&w, p) {
            best = best.max(75 - rank.min(10) + u8::try_from(pw.len().min(5)).unwrap_or(0) * 2);
        }
    }
    best
}

static URLISH: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:https?://|www\.)\S+$|^[a-z0-9\-]+(?:\.[a-z0-9\-]+)+/\S*$").ok()
});
static MONEY: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:usd|eur|gbp|cad|aud)?\s*[$€£]?\s?\d[\d,.]*\s?k?(?:\s?(?:-|–|to)\s?[$€£]?\s?\d[\d,.]*\s?k?)?\s*(?:usd|eur|gbp|cad|aud)?\s*(?:/\s?(?:yr|year|hr|hour|h)|per (?:year|hour)|a year|an hour)?$").ok()
});
static DAY_INSIDE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b\d{1,4}[/.\-]\d{1,2}[/.\-]\d{1,4}\b|\b[a-z]{3,9}\.? \d{1,2}(?:st|nd|rd|th)?,? \d{4}\b|\b\d{1,2} [a-z]{3,9}\.? \d{4}\b").ok()
});

fn is_link(s: &str) -> bool {
    URLISH.as_ref().is_some_and(|r| r.is_match(s.trim()))
}

fn is_money(s: &str) -> bool {
    let t = s.trim();
    t.chars().any(|c| c.is_ascii_digit())
        && (t.contains(['$', '€', '£']) || t.to_lowercase().contains('k') || t.contains(','))
        && MONEY.as_ref().is_some_and(|r| r.is_match(t))
}

/// The day inside a longer cell (`Applied 3/14/2026 - rejected`): where it is.
fn day_inside(s: &str) -> Option<(usize, usize)> {
    let re = DAY_INSIDE.as_ref()?;
    re.find_iter(s)
        .find(|m| !matches!(read_day(m.as_str(), None), DayRead::No))
        .map(|m| (m.start(), m.end()))
}

fn is_dayish(s: &str) -> bool {
    !matches!(read_day(s, None), DayRead::No)
}

/// A cell that counts as empty (`-`, `n/a`).
fn blank(s: &str) -> bool {
    let t = s.trim();
    t.is_empty()
        || matches!(
            t.to_lowercase().as_str(),
            "-" | "–" | "—" | "n/a" | "na" | "none" | "null" | "?"
        )
}

/// The reader's guess of which header is which. Pure.
pub fn guess_columns(headers: &[String]) -> ColumnMap {
    guess(headers, &[]).map
}

/// The guess from the headers and the first rows' cells.
fn guess(headers: &[String], rows: &[Vec<Cell>]) -> ColumnGuess {
    let sample: Vec<&Vec<Cell>> = rows.iter().take(60).collect();
    let cells = |c: usize| -> Vec<&str> {
        sample
            .iter()
            .filter_map(|r| r.get(c))
            .map(|x| x.text.as_str())
            .filter(|t| !blank(t))
            .collect()
    };
    let frac = |c: usize, f: &dyn Fn(&str) -> bool| -> f64 {
        let cs = cells(c);
        if cs.is_empty() {
            return 0.0;
        }
        cs.iter().filter(|t| f(t)).count() as f64 / cs.len() as f64
    };
    let mut cands: Vec<(u8, Field, usize)> = Vec::new();
    let mut merged: Vec<usize> = Vec::new();
    for (c, header) in headers.iter().enumerate() {
        for f in Field::ALL {
            let mut s = header_score(header, f);
            let shape = match f {
                Field::Link => frac(c, &is_link),
                Field::Date => frac(c, &|t| is_dayish(t) || day_inside(t).is_some()),
                Field::Status => frac(c, &|t| {
                    outcome_of(t).is_some() && t.split_whitespace().count() <= 6
                }),
                Field::Compensation => frac(c, &is_money),
                Field::Location => frac(c, &crate::resume::looks_like_place),
                _ => 0.0,
            };
            if shape > 0.0 {
                let by_shape = (40.0 + 45.0 * shape).round() as u8;
                if s > 0 && shape >= 0.5 {
                    s = s.saturating_add(4).min(99);
                } else if s == 0 && shape >= 0.6 {
                    s = by_shape;
                }
            }
            if s > 0 {
                cands.push((s, f, c));
            }
        }
        // A column holding a day and a status in each cell is both.
        let both = frac(c, &|t| day_inside(t).is_some() && outcome_of(t).is_some());
        if both >= 0.5 {
            merged.push(c);
        }
    }
    cands.sort_by(|a, b| b.0.cmp(&a.0).then(a.2.cmp(&b.2)));
    let mut map = ColumnMap::default();
    let mut conf = ColumnConfidence::default();
    let mut used: Vec<usize> = Vec::new();
    for (s, f, c) in cands {
        let taken = field_get(&map, f).is_some();
        let col_used = used.contains(&c);
        let shared_ok = merged.contains(&c)
            && matches!(f, Field::Date | Field::Status)
            && (field_get(&map, Field::Date) == Some(&headers[c])
                || field_get(&map, Field::Status) == Some(&headers[c]));
        if taken || (col_used && !shared_ok) || headers[c].trim().is_empty() {
            continue;
        }
        field_set(&mut map, &mut conf, f, headers[c].clone(), s);
        used.push(c);
    }
    // A merged day-and-status column fills whichever of the two is still free.
    for c in merged {
        for f in [Field::Date, Field::Status] {
            if field_get(&map, f).is_none() {
                field_set(&mut map, &mut conf, f, headers[c].clone(), 70);
            }
        }
    }
    ColumnGuess {
        headers: headers.to_vec(),
        map,
        confidence: conf,
    }
}

fn field_get(m: &ColumnMap, f: Field) -> Option<&String> {
    match f {
        Field::Company => m.company.as_ref(),
        Field::Role => m.role.as_ref(),
        Field::Date => m.date.as_ref(),
        Field::Status => m.status.as_ref(),
        Field::Link => m.link.as_ref(),
        Field::Location => m.location.as_ref(),
        Field::Notes => m.notes.as_ref(),
        Field::Compensation => m.compensation.as_ref(),
    }
}

fn field_set(m: &mut ColumnMap, c: &mut ColumnConfidence, f: Field, h: String, s: u8) {
    match f {
        Field::Company => (m.company, c.company) = (Some(h), s),
        Field::Role => (m.role, c.role) = (Some(h), s),
        Field::Date => (m.date, c.date) = (Some(h), s),
        Field::Status => (m.status, c.status) = (Some(h), s),
        Field::Link => (m.link, c.link) = (Some(h), s),
        Field::Location => (m.location, c.location) = (Some(h), s),
        Field::Notes => (m.notes, c.notes) = (Some(h), s),
        Field::Compensation => (m.compensation, c.compensation) = (Some(h), s),
    }
}

/// The header row: of the first ten non-empty rows, the one with the most header words
/// (ties: the first), else the first with two cells or more.
fn header_row(rows: &[Vec<Cell>]) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    let mut first_wide: Option<usize> = None;
    for (i, r) in rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.iter().any(|c| !blank(&c.text)))
        .take(10)
    {
        let filled = r.iter().filter(|c| !blank(&c.text)).count();
        if filled >= 2 && first_wide.is_none() {
            first_wide = Some(i);
        }
        let hits = r
            .iter()
            .filter(|c| Field::ALL.iter().any(|f| header_score(&c.text, *f) >= 70))
            .count();
        if hits >= 2 && best.is_none_or(|(_, h)| hits > h) {
            best = Some((i, hits));
        }
    }
    best.map(|(i, _)| i).or(first_wide)
}

fn col_of(headers: &[String], h: Option<&String>) -> Option<usize> {
    let h = h?;
    headers.iter().position(|x| x == h)
}

/// What one sheet's rows gave.
#[derive(Debug, Default)]
pub(crate) struct RowsRead {
    pub apps: Vec<FoundApplication>,
    pub guess: ColumnGuess,
    pub skipped: Vec<Skipped>,
    pub rows: usize,
    pub good: usize,
}

/// Read a table of rows (the header row found within it) into applications. `columns`: the
/// caller's map (`None`: guess). `label`: how rows are named in `not_imported` (`sheet 2026,`).
pub(crate) fn read_rows(rows: &[Vec<Cell>], columns: Option<&ColumnMap>, label: &str) -> RowsRead {
    let mut out = RowsRead::default();
    let Some(h) = header_row(rows) else {
        return out;
    };
    let headers: Vec<String> = rows[h].iter().map(|c| squash(&c.text)).collect();
    let body = &rows[h + 1..];
    let guessed = guess(&headers, body);
    let (map, conf) = match columns {
        Some(m) => {
            let mut c = ColumnConfidence::default();
            for f in Field::ALL {
                if let Some(hd) = field_get(m, f) {
                    if headers.contains(hd) {
                        let mut tmp = ColumnMap::default();
                        field_set(&mut tmp, &mut c, f, hd.clone(), 100);
                    } else {
                        out.skipped.push(Skipped {
                            what: format!("the column {hd:?}"),
                            why: "it is not in the file".into(),
                        });
                    }
                }
            }
            (m.clone(), c)
        }
        None => (guessed.map.clone(), guessed.confidence.clone()),
    };
    out.guess = ColumnGuess {
        headers: headers.clone(),
        map: map.clone(),
        confidence: conf,
    };
    let col = |f: Field| col_of(&headers, field_get(&map, f));
    let (cc, cr, cd, cs, cl, cloc, cn, cm) = (
        col(Field::Company),
        col(Field::Role),
        col(Field::Date),
        col(Field::Status),
        col(Field::Link),
        col(Field::Location),
        col(Field::Notes),
        col(Field::Compensation),
    );
    let merged = cd.is_some() && cd == cs;
    // The order of `a/b/yyyy` days: the caller's, else what the column's own cells show.
    let day_first = map.day_first.or_else(|| {
        let c = cd?;
        let ev: Vec<bool> = body
            .iter()
            .filter_map(|r| r.get(c))
            .filter_map(|x| {
                let t = &x.text;
                let inner = day_inside(t).map_or(t.as_str(), |(s, e)| &t[s..e]);
                order_evidence(inner)
            })
            .collect();
        match (ev.contains(&true), ev.contains(&false)) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    });
    let mut ambiguous = 0usize;
    let mut ambiguous_example = String::new();
    let get = |r: &Vec<Cell>, c: Option<usize>| -> String {
        c.and_then(|c| r.get(c))
            .map(|x| x.text.trim().to_string())
            .filter(|t| !blank(t))
            .unwrap_or_default()
    };
    for (ri, r) in body.iter().enumerate() {
        let row_no = h + ri + 2;
        if r.iter().all(|c| blank(&c.text)) {
            continue;
        }
        // A header row repeated (two tables pasted together).
        if r.iter().map(|c| squash(&c.text)).collect::<Vec<_>>() == headers {
            continue;
        }
        for (ci, c) in r.iter().enumerate() {
            if c.formula {
                out.skipped.push(Skipped {
                    what: format!(
                        "{label}row {row_no}, column {:?}: a formula",
                        headers.get(ci).map_or("", |s| s.as_str())
                    ),
                    why: "kept as text; formulas are never run".into(),
                });
            }
        }
        let company = get(r, cc);
        let role = get(r, cr);
        if company.is_empty() && role.is_empty() {
            out.skipped.push(Skipped {
                what: format!("{label}row {row_no}"),
                why: "no company and no role".into(),
            });
            continue;
        }
        out.rows += 1;
        let mut notes: Vec<String> = Vec::new();
        let note = get(r, cn);
        if !note.is_empty() {
            notes.push(note);
        }
        // The day, and the status (from the same cell when they share one).
        let date_cell = get(r, cd);
        let mut status = get(r, cs);
        let mut date: Option<String> = None;
        if !date_cell.is_empty() {
            let (day_text, rest) = match day_inside(&date_cell) {
                Some((s, e)) if merged || read_day(&date_cell, day_first) == DayRead::No => (
                    date_cell[s..e].to_string(),
                    format!("{} {}", &date_cell[..s], &date_cell[e..]),
                ),
                _ => (date_cell.clone(), String::new()),
            };
            if merged {
                status = squash(rest.trim_matches(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '-' | '–' | '—' | ',' | ';' | '(' | ')' | '/' | ':' | '|')
                }));
            }
            match read_day(&day_text, day_first) {
                DayRead::Day(d) => date = Some(d),
                DayRead::Ambiguous(..) => {
                    ambiguous += 1;
                    if ambiguous_example.is_empty() {
                        ambiguous_example = day_text.clone();
                    }
                    notes.push(format!("Date as written: {day_text}"));
                }
                DayRead::MonthOnly | DayRead::No => {
                    notes.push(format!("Date as written: {day_text}"));
                }
            }
        }
        let outcome = outcome_of(&status);
        if outcome.is_none() && !status.is_empty() {
            notes.push(format!("Status: {status}"));
        }
        let mut link = get(r, cl);
        if !link.is_empty() && !is_link(&link) {
            notes.push(format!("Link as written: {link}"));
            link.clear();
        }
        let place = get(r, cloc);
        if !place.is_empty() {
            notes.push(format!("Location: {place}"));
        }
        let pay = get(r, cm);
        if !pay.is_empty() {
            notes.push(format!("Compensation: {pay}"));
        }
        if !company.is_empty() && (!role.is_empty() || date.is_some()) {
            out.good += 1;
        }
        out.apps.push(FoundApplication {
            company,
            role,
            date,
            status,
            outcome,
            link,
            notes: notes.join("; "),
        });
    }
    if ambiguous > 0 {
        let column = field_get(&map, Field::Date).cloned().unwrap_or_default();
        out.skipped.push(Skipped {
            what: format!(
                "{label}the days in the column {column:?} ({ambiguous} row{})",
                if ambiguous == 1 { "" } else { "s" }
            ),
            why: format!(
                "the day and the month cannot be told apart ({ambiguous_example}); say which comes first and read again"
            ),
        });
    }
    out
}

/// Read a tracker file (CSV or XLSX bytes, told apart by content and `file_name`). `columns`:
/// the user's corrected map (`None`: guess).
pub fn read(
    bytes: &[u8],
    file_name: &str,
    columns: Option<&ColumnMap>,
    _rules: &EffectiveRules,
    limits: &Limits,
) -> Result<ImportBatch, ImportError> {
    if bytes.len() as u64 > limits.max_file_bytes {
        return Err(ImportError::TooLarge("the file is over the size limit"));
    }
    let ext = file_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    let sheets: Vec<Sheet> = if bytes.starts_with(b"PK\x03\x04") {
        xlsx_sheets(bytes, limits)?
    } else if bytes.starts_with(b"\xD0\xCF\x11\xE0") {
        return Err(ImportError::Unsupported(
            "an old .xls workbook; save it as .xlsx or .csv".into(),
        ));
    } else if ext == "xlsx" || ext == "xlsm" {
        return Err(ImportError::Unreadable("the workbook is damaged".into()));
    } else {
        let text = decode(bytes);
        if !looks_like_text(&text) {
            return Err(ImportError::Unreadable(
                "it is not a spreadsheet or a text file".into(),
            ));
        }
        vec![csv_sheet(&text)]
    };
    Ok(batch_of_sheets(&sheets, file_name, columns))
}

/// Every sheet read with one map: the best sheet's header row decides; other sheets with the
/// same header row are read too; the rest are listed in `not_imported`.
pub(crate) fn batch_of_sheets(
    sheets: &[Sheet],
    file_name: &str,
    columns: Option<&ColumnMap>,
) -> ImportBatch {
    let mut batch = ImportBatch {
        source: ImportSource::Applications {
            file: file_name.to_string(),
        },
        reader: ReaderReport {
            reader: "applications".into(),
            ..ReaderReport::default()
        },
        ..ImportBatch::default()
    };
    let headers_of = |s: &Sheet| -> Option<Vec<String>> {
        let h = header_row(&s.rows)?;
        Some(s.rows[h].iter().map(|c| squash(&c.text)).collect())
    };
    // The best sheet: the most columns guessed with a company among them.
    let best = sheets
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let h = headers_of(s)?;
            let g = guess(&h, &[]);
            let n = Field::ALL
                .iter()
                .filter(|f| field_get(&g.map, **f).is_some())
                .count();
            let has_company = g.map.company.is_some() || columns.is_some();
            Some((i, n + if has_company { 10 } else { 0 }, h))
        })
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)));
    let Some((best_i, _, best_headers)) = best else {
        batch.not_imported.push(Skipped {
            what: file_name.to_string(),
            why: "the file has no rows".into(),
        });
        return batch;
    };
    let many = sheets.len() > 1;
    let mut rows = 0usize;
    let mut good = 0usize;
    for (i, s) in sheets.iter().enumerate() {
        let same = i == best_i || headers_of(s).as_ref() == Some(&best_headers);
        let label = if many {
            format!("sheet {:?}, ", s.name)
        } else {
            String::new()
        };
        if !same {
            batch.not_imported.push(Skipped {
                what: format!("the sheet {:?}", s.name),
                why: "its columns are not the tracker's".into(),
            });
            continue;
        }
        let r = read_rows(&s.rows, columns, &label);
        if i == best_i {
            batch.columns = Some(r.guess.clone());
        }
        rows += r.rows;
        good += r.good;
        batch.applications.extend(r.apps);
        batch.not_imported.extend(r.skipped);
    }
    if rows == 0 {
        batch.not_imported.push(Skipped {
            what: file_name.to_string(),
            why: "no application rows were found".into(),
        });
    }
    let company_conf = batch.columns.as_ref().map_or(0, |c| c.confidence.company);
    // Rows whose day could not be read count against it a little.
    let undated = batch
        .applications
        .iter()
        .filter(|a| a.date.is_none())
        .count();
    let mut score: i32 = match (
        (100 * good).checked_div(rows),
        (20 * undated).checked_div(rows),
    ) {
        (Some(g), Some(u)) => g as i32 - u as i32,
        _ => 0,
    };
    if company_conf < 60 && rows > 0 {
        score -= 20;
    }
    batch.reader.score = score.clamp(0, 100) as u8;
    batch
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn header_words() {
        let m = guess_columns(&hs(&[
            "Company",
            "Job Title",
            "Date Applied",
            "Status",
            "URL",
            "Salary",
            "Notes",
            "City",
        ]));
        assert_eq!(m.company.as_deref(), Some("Company"));
        assert_eq!(m.role.as_deref(), Some("Job Title"));
        assert_eq!(m.date.as_deref(), Some("Date Applied"));
        assert_eq!(m.status.as_deref(), Some("Status"));
        assert_eq!(m.link.as_deref(), Some("URL"));
        assert_eq!(m.compensation.as_deref(), Some("Salary"));
        assert_eq!(m.notes.as_deref(), Some("Notes"));
        assert_eq!(m.location.as_deref(), Some("City"));
    }

    #[test]
    fn statuses() {
        assert_eq!(outcome_of("Phone screen 3/12"), Some(Outcome::Interviewing));
        assert_eq!(outcome_of("Rejected after screen"), Some(Outcome::Rejected));
        assert_eq!(outcome_of("Ghosted"), Some(Outcome::NoReply));
        assert_eq!(outcome_of("Offer declined"), Some(Outcome::Withdrawn));
        assert_eq!(outcome_of("Applied"), Some(Outcome::Waiting));
        assert_eq!(outcome_of("Referred by Sam"), None);
        assert_eq!(outcome_of("Screenshot saved"), None);
    }

    #[test]
    fn shapes() {
        assert!(
            is_link("https://jobs.example/123")
                && is_link("www.x.example")
                && !is_link("=HYPERLINK(\"x\")")
        );
        assert!(is_money("$90k") && is_money("85,000 - 95,000 USD") && !is_money("2026"));
        assert_eq!(day_inside("Applied 3/14/2026 - Rejected"), Some((8, 17)));
    }
}
