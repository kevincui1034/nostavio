//! A résumé without the AI (`nostavio-import-simplify.md` §2.1; round 5 §3 A).
//!
//! Text extraction (PDF, DOCX, plain text), then sections by heading words (`EffectiveRules::
//! resume_headings`), entries by date ranges (`date_formats`), organisation and title from the
//! same and neighbouring lines, bullets under their entry, skills lines split on commas and
//! category labels, the contact block by pattern. The reader scores itself
//! (`ReaderReport::score`) and refuses to guess: lines it cannot place go to
//! `ReaderReport::unplaced`. Bullets carry `BulletOrigin::Resume { file }`.
//!
//! What it does not do: read a résumé laid out as a table (cells in reading order are fine;
//! a grid of cells read across columns is not), tell two jobs apart that share one header
//! line, or read a scanned image (no text: the score is 0 so the window offers
//! `Read it with Claude Code`).
//!
//! Owner: round 5, area A.

mod contact;
mod entries;
mod skills;
pub mod tables;

use nv_core::{
    EffectiveRules, EntryKind, FoundFact, FoundSkill, HeadingWord, ImportBatch, ImportSource,
    ReaderReport, ResumeSection, Skipped, lexicon,
};

use crate::dates::{BUILTIN_DATE_FORMATS, DateShapes};
use crate::text::{plain_line, squash, strip_bullet};
use crate::{ImportError, Limits, extract};
use contact::Piece;

/// The most lines read from one résumé.
const MAX_LINES: usize = 3_000;

/// Read a résumé file (PDF or DOCX bytes; plain text too). `file_name` is the name only (the
/// batch's source). A file with no text (a scanned image) gives a batch with score 0.
pub fn read(
    bytes: &[u8],
    file_name: &str,
    rules: &EffectiveRules,
    limits: &Limits,
) -> Result<ImportBatch, ImportError> {
    read_with(bytes, file_name, rules, limits, &extract::pdf_text)
}

/// [`read`] with a PDF's text read by `pdf` (the host: in a child process with limits;
/// [`extract::document_text_with`]).
pub fn read_with(
    bytes: &[u8],
    file_name: &str,
    rules: &EffectiveRules,
    limits: &Limits,
    pdf: extract::PdfReader<'_>,
) -> Result<ImportBatch, ImportError> {
    let text = extract::document_text_with(bytes, file_name, limits, pdf)?;
    if text.trim().is_empty() {
        return Ok(ImportBatch {
            source: ImportSource::Resume {
                file: file_name.to_string(),
            },
            not_imported: vec![Skipped {
                what: file_name.to_string(),
                why: "the file has no text we can read (a scanned image?)".into(),
            }],
            reader: ReaderReport {
                reader: "resume".into(),
                score: 0,
                unplaced: Vec::new(),
                poor: false,
            },
            ..ImportBatch::default()
        });
    }
    read_text(&text, file_name, rules)
}

/// The built-in heading words (`Experience`, `Work History`, `Education`...).
pub fn builtin_headings() -> Vec<HeadingWord> {
    tables::HEADINGS
        .iter()
        .map(|(w, s)| HeadingWord {
            word: (*w).to_string(),
            section: *s,
        })
        .collect()
}

/// Whether a short text reads as a place (`Portland, OR`, `Leeds, United Kingdom`, `Remote`);
/// the tracker reader's location column uses the same test.
pub(crate) fn looks_like_place(s: &str) -> bool {
    contact::is_place(s)
}

/// Lines read as entries of `kind` with the résumé's rules (a notes folder's education list
/// uses it): the entries, what could not be placed, coursework.
pub(crate) fn entries_from_lines(
    lines: &[String],
    kind: EntryKind,
    rules: &EffectiveRules,
    file: &str,
) -> (Vec<nv_core::FoundEntry>, Vec<String>, Vec<String>) {
    let shapes = DateShapes::new(&rules.date_formats);
    let vocab = skills::vocabulary(rules);
    let ctx = entries::Ctx {
        shapes: &shapes,
        vocab: &vocab,
        listed_skills: &[],
        file,
    };
    let r = entries::read_entries(lines, kind, &ctx);
    (r.entries, r.unplaced, r.coursework)
}

/// A skills label's category (`Languages` → Languages), when the label table names it.
pub(crate) fn skill_label_category(label: &str) -> Option<nv_core::SkillCategory> {
    let k = skills::label_key(label);
    tables::SKILL_LABELS
        .iter()
        .find(|(l, _)| *l == k || l.trim_end_matches('s') == k.trim_end_matches('s'))
        .map(|(_, c)| *c)
}

/// A skills line's items (see the résumé's skills lines).
pub(crate) fn skill_items(line: &str) -> Vec<String> {
    let (_, rest) = skills::split_label(line);
    skills::split_items(rest)
}

/// The built-in date shapes (`MMM YYYY`, `MM/YYYY`, `YYYY`...).
pub fn builtin_date_formats() -> Vec<String> {
    BUILTIN_DATE_FORMATS.iter().map(|s| s.to_string()).collect()
}

/// A heading's normal form: lower case, `&` as `and`, punctuation around it dropped,
/// letter-spaced words (`E X P E R I E N C E`) closed up.
fn heading_key(line: &str) -> String {
    let t = line.trim();
    // Letter-spaced: single letters separated by single spaces, words by wider gaps.
    let groups: Vec<&str> = t
        .split("  ")
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .collect();
    let spaced = !groups.is_empty()
        && groups.iter().all(|g| {
            let ws: Vec<&str> = g.split(' ').collect();
            ws.len() >= 2 && ws.iter().all(|w| w.chars().count() == 1)
        });
    let t: String = if spaced {
        groups
            .iter()
            .map(|g| g.split(' ').collect::<String>())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        t.to_string()
    };
    let t = t.to_lowercase().replace('&', " and ");
    let t: String = t
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '/' {
                c
            } else {
                ' '
            }
        })
        .collect();
    squash(&t)
}

/// The heading table in force, as normal forms.
fn heading_table(rules: &EffectiveRules) -> Vec<(String, ResumeSection)> {
    let words: Vec<HeadingWord> = if rules.resume_headings.is_empty() {
        builtin_headings()
    } else {
        rules.resume_headings.clone()
    };
    words
        .into_iter()
        .map(|h| (heading_key(&h.word), h.section))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

fn heading_of(line: &str, table: &[(String, ResumeSection)]) -> Option<ResumeSection> {
    let t = line.trim();
    if t.is_empty() || t.chars().count() > 60 || strip_bullet(t).is_some() {
        return None;
    }
    let key = heading_key(t);
    if key.split(' ').count() > 6 {
        return None;
    }
    table.iter().find(|(k, _)| *k == key).map(|(_, s)| *s)
}

/// One section of the résumé.
struct Section {
    kind: Option<ResumeSection>,
    title: String,
    lines: Vec<String>,
}

/// Whether every piece of a line is a contact pattern, with at least one email, phone or link
/// (a contact line wherever it stands, such as a sidebar or a footer).
fn contact_line(line: &str) -> Option<Vec<Piece>> {
    let ps = contact::pieces(line);
    if ps.is_empty() {
        return None;
    }
    let cs: Vec<Piece> = ps.iter().map(|p| contact::classify(p)).collect();
    let strong = cs.iter().any(|c| {
        matches!(
            c,
            Piece::Email(_)
                | Piece::Phone(_)
                | Piece::LinkedIn(_)
                | Piece::GitHub(_)
                | Piece::Website(_)
        )
    });
    let all = cs.iter().all(|c| !matches!(c, Piece::Other(_)));
    (strong && all).then_some(cs)
}

struct Facts {
    out: Vec<FoundFact>,
}

impl Facts {
    /// A contact fact: the first value of each field.
    fn add(&mut self, field: &str, value: &str) {
        if !self.out.iter().any(|f| f.field == field) {
            self.add_from(field, value, "résumé, contact block");
        }
    }

    /// A fact that may have several values (`languages`), read under `from`.
    fn add_from(&mut self, field: &str, value: &str, from: &str) {
        let v = value.trim();
        if v.is_empty() || self.out.iter().any(|f| f.field == field && f.value == v) {
            return;
        }
        self.out.push(FoundFact {
            field: field.to_string(),
            value: v.to_string(),
            from: from.to_string(),
        });
    }

    fn piece(&mut self, p: &Piece) {
        match p {
            Piece::Email(v) => self.add("email", v),
            Piece::Phone(v) => self.add("phone", v),
            Piece::LinkedIn(v) => self.add("linkedin", v),
            Piece::GitHub(v) => self.add("github", v),
            Piece::Website(v) => self.add("website", v),
            Piece::Place(v) => self.add("location", v),
            Piece::Other(_) => {}
        }
    }
}

/// Read a résumé's text, already extracted (in text order). The pure part of [`read`], and
/// what the corpus tests drive.
pub fn read_text(
    text: &str,
    file_name: &str,
    rules: &EffectiveRules,
) -> Result<ImportBatch, ImportError> {
    let table = heading_table(rules);
    let shapes = DateShapes::new(&rules.date_formats);
    let vocab = skills::vocabulary(rules);
    let lines: Vec<String> = text.lines().take(MAX_LINES).map(plain_line).collect();
    let content_lines = lines.iter().filter(|l| !l.trim().is_empty()).count();

    // Sections, by heading.
    let mut sections: Vec<Section> = vec![Section {
        kind: None,
        title: String::new(),
        lines: Vec::new(),
    }];
    let mut headings = 0usize;
    for line in &lines {
        if let Some(kind) = heading_of(line, &table) {
            headings += 1;
            sections.push(Section {
                kind: Some(kind),
                title: line.trim().to_string(),
                lines: Vec::new(),
            });
            continue;
        }
        // `Skills: Rust, Go` on one line opens the section and is its first line.
        if let Some((head, rest)) = line.split_once(':')
            && !rest.trim().is_empty()
            && let Some(kind) = heading_of(head, &table)
            && matches!(kind, ResumeSection::Skills | ResumeSection::Certifications)
            && sections.last().and_then(|s| s.kind) != Some(ResumeSection::Skills)
        {
            headings += 1;
            sections.push(Section {
                kind: Some(kind),
                title: head.trim().to_string(),
                lines: vec![rest.trim().to_string()],
            });
            continue;
        }
        if let Some(s) = sections.last_mut() {
            s.lines.push(line.clone());
        }
    }

    let mut facts = Facts { out: Vec::new() };
    let mut unplaced: Vec<String> = Vec::new();
    let mut not_imported: Vec<Skipped> = Vec::new();
    let mut found_skills: Vec<(String, Option<nv_core::SkillCategory>)> = Vec::new();

    // The skills lines first: their items are also looked for in the entries.
    for s in &sections {
        if s.kind == Some(ResumeSection::Skills) {
            let r = skills::read_skills(&s.lines);
            for (n, c) in r.skills {
                if !found_skills.iter().any(|(x, _)| x.eq_ignore_ascii_case(&n)) {
                    found_skills.push((n, c));
                }
            }
            for l in r.languages {
                facts.add_from("languages", &l, &format!("résumé, {}", s.title.trim()));
            }
            for c in r.certifications {
                not_imported.push(Skipped {
                    what: format!("a certification under {}: {c}", s.title.trim()),
                    why: "the bank has no place for certifications yet".into(),
                });
            }
            unplaced.extend(r.unplaced);
        }
    }
    let listed: Vec<String> = found_skills
        .iter()
        .map(|(n, _)| n.clone())
        .filter(|n| n.chars().count() >= 2)
        .collect();

    let ctx = entries::Ctx {
        shapes: &shapes,
        vocab: &vocab,
        listed_skills: &listed,
        file: file_name,
    };
    let mut found_entries = Vec::new();
    let mut coursework: Vec<String> = Vec::new();
    let mut name_found = false;

    for (si, s) in sections.iter().enumerate() {
        // Contact lines wherever they stand.
        let mut rest: Vec<String> = Vec::with_capacity(s.lines.len());
        for line in &s.lines {
            if s.kind != Some(ResumeSection::Skills)
                && let Some(cs) = contact_line(line)
            {
                for c in &cs {
                    facts.piece(c);
                }
                // The line's place stays as a break (a paragraph ends there).
                rest.push(String::new());
                continue;
            }
            rest.push(line.clone());
        }
        match s.kind {
            None | Some(ResumeSection::Contact) => {
                for line in &rest {
                    let t = line.trim();
                    if t.is_empty() {
                        continue;
                    }
                    let ps = contact::pieces(t);
                    let mut left: Vec<String> = Vec::new();
                    for (pi, p) in ps.iter().enumerate() {
                        let c = contact::classify(p);
                        match c {
                            Piece::Other(o) => {
                                // The name: the first name-like piece at the top.
                                let candidate = o.split(',').next().unwrap_or("").trim();
                                if !name_found
                                    && si == 0
                                    && pi == 0
                                    && contact::is_name(candidate)
                                    && heading_of(candidate, &table).is_none()
                                {
                                    facts.add("name", candidate);
                                    name_found = true;
                                    let creds =
                                        o[candidate.len()..].trim_start_matches([',', ' ']).trim();
                                    if !creds.is_empty() {
                                        left.push(creds.to_string());
                                    }
                                } else {
                                    left.push(o);
                                }
                            }
                            other => facts.piece(&other),
                        }
                    }
                    // What is left goes back as read: the line, or the one piece left of it.
                    match left.len() {
                        0 => {}
                        1 => unplaced.push(left.remove(0)),
                        _ => unplaced.push(t.to_string()),
                    }
                }
            }
            Some(ResumeSection::Summary) => {
                // One `selfIntro` per paragraph, in order (a blank line ends one).
                let mut para: Vec<String> = Vec::new();
                for l in rest.iter().chain(std::iter::once(&String::new())) {
                    let t = l.trim();
                    let t = strip_bullet(t).unwrap_or(t);
                    if !t.is_empty() {
                        para.push(t.to_string());
                        continue;
                    }
                    if !para.is_empty() {
                        facts.out.push(FoundFact {
                            field: "selfIntro".into(),
                            value: squash(&para.join(" ")),
                            from: format!("résumé, {}", s.title.trim()),
                        });
                        para.clear();
                    }
                }
            }
            Some(
                k
                @ (ResumeSection::Experience | ResumeSection::Projects | ResumeSection::Education),
            ) => {
                let kind = match k {
                    ResumeSection::Experience => EntryKind::Job,
                    ResumeSection::Projects => EntryKind::Project,
                    _ => EntryKind::Education,
                };
                let r = entries::read_entries(&rest, kind, &ctx);
                unplaced.extend(r.unplaced);
                coursework.extend(r.coursework);
                found_entries.extend(r.entries);
            }
            Some(ResumeSection::Skills) => {}
            Some(ResumeSection::Languages) => {
                for line in &rest {
                    let t = line.trim();
                    if t.is_empty() {
                        continue;
                    }
                    let t = strip_bullet(t).unwrap_or(t);
                    let from = format!("résumé, {}", s.title.trim());
                    let (label, items) = skills::split_label(t);
                    if label.is_some() {
                        facts.add_from("languages", t, &from);
                    } else {
                        for i in skills::split_items(items) {
                            facts.add_from("languages", &i, &from);
                        }
                    }
                }
            }
            Some(k @ (ResumeSection::Certifications | ResumeSection::Other)) => {
                for line in &rest {
                    let t = line.trim();
                    if t.is_empty() {
                        continue;
                    }
                    let t = strip_bullet(t).unwrap_or(t);
                    let what: String = t.chars().take(160).collect();
                    not_imported.push(Skipped {
                        what: format!("a line under {}: {what}", s.title.trim()),
                        why: if k == ResumeSection::Certifications {
                            "the bank has no place for certifications yet".into()
                        } else {
                            "not a section the bank keeps".into()
                        },
                    });
                }
            }
        }
    }
    for c in coursework {
        facts.out.push(FoundFact {
            field: "coursework".into(),
            value: c,
            from: "résumé, education".into(),
        });
    }

    // Skills: the skills lines, then what the entries showed.
    let mut skills_out: Vec<FoundSkill> = found_skills
        .into_iter()
        .map(|(name, cat)| FoundSkill {
            category: cat.or_else(|| lexicon::category_of(&name)),
            seen_in: vec!["résumé".into()],
            name,
            ..FoundSkill::default()
        })
        .collect();
    for e in &found_entries {
        for s in &e.skills {
            let place = if e.name.is_empty() {
                "résumé"
            } else {
                e.name.as_str()
            };
            match skills_out
                .iter_mut()
                .find(|k| k.name.eq_ignore_ascii_case(s))
            {
                Some(k) => {
                    if !k.seen_in.iter().any(|x| x == place) {
                        k.seen_in.push(place.to_string());
                    }
                }
                None => skills_out.push(FoundSkill {
                    name: s.clone(),
                    category: lexicon::category_of(s),
                    seen_in: vec![place.to_string()],
                    ..FoundSkill::default()
                }),
            }
        }
    }

    let score = self_score(
        headings,
        content_lines,
        &unplaced,
        &found_entries,
        &facts.out,
    );
    sort_facts(&mut facts.out);
    Ok(ImportBatch {
        source: ImportSource::Resume {
            file: file_name.to_string(),
        },
        identity: facts.out,
        entries: found_entries,
        skills: skills_out,
        not_imported,
        reader: ReaderReport {
            reader: "resume".into(),
            score,
            unplaced,
            poor: false,
        },
        ..ImportBatch::default()
    })
}

/// Facts in a fixed order (stable within a field): who, how to reach them, then the rest.
pub(crate) fn sort_facts(facts: &mut [FoundFact]) {
    const ORDER: &[&str] = &[
        "name",
        "email",
        "phone",
        "location",
        "linkedin",
        "github",
        "website",
        "selfIntro",
        "languages",
        "coursework",
    ];
    facts.sort_by_key(|f| {
        ORDER
            .iter()
            .position(|o| *o == f.field)
            .unwrap_or(ORDER.len())
    });
}

/// The reader's score of its own result: sections found, an entry with dates for every job
/// and school, a name and a way to reach the person, nothing left over.
fn self_score(
    headings: usize,
    content_lines: usize,
    unplaced: &[String],
    entries: &[nv_core::FoundEntry],
    identity: &[FoundFact],
) -> u8 {
    if content_lines == 0 {
        return 0;
    }
    let mut score: f64 = 100.0;
    if headings == 0 {
        score -= 45.0;
    }
    if entries.is_empty() {
        score -= 35.0;
    } else {
        let dated: Vec<&nv_core::FoundEntry> = entries
            .iter()
            .filter(|e| e.kind != EntryKind::Project)
            .collect();
        if !dated.is_empty() {
            let undated = dated.iter().filter(|e| e.dates.is_empty()).count() as f64;
            score -= 25.0 * undated / dated.len() as f64;
        }
        let weak = entries.iter().filter(|e| e.confidence < 60).count() as f64;
        score -= 20.0 * weak / entries.len() as f64;
    }
    let left = unplaced.len() as f64 / content_lines as f64;
    score -= (left * 100.0).min(40.0);
    if !identity.iter().any(|f| f.field == "name") {
        score -= 5.0;
    }
    if !identity
        .iter()
        .any(|f| f.field == "email" || f.field == "phone")
    {
        score -= 5.0;
    }
    score.clamp(0.0, 100.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings() {
        let t = heading_table(&EffectiveRules::default());
        assert_eq!(
            heading_of("WORK HISTORY", &t),
            Some(ResumeSection::Experience)
        );
        assert_eq!(
            heading_of("Technical Skills:", &t),
            Some(ResumeSection::Skills)
        );
        assert_eq!(
            heading_of("E X P E R I E N C E", &t),
            Some(ResumeSection::Experience)
        );
        assert_eq!(
            heading_of("Licenses & Certifications", &t),
            Some(ResumeSection::Certifications)
        );
        assert_eq!(
            heading_of("== Selected Projects ==", &t),
            Some(ResumeSection::Projects)
        );
        assert_eq!(
            heading_of("Berufserfahrung", &t),
            Some(ResumeSection::Experience)
        );
        assert_eq!(heading_of("• Skills", &t), None);
        assert_eq!(heading_of("Experience with Rust", &t), None);
    }

    #[test]
    fn user_headings_replace_the_table() {
        let rules = EffectiveRules {
            resume_headings: vec![HeadingWord {
                word: "Where I worked".into(),
                section: ResumeSection::Experience,
            }],
            ..EffectiveRules::default()
        };
        let t = heading_table(&rules);
        assert_eq!(
            heading_of("Where I Worked", &t),
            Some(ResumeSection::Experience)
        );
        assert_eq!(heading_of("Experience", &t), None);
    }

    #[test]
    fn nothing_to_read_scores_zero() {
        let b = read_text("", "a.txt", &EffectiveRules::default()).unwrap();
        assert_eq!(b.reader.score, 0);
        assert!(!builtin_headings().is_empty() && !builtin_date_formats().is_empty());
    }
}
