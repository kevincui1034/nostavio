//! The usage ledger: one row per Claude Code result. Implemented.

use nv_core::{StepUsage, TailorStep, Timestamp, Usage, UsageSummary};

use crate::util::ms;
use crate::{Result, Store};

impl Store {
    /// Record one step's usage. `application_id: None` for work outside an application
    /// (résumé import, repository summary).
    pub fn record_usage(
        &self,
        application_id: Option<&str>,
        step: &str,
        at: Timestamp,
        usage: StepUsage,
        cost_usd: Option<f64>,
    ) -> Result<()> {
        self.exec(
            "INSERT INTO usage (application_id, step, at_ms, input, output, cache_read, cache_write, turns, cost_usd)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            (
                application_id,
                step,
                ms(at),
                usage.input as i64,
                usage.output as i64,
                usage.cache_read as i64,
                usage.cache_write as i64,
                usage.turns,
                cost_usd,
            ),
        )?;
        Ok(())
    }

    /// Totals since `since`, plus the two beta numbers over applications created since then.
    pub fn usage_summary(
        &self,
        since: Timestamp,
        budget_tokens: Option<u64>,
    ) -> Result<UsageSummary> {
        let mut total = Usage::default();
        let mut stmt = self.conn.prepare_cached(
            "SELECT step, input, output, cache_read, cache_write, turns, cost_usd FROM usage WHERE at_ms >= ?1",
        )?;
        let rows = stmt.query_map([ms(since)], |r| {
            Ok((
                r.get::<_, String>(0)?,
                StepUsage {
                    input: r.get::<_, i64>(1)? as u64,
                    output: r.get::<_, i64>(2)? as u64,
                    cache_read: r.get::<_, i64>(3)? as u64,
                    cache_write: r.get::<_, i64>(4)? as u64,
                    turns: r.get(5)?,
                },
                r.get::<_, Option<f64>>(6)?,
            ))
        })?;
        for row in rows {
            let (step, u, cost) = row?;
            total.add(&step, u, cost);
        }

        // Per-application token totals for the median, over applications with a résumé.
        let (apps, _) = self.applications_page(&[], 0, u32::MAX)?;
        let apps: Vec<_> = apps.into_iter().filter(|a| a.created >= since).collect();
        let mut per_app: Vec<u64> = Vec::new();
        let mut stmt = self.conn.prepare_cached(
            "SELECT COALESCE(SUM(input + output + cache_read + cache_write), 0) FROM usage WHERE application_id = ?1",
        )?;
        for a in apps.iter().filter(|a| a.version_id.is_some()) {
            let t: i64 = stmt.query_row([&a.id], |r| r.get(0))?;
            per_app.push(t as u64);
        }
        per_app.sort_unstable();
        Ok(UsageSummary {
            since,
            total,
            applications: apps.len() as u32,
            no_ai_applications: apps
                .iter()
                .filter(|a| {
                    matches!(
                        a.tailor_step,
                        Some(TailorStep::Reuse | TailorStep::Assemble)
                    )
                })
                .count() as u32,
            median_tokens_per_application: per_app.get(per_app.len() / 2).copied().unwrap_or(0),
            budget_tokens,
        })
    }
}
