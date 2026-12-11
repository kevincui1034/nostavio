//! Authorization: every wire method has a rule, and the rules give each principal exactly what
//! the plan says. Listener addresses: only loopback and Tailscale, never `0.0.0.0` or a LAN.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

mod periphery_util;

use std::net::SocketAddr;

use nv_host::ctx::Principal;
use nv_host::rpc::{ACCESS, Access, access, authorize};
use nv_host::services::net::{TestOverrides, detect_tailscale, is_tailscale_ip, is_tailscale_v4};
use nv_proto::*;
use periphery_util::*;
use serde_json::json;

/// The decision for every method, written out so a change to the table shows up here.
const EXPECTED: &[(&str, Access)] = &[
    ("hello", Access::PreAuth),
    ("prove", Access::PreAuth),
    ("pair.begin", Access::PreAuth),
    ("pair.start", Access::LocalOnly),
    ("pair.confirm", Access::LocalOnly),
    ("devices.revoke", Access::LocalOnly),
    ("setup.chrome_profile", Access::LocalOnly),
    // Installing Claude Code and opening its sign-in start a program on the host PC.
    ("setup.install_claude", Access::LocalOnly),
    ("setup.sign_in_claude", Access::LocalOnly),
    ("bank.import_resume", Access::LocalOnly),
    ("bank.rebuild_template", Access::LocalOnly),
    ("repos.connect", Access::PairedNoHostPath),
    ("website.set_token", Access::LocalOnly),
    // Web view: linking this PC to an account on the website, and undoing it.
    ("website.link_start", Access::LocalOnly),
    ("website.link_view", Access::LocalOnly),
    ("website.link_cancel", Access::LocalOnly),
    ("website.unlink", Access::LocalOnly),
    ("website.github_offer", Access::LocalOnly),
    // Round 3: a company domain and a site's trust are the host PC's to set.
    ("boards.add", Access::PairedNoDomain),
    ("companies.set_domain", Access::LocalOnly),
    ("sessions.set_trust", Access::LocalOnly),
    // Round 5: a device uploads its files and never scans this PC or sets the scan rules;
    // the chat permissions are the host PC's.
    ("import.read", Access::PairedUploadOnly),
    ("import.read_with_ai", Access::PairedUploadOnly),
    ("import.find_projects", Access::LocalOnly),
    ("import.stop_find", Access::LocalOnly),
    ("rules.set", Access::PairedNoScan),
    ("rules.reset", Access::PairedNoScan),
    ("rules.import", Access::PairedNoScan),
    ("agent_perms.set", Access::LocalOnly),
    // Round 6: the confinement check runs agents on this PC and its pass lets one fill forms.
    ("automation.check_confinement", Access::LocalOnly),
    ("automation.cancel_check", Access::LocalOnly),
];

#[test]
fn every_method_has_a_rule() {
    for name in METHOD_NAMES {
        assert!(access(name).is_some(), "{name} has no authorization rule");
    }
    for (name, _) in ACCESS {
        assert!(METHOD_NAMES.contains(name), "{name} is not a wire method");
    }
    let mut names: Vec<_> = ACCESS.iter().map(|(n, _)| *n).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), ACCESS.len(), "a method is listed twice");
    assert_eq!(ACCESS.len(), METHOD_NAMES.len());
    for (name, rule) in EXPECTED {
        assert_eq!(access(name), Some(*rule), "{name}");
    }
    // Everything not singled out above is open to paired devices.
    for name in METHOD_NAMES {
        if !EXPECTED.iter().any(|(n, _)| n == name) {
            assert_eq!(access(name), Some(Access::Paired), "{name}");
        }
    }
    assert_eq!(access("nope.nothing"), None);
}

#[test]
fn walk_every_method_for_every_principal() {
    let device = Principal::Device("dev-1".into());
    let empty = json!({});
    for name in METHOD_NAMES {
        let rule = access(name).unwrap();
        let before = authorize(None, name, &empty);
        let as_local = authorize(Some(&Principal::Local), name, &empty);
        let as_device = authorize(Some(&device), name, &empty);
        match rule {
            Access::PreAuth => {
                assert!(before.is_ok(), "{name} before auth");
                assert_eq!(as_local.unwrap_err().code, ErrorCode::BadRequest, "{name}");
                assert_eq!(as_device.unwrap_err().code, ErrorCode::BadRequest, "{name}");
            }
            Access::Paired => {
                assert_eq!(before.unwrap_err().code, ErrorCode::Unauthorized, "{name}");
                assert!(as_local.is_ok(), "{name} for the window");
                assert!(as_device.is_ok(), "{name} for a device");
            }
            Access::LocalOnly => {
                assert_eq!(before.unwrap_err().code, ErrorCode::Unauthorized, "{name}");
                assert!(as_local.is_ok(), "{name} for the window");
                assert_eq!(as_device.unwrap_err().code, ErrorCode::Forbidden, "{name}");
            }
            Access::PairedNoHostPath
            | Access::PairedNoDomain
            | Access::PairedUploadOnly
            | Access::PairedNoScan => {
                assert_eq!(before.unwrap_err().code, ErrorCode::Unauthorized, "{name}");
                assert!(as_local.is_ok(), "{name} for the window");
                // Unreadable params are refused for a device.
                assert_eq!(as_device.unwrap_err().code, ErrorCode::Forbidden, "{name}");
            }
        }
    }
    // Unknown methods are refused for everyone.
    for who in [None, Some(&Principal::Local), Some(&device)] {
        assert_eq!(
            authorize(who, "sys.reboot", &empty).unwrap_err().code,
            ErrorCode::UnknownMethod
        );
    }
}

#[test]
fn a_device_cannot_name_a_host_path() {
    let device = Principal::Device("dev-1".into());
    let local_folder = json!({ "source": "C:\\Users\\someone\\code\\app", "kind": "local" });
    let file_url = json!({ "source": "file:///C:/Windows/win.ini", "kind": "github" });
    let ssh = json!({ "source": "git@example.com:a/b.git", "kind": "github" });
    let https = json!({ "source": "https://github.com/example/app", "kind": "github" });
    for p in [&local_folder, &file_url, &ssh] {
        assert_eq!(
            authorize(Some(&device), "repos.connect", p)
                .unwrap_err()
                .code,
            ErrorCode::Forbidden
        );
        assert!(authorize(Some(&Principal::Local), "repos.connect", p).is_ok());
    }
    assert!(authorize(Some(&device), "repos.connect", &https).is_ok());
}

/// Round 3: `boards.add` from a paired device may add a board but never name the company's
/// domain (it decides which site the host fetches an icon from); the window may.
#[test]
fn a_device_cannot_name_a_company_domain() {
    let device = Principal::Device("dev-1".into());
    let with_domain =
        json!({ "url": "https://boards.greenhouse.io/acme", "domain": "acme.example" });
    let blank_domain = json!({ "url": "https://boards.greenhouse.io/acme", "domain": "  " });
    let without = json!({ "url": "https://boards.greenhouse.io/acme", "company": "Acme" });
    let null_domain = json!({ "url": "https://boards.greenhouse.io/acme", "domain": null });
    assert_eq!(
        authorize(Some(&device), "boards.add", &with_domain)
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    assert!(authorize(Some(&Principal::Local), "boards.add", &with_domain).is_ok());
    for p in [&blank_domain, &without, &null_domain] {
        assert!(authorize(Some(&device), "boards.add", p).is_ok(), "{p}");
    }
    // The other round-3 settings are refused outright from a device.
    for m in ["companies.set_domain", "sessions.set_trust"] {
        assert_eq!(
            authorize(Some(&device), m, &json!({})).unwrap_err().code,
            ErrorCode::Forbidden,
            "{m}"
        );
    }
}

/// Round 3: the refusal holds through the router too (a device's `boards.add` with a domain
/// never reaches the service). The host is a test host: its feed is the offline `FakeFeed`
/// (`Inject::offline`), so the service's one listing request never leaves the process.
#[tokio::test]
async fn the_router_refuses_a_device_domain() {
    let (_dir, host) = host(TestOverrides::default()).await;
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    let device = Principal::Device("dev-1".into());
    let err = nv_host::rpc::dispatch(
        &host.ctx,
        &device,
        "boards.add",
        json!({ "url": "https://boards.greenhouse.io/acme", "domain": "acme.example" }),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    let stored = |ctx: &std::sync::Arc<nv_host::ctx::HostCtx>| {
        ctx.store()
            .unwrap()
            .board(nv_core::Portal::Greenhouse, "acme")
            .unwrap()
    };
    assert!(stored(&host.ctx).is_none(), "a refused add stores nothing");
    // Without a domain it reaches the service: the board is checked through the feed (an empty
    // board on the offline feed), stored as the user's, with no domain.
    let added = nv_host::rpc::dispatch(
        &host.ctx,
        &device,
        "boards.add",
        json!({ "url": "https://boards.greenhouse.io/acme" }),
    )
    .await
    .unwrap();
    let added: nv_core::BoardStatus = serde_json::from_value(added).unwrap();
    assert_eq!(added.portal, nv_core::Portal::Greenhouse);
    assert_eq!(added.board, "acme");
    assert_eq!(added.source, nv_core::BoardSource::User);
    assert_eq!(added.domain, None, "a device never names the domain");
    assert_eq!(added.open_count, 0);
    assert_eq!(stored(&host.ctx).unwrap().domain, None);
    host.shutdown().await;
}

#[test]
fn tailscale_ranges() {
    assert!(is_tailscale_v4([100, 64, 0, 1].into()));
    assert!(!is_tailscale_v4([100, 128, 0, 1].into()));
    assert!(!is_tailscale_v4([192, 168, 0, 1].into()));
}

/// Runs the real `tailscale ip -4` (read only, nothing is bound). Whatever it says must be a
/// Tailscale address or a clear error.
#[tokio::test]
async fn real_tailscale_detection_is_safe() {
    match detect_tailscale().await {
        Ok(ip) => assert!(is_tailscale_v4(ip), "{ip}"),
        Err(e) => assert!(e.to_string().contains("Tailscale"), "{e}"),
    }
}

fn check_addrs(addrs: &[String]) {
    assert!(!addrs.is_empty());
    for a in addrs {
        let sa: SocketAddr = a.parse().unwrap();
        let ip = sa.ip();
        assert!(!ip.is_unspecified(), "{a} is a wildcard address");
        assert!(
            ip.is_loopback() || is_tailscale_ip(ip),
            "{a} is neither loopback nor Tailscale"
        );
    }
}

#[tokio::test]
async fn only_loopback_and_the_device_address_are_bound() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (client, _events) = local(&host).await;
    let before = client.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert_eq!(before.listen_addrs, vec![host.addr.to_string()]);
    assert_eq!(before.tailscale_addr, None, "no listener until pairing");
    check_addrs(&before.listen_addrs);

    client.call::<methods::PairStart>(Empty {}).await.unwrap();
    let during = client.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert_eq!(during.listen_addrs.len(), 2, "{:?}", during.listen_addrs);
    check_addrs(&during.listen_addrs);
    let dev = device_addr(&host).to_string();
    assert_eq!(during.tailscale_addr.as_deref(), Some(dev.as_str()));
    assert!(during.listen_addrs.contains(&dev));

    // A `sys.updated` from another service (pausing the queue) carries the live listeners too.
    let mut rx = host.ctx.bus.subscribe();
    host.ctx.services.queue.set_paused(&host.ctx, true);
    let pushed = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Ok(env) = rx.recv().await
                && let Event::SysUpdated(s) = env.event
            {
                return s;
            }
        }
    })
    .await
    .unwrap();
    assert!(pushed.queue.paused);
    assert_eq!(pushed.tailscale_addr.as_deref(), Some(dev.as_str()));
    assert_eq!(pushed.listen_addrs, during.listen_addrs);
    host.ctx.services.queue.set_paused(&host.ctx, false);
    client.close();
    host.shutdown().await;
}

#[tokio::test]
async fn pairing_says_clearly_when_tailscale_is_absent() {
    let (_dir, host) = host(TestOverrides {
        no_tailscale: true,
        ..TestOverrides::default()
    })
    .await;
    let (client, _events) = local(&host).await;
    let err = client
        .call::<methods::PairStart>(Empty {})
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Unavailable), "{err}");
    assert!(
        err.to_string().contains("Tailscale is not installed"),
        "{err}"
    );
    let st = client.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert_eq!(st.listen_addrs, vec![host.addr.to_string()]);
    assert_eq!(st.tailscale_addr, None);
    client.close();
    host.shutdown().await;
}
