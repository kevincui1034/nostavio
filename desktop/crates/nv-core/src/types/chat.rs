//! Round 5 (`nostavio-chat-permissions.md` §4 to §7): the Chat tab's chats and their rendered
//! items, and what Claude may do in them ([`AgentPerms`], [`settings_document`]).
//!
//! A chat is a real Claude Code session run by the user's own CLI, one process per turn, in the
//! chat's folder. The host keeps each chat's rendered items so a chat opens at once and works
//! from a paired device; Claude Code keeps its own transcript as usual.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Timestamp;

/// What a chat is doing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatState {
    /// Ready for a message.
    #[default]
    Idle,
    /// A turn runs (the rail's dot).
    Running,
    /// A permission card waits (`NEEDS YOU`).
    NeedsYou,
    /// Open in the Terminals tab (`OPEN IN TERMINAL`, `Bring it back`): locked until that
    /// terminal ends or `chat.release`.
    InTerminal { session_id: String },
}

/// Which agent CLI a chat runs on (`nostavio-chat-permissions.md` §9.4). Wire strings
/// `claude | codex | opencode | gemini`; a chat stored before the addendum reads as `claude`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    /// Claude Code (`claude`).
    #[default]
    Claude,
    /// Codex CLI (`codex`).
    Codex,
    /// OpenCode (`opencode`).
    Opencode,
    /// Gemini CLI (`gemini`).
    Gemini,
}

impl AgentKind {
    /// Every supported agent, in the picker's order.
    pub const ALL: [AgentKind; 4] = [
        AgentKind::Claude,
        AgentKind::Codex,
        AgentKind::Opencode,
        AgentKind::Gemini,
    ];

    /// The wire string (`claude`, `codex`, `opencode`, `gemini`).
    pub fn as_str(self) -> &'static str {
        match self {
            AgentKind::Claude => "claude",
            AgentKind::Codex => "codex",
            AgentKind::Opencode => "opencode",
            AgentKind::Gemini => "gemini",
        }
    }

    /// The agent's own name, as the window shows it.
    pub fn display_name(self) -> &'static str {
        match self {
            AgentKind::Claude => "Claude Code",
            AgentKind::Codex => "Codex CLI",
            AgentKind::Opencode => "OpenCode",
            AgentKind::Gemini => "Gemini CLI",
        }
    }

    /// What its chats can show and do here (`nostavio-chat-permissions.md` §9.2): only Claude
    /// Code routes its permission prompts to Nostavio; Codex CLI and OpenCode send whole
    /// messages, Claude Code and Gemini CLI stream text.
    pub fn caps(self) -> AgentCaps {
        let all = AgentCaps {
            text_deltas: true,
            tool_cards: true,
            permission_cards: true,
            resume: true,
            terminal: true,
        };
        match self {
            AgentKind::Claude => all,
            AgentKind::Codex | AgentKind::Opencode => AgentCaps {
                text_deltas: false,
                permission_cards: false,
                ..all
            },
            AgentKind::Gemini => AgentCaps {
                permission_cards: false,
                ..all
            },
        }
    }

    /// What each preset means for this agent, in plain words (§9.2, §9.3).
    pub fn preset_notes(self) -> PresetNotes {
        let n = |ask: &str, usual: &str, everything: &str| PresetNotes {
            ask: ask.to_string(),
            usual: usual.to_string(),
            everything: everything.to_string(),
        };
        match self {
            AgentKind::Claude => n(
                "Reads files in the chat's folder without asking; everything else raises a permission card.",
                "Reads, searches, web search and fetch, edits in the chat's folder and the allowed commands run without asking; anything else raises a permission card. An allowed command can read any file your account can.",
                "Every tool runs without a card (bypass mode). Its file tools still never read the denied paths; any command can read or change any file your account can.",
            ),
            AgentKind::Codex => n(
                "Codex's read-only sandbox: it cannot change anything, but it can read any file your user account can read, anywhere on this PC, not only in the chat's folder, and run commands that only read. An edit or a command that needs more is refused by Codex and shows as a declined card.",
                "Codex's workspace-write sandbox with approvals off: it edits files and runs commands inside the chat's folder, without network, and it can still read any file your user account can read, anywhere on this PC. Anything beyond that is refused by Codex, not asked.",
                "No sandbox and no approvals (Codex's dangerous bypass): it can do anything your user account can.",
            ),
            AgentKind::Opencode => n(
                "No permission flag: OpenCode's own policy applies, and by default it allows most actions, shell commands and edits included. Anything that policy would ask about (such as reading a .env file) is rejected in a chat turn.",
                "No permission flag: OpenCode's own policy applies, and by default it allows most actions, shell commands and edits included. Anything that policy would ask about (such as reading a .env file) is rejected in a chat turn.",
                "OpenCode's --auto: it approves every request its policy does not explicitly deny.",
            ),
            AgentKind::Gemini => n(
                "Gemini's default approval mode: reading and searching run; a tool that would ask for confirmation (an edit, a shell command) is denied in a chat turn.",
                "Gemini's auto_edit mode: file edits run without asking; a shell command or another tool that would ask is denied in a chat turn.",
                "Gemini's yolo mode: every tool runs without asking.",
            ),
        }
    }

    /// What `preset` means for this agent (one of [`AgentKind::preset_notes`]).
    pub fn preset_note(self, preset: PermPreset) -> String {
        let n = self.preset_notes();
        match preset {
            PermPreset::Ask => n.ask,
            PermPreset::Usual => n.usual,
            PermPreset::Everything => n.everything,
        }
    }

    /// The exact flags `preset` gives this agent's turns (§9.2's table; the adapters in
    /// `nv_agent::chat::agents` pass these). Claude Code's are the same in every preset: the
    /// settings document behind `--settings` is what changes (its two values are per turn).
    pub fn preset_flags(self, preset: PermPreset) -> Vec<String> {
        let w = |words: &[&str]| words.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        match (self, preset) {
            (AgentKind::Claude, _) => w(&[
                "--settings",
                CLAUDE_SETTINGS_PLACEHOLDER,
                "--mcp-config",
                CLAUDE_MCP_PLACEHOLDER,
                "--permission-prompt-tool",
                "mcp__nostavio__decide",
            ]),
            (AgentKind::Codex, PermPreset::Ask) => w(&["--sandbox", "read-only"]),
            (AgentKind::Codex, PermPreset::Usual) => w(&[
                "--sandbox",
                "workspace-write",
                "-c",
                "approval_policy=\"never\"",
            ]),
            (AgentKind::Codex, PermPreset::Everything) => {
                w(&["--dangerously-bypass-approvals-and-sandbox"])
            }
            (AgentKind::Opencode, PermPreset::Everything) => w(&["--auto"]),
            (AgentKind::Opencode, _) => Vec::new(),
            (AgentKind::Gemini, PermPreset::Ask) => w(&["--approval-mode", "default"]),
            (AgentKind::Gemini, PermPreset::Usual) => w(&["--approval-mode", "auto_edit"]),
            (AgentKind::Gemini, PermPreset::Everything) => w(&["--approval-mode", "yolo"]),
        }
    }

    /// The fixed caution the picker shows under the agent, if any (§9.2: Gemini CLI's terms).
    pub fn caution(self) -> Option<&'static str> {
        match self {
            AgentKind::Gemini => Some(
                "Gemini CLI's terms call reaching its services through third-party software with its own sign-in a violation; Nostavio runs the official, unmodified CLI under your sign-in, but the terms do not say whether that counts, so the choice is yours.",
            ),
            _ => None,
        }
    }

    /// The output line of a tool card the agent itself refused under the chat's preset
    /// (`CODEX DID NOT RUN THIS · NOT ALLOWED IN THIS MODE`).
    pub fn declined_line(self) -> String {
        let who = match self {
            AgentKind::Claude => "CLAUDE",
            AgentKind::Codex => "CODEX",
            AgentKind::Opencode => "OPENCODE",
            AgentKind::Gemini => "GEMINI",
        };
        format!("{who} DID NOT RUN THIS · NOT ALLOWED IN THIS MODE")
    }

    /// The first output line of a step that failed because the chat's mode would not let it
    /// (round 5 correction: Codex reports a command its read-only sandbox refused as `failed`
    /// with an access-denied message, not as `declined`); the step stays failed.
    pub fn blocked_line(self) -> String {
        let who = match self {
            AgentKind::Claude => "CLAUDE",
            AgentKind::Codex => "CODEX",
            AgentKind::Opencode => "OPENCODE",
            AgentKind::Gemini => "GEMINI",
        };
        format!("{who} COULD NOT DO THIS IN THIS MODE")
    }
}

/// How Settings shows the value of Claude Code's `--settings` (the document is shown above the
/// flags).
pub const CLAUDE_SETTINGS_PLACEHOLDER: &str = "<the settings document above>";
/// How Settings shows the value of Claude Code's `--mcp-config` (a per-turn file).
pub const CLAUDE_MCP_PLACEHOLDER: &str = "<this turn's permission server>";

impl std::fmt::Display for AgentKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether an agent CLI is signed in (`AgentInfo::signed_in`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum SignedIn {
    Yes,
    No,
    /// No documented check (Gemini CLI), or the check did not answer.
    #[default]
    Unknown,
}

/// One model an agent offers in the picker and the header's model chip.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ModelChoice {
    /// What the agent's model flag gets (`sonnet`, `gpt-5.2-codex`, `anthropic/claude-x`,
    /// `flash`). Empty: the agent's own default (no model flag).
    pub id: String,
    pub label: String,
}

/// What an agent's chats can show and do here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AgentCaps {
    /// Text streams in pieces (else whole messages arrive at once).
    pub text_deltas: bool,
    /// Tool calls show as tool cards.
    pub tool_cards: bool,
    /// The agent's permission prompts reach Nostavio as cards (Claude Code only).
    pub permission_cards: bool,
    /// A later turn continues the same session.
    pub resume: bool,
    /// `Open in terminal` is offered.
    pub terminal: bool,
}

/// What each of the three presets means for one agent, in plain words (Settings).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct PresetNotes {
    pub ask: String,
    pub usual: String,
    pub everything: String,
}

/// One agent CLI detected on the host PC (`agents.list`; only detected agents are listed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AgentInfo {
    pub kind: AgentKind,
    /// The agent's own name (`Codex CLI`).
    pub name: String,
    /// What `--version` printed, cut to the version; `None` when it did not parse.
    pub version: Option<String>,
    pub signed_in: SignedIn,
    /// The models to pick from, the default first.
    pub models: Vec<ModelChoice>,
    /// The model a new chat gets when none is chosen (an id in `models`; may be empty: the
    /// agent's own default).
    pub default_model: String,
    pub caps: AgentCaps,
    pub preset_notes: PresetNotes,
    /// One plain line the picker shows under the agent (a caution, or why it cannot start a
    /// chat); `None` when there is nothing to say.
    pub note: Option<String>,
    /// Whether a new chat may start on it (false: detected but not supported, e.g. OpenCode 1;
    /// `note` says why). Default true.
    #[serde(default = "yes")]
    pub can_start: bool,
    /// Round 6: which of Nostavio's own tasks it may run (`AUTOMATION RUNS ON`). A use may be
    /// set to it only when the capability it needs is `ready`.
    pub tasks: TaskCaps,
    /// Round 6: the confinement check Settings can offer for it (`automation.check_confinement`):
    /// `None` for an agent that has none (Claude Code: its lockdown; OpenCode and Gemini CLI: no
    /// form launch, `tasks.formFill.reason` says so).
    #[cfg_attr(feature = "ts", ts(optional = nullable))]
    pub check: Option<ConfinementCheck>,
}

/// Round 6 (`AgentInfo::check`): what Settings shows beside an agent's form filling.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ConfinementCheck {
    /// The check can be run now: the agent has a form launch, can start and is not signed out
    /// (a check already running is told by `automation.check_progress`).
    pub available: bool,
    /// When the last recorded pass was, on any version (it makes form filling `ready` only on
    /// its own release line).
    pub last_passed_at: Option<Timestamp>,
    /// The version that pass was on.
    pub last_version: Option<String>,
    /// What one check costs on the agent's own plan, in plain words ([`CHECK_ESTIMATE`]).
    pub estimate: String,
}

/// `ConfinementCheck::estimate`: twelve real turns (the thirteenth step, the tool list, costs
/// nothing).
pub const CHECK_ESTIMATE: &str = "about 12 turns";

fn yes() -> bool {
    true
}

/// Round 6: one task capability's state (`Capability::state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CapState {
    /// Verified: a use may be set to this agent.
    Ready,
    /// Built from the agent's documentation but not confirmed by a real run on this PC; not
    /// selectable.
    NotVerified,
    /// Cannot be offered (the reason says why).
    #[default]
    Unavailable,
}

/// Round 6: whether an agent may run one kind of task, and why not.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Capability {
    pub state: CapState,
    /// One plain sentence when the state is not `ready`.
    pub reason: Option<String>,
}

impl Capability {
    pub fn ready() -> Capability {
        Capability {
            state: CapState::Ready,
            reason: None,
        }
    }

    pub fn not_verified(reason: &str) -> Capability {
        Capability {
            state: CapState::NotVerified,
            reason: Some(reason.to_string()),
        }
    }

    pub fn unavailable(reason: &str) -> Capability {
        Capability {
            state: CapState::Unavailable,
            reason: Some(reason.to_string()),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.state == CapState::Ready
    }
}

/// Round 6 (`AgentInfo::tasks`): the six text-in, structure-out uses, and form filling (which
/// needs the agent confined to Nostavio's tools).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct TaskCaps {
    pub text: Capability,
    pub form_fill: Capability,
}

/// Codex CLI's form filling before the confinement probes passed on this PC's version.
pub const CONFINEMENT_CHECK_NEEDED: &str = "Needs the confinement check on this PC";
/// An agent whose task mode no real run has confirmed yet.
pub const TASK_MODE_NOT_VERIFIED: &str =
    "Not verified yet: no real run has confirmed this agent's task mode";
/// An agent that cannot be given Nostavio's form tools for one run only.
pub const CANNOT_BE_CONFINED: &str = "Cannot be confined yet: it cannot be given Nostavio's form tools for one run without changing your own settings";

impl AgentKind {
    /// What this agent may run of Nostavio's own tasks before anything is recorded on this PC
    /// (round 6, `nostavio-automation-agents.md` §3): Claude Code both; Codex CLI text tasks,
    /// and form filling only after the confinement probes pass on the installed version (the
    /// host upgrades `form_fill`); OpenCode and Gemini CLI nothing until a real run confirms them.
    pub fn task_caps(self) -> TaskCaps {
        match self {
            AgentKind::Claude => TaskCaps {
                text: Capability::ready(),
                form_fill: Capability::ready(),
            },
            AgentKind::Codex => TaskCaps {
                text: Capability::ready(),
                form_fill: Capability::not_verified(CONFINEMENT_CHECK_NEEDED),
            },
            AgentKind::Opencode | AgentKind::Gemini => TaskCaps {
                text: Capability::not_verified(TASK_MODE_NOT_VERIFIED),
                form_fill: Capability::unavailable(CANNOT_BE_CONFINED),
            },
        }
    }

    /// The short name used in sentences (`Codex is signed out.`).
    pub fn short_name(self) -> &'static str {
        match self {
            AgentKind::Claude => "Claude Code",
            AgentKind::Codex => "Codex",
            AgentKind::Opencode => "OpenCode",
            AgentKind::Gemini => "Gemini",
        }
    }
}

impl TaskCaps {
    /// The capability a use needs: form filling for `unknownFields`, text for the rest.
    pub fn for_use(&self, kind: super::AiUseKind) -> &Capability {
        if kind == super::AiUseKind::UnknownFields {
            &self.form_fill
        } else {
            &self.text
        }
    }
}

impl Default for AgentInfo {
    fn default() -> Self {
        AgentInfo {
            kind: AgentKind::default(),
            name: String::new(),
            version: None,
            signed_in: SignedIn::default(),
            models: Vec::new(),
            default_model: String::new(),
            caps: AgentCaps::default(),
            preset_notes: PresetNotes::default(),
            note: None,
            can_start: true,
            tasks: TaskCaps::default(),
            check: None,
        }
    }
}

/// One chat in the rail.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Chat {
    pub id: String,
    /// The first message, cut; or what the user renamed it to.
    pub title: String,
    /// The chat's folder on the host.
    pub cwd: String,
    /// The agent CLI it runs on (`claude` for a chat stored before the addendum).
    pub agent: AgentKind,
    /// Passed to the agent's model flag (empty: the agent's own default). Applies from the
    /// next turn when changed (`chat.set_model`).
    pub model: String,
    /// The agent's session id (Claude Code: `--session-id` on the first turn, `--resume`
    /// after; the others: what their first turn reported). Empty: the next turn starts a new
    /// session (a new chat, or after `chat.set_agent`).
    pub session_id: String,
    pub created: Timestamp,
    pub updated: Timestamp,
    pub state: ChatState,
    /// Turns so far.
    pub turns: u32,
}

/// The verb a tool card shows (`READ src/app.ts`, `RAN npm test · 12s`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ToolVerb {
    Read,
    Ran,
    Edited,
    Wrote,
    Searched,
    SearchedWeb,
    Fetched,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ToolStatus {
    #[default]
    Running,
    Done,
    /// The tool ran and failed (the card is citron).
    Failed,
    /// The user (or a deny rule) refused it.
    Denied,
}

/// The user's answer to a permission card (`chat.decide`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PermissionDecision {
    Allow,
    Deny,
    /// Allow, and add the command's prefix to `AgentPerms::allowed_commands` (commands only).
    Always,
}

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum TurnStatus {
    #[default]
    Done,
    /// `chat.stop` killed the process (`STOPPED`); what arrived is kept.
    Stopped,
    /// The CLI failed or crashed (`Try again`).
    Failed,
}

/// What one rendered item of a chat is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatItemBody {
    /// The user's message (ink block, right).
    User { text: String },
    /// Claude's reply (paper block, left, the Markdown subset). Streams: `text` grows until
    /// `done`.
    Assistant {
        text: String,
        #[serde(default)]
        done: bool,
    },
    /// A tool call, collapsed to one line.
    Tool {
        /// The tool's name as Claude Code reports it (`Bash`, `Read`, `mcp__x__y`).
        tool: String,
        #[serde(default)]
        verb: ToolVerb,
        #[serde(default)]
        status: ToolStatus,
        /// The line's object (`src/app.ts`, `npm test`, `3 files`, `"tide tables"`).
        summary: String,
        /// The exact command, path or query (mono, when expanded).
        #[serde(default)]
        input: String,
        /// Its output or the edit's before/after, capped by the host.
        #[serde(default)]
        output: String,
        /// How long it ran, when finished.
        #[serde(default)]
        ms: Option<u64>,
    },
    /// A permission card (citron) and, once answered, its decision.
    Permission {
        /// What `chat.decide` names.
        request_id: String,
        tool: String,
        /// What Claude wants to do, in plain words.
        summary: String,
        /// The exact command or path (mono).
        #[serde(default)]
        detail: String,
        /// The prefix `Always allow` would add (commands only; `None` hides the button).
        #[serde(default)]
        prefix: Option<String>,
        /// `None` while it waits.
        #[serde(default)]
        decision: Option<PermissionDecision>,
    },
    /// The turn's footer: time taken and tokens; the CLI's message when it failed.
    TurnEnd {
        #[serde(default)]
        status: TurnStatus,
        #[serde(default)]
        ms: u64,
        /// Every token of the turn, each counted once (input, output, cache read and write).
        #[serde(default)]
        tokens: u64,
        #[serde(default)]
        message: Option<String>,
        /// Round 5 correction: how many of `tokens` were cached input, shown beside them
        /// (`61,200 TOKENS · 48,000 CACHED`), never added again. Absent when there were none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        cached: Option<u64>,
    },
    /// A line across the conversation: the chat continued on another agent from here
    /// (`CONTINUED WITH CODEX CLI · STARTS FRESH`); the new agent does not see the turns above.
    Divider { text: String },
}

impl Default for ChatItemBody {
    fn default() -> Self {
        ChatItemBody::User {
            text: String::new(),
        }
    }
}

/// One rendered item. `chat.item` sends items added or grown; the client replaces by `id`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ChatItem {
    pub id: String,
    pub chat_id: String,
    /// Order within the chat, from 0.
    pub seq: u32,
    /// The turn it belongs to, from 1.
    pub turn: u32,
    pub at: Timestamp,
    pub body: ChatItemBody,
}

impl ChatItem {
    /// A permission card still waiting for its answer.
    pub fn is_waiting_permission(&self) -> bool {
        matches!(self.body, ChatItemBody::Permission { decision: None, .. })
    }
}

// ---------------------------------------------------------------- what Claude may do here

/// The three presets (`nostavio-chat-permissions.md` §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PermPreset {
    /// Reading files in the chat's folder; everything else asks.
    Ask,
    /// Reading and searching files, web search and fetch, editing inside the chat's folder,
    /// the allowed commands; everything else asks.
    #[default]
    Usual,
    /// All tools, no cards (asks once in the window, with a plain warning).
    Everything,
}

/// What Claude may do in a chat (Settings, `WHAT CLAUDE MAY DO HERE`). Host-PC-only: stored
/// apart from `Settings` so a paired device's `settings.set` can never change it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AgentPerms {
    pub preset: PermPreset,
    /// Command prefixes allowed without asking under `Usual` (chips; `Always allow` adds one).
    pub allowed_commands: Vec<String>,
    /// Paths denied for Read and Edit in every preset, besides Nostavio's own data folder.
    /// Read-only and built in: always [`ALWAYS_DENIED`]; a value a client sends is ignored, and
    /// [`settings_document`] never reads this field.
    pub always_denied: Vec<String>,
}

impl Default for AgentPerms {
    fn default() -> Self {
        AgentPerms {
            preset: PermPreset::default(),
            allowed_commands: DEFAULT_ALLOWED_COMMANDS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            always_denied: builtin_denied(),
        }
    }
}

impl AgentPerms {
    /// The same, with `always_denied` back to the built-in list (what the host stores and
    /// returns, whatever a client sent).
    pub fn normalized(mut self) -> AgentPerms {
        self.always_denied = builtin_denied();
        self
    }
}

fn builtin_denied() -> Vec<String> {
    ALWAYS_DENIED.iter().map(|s| (*s).to_string()).collect()
}

/// What `Usual` lets a chat do without asking: its starting command list and whether a web
/// fetch asks. The owner's open decision is ONE switch, [`USUAL_COMMANDS_IN_FORCE`]:
///
/// - [`UsualCommands::Broad`] (in force today): [`BROAD_USUAL_COMMANDS`] (version control reads
///   AND commits, listing and reading files, package managers' install / run / test / build,
///   interpreters and test runners) and `WebFetch` without asking.
/// - [`UsualCommands::ReadOnly`] (written and tested, not used yet): [`READ_ONLY_USUAL_COMMANDS`]
///   (`git status`, `git diff`, `git log`, `git show`, `git branch`, `ls`, `dir`, `pwd`) and a
///   web fetch asks.
///
/// Either way a user's own saved list is kept as it is; the switch changes the list a new
/// install starts with, what `Reset` puts back, and the web-fetch rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsualCommands {
    Broad,
    ReadOnly,
}

/// THE switch (see [`UsualCommands`]). Changing it is the whole of the owner's decision.
pub const USUAL_COMMANDS_IN_FORCE: UsualCommands = UsualCommands::Broad;

impl UsualCommands {
    /// The command prefixes `Usual` starts with.
    pub const fn commands(self) -> &'static [&'static str] {
        match self {
            UsualCommands::Broad => BROAD_USUAL_COMMANDS,
            UsualCommands::ReadOnly => READ_ONLY_USUAL_COMMANDS,
        }
    }

    /// Whether `Usual` allows `WebFetch` without asking.
    pub const fn web_fetch_without_asking(self) -> bool {
        match self {
            UsualCommands::Broad => true,
            UsualCommands::ReadOnly => false,
        }
    }

    /// The tools `Usual` allows by name: reading and searching files, web search, and web
    /// fetch only when [`UsualCommands::web_fetch_without_asking`].
    pub fn tools(self) -> Vec<&'static str> {
        let mut t = vec!["Read", "Glob", "Grep", "WebSearch"];
        if self.web_fetch_without_asking() {
            t.push("WebFetch");
        }
        t
    }
}

/// The command prefixes `Usual` starts with, by [`USUAL_COMMANDS_IN_FORCE`].
pub const DEFAULT_ALLOWED_COMMANDS: &[&str] = USUAL_COMMANDS_IN_FORCE.commands();

/// The tightened alternative (not in force): read-only commands only.
pub const READ_ONLY_USUAL_COMMANDS: &[&str] = &[
    "git status",
    "git diff",
    "git log",
    "git show",
    "git branch",
    "ls",
    "dir",
    "pwd",
];

/// The list in force today: version control reads and commits, listing and reading files, the
/// common package managers' install / run / test / build, the common language and test
/// runners. An allowed interpreter or package script can read any file the user's account can.
pub const BROAD_USUAL_COMMANDS: &[&str] = &[
    "git status",
    "git diff",
    "git log",
    "git show",
    "git branch",
    "git add",
    "git commit",
    "ls",
    "dir",
    "cat",
    "type",
    "pwd",
    "npm install",
    "npm ci",
    "npm run",
    "npm test",
    "pnpm install",
    "pnpm run",
    "pnpm test",
    "yarn install",
    "yarn run",
    "yarn test",
    "pip install",
    "python -m pytest",
    "pytest",
    "python",
    "node",
    "cargo build",
    "cargo check",
    "cargo test",
    "cargo run",
    "go build",
    "go test",
    "go run",
    "dotnet build",
    "dotnet test",
    "mvn test",
    "gradle test",
];

/// Credential locations denied for Read and Edit in every preset (with Nostavio's data folder),
/// for the platform this build runs on: [`ALWAYS_DENIED_WINDOWS`] on Windows,
/// [`ALWAYS_DENIED_MACOS`] elsewhere (the macOS port). `~` is the user's home folder. A folder
/// ends in `/**`.
///
/// These rules bind the agents' FILE tools (Claude Code's `Read`, `Edit`, `Glob`, `Grep`...) in
/// every preset. A command a preset allows (an interpreter, a package script) runs as the user
/// and can still read any file the user's account can: against commands the rules are
/// best-effort (see [`USUAL_COMMANDS_IN_FORCE`]).
pub const ALWAYS_DENIED: &[&str] = if cfg!(windows) {
    ALWAYS_DENIED_WINDOWS
} else {
    ALWAYS_DENIED_MACOS
};

/// How many entries open both lists, in the same order (the shared part).
pub const ALWAYS_DENIED_SHARED: usize = 18;

/// [`ALWAYS_DENIED`] on Windows: the shared credential files and folders (cloud and Git
/// credentials, the update signing key's `~/.tauri`, every agent's sign-in and settings
/// folder: Claude Code's `~/.claude` and `~/.claude.json`, Codex's `~/.codex` (`CODEX_HOME`),
/// Gemini CLI's `~/.gemini`, OpenCode's data folder (its `auth.json`) and config folder), then
/// the GitHub CLI's Windows folder, Nostavio's own folders (the host's data folder with its run
/// folders, the window's saved PCs) and the browsers' profiles.
pub const ALWAYS_DENIED_WINDOWS: &[&str] = &[
    "~/.ssh/**",
    "~/.aws/**",
    "~/.azure/**",
    "~/.config/gcloud/**",
    "~/.kube/**",
    "~/.docker/config.json",
    "~/.git-credentials",
    "~/.config/gh/**",
    "~/.npmrc",
    "~/.claude.json",
    "~/.claude/.credentials.json",
    "~/.claude/**",
    "~/.tauri/**",
    "~/.codex/**",
    "~/.gemini/**",
    "~/.local/share/opencode/**",
    "~/.config/opencode/**",
    "~/.opencode/**",
    "~/AppData/Roaming/GitHub CLI/**",
    "~/AppData/Local/Nostavio/**",
    "~/AppData/Roaming/Nostavio/**",
    "~/AppData/Local/Google/Chrome/User Data/**",
    "~/AppData/Local/Microsoft/Edge/User Data/**",
    "~/AppData/Roaming/Mozilla/Firefox/Profiles/**",
];

/// [`ALWAYS_DENIED`] on a Mac: the same shared credential files and folders, then Nostavio's
/// own folder (data, run folders and saved PCs share `~/Library/Application Support/Nostavio`
/// there), the login keychains, the cookie stores, and the browsers' profiles (Chrome and its
/// Beta, Dev and Canary channels, Chromium, Edge and its channels, Brave, Firefox, Safari). The
/// GitHub CLI keeps its files in `~/.config/gh` on a Mac too.
pub const ALWAYS_DENIED_MACOS: &[&str] = &[
    "~/.ssh/**",
    "~/.aws/**",
    "~/.azure/**",
    "~/.config/gcloud/**",
    "~/.kube/**",
    "~/.docker/config.json",
    "~/.git-credentials",
    "~/.config/gh/**",
    "~/.npmrc",
    "~/.claude.json",
    "~/.claude/.credentials.json",
    "~/.claude/**",
    "~/.tauri/**",
    "~/.codex/**",
    "~/.gemini/**",
    "~/.local/share/opencode/**",
    "~/.config/opencode/**",
    "~/.opencode/**",
    "~/Library/Application Support/Nostavio/**",
    "~/Library/Keychains/**",
    "~/Library/Cookies/**",
    "~/Library/HTTPStorages/**",
    "~/Library/Application Support/Google/Chrome/**",
    "~/Library/Application Support/Google/Chrome Beta/**",
    "~/Library/Application Support/Google/Chrome Dev/**",
    "~/Library/Application Support/Google/Chrome Canary/**",
    "~/Library/Application Support/Chromium/**",
    "~/Library/Application Support/Microsoft Edge/**",
    "~/Library/Application Support/Microsoft Edge Beta/**",
    "~/Library/Application Support/Microsoft Edge Dev/**",
    "~/Library/Application Support/Microsoft Edge Canary/**",
    "~/Library/Application Support/BraveSoftware/**",
    "~/Library/Application Support/Firefox/Profiles/**",
    "~/Library/Safari/**",
    "~/Library/Containers/com.apple.Safari/**",
];

/// The tools `Everything` allows by name (with `defaultMode: bypassPermissions`).
const EVERYTHING_TOOLS: &[&str] = &[
    "Bash",
    "Edit",
    "Glob",
    "Grep",
    "NotebookEdit",
    "Read",
    "WebFetch",
    "WebSearch",
    "Write",
];

/// A host path as a Claude Code permission path: forward slashes, a Windows drive as
/// `//c/...` (Claude Code matches Windows paths in POSIX form), a POSIX absolute path as
/// `//...`; `~/...` and relative paths unchanged; no trailing slash.
pub fn rule_path(path: &str) -> String {
    let p = path.replace('\\', "/");
    let p = p.trim_end_matches('/');
    let bytes = p.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = p[2..].trim_start_matches('/');
        return if rest.is_empty() {
            format!("//{drive}")
        } else {
            format!("//{drive}/{rest}")
        };
    }
    if p.starts_with('/') && !p.starts_with("//") {
        return format!("/{p}");
    }
    p.to_string()
}

/// The deny rules every preset carries: Read and Edit of Nostavio's data folder and of every
/// [`ALWAYS_DENIED`] location.
fn deny_rules(data_dir: &str) -> Vec<String> {
    let mut paths = vec![format!("{}/**", rule_path(data_dir))];
    paths.extend(ALWAYS_DENIED.iter().map(|s| (*s).to_string()));
    let mut rules = Vec::with_capacity(paths.len() * 2);
    for p in &paths {
        rules.push(format!("Read({p})"));
        rules.push(format!("Edit({p})"));
    }
    rules
}

/// The per-session Claude Code settings document for a chat (`claude --settings <inline JSON>`;
/// `nostavio-chat-permissions.md` §3 and §5). Pure; the host passes it on every turn (flags
/// are not restored on resume). Never written to a file, never merged into the user's own
/// settings.
///
/// - `Ask`: `Read(<folder>/**)` allowed; everything else asks (`defaultMode: default`).
/// - `Usual`: `Read`, `Glob`, `Grep`, `WebSearch`, `WebFetch`, `Edit(<folder>/**)`, and each
///   allowed command as `Bash(<prefix>)` and `Bash(<prefix> *)`; everything else asks.
/// - `Everything`: every built-in tool by name, `defaultMode: bypassPermissions`.
///
/// In all three: `deny` holds Read and Edit of `data_dir` and of [`ALWAYS_DENIED`] (a deny
/// anywhere wins; against shell commands it is best-effort). `perms.always_denied` is not read.
pub fn settings_document(perms: &AgentPerms, chat_cwd: &str, data_dir: &str) -> Value {
    settings_document_with(perms, chat_cwd, data_dir, USUAL_COMMANDS_IN_FORCE)
}

/// [`settings_document`] under either [`UsualCommands`] rule (the tests cover both; only
/// [`USUAL_COMMANDS_IN_FORCE`] is ever passed outside them).
pub fn settings_document_with(
    perms: &AgentPerms,
    chat_cwd: &str,
    data_dir: &str,
    usual: UsualCommands,
) -> Value {
    let folder = format!("{}/**", rule_path(chat_cwd));
    let (allow, mode): (Vec<String>, &str) = match perms.preset {
        PermPreset::Ask => (vec![format!("Read({folder})")], "default"),
        PermPreset::Usual => {
            let mut allow: Vec<String> = usual.tools().iter().map(|s| (*s).to_string()).collect();
            allow.push(format!("Edit({folder})"));
            for c in &perms.allowed_commands {
                let c = c.trim();
                if c.is_empty() {
                    continue;
                }
                allow.push(format!("Bash({c})"));
                allow.push(format!("Bash({c} *)"));
            }
            (allow, "default")
        }
        PermPreset::Everything => (
            EVERYTHING_TOOLS.iter().map(|s| (*s).to_string()).collect(),
            "bypassPermissions",
        ),
    };
    json!({
        "permissions": {
            "allow": allow,
            "deny": deny_rules(data_dir),
            "defaultMode": mode,
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const CWD: &str = "C:\\Users\\demo\\code\\tidewatch";
    const DATA: &str = "C:\\Users\\demo\\AppData\\Local\\Nostavio";

    /// The deny rules of this build's platform.
    fn deny() -> Value {
        if cfg!(windows) {
            windows_deny()
        } else {
            macos_deny()
        }
    }

    /// The macOS port's deny rules, in order (the data folder first, as on Windows).
    fn macos_deny() -> Value {
        json!([
            "Read(//c/Users/demo/AppData/Local/Nostavio/**)",
            "Edit(//c/Users/demo/AppData/Local/Nostavio/**)",
            "Read(~/.ssh/**)",
            "Edit(~/.ssh/**)",
            "Read(~/.aws/**)",
            "Edit(~/.aws/**)",
            "Read(~/.azure/**)",
            "Edit(~/.azure/**)",
            "Read(~/.config/gcloud/**)",
            "Edit(~/.config/gcloud/**)",
            "Read(~/.kube/**)",
            "Edit(~/.kube/**)",
            "Read(~/.docker/config.json)",
            "Edit(~/.docker/config.json)",
            "Read(~/.git-credentials)",
            "Edit(~/.git-credentials)",
            "Read(~/.config/gh/**)",
            "Edit(~/.config/gh/**)",
            "Read(~/.npmrc)",
            "Edit(~/.npmrc)",
            "Read(~/.claude.json)",
            "Edit(~/.claude.json)",
            "Read(~/.claude/.credentials.json)",
            "Edit(~/.claude/.credentials.json)",
            "Read(~/.claude/**)",
            "Edit(~/.claude/**)",
            "Read(~/.tauri/**)",
            "Edit(~/.tauri/**)",
            "Read(~/.codex/**)",
            "Edit(~/.codex/**)",
            "Read(~/.gemini/**)",
            "Edit(~/.gemini/**)",
            "Read(~/.local/share/opencode/**)",
            "Edit(~/.local/share/opencode/**)",
            "Read(~/.config/opencode/**)",
            "Edit(~/.config/opencode/**)",
            "Read(~/.opencode/**)",
            "Edit(~/.opencode/**)",
            "Read(~/Library/Application Support/Nostavio/**)",
            "Edit(~/Library/Application Support/Nostavio/**)",
            "Read(~/Library/Keychains/**)",
            "Edit(~/Library/Keychains/**)",
            "Read(~/Library/Cookies/**)",
            "Edit(~/Library/Cookies/**)",
            "Read(~/Library/HTTPStorages/**)",
            "Edit(~/Library/HTTPStorages/**)",
            "Read(~/Library/Application Support/Google/Chrome/**)",
            "Edit(~/Library/Application Support/Google/Chrome/**)",
            "Read(~/Library/Application Support/Google/Chrome Beta/**)",
            "Edit(~/Library/Application Support/Google/Chrome Beta/**)",
            "Read(~/Library/Application Support/Google/Chrome Dev/**)",
            "Edit(~/Library/Application Support/Google/Chrome Dev/**)",
            "Read(~/Library/Application Support/Google/Chrome Canary/**)",
            "Edit(~/Library/Application Support/Google/Chrome Canary/**)",
            "Read(~/Library/Application Support/Chromium/**)",
            "Edit(~/Library/Application Support/Chromium/**)",
            "Read(~/Library/Application Support/Microsoft Edge/**)",
            "Edit(~/Library/Application Support/Microsoft Edge/**)",
            "Read(~/Library/Application Support/Microsoft Edge Beta/**)",
            "Edit(~/Library/Application Support/Microsoft Edge Beta/**)",
            "Read(~/Library/Application Support/Microsoft Edge Dev/**)",
            "Edit(~/Library/Application Support/Microsoft Edge Dev/**)",
            "Read(~/Library/Application Support/Microsoft Edge Canary/**)",
            "Edit(~/Library/Application Support/Microsoft Edge Canary/**)",
            "Read(~/Library/Application Support/BraveSoftware/**)",
            "Edit(~/Library/Application Support/BraveSoftware/**)",
            "Read(~/Library/Application Support/Firefox/Profiles/**)",
            "Edit(~/Library/Application Support/Firefox/Profiles/**)",
            "Read(~/Library/Safari/**)",
            "Edit(~/Library/Safari/**)",
            "Read(~/Library/Containers/com.apple.Safari/**)",
            "Edit(~/Library/Containers/com.apple.Safari/**)",
        ])
    }

    /// Every macOS credential, cookie and browser-profile folder is on the Mac's list (and so
    /// in every preset's deny rules there), each as a whole folder; both lists share their
    /// first [`ALWAYS_DENIED_SHARED`] entries.
    #[test]
    fn the_mac_list_denies_every_keychain_cookie_and_browser_folder() {
        for want in [
            "~/Library/Keychains/**",
            "~/Library/Cookies/**",
            "~/Library/HTTPStorages/**",
            "~/Library/Application Support/Google/Chrome/**",
            "~/Library/Application Support/Google/Chrome Beta/**",
            "~/Library/Application Support/Google/Chrome Dev/**",
            "~/Library/Application Support/Google/Chrome Canary/**",
            "~/Library/Application Support/Chromium/**",
            "~/Library/Application Support/Microsoft Edge/**",
            "~/Library/Application Support/Microsoft Edge Beta/**",
            "~/Library/Application Support/Microsoft Edge Dev/**",
            "~/Library/Application Support/Microsoft Edge Canary/**",
            "~/Library/Application Support/BraveSoftware/**",
            "~/Library/Application Support/Firefox/Profiles/**",
            "~/Library/Safari/**",
            "~/Library/Containers/com.apple.Safari/**",
            "~/.ssh/**",
            "~/.claude/.credentials.json",
        ] {
            assert!(ALWAYS_DENIED_MACOS.contains(&want), "{want}");
            let rules = macos_deny();
            for verb in ["Read", "Edit"] {
                assert!(
                    rules
                        .as_array()
                        .unwrap()
                        .contains(&json!(format!("{verb}({want})"))),
                    "{verb}({want})"
                );
            }
        }
        // The shared part is the same on both, in the same order.
        assert_eq!(
            ALWAYS_DENIED_MACOS[..ALWAYS_DENIED_SHARED],
            ALWAYS_DENIED_WINDOWS[..ALWAYS_DENIED_SHARED]
        );
        assert_ne!(
            ALWAYS_DENIED_MACOS[ALWAYS_DENIED_SHARED],
            ALWAYS_DENIED_WINDOWS[ALWAYS_DENIED_SHARED]
        );
        assert!(!ALWAYS_DENIED_MACOS.iter().any(|p| p.contains("AppData")));
        assert!(!ALWAYS_DENIED_WINDOWS.iter().any(|p| p.contains("Library")));
        if cfg!(windows) {
            assert_eq!(ALWAYS_DENIED, ALWAYS_DENIED_WINDOWS);
            assert_eq!(ALWAYS_DENIED.len(), 24, "the security round's Windows list");
        } else {
            assert_eq!(ALWAYS_DENIED, ALWAYS_DENIED_MACOS);
        }
        // What the Mac's preset documents carry, whatever the client sent.
        let unique: std::collections::HashSet<&&str> = ALWAYS_DENIED_MACOS.iter().collect();
        assert_eq!(unique.len(), ALWAYS_DENIED_MACOS.len(), "no entry twice");
    }

    /// Security round: the update signing key's folder, every agent's sign-in and settings
    /// folder, the GitHub CLI's, and Nostavio's own folders are on both lists, and so in every
    /// preset's deny rules (Read and Edit) on this platform.
    #[test]
    fn signing_keys_agent_sign_ins_and_nostavios_folders_are_denied() {
        let shared = [
            "~/.ssh/**",
            "~/.aws/**",
            "~/.config/gh/**",
            "~/.npmrc",
            "~/.git-credentials",
            "~/.tauri/**",
            "~/.codex/**",
            "~/.gemini/**",
            "~/.local/share/opencode/**",
            "~/.config/opencode/**",
            "~/.claude/**",
            "~/.claude.json",
        ];
        let windows = [
            "~/AppData/Roaming/GitHub CLI/**",
            "~/AppData/Local/Nostavio/**",
            "~/AppData/Roaming/Nostavio/**",
            "~/AppData/Local/Google/Chrome/User Data/**",
            "~/AppData/Local/Microsoft/Edge/User Data/**",
            "~/AppData/Roaming/Mozilla/Firefox/Profiles/**",
        ];
        let mac = [
            "~/Library/Application Support/Nostavio/**",
            "~/Library/Application Support/Google/Chrome/**",
            "~/Library/Application Support/Firefox/Profiles/**",
        ];
        for want in shared.iter().chain(&windows) {
            assert!(ALWAYS_DENIED_WINDOWS.contains(want), "Windows: {want}");
        }
        for want in shared.iter().chain(&mac) {
            assert!(ALWAYS_DENIED_MACOS.contains(want), "macOS: {want}");
        }
        let mine: Vec<&str> = if cfg!(windows) {
            shared.iter().chain(&windows).copied().collect()
        } else {
            shared.iter().chain(&mac).copied().collect()
        };
        for preset in [PermPreset::Ask, PermPreset::Usual, PermPreset::Everything] {
            let doc = settings_document(
                &AgentPerms {
                    preset,
                    ..AgentPerms::default()
                },
                CWD,
                DATA,
            );
            let deny = doc["permissions"]["deny"].as_array().unwrap().clone();
            for want in &mine {
                for verb in ["Read", "Edit"] {
                    assert!(
                        deny.contains(&json!(format!("{verb}({want})"))),
                        "{preset:?} {verb}({want})"
                    );
                }
            }
        }
    }

    fn windows_deny() -> Value {
        json!([
            "Read(//c/Users/demo/AppData/Local/Nostavio/**)",
            "Edit(//c/Users/demo/AppData/Local/Nostavio/**)",
            "Read(~/.ssh/**)",
            "Edit(~/.ssh/**)",
            "Read(~/.aws/**)",
            "Edit(~/.aws/**)",
            "Read(~/.azure/**)",
            "Edit(~/.azure/**)",
            "Read(~/.config/gcloud/**)",
            "Edit(~/.config/gcloud/**)",
            "Read(~/.kube/**)",
            "Edit(~/.kube/**)",
            "Read(~/.docker/config.json)",
            "Edit(~/.docker/config.json)",
            "Read(~/.git-credentials)",
            "Edit(~/.git-credentials)",
            "Read(~/.config/gh/**)",
            "Edit(~/.config/gh/**)",
            "Read(~/.npmrc)",
            "Edit(~/.npmrc)",
            "Read(~/.claude.json)",
            "Edit(~/.claude.json)",
            "Read(~/.claude/.credentials.json)",
            "Edit(~/.claude/.credentials.json)",
            "Read(~/.claude/**)",
            "Edit(~/.claude/**)",
            "Read(~/.tauri/**)",
            "Edit(~/.tauri/**)",
            "Read(~/.codex/**)",
            "Edit(~/.codex/**)",
            "Read(~/.gemini/**)",
            "Edit(~/.gemini/**)",
            "Read(~/.local/share/opencode/**)",
            "Edit(~/.local/share/opencode/**)",
            "Read(~/.config/opencode/**)",
            "Edit(~/.config/opencode/**)",
            "Read(~/.opencode/**)",
            "Edit(~/.opencode/**)",
            "Read(~/AppData/Roaming/GitHub CLI/**)",
            "Edit(~/AppData/Roaming/GitHub CLI/**)",
            "Read(~/AppData/Local/Nostavio/**)",
            "Edit(~/AppData/Local/Nostavio/**)",
            "Read(~/AppData/Roaming/Nostavio/**)",
            "Edit(~/AppData/Roaming/Nostavio/**)",
            "Read(~/AppData/Local/Google/Chrome/User Data/**)",
            "Edit(~/AppData/Local/Google/Chrome/User Data/**)",
            "Read(~/AppData/Local/Microsoft/Edge/User Data/**)",
            "Edit(~/AppData/Local/Microsoft/Edge/User Data/**)",
            "Read(~/AppData/Roaming/Mozilla/Firefox/Profiles/**)",
            "Edit(~/AppData/Roaming/Mozilla/Firefox/Profiles/**)",
        ])
    }

    #[test]
    fn ask_snapshot() {
        let perms = AgentPerms {
            preset: PermPreset::Ask,
            ..AgentPerms::default()
        };
        assert_eq!(
            settings_document(&perms, CWD, DATA),
            json!({
                "permissions": {
                    "allow": ["Read(//c/Users/demo/code/tidewatch/**)"],
                    "deny": deny(),
                    "defaultMode": "default",
                }
            })
        );
    }

    #[test]
    fn usual_snapshot() {
        let perms = AgentPerms {
            preset: PermPreset::Usual,
            allowed_commands: vec!["git status".into(), "npm test".into(), "  ".into()],
            ..AgentPerms::default()
        };
        assert_eq!(
            settings_document(&perms, CWD, DATA),
            json!({
                "permissions": {
                    "allow": [
                        "Read",
                        "Glob",
                        "Grep",
                        "WebSearch",
                        "WebFetch",
                        "Edit(//c/Users/demo/code/tidewatch/**)",
                        "Bash(git status)",
                        "Bash(git status *)",
                        "Bash(npm test)",
                        "Bash(npm test *)",
                    ],
                    "deny": deny(),
                    "defaultMode": "default",
                }
            })
        );
    }

    #[test]
    fn everything_snapshot() {
        let perms = AgentPerms {
            preset: PermPreset::Everything,
            ..AgentPerms::default()
        };
        assert_eq!(
            settings_document(&perms, CWD, DATA),
            json!({
                "permissions": {
                    "allow": ["Bash", "Edit", "Glob", "Grep", "NotebookEdit", "Read", "WebFetch", "WebSearch", "Write"],
                    "deny": deny(),
                    "defaultMode": "bypassPermissions",
                }
            })
        );
    }

    #[test]
    fn the_always_denied_rules_are_in_every_preset_whatever_the_client_sent() {
        for preset in [PermPreset::Ask, PermPreset::Usual, PermPreset::Everything] {
            let perms = AgentPerms {
                preset,
                // A client cannot empty the built-in list.
                always_denied: Vec::new(),
                ..AgentPerms::default()
            };
            let doc = settings_document(&perms, CWD, DATA);
            assert_eq!(doc["permissions"]["deny"], deny(), "{preset:?}");
        }
    }

    /// H6: the owner's decision is one switch. Today's rule is the broad list with web fetch;
    /// the tightened rule (read-only commands, web fetch asks) is written and checked here.
    #[test]
    fn usual_is_one_switch_with_the_tightened_rule_ready() {
        assert_eq!(USUAL_COMMANDS_IN_FORCE, UsualCommands::Broad);
        assert_eq!(DEFAULT_ALLOWED_COMMANDS, BROAD_USUAL_COMMANDS);
        assert_eq!(
            READ_ONLY_USUAL_COMMANDS,
            [
                "git status",
                "git diff",
                "git log",
                "git show",
                "git branch",
                "ls",
                "dir",
                "pwd"
            ]
        );
        let tight = |preset| {
            let perms = AgentPerms {
                preset,
                allowed_commands: UsualCommands::ReadOnly
                    .commands()
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                ..AgentPerms::default()
            };
            settings_document_with(&perms, CWD, DATA, UsualCommands::ReadOnly)
        };
        let doc = tight(PermPreset::Usual);
        let allow = doc["permissions"]["allow"].as_array().unwrap();
        assert!(!allow.contains(&json!("WebFetch")), "a web fetch asks");
        assert!(allow.contains(&json!("WebSearch")));
        for c in READ_ONLY_USUAL_COMMANDS {
            assert!(allow.contains(&json!(format!("Bash({c} *)"))), "{c}");
        }
        for never in [
            "python",
            "node",
            "npm run",
            "git commit",
            "cargo run",
            "cat",
        ] {
            assert!(
                !allow.contains(&json!(format!("Bash({never} *)"))),
                "{never}"
            );
            assert!(!allow.contains(&json!(format!("Bash({never})"))), "{never}");
        }
        assert_eq!(
            doc["permissions"]["deny"],
            deny(),
            "the deny rules are the same"
        );
        // Ask and Everything do not change with the switch.
        for preset in [PermPreset::Ask, PermPreset::Everything] {
            let perms = AgentPerms {
                preset,
                ..AgentPerms::default()
            };
            assert_eq!(
                tight(preset),
                settings_document_with(&perms, CWD, DATA, UsualCommands::Broad),
                "{preset:?}"
            );
        }
        // Today's rule: the document every chat gets.
        let today = settings_document(&AgentPerms::default(), CWD, DATA);
        assert!(
            today["permissions"]["allow"]
                .as_array()
                .unwrap()
                .contains(&json!("WebFetch"))
        );
    }

    #[test]
    fn the_default_usual_list_allows_each_shipped_prefix() {
        let doc = settings_document(&AgentPerms::default(), CWD, DATA);
        let allow = doc["permissions"]["allow"].as_array().unwrap();
        for c in DEFAULT_ALLOWED_COMMANDS {
            assert!(allow.contains(&json!(format!("Bash({c} *)"))), "{c}");
        }
        assert!(!allow.contains(&json!("Bash(git push *)")));
    }

    #[test]
    fn paths_in_permission_form() {
        assert_eq!(rule_path("C:\\Users\\demo\\x\\"), "//c/Users/demo/x");
        assert_eq!(rule_path("D:/"), "//d");
        assert_eq!(rule_path("/home/demo/x"), "//home/demo/x");
        assert_eq!(rule_path("~/.ssh"), "~/.ssh");
        assert_eq!(rule_path("src/app"), "src/app");
    }

    #[test]
    fn stored_perms_load_and_normalize() {
        let p: AgentPerms = serde_json::from_str(r#"{"preset":"ask"}"#).unwrap();
        assert_eq!(p.preset, PermPreset::Ask);
        assert_eq!(p.allowed_commands.len(), DEFAULT_ALLOWED_COMMANDS.len());
        let sent: AgentPerms =
            serde_json::from_str(r#"{"alwaysDenied":["nothing"],"allowedCommands":[]}"#).unwrap();
        let n = sent.normalized();
        assert_eq!(n.always_denied.len(), ALWAYS_DENIED.len());
        assert!(n.allowed_commands.is_empty(), "the user's own list is kept");
        assert_eq!(AgentPerms::default().preset, PermPreset::Usual);
    }

    /// Addendum §9.4: the agent names on the wire; a chat stored before it is a Claude Code
    /// chat; the divider item; what each agent can do here.
    #[test]
    fn agents_on_the_wire() {
        for (k, s) in [
            (AgentKind::Claude, "claude"),
            (AgentKind::Codex, "codex"),
            (AgentKind::Opencode, "opencode"),
            (AgentKind::Gemini, "gemini"),
        ] {
            assert_eq!(serde_json::to_value(k).unwrap(), json!(s));
            assert_eq!(k.as_str(), s);
        }
        let old: Chat =
            serde_json::from_value(json!({ "id": "c", "cwd": "C:\\x", "model": "sonnet" }))
                .unwrap();
        assert_eq!(old.agent, AgentKind::Claude);
        let d = serde_json::to_value(ChatItemBody::Divider {
            text: "CONTINUED WITH CODEX CLI · STARTS FRESH".into(),
        })
        .unwrap();
        assert_eq!(d["kind"], "divider");
        let info: AgentInfo = serde_json::from_value(json!({ "kind": "gemini" })).unwrap();
        assert!(
            info.can_start,
            "an agent can start a chat unless the host says otherwise"
        );
        assert_eq!(info.signed_in, SignedIn::Unknown);
        assert!(AgentKind::Claude.caps().permission_cards);
        for k in [AgentKind::Codex, AgentKind::Opencode, AgentKind::Gemini] {
            assert!(!k.caps().permission_cards, "{k}");
            assert!(k.caps().tool_cards && k.caps().resume && k.caps().terminal);
            let n = k.preset_notes();
            assert!(!n.ask.is_empty() && !n.usual.is_empty() && !n.everything.is_empty());
        }
        assert!(AgentKind::Gemini.caps().text_deltas && !AgentKind::Codex.caps().text_deltas);
        assert_eq!(
            AgentKind::Codex.declined_line(),
            "CODEX DID NOT RUN THIS · NOT ALLOWED IN THIS MODE"
        );
        assert!(AgentKind::Gemini.caution().is_some() && AgentKind::Codex.caution().is_none());
    }

    #[test]
    fn items_on_the_wire() {
        let item = ChatItem {
            id: "ci-1".into(),
            chat_id: "chat-1".into(),
            body: ChatItemBody::Permission {
                request_id: "perm-1".into(),
                tool: "Bash".into(),
                summary: "Run the tests".into(),
                detail: "npm test".into(),
                prefix: Some("npm test".into()),
                decision: None,
            },
            ..ChatItem::default()
        };
        assert!(item.is_waiting_permission());
        let v = serde_json::to_value(&item).unwrap();
        assert_eq!(v["body"]["kind"], "permission");
        assert_eq!(v["body"]["requestId"], "perm-1");
        assert_eq!(v["chatId"], "chat-1");
        let back: ChatItem = serde_json::from_value(v).unwrap();
        assert_eq!(back, item);
        let s = serde_json::to_value(ChatState::InTerminal {
            session_id: "term-3".into(),
        })
        .unwrap();
        assert_eq!(s, json!({ "kind": "inTerminal", "sessionId": "term-3" }));
        let footer: ChatItemBody = serde_json::from_value(json!({ "kind": "turnEnd" })).unwrap();
        assert_eq!(
            footer,
            ChatItemBody::TurnEnd {
                status: TurnStatus::Done,
                ms: 0,
                tokens: 0,
                message: None,
                cached: None,
            }
        );
    }
}
