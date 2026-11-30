//! The duplicate-submission guard survives the store going away, and two connections on one
//! file do not corrupt it.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::path::Path;
use std::process::Command;

use nv_core::{AppStatus, Application, Portal, PostingKey, SubmitIntent, Timestamp};
use nv_store::{DB_FILE, IntentState, Store};

fn t(secs: i64) -> Timestamp {
    Timestamp::from_unix(1_795_000_000 + secs)
}

fn app(id: &str, status: AppStatus) -> Application {
    Application {
        id: id.into(),
        posting: PostingKey::new(Portal::Greenhouse, "testboard", id),
        company: "Testco".into(),
        role: "Engineer".into(),
        status,
        created: t(0),
        updated: t(1),
        ..Application::default()
    }
}

fn intent(id: &str) -> SubmitIntent {
    SubmitIntent {
        application_id: id.into(),
        created: t(2),
        fingerprint: "0f".repeat(32),
        grant_id: Some("grant-1".into()),
    }
}

#[test]
fn an_unresolved_intent_is_open_after_the_store_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE);
    {
        let store = Store::open(&path).unwrap();
        store
            .upsert_application(&app("app-1", AppStatus::Submitting))
            .unwrap();
        store.write_intent(&intent("app-1")).unwrap();
        // Dropped here without resolving.
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.open_intents().unwrap(), vec![intent("app-1")]);
    assert_eq!(
        store.intent("app-1").unwrap().unwrap().state,
        IntentState::Open
    );
    // The guard holds: a second intent for the same application is refused.
    assert!(store.write_intent(&intent("app-1")).is_err());
    let flight: Vec<_> = store
        .in_flight()
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect();
    assert_eq!(flight, ["app-1"]);
}

#[test]
fn an_unresolved_intent_is_open_after_the_store_is_leaked() {
    // `mem::forget` skips the clean close (no checkpoint, WAL left behind), like a crash
    // inside this process; a second connection must still see the intent.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE);
    let store = Store::open(&path).unwrap();
    store
        .upsert_application(&app("app-1", AppStatus::Submitting))
        .unwrap();
    store.write_intent(&intent("app-1")).unwrap();
    let seq = store.append_event(t(3), "app.updated", "{}").unwrap();
    std::mem::forget(store);
    assert!(dir.path().join(format!("{DB_FILE}-wal")).exists());
    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.open_intents().unwrap(), vec![intent("app-1")]);
    assert_eq!(reopened.head_seq().unwrap(), seq);
}

const CHILD_ENV: &str = "NV_STORE_CRASH_CHILD_DB";

/// Runs only as the child of `an_unresolved_intent_survives_a_process_abort`: writes an intent
/// and aborts the process before anything else can run.
#[test]
fn crash_child() {
    let Ok(db) = std::env::var(CHILD_ENV) else {
        return; // normal test runs: nothing to do
    };
    let store = Store::open(Path::new(&db)).unwrap();
    store
        .upsert_application(&app("app-crash", AppStatus::Submitting))
        .unwrap();
    store.write_intent(&intent("app-crash")).unwrap();
    store.append_event(t(3), "app.updated", "{}").unwrap();
    std::process::abort();
}

#[test]
fn an_unresolved_intent_survives_a_process_abort() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE);
    // Create the schema first so the child only does the write.
    drop(Store::open(&path).unwrap());
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_child", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, &path)
        .status()
        .unwrap();
    assert!(!status.success(), "the child aborts after writing");
    let store = Store::open(&path).unwrap();
    assert_eq!(store.open_intents().unwrap(), vec![intent("app-crash")]);
    assert_eq!(store.head_seq().unwrap(), 1);
    assert_eq!(
        store.in_flight().unwrap().first().map(|a| a.status),
        Some(AppStatus::Submitting)
    );
    assert!(store.integrity_ok().unwrap());
}

#[test]
fn two_connections_write_and_read_without_corruption() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE);
    drop(Store::open(&path).unwrap());
    const N: usize = 200;

    let p1 = path.clone();
    let events = std::thread::spawn(move || {
        let s = Store::open(&p1).unwrap();
        for i in 0..N {
            s.append_event(t(i as i64), "app.updated", "{}").unwrap();
        }
    });
    let p2 = path.clone();
    let apps = std::thread::spawn(move || {
        let mut s = Store::open(&p2).unwrap();
        for i in 0..N {
            let a = app(&format!("app-{i:04}"), AppStatus::Queued);
            if i % 10 == 0 {
                // Multi-row transactions interleave with the other writer's commits.
                s.transaction(|s| {
                    s.upsert_application(&a)?;
                    s.kv_set(&format!("k{i}"), "v")
                })
                .unwrap();
            } else {
                s.upsert_application(&a).unwrap();
            }
        }
    });
    let p3 = path.clone();
    let reader = std::thread::spawn(move || {
        let s = Store::open_read_only(&p3).unwrap();
        let mut last_total = 0;
        for _ in 0..100 {
            let (items, total) = s.applications_page(&[], 0, 1_000).unwrap();
            assert_eq!(
                items.len() as u32,
                total,
                "count and rows come from one snapshot"
            );
            assert!(total >= last_total);
            last_total = total;
            let q = s.queued_ids().unwrap();
            assert!(q.len() >= total as usize);
        }
    });
    events.join().unwrap();
    apps.join().unwrap();
    reader.join().unwrap();

    let s = Store::open(&path).unwrap();
    assert_eq!(s.head_seq().unwrap(), N as u64);
    let (_, total) = s.applications_page(&[], 0, 0).unwrap();
    assert_eq!(total as usize, N);
    let q = s.queued_ids().unwrap();
    let mut sorted = q.clone();
    sorted.sort();
    assert_eq!(q, sorted, "queue positions follow insertion order");
    assert!(s.integrity_ok().unwrap());
}
