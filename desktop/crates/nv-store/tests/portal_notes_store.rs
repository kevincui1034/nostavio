//! Round 3 portal notes and sessions (`nv_store::portal_notes`): what is replayed (accepted,
//! the site's own first, then the portal's), de-duplication by content, decisions, removal,
//! and the trust switch with the shared-endpoint guard. Fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use nv_core::{
    Portal, PortalNote, PortalNoteKind, PortalNoteSource, PortalNoteState, PortalSession,
    SessionState, TenantTrust, Timestamp,
};
use nv_store::{Store, StoreError};

fn at(secs: i64) -> Timestamp {
    Timestamp::from_unix(1_800_000_000 + secs)
}

fn note(id: &str, tenant: &str, text: &str, state: PortalNoteState, secs: i64) -> PortalNote {
    PortalNote {
        id: id.into(),
        portal: Portal::Workday,
        tenant: tenant.into(),
        kind: PortalNoteKind::Widget,
        state,
        source: PortalNoteSource::Agent,
        field: "Country".into(),
        text: text.into(),
        created: at(secs),
        ..PortalNote::default()
    }
}

#[test]
fn accepted_notes_are_the_sites_own_then_the_portals() {
    let s = Store::open_in_memory().unwrap();
    use PortalNoteState::*;
    for n in [
        note("a", "tallowind.wd5", "site, old", Accepted, 1),
        note("b", "tallowind.wd5", "site, new", Accepted, 5),
        note("c", "", "portal-wide, newest", Accepted, 9),
        note("d", "other.wd1", "another site", Accepted, 7),
        note("e", "tallowind.wd5", "proposed", Proposed, 8),
        note("f", "tallowind.wd5", "rejected", Rejected, 8),
    ] {
        s.upsert_portal_note(&n).unwrap();
    }
    let mut icims = note("g", "tallowind.wd5", "another portal", Accepted, 9);
    icims.portal = Portal::Icims;
    s.upsert_portal_note(&icims).unwrap();

    let ids = |tenant: &str, limit: u32| -> Vec<String> {
        s.accepted_notes(Portal::Workday, tenant, limit)
            .unwrap()
            .into_iter()
            .map(|n| n.id)
            .collect()
    };
    assert_eq!(ids("tallowind.wd5", 12), ["b", "a", "c"]);
    // A small limit keeps the most specific.
    assert_eq!(ids("tallowind.wd5", 2), ["b", "a"]);
    assert_eq!(ids("other.wd1", 12), ["d", "c"]);
    assert_eq!(ids("unknown.wd3", 12), ["c"]);
    assert_eq!(ids("", 12), ["c"]);
    assert!(
        s.accepted_notes(Portal::Oracle, "tallowind.wd5", 12)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_same_fact_seen_again_is_counted_not_repeated() {
    let s = Store::open_in_memory().unwrap();
    let mut first = note(
        "",
        "tallowind.wd5",
        "Opens a  search list",
        PortalNoteState::Accepted,
        1,
    );
    // A new note is always proposed, whatever the caller said.
    let stored = s.observe_note(&first).unwrap();
    assert_eq!(stored.state, PortalNoteState::Proposed);
    assert!(!stored.id.is_empty(), "an id is given");
    assert_eq!(stored.seen, 0);

    // Same content (case and spacing aside): seen + 1, one row.
    first.text = "opens a search list".into();
    first.field = "COUNTRY".into();
    first.id = "other-id".into();
    let again = s.observe_note(&first).unwrap();
    assert_eq!(again.id, stored.id);
    assert_eq!(again.seen, 1);
    let again = s.observe_note(&first).unwrap();
    assert_eq!(again.seen, 2);
    assert_eq!(s.portal_notes().unwrap().len(), 1);

    // A different field, tenant or kind is a different fact.
    let mut other_field = first.clone();
    other_field.field = "State".into();
    other_field.id = "n2".into();
    assert_eq!(s.observe_note(&other_field).unwrap().id, "n2");
    let mut other_tenant = first.clone();
    other_tenant.tenant = "other.wd1".into();
    other_tenant.id = "n3".into();
    assert_eq!(s.observe_note(&other_tenant).unwrap().id, "n3");
    let mut other_kind = first.clone();
    other_kind.kind = PortalNoteKind::OptionName;
    other_kind.id = "n4".into();
    assert_eq!(s.observe_note(&other_kind).unwrap().id, "n4");
    assert_eq!(s.portal_notes().unwrap().len(), 4);

    // A rejected fact seen again stays rejected.
    s.decide_portal_note(&stored.id, false, at(20)).unwrap();
    let seen = s.observe_note(&first).unwrap();
    assert_eq!(seen.state, PortalNoteState::Rejected);
    assert_eq!(seen.seen, 3);
}

#[test]
fn decisions_and_removal() {
    let s = Store::open_in_memory().unwrap();
    s.upsert_portal_note(&note("a", "t", "one", PortalNoteState::Proposed, 1))
        .unwrap();
    s.upsert_portal_note(&note("b", "t", "two", PortalNoteState::Proposed, 2))
        .unwrap();
    let a = s.decide_portal_note("a", true, at(10)).unwrap();
    assert_eq!(a.state, PortalNoteState::Accepted);
    assert_eq!(a.decided, Some(at(10)));
    assert_eq!(s.portal_note("a").unwrap(), Some(a.clone()));
    let ids = |st: PortalNoteState| -> Vec<String> {
        s.portal_notes_in(st)
            .unwrap()
            .into_iter()
            .map(|n| n.id)
            .collect()
    };
    assert_eq!(ids(PortalNoteState::Accepted), ["a"]);
    assert_eq!(ids(PortalNoteState::Proposed), ["b"]);
    let b = s.decide_portal_note("b", false, at(11)).unwrap();
    assert_eq!(b.state, PortalNoteState::Rejected);
    assert_eq!(ids(PortalNoteState::Rejected), ["b"]);
    assert!(ids(PortalNoteState::Proposed).is_empty());

    s.remove_portal_note("a").unwrap();
    assert_eq!(s.portal_note("a").unwrap(), None);
    assert!(matches!(
        s.remove_portal_note("a"),
        Err(StoreError::NotFound { .. })
    ));
    assert!(matches!(
        s.decide_portal_note("nope", true, at(1)),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn trust_is_set_per_site_and_guarded() {
    let s = Store::open_in_memory().unwrap();
    // A missing session is created Unknown.
    let on = TenantTrust {
        auto_advance: true,
        auto_submit: true,
    };
    let sess = s.set_trust(Portal::Workday, "tallowind.wd5", on).unwrap();
    assert_eq!(sess.state, SessionState::Unknown);
    assert_eq!(sess.trust, on);
    assert_eq!(
        s.session(Portal::Workday, "tallowind.wd5").unwrap(),
        Some(sess)
    );

    // A shared endpoint: never continue by itself; submit-on-approval may still be set.
    s.upsert_session(&PortalSession {
        portal: Portal::Avature,
        tenant: "careers.brackenridge.example".into(),
        state: SessionState::SignedIn,
        shared_endpoint: true,
        ..PortalSession::default()
    })
    .unwrap();
    assert!(matches!(
        s.set_trust(Portal::Avature, "careers.brackenridge.example", on),
        Err(StoreError::Conflict(_))
    ));
    let kept = s
        .session(Portal::Avature, "careers.brackenridge.example")
        .unwrap()
        .unwrap();
    assert_eq!(kept.trust, TenantTrust::default());
    let submit_only = TenantTrust {
        auto_advance: false,
        auto_submit: true,
    };
    let sess = s
        .set_trust(Portal::Avature, "careers.brackenridge.example", submit_only)
        .unwrap();
    assert_eq!(sess.trust, submit_only);
    assert_eq!(
        sess.state,
        SessionState::SignedIn,
        "the sign-in state stays"
    );
    // Switching off always works.
    let off = s
        .set_trust(
            Portal::Avature,
            "careers.brackenridge.example",
            TenantTrust::default(),
        )
        .unwrap();
    assert_eq!(off.trust, TenantTrust::default());
}
