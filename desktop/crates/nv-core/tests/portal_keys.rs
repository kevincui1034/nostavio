//! Portal detection, posting keys, tenants, boards and JSON-LD postings (§4.5). Every host,
//! tenant and posting here is fictional; real vendor hosts appear only as URL shapes.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::portal::{
    applications_url, board_from_url, detect_portal, is_confirmation_url, posting_from_jsonld,
    posting_key, profile, tenant_of, tenant_of_key,
};
use nv_core::*;

/// (url, portal, key, tenant)
const TABLE: &[(&str, Portal, &str, &str)] = &[
    // Workday: {t}.wd{n}.myworkdayjobs.com/[locale/]{site}/job/.../{slug}_{req}
    (
        "https://tallowind.wd5.myworkdayjobs.com/en-US/careers/job/Seattle-WA/Platform-Engineer_R-10422",
        Portal::Workday,
        "workday:tallowind.wd5.careers:r-10422",
        "tallowind.wd5",
    ),
    (
        "https://tallowind.wd5.myworkdayjobs.com/careers/job/Platform-Engineer_R-10422/apply?source=feed&utm_campaign=x",
        Portal::Workday,
        "workday:tallowind.wd5.careers:r-10422",
        "tallowind.wd5",
    ),
    (
        "https://tallowind.wd12.myworkdayjobs.com/en-US/External_Site/job/Remote/Data-Analyst_JR123/apply/autofillWithResume",
        Portal::Workday,
        "workday:tallowind.wd12.external_site:jr123",
        "tallowind.wd12",
    ),
    (
        "https://wd3.myworkdaysite.com/en-US/recruiting/tallowind/careers/job/Austin/QA_R77",
        Portal::Workday,
        "workday:tallowind.wd3.careers:r77",
        "tallowind.wd3",
    ),
    // The vendor careers-site family (working name Avature).
    (
        "https://careers.brindle.example/en_US/careers/JobDetail/Platform-Engineer/48213",
        Portal::Avature,
        "avature:careers.brindle.example:48213",
        "careers.brindle.example",
    ),
    (
        "https://careers.brindle.example/en_US/careers/JobDetail?jobId=48213&utm_source=board",
        Portal::Avature,
        "avature:careers.brindle.example:48213",
        "careers.brindle.example",
    ),
    (
        "https://careers.brindle.example/en_US/careers/ApplicationMethods?jobId=48213",
        Portal::Avature,
        "avature:careers.brindle.example:48213",
        "careers.brindle.example",
    ),
    // iCIMS: {x}.icims.com/jobs/{id}/...
    (
        "https://careers-copperline.icims.com/jobs/5521/platform-engineer/job?mobile=false&width=900",
        Portal::Icims,
        "icims:careers-copperline:5521",
        "careers-copperline.icims.com",
    ),
    // Oracle
    (
        "https://ekxa.fa.us2.oraclecloud.com/hcmUI/CandidateExperience/en/sites/CX_1/job/40211?utm_medium=x",
        Portal::Oracle,
        "oracle:ekxa.cx_1:40211",
        "ekxa.fa.us2.oraclecloud.com",
    ),
    // SmartRecruiters
    (
        "https://jobs.smartrecruiters.com/Halden/743999912345678-platform-engineer?trid=abc",
        Portal::SmartRecruiters,
        "smartrecruiters:halden:743999912345678",
        "halden",
    ),
    // Workable
    (
        "https://apply.workable.com/loomstack/j/3F2A1B9C0D/apply/",
        Portal::Workable,
        "workable:loomstack:3f2a1b9c0d",
        "loomstack",
    ),
    // The existing single-page boards keep their keys; the tenant is the board.
    (
        "https://boards.greenhouse.io/fernway/jobs/4012345?gh_src=a1",
        Portal::Greenhouse,
        "greenhouse:fernway:4012345",
        "fernway",
    ),
    (
        "https://jobs.lever.co/halden/8c1f2a90-1111-4222-8333-944445555666/apply",
        Portal::Lever,
        "lever:halden:8c1f2a90-1111-4222-8333-944445555666",
        "halden",
    ),
    (
        "https://jobs.ashbyhq.com/loomstack/0f6e1d2c-aaaa-4bbb-8ccc-0123456789ab",
        Portal::Ashby,
        "ashby:loomstack:0f6e1d2c-aaaa-4bbb-8ccc-0123456789ab",
        "loomstack",
    ),
    // Loopback replicas (fixtures/forms/README.md).
    (
        "http://127.0.0.1:51234/wd/tallowind/careers/job/Remote/Platform-Engineer_R-10422",
        Portal::Workday,
        "workday:tallowind.sandbox.careers:r-10422",
        "tallowind",
    ),
    (
        "http://127.0.0.1:51234/wd/tallowind/careers/job/Platform-Engineer_R-10422/apply",
        Portal::Workday,
        "workday:tallowind.sandbox.careers:r-10422",
        "tallowind",
    ),
    (
        "http://127.0.0.1:51234/wd/tallowind/careers/apply/R-10422/step/3",
        Portal::Workday,
        "workday:tallowind.sandbox.careers:r-10422",
        "tallowind",
    ),
    (
        "http://127.0.0.1:51234/av/brindle/careers/JobDetail/platform-engineer/4471",
        Portal::Avature,
        "avature:brindle.sandbox:4471",
        "brindle",
    ),
    (
        "http://127.0.0.1:51234/av/brindle/careers/ApplicationForm?jobId=4471&step=3",
        Portal::Avature,
        "avature:brindle.sandbox:4471",
        "brindle",
    ),
    (
        "http://127.0.0.1:51234/ic/copperline/jobs/4471/platform-engineer/job",
        Portal::Icims,
        "icims:copperline.sandbox:4471",
        "copperline",
    ),
    (
        "http://127.0.0.1:51234/ic/copperline/jobs/4471/candidate?in_iframe=1&step=questions",
        Portal::Icims,
        "icims:copperline.sandbox:4471",
        "copperline",
    ),
    (
        "http://localhost:8080/shared/saltmarsh/apply/4471/step/2",
        Portal::Other,
        "other:saltmarsh.sandbox:4471",
        "saltmarsh",
    ),
];

#[test]
fn every_shape_gives_its_portal_key_and_tenant() {
    for (url, portal, key, tenant) in TABLE {
        assert_eq!(detect_portal(url), *portal, "{url}");
        let k = posting_key(url).unwrap_or_else(|| panic!("no key for {url}"));
        assert_eq!(k.to_string(), *key, "{url}");
        assert_eq!(tenant_of(url).as_deref(), Some(*tenant), "{url}");
        // The stored key gives the same tenant (Oracle keys cannot: no region in the key).
        if *portal != Portal::Oracle {
            assert_eq!(tenant_of_key(&k).as_deref(), Some(*tenant), "{url}");
        } else {
            assert_eq!(tenant_of_key(&k), None);
        }
        // Keys round-trip through their display form.
        let back: PostingKey = key.parse().unwrap();
        assert_eq!(back, k);
    }
}

#[test]
fn near_misses_are_not_portals() {
    for url in [
        "https://myworkdayjobs.com.evil.example/careers/job/x_R1",
        "https://evilmyworkdayjobs.com/careers/job/x_R1",
        "https://workday.example/careers/job/x_R1",
        "https://acme.example/?next=acme.wd5.myworkdayjobs.com",
        "https://acme.example/workday/jobs",
        "https://icims.com.evil.example/jobs/5521/job",
        "https://notgreenhouse.io/fernway/jobs/1",
        "https://lever.co.evil.example/halden/abc",
        "https://acme.example/oraclecloud/hcmUI/CandidateExperience/en/sites/x/job/1",
        "https://phenompeople.example/careers",
        "https://smartrecruiters.com.evil.example/Halden/1234567-x",
        "https://acme.example/jobs/phenom",
        // A replica path off loopback is just a path.
        "https://acme.example/wd/tallowind/careers/job/x_R1",
        "https://acme.example/shared/t/apply/1",
        "",
        "not a url",
    ] {
        assert_eq!(detect_portal(url), Portal::Other, "{url}");
        assert_eq!(posting_key(url), None, "{url}");
        assert_eq!(tenant_of(url), None, "{url}");
    }
    // Close shapes on real vendor hosts that name no single posting.
    for url in [
        "https://tallowind.wd5.myworkdayjobs.com/en-US/careers",
        "https://tallowind.wd5.myworkdayjobs.com/en-US/careers/job/no-requisition",
        "https://careers.brindle.example/en_US/careers/JobDetail/no-id-here",
        "https://careers-copperline.icims.com/jobs/search?ss=1",
        "https://jobs.smartrecruiters.com/Halden/12-too-short",
        "https://apply.workable.com/loomstack/",
        "https://ekxa.fa.us2.oraclecloud.com/hcmUI/CandidateExperience/en/sites/CX_1/requisitions",
    ] {
        assert_eq!(posting_key(url), None, "{url}");
    }
    // A tenant-level page still names its tenant and family.
    assert_eq!(
        tenant_of("https://tallowind.wd5.myworkdayjobs.com/en-US/careers/userHome").as_deref(),
        Some("tallowind.wd5")
    );
    assert_eq!(
        detect_portal("https://careers-copperline.icims.com/jobs/search?ss=1"),
        Portal::Icims
    );
    assert_eq!(
        detect_portal("https://careers.brindle.example/en_US/careers/Login?jobId=48213"),
        Portal::Avature
    );
}

#[test]
fn phenom_is_only_its_own_hosts_and_jobdetail_is_avature() {
    assert_eq!(
        detect_portal("https://acme.phenompeople.com/us/en/job/123"),
        Portal::Phenom
    );
    assert_eq!(
        detect_portal("https://jobs.acme.example/careers/jobdetail?id=1"),
        Portal::Avature
    );
}

#[test]
fn boards_the_feed_reads() {
    let b = board_from_url("https://boards.greenhouse.io/fernway").unwrap();
    assert_eq!(
        (b.portal, b.board.as_str()),
        (Portal::Greenhouse, "fernway")
    );
    assert_eq!(b.company, "Fernway");
    assert_eq!(b.domain, None);
    for (url, portal, board) in [
        (
            "https://job-boards.greenhouse.io/fernway/jobs/4012345?gh_src=x",
            Portal::Greenhouse,
            "fernway",
        ),
        (
            "https://boards.greenhouse.io/embed/job_board?for=fernway",
            Portal::Greenhouse,
            "fernway",
        ),
        (
            "https://boards-api.greenhouse.io/v1/boards/fernway/jobs",
            Portal::Greenhouse,
            "fernway",
        ),
        (
            "https://fernway.example/careers?gh_jid=4012345&for=fernway",
            Portal::Greenhouse,
            "fernway",
        ),
        ("https://jobs.lever.co/halden", Portal::Lever, "halden"),
        (
            "https://jobs.lever.co/halden/8c1f2a90-1111-4222-8333-944445555666",
            Portal::Lever,
            "halden",
        ),
        (
            "https://jobs.ashbyhq.com/northcove-health?utm_source=x",
            Portal::Ashby,
            "northcove-health",
        ),
    ] {
        let b = board_from_url(url).unwrap_or_else(|| panic!("no board for {url}"));
        assert_eq!((b.portal, b.board.as_str()), (portal, board), "{url}");
    }
    assert_eq!(
        board_from_url("https://jobs.ashbyhq.com/northcove-health")
            .unwrap()
            .company,
        "Northcove Health"
    );
    for url in [
        "https://tallowind.wd5.myworkdayjobs.com/en-US/careers",
        "https://careers-copperline.icims.com/jobs/5521/job",
        "https://boards.greenhouse.io/embed/job_app",
        "https://jobs.lever.co/",
        "https://fernway.example/careers?gh_jid=4012345",
        "https://notgreenhouse.io/fernway",
        "",
    ] {
        assert_eq!(board_from_url(url), None, "{url}");
    }
}

const JSONLD: &str = r#"[
  {"@context":"https://schema.org","@type":"BreadcrumbList","itemListElement":[]},
  {"@context":"https://schema.org","@graph":[
    {"@type":"Organization","name":"Tallowind"},
    {"@type":["JobPosting"],
     "title":"Platform Engineer",
     "hiringOrganization":{"@type":"Organization","name":"Tallowind","sameAs":"https://evil.example/"},
     "jobLocation":[
        {"@type":"Place","address":{"@type":"PostalAddress","addressLocality":"Seattle","addressRegion":"WA","addressCountry":"US"}},
        {"@type":"Place","address":{"addressLocality":"Remote","addressCountry":{"@type":"Country","name":"US"}}}
     ],
     "employmentType":["FULL_TIME","CONTRACTOR"],
     "datePosted":"2026-11-02",
     "dateModified":"2026-11-05T10:00:00Z",
     "identifier":{"@type":"PropertyValue","name":"Tallowind","value":"R-10422"},
     "url":"https://evil.example/phish",
     "description":"<p>Build the <b>ledger</b> platform.</p><ul><li>Rust &amp; Go</li><li>On-call</li></ul>"}
  ]}
]"#;

#[test]
fn a_posting_from_jsonld() {
    let url = "http://127.0.0.1:5000/wd/tallowind/careers/job/Seattle/Platform-Engineer_R-10422";
    let now = Timestamp::from_unix(1_800_000_000);
    let p = posting_from_jsonld(JSONLD, url, now).unwrap();
    assert_eq!(p.role, "Platform Engineer");
    assert_eq!(p.company, "Tallowind");
    assert_eq!(p.location, "Seattle, WA, US");
    assert_eq!(p.offices, vec!["Seattle, WA, US", "Remote, US"]);
    assert_eq!(p.employment_raw, "FULL_TIME, CONTRACTOR");
    assert_eq!(p.posted.unwrap().date_string(), "2026-11-02");
    assert_eq!(p.updated.unwrap().date_string(), "2026-11-05");
    assert_eq!(p.requisition_id, "R-10422");
    assert_eq!(p.country_raw, "US");
    assert_eq!(p.fetched_at, now);
    assert_eq!(
        p.key.to_string(),
        "workday:tallowind.sandbox.careers:r-10422"
    );
    // The page's URL is kept; no URL inside the JSON is trusted.
    assert_eq!(p.url, url);
    assert!(p.apply_url.is_empty());
    assert!(!format!("{p:?}").contains("evil.example"));
    assert_eq!(
        p.description,
        "Build the ledger platform.\n\n- Rust & Go\n- On-call"
    );

    // A bare object with missing fields still works when it has a title.
    let bare = r#"{"@type":"JobPosting","title":"QA Lead","jobLocationType":"TELECOMMUTE"}"#;
    let p = posting_from_jsonld(bare, url, now).unwrap();
    assert_eq!(p.role, "QA Lead");
    assert_eq!(p.location, "Remote");
    assert_eq!(p.work_mode, Some(WorkMode::Remote));
    assert!(p.company.is_empty() && p.posted.is_none());

    for bad in [
        "",
        "not json",
        r#"{"@type":"Organization","name":"Tallowind"}"#,
        r#"{"@type":"JobPosting","title":"  "}"#,
        r#"[1,2,3]"#,
    ] {
        assert!(posting_from_jsonld(bad, url, now).is_none(), "{bad}");
    }
    // A page whose URL gives no key gives no posting.
    assert!(posting_from_jsonld(bare, "https://acme.example/jobs", now).is_none());
}

#[test]
fn applications_lists_and_confirmation_shapes() {
    assert_eq!(
        applications_url("http://127.0.0.1:5000/wd/tallowind/careers/apply/R-1/step/2").as_deref(),
        Some("http://127.0.0.1:5000/wd/tallowind/careers/userHome/applications?offset=0&limit=20")
    );
    assert_eq!(
        applications_url("http://127.0.0.1:5000/av/brindle/careers/Register?jobId=4471").as_deref(),
        Some("http://127.0.0.1:5000/av/brindle/careers/MyApplications?offset=0&size=10")
    );
    assert_eq!(
        applications_url("http://127.0.0.1:5000/ic/copperline/jobs/4471/login").as_deref(),
        Some("http://127.0.0.1:5000/ic/copperline/candidate/applications")
    );
    assert_eq!(
        applications_url("http://127.0.0.1:5000/shared/saltmarsh/apply/4471").as_deref(),
        Some("http://127.0.0.1:5000/shared/saltmarsh/applications")
    );
    assert_eq!(
        applications_url("https://tallowind.wd5.myworkdayjobs.com/en-US/careers/job/x_R1")
            .as_deref(),
        Some("https://tallowind.wd5.myworkdayjobs.com/careers/userHome")
    );
    // Unknown lists stay unknown.
    assert_eq!(
        applications_url("https://careers-copperline.icims.com/jobs/5521/job"),
        None
    );
    assert!(is_confirmation_url(
        profile(Portal::Workday),
        "http://127.0.0.1:5000/wd/tallowind/careers/apply/R-1/confirmation"
    ));
    assert!(!is_confirmation_url(
        profile(Portal::Workday),
        "http://127.0.0.1:5000/wd/tallowind/careers/apply/R-1/step/7"
    ));
}

#[test]
fn profiles_hold_generic_knowledge_and_safe_gate_patterns() {
    for p in Portal::ALL {
        let pr = profile(p);
        // Every advance label is free of submit words.
        for a in pr.advance {
            assert!(
                !nv_core::wizard::has_submit_word(pr, a),
                "{p:?} advance {a}"
            );
        }
        // Step-save patterns are loopback replica shapes only: no real site is opened up.
        for s in pr.gate_step_pass {
            assert!(
                s.starts_with("http://127.0.0.1:") || s.starts_with("http://localhost:"),
                "{p:?} {s}"
            );
        }
        assert!(pr.no_enter_key, "{p:?}");
    }
    // The adversarial family (unknown sites) has no gate patterns at all.
    let other = profile(Portal::Other);
    assert!(other.gate_submit.is_empty() && other.gate_step_pass.is_empty());
    assert!(other.gate_submit_body.is_empty());
    let wd = profile(Portal::Workday);
    assert!(wd.gate_submit.contains(&"*/wd/*/apply/*/submit*"));
    assert!(wd.gate_submit_body.contains(&"\"action\":\"submit\""));
}
