//! After applying (round 3, §3, §6.3): `tracking.list`, `tracking.set`, `apps.snapshot`,
//! `apps.export`, and the hooks the run loop and the queue call.
//!
//! - `tracking.list` and `tracking.set` carry `no_reply_after`, computed on read from
//!   `Settings::tracking` and the proof's time (`nv_core::tracking::no_reply_after`); it is a
//!   suggestion time only and never changes the outcome.
//! - `tracking.set` goes through `nv_core::tracking::apply_patch` and publishes
//!   `tracking.updated`. Notes never appear in logs or errors.
//! - `apps.export` is every application with its tracking as CSV (UTF-8 with a BOM, the
//!   formula guard), named `nostavio-applications-YYYY-MM-DD.csv`.
//! - The hooks (the foundation's): [`on_created`] (the queue creates the row with its source
//!   and an unfrozen snapshot), [`on_proof`] (the outcome becomes `Waiting` if unset) and
//!   [`on_intent`] (the snapshot is frozen). Each publishes `tracking.updated` when the row
//!   changed.
//!
//! Owner: B (boards, icons, tracking).

use std::collections::HashMap;
use std::sync::Arc;

use nv_core::tracking::{TrackingError, apply_patch, csv_rows, no_reply_after, to_csv};
use nv_core::{AppSource, Application, Posting, PostingSnapshot, Timestamp, Tracking};
use nv_proto::{
    AppIdParams, Event, ExportFile, ExportFormat, ExportParams, ProtoError, TrackingSetParams,
};

use crate::ctx::{HostCtx, store_err};
use crate::run::util::{apps_in, publish};

#[derive(Default)]
pub struct TrackingService {}

/// The row as served: `no_reply_after` from the settings and the proof's time.
fn with_suggestion(mut t: Tracking, sent_at: Option<Timestamp>, days: u32) -> Tracking {
    t.no_reply_after = no_reply_after(&t, sent_at, days);
    t
}

fn patch_err(e: TrackingError) -> ProtoError {
    ProtoError::bad_request(e.to_string())
}

impl TrackingService {
    /// `tracking.list`: every row, most recently updated first, with the no-reply suggestion.
    pub async fn list(&self, ctx: &Arc<HostCtx>) -> Result<Vec<Tracking>, ProtoError> {
        let reader = ctx.reader()?;
        let days = reader
            .get_settings()
            .map_err(store_err)?
            .tracking
            .no_reply_days;
        let rows = reader.tracking_all().map_err(store_err)?;
        let sent: HashMap<String, Timestamp> = apps_in(&reader, &[])?
            .into_iter()
            .filter_map(|a| a.proof.map(|p| (a.id, p.submitted_at)))
            .collect();
        Ok(rows
            .into_iter()
            .map(|t| {
                let at = sent.get(&t.application_id).copied();
                with_suggestion(t, at, days)
            })
            .collect())
    }

    /// `tracking.set`: apply a patch (`nv_core::tracking::apply_patch`), store, publish.
    /// Owner: B.
    pub async fn set(
        &self,
        ctx: &Arc<HostCtx>,
        p: TrackingSetParams,
    ) -> Result<Tracking, ProtoError> {
        let now = ctx.now();
        let row = {
            let store = ctx.store()?;
            let app = store
                .application(&p.application_id)
                .map_err(store_err)?
                .ok_or_else(|| {
                    ProtoError::not_found(format!("application {}", p.application_id))
                })?;
            let current = match store.tracking(&app.id).map_err(store_err)? {
                Some(t) => t,
                None => Tracking {
                    application_id: app.id.clone(),
                    ..Tracking::default()
                },
            };
            let next = apply_patch(&current, &p.patch, now).map_err(patch_err)?;
            store.upsert_tracking(&next, now).map_err(store_err)?;
            let days = store
                .get_settings()
                .map_err(store_err)?
                .tracking
                .no_reply_days;
            with_suggestion(next, app.proof.map(|p| p.submitted_at), days)
        };
        publish(ctx, Event::TrackingUpdated(row.clone()));
        Ok(row)
    }

    /// `apps.snapshot`: the stored snapshot.
    pub async fn snapshot(
        &self,
        ctx: &Arc<HostCtx>,
        p: AppIdParams,
    ) -> Result<PostingSnapshot, ProtoError> {
        ctx.reader()?
            .snapshot(&p.application_id)
            .map_err(store_err)?
            .ok_or_else(|| ProtoError::not_found(format!("snapshot of {}", p.application_id)))
    }

    /// `apps.export`: every application with its tracking as CSV
    /// (`nv_core::tracking::csv_rows`, `to_csv`). Owner: B.
    pub async fn export(
        &self,
        ctx: &Arc<HostCtx>,
        p: ExportParams,
    ) -> Result<ExportFile, ProtoError> {
        match p.format {
            ExportFormat::Csv => {}
        }
        let (apps, tracking, history) = {
            let reader = ctx.reader()?;
            let apps: Vec<Application> = apps_in(&reader, &[])?;
            let tracking = reader.tracking_all().map_err(store_err)?;
            // Round 5: the past applications imported from a tracker or notes (`history`).
            let history = reader.history().map_err(store_err)?;
            (apps, tracking, history)
        };
        let mut rows = csv_rows(&apps, &tracking);
        rows.extend(history.iter().map(history_row));
        let csv = to_csv(&rows);
        Ok(ExportFile {
            file_name: format!("nostavio-applications-{}.csv", ctx.now().date_string()),
            mime: "text/csv".into(),
            data: nv_proto::Bytes(csv.into_bytes()),
        })
    }
}

/// Round 5: what a history row's `source` cell starts with in the export.
pub const HISTORY_SOURCE: &str = "HISTORY";

/// Round 5: one past application as an export row, after the applications, marked by source
/// (`HISTORY · tracker.csv`); its status as the file wrote it, its outcome when it was read.
pub fn history_row(h: &nv_core::PastApplication) -> nv_core::tracking::CsvRow {
    nv_core::tracking::CsvRow {
        company: h.company.clone(),
        role: h.role.clone(),
        location: String::new(),
        url: h.link.clone(),
        status: if h.status.trim().is_empty() {
            "APPLIED ELSEWHERE".into()
        } else {
            h.status.clone()
        },
        sent: h.date.clone().unwrap_or_default(),
        outcome: h.outcome.map(|o| o.label().to_string()).unwrap_or_default(),
        outcome_on: String::new(),
        follow_up: String::new(),
        source: if h.source_file.trim().is_empty() {
            HISTORY_SOURCE.into()
        } else {
            format!("{HISTORY_SOURCE} · {}", h.source_file)
        },
        notes: h.notes.clone(),
    }
}

/// A new application: its tracking row (with where it came from) and an unfrozen snapshot of
/// the posting. Failures are logged, never fatal to the add.
pub fn on_created(ctx: &Arc<HostCtx>, app: &Application, posting: &Posting, source: AppSource) {
    let now = ctx.now();
    let r = ctx.store().and_then(|s| {
        let t = s.ensure_tracking(&app.id, source, now).map_err(store_err)?;
        let facts = s
            .job(&app.posting)
            .map_err(store_err)?
            .map(|j| j.facts)
            .unwrap_or_default();
        if s.snapshot(&app.id).map_err(store_err)?.is_none() {
            s.upsert_snapshot(&PostingSnapshot {
                application_id: app.id.clone(),
                taken_at: now,
                frozen: false,
                posting: posting.clone(),
                facts,
            })
            .map_err(store_err)?;
        }
        Ok(t)
    });
    match r {
        Ok(t) => publish(ctx, Event::TrackingUpdated(t)),
        Err(e) => tracing::warn!(app = %app.id, "creating the tracking row: {}", e.message),
    }
}

/// The proof was recorded: the outcome becomes `Waiting` (at the proof's time) when unset.
pub fn on_proof(ctx: &Arc<HostCtx>, app_id: &str, submitted_at: Timestamp) {
    let r = ctx.store().and_then(|s| {
        s.tracking_on_proof(app_id, submitted_at, ctx.now())
            .map_err(store_err)
    });
    match r {
        Ok(Some(t)) => publish(ctx, Event::TrackingUpdated(t)),
        Ok(None) => {}
        Err(e) => tracing::warn!(app = %app_id, "tracking the proof: {}", e.message),
    }
}

/// The submit intent was written: freeze the posting snapshot (the stored posting and its
/// facts as they are now; an already frozen one stays).
pub fn on_intent(ctx: &Arc<HostCtx>, app: &Application) {
    let now = ctx.now();
    let r = ctx.store().and_then(|s| {
        let posting = match s.posting(&app.posting).map_err(store_err)? {
            Some(p) => p,
            // No stored posting (a pasted link the feed never saw): keep what the
            // application knows.
            None => Posting {
                key: app.posting.clone(),
                company: app.company.clone(),
                role: app.role.clone(),
                location: app.location.clone(),
                url: app.url.clone(),
                fetched_at: now,
                ..Posting::default()
            },
        };
        let facts = s
            .job(&app.posting)
            .map_err(store_err)?
            .map(|j| j.facts)
            .unwrap_or_default();
        s.freeze_snapshot(&app.id, &posting, &facts, now)
            .map_err(store_err)
    });
    if let Err(e) = r {
        tracing::warn!(app = %app.id, "freezing the posting snapshot: {}", e.message);
    }
}
