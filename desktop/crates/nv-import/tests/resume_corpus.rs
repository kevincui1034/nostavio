//! The résumé corpus (round 5 §3 A, §4): every fictional résumé reads with zero AI, every
//! bullet under the right entry, a self-score of 80 or more, nothing invented; the two
//! unreadable ones score under 50. Golden output per fixture in `fixtures/import/expected/`
//! (`NV_IMPORT_WRITE=1` rewrites them; review the diff line by line).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use nv_core::{BulletOrigin, EffectiveRules, EntryKind, ImportBatch};
use nv_import::{ImportError, Limits, resume};
use support::*;

/// The corpus: twelve layouts and more (four not software: nursing, HR, sales, teaching).
const CORPUS: &[&str] = &[
    "01-backend-classic",
    "02-nurse-dates-right",
    "03-hr-title-first",
    "04-sales-dates-left",
    "05-teacher-dates-own-line",
    "06-two-column-sidebar-first",
    "07-two-column-dates-column",
    "08-no-skills-section",
    "09-pipes-one-line",
    "10-glyphless-plain",
    "11-new-grad-education-first",
    "12-wrapped-numeric-promotion",
    "13-tab-separated-ops",
];

/// The rules as the host passes them: the built-in tables whole.
fn rules() -> EffectiveRules {
    EffectiveRules {
        resume_headings: resume::builtin_headings(),
        date_formats: resume::builtin_date_formats(),
        ..EffectiveRules::default()
    }
}

fn read(name: &str) -> (String, ImportBatch) {
    let text = read_fixture(&format!("resumes/{name}.txt"));
    let b = resume::read_text(&text, &format!("{name}.txt"), &rules()).unwrap();
    (text, b)
}

#[test]
fn every_corpus_resume_reads_with_its_bullets_in_place() {
    let mut table = String::new();
    for name in CORPUS {
        let (text, b) = read(name);
        table.push_str(&format!("{name}: {}\n", b.reader.score));
        assert!(
            b.reader.score >= 80,
            "{name}: score {} (unplaced {:?})",
            b.reader.score,
            b.reader.unplaced
        );
        assert_substrings(&b, &text, name);
        assert!(
            b.identity.iter().any(|f| f.field == "name"),
            "{name}: no name"
        );
        assert!(!b.entries.is_empty(), "{name}: no entries");
        for e in &b.entries {
            assert!(!e.name.is_empty(), "{name}: an entry without a name: {e:?}");
            if e.kind != EntryKind::Project {
                assert!(!e.dates.is_empty(), "{name}: {} has no dates", e.name);
            }
            if e.kind == EntryKind::Job {
                assert!(!e.role.is_empty(), "{name}: {} has no title", e.name);
            }
            for bl in &e.bullets {
                assert_eq!(
                    bl.origin,
                    BulletOrigin::Resume {
                        file: format!("{name}.txt")
                    }
                );
            }
        }
        // The same with the rules left empty (the reader falls back to its tables).
        let again =
            resume::read_text(&text, &format!("{name}.txt"), &EffectiveRules::default()).unwrap();
        assert_eq!(again, b, "{name}: empty rules read differently");
        golden(&format!("resumes/{name}"), &b);
    }
    eprintln!("résumé corpus scores:\n{table}");
}

/// Spot checks a reviewer can read without the golden files: each bullet is under the entry
/// it belongs to.
#[test]
fn bullets_sit_under_their_own_entries() {
    let find = |b: &ImportBatch, name: &str, role: &str| -> Vec<String> {
        b.entries
            .iter()
            .find(|e| e.name == name && e.role == role)
            .unwrap_or_else(|| panic!("no {name} / {role} in {:#?}", b.entries))
            .bullets
            .iter()
            .map(|x| x.text.clone())
            .collect()
    };
    let (_, b) = read("01-backend-classic");
    let lb = find(&b, "Ledgerline Payments", "Senior Backend Engineer");
    assert_eq!(lb.len(), 3);
    assert!(lb[0].starts_with("Moved the settlement batch") && lb[0].ends_with("to 25 minutes."));
    assert_eq!(
        find(&b, "Kettle & Pine Software", "Software Engineer").len(),
        1
    );

    let (_, b) = read("03-hr-title-first");
    assert_eq!(
        find(&b, "Northfield Manufacturing Co.", "HR Generalist").len(),
        3
    );
    assert_eq!(
        find(&b, "Summit Staffing Partners", "Recruiting Assistant"),
        vec!["Screened applicants for warehouse and clerical roles."]
    );

    let (_, b) = read("04-sales-dates-left");
    let fern = find(&b, "Fern & Field Outfitters", "Account Executive");
    assert_eq!(fern.len(), 2);
    let edu = b
        .entries
        .iter()
        .find(|e| e.kind == EntryKind::Education)
        .unwrap();
    assert_eq!(
        (edu.name.as_str(), edu.role.as_str(), edu.summary.as_str()),
        ("Front Range University", "B.A.", "Communication")
    );

    let (_, b) = read("05-teacher-dates-own-line");
    let maple = find(&b, "Maple Grove Elementary School", "Fourth Grade Teacher");
    assert_eq!(maple.len(), 3);
    let schools: Vec<&str> = b
        .entries
        .iter()
        .filter(|e| e.kind == EntryKind::Education)
        .map(|e| e.role.as_str())
        .collect();
    assert_eq!(schools.len(), 2, "{:#?}", b.entries);

    let (_, b) = read("07-two-column-dates-column");
    assert_eq!(find(&b, "Quayside Bank", "Product Designer").len(), 2);

    let (_, b) = read("10-glyphless-plain");
    assert_eq!(find(&b, "Hollis & Grant Dental", "Office Manager").len(), 3);
    assert_eq!(
        find(
            &b,
            "Evergreen Property Management",
            "Administrative Assistant"
        )
        .len(),
        2
    );

    let (_, b) = read("12-wrapped-numeric-promotion");
    let promo = find(&b, "Fenwick Digital", "Site Reliability Engineer");
    assert_eq!(promo.len(), 2);
    let senior = find(&b, "Fenwick Digital", "Senior Site Reliability Engineer");
    assert!(senior[1].ends_with("with two minor incidents."));
}

#[test]
fn unreadable_resumes_score_under_fifty() {
    let text = read_fixture("resumes/90-unreadable-no-headings.txt");
    let b = resume::read_text(&text, "90.txt", &rules()).unwrap();
    assert!(b.reader.score < 50, "score {}", b.reader.score);
    assert!(b.entries.is_empty());
    assert!(!b.reader.unplaced.is_empty());
    golden("resumes/90-unreadable-no-headings", &b);

    // A scanned page: an image of a résumé, no text in the PDF.
    let scanned = pdf(&[], true);
    let b = resume::read(&scanned, "scan.pdf", &rules(), &Limits::default()).unwrap();
    assert_eq!(b.reader.score, 0);
    assert!(b.not_imported[0].why.contains("no text"));
}

/// Real files, written here: the extraction paths give the same batch as the text.
#[test]
fn pdf_and_docx_files_read_like_their_text() {
    let limits = Limits::default();
    // One column (PDF): the nurse.
    let text = read_fixture("resumes/02-nurse-dates-right.txt");
    let file = pdf(&column(&text, 50.0), false);
    let from_pdf = resume::read(&file, "nurse.pdf", &rules(), &limits).unwrap();
    let from_text = resume::read_text(&text, "nurse.pdf", &rules()).unwrap();
    assert_eq!(from_pdf.entries, from_text.entries);
    assert_eq!(from_pdf.identity, from_text.identity);
    assert!(from_pdf.reader.score >= 80, "{}", from_pdf.reader.score);
    golden("resumes/pdf-02-nurse", &from_pdf);

    // Two columns (PDF): the sidebar drawn at the left, the main column at the right; the
    // file's order is the sidebar first, as such PDFs extract.
    let text = read_fixture("resumes/06-two-column-sidebar-first.txt");
    let cut = text.find("PROFILE").unwrap();
    let mut runs = column(&text[..cut], 40.0);
    runs.extend(column(&text[cut..], 230.0));
    let file = pdf(&runs, false);
    let from_pdf = resume::read(&file, "two.pdf", &rules(), &limits).unwrap();
    let from_text = resume::read_text(&text, "two.pdf", &rules()).unwrap();
    assert_eq!(from_pdf.entries, from_text.entries);
    assert!(from_pdf.reader.score >= 80, "{}", from_pdf.reader.score);
    golden("resumes/pdf-06-two-column", &from_pdf);

    // Word: bullets as list paragraphs (no glyph in the text), and tab-separated headers.
    for name in ["01-backend-classic", "13-tab-separated-ops"] {
        let text = read_fixture(&format!("resumes/{name}.txt"));
        let file = docx(&text);
        let from_docx = resume::read(&file, "cv.docx", &rules(), &limits).unwrap();
        let from_text = resume::read_text(&text, "cv.docx", &rules()).unwrap();
        assert_eq!(from_docx.entries, from_text.entries, "{name}");
        assert_eq!(from_docx.skills, from_text.skills, "{name}");
        assert!(
            from_docx.reader.score >= 80,
            "{name}: {}",
            from_docx.reader.score
        );
        golden(&format!("resumes/docx-{name}"), &from_docx);
    }
}

#[test]
fn files_that_are_not_resumes_are_refused() {
    let limits = Limits::default();
    assert!(matches!(
        resume::read(
            b"\x00\x01binary garbage\xff\xfe",
            "cv.pdf",
            &rules(),
            &limits
        ),
        Err(ImportError::Unreadable(_))
    ));
    assert!(matches!(
        resume::read(b"PK\x03\x04garbage", "cv.docx", &rules(), &limits),
        Err(ImportError::Unreadable(_))
    ));
    assert!(matches!(
        resume::read(b"{\\rtf1 hello}", "cv.rtf", &rules(), &limits),
        Err(ImportError::Unsupported(_))
    ));
    let small = Limits {
        max_file_bytes: 1_000,
        ..Limits::default()
    };
    let big = pdf(&column(&"x\n".repeat(100), 50.0), false);
    assert!(matches!(
        resume::read(&big, "cv.pdf", &rules(), &small),
        Err(ImportError::TooLarge(_))
    ));
    // A plain-text résumé is read; a binary one with a `.txt` name is not.
    let t = read_fixture("resumes/01-backend-classic.txt");
    assert!(resume::read(t.as_bytes(), "cv.txt", &rules(), &limits).is_ok());
    assert!(resume::read(&[0u8; 64], "cv.txt", &rules(), &limits).is_err());
}

#[test]
fn a_users_heading_and_date_shape_are_used() {
    let text = "Wren Hale\nwren@hale.example\n\nWHERE I WORKED\nHarbor Co\nDeckhand  2019.04 – 2021.10\n• Tied lines.\n";
    let mut r = rules();
    let before = resume::read_text(text, "w.txt", &r).unwrap();
    assert!(before.entries.is_empty());
    r.resume_headings.push(nv_core::HeadingWord {
        word: "Where I worked".into(),
        section: nv_core::ResumeSection::Experience,
    });
    r.date_formats.push("YYYY.MM".into());
    let after = resume::read_text(text, "w.txt", &r).unwrap();
    assert_eq!(after.entries.len(), 1, "{after:#?}");
    assert_eq!(after.entries[0].dates, "2019.04 – 2021.10");
    assert_eq!(after.entries[0].bullets[0].text, "Tied lines.");
}
