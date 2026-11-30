//! Company icons and domains (round 3, §3, §5.5): `companies.icons` (cache read only, never a
//! fetch) and `companies.set_domain` (host PC only), and the host's own icon schedule.
//!
//! - Icons are fetched by the host, never because of a request: after each `jobs.updated` the
//!   service takes the companies `Store::icons_due` names and fetches them one at a time
//!   (`nv_feed::icon`, which spaces requests 1 s per host), at most [`ICONS_PER_HOUR`] an hour.
//!   A failure is remembered 7 days, 30 after the third in a row; a refused domain (not public,
//!   a non-public address, a page that leaves the domain) is not fetched again until its
//!   domain is set again; an icon is refreshed after 90 days. Each icon is stored at
//!   `icons/{sha256(domain)[..16]}.png` in the data folder and announced with
//!   `companies.icon_ready`.
//! - A Greenhouse company with no domain gets one from its postings' apply links, only when
//!   every sampled posting links to one and the same host that is not a job-board system.
//! - `--demo` and `--sandbox` never fetch: the drawn marks in `desktop/fixtures/icons/` are put
//!   in the cache at start for the fictional companies that have one (the others draw their
//!   letter tile).
//! - Only a release build on the real data folder (`%LOCALAPPDATA%\Nostavio`) makes its own
//!   fetcher. Anything else (debug builds, test hosts on temp folders, a release test run)
//!   fetches only with a fetcher handed in ([`CompaniesService::set_fetcher`]: tests on a fake
//!   network), so no test ever reaches a real site.
//!
//! Owner: B (boards, icons, tracking).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nv_core::{DomainSource, Portal, Timestamp};
use nv_feed::icon::{IconConfig, IconFetcher};
use nv_proto::{
    COMPANY_ICONS_MAX, CompanyDomainParams, CompanyIcon, CompanyIconsParams, Empty, Event,
    ProtoError,
};
use nv_store::{IconRecord, Store};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast::error::RecvError;

use crate::ctx::{HostCtx, store_err};
use crate::run::util::publish;

/// Icon fetches (companies tried) per rolling hour.
pub const ICONS_PER_HOUR: usize = 60;
/// A failure is retried after this many days; after [`FAILURES_BEFORE_LONG`] in a row, after
/// [`RETRY_LONG_DAYS`].
pub const RETRY_DAYS: i64 = 7;
pub const RETRY_LONG_DAYS: i64 = 30;
pub const FAILURES_BEFORE_LONG: u32 = 3;
/// The data folder's icon cache.
pub const ICONS_DIR: &str = "icons";
/// Largest cached file served (ours are 96 x 96 PNGs, a few KB).
const MAX_CACHED_BYTES: u64 = 256 * 1024;
/// Postings sampled to find a Greenhouse company's own site.
const DOMAIN_SAMPLE: u32 = 20;

const DAY_SECS: i64 = 86_400;
const HOUR: Duration = Duration::from_secs(3600);

/// The demo's drawn marks, by company id (fictional companies only).
const FIXTURE_ICONS: &[(&str, &[u8])] = &[
    (
        "fernway",
        include_bytes!("../../../../fixtures/icons/fernway.png"),
    ),
    (
        "glasswing-analytics",
        include_bytes!("../../../../fixtures/icons/glasswing-analytics.png"),
    ),
    (
        "halden",
        include_bytes!("../../../../fixtures/icons/halden.png"),
    ),
    (
        "kestrel-pay",
        include_bytes!("../../../../fixtures/icons/kestrel-pay.png"),
    ),
    (
        "loomstack",
        include_bytes!("../../../../fixtures/icons/loomstack.png"),
    ),
    (
        "northcove-health",
        include_bytes!("../../../../fixtures/icons/northcove-health.png"),
    ),
    (
        "pinecrest-logistics",
        include_bytes!("../../../../fixtures/icons/pinecrest-logistics.png"),
    ),
    (
        "saltmarsh-energy",
        include_bytes!("../../../../fixtures/icons/saltmarsh-energy.png"),
    ),
    (
        "tallowind",
        include_bytes!("../../../../fixtures/icons/tallowind.png"),
    ),
];

/// Job-board and recruiting systems: an apply link there is not the employer's own site.
const ATS_DOMAINS: &[&str] = &[
    "greenhouse.io",
    "lever.co",
    "ashbyhq.com",
    "myworkdayjobs.com",
    "myworkdaysite.com",
    "workday.com",
    "icims.com",
    "smartrecruiters.com",
    "workable.com",
    "oraclecloud.com",
    "taleo.net",
    "jobvite.com",
    "bamboohr.com",
    "recruitee.com",
    "breezy.hr",
    "teamtailor.com",
    "personio.de",
    "personio.com",
    "successfactors.com",
    "successfactors.eu",
    "sapsf.com",
    "avature.net",
    "jazzhr.com",
    "applytojob.com",
    "rippling.com",
    "rippling-ats.com",
    "gem.com",
    "dover.com",
    "wellfound.com",
    "linkedin.com",
    "indeed.com",
    "glassdoor.com",
    "ziprecruiter.com",
    "adp.com",
    "ultipro.com",
    "paylocity.com",
    "paycomonline.net",
    "eightfold.ai",
    "phenompeople.com",
    "pinpointhq.com",
    "workforcenow.com",
    "comeet.com",
    "comeet.co",
    "hire.withgoogle.com",
    "google.com",
    "forms.gle",
    "typeform.com",
    "notion.site",
];

/// First 16 hex characters of SHA-256.
fn hash16(bytes: &[u8]) -> String {
    let mut h = hex::encode(Sha256::digest(bytes));
    h.truncate(16);
    h
}

/// The cache file for a domain, relative to the data folder.
pub fn icon_file(domain: &str) -> String {
    format!("{ICONS_DIR}/{}.png", hash16(domain.as_bytes()))
}

/// An icon's etag: the first 16 hex characters of its bytes' SHA-256.
pub fn icon_etag(png: &[u8]) -> String {
    hash16(png)
}

/// A stored file name the cache could have written: `icons/` and 16 hex characters `.png`.
fn is_cache_file(rel: &str) -> bool {
    rel.strip_prefix("icons/")
        .and_then(|f| f.strip_suffix(".png"))
        .is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// When a company whose fetch just failed `failures` times in a row is tried again.
pub fn retry_at(now: Timestamp, failures: u32) -> Timestamp {
    let days = if failures >= FAILURES_BEFORE_LONG {
        RETRY_LONG_DAYS
    } else {
        RETRY_DAYS
    };
    now.add_secs(days * DAY_SECS)
}

/// A company's own site from its postings' apply links: only when there are at least two, and
/// every one is an HTTPS link to one and the same host (a leading `www.` aside) that is not a
/// job-board system and is a public DNS name.
pub fn derive_domain(links: &[String]) -> Option<String> {
    if links.len() < 2 {
        return None;
    }
    let mut found: Option<String> = None;
    for link in links {
        let rest = link.trim().strip_prefix("https://")?;
        let authority = rest.split(['/', '?', '#']).next()?;
        if authority.contains('@') || authority.contains(':') {
            return None;
        }
        let host = authority.trim_end_matches('.').to_ascii_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
        if !nv_feed::icon::is_public_domain(&host)
            || ATS_DOMAINS
                .iter()
                .any(|ats| nv_feed::icon::on_domain(&host, ats))
        {
            return None;
        }
        match &found {
            None => found = Some(host),
            Some(f) if *f == host => {}
            Some(_) => return None,
        }
    }
    found
}

#[derive(Default)]
pub struct CompaniesService {
    started: AtomicBool,
    running: AtomicBool,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    fetcher: Mutex<Option<Arc<IconFetcher>>>,
    /// Fetch attempts in the last hour.
    recent: Mutex<VecDeque<Instant>>,
}

impl CompaniesService {
    /// Hand in the icon fetcher (tests: a fake network; release builds make their own).
    pub fn set_fetcher(&self, f: Arc<IconFetcher>) {
        if let Ok(mut slot) = self.fetcher.lock() {
            *slot = Some(f);
        }
    }

    /// Whether a fetcher is set (made by the service or handed in).
    pub fn has_fetcher(&self) -> bool {
        self.fetcher().is_some()
    }

    fn fetcher(&self) -> Option<Arc<IconFetcher>> {
        self.fetcher.lock().ok().and_then(|f| f.clone())
    }

    /// At start (after the boards are seeded): the demo's and the sandbox's drawn icons into the
    /// cache; otherwise follow the bus and fetch after each `jobs.updated`. Idempotent.
    pub fn start(&self, ctx: &Arc<HostCtx>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        if ctx.demo || ctx.sandbox {
            match install_fixture_icons(ctx) {
                Ok(n) => tracing::info!(icons = n, "drawn demo icons in the cache"),
                Err(e) => tracing::warn!("the drawn demo icons: {}", e.message),
            }
            return;
        }
        if self.fetcher().is_none() && !cfg!(debug_assertions) && on_real_data_folder(ctx) {
            self.set_fetcher(Arc::new(IconFetcher::new(IconConfig::default())));
        }
        let weak = Arc::downgrade(ctx);
        let mut rx = ctx.bus.subscribe();
        let task = tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(env) if matches!(env.event, Event::JobsUpdated { .. }) => {}
                    Ok(_) => continue,
                    // Missed events may have held a `jobs.updated`.
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                }
                let Some(ctx) = weak.upgrade() else { return };
                ctx.services.companies.fetch_due(&ctx).await;
            }
        });
        if let Ok(mut t) = self.task.lock()
            && let Some(old) = t.replace(task)
        {
            old.abort();
        }
    }

    pub fn shutdown(&self) {
        if let Ok(mut t) = self.task.lock()
            && let Some(h) = t.take()
        {
            h.abort();
        }
    }

    /// One slot of the hourly budget, if there is one left.
    fn take_budget(&self) -> bool {
        let Ok(mut recent) = self.recent.lock() else {
            return false;
        };
        let now = Instant::now();
        while recent
            .front()
            .is_some_and(|t| now.duration_since(*t) >= HOUR)
        {
            recent.pop_front();
        }
        if recent.len() >= ICONS_PER_HOUR {
            return false;
        }
        recent.push_back(now);
        true
    }

    /// One round: domains for Greenhouse companies that have none, then every due icon, one at
    /// a time, within the hourly budget. Never in the demo or the sandbox; nothing without a
    /// fetcher. Returns how many icons were stored.
    pub async fn fetch_due(&self, ctx: &Arc<HostCtx>) -> u32 {
        if ctx.demo || ctx.sandbox {
            return 0;
        }
        let Some(fetcher) = self.fetcher() else {
            return 0;
        };
        if self.running.swap(true, Ordering::SeqCst) {
            return 0;
        }
        let stored = self.round(ctx, &fetcher).await;
        self.running.store(false, Ordering::SeqCst);
        stored
    }

    async fn round(&self, ctx: &Arc<HostCtx>, fetcher: &IconFetcher) -> u32 {
        if let Err(e) = derive_domains(ctx) {
            tracing::warn!("company domains from apply links: {}", e.message);
        }
        let mut stored = 0;
        let mut tried: Vec<String> = Vec::new();
        loop {
            let due = match ctx
                .store()
                .and_then(|s| s.icons_due(ctx.now(), 16).map_err(store_err))
            {
                Ok(d) => d,
                Err(e) => {
                    tracing::warn!("icons due: {}", e.message);
                    return stored;
                }
            };
            // A company tried in this round and still due (its row could not be written) ends
            // the round instead of looping.
            let due: Vec<_> = due.into_iter().filter(|c| !tried.contains(&c.id)).collect();
            if due.is_empty() {
                return stored;
            }
            for c in due {
                tried.push(c.id.clone());
                let Some(domain) = c.domain.clone() else {
                    continue;
                };
                if !self.take_budget() {
                    tracing::debug!("icon budget spent for this hour");
                    return stored;
                }
                match fetcher.fetch(&domain).await {
                    Ok(icon) => match store_icon(ctx, &c.id, &domain, &icon.png) {
                        Ok(etag) => {
                            stored += 1;
                            tracing::info!(company = %c.id, %domain, "icon stored");
                            publish(
                                ctx,
                                Event::CompanyIconReady {
                                    company_id: c.id.clone(),
                                    etag,
                                },
                            );
                        }
                        Err(e) => tracing::warn!(company = %c.id, "storing an icon: {}", e.message),
                    },
                    Err(e) => {
                        tracing::info!(company = %c.id, %domain, refused = e.is_refusal(), "no icon: {e}");
                        let r = ctx.store().and_then(|s| {
                            let failures = s.icon_failures(&c.id).map_err(store_err)? + 1;
                            s.icon_failed(&c.id, retry_at(ctx.now(), failures), e.is_refusal())
                                .map_err(store_err)
                        });
                        if let Err(e) = r {
                            tracing::warn!(company = %c.id, "recording an icon failure: {}", e.message);
                        }
                    }
                }
            }
        }
    }

    /// `companies.icons`: at most `COMPANY_ICONS_MAX` ids; an unknown id comes back with no
    /// image. Reads the cache only.
    pub async fn icons(
        &self,
        ctx: &Arc<HostCtx>,
        p: CompanyIconsParams,
    ) -> Result<Vec<CompanyIcon>, ProtoError> {
        if p.ids.len() > COMPANY_ICONS_MAX {
            return Err(ProtoError::bad_request(format!(
                "at most {COMPANY_ICONS_MAX} ids"
            )));
        }
        let records: Vec<(String, Option<IconRecord>)> = {
            let reader = ctx.reader()?;
            p.ids
                .into_iter()
                .map(|id| {
                    let rec = reader.icon(&id).map_err(store_err)?;
                    Ok((id, rec))
                })
                .collect::<Result<_, ProtoError>>()?
        };
        Ok(records
            .into_iter()
            .map(|(id, rec)| {
                let png = rec.as_ref().and_then(|r| read_cached(ctx, &r.file));
                CompanyIcon {
                    company_id: id,
                    etag: match (&rec, &png) {
                        (Some(r), Some(_)) => r.etag.clone(),
                        _ => String::new(),
                    },
                    png: png.map(nv_proto::Bytes),
                }
            })
            .collect())
    }

    /// `companies.set_domain` (local only): a new domain resets the icon and the failure
    /// memory. Never starts a fetch; the next round after a sweep does. Owner: B.
    pub async fn set_domain(
        &self,
        ctx: &Arc<HostCtx>,
        p: CompanyDomainParams,
    ) -> Result<Empty, ProtoError> {
        let domain = crate::services::boards::clean_domain(p.domain.as_deref())?;
        let (before, after) = {
            let store = ctx.store()?;
            let before = store
                .company(&p.company_id)
                .map_err(store_err)?
                .ok_or_else(|| ProtoError::not_found(format!("company {}", p.company_id)))?;
            let after = store
                .set_company_domain(&p.company_id, domain.as_deref(), DomainSource::User)
                .map_err(store_err)?;
            (before, after)
        };
        if before.icon_etag.is_some() && after.icon_etag.is_none() {
            publish(
                ctx,
                Event::CompanyIconReady {
                    company_id: p.company_id.clone(),
                    etag: String::new(),
                },
            );
        }
        match ctx.store().and_then(|s| s.boards().map_err(store_err)) {
            Ok(b) => publish(ctx, Event::BoardsUpdated(b)),
            Err(e) => tracing::warn!("boards for boards.updated: {}", e.message),
        }
        Ok(Empty {})
    }
}

/// The host runs on the user's real data folder (compared after resolving both).
fn on_real_data_folder(ctx: &Arc<HostCtx>) -> bool {
    let Ok(default) = crate::paths::default_data_dir() else {
        return false;
    };
    match (ctx.data.root.canonicalize(), default.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// A cached icon's bytes: only a file the cache could have written, inside the data folder.
fn read_cached(ctx: &Arc<HostCtx>, rel: &str) -> Option<Vec<u8>> {
    if !is_cache_file(rel) {
        return None;
    }
    let path = ctx.data.root.join(rel);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CACHED_BYTES {
        return None;
    }
    std::fs::read(&path).ok()
}

/// Write an icon into the cache and record it. Returns its etag.
fn store_icon(
    ctx: &Arc<HostCtx>,
    company_id: &str,
    key: &str,
    png: &[u8],
) -> Result<String, ProtoError> {
    let rel = icon_file(key);
    let dir = ctx.data.root.join(ICONS_DIR);
    std::fs::create_dir_all(&dir)
        .map_err(|e| ProtoError::internal(format!("creating the icon folder: {}", e.kind())))?;
    let path = ctx.data.root.join(&rel);
    let tmp = path.with_extension("png.tmp");
    std::fs::write(&tmp, png)
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| ProtoError::internal(format!("writing an icon: {}", e.kind())))?;
    let etag = icon_etag(png);
    ctx.store()?
        .set_icon(
            company_id,
            &IconRecord {
                file: rel,
                etag: etag.clone(),
                fetched: ctx.now(),
            },
        )
        .map_err(store_err)?;
    Ok(etag)
}

/// The demo and the sandbox: the drawn marks into the cache for the companies that exist and
/// have one. Returns how many.
pub fn install_fixture_icons(ctx: &Arc<HostCtx>) -> Result<u32, ProtoError> {
    let mut n = 0;
    for (id, png) in FIXTURE_ICONS {
        let exists = ctx.store()?.company(id).map_err(store_err)?.is_some();
        if !exists {
            continue;
        }
        store_icon(ctx, id, &format!("fixture:{id}"), png)?;
        n += 1;
    }
    Ok(n)
}

/// Greenhouse boards whose company has no domain: one from the postings' apply links when they
/// all agree (see [`derive_domain`]).
fn derive_domains(ctx: &Arc<HostCtx>) -> Result<u32, ProtoError> {
    let store = ctx.store()?;
    derive_domains_in(&store)
}

fn derive_domains_in(store: &Store) -> Result<u32, ProtoError> {
    let mut n = 0;
    for b in store.boards().map_err(store_err)? {
        if b.portal != Portal::Greenhouse || b.domain.is_some() {
            continue;
        }
        let links = store
            .board_apply_links(b.portal, &b.board, DOMAIN_SAMPLE)
            .map_err(store_err)?;
        if let Some(d) = derive_domain(&links) {
            store
                .set_company_domain(&b.company_id, Some(&d), DomainSource::Board)
                .map_err(store_err)?;
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_file_names_are_strict() {
        assert!(is_cache_file(&icon_file("fernway.example")));
        assert!(!is_cache_file("icons/../nostavio.db"));
        assert!(!is_cache_file("icons/0123456789abcdef.png/../x"));
        assert!(!is_cache_file("C:/icons/0123456789abcdef.png"));
        assert!(!is_cache_file("icons/0123456789abcdeg.png"));
    }
}
