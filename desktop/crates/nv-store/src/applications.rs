//! Applications, the needs log, batch grants, and submit intents (the journal half of
//! "a crash after submission cannot cause a duplicate").

use nv_core::{AppStatus, Application, Grant, Need, PostingKey, Proof, SubmitIntent, Timestamp};
use rusqlite::OptionalExtension;

use crate::util::{enum_str, from_json, is_foreign_key, is_unique, ms, not_found, to_json};
use crate::{Durability, Result, Store, StoreError};

/// The status the user sees (`Application::shown_status`): `needsYou` while a `submitting`
/// application waits for the user's own submit (an open `submitYourself` need), else `status`.
const SHOWN_STATUS_SQL: &str = "CASE WHEN status = 'submitting' AND EXISTS (
        SELECT 1 FROM json_each(applications.json, '$.needs')
        WHERE json_extract(value, '$.kind') = 'submitYourself'
    ) THEN 'needsYou' ELSE status END";

/// Shown statuses the applications page lists first (the `NEEDS YOU` chip).
fn needs_you_sql() -> String {
    format!("({SHOWN_STATUS_SQL}) IN ('needsYou', 'readyToSubmit', 'uncertain')")
}

/// Where a submit intent stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntentState {
    /// Written, not resolved. After a restart this means `Uncertain`.
    Open,
    /// The site's own signal confirmed it.
    Submitted(Proof),
    /// Settled as not submitted (no confirmation, or the user checked the site).
    NotSubmitted,
}

/// A submit intent and its resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentRecord {
    pub intent: SubmitIntent,
    pub state: IntentState,
    /// When it was resolved (millisecond precision); `None` while open.
    pub resolved: Option<Timestamp>,
}

impl Store {
    /// Needs-you statuses (`NeedsYou`, `ReadyToSubmit`, `Uncertain`) first, then most recently
    /// updated first, then by id. `statuses` empty means all. Returns the page (`page` 0-based)
    /// and the total.
    pub fn applications_page(
        &self,
        statuses: &[AppStatus],
        page: u32,
        size: u32,
    ) -> Result<(Vec<Application>, u32)> {
        self.page_where("status", statuses, page, size)
    }

    /// As [`Store::applications_page`], but `statuses` are matched against the status the user
    /// sees (`Application::shown_status`): a `Submitting` application with an open
    /// `SubmitYourself` need counts as `NeedsYou`. For the list chips and the needs-you count;
    /// the queue and the run loop use [`Store::applications_page`].
    pub fn applications_shown_page(
        &self,
        statuses: &[AppStatus],
        page: u32,
        size: u32,
    ) -> Result<(Vec<Application>, u32)> {
        self.page_where(SHOWN_STATUS_SQL, statuses, page, size)
    }

    fn page_where(
        &self,
        status_expr: &str,
        statuses: &[AppStatus],
        page: u32,
        size: u32,
    ) -> Result<(Vec<Application>, u32)> {
        // ",queued,working," style membership list; empty matches everything.
        let list = if statuses.is_empty() {
            String::new()
        } else {
            format!(
                ",{},",
                statuses.iter().map(enum_str).collect::<Vec<_>>().join(",")
            )
        };
        let filter = format!("?1 = '' OR instr(?1, ',' || ({status_expr}) || ',') > 0");
        let needs_you = needs_you_sql();
        self.read_snapshot(|s| {
            let total: u32 = s.conn.query_row(
                &format!("SELECT count(*) FROM applications WHERE {filter}"),
                [&list],
                |r| r.get(0),
            )?;
            let items = s.docs(
                &format!(
                    "SELECT json FROM applications WHERE {filter}
                     ORDER BY CASE WHEN {needs_you} THEN 0 ELSE 1 END, updated_ms DESC, id
                     LIMIT ?2 OFFSET ?3"
                ),
                (&list, size, i64::from(page) * i64::from(size)),
            )?;
            Ok((items, total))
        })
    }

    pub fn application(&self, id: &str) -> Result<Option<Application>> {
        self.doc("SELECT json FROM applications WHERE id = ?1", [id])
    }

    /// The application for a posting, if one exists (dedupe for pasted links).
    pub fn application_by_posting(&self, key: &PostingKey) -> Result<Option<Application>> {
        self.doc(
            "SELECT json FROM applications WHERE posting_key = ?1",
            [key.to_string()],
        )
    }

    /// Insert or replace. A newly queued application goes to the back of the queue; leaving
    /// `Queued` clears its queue position. `Conflict` when another application already holds the
    /// posting (one application per posting).
    pub fn upsert_application(&self, app: &Application) -> Result<()> {
        let queued = app.status == AppStatus::Queued;
        let key = app.posting.to_string();
        self.exec(
            "INSERT INTO applications (id, posting_key, status, queue_position, created_ms, updated_ms, json)
             VALUES (?1, ?2, ?3,
                     CASE WHEN ?4 THEN (SELECT COALESCE(MAX(queue_position), -1) + 1 FROM applications) END,
                     ?5, ?6, ?7)
             ON CONFLICT (id) DO UPDATE SET
                 status = excluded.status,
                 queue_position = CASE WHEN ?4 THEN COALESCE(applications.queue_position, excluded.queue_position) END,
                 updated_ms = excluded.updated_ms,
                 json = excluded.json",
            (
                &app.id,
                &key,
                enum_str(&app.status),
                queued,
                ms(app.created),
                ms(app.updated),
                to_json(app)?,
            ),
        )
        .map_err(|e| {
            if is_unique(&e) {
                StoreError::Conflict(format!(
                    "posting `{key}` already has an application (not `{}`)",
                    app.id
                ))
            } else {
                e
            }
        })?;
        Ok(())
    }

    /// The next queued application in queue order.
    pub fn next_queued(&self) -> Result<Option<Application>> {
        self.doc(
            "SELECT json FROM applications
             WHERE queue_position IS NOT NULL AND status = 'queued'
             ORDER BY queue_position, id LIMIT 1",
            [],
        )
    }

    /// Ids of every queued application, front first.
    pub fn queued_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id FROM applications
             WHERE queue_position IS NOT NULL AND status = 'queued'
             ORDER BY queue_position, id",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Move a queued application to `position` (0 = front; past the end = back). The queue is
    /// renumbered 0..n in one transaction. `NotFound` when absent, `Conflict` when not queued.
    pub fn set_queue_position(&self, id: &str, position: u32) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            let status: Option<String> = s
                .conn
                .prepare_cached("SELECT status FROM applications WHERE id = ?1")?
                .query_row([id], |r| r.get(0))
                .optional()?;
            match status.as_deref() {
                None => return Err(not_found("application", id)),
                Some("queued") => {}
                Some(_) => {
                    return Err(StoreError::Conflict(format!(
                        "application `{id}` is not queued"
                    )));
                }
            }
            let mut ids = s.queued_ids()?;
            ids.retain(|q| q != id);
            let at = (position as usize).min(ids.len());
            ids.insert(at, id.to_string());
            let mut stmt = s.conn.prepare_cached(
                "UPDATE applications SET queue_position = ?2
                 WHERE id = ?1 AND queue_position IS NOT ?2",
            )?;
            for (i, qid) in ids.iter().enumerate() {
                stmt.execute((qid, i as i64))?;
            }
            Ok(())
        })
    }

    /// Applications in `Working` or `Submitting` (crash recovery on host start), least recently
    /// updated first.
    pub fn in_flight(&self) -> Result<Vec<Application>> {
        self.docs(
            "SELECT json FROM applications WHERE status IN ('working', 'submitting')
             ORDER BY updated_ms, id",
            [],
        )
    }

    /// Applications sent with the site's confirmation captured: status `Submitted` with a
    /// `proof`. Newest first. The host reads which company sites have had a watched run from
    /// these (`sessions.set_trust`).
    pub fn confirmed_submissions(&self) -> Result<Vec<Application>> {
        self.docs(
            "SELECT json FROM applications
             WHERE status = 'submitted' AND json_type(json, '$.proof') = 'object'
             ORDER BY updated_ms DESC, id",
            [],
        )
    }

    // ------------------------------------------------------------ needs

    /// Log a need raised for an application. Recording the same need id again updates it.
    /// `NotFound` when the application does not exist; `Conflict` when the id belongs to
    /// another application.
    pub fn record_need(&self, application_id: &str, need: &Need) -> Result<()> {
        let changed = self
            .exec(
                "INSERT INTO needs (id, application_id, kind, created_ms, json)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (id) DO UPDATE SET kind = excluded.kind, json = excluded.json
                 WHERE needs.application_id = excluded.application_id",
                (
                    &need.id,
                    application_id,
                    enum_str(&need.kind),
                    ms(need.created),
                    to_json(need)?,
                ),
            )
            .map_err(|e| {
                if is_foreign_key(&e) {
                    not_found("application", application_id)
                } else {
                    e
                }
            })?;
        if changed == 0 {
            return Err(StoreError::Conflict(format!(
                "need `{}` belongs to another application",
                need.id
            )));
        }
        Ok(())
    }

    /// Mark a need cleared with the user's answer (stored for the log, never sent elsewhere).
    /// Clearing an already cleared need keeps the first answer. `NotFound` when absent.
    pub fn clear_need(&self, need_id: &str, answer: Option<&str>, at: Timestamp) -> Result<()> {
        let changed = self.exec(
            "UPDATE needs SET cleared_ms = ?2, answer = ?3 WHERE id = ?1 AND cleared_ms IS NULL",
            (need_id, ms(at), answer),
        )?;
        if changed == 0 && self.int("SELECT count(*) FROM needs WHERE id = ?1", [need_id])? == 0 {
            return Err(not_found("need", need_id));
        }
        Ok(())
    }

    /// Open needs, oldest first.
    pub fn open_needs(&self, application_id: &str) -> Result<Vec<Need>> {
        self.docs(
            "SELECT json FROM needs WHERE application_id = ?1 AND cleared_ms IS NULL
             ORDER BY created_ms, id",
            [application_id],
        )
    }

    // ------------------------------------------------------------ grants

    /// Newest first.
    pub fn grants(&self) -> Result<Vec<Grant>> {
        self.docs("SELECT json FROM grants ORDER BY created_ms DESC, id", [])
    }

    pub fn grant(&self, id: &str) -> Result<Option<Grant>> {
        self.doc("SELECT json FROM grants WHERE id = ?1", [id])
    }

    pub fn upsert_grant(&self, grant: &Grant) -> Result<()> {
        self.exec(
            "INSERT INTO grants (id, created_ms, expires_ms, revoked, json) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (id) DO UPDATE SET expires_ms = excluded.expires_ms,
                 revoked = excluded.revoked, json = excluded.json",
            (
                &grant.id,
                ms(grant.created),
                grant.expires.map(ms),
                grant.revoked,
                to_json(grant)?,
            ),
        )?;
        Ok(())
    }

    /// Revoke; returns the grant. `NotFound` when absent. Revoking twice is a no-op.
    pub fn revoke_grant(&self, id: &str) -> Result<Grant> {
        self.atomic(Durability::Normal, |s| {
            let mut g = s.grant(id)?.ok_or_else(|| not_found("grant", id))?;
            if !g.revoked {
                g.revoked = true;
                s.upsert_grant(&g)?;
            }
            Ok(g)
        })
    }

    /// A live grant covering this application at `now`, if any (not revoked, not expired:
    /// `now < expires`, exactly as `Grant::covers`). The newest one wins.
    pub fn live_grant_for(&self, application_id: &str, now: Timestamp) -> Result<Option<Grant>> {
        let candidates: Vec<Grant> = self.docs(
            "SELECT g.json FROM grants g
             WHERE g.revoked = 0
               AND (g.expires_ms IS NULL OR g.expires_ms >= ?2)
               AND EXISTS (SELECT 1 FROM json_each(g.json, '$.applicationIds') WHERE value = ?1)
             ORDER BY g.created_ms DESC, g.id",
            (application_id, ms(now)),
        )?;
        Ok(candidates
            .into_iter()
            .find(|g| g.covers(application_id, now)))
    }

    // ------------------------------------------------------------ submit intents

    /// Write before allowing a submit. Durable: committed with `synchronous = FULL` before it
    /// returns, so a crash or power cut after the submit still finds it.
    ///
    /// `Conflict` if an open intent exists for the application, or if its intent was resolved
    /// with proof (it was submitted; never again). An intent settled as not submitted is moved
    /// to the history (see [`Store::intent_history`]) and replaced, which is how a retry after
    /// reconciliation proceeds. `NotFound` when the application does not exist.
    pub fn write_intent(&self, intent: &SubmitIntent) -> Result<()> {
        let id = intent.application_id.as_str();
        self.atomic(Durability::Full, |s| {
            let existing: Option<(Option<String>, Option<i64>)> = s
                .conn
                .prepare_cached(
                    "SELECT proof_json, resolved_ms FROM submit_intents WHERE application_id = ?1",
                )?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            match existing {
                None => {}
                Some((_, None)) => {
                    return Err(StoreError::Conflict(format!(
                        "application `{id}` already has an open submit intent"
                    )));
                }
                Some((Some(_), Some(_))) => {
                    return Err(StoreError::Conflict(format!(
                        "application `{id}` was already submitted"
                    )));
                }
                Some((None, Some(_))) => {
                    s.exec(
                        "INSERT INTO submit_intent_history
                             (application_id, created_ms, fingerprint, grant_id, json, resolved_ms)
                         SELECT application_id, created_ms, fingerprint, grant_id, json, resolved_ms
                         FROM submit_intents WHERE application_id = ?1",
                        [id],
                    )?;
                    s.exec("DELETE FROM submit_intents WHERE application_id = ?1", [id])?;
                }
            }
            s.exec(
                "INSERT INTO submit_intents (application_id, created_ms, fingerprint, grant_id, json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                (
                    id,
                    ms(intent.created),
                    &intent.fingerprint,
                    &intent.grant_id,
                    to_json(intent)?,
                ),
            )
            .map_err(|e| {
                if is_foreign_key(&e) {
                    not_found("application", id)
                } else {
                    e
                }
            })?;
            Ok(())
        })
    }

    /// Resolve the intent: `Some(proof)` = submitted, `None` = not submitted. Durable like
    /// `write_intent`.
    ///
    /// `NotFound` when there is no intent. Proof always wins: an intent settled as not
    /// submitted can still receive proof later, but one that has proof cannot be changed
    /// (`Conflict`, unless the same proof is sent again). Resolving "not submitted" twice is a
    /// no-op.
    pub fn resolve_intent(
        &self,
        application_id: &str,
        proof: Option<&Proof>,
        at: Timestamp,
    ) -> Result<()> {
        self.atomic(Durability::Full, |s| {
            let existing: Option<(Option<String>, Option<i64>)> = s
                .conn
                .prepare_cached(
                    "SELECT proof_json, resolved_ms FROM submit_intents WHERE application_id = ?1",
                )?
                .query_row([application_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            let Some((stored_proof, resolved)) = existing else {
                return Err(not_found("submit intent", application_id));
            };
            let new_proof = proof.map(to_json).transpose()?;
            if let Some(stored) = stored_proof {
                if new_proof.as_deref() == Some(stored.as_str()) {
                    return Ok(());
                }
                return Err(StoreError::Conflict(format!(
                    "the submit intent for `{application_id}` already has proof"
                )));
            }
            if new_proof.is_none() && resolved.is_some() {
                return Ok(());
            }
            s.exec(
                "UPDATE submit_intents SET proof_json = ?2, resolved_ms = ?3 WHERE application_id = ?1",
                (application_id, new_proof, ms(at)),
            )?;
            Ok(())
        })
    }

    /// Intents with no resolution, oldest first (each means `Uncertain` after a restart).
    pub fn open_intents(&self) -> Result<Vec<SubmitIntent>> {
        self.docs(
            "SELECT json FROM submit_intents WHERE resolved_ms IS NULL
             ORDER BY created_ms, application_id",
            [],
        )
    }

    /// The application's current submit intent and where it stands.
    pub fn intent(&self, application_id: &str) -> Result<Option<IntentRecord>> {
        let row: Option<(String, Option<String>, Option<i64>)> = self
            .conn
            .prepare_cached(
                "SELECT json, proof_json, resolved_ms FROM submit_intents WHERE application_id = ?1",
            )?
            .query_row([application_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((json, proof, resolved)) = row else {
            return Ok(None);
        };
        let state = match (proof, resolved) {
            (Some(p), _) => IntentState::Submitted(from_json(&p)?),
            (None, Some(_)) => IntentState::NotSubmitted,
            (None, None) => IntentState::Open,
        };
        Ok(Some(IntentRecord {
            intent: from_json(&json)?,
            state,
            resolved: resolved.map(Timestamp::from_unix_millis),
        }))
    }

    /// Earlier intents of this application that were settled as not submitted and then
    /// replaced by a retry, oldest first.
    pub fn intent_history(&self, application_id: &str) -> Result<Vec<IntentRecord>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT json, resolved_ms FROM submit_intent_history WHERE application_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([application_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (json, resolved) = row?;
            out.push(IntentRecord {
                intent: from_json(&json)?,
                state: IntentState::NotSubmitted,
                resolved: Some(Timestamp::from_unix_millis(resolved)),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::{NeedKind, Portal};

    fn t(secs: i64) -> Timestamp {
        Timestamp::from_unix(1_795_000_000 + secs)
    }

    fn app(id: &str, status: AppStatus, updated: i64) -> Application {
        Application {
            id: id.into(),
            posting: PostingKey::new(Portal::Greenhouse, "acme", id),
            company: "Acme".into(),
            role: "Engineer".into(),
            status,
            created: t(0),
            updated: t(updated),
            ..Application::default()
        }
    }

    fn intent(app_id: &str, secs: i64) -> SubmitIntent {
        SubmitIntent {
            application_id: app_id.into(),
            created: t(secs),
            fingerprint: format!("fp-{app_id}-{secs}"),
            grant_id: None,
        }
    }

    fn proof() -> Proof {
        Proof {
            confirmation_id: Some("GH-1".into()),
            submitted_at: t(100),
            host: "boards.example.test".into(),
            resume_file: "resume.pdf".into(),
            answers: Vec::new(),
            fingerprint: "fp".into(),
            headline: "Thanks for applying".into(),
            signal: nv_core::ConfirmSignal::Page,
        }
    }

    #[test]
    fn page_orders_needs_you_first_then_updated() {
        let s = Store::open_in_memory().unwrap();
        s.upsert_application(&app("a", AppStatus::Queued, 50))
            .unwrap();
        s.upsert_application(&app("b", AppStatus::NeedsYou, 10))
            .unwrap();
        s.upsert_application(&app("c", AppStatus::Submitted, 60))
            .unwrap();
        s.upsert_application(&app("d", AppStatus::Uncertain, 20))
            .unwrap();
        s.upsert_application(&app("e", AppStatus::Submitted, 60))
            .unwrap();
        let (all, total) = s.applications_page(&[], 0, 10).unwrap();
        assert_eq!(total, 5);
        let ids: Vec<_> = all.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["d", "b", "c", "e", "a"]);
        // Pages are slices of that order.
        let (p1, _) = s.applications_page(&[], 1, 2).unwrap();
        assert_eq!(
            p1.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["c", "e"]
        );
        let (sent, n) = s.applications_page(&[AppStatus::Submitted], 0, 10).unwrap();
        assert_eq!((sent.len(), n), (2, 2));
    }

    #[test]
    fn a_form_waiting_for_the_users_own_submit_is_shown_as_needing_them() {
        let s = Store::open_in_memory().unwrap();
        let mut own = app("own", AppStatus::Submitting, 5);
        own.needs.push(Need {
            id: "n-self".into(),
            kind: NeedKind::SubmitYourself,
            prompt: "Check the form and submit it.".into(),
            ..Need::default()
        });
        s.upsert_application(&own).unwrap();
        s.upsert_application(&app("flight", AppStatus::Submitting, 30))
            .unwrap();
        s.upsert_application(&app("ready", AppStatus::ReadyToSubmit, 10))
            .unwrap();
        s.upsert_application(&app("sent", AppStatus::Submitted, 40))
            .unwrap();
        let needs_you = [
            AppStatus::NeedsYou,
            AppStatus::ReadyToSubmit,
            AppStatus::Uncertain,
        ];
        let ids = |v: Vec<Application>| v.into_iter().map(|a| a.id).collect::<Vec<_>>();
        // By the status the user sees: it needs them, it is not "sent".
        let (items, n) = s.applications_shown_page(&needs_you, 0, 10).unwrap();
        assert_eq!((ids(items), n), (vec!["ready".into(), "own".into()], 2));
        let sent = [AppStatus::Submitting, AppStatus::Submitted];
        let (items, n) = s.applications_shown_page(&sent, 0, 10).unwrap();
        assert_eq!((ids(items), n), (vec!["sent".into(), "flight".into()], 2));
        // It is listed with the other needs-you rows first.
        let (all, _) = s.applications_shown_page(&[], 0, 10).unwrap();
        assert_eq!(ids(all), ["ready", "own", "sent", "flight"]);
        // The raw status is unchanged for the queue and the run loop.
        let (raw, n) = s
            .applications_page(&[AppStatus::Submitting], 0, 10)
            .unwrap();
        assert_eq!(n, 2);
        assert!(raw.iter().all(|a| a.status == AppStatus::Submitting));
        assert!(
            raw.iter()
                .any(|a| a.id == "own" && a.shown_status() == AppStatus::NeedsYou)
        );
    }

    #[test]
    fn lookup_by_posting_and_one_application_per_posting() {
        let s = Store::open_in_memory().unwrap();
        let a = app("a", AppStatus::Queued, 1);
        s.upsert_application(&a).unwrap();
        assert_eq!(
            s.application_by_posting(&a.posting).unwrap(),
            Some(a.clone())
        );
        let other = PostingKey::new(Portal::Lever, "acme", "a");
        assert_eq!(s.application_by_posting(&other).unwrap(), None);
        let dup = Application {
            id: "dup".into(),
            ..a.clone()
        };
        assert!(matches!(
            s.upsert_application(&dup),
            Err(StoreError::Conflict(_))
        ));
    }

    #[test]
    fn queue_order_reorder_and_in_flight() {
        let s = Store::open_in_memory().unwrap();
        for id in ["q1", "q2", "q3", "q4"] {
            s.upsert_application(&app(id, AppStatus::Queued, 1))
                .unwrap();
        }
        assert_eq!(s.queued_ids().unwrap(), ["q1", "q2", "q3", "q4"]);
        assert_eq!(s.next_queued().unwrap().unwrap().id, "q1");
        s.set_queue_position("q3", 0).unwrap();
        assert_eq!(s.queued_ids().unwrap(), ["q3", "q1", "q2", "q4"]);
        s.set_queue_position("q3", 99).unwrap();
        assert_eq!(s.queued_ids().unwrap(), ["q1", "q2", "q4", "q3"]);
        s.set_queue_position("q4", 1).unwrap();
        assert_eq!(s.queued_ids().unwrap(), ["q1", "q4", "q2", "q3"]);
        // Updating a queued application keeps its place.
        s.upsert_application(&app("q1", AppStatus::Queued, 5))
            .unwrap();
        assert_eq!(s.next_queued().unwrap().unwrap().id, "q1");
        // Leaving the queue drops it; coming back goes to the back.
        s.upsert_application(&app("q1", AppStatus::Working, 6))
            .unwrap();
        assert_eq!(s.queued_ids().unwrap(), ["q4", "q2", "q3"]);
        s.upsert_application(&app("q2", AppStatus::Submitting, 7))
            .unwrap();
        let flight: Vec<_> = s.in_flight().unwrap().into_iter().map(|a| a.id).collect();
        assert_eq!(flight, ["q1", "q2"]);
        s.upsert_application(&app("q1", AppStatus::Queued, 8))
            .unwrap();
        assert_eq!(s.queued_ids().unwrap(), ["q4", "q3", "q1"]);
        assert!(matches!(
            s.set_queue_position("q2", 0),
            Err(StoreError::Conflict(_))
        ));
        assert!(matches!(
            s.set_queue_position("nope", 0),
            Err(StoreError::NotFound { .. })
        ));
    }

    #[test]
    fn needs_record_clear_and_list() {
        let s = Store::open_in_memory().unwrap();
        s.upsert_application(&app("a", AppStatus::NeedsYou, 1))
            .unwrap();
        s.upsert_application(&app("b", AppStatus::NeedsYou, 1))
            .unwrap();
        let n = |id: &str, secs| Need {
            id: id.into(),
            kind: NeedKind::Question,
            prompt: "Earliest start date?".into(),
            field_label: Some("Start date".into()),
            options: vec![],
            created: t(secs),
            ..Need::default()
        };
        s.record_need("a", &n("n2", 20)).unwrap();
        s.record_need("a", &n("n1", 10)).unwrap();
        let open: Vec<_> = s
            .open_needs("a")
            .unwrap()
            .into_iter()
            .map(|n| n.id)
            .collect();
        assert_eq!(open, ["n1", "n2"]);
        // Same id again updates; another application's id conflicts.
        let mut changed = n("n1", 10);
        changed.kind = NeedKind::Consent;
        s.record_need("a", &changed).unwrap();
        assert_eq!(s.open_needs("a").unwrap()[0].kind, NeedKind::Consent);
        assert!(matches!(
            s.record_need("b", &n("n1", 10)),
            Err(StoreError::Conflict(_))
        ));
        assert!(matches!(
            s.record_need("missing", &n("n9", 10)),
            Err(StoreError::NotFound {
                kind: "application",
                ..
            })
        ));
        s.clear_need("n1", Some("2027-01-04"), t(30)).unwrap();
        s.clear_need("n1", Some("other"), t(31)).unwrap();
        let answer: Option<String> = s
            .conn
            .query_row("SELECT answer FROM needs WHERE id = 'n1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(answer.as_deref(), Some("2027-01-04"));
        assert_eq!(s.open_needs("a").unwrap().len(), 1);
        assert!(matches!(
            s.clear_need("zz", None, t(1)),
            Err(StoreError::NotFound { kind: "need", .. })
        ));
        assert!(s.open_needs("b").unwrap().is_empty());
    }

    #[test]
    fn grants_live_expiry_and_revocation() {
        let s = Store::open_in_memory().unwrap();
        let g = |id: &str, created, expires: Option<i64>, apps: &[&str]| Grant {
            id: id.into(),
            name: format!("batch {id}"),
            application_ids: apps.iter().map(|a| a.to_string()).collect(),
            created: t(created),
            expires: expires.map(t),
            revoked: false,
        };
        s.upsert_grant(&g("g1", 0, Some(100), &["a", "b"])).unwrap();
        s.upsert_grant(&g("g2", 10, None, &["b"])).unwrap();
        assert_eq!(s.grant("g1").unwrap().unwrap().application_ids, ["a", "b"]);
        assert_eq!(s.grant("zz").unwrap(), None);
        assert_eq!(s.live_grant_for("a", t(50)).unwrap().unwrap().id, "g1");
        // Expiry is exclusive: at `expires` the grant is dead.
        assert_eq!(s.live_grant_for("a", t(100)).unwrap(), None);
        assert_eq!(s.live_grant_for("b", t(50)).unwrap().unwrap().id, "g2");
        assert_eq!(s.live_grant_for("c", t(50)).unwrap(), None);
        // A substring of an id is not membership.
        s.upsert_grant(&g("g3", 20, None, &["abc"])).unwrap();
        assert_eq!(s.live_grant_for("ab", t(50)).unwrap(), None);
        let revoked = s.revoke_grant("g2").unwrap();
        assert!(revoked.revoked);
        assert!(s.grant("g2").unwrap().unwrap().revoked);
        assert_eq!(s.live_grant_for("b", t(50)).unwrap().unwrap().id, "g1");
        assert!(s.revoke_grant("g2").unwrap().revoked);
        assert!(matches!(
            s.revoke_grant("zz"),
            Err(StoreError::NotFound { kind: "grant", .. })
        ));
    }

    #[test]
    fn intents_write_open_resolve() {
        let s = Store::open_in_memory().unwrap();
        for id in ["a", "b", "c"] {
            s.upsert_application(&app(id, AppStatus::Submitting, 1))
                .unwrap();
        }
        s.write_intent(&intent("b", 2)).unwrap();
        s.write_intent(&intent("a", 1)).unwrap();
        assert!(matches!(
            s.write_intent(&intent("a", 3)),
            Err(StoreError::Conflict(_))
        ));
        assert!(matches!(
            s.write_intent(&intent("missing", 3)),
            Err(StoreError::NotFound {
                kind: "application",
                ..
            })
        ));
        let open: Vec<_> = s.open_intents().unwrap();
        assert_eq!(open, vec![intent("a", 1), intent("b", 2)]);
        assert_eq!(s.intent("a").unwrap().unwrap().state, IntentState::Open);

        // Submitted with proof: closed for good.
        s.resolve_intent("a", Some(&proof()), t(10)).unwrap();
        s.resolve_intent("a", Some(&proof()), t(11)).unwrap(); // same proof again: fine
        assert!(matches!(
            s.resolve_intent("a", None, t(12)),
            Err(StoreError::Conflict(_))
        ));
        let rec = s.intent("a").unwrap().unwrap();
        assert_eq!(rec.state, IntentState::Submitted(proof()));
        assert_eq!(rec.resolved, Some(t(10)));
        assert!(matches!(
            s.write_intent(&intent("a", 20)),
            Err(StoreError::Conflict(_))
        ));

        // Not submitted: a retry replaces it and the old one goes to history.
        s.resolve_intent("b", None, t(13)).unwrap();
        s.resolve_intent("b", None, t(14)).unwrap();
        assert_eq!(
            s.intent("b").unwrap().unwrap().state,
            IntentState::NotSubmitted
        );
        assert!(s.open_intents().unwrap().is_empty());
        s.write_intent(&intent("b", 30)).unwrap();
        assert_eq!(s.open_intents().unwrap(), vec![intent("b", 30)]);
        let history = s.intent_history("b").unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].intent, intent("b", 2));
        assert_eq!(history[0].resolved, Some(t(13)));
        // Proof after "not submitted" still lands (the user found the receipt).
        s.resolve_intent("b", None, t(31)).unwrap();
        s.resolve_intent("b", Some(&proof()), t(32)).unwrap();
        assert!(matches!(
            s.intent("b").unwrap().unwrap().state,
            IntentState::Submitted(_)
        ));
        assert!(matches!(
            s.resolve_intent("c", None, t(1)),
            Err(StoreError::NotFound { .. })
        ));
        assert_eq!(s.intent("c").unwrap(), None);
    }
}
