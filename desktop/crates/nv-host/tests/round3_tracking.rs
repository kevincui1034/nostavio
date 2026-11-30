//! Round 3: the tracking hooks, on a fake browser (no Chrome). Creating an application creates
//! its tracking row with the source (and an unfrozen snapshot of the posting); the submit intent
//! freezes the snapshot; the recorded proof makes the outcome `Waiting`. Fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::Arc;

use core_support::*;
use nv_core::{AppSource, AppStatus, FormQuestionType as T, NeedKind, Outcome};
use nv_host::BrowserChoice;
use nv_proto::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tracking_hooks_follow_an_application_to_its_proof() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let p = demo_posting(
        "fernway",
        "https://fake.example/fernway/apply",
        vec![
            q("first_name", "First Name", true, T::Text, &[]),
            q("last_name", "Last Name", true, T::Text, &[]),
            q("email", "Email", true, T::Text, &[]),
            q("resume", "Resume/CV", true, T::File, &[]),
        ],
    );
    let feed = Arc::new(nv_feed::FakeFeed::new(vec![p.clone()]));
    let fake = MultiFake::new(greenhouse_like());
    let agent = ScriptedAgent::new(|_| Box::pin(async { Vec::new() }));
    let t = start_host(
        dir.path(),
        inject(BrowserChoice::Custom(fake.clone()), feed, agent),
    )
    .await;

    // Created from the Jobs page: the row carries the source, nothing is decided yet, and the
    // posting is snapshotted (not frozen).
    let added = t
        .client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![p.key.clone()],
            source: AppSource::Jobs,
        })
        .await
        .unwrap();
    let id = added.added[0].id.clone();
    let row = t.host.ctx.store().unwrap().tracking(&id).unwrap().unwrap();
    assert_eq!(row.source, AppSource::Jobs);
    assert_eq!(row.outcome, None);
    let snap = t.host.ctx.store().unwrap().snapshot(&id).unwrap().unwrap();
    assert!(!snap.frozen);
    assert_eq!(snap.posting.key, p.key);

    // To approval, then submit.
    let a = t
        .wait_app(&id, "version approval or ready", |a| {
            a.status == AppStatus::ReadyToSubmit
                || a.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    if a.status != AppStatus::ReadyToSubmit {
        t.client
            .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                application_id: id.clone(),
                version_id: a.version_id.clone().unwrap(),
            })
            .await
            .unwrap();
    }
    t.wait_app(&id, "ready to submit", |a| {
        a.status == AppStatus::ReadyToSubmit
    })
    .await;
    // Before the intent: still not frozen, still no outcome.
    assert!(
        !t.host
            .ctx
            .store()
            .unwrap()
            .snapshot(&id)
            .unwrap()
            .unwrap()
            .frozen
    );
    t.client
        .call::<methods::AppsApproveSubmit>(AppIdParams {
            application_id: id.clone(),
        })
        .await
        .unwrap();
    let done = t
        .wait_app(&id, "submitted", |a| a.status == AppStatus::Submitted)
        .await;
    let proof_at = done.proof.as_ref().unwrap().submitted_at;

    // The intent froze the snapshot; the proof set Waiting at the proof's time.
    let snap = t.host.ctx.store().unwrap().snapshot(&id).unwrap().unwrap();
    assert!(snap.frozen);
    let row = t.host.ctx.store().unwrap().tracking(&id).unwrap().unwrap();
    assert_eq!(row.outcome, Some(Outcome::Waiting));
    assert_eq!(row.outcome_at, Some(proof_at));
    assert_eq!(row.history.len(), 1);
    assert_eq!(row.source, AppSource::Jobs);

    // Served on the wire.
    let listed = t
        .client
        .call::<methods::TrackingList>(Empty {})
        .await
        .unwrap();
    assert!(
        listed
            .iter()
            .any(|r| r.application_id == id && r.outcome == Some(Outcome::Waiting))
    );
    let wire = t
        .client
        .call::<methods::AppsSnapshot>(AppIdParams {
            application_id: id.clone(),
        })
        .await
        .unwrap();
    assert!(wire.frozen);
    assert_eq!(fake.posts.load(std::sync::atomic::Ordering::SeqCst), 1);
    t.shutdown().await;
}
