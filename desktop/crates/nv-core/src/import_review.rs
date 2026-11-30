//! Round 5, area C (`nostavio-round5-build.md` §2.1, §2.3, §3 C; `nostavio-import-simplify.md`
//! §4): the one review list and what applying it writes. Pure: the host reads the bank, calls
//! [`build_review`] and [`plan_apply`], and writes the plan in one transaction.
//!
//! * **Where a reader's fact goes** ([`FACT_HOMES`], [`home_of`]): identity and profile fields
//!   by name; a fact with no home goes to the review's `not_imported` with its name, never
//!   dropped and never guessed into a field. Standing form answers (a notes folder's) are read
//!   by their wording ([`answer_home`]): work authorisation, sponsorship, relocation, pay, start,
//!   how-you-heard, the legal topics; any other answer is a saved answer (the library).
//! * **Rows** compare with the bank: `New`, `Same`, `Adds` (exactly which bullets and facts are
//!   new) or `Conflict` (both values). Jobs match by name and overlapping dates, projects by name
//!   (`merge::same_note`); skills through the aliases (the rules' and the bank's own), with
//!   `seen_in` merged; applications against the history and the tracker. The same thing from
//!   two sources is one row listing both.
//! * **Applying** ([`plan_apply`]) takes the selected rows only: entries through
//!   `merge::merge_import` (the bullets keep their own origin), a selected conflict replaces and
//!   an unselected one keeps, ticked skills are confirmed and the rest stay proposed. Applying
//!   the same review twice plans nothing the second time.
//! * **Applied before** ([`AppliedIndex`]): a past or tracked application with the same company
//!   (`merge::name_key`) and a title of token Jaccard ≥ `AppliedBefore::TITLE_JACCARD`.
//!
//! Owner: round 5, area C.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::merge::{bullet_key, dates_overlap, merge_import, name_key, same_name, same_note};
use crate::types::{
    AliasRule, AnswerScope, ApplicationProfile, AppliedBefore, AppliedNote, BulletOrigin,
    CountryFact, CoverPoint, Education, EntryKind, ExperienceEntry, FactCard, FoundAnswer,
    FoundApplication, FoundBullet, FoundEntry, FoundFact, FoundSkill, Identity, ImportBatch,
    ImportReview, ImportSource, LanguageLevel, LanguageSkill, LibraryAnswer, MailingAddress,
    NoteBullet, NoteKind, NoteSource, PastApplication, PermitAnswer, ProjectNote, RatingOverride,
    ReviewConflict, ReviewGroup, ReviewItem, ReviewRow, ReviewState, Rung, SalaryRule,
    SelfRatingRule, Skill, SkillCategory, SkillSource, Skipped, SourceKind, StandingAnswer,
    StartRule, Timestamp, Voice, WorkspaceView,
};

// =============================================================================================
// Where each reader fact goes
// =============================================================================================

/// Every fact name the readers emit (and the `profile.<field>` names they may), and the app field
/// it fills. Anything else has no home and is listed as not imported.
#[rustfmt::skip]
pub const FACT_HOMES: &[(&str, &str)] = &[
    ("name", "identity.name"),
    ("email", "identity.email"),
    ("phone", "identity.phone"),
    ("location", "identity.location"),
    ("linkedin", "identity.linkedin"),
    ("github", "identity.github"),
    ("website", "identity.website"),
    ("selfIntro", "identity.selfIntro (paragraphs joined)"),
    ("coursework", "identity.coursework (added)"),
    ("languages", "identity.languages (language, spoken and written level)"),
    ("education.fieldOfStudy", "identity.education[first].fieldOfStudy (in order)"),
    ("profile.locationOrder", "profile.locationOrder (in order)"),
    ("profile.hearAboutOrder", "profile.hearAboutOrder (in order)"),
    ("profile.selfRatings", "profile.selfRatings"),
    ("profile.workAuthorization", "profile.workAuthorization"),
    ("profile.sponsorshipNow", "profile.sponsorshipNow"),
    ("profile.sponsorshipFuture", "profile.sponsorshipFuture"),
    ("profile.clearance", "profile.clearance"),
    ("profile.over18", "profile.over18"),
    ("profile.relocate", "profile.relocate"),
    ("profile.workMode", "profile.workMode"),
    ("profile.startDate", "profile.startDate"),
    ("profile.salary", "profile.salary"),
    ("profile.hearAbout", "profile.hearAbout"),
    ("profile.references", "profile.references"),
    // Round 5 correction (a notes folder's identity file).
    ("address.line1", "identity.address.line1"),
    ("address.city", "identity.address.city"),
    ("address.region", "identity.address.region"),
    ("address.postalCode", "identity.address.postalCode"),
    ("address.country", "identity.address.country"),
    ("profile.citizenship", "profile.citizenship (a country, held)"),
    ("profile.workPermit", "profile.workPermit (for each citizenship country)"),
    ("profile.residencePermit", "profile.residencePermit (for each citizenship country)"),
    ("profile.ratingDefault", "profile.ratingRule.default (a rung word)"),
    ("profile.ratingTop", "profile.ratingRule.overrides (the subject at the top rung)"),
    // Self-identification (sensitive: never ticked by default, written only when ticked).
    ("profile.gender", "profile.gender"),
    ("profile.race", "profile.race"),
    ("profile.veteran", "profile.veteran"),
    ("profile.disability", "profile.disability"),
    ("profile.dateOfBirth", "profile.dateOfBirth"),
];

/// The profile fields that are self-identification answers (`ReviewRow::sensitive`).
pub const SENSITIVE_FIELDS: &[&str] = &["gender", "race", "veteran", "disability", "dateOfBirth"];

/// A reader's fact name (`profile.gender`) or a profile field (`gender`) that is
/// self-identification.
pub fn is_sensitive_field(field: &str) -> bool {
    let f = field.trim();
    let f = f.strip_prefix("profile.").unwrap_or(f);
    SENSITIVE_FIELDS.contains(&f)
}

/// Where one fact goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactHome {
    /// A one-value identity field (`email`...), by its camelCase name.
    Identity(&'static str),
    SelfIntro,
    Coursework,
    Language,
    FieldOfStudy,
    LocationOrder,
    HearAboutOrder,
    /// A one-value profile string (`selfRatings`, `relocate`...), by its camelCase name.
    Profile(&'static str),
    /// One part of the mailing address (`line1`, `city`, `region`, `postalCode`, `country`).
    Address(&'static str),
    /// A country the user is a citizen of.
    Citizenship,
    /// A standing permit answer (`Not applicable`, `Yes`, `No`) for every citizenship country;
    /// `work`: a work permit, else a residence permit.
    Permit {
        work: bool,
    },
    /// The rung for any subject a self-rating scale asks about (`second-highest`).
    RatingDefault,
    /// A subject rated at the top rung.
    RatingTop,
}

impl FactHome {
    /// One value per field (a second, different value is a conflict), or a list.
    fn scalar(self) -> bool {
        matches!(
            self,
            FactHome::Identity(_)
                | FactHome::SelfIntro
                | FactHome::Profile(_)
                | FactHome::Address(_)
                | FactHome::RatingDefault
        )
    }
}

/// A rung named in words (`highest`, `top rung`, `second-highest`), `None` when the words name
/// no rung exactly.
pub fn rung_of(words: &str) -> Option<Rung> {
    let w = words
        .trim()
        .trim_end_matches(['.', ','])
        .to_lowercase()
        .replace(['‑', '–'], "-");
    Some(match w.as_str() {
        "highest" | "the highest" | "top" | "the top" | "top rung" | "the top rung" | "expert" => {
            Rung::Expert
        }
        "second-highest"
        | "second highest"
        | "the second-highest"
        | "second-highest rung"
        | "advanced" => Rung::Advanced,
        "middle" | "working" => Rung::Working,
        "lowest" | "limited" => Rung::Limited,
        _ => return None,
    })
}

/// A permit answer in words (`Not Applicable`, `Yes`, `No`).
fn permit_of(words: &str) -> Option<PermitAnswer> {
    match yes_no(words) {
        Some(true) => Some(PermitAnswer::Yes),
        Some(false) => Some(PermitAnswer::No),
        None if words.to_lowercase().contains("not applicable") => {
            Some(PermitAnswer::NotApplicable)
        }
        None => None,
    }
}

/// The home of a reader's fact name, `None` when it has none.
pub fn home_of(field: &str) -> Option<FactHome> {
    const ID: &[&str] = &[
        "name", "email", "phone", "location", "linkedin", "github", "website",
    ];
    const PROFILE: &[&str] = &[
        "selfRatings",
        "workAuthorization",
        "sponsorshipNow",
        "sponsorshipFuture",
        "clearance",
        "over18",
        "relocate",
        "workMode",
        "startDate",
        "salary",
        "hearAbout",
        "references",
        "gender",
        "race",
        "veteran",
        "disability",
        "dateOfBirth",
    ];
    const ADDRESS: &[&str] = &["line1", "city", "region", "postalCode", "country"];
    let f = field.trim();
    if let Some(i) = ID.iter().find(|x| **x == f) {
        return Some(FactHome::Identity(i));
    }
    if let Some(p) = f.strip_prefix("address.") {
        return ADDRESS
            .iter()
            .find(|x| **x == p)
            .map(|x| FactHome::Address(x));
    }
    Some(match f {
        "profile.citizenship" => FactHome::Citizenship,
        "profile.workPermit" => FactHome::Permit { work: true },
        "profile.residencePermit" => FactHome::Permit { work: false },
        "profile.ratingDefault" => FactHome::RatingDefault,
        "profile.ratingTop" => FactHome::RatingTop,
        "selfIntro" => FactHome::SelfIntro,
        "coursework" => FactHome::Coursework,
        "languages" => FactHome::Language,
        "education.fieldOfStudy" => FactHome::FieldOfStudy,
        "profile.locationOrder" => FactHome::LocationOrder,
        "profile.hearAboutOrder" => FactHome::HearAboutOrder,
        other => {
            let p = other.strip_prefix("profile.")?;
            return PROFILE
                .iter()
                .find(|x| **x == p)
                .map(|x| FactHome::Profile(x));
        }
    })
}

fn id_slot<'a>(id: &'a mut Identity, field: &str) -> Option<&'a mut String> {
    Some(match field {
        "name" => &mut id.name,
        "email" => &mut id.email,
        "phone" => &mut id.phone,
        "location" => &mut id.location,
        "linkedin" => &mut id.linkedin,
        "github" => &mut id.github,
        "website" => &mut id.website,
        _ => return None,
    })
}

fn profile_slot<'a>(p: &'a mut ApplicationProfile, field: &str) -> Option<&'a mut String> {
    Some(match field {
        "selfRatings" => &mut p.self_ratings,
        "workAuthorization" => &mut p.work_authorization,
        "sponsorshipNow" => &mut p.sponsorship_now,
        "sponsorshipFuture" => &mut p.sponsorship_future,
        "clearance" => &mut p.clearance,
        "over18" => &mut p.over18,
        "relocate" => &mut p.relocate,
        "workMode" => &mut p.work_mode,
        "startDate" => &mut p.start_date,
        "salary" => &mut p.salary,
        "hearAbout" => &mut p.hear_about,
        "references" => &mut p.references,
        "gender" => &mut p.gender,
        "race" => &mut p.race,
        "veteran" => &mut p.veteran,
        "disability" => &mut p.disability,
        "dateOfBirth" => &mut p.date_of_birth,
        _ => return None,
    })
}

fn address_slot<'a>(a: &'a mut MailingAddress, part: &str) -> Option<&'a mut String> {
    Some(match part {
        "line1" => &mut a.line1,
        "city" => &mut a.city,
        "region" => &mut a.region,
        "postalCode" => &mut a.postal_code,
        "country" => &mut a.country,
        _ => return None,
    })
}

/// How a rung is worded in the review (the words [`rung_of`] reads back).
fn rung_word(r: Rung) -> &'static str {
    match r {
        Rung::Expert => "highest",
        Rung::Advanced => "second-highest",
        Rung::Working => "middle",
        Rung::Limited => "lowest",
        Rung::None => "none",
    }
}

/// Where a standing answer goes, by its question's wording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerHome {
    /// `Are you legally authorized to work in <country>?` with a yes / no / not applicable answer.
    WorkPermit {
        country: String,
        answer: PermitAnswer,
    },
    /// Sponsorship now, in the future, or both, with a yes or no answer.
    Sponsorship { now: bool, future: bool, yes: bool },
    /// A one-value profile string (`relocate`, `clearance`, `over18`; the self-identification
    /// fields `gender`, `race`, `veteran`, `disability`, `dateOfBirth`).
    Profile(&'static str),
    /// Pay: the figure or range read from the answer, and the answer as written.
    Salary(SalaryRule),
    /// When the user can start (`Two weeks`, `Immediately`, a date).
    Start(StartRule),
    /// How the user heard of a job, first choice.
    HearAbout,
    /// A legal or policy topic (`non-compete`, `background check`...), answered as written.
    Legal,
    /// Any other answer: the answer library (matched by wording).
    Library,
}

fn yes_no(answer: &str) -> Option<bool> {
    let a = answer
        .trim()
        .trim_end_matches(['.', '!'])
        .to_ascii_lowercase();
    match a.as_str() {
        "yes" | "y" | "true" => Some(true),
        "no" | "n" | "false" => Some(false),
        _ => None,
    }
}

const LEGAL_WORDS: &[&str] = &[
    "non-compete",
    "non compete",
    "noncompete",
    "non-solicit",
    "background check",
    "drug test",
    "drug screen",
    "felony",
    "convicted",
    "criminal",
    "conflict of interest",
    "non-disclosure",
    "export control",
    "itar",
];

/// The home of a standing answer, by the question's words. Only plain shapes map (a yes or no
/// for a permit, a figure for pay); anything else is a saved answer, never guessed into a field.
pub fn answer_home(question: &str, answer: &str) -> AnswerHome {
    let q = question.to_lowercase();
    let has = |w: &str| q.contains(w);
    // Self-identification first (sensitive rows: never ticked by default).
    if let Some(f) = self_id_home(&q) {
        return AnswerHome::Profile(f);
    }
    if has("authori") && (has("work") || has("employ")) {
        let country = question
            .rsplit_once(" in ")
            .map(|(_, c)| c.trim().trim_end_matches(['?', '.', '*', ':']).trim())
            .unwrap_or("")
            .trim_start_matches("the ")
            .to_string();
        let permit = match yes_no(answer) {
            Some(true) => Some(PermitAnswer::Yes),
            Some(false) => Some(PermitAnswer::No),
            None if answer.to_lowercase().contains("not applicable") => {
                Some(PermitAnswer::NotApplicable)
            }
            None => None,
        };
        if let Some(a) = permit
            && !country.is_empty()
            && country.split_whitespace().count() <= 4
        {
            return AnswerHome::WorkPermit { country, answer: a };
        }
        return AnswerHome::Library;
    }
    if has("sponsor") {
        let Some(yes) = yes_no(answer) else {
            return AnswerHome::Library;
        };
        let future = has("future");
        let now = has("now") || has("currently") || has("today") || !future;
        return AnswerHome::Sponsorship { now, future, yes };
    }
    if has("relocat") {
        return AnswerHome::Profile("relocate");
    }
    if has("clearance") {
        return AnswerHome::Profile("clearance");
    }
    if has("18") && (has("age") || has("older") || has("over")) {
        return AnswerHome::Profile("over18");
    }
    if has("salary") || has("compensation") || has("pay expectation") || has("desired pay") {
        return match salary_of(answer) {
            Some(r) => AnswerHome::Salary(r),
            None => AnswerHome::Library,
        };
    }
    if has("notice period") || has("start date") || has("when can you start") || has("start") {
        return match start_of(answer) {
            Some(r) => AnswerHome::Start(r),
            None => AnswerHome::Library,
        };
    }
    if has("hear about") || has("how did you hear") || has("how did you find") {
        return AnswerHome::HearAbout;
    }
    if LEGAL_WORDS.iter().any(|w| q.contains(w)) {
        return AnswerHome::Legal;
    }
    AnswerHome::Library
}

/// [`answer_home`] of a found answer, with the pay range its commentary named
/// ([`FoundAnswer::range`]) added to the figure (round 5 correction).
pub fn found_answer_home(a: &FoundAnswer) -> AnswerHome {
    match answer_home(&a.question, &a.answer) {
        AnswerHome::Salary(mut r) if !a.range.trim().is_empty() => {
            if let Some(range) = salary_of(&a.range)
                && range.low.is_some()
            {
                r.low = range.low;
                r.high = range.high;
                if r.currency.is_empty() {
                    r.currency = range.currency;
                }
            }
            AnswerHome::Salary(r)
        }
        h => h,
    }
}

/// The self-identification field a question (lower case) asks for, if any.
fn self_id_home(q: &str) -> Option<&'static str> {
    let has = |w: &str| q.contains(w);
    let t = q.trim().trim_end_matches(['?', ':', '.']).trim();
    if has("date of birth")
        || has("birth date")
        || has("birthdate")
        || has("birthday")
        || t == "dob"
    {
        Some("dateOfBirth")
    } else if has("gender") || t == "sex" {
        Some("gender")
    } else if has("ethnic") || has("race") || has("hispanic") || has("latino") {
        Some("race")
    } else if has("veteran") {
        Some("veteran")
    } else if has("disabilit") {
        Some("disability")
    } else {
        None
    }
}

/// `95,000 CAD`, `$120k`, `90,000 - 110,000 USD`: the figure or the range, annual. `None` when
/// no plain figure is written.
pub fn salary_of(answer: &str) -> Option<SalaryRule> {
    let mut nums: Vec<u64> = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = answer.chars().collect();
    let mut i = 0;
    while i <= chars.len() {
        let c = chars.get(i).copied();
        match c {
            Some(d) if d.is_ascii_digit() => cur.push(d),
            Some(',') if !cur.is_empty() => {}
            _ => {
                if !cur.is_empty() {
                    let mut n: u64 = cur.parse().ok()?;
                    if matches!(c, Some('k') | Some('K')) {
                        n = n.saturating_mul(1000);
                    }
                    nums.push(n);
                    cur.clear();
                }
            }
        }
        i += 1;
    }
    let currency = [
        "USD", "CAD", "EUR", "GBP", "AUD", "NZD", "CHF", "SEK", "NOK", "DKK",
    ]
    .iter()
    .find(|c| answer.to_uppercase().contains(*c))
    .map(|c| c.to_string())
    .or_else(|| answer.contains('$').then(|| "USD".to_string()))
    .or_else(|| answer.contains('€').then(|| "EUR".to_string()))
    .or_else(|| answer.contains('£').then(|| "GBP".to_string()))
    .unwrap_or_default();
    let nums: Vec<u64> = nums.into_iter().filter(|n| *n >= 1000).collect();
    match nums.as_slice() {
        [one] => Some(SalaryRule {
            figure: Some(*one),
            low: None,
            high: None,
            currency,
        }),
        [a, b] if a <= b => Some(SalaryRule {
            figure: None,
            low: Some(*a),
            high: Some(*b),
            currency,
        }),
        _ => None,
    }
}

/// `Two weeks`, `2 weeks after an offer`, `Immediately`, `2026-03-01`. `None` otherwise.
pub fn start_of(answer: &str) -> Option<StartRule> {
    let a = answer.trim().to_lowercase();
    if matches!(
        a.trim_end_matches('.'),
        "immediately" | "now" | "asap" | "right away" | "none"
    ) {
        return Some(StartRule::Immediately);
    }
    let b = a.as_bytes();
    if b.len() == 10 && b[4] == b'-' && b[7] == b'-' {
        let y = a[..4].parse::<u32>().ok();
        let m = a[5..7].parse::<u32>().ok();
        let d = a[8..].parse::<u32>().ok();
        if let (Some(1950..=2100), Some(1..=12), Some(1..=31)) = (y, m, d) {
            return Some(StartRule::Date(a));
        }
        return None;
    }
    let words: Vec<&str> = a.split_whitespace().collect();
    if let Some(at) = words
        .iter()
        .position(|w| w.trim_end_matches(['.', ',']).starts_with("week"))
        && at > 0
    {
        let n = match words[at - 1] {
            "one" | "a" | "1" => 1,
            "two" | "2" => 2,
            "three" | "3" => 3,
            "four" | "4" => 4,
            "five" | "5" => 5,
            "six" | "6" => 6,
            "eight" | "8" => 8,
            other => other.parse::<u8>().ok()?,
        };
        return Some(StartRule::WeeksAfterOffer(n));
    }
    None
}

/// A languages fact (`English (spoken: Native, written: Native)`, `French - Fluent`,
/// `Spanish (Professional working proficiency)`) as a language and its levels; a level word the
/// table does not know is `None` (never guessed).
pub fn language_of(value: &str) -> Option<LanguageSkill> {
    let v = value.trim();
    let cut = v
        .find(['(', ':', ','])
        .or_else(|| v.find(" - "))
        .or_else(|| v.find(" – "))
        .unwrap_or(v.len());
    let name = v[..cut].trim().trim_end_matches(['-', '–']).trim();
    if name.is_empty() || name.split_whitespace().count() > 3 {
        return None;
    }
    let rest = v[cut..].to_lowercase();
    let level_in = |s: &str| -> LanguageLevel {
        if s.contains("native") || s.contains("bilingual") || s.contains("mother") {
            LanguageLevel::Native
        } else if s.contains("fluent") || s.contains("full professional") {
            LanguageLevel::Fluent
        } else if s.contains("limited")
            || s.contains("elementary")
            || s.contains("basic")
            || s.contains("beginner")
        {
            LanguageLevel::Basic
        } else if s.contains("professional")
            || s.contains("conversational")
            || s.contains("intermediate")
            || s.contains("working")
        {
            LanguageLevel::Conversational
        } else {
            LanguageLevel::None
        }
    };
    let part = |key: &str| -> Option<LanguageLevel> {
        let at = rest.find(key)? + key.len();
        let tail = &rest[at..];
        let end = tail.find([',', ';', ')']).unwrap_or(tail.len());
        Some(level_in(&tail[..end]))
    };
    let (spoken, written) = match (part("spoken"), part("written")) {
        (Some(s), Some(w)) => (s, w),
        (Some(s), None) => (s, LanguageLevel::None),
        (None, Some(w)) => (LanguageLevel::None, w),
        (None, None) => {
            let l = level_in(&rest);
            (l, l)
        }
    };
    Some(LanguageSkill {
        language: name.to_string(),
        spoken,
        written,
    })
}

fn level_word(l: LanguageLevel) -> &'static str {
    match l {
        LanguageLevel::None => "not given",
        LanguageLevel::Basic => "basic",
        LanguageLevel::Conversational => "conversational",
        LanguageLevel::Fluent => "fluent",
        LanguageLevel::Native => "native",
    }
}

// =============================================================================================
// Small helpers
// =============================================================================================

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Same text ignoring case and runs of space.
fn same_text(a: &str, b: &str) -> bool {
    squash(a).to_lowercase() == squash(b).to_lowercase()
}

fn has_verify(text: &str) -> bool {
    text.to_ascii_lowercase().contains("(verify)")
}

/// A short stable hash (FNV-1a, hex) for ids that must be the same on every apply.
pub fn stable_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The words of a title, lower case, letters and digits only.
pub fn title_tokens(title: &str) -> BTreeSet<String> {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Token Jaccard similarity of two titles (1.0 for the same words in any order).
pub fn title_jaccard(a: &str, b: &str) -> f64 {
    jaccard(&title_tokens(a), &title_tokens(b))
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    if union == 0.0 { 0.0 } else { inter / union }
}

/// Same company (by `merge::name_key`) and the same or a near-identical title.
pub fn same_application(company_a: &str, role_a: &str, company_b: &str, role_b: &str) -> bool {
    same_name(company_a, company_b) && title_jaccard(role_a, role_b) >= AppliedBefore::TITLE_JACCARD
}

/// Words that say nothing about a role (`Engineer of Data` is `Data Engineer`).
const TITLE_STOP_WORDS: &[&str] = &[
    "a", "an", "and", "the", "of", "for", "in", "at", "to", "with", "on", "or", "by",
];

/// The words of a title for the applied-before mark: [`title_tokens`] without
/// [`TITLE_STOP_WORDS`]; short words such as `ai`, `ml`, `qa`, `ux` are kept.
pub fn applied_tokens(title: &str) -> BTreeSet<String> {
    title_tokens(title)
        .into_iter()
        .filter(|w| !TITLE_STOP_WORDS.contains(&w.as_str()))
        .collect()
}

/// Two titles similar enough for the applied-before mark (which only asks): token Jaccard ≥
/// [`AppliedBefore::APPLIED_JACCARD`] over [`applied_tokens`], or one title's words all inside
/// the other's (`Software Engineer` and `Software Engineer II`).
fn similar_titles(a: &BTreeSet<String>, b: &BTreeSet<String>) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    jaccard(a, b) >= AppliedBefore::APPLIED_JACCARD || a.is_subset(b) || b.is_subset(a)
}

/// How a source is named in a row's `sources` and in `not_imported`.
pub fn source_name(s: &ImportSource) -> String {
    match s {
        ImportSource::Resume { file } => file.clone(),
        ImportSource::LinkedIn { file } if file.trim().is_empty() => "LinkedIn".into(),
        ImportSource::LinkedIn { file } => format!("LinkedIn ({file})"),
        ImportSource::Projects => "projects on this PC".into(),
        ImportSource::GitHub { user } => format!("GitHub ({user})"),
        ImportSource::Applications { file } => file.clone(),
        ImportSource::NotesFolder { path, .. } => {
            let last = path
                .trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(path);
            format!("notes folder {last}")
        }
    }
}

fn push_source(sources: &mut Vec<String>, s: &str) {
    if !sources.iter().any(|x| x == s) {
        sources.push(s.to_string());
    }
}

// =============================================================================================
// Applied before
// =============================================================================================

/// One application the tracker holds that was sent (the host reads them from the store).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackedApplication {
    pub company: String,
    pub role: String,
    /// `YYYY-MM-DD` it was sent.
    pub date: Option<String>,
}

/// Past and tracked applications by company key, for the applied-before mark.
#[derive(Debug, Clone, Default)]
pub struct AppliedIndex {
    by_company: HashMap<String, Vec<(BTreeSet<String>, AppliedBefore)>>,
}

impl AppliedIndex {
    pub fn new(history: &[PastApplication], tracked: &[TrackedApplication]) -> AppliedIndex {
        let mut ix = AppliedIndex::default();
        for h in history {
            ix.add(&h.company, &h.role, h.date.clone());
        }
        for t in tracked {
            ix.add(&t.company, &t.role, t.date.clone());
        }
        ix
    }

    fn add(&mut self, company: &str, role: &str, date: Option<String>) {
        let k = name_key(company);
        if k.is_empty() || role.trim().is_empty() {
            return;
        }
        self.by_company.entry(k).or_default().push((
            applied_tokens(role),
            AppliedBefore {
                date,
                role: role.trim().to_string(),
            },
        ));
    }

    pub fn is_empty(&self) -> bool {
        self.by_company.is_empty()
    }

    /// The most recent matching application (newest date first; one without a date last):
    /// the same company key and a similar title (see [`AppliedBefore`]).
    pub fn find(&self, company: &str, role: &str) -> Option<AppliedBefore> {
        let rows = self.by_company.get(&name_key(company))?;
        let t = applied_tokens(role);
        rows.iter()
            .filter(|(tokens, _)| similar_titles(tokens, &t))
            .map(|(_, a)| a)
            .max_by(|a, b| a.date.cmp(&b.date))
            .cloned()
    }
}

/// The launch question for an applied-before job: `Already applied on 2026-03-14 as Platform
/// Engineer.`
pub fn applied_before_sentence(a: &AppliedBefore) -> String {
    match &a.date {
        Some(d) => format!("Already applied on {d} as {}.", a.role),
        None => format!("Already applied as {}.", a.role),
    }
}

// =============================================================================================
// The review
// =============================================================================================

/// What the review compares with.
#[derive(Debug, Clone, Copy)]
pub struct ReviewInputs<'a> {
    pub ws: &'a WorkspaceView,
    pub history: &'a [PastApplication],
    pub tracked: &'a [TrackedApplication],
    /// The rules' aliases in force (`EffectiveRules::aliases`).
    pub aliases: &'a [AliasRule],
    /// The rules' topics in force (`EffectiveRules::topics`): never offered as skills.
    pub topics: &'a [String],
    /// The fact cards the bank holds, by note id.
    pub fact_cards: &'a BTreeMap<String, FactCard>,
}

struct Rows {
    rows: Vec<ReviewRow>,
}

impl Rows {
    fn push(
        &mut self,
        state: ReviewState,
        item: ReviewItem,
        held_id: Option<String>,
        adds: Vec<String>,
        conflicts: Vec<ReviewConflict>,
        sources: Vec<String>,
    ) {
        self.add(state, item, held_id, adds, conflicts, sources);
    }

    /// [`Rows::push`], giving the new row's index.
    fn add(
        &mut self,
        state: ReviewState,
        item: ReviewItem,
        held_id: Option<String>,
        adds: Vec<String>,
        conflicts: Vec<ReviewConflict>,
        sources: Vec<String>,
    ) -> usize {
        self.rows.push(ReviewRow {
            id: String::new(),
            group: item.group(),
            state,
            selected: state.selected_by_default(),
            item,
            held_id,
            adds,
            conflicts,
            sources,
            found_in: Vec::new(),
            sensitive: false,
            proposed: false,
            under: None,
        });
        self.rows.len() - 1
    }

    /// Mark the row at `at` proposed: never ticked by default; `under`: the row (by its index
    /// here) it is listed under.
    fn propose(&mut self, at: usize, under: Option<usize>) {
        if let Some(r) = self.rows.get_mut(at) {
            r.proposed = true;
            r.selected = false;
            r.under = under.map(|u| format!("{UNDER_INDEX}{u}"));
        }
    }
}

/// `under` holds the index of its row until the rows are sorted and named.
const UNDER_INDEX: &str = "\u{1f}";

fn conflict(field: &str, held: &str, found: &str) -> ReviewConflict {
    ReviewConflict {
        field: field.to_string(),
        held: held.to_string(),
        found: found.to_string(),
        take_found: true,
    }
}

/// A folded fact: one value with every source it came from.
struct FoldFact {
    fact: FoundFact,
    home: FactHome,
    sources: Vec<String>,
}

fn fold_facts(batches: &[ImportBatch], not_imported: &mut Vec<Skipped>) -> Vec<FoldFact> {
    let mut out: Vec<FoldFact> = Vec::new();
    for b in batches {
        let src = source_name(&b.source);
        // A summary in several paragraphs is one self-introduction.
        let mut facts: Vec<FoundFact> = Vec::new();
        let intro: Vec<&FoundFact> = b
            .identity
            .iter()
            .filter(|f| f.field == "selfIntro")
            .collect();
        for f in &b.identity {
            if f.field == "selfIntro" {
                if std::ptr::eq(f, intro[0]) {
                    facts.push(FoundFact {
                        value: intro
                            .iter()
                            .map(|x| squash(&x.value))
                            .collect::<Vec<_>>()
                            .join(" "),
                        ..f.clone()
                    });
                }
            } else {
                facts.push(f.clone());
            }
        }
        for f in facts {
            if f.value.trim().is_empty() {
                continue;
            }
            let Some(home) = home_of(&f.field) else {
                not_imported.push(Skipped {
                    what: format!("{src}: the fact {} ({})", f.field, f.from),
                    why: "the bank has no field for it".into(),
                });
                continue;
            };
            if home == FactHome::Language && language_of(&f.value).is_none() {
                not_imported.push(Skipped {
                    what: format!("{src}: languages \"{}\"", f.value),
                    why: "not read as a language and a level".into(),
                });
                continue;
            }
            match out
                .iter_mut()
                .find(|x| x.fact.field == f.field && same_text(&x.fact.value, &f.value))
            {
                Some(x) => push_source(&mut x.sources, &src),
                None => out.push(FoldFact {
                    fact: f,
                    home,
                    sources: vec![src.clone()],
                }),
            }
        }
    }
    out
}

/// How an imported list folds its items: `Some(true)` by their words (coursework: an item
/// inside a longer one goes), `Some(false)` only when equal once normalised (the
/// field-of-study, location and how-you-heard orders: there a shorter item after a longer one
/// is a fallback the form filler needs, `Engineering` after `Software Engineering`, since
/// `answer_rules::first_offered` never answers `Engineering` from `Software Engineering`);
/// `None` for anything else.
fn list_rule(home: FactHome) -> Option<bool> {
    match home {
        FactHome::Coursework => Some(true),
        FactHome::FieldOfStudy | FactHome::LocationOrder | FactHome::HearAboutOrder => Some(false),
        _ => None,
    }
}

/// One list item says nothing another does not: `item`'s words ([`title_tokens`]) are all in
/// `by`'s (the same words, or `by` is the longer item: `Data Structures` is within `Data
/// Structures and Algorithms`).
pub fn list_item_within(item: &str, by: &str) -> bool {
    let a = title_tokens(item);
    !a.is_empty() && a.is_subset(&title_tokens(by))
}

/// Two list items are the same once normalised: the same words ([`title_tokens`]).
pub fn same_list_item(a: &str, b: &str) -> bool {
    let a = title_tokens(a);
    !a.is_empty() && a == title_tokens(b)
}

/// `item` is said by `by` under the list's rule ([`list_rule`]: by words, or only the same).
fn said_by(item: &str, by: &str, by_words: bool) -> bool {
    same_text(item, by)
        || if by_words {
            list_item_within(item, by)
        } else {
            same_list_item(item, by)
        }
}

/// `v` added to an imported list: dropped when an item already says it ([`said_by`]); else,
/// by words, it takes the place of the first item it says more than (the others it covers
/// go), else it goes at the end. Keeps the longer item, in the earlier place.
fn add_to_list(list: &mut Vec<String>, v: String, by_words: bool) {
    if list.iter().any(|c| said_by(&v, c, by_words)) {
        return;
    }
    let covered: Vec<usize> = (0..list.len())
        .filter(|i| by_words && list_item_within(&list[*i], &v))
        .collect();
    match covered.first() {
        None => list.push(v),
        Some(&first) => {
            list[first] = v;
            for i in covered.into_iter().skip(1).rev() {
                list.remove(i);
            }
        }
    }
}

/// Round 6: a list already in the bank folded with the same rule ([`add_to_list`]): by words
/// (coursework: an item whose words are all inside another goes, the longer stays in the
/// earlier place) or by equality only (the order lists). Idempotent.
pub fn fold_list(list: &[String], by_words: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in list {
        add_to_list(&mut out, v.clone(), by_words);
    }
    out
}

/// Round 6: the bank's list values folded once (the host's repair at open): the identity's
/// coursework by words; each education's fields of study, and the profile's how-you-heard and
/// location orders, by equality only. Returns how many items went.
pub fn fold_bank_lists(
    identity: &mut crate::Identity,
    profile: &mut crate::ApplicationProfile,
) -> usize {
    let mut gone = 0;
    let mut fold = |list: &mut Vec<String>, by_words: bool| {
        let folded = fold_list(list, by_words);
        gone += list.len() - folded.len();
        *list = folded;
    };
    fold(&mut identity.coursework, true);
    for e in &mut identity.education {
        fold(&mut e.field_of_study, false);
    }
    fold(&mut profile.hear_about_order, false);
    fold(&mut profile.location_order, false);
    gone
}

/// The list facts folded ([`add_to_list`]'s rule, per field): an item equal to another once
/// normalised, or (coursework) whose words are all inside a longer one, is dropped and its
/// sources join the item kept.
fn fold_lists(facts: Vec<FoldFact>) -> Vec<FoldFact> {
    let mut out: Vec<FoldFact> = Vec::new();
    for f in facts {
        let Some(by_words) = list_rule(f.home) else {
            out.push(f);
            continue;
        };
        let field = f.fact.field.clone();
        let value = f.fact.value.clone();
        if let Some(x) = out
            .iter_mut()
            .find(|x| x.fact.field == field && said_by(&value, &x.fact.value, by_words))
        {
            for s in &f.sources {
                push_source(&mut x.sources, s);
            }
            continue;
        }
        let covered: Vec<usize> = (0..out.len())
            .filter(|i| {
                by_words
                    && out[*i].fact.field == field
                    && list_item_within(&out[*i].fact.value, &value)
            })
            .collect();
        match covered.first() {
            None => out.push(f),
            Some(&first) => {
                let mut f = f;
                for i in &covered {
                    for s in out[*i].sources.clone() {
                        push_source(&mut f.sources, &s);
                    }
                }
                out[first] = f;
                for i in covered.into_iter().skip(1).rev() {
                    out.remove(i);
                }
            }
        }
    }
    out
}

fn fact_rows(facts: Vec<FoldFact>, ws: &WorkspaceView, rows: &mut Rows) {
    // The value each one-value field will hold after the rows before it (a second source's
    // different value is a conflict with the first).
    let mut pending: HashMap<String, String> = HashMap::new();
    for f in facts {
        let item = ReviewItem::Fact {
            fact: f.fact.clone(),
        };
        let mut found = squash(&f.fact.value);
        if f.home.scalar() {
            let held = match f.home {
                FactHome::Identity(n) => {
                    let mut id = ws.identity.clone();
                    id_slot(&mut id, n).map(|s| s.clone()).unwrap_or_default()
                }
                FactHome::SelfIntro => ws.identity.self_intro.clone(),
                FactHome::Profile(n) => {
                    let mut p = ws.profile.clone();
                    profile_slot(&mut p, n)
                        .map(|s| s.clone())
                        .unwrap_or_default()
                }
                FactHome::Address(n) => {
                    let mut a = ws.identity.address.clone();
                    address_slot(&mut a, n)
                        .map(|s| s.clone())
                        .unwrap_or_default()
                }
                FactHome::RatingDefault => {
                    // Compared as rungs, not as words.
                    found = rung_of(&found).map_or(found, |r| rung_word(r).to_string());
                    ws.profile
                        .rating_rule
                        .as_ref()
                        .and_then(|r| r.default)
                        .map(|r| rung_word(r).to_string())
                        .unwrap_or_default()
                }
                _ => String::new(),
            };
            let current = pending
                .get(&f.fact.field)
                .cloned()
                .unwrap_or_else(|| held.clone());
            if current.trim().is_empty() {
                pending.insert(f.fact.field.clone(), found.clone());
                rows.push(ReviewState::New, item, None, vec![], vec![], f.sources);
            } else if same_text(&current, &found) {
                rows.push(
                    ReviewState::Same,
                    item,
                    Some(f.fact.field.clone()),
                    vec![],
                    vec![],
                    f.sources,
                );
            } else {
                rows.push(
                    ReviewState::Conflict,
                    item,
                    Some(f.fact.field.clone()),
                    vec![],
                    vec![conflict(&f.fact.field, &current, &found)],
                    f.sources,
                );
            }
            continue;
        }
        let held_list: Vec<String> = match f.home {
            FactHome::Coursework => ws.identity.coursework.clone(),
            FactHome::FieldOfStudy => ws
                .identity
                .education
                .first()
                .map(|e| e.field_of_study.clone())
                .unwrap_or_default(),
            FactHome::LocationOrder => ws.profile.location_order.clone(),
            FactHome::HearAboutOrder => ws.profile.hear_about_order.clone(),
            FactHome::Citizenship => ws
                .profile
                .citizenship
                .iter()
                .filter(|c| c.answer == PermitAnswer::Yes)
                .map(|c| c.country.clone())
                .collect(),
            FactHome::Permit { work } => {
                // Held when every citizenship country already has this answer.
                let facts = if work {
                    &ws.profile.work_permit
                } else {
                    &ws.profile.residence_permit
                };
                let countries: Vec<&CountryFact> = ws
                    .profile
                    .citizenship
                    .iter()
                    .filter(|c| c.answer == PermitAnswer::Yes)
                    .collect();
                let answer = permit_of(&found);
                let all = !countries.is_empty()
                    && countries.iter().all(|c| {
                        facts
                            .iter()
                            .any(|p| same_text(&p.country, &c.country) && Some(p.answer) == answer)
                    });
                if all { vec![found.clone()] } else { Vec::new() }
            }
            FactHome::RatingTop => ws
                .profile
                .rating_rule
                .as_ref()
                .map(|r| {
                    r.overrides
                        .iter()
                        .filter(|o| o.rung == Rung::Expert)
                        .map(|o| o.subject.clone())
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if f.home == FactHome::Language {
            let Some(l) = language_of(&found) else {
                continue;
            };
            match ws
                .identity
                .languages
                .iter()
                .find(|h| same_text(&h.language, &l.language))
            {
                None => rows.push(ReviewState::New, item, None, vec![], vec![], f.sources),
                Some(h)
                    if (l.spoken == LanguageLevel::None || l.spoken == h.spoken)
                        && (l.written == LanguageLevel::None || l.written == h.written) =>
                {
                    rows.push(
                        ReviewState::Same,
                        item,
                        Some(h.language.clone()),
                        vec![],
                        vec![],
                        f.sources,
                    )
                }
                Some(h) => rows.push(
                    ReviewState::Conflict,
                    item,
                    Some(h.language.clone()),
                    vec![],
                    vec![conflict(
                        &format!("languages.{}", h.language),
                        &format!(
                            "spoken {}, written {}",
                            level_word(h.spoken),
                            level_word(h.written)
                        ),
                        &format!(
                            "spoken {}, written {}",
                            level_word(l.spoken),
                            level_word(l.written)
                        ),
                    )],
                    f.sources,
                ),
            }
            continue;
        }
        // A list item the bank's list already says (the same words; coursework: or inside a
        // longer item).
        let held = held_list.iter().any(|h| match list_rule(f.home) {
            Some(by_words) => said_by(&found, h, by_words),
            None => same_text(h, &found),
        });
        if held {
            rows.push(
                ReviewState::Same,
                item,
                Some(f.fact.field.clone()),
                vec![],
                vec![],
                f.sources,
            );
        } else {
            rows.push(ReviewState::New, item, None, vec![], vec![], f.sources);
        }
    }
}

/// What a standing answer's row compares with in the bank: `None` when the bank holds nothing
/// for it, else the value held and whether it is the same.
fn held_answer(a: &FoundAnswer, ws: &WorkspaceView) -> Option<(String, bool, String)> {
    let p = &ws.profile;
    match found_answer_home(a) {
        AnswerHome::WorkPermit { country, answer } => p
            .work_permit
            .iter()
            .find(|c| same_text(&c.country, &country))
            .map(|c| {
                (
                    format!("{:?}", c.answer),
                    c.answer == answer,
                    format!("workPermit.{country}"),
                )
            }),
        AnswerHome::Sponsorship { now, future, yes } => {
            let word = if yes { "Yes" } else { "No" };
            let mut held = Vec::new();
            if now && !p.sponsorship_now.trim().is_empty() {
                held.push(p.sponsorship_now.clone());
            }
            if future && !p.sponsorship_future.trim().is_empty() {
                held.push(p.sponsorship_future.clone());
            }
            (!held.is_empty()).then(|| {
                let same = held.iter().all(|h| same_text(h, word));
                (held.join(" / "), same, "sponsorship".to_string())
            })
        }
        AnswerHome::Profile(f) => {
            let mut pp = p.clone();
            let v = profile_slot(&mut pp, f)
                .map(|s| s.clone())
                .unwrap_or_default();
            (!v.trim().is_empty())
                .then(|| (v.clone(), same_text(&v, &a.answer), format!("profile.{f}")))
        }
        AnswerHome::Salary(r) => p
            .salary_rule
            .as_ref()
            .map(|h| (salary_words(h), *h == r, "profile.salaryRule".to_string())),
        AnswerHome::Start(r) => p
            .start_rule
            .as_ref()
            .map(|h| (format!("{h:?}"), *h == r, "profile.startRule".to_string())),
        AnswerHome::HearAbout => p
            .hear_about_order
            .iter()
            .any(|h| same_text(h, &a.answer))
            .then(|| (a.answer.clone(), true, "profile.hearAboutOrder".into())),
        AnswerHome::Legal => p
            .legal
            .iter()
            .find(|l| same_text(&l.topic, &a.question))
            .map(|l| {
                (
                    l.answer.clone(),
                    same_text(&l.answer, &a.answer),
                    "profile.legal".to_string(),
                )
            }),
        AnswerHome::Library => {
            let norm = crate::answers::normalize_question(&a.question);
            ws.library
                .iter()
                .find(|l| l.question_norm == norm || same_text(&l.question, &a.question))
                .map(|l| {
                    (
                        l.answer.clone(),
                        same_text(&l.answer, &a.answer),
                        format!("library.{}", l.id),
                    )
                })
        }
    }
}

fn salary_words(r: &SalaryRule) -> String {
    match (r.figure, r.low, r.high) {
        (Some(f), _, _) => format!("{f} {}", r.currency).trim().to_string(),
        (None, Some(l), Some(h)) => format!("{l} to {h} {}", r.currency).trim().to_string(),
        _ => String::new(),
    }
}

fn answer_rows(batches: &[ImportBatch], ws: &WorkspaceView, rows: &mut Rows) {
    let mut folded: Vec<(FoundAnswer, Vec<String>)> = Vec::new();
    for b in batches {
        let src = source_name(&b.source);
        for a in &b.answers {
            if a.question.trim().is_empty() || a.answer.trim().is_empty() {
                continue;
            }
            match folded.iter_mut().find(|(x, _)| {
                same_text(&x.question, &a.question) && same_text(&x.answer, &a.answer)
            }) {
                Some((_, s)) => push_source(s, &src),
                None => folded.push((a.clone(), vec![src.clone()])),
            }
        }
    }
    for (a, sources) in folded {
        let item = ReviewItem::Answer { answer: a.clone() };
        match held_answer(&a, ws) {
            None => rows.push(ReviewState::New, item, None, vec![], vec![], sources),
            Some((_, true, field)) => rows.push(
                ReviewState::Same,
                item,
                Some(field),
                vec![],
                vec![],
                sources,
            ),
            Some((held, false, field)) => rows.push(
                ReviewState::Conflict,
                item,
                Some(field.clone()),
                vec![],
                vec![conflict(&field, &held, &a.answer)],
                sources,
            ),
        }
    }
}

/// An entry folded across sources.
struct FoldEntry {
    entry: FoundEntry,
    sources: Vec<String>,
}

fn same_entry(a: &FoundEntry, b: &FoundEntry) -> bool {
    a.kind == b.kind
        && same_name(&a.name, &b.name)
        && match a.kind {
            EntryKind::Job => dates_overlap(&a.dates, &b.dates) != Some(false),
            EntryKind::Project => true,
            EntryKind::Education => same_degree(&a.role, &a.dates, &b.role, &b.dates),
        }
}

/// One school's degree twice: the same degree words (or one unnamed), or the same years with
/// the degree spelled two ways (`B.S.` on a résumé, `Bachelor of Science - BS` on LinkedIn).
fn same_degree(degree_a: &str, dates_a: &str, degree_b: &str, dates_b: &str) -> bool {
    degree_a.trim().is_empty()
        || degree_b.trim().is_empty()
        || bullet_key(degree_a) == bullet_key(degree_b)
        || (!dates_a.trim().is_empty()
            && !dates_b.trim().is_empty()
            && dates_overlap(dates_a, dates_b) == Some(true))
}

fn fill_str(held: &mut String, new: &str) {
    if held.trim().is_empty() && !new.trim().is_empty() {
        *held = new.trim().to_string();
    }
}

fn fold_entries(batches: &[ImportBatch]) -> Vec<FoldEntry> {
    let mut out: Vec<FoldEntry> = Vec::new();
    for b in batches {
        let src = source_name(&b.source);
        for e in &b.entries {
            if e.name.trim().is_empty() {
                continue;
            }
            match out.iter_mut().find(|x| same_entry(&x.entry, e)) {
                Some(x) => {
                    push_source(&mut x.sources, &src);
                    let h = &mut x.entry;
                    fill_str(&mut h.role, &e.role);
                    fill_str(&mut h.summary, &e.summary);
                    fill_str(&mut h.dates, &e.dates);
                    fill_str(&mut h.location, &e.location);
                    fill_str(&mut h.link, &e.link);
                    // One bullet per text; a résumé-ready copy wins over a working note.
                    for bl in &e.bullets {
                        let key = bullet_key(&bl.text);
                        match h.bullets.iter_mut().find(|x| bullet_key(&x.text) == key) {
                            Some(x) if x.proposed && !bl.proposed => *x = bl.clone(),
                            Some(_) => {}
                            None => h.bullets.push(bl.clone()),
                        }
                    }
                    for s in &e.skills {
                        if !h.skills.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                            h.skills.push(s.clone());
                        }
                    }
                    if h.facts.is_none() {
                        h.facts = e.facts.clone();
                    }
                    h.confidence = h.confidence.max(e.confidence);
                }
                None => out.push(FoldEntry {
                    entry: e.clone(),
                    sources: vec![src.clone()],
                }),
            }
        }
    }
    out
}

/// A found job or project as the note the merge reads.
fn shadow_note(e: &FoundEntry) -> ProjectNote {
    let kind = if e.kind == EntryKind::Job {
        NoteKind::Job
    } else {
        NoteKind::Project
    };
    let base = crate::jd::slug(&e.name);
    ProjectNote {
        id: if base.is_empty() {
            match kind {
                NoteKind::Job => "job".into(),
                NoteKind::Project => "project".into(),
            }
        } else {
            base
        },
        name: e.name.trim().to_string(),
        kind,
        role: e.role.trim().to_string(),
        dates: e.dates.trim().to_string(),
        link: e.link.trim().to_string(),
        summary: e.summary.trim().to_string(),
        skills: if kind == NoteKind::Job {
            e.skills.clone()
        } else {
            Vec::new()
        },
        tech: if kind == NoteKind::Project {
            e.skills.clone()
        } else {
            Vec::new()
        },
        domains: Vec::new(),
        bullets: e
            .bullets
            .iter()
            .filter(|b| !b.text.trim().is_empty())
            .map(|b| NoteBullet {
                id: String::new(),
                text: b.text.trim().to_string(),
                verified: !has_verify(&b.text),
                confirmed: true,
                origin: b.origin.clone(),
            })
            .collect(),
        source: NoteSource::default(),
    }
}

fn entry_rows(
    batches: &[ImportBatch],
    inp: &ReviewInputs<'_>,
    rows: &mut Rows,
    not_imported: &mut Vec<Skipped>,
) {
    let ws = inp.ws;
    for f in fold_entries(batches) {
        let e = &f.entry;
        if e.kind == EntryKind::Education {
            for b in &e.bullets {
                not_imported.push(Skipped {
                    what: format!("{}: {}: \"{}\"", f.sources.join(", "), e.name, b.text),
                    why: "the bank keeps no lines under a school".into(),
                });
            }
            let held = ws.identity.education.iter().find(|h| {
                same_name(&h.school, &e.name) && same_degree(&h.degree, &h.dates, &e.role, &e.dates)
            });
            let item = ReviewItem::Entry { entry: e.clone() };
            match held {
                None => rows.push(ReviewState::New, item, None, vec![], vec![], f.sources),
                Some(h) => {
                    let mut adds = Vec::new();
                    let mut conflicts = Vec::new();
                    for (field, hv, fv) in [
                        ("degree", &h.degree, &e.role),
                        ("dates", &h.dates, &e.dates),
                        ("location", &h.location, &e.location),
                    ] {
                        if hv.trim().is_empty() && !fv.trim().is_empty() {
                            adds.push(format!("{field}: {}", fv.trim()));
                        } else if !fv.trim().is_empty() && !same_text(hv, fv) {
                            conflicts.push(conflict(field, hv, fv));
                        }
                    }
                    let id = Some(h.school.clone());
                    push_compare(rows, item, id, adds, conflicts, f.sources);
                }
            }
            continue;
        }
        // Working notes (proposed bullets) get their own row under the entry's.
        let (notes_b, ready_b): (Vec<FoundBullet>, Vec<FoundBullet>) =
            e.bullets.iter().cloned().partition(|b| b.proposed);
        let e = &FoundEntry {
            bullets: ready_b,
            ..e.clone()
        };
        let shadow = shadow_note(e);
        let item = ReviewItem::Entry { entry: e.clone() };
        let held = ws.notes.iter().find(|n| same_note(n, &shadow));
        let main = match held {
            None => rows.add(
                ReviewState::New,
                item,
                None,
                vec![],
                vec![],
                f.sources.clone(),
            ),
            Some(h) => entry_compare(e, &shadow, h, inp, rows, f.sources.clone()),
        };
        let held_keys: BTreeSet<String> = held
            .map(|h| h.bullets.iter().map(|b| bullet_key(&b.text)).collect())
            .unwrap_or_default();
        let ready_keys: BTreeSet<String> = e.bullets.iter().map(|b| bullet_key(&b.text)).collect();
        let mut fresh: Vec<FoundBullet> = Vec::new();
        for b in notes_b {
            let key = bullet_key(&b.text);
            // A working note that repeats a ready bullet (or another note) is that bullet.
            if !held_keys.contains(&key)
                && !ready_keys.contains(&key)
                && !fresh.iter().any(|x| bullet_key(&x.text) == key)
            {
                fresh.push(b);
            }
        }
        if fresh.is_empty() {
            continue;
        }
        let adds: Vec<String> = std::iter::once(format!("+{} FROM YOUR NOTES", fresh.len()))
            .chain(fresh.iter().map(|b| b.text.clone()))
            .collect();
        let notes_entry = FoundEntry {
            bullets: fresh,
            ..e.clone()
        };
        let at = rows.add(
            if held.is_some() {
                ReviewState::Adds
            } else {
                ReviewState::New
            },
            ReviewItem::Entry { entry: notes_entry },
            held.map(|h| h.id.clone()),
            adds,
            vec![],
            f.sources,
        );
        rows.propose(at, Some(main));
    }
}

/// A held job or project against what was found: `Same`, or `Adds` and/or `Conflict` rows
/// ([`push_compare`]); the index of the first row.
fn entry_compare(
    e: &FoundEntry,
    shadow: &ProjectNote,
    h: &ProjectNote,
    inp: &ReviewInputs<'_>,
    rows: &mut Rows,
    sources: Vec<String>,
) -> usize {
    let item = ReviewItem::Entry { entry: e.clone() };
    {
        let keys: BTreeSet<String> = h.bullets.iter().map(|b| bullet_key(&b.text)).collect();
        let new_bullets: Vec<&NoteBullet> = shadow
            .bullets
            .iter()
            .filter(|b| !keys.contains(&bullet_key(&b.text)))
            .collect();
        let mut adds = Vec::new();
        if !new_bullets.is_empty() {
            adds.push(format!("+{} BULLETS", new_bullets.len()));
            adds.extend(new_bullets.iter().map(|b| b.text.clone()));
        }
        for s in &e.skills {
            if !h
                .skills
                .iter()
                .chain(&h.tech)
                .any(|x| x.eq_ignore_ascii_case(s))
            {
                adds.push(format!("skill: {s}"));
            }
        }
        let mut conflicts = Vec::new();
        for (field, hv, fv) in [
            ("role", &h.role, &shadow.role),
            ("dates", &h.dates, &shadow.dates),
            ("link", &h.link, &shadow.link),
            ("summary", &h.summary, &shadow.summary),
        ] {
            if hv.trim().is_empty() && !fv.trim().is_empty() {
                adds.push(format!("{field}: {fv}"));
            } else if field != "summary" && !fv.trim().is_empty() && !same_text(hv, fv) {
                conflicts.push(conflict(field, hv, fv));
            }
        }
        if let Some(card) = &e.facts
            && inp.fact_cards.get(&h.id) != Some(card)
        {
            adds.push("fact card".into());
        }
        push_compare(rows, item, Some(h.id.clone()), adds, conflicts, sources)
    }
}

/// A held entry's rows: `Same`, or an `Adds` row and/or a `Conflict` row (an entry can bring new
/// bullets and a different title at once: the bullets are ticked, the title asks).
fn push_compare(
    rows: &mut Rows,
    item: ReviewItem,
    held_id: Option<String>,
    adds: Vec<String>,
    conflicts: Vec<ReviewConflict>,
    sources: Vec<String>,
) -> usize {
    if adds.is_empty() && conflicts.is_empty() {
        return rows.add(ReviewState::Same, item, held_id, vec![], vec![], sources);
    }
    let mut first = None;
    if !adds.is_empty() {
        first = Some(rows.add(
            ReviewState::Adds,
            item.clone(),
            held_id.clone(),
            adds,
            vec![],
            sources.clone(),
        ));
    }
    if !conflicts.is_empty() {
        let at = rows.add(
            ReviewState::Conflict,
            item,
            held_id,
            vec![],
            conflicts,
            sources,
        );
        first.get_or_insert(at);
    }
    first.unwrap_or(rows.rows.len().saturating_sub(1))
}

/// Lower-case spelling -> canonical skill name: the rules' aliases, then the bank's skills and
/// their own aliases.
fn canonical_names(inp: &ReviewInputs<'_>) -> HashMap<String, String> {
    let mut m: HashMap<String, String> = HashMap::new();
    for a in inp.aliases {
        if !a.alias.trim().is_empty() && !a.skill.trim().is_empty() {
            m.insert(a.alias.trim().to_lowercase(), a.skill.trim().to_string());
        }
    }
    for s in &inp.ws.skills {
        m.insert(s.name.trim().to_lowercase(), s.name.clone());
        for a in &s.aliases {
            m.insert(a.trim().to_lowercase(), s.name.clone());
        }
    }
    m
}

fn canonical(name: &str, names: &HashMap<String, String>) -> String {
    names
        .get(&name.trim().to_lowercase())
        .cloned()
        .unwrap_or_else(|| name.trim().to_string())
}

fn is_topic(name: &str, topics: &[String]) -> bool {
    crate::lexicon::is_topic(name) || topics.iter().any(|t| same_text(t, name))
}

/// The one `not imported` line for `n` items of an import's skills lists that are phrases or
/// lists, not skill names (`skills::skill_shaped`): `n phrases in a skills list`, `not skill
/// names`.
pub fn skills_list_phrases(n: usize) -> Skipped {
    Skipped {
        what: format!(
            "{n} phrase{} in a skills list",
            if n == 1 { "" } else { "s" }
        ),
        why: "not skill names".into(),
    }
}

fn skill_rows(
    batches: &[ImportBatch],
    inp: &ReviewInputs<'_>,
    rows: &mut Rows,
    not_imported: &mut Vec<Skipped>,
) {
    let names = canonical_names(inp);
    let mut folded: Vec<(FoundSkill, Vec<String>)> = Vec::new();
    for b in batches {
        let src = source_name(&b.source);
        for s in &b.skills {
            if s.name.trim().is_empty() {
                continue;
            }
            if is_topic(&s.name, inp.topics) {
                not_imported.push(Skipped {
                    what: format!("{src}: {}", s.name),
                    why: "a topic, not a skill (it still ranks your bullets)".into(),
                });
                continue;
            }
            let name = canonical(&s.name, &names);
            let id = crate::skills::skill_id(&name);
            match folded
                .iter_mut()
                .find(|(x, _)| crate::skills::skill_id(&x.name) == id)
            {
                Some((x, sources)) => {
                    push_source(sources, &src);
                    for w in &s.seen_in {
                        push_source(&mut x.seen_in, w);
                    }
                    if x.category.is_none() {
                        x.category = s.category;
                    }
                    // Known in any source: not a proposal.
                    x.proposed &= s.proposed;
                }
                None => folded.push((
                    FoundSkill {
                        name,
                        category: s.category,
                        seen_in: s.seen_in.clone(),
                        proposed: s.proposed,
                    },
                    vec![src.clone()],
                )),
            }
        }
    }
    // A name the vocabulary does not know is offered only when it reads as a skill's name
    // (`skills::skill_shaped`); a phrase or a list is counted under one reason. One the user
    // already holds as a confirmed skill is theirs and stays.
    let held_confirmed = |name: &str| {
        let id = crate::skills::skill_id(name);
        inp.ws.skills.iter().any(|h| {
            h.confirmed
                && (h.id == id || h.aliases.iter().any(|a| crate::skills::skill_id(a) == id))
        })
    };
    let before = folded.len();
    folded.retain(|(s, _)| {
        !s.proposed || crate::skills::skill_shaped(&s.name) || held_confirmed(&s.name)
    });
    if folded.len() < before {
        not_imported.push(skills_list_phrases(before - folded.len()));
    }
    // Proposed skills most-seen first (by the entries they were seen in), each in a slot a
    // proposed skill had, so the known skills keep their order.
    let slots: Vec<usize> = (0..folded.len())
        .filter(|i| folded[*i].0.proposed)
        .collect();
    let mut proposed: Vec<(FoundSkill, Vec<String>)> =
        slots.iter().map(|i| folded[*i].clone()).collect();
    proposed.sort_by_key(|(s, _)| std::cmp::Reverse(s.seen_in.len()));
    for (slot, p) in slots.into_iter().zip(proposed) {
        folded[slot] = p;
    }
    for (s, sources) in folded {
        let id = crate::skills::skill_id(&s.name);
        let held = inp
            .ws
            .skills
            .iter()
            .find(|h| h.id == id || h.aliases.iter().any(|a| crate::skills::skill_id(a) == id));
        let proposed = s.proposed;
        let item = ReviewItem::Skill { skill: s };
        let at = match held {
            None => rows.add(ReviewState::New, item, None, vec![], vec![], sources),
            Some(h) if h.confirmed => rows.add(
                ReviewState::Same,
                item,
                Some(h.id.clone()),
                vec![],
                vec![],
                sources,
            ),
            Some(h) => rows.add(
                ReviewState::Adds,
                item,
                Some(h.id.clone()),
                vec!["confirm (proposed before)".into()],
                vec![],
                sources,
            ),
        };
        // A name the vocabulary does not know is offered, never ticked for the user.
        if proposed
            && rows
                .rows
                .get(at)
                .is_some_and(|r| r.state != ReviewState::Same)
        {
            rows.propose(at, None);
        }
    }
}

fn same_found_application(a: &FoundApplication, b: &FoundApplication) -> bool {
    same_application(&a.company, &a.role, &b.company, &b.role)
        && (a.date.is_none() || b.date.is_none() || a.date == b.date)
}

fn application_rows(batches: &[ImportBatch], inp: &ReviewInputs<'_>, rows: &mut Rows) {
    let mut folded: Vec<(FoundApplication, Vec<String>)> = Vec::new();
    for b in batches {
        let src = source_name(&b.source);
        for a in &b.applications {
            if a.company.trim().is_empty() {
                continue;
            }
            match folded
                .iter_mut()
                .find(|(x, _)| same_found_application(x, a))
            {
                Some((x, s)) => {
                    push_source(s, &src);
                    if x.date.is_none() {
                        x.date = a.date.clone();
                    }
                    if x.outcome.is_none() {
                        x.outcome = a.outcome;
                    }
                    fill_str(&mut x.status, &a.status);
                    fill_str(&mut x.link, &a.link);
                    fill_str(&mut x.notes, &a.notes);
                }
                None => folded.push((a.clone(), vec![src.clone()])),
            }
        }
    }
    for (a, sources) in folded {
        let held = inp
            .history
            .iter()
            .find(|h| {
                same_application(&h.company, &h.role, &a.company, &a.role)
                    && (h.date.is_none() || a.date.is_none() || h.date == a.date)
            })
            .map(|h| h.id.clone())
            .or_else(|| {
                inp.tracked
                    .iter()
                    .find(|t| {
                        same_application(&t.company, &t.role, &a.company, &a.role)
                            && (t.date.is_none() || a.date.is_none() || t.date == a.date)
                    })
                    .map(|_| "tracker".to_string())
            });
        let item = ReviewItem::Application { application: a };
        match held {
            Some(id) => rows.push(ReviewState::Same, item, Some(id), vec![], vec![], sources),
            None => rows.push(ReviewState::New, item, None, vec![], vec![], sources),
        }
    }
}

fn cover_and_voice_rows(batches: &[ImportBatch], ws: &WorkspaceView, rows: &mut Rows) {
    let held: BTreeSet<String> = ws
        .bank
        .cover
        .iter()
        .map(|c| bullet_key(&c.skeleton))
        .collect();
    let mut points: Vec<(String, Vec<String>)> = Vec::new();
    let mut voices: Vec<(String, Vec<String>)> = Vec::new();
    for b in batches {
        let src = source_name(&b.source);
        for p in &b.cover_points {
            if p.trim().is_empty() {
                continue;
            }
            match points
                .iter_mut()
                .find(|(x, _)| bullet_key(x) == bullet_key(p))
            {
                Some((_, s)) => push_source(s, &src),
                None => points.push((p.trim().to_string(), vec![src.clone()])),
            }
        }
        if let Some(v) = b.voice.as_deref().filter(|v| !v.trim().is_empty()) {
            match voices.iter_mut().find(|(x, _)| same_text(x, v)) {
                Some((_, s)) => push_source(s, &src),
                None => voices.push((v.to_string(), vec![src.clone()])),
            }
        }
    }
    for (text, sources) in points {
        let state = if held.contains(&bullet_key(&text)) {
            ReviewState::Same
        } else {
            ReviewState::New
        };
        rows.push(
            state,
            ReviewItem::CoverPoint { text },
            None,
            vec![],
            vec![],
            sources,
        );
    }
    for (text, sources) in voices {
        let item = ReviewItem::Voice { text: text.clone() };
        if ws.voice.notes.trim().is_empty() {
            rows.push(ReviewState::New, item, None, vec![], vec![], sources);
        } else if same_text(&ws.voice.notes, &text) {
            rows.push(
                ReviewState::Same,
                item,
                Some("voice".into()),
                vec![],
                vec![],
                sources,
            );
        } else {
            rows.push(
                ReviewState::Conflict,
                item,
                Some("voice".into()),
                vec![],
                vec![conflict("voice", &ws.voice.notes, &text)],
                sources,
            );
        }
    }
}

/// A self-identification fact or answer (`ReviewRow::sensitive`).
fn row_is_sensitive(item: &ReviewItem) -> bool {
    match item {
        ReviewItem::Fact { fact } => is_sensitive_field(&fact.field),
        ReviewItem::Answer { answer } => matches!(
            found_answer_home(answer),
            AnswerHome::Profile(f) if is_sensitive_field(f)
        ),
        _ => false,
    }
}

fn group_rank(g: ReviewGroup) -> u8 {
    match g {
        ReviewGroup::You => 0,
        ReviewGroup::Work => 1,
        ReviewGroup::Skills => 2,
        ReviewGroup::Applications => 3,
    }
}

/// One review list from one or more batches, against the bank (see the module rules).
pub fn build_review(batches: &[ImportBatch], inp: &ReviewInputs<'_>) -> ImportReview {
    let mut rows = Rows { rows: Vec::new() };
    let mut not_imported: Vec<Skipped> = Vec::new();
    let facts = fold_lists(fold_facts(batches, &mut not_imported));
    // A field-of-study order needs a school to sit on.
    let has_school = !inp.ws.identity.education.is_empty()
        || batches
            .iter()
            .any(|b| b.entries.iter().any(|e| e.kind == EntryKind::Education));
    // A standing permit answer sits on the citizenship countries.
    let has_country = inp
        .ws
        .profile
        .citizenship
        .iter()
        .any(|c| c.answer == PermitAnswer::Yes)
        || facts.iter().any(|f| f.home == FactHome::Citizenship);
    let facts: Vec<FoldFact> = facts
        .into_iter()
        .filter(|f| {
            if matches!(f.home, FactHome::Permit { .. }) && !has_country {
                not_imported.push(Skipped {
                    what: format!(
                        "{}: {} \"{}\"",
                        f.sources.join(", "),
                        f.fact.field,
                        f.fact.value
                    ),
                    why: "no citizenship country is known to hold it".into(),
                });
                false
            } else if f.home == FactHome::FieldOfStudy && !has_school {
                not_imported.push(Skipped {
                    what: format!(
                        "{}: field of study \"{}\"",
                        f.sources.join(", "),
                        f.fact.value
                    ),
                    why: "there is no school in the bank to hold it".into(),
                });
                false
            } else {
                true
            }
        })
        .collect();
    fact_rows(facts, inp.ws, &mut rows);
    answer_rows(batches, inp.ws, &mut rows);
    entry_rows(batches, inp, &mut rows, &mut not_imported);
    cover_and_voice_rows(batches, inp.ws, &mut rows);
    skill_rows(batches, inp, &mut rows, &mut not_imported);
    application_rows(batches, inp, &mut rows);
    let mut rows = rows.rows;
    // Remember each row's place before sorting, so `under` can name its row afterwards.
    for (i, r) in rows.iter_mut().enumerate() {
        r.id = i.to_string();
    }
    rows.sort_by_key(|r| group_rank(r.group));
    let named: HashMap<String, String> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (format!("{UNDER_INDEX}{}", r.id), format!("row-{}", i + 1)))
        .collect();
    for (i, r) in rows.iter_mut().enumerate() {
        r.id = format!("row-{}", i + 1);
        r.under = r.under.as_ref().and_then(|u| named.get(u).cloned());
        // The structured sources, in the labels' order (the window words them from these).
        r.found_in = r
            .sources
            .iter()
            .filter_map(|l| {
                batches
                    .iter()
                    .find(|b| source_name(&b.source) == *l)
                    .map(|b| b.source.clone())
            })
            .collect();
        if row_is_sensitive(&r.item) {
            r.sensitive = true;
            r.selected = false;
        }
    }
    for b in batches {
        let src = source_name(&b.source);
        for s in &b.not_imported {
            not_imported.push(Skipped {
                what: format!("{src}: {}", s.what),
                why: s.why.clone(),
            });
        }
    }
    ImportReview {
        rows,
        not_imported,
        readers: batches.iter().map(|b| b.reader.clone()).collect(),
        sources: batches.iter().map(|b| b.source.clone()).collect(),
        drafts_skipped: batches.iter().map(|b| b.drafts_skipped).sum(),
    }
}

// =============================================================================================
// Applying
// =============================================================================================

/// What applying the selected rows writes. Every list holds only what changes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ApplyPlan {
    pub identity: Option<Identity>,
    pub profile: Option<ApplicationProfile>,
    pub voice: Option<Voice>,
    /// Notes to write (new, or held ones that gained or changed something).
    pub notes: Vec<ProjectNote>,
    /// Held notes whose usable facts changed: versions built on them go stale.
    pub changed: Vec<String>,
    /// Fact cards to keep, by note id.
    pub fact_cards: Vec<(String, FactCard)>,
    pub skills: Vec<Skill>,
    pub library: Vec<LibraryAnswer>,
    pub cover: Vec<CoverPoint>,
    pub history: Vec<PastApplication>,
    pub notes_added: u32,
    pub bullets_added: u32,
    pub skills_confirmed: u32,
    /// Every applied job or project row and the note it landed in (`import.apply`'s
    /// `notes`: the window drafts bullets for new projects by these ids).
    pub entry_notes: Vec<AppliedNote>,
    /// Bullets applied with the themes their source named (a notes folder's `bank.md`), as
    /// `(text, themes)`: the bank keeps them on its copy of the bullet.
    pub bullet_themes: Vec<(String, Vec<String>)>,
}

impl ApplyPlan {
    /// Nothing to write (a review applied a second time).
    pub fn is_empty(&self) -> bool {
        self.identity.is_none()
            && self.profile.is_none()
            && self.voice.is_none()
            && self.notes.is_empty()
            && self.fact_cards.is_empty()
            && self.skills.is_empty()
            && self.library.is_empty()
            && self.cover.is_empty()
            && self.history.is_empty()
    }

    /// Something the ranking reads changed (skills, the jobs and their dates).
    pub fn affects_ranking(&self) -> bool {
        !self.skills.is_empty()
            || self.notes.iter().any(|n| n.kind == NoteKind::Job)
            || self.identity.is_some()
    }
}

/// What applying reads besides the review.
#[derive(Debug, Clone, Copy)]
pub struct ApplyInputs<'a> {
    pub ws: &'a WorkspaceView,
    pub history: &'a [PastApplication],
    pub fact_cards: &'a BTreeMap<String, FactCard>,
    pub now: Timestamp,
}

fn note_source(source: Option<&ImportSource>, e: &FoundEntry) -> NoteSource {
    let (kind, reference) = match source {
        Some(ImportSource::Resume { file }) => (SourceKind::Import, file.clone()),
        Some(ImportSource::LinkedIn { .. }) => (SourceKind::Import, "LinkedIn export".into()),
        Some(ImportSource::Projects) => (
            SourceKind::Local,
            e.facts
                .as_ref()
                .and_then(|c| c.folder.clone())
                .unwrap_or_default(),
        ),
        Some(ImportSource::GitHub { .. }) => (SourceKind::Github, e.link.clone()),
        Some(ImportSource::NotesFolder { .. }) => (SourceKind::Import, "notes folder".into()),
        Some(ImportSource::Applications { file }) => (SourceKind::Import, file.clone()),
        None => (SourceKind::Import, String::new()),
    };
    NoteSource {
        kind,
        reference,
        last_synced: None,
    }
}

fn source_of<'a>(review: &'a ImportReview, row: &'a ReviewRow) -> Option<&'a ImportSource> {
    // The structured source; a row from an older client names it by label only.
    row.found_in.first().or_else(|| {
        row.sources
            .first()
            .and_then(|n| review.sources.iter().find(|s| source_name(s) == *n))
    })
}

/// Every source a row was found in, structured (labels only from an older client).
fn sources_of<'a>(review: &'a ImportReview, row: &'a ReviewRow) -> Vec<&'a ImportSource> {
    if !row.found_in.is_empty() {
        return row.found_in.iter().collect();
    }
    row.sources
        .iter()
        .filter_map(|n| review.sources.iter().find(|s| source_name(s) == *n))
        .collect()
}

fn take(c: &ReviewConflict) -> Option<&str> {
    c.take_found.then_some(c.found.as_str())
}

/// The plan for the selected rows of `review` (see the module rules).
pub fn plan_apply(review: &ImportReview, inp: &ApplyInputs<'_>) -> ApplyPlan {
    let ws = inp.ws;
    let mut plan = ApplyPlan::default();
    let mut id = ws.identity.clone();
    let mut profile = ws.profile.clone();
    let mut voice = ws.voice.clone();
    let selected: Vec<&ReviewRow> = review.rows.iter().filter(|r| r.selected).collect();

    // ---- education first: a field-of-study order sits on the first school.
    for r in &selected {
        let ReviewItem::Entry { entry: e } = &r.item else {
            continue;
        };
        if e.kind != EntryKind::Education {
            continue;
        }
        let pos = id.education.iter().position(|h| {
            same_name(&h.school, &e.name) && same_degree(&h.degree, &h.dates, &e.role, &e.dates)
        });
        match (r.state, pos) {
            (_, None) => id.education.push(Education {
                school: e.name.trim().to_string(),
                degree: e.role.trim().to_string(),
                dates: e.dates.trim().to_string(),
                location: e.location.trim().to_string(),
                field_of_study: if e.summary.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![e.summary.trim().to_string()]
                },
                country: String::new(),
            }),
            (ReviewState::Conflict, Some(i)) => {
                let h = &mut id.education[i];
                for c in &r.conflicts {
                    let Some(v) = take(c) else { continue };
                    match c.field.as_str() {
                        "degree" => h.degree = v.to_string(),
                        "dates" => h.dates = v.to_string(),
                        "location" => h.location = v.to_string(),
                        _ => {}
                    }
                }
            }
            (_, Some(i)) => {
                let h = &mut id.education[i];
                fill_str(&mut h.degree, &e.role);
                fill_str(&mut h.dates, &e.dates);
                fill_str(&mut h.location, &e.location);
            }
        }
    }

    // ---- facts.
    for r in &selected {
        let ReviewItem::Fact { fact } = &r.item else {
            continue;
        };
        let Some(home) = home_of(&fact.field) else {
            continue;
        };
        let v = squash(&fact.value);
        let replace = r.state == ReviewState::Conflict && r.conflicts.iter().any(|c| c.take_found);
        match home {
            FactHome::Identity(f) => {
                if let Some(slot) = id_slot(&mut id, f)
                    && (slot.trim().is_empty() || replace)
                {
                    *slot = v;
                }
            }
            FactHome::SelfIntro => {
                if id.self_intro.trim().is_empty() || replace {
                    id.self_intro = v;
                }
            }
            FactHome::Profile(f) => {
                if let Some(slot) = profile_slot(&mut profile, f)
                    && (slot.trim().is_empty() || replace)
                {
                    *slot = v;
                }
            }
            // Lists drop an item another already says ([`list_rule`]); coursework keeps the
            // longer of two items one of which says the other.
            FactHome::Coursework => add_to_list(&mut id.coursework, v, true),
            FactHome::FieldOfStudy => {
                if let Some(first) = id.education.first_mut() {
                    add_to_list(&mut first.field_of_study, v, false);
                }
            }
            FactHome::LocationOrder => add_to_list(&mut profile.location_order, v, false),
            FactHome::HearAboutOrder => add_to_list(&mut profile.hear_about_order, v, false),
            FactHome::Language => {
                let Some(l) = language_of(&v) else { continue };
                match id
                    .languages
                    .iter_mut()
                    .find(|h| same_text(&h.language, &l.language))
                {
                    None => id.languages.push(l),
                    Some(h) if replace => {
                        if l.spoken != LanguageLevel::None {
                            h.spoken = l.spoken;
                        }
                        if l.written != LanguageLevel::None {
                            h.written = l.written;
                        }
                    }
                    Some(_) => {}
                }
            }
            FactHome::Address(part) => {
                if let Some(slot) = address_slot(&mut id.address, part)
                    && (slot.trim().is_empty() || replace)
                {
                    *slot = v;
                }
            }
            FactHome::Citizenship => match profile
                .citizenship
                .iter_mut()
                .find(|c| same_text(&c.country, &v))
            {
                Some(c) => c.answer = PermitAnswer::Yes,
                None => profile.citizenship.push(CountryFact {
                    country: v,
                    answer: PermitAnswer::Yes,
                }),
            },
            // After every citizenship (below).
            FactHome::Permit { .. } => {}
            FactHome::RatingDefault => {
                let Some(rung) = rung_of(&v) else { continue };
                let rule = profile
                    .rating_rule
                    .get_or_insert_with(SelfRatingRule::default);
                if rule.default.is_none() || replace {
                    rule.default = Some(rung);
                }
            }
            FactHome::RatingTop => {
                let rule = profile
                    .rating_rule
                    .get_or_insert_with(SelfRatingRule::default);
                if !rule.overrides.iter().any(|o| same_text(&o.subject, &v)) {
                    rule.overrides.push(RatingOverride {
                        subject: v,
                        rung: Rung::Expert,
                    });
                }
            }
        }
    }
    // Standing permit answers, for every country the user is a citizen of.
    for r in &selected {
        let ReviewItem::Fact { fact } = &r.item else {
            continue;
        };
        let Some(FactHome::Permit { work }) = home_of(&fact.field) else {
            continue;
        };
        let Some(answer) = permit_of(&fact.value) else {
            continue;
        };
        let countries: Vec<String> = profile
            .citizenship
            .iter()
            .filter(|c| c.answer == PermitAnswer::Yes)
            .map(|c| c.country.clone())
            .collect();
        let facts = if work {
            &mut profile.work_permit
        } else {
            &mut profile.residence_permit
        };
        for country in countries {
            match facts.iter_mut().find(|p| same_text(&p.country, &country)) {
                Some(p) if r.state == ReviewState::Conflict => p.answer = answer,
                Some(_) => {}
                None => facts.push(CountryFact { country, answer }),
            }
        }
    }

    // ---- standing answers.
    for r in &selected {
        let ReviewItem::Answer { answer: a } = &r.item else {
            continue;
        };
        let replace = r.state == ReviewState::Conflict && r.conflicts.iter().any(|c| c.take_found);
        match found_answer_home(a) {
            AnswerHome::WorkPermit { country, answer } => {
                match profile
                    .work_permit
                    .iter_mut()
                    .find(|c| same_text(&c.country, &country))
                {
                    Some(c) if replace => c.answer = answer,
                    Some(_) => {}
                    None => profile.work_permit.push(CountryFact { country, answer }),
                }
                if profile.work_authorization.trim().is_empty() {
                    profile.work_authorization = a.answer.trim().to_string();
                }
            }
            AnswerHome::Sponsorship { now, future, yes } => {
                let word = if yes { "Yes" } else { "No" };
                if now && (profile.sponsorship_now.trim().is_empty() || replace) {
                    profile.sponsorship_now = word.into();
                }
                if future && (profile.sponsorship_future.trim().is_empty() || replace) {
                    profile.sponsorship_future = word.into();
                }
            }
            AnswerHome::Profile(f) => {
                if let Some(slot) = profile_slot(&mut profile, f)
                    && (slot.trim().is_empty() || replace)
                {
                    *slot = a.answer.trim().to_string();
                }
            }
            AnswerHome::Salary(rule) => {
                if profile.salary_rule.is_none() || replace {
                    profile.salary_rule = Some(rule);
                }
                if profile.salary.trim().is_empty() || replace {
                    profile.salary = a.answer.trim().to_string();
                }
            }
            AnswerHome::Start(rule) => {
                if profile.start_rule.is_none() || replace {
                    profile.start_rule = Some(rule);
                }
                if profile.start_date.trim().is_empty() || replace {
                    profile.start_date = a.answer.trim().to_string();
                }
            }
            AnswerHome::HearAbout => {
                if !profile
                    .hear_about_order
                    .iter()
                    .any(|h| same_text(h, &a.answer))
                {
                    profile.hear_about_order.push(a.answer.trim().to_string());
                }
            }
            AnswerHome::Legal => {
                match profile
                    .legal
                    .iter_mut()
                    .find(|l| same_text(&l.topic, &a.question))
                {
                    Some(l) if replace => l.answer = a.answer.trim().to_string(),
                    Some(_) => {}
                    None => profile.legal.push(StandingAnswer {
                        id: format!("legal-{}", &stable_hash(&a.question.to_lowercase())[..10]),
                        topic: a.question.trim().to_string(),
                        answer: a.answer.trim().to_string(),
                    }),
                }
            }
            AnswerHome::Library => {
                let norm = crate::answers::normalize_question(&a.question);
                let held = ws
                    .library
                    .iter()
                    .chain(plan.library.iter())
                    .find(|l| l.question_norm == norm)
                    .cloned();
                match held {
                    Some(l) if replace && !same_text(&l.answer, &a.answer) => {
                        plan.library.push(LibraryAnswer {
                            answer: a.answer.trim().to_string(),
                            ..l
                        });
                    }
                    Some(_) => {}
                    None => plan.library.push(LibraryAnswer {
                        id: format!("ans-{}", &stable_hash(&norm)[..10]),
                        question_norm: norm,
                        question: a.question.trim().to_string(),
                        answer: a.answer.trim().to_string(),
                        scope: AnswerScope::Global,
                        kind: a.kind,
                        confirmed: true,
                    }),
                }
            }
        }
    }

    // ---- jobs and projects, through the round 4 merge.
    let mut imported: Vec<(ProjectNote, &FoundEntry)> = Vec::new();
    // The row each imported entry came from (in `imported`'s order).
    let mut imported_rows: Vec<String> = Vec::new();
    let mut imported_jobs: Vec<ExperienceEntry> = Vec::new();
    let mut origins: HashMap<String, BulletOrigin> = HashMap::new();
    // Working notes (proposed rows), each listed under its entry's row: they come in with
    // their entry, unconfirmed unless ticked.
    let notes_rows: Vec<&ReviewRow> = review
        .rows
        .iter()
        .filter(|r| r.proposed && matches!(r.item, ReviewItem::Entry { .. }))
        .collect();
    let mut unconfirmed: BTreeSet<String> = BTreeSet::new();
    let mut notes_used: BTreeSet<&str> = BTreeSet::new();
    fn take_notes(c: &ReviewRow, n: &mut ProjectNote, unconfirmed: &mut BTreeSet<String>) {
        let ReviewItem::Entry { entry: ce } = &c.item else {
            return;
        };
        for b in shadow_note(ce).bullets {
            let key = bullet_key(&b.text);
            if n.bullets.iter().any(|x| bullet_key(&x.text) == key) {
                continue;
            }
            if !c.selected {
                unconfirmed.insert(key);
            }
            n.bullets.push(b);
        }
    }
    for r in &selected {
        let ReviewItem::Entry { entry: e } = &r.item else {
            continue;
        };
        if e.kind == EntryKind::Education || r.state == ReviewState::Conflict || r.proposed {
            continue;
        }
        let mut n = shadow_note(e);
        n.source = note_source(source_of(review, r), e);
        for c in notes_rows
            .iter()
            .filter(|c| c.under.as_deref() == Some(r.id.as_str()))
        {
            take_notes(c, &mut n, &mut unconfirmed);
            notes_used.insert(c.id.as_str());
        }
        for b in &e.bullets {
            if !b.themes.is_empty()
                && !plan
                    .bullet_themes
                    .iter()
                    .any(|(t, _)| same_text(t, &b.text))
            {
                plan.bullet_themes
                    .push((b.text.trim().to_string(), b.themes.clone()));
            }
        }
        // Distinct ids within one apply (the merge makes them unique against the bank).
        let base = n.id.clone();
        let mut k = 2;
        while imported.iter().any(|(x, _)| x.id == n.id) {
            n.id = format!("{base}-{k}");
            k += 1;
        }
        for b in &n.bullets {
            origins
                .entry(bullet_key(&b.text))
                .or_insert(b.origin.clone());
        }
        if n.kind == NoteKind::Job {
            imported_jobs.push(ExperienceEntry {
                id: n.id.clone(),
                company: n.name.clone(),
                title: n.role.clone(),
                dates: n.dates.clone(),
                location: e.location.trim().to_string(),
                link: n.link.clone(),
            });
        }
        imported.push((n, e));
        imported_rows.push(r.id.clone());
    }
    // Working notes whose entry row was not applied: onto the held entry, or (ticked) with
    // their entry.
    for c in &notes_rows {
        if notes_used.contains(c.id.as_str()) || !(c.held_id.is_some() || c.selected) {
            continue;
        }
        let ReviewItem::Entry { entry: ce } = &c.item else {
            continue;
        };
        let mut n = shadow_note(ce);
        if c.held_id.is_some() {
            // Only the notes: the entry's other fields were the unticked row's to bring.
            n.role.clear();
            n.summary.clear();
            n.link.clear();
            n.skills.clear();
            n.tech.clear();
        }
        n.bullets.clear();
        take_notes(c, &mut n, &mut unconfirmed);
        n.source = note_source(source_of(review, c), ce);
        let base = n.id.clone();
        let mut k = 2;
        while imported.iter().any(|(x, _)| x.id == n.id) {
            n.id = format!("{base}-{k}");
            k += 1;
        }
        for b in &n.bullets {
            origins
                .entry(bullet_key(&b.text))
                .or_insert(b.origin.clone());
        }
        imported.push((n, ce));
        imported_rows.push(c.id.clone());
    }
    let notes_in: Vec<ProjectNote> = imported.iter().map(|(n, _)| n.clone()).collect();
    let m = merge_import(&ws.notes, &id.experiences, &notes_in, &imported_jobs, "");
    let held_keys: HashMap<String, BTreeSet<String>> = ws
        .notes
        .iter()
        .map(|n| {
            (
                n.id.clone(),
                n.bullets.iter().map(|b| bullet_key(&b.text)).collect(),
            )
        })
        .collect();
    let mut notes: Vec<ProjectNote> = m.notes;
    // Every bullet this apply added keeps its own origin (a notes folder's is `User`).
    for n in &mut notes {
        let held = held_keys.get(&n.id);
        for b in &mut n.bullets {
            let key = bullet_key(&b.text);
            if held.is_some_and(|h| h.contains(&key)) {
                continue;
            }
            if let Some(o) = origins.get(&key) {
                b.origin = o.clone();
            }
            // A working note the user did not tick stays proposed.
            if unconfirmed.contains(&key) {
                b.confirmed = false;
            }
        }
    }
    let mut changed: BTreeSet<String> = m.changed.into_iter().collect();
    if m.experiences != id.experiences {
        id.experiences = m.experiences;
    }
    plan.notes_added = m.notes_added;
    plan.bullets_added = m.bullets_added;

    // The note each applied entry landed in (for fact cards and skill sources).
    let all_notes = |notes: &[ProjectNote], shadow: &ProjectNote| -> Option<String> {
        notes
            .iter()
            .chain(ws.notes.iter())
            .find(|n| same_note(n, shadow))
            .map(|n| n.id.clone())
    };
    let mut entry_note: HashMap<String, String> = HashMap::new();
    for ((n, e), rid) in imported.iter().zip(&imported_rows) {
        let Some(nid) = all_notes(&notes, n) else {
            continue;
        };
        entry_note.insert(name_key(&e.name), nid.clone());
        plan.entry_notes.push(AppliedNote {
            row_id: rid.clone(),
            note_id: nid.clone(),
            kind: n.kind,
            added: !ws.notes.iter().any(|h| h.id == nid),
        });
        if let Some(card) = &e.facts
            && inp.fact_cards.get(&nid) != Some(card)
            && !plan.fact_cards.iter().any(|(x, _)| *x == nid)
        {
            plan.fact_cards.push((nid, card.clone()));
        }
    }

    // ---- selected entry conflicts replace the held value.
    for r in &selected {
        let ReviewItem::Entry { entry: e } = &r.item else {
            continue;
        };
        if e.kind == EntryKind::Education || r.state != ReviewState::Conflict {
            continue;
        }
        let Some(hid) = &r.held_id else { continue };
        let mut note = match notes.iter().position(|n| n.id == *hid) {
            Some(i) => notes.remove(i),
            None => match ws.notes.iter().find(|n| n.id == *hid) {
                Some(n) => n.clone(),
                None => continue,
            },
        };
        let before = note.clone();
        for c in &r.conflicts {
            let Some(v) = take(c) else { continue };
            match c.field.as_str() {
                "role" => note.role = v.to_string(),
                "dates" => note.dates = v.to_string(),
                "link" => note.link = v.to_string(),
                _ => {}
            }
        }
        if note.kind == NoteKind::Job
            && let Some(line) = id.experiences.iter_mut().find(|x| x.id == note.id)
        {
            for c in &r.conflicts {
                let Some(v) = take(c) else { continue };
                match c.field.as_str() {
                    "role" => line.title = v.to_string(),
                    "dates" => line.dates = v.to_string(),
                    "link" => line.link = v.to_string(),
                    _ => {}
                }
            }
        }
        if note != before {
            changed.insert(note.id.clone());
        }
        if !ws.notes.contains(&note) {
            notes.push(note);
        }
    }
    plan.changed = changed
        .into_iter()
        .filter(|c| ws.notes.iter().any(|n| n.id == *c))
        .collect();
    plan.notes = notes;

    // ---- skills: ticked ones confirmed, the rest proposed.
    for r in review.rows.iter() {
        let ReviewItem::Skill { skill: s } = &r.item else {
            continue;
        };
        if r.state == ReviewState::Same {
            continue;
        }
        let sid = crate::skills::skill_id(&s.name);
        if sid.is_empty() || crate::lexicon::is_topic(&s.name) {
            continue;
        }
        let projects: Vec<String> = s
            .seen_in
            .iter()
            .filter_map(|w| entry_note.get(&name_key(w)).cloned())
            .filter(|nid| {
                plan.notes
                    .iter()
                    .chain(ws.notes.iter())
                    .any(|n| n.id == *nid && n.kind == NoteKind::Project)
            })
            .collect();
        let mut sources: Vec<SkillSource> = projects
            .into_iter()
            .map(|note_id| SkillSource::Repo { note_id })
            .collect();
        let from_documents = sources_of(review, r)
            .iter()
            .any(|x| !matches!(x, ImportSource::Projects | ImportSource::GitHub { .. }));
        if from_documents || sources.is_empty() {
            sources.insert(0, SkillSource::Resume);
        }
        let held = ws
            .skills
            .iter()
            .find(|h| h.id == sid || h.aliases.iter().any(|a| crate::skills::skill_id(a) == sid));
        let next = match held {
            Some(h) => {
                let mut n = h.clone();
                if r.selected {
                    n.confirmed = true;
                }
                for src in sources {
                    if !n.sources.contains(&src) {
                        n.sources.push(src);
                    }
                }
                n
            }
            None => Skill {
                id: sid.clone(),
                name: s.name.trim().to_string(),
                aliases: Vec::new(),
                category: s
                    .category
                    .or_else(|| crate::lexicon::category_of(&s.name))
                    .unwrap_or(SkillCategory::ToolsPlatforms),
                sources,
                confirmed: r.selected,
            },
        };
        if held != Some(&next) && !plan.skills.iter().any(|x| x.id == next.id) {
            if next.confirmed && held.is_none_or(|h| !h.confirmed) {
                plan.skills_confirmed += 1;
            }
            plan.skills.push(next);
        }
    }

    // ---- cover points and voice.
    for r in &selected {
        match &r.item {
            ReviewItem::CoverPoint { text } => {
                let key = bullet_key(text);
                let held = ws
                    .bank
                    .cover
                    .iter()
                    .chain(plan.cover.iter())
                    .any(|c| bullet_key(&c.skeleton) == key);
                if !held {
                    plan.cover.push(CoverPoint {
                        id: format!("cover-{}", &stable_hash(&key)[..10]),
                        themes: Vec::new(),
                        skeleton: text.trim().to_string(),
                        source: "import".into(),
                    });
                }
            }
            ReviewItem::Voice { text } => {
                let replace =
                    r.state == ReviewState::Conflict && r.conflicts.iter().any(|c| c.take_found);
                if voice.notes.trim().is_empty() || replace {
                    voice.notes = text.trim().to_string();
                }
            }
            _ => {}
        }
    }

    // ---- applications into the history.
    for r in &selected {
        let ReviewItem::Application { application: a } = &r.item else {
            continue;
        };
        if r.state == ReviewState::Same {
            continue;
        }
        let held = inp.history.iter().chain(plan.history.iter()).any(|h| {
            same_application(&h.company, &h.role, &a.company, &a.role)
                && (h.date.is_none() || a.date.is_none() || h.date == a.date)
        });
        if held {
            continue;
        }
        let key = format!(
            "{}\u{1f}{}\u{1f}{}",
            name_key(&a.company),
            squash(&a.role).to_lowercase(),
            a.date.clone().unwrap_or_default()
        );
        plan.history.push(PastApplication {
            id: format!("hist-{}", &stable_hash(&key)[..12]),
            company: a.company.trim().to_string(),
            role: a.role.trim().to_string(),
            date: a.date.clone(),
            outcome: a.outcome,
            status: a.status.trim().to_string(),
            link: a.link.trim().to_string(),
            notes: a.notes.trim().to_string(),
            source_file: r.sources.first().cloned().unwrap_or_default(),
            added: inp.now,
        });
    }

    if id != ws.identity {
        plan.identity = Some(id);
    }
    if profile != ws.profile {
        plan.profile = Some(profile);
    }
    if voice != ws.voice {
        plan.voice = Some(voice);
    }
    plan
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::types::{AnswerKind, FoundBullet, Outcome, ReaderReport};

    /// Round 6: lists already in the bank fold by the round 5 rule, once and idempotently:
    /// coursework by words (the longer item stays, in the earlier place), the orders and the
    /// fields of study by equality only (order kept; a narrower order item stays).
    #[test]
    fn bank_lists_fold_once_by_the_list_rule() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let mut id = crate::Identity {
            coursework: s(&[
                "Data Structures",
                "Operating Systems",
                "Data Structures and Algorithms",
                "operating systems",
                "Compilers",
            ]),
            education: vec![crate::Education {
                field_of_study: s(&["Computer Science", "computer science", "Engineering"]),
                ..crate::Education::default()
            }],
            ..crate::Identity::default()
        };
        let mut p = crate::ApplicationProfile {
            hear_about_order: s(&["LinkedIn", "Company website", "linkedin", "Website"]),
            location_order: s(&["Seattle, WA", "Remote", "Seattle WA"]),
            ..crate::ApplicationProfile::default()
        };
        let gone = fold_bank_lists(&mut id, &mut p);
        assert_eq!(
            id.coursework,
            [
                "Data Structures and Algorithms",
                "Operating Systems",
                "Compilers"
            ]
        );
        assert_eq!(
            id.education[0].field_of_study,
            ["Computer Science", "Engineering"]
        );
        assert_eq!(
            p.hear_about_order,
            ["LinkedIn", "Company website", "Website"],
            "equality only: Website is not folded into Company website"
        );
        assert_eq!(p.location_order, ["Seattle, WA", "Remote"]);
        assert_eq!(gone, 2 + 1 + 1 + 1);
        // Idempotent.
        let (id2, p2) = (id.clone(), p.clone());
        assert_eq!(fold_bank_lists(&mut id, &mut p), 0);
        assert_eq!((id, p), (id2, p2));
    }

    fn resume_batch(file: &str) -> ImportBatch {
        ImportBatch {
            source: ImportSource::Resume { file: file.into() },
            identity: vec![
                FoundFact {
                    field: "email".into(),
                    value: "wren@halloway.example".into(),
                    from: "résumé".into(),
                },
                FoundFact {
                    field: "phone".into(),
                    value: "+1 555 010 9999".into(),
                    from: "résumé".into(),
                },
                FoundFact {
                    field: "pronouns".into(),
                    value: "they/them".into(),
                    from: "résumé".into(),
                },
            ],
            entries: vec![
                FoundEntry {
                    kind: EntryKind::Job,
                    name: "Harborline Freight".into(),
                    role: "Software Engineer III".into(),
                    dates: "Jun 2021 – Present".into(),
                    bullets: vec![
                        FoundBullet {
                            text: "Cut p99 dispatch latency to 210 ms.".into(),
                            origin: BulletOrigin::Resume { file: file.into() },
                            ..FoundBullet::default()
                        },
                        FoundBullet {
                            text: "Led the carrier API migration.".into(),
                            origin: BulletOrigin::Resume { file: file.into() },
                            ..FoundBullet::default()
                        },
                    ],
                    skills: vec!["Rust".into()],
                    ..FoundEntry::default()
                },
                FoundEntry {
                    kind: EntryKind::Project,
                    name: "Ledgerlite".into(),
                    summary: "Bill splitting.".into(),
                    ..FoundEntry::default()
                },
            ],
            skills: vec![
                FoundSkill {
                    name: "Postgres".into(),
                    category: None,
                    seen_in: vec!["résumé".into()],
                    ..FoundSkill::default()
                },
                FoundSkill {
                    name: "fintech".into(),
                    category: None,
                    seen_in: vec!["résumé".into()],
                    ..FoundSkill::default()
                },
            ],
            reader: ReaderReport {
                reader: "resume".into(),
                score: 90,
                unplaced: vec![],
                poor: false,
            },
            ..ImportBatch::default()
        }
    }

    fn notes_batch() -> ImportBatch {
        ImportBatch {
            source: ImportSource::NotesFolder {
                path: "D:\\fiction\\resume".into(),
                layout: None,
            },
            entries: vec![FoundEntry {
                kind: EntryKind::Project,
                name: "Ledgerlite".into(),
                bullets: vec![FoundBullet {
                    text: "Shared budgets with rule-based splitting.".into(),
                    origin: BulletOrigin::User,
                    ..FoundBullet::default()
                }],
                ..FoundEntry::default()
            }],
            skills: vec![FoundSkill {
                name: "PostgreSQL".into(),
                category: Some(SkillCategory::Database),
                seen_in: vec!["bank.md".into()],
                ..FoundSkill::default()
            }],
            applications: vec![FoundApplication {
                company: "Brindle Labs, Inc.".into(),
                role: "Platform Engineer".into(),
                date: Some("2026-03-14".into()),
                status: "Rejected".into(),
                outcome: Some(Outcome::Rejected),
                ..FoundApplication::default()
            }],
            answers: vec![
                FoundAnswer {
                    question: "Are you legally authorized to work in Canada?".into(),
                    answer: "Yes".into(),
                    kind: AnswerKind::Fact,
                    from: "identity.md".into(),
                    ..FoundAnswer::default()
                },
                FoundAnswer {
                    question: "Desired salary".into(),
                    answer: "95,000 CAD".into(),
                    kind: AnswerKind::Fact,
                    from: "identity.md".into(),
                    ..FoundAnswer::default()
                },
                FoundAnswer {
                    question: "Why do you want to work here?".into(),
                    answer: "Freight that moves safely.".into(),
                    kind: AnswerKind::Narrative,
                    from: "identity.md".into(),
                    ..FoundAnswer::default()
                },
            ],
            cover_points: vec!["I write things down.".into()],
            voice: Some("Plain words.".into()),
            ..ImportBatch::default()
        }
    }

    fn held() -> WorkspaceView {
        let mut ws = WorkspaceView::default();
        ws.identity.email = "wren@halloway.example".into();
        ws.identity.phone = "+1 555 010 7781".into();
        ws.notes.push(ProjectNote {
            id: "harborline".into(),
            name: "Harborline Freight".into(),
            kind: NoteKind::Job,
            role: "Software Engineer II".into(),
            dates: "2021 – Present".into(),
            bullets: vec![NoteBullet {
                id: "harborline-1".into(),
                text: "Cut p99 dispatch latency to 210 ms.".into(),
                verified: true,
                confirmed: true,
                origin: BulletOrigin::User,
            }],
            ..ProjectNote::default()
        });
        ws.identity.experiences.push(ExperienceEntry {
            id: "harborline".into(),
            company: "Harborline Freight".into(),
            title: "Software Engineer II".into(),
            dates: "2021 – Present".into(),
            ..ExperienceEntry::default()
        });
        ws
    }

    fn inputs<'a>(
        ws: &'a WorkspaceView,
        history: &'a [PastApplication],
        cards: &'a BTreeMap<String, FactCard>,
    ) -> ReviewInputs<'a> {
        ReviewInputs {
            ws,
            history,
            tracked: &[],
            aliases: &[],
            topics: &[],
            fact_cards: cards,
        }
    }

    fn rows_of(r: &ImportReview, pred: impl Fn(&ReviewRow) -> bool) -> Vec<&ReviewRow> {
        r.rows.iter().filter(|x| pred(x)).collect()
    }

    #[test]
    fn every_row_state_and_a_two_source_fold() {
        let ws = held();
        let cards = BTreeMap::new();
        let mut aliases_ws = ws.clone();
        aliases_ws.skills.push(Skill {
            id: "postgresql".into(),
            name: "PostgreSQL".into(),
            aliases: vec!["Postgres".into()],
            category: SkillCategory::Database,
            sources: vec![],
            confirmed: false,
        });
        let batches = [resume_batch("cv.pdf"), notes_batch()];
        let r = build_review(&batches, &inputs(&aliases_ws, &[], &cards));
        // Same: the email; Conflict: the phone, both values.
        let email = rows_of(
            &r,
            |x| matches!(&x.item, ReviewItem::Fact { fact } if fact.field == "email"),
        );
        assert_eq!(email[0].state, ReviewState::Same);
        let phone = rows_of(
            &r,
            |x| matches!(&x.item, ReviewItem::Fact { fact } if fact.field == "phone"),
        );
        assert_eq!(phone[0].state, ReviewState::Conflict);
        assert!(!phone[0].selected);
        assert_eq!(phone[0].conflicts[0].held, "+1 555 010 7781");
        assert_eq!(phone[0].conflicts[0].found, "+1 555 010 9999");
        // Adds: the held job gains one bullet; its different title is its own conflict row.
        let job = rows_of(
            &r,
            |x| matches!(&x.item, ReviewItem::Entry { entry } if entry.name == "Harborline Freight"),
        );
        assert_eq!(job.len(), 2, "{job:?}");
        assert_eq!(job[0].state, ReviewState::Adds);
        assert_eq!(
            job[0].adds[..2],
            [
                "+1 BULLETS".to_string(),
                "Led the carrier API migration.".to_string()
            ]
        );
        assert_eq!(job[1].state, ReviewState::Conflict);
        assert_eq!(job[1].conflicts[0].field, "role");
        // New, from two sources: one row listing both, both bullets.
        let ledger = rows_of(
            &r,
            |x| matches!(&x.item, ReviewItem::Entry { entry } if entry.name == "Ledgerlite"),
        );
        assert_eq!(ledger.len(), 1);
        assert_eq!(ledger[0].state, ReviewState::New);
        assert_eq!(ledger[0].sources, ["cv.pdf", "notes folder resume"]);
        // Skills: Postgres and PostgreSQL are one row (an alias), seen in both; a topic is left out.
        let skills = rows_of(&r, |x| x.group == ReviewGroup::Skills);
        assert_eq!(skills.len(), 1, "{skills:?}");
        let ReviewItem::Skill { skill } = &skills[0].item else {
            unreachable!()
        };
        assert_eq!(skill.name, "PostgreSQL");
        assert_eq!(skill.seen_in, ["résumé", "bank.md"]);
        assert_eq!(skills[0].state, ReviewState::Adds, "held but only proposed");
        assert!(r.not_imported.iter().any(|s| s.what.contains("fintech")));
        // The fact with no home is listed by name.
        assert!(r.not_imported.iter().any(|s| s.what.contains("pronouns")));
        // Groups in order.
        let groups: Vec<u8> = r.rows.iter().map(|x| group_rank(x.group)).collect();
        assert!(groups.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn apply_twice_changes_nothing_and_conflicts_follow_the_tick() {
        let mut ws = held();
        let cards = BTreeMap::new();
        let batches = [resume_batch("cv.pdf"), notes_batch()];
        let mut r = build_review(&batches, &inputs(&ws, &[], &cards));
        let now = Timestamp::from_unix(1_790_000_000);
        // Tick the phone conflict; leave the title conflict unticked.
        for row in &mut r.rows {
            if matches!(&row.item, ReviewItem::Fact { fact } if fact.field == "phone") {
                row.selected = true;
            }
        }
        let plan = plan_apply(
            &r,
            &ApplyInputs {
                ws: &ws,
                history: &[],
                fact_cards: &cards,
                now,
            },
        );
        let id = plan.identity.clone().unwrap();
        assert_eq!(id.phone, "+1 555 010 9999", "a ticked conflict replaces");
        let job = plan.notes.iter().find(|n| n.id == "harborline").unwrap();
        assert_eq!(
            job.role, "Software Engineer II",
            "an unticked conflict keeps"
        );
        assert_eq!(job.bullets.len(), 2);
        assert_eq!(
            job.bullets[1].origin,
            BulletOrigin::Resume {
                file: "cv.pdf".into()
            }
        );
        assert!(job.bullets[1].confirmed);
        let ledger = plan.notes.iter().find(|n| n.name == "Ledgerlite").unwrap();
        assert_eq!(ledger.bullets[0].origin, BulletOrigin::User);
        let profile = plan.profile.clone().unwrap();
        assert_eq!(profile.work_permit[0].country, "Canada");
        assert_eq!(profile.work_permit[0].answer, PermitAnswer::Yes);
        assert_eq!(profile.salary_rule.as_ref().unwrap().figure, Some(95_000));
        assert_eq!(
            plan.library.len(),
            1,
            "the narrative answer is a saved answer"
        );
        assert_eq!(plan.history.len(), 1);
        assert_eq!(plan.cover.len(), 1);
        assert_eq!(plan.voice.as_ref().unwrap().notes, "Plain words.");
        assert!(plan.skills.iter().all(|s| s.confirmed));

        // Write it, then apply the same review again: nothing.
        ws.identity = id;
        ws.profile = profile;
        ws.voice = plan.voice.clone().unwrap();
        for n in &plan.notes {
            match ws.notes.iter_mut().find(|x| x.id == n.id) {
                Some(x) => *x = n.clone(),
                None => ws.notes.push(n.clone()),
            }
        }
        ws.skills.extend(plan.skills.clone());
        ws.library.extend(plan.library.clone());
        ws.bank.cover.extend(plan.cover.clone());
        let history = plan.history.clone();
        let again = plan_apply(
            &r,
            &ApplyInputs {
                ws: &ws,
                history: &history,
                fact_cards: &cards,
                now,
            },
        );
        assert!(again.is_empty(), "{again:?}");
    }

    #[test]
    fn self_identification_is_a_sensitive_row_written_only_when_ticked() {
        let ws = held();
        let cards = BTreeMap::new();
        let mut b = notes_batch();
        b.identity.push(FoundFact {
            field: "profile.gender".into(),
            value: "Non-binary".into(),
            from: "identity.md".into(),
        });
        b.identity.push(FoundFact {
            field: "profile.dateOfBirth".into(),
            value: "1994-03-02".into(),
            from: "identity.md".into(),
        });
        b.answers.push(FoundAnswer {
            question: "Are you a protected veteran?".into(),
            answer: "I am not a protected veteran".into(),
            kind: AnswerKind::Fact,
            from: "identity.md".into(),
            ..FoundAnswer::default()
        });
        let batches = [b];
        let mut r = build_review(&batches, &inputs(&ws, &[], &cards));
        let sensitive = rows_of(&r, |x| x.sensitive);
        assert_eq!(sensitive.len(), 3, "{:?}", r.rows);
        assert!(
            sensitive
                .iter()
                .all(|x| !x.selected && x.group == ReviewGroup::You)
        );
        assert!(!r.not_imported.iter().any(|s| s.what.contains("gender")));
        // Every row names its sources structured, in the labels' order.
        assert!(r.rows.iter().all(|x| x.found_in.len() == x.sources.len()));
        assert!(matches!(
            r.rows[0].found_in[0],
            ImportSource::NotesFolder { .. }
        ));
        let now = Timestamp::from_unix(1_790_000_000);
        let plan = |r: &ImportReview| {
            plan_apply(
                r,
                &ApplyInputs {
                    ws: &ws,
                    history: &[],
                    fact_cards: &cards,
                    now,
                },
            )
        };
        let unticked = plan(&r);
        let p = unticked.profile.clone().unwrap_or_default();
        assert!(p.gender.is_empty() && p.date_of_birth.is_empty() && p.veteran.is_empty());
        // The new project's row and its note come back.
        let ledger = unticked
            .entry_notes
            .iter()
            .find(|n| n.kind == NoteKind::Project)
            .unwrap();
        assert!(ledger.added && ledger.row_id.starts_with("row-"));
        assert!(unticked.notes.iter().any(|n| n.id == ledger.note_id));
        for row in &mut r.rows {
            if row.sensitive {
                row.selected = true;
            }
        }
        let p = plan(&r).profile.unwrap();
        assert_eq!(p.gender, "Non-binary");
        assert_eq!(p.date_of_birth, "1994-03-02");
        assert_eq!(p.veteran, "I am not a protected veteran");
    }

    #[test]
    fn one_school_with_its_degree_spelled_two_ways_is_one_row() {
        let ws = held();
        let cards = BTreeMap::new();
        let school = |degree: &str| FoundEntry {
            kind: EntryKind::Education,
            name: "Cascade State University".into(),
            role: degree.into(),
            dates: "2014 – 2018".into(),
            ..FoundEntry::default()
        };
        let a = ImportBatch {
            source: ImportSource::Resume {
                file: "cv.pdf".into(),
            },
            entries: vec![school("B.S.")],
            ..ImportBatch::default()
        };
        let b = ImportBatch {
            source: ImportSource::LinkedIn {
                file: "export.zip".into(),
            },
            entries: vec![school("Bachelor of Science - BS, Computer Science")],
            ..ImportBatch::default()
        };
        let r = build_review(&[a, b], &inputs(&ws, &[], &cards));
        let schools = rows_of(
            &r,
            |x| matches!(&x.item, ReviewItem::Entry { entry } if entry.kind == EntryKind::Education),
        );
        assert_eq!(schools.len(), 1, "{schools:?}");
        assert_eq!(schools[0].sources.len(), 2);
        // Another school's years stay apart.
        let mut c = school("M.S.");
        c.dates = "2019 – 2021".into();
        let d = ImportBatch {
            source: ImportSource::Resume {
                file: "cv.pdf".into(),
            },
            entries: vec![school("B.S."), c],
            ..ImportBatch::default()
        };
        let r = build_review(&[d], &inputs(&ws, &[], &cards));
        assert_eq!(r.rows.len(), 2);
    }

    #[test]
    fn standing_answers_and_facts_find_their_homes() {
        assert_eq!(
            answer_home("Are you legally authorized to work in Canada?", "Yes"),
            AnswerHome::WorkPermit {
                country: "Canada".into(),
                answer: PermitAnswer::Yes
            }
        );
        assert_eq!(
            answer_home("Will you now or in the future require sponsorship?", "No"),
            AnswerHome::Sponsorship {
                now: true,
                future: true,
                yes: false
            }
        );
        assert_eq!(
            answer_home("Notice period", "Two weeks"),
            AnswerHome::Start(StartRule::WeeksAfterOffer(2))
        );
        assert_eq!(
            answer_home("Expected salary range", "90,000 - 110,000 USD"),
            AnswerHome::Salary(SalaryRule {
                figure: None,
                low: Some(90_000),
                high: Some(110_000),
                currency: "USD".into()
            })
        );
        assert_eq!(
            answer_home("Are you willing to relocate?", "Yes"),
            AnswerHome::Profile("relocate")
        );
        assert_eq!(
            answer_home("Are you bound by a non-compete agreement?", "No"),
            AnswerHome::Legal
        );
        assert_eq!(
            answer_home("Desired salary", "competitive"),
            AnswerHome::Library,
            "no figure: never guessed into the pay rule"
        );
        let l = language_of("French (spoken: Professional, written: Native)").unwrap();
        assert_eq!(l.language, "French");
        assert_eq!(l.spoken, LanguageLevel::Conversational);
        assert_eq!(l.written, LanguageLevel::Native);
        assert_eq!(
            language_of("German - Fluent").unwrap().spoken,
            LanguageLevel::Fluent
        );
        assert_eq!(
            home_of("profile.gender"),
            Some(FactHome::Profile("gender")),
            "self-identification has its profile field (a sensitive row, ticked by the user only)"
        );
        assert_eq!(
            home_of("education.fieldOfStudy"),
            Some(FactHome::FieldOfStudy)
        );
        for (name, _) in FACT_HOMES {
            assert!(home_of(name).is_some(), "{name}");
        }
    }

    #[test]
    fn applied_before_by_company_key_and_title_jaccard() {
        let history = vec![PastApplication {
            company: "Brindle Labs, Inc.".into(),
            role: "Platform Engineer".into(),
            date: Some("2026-03-14".into()),
            ..PastApplication::default()
        }];
        let tracked = vec![TrackedApplication {
            company: "Tern Health".into(),
            role: "Senior Staff Engineer, Platform".into(),
            date: Some("2026-05-01".into()),
        }];
        let ix = AppliedIndex::new(&history, &tracked);
        assert_eq!(
            ix.find("brindle labs", "Engineer, Platform")
                .unwrap()
                .date
                .as_deref(),
            Some("2026-03-14")
        );
        // Round 5 correction: one title's words inside the other's is the same role for the
        // mark (it only asks; the mark names the earlier title so the user judges).
        assert_eq!(
            ix.find("Brindle Labs", "Senior Platform Engineer")
                .unwrap()
                .role,
            "Platform Engineer"
        );
        assert!(
            ix.find("Brindle Labs", "Platform Product Manager")
                .is_none(),
            "1/4 and neither inside the other"
        );
        assert!(
            ix.find("Tern Health", "Platform Senior Staff Engineer")
                .is_some()
        );
        assert!(ix.find("Other Co", "Platform Engineer").is_none());
        assert!(
            ix.find("Brindle", "Platform Engineer").is_none(),
            "another company key"
        );
        assert_eq!(
            applied_before_sentence(&AppliedBefore {
                date: Some("2026-03-14".into()),
                role: "Platform Engineer".into()
            }),
            "Already applied on 2026-03-14 as Platform Engineer."
        );
    }

    fn plan_of(r: &ImportReview, ws: &WorkspaceView) -> ApplyPlan {
        plan_apply(
            r,
            &ApplyInputs {
                ws,
                history: &[],
                fact_cards: &BTreeMap::new(),
                now: Timestamp::from_unix(1_790_000_000),
            },
        )
    }

    fn notes_folder(entries: Vec<FoundEntry>) -> ImportBatch {
        ImportBatch {
            source: ImportSource::NotesFolder {
                path: "D:\\notes".into(),
                layout: None,
            },
            entries,
            ..ImportBatch::default()
        }
    }

    fn bullet(text: &str, proposed: bool) -> FoundBullet {
        FoundBullet {
            text: text.into(),
            origin: BulletOrigin::User,
            proposed,
            themes: Vec::new(),
        }
    }

    /// Round 5 correction: a notes folder's working notes are a row of their own, listed
    /// under their entry's row, never ticked; applied unticked they land unconfirmed (never
    /// used), ticked the user has confirmed them; `(verify)` stays unverified either way.
    #[test]
    fn working_notes_are_a_proposed_row_under_their_entry() {
        let ws = WorkspaceView::default();
        let cards = BTreeMap::new();
        let entry = FoundEntry {
            kind: EntryKind::Project,
            name: "Tidewatch".into(),
            bullets: vec![
                bullet("Built Tidewatch for 300 users.", false),
                bullet("Alerts arrive within 30 seconds (verify)", true),
                bullet("Built **Tidewatch** for 300 users.", true),
            ],
            ..FoundEntry::default()
        };
        let r = build_review(&[notes_folder(vec![entry])], &inputs(&ws, &[], &cards));
        let entries: Vec<&ReviewRow> = rows_of(&r, |x| matches!(x.item, ReviewItem::Entry { .. }));
        assert_eq!(entries.len(), 2);
        let (main, notes) = (entries[0], entries[1]);
        assert!(main.selected && !main.proposed && main.under.is_none());
        assert!(!notes.selected && notes.proposed);
        assert_eq!(notes.under.as_deref(), Some(main.id.as_str()));
        let ReviewItem::Entry { entry: m } = &main.item else {
            unreachable!()
        };
        let ReviewItem::Entry { entry: n } = &notes.item else {
            unreachable!()
        };
        assert_eq!(m.bullets.len(), 1, "the ready bullet only");
        assert_eq!(
            n.bullets
                .iter()
                .map(|b| b.text.as_str())
                .collect::<Vec<_>>(),
            ["Alerts arrive within 30 seconds (verify)"],
            "the working note that repeats the ready bullet folds into it"
        );
        assert_eq!(notes.adds[0], "+1 FROM YOUR NOTES");

        // Unticked: kept, unconfirmed.
        let plan = plan_of(&r, &ws);
        let note = &plan.notes[0];
        assert_eq!(note.bullets.len(), 2);
        assert!(note.bullets[0].confirmed && note.bullets[0].verified);
        assert!(!note.bullets[1].confirmed && !note.bullets[1].verified);
        // Ticked: the user confirmed it; still unverified.
        let mut r2 = r.clone();
        for row in &mut r2.rows {
            if row.proposed {
                row.selected = true;
            }
        }
        let plan = plan_of(&r2, &ws);
        assert!(plan.notes[0].bullets[1].confirmed);
        assert!(!plan.notes[0].bullets[1].verified);
        // The entry's row unticked and the entry new: nothing lands, unless the notes are
        // ticked (then they bring their entry).
        let mut r3 = r.clone();
        for row in &mut r3.rows {
            if !row.proposed && matches!(row.item, ReviewItem::Entry { .. }) {
                row.selected = false;
            }
        }
        assert!(plan_of(&r3, &ws).notes.is_empty());
        for row in &mut r3.rows {
            if row.proposed {
                row.selected = true;
            }
        }
        let plan = plan_of(&r3, &ws);
        assert_eq!(plan.notes[0].bullets.len(), 1);
        assert!(plan.notes[0].bullets[0].confirmed);
    }

    /// A held entry with nothing new but working notes: the notes' row adds them to the held
    /// note, unconfirmed, without touching its other fields.
    #[test]
    fn working_notes_land_on_a_held_entry() {
        let mut ws = WorkspaceView::default();
        ws.notes.push(ProjectNote {
            id: "tidewatch".into(),
            name: "Tidewatch".into(),
            kind: NoteKind::Project,
            summary: "Held summary.".into(),
            bullets: vec![NoteBullet {
                id: "tidewatch-1".into(),
                text: "Built Tidewatch for 300 users.".into(),
                verified: true,
                confirmed: true,
                origin: BulletOrigin::User,
            }],
            ..ProjectNote::default()
        });
        let cards = BTreeMap::new();
        let entry = FoundEntry {
            kind: EntryKind::Project,
            name: "Tidewatch".into(),
            summary: "Another summary.".into(),
            bullets: vec![
                bullet("Built Tidewatch for 300 users.", false),
                bullet("Started after a mooring line snapped.", true),
            ],
            ..FoundEntry::default()
        };
        let r = build_review(&[notes_folder(vec![entry])], &inputs(&ws, &[], &cards));
        let states: Vec<(ReviewState, bool)> =
            rows_of(&r, |x| matches!(x.item, ReviewItem::Entry { .. }))
                .iter()
                .map(|x| (x.state, x.proposed))
                .collect();
        assert_eq!(
            states,
            [(ReviewState::Same, false), (ReviewState::Adds, true)]
        );
        let plan = plan_of(&r, &ws);
        let n = plan.notes.iter().find(|n| n.id == "tidewatch").unwrap();
        assert_eq!(n.summary, "Held summary.");
        assert_eq!(n.bullets.len(), 2);
        assert!(!n.bullets[1].confirmed);
    }

    /// A skill the vocabulary does not know is offered unticked and kept proposed.
    #[test]
    fn an_unknown_skill_is_proposed_never_confirmed_by_the_import() {
        let ws = WorkspaceView::default();
        let cards = BTreeMap::new();
        let mut b = notes_folder(Vec::new());
        b.skills = vec![
            FoundSkill {
                name: "Kelpwire".into(),
                seen_in: vec!["Tidewatch".into()],
                proposed: true,
                ..FoundSkill::default()
            },
            FoundSkill {
                name: "Rust".into(),
                seen_in: vec!["bank.md".into()],
                ..FoundSkill::default()
            },
        ];
        let r = build_review(&[b], &inputs(&ws, &[], &cards));
        let kelp = rows_of(
            &r,
            |x| matches!(&x.item, ReviewItem::Skill { skill } if skill.name == "Kelpwire"),
        )[0];
        assert!(kelp.proposed && !kelp.selected);
        let rust = rows_of(
            &r,
            |x| matches!(&x.item, ReviewItem::Skill { skill } if skill.name == "Rust"),
        )[0];
        assert!(!rust.proposed && rust.selected);
        let plan = plan_of(&r, &ws);
        let kelp = plan.skills.iter().find(|s| s.name == "Kelpwire").unwrap();
        assert!(!kelp.confirmed);
        assert!(plan.skills.iter().any(|s| s.name == "Rust" && s.confirmed));
    }

    /// After a real notes-folder import: an unknown item of a skills list is offered only
    /// when it reads as a skill's name; phrases and lists are counted under one reason; the
    /// proposals go most-seen first, the known skills keep their order.
    #[test]
    fn a_phrase_in_a_skills_list_is_counted_and_proposals_go_most_seen_first() {
        let mut ws = WorkspaceView::default();
        // A name the user already confirmed stays, whatever its shape.
        ws.skills.push(Skill {
            id: crate::skills::skill_id("Dockside Manifest Reconciliation Service Toolkit"),
            name: "Dockside Manifest Reconciliation Service Toolkit".into(),
            confirmed: true,
            ..Skill::default()
        });
        let cards = BTreeMap::new();
        let found = |name: &str, seen: &[&str], proposed: bool| FoundSkill {
            name: name.into(),
            seen_in: seen.iter().map(|s| s.to_string()).collect(),
            proposed,
            ..FoundSkill::default()
        };
        let mut b = notes_folder(Vec::new());
        b.skills = vec![
            found("Rust", &["bank.md"], false),
            found("Kelpwire", &["Tidewatch"], true),
            found(
                "realtime sync between the dock tablets and the office",
                &["Tidewatch"],
                true,
            ),
            found("Postgres; Redis; a queue", &["Tidewatch"], true),
            found("React + Vite", &["Harbor Map"], true),
            found("maps/routing/geocoding", &["Harbor Map"], true),
            found("Edge functions for billing.", &["Harbor Map"], true),
            found("with a custom scheduler", &["Harbor Map"], true),
            found("Gullnet", &["Tidewatch", "Harbor Map", "Ledgerline"], true),
            found("TypeScript", &["Harbor Map"], false),
            found("Tidepad SDK", &["Tidewatch", "Ledgerline"], true),
            found(
                "Dockside Manifest Reconciliation Service Toolkit",
                &["Ledgerline"],
                true,
            ),
        ];
        let r = build_review(&[b], &inputs(&ws, &[], &cards));
        let names: Vec<&str> = rows_of(&r, |x| matches!(x.item, ReviewItem::Skill { .. }))
            .iter()
            .map(|x| match &x.item {
                ReviewItem::Skill { skill } => skill.name.as_str(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            names,
            [
                "Rust",
                "Gullnet",
                "Tidepad SDK",
                "TypeScript",
                "Kelpwire",
                "Dockside Manifest Reconciliation Service Toolkit",
            ]
        );
        let phrases: Vec<&Skipped> = r
            .not_imported
            .iter()
            .filter(|s| s.what.contains("in a skills list"))
            .collect();
        assert_eq!(phrases.len(), 1, "{:?}", r.not_imported);
        assert_eq!(phrases[0].what, "6 phrases in a skills list");
        assert_eq!(phrases[0].why, "not skill names");
        assert_eq!(skills_list_phrases(1).what, "1 phrase in a skills list");
        // The proposals stay unticked; the held name is the same skill.
        for x in rows_of(&r, |x| matches!(x.item, ReviewItem::Skill { .. })) {
            let ReviewItem::Skill { skill } = &x.item else {
                unreachable!()
            };
            match skill.name.as_str() {
                "Gullnet" | "Tidepad SDK" | "Kelpwire" => assert!(x.proposed && !x.selected),
                "Dockside Manifest Reconciliation Service Toolkit" => {
                    assert_eq!(x.state, ReviewState::Same)
                }
                _ => assert!(!x.proposed),
            }
        }
    }

    /// After a real notes-folder import: imported coursework keeps one of two items one of
    /// which says the other (the longer, in the earlier place); the how-you-heard, location
    /// and field-of-study orders drop only an item equal to another once normalised (a shorter
    /// item later in an order is a fallback for the form filler).
    #[test]
    fn a_list_item_inside_a_longer_one_is_dropped() {
        let cards = BTreeMap::new();
        let fact = |field: &str, value: &str| FoundFact {
            field: field.into(),
            value: value.into(),
            from: "identity.md".into(),
        };
        let mut b = notes_folder(Vec::new());
        b.identity = vec![
            fact("coursework", "Data Structures"),
            fact("coursework", "Operating Systems"),
            fact("coursework", "Data Structures and Algorithms"),
            fact("coursework", "data  structures AND algorithms"),
            fact("coursework", "Algorithms"),
            fact("coursework", "Machine Learning"),
            fact("profile.hearAboutOrder", "Company website"),
            fact("profile.hearAboutOrder", "LinkedIn"),
            fact("profile.hearAboutOrder", "linkedin"),
            fact("profile.hearAboutOrder", "LinkedIn Jobs"),
            fact("profile.locationOrder", "Halifax, NS"),
            fact("profile.locationOrder", "NS Halifax"),
            fact("profile.locationOrder", "Halifax"),
            fact("profile.locationOrder", "Remote"),
            fact("education.fieldOfStudy", "Software Engineering"),
            fact("education.fieldOfStudy", "software  engineering"),
            fact("education.fieldOfStudy", "Engineering"),
        ];
        let values = |r: &ImportReview, field: &str| -> Vec<String> {
            rows_of(
                r,
                |x| matches!(&x.item, ReviewItem::Fact { fact } if fact.field == field),
            )
            .iter()
            .map(|x| match &x.item {
                ReviewItem::Fact { fact } => fact.value.clone(),
                _ => unreachable!(),
            })
            .collect()
        };
        let ws = WorkspaceView::default();
        let r = build_review(std::slice::from_ref(&b), &inputs(&ws, &[], &cards));
        assert_eq!(
            values(&r, "coursework"),
            [
                "Data Structures and Algorithms",
                "Operating Systems",
                "Machine Learning"
            ]
        );
        // Orders: equal once normalised goes; a shorter fallback stays.
        assert_eq!(
            values(&r, "profile.hearAboutOrder"),
            ["Company website", "LinkedIn", "LinkedIn Jobs"]
        );
        assert_eq!(
            values(&r, "profile.locationOrder"),
            ["Halifax, NS", "Halifax", "Remote"]
        );
        // (No school in this bank: the field of study is listed as not imported, folded first.)
        assert_eq!(
            r.not_imported
                .iter()
                .filter(|s| s.what.contains("field of study"))
                .count(),
            2,
            "{:?}",
            r.not_imported
        );
        // The item kept carries every source of the ones dropped.
        let mut two = b.clone();
        two.source = ImportSource::Resume {
            file: "wren_resume.pdf".into(),
        };
        two.identity = vec![fact("coursework", "Data Structures")];
        let r2 = build_review(&[b.clone(), two], &inputs(&ws, &[], &cards));
        let dsa = rows_of(
            &r2,
            |x| matches!(&x.item, ReviewItem::Fact { fact } if fact.value == "Data Structures and Algorithms"),
        )[0];
        assert_eq!(dsa.sources.len(), 2, "{:?}", dsa.sources);

        // Against the bank: an item a held one already says is the same; a longer one takes
        // the held shorter one's place when applied.
        let mut held = WorkspaceView::default();
        held.identity.coursework = vec![
            "Compilers".into(),
            "Machine Learning Systems".into(),
            "Data Structures".into(),
        ];
        let r = build_review(std::slice::from_ref(&b), &inputs(&held, &[], &cards));
        let ml = rows_of(
            &r,
            |x| matches!(&x.item, ReviewItem::Fact { fact } if fact.value == "Machine Learning"),
        )[0];
        assert_eq!(ml.state, ReviewState::Same);
        let plan = plan_of(&r, &held);
        let id = plan.identity.as_ref().expect("coursework changed");
        assert_eq!(
            id.coursework,
            [
                "Compilers",
                "Machine Learning Systems",
                "Data Structures and Algorithms",
                "Operating Systems"
            ]
        );
        // Applying again changes nothing.
        let mut again = held.clone();
        again.identity.coursework = id.coursework.clone();
        let r = build_review(std::slice::from_ref(&b), &inputs(&again, &[], &cards));
        let plan = plan_of(&r, &again);
        assert!(
            plan.identity
                .as_ref()
                .is_none_or(|i| i.coursework == again.identity.coursework),
            "{:?}",
            plan.identity
        );
        // The rule itself.
        assert!(list_item_within(
            "Data Structures",
            "Data Structures and Algorithms"
        ));
        assert!(list_item_within("data structures", "Data  Structures"));
        assert!(!list_item_within(
            "Data Structures and Algorithms",
            "Data Structures"
        ));
        assert!(!list_item_within("", "Data Structures"));
    }

    /// Round 5 correction: the identity file's permit paragraph, citizenship, rating rules,
    /// address and salary range find their homes; drafts are counted.
    #[test]
    fn permits_ratings_address_and_the_salary_range() {
        let ws = WorkspaceView::default();
        let cards = BTreeMap::new();
        let fact = |field: &str, value: &str| FoundFact {
            field: field.into(),
            value: value.into(),
            from: "identity.md".into(),
        };
        let mut b = notes_folder(Vec::new());
        b.identity = vec![
            fact("profile.workPermit", "Not Applicable"),
            fact("profile.residencePermit", "Not Applicable"),
            fact("profile.citizenship", "US"),
            fact("profile.ratingDefault", "second-highest"),
            fact("profile.ratingTop", "SQL"),
            fact("profile.ratingTop", "statistics"),
            fact("address.line1", "9 Elm Row"),
            fact("address.postalCode", "04401"),
        ];
        b.answers = vec![FoundAnswer {
            question: "Desired salary".into(),
            answer: "$100,000".into(),
            range: "$100,000 to $120,000".into(),
            from: "identity.md".into(),
            ..FoundAnswer::default()
        }];
        b.drafts_skipped = 3;
        let r = build_review(&[b.clone(), b.clone()], &inputs(&ws, &[], &cards));
        assert_eq!(r.drafts_skipped, 6);
        assert!(
            r.not_imported.iter().all(|s| !s.what.contains("Permit")),
            "{:?}",
            r.not_imported
        );
        let plan = plan_of(&r, &ws);
        let p = plan.profile.clone().unwrap();
        assert_eq!(p.citizenship[0].country, "US");
        assert_eq!(p.work_permit[0].country, "US");
        assert_eq!(p.work_permit[0].answer, PermitAnswer::NotApplicable);
        assert_eq!(p.residence_permit[0].answer, PermitAnswer::NotApplicable);
        let rule = p.rating_rule.clone().unwrap();
        assert_eq!(rule.default, Some(Rung::Advanced));
        assert_eq!(rule.overrides.len(), 2);
        assert!(rule.overrides.iter().all(|o| o.rung == Rung::Expert));
        let s = p.salary_rule.clone().unwrap();
        assert_eq!(
            (s.figure, s.low, s.high),
            (Some(100_000), Some(100_000), Some(120_000))
        );
        let id = plan.identity.clone().unwrap();
        assert_eq!(id.address.line1, "9 Elm Row");
        assert_eq!(id.address.postal_code, "04401");
        // Without a citizenship country a permit answer has nowhere to sit: listed.
        let mut lone = notes_folder(Vec::new());
        lone.identity = vec![fact("profile.workPermit", "Not Applicable")];
        let r = build_review(&[lone], &inputs(&ws, &[], &cards));
        assert!(r.rows.is_empty());
        assert!(r.not_imported[0].why.contains("citizenship"));
        // The same rung twice reads as the same.
        assert_eq!(rung_of("Second-highest"), Some(Rung::Advanced));
        assert_eq!(rung_of("the top rung"), Some(Rung::Expert));
        assert_eq!(rung_of("whatever feels right"), None);
    }

    /// Round 5 correction, from a real case: the history's `Early Career AI Engineer` and the
    /// company's posting `Software Engineer, Early Career (AI)` are one role (Jaccard 4/5 with
    /// `AI` kept); two clearly different roles at one company are not.
    #[test]
    fn applied_before_keeps_two_letter_words_and_takes_a_title_inside_another() {
        let history = vec![
            PastApplication {
                company: "Lumen Foundry".into(),
                role: "Early Career AI Engineer".into(),
                date: Some("2026-08-02".into()),
                ..PastApplication::default()
            },
            PastApplication {
                company: "Quillmark".into(),
                role: "Data Analyst".into(),
                date: Some("2026-07-01".into()),
                ..PastApplication::default()
            },
        ];
        let ix = AppliedIndex::new(&history, &[]);
        let got = ix
            .find(
                "Lumen Foundry, Inc.",
                "Software Engineer, Early Career (AI)",
            )
            .unwrap();
        assert_eq!(got.role, "Early Career AI Engineer", "the earlier role");
        assert_eq!(got.date.as_deref(), Some("2026-08-02"));
        assert!(
            title_jaccard(
                "Early Career AI Engineer",
                "Software Engineer, Early Career (AI)"
            ) >= AppliedBefore::APPLIED_JACCARD
        );
        // Two-letter words count as words.
        assert!(applied_tokens("Software Engineer, Early Career (AI)").contains("ai"));
        assert!(
            ix.find("Lumen Foundry", "Security Operations Lead")
                .is_none(),
            "a different role at the same company"
        );
        assert!(
            ix.find("Quillmark", "Software Engineer").is_none(),
            "Data Analyst and Software Engineer share no word"
        );
        assert!(
            ix.find("Quillmark", "Senior Data Analyst, Payments")
                .is_some(),
            "the earlier title inside the new one"
        );
        // Stop words never make a match on their own.
        assert!(applied_tokens("Head of the Lab").contains("head"));
        assert!(!applied_tokens("Head of the Lab").contains("of"));
        assert!(applied_tokens("QA Lead, UX").contains("ux"));
    }
}
