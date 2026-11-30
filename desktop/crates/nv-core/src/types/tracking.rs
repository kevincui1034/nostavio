//! What happens after applying (round 3, §2.1): the outcome, notes, a follow-up day, where the
//! application came from, and the posting as it was when the application was sent. Kept apart
//! from `Application` (whose `app.updated` event carries the whole row) in their own tables.

use serde::{Deserialize, Serialize};

use super::{JobFacts, Posting, Timestamp};

/// The answer the employer gave, as the user records it. `None` on a tracking row: nothing yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// Sent, nothing heard (set by the host when the proof is recorded).
    Waiting,
    Interviewing,
    Offer,
    Rejected,
    /// The user marked it after the no-reply suggestion.
    NoReply,
    Withdrawn,
}

impl Outcome {
    pub const ALL: [Outcome; 6] = [
        Outcome::Waiting,
        Outcome::Interviewing,
        Outcome::Offer,
        Outcome::Rejected,
        Outcome::NoReply,
        Outcome::Withdrawn,
    ];

    /// Mono word: `WAITING`, `INTERVIEW`, `OFFER`, `REJECTED`, `NO REPLY`, `WITHDRAWN`.
    pub fn label(self) -> &'static str {
        match self {
            Outcome::Waiting => "WAITING",
            Outcome::Interviewing => "INTERVIEW",
            Outcome::Offer => "OFFER",
            Outcome::Rejected => "REJECTED",
            Outcome::NoReply => "NO REPLY",
            Outcome::Withdrawn => "WITHDRAWN",
        }
    }

    /// An end state (nothing follows it on the track).
    pub fn is_final(self) -> bool {
        matches!(
            self,
            Outcome::Rejected | Outcome::NoReply | Outcome::Withdrawn
        )
    }
}

/// Where an application came from (`FROM JOBS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AppSource {
    /// The Jobs page (`Launch`).
    Jobs,
    /// The deck's launch pad (matched roles).
    Pad,
    /// A pasted link (also every application made before round 3).
    #[default]
    Link,
    /// A company's other roles (the job detail's `COMPANY` sheet).
    Company,
}

impl AppSource {
    /// `FROM JOBS`, `FROM PAD`, `FROM LINK`, `FROM COMPANY`.
    pub fn label(self) -> &'static str {
        match self {
            AppSource::Jobs => "FROM JOBS",
            AppSource::Pad => "FROM PAD",
            AppSource::Link => "FROM LINK",
            AppSource::Company => "FROM COMPANY",
        }
    }
}

/// One change of outcome, oldest first in `Tracking::history`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OutcomeEntry {
    pub outcome: Outcome,
    /// When it happened (the user may back-date it).
    pub at: Timestamp,
}

/// Most characters `Tracking::notes` keeps.
pub const TRACKING_NOTES_MAX: usize = 4000;

/// One application's tracking row (`app_tracking`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Tracking {
    pub application_id: String,
    pub outcome: Option<Outcome>,
    pub outcome_at: Option<Timestamp>,
    pub history: Vec<OutcomeEntry>,
    /// At most [`TRACKING_NOTES_MAX`] characters.
    pub notes: String,
    /// `YYYY-MM-DD`, the user's own day.
    pub follow_up: Option<String>,
    pub source: AppSource,
    /// The user said `Not yet` to the no-reply suggestion at this time.
    pub no_reply_dismissed_at: Option<Timestamp>,
    /// When the no-reply suggestion shows (computed on read from `Settings::tracking`; never
    /// stored as truth). `None`: never (not sent, an outcome other than Waiting, or off).
    pub no_reply_after: Option<Timestamp>,
}

/// One change to a tracking row (`tracking.set`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TrackingPatch {
    /// Set the outcome; `at` back-dates it (default: now).
    Outcome {
        outcome: Outcome,
        #[serde(default)]
        at: Option<Timestamp>,
    },
    Notes {
        text: String,
    },
    /// `None` clears it. `YYYY-MM-DD`.
    FollowUp {
        #[serde(default)]
        day: Option<String>,
    },
    /// `Not yet` on the no-reply suggestion.
    DismissNoReply,
}

/// The posting as it was (`apps.snapshot`): taken when the application is created, frozen when
/// its submit intent is written, never changed after that.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PostingSnapshot {
    pub application_id: String,
    pub taken_at: Timestamp,
    pub frozen: bool,
    pub posting: Posting,
    #[serde(default)]
    pub facts: JobFacts,
}
