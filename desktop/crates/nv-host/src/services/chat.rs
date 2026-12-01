//! Round 5, the Chat tab (`nostavio-chat-permissions.md` §4, §6, §7): `chat.list`, `chat.get`,
//! `chat.new`, `chat.send`, `chat.stop`, `chat.decide`, `chat.rename`, `chat.remove`,
//! `chat.open_terminal`, `chat.release`; events `chat.updated`, `chat.item`,
//! `chat.permission`.
//!
//! A chat is a real Claude Code session, run by the user's own CLI one process per turn in the
//! chat's folder (`nv_agent::chat`): `--session-id` on the first turn, `--resume` after;
//! `--settings` inline from `nv_core::settings_document` with the permissions as they are when
//! the turn starts (an `Always allow` reaches the next turn); `--mcp-config` naming this turn's
//! own permission server (a file in `<data>/chats/`, removed when the turn ends) and
//! `--permission-prompt-tool mcp__nostavio__decide`.
//!
//! - One turn at a time per chat; a message while one runs is refused, not queued.
//! - Items are written to the store as they arrive, batched with their `chat.item` event:
//!   at most one event per [`ITEM_EVENT_EVERY`] per chat (25 a second). A permission card is
//!   written and sent (`chat.permission`) at once; the chat shows `NEEDS YOU` until it is
//!   answered. A turn waits for the answer without a deadline; `chat.stop` denies it.
//! - A turn that was running when the host stopped is marked stopped at the next start.
//! - `chat.open_terminal` types `claude --resume <id>` into a new PowerShell in the Terminals
//!   tab (on Unix the login shell, `exec` and every word single-quoted:
//!   [`posix_terminal_line`]), in the chat's folder, and locks the chat (`inTerminal`) until that
//!   terminal ends or `chat.release` (one writer at a time; release does not close the terminal).
//! - Token use per turn goes to the usage ledger under `chat`.
//! - Paired devices read, send and answer cards; they choose a new chat's folder only among
//!   this PC's recent chat folders, and never press `Always allow` (it changes what Claude may
//!   do on this PC, which is the host PC's to set).
//!
//! Round 5 addendum (§9): a chat runs on any detected agent (`Chat::agent`; `services::agents`).
//! Codex CLI, OpenCode and Gemini CLI turns run through their adapter (`nv_agent::chat::agents`):
//! the prompt on stdin, the preset mapped to the agent's own flags, no permission server (the
//! settings document and the permission tool stay Claude Code's). `chat.new` takes a detected
//! agent and one of its models; `chat.set_model` applies from the next turn; `chat.set_agent`
//! adds a `divider` item and clears the session (the next turn starts fresh with the new
//! agent; the transcript stays). A chat whose agent is no longer detected is read-only
//! (`ChatView::read_only`); `chat.decide` naming a chat whose agent has no permission cards is
//! refused plainly. Usage goes to the ledger under `chat` (Claude Code) or `chat.<agent>`.
//! The last agent and model chosen are remembered in `Settings::chat`.
//!
//! Owner: round 5, area D (the addendum: the chat backend implementer).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::future::BoxFuture;
use nv_agent::chat::{
    AgentTurnSpec, ChatEvent, ChatRun, ChatSession, ChatTurnSpec, Launcher, PermissionAnswer,
    PermissionAsk, PermissionRequest, PermissionServer, TurnExit, TurnItems, TurnOutput, adapter,
    permission_card, start_agent_turn, start_turn, valid_model_id, valid_session_id,
};
use nv_core::{
    ALWAYS_DENIED, AgentKind, Chat, ChatItem, ChatItemBody, ChatState, PermissionDecision,
    StepUsage, Timestamp, ToolStatus, TurnStatus, settings_document,
};
use nv_proto::{
    Bytes, ChatDecideParams, ChatIdParams, ChatNewParams, ChatRenameParams, ChatSendParams,
    ChatSetAgentParams, ChatSetModelParams, ChatView, Empty, ErrorCode, Event, ProtoError,
    TermInputParams, TermOpenParams, TermSession,
};
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::ctx::{HostCtx, Principal, store_err};
use crate::rpc::Caller;
use crate::run::util::{publish, publish_usage};
use crate::services::agent_perms::data_dir_text;

/// At most one `chat.item` event per chat this often.
pub const ITEM_EVENT_EVERY: Duration = Duration::from_millis(40);
/// Longest message.
pub const MAX_MESSAGE_CHARS: usize = 100_000;
/// Longest title (the first message, cut).
pub const MAX_TITLE_CHARS: usize = 60;
/// The usage ledger's step for chat turns.
pub const USAGE_STEP: &str = "chat";
/// kv key prefix: the chat's Claude Code session exists (a turn reached `init`).
const SESSION_KV: &str = "chat.session_started.";
/// What Claude Code hears when the user denies a request.
pub const DENIED_MESSAGE: &str = "The user denied this in Nostavio. Do not retry it; ask the user \
     what to do instead.";
const STOPPED_MESSAGE: &str = "The user stopped this turn.";
const ENDED_MESSAGE: &str = "This turn has ended.";

fn now_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn item_id(chat_id: &str, seq: u32) -> String {
    format!("{chat_id}-i{seq}")
}

fn forbidden(m: impl Into<String>) -> ProtoError {
    ProtoError::new(ErrorCode::Forbidden, m)
}

fn busy() -> ProtoError {
    ProtoError::conflict("Claude is still answering in this chat. Wait for it, or press Stop.")
}

/// What one live turn is told.
enum TurnMsg {
    Ask {
        request: PermissionRequest,
        reply: oneshot::Sender<PermissionAnswer>,
    },
    Decide {
        request_id: String,
        decision: PermissionDecision,
        done: oneshot::Sender<Result<ChatItem, ProtoError>>,
    },
    Stop,
}

struct LiveTurn {
    tx: mpsc::UnboundedSender<TurnMsg>,
}

/// The permission tool's answers come from the turn (which raises the card).
struct TurnAsker {
    tx: mpsc::UnboundedSender<TurnMsg>,
}

impl PermissionAsk for TurnAsker {
    fn ask(&self, request: PermissionRequest) -> BoxFuture<'static, PermissionAnswer> {
        let (reply, rx) = oneshot::channel();
        let sent = self.tx.send(TurnMsg::Ask { request, reply }).is_ok();
        Box::pin(async move {
            let ended = PermissionAnswer::Deny {
                message: ENDED_MESSAGE.into(),
            };
            if !sent {
                return ended;
            }
            rx.await.unwrap_or(ended)
        })
    }

    fn unreadable(&self, _raw: &serde_json::Value) {
        tracing::info!("a permission request without a readable tool name was denied");
    }
}

pub struct ChatService {
    live: Mutex<HashMap<String, LiveTurn>>,
    /// Waiting cards: request id -> chat id.
    pending: Mutex<HashMap<String, String>>,
    /// The CLI chats run instead of the discovered one (tests, the sandbox).
    cli: RwLock<Option<PathBuf>>,
    /// Allow answers without `updatedInput` (off: the input is echoed).
    bare_allow: AtomicBool,
    /// [`ChatService::recover`] runs once, before any chat method acts.
    recovered: std::sync::Once,
}

impl Default for ChatService {
    fn default() -> Self {
        ChatService {
            live: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            cli: RwLock::new(None),
            bare_allow: AtomicBool::new(!nv_agent::chat::ECHO_UPDATED_INPUT),
            recovered: std::sync::Once::new(),
        }
    }
}

// ---------------------------------------------------------------- folders

/// `\\?\C:\x` -> `C:\x`, `\\?\UNC\srv\x` -> `\\srv\x`.
fn plain_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

/// A folder path for comparing: one separator, no trailing one, and lower case where the file
/// system ignores case (Windows; macOS, whose APFS volumes are case-insensitive by default, so
/// `~/library/keychains` is `~/Library/Keychains`). Folding more is the safe direction: the
/// checks it serves only refuse more.
fn norm(p: &str) -> String {
    norm_for(p, cfg!(any(windows, target_os = "macos")))
}

fn norm_for(p: &str, fold_case: bool) -> String {
    let s = p.replace('/', "\\");
    let s = s.trim_end_matches('\\');
    if fold_case {
        s.to_lowercase()
    } else {
        s.to_string()
    }
}

/// `child` is `parent` or inside it.
fn inside(child: &str, parent: &str) -> bool {
    let (c, p) = (norm(child), norm(parent));
    !p.is_empty() && (c == p || c.starts_with(&format!("{p}\\")))
}

fn resolved(p: &Path) -> String {
    std::fs::canonicalize(p)
        .map(|c| plain_path(&c))
        .unwrap_or_else(|_| p.to_string_lossy().into_owned())
}

/// The credential folders a chat may not run in: each always-denied folder, and the folder of
/// each always-denied file that is not the home folder itself (`~/.docker`, `~/.claude`).
pub fn credential_folders(home: &Path) -> Vec<PathBuf> {
    credential_folders_in(home, ALWAYS_DENIED)
}

/// [`credential_folders`] for any always-denied list (the Mac's is tested on every platform).
pub fn credential_folders_in(home: &Path, list: &[&str]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for entry in list {
        let rel = entry.trim_start_matches("~/");
        let folder = match rel.strip_suffix("/**") {
            Some(f) => Some(f.to_string()),
            None => rel.rsplit_once('/').map(|(dir, _)| dir.to_string()),
        };
        if let Some(f) = folder {
            let p = f
                .split('/')
                .fold(home.to_path_buf(), |acc, part| acc.join(part));
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// A folder typed on the host PC: absolute, existing, a folder, and neither Nostavio's data
/// folder (or inside it) nor a credential folder. Returns it as stored.
fn checked_folder(ctx: &HostCtx, raw: &str) -> Result<String, ProtoError> {
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(ProtoError::bad_request(
            "Choose a folder by its full path, or pick one.",
        ));
    }
    let canonical = std::fs::canonicalize(&path)
        .map_err(|_| ProtoError::bad_request("That folder does not exist on this PC."))?;
    if !canonical.is_dir() {
        return Err(ProtoError::bad_request("That is a file, not a folder."));
    }
    let shown = plain_path(&canonical);
    if inside(&shown, &resolved(&ctx.data.root)) {
        return Err(forbidden(
            "Nostavio's own data folder cannot be a chat's folder. Choose another one.",
        ));
    }
    if let Some(home) = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()) {
        for f in credential_folders(&home) {
            if inside(&shown, &resolved(&f)) {
                return Err(forbidden(
                    "That folder holds sign-in credentials. Choose another folder.",
                ));
            }
        }
    }
    Ok(shown)
}

fn checked_model(raw: &str) -> Result<String, ProtoError> {
    let m = raw.trim();
    let ok = m.chars().count() <= 100
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._:[]/@".contains(c));
    if ok {
        Ok(m.to_string())
    } else {
        Err(ProtoError::bad_request(
            "That model name is not one Claude Code takes.",
        ))
    }
}

/// A model Claude Code may get (the round-5 rule, `[1m]` suffixes included).
pub fn claude_model_ok(m: &str) -> bool {
    checked_model(m).is_ok()
}

/// The model a chat on `agent` gets: empty (the agent's default); for Claude Code any name
/// [`checked_model`] allows; for the other agents one of the ids it lists, which also passes
/// `nv_agent::chat::valid_model_id`.
fn model_for(ctx: &HostCtx, agent: AgentKind, raw: &str) -> Result<String, ProtoError> {
    let m = raw.trim();
    if agent == AgentKind::Claude {
        return checked_model(m);
    }
    if m.is_empty() {
        return Ok(String::new());
    }
    let listed = ctx
        .services
        .agents
        .info(ctx, agent)
        .is_some_and(|a| a.models.iter().any(|c| c.id == m));
    if valid_model_id(m) && listed {
        Ok(m.to_string())
    } else {
        Err(ProtoError::bad_request(format!(
            "That model is not one {} lists on this PC. Pick one from the list.",
            agent.display_name()
        )))
    }
}

/// Why `agent` cannot run a turn here now, in one plain sentence (`None`: it can). Claude
/// Code: its CLI was found (or chats run a test double). The others: detected, supported, and
/// startable.
fn not_ready(ctx: &HostCtx, agent: AgentKind) -> Option<String> {
    let name = agent.display_name();
    if agent == AgentKind::Claude {
        let ok = ctx.services.chat.has_cli_override()
            || ctx.services.system.claude_status().found
            || ctx.services.agents.info(ctx, agent).is_some();
        return (!ok)
            .then(|| "Claude Code is not found on this PC. Install it and sign in.".into());
    }
    match ctx.services.agents.info(ctx, agent) {
        None => Some(format!(
            "{name} is no longer found on this PC. Install it again and refresh the agents."
        )),
        Some(info) if !info.can_start => Some(format!(
            "{}.",
            info.note
                .unwrap_or_else(|| format!("{name} cannot run chats here"))
                .trim_end_matches('.')
        )),
        Some(_) if ctx.services.agents.launcher(agent).is_none() => {
            Some(format!("{name} cannot be started on this PC."))
        }
        Some(_) => None,
    }
}

/// Why a chat on `agent` is read-only (`ChatView::read_only`): [`not_ready`], and what the
/// user can still do.
fn unavailable(ctx: &HostCtx, agent: AgentKind) -> Option<String> {
    not_ready(ctx, agent).map(|why| {
        format!("{why} This chat is read-only until then; you can continue it with another agent.")
    })
}

/// Remember the last agent and model chosen (`Settings::chat`, the picker's preselection).
/// Written to the store directly: it re-ranks nothing.
fn remember_choice(ctx: &HostCtx, agent: AgentKind, model: &str) {
    let Ok(store) = ctx.store() else { return };
    let Ok(mut s) = store.get_settings() else {
        return;
    };
    s.chat.default_agent = Some(agent);
    s.chat.default_models.insert(agent, model.to_string());
    if let Err(e) = store.set_settings(&s, ctx.now()) {
        tracing::warn!("cannot remember the chat's agent: {e}");
    }
}

/// The usage ledger's step for a chat turn on `agent`.
fn usage_step(agent: AgentKind) -> String {
    match agent {
        AgentKind::Claude => USAGE_STEP.to_string(),
        other => format!("{USAGE_STEP}.{other}"),
    }
}

fn busy_on(agent: AgentKind) -> ProtoError {
    match agent {
        AgentKind::Claude => busy(),
        other => ProtoError::conflict(format!(
            "{} is still answering in this chat. Wait for it, or press Stop.",
            other.display_name()
        )),
    }
}

fn title_of(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let clean: String = line.chars().filter(|c| !c.is_control()).collect();
    if clean.chars().count() > MAX_TITLE_CHARS {
        let mut t: String = clean.chars().take(MAX_TITLE_CHARS - 1).collect();
        t = t.trim_end().to_string();
        t.push('…');
        t
    } else {
        clean
    }
}

/// `'...'` for PowerShell (a `'` doubled). `None` for a word holding a control character (it
/// could end the line early) or one of the curly quotes U+2018 to U+201B, which PowerShell
/// reads as a single quote too (so doubling only `'` would not keep them inside).
fn ps_quote(s: &str) -> Option<String> {
    if s.chars()
        .any(|c| c.is_control() || ('\u{2018}'..='\u{201B}').contains(&c))
    {
        return None;
    }
    Some(format!("'{}'", s.replace('\'', "''")))
}

/// `'...'` for a POSIX shell (zsh, bash, sh; fish reads it the same): everything literal, a `'`
/// written as `'\''`.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The line `Open in terminal` types into a Unix login shell: `exec` and every word quoted, so
/// the shell becomes the agent and the terminal ends with it. `None` when a word holds a line
/// break, a NUL or another control character (it could end the line early), or there is no word.
pub fn posix_terminal_line(words: &[String]) -> Option<String> {
    if words.is_empty() || words.iter().any(|w| w.chars().any(char::is_control)) {
        return None;
    }
    let quoted: Vec<String> = words.iter().map(|w| sh_quote(w)).collect();
    Some(format!("exec {}\r", quoted.join(" ")))
}

/// The line typed into the terminal for `program` and `args`: PowerShell's `& '...' ...; exit`
/// on Windows (as always), [`posix_terminal_line`] on Unix. Also the line of first run's
/// `Sign in` (`services::setup`).
pub(crate) fn terminal_line(program: &Path, args: &[String]) -> Result<String, ProtoError> {
    if cfg!(unix) {
        let mut words = vec![program.to_string_lossy().into_owned()];
        words.extend(args.iter().cloned());
        return posix_terminal_line(&words).ok_or_else(|| {
            ProtoError::bad_request("That session cannot be opened in a terminal here.")
        });
    }
    let refused = || ProtoError::bad_request("That session cannot be opened in a terminal here.");
    let quoted: Option<Vec<String>> = args.iter().map(|w| ps_quote(w)).collect();
    Ok(format!(
        "& {} {}; exit\r",
        ps_quote(&program.to_string_lossy()).ok_or_else(refused)?,
        quoted.ok_or_else(refused)?.join(" ")
    ))
}

/// The line `Open in terminal` types for Claude Code: `<cli> --resume|--session-id <id>`. The
/// stored id is checked again here (`valid_session_id`).
fn claude_terminal_line(cli: &Path, flag: &str, session: &str) -> Result<String, ProtoError> {
    if !valid_session_id(session) {
        return Err(ProtoError::bad_request(
            "That session cannot be opened in a terminal here.",
        ));
    }
    if cfg!(unix) {
        return posix_terminal_line(&[
            cli.to_string_lossy().into_owned(),
            flag.to_string(),
            session.to_string(),
        ])
        .ok_or_else(|| {
            ProtoError::bad_request("That session cannot be opened in a terminal here.")
        });
    }
    let refused = || ProtoError::bad_request("That session cannot be opened in a terminal here.");
    Ok(format!(
        "& {} {flag} {}; exit\r",
        ps_quote(&cli.to_string_lossy()).ok_or_else(refused)?,
        ps_quote(session).ok_or_else(refused)?
    ))
}

/// The current branch of the repository at `folder`, read from `.git/HEAD` as text (a
/// `.git` file pointing at a worktree's git folder is followed once): no git command, no
/// network. `None` when it is not a repository, the head is detached or unreadable.
pub fn git_branch(folder: &Path) -> Option<String> {
    let dot = folder.join(".git");
    let git_dir = if dot.is_dir() {
        dot
    } else {
        // A worktree or submodule: `gitdir: <path>`.
        let text = std::fs::read_to_string(&dot).ok()?;
        let line = text.lines().next()?.trim();
        let target = PathBuf::from(line.strip_prefix("gitdir:")?.trim());
        if target.is_absolute() {
            target
        } else {
            folder.join(target)
        }
    };
    let head = std::fs::read(git_dir.join("HEAD")).ok()?;
    if head.len() > 1024 {
        return None;
    }
    let head = String::from_utf8(head).ok()?;
    let name = head
        .trim()
        .strip_prefix("ref:")?
        .trim()
        .strip_prefix("refs/heads/")?;
    let ok = !name.is_empty()
        && name.chars().count() <= 200
        && !name.chars().any(|c| c.is_control() || c.is_whitespace());
    ok.then(|| name.to_string())
}

/// What `chat.send` and `chat.open_terminal` answer when the chat's folder is gone.
pub const FOLDER_GONE: &str =
    "This chat's folder is no longer on this PC. Start a new chat in another folder.";

// ---------------------------------------------------------------- store helpers

fn chat_or_404(ctx: &HostCtx, id: &str) -> Result<Chat, ProtoError> {
    ctx.store()?
        .chat(id)
        .map_err(store_err)?
        .ok_or_else(|| ProtoError::not_found(format!("chat {id}")))
}

fn publish_list(ctx: &Arc<HostCtx>) {
    match ctx.store().and_then(|s| s.chats().map_err(store_err)) {
        Ok(chats) => publish(ctx, Event::ChatUpdated(chats)),
        Err(e) => tracing::warn!("chat list for chat.updated: {}", e.message),
    }
}

fn save_chat(ctx: &Arc<HostCtx>, chat: &Chat) -> Result<(), ProtoError> {
    ctx.store()?.upsert_chat(chat).map_err(store_err)?;
    publish_list(ctx);
    Ok(())
}

/// Reload a chat, change it, save and announce it. `None` when it is gone.
fn update_chat(
    ctx: &Arc<HostCtx>,
    id: &str,
    f: impl FnOnce(&mut Chat),
) -> Result<Option<Chat>, ProtoError> {
    let Some(mut chat) = ctx.store()?.chat(id).map_err(store_err)? else {
        return Ok(None);
    };
    f(&mut chat);
    chat.updated = ctx.now();
    save_chat(ctx, &chat)?;
    Ok(Some(chat))
}

fn session_started(ctx: &HostCtx, chat_id: &str) -> bool {
    ctx.store()
        .ok()
        .and_then(|s| s.kv_get(&format!("{SESSION_KV}{chat_id}")).ok().flatten())
        .is_some_and(|v| v == "1")
}

fn mark_session_started(ctx: &HostCtx, chat_id: &str) {
    if let Ok(store) = ctx.store()
        && let Err(e) = store.kv_set(&format!("{SESSION_KV}{chat_id}"), "1")
    {
        tracing::warn!("cannot record a chat's session: {e}");
    }
}

fn chats_dir(ctx: &HostCtx) -> PathBuf {
    ctx.data.root.join("chats")
}

// ---------------------------------------------------------------- one turn

/// A card waiting for `chat.decide`.
struct Waiting {
    index: usize,
    reply: oneshot::Sender<PermissionAnswer>,
    tool: String,
    input: serde_json::Value,
    tool_use_id: Option<String>,
}

/// One turn's items as the store and the events carry them.
struct Rendered {
    chat_id: String,
    turn: u32,
    base_seq: u32,
    stamps: Vec<Timestamp>,
    last_event: Option<Instant>,
}

impl Rendered {
    fn stamp(&mut self, ctx: &HostCtx, items: &TurnItems) {
        while self.stamps.len() < items.len() {
            self.stamps.push(ctx.now());
        }
    }

    fn item(&self, index: usize, body: ChatItemBody) -> ChatItem {
        let seq = self.base_seq + u32::try_from(index).unwrap_or(u32::MAX - self.base_seq);
        ChatItem {
            id: item_id(&self.chat_id, seq),
            chat_id: self.chat_id.clone(),
            seq,
            turn: self.turn,
            at: self.stamps.get(index).copied().unwrap_or_default(),
            body,
        }
    }

    fn write(&self, ctx: &HostCtx, items: &[ChatItem]) {
        if items.is_empty() {
            return;
        }
        match ctx.store() {
            Ok(store) => {
                if let Err(e) = store.upsert_chat_items(items) {
                    tracing::warn!("cannot store chat items: {e}");
                }
            }
            Err(e) => tracing::warn!("cannot store chat items: {}", e.message),
        }
    }

    /// Store and send what changed (one `chat.item` event).
    fn flush(&mut self, ctx: &Arc<HostCtx>, items: &mut TurnItems) {
        self.stamp(ctx, items);
        let changed: Vec<ChatItem> = items
            .take_dirty()
            .into_iter()
            .map(|(i, b)| self.item(i, b))
            .collect();
        if changed.is_empty() {
            return;
        }
        self.write(ctx, &changed);
        publish(
            ctx,
            Event::ChatItems {
                chat_id: self.chat_id.clone(),
                items: changed,
            },
        );
        self.last_event = Some(Instant::now());
    }

    /// One item now, to the store and as `chat.permission` (it is also in the next
    /// `chat.item`).
    fn card(&mut self, ctx: &Arc<HostCtx>, items: &TurnItems, index: usize) -> Option<ChatItem> {
        self.stamp(ctx, items);
        let item = self.item(index, items.get(index)?.clone());
        self.write(ctx, std::slice::from_ref(&item));
        publish(
            ctx,
            Event::ChatPermission {
                chat_id: self.chat_id.clone(),
                item: item.clone(),
            },
        );
        Some(item)
    }
}

struct TurnPlan {
    chat: Chat,
    turn: u32,
    base_seq: u32,
    session: ChatSession,
    text: String,
    /// Claude Code's CLI (unused for the other agents).
    cli: PathBuf,
    /// The other agents' program (`None` for Claude Code).
    launcher: Option<Launcher>,
}

/// A turn of Codex CLI, OpenCode or Gemini CLI: its adapter's arguments, the prompt on stdin,
/// the preset as the agent's own flags; no permission server.
fn launch_agent(ctx: &Arc<HostCtx>, plan: &TurnPlan) -> Result<ChatRun, String> {
    let agent = plan.chat.agent;
    let name = agent.display_name();
    let perms = ctx
        .store()
        .and_then(|s| s.agent_perms().map_err(store_err))
        .map_err(|e| e.message)?;
    let launcher = plan.launcher.clone().ok_or_else(|| {
        format!("{name} was not found on this PC. Install it, then refresh the agents.")
    })?;
    let session = Some(plan.chat.session_id.clone()).filter(|s| valid_session_id(s));
    let spec = AgentTurnSpec {
        kind: agent,
        launcher,
        cwd: PathBuf::from(&plan.chat.cwd),
        session,
        model: Some(plan.chat.model.clone()).filter(|m| !m.trim().is_empty()),
        preset: perms.preset,
        prompt: plan.text.clone(),
        secrets: vec![ctx.token.clone()],
    };
    start_agent_turn(&spec).map_err(|e| match e {
        nv_agent::AgentError::NotFound => {
            format!("{name} was not found on this PC. Install it, then refresh the agents.")
        }
        other => other.to_string(),
    })
}

/// The process and its permission server (Claude Code only), or why the turn could not start.
async fn launch(
    ctx: &Arc<HostCtx>,
    plan: &TurnPlan,
    tx: &mpsc::UnboundedSender<TurnMsg>,
    mcp_path: &Path,
) -> Result<(ChatRun, Option<PermissionServer>), String> {
    if plan.chat.agent != AgentKind::Claude {
        return launch_agent(ctx, plan).map(|run| (run, None));
    }
    let perms = ctx
        .store()
        .and_then(|s| s.agent_perms().map_err(store_err))
        .map_err(|e| e.message)?;
    let settings = settings_document(&perms, &plan.chat.cwd, &data_dir_text(ctx)).to_string();
    let echo = !ctx.services.chat.bare_allow.load(Ordering::Relaxed);
    let server = PermissionServer::start(Arc::new(TurnAsker { tx: tx.clone() }), echo)
        .await
        .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(chats_dir(ctx)).map_err(|e| e.to_string())?;
    std::fs::write(mcp_path, server.endpoint.config_json.as_bytes())
        .map_err(|e| format!("cannot write the turn's MCP config: {e}"))?;
    let spec = ChatTurnSpec {
        cli: plan.cli.clone(),
        cwd: PathBuf::from(&plan.chat.cwd),
        session: plan.session.clone(),
        settings,
        mcp_config: mcp_path.to_path_buf(),
        model: Some(plan.chat.model.clone()).filter(|m| !m.trim().is_empty()),
        prompt: plan.text.clone(),
        secrets: vec![ctx.token.clone()],
    };
    let run = start_turn(&spec).map_err(|e| match e {
        nv_agent::AgentError::NotFound => {
            "Claude Code was not found on this PC. Install it and sign in, then try again."
                .to_string()
        }
        other => other.to_string(),
    })?;
    Ok((run, Some(server)))
}

/// How a turn of Codex CLI, OpenCode or Gemini CLI ended: its final event when it has one
/// (an error there fails the turn), else the process's exit (OpenCode: exit 0 is done); a
/// crash or a non-zero exit is a failed turn with the CLI's own last words.
fn agent_outcome(
    agent: AgentKind,
    stopped: bool,
    exit: &TurnExit,
    result_error: Option<bool>,
    items: &TurnItems,
) -> (TurnStatus, Option<String>) {
    let name = agent.display_name();
    let cap = |s: &str| nv_agent::chat::cap_text(s, nv_agent::chat::MAX_LAST_MESSAGE);
    if stopped || exit.stopped {
        return (TurnStatus::Stopped, None);
    }
    if exit.timed_out {
        return (
            TurnStatus::Failed,
            Some(format!(
                "{name} went quiet for too long (or ran too long), so Nostavio stopped the turn."
            )),
        );
    }
    let code_words = |c: Option<i32>| match c {
        Some(c) => format!("{name} stopped before it finished (exit code {c})."),
        None => format!("{name} stopped before it finished."),
    };
    match result_error {
        Some(true) => (
            TurnStatus::Failed,
            Some(cap(items
                .api_error()
                .map(str::to_string)
                .unwrap_or_else(|| format!("{name} reported an error."))
                .as_str())),
        ),
        Some(false) => match exit.code {
            Some(c) if c != 0 => (
                TurnStatus::Failed,
                Some(cap(&if exit.last_message.is_empty() {
                    format!("{name} exited with code {c}.")
                } else {
                    format!("{name} exited with code {c}: {}", exit.last_message)
                })),
            ),
            _ => (TurnStatus::Done, None),
        },
        None if adapter(agent).ends_at_exit() && exit.code == Some(0) => (TurnStatus::Done, None),
        None => {
            // The agent's own error event says most; then its last words; then the code.
            let msg = items
                .api_error()
                .map(str::to_string)
                .filter(|_| adapter(agent).ends_at_exit())
                .or_else(|| (!exit.last_message.is_empty()).then(|| exit.last_message.clone()))
                .or_else(|| items.api_error().map(str::to_string))
                .unwrap_or_else(|| code_words(exit.code));
            (TurnStatus::Failed, Some(cap(&msg)))
        }
    }
}

/// How the turn ended, from the process's exit and what the stream said.
fn outcome(
    stopped: bool,
    exit: &TurnExit,
    result_error: Option<bool>,
    items: &TurnItems,
) -> (TurnStatus, Option<String>) {
    let cap = |s: &str| nv_agent::chat::cap_text(s, nv_agent::chat::MAX_LAST_MESSAGE);
    if stopped || exit.stopped {
        return (TurnStatus::Stopped, None);
    }
    match result_error {
        Some(true) => (
            TurnStatus::Failed,
            Some(cap(items
                .api_error()
                .unwrap_or("Claude Code reported an error."))),
        ),
        Some(false) => match exit.code {
            Some(c) if c != 0 => (
                TurnStatus::Failed,
                Some(cap(&if exit.last_message.is_empty() {
                    format!("Claude Code exited with code {c}.")
                } else {
                    format!("Claude Code exited with code {c}: {}", exit.last_message)
                })),
            ),
            _ => (TurnStatus::Done, None),
        },
        None => {
            let msg = if !exit.last_message.is_empty() {
                exit.last_message.clone()
            } else if let Some(e) = items.api_error() {
                e.to_string()
            } else {
                match exit.code {
                    Some(c) => format!("Claude Code stopped before it finished (exit code {c})."),
                    None => "Claude Code stopped before it finished.".to_string(),
                }
            };
            (TurnStatus::Failed, Some(cap(&msg)))
        }
    }
}

async fn run_turn(
    ctx: Arc<HostCtx>,
    plan: TurnPlan,
    tx: mpsc::UnboundedSender<TurnMsg>,
    mut rx: mpsc::UnboundedReceiver<TurnMsg>,
) {
    let started = Instant::now();
    let chat_id = plan.chat.id.clone();
    let agent = plan.chat.agent;
    let data_dir = data_dir_text(&ctx);
    let mut items = TurnItems::new(&plan.chat.cwd);
    items.set_agent_name(agent.display_name());
    let mut out = Rendered {
        chat_id: chat_id.clone(),
        turn: plan.turn,
        base_seq: plan.base_seq,
        stamps: Vec::new(),
        last_event: None,
    };
    let mut waiting: HashMap<String, Waiting> = HashMap::new();
    let mut usage: Option<(StepUsage, Option<f64>)> = None;
    let mut result_error: Option<bool> = None;
    let mut stopping = false;
    let mcp_path = chats_dir(&ctx).join(format!(
        "{}.mcp.json",
        crate::paths::safe_component(&chat_id)
    ));

    let launched = launch(&ctx, &plan, &tx, &mcp_path).await;
    drop(tx);
    let (exit, _server) = match launched {
        Err(why) => {
            tracing::warn!(chat = %chat_id, "a chat turn could not start");
            (
                TurnExit {
                    last_message: why,
                    ..TurnExit::default()
                },
                None,
            )
        }
        Ok((mut run, server)) => {
            let mut tick = tokio::time::interval(ITEM_EVENT_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let exit = loop {
                tokio::select! {
                    o = run.output.next() => match o {
                        Some(TurnOutput::Event(ev)) => {
                            let claude = agent == AgentKind::Claude;
                            match &ev {
                                ChatEvent::Init { .. } if claude => mark_session_started(&ctx, &chat_id),
                                ChatEvent::Result { usage: u, cost_usd, is_error, .. } => {
                                    // The others' final event carries the turn's usage; a
                                    // failure without any keeps what was counted.
                                    if claude || u.total_tokens() > 0 {
                                        usage = Some((*u, *cost_usd));
                                    }
                                    result_error = Some(*is_error);
                                    if claude {
                                        mark_session_started(&ctx, &chat_id);
                                    }
                                }
                                ChatEvent::Usage { usage: u, cost_usd } => {
                                    let (acc, cost) = usage.get_or_insert((StepUsage::default(), None));
                                    acc.input += u.input;
                                    acc.output += u.output;
                                    acc.cache_read += u.cache_read;
                                    acc.cache_write += u.cache_write;
                                    acc.turns = acc.turns.max(1);
                                    if let Some(c) = cost_usd {
                                        *cost = Some(cost.unwrap_or(0.0) + c);
                                    }
                                }
                                _ => {}
                            }
                            items.apply(&ev, now_ms(started));
                            out.stamp(&ctx, &items);
                        }
                        Some(TurnOutput::Exit(e)) => break e,
                        None => break TurnExit::default(),
                    },
                    msg = rx.recv() => match msg {
                        Some(TurnMsg::Ask { request, reply }) => {
                            if stopping {
                                let _ = reply.send(PermissionAnswer::Deny { message: STOPPED_MESSAGE.into() });
                                continue;
                            }
                            let card = permission_card(&request.tool, &request.input, &plan.chat.cwd, &data_dir);
                            let request_id = format!("perm-{}", uuid::Uuid::new_v4().simple());
                            let index = items.push(ChatItemBody::Permission {
                                request_id: request_id.clone(),
                                tool: request.tool.clone(),
                                summary: card.summary,
                                detail: card.detail,
                                prefix: card.prefix,
                                decision: None,
                            });
                            if let Ok(mut p) = ctx.services.chat.pending.lock() {
                                p.insert(request_id.clone(), chat_id.clone());
                            }
                            waiting.insert(request_id, Waiting {
                                index,
                                reply,
                                tool: request.tool,
                                input: request.input,
                                tool_use_id: request.tool_use_id,
                            });
                            out.card(&ctx, &items, index);
                            let _ = update_chat(&ctx, &chat_id, |c| c.state = ChatState::NeedsYou);
                        }
                        Some(TurnMsg::Decide { request_id, decision, done }) => {
                            let r = settle(&ctx, &mut items, &mut out, &mut waiting, &request_id, decision);
                            if r.is_ok() && waiting.is_empty() && !stopping {
                                let _ = update_chat(&ctx, &chat_id, |c| c.state = ChatState::Running);
                            }
                            let _ = done.send(r);
                        }
                        Some(TurnMsg::Stop) if !stopping => {
                            stopping = true;
                            run.stop();
                            deny_all(&ctx, &mut items, &mut out, &mut waiting, STOPPED_MESSAGE);
                        }
                        // A second stop, or no sender left (the service still holds one).
                        Some(TurnMsg::Stop) | None => {}
                    },
                    _ = tick.tick() => {
                        if items.has_dirty() {
                            out.flush(&ctx, &mut items);
                        }
                    }
                }
            };
            (exit, server)
        }
    };

    deny_all(&ctx, &mut items, &mut out, &mut waiting, ENDED_MESSAGE);
    let (status, message) = if agent == AgentKind::Claude {
        outcome(stopping, &exit, result_error, &items)
    } else {
        agent_outcome(agent, stopping, &exit, result_error, &items)
    };
    // Each token once in the headline; the cached input (already inside it) beside it.
    let tokens = usage.as_ref().map_or(0, |(u, _)| u.total_tokens());
    let cached = usage.as_ref().map(|(u, _)| u.cache_read).filter(|c| *c > 0);
    items.finish_with_cached(
        status,
        now_ms(started),
        tokens,
        cached,
        message,
        now_ms(started),
    );
    // The last event keeps the pace too.
    if let Some(last) = out.last_event {
        let since = last.elapsed();
        if since < ITEM_EVENT_EVERY {
            tokio::time::sleep(ITEM_EVENT_EVERY - since).await;
        }
    }
    out.flush(&ctx, &mut items);
    if let Some((u, cost)) = usage {
        match ctx.store() {
            Ok(store) => {
                if let Err(e) = store.record_usage(None, &usage_step(agent), ctx.now(), u, cost) {
                    tracing::warn!("cannot record a chat turn's usage: {e}");
                }
            }
            Err(e) => tracing::warn!("cannot record a chat turn's usage: {}", e.message),
        }
        publish_usage(&ctx);
    }
    let _ = std::fs::remove_file(&mcp_path);
    let reported = items.session().map(str::to_string);
    if let Ok(mut p) = ctx.services.chat.pending.lock() {
        p.retain(|_, c| c != &chat_id);
    }
    if let Ok(mut live) = ctx.services.chat.live.lock() {
        live.remove(&chat_id);
    }
    let _ = update_chat(&ctx, &chat_id, |c| {
        c.state = ChatState::Idle;
        if c.agent == agent
            && let Some(s) = kept_session(agent, reported, &c.session_id)
        {
            c.session_id = s;
        }
    });
    tracing::info!(chat = %chat_id, ?status, "chat turn finished");
}

/// The session id a finished turn reported, when it replaces the chat's: a plain id only
/// (`valid_session_id`), for every agent. It goes back on the agent's command line and into a
/// terminal line, so whatever the CLI printed is never stored unchecked.
fn kept_session(agent: AgentKind, reported: Option<String>, current: &str) -> Option<String> {
    let kept = reported.filter(|s| s != current && valid_session_id(s));
    if kept.is_none() {
        tracing::debug!(?agent, "a reported session id was not kept");
    }
    kept
}

/// Answer one waiting card.
fn settle(
    ctx: &Arc<HostCtx>,
    items: &mut TurnItems,
    out: &mut Rendered,
    waiting: &mut HashMap<String, Waiting>,
    request_id: &str,
    decision: PermissionDecision,
) -> Result<ChatItem, ProtoError> {
    let Some(w) = waiting.get(request_id) else {
        return Err(ProtoError::not_found(
            "That permission request is no longer waiting.",
        ));
    };
    let Some(ChatItemBody::Permission {
        request_id: rid,
        tool,
        summary,
        detail,
        prefix,
        ..
    }) = items.get(w.index).cloned()
    else {
        return Err(ProtoError::internal("the card is missing"));
    };
    if decision == PermissionDecision::Always && prefix.is_none() {
        return Err(ProtoError::bad_request(
            "Always allow is offered for commands only. Choose Allow or Deny.",
        ));
    }
    let Some(w) = waiting.remove(request_id) else {
        return Err(ProtoError::internal("the card is missing"));
    };
    if decision == PermissionDecision::Always
        && let Some(p) = prefix.as_deref()
    {
        match ctx.services.agent_perms.add_prefix(ctx, p) {
            Ok(true) => tracing::info!("a command prefix was added to the allowed commands"),
            Ok(false) => {}
            Err(e) => tracing::warn!("cannot add a command prefix: {}", e.message),
        }
    }
    items.set(
        w.index,
        ChatItemBody::Permission {
            request_id: rid,
            tool,
            summary,
            detail,
            prefix,
            decision: Some(decision),
        },
    );
    let answer = match decision {
        PermissionDecision::Allow | PermissionDecision::Always => PermissionAnswer::Allow,
        PermissionDecision::Deny => {
            items.mark_denied(w.tool_use_id.as_deref(), &w.tool, &w.input);
            PermissionAnswer::Deny {
                message: DENIED_MESSAGE.into(),
            }
        }
    };
    if let Ok(mut p) = ctx.services.chat.pending.lock() {
        p.remove(request_id);
    }
    let _ = w.reply.send(answer);
    out.card(ctx, items, w.index)
        .ok_or_else(|| ProtoError::internal("the card is missing"))
}

/// Deny every waiting card (a stop, or the turn ended).
fn deny_all(
    ctx: &Arc<HostCtx>,
    items: &mut TurnItems,
    out: &mut Rendered,
    waiting: &mut HashMap<String, Waiting>,
    message: &str,
) {
    let ids: Vec<String> = waiting.keys().cloned().collect();
    for id in ids {
        if let Some(w) = waiting.remove(&id) {
            if let Some(ChatItemBody::Permission {
                request_id,
                tool,
                summary,
                detail,
                prefix,
                ..
            }) = items.get(w.index).cloned()
            {
                items.set(
                    w.index,
                    ChatItemBody::Permission {
                        request_id,
                        tool,
                        summary,
                        detail,
                        prefix,
                        decision: Some(PermissionDecision::Deny),
                    },
                );
                out.card(ctx, items, w.index);
            }
            items.mark_denied(w.tool_use_id.as_deref(), &w.tool, &w.input);
            let _ = w.reply.send(PermissionAnswer::Deny {
                message: message.into(),
            });
        }
        if let Ok(mut p) = ctx.services.chat.pending.lock() {
            p.remove(&id);
        }
    }
}

// ---------------------------------------------------------------- the service

impl ChatService {
    /// Tests and the sandbox: run chats with this CLI instead of the discovered one.
    pub fn use_cli(&self, path: PathBuf) {
        if let Ok(mut c) = self.cli.write() {
            *c = Some(path);
        }
    }

    /// Whether chats run a CLI given by [`ChatService::use_cli`] (tests, the sandbox).
    pub fn has_cli_override(&self) -> bool {
        self.cli.read().is_ok_and(|c| c.is_some())
    }

    /// Allow answers carry `updatedInput` (the default) or not (`false`), for when the real
    /// CLI turns out to need the other form.
    pub fn set_echo_updated_input(&self, on: bool) {
        self.bare_allow.store(!on, Ordering::Relaxed);
    }

    fn cli_path(&self, ctx: &HostCtx) -> Result<PathBuf, ProtoError> {
        if let Some(p) = self.cli.read().ok().and_then(|c| c.clone()) {
            return Ok(p);
        }
        ctx.services
            .system
            .shared_cli()
            .read()
            .ok()
            .and_then(|c| c.as_ref().map(|c| c.path.clone()))
            .ok_or_else(|| {
                ProtoError::new(
                    ErrorCode::Unavailable,
                    "Claude Code was not found on this PC. Install it and sign in, then try again.",
                )
            })
    }

    fn is_live(&self, chat_id: &str) -> bool {
        self.live.lock().is_ok_and(|l| l.contains_key(chat_id))
    }

    fn tell(&self, chat_id: &str, msg: TurnMsg) -> bool {
        self.live
            .lock()
            .ok()
            .and_then(|l| l.get(chat_id).map(|t| t.tx.send(msg).is_ok()))
            .unwrap_or(false)
    }

    /// At host start (before any client): a turn that ran when the host stopped is marked
    /// stopped (open text done, running tools failed, waiting cards denied, a `STOPPED`
    /// footer), and a chat locked in a terminal is unlocked (that terminal ended with the
    /// host). Stale per-turn MCP configs are removed. The demo is a fixed picture. Runs once
    /// per host: from the server's start, or from the first chat method, whichever is first
    /// (the server task may start after an in-process caller's first request).
    pub fn recover(&self, ctx: &Arc<HostCtx>) {
        self.recovered.call_once(|| self.recover_now(ctx));
    }

    fn recover_now(&self, ctx: &Arc<HostCtx>) {
        if let Ok(entries) = std::fs::read_dir(chats_dir(ctx)) {
            for e in entries.flatten() {
                if e.file_name().to_string_lossy().ends_with(".mcp.json") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        if ctx.demo {
            return;
        }
        let Ok(store) = ctx.store() else { return };
        let chats = match store.chats() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("cannot list chats at start: {e}");
                return;
            }
        };
        let now = ctx.now();
        let mut fixed = 0u32;
        for mut chat in chats {
            if chat.state == ChatState::Idle {
                continue;
            }
            let was_turn = matches!(chat.state, ChatState::Running | ChatState::NeedsYou);
            if was_turn {
                let items = store.chat_items(&chat.id).unwrap_or_default();
                let turn = chat.turns;
                let mut changed: Vec<ChatItem> = Vec::new();
                let mut ended = false;
                for mut i in items.into_iter().filter(|i| i.turn == turn) {
                    let touched = match &mut i.body {
                        ChatItemBody::Assistant { done, .. } if !*done => {
                            *done = true;
                            true
                        }
                        ChatItemBody::Tool { status, output, .. }
                            if *status == ToolStatus::Running =>
                        {
                            *status = ToolStatus::Failed;
                            if output.is_empty() {
                                *output = "Stopped before it finished.".into();
                            }
                            true
                        }
                        ChatItemBody::Permission { decision, .. } if decision.is_none() => {
                            *decision = Some(PermissionDecision::Deny);
                            true
                        }
                        ChatItemBody::TurnEnd { .. } => {
                            ended = true;
                            false
                        }
                        _ => false,
                    };
                    if touched {
                        changed.push(i);
                    }
                }
                if !ended && turn > 0 {
                    let seq = store.next_chat_seq(&chat.id).unwrap_or(0);
                    changed.push(ChatItem {
                        id: item_id(&chat.id, seq),
                        chat_id: chat.id.clone(),
                        seq,
                        turn,
                        at: now,
                        body: ChatItemBody::TurnEnd {
                            status: TurnStatus::Stopped,
                            ms: 0,
                            tokens: 0,
                            message: Some("The host stopped while this turn ran.".into()),
                            cached: None,
                        },
                    });
                }
                if let Err(e) = store.upsert_chat_items(&changed) {
                    tracing::warn!("cannot mark a chat turn stopped: {e}");
                }
            }
            chat.state = ChatState::Idle;
            chat.updated = now;
            if let Err(e) = store.upsert_chat(&chat) {
                tracing::warn!("cannot unlock a chat: {e}");
            }
            fixed += 1;
        }
        if fixed > 0 {
            tracing::info!(
                chats = fixed,
                "chats left running by the last host were stopped"
            );
        }
    }

    /// Host shutdown: stop every running turn and wait (briefly) for each to record its end.
    pub async fn shutdown(&self) {
        let ids: Vec<String> = self
            .live
            .lock()
            .map(|l| l.keys().cloned().collect())
            .unwrap_or_default();
        for id in &ids {
            self.tell(id, TurnMsg::Stop);
        }
        for _ in 0..200 {
            if self.live.lock().map_or(true, |l| l.is_empty()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub async fn list(&self, ctx: &Arc<HostCtx>) -> Result<Vec<Chat>, ProtoError> {
        self.recover(ctx);
        ctx.store()?.chats().map_err(store_err)
    }

    pub async fn get(&self, ctx: &Arc<HostCtx>, p: ChatIdParams) -> Result<ChatView, ProtoError> {
        self.recover(ctx);
        let chat = chat_or_404(ctx, &p.id)?;
        let items = ctx.store()?.chat_items(&p.id).map_err(store_err)?;
        let read_only = unavailable(ctx, chat.agent);
        let folder = Path::new(&chat.cwd);
        let folder_missing = !folder.is_dir();
        let branch = if folder_missing {
            None
        } else {
            git_branch(folder)
        };
        Ok(ChatView {
            chat,
            items,
            read_only,
            folder_missing,
            branch,
        })
    }

    /// `chat.new` (named `new_chat`: `new` reads as a constructor). On the host PC any folder
    /// that passes [`checked_folder`]; from a paired device only one of this PC's recent chat
    /// folders.
    pub async fn new_chat(
        &self,
        ctx: &Arc<HostCtx>,
        caller: &Caller,
        p: ChatNewParams,
    ) -> Result<Chat, ProtoError> {
        self.recover(ctx);
        let raw = p.cwd.trim();
        if raw.is_empty() {
            return Err(ProtoError::bad_request("Choose a folder for the chat."));
        }
        let agent = p.agent;
        // Claude Code chats are created as before (the window shows when it is missing); the
        // other agents must be detected here and supported.
        if agent != AgentKind::Claude {
            match ctx.services.agents.info(ctx, agent) {
                None => {
                    return Err(ProtoError::new(
                        ErrorCode::Unavailable,
                        format!(
                            "{} is not found on this PC. Install it, then refresh the agents.",
                            agent.display_name()
                        ),
                    ));
                }
                Some(info) if !info.can_start => {
                    return Err(ProtoError::new(
                        ErrorCode::Unavailable,
                        format!(
                            "{}.",
                            info.note.unwrap_or_else(|| format!(
                                "{} cannot run chats here",
                                agent.display_name()
                            ))
                        ),
                    ));
                }
                Some(_) => {}
            }
        }
        let model = model_for(ctx, agent, &p.model)?;
        let cwd = match &caller.principal {
            Principal::Device(_) => {
                let recent: Vec<String> = ctx
                    .store()?
                    .chats()
                    .map_err(store_err)?
                    .into_iter()
                    .map(|c| c.cwd)
                    .collect();
                let Some(found) = recent.into_iter().find(|c| norm(c) == norm(raw)) else {
                    return Err(forbidden(
                        "From another device, pick one of this PC's recent chat folders.",
                    ));
                };
                checked_folder(ctx, &found)?
            }
            Principal::Local | Principal::BareLocal => checked_folder(ctx, raw)?,
        };
        let now = ctx.now();
        let chat = Chat {
            id: format!("chat-{}", uuid::Uuid::new_v4().simple()),
            title: String::new(),
            cwd,
            agent,
            model,
            // Claude Code's session is named up front; the others report theirs.
            session_id: if agent == AgentKind::Claude {
                uuid::Uuid::new_v4().to_string()
            } else {
                String::new()
            },
            created: now,
            updated: now,
            state: ChatState::Idle,
            turns: 0,
        };
        save_chat(ctx, &chat)?;
        remember_choice(ctx, agent, &chat.model);
        tracing::info!(chat = %chat.id, %agent, "chat created");
        Ok(chat)
    }

    /// `chat.set_model`: the chat's model from its next turn (a running turn keeps its own).
    pub async fn set_model(
        &self,
        ctx: &Arc<HostCtx>,
        p: ChatSetModelParams,
    ) -> Result<Chat, ProtoError> {
        self.recover(ctx);
        let chat = chat_or_404(ctx, &p.id)?;
        let model = model_for(ctx, chat.agent, &p.model)?;
        let agent = chat.agent;
        let out = update_chat(ctx, &p.id, |c| c.model = model.clone())?
            .ok_or_else(|| ProtoError::not_found(format!("chat {}", p.id)))?;
        remember_choice(ctx, agent, &model);
        Ok(out)
    }

    /// `chat.set_agent`: continue the chat on another detected agent. A `divider` item marks
    /// the change; the session is cleared, so the next turn starts a new session with the new
    /// agent (it does not see the turns above); the transcript stays. The same agent only
    /// changes the model.
    pub async fn set_agent(
        &self,
        ctx: &Arc<HostCtx>,
        p: ChatSetAgentParams,
    ) -> Result<Chat, ProtoError> {
        self.recover(ctx);
        let chat = chat_or_404(ctx, &p.id)?;
        if self.is_live(&chat.id) || matches!(chat.state, ChatState::Running | ChatState::NeedsYou)
        {
            return Err(busy_on(chat.agent));
        }
        if matches!(chat.state, ChatState::InTerminal { .. }) {
            return Err(ProtoError::conflict(
                "This chat is open in the Terminals tab. Bring it back first.",
            ));
        }
        if p.agent == chat.agent {
            return self
                .set_model(
                    ctx,
                    ChatSetModelParams {
                        id: p.id,
                        model: p.model,
                    },
                )
                .await;
        }
        if let Some(why) = not_ready(ctx, p.agent) {
            return Err(ProtoError::new(ErrorCode::Unavailable, why));
        }
        let model = model_for(ctx, p.agent, &p.model)?;
        let agent = p.agent;
        let divider = {
            let store = ctx.store()?;
            let seq = store.next_chat_seq(&chat.id).map_err(store_err)?;
            let item = ChatItem {
                id: item_id(&chat.id, seq),
                chat_id: chat.id.clone(),
                seq,
                turn: chat.turns,
                at: ctx.now(),
                body: ChatItemBody::Divider {
                    text: format!(
                        "CONTINUED WITH {} · STARTS FRESH",
                        agent.display_name().to_uppercase()
                    ),
                },
            };
            store
                .upsert_chat_items(std::slice::from_ref(&item))
                .map_err(store_err)?;
            let _ = store.kv_delete(&format!("{SESSION_KV}{}", chat.id));
            item
        };
        publish(
            ctx,
            Event::ChatItems {
                chat_id: chat.id.clone(),
                items: vec![divider],
            },
        );
        let out = update_chat(ctx, &chat.id, |c| {
            c.agent = agent;
            c.model = model.clone();
            c.session_id = if agent == AgentKind::Claude {
                uuid::Uuid::new_v4().to_string()
            } else {
                String::new()
            };
        })?
        .ok_or_else(|| ProtoError::not_found(format!("chat {}", chat.id)))?;
        remember_choice(ctx, agent, &model);
        tracing::info!(chat = %chat.id, %agent, "chat continued with another agent");
        Ok(out)
    }

    /// Start a turn with the user's message; returns at once (items follow as `chat.item`).
    pub async fn send(&self, ctx: &Arc<HostCtx>, p: ChatSendParams) -> Result<Chat, ProtoError> {
        self.recover(ctx);
        if p.text.trim().is_empty() {
            return Err(ProtoError::bad_request("Type a message first."));
        }
        if p.text.chars().count() > MAX_MESSAGE_CHARS {
            return Err(ProtoError::bad_request(format!(
                "A message is at most {MAX_MESSAGE_CHARS} characters. Save longer text as a file in the folder and ask Claude to read it."
            )));
        }
        let mut chat = chat_or_404(ctx, &p.id)?;
        let agent = chat.agent;
        match chat.state {
            ChatState::Running | ChatState::NeedsYou => return Err(busy_on(agent)),
            ChatState::InTerminal { .. } => {
                return Err(ProtoError::conflict(
                    "This chat is open in the Terminals tab. Bring it back first.",
                ));
            }
            ChatState::Idle => {}
        }
        // Round 5: a folder that is gone is refused plainly (`ChatView::folder_missing` says so).
        if !Path::new(&chat.cwd).is_dir() {
            return Err(ProtoError::not_found(FOLDER_GONE));
        }
        let (cli, launcher) = if agent == AgentKind::Claude {
            (self.cli_path(ctx)?, None)
        } else {
            if let Some(why) = unavailable(ctx, agent) {
                return Err(ProtoError::new(ErrorCode::Unavailable, why));
            }
            let l = ctx.services.agents.launcher(agent).ok_or_else(|| {
                ProtoError::new(
                    ErrorCode::Unavailable,
                    format!("{} cannot be started on this PC.", agent.display_name()),
                )
            })?;
            (l.program.clone(), Some(l))
        };
        // H9c: the stored session id is checked again before it goes on Claude Code's command
        // line (a `.cmd` launcher reads it through cmd.exe); one that is not a plain id starts a
        // fresh session instead.
        if agent == AgentKind::Claude && !valid_session_id(&chat.session_id) {
            tracing::warn!(chat = %chat.id, "the stored session id is not a plain id; a fresh session");
            chat.session_id = uuid::Uuid::new_v4().to_string();
            if let Ok(store) = ctx.store() {
                let _ = store.kv_delete(&format!("{SESSION_KV}{}", chat.id));
            }
        }
        let (tx, rx) = mpsc::unbounded_channel();
        {
            let mut live = self
                .live
                .lock()
                .map_err(|_| ProtoError::internal("chat state poisoned"))?;
            if live.contains_key(&chat.id) {
                return Err(busy_on(agent));
            }
            live.insert(chat.id.clone(), LiveTurn { tx: tx.clone() });
        }
        let prepared = (|| -> Result<(u32, Chat), ProtoError> {
            let store = ctx.store()?;
            let seq = store.next_chat_seq(&chat.id).map_err(store_err)?;
            let now = ctx.now();
            let turn = chat.turns + 1;
            let user = ChatItem {
                id: item_id(&chat.id, seq),
                chat_id: chat.id.clone(),
                seq,
                turn,
                at: now,
                body: ChatItemBody::User {
                    text: p.text.clone(),
                },
            };
            store
                .upsert_chat_items(std::slice::from_ref(&user))
                .map_err(store_err)?;
            if chat.title.trim().is_empty() {
                chat.title = title_of(&p.text);
            }
            chat.turns = turn;
            chat.state = ChatState::Running;
            chat.updated = now;
            store.upsert_chat(&chat).map_err(store_err)?;
            drop(store);
            publish(
                ctx,
                Event::ChatItems {
                    chat_id: chat.id.clone(),
                    items: vec![user],
                },
            );
            Ok((seq, chat.clone()))
        })();
        let (seq, chat) = match prepared {
            Ok(v) => v,
            Err(e) => {
                if let Ok(mut live) = self.live.lock() {
                    live.remove(&chat.id);
                }
                return Err(e);
            }
        };
        publish_list(ctx);
        let session = if session_started(ctx, &chat.id) {
            ChatSession::Resume(chat.session_id.clone())
        } else {
            ChatSession::New(chat.session_id.clone())
        };
        let plan = TurnPlan {
            turn: chat.turns,
            base_seq: seq + 1,
            session,
            text: p.text,
            cli,
            launcher,
            chat: chat.clone(),
        };
        tokio::spawn(run_turn(ctx.clone(), plan, tx, rx));
        Ok(chat)
    }

    /// Stop the running turn (kills its process tree; waiting cards are denied). The chat's
    /// state follows on `chat.updated` once the turn has recorded its end.
    pub async fn stop(&self, ctx: &Arc<HostCtx>, p: ChatIdParams) -> Result<Chat, ProtoError> {
        self.recover(ctx);
        let chat = chat_or_404(ctx, &p.id)?;
        if self.tell(&chat.id, TurnMsg::Stop) {
            tracing::info!(chat = %chat.id, "chat turn stop requested");
        }
        Ok(chat)
    }

    /// Answer a permission card. A paired device may Allow or Deny, never `Always` (that
    /// changes what Claude may do on this PC). A bare local-token connection never gets here
    /// (`rpc::BRIDGE_ONLY`); refused again in case.
    pub async fn decide(
        &self,
        ctx: &Arc<HostCtx>,
        caller: &Caller,
        p: ChatDecideParams,
    ) -> Result<ChatItem, ProtoError> {
        self.recover(ctx);
        match caller.principal {
            Principal::BareLocal => {
                return Err(forbidden(
                    "chat.decide is answered in the Nostavio window or on a paired device only",
                ));
            }
            Principal::Device(_) if p.decision == PermissionDecision::Always => {
                return Err(forbidden(
                    "Always allow changes what Claude may do on that PC, so it is pressed there. Choose Allow or Deny here.",
                ));
            }
            _ => {}
        }
        // Addendum: only Claude Code raises permission cards.
        if let Some(id) = p.chat_id.as_deref()
            && let Some(chat) = ctx.store()?.chat(id).map_err(store_err)?
            && !chat.agent.caps().permission_cards
        {
            return Err(ProtoError::bad_request(format!(
                "{} raises no permission cards in Nostavio: what it may do is its own mode, set by the preset in Settings.",
                chat.agent.display_name()
            )));
        }
        let chat_id = self
            .pending
            .lock()
            .ok()
            .and_then(|m| m.get(&p.request_id).cloned());
        let Some(chat_id) = chat_id else {
            if ctx.demo {
                return self.decide_demo(ctx, &p);
            }
            return Err(ProtoError::not_found(
                "That permission request is no longer waiting.",
            ));
        };
        let (done, rx) = oneshot::channel();
        let msg = TurnMsg::Decide {
            request_id: p.request_id.clone(),
            decision: p.decision,
            done,
        };
        if !self.tell(&chat_id, msg) {
            return Err(ProtoError::not_found(
                "That permission request is no longer waiting.",
            ));
        }
        rx.await.unwrap_or_else(|_| {
            Err(ProtoError::not_found(
                "That permission request is no longer waiting.",
            ))
        })
    }

    /// The demo's cards have no turn behind them: the decision is recorded as it is.
    fn decide_demo(
        &self,
        ctx: &Arc<HostCtx>,
        p: &ChatDecideParams,
    ) -> Result<ChatItem, ProtoError> {
        let chats = ctx.store()?.chats().map_err(store_err)?;
        for chat in chats {
            let items = ctx.store()?.chat_items(&chat.id).map_err(store_err)?;
            let found = items.iter().find(|i| {
                matches!(&i.body, ChatItemBody::Permission { request_id, decision: None, .. } if *request_id == p.request_id)
            });
            if let Some(i) = found {
                let mut item = i.clone();
                if let ChatItemBody::Permission { decision, .. } = &mut item.body {
                    *decision = Some(p.decision);
                }
                ctx.store()?
                    .upsert_chat_items(std::slice::from_ref(&item))
                    .map_err(store_err)?;
                publish(
                    ctx,
                    Event::ChatPermission {
                        chat_id: chat.id.clone(),
                        item: item.clone(),
                    },
                );
                let still = items
                    .iter()
                    .any(|x| x.id != item.id && x.is_waiting_permission());
                if chat.state == ChatState::NeedsYou && !still {
                    update_chat(ctx, &chat.id, |c| c.state = ChatState::Idle)?;
                }
                return Ok(item);
            }
        }
        Err(ProtoError::not_found(
            "That permission request is no longer waiting.",
        ))
    }

    pub async fn rename(
        &self,
        ctx: &Arc<HostCtx>,
        p: ChatRenameParams,
    ) -> Result<Chat, ProtoError> {
        self.recover(ctx);
        let title: String = p
            .title
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        let title = title.trim().to_string();
        if title.is_empty() {
            return Err(ProtoError::bad_request("A chat needs a name."));
        }
        chat_or_404(ctx, &p.id)?;
        update_chat(ctx, &p.id, |c| c.title = title)?
            .ok_or_else(|| ProtoError::not_found(format!("chat {}", p.id)))
    }

    /// Remove Nostavio's copy of a chat (its items included). Claude Code's own transcript is
    /// left where it is.
    pub async fn remove(&self, ctx: &Arc<HostCtx>, p: ChatIdParams) -> Result<Empty, ProtoError> {
        self.recover(ctx);
        if self.is_live(&p.id) {
            return Err(ProtoError::conflict(
                "Claude is still answering in this chat. Stop it first.",
            ));
        }
        {
            let store = ctx.store()?;
            store.remove_chat(&p.id).map_err(store_err)?;
            let _ = store.kv_delete(&format!("{SESSION_KV}{}", p.id));
        }
        publish_list(ctx);
        tracing::info!(chat = %p.id, "chat removed (Claude Code's own transcript is kept)");
        Ok(Empty {})
    }

    /// Continue the chat's session in the Terminals tab: a new PowerShell in the chat's folder
    /// runs `claude --resume <id>` (then closes), and the chat is locked until that terminal
    /// ends or `chat.release`.
    pub async fn open_terminal(
        &self,
        ctx: &Arc<HostCtx>,
        p: ChatIdParams,
    ) -> Result<TermSession, ProtoError> {
        self.recover(ctx);
        let chat = chat_or_404(ctx, &p.id)?;
        if self.is_live(&chat.id) || matches!(chat.state, ChatState::Running | ChatState::NeedsYou)
        {
            return Err(busy());
        }
        if !Path::new(&chat.cwd).is_dir() {
            return Err(ProtoError::not_found(FOLDER_GONE));
        }
        if matches!(chat.state, ChatState::InTerminal { .. }) {
            return Err(ProtoError::conflict(
                "This chat is already open in a terminal.",
            ));
        }
        if chat.agent != AgentKind::Claude {
            return self.open_agent_terminal(ctx, chat).await;
        }
        let cli = self.cli_path(ctx)?;
        let started = session_started(ctx, &chat.id);
        let flag = if started { "--resume" } else { "--session-id" };
        // Built (and refused) before the terminal opens.
        let line = claude_terminal_line(&cli, flag, &chat.session_id)?;
        // Watch from before the terminal exists, so a quick exit is not missed.
        let bus = ctx.bus.subscribe();
        let title = if chat.title.is_empty() {
            "Claude".to_string()
        } else {
            format!("Claude · {}", chat.title)
        };
        let session = ctx
            .services
            .terminals
            .open(
                ctx,
                TermOpenParams {
                    cols: 0,
                    rows: 0,
                    shell: None,
                    cwd: Some(chat.cwd.clone()),
                    title: Some(title),
                },
            )
            .await?;
        ctx.services
            .terminals
            .input(
                ctx,
                TermInputParams {
                    session_id: session.id.clone(),
                    data: Bytes(line.into_bytes()),
                },
            )
            .await?;
        if !started {
            mark_session_started(ctx, &chat.id);
        }
        let term = session.id.clone();
        update_chat(ctx, &chat.id, |c| {
            c.state = ChatState::InTerminal {
                session_id: term.clone(),
            }
        })?;
        tokio::spawn(watch_terminal(ctx.clone(), chat.id.clone(), term, bus));
        tracing::info!(chat = %chat.id, "chat opened in a terminal");
        Ok(session)
    }

    /// Bring the chat back from the terminal (unlocks it; the terminal stays as it is).
    pub async fn release(&self, ctx: &Arc<HostCtx>, p: ChatIdParams) -> Result<Chat, ProtoError> {
        self.recover(ctx);
        let chat = chat_or_404(ctx, &p.id)?;
        if !matches!(chat.state, ChatState::InTerminal { .. }) {
            return Ok(chat);
        }
        update_chat(ctx, &p.id, |c| c.state = ChatState::Idle)?
            .ok_or_else(|| ProtoError::not_found(format!("chat {}", p.id)))
    }

    /// `Open in terminal` for Codex CLI, OpenCode and Gemini CLI: a new PowerShell in the
    /// chat's folder runs the agent's own resume command (`codex resume <id>`, `opencode -s
    /// <id>`, `gemini --resume <id>`) through its real program, each word quoted; the chat is
    /// locked as for Claude Code. There must be a session (a first turn reported one).
    async fn open_agent_terminal(
        &self,
        ctx: &Arc<HostCtx>,
        chat: Chat,
    ) -> Result<TermSession, ProtoError> {
        let agent = chat.agent;
        let name = agent.display_name();
        if let Some(why) = not_ready(ctx, agent) {
            return Err(ProtoError::new(ErrorCode::Unavailable, why));
        }
        if !valid_session_id(&chat.session_id) {
            return Err(ProtoError::conflict(format!(
                "There is no {name} session to open yet. Send a first message, then open it in a terminal."
            )));
        }
        let launcher = ctx.services.agents.launcher(agent).ok_or_else(|| {
            ProtoError::new(
                ErrorCode::Unavailable,
                format!("{name} cannot be started on this PC."),
            )
        })?;
        let words = launcher.argv(&adapter(agent).terminal_args(&chat.session_id));
        // Built (and refused) before the terminal opens.
        let line = terminal_line(&launcher.program, &words)?;
        let bus = ctx.bus.subscribe();
        let title = if chat.title.is_empty() {
            name.to_string()
        } else {
            format!("{name} · {}", chat.title)
        };
        let session = ctx
            .services
            .terminals
            .open(
                ctx,
                TermOpenParams {
                    cols: 0,
                    rows: 0,
                    shell: None,
                    cwd: Some(chat.cwd.clone()),
                    title: Some(title),
                },
            )
            .await?;
        ctx.services
            .terminals
            .input(
                ctx,
                TermInputParams {
                    session_id: session.id.clone(),
                    data: Bytes(line.into_bytes()),
                },
            )
            .await?;
        let term = session.id.clone();
        update_chat(ctx, &chat.id, |c| {
            c.state = ChatState::InTerminal {
                session_id: term.clone(),
            }
        })?;
        tokio::spawn(watch_terminal(ctx.clone(), chat.id.clone(), term, bus));
        tracing::info!(chat = %chat.id, %agent, "chat opened in a terminal");
        Ok(session)
    }
}

/// Unlock `chat_id` when the terminal `term` ends (or stop watching once it is no longer
/// locked by it).
async fn watch_terminal(
    ctx: Arc<HostCtx>,
    chat_id: String,
    term: String,
    mut bus: broadcast::Receiver<nv_proto::EventEnvelope>,
) {
    let locked_by_it = |ctx: &HostCtx| {
        ctx.store()
            .ok()
            .and_then(|s| s.chat(&chat_id).ok().flatten())
            .is_some_and(|c| {
                c.state
                    == ChatState::InTerminal {
                        session_id: term.clone(),
                    }
            })
    };
    let mut check = tokio::time::interval(Duration::from_secs(5));
    check.tick().await;
    loop {
        tokio::select! {
            ev = bus.recv() => match ev {
                Ok(env) => {
                    if let Event::TermClosed { session_id, .. } = &env.event
                        && *session_id == term
                    {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    if ctx.services.terminals.pid_of(&term).is_none() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = check.tick() => {
                if !locked_by_it(&ctx) {
                    return;
                }
                if ctx.services.terminals.pid_of(&term).is_none() {
                    break;
                }
            }
        }
    }
    if locked_by_it(&ctx) {
        let _ = update_chat(&ctx, &chat_id, |c| c.state = ChatState::Idle);
        tracing::info!(chat = %chat_id, "the chat's terminal ended: the chat is unlocked");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_inside_and_credentials() {
        assert!(inside("C:\\Users\\demo\\x", "c:/users/demo/"));
        assert!(inside("C:\\Users\\demo", "C:\\Users\\demo"));
        assert!(!inside("C:\\Users\\demo2", "C:\\Users\\demo"));
        let home = Path::new("C:\\Users\\demo");
        let f = credential_folders(home);
        for want in [".ssh", ".aws", ".docker", ".claude"] {
            assert!(f.iter().any(|p| p.ends_with(want)), "{want} not in {f:?}");
        }
        assert!(
            f.iter()
                .any(|p| p.ends_with(Path::new(".config").join("gh")))
        );
        assert!(!f.iter().any(|p| p == home), "never the home folder itself");
        assert_eq!(plain_path(Path::new(r"\\?\C:\x")), r"C:\x");
        assert_eq!(plain_path(Path::new(r"\\?\UNC\srv\x")), r"\\srv\x");
    }

    /// H9c: a session id the CLI reports is kept only when it is a plain id (every agent,
    /// Claude Code too), and is checked again when it is typed into a terminal; PowerShell
    /// quoting refuses control characters and the curly quotes PowerShell reads as `'`.
    #[test]
    fn session_ids_and_terminal_lines_are_plain() {
        let ok = "0b9f7c2e-5d1a-4c8e-9f3a-2b6d8e1c4a70";
        let hostile = [
            "x'; calc; '",
            "x\u{2019}; calc; \u{2019}",
            "x\u{2018}y",
            "x\u{201A}y",
            "x\u{201B}y",
            "a\nb",
            "a\rb",
            "a\u{1b}[2Jb",
            "a b",
        ];
        for agent in [AgentKind::Claude, AgentKind::Codex] {
            assert_eq!(
                kept_session(agent, Some(ok.into()), "old").as_deref(),
                Some(ok)
            );
            for bad in hostile {
                assert_eq!(
                    kept_session(agent, Some(bad.into()), "old"),
                    None,
                    "{agent:?} {bad:?}"
                );
            }
        }
        let cli = Path::new("C:\\Program Files\\Claude\\claude.exe");
        assert!(claude_terminal_line(cli, "--resume", ok).is_ok());
        for bad in hostile {
            assert!(
                claude_terminal_line(cli, "--resume", bad).is_err(),
                "{bad:?} reached the terminal"
            );
            // Any word (the other agents' ids are checked by `valid_session_id` before this):
            // a control character or a curly quote is refused, an ASCII quote is doubled.
            let line = terminal_line(cli, &["resume".into(), bad.into()]);
            if bad
                .chars()
                .any(|c| c.is_control() || ('\u{2018}'..='\u{201B}').contains(&c))
            {
                assert!(line.is_err(), "{bad:?} reached the terminal");
            } else if cfg!(windows) {
                let line = line.unwrap();
                assert!(
                    line.contains(&format!("'{}'", bad.replace('\'', "''"))),
                    "{line}"
                );
            }
        }
        // Quoting itself: an ASCII quote doubled; a curly quote or a control character refused.
        assert_eq!(ps_quote("C:\\it's").as_deref(), Some("'C:\\it''s'"));
        for c in [
            '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}', '\n', '\u{0}', '\u{85}',
        ] {
            assert_eq!(ps_quote(&format!("a{c}b")), None, "{c:?}");
        }
    }

    /// Security round: no chat may run in the update signing key's folder, an agent's sign-in
    /// or settings folder, the GitHub CLI's folder or Nostavio's own folders (both lists), and
    /// `Always allow` never gives a prefix to a command that names one (this platform's list).
    #[test]
    fn new_credential_folders_cannot_hold_a_chat_or_get_a_prefix() {
        let check = |home: &Path, list: &[&str], wants: &[&str]| {
            let f = credential_folders_in(home, list);
            for want in wants {
                let p = want
                    .split('/')
                    .fold(home.to_path_buf(), |acc, part| acc.join(part));
                assert!(f.contains(&p), "{p:?} not in {f:?}");
                let inner = p.join("x");
                let (c, q) = (inner.to_string_lossy(), p.to_string_lossy());
                assert!(inside(&c, &q), "{c} inside {q}");
            }
            assert!(!f.iter().any(|p| p == home), "never the home folder itself");
        };
        let shared = [
            ".tauri",
            ".codex",
            ".gemini",
            ".local/share/opencode",
            ".config/opencode",
            ".claude",
            ".ssh",
            ".aws",
            ".config/gh",
        ];
        let win: Vec<&str> = shared
            .iter()
            .copied()
            .chain([
                "AppData/Roaming/GitHub CLI",
                "AppData/Local/Nostavio",
                "AppData/Roaming/Nostavio",
            ])
            .collect();
        let mac: Vec<&str> = shared
            .iter()
            .copied()
            .chain(["Library/Application Support/Nostavio"])
            .collect();
        check(
            Path::new("C:\\Users\\demo"),
            nv_core::ALWAYS_DENIED_WINDOWS,
            &win,
        );
        check(
            Path::new("/Users/robin"),
            nv_core::ALWAYS_DENIED_MACOS,
            &mac,
        );
        let data = "C:\\Users\\demo\\AppData\\Local\\Nostavio";
        let mine = if cfg!(windows) { &win } else { &mac };
        for folder in mine {
            for cmd in [
                format!("cat ~/{folder}/x"),
                format!("type ~\\{}\\x", folder.replace('/', "\\")),
                format!("ls ~/{}", folder.to_ascii_uppercase()),
            ] {
                assert_eq!(nv_agent::chat::command_prefix(&cmd, data), None, "{cmd}");
            }
        }
        for file in ["~/.npmrc", "~/.git-credentials", "~/.claude.json"] {
            let cmd = format!("cat {file}");
            assert_eq!(nv_agent::chat::command_prefix(&cmd, data), None, "{cmd}");
        }
        assert!(nv_agent::chat::command_prefix("cat README.md", data).is_some());
    }

    #[test]
    fn the_branch_is_read_from_head_as_text() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(git_branch(t.path()), None, "not a repository");
        std::fs::create_dir_all(t.path().join(".git")).unwrap();
        std::fs::write(
            t.path().join(".git").join("HEAD"),
            "ref: refs/heads/tide-tables\n",
        )
        .unwrap();
        assert_eq!(git_branch(t.path()).as_deref(), Some("tide-tables"));
        std::fs::write(
            t.path().join(".git").join("HEAD"),
            "3f2a9c0d4b5e6f708192a3b4c5d6e7f8091a2b3c\n",
        )
        .unwrap();
        assert_eq!(git_branch(t.path()), None, "detached");
        // A worktree's `.git` file.
        let wt = tempfile::tempdir().unwrap();
        let gd = t.path().join(".git").join("worktrees").join("wt");
        std::fs::create_dir_all(&gd).unwrap();
        std::fs::write(gd.join("HEAD"), "ref: refs/heads/harbor/map\n").unwrap();
        std::fs::write(
            wt.path().join(".git"),
            format!("gitdir: {}\n", gd.display()),
        )
        .unwrap();
        assert_eq!(git_branch(wt.path()).as_deref(), Some("harbor/map"));
    }

    #[test]
    fn titles_models_and_quotes() {
        assert_eq!(title_of("\n  What changed?\nmore"), "What changed?");
        let long = title_of(&"tide ".repeat(40));
        assert!(long.ends_with('…') && long.chars().count() <= MAX_TITLE_CHARS);
        assert!(checked_model("claude-sonnet-4-5[1m]").is_ok());
        assert!(checked_model("").is_ok());
        assert!(checked_model("sonnet; rm -rf").is_err());
        assert_eq!(
            ps_quote("C:\\it's\\claude.exe").as_deref(),
            Some("'C:\\it''s\\claude.exe'")
        );
    }

    #[test]
    fn the_unix_terminal_line_quotes_every_word() {
        let w = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(
            posix_terminal_line(&w(&[
                "/Users/robin/.local/bin/claude",
                "--resume",
                "0199a2"
            ]))
            .as_deref(),
            Some("exec '/Users/robin/.local/bin/claude' '--resume' '0199a2'\r")
        );
        // Spaces, quotes, `$`, backticks, globs, `;` and `&`: all literal inside the quotes.
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
        assert_eq!(
            posix_terminal_line(&w(&[
                "/Applications/My Tools/bin/node",
                "/opt/x/it's.js",
                "$(rm -rf ~)",
                "`id`",
                "a;b&c|d",
                "*",
                "$HOME",
                "\\",
            ]))
            .as_deref(),
            Some(
                "exec '/Applications/My Tools/bin/node' '/opt/x/it'\\''s.js' '$(rm -rf ~)' '`id`' 'a;b&c|d' '*' '$HOME' '\\'\r"
            )
        );
        // A line break, a carriage return, a NUL or any control character: refused.
        for bad in ["a\nb", "a\rb", "a\0b", "a\u{1b}[2Jb", "\t"] {
            assert_eq!(
                posix_terminal_line(&w(&["/bin/agent", bad])),
                None,
                "{bad:?}"
            );
        }
        assert_eq!(posix_terminal_line(&[]), None);
        // The quoting round-trips through a POSIX word splitter: one word each, unchanged.
        for s in ["plain", "it's", "''", "a'b'c", " lead", "trail ", "$x`y`"] {
            assert_eq!(posix_unquote(&sh_quote(s)), s, "{s:?}");
        }
    }

    /// The single-quote rules of a POSIX shell, for the round trip above: outside quotes `\x`
    /// is `x`, inside `'...'` everything is literal.
    fn posix_unquote(q: &str) -> String {
        let mut out = String::new();
        let mut inside = false;
        let mut chars = q.chars();
        while let Some(c) = chars.next() {
            match (inside, c) {
                (_, '\'') => inside = !inside,
                (false, '\\') => out.extend(chars.next()),
                (_, c) => out.push(c),
            }
        }
        out
    }

    /// A chat's folder may not be a Mac keychain, cookie or browser-profile folder (or inside
    /// one): every such folder of the Mac's list, and never the home folder itself.
    #[test]
    fn mac_credential_folders_cannot_hold_a_chat() {
        let home = Path::new("/Users/robin");
        let f = credential_folders_in(home, nv_core::ALWAYS_DENIED_MACOS);
        let lib = home.join("Library");
        let support = lib.join("Application Support");
        for want in [
            lib.join("Keychains"),
            lib.join("Cookies"),
            lib.join("HTTPStorages"),
            lib.join("Safari"),
            lib.join("Containers").join("com.apple.Safari"),
            support.join("Google").join("Chrome"),
            support.join("Google").join("Chrome Beta"),
            support.join("Google").join("Chrome Dev"),
            support.join("Google").join("Chrome Canary"),
            support.join("Chromium"),
            support.join("Microsoft Edge"),
            support.join("Microsoft Edge Beta"),
            support.join("Microsoft Edge Dev"),
            support.join("Microsoft Edge Canary"),
            support.join("BraveSoftware"),
            support.join("Firefox").join("Profiles"),
            home.join(".ssh"),
            home.join(".claude"),
        ] {
            assert!(f.contains(&want), "{want:?} not in {f:?}");
            let inner = want.join("Default");
            let (c, p) = (inner.to_string_lossy(), want.to_string_lossy());
            assert!(inside(&c, &p), "{c} inside {p}");
        }
        assert!(!f.iter().any(|p| p == home || p == &lib || p == &support));
    }

    #[test]
    fn folders_compare_without_case_on_windows_and_macos() {
        assert_eq!(
            norm_for("/Users/Robin/Library/Keychains/", true),
            norm_for("/users/robin/library/keychains", true)
        );
        assert_ne!(
            norm_for("/home/Robin", false),
            norm_for("/home/robin", false)
        );
        assert_eq!(norm("C:/X/"), norm("C:\\X"));
        if cfg!(any(windows, target_os = "macos")) {
            assert!(inside(
                "/Users/Robin/LIBRARY/Keychains/login.keychain-db",
                "/Users/robin/Library/Keychains"
            ));
        }
    }
}
