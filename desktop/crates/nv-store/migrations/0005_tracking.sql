-- Nostavio store, version 5. What happens after applying (round 3, §2.2): one tracking row per
-- application (outcome, notes, follow-up, source) and the posting as it was. Kept out of
-- `applications.json`, which every `app.updated` carries whole.

CREATE TABLE app_tracking (
    application_id  TEXT    PRIMARY KEY REFERENCES applications (id) ON DELETE CASCADE,
    outcome         TEXT,                           -- Outcome (camelCase), NULL: nothing yet
    outcome_ms      INTEGER,
    follow_up_day   TEXT,                           -- YYYY-MM-DD
    source          TEXT    NOT NULL,               -- AppSource (camelCase)
    updated_ms      INTEGER NOT NULL,
    json            TEXT    NOT NULL                -- Tracking
);
CREATE INDEX app_tracking_follow_up ON app_tracking (follow_up_day) WHERE follow_up_day IS NOT NULL;

-- Taken when the application is created, frozen when its submit intent is written.
CREATE TABLE app_snapshots (
    application_id  TEXT    PRIMARY KEY,
    taken_ms        INTEGER NOT NULL,
    frozen          INTEGER NOT NULL,
    posting_json    TEXT    NOT NULL,               -- Posting
    facts_json      TEXT    NOT NULL                -- JobFacts
);

-- Backfill: one row per existing application, from a pasted link (the only source before
-- round 3 that cannot be told apart); a submitted one is `waiting` since its proof.
INSERT INTO app_tracking (application_id, outcome, outcome_ms, follow_up_day, source, updated_ms, json)
SELECT
    a.id,
    CASE WHEN a.status = 'submitted' THEN 'waiting' END,
    CASE WHEN a.status = 'submitted' THEN a.updated_ms END,
    NULL,
    'link',
    a.updated_ms,
    json_object(
        'applicationId', a.id,
        'outcome', CASE WHEN a.status = 'submitted' THEN 'waiting' END,
        'outcomeAt', CASE WHEN a.status = 'submitted' THEN
            COALESCE(json_extract(a.json, '$.proof.submittedAt'),
                     strftime('%Y-%m-%dT%H:%M:%SZ', a.updated_ms / 1000, 'unixepoch')) END,
        'history', CASE WHEN a.status = 'submitted' THEN json_array(json_object(
            'outcome', 'waiting',
            'at', COALESCE(json_extract(a.json, '$.proof.submittedAt'),
                           strftime('%Y-%m-%dT%H:%M:%SZ', a.updated_ms / 1000, 'unixepoch'))))
            ELSE json_array() END,
        'notes', '',
        'followUp', NULL,
        'source', 'link',
        'noReplyDismissedAt', NULL,
        'noReplyAfter', NULL
    )
FROM applications a;
