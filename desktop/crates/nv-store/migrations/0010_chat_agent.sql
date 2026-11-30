-- Nostavio store, version 10. Round 5 addendum (`nostavio-chat-permissions.md` §9): a chat runs
-- on any supported agent CLI (`AgentKind`: claude, codex, opencode, gemini).
--
--   * `chats.agent`: the chat's agent, mirrored from its JSON (`Chat::agent`, the source of
--     truth) for listing by agent. Every chat stored before this version ran on Claude Code, so
--     existing rows read `claude`; their JSON has no `agent` and reads `claude` by its serde
--     default.

ALTER TABLE chats ADD COLUMN agent TEXT NOT NULL DEFAULT 'claude';
