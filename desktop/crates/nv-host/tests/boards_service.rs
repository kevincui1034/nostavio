//! Round 3 boards (`services/boards.rs`): the one-time seeding (settings, else the starter
//! list), `boards.resolve` without the network, `boards.add` checked with one listing through
//! the feed, and `boards.remove` closing the board's jobs while applications, saved jobs and
//! postings stay. A fake feed and a fake browser; no network, no Chrome.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_support::*;
use futures::future::BoxFuture;
use nv_core::{
    Application, BoardRef, BoardSource, DomainSource, JobFacts, JobMarkAction, Portal, Posting,
    PostingKey, Settings, Timestamp,
};
use nv_host::BrowserChoice;
use nv_proto::*;

/// Serves the boards it holds; any other board answers 404. Records every listing.
#[derive(Default)]
struct BoardFeed {
    boards: Mutex<HashMap<String, Vec<Posting>>>,
    listed: Mutex<Vec<String>>,
}

impl BoardFeed {
    fn with(boards: &[(Portal, &str, usize)]) -> Arc<BoardFeed> {
        let f = BoardFeed::default();
        for (portal, board, n) in boards {
            let postings = (0..*n)
                .map(|i| Posting {
                    key: PostingKey::new(*portal, *board, format!("{i}")),
                    company: "Acme Labs".into(),
                    role: format!("Engineer {i}"),
                    ..Posting::default()
                })
                .collect();
            f.boards
                .lock()
                .unwrap()
                .insert(format!("{portal}:{board}"), postings);
        }
        Arc::new(f)
    }

    fn listed(&self) -> Vec<String> {
        self.listed.lock().unwrap().clone()
    }
}

impl nv_feed::Feed for BoardFeed {
    fn list_board<'a>(
        &'a self,
        board: &'a BoardRef,
    ) -> BoxFuture<'a, nv_feed::Result<Vec<Posting>>> {
        let key = format!("{}:{}", board.portal, board.board);
        self.listed.lock().unwrap().push(key.clone());
        let r = self
            .boards
            .lock()
            .unwrap()
            .get(&key)
            .cloned()
            .ok_or(nv_feed::FeedError::Status {
                status: 404,
                url: format!("https://boards.test/{key}"),
            });
        Box::pin(async move { r })
    }

    fn fetch_posting<'a>(&'a self, key: &'a PostingKey) -> BoxFuture<'a, nv_feed::Result<Posting>> {
        Box::pin(async move { Err(nv_feed::FeedError::NotFound(key.clone())) })
    }
}

async fn host(dir: &std::path::Path, feed: Arc<BoardFeed>) -> TestHost {
    let agent = ScriptedAgent::new(|_| Box::pin(async { Vec::new() }));
    start_host(
        dir,
        inject(
            BrowserChoice::Custom(MultiFake::new(greenhouse_like())),
            feed,
            agent,
        ),
    )
    .await
}

/// Wait until the feed has not been asked anything for a while (a background sweep is done).
async fn settle(feed: &BoardFeed) {
    let mut last = usize::MAX;
    loop {
        let n = feed.listed().len();
        if n == last {
            return;
        }
        last = n;
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

fn no_boards() -> Settings {
    let mut s = test_settings();
    s.boards.clear();
    s
}

async fn next_boards(
    bus: &mut tokio::sync::broadcast::Receiver<EventEnvelope>,
) -> Vec<nv_core::BoardStatus> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Event::BoardsUpdated(b) = bus.recv().await.unwrap().event {
                return b;
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_starter_list_is_seeded_once() {
    let dir = temp();
    seed(dir.path(), &no_boards());
    let feed = BoardFeed::with(&[]);
    let t = host(dir.path(), feed.clone()).await;
    let boards = t
        .client
        .call::<methods::BoardsList>(Empty {})
        .await
        .unwrap();
    assert_eq!(boards.len(), 24);
    assert!(boards.iter().all(|b| b.source == BoardSource::Starter));
    let stripe = boards.iter().find(|b| b.board == "stripe").unwrap();
    assert_eq!(stripe.domain.as_deref(), Some("stripe.com"));
    assert_eq!(stripe.company_id, "stripe");
    let mg = boards.iter().find(|b| b.board == "matchgroup").unwrap();
    assert_eq!(mg.company_id, "match-group");
    assert_eq!(mg.domain, None);
    // Seeding never touched the network.
    assert!(feed.listed().is_empty());

    // Removing a board is kept across a restart: the starter list does not come back.
    t.client
        .call::<methods::BoardsRemove>(BoardKeyParams {
            portal: Portal::Lever,
            board: "spotify".into(),
        })
        .await
        .unwrap();
    t.shutdown().await;
    let t = host(dir.path(), feed.clone()).await;
    let boards = t
        .client
        .call::<methods::BoardsList>(Empty {})
        .await
        .unwrap();
    assert_eq!(boards.len(), 23);
    assert!(!boards.iter().any(|b| b.board == "spotify"));
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_users_own_boards_are_seeded_when_set() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let t = host(dir.path(), BoardFeed::with(&[])).await;
    let boards = t
        .client
        .call::<methods::BoardsList>(Empty {})
        .await
        .unwrap();
    assert_eq!(boards.len(), test_settings().boards.len());
    assert!(boards.iter().all(|b| b.source == BoardSource::Settings));
    let nc = boards.iter().find(|b| b.board == "northcove").unwrap();
    // The catalog's company id.
    assert_eq!(nc.company_id, nv_core::jd::slug("Northcove Health"));
    t.shutdown().await;
}

/// Each sweep records every board's health on its row (Settings › BOARDS): the time, the open
/// count, the failure streak and its one-line reason, and a good sweep ends the streak.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sweep_records_each_boards_health() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    // Fernway (Greenhouse) lists two postings; every other board answers 404.
    let feed = BoardFeed::with(&[(Portal::Greenhouse, "fernway", 2)]);
    let t = host(dir.path(), feed.clone()).await;
    let ctx = t.host.ctx.clone();
    settle(&feed).await;
    let row = |board: &str| {
        ctx.store()
            .unwrap()
            .boards()
            .unwrap()
            .into_iter()
            .find(|b| b.board == board)
            .unwrap()
    };
    for round in 1..=2u32 {
        ctx.services.feed.sweep_once(&ctx).await;
        let fernway = row("fernway");
        assert!(fernway.last_sweep.is_some());
        assert_eq!(fernway.last_ok, fernway.last_sweep);
        assert_eq!(fernway.open_count, 2);
        assert_eq!(fernway.failures, 0);
        assert_eq!(fernway.last_error, None);
        let halden = row("halden");
        assert!(halden.last_sweep.is_some());
        assert_eq!(halden.last_ok, None);
        assert_eq!(halden.failures, round, "a streak of failed sweeps");
        let why = halden.last_error.clone().unwrap();
        assert!(why.contains("404") && !why.contains('\n'), "{why}");
        assert_eq!(halden.last_error_at, halden.last_sweep);
    }
    // The board answers again: the streak ends and its open count is recorded.
    feed.boards.lock().unwrap().insert(
        "lever:halden".into(),
        vec![Posting {
            key: PostingKey::new(Portal::Lever, "halden", "1"),
            company: "Halden".into(),
            role: "Engineer".into(),
            ..Posting::default()
        }],
    );
    ctx.services.feed.sweep_once(&ctx).await;
    let halden = row("halden");
    assert_eq!(halden.failures, 0);
    assert_eq!(halden.open_count, 1);
    assert_eq!(halden.last_error, None);
    assert!(halden.last_ok.is_some());
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resolving_a_link_never_fetches() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let feed = BoardFeed::with(&[]);
    let t = host(dir.path(), feed.clone()).await;
    let resolve = |url: &str| {
        let c = t.client.clone();
        let url = url.to_string();
        async move {
            c.call::<methods::BoardsResolve>(BoardUrlParams { url })
                .await
                .unwrap()
        }
    };
    let c = resolve("https://boards.greenhouse.io/fernway").await;
    let b = c.board.unwrap();
    assert_eq!(
        (b.portal, b.board.as_str()),
        (Portal::Greenhouse, "fernway")
    );
    assert!(c.already_added);
    let c = resolve("https://jobs.lever.co/newco/").await;
    let b = c.board.unwrap();
    assert_eq!((b.portal, b.board.as_str()), (Portal::Lever, "newco"));
    assert!(!c.already_added);
    for not_ours in [
        "https://tallowind.wd5.myworkdayjobs.com/careers/job/x_R1",
        "https://fernway.example/careers",
        "not a link",
        "",
    ] {
        let c = resolve(not_ours).await;
        assert!(c.board.is_none(), "{not_ours}");
        assert!(!c.reason.is_empty(), "{not_ours}");
    }
    assert!(feed.listed().is_empty(), "resolve is pure");
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adding_a_board_checks_it_with_one_listing() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let feed = BoardFeed::with(&[(Portal::Greenhouse, "acme-labs", 3)]);
    let t = host(dir.path(), feed.clone()).await;
    let ctx = t.host.ctx.clone();
    let mut bus = ctx.bus.subscribe();

    let status = ctx
        .services
        .boards
        .add_board(
            &ctx,
            BoardRef {
                portal: Portal::Greenhouse,
                board: "Acme-Labs".into(),
                company: "Acme".into(),
                domain: None,
            },
            Some("Acme Labs".into()),
            Some("https://www.acme-labs.example/careers".into()),
        )
        .await
        .unwrap();
    assert_eq!(status.board, "acme-labs");
    assert_eq!(status.company, "Acme Labs");
    assert_eq!(status.company_id, "acme-labs");
    assert_eq!(status.source, BoardSource::User);
    assert_eq!(status.domain.as_deref(), Some("acme-labs.example"));
    assert_eq!(status.open_count, 3);
    assert!(status.last_ok.is_some());
    // The first listing after the add is the check itself.
    assert_eq!(feed.listed()[0], "greenhouse:acme-labs");
    let company = ctx.store().unwrap().company("acme-labs").unwrap().unwrap();
    assert_eq!(company.domain_source, Some(DomainSource::User));
    let published = next_boards(&mut bus).await;
    assert!(published.iter().any(|b| b.board == "acme-labs"));

    // Again: already there.
    let e = ctx
        .services
        .boards
        .add_board(
            &ctx,
            BoardRef {
                portal: Portal::Greenhouse,
                board: "acme-labs".into(),
                ..BoardRef::default()
            },
            None,
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Conflict);

    // Refusals, none of which stores anything.
    let before = ctx.store().unwrap().boards().unwrap().len();
    for (portal, board, domain) in [
        (Portal::Lever, "nosuchboard", None),
        (Portal::Workday, "tallowind.wd5.careers", None),
        (Portal::Greenhouse, "acme labs/../x", None),
        (Portal::Greenhouse, "", None),
        (Portal::Ashby, "fine", Some("localhost")),
        (Portal::Ashby, "fine", Some("10.0.0.1")),
    ] {
        let e = ctx
            .services
            .boards
            .add_board(
                &ctx,
                BoardRef {
                    portal,
                    board: board.into(),
                    ..BoardRef::default()
                },
                None,
                domain.map(str::to_string),
            )
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{portal}:{board}: {e:?}");
    }
    assert_eq!(ctx.store().unwrap().boards().unwrap().len(), before);
    assert!(
        !feed
            .listed()
            .iter()
            .any(|l| l.contains("tallowind") || l.contains("..")),
        "refused boards never reach the feed"
    );

    // Over the wire, from a link (after the sweep the first add asked for has finished).
    settle(&feed).await;
    let feed_lists = feed.listed().len();
    let added = t
        .client
        .call::<methods::BoardsAdd>(BoardAddParams {
            url: "https://jobs.lever.co/nosuchboard".into(),
            company: None,
            domain: None,
        })
        .await
        .unwrap_err();
    assert_eq!(added.code(), Some(ErrorCode::BadRequest));
    assert_eq!(feed.listed().len(), feed_lists + 1, "exactly one listing");
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn removing_a_board_closes_its_jobs_and_keeps_the_rest() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let t = host(dir.path(), BoardFeed::with(&[])).await;
    let ctx = t.host.ctx.clone();
    let now = Timestamp::now();
    let applied = PostingKey::new(Portal::Greenhouse, "fernway", "101");
    let saved = PostingKey::new(Portal::Greenhouse, "fernway", "102");
    {
        let s = ctx.store().unwrap();
        for k in [&applied, &saved] {
            let p = Posting {
                key: k.clone(),
                company: "Fernway".into(),
                role: "Platform Engineer".into(),
                ..Posting::default()
            };
            s.upsert_posting(&p).unwrap();
            s.upsert_job(&nv_store::JobWrite {
                posting: &p,
                facts: &JobFacts::default(),
                company_id: "fernway",
                content_hash: "h",
                seen: now,
            })
            .unwrap();
        }
        s.set_mark(&saved, JobMarkAction::Save, now).unwrap();
        s.upsert_application(&Application {
            id: "app-1".into(),
            posting: applied.clone(),
            company: "Fernway".into(),
            ..Application::default()
        })
        .unwrap();
    }
    let mut bus = ctx.bus.subscribe();
    t.client
        .call::<methods::BoardsRemove>(BoardKeyParams {
            portal: Portal::Greenhouse,
            board: "fernway".into(),
        })
        .await
        .unwrap();
    let published = next_boards(&mut bus).await;
    assert!(!published.iter().any(|b| b.board == "fernway"));
    {
        let s = ctx.store().unwrap();
        assert_eq!(s.board(Portal::Greenhouse, "fernway").unwrap(), None);
        assert!(s.job(&applied).unwrap().unwrap().closed.is_some());
        assert!(s.job(&saved).unwrap().unwrap().closed.is_some());
        assert!(s.application("app-1").unwrap().is_some());
        assert!(s.posting(&saved).unwrap().is_some());
        assert!(
            s.marks(std::slice::from_ref(&saved)).unwrap()[0]
                .saved
                .is_some()
        );
        assert!(s.company("fernway").unwrap().is_some());
    }
    let e = t
        .client
        .call::<methods::BoardsRemove>(BoardKeyParams {
            portal: Portal::Greenhouse,
            board: "fernway".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(e.code(), Some(ErrorCode::NotFound));
    t.shutdown().await;
}
