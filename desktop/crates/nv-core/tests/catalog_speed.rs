//! Round 4 correction (item 4): what a full re-derive and re-rank of the catalog costs in the
//! pure engine, on the shared synthetic catalog (`nv_core::demo::synthetic`, the store's scale
//! test and the sandbox's `--sandbox-jobs` generator) with 6 KB descriptions, under the demo
//! persona's preferences, skills and rules. One thread; the host spreads the parsing over the
//! PC's cores and writes in batches (`nv-host/tests/catalog_scale.rs` times the whole path).
//!
//! A debug build runs a small catalog (the numbers are printed, not judged); a release build
//! runs 6,000 and 20,000 postings:
//! `cargo test -p nv-core --features demo --release --test catalog_speed -- --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Instant;

use nv_core::facts::{content_hash, derive, target_of};
use nv_core::rank::{MatchContext, ScoreInput, score_all_with, score_parsed};
use nv_core::*;

const DESC_BYTES: usize = 6 * 1024;

fn now() -> Timestamp {
    Timestamp::from_unix(1_795_000_000)
}

/// (derive, score) seconds for `n` synthetic postings, one thread: the stored-catalog path
/// (each posting parsed once, for its facts and its score, `rank::score_parsed`), and the
/// catalog scorer alone (`score_all_with`, which parses each posting itself) checked to agree.
fn run(n: usize) -> (f64, f64) {
    let ws = nv_core::demo::workspace();
    let postings = nv_core::demo::synthetic::postings(n, 0x5eed_6500, now(), DESC_BYTES);
    let years = nv_core::experience::years_of_experience(&ws.view.identity, &ws.view.notes, now());
    let ctx = MatchContext::new(
        &ws.settings.preferences,
        &ws.view.skills,
        &ws.settings.match_rules,
        years,
    );
    let mut derive_s = 0.0;
    let mut score_s = 0.0;
    let mut facts: Vec<JobFacts> = Vec::with_capacity(n);
    let mut scores = Vec::with_capacity(n);
    for p in &postings {
        let started = Instant::now();
        let _ = content_hash(p);
        let target = target_of(p, now());
        facts.push(derive(p, &target));
        derive_s += started.elapsed().as_secs_f64();
        let started = Instant::now();
        scores.push(score_parsed(p, &target, &ctx, now()));
        score_s += started.elapsed().as_secs_f64();
    }
    // The same scores as the catalog scorer gives (before its duplicate fold).
    let rows: Vec<ScoreInput<'_>> = postings
        .iter()
        .zip(&facts)
        .map(|(posting, facts)| ScoreInput { posting, facts })
        .collect();
    let check = 200.min(n);
    let again = score_all_with(&rows[..check], &ctx, now());
    for (a, b) in again.iter().zip(&scores) {
        assert_eq!(
            (a.score, &a.reasons, a.hard_rule),
            (b.score, &b.reasons, b.hard_rule)
        );
    }
    assert_eq!(scores.len(), n);
    (derive_s, score_s)
}

#[test]
fn a_full_rederive_and_rerank_is_timed() {
    let sizes: &[usize] = if cfg!(debug_assertions) {
        &[300]
    } else {
        &[6_000, 20_000]
    };
    for &n in sizes {
        let (d, s) = run(n);
        eprintln!(
            "catalog speed, {n} postings, one thread ({}): derive {d:.2} s ({:.0} us each), score {s:.2} s ({:.0} us each), total {:.2} s",
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            d * 1e6 / n as f64,
            s * 1e6 / n as f64,
            d + s
        );
        if !cfg!(debug_assertions) && n == 6_000 {
            // The host's target is 20 s for the whole path on 6,000; the pure engine on one
            // thread must leave room for the store.
            assert!(d + s < 15.0, "{:.2} s", d + s);
        }
    }
}
