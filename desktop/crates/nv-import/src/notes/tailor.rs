//! The `resume-tailor` workspace layout, read by parsing (round 5 §3 A; rebuilt in the
//! correction round from the layout of a real workspace, structure only).
//!
//! Every `.md` file starts with a YAML front-matter block, which is read where it holds data
//! (a project note's) and skipped elsewhere. What each file gives:
//!
//! - `identity.md`. `## Contact`: `- **Label:** value` items; a value that starts with a bold
//!   run is that run, any other ends at the first sentence end followed by a capitalised word,
//!   and email, phone, link, date and address fields are read by their shape (the rest of the
//!   item is commentary, never imported). `## Education`: the composite `School / degree /
//!   dates / location` line (one entry; a label is never a name), the coursework pool; an
//!   instruction item is listed. `## Languages`: the table's language, spoken and written
//!   columns only. The self-introduction block quote. `## Experience entries`: the jobs table;
//!   its `Note` wiki link names the project note that holds the job's bullets. `## Application
//!   form answers` and the legal table: the bold value of each answer (a salary's bold range,
//!   a how-you-heard arrow order, a `<country> citizen` value's country). The sub-sections
//!   field of study (bold names, then the comma list), location preference (bold places, then
//!   parenthesised lists), the permit paragraph (`Not applicable` for both permits), the
//!   self-assessment rules (read exactly or listed). Instructions are listed, never imported.
//! - `bank.md`: the first JSON block: `bullets[].tex` (résumé-ready, confirmed, with their
//!   project key and themes), `cover[].skeleton`, `skills` (theme → category → names). LaTeX
//!   is made plain ([`plain_latex`]; `\textbf{x}` is the app's `**x**`).
//! - `projects/<key>.md` (`_template.md` and other `_` files skipped): the front matter's
//!   `role`, `period` (ISO dates shown as months), `tech` and `skills` (a flow list; each item
//!   without its version and parenthesised detail; a name the vocabulary does not know is a
//!   proposed skill), `repo` / `live` (kept only when URL- or domain-shaped). The body's
//!   `Resume bullets` section gives confirmed bullets; `Accomplishments` and other free
//!   sections give PROPOSED bullets (raw material: only items of one or two sentences, at most
//!   320 characters after a leading bold label; longer items are counted as working notes);
//!   `Context`, `What I built`, `Stack`, `Open questions` and `Evidence` never give bullets.
//!   Display name: a title field, else the `#` heading made readable.
//! - `applications.md`'s JSON block and `applications.csv`: one list, merged by id (the JSON
//!   wins, never doubled); `drafted` rows are not applications (counted, skipped).
//! - `voice.md`: kept as written.
//!
//! A bullet the bank and a note's `Resume bullets` both hold is one bullet, the bank's (with
//! its themes). Anything not understood is listed in `not_imported` with its file name; free
//! prose and instructions never lower the score.

use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use nv_core::{
    AnswerKind, BulletOrigin, EffectiveRules, EntryKind, FoundAnswer, FoundApplication,
    FoundBullet, FoundEntry, FoundFact, FoundSkill, ImportBatch, ReaderReport, SkillCategory,
    Skipped, lexicon,
    merge::{bullet_key, name_key},
};
use regex::Regex;
use serde_json::Value;

use super::md::{
    bold_runs, fenced_blocks, flow_list, front_matter, inline_keep_bold, key_value, leading_bold,
    list_item, list_items, plain_inline, plain_latex, sections,
};
use super::{Found, TAILOR_FILES, list, read_file};
use crate::dates::{DayRead, read_day};
use crate::table::{Cell, csv_sheet, markdown_tables};
use crate::{ImportError, Limits, applications, resume};

/// The longest working note offered as a bullet (after a leading bold label), in characters.
pub const BULLET_MAX_CHARS: usize = 320;
/// The most sentences a working note offered as a bullet may have.
pub const BULLET_MAX_SENTENCES: usize = 2;

/// An entry and the keys bank bullets and wiki links may name it by.
struct Keyed {
    entry: FoundEntry,
    keys: Vec<String>,
}

#[derive(Default)]
struct Out {
    identity: Vec<FoundFact>,
    entries: Vec<Keyed>,
    skills: Vec<FoundSkill>,
    applications: Vec<FoundApplication>,
    answers: Vec<FoundAnswer>,
    cover_points: Vec<String>,
    voice: Option<String>,
    skipped: Vec<Skipped>,
    unplaced: Vec<String>,
    /// Core files missing or unreadable (identity, bank).
    missing_core: usize,
    /// Data blocks that did not parse (a JSON block).
    broken: usize,
    drafts: u32,
    /// Items of a project note's `tech:` / `skills:` list that are phrases or lists, not
    /// skill names (`nv_core::skills::skill_shaped`).
    phrases: usize,
}

impl Out {
    fn fact(&mut self, field: &str, value: &str, from: &str) {
        let v = value.trim();
        if v.is_empty()
            || self
                .identity
                .iter()
                .any(|f| f.field == field && f.value == v)
        {
            return;
        }
        self.identity.push(FoundFact {
            field: field.into(),
            value: v.into(),
            from: from.into(),
        });
    }

    fn skip(&mut self, what: impl Into<String>, why: impl Into<String>) {
        self.skipped.push(Skipped {
            what: what.into(),
            why: why.into(),
        });
    }

    fn skill(&mut self, name: &str, category: Option<SkillCategory>, seen: &str, proposed: bool) {
        let n = name.trim();
        if n.is_empty() {
            return;
        }
        match self
            .skills
            .iter_mut()
            .find(|s| s.name.eq_ignore_ascii_case(n))
        {
            Some(s) => {
                if !s.seen_in.iter().any(|x| x == seen) {
                    s.seen_in.push(seen.into());
                }
                s.proposed &= proposed;
            }
            None => self.skills.push(FoundSkill {
                name: n.into(),
                category: category.or_else(|| lexicon::category_of(n)),
                seen_in: vec![seen.into()],
                proposed,
            }),
        }
    }
}

fn find<'a>(entries: &'a [Found], name: &str) -> Option<&'a Found> {
    entries.iter().find(|e| e.name.eq_ignore_ascii_case(name))
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// Where an ASCII `needle` first occurs in `hay`, ignoring ASCII case (a byte index that is
/// always a character boundary of `hay`).
fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    hay.char_indices().map(|(i, _)| i).find(|i| {
        hay.get(*i..*i + needle.len())
            .is_some_and(|w| w.eq_ignore_ascii_case(needle))
    })
}

fn has_content(lines: &[String]) -> bool {
    lines.iter().any(|l| !l.trim().is_empty())
}

/// A table's column for a field, by header words.
fn column(headers: &[String], words: &[&str]) -> Option<usize> {
    headers.iter().position(|h| {
        let h = lower(&plain_inline(h));
        words
            .iter()
            .any(|w| h == *w || h.split_whitespace().any(|x| x == *w))
    })
}

/// A cell as written (`None`: no such column).
fn raw(row: &[String], c: Option<usize>) -> &str {
    c.and_then(|c| row.get(c)).map_or("", |s| s.as_str())
}

fn cell(row: &[String], c: Option<usize>) -> String {
    plain_inline(raw(row, c))
}

/// A blank cell (`—`, `-`, `n/a`).
fn blank(s: &str) -> bool {
    matches!(
        s.trim().to_lowercase().as_str(),
        "" | "-" | "–" | "—" | "n/a" | "na" | "none"
    )
}

// ---------------------------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------------------------

static LINK: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:https?://[^\s/$.?#][^\s]*|www\.[^\s]+|[a-z0-9][a-z0-9\-]*(?:\.[a-z0-9\-]+)*\.[a-z]{2,}(?:/[^\s]*)?)$").ok()
});
static EMAIL: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)[a-z0-9._%+\-]+@[a-z0-9.\-]+\.[a-z]{2,}").ok());
static PHONE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\+?\(?\d[\d\s().\-]{6,}\d").ok());
static DATE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*\.? \d{1,2},? \d{4}\b|\b\d{1,2} (?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*\.? \d{4}\b|\b\d{4}-\d{2}-\d{2}\b").ok()
});
static SHORT_RANGE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^([A-Za-z]{3,9}\.?)\s*[–—-]\s*([A-Za-z]{3,9}\.?)\s+(\d{4})$").ok()
});

/// A value that is one link: a URL or a bare domain (`github.com/x/y`, `harborline.example`),
/// with nothing else in it. `None` for prose, a local path, an em dash.
pub fn link_shaped(v: &str) -> Option<String> {
    let t = plain_inline(v);
    let t = t
        .trim()
        .trim_start_matches('<')
        .trim_end_matches(['>', '.', ',', ';']);
    if t.is_empty() || t.split_whitespace().count() != 1 {
        return None;
    }
    LINK.as_ref()
        .is_some_and(|r| r.is_match(t))
        .then(|| t.to_string())
}

/// Where a sentence ends: a `.`, `!` or `?` followed by a space and a capital letter.
fn sentence_ends(s: &str) -> Vec<usize> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut out = Vec::new();
    for (k, (i, c)) in chars.iter().enumerate() {
        if !matches!(c, '.' | '!' | '?') {
            continue;
        }
        let mut n = k + 1;
        let mut spaced = false;
        while let Some((_, w)) = chars.get(n) {
            if w.is_whitespace() {
                spaced = true;
                n += 1;
            } else {
                break;
            }
        }
        if spaced && chars.get(n).is_some_and(|(_, w)| w.is_uppercase()) {
            out.push(*i);
        }
    }
    out
}

/// The first sentence of a value (`Halifax, NS. Open to remote` → `Halifax, NS`), its end
/// mark off.
fn first_sentence(s: &str) -> String {
    let t = s.trim();
    let cut = sentence_ends(t).first().copied().unwrap_or(t.len());
    t[..cut]
        .trim()
        .trim_end_matches(['.', ';', ':'])
        .trim()
        .to_string()
}

/// How many sentences a text has.
fn sentence_count(s: &str) -> usize {
    let t = s.trim();
    if t.is_empty() {
        0
    } else {
        sentence_ends(t).len() + 1
    }
}

/// A value: its leading bold run when it starts with one (the rest is commentary), else its
/// first sentence.
fn value_of(raw: &str) -> String {
    match leading_bold(raw) {
        Some((b, _)) => plain_inline(&b)
            .trim()
            .trim_end_matches(['.', ';', ':'])
            .to_string(),
        None => first_sentence(&plain_inline(raw)),
    }
}

/// `**Label:** value`, `**Label** (note): value`, `**Label**: value`, `Label: value` as
/// `(label, value as written)`.
fn labelled(item: &str) -> Option<(String, String)> {
    if let Some((b, rest)) = leading_bold(item) {
        if let Some(label) = b.strip_suffix(':') {
            return Some((plain_inline(label).trim().to_string(), rest));
        }
        let mut rest = rest.trim_start();
        if rest.starts_with('(') {
            let mut depth = 0;
            let mut end = None;
            for (i, c) in rest.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(i + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            rest = rest[end?..].trim_start();
        }
        let value = rest.strip_prefix(':')?;
        return Some((
            plain_inline(&b).trim().to_string(),
            value.trim().to_string(),
        ));
    }
    let (k, v) = key_value(item)?;
    Some((k, v))
}

/// Dates as shown: `May – Aug 2025` → `May 2025 – Aug 2025`, `Sep 2015 to May 2019` →
/// `Sep 2015 – May 2019`; anything else as written.
fn display_dates(s: &str) -> String {
    let t = plain_inline(s).trim().replace(" to ", " – ");
    if let Some(c) = SHORT_RANGE.as_ref().and_then(|r| r.captures(&t)) {
        return format!("{} {} – {} {}", &c[1], &c[3], &c[2], &c[3]);
    }
    t
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `2026-06-05` or `2026-06` as `Jun 2026`.
fn month_year(s: &str) -> Option<String> {
    let t = s.trim();
    let b = t.as_bytes();
    if !(b.len() == 7 || b.len() == 10) || b[4] != b'-' {
        return None;
    }
    let y: u32 = t.get(..4)?.parse().ok()?;
    let m: usize = t.get(5..7)?.parse().ok()?;
    if b.len() == 10 && (b[7] != b'-' || t.get(8..)?.parse::<u32>().is_err()) {
        return None;
    }
    let name = MONTHS.get(m.checked_sub(1)?)?;
    (1900..=2100).contains(&y).then(|| format!("{name} {y}"))
}

/// A project note's `period` as shown: ISO dates as months and years (`2026-06-05 –
/// 2026-06-06` → `Jun 2026`), free text as written.
pub fn period_display(s: &str) -> String {
    let t = s.trim().trim_matches(['"', '\'']);
    let parts: Vec<&str> = t
        .split(['–', '—'])
        .flat_map(|p| p.split(" to "))
        .flat_map(|p| p.split(" - "))
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let shown: Vec<Option<String>> = parts
        .iter()
        .map(|p| {
            if matches!(lower(p).as_str(), "present" | "now" | "ongoing" | "current") {
                Some("Present".to_string())
            } else {
                month_year(p)
            }
        })
        .collect();
    if parts.is_empty() || shown.iter().any(Option::is_none) {
        return display_dates(t);
    }
    let shown: Vec<String> = shown.into_iter().flatten().collect();
    match shown.as_slice() {
        [one] => one.clone(),
        [a, b] if a == b => a.clone(),
        [a, b] => format!("{a} – {b}"),
        _ => display_dates(t),
    }
}

/// A heading or file key made readable: as written when it has capitals already, else
/// hyphens and underscores as spaces and each word capitalised, unless the bank's bullets
/// spell it (`quaynote-ios` → `QuayNote iOS`).
pub fn readable_name(raw: &str, brands: &HashMap<String, String>) -> String {
    let t = plain_inline(raw);
    if t.chars().any(char::is_uppercase) {
        return t;
    }
    t.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            brands.get(w).cloned().unwrap_or_else(|| {
                let mut c = w.chars();
                c.next().map_or_else(String::new, |f| {
                    f.to_uppercase().collect::<String>() + c.as_str()
                })
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A `tech:` item as a skill name: its parenthesised detail and a trailing version off
/// (`Next.js 16` → `Next.js`, `InsForge BaaS (Deno, Postgres)` → `InsForge BaaS`).
pub fn tech_name(item: &str) -> String {
    let t = item.trim();
    let t = t.find(" (").map_or(t, |i| &t[..i]).trim();
    let t = t.find('(').filter(|i| *i > 0).map_or(t, |i| &t[..i]).trim();
    let mut words: Vec<&str> = t.split_whitespace().collect();
    if words.len() > 1
        && words.last().is_some_and(|w| {
            let w = w.trim_start_matches(['v', 'V']);
            !w.is_empty()
                && w.chars().next().is_some_and(|c| c.is_ascii_digit())
                && w.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '+' || c == 'x')
        })
    {
        words.pop();
    }
    words.join(" ")
}

/// A name the vocabulary knows: a built-in skill term or spelling, or one of the user's skill
/// words or aliases.
fn known_skill(name: &str, rules: &EffectiveRules) -> bool {
    lexicon::is_skill_term(name)
        || rules
            .skill_words
            .iter()
            .any(|w| w.trim().eq_ignore_ascii_case(name))
        || rules.aliases.iter().any(|a| {
            a.alias.trim().eq_ignore_ascii_case(name) || a.skill.trim().eq_ignore_ascii_case(name)
        })
}

/// Comma items, with a final ` and ` / ` or ` split too (`A, B and C`).
fn comma_items(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in s.split([',', ';']) {
        for p in part.split(" and ").flat_map(|p| p.split(" or ")) {
            let p = p
                .trim()
                .trim_start_matches("and ")
                .trim_start_matches("or ")
                .trim_end_matches(['.', ':'])
                .trim();
            if !p.is_empty() {
                out.push(p.to_string());
            }
        }
    }
    out
}

/// A note's Markdown text with any LaTeX in it made plain (only when a backslash command is
/// there: a plain `$6` or `--` in Markdown stays as written).
fn note_text(s: &str) -> String {
    let t = inline_keep_bold(s);
    let latex = t
        .chars()
        .zip(t.chars().skip(1))
        .any(|(a, b)| a == '\\' && (b.is_ascii_alphabetic() || "%&$#_".contains(b)));
    if latex { plain_latex(&t) } else { t }
}

/// A working note that reads as a bullet: one or two sentences, at most
/// [`BULLET_MAX_CHARS`] after a leading bold label.
fn bullet_shaped(text: &str) -> bool {
    let measure = match leading_bold(text) {
        Some((_, rest)) if !rest.trim().is_empty() => rest,
        _ => text.to_string(),
    };
    let plain = measure.replace("**", "");
    let plain = plain.trim();
    !plain.is_empty()
        && plain.chars().count() <= BULLET_MAX_CHARS
        && sentence_count(plain) <= BULLET_MAX_SENTENCES
}

// ---------------------------------------------------------------------------------------------
// identity.md
// ---------------------------------------------------------------------------------------------

const ID: &str = "identity.md";

fn contact_field(key: &str) -> Option<&'static str> {
    let k = lower(key);
    let k = k.trim();
    Some(match k {
        "name" | "full name" | "legal name" => "name",
        "email" | "e-mail" | "mail" | "email address" => "email",
        "phone" | "mobile" | "tel" | "telephone" | "cell" | "phone number" => "phone",
        "location" | "city" | "based in" | "home" | "place" => "location",
        "linkedin" => "linkedin",
        "github" => "github",
        "website" | "site" | "portfolio" | "web" | "homepage" => "website",
        "address"
        | "mailing address"
        | "full mailing address"
        | "postal address"
        | "home address" => "address",
        "draft prefix" | "prefix" | "file prefix" => "prefix",
        // Self-identification: the review shows these as sensitive rows, never ticked by
        // default, written to the profile only when ticked.
        "gender" | "sex" | "gender identity" => "profile.gender",
        "ethnicity" | "race" | "race/ethnicity" | "race / ethnicity" | "ethnic origin" => {
            "profile.race"
        }
        "veteran" | "veteran status" | "protected veteran" => "profile.veteran",
        "disability" | "disability status" => "profile.disability",
        "date of birth" | "dob" | "birthday" | "birth date" | "birthdate" => "profile.dateOfBirth",
        _ => return None,
    })
}

/// One contact item (`label`, its value as written).
fn contact(label: &str, value: &str, out: &mut Out) {
    let Some(field) = contact_field(label) else {
        out.skip(format!("{ID}: {label}"), "not a contact field we read");
        return;
    };
    let plain = plain_inline(value);
    let by = |re: &LazyLock<Option<Regex>>| -> Option<String> {
        re.as_ref()
            .and_then(|r| r.find(&plain))
            .map(|m| m.as_str().trim().to_string())
    };
    let got: Option<String> = match field {
        "prefix" => {
            out.skip(
                format!("{ID}: {label}"),
                "a file-name prefix for drafts, not a contact field",
            );
            return;
        }
        "email" => by(&EMAIL),
        "phone" => by(&PHONE),
        "website" | "linkedin" | "github" => plain
            .split_whitespace()
            .find_map(link_shaped)
            .or_else(|| link_shaped(&first_sentence(&plain))),
        "profile.dateOfBirth" => by(&DATE).or_else(|| Some(value_of(value))),
        "address" => {
            address(&first_sentence(&plain), out);
            return;
        }
        _ => Some(value_of(value)),
    };
    match got.filter(|v| !v.is_empty()) {
        Some(v) => out.fact(field, &v, ID),
        None => out.skip(
            format!("{ID}: {label}"),
            format!("not read as a {}", field.trim_start_matches("profile.")),
        ),
    }
}

/// `<street>, <city>, <region> <postal code>[, <country>]` as the address's parts.
fn address(v: &str, out: &mut Out) {
    let parts: Vec<&str> = v.split(',').map(str::trim).collect();
    if parts.len() < 3 || parts.iter().any(|p| p.is_empty()) {
        out.skip(
            format!("{ID}: the mailing address"),
            "not read as street, city, region and postal code",
        );
        return;
    }
    let (region, postal) = match parts[2].split_once(' ') {
        Some((r, p)) => (r.trim(), p.trim()),
        None => (parts[2], ""),
    };
    out.fact("address.line1", parts[0], ID);
    out.fact("address.city", parts[1], ID);
    out.fact("address.region", region, ID);
    out.fact("address.postalCode", postal, ID);
    if let Some(c) = parts.get(3) {
        out.fact("address.country", c, ID);
    }
}

fn read_identity(text: &str, rules: &EffectiveRules, out: &mut Out) {
    let (_, body) = front_matter(text);
    let secs = sections(body);
    for s in &secs {
        let t = lower(&s.title);
        let section = format!("{ID}: the section \"{}\"", s.title);
        if s.level <= 1 {
            // The title's own section: `Key: value` lines (a plainer identity file), else an
            // introduction, never a fact.
            for line in s.lines.iter().filter(|l| list_item(l).is_none()) {
                if let Some((k, v)) = key_value(line)
                    && contact_field(&k).is_some()
                {
                    contact(&k, &v, out);
                }
            }
            for it in list_items(&s.lines) {
                if let Some((k, v)) = labelled(&it.text)
                    && contact_field(&k).is_some()
                {
                    contact(&k, &v, out);
                }
            }
            continue;
        }
        if t.contains("contact") || t.contains("personal") {
            for it in list_items(&s.lines) {
                match labelled(&it.text) {
                    Some((k, v)) => contact(&k, &v, out),
                    None => out.unplaced.push(plain_inline(&it.text)),
                }
            }
        } else if t.contains("education") {
            read_education(&s.lines, rules, out);
        } else if t.contains("self-introduction")
            || t.contains("introduction")
            || t.starts_with("intro")
        {
            let quote: Vec<String> = s
                .lines
                .iter()
                .filter_map(|l| l.trim_start().strip_prefix('>'))
                .map(|l| plain_inline(l.trim()))
                .filter(|l| !l.is_empty())
                .collect();
            if quote.is_empty() {
                out.skip(section, "no quoted line in it");
            } else {
                out.fact("selfIntro", &quote.join(" "), ID);
            }
        } else if t.contains("self-assessment") || t.contains("rating") || t.contains("rate your") {
            read_ratings(&s.lines, &section, out);
        } else if t.contains("experience")
            || t.contains("employment")
            || t.contains("work history")
            || t == "work"
            || t == "jobs"
        {
            read_experience(&s.lines, out);
        } else if t.contains("field of study") || t.contains("fields of study") {
            read_field_order(&s.lines, out);
        } else if t.contains("location") {
            read_location_order(&s.lines, &section, out);
        } else if t.contains("legal") || t.contains("conflict") || t.contains("screening") {
            read_answers(&s.lines, &s.title, out);
        } else if t.contains("sign") && (t.contains("portal") || t.contains(" in")) {
            out.skip(section, "instructions for the plugin, not data");
        } else if t.contains("language") {
            read_languages(&s.lines, out);
        } else if t.contains("answer") || t.contains("form") || t.contains("standing") {
            read_answers(&s.lines, &s.title, out);
        } else if t.contains("hear") {
            for it in list_items(&s.lines) {
                out.fact("profile.hearAboutOrder", &plain_inline(&it.text), ID);
            }
        } else if t.contains("centerpiece") {
            out.skip(section, "prose; the centerpiece is chosen in the bank");
        } else if has_content(&s.lines) {
            out.skip(section, "not a section this layout reads");
        }
    }
    for s in &secs {
        label_paragraphs(&s.lines, out);
    }
}

/// Paragraphs that open with a bold label: the permit questions (`Not applicable` for both
/// permits) and the consent box (never imported: a consent is the user's own).
fn label_paragraphs(lines: &[String], out: &mut Out) {
    for l in lines {
        let t = l.trim_start();
        if list_item(l).is_some() || t.starts_with('|') || !t.starts_with("**") {
            continue;
        }
        let Some((label, rest)) = leading_bold(t) else {
            continue;
        };
        let lab = lower(&label);
        if lab.contains("consent") {
            out.skip(
                format!("{ID}: {}", plain_inline(&label)),
                "a consent only you can give; never imported",
            );
        } else if lab.contains("permit") {
            let answer = bold_runs(&rest).into_iter().find_map(|r| {
                let p = plain_inline(&r);
                let cut = ["to both", "for both", "for each", "to each"]
                    .iter()
                    .find_map(|w| find_ci(&p, w))
                    .unwrap_or(p.len());
                let v = p[..cut].trim().trim_end_matches('.').trim().to_string();
                let lv = lower(&v);
                (lv.starts_with("not applicable") || lv == "yes" || lv == "no").then_some(v)
            });
            let Some(v) = answer else {
                out.skip(
                    format!("{ID}: {}", plain_inline(&label)),
                    "no answer in bold in it",
                );
                continue;
            };
            let work = lab.contains("work");
            let residence = lab.contains("residen");
            if work || !residence {
                out.fact("profile.workPermit", &v, ID);
            }
            if residence || !work {
                out.fact("profile.residencePermit", &v, ID);
            }
        }
    }
}

fn read_education(lines: &[String], rules: &EffectiveRules, out: &mut Out) {
    let mut plain_lines: Vec<String> = Vec::new();
    for it in list_items(lines) {
        let lab = labelled(&it.text);
        let l = lab.as_ref().map(|(k, _)| lower(k)).unwrap_or_default();
        match lab {
            Some((_, v)) if l.contains("school") || (l.contains("degree") && l.contains('/')) => {
                composite_education(&v, out)
            }
            Some((_, v)) if l.contains("coursework") || l.contains("courses") => {
                for c in comma_items(&plain_inline(&v)) {
                    out.fact("coursework", &c, ID);
                }
            }
            Some((k, _)) if l.contains("never") || l.contains("unless") || l.contains("do not") => {
                out.skip(
                    format!("{ID}: {k}"),
                    "an instruction for the writer, not a fact",
                )
            }
            Some((k, _)) if !l.is_empty() && l.split_whitespace().count() <= 3 => out.skip(
                format!("{ID}: education, {k}"),
                "not a part of an education entry we read",
            ),
            _ => {
                // An older shape: one school per item, its lines under it.
                plain_lines.push(plain_inline(&it.text));
                for c in &it.children {
                    plain_lines.push(format!("• {}", plain_inline(c)));
                }
                plain_lines.push(String::new());
            }
        }
    }
    if plain_lines.is_empty() {
        return;
    }
    let (entries, unplaced, coursework) =
        resume::entries_from_lines(&plain_lines, EntryKind::Education, rules, ID);
    for mut e in entries {
        for b in &mut e.bullets {
            b.origin = BulletOrigin::User;
        }
        let keys = vec![name_key(&e.name)];
        out.entries.push(Keyed { entry: e, keys });
    }
    out.unplaced.extend(unplaced);
    for c in coursework {
        out.fact("coursework", &c, ID);
    }
}

/// `<School> — <Degree>, <Field> — <Mon YYYY> to <Mon YYYY> — <City, ST>`: one entry.
fn composite_education(v: &str, out: &mut Out) {
    let text = plain_inline(v);
    let parts: Vec<String> = text
        .split(" — ")
        .flat_map(|p| p.split(" | "))
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    let has_year = |p: &str| {
        p.split(|c: char| !c.is_ascii_digit())
            .any(|w| w.len() == 4 && (w.starts_with("19") || w.starts_with("20")))
    };
    let Some(school) = parts.first().cloned() else {
        out.skip(format!("{ID}: the education line"), "no school in it");
        return;
    };
    let date_at = parts
        .iter()
        .skip(1)
        .position(|p| has_year(p))
        .map(|i| i + 1);
    let degree_part = parts
        .get(1)
        .filter(|_| date_at != Some(1))
        .cloned()
        .unwrap_or_default();
    let (degree, field) = match degree_part.split_once(", ") {
        Some((d, f)) => (d.trim().to_string(), f.trim().to_string()),
        None => (degree_part.trim().to_string(), String::new()),
    };
    let dates = date_at
        .and_then(|i| parts.get(i))
        .map(|d| display_dates(d))
        .unwrap_or_default();
    let location = date_at
        .and_then(|i| parts.get(i + 1))
        .cloned()
        .unwrap_or_default();
    let keys = vec![name_key(&school)];
    out.entries.push(Keyed {
        entry: FoundEntry {
            kind: EntryKind::Education,
            name: school,
            role: degree,
            summary: field,
            dates,
            location,
            confidence: if date_at.is_some() { 95 } else { 70 },
            ..FoundEntry::default()
        },
        keys,
    });
}

fn read_languages(lines: &[String], out: &mut Out) {
    let text = lines.join("\n");
    let tables = markdown_tables(&text);
    for table in &tables {
        let Some((head, rows)) = table.split_first() else {
            continue;
        };
        let lang = column(head, &["language", "languages"]).unwrap_or(0);
        let spoken = column(head, &["spoken", "speaking", "oral"]);
        let written = column(head, &["written", "writing", "reading"]);
        let level = column(head, &["level", "proficiency", "fluency"]);
        for r in rows {
            let name = cell(r, Some(lang));
            if name.is_empty() {
                continue;
            }
            let (s, w, l) = (cell(r, spoken), cell(r, written), cell(r, level));
            let v = match (s.is_empty(), w.is_empty()) {
                (false, false) => format!("{name} (spoken: {s}, written: {w})"),
                (false, true) => format!("{name} (spoken: {s})"),
                (true, false) => format!("{name} (written: {w})"),
                (true, true) if !l.is_empty() => format!("{name} ({l})"),
                _ => name,
            };
            out.fact("languages", &v, ID);
        }
    }
    if tables.is_empty() {
        for it in list_items(lines) {
            out.fact("languages", &plain_inline(&it.text), ID);
        }
    }
}

fn read_experience(lines: &[String], out: &mut Out) {
    let text = lines.join("\n");
    let tables = markdown_tables(&text);
    if tables.is_empty() && has_content(lines) {
        out.skip(format!("{ID}: the experience section"), "no table in it");
    }
    for table in tables {
        let Some((head, rows)) = table.split_first() else {
            continue;
        };
        let c_company = column(
            head,
            &["company", "employer", "organisation", "organization", "org"],
        );
        let c_title = column(head, &["title", "role", "position"]);
        let c_dates = column(head, &["dates", "date", "when", "period"]);
        let c_place = column(head, &["location", "where", "place", "city"]);
        let c_link = column(head, &["link", "url", "website", "site"]);
        let c_key = column(head, &["note", "notes", "key", "id", "slug", "project"]);
        for r in rows {
            let name = cell(r, c_company);
            let mut role = cell(r, c_title);
            if name.is_empty() && role.is_empty() {
                continue;
            }
            // `Role (official title)`: the role; the note is listed.
            if let Some(i) = role.find(" (")
                && role.ends_with(')')
            {
                out.skip(
                    format!("{ID}: {name}: \"{}\"", &role[i + 1..]),
                    "a note on the title; the role is read without it",
                );
                role = role[..i].trim().to_string();
            }
            let link_raw = cell(r, c_link);
            let link = if blank(&link_raw) {
                String::new()
            } else {
                match link_shaped(&link_raw) {
                    Some(l) => l,
                    None => {
                        out.skip(
                            format!("{ID}: {name}: the link {link_raw:?}"),
                            "not a link (a URL or a domain)",
                        );
                        String::new()
                    }
                }
            };
            let mut keys = vec![name_key(&name)];
            let k = raw(r, c_key);
            let k = match (k.find("[["), k.find("]]")) {
                (Some(a), Some(b)) if b > a => k[a + 2..b].to_string(),
                _ => plain_inline(k),
            };
            if !blank(&k) {
                keys.push(name_key(&k));
            }
            out.entries.push(Keyed {
                entry: FoundEntry {
                    kind: EntryKind::Job,
                    name,
                    role,
                    dates: display_dates(&cell(r, c_dates)),
                    location: cell(r, c_place),
                    link,
                    confidence: 90,
                    ..FoundEntry::default()
                },
                keys,
            });
        }
    }
}

/// The country a `US citizen.` / `Citizen of Canada.` answer names, when it is a country.
fn citizen_country(v: &str) -> Option<String> {
    let t = v.trim().trim_end_matches('.').trim();
    const OF: &str = "citizen of ";
    const SUFFIX: &str = " citizen";
    let c = if find_ci(t, OF) == Some(0) {
        t.get(OF.len()..)?
    } else if t.len() > SUFFIX.len()
        && t.get(t.len() - SUFFIX.len()..)
            .is_some_and(|w| w.eq_ignore_ascii_case(SUFFIX))
    {
        t.get(..t.len() - SUFFIX.len())?
    } else {
        return None;
    };
    let c = c.trim().trim_start_matches("the ").trim();
    nv_core::geo::canonical_country(c).map(|_| c.to_string())
}

fn read_answers(lines: &[String], title: &str, out: &mut Out) {
    let text = lines.join("\n");
    let mut any = false;
    for table in markdown_tables(&text) {
        let Some((head, rows)) = table.split_first() else {
            continue;
        };
        let q = column(head, &["question", "q", "field", "prompt", "asked"]).unwrap_or(0);
        let a = column(head, &["answer", "a", "value", "response"]).unwrap_or(1);
        for r in rows {
            let question = cell(r, Some(q));
            let raw_answer = raw(r, Some(a));
            if question.is_empty() || raw_answer.trim().is_empty() {
                continue;
            }
            any = true;
            table_answer(&question, raw_answer, out);
        }
    }
    for it in list_items(lines) {
        if let Some((q, a)) = key_value(&it.text) {
            any = true;
            push_answer(&q, &a, String::new(), out);
        }
    }
    if !any && has_content(lines) {
        out.skip(
            format!("{ID}: the section \"{title}\""),
            "no table or `question: answer` items in it",
        );
    }
}

fn push_answer(question: &str, answer: &str, range: String, out: &mut Out) {
    if answer.trim().is_empty() {
        return;
    }
    out.answers.push(FoundAnswer {
        kind: if answer.split_whitespace().count() > 12 {
            AnswerKind::Narrative
        } else {
            AnswerKind::Fact
        },
        question: question.to_string(),
        answer: answer.to_string(),
        from: ID.into(),
        range,
    });
}

/// One row of an answers table: the bold value is the answer, the rest commentary.
fn table_answer(question: &str, raw_answer: &str, out: &mut Out) {
    let ql = lower(question);
    // How did you hear: the arrow-separated order.
    if raw_answer.contains('→') {
        let order = bold_runs(raw_answer)
            .into_iter()
            .find(|r| r.contains('→'))
            .unwrap_or_else(|| {
                let p = plain_inline(raw_answer);
                p.split_once(':').map_or(p.clone(), |(_, r)| r.to_string())
            });
        for o in plain_inline(&order).split('→') {
            let o = first_sentence(o);
            if !o.is_empty() {
                out.fact("profile.hearAboutOrder", &o, ID);
            }
        }
        return;
    }
    let value = value_of(raw_answer);
    let range = if ql.contains("salary") || ql.contains("pay") || ql.contains("compensation") {
        bold_runs(raw_answer)
            .into_iter()
            .skip(1)
            .map(|r| plain_inline(&r))
            .find(|r| {
                r.chars().any(|c| c.is_ascii_digit())
                    && (r.contains(" to ") || r.contains('–') || r.contains(" - "))
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    if (ql.contains("authori") || ql.contains("citizen") || ql.contains("work"))
        && let Some(c) = citizen_country(&value)
    {
        out.fact("profile.citizenship", &c, ID);
    }
    push_answer(question, &value, range, out);
}

/// `1. **Data Science** — …`, `3. Nearest similar option: A, B, C.`: the order.
fn read_field_order(lines: &[String], out: &mut Out) {
    for it in list_items(lines) {
        if let Some((b, _)) = leading_bold(&it.text) {
            let v = plain_inline(&b).trim_end_matches('.').trim().to_string();
            out.fact("education.fieldOfStudy", &v, ID);
        } else if let Some((_, rest)) = plain_inline(&it.text).split_once(':') {
            for f in comma_items(rest) {
                out.fact("education.fieldOfStudy", &f, ID);
            }
        } else if !it.text.contains("**") && it.text.split_whitespace().count() <= 4 {
            // A plain list of fields (an older shape).
            out.fact("education.fieldOfStudy", &plain_inline(&it.text), ID);
        }
        // Anything else is an instruction about the list (`Only if none …, leave blank`).
    }
}

/// Each sentence's bold places in order, then its parenthesised lists.
fn read_location_order(lines: &[String], section: &str, out: &mut Out) {
    for it in list_items(lines) {
        let runs = bold_runs(&it.text);
        // The parenthesised lists outside the bold runs.
        let mut outside = String::new();
        let mut rest = it.text.as_str();
        while let Some(a) = rest.find("**") {
            outside.push_str(&rest[..a]);
            let after = &rest[a + 2..];
            match after.find("**") {
                Some(b) => rest = &after[b + 2..],
                None => {
                    rest = after;
                    break;
                }
            }
        }
        outside.push_str(rest);
        let mut places: Vec<String> = runs
            .iter()
            .map(|r| {
                plain_inline(r)
                    .trim_end_matches(['.', ','])
                    .trim()
                    .to_string()
            })
            .collect();
        let mut s = outside.as_str();
        while let Some(a) = s.find('(') {
            let Some(b) = s[a..].find(')') else { break };
            places.extend(comma_items(&plain_inline(&s[a + 1..a + b])));
            s = &s[a + b + 1..];
        }
        if places.is_empty() {
            if runs.is_empty() && it.text.split_whitespace().count() <= 4 {
                // A plain list of places (an older shape).
                out.fact("profile.locationOrder", &plain_inline(&it.text), ID);
            } else {
                out.skip(
                    format!("{section}: \"{}\"", plain_inline(&it.text)),
                    "a location sentence with no place in bold",
                );
            }
            continue;
        }
        for p in places {
            out.fact("profile.locationOrder", &p, ID);
        }
    }
}

/// A number word (`four`) or digits.
fn count_word(w: &str) -> Option<usize> {
    Some(match lower(w).as_str() {
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        other => other.parse().ok()?,
    })
}

/// The rung words a rule names, as written (`second-highest`, `top rung`, `highest`).
fn rung_phrase(rule: &str) -> Option<String> {
    for w in [
        "second-highest",
        "second highest",
        "top rung",
        "highest",
        "lowest",
        "middle",
    ] {
        if let Some(i) = find_ci(rule, w) {
            return rule.get(i..i + w.len()).map(str::to_string);
        }
    }
    None
}

/// The self-assessment rules: the default rung and the named subjects' rung, read exactly
/// (the subjects in a comma list after `on all <n> of`), else listed.
fn read_ratings(lines: &[String], section: &str, out: &mut Out) {
    let mut rules: Vec<String> = list_items(lines)
        .into_iter()
        .map(|it| plain_inline(&it.text))
        .collect();
    if rules.is_empty() {
        rules = lines
            .iter()
            .map(|l| plain_inline(l))
            .filter(|l| !l.is_empty())
            .collect();
    }
    let mut top: Vec<String> = Vec::new();
    let mut default: Option<String> = None;
    let mut exact = !rules.is_empty();
    for rule in &rules {
        let l = lower(rule);
        if let Some(at) = find_ci(rule, " on all ") {
            let after = rule.get(at + " on all ".len()..).unwrap_or_default();
            let Some((n, list)) = after.split_once(" of ") else {
                exact = false;
                continue;
            };
            let list = list
                .split(['.', ';'])
                .next()
                .unwrap_or_default()
                .to_string();
            let subjects = comma_items(&list);
            let rung = rung_phrase(rule.get(..at).unwrap_or_default());
            let top_rung = rung
                .as_deref()
                .map(lower)
                .is_some_and(|r| r == "top rung" || r == "highest");
            if count_word(n.trim()) != Some(subjects.len()) || !top_rung {
                exact = false;
                continue;
            }
            top.extend(subjects);
        } else if l.contains("anything else")
            || l.contains("everything else")
            || l.contains("all other")
        {
            match rung_phrase(rule) {
                Some(r) => default = Some(r),
                None => exact = false,
            }
        } else {
            exact = false;
        }
    }
    if !exact || (top.is_empty() && default.is_none()) {
        out.skip(
            section.to_string(),
            "the rating rules could not be read exactly; set them in Forms",
        );
        return;
    }
    if let Some(d) = default {
        out.fact("profile.ratingDefault", &d, ID);
    }
    for s in top {
        out.fact("profile.ratingTop", &s, ID);
    }
}

// ---------------------------------------------------------------------------------------------
// projects/<key>.md
// ---------------------------------------------------------------------------------------------

/// Sections whose lists are never bullets.
const NEVER_BULLETS: &[&str] = &[
    "open question",
    "evidence",
    "context",
    "what i built",
    "stack",
    "questions",
    "links",
];

/// One per-project note.
fn read_project(
    stem: &str,
    text: &str,
    brands: &HashMap<String, String>,
    rules: &EffectiveRules,
    out: &mut Out,
) {
    let shown = format!("projects/{stem}.md");
    let (fm, body) = front_matter(text);
    let secs = sections(body);
    let heading = secs
        .iter()
        .find(|s| s.level == 1)
        .map(|s| s.title.clone())
        .unwrap_or_default();
    let mut e = FoundEntry {
        kind: EntryKind::Project,
        confidence: 85,
        ..FoundEntry::default()
    };
    let mut keys = vec![name_key(stem)];
    let mut job = false;
    let mut title: Option<String> = None;
    let mut role = String::new();
    // Front matter, then the older shape's `- Key: value` lines under the title.
    let mut fields: Vec<(String, String)> = fm.unwrap_or_default();
    for s in secs.iter().filter(|s| s.level <= 1) {
        for it in list_items(&s.lines) {
            if let Some((k, v)) = key_value(&it.text) {
                fields.push((k, v));
            }
        }
    }
    for (k, v) in fields {
        let kl = lower(&k);
        let v = v.trim().trim_matches(['"', '\'']).trim().to_string();
        if v.is_empty() {
            continue;
        }
        match kl.as_str() {
            "title" | "name" | "display_name" | "display name" => title = Some(v),
            "role" => role = v,
            "period" | "dates" | "date" | "when" => e.dates = period_display(&v),
            "tech" | "stack" | "skills" | "built with" | "tools" => {
                let items = flow_list(&v)
                    .unwrap_or_else(|| flow_list(&format!("[{v}]")).unwrap_or_default());
                for item in items {
                    let n = tech_name(&plain_latex(&item));
                    if n.is_empty() {
                        continue;
                    }
                    // A name the vocabulary does not know is a proposed skill only when it
                    // reads as a name; a phrase or a list is counted, never offered.
                    if !known_skill(&n, rules) && !nv_core::skills::skill_shaped(&n) {
                        out.phrases += 1;
                        continue;
                    }
                    if !e.skills.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
                        e.skills.push(n);
                    }
                }
            }
            "repo" | "repository" | "link" | "url" | "live" | "site" | "homepage" | "demo" => {
                match link_shaped(&v) {
                    Some(l) if e.link.is_empty() => e.link = l,
                    Some(_) => out.skip(
                        format!("{shown}: {k}"),
                        "a second link; the entry keeps the first",
                    ),
                    None => out.skip(
                        format!("{shown}: {k}"),
                        "not a link (a URL or a domain), so not imported",
                    ),
                }
            }
            "domains" | "domain" | "topics" => out.skip(
                format!("{shown}: {k}"),
                "topics, not skills (they still rank your bullets)",
            ),
            "key" | "id" | "slug" | "company" | "employer" => keys.push(name_key(&v)),
            "kind" | "type" => {
                job = matches!(lower(&v).as_str(), "job" | "work" | "employment" | "role")
            }
            "location" | "where" => e.location = v,
            "status" | "created" | "updated" | "tags" => {}
            _ => out.skip(format!("{shown}: {k}"), "not a field this layout reads"),
        }
    }
    e.name = match title {
        Some(t) => plain_inline(&t),
        None if !heading.trim().is_empty() => readable_name(&heading, brands),
        None => readable_name(stem, brands),
    };
    keys.push(name_key(&heading));
    keys.push(name_key(&e.name));

    let mut ready: Vec<String> = Vec::new();
    let mut proposed: Vec<String> = Vec::new();
    let mut working = 0usize;
    for s in &secs {
        let t = lower(&s.title);
        if s.level <= 1 {
            // The prose under the title is the summary (its first paragraph).
            if e.summary.is_empty() {
                let mut para: Vec<String> = Vec::new();
                for l in &s.lines {
                    if l.trim().is_empty() {
                        if !para.is_empty() {
                            break;
                        }
                        continue;
                    }
                    if list_item(l).is_some() || l.trim_start().starts_with('|') {
                        if !para.is_empty() {
                            break;
                        }
                        continue;
                    }
                    para.push(note_text(l.trim()).replace("**", ""));
                }
                e.summary = para.join(" ");
            }
            continue;
        }
        if t.contains("resume bullet") || t.contains("résumé bullet") {
            for it in list_items(&s.lines) {
                let b = note_text(&it.text);
                if !b.is_empty() {
                    ready.push(b);
                }
                working += it.children.len();
            }
            continue;
        }
        if NEVER_BULLETS.iter().any(|w| t.contains(w)) {
            continue;
        }
        for it in list_items(&s.lines) {
            let b = note_text(&it.text);
            if b.is_empty() {
                continue;
            }
            if bullet_shaped(&b) {
                proposed.push(b);
            } else {
                working += 1;
            }
            working += it.children.len();
        }
    }
    if working > 0 {
        out.skip(
            format!(
                "{shown}: {working} working note{}",
                if working == 1 { "" } else { "s" }
            ),
            format!(
                "longer than a résumé bullet (one or two sentences, at most {BULLET_MAX_CHARS} characters) or details under another note; kept in your notes"
            ),
        );
    }
    // One bullet per text; a résumé-ready one wins over a working note.
    let mut bullets: Vec<FoundBullet> = Vec::new();
    for (text, is_proposed) in ready
        .into_iter()
        .map(|t| (t, false))
        .chain(proposed.into_iter().map(|t| (t, true)))
    {
        if bullets
            .iter()
            .any(|b| bullet_key(&b.text) == bullet_key(&text))
        {
            continue;
        }
        bullets.push(FoundBullet {
            text,
            origin: BulletOrigin::User,
            proposed: is_proposed,
            themes: Vec::new(),
        });
    }
    e.bullets = bullets;
    // The note of a job in the experience table fills that job.
    let target = out.entries.iter().position(|k| {
        k.entry.kind == EntryKind::Job && k.keys.iter().any(|x| !x.is_empty() && keys.contains(x))
    });
    // Skills are seen in the entry the note lands in.
    let seen = target.map_or_else(|| e.name.clone(), |i| out.entries[i].entry.name.clone());
    for s in e.skills.clone() {
        let known = known_skill(&s, rules);
        out.skill(&s, None, &seen, !known);
    }
    let target = target.and_then(|i| out.entries.get_mut(i));
    match target {
        Some(k) => {
            let j = &mut k.entry;
            if j.summary.is_empty() {
                j.summary = e.summary;
            }
            if j.link.is_empty() {
                j.link = e.link;
            }
            if j.location.is_empty() {
                j.location = e.location;
            }
            if j.dates.is_empty() {
                j.dates = e.dates;
            }
            if j.role.is_empty() {
                j.role = role;
            }
            for s in e.skills {
                if !j.skills.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                    j.skills.push(s);
                }
            }
            for b in e.bullets {
                if !j
                    .bullets
                    .iter()
                    .any(|x| bullet_key(&x.text) == bullet_key(&b.text))
                {
                    j.bullets.push(b);
                }
            }
            k.keys.extend(keys);
        }
        None => {
            if job {
                e.kind = EntryKind::Job;
                e.role = role;
            } else if !role.is_empty() {
                out.skip(
                    format!("{shown}: role \"{role}\""),
                    "a project has no role on the résumé",
                );
            }
            out.entries.push(Keyed { entry: e, keys });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// bank.md
// ---------------------------------------------------------------------------------------------

fn first_of<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let o = v.as_object()?;
    keys.iter().find_map(|k| {
        o.iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(k))
            .map(|(_, v)| v)
    })
}

fn as_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

const BULLET_KEYS: &[&str] = &["bullets", "bank", "items", "entries"];
const COVER_KEYS: &[&str] = &[
    "cover",
    "cover_points",
    "coverPoints",
    "cover_letter_points",
    "coverLetterPoints",
    "proof_points",
    "proofPoints",
];
const SKILL_KEYS: &[&str] = &[
    "skills",
    "skill_fragments",
    "skillFragments",
    "skills_by_category",
];
const THEME_KEYS: &[&str] = &["themes", "theme_list"];
const TEXT_KEYS: &[&str] = &[
    "tex", "text", "bullet", "latex", "skeleton", "body", "content",
];
const PROJECT_KEYS: &[&str] = &[
    "project",
    "projectKey",
    "project_key",
    "key",
    "job",
    "entry",
];

/// A bank bullet: its project key, its plain text, its themes.
struct BankBullet {
    key: String,
    text: String,
    themes: Vec<String>,
}

/// A skill name from the bank: LaTeX made plain, bold marks off.
fn skill_text(s: &str) -> Vec<String> {
    resume::skill_items(&plain_latex(s).replace("**", ""))
}

/// The bank's JSON block.
fn read_bank(text: &str, out: &mut Out) -> Vec<BankBullet> {
    const FROM: &str = "bank.md";
    let mut parsed: Option<Value> = None;
    let mut bad: Option<String> = None;
    for (info, body) in &fenced_blocks(text) {
        if !(info.is_empty() || info == "json" || info == "jsonc") {
            continue;
        }
        match serde_json::from_str::<Value>(body) {
            Ok(v) if v.is_object() || v.is_array() => {
                if parsed.is_none() {
                    parsed = Some(v);
                } else {
                    out.skip(
                        format!("{FROM}: a second JSON block"),
                        "only the first is read",
                    );
                }
            }
            Ok(_) => {}
            Err(e) => bad = Some(format!("it is not valid JSON (line {})", e.line())),
        }
    }
    let Some(v) = parsed else {
        if bad.is_some() {
            out.broken += 1;
        } else {
            out.missing_core += 1;
        }
        out.skip(
            format!("{FROM}: the JSON block"),
            bad.unwrap_or_else(|| "there is no JSON block".into()),
        );
        return Vec::new();
    };
    let mut bullets = Vec::new();
    let list = if v.is_array() {
        Some(&v)
    } else {
        first_of(&v, BULLET_KEYS)
    };
    if let Some(Value::Array(items)) = list {
        for it in items {
            let (t, p, themes) = match it {
                Value::String(s) => (Some(s.clone()), String::new(), Vec::new()),
                Value::Object(_) => (
                    first_of(it, TEXT_KEYS).and_then(as_text),
                    first_of(it, PROJECT_KEYS)
                        .and_then(as_text)
                        .unwrap_or_default(),
                    first_of(it, THEME_KEYS)
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(as_text).collect())
                        .unwrap_or_default(),
                ),
                _ => (None, String::new(), Vec::new()),
            };
            match t.map(|t| plain_latex(&t)).filter(|t| !t.is_empty()) {
                Some(text) => bullets.push(BankBullet {
                    key: p,
                    text,
                    themes,
                }),
                None => out.skip(format!("{FROM}: a bullet"), "it has no text"),
            }
        }
    }
    if let Some(cover) = first_of(&v, COVER_KEYS).and_then(Value::as_array) {
        for c in cover {
            let t = match c {
                Value::Object(_) => first_of(c, TEXT_KEYS).and_then(as_text),
                other => as_text(other),
            };
            match t.map(|t| plain_latex(&t)).filter(|t| !t.is_empty()) {
                Some(t) => out.cover_points.push(t),
                None => out.skip(format!("{FROM}: a cover point"), "it has no text"),
            }
        }
    }
    if let Some(sk) = first_of(&v, SKILL_KEYS) {
        fn add(cat: &str, items: &Value, out: &mut Out) {
            match items {
                // A theme's skills: category → names.
                Value::Object(o) => {
                    for (c, inner) in o {
                        add(c, inner, out);
                    }
                }
                Value::Array(a) => {
                    for it in a {
                        match it {
                            Value::Object(_) => {
                                let c = first_of(it, &["category", "name", "label"])
                                    .and_then(as_text)
                                    .unwrap_or_else(|| cat.to_string());
                                if let Some(inner) =
                                    first_of(it, &["items", "skills", "values", "line", "text"])
                                {
                                    add(&c, inner, out);
                                }
                            }
                            other => {
                                let category = resume::skill_label_category(cat);
                                for n in as_text(other).map(|s| skill_text(&s)).unwrap_or_default()
                                {
                                    out.skill(&n, category, FROM, false);
                                }
                            }
                        }
                    }
                }
                other => {
                    let category = resume::skill_label_category(cat);
                    for n in as_text(other).map(|s| skill_text(&s)).unwrap_or_default() {
                        out.skill(&n, category, FROM, false);
                    }
                }
            }
        }
        add("", sk, out);
    }
    if let Some(o) = v.as_object() {
        for k in o.keys() {
            let known = BULLET_KEYS
                .iter()
                .chain(COVER_KEYS)
                .chain(SKILL_KEYS)
                .any(|x| x.eq_ignore_ascii_case(k));
            if THEME_KEYS.iter().any(|x| x.eq_ignore_ascii_case(k)) {
                out.skip(
                    format!("{FROM}: themes"),
                    "the matching themes are not imported (each bullet keeps its own)",
                );
            } else if !known {
                out.skip(
                    format!("{FROM}: the {k:?} key"),
                    "not a part this layout reads",
                );
            }
        }
    }
    bullets
}

/// Spellings with capitals in the bank's bullets, by their lower case (`quaynote` →
/// `QuayNote`): a note's key made readable keeps them.
fn brands_of(bullets: &[BankBullet]) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for b in bullets {
        for w in b.text.split(|c: char| !c.is_alphanumeric()) {
            if w.chars().count() >= 2 && w.chars().any(char::is_uppercase) {
                m.entry(w.to_lowercase()).or_insert_with(|| w.to_string());
            }
        }
    }
    m
}

/// Attach the bank's bullets to their entries: by key, then by a key that begins exactly one
/// entry's key. The same text a note already holds is one bullet, the bank's (with its
/// themes). A bullet whose key names no entry is unplaced, never guessed into one.
fn attach(bullets: Vec<BankBullet>, out: &mut Out) {
    for b in bullets {
        if b.key.trim().is_empty() {
            out.unplaced.push(b.text);
            continue;
        }
        let k = name_key(&b.key);
        let exact = out
            .entries
            .iter()
            .position(|e| e.keys.iter().any(|x| !x.is_empty() && *x == k));
        let at = exact.or_else(|| {
            let starts: Vec<usize> = out
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| k.len() >= 4 && e.keys.iter().any(|x| x.starts_with(&k)))
                .map(|(i, _)| i)
                .collect();
            (starts.len() == 1).then(|| starts[0])
        });
        let bullet = FoundBullet {
            text: b.text,
            origin: BulletOrigin::User,
            proposed: false,
            themes: b.themes,
        };
        match at {
            Some(i) => {
                let held = &mut out.entries[i].entry.bullets;
                let key = bullet_key(&bullet.text);
                match held.iter().position(|x| bullet_key(&x.text) == key) {
                    Some(j) => held[j] = bullet,
                    // Résumé-ready bullets come before the working notes.
                    None => {
                        let at = held.iter().position(|x| x.proposed).unwrap_or(held.len());
                        held.insert(at, bullet);
                    }
                }
            }
            None => {
                out.skip(
                    format!("bank.md: a bullet for {:?}", b.key.trim()),
                    "no project note or job has that key",
                );
                out.unplaced.push(bullet.text);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// applications.md and applications.csv
// ---------------------------------------------------------------------------------------------

/// One application as either file writes it.
#[derive(Default, Clone)]
struct AppRow {
    id: String,
    date: String,
    company: String,
    role: String,
    status: String,
    link: String,
    notes: String,
    location: String,
    work_mode: String,
    compensation: String,
}

impl AppRow {
    fn key(&self) -> String {
        if self.id.trim().is_empty() {
            format!(
                "{}\u{1f}{}\u{1f}{}",
                name_key(&self.company),
                lower(self.role.trim()),
                self.date.trim()
            )
        } else {
            format!("id:{}", self.id.trim())
        }
    }

    /// Fill what this row leaves empty from `other` (the JSON wins; the CSV fills in).
    fn fill(&mut self, other: &AppRow) {
        for (a, b) in [
            (&mut self.date, &other.date),
            (&mut self.company, &other.company),
            (&mut self.role, &other.role),
            (&mut self.status, &other.status),
            (&mut self.link, &other.link),
            (&mut self.notes, &other.notes),
            (&mut self.location, &other.location),
            (&mut self.work_mode, &other.work_mode),
            (&mut self.compensation, &other.compensation),
        ] {
            if a.trim().is_empty() && !b.trim().is_empty() {
                *a = b.clone();
            }
        }
    }

    fn is_draft(&self) -> bool {
        matches!(lower(self.status.trim()).as_str(), "drafted" | "draft")
    }
}

/// The JSON block's rows, when its objects name a company; `None` for another shape.
fn json_rows(v: &Value) -> Option<Vec<AppRow>> {
    let items = match v {
        Value::Array(a) => a,
        _ => first_of(v, &["applications", "apps", "history", "items"])?.as_array()?,
    };
    if !items.iter().any(|it| first_of(it, &["company"]).is_some()) {
        return None;
    }
    let get = |it: &Value, k: &[&str]| first_of(it, k).and_then(as_text).unwrap_or_default();
    Some(
        items
            .iter()
            .filter(|it| it.is_object())
            .map(|it| AppRow {
                id: get(it, &["id"]),
                date: get(it, &["date", "applied", "dateApplied"]),
                company: get(it, &["company"]),
                role: get(it, &["role", "title", "position"]),
                status: get(it, &["status"]),
                link: get(it, &["link", "url", "posting", "target"]),
                notes: get(it, &["notes", "note", "notable"]),
                location: get(it, &["location"]),
                work_mode: get(it, &["workMode", "work_mode"]),
                compensation: get(it, &["compensation", "salary"]),
            })
            .collect(),
    )
}

/// The CSV's rows, when its header names an id and a company; `None` for another shape.
fn csv_rows(rows: &[Vec<Cell>]) -> Option<Vec<AppRow>> {
    let (head, body) = rows.split_first()?;
    let h: Vec<String> = head.iter().map(|c| lower(c.text.trim())).collect();
    let at = |names: &[&str]| h.iter().position(|x| names.contains(&x.as_str()));
    let (c_id, c_company) = (at(&["id"])?, at(&["company"])?);
    let cols = (
        at(&["date", "applied"]),
        at(&["role", "title", "position"]),
        at(&["status"]),
        at(&["link", "url", "posting"]),
        at(&["notes", "notable", "note"]),
        at(&["location"]),
        at(&["work_mode", "work mode", "workmode"]),
        at(&["compensation", "salary", "pay"]),
    );
    let get = |r: &[Cell], c: Option<usize>| -> String {
        c.and_then(|c| r.get(c))
            .map(|x| x.text.trim().to_string())
            .unwrap_or_default()
    };
    Some(
        body.iter()
            .filter(|r| r.iter().any(|c| !c.text.trim().is_empty()))
            .map(|r| AppRow {
                id: get(r, Some(c_id)),
                company: get(r, Some(c_company)),
                date: get(r, cols.0),
                role: get(r, cols.1),
                status: get(r, cols.2),
                link: get(r, cols.3),
                notes: get(r, cols.4),
                location: get(r, cols.5),
                work_mode: get(r, cols.6),
                compensation: get(r, cols.7),
            })
            .collect(),
    )
}

/// Both files as one list: merged by id, the JSON winning, drafts skipped and counted.
fn read_applications(md: Option<&str>, csv: Option<&str>, out: &mut Out) {
    let mut merged: Vec<AppRow> = Vec::new();
    let add = |rows: Vec<AppRow>, merged: &mut Vec<AppRow>| {
        for r in rows {
            match merged.iter_mut().find(|m| m.key() == r.key()) {
                Some(m) => m.fill(&r),
                None => merged.push(r),
            }
        }
    };
    if let Some(text) = md {
        let mut done = false;
        for (info, body) in fenced_blocks(text) {
            if !(info.is_empty() || info == "json") {
                continue;
            }
            match serde_json::from_str::<Value>(&body) {
                Ok(v) => match json_rows(&v) {
                    Some(rows) => add(rows, &mut merged),
                    None => generic_applications_json(&v, out),
                },
                Err(e) => {
                    out.broken += 1;
                    out.skip(
                        "applications.md: a code block",
                        format!("it is not valid JSON (line {})", e.line()),
                    );
                }
            }
            done = true;
            break;
        }
        if !done {
            match markdown_tables(text).into_iter().next() {
                Some(t) => {
                    let rows: Vec<Vec<Cell>> = t
                        .into_iter()
                        .map(|r| {
                            r.into_iter()
                                .map(|c| Cell::text(plain_inline(&c)))
                                .collect()
                        })
                        .collect();
                    let r = applications::read_rows(&rows, None, "applications.md, ");
                    out.applications.extend(r.apps);
                    out.skipped.extend(r.skipped);
                }
                None => out.skip(
                    "applications.md",
                    "no JSON block or table of applications in it",
                ),
            }
        }
    }
    if let Some(text) = csv {
        let sheet = csv_sheet(text);
        match csv_rows(&sheet.rows) {
            Some(rows) => add(rows, &mut merged),
            None => {
                // Another tracker's columns: read as a tracker, the same row once.
                let r = applications::read_rows(&sheet.rows, None, "applications.csv, ");
                for a in r.apps {
                    let dup = out.applications.iter().any(|b| {
                        name_key(&b.company) == name_key(&a.company)
                            && b.role == a.role
                            && b.date == a.date
                    });
                    if !dup {
                        out.applications.push(a);
                    }
                }
                out.skipped.extend(r.skipped);
            }
        }
    }
    for r in merged {
        if r.is_draft() {
            out.drafts += 1;
            continue;
        }
        if r.company.trim().is_empty() {
            out.skip(format!("applications: {}", r.id), "no company in it");
            continue;
        }
        let mut notes: Vec<String> = Vec::new();
        if !r.notes.trim().is_empty() {
            notes.push(r.notes.trim().trim_end_matches('.').to_string());
        }
        let date = match read_day(r.date.trim(), None) {
            DayRead::Day(d) => Some(d),
            _ if r.date.trim().is_empty() => None,
            _ => {
                notes.push(format!("Date as written: {}", r.date.trim()));
                None
            }
        };
        for (label, v) in [
            ("Location", &r.location),
            ("Work mode", &r.work_mode),
            ("Compensation", &r.compensation),
        ] {
            if !blank(v) {
                notes.push(format!("{label}: {}", v.trim()));
            }
        }
        out.applications.push(FoundApplication {
            company: r.company.trim().to_string(),
            role: r.role.trim().to_string(),
            date,
            outcome: applications::outcome_of(&r.status),
            status: r.status.trim().to_string(),
            link: link_shaped(&r.link).unwrap_or_default(),
            notes: notes.join("; "),
        });
    }
    if out.drafts > 0 {
        out.skip(
            format!(
                "applications: {} draft{}",
                out.drafts,
                if out.drafts == 1 { "" } else { "s" }
            ),
            "drafted, never sent: not applications",
        );
    }
}

/// A JSON block of another shape (objects without a `company`): read as a tracker's rows.
fn generic_applications_json(v: &Value, out: &mut Out) {
    let list = match v {
        Value::Array(_) => Some(v),
        _ => first_of(v, &["applications", "apps", "history", "items"]),
    };
    let Some(Value::Array(items)) = list else {
        out.skip(
            "applications.md: a JSON block",
            "no list of applications in it",
        );
        return;
    };
    let mut headers: Vec<String> = Vec::new();
    for it in items {
        if let Some(o) = it.as_object() {
            for k in o.keys() {
                if !headers.contains(k) {
                    headers.push(k.clone());
                }
            }
        }
    }
    let mut rows: Vec<Vec<Cell>> = vec![headers.iter().map(|h| Cell::text(h.clone())).collect()];
    for it in items {
        rows.push(
            headers
                .iter()
                .map(|h| Cell::text(first_of(it, &[h]).and_then(as_text).unwrap_or_default()))
                .collect(),
        );
    }
    let r = applications::read_rows(&rows, None, "applications.md, ");
    out.applications.extend(r.apps);
    out.skipped.extend(r.skipped);
}

// ---------------------------------------------------------------------------------------------
// The folder
// ---------------------------------------------------------------------------------------------

/// Why a file or folder at the top of the workspace is not read.
fn other_reason(f: &Found) -> &'static str {
    let n = lower(&f.name);
    if f.is_dir {
        return match n.as_str() {
            "targets" => "postings you aimed at; Jobs finds its own",
            "drafts" => "drafts the plugin wrote; not applications",
            "archive" => "archived notes; not read",
            "templates" => "templates; the app keeps its own (Bank, TEMPLATE)",
            "scripts" => "the plugin's scripts; never run",
            _ => "a folder this layout does not read",
        };
    }
    if n.ends_with(".tex") {
        "a LaTeX template; the app keeps its own (Bank, TEMPLATE)"
    } else if n.ends_with(".html") || n.ends_with(".htm") {
        "a page the plugin draws; nothing to import"
    } else if n.ends_with(".md") {
        "the plugin's own instructions and settings, not your data"
    } else {
        "not a file this layout reads"
    }
}

pub(super) fn read(
    root: &Path,
    entries: &[Found],
    rules: &EffectiveRules,
    limits: &Limits,
    budget: &mut u32,
) -> Result<ImportBatch, ImportError> {
    let mut out = Out::default();
    let mut skipped_files: Vec<Skipped> = Vec::new();

    match find(entries, "identity.md") {
        Some(f) => match read_file(f, &f.name, limits, &mut skipped_files)? {
            Some(t) => read_identity(&t, rules, &mut out),
            None => out.missing_core += 1,
        },
        None => {
            out.missing_core += 1;
            out.skip(
                "identity.md",
                "missing; no contact, education or answers were read",
            );
        }
    }
    // The bank first: its bullets spell the names the notes' keys are made readable with.
    let bank = match find(entries, "bank.md") {
        Some(f) => match read_file(f, &f.name, limits, &mut skipped_files)? {
            Some(t) => {
                let (_, body) = front_matter(&t);
                read_bank(body, &mut out)
            }
            None => {
                out.missing_core += 1;
                Vec::new()
            }
        },
        None => {
            out.missing_core += 1;
            out.skip(
                "bank.md",
                "missing; no bullets, cover points or skills were read",
            );
            Vec::new()
        }
    };
    let brands = brands_of(&bank);
    if let Some(dir) = find(entries, "projects").filter(|f| f.is_dir) {
        for f in list(&dir.path, root, budget)? {
            let shown = format!("projects/{}", f.name);
            if f.is_dir || !lower(&f.name).ends_with(".md") {
                if !f.name.starts_with('.') {
                    out.skip(shown, "not a project note (a .md file)");
                }
                continue;
            }
            if f.name.starts_with('_') {
                out.skip(shown, "a template, not a project");
                continue;
            }
            if let Some(t) = read_file(&f, &shown, limits, &mut skipped_files)? {
                let stem = f.name[..f.name.len() - 3].to_string();
                read_project(&stem, &t, &brands, rules, &mut out);
            }
        }
    }
    attach(bank, &mut out);
    let md = match find(entries, "applications.md") {
        Some(f) => read_file(f, &f.name, limits, &mut skipped_files)?,
        None => None,
    };
    let csv = match find(entries, "applications.csv") {
        Some(f) => read_file(f, &f.name, limits, &mut skipped_files)?,
        None => None,
    };
    if md.is_some() || csv.is_some() {
        let md_body = md.as_deref().map(|t| front_matter(t).1);
        read_applications(md_body, csv.as_deref(), &mut out);
    }
    if let Some(f) = find(entries, "voice.md")
        && let Some(t) = read_file(f, &f.name, limits, &mut skipped_files)?
    {
        let v = front_matter(&t).1.trim();
        if !v.is_empty() {
            out.voice = Some(v.to_string());
        }
    }
    for f in entries {
        let known = TAILOR_FILES.iter().any(|n| f.name.eq_ignore_ascii_case(n));
        if known || f.name.starts_with('.') {
            continue;
        }
        out.skip(
            if f.is_dir {
                format!("{}/", f.name)
            } else {
                f.name.clone()
            },
            other_reason(f),
        );
    }
    if out.phrases > 0 {
        let s = nv_core::import_review::skills_list_phrases(out.phrases);
        out.skipped.push(s);
    }
    out.skipped.extend(skipped_files);

    // The score says what the user needs to know: a core file missing, a data block that did
    // not parse, lines that could not be placed. What was listed as not imported (free prose,
    // instructions, the plugin's own files) never lowers it.
    let mut score: i32 = 100 - 25 * out.missing_core as i32 - 10 * out.broken as i32;
    score -= (2 * out.unplaced.len() as i32).min(20);
    Ok(ImportBatch {
        identity: out.identity,
        entries: out.entries.into_iter().map(|k| k.entry).collect(),
        skills: out.skills,
        applications: out.applications,
        answers: out.answers,
        cover_points: out.cover_points,
        voice: out.voice,
        not_imported: out.skipped,
        reader: ReaderReport {
            reader: "notes".into(),
            score: score.clamp(0, 100) as u8,
            unplaced: out.unplaced,
            poor: false,
        },
        drafts_skipped: out.drafts,
        ..ImportBatch::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes() {
        assert_eq!(
            link_shaped("github.com/wren/x").as_deref(),
            Some("github.com/wren/x")
        );
        assert_eq!(
            link_shaped("https://x.example/a?b=1").as_deref(),
            Some("https://x.example/a?b=1")
        );
        assert_eq!(
            link_shaped("harborline.example").as_deref(),
            Some("harborline.example")
        );
        assert_eq!(
            link_shaped("none (internal). Described by user 2026-01-10."),
            None
        );
        assert_eq!(link_shaped("~/code/tidewatch"), None);
        assert_eq!(link_shaped(r"C:\code\x"), None);
        assert_eq!(link_shaped("—"), None);
        assert_eq!(link_shaped("e.g."), None);
        assert_eq!(
            first_sentence("Halifax, NS. Open to remote work."),
            "Halifax, NS"
        );
        assert_eq!(first_sentence("Wren Halloway"), "Wren Halloway");
        assert_eq!(sentence_count("One. Two! Three"), 3);
        assert_eq!(display_dates("May – Aug 2025"), "May 2025 – Aug 2025");
        assert_eq!(display_dates("Sep 2015 to May 2019"), "Sep 2015 – May 2019");
        assert_eq!(display_dates("Apr 2026 – Present"), "Apr 2026 – Present");
        assert_eq!(period_display("2026-06-05 – 2026-06-06"), "Jun 2026");
        assert_eq!(
            period_display("2023-04-15 – 2024-01-20"),
            "Apr 2023 – Jan 2024"
        );
        assert_eq!(period_display("2025-09 – present"), "Sep 2025 – Present");
        assert_eq!(
            period_display("spring 2024, two weekends"),
            "spring 2024, two weekends"
        );
        assert_eq!(tech_name("Next.js 16"), "Next.js");
        assert_eq!(
            tech_name("InsForge BaaS (Deno edge functions, Postgres, JWT)"),
            "InsForge BaaS"
        );
        assert_eq!(tech_name("PostgreSQL 15 (TimescaleDB)"), "PostgreSQL");
        assert_eq!(tech_name("Python 3.12"), "Python");
        assert_eq!(tech_name("pgvector"), "pgvector");
        assert_eq!(tech_name("Web3"), "Web3");
        let brands: HashMap<String, String> = [
            ("quaynote".to_string(), "QuayNote".to_string()),
            ("ios".into(), "iOS".into()),
        ]
        .into_iter()
        .collect();
        assert_eq!(readable_name("quaynote-ios", &brands), "QuayNote iOS");
        assert_eq!(readable_name("tide_watch", &brands), "Tide Watch");
        assert_eq!(
            readable_name("Harborline Freight", &brands),
            "Harborline Freight"
        );
        assert_eq!(citizen_country("US citizen.").as_deref(), Some("US"));
        assert_eq!(
            citizen_country("Citizen of Canada").as_deref(),
            Some("Canada")
        );
        assert_eq!(citizen_country("Model citizen"), None);
        assert!(bullet_shaped(
            "**Security hardening.** Rotated every key into the vault."
        ));
        assert!(!bullet_shaped("One. Two. Three."));
        assert!(!bullet_shaped(&"word ".repeat(80)));
        assert_eq!(
            labelled("**Full mailing address** (forms only): 1 Main St, X, NS B3K, Canada"),
            Some((
                "Full mailing address".into(),
                "1 Main St, X, NS B3K, Canada".into()
            ))
        );
        assert_eq!(
            labelled("**Coursework pool** (pick three): A, B"),
            Some(("Coursework pool".into(), "A, B".into()))
        );
        assert_eq!(labelled("**Tidewater University** — B.Sc."), None);
        assert_eq!(
            comma_items("Python, SQL, machine learning and statistics"),
            vec!["Python", "SQL", "machine learning", "statistics"]
        );
    }
}
