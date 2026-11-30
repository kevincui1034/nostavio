-- Nostavio store, version 7. The catalog's baseline (round 3 correction): a posting found by
-- the first successful sweep of its board (or indexed from postings stored before the catalog,
-- the backfill) is the baseline and is not `new`; a posting first seen by a later sweep is new
-- until seen. Every version-6 row stays as it was (0: judged by `jobs.seen` as before).

ALTER TABLE jobs ADD COLUMN baseline INTEGER NOT NULL DEFAULT 0;
