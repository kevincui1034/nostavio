//! The host skeleton end to end: a demo host on a temp folder, the real nv-proto client.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::time::Duration;

use futures::StreamExt;
use nv_core::AppStatus;
use nv_host::ctx::Principal;
use nv_host::{HostConfig, start};
use nv_proto::*;

async fn demo_host() -> (tempfile::TempDir, nv_host::RunningHost) {
    let dir = tempfile::tempdir().unwrap();
    let host = start(HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        demo: true,
        port: 0,
        ..HostConfig::default()
    })
    .await
    .unwrap();
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    (dir, host)
}

#[tokio::test]
async fn serves_the_demo_workspace() {
    let (_dir, host) = demo_host().await;
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    assert_eq!(ep.addr, host.addr.to_string());
    let (client, mut events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();
    assert!(client.welcome().unwrap().demo);

    let status = client.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert!(status.demo);
    assert_eq!(status.queue.queued, 1);
    // Fernway, Glasswing (a version to approve), Kestrel, Pinecrest, Tallowind (a step).
    assert_eq!(status.queue.needs_you, 5);
    assert_eq!(status.catalog.state, nv_core::CatalogState::Idle);
    assert!(status.resume_imported);
    assert_eq!(status.listen_addrs, vec![ep.addr.clone()]);
    assert_eq!(status.claude.method.as_deref(), Some("subscription"));

    let all = client
        .call::<methods::AppsList>(AppsListParams::default())
        .await
        .unwrap();
    assert_eq!(all.total, 14);
    assert_eq!(all.items[0].id, "app-fernway");
    // The listing fields are filled by the host.
    let by_id = |id: &str| all.items.iter().find(|a| a.id == id).unwrap();
    assert_eq!(by_id("app-halden").queue_position, Some(1));
    assert_eq!(by_id("app-fernway").queue_position, None);
    assert_eq!(
        by_id("app-loomstack").grant_name.as_deref(),
        Some("Thursday batch")
    );
    let needs = client
        .call::<methods::AppsList>(AppsListParams {
            filter: AppFilter::NeedsYou,
            page: 0,
            size: 0,
        })
        .await
        .unwrap();
    assert_eq!(needs.total, 5);
    let sent = client
        .call::<methods::AppsList>(AppsListParams {
            filter: AppFilter::Sent,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(
        sent.items
            .iter()
            .all(|a| matches!(a.status, AppStatus::Submitting | AppStatus::Submitted))
    );

    let roles = client
        .call::<methods::RolesList>(RolesListParams { page: 0, size: 5 })
        .await
        .unwrap();
    // Nine boards (Glasswing's too), eight ranked roles.
    assert_eq!((roles.total, roles.items.len(), roles.boards), (8, 5, 9));
    assert!(roles.updated_at.is_some());

    let bank = client.call::<methods::BankGet>(Empty {}).await.unwrap();
    assert_eq!(bank.view.identity.name, "Juno Marsh");
    assert_eq!(bank.versions.len(), 3);
    assert!(!bank.view.resume_imports.is_empty());
    let grants = client.call::<methods::GrantsList>(Empty {}).await.unwrap();
    assert_eq!(grants.len(), 1);
    let default_page = client
        .call::<methods::RolesList>(RolesListParams { page: 0, size: 0 })
        .await
        .unwrap();
    assert_eq!(default_page.size, ROLES_PAGE_SIZE);
    // The demo's versions have no PDF on disk: a clean not-found, never a panic or a path.
    let err = client
        .call::<methods::VersionsPdf>(VersionIdParams {
            version_id: "v-platform".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound));

    assert_eq!(
        client
            .call::<methods::DevicesList>(Empty {})
            .await
            .unwrap()
            .len(),
        1
    );
    let usage = client.call::<methods::UsageGet>(Empty {}).await.unwrap();
    assert!(usage.total.total_tokens() > 0);

    let mut settings = client.call::<methods::SettingsGet>(Empty {}).await.unwrap();
    settings.reuse_slack = 2;
    let saved = client
        .call::<methods::SettingsSet>(SettingsSetParams {
            settings: settings.clone(),
        })
        .await
        .unwrap();
    assert_eq!(saved, settings);

    // Terminals are served (also on the demo workspace): open one, see it listed, close it.
    let session = client
        .call::<methods::TermOpen>(TermOpenParams {
            cols: 80,
            rows: 24,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(session.alive);
    assert_eq!((session.cols, session.rows), (80, 24));
    let listed = client.call::<methods::TermList>(Empty {}).await.unwrap();
    assert!(listed.iter().any(|s| s.id == session.id));
    client
        .call::<methods::TermClose>(TermIdParams {
            session_id: session.id.clone(),
        })
        .await
        .unwrap();

    // A published durable event reaches the subscriber with a journal seq.
    let app = all.items[0].clone();
    let env = host
        .ctx
        .bus
        .publish(Event::AppUpdated(app.clone()), host.ctx.now())
        .unwrap();
    assert!(env.seq >= 1);
    let got = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match events.next().await {
                // The terminal opened above reports its output and its end.
                Some(StreamItem::Event(e))
                    if matches!(e.event, Event::TermOutput { .. } | Event::TermClosed { .. }) =>
                {
                    continue;
                }
                Some(StreamItem::Event(e)) => return e,
                Some(_) => continue,
                None => panic!("stream ended"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(got.seq, env.seq);
    assert_eq!(got.event, Event::AppUpdated(app));

    client.close();
    let endpoint = host.endpoint_path();
    host.shutdown().await;
    assert!(!endpoint.exists(), "host.json removed on shutdown");
}

#[tokio::test]
async fn bad_token_and_single_instance() {
    let (dir, host) = demo_host().await;
    let err = Client::connect(&host.addr.to_string(), Auth::LocalToken("nope".into()))
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Auth(_)), "{err:?}");
    let second = start(HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        demo: false,
        port: 0,
        ..HostConfig::default()
    })
    .await;
    assert!(
        second.is_err(),
        "a second host on the same data folder must refuse to start"
    );
    host.shutdown().await;
}

#[tokio::test]
async fn every_method_is_routed() {
    let (_dir, host) = demo_host().await;
    for name in METHOD_NAMES {
        if is_pre_auth(name) || *name == methods::Subscribe::NAME {
            continue;
        }
        let r =
            nv_host::rpc::dispatch(&host.ctx, &Principal::Local, name, serde_json::json!({})).await;
        if let Err(e) = r {
            assert_ne!(e.code, ErrorCode::UnknownMethod, "{name} is not routed");
        }
    }
    host.shutdown().await;
}

#[tokio::test]
async fn reconnect_replays_missed_events() {
    let (_dir, host) = demo_host().await;
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    let (client, _events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();
    let head = client.welcome().unwrap().head_seq;
    client.close();
    // Two events while nobody listens.
    let app = host
        .ctx
        .store()
        .unwrap()
        .application("app-halden")
        .unwrap()
        .unwrap();
    host.ctx
        .bus
        .publish(Event::AppUpdated(app.clone()), host.ctx.now())
        .unwrap();
    host.ctx
        .bus
        .publish(
            Event::NeedCleared {
                application_id: app.id.clone(),
                need_id: "x".into(),
            },
            host.ctx.now(),
        )
        .unwrap();
    let missed = host.ctx.bus.replay(head, 100).unwrap();
    assert_eq!(missed.len(), 2);
    assert_eq!(missed[0].event.name(), "app.updated");
    host.shutdown().await;
}

/// Round 3: the demo host serves the catalog, boards, icons, tracking, the snapshot, notes and
/// sessions from the store, and marks the Jobs page seen.
#[tokio::test]
async fn serves_the_round3_demo_reads() {
    let (_dir, host) = demo_host().await;
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    let (client, _events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();
    let ws = nv_core::demo::workspace();

    let page = client
        .call::<methods::JobsSearch>(JobsSearchParams {
            limit: 10,
            ..JobsSearchParams::default()
        })
        .await
        .unwrap();
    assert_eq!(page.items.len(), 10);
    assert!(page.total >= 30, "{}", page.total);
    assert!(
        page.items
            .iter()
            .all(|c| c.hard_rule.is_none() && !c.closed)
    );
    assert!(page.items.windows(2).all(|w| w[0].fit >= w[1].fit));
    let next = client
        .call::<methods::JobsSearch>(JobsSearchParams {
            offset: 10,
            limit: 10,
            ..JobsSearchParams::default()
        })
        .await
        .unwrap();
    assert_eq!(next.total, page.total);
    assert!(next.items.iter().all(|c| !page.items.contains(c)));
    let found = client
        .call::<methods::JobsSearch>(JobsSearchParams {
            query: "glassw".into(),
            ..JobsSearchParams::default()
        })
        .await
        .unwrap();
    assert!(found.total >= 1);
    assert!(
        found
            .items
            .iter()
            .all(|c| c.company == "Glasswing Analytics")
    );

    let key = page.items[0].key.clone();
    let detail = client
        .call::<methods::JobsGet>(JobKeyParams { key: key.clone() })
        .await
        .unwrap();
    assert_eq!(detail.card.key, key);
    assert!(!detail.sections.is_empty());
    assert!(detail.url.contains(".example/"));
    assert!(
        detail
            .siblings
            .iter()
            .all(|s| s.company_id == detail.card.company_id)
    );
    let err = client
        .call::<methods::JobsGet>(JobKeyParams {
            key: "greenhouse:nowhere:1".parse().unwrap(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound));

    let boards = client.call::<methods::BoardsList>(Empty {}).await.unwrap();
    assert_eq!(boards.len(), ws.boards.len());
    let icons = client
        .call::<methods::CompaniesIcons>(CompanyIconsParams {
            ids: vec!["fernway".into(), "nobody".into()],
        })
        .await
        .unwrap();
    // The demo serves its drawn marks from the cache (never fetched); an unknown id has none.
    assert_eq!(icons.len(), 2);
    let mark: &[u8] = include_bytes!("../../../fixtures/icons/fernway.png");
    assert_eq!(icons[0].company_id, "fernway");
    assert_eq!(icons[0].png.as_ref().map(|b| b.0.as_slice()), Some(mark));
    assert_eq!(icons[0].etag, nv_host::services::companies::icon_etag(mark));
    assert_eq!(icons[1].company_id, "nobody");
    assert_eq!(icons[1].png, None);
    assert_eq!(icons[1].etag, "");

    let tracking = client
        .call::<methods::TrackingList>(Empty {})
        .await
        .unwrap();
    assert_eq!(tracking.len(), ws.applications.len());
    let snap = client
        .call::<methods::AppsSnapshot>(AppIdParams {
            application_id: "app-saltmarsh".into(),
        })
        .await
        .unwrap();
    assert!(snap.frozen);
    let notes = client
        .call::<methods::PortalNotesList>(Empty {})
        .await
        .unwrap();
    assert_eq!(notes.len(), 3);
    let sessions = client
        .call::<methods::SessionsList>(Empty {})
        .await
        .unwrap();
    assert_eq!(sessions.len(), 2);

    // `jobs.seen`: nothing is new after it.
    client.call::<methods::JobsSeen>(Empty {}).await.unwrap();
    assert_eq!(host.ctx.store().unwrap().jobs_new_count().unwrap(), 0);
    client.close();
    host.shutdown().await;
}
