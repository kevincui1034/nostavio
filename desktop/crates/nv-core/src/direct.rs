//! Round 7 (`nostavio-direct-answers.md`): fields the rules cannot answer are asked of the user
//! directly, or answered by Automatic mode's own rules, instead of going to the agent. Pure.
//!
//! What this module decides, for one question the plan has no recorded answer for:
//!
//! - [`classify`]: its [`QuestionKind`] from wordings held as data ([`KindPattern`], the
//!   `answer_kinds` rules, built-in [`builtin_kinds`] plus the user's additions). The order is
//!   the safety: a question whose words (or, when its label says nothing, its options) hold any
//!   **fact** wording is a fact before anything else is tried, and the built-in fact wordings
//!   always apply whatever the stored rules say ([`AnswerRules::new`]). A question that matches
//!   two topics, a preference and a topic, or a positive wording beside a negation is `other`
//!   (asked).
//! - [`favourable`]: a willingness topic's favourable option, only on a recognised option set,
//!   by the option's exact text (never its position).
//! - [`decline_option`]: the form's own decline option on self-identification (exactly one).
//! - [`similarity`] and [`AnswerRules::same_question`]: a saved question that is nearly the
//!   same (Dice over lightly stemmed words, at least the threshold), of the same kind, topic and
//!   polarity, with the same numbers and the same countries: never across kinds.
//! - [`remember_scope`]: where a remembered answer applies (a fact about the person
//!   everywhere; a question naming the employer or the role, that employer; a work
//!   authorization, sponsorship, permit or citizenship answer, its country).
//! - [`question_from_page`]: a field read from the page as a question (label, kind, options,
//!   required), `None` when its label cannot be read.
//!
//! The planner (`answers::build_fill_plan_direct`) runs these after the recorded facts, so a
//! value the app knows always wins, and Automatic mode never states a fact the user did not give.

use std::collections::BTreeSet;

use crate::answers::normalize_question;
use crate::types::{
    AnswerScope, EffectiveRules, FormQuestion, FormQuestionType, KindPattern, QuestionKind,
    WillingnessTopic,
};

// ---------------------------------------------------------------------------------------------
// Word patterns

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Word(String),
    Prefix(String),
    Gap,
}

/// The most words one `*` stands for.
pub const GAP_WORDS: usize = 4;

/// A compiled wording (`KindPattern::pattern`, a topic's wordings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordPattern(Vec<Tok>);

impl WordPattern {
    /// `None` for a pattern with no word in it (`*`, punctuation only).
    pub fn parse(p: &str) -> Option<WordPattern> {
        let mut toks: Vec<Tok> = Vec::new();
        for raw in p.split_whitespace() {
            if raw.chars().all(|c| c == '*') {
                if !matches!(toks.last(), Some(Tok::Gap)) {
                    toks.push(Tok::Gap);
                }
                continue;
            }
            let prefix = raw.ends_with('*');
            let words: Vec<String> = normalize_question(raw.trim_end_matches('*'))
                .split(' ')
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .collect();
            let n = words.len();
            for (i, w) in words.into_iter().enumerate() {
                if prefix && i + 1 == n {
                    toks.push(Tok::Prefix(w));
                } else {
                    toks.push(Tok::Word(w));
                }
            }
        }
        while matches!(toks.last(), Some(Tok::Gap)) {
            toks.pop();
        }
        while matches!(toks.first(), Some(Tok::Gap)) {
            toks.remove(0);
        }
        toks.iter()
            .any(|t| !matches!(t, Tok::Gap))
            .then_some(WordPattern(toks))
    }

    /// The pattern occurs in `words` (in order, `*` standing for up to [`GAP_WORDS`] words).
    pub fn matches(&self, words: &[&str]) -> bool {
        (0..words.len()).any(|start| self.at(0, words, start))
    }

    fn at(&self, t: usize, words: &[&str], j: usize) -> bool {
        let Some(tok) = self.0.get(t) else {
            return true;
        };
        match tok {
            Tok::Gap => (0..=GAP_WORDS)
                .any(|skip| j + skip <= words.len() && self.at(t + 1, words, j + skip)),
            Tok::Word(w) => words.get(j).is_some_and(|x| x == w) && self.at(t + 1, words, j + 1),
            Tok::Prefix(p) => {
                words.get(j).is_some_and(|x| x.starts_with(p.as_str()))
                    && self.at(t + 1, words, j + 1)
            }
        }
    }

    /// A literal word of three letters or more that is not a common word: what a user's own
    /// willingness wording must hold so it can never match every question.
    pub fn has_content_word(&self) -> bool {
        const COMMON: &[&str] = &[
            "are",
            "you",
            "your",
            "willing",
            "able",
            "open",
            "can",
            "will",
            "would",
            "work",
            "working",
            "for",
            "with",
            "this",
            "that",
            "our",
            "have",
            "any",
            "comfortable",
            "available",
        ];
        self.0.iter().any(|t| match t {
            Tok::Word(w) | Tok::Prefix(w) => {
                w.chars().count() >= 3 && !COMMON.contains(&w.as_str())
            }
            Tok::Gap => false,
        })
    }
}

fn words_of(s: &str) -> Vec<String> {
    normalize_question(s)
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The built-in tables

/// Leads that ask whether the user is willing (a topic's positive wordings are each lead with
/// the topic's words after it, and the topic's words before a few of them).
const WILLING_LEADS: &[&str] = &[
    "willing",
    "open to",
    "comfortable",
    "able to",
    "available",
    "agree to",
    "consent to",
    "happy to",
    "prepared to",
    "ok with",
    "okay with",
    "can you",
];

/// Leads of a negative wording ("Do you have any restriction on travel?").
const NEGATIVE_LEADS: &[&str] = &[
    "restrict*",
    "limitation*",
    "constraint*",
    "unable",
    "not able",
    "cannot",
    "could not",
    "can not",
    "prevent*",
    "unwilling",
    "not willing",
    "not available",
    "object*",
    "refuse*",
];

/// Words that turn a positive wording around: a positive match beside one is not trusted.
const NEGATIONS: &[&str] = &[
    "not",
    "no",
    "never",
    "nor",
    "neither",
    "without",
    "unable",
    "cannot",
    "unwilling",
    "restrict*",
    "limitation*",
    "constraint*",
    "prevent*",
    "object*",
    "refuse*",
    "declin*",
    "except*",
];

/// (topic id, name, the topic's words, also accept the topic's words before the lead).
const TOPICS: &[(&str, &str, &[&str])] = &[
    (
        "onCall",
        "On-call rotation",
        &["on call", "be on call", "on call rotation", "on call duty"],
    ),
    ("travel", "Travel for work", &["travel*"]),
    ("overtime", "Overtime", &["overtime"]),
    ("weekends", "Weekend work", &["weekend*"]),
    (
        "shifts",
        "Shifts, nights and evenings",
        &["shift*", "night*", "evening*"],
    ),
    (
        "office",
        "Working from the office some days",
        &[
            "office * days",
            "days * office",
            "in office",
            "on site * days",
            "onsite * days",
            "in person * days",
        ],
    ),
    (
        "backgroundCheck",
        "A background check",
        &["background check*", "background screening*"],
    ),
    (
        "drugTest",
        "A drug test",
        &["drug test*", "drug screen*", "drug and alcohol test*"],
    ),
];

/// Built-in willingness topics: each topic's words after every lead of [`WILLING_LEADS`]
/// (positive, favourable `Yes`) and of [`NEGATIVE_LEADS`] (negative, favourable `No`), on the
/// `Yes` / `No` option set.
pub fn builtin_topics() -> Vec<WillingnessTopic> {
    TOPICS
        .iter()
        .map(|(id, name, words)| {
            let mut positive = Vec::new();
            let mut negative = Vec::new();
            for w in *words {
                for lead in WILLING_LEADS {
                    positive.push(format!("{lead} * {w}"));
                }
                positive.push(format!("{w} * willing"));
                positive.push(format!("{w} * comfortable"));
                for lead in NEGATIVE_LEADS {
                    negative.push(format!("{lead} * {w}"));
                }
            }
            WillingnessTopic {
                id: (*id).to_string(),
                name: (*name).to_string(),
                positive,
                negative,
                favourable: "Yes".into(),
                favourable_negative: "No".into(),
                option_sets: vec![vec!["Yes".into(), "No".into()]],
            }
        })
        .collect()
}

/// (kind, topic, wordings). Fact first: these are the floor that always applies.
#[rustfmt::skip]
const FACTS: &[(&str, &[&str])] = &[
    ("rightToWork", &["legally", "authori* to work", "authori* * work in", "eligib* * work", "eligibility", "right to work", "work authori*", "permitted to work", "allowed to work", "entitled to work", "proof of", "provide * documentation", "documentation", "i 9", "e verify", "everify"]),
    ("sponsorship", &["sponsor*", "visa*", "h 1b", "h1b", "immigration"]),
    ("citizenship", &["citizen*", "nationality", "national of", "permanent resident*", "green card", "residency", "passport*"]),
    ("permits", &["permit*", "work pass"]),
    ("age", &["18", "eighteen", "16", "21", "age", "aged", "years old", "birth*", "born", "minor"]),
    ("education", &["degree*", "diploma*", "graduat*", "bachelor*", "master*", "phd", "doctorate", "gpa", "high school", "ged", "university", "college", "school", "education*", "enrolled", "transcript*", "coursework", "major"]),
    ("experience", &["experience*", "years of", "how many years", "how long", "proficien*", "familiar*", "expertise", "skill*", "have you used", "worked with", "track record", "knowledge of"]),
    ("licences", &["licen*", "certif*", "accredit*", "chartered", "registered", "driver*", "driving", "cdl", "qualif*", "credential*"]),
    ("clearance", &["clearance*", "secret", "polygraph", "vetting", "vetted", "background investigation*"]),
    ("languages", &["language*", "fluen*", "speak*", "spoken", "native", "bilingual", "english", "spanish", "french", "german", "mandarin", "cantonese", "japanese", "portuguese", "arabic", "hindi", "italian", "dutch", "korean", "read and write"]),
    ("legalHistory", &["convict*", "criminal", "felon*", "misdemean*", "offen*", "arrest*", "charged", "charges", "guilty", "plead*", "pled", "court", "lawsuit*", "litigation", "sanction*", "debar*", "disciplin*", "terminated", "dismissed", "fired", "probation", "parole", "record", "pass * background", "pass * drug", "pass * screen*", "fail*"]),
    ("nonCompete", &["non compete", "noncompete", "non solicit*", "nonsolicit*", "covenant*", "bound by", "agreement*", "confidentiality", "obligation*", "conflict*"]),
    ("relatives", &["relative*", "related to", "family", "spouse", "know anyone", "know someone", "acquaint*", "friend*", "referr*", "referral*"]),
    ("earlierEmployment", &["previously", "formerly", "former", "ever worked", "worked for", "worked at", "worked here", "employed by", "employee of", "currently employ*", "current employ*", "have you worked", "ever been employed", "rehire*"]),
    ("references", &["reference*", "referee*"]),
    ("address", &["address*", "street", "city", "town", "zip", "postal", "postcode", "where do you live", "reside*", "live in", "located", "location*", "based in", "country", "state", "province", "commut*", "distance", "miles", "kilometers", "kilometres"]),
    ("dates", &["date of", "dates", "when did", "what year", "which year", "expir*", "started", "employment start*", "job start*", "role start*", "position start*", "contract start*", "start date of"]),
    ("pay", &["salary", "salaries", "pay", "paid", "compensation", "wage*", "hourly", "rate", "bonus*", "equity", "income", "earn*", "currency", "remuneration", "package"]),
    ("personal", &["have you", "are you currently", "do you currently", "do you own", "do you hold", "do you possess", "vehicle", "car", "transportation", "military", "armed forces", "service member", "government", "public official", "politically", "union", "health", "medical", "pregnan*", "religio*", "marital", "married", "children", "identification", "social security", "ssn", "tax", "hear about", "how did you find"]),
];

#[rustfmt::skip]
const SELF_ID: &[(&str, &[&str])] = &[
    ("gender", &["gender", "pronoun*", "sex", "transgender", "non binary", "female", "male"]),
    ("race", &["race", "racial", "ethnic*", "hispanic", "latino", "latina", "latinx"]),
    ("veteran", &["veteran*"]),
    ("disability", &["disabilit*", "disabled"]),
    ("orientation", &["orientation", "lgbt*", "heterosexual", "gay", "lesbian", "bisexual"]),
    ("selfId", &["self identif*", "voluntary self", "eeo*", "equal employment", "equal opportunity"]),
];

#[rustfmt::skip]
const PREFERENCES: &[(&str, &[&str])] = &[
    ("start", &["when * start", "earliest * start", "start date", "available to start", "availability to start", "availability * start", "how soon * start", "notice period", "start working", "when * join", "when * begin"]),
    ("relocate", &["relocat*", "move to", "moving to"]),
    ("workMode", &["work mode", "work arrangement", "remote * hybrid", "hybrid * remote", "prefer * remote", "remote work", "work remotely", "working remotely", "fully remote"]),
];

#[rustfmt::skip]
const WILLINGNESS: &[&str] = &[
    "are you willing", "would you be willing", "are you open to", "would you be open", "are you comfortable",
    "are you available to", "are you prepared to", "are you happy to",
];

#[rustfmt::skip]
const CONSENTS: &[&str] = &[
    "i agree", "i consent", "i certify", "i acknowledge", "i confirm", "i attest", "privacy polic*",
    "privacy notice", "terms", "by submitting", "by checking",
];

/// The built-in question-kind wordings (`answer_kinds`).
pub fn builtin_kinds() -> Vec<KindPattern> {
    let mut out = Vec::new();
    let mut add = |kind: QuestionKind, topic: &str, pats: &[&str]| {
        for p in pats {
            out.push(KindPattern {
                kind,
                topic: topic.to_string(),
                pattern: (*p).to_string(),
            });
        }
    };
    for (t, p) in FACTS {
        add(QuestionKind::Fact, t, p);
    }
    for (t, p) in SELF_ID {
        add(QuestionKind::SelfId, t, p);
    }
    for (t, p) in PREFERENCES {
        add(QuestionKind::Preference, t, p);
    }
    add(QuestionKind::Willingness, "", WILLINGNESS);
    add(QuestionKind::Consent, "", CONSENTS);
    out
}

/// The built-in fact wordings, compiled once: the floor [`AnswerRules::new`] always adds.
fn fact_floor() -> &'static [(String, WordPattern)] {
    static FLOOR: std::sync::LazyLock<Vec<(String, WordPattern)>> =
        std::sync::LazyLock::new(|| {
            FACTS
                .iter()
                .flat_map(|(t, ps)| {
                    ps.iter()
                        .filter_map(move |p| WordPattern::parse(p).map(|w| (t.to_string(), w)))
                })
                .collect()
        });
    &FLOOR
}

// ---------------------------------------------------------------------------------------------
// The rules in force

/// A topic with its wordings compiled.
#[derive(Debug, Clone)]
struct Topic {
    def: WillingnessTopic,
    positive: Vec<WordPattern>,
    negative: Vec<WordPattern>,
}

/// The direct answers' rules in force (`EffectiveRules::answer_kinds`, `willingness_topics`,
/// `answer_similarity`), compiled.
#[derive(Debug, Clone)]
pub struct AnswerRules {
    kinds: Vec<(KindPattern, WordPattern)>,
    topics: Vec<Topic>,
    /// Percent.
    pub similarity: u8,
}

impl Default for AnswerRules {
    fn default() -> Self {
        AnswerRules::builtin()
    }
}

impl AnswerRules {
    /// The built-in rules only.
    pub fn builtin() -> AnswerRules {
        AnswerRules::new(
            &builtin_kinds(),
            &builtin_topics(),
            EffectiveRules::DEFAULT_SIMILARITY,
        )
    }

    /// The rules in force (from `RuleSet::effective`).
    pub fn from_effective(e: &EffectiveRules) -> AnswerRules {
        let similarity = if e.answer_similarity == 0 {
            EffectiveRules::DEFAULT_SIMILARITY
        } else {
            e.answer_similarity
        };
        AnswerRules::new(&e.answer_kinds, &e.willingness_topics, similarity)
    }

    /// Compile `kinds` and `topics`. The built-in fact wordings are always added first, so a
    /// stored rule set can add fact wordings but never take one away. A wording that does not
    /// compile is skipped.
    pub fn new(kinds: &[KindPattern], topics: &[WillingnessTopic], similarity: u8) -> AnswerRules {
        let mut compiled: Vec<(KindPattern, WordPattern)> = fact_floor()
            .iter()
            .map(|(t, w)| {
                (
                    KindPattern {
                        kind: QuestionKind::Fact,
                        topic: t.clone(),
                        pattern: String::new(),
                    },
                    w.clone(),
                )
            })
            .collect();
        for k in kinds {
            if let Some(w) = WordPattern::parse(&k.pattern) {
                compiled.push((k.clone(), w));
            }
        }
        let topics = topics
            .iter()
            .filter(|t| !t.id.trim().is_empty())
            .map(|t| Topic {
                def: t.clone(),
                positive: t
                    .positive
                    .iter()
                    .filter_map(|p| WordPattern::parse(p))
                    .collect(),
                negative: t
                    .negative
                    .iter()
                    .filter_map(|p| WordPattern::parse(p))
                    .collect(),
            })
            .collect();
        AnswerRules {
            kinds: compiled,
            topics,
            similarity: similarity.clamp(EffectiveRules::MIN_SIMILARITY, 100),
        }
    }

    /// The willingness topic with this id.
    pub fn topic(&self, id: &str) -> Option<&WillingnessTopic> {
        self.topics.iter().find(|t| t.def.id == id).map(|t| &t.def)
    }

    fn first(&self, kind: QuestionKind, words: &[&str]) -> Option<String> {
        self.kinds
            .iter()
            .find(|(k, w)| k.kind == kind && w.matches(words))
            .map(|(k, _)| k.topic.clone())
    }

    fn all(&self, kind: QuestionKind, words: &[&str]) -> BTreeSet<String> {
        self.kinds
            .iter()
            .filter(|(k, w)| k.kind == kind && w.matches(words))
            .map(|(k, _)| k.topic.clone())
            .collect()
    }

    /// Two questions ask the same thing: [`similarity`] at least the threshold, the same kind,
    /// topic and polarity (each read from its words alone), the same numbers and the same
    /// countries named.
    pub fn same_question(&self, a: &str, b: &str) -> bool {
        if similarity(a, b) < self.similarity {
            return false;
        }
        let ca = classify(a, &[], FormQuestionType::Text, self);
        let cb = classify(b, &[], FormQuestionType::Text, self);
        ca == cb && numbers(a) == numbers(b) && countries(a) == countries(b)
    }
}

// ---------------------------------------------------------------------------------------------
// Classification

/// What one question asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classified {
    pub kind: QuestionKind,
    /// The kind's topic: a fact's (`rightToWork`), a self-identification's (`disability`), a
    /// preference's (`start`), a willingness topic's id (`onCall`); empty when none is known
    /// (a willingness wording no topic covers).
    pub topic: String,
    /// A willingness topic asked the other way round ("any restriction on travel?").
    pub negative: bool,
}

impl Classified {
    fn of(kind: QuestionKind, topic: impl Into<String>) -> Classified {
        Classified {
            kind,
            topic: topic.into(),
            negative: false,
        }
    }

    /// A willingness question with a known topic (Automatic mode may answer it).
    pub fn known_willingness(&self) -> bool {
        self.kind == QuestionKind::Willingness && !self.topic.is_empty()
    }

    /// A country-bound fact (work authorization, sponsorship, a permit, citizenship).
    pub fn country_bound(&self) -> bool {
        self.kind == QuestionKind::Fact
            && matches!(
                self.topic.as_str(),
                "rightToWork" | "sponsorship" | "permits" | "citizenship"
            )
    }
}

fn has_negation(words: &[&str]) -> bool {
    static NEG: std::sync::LazyLock<Vec<WordPattern>> = std::sync::LazyLock::new(|| {
        NEGATIONS
            .iter()
            .filter_map(|n| WordPattern::parse(n))
            .collect()
    });
    NEG.iter().any(|n| n.matches(words))
}

/// The kind of a question (its label as the form writes it, its options, its field type).
///
/// In this order: free text is `written`; any fact wording in the label is a `fact`; a
/// self-identification wording in the label, then in the options, is `selfId`; any fact wording
/// in the options is a `fact`; then the label's preference and willingness wordings (two of
/// them, or one beside a negation, is `other`); a general willingness wording without a topic;
/// a consent wording; else `other`.
pub fn classify(
    label: &str,
    options: &[String],
    field: FormQuestionType,
    rules: &AnswerRules,
) -> Classified {
    if field == FormQuestionType::Longtext {
        return Classified::of(QuestionKind::Written, "");
    }
    let owned = words_of(label);
    let words: Vec<&str> = owned.iter().map(String::as_str).collect();
    if let Some(t) = rules.first(QuestionKind::Fact, &words) {
        return Classified::of(QuestionKind::Fact, t);
    }
    if let Some(t) = rules.first(QuestionKind::SelfId, &words) {
        return Classified::of(QuestionKind::SelfId, t);
    }
    let option_words: Vec<Vec<String>> = options.iter().map(|o| words_of(o)).collect();
    for ow in &option_words {
        let w: Vec<&str> = ow.iter().map(String::as_str).collect();
        if let Some(t) = rules.first(QuestionKind::SelfId, &w) {
            return Classified::of(QuestionKind::SelfId, t);
        }
    }
    for ow in &option_words {
        let w: Vec<&str> = ow.iter().map(String::as_str).collect();
        if let Some(t) = rules.first(QuestionKind::Fact, &w) {
            return Classified::of(QuestionKind::Fact, t);
        }
    }
    let prefs = rules.all(QuestionKind::Preference, &words);
    let mut neg_topics: BTreeSet<&str> = BTreeSet::new();
    let mut pos_topics: BTreeSet<&str> = BTreeSet::new();
    for t in &rules.topics {
        if t.negative.iter().any(|p| p.matches(&words)) {
            neg_topics.insert(t.def.id.as_str());
        } else if t.positive.iter().any(|p| p.matches(&words)) {
            pos_topics.insert(t.def.id.as_str());
        }
    }
    let topics: BTreeSet<&str> = neg_topics.union(&pos_topics).copied().collect();
    if prefs.len() + topics.len() > 1 {
        // Two things in one question: never answered for the user.
        return Classified::of(QuestionKind::Other, "");
    }
    if let Some(p) = prefs.into_iter().next() {
        return Classified::of(QuestionKind::Preference, p);
    }
    if let Some(t) = topics.into_iter().next() {
        if neg_topics.contains(t) {
            return Classified {
                kind: QuestionKind::Willingness,
                topic: t.to_string(),
                negative: true,
            };
        }
        if has_negation(&words) {
            // A positive wording turned round by a word beside it: asked, never guessed.
            return Classified::of(QuestionKind::Willingness, "");
        }
        return Classified::of(QuestionKind::Willingness, t);
    }
    if rules.first(QuestionKind::Willingness, &words).is_some() {
        return Classified::of(QuestionKind::Willingness, "");
    }
    if rules.first(QuestionKind::Consent, &words).is_some() {
        return Classified::of(QuestionKind::Consent, "");
    }
    Classified::of(QuestionKind::Other, "")
}

// ---------------------------------------------------------------------------------------------
// Options

/// Placeholders a select shows before anything is chosen.
pub fn is_placeholder(o: &str) -> bool {
    let k = normalize_question(o);
    k.is_empty()
        || matches!(
            k.as_str(),
            "select"
                | "select one"
                | "select an option"
                | "select option"
                | "please select"
                | "choose"
                | "choose one"
                | "choose an option"
                | "choose option"
                | "none selected"
        )
}

/// The options a person can pick (placeholders gone), as the form writes them.
pub fn real_options(options: &[String]) -> Vec<&String> {
    options.iter().filter(|o| !is_placeholder(o)).collect()
}

/// The topic's favourable option for this field: the field's real options are exactly one of
/// the topic's option sets (compared as `normalize_question` writes them), and exactly one
/// option is the favourable answer (`favourable` for a positive wording, `favourable_negative`
/// for a negative one). Always one of `options`, by its text; `None` otherwise (and for a field
/// with no options: free text is never answered favourably).
pub fn favourable(topic: &WillingnessTopic, negative: bool, options: &[String]) -> Option<String> {
    let real = real_options(options);
    if real.len() < 2 {
        return None;
    }
    let have: BTreeSet<String> = real.iter().map(|o| normalize_question(o)).collect();
    if have.len() != real.len() {
        return None;
    }
    let known = topic.option_sets.iter().any(|set| {
        let s: BTreeSet<String> = set.iter().map(|o| normalize_question(o)).collect();
        !s.is_empty() && s == have
    });
    if !known {
        return None;
    }
    let want = normalize_question(if negative {
        &topic.favourable_negative
    } else {
        &topic.favourable
    });
    if want.is_empty() {
        return None;
    }
    let hits: Vec<&&String> = real
        .iter()
        .filter(|o| normalize_question(o) == want)
        .collect();
    match hits.as_slice() {
        [one] => Some((**one).clone()),
        _ => None,
    }
}

/// Phrases of a decline option ("I do not wish to answer", "Decline to self-identify", "I
/// don't want to answer", "Prefer not to say").
const DECLINES: &[&str] = &[
    "decline*",
    "do not wish",
    "not wish to",
    "wish not to",
    "prefer not",
    "rather not",
    "do not want to",
    "not want to",
    "choose not to",
    "not to answer",
    "not to say",
    "not to disclose",
    "not disclose",
    "no answer",
];

fn decline_patterns() -> &'static [WordPattern] {
    static P: std::sync::LazyLock<Vec<WordPattern>> = std::sync::LazyLock::new(|| {
        DECLINES
            .iter()
            .filter_map(|d| WordPattern::parse(d))
            .collect()
    });
    &P
}

/// A value or an option that declines to answer.
pub fn is_decline(s: &str) -> bool {
    let owned = words_of(s);
    let w: Vec<&str> = owned.iter().map(String::as_str).collect();
    !w.is_empty() && decline_patterns().iter().any(|p| p.matches(&w))
}

/// The form's own decline option: exactly one option declines, else `None`.
pub fn decline_option(options: &[String]) -> Option<String> {
    let hits: Vec<&String> = real_options(options)
        .into_iter()
        .filter(|o| is_decline(o))
        .collect();
    match hits.as_slice() {
        [one] => Some((*one).clone()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Similarity

fn stem(w: &str) -> String {
    let n = w.chars().count();
    if n > 5 && w.ends_with("ing") {
        return w[..w.len() - 3].to_string();
    }
    if n > 4 && w.ends_with("ed") {
        return w[..w.len() - 2].to_string();
    }
    if n > 3 && w.ends_with('s') && !w.ends_with("ss") {
        return w[..w.len() - 1].to_string();
    }
    w.to_string()
}

/// How alike two questions are, in percent: the Dice coefficient over their words
/// (`normalize_question`, lightly stemmed: `working` and `work`, `weekends` and `weekend`
/// count as one). 100 for the same words; 0 when either is empty.
pub fn similarity(a: &str, b: &str) -> u8 {
    let bag = |s: &str| -> Vec<String> { words_of(s).iter().map(|w| stem(w)).collect() };
    let (mut x, y) = (bag(a), bag(b));
    if x.is_empty() || y.is_empty() {
        return 0;
    }
    let total = x.len() + y.len();
    let mut common = 0usize;
    for w in &y {
        if let Some(i) = x.iter().position(|v| v == w) {
            x.swap_remove(i);
            common += 1;
        }
    }
    u8::try_from(common * 200 / total).unwrap_or(100)
}

const NUMBER_WORDS: &[&str] = &[
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve", "twenty", "thirty", "forty", "fifty", "hundred", "half", "once", "twice",
];

/// The numbers a question names (digits and number words).
fn numbers(s: &str) -> BTreeSet<String> {
    words_of(s)
        .into_iter()
        .filter(|w| w.chars().any(|c| c.is_ascii_digit()) || NUMBER_WORDS.contains(&w.as_str()))
        .collect()
}

/// The countries a question names.
fn countries(s: &str) -> Option<&'static str> {
    crate::answers::text_country(s)
}

// ---------------------------------------------------------------------------------------------
// Where a remembered answer applies

/// The scope a remembered answer is saved at: the employer's when the question names the
/// employer or the role; a country-bound fact's country (the one it names, else the role's;
/// the employer's when neither is known); everywhere otherwise (a fact about the person, a
/// willingness answer, a self-identification).
pub fn remember_scope(
    question: &str,
    kind: &Classified,
    employer: &str,
    role: &str,
    role_country: Option<&str>,
) -> AnswerScope {
    let q = format!(" {} ", normalize_question(question));
    let names = |name: &str| {
        let n = normalize_question(name);
        n.split(' ').filter(|w| !w.is_empty()).count() > 0 && q.contains(&format!(" {n} "))
    };
    let employer_key = employer_key(employer);
    let employer_scope = || AnswerScope::Employer(employer.trim().to_string());
    if !employer.trim().is_empty()
        && (names(&employer_key) || (!role.trim().is_empty() && names(role)))
    {
        return employer_scope();
    }
    if kind.country_bound() {
        if let Some(c) = countries(question).or(role_country) {
            return AnswerScope::Country(c.to_string());
        }
        if !employer.trim().is_empty() {
            return employer_scope();
        }
    }
    AnswerScope::Global
}

/// The employer's name without its legal suffix (`Fernway Labs, Inc.` -> `fernway labs`).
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

// ---------------------------------------------------------------------------------------------
// A field read from the page

/// A label a person can read: at least one word of two letters, and not a machine name
/// (`cards[8d2c...][field0]`, `job_application[answers]`).
pub fn readable_label(label: &str) -> bool {
    let l = label.trim();
    if l.is_empty() {
        return false;
    }
    let machine = !l.contains(' ') && (l.contains('[') || l.contains('_') || l.contains('.'));
    if machine {
        return false;
    }
    l.split(|c: char| !c.is_alphabetic())
        .any(|w| w.chars().count() >= 2)
}

/// A field found only on the page, as a question the resolver reads like a published one: its
/// label without the required marks (`*`, `(required)`), its kind and its real options. `None`
/// when code cannot turn it into a question: the label cannot be read, or a choice field shows
/// no option to choose.
pub fn question_from_page(
    id: &str,
    label: &str,
    required: bool,
    kind: FormQuestionType,
    options: &[String],
) -> Option<FormQuestion> {
    let mut l = label.trim().to_string();
    for tail in ["(required)", "(optional)", "*", "✱", ":"] {
        while l.ends_with(tail) {
            l.truncate(l.len() - tail.len());
            l = l.trim_end().to_string();
        }
    }
    if !readable_label(&l) {
        return None;
    }
    let options: Vec<String> = real_options(options).into_iter().cloned().collect();
    if matches!(
        kind,
        FormQuestionType::Select | FormQuestionType::Multiselect
    ) && options.is_empty()
    {
        return None;
    }
    Some(FormQuestion {
        id: id.to_string(),
        label: l,
        required,
        kind,
        options,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<String> {
        words_of(s)
    }

    fn m(p: &str, s: &str) -> bool {
        let owned = w(s);
        let words: Vec<&str> = owned.iter().map(String::as_str).collect();
        WordPattern::parse(p).unwrap().matches(&words)
    }

    #[test]
    fn word_patterns_match_words_gaps_and_prefixes() {
        assert!(m(
            "open to * on call",
            "Are you open to working on call one week in six?"
        ));
        assert!(m("on call", "Are you on-call ready?"));
        assert!(m("licen*", "Do you have a valid driver's licence?"));
        assert!(m("licen*", "Valid license"));
        assert!(!m("licen*", "Delicensed"), "a prefix starts the word");
        assert!(m(
            "restrict* * travel*",
            "Do you have any restriction on travelling?"
        ));
        assert!(
            !m(
                "willing * travel",
                "Are you willing to do some, or a lot of, overtime, or travel?"
            ),
            "a gap is at most four words"
        );
        assert!(m("18", "Are you at least 18 years old?"));
        assert!(!m("age", "Do you manage people?"));
        assert!(WordPattern::parse("*").is_none());
        assert!(WordPattern::parse("  ").is_none());
        assert!(
            WordPattern::parse("drivers licen*")
                .unwrap()
                .has_content_word()
        );
        assert!(
            !WordPattern::parse("are you willing")
                .unwrap()
                .has_content_word()
        );
    }
}
