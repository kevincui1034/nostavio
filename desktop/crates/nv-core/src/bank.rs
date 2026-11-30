//! Bank maintenance (port of `bank.ts`): seed themes from notes, harvest approved bullets back.
//!
//! The bank is the deterministic layer's memory: every note gets a theme so the matcher works
//! from the first posting, and every bullet that shipped in an approved version is banked with
//! the keywords it covered, so repeat contexts get cheaper over time.

use crate::lexicon::category_of;
use crate::text::{covered, hits, norm};
use crate::types::{
    AliasTable, Bank, BankBullet, ProjectNote, ResumeVersion, SkillCategory, Theme,
};

fn plain(s: &str) -> String {
    s.replace("**", "")
}

fn uniq(xs: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in xs {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// A starter theme for a note: its tech, skills and domains as triggers.
pub fn theme_for_note(note: &ProjectNote) -> Theme {
    Theme {
        id: note.id.clone(),
        triggers: uniq(
            note.tech
                .iter()
                .chain(&note.skills)
                .chain(&note.domains)
                .map(|t| t.trim().to_lowercase())
                .filter(|t| !t.is_empty()),
        ),
        anchor: if note.summary.trim().is_empty() {
            format!("{}: {}", note.name, note.role)
        } else {
            note.summary.clone()
        },
        projects: vec![note.id.clone()],
    }
}

/// Add a theme and banked bullets for every note not yet in the bank. Idempotent.
///
/// A note's theme is upserted (triggers and projects merged; hand-made themes, whose ids are
/// not note ids, are left alone), its tech becomes that theme's skills fragment by lexicon
/// category, and each verified bullet not yet banked (by id or by text) is banked with
/// `source = "import"` and the keywords its text covers. `(verify)` bullets are never banked.
pub fn seed_bank(bank: &Bank, notes: &[ProjectNote]) -> Bank {
    let mut next = bank.clone();
    for note in notes {
        let theme = theme_for_note(note);
        if !theme.triggers.is_empty() {
            if let Some(t) = next.themes.iter_mut().find(|t| t.id == theme.id) {
                t.triggers = uniq(t.triggers.iter().cloned().chain(theme.triggers.clone()));
                t.projects = uniq(t.projects.iter().cloned().chain([note.id.clone()]));
            } else {
                next.themes.push(theme.clone());
            }
            let frag = next.skills.entry(theme.id.clone()).or_default();
            for t in &note.tech {
                let cat = category_of(t).unwrap_or(SkillCategory::ToolsPlatforms);
                let items = frag.entry(cat.label().to_string()).or_default();
                if !items.iter().any(|i| i.eq_ignore_ascii_case(t)) {
                    items.push(t.clone());
                }
            }
        }
        let aliases = AliasTable::builtin();
        for b in note.bullets.iter().filter(|b| b.verified) {
            let key = norm(&plain(&b.text));
            let known = next
                .bullets
                .iter()
                .any(|x| x.id == b.id || norm(&plain(&x.text)) == key);
            if known || key.trim().is_empty() {
                continue;
            }
            let themes = themes_for(&next, &note.id, &key);
            let keywords: Vec<String> = note
                .tech
                .iter()
                .chain(&note.skills)
                .filter(|k| covered(k, &key, &aliases))
                .cloned()
                .collect();
            next.bullets.push(BankBullet {
                id: b.id.clone(),
                project: note.id.clone(),
                themes,
                text: b.text.clone(),
                source: "import".into(),
                template: String::new(),
                keywords: uniq(keywords),
            });
        }
    }
    next
}

/// Themes a bullet belongs to: those naming its note as a project, or whose triggers it hits.
fn themes_for(bank: &Bank, note_id: &str, key: &str) -> Vec<String> {
    bank.themes
        .iter()
        .filter(|t| {
            t.projects.iter().any(|p| p == note_id) || t.triggers.iter().any(|tr| hits(key, tr))
        })
        .map(|t| t.id.clone())
        .collect()
}

/// Remove a note's themes, bullets and cover points.
///
/// The note leaves every theme's projects; a theme left with no projects (or the note's own
/// theme) goes, and its id leaves bullets and cover points. Cover points sourced from the note,
/// or left with no theme, go too.
pub fn remove_note(bank: &Bank, note_id: &str) -> Bank {
    let mut next = bank.clone();
    let mut gone: Vec<String> = Vec::new();
    next.themes = next
        .themes
        .into_iter()
        .filter_map(|mut t| {
            t.projects.retain(|p| p != note_id);
            if t.id == note_id || t.projects.is_empty() {
                gone.push(t.id);
                None
            } else {
                Some(t)
            }
        })
        .collect();
    next.bullets.retain(|b| b.project != note_id);
    for b in &mut next.bullets {
        b.themes.retain(|t| !gone.contains(t));
    }
    next.cover = next
        .cover
        .into_iter()
        .filter(|c| c.source != note_id)
        .filter_map(|mut c| {
            let had = !c.themes.is_empty();
            c.themes.retain(|t| !gone.contains(t));
            (!had || !c.themes.is_empty()).then_some(c)
        })
        .collect();
    for id in &gone {
        next.skills.remove(id);
    }
    next.skills.remove(note_id);
    next
}

/// Save an approved version's bullets back into the bank with the keywords they cover, so the
/// same gap is never paid for twice. Returns the new bank and the ids of bullets added.
///
/// A bullet already banked (by `bank_id`, or by its text) is not added again, but learns the
/// version's covered keywords its text contains.
pub fn harvest(bank: &Bank, version: &ResumeVersion) -> (Bank, Vec<String>) {
    let mut next = bank.clone();
    let mut added = Vec::new();
    let aliases = AliasTable::builtin();
    let entries = version.doc.experience.iter().chain(&version.doc.projects);
    for entry in entries {
        for b in &entry.bullets {
            let key = norm(&plain(&b.text));
            if key.trim().is_empty() {
                continue;
            }
            let kws: Vec<String> = version
                .covered
                .iter()
                .filter(|k| covered(k, &key, &aliases))
                .cloned()
                .collect();
            let existing = next.bullets.iter_mut().find(|x| {
                b.bank_id.as_deref() == Some(x.id.as_str()) || norm(&plain(&x.text)) == key
            });
            if let Some(x) = existing {
                for k in kws {
                    if !x.keywords.iter().any(|e| e.eq_ignore_ascii_case(&k)) {
                        x.keywords.push(k);
                    }
                }
                continue;
            }
            if b.bank_id.is_some() {
                // Points at a bank bullet that no longer exists: nothing to grow, nothing new.
                continue;
            }
            let note_id = if b.note_id.is_empty() {
                entry.note_id.as_str()
            } else {
                b.note_id.as_str()
            };
            let themes = themes_for(&next, note_id, &key);
            let words: String = plain(&b.text)
                .split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join("-")
                .to_lowercase()
                .chars()
                .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
                .collect();
            let base = format!("{note_id}-{words}");
            let mut id = base.clone();
            let mut n = 2;
            while next.bullets.iter().any(|x| x.id == id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            next.bullets.push(BankBullet {
                id: id.clone(),
                project: note_id.to_string(),
                themes,
                text: b.text.clone(),
                source: version.id.clone(),
                template: version.template.clone(),
                keywords: kws,
            });
            added.push(id);
        }
    }
    (next, added)
}
