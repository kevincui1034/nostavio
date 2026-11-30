//! Plan section 8: "Exercise a 1,000-job synthetic queue to verify recovery and pagination."
//! 5,000 postings and 1,000 applications, paged end to end, reordered, crashed (the store is
//! leaked without a clean close), reopened, recovered and drained. Timings go to stderr
//! (`cargo test -p nv-store --test scale -- --nocapture`).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::collections::BTreeSet;
use std::time::Instant;

use nv_core::{
    AppStatus, Application, Portal, Posting, PostingKey, RankedPosting, SubmitIntent, Timestamp,
};
use nv_store::{DB_FILE, Store};

const POSTINGS: usize = 5_000;
const APPS: usize = 1_000;

fn t(secs: i64) -> Timestamp {
    Timestamp::from_unix(1_795_000_000 + secs)
}

fn posting(i: usize) -> Posting {
    Posting {
        key: PostingKey::new(
            Portal::Greenhouse,
            format!("board{:02}", i % 40),
            format!("{i}"),
        ),
        company: format!("Company {:03}", i % 400),
        role: format!("Synthetic Role {i}"),
        location: "Remote".into(),
        url: format!("https://boards.example.test/board{:02}/jobs/{i}", i % 40),
        apply_url: format!(
            "https://boards.example.test/board{:02}/jobs/{i}#app",
            i % 40
        ),
        description: "Fictional posting text for the scale test. ".repeat(20),
        fetched_at: t((i % 600) as i64),
        ..Posting::default()
    }
}

fn status_for(i: usize) -> AppStatus {
    match i % 10 {
        0..=5 => AppStatus::Queued,
        6 => AppStatus::NeedsYou,
        7 => AppStatus::Submitted,
        8 => AppStatus::Stopped,
        _ => AppStatus::ReadyToSubmit,
    }
}

fn application(i: usize) -> Application {
    let p = posting(i * 5);
    Application {
        id: format!("app-{i:04}"),
        posting: p.key.clone(),
        company: p.company.clone(),
        role: p.role.clone(),
        location: p.location.clone(),
        url: p.url.clone(),
        status: status_for(i),
        created: t(i as i64),
        // Every update time is shared by two applications: the id breaks the tie.
        updated: t(((i * 37) % (APPS / 2)) as i64),
        ..Application::default()
    }
}

fn needs_you(s: AppStatus) -> bool {
    matches!(
        s,
        AppStatus::NeedsYou | AppStatus::ReadyToSubmit | AppStatus::Uncertain
    )
}

fn expected_page_order(apps: &[Application]) -> Vec<String> {
    let mut v: Vec<&Application> = apps.iter().collect();
    v.sort_by(|a, b| {
        (!needs_you(a.status), std::cmp::Reverse(a.updated), &a.id).cmp(&(
            !needs_you(b.status),
            std::cmp::Reverse(b.updated),
            &b.id,
        ))
    });
    v.into_iter().map(|a| a.id.clone()).collect()
}

fn ms_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1_000.0
}

#[test]
fn thousand_application_queue_pages_recovers_and_drains() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE);
    let mut timings: Vec<(&str, f64)> = Vec::new();
    let mut store = Store::open(&path).unwrap();

    // ---- seed
    let postings: Vec<Posting> = (0..POSTINGS).map(posting).collect();
    let start = Instant::now();
    store
        .transaction(|s| {
            for p in &postings {
                s.upsert_posting(p)?;
            }
            Ok(())
        })
        .unwrap();
    timings.push(("seed 5,000 postings (1 tx)", ms_since(start)));

    let ranked: Vec<RankedPosting> = postings
        .iter()
        .map(|p| RankedPosting {
            posting: p.clone(),
            fit: 3,
            score: 60.0,
            reasons: vec!["Title match".into()],
            ..RankedPosting::default()
        })
        .collect();
    let start = Instant::now();
    store.set_ranking(&ranked, t(1_000)).unwrap();
    timings.push(("set_ranking 5,000", ms_since(start)));

    let mut apps: Vec<Application> = (0..APPS).map(application).collect();
    let start = Instant::now();
    store
        .transaction(|s| {
            for a in &apps {
                s.upsert_application(a)?;
            }
            Ok(())
        })
        .unwrap();
    timings.push(("seed 1,000 applications (1 tx)", ms_since(start)));

    // ---- pagination: every application exactly once, in the documented order
    let start = Instant::now();
    let mut seen = Vec::new();
    let mut page = 0;
    loop {
        let (items, total) = store.applications_page(&[], page, 37).unwrap();
        assert_eq!(total as usize, APPS);
        if items.is_empty() {
            break;
        }
        seen.extend(items.into_iter().map(|a| a.id));
        page += 1;
    }
    timings.push(("page all applications (size 37, 28 pages)", ms_since(start)));
    assert_eq!(seen, expected_page_order(&apps));

    let start = Instant::now();
    let (needs, n) = store
        .applications_page(
            &[
                AppStatus::NeedsYou,
                AppStatus::ReadyToSubmit,
                AppStatus::Uncertain,
            ],
            0,
            500,
        )
        .unwrap();
    timings.push(("needs-you filter page", ms_since(start)));
    assert_eq!(n, 200);
    assert!(needs.iter().all(|a| needs_you(a.status)));

    let start = Instant::now();
    let mut keys = BTreeSet::new();
    for page in 0.. {
        let (items, total) = store.ranked_page(page, 100).unwrap();
        assert_eq!(total as usize, POSTINGS);
        if items.is_empty() {
            break;
        }
        for r in items {
            assert!(keys.insert(r.posting.key.to_string()), "no duplicates");
        }
    }
    timings.push(("page all ranked postings (size 100)", ms_since(start)));
    assert_eq!(keys.len(), POSTINGS);
    let (first, _) = store.ranked_page(0, 3).unwrap();
    assert_eq!(first[0].posting.key, postings[0].key, "rank order is kept");

    let start = Instant::now();
    let mut keys = BTreeSet::new();
    let mut last: Option<(Timestamp, String)> = None;
    for page in 0.. {
        let (items, _) = store.postings_page(page, 250).unwrap();
        if items.is_empty() {
            break;
        }
        for p in items {
            let k = (p.fetched_at, p.key.to_string());
            if let Some(prev) = &last {
                assert!(
                    (std::cmp::Reverse(prev.0), &prev.1) < (std::cmp::Reverse(k.0), &k.1),
                    "newest fetch first, then key"
                );
            }
            assert!(keys.insert(k.1.clone()));
            last = Some(k);
        }
    }
    timings.push(("page all postings (size 250)", ms_since(start)));
    assert_eq!(keys.len(), POSTINGS);

    // ---- queue order and reordering
    let mut queue: Vec<String> = apps
        .iter()
        .filter(|a| a.status == AppStatus::Queued)
        .map(|a| a.id.clone())
        .collect();
    assert_eq!(queue.len(), 600);
    assert_eq!(store.queued_ids().unwrap(), queue);
    let start = Instant::now();
    for (k, pos) in [
        (599usize, 0u32),
        (300, 5),
        (10, 10_000),
        (42, 1),
        (123, 300),
    ] {
        let id = queue[k].clone();
        store.set_queue_position(&id, pos).unwrap();
        queue.retain(|q| q != &id);
        let at = (pos as usize).min(queue.len());
        queue.insert(at, id);
    }
    timings.push(("5 x set_queue_position over 600", ms_since(start)));
    assert_eq!(store.queued_ids().unwrap(), queue);

    // ---- run a few, then crash mid-flight
    let mut clock = 10_000;
    let mut working = Vec::new();
    for _ in 0..3 {
        let mut a = store.next_queued().unwrap().unwrap();
        assert_eq!(a.id, queue[0]);
        queue.remove(0);
        clock += 1;
        a.status = AppStatus::Working;
        a.updated = t(clock);
        store.upsert_application(&a).unwrap();
        working.push(a);
    }
    for _ in 0..2 {
        let mut a = store.next_queued().unwrap().unwrap();
        assert_eq!(a.id, queue[0]);
        queue.remove(0);
        clock += 1;
        a.status = AppStatus::Submitting;
        a.updated = t(clock);
        store.upsert_application(&a).unwrap();
        store
            .write_intent(&SubmitIntent {
                application_id: a.id.clone(),
                created: a.updated,
                fingerprint: format!("fp-{}", a.id),
                grant_id: None,
            })
            .unwrap();
        working.push(a);
    }
    for a in &working {
        if let Some(slot) = apps.iter_mut().find(|x| x.id == a.id) {
            *slot = a.clone();
        }
    }
    store.append_event(t(clock), "app.updated", "{}").unwrap();
    // The crash: no clean close, no checkpoint.
    std::mem::forget(store);

    let start = Instant::now();
    let store = Store::open(&path).unwrap();
    timings.push(("reopen after crash (WAL recovery)", ms_since(start)));

    let start = Instant::now();
    let flight = store.in_flight().unwrap();
    let intents = store.open_intents().unwrap();
    timings.push(("in_flight + open_intents", ms_since(start)));
    assert_eq!(
        flight.iter().map(|a| a.id.clone()).collect::<Vec<_>>(),
        working.iter().map(|a| a.id.clone()).collect::<Vec<_>>(),
        "least recently updated first"
    );
    assert_eq!(flight, working);
    assert_eq!(
        intents
            .iter()
            .map(|i| i.application_id.as_str())
            .collect::<Vec<_>>(),
        [working[3].id.as_str(), working[4].id.as_str()]
    );
    assert_eq!(store.head_seq().unwrap(), 1);
    assert_eq!(
        store.queued_ids().unwrap(),
        queue,
        "the queue survives the crash"
    );

    // Pages still agree with the model after recovery.
    let (all, _) = store.applications_page(&[], 0, APPS as u32).unwrap();
    assert_eq!(
        all.into_iter().map(|a| a.id).collect::<Vec<_>>(),
        expected_page_order(&apps)
    );

    // ---- drain the rest of the queue in order
    let start = Instant::now();
    let mut drained = 0;
    while let Some(mut a) = store.next_queued().unwrap() {
        assert_eq!(a.id, queue[drained]);
        drained += 1;
        clock += 1;
        a.status = AppStatus::Submitted;
        a.updated = t(clock);
        store.upsert_application(&a).unwrap();
    }
    timings.push((
        "drain 595 queued (next_queued + upsert each)",
        ms_since(start),
    ));
    assert_eq!(drained, queue.len());
    assert!(store.queued_ids().unwrap().is_empty());

    let start = Instant::now();
    assert!(store.integrity_ok().unwrap());
    timings.push(("integrity_check", ms_since(start)));
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
        + std::fs::metadata(dir.path().join(format!("{DB_FILE}-wal")))
            .map(|m| m.len())
            .unwrap_or(0);

    eprintln!("\nnv-store scale test ({POSTINGS} postings, {APPS} applications):");
    for (what, ms) in &timings {
        eprintln!("  {what:<46} {ms:>9.1} ms");
    }
    eprintln!(
        "  database + WAL on disk: {:.1} MiB",
        size as f64 / 1_048_576.0
    );
}
