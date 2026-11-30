//! Round 3 (§8): crash safety on the Workday-like replica. The host is stopped (a) after step 3,
//! (b) after the approval and the written intent but before the submit click, (c) after the click
//! but before the confirmation; each time a new host starts on the same data folder and the same
//! replica site. (a) resumes from the site's own draft without duplicate rows and re-verifies;
//! (b) and (c) end as the flow table says (an intent without proof is `Uncertain`); the site
//! never receives a second submit.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod wizard_support;

use std::time::Duration;

use nv_core::{AppStatus, NeedKind, TenantTrust};
use nv_host::run::wizard::HOLD_KV;
use nv_host::sandbox::{Family, PostKind, WizardPosting};
use nv_proto::*;
use wizard_support::*;

/// Clear the test hold in a stopped host's database (so the restarted host does not hold).
fn clear_hold(rig: &Rig) {
    let store = nv_store::Store::open(&rig.dir.join(nv_store::DB_FILE)).unwrap();
    store.kv_set(HOLD_KV, "").unwrap();
}

fn step_saves(rig: &Rig, step: u8) -> usize {
    rig.site
        .posts_for(Family::Workday)
        .iter()
        .filter(|p| p.kind == PostKind::StepSave && p.path.ends_with(&format!("/step/{step}")))
        .count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_crash_never_causes_a_second_submit() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let family = Family::Workday;
    let w = WizardPosting::of(family);
    let mut rig = Rig::start(None).await;
    rig.qualify(family);
    rig.set_trust(
        family,
        TenantTrust {
            auto_advance: true,
            auto_submit: true,
        },
    )
    .await
    .unwrap();
    rig.site.sign_in(family, w.tenant);

    // (a) Stopped right after step 3 was recorded.
    rig.set_hold("after_step:3");
    let id = rig.add(family).await;
    // Step 3 finished (`StepFilled`; `wizard` already reads 3 when step 3 is only reached).
    rig.until(&id, "step 3 done", |a| {
        a.log.iter().any(|l| l.summary.starts_with("Filled step 3"))
    })
    .await;
    rig.stop_host().await;
    clear_hold(&rig);
    assert_eq!(rig.site.draft_step(family, w.tenant, w.id), Some(4));
    let parses = rig.site.counts(family).parses;
    rig.restart(None).await;
    let a = rig
        .until(&id, "the approval after the restart", |a| {
            a.status == AppStatus::ReadyToSubmit && need(a, NeedKind::ApproveSubmit).is_some()
        })
        .await;
    assert!(
        a.log.iter().any(|l| l.op == "recover"),
        "the restart was a recovery: {}",
        log_of(&a)
    );
    let c = rig.site.counts(family);
    assert_eq!(
        c.parses, parses,
        "the résumé was not parsed again (no duplicate rows)"
    );
    assert_eq!(c.uploads, 1);
    for step in 1..=3 {
        assert_eq!(step_saves(&rig, step), 1, "step {step} was not saved again");
    }
    assert_eq!(c.submits, 0);

    // (b) Stopped after the approval and the intent, before the click.
    rig.set_hold("before_click");
    rig.approve_submit(&id).await;
    rig.until(&id, "submitting with the intent written", |a| {
        a.status == AppStatus::Submitting && a.intent_written
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(rig.site.counts(family).submits, 0);
    rig.stop_host().await;
    clear_hold(&rig);
    rig.restart(None).await;
    let a = rig
        .until(&id, "uncertain after the restart", |a| {
            a.status == AppStatus::Uncertain
        })
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(rig.site.counts(family).submits, 0, "{}", log_of(&a));
    // The user checks the site: not submitted. A fresh run, a fresh approval.
    rig.client
        .call::<methods::AppsReconcile>(ReconcileParams {
            application_id: id.clone(),
            submitted: false,
            confirmation_id: None,
        })
        .await
        .unwrap();
    rig.client
        .call::<methods::AppsRetry>(AppIdParams {
            application_id: id.clone(),
        })
        .await
        .unwrap();
    rig.until(&id, "the approval again", |a| {
        a.status == AppStatus::ReadyToSubmit && need(a, NeedKind::ApproveSubmit).is_some()
    })
    .await;
    assert_eq!(rig.site.counts(family).submits, 0);

    // (c) Stopped after the click, before the confirmation.
    rig.set_hold("after_click");
    rig.approve_submit(&id).await;
    let start = std::time::Instant::now();
    while rig.site.counts(family).submits == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "no submit arrived"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    rig.stop_host().await;
    clear_hold(&rig);
    rig.restart(None).await;
    let a = rig
        .until(&id, "uncertain after the restart", |a| {
            a.status == AppStatus::Uncertain
        })
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        rig.site.counts(family).submits,
        1,
        "never a second submit: {}",
        log_of(&a)
    );
    assert_eq!(rig.app(&id).status, AppStatus::Uncertain);
    rig.finish().await;
}
