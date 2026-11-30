//! Who the user is: identity, project notes, application profile, voice.
//! Ported one for one from `types.ts` (identity.md, projects/<note>.md, settings.md facts).

use serde::{Deserialize, Serialize};

use super::Timestamp;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Education {
    pub school: String,
    pub degree: String,
    /// Display form, e.g. `2020 – 2024`.
    pub dates: String,
    pub location: String,
    /// Field of study, in fallback order: the first one a select offers is chosen
    /// (`Computer Science`, `Computer Engineering`, `Engineering`).
    #[serde(default)]
    pub field_of_study: Vec<String>,
    /// The school's country, as written.
    #[serde(default)]
    pub country: String,
}

/// A postal address for forms that ask for one. A bare `Address` field gets the one-line form
/// only when `line1` is set.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct MailingAddress {
    pub line1: String,
    pub line2: String,
    pub city: String,
    /// State, province or region.
    pub region: String,
    pub postal_code: String,
    pub country: String,
}

/// The phone's type, for forms that ask (`Phone Device Type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PhoneDevice {
    Mobile,
    Home,
    Work,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum LanguageLevel {
    #[default]
    None,
    Basic,
    Conversational,
    Fluent,
    Native,
}

/// One language, spoken and written.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct LanguageSkill {
    pub language: String,
    pub spoken: LanguageLevel,
    pub written: LanguageLevel,
}

/// A real job. `id` is the slug of the `ProjectNote` that holds its bullets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ExperienceEntry {
    pub id: String,
    pub company: String,
    pub title: String,
    /// Display form, e.g. `Jun 2024 – Present`.
    pub dates: String,
    pub location: String,
    pub link: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Identity {
    pub name: String,
    /// Draft filename prefix, e.g. `janedoe`.
    pub prefix: String,
    pub phone: String,
    pub email: String,
    pub website: String,
    pub linkedin: String,
    pub github: String,
    pub location: String,
    pub education: Vec<Education>,
    pub coursework: Vec<String>,
    pub self_intro: String,
    /// Real jobs only.
    pub experiences: Vec<ExperienceEntry>,
    /// Note id that anchors cover letters.
    pub centerpiece: String,

    // Round 3.
    /// Postal address; separate from `location` (the city-level place), which address fields
    /// never receive.
    pub address: MailingAddress,
    pub phone_device: Option<PhoneDevice>,
    pub languages: Vec<LanguageSkill>,
}

impl Identity {
    /// The résumé's file name as the employer receives it: `Juno_Marsh_Resume.pdf`
    /// (`Resume_Resume.pdf` without a name). The host names every application's upload copy
    /// this way; the proof and the window show the same name.
    pub fn resume_upload_name(&self) -> String {
        format!("{}_Resume.pdf", name_stem(&self.name, "Resume"))
    }

    /// The cover letter's file name as the employer receives it: `Juno_Marsh_Cover_Letter.pdf`.
    pub fn letter_upload_name(&self) -> String {
        format!("{}_Cover_Letter.pdf", name_stem(&self.name, "Cover"))
    }
}

/// `Juno Marsh` -> `Juno_Marsh`: ASCII letters and digits joined by `_`, at most 60 characters;
/// `fallback` when nothing is left.
pub fn name_stem(s: &str, fallback: &str) -> String {
    let mut out = String::new();
    for w in s.split(|c: char| !c.is_ascii_alphanumeric()) {
        if w.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('_');
        }
        out.push_str(w);
    }
    if out.is_empty() {
        fallback.to_string()
    } else {
        out.chars().take(60).collect()
    }
}

/// One sentence in a note. `**bold**` markers allowed.
///
/// Round 4: a bullet ships only when it is both `confirmed` (the user accepted it) and
/// `verified` (it carries no `(verify)` marker). A note keeps every distinct bullet it was ever
/// given; an import adds, it never removes or replaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NoteBullet {
    pub id: String,
    pub text: String,
    /// `false` means it carries `(verify)` and may not ship.
    pub verified: bool,
    /// Round 4: the user accepted this bullet. A proposed bullet (a repository scan's, or one
    /// the user has not looked at yet) is `false` and is never used in a résumé. Defaults to
    /// `true` when absent: every bullet stored before round 4 was in use.
    #[serde(default = "yes")]
    pub confirmed: bool,
    /// Round 4: where the bullet came from (`RESUME · file`, `REPO`, `YOURS`). Defaults to
    /// `User` when absent (migration 8 writes the known origin of every stored bullet).
    #[serde(default)]
    pub origin: BulletOrigin,
}

impl Default for NoteBullet {
    fn default() -> Self {
        NoteBullet {
            id: String::new(),
            text: String::new(),
            verified: false,
            confirmed: true,
            origin: BulletOrigin::default(),
        }
    }
}

fn yes() -> bool {
    true
}

/// Where a note's bullet came from (round 4).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BulletOrigin {
    /// From an imported résumé: its file name only, never the path (`""` when not known).
    Resume { file: String },
    /// Proposed by a connected repository (`RepoSource::id`).
    Repo { source_id: String },
    /// Written or edited by the user.
    #[default]
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    /// Described by the user.
    #[default]
    Manual,
    /// Built from a GitHub repository.
    Github,
    /// Built from a local folder repository.
    Local,
    /// Extracted from an imported résumé.
    Import,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NoteSource {
    pub kind: SourceKind,
    /// Path, URL, or a short description (`described by user`).
    #[serde(rename = "ref")]
    pub reference: String,
    pub last_synced: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum NoteKind {
    #[default]
    Job,
    Project,
}

/// A job or project with its confirmed facts and bullets (`projects/<note>.md`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProjectNote {
    /// Kebab slug, unique.
    pub id: String,
    pub name: String,
    pub kind: NoteKind,
    pub role: String,
    pub dates: String,
    pub link: String,
    pub summary: String,
    pub skills: Vec<String>,
    pub tech: Vec<String>,
    pub domains: Vec<String>,
    pub bullets: Vec<NoteBullet>,
    pub source: NoteSource,
}

/// Every value is user-stated. `""` means unset: asked for or left blank, never guessed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ApplicationProfile {
    pub work_authorization: String,
    pub sponsorship_now: String,
    pub sponsorship_future: String,
    pub clearance: String,
    pub over18: String,
    pub date_of_birth: String,
    pub relocate: String,
    pub work_mode: String,
    pub start_date: String,
    pub salary: String,
    pub gender: String,
    pub race: String,
    pub veteran: String,
    pub disability: String,
    pub hear_about: String,
    pub references: String,
    pub self_ratings: String,

    // Round 3. The legacy strings `salary`, `start_date` and `hear_about` stay as fallbacks
    // (shown as `FROM BEFORE`) until the matching rule is set.
    pub salary_rule: Option<SalaryRule>,
    pub start_rule: Option<StartRule>,
    /// How-you-heard answers in order; the first one a select offers is chosen.
    pub hear_about_order: Vec<String>,
    /// Location preferences in order (unique match only).
    pub location_order: Vec<String>,
    pub work_permit: Vec<CountryFact>,
    pub residence_permit: Vec<CountryFact>,
    pub citizenship: Vec<CountryFact>,
    /// Standing legal and policy answers (exact topic only).
    pub legal: Vec<StandingAnswer>,
    pub rating_rule: Option<SelfRatingRule>,
    pub worked_before: WorkedBefore,
}

/// Pay to state on forms. A single figure field gets `figure`; a from/min field `low`; a
/// to/max field `high`. Annual, in `currency` (ISO 4217 code, `USD`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct SalaryRule {
    pub figure: Option<u64>,
    pub low: Option<u64>,
    pub high: Option<u64>,
    pub currency: String,
}

/// When the user can start (`StartRule::resolve` gives the date and the phrase for today).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum StartRule {
    /// A fixed day, `YYYY-MM-DD`.
    Date(String),
    /// This many weeks after an offer.
    WeeksAfterOffer(u8),
    Immediately,
}

/// A self-rating scale's rungs. Options map to these by a phrase lexicon; a scale that does not
/// map completely needs the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Rung {
    None,
    Limited,
    Working,
    Advanced,
    Expert,
}

/// One subject rated differently from the default (`Kubernetes` -> `Advanced`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RatingOverride {
    pub subject: String,
    pub rung: Rung,
}

/// How to answer self-rating scales.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct SelfRatingRule {
    /// `None`: ask.
    pub default: Option<Rung>,
    pub overrides: Vec<RatingOverride>,
    /// Keep a value the site already filled in.
    pub keep_prefilled: bool,
}

/// A standing answer to a legal or policy question, used only on an exact topic match
/// (`Non-compete agreement` -> `No`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct StandingAnswer {
    pub id: String,
    pub topic: String,
    pub answer: String,
}

/// The user's standing answer to a permit question for one country (round 4: replaces the
/// yes/no `holds`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PermitAnswer {
    Yes,
    #[default]
    No,
    /// The question does not apply to the user (their standing answer is `Not applicable`).
    NotApplicable,
}

impl PermitAnswer {
    /// `Yes` -> `Some(true)`, `No` -> `Some(false)`, `NotApplicable` -> `None`.
    pub fn holds(self) -> Option<bool> {
        match self {
            PermitAnswer::Yes => Some(true),
            PermitAnswer::No => Some(false),
            PermitAnswer::NotApplicable => None,
        }
    }

    pub fn from_holds(holds: bool) -> PermitAnswer {
        if holds {
            PermitAnswer::Yes
        } else {
            PermitAnswer::No
        }
    }
}

/// A permit or citizenship answer that holds for one country (a work permit, a residence
/// permit, citizenship). Countries not listed are asked.
///
/// Reads the pre-round-4 shape `{ country, holds: bool }` too (`holds: true` is `Yes`,
/// `false` is `No`); it is always written as `{ country, answer }`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CountryFact {
    pub country: String,
    pub answer: PermitAnswer,
}

impl<'de> Deserialize<'de> for CountryFact {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        #[derive(Default)]
        struct Wire {
            country: String,
            answer: Option<PermitAnswer>,
            holds: Option<bool>,
        }
        let w = Wire::deserialize(d)?;
        Ok(CountryFact {
            country: w.country,
            answer: w
                .answer
                .or(w.holds.map(PermitAnswer::from_holds))
                .unwrap_or_default(),
        })
    }
}

/// `Have you worked for us before?`, per employer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct WorkedBefore {
    /// The answer for employers not listed; `None`: ask.
    pub default: Option<bool>,
    /// Employers the user has worked for (answered yes).
    pub employers: Vec<String>,
}

/// Writing rules for anything generated in the user's name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Voice {
    pub bans: Vec<String>,
    pub notes: String,
}
