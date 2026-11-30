//! Round 5, what Claude may do in a chat (`nostavio-chat-permissions.md` §5): `agent_perms.get`,
//! `agent_perms.set` (host PC only: `rpc::ACCESS` refuses it from a paired device; a bare
//! local-token connection is read-only for it, `rpc::BRIDGE_ONLY`; checked again here).
//!
//! - The stored permissions (`Store::agent_perms` / `set_agent_perms`, which keep the built-in
//!   always-denied list whatever a client sends), validated on the way in: command prefixes
//!   trimmed, inner spaces collapsed, deduplicated, at most [`MAX_COMMANDS`] of at most
//!   [`MAX_COMMAND_CHARS`] characters, none holding a character that would change the rule
//!   (`(`, `)`, `*`, a control character).
//! - The read-only document: exactly what a chat gets (`nv_core::settings_document`), for the
//!   placeholder folder [`PLACEHOLDER_FOLDER`] and this host's data folder.
//! - A managed (company) Claude Code policy is detected only by its documented files existing
//!   ([`managed_policy_paths`]); they are never opened.
//! - [`AgentPermsService::add_prefix`]: `Always allow` (from `chat.decide`) adds a command's
//!   prefix; the next turn's settings document carries it.
//!
//! - Addendum (§9.3): per detected agent, the exact flags the current preset gives it
//!   ([`preset_flags`]) and what that means for it. The settings document, the allowed
//!   commands, `Always allow` and the always-denied paths are Claude Code's alone.
//!
//! There is no `agent_perms` event in the contract: clients read `agent_perms.get` again.
//!
//! Owner: round 5, area D.

use std::path::PathBuf;
use std::sync::Arc;

use nv_core::{AgentKind, AgentPerms, PermPreset, settings_document};
use nv_proto::{AgentPermsSetParams, AgentPermsView, AgentPresetFlags, ErrorCode, ProtoError};

use crate::ctx::{HostCtx, Principal, store_err};
use crate::rpc::Caller;

/// Most allowed command prefixes kept.
pub const MAX_COMMANDS: usize = 100;
/// Longest allowed command prefix.
pub const MAX_COMMAND_CHARS: usize = 80;
/// The folder the read-only document is shown for (the demo's document uses the same).
pub const PLACEHOLDER_FOLDER: &str = "<the chat's folder>";

#[derive(Default)]
pub struct AgentPermsService {}

/// The permissions a client sent, cleaned and checked. `Err` holds a sentence for the user.
pub fn validate(perms: AgentPerms) -> Result<AgentPerms, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in &perms.allowed_commands {
        let c = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if c.is_empty() {
            continue;
        }
        if c.chars()
            .any(|ch| ch.is_control() || matches!(ch, '(' | ')' | '*'))
        {
            return Err(format!(
                "`{}` cannot be an allowed command: brackets and `*` are not allowed in one.",
                c.chars().take(40).collect::<String>()
            ));
        }
        if c.chars().count() > MAX_COMMAND_CHARS {
            return Err(format!(
                "An allowed command is at most {MAX_COMMAND_CHARS} characters."
            ));
        }
        if !out.contains(&c) {
            out.push(c);
        }
    }
    if out.len() > MAX_COMMANDS {
        return Err(format!("At most {MAX_COMMANDS} allowed commands."));
    }
    Ok(AgentPerms {
        preset: perms.preset,
        allowed_commands: out,
        always_denied: Vec::new(),
    }
    .normalized())
}

/// The documented locations of a managed Claude Code settings file on this platform.
pub fn managed_policy_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        // Current location, then the older one.
        let pf = std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\Program Files"));
        out.push(pf.join("ClaudeCode").join("managed-settings.json"));
        let pd = std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\ProgramData"));
        out.push(pd.join("ClaudeCode").join("managed-settings.json"));
    } else if cfg!(target_os = "macos") {
        out.push(PathBuf::from(
            "/Library/Application Support/ClaudeCode/managed-settings.json",
        ));
    } else {
        out.push(PathBuf::from("/etc/claude-code/managed-settings.json"));
    }
    out
}

/// Whether any of `paths` exists. Only the file's existence is checked; it is never opened.
pub fn managed_policy_present(paths: &[PathBuf]) -> bool {
    paths.iter().any(|p| p.exists())
}

/// This host's data folder as the settings document names it.
pub fn data_dir_text(ctx: &HostCtx) -> String {
    std::path::absolute(&ctx.data.root)
        .unwrap_or_else(|_| ctx.data.root.clone())
        .to_string_lossy()
        .into_owned()
}

/// Addendum: the exact flags the preset gives each detected agent (Claude Code: `--settings`
/// with the document above, and its permission tool), and what the preset means for it.
pub fn preset_flags(agents: &[AgentKind], preset: PermPreset) -> Vec<AgentPresetFlags> {
    agents
        .iter()
        .map(|k| AgentPresetFlags {
            agent: *k,
            flags: nv_agent::chat::adapter(*k).preset_flags(preset),
            note: k.preset_note(preset),
        })
        .collect()
}

fn view(ctx: &HostCtx, perms: AgentPerms) -> AgentPermsView {
    let detected: Vec<AgentKind> = ctx
        .services
        .agents
        .infos(ctx)
        .into_iter()
        .map(|a| a.kind)
        .collect();
    AgentPermsView {
        document: settings_document(&perms, PLACEHOLDER_FOLDER, &data_dir_text(ctx)),
        agents: preset_flags(&detected, perms.preset),
        perms,
        managed_policy: managed_policy_present(&managed_policy_paths()),
        default_allowed_commands: nv_core::DEFAULT_ALLOWED_COMMANDS
            .iter()
            .map(|c| c.to_string())
            .collect(),
        default_folder: default_chat_folder(ctx),
    }
}

/// A new chat's default folder: the host user's Documents folder; in the sandbox its own
/// profile's (inside the data folder); none in the demo or when the host has no Documents.
pub fn default_chat_folder(ctx: &HostCtx) -> String {
    let dir = if ctx.demo {
        None
    } else if ctx.sandbox {
        Some(crate::sandbox::profile_root(&ctx.data.root).join("Documents"))
    } else {
        directories::UserDirs::new()
            .and_then(|u| u.document_dir().map(std::path::Path::to_path_buf))
    };
    dir.filter(|d| d.is_dir())
        .map(|d| d.display().to_string())
        .unwrap_or_default()
}

/// Only the window on the host PC changes the permissions.
fn host_window_only(caller: &Caller, what: &str) -> Result<(), ProtoError> {
    match caller.principal {
        Principal::Local => Ok(()),
        Principal::BareLocal => Err(ProtoError::new(
            ErrorCode::Forbidden,
            format!("{what} is answered in the Nostavio window only"),
        )),
        Principal::Device(_) => Err(ProtoError::new(
            ErrorCode::Forbidden,
            format!("{what} is only available on the host PC"),
        )),
    }
}

impl AgentPermsService {
    pub async fn get(&self, ctx: &Arc<HostCtx>) -> Result<AgentPermsView, ProtoError> {
        let perms = ctx.store()?.agent_perms().map_err(store_err)?;
        Ok(view(ctx, perms))
    }

    pub async fn set(
        &self,
        ctx: &Arc<HostCtx>,
        caller: &Caller,
        p: AgentPermsSetParams,
    ) -> Result<AgentPermsView, ProtoError> {
        host_window_only(caller, "agent_perms.set")?;
        let perms = validate(p.perms).map_err(ProtoError::bad_request)?;
        ctx.store()?
            .set_agent_perms(&perms, ctx.now())
            .map_err(store_err)?;
        tracing::info!(
            preset = ?perms.preset,
            commands = perms.allowed_commands.len(),
            "what Claude may do in a chat was changed"
        );
        let stored = ctx.store()?.agent_perms().map_err(store_err)?;
        Ok(view(ctx, stored))
    }

    /// `Always allow`: add `prefix` to the allowed commands. `Ok(false)` when it was already
    /// there or the list is full.
    pub fn add_prefix(&self, ctx: &HostCtx, prefix: &str) -> Result<bool, ProtoError> {
        let store = ctx.store()?;
        let mut perms = store.agent_perms().map_err(store_err)?;
        let prefix = prefix.split_whitespace().collect::<Vec<_>>().join(" ");
        if prefix.is_empty() || perms.allowed_commands.contains(&prefix) {
            return Ok(false);
        }
        perms.allowed_commands.push(prefix);
        match validate(perms) {
            Ok(v) => {
                store.set_agent_perms(&v, ctx.now()).map_err(store_err)?;
                Ok(true)
            }
            Err(why) => {
                tracing::info!("a command prefix was not added: {why}");
                Ok(false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use nv_core::{ALWAYS_DENIED, PermPreset};

    #[test]
    fn prefixes_are_trimmed_deduplicated_capped_and_checked() {
        let sent = AgentPerms {
            preset: PermPreset::Ask,
            allowed_commands: vec![
                "  git   status ".into(),
                "git status".into(),
                "".into(),
                "make lint".into(),
            ],
            always_denied: Vec::new(),
        };
        let v = validate(sent).unwrap();
        assert_eq!(v.allowed_commands, ["git status", "make lint"]);
        assert_eq!(v.always_denied.len(), ALWAYS_DENIED.len(), "not settable");
        for bad in ["npm run *", "git status)", "rm (x)", "a\u{7}b"] {
            let p = AgentPerms {
                allowed_commands: vec![bad.into()],
                ..AgentPerms::default()
            };
            assert!(validate(p).is_err(), "{bad:?}");
        }
        let long = AgentPerms {
            allowed_commands: vec!["x".repeat(MAX_COMMAND_CHARS + 1)],
            ..AgentPerms::default()
        };
        assert!(validate(long).is_err());
        let many = AgentPerms {
            allowed_commands: (0..=MAX_COMMANDS).map(|i| format!("tool{i}")).collect(),
            ..AgentPerms::default()
        };
        assert!(validate(many).is_err());
    }

    #[test]
    fn a_managed_policy_is_found_by_its_file_only() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("ClaudeCode").join("managed-settings.json");
        assert!(!managed_policy_present(std::slice::from_ref(&p)));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"not even json").unwrap();
        assert!(managed_policy_present(&[p]));
        assert!(
            managed_policy_paths()
                .iter()
                .all(|p| p.ends_with("managed-settings.json"))
        );
    }
}
