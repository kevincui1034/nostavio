//! Round 3 company icons (`services/companies.rs`): the host's own schedule after
//! `jobs.updated`, on a fake network (a fake resolver and a fake HTTP layer handed to the
//! fetcher: nothing leaves the process), the cache and `companies.icons`, the failure memory,
//! `companies.set_domain`, the Greenhouse domain from apply links, and the demo's drawn icons
//! with no fetch at all. Fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_support::*;
use futures::future::BoxFuture;
use nv_core::{DomainSource, IconState, Portal, Posting, PostingKey, Timestamp};
use nv_feed::icon::{HttpReply, IconConfig, IconFetcher, IconHttp, IconResolver, IconResult, Url};
use nv_host::BrowserChoice;
use nv_host::services::companies::{derive_domain, icon_file, retry_at};
use nv_proto::*;

// ---------------------------------------------------------------- a fake network

/// A documentation-free public address that is never connected to (the HTTP layer is fake).
const PUBLIC: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));

#[derive(Default)]
struct Net {
    names: HashMap<String, IpAddr>,
    pages: Mutex<HashMap<String, HttpReply>>,
    requests: AtomicUsize,
    seen: Mutex<Vec<String>>,
}

impl Net {
    fn serve(&self, url: &str, reply: HttpReply) {
        self.pages.lock().unwrap().insert(url.into(), reply);
    }
}

struct Dns(Arc<Net>);

impl IconResolver for Dns {
    fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, std::io::Result<Vec<IpAddr>>> {
        let r = self
            .0
            .names
            .get(host)
            .map(|ip| vec![*ip])
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no such name"));
        Box::pin(async move { r })
    }
}

struct Http(Arc<Net>);

impl IconHttp for Http {
    fn get<'a>(
        &'a self,
        url: &'a Url,
        _pinned: IpAddr,
        _accept: &'static str,
        _max_body: usize,
        _truncate: bool,
    ) -> BoxFuture<'a, IconResult<HttpReply>> {
        self.0.requests.fetch_add(1, Ordering::SeqCst);
        self.0.seen.lock().unwrap().push(url.to_string());
        let r = self
            .0
            .pages
            .lock()
            .unwrap()
            .get(url.as_str())
            .cloned()
            .unwrap_or(HttpReply {
                status: 404,
                ..HttpReply::default()
            });
        Box::pin(async move { Ok(r) })
    }
}

fn fetcher(net: &Arc<Net>) -> Arc<IconFetcher> {
    Arc::new(IconFetcher::with_parts(
        IconConfig {
            per_host_interval: Duration::ZERO,
            ..IconConfig::default()
        },
        Arc::new(Dns(net.clone())),
        Arc::new(Http(net.clone())),
    ))
}

/// A fictional drawn mark (96 x 96 PNG) to serve.
const MARK: &[u8] = include_bytes!("../../../fixtures/icons/halden.png");

/// A PNG's size from its header.
fn png_size(b: &[u8]) -> (u32, u32) {
    assert!(
        b.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
        "a PNG"
    );
    let be = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    (be(16), be(20))
}

fn ok(ct: &str, body: Vec<u8>) -> HttpReply {
    HttpReply {
        status: 200,
        content_type: Some(ct.into()),
        location: None,
        body,
    }
}

// ---------------------------------------------------------------- hosts

async fn host(dir: &std::path::Path) -> TestHost {
    let feed = SwapFeed::new(Vec::new());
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

/// The test settings' boards, without the domains the demo gives them (each test sets its own).
fn no_domains() -> nv_core::Settings {
    let mut s = test_settings();
    for b in &mut s.boards {
        b.domain = None;
    }
    s
}

fn jobs_updated(t: &TestHost) {
    t.host
        .ctx
        .bus
        .publish(
            Event::JobsUpdated {
                total: 0,
                new: 0,
                rev: 1,
                updated_at: Timestamp::now(),
            },
            Timestamp::now(),
        )
        .unwrap();
}

async fn icons(t: &TestHost, ids: &[&str]) -> Vec<CompanyIcon> {
    t.client
        .call::<methods::CompaniesIcons>(CompanyIconsParams {
            ids: ids.iter().map(|s| s.to_string()).collect(),
        })
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn icons_are_fetched_after_a_sweep_and_served_from_the_cache() {
    let dir = temp();
    seed(dir.path(), &no_domains());
    let t = host(dir.path()).await;
    let net = Arc::new(Net {
        names: HashMap::from([("fernway.example".to_string(), PUBLIC)]),
        ..Net::default()
    });
    net.serve(
        "https://fernway.example/",
        ok(
            "text/html",
            br#"<head><link rel="apple-touch-icon" href="/touch.png"></head>"#.to_vec(),
        ),
    );
    net.serve(
        "https://fernway.example/touch.png",
        ok("image/png", MARK.to_vec()),
    );
    let ctx = t.host.ctx.clone();
    ctx.services.companies.start(&ctx);
    ctx.services.companies.set_fetcher(fetcher(&net));

    // Nothing is fetched because of a request, and nothing before a domain is known.
    assert_eq!(icons(&t, &["fernway"]).await[0].png, None);
    jobs_updated(&t);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(net.requests.load(Ordering::SeqCst), 0);

    // The host PC sets the domain; still no fetch until the next sweep.
    t.client
        .call::<methods::CompaniesSetDomain>(CompanyDomainParams {
            company_id: "fernway".into(),
            domain: Some("fernway.example".into()),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(net.requests.load(Ordering::SeqCst), 0);

    let mut bus = ctx.bus.subscribe();
    jobs_updated(&t);
    let etag = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Event::CompanyIconReady { company_id, etag } = bus.recv().await.unwrap().event {
                assert_eq!(company_id, "fernway");
                return etag;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(etag.len(), 16);
    let rel = icon_file("fernway.example");
    assert!(dir.path().join(&rel).is_file(), "{rel}");
    let c = ctx.store().unwrap().company("fernway").unwrap().unwrap();
    assert_eq!(c.icon_state, IconState::Ready);
    assert_eq!(c.icon_etag.as_deref(), Some(etag.as_str()));

    let got = icons(&t, &["fernway", "halden", "nobody"]).await;
    assert_eq!(got[0].etag, etag);
    assert_eq!(png_size(&got[0].png.as_ref().unwrap().0), (96, 96));
    assert_eq!((got[1].png.clone(), got[1].etag.as_str()), (None, ""));
    assert_eq!((got[2].png.clone(), got[2].etag.as_str()), (None, ""));

    // Not due again: another sweep fetches nothing.
    let before = net.requests.load(Ordering::SeqCst);
    assert_eq!(ctx.services.companies.fetch_due(&ctx).await, 0);
    assert_eq!(net.requests.load(Ordering::SeqCst), before);

    // Too many ids.
    let e = t
        .client
        .call::<methods::CompaniesIcons>(CompanyIconsParams {
            ids: (0..65).map(|i| format!("c{i}")).collect(),
        })
        .await
        .unwrap_err();
    assert_eq!(e.code(), Some(ErrorCode::BadRequest));
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failures_and_refusals_are_remembered() {
    let dir = temp();
    seed(dir.path(), &no_domains());
    let t = host(dir.path()).await;
    let net = Arc::new(Net {
        names: HashMap::from([
            ("halden.example".to_string(), PUBLIC),
            (
                "northcove.example".to_string(),
                IpAddr::V4(Ipv4Addr::new(192, 168, 4, 2)),
            ),
        ]),
        ..Net::default()
    });
    // Halden answers, but has no icon anywhere.
    net.serve(
        "https://halden.example/",
        ok("text/html", b"<head></head>".to_vec()),
    );
    let ctx = t.host.ctx.clone();
    ctx.services.companies.set_fetcher(fetcher(&net));
    for (id, d) in [
        ("halden", "halden.example"),
        ("northcove-health", "northcove.example"),
    ] {
        ctx.store()
            .unwrap()
            .set_company_domain(id, Some(d), DomainSource::User)
            .unwrap();
    }
    let now = Timestamp::now();
    assert_eq!(ctx.services.companies.fetch_due(&ctx).await, 0);
    {
        let s = ctx.store().unwrap();
        let h = s.company("halden").unwrap().unwrap();
        assert_eq!(h.icon_state, IconState::Failed);
        assert_eq!(s.icon_failures("halden").unwrap(), 1);
        let n = s.company("northcove-health").unwrap().unwrap();
        assert_eq!(
            n.icon_state,
            IconState::Refused,
            "a private address is refused"
        );
        // Neither is due now; Halden is again in a week.
        assert!(s.icons_due(now, 50).unwrap().is_empty());
        let in_a_week: Vec<_> = s
            .icons_due(now.add_secs(7 * 86_400 + 60), 50)
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(in_a_week, ["halden"]);
    }
    // The refused address was never asked for anything.
    assert!(
        net.seen
            .lock()
            .unwrap()
            .iter()
            .all(|u| u.starts_with("https://halden.example/"))
    );
    // A second round now fetches nothing.
    let before = net.requests.load(Ordering::SeqCst);
    ctx.services.companies.fetch_due(&ctx).await;
    assert_eq!(net.requests.load(Ordering::SeqCst), before);

    // The schedule: 7 days, then 30 after the third failure in a row.
    assert_eq!(retry_at(now, 1), now.add_secs(7 * 86_400));
    assert_eq!(retry_at(now, 2), now.add_secs(7 * 86_400));
    assert_eq!(retry_at(now, 3), now.add_secs(30 * 86_400));
    assert_eq!(retry_at(now, 9), now.add_secs(30 * 86_400));

    // Setting the domain again (on the host PC) forgets the failures and the refusal.
    t.client
        .call::<methods::CompaniesSetDomain>(CompanyDomainParams {
            company_id: "northcove-health".into(),
            domain: Some("northcove.example".into()),
        })
        .await
        .unwrap();
    {
        let s = ctx.store().unwrap();
        assert_eq!(
            s.company("northcove-health").unwrap().unwrap().icon_state,
            IconState::None
        );
        assert!(
            s.icons_due(now, 50)
                .unwrap()
                .iter()
                .any(|c| c.id == "northcove-health")
        );
    }

    // Bad domains and unknown companies are refused.
    for bad in ["localhost", "10.0.0.1", "not a domain", "printer.local"] {
        let e = t
            .client
            .call::<methods::CompaniesSetDomain>(CompanyDomainParams {
                company_id: "halden".into(),
                domain: Some(bad.into()),
            })
            .await
            .unwrap_err();
        assert_eq!(e.code(), Some(ErrorCode::BadRequest), "{bad}");
    }
    let e = t
        .client
        .call::<methods::CompaniesSetDomain>(CompanyDomainParams {
            company_id: "nobody".into(),
            domain: Some("nobody.example".into()),
        })
        .await
        .unwrap_err();
    assert_eq!(e.code(), Some(ErrorCode::NotFound));
    // A pasted link is reduced to its host; `None` clears.
    t.client
        .call::<methods::CompaniesSetDomain>(CompanyDomainParams {
            company_id: "halden".into(),
            domain: Some("https://www.Halden.example/about".into()),
        })
        .await
        .unwrap();
    assert_eq!(
        ctx.store()
            .unwrap()
            .company("halden")
            .unwrap()
            .unwrap()
            .domain
            .as_deref(),
        Some("halden.example")
    );
    t.client
        .call::<methods::CompaniesSetDomain>(CompanyDomainParams {
            company_id: "halden".into(),
            domain: None,
        })
        .await
        .unwrap();
    assert_eq!(
        ctx.store()
            .unwrap()
            .company("halden")
            .unwrap()
            .unwrap()
            .domain,
        None
    );
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_greenhouse_domain_comes_from_agreeing_apply_links() {
    let dir = temp();
    seed(dir.path(), &no_domains());
    let t = host(dir.path()).await;
    let ctx = t.host.ctx.clone();
    {
        let s = ctx.store().unwrap();
        // Fernway (Greenhouse): every posting links to its own site.
        for i in 0..3 {
            s.upsert_posting(&Posting {
                key: PostingKey::new(Portal::Greenhouse, "fernway", format!("{i}")),
                apply_url: format!("https://www.fernway.example/careers?gh_jid={i}"),
                ..Posting::default()
            })
            .unwrap();
        }
        // Saltmarsh (Greenhouse): the links disagree.
        for (i, link) in [
            "https://saltmarsh.example/jobs/1",
            "https://boards.greenhouse.io/saltmarsh/jobs/2",
        ]
        .iter()
        .enumerate()
        {
            s.upsert_posting(&Posting {
                key: PostingKey::new(Portal::Greenhouse, "saltmarsh", format!("{i}")),
                apply_url: link.to_string(),
                ..Posting::default()
            })
            .unwrap();
        }
    }
    let net = Arc::new(Net::default());
    ctx.services.companies.set_fetcher(fetcher(&net));
    ctx.services.companies.fetch_due(&ctx).await;
    {
        let s = ctx.store().unwrap();
        let fw = s.company("fernway").unwrap().unwrap();
        assert_eq!(fw.domain.as_deref(), Some("fernway.example"));
        assert_eq!(fw.domain_source, Some(DomainSource::Board));
        assert_eq!(s.company("saltmarsh-energy").unwrap().unwrap().domain, None);
    }

    let links = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        derive_domain(&links(&[
            "https://acme.example/a",
            "https://www.acme.example/b"
        ])),
        Some("acme.example".into())
    );
    for no in [
        links(&["https://acme.example/a"]),
        links(&["https://acme.example/a", "https://other.example/b"]),
        links(&["https://acme.example/a", ""]),
        links(&["http://acme.example/a", "http://acme.example/b"]),
        links(&[
            "https://acme.wd5.myworkdayjobs.com/a",
            "https://acme.wd5.myworkdayjobs.com/b",
        ]),
        links(&[
            "https://jobs.lever.co/acme/1",
            "https://jobs.lever.co/acme/2",
        ]),
        links(&["https://10.0.0.1/a", "https://10.0.0.1/b"]),
        links(&["https://acme.example:8443/a", "https://acme.example:8443/b"]),
        links(&["https://u@acme.example/a", "https://u@acme.example/b"]),
    ] {
        assert_eq!(derive_domain(&no), None, "{no:?}");
    }
    t.shutdown().await;
}

#[tokio::test]
async fn the_demo_serves_drawn_icons_and_never_fetches() {
    let dir = tempfile::tempdir().unwrap();
    let host = nv_host::start(nv_host::HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        demo: true,
        port: 0,
        ..nv_host::HostConfig::default()
    })
    .await
    .unwrap();
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    let ctx = host.ctx.clone();
    // Even with a fetcher handed in, the demo never fetches.
    let net = Arc::new(Net {
        names: HashMap::from([("fernway.example".to_string(), PUBLIC)]),
        ..Net::default()
    });
    ctx.services.companies.start(&ctx);
    ctx.services.companies.set_fetcher(fetcher(&net));
    assert_eq!(ctx.services.companies.fetch_due(&ctx).await, 0);
    assert_eq!(net.requests.load(Ordering::SeqCst), 0);

    let got = ctx
        .services
        .companies
        .icons(
            &ctx,
            CompanyIconsParams {
                ids: vec![
                    "fernway".into(),
                    "northcove-health".into(),
                    "ombra-studio".into(),
                    "cindervale".into(),
                ],
            },
        )
        .await
        .unwrap();
    for drawn in &got[..2] {
        assert_eq!(png_size(&drawn.png.as_ref().unwrap().0), (96, 96));
        assert_eq!(drawn.etag.len(), 16);
    }
    // Some demo companies have no mark: their letter tile shows.
    assert_eq!(got[2].png, None);
    assert_eq!(got[3].png, None);
    // The cards carry the etag (the window asks only for icons it has an etag for).
    let c = ctx.store().unwrap().company("fernway").unwrap().unwrap();
    assert_eq!(c.icon_etag.as_deref(), Some(got[0].etag.as_str()));
    drop(ctx);
    host.shutdown().await;
}
