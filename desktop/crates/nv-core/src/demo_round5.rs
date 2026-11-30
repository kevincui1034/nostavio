//! Round 5 demo data (`nostavio-round5-build.md` §2.3, §2.6): past applications from an
//! imported tracker, one catalog job marked `APPLIED BEFORE`, and two chats with their items.
//! Fictional throughout; every folder is under the demo user's own `C:\Users\demo`.

use crate::types::*;

use super::{DemoJob, ago_days, ago_mins};

/// The tracker file the demo's history came from.
pub const DEMO_TRACKER_FILE: &str = "applications_2026.csv";

/// The history rows. The first is the same role at the same company as one open catalog job
/// without an application, so that job reads `APPLIED BEFORE` ([`applied_before`]). The cards in
/// `DemoWorkspace::jobs` stay as the store builds them (the host works the mark out at query
/// time); the window's fixture carries it on the card.
pub(super) fn history(jobs: &[DemoJob]) -> Vec<PastApplication> {
    let row = |id: &str,
               company: &str,
               role: &str,
               date: &str,
               outcome: Option<Outcome>,
               status: &str| PastApplication {
        id: id.into(),
        company: company.into(),
        role: role.into(),
        date: Some(date.into()),
        outcome,
        status: status.into(),
        link: String::new(),
        notes: String::new(),
        source_file: DEMO_TRACKER_FILE.into(),
        added: ago_days(12),
    };
    let mut rows = vec![
        row(
            "hist-brindle",
            "Brindle Labs",
            "Backend Engineer",
            "2026-05-04",
            Some(Outcome::Rejected),
            "Rejected after phone screen",
        ),
        row(
            "hist-copperline",
            "Copperline",
            "Senior Backend Engineer",
            "2026-06-18",
            Some(Outcome::NoReply),
            "Ghosted",
        ),
        row(
            "hist-quayside",
            "Quayside",
            "Developer Platform Engineer",
            "2026-09-02",
            Some(Outcome::Interviewing),
            "Onsite scheduled",
        ),
    ];
    // The marked job: the first open, unapplied, eligible catalog job (catalog order).
    if let Some(job) = jobs.iter().find(|j| {
        j.card.application_id.is_none()
            && !j.card.closed
            && j.card.hard_rule.is_none()
            && j.dup_of.is_none()
    }) {
        let date = "2026-08-12";
        rows.insert(
            0,
            PastApplication {
                notes: "Applied through their careers page.".into(),
                ..row(
                    "hist-marked",
                    &job.card.company,
                    &job.card.role,
                    date,
                    Some(Outcome::Rejected),
                    "Rejected",
                )
            },
        );
    }
    rows
}

/// The demo's applied-before mark for a catalog card: a history row with the same company and
/// the same title (the demo needs no near-identical titles).
pub fn applied_before(history: &[PastApplication], card: &JobCard) -> Option<AppliedBefore> {
    history
        .iter()
        .find(|h| h.company == card.company && h.role == card.role)
        .map(|h| AppliedBefore {
            date: h.date.clone(),
            role: h.role.clone(),
        })
}

/// A chat with its rendered items, as the store keeps them.
#[derive(Debug, Clone, PartialEq)]
pub struct DemoChat {
    pub chat: Chat,
    pub items: Vec<ChatItem>,
}

fn item(chat: &str, seq: u32, turn: u32, mins_ago: i64, body: ChatItemBody) -> ChatItem {
    ChatItem {
        id: format!("{chat}-i{seq}"),
        chat_id: chat.into(),
        seq,
        turn,
        at: ago_mins(mins_ago),
        body,
    }
}

/// Two chats: one finished two-turn chat in the Tidewatch folder (a read, a run, an always-
/// allowed command), and one waiting on a permission card in Ledgerline.
pub(super) fn chats() -> Vec<DemoChat> {
    let tide = "chat-tidewatch";
    let tide_items = vec![
        item(
            tide,
            0,
            1,
            95,
            ChatItemBody::User {
                text: "What changed in this folder this week?".into(),
            },
        ),
        item(
            tide,
            1,
            1,
            95,
            ChatItemBody::Tool {
                tool: "Bash".into(),
                verb: ToolVerb::Ran,
                status: ToolStatus::Done,
                summary: "git log --since=1.week".into(),
                input: "git log --since=1.week --oneline".into(),
                output: "4f1c9a2 Tide tables: cache by station\n91be0d3 Fix the harbour offset\n2c7a5e1 Add the weekly export".into(),
                ms: Some(800),
            },
        ),
        item(
            tide,
            2,
            1,
            94,
            ChatItemBody::Assistant {
                text: "Three commits this week:\n\n- **Tide tables** are now cached per station.\n- The harbour offset was fixed.\n- A weekly export was added (`export/weekly.rs`).".into(),
                done: true,
            },
        ),
        item(
            tide,
            3,
            1,
            94,
            ChatItemBody::TurnEnd {
                status: TurnStatus::Done,
                ms: 14_200,
                tokens: 6_480,
                message: None,
                cached: None,
            },
        ),
        item(
            tide,
            4,
            2,
            90,
            ChatItemBody::User {
                text: "Run the tests and tell me if anything fails.".into(),
            },
        ),
        item(
            tide,
            5,
            2,
            90,
            ChatItemBody::Permission {
                request_id: "perm-tide-1".into(),
                tool: "Bash".into(),
                summary: "Run the test suite".into(),
                detail: "cargo test --quiet".into(),
                prefix: Some("cargo test".into()),
                decision: Some(PermissionDecision::Always),
            },
        ),
        item(
            tide,
            6,
            2,
            89,
            ChatItemBody::Tool {
                tool: "Bash".into(),
                verb: ToolVerb::Ran,
                status: ToolStatus::Done,
                summary: "cargo test".into(),
                input: "cargo test --quiet".into(),
                output: "running 48 tests\ntest result: ok. 48 passed; 0 failed".into(),
                ms: Some(12_000),
            },
        ),
        item(
            tide,
            7,
            2,
            89,
            ChatItemBody::Assistant {
                text: "All 48 tests pass.".into(),
                done: true,
            },
        ),
        item(
            tide,
            8,
            2,
            89,
            ChatItemBody::TurnEnd {
                status: TurnStatus::Done,
                ms: 21_700,
                tokens: 4_120,
                message: None,
                cached: None,
            },
        ),
    ];
    let ledger = "chat-ledgerline";
    let ledger_items = vec![
        item(
            ledger,
            0,
            1,
            6,
            ChatItemBody::User {
                text: "Help me write a bullet about the idempotent ledger writes.".into(),
            },
        ),
        item(
            ledger,
            1,
            1,
            6,
            ChatItemBody::Tool {
                tool: "Read".into(),
                verb: ToolVerb::Read,
                status: ToolStatus::Done,
                summary: "src/ledger.go".into(),
                input: "C:\\Users\\demo\\code\\ledgerline\\src\\ledger.go".into(),
                output: String::new(),
                ms: Some(40),
            },
        ),
        item(
            ledger,
            2,
            1,
            5,
            ChatItemBody::Permission {
                request_id: "perm-ledger-1".into(),
                tool: "Bash".into(),
                summary: "Count the writes retried last month".into(),
                detail: "go run ./cmd/stats --since 30d".into(),
                prefix: Some("go run".into()),
                decision: None,
            },
        ),
    ];
    vec![
        DemoChat {
            chat: Chat {
                id: ledger.into(),
                title: "Help me write a bullet about the idempotent…".into(),
                cwd: "C:\\Users\\demo\\code\\ledgerline".into(),
                agent: AgentKind::Claude,
                model: "sonnet".into(),
                session_id: "5d0c8f1e-2b7a-4c39-9e61-0a4f3b2c7d18".into(),
                created: ago_mins(6),
                updated: ago_mins(5),
                state: ChatState::NeedsYou,
                turns: 1,
            },
            items: ledger_items,
        },
        DemoChat {
            chat: Chat {
                id: tide.into(),
                title: "What changed in this folder this week?".into(),
                cwd: "C:\\Users\\demo\\code\\tidewatch".into(),
                agent: AgentKind::Claude,
                model: "sonnet".into(),
                session_id: "a3e9b2d4-7f10-4b6c-8d25-61c0e4f9a7b3".into(),
                created: ago_mins(95),
                updated: ago_mins(89),
                state: ChatState::Idle,
                turns: 2,
            },
            items: tide_items,
        },
    ]
}

/// The agent CLIs the demo PC has (`agents.list` under `--demo`, the browser mock's picker):
/// all four, with fictional versions. Claude Code is signed in, Codex CLI signed out, OpenCode
/// and Gemini CLI as their checks report (Gemini has none: `unknown`).
pub fn agents() -> Vec<AgentInfo> {
    let m = |id: &str, label: &str| ModelChoice {
        id: id.into(),
        label: label.into(),
    };
    let info =
        |kind: AgentKind, version: &str, signed_in: SignedIn, models: Vec<ModelChoice>| AgentInfo {
            kind,
            name: kind.display_name().into(),
            version: Some(version.into()),
            signed_in,
            models,
            default_model: String::new(),
            caps: kind.caps(),
            preset_notes: kind.preset_notes(),
            note: kind.caution().map(str::to_string),
            can_start: true,
            tasks: kind.task_caps(),
            check: None,
        };
    vec![
        info(
            AgentKind::Claude,
            "2.1.322",
            SignedIn::Yes,
            vec![
                m("", "Default"),
                m("sonnet", "Sonnet"),
                m("opus", "Opus"),
                m("haiku", "Haiku"),
            ],
        ),
        info(
            AgentKind::Codex,
            "0.160.0",
            SignedIn::No,
            vec![
                m("", "Default"),
                m("gpt-6.2-sol", "gpt-6.2-sol"),
                m("gpt-6.2-astra", "gpt-6.2-astra"),
                m("gpt-6.1-terra", "gpt-6.1-terra"),
            ],
        ),
        info(
            AgentKind::Opencode,
            "2.4.1",
            SignedIn::Yes,
            vec![
                m("", "Default"),
                m(
                    "demo-provider/tidewatch-large",
                    "demo-provider/tidewatch-large",
                ),
                m(
                    "demo-provider/tidewatch-small",
                    "demo-provider/tidewatch-small",
                ),
            ],
        ),
        info(
            AgentKind::Gemini,
            "0.30.0",
            SignedIn::Unknown,
            vec![
                m("", "Default"),
                m("auto", "auto"),
                m("pro", "pro"),
                m("flash", "flash"),
                m("flash-lite", "flash-lite"),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::demo::workspace;

    #[test]
    fn the_demo_pc_has_every_agent() {
        let a = super::agents();
        assert_eq!(
            a.iter().map(|x| x.kind).collect::<Vec<_>>(),
            crate::types::AgentKind::ALL
        );
        assert!(a.iter().all(|x| x.can_start && x.models[0].id.is_empty()));
        assert!(a[3].note.as_deref().is_some_and(|n| n.contains("terms")));
        assert!(a[0].caps.permission_cards && !a[1].caps.permission_cards);
    }

    #[test]
    fn one_open_job_is_marked_applied_before_and_two_chats_are_seeded() {
        let ws = workspace();
        assert_eq!(ws.history.len(), 4);
        let marked: Vec<_> = ws
            .jobs
            .iter()
            .filter_map(|j| super::applied_before(&ws.history, &j.card).map(|a| (j, a)))
            .collect();
        assert_eq!(marked.len(), 1, "exactly one job reads APPLIED BEFORE");
        let (job, mark) = &marked[0];
        assert!(job.card.application_id.is_none() && !job.card.closed);
        assert_eq!(mark.role, job.card.role);
        assert_eq!(mark.date.as_deref(), Some("2026-08-12"));
        assert!(
            ws.jobs.iter().all(|j| j.card.applied_before.is_none()),
            "cards as the store builds them"
        );
        assert_eq!(ws.chats.len(), 2);
        assert!(ws.chats[0].items.last().unwrap().is_waiting_permission());
        assert!(ws.chats[1].items.iter().all(|i| !i.is_waiting_permission()));
        for c in &ws.chats {
            assert!(c.items.iter().all(|i| i.chat_id == c.chat.id));
            assert!(c.items.windows(2).all(|w| w[0].seq < w[1].seq));
        }
    }
}
