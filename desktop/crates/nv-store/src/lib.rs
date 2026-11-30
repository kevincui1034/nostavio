//! nv-store: the host's private SQLite store (rusqlite, bundled SQLite).
//!
//! One file, `nostavio.db`, in the data folder. Embedded, versioned migrations
//! (`migrations/NNNN_*.sql`, tracked by `PRAGMA user_version`). Each table keeps the canonical
//! JSON of its nv-core type plus the indexed columns queries need (see the migration header).
//!
//! `Store` is not `Sync`: the host owns one behind a mutex (or one per blocking task).
//!
//! # Durability and concurrency
//!
//! * WAL journal, `foreign_keys = ON`, a 5 s busy timeout on every connection.
//! * Every multi-statement write starts with `BEGIN IMMEDIATE` (single statements are their own
//!   transaction), so a second connection (another process, a read-only tool from
//!   [`Store::open_read_only`]) waits on the busy timeout instead of failing half way through.
//!   Multi-query reads (pages with their totals, the workspace view) run in one read snapshot.
//! * `synchronous = NORMAL` is the connection default. In WAL mode that never corrupts the file:
//!   a power cut (not a process crash) can only lose the last few commits, and every such row is
//!   re-derivable state (an application's latest step, a setting, scrollback).
//! * Two kinds of write must survive a power cut and therefore commit with
//!   `synchronous = FULL` (the WAL is flushed to disk before the call returns):
//!   submit intents ([`Store::write_intent`], [`Store::resolve_intent`]), which are the
//!   duplicate-submission guard, and the event journal ([`Store::append_event`]), whose `seq`
//!   a client may already hold. [`Store::transaction`] also commits with `FULL`.
//! * Every multi-row write runs in one transaction.
//!
//! # Privacy
//!
//! Nothing here logs row contents. Errors carry ids and table names only: JSON decoding errors
//! are reduced to their category and position, because serde's own messages can quote values.

mod applications;
mod boards;
mod devices;
mod events;
mod jobs;
mod portal_notes;
mod postings;
mod round4;
mod round5;
mod settings;
mod terms;
mod tracking;
mod usage;
mod util;
mod workspace;

#[cfg(feature = "demo")]
mod demo;

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

pub use applications::{IntentRecord, IntentState};
pub use boards::{IconRecord, SweepOutcome};
#[cfg(feature = "demo")]
pub use demo::DEMO_KV_KEY;
pub use events::StoredEvent;
pub use jobs::{JOBS_SEEN_KEY, JobMatch, JobQuery, JobRow, JobWrite, fts_query};
pub use terms::TermSessionRow;
pub use workspace::RESUME_IMPORT_KEY;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("stored JSON does not match its type: {0}")]
    Json(#[from] serde_json::Error),
    #[error("cannot create the data folder: {0}")]
    Io(#[from] std::io::Error),
    #[error("{kind} `{id}` not found")]
    NotFound { kind: &'static str, id: String },
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("migration {version} failed: {message}")]
    Migration { version: u32, message: String },
    #[error("the database is newer (schema {found}) than this build (schema {supported})")]
    TooNew { found: u32, supported: u32 },
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Embedded migrations, in order. Never edit a shipped one; add the next number.
const MIGRATIONS: &[(u32, &str)] = &[
    (1, include_str!("../migrations/0001_init.sql")),
    (2, include_str!("../migrations/0002_queue_journal.sql")),
    (3, include_str!("../migrations/0003_term_exit_code.sql")),
    (4, include_str!("../migrations/0004_jobs_catalog.sql")),
    (5, include_str!("../migrations/0005_tracking.sql")),
    (6, include_str!("../migrations/0006_portals.sql")),
    (7, include_str!("../migrations/0007_jobs_baseline.sql")),
    (8, include_str!("../migrations/0008_bank_history.sql")),
    (9, include_str!("../migrations/0009_round5.sql")),
    (10, include_str!("../migrations/0010_chat_agent.sql")),
];

/// Data steps that run right after a migration's SQL, in the same transaction, for changes
/// SQL cannot express on the stored JSON. Never edit a shipped one.
const DATA_STEPS: &[(u32, DataStep)] = &[(8, round4::migrate_8)];

/// A migration's data step (see [`DATA_STEPS`]).
type DataStep = fn(&Store) -> Result<()>;

/// The schema version this build migrates to.
pub const SCHEMA_VERSION: u32 = 10;

/// The database file name inside the data folder.
pub const DB_FILE: &str = "nostavio.db";

/// How a write transaction commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Durability {
    /// `synchronous = NORMAL`: consistent after any crash; a power cut may drop the last commits.
    Normal,
    /// `synchronous = FULL`: on disk before the call returns.
    Full,
}

pub struct Store {
    conn: Connection,
    path: Option<PathBuf>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").field("path", &self.path).finish()
    }
}

impl Store {
    /// Open (creating it and its folder if needed) and migrate.
    ///
    /// A database whose schema is newer than this build returns [`StoreError::TooNew`] before
    /// anything is written to it (the journal mode is not even switched).
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // Read-only check first: a too-new file must come back untouched.
        check_not_too_new(&conn)?;
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            tracing::warn!(mode = %mode, "store: WAL journal not available");
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // Keep a long-lived WAL from growing without bound after a burst of writes.
        conn.pragma_update(None, "journal_size_limit", 64 * 1024 * 1024)?;
        Store::init(conn, Some(path.to_path_buf()))
    }

    /// Open an existing database for reading only (a diagnostics tool beside a running host).
    /// Never migrates: a schema older or newer than this build is refused. Writes through this
    /// store fail with a SQLite read-only error.
    pub fn open_read_only(path: &Path) -> Result<Store> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "query_only", "ON")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let found = check_not_too_new(&conn)?;
        if found < SCHEMA_VERSION {
            return Err(StoreError::Migration {
                version: found,
                message: format!(
                    "a read-only store cannot migrate to schema {SCHEMA_VERSION}; open it with the host first"
                ),
            });
        }
        Ok(Store {
            conn,
            path: Some(path.to_path_buf()),
        })
    }

    /// A private in-memory database (tests, demo).
    pub fn open_in_memory() -> Result<Store> {
        Store::init(Connection::open_in_memory()?, None)
    }

    fn init(conn: Connection, path: Option<PathBuf>) -> Result<Store> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let mut store = Store { conn, path };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<()> {
        check_not_too_new(&self.conn)?;
        for (version, sql) in MIGRATIONS {
            // Each step re-reads the version inside its own write lock, so two processes opening
            // the same file at once cannot both apply a migration.
            self.atomic(Durability::Full, |s| {
                let current = s.schema_version()?;
                if *version <= current {
                    return Ok(());
                }
                s.conn
                    .execute_batch(sql)
                    .map_err(|e| StoreError::Migration {
                        version: *version,
                        message: e.to_string(),
                    })?;
                for (_, step) in DATA_STEPS.iter().filter(|(v, _)| v == version) {
                    step(s).map_err(|e| StoreError::Migration {
                        version: *version,
                        message: e.to_string(),
                    })?;
                }
                s.conn.pragma_update(None, "user_version", version)?;
                tracing::info!(version, "store migrated");
                Ok(())
            })?;
        }
        Ok(())
    }

    /// `PRAGMA user_version`.
    pub fn schema_version(&self) -> Result<u32> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?)
    }

    /// The database file, or `None` in memory.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Run `f` in one transaction (committed when `f` returns `Ok`, with `synchronous = FULL`).
    /// Nested calls (from inside `f`) become savepoints.
    pub fn transaction<T>(&mut self, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        self.atomic(Durability::Full, f)
    }

    /// `PRAGMA integrity_check` returned `ok`.
    pub fn integrity_ok(&self) -> Result<bool> {
        let r: String = self
            .conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        Ok(r == "ok")
    }

    /// The internal transaction: `BEGIN IMMEDIATE` at the top level, a savepoint when nested.
    pub(crate) fn atomic<T>(
        &self,
        durability: Durability,
        f: impl FnOnce(&Store) -> Result<T>,
    ) -> Result<T> {
        if !self.conn.is_autocommit() {
            // Nested: the outer transaction decides how it commits.
            self.conn.execute_batch("SAVEPOINT nv_nested")?;
            return match f(self) {
                Ok(v) => {
                    self.conn.execute_batch("RELEASE nv_nested")?;
                    Ok(v)
                }
                Err(e) => {
                    let _ = self
                        .conn
                        .execute_batch("ROLLBACK TO nv_nested; RELEASE nv_nested");
                    Err(e)
                }
            };
        }
        // `synchronous` cannot change inside a transaction, so it is set around it.
        let full = durability == Durability::Full && self.path.is_some();
        if full {
            self.conn.pragma_update(None, "synchronous", "FULL")?;
        }
        let result = self.run_top_level(f);
        if full {
            let restored = self.conn.pragma_update(None, "synchronous", "NORMAL");
            if result.is_ok() {
                restored?;
            }
        }
        result
    }

    /// Several reads from one snapshot (another connection's commits in between are not seen).
    pub(crate) fn read_snapshot<T>(&self, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        if !self.conn.is_autocommit() {
            return f(self);
        }
        self.conn.execute_batch("BEGIN DEFERRED")?;
        let result = f(self);
        let end = self
            .conn
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        let v = result?;
        end?;
        Ok(v)
    }

    fn run_top_level<T>(&self, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let result = f(self).and_then(|v| {
            self.conn.execute_batch("COMMIT")?;
            Ok(v)
        });
        if result.is_err() && !self.conn.is_autocommit() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        result
    }
}

/// `user_version`, or `TooNew` when this build cannot read it. Reads only.
fn check_not_too_new(conn: &Connection) -> Result<u32> {
    let found = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?;
    if found > SCHEMA_VERSION {
        return Err(StoreError::TooNew {
            found,
            supported: SCHEMA_VERSION,
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::{Application, Portal, PostingKey, Timestamp};

    fn table_count(store: &Store) -> u32 {
        store
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn opens_in_a_temp_dir_and_migrates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join(DB_FILE);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(store.path(), Some(path.as_path()));
        drop(store);
        // Reopening an up-to-date database is a no-op.
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(table_count(&store), 44);
        let pragma = |name: &str| -> String {
            store
                .conn
                .query_row(&format!("PRAGMA {name}"), [], |r| {
                    r.get::<_, rusqlite::types::Value>(0)
                })
                .map(|v| format!("{v:?}"))
                .unwrap()
        };
        assert!(pragma("journal_mode").to_lowercase().contains("wal"));
        assert_eq!(pragma("foreign_keys"), "Integer(1)");
        // NORMAL = 1 between durable writes.
        assert_eq!(pragma("synchronous"), "Integer(1)");
        assert!(store.integrity_ok().unwrap());
    }

    #[test]
    fn refuses_a_newer_schema_without_touching_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DB_FILE);
        drop(Store::open(&path).unwrap());
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "journal_mode", "DELETE").unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
        drop(conn);
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(
            Store::open(&path),
            Err(StoreError::TooNew {
                found: 99,
                supported: SCHEMA_VERSION
            })
        ));
        assert!(matches!(
            Store::open_read_only(&path),
            Err(StoreError::TooNew { found: 99, .. })
        ));
        let after = std::fs::read(&path).unwrap();
        assert!(before == after, "a too-new database is not modified");
        // Still in rollback-journal mode: the WAL switch never ran.
        let conn = Connection::open(&path).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "delete");
    }

    #[test]
    fn a_version_1_database_upgrades_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DB_FILE);
        // Build a database exactly as the foundation build left it: 0001 only.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.execute_batch(MIGRATIONS[0].1).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        let app = Application {
            id: "app-1".into(),
            posting: PostingKey::new(Portal::Greenhouse, "acme", "1"),
            created: Timestamp::from_unix(1_000),
            updated: Timestamp::from_unix(2_000),
            ..Application::default()
        };
        conn.execute(
            "INSERT INTO applications (id, posting_key, status, queue_position, created_ms, updated_ms, json)
             VALUES ('app-1', ?1, 'queued', 0, 1000000, 2000000, ?2)",
            (app.posting.to_string(), serde_json::to_string(&app).unwrap()),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO submit_intents (application_id, created_ms, fingerprint, json)
             VALUES ('app-1', 5, 'f', ?1)",
            [serde_json::to_string(&nv_core::SubmitIntent {
                application_id: "app-1".into(),
                fingerprint: "f".into(),
                ..Default::default()
            })
            .unwrap()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO events (at_ms, kind, json) VALUES (1, 'app.updated', '{}')",
            [],
        )
        .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(table_count(&store), 44);
        assert_eq!(store.application("app-1").unwrap(), Some(app.clone()));
        assert_eq!(
            store.next_queued().unwrap().map(|a| a.id),
            Some("app-1".into())
        );
        assert_eq!(store.open_intents().unwrap().len(), 1);
        assert_eq!(store.head_seq().unwrap(), 1);
        let has_index: u32 = store
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'applications_queue'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(has_index, 1);
        assert!(store.integrity_ok().unwrap());
        // 0003: terminal sessions keep their exit code.
        let has_exit_code: u32 = store
            .conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('term_sessions') WHERE name = 'exit_code'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(has_exit_code, 1);
        drop(store);
        // And reopening at the current version is a no-op.
        assert_eq!(
            Store::open(&path).unwrap().schema_version().unwrap(),
            SCHEMA_VERSION
        );
    }

    /// Round 3: a version-3 database (the shape every round-2 install has) upgrades in place,
    /// its rows carried across and the tracking backfill applied.
    #[test]
    fn a_version_3_database_upgrades_in_place_with_the_tracking_backfill() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DB_FILE);
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        for (_, sql) in &MIGRATIONS[..3] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 3).unwrap();
        let ws = nv_core::demo::workspace();
        let sent = ws.application("app-saltmarsh").unwrap().clone();
        let queued = ws.application("app-halden").unwrap().clone();
        for a in [&sent, &queued] {
            conn.execute(
                "INSERT INTO applications (id, posting_key, status, queue_position, created_ms, updated_ms, json)
                 VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6)",
                rusqlite::params![
                    a.id,
                    a.posting.to_string(),
                    crate::util::enum_str(&a.status),
                    a.created.unix_millis(),
                    a.updated.unix_millis(),
                    serde_json::to_string(a).unwrap(),
                ],
            )
            .unwrap();
        }
        let p = &ws.postings[0];
        conn.execute(
            "INSERT INTO postings (key, portal, board, fetched_ms, json) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                p.key.to_string(),
                crate::util::enum_str(&p.key.portal),
                p.key.board,
                p.fetched_at.unix_millis(),
                serde_json::to_string(p).unwrap(),
            ],
        )
        .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(table_count(&store), 44);
        assert_eq!(store.application(&sent.id).unwrap(), Some(sent.clone()));
        assert_eq!(store.posting(&p.key).unwrap().as_ref(), Some(p));
        // The backfill: one row per application; the submitted one waits since its proof.
        let t = store.tracking(&sent.id).unwrap().unwrap();
        assert_eq!(t.outcome, Some(nv_core::Outcome::Waiting));
        let proof_at = sent.proof.as_ref().unwrap().submitted_at;
        assert_eq!(t.outcome_at, Some(proof_at));
        assert_eq!(t.history.len(), 1);
        assert_eq!(t.source, nv_core::AppSource::Link);
        let q = store.tracking(&queued.id).unwrap().unwrap();
        assert_eq!(q.outcome, None);
        assert!(q.history.is_empty());
        assert_eq!(store.tracking_all().unwrap().len(), 2);
        assert!(store.integrity_ok().unwrap());
        drop(store);
        assert_eq!(
            Store::open(&path).unwrap().schema_version().unwrap(),
            SCHEMA_VERSION
        );
    }

    /// Round 5: a version-8 database (every round-4 install) upgrades in place: its rows are
    /// carried across, the new tables start empty, and settings saved before round 5 read every
    /// AI use as `Follow`.
    #[test]
    fn a_version_8_database_upgrades_in_place_to_round_5() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DB_FILE);
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        for (_, sql) in &MIGRATIONS[..8] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 8).unwrap();
        let app = Application {
            id: "app-alder".into(),
            posting: PostingKey::new(Portal::Lever, "alderworks", "7"),
            company: "Alder Works".into(),
            role: "Platform Engineer".into(),
            created: Timestamp::from_unix(1_000),
            updated: Timestamp::from_unix(2_000),
            ..Application::default()
        };
        conn.execute(
            "INSERT INTO applications (id, posting_key, status, queue_position, created_ms, updated_ms, json)
             VALUES (?1, ?2, 'queued', 1, 1000000, 2000000, ?3)",
            (&app.id, app.posting.to_string(), serde_json::to_string(&app).unwrap()),
        )
        .unwrap();
        // Settings as round 4 wrote them: no `aiUse`.
        conn.execute(
            "INSERT INTO settings (id, json, updated_ms) VALUES (1, ?1, 5)",
            [r#"{"template":"jake","answers":"automatic","smallModel":"haiku"}"#],
        )
        .unwrap();
        let imp = nv_core::ResumeImport {
            file_name: "sample_resume.pdf".into(),
            imported_at: Timestamp::from_unix(3_000),
            notes_added: 2,
            bullets_added: 7,
        };
        conn.execute(
            "INSERT INTO resume_imports (imported_ms, json) VALUES (3000000, ?1)",
            [serde_json::to_string(&imp).unwrap()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO kv (key, value) VALUES ('catalog.facts_version', 'facts-3')",
            [],
        )
        .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.schema_version().unwrap(),
            10,
            "through round 5 and its addendum"
        );
        assert_eq!(table_count(&store), 44);
        assert_eq!(store.application(&app.id).unwrap(), Some(app));
        assert_eq!(store.resume_imports().unwrap(), vec![imp]);
        assert_eq!(
            store.kv_get("catalog.facts_version").unwrap().as_deref(),
            Some("facts-3")
        );
        let settings = store.get_settings().unwrap();
        assert_eq!(settings.answers, nv_core::AnswerMode::Automatic);
        assert_eq!(settings.ai_use, nv_core::AiUse::default());
        assert_eq!(
            settings.ai_gate(nv_core::AiUseKind::DraftBullets),
            nv_core::AiGate::Run,
            "Follow under Automatic"
        );
        assert_eq!(store.rule_set().unwrap(), nv_core::RuleSet::default());
        assert_eq!(store.agent_perms().unwrap(), nv_core::AgentPerms::default());
        assert!(store.history().unwrap().is_empty());
        assert!(store.chats().unwrap().is_empty());
        // The new tables take rows at once.
        store
            .upsert_history(&nv_core::PastApplication {
                id: "h-1".into(),
                company: "Alder Works".into(),
                role: "Platform Engineer".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(store.history_at("alder works").unwrap().len(), 1);
        assert!(store.integrity_ok().unwrap());
        drop(store);
        assert_eq!(Store::open(&path).unwrap().schema_version().unwrap(), 10);
    }

    /// The bundled SQLite has FTS5, and the catalog's contentless index takes an insert, a
    /// prefix query and a delete by rowid.
    #[test]
    fn fts5_is_compiled_in_and_the_jobs_index_works() {
        let s = Store::open_in_memory().unwrap();
        let fts: i64 = s
            .conn
            .query_row("SELECT sqlite_compileoption_used('ENABLE_FTS5')", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(fts, 1);
        s.conn
            .execute(
                "INSERT INTO jobs_fts (rowid, role, company, location, team, skills, body)
                 VALUES (7, 'Senior Platform Engineer', 'Fernway', 'Remote', 'Platform', 'Kubernetes Terraform', 'Run the platform.')",
                [],
            )
            .unwrap();
        let hit = |q: &str| -> Vec<i64> {
            let mut stmt = s
                .conn
                .prepare("SELECT rowid FROM jobs_fts WHERE jobs_fts MATCH ?1")
                .unwrap();
            stmt.query_map([q], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        assert_eq!(hit("\"plat\"*"), vec![7]);
        assert_eq!(hit("\"kube\"*"), vec![7]);
        assert_eq!(hit(&crate::fts_query("senior platf").unwrap()), vec![7]);
        assert!(hit("\"nothing\"").is_empty());
        s.conn
            .execute("DELETE FROM jobs_fts WHERE rowid = 7", [])
            .unwrap();
        assert!(hit("\"plat\"*").is_empty());
    }

    #[test]
    fn read_only_store_reads_and_refuses_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DB_FILE);
        let host = Store::open(&path).unwrap();
        host.kv_set("a", "1").unwrap();
        let tool = Store::open_read_only(&path).unwrap();
        assert_eq!(tool.kv_get("a").unwrap().as_deref(), Some("1"));
        assert!(tool.kv_set("a", "2").is_err());
        // The host keeps writing while the tool holds its connection.
        host.kv_set("a", "3").unwrap();
        assert_eq!(tool.kv_get("a").unwrap().as_deref(), Some("3"));
        assert!(tool.integrity_ok().unwrap());
    }

    #[test]
    fn nested_transactions_roll_back_only_their_part() {
        let mut s = Store::open_in_memory().unwrap();
        s.transaction(|s| {
            s.kv_set("outer", "1")?;
            let inner: Result<()> = s.atomic(Durability::Normal, |s| {
                s.kv_set("inner", "1")?;
                Err(StoreError::Conflict("test".into()))
            });
            assert!(inner.is_err());
            Ok(())
        })
        .unwrap();
        assert_eq!(s.kv_get("outer").unwrap().as_deref(), Some("1"));
        assert_eq!(s.kv_get("inner").unwrap(), None);
        // A failing top-level transaction leaves nothing behind.
        let r: Result<()> = s.transaction(|s| {
            s.kv_set("gone", "1")?;
            Err(StoreError::Conflict("test".into()))
        });
        assert!(r.is_err());
        assert_eq!(s.kv_get("gone").unwrap(), None);
        assert!(s.conn.is_autocommit());
    }
}
