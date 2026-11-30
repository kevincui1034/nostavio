//! Events the host pushes. Durable events carry a monotonically increasing `seq`, are stored in
//! the journal and are replayed by `subscribe { since }`. Ephemeral events (terminal output,
//! tab frames, pairing prompts, status ticks) carry `seq = 0` and are never replayed.

use nv_core::{
    AgentInfo, AgentKind, Application, BoardStatus, Chat, ChatItem, Device, DeviceKind, JobCard,
    Need, PortalNote, PortalSession, Timestamp, Tracking, UsageSummary,
};
use serde::{Deserialize, Serialize};

use crate::bytes::Bytes;
use crate::wire::{BankSnapshot, CheckSummary, HostStatus};

/// `{"type":"app.updated","data":{...}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "type", content = "data", rename_all_fields = "camelCase")]
#[allow(clippy::large_enum_variant)] // messages; boxing would only complicate matching
pub enum Event {
    /// An application changed (any field). Carries the whole application.
    #[serde(rename = "app.updated")]
    AppUpdated(Application),
    #[serde(rename = "need.raised")]
    NeedRaised { application_id: String, need: Need },
    #[serde(rename = "need.cleared")]
    NeedCleared {
        application_id: String,
        need_id: String,
    },
    /// The feed refreshed and the ranking changed; fetch pages with `roles.list`.
    #[serde(rename = "roles.updated")]
    RolesUpdated {
        total: u32,
        boards: u32,
        updated_at: Timestamp,
    },
    #[serde(rename = "bank.updated")]
    BankUpdated(BankSnapshot),
    #[serde(rename = "usage.updated")]
    UsageUpdated(UsageSummary),
    /// Ephemeral. A piece of a session's output, in order: on one connection the chunks of a
    /// session are contiguous (each `offset` is the previous chunk's `offset + data.len()`),
    /// and after a `term.attach` response they continue from `TermAttachResult::offset`.
    #[serde(rename = "term.output")]
    TermOutput {
        session_id: String,
        data: Bytes,
        /// Byte offset, in the session's whole output, of the first byte of `data`. Absent
        /// (0) from a host that does not send offsets.
        #[serde(default)]
        offset: u64,
    },
    #[serde(rename = "term.closed")]
    TermClosed {
        session_id: String,
        exit_code: Option<i32>,
    },
    /// Ephemeral. One JPEG screencast frame during takeover.
    #[serde(rename = "tab.frame")]
    TabFrame {
        application_id: String,
        jpeg: Bytes,
        width: u32,
        height: u32,
        frame_seq: u64,
    },
    #[serde(rename = "device.updated")]
    DeviceUpdated(Device),
    /// Ephemeral. A device sent `pair.begin` with the right code; the host window asks to confirm.
    #[serde(rename = "pair.requested")]
    PairRequested {
        pairing_id: String,
        device_name: String,
        kind: DeviceKind,
    },
    /// Ephemeral. Host status changed (queue paused, Claude Code found...).
    #[serde(rename = "sys.updated")]
    SysUpdated(HostStatus),

    // ---- round 3
    /// The catalog changed (a sweep, a rerank, a prune); search again. `new`: jobs first seen
    /// since the last `jobs.seen`.
    #[serde(rename = "jobs.updated")]
    JobsUpdated {
        total: u32,
        new: u32,
        rev: u64,
        updated_at: Timestamp,
    },
    /// Jobs were marked (saved, hidden, viewed) on some client: their cards now.
    #[serde(rename = "jobs.marked")]
    JobsMarked { cards: Vec<JobCard> },
    /// The board list or a board's sweep health changed: every board.
    #[serde(rename = "boards.updated")]
    BoardsUpdated(Vec<BoardStatus>),
    /// One application's tracking row changed.
    #[serde(rename = "tracking.updated")]
    TrackingUpdated(Tracking),
    /// A note was proposed, decided, added or removed: every note.
    #[serde(rename = "portal_notes.updated")]
    PortalNotesUpdated(Vec<PortalNote>),
    /// A sign-in or a trust switch changed: every session.
    #[serde(rename = "sessions.updated")]
    SessionsUpdated(Vec<PortalSession>),
    /// Ephemeral. A company's icon was fetched (ask `companies.icons` for it).
    #[serde(rename = "companies.icon_ready")]
    CompanyIconReady { company_id: String, etag: String },

    // ---- round 5 (`nostavio-chat-permissions.md` §7)
    /// The chat list changed (a chat added, renamed, removed, or its state): every chat, most
    /// recently updated first.
    #[serde(rename = "chat.updated")]
    ChatUpdated(Vec<Chat>),
    /// Ephemeral. Items added or grown in one chat, batched (at most 30 a second); the client
    /// replaces each by `id`. A client that missed some reads `chat.get` again.
    #[serde(rename = "chat.item")]
    ChatItems {
        chat_id: String,
        items: Vec<ChatItem>,
    },
    /// A permission card was raised (`decision: None`) or settled: the card's item.
    #[serde(rename = "chat.permission")]
    ChatPermission { chat_id: String, item: ChatItem },
    /// Ephemeral. The detected agent CLIs changed (a refresh, the status timer): every one, as
    /// `agents.list` returns them.
    #[serde(rename = "agents.updated")]
    AgentsUpdated(Vec<AgentInfo>),

    // ---- round 6
    /// Ephemeral. The running confinement check started a step (`passed: None`) or finished
    /// one; `index` counts from 1 to `count` (the tool list first, then the twelve probes).
    #[serde(rename = "automation.check_progress")]
    CheckProgress {
        agent: AgentKind,
        probe: String,
        index: u32,
        count: u32,
        passed: Option<bool>,
    },
    /// Ephemeral. The check ended (passed, failed or cancelled): the method's own result.
    /// `agents.updated` follows when a pass was recorded.
    #[serde(rename = "automation.check_finished")]
    CheckFinished(CheckSummary),

    // ---- Web view
    /// Ephemeral. The host found projects on GitHub by itself (Web view's GitHub look-up); the
    /// window takes them with `import.take_found` and opens the import review.
    #[serde(rename = "import.found")]
    ImportFound { user: String },
}

impl Event {
    /// The wire name, e.g. `app.updated`.
    pub fn name(&self) -> &'static str {
        match self {
            Event::AppUpdated(_) => "app.updated",
            Event::NeedRaised { .. } => "need.raised",
            Event::NeedCleared { .. } => "need.cleared",
            Event::RolesUpdated { .. } => "roles.updated",
            Event::BankUpdated(_) => "bank.updated",
            Event::UsageUpdated(_) => "usage.updated",
            Event::TermOutput { .. } => "term.output",
            Event::TermClosed { .. } => "term.closed",
            Event::TabFrame { .. } => "tab.frame",
            Event::DeviceUpdated(_) => "device.updated",
            Event::PairRequested { .. } => "pair.requested",
            Event::SysUpdated(_) => "sys.updated",
            Event::JobsUpdated { .. } => "jobs.updated",
            Event::JobsMarked { .. } => "jobs.marked",
            Event::BoardsUpdated(_) => "boards.updated",
            Event::TrackingUpdated(_) => "tracking.updated",
            Event::PortalNotesUpdated(_) => "portal_notes.updated",
            Event::SessionsUpdated(_) => "sessions.updated",
            Event::CompanyIconReady { .. } => "companies.icon_ready",
            Event::ChatUpdated(_) => "chat.updated",
            Event::ChatItems { .. } => "chat.item",
            Event::ChatPermission { .. } => "chat.permission",
            Event::AgentsUpdated(_) => "agents.updated",
            Event::CheckProgress { .. } => "automation.check_progress",
            Event::CheckFinished(_) => "automation.check_finished",
            Event::ImportFound { .. } => "import.found",
        }
    }

    /// Stored in the journal with a `seq` and replayed on reconnect.
    pub fn is_durable(&self) -> bool {
        !matches!(
            self,
            Event::TermOutput { .. }
                | Event::TabFrame { .. }
                | Event::PairRequested { .. }
                | Event::SysUpdated(_)
                | Event::CompanyIconReady { .. }
                | Event::ChatItems { .. }
                | Event::AgentsUpdated(_)
                | Event::CheckProgress { .. }
                | Event::CheckFinished(_)
                | Event::ImportFound { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use serde_json::json;

    /// Round 5: the chat events on the wire, and which are journaled.
    #[test]
    fn chat_events_on_the_wire() {
        let item = nv_core::ChatItem {
            id: "i-1".into(),
            chat_id: "chat-1".into(),
            ..nv_core::ChatItem::default()
        };
        let e = Event::ChatItems {
            chat_id: "chat-1".into(),
            items: vec![item.clone()],
        };
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["type"], "chat.item");
        assert_eq!(v["data"]["chatId"], "chat-1");
        assert_eq!(e.name(), "chat.item");
        assert!(!e.is_durable(), "streamed items are not journaled");
        let p = Event::ChatPermission {
            chat_id: "chat-1".into(),
            item,
        };
        assert!(p.is_durable());
        assert_eq!(p.name(), "chat.permission");
        let u: Event =
            serde_json::from_value(json!({ "type": "chat.updated", "data": [] })).unwrap();
        assert_eq!(u, Event::ChatUpdated(vec![]));
        assert!(u.is_durable());
        let a = Event::AgentsUpdated(vec![nv_core::AgentInfo::default()]);
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["type"], "agents.updated");
        assert_eq!(v["data"][0]["kind"], "claude");
        assert_eq!(v["data"][0]["signedIn"], "unknown");
        assert_eq!(v["data"][0]["canStart"], true);
        assert_eq!(a.name(), "agents.updated");
        assert!(!a.is_durable(), "re-read with agents.list");
    }

    /// Round 6: the confinement check's events on the wire; neither is journaled.
    #[test]
    fn check_events_on_the_wire() {
        let p = Event::CheckProgress {
            agent: AgentKind::Codex,
            probe: "positive-form".into(),
            index: 2,
            count: 13,
            passed: None,
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["type"], "automation.check_progress");
        assert_eq!(v["data"]["probe"], "positive-form");
        assert_eq!(v["data"]["agent"], "codex");
        assert_eq!(v["data"]["count"], 13);
        assert_eq!(p.name(), "automation.check_progress");
        assert!(!p.is_durable());
        let f = Event::CheckFinished(CheckSummary::default());
        let v = serde_json::to_value(&f).unwrap();
        assert_eq!(v["type"], "automation.check_finished");
        assert_eq!(v["data"]["outcome"], "failed");
        assert_eq!(f.name(), "automation.check_finished");
        assert!(!f.is_durable());
    }
}

/// An event with its journal position. `seq = 0` for ephemeral events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope {
    pub seq: u64,
    pub at: Timestamp,
    pub event: Event,
}
