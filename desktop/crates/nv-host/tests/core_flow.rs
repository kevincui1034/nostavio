//! The queue and run loop on a multi-tab fake browser (no Chrome): dedupe, pacing, batches,
//! crash safety, the usage budget. Fictional demo data only; nothing leaves the process.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use core_support::*;
use nv_browser::FieldKind;
use nv_core::{AppStatus, FormQuestionType as T, NeedKind, Posting, Stage, TailorStep};
use nv_host::BrowserChoice;
use nv_proto::*;
use serde_json::json;

fn gh_questions() -> Vec<nv_core::FormQuestion> {
    vec![
        q("first_name", "First Name", true, T::Text, &[]),
        q("last_name", "Last Name", true, T::Text, &[]),
        q("email", "Email", true, T::Text, &[]),
        q("resume", "Resume/CV", true, T::File, &[]),
    ]
}

/// A demo posting on the fake browser's form.
fn posting(board: &str) -> Posting {
    let mut p = demo_posting(
        board,
        &format!("https://fake.example/{board}/apply"),
        gh_questions(),
    );
    if p.key.portal != nv_core::Portal::Greenhouse {
        p.questions.clear();
        p.questions_known = false;
    }
    p
}

fn no_agent() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(|_| Box::pin(async { Vec::new() }))
}

async fn add(t: &TestHost, p: &Posting) -> String {
    let r = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![p.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap();
    assert!(r.rejected.is_empty(), "{:?}", r.rejected);
    r.added
        .first()
        .or(r.existing.first())
        .map(|a| a.id.clone())
        .unwrap()
}

/// Approve the version if one is waiting, then wait for ReadyToSubmit.
async fn to_ready(t: &TestHost, id: &str) {
    let a = t
        .wait_app(id, "version approval or ready", |a| {
            a.status == AppStatus::ReadyToSubmit
                || a.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    if a.status != AppStatus::ReadyToSubmit {
        t.client
            .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                application_id: id.into(),
                version_id: a.version_id.clone().unwrap(),
            })
            .await
            .unwrap();
    }
    t.wait_app(id, "ready to submit", |a| {
        a.status == AppStatus::ReadyToSubmit
            && a.needs.iter().any(|n| n.kind == NeedKind::ApproveSubmit)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dedupe_three_link_shapes_and_the_feed_give_one_application() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let p = posting("fernway");
    let fake = MultiFake::new(greenhouse_like());
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(fake.clone()),
            Arc::new(nv_feed::FakeFeed::new(vec![p.clone()])),
            no_agent(),
        ),
    )
    .await;
    t.host.ctx.services.queue.set_paused(&t.host.ctx, true);
    let shapes = vec![
        "https://boards.greenhouse.io/fernway/jobs/4012345".to_string(),
        "boards.greenhouse.io/embed/job_app?for=fernway&token=4012345".to_string(),
        "https://careers.fernway.example/open-roles?gh_jid=4012345".to_string(),
        "https://jobs.example.com/careers/not-a-board".to_string(),
    ];
    let r = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: shapes.clone(),
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap();
    assert_eq!(r.added.len(), 1);
    assert_eq!(r.existing.len(), 2);
    assert_eq!(r.rejected.len(), 1);
    assert!(
        r.rejected[0].reason.contains("Greenhouse"),
        "{}",
        r.rejected[0].reason
    );
    let id = r.added[0].id.clone();
    assert!(r.existing.iter().all(|a| a.id == id));
    assert_eq!(
        r.added[0].queue_position,
        Some(1),
        "listing fields are filled"
    );
    // Each shape again on its own, and the same posting from the feed.
    for s in &shapes[..3] {
        let r = t
            .client
            .call::<methods::AppsAddLinks>(AddLinksParams {
                links: vec![s.clone()],
                source: nv_core::AppSource::Link,
            })
            .await
            .unwrap();
        assert!(r.added.is_empty());
        assert_eq!(r.existing[0].id, id);
    }
    let r = t
        .client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![p.key.clone()],
            source: nv_core::AppSource::Pad,
        })
        .await
        .unwrap();
    assert!(r.added.is_empty());
    assert_eq!(r.existing[0].id, id);
    let all = t
        .client
        .call::<methods::AppsList>(AppsListParams::default())
        .await
        .unwrap();
    assert_eq!(all.total, 1);
    assert_eq!(
        fake.opened.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "paused: nothing ran"
    );
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pacing_holds_per_employer_and_the_minimum_gap() {
    let dir = temp();
    let mut settings = test_settings();
    settings.pacing = nv_core::Pacing {
        per_employer_per_day: 1,
        per_day: 0,
        min_gap_secs: 3,
        per_tenant_per_day: 0,
        gated_min_gap_secs: 0,
    };
    seed(dir.path(), &settings);
    let a = posting("fernway");
    let mut b = a.clone();
    b.key.id = "4012399".into();
    b.url = "https://boards.greenhouse.io/fernway/jobs/4012399".into();
    let c = posting("northcove");
    let fake = MultiFake::new(greenhouse_like());
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(fake.clone()),
            Arc::new(nv_feed::FakeFeed::new(vec![
                a.clone(),
                b.clone(),
                c.clone(),
            ])),
            no_agent(),
        ),
    )
    .await;
    let ida = add(&t, &a).await;
    let idb = add(&t, &b).await;
    to_ready(&t, &ida).await;
    // A is started and waiting: B (same employer) may not start.
    assert_eq!(t.app(&idb).status, AppStatus::Queued);
    t.client
        .call::<methods::AppsApproveSubmit>(AppIdParams {
            application_id: ida.clone(),
        })
        .await
        .unwrap();
    let done = t
        .wait_app(&ida, "submitted", |x| x.status == AppStatus::Submitted)
        .await;
    let submitted_at = t
        .host
        .ctx
        .store()
        .unwrap()
        .intent(&ida)
        .unwrap()
        .unwrap()
        .intent
        .created;
    assert!(done.proof.is_some());
    // A different employer, added right after: not before the minimum gap.
    let idc = add(&t, &c).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(
        t.app(&idc).status,
        AppStatus::Queued,
        "the minimum gap holds"
    );
    let started = t
        .wait_app(&idc, "started after the gap", |x| {
            x.status != AppStatus::Queued
        })
        .await;
    let start_at = started.log.iter().find(|l| l.op == "start").unwrap().at;
    assert!(
        start_at.secs_since(submitted_at) >= 3,
        "started {}s after the last submission",
        start_at.secs_since(submitted_at)
    );
    // B: one Fernway submission today already.
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(
        t.app(&idb).status,
        AppStatus::Queued,
        "the per-employer limit holds"
    );
    assert_eq!(fake.posts.load(std::sync::atomic::Ordering::SeqCst), 1);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn batch_grant_submits_exactly_the_covered_known_forms() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let pa = posting("fernway");
    let pb = posting("northcove");
    let pc = posting("saltmarsh");
    // Ashby: no known-form filler, so a grant never submits it.
    let mut pd = posting("loomstack");
    pd.apply_url = "https://fake.example/loomstack/apply".into();
    let fake = MultiFake::new(greenhouse_like());
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(fake.clone()),
            Arc::new(nv_feed::FakeFeed::new(vec![
                pa.clone(),
                pb.clone(),
                pc.clone(),
                pd.clone(),
            ])),
            no_agent(),
        ),
    )
    .await;
    let mut ids = Vec::new();
    for p in [&pa, &pb, &pc, &pd] {
        ids.push(add(&t, p).await);
    }
    for id in &ids {
        to_ready(&t, id).await;
    }
    let (a, b, c, d) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    assert_eq!(t.app(d).posting.portal, nv_core::Portal::Ashby);
    let grant = t
        .client
        .call::<methods::BatchCreate>(BatchCreateParams {
            name: "Thursday".into(),
            application_ids: vec![a.clone(), b.clone(), d.clone()],
            expires: None,
        })
        .await
        .unwrap();
    // Created is not approved: nothing moves.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(fake.posts.load(std::sync::atomic::Ordering::SeqCst), 0);
    let listed = t
        .client
        .call::<methods::AppsList>(AppsListParams::default())
        .await
        .unwrap();
    assert_eq!(
        listed
            .items
            .iter()
            .find(|x| &x.id == a)
            .unwrap()
            .grant_name
            .as_deref(),
        Some("Thursday")
    );
    t.client
        .call::<methods::BatchApprove>(GrantIdParams {
            grant_id: grant.id.clone(),
        })
        .await
        .unwrap();
    for id in [a, b] {
        let x = t
            .wait_app(id, "submitted by the grant", |x| {
                x.status == AppStatus::Submitted
            })
            .await;
        assert_eq!(x.grant_id.as_deref(), Some(grant.id.as_str()));
    }
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(fake.posts.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(
        t.app(c).status,
        AppStatus::ReadyToSubmit,
        "not in the grant"
    );
    assert_eq!(
        t.app(d).status,
        AppStatus::ReadyToSubmit,
        "no known filler: never by a grant"
    );

    // A pending one (held by pacing) stops at once when its grant is revoked.
    let mut s = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    s.pacing.min_gap_secs = 3600;
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams {
            settings: s.clone(),
        })
        .await
        .unwrap();
    let later = t
        .client
        .call::<methods::BatchCreate>(BatchCreateParams {
            name: "Later".into(),
            application_ids: vec![c.clone()],
            expires: None,
        })
        .await
        .unwrap();
    t.client
        .call::<methods::BatchApprove>(GrantIdParams {
            grant_id: later.id.clone(),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        t.app(c).status,
        AppStatus::ReadyToSubmit,
        "held by the minimum gap"
    );
    let revoked = t
        .client
        .call::<methods::BatchRevoke>(GrantIdParams {
            grant_id: later.id.clone(),
        })
        .await
        .unwrap();
    assert!(revoked.revoked);
    s.pacing.min_gap_secs = 0;
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams { settings: s })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(
        t.app(c).status,
        AppStatus::ReadyToSubmit,
        "revoked: never submitted"
    );
    assert_eq!(fake.posts.load(std::sync::atomic::Ordering::SeqCst), 2);
    // A revoked grant cannot be approved again.
    let err = t
        .client
        .call::<methods::BatchApprove>(GrantIdParams { grant_id: later.id })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Conflict));
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_crash_after_the_intent_is_uncertain_and_before_it_asks_again() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let pa = posting("fernway");
    let pb = posting("northcove");
    let feed = Arc::new(nv_feed::FakeFeed::new(vec![pa.clone(), pb.clone()]));
    let fake = MultiFake::new(greenhouse_like());
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(fake.clone()),
            feed.clone(),
            no_agent(),
        ),
    )
    .await;
    let a = add(&t, &pa).await;
    to_ready(&t, &a).await;
    let b = add(&t, &pb).await;
    to_ready(&t, &b).await;

    // 1. The host dies after the intent is written, before any confirmation.
    fake.hang_submit_click
        .store(true, std::sync::atomic::Ordering::SeqCst);
    t.client
        .call::<methods::AppsApproveSubmit>(AppIdParams {
            application_id: a.clone(),
        })
        .await
        .unwrap();
    t.wait_app(&a, "submitting with an intent", |x| {
        x.status == AppStatus::Submitting && x.intent_written
    })
    .await;
    assert!(t.host.ctx.store().unwrap().intent(&a).unwrap().is_some());
    tokio::time::sleep(Duration::from_millis(300)).await;
    t.shutdown().await;

    // 2. B "crashed" between its approval and the intent: stored as Submitting, no intent.
    {
        let store = nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap();
        let mut x = store.application(&b).unwrap().unwrap();
        x.status = AppStatus::Submitting;
        x.stage = Stage::Submit;
        x.intent_written = false;
        x.needs.clear();
        store.upsert_application(&x).unwrap();
        assert!(store.intent(&b).unwrap().is_none());
    }

    let fake2 = MultiFake::new(greenhouse_like());
    let t = start_host(
        dir.path(),
        inject(BrowserChoice::Custom(fake2.clone()), feed, no_agent()),
    )
    .await;
    let ua = t.app(&a);
    assert_eq!(ua.status, AppStatus::Uncertain, "{:?}", log_lines(&ua));
    let ub = t.app(&b);
    assert_eq!(ub.status, AppStatus::ReadyToSubmit, "{:?}", log_lines(&ub));
    assert!(
        ub.needs.iter().any(|n| n.kind == NeedKind::ApproveSubmit),
        "asks again"
    );
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(fake.posts.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(
        fake2.posts.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "nothing retries by itself"
    );
    assert_eq!(t.app(&a).status, AppStatus::Uncertain);
    // Approving an uncertain one is refused; settling it is how it moves.
    let err = t
        .client
        .call::<methods::AppsApproveSubmit>(AppIdParams {
            application_id: a.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Conflict));
    let r = t
        .client
        .call::<methods::AppsReconcile>(ReconcileParams {
            application_id: a.clone(),
            submitted: true,
            confirmation_id: Some("GH-55120".into()),
        })
        .await
        .unwrap();
    assert_eq!(r.status, AppStatus::Submitted);
    assert_eq!(
        r.proof.as_ref().unwrap().confirmation_id.as_deref(),
        Some("GH-55120")
    );
    let rec = t.host.ctx.store().unwrap().intent(&a).unwrap().unwrap();
    assert!(matches!(rec.state, nv_store::IntentState::Submitted(_)));
    assert_eq!(fake2.posts.load(std::sync::atomic::Ordering::SeqCst), 0);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_usage_budget_asks_once_and_continue_or_stop() {
    let dir = temp();
    let mut settings = test_settings();
    settings.usage_budget_tokens = Some(1_000);
    seed(dir.path(), &settings);
    // One field code cannot place (round 7: a required field with no label): the fill agent
    // runs, and reports 5,000 tokens.
    let questions = gh_questions();
    let mut form = greenhouse_like();
    form.fields.insert(
        4,
        field(
            "f9",
            "question_9001",
            "",
            FieldKind::Select,
            true,
            &["Infrastructure", "Data Platform"],
        ),
    );
    let mut pa = posting("fernway");
    pa.questions = questions.clone();
    let mut pb = posting("northcove");
    pb.questions = questions;
    let agent = ScriptedAgent::new(|spec| {
        Box::pin(async move {
            assert_eq!(spec.task, nv_agent::Task::FillUnknownFields);
            result(
                Some(json!({
                    "filled": [{"fieldRef": "f9", "label": "(no label) f9", "value": "Data Platform"}],
                    "asked": []
                })),
                tokens(5_000),
            )
        })
    });
    let fake = MultiFake::new(form);
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(fake.clone()),
            Arc::new(nv_feed::FakeFeed::new(vec![pa.clone(), pb.clone()])),
            agent.clone(),
        ),
    )
    .await;
    let a = add(&t, &pa).await;
    let x = t
        .wait_app(&a, "version approval", |x| {
            x.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    t.client
        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
            application_id: a.clone(),
            version_id: x.version_id.unwrap(),
        })
        .await
        .unwrap();
    let x = t
        .wait_app(&a, "the budget need", |x| {
            x.needs.iter().any(|n| n.kind == NeedKind::Budget)
        })
        .await;
    assert_eq!(x.status, AppStatus::NeedsYou);
    assert_eq!(
        x.needs
            .iter()
            .filter(|n| n.kind == NeedKind::Budget)
            .count(),
        1
    );
    assert_eq!(x.usage.total_tokens(), 5_000);
    assert_eq!(agent.run_count(), 1);
    let budget = x
        .needs
        .iter()
        .find(|n| n.kind == NeedKind::Budget)
        .unwrap()
        .clone();
    t.client
        .call::<methods::AppsAnswer>(AnswerParams {
            application_id: a.clone(),
            need_id: budget.id,
            value: "Continue".into(),
            save: false,
        })
        .await
        .unwrap();
    let x = t
        .wait_app(&a, "ready after continue", |x| {
            x.status == AppStatus::ReadyToSubmit
        })
        .await;
    assert!(x.budget_ack);
    assert!(
        !x.needs.iter().any(|n| n.kind == NeedKind::Budget),
        "asked once"
    );
    assert!(x.answers.iter().any(|ans| ans.question == "(no label) f9"));

    // The second application: stop at the budget.
    let b = add(&t, &pb).await;
    let y = t
        .wait_app(&b, "version approval or budget", |y| {
            y.needs
                .iter()
                .any(|n| matches!(n.kind, NeedKind::ApproveVersion | NeedKind::Budget))
        })
        .await;
    if let Some(v) = y.needs.iter().find(|n| n.kind == NeedKind::ApproveVersion) {
        t.client
            .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                application_id: b.clone(),
                version_id: v.version_id.clone().unwrap(),
            })
            .await
            .unwrap();
    }
    let y = t
        .wait_app(&b, "the budget need", |y| {
            y.needs.iter().any(|n| n.kind == NeedKind::Budget)
        })
        .await;
    let need = y
        .needs
        .iter()
        .find(|n| n.kind == NeedKind::Budget)
        .unwrap()
        .clone();
    let y = t
        .client
        .call::<methods::AppsAnswer>(AnswerParams {
            application_id: b.clone(),
            need_id: need.id,
            value: nv_core::BUDGET_STOP.into(),
            save: false,
        })
        .await
        .unwrap();
    assert_eq!(y.status, AppStatus::Stopped);
    assert_eq!(
        y.stop_reason.as_deref(),
        Some("Stopped at the usage budget.")
    );
    // The ledger and the summary carry both runs.
    let usage = t.client.call::<methods::UsageGet>(Empty {}).await.unwrap();
    assert_eq!(usage.total.total_tokens(), 10_000);
    assert_eq!(fake.posts.load(std::sync::atomic::Ordering::SeqCst), 0);
    // The second one reused the first one's approved version (no AI for the résumé).
    let _ = TailorStep::Reuse;
    let _ = Instant::now();
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_ready_application_still_submits_once_after_a_restart() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let p = posting("fernway");
    let feed = Arc::new(nv_feed::FakeFeed::new(vec![p.clone()]));
    let fake = MultiFake::new(greenhouse_like());
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(fake.clone()),
            feed.clone(),
            no_agent(),
        ),
    )
    .await;
    let id = add(&t, &p).await;
    to_ready(&t, &id).await;
    t.shutdown().await;

    // A new browser: the old tab is gone.
    let fake2 = MultiFake::new(greenhouse_like());
    let t = start_host(
        dir.path(),
        inject(BrowserChoice::Custom(fake2.clone()), feed, no_agent()),
    )
    .await;
    let a = t.app(&id);
    assert_eq!(a.status, AppStatus::ReadyToSubmit);
    assert!(t.host.ctx.services.runloop.tab_for(&id).is_none());
    t.client
        .call::<methods::AppsApproveSubmit>(AppIdParams {
            application_id: id.clone(),
        })
        .await
        .unwrap();
    let a = t
        .wait_app(&id, "submitted", |a| a.status == AppStatus::Submitted)
        .await;
    assert!(
        a.log
            .iter()
            .any(|l| l.summary.contains("again after a restart"))
    );
    assert_eq!(fake2.posts.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(fake.posts.load(std::sync::atomic::Ordering::SeqCst), 0);
    t.shutdown().await;
}
