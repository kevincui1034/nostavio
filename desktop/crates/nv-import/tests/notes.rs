//! A notes folder (round 5 §3 A): the fictional `resume-tailor` workspace, read whole; a
//! workspace in odd shapes, read as far as it goes with the rest listed; links that leave
//! the folder refused.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use nv_core::{AnswerKind, BulletOrigin, EffectiveRules, EntryKind, ImportSource, NotesLayout};
use nv_import::{ImportError, Limits, notes};
use support::*;

/// The batch with the folder's path made relative, so the golden file is the same on every
/// machine.
fn stable(mut b: nv_core::ImportBatch) -> nv_core::ImportBatch {
    if let ImportSource::NotesFolder { path, .. } = &mut b.source {
        *path = "<folder>".into();
    }
    b
}

/// The workspace in the layout of a real `resume-tailor` folder (structure only, fictional
/// content): every value read from where the layout puts it, commentary and instructions
/// left out, raw working notes proposed (never confirmed), drafts skipped.
#[test]
fn the_resume_tailor_workspace() {
    let dir = fixtures().join("notes").join("resume-tailor");
    assert_eq!(notes::detect(&dir), Some(NotesLayout::ResumeTailor));
    let b = notes::read(&dir, &EffectiveRules::default(), &Limits::default()).unwrap();
    assert!(matches!(
        b.source,
        ImportSource::NotesFolder {
            layout: Some(NotesLayout::ResumeTailor),
            ..
        }
    ));
    let field = |f: &str| -> Vec<&str> {
        b.identity
            .iter()
            .filter(|x| x.field == f)
            .map(|x| x.value.as_str())
            .collect()
    };
    // Contact: the value, never its commentary; shapes read by shape.
    assert_eq!(field("name"), vec!["Wren Halloway"]);
    assert_eq!(field("email"), vec!["wren@halloway.example"]);
    assert_eq!(field("phone"), vec!["+1 555 010 7781"]);
    assert_eq!(field("website"), vec!["wrenhalloway.example"]);
    assert_eq!(field("linkedin"), vec!["linkedin.com/in/wren-halloway"]);
    assert_eq!(field("location"), vec!["Halifax, NS"]);
    assert_eq!(field("profile.dateOfBirth"), vec!["March 2, 1994"]);
    assert_eq!(field("address.line1"), vec!["41 Larchmere Lane"]);
    assert_eq!(field("address.city"), vec!["Halifax"]);
    assert_eq!(field("address.region"), vec!["NS"]);
    assert_eq!(field("address.postalCode"), vec!["B3K 0A1"]);
    assert_eq!(field("address.country"), vec!["Canada"]);
    assert!(field("selfIntro")[0].starts_with("I build dispatch and data systems"));
    // Languages: language, spoken and written only (never the Notes column).
    assert_eq!(
        field("languages"),
        vec![
            "English (spoken: Native, written: Native)",
            "French (spoken: Professional, written: Professional)",
            "Cantonese (spoken: Conversational, written: Basic)"
        ]
    );
    assert_eq!(
        field("coursework"),
        vec![
            "Distributed Systems",
            "Databases",
            "Compilers",
            "Operating Systems"
        ]
    );
    assert_eq!(
        field("education.fieldOfStudy"),
        vec![
            "Computer Science",
            "Software Engineering",
            "Computer Engineering",
            "Information Technology",
            "Mathematics",
            "Engineering"
        ]
    );
    assert_eq!(
        field("profile.locationOrder"),
        vec![
            "Halifax, NS",
            "Remote (Canada)",
            "Maritimes",
            "New Brunswick",
            "Prince Edward Island"
        ]
    );
    assert_eq!(
        field("profile.hearAboutOrder"),
        vec!["Company website", "LinkedIn", "Indeed"]
    );
    assert_eq!(field("profile.citizenship"), vec!["Canada"]);
    assert_eq!(field("profile.workPermit"), vec!["Not Applicable"]);
    assert_eq!(field("profile.residencePermit"), vec!["Not Applicable"]);
    assert_eq!(field("profile.ratingDefault"), vec!["second-highest"]);
    assert_eq!(
        field("profile.ratingTop"),
        vec!["Rust", "PostgreSQL", "Kafka", "distributed systems"]
    );

    // Education: the composite line is one school, never a school named by its label.
    let edu: Vec<_> = b
        .entries
        .iter()
        .filter(|e| e.kind == EntryKind::Education)
        .collect();
    assert_eq!(edu.len(), 1, "{edu:?}");
    assert_eq!(
        (
            edu[0].name.as_str(),
            edu[0].role.as_str(),
            edu[0].summary.as_str(),
            edu[0].dates.as_str(),
            edu[0].location.as_str()
        ),
        (
            "Tidewater University",
            "B.Sc.",
            "Computer Science",
            "Sep 2015 – May 2019",
            "Halifax, NS"
        )
    );

    // Jobs from the experience table; each one's note (by its wiki link) fills it.
    let entry = |n: &str| {
        b.entries
            .iter()
            .find(|e| e.name == n)
            .unwrap_or_else(|| panic!("{n} not in {:?}", b.entries))
    };
    let h = entry("Harborline Freight");
    assert_eq!(h.kind, EntryKind::Job);
    assert_eq!(
        h.role, "Software Engineer II",
        "the official title is a note"
    );
    assert_eq!(h.link, "harborline.example");
    assert!(h.summary.starts_with("Regional freight dispatch"));
    assert!(h.skills.contains(&"Kafka".to_string()));
    assert!(
        h.skills.contains(&"Kubernetes".to_string()),
        "version and detail off: {:?}",
        h.skills
    );
    let ready: Vec<&str> = h
        .bullets
        .iter()
        .filter(|x| !x.proposed)
        .map(|x| x.text.as_str())
        .collect();
    let raw: Vec<&str> = h
        .bullets
        .iter()
        .filter(|x| x.proposed)
        .map(|x| x.text.as_str())
        .collect();
    // The bank's two and the note's second résumé bullet; the note's copy of the bank's
    // first is folded into the bank's (which keeps its themes).
    assert_eq!(
        ready,
        vec![
            "Cut p99 **dispatch latency** from 900 ms to 210 ms by moving route scoring into a Rust worker",
            "Ran the on-call rotation for 18 months and halved the pages per week with runbooks and alert budgets",
            "Replaced nightly CSV drops with a Kafka feed — carriers see load changes in under a minute, and billing & tracking read the same stream",
        ]
    );
    assert_eq!(h.bullets[0].themes, vec!["reliability"]);
    // Working notes: the short ones proposed (`(verify)` kept), the long one not imported.
    assert_eq!(
        raw,
        vec![
            "**Security hardening.** Rotated every carrier API key into the vault and added scoped tokens per carrier.",
            "Moved carrier billing onto the dispatch feed (verify)",
            "Wrote 14 runbooks; the median page now closes in 11 minutes.",
            "Paging policy: wake someone only for carrier-facing failures.",
        ]
    );
    let k = entry("Kestrel Analytics");
    assert_eq!(
        k.bullets[0].text,
        "Wrote the internal \"query cookbook\" used by 30 analysts, cutting support tickets by 40%"
    );
    assert_eq!(
        k.bullets.iter().filter(|x| x.proposed).count(),
        4,
        "two sections"
    );
    assert_eq!(k.link, "", "the repo line is prose");
    let p = entry("Puffin Marine Survey");
    assert_eq!(p.dates, "May 2018 – Aug 2018");
    assert_eq!(
        p.bullets[0].text,
        "Cleaned 12 years of sonar survey logs (2006–2018) into one **PostgreSQL** table"
    );

    // Projects: a display name from the heading, ISO periods as months, links by shape.
    let t = entry("Tidewatch");
    assert_eq!(t.kind, EntryKind::Project);
    assert_eq!(t.dates, "Apr 2023 – Jan 2024");
    assert_eq!(t.link, "https://github.com/wrenhalloway/tidewatch");
    let t_ready: Vec<&str> = t
        .bullets
        .iter()
        .filter(|x| !x.proposed)
        .map(|x| x.text.as_str())
        .collect();
    assert_eq!(
        t_ready,
        vec![
            "Built Tidewatch, tide alerts for 300 small-harbour users on one $6 VM; alerts arrive within 30 s of a gauge reading"
        ],
        "the note's and the bank's copy are one"
    );
    assert_eq!(t.bullets[0].themes, vec!["reliability"], "the bank's copy");
    assert_eq!(t.bullets.iter().filter(|x| x.proposed).count(), 3);
    let l = entry("Ledgerlite");
    assert_eq!(l.link, "", "the repo line is prose: not a link");
    assert_eq!(l.dates, "2022");
    assert_eq!(
        l.skills,
        vec!["Next.js", "React", "TypeScript", "Supabase", "Prisma"]
    );
    assert_eq!(
        l.bullets[0].text,
        "Shipped rule-based bill splitting (rules such as rent_split) for 40 households; closed issue #12 in a day"
    );
    let q = entry("QuayNote iOS");
    assert_eq!(q.dates, "Jun 2025");
    assert_eq!(q.link, "github.com/wrenhalloway/quaynote");
    assert!(!b.entries.iter().any(|e| e.name.contains("Template")));

    // Every confirmed bullet comes from the bank or a `Resume bullets` section; no backslash
    // command survives anywhere.
    for e in &b.entries {
        for x in &e.bullets {
            assert!(!x.text.contains('\\'), "{x:?}");
            assert_eq!(x.origin, BulletOrigin::User);
        }
    }
    for c in &b.cover_points {
        assert!(!c.contains('\\'), "{c}");
    }

    // Skills: an unknown `tech:` name is proposed, never confirmed by the import.
    let skill = |n: &str| b.skills.iter().find(|s| s.name == n).unwrap();
    assert!(!skill("Rust").proposed);
    assert!(!skill("FastAPI").proposed);
    assert!(
        !skill("Retrieval & ranking").proposed,
        "the bank's own line"
    );
    let proposed: Vec<&str> = b
        .skills
        .iter()
        .filter(|s| s.proposed)
        .map(|s| s.name.as_str())
        .collect();
    assert!(!proposed.is_empty());
    for s in &proposed {
        assert!(!nv_core::lexicon::is_skill_term(s), "{s} is known");
    }
    assert!(
        !b.skills
            .iter()
            .any(|s| s.name.contains('[') || s.name.contains('('))
    );

    // Answers: the bold value, the salary's range, the legal table.
    let answer = |q: &str| b.answers.iter().find(|a| a.question == q).unwrap();
    assert_eq!(answer("Work authorization").answer, "Citizen of Canada");
    assert_eq!(answer("Desired salary").answer, "95,000 CAD");
    assert_eq!(answer("Desired salary").range, "95,000 to 110,000 CAD");
    assert_eq!(answer("Start date").answer, "Two weeks from offer");
    assert_eq!(answer("Race / ethnicity").answer, "Prefer not to say");
    assert_eq!(answer("Disability").answer, "I do not wish to answer");
    assert_eq!(
        answer("Are you bound by a non-compete agreement?").answer,
        "No"
    );
    assert!(b.answers.iter().all(|a| a.kind == AnswerKind::Fact));
    assert!(
        !b.answers.iter().any(|a| a.question.contains("hear")),
        "the order is a fact"
    );

    assert_eq!(
        b.cover_points,
        vec![
            "I have run on-call for a freight dispatch system and cut its pages by half — the fix was boring, and it held.",
            "I write things down: runbooks, **decision records**, onboarding notes."
        ]
    );
    assert!(b.voice.as_deref().unwrap().starts_with("# Voice"));

    // Applications: the JSON and the CSV as one list, drafts skipped and counted.
    let apps: Vec<(&str, &str)> = b
        .applications
        .iter()
        .map(|a| (a.company.as_str(), a.status.as_str()))
        .collect();
    assert_eq!(
        apps,
        vec![
            ("Quayside Bank", "interviewing"),
            ("Brindle Labs", "rejected"),
            ("Tern Health", "ghosted"),
            ("Fenwick Digital", "applied"),
            ("Gannet Systems", "offer"),
        ]
    );
    assert_eq!(b.drafts_skipped, 2);
    assert_eq!(b.applications[1].link, "https://jobs.example/brindle/123");
    assert!(
        b.applications[0]
            .notes
            .contains("Compensation: 105,000 CAD"),
        "the CSV fills in: {}",
        b.applications[0].notes
    );

    // The bullet whose key names no note is unplaced, never made into an entry.
    assert_eq!(
        b.reader.unplaced,
        vec!["Tutored first-year students in data structures, two evenings a week"]
    );
    let why = |what: &str| {
        b.not_imported
            .iter()
            .find(|s| s.what == what)
            .map(|s| s.why.clone())
            .unwrap_or_else(|| panic!("{what} not in {:#?}", b.not_imported))
    };
    assert!(why("identity.md: Draft prefix").contains("prefix"));
    assert!(why("identity.md: Facts to never state unless asked").contains("instruction"));
    assert!(why("identity.md: Application consent checkbox").contains("consent"));
    assert!(why("projects/ledgerlite.md: repo").contains("not a link"));
    assert!(why("projects/puffin-intern.md: repo").contains("not a link"));
    assert!(why("projects/harborline.md: 3 working notes").contains("320"));
    assert!(why("projects/_template.md").contains("template"));
    assert!(why("applications: 2 drafts").contains("never sent"));
    assert!(why("template.tex").contains("template"));
    assert!(why("scripts/").contains("never run"));
    assert!(why("bank.md: themes").contains("themes"));

    // A workspace whose identity, bank and notes all parse reads well; the listed prose and
    // the plugin's own files do not lower the score.
    assert!(b.reader.score >= 80, "{}", b.reader.score);
    assert_eq!(
        b.reader.score,
        100 - 2 * b.reader.unplaced.len() as u8,
        "only the unplaced bullet costs anything"
    );
    assert_notes_honest(&b, &dir);
    golden("notes/resume-tailor", &stable(b));
}

#[test]
fn a_workspace_in_odd_shapes_imports_what_it_can() {
    let dir = fixtures().join("notes").join("odd-shapes");
    let b = notes::read(&dir, &EffectiveRules::default(), &Limits::default()).unwrap();
    assert!(
        b.identity
            .iter()
            .any(|f| f.field == "name" && f.value == "Ines Calloway")
    );
    // Two `question: answer` items and (round 5 correction) a form-answers table.
    assert_eq!(b.answers.len(), 4);
    let answer = |q: &str| b.answers.iter().find(|a| a.question == q).unwrap();
    assert_eq!(answer("Work authorization").answer, "US citizen");
    assert_eq!(
        answer("Desired salary").answer,
        "Around 70k, more for night shifts",
        "no bold: the first sentence"
    );
    assert!(
        b.identity
            .iter()
            .any(|f| f.field == "profile.citizenship" && f.value == "US")
    );
    // A note without front matter: its long working note is counted, never a bullet; its
    // prose repo line is not a link.
    let kiln = b.entries.iter().find(|e| e.name == "Kiln Log").unwrap();
    assert!(kiln.bullets.is_empty());
    assert_eq!(kiln.link, "");
    assert_eq!(b.applications.len(), 2);
    assert_eq!(b.applications[1].outcome, Some(nv_core::Outcome::Rejected));
    let why = |what: &str| {
        b.not_imported
            .iter()
            .find(|s| s.what == what)
            .map(|s| s.why.clone())
            .unwrap_or_else(|| panic!("{what} not listed in {:#?}", b.not_imported))
    };
    assert!(why("bank.md: the JSON block").contains("not valid JSON"));
    assert!(why("identity.md: the experience section").contains("no table"));
    assert!(why("notes/").contains("folder"));
    assert!(why("projects/kiln-log.md: 1 working note").contains("320"));
    assert!(why("projects/kiln-log.md: Repo").contains("not a link"));
    assert!(
        why("identity.md: the section \"Skill self-assessment dropdowns\"")
            .contains("could not be read exactly")
    );
    assert!(b.reader.score < 100);
    assert_notes_honest(&b, &dir);
    golden("notes/odd-shapes", &stable(b));
}

/// Self-identification in a notes folder is read (contact lines and form answers), never
/// dropped: the review shows it as sensitive rows, unticked (nv-core's tests).
#[test]
fn self_identification_is_read_for_the_review() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(
        t.path().join("identity.md"),
        concat!(
            "# Identity\n\n## Contact\n\n",
            "- **Name:** Wren Halloway\n",
            "- **Gender:** Non-binary\n",
            "- **Date of birth:** 1994-03-02\n\n",
            "## Form answers\n\n",
            "| Question | Answer |\n|---|---|\n",
            "| Are you a protected veteran? | I am not a protected veteran |\n",
            "| Do you have a disability? | I do not wish to answer |\n",
        ),
    )
    .unwrap();
    std::fs::write(t.path().join("bank.md"), "# Bank\n").unwrap();
    let b = notes::read(t.path(), &EffectiveRules::default(), &Limits::default()).unwrap();
    let field = |f: &str| {
        b.identity
            .iter()
            .find(|x| x.field == f)
            .map(|x| x.value.clone())
    };
    assert_eq!(field("profile.gender").as_deref(), Some("Non-binary"));
    assert_eq!(field("profile.dateOfBirth").as_deref(), Some("1994-03-02"));
    assert!(
        !b.not_imported
            .iter()
            .any(|s| s.what.contains("Gender") || s.what.contains("birth")),
        "{:?}",
        b.not_imported
    );
    let q: Vec<&str> = b.answers.iter().map(|a| a.question.as_str()).collect();
    assert!(q.contains(&"Are you a protected veteran?"), "{q:?}");
    assert!(q.contains(&"Do you have a disability?"), "{q:?}");
}

/// After a real notes-folder import that proposed hundreds of "skills" from project notes'
/// front matter: an item the vocabulary does not know is a proposed skill only when it reads
/// as a skill's name (at most four words and 40 characters, no `;`, no ` + `, at most one
/// `/`, no full stop at the end, not opening with a lower-case function word); the rest are
/// counted under one reason. Proposals carry the entries they were seen in, and the review
/// puts the most-seen first.
#[test]
fn only_skill_shaped_items_of_a_skills_list_are_proposed() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("identity.md"), "# Identity\n").unwrap();
    std::fs::write(t.path().join("bank.md"), "# Bank\n").unwrap();
    let projects = t.path().join("projects");
    std::fs::create_dir(&projects).unwrap();
    let note = |key: &str, front: &str| {
        std::fs::write(
            projects.join(format!("{key}.md")),
            format!("---\nrole: Solo developer\n{front}\n---\n\n# {key}\n\nA small project.\n"),
        )
        .unwrap();
    };
    note(
        "gullwing",
        "tech: [Rust, Kelpwire, Tidepad SDK, realtime sync between the dock tablets and the office, Postgres; Redis; a queue, React + Vite, maps/routing/geocoding, Edge functions for billing., with a custom scheduler]",
    );
    note(
        "harbor-map",
        "tech: [TypeScript, Tidepad SDK]\nskills: [Gullnet, CI/CD]",
    );
    note("kestrel", "skills: [Gullnet, Tidepad SDK]");
    let b = notes::read(t.path(), &EffectiveRules::default(), &Limits::default()).unwrap();

    let names: Vec<&str> = b.skills.iter().map(|s| s.name.as_str()).collect();
    for n in [
        "Rust",
        "Kelpwire",
        "Tidepad SDK",
        "TypeScript",
        "Gullnet",
        "CI/CD",
    ] {
        assert!(names.contains(&n), "{n} in {names:?}");
    }
    assert_eq!(names.len(), 6, "{names:?}");
    // No phrase reached an entry's skills either.
    for e in &b.entries {
        for s in &e.skills {
            assert!(nv_core::skills::skill_shaped(s), "{}: {s}", e.name);
        }
    }
    let phrases: Vec<&nv_core::Skipped> = b
        .not_imported
        .iter()
        .filter(|s| s.what.contains("in a skills list"))
        .collect();
    assert_eq!(phrases.len(), 1, "{:?}", b.not_imported);
    assert_eq!(phrases[0].what, "6 phrases in a skills list");
    assert_eq!(phrases[0].why, "not skill names");
    // Each proposal carries the entries it was seen in.
    let seen = |n: &str| {
        b.skills
            .iter()
            .find(|s| s.name == n)
            .map(|s| (s.proposed, s.seen_in.len()))
    };
    assert_eq!(seen("Tidepad SDK"), Some((true, 3)));
    assert_eq!(seen("Gullnet"), Some((true, 2)));
    assert_eq!(seen("Kelpwire"), Some((true, 1)));
    assert_eq!(seen("Rust").map(|s| s.0), Some(false));

    // The review: proposals most-seen first; the phrase line carried over once.
    let ws = nv_core::WorkspaceView::default();
    let cards = std::collections::BTreeMap::new();
    let r = nv_core::import_review::build_review(
        std::slice::from_ref(&b),
        &nv_core::import_review::ReviewInputs {
            ws: &ws,
            history: &[],
            tracked: &[],
            aliases: &[],
            topics: &[],
            fact_cards: &cards,
        },
    );
    let proposed: Vec<&str> = r
        .rows
        .iter()
        .filter(|x| x.proposed)
        .filter_map(|x| match &x.item {
            nv_core::ReviewItem::Skill { skill } => Some(skill.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(proposed[..3], ["Tidepad SDK", "Gullnet", "Kelpwire"]);
    assert_eq!(
        r.not_imported
            .iter()
            .filter(|s| s.what.contains("in a skills list"))
            .count(),
        1,
        "{:?}",
        r.not_imported
    );
}

#[test]
fn folders_that_are_not_workspaces() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("todo.md"), "- milk").unwrap();
    assert_eq!(notes::detect(t.path()), None);
    let b = notes::read(t.path(), &EffectiveRules::default(), &Limits::default()).unwrap();
    assert_eq!(b.reader.score, 0);
    assert!(b.not_imported[0].why.contains("not a layout"));
    assert!(matches!(
        notes::read(
            &t.path().join("missing"),
            &EffectiveRules::default(),
            &Limits::default()
        ),
        Err(ImportError::NotFound(_))
    ));
    // A file over the size limit is listed, the rest still read.
    std::fs::write(
        t.path().join("identity.md"),
        "## Contact\n- Name: Ada Example\n",
    )
    .unwrap();
    std::fs::write(
        t.path().join("bank.md"),
        format!("```json\n{{\"bullets\": [\"{}\"]}}\n```", "x".repeat(4000)),
    )
    .unwrap();
    let small = Limits {
        max_file_bytes: 1_000,
        ..Limits::default()
    };
    let b = notes::read(t.path(), &EffectiveRules::default(), &small).unwrap();
    assert!(b.identity.iter().any(|f| f.value == "Ada Example"));
    assert!(
        b.not_imported
            .iter()
            .any(|s| s.what == "bank.md" && s.why.contains("larger"))
    );
}

/// Folder links (on Windows, junctions, which need no privilege): one out of the folder, and
/// one back to the folder itself (a loop), each refuse the read.
#[test]
fn folder_links_out_and_loops_are_refused() {
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.md"), "# Not yours\n").unwrap();
    let t = tempfile::tempdir().unwrap();
    std::fs::write(
        t.path().join("identity.md"),
        "## Contact\n- Name: Ada Example\n",
    )
    .unwrap();
    std::fs::write(t.path().join("bank.md"), "```json\n{}\n```").unwrap();
    std::fs::create_dir(t.path().join("projects")).unwrap();
    let out_link = t.path().join("projects").join("elsewhere");
    if !make_folder_link(outside.path(), &out_link) {
        eprintln!("folder_links_out_and_loops_are_refused: cannot make folder links here; skipped");
        return;
    }
    let r = notes::read(t.path(), &EffectiveRules::default(), &Limits::default());
    assert!(
        matches!(r, Err(ImportError::Refused(ref m)) if m.contains("leaves the folder")),
        "{r:?}"
    );
    remove_folder_link(&out_link);
    let loop_link = t.path().join("projects").join("again");
    assert!(make_folder_link(t.path(), &loop_link));
    let r = notes::read(t.path(), &EffectiveRules::default(), &Limits::default());
    assert!(
        matches!(r, Err(ImportError::Refused(ref m)) if m.contains("loop")),
        "{r:?}"
    );
    remove_folder_link(&loop_link);
    // With the links gone the folder reads.
    assert!(notes::read(t.path(), &EffectiveRules::default(), &Limits::default()).is_ok());
}

#[cfg(windows)]
fn make_folder_link(target: &std::path::Path, link: &std::path::Path) -> bool {
    if std::os::windows::fs::symlink_dir(target, link).is_ok() {
        return true;
    }
    // A junction: `mklink /J`, no privilege needed.
    std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(unix)]
fn make_folder_link(target: &std::path::Path, link: &std::path::Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}

/// Remove a folder link without following it into its target.
fn remove_folder_link(link: &std::path::Path) {
    if std::fs::remove_dir(link).is_err() {
        std::fs::remove_file(link).unwrap();
    }
}

/// A file link out of the folder refuses the read. Making file links needs a privilege some
/// Windows accounts lack; the test then says so and checks nothing (the folder-link test
/// above covers the same check through a junction).
#[test]
fn links_out_of_the_folder_are_refused() {
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.md"), "not yours").unwrap();
    let t = tempfile::tempdir().unwrap();
    std::fs::write(
        t.path().join("identity.md"),
        "## Contact\n- Name: Ada Example\n",
    )
    .unwrap();
    std::fs::write(t.path().join("bank.md"), "```json\n{}\n```").unwrap();
    std::fs::create_dir(t.path().join("projects")).unwrap();
    let link = t.path().join("projects").join("secret.md");
    if !make_file_link(&outside.path().join("secret.md"), &link) {
        eprintln!("links_out_of_the_folder_are_refused: cannot make links here; skipped");
        return;
    }
    let r = notes::read(t.path(), &EffectiveRules::default(), &Limits::default());
    assert!(
        matches!(r, Err(ImportError::Refused(ref m)) if m.contains("leaves the folder")),
        "{r:?}"
    );
    std::fs::remove_file(&link).unwrap();
    // A folder link back to the folder itself.
    let loop_link = t.path().join("projects").join("again");
    if make_dir_link(t.path(), &loop_link) {
        let r = notes::read(t.path(), &EffectiveRules::default(), &Limits::default());
        assert!(
            matches!(r, Err(ImportError::Refused(ref m)) if m.contains("loop")),
            "{r:?}"
        );
    }
}

#[cfg(windows)]
fn make_file_link(target: &std::path::Path, link: &std::path::Path) -> bool {
    std::os::windows::fs::symlink_file(target, link).is_ok()
}

#[cfg(windows)]
fn make_dir_link(target: &std::path::Path, link: &std::path::Path) -> bool {
    std::os::windows::fs::symlink_dir(target, link).is_ok()
}

#[cfg(unix)]
fn make_file_link(target: &std::path::Path, link: &std::path::Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}

#[cfg(unix)]
fn make_dir_link(target: &std::path::Path, link: &std::path::Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}
