//! Round 3 tracking rules (`nv_core::tracking`): patches, the no-reply suggestion, the CSV
//! export's rows, quoting and the formula guard. Fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use nv_core::tracking::{
    CSV_HEADER, CsvRow, TrackingError, apply_patch, csv_rows, no_reply_after, to_csv,
};
use nv_core::{
    AppSource, AppStatus, Application, Outcome, OutcomeEntry, Portal, PostingKey, Proof,
    TRACKING_NOTES_MAX, Timestamp, Tracking, TrackingPatch,
};

const DAY: i64 = 86_400;

fn t0() -> Timestamp {
    Timestamp::parse("2026-11-01T10:00:00Z").unwrap()
}

fn row() -> Tracking {
    Tracking {
        application_id: "app-1".into(),
        source: AppSource::Jobs,
        ..Tracking::default()
    }
}

// ---------------------------------------------------------------- patches

#[test]
fn an_outcome_is_set_dated_and_kept_in_history() {
    let now = t0();
    let a = apply_patch(
        &row(),
        &TrackingPatch::Outcome {
            outcome: Outcome::Waiting,
            at: None,
        },
        now,
    )
    .unwrap();
    assert_eq!(a.outcome, Some(Outcome::Waiting));
    assert_eq!(a.outcome_at, Some(now));
    assert_eq!(
        a.history,
        vec![OutcomeEntry {
            outcome: Outcome::Waiting,
            at: now
        }]
    );

    // Back-dated: the date given is the one kept.
    let back = now.add_secs(-3 * DAY);
    let later = now.add_secs(5 * DAY);
    let b = apply_patch(
        &a,
        &TrackingPatch::Outcome {
            outcome: Outcome::Interviewing,
            at: Some(back),
        },
        later,
    )
    .unwrap();
    assert_eq!(b.outcome, Some(Outcome::Interviewing));
    assert_eq!(b.outcome_at, Some(back));
    assert_eq!(b.history.len(), 2);
    assert_eq!(b.history[1].outcome, Outcome::Interviewing);
    // Other fields stay.
    assert_eq!(b.source, AppSource::Jobs);
    assert_eq!(b.application_id, "app-1");

    // The same outcome at the same time twice is one entry.
    let c = apply_patch(
        &b,
        &TrackingPatch::Outcome {
            outcome: Outcome::Interviewing,
            at: Some(back),
        },
        later,
    )
    .unwrap();
    assert_eq!(c.history.len(), 2);
}

#[test]
fn an_outcome_dated_in_the_future_is_refused() {
    let now = t0();
    let r = apply_patch(
        &row(),
        &TrackingPatch::Outcome {
            outcome: Outcome::Offer,
            at: Some(now.add_secs(10 * DAY)),
        },
        now,
    );
    assert!(matches!(r, Err(TrackingError::Refused(_))), "{r:?}");
    // A few hours ahead (a clock off, a time zone) is fine.
    assert!(
        apply_patch(
            &row(),
            &TrackingPatch::Outcome {
                outcome: Outcome::Offer,
                at: Some(now.add_secs(3600)),
            },
            now,
        )
        .is_ok()
    );
}

#[test]
fn notes_are_capped_at_4000_characters() {
    let now = t0();
    let ok = "é".repeat(TRACKING_NOTES_MAX);
    let t = apply_patch(&row(), &TrackingPatch::Notes { text: ok.clone() }, now).unwrap();
    assert_eq!(t.notes, ok);
    // Characters, not bytes: 4000 two-byte characters are fine, 4001 are not.
    let long = "é".repeat(TRACKING_NOTES_MAX + 1);
    assert_eq!(
        apply_patch(&row(), &TrackingPatch::Notes { text: long }, now),
        Err(TrackingError::NotesTooLong(TRACKING_NOTES_MAX))
    );
    // Clearing.
    let cleared = apply_patch(
        &t,
        &TrackingPatch::Notes {
            text: String::new(),
        },
        now,
    )
    .unwrap();
    assert_eq!(cleared.notes, "");
}

#[test]
fn a_follow_up_is_a_real_day() {
    let now = t0();
    let set = apply_patch(
        &row(),
        &TrackingPatch::FollowUp {
            day: Some("2026-12-01".into()),
        },
        now,
    )
    .unwrap();
    assert_eq!(set.follow_up.as_deref(), Some("2026-12-01"));
    for bad in [
        "2026-02-30",
        "2026-13-01",
        "12/01/2026",
        "2026-1-1",
        "tomorrow",
        "2026-12-01T00:00:00Z",
        "=1+1",
    ] {
        let r = apply_patch(
            &row(),
            &TrackingPatch::FollowUp {
                day: Some(bad.into()),
            },
            now,
        );
        assert!(matches!(r, Err(TrackingError::BadDay(_))), "{bad}: {r:?}");
    }
    // A leap day is a day.
    assert!(
        apply_patch(
            &row(),
            &TrackingPatch::FollowUp {
                day: Some("2028-02-29".into()),
            },
            now,
        )
        .is_ok()
    );
    // `None` (or an empty field) clears it.
    let cleared = apply_patch(&set, &TrackingPatch::FollowUp { day: None }, now).unwrap();
    assert_eq!(cleared.follow_up, None);
    let cleared = apply_patch(
        &set,
        &TrackingPatch::FollowUp {
            day: Some("  ".into()),
        },
        now,
    )
    .unwrap();
    assert_eq!(cleared.follow_up, None);
}

#[test]
fn dismissing_the_suggestion_records_when() {
    let now = t0();
    let t = apply_patch(&row(), &TrackingPatch::DismissNoReply, now).unwrap();
    assert_eq!(t.no_reply_dismissed_at, Some(now));
    assert_eq!(t.outcome, None, "dismissing never sets an outcome");
}

#[test]
fn a_patch_never_keeps_a_computed_suggestion() {
    let mut t = row();
    t.no_reply_after = Some(t0());
    let out = apply_patch(&t, &TrackingPatch::Notes { text: "x".into() }, t0()).unwrap();
    assert_eq!(out.no_reply_after, None);
}

// ---------------------------------------------------------------- the no-reply suggestion

#[test]
fn the_no_reply_suggestion_is_a_time_only() {
    let sent = t0();
    let mut t = row();
    t.outcome = Some(Outcome::Waiting);
    t.outcome_at = Some(sent);
    let before = t.clone();

    assert_eq!(
        no_reply_after(&t, Some(sent), 30),
        Some(sent.add_secs(30 * DAY))
    );
    // It never writes: the row is unchanged.
    assert_eq!(t, before);
    // Off.
    assert_eq!(no_reply_after(&t, Some(sent), 0), None);
    // Not sent.
    assert_eq!(no_reply_after(&t, None, 30), None);
    // No outcome yet but sent: still suggested.
    let mut none = t.clone();
    none.outcome = None;
    assert_eq!(
        no_reply_after(&none, Some(sent), 14),
        Some(sent.add_secs(14 * DAY))
    );
    // Any other outcome: never.
    for o in Outcome::ALL {
        if o == Outcome::Waiting {
            continue;
        }
        let mut other = t.clone();
        other.outcome = Some(o);
        assert_eq!(no_reply_after(&other, Some(sent), 30), None, "{o:?}");
    }
}

#[test]
fn not_yet_pushes_the_suggestion_another_period() {
    let sent = t0();
    let mut t = row();
    t.outcome = Some(Outcome::Waiting);
    let dismissed = sent.add_secs(31 * DAY);
    t.no_reply_dismissed_at = Some(dismissed);
    assert_eq!(
        no_reply_after(&t, Some(sent), 30),
        Some(dismissed.add_secs(30 * DAY))
    );
    // A dismissal from before the send (an older submit) does not move it earlier.
    t.no_reply_dismissed_at = Some(sent.add_secs(-5 * DAY));
    assert_eq!(
        no_reply_after(&t, Some(sent), 30),
        Some(sent.add_secs(30 * DAY))
    );
}

// ---------------------------------------------------------------- the export

fn app(id: &str, company: &str, updated: Timestamp, sent: Option<Timestamp>) -> Application {
    Application {
        id: id.into(),
        posting: PostingKey::new(Portal::Greenhouse, "fernway", id),
        company: company.into(),
        role: "Platform Engineer".into(),
        location: "Remote (US)".into(),
        url: format!("https://boards.greenhouse.io/fernway/jobs/{id}"),
        status: if sent.is_some() {
            AppStatus::Submitted
        } else {
            AppStatus::Queued
        },
        proof: sent.map(|at| Proof {
            submitted_at: at,
            ..Proof::default()
        }),
        updated,
        created: updated,
        ..Application::default()
    }
}

#[test]
fn rows_carry_each_application_and_its_tracking_newest_first() {
    let a1 = app("a1", "Fernway", t0(), Some(t0()));
    let a2 = app("a2", "Halden", t0().add_secs(DAY), None);
    let a3 = app(
        "a3",
        "Loomstack",
        t0().add_secs(-DAY),
        Some(t0().add_secs(-DAY)),
    );
    let t1 = Tracking {
        application_id: "a1".into(),
        outcome: Some(Outcome::Interviewing),
        // The outcome is newer than every application's update: a1 comes first.
        outcome_at: Some(t0().add_secs(3 * DAY)),
        notes: "Spoke to the team.".into(),
        follow_up: Some("2026-11-20".into()),
        source: AppSource::Jobs,
        ..Tracking::default()
    };
    let rows = csv_rows(&[a3.clone(), a2.clone(), a1.clone()], &[t1]);
    assert_eq!(
        rows.iter().map(|r| r.company.as_str()).collect::<Vec<_>>(),
        ["Fernway", "Halden", "Loomstack"]
    );
    let r1 = &rows[0];
    assert_eq!(r1.status, AppStatus::Submitted.label());
    assert_eq!(r1.sent, "2026-11-01");
    assert_eq!(r1.outcome, "INTERVIEW");
    assert_eq!(r1.outcome_on, "2026-11-04");
    assert_eq!(r1.follow_up, "2026-11-20");
    assert_eq!(r1.source, "FROM JOBS");
    assert_eq!(r1.notes, "Spoke to the team.");
    assert_eq!(r1.url, a1.url);
    // No tracking row: empty outcome, the default source.
    let r2 = &rows[1];
    assert_eq!(r2.status, AppStatus::Queued.label());
    assert_eq!(r2.sent, "");
    assert_eq!(r2.outcome, "");
    assert_eq!(r2.source, "FROM LINK");
}

#[test]
fn the_header_follows_the_tracker_then_the_extras() {
    let csv = to_csv(&[]);
    assert!(csv.starts_with('\u{feff}'), "a UTF-8 BOM first");
    assert_eq!(
        csv.trim_start_matches('\u{feff}'),
        "date,company,role,status,location,outcome,outcome_date,follow_up,source,url,notes\r\n"
    );
    assert_eq!(CSV_HEADER.len(), CsvRow::default().cells().len());
}

#[test]
fn cells_are_quoted_per_rfc_4180() {
    let r = CsvRow {
        company: "Fernway, Inc.".into(),
        role: "Engineer \"Platform\"".into(),
        location: "Line one\nline two".into(),
        notes: "carriage\rreturn".into(),
        url: "https://fernway.example/jobs/1".into(),
        ..CsvRow::default()
    };
    let csv = to_csv(&[r]);
    let body = csv.split_once("\r\n").unwrap().1;
    assert_eq!(
        body,
        ",\"Fernway, Inc.\",\"Engineer \"\"Platform\"\"\",,\"Line one\nline two\",,,,,\
         https://fernway.example/jobs/1,\"carriage\rreturn\"\r\n"
    );
    // UTF-8 survives as is.
    let csv = to_csv(&[CsvRow {
        company: "Café Øresund".into(),
        ..CsvRow::default()
    }]);
    assert!(csv.contains(",Café Øresund,"));
}

#[test]
fn a_cell_that_a_spreadsheet_would_run_is_guarded() {
    for (value, shown) in [
        (
            "=HYPERLINK(\"http://x\")",
            "\"'=HYPERLINK(\"\"http://x\"\")\"",
        ),
        ("+1+1", "'+1+1"),
        ("-2+3", "'-2+3"),
        ("@SUM(A1)", "'@SUM(A1)"),
        ("\tcmd", "'\tcmd"),
        ("\r=1", "\"'\r=1\""),
        ("=1,2", "\"'=1,2\""),
    ] {
        let csv = to_csv(&[CsvRow {
            notes: value.into(),
            ..CsvRow::default()
        }]);
        let body = csv.split_once("\r\n").unwrap().1;
        let last = body.trim_end_matches("\r\n").rsplit_once(",,").unwrap().1;
        assert_eq!(last, shown, "{value:?}");
    }
    // Only a leading character counts.
    let csv = to_csv(&[CsvRow {
        notes: "a=b".into(),
        ..CsvRow::default()
    }]);
    assert!(csv.ends_with(",a=b\r\n"));
}
