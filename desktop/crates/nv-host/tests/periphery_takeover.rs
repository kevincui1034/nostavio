//! Tab takeover with a fake browser (nv_browser::FakeBrowser plus a screencast it can be told
//! to emit): one controller, `InUse` with the holder's name, frames and input for the
//! controller only, slow controllers drop frames, a dropped controller leaves automation paused
//! and control free, and a hand back resumes.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

mod periphery_util;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::BoxFuture;
use nv_browser::{
    Browser, BrowserEvent, FakeBrowser, FillReport, FillValue, FormOutline, PageInput, PageText,
    PointerButton, TabId,
};
use nv_core::wizard::{StepControl, StepField, StepFieldKind, StepOutline};
use nv_core::{AppStatus, Application, Need, NeedKind, Portal, PostingKey, Stage, Timestamp};
use nv_host::{BrowserChoice, HostConfig, Inject, RunningHost, start_with};
use nv_proto::*;
use periphery_util::*;
use serde_json::json;

/// FakeBrowser for forms, plus a screencast the test drives and a record of input.
struct CastBrowser {
    inner: FakeBrowser,
    subs: Mutex<Vec<mpsc::UnboundedSender<BrowserEvent>>>,
    inputs: Mutex<Vec<PageInput>>,
    casting: Mutex<Option<TabId>>,
    /// What the page's focus is on: a control a Space presses (`true`) or a text field.
    focus_control: Mutex<bool>,
    /// Step allowances armed `(window, requests)`, the zero-window disarm included.
    arms: Mutex<Vec<(Duration, u32)>>,
}

impl CastBrowser {
    fn new() -> CastBrowser {
        CastBrowser {
            inner: FakeBrowser::new(FormOutline::default()),
            subs: Mutex::new(Vec::new()),
            inputs: Mutex::new(Vec::new()),
            casting: Mutex::new(None),
            focus_control: Mutex::new(false),
            arms: Mutex::new(Vec::new()),
        }
    }

    /// The allowances armed with a window (the zero-window disarms left out).
    fn armed(&self) -> Vec<(Duration, u32)> {
        self.arms
            .lock()
            .unwrap()
            .iter()
            .copied()
            .filter(|(w, n)| !w.is_zero() && *n > 0)
            .collect()
    }

    fn frame(&self, tab: &TabId, seq: u64, size: usize) {
        let e = BrowserEvent::Frame {
            tab: tab.clone(),
            jpeg: vec![(seq % 251) as u8; size],
            width: 800,
            height: 600,
            frame_seq: seq,
        };
        self.subs
            .lock()
            .unwrap()
            .retain(|s| s.unbounded_send(e.clone()).is_ok());
    }
}

impl Browser for CastBrowser {
    fn open<'a>(&'a self, a: &'a str, url: &'a str) -> BoxFuture<'a, nv_browser::Result<TabId>> {
        self.inner.open(a, url)
    }
    fn read_form<'a>(&'a self, t: &'a TabId) -> BoxFuture<'a, nv_browser::Result<FormOutline>> {
        self.inner.read_form(t)
    }
    fn fill_known<'a>(
        &'a self,
        t: &'a TabId,
        p: Portal,
        v: Vec<FillValue>,
    ) -> BoxFuture<'a, nv_browser::Result<FillReport>> {
        self.inner.fill_known(t, p, v)
    }
    fn set_field<'a>(
        &'a self,
        t: &'a TabId,
        r: &'a str,
        v: &'a str,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.set_field(t, r, v)
    }
    fn upload<'a>(
        &'a self,
        t: &'a TabId,
        r: &'a str,
        p: nv_browser::PreparedFile,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.upload(t, r, p)
    }
    fn click<'a>(&'a self, t: &'a TabId, r: &'a str) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.click(t, r)
    }
    fn allow_submit<'a>(&'a self, t: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.allow_submit(t)
    }
    fn start_screencast<'a>(
        &'a self,
        t: &'a TabId,
        _w: u32,
        _h: u32,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        *self.casting.lock().unwrap() = Some(t.clone());
        Box::pin(async { Ok(()) })
    }
    fn stop_screencast<'a>(&'a self, _t: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        *self.casting.lock().unwrap() = None;
        Box::pin(async { Ok(()) })
    }
    fn input<'a>(&'a self, _t: &'a TabId, i: PageInput) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inputs.lock().unwrap().push(i);
        Box::pin(async { Ok(()) })
    }
    fn handle_dialog<'a>(
        &'a self,
        t: &'a TabId,
        a: bool,
        p: Option<String>,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.handle_dialog(t, a, p)
    }
    fn close<'a>(&'a self, t: &'a TabId) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.inner.close(t)
    }
    fn subscribe(&self) -> mpsc::UnboundedReceiver<BrowserEvent> {
        let (tx, rx) = mpsc::unbounded();
        self.subs.lock().unwrap().push(tx);
        rx
    }
    fn page_text<'a>(&'a self, t: &'a TabId) -> BoxFuture<'a, nv_browser::Result<PageText>> {
        self.inner.page_text(t)
    }
    fn tab_for(&self, a: &str) -> Option<TabId> {
        self.inner.tab_for(a)
    }
    fn allow_step<'a>(
        &'a self,
        _t: &'a TabId,
        window: Duration,
        max_requests: u32,
    ) -> BoxFuture<'a, nv_browser::Result<()>> {
        self.arms.lock().unwrap().push((window, max_requests));
        Box::pin(async { Ok(()) })
    }
    /// A wizard's middle step: step 2 of 7, one text field and its `Save and Continue`.
    fn read_step<'a>(&'a self, _t: &'a TabId) -> BoxFuture<'a, nv_browser::Result<StepOutline>> {
        Box::pin(async {
            Ok(StepOutline {
                url: "http://127.0.0.1:9/wd/acme/careers/apply/R-1/step/2".into(),
                title: "Apply".into(),
                headings: vec!["My Experience".into()],
                progress: Some((2, 7)),
                fields: vec![StepField {
                    field_ref: "f1".into(),
                    label: "Job Title".into(),
                    kind: StepFieldKind::Text,
                    ..StepField::default()
                }],
                controls: vec![StepControl {
                    field_ref: "c1".into(),
                    label: "Save and Continue".into(),
                    enabled: true,
                    in_form: true,
                }],
                ..StepOutline::default()
            })
        })
    }
    fn focus_is_control<'a>(&'a self, _t: &'a TabId) -> BoxFuture<'a, nv_browser::Result<bool>> {
        let on = *self.focus_control.lock().unwrap();
        Box::pin(async move { Ok(on) })
    }
}

const APP: &str = "app-takeover";

fn application() -> Application {
    Application {
        id: APP.into(),
        posting: PostingKey {
            portal: Portal::Greenhouse,
            board: "fernway".into(),
            id: "4012".into(),
        },
        company: "Fernway".into(),
        role: "Platform Engineer".into(),
        url: "http://127.0.0.1:9/apply".into(),
        status: AppStatus::NeedsYou,
        stage: Stage::Fill,
        created: Timestamp::from_unix(1_795_165_200),
        updated: Timestamp::from_unix(1_795_165_200),
        ..Default::default()
    }
}

async fn cast_host() -> (tempfile::TempDir, RunningHost, Arc<CastBrowser>, TabId) {
    let dir = tempfile::tempdir().unwrap();
    nv_host::services::net::set_test_overrides(dir.path(), loopback_overrides());
    let browser = Arc::new(CastBrowser::new());
    let host = start_with(
        HostConfig {
            data_dir: Some(dir.path().to_path_buf()),
            demo: false,
            port: 0,
            ..HostConfig::default()
        },
        Inject {
            browser: Some(BrowserChoice::Custom(browser.clone())),
            ..Inject::offline()
        },
    )
    .await
    .unwrap();
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    let app = application();
    host.ctx.store().unwrap().upsert_application(&app).unwrap();
    let tab = host
        .ctx
        .services
        .runloop
        .ensure_tab(&host.ctx, &app, &app.url)
        .await
        .unwrap();
    (dir, host, browser, tab)
}

fn taken_over_in_store(host: &RunningHost) -> bool {
    host.ctx
        .store()
        .unwrap()
        .application(APP)
        .unwrap()
        .unwrap()
        .taken_over
}

fn app_params() -> AppIdParams {
    AppIdParams {
        application_id: APP.into(),
    }
}

/// Frames that reach `events` within `d`.
async fn frames_within(events: &mut EventStream, d: Duration) -> Vec<u64> {
    let mut seqs = Vec::new();
    let _ = tokio::time::timeout(d, async {
        while let Some(item) = events.next().await {
            if let StreamItem::Event(EventEnvelope {
                event: Event::TabFrame { frame_seq, .. },
                ..
            }) = item
            {
                seqs.push(frame_seq);
            }
        }
    })
    .await;
    seqs
}

#[tokio::test]
async fn one_controller_frames_input_and_hand_back() {
    let (_dir, host, browser, tab) = cast_host().await;
    let (local, mut local_events) = local(&host).await;
    let (phone, mut phone_events, _id, _key) =
        pair_device(&host, &local, &mut local_events, "Test phone").await;

    // The phone takes control.
    let info = phone
        .call::<methods::TabTakeoverStart>(app_params())
        .await
        .unwrap();
    assert_eq!(info.application_id, APP);
    assert_eq!(browser.casting.lock().unwrap().as_ref(), Some(&tab));
    assert!(host.ctx.services.takeover.is_paused(APP));
    assert!(taken_over_in_store(&host), "the run loop paused automation");

    // The window is refused, with the phone's name.
    let err = local
        .call::<methods::TabTakeoverStart>(app_params())
        .await
        .unwrap_err();
    let ClientError::Remote(e) = &err else {
        panic!("{err:?}")
    };
    assert_eq!(e.code, ErrorCode::InUse);
    assert_eq!(e.data, Some(json!({ "device": "Test phone" })));
    assert!(e.message.contains("in use on Test phone"), "{}", e.message);

    // Frames go to the controller only.
    for seq in 1..=3 {
        browser.frame(&tab, seq, 64);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let got = frames_within(&mut phone_events, Duration::from_millis(500)).await;
    assert_eq!(got, vec![1, 2, 3]);
    let leaked = frames_within(&mut local_events, Duration::from_millis(300)).await;
    assert!(
        leaked.is_empty(),
        "a frame reached a connection without control"
    );

    // Input from the controller only, mapped with its modifiers.
    let click = TabInput::MouseDown {
        x: 10.5,
        y: 20.0,
        button: MouseButton::Left,
        clicks: 1,
        shift: true,
        ctrl: false,
        alt: true,
        meta: false,
    };
    let err = local
        .call::<methods::TabInput>(TabInputParams {
            application_id: APP.into(),
            input: click.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::InUse));
    assert!(browser.inputs.lock().unwrap().is_empty());
    phone
        .call::<methods::TabInput>(TabInputParams {
            application_id: APP.into(),
            input: click,
        })
        .await
        .unwrap();
    phone
        .call::<methods::TabInput>(TabInputParams {
            application_id: APP.into(),
            input: TabInput::Key {
                key: "Enter".into(),
                down: true,
                shift: false,
                ctrl: true,
                alt: false,
                meta: false,
            },
        })
        .await
        .unwrap();
    assert_eq!(
        *browser.inputs.lock().unwrap(),
        vec![
            PageInput::MouseDown {
                x: 10.5,
                y: 20.0,
                button: PointerButton::Left,
                clicks: 1,
                shift: true,
                ctrl: false,
                alt: true,
                meta: false,
            },
            PageInput::Key {
                key: "Enter".into(),
                down: true,
                shift: false,
                ctrl: true,
                alt: false,
                meta: false,
            },
        ]
    );

    // The phone's connection drops: control is free, automation stays paused.
    phone.close();
    tokio::time::timeout(WAIT, async {
        while host.ctx.services.takeover.controller().is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        browser.casting.lock().unwrap().is_none(),
        "screencast stopped"
    );
    assert!(host.ctx.services.takeover.is_paused(APP));
    assert!(taken_over_in_store(&host), "still paused after the drop");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(taken_over_in_store(&host), "nothing resumed by itself");

    // The window can take control now, then hands back: automation resumes.
    local
        .call::<methods::TabTakeoverStart>(app_params())
        .await
        .unwrap();
    browser.frame(&tab, 4, 64);
    assert_eq!(
        frames_within(&mut local_events, Duration::from_millis(500)).await,
        vec![4]
    );
    local
        .call::<methods::TabTakeoverEnd>(app_params())
        .await
        .unwrap();
    assert!(host.ctx.services.takeover.controller().is_none());
    assert!(!host.ctx.services.takeover.is_paused(APP));
    assert!(
        !taken_over_in_store(&host),
        "the hand back resumed automation"
    );
    // Input after the hand back is refused.
    let err = local
        .call::<methods::TabInput>(TabInputParams {
            application_id: APP.into(),
            input: TabInput::Text { text: "x".into() },
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Forbidden));
    local.close();
    host.shutdown().await;
}

#[tokio::test]
async fn hand_back_after_a_drop_from_another_device() {
    let (_dir, host, _browser, _tab) = cast_host().await;
    let (a, _ae) = local(&host).await;
    a.call::<methods::TabTakeoverStart>(app_params())
        .await
        .unwrap();
    a.close();
    tokio::time::timeout(WAIT, async {
        while host.ctx.services.takeover.controller().is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(taken_over_in_store(&host));
    // Someone else hands back without taking control first.
    let (b, _be) = local(&host).await;
    b.call::<methods::TabTakeoverEnd>(app_params())
        .await
        .unwrap();
    assert!(!taken_over_in_store(&host));
    assert!(!host.ctx.services.takeover.is_paused(APP));
    b.close();
    host.shutdown().await;
}

#[tokio::test]
async fn a_slow_controller_drops_frames_but_gets_the_latest() {
    let (_dir, host, browser, tab) = cast_host().await;
    let mut ws = raw_local(&host).await;
    let (r, _) = raw_call(
        &mut ws,
        5,
        "tab.takeover_start",
        json!({ "applicationId": APP }),
    )
    .await;
    r.unwrap();
    // 120 large frames while the controller reads nothing.
    let total = 120u64;
    for seq in 1..=total {
        browser.frame(&tab, seq, 256 << 10);
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut seqs = Vec::new();
    while let Ok(Some(frame)) =
        tokio::time::timeout(Duration::from_millis(1500), raw_next(&mut ws)).await
    {
        if let Frame::Evt {
            event: Event::TabFrame { frame_seq, .. },
            ..
        } = frame
        {
            seqs.push(frame_seq);
        }
    }
    assert!(!seqs.is_empty());
    assert!(
        (seqs.len() as u64) < total,
        "a slow connection must drop frames, got all {}",
        seqs.len()
    );
    assert_eq!(seqs.last(), Some(&total), "the newest frame always arrives");
    assert!(seqs.windows(2).all(|w| w[0] < w[1]), "in order");
    host.shutdown().await;
}

#[tokio::test]
async fn no_tab_no_takeover() {
    let (_dir, host, _b, _t) = cast_host().await;
    let (c, _e) = local(&host).await;
    let err = c
        .call::<methods::TabTakeoverStart>(AppIdParams {
            application_id: "app-missing".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound));
    c.close();
    host.shutdown().await;
}

const WIZARD_APP: &str = "app-wizard-space";

/// A wizard application (a Workday-like company site) at the fill stage with a `StepHelp` need
/// open: the user's own presses arm the short takeover step allowance.
async fn wizard_host() -> (tempfile::TempDir, RunningHost, Arc<CastBrowser>, TabId) {
    let dir = tempfile::tempdir().unwrap();
    nv_host::services::net::set_test_overrides(dir.path(), loopback_overrides());
    let browser = Arc::new(CastBrowser::new());
    let host = start_with(
        HostConfig {
            data_dir: Some(dir.path().to_path_buf()),
            demo: false,
            port: 0,
            ..HostConfig::default()
        },
        Inject {
            browser: Some(BrowserChoice::Custom(browser.clone())),
            ..Inject::offline()
        },
    )
    .await
    .unwrap();
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    let at = Timestamp::from_unix(1_795_165_200);
    let app = Application {
        id: WIZARD_APP.into(),
        posting: PostingKey {
            portal: Portal::Workday,
            board: "acme.wd5.careers".into(),
            id: "R-1".into(),
        },
        company: "Acme".into(),
        role: "Platform Engineer".into(),
        url: "http://127.0.0.1:9/wd/acme/careers/apply/R-1/step/2".into(),
        status: AppStatus::NeedsYou,
        stage: Stage::Fill,
        needs: vec![Need {
            id: "need-step".into(),
            kind: NeedKind::StepHelp,
            prompt: "Check this step, then press Save and Continue.".into(),
            created: at,
            ..Need::default()
        }],
        created: at,
        updated: at,
        ..Default::default()
    };
    host.ctx.store().unwrap().upsert_application(&app).unwrap();
    let tab = host
        .ctx
        .services
        .runloop
        .ensure_tab(&host.ctx, &app, &app.url)
        .await
        .unwrap();
    (dir, host, browser, tab)
}

/// Round 3 correction: while the user holds the tab with a `StepHelp` need open, a Space on a
/// button (or other non-text control) is a press like a click or Enter: it refreshes the short
/// step allowance and reaches the page as a real Space key press. A Space typed into a text
/// field is text: nothing is armed and it is inserted as typed.
#[tokio::test]
async fn a_space_on_a_control_is_a_press_and_in_a_text_field_is_text() {
    let (_dir, host, browser, _tab) = wizard_host().await;
    let (local, _events) = local(&host).await;
    let params = || AppIdParams {
        application_id: WIZARD_APP.into(),
    };
    local
        .call::<methods::TabTakeoverStart>(params())
        .await
        .unwrap();
    let send = |input: TabInput| {
        local.call::<methods::TabInput>(TabInputParams {
            application_id: WIZARD_APP.into(),
            input,
        })
    };
    let key_input = |key: &str, down: bool, ctrl: bool| TabInput::Key {
        key: key.into(),
        down,
        shift: false,
        ctrl,
        alt: false,
        meta: false,
    };
    let page_space = |down: bool| PageInput::Key {
        key: " ".into(),
        down,
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    };

    // Focus in a text field: a space (as the window sends it, typed text, or as a key) is text.
    *browser.focus_control.lock().unwrap() = false;
    send(TabInput::Text { text: " ".into() }).await.unwrap();
    send(key_input(" ", true, false)).await.unwrap();
    send(key_input(" ", false, false)).await.unwrap();
    assert!(browser.armed().is_empty(), "{:?}", browser.armed());
    assert_eq!(
        browser.inputs.lock().unwrap().first(),
        Some(&PageInput::Text { text: " ".into() }),
        "typed into the field as it was typed"
    );
    browser.inputs.lock().unwrap().clear();

    // Focus on the site's Continue button: the same space is a press.
    *browser.focus_control.lock().unwrap() = true;
    send(TabInput::Text { text: " ".into() }).await.unwrap();
    assert_eq!(
        browser.armed(),
        vec![(nv_host::run::wizard::TAKEOVER_WINDOW, 1)],
        "the press refreshed the takeover allowance"
    );
    assert_eq!(
        *browser.inputs.lock().unwrap(),
        vec![page_space(true), page_space(false)],
        "a real Space press, so the button acts on it"
    );
    // A Space key press on a control counts too; Enter is a press wherever focus is.
    send(key_input(" ", true, false)).await.unwrap();
    assert_eq!(browser.armed().len(), 2);
    *browser.focus_control.lock().unwrap() = false;
    send(key_input("Enter", true, false)).await.unwrap();
    assert_eq!(browser.armed().len(), 3, "Enter is unchanged");
    // A Space with Ctrl held is a shortcut, never a press.
    *browser.focus_control.lock().unwrap() = true;
    send(key_input(" ", true, true)).await.unwrap();
    assert_eq!(browser.armed().len(), 3);

    local
        .call::<methods::TabTakeoverEnd>(params())
        .await
        .unwrap();
    local.close();
    host.shutdown().await;
}
