//! Tracking rows and posting snapshots (round 3, §2.2): one tracking row per application
//! (`app_tracking`), and the posting as it was (`app_snapshots`), frozen when the submit intent
//! is written.
//!
//! Owner: B (tracking). Implemented now because the host's hooks and the demo seed need them
//! (every function here). Owner B owns their evolution (the no-reply computation on read is
//! `nv_core::tracking::no_reply_after`, done in the host service, not here).

use nv_core::{
    AppSource, JobFacts, Outcome, OutcomeEntry, Posting, PostingSnapshot, Timestamp, Tracking,
};
use rusqlite::OptionalExtension;

use crate::util::{enum_str, from_json, ms, not_found, to_json};
use crate::{Durability, Result, Store, StoreError};

impl Store {
    /// One application's tracking row.
    pub fn tracking(&self, application_id: &str) -> Result<Option<Tracking>> {
        self.doc(
            "SELECT json FROM app_tracking WHERE application_id = ?1",
            [application_id],
        )
    }

    /// Every tracking row, most recently updated first.
    pub fn tracking_all(&self) -> Result<Vec<Tracking>> {
        self.docs(
            "SELECT json FROM app_tracking ORDER BY updated_ms DESC, application_id",
            [],
        )
    }

    /// Insert or replace a tracking row. `NotFound` when the application does not exist.
    pub fn upsert_tracking(&self, t: &Tracking, at: Timestamp) -> Result<()> {
        let mut stored = t.clone();
        // Computed on read, never stored as truth.
        stored.no_reply_after = None;
        let r = self.exec(
            "INSERT INTO app_tracking (application_id, outcome, outcome_ms, follow_up_day, source,
                updated_ms, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (application_id) DO UPDATE SET outcome = excluded.outcome,
                outcome_ms = excluded.outcome_ms, follow_up_day = excluded.follow_up_day,
                source = excluded.source, updated_ms = excluded.updated_ms, json = excluded.json",
            rusqlite::params![
                t.application_id,
                t.outcome.map(|o| enum_str(&o)),
                t.outcome_at.map(ms),
                t.follow_up,
                enum_str(&t.source),
                ms(at),
                to_json(&stored)?,
            ],
        );
        match r {
            Ok(_) => Ok(()),
            Err(e) if crate::util::is_foreign_key(&e) => {
                Err(not_found("application", &t.application_id))
            }
            Err(e) => Err(e),
        }
    }

    /// The tracking row for a new application: created with `source` if missing, else left as
    /// it is. Returns the row.
    pub fn ensure_tracking(
        &self,
        application_id: &str,
        source: AppSource,
        at: Timestamp,
    ) -> Result<Tracking> {
        self.atomic(Durability::Normal, |s| {
            if let Some(t) = s.tracking(application_id)? {
                return Ok(t);
            }
            let t = Tracking {
                application_id: application_id.to_string(),
                source,
                ..Tracking::default()
            };
            s.upsert_tracking(&t, at)?;
            Ok(t)
        })
    }

    /// The proof was recorded: the outcome becomes `Waiting` (at the proof's time) when it is
    /// unset; any outcome already set stays. A missing row is created (source `Link`). Returns
    /// the row when it changed.
    pub fn tracking_on_proof(
        &self,
        application_id: &str,
        submitted_at: Timestamp,
        at: Timestamp,
    ) -> Result<Option<Tracking>> {
        self.atomic(Durability::Normal, |s| {
            let mut t = match s.tracking(application_id)? {
                Some(t) => t,
                None => Tracking {
                    application_id: application_id.to_string(),
                    ..Tracking::default()
                },
            };
            if t.outcome.is_some() {
                return Ok(None);
            }
            t.outcome = Some(Outcome::Waiting);
            t.outcome_at = Some(submitted_at);
            t.history.push(OutcomeEntry {
                outcome: Outcome::Waiting,
                at: submitted_at,
            });
            s.upsert_tracking(&t, at)?;
            Ok(Some(t))
        })
    }

    /// The application's posting snapshot.
    pub fn snapshot(&self, application_id: &str) -> Result<Option<PostingSnapshot>> {
        let row = self
            .conn
            .prepare_cached(
                "SELECT taken_ms, frozen, posting_json, facts_json FROM app_snapshots
                 WHERE application_id = ?1",
            )?
            .query_row([application_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .optional()?;
        row.map(|(taken, frozen, posting, facts)| {
            Ok(PostingSnapshot {
                application_id: application_id.to_string(),
                taken_at: Timestamp::from_unix_millis(taken),
                frozen,
                posting: from_json(&posting)?,
                facts: from_json(&facts)?,
            })
        })
        .transpose()
    }

    /// Insert or replace a snapshot. A frozen snapshot is never replaced (`Conflict`).
    pub fn upsert_snapshot(&self, snap: &PostingSnapshot) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            if s.snapshot(&snap.application_id)?.is_some_and(|x| x.frozen) {
                return Err(StoreError::Conflict(format!(
                    "the snapshot of `{}` is frozen",
                    snap.application_id
                )));
            }
            s.exec(
                "INSERT INTO app_snapshots (application_id, taken_ms, frozen, posting_json, facts_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (application_id) DO UPDATE SET taken_ms = excluded.taken_ms,
                    frozen = excluded.frozen, posting_json = excluded.posting_json,
                    facts_json = excluded.facts_json",
                rusqlite::params![
                    snap.application_id,
                    ms(snap.taken_at),
                    snap.frozen,
                    to_json(&snap.posting)?,
                    to_json(&snap.facts)?,
                ],
            )?;
            Ok(())
        })
    }

    /// The submit intent was written: freeze the snapshot. An unfrozen one is replaced by this
    /// posting and frozen; a missing one is taken now; a frozen one stays as it is. Returns the
    /// frozen snapshot.
    pub fn freeze_snapshot(
        &self,
        application_id: &str,
        posting: &Posting,
        facts: &JobFacts,
        at: Timestamp,
    ) -> Result<PostingSnapshot> {
        self.atomic(Durability::Normal, |s| {
            if let Some(x) = s.snapshot(application_id)?
                && x.frozen
            {
                return Ok(x);
            }
            let snap = PostingSnapshot {
                application_id: application_id.to_string(),
                taken_at: at,
                frozen: true,
                posting: posting.clone(),
                facts: facts.clone(),
            };
            s.upsert_snapshot(&snap)?;
            Ok(snap)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::{Application, Portal, PostingKey};

    fn store_with_app() -> Store {
        let s = Store::open_in_memory().unwrap();
        s.upsert_application(&Application {
            id: "app-1".into(),
            posting: PostingKey::new(Portal::Greenhouse, "acme", "1"),
            ..Application::default()
        })
        .unwrap();
        s
    }

    #[test]
    fn tracking_rows_and_the_proof_hook() {
        let s = store_with_app();
        let t = s
            .ensure_tracking("app-1", AppSource::Jobs, Timestamp::from_unix(5))
            .unwrap();
        assert_eq!(t.source, AppSource::Jobs);
        // Ensuring again leaves it.
        let again = s
            .ensure_tracking("app-1", AppSource::Link, Timestamp::from_unix(6))
            .unwrap();
        assert_eq!(again.source, AppSource::Jobs);
        let changed = s
            .tracking_on_proof("app-1", Timestamp::from_unix(9), Timestamp::from_unix(10))
            .unwrap()
            .unwrap();
        assert_eq!(changed.outcome, Some(Outcome::Waiting));
        assert_eq!(changed.history.len(), 1);
        // An outcome already set stays.
        assert_eq!(
            s.tracking_on_proof("app-1", Timestamp::from_unix(11), Timestamp::from_unix(12))
                .unwrap(),
            None
        );
        assert_eq!(s.tracking_all().unwrap(), vec![changed]);
        assert!(matches!(
            s.ensure_tracking("app-none", AppSource::Jobs, Timestamp::from_unix(1)),
            Err(StoreError::NotFound { .. })
        ));
    }

    fn p1_again(key: &PostingKey) -> Posting {
        Posting {
            key: key.clone(),
            role: "Later".into(),
            ..Posting::default()
        }
    }

    #[test]
    fn a_frozen_snapshot_never_changes() {
        let s = store_with_app();
        let key = PostingKey::new(Portal::Greenhouse, "acme", "1");
        let p1 = Posting {
            key: key.clone(),
            role: "First".into(),
            ..Posting::default()
        };
        let p2 = Posting {
            key: key.clone(),
            role: "Second".into(),
            ..Posting::default()
        };
        s.upsert_snapshot(&PostingSnapshot {
            application_id: "app-1".into(),
            taken_at: Timestamp::from_unix(1),
            frozen: false,
            posting: p1,
            facts: JobFacts::default(),
        })
        .unwrap();
        let frozen = s
            .freeze_snapshot("app-1", &p2, &JobFacts::default(), Timestamp::from_unix(2))
            .unwrap();
        assert!(frozen.frozen);
        assert_eq!(frozen.posting.role, "Second");
        let still = s
            .freeze_snapshot(
                "app-1",
                &p1_again(&key),
                &JobFacts::default(),
                Timestamp::from_unix(3),
            )
            .unwrap();
        assert_eq!(still, frozen);
        assert!(matches!(
            s.upsert_snapshot(&PostingSnapshot {
                application_id: "app-1".into(),
                posting: p1_again(&key),
                ..PostingSnapshot::default()
            }),
            Err(StoreError::Conflict(_))
        ));
    }
}
