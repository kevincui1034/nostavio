//! `HttpFeed` against a loopback server: request hygiene, rate limit, retries, size cap, timeout.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nv_core::{BoardRef, Portal, PostingKey, Timestamp};
use nv_feed::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const GH_JOBS: &str = include_str!("../../../fixtures/feed/greenhouse-jobs.json");
const GH_JOB_Q: &str = include_str!("../../../fixtures/feed/greenhouse-job-questions.json");
const LV_POSTINGS: &str = include_str!("../../../fixtures/feed/lever-postings.json");
const LV_POSTING: &str = include_str!("../../../fixtures/feed/lever-posting.json");
const AB_BOARD: &str = include_str!("../../../fixtures/feed/ashby-board.json");

#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    delay: Duration,
    /// Send no Content-Length (body ends when the connection closes).
    no_length: bool,
}

fn ok(body: &str) -> Reply {
    Reply {
        status: 200,
        headers: vec![("Content-Type", "application/json".into())],
        body: body.as_bytes().to_vec(),
        delay: Duration::ZERO,
        no_length: false,
    }
}

fn status(code: u16) -> Reply {
    Reply {
        status: code,
        body: b"{}".to_vec(),
        ..ok("")
    }
}

#[derive(Debug, Clone)]
struct Seen {
    at: Instant,
    head: String,
}

impl Seen {
    fn line(&self) -> &str {
        self.head.lines().next().unwrap_or("")
    }
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    }
}

struct Server {
    base: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

/// Serves `replies` in order, one per connection; the last one repeats.
async fn serve(replies: Vec<Reply>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        let mut n = 0usize;
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let reply = replies[n.min(replies.len() - 1)].clone();
            n += 1;
            let log = log.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(k) => buf.extend_from_slice(&chunk[..k]),
                    }
                }
                log.lock().unwrap().push(Seen {
                    at: Instant::now(),
                    head: String::from_utf8_lossy(&buf).into_owned(),
                });
                tokio::time::sleep(reply.delay).await;
                let mut head = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", reply.status);
                if !reply.no_length {
                    head.push_str(&format!("Content-Length: {}\r\n", reply.body.len()));
                }
                for (k, v) in &reply.headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&reply.body).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    Server { base, seen }
}

fn config(server: &Server) -> FeedConfig {
    FeedConfig {
        per_host_interval: Duration::ZERO,
        backoff: Duration::from_millis(50),
        timeout: Duration::from_secs(5),
        ..FeedConfig::local(&server.base)
    }
}

fn board(portal: Portal, slug: &str) -> BoardRef {
    BoardRef {
        portal,
        board: slug.into(),
        company: String::new(),
        domain: None,
    }
}

#[tokio::test]
async fn requests_carry_nothing_but_the_slug() {
    let server = serve(vec![ok(GH_JOB_Q)]).await;
    let feed = HttpFeed::with_config(config(&server)).unwrap();
    let key = PostingKey::new(Portal::Greenhouse, "brindlework", "4100000001");
    let p = feed.fetch_posting(&key).await.unwrap();
    assert!(p.questions_known && !p.questions.is_empty());
    assert_eq!(p.key, key);

    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    let r = &seen[0];
    assert_eq!(
        r.line(),
        "GET /v1/boards/brindlework/jobs/4100000001?questions=true&pay_transparency=true HTTP/1.1"
    );
    assert_eq!(r.header("user-agent").as_deref(), Some(USER_AGENT));
    assert_eq!(r.header("accept").as_deref(), Some("application/json"));
    assert_eq!(r.header("cookie"), None);
    assert_eq!(r.header("authorization"), None);
    assert_eq!(r.header("referer"), None);
}

#[tokio::test]
async fn lists_each_portal_at_its_path() {
    let server = serve(vec![
        ok(GH_JOBS),
        ok(LV_POSTINGS),
        ok(AB_BOARD),
        ok(LV_POSTING),
        ok(AB_BOARD),
    ])
    .await;
    let feed = HttpFeed::with_config(config(&server)).unwrap();
    let gh = feed
        .list_board(&board(Portal::Greenhouse, "brindlework"))
        .await
        .unwrap();
    assert_eq!(gh.len(), 4);
    let counted = feed
        .list_board_counted(&board(Portal::Lever, "quillmarsh"))
        .await
        .unwrap();
    assert_eq!((counted.postings.len(), counted.skipped), (4, 2));
    let ab = feed
        .list_board(&board(Portal::Ashby, "orrowind"))
        .await
        .unwrap();
    assert_eq!(ab.len(), 4);
    let one = feed
        .fetch_posting(&PostingKey::new(
            Portal::Lever,
            "quillmarsh",
            "0f3c9a1e-1111-4a5b-9c2d-000000000001",
        ))
        .await
        .unwrap();
    assert_eq!(one.role, "Backend Engineer, Payments");
    let hidden = feed
        .fetch_posting(&PostingKey::new(
            Portal::Ashby,
            "orrowind",
            "6d1e2f30-eeee-4bcd-8e9f-000000000005",
        ))
        .await
        .unwrap();
    assert_eq!(hidden.role, "Confidential Search: Head of Finance");

    let lines: Vec<String> = server.seen().iter().map(|s| s.line().to_string()).collect();
    assert_eq!(
        lines,
        [
            "GET /v1/boards/brindlework/jobs?content=true&pay_transparency=true HTTP/1.1",
            "GET /v0/postings/quillmarsh?mode=json HTTP/1.1",
            "GET /posting-api/job-board/orrowind?includeCompensation=true HTTP/1.1",
            "GET /v0/postings/quillmarsh/0f3c9a1e-1111-4a5b-9c2d-000000000001?mode=json HTTP/1.1",
            "GET /posting-api/job-board/orrowind?includeCompensation=true HTTP/1.1",
        ]
    );
}

#[tokio::test]
async fn per_host_spacing_is_kept() {
    let server = serve(vec![ok("[]")]).await;
    let feed = HttpFeed::with_config(FeedConfig {
        per_host_interval: Duration::from_millis(300),
        ..config(&server)
    })
    .unwrap();
    let b = board(Portal::Lever, "quillmarsh");
    // Concurrent callers queue behind each other too.
    let (a, c, d) = tokio::join!(
        feed.list_board(&b),
        feed.list_board(&b),
        feed.list_board(&b)
    );
    assert!(a.is_ok() && c.is_ok() && d.is_ok());
    let mut at: Vec<Instant> = server.seen().iter().map(|s| s.at).collect();
    at.sort();
    assert_eq!(at.len(), 3);
    for w in at.windows(2) {
        let gap = w[1] - w[0];
        assert!(gap >= Duration::from_millis(280), "gap {gap:?}");
    }
}

#[tokio::test]
async fn retries_after_429_honouring_retry_after() {
    let mut limited = status(429);
    limited.headers.push(("Retry-After", "1".into()));
    let server = serve(vec![limited, ok("[]")]).await;
    let feed = HttpFeed::with_config(config(&server)).unwrap();
    let start = Instant::now();
    let list = feed
        .list_board(&board(Portal::Lever, "quillmarsh"))
        .await
        .unwrap();
    assert!(list.is_empty());
    let seen = server.seen();
    assert_eq!(seen.len(), 2);
    let gap = seen[1].at - seen[0].at;
    assert!(gap >= Duration::from_millis(950), "waited only {gap:?}");
    assert!(start.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn retries_a_5xx_then_succeeds() {
    let server = serve(vec![status(502), status(500), ok(LV_POSTINGS)]).await;
    let feed = HttpFeed::with_config(config(&server)).unwrap();
    let list = feed
        .list_board(&board(Portal::Lever, "quillmarsh"))
        .await
        .unwrap();
    assert_eq!(list.len(), 4);
    let seen = server.seen();
    assert_eq!(seen.len(), 3);
    assert!(
        seen[1].at - seen[0].at >= Duration::from_millis(45),
        "backoff 50ms"
    );
    assert!(
        seen[2].at - seen[1].at >= Duration::from_millis(95),
        "backoff doubles"
    );
}

#[tokio::test]
async fn gives_up_after_three_retries() {
    let server = serve(vec![status(503)]).await;
    let feed = HttpFeed::with_config(FeedConfig {
        backoff: Duration::from_millis(10),
        ..config(&server)
    })
    .unwrap();
    let err = feed
        .list_board(&board(Portal::Ashby, "orrowind"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, FeedError::Status { status: 503, .. }),
        "{err}"
    );
    assert_eq!(server.seen().len(), 4, "one try plus three retries");
}

#[tokio::test]
async fn a_long_retry_after_fails_at_once() {
    let mut limited = status(429);
    limited.headers.push(("Retry-After", "3600".into()));
    let server = serve(vec![limited]).await;
    let feed = HttpFeed::with_config(config(&server)).unwrap();
    let start = Instant::now();
    let err = feed
        .list_board(&board(Portal::Lever, "quillmarsh"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, FeedError::Status { status: 429, .. }),
        "{err}"
    );
    assert_eq!(server.seen().len(), 1);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn client_errors_are_not_retried() {
    let server = serve(vec![status(404)]).await;
    let feed = HttpFeed::with_config(config(&server)).unwrap();
    let err = feed
        .list_board(&board(Portal::Lever, "nobody"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, FeedError::Status { status: 404, .. }),
        "{err}"
    );
    let key = PostingKey::new(Portal::Greenhouse, "brindlework", "1");
    let err = feed.fetch_posting(&key).await.unwrap_err();
    assert!(matches!(&err, FeedError::NotFound(k) if *k == key), "{err}");
    assert_eq!(server.seen().len(), 2);
}

#[tokio::test]
async fn oversized_bodies_are_refused() {
    let big = "x".repeat(4096);
    let mut streamed = ok(&big);
    streamed.no_length = true;
    let server = serve(vec![ok(&big), streamed]).await;
    let feed = HttpFeed::with_config(FeedConfig {
        max_body_bytes: 1024,
        ..config(&server)
    })
    .unwrap();
    let b = board(Portal::Lever, "quillmarsh");
    let err = feed.list_board(&b).await.unwrap_err();
    assert!(
        matches!(err, FeedError::TooLarge { limit: 1024, .. }),
        "declared length: {err}"
    );
    let err = feed.list_board(&b).await.unwrap_err();
    assert!(
        matches!(err, FeedError::TooLarge { limit: 1024, .. }),
        "streamed: {err}"
    );
}

#[tokio::test]
async fn slow_servers_time_out() {
    let mut slow = ok("[]");
    slow.delay = Duration::from_secs(3);
    let server = serve(vec![slow]).await;
    let feed = HttpFeed::with_config(FeedConfig {
        timeout: Duration::from_millis(300),
        ..config(&server)
    })
    .unwrap();
    let start = Instant::now();
    let err = feed
        .list_board(&board(Portal::Lever, "quillmarsh"))
        .await
        .unwrap_err();
    assert!(matches!(err, FeedError::Timeout { .. }), "{err}");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(server.seen().len(), 1, "timeouts are not retried");
}

#[tokio::test]
async fn bad_slugs_and_portals_never_reach_the_network() {
    let server = serve(vec![ok("[]")]).await;
    let feed = HttpFeed::with_config(config(&server)).unwrap();
    for slug in ["../etc", "a/b", "a?b=c", "", "spaced out"] {
        let err = feed
            .list_board(&board(Portal::Lever, slug))
            .await
            .unwrap_err();
        assert!(matches!(err, FeedError::Unsupported(_)), "{slug}: {err}");
    }
    let err = feed
        .list_board(&board(Portal::Workday, "acme"))
        .await
        .unwrap_err();
    assert!(matches!(err, FeedError::Unsupported(_)));
    let err = feed
        .fetch_posting(&PostingKey::new(
            Portal::Greenhouse,
            "brindlework",
            "1/../2",
        ))
        .await
        .unwrap_err();
    assert!(matches!(err, FeedError::Unsupported(_)));
    assert!(server.seen().is_empty());
}

#[tokio::test]
async fn production_config_is_https_only() {
    let feed = HttpFeed::new().unwrap();
    let c = feed.config();
    assert!(!c.allow_http);
    assert!(c.greenhouse_base.starts_with("https://"));
    assert_eq!(c.per_host_interval, PER_HOST_INTERVAL);
    assert_eq!(c.timeout, Duration::from_secs(15));
    assert_eq!(c.max_retries, 3);
    // An http base is refused by the client itself.
    let server = serve(vec![ok("[]")]).await;
    let strict = HttpFeed::with_config(FeedConfig {
        allow_http: false,
        ..config(&server)
    })
    .unwrap();
    assert!(
        strict
            .list_board(&board(Portal::Lever, "quillmarsh"))
            .await
            .is_err()
    );
    assert!(server.seen().is_empty());
}

#[tokio::test]
async fn sweep_over_http_records_failures_and_goes_on() {
    let server = serve(vec![status(500), ok(LV_POSTINGS)]).await;
    let feed = HttpFeed::with_config(FeedConfig {
        max_retries: 0,
        ..config(&server)
    })
    .unwrap();
    let boards = [
        board(Portal::Greenhouse, "brindlework"),
        board(Portal::Lever, "quillmarsh"),
    ];
    let now = Timestamp::parse("2026-11-20T12:00:00Z").unwrap();
    let report = sweep(&feed, &boards, now).await;
    assert_eq!(report.failed_boards.len(), 1);
    assert!(matches!(
        report.failed_boards[0].error,
        FeedError::Status { status: 500, .. }
    ));
    assert_eq!(report.swept, [boards[1].clone()]);
    assert_eq!((report.postings.len(), report.skipped), (4, 2));
}

#[test]
fn retry_after_reads_seconds_and_dates() {
    use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};
    let now = Timestamp::parse("2026-11-20T12:00:00Z").unwrap();
    let mut h = HeaderMap::new();
    assert_eq!(retry_after(&h, now), None);
    h.insert(RETRY_AFTER, HeaderValue::from_static("7"));
    assert_eq!(retry_after(&h, now), Some(Duration::from_secs(7)));
    h.insert(
        RETRY_AFTER,
        HeaderValue::from_static("Fri, 20 Nov 2026 12:00:30 GMT"),
    );
    assert_eq!(retry_after(&h, now), Some(Duration::from_secs(30)));
    h.insert(
        RETRY_AFTER,
        HeaderValue::from_static("Fri, 20 Nov 2026 11:00:00 GMT"),
    );
    assert_eq!(
        retry_after(&h, now),
        Some(Duration::ZERO),
        "past dates mean now"
    );
    h.insert(RETRY_AFTER, HeaderValue::from_static("soon"));
    assert_eq!(retry_after(&h, now), None);
}
