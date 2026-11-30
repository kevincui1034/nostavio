//! Boards the feed reads and the companies behind them (round 3, §2.2, §5.5): sweep health per
//! board, each company's domain and its cached icon.
//!
//! Company ids are [`Store::company_id`] of the display name (`nv_core::jd::slug`, the same id the
//! catalog writes into `jobs.company_id`), so a board, its jobs and its icon meet on one row.
//!
//! Owner: B (boards, icons, tracking). Signatures are final.

use nv_core::{
    BoardRef, BoardSource, BoardStatus, CompanyInfo, DomainSource, IconState, Portal, Timestamp,
};
use rusqlite::{OptionalExtension, Row};

use crate::util::{enum_str, ms, not_found};
use crate::{Durability, Result, Store};

/// How one board's sweep went (`Store::record_sweep`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SweepOutcome {
    Ok {
        open: u32,
    },
    /// One line, no personal data.
    Failed {
        error: String,
    },
}

/// A company's cached icon (`companies.icon_*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconRecord {
    /// Relative to the data folder: `icons/{sha256(domain)[..16]}.png`.
    pub file: String,
    pub etag: String,
    pub fetched: Timestamp,
}

/// An icon older than this is fetched again.
const ICON_REFRESH_SECS: i64 = 90 * 86_400;

/// Longest sweep error kept (one line).
const MAX_ERROR_CHARS: usize = 200;

fn ts(v: Option<i64>) -> Option<Timestamp> {
    v.map(Timestamp::from_unix_millis)
}

fn parse_enum<T: serde::de::DeserializeOwned>(s: Option<String>) -> Option<T> {
    s.and_then(|s| serde_json::from_value(serde_json::Value::String(s)).ok())
}

/// A domain as stored: trimmed, lower case, no trailing dot; `None` when empty.
fn clean_domain(d: Option<&str>) -> Option<String> {
    let d = d?.trim().trim_end_matches('.').to_ascii_lowercase();
    (!d.is_empty()).then_some(d)
}

const BOARD_COLUMNS: &str = "b.portal, b.board, b.company_id, b.company, c.domain, b.source,
    b.added_ms, b.last_sweep_ms, b.last_ok_ms, b.last_error, b.last_error_ms, b.open_count,
    b.failures";

fn row_to_board(r: &Row<'_>) -> rusqlite::Result<BoardStatus> {
    Ok(BoardStatus {
        portal: parse_enum(r.get(0)?).unwrap_or_default(),
        board: r.get(1)?,
        company_id: r.get(2)?,
        company: r.get(3)?,
        domain: r.get(4)?,
        source: parse_enum(r.get(5)?).unwrap_or_default(),
        added: Timestamp::from_unix_millis(r.get(6)?),
        last_sweep: ts(r.get(7)?),
        last_ok: ts(r.get(8)?),
        last_error: r.get(9)?,
        last_error_at: ts(r.get(10)?),
        open_count: r.get::<_, i64>(11)?.max(0) as u32,
        failures: r.get::<_, i64>(12)?.max(0) as u32,
    })
}

const COMPANY_COLUMNS: &str = "id, name, domain, domain_source, icon_state, icon_etag";

fn row_to_company(r: &Row<'_>) -> rusqlite::Result<CompanyInfo> {
    Ok(CompanyInfo {
        id: r.get(0)?,
        name: r.get(1)?,
        domain: r.get(2)?,
        domain_source: parse_enum(r.get(3)?),
        icon_state: parse_enum(r.get(4)?).unwrap_or_default(),
        icon_etag: r.get(5)?,
    })
}

impl Store {
    /// The company id of a display name: `nv_core::jd::slug` (`Northcove Health` ->
    /// `northcove-health`), the id the catalog gives the company's jobs. A name with no letters
    /// or digits falls back to the board slug.
    pub fn company_id(company: &str, board: &str) -> String {
        let id = nv_core::jd::slug(company);
        if id.is_empty() {
            nv_core::jd::slug(board)
        } else {
            id
        }
    }

    /// Every board, by company then board.
    pub fn boards(&self) -> Result<Vec<BoardStatus>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {BOARD_COLUMNS} FROM boards b LEFT JOIN companies c ON c.id = b.company_id
             ORDER BY b.company COLLATE NOCASE, b.portal, b.board"
        ))?;
        let rows = stmt.query_map([], row_to_board)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn board(&self, portal: Portal, board: &str) -> Result<Option<BoardStatus>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {BOARD_COLUMNS} FROM boards b LEFT JOIN companies c ON c.id = b.company_id
                 WHERE b.portal = ?1 AND b.board = ?2"
            ))?
            .query_row((enum_str(&portal), board), row_to_board)
            .optional()?)
    }

    /// Insert or replace a board row (its company's domain lives on the company row).
    pub fn upsert_board(&self, b: &BoardStatus) -> Result<()> {
        self.exec(
            "INSERT INTO boards (portal, board, company_id, company, source, added_ms, last_sweep_ms,
                last_ok_ms, last_error, last_error_ms, open_count, failures)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT (portal, board) DO UPDATE SET company_id = excluded.company_id,
                company = excluded.company, source = excluded.source,
                last_sweep_ms = excluded.last_sweep_ms, last_ok_ms = excluded.last_ok_ms,
                last_error = excluded.last_error, last_error_ms = excluded.last_error_ms,
                open_count = excluded.open_count, failures = excluded.failures",
            rusqlite::params![
                enum_str(&b.portal),
                b.board,
                b.company_id,
                b.company,
                enum_str(&b.source),
                ms(b.added),
                b.last_sweep.map(ms),
                b.last_ok.map(ms),
                b.last_error,
                b.last_error_at.map(ms),
                b.open_count,
                b.failures,
            ],
        )?;
        Ok(())
    }

    /// Add boards that are not in the table yet (the starter list or `Settings::boards`, once),
    /// creating their companies. Returns how many were added. Owner: B.
    ///
    /// A company that exists keeps its name and domain; one with no domain takes the board's.
    pub fn seed_boards(
        &self,
        boards: &[BoardRef],
        source: BoardSource,
        now: Timestamp,
    ) -> Result<u32> {
        let domain_source = match source {
            BoardSource::User => DomainSource::User,
            BoardSource::Starter | BoardSource::Settings | BoardSource::Link => {
                DomainSource::Starter
            }
        };
        self.atomic(Durability::Normal, |s| {
            let mut added = 0;
            for b in boards {
                let slug = b.board.trim();
                if slug.is_empty() || s.board(b.portal, slug)?.is_some() {
                    continue;
                }
                let name = if b.company.trim().is_empty() {
                    slug.to_string()
                } else {
                    b.company.trim().to_string()
                };
                let id = Store::company_id(&name, slug);
                let domain = clean_domain(b.domain.as_deref());
                match s.company(&id)? {
                    None => s.upsert_company(&CompanyInfo {
                        id: id.clone(),
                        name: name.clone(),
                        domain_source: domain.as_ref().map(|_| domain_source),
                        domain,
                        icon_state: IconState::None,
                        icon_etag: None,
                    })?,
                    Some(c) if c.domain.is_none() && domain.is_some() => {
                        s.exec(
                            "UPDATE companies SET domain = ?2, domain_source = ?3 WHERE id = ?1",
                            rusqlite::params![id, domain, enum_str(&domain_source)],
                        )?;
                    }
                    Some(_) => {}
                }
                s.upsert_board(&BoardStatus {
                    portal: b.portal,
                    board: slug.to_string(),
                    company_id: id,
                    company: name,
                    domain: None,
                    source,
                    added: now,
                    ..BoardStatus::default()
                })?;
                added += 1;
            }
            Ok(added)
        })
    }

    /// Remove a board (its postings stay until they close and are pruned). Owner: B.
    ///
    /// The company row stays (its jobs and icon still name it); applications, saved marks and
    /// postings are never touched. `NotFound` when there is no such board.
    pub fn remove_board(&self, portal: Portal, board: &str) -> Result<()> {
        let n = self.exec(
            "DELETE FROM boards WHERE portal = ?1 AND board = ?2",
            (enum_str(&portal), board),
        )?;
        if n == 0 {
            return Err(not_found("board", &format!("{portal}:{board}")));
        }
        Ok(())
    }

    /// A removed board's open jobs are closed now (`closed_ms = at`); the catalog prunes them on
    /// its normal schedule, never one with an application or a saved mark. Returns how many.
    pub fn close_board_jobs(&self, portal: Portal, board: &str, at: Timestamp) -> Result<u32> {
        let n = self.exec(
            "UPDATE jobs SET closed_ms = ?3
             WHERE portal = ?1 AND board = ?2 AND closed_ms IS NULL",
            rusqlite::params![enum_str(&portal), board, ms(at)],
        )?;
        Ok(n as u32)
    }

    /// The apply links of up to `limit` of a board's stored postings, most recently fetched
    /// first (empty strings for postings without one), to find the employer's own site.
    pub fn board_apply_links(
        &self,
        portal: Portal,
        board: &str,
        limit: u32,
    ) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT COALESCE(json_extract(json, '$.applyUrl'), '') FROM postings
             WHERE portal = ?1 AND board = ?2 ORDER BY fetched_ms DESC, key LIMIT ?3",
        )?;
        let rows = stmt.query_map(rusqlite::params![enum_str(&portal), board, limit], |r| {
            r.get::<_, String>(0)
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Record one board's sweep: `last_sweep`, and `last_ok` + `open_count` (failures reset) or
    /// `last_error` + `failures + 1`. Owner: B.
    ///
    /// A board no longer in the table (removed during the sweep) is left alone.
    pub fn record_sweep(
        &self,
        portal: Portal,
        board: &str,
        outcome: &SweepOutcome,
        at: Timestamp,
    ) -> Result<()> {
        match outcome {
            SweepOutcome::Ok { open } => self.exec(
                "UPDATE boards SET last_sweep_ms = ?3, last_ok_ms = ?3, open_count = ?4,
                    failures = 0, last_error = NULL, last_error_ms = NULL
                 WHERE portal = ?1 AND board = ?2",
                rusqlite::params![enum_str(&portal), board, ms(at), open],
            )?,
            SweepOutcome::Failed { error } => {
                let line: String = error
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(MAX_ERROR_CHARS)
                    .collect();
                self.exec(
                    "UPDATE boards SET last_sweep_ms = ?3, last_error = ?4, last_error_ms = ?3,
                        failures = failures + 1
                     WHERE portal = ?1 AND board = ?2",
                    rusqlite::params![enum_str(&portal), board, ms(at), line],
                )?
            }
        };
        Ok(())
    }

    /// Every company, by name.
    pub fn companies(&self) -> Result<Vec<CompanyInfo>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COMPANY_COLUMNS} FROM companies ORDER BY name COLLATE NOCASE, id"
        ))?;
        let rows = stmt.query_map([], row_to_company)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn company(&self, id: &str) -> Result<Option<CompanyInfo>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {COMPANY_COLUMNS} FROM companies WHERE id = ?1"
            ))?
            .query_row([id], row_to_company)
            .optional()?)
    }

    /// Insert or replace a company's name, domain and icon state (not its icon file fields).
    pub fn upsert_company(&self, c: &CompanyInfo) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            s.exec(
                "INSERT INTO companies (id, name, domain, domain_source, icon_state, icon_etag)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (id) DO UPDATE SET name = excluded.name, domain = excluded.domain,
                    domain_source = excluded.domain_source, icon_state = excluded.icon_state,
                    icon_etag = excluded.icon_etag",
                rusqlite::params![
                    c.id,
                    c.name,
                    c.domain,
                    c.domain_source.map(|d| enum_str(&d)),
                    enum_str(&c.icon_state),
                    c.icon_etag,
                ],
            )?;
            Ok(())
        })
    }

    /// Set a company's domain (the user on the host PC, or the board's own data). A new domain
    /// resets the icon (`IconState::None`, file and etag cleared). Owner: B.
    ///
    /// The same domain again keeps a cached icon but forgets past failures (and a refusal), so
    /// the next round fetches it. `NotFound` when there is no such company.
    pub fn set_company_domain(
        &self,
        id: &str,
        domain: Option<&str>,
        source: DomainSource,
    ) -> Result<CompanyInfo> {
        let domain = clean_domain(domain);
        self.atomic(Durability::Normal, |s| {
            let before = s.company(id)?.ok_or_else(|| not_found("company", id))?;
            if before.domain == domain {
                s.exec(
                    "UPDATE companies SET domain_source = ?2, icon_retry_ms = NULL,
                        icon_failures = 0,
                        icon_state = CASE WHEN icon_file IS NOT NULL THEN 'ready' ELSE 'none' END
                     WHERE id = ?1",
                    rusqlite::params![id, domain.as_ref().map(|_| enum_str(&source))],
                )?;
            } else {
                s.exec(
                    "UPDATE companies SET domain = ?2, domain_source = ?3, icon_state = 'none',
                        icon_file = NULL, icon_etag = NULL, icon_fetched_ms = NULL,
                        icon_retry_ms = NULL, icon_failures = 0
                     WHERE id = ?1",
                    rusqlite::params![id, domain, domain.as_ref().map(|_| enum_str(&source))],
                )?;
            }
            s.company(id)?.ok_or_else(|| not_found("company", id))
        })
    }

    /// The cached icon's file and etag. Owner: B.
    pub fn icon(&self, company_id: &str) -> Result<Option<IconRecord>> {
        let row = self
            .conn
            .prepare_cached(
                "SELECT icon_file, icon_etag, icon_fetched_ms FROM companies
                 WHERE id = ?1 AND icon_file IS NOT NULL AND icon_etag IS NOT NULL",
            )?
            .query_row([company_id], |r| {
                Ok(IconRecord {
                    file: r.get(0)?,
                    etag: r.get(1)?,
                    fetched: Timestamp::from_unix_millis(r.get::<_, Option<i64>>(2)?.unwrap_or(0)),
                })
            })
            .optional()?;
        Ok(row)
    }

    /// Store a fetched icon (`IconState::Ready`, failures reset). Owner: B.
    pub fn set_icon(&self, company_id: &str, icon: &IconRecord) -> Result<()> {
        let n = self.exec(
            "UPDATE companies SET icon_state = 'ready', icon_file = ?2, icon_etag = ?3,
                icon_fetched_ms = ?4, icon_retry_ms = NULL, icon_failures = 0
             WHERE id = ?1",
            rusqlite::params![company_id, icon.file, icon.etag, ms(icon.fetched)],
        )?;
        if n == 0 {
            return Err(not_found("company", company_id));
        }
        Ok(())
    }

    /// Record a failed fetch: `failures + 1`, not again before `retry_at` (7 days, then 30
    /// after three). `refused` marks the domain `IconState::Refused`. Owner: B.
    ///
    /// A company with an icon already cached keeps it (and stays `Ready`) unless refused.
    pub fn icon_failed(&self, company_id: &str, retry_at: Timestamp, refused: bool) -> Result<()> {
        let n = self.exec(
            "UPDATE companies SET icon_failures = icon_failures + 1, icon_retry_ms = ?2,
                icon_state = CASE WHEN ?3 THEN 'refused'
                                  WHEN icon_file IS NOT NULL THEN 'ready'
                                  ELSE 'failed' END
             WHERE id = ?1",
            rusqlite::params![company_id, ms(retry_at), refused],
        )?;
        if n == 0 {
            return Err(not_found("company", company_id));
        }
        Ok(())
    }

    /// Failed fetches in a row (the retry schedule: 7 days, then 30 after three).
    pub fn icon_failures(&self, company_id: &str) -> Result<u32> {
        let n = self
            .conn
            .prepare_cached("SELECT icon_failures FROM companies WHERE id = ?1")?
            .query_row([company_id], |r| r.get::<_, i64>(0))
            .optional()?
            .ok_or_else(|| not_found("company", company_id))?;
        Ok(n.max(0) as u32)
    }

    /// Companies whose icon is due (a domain, no icon or one older than 90 days, past
    /// `icon_retry_ms`), at most `limit`. Owner: B.
    ///
    /// Never a refused domain. Never-fetched companies first, then the oldest icons.
    pub fn icons_due(&self, now: Timestamp, limit: u32) -> Result<Vec<CompanyInfo>> {
        let stale = ms(now.add_secs(-ICON_REFRESH_SECS));
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COMPANY_COLUMNS} FROM companies
             WHERE domain IS NOT NULL AND domain <> '' AND icon_state <> 'refused'
               AND (icon_retry_ms IS NULL OR icon_retry_ms <= ?1)
               AND (icon_file IS NULL OR icon_fetched_ms IS NULL OR icon_fetched_ms <= ?2)
             ORDER BY icon_fetched_ms IS NOT NULL, icon_fetched_ms, id
             LIMIT ?3"
        ))?;
        let rows = stmt.query_map(rusqlite::params![ms(now), stale, limit], row_to_company)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::IconState;

    #[test]
    fn boards_and_companies_round_trip() {
        let s = Store::open_in_memory().unwrap();
        let c = CompanyInfo {
            id: "fernway".into(),
            name: "Fernway".into(),
            domain: Some("fernway.example".into()),
            domain_source: Some(DomainSource::Starter),
            icon_state: IconState::None,
            icon_etag: None,
        };
        s.upsert_company(&c).unwrap();
        let b = BoardStatus {
            portal: Portal::Greenhouse,
            board: "fernway".into(),
            company_id: "fernway".into(),
            company: "Fernway".into(),
            domain: Some("fernway.example".into()),
            source: BoardSource::Settings,
            added: Timestamp::from_unix(10),
            last_sweep: Some(Timestamp::from_unix(20)),
            last_ok: Some(Timestamp::from_unix(20)),
            last_error: None,
            last_error_at: None,
            open_count: 7,
            failures: 0,
        };
        s.upsert_board(&b).unwrap();
        assert_eq!(s.boards().unwrap(), vec![b.clone()]);
        assert_eq!(s.board(Portal::Greenhouse, "fernway").unwrap(), Some(b));
        assert_eq!(s.board(Portal::Lever, "fernway").unwrap(), None);
        assert_eq!(s.companies().unwrap(), vec![c.clone()]);
        assert_eq!(s.company("fernway").unwrap(), Some(c));
    }
}
