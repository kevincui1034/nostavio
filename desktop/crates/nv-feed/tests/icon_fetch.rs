//! The icon fetcher (`nv_feed::icon`) against a loopback server only: every name resolves
//! through a fake resolver, every request goes to 127.0.0.1 over plain HTTP (the
//! `icon-test-loopback` switch, which only these tests turn on). No real site is ever asked.
//! Fictional domains only (`*.example`).

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use std::collections::HashMap;
use std::io::Cursor;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use nv_feed::icon::{
    IconConfig, IconError, IconFetcher, IconFormat, IconResolver, ReqwestIconHttp, check_type,
    icon_candidates, is_public_domain, is_public_ip, normalize, on_domain, sniff,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

// ---------------------------------------------------------------- images

fn rgba(w: u32, h: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(w, h, |x, y| {
        if (x + y) % 2 == 0 {
            image::Rgba([0x34, 0x5b, 0xf3, 0xff])
        } else {
            image::Rgba([0xdf, 0xe8, 0x6a, 0xff])
        }
    })
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(rgba(w, h))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn ico(w: u32, h: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(rgba(w, h))
        .write_to(&mut out, image::ImageFormat::Ico)
        .unwrap();
    out.into_inner()
}

fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::DynamicImage::ImageRgba8(rgba(w, h)).to_rgb8())
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .unwrap();
    out.into_inner()
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
    out
}

/// A valid-looking PNG that declares `w` x `h` with a tiny (compressed) body: decoding it
/// would allocate `w * h * 4` bytes.
fn bomb_png(w: u32, h: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    out.extend(chunk(b"IHDR", &ihdr));
    // A zlib stream of a few zero bytes (a real bomb would carry gigabytes of zeros).
    out.extend(chunk(
        b"IDAT",
        &[0x78, 0x9c, 0x63, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01],
    ));
    out.extend(chunk(b"IEND", &[]));
    out
}

/// An ICO whose one entry is a PNG of `w` x `h` (the directory says 256).
fn ico_wrapping(png: &[u8]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0, 1, 0];
    out.extend_from_slice(&[0, 0, 0, 0, 1, 0, 32, 0]);
    out.extend_from_slice(&(png.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    out.extend_from_slice(png);
    out
}

fn decoded(png: &[u8]) -> image::DynamicImage {
    assert_eq!(sniff(png), Some(IconFormat::Png));
    image::load_from_memory_with_format(png, image::ImageFormat::Png).unwrap()
}

// ---------------------------------------------------------------- the loopback server

#[derive(Clone)]
enum Body {
    Bytes(Vec<u8>),
    /// `n` bytes of `filler`, no length (the connection closes at the end).
    Stream {
        n: usize,
        filler: u8,
    },
}

#[derive(Clone)]
struct Reply {
    status: u16,
    content_type: Option<String>,
    location: Option<String>,
    body: Body,
    /// Send a Content-Length (for `Bytes`).
    length: bool,
}

fn ok(ct: &str, body: Vec<u8>) -> Reply {
    Reply {
        status: 200,
        content_type: Some(ct.into()),
        location: None,
        body: Body::Bytes(body),
        length: true,
    }
}

fn html(s: &str) -> Reply {
    ok("text/html; charset=utf-8", s.as_bytes().to_vec())
}

fn redirect(to: &str) -> Reply {
    Reply {
        status: 301,
        content_type: None,
        location: Some(to.into()),
        body: Body::Bytes(Vec::new()),
        length: true,
    }
}

#[derive(Default)]
struct Site {
    routes: Mutex<HashMap<(String, String), Reply>>,
    /// `host path` per request, in order.
    seen: Mutex<Vec<String>>,
    sent: AtomicUsize,
}

impl Site {
    fn route(&self, host: &str, path: &str, r: Reply) {
        self.routes
            .lock()
            .unwrap()
            .insert((host.into(), path.into()), r);
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

async fn serve(site: Arc<Site>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let site = site.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    }
                    if buf.len() > 64 * 1024 {
                        return;
                    }
                }
                let head = String::from_utf8_lossy(&buf).into_owned();
                let mut lines = head.split("\r\n");
                let path = lines
                    .next()
                    .and_then(|l| l.split(' ').nth(1))
                    .unwrap_or("/")
                    .to_string();
                let host = lines
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("host").then(|| v.trim().to_string())
                    })
                    .unwrap_or_default();
                let host = host.split(':').next().unwrap_or_default().to_string();
                assert!(
                    !head.to_ascii_lowercase().contains("\r\ncookie:"),
                    "no cookies are sent"
                );
                site.seen.lock().unwrap().push(format!("{host} {path}"));
                let reply = site
                    .routes
                    .lock()
                    .unwrap()
                    .get(&(host.clone(), path.clone()))
                    .cloned()
                    .unwrap_or(Reply {
                        status: 404,
                        content_type: Some("text/plain".into()),
                        location: None,
                        body: Body::Bytes(b"not here".to_vec()),
                        length: true,
                    });
                let mut out = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", reply.status);
                if let Some(ct) = &reply.content_type {
                    out.push_str(&format!("Content-Type: {ct}\r\n"));
                }
                if let Some(l) = &reply.location {
                    out.push_str(&format!("Location: {l}\r\n"));
                }
                match &reply.body {
                    Body::Bytes(b) if reply.length => {
                        out.push_str(&format!("Content-Length: {}\r\n", b.len()))
                    }
                    _ => {}
                }
                out.push_str("\r\n");
                if sock.write_all(out.as_bytes()).await.is_err() {
                    return;
                }
                match reply.body {
                    Body::Bytes(b) => {
                        for part in b.chunks(16 * 1024) {
                            if sock.write_all(part).await.is_err() {
                                return;
                            }
                            site.sent.fetch_add(part.len(), Ordering::SeqCst);
                        }
                    }
                    Body::Stream { n, filler } => {
                        let block = vec![filler; 64 * 1024];
                        let mut left = n;
                        while left > 0 {
                            let k = left.min(block.len());
                            if sock.write_all(&block[..k]).await.is_err() {
                                return;
                            }
                            site.sent.fetch_add(k, Ordering::SeqCst);
                            left -= k;
                        }
                    }
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    port
}

/// Names to addresses; anything else does not resolve. Records every lookup.
#[derive(Default)]
struct FakeDns {
    names: HashMap<String, Vec<IpAddr>>,
    asked: Mutex<Vec<String>>,
}

impl IconResolver for FakeDns {
    fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, std::io::Result<Vec<IpAddr>>> {
        self.asked.lock().unwrap().push(host.to_string());
        let r = self
            .names
            .get(host)
            .cloned()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no such name"));
        Box::pin(async move { r })
    }
}

const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

struct Rig {
    site: Arc<Site>,
    dns: Arc<FakeDns>,
    port: u16,
    fetcher: IconFetcher,
}

impl Rig {
    fn url(&self, host: &str, path: &str) -> String {
        format!("http://{host}:{}{path}", self.port)
    }
}

async fn rig_with(names: &[(&str, &[IpAddr])], tweak: impl FnOnce(&mut IconConfig)) -> Rig {
    let site = Arc::new(Site::default());
    let port = serve(site.clone()).await;
    let dns = Arc::new(FakeDns {
        names: names
            .iter()
            .map(|(n, a)| (n.to_string(), a.to_vec()))
            .collect(),
        ..FakeDns::default()
    });
    let mut config = IconConfig {
        loopback_http_port: Some(port),
        per_host_interval: Duration::ZERO,
        ..IconConfig::default()
    };
    tweak(&mut config);
    let http = Arc::new(ReqwestIconHttp::new(&config));
    let fetcher = IconFetcher::with_parts(config, dns.clone(), http);
    Rig {
        site,
        dns,
        port,
        fetcher,
    }
}

async fn rig(names: &[(&str, &[IpAddr])]) -> Rig {
    rig_with(names, |_| {}).await
}

const FW: &str = "fernway.example";

// ---------------------------------------------------------------- happy paths

#[tokio::test]
async fn the_largest_png_icon_under_512_is_used() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    r.site.route(
        FW,
        "/",
        html(
            r#"<!doctype html><html><head><title>Fernway</title>
            <link rel="icon" type="image/png" sizes="32x32" href="/i32.png">
            <link rel="icon" type="image/png" sizes="192x192" href="/i192.png">
            <link rel="icon" type="image/png" sizes="1024x1024" href="/huge.png">
            <link rel="icon" type="image/svg+xml" href="/i.svg">
            </head><body></body></html>"#,
        ),
    );
    r.site.route(FW, "/i32.png", ok("image/png", png(32, 32)));
    r.site
        .route(FW, "/i192.png", ok("image/png", png(192, 192)));
    let icon = r.fetcher.fetch(FW).await.unwrap();
    assert_eq!(icon.format, IconFormat::Png);
    assert_eq!((icon.source_width, icon.source_height), (192, 192));
    assert_eq!(icon.url, r.url(FW, "/i192.png"));
    let img = decoded(&icon.png);
    assert_eq!((img.width(), img.height()), (96, 96));
    // Only our own bytes come back: a fresh encoding, not the served file.
    assert_ne!(icon.png, png(192, 192));
    assert_eq!(
        r.site.seen(),
        [format!("{FW} /"), format!("{FW} /i192.png")]
    );
}

#[tokio::test]
async fn an_apple_touch_icon_comes_first_and_may_be_jpeg() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    r.site.route(
        FW,
        "/",
        html(
            r#"<head><link rel=icon type=image/png sizes=64x64 href=/i64.png>
               <link rel="apple-touch-icon" href="/touch.jpg"></head>"#,
        ),
    );
    r.site
        .route(FW, "/touch.jpg", ok("image/jpeg", jpeg(180, 120)));
    r.site.route(FW, "/i64.png", ok("image/png", png(64, 64)));
    let icon = r.fetcher.fetch(FW).await.unwrap();
    assert_eq!(icon.format, IconFormat::Jpeg);
    assert_eq!((icon.source_width, icon.source_height), (180, 120));
    // Fitted into the square on a transparent ground.
    let img = decoded(&icon.png).to_rgba8();
    assert_eq!(img.dimensions(), (96, 96));
    assert_eq!(img.get_pixel(48, 2)[3], 0, "padding is transparent");
    assert_eq!(img.get_pixel(48, 48)[3], 255);
}

#[tokio::test]
async fn favicon_ico_is_the_last_fallback() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    r.site.route(
        FW,
        "/",
        html("<html><head></head><body>hello</body></html>"),
    );
    r.site
        .route(FW, "/favicon.ico", ok("image/x-icon", ico(48, 48)));
    let icon = r.fetcher.fetch(FW).await.unwrap();
    assert_eq!(icon.format, IconFormat::Ico);
    assert_eq!(icon.source_width, 48);
    assert_eq!(decoded(&icon.png).width(), 96);
    assert_eq!(
        r.site.seen(),
        [
            format!("{FW} /"),
            format!("{FW} /apple-touch-icon.png"),
            format!("{FW} /favicon.ico"),
        ]
    );
}

#[tokio::test]
async fn the_fixed_apple_touch_icon_path_is_tried_before_favicon() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    r.site.route(FW, "/", html("<p>no head at all"));
    r.site
        .route(FW, "/apple-touch-icon.png", ok("image/png", png(120, 120)));
    r.site
        .route(FW, "/favicon.ico", ok("image/x-icon", ico(16, 16)));
    let icon = r.fetcher.fetch(FW).await.unwrap();
    assert_eq!(icon.url, r.url(FW, "/apple-touch-icon.png"));
}

#[tokio::test]
async fn two_redirects_on_the_domain_are_followed() {
    let www = "www.fernway.example";
    let r = rig(&[(FW, &[LOCAL]), (www, &[LOCAL])]).await;
    r.site.route(FW, "/", redirect(&r.url(www, "/")));
    r.site.route(www, "/", redirect("/en/"));
    r.site.route(
        www,
        "/en/",
        html(r#"<head><link rel="apple-touch-icon" href="touch.png"></head>"#),
    );
    r.site
        .route(www, "/en/touch.png", ok("image/png", png(180, 180)));
    let icon = r.fetcher.fetch(FW).await.unwrap();
    assert_eq!(icon.url, r.url(www, "/en/touch.png"));
}

#[tokio::test]
async fn requests_to_one_host_are_spaced() {
    let r = rig_with(&[(FW, &[LOCAL])], |c| {
        c.per_host_interval = Duration::from_millis(300)
    })
    .await;
    r.site.route(FW, "/", html("<head></head>"));
    r.site
        .route(FW, "/favicon.ico", ok("image/x-icon", ico(32, 32)));
    let start = Instant::now();
    r.fetcher.fetch(FW).await.unwrap();
    // Three requests (page, touch icon, favicon): two gaps.
    assert!(
        start.elapsed() >= Duration::from_millis(600),
        "{:?}",
        start.elapsed()
    );
}

// ---------------------------------------------------------------- refusals: names and addresses

#[tokio::test]
async fn a_domain_resolving_to_a_private_address_is_refused_before_any_request() {
    let r = rig(&[
        ("private.example", &[IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7))]),
        (
            "mixed.example",
            &[LOCAL, IpAddr::V4(Ipv4Addr::new(192, 168, 1, 2))],
        ),
        (
            "mapped.example",
            &[IpAddr::V6(Ipv4Addr::new(172, 16, 0, 1).to_ipv6_mapped())],
        ),
        (
            "linklocal.example",
            &[IpAddr::V6("fe80::1".parse::<Ipv6Addr>().unwrap())],
        ),
    ])
    .await;
    for d in [
        "private.example",
        "mixed.example",
        "mapped.example",
        "linklocal.example",
    ] {
        let e = r.fetcher.fetch(d).await.unwrap_err();
        assert!(matches!(e, IconError::Forbidden { .. }), "{d}: {e:?}");
        assert!(e.is_refusal());
    }
    assert!(r.site.seen().is_empty(), "nothing was requested");
    // A name that does not resolve is a plain failure, not a refusal.
    let e = r.fetcher.fetch("nowhere.example").await.unwrap_err();
    assert!(matches!(e, IconError::Resolve { .. }), "{e:?}");
    assert!(!e.is_refusal());
}

#[tokio::test]
async fn loopback_is_refused_without_the_test_switch() {
    let r = rig_with(&[(FW, &[LOCAL])], |c| c.loopback_http_port = None).await;
    r.site.route(FW, "/", html("<head></head>"));
    let e = r.fetcher.fetch(FW).await.unwrap_err();
    assert!(matches!(e, IconError::Forbidden { .. }), "{e:?}");
    assert!(r.site.seen().is_empty());
}

#[tokio::test]
async fn names_that_are_not_public_are_refused_without_a_lookup() {
    let r = rig(&[]).await;
    for d in [
        "localhost",
        "intranet",
        "printer.local",
        "db.internal",
        "127.0.0.1",
        "[::1]",
        "fernway.example/x",
        "user@fernway.example",
        "-bad.example",
        "a..example",
    ] {
        let e = r.fetcher.fetch(d).await.unwrap_err();
        assert_eq!(e, IconError::BadDomain, "{d}");
        assert!(e.is_refusal());
    }
    assert!(r.dns.asked.lock().unwrap().is_empty());
}

#[test]
fn the_address_table() {
    let v4 = |s: &str| IpAddr::V4(s.parse().unwrap());
    let v6 = |s: &str| IpAddr::V6(s.parse().unwrap());
    for refused in [
        v4("0.0.0.0"),
        v4("0.1.2.3"),
        v4("10.1.2.3"),
        v4("127.0.0.1"),
        v4("127.255.0.9"),
        v4("100.64.0.1"),
        v4("100.127.255.254"),
        v4("169.254.169.254"),
        v4("172.16.0.1"),
        v4("172.31.255.255"),
        v4("192.168.0.1"),
        v4("192.0.0.8"),
        v4("192.0.2.1"),
        v4("198.18.0.1"),
        v4("198.51.100.1"),
        v4("203.0.113.1"),
        v4("224.0.0.1"),
        v4("239.255.255.250"),
        v4("240.0.0.1"),
        v4("255.255.255.255"),
        v6("::"),
        v6("::1"),
        v6("fe80::1"),
        v6("febf::1"),
        v6("fec0::1"),
        v6("fc00::1"),
        v6("fd12:3456::1"),
        v6("ff02::1"),
        v6("2001:db8::1"),
        v6("2001::1"),
        v6("::ffff:127.0.0.1"),
        v6("::ffff:10.0.0.1"),
        v6("::ffff:169.254.1.1"),
        v6("::ffff:100.64.1.1"),
        v6("::127.0.0.1"),
        v6("64:ff9b::a00:1"),
        v6("2002:c0a8:101::1"),
        v6("100::1"),
    ] {
        assert!(!is_public_ip(refused), "{refused} should be refused");
    }
    for public in [
        v4("1.1.1.1"),
        v4("8.8.8.8"),
        v4("100.63.255.255"),
        v4("100.128.0.1"),
        v4("172.15.255.255"),
        v4("172.32.0.1"),
        v4("192.169.0.1"),
        v4("223.255.255.254"),
        v6("2606:4700::1111"),
        v6("2a00:1450:4001::1"),
        v6("::ffff:8.8.8.8"),
        v6("64:ff9b::808:808"),
    ] {
        assert!(is_public_ip(public), "{public} should be allowed");
    }
}

#[test]
fn the_name_table() {
    for ok in [
        "fernway.example",
        "www.fernway.example",
        "a-b.co",
        "xn--bcher-kva.example",
        "x.xn--p1ai",
        "datadoghq.com",
        "linear.app",
    ] {
        assert!(is_public_domain(ok), "{ok}");
    }
    for bad in [
        "",
        "example",
        "localhost",
        "a.localhost",
        "printer.local",
        "db.internal",
        "nas.lan",
        "x.home.arpa",
        "1.2.3.4",
        "10.0.0.1",
        "fernway.example.",
        "Fernway.Example",
        "fern_way.example",
        "-x.example",
        "x-.example",
        "a..b",
        "a.b c",
        "x.onion",
        "x.c",
        &format!("{}.example", "a".repeat(64)),
    ] {
        assert!(!is_public_domain(bad), "{bad:?}");
    }
    assert!(on_domain("fernway.example", "fernway.example"));
    assert!(on_domain("cdn.fernway.example", "fernway.example"));
    assert!(on_domain("CDN.Fernway.Example", "fernway.example"));
    assert!(!on_domain("evilfernway.example", "fernway.example"));
    assert!(!on_domain(
        "fernway.example.evil.example",
        "fernway.example"
    ));
    assert!(!on_domain("example", "fernway.example"));
    // Conservative: a parent of the configured domain is not "the same".
    assert!(!on_domain("fernway.example", "www.fernway.example"));
}

// ---------------------------------------------------------------- refusals: redirects

#[tokio::test]
async fn an_off_site_redirect_is_refused_and_never_followed() {
    let r = rig(&[(FW, &[LOCAL]), ("evil.example", &[LOCAL])]).await;
    r.site.route(FW, "/", redirect(&r.url("evil.example", "/")));
    r.site.route("evil.example", "/", html("<head></head>"));
    r.site
        .route(FW, "/favicon.ico", ok("image/x-icon", ico(32, 32)));
    let e = r.fetcher.fetch(FW).await.unwrap_err();
    assert!(matches!(e, IconError::OffSite { .. }), "{e:?}");
    assert!(e.is_refusal());
    assert_eq!(r.site.seen(), [format!("{FW} /")]);
    assert!(
        !r.dns
            .asked
            .lock()
            .unwrap()
            .contains(&"evil.example".to_string()),
        "the off-site name is never even resolved"
    );
}

#[tokio::test]
async fn a_redirect_to_a_look_alike_or_an_ip_is_refused() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    for to in [
        r.url("fernway.example.evil.example", "/"),
        r.url("evilfernway.example", "/"),
        format!("http://127.0.0.1:{}/", r.port),
        format!("https://{FW}/"),
        format!("http://{FW}:1/"),
        format!("http://user:pw@{FW}:{}/", r.port),
    ] {
        r.site.route(FW, "/", redirect(&to));
        let e = r.fetcher.fetch(FW).await.unwrap_err();
        assert!(
            matches!(
                e,
                IconError::OffSite { .. } | IconError::Scheme | IconError::NoIcon(_)
            ),
            "{to}: {e:?}"
        );
    }
    assert!(r.site.seen().iter().all(|s| s.starts_with(FW)));
}

#[tokio::test]
async fn a_third_redirect_is_refused() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    r.site.route(FW, "/", redirect("/a"));
    r.site.route(FW, "/a", redirect("/b"));
    r.site.route(FW, "/b", redirect("/c"));
    r.site.route(
        FW,
        "/c",
        html(r#"<head><link rel=apple-touch-icon href=/t.png></head>"#),
    );
    r.site.route(FW, "/t.png", ok("image/png", png(180, 180)));
    let e = r.fetcher.fetch(FW).await.unwrap_err();
    assert!(matches!(e, IconError::NoIcon(_)), "{e:?}");
    let seen = r.site.seen();
    assert!(!seen.contains(&format!("{FW} /c")), "{seen:?}");
    assert!(!seen.contains(&format!("{FW} /t.png")), "{seen:?}");
    // The page failed, so only the fixed paths were tried after it.
    assert_eq!(
        seen,
        [
            format!("{FW} /"),
            format!("{FW} /a"),
            format!("{FW} /b"),
            format!("{FW} /apple-touch-icon.png"),
            format!("{FW} /favicon.ico"),
        ]
    );
}

#[tokio::test]
async fn a_redirect_into_a_private_subdomain_is_refused() {
    let r = rig(&[
        (FW, &[LOCAL]),
        (
            "intra.fernway.example",
            &[IpAddr::V4(Ipv4Addr::new(10, 1, 1, 1))],
        ),
    ])
    .await;
    r.site
        .route(FW, "/", redirect(&r.url("intra.fernway.example", "/")));
    let e = r.fetcher.fetch(FW).await.unwrap_err();
    assert!(matches!(e, IconError::Forbidden { .. }), "{e:?}");
    assert_eq!(r.site.seen(), [format!("{FW} /")]);
}

// ---------------------------------------------------------------- refusals: sizes

#[tokio::test]
async fn an_oversize_page_is_cut_at_256_kb() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    // The icon link sits past the cap: it is never read.
    let mut page = String::from("<html><head><title>x</title>");
    page.push_str(&"<meta name=x content=y>".repeat(300 * 1024 / 23));
    page.push_str(r#"<link rel="apple-touch-icon" href="/late.png"></head>"#);
    r.site.route(FW, "/", html(&page));
    r.site
        .route(FW, "/late.png", ok("image/png", png(180, 180)));
    r.site
        .route(FW, "/favicon.ico", ok("image/x-icon", ico(32, 32)));
    let icon = r.fetcher.fetch(FW).await.unwrap();
    assert_eq!(icon.url, r.url(FW, "/favicon.ico"));
    assert!(!r.site.seen().contains(&format!("{FW} /late.png")));
}

#[tokio::test]
async fn an_endless_page_is_not_downloaded() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    r.site.route(
        FW,
        "/",
        Reply {
            status: 200,
            content_type: Some("text/html".into()),
            location: None,
            body: Body::Stream {
                n: 200 * 1024 * 1024,
                filler: b' ',
            },
            length: false,
        },
    );
    r.site
        .route(FW, "/favicon.ico", ok("image/x-icon", ico(32, 32)));
    let start = Instant::now();
    r.fetcher.fetch(FW).await.unwrap();
    assert!(start.elapsed() < Duration::from_secs(8));
    // Socket buffers let some more through, but nowhere near the 200 MB on offer.
    let sent = r.site.sent.load(Ordering::SeqCst);
    assert!(sent < 32 * 1024 * 1024, "{sent} bytes sent");
}

#[tokio::test]
async fn an_oversize_icon_is_refused_with_or_without_a_length() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    r.site.route(
        FW,
        "/",
        html(r#"<head><link rel="apple-touch-icon" href="/big.png"></head>"#),
    );
    let mut big = png(64, 64);
    big.resize(600 * 1024, 0);
    r.site.route(FW, "/big.png", ok("image/png", big.clone()));
    r.site.route(
        FW,
        "/apple-touch-icon.png",
        Reply {
            length: false,
            ..ok("image/png", big.clone())
        },
    );
    r.site.route(
        FW,
        "/favicon.ico",
        Reply {
            length: false,
            ..ok("image/x-icon", big)
        },
    );
    let e = r.fetcher.fetch(FW).await.unwrap_err();
    assert!(
        matches!(&e, IconError::NoIcon(m) if m.contains("larger than 524288")),
        "{e:?}"
    );
    assert_eq!(r.site.seen().len(), 4, "each tried once");
}

// ---------------------------------------------------------------- refusals: types and bytes

#[tokio::test]
async fn wrong_magic_bytes_are_refused() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    r.site.route(
        FW,
        "/",
        html(
            r#"<head><link rel="apple-touch-icon" href="/a.png">
               <link rel="icon" type="image/png" href="/b.png"></head>"#,
        ),
    );
    // Says PNG, is JPEG.
    r.site.route(FW, "/a.png", ok("image/png", jpeg(32, 32)));
    // Says PNG, is nothing.
    r.site
        .route(FW, "/b.png", ok("image/png", b"GIF89a.....".to_vec()));
    // Says nothing useful.
    r.site.route(
        FW,
        "/apple-touch-icon.png",
        ok("application/octet-stream", png(32, 32)),
    );
    // Says ICO, is PNG.
    r.site
        .route(FW, "/favicon.ico", ok("image/x-icon", png(32, 32)));
    let e = r.fetcher.fetch(FW).await.unwrap_err();
    assert!(matches!(e, IconError::NoIcon(_)), "{e:?}");
    assert_eq!(r.site.seen().len(), 5, "each candidate was tried once");

    assert_eq!(
        check_type(Some("image/png"), &jpeg(8, 8)),
        Err(IconError::Mismatch)
    );
    assert_eq!(
        check_type(Some("image/png"), b"GIF89a"),
        Err(IconError::NotAnImage)
    );
    assert_eq!(check_type(None, &png(8, 8)), Err(IconError::Mismatch));
    assert_eq!(
        check_type(Some("image/png; charset=binary"), &png(8, 8)),
        Ok(IconFormat::Png)
    );
    assert_eq!(
        check_type(Some("image/vnd.microsoft.icon"), &ico(8, 8)),
        Ok(IconFormat::Ico)
    );
    assert_eq!(
        check_type(Some("IMAGE/JPEG"), &jpeg(8, 8)),
        Ok(IconFormat::Jpeg)
    );
}

#[tokio::test]
async fn svg_is_refused() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
    r.site.route(
        FW,
        "/",
        html(
            r#"<head><link rel="icon" type="image/svg+xml" href="/i.svg">
               <link rel="icon" href="/j.svg"></head>"#,
        ),
    );
    r.site
        .route(FW, "/i.svg", ok("image/svg+xml", svg.to_vec()));
    r.site
        .route(FW, "/apple-touch-icon.png", ok("image/png", svg.to_vec()));
    r.site
        .route(FW, "/favicon.ico", ok("image/svg+xml", svg.to_vec()));
    let e = r.fetcher.fetch(FW).await.unwrap_err();
    assert!(
        matches!(&e, IconError::NoIcon(m) if m.contains("SVG")),
        "{e:?}"
    );
    let seen = r.site.seen();
    assert!(
        !seen.contains(&format!("{FW} /i.svg")),
        "SVG links are never fetched"
    );
    assert_eq!(check_type(Some("image/svg+xml"), svg), Err(IconError::Svg));
    assert_eq!(check_type(Some("image/png"), svg), Err(IconError::Svg));
    assert_eq!(
        check_type(
            Some("image/x-icon"),
            b"\xef\xbb\xbf  <?xml version='1.0'?><svg/>"
        ),
        Err(IconError::Svg)
    );
}

#[tokio::test]
async fn a_decompression_bomb_is_refused_before_decoding() {
    let r = rig(&[(FW, &[LOCAL])]).await;
    r.site.route(
        FW,
        "/",
        html(r#"<head><link rel="apple-touch-icon" href="/bomb.png"></head>"#),
    );
    r.site
        .route(FW, "/bomb.png", ok("image/png", bomb_png(100_000, 100_000)));
    r.site.route(
        FW,
        "/apple-touch-icon.png",
        ok("image/png", png(2000, 2000)),
    );
    r.site.route(
        FW,
        "/favicon.ico",
        ok("image/x-icon", ico_wrapping(&bomb_png(60_000, 60_000))),
    );
    let e = r.fetcher.fetch(FW).await.unwrap_err();
    assert!(matches!(e, IconError::NoIcon(_)), "{e:?}");

    // Directly: the declared size is refused before any pixel is decoded.
    assert_eq!(
        normalize(&bomb_png(100_000, 100_000), IconFormat::Png, 1024),
        Err(IconError::Dimensions {
            w: 100_000,
            h: 100_000
        })
    );
    assert_eq!(
        normalize(&png(2000, 2000), IconFormat::Png, 1024),
        Err(IconError::Dimensions { w: 2000, h: 2000 })
    );
    assert_eq!(
        normalize(&bomb_png(0, 10), IconFormat::Png, 1024),
        Err(IconError::Dimensions { w: 0, h: 10 })
    );
    // Inside an ICO the decoder's own limits stop it.
    assert!(
        normalize(
            &ico_wrapping(&bomb_png(60_000, 60_000)),
            IconFormat::Ico,
            1024
        )
        .is_err()
    );
    assert!(normalize(&ico_wrapping(&png(2000, 2000)), IconFormat::Ico, 1024).is_err());
    // At the limit is fine.
    let (out, w, h) = normalize(&png(1024, 512), IconFormat::Png, 1024).unwrap();
    assert_eq!((w, h), (1024, 512));
    assert_eq!(decoded(&out).width(), 96);
    // A truncated file is a decode error, not a panic.
    let mut cut = png(64, 64);
    cut.truncate(cut.len() / 2);
    assert!(matches!(
        normalize(&cut, IconFormat::Png, 1024),
        Err(IconError::Decode(_))
    ));
}

// ---------------------------------------------------------------- candidates and hostile HTML

#[tokio::test]
async fn an_icon_link_off_the_domain_is_skipped() {
    let r = rig(&[(FW, &[LOCAL]), ("cdn.other.example", &[LOCAL])]).await;
    let cdn = r.url("cdn.other.example", "/i.png");
    r.site.route(
        FW,
        "/",
        html(&format!(
            r#"<head><link rel="apple-touch-icon" href="{cdn}">
               <link rel="icon" type="image/png" href="//cdn.other.example:{}/j.png">
               <link rel="icon" type="image/png" href="https://static.fernway.example/k.png">
            </head>"#,
            r.port
        )),
    );
    r.site.route(
        "cdn.other.example",
        "/i.png",
        ok("image/png", png(180, 180)),
    );
    r.site
        .route(FW, "/favicon.ico", ok("image/x-icon", ico(32, 32)));
    let icon = r.fetcher.fetch(FW).await.unwrap();
    assert_eq!(icon.url, r.url(FW, "/favicon.ico"));
    assert!(r.site.seen().iter().all(|s| s.starts_with(FW)));
    assert!(
        !r.dns
            .asked
            .lock()
            .unwrap()
            .contains(&"cdn.other.example".to_string())
    );
}

#[tokio::test]
async fn an_icon_that_redirects_off_the_domain_is_skipped() {
    let r = rig(&[(FW, &[LOCAL]), ("evil.example", &[LOCAL])]).await;
    r.site.route(
        FW,
        "/",
        html(r#"<head><link rel="apple-touch-icon" href="/t.png"></head>"#),
    );
    r.site
        .route(FW, "/t.png", redirect(&r.url("evil.example", "/t.png")));
    r.site
        .route("evil.example", "/t.png", ok("image/png", png(180, 180)));
    r.site
        .route(FW, "/favicon.ico", ok("image/x-icon", ico(32, 32)));
    let icon = r.fetcher.fetch(FW).await.unwrap();
    assert_eq!(icon.url, r.url(FW, "/favicon.ico"));
    assert!(r.site.seen().iter().all(|s| s.starts_with(FW)));
}

fn page() -> Url {
    Url::parse("https://fernway.example/careers/").unwrap()
}

fn cands(html: &str) -> Vec<String> {
    icon_candidates(html, &page(), "fernway.example")
        .into_iter()
        .map(|u| u.to_string())
        .collect()
}

const FIXED: [&str; 2] = [
    "https://fernway.example/apple-touch-icon.png",
    "https://fernway.example/favicon.ico",
];

#[test]
fn hostile_markup_yields_only_safe_candidates() {
    let hostile = r#"<!doctype html>
<HTML><HEAD>
<!-- <link rel="apple-touch-icon" href="/in-comment.png"> -->
<script>document.write('<link rel="apple-touch-icon" href="/from-script.png">')</script>
<script type="text/template"><link rel=icon type=image/png href=/script2.png></script>
<style>/* <link rel=icon href=/style.png> */</style>
<template><link rel="apple-touch-icon" href="/template.png"></template>
<title><link rel="apple-touch-icon" href="/title.png"></title>
<base href="https://evil.example/">
<link rel="apple-touch-icon" href="javascript:alert(1)">
<link rel="apple-touch-icon" href="data:image/png;base64,iVBORw0KGgo=">
<link rel="apple-touch-icon" href="file:///C:/Windows/win.ini">
<link rel="apple-touch-icon" href="http://fernway.example/plain.png">
<link rel="apple-touch-icon" href="https://fernway.example:8443/port.png">
<link rel="apple-touch-icon" href="https://user:pw@fernway.example/cred.png">
<link rel="apple-touch-icon" href="https://evil.example/x.png">
<link rel="apple-touch-icon" href="//evil.example/y.png">
<link rel="apple-touch-icon" href="https://fernway.example.evil.example/z.png">
<link rel="apple-touch-icon" href="https://127.0.0.1/ip.png">
<link rel="apple-touch-icon" href="/good-touch.png?a=1&amp;b=2" sizes="180x180">
<LINK REL="Shortcut Icon" TYPE="image/png" HREF="/up.png" SIZES="64x64">
<link rel=icon type=image/png href=/unquoted.png sizes=32x32>
<link rel="icon" type="image/png" href="/too-big.png" sizes="1024x1024">
<link rel="icon" href="/vector.svg">
<link rel="icon" type="image/x-icon" href="/not-png.ico">
<link rel="icon" href="/first.png" href="/second.png" rel="stylesheet">
<link rel="stylesheet" href="/style.css">
</head>
<body><link rel="apple-touch-icon" href="/in-body.png"></body></HTML>"#;
    let got = cands(hostile);
    assert_eq!(
        got,
        [
            "https://fernway.example/good-touch.png?a=1&b=2",
            "https://fernway.example/up.png",
            "https://fernway.example/unquoted.png",
            "https://fernway.example/first.png",
            FIXED[0],
            FIXED[1],
        ]
    );
}

#[test]
fn pathological_pages_do_not_break_the_reader() {
    // Unterminated comment, script, tag; enormous attributes; many tags; bad UTF-8 handled by
    // the caller's lossy decoding; no head at all.
    for html in [
        String::new(),
        "<".into(),
        "<!--".into(),
        "<head><!-- never closed <link rel=icon type=image/png href=/x.png>".into(),
        "<head><script>".into(),
        "<head><link".into(),
        "<head><link rel=\"icon".into(),
        "<head><link rel=\"icon\" href='/unterminated.png
</head><body>"
            .into(),
        format!(
            "<head><link rel=icon type=image/png href=/a.png {}>",
            "x".repeat(100_000)
        ),
        format!(
            "<head>{}</head>",
            "<link rel=icon type=image/png href=/n.png>".repeat(10_000)
        ),
        "<head><link rel=icon type=image/png href=\"/é😀.png\"></head>".into(),
        String::from_utf8_lossy(b"<head>\xff\xfe<link rel=icon type=image/png href=/l.png>")
            .into_owned(),
    ] {
        let got = cands(&html);
        assert!(got.len() <= 6, "{}", got.len());
        assert!(got.ends_with(&FIXED.map(String::from)), "{got:?}");
    }
    // A link past a huge attribute is skipped, not mis-read.
    let long = format!(
        "<head><link rel=icon type=image/png data-x=\"{}\" href=/late.png></head>",
        "y".repeat(20_000)
    );
    assert_eq!(cands(&long), FIXED);
}

#[test]
fn candidates_are_ordered_by_kind_then_size() {
    let got = cands(
        r#"<head>
        <link rel="icon" type="image/png" href="/nosize.png">
        <link rel="icon" type="image/png" sizes="16x16" href="/16.png">
        <link rel="icon" type="image/png" sizes="96x96 512x512" href="/512.png">
        <link rel="apple-touch-icon" href="/touch-nosize.png">
        <link rel="apple-touch-icon-precomposed" sizes="152x152" href="/touch152.png">
        <link rel="apple-touch-icon" sizes="180x180" href="touch180.png">
        <link rel="apple-touch-icon" sizes="180x180" href="touch180.png">
        </head>"#,
    );
    assert_eq!(
        got,
        [
            "https://fernway.example/careers/touch180.png",
            "https://fernway.example/touch152.png",
            "https://fernway.example/touch-nosize.png",
            "https://fernway.example/512.png",
            "https://fernway.example/16.png",
            "https://fernway.example/nosize.png",
            FIXED[0],
            FIXED[1],
        ]
    );
}
