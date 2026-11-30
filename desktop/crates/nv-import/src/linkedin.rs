//! LinkedIn's "Get a copy of your data" zip (`nostavio-import-simplify.md` §2.4; round 5 §3 A).
//!
//! `Profile.csv`, `Positions.csv`, `Education.csv`, `Skills.csv`, `Projects.csv`,
//! `Languages.csv`, `Certifications.csv`, `Email Addresses.csv`, `PhoneNumbers.csv` straight
//! into a batch: jobs with dates and descriptions (split into bullets on line breaks and
//! bullet glyphs), education, projects, skills, languages, contact facts. A file may start
//! with note lines before its header row (LinkedIn writes some that way): the header row is
//! the first that names the file's columns. A missing file contributes nothing; a file not in
//! the list is named in `not_imported` (by name only, never read). Certifications are listed
//! in `not_imported` (the bank has no place for them yet), and so are the profile's headline,
//! birth date and address. The zip is read within [`Limits`] (entry count, expanded size); a
//! path that leaves the archive refuses the whole zip. No AI.
//!
//! Owner: round 5, area A.

use nv_core::{
    BulletOrigin, EffectiveRules, EntryKind, FoundBullet, FoundEntry, FoundFact, FoundSkill,
    ImportBatch, ImportSource, ReaderReport, Skipped, lexicon,
};

use crate::table::csv_rows;
use crate::text::{decode, squash, strip_bullet};
use crate::zip::Zip;
use crate::{ImportError, Limits};

/// The files read, by their name in the export (compared ignoring case), and a column each
/// must have for its header row to be found.
const FILES: &[(&str, &str)] = &[
    ("profile.csv", "first name"),
    ("positions.csv", "company name"),
    ("education.csv", "school name"),
    ("skills.csv", "name"),
    ("projects.csv", "title"),
    ("languages.csv", "name"),
    ("certifications.csv", "name"),
    ("email addresses.csv", "email address"),
    ("phonenumbers.csv", "number"),
    ("phone numbers.csv", "number"),
];

/// One CSV record as `(header, value)` pairs.
type Record = Vec<(String, String)>;

fn records(text: &str, must: &str) -> Option<Vec<Record>> {
    let rows = csv_rows(text);
    let h = rows
        .iter()
        .position(|r| r.iter().any(|c| squash(c).eq_ignore_ascii_case(must)))?;
    let headers: Vec<String> = rows[h].iter().map(|c| squash(c)).collect();
    Some(
        rows[h + 1..]
            .iter()
            .filter(|r| r.iter().any(|c| !c.trim().is_empty()))
            .map(|r| {
                headers
                    .iter()
                    .cloned()
                    .zip(r.iter().map(|c| c.trim().to_string()))
                    .collect()
            })
            .collect(),
    )
}

fn get<'a>(r: &'a Record, names: &[&str]) -> &'a str {
    for n in names {
        if let Some((_, v)) = r.iter().find(|(h, _)| h.eq_ignore_ascii_case(n))
            && !v.is_empty()
        {
            return v;
        }
    }
    ""
}

/// A description's lines as bullets: one per line or per bullet glyph, wrapped lines (a line
/// starting in lower case) joined to the one before.
pub(crate) fn description_bullets(desc: &str, file: &str) -> Vec<FoundBullet> {
    let mut out: Vec<String> = Vec::new();
    for raw in desc.lines() {
        // Bullets written on one line: `• a • b`.
        let pieces: Vec<&str> = if raw.matches('•').count() >= 2 || raw.contains(" • ") {
            raw.split('•').collect()
        } else {
            vec![raw]
        };
        for p in pieces {
            let t = p.trim();
            let t = strip_bullet(t).unwrap_or(t).trim();
            if t.is_empty() {
                continue;
            }
            let glyph = strip_bullet(p.trim()).is_some();
            if !glyph
                && t.chars().next().is_some_and(char::is_lowercase)
                && let Some(last) = out.last_mut()
            {
                last.push(' ');
                last.push_str(t);
                continue;
            }
            out.push(t.to_string());
        }
    }
    out.into_iter()
        .map(|t| FoundBullet {
            text: squash(&t),
            origin: BulletOrigin::Resume {
                file: file.to_string(),
            },
            ..FoundBullet::default()
        })
        .collect()
}

/// `Mar 2021 – Present`, `2014 – 2018`, `2019`: the display form of a start and an end.
fn dates(start: &str, end: &str, open_ended: bool) -> String {
    match (start.is_empty(), end.is_empty()) {
        (false, false) => format!("{start} – {end}"),
        (false, true) if open_ended => format!("{start} – Present"),
        (false, true) => start.to_string(),
        (true, false) => end.to_string(),
        (true, true) => String::new(),
    }
}

fn fact(out: &mut Vec<FoundFact>, field: &str, value: &str, from: &str) {
    let v = value.trim();
    if v.is_empty() || out.iter().any(|f| f.field == field && f.value == v) {
        return;
    }
    out.push(FoundFact {
        field: field.to_string(),
        value: v.to_string(),
        from: format!("LinkedIn, {from}"),
    });
}

/// The URLs in a profile's `Websites` cell (`[PORTFOLIO:https://a.example,OTHER:b.example]`
/// or plain).
fn websites(cell: &str) -> Vec<String> {
    cell.trim_matches(|c| c == '[' || c == ']')
        .split(',')
        .map(|p| {
            let p = p.trim();
            // `TYPE:url`, but not the `https:` of a bare URL.
            match p.split_once(':') {
                Some((kind, rest))
                    if !kind.is_empty()
                        && kind.chars().all(|c| c.is_ascii_uppercase() || c == '_')
                        && !rest.is_empty() =>
                {
                    rest.trim().to_string()
                }
                _ => p.to_string(),
            }
        })
        .filter(|u| !u.is_empty())
        .collect()
}

/// Read the export zip's bytes. `file_name` is the name only.
pub fn read(
    zip: &[u8],
    file_name: &str,
    _rules: &EffectiveRules,
    limits: &Limits,
) -> Result<ImportBatch, ImportError> {
    let mut z = Zip::open(zip, limits)?;
    let mut batch = ImportBatch {
        source: ImportSource::LinkedIn {
            file: file_name.to_string(),
        },
        ..ImportBatch::default()
    };
    let mut texts: Vec<(String, String)> = Vec::new();
    let entries = z.entries.clone();
    for e in &entries {
        if e.is_dir() {
            continue;
        }
        let base = e.base_name().to_string();
        let key = base.to_lowercase();
        if FILES.iter().any(|(n, _)| *n == key) {
            if texts.iter().any(|(k, _)| *k == key) {
                continue;
            }
            let bytes = z.read(e)?;
            texts.push((key, decode(&bytes)));
        } else {
            batch.not_imported.push(Skipped {
                what: base,
                why: "not a file this reader uses".into(),
            });
        }
    }
    let mut known = 0usize;
    let mut broken = 0usize;
    let mut identity: Vec<FoundFact> = Vec::new();
    for (key, text) in &texts {
        let must = FILES.iter().find(|(n, _)| n == key).map_or("", |(_, m)| *m);
        let display = display_name(key);
        let Some(recs) = records(text, must) else {
            broken += 1;
            batch.not_imported.push(Skipped {
                what: display.to_string(),
                why: "not in the shape LinkedIn writes (no header row)".into(),
            });
            continue;
        };
        known += 1;
        match key.as_str() {
            "profile.csv" => {
                for r in &recs {
                    let first = get(r, &["First Name"]);
                    let last = get(r, &["Last Name"]);
                    let name = squash(&format!("{first} {last}"));
                    fact(&mut identity, "name", &name, display);
                    fact(
                        &mut identity,
                        "location",
                        get(r, &["Geo Location", "Location"]),
                        display,
                    );
                    fact(&mut identity, "selfIntro", get(r, &["Summary"]), display);
                    for url in websites(get(r, &["Websites"])) {
                        let l = url.to_lowercase();
                        let field = if l.contains("github.com/") {
                            "github"
                        } else if l.contains("linkedin.com/") {
                            "linkedin"
                        } else {
                            "website"
                        };
                        fact(&mut identity, field, &url, display);
                    }
                    for (col, why) in [
                        ("Headline", "the bank has no place for a headline"),
                        ("Birth Date", "a birth date is never imported"),
                        ("Address", "only the city-level place is read"),
                    ] {
                        if !get(r, &[col]).is_empty() {
                            batch.not_imported.push(Skipped {
                                what: format!("{display}: {col}"),
                                why: why.into(),
                            });
                        }
                    }
                }
            }
            "positions.csv" => {
                for r in &recs {
                    let mut e = FoundEntry {
                        kind: EntryKind::Job,
                        name: get(r, &["Company Name", "Company"]).to_string(),
                        role: get(r, &["Title"]).to_string(),
                        location: get(r, &["Location"]).to_string(),
                        dates: dates(get(r, &["Started On"]), get(r, &["Finished On"]), true),
                        bullets: description_bullets(get(r, &["Description"]), file_name),
                        ..FoundEntry::default()
                    };
                    e.confidence = confidence(&e);
                    batch.entries.push(e);
                }
            }
            "education.csv" => {
                for r in &recs {
                    let mut bullets = description_bullets(get(r, &["Notes"]), file_name);
                    bullets.extend(description_bullets(get(r, &["Activities"]), file_name));
                    let mut e = FoundEntry {
                        kind: EntryKind::Education,
                        name: get(r, &["School Name"]).to_string(),
                        role: get(r, &["Degree Name", "Degree"]).to_string(),
                        summary: get(r, &["Field Of Study", "Field of Study"]).to_string(),
                        dates: dates(get(r, &["Start Date"]), get(r, &["End Date"]), false),
                        bullets,
                        ..FoundEntry::default()
                    };
                    e.confidence = confidence(&e);
                    batch.entries.push(e);
                }
            }
            "projects.csv" => {
                for r in &recs {
                    let mut e = FoundEntry {
                        kind: EntryKind::Project,
                        name: get(r, &["Title"]).to_string(),
                        link: get(r, &["Url", "URL"]).to_string(),
                        dates: dates(get(r, &["Started On"]), get(r, &["Finished On"]), true),
                        bullets: description_bullets(get(r, &["Description"]), file_name),
                        ..FoundEntry::default()
                    };
                    e.confidence = confidence(&e);
                    batch.entries.push(e);
                }
            }
            "skills.csv" => {
                for r in &recs {
                    let n = get(r, &["Name"]);
                    if n.is_empty() || batch.skills.iter().any(|s| s.name.eq_ignore_ascii_case(n)) {
                        continue;
                    }
                    batch.skills.push(FoundSkill {
                        name: n.to_string(),
                        category: lexicon::category_of(n),
                        seen_in: vec!["LinkedIn".into()],
                        ..FoundSkill::default()
                    });
                }
            }
            "languages.csv" => {
                for r in &recs {
                    let n = get(r, &["Name"]);
                    let p = get(r, &["Proficiency"]);
                    let v = if p.is_empty() {
                        n.to_string()
                    } else {
                        format!("{n} ({p})")
                    };
                    if !n.is_empty() {
                        fact(&mut identity, "languages", &v, display);
                    }
                }
            }
            "certifications.csv" => {
                for r in &recs {
                    let n = get(r, &["Name"]);
                    if n.is_empty() {
                        continue;
                    }
                    let a = get(r, &["Authority"]);
                    batch.not_imported.push(Skipped {
                        what: if a.is_empty() {
                            format!("{display}: {n}")
                        } else {
                            format!("{display}: {n} ({a})")
                        },
                        why: "the bank has no place for certifications yet".into(),
                    });
                }
            }
            "email addresses.csv" => {
                let mut rs: Vec<&Record> = recs.iter().collect();
                // The primary address first.
                rs.sort_by_key(|r| !get(r, &["Primary"]).eq_ignore_ascii_case("yes"));
                for r in rs {
                    fact(&mut identity, "email", get(r, &["Email Address"]), display);
                }
            }
            _ => {
                for r in &recs {
                    fact(&mut identity, "phone", get(r, &["Number"]), display);
                }
            }
        }
    }
    crate::resume::sort_facts(&mut identity);
    batch.identity = identity;
    let has_work = batch
        .entries
        .iter()
        .any(|e| matches!(e.kind, EntryKind::Job | EntryKind::Education));
    let mut score: i32 = if known == 0 {
        0
    } else if has_work {
        100
    } else {
        70
    };
    score -= 15 * broken as i32;
    if known == 0 {
        batch.not_imported.push(Skipped {
            what: file_name.to_string(),
            why: "no LinkedIn export files in the zip (Profile.csv, Positions.csv...)".into(),
        });
    }
    batch.reader = ReaderReport {
        reader: "linkedin".into(),
        score: score.clamp(0, 100) as u8,
        unplaced: Vec::new(),
        poor: false,
    };
    Ok(batch)
}

fn confidence(e: &FoundEntry) -> u8 {
    let mut c: i32 = 95;
    if e.name.is_empty() {
        c -= 40;
    }
    if e.kind != EntryKind::Project && e.dates.is_empty() {
        c -= 25;
    }
    if e.kind == EntryKind::Job && e.role.is_empty() {
        c -= 20;
    }
    c.clamp(0, 100) as u8
}

fn display_name(key: &str) -> &'static str {
    match key {
        "profile.csv" => "Profile.csv",
        "positions.csv" => "Positions.csv",
        "education.csv" => "Education.csv",
        "skills.csv" => "Skills.csv",
        "projects.csv" => "Projects.csv",
        "languages.csv" => "Languages.csv",
        "certifications.csv" => "Certifications.csv",
        "email addresses.csv" => "Email Addresses.csv",
        _ => "PhoneNumbers.csv",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_and_websites() {
        let b = description_bullets(
            "• Led the move\nto the new site\n- Cut costs\n\nA • B • C",
            "x.zip",
        );
        let t: Vec<&str> = b.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            t,
            vec!["Led the move to the new site", "Cut costs", "A", "B", "C"]
        );
        assert_eq!(
            websites("[PORTFOLIO:https://a.example,OTHER:github.com/x]"),
            vec!["https://a.example", "github.com/x"]
        );
        assert_eq!(websites("https://a.example"), vec!["https://a.example"]);
    }

    #[test]
    fn preamble_lines_before_the_header() {
        let r = records(
            "Notes:\n\"Some note, with a comma\"\n\nCompany Name,Title\nAcme,Engineer\n",
            "company name",
        )
        .unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(get(&r[0], &["Title"]), "Engineer");
    }
}
