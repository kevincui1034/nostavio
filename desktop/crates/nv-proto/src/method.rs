//! Request/response typing: each method is a marker type pairing its name, params and result.
//!
//! ```
//! use nv_proto::{Method, methods};
//! assert_eq!(methods::RolesList::NAME, "roles.list");
//! ```

use std::time::Duration;

use nv_core::{
    AgentInfo, AiUseView, BoardCandidate, BoardStatus, Chat, ChatItem, Device, Grant, ImportBatch,
    ImportReview, JobCard, JobDetail, JobPoint, LibraryAnswer, PastApplication, PortalNote,
    PortalSession, PostingSnapshot, RepoSource, RulesView, Settings, Skill, Tracking, UsageSummary,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::wire::*;
use nv_core::Application;

/// A wire method. `NAME` is the `method` string in `Req` frames.
pub trait Method: 'static {
    const NAME: &'static str;
    /// Methods allowed before the connection is authenticated (`hello`, `prove`, `pair.begin`).
    const PRE_AUTH: bool = false;
    /// How long a client waits for the response. `None`: the client's default
    /// (`ClientOptions::call_timeout`). Set on methods that run a Claude Code task, which can
    /// take minutes.
    const TIMEOUT: Option<Duration> = None;
    type Params: Serialize + DeserializeOwned + Send + 'static;
    type Result: Serialize + DeserializeOwned + Send + 'static;
}

macro_rules! methods {
    ($( $(#[$meta:meta])* $ty:ident = $name:literal $(pre_auth $pre:literal)? $(timeout_secs $secs:literal)? : $params:ty => $result:ty; )*) => {
        /// One marker type per wire method.
        pub mod methods {
            #[allow(unused_imports)]
            use super::*;
            $(
                $(#[$meta])*
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                pub struct $ty;
                impl Method for $ty {
                    const NAME: &'static str = $name;
                    $(const PRE_AUTH: bool = $pre;)?
                    $(const TIMEOUT: Option<Duration> = Some(Duration::from_secs($secs));)?
                    type Params = $params;
                    type Result = $result;
                }
            )*
        }
        /// Every method name, in table order.
        pub const METHOD_NAMES: &[&str] = &[$($name),*];

        /// The response limit (`Method::TIMEOUT`) of the method named `name`; `None` for the
        /// client's default, and for names that are not methods.
        pub fn timeout_of(name: &str) -> Option<Duration> {
            match name {
                $($name => <methods::$ty as Method>::TIMEOUT,)*
                _ => None,
            }
        }
    };
}

methods! {
    // ---- auth and stream
    /// First frame: local token, or a device id answered by a challenge.
    Hello = "hello" pre_auth true: HelloParams => HelloResult;
    /// Signature over the challenge nonce.
    Prove = "prove" pre_auth true: ProveParams => Welcome;
    /// A new device pairs with the host's one-time code; answered after host confirmation.
    PairBegin = "pair.begin" pre_auth true: PairBeginParams => Welcome;
    /// Start or resume the event stream.
    Subscribe = "subscribe": SubscribeParams => SubscribeResult;

    // ---- sys and settings
    SysStatus = "sys.status": Empty => HostStatus;
    SettingsGet = "settings.get": Empty => Settings;
    SettingsSet = "settings.set": SettingsSetParams => Settings;
    /// Create the dedicated Chrome profile and open it for the user's sign-ins.
    SetupChromeProfile = "setup.chrome_profile": Empty => ChromeStatus;
    /// Run Anthropic's installer for Claude Code (`CLAUDE_INSTALL_COMMAND`, nothing from the
    /// caller) in a host terminal the user watches; answers that terminal. One at a time: while
    /// it runs, the same terminal is answered again. When it ends the host looks for agents
    /// again (`agents.updated`, `sys.updated`). The window on the host PC only, never a paired
    /// device or a bare local-token connection; Windows hosts only.
    SetupInstallClaude = "setup.install_claude": Empty => TermSession;
    /// Open a host terminal on the Claude Code the host found, where the user signs in (Claude
    /// Code opens the browser page itself; nothing of the sign-in passes through Nostavio).
    /// When that terminal ends the host looks for agents again. Host PC only.
    SetupSignInClaude = "setup.sign_in_claude": Empty => TermSession;

    // ---- applications
    AppsList = "apps.list": AppsListParams => AppsPage;
    /// Paste one or more employer links.
    AppsAddLinks = "apps.add_links": AddLinksParams => AddResult;
    /// Add matched roles.
    AppsAddPosting = "apps.add_posting": AddPostingParams => AddResult;
    AppsAnswer = "apps.answer": AnswerParams => Application;
    /// Round 7: change an answer the form holds before approval (`ANSWERED FOR YOU` in the
    /// submit review): set on the page, read back, recorded as the user's and remembered.
    AppsEditAnswer = "apps.edit_answer": EditAnswerParams => Application;
    AppsApproveVersion = "apps.approve_version": ApproveVersionParams => Application;
    AppsApproveSubmit = "apps.approve_submit": AppIdParams => Application;
    AppsStop = "apps.stop": StopParams => Application;
    AppsRetry = "apps.retry": AppIdParams => Application;
    /// Settle an `Uncertain` application.
    AppsReconcile = "apps.reconcile": ReconcileParams => Application;
    /// The résumé PDF this application uploads (or uploaded): its own copy, with the posting
    /// keywords added under `All posting keywords`, else the version's PDF, under the upload name.
    AppsResumePdf = "apps.resume_pdf": AppIdParams => PdfFile;

    // ---- batch grants
    BatchCreate = "batch.create": BatchCreateParams => Grant;
    BatchApprove = "batch.approve": GrantIdParams => Grant;
    BatchRevoke = "batch.revoke": GrantIdParams => Grant;
    /// Every batch grant, newest first.
    GrantsList = "grants.list": Empty => Vec<Grant>;

    // ---- roles
    RolesList = "roles.list": RolesListParams => RolesPage;
    RolesRefresh = "roles.refresh": Empty => Empty;

    // ---- bank
    BankGet = "bank.get": Empty => BankSnapshot;
    /// Runs the `ImportResume` task (up to 10 minutes).
    BankImportResume = "bank.import_resume" timeout_secs 720: ImportResumeParams => Empty;
    BankUpdate = "bank.update": BankUpdateParams => BankSnapshot;
    /// Claude Code rebuilds a template file as Typst; the result is shown beside the original.
    /// Runs the `RebuildTemplate` task (up to 10 minutes) and renders the preview.
    BankRebuildTemplate = "bank.rebuild_template" timeout_secs 720: RebuildTemplateParams => TemplatePreview;
    /// Make a rebuilt template the active one (`Settings::template`).
    BankApproveTemplate = "bank.approve_template": ApproveTemplateParams => Settings;
    SkillsAdd = "skills.add": SkillAddParams => Skill;
    SkillsRemove = "skills.remove": SkillIdParams => Empty;
    SkillsConfirm = "skills.confirm": SkillConfirmParams => Skill;
    /// Drop a repository-proposed skill so the next sync does not propose it again.
    SkillsDismiss = "skills.dismiss": SkillIdParams => Empty;
    /// Clones or reads the repository and runs the `SummariseRepo` task (up to 5 minutes).
    /// Round 4: a folder without git or a repository without commits is read from its files;
    /// `mergedInto` names the existing project it attached to.
    ReposConnect = "repos.connect" timeout_secs 480: RepoConnectParams => RepoConnectResult;
    /// As `repos.connect` when the repository changed.
    ReposSync = "repos.sync" timeout_secs 480: RepoIdParams => RepoSource;
    ReposRemove = "repos.remove": RepoIdParams => Empty;
    AnswersSet = "answers.set": AnswersSetParams => LibraryAnswer;
    /// A version's PDF bytes (remote clients cannot read the host's disk).
    VersionsPdf = "versions.pdf": VersionIdParams => PdfFile;

    // ---- usage
    UsageGet = "usage.get": Empty => UsageSummary;

    // ---- website
    /// Store the host's website token for the status upload (the real window on the host PC
    /// only; empty clears).
    WebsiteSetToken = "website.set_token": WebsiteTokenParams => Empty;

    // ---- terminals
    TermList = "term.list": Empty => Vec<TermSession>;
    TermOpen = "term.open": TermOpenParams => TermSession;
    TermAttach = "term.attach": TermIdParams => TermAttachResult;
    TermInput = "term.input": TermInputParams => Empty;
    TermResize = "term.resize": TermResizeParams => Empty;
    TermClose = "term.close": TermIdParams => Empty;

    // ---- takeover
    TabTakeoverStart = "tab.takeover_start": AppIdParams => TakeoverInfo;
    TabInput = "tab.input": TabInputParams => Empty;
    TabTakeoverEnd = "tab.takeover_end": AppIdParams => Empty;

    // ---- pairing and devices
    /// Show a one-time code on the host (local window only).
    PairStart = "pair.start": Empty => PairCode;
    /// The host user accepts or declines a `pair.requested` device (local window only).
    PairConfirm = "pair.confirm": PairConfirmParams => PairConfirmResult;
    DevicesList = "devices.list": Empty => Vec<Device>;
    DevicesRevoke = "devices.revoke": DeviceIdParams => Device;

    // ---- round 3: the jobs catalog (`nostavio-jobs-portals-build.md` §3)
    /// One page of jobs; facets when asked. Served from the host's read-only connection.
    JobsSearch = "jobs.search": JobsSearchParams => JobsPage;
    /// The field drawing's dots (at most `JOB_POINTS_MAX`).
    JobsPoints = "jobs.points": JobsPointsParams => Vec<JobPoint>;
    JobsGet = "jobs.get": JobKeyParams => JobDetail;
    /// The same mark on up to `JOBS_MARK_MAX` jobs; their cards after it.
    JobsMark = "jobs.mark": JobsMarkParams => Vec<JobCard>;
    /// The user looked at the Jobs page (the `NEW` tally starts again).
    JobsSeen = "jobs.seen": Empty => Empty;

    // ---- round 3: boards and companies
    BoardsList = "boards.list": Empty => Vec<BoardStatus>;
    /// What a careers page link is, for the live preview. Never fetches it.
    BoardsResolve = "boards.resolve": BoardUrlParams => BoardCandidate;
    /// Add a board and sweep it once (a paired device may not set `domain`).
    BoardsAdd = "boards.add" timeout_secs 90: BoardAddParams => BoardStatus;
    BoardsRemove = "boards.remove": BoardKeyParams => Empty;
    /// Cached icons only (never a fetch); at most `COMPANY_ICONS_MAX` ids.
    CompaniesIcons = "companies.icons": CompanyIconsParams => Vec<CompanyIcon>;
    /// Set a company's domain (host PC only).
    CompaniesSetDomain = "companies.set_domain": CompanyDomainParams => Empty;

    // ---- round 3: tracking
    TrackingList = "tracking.list": Empty => Vec<Tracking>;
    TrackingSet = "tracking.set": TrackingSetParams => Tracking;
    /// The posting as it was when the application was sent (or is now, until then).
    AppsSnapshot = "apps.snapshot": AppIdParams => PostingSnapshot;
    /// Every application with its tracking, as a file.
    AppsExport = "apps.export" timeout_secs 120: ExportParams => ExportFile;

    // ---- round 3: portals
    PortalNotesList = "portal_notes.list": Empty => Vec<PortalNote>;
    PortalNotesDecide = "portal_notes.decide": NoteDecideParams => PortalNote;
    PortalNotesAdd = "portal_notes.add": NoteAddParams => PortalNote;
    PortalNotesRemove = "portal_notes.remove": NoteIdParams => Empty;
    SessionsList = "sessions.list": Empty => Vec<PortalSession>;
    /// Switch a company site to automatic (host PC only).
    SessionsSetTrust = "sessions.set_trust": SessionTrustParams => PortalSession;

    // ---- round 4: the bank (`nostavio-port-fixes.md` §2.3)
    /// Confirm proposed skills (`ids` empty: every proposed one). The bank after.
    BankConfirmSkills = "bank.confirm_skills": SkillIdsParams => BankSnapshot;
    /// Dismiss proposed skills (`ids` empty: every proposed one), as `skills.dismiss` does for
    /// one. The bank after.
    BankDismissSkills = "bank.dismiss_skills": SkillIdsParams => BankSnapshot;
    /// Confirm proposed bullets of one note (`bulletIds` empty: every proposed one in it).
    BankConfirmBullets = "bank.confirm_bullets": BulletIdsParams => BankSnapshot;
    /// Remove one bullet from a note (confirmed or proposed).
    BankRemoveBullet = "bank.remove_bullet": BulletIdParams => BankSnapshot;

    // ---- round 5: bring your work in (`nostavio-round5-build.md` §2.5; host area C)
    /// Read one source with the rules (never AI). A paired device must upload the file.
    ImportRead = "import.read" timeout_secs 300: ImportReadParams => ImportBatch;
    /// The résumé fallback: one Claude run, behind `AI USE` (`importFallback`).
    ImportReadWithAi = "import.read_with_ai" timeout_secs 720: ImportAiParams => ImportBatch;
    /// Merge batches against the bank into one review list.
    ImportReviewBatches = "import.review": ImportReviewParams => ImportReview;
    /// Apply the selected rows; application rows become history rows.
    ImportApply = "import.apply": ImportApplyParams => ImportApplied;
    /// Find project folders by `ScanRules` and read their fact cards (host PC only).
    ImportFindProjects = "import.find_projects" timeout_secs 300: Empty => ImportBatch;
    /// Ask the running project scan to stop; it answers its own call with what it found so far
    /// (host PC only). Nothing running: nothing happens.
    ImportStopFind = "import.stop_find": Empty => Empty;
    /// A GitHub user's repositories (public API, cached; private ones through the PC's `gh`).
    ImportGithub = "import.github" timeout_secs 180: ImportGithubParams => ImportBatch;
    /// Draft bullets from fact cards in one batched small-model run, behind `AI USE`.
    ImportDraftBullets = "import.draft_bullets" timeout_secs 720: DraftBulletsParams => BankSnapshot;
    /// Past applications (imported tracker rows), newest import first.
    HistoryList = "history.list": Empty => Vec<PastApplication>;
    HistoryRemove = "history.remove": HistoryIdParams => Empty;
    RulesGet = "rules.get": Empty => RulesView;
    /// A paired device may not change the scan rules.
    RulesSet = "rules.set": RulesSetParams => RulesView;
    RulesReset = "rules.reset": RulesResetParams => RulesView;
    /// The whole set as one JSON file.
    RulesExport = "rules.export": Empty => ExportFile;
    RulesImport = "rules.import": RulesImportParams => RulesView;
    /// The AI switches and today's count and tokens per use.
    AiUseGet = "ai_use.get": Empty => AiUseView;
    AiUseSet = "ai_use.set": AiUseSetParams => AiUseView;

    // ---- round 5: the Chat tab (`nostavio-chat-permissions.md` §7; host area D)
    ChatList = "chat.list": Empty => Vec<Chat>;
    ChatGet = "chat.get": ChatIdParams => ChatView;
    ChatNew = "chat.new": ChatNewParams => Chat;
    /// Start a turn; returns at once (items follow as `chat.item`).
    ChatSend = "chat.send": ChatSendParams => Chat;
    /// Kill the running turn's process tree; the turn reads `STOPPED`.
    ChatStop = "chat.stop": ChatIdParams => Chat;
    /// Answer a permission card (a bare local-token connection may not: area D).
    ChatDecide = "chat.decide": ChatDecideParams => ChatItem;
    ChatRename = "chat.rename": ChatRenameParams => Chat;
    /// Remove a chat and its items (never Claude Code's own transcript).
    ChatRemove = "chat.remove": ChatIdParams => Empty;
    /// `claude --resume <id>` in the Terminals tab; the chat is locked until it ends.
    ChatOpenTerminal = "chat.open_terminal": ChatIdParams => TermSession;
    /// `Bring it back` from the terminal.
    ChatRelease = "chat.release": ChatIdParams => Chat;
    AgentPermsGet = "agent_perms.get": Empty => AgentPermsView;
    /// Host PC only (and never from a bare local-token connection: area D).
    AgentPermsSet = "agent_perms.set": AgentPermsSetParams => AgentPermsView;

    // ---- round 5 addendum: any detected agent (`nostavio-chat-permissions.md` §9.4)
    /// The agent CLIs detected on the host (cached; only detected ones).
    AgentsList = "agents.list": Empty => Vec<AgentInfo>;
    /// Look again (PATH, install folders, `--version`, sign-in, models); `agents.updated`
    /// follows. Each probe has a three-second limit.
    AgentsRefresh = "agents.refresh" timeout_secs 60: Empty => Vec<AgentInfo>;
    /// The chat's model from its next turn.
    ChatSetModel = "chat.set_model": ChatSetModelParams => Chat;
    /// Continue the chat on another agent: a `divider` item, a new session next turn.
    ChatSetAgent = "chat.set_agent": ChatSetAgentParams => Chat;

    // ---- round 6: Nostavio's own automation on any agent (`nostavio-automation-agents.md`)
    /// `AUTOMATION RUNS ON`: which agent runs each use. Returns the settings as stored.
    AutomationSet = "automation.set": AutomationSetParams => Settings;
    /// Run the confinement check on a detected agent (about twelve real turns on its own plan):
    /// `automation.check_progress` per step, `automation.check_finished` at the end. Records a
    /// pass only for a full pass. Host PC only; never from a bare local-token connection.
    AutomationCheckConfinement = "automation.check_confinement" timeout_secs 4200: CheckConfinementParams => CheckSummary;
    /// Stop the running check (nothing is recorded). Nothing running: nothing happens.
    AutomationCancelCheck = "automation.cancel_check": Empty => Empty;

    // ---- Web view (`nostavio-web-view-link.md` §2, §4)
    /// Turn Web view on: the host makes its own website token, asks the website for a code
    /// (`/api/link/start`) and waits for the user to sign in there. Host PC only, never from a
    /// bare local-token connection. Linking already: the same code, no new request.
    WebsiteLinkStart = "website.link_start" timeout_secs 45: Empty => LinkStartResult;
    /// The pending link's code, page and expiry (`null` when none), for the real window on the
    /// host PC only (the page shows the code again after leaving Settings or a reload).
    WebsiteLinkView = "website.link_view": Empty => Option<PendingLink>;
    /// Stop waiting for the sign-in and forget the code (host PC only).
    WebsiteLinkCancel = "website.link_cancel" timeout_secs 45: Empty => WebViewStatus;
    /// Turn Web view off: tell the website (`/api/link/unlink`), then forget the token, the
    /// status address and anything waiting to be sent, whatever the website answered (host PC
    /// only).
    WebsiteUnlink = "website.unlink" timeout_secs 45: Empty => WebViewStatus;
    /// Web view: the GitHub projects the host found by itself, waiting for the import review;
    /// taking them hands them over once.
    ImportTakeFound = "import.take_found": Empty => Vec<FoundImport>;
    /// Security round (H7): `Look up` or `Not now` on the GitHub name a re-check showed
    /// (`WebViewStatus::github_offer`). Host PC only, never from a bare local-token connection.
    WebsiteGithubOffer = "website.github_offer": GithubOfferParams => WebViewStatus;
}

/// Whether `name` may be called before authentication.
pub fn is_pre_auth(name: &str) -> bool {
    matches!(name, "hello" | "prove" | "pair.begin")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_pre_auth_matches() {
        let mut names = METHOD_NAMES.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), METHOD_NAMES.len());
        assert_eq!(<methods::SysStatus as Method>::TIMEOUT, None);
        assert_eq!(
            timeout_of("bank.import_resume"),
            <methods::BankImportResume as Method>::TIMEOUT
        );
        assert_eq!(timeout_of("sys.status"), None);
        assert_eq!(timeout_of("no.such"), None);
        assert_eq!(
            <methods::RolesRefresh as Method>::TIMEOUT,
            None,
            "returns at once"
        );
        for t in [
            <methods::BankImportResume as Method>::TIMEOUT,
            <methods::BankRebuildTemplate as Method>::TIMEOUT,
            <methods::ReposConnect as Method>::TIMEOUT,
            <methods::ReposSync as Method>::TIMEOUT,
            // Round 5: a scan, a read with Claude, a batched draft.
            <methods::ImportRead as Method>::TIMEOUT,
            <methods::ImportReadWithAi as Method>::TIMEOUT,
            <methods::ImportFindProjects as Method>::TIMEOUT,
            <methods::ImportDraftBullets as Method>::TIMEOUT,
        ] {
            assert!(t.is_some_and(|t| t >= Duration::from_secs(5 * 60)), "{t:?}");
        }
        const {
            assert!(<methods::Hello as Method>::PRE_AUTH);
            assert!(<methods::PairBegin as Method>::PRE_AUTH);
            assert!(!<methods::SysStatus as Method>::PRE_AUTH);
        }
        for n in METHOD_NAMES {
            let pre = [
                methods::Hello::NAME,
                methods::Prove::NAME,
                methods::PairBegin::NAME,
            ]
            .contains(n);
            assert_eq!(is_pre_auth(n), pre, "{n}");
        }
    }
}
