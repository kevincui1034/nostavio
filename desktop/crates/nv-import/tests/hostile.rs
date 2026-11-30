//! Hostile input (round 5 §3 A, §4): over the size limit, zips with too many entries or too
//! large an expansion (declared or real), entries whose path leaves the archive, binary
//! garbage behind a known extension. Each is refused with an `ImportError`, never a panic,
//! never a file written.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use nv_core::EffectiveRules;
use nv_import::{ImportError, Limits, applications, linkedin, resume};
use support::*;

fn r() -> EffectiveRules {
    EffectiveRules::default()
}

#[test]
fn over_the_size_limit() {
    let small = Limits {
        max_file_bytes: 100,
        ..Limits::default()
    };
    let big = vec![b'a'; 101];
    assert!(matches!(
        resume::read(&big, "cv.txt", &r(), &small),
        Err(ImportError::TooLarge(_))
    ));
    assert!(matches!(
        linkedin::read(&big, "x.zip", &r(), &small),
        Err(ImportError::TooLarge(_))
    ));
    assert!(matches!(
        applications::read(&big, "t.csv", None, &r(), &small),
        Err(ImportError::TooLarge(_))
    ));
}

#[test]
fn too_many_entries() {
    let limits = Limits {
        max_zip_entries: 20,
        ..Limits::default()
    };
    let specs: Vec<ZipSpec> = (0..21)
        .map(|i| ZipSpec::new(&format!("f{i}.csv"), "a"))
        .collect();
    let z = zip(&specs);
    assert!(
        matches!(linkedin::read(&z, "x.zip", &r(), &limits), Err(ImportError::TooLarge(m)) if m.contains("entries"))
    );
    assert!(linkedin::read(&zip(&specs[..20]), "x.zip", &r(), &limits).is_ok());
}

#[test]
fn too_large_an_expansion() {
    let limits = Limits {
        max_zip_expanded_bytes: 1_000_000,
        ..Limits::default()
    };
    // A bomb that says what it is: 2 MB of zeros (a few KB packed).
    let bomb = zip(&[ZipSpec::new("Positions.csv", vec![0u8; 2_000_000])]);
    assert!(bomb.len() < 50_000);
    assert!(matches!(
        linkedin::read(&bomb, "x.zip", &r(), &limits),
        Err(ImportError::TooLarge(_))
    ));
    // One that lies: it claims 100 bytes and inflates to 2 MB; the inflating stops at 101.
    let liar = zip(&[ZipSpec {
        claim: Some(100),
        ..ZipSpec::new("Positions.csv", vec![b'x'; 2_000_000])
    }]);
    assert!(matches!(
        linkedin::read(&liar, "x.zip", &r(), &Limits::default()),
        Err(ImportError::Refused(_))
    ));
    // Many entries that add up past the limit.
    let many: Vec<ZipSpec> = (0..5)
        .map(|i| ZipSpec::new(&format!("f{i}.csv"), vec![b'y'; 300_000]))
        .collect();
    assert!(matches!(
        linkedin::read(&zip(&many), "x.zip", &r(), &limits),
        Err(ImportError::TooLarge(_))
    ));
    // The same through a workbook.
    let book = zip(&[ZipSpec::new("xl/workbook.xml", vec![b' '; 2_000_000])]);
    assert!(matches!(
        applications::read(&book, "t.xlsx", None, &r(), &limits),
        Err(ImportError::TooLarge(_))
    ));
}

#[test]
fn entries_that_leave_the_archive() {
    for bad in [
        "../Positions.csv",
        "export/../../Positions.csv",
        "/etc/Positions.csv",
        "C:/Positions.csv",
        "C:\\Positions.csv",
    ] {
        let z = zip(&[
            ZipSpec::new("Skills.csv", "Name\nRust\n"),
            ZipSpec::new(bad, "Company Name,Title\nAcme,Engineer\n"),
        ]);
        assert!(
            matches!(
                linkedin::read(&z, "x.zip", &r(), &Limits::default()),
                Err(ImportError::Refused(_))
            ),
            "{bad}"
        );
        let d = zip(&[
            ZipSpec::new("word/document.xml", "<w:document/>"),
            ZipSpec::new(bad, "x"),
        ]);
        assert!(
            matches!(
                resume::read(&d, "cv.docx", &r(), &Limits::default()),
                Err(ImportError::Refused(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn binary_garbage_with_a_known_extension() {
    let mut rng = Rng(0x5eed_0001);
    let junk: Vec<u8> = {
        let mut j = vec![0u8, 0xFF, 0x00, 0x13];
        j.extend(rng.bytes(4096));
        j
    };
    let l = Limits::default();
    for name in ["cv.pdf", "cv.docx", "cv.txt"] {
        assert!(resume::read(&junk, name, &r(), &l).is_err(), "{name}");
    }
    assert!(matches!(
        linkedin::read(&junk, "x.zip", &r(), &l),
        Err(ImportError::Unreadable(_))
    ));
    assert!(applications::read(&junk, "t.csv", None, &r(), &l).is_err());
    assert!(applications::read(&junk, "t.xlsx", None, &r(), &l).is_err());
    // Garbage that starts like a zip.
    let mut pk = b"PK\x03\x04".to_vec();
    pk.extend(&junk);
    assert!(linkedin::read(&pk, "x.zip", &r(), &l).is_err());
    assert!(resume::read(&pk, "cv.docx", &r(), &l).is_err());
    // Garbage that starts like a PDF.
    let mut pdf = b"%PDF-1.7\n".to_vec();
    pdf.extend(&junk);
    assert!(resume::read(&pdf, "cv.pdf", &r(), &l).is_err());
}
