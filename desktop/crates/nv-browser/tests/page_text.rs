//! `page_text`, `tab_for` and loopback-only mode against local pages (headless). Nothing here
//! leaves the machine: the "other host" is a second loopback address.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use nv_browser::{Browser, ChromeBrowser, ChromeLaunch, LOOPBACK_ONLY_ARGS};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A server on `ip` that answers every request with an empty page and counts connections.
async fn counting_server(ip: &str) -> Option<(String, Arc<AtomicUsize>)> {
    let listener = TcpListener::bind((ip, 0)).await.ok()?;
    let addr = listener.local_addr().ok()?;
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let h = h.clone();
            tokio::spawn(async move {
                // Read the request head before answering (closing first resets the socket).
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                h.fetch_add(1, Ordering::SeqCst);
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                let _ = sock.shutdown().await;
            });
        }
    });
    Some((format!("http://{addr}/x"), hits))
}

#[tokio::test(flavor = "multi_thread")]
async fn page_text_reads_headings_text_and_captcha() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-text", &server.form("greenhouse-classic.html"))
        .await
        .unwrap();
    assert_eq!(Browser::tab_for(&b, "app-text"), Some(tab.clone()));
    assert_eq!(Browser::tab_for(&b, "app-other"), None);

    let page = b.page_text(&tab).await.unwrap();
    assert!(
        page.url.ends_with("/forms/greenhouse-classic.html"),
        "{}",
        page.url
    );
    assert!(!page.title.is_empty());
    assert!(!page.captcha);

    // The page turns into a confirmation (as after a submit).
    b.eval(
        &tab,
        "document.title = 'Received'; document.body.innerHTML = '<h1>Application received</h1><p>Thank you for applying. Your application number: NV-20001.</p>'; true",
    )
    .await
    .unwrap();
    let page = b.page_text(&tab).await.unwrap();
    assert_eq!(page.title, "Received");
    assert_eq!(page.headings, vec!["Application received"]);
    assert!(page.text.contains("NV-20001"), "{}", page.text);

    // A visible challenge frame counts; Greenhouse's invisible reCAPTCHA does not.
    b.eval(
        &tab,
        "const f = document.createElement('iframe'); f.src = 'about:blank?size=invisible'; f.title = 'reCAPTCHA'; f.style.width = '300px'; f.style.height = '80px'; document.body.appendChild(f); true",
    )
    .await
    .unwrap();
    assert!(!b.page_text(&tab).await.unwrap().captcha);
    b.eval(
        &tab,
        "const g = document.createElement('iframe'); g.src = 'about:blank'; g.title = 'recaptcha challenge'; g.style.width = '300px'; g.style.height = '80px'; document.body.appendChild(g); true",
    )
    .await
    .unwrap();
    assert!(b.page_text(&tab).await.unwrap().captcha);
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn loopback_only_refuses_everything_off_127_0_0_1() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some(exe) = chrome_exe() else {
        return;
    };
    // 127.0.0.2 is this machine too, but not 127.0.0.1: it stands in for "another host".
    let Some((other, other_hits)) = counting_server("127.0.0.2").await else {
        eprintln!("SKIPPED: cannot bind 127.0.0.2");
        return;
    };
    let (allowed, allowed_hits) = counting_server("127.0.0.1").await.unwrap();
    let guard = ProfileGuard::new();
    let extra: Vec<String> = LOOPBACK_ONLY_ARGS.iter().map(|s| s.to_string()).collect();
    let b = ChromeBrowser::start_with_args(
        ChromeLaunch {
            exe,
            profile_dir: guard.path(),
            headless: true,
        },
        &extra,
    )
    .await
    .unwrap();
    b.set_loopback_only(true);
    assert!(b.loopback_only());

    // Opening a page off 127.0.0.1 is refused before anything loads.
    let err = b.open("app-x", &other).await.unwrap_err();
    assert!(err.to_string().contains("loopback-only"), "{err}");
    assert!(b.open("app-y", "https://example.com/").await.is_err());

    let server = Server::start().await;
    let tab = b.open("app-z", &server.form("generic.html")).await.unwrap();
    // A fetch, an image and a navigation from the page to the other address all fail; the
    // same fetch to 127.0.0.1 goes through.
    let script = |url: &str| {
        format!("fetch('{url}', {{ mode: 'no-cors' }}).then(() => 'sent', () => 'refused')")
    };
    let r = b.eval(&tab, &script(&other)).await.unwrap();
    assert_eq!(r.as_str(), Some("refused"));
    b.eval(
        &tab,
        &format!(
            "const i = new Image(); i.src = '{other}?img'; document.body.appendChild(i); true"
        ),
    )
    .await
    .unwrap();
    let r = b.eval(&tab, &script(&allowed)).await.unwrap();
    assert_eq!(r.as_str(), Some("sent"));
    b.eval(&tab, &format!("location.href = '{other}?nav'; true"))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(
        other_hits.load(Ordering::SeqCst),
        0,
        "nothing reached 127.0.0.2"
    );
    assert!(allowed_hits.load(Ordering::SeqCst) >= 1);
    let page = b.page_text(&tab).await.unwrap();
    assert!(page.url.starts_with("http://127.0.0.1:"), "{}", page.url);
    finish(b, guard).await;
}
