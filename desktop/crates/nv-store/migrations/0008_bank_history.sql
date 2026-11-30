-- Nostavio store, version 8. Round 4 (`nostavio-port-fixes.md` §2.2): the bank keeps its
-- history.
--
--   * `resume_imports`: every résumé import, replacing the single kv `resume_import` (the data
--     step moves that row here as the first one, then deletes the kv key).
--   * Note bullets (inside `notes.json`) gain `confirmed` and `origin`; permit answers (inside
--     `profile.json`) become `answer: yes | no | notApplicable`. Both are rewritten by the
--     data step that runs after this file in the same transaction (`src/round4.rs`).
--   * `repo_sources.note_id` already names the project a repository feeds; it is indexed now
--     that a project made by the résumé can have a repository source as well.

CREATE TABLE resume_imports (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    imported_ms INTEGER NOT NULL,
    json        TEXT    NOT NULL            -- ResumeImport
);
CREATE INDEX resume_imports_at ON resume_imports (imported_ms);

CREATE INDEX repo_sources_note ON repo_sources (note_id);
