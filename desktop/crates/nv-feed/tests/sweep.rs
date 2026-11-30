//! `sweep`, `closed_postings` and the rate limiter on a fake clock.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use nv_core::{BoardRef, Portal, Posting, PostingKey, Timestamp};
use nv_feed::*;

fn now() -> Timestamp {
    Timestamp::parse("2026-11-20T12:00:00Z").unwrap()
}

fn board(portal: Portal, slug: &str) -> BoardRef {
    BoardRef {
        portal,
        board: slug.into(),
        company: slug.into(),
        domain: None,
    }
}

fn posting(portal: Portal, slug: &str, id: &str) -> Posting {
    Posting {
        key: PostingKey::new(portal, slug, id),
        role: format!("Role {id}"),
        ..Posting::default()
    }
}

/// A feed where one board fails and one board's entries are all unreadable.
struct Mixed {
    inner: FakeFeed,
}

impl Feed for Mixed {
    fn list_board<'a>(
        &'a self,
        board: &'a BoardRef,
    ) -> BoxFuture<'a, nv_feed::Result<Vec<Posting>>> {
        self.inner.list_board(board)
    }
    fn fetch_posting<'a>(&'a self, key: &'a PostingKey) -> BoxFuture<'a, nv_feed::Result<Posting>> {
        self.inner.fetch_posting(key)
    }
    fn list_board_counted<'a>(
        &'a self,
        board: &'a BoardRef,
    ) -> BoxFuture<'a, nv_feed::Result<BoardListing>> {
        Box::pin(async move {
            match board.board.as_str() {
                "down" => Err(FeedError::Status {
                    status: 503,
                    url: "http://down.example".into(),
                }),
                "garbled" => Ok(BoardListing {
                    postings: vec![],
                    skipped: 12,
                }),
                "partial" => Ok(BoardListing {
                    postings: vec![posting(Portal::Lever, "partial", "p1")],
                    skipped: 2,
                }),
                _ => Ok(BoardListing {
                    postings: self.inner.list_board(board).await?,
                    skipped: 0,
                }),
            }
        })
    }
}

#[tokio::test]
async fn sweep_walks_boards_and_dedupes() {
    let feed = Mixed {
        inner: FakeFeed::new(vec![
            posting(Portal::Greenhouse, "brindlework", "1"),
            posting(Portal::Greenhouse, "brindlework", "2"),
            posting(Portal::Ashby, "orrowind", "a"),
        ]),
    };
    let boards = [
        board(Portal::Greenhouse, "brindlework"),
        board(Portal::Lever, "down"),
        board(Portal::Ashby, "orrowind"),
        board(Portal::Greenhouse, "BrindleWork"), // same board again
        board(Portal::Lever, "garbled"),
        board(Portal::Lever, "partial"),
        board(Portal::Lever, "empty"),
    ];
    let r = sweep(&feed, &boards, now()).await;
    assert_eq!(r.started, now());
    let keys: Vec<String> = r.postings.iter().map(|p| p.key.to_string()).collect();
    assert_eq!(
        keys,
        [
            "greenhouse:brindlework:1",
            "greenhouse:brindlework:2",
            "ashby:orrowind:a",
            "lever:partial:p1"
        ]
    );
    let failed: Vec<&str> = r
        .failed_boards
        .iter()
        .map(|f| f.board.board.as_str())
        .collect();
    assert_eq!(failed, ["down", "garbled"]);
    assert!(matches!(r.failed_boards[1].error, FeedError::Parse(_)));
    assert_eq!(r.skipped, 14);
    let swept: Vec<&str> = r.swept.iter().map(|b| b.board.as_str()).collect();
    assert_eq!(swept, ["brindlework", "orrowind", "partial", "empty"]);
}

#[tokio::test]
async fn closed_means_gone_from_a_board_that_answered() {
    let previous = [
        PostingKey::new(Portal::Greenhouse, "brindlework", "1"),
        PostingKey::new(Portal::Greenhouse, "brindlework", "old"),
        PostingKey::new(Portal::Lever, "down", "still-unknown"),
        PostingKey::new(Portal::Lever, "empty", "filled"),
        PostingKey::new(Portal::Ashby, "not-in-list", "x"),
    ];
    let feed = Mixed {
        inner: FakeFeed::new(vec![posting(Portal::Greenhouse, "brindlework", "1")]),
    };
    let boards = [
        board(Portal::Greenhouse, "brindlework"),
        board(Portal::Lever, "down"),
        board(Portal::Lever, "empty"),
    ];
    let r = sweep(&feed, &boards, now()).await;
    let closed: Vec<String> = closed_postings(&previous, &r)
        .iter()
        .map(|k| k.to_string())
        .collect();
    assert_eq!(closed, ["greenhouse:brindlework:old", "lever:empty:filled"]);
    // Nothing closes on an empty previous sweep or when every board failed.
    assert!(closed_postings(&[], &r).is_empty());
    let down = sweep(&feed, &[board(Portal::Lever, "down")], now()).await;
    assert!(closed_postings(&previous, &down).is_empty());
}

#[test]
fn limiter_spaces_one_host_on_a_fake_clock() {
    let mut rl = RateLimiter::new(Duration::from_secs(1));
    let t0 = Instant::now();
    assert_eq!(rl.reserve("a.example", t0), Duration::ZERO);
    assert_eq!(rl.reserve("a.example", t0), Duration::from_secs(1));
    assert_eq!(
        rl.reserve("a.example", t0),
        Duration::from_secs(2),
        "queued callers stack"
    );
    assert_eq!(
        rl.reserve("b.example", t0),
        Duration::ZERO,
        "hosts are independent"
    );
    let later = t0 + Duration::from_secs(10);
    assert_eq!(
        rl.reserve("a.example", later),
        Duration::ZERO,
        "idle time is not banked"
    );
    assert_eq!(
        rl.reserve("a.example", later + Duration::from_millis(400)),
        Duration::from_millis(600)
    );
}

#[test]
fn limiter_defers_for_retry_after() {
    let mut rl = RateLimiter::new(Duration::from_secs(1));
    let t0 = Instant::now();
    rl.defer("a.example", t0 + Duration::from_secs(5));
    assert_eq!(rl.reserve("a.example", t0), Duration::from_secs(5));
    // A shorter defer never pulls the next slot earlier.
    rl.defer("a.example", t0 + Duration::from_secs(1));
    assert_eq!(rl.reserve("a.example", t0), Duration::from_secs(6));
}
