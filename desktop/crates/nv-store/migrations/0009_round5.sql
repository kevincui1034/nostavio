-- Nostavio store, version 9. Round 5 (`nostavio-round5-build.md` §1, §2): the import's
-- history and rules, the Chat tab, and what Claude may do in it.
--
--   * `history`: past applications from an imported tracker (`PastApplication`), for the
--     applied-before check. `company_key` is `nv_core::merge::name_key(company)`.
--   * `rule_set`: the user's differences from the built-in import rules (`RuleSet`), one row.
--   * `agent_perms`: what Claude may do in a chat (`AgentPerms`), one row. Kept out of
--     `settings` on purpose: `settings.set` is open to paired devices, the permission preset
--     and lists are the host PC's alone.
--   * `fact_cards`: a found project's fact card (`FactCard`) by the note it became, for
--     `import.draft_bullets` (which sends fact cards only, never file contents).
--   * `chats` and `chat_items`: each chat (`Chat`) and its rendered items (`ChatItem`), so a
--     chat opens at once and works from a paired device. Removing a chat removes its items
--     (Claude Code's own transcript is never touched).
--
-- `Settings` gains `aiUse` inside its JSON (a serde default: no SQL needed).

CREATE TABLE history (
    id          TEXT    PRIMARY KEY,
    company_key TEXT    NOT NULL,
    added_ms    INTEGER NOT NULL,
    json        TEXT    NOT NULL            -- PastApplication
);
CREATE INDEX history_company ON history (company_key);

CREATE TABLE rule_set (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    json        TEXT    NOT NULL,           -- RuleSet
    updated_ms  INTEGER NOT NULL
);

CREATE TABLE agent_perms (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    json        TEXT    NOT NULL,           -- AgentPerms
    updated_ms  INTEGER NOT NULL
);

CREATE TABLE fact_cards (
    note_id     TEXT    PRIMARY KEY,
    updated_ms  INTEGER NOT NULL,
    json        TEXT    NOT NULL            -- FactCard
);

CREATE TABLE chats (
    id          TEXT    PRIMARY KEY,
    updated_ms  INTEGER NOT NULL,
    json        TEXT    NOT NULL            -- Chat
);
CREATE INDEX chats_updated ON chats (updated_ms);

CREATE TABLE chat_items (
    chat_id     TEXT    NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
    id          TEXT    NOT NULL,
    seq         INTEGER NOT NULL,
    json        TEXT    NOT NULL,           -- ChatItem
    PRIMARY KEY (chat_id, id)
);
CREATE INDEX chat_items_order ON chat_items (chat_id, seq);
