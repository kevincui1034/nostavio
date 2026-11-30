//! Round 5, area C (`nostavio-round5-build.md` §2.3, §3 C): applied before. A past application
//! imported from a tracker marks the catalog job at the same company with a near-identical title
//! in `jobs.search` and `jobs.get`, and launching it asks once (the first launch is refused with
//! the sentence, the second applies). The mark is worked out at query time; the timing on 20,000
//! postings with 500 history rows is printed and held to loose bounds (the round 3 targets are
//! for a release build: search p95 under 30 ms without text):
//! `cargo test -p nv-host --release --test import_applied_before -- --nocapture`.
//!
//! Fictional data only (the shared synthetic catalog); every host stays offline.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;
mod import_support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use core_support::*;
use nv_core::{
    FoundApplication, ImportBatch, ImportSource, JobFacts, PastApplication, Posting, Timestamp,
};
use nv_host::BrowserChoice;
use nv_host::services::queue::APPLIED_BEFORE_AGAIN;
use nv_proto::*;

fn no_agent() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(|_| Box::pin(async { Vec::new() }))
}

/// Postings as catalog rows with scores, as a sweep leaves them.
fn write_catalog(store: &mut nv_store::Store, postings: &[Posting]) {
    let facts = JobFacts::default();
    for chunk in postings.chunks(2_000) {
        store
            .transaction(|s| {
                for p in chunk {
                    s.upsert_posting(p)?;
                }
                Ok(())
            })
            .unwrap();
        let ids: Vec<String> = chunk
            .iter()
            .map(|p| nv_core::jd::slug(&p.company))
            .collect();
        let writes: Vec<nv_store::JobWrite<'_>> = chunk
            .iter()
            .zip(&ids)
            .map(|(p, id)| nv_store::JobWrite {
                posting: p,
                facts: &facts,
                company_id: id,
                content_hash: "h",
                seen: p.fetched_at,
            })
            .collect();
        store.upsert_jobs(&writes).unwrap();
    }
    let scores: Vec<nv_core::rank::JobScore> = postings
        .iter()
        .enumerate()
        .map(|(i, p)| nv_core::rank::JobScore {
            key: p.key.clone(),
            fit: 3,
            score: 90.0 - (i % 50) as f64,
            breakdown: nv_core::MatchBreakdown {
                total: 90.0 - (i % 50) as f64,
                fit: 3,
                scored_at: p.fetched_at,
                ..nv_core::MatchBreakdown::default()
            },
            ..Default::default()
        })
        .collect();
    store.set_scores(&scores, "test-signature").unwrap();
}

async fn host(dir: &std::path::Path, feed: Arc<dyn nv_feed::Feed>) -> TestHost {
    start_host(
        dir,
        inject(
            BrowserChoice::Custom(MultiFake::new(greenhouse_like())),
            feed,
            no_agent(),
        ),
    )
    .await
}

async fn wait_settled(t: &TestHost) {
    let ctx = t.host.ctx.clone();
    let waited = Instant::now();
    while ctx
        .store()
        .unwrap()
        .kv_get(nv_host::services::feed::FACTS_KEY)
        .unwrap()
        .is_none()
    {
        assert!(waited.elapsed() < Duration::from_secs(30));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn search_detail_and_launch_know_a_job_applied_to_before() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let now = Timestamp::now();
    let postings = nv_core::demo::synthetic::postings(40, 0x5eed_0005, now, 512);
    let feed = Arc::new(nv_feed::FakeFeed::new(postings.clone()));
    let t = host(dir.path(), feed).await;
    wait_settled(&t).await;
    write_catalog(&mut t.host.ctx.store().unwrap(), &postings);
    let target = postings[3].clone();

    // A tracker row for the same company (another spelling) and the same title words.
    let batch = ImportBatch {
        source: ImportSource::Applications {
            file: "tracker.csv".into(),
        },
        applications: vec![FoundApplication {
            company: format!("{}, Inc.", target.company),
            role: target
                .role
                .split_whitespace()
                .rev()
                .collect::<Vec<_>>()
                .join(" "),
            date: Some("2026-03-14".into()),
            status: "Rejected".into(),
            ..FoundApplication::default()
        }],
        ..ImportBatch::default()
    };
    let review = t
        .client
        .call::<methods::ImportReviewBatches>(ImportReviewParams {
            batches: vec![batch],
        })
        .await
        .unwrap();
    t.client
        .call::<methods::ImportApply>(ImportApplyParams { review })
        .await
        .unwrap();

    // jobs.search
    let page = t
        .client
        .call::<methods::JobsSearch>(JobsSearchParams {
            limit: 100,
            ..JobsSearchParams::default()
        })
        .await
        .unwrap();
    let card = page.items.iter().find(|c| c.key == target.key).unwrap();
    let ab = card.applied_before.clone().expect("marked");
    assert_eq!(ab.date.as_deref(), Some("2026-03-14"));
    let others = page
        .items
        .iter()
        .filter(|c| c.key != target.key && c.applied_before.is_some())
        .filter(|c| !nv_core::merge::same_name(&c.company, &target.company))
        .count();
    assert_eq!(others, 0, "only the same company is marked");

    // jobs.get
    let detail = t
        .client
        .call::<methods::JobsGet>(JobKeyParams {
            key: target.key.clone(),
        })
        .await
        .unwrap();
    assert_eq!(detail.card.applied_before, Some(ab.clone()));

    // Launch: asked once, in a sentence; the second launch applies.
    let first = t
        .client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![target.key.clone()],
            source: nv_core::AppSource::Jobs,
        })
        .await
        .unwrap();
    assert!(first.added.is_empty());
    assert_eq!(first.rejected.len(), 1);
    let reason = &first.rejected[0].reason;
    assert!(
        reason.starts_with("Already applied on 2026-03-14 as ")
            && reason.ends_with(APPLIED_BEFORE_AGAIN),
        "{reason}"
    );
    assert!(
        first.rejected[0].applied_before,
        "the window asks from this flag"
    );
    let second = t
        .client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![target.key.clone()],
            source: nv_core::AppSource::Jobs,
        })
        .await
        .unwrap();
    assert_eq!(second.added.len(), 1, "{:?}", second.rejected);
    // A job never applied to launches at once.
    let other = postings
        .iter()
        .find(|p| !nv_core::merge::same_name(&p.company, &target.company))
        .unwrap();
    let r = t
        .client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![other.key.clone()],
            source: nv_core::AppSource::Jobs,
        })
        .await
        .unwrap();
    assert_eq!(r.added.len(), 1);
    t.shutdown().await;
}

fn p95(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[(v.len() * 95 / 100).min(v.len() - 1)]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_mark_costs_little_on_20000_postings_and_500_history_rows() {
    const N: usize = 20_000;
    const HISTORY: usize = 500;
    const RUNS: usize = 30;
    let dir = temp();
    seed(dir.path(), &test_settings());
    let now = Timestamp::now();
    let postings = nv_core::demo::synthetic::postings(N, 0x5eed_2000, now, 1024);
    let t = host(dir.path(), Arc::new(nv_feed::FakeFeed::default())).await;
    wait_settled(&t).await;
    let ctx = t.host.ctx.clone();
    write_catalog(&mut ctx.store().unwrap(), &postings);

    let search = |query: &str| JobsSearchParams {
        query: query.to_string(),
        limit: 50,
        ..JobsSearchParams::default()
    };
    let time = |query: &'static str| {
        let ctx = ctx.clone();
        async move {
            let mut v = Vec::with_capacity(RUNS);
            for _ in 0..RUNS {
                let s = Instant::now();
                let page = ctx.services.jobs.search(&ctx, search(query)).await.unwrap();
                v.push(s.elapsed());
                assert!(!page.items.is_empty());
            }
            p95(v)
        }
    };
    let before_plain = time("").await;
    let before_text = time("engineer").await;

    // 500 history rows, one in ten at a catalog company with its posting's title.
    let rows: Vec<PastApplication> = (0..HISTORY)
        .map(|i| {
            let p = &postings[(i * 37) % N];
            PastApplication {
                id: format!("hist-{i}"),
                company: if i % 10 == 0 {
                    p.company.clone()
                } else {
                    format!("Fictional Co {i}")
                },
                role: p.role.clone(),
                date: Some("2026-02-01".into()),
                source_file: "tracker.csv".into(),
                added: now,
                ..PastApplication::default()
            }
        })
        .collect();
    ctx.store().unwrap().add_history(&rows).unwrap();
    let after_plain = time("").await;
    let after_text = time("engineer").await;
    let page = ctx.services.jobs.search(&ctx, search("")).await.unwrap();
    let marked = page
        .items
        .iter()
        .filter(|c| c.applied_before.is_some())
        .count();
    eprintln!(
        "jobs.search on {N} postings, p95 of {RUNS}: no text {:.1} ms -> {:.1} ms with {HISTORY} history rows; \
         text {:.1} ms -> {:.1} ms; {marked} of {} cards on the first page marked",
        before_plain.as_secs_f64() * 1e3,
        after_plain.as_secs_f64() * 1e3,
        before_text.as_secs_f64() * 1e3,
        after_text.as_secs_f64() * 1e3,
        page.items.len()
    );
    // Loose bounds for a debug build (the jobs_scale store test's), plus the mark's own cost.
    assert!(after_plain < Duration::from_millis(600), "{after_plain:?}");
    assert!(after_text < Duration::from_millis(1200), "{after_text:?}");
    assert!(
        after_plain.saturating_sub(before_plain) < Duration::from_millis(100),
        "the applied-before mark costs {:?}",
        after_plain.saturating_sub(before_plain)
    );
    drop(ctx);
    t.shutdown().await;
}
