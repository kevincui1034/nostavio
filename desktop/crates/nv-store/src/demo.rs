//! Fill a database from `nv_core::demo::workspace()` (feature `demo`). Implemented.

use nv_core::JobMarkAction;
use nv_core::demo::DemoWorkspace;
use nv_core::rank::JobScore;

use crate::{JobWrite, Result, Store};

/// `kv` key set to `1` in a seeded database.
pub const DEMO_KV_KEY: &str = "demo";

impl Store {
    /// Write the whole demo workspace in one transaction. Meant for a fresh database.
    pub fn seed_demo(&mut self, ws: &DemoWorkspace) -> Result<()> {
        self.transaction(|s| {
            let now = ws.now;
            s.set_settings(&ws.settings, now)?;
            s.set_identity(&ws.view.identity, now)?;
            s.set_profile(&ws.view.profile, now)?;
            s.set_voice(&ws.view.voice, now)?;
            for n in &ws.view.notes {
                s.upsert_note(n, now)?;
            }
            s.set_bank(&ws.view.bank)?;
            for sk in &ws.view.skills {
                s.upsert_skill(sk)?;
            }
            for a in &ws.view.library {
                s.upsert_answer(a)?;
            }
            for v in &ws.versions {
                s.upsert_version(v)?;
            }
            for r in &ws.repos {
                s.upsert_repo(r)?;
            }
            for p in &ws.postings {
                s.upsert_posting(p)?;
            }
            s.set_ranking(&ws.ranked, ws.feed_updated)?;
            for a in &ws.applications {
                s.upsert_application(a)?;
                // The needs log mirrors the application's open needs.
                for n in &a.needs {
                    s.record_need(&a.id, n)?;
                }
                let steps: Vec<_> = a.usage.by_step.iter().collect();
                for (i, (step, u)) in steps.iter().enumerate() {
                    // The application's whole cost rides on its last row.
                    let cost = if i + 1 == steps.len() {
                        a.usage.cost_usd
                    } else {
                        None
                    };
                    s.record_usage(Some(&a.id), step, a.updated, **u, cost)?;
                }
            }
            for g in &ws.grants {
                s.upsert_grant(g)?;
            }
            for d in &ws.devices {
                s.upsert_device(d)?;
            }
            for r in &ws.view.resume_imports {
                s.add_resume_import(r)?;
            }
            // Round 3: the jobs catalog, boards and companies, marks, tracking, snapshots,
            // portal notes and sessions.
            for p in &ws.catalog {
                s.upsert_posting(p)?;
            }
            for c in &ws.companies {
                s.upsert_company(c)?;
            }
            for b in &ws.boards {
                s.upsert_board(b)?;
            }
            let mut scores = Vec::new();
            for j in &ws.jobs {
                let Some(p) = ws.posting(&j.card.key) else {
                    continue;
                };
                s.upsert_job(&JobWrite {
                    posting: p,
                    facts: &j.facts,
                    company_id: &j.card.company_id,
                    content_hash: &j.content_hash,
                    seen: j.first_seen,
                })?;
                s.set_job_closed(&j.card.key, j.closed)?;
                scores.push(JobScore {
                    key: j.card.key.clone(),
                    fit: j.card.fit,
                    score: j.card.score,
                    reasons: j.card.reasons.clone(),
                    breakdown: j.breakdown.clone(),
                    overlap: j.overlap.clone(),
                    hard_rule: j.card.hard_rule,
                    hard_note: j.card.hard_note.clone(),
                    dup_of: j.dup_of.clone(),
                });
            }
            let sig = nv_core::rank::rank_sig(&ws.settings.preferences, &ws.view.skills);
            s.set_scores(&scores, &sig)?;
            for m in &ws.marks {
                for (when, action) in [
                    (m.viewed, JobMarkAction::Viewed),
                    (m.saved, JobMarkAction::Save),
                    (m.hidden, JobMarkAction::Hide),
                ] {
                    if let Some(at) = when {
                        s.set_mark(&m.key, action, at)?;
                    }
                }
            }
            s.set_jobs_seen(ws.jobs_seen)?;
            for t in &ws.tracking {
                s.upsert_tracking(t, now)?;
            }
            for snap in &ws.snapshots {
                s.upsert_snapshot(snap)?;
            }
            for n in &ws.portal_notes {
                s.upsert_portal_note(n)?;
            }
            for x in &ws.sessions {
                s.upsert_session(x)?;
            }
            // Round 5: past applications and two chats with their items.
            s.add_history(&ws.history)?;
            for c in &ws.chats {
                s.upsert_chat(&c.chat)?;
                s.upsert_chat_items(&c.items)?;
            }
            s.kv_set(DEMO_KV_KEY, "1")?;
            Ok(())
        })
    }

    /// The database was filled by `seed_demo`.
    pub fn is_demo(&self) -> Result<bool> {
        Ok(self.kv_get(DEMO_KV_KEY)?.as_deref() == Some("1"))
    }
}
