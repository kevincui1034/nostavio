//! Round-trip every frame type and every event, and pin the wire shapes.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use nv_core::demo::workspace;
use nv_core::{DeviceKind, Timestamp};
use nv_proto::*;
use serde_json::json;

fn rt(frame: &Frame) -> String {
    let text = encode(frame).unwrap();
    let back = decode(&text).unwrap();
    assert_eq!(&back, frame, "{text}");
    text
}

fn host_status() -> HostStatus {
    HostStatus {
        host_name: "THIS PC".into(),
        host_version: "0.1.0".into(),
        proto: PROTO_VERSION,
        started_at: Timestamp::from_unix(1_795_160_000),
        now: Timestamp::from_unix(1_795_165_200),
        head_seq: 12,
        queue: QueueStatus {
            paused: false,
            active: Some("app-fernway".into()),
            queued: 3,
            needs_you: 1,
        },
        claude: ClaudeStatus {
            found: true,
            version: Some("2.1.322".into()),
            signed_in: Some(true),
            method: Some("subscription".into()),
            chrome_capable: Some(true),
        },
        chrome: ChromeStatus {
            found: true,
            version: Some("157".into()),
            profile_ready: true,
            browser_agent_note: Some("Claude in Chrome needs a subscription sign-in.".into()),
        },
        resume_imported: true,
        usage_today_tokens: 41_000,
        demo: true,
        listen_addrs: vec!["127.0.0.1:51234".into(), "100.64.0.7:7420".into()],
        tailscale_addr: Some(format!("100.64.0.7:{DEFAULT_PORT}")),
        sandbox: true,
        status_upload: StatusUploadState::Failing,
        catalog: nv_core::CatalogStatus {
            state: nv_core::CatalogState::Indexing,
            done: 3_200,
            total: 6_500,
            rev: 7,
            refresh: nv_core::RefreshRun::default(),
        },
        gh_signed_in: true,
        web_view: WebViewStatus {
            state: WebViewState::Linking,
            expires_at: Some(Timestamp::from_unix(1_795_165_800)),
            ..WebViewStatus::default()
        },
        claude_install_command: Some(CLAUDE_INSTALL_COMMAND.into()),
    }
}

#[test]
fn req_and_res_shapes() {
    let req = Frame::request::<methods::RolesList>(
        7,
        &RolesListParams {
            page: 1,
            size: ROLES_PAGE_SIZE,
        },
    )
    .unwrap();
    let text = rt(&req);
    assert_eq!(
        text,
        r#"{"t":"req","id":7,"method":"roles.list","params":{"page":1,"size":30}}"#
    );

    let ok = Frame::ok::<methods::SysStatus>(7, &host_status()).unwrap();
    let text = rt(&ok);
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["t"], "res");
    assert_eq!(v["ok"], true);
    assert_eq!(v["result"]["hostName"], "THIS PC");
    assert_eq!(v["result"]["queue"]["needsYou"], 1);

    let err = Frame::err(8, ProtoError::not_implemented("term.open"));
    let text = rt(&err);
    assert_eq!(
        text,
        r#"{"t":"res","id":8,"ok":false,"error":{"code":"not_implemented","message":"term.open is not implemented yet"}}"#
    );

    // A null or missing params value reads as {} for no-param methods.
    let f = decode(r#"{"t":"req","id":1,"method":"sys.status"}"#).unwrap();
    let Frame::Req { params, .. } = f else {
        panic!()
    };
    parse_params::<methods::SysStatus>(params).unwrap();
    // Bad params are a bad_request, not a panic.
    let e = parse_params::<methods::RolesList>(json!({"page": "one"})).unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
}

#[test]
fn every_event_round_trips() {
    let ws = workspace();
    let app = ws.applications[0].clone();
    let at = ws.now;
    let snapshot = BankSnapshot {
        view: ws.view.clone(),
        versions: ws.versions.clone(),
        repos: ws.repos.clone(),
    };
    let events = vec![
        Event::AppUpdated(app.clone()),
        Event::NeedRaised {
            application_id: app.id.clone(),
            need: app.needs[0].clone(),
        },
        Event::NeedCleared {
            application_id: app.id.clone(),
            need_id: "n".into(),
        },
        Event::RolesUpdated {
            total: 8,
            boards: 8,
            updated_at: at,
        },
        Event::BankUpdated(snapshot),
        Event::UsageUpdated(ws.usage.clone()),
        Event::TermOutput {
            session_id: "t1".into(),
            data: Bytes::from("PS C:\\> "),
            offset: 4096,
        },
        Event::TermClosed {
            session_id: "t1".into(),
            exit_code: Some(0),
        },
        Event::TabFrame {
            application_id: app.id.clone(),
            jpeg: Bytes(vec![0xff, 0xd8, 0xff]),
            width: 1280,
            height: 800,
            frame_seq: 3,
        },
        Event::DeviceUpdated(ws.devices[0].clone()),
        Event::PairRequested {
            pairing_id: "p1".into(),
            device_name: "Phone".into(),
            kind: DeviceKind::Iphone,
        },
        Event::SysUpdated(host_status()),
    ];
    for (i, event) in events.into_iter().enumerate() {
        let seq = if event.is_durable() { i as u64 + 1 } else { 0 };
        let name = event.name();
        let text = rt(&Frame::Evt { seq, at, event });
        assert!(text.contains(&format!(r#""type":"{name}""#)), "{text}");
    }
}

#[test]
fn every_method_params_round_trip() {
    use nv_core::{Portal, PostingKey, RepoKind};
    let reqs = vec![
        Frame::request::<methods::Hello>(
            1,
            &HelloParams {
                proto: 1,
                client: ClientInfo::default(),
                device_id: None,
                token: Some("t".into()),
            },
        )
        .unwrap(),
        Frame::request::<methods::Prove>(
            2,
            &ProveParams {
                signature: Bytes(vec![1, 2, 3]),
            },
        )
        .unwrap(),
        Frame::request::<methods::PairBegin>(
            3,
            &PairBeginParams {
                code: "481-205".into(),
                device_name: "Phone".into(),
                kind: DeviceKind::Iphone,
                ..Default::default()
            },
        )
        .unwrap(),
        Frame::request::<methods::Subscribe>(4, &SubscribeParams { since: Some(41) }).unwrap(),
        Frame::request::<methods::AppsList>(
            5,
            &AppsListParams {
                filter: AppFilter::NeedsYou,
                page: 0,
                size: 50,
            },
        )
        .unwrap(),
        Frame::request::<methods::AppsAddLinks>(
            6,
            &AddLinksParams {
                links: vec!["https://careers.fernway.example/jobs/1".into()],
                source: nv_core::AppSource::Link,
            },
        )
        .unwrap(),
        Frame::request::<methods::AppsAddPosting>(
            7,
            &AddPostingParams {
                keys: vec![PostingKey::new(Portal::Ashby, "loomstack", "x")],
                source: nv_core::AppSource::Pad,
            },
        )
        .unwrap(),
        Frame::request::<methods::AppsAnswer>(
            8,
            &AnswerParams {
                application_id: "a".into(),
                need_id: "n".into(),
                value: "v".into(),
                save: true,
            },
        )
        .unwrap(),
        Frame::request::<methods::AppsReconcile>(
            9,
            &ReconcileParams {
                application_id: "a".into(),
                submitted: true,
                confirmation_id: None,
            },
        )
        .unwrap(),
        Frame::request::<methods::BatchCreate>(
            10,
            &BatchCreateParams {
                name: "Thursday".into(),
                application_ids: vec!["a".into()],
                expires: None,
            },
        )
        .unwrap(),
        Frame::request::<methods::BankUpdate>(
            11,
            &BankUpdateParams {
                patch: BankPatch::RemoveNote {
                    note_id: "x".into(),
                },
            },
        )
        .unwrap(),
        Frame::request::<methods::ReposConnect>(
            12,
            &RepoConnectParams {
                source: "C:\\code\\x".into(),
                kind: RepoKind::Local,
            },
        )
        .unwrap(),
        Frame::request::<methods::TermInput>(
            13,
            &TermInputParams {
                session_id: "t".into(),
                data: Bytes::from("dir\r"),
            },
        )
        .unwrap(),
        Frame::request::<methods::TabInput>(
            14,
            &TabInputParams {
                application_id: "a".into(),
                input: TabInput::MouseDown {
                    x: 1.0,
                    y: 2.0,
                    button: MouseButton::Left,
                    clicks: 1,
                    shift: true,
                    ctrl: false,
                    alt: false,
                    meta: false,
                },
            },
        )
        .unwrap(),
        Frame::request::<methods::PairConfirm>(
            15,
            &PairConfirmParams {
                pairing_id: "p".into(),
                accept: true,
            },
        )
        .unwrap(),
    ];
    for r in &reqs {
        rt(r);
    }
    let text = encode(&reqs[10]).unwrap();
    assert!(
        text.contains(r#""patch":{"kind":"removeNote","noteId":"x"}"#),
        "{text}"
    );
    let text = encode(&reqs[13]).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        v["params"]["input"],
        json!({"kind":"mouseDown","x":1.0,"y":2.0,"button":"left","clicks":1,
               "shift":true,"ctrl":false,"alt":false,"meta":false})
    );
}

#[test]
fn frames_from_before_the_new_fields_still_parse() {
    // Mouse input without modifiers.
    let input: TabInput =
        serde_json::from_value(json!({"kind":"mouseUp","x":1.0,"y":2.0,"button":"left"})).unwrap();
    assert_eq!(
        input,
        TabInput::MouseUp {
            x: 1.0,
            y: 2.0,
            button: MouseButton::Left,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false
        }
    );
    // A subscribe result without `refetch`, a status without the listener fields, an error
    // without `data`.
    let sub: SubscribeResult = serde_json::from_value(json!({"headSeq":4,"replay":1})).unwrap();
    assert!(!sub.refetch);
    let mut status = serde_json::to_value(host_status()).unwrap();
    let obj = status.as_object_mut().unwrap();
    obj.remove("listenAddrs");
    obj.remove("tailscaleAddr");
    obj.remove("sandbox");
    obj.remove("statusUpload");
    obj.remove("catalog");
    obj.remove("webView");
    obj.remove("claudeInstallCommand");
    obj["chrome"]
        .as_object_mut()
        .unwrap()
        .remove("browserAgentNote");
    obj["claude"].as_object_mut().unwrap().remove("method");
    obj["claude"]
        .as_object_mut()
        .unwrap()
        .remove("chromeCapable");
    let old: HostStatus = serde_json::from_value(status).unwrap();
    assert!(old.listen_addrs.is_empty() && old.tailscale_addr.is_none());
    assert_eq!(old.claude_install_command, None, "no in-app install");
    assert!(!old.sandbox);
    assert_eq!(old.status_upload, StatusUploadState::Off);
    assert_eq!(old.web_view, WebViewStatus::default());
    assert_eq!(old.chrome.browser_agent_note, None);
    assert_eq!(old.claude.method, None);
    let e: ProtoError = serde_json::from_value(json!({"code":"revoked","message":"gone"})).unwrap();
    assert_eq!(e.code, ErrorCode::Revoked);
    assert_eq!(e.data, None);
    // Terminal output and an attach result without offsets.
    let ev: Event = serde_json::from_value(
        json!({"type":"term.output","data":{"sessionId":"t1","data":"UFMg"}}),
    )
    .unwrap();
    assert!(matches!(ev, Event::TermOutput { offset: 0, .. }), "{ev:?}");
    let attach: TermAttachResult = serde_json::from_value(json!({
        "session": {"id":"t1","title":"PowerShell","cols":80,"rows":24,"created":"2026-11-20T10:00:00Z","alive":true},
        "scrollback": ""
    }))
    .unwrap();
    assert_eq!(attach.offset, 0);
    // And the new fields on the wire, camelCase.
    let v = serde_json::to_value(Event::TermOutput {
        session_id: "t1".into(),
        data: Bytes::from("x"),
        offset: 7,
    })
    .unwrap();
    assert_eq!(v["data"]["offset"], 7);
    let v = serde_json::to_value(TermAttachResult {
        offset: 9,
        ..attach
    })
    .unwrap();
    assert_eq!(v["offset"], 9);
}

#[test]
fn errors_carry_structured_data() {
    let e =
        ProtoError::in_use("the tab is taken over").with_data(json!({"device": "Sample Phone"}));
    let v = serde_json::to_value(&e).unwrap();
    assert_eq!(
        v,
        json!({"code":"in_use","message":"the tab is taken over","data":{"device":"Sample Phone"}})
    );
    let back: ProtoError = serde_json::from_value(v).unwrap();
    assert_eq!(back, e);
    // No data: no key on the wire.
    let v = serde_json::to_value(ProtoError::not_found("x")).unwrap();
    assert!(v.get("data").is_none());
}

#[test]
fn new_methods_are_named() {
    assert_eq!(methods::BankRebuildTemplate::NAME, "bank.rebuild_template");
    assert_eq!(methods::BankApproveTemplate::NAME, "bank.approve_template");
    assert_eq!(methods::SkillsDismiss::NAME, "skills.dismiss");
    assert_eq!(methods::VersionsPdf::NAME, "versions.pdf");
    assert_eq!(methods::SetupChromeProfile::NAME, "setup.chrome_profile");
    assert_eq!(methods::SetupInstallClaude::NAME, "setup.install_claude");
    assert_eq!(methods::SetupSignInClaude::NAME, "setup.sign_in_claude");
    // The installer's line is the documented one, with nothing added, and it is what the
    // status tells the window.
    assert_eq!(
        CLAUDE_INSTALL_COMMAND,
        "irm https://claude.ai/install.ps1 | iex"
    );
    let v = serde_json::to_value(host_status()).unwrap();
    assert_eq!(v["claudeInstallCommand"], CLAUDE_INSTALL_COMMAND);
    assert_eq!(methods::GrantsList::NAME, "grants.list");
    let pdf = Frame::ok::<methods::VersionsPdf>(
        3,
        &PdfFile {
            file_name: "sample.pdf".into(),
            pdf: Bytes(b"%PDF-1.7".to_vec()),
        },
    )
    .unwrap();
    rt(&pdf);
    let preview = Frame::ok::<methods::BankRebuildTemplate>(
        4,
        &TemplatePreview {
            template_id: "tpl-1".into(),
            original_png: Bytes(vec![0x89, b'P']),
            rebuilt_png: Bytes(vec![0x89, b'P']),
            original_path: Some("C:/Users/fiction/resume.pdf".into()),
            preview_path: Some("C:/data/templates/tpl-1.preview.pdf".into()),
        },
    )
    .unwrap();
    rt(&preview);
    // The token goes in, and its Debug form never shows it.
    let token = Frame::request::<methods::WebsiteSetToken>(
        5,
        &WebsiteTokenParams {
            token: "tok-fictional".into(),
        },
    )
    .unwrap();
    rt(&token);
    let shown = format!(
        "{:?}",
        WebsiteTokenParams {
            token: "tok-fictional".into()
        }
    );
    assert!(!shown.contains("tok-fictional"), "{shown}");
    assert_eq!(methods::WebsiteSetToken::NAME, "website.set_token");
    let v = serde_json::to_value(host_status()).unwrap();
    assert_eq!(v["statusUpload"], "failing");
    assert_eq!(v["sandbox"], true);
    assert!(v["chrome"]["browserAgentNote"].is_string());
    // Web view on the wire: camelCase, `off` by default, never a token, and never the code or
    // the page to open (those only through the bridge-only `website.link_*`).
    assert_eq!(v["webView"]["state"], "linking");
    assert!(v["webView"].get("userCode").is_none());
    assert!(v["webView"].get("verifyUrl").is_none());
    assert!(v["webView"]["expiresAt"].is_string());
    assert!(v["webView"]["lastSentAt"].is_null());
    let keys: Vec<&str> = v["webView"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys.len(),
        7,
        "state, expiresAt, account, pcName, lastSentAt, problem, githubOffer: {keys:?}"
    );
    // Security round (H7): the GitHub name waiting for the user, `null` by default; answered
    // only through the bridge-only `website.github_offer`.
    assert!(v["webView"]["githubOffer"].is_null());
    assert_eq!(methods::WebsiteGithubOffer::NAME, "website.github_offer");
    let start = serde_json::to_value(LinkStartResult {
        web_view: WebViewStatus::default(),
        link: Some(PendingLink {
            user_code: "KTQX-4MRN".into(),
            verify_url: "https://nostavio.example/app/connect?code=KTQX-4MRN".into(),
            expires_at: Timestamp::from_unix(1_795_165_800),
        }),
    })
    .unwrap();
    assert_eq!(start["link"]["userCode"], "KTQX-4MRN");
    assert_eq!(start["webView"]["state"], "off");
    assert_eq!(methods::WebsiteLinkView::NAME, "website.link_view");
    let off: WebViewStatus = serde_json::from_value(json!({})).unwrap();
    assert_eq!(off.state, WebViewState::Off);
    assert_eq!(methods::WebsiteLinkStart::NAME, "website.link_start");
    assert_eq!(methods::WebsiteLinkCancel::NAME, "website.link_cancel");
    assert_eq!(methods::WebsiteUnlink::NAME, "website.unlink");
    let found = Event::ImportFound {
        user: "juno-marsh".into(),
    };
    assert_eq!(
        serde_json::to_value(&found).unwrap()["type"],
        "import.found"
    );
    assert!(!found.is_durable());
}

#[test]
fn typed_results_parse() {
    let ws = workspace();
    let page = AppsPage {
        items: ws.applications.clone(),
        total: 8,
        page: 0,
        size: 100,
    };
    let Frame::Res {
        ok, result, error, ..
    } = decode(&encode(&Frame::ok::<methods::AppsList>(1, &page).unwrap()).unwrap()).unwrap()
    else {
        panic!()
    };
    let back = parse_result::<methods::AppsList>(ok, result, error).unwrap();
    assert_eq!(back, page);
    let Frame::Res {
        ok, result, error, ..
    } = Frame::err(2, ProtoError::not_found("x"))
    else {
        panic!()
    };
    assert_eq!(
        parse_result::<methods::AppsList>(ok, result, error)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}

/// Round 3: every new method's params and result, and every new event, round-trip; the frames
/// a pre-round-3 client sends still parse.
#[test]
fn round3_frames_round_trip() {
    use nv_core::*;
    let ws = workspace();
    let job = &ws.jobs[0];
    let key = job.card.key.clone();
    let reqs = vec![
        Frame::request::<methods::JobsSearch>(
            1,
            &JobsSearchParams {
                query: "platform".into(),
                filters: JobFilters {
                    work_modes: vec![WorkMode::Remote],
                    seniority: vec![Seniority::Senior],
                    states: vec![JobState::Saved],
                    salary_min: Some(150_000),
                    ..JobFilters::default()
                },
                sort: JobSort::Newest,
                offset: 50,
                limit: 50,
                facets: true,
            },
        )
        .unwrap(),
        Frame::request::<methods::JobsPoints>(2, &JobsPointsParams::default()).unwrap(),
        Frame::request::<methods::JobsGet>(3, &JobKeyParams { key: key.clone() }).unwrap(),
        Frame::request::<methods::JobsMark>(
            4,
            &JobsMarkParams {
                keys: vec![key.clone()],
                mark: JobMarkAction::Save,
            },
        )
        .unwrap(),
        Frame::request::<methods::JobsSeen>(5, &Empty {}).unwrap(),
        Frame::request::<methods::BoardsResolve>(
            6,
            &BoardUrlParams {
                url: "https://boards.greenhouse.io/acme".into(),
            },
        )
        .unwrap(),
        Frame::request::<methods::BoardsAdd>(
            7,
            &BoardAddParams {
                url: "https://boards.greenhouse.io/acme".into(),
                company: Some("Acme".into()),
                domain: Some("acme.example".into()),
            },
        )
        .unwrap(),
        Frame::request::<methods::BoardsRemove>(
            8,
            &BoardKeyParams {
                portal: Portal::Greenhouse,
                board: "acme".into(),
            },
        )
        .unwrap(),
        Frame::request::<methods::CompaniesIcons>(
            9,
            &CompanyIconsParams {
                ids: vec!["fernway".into()],
            },
        )
        .unwrap(),
        Frame::request::<methods::CompaniesSetDomain>(
            10,
            &CompanyDomainParams {
                company_id: "fernway".into(),
                domain: None,
            },
        )
        .unwrap(),
        Frame::request::<methods::TrackingSet>(
            11,
            &TrackingSetParams {
                application_id: "app-saltmarsh".into(),
                patch: TrackingPatch::FollowUp {
                    day: Some("2026-11-30".into()),
                },
            },
        )
        .unwrap(),
        Frame::request::<methods::AppsSnapshot>(
            12,
            &AppIdParams {
                application_id: "app-saltmarsh".into(),
            },
        )
        .unwrap(),
        Frame::request::<methods::AppsExport>(
            13,
            &ExportParams {
                format: ExportFormat::Csv,
            },
        )
        .unwrap(),
        Frame::request::<methods::PortalNotesDecide>(
            14,
            &NoteDecideParams {
                id: "n1".into(),
                accept: true,
            },
        )
        .unwrap(),
        Frame::request::<methods::PortalNotesAdd>(
            15,
            &NoteAddParams {
                portal: Portal::Workday,
                tenant: "acme.wd5".into(),
                kind: PortalNoteKind::Widget,
                field: "Start date".into(),
                text: "Type the date.".into(),
            },
        )
        .unwrap(),
        Frame::request::<methods::PortalNotesRemove>(16, &NoteIdParams { id: "n1".into() })
            .unwrap(),
        Frame::request::<methods::SessionsSetTrust>(
            17,
            &SessionTrustParams {
                portal: Portal::Workday,
                tenant: "acme.wd5".into(),
                trust: TenantTrust {
                    auto_advance: true,
                    auto_submit: false,
                },
            },
        )
        .unwrap(),
    ];
    for r in &reqs {
        rt(r);
    }
    let v: serde_json::Value = serde_json::from_str(&encode(&reqs[10]).unwrap()).unwrap();
    assert_eq!(
        v["params"]["patch"],
        json!({"kind": "followUp", "day": "2026-11-30"})
    );

    // Results.
    let detail = JobDetail {
        card: job.card.clone(),
        facts: job.facts.clone(),
        breakdown: job.breakdown.clone(),
        siblings: vec![ws.jobs[1].card.clone()],
        application: Some(AppRef {
            id: "app-1".into(),
            status: AppStatus::Queued,
        }),
        ..JobDetail::default()
    };
    let results = vec![
        Frame::ok::<methods::JobsSearch>(
            1,
            &JobsPage {
                items: ws.jobs.iter().take(3).map(|j| j.card.clone()).collect(),
                total: 3,
                offset: 0,
                limit: 50,
                facets: Some(JobFacets {
                    work_mode: vec![FacetCount {
                        value: "remote".into(),
                        label: "Remote".into(),
                        n: 84,
                    }],
                    ruled_out: 37,
                    ..JobFacets::default()
                }),
                rev: 9,
                updated_at: Some(ws.now),
            },
        )
        .unwrap(),
        Frame::ok::<methods::JobsPoints>(
            2,
            &vec![JobPoint {
                key: key.clone(),
                age_days: 1.5,
                score: 88.0,
                state: JobState::New,
            }],
        )
        .unwrap(),
        Frame::ok::<methods::JobsGet>(3, &detail).unwrap(),
        Frame::ok::<methods::BoardsList>(4, &ws.boards).unwrap(),
        Frame::ok::<methods::BoardsResolve>(5, &BoardCandidate::default()).unwrap(),
        Frame::ok::<methods::CompaniesIcons>(
            6,
            &vec![CompanyIcon {
                company_id: "fernway".into(),
                etag: "e1".into(),
                png: Some(Bytes(vec![0x89, b'P', b'N', b'G'])),
            }],
        )
        .unwrap(),
        Frame::ok::<methods::TrackingList>(7, &ws.tracking).unwrap(),
        Frame::ok::<methods::AppsSnapshot>(8, &ws.snapshots[0]).unwrap(),
        Frame::ok::<methods::AppsExport>(
            9,
            &ExportFile {
                file_name: "nostavio-applications.csv".into(),
                mime: "text/csv".into(),
                data: Bytes::from("company,role\n"),
            },
        )
        .unwrap(),
        Frame::ok::<methods::PortalNotesList>(10, &ws.portal_notes).unwrap(),
        Frame::ok::<methods::SessionsList>(11, &ws.sessions).unwrap(),
    ];
    for r in &results {
        rt(r);
    }

    // Events.
    let at = ws.now;
    let events = vec![
        Event::JobsUpdated {
            total: 63,
            new: 4,
            rev: 2,
            updated_at: at,
        },
        Event::JobsMarked {
            cards: vec![job.card.clone()],
        },
        Event::BoardsUpdated(ws.boards.clone()),
        Event::TrackingUpdated(ws.tracking[0].clone()),
        Event::PortalNotesUpdated(ws.portal_notes.clone()),
        Event::SessionsUpdated(ws.sessions.clone()),
        Event::CompanyIconReady {
            company_id: "fernway".into(),
            etag: "e1".into(),
        },
    ];
    for (i, event) in events.into_iter().enumerate() {
        let durable = event.is_durable();
        assert_eq!(
            durable,
            !matches!(event, Event::CompanyIconReady { .. }),
            "{}",
            event.name()
        );
        let seq = if durable { i as u64 + 1 } else { 0 };
        let name = event.name();
        let text = rt(&Frame::Evt { seq, at, event });
        assert!(text.contains(&format!(r#""type":"{name}""#)), "{text}");
    }

    // Before round 3: add links and postings without a source still parse, with the defaults.
    let links: AddLinksParams =
        serde_json::from_value(json!({"links": ["https://careers.fernway.example/jobs/1"]}))
            .unwrap();
    assert_eq!(links.source, AppSource::Link);
    let posts: AddPostingParams =
        serde_json::from_value(json!({"keys": ["greenhouse:fernway:4012345"]})).unwrap();
    assert_eq!(posts.source, AppSource::Pad);
    // Slow calls have their limits.
    assert!(<methods::AppsExport as Method>::TIMEOUT.is_some());
    assert!(<methods::BoardsAdd as Method>::TIMEOUT.is_some());
    assert_eq!(<methods::JobsSearch as Method>::TIMEOUT, None);
}
