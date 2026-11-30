//! User settings. Every field has a default so older stored settings keep loading.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{AgentKind, BoardRef, Preferences};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SkillMatching {
    /// Use as many posting keywords as the user's confirmed skills cover; list the rest as gaps.
    #[default]
    MySkills,
    /// Also add the remaining posting keywords to the skills section only (an overlay).
    AllPostingKeywords,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SubmissionMode {
    /// Approve each submission.
    #[default]
    ReviewEach,
    /// Approve a named batch, on tested Greenhouse and Lever forms only.
    Batch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AnswerMode {
    /// Narrative answers are drafted and shown; consents are always the user's.
    #[default]
    SemiManual,
    Automatic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum GapFill {
    Off,
    /// Ask the small model for at most 2 bullets, must-have keywords only.
    #[default]
    MustHavesOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum BrowserAgent {
    /// The host's own MCP browser tools over the DevTools channel.
    #[default]
    NostavioTools,
    /// Claude's Chrome extension.
    ClaudeInChrome,
}

/// Pacing so testers are not flagged by the employers they want. No monthly cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Pacing {
    pub per_employer_per_day: u32,
    pub per_day: u32,
    pub min_gap_secs: u64,
    /// Applications per company site (portal tenant) per day, on account-gated portals.
    pub per_tenant_per_day: u32,
    /// Seconds between two applications on account-gated portals.
    pub gated_min_gap_secs: u64,
}

impl Default for Pacing {
    fn default() -> Self {
        Pacing {
            per_employer_per_day: 2,
            per_day: 12,
            min_gap_secs: 600,
            per_tenant_per_day: 2,
            gated_min_gap_secs: 900,
        }
    }
}

/// After applying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct TrackingSettings {
    /// Suggest `No reply` this many days after sending with no outcome; 0 turns it off.
    pub no_reply_days: u32,
}

impl Default for TrackingSettings {
    fn default() -> Self {
        TrackingSettings { no_reply_days: 30 }
    }
}

/// The jobs catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct CatalogSettings {
    /// Closed postings are pruned after this many days unless saved or applied to.
    pub closed_retention_days: u32,
}

impl Default for CatalogSettings {
    fn default() -> Self {
        CatalogSettings {
            closed_retention_days: 30,
        }
    }
}

/// How much each part of a job's score counts (round 4, `Settings::match_rules`). Each is 0 to
/// 100; the engine scales them so they sum to 100, so only their ratios matter. The defaults
/// sum to 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ScoreWeights {
    /// How closely the posting's title matches one of the user's wanted roles. Default 40.
    pub title: u8,
    /// How many of the posting's required skills the user has confirmed. Default 20.
    pub skills: u8,
    /// Whether the posting's work mode (remote, hybrid, on-site) is one the user accepts.
    /// Default 10.
    pub mode: u8,
    /// Whether the posting is in one of the user's places (or remote). Default 10.
    pub location: u8,
    /// Whether the posting's level is one the user wants (half one level away). Default 10.
    pub level: u8,
    /// How recently the posting was published. Default 5.
    pub freshness: u8,
    /// What every eligible posting gets before anything else is compared. Default 5.
    pub base: u8,
}

impl ScoreWeights {
    /// The most any one weight may be.
    pub const MAX: u8 = 100;

    /// The parts in the order the window lists them, with their values.
    pub fn parts(&self) -> [(&'static str, u8); 7] {
        [
            ("title", self.title),
            ("skills", self.skills),
            ("mode", self.mode),
            ("location", self.location),
            ("level", self.level),
            ("freshness", self.freshness),
            ("base", self.base),
        ]
    }
}

impl Default for ScoreWeights {
    fn default() -> Self {
        ScoreWeights {
            title: 40,
            skills: 20,
            mode: 10,
            location: 10,
            level: 10,
            freshness: 5,
            base: 5,
        }
    }
}

/// How jobs are scored and ruled out (round 4). Plain rules with defaults; the user sees and
/// changes them in Settings (`MATCHING RULES`). Saving them re-ranks the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct MatchRules {
    /// How much each part of the score counts.
    pub weights: ScoreWeights,
    /// Rule a posting out when it asks for more years than the user has plus this margin
    /// (`Asks 10+ years`). Default `Some(2)`; `None` switches the rule off.
    pub experience_gap_years: Option<u8>,
    /// Rule out postings more than one level above the highest level the user wants
    /// (`Staff role, above your level`). Default on.
    pub rule_out_levels: bool,
    /// Rule out postings whose work country is stated, is not one the user is authorised in,
    /// and is not open to remote work from the user's country. Default on.
    pub rule_out_other_countries: bool,
    /// Words the user wants treated as skills when reading postings. Default empty.
    pub extra_keywords: Vec<String>,
    /// Words never treated as skills when reading postings. Default empty.
    pub ignored_keywords: Vec<String>,
}

impl Default for MatchRules {
    fn default() -> Self {
        MatchRules {
            weights: ScoreWeights::default(),
            experience_gap_years: Some(2),
            rule_out_levels: true,
            rule_out_other_countries: true,
            extra_keywords: Vec::new(),
            ignored_keywords: Vec::new(),
        }
    }
}

/// How a résumé is assembled from the bank (round 4, Settings `ASSEMBLY`). Deterministic, no AI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AssemblyRules {
    /// Keep adding entries and bullets, best first, while the résumé still fits on one page.
    /// Default on.
    pub fill_page: bool,
    /// Always include the jobs the user holds now (dates ending `Present`). Default on.
    pub keep_current_jobs: bool,
    /// The most bullets under one job or project. Default 4.
    pub max_bullets_per_entry: u8,
    /// After the posting's matched skills, fill each skills line with the user's other
    /// confirmed skills in that category. Default on.
    pub fill_skill_lines: bool,
    /// How different two bullets under one entry must be, as a percentage: a bullet is not
    /// added to an entry when it is a near-duplicate of one already chosen for it (another
    /// wording of the same accomplishment): the two bullets' content words
    /// (`text::content_tokens`) have a Jaccard similarity of at least `variety` percent, or
    /// they share their first six content words. The one ranked higher for the posting wins.
    /// Default 45; 0 switches the rule off.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub variety: u8,
}

impl Default for AssemblyRules {
    fn default() -> Self {
        AssemblyRules {
            fill_page: true,
            keep_current_jobs: true,
            max_bullets_per_entry: 4,
            fill_skill_lines: true,
            variety: AssemblyRules::DEFAULT_VARIETY,
        }
    }
}

impl AssemblyRules {
    /// [`AssemblyRules::variety`]'s default.
    pub const DEFAULT_VARIETY: u8 = 45;
}

/// Round 5 (`nostavio-round5-build.md` §2.4): where the app may call Claude, one switch each
/// (Settings, `AI USE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AiUseKind {
    /// Reading a résumé the rules could not read (`Read it with Claude Code`).
    ImportFallback,
    /// Bullets for a found project from its fact card.
    DraftBullets,
    /// Gap bullets while tailoring.
    GapFill,
    /// `Polish` on an assembled cover letter.
    CoverPolish,
    /// Form fields no rule or saved answer covers.
    UnknownFields,
    /// New written questions.
    WrittenAnswers,
    /// Rebuilding a template file as Typst.
    TemplateRebuild,
}

impl AiUseKind {
    /// Every use, in the window's order.
    pub const ALL: [AiUseKind; 7] = [
        AiUseKind::ImportFallback,
        AiUseKind::DraftBullets,
        AiUseKind::GapFill,
        AiUseKind::CoverPolish,
        AiUseKind::UnknownFields,
        AiUseKind::WrittenAnswers,
        AiUseKind::TemplateRebuild,
    ];
}

/// One use's switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AiPosition {
    /// Follow the answer mode: `Ask` under `Ask me`, `Automatic` under `Automatic` (the user's
    /// decision of 2026-11-24).
    #[default]
    Follow,
    /// Ask before each run.
    Ask,
    /// Run without asking.
    Automatic,
    /// Never call Claude for this; the app does what it says instead.
    Never,
}

/// What the gate says for one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AiGate {
    /// Call Claude now.
    Run,
    /// Ask the user first.
    Ask,
    /// Do not call Claude.
    Skip,
}

/// The single AI gate (round 5 §2.4): every AI call site goes through this (via
/// [`Settings::ai_gate`]). Pure.
pub fn resolve(position: AiPosition, answers: AnswerMode) -> AiGate {
    match position {
        AiPosition::Never => AiGate::Skip,
        AiPosition::Ask => AiGate::Ask,
        AiPosition::Automatic => AiGate::Run,
        AiPosition::Follow => match answers {
            AnswerMode::SemiManual => AiGate::Ask,
            AnswerMode::Automatic => AiGate::Run,
        },
    }
}

/// The chat window's text size (three steps, remembered).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    S,
    #[default]
    M,
    L,
}

/// The Chat tab's remembered choices (`nostavio-chat-permissions.md` §9.4).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ChatSettings {
    /// The picker's preselected agent (the last choice); `None` before the first chat.
    pub default_agent: Option<AgentKind>,
    /// The last model chosen per agent.
    pub default_models: BTreeMap<AgentKind, String>,
    pub text_size: TextSize,
}

/// Every AI use's switch (`Settings::ai_use`). Each defaults to `Follow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AiUse {
    pub import_fallback: AiPosition,
    pub draft_bullets: AiPosition,
    pub gap_fill: AiPosition,
    pub cover_polish: AiPosition,
    pub unknown_fields: AiPosition,
    pub written_answers: AiPosition,
    pub template_rebuild: AiPosition,
}

impl AiUse {
    pub fn position(&self, kind: AiUseKind) -> AiPosition {
        match kind {
            AiUseKind::ImportFallback => self.import_fallback,
            AiUseKind::DraftBullets => self.draft_bullets,
            AiUseKind::GapFill => self.gap_fill,
            AiUseKind::CoverPolish => self.cover_polish,
            AiUseKind::UnknownFields => self.unknown_fields,
            AiUseKind::WrittenAnswers => self.written_answers,
            AiUseKind::TemplateRebuild => self.template_rebuild,
        }
    }

    pub fn set(&mut self, kind: AiUseKind, position: AiPosition) {
        let slot = match kind {
            AiUseKind::ImportFallback => &mut self.import_fallback,
            AiUseKind::DraftBullets => &mut self.draft_bullets,
            AiUseKind::GapFill => &mut self.gap_fill,
            AiUseKind::CoverPolish => &mut self.cover_polish,
            AiUseKind::UnknownFields => &mut self.unknown_fields,
            AiUseKind::WrittenAnswers => &mut self.written_answers,
            AiUseKind::TemplateRebuild => &mut self.template_rebuild,
        };
        *slot = position;
    }

    /// [`resolve`] for one use.
    pub fn gate(&self, kind: AiUseKind, answers: AnswerMode) -> AiGate {
        resolve(self.position(kind), answers)
    }
}

/// Today's use of one AI switch (`ai_use.get`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AiUseToday {
    pub kind: AiUseKind,
    /// Calls today.
    pub runs: u32,
    /// Tokens today (input, output and cache together, each counted once).
    pub tokens: u64,
    /// Round 5 correction: how many of `tokens` were cached input (read back from the agent's
    /// prompt cache), shown beside them (`3,600 TOKENS · 2,000 CACHED`); never added again.
    /// Absent (`None`) when there were none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cached: Option<u64>,
    /// Round 6: the agent that runs this use now (the use's choice, else the default agent,
    /// else Claude Code when it is on this PC, else the first detected agent that can do it).
    /// `None`: no agent can run it here.
    #[serde(default)]
    pub agent: Option<AgentKind>,
    /// Round 6: why the chosen agent cannot run this use now (`Codex is signed out. Sign in,
    /// or choose another agent for form fields.`); `None` when it can.
    #[serde(default)]
    pub problem: Option<String>,
    /// Round 6: today's runs and tokens of this use per agent (only agents that ran it today,
    /// in `AgentKind::ALL` order). Their sums are `runs` and `tokens`.
    #[serde(default)]
    pub by_agent: Vec<AgentUseToday>,
}

/// Today's runs and tokens of one use on one agent (`AiUseToday::by_agent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentUseToday {
    pub agent: AgentKind,
    pub runs: u32,
    pub tokens: u64,
}

/// Round 6 (`nostavio-automation-agents.md` §2): the agent one use runs on. `default` follows
/// [`AutomationSettings::default_agent`]. Wire: `default`, or an `AgentKind` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum UseAgent {
    #[default]
    Default,
    Claude,
    Codex,
    Opencode,
    Gemini,
}

impl UseAgent {
    /// The agent named, `None` for `default`.
    pub fn agent(self) -> Option<AgentKind> {
        match self {
            UseAgent::Default => None,
            UseAgent::Claude => Some(AgentKind::Claude),
            UseAgent::Codex => Some(AgentKind::Codex),
            UseAgent::Opencode => Some(AgentKind::Opencode),
            UseAgent::Gemini => Some(AgentKind::Gemini),
        }
    }
}

impl From<AgentKind> for UseAgent {
    fn from(k: AgentKind) -> UseAgent {
        match k {
            AgentKind::Claude => UseAgent::Claude,
            AgentKind::Codex => UseAgent::Codex,
            AgentKind::Opencode => UseAgent::Opencode,
            AgentKind::Gemini => UseAgent::Gemini,
        }
    }
}

/// Round 6: each use's agent (`AutomationSettings::per_use`), every one `default` at first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AutomationPerUse {
    pub import_fallback: UseAgent,
    pub draft_bullets: UseAgent,
    pub gap_fill: UseAgent,
    pub cover_polish: UseAgent,
    pub unknown_fields: UseAgent,
    pub written_answers: UseAgent,
    pub template_rebuild: UseAgent,
}

impl AutomationPerUse {
    pub fn get(&self, kind: AiUseKind) -> UseAgent {
        match kind {
            AiUseKind::ImportFallback => self.import_fallback,
            AiUseKind::DraftBullets => self.draft_bullets,
            AiUseKind::GapFill => self.gap_fill,
            AiUseKind::CoverPolish => self.cover_polish,
            AiUseKind::UnknownFields => self.unknown_fields,
            AiUseKind::WrittenAnswers => self.written_answers,
            AiUseKind::TemplateRebuild => self.template_rebuild,
        }
    }

    pub fn set(&mut self, kind: AiUseKind, agent: UseAgent) {
        let slot = match kind {
            AiUseKind::ImportFallback => &mut self.import_fallback,
            AiUseKind::DraftBullets => &mut self.draft_bullets,
            AiUseKind::GapFill => &mut self.gap_fill,
            AiUseKind::CoverPolish => &mut self.cover_polish,
            AiUseKind::UnknownFields => &mut self.unknown_fields,
            AiUseKind::WrittenAnswers => &mut self.written_answers,
            AiUseKind::TemplateRebuild => &mut self.template_rebuild,
        };
        *slot = agent;
    }
}

/// Round 6: one agent's model names for a use's small and large preference. Empty: the agent's
/// own default model (no model flag).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ModelPair {
    pub small: String,
    pub large: String,
}

/// Round 6: the per-agent model override (`AutomationSettings::models`), one pair per agent.
/// Claude Code's pair is not read: its uses keep their round 4 models (`Settings::small_model`
/// and the large model of each call).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AgentModels {
    pub claude: ModelPair,
    pub codex: ModelPair,
    pub opencode: ModelPair,
    pub gemini: ModelPair,
}

impl AgentModels {
    pub fn get(&self, kind: AgentKind) -> &ModelPair {
        match kind {
            AgentKind::Claude => &self.claude,
            AgentKind::Codex => &self.codex,
            AgentKind::Opencode => &self.opencode,
            AgentKind::Gemini => &self.gemini,
        }
    }
}

/// Round 6 (`AUTOMATION RUNS ON`): the agent Nostavio's own tasks run on, per use.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AutomationSettings {
    /// `None` (the default): Claude Code when it is on this PC, else the first detected agent
    /// that can do the use.
    pub default_agent: Option<AgentKind>,
    pub per_use: AutomationPerUse,
    pub models: AgentModels,
}

impl AutomationSettings {
    /// The agent a use is set to, if any: the use's own choice, else the default agent.
    /// `None`: nothing chosen (Claude Code when present, else the first capable agent).
    pub fn chosen(&self, kind: AiUseKind) -> Option<AgentKind> {
        self.per_use.get(kind).agent().or(self.default_agent)
    }
}

/// Round 7: what Automatic mode does with a willingness question it recognises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WillingnessAnswers {
    /// The favourable option of its topic (`Yes` to "Are you open to working on call?").
    #[default]
    SayYes,
    /// Ask me.
    Ask,
}

/// Round 7: what Automatic mode does with voluntary self-identification it has no answer for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SelfIdAnswers {
    /// The form's own decline option (`I do not wish to answer` and its variants).
    #[default]
    Decline,
    /// Ask me.
    Ask,
}

/// Round 7 (`nostavio-direct-answers.md` §2, Settings › Applying, `ANSWERED FOR YOU`): what
/// Automatic mode answers for the user. Read only when `Settings::answers` is `Automatic`; a
/// fact about the person is never answered by these, in any setting.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AnswersForYou {
    pub willingness: WillingnessAnswers,
    pub self_identify: SelfIdAnswers,
    /// A willingness topic switched off (`false`) or on (`true`) by its id; a topic not listed
    /// is on.
    pub topics: BTreeMap<String, bool>,
}

impl AnswersForYou {
    /// Whether the topic with this id is on.
    pub fn topic_on(&self, id: &str) -> bool {
        self.topics.get(id).copied().unwrap_or(true)
    }
}

/// `ai_use.get` and `ai_use.set`: the switches, the answer mode `Follow` follows, and today's
/// count and tokens per use (one row per [`AiUseKind::ALL`], in that order).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AiUseView {
    pub ai_use: AiUse,
    pub answers: AnswerMode,
    pub today: Vec<AiUseToday>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub skill_matching: SkillMatching,
    pub submission: SubmissionMode,
    pub answers: AnswerMode,
    pub gap_fill: GapFill,
    /// Reuse an approved version when it is within this many keywords of the best candidate.
    pub reuse_slack: u8,
    /// Active template id, e.g. `jake`.
    pub template: String,
    pub pacing: Pacing,
    /// Stop and ask when one application passes this many tokens.
    pub usage_budget_tokens: Option<u64>,
    pub browser_agent: BrowserAgent,
    /// Model for form reading and gap bullets, passed to `claude --model`.
    pub small_model: String,
    /// Read-only dashboard status endpoint. Off (`None`) by default.
    pub status_upload_url: Option<String>,
    /// Role, place, mode and pay preferences for ranking.
    pub preferences: Preferences,
    /// Public boards the feed reads.
    pub boards: Vec<BoardRef>,
    pub tracking: TrackingSettings,
    pub catalog: CatalogSettings,
    /// Round 4: how jobs are scored and ruled out.
    pub match_rules: MatchRules,
    /// Round 4: how a résumé is assembled.
    pub assembly: AssemblyRules,
    /// Round 5: where the app may call Claude (`AI USE`). Default: every use `Follow`.
    pub ai_use: AiUse,
    /// Round 5 addendum: the chat picker's last agent, the last model per agent, text size.
    pub chat: ChatSettings,
    /// Round 6: which agent runs each use (`AUTOMATION RUNS ON`). Default: every use `default`,
    /// no default agent (Claude Code when present).
    pub automation: AutomationSettings,
    /// Round 7: what Automatic mode answers for the user (`ANSWERED FOR YOU`). Default: say
    /// yes to recognised willingness questions, decline self-identification, every topic on.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub answers_for_you: AnswersForYou,
    /// Web view (`nostavio-web-view-link.md` §4): the Nostavio website's address (its origin,
    /// `https://...`). Empty: the build's own address ([`DEFAULT_SITE_URL`]), which is empty
    /// today, so the window asks for it. `settings.get` answers with the default filled in.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub site_url: String,
    /// Web view: when the account this PC is connected through signed in with GitHub, look up
    /// that GitHub user's public projects once (rules only) and put them in the import review.
    /// On by default.
    #[cfg_attr(feature = "ts", ts(as = "Option<_>", optional))]
    pub github_on_connect: bool,
}

/// The website's address this build was made for: `NOSTAVIO_SITE_URL` at build time (the
/// packaging script sets `https://nostavio.com`), empty when it was not set (development and
/// test builds), in which case the window asks for it.
pub const DEFAULT_SITE_URL: &str = match option_env!("NOSTAVIO_SITE_URL") {
    Some(s) => s,
    None => "",
};

impl Settings {
    /// The website's address in force: the user's own, else the build's ([`DEFAULT_SITE_URL`]);
    /// trimmed, possibly empty.
    pub fn site_url_or_default(&self) -> String {
        let own = self.site_url.trim();
        if own.is_empty() {
            DEFAULT_SITE_URL.trim().to_string()
        } else {
            own.to_string()
        }
    }

    /// The AI gate for one use under these settings: [`resolve`] of its switch and the answer
    /// mode. Gap filling also stays `Skip` while the older `gap_fill` switch is `Off`.
    pub fn ai_gate(&self, kind: AiUseKind) -> AiGate {
        if kind == AiUseKind::GapFill && self.gap_fill == GapFill::Off {
            return AiGate::Skip;
        }
        self.ai_use.gate(kind, self.answers)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            skill_matching: SkillMatching::default(),
            submission: SubmissionMode::default(),
            answers: AnswerMode::default(),
            gap_fill: GapFill::default(),
            reuse_slack: 1,
            template: "jake".to_string(),
            pacing: Pacing::default(),
            usage_budget_tokens: None,
            browser_agent: BrowserAgent::default(),
            small_model: "haiku".to_string(),
            status_upload_url: None,
            preferences: Preferences::default(),
            boards: Vec::new(),
            tracking: TrackingSettings::default(),
            catalog: CatalogSettings::default(),
            match_rules: MatchRules::default(),
            assembly: AssemblyRules::default(),
            ai_use: AiUse::default(),
            chat: ChatSettings::default(),
            automation: AutomationSettings::default(),
            answers_for_you: AnswersForYou::default(),
            site_url: DEFAULT_SITE_URL.to_string(),
            github_on_connect: true,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn score_weights_default_to_the_spec_and_sum_to_100() {
        let w = ScoreWeights::default();
        assert_eq!(
            w.parts(),
            [
                ("title", 40),
                ("skills", 20),
                ("mode", 10),
                ("location", 10),
                ("level", 10),
                ("freshness", 5),
                ("base", 5),
            ]
        );
        assert_eq!(
            w.parts().iter().map(|(_, v)| u32::from(*v)).sum::<u32>(),
            100
        );
        // A partial value fills the rest from the defaults.
        let p: ScoreWeights = serde_json::from_str(r#"{"title":30}"#).unwrap();
        assert_eq!(p.title, 30);
        assert_eq!(p.skills, 20);
    }

    #[test]
    fn match_rules_old_and_partial_values_read_as_the_defaults() {
        let r: MatchRules = serde_json::from_str("{}").unwrap();
        assert_eq!(r, MatchRules::default());
        assert_eq!(r.experience_gap_years, Some(2));
        assert!(r.rule_out_levels && r.rule_out_other_countries);
        assert!(r.extra_keywords.is_empty() && r.ignored_keywords.is_empty());
        // `null` switches the experience rule off; absent keeps the default.
        let off: MatchRules = serde_json::from_str(r#"{"experienceGapYears":null}"#).unwrap();
        assert_eq!(off.experience_gap_years, None);
        let v = serde_json::to_value(MatchRules::default()).unwrap();
        assert_eq!(v["experienceGapYears"], 2);
        assert_eq!(v["weights"]["freshness"], 5);
    }

    #[test]
    fn assembly_rules_default_to_the_spec() {
        let a: AssemblyRules = serde_json::from_str("{}").unwrap();
        assert_eq!(
            a,
            AssemblyRules {
                fill_page: true,
                keep_current_jobs: true,
                max_bullets_per_entry: 4,
                fill_skill_lines: true,
                variety: 45,
            }
        );
    }

    #[test]
    fn settings_stored_before_round_4_load_the_new_defaults() {
        let s: Settings =
            serde_json::from_str(r#"{"template":"jake","preferences":{"roles":["Engineer"]}}"#)
                .unwrap();
        assert_eq!(s.match_rules, MatchRules::default());
        assert_eq!(s.assembly, AssemblyRules::default());
        assert!(
            s.preferences.levels.is_empty(),
            "empty: infer from experience"
        );
        assert_eq!(s.preferences.roles, ["Engineer"]);
    }

    /// Round 5: the one AI gate, every position under both answer modes.
    #[test]
    fn the_ai_gate_follows_the_answer_mode_unless_set() {
        use AiGate::{Run, Skip};
        use AiPosition::{Automatic, Follow, Never};
        let table = [
            (Follow, AnswerMode::SemiManual, AiGate::Ask),
            (Follow, AnswerMode::Automatic, Run),
            (AiPosition::Ask, AnswerMode::SemiManual, AiGate::Ask),
            (AiPosition::Ask, AnswerMode::Automatic, AiGate::Ask),
            (Automatic, AnswerMode::SemiManual, Run),
            (Automatic, AnswerMode::Automatic, Run),
            (Never, AnswerMode::SemiManual, Skip),
            (Never, AnswerMode::Automatic, Skip),
        ];
        for (position, answers, want) in table {
            assert_eq!(resolve(position, answers), want, "{position:?} {answers:?}");
        }
        let mut s = Settings::default();
        for kind in AiUseKind::ALL {
            assert_eq!(s.ai_use.position(kind), Follow);
            assert_eq!(
                s.ai_gate(kind),
                AiGate::Ask,
                "{kind:?}: default answers are Ask me"
            );
        }
        s.ai_use.set(AiUseKind::DraftBullets, Never);
        assert_eq!(s.ai_gate(AiUseKind::DraftBullets), Skip);
        s.answers = AnswerMode::Automatic;
        assert_eq!(s.ai_gate(AiUseKind::CoverPolish), Run);
        s.ai_use.set(AiUseKind::CoverPolish, AiPosition::Ask);
        assert_eq!(s.ai_gate(AiUseKind::CoverPolish), AiGate::Ask);
        // The older gap-fill switch still turns gap filling off.
        s.gap_fill = GapFill::Off;
        assert_eq!(s.ai_gate(AiUseKind::GapFill), Skip);
    }

    #[test]
    fn settings_stored_before_round_5_load_every_ai_use_as_follow() {
        let s: Settings =
            serde_json::from_str(r#"{"template":"jake","answers":"automatic"}"#).unwrap();
        assert_eq!(s.ai_use, AiUse::default());
        let v = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(v["aiUse"]["importFallback"], "follow");
        let partial: AiUse = serde_json::from_str(r#"{"gapFill":"never"}"#).unwrap();
        assert_eq!(partial.gap_fill, AiPosition::Never);
        assert_eq!(partial.draft_bullets, AiPosition::Follow);
    }

    /// Round 7: settings stored before it say yes to willingness, decline self-identification
    /// and have every topic on; the wire shape is `answersForYou: { willingness: "sayYes" |
    /// "ask", selfIdentify: "decline" | "ask", topics: { <id>: bool } }`.
    #[test]
    fn settings_stored_before_round_7_answer_for_you_by_default() {
        let s: Settings =
            serde_json::from_str(r#"{"template":"jake","answers":"automatic"}"#).unwrap();
        assert_eq!(s.answers_for_you, AnswersForYou::default());
        assert_eq!(s.answers_for_you.willingness, WillingnessAnswers::SayYes);
        assert_eq!(s.answers_for_you.self_identify, SelfIdAnswers::Decline);
        assert!(s.answers_for_you.topic_on("onCall"));
        let v = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(v["answersForYou"]["willingness"], "sayYes");
        assert_eq!(v["answersForYou"]["selfIdentify"], "decline");
        let a: AnswersForYou = serde_json::from_str(
            r#"{"willingness":"ask","topics":{"travel":false,"onCall":true}}"#,
        )
        .unwrap();
        assert_eq!(a.willingness, WillingnessAnswers::Ask);
        assert_eq!(a.self_identify, SelfIdAnswers::Decline);
        assert!(!a.topic_on("travel") && a.topic_on("onCall") && a.topic_on("shifts"));
    }

    /// Web view: settings stored before it look the GitHub projects up on connect and take the
    /// build's website address (empty today); a stored empty address still reads the build's.
    #[test]
    fn settings_stored_before_web_view_take_its_defaults() {
        let s: Settings = serde_json::from_str(r#"{"template":"jake"}"#).unwrap();
        assert!(s.github_on_connect);
        assert_eq!(s.site_url, DEFAULT_SITE_URL);
        assert_eq!(s.site_url_or_default(), DEFAULT_SITE_URL.trim());
        let v = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(v["githubOnConnect"], true);
        assert_eq!(v["siteUrl"], DEFAULT_SITE_URL);
        let own: Settings =
            serde_json::from_str(r#"{"siteUrl":"  https://nostavio.example  "}"#).unwrap();
        assert_eq!(own.site_url_or_default(), "https://nostavio.example");
        let empty: Settings = serde_json::from_str(r#"{"siteUrl":""}"#).unwrap();
        assert_eq!(empty.site_url_or_default(), DEFAULT_SITE_URL.trim());
        let off: Settings = serde_json::from_str(r#"{"githubOnConnect":false}"#).unwrap();
        assert!(!off.github_on_connect);
    }

    /// Round 6: settings stored before it load every use on `default`, no default agent, no
    /// model override; the wire shape is `perUse: { <use>: "default" | <agent> }`.
    #[test]
    fn settings_stored_before_round_6_run_every_use_on_the_default() {
        let s: Settings = serde_json::from_str(r#"{"template":"jake"}"#).unwrap();
        assert_eq!(s.automation, AutomationSettings::default());
        assert_eq!(s.automation.default_agent, None);
        for kind in AiUseKind::ALL {
            assert_eq!(s.automation.per_use.get(kind), UseAgent::Default);
            assert_eq!(s.automation.chosen(kind), None);
        }
        let v = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(v["automation"]["defaultAgent"], serde_json::Value::Null);
        assert_eq!(v["automation"]["perUse"]["unknownFields"], "default");
        assert_eq!(v["automation"]["models"]["codex"]["small"], "");
        let a: AutomationSettings = serde_json::from_str(
            r#"{"defaultAgent":"codex","perUse":{"unknownFields":"claude"},"models":{"codex":{"large":"gpt-fake-large"}}}"#,
        )
        .unwrap();
        assert_eq!(a.chosen(AiUseKind::UnknownFields), Some(AgentKind::Claude));
        assert_eq!(a.chosen(AiUseKind::GapFill), Some(AgentKind::Codex));
        assert_eq!(a.models.get(AgentKind::Codex).large, "gpt-fake-large");
        assert_eq!(a.models.get(AgentKind::Codex).small, "");
        let today: AiUseToday =
            serde_json::from_str(r#"{"kind":"gapFill","runs":1,"tokens":10}"#).unwrap();
        assert_eq!((today.agent, today.problem), (None, None));
        assert!(today.by_agent.is_empty());
    }
}
