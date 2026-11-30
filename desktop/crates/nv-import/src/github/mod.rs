//! GitHub by user name (`nostavio-import-simplify.md` §2.3; round 5 §3 B).
//!
//! The public repository list and each one's languages, topics, description, dates, README top
//! and root manifests through GitHub's public API: unauthenticated, cached, rate-limit aware
//! ([`ImportError::RateLimited`] with the wait when the list itself is refused; partial results
//! kept and said in `not_imported` when the limit comes later), a polite client (one request at
//! a time, a generic user agent naming the app and no person, conditional requests from a small
//! on-disk cache, a cap per run and per repository). Same fact card and checklist as the PC's
//! projects. Forks are left out (whose commits are whose cannot be told without signing in).
//! Private repositories only through the `gh` the user already signed in on this PC
//! ([`read_with_gh`]); Nostavio never asks for, sees or stores a GitHub password or token, and
//! answers read through `gh` are never cached. Tests use a loopback stand-in for the API
//! (`GithubClient::new("http://127.0.0.1:<port>", ..)`); no test touches the network.
//!
//! Endpoints (all GET): `/users/{user}/repos?type=owner&sort=pushed&per_page=100&page={n}`
//! (with `gh` and the signed-in user, `/user/repos?affiliation=owner&sort=pushed&per_page=100
//! &page={n}`), `/repos/{owner}/{repo}/git/trees/{branch}?recursive=1`,
//! `/repos/{owner}/{repo}/readme`, `/repos/{owner}/{repo}/contents/{path}?ref={branch}` for
//! the manifests in [`read::WELL_KNOWN_MANIFESTS`] that the tree shows.
//!
//! The functions are blocking; the host runs them off its async threads (each run also keeps
//! its own thread for the HTTP client, so a caller inside a runtime is safe).
//!
//! Owner: round 5, area B.

pub mod read;
pub mod transport;

use std::path::{Path, PathBuf};

use nv_core::{EffectiveRules, ImportBatch, ImportSource};

use crate::{ImportError, Limits};

pub use read::{Caps, MAX_PAGES, WELL_KNOWN_MANIFESTS, login_of};
pub use transport::USER_AGENT;

/// GitHub's public API.
pub const PUBLIC_API: &str = "https://api.github.com";

/// The most requests one run sends (GitHub allows 60 an hour without signing in; answers from
/// the cache that did not change still count there, so the cap stays near it).
pub const MAX_REQUESTS_PER_RUN: u32 = 60;
/// The most requests one repository may take: its tree, its README, up to four manifests.
pub const MAX_REQUESTS_PER_REPO: u32 = 6;

/// A polite, caching client for one API base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubClient {
    /// [`PUBLIC_API`], or a loopback stand-in in tests.
    pub base_url: String,
    /// Where answers are cached (with their `ETag`s); `None`: no cache.
    pub cache_dir: Option<PathBuf>,
    /// [`MAX_REQUESTS_PER_RUN`] unless set.
    pub max_requests: u32,
    /// [`MAX_REQUESTS_PER_REPO`] unless set.
    pub max_requests_per_repo: u32,
}

impl GithubClient {
    pub fn new(base_url: &str, cache_dir: Option<PathBuf>) -> GithubClient {
        GithubClient {
            base_url: base_url.trim_end_matches('/').to_string(),
            cache_dir,
            max_requests: MAX_REQUESTS_PER_RUN,
            max_requests_per_repo: MAX_REQUESTS_PER_REPO,
        }
    }

    /// The same client with other caps (a run, a repository).
    pub fn with_caps(mut self, per_run: u32, per_repo: u32) -> GithubClient {
        self.max_requests = per_run;
        self.max_requests_per_repo = per_repo;
        self
    }

    /// A user's public repositories as a batch (`ImportSource::GitHub { user }`), one
    /// `FoundEntry { kind: Project, facts }` each.
    pub fn read_user(
        &self,
        user: &str,
        rules: &EffectiveRules,
        limits: &Limits,
    ) -> Result<ImportBatch, ImportError> {
        let login = login_of(user)?;
        let caps = Caps {
            run: self.max_requests,
            per_repo: self.max_requests_per_repo,
        };
        let base = self.base_url.clone();
        let cache = self.cache_dir.clone();
        // The HTTP client runs its own small runtime on its own thread.
        std::thread::scope(|s| {
            s.spawn(|| {
                let mut http = transport::Http::new(&base, cache)?;
                let path = |page: u32| {
                    format!("/users/{login}/repos?type=owner&sort=pushed&per_page=100&page={page}")
                };
                read::read_repos(
                    &mut http,
                    &login,
                    &path,
                    rules,
                    limits,
                    caps,
                    crate::projects::clock_now(),
                )
            })
            .join()
            .unwrap_or_else(|_| {
                Err(ImportError::Network(
                    "the GitHub reader stopped".to_string(),
                ))
            })
        })
    }
}

/// A user's repositories, private ones included, through the PC's signed-in `gh` (read-only
/// `gh api` GETs). [`ImportError::Unsupported`] when `gh` is missing or signed out. With an
/// empty `user`, or the signed-in user's own login, the signed-in user's repositories (private
/// ones too); another login gives that user's public ones.
pub fn read_with_gh(
    user: &str,
    rules: &EffectiveRules,
    limits: &Limits,
) -> Result<ImportBatch, ImportError> {
    read_with_gh_at(Path::new("gh"), user, rules, limits)
}

/// [`read_with_gh`] with the `gh` program to run (tests pass one that is not there).
pub fn read_with_gh_at(
    gh: &Path,
    user: &str,
    rules: &EffectiveRules,
    limits: &Limits,
) -> Result<ImportBatch, ImportError> {
    let wanted = if user.trim().is_empty() {
        None
    } else {
        Some(login_of(user)?)
    };
    let mut t = transport::Gh::new(gh);
    let me = transport::Transport::get(&mut t, "/user", false)?;
    if me.status != 200 {
        return Err(ImportError::Unsupported(
            "the GitHub CLI (gh) is not signed in on this PC (run `gh auth login` there)"
                .to_string(),
        ));
    }
    let signed_in: String = serde_json::from_slice::<serde_json::Value>(&me.body)
        .ok()
        .and_then(|v| v.get("login")?.as_str().map(str::to_string))
        .unwrap_or_default();
    let own = wanted
        .as_deref()
        .is_none_or(|w| w.eq_ignore_ascii_case(&signed_in));
    let login = if own {
        signed_in
    } else {
        wanted.unwrap_or_default()
    };
    if login.is_empty() {
        return Err(ImportError::Unsupported(
            "the GitHub CLI (gh) did not say who is signed in".to_string(),
        ));
    }
    let caps = Caps {
        // Signed in, GitHub allows 5,000 an hour; still one at a time and capped.
        run: 400,
        per_repo: MAX_REQUESTS_PER_REPO,
    };
    let path = |page: u32| {
        if own {
            format!("/user/repos?affiliation=owner&sort=pushed&per_page=100&page={page}")
        } else {
            format!("/users/{login}/repos?type=owner&sort=pushed&per_page=100&page={page}")
        }
    };
    let mut batch = read::read_repos(
        &mut t,
        &login,
        &path,
        rules,
        limits,
        caps,
        crate::projects::clock_now(),
    )?;
    batch.source = ImportSource::GitHub {
        user: login.clone(),
    };
    Ok(batch)
}
