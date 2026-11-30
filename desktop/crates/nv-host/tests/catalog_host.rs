//! The jobs catalog through the host (round 3, §2.3, §3, §5.5): a sweep on a fake feed builds
//! the catalog; `roles.list` served from it equals what `rank` gave for the same postings;
//! `jobs.search` (with facets), `jobs.points`, `jobs.get`, `jobs.mark`, `jobs.seen`; the
//! stability rule across sweeps; a preference change re-ranks; a board drop closes; the backfill
//! of a pre-round-3 store folds in the retired `closed_postings` list. No network.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use core_support::*;
use nv_core::{JobMarkAction, JobState, Posting, PostingKey, Timestamp};
use nv_host::BrowserChoice;
use nv_proto::*;

fn no_agent() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(|_| Box::pin(async { Vec::new() }))
}

/// The demo's feed postings, as a board would list them.
fn postings() -> Vec<Posting> {
    nv_core::demo::workspace().postings
}

async fn host(dir: &std::path::Path, feed: Arc<SwapFeed>) -> TestHost {
    let t = start_host(
        dir,
        inject(
            BrowserChoice::Custom(MultiFake::new(greenhouse_like())),
            feed,
            no_agent(),
        ),
    )
    .await;
    t.host.ctx.services.queue.set_paused(&t.host.ctx, true);
    t
}

/// Sweep now and wait for it (and the backfill) to finish.
async fn sweep(t: &TestHost) {
    let ctx = &t.host.ctx;
    ctx.services.feed.sweep_once(ctx).await;
}

async fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let started = Instant::now();
    while !f() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_builds_the_catalog_and_roles_list_is_ranks_order() {
    let dir = temp();
    let settings = test_settings();
    seed(dir.path(), &settings);
    let feed = SwapFeed::new(postings());
    let t = host(dir.path(), feed.clone()).await;
    sweep(&t).await;

    let roles = t
        .client
        .call::<methods::RolesList>(RolesListParams { page: 0, size: 50 })
        .await
        .unwrap();
    let ranked_at = roles.updated_at.expect("ranked");
    // What `rank` gives the same stored postings at the same moment: same items, same order.
    let (stored, skills) = {
        let s = t.host.ctx.store().unwrap();
        (s.postings().unwrap(), s.skills().unwrap())
    };
    let want = nv_core::rank(&stored, &settings.preferences, &skills, ranked_at);
    assert!(!want.is_empty());
    assert_eq!(roles.total as usize, want.len());
    assert_eq!(
        roles
            .items
            .iter()
            .map(|r| r.posting.key.clone())
            .collect::<Vec<_>>(),
        want.iter()
            .map(|r| r.posting.key.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(roles.items, want);
    assert_eq!(roles.boards, settings.boards.len() as u32);
    // Paging.
    let page = t
        .client
        .call::<methods::RolesList>(RolesListParams { page: 1, size: 3 })
        .await
        .unwrap();
    assert_eq!(page.items, want[3..6.min(want.len())].to_vec());

    // The Jobs page: every posting has a row; ruled-out ones are kept with a note.
    let all = t
        .client
        .call::<methods::JobsSearch>(JobsSearchParams {
            filters: nv_core::JobFilters {
                eligibility: nv_core::Eligibility::All,
                ..Default::default()
            },
            facets: true,
            limit: 100,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(all.total as usize, postings().len());
    assert!(all.rev > 0);
    let facets = all.facets.expect("facets asked for");
    assert!(!facets.work_mode.is_empty() && !facets.company.is_empty());
    let ruled: Vec<_> = all.items.iter().filter(|c| c.hard_rule.is_some()).collect();
    assert_eq!(ruled.len(), postings().len() - want.len());
    assert!(ruled.iter().all(|c| !c.hard_note.is_empty()));
    let found = t
        .client
        .call::<methods::JobsSearch>(JobsSearchParams {
            query: "fernw".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(found.items.iter().any(|c| c.company == "Fernway"));
    let points = t
        .client
        .call::<methods::JobsPoints>(JobsPointsParams::default())
        .await
        .unwrap();
    assert_eq!(points.len(), want.len());

    // The detail.
    let key = want[0].posting.key.clone();
    let d = t
        .client
        .call::<methods::JobsGet>(JobKeyParams { key: key.clone() })
        .await
        .unwrap();
    assert_eq!(d.card.key, key);
    assert!(!d.sections.is_empty());
    assert!(!d.skills.must.is_empty() || !d.skills.nice.is_empty());
    assert!(d.skills.must.iter().chain(&d.skills.nice).any(|m| m.have));
    assert_eq!(d.breakdown.total, want[0].score);
    assert_eq!(d.breakdown.fit, want[0].fit);
    assert!(
        !d.questions.is_empty(),
        "coverage of the standard fields at least"
    );
    assert!(d.application.is_none());
    assert!(d.siblings.iter().all(|s| s.company_id == d.card.company_id));

    // Marks: save, then hide; the hidden one leaves the default list; seen clears New.
    let saved = t
        .client
        .call::<methods::JobsMark>(JobsMarkParams {
            keys: vec![key.clone()],
            mark: JobMarkAction::Save,
        })
        .await
        .unwrap();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].saved);
    assert_eq!(saved[0].state, JobState::Saved);
    t.client
        .call::<methods::JobsMark>(JobsMarkParams {
            keys: vec![key.clone()],
            mark: JobMarkAction::Hide,
        })
        .await
        .unwrap();
    let after = t
        .client
        .call::<methods::JobsSearch>(JobsSearchParams::default())
        .await
        .unwrap();
    assert!(after.items.iter().all(|c| c.key != key));
    let too_many = t
        .client
        .call::<methods::JobsMark>(JobsMarkParams {
            keys: vec![key.clone(); 201],
            mark: JobMarkAction::Viewed,
        })
        .await
        .unwrap_err();
    assert_eq!(too_many.code(), Some(ErrorCode::BadRequest));
    // The boards' first successful sweep is the baseline: nothing it found is new.
    assert!(
        after.items.iter().all(|c| c.state != JobState::New),
        "a first sweep is the baseline"
    );
    assert_eq!(t.host.ctx.store().unwrap().jobs_new_count().unwrap(), 0);
    t.client.call::<methods::JobsSeen>(Empty {}).await.unwrap();
    let seen = t
        .client
        .call::<methods::JobsSearch>(JobsSearchParams::default())
        .await
        .unwrap();
    assert!(seen.items.iter().all(|c| c.state != JobState::New));
    assert!(seen.rev > after.rev);
    // Opening and marking never rescored anything.
    let row = t.host.ctx.store().unwrap().job(&key).unwrap().unwrap();
    // (`ranked_at` is kept in milliseconds.)
    assert_eq!(
        row.matched.breakdown.scored_at.unix_millis(),
        ranked_at.unix_millis()
    );
    // A posting first seen by a later sweep is new until seen.
    let mut later = want[1].posting.clone();
    later.key.id = "later-1".into();
    later.role = format!("{} (Later Opening)", later.role);
    let mut listed = postings();
    listed.push(later.clone());
    feed.set(listed);
    sweep(&t).await;
    let after = t
        .client
        .call::<methods::JobsSearch>(JobsSearchParams::default())
        .await
        .unwrap();
    let fresh: Vec<_> = after
        .items
        .iter()
        .filter(|c| c.state == JobState::New)
        .map(|c| c.key.clone())
        .collect();
    assert_eq!(
        fresh,
        vec![later.key.clone()],
        "only the later posting is new"
    );
    assert_eq!(t.host.ctx.store().unwrap().jobs_new_count().unwrap(), 1);
    t.client.call::<methods::JobsSeen>(Empty {}).await.unwrap();
    let seen = t
        .client
        .call::<methods::JobsSearch>(JobsSearchParams::default())
        .await
        .unwrap();
    assert!(seen.items.iter().all(|c| c.state != JobState::New));
    assert_eq!(t.host.ctx.store().unwrap().jobs_new_count().unwrap(), 0);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stable_across_sweeps_reranked_on_preferences_closed_when_gone() {
    let dir = temp();
    let settings = test_settings();
    seed(dir.path(), &settings);
    let all = postings();
    let feed = SwapFeed::new(all.clone());
    let t = host(dir.path(), feed.clone()).await;
    sweep(&t).await;
    let key = all[0].key.clone();
    let scored = |t: &TestHost, k: &PostingKey| -> (Timestamp, String) {
        let r = t.host.ctx.store().unwrap().job(k).unwrap().unwrap();
        (r.matched.breakdown.scored_at, r.rank_sig)
    };
    let first = scored(&t, &key);

    // The same content again: nothing re-derived or rescored.
    tokio::time::sleep(Duration::from_millis(20)).await;
    sweep(&t).await;
    assert_eq!(scored(&t, &key), first);

    // A preference change re-ranks (debounced) under a new signature.
    let mut s2 = settings.clone();
    s2.preferences.roles = vec!["Data Engineer".into()];
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams { settings: s2 })
        .await
        .unwrap();
    let ctx = t.host.ctx.clone();
    let k2 = key.clone();
    wait_until("the re-rank", move || {
        ctx.store()
            .unwrap()
            .job(&k2)
            .unwrap()
            .is_some_and(|r| r.rank_sig != first.1)
    })
    .await;

    // A board stops listing a posting: closed, out of the roles list.
    let gone = all[1].key.clone();
    feed.set(all.iter().filter(|p| p.key != gone).cloned().collect());
    sweep(&t).await;
    let row = t.host.ctx.store().unwrap().job(&gone).unwrap().unwrap();
    assert!(row.closed.is_some());
    let roles = t
        .client
        .call::<methods::RolesList>(RolesListParams { page: 0, size: 50 })
        .await
        .unwrap();
    assert!(roles.items.iter().all(|r| r.posting.key != gone));
    // It comes back.
    feed.set(all.clone());
    sweep(&t).await;
    assert!(
        t.host
            .ctx
            .store()
            .unwrap()
            .job(&gone)
            .unwrap()
            .unwrap()
            .closed
            .is_none()
    );
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_backfill_indexes_a_pre_round3_store_and_retires_the_closed_list() {
    let dir = temp();
    let settings = test_settings();
    seed(dir.path(), &settings);
    let all = postings();
    let closed = all[2].key.clone();
    {
        let store = nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap();
        for p in &all {
            store.upsert_posting(p).unwrap();
        }
        store
            .kv_set(
                nv_host::services::feed::CLOSED_KEY,
                &serde_json::to_string(&vec![closed.to_string()]).unwrap(),
            )
            .unwrap();
    }
    // An empty feed: only the backfill writes.
    let t = host(dir.path(), SwapFeed::new(Vec::new())).await;
    let ctx = t.host.ctx.clone();
    wait_until("the backfill", move || {
        ctx.store()
            .unwrap()
            .kv_get(nv_host::services::feed::BACKFILL_KEY)
            .unwrap()
            .as_deref()
            == Some("1")
    })
    .await;
    {
        let store = t.host.ctx.store().unwrap();
        assert_eq!(store.jobs_count().unwrap() as usize, all.len());
        assert!(store.postings_without_jobs().unwrap().is_empty());
        assert!(store.job(&closed).unwrap().unwrap().closed.is_some());
        assert!(
            store
                .kv_get(nv_host::services::feed::CLOSED_KEY)
                .unwrap()
                .is_none()
        );
        assert!(store.job(&all[0].key).unwrap().unwrap().fit > 0, "scored");
        // Postings stored before the catalog are its baseline: none of them is new.
        assert_eq!(store.jobs_new_count().unwrap(), 0);
        assert!(store.job(&all[0].key).unwrap().unwrap().baseline);
    }
    // A second run does nothing.
    assert_eq!(
        t.host
            .ctx
            .services
            .feed
            .backfill(&t.host.ctx)
            .await
            .unwrap(),
        0
    );
    t.shutdown().await;
}
