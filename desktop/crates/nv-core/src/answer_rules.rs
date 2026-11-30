//! The round-3 answer rules (§4.4): ordered preferences, start and pay rules, self-ratings,
//! phone type, languages, worked-here-before, standing legal answers, and reconciling the rows
//! a résumé parser filled in. `answers::build_fill_plan` calls these; each one returns `None`
//! (needs you) rather than guess.
//!
//! Every option is chosen by its text, never by its position in a list, and only on a unique
//! match: a value that could be two options is the user's to pick.
//!
//! Owner: C (fill engine).

use serde::{Deserialize, Serialize};

use crate::answers::normalize_question;
use crate::types::{
    LanguageLevel, PhoneDevice, Rung, SalaryRule, SelfRatingRule, StandingAnswer, StartRule,
    Timestamp, WorkedBefore,
};

/// Text as these rules compare it (`answers::normalize_question`, with `&` read as `and`).
fn key(s: &str) -> String {
    normalize_question(&s.replace('&', " and "))
}

fn has_phrase(k: &str, phrase: &str) -> bool {
    let p = key(phrase);
    !p.is_empty() && format!(" {k} ").contains(&format!(" {p} "))
}

/// Placeholder options a select shows before anything is chosen.
fn is_placeholder(o: &str) -> bool {
    let k = key(o);
    k.is_empty()
        || matches!(
            k.as_str(),
            "select"
                | "select one"
                | "select an option"
                | "please select"
                | "choose"
                | "choose one"
                | "choose an option"
                | "none selected"
        )
}

/// The first entry of `order` that `options` offers, by a unique match (how-you-heard, field of
/// study, location preference): an option equal to the entry, else the only option holding the
/// entry's words (`Company website` -> `Online > Company Website`). An entry that matches two
/// options is skipped. `None` when nothing in `order` matches exactly one option.
pub fn first_offered(order: &[String], options: &[String]) -> Option<String> {
    for entry in order {
        let e = key(entry);
        if e.is_empty() {
            continue;
        }
        let exact: Vec<&String> = options.iter().filter(|o| key(o) == e).collect();
        if exact.len() == 1 {
            return Some(exact[0].clone());
        }
        if exact.len() > 1 {
            continue;
        }
        let within: Vec<&String> = options
            .iter()
            .filter(|o| !is_placeholder(o) && has_phrase(&key(o), entry))
            .collect();
        if within.len() == 1 {
            return Some(within[0].clone());
        }
    }
    None
}

/// Phrases that place an option on the self-rating ladder.
const RUNG_PHRASES: &[(Rung, &[&str])] = &[
    (
        Rung::None,
        &[
            "no experience",
            "none",
            "never used",
            "no knowledge",
            "not familiar",
            "no exposure",
        ],
    ),
    (
        Rung::Limited,
        &[
            "limited",
            "basic",
            "beginner",
            "novice",
            "little experience",
            "some exposure",
            "elementary",
            "awareness",
        ],
    ),
    (
        Rung::Working,
        &[
            "demonstrated",
            "intermediate",
            "working knowledge",
            "moderate",
            "competent",
            "routine",
            "predictable",
        ],
    ),
    (
        Rung::Advanced,
        &[
            "extensive",
            "advanced",
            "independently",
            "wide range",
            "proficient",
            "highly experienced",
            "significant experience",
        ],
    ),
    (
        Rung::Expert,
        &[
            "expert",
            "mastered",
            "mastery",
            "authority",
            "thought leader",
        ],
    ),
];

/// The rung an option names: exactly one rung's phrases, else `None`.
pub fn rung_of(option: &str) -> Option<Rung> {
    let k = key(option);
    let hits: Vec<Rung> = RUNG_PHRASES
        .iter()
        .filter(|(_, ps)| ps.iter().any(|p| has_phrase(&k, p)))
        .map(|(r, _)| *r)
        .collect();
    // "No experience but willing to learn" names one rung even if a later word is generic.
    match hits.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// A self-rating scale answered by the rule: options mapped to `Rung`s by a phrase lexicon (a
/// scale that does not map completely, or maps two options to one rung, is `None`), picked by
/// exact option text, never by position; `current` is kept when `rule.keep_prefilled` and it is
/// one of the options. The rung is the subject's override, else the rule's default; a scale
/// without that rung is `None`.
pub fn rate_on_scale(
    rule: &SelfRatingRule,
    subject: &str,
    options: &[String],
    current: &str,
) -> Option<String> {
    if rule.keep_prefilled
        && !current.trim().is_empty()
        && !is_placeholder(current)
        && let Some(o) = options.iter().find(|o| key(o) == key(current))
    {
        return Some(o.clone());
    }
    let real: Vec<&String> = options.iter().filter(|o| !is_placeholder(o)).collect();
    if real.len() < 2 {
        return None;
    }
    let mut mapped: Vec<(Rung, &String)> = Vec::with_capacity(real.len());
    for o in real {
        let r = rung_of(o)?;
        if mapped.iter().any(|(m, _)| *m == r) {
            return None;
        }
        mapped.push((r, o));
    }
    let s = key(subject);
    let target = rule
        .overrides
        .iter()
        .filter(|ov| {
            let k = key(&ov.subject);
            !k.is_empty() && (k == s || has_phrase(&s, &ov.subject))
        })
        .max_by_key(|ov| key(&ov.subject).len())
        .map(|ov| ov.rung)
        .or(rule.default)?;
    mapped
        .iter()
        .find(|(r, _)| *r == target)
        .map(|(_, o)| (*o).clone())
}

/// A start rule resolved for one day: the date a date field gets and the phrase a text field
/// gets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedStart {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// `Two weeks after an offer`, `Immediately`, `December 1, 2026`.
    pub phrase: String,
}

const NUMBER_WORDS: &[&str] = &[
    "Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten",
    "Eleven", "Twelve",
];

const MONTHS: &[&str] = &[
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn long_date(t: Timestamp) -> String {
    let d = t.inner().date();
    let m = MONTHS
        .get(usize::from(u8::from(d.month())).saturating_sub(1))
        .copied()
        .unwrap_or_default();
    format!("{m} {}, {}", d.day(), d.year())
}

fn day_start(t: Timestamp) -> Timestamp {
    Timestamp::parse(&t.date_string()).unwrap_or(t)
}

impl StartRule {
    /// The start this rule gives `today`, never before `earliest_allowed` (a date picker's
    /// minimum). `WeeksAfterOffer(n)` on a date field is `n` weeks from today (the offer is not
    /// known yet, so "available now" would overstate it). A `Date` that does not parse gives an
    /// empty date and the text as written.
    pub fn resolve(&self, today: Timestamp, earliest_allowed: Option<Timestamp>) -> ResolvedStart {
        let today = day_start(today);
        let floor = |t: Timestamp| match earliest_allowed.map(day_start) {
            Some(e) if e > t => e,
            _ => t,
        };
        match self {
            StartRule::Immediately => ResolvedStart {
                date: floor(today).date_string(),
                phrase: "Immediately".into(),
            },
            StartRule::WeeksAfterOffer(n) => {
                let date = floor(today.add_secs(i64::from(*n) * 7 * 86_400));
                let count = NUMBER_WORDS
                    .get(usize::from(*n))
                    .map_or_else(|| n.to_string(), |w| (*w).to_string());
                let unit = if *n == 1 { "week" } else { "weeks" };
                ResolvedStart {
                    date: date.date_string(),
                    phrase: format!("{count} {unit} after an offer"),
                }
            }
            StartRule::Date(s) => match Timestamp::parse(s) {
                Ok(t) => {
                    let d = floor(day_start(t));
                    ResolvedStart {
                        date: d.date_string(),
                        phrase: long_date(d),
                    }
                }
                Err(_) => ResolvedStart {
                    date: String::new(),
                    phrase: s.trim().to_string(),
                },
            },
        }
    }
}

/// The pay figure for one field: a single field gets `figure`, a from/min field `low`, a to/max
/// field `high`. `None` when the rule has no number for that field. Digits only (`100000`).
pub fn salary_for(rule: &SalaryRule, label: &str) -> Option<String> {
    let k = key(label);
    let words: Vec<&str> = k.split(' ').collect();
    let any = |ws: &[&str]| ws.iter().any(|w| has_phrase(&k, w));
    let low = any(&[
        "from",
        "min",
        "minimum",
        "lowest",
        "lower",
        "low end",
        "range start",
    ]);
    let high = any(&[
        "max",
        "maximum",
        "highest",
        "upper",
        "high end",
        "range end",
    ]) || words.last() == Some(&"to");
    let n = match (low, high) {
        (true, false) => rule.low,
        (false, true) => rule.high,
        (false, false) => rule.figure,
        (true, true) => None,
    }?;
    Some(n.to_string())
}

/// ISO 4217 codes and their canonical English names.
const CURRENCIES: &[(&str, &[&str])] = &[
    ("USD", &["US Dollar", "United States Dollar", "U.S. Dollar"]),
    ("EUR", &["Euro"]),
    (
        "GBP",
        &["British Pound", "Pound Sterling", "British Pound Sterling"],
    ),
    ("CAD", &["Canadian Dollar"]),
    ("AUD", &["Australian Dollar"]),
    ("NZD", &["New Zealand Dollar"]),
    ("CHF", &["Swiss Franc"]),
    ("JPY", &["Japanese Yen", "Yen"]),
    ("INR", &["Indian Rupee"]),
    ("SGD", &["Singapore Dollar"]),
    ("SEK", &["Swedish Krona"]),
    ("NOK", &["Norwegian Krone"]),
    ("DKK", &["Danish Krone"]),
    ("PLN", &["Polish Zloty"]),
    ("MXN", &["Mexican Peso"]),
    ("BRL", &["Brazilian Real"]),
    ("ILS", &["Israeli New Shekel", "Israeli Shekel"]),
];

/// The currency option for an ISO code (`USD`), by exact code or canonical name with a unique
/// hit: an option that is the code, else one that is a name, else one that is the code and a
/// name only (`USD - US Dollar`, then `US Dollar (USD)`). Anything with another word is a
/// different listing (`USN - US Dollar (Next day)`, `US Dollar Ledger`) and never matches. Two
/// options in the same tier is `None`.
pub fn currency_option(code: &str, options: &[String]) -> Option<String> {
    let code = code.trim().to_ascii_uppercase();
    let names = CURRENCIES.iter().find(|(c, _)| *c == code)?.1;
    let ck = key(&code);
    let name_keys: Vec<String> = names.iter().map(|n| key(n)).collect();
    let tiers: [&dyn Fn(&str) -> bool; 4] = [
        &|k: &str| k == ck,
        &|k: &str| name_keys.iter().any(|n| n == k),
        &|k: &str| name_keys.iter().any(|n| k == format!("{ck} {n}")),
        &|k: &str| name_keys.iter().any(|n| k == format!("{n} {ck}")),
    ];
    for tier in tiers {
        let hits: Vec<&String> = options.iter().filter(|o| tier(&key(o))).collect();
        match hits.as_slice() {
            [one] => return Some((*one).clone()),
            [] => {}
            _ => return None,
        }
    }
    None
}

/// What each device type is called, word for word (`pers` reads as `personal`).
const DEVICE_WORDS: &[(PhoneDevice, &[&str])] = &[
    (
        PhoneDevice::Mobile,
        &[
            "mobile",
            "cell",
            "cellular",
            "cell phone",
            "mobile phone",
            "personal mobile",
            "mobile personal",
            "personal cell",
            "smartphone",
        ],
    ),
    (
        PhoneDevice::Home,
        &[
            "home",
            "landline",
            "home phone",
            "personal home",
            "residence",
        ],
    ),
    (
        PhoneDevice::Work,
        &["work", "business", "office", "work phone", "business phone"],
    ),
];

fn device_key(o: &str) -> String {
    key(o)
        .split(' ')
        .map(|w| if w == "pers" { "personal" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The phone type option by known synonyms (`Mobile`, `Cell`, `Cellular`): an option that is a
/// synonym, else the only option naming this device and no other. The name is not the same on
/// every site, so the options are read, never assumed.
pub fn phone_device_option(device: PhoneDevice, options: &[String]) -> Option<String> {
    let words = DEVICE_WORDS.iter().find(|(d, _)| *d == device)?.1;
    let exact: Vec<&String> = options
        .iter()
        .filter(|o| {
            let k = device_key(o);
            words.iter().any(|w| key(w) == k)
        })
        .collect();
    if exact.len() == 1 {
        return Some(exact[0].clone());
    }
    if exact.len() > 1 {
        return None;
    }
    let others: Vec<&str> = DEVICE_WORDS
        .iter()
        .filter(|(d, _)| *d != device)
        .flat_map(|(_, ws)| ws.iter().copied())
        .collect();
    let within: Vec<&String> = options
        .iter()
        .filter(|o| {
            let k = device_key(o);
            words.iter().any(|w| has_phrase(&k, w)) && !others.iter().any(|w| has_phrase(&k, w))
        })
        .collect();
    (within.len() == 1).then(|| within[0].clone())
}

const LEVEL_WORDS: &[(LanguageLevel, &[&str])] = &[
    (
        LanguageLevel::None,
        &["none", "no proficiency", "not applicable", "no knowledge"],
    ),
    (
        LanguageLevel::Basic,
        &[
            "basic",
            "beginner",
            "elementary",
            "novice",
            "limited",
            "a1",
            "a2",
        ],
    ),
    (
        LanguageLevel::Conversational,
        &["conversational", "intermediate", "working", "b1", "b2"],
    ),
    (
        LanguageLevel::Fluent,
        &[
            "fluent",
            "advanced",
            "proficient",
            "full professional",
            "c1",
        ],
    ),
    (
        LanguageLevel::Native,
        &[
            "native",
            "bilingual",
            "mother tongue",
            "first language",
            "c2",
        ],
    ),
];

fn level_of(option: &str) -> Option<LanguageLevel> {
    let k = key(option);
    if let Some((l, _)) = LEVEL_WORDS
        .iter()
        .find(|(_, ws)| ws.iter().any(|w| key(w) == k))
    {
        return Some(*l);
    }
    let hits: Vec<LanguageLevel> = LEVEL_WORDS
        .iter()
        .filter(|(_, ws)| ws.iter().any(|w| has_phrase(&k, w)))
        .map(|(l, _)| *l)
        .collect();
    match hits.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// The proficiency option for one language level: the only option that names that level.
pub fn language_level_option(level: LanguageLevel, options: &[String]) -> Option<String> {
    let hits: Vec<&String> = options
        .iter()
        .filter(|o| !is_placeholder(o) && level_of(o) == Some(level))
        .collect();
    (hits.len() == 1).then(|| hits[0].clone())
}

/// An employer name as compared: lower case, punctuation and legal suffixes dropped, a
/// `| domain` tail or a URL removed.
pub(crate) fn employer_key(s: &str) -> String {
    let s = s.split('|').next().unwrap_or_default();
    let mut words: Vec<String> = Vec::new();
    for raw in s.split_whitespace() {
        let lower = raw.to_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("www.")
            || (lower.contains('.') && lower.len() > 4 && !lower.ends_with('.'))
        {
            continue;
        }
        let w: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
        if !w.is_empty() {
            words.push(w);
        }
    }
    while words.len() > 1
        && matches!(
            words.last().map(String::as_str),
            Some(
                "inc"
                    | "llc"
                    | "ltd"
                    | "limited"
                    | "gmbh"
                    | "corp"
                    | "corporation"
                    | "co"
                    | "company"
                    | "plc"
                    | "sa"
                    | "ag"
            )
        )
    {
        words.pop();
    }
    words.join(" ")
}

/// `Have you worked for us before?` for this employer: yes when the employer is one the user
/// listed, else the rule's default; `None` (ask) without either, or without an employer name.
pub fn worked_before(rule: &WorkedBefore, employer: &str) -> Option<bool> {
    let e = employer_key(employer);
    if e.is_empty() {
        return None;
    }
    if rule.employers.iter().any(|x| employer_key(x) == e) {
        return Some(true);
    }
    rule.default
}

/// The standing answer for a question, on an exact topic match only: the topic appears in the
/// question as a whole phrase, and no other standing topic does (unless that one is part of
/// this one). Never a near match.
pub fn standing_answer<'a>(
    legal: &'a [StandingAnswer],
    question: &str,
) -> Option<&'a StandingAnswer> {
    let q = key(question);
    if q.is_empty() {
        return None;
    }
    let hits: Vec<&StandingAnswer> = legal
        .iter()
        .filter(|a| !a.answer.trim().is_empty() && !key(&a.topic).is_empty())
        .filter(|a| has_phrase(&q, &a.topic))
        .collect();
    match hits.as_slice() {
        [] => None,
        [one] => Some(one),
        many => {
            let longest = many.iter().max_by_key(|a| key(&a.topic).len())?;
            let lk = key(&longest.topic);
            many.iter()
                .all(|a| has_phrase(&lk, &a.topic))
                .then_some(*longest)
        }
    }
}

/// Which list a repeater holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RowKind {
    Experience,
    Education,
}

/// One row as the page shows it (parsed) or as the bank holds it (real). For education rows
/// `title` is the degree, `org` the school, `extra` the field of study.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RowFields {
    /// The row's index on the page (0-based); unused for real rows.
    pub row: u16,
    pub title: String,
    pub org: String,
    pub location: String,
    pub start: String,
    pub end: String,
    pub extra: String,
}

impl RowFields {
    fn is_blank(&self) -> bool {
        [
            &self.title,
            &self.org,
            &self.location,
            &self.start,
            &self.end,
            &self.extra,
        ]
        .iter()
        .all(|s| s.trim().is_empty())
    }
}

/// What to do to one row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RowAction {
    Keep {
        row: u16,
    },
    /// Known mangling (`Name | domain`, a trailing URL, the degree in the field-of-study box):
    /// set these `(field, value)` pairs, field names as in [`RowFields`].
    Fix {
        row: u16,
        set: Vec<(String, String)>,
    },
    /// Matches no real job, or has no title.
    Delete {
        row: u16,
    },
    /// A real job the page is missing.
    Add {
        fields: RowFields,
    },
}

/// Words that name a degree, not a field of study.
const DEGREE_WORDS: &[&str] = &[
    "bachelor",
    "bachelors",
    "master",
    "masters",
    "doctor",
    "doctorate",
    "phd",
    "associate",
    "diploma",
    "b s",
    "bs",
    "b a",
    "ba",
    "m s",
    "ms",
    "mba",
    "bsc",
    "msc",
    "of science",
    "of arts",
];

fn looks_like_degree(s: &str) -> bool {
    let k = key(s);
    DEGREE_WORDS.iter().any(|w| has_phrase(&k, w))
}

fn same_text(a: &str, b: &str) -> bool {
    key(a) == key(b)
}

/// Every non-empty field of a real row, as `(field, value)` pairs.
fn all_fields(r: &RowFields) -> Vec<(String, String)> {
    [
        ("title", &r.title),
        ("org", &r.org),
        ("location", &r.location),
        ("start", &r.start),
        ("end", &r.end),
        ("extra", &r.extra),
    ]
    .iter()
    .filter(|(_, v)| !v.trim().is_empty())
    .map(|(k, v)| (k.to_string(), v.trim().to_string()))
    .collect()
}

/// The fixes that make a parsed row say what the real row says. The organisation and the title
/// are the bank's (parsers mangle both); place and dates only fill blanks (their formats vary
/// by site); for education the field of study replaces a degree the parser put there.
fn fixes(kind: RowKind, p: &RowFields, r: &RowFields) -> Vec<(String, String)> {
    let mut set = Vec::new();
    if !r.org.trim().is_empty() && p.org.trim() != r.org.trim() {
        set.push(("org".into(), r.org.trim().to_string()));
    }
    if !r.title.trim().is_empty() && !same_text(&p.title, &r.title) {
        set.push(("title".into(), r.title.trim().to_string()));
    }
    for (name, pv, rv) in [
        ("location", &p.location, &r.location),
        ("start", &p.start, &r.start),
        ("end", &p.end, &r.end),
    ] {
        if pv.trim().is_empty() && !rv.trim().is_empty() {
            set.push((name.into(), rv.trim().to_string()));
        }
    }
    if kind == RowKind::Education
        && !r.extra.trim().is_empty()
        && (p.extra.trim().is_empty()
            || (looks_like_degree(&p.extra) && !same_text(&p.extra, &r.extra)))
    {
        set.push(("extra".into(), r.extra.trim().to_string()));
    }
    set
}

/// Reconcile what a résumé parser put in a repeater with the real rows:
///
/// - a parsed row whose organisation (employer, or school for education) matches no unused real
///   row is `Delete`, and so is a work-history row with no title (the parser's tell for a
///   project hoisted into work history); a second row for the same real job is `Delete`;
/// - a matching row is `Keep`, or `Fix` for known mangling (`Name | domain`, a trailing URL, an
///   overflowing or wrong title, blank place or dates, the degree in the field-of-study box);
/// - a row left entirely blank (a fresh `Add`) is filled with the first missing real row, or
///   `Delete` when none is missing;
/// - each real row still missing is `Add`.
pub fn reconcile_rows(kind: RowKind, parsed: &[RowFields], real: &[RowFields]) -> Vec<RowAction> {
    let mut used = vec![false; real.len()];
    let mut out: Vec<RowAction> = Vec::new();
    let mut blanks: Vec<u16> = Vec::new();
    for p in parsed {
        if p.is_blank() {
            blanks.push(p.row);
            continue;
        }
        if kind == RowKind::Experience && p.title.trim().is_empty() {
            out.push(RowAction::Delete { row: p.row });
            continue;
        }
        let pk = employer_key(&p.org);
        let hit = (!pk.is_empty())
            .then(|| {
                real.iter()
                    .enumerate()
                    .position(|(i, r)| !used[i] && employer_key(&r.org) == pk)
            })
            .flatten();
        match hit {
            None => out.push(RowAction::Delete { row: p.row }),
            Some(i) => {
                used[i] = true;
                let set = fixes(kind, p, &real[i]);
                out.push(if set.is_empty() {
                    RowAction::Keep { row: p.row }
                } else {
                    RowAction::Fix { row: p.row, set }
                });
            }
        }
    }
    for row in blanks {
        match used.iter().position(|u| !u) {
            Some(i) => {
                used[i] = true;
                out.push(RowAction::Fix {
                    row,
                    set: all_fields(&real[i]),
                });
            }
            None => out.push(RowAction::Delete { row }),
        }
    }
    for (i, r) in real.iter().enumerate() {
        if !used[i] {
            out.push(RowAction::Add { fields: r.clone() });
        }
    }
    out
}

/// `Jun 2024 – Present` -> (`Jun 2024`, `Present`).
fn split_dates(d: &str) -> (String, String) {
    for sep in ['–', '—'] {
        if let Some((a, b)) = d.split_once(sep) {
            return (a.trim().to_string(), b.trim().to_string());
        }
    }
    for sep in [" - ", " to "] {
        if let Some((a, b)) = d.split_once(sep) {
            return (a.trim().to_string(), b.trim().to_string());
        }
    }
    (d.trim().to_string(), String::new())
}

/// The real rows of a kind from the user's identity: the real jobs (title, employer, place,
/// dates) or the education entries (degree, school, place, dates, the first field of study).
pub fn real_rows(identity: &crate::types::Identity, kind: RowKind) -> Vec<RowFields> {
    match kind {
        RowKind::Experience => identity
            .experiences
            .iter()
            .filter(|e| !e.company.trim().is_empty())
            .map(|e| {
                let (start, end) = split_dates(&e.dates);
                RowFields {
                    row: 0,
                    title: e.title.trim().to_string(),
                    org: e.company.trim().to_string(),
                    location: e.location.trim().to_string(),
                    start,
                    end,
                    extra: String::new(),
                }
            })
            .collect(),
        RowKind::Education => identity
            .education
            .iter()
            .filter(|e| !e.school.trim().is_empty())
            .map(|e| {
                let (start, end) = split_dates(&e.dates);
                RowFields {
                    row: 0,
                    title: e.degree.trim().to_string(),
                    org: e.school.trim().to_string(),
                    location: e.location.trim().to_string(),
                    start,
                    end,
                    extra: e
                        .field_of_study
                        .first()
                        .map(|f| f.trim().to_string())
                        .unwrap_or_default(),
                }
            })
            .collect(),
    }
}
