//! Round 3 tracking on the wire (`services/tracking.rs`): `tracking.set` through the patch
//! rules with `tracking.updated`, the no-reply suggestion computed on read (never written),
//! `apps.snapshot`, and `apps.export` as CSV. A fake browser, no Chrome; fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use core_support::*;
use nv_core::{
    AppSource, AppStatus, Application, Outcome, Portal, PostingKey, Proof, TRACKING_NOTES_MAX,
    Timestamp, TrackingPatch,
};
use nv_host::BrowserChoice;
use nv_proto::*;

const DAY: i64 = 86_400;

async fn host(dir: &std::path::Path) -> TestHost {
    let feed = SwapFeed::new(Vec::new());
    let agent = ScriptedAgent::new(|_| Box::pin(async { Vec::new() }));
    start_host(
        dir,
        inject(
            BrowserChoice::Custom(MultiFake::new(greenhouse_like())),
            feed,
            agent,
        ),
    )
    .await
}

/// A sent application (with its proof and the `Waiting` row the proof hook makes) and a queued
/// one, straight into the store.
fn seed_apps(t: &TestHost, sent_at: Timestamp) {
    let s = t.host.ctx.store().unwrap();
    s.upsert_application(&Application {
        id: "app-sent".into(),
        posting: PostingKey::new(Portal::Greenhouse, "fernway", "1"),
        company: "Fernway".into(),
        role: "Platform Engineer".into(),
        location: "Remote (US)".into(),
        url: "https://boards.greenhouse.io/fernway/jobs/1".into(),
        status: AppStatus::Submitted,
        proof: Some(Proof {
            submitted_at: sent_at,
            ..Proof::default()
        }),
        created: sent_at,
        updated: sent_at,
        ..Application::default()
    })
    .unwrap();
    s.ensure_tracking("app-sent", AppSource::Jobs, sent_at)
        .unwrap();
    s.tracking_on_proof("app-sent", sent_at, sent_at).unwrap();
    s.upsert_application(&Application {
        id: "app-queued".into(),
        posting: PostingKey::new(Portal::Lever, "halden", "2"),
        company: "=Halden".into(),
        role: "Data Engineer".into(),
        status: AppStatus::Queued,
        created: sent_at.add_secs(-DAY),
        updated: sent_at.add_secs(-DAY),
        ..Application::default()
    })
    .unwrap();
}

async fn set(
    t: &TestHost,
    id: &str,
    patch: TrackingPatch,
) -> Result<nv_core::Tracking, ClientError> {
    t.client
        .call::<methods::TrackingSet>(TrackingSetParams {
            application_id: id.into(),
            patch,
        })
        .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_no_reply_suggestion_is_computed_on_read_and_never_written() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let t = host(dir.path()).await;
    let sent_at = Timestamp::now().add_secs(-40 * DAY);
    seed_apps(&t, sent_at);

    let rows = t
        .client
        .call::<methods::TrackingList>(Empty {})
        .await
        .unwrap();
    let sent = rows
        .iter()
        .find(|r| r.application_id == "app-sent")
        .unwrap();
    assert_eq!(sent.outcome, Some(Outcome::Waiting));
    assert_eq!(sent.no_reply_after, Some(sent_at.add_secs(30 * DAY)));
    // Reading it changed nothing: the stored row has no suggestion and still waits.
    let stored = t
        .host
        .ctx
        .store()
        .unwrap()
        .tracking("app-sent")
        .unwrap()
        .unwrap();
    assert_eq!(stored.no_reply_after, None);
    assert_eq!(stored.outcome, Some(Outcome::Waiting));

    // `Not yet`: another 30 days from now.
    let row = set(&t, "app-sent", TrackingPatch::DismissNoReply)
        .await
        .unwrap();
    let dismissed = row.no_reply_dismissed_at.unwrap();
    assert_eq!(row.no_reply_after, Some(dismissed.add_secs(30 * DAY)));
    assert_eq!(row.outcome, Some(Outcome::Waiting));

    // `Mark`: no reply; the suggestion is gone.
    let row = set(
        &t,
        "app-sent",
        TrackingPatch::Outcome {
            outcome: Outcome::NoReply,
            at: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(row.outcome, Some(Outcome::NoReply));
    assert_eq!(row.no_reply_after, None);
    assert_eq!(row.history.len(), 2);

    // Turned off in the settings: never suggested.
    let mut settings = test_settings();
    settings.tracking.no_reply_days = 0;
    t.host
        .ctx
        .store()
        .unwrap()
        .set_settings(&settings, Timestamp::now())
        .unwrap();
    set(
        &t,
        "app-sent",
        TrackingPatch::Outcome {
            outcome: Outcome::Waiting,
            at: None,
        },
    )
    .await
    .unwrap();
    let rows = t
        .client
        .call::<methods::TrackingList>(Empty {})
        .await
        .unwrap();
    let sent = rows
        .iter()
        .find(|r| r.application_id == "app-sent")
        .unwrap();
    assert_eq!(sent.no_reply_after, None);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tracking_set_applies_patches_and_publishes() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let t = host(dir.path()).await;
    seed_apps(&t, Timestamp::now().add_secs(-DAY));
    let mut bus = t.host.ctx.bus.subscribe();

    let row = set(
        &t,
        "app-sent",
        TrackingPatch::Notes {
            text: "Spoke with the hiring manager.".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(row.notes, "Spoke with the hiring manager.");
    let env = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let env = bus.recv().await.unwrap();
            if matches!(env.event, Event::TrackingUpdated(_)) {
                return env;
            }
        }
    })
    .await
    .unwrap();
    match env.event {
        Event::TrackingUpdated(r) => {
            assert_eq!(r.application_id, "app-sent");
            assert_eq!(r.notes, "Spoke with the hiring manager.");
            assert!(env.seq > 0, "durable");
        }
        other => panic!("{other:?}"),
    }

    let row = set(
        &t,
        "app-sent",
        TrackingPatch::FollowUp {
            day: Some("2026-12-01".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(row.follow_up.as_deref(), Some("2026-12-01"));
    assert_eq!(
        row.notes, "Spoke with the hiring manager.",
        "other fields stay"
    );

    // A row created on first change for an application that had none.
    let row = set(
        &t,
        "app-queued",
        TrackingPatch::Outcome {
            outcome: Outcome::Withdrawn,
            at: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(row.outcome, Some(Outcome::Withdrawn));
    assert_eq!(row.source, AppSource::Link);

    // Refusals: the notes never come back in the error.
    let secret = format!("PRIVATE-NOTE {}", "x".repeat(TRACKING_NOTES_MAX));
    let e = set(&t, "app-sent", TrackingPatch::Notes { text: secret })
        .await
        .unwrap_err();
    assert_eq!(e.code(), Some(ErrorCode::BadRequest));
    assert!(!e.to_string().contains("PRIVATE-NOTE"), "{e}");
    let e = set(
        &t,
        "app-sent",
        TrackingPatch::FollowUp {
            day: Some("2026-02-30".into()),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(e.code(), Some(ErrorCode::BadRequest));
    let e = set(&t, "nobody", TrackingPatch::DismissNoReply)
        .await
        .unwrap_err();
    assert_eq!(e.code(), Some(ErrorCode::NotFound));
    // Nothing changed by the refusals.
    let stored = t
        .host
        .ctx
        .store()
        .unwrap()
        .tracking("app-sent")
        .unwrap()
        .unwrap();
    assert_eq!(stored.notes, "Spoke with the hiring manager.");
    assert_eq!(stored.follow_up.as_deref(), Some("2026-12-01"));

    let e = t
        .client
        .call::<methods::AppsSnapshot>(AppIdParams {
            application_id: "nobody".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(e.code(), Some(ErrorCode::NotFound));
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_export_is_a_dated_csv_with_the_formula_guard() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let t = host(dir.path()).await;
    let sent_at = Timestamp::parse("2026-11-02T15:00:00Z").unwrap();
    seed_apps(&t, sent_at);
    set(
        &t,
        "app-sent",
        TrackingPatch::Notes {
            text: "=HYPERLINK(\"http://x\"), then \"quotes\"".into(),
        },
    )
    .await
    .unwrap();

    let file = t
        .client
        .call::<methods::AppsExport>(ExportParams {
            format: ExportFormat::Csv,
        })
        .await
        .unwrap();
    assert_eq!(file.mime, "text/csv");
    assert_eq!(
        file.file_name,
        format!(
            "nostavio-applications-{}.csv",
            Timestamp::now().date_string()
        )
    );
    let bytes = file.data.0;
    assert!(bytes.starts_with(b"\xef\xbb\xbf"), "UTF-8 BOM");
    let text = String::from_utf8(bytes).unwrap();
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').split("\r\n").collect();
    assert_eq!(
        lines[0],
        "date,company,role,status,location,outcome,outcome_date,follow_up,source,url,notes"
    );
    // Most recently updated first: the patched (sent) one.
    assert!(
        lines[1].starts_with("2026-11-02,Fernway,Platform Engineer,"),
        "{}",
        lines[1]
    );
    assert!(
        lines[1].contains(",WAITING,2026-11-02,,FROM JOBS,"),
        "{}",
        lines[1]
    );
    assert!(
        lines[1].ends_with(",\"'=HYPERLINK(\"\"http://x\"\"), then \"\"quotes\"\"\""),
        "{}",
        lines[1]
    );
    // A company name a spreadsheet would run is guarded too.
    assert!(
        lines[2].starts_with(",'=Halden,Data Engineer,QUEUED,"),
        "{}",
        lines[2]
    );
    assert_eq!(lines.len(), 4, "two rows and the final line end");
    t.shutdown().await;
}
