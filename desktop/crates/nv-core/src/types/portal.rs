//! Account-gated portals (round 3, §2.1 and §5.5): what the host learned about a company site
//! (notes) and where its sign-in stands (sessions), with the user's per-site trust.
//!
//! The spec's `NoteKind`, `NoteState` and `NoteSource` are named `PortalNoteKind`,
//! `PortalNoteState` and `PortalNoteSource` here: `NoteKind` and `NoteSource` already name the
//! bank's project-note types.

use serde::{Deserialize, Serialize};

use super::{Portal, Timestamp};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PortalNoteKind {
    /// The order the site's steps come in.
    StepOrder,
    /// The site's own wording for an option (feeds `fit_option` synonyms once accepted).
    OptionName,
    /// How a custom control behaves.
    Widget,
    /// What the résumé parser does to the rows.
    Parser,
    /// How the sign-in behaves (lifetime, a stale signal).
    Session,
    /// How the site confirms a submission.
    Confirmation,
    /// A request the step allowance let through (method and path shape, no body).
    Endpoint,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PortalNoteState {
    /// Waiting for the user (never replayed).
    #[default]
    Proposed,
    /// Replayed to the agent on the same portal and tenant.
    Accepted,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PortalNoteSource {
    /// Proposed by the fill agent.
    #[default]
    Agent,
    /// Observed by the host (step saves the gate let through).
    Host,
    User,
}

/// One fact about a company site. Generic: no person-specific values, no contact details.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PortalNote {
    pub id: String,
    pub portal: Portal,
    /// The company site (`tenant_of`), empty for a note about the whole portal family.
    #[serde(default)]
    pub tenant: String,
    pub kind: PortalNoteKind,
    pub state: PortalNoteState,
    pub source: PortalNoteSource,
    /// The application it was learned on.
    #[serde(default)]
    pub application_id: Option<String>,
    /// The field label or control it is about, when it is about one.
    #[serde(default)]
    pub field: String,
    /// At most 160 characters; no URLs.
    pub text: String,
    /// Times the host saw the same fact again.
    #[serde(default)]
    pub seen: u32,
    pub created: Timestamp,
    #[serde(default)]
    pub decided: Option<Timestamp>,
}

/// Where the user's sign-in on a company site stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SessionState {
    SignedIn,
    SignedOut,
    /// Signed in once, but the site no longer accepts it.
    Stale,
    #[default]
    Unknown,
}

/// What the app may do on one company site by itself. Both off until the user switches them on,
/// on the host PC only (`sessions.set_trust` is local-only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct TenantTrust {
    /// `Continue by itself`: press each step's Continue (else the user does).
    pub auto_advance: bool,
    /// `Submit on approval`: after the user approves, the host presses Submit once (else the
    /// user does).
    pub auto_submit: bool,
}

/// One company site's sign-in and trust (`portal_sessions`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PortalSession {
    pub portal: Portal,
    pub tenant: String,
    /// The employer's display name, when known (`Tallowind`).
    #[serde(default)]
    pub company: String,
    pub state: SessionState,
    #[serde(default)]
    pub last_signed_in: Option<Timestamp>,
    #[serde(default)]
    pub last_checked: Option<Timestamp>,
    #[serde(default)]
    pub trust: TenantTrust,
    /// The site was seen saving steps and submitting through one path shape with no marker to
    /// tell them apart (`SHARED ENDPOINT`): `auto_advance` can never be switched on.
    #[serde(default)]
    pub shared_endpoint: bool,
    /// An application on this site was submitted with the site's confirmation captured (one
    /// watched run): only then may a switch be turned on (`AFTER ONE WATCHED RUN` until it is).
    /// Worked out by the host on every read from the applications; not a stored fact.
    #[serde(default)]
    pub watched_run: bool,
}
