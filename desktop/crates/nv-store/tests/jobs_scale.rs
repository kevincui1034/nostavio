//! The catalog at scale (round 3, §8 "Store scale"): 20,000 synthetic postings with 6 KB
//! descriptions in a file database. Records p95 for a search without text, with text, the
//! facets, a detail read, a 20,000-row `set_scores` and a prune; checks the prune is correct and
//! that a search on a read-only connection completes while a write transaction is open.
//!
//! Targets (§8): search p95 under 30 ms without text and 60 ms with; facets under 40 ms more;
//! detail under 15 ms; the rerank write under 1 s. The timings go to stderr:
//! `cargo test -p nv-store --features demo --test jobs_scale --release -- --nocapture`.
//! The assertions are loose (a debug build is several times slower); the printed numbers are
//! the evidence.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use nv_core::demo::synthetic::{self, Lcg, WORDS};
use nv_core::rank::JobScore;
use nv_core::*;
use nv_store::{DB_FILE, JobQuery, JobWrite, Store};

const N: usize = 20_000;
const DESC_BYTES: usize = 6 * 1024;
const RUNS: usize = 40;

fn now() -> Timestamp {
    Timestamp::from_unix(1_795_000_000)
}

/// The shared synthetic catalog (`nv_core::demo::synthetic`, also the sandbox's
/// `--sandbox-jobs`).
fn posting(g: &mut Lcg, i: usize) -> Posting {
    synthetic::posting(g, i, now(), DESC_BYTES)
}

fn facts(g: &mut Lcg, p: &Posting) -> JobFacts {
    JobFacts {
        seniority: Some(Seniority::ALL[(g.next_u64() % 9) as usize]),
        employment: Some(EmploymentType::ALL[(g.next_u64() % 5) as usize]),
        years_min: Some((g.next_u64() % 10) as u8),
        country: Some(["US", "GB", "DE", "CA", "PT"][(g.next_u64() % 5) as usize].to_string()),
        work_mode: p.work_mode,
        comp: p.comp.clone(),
        sponsorship: [None, Some(Sponsorship::Offers), Some(Sponsorship::Refuses)]
            [(g.next_u64() % 3) as usize],
        clearance: g.next_u64().is_multiple_of(20),
        must: (0..6).map(|_| g.pick(WORDS).to_string()).collect(),
        nice: (0..3).map(|_| g.pick(WORDS).to_string()).collect(),
        tech: (0..5).map(|_| g.pick(WORDS).to_string()).collect(),
        ..JobFacts::default()
    }
}

fn score(g: &mut Lcg, key: &PostingKey, i: usize) -> JobScore {
    let total = (g.next_u64() % 9_000) as f64 / 100.0 + 10.0;
    let fit = if total >= 75.0 {
        4
    } else if total >= 55.0 {
        3
    } else if total >= 35.0 {
        2
    } else {
        1
    };
    let ruled = i.is_multiple_of(9);
    JobScore {
        key: key.clone(),
        fit,
        score: total,
        reasons: vec!["Title match".into(), "Remote".into()],
        breakdown: MatchBreakdown {
            total,
            fit,
            scored_at: now(),
            ..MatchBreakdown::default()
        },
        overlap: SkillOverlap {
            have: vec![SkillHit {
                skill_id: "rust".into(),
                spelled: "Rust".into(),
            }],
            missing_must: vec!["Kafka".into(), "Terraform".into()],
            missing_nice: vec!["React".into()],
        },
        hard_rule: ruled.then_some(HardRule::Mode),
        hard_note: if ruled {
            "On-site only".into()
        } else {
            String::new()
        },
        dup_of: None,
    }
}

fn p95(mut xs: Vec<Duration>) -> Duration {
    xs.sort();
    xs[(xs.len() * 95 / 100).min(xs.len() - 1)]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let t = Instant::now();
    let v = f();
    (v, t.elapsed())
}

#[test]
fn twenty_thousand_postings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE);
    let mut store = Store::open(&path).unwrap();
    let mut g = Lcg(7);

    // ---- build
    let started = Instant::now();
    let postings: Vec<Posting> = (0..N).map(|i| posting(&mut g, i)).collect();
    let all_facts: Vec<JobFacts> = postings.iter().map(|p| facts(&mut g, p)).collect();
    let ids: Vec<String> = postings
        .iter()
        .map(|p| nv_core::jd::slug(&p.company))
        .collect();
    for (chunk, (fs, cs)) in postings
        .chunks(500)
        .zip(all_facts.chunks(500).zip(ids.chunks(500)))
    {
        store
            .transaction(|s| {
                for p in chunk {
                    s.upsert_posting(p)?;
                }
                Ok(())
            })
            .unwrap();
        let writes: Vec<JobWrite<'_>> = chunk
            .iter()
            .zip(fs.iter().zip(cs))
            .map(|(p, (f, c))| JobWrite {
                posting: p,
                facts: f,
                company_id: c,
                content_hash: "synthetic",
                seen: now(),
            })
            .collect();
        store.upsert_jobs(&writes).unwrap();
    }
    let built = started.elapsed();
    let scores: Vec<JobScore> = postings
        .iter()
        .enumerate()
        .map(|(i, p)| score(&mut g, &p.key, i))
        .collect();
    let ((), set_scores) = timed(|| store.set_scores(&scores, "sig").unwrap());
    // Marks and applications on a few.
    for p in postings.iter().step_by(97) {
        store.set_mark(&p.key, JobMarkAction::Save, now()).unwrap();
    }
    for p in postings.iter().step_by(101) {
        store.set_mark(&p.key, JobMarkAction::Hide, now()).unwrap();
    }
    for (n, p) in postings.iter().step_by(211).enumerate() {
        store
            .upsert_application(&Application {
                id: format!("app-{n}"),
                posting: p.key.clone(),
                created: now(),
                updated: now(),
                ..Application::default()
            })
            .unwrap();
    }
    assert_eq!(store.jobs_count().unwrap(), N as u32);

    // ---- reads on the read-only connection, as the host serves them
    let reader = Store::open_read_only(&path).unwrap();
    reader.tune_for_catalog_reads().unwrap();
    let base = JobQuery {
        limit: 50,
        now: now(),
        ..JobQuery::default()
    };
    // The first search after start reads the catalog from the file (reported, not in the p95).
    let (_, cold) = timed(|| reader.search_jobs(&base).unwrap());
    let variants: Vec<JobQuery> = vec![
        base.clone(),
        JobQuery {
            sort: JobSort::Newest,
            ..base.clone()
        },
        JobQuery {
            filters: JobFilters {
                work_modes: vec![WorkMode::Remote, WorkMode::Hybrid],
                seniority: vec![Seniority::Senior, Seniority::Staff],
                ..JobFilters::default()
            },
            ..base.clone()
        },
        JobQuery {
            filters: JobFilters {
                salary_min: Some(150_000),
                posted_within_days: Some(14),
                countries: vec!["US".into()],
                ..JobFilters::default()
            },
            sort: JobSort::Salary,
            ..base.clone()
        },
        JobQuery {
            offset: 5_000,
            ..base.clone()
        },
    ];
    let texts = [
        "platform",
        "senior platf",
        "kafka ledger",
        "rust",
        "data eng",
    ];

    let mut no_text = Vec::new();
    let mut with_text = Vec::new();
    let mut facets = Vec::new();
    let mut detail = Vec::new();
    let mut totals = Vec::new();
    let mut by_variant = vec![Duration::ZERO; variants.len()];
    for run in 0..RUNS {
        let q = &variants[run % variants.len()];
        let ((rows, total), d) = timed(|| reader.search_jobs(q).unwrap());
        assert!(rows.len() <= 50);
        totals.push(total);
        no_text.push(d);
        by_variant[run % variants.len()] = by_variant[run % variants.len()].max(d);

        let mut tq = variants[run % variants.len()].clone();
        tq.query = texts[run % texts.len()].to_string();
        if run % 2 == 0 {
            tq.sort = JobSort::Relevance;
        }
        let (_, d) = timed(|| reader.search_jobs(&tq).unwrap());
        with_text.push(d);

        let (f, d) = timed(|| reader.job_facets(q).unwrap());
        assert!(!f.work_mode.is_empty() || total == 0);
        facets.push(d);

        let key = &postings[(run * 487) % N].key;
        let (_, d) = timed(|| {
            let row = reader.job(key).unwrap().unwrap();
            let p = reader.posting(key).unwrap().unwrap();
            let sib = reader.siblings(key, 8).unwrap();
            (row, p, sib)
        });
        detail.push(d);
    }
    assert!(totals[0] > 10_000, "default search total {}", totals[0]);
    let (pts, points) = timed(|| reader.job_points(&base, 6_000).unwrap());
    assert_eq!(pts.len(), 6_000);

    // ---- a search on the read-only connection while a write transaction is open
    let (tx_started, tx_started_rx) = std::sync::mpsc::channel::<()>();
    let (search_done, search_done_rx) = std::sync::mpsc::channel::<Duration>();
    let (w_store, w_postings, w_scores) = (&mut store, &postings, &scores);
    let concurrent = std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            w_store
                .transaction(|s| {
                    s.set_mark(&w_postings[N - 1].key, JobMarkAction::Save, now())?;
                    s.set_scores(&w_scores[..2_000], "sig2")?;
                    tx_started.send(()).ok();
                    // Hold the write lock until the reader reports back (or give up).
                    let d = search_done_rx.recv_timeout(Duration::from_secs(30)).ok();
                    Ok(d)
                })
                .unwrap()
        });
        // The read-only connection moves to its own thread (a `Store` is `Send`, not `Sync`).
        let r = reader;
        let base = &base;
        scope.spawn(move || {
            tx_started_rx.recv().unwrap();
            let ((_, total), d) = timed(|| r.search_jobs(base).unwrap());
            assert!(total > 10_000);
            search_done.send(d).unwrap();
        });
        writer.join().unwrap()
    });
    let concurrent = concurrent.expect("the search finished while the write transaction was open");

    // ---- prune: close 2,000, keep the saved and applied among them
    let closing: Vec<&Posting> = postings.iter().take(2_000).collect();
    let old = now().add_secs(-40 * 86_400);
    store
        .transaction(|s| {
            for p in &closing {
                s.set_job_closed(&p.key, Some(old))?;
            }
            Ok(())
        })
        .unwrap();
    let protected = closing
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 97 == 0 || i % 211 == 0)
        .count();
    let (pruned, prune) = timed(|| store.prune_closed(now().add_secs(-30 * 86_400)).unwrap());
    assert_eq!(pruned as usize, 2_000 - protected);
    assert_eq!(store.jobs_count().unwrap() as usize, N - pruned as usize);
    assert!(store.posting(&postings[1].key).unwrap().is_none());
    assert!(
        store.posting(&postings[0].key).unwrap().is_some(),
        "saved and applied"
    );
    assert!(store.integrity_ok().unwrap());

    let report = format!(
        "jobs_scale ({N} postings, {DESC_BYTES} B descriptions, {RUNS} runs):\n\
         \x20 build (postings + jobs + FTS)   {:>9.0} ms\n\
         \x20 first search (cold file)  {:>7.2} ms\n\
         \x20 search, no text      p95 {:>8.2} ms  (target 30)\n\
         \x20 search, text         p95 {:>8.2} ms  (target 60)\n\
         \x20 facets               p95 {:>8.2} ms  (target 40 more)\n\
         \x20 detail (row+posting+siblings) p95 {:>6.2} ms  (target 15)\n\
         \x20 set_scores x{N}          {:>8.0} ms  (target 1000)\n\
         \x20 points (6000)            {:>8.2} ms\n\
         \x20 search during a write txn {:>7.2} ms\n\
         \x20 prune {} of 2000 closed    {:>8.0} ms",
        ms(built),
        ms(cold),
        ms(p95(no_text.clone())),
        ms(p95(with_text.clone())),
        ms(p95(facets.clone())),
        ms(p95(detail.clone())),
        ms(set_scores),
        ms(points),
        ms(concurrent),
        pruned,
        ms(prune),
    );
    let by_variant: Vec<String> = by_variant
        .iter()
        .map(|d| format!("{:.1}", ms(*d)))
        .collect();
    let report = format!(
        "{report}\n  slowest no-text search per variant (best, newest, mode+level, pay+date+country, offset 5000): {} ms",
        by_variant.join(" / ")
    );
    eprintln!("{report}");
    // Loose bounds: a debug build is slower than the release targets; catastrophic regressions
    // (a lost index, a per-row scan in a loop) still fail.
    assert!(p95(no_text) < Duration::from_millis(600), "{report}");
    assert!(p95(with_text) < Duration::from_millis(1200), "{report}");
    assert!(p95(facets) < Duration::from_millis(1200), "{report}");
    assert!(p95(detail) < Duration::from_millis(300), "{report}");
    assert!(set_scores < Duration::from_secs(20), "{report}");
}
