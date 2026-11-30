//! Takeover: screencast frames out, pointer and keys in; dialogs and navigation as events.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::*;
use nv_browser::{Browser, BrowserEvent, PageInput, PointerButton};

const WAIT: Duration = Duration::from_secs(8);

fn key(k: &str, down: bool) -> PageInput {
    PageInput::Key {
        key: k.into(),
        down,
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn screencast_and_input_drive_the_page() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let mut rx = b.subscribe();
    let url = server.form("lever.html");
    let tab = b.open("app-lever", &url).await.unwrap();
    match next_event(&mut rx, WAIT, |e| {
        matches!(e, BrowserEvent::Navigated { .. })
    })
    .await
    {
        Some(BrowserEvent::Navigated { url: u, tab: t }) => {
            assert_eq!(u, url);
            assert_eq!(t, tab);
        }
        other => panic!("expected Navigated, got {other:?}"),
    }

    b.start_screencast(&tab, 800, 600).await.unwrap();
    let mut frames = Vec::new();
    while frames.len() < 2 {
        // Something on the page has to change for a second frame.
        let _ = b
            .eval(&tab, "document.body.style.background = document.body.style.background ? '' : '#fafafa'; 1")
            .await;
        match next_event(&mut rx, WAIT, |e| matches!(e, BrowserEvent::Frame { .. })).await {
            Some(BrowserEvent::Frame {
                jpeg,
                width,
                height,
                frame_seq,
                tab: t,
            }) => {
                assert_eq!(t, tab);
                assert!(jpeg.starts_with(&[0xFF, 0xD8]), "not a JPEG");
                assert!(width > 0 && height > 0);
                frames.push(frame_seq);
            }
            other => panic!("expected a frame, got {other:?}"),
        }
    }
    assert!(frames[1] > frames[0], "frames are numbered in order");

    // Click into "Full name" at its centre (CSS pixels), then type.
    let rect = b
        .eval(
            &tab,
            "(() => { const e = document.querySelector('input[name=name]'); e.scrollIntoView({block: 'center'});\
               const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()",
        )
        .await
        .unwrap();
    let x = rect[0].as_f64().unwrap() as f32;
    let y = rect[1].as_f64().unwrap() as f32;
    b.eval(
        &tab,
        "document.addEventListener('mousedown', e => { window.__mods = [e.shiftKey, e.ctrlKey, e.altKey, e.metaKey]; }); 1",
    )
    .await
    .unwrap();
    b.input(
        &tab,
        PageInput::MouseMove {
            x,
            y,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        },
    )
    .await
    .unwrap();
    b.input(
        &tab,
        PageInput::MouseDown {
            x,
            y,
            button: PointerButton::Left,
            clicks: 1,
            shift: true,
            ctrl: false,
            alt: false,
            meta: false,
        },
    )
    .await
    .unwrap();
    b.input(
        &tab,
        PageInput::MouseUp {
            x,
            y,
            button: PointerButton::Left,
            shift: true,
            ctrl: false,
            alt: false,
            meta: false,
        },
    )
    .await
    .unwrap();
    // The modifier on the mouse event reached the page.
    assert_eq!(
        b.eval(&tab, "window.__mods").await.unwrap(),
        serde_json::json!([true, false, false, false])
    );
    b.input(
        &tab,
        PageInput::Text {
            text: "Juno Mars".into(),
        },
    )
    .await
    .unwrap();
    b.input(&tab, key("h", true)).await.unwrap();
    b.input(&tab, key("h", false)).await.unwrap();
    // Backspace then retype, and a shifted key.
    b.input(&tab, key("Backspace", true)).await.unwrap();
    b.input(&tab, key("Backspace", false)).await.unwrap();
    b.input(
        &tab,
        PageInput::Key {
            key: "H".into(),
            down: true,
            shift: true,
            ctrl: false,
            alt: false,
            meta: false,
        },
    )
    .await
    .unwrap();
    b.input(
        &tab,
        PageInput::Key {
            key: "H".into(),
            down: false,
            shift: true,
            ctrl: false,
            alt: false,
            meta: false,
        },
    )
    .await
    .unwrap();
    b.input(
        &tab,
        PageInput::Wheel {
            x,
            y,
            dx: 0.0,
            dy: 120.0,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        },
    )
    .await
    .unwrap();

    let o = b.read_form(&tab).await.unwrap();
    let name = o.fields.iter().find(|f| f.name == "name").unwrap();
    assert_eq!(name.value, "Juno MarsH");

    b.stop_screencast(&tab).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    drain(&mut rx);
    let _ = b
        .eval(&tab, "document.body.style.background = 'red'; 1")
        .await;
    assert!(
        next_event(&mut rx, Duration::from_millis(800), |e| matches!(
            e,
            BrowserEvent::Frame { .. }
        ))
        .await
        .is_none(),
        "frames after stop"
    );

    b.close(&tab).await.unwrap();
    assert!(matches!(
        next_event(&mut rx, WAIT, |e| matches!(
            e,
            BrowserEvent::TabClosed { .. }
        ))
        .await,
        Some(BrowserEvent::TabClosed { .. })
    ));
    assert!(b.read_form(&tab).await.is_err());
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dialogs_surface_as_events() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-gen", &server.form("generic.html"))
        .await
        .unwrap();
    let mut rx = b.subscribe();
    b.eval(
        &tab,
        "setTimeout(() => alert('Your session will expire soon'), 10); 1",
    )
    .await
    .unwrap();
    match next_event(&mut rx, WAIT, |e| matches!(e, BrowserEvent::Dialog { .. })).await {
        Some(BrowserEvent::Dialog { message, tab: t }) => {
            assert_eq!(message, "Your session will expire soon");
            assert_eq!(t, tab);
        }
        other => panic!("expected Dialog, got {other:?}"),
    }
    b.handle_dialog(&tab, true, None).await.unwrap();
    // A confirm, answered no.
    b.eval(
        &tab,
        "setTimeout(() => { window.__answer = confirm('Leave this page?'); }, 10); 1",
    )
    .await
    .unwrap();
    assert!(
        next_event(&mut rx, WAIT, |e| matches!(e, BrowserEvent::Dialog { .. }))
            .await
            .is_some()
    );
    b.handle_dialog(&tab, false, None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(b.eval(&tab, "window.__answer").await.unwrap(), false);
    // The page is responsive again.
    assert!(!b.read_form(&tab).await.unwrap().fields.is_empty());
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_tab_per_application() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let a = b.open("app-a", &server.form("generic.html")).await.unwrap();
    let c = b.open("app-c", &server.form("lever.html")).await.unwrap();
    assert_ne!(a, c);
    let a2 = b
        .open("app-a", &server.form("greenhouse-classic.html"))
        .await
        .unwrap();
    assert_eq!(a, a2, "an application keeps its tab");
    assert_eq!(b.tab_for("app-a"), Some(a.clone()));
    assert!(b.read_form(&a).await.unwrap().title.contains("Fernway"));
    assert!(b.read_form(&c).await.unwrap().title.contains("Quillmark"));
    assert!(b.open("app-x", "file:///C:/Windows/win.ini").await.is_err());
    finish(b, guard).await;
}
