//! Applications, the things that need the user, batch grants, proof, usage, devices.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Answer, Coverage, KeywordOverlay, PostingKey, TailorStep, Timestamp};
use crate::flow::Effect;
use crate::wizard::StepKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AppStatus {
    /// Waiting in the queue (hollow dot).
    #[default]
    Queued,
    /// The run loop is on it (cobalt dot).
    Working,
    /// At least one open `Need` (citron pill).
    NeedsYou,
    /// Filled; waiting for submit approval (cobalt outline).
    ReadyToSubmit,
    /// The submit request is allowed and in flight.
    Submitting,
    /// Confirmed by the site's own signal (ink check).
    Submitted,
    /// A submit intent exists without proof (`CHECK SUBMISSION`). Never retried by itself.
    Uncertain,
    /// Stopped by the user or an error (muted, with `stop_reason`).
    Stopped,
}

impl AppStatus {
    pub const ALL: [AppStatus; 8] = [
        AppStatus::Queued,
        AppStatus::Working,
        AppStatus::NeedsYou,
        AppStatus::ReadyToSubmit,
        AppStatus::Submitting,
        AppStatus::Submitted,
        AppStatus::Uncertain,
        AppStatus::Stopped,
    ];

    /// Mono label: `QUEUED`, `NEEDS YOU`, `CHECK SUBMISSION`...
    pub fn label(self) -> &'static str {
        match self {
            AppStatus::Queued => "QUEUED",
            AppStatus::Working => "WORKING",
            AppStatus::NeedsYou => "NEEDS YOU",
            AppStatus::ReadyToSubmit => "READY TO SUBMIT",
            AppStatus::Submitting => "SUBMITTING",
            AppStatus::Submitted => "SUBMITTED",
            AppStatus::Uncertain => "CHECK SUBMISSION",
            AppStatus::Stopped => "STOPPED",
        }
    }

    /// No further automatic work happens in this state.
    pub fn is_terminal(self) -> bool {
        matches!(self, AppStatus::Submitted | AppStatus::Stopped)
    }
}

/// The four stages shown as `READ ✓ TAILOR ✓ FILL ● SUBMIT ○`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    #[default]
    Read,
    Tailor,
    Fill,
    Submit,
}

impl Stage {
    pub const ALL: [Stage; 4] = [Stage::Read, Stage::Tailor, Stage::Fill, Stage::Submit];

    pub fn label(self) -> &'static str {
        match self {
            Stage::Read => "READ",
            Stage::Tailor => "TAILOR",
            Stage::Fill => "FILL",
            Stage::Submit => "SUBMIT",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum NeedKind {
    /// A fact or answer is missing.
    #[default]
    Question,
    /// A new résumé version (steps 2 to 4) needs one approval.
    ApproveVersion,
    /// The final submit action needs approval.
    ApproveSubmit,
    /// The site shows a CAPTCHA: take over the tab.
    Captcha,
    /// The site wants a sign-in: take over the tab.
    SignIn,
    /// A system dialog only the host PC can answer.
    SystemDialog,
    /// The application passed the usage budget.
    Budget,
    /// A consent box that needs an explicit yes.
    Consent,
    /// A form Nostavio does not submit itself (no known filler): take over the tab, check it
    /// and press the form's own submit button. Answering it (any value) clears it; the host
    /// watches for the site's confirmation either way.
    SubmitYourself,
    /// A wizard step the host may not finish by itself (an unknown step, or a site not yet
    /// switched to `Continue by itself`): the user finishes the step and presses its button, or
    /// takes over the tab. Answering it (any value) returns to the fill, which re-reads the
    /// step the tab is on.
    StepHelp,
}

/// Something only the user can do, raised by the run loop.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Need {
    pub id: String,
    pub kind: NeedKind,
    /// One line, e.g. `Earliest start date?`.
    pub prompt: String,
    /// The form label it came from, when it is a field.
    pub field_label: Option<String>,
    pub options: Vec<String>,
    pub created: Timestamp,
    /// The version to approve (`ApproveVersion` only).
    #[serde(default)]
    pub version_id: Option<String>,
    /// The form will not submit without it (`Consent` only). Skipping a required consent stops
    /// the application.
    #[serde(default)]
    pub required: bool,
    /// Round 7 (`Question` only): the pre-filled answer, when the app has one to offer (a close
    /// saved answer, the user's own preference); always one of `options` when there are any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub suggestion: Option<String>,
    /// Round 7 (`Question` only): where the answer is remembered when `Remember this` stays on
    /// (`direct::remember_scope`: a fact about the person everywhere, a question naming the
    /// employer or the role for that employer, a work-authorization answer for its country).
    /// `None`: the window's own default (on, every application).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub remember: Option<super::AnswerScope>,
}

/// Why an application stopped, when it is a reason the window shows in its own way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StopCode {
    /// The company site's applications list already has this requisition.
    AlreadyApplied,
    /// The board no longer lists the posting.
    PostingClosed,
}

/// Where a multi-step application stands (`STEP 3 OF 7`). Set by `AppEvent::StepReached` when
/// the driver reaches a step, and by `AppEvent::StepFilled` when it finishes one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WizardProgress {
    /// 1-based.
    pub step: u8,
    /// Total steps when the site says.
    pub of: Option<u8>,
    pub kind: StepKind,
    /// The step's heading as the site writes it (`My Experience`).
    pub label: String,
    /// The company site (`portal::tenant_of`).
    pub tenant: String,
    /// The step's own button to go on, as the site writes it (`Save and Continue`); empty when
    /// the step shows none the host recognises (a review's submit is never named here).
    #[serde(default)]
    pub press: String,
}

/// What told the host a submission went through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ConfirmSignal {
    /// The confirmation page's words (every proof before round 3).
    #[default]
    Page,
    /// The confirmation URL shape.
    Url,
    /// The requisition appeared in the site's applications list.
    ApplicationsList,
    /// The requisition appeared on the candidate home page.
    CandidateHome,
    /// The user said so (`It went through`).
    User,
}

/// One line of an application's log (`log.md`, per application).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub at: Timestamp,
    pub stage: Option<Stage>,
    /// Short operation name: `read`, `tailor`, `render`, `fill`, `agent`, `submit`, `user`.
    pub op: String,
    /// One sentence. No answers, résumé text or personal data.
    pub summary: String,
    #[serde(default)]
    pub bullets: Vec<String>,
}

/// A named batch approval over selected applications.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub id: String,
    pub name: String,
    pub application_ids: Vec<String>,
    pub created: Timestamp,
    pub expires: Option<Timestamp>,
    pub revoked: bool,
}

impl Grant {
    /// Live at `now` and covering `application_id`.
    pub fn covers(&self, application_id: &str, now: Timestamp) -> bool {
        !self.revoked
            && self.expires.is_none_or(|e| now < e)
            && self.application_ids.iter().any(|a| a == application_id)
    }
}

/// Evidence recorded after the site's own confirmation signal.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Proof {
    /// Application number when the site shows one.
    pub confirmation_id: Option<String>,
    pub submitted_at: Timestamp,
    /// Site host, e.g. `boards.greenhouse.io`.
    pub host: String,
    /// File name of the résumé PDF sent.
    pub resume_file: String,
    pub answers: Vec<Answer>,
    /// sha256 (hex) over the submitted values; detects duplicates.
    pub fingerprint: String,
    /// The confirmation page's headline text.
    pub headline: String,
    /// What confirmed it.
    #[serde(default)]
    pub signal: ConfirmSignal,
}

/// Written to the journal before a submit is allowed. An intent without proof after a restart
/// sets `Uncertain`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SubmitIntent {
    pub application_id: String,
    pub created: Timestamp,
    pub fingerprint: String,
    pub grant_id: Option<String>,
}

/// Token counts for one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct StepUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub turns: u32,
}

impl StepUsage {
    pub fn total_tokens(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

/// Claude Code usage as reported by its own result events. Nostavio never pays for it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cost_usd: Option<f64>,
    pub turns: u32,
    /// Step name (`gapFill`, `fill`, `coverHook`...) -> usage.
    pub by_step: BTreeMap<String, StepUsage>,
}

impl Usage {
    pub fn total_tokens(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    /// Add one step's usage (and its cost, when known).
    pub fn add(&mut self, step: &str, u: StepUsage, cost_usd: Option<f64>) {
        self.input += u.input;
        self.output += u.output;
        self.cache_read += u.cache_read;
        self.cache_write += u.cache_write;
        self.turns += u.turns;
        if let Some(c) = cost_usd {
            self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + c);
        }
        let e = self.by_step.entry(step.to_string()).or_default();
        e.input += u.input;
        e.output += u.output;
        e.cache_read += u.cache_read;
        e.cache_write += u.cache_write;
        e.turns += u.turns;
    }
}

/// Usage for a period, plus the two beta numbers.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UsageSummary {
    pub since: Timestamp,
    pub total: Usage,
    pub applications: u32,
    /// Applications whose résumé needed no AI (steps 1 and 2).
    pub no_ai_applications: u32,
    pub median_tokens_per_application: u64,
    pub budget_tokens: Option<u64>,
}

/// One application to one posting.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Application {
    pub id: String,
    pub posting: PostingKey,
    pub company: String,
    pub role: String,
    pub location: String,
    pub url: String,
    pub status: AppStatus,
    pub stage: Stage,
    pub version_id: Option<String>,
    pub tailor_step: Option<TailorStep>,
    pub overlay: KeywordOverlay,
    /// Coverage of the posting's keywords by the version in use.
    pub coverage: Option<Coverage>,
    /// Posting keywords no confirmed skill covers.
    pub gaps: Vec<String>,
    /// Open needs only; cleared needs leave the list.
    pub needs: Vec<Need>,
    /// What the form will receive or received.
    pub answers: Vec<Answer>,
    /// Assembled cover letter, when the form asks for one or the user opted in.
    pub cover_letter: Option<String>,
    pub log: Vec<LogEntry>,
    pub proof: Option<Proof>,
    pub usage: Usage,
    /// Set when `status = Stopped`.
    pub stop_reason: Option<String>,
    /// The batch grant that covers it, if any.
    pub grant_id: Option<String>,
    pub created: Timestamp,
    pub updated: Timestamp,

    // Run state kept by `flow::step` (the log is display-only).
    /// The user controls the tab; browser-driving effects are withheld until the hand back.
    #[serde(default)]
    pub taken_over: bool,
    /// A submit intent was written for the current submit approval. `SubmitApproved` sets it
    /// `false`, `IntentWritten` sets it `true`. A stored row without the field reads as `true`
    /// (unknown counts as written: the safe side).
    #[serde(default = "yes")]
    pub intent_written: bool,
    /// Browser-driving effects withheld during the current takeover, oldest first.
    #[serde(default)]
    pub held: Vec<Effect>,
    /// The user answered "continue" to this application's usage-budget need; it is not raised
    /// again for this application.
    #[serde(default)]
    pub budget_ack: bool,

    // Filled by the host when listing; never stored as truth.
    /// The name of the batch grant in `grant_id`.
    #[serde(default)]
    pub grant_name: Option<String>,
    /// 1-based place in the queue while `Queued`.
    #[serde(default)]
    pub queue_position: Option<u32>,

    // Round 3.
    /// Why it stopped, when the window shows that reason in its own way.
    #[serde(default)]
    pub stop_code: Option<StopCode>,
    /// The wizard step it is on (multi-step portals), `None` elsewhere.
    #[serde(default)]
    pub wizard: Option<WizardProgress>,

    // Round 5 correction.
    /// When the current run began: set by the host when a stopped application is retried, so
    /// its elapsed time counts from the retry (`updated` or now minus this). `None` for a
    /// first run: count from `created`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub run_started: Option<Timestamp>,
}

fn yes() -> bool {
    true
}

impl Application {
    /// Waiting for the user to press the form's own submit button: `Submitting` (the intent is
    /// written and the gate armed, so the state machine keeps that status) with an open
    /// `SubmitYourself` need.
    pub fn awaits_user_submit(&self) -> bool {
        self.status == AppStatus::Submitting
            && self
                .needs
                .iter()
                .any(|n| n.kind == NeedKind::SubmitYourself)
    }

    /// The status the user sees: [`AppStatus::NeedsYou`] while [`Self::awaits_user_submit`],
    /// else `status`. Every display (pill, list dot, filter chips, rail badge, the host's
    /// `needs_you` count and `apps.list` filters) goes through this; the state machine and the
    /// submit safety read `status` only.
    pub fn shown_status(&self) -> AppStatus {
        if self.awaits_user_submit() {
            AppStatus::NeedsYou
        } else {
            self.status
        }
    }

    /// Under the `NEEDS YOU` chip: shown as `NeedsYou`, `ReadyToSubmit` or `Uncertain`.
    pub fn needs_you(&self) -> bool {
        matches!(
            self.shown_status(),
            AppStatus::NeedsYou | AppStatus::ReadyToSubmit | AppStatus::Uncertain
        )
    }

    /// Under the `SENT` chip: shown as `Submitting` or `Submitted`.
    pub fn is_sent(&self) -> bool {
        matches!(
            self.shown_status(),
            AppStatus::Submitting | AppStatus::Submitted
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DeviceKind {
    Windows,
    /// The macOS port (phase A2): the window on a Mac pairing with another PC.
    Mac,
    Iphone,
    /// Also every kind this build does not know (`#[serde(other)]`): a newer client's kind
    /// never makes `pair.begin`, a stored device or an event unreadable.
    #[default]
    #[serde(other)]
    Other,
}

/// A paired client with its own revocable Ed25519 key.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: DeviceKind,
    /// Ed25519 public key, base64 (standard, padded).
    pub public_key: String,
    pub paired_at: Timestamp,
    pub last_seen: Option<Timestamp>,
    pub revoked: bool,
}

#[cfg(test)]
mod device_kind_tests {
    use super::*;

    #[test]
    fn device_kinds_read_and_write_by_name_and_unknown_ones_are_other() {
        for (kind, name) in [
            (DeviceKind::Windows, "\"windows\""),
            (DeviceKind::Mac, "\"mac\""),
            (DeviceKind::Iphone, "\"iphone\""),
            (DeviceKind::Other, "\"other\""),
        ] {
            assert_eq!(serde_json::to_string(&kind).ok().as_deref(), Some(name));
            assert_eq!(serde_json::from_str::<DeviceKind>(name).ok(), Some(kind));
        }
        // A kind a newer client sends (or stored by a newer host) reads as Other.
        assert_eq!(
            serde_json::from_str::<DeviceKind>("\"visionPro\"").ok(),
            Some(DeviceKind::Other)
        );
        // Still a string only: a number or an object is refused, as before.
        assert!(serde_json::from_str::<DeviceKind>("7").is_err());
        let d: Device = serde_json::from_value(serde_json::json!({
            "id": "dev-1", "name": "Loft laptop", "kind": "chromebook", "publicKey": "",
            "pairedAt": "2026-11-27T10:00:00Z", "lastSeen": null, "revoked": false
        }))
        .unwrap_or_default();
        assert_eq!((d.id.as_str(), d.kind), ("dev-1", DeviceKind::Other));
    }
}
