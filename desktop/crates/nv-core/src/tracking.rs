//! After applying (round 3, §2.1, §6.3): the no-reply suggestion rule, tracking patches, and
//! the CSV export's rows. Pure; the store holds the rows, the host serves them.
//!
//! Owner: B (boards, icons, tracking).

use serde::{Deserialize, Serialize};

use crate::types::{
    Application, OutcomeEntry, TRACKING_NOTES_MAX, Timestamp, Tracking, TrackingPatch,
};

/// Why a patch was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrackingError {
    #[error("notes are longer than {0} characters")]
    NotesTooLong(usize),
    #[error("not a day (YYYY-MM-DD): {0}")]
    BadDay(String),
    #[error("{0}")]
    Refused(String),
}

const DAY_SECS: i64 = 86_400;

/// How far ahead of `now` an outcome may be dated (a clock a little off, a time zone ahead).
const FUTURE_SLACK_SECS: i64 = DAY_SECS;

/// When the no-reply suggestion shows: `days` after the application was sent (`sent_at`, the
/// proof's time), only while the outcome is `None` or `Waiting`, after any `Not yet`
/// (`no_reply_dismissed_at`) another `days`. `None`: never (`days == 0`, not sent, another
/// outcome). The suggestion never writes anything; only the user's `Mark` does. Owner: B.
pub fn no_reply_after(t: &Tracking, sent_at: Option<Timestamp>, days: u32) -> Option<Timestamp> {
    if days == 0 {
        return None;
    }
    if !matches!(t.outcome, None | Some(crate::types::Outcome::Waiting)) {
        return None;
    }
    let sent = sent_at?;
    let from = match t.no_reply_dismissed_at {
        Some(d) if d > sent => d,
        _ => sent,
    };
    Some(from.add_secs(i64::from(days) * DAY_SECS))
}

/// `YYYY-MM-DD` that names a real day.
fn valid_day(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if !digits(0..4) || !digits(5..7) || !digits(8..10) {
        return false;
    }
    let num = |r: std::ops::Range<usize>| s[r].parse::<u32>().ok();
    let (Some(y), Some(m), Some(d)) = (num(0..4), num(5..7), num(8..10)) else {
        return false;
    };
    let Ok(month) = time::Month::try_from(m as u8) else {
        return false;
    };
    let Ok(year) = i32::try_from(y) else {
        return false;
    };
    (1..=u32::from(time::util::days_in_month(month, year))).contains(&d) && year >= 1970
}

/// Apply one change: an outcome (appended to `history`, `outcome_at` set), notes (at most
/// `TRACKING_NOTES_MAX` characters), a follow-up day, or a `Not yet`. Owner: B.
pub fn apply_patch(
    t: &Tracking,
    patch: &TrackingPatch,
    now: Timestamp,
) -> Result<Tracking, TrackingError> {
    let mut out = t.clone();
    match patch {
        TrackingPatch::Outcome { outcome, at } => {
            let at = at.unwrap_or(now);
            if at.secs_since(now) > FUTURE_SLACK_SECS {
                return Err(TrackingError::Refused(
                    "an outcome cannot be dated in the future".into(),
                ));
            }
            let same_as_last = out
                .history
                .last()
                .is_some_and(|e| e.outcome == *outcome && e.at == at);
            if !same_as_last {
                out.history.push(OutcomeEntry {
                    outcome: *outcome,
                    at,
                });
            }
            out.outcome = Some(*outcome);
            out.outcome_at = Some(at);
        }
        TrackingPatch::Notes { text } => {
            if text.chars().count() > TRACKING_NOTES_MAX {
                return Err(TrackingError::NotesTooLong(TRACKING_NOTES_MAX));
            }
            out.notes = text.clone();
        }
        TrackingPatch::FollowUp { day } => {
            out.follow_up = match day.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(d) if valid_day(d) => Some(d.to_string()),
                // Never echo more than a day's worth of whatever was sent.
                Some(d) => return Err(TrackingError::BadDay(d.chars().take(16).collect())),
            };
        }
        TrackingPatch::DismissNoReply => {
            out.no_reply_dismissed_at = Some(now);
        }
    }
    // Computed on read, never kept from a patch.
    out.no_reply_after = None;
    Ok(out)
}

/// One row of the CSV export.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvRow {
    pub company: String,
    pub role: String,
    pub location: String,
    pub url: String,
    /// `SENT`, `NEEDS YOU`... (`AppStatus::label` of the shown status).
    pub status: String,
    /// `YYYY-MM-DD`, empty when not sent.
    pub sent: String,
    pub outcome: String,
    pub outcome_on: String,
    pub follow_up: String,
    pub source: String,
    pub notes: String,
}

/// The export's columns. The first five follow the user's own tracker header where a field
/// matches (`date` is the day the application was sent); the rest are this app's extras.
pub const CSV_HEADER: [&str; 11] = [
    "date",
    "company",
    "role",
    "status",
    "location",
    "outcome",
    "outcome_date",
    "follow_up",
    "source",
    "url",
    "notes",
];

impl CsvRow {
    /// The cells in [`CSV_HEADER`] order.
    pub fn cells(&self) -> [&str; 11] {
        [
            &self.sent,
            &self.company,
            &self.role,
            &self.status,
            &self.location,
            &self.outcome,
            &self.outcome_on,
            &self.follow_up,
            &self.source,
            &self.url,
            &self.notes,
        ]
    }
}

/// The export's rows, one per application, most recently updated first. Owner: B.
pub fn csv_rows(apps: &[Application], tracking: &[Tracking]) -> Vec<CsvRow> {
    let mut rows: Vec<(Timestamp, &str, CsvRow)> = apps
        .iter()
        .map(|a| {
            let t = tracking.iter().find(|t| t.application_id == a.id);
            let updated = [
                Some(a.updated),
                t.and_then(|t| t.outcome_at),
                t.and_then(|t| t.no_reply_dismissed_at),
            ]
            .into_iter()
            .flatten()
            .max()
            .unwrap_or(a.updated);
            let row = CsvRow {
                company: a.company.clone(),
                role: a.role.clone(),
                location: a.location.clone(),
                url: a.url.clone(),
                status: a.shown_status().label().to_string(),
                sent: a
                    .proof
                    .as_ref()
                    .map(|p| p.submitted_at.date_string())
                    .unwrap_or_default(),
                outcome: t
                    .and_then(|t| t.outcome)
                    .map(|o| o.label().to_string())
                    .unwrap_or_default(),
                outcome_on: t
                    .and_then(|t| t.outcome_at)
                    .map(Timestamp::date_string)
                    .unwrap_or_default(),
                follow_up: t.and_then(|t| t.follow_up.clone()).unwrap_or_default(),
                source: t.map(|t| t.source).unwrap_or_default().label().to_string(),
                notes: t.map(|t| t.notes.clone()).unwrap_or_default(),
            };
            (updated, a.id.as_str(), row)
        })
        .collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    rows.into_iter().map(|(_, _, r)| r).collect()
}

/// A spreadsheet runs a cell that starts with one of these as a formula.
fn formula_lead(s: &str) -> bool {
    s.starts_with(['=', '+', '-', '@', '\t', '\r'])
}

/// One cell, RFC 4180 quoted when it needs to be, with the formula guard.
fn cell(out: &mut String, value: &str) {
    let guarded;
    let v = if formula_lead(value) {
        guarded = format!("'{value}");
        guarded.as_str()
    } else {
        value
    };
    if v.contains([',', '"', '\n', '\r']) {
        out.push('"');
        out.push_str(&v.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(v);
    }
}

fn line(out: &mut String, cells: &[&str]) {
    for (i, c) in cells.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        cell(out, c);
    }
    out.push_str("\r\n");
}

/// The rows as CSV text (RFC 4180 quoting; a cell starting with `=`, `+`, `-` or `@` gets a
/// leading `'` so a spreadsheet never runs it). Owner: B.
///
/// Starts with a UTF-8 byte order mark (Excel reads the file as UTF-8 only with one), then the
/// [`CSV_HEADER`] line; lines end in CRLF. A cell starting with a tab or a carriage return is
/// guarded too.
pub fn to_csv(rows: &[CsvRow]) -> String {
    let mut out = String::from('\u{feff}');
    line(&mut out, &CSV_HEADER);
    for r in rows {
        line(&mut out, &r.cells());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_checked() {
        assert!(valid_day("2026-11-21"));
        assert!(valid_day("2028-02-29"));
        assert!(!valid_day("2026-02-29"));
        assert!(!valid_day("2026-13-01"));
        assert!(!valid_day("2026-1-01"));
        assert!(!valid_day("21/11/2026"));
        assert!(!valid_day("2026-11-2a"));
        assert!(!valid_day("+026-11-21"));
    }
}
