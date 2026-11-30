//! Portal notes and sessions (round 3, §2.2, §5.5): what the host learned about each company
//! site, and where the user's sign-in and trust stand there.
//!
//! Owner: B (store side; the host service `services/portal_notes.rs` is E's). Implemented now
//! for the demo seed and the stub readers: [`Store::portal_notes`], [`Store::portal_note`],
//! [`Store::upsert_portal_note`], [`Store::sessions`], [`Store::session`],
//! [`Store::upsert_session`]; the rest since.

use nv_core::{
    Portal, PortalNote, PortalNoteState, PortalSession, SessionState, TenantTrust, Timestamp,
};

use crate::util::{enum_str, ms, not_found, to_json};
use crate::{Durability, Result, Store, StoreError};

impl Store {
    /// Every note, newest first.
    pub fn portal_notes(&self) -> Result<Vec<PortalNote>> {
        self.docs(
            "SELECT json FROM portal_notes ORDER BY created_ms DESC, id",
            [],
        )
    }

    pub fn portal_note(&self, id: &str) -> Result<Option<PortalNote>> {
        self.doc("SELECT json FROM portal_notes WHERE id = ?1", [id])
    }

    /// Insert or replace a note.
    pub fn upsert_portal_note(&self, n: &PortalNote) -> Result<()> {
        self.exec(
            "INSERT INTO portal_notes (id, portal, tenant, kind, state, source, application_id,
                seen, created_ms, decided_ms, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT (id) DO UPDATE SET portal = excluded.portal, tenant = excluded.tenant,
                kind = excluded.kind, state = excluded.state, source = excluded.source,
                application_id = excluded.application_id, seen = excluded.seen,
                decided_ms = excluded.decided_ms, json = excluded.json",
            rusqlite::params![
                n.id,
                enum_str(&n.portal),
                n.tenant,
                enum_str(&n.kind),
                enum_str(&n.state),
                enum_str(&n.source),
                n.application_id,
                n.seen,
                ms(n.created),
                n.decided.map(ms),
                to_json(n)?,
            ],
        )?;
        Ok(())
    }

    /// Accepted notes for one company site (and the portal-wide ones, tenant `''`), newest
    /// first, at most `limit`: what is replayed to the agent. Owner: B.
    ///
    /// The site's own notes come first, then the portal-wide ones (each newest first), so a
    /// small `limit` keeps the most specific.
    pub fn accepted_notes(
        &self,
        portal: Portal,
        tenant: &str,
        limit: u32,
    ) -> Result<Vec<PortalNote>> {
        self.docs(
            "SELECT json FROM portal_notes
             WHERE portal = ?1 AND state = 'accepted' AND (tenant = ?2 OR tenant = '')
             ORDER BY tenant = '', created_ms DESC, id
             LIMIT ?3",
            rusqlite::params![enum_str(&portal), tenant, limit],
        )
    }

    /// The same fact seen again (same portal, tenant, kind, field and text): `seen + 1` on the
    /// existing note, else a new `Proposed` one. Returns the note. Owner: B.
    ///
    /// Field and text compare case-insensitively with runs of white space as one space. An
    /// existing note keeps its state (a rejected fact seen again stays rejected). A new note
    /// with no id gets one from its portal, tenant and time.
    pub fn observe_note(&self, n: &PortalNote) -> Result<PortalNote> {
        self.atomic(Durability::Normal, |s| {
            let same: Vec<PortalNote> = s.docs(
                "SELECT json FROM portal_notes WHERE portal = ?1 AND tenant = ?2 AND kind = ?3
                 ORDER BY created_ms, id",
                (enum_str(&n.portal), &n.tenant, enum_str(&n.kind)),
            )?;
            let (field, text) = (content_key(&n.field), content_key(&n.text));
            if let Some(mut old) = same
                .into_iter()
                .find(|o| content_key(&o.field) == field && content_key(&o.text) == text)
            {
                old.seen = old.seen.saturating_add(1);
                s.upsert_portal_note(&old)?;
                return Ok(old);
            }
            let mut new = n.clone();
            new.state = PortalNoteState::Proposed;
            new.decided = None;
            if new.id.trim().is_empty() {
                let count = s.int("SELECT count(*) FROM portal_notes", [])?;
                new.id = format!(
                    "note-{}-{}-{}",
                    enum_str(&n.portal),
                    ms(n.created),
                    count + 1
                );
            }
            s.upsert_portal_note(&new)?;
            Ok(new)
        })
    }

    /// Accept or reject a note (`decided = at`). Accepting never changes the gate. Owner: B.
    pub fn decide_portal_note(&self, id: &str, accept: bool, at: Timestamp) -> Result<PortalNote> {
        self.atomic(Durability::Normal, |s| {
            let mut n = s
                .portal_note(id)?
                .ok_or_else(|| not_found("portal note", id))?;
            n.state = if accept {
                PortalNoteState::Accepted
            } else {
                PortalNoteState::Rejected
            };
            n.decided = Some(at);
            s.upsert_portal_note(&n)?;
            Ok(n)
        })
    }

    /// `NotFound` when there is no such note.
    pub fn remove_portal_note(&self, id: &str) -> Result<()> {
        if self.exec("DELETE FROM portal_notes WHERE id = ?1", [id])? == 0 {
            return Err(not_found("portal note", id));
        }
        Ok(())
    }

    /// Notes in one state (the window's `PROPOSED` list). Owner: B. Newest first.
    pub fn portal_notes_in(&self, state: PortalNoteState) -> Result<Vec<PortalNote>> {
        self.docs(
            "SELECT json FROM portal_notes WHERE state = ?1 ORDER BY created_ms DESC, id",
            [enum_str(&state)],
        )
    }

    /// Every company-site session, by portal then tenant.
    pub fn sessions(&self) -> Result<Vec<PortalSession>> {
        self.docs(
            "SELECT json FROM portal_sessions ORDER BY portal, tenant",
            [],
        )
    }

    pub fn session(&self, portal: Portal, tenant: &str) -> Result<Option<PortalSession>> {
        self.doc(
            "SELECT json FROM portal_sessions WHERE portal = ?1 AND tenant = ?2",
            (enum_str(&portal), tenant),
        )
    }

    /// Insert or replace a session.
    pub fn upsert_session(&self, s: &PortalSession) -> Result<()> {
        self.exec(
            "INSERT INTO portal_sessions (portal, tenant, state, last_signed_in_ms, last_checked_ms, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (portal, tenant) DO UPDATE SET state = excluded.state,
                last_signed_in_ms = excluded.last_signed_in_ms,
                last_checked_ms = excluded.last_checked_ms, json = excluded.json",
            rusqlite::params![
                enum_str(&s.portal),
                s.tenant,
                enum_str(&s.state),
                s.last_signed_in.map(ms),
                s.last_checked.map(ms),
                to_json(s)?,
            ],
        )?;
        Ok(())
    }

    /// Set a site's trust. `auto_advance` is refused while the site is flagged
    /// `shared_endpoint` (`Conflict`). A missing session is created `Unknown`. Owner: B.
    pub fn set_trust(
        &self,
        portal: Portal,
        tenant: &str,
        trust: TenantTrust,
    ) -> Result<PortalSession> {
        self.atomic(Durability::Normal, |s| {
            let mut sess = s.session(portal, tenant)?.unwrap_or_else(|| PortalSession {
                portal,
                tenant: tenant.to_string(),
                state: SessionState::Unknown,
                ..PortalSession::default()
            });
            if trust.auto_advance && sess.shared_endpoint {
                return Err(StoreError::Conflict(format!(
                    "{portal}:{tenant} saves steps and submits through one endpoint; it cannot continue by itself"
                )));
            }
            sess.trust = trust;
            s.upsert_session(&sess)?;
            Ok(sess)
        })
    }
}

/// A note's field or text as compared for "the same fact": lower case, white space collapsed.
fn content_key(s: &str) -> String {
    s.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::{PortalNoteKind, PortalNoteSource};

    #[test]
    fn notes_and_sessions_round_trip() {
        let s = Store::open_in_memory().unwrap();
        let n = PortalNote {
            id: "n1".into(),
            portal: Portal::Workday,
            tenant: "acme.wd5".into(),
            kind: PortalNoteKind::Endpoint,
            state: PortalNoteState::Proposed,
            source: PortalNoteSource::Host,
            text: "PUT /step saves a step.".into(),
            created: Timestamp::from_unix(5),
            ..PortalNote::default()
        };
        s.upsert_portal_note(&n).unwrap();
        assert_eq!(s.portal_notes().unwrap(), vec![n.clone()]);
        assert_eq!(s.portal_note("n1").unwrap(), Some(n));
        let sess = PortalSession {
            portal: Portal::Workday,
            tenant: "acme.wd5".into(),
            state: SessionState::SignedIn,
            ..PortalSession::default()
        };
        s.upsert_session(&sess).unwrap();
        assert_eq!(s.sessions().unwrap(), vec![sess.clone()]);
        assert_eq!(s.session(Portal::Workday, "acme.wd5").unwrap(), Some(sess));
        assert_eq!(s.session(Portal::Icims, "acme.wd5").unwrap(), None);
    }
}
