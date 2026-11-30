//! Round 3: the board fields the catalog derives facts from (§2.1), read from the fictional
//! fixtures, tolerant of every missing or null field; and the facts derived from them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::{
    BoardRef, EmploymentType, Portal, Posting, Seniority, Timestamp, facts::derive,
    facts::target_of,
};
use nv_feed::*;

const GH_JOBS: &str = include_str!("../../../fixtures/feed/greenhouse-jobs.json");
const GH_JOB_PLAIN: &str = include_str!("../../../fixtures/feed/greenhouse-job-plain.json");
const LV_POSTINGS: &str = include_str!("../../../fixtures/feed/lever-postings.json");
const AB_BOARD: &str = include_str!("../../../fixtures/feed/ashby-board.json");

fn now() -> Timestamp {
    Timestamp::parse("2026-11-20T12:00:00Z").unwrap()
}

fn board(portal: Portal, slug: &str, company: &str) -> BoardRef {
    BoardRef {
        portal,
        board: slug.into(),
        company: company.into(),
        domain: None,
    }
}

fn find<'a>(list: &'a [Posting], id: &str) -> &'a Posting {
    list.iter().find(|p| p.key.id == id).unwrap()
}

#[test]
fn greenhouse_board_fields() {
    let gh = board(Portal::Greenhouse, "brindlework", "Brindlework");
    let list = parse_greenhouse_jobs(GH_JOBS, &gh, now()).unwrap();
    let a = find(&list, "4100000001");
    assert_eq!(
        a.updated,
        Some(Timestamp::parse("2026-11-18T15:30:00Z").unwrap())
    );
    assert_eq!(a.department, "Infrastructure");
    assert_eq!(a.team, "");
    assert_eq!(a.requisition_id, "R-2041");
    assert_eq!(a.language, "en");
    assert_eq!(
        a.offices,
        vec!["Lisbon, Portugal or Remote - EU", "Lisbon", "Remote - EU"]
    );
    // Two posted ranges: both kept, the first is still `comp`.
    assert_eq!(a.comp_tiers.len(), 2);
    assert_eq!(a.comp_tiers[0], *a.comp.as_ref().unwrap());
    assert_eq!(a.comp_tiers[1].high, Some(80_000));
    // Nulls and empty lists read as nothing.
    let b = find(&list, "4100000002");
    assert_eq!((b.department.as_str(), b.requisition_id.as_str()), ("", ""));
    assert!(b.offices.is_empty());
    assert!(b.comp_tiers.is_empty());
    // The employment type kept in custom metadata.
    let c = find(&list, "4100000003");
    assert_eq!(c.employment_raw, "Full-time");
    assert_eq!(c.offices, vec!["Austin, TX; Denver, CO; New York, NY"]);
    // Fields missing altogether.
    let d = find(&list, "4100000004");
    assert_eq!(d.department, "");
    assert_eq!(d.employment_raw, "");
    assert!(d.offices.is_empty());
    assert_eq!(d.language, "en");
    assert_eq!(
        d.updated,
        Some(Timestamp::parse("2026-11-10T12:00:00Z").unwrap())
    );
    let one = parse_greenhouse_job(GH_JOB_PLAIN, &gh, now()).unwrap();
    assert_eq!(one.requisition_id, "");
}

#[test]
fn lever_board_fields() {
    let lv = board(Portal::Lever, "quillmarsh", "Quillmarsh");
    let list = parse_lever_postings(LV_POSTINGS, &lv, now()).unwrap();
    let a = find(&list, "0f3c9a1e-1111-4a5b-9c2d-000000000001");
    assert_eq!(a.department, "Engineering");
    assert_eq!(a.team, "Payments");
    assert_eq!(a.employment_raw, "Full-time");
    assert_eq!(a.country_raw, "US");
    assert_eq!(a.requisition_id, "QM-118");
    assert_eq!(
        a.updated,
        Some(Timestamp::from_unix_millis(1_795_000_000_000))
    );
    assert_eq!(a.offices, vec!["New York, NY"]);
    let b = find(&list, "0f3c9a1e-2222-4a5b-9c2d-000000000002");
    assert_eq!(b.employment_raw, "Contract");
    assert_eq!(b.department, "");
    assert_eq!(b.team, "Field Operations");
    assert_eq!(
        b.offices,
        vec!["Foster City, CA", "San Diego, CA", "Seattle, WA"]
    );
    assert_eq!(b.updated, None);
    assert_eq!(b.requisition_id, "");
    // `country: null`.
    let d = find(&list, "0f3c9a1e-4444-4a5b-9c2d-000000000004");
    assert_eq!(d.country_raw, "");
    assert_eq!(d.employment_raw, "Full-time Onsite or Remote");
}

#[test]
fn ashby_board_fields() {
    let ab = board(Portal::Ashby, "orrowind", "Orrowind");
    let list = parse_ashby_board(AB_BOARD, &ab, now()).unwrap();
    let a = find(&list, "6d1e2f30-aaaa-4bcd-8e9f-000000000001");
    assert_eq!(a.department, "Engineering");
    assert_eq!(a.team, "Search");
    assert_eq!(a.employment_raw, "FullTime");
    assert_eq!(a.country_raw, "United States");
    assert_eq!(
        a.offices,
        vec![
            "San Francisco, California, United States",
            // The name already says the region.
            "New York City, United States",
            "Seattle, Washington, United States",
        ]
    );
    let highs: Vec<_> = a.comp_tiers.iter().map(|c| c.high).collect();
    assert_eq!(highs, vec![Some(310_000), Some(265_000)]);
    // A country field naming several, an empty address, a null address.
    let b = find(&list, "6d1e2f30-bbbb-4bcd-8e9f-000000000002");
    assert_eq!(b.country_raw, "US | EU");
    assert_eq!(b.offices, vec!["Remote"]);
    assert!(b.comp_tiers.is_empty());
    let c = find(&list, "6d1e2f30-cccc-4bcd-8e9f-000000000003");
    assert_eq!(c.country_raw, "");
    assert_eq!(c.offices, vec!["Indonesia"]);
    let d = find(&list, "6d1e2f30-dddd-4bcd-8e9f-000000000004");
    assert_eq!(d.employment_raw, "PartTime");
    assert_eq!(d.offices, vec!["Toronto"]);
}

#[test]
fn facts_from_the_fixture_postings() {
    let ab = board(Portal::Ashby, "orrowind", "Orrowind");
    let list = parse_ashby_board(AB_BOARD, &ab, now()).unwrap();
    let a = find(&list, "6d1e2f30-aaaa-4bcd-8e9f-000000000001");
    let f = derive(a, &target_of(a, now()));
    assert_eq!(f.seniority, Some(Seniority::Staff));
    assert_eq!(f.employment, Some(EmploymentType::FullTime));
    assert_eq!(f.country.as_deref(), Some("US"));
    assert_eq!(f.region.as_deref(), Some("California"));
    assert_eq!(f.team, "Search");
    let b = find(&list, "6d1e2f30-bbbb-4bcd-8e9f-000000000002");
    let f = derive(b, &target_of(b, now()));
    // `US | EU` and `Remote` name no single country.
    assert_eq!(f.country, None);
    let c = find(&list, "6d1e2f30-cccc-4bcd-8e9f-000000000003");
    assert_eq!(
        derive(c, &target_of(c, now())).country.as_deref(),
        Some("ID")
    );

    let lv = board(Portal::Lever, "quillmarsh", "Quillmarsh");
    let list = parse_lever_postings(LV_POSTINGS, &lv, now()).unwrap();
    let b = find(&list, "0f3c9a1e-2222-4a5b-9c2d-000000000002");
    let f = derive(b, &target_of(b, now()));
    assert_eq!(f.employment, Some(EmploymentType::Contract));
    assert_eq!(f.country.as_deref(), Some("US"));
    assert_eq!(f.region.as_deref(), Some("CA"));

    let gh = board(Portal::Greenhouse, "brindlework", "Brindlework");
    let list = parse_greenhouse_jobs(GH_JOBS, &gh, now()).unwrap();
    let c = find(&list, "4100000003");
    let f = derive(c, &target_of(c, now()));
    assert_eq!(f.employment, Some(EmploymentType::FullTime));
    assert_eq!(f.country.as_deref(), Some("US"));
    assert_eq!(f.region.as_deref(), Some("TX"));
    assert_eq!(f.requisition_id, "R-2050");
    assert_eq!(f.apply_host, "job-boards.greenhouse.io");
}
