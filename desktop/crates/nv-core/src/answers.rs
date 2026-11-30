//! The fill planner and the answer library (port of `apply.ts`). The fact boundary is the
//! load-bearing wall: a value comes from identity, the profile, the résumé version or a confirmed
//! library answer whose scope applies, or the row says "needs you". Nothing is guessed in either
//! answer mode.
//!
//! Rules carried over from the original workflow:
//! - a work-authorization or sponsorship answer applies only to the country it was given for: a
//!   library answer only when scoped to the role's country, the profile only when the role is in
//!   the profile's country. An unknown role country is not assumed to be home;
//! - optional opt-ins (marketing, talent network) and optional boxes are never ticked, in every
//!   answer mode;
//! - a required consent is `RowState::Consent` (the user's to give) in `SemiManual`; in
//!   `Automatic` it is `Ready` (ticked) with a note that it will be listed in the report;
//! - voluntary self-identification uses the profile value, never a chosen option;
//! - a date of birth is only offered when the field is required;
//! - a recorded value that is not one of a select's options is not forced into one.
//!
//! Round 3 (§4.4), each with a regression test (`tests/answers_round3.rs`):
//! - a bare `Address` gets the one-line postal address only when `line1` is set, never the
//!   city-level `identity.location`; address parts map to `MailingAddress`;
//! - `work permit` and `residence permit` are their own kind, country-bound, checked before
//!   sponsorship and work authorization; `citizen(ship)` is its own kind, country-bound;
//! - self-ratings go through `answer_rules::rate_on_scale` (exact option text, never position;
//!   a scale that does not map completely needs the user);
//! - phone device type, field of study, languages, location preference, how-you-heard, pay
//!   (figure, range, currency with the decoy guard), start date, worked-here-before and standing
//!   legal answers (exact topic only) follow the profile's rules; the legacy `salary`,
//!   `start_date` and `hear_about` strings are the fallback when no rule is set;
//! - employment history on a real form is the real jobs only.
//!
//! Owner: nv-core engine (round-3 rules: C).

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::answer_rules::{
    currency_option, first_offered, language_level_option, phone_device_option, rate_on_scale,
    salary_for, standing_answer, worked_before,
};
use crate::direct::{AnswerRules, Classified};
use crate::text::norm;
use crate::types::{
    Answer, AnswerMode, AnswerScope, AnswersForYou, Confidence, CountryFact, FormQuestion,
    FormQuestionType, LanguageLevel, LibraryAnswer, PermitAnswer, PhoneDevice, Portal, PortalNote,
    PortalNoteKind, PortalNoteState, QuestionKind, ResumeVersion, SelfIdAnswers, Target, Timestamp,
    WillingnessAnswers, WorkspaceView,
};
pub use crate::types::{FillSection, RowSource};

/// The value of a required consent row that `Automatic` mode ticks.
pub const CONSENT_TICKED: &str = "ticked";
/// The value of an optional opt-in row (never ticked).
pub const LEFT_UNTICKED: &str = "left unticked";
/// The note on a self-rating row when the rule keeps a value the site already shows
/// (`SelfRatingRule::keep_prefilled`): `wizard::decide` never overwrites such a field.
pub const KEEP_IF_PREFILLED: &str = "A self-rating: a value the site already shows is kept.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RowState {
    /// Answer on file.
    Ready,
    /// Required, and no recorded answer.
    #[default]
    NeedsYou,
    /// Optional and unknown: left blank and flagged.
    Blank,
    /// Narrative draft marked low-confidence.
    Review,
    /// A box only the user can agree to.
    Consent,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillRow {
    /// `FormQuestion::id`.
    pub id: String,
    pub section: FillSection,
    pub label: String,
    pub value: String,
    pub source: RowSource,
    pub state: RowState,
    pub required: bool,
    pub note: Option<String>,
    /// The library answer the value came from (`source = Library`, or a close saved answer
    /// used for a willingness question, `source = AnsweredForYou`).
    #[serde(default)]
    pub library_id: Option<String>,
    /// Round 7: the rule that chose the value (`source = AnsweredForYou`): `willingness.<id>`,
    /// `selfId.decline`, `preference.<topic>`, `similar`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// Round 7: that rule in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_note: Option<String>,
    /// Round 7: what the question asks about (`direct::classify`), on a row the recorded facts
    /// did not answer (`build_fill_plan_direct` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<QuestionKind>,
    /// Round 7: the answer offered pre-filled when the user is asked (a close saved answer, the
    /// user's own preference); always one of the field's options when it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    /// Round 7: where the user's answer is remembered (`direct::remember_scope`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remember: Option<AnswerScope>,
}

impl FillRow {
    /// The answer this row puts into the form, with its source and section. `None` for a row
    /// with nothing to place (blank, needs you, a consent still the user's, an opt-in left
    /// unticked). A `Review` row is placed with `Confidence::Low`.
    pub fn to_answer(&self) -> Option<Answer> {
        let confidence = match self.state {
            RowState::Ready if self.value != LEFT_UNTICKED => Confidence::Ok,
            RowState::Review => Confidence::Low,
            _ => return None,
        };
        let value = self.value.trim();
        if value.is_empty() {
            return None;
        }
        Some(Answer {
            question: self.label.clone(),
            answer: value.to_string(),
            words: u32::try_from(value.split_whitespace().count()).unwrap_or(u32::MAX),
            confidence,
            submitted: false,
            field_ref: Some(self.id.clone()),
            library_id: self.library_id.clone(),
            source: self.source,
            section: self.section,
            rule: self.rule.clone(),
            rule_note: self.rule_note.clone(),
            options: Vec::new(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillPlan {
    pub rows: Vec<FillRow>,
    pub ready: u32,
    pub needs_you: Vec<FillRow>,
    pub flagged: Vec<FillRow>,
    /// No required field is unknown.
    pub can_proceed: bool,
    /// Rows came from the portal's published form (else the standard dozen fields).
    pub from_real_form: bool,
}

// ---------------------------------------------------------------------------------------------
// Patterns. Compiled once; a pattern that failed to compile matches nothing (never panics), and
// a test asserts every one compiles.

struct Pat(Option<Regex>);

impl Pat {
    fn new(p: &str) -> Pat {
        Pat(Regex::new(p).ok())
    }

    fn is_match(&self, s: &str) -> bool {
        self.0.as_ref().is_some_and(|r| r.is_match(s))
    }
}

struct Pats {
    first_name: Pat,
    last_name: Pat,
    preferred_name: Pat,
    full_name: Pat,
    email: Pat,
    phone: Pat,
    linkedin: Pat,
    github: Pat,
    website: Pat,
    sponsor: Pat,
    future: Pat,
    now: Pat,
    work_auth: Pat,
    clearance: Pat,
    over18: Pat,
    dob: Pat,
    gender: Pat,
    race: Pat,
    veteran: Pat,
    disability: Pat,
    relocate: Pat,
    work_mode: Pat,
    start_date: Pat,
    /// A start date that is a fact about another time (`start date of your last job`).
    start_not: Pat,
    salary: Pat,
    hear_about: Pat,
    references: Pat,
    location: Pat,
    school: Pat,
    degree: Pat,
    consent: Pat,
    opt_in: Pat,
    resume_file: Pat,
    cover_file: Pat,
    // Round 3.
    phone_device: Pat,
    permit: Pat,
    citizen: Pat,
    worked_before: Pat,
    rating: Pat,
    currency: Pat,
    work_history: Pat,
    current_employer: Pat,
    location_pref: Pat,
    field_of_study: Pat,
    address_line1: Pat,
    address_line2: Pat,
    region: Pat,
    postal: Pat,
    country: Pat,
    address: Pat,
    city: Pat,
    phone_ext: Pat,
    today: Pat,
    language: Pat,
    spoken: Pat,
    written: Pat,
}

static PATS: LazyLock<Pats> = LazyLock::new(|| Pats {
    // Every pattern is anchored on word boundaries: "ethnicity" must not match "city",
    // "preference" must not match "reference". A wrong fact in a field is worse than none.
    first_name: Pat::new(r"\b(first|given) name\b"),
    last_name: Pat::new(r"\b(last|family) name\b|\bsurname\b"),
    preferred_name: Pat::new(r"\bpreferred\b.*\bname\b"),
    full_name: Pat::new(r"^(full |legal |your )?name\b"),
    email: Pat::new(r"\be-?mail\b"),
    phone: Pat::new(r"\b(phone|mobile)\b"),
    linkedin: Pat::new(r"\blinkedin\b"),
    github: Pat::new(r"\bgithub\b"),
    website: Pat::new(r"\b(website|portfolio|personal site)\b"),
    sponsor: Pat::new(r"\bsponsor(ship)?\b|\bvisa\b"),
    future: Pat::new(r"\bfuture\b"),
    now: Pat::new(r"\bnow\b"),
    // Permits and citizenship are their own kinds (checked first), never work authorization.
    work_auth: Pat::new(
        r"\b(authori[sz]ed|eligible|legally)\b.{0,40}\bwork\b|\bwork authori[sz]ation\b|\bright to work\b",
    ),
    clearance: Pat::new(r"\bclearance\b"),
    over18: Pat::new(r"\b(18|eighteen) years\b|\bover 18\b|\bat least 18\b"),
    dob: Pat::new(r"\bdate of birth\b|\bbirth ?date\b"),
    gender: Pat::new(r"\bgender\b|\bpronouns?\b"),
    race: Pat::new(r"\brace\b|\bethnicity\b|\bethnic\b|\bhispanic\b"),
    veteran: Pat::new(r"\bveteran\b"),
    disability: Pat::new(r"\bdisabilit(y|ies)\b|\bdisabled\b"),
    relocate: Pat::new(r"\brelocat(e|ion|ing)\b"),
    work_mode: Pat::new(r"\bwork (mode|arrangement)\b"),
    // Round 7 correction: the start rule answers every common wording of "when can you start".
    start_date: Pat::new(
        r"\bstart date\b|\bwhen (can|could|would|will) you (start|begin|join)\b|\bearliest (possible )?(start|starting|availability)\b|\bavaila(ble|bility) to (start|begin)\b|\bdate available\b|\bavailable start\b|\bnotice period\b",
    ),
    start_not: Pat::new(
        r"\b(last|previous|prior|current|former|most recent|first) (job|role|position|employer|employment|company)\b|\bwhen did you\b|\b(employment|job|role|position|work|contract|course|degree) start date\b|\bstart date of\b|\bstarted\b",
    ),
    salary: Pat::new(r"\bsalary\b|\bcompensation\b|\bpay expectations?\b"),
    hear_about: Pat::new(r"\bhow did you (hear|find)\b|\breferral source\b"),
    references: Pat::new(r"\breferences?\b"),
    // `Address` is not a location: the city-level place never fills a postal-address field.
    location: Pat::new(r"\b(location|city)\b|\bwhere are you (based|located)\b"),
    school: Pat::new(r"\b(school|university|college)\b"),
    degree: Pat::new(r"\bdegree\b"),
    consent: Pat::new(
        r"\bi (have read and |have read, understood and )?(agree|consent|certify|acknowledge|understand|confirm|accept|attest)\b|\bprivacy (policy|notice|agreement|statement)\b|\bterms\b|\barbitration\b|\bbackground check\b|\bby (checking|submitting|clicking)\b",
    ),
    opt_in: Pat::new(
        r"\btalent (network|community|pool)\b|\bmarketing\b|\bnewsletter\b|\bfuture (roles|opportunities|openings|positions|jobs)\b|\bkeep me (posted|updated|informed)\b|\bjob alerts?\b|\btext messages?\b|\bsms\b",
    ),
    resume_file: Pat::new(r"\b(resume|résumé|cv)\b"),
    cover_file: Pat::new(r"\bcover\b"),
    phone_device: Pat::new(r"\bphone\b.{0,20}\b(type|device)\b|\bdevice type\b|\btype of phone\b"),
    permit: Pat::new(r"\b(work|residen(ce|cy|t))\s+permits?\b|\bpermit to (work|reside)\b"),
    citizen: Pat::new(r"\bcitizen(s|ship)?\b"),
    worked_before: Pat::new(
        r"\b(previously|ever) (worked|been employed)\b|\bworked (for|at|with)\b.{1,60}\bbefore\b|\bformer employee\b|\bworked here\b|\bhave you worked for us\b",
    ),
    rating: Pat::new(
        r"\brate (your|yourself)\b|\bself[- ]?(rating|assessment)\b|\b(proficiency|experience|expertise|skill) level\b|\blevel of (experience|expertise|proficiency)\b|\bhow would you rate\b|\bhow (experienced|proficient) are you\b",
    ),
    currency: Pat::new(r"\bcurrency\b"),
    work_history: Pat::new(r"\b(employment|work) history\b|\b(previous|past|prior) employers?\b"),
    current_employer: Pat::new(r"^\s*(your )?current (company|employer)\b"),
    location_pref: Pat::new(
        r"\b(preferred|preference)\b.{0,30}\b(location|office|site|city)\b|\blocation preference\b|\bwhich (location|office|site)\b|\bwhere would you (like|prefer) to work\b",
    ),
    field_of_study: Pat::new(r"\bfield of study\b|\bmajor\b|\bdiscipline\b|\barea of study\b"),
    address_line1: Pat::new(r"\baddress (line )?(1|one)\b|\bstreet( address)?\b|^\s*line 1\b"),
    address_line2: Pat::new(
        r"\baddress (line )?(2|two)\b|^\s*line 2\b|\bapartment\b|\bapt\b|\bsuite\b",
    ),
    region: Pat::new(r"^\s*(state|province|region|county)\b|\bstate ?/ ?province\b"),
    postal: Pat::new(r"\b(postal|zip|post) ?code\b|\bpostcode\b|^\s*zip\b"),
    country: Pat::new(
        r"^\s*(country|country of residence|country ?/ ?region|country or region)\s*\*?\s*$",
    ),
    address: Pat::new(r"\baddress\b"),
    // The postal address's city box (`City`, `Town`, `City / Town`), not "Current city".
    city: Pat::new(r"^\s*(city|town|city ?/ ?town)\s*\*?\s*$"),
    // A phone's extension is never the phone number.
    phone_ext: Pat::new(r"\b(ext|extension)\b"),
    today: Pat::new(
        r"^\s*(today'?s date|today|current date|date signed|signature date|date of signature)\s*(\(.*\))?\s*\*?\s*$",
    ),
    language: Pat::new(r"^\s*languages?\s*\*?\s*$"),
    spoken: Pat::new(r"\bspoken\b|\bspeaking\b|\boral\b"),
    written: Pat::new(r"\bwritten\b|\bwriting\b|\breading\b"),
});

// ---------------------------------------------------------------------------------------------
// Question normalization and the library.

/// Words that never change what a question asks.
const FILLER: &[&str] = &["please", "kindly", "the", "a", "an"];

/// Contractions spelled out so `What's` and `What is` match.
const CONTRACTIONS: &[(&str, &str)] = &[
    ("what's", "what is"),
    ("you're", "you are"),
    ("you've", "you have"),
    ("you'll", "you will"),
    ("i'm", "i am"),
    ("i've", "i have"),
    ("we're", "we are"),
    ("don't", "do not"),
    ("doesn't", "does not"),
    ("won't", "will not"),
    ("can't", "cannot"),
    ("isn't", "is not"),
    ("aren't", "are not"),
    ("haven't", "have not"),
];

/// The key a question is matched by: `norm`, `(optional)`/`(required)` removed, contractions
/// spelled out, punctuation (including trailing `?` and `*`) stripped, filler words (`please`,
/// `the`, `a`, `an`, `kindly`) dropped, whitespace collapsed and trimmed. Idempotent.
pub fn normalize_question(q: &str) -> String {
    let s = norm(q)
        .replace("(optional)", " ")
        .replace("(required)", " ");
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut words: Vec<String> = Vec::new();
    for raw in cleaned.split_whitespace() {
        let tok = raw.trim_matches('\'');
        if tok.is_empty() {
            continue;
        }
        let expanded = CONTRACTIONS
            .iter()
            .find(|(c, _)| *c == tok)
            .map_or(tok, |(_, e)| *e);
        for w in expanded.split(' ') {
            let w: String = w.chars().filter(|c| *c != '\'').collect();
            if !w.is_empty() && !FILLER.contains(&w.as_str()) {
                words.push(w);
            }
        }
    }
    words.join(" ")
}

/// Where the application is: who it is for and in which country the role sits.
#[derive(Debug, Clone, Default)]
struct Ctx {
    employer: Option<String>,
    /// Canonical country name, or the normalized text when it is not a known country.
    country: Option<String>,
}

fn employer_key(s: &str) -> String {
    let n = normalize_question(s);
    let mut words: Vec<&str> = n.split(' ').filter(|w| !w.is_empty()).collect();
    while words.len() > 1
        && matches!(
            words.last(),
            Some(&("inc" | "llc" | "ltd" | "limited" | "gmbh" | "corp" | "corporation" | "co"))
        )
    {
        words.pop();
    }
    words.join(" ")
}

fn country_key(s: &str) -> String {
    canonical_country(s).map_or_else(|| normalize_question(s), str::to_string)
}

/// 0 = employer, 1 = country, 2 = global; `None` when the scope does not apply here.
fn scope_rank(scope: &AnswerScope, ctx: &Ctx) -> Option<u8> {
    match scope {
        AnswerScope::Employer(e) => ctx
            .employer
            .as_deref()
            .filter(|c| !employer_key(e).is_empty() && employer_key(c) == employer_key(e))
            .map(|_| 0),
        AnswerScope::Country(c) => ctx
            .country
            .as_deref()
            .filter(|x| !country_key(c).is_empty() && country_key(x) == country_key(c))
            .map(|_| 1),
        AnswerScope::Global => Some(2),
    }
}

/// The confirmed answer for `question` with the narrowest applicable scope that `allow` accepts.
/// Ties keep library order.
fn best_match<'a>(
    library: &'a [LibraryAnswer],
    question: &str,
    ctx: &Ctx,
    allow: impl Fn(&AnswerScope) -> bool,
) -> Option<&'a LibraryAnswer> {
    let key = normalize_question(question);
    if key.is_empty() {
        return None;
    }
    library
        .iter()
        .filter(|a| a.confirmed && !a.answer.trim().is_empty() && allow(&a.scope))
        .filter(|a| {
            normalize_question(&a.question) == key || normalize_question(&a.question_norm) == key
        })
        .filter_map(|a| scope_rank(&a.scope, ctx).map(|r| (r, a)))
        .min_by_key(|(r, _)| *r)
        .map(|(_, a)| a)
}

/// The confirmed library answer for a question, by normalized wording; the most specific scope
/// wins (employer, then country, then global). `scope` is the application's context: with
/// `Employer(e)` the candidates are `e`'s answers and global ones, with `Country(c)` `c`'s and
/// global ones, with `Global` global ones only.
pub fn match_answer<'a>(
    library: &'a [LibraryAnswer],
    question: &str,
    scope: &AnswerScope,
) -> Option<&'a LibraryAnswer> {
    let ctx = match scope {
        AnswerScope::Global => Ctx::default(),
        AnswerScope::Country(c) => Ctx {
            employer: None,
            country: Some(c.clone()),
        },
        AnswerScope::Employer(e) => Ctx {
            employer: Some(e.clone()),
            country: None,
        },
    };
    best_match(library, question, &ctx, |_| true)
}

// ---------------------------------------------------------------------------------------------
// Countries.

pub use crate::geo::location_country;
use crate::geo::{COUNTRIES, canonical_country};

fn plain(s: &str) -> String {
    normalize_question(s)
}

/// A select option that is exactly `Not applicable` or `N/A` once case, spaces and punctuation
/// are dropped (`Not Applicable`, `N/A`, `n.a.`, `NA`). Exact, never by similarity: `Not
/// applicable to me` or `No` is not one. Round 4: a stored `PermitAnswer::NotApplicable` picks it.
pub fn is_not_applicable_option(option: &str) -> bool {
    let k: String = option
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    k == "notapplicable" || k == "na"
}

/// A country named in free text (a question or a recorded answer). Names only, plus `US`,
/// `U.S.` and `USA` written in capitals, so the pronoun "us" never counts.
pub(crate) fn text_country(text: &str) -> Option<&'static str> {
    let lower = format!(" {} ", plain(text));
    for (name, aliases) in COUNTRIES {
        let names = std::iter::once(*name).chain(aliases.iter().copied());
        for n in names {
            let n = plain(n);
            // Codes and the ambiguous "america" are not read from prose.
            if n.len() <= 3 || n == "america" {
                continue;
            }
            if lower.contains(&format!(" {n} ")) {
                return Some(name);
            }
        }
    }
    let caps = text.contains("U.S.")
        || text
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w == "US" || w == "USA");
    caps.then_some("United States")
}

// ---------------------------------------------------------------------------------------------
// Rows.

/// Which part of a language row a field asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LangPart {
    Name,
    Spoken,
    Written,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    /// Ordinary fact.
    Plain,
    /// Work authorization or sponsorship: bound to a country.
    CountryBound,
    /// Date of birth: only when required.
    BirthDate,
    /// Voluntary self-identification.
    SelfId,
    /// A work permit (`work: true`) or residence permit: its own kind, bound to a country.
    Permit { work: bool },
    /// Citizenship: its own kind, bound to a country.
    Citizenship,
    /// A self-rating scale (`answer_rules::rate_on_scale`).
    Rating,
    /// An ordered preference: the first entry the options offer (`value` is the legacy
    /// fallback, used when the order is empty).
    Ordered(Vec<String>),
    /// Pay: the salary rule's figure for this field (`value` is the legacy fallback).
    Salary,
    /// The pay currency (the decoy guard).
    Currency,
    /// The start rule, as a date or a phrase (`value` is the legacy fallback).
    Start,
    /// The phone's device type.
    Device,
    /// One part of a language row.
    Language(LangPart),
    /// A standing legal answer on an exact topic.
    Legal,
    /// Worked for this employer before.
    WorkedBefore,
}

struct Resolved {
    value: String,
    source: RowSource,
    section: FillSection,
    kind: Kind,
}

fn full_url(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() || s.starts_with("http://") || s.starts_with("https://") {
        s.to_string()
    } else {
        format!("https://{s}")
    }
}

/// The postal address on one line, when `line1` is set.
fn one_line_address(a: &crate::types::MailingAddress) -> String {
    if a.line1.trim().is_empty() {
        return String::new();
    }
    let region_postal = [a.region.trim(), a.postal_code.trim()]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    [
        a.line1.trim(),
        a.line2.trim(),
        a.city.trim(),
        region_postal.as_str(),
        a.country.trim(),
    ]
    .iter()
    .filter(|s| !s.is_empty())
    .copied()
    .collect::<Vec<_>>()
    .join(", ")
}

/// The real jobs, one per line (`Title, Employer (dates)`).
fn job_lines(ws: &WorkspaceView) -> String {
    ws.identity
        .experiences
        .iter()
        .map(|e| format!("{}, {} ({})", e.title, e.company, e.dates))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What the rest of the form asks that changes how one label is read: a postal-address block (a
/// first address line or a postal code beside it) splits the address into its boxes.
#[derive(Debug, Clone, Copy, Default)]
struct FormShape {
    /// The form has a box for the postal address's first line.
    line1: bool,
    /// The form has its own second address line.
    line2: bool,
    /// The form has a postal-code box.
    code: bool,
}

impl FormShape {
    fn of(questions: &[FormQuestion]) -> FormShape {
        let short = |q: &FormQuestion| {
            let l = q.label.to_lowercase();
            (l.chars().count() <= 48).then_some(l)
        };
        let labels: Vec<String> = questions.iter().filter_map(short).collect();
        let any = |p: &Pat| labels.iter().any(|l| p.is_match(l));
        FormShape {
            line1: any(&PATS.address_line1),
            line2: any(&PATS.address_line2),
            code: any(&PATS.postal),
        }
    }

    /// The form asks for the address in its own boxes (a first line or a postal code).
    fn postal(self) -> bool {
        self.line1 || self.code
    }
}

/// Which recorded fact, if any, a form label is asking for, on a form of this shape.
fn resolve(ws: &WorkspaceView, label: &str, form: FormShape) -> Option<Resolved> {
    let postal = form.postal();
    let l = label.to_lowercase();
    let p = &PATS;
    let id = &ws.identity;
    let pr = &ws.profile;
    let mut name_parts = id.name.split_whitespace();
    let first = name_parts.next().unwrap_or_default().to_string();
    let rest = name_parts.collect::<Vec<_>>().join(" ");
    let hit = |value: String, source: RowSource, section: FillSection, kind: Kind| {
        Some(Resolved {
            value,
            source,
            section,
            kind,
        })
    };
    use FillSection as S;
    use RowSource::{Identity as I, Profile as P};
    if p.first_name.is_match(&l) {
        return hit(first, I, S::Contact, Kind::Plain);
    }
    if p.last_name.is_match(&l) {
        return hit(rest, I, S::Contact, Kind::Plain);
    }
    if p.preferred_name.is_match(&l) {
        return None; // a preference, not a recorded fact
    }
    if p.full_name.is_match(&l) {
        return hit(id.name.clone(), I, S::Contact, Kind::Plain);
    }
    if p.email.is_match(&l) {
        return hit(id.email.clone(), I, S::Contact, Kind::Plain);
    }
    if p.phone_device.is_match(&l) {
        return hit(String::new(), I, S::Contact, Kind::Device);
    }
    if p.phone.is_match(&l) {
        // No extension is recorded: the box stays empty (or is the user's when required).
        if p.phone_ext.is_match(&l) {
            return hit(String::new(), I, S::Contact, Kind::Plain);
        }
        return hit(id.phone.clone(), I, S::Contact, Kind::Plain);
    }
    if p.linkedin.is_match(&l) {
        return hit(full_url(&id.linkedin), I, S::Contact, Kind::Plain);
    }
    if p.github.is_match(&l) {
        return hit(full_url(&id.github), I, S::Contact, Kind::Plain);
    }
    if p.website.is_match(&l) {
        return hit(full_url(&id.website), I, S::Contact, Kind::Plain);
    }
    // A standing legal answer on its exact topic beats every pattern below (a long screening
    // question that names countries is not a citizenship question).
    if let Some(a) = standing_answer(&pr.legal, label) {
        return hit(a.answer.trim().to_string(), P, S::Eligibility, Kind::Legal);
    }
    // Eligibility and self-ID come before location, so a long question that merely mentions a
    // place is never answered with an address. Permits and citizenship come first: they are
    // their own facts, never the work-authorization answer.
    if p.permit.is_match(&l) {
        let work = !l.contains("resid");
        return hit(String::new(), P, S::Eligibility, Kind::Permit { work });
    }
    if p.citizen.is_match(&l) {
        return hit(String::new(), P, S::Eligibility, Kind::Citizenship);
    }
    if p.sponsor.is_match(&l) {
        let v = if p.future.is_match(&l) && !p.now.is_match(&l) {
            pr.sponsorship_future.clone()
        } else if !pr.sponsorship_now.trim().is_empty() {
            pr.sponsorship_now.clone()
        } else {
            pr.sponsorship_future.clone()
        };
        return hit(v, P, S::Eligibility, Kind::CountryBound);
    }
    if p.work_auth.is_match(&l) {
        return hit(
            pr.work_authorization.clone(),
            P,
            S::Eligibility,
            Kind::CountryBound,
        );
    }
    if p.clearance.is_match(&l) {
        return hit(pr.clearance.clone(), P, S::Eligibility, Kind::Plain);
    }
    if p.over18.is_match(&l) {
        return hit(pr.over18.clone(), P, S::Eligibility, Kind::Plain);
    }
    if p.dob.is_match(&l) {
        return hit(pr.date_of_birth.clone(), P, S::Eligibility, Kind::BirthDate);
    }
    if p.gender.is_match(&l) {
        return hit(pr.gender.clone(), P, S::VoluntarySelfId, Kind::SelfId);
    }
    if p.race.is_match(&l) {
        return hit(pr.race.clone(), P, S::VoluntarySelfId, Kind::SelfId);
    }
    if p.veteran.is_match(&l) {
        return hit(pr.veteran.clone(), P, S::VoluntarySelfId, Kind::SelfId);
    }
    if p.disability.is_match(&l) {
        return hit(pr.disability.clone(), P, S::VoluntarySelfId, Kind::SelfId);
    }
    if p.worked_before.is_match(&l) {
        return hit(String::new(), P, S::Questions, Kind::WorkedBefore);
    }
    if p.rating.is_match(&l) {
        return hit(String::new(), P, S::Questions, Kind::Rating);
    }
    if p.relocate.is_match(&l) {
        return hit(pr.relocate.clone(), P, S::Logistics, Kind::Plain);
    }
    if p.work_mode.is_match(&l) {
        return hit(pr.work_mode.clone(), P, S::Logistics, Kind::Plain);
    }
    if p.start_date.is_match(&l) && !p.start_not.is_match(&l) {
        return hit(pr.start_date.clone(), P, S::Logistics, Kind::Start);
    }
    if p.currency.is_match(&l) {
        return hit(String::new(), P, S::Logistics, Kind::Currency);
    }
    if p.salary.is_match(&l) {
        return hit(pr.salary.clone(), P, S::Logistics, Kind::Salary);
    }
    if p.hear_about.is_match(&l) {
        return hit(
            pr.hear_about.clone(),
            P,
            S::Logistics,
            Kind::Ordered(pr.hear_about_order.clone()),
        );
    }
    if p.references.is_match(&l) {
        return hit(pr.references.clone(), P, S::Logistics, Kind::Plain);
    }
    // Employment history is the real jobs only, on a real form too.
    if p.work_history.is_match(&l) {
        return hit(job_lines(ws), I, S::WorkHistory, Kind::Plain);
    }
    if p.current_employer.is_match(&l) {
        let current: Vec<&str> = id
            .experiences
            .iter()
            .filter(|e| e.dates.to_lowercase().contains("present"))
            .map(|e| e.company.as_str())
            .collect();
        let v = if current.len() == 1 {
            current[0].to_string()
        } else {
            String::new()
        };
        return hit(v, I, S::WorkHistory, Kind::Plain);
    }
    // Short labels only ("Location", "Current city", "School"): a sentence-length question
    // containing one of these words is a company question, not a field.
    let short = l.chars().count() <= 48;
    if short && p.location_pref.is_match(&l) {
        return hit(
            String::new(),
            P,
            S::Logistics,
            Kind::Ordered(pr.location_order.clone()),
        );
    }
    let edu = id.education.first();
    if short && p.field_of_study.is_match(&l) {
        let order = edu.map(|e| e.field_of_study.clone()).unwrap_or_default();
        return hit(String::new(), I, S::Education, Kind::Ordered(order));
    }
    let addr = &id.address;
    if short && p.address_line1.is_match(&l) {
        return hit(addr.line1.clone(), I, S::Contact, Kind::Plain);
    }
    if short && p.address_line2.is_match(&l) {
        return hit(addr.line2.clone(), I, S::Contact, Kind::Plain);
    }
    if short && p.postal.is_match(&l) {
        return hit(addr.postal_code.clone(), I, S::Contact, Kind::Plain);
    }
    if short && p.region.is_match(&l) {
        return hit(addr.region.clone(), I, S::Contact, Kind::Plain);
    }
    if short && p.country.is_match(&l) {
        return hit(addr.country.clone(), I, S::Contact, Kind::Plain);
    }
    // A bare `Address`: the one-line postal address, never the city-level location. Beside its
    // own postal-code box (and no first-line box) it is the street only, with the second line
    // when the form has no box for it: the city, state and code have their own boxes.
    if short && p.address.is_match(&l) {
        let v = if addr.line1.trim().is_empty() {
            String::new()
        } else if form.code && !form.line1 {
            let mut street = vec![addr.line1.trim()];
            if !form.line2 {
                street.push(addr.line2.trim());
            }
            street
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            one_line_address(addr)
        };
        return hit(v, I, S::Contact, Kind::Plain);
    }
    // The city box of a postal address (the form also asks for its first line): the address's
    // city, else the place's own city (`Tacoma, WA` -> `Tacoma`), never the place with its
    // state beside a separate state box. A lone `City` keeps the city-level place below.
    if postal && p.city.is_match(&l) {
        let city = if addr.city.trim().is_empty() {
            id.location.split(',').next().unwrap_or_default().trim()
        } else {
            addr.city.trim()
        };
        return hit(city.to_string(), I, S::Contact, Kind::Plain);
    }
    if short && p.location.is_match(&l) {
        return hit(id.location.clone(), I, S::Contact, Kind::Plain);
    }
    if short && p.school.is_match(&l) {
        let v = edu.map(|e| e.school.clone()).unwrap_or_default();
        return hit(v, I, S::Education, Kind::Plain);
    }
    if short && p.degree.is_match(&l) {
        let v = edu.map(|e| e.degree.clone()).unwrap_or_default();
        return hit(v, I, S::Education, Kind::Plain);
    }
    if short && p.language.is_match(&l) {
        return hit(
            String::new(),
            I,
            S::Questions,
            Kind::Language(LangPart::Name),
        );
    }
    if short && p.spoken.is_match(&l) {
        return hit(
            String::new(),
            I,
            S::Questions,
            Kind::Language(LangPart::Spoken),
        );
    }
    if short && p.written.is_match(&l) {
        return hit(
            String::new(),
            I,
            S::Questions,
            Kind::Language(LangPart::Written),
        );
    }
    None
}

fn row(
    q: &FormQuestion,
    section: FillSection,
    value: String,
    source: RowSource,
    state: RowState,
    note: Option<&str>,
) -> FillRow {
    FillRow {
        id: q.id.clone(),
        section,
        label: q.label.clone(),
        value,
        source,
        state,
        required: q.required,
        note: note.map(str::to_string),
        library_id: None,
        ..FillRow::default()
    }
}

/// `Ready` with the value, or `NeedsYou`/`Blank` when the value is empty.
fn fact_row(
    q: &FormQuestion,
    section: FillSection,
    value: &str,
    source: RowSource,
    note: Option<&str>,
) -> FillRow {
    let v = value.trim();
    if v.is_empty() {
        unknown_row(q, section, note)
    } else {
        row(q, section, v.to_string(), source, RowState::Ready, note)
    }
}

fn unknown_row(q: &FormQuestion, section: FillSection, note: Option<&str>) -> FillRow {
    let state = if q.required {
        RowState::NeedsYou
    } else {
        RowState::Blank
    };
    row(q, section, String::new(), RowSource::None, state, note)
}

fn first_word(s: &str) -> String {
    plain(s).split(' ').next().unwrap_or_default().to_string()
}

/// The form's spelling of a recorded value, when the value is one of its options: an exact
/// match ignoring case and punctuation, a leading yes/no, or the only option containing the
/// value's words. Never picks an option the value does not name.
fn fit_option(value: &str, options: &[String]) -> Option<String> {
    let v = plain(value);
    if v.is_empty() {
        return None;
    }
    if let Some(o) = options.iter().find(|o| plain(o) == v) {
        return Some(o.clone());
    }
    let only = |pred: &dyn Fn(&String) -> bool| {
        let found: Vec<&String> = options.iter().filter(|o| pred(o)).collect();
        (found.len() == 1).then(|| found[0].clone())
    };
    let fw = first_word(value);
    if (fw == "yes" || fw == "no")
        && let Some(o) = only(&|o: &String| first_word(o) == fw)
    {
        return Some(o);
    }
    only(&|o: &String| format!(" {} ", plain(o)).contains(&format!(" {v} ")))
}

/// A company site's own name for an option, from an accepted `OptionName` portal note: on the
/// field labelled `field`, the standing answer `from` is the site's option `to` ("Company
/// website sits under Online"). Built by [`option_synonyms`], which keeps one company site's
/// notes only.
///
/// A synonym never invents a value: it is tried only when an answer fits none of the field's
/// options by itself, only on a field with the note's label, and it picks `to` only when `to`
/// is one of that field's options (one option, exactly, ignoring case and punctuation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionSynonym {
    pub field: String,
    pub from: String,
    pub to: String,
}

/// The phrasings a note may use, `<from><phrase><to>` (lower case, spaces included).
const SYNONYM_PHRASES: &[&str] = &[
    " sits under ",
    " is listed under ",
    " is listed as ",
    " is under ",
    " is called ",
    " is named ",
    " appears as ",
    " shows as ",
];

/// Longest `from` or `to` a note may name.
const SYNONYM_MAX_CHARS: usize = 80;

impl OptionSynonym {
    /// The pair a note's first clause states (`X sits under Y`, `X is called Y on this site`,
    /// and the other [`SYNONYM_PHRASES`]); `None` for any other wording or an empty field.
    pub fn from_note(field: &str, text: &str) -> Option<OptionSynonym> {
        if plain(field).is_empty() {
            return None;
        }
        let clause = first_clause(text);
        // ASCII lower-casing keeps byte offsets, so `at` indexes `clause` too.
        let lower = clause.to_ascii_lowercase();
        let (at, phrase) = SYNONYM_PHRASES
            .iter()
            .filter_map(|p| lower.find(p).map(|i| (i, *p)))
            .min_by_key(|(i, _)| *i)?;
        let from = synonym_side(&clause[..at]);
        let to = synonym_side(&clause[at + phrase.len()..]);
        let ok = |s: &str| !plain(s).is_empty() && s.chars().count() <= SYNONYM_MAX_CHARS;
        (ok(&from) && ok(&to) && plain(&from) != plain(&to)).then(|| OptionSynonym {
            field: field.trim().to_string(),
            from,
            to,
        })
    }
}

/// A note's first clause: up to a `;`, or a `.` that ends a sentence.
fn first_clause(text: &str) -> &str {
    let t = text.trim();
    let mut end = t.len();
    if let Some(i) = t.find(';') {
        end = end.min(i);
    }
    if let Some(i) = t.find(". ") {
        end = end.min(i);
    }
    t[..end].trim().trim_end_matches('.')
}

/// One side of a note's pair, without quotes, a leading `the`, a trailing `option` or `on this
/// site`.
fn synonym_side(s: &str) -> String {
    const QUOTES: &[char] = &[
        '"', '\'', '\u{201c}', '\u{201d}', '\u{2018}', '\u{2019}', '`',
    ];
    let mut s = s.trim().trim_matches(QUOTES).trim().to_string();
    for tail in [" on this site", " on this form", " here", " option"] {
        if s.len() > tail.len() && s.to_ascii_lowercase().ends_with(tail) {
            s.truncate(s.len() - tail.len());
        }
    }
    if s.len() > 4 && s.get(..4).is_some_and(|h| h.eq_ignore_ascii_case("the ")) {
        s = s[4..].to_string();
    }
    s.trim().trim_matches(QUOTES).trim().to_string()
}

/// The option synonyms for one company site: its accepted `OptionName` notes (same portal, the
/// same non-empty tenant) whose text states a pair. Portal-wide notes and other sites' notes
/// never count.
pub fn option_synonyms(notes: &[PortalNote], portal: Portal, tenant: &str) -> Vec<OptionSynonym> {
    let tenant = tenant.trim();
    if tenant.is_empty() {
        return Vec::new();
    }
    notes
        .iter()
        .filter(|n| {
            n.portal == portal
                && n.tenant.trim().eq_ignore_ascii_case(tenant)
                && n.kind == PortalNoteKind::OptionName
                && n.state == PortalNoteState::Accepted
        })
        .filter_map(|n| OptionSynonym::from_note(&n.field, &n.text))
        .collect()
}

/// The field's option a synonym names for `value`: a synonym for this field's label whose
/// `from` is the value, and whose `to` is exactly one of the options. `None` when no synonym
/// applies or two point at different options.
fn fit_synonym(value: &str, q: &FormQuestion, synonyms: &[OptionSynonym]) -> Option<String> {
    let v = plain(value);
    let label = plain(&q.label);
    if v.is_empty() || label.is_empty() || q.options.is_empty() {
        return None;
    }
    let mut found: Option<&String> = None;
    for s in synonyms {
        if plain(&s.field) != label || plain(&s.from) != v {
            continue;
        }
        let to = plain(&s.to);
        let mut hits = q.options.iter().filter(|o| plain(o) == to);
        let (Some(hit), None) = (hits.next(), hits.next()) else {
            continue;
        };
        match found {
            Some(f) if f != hit => return None,
            _ => found = Some(hit),
        }
    }
    found.cloned()
}

const SYNONYM_NOTE: &str = "Matched to this site's own option name (a site note you accepted).";

/// Put a ready value into a select's options, or stop it going out wrong. `synonyms`: the
/// company site's own option names, tried only when the value fits no option by itself.
fn fit_to_options(mut r: FillRow, q: &FormQuestion, synonyms: &[OptionSynonym]) -> FillRow {
    if r.state != RowState::Ready || q.options.is_empty() {
        return r;
    }
    let direct = fit_option(&r.value, &q.options);
    let via_note = direct
        .is_none()
        .then(|| fit_synonym(&r.value, q, synonyms))
        .flatten();
    if via_note.is_some() {
        r.note = Some(SYNONYM_NOTE.into());
    }
    match direct.or(via_note) {
        Some(o) => r.value = o,
        None => {
            r.value = String::new();
            r.source = RowSource::None;
            r.library_id = None;
            r.state = if q.required {
                RowState::NeedsYou
            } else {
                RowState::Blank
            };
            r.note = Some("Your recorded answer is not one of the form's options.".into());
        }
    }
    r
}

fn library_row(q: &FormQuestion, section: FillSection, a: &LibraryAnswer) -> FillRow {
    let note = match &a.scope {
        AnswerScope::Employer(e) => format!("Saved answer for {e}."),
        AnswerScope::Country(c) => format!("Saved answer for {c}."),
        AnswerScope::Global => "Saved answer.".to_string(),
    };
    FillRow {
        note: Some(note),
        library_id: Some(a.id.clone()),
        ..row(
            q,
            section,
            a.answer.trim().to_string(),
            RowSource::Library,
            RowState::Ready,
            None,
        )
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

struct Planner<'a> {
    ws: &'a WorkspaceView,
    version: Option<&'a ResumeVersion>,
    mode: AnswerMode,
    ctx: Ctx,
    /// The country the profile's eligibility answers were given for.
    profile_country: Option<&'static str>,
    /// The role's country from the posting's location.
    role_country: Option<&'static str>,
    /// Today, for start dates worked out from it (`build_fill_plan_on`).
    today: Option<Timestamp>,
    /// The company site's own option names (`build_fill_plan_with`).
    synonyms: &'a [OptionSynonym],
    /// What the rest of the form asks (a postal-address block splits the address).
    form: FormShape,
    /// Round 7: the direct answers' rules and settings (`build_fill_plan_direct`); `None`:
    /// the rows exactly as before round 7.
    direct: Option<&'a DirectAnswers<'a>>,
    /// The role's title (a question naming it is remembered for this employer).
    role: &'a str,
}

/// Round 7: what the direct answers read (`build_fill_plan_direct`): the rules in force (the
/// question kinds, the willingness topics, the similarity threshold) and the user's
/// `ANSWERED FOR YOU` settings.
#[derive(Debug, Clone, Copy)]
pub struct DirectAnswers<'a> {
    pub rules: &'a AnswerRules,
    pub settings: &'a AnswersForYou,
}

/// The rule ids of a value Automatic mode chose (besides `willingness.<topic>` and
/// `preference.<topic>`).
const RULE_SIMILAR: &str = "similar";
const RULE_DECLINE: &str = "selfId.decline";

/// `YYYY-MM-DD` in the shape the field's label asks for (`MM/DD/YYYY`, `DD/MM/YYYY`), else as
/// is.
fn format_date(iso: &str, label: &str) -> String {
    let l = label.to_lowercase();
    let parts: Vec<&str> = iso.split('-').collect();
    let [y, m, d] = parts.as_slice() else {
        return iso.to_string();
    };
    if l.contains("mm/dd/yyyy") || l.contains("mm/dd/yy") {
        format!("{m}/{d}/{y}")
    } else if l.contains("dd/mm/yyyy") || l.contains("dd/mm/yy") {
        format!("{d}/{m}/{y}")
    } else {
        iso.to_string()
    }
}

impl Planner<'_> {
    fn document(&self, q: &FormQuestion) -> FillRow {
        let p = &PATS;
        let l = q.label.to_lowercase();
        if p.cover_file.is_match(&l) {
            return if q.required {
                row(
                    q,
                    FillSection::Documents,
                    "Cover letter (assembled from your approved paragraphs)".into(),
                    RowSource::Draft,
                    RowState::Ready,
                    Some("The form asks for one, so it is assembled from the bank; no AI."),
                )
            } else {
                row(
                    q,
                    FillSection::Documents,
                    String::new(),
                    RowSource::None,
                    RowState::Blank,
                    Some("Sent only when the form requires one or you opt in."),
                )
            };
        }
        if p.resume_file.is_match(&l) || q.id == "resume" {
            return match self.version {
                Some(v) => {
                    let name = v
                        .pdf_path
                        .as_deref()
                        .map(file_name)
                        .filter(|n| !n.is_empty())
                        .map_or_else(|| format!("{}.pdf", v.id), str::to_string);
                    if v.is_approved() && !v.stale {
                        row(
                            q,
                            FillSection::Documents,
                            name,
                            RowSource::Draft,
                            RowState::Ready,
                            None,
                        )
                    } else {
                        row(
                            q,
                            FillSection::Documents,
                            name,
                            RowSource::Draft,
                            RowState::Review,
                            Some("This version is not approved, or is stale. Approve it first."),
                        )
                    }
                }
                None => unknown_row(q, FillSection::Documents, Some("No résumé version yet.")),
            };
        }
        unknown_row(
            q,
            FillSection::Documents,
            Some("No file on record for this one."),
        )
    }

    fn country_bound(&self, q: &FormQuestion, r: &Resolved) -> FillRow {
        let country = text_country(&q.label).or(self.role_country);
        // 1. A saved answer scoped to that country, worded like this question.
        if let Some(c) = country {
            let ctx = Ctx {
                employer: None,
                country: Some(c.to_string()),
            };
            let only_country = |s: &AnswerScope| matches!(s, AnswerScope::Country(_));
            if let Some(a) = best_match(&self.ws.library, &q.label, &ctx, only_country) {
                return library_row(q, r.section, a);
            }
        }
        // 2. The profile, when the role is in the country the profile speaks for.
        match (country, self.profile_country) {
            (Some(c), Some(home)) if c == home => fact_row(q, r.section, &r.value, r.source, None),
            (Some(c), Some(home)) => {
                let note = format!(
                    "This role is in {c}. Your recorded answer is for {home}, so this one needs you."
                );
                unknown_row(q, r.section, Some(&note))
            }
            (None, _) => unknown_row(
                q,
                r.section,
                Some(
                    "The role's country is not known; a work-authorization answer applies only to the country it was given for.",
                ),
            ),
            (Some(_), None) => unknown_row(
                q,
                r.section,
                Some("Your recorded answer does not say which country it is for."),
            ),
        }
    }

    /// An ordinary fact: a saved answer for this employer beats a general profile fact; a
    /// profile fact beats a general saved answer.
    fn plain(&self, q: &FormQuestion, r: &Resolved) -> FillRow {
        let employer_only = |s: &AnswerScope| matches!(s, AnswerScope::Employer(_));
        if r.source == RowSource::Profile
            && let Some(a) = best_match(&self.ws.library, &q.label, &self.ctx, employer_only)
        {
            return library_row(q, r.section, a);
        }
        if r.value.trim().is_empty() {
            self.library_or(q, r.section, None)
        } else {
            fact_row(q, r.section, &r.value, r.source, None)
        }
    }

    /// A saved answer worded like this question, else the user.
    fn library_or(&self, q: &FormQuestion, section: FillSection, note: Option<&str>) -> FillRow {
        match best_match(&self.ws.library, &q.label, &self.ctx, |_| true) {
            Some(a) => library_row(q, section, a),
            None => unknown_row(q, section, note),
        }
    }

    /// The country a country-bound question is about: the one it names, else the role's.
    fn question_country(&self, q: &FormQuestion) -> Option<&'static str> {
        text_country(&q.label).or(self.role_country)
    }

    /// The recorded yes or no for `country`. A `NotApplicable` answer is neither: it never
    /// becomes a Yes or a No (see [`Self::answer_in`]).
    fn holds_in(facts: &[CountryFact], country: &str) -> Option<bool> {
        Self::answer_in(facts, country).and_then(PermitAnswer::holds)
    }

    /// The recorded answer for `country`, whatever it is.
    fn answer_in(facts: &[CountryFact], country: &str) -> Option<PermitAnswer> {
        facts
            .iter()
            .find(|f| country_key(&f.country) == country_key(country))
            .map(|f| f.answer)
    }

    /// A permit or citizenship yes/no for the question's country: a saved answer scoped to that
    /// country, else the profile's fact for it. A permit the user does not hold where they are
    /// a citizen is `Not applicable` when the form offers that.
    fn country_fact(
        &self,
        q: &FormQuestion,
        r: &Resolved,
        facts: &[CountryFact],
        permit: bool,
    ) -> FillRow {
        let Some(c) = self.question_country(q) else {
            return unknown_row(
                q,
                r.section,
                Some(
                    "The role's country is not known; this answer applies only to its own country.",
                ),
            );
        };
        let ctx = Ctx {
            employer: None,
            country: Some(c.to_string()),
        };
        let only_country = |s: &AnswerScope| matches!(s, AnswerScope::Country(_));
        if let Some(a) = best_match(&self.ws.library, &q.label, &ctx, only_country) {
            return library_row(q, r.section, a);
        }
        match Self::holds_in(facts, c) {
            Some(true) => fact_row(q, r.section, "Yes", RowSource::Profile, None),
            Some(false) => {
                let citizen = Self::holds_in(&self.ws.profile.citizenship, c) == Some(true);
                // `Not applicable`, or `N/A` (which reads as `n` once the filler `a` goes).
                let na = q.options.iter().find(|o| {
                    let k = plain(o);
                    k.starts_with("not applicable") || (k == "n" && o.contains('/'))
                });
                match (permit && citizen, na) {
                    (true, Some(o)) => fact_row(q, r.section, o, RowSource::Profile, None),
                    _ => fact_row(q, r.section, "No", RowSource::Profile, None),
                }
            }
            // Round 4: a standing `Not applicable` picks the form's own `Not applicable` / `N/A`
            // option, matched exactly after normalising (never by similarity); a field that
            // offers none is asked.
            None if Self::answer_in(facts, c) == Some(PermitAnswer::NotApplicable) => {
                match q.options.iter().find(|o| is_not_applicable_option(o)) {
                    Some(o) => fact_row(
                        q,
                        r.section,
                        o,
                        RowSource::Profile,
                        Some("Your standing answer: Not applicable."),
                    ),
                    None => {
                        let note = format!(
                            "Your standing answer for {c} is Not applicable; this field does not offer it."
                        );
                        unknown_row(q, r.section, Some(&note))
                    }
                }
            }
            None => {
                let note = format!("No recorded answer for {c}.");
                unknown_row(q, r.section, Some(&note))
            }
        }
    }

    /// Citizenship: a yes/no for the question's country, or (a list of countries) the one
    /// country the user holds citizenship of.
    fn citizenship(&self, q: &FormQuestion, r: &Resolved) -> FillRow {
        let facts = &self.ws.profile.citizenship;
        let yes_no = q.options.is_empty()
            || fit_option("Yes", &q.options).is_some()
            || fit_option("No", &q.options).is_some();
        let l = plain(&q.label);
        let asks = ["are", "do", "is", "have", "will"]
            .iter()
            .any(|w| l.starts_with(&format!("{w} ")));
        if yes_no || asks {
            return self.country_fact(q, r, facts, false);
        }
        let held: Vec<&str> = facts
            .iter()
            .filter(|f| f.answer == PermitAnswer::Yes)
            .map(|f| canonical_country(&f.country).unwrap_or(f.country.as_str()))
            .collect();
        match held.as_slice() {
            [one] => fact_row(q, r.section, one, RowSource::Profile, None),
            _ => unknown_row(
                q,
                r.section,
                Some("Which citizenship to give is yours to say."),
            ),
        }
    }

    fn rating(&self, q: &FormQuestion, r: &Resolved) -> FillRow {
        let Some(rule) = &self.ws.profile.rating_rule else {
            return self.library_or(q, r.section, Some("No self-rating rule is set."));
        };
        if q.options.is_empty() {
            return unknown_row(
                q,
                r.section,
                Some("A free-text self-rating is yours to write."),
            );
        }
        match rate_on_scale(rule, &q.label, &q.options, "") {
            Some(o) => row(
                q,
                r.section,
                o,
                RowSource::Profile,
                RowState::Ready,
                rule.keep_prefilled.then_some(KEEP_IF_PREFILLED),
            ),
            None => unknown_row(
                q,
                r.section,
                Some("This scale does not map onto your rating rule, so it needs you."),
            ),
        }
    }

    fn ordered(&self, q: &FormQuestion, r: &Resolved, order: &[String]) -> FillRow {
        let order: Vec<String> = order
            .iter()
            .filter(|o| !o.trim().is_empty())
            .cloned()
            .collect();
        if order.is_empty() {
            return self.plain(q, r);
        }
        if q.options.is_empty() {
            return fact_row(q, r.section, &order[0], r.source, None);
        }
        // Each choice in the user's order: offered as is, else under this site's own name for
        // it (an accepted site note), before the next choice.
        for entry in &order {
            if let Some(o) = first_offered(std::slice::from_ref(entry), &q.options) {
                return fact_row(q, r.section, &o, r.source, None);
            }
            if let Some(o) = fit_synonym(entry, q, self.synonyms) {
                return fact_row(q, r.section, &o, r.source, Some(SYNONYM_NOTE));
            }
        }
        unknown_row(q, r.section, Some("None of your choices is offered here."))
    }

    fn salary(&self, q: &FormQuestion, r: &Resolved) -> FillRow {
        let Some(rule) = &self.ws.profile.salary_rule else {
            return self.plain(q, r); // the legacy figure, FROM BEFORE
        };
        match salary_for(rule, &q.label) {
            Some(n) => fact_row(q, r.section, &n, RowSource::Profile, None),
            None => unknown_row(
                q,
                r.section,
                Some("Your pay rule has no figure for this field."),
            ),
        }
    }

    fn currency(&self, q: &FormQuestion, r: &Resolved) -> FillRow {
        let code = self
            .ws
            .profile
            .salary_rule
            .as_ref()
            .map(|s| s.currency.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty());
        let Some(code) = code else {
            return self.library_or(q, r.section, None);
        };
        if q.options.is_empty() {
            return fact_row(q, r.section, &code, RowSource::Profile, None);
        }
        match currency_option(&code, &q.options) {
            Some(o) => fact_row(q, r.section, &o, RowSource::Profile, None),
            None => {
                let note =
                    format!("No single option is {code}: look-alike currencies are never picked.");
                unknown_row(q, r.section, Some(&note))
            }
        }
    }

    fn start(&self, q: &FormQuestion, r: &Resolved) -> FillRow {
        let Some(rule) = &self.ws.profile.start_rule else {
            return self.plain(q, r); // the legacy phrase, FROM BEFORE
        };
        let l = plain(&q.label);
        let date_field = l.split(' ').any(|w| w == "date") && !l.contains("notice");
        if !date_field {
            let phrase = rule.resolve(self.today.unwrap_or_default(), None).phrase;
            return fact_row(q, r.section, &phrase, RowSource::Profile, None);
        }
        let today = match (self.today, rule) {
            (Some(t), _) => t,
            (None, crate::types::StartRule::Date(_)) => Timestamp::UNIX_EPOCH,
            (None, _) => {
                return unknown_row(
                    q,
                    r.section,
                    Some("The date is worked out from today's: plan again with today."),
                );
            }
        };
        let date = rule.resolve(today, None).date;
        if date.is_empty() {
            return unknown_row(q, r.section, Some("Your start date could not be read."));
        }
        fact_row(
            q,
            r.section,
            &format_date(&date, &q.label),
            RowSource::Profile,
            None,
        )
    }

    fn device(&self, q: &FormQuestion, r: &Resolved) -> FillRow {
        let Some(d) = self.ws.identity.phone_device else {
            return self.library_or(q, r.section, None);
        };
        if q.options.is_empty() {
            let word = match d {
                PhoneDevice::Mobile => "Mobile",
                PhoneDevice::Home => "Home",
                PhoneDevice::Work => "Work",
            };
            return fact_row(q, r.section, word, RowSource::Identity, None);
        }
        match phone_device_option(d, &q.options) {
            Some(o) => fact_row(q, r.section, &o, RowSource::Identity, None),
            None => unknown_row(
                q,
                r.section,
                Some(
                    "The phone type is not named the same on every site, and no option here matched.",
                ),
            ),
        }
    }

    fn language(&self, q: &FormQuestion, r: &Resolved, part: LangPart) -> FillRow {
        let langs = &self.ws.identity.languages;
        let [one] = langs.as_slice() else {
            return unknown_row(
                q,
                r.section,
                Some("Languages are filled row by row on the step itself."),
            );
        };
        let level = match part {
            LangPart::Name => {
                return fact_row(q, r.section, &one.language, RowSource::Identity, None);
            }
            LangPart::Spoken => one.spoken,
            LangPart::Written => one.written,
        };
        if q.options.is_empty() {
            let word = match level {
                LanguageLevel::None => "None",
                LanguageLevel::Basic => "Basic",
                LanguageLevel::Conversational => "Conversational",
                LanguageLevel::Fluent => "Fluent",
                LanguageLevel::Native => "Native",
            };
            return fact_row(q, r.section, word, RowSource::Identity, None);
        }
        match language_level_option(level, &q.options) {
            Some(o) => fact_row(q, r.section, &o, RowSource::Identity, None),
            None => unknown_row(q, r.section, Some("No option here names your level.")),
        }
    }

    fn worked(&self, q: &FormQuestion, r: &Resolved) -> FillRow {
        let employer = self.ctx.employer.as_deref().unwrap_or_default();
        match worked_before(&self.ws.profile.worked_before, employer) {
            Some(true) => fact_row(q, r.section, "Yes", RowSource::Profile, None),
            Some(false) => fact_row(q, r.section, "No", RowSource::Profile, None),
            None => {
                let employer_only = |s: &AnswerScope| matches!(s, AnswerScope::Employer(_));
                match best_match(&self.ws.library, &q.label, &self.ctx, employer_only) {
                    Some(a) => library_row(q, r.section, a),
                    None => unknown_row(q, r.section, None),
                }
            }
        }
    }

    /// One question's row: what the app knows (the rules below), then, with the direct answers
    /// on, a row they did not answer goes through [`Self::direct`].
    fn question(&self, q: &FormQuestion) -> FillRow {
        let row = self.question_rules(q);
        self.direct(q, row)
    }

    /// With the direct answers on, a field that names a consent word but is a question: a choice
    /// of two or more options, or a text box, whose wording is a willingness topic ("Are you
    /// willing to undergo a background check?" with `Yes` / `No`) or a fact ("Are you able to
    /// pass a background check?"). It is planned as a question (asked, or a willingness topic's
    /// answer), never ticked as a consent. A checkbox stays a consent.
    fn question_not_consent(&self, q: &FormQuestion) -> bool {
        let Some(d) = self.direct else {
            return false;
        };
        let shape = match q.kind {
            FormQuestionType::Select => crate::direct::real_options(&q.options).len() >= 2,
            FormQuestionType::Text => true,
            _ => false,
        };
        if !shape {
            return false;
        }
        let c = crate::direct::classify(&q.label, &q.options, q.kind, d.rules);
        c.known_willingness() || c.kind == QuestionKind::Fact
    }

    fn question_rules(&self, q: &FormQuestion) -> FillRow {
        let p = &PATS;
        if q.kind == FormQuestionType::File {
            return self.document(q);
        }
        let l = q.label.to_lowercase();
        let is_box = matches!(
            q.kind,
            FormQuestionType::Boolean | FormQuestionType::Multiselect | FormQuestionType::Select
        );
        let choice = self.question_not_consent(q);
        let opt_in = p.opt_in.is_match(&l) && !choice;
        let consent = p.consent.is_match(&l) && !choice;
        if (opt_in && !q.required) || (consent && !q.required && is_box) {
            return row(
                q,
                FillSection::Consents,
                LEFT_UNTICKED.into(),
                RowSource::None,
                RowState::Ready,
                Some("Optional: not needed to apply, so it stays unticked in every mode."),
            );
        }
        if (opt_in || consent) && q.required && self.mode == AnswerMode::Automatic {
            return row(
                q,
                FillSection::Consents,
                CONSENT_TICKED.into(),
                RowSource::None,
                RowState::Ready,
                Some("Required to apply. Automatic mode ticks it and lists it in the report."),
            );
        }
        if opt_in || consent {
            return row(
                q,
                FillSection::Consents,
                String::new(),
                RowSource::None,
                RowState::Consent,
                Some("A consent only you can give. Read it on the form."),
            );
        }
        // Today's date (a self-identification form's `Today's Date`): known, never the user's.
        if let Some(today) = self.today
            && PATS.today.is_match(&q.label.to_lowercase())
        {
            return fact_row(
                q,
                FillSection::Questions,
                &format_date(&today.date_string(), &q.label),
                RowSource::Profile,
                Some("Today's date."),
            );
        }
        if let Some(r) = resolve(self.ws, &q.label, self.form) {
            let pr = &self.ws.profile;
            let out = match &r.kind {
                Kind::CountryBound => self.country_bound(q, &r),
                Kind::Permit { work } => {
                    let facts = if *work {
                        &pr.work_permit
                    } else {
                        &pr.residence_permit
                    };
                    self.country_fact(q, &r, facts, true)
                }
                Kind::Citizenship => self.citizenship(q, &r),
                Kind::Rating => self.rating(q, &r),
                Kind::Ordered(order) => self.ordered(q, &r, order),
                Kind::Salary => self.salary(q, &r),
                Kind::Currency => self.currency(q, &r),
                Kind::Start => self.start(q, &r),
                Kind::Device => self.device(q, &r),
                Kind::Language(part) => self.language(q, &r, *part),
                Kind::Legal => fact_row(
                    q,
                    r.section,
                    &r.value,
                    RowSource::Profile,
                    Some("Your standing answer for this topic."),
                ),
                Kind::WorkedBefore => self.worked(q, &r),
                Kind::BirthDate if !q.required => row(
                    q,
                    r.section,
                    String::new(),
                    RowSource::None,
                    RowState::Blank,
                    Some("Only given when the form requires it."),
                ),
                Kind::SelfId => self.self_id(q, r.section, &r.value),
                Kind::Plain | Kind::BirthDate => self.plain(q, &r),
            };
            return fit_to_options(out, q, self.synonyms);
        }
        // Anything else is narrative or company-specific: the library, or the user.
        if let Some(a) = best_match(&self.ws.library, &q.label, &self.ctx, |_| true) {
            return fit_to_options(library_row(q, FillSection::Questions, a), q, self.synonyms);
        }
        let note = if q.kind == FormQuestionType::Longtext {
            "Needs your words. Once written and approved it is saved for next time."
        } else {
            "No recorded answer for this one."
        };
        unknown_row(q, FillSection::Questions, Some(note))
    }
}

// ---------------------------------------------------------------------------------------------
// Round 7: the direct answers (`nostavio-direct-answers.md` §1, steps 2 to 4).

impl Planner<'_> {
    /// A row the recorded facts did not answer (no value, no source): a close saved answer, then
    /// Automatic mode's rules by question kind, else the row as it is with a suggestion and the
    /// scope the user's answer is remembered at. Never a fact: a `fact` question keeps its row
    /// (a close saved answer is only offered as the suggestion).
    fn direct(&self, q: &FormQuestion, mut row: FillRow) -> FillRow {
        let Some(d) = self.direct else {
            return row;
        };
        if !matches!(row.state, RowState::NeedsYou | RowState::Blank)
            || row.source != RowSource::None
            || matches!(q.kind, FormQuestionType::File | FormQuestionType::Longtext)
            || matches!(row.section, FillSection::Documents | FillSection::Consents)
        {
            return row;
        }
        let c = crate::direct::classify(&q.label, &q.options, q.kind, d.rules);
        row.kind = Some(c.kind);
        if matches!(c.kind, QuestionKind::Written | QuestionKind::Consent) {
            return row;
        }
        if c.kind == QuestionKind::SelfId {
            let saved = self.self_id_value(&c.topic).unwrap_or_default();
            let known = fit_to_options(self.self_id(q, row.section, saved), q, self.synonyms);
            if known.state == RowState::Ready {
                return FillRow {
                    kind: Some(c.kind),
                    ..known
                };
            }
        }
        let auto = self.mode == AnswerMode::Automatic;
        let close = self.close_saved(q, &c, d);
        let has_options = crate::direct::real_options(&q.options).len() >= 2;
        let topic = if c.known_willingness() {
            d.rules.topic(&c.topic)
        } else {
            None
        };
        let say_yes = d.settings.willingness == WillingnessAnswers::SayYes
            && topic.is_some_and(|t| d.settings.topic_on(&t.id))
            && !self.place_guard(q, &c);
        if auto {
            // 2. A close saved answer, used unasked only for a willingness question.
            if say_yes
                && has_options
                && let Some((a, v)) = &close
            {
                let note = format!(
                    "Your saved answer to a nearly identical question: \"{}\".",
                    a.question.trim()
                );
                return answered(row, v, RULE_SIMILAR, &note, Some(a.id.clone()));
            }
            // 3. Automatic mode's own rules.
            match c.kind {
                QuestionKind::Willingness if say_yes => {
                    if let Some(t) = topic
                        && let Some(v) = crate::direct::favourable(t, c.negative, &q.options)
                    {
                        let id = format!("willingness.{}", t.id);
                        let note = if c.negative {
                            format!(
                                "Willingness ({}): no restriction, the favourable answer.",
                                t.name
                            )
                        } else {
                            format!("Willingness ({}): the favourable answer.", t.name)
                        };
                        return answered(row, &v, &id, &note, None);
                    }
                }
                QuestionKind::SelfId
                    if q.required
                        && d.settings.self_identify == SelfIdAnswers::Decline
                        && self.self_id_open(q, &c.topic) =>
                {
                    if let Some(o) = crate::direct::decline_option(&q.options) {
                        return answered(
                            row,
                            &o,
                            RULE_DECLINE,
                            "Self-identification: the form's own decline option.",
                            None,
                        );
                    }
                }
                QuestionKind::Preference => {
                    if let Some(v) = self.preference(q, &c) {
                        let id = format!("preference.{}", c.topic);
                        return answered(row, &v, &id, preference_words(&c.topic), None);
                    }
                }
                _ => {}
            }
        }
        // 4. Ask: the suggestion, and where the answer is remembered.
        row.suggestion = close.map(|(_, v)| v).or_else(|| {
            (c.kind == QuestionKind::Preference)
                .then(|| self.preference(q, &c))
                .flatten()
        });
        row.remember = Some(crate::direct::remember_scope(
            &q.label,
            &c,
            self.ctx.employer.as_deref().unwrap_or_default(),
            self.role,
            self.role_country,
        ));
        row
    }

    /// A saved answer to a nearly identical question (`AnswerRules::same_question`) whose scope
    /// applies here and whose value is one of the field's options (by its text); the narrowest
    /// scope first, then the most alike. A country-bound fact takes only an answer saved for
    /// the role's country.
    fn close_saved(
        &self,
        q: &FormQuestion,
        c: &Classified,
        d: &DirectAnswers<'_>,
    ) -> Option<(&LibraryAnswer, String)> {
        let real: Vec<String> = crate::direct::real_options(&q.options)
            .into_iter()
            .cloned()
            .collect();
        self.ws
            .library
            .iter()
            .filter(|a| a.confirmed && !a.answer.trim().is_empty())
            .filter(|a| !c.country_bound() || matches!(a.scope, AnswerScope::Country(_)))
            .filter_map(|a| scope_rank(&a.scope, &self.ctx).map(|r| (r, a)))
            .filter(|(_, a)| d.rules.same_question(&a.question, &q.label))
            .filter_map(|(r, a)| {
                let v = if real.is_empty() {
                    if !q.options.is_empty() {
                        return None;
                    }
                    a.answer.trim().to_string()
                } else {
                    fit_option(&a.answer, &real)?
                };
                Some((r, crate::direct::similarity(&a.question, &q.label), a, v))
            })
            .min_by_key(|(r, sim, _, _)| (*r, std::cmp::Reverse(*sim)))
            .map(|(_, _, a, v)| (a, v))
    }

    /// The user's own preference for a question the rules' wordings did not know (`When could
    /// you start?`): the start rule (a text field takes its phrase, a date field its date), the
    /// relocation and work-mode answers on a field with options only. Always one of the options
    /// when the field has any.
    fn preference(&self, q: &FormQuestion, c: &Classified) -> Option<String> {
        let pr = &self.ws.profile;
        let row = match c.topic.as_str() {
            "start" => {
                if pr.start_rule.is_none() && pr.start_date.trim().is_empty() {
                    return None;
                }
                let r = Resolved {
                    value: pr.start_date.clone(),
                    source: RowSource::Profile,
                    section: FillSection::Logistics,
                    kind: Kind::Start,
                };
                self.start(q, &r)
            }
            "relocate" if !q.options.is_empty() => fact_row(
                q,
                FillSection::Logistics,
                &pr.relocate,
                RowSource::Profile,
                None,
            ),
            "workMode" if !q.options.is_empty() => fact_row(
                q,
                FillSection::Logistics,
                &pr.work_mode,
                RowSource::Profile,
                None,
            ),
            _ => return None,
        };
        let row = fit_to_options(row, q, self.synonyms);
        (row.state == RowState::Ready
            && row.source == RowSource::Profile
            && !row.value.trim().is_empty())
        .then_some(row.value)
    }

    /// A willingness question Automatic mode leaves to the user although its topic is known:
    /// it names a country (where, not whether), or it asks about office days while the user
    /// works remotely only.
    fn place_guard(&self, q: &FormQuestion, c: &Classified) -> bool {
        if text_country(&q.label).is_some() {
            return true;
        }
        c.topic == "office" && plain(&self.ws.profile.work_mode) == "remote"
    }

    /// Round 7 correction: voluntary self-identification from what the user saved (the profile,
    /// else a saved answer worded like this question). A saved "prefer not to say" (and its
    /// variants) is the form's own decline option, exactly one, by its text; a specific answer
    /// is matched later by exact option text or the site's synonyms (`fit_to_options`), never by
    /// position; nothing saved, or a decline the field cannot take: the user.
    fn self_id(&self, q: &FormQuestion, section: FillSection, profile: &str) -> FillRow {
        let (value, source, library_id) = if !profile.trim().is_empty() {
            (profile.trim().to_string(), RowSource::Profile, None)
        } else if let Some(a) = best_match(&self.ws.library, &q.label, &self.ctx, |_| true) {
            (
                a.answer.trim().to_string(),
                RowSource::Library,
                Some(a.id.clone()),
            )
        } else {
            return unknown_row(q, section, Some("Voluntary: nothing is chosen for you."));
        };
        if crate::direct::is_decline(&value) && !q.options.is_empty() {
            return match crate::direct::decline_option(&q.options) {
                Some(o) => FillRow {
                    library_id,
                    ..row(
                        q,
                        section,
                        o,
                        source,
                        RowState::Ready,
                        Some("Your saved answer declines: the form's own decline option."),
                    )
                },
                None => unknown_row(
                    q,
                    section,
                    Some("Your saved answer declines, and this field offers no decline option."),
                ),
            };
        }
        FillRow {
            library_id,
            ..row(q, section, value, source, RowState::Ready, None)
        }
    }

    /// The profile's value for a self-identification category.
    fn self_id_value(&self, topic: &str) -> Option<&str> {
        let pr = &self.ws.profile;
        match topic {
            "gender" => Some(pr.gender.as_str()),
            "race" => Some(pr.race.as_str()),
            "veteran" => Some(pr.veteran.as_str()),
            "disability" => Some(pr.disability.as_str()),
            _ => None,
        }
    }

    /// Nothing saved for this category (no profile value, no saved answer worded like it):
    /// Automatic mode may take the form's decline option. Never over an answer the user gave,
    /// whatever it says (a saved decline was already placed by [`Self::self_id`]).
    fn self_id_open(&self, q: &FormQuestion, topic: &str) -> bool {
        self.self_id_value(topic)
            .is_none_or(|v| v.trim().is_empty())
            && best_match(&self.ws.library, &q.label, &self.ctx, |_| true).is_none()
    }
}

/// A row answered by Automatic mode's own rules.
fn answered(
    mut row: FillRow,
    value: &str,
    rule: &str,
    note: &str,
    library_id: Option<String>,
) -> FillRow {
    row.value = value.to_string();
    row.source = RowSource::AnsweredForYou;
    row.state = RowState::Ready;
    row.rule = Some(rule.to_string());
    row.rule_note = Some(note.to_string());
    row.note = Some(note.to_string());
    row.library_id = library_id;
    row.suggestion = None;
    row
}

fn preference_words(topic: &str) -> &'static str {
    match topic {
        "start" => "Your start date rule.",
        "relocate" => "Your relocation preference.",
        "workMode" => "Your work-mode preference.",
        _ => "Your preference.",
    }
}

fn std_q(id: &str, label: &str, required: bool, kind: FormQuestionType) -> FormQuestion {
    FormQuestion {
        id: id.into(),
        label: label.into(),
        required,
        kind,
        options: Vec::new(),
    }
}

/// The dozen fields every portal asks, when the portal does not publish its form.
pub(crate) fn standard_questions() -> Vec<FormQuestion> {
    use FormQuestionType::{File, Select, Text};
    vec![
        std_q("resume", "Resume / CV", true, File),
        std_q("cover", "Cover letter", false, File),
        std_q("name", "Full name", true, Text),
        std_q("email", "Email", true, Text),
        std_q("phone", "Phone", true, Text),
        std_q("location", "Current location", false, Text),
        std_q("linkedin", "LinkedIn profile", false, Text),
        std_q("github", "GitHub", false, Text),
        std_q("website", "Website or portfolio", false, Text),
        std_q("school", "School", false, Text),
        std_q("degree", "Degree", false, Text),
        std_q(
            "auth",
            "Are you legally authorized to work in the country of this role?",
            true,
            Text,
        ),
        std_q(
            "sponsor",
            "Will you now or in the future require sponsorship?",
            true,
            Text,
        ),
        std_q("start", "Earliest start date", false, Text),
        std_q("salary", "Salary expectation", false, Text),
        std_q("relocate", "Willing to relocate?", false, Text),
        std_q("hear", "How did you hear about us?", false, Text),
        std_q("gender", "Gender (voluntary)", false, Select),
        std_q("race", "Race / ethnicity (voluntary)", false, Select),
        std_q("veteran", "Veteran status (voluntary)", false, Select),
        std_q("disability", "Disability status (voluntary)", false, Select),
    ]
}

/// Map the target's form (or the standard fields) to answers the workspace actually holds.
/// `version`: the résumé that will be attached (its file name fills the résumé row).
/// `mode`: `Settings::answers`; only required consents depend on it.
///
/// With `target.form_questions` the rows are exactly the form's fields (`from_real_form`).
/// Otherwise the standard fields, one row per essay prompt, the real employment history and a
/// reminder about consents on the form.
pub fn build_fill_plan(
    ws: &WorkspaceView,
    target: &Target,
    version: Option<&ResumeVersion>,
    mode: AnswerMode,
) -> FillPlan {
    build_fill_plan_on(ws, target, version, mode, None)
}

/// [`build_fill_plan`] on a given day: a start rule that counts from today (`WeeksAfterOffer`,
/// `Immediately`) gives a date field its concrete date. Without `today` such a field needs the
/// user (a text field still gets the rule's phrase).
pub fn build_fill_plan_on(
    ws: &WorkspaceView,
    target: &Target,
    version: Option<&ResumeVersion>,
    mode: AnswerMode,
    today: Option<Timestamp>,
) -> FillPlan {
    build_fill_plan_with(ws, target, version, mode, today, &[])
}

/// [`build_fill_plan_on`] with one company site's own option names ([`option_synonyms`] over
/// its accepted notes): an answer that fits none of a field's options by itself is matched to
/// the option a synonym names for that field, when that option is on the form. Used by the
/// host's wizard driver only.
pub fn build_fill_plan_with(
    ws: &WorkspaceView,
    target: &Target,
    version: Option<&ResumeVersion>,
    mode: AnswerMode,
    today: Option<Timestamp>,
    synonyms: &[OptionSynonym],
) -> FillPlan {
    build_fill_plan_direct(ws, target, version, mode, today, synonyms, None)
}

/// Round 7: [`build_fill_plan_with`] with the direct answers (`nostavio-direct-answers.md` §1):
/// a row the recorded facts did not answer goes through a close saved answer, then (in
/// `Automatic`) the rules by question kind (a willingness topic's favourable option, the form's
/// own decline option on self-identification, the user's preference for a wording the rules did
/// not know); a row still unanswered carries the suggestion and the remember scope for the
/// question the user is asked. A fact about the person is never answered here. `None`: exactly
/// [`build_fill_plan_with`].
pub fn build_fill_plan_direct(
    ws: &WorkspaceView,
    target: &Target,
    version: Option<&ResumeVersion>,
    mode: AnswerMode,
    today: Option<Timestamp>,
    synonyms: &[OptionSynonym],
    direct: Option<&DirectAnswers<'_>>,
) -> FillPlan {
    let role_country = location_country(&target.location);
    let profile_country =
        text_country(&ws.profile.work_authorization).or(location_country(&ws.identity.location));
    let employer = Some(target.company.trim().to_string()).filter(|c| !c.is_empty());
    let planner = Planner {
        ws,
        version,
        mode,
        ctx: Ctx {
            employer,
            country: role_country.map(str::to_string),
        },
        profile_country,
        role_country,
        today,
        synonyms,
        form: FormShape::of(&target.form_questions),
        direct,
        role: target.role.as_str(),
    };
    let real = !target.form_questions.is_empty();
    let questions: Vec<FormQuestion> = if real {
        target.form_questions.clone()
    } else {
        let mut qs = standard_questions();
        qs.extend(
            target
                .questions
                .iter()
                .filter(|q| !q.trim().is_empty())
                .enumerate()
                .map(|(i, q)| std_q(&format!("essay-{i}"), q, true, FormQuestionType::Longtext)),
        );
        qs
    };
    let mut rows: Vec<FillRow> = questions.iter().map(|q| planner.question(q)).collect();

    if !real {
        // Work history is always the profile's real jobs, never what a parser invents.
        let jobs = &ws.identity.experiences;
        rows.push(FillRow {
            id: "work-history".into(),
            section: FillSection::WorkHistory,
            label: "Employment history".into(),
            value: jobs
                .iter()
                .map(|e| format!("{}, {} ({})", e.title, e.company, e.dates))
                .collect::<Vec<_>>()
                .join("\n"),
            source: if jobs.is_empty() {
                RowSource::None
            } else {
                RowSource::Identity
            },
            state: if jobs.is_empty() {
                RowState::Blank
            } else {
                RowState::Ready
            },
            required: false,
            note: Some(
                "Only these are real employers. Delete any row a résumé parser adds beyond them."
                    .into(),
            ),
            library_id: None,
            ..FillRow::default()
        });
        if !rows.iter().any(|r| r.section == FillSection::Consents) {
            rows.push(FillRow {
                id: "consents".into(),
                section: FillSection::Consents,
                label: "Any required consent or terms checkbox on the form".into(),
                value: String::new(),
                source: RowSource::None,
                state: RowState::Consent,
                required: false,
                note: Some(
                    match mode {
                        AnswerMode::SemiManual => "Nothing is agreed to on your behalf.",
                        AnswerMode::Automatic => {
                            "Automatic mode ticks a required consent and lists it in the report."
                        }
                    }
                    .into(),
                ),
                library_id: None,
                ..FillRow::default()
            });
        }
    }

    rows.sort_by_key(|r| r.section); // stable: form order within a section
    let needs_you: Vec<FillRow> = rows
        .iter()
        .filter(|r| r.state == RowState::NeedsYou)
        .cloned()
        .collect();
    let flagged = rows
        .iter()
        .filter(|r| matches!(r.state, RowState::Blank | RowState::Review))
        .cloned()
        .collect();
    let ready = rows.iter().filter(|r| r.state == RowState::Ready).count();
    FillPlan {
        ready: u32::try_from(ready).unwrap_or(u32::MAX),
        can_proceed: needs_you.is_empty(),
        needs_you,
        flagged,
        rows,
        from_real_form: real,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_compiles() {
        let p = &*PATS;
        let all = [
            &p.first_name,
            &p.last_name,
            &p.preferred_name,
            &p.full_name,
            &p.email,
            &p.phone,
            &p.linkedin,
            &p.github,
            &p.website,
            &p.sponsor,
            &p.future,
            &p.now,
            &p.work_auth,
            &p.clearance,
            &p.over18,
            &p.dob,
            &p.gender,
            &p.race,
            &p.veteran,
            &p.disability,
            &p.relocate,
            &p.work_mode,
            &p.start_date,
            &p.start_not,
            &p.salary,
            &p.hear_about,
            &p.references,
            &p.location,
            &p.school,
            &p.degree,
            &p.consent,
            &p.opt_in,
            &p.resume_file,
            &p.cover_file,
            &p.phone_device,
            &p.permit,
            &p.citizen,
            &p.worked_before,
            &p.rating,
            &p.currency,
            &p.work_history,
            &p.current_employer,
            &p.location_pref,
            &p.field_of_study,
            &p.address_line1,
            &p.address_line2,
            &p.region,
            &p.postal,
            &p.country,
            &p.address,
            &p.language,
            &p.spoken,
            &p.written,
        ];
        assert!(all.iter().all(|p| p.0.is_some()));
    }

    #[test]
    fn countries_from_locations_and_text() {
        assert_eq!(location_country("Seattle, WA"), Some("United States"));
        assert_eq!(location_country("Sacramento, CA"), Some("United States"));
        assert_eq!(location_country("Remote (US)"), Some("United States"));
        assert_eq!(location_country("Berlin, Germany"), Some("Germany"));
        assert_eq!(location_country("Toronto"), Some("Canada"));
        assert_eq!(location_country("Remote - Canada"), Some("Canada"));
        assert_eq!(location_country("Remote"), None);
        assert_eq!(location_country("Remote (EU)"), None);
        assert_eq!(location_country(""), None);
        assert_eq!(
            text_country("Are you legally authorized to work in Canada?"),
            Some("Canada")
        );
        assert_eq!(
            text_country("Authorized to work in the U.S."),
            Some("United States")
        );
        assert_eq!(
            text_country("Will you require sponsorship to work for us?"),
            None
        );
        assert_eq!(
            fit_option("No; I would need a visa", &["Yes".into(), "No".into()]).as_deref(),
            Some("No")
        );
        assert_eq!(fit_option("maybe", &["Yes".into(), "No".into()]), None);
    }
}
