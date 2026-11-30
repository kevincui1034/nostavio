//! Round 4 correction (item 3): a host that starts on a catalog stored by an older version
//! (facts derived under another facts version, scores under another ranking signature)
//! re-derives and re-ranks it at start, in the background, from the stored postings: no board
//! is read. The progress is published as usual (`Indexing`, `Ranking`), and `roles.refresh`
//! publishes when it started and when it finished. Fictional postings only; offline.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use core_support::*;
use nv_core::facts::{content_hash, derive, target_of};
use nv_core::rank::JobScore;
use nv_core::{CatalogState, JobFacts, Posting};
use nv_host::BrowserChoice;
use nv_host::services::feed::{BACKFILL_KEY, FACTS_KEY};
use nv_proto::*;

fn no_agent() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(|_| Box::pin(async { Vec::new() }))
}

/// The demo's feed postings and catalog (fictional).
fn postings() -> Vec<Posting> {
    let ws = nv_core::demo::workspace();
    let mut all = ws.postings.clone();
    all.extend(ws.catalog.iter().cloned());
    all.sort_by(|a, b| a.key.cmp(&b.key));
    all.dedup_by(|a, b| a.key == b.key);
    all
}

/// Write `postings` as an older version left them: empty facts derived under another facts
/// version (`content_hash` "facts-1"), scores under another ranking signature.
pub fn write_stale(store: &nv_store::Store, postings: &[Posting]) {
    let facts = JobFacts::default();
    let ids: Vec<String> = postings
        .iter()
        .map(|p| nv_core::jd::slug(&p.company))
        .collect();
    for chunk in postings.chunks(500).zip(ids.chunks(500)) {
        for p in chunk.0 {
            store.upsert_posting(p).unwrap();
        }
        let writes: Vec<nv_store::JobWrite<'_>> = chunk
            .0
            .iter()
            .zip(chunk.1)
            .map(|(p, id)| nv_store::JobWrite {
                posting: p,
                facts: &facts,
                company_id: id,
                content_hash: "facts-1",
                seen: p.fetched_at,
            })
            .collect();
        store.upsert_jobs(&writes).unwrap();
    }
    let scores: Vec<JobScore> = postings
        .iter()
        .map(|p| JobScore {
            key: p.key.clone(),
            fit: 2,
            score: 40.0,
            breakdown: nv_core::MatchBreakdown {
                total: 40.0,
                fit: 2,
                scored_at: p.fetched_at,
                ..nv_core::MatchBreakdown::default()
            },
            ..JobScore::default()
        })
        .collect();
    store.set_scores(&scores, "an-older-signature").unwrap();
    store.kv_set(BACKFILL_KEY, "1").unwrap();
    store.kv_set(FACTS_KEY, "facts-1").unwrap();
}

/// Every row's facts and signature are the current version's.
fn up_to_date(store: &nv_store::Store, postings: &[Posting]) -> bool {
    let index = store.catalog_index().unwrap();
    index.len() == postings.len()
        && index.iter().all(|r| {
            r.rank_sig != "an-older-signature"
                && postings
                    .iter()
                    .find(|p| p.key == r.key)
                    .is_some_and(|p| r.content_hash.as_deref() == Some(content_hash(p).as_str()))
        })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_catalog_is_rederived_and_reranked_at_start_without_reading_a_board() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let all = postings();
    {
        let store = nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap();
        write_stale(&store, &all);
        assert!(!up_to_date(&store, &all));
    }
    // A feed that would list every posting: it must not be asked.
    let feed = SwapFeed::new(all.clone());
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(MultiFake::new(greenhouse_like())),
            feed.clone(),
            no_agent(),
        ),
    )
    .await;
    let started = Instant::now();
    loop {
        if up_to_date(&t.host.ctx.store().unwrap(), &all) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the stored catalog was not brought up to date"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    {
        let store = t.host.ctx.store().unwrap();
        // The facts are what the current readers derive, and the rows were rescored.
        let now = t.host.ctx.now();
        for p in all.iter().take(12) {
            let row = store.job(&p.key).unwrap().unwrap();
            assert_eq!(row.facts, derive(p, &target_of(p, now)), "{}", p.key);
        }
        assert_eq!(
            store.kv_get(FACTS_KEY).unwrap().as_deref(),
            Some(nv_core::facts::FACTS_VERSION.trim())
        );
        // Nothing else moved: still open, still listed when it was.
        for p in &all {
            let row = store.job(&p.key).unwrap().unwrap();
            assert!(row.closed.is_none(), "{}", p.key);
        }
    }
    assert_eq!(feed.lists.load(Ordering::SeqCst), 0, "no board was read");

    // The same pass, asked again on a catalog made stale under a running host, publishes its
    // progress (the window's INDEXING and RANKING banner) and ends idle.
    {
        let store = t.host.ctx.store().unwrap();
        write_stale(&store, &all);
    }
    let mut rx = t.host.ctx.bus.subscribe();
    let (rederived, rescored) = t
        .host
        .ctx
        .services
        .feed
        .refresh_stored(&t.host.ctx)
        .await
        .unwrap();
    assert_eq!(rederived as usize, all.len());
    assert_eq!(rescored as usize, all.len());
    let mut states: Vec<CatalogState> = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if let Event::SysUpdated(s) = e.event {
            states.push(s.catalog.state);
        }
    }
    assert!(states.contains(&CatalogState::Indexing), "{states:?}");
    assert!(states.contains(&CatalogState::Ranking), "{states:?}");
    assert_eq!(states.last(), Some(&CatalogState::Idle), "{states:?}");
    assert!(up_to_date(&t.host.ctx.store().unwrap(), &all));
    // Run again: nothing is stale, nothing is done.
    assert_eq!(
        t.host
            .ctx
            .services
            .feed
            .refresh_stored(&t.host.ctx)
            .await
            .unwrap(),
        (0, 0)
    );
    assert_eq!(feed.lists.load(Ordering::SeqCst), 0, "no board was read");
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn roles_refresh_publishes_when_it_started_and_when_it_finished() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let feed = SwapFeed::new(postings());
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(MultiFake::new(greenhouse_like())),
            feed.clone(),
            no_agent(),
        ),
    )
    .await;
    let mut rx = t.host.ctx.bus.subscribe();
    let before = t.host.ctx.services.jobs.catalog_status().refresh;
    assert!(before.started_at.is_none(), "{before:?}");
    t.client
        .call::<methods::RolesRefresh>(Empty {})
        .await
        .unwrap();
    let started = Instant::now();
    let mut seen_running = false;
    let mut seen_done = false;
    while !seen_done {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "no finished state"
        );
        match tokio::time::timeout(Duration::from_secs(1), rx.recv()).await {
            Ok(Ok(e)) => {
                if let Event::SysUpdated(s) = e.event {
                    let r = s.catalog.refresh;
                    if r.started_at.is_some() && r.finished_at.is_none() {
                        seen_running = true;
                    }
                    if r.started_at.is_some() && r.finished_at.is_some() {
                        assert!(r.ok, "{r:?}");
                        assert!(r.finished_at >= r.started_at);
                        seen_done = true;
                    }
                }
            }
            _ => continue,
        }
    }
    assert!(seen_running, "the start was published");
    assert!(
        feed.lists.load(Ordering::SeqCst) > 0,
        "the refresh read the boards"
    );
    let status = t.host.ctx.services.jobs.catalog_status();
    assert!(status.refresh.finished_at.is_some());
    t.shutdown().await;
}
