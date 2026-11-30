//! Claude Code: its turn is a [`crate::chat::ChatTurnSpec`] (the settings document for the
//! preset and the per-turn permission tool, unchanged from round 5's area D); this adapter
//! carries what the seam asks of every agent. Its preset flags (`nv_core::AgentKind::
//! preset_flags`) are the same in every preset: the document behind `--settings` changes.

use nv_core::AgentKind;

use super::{AgentAdapter, AgentTurnArgs};
use crate::chat::parse::{ClaudeLines, LineParser};

pub struct ClaudeAdapter;

impl AgentAdapter for ClaudeAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::Claude
    }

    fn turn_args(&self, _t: &AgentTurnArgs<'_>) -> Option<Vec<String>> {
        None
    }

    fn parser(&self, _cwd: &str) -> Box<dyn LineParser> {
        Box::new(ClaudeLines)
    }

    fn terminal_args(&self, session: &str) -> Vec<String> {
        vec!["--resume".into(), session.into()]
    }

    fn npm_package(&self) -> Option<(&'static str, &'static str)> {
        Some(("@anthropic-ai/claude-code", "claude"))
    }

    /// Round 6: Claude Code's task mode is the automation runner, unchanged: `RunSpec::for_task`
    /// (no built-in tool, text tasks no MCP tool, the fill task only the host's tools, hooks and
    /// slash commands off, a fresh session) run by `ClaudeRunner`.
    fn task_mode(&self) -> super::TaskMode {
        super::TaskMode::ClaudeRunSpec
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::permission_tool_full_name;
    use nv_core::PermPreset;

    #[test]
    fn the_flags_name_the_permission_tool_it_is_given() {
        for preset in [PermPreset::Ask, PermPreset::Usual, PermPreset::Everything] {
            let f = ClaudeAdapter.preset_flags(preset);
            let i = f
                .iter()
                .position(|w| w == "--permission-prompt-tool")
                .unwrap_or(0);
            assert_eq!(f.get(i + 1), Some(&permission_tool_full_name()));
            assert_eq!(f[0], "--settings");
        }
    }
}
