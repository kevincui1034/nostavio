//! Entries: jobs, projects and education under their headings.
//!
//! A line with a date range (or a single date) anchors an entry; the short lines just before
//! and after it are its header (employer, title, place, link, in either order); the lines
//! under it are its bullets (a bullet glyph, or a sentence), joined across wrapped lines. The
//! header's pieces are told apart by word tables ([`super::tables`]); when two pieces cannot
//! be told apart the document's own order decides (the order its other entries show), and
//! failing that the entry is marked with a low confidence. Nothing is guessed into a field:
//! a piece that fits nowhere goes to `unplaced`.

use nv_core::{BulletOrigin, EntryKind, FoundBullet, FoundEntry};

use super::contact::{is_place, is_url};
use super::skills::{is_stack, skills_in};
use super::tables::{COURSEWORK_LABELS, DEGREE_WORDS, ORG_WORDS, SCHOOL_WORDS, TITLE_WORDS};
use crate::dates::{DateHit, DateShapes};
use crate::text::{squash, strip_bullet};

#[derive(Debug, Clone)]
enum Item {
    Blank,
    /// A line with a bullet glyph (glyph stripped).
    Bullet(String),
    /// Any other line; `anchor` when it carries a date and is not a sentence.
    Text {
        text: String,
        date: Option<DateHit>,
        anchor: bool,
    },
}

/// What the entries of one section gave.
#[derive(Debug, Default)]
pub struct EntriesRead {
    pub entries: Vec<FoundEntry>,
    pub unplaced: Vec<String>,
    /// Coursework lines of education entries (each course as written).
    pub coursework: Vec<String>,
}

/// What the reader needs besides the lines.
pub struct Ctx<'a> {
    pub shapes: &'a DateShapes,
    pub vocab: &'a [String],
    pub listed_skills: &'a [String],
    pub file: &'a str,
}

fn word_count(s: &str) -> usize {
    s.split_whitespace().count()
}

/// A sentence, not a header: ends like one (and is not a short `Acme Inc.`), or is long.
fn sentence_like(s: &str) -> bool {
    let t = s.trim();
    let n = word_count(t);
    (t.ends_with('.') && n >= 5) || t.ends_with('!') || t.ends_with('?') || n >= 13
}

fn header_like(s: &str) -> bool {
    !sentence_like(s) && word_count(s) <= 12
}

fn starts_lower(s: &str) -> bool {
    s.trim_start()
        .chars()
        .next()
        .is_some_and(|c| c.is_lowercase() || matches!(c, '(' | '&' | '%' | ',' | ';'))
}

fn ends_terminal(s: &str) -> bool {
    s.trim_end().ends_with(['.', '!', '?', ';'])
}

/// A token without dots and apostrophes, lower case.
fn token(w: &str) -> String {
    w.chars()
        .filter(|c| !matches!(c, '.' | '\'' | '\u{2019}'))
        .flat_map(char::to_lowercase)
        .collect()
}

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| c.is_whitespace() || matches!(c, ',' | '/' | '(' | ')' | '|' | '–' | '—'))
        .map(token)
        .filter(|t| !t.is_empty())
        .collect()
}

fn role_score(s: &str) -> usize {
    tokens(s)
        .iter()
        .filter(|t| TITLE_WORDS.contains(&t.as_str()))
        .count()
}

fn org_score(s: &str) -> usize {
    let mut n = tokens(s)
        .iter()
        .filter(|t| ORG_WORDS.contains(&t.as_str()))
        .count();
    if s.contains('&') || s.contains(".example") {
        n += 1;
    }
    n
}

fn school_score(s: &str) -> usize {
    tokens(s)
        .iter()
        .filter(|t| SCHOOL_WORDS.contains(&t.as_str()))
        .count()
}

/// Degree words; the short ones (`BA`, `MS`, `as`) count only written with dots or capitals.
fn is_degree_word(raw: &str) -> bool {
    let t = token(raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '.'));
    if !DEGREE_WORDS.contains(&t.as_str()) {
        return false;
    }
    const STRICT: &[&str] = &["as", "aa", "ma", "ms", "med", "bed", "ba", "bs", "md", "jd"];
    if STRICT.contains(&t.as_str()) {
        let letters: String = raw.chars().filter(|c| c.is_alphabetic()).collect();
        return raw.contains('.')
            || (letters.chars().all(char::is_uppercase) && !letters.is_empty());
    }
    true
}

fn degree_score(s: &str) -> usize {
    s.split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '/'))
        .filter(|w| is_degree_word(w))
        .count()
}

/// Whether a line carries a cue that it heads an entry (an employer, title, school, degree or
/// place word).
fn header_cue(s: &str) -> bool {
    role_score(s) > 0 || org_score(s) > 0 || school_score(s) > 0 || degree_score(s) > 0
}

fn has_separator(s: &str) -> bool {
    s.contains(" | ")
        || s.contains(" — ")
        || s.contains(" – ")
        || s.contains('\t')
        || s.contains("   ")
}

fn items_of(lines: &[String], shapes: &DateShapes) -> Vec<Item> {
    lines
        .iter()
        .map(|l| {
            let t = l.trim();
            if t.is_empty() {
                return Item::Blank;
            }
            if let Some(b) = strip_bullet(t) {
                return Item::Bullet(b.to_string());
            }
            let date = shapes.find(t);
            let anchor = date.is_some_and(|d| {
                let rest = format!("{} {}", &t[..d.start], &t[d.end..]);
                !sentence_like(rest.trim())
            });
            Item::Text {
                text: t.to_string(),
                date,
                anchor,
            }
        })
        .collect()
}

fn is_anchor(items: &[Item], i: usize) -> bool {
    matches!(items.get(i), Some(Item::Text { anchor: true, .. }))
}

fn text_at(items: &[Item], i: usize) -> Option<&str> {
    match items.get(i) {
        Some(Item::Text { text, .. }) => Some(text),
        _ => None,
    }
}

/// Whether the text at `i` begins a new entry's header (it, or one of the next two lines,
/// carries the entry's date, with no blank line or bullet between).
fn date_follows(items: &[Item], i: usize) -> bool {
    if is_anchor(items, i) {
        return true;
    }
    let Some(t) = text_at(items, i) else {
        return false;
    };
    if !header_like(t) {
        return false;
    }
    if is_anchor(items, i + 1) {
        return true;
    }
    if let Some(t1) = text_at(items, i + 1)
        && header_like(t1)
        && is_anchor(items, i + 2)
    {
        // Two lines before the date: both must look like header lines.
        return header_cue(t) || is_place(t);
    }
    false
}

/// Join wrapped bullet lines into their bullet.
fn join_wraps(items: Vec<Item>, kind: EntryKind) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::with_capacity(items.len());
    for i in 0..items.len() {
        let item = items[i].clone();
        if let Item::Text {
            text,
            anchor: false,
            ..
        } = &item
            && let Some(Item::Bullet(prev)) = out.last_mut()
        {
            // A wrapped line: it starts in lower case, or the bullet has not ended and the line
            // does not begin the next header.
            let next_header = ends_terminal(prev)
                || date_follows(&items, i)
                || (kind != EntryKind::Job && (has_separator(text) || is_url(text.trim())))
                || (kind == EntryKind::Job && header_cue(text) && is_anchor(&items, i + 1));
            let cont = starts_lower(text) || !next_header;
            if cont {
                join_into(prev, text);
                continue;
            }
        }
        out.push(item);
    }
    out
}

fn join_into(prev: &mut String, next: &str) {
    let n = next.trim();
    if prev.ends_with('-') && prev.chars().rev().nth(1).is_some_and(char::is_alphabetic) {
        prev.push_str(n);
    } else {
        prev.push(' ');
        prev.push_str(n);
    }
}

#[derive(Debug, Default)]
struct Draft {
    header: Vec<String>,
    date: Option<String>,
    /// Lines after the date line in the header.
    after_date: usize,
    bullets: Vec<String>,
    in_body: bool,
}

/// Group items into drafts.
fn group(items: &[Item], kind: EntryKind, unplaced: &mut Vec<String>) -> Vec<Draft> {
    let mut drafts: Vec<Draft> = Vec::new();
    let mut cur: Option<Draft> = None;
    let mut blank_before = false;
    let mut prev_glyph = false;
    for (i, item) in items.iter().enumerate() {
        match item {
            Item::Blank => {
                blank_before = true;
                continue;
            }
            Item::Bullet(t) => {
                match cur.as_mut() {
                    Some(d) => {
                        d.bullets.push(t.clone());
                        d.in_body = true;
                    }
                    None => unplaced.push(t.clone()),
                }
                prev_glyph = true;
                blank_before = false;
                continue;
            }
            Item::Text {
                text, date, anchor, ..
            } => {
                let date_text = date
                    .filter(|_| *anchor)
                    .map(|d| text[d.start..d.end].to_string());
                let new_header = match cur.as_ref() {
                    None => true,
                    // Still in a header: a second date, or (after this header's date) the
                    // start of the next header (two schools with no lines between).
                    Some(d) if !d.in_body => {
                        (*anchor && d.date.is_some())
                            || (d.date.is_some()
                                && !*anchor
                                && date_follows(items, i)
                                && header_cue(text))
                    }
                    Some(d) => {
                        date_follows(items, i)
                            || (header_like(text)
                                && !starts_lower(text)
                                && match kind {
                                    EntryKind::Job => {
                                        (prev_glyph || blank_before)
                                            && header_cue(text)
                                            && d.date.is_some()
                                    }
                                    _ => prev_glyph || blank_before || has_separator(text),
                                })
                    }
                };
                if new_header {
                    if let Some(d) = cur.take() {
                        drafts.push(d);
                    }
                    cur = Some(Draft {
                        header: vec![text.clone()],
                        date: date_text,
                        ..Draft::default()
                    });
                } else if let Some(d) = cur.as_mut() {
                    if !d.in_body {
                        let room = if d.date.is_some() {
                            d.after_date < 3
                        } else {
                            d.header.len() < 4
                        };
                        if *anchor && d.date.is_none() {
                            d.header.push(text.clone());
                            d.date = date_text;
                        } else if header_like(text) && room && !starts_lower(text) {
                            d.header.push(text.clone());
                            if d.date.is_some() {
                                d.after_date += 1;
                            }
                        } else {
                            d.bullets.push(text.clone());
                            d.in_body = true;
                        }
                    } else if starts_lower(text) && !d.bullets.is_empty() && !blank_before {
                        if let Some(last) = d.bullets.last_mut() {
                            join_into(last, text);
                        }
                    } else {
                        d.bullets.push(text.clone());
                    }
                }
                prev_glyph = false;
                blank_before = false;
            }
        }
    }
    if let Some(d) = cur.take() {
        drafts.push(d);
    }
    drafts
}

/// Strong separators inside a header line.
fn split_strong(line: &str) -> Vec<String> {
    let mut parts: Vec<String> = vec![line.to_string()];
    for sep in [
        "\t", "   ", "  ", " | ", "|", " — ", " – ", " - ", " · ", " • ", " @ ",
    ] {
        parts = parts
            .into_iter()
            .flat_map(|p| p.split(sep).map(str::to_string).collect::<Vec<_>>())
            .collect();
    }
    parts
        .into_iter()
        .map(|p| tidy_piece(&p))
        .filter(|p| !p.is_empty())
        .collect()
}

fn tidy_piece(p: &str) -> String {
    let t = p
        .trim()
        .trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '|' | '–' | '—' | '-' | '·' | '•'))
        .trim();
    let t = if t.starts_with('(') && t.ends_with(')') && t.len() >= 2 {
        &t[1..t.len() - 1]
    } else {
        t
    };
    squash(t)
}

/// One header piece read.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Link(String),
    Place(String),
    Stack(String),
    Text(String),
}

/// A piece split further: a trailing place peeled off (`Acme, Seattle, WA`), and a
/// `title, employer` pair split when one side is a title and the other an employer (or a
/// school and a degree).
fn refine(piece: &str, kind: EntryKind, vocab: &[String]) -> Vec<Part> {
    if is_url(piece) {
        return vec![Part::Link(piece.to_string())];
    }
    if is_place(piece) {
        return vec![Part::Place(piece.to_string())];
    }
    if kind == EntryKind::Project && is_stack(piece, vocab) {
        return vec![Part::Stack(piece.to_string())];
    }
    let mut out: Vec<Part> = Vec::new();
    let mut body = piece.to_string();
    // A trailing place after a comma.
    let segs: Vec<&str> = piece.split(", ").collect();
    if segs.len() >= 2 {
        for take in [2usize, 1] {
            if segs.len() > take {
                let place = segs[segs.len() - take..].join(", ");
                if is_place(&place) {
                    body = segs[..segs.len() - take].join(", ");
                    out.push(Part::Place(place));
                    break;
                }
            }
        }
    }
    // ` at ` between a title and an employer.
    if kind == EntryKind::Job
        && let Some((a, b)) = body.split_once(" at ")
        && role_score(a) > 0
        && !a.trim().is_empty()
        && !b.trim().is_empty()
    {
        let mut v = vec![Part::Text(tidy_piece(a)), Part::Text(tidy_piece(b))];
        v.append(&mut out);
        return v;
    }
    // A school and a degree in one piece (`B.A., Communication, Front Range University`):
    // every comma segment on its own.
    if kind == EntryKind::Education {
        let segs: Vec<&str> = body.split(", ").collect();
        let school = segs
            .iter()
            .position(|s| school_score(s) > 0 && degree_score(s) == 0);
        let degree = segs
            .iter()
            .position(|s| degree_score(s) > 0 && school_score(s) == 0);
        if let (Some(si), Some(di)) = (school, degree)
            && si != di
        {
            let mut v: Vec<Part> = segs.iter().map(|s| Part::Text(tidy_piece(s))).collect();
            v.append(&mut out);
            return v;
        }
    }
    if let Some((a, b)) = body.split_once(", ") {
        let split = match kind {
            EntryKind::Education => false,
            _ => {
                (role_score(a) > 0 && org_score(a) == 0 && org_score(b) > 0 && role_score(b) == 0)
                    || (org_score(a) > 0
                        && role_score(a) == 0
                        && role_score(b) > 0
                        && org_score(b) == 0)
            }
        };
        if split {
            let mut v = vec![Part::Text(tidy_piece(a)), Part::Text(tidy_piece(b))];
            v.append(&mut out);
            return v;
        }
    }
    let mut v = vec![Part::Text(body)];
    v.append(&mut out);
    v
}

/// The header of one draft, read into parts (the date removed).
fn header_parts(d: &Draft, kind: EntryKind, ctx: &Ctx<'_>) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut date_done = false;
    for line in &d.header {
        let mut l = line.clone();
        if !date_done
            && let Some(dt) = d.date.as_deref()
            && let Some(at) = l.find(dt)
        {
            // The date's place becomes a column gap; commas and brackets left around it go.
            let before = l[..at].trim_end_matches([',', ' ', '(', '[', ';']);
            let after = l[at + dt.len()..].trim_start_matches([',', ' ', ')', ']', ';']);
            l = format!("{before}   {after}");
            date_done = true;
        }
        for piece in split_strong(&l) {
            parts.extend(refine(&piece, kind, ctx.vocab));
        }
    }
    parts
}

/// The order a two-piece job header was written in, when its words tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    EmployerFirst,
    TitleFirst,
}

fn decide(a: &str, b: &str) -> Option<Order> {
    let (ra, rb, oa, ob) = (role_score(a), role_score(b), org_score(a), org_score(b));
    if ra > 0 && rb == 0 {
        return Some(Order::TitleFirst);
    }
    if rb > 0 && ra == 0 {
        return Some(Order::EmployerFirst);
    }
    if oa > 0 && ob == 0 {
        return Some(Order::EmployerFirst);
    }
    if ob > 0 && oa == 0 {
        return Some(Order::TitleFirst);
    }
    // Both carry title words: the one with more employer words is the employer.
    if oa > ob && ra <= rb {
        return Some(Order::EmployerFirst);
    }
    if ob > oa && rb <= ra {
        return Some(Order::TitleFirst);
    }
    None
}

fn bullet(text: &str, file: &str) -> FoundBullet {
    FoundBullet {
        text: squash(text),
        origin: BulletOrigin::Resume {
            file: file.to_string(),
        },
        ..FoundBullet::default()
    }
}

fn coursework_of(line: &str) -> Option<Vec<String>> {
    let (label, rest) = line.split_once(':')?;
    let l = label.trim().to_lowercase();
    if !COURSEWORK_LABELS.contains(&l.as_str()) {
        return None;
    }
    Some(
        super::skills::split_items(rest)
            .into_iter()
            .filter(|c| !c.is_empty())
            .collect(),
    )
}

/// A short line that can be a field of study (`Communication`, `Interaction Design`): a few
/// capitalised words, no digits, no label, not an honour.
fn is_field(s: &str) -> bool {
    const NOT: &[&str] = &[
        "minor", "honors", "honours", "dean", "cum", "magna", "summa", "gpa", "thesis",
    ];
    let first = s.split_whitespace().next().unwrap_or("").to_lowercase();
    word_count(s) <= 5
        && !s.contains(':')
        && !s.chars().any(|c| c.is_ascii_digit())
        && s.chars().next().is_some_and(char::is_uppercase)
        && !NOT.contains(&first.as_str())
        && school_score(s) == 0
        && degree_score(s) == 0
}

/// A degree line split into the degree and its field: `B.S. in Nursing`, `BA, English`,
/// `BSc Computer Science`.
fn split_degree(d: &str) -> (String, String) {
    if let Some((a, b)) = d.split_once(" in ")
        && degree_score(a) > 0
    {
        return (tidy_piece(a), tidy_piece(b));
    }
    if let Some((a, b)) = d.split_once(", ")
        && degree_score(a) > 0
        && degree_score(b) == 0
    {
        return (tidy_piece(a), tidy_piece(b));
    }
    let mut ws = d.split_whitespace();
    if let Some(first) = ws.next() {
        let rest: Vec<&str> = ws.collect();
        if is_degree_word(first)
            && first.len() <= 6
            && !rest.is_empty()
            && !rest[0].eq_ignore_ascii_case("of")
            && degree_score(&rest.join(" ")) == 0
        {
            return (first.to_string(), rest.join(" "));
        }
    }
    (d.to_string(), String::new())
}

/// Read one section's lines as entries of `kind`.
pub fn read_entries(lines: &[String], kind: EntryKind, ctx: &Ctx<'_>) -> EntriesRead {
    let mut out = EntriesRead::default();
    let items = join_wraps(items_of(lines, ctx.shapes), kind);
    let drafts = group(&items, kind, &mut out.unplaced);
    let parsed: Vec<(Draft, Vec<Part>)> = drafts
        .into_iter()
        .map(|d| {
            let p = header_parts(&d, kind, ctx);
            (d, p)
        })
        .collect();
    // The document's own order of employer and title, from the headers whose words tell.
    let mut employer_first = 0i32;
    let mut title_first = 0i32;
    if kind == EntryKind::Job {
        for (_, parts) in &parsed {
            let texts: Vec<&str> = parts
                .iter()
                .filter_map(|p| match p {
                    Part::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect();
            if texts.len() == 2 {
                match decide(texts[0], texts[1]) {
                    Some(Order::EmployerFirst) => employer_first += 1,
                    Some(Order::TitleFirst) => title_first += 1,
                    None => {}
                }
            }
        }
    }
    let doc_order = match employer_first.cmp(&title_first) {
        std::cmp::Ordering::Greater => Some(Order::EmployerFirst),
        std::cmp::Ordering::Less => Some(Order::TitleFirst),
        std::cmp::Ordering::Equal => None,
    };
    let mut prev_name = String::new();
    for (d, parts) in parsed {
        let mut e = FoundEntry {
            kind,
            dates: d.date.clone().map(|s| squash(&s)).unwrap_or_default(),
            ..FoundEntry::default()
        };
        let mut confidence: i32 = 100;
        let mut texts: Vec<String> = Vec::new();
        for p in parts {
            match p {
                Part::Link(l) if e.link.is_empty() => e.link = l,
                Part::Place(p) if e.location.is_empty() => e.location = p,
                Part::Stack(s) => {
                    for i in super::skills::split_items(&s) {
                        if !e.skills.iter().any(|x| x.eq_ignore_ascii_case(&i)) {
                            e.skills.push(i);
                        }
                    }
                }
                Part::Link(t) | Part::Place(t) => out.unplaced.push(t),
                Part::Text(t) => texts.push(t),
            }
        }
        let mut leftovers: Vec<String> = Vec::new();
        let mut bullets: Vec<String> = d.bullets.clone();
        match kind {
            EntryKind::Job => {
                match texts.len() {
                    0 => {}
                    1 => {
                        let t = texts.remove(0);
                        // The header's only piece is `Title, Employer` (an employer without
                        // an employer word): the comma parts it.
                        let capitalised = |s: &str| {
                            s.split_whitespace().all(|w| {
                                w.chars()
                                    .next()
                                    .is_some_and(|c| c.is_uppercase() || c == '&')
                            })
                        };
                        if let Some((a, b)) = t.split_once(", ")
                            && role_score(a) > 0
                            && org_score(a) == 0
                            && role_score(b) == 0
                            && capitalised(b)
                            && word_count(b) <= 5
                        {
                            e.role = tidy_piece(a);
                            e.name = tidy_piece(b);
                        } else if role_score(&t) > 0 && org_score(&t) == 0 {
                            e.role = t;
                        } else {
                            e.name = t;
                        }
                    }
                    _ => {
                        let a = texts.remove(0);
                        let b = texts.remove(0);
                        let order = decide(&a, &b).or(doc_order);
                        match order {
                            Some(Order::TitleFirst) => {
                                e.role = a;
                                e.name = b;
                            }
                            Some(Order::EmployerFirst) => {
                                e.name = a;
                                e.role = b;
                            }
                            None => {
                                e.name = a;
                                e.role = b;
                                confidence -= 30;
                            }
                        }
                        leftovers = std::mem::take(&mut texts);
                    }
                }
                if e.name.is_empty() && !e.role.is_empty() && !prev_name.is_empty() {
                    // A second title under the same employer (a promotion).
                    e.name = prev_name.clone();
                    confidence -= 10;
                }
                if e.role.is_empty() {
                    confidence -= 20;
                }
            }
            EntryKind::Education => {
                let mut rest = Vec::new();
                for t in texts {
                    if let Some(c) = coursework_of(&t) {
                        out.coursework.extend(c);
                        continue;
                    }
                    if e.name.is_empty() && school_score(&t) > 0 {
                        e.name = t;
                    } else if e.role.is_empty() && degree_score(&t) > 0 {
                        let (deg, field) = split_degree(&t);
                        e.role = deg;
                        e.summary = field;
                    } else {
                        rest.push(t);
                    }
                }
                let mut lead: Vec<String> = Vec::new();
                for t in rest {
                    if let Some(f) = t
                        .strip_prefix("Major:")
                        .or_else(|| t.strip_prefix("Major in "))
                        .or_else(|| t.strip_prefix("Field of study:"))
                        && e.summary.is_empty()
                    {
                        e.summary = tidy_piece(f);
                    } else if e.name.is_empty() && degree_score(&t) == 0 && !is_field(&t) {
                        e.name = t;
                    } else if e.summary.is_empty() && !e.role.is_empty() && is_field(&t) {
                        // The field after its degree (`B.A., Communication, ...`).
                        e.summary = t;
                    } else if e.name.is_empty() && degree_score(&t) == 0 {
                        e.name = t;
                    } else {
                        lead.push(t);
                    }
                }
                lead.append(&mut bullets);
                bullets = lead;
                bullets.retain(|b| match coursework_of(b) {
                    Some(c) => {
                        out.coursework.extend(c);
                        false
                    }
                    None => true,
                });
                if e.role.is_empty() {
                    confidence -= 15;
                }
            }
            EntryKind::Project => {
                if !texts.is_empty() {
                    e.name = texts.remove(0);
                }
                if !texts.is_empty() {
                    e.summary = texts.remove(0);
                }
                leftovers = texts;
            }
        }
        for l in leftovers {
            if word_count(&l) >= 6 && e.summary.is_empty() {
                e.summary = l;
            } else {
                out.unplaced.push(l);
            }
        }
        if e.name.is_empty() {
            confidence -= 30;
        }
        if e.dates.is_empty() && kind != EntryKind::Project {
            confidence -= 35;
        }
        if bullets.is_empty() && kind != EntryKind::Education {
            confidence -= 10;
        }
        e.bullets = bullets.iter().map(|b| bullet(b, ctx.file)).collect();
        // The vocabulary is looked for in the header and the bullets; the skills line's own
        // items only in the bullets (`Operations` is a skill, `Clinic Operations Manager` a
        // title).
        let body = bullets.join(" ");
        let header = d.header.join(" ");
        let mut seen = skills_in(&format!("{header} {body}"), ctx.vocab, &[]);
        seen.extend(skills_in(&body, &[], ctx.listed_skills));
        for s in seen {
            if !e.skills.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                e.skills.push(s);
            }
        }
        e.confidence = confidence.clamp(0, 100) as u8;
        if !e.name.is_empty() {
            prev_name = e.name.clone();
        }
        if e.name.is_empty() && e.role.is_empty() && e.dates.is_empty() {
            // Nothing that makes an entry: the lines go back as unplaced.
            out.unplaced.extend(d.header);
            out.unplaced.extend(d.bullets);
            continue;
        }
        out.entries.push(e);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, kind: EntryKind) -> EntriesRead {
        let shapes = DateShapes::new(&[]);
        let vocab = super::super::skills::vocabulary(&nv_core::EffectiveRules::default());
        let ctx = Ctx {
            shapes: &shapes,
            vocab: &vocab,
            listed_skills: &[],
            file: "cv.pdf",
        };
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        read_entries(&lines, kind, &ctx)
    }

    #[test]
    fn employer_first_dates_right() {
        let r = read(
            "Brightwater Health Systems   Portland, OR\nRegistered Nurse, Cardiac Step-Down Unit   Jun 2019 – Present\n• Cared for 5 patients a shift\n  across two units.\n• Charted in Epic.\nMercy Ridge Hospital   Salem, OR\nStaff Nurse   2016 – 2019\n• Rotated nights.",
            EntryKind::Job,
        );
        assert_eq!(r.entries.len(), 2, "{r:?}");
        let e = &r.entries[0];
        assert_eq!(e.name, "Brightwater Health Systems");
        assert_eq!(e.role, "Registered Nurse, Cardiac Step-Down Unit");
        assert_eq!(e.location, "Portland, OR");
        assert_eq!(e.dates, "Jun 2019 – Present");
        assert_eq!(e.bullets.len(), 2);
        assert_eq!(
            e.bullets[0].text,
            "Cared for 5 patients a shift across two units."
        );
        assert_eq!(r.entries[1].name, "Mercy Ridge Hospital");
        assert!(r.unplaced.is_empty());
    }

    #[test]
    fn title_first_and_dates_alone() {
        let r = read(
            "Senior Account Executive\nLarkspur Supply Co., Denver, CO\nMarch 2020 – June 2023\n• Closed $1.2M in new business.\nAccount Executive\nLarkspur Supply Co.\n2018 – 2020\n• Built the territory.",
            EntryKind::Job,
        );
        assert_eq!(r.entries.len(), 2, "{r:?}");
        assert_eq!(r.entries[0].role, "Senior Account Executive");
        assert_eq!(r.entries[0].name, "Larkspur Supply Co.");
        assert_eq!(r.entries[0].location, "Denver, CO");
        assert_eq!(r.entries[1].bullets[0].text, "Built the territory.");
    }

    #[test]
    fn degrees() {
        assert_eq!(
            split_degree("Bachelor of Science in Nursing"),
            ("Bachelor of Science".into(), "Nursing".into())
        );
        assert_eq!(
            split_degree("B.A., English"),
            ("B.A.".into(), "English".into())
        );
        assert_eq!(
            split_degree("BSc Computer Science"),
            ("BSc".into(), "Computer Science".into())
        );
        let r = read(
            "Tidewater University — B.S. in Computer Science   2014 – 2018\nRelevant Coursework: Databases, Operating Systems\nGPA: 3.8",
            EntryKind::Education,
        );
        assert_eq!(r.entries[0].name, "Tidewater University");
        assert_eq!(r.entries[0].role, "B.S.");
        assert_eq!(r.entries[0].summary, "Computer Science");
        assert_eq!(r.coursework, vec!["Databases", "Operating Systems"]);
        assert_eq!(r.entries[0].bullets[0].text, "GPA: 3.8");
    }
}
