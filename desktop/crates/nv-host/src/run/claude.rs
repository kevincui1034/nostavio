//! [`LazyClaude`]: the user's Claude Code CLI, found lazily. The host holds it as
//! `ctx.deps.agent`; until discovery finds the CLI every run fails with
//! `AgentError::NotFound`, which the run loop turns into a question for the user (never a crash).

use std::sync::{Arc, RwLock};

use nv_agent::{Agent, AgentError, ClaudeCli, ClaudeRunner, RunHandle, RunSpec};

/// The CLI found by discovery, shared with the system service that refreshes it.
pub type SharedCli = Arc<RwLock<Option<ClaudeCli>>>;

pub struct LazyClaude {
    pub cli: SharedCli,
}

impl Agent for LazyClaude {
    fn run(&self, spec: RunSpec) -> nv_agent::Result<RunHandle> {
        let cli = self
            .cli
            .read()
            .map_err(|_| AgentError::Spawn("the Claude Code state is unavailable".into()))?
            .clone();
        match cli {
            Some(cli) => ClaudeRunner::new(cli).run(spec),
            None => Err(AgentError::NotFound),
        }
    }
}
