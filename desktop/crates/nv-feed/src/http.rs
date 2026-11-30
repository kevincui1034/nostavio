//! `HttpFeed`: read-only GETs to the three public board APIs.
//!
//! Every request carries only a board slug or a posting id, the crate's `USER_AGENT` and
//! `Accept: application/json`. No cookies (reqwest is built without a cookie store), no
//! redirects followed, no user data.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use nv_core::{BoardRef, Portal, Posting, PostingKey, Timestamp};
use reqwest::StatusCode;
use reqwest::header::{ACCEPT, HeaderMap, RETRY_AFTER};
use tokio::sync::Mutex;
use url::Url;

use crate::common::{BoardListing, is_slug};
use crate::{
    FeedError, PER_HOST_INTERVAL, Result, USER_AGENT, ashby_listing, greenhouse_listing,
    lever_listing, parse_ashby_job, parse_greenhouse_job, parse_lever_posting,
};

/// Largest response body read, after decompression. Real boards reach 15 MB (an Ashby board
/// with compensation) and 10 MB (a Greenhouse board with content), so the cap sits above that.
pub const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

/// Whole-request timeout (connect, headers and body).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Retries after the first attempt, on 429 and 5xx only.
pub const MAX_RETRIES: u32 = 3;

/// Endpoints and limits. `Default` is production; tests point the bases at a loopback server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedConfig {
    /// `https://boards-api.greenhouse.io`
    pub greenhouse_base: String,
    /// `https://api.lever.co`
    pub lever_base: String,
    /// `https://api.ashbyhq.com`
    pub ashby_base: String,
    /// Minimum spacing between requests to one host.
    pub per_host_interval: Duration,
    pub timeout: Duration,
    pub max_body_bytes: usize,
    pub max_retries: u32,
    /// First backoff when the server gives no `Retry-After`; doubles per retry.
    pub backoff: Duration,
    /// A `Retry-After` longer than this fails the request instead of stalling a sweep.
    pub max_retry_wait: Duration,
    /// Allow `http://` bases (loopback tests only). Production is HTTPS only.
    pub allow_http: bool,
}

impl Default for FeedConfig {
    fn default() -> Self {
        FeedConfig {
            greenhouse_base: "https://boards-api.greenhouse.io".into(),
            lever_base: "https://api.lever.co".into(),
            ashby_base: "https://api.ashbyhq.com".into(),
            per_host_interval: PER_HOST_INTERVAL,
            timeout: REQUEST_TIMEOUT,
            max_body_bytes: MAX_BODY_BYTES,
            max_retries: MAX_RETRIES,
            backoff: Duration::from_secs(1),
            max_retry_wait: Duration::from_secs(60),
            allow_http: false,
        }
    }
}

impl FeedConfig {
    /// All three bases at one address, e.g. `http://127.0.0.1:4000` (tests).
    pub fn local(base: &str) -> FeedConfig {
        FeedConfig {
            greenhouse_base: base.into(),
            lever_base: base.into(),
            ashby_base: base.into(),
            allow_http: true,
            ..FeedConfig::default()
        }
    }
}

/// Spacing per host. Pure: the caller passes the clock reading, so tests use fake instants.
#[derive(Debug, Clone)]
pub struct RateLimiter {
    interval: Duration,
    next: HashMap<String, Instant>,
}

impl RateLimiter {
    pub fn new(interval: Duration) -> RateLimiter {
        RateLimiter {
            interval,
            next: HashMap::new(),
        }
    }

    /// Take the next slot for `host` at or after `now`; returns how long to wait for it.
    pub fn reserve(&mut self, host: &str, now: Instant) -> Duration {
        let slot = match self.next.get(host) {
            Some(&t) if t > now => t,
            _ => now,
        };
        self.next.insert(host.to_string(), slot + self.interval);
        slot - now
    }

    /// No request to `host` before `until` (a `Retry-After`).
    pub fn defer(&mut self, host: &str, until: Instant) {
        let next = self.next.entry(host.to_string()).or_insert(until);
        if *next < until {
            *next = until;
        }
    }
}

/// Live client over HTTPS.
pub struct HttpFeed {
    client: reqwest::Client,
    config: FeedConfig,
    limiter: Mutex<RateLimiter>,
}

impl HttpFeed {
    /// Production endpoints and limits.
    pub fn new() -> Result<HttpFeed> {
        HttpFeed::with_config(FeedConfig::default())
    }

    pub fn with_config(config: FeedConfig) -> Result<HttpFeed> {
        let mut builder = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(config.timeout)
            .connect_timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(!config.allow_http);
        if config.allow_http {
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|e| FeedError::Http(e.without_url().to_string()))?;
        Ok(HttpFeed {
            client,
            limiter: Mutex::new(RateLimiter::new(config.per_host_interval)),
            config,
        })
    }

    pub fn config(&self) -> &FeedConfig {
        &self.config
    }

    fn endpoint(&self, base: &str, segments: &[&str], query: &[(&str, &str)]) -> Result<Url> {
        let mut url =
            Url::parse(base).map_err(|e| FeedError::Http(format!("bad base URL {base}: {e}")))?;
        url.path_segments_mut()
            .map_err(|()| FeedError::Http(format!("bad base URL {base}")))?
            .pop_if_empty()
            .extend(segments);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        Ok(url)
    }

    fn board_url(&self, board: &BoardRef) -> Result<Url> {
        let slug = board.board.trim();
        if !is_slug(slug) {
            return Err(FeedError::Unsupported(format!(
                "{}:{}",
                board.portal, board.board
            )));
        }
        match board.portal {
            Portal::Greenhouse => self.endpoint(
                &self.config.greenhouse_base,
                &["v1", "boards", slug, "jobs"],
                &[("content", "true"), ("pay_transparency", "true")],
            ),
            Portal::Lever => self.endpoint(
                &self.config.lever_base,
                &["v0", "postings", slug],
                &[("mode", "json")],
            ),
            Portal::Ashby => self.endpoint(
                &self.config.ashby_base,
                &["posting-api", "job-board", slug],
                &[("includeCompensation", "true")],
            ),
            other => Err(FeedError::Unsupported(format!("{other}:{}", board.board))),
        }
    }

    /// One read-only GET under the per-host limit, with retries on 429 and 5xx.
    pub async fn get(&self, url: &Url) -> Result<Vec<u8>> {
        let host = url.host_str().unwrap_or("").to_string();
        let shown = url.as_str().to_string();
        let mut attempt: u32 = 0;
        loop {
            let wait = self.limiter.lock().await.reserve(&host, Instant::now());
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            let sent = self
                .client
                .get(url.clone())
                .header(ACCEPT, "application/json")
                .send()
                .await;
            let resp = match sent {
                Ok(r) => r,
                Err(e) if e.is_timeout() => return Err(FeedError::Timeout { url: shown }),
                Err(e) => return Err(FeedError::Http(e.without_url().to_string())),
            };
            let status = resp.status();
            if status.is_success() {
                return self.read_body(resp, &shown).await;
            }
            let retryable = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
            if retryable && attempt < self.config.max_retries {
                let wait = retry_after(resp.headers(), Timestamp::now())
                    .unwrap_or_else(|| self.config.backoff.saturating_mul(1 << attempt.min(16)));
                if wait <= self.config.max_retry_wait {
                    tracing::debug!(host = %host, status = status.as_u16(), ?wait, "retrying");
                    self.limiter
                        .lock()
                        .await
                        .defer(&host, Instant::now() + wait);
                    attempt += 1;
                    continue;
                }
            }
            return Err(FeedError::Status {
                status: status.as_u16(),
                url: shown,
            });
        }
    }

    async fn read_body(&self, mut resp: reqwest::Response, url: &str) -> Result<Vec<u8>> {
        let limit = self.config.max_body_bytes;
        let too_large = || FeedError::TooLarge {
            url: url.to_string(),
            limit,
        };
        if resp.content_length().is_some_and(|n| n > limit as u64) {
            return Err(too_large());
        }
        let mut body = Vec::new();
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if body.len() + chunk.len() > limit {
                        return Err(too_large());
                    }
                    body.extend_from_slice(&chunk);
                }
                Ok(None) => return Ok(body),
                Err(e) if e.is_timeout() => {
                    return Err(FeedError::Timeout {
                        url: url.to_string(),
                    });
                }
                Err(e) => return Err(FeedError::Http(e.without_url().to_string())),
            }
        }
    }

    async fn get_text(&self, url: &Url) -> Result<String> {
        let body = self.get(url).await?;
        String::from_utf8(body).map_err(|e| FeedError::Parse(e.to_string()))
    }

    /// Every open posting on a board plus how many entries were unreadable.
    pub async fn board_listing(&self, board: &BoardRef) -> Result<BoardListing> {
        let url = self.board_url(board)?;
        let body = self.get_text(&url).await?;
        let now = Timestamp::now();
        match board.portal {
            Portal::Greenhouse => greenhouse_listing(&body, board, now),
            Portal::Lever => lever_listing(&body, board, now),
            Portal::Ashby => ashby_listing(&body, board, now),
            other => Err(FeedError::Unsupported(other.to_string())),
        }
    }

    /// One posting by key; Greenhouse with its questions.
    pub async fn posting(&self, key: &PostingKey) -> Result<Posting> {
        if !is_slug(&key.board) || !is_slug(&key.id) {
            return Err(FeedError::Unsupported(key.to_string()));
        }
        let board = BoardRef {
            portal: key.portal,
            board: key.board.clone(),
            company: String::new(),
            domain: None,
        };
        let not_found = |e: FeedError| match e {
            FeedError::Status { status: 404, .. } => FeedError::NotFound(key.clone()),
            other => other,
        };
        match key.portal {
            Portal::Greenhouse => {
                let url = self.endpoint(
                    &self.config.greenhouse_base,
                    &["v1", "boards", &key.board, "jobs", &key.id],
                    &[("questions", "true"), ("pay_transparency", "true")],
                )?;
                let body = self.get_text(&url).await.map_err(not_found)?;
                parse_greenhouse_job(&body, &board, Timestamp::now())
            }
            Portal::Lever => {
                let url = self.endpoint(
                    &self.config.lever_base,
                    &["v0", "postings", &key.board, &key.id],
                    &[("mode", "json")],
                )?;
                let body = self.get_text(&url).await.map_err(not_found)?;
                parse_lever_posting(&body, &board, Timestamp::now())
            }
            Portal::Ashby => {
                // No single-posting endpoint: read the board, find the id.
                let url = self.board_url(&board)?;
                let body = self.get_text(&url).await.map_err(not_found)?;
                parse_ashby_job(&body, &board, &key.id, Timestamp::now())
            }
            _ => Err(FeedError::Unsupported(key.to_string())),
        }
    }
}

impl crate::Feed for HttpFeed {
    fn list_board<'a>(&'a self, board: &'a BoardRef) -> BoxFuture<'a, Result<Vec<Posting>>> {
        Box::pin(async move { Ok(self.board_listing(board).await?.postings) })
    }

    fn fetch_posting<'a>(&'a self, key: &'a PostingKey) -> BoxFuture<'a, Result<Posting>> {
        Box::pin(self.posting(key))
    }

    fn list_board_counted<'a>(
        &'a self,
        board: &'a BoardRef,
    ) -> BoxFuture<'a, Result<BoardListing>> {
        Box::pin(self.board_listing(board))
    }
}

/// `Retry-After` as seconds or an HTTP date, relative to `now`.
pub fn retry_after(headers: &HeaderMap, now: Timestamp) -> Option<Duration> {
    let v = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(secs) = v.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let at = time::OffsetDateTime::parse(v, &time::format_description::well_known::Rfc2822).ok()?;
    let secs = at.unix_timestamp() - now.unix();
    Some(Duration::from_secs(u64::try_from(secs).unwrap_or(0)))
}
