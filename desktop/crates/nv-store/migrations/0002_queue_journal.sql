-- Nostavio store, version 2. Indexes for the queue, the needs log and journal pruning, and a
-- history of settled submit intents. Adds no columns: every version-1 row stays valid as is.

-- `next_queued` and `set_queue_position` walk the queue in order.
CREATE INDEX applications_queue ON applications (queue_position, id)
    WHERE queue_position IS NOT NULL;

-- `in_flight` and the status filters order by update time with a stable id tiebreak.
CREATE INDEX applications_status_order ON applications (status, updated_ms DESC, id);

-- The full needs log per application (the partial `needs_open` covers open needs only), and
-- the index the ON DELETE CASCADE from applications needs.
CREATE INDEX needs_application ON needs (application_id, created_ms, id);

-- `prune_events` deletes by age.
CREATE INDEX events_at ON events (at_ms);

-- `postings()` lists newest fetch first.
CREATE INDEX postings_fetched ON postings (fetched_ms DESC, key);

-- Open intents are the rows with no resolution.
CREATE INDEX submit_intents_open ON submit_intents (created_ms) WHERE resolved_ms IS NULL;

-- A submit intent that was settled as "not submitted" is moved here when the application
-- writes a new intent (a retry). Rows are never updated or deleted by the store.
CREATE TABLE submit_intent_history (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    application_id  TEXT    NOT NULL REFERENCES applications (id) ON DELETE CASCADE,
    created_ms      INTEGER NOT NULL,
    fingerprint     TEXT    NOT NULL,
    grant_id        TEXT,
    json            TEXT    NOT NULL,       -- SubmitIntent
    resolved_ms     INTEGER NOT NULL
);
CREATE INDEX submit_intent_history_app ON submit_intent_history (application_id, id);
