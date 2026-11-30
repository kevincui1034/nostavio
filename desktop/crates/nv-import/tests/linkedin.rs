//! The LinkedIn export (round 5 §3 A): a zip built here from the fictional CSV files in
//! `fixtures/import/linkedin/`, read into one batch; golden output in `expected/linkedin.json`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use nv_core::{EffectiveRules, EntryKind};
use nv_import::{Limits, linkedin};
use support::*;

/// The export as LinkedIn zips it: the CSV files at the top, one of them in a folder.
fn export() -> (Vec<u8>, String) {
    let dir = fixtures().join("linkedin");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut all = String::new();
    let mut specs = Vec::new();
    for n in names {
        let data = std::fs::read(dir.join(&n)).unwrap();
        all.push_str(&String::from_utf8_lossy(&data));
        all.push('\n');
        let path = if n == "messages.csv" {
            format!("messages/{n}")
        } else {
            n
        };
        specs.push(ZipSpec::new(&path, data));
    }
    (zip(&specs), all)
}

#[test]
fn the_export_reads_into_one_batch() {
    let (bytes, source) = export();
    let b = linkedin::read(
        &bytes,
        "Basic_LinkedInDataExport.zip",
        &EffectiveRules::default(),
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(b.reader.score, 100);
    let jobs: Vec<_> = b
        .entries
        .iter()
        .filter(|e| e.kind == EntryKind::Job)
        .collect();
    assert_eq!(jobs.len(), 3);
    assert_eq!(jobs[0].name, "Ledgerline Payments");
    assert_eq!(jobs[0].dates, "Jun 2022 – Present");
    assert_eq!(jobs[0].bullets.len(), 2);
    assert!(
        jobs[0].bullets[0]
            .text
            .ends_with("from 3 hours to 25 minutes.")
    );
    assert_eq!(jobs[1].bullets.len(), 2, "one bullet per line");
    assert_eq!(jobs[2].bullets.len(), 1);
    let edu = b
        .entries
        .iter()
        .find(|e| e.kind == EntryKind::Education)
        .unwrap();
    assert_eq!(edu.dates, "2014 – 2018");
    assert_eq!(edu.bullets.len(), 2, "activities split on the glyph");
    let proj = b
        .entries
        .iter()
        .find(|e| e.kind == EntryKind::Project)
        .unwrap();
    assert_eq!(proj.link, "https://github.com/junomarsh/tidewatch");
    let field = |f: &str| -> Vec<&str> {
        b.identity
            .iter()
            .filter(|x| x.field == f)
            .map(|x| x.value.as_str())
            .collect()
    };
    assert_eq!(field("name"), vec!["Juno Marsh"]);
    assert_eq!(
        field("email")[0],
        "juno@marsh.example",
        "the primary address first"
    );
    assert_eq!(field("phone"), vec!["(555) 010-4477"]);
    assert_eq!(field("github"), vec!["github.com/junomarsh"]);
    assert_eq!(field("website"), vec!["https://junomarsh.example"]);
    assert_eq!(field("languages").len(), 2);
    assert_eq!(b.skills.len(), 5);
    // Not read, by name only: the unknown files; listed: the certification, the headline,
    // the birth date.
    let skipped: Vec<&str> = b.not_imported.iter().map(|s| s.what.as_str()).collect();
    assert!(skipped.contains(&"Connections.csv") && skipped.contains(&"messages.csv"));
    assert!(
        skipped
            .iter()
            .any(|s| s.starts_with("Certifications.csv: Certified Kubernetes"))
    );
    assert!(skipped.contains(&"Profile.csv: Birth Date"));
    assert!(
        !b.identity.iter().any(|f| f.value.contains("1993")),
        "no birth date"
    );
    assert_words(&b, &source, &["present"], "linkedin");
    golden("linkedin", &b);
}

#[test]
fn missing_files_contribute_nothing() {
    let only = zip(&[ZipSpec::new(
        "Skills.csv",
        std::fs::read(fixtures().join("linkedin/Skills.csv")).unwrap(),
    )]);
    let b = linkedin::read(
        &only,
        "x.zip",
        &EffectiveRules::default(),
        &Limits::default(),
    )
    .unwrap();
    assert!(b.entries.is_empty() && b.identity.is_empty());
    assert_eq!(b.skills.len(), 5);
    assert_eq!(b.reader.score, 70);
    // A zip that is no export at all.
    let none = zip(&[ZipSpec::new("photo.jpg", vec![0xFF, 0xD8, 0xFF])]);
    let b = linkedin::read(
        &none,
        "x.zip",
        &EffectiveRules::default(),
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(b.reader.score, 0);
    assert_eq!(b.not_imported[0].what, "photo.jpg");
    // A known file in another shape.
    let odd = zip(&[ZipSpec::new(
        "Positions.csv",
        "Employer,Job\nAcme,Engineer\n",
    )]);
    let b = linkedin::read(
        &odd,
        "x.zip",
        &EffectiveRules::default(),
        &Limits::default(),
    )
    .unwrap();
    assert!(b.not_imported[0].why.contains("shape"));
}
