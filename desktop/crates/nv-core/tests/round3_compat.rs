//! Rows stored and frames sent before round 3 still parse: `pre_round3.json` was captured from
//! the code as it was before the round-3 fields were added (an `Application` with a proof,
//! `Settings`, `Identity`, `ApplicationProfile`, `Posting`, `BoardRef`).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use nv_core::*;
use serde_json::Value;

fn old() -> Value {
    serde_json::from_str(include_str!("pre_round3.json")).unwrap()
}

#[test]
fn pre_round3_rows_still_parse_with_defaults() {
    let v = old();

    let app: Application = serde_json::from_value(v["application"].clone()).unwrap();
    assert_eq!(app.id, "app-saltmarsh");
    assert_eq!(app.stop_code, None);
    assert_eq!(app.wizard, None);
    let proof = app.proof.as_ref().unwrap();
    assert_eq!(proof.signal, ConfirmSignal::Page);

    let settings: Settings = serde_json::from_value(v["settings"].clone()).unwrap();
    assert_eq!(settings.tracking.no_reply_days, 30);
    assert_eq!(settings.catalog.closed_retention_days, 30);
    assert_eq!(settings.pacing.per_tenant_per_day, 2);
    assert_eq!(settings.pacing.gated_min_gap_secs, 900);
    assert!(settings.boards.iter().all(|b| b.domain.is_none()));

    let identity: Identity = serde_json::from_value(v["identity"].clone()).unwrap();
    assert_eq!(identity.address, MailingAddress::default());
    assert_eq!(identity.phone_device, None);
    assert!(identity.languages.is_empty());
    assert!(identity.education[0].field_of_study.is_empty());
    assert!(identity.education[0].country.is_empty());

    let profile: ApplicationProfile = serde_json::from_value(v["profile"].clone()).unwrap();
    assert_eq!(profile.salary_rule, None);
    assert_eq!(profile.start_rule, None);
    assert!(profile.legal.is_empty());
    assert_eq!(profile.worked_before, WorkedBefore::default());
    assert_eq!(profile.hear_about, "Company careers page");

    let posting: Posting = serde_json::from_value(v["posting"].clone()).unwrap();
    assert_eq!(posting.updated, None);
    assert!(posting.department.is_empty() && posting.offices.is_empty());
    assert!(posting.comp_tiers.is_empty());

    let board: BoardRef = serde_json::from_value(v["boardRef"].clone()).unwrap();
    assert_eq!(board.domain, None);
}

#[test]
fn new_shapes_round_trip() {
    let ws = nv_core::demo::workspace();
    fn rt<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(x: &T) {
        let s = serde_json::to_string(x).unwrap();
        let back: T = serde_json::from_str(&s).unwrap();
        assert_eq!(&back, x, "{s}");
    }
    rt(&ws.view.identity);
    rt(&ws.view.profile);
    rt(&ws.settings);
    for a in &ws.applications {
        rt(a);
    }
    for p in &ws.catalog {
        rt(p);
    }
    for j in &ws.jobs {
        rt(&j.card);
        rt(&j.facts);
        rt(&j.breakdown);
    }
    for t in &ws.tracking {
        rt(t);
    }
    for s in &ws.snapshots {
        rt(s);
    }
    for n in &ws.portal_notes {
        rt(n);
    }
    for s in &ws.sessions {
        rt(s);
    }
    for b in &ws.boards {
        rt(b);
    }
    for c in &ws.companies {
        rt(c);
    }
    rt(&JobFilters::default());
    rt(&TrackingPatch::Outcome {
        outcome: Outcome::Offer,
        at: None,
    });
    rt(&StartRule::Date("2026-12-01".into()));
    // Wire names that the window and the store rely on.
    assert_eq!(
        serde_json::to_value(Portal::SmartRecruiters).unwrap(),
        "smartrecruiters"
    );
    assert_eq!(
        serde_json::to_value(NeedKind::StepHelp).unwrap(),
        "stepHelp"
    );
    assert_eq!(
        serde_json::to_value(StartRule::WeeksAfterOffer(2)).unwrap(),
        serde_json::json!({ "kind": "weeksAfterOffer", "value": 2 })
    );
    let key: PostingKey = "smartrecruiters:acme:123".parse().unwrap();
    assert_eq!(key.portal, Portal::SmartRecruiters);
}
