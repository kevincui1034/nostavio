//! Round 4 (`nostavio-port-fixes.md` §4, D6 and D7): how a second résumé import, or a connected
//! repository, finds the job or project the bank already holds, and how an import merges into
//! it. Pure: the host reads and writes the store around these.
//!
//! The rules:
//!
//! * **Names** ([`name_key`], [`same_name`]): lower case; `.` and `'` dropped; every other run
//!   of characters that is not a letter or a digit (spaces, punctuation, `_`, `-`, `&`) is a
//!   word break and the words are joined with nothing between them; trailing company suffixes
//!   (`Inc`, `LLC`, `Ltd`, `Corp`, `GmbH`... see [`COMPANY_SUFFIXES`]) are dropped while more
//!   than one word is left. Two names are the same when their keys are equal and not empty.
//! * **Jobs** also need overlapping dates when both have dates that can be read
//!   ([`dates_overlap`]); a job with no readable dates matches on its name alone.
//! * **Bullets** are the same when their text is equal after collapsing whitespace, ignoring
//!   case and the `**bold**` markers ([`bullet_key`]).
//! * **An import adds; it never removes or replaces** ([`merge_import`]): a matched note keeps
//!   every bullet and every non-empty fact it has; an empty fact is filled from the import; a
//!   differing title or date range is kept as it was and reported in `kept`.

use std::collections::BTreeSet;

use crate::types::{BulletOrigin, ExperienceEntry, Identity, NoteKind, ProjectNote};

/// Trailing words dropped from a name before comparing (after `.` is removed, so `L.L.C.`
/// is `llc` and `Inc.` is `inc`).
pub const COMPANY_SUFFIXES: &[&str] = &[
    "inc",
    "incorporated",
    "llc",
    "llp",
    "lp",
    "pllc",
    "ltd",
    "limited",
    "co",
    "corp",
    "corporation",
    "company",
    "gmbh",
    "plc",
    "pty",
    "ag",
    "bv",
    "sa",
    "srl",
];

/// The comparison key of a job's employer or a project's name (see the module rules).
pub fn name_key(name: &str) -> String {
    let lower: String = name
        .chars()
        .filter(|c| *c != '.' && *c != '\'' && *c != '\u{2019}')
        .flat_map(char::to_lowercase)
        .collect();
    let mut words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    while words.len() > 1 && words.last().is_some_and(|w| COMPANY_SUFFIXES.contains(w)) {
        words.pop();
    }
    words.concat()
}

/// Same employer or project name (keys equal and not empty).
pub fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (name_key(a), name_key(b));
    !a.is_empty() && a == b
}

/// A bullet's comparison key: `**` removed, whitespace collapsed, lower case.
pub fn bullet_key(text: &str) -> String {
    text.replace("**", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// A month as `year * 12 + (month - 1)`.
type Month = i64;

const OPEN_END: Month = i64::MAX;

fn month_of(word: &str) -> Option<i64> {
    const M: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    if word.len() < 3 {
        return None;
    }
    let w = word.get(..3)?;
    let i = M.iter().position(|m| *m == w)?;
    // `march` and `mar` are months; `marketing` is not.
    let full = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    (full[i].starts_with(word) || word == "sept").then_some(i as i64)
}

/// The months a display date range covers: `Jun 2024 – Present`, `2016 – 2020`, `Mar 2024`,
/// `03/2021 - 11/2022`. `None` when no year can be read.
pub fn date_range(dates: &str) -> Option<(Month, Month)> {
    #[derive(Clone, Copy)]
    enum Point {
        At(i64, Option<i64>),
        Open,
    }
    let lower = dates.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let mut points: Vec<Point> = Vec::new();
    let mut month: Option<i64> = None;
    for w in words {
        if let Some(m) = month_of(w) {
            month = Some(m);
        } else if w.len() == 4
            && let Ok(y) = w.parse::<i64>()
            && (1950..=2100).contains(&y)
        {
            points.push(Point::At(y, month.take()));
        } else if w.len() <= 2
            && let Ok(m) = w.parse::<i64>()
            && (1..=12).contains(&m)
        {
            month = Some(m - 1);
        } else if matches!(w, "present" | "current" | "now" | "today" | "ongoing") {
            points.push(Point::Open);
            month = None;
        } else {
            month = None;
        }
    }
    let start = match points.first()? {
        Point::At(y, m) => y * 12 + m.unwrap_or(0),
        Point::Open => return None,
    };
    let end = match points.last()? {
        Point::At(y, m) => y * 12 + m.unwrap_or(11),
        Point::Open => OPEN_END,
    };
    Some((start, end.max(start)))
}

/// Whether two date ranges overlap (inclusive). `None` when either cannot be read.
pub fn dates_overlap(a: &str, b: &str) -> Option<bool> {
    let (a, b) = (date_range(a)?, date_range(b)?);
    Some(a.0 <= b.1 && b.0 <= a.1)
}

/// Whether an imported note is the same job or project as a held one: same kind, same name,
/// and for a job dates that overlap (or cannot be compared).
pub fn same_note(held: &ProjectNote, imported: &ProjectNote) -> bool {
    held.kind == imported.kind
        && same_name(&held.name, &imported.name)
        && (held.kind == NoteKind::Project
            || dates_overlap(&held.dates, &imported.dates) != Some(false))
}

/// The first project among `notes` whose name matches any of `names` (a repository's folder
/// or link name, its README title).
pub fn find_project<'a>(notes: &'a [ProjectNote], names: &[&str]) -> Option<&'a ProjectNote> {
    names
        .iter()
        .filter(|n| !name_key(n).is_empty())
        .find_map(|n| {
            notes
                .iter()
                .find(|note| note.kind == NoteKind::Project && same_name(&note.name, n))
        })
}

/// A README's title: its first Markdown heading (`# Title` or a setext `Title` over `===`),
/// without inline markup. `None` when it has none.
pub fn readme_title(readme: &str) -> Option<String> {
    let lines: Vec<&str> = readme.lines().take(60).collect();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix('#') {
            let title = rest
                .trim_start_matches('#')
                .trim()
                .trim_end_matches('#')
                .trim();
            return clean_title(title);
        }
        if !t.is_empty()
            && lines
                .get(i + 1)
                .is_some_and(|n| n.trim().len() >= 3 && n.trim().chars().all(|c| c == '='))
        {
            return clean_title(t);
        }
    }
    None
}

fn clean_title(t: &str) -> Option<String> {
    let s: String = t
        .chars()
        .filter(|c| !matches!(c, '*' | '`' | '_' | '[' | ']'))
        .collect::<String>()
        .trim()
        .chars()
        .take(120)
        .collect();
    (!s.is_empty()).then_some(s)
}

/// What [`merge_import`] decided.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportMerge {
    /// Notes to write: every new note, and every held note that gained something.
    pub notes: Vec<ProjectNote>,
    /// Ids of held notes that changed (versions built on them go stale).
    pub changed: Vec<String>,
    /// The identity's jobs after the merge: every held one, then the new ones.
    pub experiences: Vec<ExperienceEntry>,
    pub notes_added: u32,
    pub bullets_added: u32,
    /// `note id: field` for every held fact that differed from the import and was kept.
    pub kept: Vec<String>,
}

fn fill(held: &mut String, new: &str) -> bool {
    if held.trim().is_empty() && !new.trim().is_empty() {
        *held = new.trim().to_string();
        true
    } else {
        false
    }
}

fn differs(held: &str, new: &str) -> bool {
    !held.trim().is_empty() && !new.trim().is_empty() && held.trim() != new.trim()
}

fn union(held: &mut Vec<String>, new: &[String]) -> bool {
    let mut changed = false;
    for x in new {
        if !x.trim().is_empty() && !held.iter().any(|h| h.eq_ignore_ascii_case(x.trim())) {
            held.push(x.trim().to_string());
            changed = true;
        }
    }
    changed
}

fn fresh_id(base: &str, taken: &mut BTreeSet<String>) -> String {
    let mut id = base.to_string();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    taken.insert(id.clone());
    id
}

/// A new bullet id `{note}-{n}` that no note uses yet.
pub fn next_bullet_id(note_id: &str, taken: &mut BTreeSet<String>) -> String {
    let mut n = 1;
    loop {
        let id = format!("{note_id}-{n}");
        if taken.insert(id.clone()) {
            return id;
        }
        n += 1;
    }
}

/// Merge one résumé import into the held notes and jobs (see the module rules).
///
/// `held`: every note in the bank. `experiences`: the identity's jobs. `imported` and
/// `imported_jobs`: the import's notes and the jobs naming them (by note id). Every imported
/// bullet gets `origin: Resume { file }` and is confirmed (the user wrote that résumé); its
/// `verified` flag (the `(verify)` marker) is kept as the import gave it.
pub fn merge_import(
    held: &[ProjectNote],
    experiences: &[ExperienceEntry],
    imported: &[ProjectNote],
    imported_jobs: &[ExperienceEntry],
    file: &str,
) -> ImportMerge {
    let mut out = ImportMerge {
        experiences: experiences.to_vec(),
        ..ImportMerge::default()
    };
    // Every note as it stands after the merge so far (held, then those this import made).
    let mut notes: Vec<ProjectNote> = held.to_vec();
    let mut touched: BTreeSet<String> = BTreeSet::new();
    let mut created: BTreeSet<String> = BTreeSet::new();
    let mut note_ids: BTreeSet<String> = notes.iter().map(|n| n.id.clone()).collect();
    let mut bullet_ids: BTreeSet<String> = notes
        .iter()
        .flat_map(|n| n.bullets.iter().map(|b| b.id.clone()))
        .collect();
    let origin = BulletOrigin::Resume {
        file: file.to_string(),
    };

    for imp in imported {
        let job = imported_jobs.iter().find(|e| e.id == imp.id);
        let mut imp = imp.clone();
        if imp.dates.trim().is_empty()
            && let Some(j) = job
        {
            imp.dates = j.dates.clone();
        }
        let target = notes.iter().position(|n| same_note(n, &imp));
        let note_id = match target {
            Some(i) => {
                let n = &mut notes[i];
                let mut changed = false;
                for (field, held_v, new_v) in [
                    ("role", &mut n.role, &imp.role),
                    ("dates", &mut n.dates, &imp.dates),
                    ("link", &mut n.link, &imp.link),
                    ("summary", &mut n.summary, &imp.summary),
                ] {
                    if differs(held_v, new_v) {
                        out.kept.push(format!("{}: {field}", n.id));
                    }
                    changed |= fill(held_v, new_v);
                }
                changed |= union(&mut n.skills, &imp.skills);
                changed |= union(&mut n.tech, &imp.tech);
                changed |= union(&mut n.domains, &imp.domains);
                let mut keys: BTreeSet<String> =
                    n.bullets.iter().map(|b| bullet_key(&b.text)).collect();
                for b in &imp.bullets {
                    let key = bullet_key(&b.text);
                    if key.is_empty() || !keys.insert(key) {
                        continue;
                    }
                    let mut nb = b.clone();
                    nb.id = next_bullet_id(&n.id, &mut bullet_ids);
                    nb.confirmed = true;
                    nb.origin = origin.clone();
                    n.bullets.push(nb);
                    out.bullets_added += 1;
                    changed = true;
                }
                if changed {
                    touched.insert(n.id.clone());
                }
                n.id.clone()
            }
            None => {
                let id = fresh_id(&imp.id, &mut note_ids);
                let mut n = imp.clone();
                n.id = id.clone();
                let mut keys = BTreeSet::new();
                n.bullets = Vec::new();
                for b in &imp.bullets {
                    let key = bullet_key(&b.text);
                    if key.is_empty() || !keys.insert(key) {
                        continue;
                    }
                    let mut nb = b.clone();
                    nb.id = if b.id.starts_with(&format!("{}-", imp.id))
                        && id == imp.id
                        && bullet_ids.insert(b.id.clone())
                    {
                        b.id.clone()
                    } else {
                        next_bullet_id(&id, &mut bullet_ids)
                    };
                    nb.confirmed = true;
                    nb.origin = origin.clone();
                    n.bullets.push(nb);
                }
                out.notes_added += 1;
                out.bullets_added += n.bullets.len() as u32;
                created.insert(id.clone());
                notes.push(n);
                id
            }
        };

        // The identity's job line for a job note.
        if imp.kind == NoteKind::Job {
            let fallback = ExperienceEntry {
                id: note_id.clone(),
                company: imp.name.clone(),
                title: imp.role.clone(),
                dates: imp.dates.clone(),
                ..ExperienceEntry::default()
            };
            let new = job.cloned().unwrap_or(fallback);
            match out.experiences.iter_mut().find(|e| e.id == note_id) {
                Some(e) => {
                    for (field, held_v, new_v) in [
                        ("title", &mut e.title, &new.title),
                        ("dates", &mut e.dates, &new.dates),
                        ("location", &mut e.location, &new.location),
                        ("link", &mut e.link, &new.link),
                    ] {
                        if differs(held_v, new_v) {
                            out.kept.push(format!("{note_id}: job {field}"));
                        }
                        fill(held_v, new_v);
                    }
                    fill(&mut e.company, &new.company);
                }
                None => out.experiences.push(ExperienceEntry {
                    id: note_id.clone(),
                    ..new
                }),
            }
        }
    }

    out.kept.sort();
    out.kept.dedup();
    out.changed = held
        .iter()
        .filter(|h| touched.contains(&h.id))
        .map(|h| h.id.clone())
        .collect();
    out.notes = notes
        .into_iter()
        .filter(|n| touched.contains(&n.id) || created.contains(&n.id))
        .collect();
    out
}

/// Round 4 correction: the identity's jobs list as it must be for `notes`. Every job note
/// (`NoteKind::Job`) has its line in `experiences` (same id); a job note without one (a database
/// from before round 4, whose second import replaced the identity, holds such notes) gets a
/// line made from the note's own facts: the company is the note's name, the title its role,
/// and its dates and link (a note holds no location, so that stays empty for the user to
/// fill). The new line goes before the first held line that started earlier (by
/// [`date_range`]), else at the end. Held lines are never changed, reordered or removed.
/// Returns the lines added.
pub fn pair_experiences(identity: &mut Identity, notes: &[ProjectNote]) -> Vec<ExperienceEntry> {
    let mut added = Vec::new();
    for n in notes.iter().filter(|n| n.kind == NoteKind::Job) {
        if n.id.trim().is_empty() || identity.experiences.iter().any(|e| e.id == n.id) {
            continue;
        }
        let line = ExperienceEntry {
            id: n.id.clone(),
            company: n.name.trim().to_string(),
            title: n.role.trim().to_string(),
            dates: n.dates.trim().to_string(),
            location: String::new(),
            link: n.link.trim().to_string(),
        };
        let start = date_range(&line.dates).map(|(s, _)| s);
        let at = start
            .and_then(|s| {
                identity
                    .experiences
                    .iter()
                    .position(|e| date_range(&e.dates).is_some_and(|(es, _)| es < s))
            })
            .unwrap_or(identity.experiences.len());
        identity.experiences.insert(at, line.clone());
        added.push(line);
    }
    added
}

/// The identity after an import: every held value that is set stays; an empty one is filled
/// from the import; schools and courses are added. The jobs list is the caller's
/// ([`ImportMerge::experiences`]). Returns the merged identity and the names of held fields
/// that differed from the import.
pub fn merge_identity(held: &Identity, imported: &Identity) -> (Identity, Vec<&'static str>) {
    let mut id = held.clone();
    let mut kept = Vec::new();
    for (field, h, n) in [
        ("name", &mut id.name, &imported.name),
        ("prefix", &mut id.prefix, &imported.prefix),
        ("phone", &mut id.phone, &imported.phone),
        ("email", &mut id.email, &imported.email),
        ("website", &mut id.website, &imported.website),
        ("linkedin", &mut id.linkedin, &imported.linkedin),
        ("github", &mut id.github, &imported.github),
        ("location", &mut id.location, &imported.location),
        ("self_intro", &mut id.self_intro, &imported.self_intro),
        ("centerpiece", &mut id.centerpiece, &imported.centerpiece),
    ] {
        if differs(h, n) {
            kept.push(field);
        }
        fill(h, n);
    }
    for e in &imported.education {
        let known = id.education.iter().any(|x| {
            same_name(&x.school, &e.school) && bullet_key(&x.degree) == bullet_key(&e.degree)
        });
        if !known && !e.school.trim().is_empty() {
            id.education.push(e.clone());
        }
    }
    union(&mut id.coursework, &imported.coursework);
    (id, kept)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::types::{NoteBullet, NoteSource, SourceKind};

    #[test]
    fn names_merge_across_case_punctuation_separators_and_suffixes() {
        for (a, b) in [
            ("Kestrel Works", "kestrel-works"),
            ("Kestrel Works, Inc.", "Kestrel_Works LLC"),
            ("TideWatch", "tide watch"),
            ("Harbor & Pine Co.", "harbor-pine"),
            ("O'Malley Labs Ltd", "OMalley Labs"),
            ("Quillmark L.L.C.", "quillmark"),
        ] {
            assert!(same_name(a, b), "{a} ~ {b}");
        }
        for (a, b) in [
            ("Kestrel", "Kestrel Works"),
            ("tidewatch-cli", "Tidewatch"),
            ("Inc", "Co"),
            ("", ""),
            ("---", "..."),
        ] {
            assert!(!same_name(a, b), "{a} !~ {b}");
        }
        // A suffix alone is a name, not a suffix.
        assert_eq!(name_key("Company"), "company");
    }

    #[test]
    fn date_ranges_and_overlap() {
        assert_eq!(
            dates_overlap("2021 – Present", "Jun 2024 – Present"),
            Some(true)
        );
        assert_eq!(
            dates_overlap("Jan 2018 – Aug 2019", "2021 – Present"),
            Some(false)
        );
        assert_eq!(dates_overlap("2016 - 2020", "Mar 2020"), Some(true));
        assert_eq!(
            dates_overlap("03/2021 - 11/2022", "Dec 2022 – 2023"),
            Some(false)
        );
        assert_eq!(dates_overlap("September 2022 to now", "2023"), Some(true));
        assert_eq!(dates_overlap("", "2021 – Present"), None);
        assert_eq!(dates_overlap("Summer internship", "2021"), None);
        // `Mar` in a word is not a month.
        assert_eq!(
            date_range("Marketing 2020"),
            Some((2020 * 12, 2020 * 12 + 11))
        );
    }

    #[test]
    fn bullet_keys_ignore_space_case_and_bold() {
        assert_eq!(
            bullet_key("Built the **Rust**  service\n"),
            bullet_key("built the rust service")
        );
        assert_ne!(bullet_key("Built it"), bullet_key("Built it (verify)"));
    }

    #[test]
    fn readme_titles() {
        assert_eq!(
            readme_title("# Tidewatch\nTide tables.").as_deref(),
            Some("Tidewatch")
        );
        assert_eq!(
            readme_title("\n## **Ledger Line** ##\n").as_deref(),
            Some("Ledger Line")
        );
        assert_eq!(
            readme_title("Moonrise\n========\nText").as_deref(),
            Some("Moonrise")
        );
        assert_eq!(readme_title("Just prose, no heading."), None);
    }

    fn bullet(id: &str, text: &str) -> NoteBullet {
        NoteBullet {
            id: id.into(),
            text: text.into(),
            verified: !text.contains("(verify)"),
            ..NoteBullet::default()
        }
    }

    fn note(
        id: &str,
        name: &str,
        kind: NoteKind,
        dates: &str,
        bullets: &[(&str, &str)],
    ) -> ProjectNote {
        ProjectNote {
            id: id.into(),
            name: name.into(),
            kind,
            role: "Engineer".into(),
            dates: dates.into(),
            bullets: bullets.iter().map(|(i, t)| bullet(i, t)).collect(),
            source: NoteSource {
                kind: SourceKind::Import,
                reference: "imported resume".into(),
                last_synced: None,
            },
            ..ProjectNote::default()
        }
    }

    #[test]
    fn an_import_adds_bullets_to_a_matching_job_and_keeps_its_facts() {
        let held = vec![note(
            "kestrel-works",
            "Kestrel Works",
            NoteKind::Job,
            "2021 – Present",
            &[("kestrel-works-1", "Built the payout service")],
        )];
        let jobs = vec![ExperienceEntry {
            id: "kestrel-works".into(),
            company: "Kestrel Works".into(),
            title: "Engineer".into(),
            dates: "2021 – Present".into(),
            ..ExperienceEntry::default()
        }];
        let mut imp = note(
            "kestrel-works-inc",
            "Kestrel Works, Inc.",
            NoteKind::Job,
            "Jan 2021 – Present",
            &[
                ("kestrel-works-inc-1", "built the  payout service"),
                ("kestrel-works-inc-2", "Cut settlement time in half"),
            ],
        );
        imp.role = "Senior Engineer".into();
        imp.summary = "Payments.".into();
        let imp_jobs = vec![ExperienceEntry {
            id: "kestrel-works-inc".into(),
            company: "Kestrel Works, Inc.".into(),
            title: "Senior Engineer".into(),
            dates: "Jan 2021 – Present".into(),
            location: "Remote".into(),
            ..ExperienceEntry::default()
        }];
        let m = merge_import(&held, &jobs, &[imp], &imp_jobs, "cv_2026.pdf");
        assert_eq!((m.notes_added, m.bullets_added), (0, 1));
        assert_eq!(m.changed, vec!["kestrel-works".to_string()]);
        let n = &m.notes[0];
        assert_eq!(n.role, "Engineer", "a differing title is kept");
        assert_eq!(n.dates, "2021 – Present");
        assert_eq!(n.summary, "Payments.", "an empty fact is filled");
        assert_eq!(n.bullets.len(), 2);
        assert_eq!(
            n.bullets[0].origin,
            BulletOrigin::User,
            "held bullets untouched"
        );
        assert_eq!(n.bullets[1].id, "kestrel-works-2");
        assert_eq!(
            n.bullets[1].origin,
            BulletOrigin::Resume {
                file: "cv_2026.pdf".into()
            }
        );
        assert!(n.bullets[1].confirmed);
        assert_eq!(m.experiences.len(), 1);
        assert_eq!(m.experiences[0].title, "Engineer");
        assert_eq!(m.experiences[0].location, "Remote");
        assert!(
            m.kept.contains(&"kestrel-works: role".to_string()),
            "{:?}",
            m.kept
        );
        assert!(m.kept.contains(&"kestrel-works: job title".to_string()));
    }

    #[test]
    fn the_same_employer_at_another_time_is_another_job() {
        let held = vec![note(
            "kestrel-works",
            "Kestrel Works",
            NoteKind::Job,
            "2021 – Present",
            &[("kestrel-works-1", "Built the payout service")],
        )];
        let imp = note(
            "kestrel-works",
            "Kestrel Works",
            NoteKind::Job,
            "Jun 2018 – Aug 2018",
            &[("kestrel-works-1", "Interned on the ledger team")],
        );
        let m = merge_import(&held, &[], &[imp], &[], "intern.pdf");
        assert_eq!((m.notes_added, m.bullets_added), (1, 1));
        assert!(m.changed.is_empty());
        assert_eq!(
            m.notes[0].id, "kestrel-works-2",
            "a fresh id, the held note untouched"
        );
        assert_eq!(m.notes[0].bullets[0].id, "kestrel-works-2-1");
        assert_eq!(m.experiences[0].id, "kestrel-works-2");
    }

    #[test]
    fn nothing_new_changes_nothing() {
        let held = vec![note(
            "tidewatch",
            "Tidewatch",
            NoteKind::Project,
            "",
            &[("tidewatch-1", "Wrote a tide CLI")],
        )];
        let imp = note(
            "tide-watch",
            "Tide-Watch",
            NoteKind::Project,
            "2020",
            &[("x", "Wrote a TIDE cli")],
        );
        let m = merge_import(&held, &[], &[imp], &[], "a.pdf");
        // The empty dates were filled, nothing else.
        assert_eq!((m.notes_added, m.bullets_added), (0, 0));
        assert_eq!(m.notes[0].dates, "2020");
        let m = merge_import(&m.notes, &[], &m.notes.clone(), &[], "a.pdf");
        assert!(m.notes.is_empty() && m.changed.is_empty());
    }

    #[test]
    fn identity_fills_only_empty_fields() {
        let held = Identity {
            name: "Robin Vale".into(),
            email: "robin@vale.example".into(),
            ..Identity::default()
        };
        let new = Identity {
            name: "Robin A. Vale".into(),
            email: "".into(),
            phone: "555-0100".into(),
            coursework: vec!["Databases".into()],
            ..Identity::default()
        };
        let (id, kept) = merge_identity(&held, &new);
        assert_eq!(id.name, "Robin Vale");
        assert_eq!(id.email, "robin@vale.example");
        assert_eq!(id.phone, "555-0100");
        assert_eq!(id.coursework, vec!["Databases".to_string()]);
        assert_eq!(kept, vec!["name"]);
    }

    #[test]
    fn projects_are_found_by_folder_name_or_readme_title() {
        let notes = vec![
            note("kw", "Tidewatch", NoteKind::Job, "", &[]),
            note("tw", "Tide Watch", NoteKind::Project, "", &[]),
        ];
        assert_eq!(
            find_project(&notes, &["tidewatch"]).map(|n| n.id.as_str()),
            Some("tw")
        );
        assert_eq!(
            find_project(&notes, &["tw-2", "TideWatch"]).map(|n| n.id.as_str()),
            Some("tw")
        );
        assert!(find_project(&notes, &["tidewatch-cli", ""]).is_none());
    }

    #[test]
    fn every_job_note_gets_its_line_from_its_own_facts() {
        let mut current = note(
            "quillon",
            "Quillon Labs",
            NoteKind::Job,
            "Feb 2025 – Present",
            &[],
        );
        current.role = "Data Engineer".into();
        current.link = "quillon.example".into();
        let notes = vec![
            current,
            note("old-job", "Brindle Co", NoteKind::Job, "2019 – 2021", &[]),
            note("side", "Side Thing", NoteKind::Project, "2024", &[]),
        ];
        let mut id = Identity {
            experiences: vec![ExperienceEntry {
                id: "old-job".into(),
                company: "Brindle Co".into(),
                title: "Analyst".into(),
                dates: "2019 – 2021".into(),
                location: "Reno, NV".into(),
                link: String::new(),
            }],
            ..Identity::default()
        };
        let added = pair_experiences(&mut id, &notes);
        assert_eq!(added.len(), 1);
        // Newest first, before the held line that started earlier; the held line unchanged.
        assert_eq!(id.experiences[0].id, "quillon");
        assert_eq!(id.experiences[0].company, "Quillon Labs");
        assert_eq!(id.experiences[0].title, "Data Engineer");
        assert_eq!(id.experiences[0].dates, "Feb 2025 – Present");
        assert_eq!(id.experiences[0].link, "quillon.example");
        assert_eq!(id.experiences[1].title, "Analyst");
        assert_eq!(id.experiences.len(), 2, "a project gets no job line");
        // Idempotent.
        assert!(pair_experiences(&mut id, &notes).is_empty());
        assert_eq!(id.experiences.len(), 2);
    }
}
