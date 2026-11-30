//! Zero-AI posting parser (port of `jd-parse.ts` + `lexicon.ts`), plus link parsing for the
//! canonical posting key.
//!
//! Deliberately literal: it extracts what the posting says and leaves unknowns empty, never a
//! guess. Work mode and salary reading follow `src/lib/jobs/actor.ts`.

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};

use crate::lexicon;
use crate::text::hits;
use crate::types::{
    Comp, Currency, JobType, PostingFlag, PostingFlagKind, PostingKey, SkillCategory, Target,
    Timestamp, WorkMode,
};

/// What the caller already knows about a pasted or fetched posting.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseHints {
    pub company: Option<String>,
    pub role: Option<String>,
    pub location: Option<String>,
    /// Posting URL; `None` means pasted text.
    pub source: Option<String>,
    pub posted: Option<Timestamp>,
    pub comp: Option<String>,
    pub work_mode: Option<WorkMode>,
    pub posting: Option<PostingKey>,
    /// Becomes `Target::created` (nv-core never reads the clock).
    pub now: Timestamp,
}

// ---------------------------------------------------------------------------------------------
// Regex helper: patterns are constants, but a bad one must never panic in release builds.
// ---------------------------------------------------------------------------------------------

/// A compiled constant pattern. A pattern that fails to compile matches nothing (and trips a
/// debug assertion so tests catch it).
pub(crate) struct Re(Option<Regex>);

impl Re {
    pub(crate) fn new(pattern: &str) -> Re {
        let r = Regex::new(pattern);
        debug_assert!(r.is_ok(), "bad pattern {pattern}: {r:?}");
        Re(r.ok())
    }

    pub(crate) fn is_match(&self, t: &str) -> bool {
        self.0.as_ref().is_some_and(|r| r.is_match(t))
    }

    pub(crate) fn captures<'t>(&self, t: &'t str) -> Option<Captures<'t>> {
        self.0.as_ref()?.captures(t)
    }

    pub(crate) fn captures_iter<'a>(&'a self, t: &'a str) -> impl Iterator<Item = Captures<'a>> {
        self.0.iter().flat_map(move |r| r.captures_iter(t))
    }

    pub(crate) fn find<'t>(&self, t: &'t str) -> Option<regex::Match<'t>> {
        self.0.as_ref()?.find(t)
    }

    pub(crate) fn replace_all(&self, t: &str, rep: &str) -> String {
        match &self.0 {
            Some(r) => r.replace_all(t, rep).into_owned(),
            None => t.to_string(),
        }
    }
}

macro_rules! re {
    ($vis:vis $name:ident, $pattern:expr) => {
        $vis static $name: ::std::sync::LazyLock<$crate::jd::Re> =
            ::std::sync::LazyLock::new(|| $crate::jd::Re::new($pattern));
    };
}
pub(crate) use re;

// ---------------------------------------------------------------------------------------------
// Matching helpers shared with `skills` and `tailor`
// ---------------------------------------------------------------------------------------------

/// Case-sensitive `hits`: `term` occurs with the same capitals at ASCII word boundaries,
/// optionally followed by a plural `s`. Used for lexicon terms that are also English words.
pub(crate) fn hits_exact(text: &str, term: &str) -> bool {
    let t = term.trim();
    if t.is_empty() {
        return false;
    }
    let hay = text.as_bytes();
    let boundary = |i: usize| i >= hay.len() || !hay[i].is_ascii_alphanumeric();
    let mut from = 0;
    while let Some(off) = text.get(from..).and_then(|rest| rest.find(t)) {
        let start = from + off;
        let end = start + t.len();
        let before_ok = start == 0 || !hay[start - 1].is_ascii_alphanumeric();
        let after_ok = boundary(end) || (hay.get(end) == Some(&b's') && boundary(end + 1));
        if before_ok && after_ok {
            return true;
        }
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// A lexicon term occurs in `text`: case-sensitively for the English-word terms, else as `hits`.
pub(crate) fn term_in(text: &str, term: &str) -> bool {
    if lexicon::is_case_sensitive(term) {
        hits_exact(text, term)
    } else {
        hits(text, term)
    }
}

/// [`locate_in`] for one needle (it folds `text` itself).
#[cfg(test)]
pub(crate) fn locate(text: &str, needle: &str, exact: bool) -> Option<(usize, usize)> {
    locate_in(text, &text.to_ascii_lowercase(), needle, exact)
}

/// Byte span of the first occurrence of an ASCII `needle` in `text` with `hits` boundaries,
/// compared ignoring ASCII case unless `exact`. The span excludes a trailing plural `s`.
/// `None` for no match or a non-ASCII needle. `folded` is the caller's
/// `text.to_ascii_lowercase()` (same length, same offsets), made once for many needles (round 4
/// correction, item 4); the needle is found with `str::find` rather than a comparison at every
/// byte.
pub(crate) fn locate_in(
    text: &str,
    folded: &str,
    needle: &str,
    exact: bool,
) -> Option<(usize, usize)> {
    let n = needle.trim();
    if n.is_empty() || !n.is_ascii() || folded.len() != text.len() {
        return None;
    }
    let n_folded;
    let (hay_s, n) = if exact {
        (text, n)
    } else {
        n_folded = n.to_ascii_lowercase();
        (folded, n_folded.as_str())
    };
    let hay = hay_s.as_bytes();
    let boundary = |i: usize| i >= hay.len() || !hay[i].is_ascii_alphanumeric();
    let mut from = 0;
    while let Some(off) = hay_s.get(from..).and_then(|rest| rest.find(n)) {
        let start = from + off;
        let end = start + n.len();
        let before_ok = start == 0 || !hay[start - 1].is_ascii_alphanumeric();
        let after_ok = boundary(end) || (hay.get(end) == Some(&b's') && boundary(end + 1));
        if before_ok && after_ok && text.is_char_boundary(start) && text.is_char_boundary(end) {
            return Some((start, end));
        }
        from = start + hay_s[start..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Portals and posting keys: moved to `crate::portal` (round 3), re-exported here unchanged.

pub use crate::portal::{detect_portal, posting_key};

// ---------------------------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------------------------

re!(
    MUST,
    r"(?i)^(requirements?|required (qualifications?|skills( and experience)?)|qualifications?|minimum qualifications?|basic qualifications?|what you('|’)?ll need|what you will need|what you need|what we('|’)?re looking for|what we are looking for|who you are|you have|you('|’)?ll have|must[- ]haves?|about you|skills( and experience)?|what you bring|your background)\b"
);
re!(
    NICE,
    r"(?i)^(nice[- ]to[- ]haves?|preferred( qualifications?| skills| experience)?|desired( qualifications?| skills)?|bonus( points)?|pluses|it('|’)?s a plus|extra credit|ideally|even better|great to have|good to have)\b"
);
re!(
    OTHER,
    r"(?i)^(responsibilities|key responsibilities|your responsibilities|duties|what you('|’)?ll do|what you will do|what you('|’)?ll be doing|what you will be doing|the role|about (the|us|this)|benefits|perks|compensation|our (team|mission|values|stack)|why |how to apply|equal opportunity|location|salary|the team|in this role|day[- ]to[- ]day|what we offer)\b"
);
re!(pub(crate) BULLET_LINE, r"^\s*(?:[-*•·▪◦–—]|\d+[.)])\s+");
// `## Requirements`, and a bold `**Requirements**` (the tail is cut by `HEADING_TAIL`).
re!(pub(crate) HEADING_HASH, r"^(?:#+|\*\*|__)\s*");
re!(pub(crate) HEADING_TAIL, r"[:*_]+$");

fn clean_line(l: &str) -> String {
    let stripped = BULLET_LINE.replace_all(l, "");
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct Sections {
    must: Vec<String>,
    nice: Vec<String>,
    body: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Must,
    Nice,
    Other,
}

fn sections(text: &str) -> Sections {
    let mut s = Sections {
        must: Vec::new(),
        nice: Vec::new(),
        body: Vec::new(),
    };
    let mut mode = Mode::Other;
    let mut saw_bullet = false;
    for raw in text.lines() {
        let line = clean_line(raw);
        if line.is_empty() {
            continue;
        }
        let head = HEADING_HASH.replace_all(&line, "");
        let head = HEADING_TAIL.replace_all(&head, "");
        let head = head.trim();
        let is_heading = head.chars().count() <= 60 && !head.ends_with(['.', '!', '?']);
        if is_heading && NICE.is_match(head) {
            mode = Mode::Nice;
            saw_bullet = false;
            continue;
        }
        if is_heading && MUST.is_match(head) {
            mode = Mode::Must;
            saw_bullet = false;
            continue;
        }
        if is_heading && OTHER.is_match(head) {
            mode = Mode::Other;
            continue;
        }
        let bullet = BULLET_LINE.is_match(raw);
        // A bulleted list ends at the first plain line after it, and a question is never a
        // requirement.
        if mode != Mode::Other && ((saw_bullet && !bullet) || line.ends_with('?')) {
            mode = Mode::Other;
        }
        if bullet {
            saw_bullet = true;
        }
        match mode {
            Mode::Must => s.must.push(line),
            Mode::Nice => s.nice.push(line),
            Mode::Other => s.body.push(line),
        }
    }
    s
}

// ---------------------------------------------------------------------------------------------
// Questions and flags
// ---------------------------------------------------------------------------------------------

re!(
    ASKS,
    r"(?i)^(why|what|how|tell us|describe|share|which|when have|where do)\b"
);
re!(
    PROMPT,
    r"(?i)^(tell us about|describe a|please (describe|share|explain|tell)|in \d+ words)"
);
re!(YOU, r"(?i)\b(you|your)\b");

/// Essay prompts found in the text.
pub fn find_questions(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = clean_line(raw);
        let n = line.chars().count();
        if !(18..=260).contains(&n) {
            continue;
        }
        let asks = line.ends_with('?') && ASKS.is_match(&line);
        let prompt = PROMPT.is_match(&line);
        if (asks || prompt) && YOU.is_match(&line) && !out.contains(&line) {
            out.push(line);
            if out.len() >= 8 {
                break;
            }
        }
    }
    out
}

re!(
    CLEARANCE,
    r"(security clearance|ts/sci|top secret|secret clearance|polygraph)"
);
re!(
    CITIZEN,
    r"(u\.?s\.? citizen(ship)? (is )?required|must be a u\.?s\.? citizen|citizens only)"
);
re!(
    NO_SPONSOR_FLAG,
    r"(not (able|in a position) to sponsor|no (visa )?sponsorship|unable to sponsor|without sponsorship)"
);
re!(YEARS_PLUS, r"(\d{1,2})\s*\+\s*(?:years?|yrs?)\b");
re!(
    YEARS_MIN,
    r"(?:at least|minimum(?: of)?|min\.?)\s+(\d{1,2})\s*(?:years?|yrs?)\b"
);
re!(
    YEARS_RANGE,
    r"(\d{1,2})\s*(?:-|–|to)\s*\d{1,2}\s*(?:years?|yrs?)(?: of)?(?: \w+){0,2} experience"
);
re!(
    ONSITE,
    r"(on-?site|in[- ]office|in person)\b.{0,40}(5 days|five days|full[- ]time|required)"
);
re!(
    ABROAD,
    r"(canada|toronto|vancouver|london|united kingdom|\buk\b|germany|berlin|india|bengaluru|bangalore|singapore|dublin|ireland|france|paris|australia|sydney|japan|tokyo|mexico|brazil|netherlands|amsterdam|poland|spain|european union|europe)"
);
re!(
    CLOSED,
    r"(no longer accepting applications|this (job|position|posting|role) (is|has been) (no longer|closed|filled)|job (not found|has expired)|position has been filled|posting (has )?expired)"
);
re!(STALE_TEXT, r"posted (\d{1,3})\+? days ago");

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        if start && c.is_alphanumeric() {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        start = !c.is_alphanumeric();
    }
    out
}

/// Days after which a posting is flagged as possibly stale.
const STALE_DAYS: i64 = 30;

/// Clearance, citizenship, country, experience, onsite, stale, closed.
pub fn find_flags(text: &str, location: &str) -> Vec<PostingFlag> {
    let mut b = Vec::new();
    let flag = |kind, note: String, hard| PostingFlag { kind, note, hard };
    let t = text.to_lowercase();
    if CLEARANCE.is_match(&t) {
        b.push(flag(
            PostingFlagKind::Clearance,
            "Mentions a security clearance".into(),
            true,
        ));
    }
    if CITIZEN.is_match(&t) {
        b.push(flag(
            PostingFlagKind::Citizenship,
            "Citizenship requirement stated".into(),
            true,
        ));
    }
    if NO_SPONSOR_FLAG.is_match(&t) {
        b.push(flag(
            PostingFlagKind::Citizenship,
            "No visa sponsorship offered".into(),
            false,
        ));
    }
    // Only a stated floor counts: "5+ years", "at least 5 years", "3-5 years of experience".
    // A company describing its own "10 years of experience" does not.
    let years: Vec<u32> = [&*YEARS_PLUS, &*YEARS_MIN, &*YEARS_RANGE]
        .iter()
        .flat_map(|re| re.captures_iter(&t).collect::<Vec<_>>())
        .filter_map(|c| c.get(1)?.as_str().parse::<u32>().ok())
        .filter(|n| *n > 0 && *n < 30)
        .collect();
    if let Some(max) = years.iter().copied().max()
        && max >= 5
    {
        b.push(flag(
            PostingFlagKind::Experience,
            format!("Asks for {max}+ years of experience"),
            max >= 8,
        ));
    }
    if ONSITE.is_match(&t) {
        b.push(flag(
            PostingFlagKind::Onsite,
            "Full-time on-site".into(),
            false,
        ));
    }
    let loc = location.to_lowercase();
    if let Some(c) = ABROAD.captures(&loc).and_then(|c| c.get(1)) {
        b.push(flag(
            PostingFlagKind::Country,
            format!(
                "Role is located in {}; work-authorization answers are about that country",
                title_case(c.as_str())
            ),
            false,
        ));
    }
    if let Some(days) = STALE_TEXT
        .captures(&t)
        .and_then(|c| c.get(1)?.as_str().parse::<i64>().ok())
        && days >= STALE_DAYS
    {
        b.push(flag(
            PostingFlagKind::Stale,
            format!("Posted {days} days ago"),
            false,
        ));
    }
    if CLOSED.is_match(&t) {
        b.push(flag(
            PostingFlagKind::Closed,
            "The posting says it is closed".into(),
            true,
        ));
    }
    b
}

// ---------------------------------------------------------------------------------------------
// Work mode and pay (actor.ts rules, then jd-parse.ts's looser fallback)
// ---------------------------------------------------------------------------------------------

re!(W_HYBRID, r"(?i)\bhybrid\b");
re!(W_REMOTE, r"(?i)\b(remote|work from home|wfh|anywhere)\b");
re!(
    W_ONSITE,
    r"(?i)\b(on-site|onsite|on site|in-office|in office)\b"
);
re!(
    D_HYBRID,
    r"(?i)\bhybrid (role|position|working|work|model|schedule|setup|set-up|arrangement|policy|environment)\b|\b\d (days?|x) (a|per) week (in|at) (the|our) office\b"
);
re!(
    D_REMOTE,
    r"(?i)\b(fully|100%|completely|entirely) remote\b|\bremote[- ](first|only)\b|\bthis (is a|role is|position is) remote\b|\bremote (role|position|job)\b|\bwork from anywhere\b"
);
re!(
    D_ONSITE,
    r"(?i)\b(fully|100%) (on-site|onsite|in[- ]office)\b|\bthis (is an?|role is|position is) (on-site|onsite|in[- ]office)\b|\b(on-site|onsite) (role|position|job)\b"
);
re!(L_REMOTE, r"(?i)\b(fully |100% )?remote\b");
re!(L_ONSITE, r"(?i)\b(on-?site|in[- ]office)\b");

/// Clear words (`hybrid`, `remote`, `on-site`) in a short field such as a title or location.
pub(crate) fn mode_from_words(text: &str) -> Option<WorkMode> {
    if W_HYBRID.is_match(text) {
        Some(WorkMode::Hybrid)
    } else if W_REMOTE.is_match(text) {
        Some(WorkMode::Remote)
    } else if W_ONSITE.is_match(text) {
        Some(WorkMode::Onsite)
    } else {
        None
    }
}

/// Only explicit phrases in a description ("fully remote", "hybrid schedule", "on-site role").
pub(crate) fn mode_from_description(text: &str) -> Option<WorkMode> {
    if D_HYBRID.is_match(text) {
        Some(WorkMode::Hybrid)
    } else if D_REMOTE.is_match(text) {
        Some(WorkMode::Remote)
    } else if D_ONSITE.is_match(text) {
        Some(WorkMode::Onsite)
    } else {
        None
    }
}

pub fn guess_work_mode(text: &str, location: &str) -> Option<WorkMode> {
    if let Some(m) = mode_from_words(location).or_else(|| mode_from_description(text)) {
        return Some(m);
    }
    // jd-parse.ts: plain words near the top of the posting.
    let head: String = text.chars().take(2500).collect();
    let t = format!("{location} {head}");
    if W_HYBRID.is_match(&t) {
        Some(WorkMode::Hybrid)
    } else if L_REMOTE.is_match(&t) {
        Some(WorkMode::Remote)
    } else if L_ONSITE.is_match(&t) {
        Some(WorkMode::Onsite)
    } else {
        None
    }
}

re!(
    COMP,
    r"(?i)[$€£]\s?\d{2,3}(?:,\d{3}|k)(?:\.\d+)?\s*(?:-|–|—|to)\s*[$€£]?\s?\d{2,3}(?:,\d{3}|k)(?:\.\d+)?(?:\s*(?:/|per)\s*(?:year|yr|hour|hr))?"
);

/// Display form of a salary range found in the text, or `""`.
pub fn guess_comp(text: &str) -> String {
    COMP.find(text)
        .map(|m| m.as_str().split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

re!(HOURLY, r"/\s*(hr|hour)|per hour|hourly|/h\b");
re!(MONTHLY, r"/\s*(mo|month)|per month|monthly");
re!(SYMBOL, r"(\$|€|£|\busd\b|\beur\b|\bgbp\b)");
re!(FOREIGN_DOLLAR, r"\b(ca|au|nz|sg|hk)\$");
re!(AMOUNT, r"(\d[\d,]*(?:\.\d+)?)\s*(k)?");

/// Read annual amounts and the currency out of a pay string (port of `actor.ts` `readAmounts`):
/// hourly figures are scaled by 2080, monthly by 12; stray small numbers are ignored.
pub(crate) fn comp_from_text(display: &str) -> Comp {
    let t = display.to_lowercase();
    let hourly = HOURLY.is_match(&t);
    let monthly = MONTHLY.is_match(&t);
    let foreign = FOREIGN_DOLLAR.is_match(&t);
    let currency = if foreign {
        None
    } else {
        SYMBOL
            .captures(&t)
            .and_then(|c| c.get(1))
            .and_then(|m| match m.as_str() {
                "$" | "usd" => Some(Currency::Usd),
                "€" | "eur" => Some(Currency::Eur),
                "£" | "gbp" => Some(Currency::Gbp),
                _ => None,
            })
    };
    let mut values: Vec<u64> = Vec::new();
    for c in AMOUNT.captures_iter(&t) {
        let Some(n) = c
            .get(1)
            .and_then(|m| m.as_str().replace(',', "").parse::<f64>().ok())
        else {
            continue;
        };
        if !n.is_finite() || n <= 0.0 {
            continue;
        }
        let mut v = if c.get(2).is_some() { n * 1000.0 } else { n };
        if hourly {
            v *= 2080.0;
        } else if monthly {
            v *= 12.0;
        } else if v < 1000.0 {
            continue;
        }
        if v < 1e12 {
            values.push(v.round() as u64);
        }
    }
    Comp {
        display: display.trim().to_string(),
        low: values.iter().copied().min(),
        high: values.iter().copied().max(),
        currency,
    }
}

// ---------------------------------------------------------------------------------------------
// Job type, header, parse
// ---------------------------------------------------------------------------------------------

re!(
    T_ML,
    r"(machine learning|\bml\b|\bai\b|llm|applied scientist|research engineer)"
);
re!(T_DATA, r"(data scien|data analy|analytics|data engineer)");
re!(T_MOBILE, r"(ios|android|mobile)");
re!(T_FULL, r"(full[- ]?stack)");
re!(T_FRONT, r"(front[- ]?end|ui engineer|web developer)");
re!(
    T_BACK,
    r"(back[- ]?end|platform|infrastructure|api|systems)"
);
re!(
    T_DEVTOOLS,
    r"(devtools|developer experience|tooling|devops|sre|reliability)"
);
re!(T_SOFT, r"(software|engineer|developer)");

pub fn guess_job_type(role: &str, tech: &[String]) -> JobType {
    let r = role.to_lowercase();
    let has = |xs: &[&str]| {
        xs.iter()
            .any(|x| tech.iter().any(|t| t.to_lowercase() == *x))
    };
    if T_ML.is_match(&r) {
        return JobType::MlAi;
    }
    if T_DATA.is_match(&r) {
        return JobType::DataScience;
    }
    if T_MOBILE.is_match(&r) {
        return JobType::Mobile;
    }
    if T_FULL.is_match(&r) {
        return JobType::Fullstack;
    }
    if T_FRONT.is_match(&r) {
        return JobType::Frontend;
    }
    if T_BACK.is_match(&r) {
        return JobType::Backend;
    }
    if T_DEVTOOLS.is_match(&r) {
        return JobType::Devtools;
    }
    if T_SOFT.is_match(&r) {
        let fe = has(&["react", "next.js", "vue", "css"]);
        let be = has(&["postgresql", "postgres", "go", "java", "aws", "python"]);
        return match (fe, be) {
            (true, true) => JobType::Fullstack,
            (true, false) => JobType::Frontend,
            (false, true) => JobType::Backend,
            (false, false) => JobType::Fullstack,
        };
    }
    JobType::Other
}

re!(HEAD_AT, r"^(.{3,70}?)\s+(?:at|@)\s+([A-Z][\w&.' -]{1,40})$");
re!(HEAD_SEP, r"^([A-Z][\w&.' ]{1,40}?)\s*[-–—|:]\s*(.{3,70})$");
re!(
    ROLE_WORD,
    r"(?i)(engineer|developer|designer|analyst|manager|scientist|specialist|intern|lead|associate)"
);
re!(
    ROLE_LINE,
    r"(?i)(engineer|developer|designer|analyst|manager|scientist|specialist|intern|associate|coordinator)"
);
re!(CO, r"\b(?:about|join|at)\s+([A-Z][A-Za-z0-9&.]{2,24})\b");

/// Title line heuristics for a raw paste: "Role at Company", "Company — Role", first line.
fn guess_header(text: &str) -> (String, String) {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(8)
        .collect();
    for l in &lines {
        if let Some(c) = HEAD_AT.captures(l)
            && let (Some(role), Some(co)) = (c.get(1), c.get(2))
        {
            return (co.as_str().trim().into(), role.as_str().trim().into());
        }
        if let Some(c) = HEAD_SEP.captures(l)
            && let (Some(co), Some(role)) = (c.get(1), c.get(2))
            && ROLE_WORD.is_match(role.as_str())
        {
            return (co.as_str().trim().into(), role.as_str().trim().into());
        }
    }
    let role = lines
        .iter()
        .find(|l| l.chars().count() < 80 && ROLE_LINE.is_match(l))
        .map(|l| l.to_string())
        .unwrap_or_default();
    let company = CO
        .captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default();
    (company, role)
}

re!(
    LOCATION,
    r"(?i)(?:location|based in)\s*[:\-]\s*([^\n]{3,60})"
);

fn non_empty(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn uniq_push(v: &mut Vec<String>, s: &str) {
    if !v.iter().any(|x| x == s) {
        v.push(s.to_string());
    }
}

/// Parse posting text into a `Target`: header guess, must-have and nice-to-have sections,
/// lexicon terms, domains, essay questions, flags, work mode, comp.
pub fn parse_posting(text: &str, hints: &ParseHints) -> Target {
    let raw = text.replace('\r', "").trim().to_string();
    let (head_company, head_role) = guess_header(&raw);
    let company = non_empty(&hints.company)
        .or_else(|| (!head_company.is_empty()).then_some(head_company))
        .unwrap_or_else(|| "Unknown company".into());
    let role = non_empty(&hints.role)
        .or_else(|| (!head_role.is_empty()).then_some(head_role))
        .unwrap_or_else(|| "Unknown role".into());
    let Sections { must, nice, body } = sections(&raw);
    let low = raw.to_lowercase();
    // Round 4 correction (item 4): every vocabulary term is looked up in one index of the
    // text's words instead of a scan of the whole text per term (same matches).
    let low_words = crate::text::WordIndex::new(&low);
    let raw_words = crate::text::WordIndex::new(&raw);

    let mut tech = Vec::new();
    let mut tools = Vec::new();
    for (term, cat) in lexicon::all_terms() {
        let found = if lexicon::is_case_sensitive(term) {
            raw_words.contains(term)
        } else {
            low_words.contains(&term.to_lowercase())
        };
        if found {
            if cat == SkillCategory::ToolsPlatforms {
                uniq_push(&mut tools, term);
            } else {
                uniq_push(&mut tech, term);
            }
        }
    }
    // The topics in force (round 5: with the user's changes, `lexicon::topics`).
    let domains: Vec<String> = lexicon::topics()
        .into_iter()
        .filter(|d| low_words.contains(d))
        .collect();

    let location = non_empty(&hints.location)
        .or_else(|| {
            LOCATION
                .captures(&raw)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().trim().to_string())
        })
        .unwrap_or_default();
    let source = non_empty(&hints.source).unwrap_or_else(|| "pasted".into());
    let summary_src = body
        .iter()
        .find(|l| l.chars().count() > 80)
        .or(must.first())
        .cloned()
        .unwrap_or_default();

    let mut flags = find_flags(&raw, &location);
    if let Some(posted) = hints.posted {
        let days = hints.now.secs_since(posted) / 86_400;
        if days >= STALE_DAYS && !flags.iter().any(|f| f.kind == PostingFlagKind::Stale) {
            flags.push(PostingFlag {
                kind: PostingFlagKind::Stale,
                note: format!("Posted {days} days ago"),
                hard: false,
            });
        }
    }

    let id = {
        let s = slug(&format!("{company}-{role}"));
        if s.is_empty() {
            format!("target-{}", hints.now.unix())
        } else {
            s
        }
    };
    let posting = hints.posting.clone().or_else(|| posting_key(&source));
    let portal = posting
        .as_ref()
        .map(|k| k.portal)
        .unwrap_or_else(|| detect_portal(&source));

    Target {
        id,
        created: hints.now,
        posting,
        company,
        role,
        portal,
        work_mode: hints.work_mode.or_else(|| guess_work_mode(&raw, &location)),
        posted: hints.posted,
        comp: non_empty(&hints.comp).unwrap_or_else(|| guess_comp(&raw)),
        tech,
        tools,
        domains,
        summary: summary_src.chars().take(320).collect(),
        must_haves: must.into_iter().take(14).collect(),
        keywords: Vec::new(),
        nice_to_haves: nice.into_iter().take(10).collect(),
        questions: find_questions(&raw),
        form_questions: Vec::new(),
        flags,
        location,
        source,
        raw,
        tailoring_notes: String::new(),
    }
}

re!(SPLIT, r"\n\s*-{3,}\s*\n");

/// Several postings in one paste, separated by a line of `---`.
pub fn split_postings(text: &str) -> Vec<String> {
    let t = text.replace('\r', "");
    let parts: Vec<String> = match &SPLIT.0 {
        Some(r) => r.split(&t).map(|s| s.trim().to_string()).collect(),
        None => vec![t.trim().to_string()],
    };
    parts
        .into_iter()
        .filter(|s| s.chars().count() > 40)
        .collect()
}

/// The text matched against themes: role, company, summary, must/nice lines, raw.
pub fn posting_text(t: &Target) -> String {
    [t.role.as_str(), t.company.as_str(), t.summary.as_str()]
        .into_iter()
        .map(str::to_string)
        .chain(t.must_haves.iter().cloned())
        .chain(t.nice_to_haves.iter().cloned())
        .chain(std::iter::once(t.raw.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Kebab slug: lower case ASCII letters and digits, other runs become `-`, trimmed, at most 60.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let trimmed = out.trim_end_matches('-');
    trimmed
        .chars()
        .take(60)
        .collect::<String>()
        .trim_end_matches('-')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(
            slug("Fernway — Senior Platform Engineer!"),
            "fernway-senior-platform-engineer"
        );
        assert_eq!(slug("  "), "");
    }

    #[test]
    fn exact_and_locate() {
        assert!(hits_exact("Strong Go skills", "Go"));
        assert!(!hits_exact("go further", "Go"));
        assert!(!hits_exact("Google", "Go"));
        assert!(hits_exact("REST APIs", "REST"));
        assert!(!hits_exact("the rest of us", "REST"));
        assert_eq!(
            locate("We use postgres daily", "Postgres", false),
            Some((7, 15))
        );
        assert_eq!(locate("We use postgres daily", "Postgres", true), None);
        assert_eq!(locate("Several APIs", "api", false), Some((8, 11)));
        assert_eq!(locate("surrender", "render", false), None);
        assert_eq!(locate("héllo Rust", "rust", false), Some((7, 11)));
        assert_eq!(locate("x", "longer", false), None);
    }
}
