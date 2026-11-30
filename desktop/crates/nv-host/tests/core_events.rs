//! Browser events (a blocked submit, a dialog, a tab closed by someone else), the feed sweep
//! with a closed posting, the system status and the profile setup, and recovery of an
//! application that was mid-run when the host stopped. Fake browser and feed; no Chrome.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use core_support::*;
use nv_browser::Browser as _;
use nv_core::{AppStatus, FormQuestionType as T, NeedKind, Posting, Stage};
use nv_host::BrowserChoice;
use nv_proto::*;

fn posting(board: &str) -> Posting {
    demo_posting(
        board,
        &format!("https://fake.example/{board}/apply"),
        vec![
            q("first_name", "First Name", true, T::Text, &[]),
            q("last_name", "Last Name", true, T::Text, &[]),
            q("email", "Email", true, T::Text, &[]),
            q("resume", "Resume/CV", true, T::File, &[]),
        ],
    )
}

fn no_agent() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(|_| Box::pin(async { Vec::new() }))
}

async fn ready(t: &TestHost, p: &Posting) -> String {
    let id = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![p.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap()
        .added[0]
        .id
        .clone();
    let a = t
        .wait_app(&id, "version or ready", |a| {
            a.status == AppStatus::ReadyToSubmit
                || a.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    if let Some(v) = a.needs.iter().find(|n| n.kind == NeedKind::ApproveVersion) {
        t.client
            .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                application_id: id.clone(),
                version_id: v.version_id.clone().unwrap(),
            })
            .await
            .unwrap();
    }
    t.wait_app(&id, "ready", |a| a.status == AppStatus::ReadyToSubmit)
        .await;
    id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blocked_submits_dialogs_and_closed_tabs() {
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
    let id = ready(&t, &p).await;
    let tab = t.host.ctx.services.runloop.tab_for(&id).unwrap();

    // The page tries to submit without an approval: the gate holds it; it is logged, nothing else.
    fake.click(&tab, "b1").await.unwrap();
    let a = t
        .wait_app(&id, "the gate line", |a| {
            a.log.iter().any(|l| l.op == "gate")
        })
        .await;
    assert_eq!(a.status, AppStatus::ReadyToSubmit);
    assert_eq!(fake.posts.load(Ordering::SeqCst), 0);
    assert_eq!(fake.blocked.load(Ordering::SeqCst), 1);

    // A JavaScript dialog: a need, answered on the page only after the user responds.
    fake.dialog(&tab, "Leave this page? Changes may not be saved.");
    let a = t
        .wait_app(&id, "the dialog need", |a| {
            a.needs.iter().any(|n| n.kind == NeedKind::SystemDialog)
        })
        .await;
    assert_eq!(a.status, AppStatus::NeedsYou);
    assert!(
        fake.dialogs.lock().unwrap().is_empty(),
        "not answered before the user"
    );
    let need = a
        .needs
        .iter()
        .find(|n| n.kind == NeedKind::SystemDialog)
        .unwrap()
        .clone();
    t.client
        .call::<methods::AppsAnswer>(AnswerParams {
            application_id: id.clone(),
            need_id: need.id,
            value: "Cancel".into(),
            save: false,
        })
        .await
        .unwrap();
    t.wait_app(&id, "ready again", |a| a.status == AppStatus::ReadyToSubmit)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(fake.dialogs.lock().unwrap().clone(), vec![(false, None)]);

    // Someone closes the tab: the application stops with a reason.
    fake.close(&tab).await.unwrap();
    let a = t
        .wait_app(&id, "stopped", |a| a.status == AppStatus::Stopped)
        .await;
    assert_eq!(
        a.stop_reason.as_deref(),
        Some("The application's tab was closed.")
    );
    assert_eq!(a.run_started, None, "a first run counts from its creation");
    let stopped_at = a.updated;
    // Retry queues it again from the start.
    let a = t
        .client
        .call::<methods::AppsRetry>(AppIdParams {
            application_id: id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(a.status, AppStatus::Queued);
    // Round 5 correction: its clock starts from the retry, not the first start.
    let began = a.run_started.expect("a retried run says when it began");
    assert!(began >= stopped_at && began > a.created, "{began:?}");
    // The run's own events keep it.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let stored = t
        .host
        .ctx
        .store()
        .unwrap()
        .application(&id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.run_started, Some(began));
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_feed_sweeps_ranks_and_closes() {
    let dir = temp();
    let settings = test_settings();
    seed(dir.path(), &settings);
    let a = posting("fernway");
    let b = posting("northcove");
    let feed = SwapFeed::new(vec![a.clone(), b.clone()]);
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(MultiFake::new(greenhouse_like())),
            feed.clone(),
            no_agent(),
        ),
    )
    .await;
    t.host.ctx.services.queue.set_paused(&t.host.ctx, true);
    t.client
        .call::<methods::RolesRefresh>(Empty {})
        .await
        .unwrap();
    // A second refresh while one runs does not start another.
    t.client
        .call::<methods::RolesRefresh>(Empty {})
        .await
        .unwrap();
    let mut roles = RolesPage::default();
    for _ in 0..100 {
        roles = t
            .client
            .call::<methods::RolesList>(RolesListParams::default())
            .await
            .unwrap();
        if roles.updated_at.is_some() && !t.host.ctx.services.feed.is_running() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(roles.updated_at.is_some());
    assert!(roles.total >= 1, "ranked: {}", roles.total);
    assert_eq!(roles.boards, settings.boards.len() as u32);
    assert!(feed.lists.load(Ordering::SeqCst) <= 2 * settings.boards.len() as u32);

    // Queue Northcove, then its posting disappears from the board.
    let id = t
        .client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![b.key.clone()],
            source: nv_core::AppSource::Pad,
        })
        .await
        .unwrap()
        .added[0]
        .id
        .clone();
    feed.set(vec![a.clone()]);
    t.client
        .call::<methods::RolesRefresh>(Empty {})
        .await
        .unwrap();
    let x = t
        .wait_app(&id, "stopped as closed", |x| x.status == AppStatus::Stopped)
        .await;
    assert_eq!(x.stop_reason.as_deref(), Some("Posting closed"));
    let roles = t
        .client
        .call::<methods::RolesList>(RolesListParams::default())
        .await
        .unwrap();
    assert!(
        roles.items.iter().all(|r| r.posting.key != b.key),
        "a closed posting is not ranked"
    );
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn status_setup_and_recovery_mid_run() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let p = posting("fernway");
    // An application that was reading its posting when the host stopped.
    {
        let store = nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap();
        store.upsert_posting(&p).unwrap();
        let app = nv_core::Application {
            id: "app-mid".into(),
            posting: p.key.clone(),
            company: p.company.clone(),
            role: p.role.clone(),
            url: p.url.clone(),
            status: AppStatus::Working,
            stage: Stage::Read,
            intent_written: false,
            ..Default::default()
        };
        store.upsert_application(&app).unwrap();
    }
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
    let a = t
        .wait_app("app-mid", "resumed to the version", |a| {
            a.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    assert!(a.log.iter().any(|l| l.op == "recover"));

    let st = t.client.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert!(st.claude.found);
    assert_eq!(st.claude.signed_in, Some(true));
    assert_eq!(st.claude.method.as_deref(), Some("subscription"));
    assert!(!st.queue.paused);
    let profile = t
        .client
        .call::<methods::SetupChromeProfile>(Empty {})
        .await
        .unwrap();
    assert!(profile.profile_ready);
    assert!(t.host.ctx.data.chrome_profile().is_dir());
    t.host.ctx.services.queue.set_paused(&t.host.ctx, true);
    let st = t.client.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert!(st.queue.paused);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_takeover_holds_the_fill_until_the_hand_back() {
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
    let id = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![p.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap()
        .added[0]
        .id
        .clone();
    let a = t
        .wait_app(&id, "version approval", |a| {
            a.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    let ctx = t.host.ctx.clone();
    let rl = &ctx.services.runloop;
    // The takeover service's seam.
    let x = rl
        .apply(&ctx, &a, nv_core::AppEvent::TakeoverStarted)
        .await
        .unwrap();
    assert!(x.taken_over);
    t.client
        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
            application_id: id.clone(),
            version_id: a.version_id.clone().unwrap(),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    let x = t.app(&id);
    assert_eq!((x.status, x.stage), (AppStatus::Working, Stage::Fill));
    assert_eq!(
        x.held.len(),
        1,
        "the fill is held while the user has the tab"
    );
    assert!(x.answers.is_empty(), "nothing was typed");
    rl.apply(&ctx, &x, nv_core::AppEvent::TakeoverEnded)
        .await
        .unwrap();
    let x = t
        .wait_app(&id, "filled after the hand back", |x| {
            x.status == AppStatus::ReadyToSubmit
        })
        .await;
    assert!(!x.taken_over);
    assert!(x.answers.iter().any(|a| a.question == "Email"));
    drop(ctx);
    t.shutdown().await;
}
