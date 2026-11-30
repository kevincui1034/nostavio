//! The event journal: the wire `seq`. Durable events are appended here before they are sent, so
//! `subscribe { since }` can replay what a client missed.
//!
//! The store does not know nv-proto's `Event` type: the host passes the serialized JSON and the
//! event name, and parses it back when replaying.
//!
//! Appends commit with `synchronous = FULL`: once a client has seen a `seq`, a power cut cannot
//! roll it back and hand the same number to a different event. `seq` comes from
//! `AUTOINCREMENT`, so it is never reused, even after the journal is pruned empty.

use nv_core::Timestamp;

use crate::util::ms;
use crate::{Durability, Result, Store};

/// One journal row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEvent {
    pub seq: u64,
    pub at: Timestamp,
    /// Wire event name, e.g. `app.updated`.
    pub kind: String,
    /// The serialized nv-proto `Event`.
    pub json: String,
}

impl Store {
    /// Append one event; returns its `seq` (1, 2, 3...; never reused). Durable.
    pub fn append_event(&self, at: Timestamp, kind: &str, json: &str) -> Result<u64> {
        self.atomic(Durability::Full, |s| {
            s.exec(
                "INSERT INTO events (at_ms, kind, json) VALUES (?1, ?2, ?3)",
                (ms(at), kind, json),
            )?;
            Ok(s.conn.last_insert_rowid() as u64)
        })
    }

    /// Events with `seq > since`, oldest first, at most `limit`. After pruning, a `since` older
    /// than the journal returns what remains (check [`Store::missed_pruned`] first).
    pub fn events_since(&self, since: u64, limit: u32) -> Result<Vec<StoredEvent>> {
        let since = i64::try_from(since).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, at_ms, kind, json FROM events WHERE seq > ?1 ORDER BY seq LIMIT ?2",
        )?;
        let rows = stmt.query_map((since, limit), |r| {
            Ok(StoredEvent {
                seq: r.get::<_, i64>(0)? as u64,
                at: Timestamp::from_unix_millis(r.get(1)?),
                kind: r.get(2)?,
                json: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The latest seq ever issued, 0 when none was. Pruning never lowers it.
    pub fn head_seq(&self) -> Result<u64> {
        Ok(self.int(
            "SELECT MAX(
                 COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'events'), 0),
                 COALESCE((SELECT MAX(seq) FROM events), 0))",
            [],
        )? as u64)
    }

    /// The oldest seq still stored, `None` when the journal is empty.
    pub fn oldest_seq(&self) -> Result<Option<u64>> {
        let v: Option<i64> = self
            .conn
            .prepare_cached("SELECT MIN(seq) FROM events")?
            .query_row([], |r| r.get(0))?;
        Ok(v.map(|v| v as u64))
    }

    /// A client that last saw `since` has missed events that were pruned, so it must refetch
    /// state rather than rely on `events_since`.
    pub fn missed_pruned(&self, since: u64) -> Result<bool> {
        let head = self.head_seq()?;
        if since >= head {
            return Ok(false);
        }
        Ok(match self.oldest_seq()? {
            Some(oldest) => since + 1 < oldest,
            // Everything after `since` was issued and then pruned.
            None => true,
        })
    }

    /// Delete events older than `before` but keep at least the newest `keep` rows. Clients that
    /// subscribe with an older `since` must refetch state. Returns rows deleted.
    pub fn prune_events(&self, before: Timestamp, keep: u32) -> Result<u64> {
        self.atomic(Durability::Normal, |s| {
            // The newest row that is not among the kept `keep`; 0 when every row is kept.
            let bound = s.int(
                "SELECT COALESCE(
                     (SELECT seq FROM events ORDER BY seq DESC LIMIT 1 OFFSET ?1),
                     0)",
                [i64::from(keep)],
            )?;
            Ok(s.exec(
                "DELETE FROM events WHERE at_ms < ?1 AND seq <= ?2",
                (ms(before), bound),
            )? as u64)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_and_read_since() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.head_seq().unwrap(), 0);
        let t = Timestamp::from_unix(1_795_165_200);
        let a = s
            .append_event(t, "app.updated", r#"{"type":"app.updated"}"#)
            .unwrap();
        let b = s.append_event(t.add_secs(1), "need.raised", "{}").unwrap();
        let c = s.append_event(t.add_secs(2), "bank.updated", "{}").unwrap();
        assert_eq!((a, b, c), (1, 2, 3));
        assert_eq!(s.head_seq().unwrap(), 3);
        let since = s.events_since(1, 100).unwrap();
        assert_eq!(since.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![2, 3]);
        assert_eq!(since[0].kind, "need.raised");
        assert_eq!(since[0].at, t.add_secs(1));
        assert_eq!(s.events_since(0, 1).unwrap().len(), 1);
        assert!(s.events_since(3, 10).unwrap().is_empty());
        assert!(s.events_since(u64::MAX, 10).unwrap().is_empty());
    }

    #[test]
    fn prune_keeps_the_newest_and_never_reuses_seq() {
        let s = Store::open_in_memory().unwrap();
        let t = Timestamp::from_unix(1_795_165_200);
        for i in 0..10 {
            s.append_event(t.add_secs(i), "app.updated", "{}").unwrap();
        }
        assert_eq!(s.oldest_seq().unwrap(), Some(1));
        // Older than t+5 is seq 1..=5, but keep the newest 7 (seq 4..=10): deletes 1..=3.
        assert_eq!(s.prune_events(t.add_secs(5), 7).unwrap(), 3);
        assert_eq!(s.oldest_seq().unwrap(), Some(4));
        assert_eq!(s.head_seq().unwrap(), 10);
        // A client at seq 1 missed 2 and 3; one at seq 3 missed nothing.
        assert!(s.missed_pruned(1).unwrap());
        assert!(!s.missed_pruned(3).unwrap());
        assert!(!s.missed_pruned(10).unwrap());
        // `events_since` with a pruned `since` returns what remains.
        let rest = s.events_since(0, 100).unwrap();
        assert_eq!(rest.first().map(|e| e.seq), Some(4));
        assert_eq!(rest.len(), 7);
        // Age bound: nothing is older than t, so nothing goes.
        assert_eq!(s.prune_events(t, 0).unwrap(), 0);
        // Prune everything: head stays, the next seq continues.
        assert_eq!(s.prune_events(t.add_secs(100), 0).unwrap(), 7);
        assert_eq!(s.oldest_seq().unwrap(), None);
        assert_eq!(s.head_seq().unwrap(), 10);
        assert!(s.missed_pruned(5).unwrap());
        assert!(!s.missed_pruned(10).unwrap());
        assert_eq!(s.append_event(t, "app.updated", "{}").unwrap(), 11);
        assert_eq!(s.events_since(5, 10).unwrap()[0].seq, 11);
        // Keeping more rows than exist deletes nothing.
        assert_eq!(s.prune_events(t.add_secs(100), 50).unwrap(), 0);
    }
}
