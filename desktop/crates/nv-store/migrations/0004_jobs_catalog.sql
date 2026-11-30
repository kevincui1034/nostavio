-- Nostavio store, version 4. The jobs catalog (round 3, `nostavio-jobs-portals-build.md` §2.2).
--
-- `jobs` holds one lean row per posting: the columns search, filters, sort and facets read,
-- plus the derived facts and the match as JSON. Its `id` is the rowid of `jobs_fts`, the
-- contentless full-text index (role, company, location, team, skills, body). Facts are derived
-- only when `postings.content_hash` changes; scores are written by the ranking pass.
-- `postings.rank_position` and `rank_json` stay but are no longer written; `roles.list` is
-- served from `jobs`. Every version-3 row stays valid as is.

-- SHA-256 (hex) of the posting as derived from (`nv_core::facts::content_hash`). NULL: never
-- derived.
ALTER TABLE postings ADD COLUMN content_hash TEXT;

CREATE TABLE jobs (
    id              INTEGER PRIMARY KEY,            -- rowid of jobs_fts
    key             TEXT    NOT NULL UNIQUE,        -- PostingKey display form
    portal          TEXT    NOT NULL,
    board           TEXT    NOT NULL,
    company_id      TEXT    NOT NULL,               -- companies.id (no foreign key: a company row may come later)
    company         TEXT    NOT NULL,
    role            TEXT    NOT NULL,
    location        TEXT    NOT NULL DEFAULT '',
    country         TEXT,                           -- ISO 3166-1 alpha-2, NULL: not stated
    work_mode       TEXT,                           -- 'remote' | 'hybrid' | 'onsite'
    employment      TEXT,                           -- EmploymentType (camelCase)
    seniority       TEXT,                           -- Seniority (camelCase)
    years_min       INTEGER,
    comp_low        INTEGER,
    comp_high       INTEGER,
    comp_currency   TEXT,                           -- 'USD' | 'EUR' | 'GBP'
    department      TEXT    NOT NULL DEFAULT '',
    requisition_id  TEXT    NOT NULL DEFAULT '',
    posted_ms       INTEGER,
    first_seen_ms   INTEGER NOT NULL,
    last_seen_ms    INTEGER NOT NULL,
    closed_ms       INTEGER,                        -- NULL: open
    clearance       INTEGER NOT NULL DEFAULT 0,
    sponsorship     TEXT,                           -- 'refuses' | 'offers', NULL: not stated
    hard_rule       TEXT,                           -- HardRule (camelCase), NULL: eligible
    hard_note       TEXT    NOT NULL DEFAULT '',
    dup_of          TEXT,                           -- the PostingKey it duplicates
    fit             INTEGER NOT NULL DEFAULT 0,     -- 1..4 once scored, 0 before
    score           REAL    NOT NULL DEFAULT 0,
    rank_sig        TEXT    NOT NULL DEFAULT '',    -- `rank::rank_sig` the score was made under
    have_n          INTEGER NOT NULL DEFAULT 0,
    missing_must_n  INTEGER NOT NULL DEFAULT 0,
    facts_json      TEXT    NOT NULL DEFAULT '{}',  -- JobFacts
    match_json      TEXT    NOT NULL DEFAULT '{}'   -- nv_store::JobMatch (breakdown, reasons, overlap)
);
CREATE INDEX jobs_best ON jobs (fit DESC, score DESC, posted_ms DESC, key) WHERE closed_ms IS NULL;
CREATE INDEX jobs_posted ON jobs (posted_ms DESC, key);
CREATE INDEX jobs_company ON jobs (company_id, fit DESC, score DESC, key);
CREATE INDEX jobs_closed ON jobs (closed_ms) WHERE closed_ms IS NOT NULL;

-- Contentless: the text lives in `postings` and `jobs`; rows are deleted by rowid.
CREATE VIRTUAL TABLE jobs_fts USING fts5 (
    role, company, location, team, skills, body,
    content = '',
    contentless_delete = 1,
    tokenize = 'unicode61 remove_diacritics 2',
    prefix = '2 3'
);

-- The user's marks, kept across a posting closing and coming back (no foreign key on purpose).
CREATE TABLE job_marks (
    posting_key TEXT    PRIMARY KEY,
    viewed_ms   INTEGER,
    saved_ms    INTEGER,
    hidden_ms   INTEGER
);

CREATE TABLE companies (
    id              TEXT    PRIMARY KEY,            -- slug of the display name
    name            TEXT    NOT NULL,
    domain          TEXT,                           -- registrable domain, for the icon
    domain_source   TEXT,                           -- DomainSource (camelCase)
    icon_state      TEXT    NOT NULL DEFAULT 'none',-- IconState (camelCase)
    icon_file       TEXT,                           -- `icons/{sha256(domain)[..16]}.png`, inside the data folder
    icon_etag       TEXT,
    icon_fetched_ms INTEGER,
    icon_retry_ms   INTEGER,                        -- not before this
    icon_failures   INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE boards (
    portal          TEXT    NOT NULL,
    board           TEXT    NOT NULL,
    company_id      TEXT    NOT NULL,
    company         TEXT    NOT NULL,
    source          TEXT    NOT NULL,               -- BoardSource (camelCase)
    added_ms        INTEGER NOT NULL,
    last_sweep_ms   INTEGER,
    last_ok_ms      INTEGER,
    last_error      TEXT,
    last_error_ms   INTEGER,
    open_count      INTEGER NOT NULL DEFAULT 0,
    failures        INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (portal, board)
);
