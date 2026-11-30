-- Nostavio store, version 6. Account-gated portals (round 3, §2.2): what the host learned about
-- each company site (notes, replayed only once accepted, only on the same portal and tenant)
-- and where the user's sign-in and trust stand (sessions).

CREATE TABLE portal_notes (
    id              TEXT    PRIMARY KEY,
    portal          TEXT    NOT NULL,
    tenant          TEXT    NOT NULL DEFAULT '',    -- '' : the whole portal family
    kind            TEXT    NOT NULL,               -- PortalNoteKind (camelCase)
    state           TEXT    NOT NULL,               -- PortalNoteState (camelCase)
    source          TEXT    NOT NULL,               -- PortalNoteSource (camelCase)
    application_id  TEXT,
    seen            INTEGER NOT NULL DEFAULT 0,
    created_ms      INTEGER NOT NULL,
    decided_ms      INTEGER,
    json            TEXT    NOT NULL                -- PortalNote
);
CREATE INDEX portal_notes_scope ON portal_notes (portal, tenant, state);

CREATE TABLE portal_sessions (
    portal              TEXT    NOT NULL,
    tenant              TEXT    NOT NULL,
    state               TEXT    NOT NULL,           -- SessionState (camelCase)
    last_signed_in_ms   INTEGER,
    last_checked_ms     INTEGER,
    json                TEXT    NOT NULL,           -- PortalSession (with its TenantTrust)
    PRIMARY KEY (portal, tenant)
);
