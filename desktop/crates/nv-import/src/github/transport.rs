//! How the GitHub reader asks: over HTTP to an API base (the public API, or a loopback stand-in
//! in tests), with a small on-disk cache of conditional answers; or through the PC's signed-in
//! `gh` (`gh api`, read-only GETs). One request at a time; every request is counted against the
//! run's cap by the caller.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::ImportError;

/// What every request says it is: the app, no person.
pub const USER_AGENT: &str = "Nostavio/0.1 (desktop app; project import)";
const API_VERSION: &str = "2022-11-28";
const ACCEPT_JSON: &str = "application/vnd.github+json";
const ACCEPT_RAW: &str = "application/vnd.github.raw+json";
/// The largest answer read (bytes); a larger one is refused.
pub const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
/// The largest answer kept in the cache.
const MAX_CACHED_BYTES: usize = 2 * 1024 * 1024;

/// One answer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
    /// The `Link` header has `rel="next"`.
    pub has_next: bool,
    /// `x-ratelimit-remaining`, `x-ratelimit-reset` (seconds since 1970), `retry-after`.
    pub remaining: Option<u32>,
    pub reset: Option<i64>,
    pub retry_after: Option<u64>,
    /// Served from the cache without asking (the limit was reached).
    pub stale: bool,
}

impl Reply {
    /// Whether this answer says the rate limit was hit.
    pub fn is_rate_limited(&self) -> bool {
        matches!(self.status, 403 | 429)
            && (self.remaining == Some(0) || self.retry_after.is_some())
    }

    /// Seconds until the limit resets, when the answer says.
    pub fn wait_secs(&self) -> Option<u64> {
        self.retry_after.or_else(|| {
            let now = now_secs();
            self.reset
                .map(|r| u64::try_from((r - now).max(0)).unwrap_or(0))
        })
    }
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Something that answers GETs on API paths (`/users/x/repos?page=1`).
pub trait Transport {
    /// `raw`: ask for a file's raw contents instead of JSON.
    fn get(&mut self, path: &str, raw: bool) -> Result<Reply, ImportError>;
    /// Requests sent so far (answers served from the cache without asking do not count).
    fn sent(&self) -> u32;
}

fn header_has_next(link: &str) -> bool {
    link.split(',').any(|part| part.contains("rel=\"next\""))
}

// ---------------------------------------------------------------------------------------------
// The on-disk cache

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Cached {
    etag: Option<String>,
    last_modified: Option<String>,
    body: String,
    has_next: bool,
}

/// FNV-1a over the request, as the cache file's name.
fn cache_key(url: &str, raw: bool) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes().chain([u8::from(raw)]) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("gh-{h:016x}.json")
}

fn cache_read(dir: &Path, key: &str) -> Option<Cached> {
    let text = std::fs::read_to_string(dir.join(key)).ok()?;
    serde_json::from_str(&text).ok()
}

fn cache_write(dir: &Path, key: &str, c: &Cached) {
    if c.body.len() > MAX_CACHED_BYTES || std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let Ok(text) = serde_json::to_string(c) else {
        return;
    };
    let tmp = dir.join(format!("{key}.tmp"));
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, dir.join(key)).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

// ---------------------------------------------------------------------------------------------
// HTTP

/// A polite HTTP client for one API base, with conditional requests from `cache`.
pub struct Http {
    rt: tokio::runtime::Runtime,
    client: reqwest::Client,
    base: String,
    cache: Option<PathBuf>,
    sent: u32,
    /// Set once an answer said no requests remain: until then, only the cache answers.
    exhausted_until: Option<i64>,
}

fn is_loopback(base: &str) -> bool {
    let rest = base
        .strip_prefix("http://")
        .or_else(|| base.strip_prefix("https://"))
        .unwrap_or(base);
    let host = rest.split(['/', ':']).next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost") || rest.starts_with("[::1]")
}

impl Http {
    /// Must be made and used on a thread that is not running async tasks (the reader starts its
    /// own thread).
    pub fn new(base: &str, cache: Option<PathBuf>) -> Result<Http, ImportError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| ImportError::Network(format!("cannot start the reader: {e}")))?;
        let mut b = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(3));
        if is_loopback(base) {
            b = b.no_proxy();
        }
        let client = b
            .build()
            .map_err(|e| ImportError::Network(format!("cannot start the reader: {e}")))?;
        Ok(Http {
            rt,
            client,
            base: base.trim_end_matches('/').to_string(),
            cache,
            sent: 0,
            exhausted_until: None,
        })
    }

    async fn fetch(
        client: &reqwest::Client,
        url: &str,
        raw: bool,
        cached: Option<&Cached>,
    ) -> Result<(Reply, Validators), ImportError> {
        let mut req = client
            .get(url)
            .header("Accept", if raw { ACCEPT_RAW } else { ACCEPT_JSON })
            .header("X-GitHub-Api-Version", API_VERSION);
        if let Some(c) = cached {
            if let Some(e) = &c.etag {
                req = req.header("If-None-Match", e.as_str());
            }
            if let Some(m) = &c.last_modified {
                req = req.header("If-Modified-Since", m.as_str());
            }
        }
        let mut resp = req
            .send()
            .await
            .map_err(|e| ImportError::Network(network_words(&e)))?;
        let h = resp.headers();
        let text = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
        let mut reply = Reply {
            status: resp.status().as_u16(),
            has_next: text("link").is_some_and(|l| header_has_next(&l)),
            remaining: text("x-ratelimit-remaining").and_then(|v| v.trim().parse().ok()),
            reset: text("x-ratelimit-reset").and_then(|v| v.trim().parse().ok()),
            retry_after: text("retry-after").and_then(|v| v.trim().parse().ok()),
            ..Reply::default()
        };
        let etag = text("etag");
        let last_modified = text("last-modified");
        let mut body = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| ImportError::Network(network_words(&e)))?
        {
            if body.len() + chunk.len() > MAX_BODY_BYTES {
                return Err(ImportError::TooLarge("a GitHub answer"));
            }
            body.extend_from_slice(&chunk);
        }
        reply.body = body;
        Ok((
            reply,
            Validators {
                etag,
                last_modified,
            },
        ))
    }
}

/// An answer's `ETag` and `Last-Modified`, kept with its body in the cache.
#[derive(Default)]
struct Validators {
    etag: Option<String>,
    last_modified: Option<String>,
}

/// A network error in words, without the URL's query.
fn network_words(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "the request timed out".to_string()
    } else if e.is_connect() {
        "could not connect".to_string()
    } else {
        "the request failed".to_string()
    }
}

impl Transport for Http {
    fn get(&mut self, path: &str, raw: bool) -> Result<Reply, ImportError> {
        let url = format!("{}{}", self.base, path);
        let key = cache_key(&url, raw);
        let cached = self.cache.as_deref().and_then(|d| cache_read(d, &key));
        if let Some(until) = self.exhausted_until {
            if now_secs() < until {
                if let Some(c) = cached {
                    return Ok(Reply {
                        status: 200,
                        body: c.body.into_bytes(),
                        has_next: c.has_next,
                        stale: true,
                        ..Reply::default()
                    });
                }
                return Ok(Reply {
                    status: 403,
                    remaining: Some(0),
                    reset: Some(until),
                    ..Reply::default()
                });
            }
            self.exhausted_until = None;
        }
        self.sent = self.sent.saturating_add(1);
        let fut = Http::fetch(&self.client, &url, raw, cached.as_ref());
        let (mut reply, validators) = self.rt.block_on(fut)?;
        if reply.remaining == Some(0) {
            self.exhausted_until = Some(reply.reset.unwrap_or_else(|| now_secs() + 60));
        }
        if reply.is_rate_limited()
            && let Some(wait) = reply.wait_secs()
        {
            self.exhausted_until = Some(now_secs() + i64::try_from(wait).unwrap_or(3600));
        }
        match (reply.status, cached) {
            (304, Some(c)) => {
                reply.status = 200;
                reply.body = c.body.into_bytes();
                reply.has_next = c.has_next;
            }
            (200, _) => {
                if let Some(dir) = self.cache.as_deref()
                    && (validators.etag.is_some() || validators.last_modified.is_some())
                {
                    cache_write(
                        dir,
                        &key,
                        &Cached {
                            etag: validators.etag,
                            last_modified: validators.last_modified,
                            body: String::from_utf8_lossy(&reply.body).into_owned(),
                            has_next: reply.has_next,
                        },
                    );
                }
            }
            _ => {}
        }
        Ok(reply)
    }

    fn sent(&self) -> u32 {
        self.sent
    }
}

// ---------------------------------------------------------------------------------------------
// The PC's signed-in `gh`

/// `gh api` with the user's own sign-in; Nostavio never sees a token. Nothing is cached (the
/// answers may be private).
pub struct Gh {
    program: PathBuf,
    sent: u32,
}

impl Gh {
    pub fn new(program: &Path) -> Gh {
        Gh {
            program: program.to_path_buf(),
            sent: 0,
        }
    }
}

/// `gh api --include` output: status line, headers, a blank line, the body.
pub fn parse_included(out: &[u8]) -> Option<Reply> {
    let text_end = out
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| (i, i + 4))
        .or_else(|| {
            out.windows(2)
                .position(|w| w == b"\n\n")
                .map(|i| (i, i + 2))
        })?;
    let head = String::from_utf8_lossy(&out[..text_end.0]);
    let mut lines = head.lines();
    let status_line = lines.next()?.trim();
    if !status_line.starts_with("HTTP/") {
        return None;
    }
    let status: u16 = status_line.split_whitespace().nth(1)?.parse().ok()?;
    let mut reply = Reply {
        status,
        body: out[text_end.1..].to_vec(),
        ..Reply::default()
    };
    for l in lines {
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "link" => reply.has_next = header_has_next(v),
            "x-ratelimit-remaining" => reply.remaining = v.parse().ok(),
            "x-ratelimit-reset" => reply.reset = v.parse().ok(),
            "retry-after" => reply.retry_after = v.parse().ok(),
            _ => {}
        }
    }
    Some(reply)
}

impl Transport for Gh {
    fn get(&mut self, path: &str, raw: bool) -> Result<Reply, ImportError> {
        let mut cmd = std::process::Command::new(&self.program);
        cmd.args([
            "api",
            "--include",
            "--method",
            "GET",
            "-H",
            if raw {
                "Accept: application/vnd.github.raw+json"
            } else {
                "Accept: application/vnd.github+json"
            },
            "-H",
            "X-GitHub-Api-Version: 2022-11-28",
            path.trim_start_matches('/'),
        ])
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .env("GH_PAGER", "")
        .env("PAGER", "")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        // A missing program cannot start: say so plainly.
        if self.sent == 0 && which(&self.program).is_none() {
            return Err(ImportError::Unsupported(
                "the GitHub CLI (gh) is not on this PC".to_string(),
            ));
        }
        self.sent = self.sent.saturating_add(1);
        let Some((_, out)) = crate::projects::git::run_command(cmd, Duration::from_secs(30)) else {
            return Err(ImportError::Unsupported(
                "the GitHub CLI (gh) could not be run".to_string(),
            ));
        };
        parse_included(&out).ok_or_else(|| {
            ImportError::Unsupported(
                "the GitHub CLI (gh) is not signed in on this PC (run `gh auth login` there)"
                    .to_string(),
            )
        })
    }

    fn sent(&self) -> u32 {
        self.sent
    }
}

/// The program as it would be run: a path that exists, or a name found on `PATH`.
fn which(program: &Path) -> Option<PathBuf> {
    if program.components().count() > 1 {
        return program.is_file().then(|| program.to_path_buf());
    }
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_string())
            .split(';')
            .map(|e| e.to_ascii_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&path) {
        let base = dir.join(program);
        if base.is_file() {
            return Some(base);
        }
        for e in &exts {
            let mut s = base.clone().into_os_string();
            s.push(e);
            let p = PathBuf::from(s);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gh_include_output() {
        let out = b"HTTP/2.0 200 OK\r\nLink: <https://api.github.com/user/repos?page=2>; rel=\"next\"\r\nX-Ratelimit-Remaining: 4999\r\n\r\n[{\"name\":\"x\"}]";
        let r = parse_included(out).unwrap_or_default();
        assert_eq!(r.status, 200);
        assert!(r.has_next);
        assert_eq!(r.remaining, Some(4999));
        assert_eq!(r.body, b"[{\"name\":\"x\"}]");
        assert!(parse_included(b"error: not logged in\n").is_none());
        let nf =
            parse_included(b"HTTP/2.0 404 Not Found\nContent-Type: x\n\n{}").unwrap_or_default();
        assert_eq!(nf.status, 404);
    }

    #[test]
    fn loopback_bases() {
        assert!(is_loopback("http://127.0.0.1:5000"));
        assert!(is_loopback("http://localhost:1/x"));
        assert!(!is_loopback("https://api.github.com"));
    }

    #[test]
    fn a_missing_program_is_not_found() {
        assert!(which(Path::new("nv-no-such-program-gh-xyz")).is_none());
    }
}
