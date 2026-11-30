//! Terminal sessions and their scrollback, so sessions survive the window closing and a client
//! can reattach. Scrollback is raw PTY bytes in numbered chunks; reading and trimming work in
//! bytes and may cut through an escape sequence or a UTF-8 character at the start (the screen
//! model on the host resynchronises).

use nv_core::Timestamp;

use crate::util::{is_foreign_key, ms, not_found};
use crate::{Durability, Result, Store};

/// A terminal session's stored metadata. Times are stored at millisecond precision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermSessionRow {
    pub id: String,
    pub title: String,
    pub cols: u16,
    pub rows: u16,
    pub created: Timestamp,
    pub closed: Option<Timestamp>,
    /// The shell's exit code, once it ended on this host (`None`: open, or unknown).
    pub exit_code: Option<i32>,
}

impl Store {
    /// Insert, or update title, size, `closed` and the exit code (the creation time is kept).
    pub fn upsert_term_session(&self, row: &TermSessionRow) -> Result<()> {
        self.exec(
            "INSERT INTO term_sessions (id, title, cols, rows, created_ms, closed_ms, exit_code)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (id) DO UPDATE SET title = excluded.title, cols = excluded.cols,
                 rows = excluded.rows, closed_ms = excluded.closed_ms,
                 exit_code = excluded.exit_code",
            (
                &row.id,
                &row.title,
                row.cols,
                row.rows,
                ms(row.created),
                row.closed.map(ms),
                row.exit_code,
            ),
        )?;
        Ok(())
    }

    /// Open sessions first, then closed, newest first, then by id.
    pub fn term_sessions(&self) -> Result<Vec<TermSessionRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, cols, rows, created_ms, closed_ms, exit_code FROM term_sessions
             ORDER BY closed_ms IS NOT NULL, created_ms DESC, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(TermSessionRow {
                id: r.get(0)?,
                title: r.get(1)?,
                cols: r.get(2)?,
                rows: r.get(3)?,
                created: Timestamp::from_unix_millis(r.get(4)?),
                closed: r.get::<_, Option<i64>>(5)?.map(Timestamp::from_unix_millis),
                exit_code: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Delete a session and its scrollback. `NotFound` when absent.
    pub fn remove_term_session(&self, id: &str) -> Result<()> {
        if self.exec("DELETE FROM term_sessions WHERE id = ?1", [id])? == 0 {
            return Err(not_found("terminal session", id));
        }
        Ok(())
    }

    /// Append one output chunk. Empty data is ignored. `NotFound` when the session does not
    /// exist.
    pub fn append_scrollback(&self, session_id: &str, at: Timestamp, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        self.exec(
            "INSERT INTO term_scrollback (session_id, chunk, at_ms, data)
             VALUES (?1,
                     (SELECT COALESCE(MAX(chunk), -1) + 1 FROM term_scrollback WHERE session_id = ?1),
                     ?2, ?3)",
            (session_id, ms(at), data),
        )
        .map_err(|e| {
            if is_foreign_key(&e) {
                not_found("terminal session", session_id)
            } else {
                e
            }
        })?;
        Ok(())
    }

    /// The newest `max_bytes` of scrollback, oldest first.
    pub fn scrollback(&self, session_id: &str, max_bytes: usize) -> Result<Vec<u8>> {
        if max_bytes == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT data FROM term_scrollback WHERE session_id = ?1 ORDER BY chunk DESC",
        )?;
        let mut rows = stmt.query([session_id])?;
        let mut newest_first: Vec<Vec<u8>> = Vec::new();
        let mut total = 0usize;
        while let Some(row) = rows.next()? {
            let chunk: Vec<u8> = row.get(0)?;
            total += chunk.len();
            newest_first.push(chunk);
            if total >= max_bytes {
                break;
            }
        }
        let mut out = Vec::with_capacity(total.min(max_bytes));
        for chunk in newest_first.iter().rev() {
            out.extend_from_slice(chunk);
        }
        let cut = out.len().saturating_sub(max_bytes);
        out.drain(..cut);
        Ok(out)
    }

    /// Keep only the newest `max_bytes` per session (the oldest kept chunk is cut to fit).
    pub fn trim_scrollback(&self, session_id: &str, max_bytes: usize) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            if max_bytes == 0 {
                s.exec(
                    "DELETE FROM term_scrollback WHERE session_id = ?1",
                    [session_id],
                )?;
                return Ok(());
            }
            let max = i64::try_from(max_bytes).unwrap_or(i64::MAX);
            // The oldest chunk needed to hold `max` bytes, and the byte count from it to the end.
            let boundary: Option<(i64, i64)> = {
                let mut stmt = s.conn.prepare_cached(
                    "SELECT chunk, acc FROM (
                         SELECT chunk, SUM(length(data)) OVER (ORDER BY chunk DESC
                                ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) AS acc
                         FROM term_scrollback WHERE session_id = ?1)
                     WHERE acc >= ?2 ORDER BY chunk DESC LIMIT 1",
                )?;
                let mut rows = stmt.query((session_id, max))?;
                match rows.next()? {
                    Some(r) => Some((r.get(0)?, r.get(1)?)),
                    None => None,
                }
            };
            let Some((chunk, acc)) = boundary else {
                return Ok(()); // already within the limit
            };
            s.exec(
                "DELETE FROM term_scrollback WHERE session_id = ?1 AND chunk < ?2",
                (session_id, chunk),
            )?;
            if acc > max {
                // Drop the first `acc - max` bytes of the boundary chunk (substr is 1-based).
                s.exec(
                    "UPDATE term_scrollback SET data = substr(data, ?3 + 1)
                     WHERE session_id = ?1 AND chunk = ?2",
                    (session_id, chunk, acc - max),
                )?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoreError;

    fn session(id: &str, created: i64, closed: Option<i64>) -> TermSessionRow {
        TermSessionRow {
            id: id.into(),
            title: "PowerShell".into(),
            cols: 120,
            rows: 30,
            created: Timestamp::from_unix(created),
            closed: closed.map(Timestamp::from_unix),
            exit_code: None,
        }
    }

    #[test]
    fn the_exit_code_is_kept() {
        let s = Store::open_in_memory().unwrap();
        s.upsert_term_session(&session("a", 10, None)).unwrap();
        assert_eq!(s.term_sessions().unwrap()[0].exit_code, None);
        let mut a = session("a", 10, Some(20));
        a.exit_code = Some(3);
        s.upsert_term_session(&a).unwrap();
        assert_eq!(s.term_sessions().unwrap()[0].exit_code, Some(3));
    }

    #[test]
    fn sessions_order_and_update() {
        let s = Store::open_in_memory().unwrap();
        s.upsert_term_session(&session("a", 10, Some(20))).unwrap();
        s.upsert_term_session(&session("b", 5, None)).unwrap();
        s.upsert_term_session(&session("c", 30, None)).unwrap();
        let ids: Vec<_> = s
            .term_sessions()
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, ["c", "b", "a"]);
        let mut b = session("b", 999, Some(40));
        b.cols = 80;
        s.upsert_term_session(&b).unwrap();
        let rows = s.term_sessions().unwrap();
        let stored = rows.iter().find(|r| r.id == "b").unwrap();
        assert_eq!(stored.cols, 80);
        assert_eq!(
            stored.created,
            Timestamp::from_unix(5),
            "creation time is kept"
        );
        assert_eq!(stored.closed, Some(Timestamp::from_unix(40)));
        assert_eq!(rows[0].id, "c");
        s.append_scrollback("b", Timestamp::from_unix(41), b"x")
            .unwrap();
        s.remove_term_session("b").unwrap();
        assert_eq!(s.term_sessions().unwrap().len(), 2);
        assert!(matches!(
            s.remove_term_session("b"),
            Err(StoreError::NotFound { .. })
        ));
        let left: i64 = s.int("SELECT count(*) FROM term_scrollback", []).unwrap();
        assert_eq!(left, 0, "scrollback goes with its session");
    }

    #[test]
    fn scrollback_append_read_trim() {
        let s = Store::open_in_memory().unwrap();
        s.upsert_term_session(&session("t", 1, None)).unwrap();
        let at = Timestamp::from_unix(2);
        for part in [&b"hello "[..], b"", b"world", b"\r\n", b"PS> "] {
            s.append_scrollback("t", at, part).unwrap();
        }
        let all = b"hello world\r\nPS> ";
        assert_eq!(s.scrollback("t", 1_000).unwrap(), all);
        assert_eq!(s.scrollback("t", 4).unwrap(), b"PS> ");
        assert_eq!(s.scrollback("t", 9).unwrap(), b"rld\r\nPS> ");
        assert!(s.scrollback("t", 0).unwrap().is_empty());
        assert!(s.scrollback("none", 10).unwrap().is_empty());

        s.trim_scrollback("t", 100).unwrap();
        assert_eq!(s.scrollback("t", 1_000).unwrap(), all);
        s.trim_scrollback("t", 9).unwrap();
        assert_eq!(s.scrollback("t", 1_000).unwrap(), b"rld\r\nPS> ");
        let chunks: i64 = s
            .int(
                "SELECT count(*) FROM term_scrollback WHERE session_id = 't'",
                [],
            )
            .unwrap();
        assert_eq!(chunks, 3);
        // Appending after a trim continues the chunk order.
        s.append_scrollback("t", at, b"dir").unwrap();
        assert_eq!(s.scrollback("t", 1_000).unwrap(), b"rld\r\nPS> dir");
        s.trim_scrollback("t", 3).unwrap();
        assert_eq!(s.scrollback("t", 1_000).unwrap(), b"dir");
        s.trim_scrollback("t", 0).unwrap();
        assert!(s.scrollback("t", 1_000).unwrap().is_empty());
        assert!(matches!(
            s.append_scrollback("none", at, b"x"),
            Err(StoreError::NotFound { .. })
        ));
    }
}
