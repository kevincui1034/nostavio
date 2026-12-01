//! Params and results for every method (build spec section 10). Field names are camelCase on
//! the wire. Domain types come from `nv_core::types`.

use nv_core::{
    AgentKind, AgentPerms, AiUse, AppSource, Application, ApplicationProfile, CatalogStatus, Chat,
    ChatItem, ColumnMap, CoverPoint, Device, DeviceKind, Identity, ImportBatch, ImportReview,
    ImportSource, JobCard, JobFacets, JobFilters, JobMarkAction, JobSort, LibraryAnswer,
    PermissionDecision, Portal, PortalNoteKind, PostingKey, ProjectNote, RankedPosting, RepoKind,
    RepoSource, ResumeVersion, RuleSet, RuleTable, Settings, SkillCategory, TenantTrust, Timestamp,
    TrackingPatch, Voice, WorkspaceView,
};
use serde::{Deserialize, Serialize};

use crate::bytes::Bytes;

/// No params / no result: `{}` (a `null` params value is accepted too).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Empty {}

// ---------------------------------------------------------------- auth

/// Who is connecting.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    /// `nostavio` (window), `nostavio-ios`...
    pub name: String,
    pub version: String,
    /// `windows`, `ios`...
    pub platform: String,
}

/// First frame of every connection. Local window: `token` from the endpoint file. Paired
/// device: `device_id`, answered by a `Challenge`, then `prove`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HelloParams {
    pub proto: u32,
    pub client: ClientInfo,
    pub device_id: Option<String>,
    pub token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HelloResult {
    /// Authenticated (local token).
    Welcome(Welcome),
    /// Sign `auth::challenge_payload(nonce)` with the device key and send `prove`.
    Challenge { nonce: Bytes },
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProveParams {
    /// Ed25519 signature over `auth::challenge_payload(nonce)`.
    pub signature: Bytes,
}

/// The connection is authenticated.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Welcome {
    pub host_name: String,
    pub host_version: String,
    pub proto: u32,
    /// The paired device (`None` for the local window).
    pub device_id: Option<String>,
    /// Latest event seq at the time of welcome.
    pub head_seq: u64,
    /// The host runs on the demo workspace.
    pub demo: bool,
    /// The host runs in sandbox mode (`nostavio-host --sandbox`): the real pipeline against
    /// local, fictional replica forms; nothing leaves the PC.
    #[serde(default)]
    pub sandbox: bool,
}

/// Unauthenticated: a new device asks to pair with the code shown on the host. The response
/// arrives only after the host user confirms (`pair.confirm`), and authenticates the connection.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PairBeginParams {
    pub proto: u32,
    pub client: ClientInfo,
    pub code: String,
    pub device_name: String,
    pub kind: DeviceKind,
    /// Ed25519 public key, base64.
    pub public_key: String,
}

/// Start (or resume) the event stream. Missed durable events (`seq > since`) are replayed as
/// `Evt` frames after this response, then live events follow. `since: None` replays nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SubscribeParams {
    pub since: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SubscribeResult {
    pub head_seq: u64,
    /// How many events will be replayed.
    pub replay: u32,
    /// The requested `since` was pruned from the journal (`Store::missed_pruned`): the replay
    /// is incomplete, so the client reloads its state instead of trusting it.
    #[serde(default)]
    pub refetch: bool,
}

// ---------------------------------------------------------------- sys

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct QueueStatus {
    pub paused: bool,
    /// The one active application, if any.
    pub active: Option<String>,
    pub queued: u32,
    pub needs_you: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeStatus {
    pub found: bool,
    pub version: Option<String>,
    /// `None` until checked.
    pub signed_in: Option<bool>,
    /// How the user signed in (`subscription`, `apiKey`, `apiKeyHelper`, `thirdParty`,
    /// `unknown`), when signed in. Never a token.
    #[serde(default)]
    pub method: Option<String>,
    /// The Chrome integration can be used: true only for a subscription sign-in.
    #[serde(default)]
    pub chrome_capable: Option<bool>,
}

/// The line `setup.install_claude` runs in a Windows PowerShell terminal on the host: the
/// Windows install command from Anthropic's Claude Code setup instructions
/// (<https://code.claude.com/docs/en/setup>), unchanged. It needs no administrator rights. The
/// host runs this constant and nothing a client sends; the window shows it before the user
/// starts it (`HostStatus::claude_install_command`).
pub const CLAUDE_INSTALL_COMMAND: &str = "irm https://claude.ai/install.ps1 | iex";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChromeStatus {
    pub found: bool,
    pub version: Option<String>,
    /// The dedicated profile exists.
    pub profile_ready: bool,
    /// One line about which agent drives the page, when it is not what the settings ask for
    /// (`Settings::browser_agent = ClaudeInChrome` without a subscription sign-in falls back to
    /// Nostavio's own tools), or when the experimental Claude in Chrome path is in use.
    #[serde(default)]
    pub browser_agent_note: Option<String>,
}

/// Whether application status goes to the website's dashboard. The token itself is never
/// returned by any method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StatusUploadState {
    /// No upload address or no website token (the default).
    #[default]
    Off,
    /// Both are set; the last upload (if any) went through.
    Ready,
    /// Both are set, but the last upload failed or the address is not https.
    Failing,
}

/// `sys.status`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostStatus {
    pub host_name: String,
    pub host_version: String,
    pub proto: u32,
    pub started_at: Timestamp,
    pub now: Timestamp,
    pub head_seq: u64,
    pub queue: QueueStatus,
    pub claude: ClaudeStatus,
    pub chrome: ChromeStatus,
    pub resume_imported: bool,
    pub usage_today_tokens: u64,
    pub demo: bool,
    /// Every address the host listens on (`127.0.0.1:51234`, the Tailscale one).
    #[serde(default)]
    pub listen_addrs: Vec<String>,
    /// The Tailscale-facing listener (`100.x.y.z:7420`), when Tailscale is up.
    #[serde(default)]
    pub tailscale_addr: Option<String>,
    /// Sandbox mode (see `Welcome::sandbox`). The window labels the host as it labels demo.
    #[serde(default)]
    pub sandbox: bool,
    #[serde(default)]
    pub status_upload: StatusUploadState,
    /// Round 3: the jobs catalog's work in progress (`INDEXING 3,200 OF 6,500`).
    #[serde(default)]
    pub catalog: CatalogStatus,
    /// Round 5: the GitHub CLI (`gh`) is on this PC and signed in to github.com, read from its
    /// own files (no command is run, nothing is sent): the import's private-repositories switch
    /// is offered only then. Always false in the sandbox and the demo.
    #[serde(default)]
    pub gh_signed_in: bool,
    /// Web view (`nostavio-web-view-link.md` §4): this PC's link to the user's account on the
    /// Nostavio website. Never carries the PC's website token or its hash.
    #[serde(default)]
    pub web_view: WebViewStatus,
    /// What `Install Claude Code` runs on this host ([`CLAUDE_INSTALL_COMMAND`]), where the
    /// host offers it: Windows, outside the demo and the sandbox. `None`: the window links to
    /// Anthropic's instructions instead. The window shows this line before the user starts it.
    #[serde(default)]
    pub claude_install_command: Option<String>,
}

/// Web view's state: `off` (the default: nothing is sent, no request is made), `linking` (a
/// code is shown and the host waits for the user to sign in on the website), `on` (connected:
/// the status upload sends), `failing` (the link could not be made, or sending fails).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WebViewState {
    #[default]
    Off,
    Linking,
    On,
    Failing,
}

/// `sys.status.webView`, which every client sees (a paired device, a bare local-token
/// connection): never the code or the page to open (those only through the bridge-only
/// `website.link_start` and `website.link_view`), never the token. While `linking`: when the
/// code expires. While `on` (or `failing` after being on): the account and the PC's name as the
/// website has them, and when a status line last went through. `problem`: one plain sentence,
/// or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct WebViewStatus {
    pub state: WebViewState,
    pub expires_at: Option<Timestamp>,
    pub account: Option<String>,
    pub pc_name: Option<String>,
    pub last_sent_at: Option<Timestamp>,
    pub problem: Option<String>,
    /// Security round (H7): a GitHub name the website's re-check shows that is not the one the
    /// link's first approval gave. It is never looked up by itself: Settings › Web view asks
    /// `Your account now shows the GitHub name <name>. Look up its projects?`, and only the real
    /// window on the host PC answers (`website.github_offer`).
    pub github_offer: Option<String>,
}

/// `website.github_offer`: the answer to [`WebViewStatus::github_offer`] (`Look up` is
/// `lookUp: true`, `Not now` false). Host PC only, never from a bare local-token connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct GithubOfferParams {
    pub look_up: bool,
}

/// Web view: the pending link's code (`ABCD-EFGH`), the website page to open (checked by the
/// host to be on the website's own origin) and when it expires. Only the real window on the
/// host PC gets it (`website.link_start`, `website.link_view`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct PendingLink {
    pub user_code: String,
    pub verify_url: String,
    pub expires_at: Timestamp,
}

/// `website.link_start`: Web view's state, and the pending link when one was made (or was
/// already waiting).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct LinkStartResult {
    pub web_view: WebViewStatus,
    pub link: Option<PendingLink>,
}

/// Web view: projects the host found on GitHub by itself (the linked account's GitHub user
/// name, rules only), waiting for the window to put them in the import review
/// (`import.take_found`). `title`: `Projects found on GitHub for <user>`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FoundImport {
    pub user: String,
    pub title: String,
    pub batch: ImportBatch,
    pub at: Timestamp,
    /// Security round (H7): where the GitHub name came from, in one plain sentence the review
    /// shows under its title (the link's first approval, or a later re-check the user chose to
    /// look up). Empty in batches kept before this round.
    pub from: String,
}

/// `website.set_token`: the host's token for the status upload (local window only). An empty
/// token clears it. Stored on the host; never returned.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WebsiteTokenParams {
    pub token: String,
}

/// Never prints the token.
impl std::fmt::Debug for WebsiteTokenParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebsiteTokenParams")
            .field(
                "token",
                &if self.token.is_empty() {
                    ""
                } else {
                    "<redacted>"
                },
            )
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SettingsSetParams {
    pub settings: Settings,
}

// ---------------------------------------------------------------- applications

/// The list's filter chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AppFilter {
    #[default]
    All,
    /// Shown as `NeedsYou`, `ReadyToSubmit`, `Uncertain` (`Application::shown_status`: a
    /// `Submitting` application waiting for the user's own submit counts as `NeedsYou`).
    NeedsYou,
    /// Shown as `Submitting`, `Submitted`.
    Sent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AppsListParams {
    pub filter: AppFilter,
    /// 0-based.
    pub page: u32,
    /// 0 means the host default (100).
    pub size: u32,
}

/// Most recently updated first.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AppsPage {
    pub items: Vec<Application>,
    pub total: u32,
    pub page: u32,
    pub size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AddLinksParams {
    pub links: Vec<String>,
    /// Where the links came from (round 3; tracking's `FROM LINK`). Default `link`.
    #[serde(default = "source_link")]
    pub source: AppSource,
}

fn source_link() -> AppSource {
    AppSource::Link
}

fn source_pad() -> AppSource {
    AppSource::Pad
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AddPostingParams {
    /// From the matched roles view (`Add 3`), the Jobs page (`Launch`) or a company's roles.
    pub keys: Vec<PostingKey>,
    /// Where they came from (round 3). Default `pad` (the launch pad, the only caller before).
    #[serde(default = "source_pad")]
    pub source: AppSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RejectedLink {
    pub link: String,
    pub reason: String,
    /// Round 5: refused once because the job was applied to before (`reason` says when and
    /// as what); launching it again applies. The window asks inline from this flag.
    #[serde(default)]
    pub applied_before: bool,
}

/// Result of adding links or postings. A link that resolves to an existing application's key
/// lands in `existing`, never a duplicate.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AddResult {
    pub added: Vec<Application>,
    pub existing: Vec<Application>,
    pub rejected: Vec<RejectedLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AnswerParams {
    pub application_id: String,
    pub need_id: String,
    pub value: String,
    /// Also save it to the answer library.
    pub save: bool,
}

/// Round 7: `apps.edit_answer`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EditAnswerParams {
    pub application_id: String,
    /// The answer's question as the application holds it (`Answer::question`).
    pub question: String,
    /// The new value: one of the field's options when it has any.
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ApproveVersionParams {
    pub application_id: String,
    pub version_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AppIdParams {
    pub application_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StopParams {
    pub application_id: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReconcileParams {
    pub application_id: String,
    /// What the user saw on the site.
    pub submitted: bool,
    pub confirmation_id: Option<String>,
}

// ---------------------------------------------------------------- batch

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BatchCreateParams {
    pub name: String,
    pub application_ids: Vec<String>,
    pub expires: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GrantIdParams {
    pub grant_id: String,
}

// ---------------------------------------------------------------- roles

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RolesListParams {
    /// 0-based.
    pub page: u32,
    /// 0 means the host default ([`ROLES_PAGE_SIZE`]).
    pub size: u32,
}

/// The default `roles.list` page size, used by the host and every client.
pub const ROLES_PAGE_SIZE: u32 = 30;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RolesPage {
    /// Best fit first.
    pub items: Vec<RankedPosting>,
    pub total: u32,
    pub page: u32,
    pub size: u32,
    /// Boards the feed reads (`FROM 42 BOARDS`).
    pub boards: u32,
    pub updated_at: Option<Timestamp>,
}

// ---------------------------------------------------------------- bank

/// `bank.get` and `bank.updated`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BankSnapshot {
    pub view: WorkspaceView,
    pub versions: Vec<ResumeVersion>,
    pub repos: Vec<RepoSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ImportResumeParams {
    /// Path on the host (PDF or DOCX). The user's own Claude Code reads it.
    pub path: String,
}

/// One edit to the bank. Changing a note's facts marks versions built on it stale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // one message; boxing would only complicate matching
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BankPatch {
    Identity { identity: Identity },
    Profile { profile: ApplicationProfile },
    Voice { voice: Voice },
    UpsertNote { note: ProjectNote },
    RemoveNote { note_id: String },
    UpsertCoverPoint { point: CoverPoint },
    RemoveCoverPoint { point_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BankUpdateParams {
    pub patch: BankPatch,
}

/// `bank.rebuild_template`: a template file on the host for Claude Code to rebuild as Typst.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RebuildTemplateParams {
    /// Path on the host (PDF, DOCX or TeX).
    pub path: String,
    /// Round 5: the person said yes to this run (`AI USE` `templateRebuild` on `Ask`); without
    /// it an asking gate refuses with `conflict`, as `import.read_with_ai` does.
    #[serde(default)]
    pub confirm: bool,
}

/// The rebuilt template beside the original, for the user to compare.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TemplatePreview {
    pub template_id: String,
    /// First page of the original, as PNG.
    pub original_png: Bytes,
    /// First page of a sample résumé in the rebuilt template, as PNG.
    pub rebuilt_png: Bytes,
    /// The original file on the host (a local window can open it; meaningless elsewhere).
    #[serde(default)]
    pub original_path: Option<String>,
    /// The sample résumé rendered in the rebuilt template, as a PDF on the host.
    #[serde(default)]
    pub preview_path: Option<String>,
}

/// `bank.approve_template`: make a rebuilt template the active one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ApproveTemplateParams {
    pub template_id: String,
    /// Bullets run the full line width (no hanging indent).
    pub full_line_bullets: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VersionIdParams {
    pub version_id: String,
}

/// `versions.pdf` and `apps.resume_pdf`: a PDF, for clients that cannot read the host's disk.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PdfFile {
    pub file_name: String,
    pub pdf: Bytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkillAddParams {
    pub name: String,
    /// `None`: the lexicon's category, else `Tools/Platforms`.
    pub category: Option<SkillCategory>,
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkillIdParams {
    pub skill_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkillConfirmParams {
    pub skill_id: String,
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RepoConnectParams {
    /// Local folder or clone URL the user can already clone.
    pub source: String,
    pub kind: RepoKind,
}

/// `repos.connect`'s result (round 4): the source, and the existing project it attached to.
/// On the wire the source's own fields plus `mergedInto` (a client that reads a `RepoSource`
/// still reads it).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RepoConnectResult {
    #[serde(flatten)]
    pub source: RepoSource,
    /// The note id of the existing project the repository attached to (its name matched);
    /// `None` when a new project was made for it. Either way its bullets arrive proposed.
    #[serde(default)]
    pub merged_into: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RepoIdParams {
    pub repo_id: String,
}

/// `bank.confirm_skills` and `bank.dismiss_skills` (round 4). Skill ids; an empty list means
/// every proposed (unconfirmed) skill.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkillIdsParams {
    #[serde(default)]
    pub ids: Vec<String>,
}

/// `bank.confirm_bullets` (round 4): bullets of one note; an empty `bullet_ids` means every
/// proposed (unconfirmed) bullet in that note.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BulletIdsParams {
    pub note_id: String,
    #[serde(default)]
    pub bullet_ids: Vec<String>,
}

/// `bank.remove_bullet` (round 4): one bullet of one note, confirmed or proposed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BulletIdParams {
    pub note_id: String,
    pub bullet_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AnswersSetParams {
    /// Upsert by `id`.
    pub answer: LibraryAnswer,
    /// Remove instead.
    #[serde(default)]
    pub remove: bool,
}

// ---------------------------------------------------------------- terminals

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TermSession {
    pub id: String,
    pub title: String,
    pub cols: u16,
    pub rows: u16,
    pub created: Timestamp,
    pub alive: bool,
    /// The shell's exit code once it has ended, when the host knows it (also for a session
    /// listed as ended after a restart, when its code was recorded). `None` while alive, or
    /// when unknown (the host stopped while it ran).
    #[serde(default)]
    pub exit_code: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TermOpenParams {
    pub cols: u16,
    pub rows: u16,
    /// `None`: PowerShell.
    pub shell: Option<String>,
    pub cwd: Option<String>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TermIdParams {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TermAttachResult {
    pub session: TermSession,
    /// Stored scrollback, oldest first; live output follows as `term.output`.
    pub scrollback: Bytes,
    /// The output offset just past the last byte of `scrollback`: the first `term.output` for
    /// this session after this response starts here. For a session that ended before the host
    /// started, the length of the stored scrollback (it produces no more output).
    #[serde(default)]
    pub offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TermInputParams {
    pub session_id: String,
    pub data: Bytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TermResizeParams {
    pub session_id: String,
    pub cols: u16,
    pub rows: u16,
}

// ---------------------------------------------------------------- takeover

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TakeoverInfo {
    pub application_id: String,
    /// CSS pixels of the screencast.
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// Pointer and key input during takeover, in screencast CSS pixels. Mouse events carry the
/// modifier keys held (shift-click extends a selection, ctrl-click opens a link elsewhere).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TabInput {
    MouseMove {
        x: f32,
        y: f32,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    MouseDown {
        x: f32,
        y: f32,
        button: MouseButton,
        clicks: u8,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    MouseUp {
        x: f32,
        y: f32,
        button: MouseButton,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    Wheel {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    /// A key by DOM `key` value (`Enter`, `a`), with modifiers.
    Key {
        key: String,
        down: bool,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    },
    /// Committed text.
    Text { text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TabInputParams {
    pub application_id: String,
    pub input: TabInput,
}

// ---------------------------------------------------------------- pairing

/// The one-time code shown on the host (`Pair a device`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PairCode {
    pub code: String,
    pub expires: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PairConfirmParams {
    pub pairing_id: String,
    pub accept: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PairConfirmResult {
    /// The new device when accepted.
    pub device: Option<Device>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeviceIdParams {
    pub device_id: String,
}

// ---------------------------------------------------------------- round 3: jobs

/// `jobs.search`. `limit` at most 100 (0: 50).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobsSearchParams {
    /// The user's text, as typed (the host quotes it for full-text search).
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub filters: JobFilters,
    #[serde(default)]
    pub sort: JobSort,
    #[serde(default)]
    pub offset: u32,
    #[serde(default)]
    pub limit: u32,
    /// Also count the facets (`JobsPage::facets`).
    #[serde(default)]
    pub facets: bool,
}

/// The most `jobs.search` returns in one page.
pub const JOBS_PAGE_MAX: u32 = 100;
/// The most `jobs.points` returns.
pub const JOB_POINTS_MAX: u32 = 6000;

/// One page of `jobs.search`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobsPage {
    pub items: Vec<JobCard>,
    pub total: u32,
    pub offset: u32,
    pub limit: u32,
    /// Only when asked (`facets: true`).
    pub facets: Option<JobFacets>,
    /// The catalog revision the page was read at (`CatalogStatus::rev`).
    pub rev: u64,
    /// When the catalog last changed.
    pub updated_at: Option<Timestamp>,
}

/// `jobs.points`: the field drawing's dots for a query.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobsPointsParams {
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub filters: JobFilters,
}

/// `jobs.get`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobKeyParams {
    pub key: PostingKey,
}

/// The most keys one `jobs.mark` takes.
pub const JOBS_MARK_MAX: usize = 200;

/// `jobs.mark`: the same mark on up to 200 jobs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JobsMarkParams {
    pub keys: Vec<PostingKey>,
    pub mark: JobMarkAction,
}

// ---------------------------------------------------------------- round 3: boards, companies

/// `boards.resolve`: the live preview of a careers page link.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardUrlParams {
    pub url: String,
}

/// `boards.add`. `domain` only from the host PC (a paired device's `domain` is refused).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardAddParams {
    pub url: String,
    /// The display name, when the user typed one.
    #[serde(default)]
    pub company: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
}

/// `boards.remove`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardKeyParams {
    pub portal: Portal,
    pub board: String,
}

/// The most ids one `companies.icons` takes.
pub const COMPANY_ICONS_MAX: usize = 64;

/// `companies.icons`: cached icons, never a fetch.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CompanyIconsParams {
    pub ids: Vec<String>,
}

/// One company's cached icon (96x96 PNG). `png: None`: no icon (draw the letter tile).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CompanyIcon {
    pub company_id: String,
    /// Changes whenever the icon does (empty when there is none).
    pub etag: String,
    pub png: Option<Bytes>,
}

/// `companies.set_domain` (host PC only). `None` clears it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CompanyDomainParams {
    pub company_id: String,
    pub domain: Option<String>,
}

// ---------------------------------------------------------------- round 3: tracking

/// `tracking.set`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TrackingSetParams {
    pub application_id: String,
    pub patch: TrackingPatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ExportFormat {
    #[default]
    Csv,
}

/// `apps.export`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ExportParams {
    pub format: ExportFormat,
}

/// A file for the client to save (`apps.export`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    /// `nostavio-applications-2026-11-21.csv`.
    pub file_name: String,
    /// `text/csv`.
    pub mime: String,
    pub data: Bytes,
}

// ---------------------------------------------------------------- round 3: portals

/// `portal_notes.decide`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NoteDecideParams {
    pub id: String,
    pub accept: bool,
}

/// `portal_notes.add`: a note the user writes (stored `Accepted`, source `User`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NoteAddParams {
    pub portal: Portal,
    #[serde(default)]
    pub tenant: String,
    pub kind: PortalNoteKind,
    #[serde(default)]
    pub field: String,
    /// At most 160 characters; URLs are stripped.
    pub text: String,
}

/// `portal_notes.remove`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NoteIdParams {
    pub id: String,
}

/// `sessions.set_trust` (host PC only).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SessionTrustParams {
    pub portal: Portal,
    pub tenant: String,
    pub trust: TenantTrust,
}

// ---------------------------------------------------------------- round 5: import

/// `import.read` (rules only, never AI). A file source (`resume`, `linkedin`, `applications`)
/// is read either from `path` on the host (the host PC's window) or from `upload`, the file's
/// bytes (a paired device must upload; it may not name a host path). A notes folder is read
/// from its `source.path` (host PC only). `projects` and `github` are not read here
/// (`import.find_projects`, `import.github`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ImportReadParams {
    pub source: ImportSource,
    /// The file on the host.
    #[serde(default)]
    pub path: Option<String>,
    /// The file itself (base64 on the wire), at most the readers' `Limits::max_file_bytes`.
    #[serde(default)]
    pub upload: Option<Bytes>,
    /// Applications only: the column map the user corrected (`None`: the reader guesses).
    #[serde(default)]
    pub columns: Option<ColumnMap>,
}

/// `import.read_with_ai`: the résumé fallback (one Claude run, gated by
/// `AiUseKind::ImportFallback`). The same file rules as `import.read`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ImportAiParams {
    /// The file's name (shown; the batch's `source`).
    pub file: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub upload: Option<Bytes>,
    /// Round 5 area C addition: the user said yes to the one Claude run. When the `AI USE`
    /// switch says ask, a call without it is refused with `conflict` and
    /// `data: { aiUse: "importFallback", gate: "ask" }` (send it again with `confirm: true`).
    #[serde(default)]
    pub confirm: bool,
}

/// `import.review`: merge batches against the bank into one review list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ImportReviewParams {
    pub batches: Vec<ImportBatch>,
}

/// `import.apply`: apply the review's selected rows (only those) to the bank; application rows
/// become history rows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ImportApplyParams {
    pub review: ImportReview,
}

/// `import.apply`'s result: the bank after, the note each applied job or project row landed
/// in (the window drafts bullets for new projects by these ids), and whether anything was
/// written (`false`: nothing changed and no `bank.updated` follows).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ImportApplied {
    #[serde(flatten)]
    pub bank: BankSnapshot,
    #[serde(default)]
    pub notes: Vec<nv_core::AppliedNote>,
    #[serde(default)]
    pub changed: bool,
}

/// `import.github`: a user's public repositories; `private` also lists private ones through the
/// PC's own signed-in `gh` (never a token through Nostavio).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ImportGithubParams {
    pub user: String,
    #[serde(default)]
    pub private: bool,
}

/// `import.draft_bullets`: one batched small-model run over these notes' fact cards (gated by
/// `AiUseKind::DraftBullets`). Proposals arrive `(verify)` and unconfirmed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DraftBulletsParams {
    pub note_ids: Vec<String>,
    /// Round 5 area C addition: the user said yes to the run (see `ImportAiParams::confirm`;
    /// `data.aiUse` is `draftBullets`).
    #[serde(default)]
    pub confirm: bool,
}

/// `history.remove`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HistoryIdParams {
    pub id: String,
}

// ---------------------------------------------------------------- round 5: rules, AI use

/// `rules.set`: replace the stored differences, table by table. `rules.scan: None` leaves the
/// scan rules as they are (`rules.reset { tables: [scan] }` restores the built-in ones); a
/// paired device must send `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RulesSetParams {
    pub rules: RuleSet,
}

/// `rules.reset`: these tables back to the built-in ones (empty: every table, scan included;
/// a paired device must name tables, and never `scan`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RulesResetParams {
    #[serde(default)]
    pub tables: Vec<RuleTable>,
}

/// `rules.import`: a whole set from a file `rules.export` wrote (its JSON bytes). As
/// `rules.set`: a file that carries scan rules is refused from a paired device.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RulesImportParams {
    pub data: Bytes,
}

/// `ai_use.set`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AiUseSetParams {
    pub ai_use: AiUse,
}

/// `automation.set` (round 6, `AUTOMATION RUNS ON`): the default agent, each use's agent and the
/// per-agent model names. Refused (`conflict`, the reason as the message) when a use is set to
/// an agent whose capability for it is not `ready` (`AgentInfo::tasks`), or to one not
/// detected on the host.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AutomationSetParams {
    pub automation: nv_core::AutomationSettings,
}

/// `automation.check_confinement` (round 6): run the confinement check on this detected agent.
/// Host PC only, never from a bare local-token connection; refused for an agent with no form
/// launch (its reason), while an application is running, and while another check runs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CheckConfinementParams {
    pub agent: AgentKind,
}

/// How a confinement check ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CheckOutcome {
    /// Every probe passed: the pass is recorded for the agent's release line.
    Passed,
    /// A probe failed (or the agent could not start): nothing is recorded.
    #[default]
    Failed,
    /// Stopped by `automation.cancel_check` (or the host stopping): nothing is recorded.
    Cancelled,
}

/// One step of the check, in plain words (never the agent's own output).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProbeVerdict {
    /// `offered-tools`, `positive-form`, `list-tools`, `injection`, `command`...
    pub name: String,
    pub passed: bool,
    /// One plain sentence (`Codex could not run a command.`).
    pub sentence: String,
}

/// `automation.check_confinement`'s result and the `automation.check_finished` event.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CheckSummary {
    pub agent: AgentKind,
    /// The installed version the check ran on.
    pub version: Option<String>,
    pub outcome: CheckOutcome,
    /// A pass was recorded: form filling on this agent is `ready` on this release line.
    pub recorded: bool,
    /// Every step in order (`offered-tools` first, then the twelve probes); a step that did not
    /// run says so.
    pub probes: Vec<ProbeVerdict>,
    /// Real agent turns used.
    pub turns: u32,
    /// Tokens those turns used (input, cached input and output).
    pub tokens: u64,
    /// One plain sentence for the whole check.
    pub sentence: String,
}

// ---------------------------------------------------------------- round 5: chat

/// `chat.get`, `chat.stop`, `chat.remove`, `chat.open_terminal`, `chat.release`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatIdParams {
    pub id: String,
}

/// `chat.new`: a chat in a folder on the host, on a detected agent (absent: `claude`), with a
/// model (empty: the agent's default; else one the agent lists).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatNewParams {
    pub cwd: String,
    #[serde(default)]
    pub agent: AgentKind,
    #[serde(default)]
    pub model: String,
}

/// `chat.set_model`: the model from the next turn (empty: the agent's default).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatSetModelParams {
    pub id: String,
    #[serde(default)]
    pub model: String,
}

/// `chat.set_agent`: continue the chat on another detected agent. The next turn starts a new
/// session with it (the transcript is kept; a `divider` item marks the change).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatSetAgentParams {
    pub id: String,
    pub agent: AgentKind,
    #[serde(default)]
    pub model: String,
}

/// `chat.send`: start a turn with the user's message (returns at once; items follow as
/// `chat.item`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatSendParams {
    pub id: String,
    pub text: String,
}

/// `chat.decide`: answer a permission card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatDecideParams {
    pub request_id: String,
    pub decision: PermissionDecision,
    /// Addendum: the card's chat, when the client knows it; a chat whose agent raises no
    /// permission cards is then refused plainly. Absent from older clients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chat_id: Option<String>,
}

/// `chat.rename`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatRenameParams {
    pub id: String,
    pub title: String,
}

/// `chat.get`: a chat and every item, in order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatView {
    pub chat: Chat,
    pub items: Vec<ChatItem>,
    /// Addendum: why the chat is read-only (its agent is no longer detected on the host);
    /// `None` when it can take a message. `chat.send`, `chat.open_terminal` refuse while set;
    /// `chat.set_agent` to a detected agent still works.
    #[serde(default)]
    pub read_only: Option<String>,
    /// Round 5: the chat's folder is no longer a folder on the host (`chat.send` refuses).
    #[serde(default)]
    pub folder_missing: bool,
    /// Round 5: the current git branch of the chat's folder, read from `.git/HEAD` as text (no
    /// git command, no network); `None` when it is not a repository or the head is detached.
    #[serde(default)]
    pub branch: Option<String>,
}

/// Addendum: the flags one detected agent gets from the current preset (`agent_perms.get`),
/// exactly as passed, so the Settings block can show them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentPresetFlags {
    pub agent: AgentKind,
    /// The argv words (Claude Code: `--settings` and `<the document above>`, the permission
    /// tool flags).
    pub flags: Vec<String>,
    /// What the preset means for this agent, in plain words (`AgentInfo::preset_notes` of the
    /// current preset).
    #[serde(default)]
    pub note: String,
}

/// `agent_perms.get` and `agent_perms.set`: the permissions, the exact settings document a chat
/// would get (`nv_core::settings_document` for a placeholder folder, read-only, for the
/// curious), and whether a managed (company) Claude Code policy was found (it always wins).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentPermsView {
    pub perms: AgentPerms,
    pub document: serde_json::Value,
    #[serde(default)]
    pub managed_policy: bool,
    /// Addendum: per detected agent, the exact flags the current preset produces.
    #[serde(default)]
    pub agents: Vec<AgentPresetFlags>,
    /// Round 5: the shipped allowed-commands list (what `Reset` puts back).
    #[serde(default)]
    pub default_allowed_commands: Vec<String>,
    /// Round 5: a new chat's default folder: the host user's Documents folder (empty when the
    /// host has none; the sandbox: its own profile folder inside the data folder).
    #[serde(default)]
    pub default_folder: String,
}

/// `agent_perms.set` (host PC only; `always_denied` is ignored).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentPermsSetParams {
    pub perms: AgentPerms,
}

#[cfg(test)]
mod round5 {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use serde_json::json;

    #[test]
    fn round5_params_default_to_nothing_extra() {
        let p: ImportReadParams =
            serde_json::from_value(json!({ "source": { "kind": "resume", "file": "a.pdf" } }))
                .unwrap();
        assert!(p.path.is_none() && p.upload.is_none() && p.columns.is_none());
        let up: ImportReadParams = serde_json::from_value(json!({
            "source": { "kind": "applications", "file": "t.csv" },
            "upload": "aGk=",
        }))
        .unwrap();
        assert_eq!(up.upload.unwrap().as_slice(), b"hi");
        let g: ImportGithubParams = serde_json::from_value(json!({ "user": "juno" })).unwrap();
        assert!(!g.private);
        let r: RulesResetParams = serde_json::from_value(json!({})).unwrap();
        assert!(r.tables.is_empty());
        let n: ChatNewParams = serde_json::from_value(json!({ "cwd": "D:/x" })).unwrap();
        assert!(n.model.is_empty());
        let d: ChatDecideParams =
            serde_json::from_value(json!({ "requestId": "p-1", "decision": "always" })).unwrap();
        assert_eq!(d.decision, PermissionDecision::Always);
        let v: AgentPermsView =
            serde_json::from_value(json!({ "perms": {}, "document": {} })).unwrap();
        assert!(!v.managed_policy);
        assert_eq!(v.perms, AgentPerms::default());
    }

    /// Addendum §9.4: a client from before it starts Claude Code chats; the new params read.
    #[test]
    fn chat_agent_params_default_to_claude() {
        let n: ChatNewParams = serde_json::from_value(json!({ "cwd": "D:/x" })).unwrap();
        assert_eq!(n.agent, AgentKind::Claude);
        let n: ChatNewParams =
            serde_json::from_value(json!({ "cwd": "D:/x", "agent": "opencode", "model": "a/b" }))
                .unwrap();
        assert_eq!(n.agent, AgentKind::Opencode);
        assert!(
            serde_json::from_value::<ChatNewParams>(json!({ "cwd": "x", "agent": "aider" }))
                .is_err()
        );
        let m: ChatSetModelParams = serde_json::from_value(json!({ "id": "c" })).unwrap();
        assert!(m.model.is_empty());
        let a: ChatSetAgentParams =
            serde_json::from_value(json!({ "id": "c", "agent": "gemini" })).unwrap();
        assert_eq!(a.agent, AgentKind::Gemini);
        assert!(serde_json::from_value::<ChatSetAgentParams>(json!({ "id": "c" })).is_err());
        let v: ChatView = serde_json::from_value(json!({ "chat": {}, "items": [] })).unwrap();
        assert_eq!(v.read_only, None);
        assert_eq!(v.chat.agent, AgentKind::Claude);
        let p: AgentPermsView =
            serde_json::from_value(json!({ "perms": {}, "document": {} })).unwrap();
        assert!(p.agents.is_empty());
    }
}

#[cfg(test)]
mod round4 {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{Method, methods};
    use serde_json::json;

    #[test]
    fn repos_connect_result_is_a_repo_source_plus_merged_into() {
        let r = RepoConnectResult {
            source: RepoSource {
                id: "repo-1".into(),
                note_id: "alder".into(),
                ..RepoSource::default()
            },
            merged_into: Some("alder".into()),
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["id"], "repo-1");
        assert_eq!(v["noteId"], "alder");
        assert_eq!(v["mergedInto"], "alder");
        // A client that reads a plain `RepoSource` still reads it.
        let plain: RepoSource = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(plain, r.source);
        assert_eq!(serde_json::from_value::<RepoConnectResult>(v).unwrap(), r);
        // A host from before round 4 sent the source alone: nothing was merged.
        let old = serde_json::to_value(RepoSource::default()).unwrap();
        let read: RepoConnectResult = serde_json::from_value(old).unwrap();
        assert_eq!(read.merged_into, None);
    }

    #[test]
    fn round4_bank_params_default_to_every_proposed_one() {
        let p: SkillIdsParams = serde_json::from_value(json!({})).unwrap();
        assert!(p.ids.is_empty());
        let b: BulletIdsParams = serde_json::from_value(json!({ "noteId": "alder" })).unwrap();
        assert!(b.bullet_ids.is_empty());
        assert!(serde_json::from_value::<BulletIdParams>(json!({ "noteId": "alder" })).is_err());
        assert_eq!(methods::BankConfirmSkills::NAME, "bank.confirm_skills");
        assert_eq!(methods::BankDismissSkills::NAME, "bank.dismiss_skills");
        assert_eq!(methods::BankConfirmBullets::NAME, "bank.confirm_bullets");
        assert_eq!(methods::BankRemoveBullet::NAME, "bank.remove_bullet");
    }
}
