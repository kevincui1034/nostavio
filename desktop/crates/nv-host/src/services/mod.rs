//! One module per concern. Each is a seam: its owner changes the methods in place without
//! touching the server, the router or the other services. Every wire method is implemented.
//!
//! | Module | Concern | Wire methods |
//! |---|---|---|
//! | [`queue`] | persistent queue, pacing, backoff, batch grants | `apps.add_links/add_posting/answer/approve_*/stop/retry/reconcile`, `batch.*` |
//! | [`runloop`] | one application at a time through `nv_core::flow::step` | (driven by `queue`) |
//! | [`bank`] | résumé import, template rebuild, bank edits, skills, repositories, answers | `bank.import_resume/update/rebuild_template/approve_template`, round 4 `bank.confirm_skills/dismiss_skills/confirm_bullets/remove_bullet`, `skills.*`, `repos.*`, `answers.set` |
//! | [`feed`] | scheduled board refresh and ranking | `roles.refresh` |
//! | [`terminals`] | portable-pty sessions with stored scrollback | `term.*` |
//! | [`takeover`] | screencast out, input in, one controller | `tab.*` |
//! | [`pairing`] | one-time codes, device challenge, revocation, the Tailscale listener | `pair.*`, `devices.revoke`, device `hello`/`prove` |
//! | [`setup`] | first-run steps that change the PC | `setup.chrome_profile` |
//! | [`tray`] | tray icon: Open, Pause queue, Quit | |
//! | [`awake`] | keep the PC awake while the queue runs | |
//! | [`status_upload`] | id, employer, role, stage, timestamp to `status_upload_url` | `website.set_token` |
//! | [`system`] | Claude Code and Chrome probes (cached), run tuning, the lazy Chrome | (`sys.status`) |
//! | [`net`] | the listeners' limits, Tailscale detection, the device listener's lifecycle | |
//!
//! Round 3 (`nostavio-jobs-portals-build.md` §3; owners in brackets, stubs until they land):
//!
//! | Module | Concern | Wire methods |
//! |---|---|---|
//! | [`jobs`] (A) | the catalog: search, points, detail, marks; the catalog status | `jobs.*` |
//! | [`boards`] (B) | boards the feed reads | `boards.*` |
//! | [`companies`] (B) | cached icons, company domains | `companies.*` |
//! | [`tracking`] (B) | outcome, notes, follow-up, snapshot, export; the run loop's hooks | `tracking.*`, `apps.snapshot`, `apps.export` |
//! | [`sessions`] (E) | company-site sessions and trust | `sessions.*` |
//! | [`portal_notes`] (E) | notes learned per company site | `portal_notes.*` |
//!
//! Round 5 (`nostavio-round5-build.md` §1; owners in brackets, stubs until they land):
//!
//! | Module | Concern | Wire methods |
//! |---|---|---|
//! | [`import`] (C) | readers, the review, apply, the project finder, GitHub, draft bullets, history | `import.*`, `history.*` |
//! | [`rules`] (C) | the import rules as data | `rules.*` |
//! | [`ai_use`] (C) | the AI switches and today's counts | `ai_use.*` |
//! | [`chat`] (D) | the Chat tab: one CLI process per turn, items, permission cards | `chat.*` |
//! | [`agent_perms`] (D) | what Claude may do (host PC only) | `agent_perms.*` |
//! | [`agents`] (addendum) | the agent CLIs detected on this PC, for the chat picker | `agents.*` |
//!
//! Round 6 (`nostavio-automation-agents.md`):
//!
//! | Module | Concern | Wire methods |
//! |---|---|---|
//! | [`automation`] | which agent runs each use, its task mode, structured answers, probe passes, the confinement check | `automation.set`, `automation.check_confinement`, `automation.cancel_check` |
//!
//! Web view (`nostavio-web-view-link.md`):
//!
//! | Module | Concern | Wire methods |
//! |---|---|---|
//! | [`web_view`] | the link to the user's account on the Nostavio website (off by default), its re-check, the GitHub look-up on connect | `website.link_start`, `website.link_cancel`, `website.unlink`, `import.take_found` |
//!
//! Owner: nv-host.

pub mod agent_perms;
pub mod agents;
pub mod ai_use;
pub mod automation;
pub mod awake;
pub mod bank;
pub mod boards;
pub mod chat;
pub mod companies;
pub mod feed;
pub mod import;
pub mod jobs;
pub mod net;
pub mod pairing;
pub mod portal_notes;
pub mod queue;
pub mod rules;
pub mod runloop;
pub mod sessions;
pub mod setup;
pub mod status_upload;
pub mod system;
pub mod takeover;
pub mod terminals;
pub mod tracking;
pub mod tray;
pub mod web_view;

/// Every service, created once at start.
#[derive(Default)]
pub struct Services {
    pub queue: queue::Queue,
    pub runloop: runloop::RunLoop,
    pub bank: bank::BankOps,
    pub feed: feed::FeedService,
    pub terminals: terminals::Terminals,
    pub takeover: takeover::Takeover,
    pub pairing: pairing::Pairing,
    pub setup: setup::Setup,
    pub awake: awake::KeepAwake,
    pub status_upload: status_upload::StatusUpload,
    /// Claude Code and Chrome state, run tuning, the lazily started Chrome (host core).
    pub system: system::System,
    /// Listener limits and the Tailscale-facing device listener (host periphery).
    pub net: net::Net,
    // Round 3.
    pub jobs: jobs::JobsService,
    pub boards: boards::BoardsService,
    pub companies: companies::CompaniesService,
    pub tracking: tracking::TrackingService,
    pub sessions: sessions::SessionsService,
    pub portal_notes: portal_notes::PortalNotesService,
    // Round 5.
    pub import: import::ImportService,
    pub rules: rules::RulesService,
    pub ai_use: ai_use::AiUseService,
    pub chat: chat::ChatService,
    pub agent_perms: agent_perms::AgentPermsService,
    // Round 5 addendum.
    pub agents: agents::AgentsService,
    // Round 6.
    pub automation: automation::AutomationService,
    // Web view (`nostavio-web-view-link.md`).
    pub web_view: web_view::WebView,
}
