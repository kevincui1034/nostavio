//! The step model for multi-step, account-gated portals (round 3, §4.6). Pure: the host's
//! driver (`nv-host/src/run/wizard.rs`) reads a step ([`StepOutline`], from
//! `nv_browser::Browser::read_step`), builds a fill plan over its fields, asks [`decide`] what
//! to do, and does it.
//!
//! The rules, each with its own test (`nv-core/tests/wizard_*.rs`):
//!
//! - **Advance needs a positive match.** A control is `Advance` only when its label is in the
//!   portal's advance lexicon (the whole label), the control is inside the step's form, the step
//!   kind is known and is not `Review` or the last of `progress`, and the label has no submit
//!   word ([`SUBMIT_WORDS`] plus the profile's). Everything unrecognised is `Submit` and is never
//!   clicked by the host or the agent.
//! - `has_password` or `captcha` on any step -> `NeedUser`. On a step that merges registration
//!   with the application, code fills every non-password field first, then asks the user to
//!   type the password and press the button themselves.
//! - `Unknown` step, `trust.auto_advance == false`, or a portal with no submit pattern
//!   (`PortalProfile::host_steps_allowed`, round 8) -> `NeedUser(StepHelp)` in place of
//!   `Advance`.
//! - A `Fill` that changes the field set forces a re-read before any `Advance`.
//! - Errors after an advance: one corrective pass, then `Stuck`. The same step signature three
//!   times -> `Stuck`. `Back` only to leave a step entered by mistake ([`decide`] never returns
//!   it).
//! - A restored draft skips résumé autofill so the parser cannot add duplicate rows.
//! - `ReadyForSubmit` only on `Review` or the last step, with a `Submit` control and no errors.
//!
//! # The driver's side of the contract
//!
//! [`decide`] is pure and sees only what the driver keeps in [`WizardState`]:
//!
//! - **`signatures`**: push [`step_signature`] on every *arrival* on a step (the first read
//!   after an `Advance`, a `Reload`, a resumed need, or the start of the run), **before**
//!   calling `decide`. Not on re-reads within a step.
//! - **`advanced_from`**: set to the step's signature when pressing an `Advance` control; set
//!   to `None` after applying a `Correct` and on every arrival on a new step.
//! - **`corrected`**: set after applying a `Correct`; cleared on arrival on a new step.
//! - **`reread_needed`**: set after applying a `Fill`; cleared by the next `read_step`. While it
//!   is set `decide` never advances (it answers `Fill(vec![])`).
//! - **An empty `Fill`** means "nothing to set: wait a moment and read the step again" (a busy
//!   step, or an outline that is not fresh). The driver's own 8-second rule turns a step that
//!   stays busy into `Reload`.
//! - **Repeaters** (work history, education) are reconciled by [`repeater_actions`], which needs
//!   the user's identity: call it on every step whose outline has repeaters (a parse can fill
//!   them on a résumé step too) and apply its actions (as a `Fill`, then read again) before
//!   `decide`. A restored draft's rows are reconciled the same way (it is idempotent).
//! - **Entry**: `decide` never presses an `Apply` button (the word submits elsewhere). Open the
//!   posting's apply link directly; on the posting page itself `decide` answers `StepHelp`.
//!
//! Owner: C (fill engine).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::answer_rules::{RowAction, RowFields, RowKind, real_rows, reconcile_rows};
use crate::answers::{
    CONSENT_TICKED, FillPlan, FillRow, KEEP_IF_PREFILLED, LEFT_UNTICKED, RowState,
};
use crate::portal::{PortalProfile, is_confirmation_url};
use crate::types::{FillSection, Identity, NeedKind, SessionState, TenantTrust};

/// What a wizard step is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    /// The posting page with its Apply button.
    Entry,
    /// Sign in or create an account.
    AccountGate,
    /// Upload a résumé (often parsed into the later steps).
    ResumeUpload,
    /// A talent-network or job-alert prompt (declined).
    TalentNetwork,
    Personal,
    Experience,
    Education,
    Questions,
    Disclosures,
    /// Voluntary self-identification.
    SelfIdentify,
    Documents,
    Review,
    Confirmation,
    #[default]
    Unknown,
}

/// What a control on a step does. Anything not positively recognised is `Submit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ControlRole {
    Advance,
    Back,
    Submit,
    AddRow,
    DeleteRow,
    Upload,
    SignIn,
    CreateAccount,
    /// Sign in with another account (Google, LinkedIn): never pressed by the host.
    Sso,
    /// Expands a section, opens a picker, ticks nothing that matters by itself.
    Toggle,
    Other,
}

/// The kind of one input on a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepFieldKind {
    #[default]
    Text,
    Textarea,
    Select,
    /// A custom listbox or searchable picker built from non-native elements.
    Combobox,
    Checkbox,
    Radio,
    Date,
    File,
    /// Never set by the host (`set_field` on a password field is refused in nv-browser).
    Password,
    Other,
}

/// One input on a step.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StepField {
    /// Stable reference for `set_field` / `upload` / `click` (as `FormField::field_ref`).
    pub field_ref: String,
    pub label: String,
    /// The input's `name` attribute, or the widget's automation id.
    pub name: String,
    pub kind: StepFieldKind,
    pub required: bool,
    pub options: Vec<String>,
    /// Current value (as `FormField::value`). A value the site or its résumé parser filled in
    /// shows here before the host sets anything.
    pub value: String,
    /// The section heading or repeater row heading it sits under (`Work Experience 2`).
    pub group: String,
    /// The repeater (`Repeater::id`) and the row index (0-based) it belongs to.
    pub repeater: Option<String>,
    pub row: Option<u16>,
}

/// One button-like control on a step.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StepControl {
    pub field_ref: String,
    /// The visible label (or the accessible name when there is no text).
    pub label: String,
    pub enabled: bool,
    /// Inside the step's form (a control outside it, such as a header link, never advances).
    pub in_form: bool,
}

/// What a repeater's rows hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RepeaterKind {
    Experience,
    Education,
    Language,
    Website,
    #[default]
    Other,
}

/// A list of like rows (work experience, education) with add and delete controls.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Repeater {
    pub id: String,
    pub heading: String,
    pub kind: RepeaterKind,
    pub rows: u16,
    /// The `Add` control.
    pub add_ref: Option<String>,
    /// The `Delete` control of each row, by row index.
    pub delete_refs: Vec<String>,
}

/// One step of a wizard as the page shows it (`Browser::read_step`). Bounded text, no values
/// beyond what fields already hold, no screenshots.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StepOutline {
    pub url: String,
    pub title: String,
    pub headings: Vec<String>,
    /// `(current, total)`, 1-based, when the site shows a progress bar or `Step 3 of 7`.
    pub progress: Option<(u8, u8)>,
    pub fields: Vec<StepField>,
    pub controls: Vec<StepControl>,
    pub repeaters: Vec<Repeater>,
    /// Validation messages showing now.
    pub errors: Vec<String>,
    /// A spinner or a disabled form (the step is still loading or saving).
    pub busy: bool,
    pub has_password: bool,
    pub captcha: bool,
    /// Notices at the top of the page (`You have already applied`, `Session expired`).
    pub banners: Vec<String>,
}

/// Which file an upload takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UploadFile {
    Resume,
    CoverLetter,
}

/// One thing to do to a step's fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FieldAction {
    Set {
        field_ref: String,
        value: String,
    },
    Upload {
        field_ref: String,
        file: UploadFile,
    },
    /// Press a `Toggle`, `AddRow` or `DeleteRow` control (never anything else).
    Click {
        field_ref: String,
    },
}

/// What the driver does next on this step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Decision {
    /// Raise a need (`SignIn`, `Captcha`, `StepHelp`, `Question`...) and stop driving.
    NeedUser {
        kind: NeedKind,
        prompt: String,
    },
    /// Reload the page once (a stale session or a stuck spinner).
    Reload,
    /// The one corrective pass after errors.
    Correct(Vec<FieldAction>),
    Fill(Vec<FieldAction>),
    /// Fields code could not place: run the agent on these (field refs).
    AskAgent {
        fields: Vec<String>,
    },
    /// Press this `Advance` control (the step allowance is armed around it).
    Advance {
        control_ref: String,
    },
    /// The final step: everything placed, its `Submit` control is this one. Submission goes
    /// through approval as today.
    ReadyForSubmit {
        control_ref: String,
    },
    /// The site says this requisition was already applied to.
    AlreadyApplied {
        evidence: String,
    },
    /// The site's confirmation.
    Confirmed {
        headline: String,
    },
    Stuck {
        reason: String,
    },
}

/// What the driver remembers between reads of one application's wizard (in memory; a restart
/// begins again from the page and re-verifies).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WizardState {
    /// The company site (`portal::tenant_of`).
    pub tenant: String,
    /// Steps finished so far.
    pub steps_done: u8,
    /// Step signatures seen, in order (the same one three times -> `Stuck`).
    pub signatures: Vec<String>,
    /// The corrective pass was used on the current step.
    pub corrected: bool,
    /// The last `Fill` changed the field set: read again before any `Advance`.
    pub reread_needed: bool,
    /// The site restored a saved draft (résumé autofill is skipped).
    pub restored_draft: bool,
    /// Sign-in demands this run (a second one backs the tenant off).
    pub sign_in_asks: u8,
    /// The signature of the step last advanced from (errors after it get one corrective pass).
    pub advanced_from: Option<String>,
}

/// One row of a site's applications list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppliedRow {
    /// The requisition id as the site shows it (`R-10422`).
    pub req_id: String,
    pub title: String,
    /// As written (`Submitted`, `In review`).
    pub status: String,
}

// ---------------------------------------------------------------------------------------------
// Lexicons every family shares
// ---------------------------------------------------------------------------------------------

/// Words that make a control a submit (never `Advance`), whole words of the label. A word that
/// starts with one of [`SUBMIT_STEMS`] counts too (`submitted`, `confirmation`).
pub const SUBMIT_WORDS: &[&str] = &[
    "submit", "send", "sends", "sending", "apply", "applying", "finish", "finished", "done",
    "sign", "signing", "agree", "accept", "create", "join", "post", "pay", "order", "enroll",
    "enrol",
];

/// Word beginnings that make a control a submit.
pub const SUBMIT_STEMS: &[&str] = &[
    "submit", "confirm", "finali", "regist", "complet", "purchas", "transmit", "publish", "certif",
    "enrol",
];

const SSO_PROVIDERS: &[&str] = &[
    "google",
    "apple",
    "linkedin",
    "microsoft",
    "facebook",
    "indeed",
    "github",
    "yahoo",
    "amazon",
    "okta",
    "outlook",
];
const SIGN_IN_CONTROLS: &[&str] = &[
    "sign in",
    "log in",
    "login",
    "sign into",
    "already registered",
    "already have an account",
    "existing user",
    "returning user",
    "returning candidate",
];
const CREATE_ACCOUNT_CONTROLS: &[&str] = &[
    "create account",
    "create an account",
    "create a profile",
    "create profile",
    "create your account",
    "register",
    "sign up",
    "new user",
    "new candidate",
    "registration",
];
const DELETE_CONTROLS: &[&str] = &["delete", "remove", "clear row"];
const ADD_CONTROLS: &[&str] = &["add"];
const UPLOAD_CONTROLS: &[&str] = &[
    "upload",
    "attach",
    "choose file",
    "select file",
    "browse",
    "replace file",
    "from device",
    "autofill with resume",
];
/// Whole labels that are never pressed and do nothing that matters.
const OTHER_EXACT: &[&str] = &["save", "close", "cancel", "help", "print", "x"];
/// Label beginnings that are never pressed.
const OTHER_PREFIX: &[&str] = &[
    "cancel",
    "save draft",
    "save as draft",
    "save for later",
    "forgot",
    "download",
    "privacy",
    "terms",
    "withdraw",
    "exit",
    "log out",
    "logout",
    "sign out",
    "back to",
    "view job",
    "search jobs",
    "use my last application",
];
const TOGGLE_EXACT: &[&str] = &[
    "show more",
    "show less",
    "expand",
    "collapse",
    "expand all",
    "collapse all",
    "edit",
    "more",
    "details",
    "view",
    "view details",
    "open",
    "show",
    "hide",
    "read more",
    "see more",
    "see all",
    "toggle",
];
const TOGGLE_PREFIX: &[&str] = &[
    "select", "choose", "show", "hide", "expand", "collapse", "edit", "view",
];
/// Declining an optional talent-network or job-alert prompt (only on a `TalentNetwork` step).
const DECLINE: &[&str] = &[
    "no thanks",
    "no thank you",
    "not now",
    "skip",
    "decline",
    "maybe later",
    "not interested",
    "no thanks continue",
];
const BACK_COMMON: &[&str] = &["back", "previous", "go back", "previous step", "prev"];
const SIGN_OUT: &[&str] = &["sign out", "log out", "logout", "sign off"];
const ALREADY_APPLIED: &[&str] = &[
    "already applied",
    "you have applied",
    "you ve applied",
    "you have already applied",
    "you ve already applied",
    "already submitted an application",
    "previously applied",
    "you have an application for this",
    "already have an application",
];
const CONFIRMATION_COMMON: &[&str] = &[
    "thank you for applying",
    "thanks for applying",
    "application submitted",
    "application received",
    "your application has been submitted",
    "your application has been received",
];
const STALE_COMMON: &[&str] = &[
    "session expired",
    "session has expired",
    "session timed out",
    "please sign in again",
    "please log in again",
];
const GATE_HEADINGS: &[&str] = &[
    "sign in",
    "log in",
    "login",
    "create account",
    "create an account",
    "create your account",
    "register",
    "welcome back",
    "enter your email",
    "verify your email",
    "verification code",
    "enter the code",
];

use StepKind as K;

/// Step headings every family shares (the profile's own come first on a tie).
const COMMON_HEADINGS: &[(&str, StepKind)] = &[
    ("personal information", K::Personal),
    ("personal details", K::Personal),
    ("contact information", K::Personal),
    ("contact details", K::Personal),
    ("contact info", K::Personal),
    ("about you", K::Personal),
    ("my information", K::Personal),
    ("your information", K::Personal),
    ("basic information", K::Personal),
    ("work experience", K::Experience),
    ("experience", K::Experience),
    ("my experience", K::Experience),
    ("employment history", K::Experience),
    ("work history", K::Experience),
    ("education", K::Education),
    ("education history", K::Education),
    ("application questions", K::Questions),
    ("screening questions", K::Questions),
    ("additional questions", K::Questions),
    ("job specific questions", K::Questions),
    ("questions", K::Questions),
    ("additional information", K::Questions),
    ("voluntary disclosures", K::Disclosures),
    ("equal employment opportunity", K::Disclosures),
    ("equal opportunity", K::Disclosures),
    ("eeo", K::Disclosures),
    ("diversity", K::Disclosures),
    ("demographic information", K::Disclosures),
    ("voluntary self identification", K::SelfIdentify),
    ("self identification", K::SelfIdentify),
    ("self identify", K::SelfIdentify),
    ("disability", K::SelfIdentify),
    ("documents", K::Documents),
    ("attachments", K::Documents),
    ("supporting documents", K::Documents),
    ("upload your resume", K::ResumeUpload),
    ("upload resume", K::ResumeUpload),
    ("select your resume", K::ResumeUpload),
    ("resume", K::ResumeUpload),
    ("review your application", K::Review),
    ("review and submit", K::Review),
    ("final review", K::Review),
    ("review", K::Review),
    ("summary", K::Review),
    ("join our talent network", K::TalentNetwork),
    ("talent network", K::TalentNetwork),
    ("talent community", K::TalentNetwork),
    ("job alerts", K::TalentNetwork),
];

// ---------------------------------------------------------------------------------------------
// Text helpers
// ---------------------------------------------------------------------------------------------

/// A label as the lexicons compare it: lower case, common accents folded, `&` read as `and`,
/// every other non-alphanumeric character a space, spaces collapsed (`Save & Continue ›` ->
/// `save and continue`).
pub fn label_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in crate::text::norm(s).chars() {
        let c = match ch {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'á' | 'à' | 'â' | 'ä' => 'a',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            c => c,
        };
        if c.is_alphanumeric() {
            out.push(c);
        } else if c == '&' {
            out.push_str(" and ");
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A lexicon entry as a key: most entries already are one (lower-case ASCII words), so the
/// normalisation is skipped for them.
fn entry_key(phrase: &str) -> std::borrow::Cow<'_, str> {
    let plain = !phrase.is_empty()
        && !phrase.starts_with(' ')
        && !phrase.ends_with(' ')
        && !phrase.contains("  ")
        && phrase
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b' ');
    if plain {
        std::borrow::Cow::Borrowed(phrase)
    } else {
        std::borrow::Cow::Owned(label_key(phrase))
    }
}

fn has_phrase(k: &str, phrase: &str) -> bool {
    let p = entry_key(phrase);
    if p.is_empty() || p.len() > k.len() {
        return false;
    }
    k == p
        || k.starts_with(&format!("{p} "))
        || k.ends_with(&format!(" {p}"))
        || k.contains(&format!(" {p} "))
}

fn starts_phrase(k: &str, phrase: &str) -> bool {
    let p = entry_key(phrase);
    !p.is_empty()
        && (k == p || (k.len() > p.len() && k.starts_with(&*p) && k.as_bytes()[p.len()] == b' '))
}

fn is_phrase(k: &str, phrase: &str) -> bool {
    let p = entry_key(phrase);
    !p.is_empty() && k == p
}

/// The label (as [`label_key`]) has a submit word: [`SUBMIT_WORDS`], [`SUBMIT_STEMS`] or the
/// profile's own.
pub fn has_submit_word(p: &PortalProfile, label: &str) -> bool {
    let k = label_key(label);
    k.split(' ')
        .any(|w| SUBMIT_WORDS.contains(&w) || SUBMIT_STEMS.iter().any(|s| w.starts_with(s)))
        || p.submit.iter().any(|s| has_phrase(&k, s))
}

fn short(s: &str, max: usize) -> String {
    let t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= max {
        t
    } else {
        let mut out: String = t.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn truthy(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "true" | "yes" | "y" | "1" | "on" | "checked" | "x"
    )
}

/// A heading as the step lexicon reads it: `Step 2 of 7: My Experience` -> `my experience`.
fn heading_key(h: &str) -> String {
    let k = label_key(h);
    let mut w: Vec<&str> = k.split(' ').filter(|x| !x.is_empty()).collect();
    if w.first() == Some(&"step") {
        w.remove(0);
        if w.first()
            .is_some_and(|x| x.chars().all(|c| c.is_ascii_digit()))
        {
            w.remove(0);
            if w.first() == Some(&"of")
                && w.get(1)
                    .is_some_and(|x| x.chars().all(|c| c.is_ascii_digit()))
            {
                w.drain(..2);
            }
        }
    }
    while w
        .first()
        .is_some_and(|x| x.chars().all(|c| c.is_ascii_digit()))
    {
        w.remove(0);
    }
    w.join(" ")
}

/// The last step of `progress`.
fn is_last(o: &StepOutline) -> bool {
    o.progress.is_some_and(|(c, t)| t > 0 && c >= t)
}

/// A credentials field: password, email, user name, or a remember-me box.
fn is_credential(f: &StepField) -> bool {
    if f.kind == StepFieldKind::Password {
        return true;
    }
    let k = label_key(&format!("{} {}", f.label, f.name));
    [
        "email",
        "e mail",
        "user name",
        "username",
        "password",
        "remember me",
        "keep me signed in",
    ]
    .iter()
    .any(|w| has_phrase(&k, w))
}

/// Fields an application step asks for (not credentials).
fn app_fields(o: &StepOutline) -> usize {
    o.fields.iter().filter(|f| !is_credential(f)).count()
}

fn texts(o: &StepOutline) -> impl Iterator<Item = &String> {
    o.headings
        .iter()
        .chain(std::iter::once(&o.title))
        .chain(o.banners.iter())
}

// ---------------------------------------------------------------------------------------------
// Classification
// ---------------------------------------------------------------------------------------------

fn heading_kind(p: &PortalProfile, h: &str) -> Option<StepKind> {
    let hk = heading_key(h);
    if hk.is_empty() {
        return None;
    }
    let mut best: Option<(usize, StepKind)> = None;
    for (e, kind) in p.step_headings.iter().chain(COMMON_HEADINGS) {
        let ek = label_key(e);
        if !ek.is_empty()
            && (hk == ek || hk.starts_with(&format!("{ek} ")))
            && best.is_none_or(|(n, _)| ek.len() > n)
        {
            best = Some((ek.len(), *kind));
        }
    }
    best.map(|(_, k)| k)
}

fn is_confirmation(p: &PortalProfile, o: &StepOutline) -> bool {
    if o.has_password {
        return false;
    }
    if is_confirmation_url(p, &o.url) {
        return true;
    }
    let required = o.fields.iter().filter(|f| f.required).count();
    required == 0
        && texts(o).any(|t| {
            let k = label_key(t);
            p.confirmation
                .iter()
                .chain(CONFIRMATION_COMMON)
                .any(|c| starts_phrase(&k, c))
        })
}

fn gate_signal(p: &PortalProfile, o: &StepOutline) -> bool {
    o.headings.iter().chain(std::iter::once(&o.title)).any(|h| {
        let k = heading_key(h);
        p.sign_in
            .iter()
            .chain(GATE_HEADINGS)
            .any(|s| starts_phrase(&k, s))
    })
}

fn control_is_gate(c: &StepControl) -> bool {
    let k = label_key(&c.label);
    sso(&k)
        || SIGN_IN_CONTROLS.iter().any(|s| has_phrase(&k, s))
        || CREATE_ACCOUNT_CONTROLS.iter().any(|s| has_phrase(&k, s))
}

fn is_entry(o: &StepOutline) -> bool {
    app_fields(o) == 0
        && !o.has_password
        && o.controls.iter().any(|c| {
            let k = label_key(&c.label);
            starts_phrase(&k, "apply") || starts_phrase(&k, "i m interested")
        })
}

/// What a step is for: the confirmation, the account gate (credentials only, or a sign-in
/// heading, with at most two other fields), the posting page, the profile's step headings and
/// the shared ones (the first heading that matches; the step's own title should come first in
/// `headings`), a page of file inputs, else `Unknown`.
pub fn classify_step(p: &PortalProfile, o: &StepOutline) -> StepKind {
    if is_confirmation(p, o) {
        return StepKind::Confirmation;
    }
    let others = app_fields(o);
    let creds_only = !o.fields.is_empty() && o.fields.iter().all(is_credential);
    let gate_controls = o.controls.iter().any(|c| c.in_form && control_is_gate(c));
    if others <= 2
        && (o.has_password
            || gate_signal(p, o)
            || creds_only
            || (o.fields.is_empty() && gate_controls))
    {
        return StepKind::AccountGate;
    }
    if is_entry(o) {
        return StepKind::Entry;
    }
    for h in o.headings.iter().chain(std::iter::once(&o.title)) {
        if let Some(k) = heading_kind(p, h) {
            // A sign-in heading over a long form is a registration merged with the
            // application: its fields are filled first.
            return if k == StepKind::AccountGate {
                StepKind::Personal
            } else {
                k
            };
        }
    }
    if !o.fields.is_empty() && o.fields.iter().all(|f| f.kind == StepFieldKind::File) {
        return StepKind::ResumeUpload;
    }
    StepKind::Unknown
}

fn sso(k: &str) -> bool {
    let provider = SSO_PROVIDERS.iter().any(|p| has_phrase(k, p));
    provider
        && (has_phrase(k, "with")
            || has_phrase(k, "sign")
            || has_phrase(k, "log")
            || has_phrase(k, "continue")
            || has_phrase(k, "connect")
            || SSO_PROVIDERS.iter().any(|p| is_phrase(k, p)))
}

/// A step on which an `Advance` control may exist at all.
fn can_advance(step: StepKind, o: &StepOutline) -> bool {
    !matches!(
        step,
        StepKind::Unknown
            | StepKind::Review
            | StepKind::Confirmation
            | StepKind::AccountGate
            | StepKind::Entry
    ) && !is_last(o)
}

/// What one control does on this step. In order: an empty label is `Submit`; SSO, sign-in and
/// create-account controls; **any submit word makes it `Submit`**; the repeaters' add and
/// delete controls; upload, back, harmless and toggle controls; then `Advance` only on the
/// positive match of the module rules; everything else `Submit`.
pub fn classify_control(
    p: &PortalProfile,
    step: StepKind,
    o: &StepOutline,
    c: &StepControl,
) -> ControlRole {
    let k = label_key(&c.label);
    if sso(&k) {
        return ControlRole::Sso;
    }
    if SIGN_IN_CONTROLS.iter().any(|s| has_phrase(&k, s)) {
        return ControlRole::SignIn;
    }
    if CREATE_ACCOUNT_CONTROLS.iter().any(|s| has_phrase(&k, s)) {
        return ControlRole::CreateAccount;
    }
    if has_submit_word(p, &c.label) {
        return ControlRole::Submit;
    }
    if !c.field_ref.is_empty() {
        if o.repeaters
            .iter()
            .any(|r| r.add_ref.as_deref() == Some(c.field_ref.as_str()))
        {
            return ControlRole::AddRow;
        }
        if o.repeaters
            .iter()
            .any(|r| r.delete_refs.iter().any(|d| d == &c.field_ref))
        {
            return ControlRole::DeleteRow;
        }
    }
    if k.is_empty() {
        return ControlRole::Submit;
    }
    if DELETE_CONTROLS.iter().any(|s| starts_phrase(&k, s)) {
        return ControlRole::DeleteRow;
    }
    if ADD_CONTROLS.iter().any(|s| starts_phrase(&k, s)) {
        return ControlRole::AddRow;
    }
    if UPLOAD_CONTROLS.iter().any(|s| starts_phrase(&k, s)) {
        return ControlRole::Upload;
    }
    if p.back.iter().chain(BACK_COMMON).any(|b| is_phrase(&k, b)) {
        return ControlRole::Back;
    }
    if OTHER_EXACT.iter().any(|s| is_phrase(&k, s))
        || OTHER_PREFIX.iter().any(|s| starts_phrase(&k, s))
    {
        return ControlRole::Other;
    }
    if TOGGLE_EXACT.iter().any(|s| is_phrase(&k, s))
        || TOGGLE_PREFIX.iter().any(|s| starts_phrase(&k, s))
    {
        return ControlRole::Toggle;
    }
    if c.in_form && can_advance(step, o) {
        if p.advance.iter().any(|a| is_phrase(&k, a)) {
            return ControlRole::Advance;
        }
        if step == StepKind::TalentNetwork && DECLINE.iter().any(|a| is_phrase(&k, a)) {
            return ControlRole::Advance;
        }
    }
    ControlRole::Submit
}

/// Whether the page shows a signed-in session: `Stale` on the profile's stale signals, then
/// `SignedOut` on the account gate or a password field, `SignedIn` on a sign-out control or a
/// known application step of a family with accounts, else `Unknown`.
pub fn session_state(p: &PortalProfile, o: &StepOutline) -> SessionState {
    let stale = texts(o).chain(o.errors.iter()).any(|t| {
        let k = label_key(t);
        p.stale
            .iter()
            .chain(STALE_COMMON)
            .any(|s| has_phrase(&k, s))
    });
    if stale {
        return SessionState::Stale;
    }
    let kind = classify_step(p, o);
    if kind == StepKind::AccountGate || o.has_password {
        return SessionState::SignedOut;
    }
    if o.controls.iter().any(|c| {
        SIGN_OUT
            .iter()
            .any(|s| starts_phrase(&label_key(&c.label), s))
    }) {
        return SessionState::SignedIn;
    }
    let application_step = matches!(
        kind,
        StepKind::ResumeUpload
            | StepKind::Personal
            | StepKind::Experience
            | StepKind::Education
            | StepKind::Questions
            | StepKind::Disclosures
            | StepKind::SelfIdentify
            | StepKind::Documents
            | StepKind::Review
    );
    if application_step && !p.sign_in.is_empty() {
        return SessionState::SignedIn;
    }
    SessionState::Unknown
}

/// The site says this requisition was already applied to: the text that says so.
fn already_applied(o: &StepOutline) -> Option<String> {
    texts(o).chain(o.errors.iter()).find_map(|t| {
        let k = label_key(t);
        ALREADY_APPLIED
            .iter()
            .any(|s| has_phrase(&k, s))
            .then(|| short(t, 160))
    })
}

// ---------------------------------------------------------------------------------------------
// Applications list
// ---------------------------------------------------------------------------------------------

fn is_date_token(s: &str) -> bool {
    let b: Vec<char> = s.chars().collect();
    let digits = b.iter().filter(|c| c.is_ascii_digit()).count();
    let seps = b.iter().filter(|c| matches!(c, '-' | '/' | '.')).count();
    seps == 2 && digits + seps == b.len() && digits >= 4
}

/// A requisition id as a whole token: 3 to 24 characters of letters, digits, `-` and `_`, with
/// at least three digits, not a date and not a bare year.
fn is_req_token(s: &str) -> bool {
    let t = s
        .trim()
        .trim_matches(|c: char| matches!(c, '(' | ')' | '#' | ':' | ','));
    let n = t.chars().count();
    let digits = t.chars().filter(char::is_ascii_digit).count();
    let year = n == 4 && digits == 4 && t.parse::<u32>().is_ok_and(|y| (1990..=2100).contains(&y));
    (3..=24).contains(&n)
        && digits >= 3
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !is_date_token(t)
        && !year
}

fn clean_req(s: &str) -> String {
    s.trim()
        .trim_matches(|c: char| matches!(c, '(' | ')' | '#' | ':' | ','))
        .to_string()
}

/// Two requisition ids name the same posting: equal letters and digits ignoring case and
/// punctuation, or the same digit run of four or more (`R-10422` and `10422`). Generous on
/// purpose: a false match stops a duplicate.
pub fn req_matches(a: &str, b: &str) -> bool {
    let canon = |s: &str| -> String {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    let digits = |s: &str| -> String { s.chars().filter(char::is_ascii_digit).collect() };
    let (ca, cb) = (canon(a), canon(b));
    if ca.is_empty() || cb.is_empty() {
        return false;
    }
    ca == cb || {
        let (da, db) = (digits(a), digits(b));
        da.len() >= 4 && da == db
    }
}

fn hint_in(p: &PortalProfile, line: &str) -> Option<String> {
    let k = label_key(line);
    let mut best: Option<&str> = None;
    for h in p.applied_row_hints {
        if has_phrase(&k, h) && best.is_none_or(|b| h.len() > b.len()) {
            best = Some(h);
        }
    }
    let h = best?;
    // The status as written on the page, when the words appear in order.
    let lower = line.to_lowercase();
    match lower.find(h) {
        Some(i) => line.get(i..i + h.len()).map(str::to_string),
        None => Some(h.to_string()),
    }
}

/// The rows of a site's applications list page, by requisition id. Each row is one line of
/// `headings` or `banners` (`R-10422 · Platform Engineer · Submitted`): a line needs a
/// requisition-like token and one of the profile's row hints. Lines split on `·`, `|`, `•` or
/// tabs keep the other parts as the title.
pub fn applied_rows(p: &PortalProfile, o: &StepOutline) -> Vec<AppliedRow> {
    let mut rows: Vec<AppliedRow> = Vec::new();
    for line in o.headings.iter().chain(o.banners.iter()) {
        if line.chars().count() > 600 {
            continue;
        }
        let parts: Vec<&str> = line
            .split(['·', '|', '•', '\t'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let row = if parts.len() >= 2 {
            let Some(ri) = parts.iter().position(|s| is_req_token(s)) else {
                continue;
            };
            let Some(si) = parts
                .iter()
                .enumerate()
                .position(|(i, s)| i != ri && hint_in(p, s).is_some())
            else {
                continue;
            };
            let title = parts
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != ri && *i != si)
                .map(|(_, s)| *s)
                .collect::<Vec<_>>()
                .join(" · ");
            AppliedRow {
                req_id: clean_req(parts[ri]),
                title,
                status: parts[si].to_string(),
            }
        } else {
            let Some(req) = line.split_whitespace().find(|w| is_req_token(w)) else {
                continue;
            };
            let Some(status) = hint_in(p, line) else {
                continue;
            };
            AppliedRow {
                req_id: clean_req(req),
                title: String::new(),
                status,
            }
        };
        if !rows.iter().any(|r| req_matches(&r.req_id, &row.req_id)) {
            rows.push(row);
        }
    }
    rows
}

// ---------------------------------------------------------------------------------------------
// Signature
// ---------------------------------------------------------------------------------------------

/// A short, stable signature of a step (its headings, progress and field set: labels, kinds
/// and repeater rows; never values, errors or the busy flag), for the "same step three times"
/// rule. 16 hex characters.
pub fn step_signature(o: &StepOutline) -> String {
    let mut fields: Vec<String> = o
        .fields
        .iter()
        .map(|f| {
            format!(
                "{}|{:?}|{}|{}",
                label_key(&f.label),
                f.kind,
                f.repeater.as_deref().unwrap_or_default(),
                f.row.map(|r| r.to_string()).unwrap_or_default()
            )
        })
        .collect();
    fields.sort();
    let heads: Vec<String> = o.headings.iter().map(|h| heading_key(h)).collect();
    let canon = format!(
        "h:{}\np:{:?}\nf:{}\npw:{}",
        heads.join("/"),
        o.progress,
        fields.join("/"),
        o.has_password
    );
    let digest = Sha256::digest(canon.as_bytes());
    hex::encode(digest)[..16].to_string()
}

// ---------------------------------------------------------------------------------------------
// decide
// ---------------------------------------------------------------------------------------------

fn tenant_name(state: &WizardState) -> String {
    if state.tenant.trim().is_empty() {
        "this company site".to_string()
    } else {
        short(&state.tenant, 60)
    }
}

/// The plan row for a step field: by ref, else (outside repeaters) by normalized label.
fn row_for<'a>(plan: &'a FillPlan, f: &StepField) -> Option<&'a FillRow> {
    if let Some(r) = plan
        .rows
        .iter()
        .find(|r| !f.field_ref.is_empty() && r.id == f.field_ref)
    {
        return Some(r);
    }
    if f.repeater.is_some() {
        return None;
    }
    let key = crate::answers::normalize_question(&f.label);
    if key.is_empty() {
        return None;
    }
    let mut it = plan
        .rows
        .iter()
        .filter(|r| crate::answers::normalize_question(&r.label) == key);
    let first = it.next()?;
    // Two rows with one label: not ours to pick.
    it.next().is_none().then_some(first)
}

fn is_cover_row(r: &FillRow, f: &StepField) -> bool {
    let k = label_key(&format!("{} {}", r.label, f.label));
    has_phrase(&k, "cover") || r.id.contains("cover")
}

/// The value a field should hold, when the plan has one to place.
fn wanted(r: &FillRow, f: &StepField) -> Option<String> {
    match r.state {
        RowState::Ready | RowState::Review => {}
        _ => return None,
    }
    if r.value == LEFT_UNTICKED {
        // Optional opt-ins stay unticked; one that arrives ticked is unticked.
        return (f.kind == StepFieldKind::Checkbox && truthy(&f.value)).then(|| "false".into());
    }
    if r.value == CONSENT_TICKED {
        return Some("true".into());
    }
    // A self-rating the site already shows is kept when the rule says so.
    if r.note.as_deref() == Some(KEEP_IF_PREFILLED)
        && !f.value.trim().is_empty()
        && (f.options.is_empty()
            || f.options
                .iter()
                .any(|o| o.trim().eq_ignore_ascii_case(f.value.trim())))
    {
        return None;
    }
    let v = r.value.trim();
    (!v.is_empty()).then(|| v.to_string())
}

fn same_value(f: &StepField, v: &str) -> bool {
    if f.kind == StepFieldKind::Checkbox && f.options.is_empty() {
        return truthy(&f.value) == truthy(v);
    }
    let a = f.value.split_whitespace().collect::<Vec<_>>().join(" ");
    let b = v.split_whitespace().collect::<Vec<_>>().join(" ");
    a.eq_ignore_ascii_case(&b)
}

fn resume_trigger(kind: StepKind, f: &StepField) -> bool {
    let k = label_key(&format!("{} {}", f.label, f.group));
    matches!(kind, StepKind::ResumeUpload | StepKind::Experience)
        || has_phrase(&k, "autofill")
        || has_phrase(&k, "parse")
}

/// The actions that bring the step's fields to the plan: sets for values that differ, uploads
/// into empty file inputs, unticking pre-ticked opt-ins. Password fields are never touched; on
/// a restored draft the résumé is never uploaded where it would re-run the parser.
fn fill_actions(
    o: &StepOutline,
    plan: &FillPlan,
    state: &WizardState,
    kind: StepKind,
) -> Vec<FieldAction> {
    let mut out = Vec::new();
    for f in &o.fields {
        if f.kind == StepFieldKind::Password || f.field_ref.is_empty() {
            continue;
        }
        let Some(r) = row_for(plan, f) else {
            continue;
        };
        if f.kind == StepFieldKind::File {
            let ready = matches!(r.state, RowState::Ready | RowState::Review)
                && r.section == FillSection::Documents
                && !r.value.trim().is_empty();
            if !ready || !f.value.trim().is_empty() {
                continue;
            }
            let file = if is_cover_row(r, f) {
                UploadFile::CoverLetter
            } else {
                UploadFile::Resume
            };
            if file == UploadFile::Resume && state.restored_draft && resume_trigger(kind, f) {
                continue;
            }
            out.push(FieldAction::Upload {
                field_ref: f.field_ref.clone(),
                file,
            });
            continue;
        }
        if let Some(v) = wanted(r, f)
            && !same_value(f, &v)
        {
            out.push(FieldAction::Set {
                field_ref: f.field_ref.clone(),
                value: v,
            });
        }
    }
    out
}

/// What is still missing on the step once everything placeable is placed.
enum Missing {
    Consent(String),
    Question(String),
    Agent(Vec<String>),
    File(String),
}

fn missing(
    o: &StepOutline,
    plan: &FillPlan,
    state: &WizardState,
    kind: StepKind,
) -> Option<Missing> {
    let mut agent = Vec::new();
    for f in &o.fields {
        let empty = f.value.trim().is_empty()
            || (f.kind == StepFieldKind::Checkbox && f.options.is_empty() && !truthy(&f.value));
        if !f.required || !empty || f.kind == StepFieldKind::Password || f.repeater.is_some() {
            continue;
        }
        let label = if f.label.trim().is_empty() {
            f.name.clone()
        } else {
            f.label.clone()
        };
        match row_for(plan, f) {
            None if f.kind == StepFieldKind::File => {
                return Some(Missing::File(short(&label, 120)));
            }
            None => agent.push(f.field_ref.clone()),
            Some(r) => match r.state {
                RowState::Consent => return Some(Missing::Consent(short(&label, 140))),
                RowState::NeedsYou | RowState::Blank => {
                    return Some(Missing::Question(short(&label, 140)));
                }
                RowState::Ready | RowState::Review => {
                    if f.kind == StepFieldKind::File
                        && state.restored_draft
                        && resume_trigger(kind, f)
                    {
                        return Some(Missing::File(short(&label, 120)));
                    }
                }
            },
        }
    }
    (!agent.is_empty()).then_some(Missing::Agent(agent))
}

fn need(kind: NeedKind, prompt: impl Into<String>) -> Decision {
    Decision::NeedUser {
        kind,
        prompt: short(&prompt.into(), 160),
    }
}

/// What to do next on this step. In order:
///
/// 1. the confirmation -> `Confirmed`; an "already applied" notice -> `AlreadyApplied`;
/// 2. a stale session -> one `Reload`, then `NeedUser(SignIn)`; a CAPTCHA -> `NeedUser(Captcha)`;
/// 3. the same step arrived on three times -> `Stuck`;
/// 4. the account gate -> `NeedUser(SignIn)`; the posting page -> `NeedUser(StepHelp)`;
/// 5. a busy step -> `Fill(vec![])` (wait, read again);
/// 6. errors right after an advance from this step -> one `Correct`, then `Stuck`;
/// 7. anything the plan can place -> `Fill`;
/// 8. a required field still missing -> `NeedUser(Consent)`, `NeedUser(Question)`, `AskAgent`
///    (no plan row) or `NeedUser(StepHelp)` (a file);
/// 9. a password on the step (registration merged with the application) -> `NeedUser(SignIn)`:
///    the user types it and presses the button;
/// 10. an outline that is not fresh (`reread_needed`) -> `Fill(vec![])`; errors -> `StepHelp`;
/// 11. `Review` or the last step -> `ReadyForSubmit` with its in-form `Submit` control;
/// 12. one `Advance` control -> `Advance` (`NeedUser(StepHelp)` when the site is not trusted to
///     continue by itself); none -> `NeedUser(StepHelp)`.
pub fn decide(
    p: &PortalProfile,
    state: &WizardState,
    o: &StepOutline,
    plan: &FillPlan,
    trust: TenantTrust,
) -> Decision {
    let kind = classify_step(p, o);
    let sig = step_signature(o);
    let tenant = tenant_name(state);

    if kind == StepKind::Confirmation {
        let headline = o
            .headings
            .iter()
            .chain(o.banners.iter())
            .chain(std::iter::once(&o.title))
            .find(|h| !h.trim().is_empty())
            .map(|h| short(h, 160))
            .unwrap_or_default();
        return Decision::Confirmed { headline };
    }
    if let Some(evidence) = already_applied(o) {
        return Decision::AlreadyApplied { evidence };
    }
    let seen = state.signatures.iter().filter(|s| **s == sig).count();
    if session_state(p, o) == SessionState::Stale {
        return if seen >= 2 {
            need(
                NeedKind::SignIn,
                format!("Sign in again to {tenant}: the session expired."),
            )
        } else {
            Decision::Reload
        };
    }
    if o.captcha {
        return need(
            NeedKind::Captcha,
            format!("{tenant} shows a CAPTCHA. Take over the tab and solve it."),
        );
    }
    if seen >= 3 {
        return Decision::Stuck {
            reason: "The same step came back three times.".into(),
        };
    }
    match kind {
        StepKind::AccountGate => {
            let controls: Vec<ControlRole> = o
                .controls
                .iter()
                .map(|c| classify_control(p, kind, o, c))
                .collect();
            let code = o.headings.iter().chain(std::iter::once(&o.title)).any(|h| {
                let k = label_key(h);
                has_phrase(&k, "code") || has_phrase(&k, "verification") || has_phrase(&k, "verify")
            });
            let prompt = if code {
                format!("Enter the code {tenant} sent you.")
            } else if controls.contains(&ControlRole::SignIn) || o.has_password {
                format!("Sign in to {tenant}, or create your account there.")
            } else if controls.contains(&ControlRole::CreateAccount) {
                format!("Create your account on {tenant}.")
            } else {
                format!("Sign in to {tenant}.")
            };
            return need(NeedKind::SignIn, prompt);
        }
        StepKind::Entry => {
            return need(
                NeedKind::StepHelp,
                "Press Apply on the posting to open the application.",
            );
        }
        _ => {}
    }
    if o.busy {
        return Decision::Fill(Vec::new());
    }

    let after_advance = state.advanced_from.as_deref() == Some(sig.as_str());
    if after_advance && !o.errors.is_empty() {
        if state.corrected {
            return Decision::Stuck {
                reason: short(
                    &format!(
                        "The step still shows an error after one corrective pass: {}",
                        o.errors[0]
                    ),
                    200,
                ),
            };
        }
        let acts = fill_actions(o, plan, state, kind);
        if !acts.is_empty() {
            return Decision::Correct(acts);
        }
    }

    let acts = fill_actions(o, plan, state, kind);
    if !acts.is_empty() {
        return Decision::Fill(acts);
    }
    match missing(o, plan, state, kind) {
        Some(Missing::Consent(label)) => return need(NeedKind::Consent, label),
        Some(Missing::Question(label)) => return need(NeedKind::Question, label),
        Some(Missing::Agent(fields)) => return Decision::AskAgent { fields },
        Some(Missing::File(label)) => {
            return need(
                NeedKind::StepHelp,
                format!("Attach the file for \"{label}\" yourself, then press the step's button."),
            );
        }
        None => {}
    }

    let roles: Vec<(ControlRole, &StepControl)> = o
        .controls
        .iter()
        .map(|c| (classify_control(p, kind, o, c), c))
        .collect();

    if o.has_password {
        let button = roles
            .iter()
            .find(|(r, c)| {
                c.in_form
                    && matches!(
                        r,
                        ControlRole::CreateAccount
                            | ControlRole::SignIn
                            | ControlRole::Submit
                            | ControlRole::Advance
                    )
            })
            .map(|(_, c)| short(&c.label, 60))
            .unwrap_or_else(|| "the step's button".into());
        return need(
            NeedKind::SignIn,
            format!("Type your password on {tenant}, then press {button}."),
        );
    }
    if state.reread_needed {
        return Decision::Fill(Vec::new());
    }
    let final_step = kind == StepKind::Review || is_last(o);
    // Errors that no fill can fix are the user's. Right after the corrective pass the old
    // messages may still show until the step is sent again, so one more advance is allowed;
    // the final step is never ready with an error showing.
    if !o.errors.is_empty() && (!state.corrected || final_step) {
        return need(
            NeedKind::StepHelp,
            format!("The site shows an error on this step: {}", o.errors[0]),
        );
    }

    if final_step {
        let submits: Vec<&StepControl> = roles
            .iter()
            .filter(|(r, c)| *r == ControlRole::Submit && c.in_form && c.enabled)
            .map(|(_, c)| *c)
            .collect();
        let pick = submits
            .iter()
            .find(|c| {
                label_key(&c.label)
                    .split(' ')
                    .any(|w| w.starts_with("submit"))
            })
            .or_else(|| submits.iter().find(|c| has_submit_word(p, &c.label)))
            .or_else(|| (submits.len() == 1).then(|| &submits[0]));
        return match pick {
            Some(c) => Decision::ReadyForSubmit {
                control_ref: c.field_ref.clone(),
            },
            None => need(
                NeedKind::StepHelp,
                "This is the last step, but its submit button is not clear. Check it and submit it yourself.",
            ),
        };
    }

    let advance = roles
        .iter()
        .find(|(r, c)| *r == ControlRole::Advance && c.enabled && c.in_form)
        .map(|(_, c)| *c);
    match advance {
        // Round 8: never where the final submit has no pattern of its own (a step allowance
        // around this press could pass it as a step save): the user presses it.
        Some(c) if kind != StepKind::Unknown && trust.auto_advance && p.host_steps_allowed() => {
            Decision::Advance {
                control_ref: c.field_ref.clone(),
            }
        }
        Some(c) => need(
            NeedKind::StepHelp,
            format!("Check this step, then press {}.", short(&c.label, 60)),
        ),
        None if kind == StepKind::Unknown => need(
            NeedKind::StepHelp,
            "Nostavio does not know this step. Finish it and press its button yourself.",
        ),
        None => need(
            NeedKind::StepHelp,
            "Nostavio does not recognise this step's button. Press it yourself.",
        ),
    }
}

// ---------------------------------------------------------------------------------------------
// Repeaters
// ---------------------------------------------------------------------------------------------

/// Which part of a row a field holds, by its label.
fn row_part(kind: RowKind, label: &str) -> Option<&'static str> {
    let k = label_key(label);
    let any = |ws: &[&str]| ws.iter().any(|w| has_phrase(&k, w));
    match kind {
        RowKind::Experience => {
            if any(&[
                "description",
                "responsibilities",
                "role description",
                "summary",
            ]) {
                Some("extra")
            } else if any(&["company", "employer", "organization", "organisation"]) {
                Some("org")
            } else if any(&["job title", "title", "position", "role"]) {
                Some("title")
            } else if any(&["location", "city"]) {
                Some("location")
            } else if any(&["from", "start", "start date"]) {
                Some("start")
            } else if any(&["to", "end", "end date"]) {
                Some("end")
            } else {
                None
            }
        }
        RowKind::Education => {
            if any(&[
                "field of study",
                "major",
                "discipline",
                "area of study",
                "field",
            ]) {
                Some("extra")
            } else if any(&["school", "university", "institution", "college"]) {
                Some("org")
            } else if any(&["degree", "qualification"]) {
                Some("title")
            } else if any(&["location", "city", "country"]) {
                Some("location")
            } else if any(&["from", "start"]) {
                Some("start")
            } else if any(&["to", "end", "graduation"]) {
                Some("end")
            } else {
                None
            }
        }
    }
}

/// The rows of one repeater as the page shows them.
pub fn parsed_rows(o: &StepOutline, repeater: &Repeater) -> Vec<RowFields> {
    let Some(kind) = row_kind(repeater.kind) else {
        return Vec::new();
    };
    let mut by_row: BTreeMap<u16, RowFields> = BTreeMap::new();
    for f in o
        .fields
        .iter()
        .filter(|f| f.repeater.as_deref() == Some(repeater.id.as_str()))
    {
        let Some(row) = f.row else { continue };
        let entry = by_row.entry(row).or_insert_with(|| RowFields {
            row,
            ..RowFields::default()
        });
        let v = f.value.trim().to_string();
        match row_part(kind, &f.label) {
            Some("title") => entry.title = v,
            Some("org") => entry.org = v,
            Some("location") => entry.location = v,
            Some("start") => entry.start = v,
            Some("end") => entry.end = v,
            Some("extra") => entry.extra = v,
            _ => {}
        }
    }
    by_row.into_values().collect()
}

/// Language rows: row `i` holds the user's `i`th language, its spoken and written levels each
/// chosen by the option's text; a missing row is added (one click). A level no option names is
/// left for the user.
fn language_actions(
    o: &StepOutline,
    rep: &Repeater,
    identity: &Identity,
    out: &mut Vec<FieldAction>,
    structural: &mut Option<FieldAction>,
) {
    use crate::answer_rules::{first_offered, language_level_option};
    let level_word = |l: crate::types::LanguageLevel| {
        use crate::types::LanguageLevel as L;
        match l {
            L::None => "None",
            L::Basic => "Basic",
            L::Conversational => "Conversational",
            L::Fluent => "Fluent",
            L::Native => "Native",
        }
        .to_string()
    };
    for (i, lang) in identity.languages.iter().enumerate() {
        let Ok(row) = u16::try_from(i) else { break };
        let fields: Vec<&StepField> = o
            .fields
            .iter()
            .filter(|f| f.repeater.as_deref() == Some(rep.id.as_str()) && f.row == Some(row))
            .collect();
        if fields.is_empty() {
            if structural.is_none()
                && let Some(r) = rep.add_ref.as_ref().filter(|r| !r.is_empty())
            {
                *structural = Some(FieldAction::Click {
                    field_ref: r.clone(),
                });
            }
            break;
        }
        for f in fields {
            let k = label_key(&f.label);
            let any = |ws: &[&str]| ws.iter().any(|w| has_phrase(&k, w));
            let level = if any(&["spoken", "speaking", "oral"]) {
                Some(lang.spoken)
            } else if any(&["written", "writing", "reading"]) {
                Some(lang.written)
            } else {
                None
            };
            let want = match level {
                Some(l) if f.options.is_empty() => Some(level_word(l)),
                Some(l) => language_level_option(l, &f.options),
                None if any(&["language"]) => {
                    if f.options.is_empty() {
                        Some(lang.language.clone())
                    } else {
                        first_offered(std::slice::from_ref(&lang.language), &f.options)
                    }
                }
                None => None,
            };
            if let Some(v) = want
                && !same_value(f, &v)
            {
                out.push(FieldAction::Set {
                    field_ref: f.field_ref.clone(),
                    value: v,
                });
            }
        }
    }
}

fn row_kind(k: RepeaterKind) -> Option<RowKind> {
    match k {
        RepeaterKind::Experience => Some(RowKind::Experience),
        RepeaterKind::Education => Some(RowKind::Education),
        _ => None,
    }
}

/// The actions that make a step's work-history and education repeaters hold the user's real
/// rows ([`reconcile_rows`]): fixes become `Set`s on the row's fields, an invented row a
/// `Click` on its delete control (or, with none, clearing its fields), a missing real row a
/// `Click` on the repeater's add control. At most one delete or add click per call, always
/// last, because rows move after one: apply, read the step again, call again. Empty when the
/// rows already match.
///
/// A fix on a choice list (a `Degree` select) carries the real row's text as is, which may be
/// none of the list's options: the caller fits it to an option or asks the user, and never
/// forces it (the host's `run::wizard::fit_actions`; pinned by `rules_answers.rs`).
pub fn repeater_actions(o: &StepOutline, identity: &Identity) -> Vec<FieldAction> {
    let mut out = Vec::new();
    let mut structural: Option<FieldAction> = None;
    for rep in &o.repeaters {
        if rep.kind == RepeaterKind::Language {
            language_actions(o, rep, identity, &mut out, &mut structural);
            continue;
        }
        let Some(kind) = row_kind(rep.kind) else {
            continue;
        };
        let parsed = parsed_rows(o, rep);
        let real = real_rows(identity, kind);
        let field = |row: u16, part: &str| {
            o.fields.iter().find(|f| {
                f.repeater.as_deref() == Some(rep.id.as_str())
                    && f.row == Some(row)
                    && row_part(kind, &f.label) == Some(part)
            })
        };
        for a in reconcile_rows(kind, &parsed, &real) {
            match a {
                RowAction::Keep { .. } => {}
                RowAction::Fix { row, set } => {
                    for (part, value) in set {
                        if let Some(f) = field(row, &part)
                            && !same_value(f, &value)
                        {
                            out.push(FieldAction::Set {
                                field_ref: f.field_ref.clone(),
                                value,
                            });
                        }
                    }
                }
                RowAction::Delete { row } => {
                    match rep
                        .delete_refs
                        .get(usize::from(row))
                        .filter(|r| !r.is_empty())
                    {
                        Some(r) => {
                            if structural.is_none() {
                                structural = Some(FieldAction::Click {
                                    field_ref: r.clone(),
                                });
                            }
                        }
                        None => {
                            for f in o.fields.iter().filter(|f| {
                                f.repeater.as_deref() == Some(rep.id.as_str())
                                    && f.row == Some(row)
                                    && !f.value.trim().is_empty()
                            }) {
                                out.push(FieldAction::Set {
                                    field_ref: f.field_ref.clone(),
                                    value: String::new(),
                                });
                            }
                        }
                    }
                }
                RowAction::Add { .. } => {
                    if structural.is_none()
                        && let Some(r) = rep.add_ref.as_ref().filter(|r| !r.is_empty())
                    {
                        structural = Some(FieldAction::Click {
                            field_ref: r.clone(),
                        });
                    }
                }
            }
        }
    }
    out.extend(structural);
    out
}
