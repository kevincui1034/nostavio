//! First-run steps that change the PC (the first-run card's buttons).
//!
//! `chrome_profile` creates the dedicated profile folder (`DataDir::chrome_profile`) and opens
//! Chrome on it (a visible window), so the user can sign in to the job sites they use; it
//! answers the resulting `ChromeStatus`. Host PC only. Never the user's own Chrome profile.
//!
//! `install_claude` runs Anthropic's installer for Claude Code in a host terminal, so the user
//! watches what it does. What runs is [`nv_proto::CLAUDE_INSTALL_COMMAND`], the Windows command
//! from Anthropic's setup instructions, given to Windows PowerShell as its one command
//! ([`installer_args`]); nothing in it comes from the caller, and the call takes no parameters.
//! The window shows that line before the user starts it (`HostStatus::claude_install_command`).
//! The terminal ends when the installer does; the host then looks for agents again, so the
//! window shows Claude Code without `Check again`. One install at a time. Windows only: on
//! other systems the window links to the instructions.
//!
//! `sign_in_claude` opens a host terminal on the Claude Code the host found (by its full path:
//! a program installed a minute ago is not on this process's PATH yet), where the user signs
//! in. Claude Code opens the browser page and keeps the sign-in itself; no key, password or
//! token passes through Nostavio. When that terminal ends the host looks again.
//!
//! Both are for the window on the host PC (`rpc::ACCESS`), and only a host that runs the user's
//! real Claude Code does either: never a test host, the demo or the sandbox
//! ([`Setup::allow_claude_setup`], `Outside::claude_setup`).
//!
//! Owner: nv-host (core).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nv_proto::{
    Bytes, CLAUDE_INSTALL_COMMAND, ChromeStatus, ErrorCode, Event, EventEnvelope, ProtoError,
    TermInputParams, TermOpenParams, TermSession,
};
use tokio::sync::broadcast;

use crate::ctx::HostCtx;
use crate::services::terminals::resolve_shell;

/// The installer's terminal tab.
pub const INSTALL_TITLE: &str = "Install Claude Code";
/// The sign-in's terminal tab.
pub const SIGN_IN_TITLE: &str = "Claude Code sign-in";

/// How Windows PowerShell is started for the installer: no banner, no profile script, and the
/// documented line as its one command, so the terminal ends when the installer does (with its
/// exit code).
pub fn installer_args() -> Vec<String> {
    one_command_args(CLAUDE_INSTALL_COMMAND)
}

/// PowerShell's arguments to run `line` and end. The host only ever passes
/// [`CLAUDE_INSTALL_COMMAND`]; tests pass a harmless line through the same arguments.
pub fn one_command_args(line: &str) -> Vec<String> {
    ["-NoLogo", "-NoProfile", "-Command", line]
        .map(String::from)
        .to_vec()
}

/// The PowerShell the installer runs in: Windows PowerShell, which Anthropic's instructions
/// name, else PowerShell 7 (it runs the same line).
pub fn installer_shell() -> Result<PathBuf, ProtoError> {
    resolve_shell(Some("powershell"))
        .or_else(|_| resolve_shell(None))
        .map(|(program, _)| program)
}

/// A program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// Tests: what runs in place of the installer and of Claude Code.
#[derive(Debug, Clone, Default)]
pub struct StandIn {
    pub installer: Option<Program>,
    pub claude: Option<PathBuf>,
}

#[derive(Default)]
pub struct Setup {
    /// This host installs Claude Code and opens its sign-in (the real host only).
    claude_setup: AtomicBool,
    /// Tests only (debug builds): see [`Setup::use_stand_in`].
    stand_in: std::sync::Mutex<StandIn>,
    /// The terminal the installer runs in.
    installing: tokio::sync::Mutex<Option<String>>,
}

fn unavailable(why: &str) -> ProtoError {
    ProtoError::new(ErrorCode::Unavailable, why)
}

impl Setup {
    pub async fn chrome_profile(&self, ctx: &Arc<HostCtx>) -> Result<ChromeStatus, ProtoError> {
        let dir = ctx.data.chrome_profile();
        std::fs::create_dir_all(&dir).map_err(|e| {
            ProtoError::internal(format!(
                "cannot create the Chrome profile folder: {}",
                e.kind()
            ))
        })?;
        if let Some(chrome) = ctx.services.system.chrome()
            && let Err(e) = chrome.get().await
        {
            tracing::warn!("opening Chrome on the dedicated profile: {e}");
            return Err(ProtoError::new(
                ErrorCode::Unavailable,
                format!("Chrome did not open: {e}"),
            ));
        }
        ctx.services.system.invalidate_chrome();
        let mut status = ctx.services.system.chrome_status(ctx);
        status.profile_ready = true;
        Ok(status)
    }

    /// The real host: it may run Anthropic's installer and start the user's Claude Code.
    pub fn allow_claude_setup(&self) {
        self.claude_setup.store(true, Ordering::SeqCst);
    }

    /// Tests only (debug builds): `stand_in` runs in place of the installer and of Claude Code,
    /// in a host that would otherwise refuse both. Nothing on the wire reaches this.
    #[cfg(debug_assertions)]
    pub fn use_stand_in(&self, stand_in: StandIn) {
        if let Ok(mut s) = self.stand_in.lock() {
            *s = stand_in;
        }
    }

    fn stand_in(&self) -> StandIn {
        if cfg!(debug_assertions) {
            self.stand_in.lock().map(|s| s.clone()).unwrap_or_default()
        } else {
            StandIn::default()
        }
    }

    /// What `Install Claude Code` runs on this host, for the status: the documented line on a
    /// Windows host that installs; `None` anywhere else (the window links to the instructions).
    pub fn install_command(&self) -> Option<&'static str> {
        (cfg!(windows) && self.claude_setup.load(Ordering::SeqCst))
            .then_some(CLAUDE_INSTALL_COMMAND)
    }

    fn installer(&self) -> Result<Program, ProtoError> {
        if let Some(p) = self.stand_in().installer {
            return Ok(p);
        }
        if !self.claude_setup.load(Ordering::SeqCst) {
            return Err(unavailable(
                "Nothing is installed from the demo or the sandbox.",
            ));
        }
        if !cfg!(windows) {
            return Err(unavailable(
                "Claude Code is installed from this window on Windows only. Follow Anthropic's instructions on this system.",
            ));
        }
        Ok(Program {
            program: installer_shell()?,
            args: installer_args(),
        })
    }

    /// `setup.install_claude`: the installer in a host terminal. While one runs, the same
    /// terminal is answered again.
    pub async fn install_claude(&self, ctx: &Arc<HostCtx>) -> Result<TermSession, ProtoError> {
        let what = self.installer()?;
        let mut installing = self.installing.lock().await;
        if let Some(running) = installing
            .as_deref()
            .and_then(|id| ctx.services.terminals.running(id))
        {
            return Ok(running);
        }
        // Watch from before the terminal exists, so a quick end is not missed.
        let bus = ctx.bus.subscribe();
        let session = ctx
            .services
            .terminals
            .run(ctx, what.program, what.args, INSTALL_TITLE)
            .await?;
        *installing = Some(session.id.clone());
        drop(installing);
        tokio::spawn(look_again_when_closed(ctx.clone(), session.id.clone(), bus));
        tracing::info!(session = %session.id, "the Claude Code installer started in a terminal");
        Ok(session)
    }

    /// The Claude Code to sign in to: the one the host found.
    fn claude(&self, ctx: &HostCtx) -> Result<PathBuf, ProtoError> {
        if let Some(p) = self.stand_in().claude {
            return Ok(p);
        }
        if !self.claude_setup.load(Ordering::SeqCst) {
            return Err(unavailable(
                "There is no sign-in in the demo or the sandbox.",
            ));
        }
        ctx.services
            .system
            .shared_cli()
            .read()
            .ok()
            .and_then(|c| c.as_ref().map(|c| c.path.clone()))
            .ok_or_else(|| {
                unavailable("Claude Code was not found on this PC. Install it, then sign in.")
            })
    }

    /// `setup.sign_in_claude`: a host terminal that runs Claude Code (and closes with it), for
    /// the user to sign in there.
    pub async fn sign_in_claude(&self, ctx: &Arc<HostCtx>) -> Result<TermSession, ProtoError> {
        let cli = self.claude(ctx)?;
        // Built (and refused) before the terminal opens.
        let line = crate::services::chat::terminal_line(&cli, &[]).map_err(|_| {
            ProtoError::bad_request("Claude Code cannot be started in a terminal from its folder.")
        })?;
        let bus = ctx.bus.subscribe();
        let terminals = &ctx.services.terminals;
        let session = terminals
            .open(
                ctx,
                TermOpenParams {
                    cols: 0,
                    rows: 0,
                    shell: None,
                    cwd: None,
                    title: Some(SIGN_IN_TITLE.into()),
                },
            )
            .await?;
        terminals
            .input(
                ctx,
                TermInputParams {
                    session_id: session.id.clone(),
                    data: Bytes(line.into_bytes()),
                },
            )
            .await?;
        tokio::spawn(look_again_when_closed(ctx.clone(), session.id.clone(), bus));
        tracing::info!(session = %session.id, "Claude Code opened in a terminal for the sign-in");
        Ok(session)
    }
}

/// When the terminal `term` ends: look for the agents again (Claude Code's install folders,
/// its version, its sign-in), so the window shows what the installer or the sign-in changed.
/// `agents.updated` follows either way, and `sys.updated` when Claude Code's state changed.
async fn look_again_when_closed(
    ctx: Arc<HostCtx>,
    term: String,
    mut bus: broadcast::Receiver<EventEnvelope>,
) {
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
                // Events were missed: the check below sees whether it ended.
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = check.tick() => {
                if ctx.services.terminals.running(&term).is_none() {
                    break;
                }
            }
        }
    }
    if let Err(e) = ctx.services.agents.refresh(&ctx).await {
        tracing::warn!("looking for agents after a set-up terminal ended: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_is_the_documented_line_and_nothing_else() {
        assert_eq!(
            installer_args(),
            [
                "-NoLogo",
                "-NoProfile",
                "-Command",
                "irm https://claude.ai/install.ps1 | iex"
            ]
        );
    }

    #[test]
    fn only_a_host_that_was_allowed_installs_or_signs_in() {
        let setup = Setup::default();
        assert_eq!(setup.install_command(), None, "a test host, the demo");
        let e = setup.installer().unwrap_err();
        assert_eq!(e.code, ErrorCode::Unavailable);
        setup.allow_claude_setup();
        // Windows offers it; any other system keeps the link to the instructions.
        assert_eq!(
            setup.install_command(),
            cfg!(windows).then_some(CLAUDE_INSTALL_COMMAND)
        );
        if cfg!(windows) {
            let p = setup.installer().unwrap();
            assert_eq!(p.args, installer_args());
            let exe = p
                .program
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase());
            assert!(
                matches!(exe.as_deref(), Some("powershell.exe" | "pwsh.exe")),
                "{exe:?}"
            );
        } else {
            assert_eq!(setup.installer().unwrap_err().code, ErrorCode::Unavailable);
        }
    }
}
