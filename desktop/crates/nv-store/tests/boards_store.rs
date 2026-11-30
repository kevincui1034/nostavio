//! Round 3 boards and companies (`nv_store::boards`): seeding, removal (which never touches
//! applications, saved jobs or postings), sweep health, domains, the icon cache and its
//! failure memory. Fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use nv_core::{
    Application, BoardRef, BoardSource, DomainSource, IconState, JobFacts, JobMarkAction, Portal,
    Posting, PostingKey, Timestamp,
};
use nv_store::{IconRecord, JobWrite, Store, StoreError, SweepOutcome};

const DAY: i64 = 86_400;

fn t0() -> Timestamp {
    Timestamp::parse("2026-11-01T10:00:00Z").unwrap()
}

fn bref(portal: Portal, board: &str, company: &str, domain: Option<&str>) -> BoardRef {
    BoardRef {
        portal,
        board: board.into(),
        company: company.into(),
        domain: domain.map(str::to_string),
    }
}

fn starter() -> Vec<BoardRef> {
    vec![
        bref(
            Portal::Greenhouse,
            "fernway",
            "Fernway",
            Some("Fernway.Example."),
        ),
        bref(Portal::Lever, "halden", "Halden", None),
        bref(
            Portal::Ashby,
            "northcove",
            "Northcove Health",
            Some("northcove.example"),
        ),
    ]
}

#[test]
fn seeding_adds_boards_and_companies_once() {
    let s = Store::open_in_memory().unwrap();
    assert_eq!(
        s.seed_boards(&starter(), BoardSource::Starter, t0())
            .unwrap(),
        3
    );
    // Again: nothing new.
    assert_eq!(
        s.seed_boards(&starter(), BoardSource::Settings, t0())
            .unwrap(),
        0
    );
    let boards = s.boards().unwrap();
    assert_eq!(boards.len(), 3);
    let nc = s.board(Portal::Ashby, "northcove").unwrap().unwrap();
    // The catalog's company id (the slug of the display name).
    assert_eq!(nc.company_id, "northcove-health");
    assert_eq!(nc.company_id, nv_core::jd::slug("Northcove Health"));
    assert_eq!(nc.source, BoardSource::Starter);
    assert_eq!(nc.added, t0());
    assert_eq!(nc.domain.as_deref(), Some("northcove.example"));
    // The domain is stored clean.
    let fw = s.company("fernway").unwrap().unwrap();
    assert_eq!(fw.domain.as_deref(), Some("fernway.example"));
    assert_eq!(fw.domain_source, Some(DomainSource::Starter));
    assert_eq!(fw.icon_state, IconState::None);
    let hd = s.company("halden").unwrap().unwrap();
    assert_eq!(hd.domain, None);
    assert_eq!(hd.domain_source, None);

    // A second board of a known company: the company keeps its row; one with no domain takes
    // the new board's.
    let more = vec![
        bref(
            Portal::Greenhouse,
            "halden-eu",
            "Halden",
            Some("halden.example"),
        ),
        bref(Portal::Lever, "fernway2", "Fernway", Some("other.example")),
    ];
    assert_eq!(s.seed_boards(&more, BoardSource::User, t0()).unwrap(), 2);
    assert_eq!(
        s.company("halden").unwrap().unwrap().domain.as_deref(),
        Some("halden.example")
    );
    assert_eq!(
        s.company("fernway").unwrap().unwrap().domain.as_deref(),
        Some("fernway.example")
    );
    assert_eq!(s.companies().unwrap().len(), 3);
    assert_eq!(
        s.board(Portal::Greenhouse, "halden-eu")
            .unwrap()
            .unwrap()
            .source,
        BoardSource::User
    );
}

#[test]
fn company_ids_follow_the_catalog() {
    assert_eq!(
        Store::company_id("Fernway Labs, Inc.", "x"),
        "fernway-labs-inc"
    );
    assert_eq!(Store::company_id("  ", "acme"), "acme");
    assert_eq!(
        Store::company_id("Northcove Health", "nc"),
        nv_core::jd::slug("Northcove Health")
    );
}

#[test]
fn removing_a_board_keeps_applications_saved_jobs_and_postings() {
    let s = Store::open_in_memory().unwrap();
    s.seed_boards(&starter(), BoardSource::Starter, t0())
        .unwrap();
    let key = PostingKey::new(Portal::Greenhouse, "fernway", "101");
    let saved_key = PostingKey::new(Portal::Greenhouse, "fernway", "102");
    for k in [&key, &saved_key] {
        let p = Posting {
            key: k.clone(),
            company: "Fernway".into(),
            role: "Platform Engineer".into(),
            ..Posting::default()
        };
        s.upsert_posting(&p).unwrap();
        s.upsert_job(&JobWrite {
            posting: &p,
            facts: &JobFacts::default(),
            company_id: "fernway",
            content_hash: "h",
            seen: t0(),
        })
        .unwrap();
    }
    s.set_mark(&saved_key, JobMarkAction::Save, t0()).unwrap();
    s.upsert_application(&Application {
        id: "app-1".into(),
        posting: key.clone(),
        company: "Fernway".into(),
        ..Application::default()
    })
    .unwrap();

    s.remove_board(Portal::Greenhouse, "fernway").unwrap();
    // The host then closes the board's open jobs (the catalog prunes them later).
    assert_eq!(
        s.close_board_jobs(Portal::Greenhouse, "fernway", t0())
            .unwrap(),
        2
    );
    assert_eq!(s.job(&key).unwrap().unwrap().closed, Some(t0()));
    assert_eq!(
        s.close_board_jobs(Portal::Greenhouse, "fernway", t0())
            .unwrap(),
        0,
        "already closed"
    );
    assert_eq!(s.board(Portal::Greenhouse, "fernway").unwrap(), None);
    assert_eq!(s.boards().unwrap().len(), 2);
    // Everything else stays.
    assert!(s.application("app-1").unwrap().is_some());
    assert!(s.posting(&key).unwrap().is_some());
    assert!(s.job(&key).unwrap().is_some());
    let marks = s.marks(std::slice::from_ref(&saved_key)).unwrap();
    assert!(
        marks
            .iter()
            .any(|m| m.key == saved_key && m.saved.is_some())
    );
    assert!(s.company("fernway").unwrap().is_some(), "the company stays");
    // Twice: not found.
    assert!(matches!(
        s.remove_board(Portal::Greenhouse, "fernway"),
        Err(StoreError::NotFound { .. })
    ));
    // Seeding again brings it back (the host's kv flag keeps it from happening on its own).
    assert_eq!(
        s.seed_boards(&starter(), BoardSource::Starter, t0())
            .unwrap(),
        1
    );
}

#[test]
fn sweeps_are_recorded_per_board() {
    let s = Store::open_in_memory().unwrap();
    s.seed_boards(&starter(), BoardSource::Starter, t0())
        .unwrap();
    let t1 = t0().add_secs(3600);
    s.record_sweep(
        Portal::Lever,
        "halden",
        &SweepOutcome::Failed {
            error: "Board not found (404)\nsecond line".into(),
        },
        t1,
    )
    .unwrap();
    let t2 = t1.add_secs(3600);
    s.record_sweep(
        Portal::Lever,
        "halden",
        &SweepOutcome::Failed {
            error: "x".repeat(1000),
        },
        t2,
    )
    .unwrap();
    let b = s.board(Portal::Lever, "halden").unwrap().unwrap();
    assert_eq!(b.failures, 2);
    assert_eq!(b.last_sweep, Some(t2));
    assert_eq!(b.last_error_at, Some(t2));
    assert_eq!(b.last_ok, None);
    assert_eq!(b.last_error.as_deref().map(str::len), Some(200));

    let t3 = t2.add_secs(3600);
    s.record_sweep(Portal::Lever, "halden", &SweepOutcome::Ok { open: 12 }, t3)
        .unwrap();
    let b = s.board(Portal::Lever, "halden").unwrap().unwrap();
    assert_eq!(b.failures, 0);
    assert_eq!(b.open_count, 12);
    assert_eq!(b.last_ok, Some(t3));
    assert_eq!(b.last_sweep, Some(t3));
    assert_eq!(b.last_error, None);

    // The first failure keeps only its first line.
    s.record_sweep(
        Portal::Greenhouse,
        "fernway",
        &SweepOutcome::Failed {
            error: "Board not found (404)\nsecond line".into(),
        },
        t3,
    )
    .unwrap();
    assert_eq!(
        s.board(Portal::Greenhouse, "fernway")
            .unwrap()
            .unwrap()
            .last_error
            .as_deref(),
        Some("Board not found (404)")
    );
    // A board removed meanwhile: nothing happens.
    s.record_sweep(Portal::Ashby, "gone", &SweepOutcome::Ok { open: 1 }, t3)
        .unwrap();
}

#[test]
fn a_boards_apply_links_newest_first() {
    let s = Store::open_in_memory().unwrap();
    for (id, link, secs) in [
        ("1", "https://fernway.example/jobs?gh_jid=1", 10),
        ("2", "", 30),
        ("3", "https://careers.fernway.example/3", 20),
    ] {
        s.upsert_posting(&Posting {
            key: PostingKey::new(Portal::Greenhouse, "fernway", id),
            apply_url: link.into(),
            fetched_at: Timestamp::from_unix(secs),
            ..Posting::default()
        })
        .unwrap();
    }
    s.upsert_posting(&Posting {
        key: PostingKey::new(Portal::Lever, "fernway", "9"),
        apply_url: "https://elsewhere.example/9".into(),
        ..Posting::default()
    })
    .unwrap();
    assert_eq!(
        s.board_apply_links(Portal::Greenhouse, "fernway", 10)
            .unwrap(),
        [
            "",
            "https://careers.fernway.example/3",
            "https://fernway.example/jobs?gh_jid=1"
        ]
    );
    assert_eq!(
        s.board_apply_links(Portal::Greenhouse, "fernway", 1)
            .unwrap()
            .len(),
        1
    );
    assert!(
        s.board_apply_links(Portal::Ashby, "fernway", 10)
            .unwrap()
            .is_empty()
    );
}

fn icon(n: u8, at: Timestamp) -> IconRecord {
    IconRecord {
        file: format!("icons/{n:016x}.png"),
        etag: format!("etag-{n}"),
        fetched: at,
    }
}

#[test]
fn the_icon_cache_and_its_schedule() {
    let s = Store::open_in_memory().unwrap();
    s.seed_boards(&starter(), BoardSource::Starter, t0())
        .unwrap();
    let now = t0();
    // Halden has no domain: never due.
    let due: Vec<_> = s
        .icons_due(now, 10)
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(due, ["fernway", "northcove-health"]);
    assert_eq!(s.icons_due(now, 1).unwrap().len(), 1);
    assert_eq!(s.icon("fernway").unwrap(), None);

    // Stored: ready, not due again for 90 days.
    s.set_icon("fernway", &icon(1, now)).unwrap();
    assert_eq!(s.icon("fernway").unwrap(), Some(icon(1, now)));
    let c = s.company("fernway").unwrap().unwrap();
    assert_eq!(c.icon_state, IconState::Ready);
    assert_eq!(c.icon_etag.as_deref(), Some("etag-1"));
    let ids = |at: Timestamp| -> Vec<String> {
        s.icons_due(at, 10)
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect()
    };
    assert_eq!(ids(now.add_secs(89 * DAY)), ["northcove-health"]);
    assert_eq!(
        ids(now.add_secs(91 * DAY)),
        ["northcove-health", "fernway"],
        "never-fetched first"
    );

    // A failure: remembered until the retry time.
    s.icon_failed("northcove-health", now.add_secs(7 * DAY), false)
        .unwrap();
    assert_eq!(s.icon_failures("northcove-health").unwrap(), 1);
    assert_eq!(
        s.company("northcove-health").unwrap().unwrap().icon_state,
        IconState::Failed
    );
    assert!(ids(now.add_secs(6 * DAY)).is_empty());
    assert_eq!(ids(now.add_secs(7 * DAY)), ["northcove-health"]);

    // A refresh failure keeps the cached icon.
    s.icon_failed("fernway", now.add_secs(97 * DAY), false)
        .unwrap();
    assert_eq!(
        s.company("fernway").unwrap().unwrap().icon_state,
        IconState::Ready
    );
    assert!(s.icon("fernway").unwrap().is_some());

    // Refused: never due, until the domain is set again.
    s.icon_failed("northcove-health", now.add_secs(30 * DAY), true)
        .unwrap();
    assert_eq!(
        s.company("northcove-health").unwrap().unwrap().icon_state,
        IconState::Refused
    );
    assert!(!ids(now.add_secs(400 * DAY)).contains(&"northcove-health".to_string()));
    // The same domain again forgets the failures and the refusal.
    let c = s
        .set_company_domain(
            "northcove-health",
            Some("northcove.example"),
            DomainSource::User,
        )
        .unwrap();
    assert_eq!(c.icon_state, IconState::None);
    assert_eq!(c.domain_source, Some(DomainSource::User));
    assert_eq!(s.icon_failures("northcove-health").unwrap(), 0);
    assert!(ids(now).contains(&"northcove-health".to_string()));

    // A new domain resets the icon.
    let c = s
        .set_company_domain("fernway", Some(" FERNWAY.example "), DomainSource::User)
        .unwrap();
    assert_eq!(c.domain.as_deref(), Some("fernway.example"));
    assert_eq!(c.icon_state, IconState::Ready, "same domain: icon kept");
    let c = s
        .set_company_domain("fernway", Some("fernway-labs.example"), DomainSource::User)
        .unwrap();
    assert_eq!(c.icon_state, IconState::None);
    assert_eq!(c.icon_etag, None);
    assert_eq!(s.icon("fernway").unwrap(), None);
    // Cleared.
    let c = s
        .set_company_domain("fernway", None, DomainSource::User)
        .unwrap();
    assert_eq!(c.domain, None);
    assert_eq!(c.domain_source, None);

    // Unknown companies.
    assert!(matches!(
        s.set_company_domain("nobody", Some("x.example"), DomainSource::User),
        Err(StoreError::NotFound { .. })
    ));
    assert!(matches!(
        s.set_icon("nobody", &icon(2, now)),
        Err(StoreError::NotFound { .. })
    ));
    assert!(matches!(
        s.icon_failed("nobody", now, false),
        Err(StoreError::NotFound { .. })
    ));
}
