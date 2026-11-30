//! Pacing (`Settings::pacing`) and site-specific backoff. Pure: the history and `now` are passed
//! in; the host keeps both in the store's key-value table ([`PACING_KEY`], [`BACKOFF_KEY`]).
//!
//! What counts as one application for pacing is its submit intent: the moment Nostavio lets a
//! submission go to an employer. The queue checks the rules before it starts the next
//! application, and a batch grant checks them again right before it approves a submission. A
//! submission the user approves by hand is the user's own act and is not held back.

use std::collections::BTreeMap;

use nv_core::{Pacing, Timestamp};
use serde::{Deserialize, Serialize};

/// `kv` key: `Vec<PaceEntry>`, oldest first.
pub const PACING_KEY: &str = "pacing_log";
/// `kv` key: `BTreeMap<site, Backoff>`.
pub const BACKOFF_KEY: &str = "site_backoff";
/// The pacing window.
pub const DAY_SECS: i64 = 86_400;
/// Entries older than this are dropped from the log.
const KEEP_SECS: i64 = 2 * DAY_SECS;
/// First backoff after a failure on a site, doubled per further failure.
pub const BACKOFF_BASE_SECS: i64 = 15 * 60;
/// Longest backoff.
pub const BACKOFF_MAX_SECS: i64 = DAY_SECS;

/// One submission (a written submit intent).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaceEntry {
    pub application_id: String,
    /// [`employer_key`] of the company.
    pub employer: String,
    pub at: Timestamp,
}

/// Whether the next submission may go now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Go,
    /// Not before `until` (`None`: not until something in progress finishes).
    Wait {
        until: Option<Timestamp>,
        why: &'static str,
    },
}

impl Verdict {
    pub fn is_go(&self) -> bool {
        matches!(self, Verdict::Go)
    }
}

/// The employer as one key: lower-case letters and digits, legal suffixes dropped.
pub fn employer_key(company: &str) -> String {
    let words: Vec<String> = company
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut words: Vec<&str> = words.iter().map(String::as_str).collect();
    while words.len() > 1
        && matches!(
            words.last(),
            Some(&("inc" | "llc" | "ltd" | "limited" | "gmbh" | "corp" | "corporation" | "co"))
        )
    {
        words.pop();
    }
    words.join("")
}

/// Add one submission and drop entries past the window.
pub fn record(log: &mut Vec<PaceEntry>, entry: PaceEntry) {
    let now = entry.at;
    log.retain(|e| now.secs_since(e.at) < KEEP_SECS);
    log.push(entry);
}

/// The pacing rules for one more submission to `employer` at `now`. `in_progress` is how many
/// other applications to the same employer are already started and not finished (they will
/// submit too). A rule set to 0 is off.
pub fn check(
    pacing: &Pacing,
    log: &[PaceEntry],
    employer: &str,
    in_progress: u32,
    now: Timestamp,
) -> Verdict {
    let in_window: Vec<&PaceEntry> = log
        .iter()
        .filter(|e| now.secs_since(e.at) < DAY_SECS)
        .collect();
    if pacing.per_day > 0 && in_window.len() as u64 >= u64::from(pacing.per_day) {
        let oldest = in_window.iter().map(|e| e.at).min();
        return Verdict::Wait {
            until: oldest.map(|t| t.add_secs(DAY_SECS)),
            why: "the daily limit",
        };
    }
    if pacing.per_employer_per_day > 0 {
        let mine: Vec<&&PaceEntry> = in_window
            .iter()
            .filter(|e| e.employer == employer)
            .collect();
        let used = mine.len() as u64 + u64::from(in_progress);
        if used >= u64::from(pacing.per_employer_per_day) {
            let oldest = mine.iter().map(|e| e.at).min();
            return Verdict::Wait {
                until: if mine.is_empty() {
                    None
                } else {
                    oldest.map(|t| t.add_secs(DAY_SECS))
                },
                why: "the per-employer daily limit",
            };
        }
    }
    if pacing.min_gap_secs > 0
        && let Some(last) = log.iter().map(|e| e.at).max()
    {
        let gap = i64::try_from(pacing.min_gap_secs).unwrap_or(i64::MAX);
        if now.secs_since(last) < gap {
            return Verdict::Wait {
                until: Some(last.add_secs(gap)),
                why: "the minimum gap between applications",
            };
        }
    }
    Verdict::Go
}

/// Failures on one site and when it may be tried again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backoff {
    pub failures: u32,
    pub until: Timestamp,
}

pub type BackoffMap = BTreeMap<String, Backoff>;

/// The backoff after one more failure: 15 minutes, doubled per failure, at most a day.
pub fn after_failure(prev: Option<&Backoff>, now: Timestamp) -> Backoff {
    let failures = prev.map_or(1, |b| b.failures.saturating_add(1));
    let shift = failures.saturating_sub(1).min(16);
    let secs = BACKOFF_BASE_SECS
        .saturating_mul(1i64 << shift)
        .min(BACKOFF_MAX_SECS);
    Backoff {
        failures,
        until: now.add_secs(secs),
    }
}

/// `Some(until)` while the site is backing off.
pub fn backing_off(map: &BackoffMap, site: &str, now: Timestamp) -> Option<Timestamp> {
    map.get(site).filter(|b| now < b.until).map(|b| b.until)
}

// ---------------------------------------------------------------------------------------------
// Round 3: company sites on account-gated portals (§5.5).
//
// One application per company site (tenant) at a time; at most `per_tenant_per_day` started on
// one company site in a day; `gated_min_gap_secs` between two starts on any gated portal. A
// CAPTCHA, a second sign-in demand in one run, or a "too many requests" answer backs that company
// site off for the day ([`TENANT_BACKOFF_KEY`]). Between field actions and before an advance the
// driver waits a jittered moment ([`Jitter`]); the jitter is a fixed-seed generator per
// application, so a run is reproducible and tests are stable.

/// `kv` key: `Vec<TenantStart>`, oldest first.
pub const TENANT_STARTS_KEY: &str = "tenant_starts";
/// `kv` key: `BTreeMap<tenant key, Backoff>` (one failure is a day).
pub const TENANT_BACKOFF_KEY: &str = "tenant_backoff";

/// One start on a gated portal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TenantStart {
    pub application_id: String,
    /// [`tenant_key`].
    pub tenant: String,
    pub at: Timestamp,
}

/// A company site as one key: `workday:acme.wd5`.
pub fn tenant_key(portal: nv_core::Portal, tenant: &str) -> String {
    format!("{portal}:{}", tenant.trim().to_lowercase())
}

/// Add one start and drop entries past the window.
pub fn record_start(log: &mut Vec<TenantStart>, entry: TenantStart) {
    let now = entry.at;
    log.retain(|e| now.secs_since(e.at) < KEEP_SECS && e.application_id != entry.application_id);
    log.push(entry);
}

/// Whether one more application may start on the company site `tenant` (a [`tenant_key`]) at
/// `now`. `in_progress`: applications on the same company site already started and not finished.
/// A rule set to 0 is off; one at a time always holds.
pub fn check_tenant(
    pacing: &Pacing,
    starts: &[TenantStart],
    tenant: &str,
    in_progress: u32,
    now: Timestamp,
) -> Verdict {
    if in_progress > 0 {
        return Verdict::Wait {
            until: None,
            why: "one application per company site at a time",
        };
    }
    if pacing.per_tenant_per_day > 0 {
        let mine: Vec<&TenantStart> = starts
            .iter()
            .filter(|e| e.tenant == tenant && now.secs_since(e.at) < DAY_SECS)
            .collect();
        if mine.len() as u64 >= u64::from(pacing.per_tenant_per_day) {
            return Verdict::Wait {
                until: mine
                    .iter()
                    .map(|e| e.at)
                    .min()
                    .map(|t| t.add_secs(DAY_SECS)),
                why: "the per-company-site daily limit",
            };
        }
    }
    if pacing.gated_min_gap_secs > 0
        && let Some(last) = starts.iter().map(|e| e.at).max()
    {
        let gap = i64::try_from(pacing.gated_min_gap_secs).unwrap_or(i64::MAX);
        if now.secs_since(last) < gap {
            return Verdict::Wait {
                until: Some(last.add_secs(gap)),
                why: "the minimum gap between applications on company sites",
            };
        }
    }
    Verdict::Go
}

/// The backoff for a company site that showed a CAPTCHA, asked for a second sign-in in one run,
/// or answered "too many requests": the rest of the day (24 hours).
pub fn tenant_backoff(prev: Option<&Backoff>, now: Timestamp) -> Backoff {
    Backoff {
        failures: prev.map_or(1, |b| b.failures.saturating_add(1)),
        until: now.add_secs(DAY_SECS),
    }
}

/// Deterministic jitter (a fixed-seed generator per application; no clock, no OS randomness).
#[derive(Debug, Clone)]
pub struct Jitter {
    state: u64,
    /// Test-only fast mode: every wait is zero.
    fast: bool,
}

/// Between two field actions on a gated portal.
pub const FIELD_GAP_MS: (u64, u64) = (250, 700);
/// Before an advance on a gated portal.
pub const ADVANCE_GAP_MS: (u64, u64) = (1_500, 4_000);

impl Jitter {
    /// Seeded from `seed` (the application id): the same application waits the same way.
    pub fn seeded(seed: &str, fast: bool) -> Jitter {
        // FNV-1a over the seed.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in seed.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        Jitter { state: h | 1, fast }
    }

    fn next(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state >> 33
    }

    fn between(&mut self, (lo, hi): (u64, u64)) -> std::time::Duration {
        if self.fast {
            return std::time::Duration::ZERO;
        }
        let span = hi.saturating_sub(lo) + 1;
        std::time::Duration::from_millis(lo + self.next() % span)
    }

    /// 250 to 700 ms.
    pub fn field_gap(&mut self) -> std::time::Duration {
        self.between(FIELD_GAP_MS)
    }

    /// 1.5 to 4 s.
    pub fn advance_gap(&mut self) -> std::time::Duration {
        self.between(ADVANCE_GAP_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: i64) -> Timestamp {
        Timestamp::from_unix(1_800_000_000 + s)
    }

    fn entry(app: &str, employer: &str, s: i64) -> PaceEntry {
        PaceEntry {
            application_id: app.into(),
            employer: employer.into(),
            at: at(s),
        }
    }

    #[test]
    fn rules_hold() {
        let p = Pacing {
            per_employer_per_day: 2,
            per_day: 3,
            min_gap_secs: 600,
            ..Pacing::default()
        };
        assert_eq!(check(&p, &[], "fernway", 0, at(0)), Verdict::Go);
        let log = vec![entry("a", "fernway", 0)];
        // The gap.
        assert_eq!(
            check(&p, &log, "halden", 0, at(10)),
            Verdict::Wait {
                until: Some(at(600)),
                why: "the minimum gap between applications"
            }
        );
        assert!(check(&p, &log, "halden", 0, at(600)).is_go());
        // The employer, counting one in progress.
        assert!(!check(&p, &log, "fernway", 1, at(700)).is_go());
        assert!(check(&p, &log, "fernway", 0, at(700)).is_go());
        let log = vec![entry("a", "fernway", 0), entry("b", "fernway", 700)];
        assert!(!check(&p, &log, "fernway", 0, at(2000)).is_go());
        assert!(check(&p, &log, "fernway", 0, at(DAY_SECS + 1)).is_go());
        // The day.
        let log = vec![
            entry("a", "x", 0),
            entry("b", "y", 700),
            entry("c", "z", 1400),
        ];
        assert_eq!(
            check(&p, &log, "w", 0, at(3000)),
            Verdict::Wait {
                until: Some(at(DAY_SECS)),
                why: "the daily limit"
            }
        );
        // Off.
        let off = Pacing {
            per_employer_per_day: 0,
            per_day: 0,
            min_gap_secs: 0,
            ..Pacing::default()
        };
        assert!(check(&off, &log, "x", 9, at(1401)).is_go());
    }

    #[test]
    fn backoff_doubles_and_caps() {
        let b1 = after_failure(None, at(0));
        assert_eq!((b1.failures, b1.until), (1, at(BACKOFF_BASE_SECS)));
        let b2 = after_failure(Some(&b1), at(0));
        assert_eq!(b2.until, at(2 * BACKOFF_BASE_SECS));
        let mut b = b2;
        for _ in 0..20 {
            b = after_failure(Some(&b), at(0));
        }
        assert_eq!(b.until, at(BACKOFF_MAX_SECS));
        let t = tenant_backoff(None, at(5));
        assert_eq!((t.failures, t.until), (1, at(5 + DAY_SECS)));
        let mut map = BackoffMap::new();
        map.insert("greenhouse:fernway".into(), b1);
        assert!(backing_off(&map, "greenhouse:fernway", at(10)).is_some());
        assert!(backing_off(&map, "greenhouse:fernway", at(BACKOFF_BASE_SECS)).is_none());
        assert_eq!(employer_key("Fernway Labs, Inc."), "fernwaylabs");
    }

    fn start(app: &str, tenant: &str, s: i64) -> TenantStart {
        TenantStart {
            application_id: app.into(),
            tenant: tenant.into(),
            at: at(s),
        }
    }

    #[test]
    fn company_site_rules_hold() {
        let p = Pacing {
            per_tenant_per_day: 2,
            gated_min_gap_secs: 900,
            ..Pacing::default()
        };
        let t = tenant_key(nv_core::Portal::Workday, "Pinecrest");
        assert_eq!(t, "workday:pinecrest");
        assert_eq!(check_tenant(&p, &[], &t, 0, at(0)), Verdict::Go);
        // One at a time, whatever the counts.
        assert!(!check_tenant(&p, &[], &t, 1, at(0)).is_go());
        let mut log = Vec::new();
        record_start(&mut log, start("a", &t, 0));
        // The gap holds on every gated portal, not only this company site.
        assert_eq!(
            check_tenant(&p, &log, "icims:glasswing", 0, at(10)),
            Verdict::Wait {
                until: Some(at(900)),
                why: "the minimum gap between applications on company sites"
            }
        );
        assert!(check_tenant(&p, &log, &t, 0, at(900)).is_go());
        record_start(&mut log, start("b", &t, 900));
        // The per-company-site daily cap.
        let v = check_tenant(&p, &log, &t, 0, at(5000));
        assert_eq!(
            v,
            Verdict::Wait {
                until: Some(at(DAY_SECS)),
                why: "the per-company-site daily limit"
            }
        );
        assert!(check_tenant(&p, &log, "icims:glasswing", 0, at(5000)).is_go());
        assert!(check_tenant(&p, &log, &t, 0, at(DAY_SECS + 1)).is_go());
        // A restart of the same application replaces its entry.
        record_start(&mut log, start("b", &t, 1000));
        assert_eq!(log.len(), 2);
        // Off.
        let off = Pacing {
            per_tenant_per_day: 0,
            gated_min_gap_secs: 0,
            ..Pacing::default()
        };
        assert!(check_tenant(&off, &log, &t, 0, at(1001)).is_go());
        assert!(!check_tenant(&off, &log, &t, 1, at(1001)).is_go());
    }

    #[test]
    fn jitter_is_seeded_and_in_range() {
        let mut a = Jitter::seeded("app-1", false);
        let mut b = Jitter::seeded("app-1", false);
        let mut c = Jitter::seeded("app-2", false);
        let xs: Vec<_> = (0..50).map(|_| a.field_gap()).collect();
        let ys: Vec<_> = (0..50).map(|_| b.field_gap()).collect();
        let zs: Vec<_> = (0..50).map(|_| c.field_gap()).collect();
        assert_eq!(xs, ys, "the same seed waits the same way");
        assert_ne!(xs, zs);
        for d in &xs {
            let ms = d.as_millis() as u64;
            assert!((FIELD_GAP_MS.0..=FIELD_GAP_MS.1).contains(&ms), "{ms}");
        }
        for _ in 0..50 {
            let ms = a.advance_gap().as_millis() as u64;
            assert!((ADVANCE_GAP_MS.0..=ADVANCE_GAP_MS.1).contains(&ms), "{ms}");
        }
        let mut fast = Jitter::seeded("app-1", true);
        assert_eq!(fast.field_gap(), std::time::Duration::ZERO);
        assert_eq!(fast.advance_gap(), std::time::Duration::ZERO);
    }
}
