-- Nostavio store, version 1.
--
-- Conventions:
--   * `json` columns hold the canonical serde form of the nv-core type (camelCase). Other columns
--     are indexes and query keys derived from it; the repository writes both in one statement.
--   * Time columns ending in `_ms` are Unix milliseconds (UTC), for ordering. RFC 3339 strings
--     live inside the JSON.
--   * Enum columns hold the serde (camelCase) string, e.g. status = 'needsYou'.

-- Single-row documents ------------------------------------------------------

CREATE TABLE settings (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    json        TEXT    NOT NULL,
    updated_ms  INTEGER NOT NULL
);

CREATE TABLE identity (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    json        TEXT    NOT NULL,
    updated_ms  INTEGER NOT NULL
);

-- ApplicationProfile plus the Voice rules.
CREATE TABLE profile (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    json        TEXT    NOT NULL,
    voice_json  TEXT    NOT NULL DEFAULT '{}',
    updated_ms  INTEGER NOT NULL
);

-- The bank ------------------------------------------------------------------

CREATE TABLE notes (
    id          TEXT    PRIMARY KEY,
    kind        TEXT    NOT NULL,           -- 'job' | 'project'
    position    INTEGER NOT NULL,
    json        TEXT    NOT NULL,           -- ProjectNote
    updated_ms  INTEGER NOT NULL
);

CREATE TABLE skills (
    id          TEXT    PRIMARY KEY,
    name        TEXT    NOT NULL,
    category    TEXT    NOT NULL,
    confirmed   INTEGER NOT NULL,
    json        TEXT    NOT NULL            -- Skill
);

-- Theme rows also carry that theme's slice of Bank.skills (category -> items).
CREATE TABLE themes (
    id          TEXT    PRIMARY KEY,
    position    INTEGER NOT NULL,
    json        TEXT    NOT NULL,           -- Theme
    skills_json TEXT    NOT NULL DEFAULT '{}'
);

CREATE TABLE bank_bullets (
    id          TEXT    PRIMARY KEY,
    note_id     TEXT    NOT NULL,
    position    INTEGER NOT NULL,
    json        TEXT    NOT NULL            -- BankBullet
);
CREATE INDEX bank_bullets_note ON bank_bullets (note_id);

CREATE TABLE cover_points (
    id          TEXT    PRIMARY KEY,
    position    INTEGER NOT NULL,
    json        TEXT    NOT NULL            -- CoverPoint
);

-- The answer library.
CREATE TABLE answers (
    id              TEXT    PRIMARY KEY,
    question_norm   TEXT    NOT NULL,
    json            TEXT    NOT NULL        -- LibraryAnswer
);
CREATE INDEX answers_norm ON answers (question_norm);

CREATE TABLE versions (
    id              TEXT    PRIMARY KEY,
    created_ms      INTEGER NOT NULL,
    approved_ms     INTEGER,
    stale           INTEGER NOT NULL,
    template        TEXT    NOT NULL,
    json            TEXT    NOT NULL        -- ResumeVersion
);

CREATE TABLE repo_sources (
    id          TEXT    PRIMARY KEY,
    note_id     TEXT    NOT NULL,
    json        TEXT    NOT NULL            -- RepoSource
);

-- Postings and applications -------------------------------------------------

CREATE TABLE postings (
    key             TEXT    PRIMARY KEY,    -- PostingKey display form
    portal          TEXT    NOT NULL,
    board           TEXT    NOT NULL,
    fetched_ms      INTEGER NOT NULL,
    json            TEXT    NOT NULL,       -- Posting
    rank_position   INTEGER,                -- NULL: not in the current ranking
    rank_json       TEXT                    -- RankedPosting minus nothing (whole value)
);
CREATE INDEX postings_rank ON postings (rank_position) WHERE rank_position IS NOT NULL;

-- The parsed posting each application tailors from.
CREATE TABLE targets (
    posting_key TEXT    PRIMARY KEY,
    json        TEXT    NOT NULL            -- Target
);

CREATE TABLE applications (
    id              TEXT    PRIMARY KEY,
    posting_key     TEXT    NOT NULL UNIQUE,  -- one application per posting
    status          TEXT    NOT NULL,
    queue_position  INTEGER,                  -- order among queued; NULL when not queued
    created_ms      INTEGER NOT NULL,
    updated_ms      INTEGER NOT NULL,
    json            TEXT    NOT NULL          -- Application
);
CREATE INDEX applications_status ON applications (status, updated_ms);
CREATE INDEX applications_updated ON applications (updated_ms);

-- Every need ever raised; `cleared_ms` NULL means open. Open needs are mirrored in
-- Application.needs.
CREATE TABLE needs (
    id              TEXT    PRIMARY KEY,
    application_id  TEXT    NOT NULL REFERENCES applications (id) ON DELETE CASCADE,
    kind            TEXT    NOT NULL,
    created_ms      INTEGER NOT NULL,
    cleared_ms      INTEGER,
    answer          TEXT,
    json            TEXT    NOT NULL        -- Need
);
CREATE INDEX needs_open ON needs (application_id) WHERE cleared_ms IS NULL;

CREATE TABLE grants (
    id          TEXT    PRIMARY KEY,
    created_ms  INTEGER NOT NULL,
    expires_ms  INTEGER,
    revoked     INTEGER NOT NULL,
    json        TEXT    NOT NULL            -- Grant
);

-- Written before a submit is allowed. A row with no proof after a restart means Uncertain.
CREATE TABLE submit_intents (
    application_id  TEXT    PRIMARY KEY REFERENCES applications (id) ON DELETE CASCADE,
    created_ms      INTEGER NOT NULL,
    fingerprint     TEXT    NOT NULL,
    grant_id        TEXT,
    json            TEXT    NOT NULL,       -- SubmitIntent
    proof_json      TEXT,                   -- Proof, once confirmed
    resolved_ms     INTEGER
);

-- The event journal (wire `seq`) -------------------------------------------

CREATE TABLE events (
    seq     INTEGER PRIMARY KEY AUTOINCREMENT,
    at_ms   INTEGER NOT NULL,
    kind    TEXT    NOT NULL,               -- wire event name, e.g. 'app.updated'
    json    TEXT    NOT NULL                -- the nv-proto Event, serialized
);

-- Usage ledger: one row per Claude Code result.
CREATE TABLE usage (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    application_id  TEXT,
    step            TEXT    NOT NULL,
    at_ms           INTEGER NOT NULL,
    input           INTEGER NOT NULL,
    output          INTEGER NOT NULL,
    cache_read      INTEGER NOT NULL,
    cache_write     INTEGER NOT NULL,
    turns           INTEGER NOT NULL,
    cost_usd        REAL
);
CREATE INDEX usage_at ON usage (at_ms);
CREATE INDEX usage_app ON usage (application_id);

-- Pairing ---------------------------------------------------------------------

CREATE TABLE devices (
    id          TEXT    PRIMARY KEY,
    public_key  TEXT    NOT NULL UNIQUE,
    revoked     INTEGER NOT NULL,
    json        TEXT    NOT NULL            -- Device
);

-- Terminals -------------------------------------------------------------------

CREATE TABLE term_sessions (
    id          TEXT    PRIMARY KEY,
    title       TEXT    NOT NULL,
    cols        INTEGER NOT NULL,
    rows        INTEGER NOT NULL,
    created_ms  INTEGER NOT NULL,
    closed_ms   INTEGER
);

CREATE TABLE term_scrollback (
    session_id  TEXT    NOT NULL REFERENCES term_sessions (id) ON DELETE CASCADE,
    chunk       INTEGER NOT NULL,
    at_ms       INTEGER NOT NULL,
    data        BLOB    NOT NULL,
    PRIMARY KEY (session_id, chunk)
);

-- Everything else (feed cursors, the last ranking time, the host's own key...).
CREATE TABLE kv (
    key     TEXT PRIMARY KEY,
    value   TEXT NOT NULL
);
