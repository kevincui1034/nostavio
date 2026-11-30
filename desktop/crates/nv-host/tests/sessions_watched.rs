//! Round 3 correction (supervised first run, enforced): a company site's switches
//! (`Continue by itself`, `Submit on approval`) are switched on only after one watched run there,
//! that is an application on that site submitted with the site's confirmation captured
//! (status `Submitted` with a proof). Before that `sessions.set_trust` refuses with a plain
//! reason; switching off is always allowed; a shared endpoint never continues by itself; every
//! session row carries `watched_run`; and a switch stored before the rule gives nothing by
//! itself (`sessions::trust_for`). Fictional sites only; the test host reaches nothing outside
//! the process.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod periphery_util;

use nv_core::{
    AppStatus, Application, ConfirmSignal, Portal, PortalSession, PostingKey, Proof, SessionState,
    TenantTrust, Timestamp,
};
use nv_host::RunningHost;
use nv_host::ctx::Principal;
use nv_host::services::net::TestOverrides;
use nv_host::services::sessions;
use nv_proto::{ErrorCode, ProtoError};
use periphery_util::*;
use serde_json::json;

const TENANT: &str = "tallowind.wd5";
const OTHER: &str = "brackenridge.wd1";

const ON: TenantTrust = TenantTrust {
    auto_advance: true,
    auto_submit: true,
};
const ADVANCE: TenantTrust = TenantTrust {
    auto_advance: true,
    auto_submit: false,
};
const SUBMIT: TenantTrust = TenantTrust {
    auto_advance: false,
    auto_submit: true,
};
const OFF: TenantTrust = TenantTrust {
    auto_advance: false,
    auto_submit: false,
};

async fn set(
    host: &RunningHost,
    tenant: &str,
    trust: TenantTrust,
) -> Result<PortalSession, ProtoError> {
    let v = nv_host::rpc::dispatch(
        &host.ctx,
        &Principal::Local,
        "sessions.set_trust",
        json!({ "portal": "workday", "tenant": tenant, "trust": trust }),
    )
    .await?;
    Ok(serde_json::from_value(v).unwrap())
}

async fn list(host: &RunningHost) -> Vec<PortalSession> {
    let v = nv_host::rpc::dispatch(&host.ctx, &Principal::Local, "sessions.list", json!({}))
        .await
        .unwrap();
    serde_json::from_value(v).unwrap()
}

/// An earlier application on a Workday company site (`{site}.wd5` from the board), as a run
/// leaves it.
fn earlier(id: &str, board: &str, status: AppStatus, proof: bool) -> Application {
    Application {
        id: id.into(),
        posting: PostingKey::new(Portal::Workday, board, id),
        company: "Tallowind".into(),
        role: "Platform Engineer".into(),
        status,
        proof: proof.then(|| Proof {
            confirmation_id: Some("A-1".into()),
            submitted_at: Timestamp::from_unix(1_700_000_000),
            host: "tallowind.wd5.myworkdayjobs.example".into(),
            resume_file: "resume.pdf".into(),
            answers: Vec::new(),
            fingerprint: "f0".into(),
            headline: "Application submitted".into(),
            signal: ConfirmSignal::Page,
        }),
        created: Timestamp::from_unix(1_700_000_000),
        updated: Timestamp::from_unix(1_700_000_000),
        ..Application::default()
    }
}

fn refused_unwatched(r: Result<PortalSession, ProtoError>) {
    let e = r.expect_err("switched on before a watched run");
    assert_eq!(e.code, ErrorCode::Conflict, "{e:?}");
    assert!(e.message.contains("Watch one run"), "{}", e.message);
}

#[tokio::test]
async fn a_switch_turns_on_only_after_one_watched_run() {
    let (_dir, host) = host(TestOverrides::default()).await;

    // Never run there: both switches are refused, alone or together, with the plain reason.
    refused_unwatched(set(&host, TENANT, ADVANCE).await);
    refused_unwatched(set(&host, TENANT, SUBMIT).await);
    refused_unwatched(set(&host, TENANT, ON).await);
    // Off is always allowed (it creates the row, unwatched).
    let off = set(&host, TENANT, OFF).await.unwrap();
    assert_eq!(off.trust, OFF);
    assert!(!off.watched_run);
    let row = list(&host)
        .await
        .into_iter()
        .find(|s| s.tenant == TENANT)
        .unwrap();
    assert!(!row.watched_run, "{row:?}");

    // Not a watched run: sent without a captured confirmation, still in flight, or on another
    // company site.
    {
        let store = host.ctx.store().unwrap();
        store
            .upsert_application(&earlier(
                "app-noproof",
                "tallowind.wd5.careers",
                AppStatus::Submitted,
                false,
            ))
            .unwrap();
        store
            .upsert_application(&earlier(
                "app-ready",
                "tallowind.wd5.careers",
                AppStatus::ReadyToSubmit,
                true,
            ))
            .unwrap();
        store
            .upsert_application(&earlier(
                "app-other",
                "brackenridge.wd1.jobs",
                AppStatus::Submitted,
                true,
            ))
            .unwrap();
    }
    refused_unwatched(set(&host, TENANT, ADVANCE).await);
    refused_unwatched(set(&host, TENANT, SUBMIT).await);

    // One application there submitted with its confirmation captured: the site qualifies.
    host.ctx
        .store()
        .unwrap()
        .upsert_application(&earlier(
            "app-watched",
            "tallowind.wd5.careers",
            AppStatus::Submitted,
            true,
        ))
        .unwrap();
    let rows = list(&host).await;
    assert!(
        rows.iter()
            .find(|s| s.tenant == TENANT)
            .unwrap()
            .watched_run
    );
    let on = set(&host, TENANT, ON).await.unwrap();
    assert_eq!(on.trust, ON);
    assert!(on.watched_run);
    assert_eq!(sessions::trust_for(&host.ctx, Portal::Workday, TENANT), ON);

    // Off is always allowed, one switch or both.
    assert_eq!(set(&host, TENANT, SUBMIT).await.unwrap().trust, SUBMIT);
    assert_eq!(set(&host, TENANT, OFF).await.unwrap().trust, OFF);

    // The other site had its own watched run; a third, never run, is still refused.
    assert_eq!(set(&host, OTHER, ADVANCE).await.unwrap().trust, ADVANCE);
    refused_unwatched(set(&host, "fernhollow.wd3", SUBMIT).await);
    host.shutdown().await;
}

#[tokio::test]
async fn a_shared_endpoint_never_continues_by_itself_even_after_a_watched_run() {
    let (_dir, host) = host(TestOverrides::default()).await;
    {
        let store = host.ctx.store().unwrap();
        store
            .upsert_session(&PortalSession {
                portal: Portal::Workday,
                tenant: TENANT.into(),
                state: SessionState::SignedIn,
                shared_endpoint: true,
                ..PortalSession::default()
            })
            .unwrap();
    }
    // Before a watched run: the shared endpoint keeps its own reason for `Continue by itself`.
    let e = set(&host, TENANT, ADVANCE).await.unwrap_err();
    assert!(e.message.contains("same address"), "{}", e.message);
    refused_unwatched(set(&host, TENANT, SUBMIT).await);

    host.ctx
        .store()
        .unwrap()
        .upsert_application(&earlier(
            "app-watched",
            "tallowind.wd5.careers",
            AppStatus::Submitted,
            true,
        ))
        .unwrap();
    // After one: still never `Continue by itself`; `Submit on approval` may be switched on.
    let e = set(&host, TENANT, ON).await.unwrap_err();
    assert!(e.message.contains("same address"), "{}", e.message);
    let s = set(&host, TENANT, SUBMIT).await.unwrap();
    assert_eq!(s.trust, SUBMIT);
    assert!(s.watched_run && s.shared_endpoint);
    assert_eq!(set(&host, TENANT, OFF).await.unwrap().trust, OFF);
    host.shutdown().await;
}

/// A switch stored before the rule (or written around it) gives nothing by itself until the
/// site has had a watched run.
#[tokio::test]
async fn a_stored_switch_does_nothing_without_a_watched_run() {
    let (_dir, host) = host(TestOverrides::default()).await;
    host.ctx
        .store()
        .unwrap()
        .set_trust(Portal::Workday, TENANT, ON)
        .unwrap();
    assert_eq!(sessions::trust_for(&host.ctx, Portal::Workday, TENANT), OFF);
    host.ctx
        .store()
        .unwrap()
        .upsert_application(&earlier(
            "app-watched",
            "tallowind.wd5.careers",
            AppStatus::Submitted,
            true,
        ))
        .unwrap();
    assert_eq!(sessions::trust_for(&host.ctx, Portal::Workday, TENANT), ON);
    host.shutdown().await;
}
