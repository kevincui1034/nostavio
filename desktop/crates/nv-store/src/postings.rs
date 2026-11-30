//! Postings from the feed and pasted links, the cached ranking behind `roles.list`, and the parsed
//! `Target` each application tailors from.

use nv_core::{Posting, PostingKey, RankedPosting, Target, Timestamp};

use crate::util::{enum_str, ms, to_json};
use crate::{Durability, Result, Store};

const RANKED_AT_KEY: &str = "ranking.updated_ms";

impl Store {
    /// Insert or replace a posting (keeps its rank columns).
    pub fn upsert_posting(&self, p: &Posting) -> Result<()> {
        self.exec(
            "INSERT INTO postings (key, portal, board, fetched_ms, json) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (key) DO UPDATE SET fetched_ms = excluded.fetched_ms, json = excluded.json",
            (
                p.key.to_string(),
                enum_str(&p.key.portal),
                &p.key.board,
                ms(p.fetched_at),
                to_json(p)?,
            ),
        )?;
        Ok(())
    }

    pub fn posting(&self, key: &PostingKey) -> Result<Option<Posting>> {
        self.doc(
            "SELECT json FROM postings WHERE key = ?1",
            [key.to_string()],
        )
    }

    /// Every stored posting, newest fetch first.
    pub fn postings(&self) -> Result<Vec<Posting>> {
        self.docs(
            "SELECT json FROM postings ORDER BY fetched_ms DESC, key",
            [],
        )
    }

    /// Replace the cached ranking with `ranked` (in order). Postings not listed drop out of it.
    /// Each ranked posting is upserted too. One transaction: readers never see a half-replaced ranking.
    pub fn set_ranking(&self, ranked: &[RankedPosting], at: Timestamp) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            s.exec(
                "UPDATE postings SET rank_position = NULL, rank_json = NULL WHERE rank_position IS NOT NULL",
                [],
            )?;
            for (i, r) in ranked.iter().enumerate() {
                s.upsert_posting(&r.posting)?;
                s.exec(
                    "UPDATE postings SET rank_position = ?2, rank_json = ?3 WHERE key = ?1",
                    (r.posting.key.to_string(), i as i64, to_json(r)?),
                )?;
            }
            s.kv_set(RANKED_AT_KEY, &ms(at).to_string())?;
            Ok(())
        })
    }

    /// One page of the cached ranking (`page` 0-based) and the total count.
    pub fn ranked_page(&self, page: u32, size: u32) -> Result<(Vec<RankedPosting>, u32)> {
        self.read_snapshot(|s| {
            let total = s.int(
                "SELECT count(*) FROM postings WHERE rank_position IS NOT NULL",
                [],
            )? as u32;
            let items = s.docs(
                "SELECT rank_json FROM postings WHERE rank_position IS NOT NULL
                 ORDER BY rank_position, key LIMIT ?1 OFFSET ?2",
                (size, i64::from(page) * i64::from(size)),
            )?;
            Ok((items, total))
        })
    }

    /// Round 3: the catalog was ranked at `at` (the sweep's and the ranking pass's mark, now that
    /// `roles.list` is served from `jobs` and `set_ranking` is no longer written).
    pub fn set_ranking_updated_at(&self, at: Timestamp) -> Result<()> {
        self.kv_set(RANKED_AT_KEY, &ms(at).to_string())
    }

    /// When the catalog (or, before round 3, `set_ranking`) was last ranked.
    pub fn ranking_updated_at(&self) -> Result<Option<Timestamp>> {
        Ok(self
            .kv_get(RANKED_AT_KEY)?
            .and_then(|v| v.parse::<i64>().ok())
            .map(Timestamp::from_unix_millis))
    }

    /// The parsed posting an application tailors from.
    pub fn target(&self, key: &PostingKey) -> Result<Option<Target>> {
        self.doc(
            "SELECT json FROM targets WHERE posting_key = ?1",
            [key.to_string()],
        )
    }

    /// Insert or replace the target for a posting.
    pub fn upsert_target(&self, key: &PostingKey, target: &Target) -> Result<()> {
        self.exec(
            "INSERT INTO targets (posting_key, json) VALUES (?1, ?2)
             ON CONFLICT (posting_key) DO UPDATE SET json = excluded.json",
            (key.to_string(), to_json(target)?),
        )?;
        Ok(())
    }

    /// One page of stored postings (newest fetch first, then by key) and the total.
    pub fn postings_page(&self, page: u32, size: u32) -> Result<(Vec<Posting>, u32)> {
        self.read_snapshot(|s| {
            let total = s.int("SELECT count(*) FROM postings", [])? as u32;
            let items = s.docs(
                "SELECT json FROM postings ORDER BY fetched_ms DESC, key LIMIT ?1 OFFSET ?2",
                (size, i64::from(page) * i64::from(size)),
            )?;
            Ok((items, total))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::Portal;

    fn posting(id: &str, fetched: i64) -> Posting {
        Posting {
            key: PostingKey::new(Portal::Greenhouse, "acme", id),
            company: "Acme".into(),
            role: format!("Role {id}"),
            fetched_at: Timestamp::from_unix(fetched),
            ..Posting::default()
        }
    }

    #[test]
    fn targets_round_trip() {
        let s = Store::open_in_memory().unwrap();
        let key = PostingKey::new(Portal::Lever, "fernway", "abc-123");
        assert_eq!(s.target(&key).unwrap(), None);
        let mut t = Target {
            id: "fernway-platform".into(),
            company: "Fernway".into(),
            role: "Platform Engineer".into(),
            posting: Some(key.clone()),
            must_haves: vec!["Rust".into()],
            ..Target::default()
        };
        s.upsert_target(&key, &t).unwrap();
        assert_eq!(s.target(&key).unwrap(), Some(t.clone()));
        t.keywords = vec!["Kubernetes".into()];
        s.upsert_target(&key, &t).unwrap();
        assert_eq!(s.target(&key).unwrap(), Some(t));
    }

    #[test]
    fn ranking_and_posting_pages() {
        let s = Store::open_in_memory().unwrap();
        for (i, id) in ["p1", "p2", "p3"].iter().enumerate() {
            s.upsert_posting(&posting(id, 100 + i as i64)).unwrap();
        }
        s.upsert_posting(&posting("p0", 102)).unwrap();
        let (page, total) = s.postings_page(0, 2).unwrap();
        assert_eq!(total, 4);
        // p0 and p3 share a fetch time: key order breaks the tie.
        let ids: Vec<_> = page.iter().map(|p| p.key.id.as_str()).collect();
        assert_eq!(ids, ["p0", "p3"]);
        assert_eq!(s.postings().unwrap().len(), 4);
    }
}
