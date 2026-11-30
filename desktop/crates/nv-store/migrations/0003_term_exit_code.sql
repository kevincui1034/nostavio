-- Nostavio store, version 3. A terminal session's exit code, recorded when its shell ends, so
-- a session listed as ended after a restart still reads `ENDED · EXIT n`. NULL: unknown (the
-- session is open, or the host stopped while it ran). Every version-2 row stays valid as is.

ALTER TABLE term_sessions ADD COLUMN exit_code INTEGER;
