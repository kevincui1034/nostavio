//! `seed_demo` then every implemented reader returns exactly the demo data.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use nv_core::AppStatus;
use nv_core::demo::workspace;
use nv_store::{DB_FILE, Store};

#[test]
fn seed_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join(DB_FILE)).unwrap();
    let ws = workspace();
    store.seed_demo(&ws).unwrap();
    assert!(store.is_demo().unwrap());

    assert_eq!(store.get_settings().unwrap(), ws.settings);
    let view = store.workspace_view().unwrap();
    assert_eq!(view.identity, ws.view.identity);
    assert_eq!(view.profile, ws.view.profile);
    assert_eq!(view.voice, ws.view.voice);
    assert_eq!(view.notes, ws.view.notes);
    assert_eq!(view.bank, ws.view.bank);
    assert_eq!(view.library.len(), ws.view.library.len());
    assert_eq!(view.skills.len(), 30);
    assert_eq!(view.skills.iter().filter(|s| !s.confirmed).count(), 4);
    // Confirmed skills sort first.
    assert!(view.skills[0].confirmed);

    let mut versions = store.versions().unwrap();
    versions.sort_by(|a, b| a.id.cmp(&b.id));
    let mut expected = ws.versions.clone();
    expected.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(versions, expected);
    assert_eq!(store.repos().unwrap().len(), 2);
    assert_eq!(store.devices().unwrap(), ws.devices);
    assert_eq!(store.grants().unwrap(), ws.grants);

    let (page, total) = store.ranked_page(0, 5).unwrap();
    assert_eq!(total, 8);
    assert_eq!(page.len(), 5);
    assert_eq!(page[0], ws.ranked[0]);
    let (page2, _) = store.ranked_page(1, 5).unwrap();
    assert_eq!(page2.len(), 3);
    assert_eq!(store.ranking_updated_at().unwrap(), Some(ws.feed_updated));

    let (apps, total) = store.applications_page(&[], 0, 100).unwrap();
    // The nine round-2 applications and the five round 3 adds (a mid-wizard one, four sent).
    assert_eq!(total, 14);
    assert_eq!(apps[0].id, "app-fernway", "most recently updated first");
    let fernway = store.application("app-fernway").unwrap().unwrap();
    assert_eq!(&fernway, ws.application("app-fernway").unwrap());
    let (needs_you, n) = store
        .applications_page(
            &[
                AppStatus::NeedsYou,
                AppStatus::ReadyToSubmit,
                AppStatus::Uncertain,
            ],
            0,
            100,
        )
        .unwrap();
    // Fernway (a question), Glasswing (a version approval), Kestrel, Pinecrest, and Tallowind
    // (a step the user finishes).
    assert_eq!(n, 5);
    assert!(needs_you.iter().all(|a| matches!(
        a.status,
        AppStatus::NeedsYou | AppStatus::ReadyToSubmit | AppStatus::Uncertain
    )));

    let usage = store
        .usage_summary(ws.usage.since, ws.usage.budget_tokens)
        .unwrap();
    assert_eq!(usage.total.total_tokens(), ws.usage.total.total_tokens());
    assert_eq!(usage.applications, ws.usage.applications);
    assert_eq!(usage.no_ai_applications, ws.usage.no_ai_applications);
    assert_eq!(
        usage.median_tokens_per_application,
        ws.usage.median_tokens_per_application
    );
    let cost = usage.total.cost_usd.unwrap();
    assert!((cost - ws.usage.total.cost_usd.unwrap()).abs() < 1e-9);
}

/// Every value `seed_demo` writes comes back equal, through a closed and reopened file.
#[test]
fn whole_demo_workspace_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE);
    let ws = workspace();
    Store::open(&path).unwrap().seed_demo(&ws).unwrap();
    let store = Store::open(&path).unwrap();

    let by_id = |mut v: Vec<nv_core::Skill>| {
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v
    };
    let view = store.workspace_view().unwrap();
    assert_eq!(view.identity, ws.view.identity);
    assert_eq!(view.profile, ws.view.profile);
    assert_eq!(view.voice, ws.view.voice);
    assert_eq!(view.notes, ws.view.notes);
    assert_eq!(view.bank, ws.view.bank);
    assert_eq!(view.resume_imports, ws.view.resume_imports);
    assert_eq!(
        view.resume_imports.len(),
        2,
        "the demo history, newest first"
    );
    assert_eq!(by_id(view.skills.clone()), by_id(ws.view.skills.clone()));
    let mut library = ws.view.library.clone();
    library.sort_by(|a, b| (&a.question_norm, &a.id).cmp(&(&b.question_norm, &b.id)));
    assert_eq!(view.library, library);
    for a in &ws.view.library {
        assert_eq!(store.answer(&a.id).unwrap().as_ref(), Some(a));
    }
    for n in &ws.view.notes {
        assert_eq!(store.note(&n.id).unwrap().as_ref(), Some(n));
    }

    assert_eq!(store.get_settings().unwrap(), ws.settings);
    for v in &ws.versions {
        assert_eq!(store.version(&v.id).unwrap().as_ref(), Some(v));
    }
    assert_eq!(store.versions().unwrap().len(), ws.versions.len());
    let mut repos = ws.repos.clone();
    repos.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(store.repos().unwrap(), repos);

    let mut postings = store.postings().unwrap();
    postings.sort_by(|a, b| a.key.cmp(&b.key));
    let mut expected: Vec<_> = ws.postings.iter().chain(&ws.catalog).cloned().collect();
    expected.sort_by(|a, b| a.key.cmp(&b.key));
    assert_eq!(postings, expected);
    for p in ws.postings.iter().chain(&ws.catalog) {
        assert_eq!(store.posting(&p.key).unwrap().as_ref(), Some(p));
    }
    let (ranked, total) = store.ranked_page(0, 1_000).unwrap();
    assert_eq!(total as usize, ws.ranked.len());
    assert_eq!(ranked, ws.ranked);

    let (apps, total) = store.applications_page(&[], 0, 1_000).unwrap();
    assert_eq!(total as usize, ws.applications.len());
    for a in &ws.applications {
        assert_eq!(store.application(&a.id).unwrap().as_ref(), Some(a));
        assert_eq!(
            store.application_by_posting(&a.posting).unwrap().as_ref(),
            Some(a)
        );
        assert_eq!(store.open_needs(&a.id).unwrap(), a.needs, "{}", a.id);
        assert!(apps.contains(a));
    }
    let queued: Vec<_> = ws
        .applications
        .iter()
        .filter(|a| a.status == AppStatus::Queued)
        .map(|a| a.id.clone())
        .collect();
    assert_eq!(store.queued_ids().unwrap(), queued);
    let mut flight: Vec<_> = ws
        .applications
        .iter()
        .filter(|a| matches!(a.status, AppStatus::Working | AppStatus::Submitting))
        .cloned()
        .collect();
    flight.sort_by(|a, b| (a.updated, &a.id).cmp(&(b.updated, &b.id)));
    assert_eq!(store.in_flight().unwrap(), flight);

    assert_eq!(store.grants().unwrap(), ws.grants);
    for g in &ws.grants {
        assert_eq!(store.grant(&g.id).unwrap().as_ref(), Some(g));
        for a in &g.application_ids {
            let live = store.live_grant_for(a, ws.now).unwrap();
            assert_eq!(live.is_some(), g.covers(a, ws.now));
        }
    }
    assert_eq!(store.devices().unwrap(), ws.devices);
    for d in &ws.devices {
        assert_eq!(store.device(&d.id).unwrap().as_ref(), Some(d));
    }
    assert!(store.open_intents().unwrap().is_empty());
    assert!(store.integrity_ok().unwrap());
}

/// Round 3: the catalog, boards, companies, marks, tracking, the snapshot, notes and sessions.
#[test]
fn round3_demo_data_is_seeded() {
    use nv_core::{JobFilters, JobSort};
    use nv_store::JobQuery;
    let store = Store::open_in_memory().unwrap();
    let mut store = store;
    let ws = workspace();
    store.seed_demo(&ws).unwrap();

    assert_eq!(store.jobs_count().unwrap() as usize, ws.jobs.len());
    assert_eq!(store.boards().unwrap().len(), ws.boards.len());
    assert_eq!(store.companies().unwrap().len(), ws.companies.len());
    assert_eq!(store.jobs_seen().unwrap(), Some(ws.jobs_seen));
    for j in &ws.jobs {
        let row = store.job(&j.card.key).unwrap().unwrap();
        assert_eq!(row.facts, j.facts, "{}", j.card.key);
        assert_eq!(row.matched.breakdown, j.breakdown);
        assert_eq!(row.closed, j.closed);
        assert_eq!(row.dup_of, j.dup_of);
        // The card the store builds is the demo's.
        assert_eq!(row.card(Some(ws.jobs_seen)), j.card, "{}", j.card.key);
    }
    let q = JobQuery {
        filters: JobFilters::default(),
        sort: JobSort::Best,
        limit: 100,
        now: ws.now,
        seen: Some(ws.jobs_seen),
        ..JobQuery::default()
    };
    let (rows, total) = store.search_jobs(&q).unwrap();
    let eligible = ws
        .jobs
        .iter()
        .filter(|j| {
            j.card.hard_rule.is_none()
                && j.closed.is_none()
                && j.dup_of.is_none()
                && (j.card.state != nv_core::JobState::Hidden)
        })
        .count();
    assert_eq!(total as usize, eligible);
    assert!(rows.windows(2).all(|w| w[0].fit >= w[1].fit));
    let (found, n) = store
        .search_jobs(&JobQuery {
            // A prefix of a company the feed reads (the company sites have no catalog rows).
            query: "kestr".into(),
            ..q.clone()
        })
        .unwrap();
    assert!(
        n >= 1 && found.iter().all(|r| r.company == "Kestrel Pay"),
        "{n}"
    );

    for t in &ws.tracking {
        let stored = store.tracking(&t.application_id).unwrap().unwrap();
        let mut expected = t.clone();
        expected.no_reply_after = None; // computed on read, never stored
        assert_eq!(stored, expected);
    }
    for snap in &ws.snapshots {
        assert_eq!(
            store.snapshot(&snap.application_id).unwrap().as_ref(),
            Some(snap)
        );
    }
    assert_eq!(store.portal_notes().unwrap().len(), ws.portal_notes.len());
    assert_eq!(store.sessions().unwrap().len(), ws.sessions.len());
}
