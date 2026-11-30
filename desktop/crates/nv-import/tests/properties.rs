//! Property tests (round 5 §3 A), with a seeded random source so a failure repeats:
//!
//! - no reader panics on arbitrary bytes, nor on real files with bytes changed;
//! - the readers never invent: every value they emit is (normalised) a substring of the
//!   input (the résumé reader), or made only of the input's words and the reader's own labels
//!   (the tracker and LinkedIn readers, which join cells).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use nv_core::EffectiveRules;
use nv_import::{Limits, applications, linkedin, resume};
use support::*;

/// Rounds per property: 400, or `NV_IMPORT_ROUNDS` for a longer run. `NV_IMPORT_SEED` shifts
/// every seed (a failure prints its input; the same seed repeats it).
fn rounds() -> u64 {
    std::env::var("NV_IMPORT_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400)
}

fn seed(base: u64) -> Rng {
    let shift: u64 = std::env::var("NV_IMPORT_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    Rng(base ^ shift.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
}

/// A notes workspace whose files hold random pieces of Markdown, JSON and bytes.
#[test]
fn the_notes_reader_never_panics() {
    let r = EffectiveRules::default();
    let l = Limits::default();
    let bits = [
        "# T\n",
        "## Contact\n",
        "## Experience\n",
        "## Form answers\n",
        "### Location order\n",
        "- **Name:** A\n",
        "| a | b |\n",
        "|---|---|\n",
        "| x | y |\n",
        "```json\n",
        "```\n",
        "{\"bullets\": [",
        "{\"text\": \"\\\\textbf{x\"}",
        "]}",
        "\\href{",
        "1. x\n",
        "- Key: k\n",
        "\u{0}",
        "\u{FFFD}",
        "\n\n",
    ];
    let mut rng = seed(0x0707_e5e5);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("projects")).unwrap();
    for _ in 0..rounds() / 4 {
        for f in [
            "identity.md",
            "bank.md",
            "applications.md",
            "voice.md",
            "projects/p.md",
        ] {
            let mut s = String::new();
            for _ in 0..rng.below(30) {
                s.push_str(rng.pick(&bits));
            }
            let mut bytes = s.into_bytes();
            if rng.below(5) == 0 {
                let n = rng.below(200);
                bytes.extend(rng.bytes(n));
            }
            std::fs::write(dir.path().join(f), bytes).unwrap();
        }
        let _ = nv_import::notes::read(dir.path(), &r, &l);
    }
}

/// Round 5 correction: the notes reader never invents either. Random workspaces in the
/// `resume-tailor` layout (front matter, contact items with commentary, the composite
/// education line, tables with bold cells, a LaTeX bank, project notes with flow lists,
/// working notes and résumé bullets, both application files): every value it emits is, with
/// LaTeX made plain on both sides (the one documented transformation), a substring of the
/// source (`support::assert_notes_honest`).
#[test]
fn the_notes_reader_never_invents() {
    let r = EffectiveRules::default();
    let l = Limits::default();
    let identity_bits = [
        "---\ntype: identity\n---\n",
        "# Identity\n\nWho I am.\n\n",
        "## Contact\n\n",
        "- **Full name:** Ada Quill\n",
        "- **Location:** Bangor, ME. Open to remote work.\n",
        "- **Email:** ada@quill.example (forms only)\n",
        "- **Phone:** +1 555 010 2222. Mobile.\n",
        "- **Website:** adaquill.example\n",
        "- **Full mailing address** (forms only): 9 Elm Row, Bangor, ME 04401, USA\n",
        "- **Date of birth:** June 1, 1990. Only when asked.\n",
        "- **Draft prefix:** AdaQuill — commentary\n",
        "## Education\n\n",
        "- **School / degree / dates / location:** Penobscot College — B.A., History — Sep 2010 to May 2014 — Orono, ME\n",
        "- **Coursework pool** (pick two): Archives, Statistics\n",
        "## Languages (human)\n\n| Language | Spoken | Written | Notes |\n|---|---|---|---|\n| **English** | **Native** | Native | first |\n\n",
        "## Self-introduction (one line)\n\n> I keep records straight.\n\n",
        "## Experience entries (real jobs only)\n\n| Company | Role | Dates | Location | Link | Note |\n|---|---|---|---|---|---|\n| Elm Records | Archivist (official: Records Clerk II) | May – Aug 2025 | Bangor, ME | elmrecords.example | [[elm]] |\n\n⚑ Rules here.\n\n",
        "## Application form answers\n\n| Field | Answer |\n|---|---|\n| Work authorization | **US citizen.** No sponsorship. |\n| Desired salary | **$60,000.** Or a range of **$60,000 to $70,000**. |\n| How did you hear | Order: **Website → LinkedIn.** First offered. |\n\n",
        "### Field of Study (dropdowns)\n\n1. **History** — first.\n2. Nearest: Archival Science, Library Science.\n\n",
        "### Location preference\n\n1. **Bangor, ME** first.\n2. Then **New England** (Vermont, New Hampshire).\n\n",
        "### Skill self-assessment\n\n1. Choose the top rung on all two of cataloguing and Excel.\n2. Choose second-highest for anything else.\n\n",
        "**Work / residency permit questions**: answer **Not Applicable to both**.\n\n",
        "- stray item\n",
        "\n",
    ];
    let bank_bits = [
        "{\"id\": \"b1\", \"project\": \"elm\", \"themes\": [\"records\"], \"tex\": \"Indexed \\\\textbf{40,000} files at 99\\\\% accuracy --- a first\", \"source\": \"d1\"}",
        "{\"id\": \"b2\", \"project\": \"elm\", \"tex\": \"Cut retrieval time by half for R\\\\&D \\\\$ teams, ``fast'' and ~steady\", \"source\": \"d1\"}",
        "{\"id\": \"b3\", \"project\": \"ledger-box\", \"tex\": \"Built Ledger Box in \\\\#1 week\", \"source\": \"d2\"}",
        "{\"id\": \"b4\", \"project\": \"nowhere\", \"tex\": \"An orphan bullet\", \"source\": \"d2\"}",
    ];
    let note_bits = [
        "---\nrole: Archivist\nperiod: 2025-05-01 – 2025-08-29\ntech: [Python 3.12, Excel (pivot tables, macros), Omeka S 4]\nrepo: none (internal). Described by user.\nlive: https://elm.example\n---\n",
        "# elm\n\nA records office.\n\n",
        "## Context\n\nSome context.\n\n",
        "## Accomplishments\n\n",
        "- **Indexing.** Indexed the basement boxes.\n",
        "- Indexed \\textbf{40,000} files at 99% accuracy (verify)\n",
        "- A long working note that goes on. It has a second sentence. And a third sentence too.\n  - a nested detail\n",
        "### Resume bullets (shipped on `d1`)\n\n- Cut retrieval time by half for **R&D** teams\n\n",
        "## Open questions\n\n1. Ask about the count?\n\n",
        "## Evidence\n\nMetrics: none.\n",
    ];
    let mut rng = seed(0x0005_eeed);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("projects")).unwrap();
    for _ in 0..rounds() / 4 {
        let pick = |rng: &mut Rng, bits: &[&str], n: usize| -> String {
            (0..n).map(|_| rng.pick(bits).to_string()).collect()
        };
        let n = 1 + rng.below(16);
        let identity = pick(&mut rng, &identity_bits, n);
        let k = 1 + rng.below(4);
        let bullets: Vec<String> = (0..k).map(|_| rng.pick(&bank_bits).to_string()).collect();
        let bank = format!(
            "---\ntype: bank\n---\n# Bank\n\n```json\n{{\"bullets\": [{}], \"cover\": [{{\"skeleton\": \"I keep \\\\textbf{{records}} straight --- always.\"}}], \"skills\": {{\"records\": {{\"Languages\": [\"Python\", \"R\\\\&D tools\"]}}}}}}\n```\n",
            bullets.join(", ")
        );
        let m = 1 + rng.below(10);
        let note = pick(&mut rng, &note_bits, m);
        std::fs::write(dir.path().join("identity.md"), &identity).unwrap();
        std::fs::write(dir.path().join("bank.md"), &bank).unwrap();
        std::fs::write(dir.path().join("projects").join("elm.md"), &note).unwrap();
        std::fs::write(
            dir.path().join("applications.md"),
            "```json\n[{\"id\": \"a1\", \"date\": \"2026-01-02\", \"company\": \"Elm Records\", \"role\": \"Archivist\", \"status\": \"applied\"}, {\"id\": \"a2\", \"company\": \"Birch Co\", \"role\": \"Clerk\", \"status\": \"drafted\"}]\n```\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("applications.csv"),
            "id,date,company,role,status,location\na1,2026-01-02,Elm Records,Archivist,applied,\"Bangor, ME\"\na3,2026-02-03,Oak Ltd,Analyst,rejected,Remote\n",
        )
        .unwrap();
        let b = nv_import::notes::read(dir.path(), &r, &l).unwrap();
        assert!(b.reader.score <= 100);
        assert_notes_honest(&b, dir.path());
        for e in &b.entries {
            for x in &e.bullets {
                assert!(
                    !x.text
                        .chars()
                        .zip(x.text.chars().skip(1))
                        .any(|(a, c)| a == '\\' && c.is_ascii_alphabetic()),
                    "a LaTeX command survived: {:?}\nidentity:\n{identity}\nnote:\n{note}",
                    x.text
                );
            }
        }
    }
}

#[test]
fn no_reader_panics_on_arbitrary_bytes() {
    let r = EffectiveRules::default();
    let l = Limits::default();
    let mut rng = seed(0x0dd_ba11);
    for i in 0..rounds() {
        let n = rng.below(3000);
        let mut bytes = rng.bytes(n);
        // Some start like the formats, so the readers go further in.
        match i % 5 {
            1 => bytes
                .splice(0..0, b"PK\x03\x04".iter().copied())
                .for_each(drop),
            2 => bytes
                .splice(0..0, b"%PDF-1.4\n".iter().copied())
                .for_each(drop),
            3 => bytes
                .splice(0..0, b"\xEF\xBB\xBFCompany,Role,Date\n".iter().copied())
                .for_each(drop),
            _ => {}
        }
        let _ = resume::read(&bytes, "cv.pdf", &r, &l);
        let _ = resume::read(&bytes, "cv.docx", &r, &l);
        let _ = resume::read(&bytes, "cv.txt", &r, &l);
        let _ = linkedin::read(&bytes, "x.zip", &r, &l);
        let _ = applications::read(&bytes, "t.csv", None, &r, &l);
        let _ = applications::read(&bytes, "t.xlsx", None, &r, &l);
        let text = String::from_utf8_lossy(&bytes);
        let _ = resume::read_text(&text, "cv.txt", &r);
    }
}

#[test]
fn no_reader_panics_on_damaged_real_files() {
    let r = EffectiveRules::default();
    let l = Limits::default();
    let text = read_fixture("resumes/01-backend-classic.txt");
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("cv.docx", docx(&text)),
        ("cv.pdf", pdf(&column(&text, 50.0), false)),
        (
            "x.zip",
            zip(&[ZipSpec::new(
                "Positions.csv",
                read_fixture("linkedin/Positions.csv"),
            )]),
        ),
        (
            "t.xlsx",
            xlsx(&[XlsxSheet {
                name: "S".into(),
                rows: vec![
                    vec!["Company".into(), "Role".into()],
                    vec!["A".into(), "B".into()],
                ],
                shared: true,
            }]),
        ),
    ];
    let mut rng = seed(0xfeed_f00d);
    for _ in 0..60 {
        for (name, good) in &files {
            let mut bad = good.clone();
            for _ in 0..1 + rng.below(8) {
                let at = rng.below(bad.len());
                bad[at] = rng.next() as u8;
            }
            if rng.below(4) == 0 {
                bad.truncate(rng.below(bad.len()));
            }
            match *name {
                "x.zip" => drop(linkedin::read(&bad, name, &r, &l)),
                "t.xlsx" => drop(applications::read(&bad, name, None, &r, &l)),
                _ => drop(resume::read(&bad, name, &r, &l)),
            }
        }
    }
}

/// Lines a résumé is made of, to build random ones from.
const LINES: &[&str] = &[
    "EXPERIENCE",
    "Education",
    "SKILLS",
    "Selected Projects",
    "Work History",
    "Summary",
    "Languages",
    "References",
    "Ledgerline Payments   Portland, OR",
    "Senior Engineer   Jun 2022 – Present",
    "2019 – 2021",
    "Mar 2018",
    "03/2020 - 11/2022",
    "• Built the thing that did the work.",
    "- Cut costs by 30% in 2023.",
    "  wrapped onto a second line",
    "Registered Nurse, Cardiac Unit",
    "Tidewater University",
    "B.S. in Computer Science",
    "Languages: Rust, Go, Python",
    "Tools: Docker, Kubernetes",
    "English (native), Spanish",
    "juno@marsh.example | (555) 010-4477 | github.com/juno",
    "Juno Marsh",
    "Remote",
    "Account Executive at Larkspur Supply Co.   2017 – 2020",
    "Relevant Coursework: A, B",
    "Tidewatch — tide alerts | Rust, Axum | github.com/x/tidewatch",
    "",
    "",
    "A sentence about nothing in particular that goes on for quite a while.",
    "\tTabbed\tcells\t2020",
    "S K I L L S",
    "Expected May 2026",
    "GPA: 3.9",
    "( ) , ; : |",
];

#[test]
fn the_resume_reader_never_invents() {
    let r = EffectiveRules::default();
    let mut rng = seed(0x00c0_ffee);
    for _ in 0..rounds() {
        let n = 1 + rng.below(40);
        let text: String = (0..n)
            .map(|_| {
                let mut l = rng.pick(LINES).to_string();
                if rng.below(6) == 0 {
                    // A random word or two of its own.
                    let w = [
                        "Kestrel", "Quayside", "2024", "Lead", "Analyst", "Inc.", "•", "–",
                    ];
                    l.push(' ');
                    l.push_str(rng.pick(&w));
                }
                l
            })
            .collect::<Vec<_>>()
            .join("\n");
        let b = resume::read_text(&text, "cv.txt", &r).unwrap();
        assert_substrings(&b, &text, &format!("random résumé:\n{text}"));
        assert!(b.reader.score <= 100);
    }
}

#[test]
fn the_tracker_and_linkedin_readers_never_invent() {
    let r = EffectiveRules::default();
    let l = Limits::default();
    let cells = [
        "Company",
        "Role",
        "Date",
        "Status",
        "Link",
        "Notes",
        "Salary",
        "City",
        "Acme",
        "Brindle Labs",
        "2026-03-14",
        "3/14/2026",
        "03/04/2026",
        "Mar 2026",
        "Rejected",
        "Phone screen",
        "Ghosted",
        "https://jobs.example/1",
        "=SUM(A1)",
        "-",
        "$90k",
        "Remote",
        "a note, with a comma",
        "",
        "Applied 3/1/2026 - Offer",
        "Started On",
        "Title",
        "Company Name",
        "Description",
    ];
    let mut rng = seed(0xbead_cafe);
    for _ in 0..rounds() {
        let rows = 1 + rng.below(8);
        let cols = 1 + rng.below(6);
        let text: String = (0..rows)
            .map(|_| {
                (0..cols)
                    .map(|_| {
                        let c = rng.pick(&cells);
                        if c.contains(',') {
                            format!("\"{c}\"")
                        } else {
                            c.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let b = applications::read(text.as_bytes(), "t.csv", None, &r, &l).unwrap();
        assert_words(
            &b,
            &text,
            &[
                "location",
                "compensation",
                "status",
                "date",
                "as",
                "written",
                "link",
            ],
            &format!("random tracker:\n{text}"),
        );
        let z = zip(&[
            ZipSpec::new("Positions.csv", text.clone()),
            ZipSpec::new("Skills.csv", text.clone()),
        ]);
        let b = linkedin::read(&z, "x.zip", &r, &l).unwrap();
        assert_words(&b, &text, &["present"], &format!("random export:\n{text}"));
    }
}
