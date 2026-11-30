//! nv-feed: public Greenhouse, Lever and Ashby board clients, and pasted-link fetches
//! (build spec section 7).
//!
//! - Greenhouse `GET https://boards-api.greenhouse.io/v1/boards/{board}/jobs?content=true` and
//!   `/jobs/{id}?questions=true` (questions, location_questions, compliance, demographic_questions).
//! - Lever `GET https://api.lever.co/v0/postings/{site}?mode=json` (no questions).
//! - Ashby `GET https://api.ashbyhq.com/posting-api/job-board/{board}?includeCompensation=true`.
//!
//! Read-only GETs, a plain `User-Agent`, 1 request per second per host, no user data sent.
//! Tests run on recorded fixtures (`desktop/fixtures/feed/`), with one opt-in live test.
//!
//! Owner: nv-feed.

mod ashby;
mod common;
mod greenhouse;
mod http;
pub mod icon;
mod lever;
mod sweep;
mod text;

use futures::future::BoxFuture;
use nv_core::{BoardRef, Posting, PostingKey};

pub use ashby::{ashby_listing, ashby_url, parse_ashby_board, parse_ashby_job};
pub use common::{BoardListing, is_slug};
pub use greenhouse::{
    greenhouse_listing, greenhouse_url, parse_greenhouse_job, parse_greenhouse_jobs,
};
pub use http::{
    FeedConfig, HttpFeed, MAX_BODY_BYTES, MAX_RETRIES, REQUEST_TIMEOUT, RateLimiter, retry_after,
};
pub use lever::{lever_listing, lever_url, parse_lever_posting, parse_lever_postings};
pub use sweep::{BoardFailure, SweepReport, closed_postings, sweep};
pub use text::{
    PayInterval, comp_from_range, comp_from_text, decode_entities, greenhouse_html_to_text,
    html_to_text, work_mode_of,
};

/// Sent on every request. No user data.
pub const USER_AGENT: &str = concat!("Nostavio/", env!("CARGO_PKG_VERSION"));

/// Minimum spacing between requests to one host.
pub const PER_HOST_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Debug, thiserror::Error)]
pub enum FeedError {
    #[error("request failed: {0}")]
    Http(String),
    #[error("{url} answered {status}")]
    Status { status: u16, url: String },
    #[error("cannot read the board response: {0}")]
    Parse(String),
    /// The link does not identify one posting on a supported board.
    #[error("not a supported posting link: {0}")]
    Unsupported(String),
    #[error("posting {0} not found")]
    NotFound(PostingKey),
    /// No answer within the request timeout.
    #[error("{url} timed out")]
    Timeout { url: String },
    /// The body is larger than the configured cap.
    #[error("{url} sent more than {limit} bytes")]
    TooLarge { url: String, limit: usize },
}

pub type Result<T> = std::result::Result<T, FeedError>;

/// A source of postings. Object-safe; the host holds an `Arc<dyn Feed>`.
pub trait Feed: Send + Sync {
    /// Every open posting on a board (descriptions as plain text; questions may be empty).
    fn list_board<'a>(&'a self, board: &'a BoardRef) -> BoxFuture<'a, Result<Vec<Posting>>>;
    /// One posting with its questions when the portal exposes them.
    fn fetch_posting<'a>(&'a self, key: &'a PostingKey) -> BoxFuture<'a, Result<Posting>>;
    /// `list_board` plus how many entries were unreadable and skipped. Feeds that cannot tell
    /// report 0.
    fn list_board_counted<'a>(
        &'a self,
        board: &'a BoardRef,
    ) -> BoxFuture<'a, Result<BoardListing>> {
        Box::pin(async move {
            Ok(BoardListing {
                postings: self.list_board(board).await?,
                skipped: 0,
            })
        })
    }
}

/// A pasted link: resolve to a `PostingKey` (`nv_core::posting_key`), fetch that one posting.
pub async fn fetch_url(feed: &dyn Feed, url: &str) -> Result<Posting> {
    let key = nv_core::posting_key(url).ok_or_else(|| FeedError::Unsupported(url.to_string()))?;
    feed.fetch_posting(&key).await
}

/// The starter list of boards (`desktop/fixtures/boards.json`: an array of `BoardRef`).
pub fn load_boards(json: &str) -> Result<Vec<BoardRef>> {
    serde_json::from_str(json).map_err(|e| FeedError::Parse(e.to_string()))
}

/// In-memory feed: serves the postings it was given. Used by the host before `HttpFeed` exists
/// and in tests.
#[derive(Debug, Clone, Default)]
pub struct FakeFeed {
    pub postings: Vec<Posting>,
}

impl FakeFeed {
    pub fn new(postings: Vec<Posting>) -> FakeFeed {
        FakeFeed { postings }
    }

    /// The demo workspace's eight postings.
    #[cfg(feature = "demo")]
    pub fn demo() -> FakeFeed {
        FakeFeed::new(nv_core::demo::workspace().postings)
    }
}

impl Feed for FakeFeed {
    fn list_board<'a>(&'a self, board: &'a BoardRef) -> BoxFuture<'a, Result<Vec<Posting>>> {
        let found = self
            .postings
            .iter()
            .filter(|p| p.key.portal == board.portal && p.key.board == board.board)
            .cloned()
            .collect();
        Box::pin(async move { Ok(found) })
    }

    fn fetch_posting<'a>(&'a self, key: &'a PostingKey) -> BoxFuture<'a, Result<Posting>> {
        let found = self.postings.iter().find(|p| &p.key == key).cloned();
        Box::pin(async move { found.ok_or_else(|| FeedError::NotFound(key.clone())) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fake_feed_serves_demo_postings() {
        let feed = FakeFeed::demo();
        let ws = nv_core::demo::workspace();
        let board = &ws.settings.boards[0];
        let list = feed.list_board(board).await.unwrap();
        assert_eq!(list.len(), 1);
        let one = feed.fetch_posting(&list[0].key).await.unwrap();
        assert_eq!(one, list[0]);
        let missing = PostingKey::new(nv_core::Portal::Lever, "nobody", "1");
        assert!(matches!(
            feed.fetch_posting(&missing).await,
            Err(FeedError::NotFound(_))
        ));
        assert_eq!(
            load_boards(&serde_json::to_string(&ws.settings.boards).unwrap()).unwrap(),
            ws.settings.boards
        );
        assert!(html_to_text("<p>Hello <b>there</b></p>").contains("Hello"));
    }
}
