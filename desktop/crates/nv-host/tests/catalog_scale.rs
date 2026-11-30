//! Round 4 correction (item 4): a full re-derive and re-rank of a stored catalog at start
//! (`FeedService::refresh_stored`, the path a host takes after an upgrade), timed on the shared
//! synthetic catalog (`nv_core::demo::synthetic`, 6 KB descriptions) in a file database under
//! the demo persona. Two cases: the stored facts give another search text (every row is
//! re-indexed, the worst case), and the facts version moved but the search text did not (the
//! usual upgrade: the index is left as it is). Where the time goes is printed: the whole pass,
//! and the store's own writes of the same rows (facts with re-indexing, and scores) alone.
//!
//! A debug build runs a small catalog (printed, judged loosely); a release build runs 6,000 and
//! 20,000 postings, and the 6,000 must finish under 20 seconds in both cases:
//! `cargo test -p nv-host --all-features --release --test catalog_scale -- --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use core_support::*;
use nv_core::facts::{content_hash, derive, target_of};
use nv_core::rank::{MatchContext, score_parsed};
use nv_core::{JobFacts, Posting, Timestamp};
use nv_host::BrowserChoice;
use nv_host::services::feed::{BACKFILL_KEY, FACTS_KEY};

const DESC_BYTES: usize = 6 * 1024;

fn no_agent() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(|_| Box::pin(async { Vec::new() }))
}

/// `postings` written as an older version left them: an older facts hash and signature, and
/// either empty facts (`reindex`: another search text) or the current readers' facts.
fn write_stale(store: &mut nv_store::Store, postings: &[Posting], now: Timestamp, reindex: bool) {
    let facts: Vec<JobFacts> = postings
        .iter()
        .map(|p| {
            if reindex {
                JobFacts::default()
            } else {
                derive(p, &target_of(p, now))
            }
        })
        .collect();
    for (chunk, fchunk) in postings.chunks(2_000).zip(facts.chunks(2_000)) {
        let ids: Vec<String> = chunk
            .iter()
            .map(|p| nv_core::jd::slug(&p.company))
            .collect();
        store
            .transaction(|s| {
                for p in chunk {
                    s.upsert_posting(p)?;
                }
                Ok(())
            })
            .unwrap();
        let writes: Vec<nv_store::JobWrite<'_>> = chunk
            .iter()
            .zip(&ids)
            .zip(fchunk)
            .map(|((p, id), f)| nv_store::JobWrite {
                posting: p,
                facts: f,
                company_id: id,
                content_hash: "facts-1",
                seen: p.fetched_at,
            })
            .collect();
        store.upsert_jobs(&writes).unwrap();
    }
    let scores: Vec<nv_core::rank::JobScore> = postings
        .iter()
        .map(|p| nv_core::rank::JobScore {
            key: p.key.clone(),
            fit: 2,
            score: 40.0,
            breakdown: nv_core::MatchBreakdown {
                total: 40.0,
                fit: 2,
                scored_at: p.fetched_at,
                ..nv_core::MatchBreakdown::default()
            },
            ..Default::default()
        })
        .collect();
    store.set_scores(&scores, "an-older-signature").unwrap();
    store.kv_set(BACKFILL_KEY, "1").unwrap();
    store.kv_set(FACTS_KEY, "facts-1").unwrap();
}

async fn timed(n: usize, reindex: bool) {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let now = Timestamp::now();
    let all = nv_core::demo::synthetic::postings(n, 0x5eed_6500, now, DESC_BYTES);
    let feed = SwapFeed::new(Vec::new());
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(MultiFake::new(greenhouse_like())),
            feed.clone(),
            no_agent(),
        ),
    )
    .await;
    let ctx = t.host.ctx.clone();
    // The host's own pass at start (an empty catalog) is done before the timed one.
    let waited = Instant::now();
    while ctx.store().unwrap().kv_get(FACTS_KEY).unwrap().is_none() {
        assert!(waited.elapsed() < Duration::from_secs(30));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _ = ctx.services.feed.refresh_stored(&ctx).await.unwrap();
    {
        let mut store = ctx.store().unwrap();
        write_stale(&mut store, &all, now, reindex);
    }

    let started = Instant::now();
    let (rederived, rescored) = ctx.services.feed.refresh_stored(&ctx).await.unwrap();
    let total = started.elapsed();
    assert_eq!(rederived as usize, n);
    assert_eq!(rescored as usize, n);
    assert_eq!(feed.lists.load(Ordering::SeqCst), 0, "no board was read");

    // The store's share: the same rows' facts (re-indexed) and scores written again, alone.
    let ws = nv_core::demo::workspace();
    let ctx_m = MatchContext::new(
        &ws.settings.preferences,
        &ws.view.skills,
        &ws.settings.match_rules,
        None,
    );
    let sample = all.len().min(2_000);
    let derived: Vec<(JobFacts, String, nv_core::rank::JobScore)> = all[..sample]
        .iter()
        .map(|p| {
            let target = target_of(p, now);
            (
                derive(p, &target),
                content_hash(p),
                score_parsed(p, &target, &ctx_m, now),
            )
        })
        .collect();
    let ids: Vec<String> = all[..sample]
        .iter()
        .map(|p| nv_core::jd::slug(&p.company))
        .collect();
    let writes: Vec<(nv_store::JobWrite<'_>, Option<&JobFacts>)> = all[..sample]
        .iter()
        .zip(&derived)
        .zip(&ids)
        .map(|((p, (f, h, _)), id)| {
            (
                nv_store::JobWrite {
                    posting: p,
                    facts: f,
                    company_id: id,
                    content_hash: h,
                    seen: p.fetched_at,
                },
                None,
            )
        })
        .collect();
    let scores: Vec<nv_core::rank::JobScore> = derived.iter().map(|(_, _, s)| s.clone()).collect();
    let (facts_w, scores_w) = {
        let store = ctx.store().unwrap();
        let s = Instant::now();
        store.refresh_job_facts(&writes).unwrap();
        let facts_w = s.elapsed();
        let s = Instant::now();
        store.set_scores(&scores, "sig").unwrap();
        (facts_w, s.elapsed())
    };
    let per = |d: Duration| d.as_secs_f64() * 1e6 / sample as f64;
    eprintln!(
        "catalog refresh at start, {n} postings, {} ({}): {:.2} s in all ({:.0} us a posting); store writes alone: facts with re-indexing {:.0} us, scores {:.0} us a posting",
        if reindex {
            "every row re-indexed"
        } else {
            "search text unchanged"
        },
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        total.as_secs_f64(),
        total.as_secs_f64() * 1e6 / n as f64,
        per(facts_w),
        per(scores_w),
    );
    if !cfg!(debug_assertions) && n == 6_000 {
        assert!(total < Duration::from_secs(20), "{total:?}");
    }
    drop(ctx);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_rederive_and_rerank_of_the_stored_catalog_is_timed() {
    let sizes: &[usize] = if cfg!(debug_assertions) {
        &[400]
    } else {
        &[6_000, 20_000]
    };
    for &n in sizes {
        for reindex in [true, false] {
            timed(n, reindex).await;
        }
    }
}
