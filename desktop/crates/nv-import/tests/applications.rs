//! Trackers (round 5 §3 A): six awkward files and more, column guesses with confidence, a
//! caller's map, day forms (ambiguous ones reported, not guessed), status words, formulas never
//! run. Golden output per fixture in `expected/trackers/`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use nv_core::{ColumnMap, EffectiveRules, Outcome};
use nv_import::{ImportError, Limits, applications};
use support::*;

const LABELS: &[&str] = &[
    "location",
    "compensation",
    "status",
    "date",
    "as",
    "written",
    "link",
];

fn read_file(name: &str, columns: Option<&ColumnMap>) -> nv_core::ImportBatch {
    let bytes = std::fs::read(fixtures().join("trackers").join(name)).unwrap();
    applications::read(
        &bytes,
        name,
        columns,
        &EffectiveRules::default(),
        &Limits::default(),
    )
    .unwrap()
}

fn source_of(name: &str) -> String {
    nv_import::text::decode(&std::fs::read(fixtures().join("trackers").join(name)).unwrap())
}

#[test]
fn odd_headers_semicolons_and_pay() {
    let b = read_file("odd-headers.csv", None);
    let c = b.columns.as_ref().unwrap();
    assert_eq!(c.map.company.as_deref(), Some("Employer Name"));
    assert_eq!(c.map.role.as_deref(), Some("Position Applied For"));
    assert_eq!(c.map.date.as_deref(), Some("When"));
    assert_eq!(c.map.status.as_deref(), Some("Where things stand"));
    assert_eq!(c.map.link.as_deref(), Some("Posting URL"));
    assert_eq!(c.map.compensation.as_deref(), Some("Pay range"));
    assert_eq!(c.map.notes.as_deref(), Some("Comments"));
    assert_eq!(c.map.location.as_deref(), Some("Office"));
    assert!(c.confidence.company >= 70 && c.confidence.status > 0);
    let a = &b.applications;
    assert_eq!(a.len(), 4);
    assert_eq!(a[0].outcome, Some(Outcome::Rejected));
    assert_eq!(a[1].outcome, Some(Outcome::Interviewing));
    assert_eq!(a[2].outcome, Some(Outcome::NoReply));
    assert_eq!(a[3].outcome, Some(Outcome::Offer));
    // `14/01/2026` tells the column's order: day first.
    assert_eq!(a[3].date.as_deref(), Some("2026-01-14"));
    assert_eq!(a[1].date.as_deref(), Some("2026-03-18"));
    assert_eq!(a[3].link, "www.larkspur.example/jobs/7");
    assert!(
        a[0].notes.contains("Compensation: $140k–$160k") && a[0].notes.contains("Location: Remote")
    );
    assert_eq!(b.reader.score, 100);
    assert_words(&b, &source_of("odd-headers.csv"), LABELS, "odd-headers");
    golden("trackers/odd-headers", &b);
}

#[test]
fn a_merged_date_and_status_column() {
    let b = read_file("merged-date-status.csv", None);
    let c = b.columns.as_ref().unwrap();
    assert_eq!(c.map.date.as_deref(), Some("Applied / Status"));
    assert_eq!(c.map.status.as_deref(), Some("Applied / Status"));
    let a = &b.applications;
    assert_eq!(a[0].date.as_deref(), Some("2026-03-14"));
    assert_eq!(a[0].status, "Rejected");
    assert_eq!(a[0].outcome, Some(Outcome::Rejected));
    assert_eq!(a[1].outcome, Some(Outcome::Interviewing));
    assert_eq!(a[1].status, "Interviewing");
    assert_eq!(a[2].date.as_deref(), Some("2026-03-03"));
    assert_eq!(a[2].outcome, Some(Outcome::NoReply));
    assert_eq!(a[3].outcome, Some(Outcome::Withdrawn));
    assert_words(&b, &source_of("merged-date-status.csv"), LABELS, "merged");
    golden("trackers/merged-date-status", &b);
}

#[test]
fn formulas_are_text_never_run() {
    let b = read_file("formula-cell.csv", None);
    let a = &b.applications;
    assert_eq!(a[0].link, "", "a formula is not a link");
    assert!(a[0].notes.contains("Link as written: =HYPERLINK("));
    assert!(a[0].notes.contains("+1 555 010 0000 is the recruiter"));
    assert_eq!(a[1].status, "", "a lone dash is no status");
    assert!(
        a[1].notes.contains("Link as written: =1+1"),
        "{}",
        a[1].notes
    );
    assert!(a[1].notes.contains("@mention the hiring manager"));
    assert!(a[2].notes.starts_with("-2 rounds left"));
    let formulas: Vec<_> = b
        .not_imported
        .iter()
        .filter(|s| s.what.contains("a formula"))
        .collect();
    assert_eq!(formulas.len(), 2);
    assert!(formulas.iter().all(|s| s.why.contains("never run")));
    golden("trackers/formula-cell", &b);
}

#[test]
fn ambiguous_days_are_reported_not_guessed() {
    let b = read_file("ambiguous-days.csv", None);
    let a = &b.applications;
    assert_eq!(a[0].date, None);
    assert!(a[0].notes.contains("Date as written: 03/04/2026"));
    assert_eq!(
        a[2].date.as_deref(),
        Some("2026-07-07"),
        "the same day either way"
    );
    let r = b
        .not_imported
        .iter()
        .find(|s| s.why.contains("cannot be told apart"))
        .unwrap();
    assert!(r.what.contains("2 rows"), "{}", r.what);
    golden("trackers/ambiguous-days", &b);
    // The caller settles it: day first.
    let mut map = b.columns.unwrap().map;
    map.day_first = Some(true);
    let b = read_file("ambiguous-days.csv", Some(&map));
    assert_eq!(b.applications[0].date.as_deref(), Some("2026-04-03"));
    assert_eq!(b.applications[1].date.as_deref(), Some("2026-06-05"));
    assert!(
        !b.not_imported
            .iter()
            .any(|s| s.why.contains("cannot be told apart"))
    );
    assert_eq!(b.columns.unwrap().confidence.company, 100);
}

#[test]
fn a_title_row_blank_rows_and_unmapped_statuses() {
    let b = read_file("title-row.csv", None);
    let a = &b.applications;
    assert_eq!(a.len(), 3);
    assert_eq!(a[0].date.as_deref(), Some("2026-01-12"));
    assert_eq!(a[0].outcome, Some(Outcome::Interviewing));
    assert_eq!(a[1].date.as_deref(), Some("2026-02-12"));
    // `Declined` is no rule's word: kept as written and in the notes.
    assert_eq!(a[1].outcome, None);
    assert_eq!(a[1].status, "Declined");
    assert!(a[1].notes.contains("Status: Declined"));
    // A month without a day: no date, the cell kept.
    assert_eq!(a[2].date, None);
    assert!(a[2].notes.contains("Date as written: Feb 2026"));
    golden("trackers/title-row", &b);
}

#[test]
fn a_windows_1252_file() {
    let b = read_file("cp1252.csv", None);
    assert_eq!(b.applications[0].company, "Café Lumière");
    assert_eq!(b.applications[1].company, "Señor Frío Ltd");
    assert!(b.applications[0].notes.contains("harbour – weekends"));
    assert_eq!(b.applications[1].notes, "“Not this time”");
    golden("trackers/cp1252", &b);
}

#[test]
fn an_empty_file() {
    let b = read_file("empty.csv", None);
    assert!(b.applications.is_empty());
    assert_eq!(b.reader.score, 0);
    assert!(b.not_imported.iter().any(|s| s.why.contains("no rows")));
}

#[test]
fn an_xlsx_with_two_sheets() {
    let book = xlsx(&[
        XlsxSheet {
            name: "Read me".into(),
            rows: vec![vec!["This workbook tracks my applications.".into()]],
            shared: true,
        },
        XlsxSheet {
            name: "2026".into(),
            rows: vec![
                vec![
                    "Company".into(),
                    "Role".into(),
                    "Applied".into(),
                    "Status".into(),
                    "Link".into(),
                ],
                vec![
                    "Quayside Bank".into(),
                    "Product Designer".into(),
                    "#d46095".into(),
                    "Interview".into(),
                    "=HYPERLINK(\"https://jobs.example/q/1\")".into(),
                ],
                vec![
                    "Tern Health".into(),
                    "Senior Product Designer".into(),
                    "2026-03-20".into(),
                    "Rejected".into(),
                    "https://jobs.example/t/2".into(),
                ],
            ],
            shared: true,
        },
        XlsxSheet {
            name: "2025".into(),
            rows: vec![
                vec![
                    "Company".into(),
                    "Role".into(),
                    "Applied".into(),
                    "Status".into(),
                    "Link".into(),
                ],
                vec![
                    "Rook & Raven Studio".into(),
                    "Designer".into(),
                    "#d45700".into(),
                    "Offer".into(),
                    String::new(),
                ],
            ],
            shared: false,
        },
    ]);
    let b = applications::read(
        &book,
        "tracker.xlsx",
        None,
        &EffectiveRules::default(),
        &Limits::default(),
    )
    .unwrap();
    let a = &b.applications;
    assert_eq!(a.len(), 3, "both tracker sheets: {a:#?}");
    assert_eq!(a[0].date.as_deref(), Some("2026-03-14"), "a day cell");
    assert_eq!(a[0].link, "");
    assert!(a[0].notes.contains("Link as written: =HYPERLINK("));
    assert_eq!(a[2].company, "Rook & Raven Studio");
    assert_eq!(a[2].date.as_deref(), Some("2025-02-12"));
    assert!(
        b.not_imported
            .iter()
            .any(|s| s.what == "the sheet \"Read me\"")
    );
    assert!(b.not_imported.iter().any(|s| s.why.contains("never run")));
    golden("trackers/two-sheets-xlsx", &b);
}

#[test]
fn a_callers_map_replaces_the_guess() {
    let map = ColumnMap {
        company: Some("Position Applied For".into()),
        role: Some("Employer Name".into()),
        notes: Some("Nope".into()),
        ..ColumnMap::default()
    };
    let b = read_file("odd-headers.csv", Some(&map));
    assert_eq!(b.applications[0].company, "Platform Engineer");
    assert_eq!(b.applications[0].role, "Brindle Labs");
    assert_eq!(
        b.applications[0].date, None,
        "no date column in the caller's map"
    );
    assert!(b.not_imported.iter().any(|s| s.what.contains("Nope")));
    assert_eq!(
        applications::guess_columns(&["Employer".into(), "Title".into()])
            .company
            .as_deref(),
        Some("Employer")
    );
}

#[test]
fn not_a_tracker() {
    let l = Limits::default();
    let r = EffectiveRules::default();
    assert!(matches!(
        applications::read(&[0u8, 159, 146, 150, 0, 1, 2, 3], "t.csv", None, &r, &l),
        Err(ImportError::Unreadable(_))
    ));
    assert!(matches!(
        applications::read(b"not a zip", "t.xlsx", None, &r, &l),
        Err(ImportError::Unreadable(_))
    ));
    assert!(matches!(
        applications::read(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1", "t.xls", None, &r, &l),
        Err(ImportError::Unsupported(_))
    ));
    assert!(matches!(
        applications::read(b"PK\x03\x04 broken", "t.xlsx", None, &r, &l),
        Err(ImportError::Unreadable(_))
    ));
}
