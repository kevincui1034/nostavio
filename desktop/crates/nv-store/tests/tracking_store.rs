//! Round 3 tracking rows (`nv_store::tracking`): newest first, the computed suggestion never
//! stored, rows that follow their application, and a patch applied through the store.
//! Fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use nv_core::tracking::apply_patch;
use nv_core::{
    AppSource, Application, Outcome, Portal, PostingKey, Timestamp, Tracking, TrackingPatch,
};
use nv_store::{Store, StoreError};

fn store_with(ids: &[&str]) -> Store {
    let s = Store::open_in_memory().unwrap();
    for (i, id) in ids.iter().enumerate() {
        s.upsert_application(&Application {
            id: (*id).into(),
            posting: PostingKey::new(Portal::Greenhouse, "fernway", i.to_string()),
            ..Application::default()
        })
        .unwrap();
    }
    s
}

#[test]
fn rows_are_listed_newest_first_and_the_suggestion_is_never_stored() {
    let s = store_with(&["a", "b"]);
    let ta = s
        .ensure_tracking("a", AppSource::Pad, Timestamp::from_unix(10))
        .unwrap();
    s.ensure_tracking("b", AppSource::Jobs, Timestamp::from_unix(20))
        .unwrap();
    let ids: Vec<_> = s
        .tracking_all()
        .unwrap()
        .into_iter()
        .map(|t| t.application_id)
        .collect();
    assert_eq!(ids, ["b", "a"]);

    // A patched row moves to the front; its computed suggestion is dropped on write.
    let mut patched = apply_patch(
        &ta,
        &TrackingPatch::Outcome {
            outcome: Outcome::Interviewing,
            at: None,
        },
        Timestamp::from_unix(30),
    )
    .unwrap();
    patched.no_reply_after = Some(Timestamp::from_unix(99));
    s.upsert_tracking(&patched, Timestamp::from_unix(30))
        .unwrap();
    let all = s.tracking_all().unwrap();
    assert_eq!(all[0].application_id, "a");
    assert_eq!(all[0].outcome, Some(Outcome::Interviewing));
    assert_eq!(all[0].no_reply_after, None);
    assert_eq!(all[0].source, AppSource::Pad);
}

#[test]
fn a_row_needs_its_application() {
    let s = store_with(&[]);
    let r = s.upsert_tracking(
        &Tracking {
            application_id: "ghost".into(),
            ..Tracking::default()
        },
        Timestamp::from_unix(1),
    );
    assert!(matches!(r, Err(StoreError::NotFound { .. })), "{r:?}");
}
