//! Launch, attach and clean shutdown of the dedicated Chrome (headless, temp profiles).
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::*;
use nv_browser::{Cdp, Chrome, ChromeLaunch, profile_processes};
use serde_json::json;

async fn processes(dir: std::path::PathBuf) -> Vec<u32> {
    tokio::task::spawn_blocking(move || profile_processes(&dir).unwrap())
        .await
        .unwrap()
}

/// The local addresses a port is listening on (from `lsof`; Unix, the macOS port): the NAME
/// column before `(LISTEN)`, `127.0.0.1:<port>` or `[::1]:<port>` with `-n`.
#[cfg(unix)]
fn listening_on(port: u16) -> Vec<String> {
    let out = std::process::Command::new("lsof")
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .skip(1)
        .filter_map(|l| l.split_whitespace().rev().nth(1).map(str::to_string))
        .filter(|addr| addr.ends_with(&format!(":{port}")))
        .collect()
}

/// The local addresses a port is listening on (from `netstat`).
#[cfg(windows)]
fn listening_on(port: u16) -> Vec<String> {
    let out = std::process::Command::new("netstat")
        .args(["-ano", "-p", "TCP"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let out6 = std::process::Command::new("netstat")
        .args(["-ano", "-p", "TCPv6"])
        .output()
        .unwrap();
    let text = text + &String::from_utf8_lossy(&out6.stdout);
    text.lines()
        .filter(|l| l.contains("LISTENING"))
        .filter_map(|l| l.split_whitespace().nth(1).map(str::to_string))
        .filter(|addr| addr.ends_with(&format!(":{port}")))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn launches_on_loopback_and_shuts_down_clean() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some(exe) = chrome_exe() else {
        return;
    };
    let mut guard = ProfileGuard::new();
    let opts = ChromeLaunch {
        exe,
        profile_dir: guard.path(),
        headless: true,
    };
    let chrome = Chrome::launch(&opts).await.unwrap();
    assert!(!chrome.attached());
    assert!(
        chrome
            .browser_ws
            .starts_with(&format!("ws://127.0.0.1:{}/devtools/browser/", chrome.port))
    );
    let (port, path) = Chrome::read_devtools_port(&guard.path()).unwrap();
    assert_eq!(port, chrome.port);
    assert!(chrome.browser_ws.ends_with(&path));

    {
        let addrs = listening_on(chrome.port);
        eprintln!("DevTools port {} listens on {addrs:?}", chrome.port);
        assert!(!addrs.is_empty());
        assert!(
            addrs
                .iter()
                .all(|a| a.starts_with("127.0.0.1:") || a.starts_with("[::1]:")),
            "{addrs:?}"
        );
    }

    let cdp = Cdp::connect(&chrome.browser_ws).await.unwrap();
    let v = cdp
        .call("Browser.getVersion", json!({}), None)
        .await
        .unwrap();
    assert!(v["product"].as_str().unwrap().contains("Chrome"), "{v}");
    // A DevTools error maps to a typed error.
    match cdp.call("No.suchMethod", json!({}), None).await {
        Err(nv_browser::BrowserError::Cdp { code, .. }) => assert_eq!(code, -32601),
        other => panic!("{other:?}"),
    }
    cdp.close();

    assert!(!processes(guard.path()).await.is_empty());
    chrome.shutdown().await.unwrap();
    assert!(
        processes(guard.path()).await.is_empty(),
        "processes left behind"
    );
    guard.disarm();
}

#[tokio::test(flavor = "multi_thread")]
async fn attaches_to_the_chrome_already_on_the_profile() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some(exe) = chrome_exe() else {
        return;
    };
    let mut guard = ProfileGuard::new();
    // NV_BROWSER_HEADED=1: the running browser is a headed (off-screen) window instead.
    let headed = std::env::var("NV_BROWSER_HEADED").is_ok_and(|v| v == "1");
    let opts = ChromeLaunch {
        exe,
        profile_dir: guard.path(),
        headless: !headed,
    };
    let first = if headed {
        let extra = ["--window-position=-32000,-32000".to_string()];
        Chrome::launch_with_args(&opts, &extra).await.unwrap()
    } else {
        Chrome::launch(&opts).await.unwrap()
    };
    let pid = first.browser_pid();
    let second = Chrome::launch(&opts).await.unwrap();
    assert!(second.attached());
    assert_eq!(second.port, first.port);
    assert_eq!(second.browser_ws, first.browser_ws);
    assert_eq!(second.browser_pid(), pid);
    // The hand-off launcher did not open anything: still one page.
    let cdp = Cdp::connect(&second.browser_ws).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let t = cdp
        .call("Target.getTargets", json!({}), None)
        .await
        .unwrap();
    let pages = t["targetInfos"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["type"] == "page")
        .count();
    assert_eq!(pages, 1);
    cdp.close();

    second.shutdown().await.unwrap();
    assert!(processes(guard.path()).await.is_empty());
    // The first handle's shutdown finds nothing left to do.
    first.shutdown().await.unwrap();
    guard.disarm();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_port_file_does_not_confuse_launch() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some(exe) = chrome_exe() else {
        return;
    };
    let mut guard = ProfileGuard::new();
    std::fs::write(
        guard.path().join("DevToolsActivePort"),
        "1\n/devtools/browser/stale\n",
    )
    .unwrap();
    let chrome = Chrome::launch(&ChromeLaunch {
        exe,
        profile_dir: guard.path(),
        headless: true,
    })
    .await
    .unwrap();
    assert!(!chrome.attached());
    assert_ne!(chrome.port, 1);
    chrome.shutdown().await.unwrap();
    assert!(processes(guard.path()).await.is_empty());
    guard.disarm();
}
