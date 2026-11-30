//! Shared test harness: a loopback server for `desktop/fixtures/forms/` that records every
//! non-GET request, and a headless Chrome on a temp profile that is always cleaned up.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc;
use nv_browser::{BrowserEvent, ChromeBrowser, ChromeLaunch, find_chrome, kill_profile_processes};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// At most this many Chromes per test binary at once.
pub static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

#[derive(Debug, Clone)]
pub struct Posted {
    pub method: String,
    pub path: String,
    pub content_type: String,
    pub body: Vec<u8>,
}

pub struct Server {
    pub addr: SocketAddr,
    posts: Arc<Mutex<Vec<Posted>>>,
    /// Pages a test adds (`/pages/<name>`).
    pages: Pages,
    task: tokio::task::JoinHandle<()>,
}

type Pages = Arc<Mutex<std::collections::HashMap<String, String>>>;

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/forms")
}

impl Server {
    pub async fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let posts = Arc::new(Mutex::new(Vec::new()));
        let pages: Pages = Arc::new(Mutex::new(std::collections::HashMap::new()));
        let p = posts.clone();
        let pg = pages.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else {
                    break;
                };
                let p = p.clone();
                let pg = pg.clone();
                tokio::spawn(async move {
                    let _ = serve(sock, p, pg).await;
                });
            }
        });
        Server {
            addr,
            posts,
            pages,
            task,
        }
    }

    /// Serve `html` at `/pages/<name>`; returns its URL on `127.0.0.1`.
    pub fn add_page(&self, name: &str, html: &str) -> String {
        self.pages
            .lock()
            .unwrap()
            .insert(name.to_string(), html.to_string());
        self.url(&format!("/pages/{name}"))
    }

    /// The same server under another host name (`localhost`): another site to the browser.
    pub fn other_site(&self, path: &str) -> String {
        format!("http://localhost:{}{}", self.addr.port(), path)
    }

    /// `/redirect?to=<url>`: a 302 to `to` (an open redirect on this site).
    pub fn redirect_to(&self, to: &str) -> String {
        let enc: String = url::form_urlencoded::byte_serialize(to.as_bytes()).collect();
        self.url(&format!("/redirect?to={enc}"))
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    pub fn form(&self, file: &str) -> String {
        self.url(&format!("/forms/{file}"))
    }

    pub fn posts(&self) -> Vec<Posted> {
        self.posts.lock().unwrap().clone()
    }

    /// Wait until at least `n` requests were recorded (or the timeout passes).
    pub async fn wait_posts(&self, n: usize, timeout: Duration) -> Vec<Posted> {
        let start = std::time::Instant::now();
        loop {
            let p = self.posts();
            if p.len() >= n || start.elapsed() > timeout {
                return p;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

async fn serve(
    mut sock: TcpStream,
    posts: Arc<Mutex<Vec<Posted>>>,
    pages: Pages,
) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 1 << 20 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let path = first.next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    let mut content_type = String::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("content-type") {
                content_type = v.trim().to_string();
            }
        }
    }
    let mut body = buf[head_end..].to_vec();
    while body.len() < content_length {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }

    let (status, ctype, bytes): (&str, &str, Vec<u8>) = if method == "GET" || method == "HEAD" {
        let rel = path.split('?').next().unwrap_or("");
        // `/status/401`, `/status/403`: a JSON answer with that status (a stale session).
        if let Some(code) = rel.strip_prefix("/status/") {
            let status = match code {
                "401" => "401 Unauthorized",
                "403" => "403 Forbidden",
                _ => "200 OK",
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            );
            sock.write_all(resp.as_bytes()).await?;
            sock.shutdown().await?;
            return Ok(());
        }
        if rel == "/redirect" {
            let to = path
                .split_once('?')
                .map(|(_, q)| q)
                .and_then(|q| {
                    url::form_urlencoded::parse(q.as_bytes())
                        .find(|(k, _)| k == "to")
                        .map(|(_, v)| v.into_owned())
                })
                .unwrap_or_else(|| "/".into());
            let resp = format!(
                "HTTP/1.1 302 Found
Location: {to}
Content-Length: 0
Connection: close

"
            );
            sock.write_all(resp.as_bytes()).await?;
            sock.shutdown().await?;
            return Ok(());
        }
        let page = rel
            .strip_prefix("/pages/")
            .and_then(|n| pages.lock().unwrap().get(n).cloned());
        if let Some(html) = page {
            let resp = format!(
                "HTTP/1.1 200 OK
Content-Type: text/html; charset=utf-8
Content-Length: {}
Cache-Control: no-store
Connection: close

",
                html.len()
            );
            sock.write_all(resp.as_bytes()).await?;
            if method != "HEAD" {
                sock.write_all(html.as_bytes()).await?;
            }
            sock.shutdown().await?;
            return Ok(());
        }
        match rel.strip_prefix("/forms/") {
            Some(name) if !name.contains("..") && !name.contains('/') && !name.contains('\\') => {
                match std::fs::read(fixtures_dir().join(name)) {
                    Ok(b) => ("200 OK", "text/html; charset=utf-8", b),
                    Err(_) => ("404 Not Found", "text/plain", b"not found".to_vec()),
                }
            }
            _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
        }
    } else {
        posts.lock().unwrap().push(Posted {
            method: method.clone(),
            path: path.clone(),
            content_type,
            body,
        });
        (
            "200 OK",
            "text/html; charset=utf-8",
            b"<!doctype html><title>Received</title><h1>Application received</h1>".to_vec(),
        )
    };
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    sock.write_all(resp.as_bytes()).await?;
    if method != "HEAD" {
        sock.write_all(&bytes).await?;
    }
    sock.shutdown().await?;
    Ok(())
}

/// Kills whatever is still running on the temp profile if the test did not shut down cleanly
/// (a panic), then removes the profile.
pub struct ProfileGuard {
    dir: Option<tempfile::TempDir>,
    armed: bool,
}

impl ProfileGuard {
    pub fn new() -> ProfileGuard {
        let dir = tempfile::Builder::new()
            .prefix("nv-browser-test-")
            .tempdir()
            .unwrap();
        ProfileGuard {
            dir: Some(dir),
            armed: true,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.as_ref().unwrap().path().to_path_buf()
    }

    pub fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ProfileGuard {
    fn drop(&mut self) {
        if self.armed
            && let Some(d) = &self.dir
        {
            let _ = kill_profile_processes(d.path());
        }
        if let Some(d) = self.dir.take() {
            // Chrome may hold files for a moment after exit.
            let path = d.path().to_path_buf();
            if d.close().is_err() {
                std::thread::sleep(Duration::from_millis(500));
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
}

pub fn chrome_exe() -> Option<PathBuf> {
    match find_chrome() {
        Ok(p) => Some(p),
        Err(_) => {
            eprintln!("SKIPPED: Chrome was not found on this machine");
            None
        }
    }
}

/// A headless Chrome on a fresh temp profile, or `None` (test skipped) without Chrome.
///
/// `NV_BROWSER_HEADED=1` runs a headed window instead, placed off-screen, to compare headed and
/// headless behaviour by hand. The default (and CI) is headless.
pub async fn browser() -> Option<(ChromeBrowser, ProfileGuard)> {
    let exe = chrome_exe()?;
    let guard = ProfileGuard::new();
    let headed = std::env::var("NV_BROWSER_HEADED").is_ok_and(|v| v == "1");
    let opts = ChromeLaunch {
        exe,
        profile_dir: guard.path(),
        headless: !headed,
    };
    let b = if headed {
        let extra = ["--window-position=-32000,-32000", "--window-size=1280,900"].map(String::from);
        let chrome = nv_browser::Chrome::launch_with_args(&opts, &extra)
            .await
            .unwrap();
        ChromeBrowser::from_chrome(chrome).await.unwrap()
    } else {
        ChromeBrowser::start(opts).await.unwrap()
    };
    Some((b, guard))
}

pub async fn finish(b: ChromeBrowser, mut guard: ProfileGuard) {
    let dir = guard.path();
    b.shutdown().await.unwrap();
    let left = tokio::task::spawn_blocking(move || nv_browser::profile_processes(&dir).unwrap())
        .await
        .unwrap();
    assert!(left.is_empty(), "processes left on the profile: {left:?}");
    guard.disarm();
}

/// The next event matching `pred`, within `timeout`.
pub async fn next_event(
    rx: &mut mpsc::UnboundedReceiver<BrowserEvent>,
    timeout: Duration,
    pred: impl Fn(&BrowserEvent) -> bool,
) -> Option<BrowserEvent> {
    tokio::time::timeout(timeout, async {
        while let Some(e) = rx.next().await {
            if pred(&e) {
                return Some(e);
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

/// Drop every event already queued.
pub fn drain(rx: &mut mpsc::UnboundedReceiver<BrowserEvent>) {
    while rx.try_recv().is_ok() {}
}

/// Round 8: attach `pdf` (a file in `dir`, the test's own folder) to the file input named
/// `name`, through the one upload entry point.
pub async fn attach(
    b: &nv_browser::ChromeBrowser,
    tab: &nv_browser::TabId,
    name: &str,
    pdf: &Path,
    dir: &Path,
) {
    use nv_browser::Browser;
    let o = b.read_form(tab).await.unwrap();
    let f = o
        .fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no file input `{name}` in\n{}", o.to_text()));
    let file = nv_browser::PreparedFile::checked(pdf, &[dir.to_path_buf()]).unwrap();
    b.upload(tab, &f.field_ref, file).await.unwrap();
}

/// A small fictional PDF to upload.
pub fn sample_pdf(dir: &Path) -> PathBuf {
    let p = dir.join("juno-marsh-resume.pdf");
    std::fs::write(
        &p,
        b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[]/Count 0>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n",
    )
    .unwrap();
    p
}
