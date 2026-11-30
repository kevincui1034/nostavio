//! Parser tests on the fictional recorded fixtures (`desktop/fixtures/feed/`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::{BoardRef, Currency, FormQuestionType, Portal, Posting, Timestamp, WorkMode};
use nv_feed::*;

const GH_JOBS: &str = include_str!("../../../fixtures/feed/greenhouse-jobs.json");
const GH_JOB_Q: &str = include_str!("../../../fixtures/feed/greenhouse-job-questions.json");
const GH_JOB_PLAIN: &str = include_str!("../../../fixtures/feed/greenhouse-job-plain.json");
const GH_EMPTY: &str = include_str!("../../../fixtures/feed/greenhouse-empty.json");
const GH_404: &str = include_str!("../../../fixtures/feed/greenhouse-not-found.json");
const LV_POSTINGS: &str = include_str!("../../../fixtures/feed/lever-postings.json");
const LV_POSTING: &str = include_str!("../../../fixtures/feed/lever-posting.json");
const LV_EMPTY: &str = include_str!("../../../fixtures/feed/lever-empty.json");
const LV_404: &str = include_str!("../../../fixtures/feed/lever-not-found.json");
const AB_BOARD: &str = include_str!("../../../fixtures/feed/ashby-board.json");
const AB_EMPTY: &str = include_str!("../../../fixtures/feed/ashby-empty.json");
const BOARDS: &str = include_str!("../../../fixtures/boards.json");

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

fn gh() -> BoardRef {
    board(Portal::Greenhouse, "brindlework", "Brindlework")
}
fn lv() -> BoardRef {
    board(Portal::Lever, "quillmarsh", "Quillmarsh")
}
fn ab() -> BoardRef {
    board(Portal::Ashby, "orrowind", "Orrowind")
}

/// No tags, no markdown decoration, no raw entities.
fn assert_plain(p: &Posting) {
    let d = &p.description;
    for bad in [
        "<p", "</", "<li", "<div", "&lt;", "&amp;", "&nbsp;", "**", "[1]",
    ] {
        assert!(!d.contains(bad), "{}: `{bad}` in {d:?}", p.key);
    }
    assert!(!d.contains('\u{a0}'), "{}: no-break space left", p.key);
}

fn find<'a>(list: &'a [Posting], id: &str) -> &'a Posting {
    list.iter().find(|p| p.key.id == id).unwrap()
}

#[test]
fn greenhouse_list() {
    let listing = greenhouse_listing(GH_JOBS, &gh(), now()).unwrap();
    assert_eq!(listing.postings.len(), 4);
    assert_eq!(listing.skipped, 2, "no title, and a broken shape");
    assert_eq!(
        parse_greenhouse_jobs(GH_JOBS, &gh(), now()).unwrap(),
        listing.postings
    );
    for p in &listing.postings {
        assert_plain(p);
        assert_eq!(p.key.portal, Portal::Greenhouse);
        assert_eq!(p.key.board, "brindlework");
        assert_eq!(p.company, "Brindlework");
        assert!(!p.questions_known && p.questions.is_empty());
        assert_eq!(p.fetched_at, now());
        assert_eq!(p.url, greenhouse_url("brindlework", &p.key.id));
    }

    let a = find(&listing.postings, "4100000001");
    assert_eq!(a.key.to_string(), "greenhouse:brindlework:4100000001");
    assert_eq!(a.role, "Senior Platform Engineer");
    assert_eq!(a.location, "Lisbon, Portugal or Remote - EU");
    assert_eq!(
        a.work_mode,
        Some(WorkMode::Remote),
        "location says Remote first"
    );
    assert_eq!(
        a.posted,
        Some(Timestamp::parse("2026-11-12T14:00:00Z").unwrap())
    );
    let comp = a.comp.as_ref().unwrap();
    assert_eq!(comp.display, "€72K – €90K", "from pay_input_ranges");
    assert_eq!(
        (comp.low, comp.high, comp.currency),
        (Some(72_000), Some(90_000), Some(Currency::Eur))
    );
    // Decoded twice: `&amp;amp;` -> `&`, `&amp;mdash;` -> an em dash, `&amp;nbsp;` -> a space.
    assert!(
        a.description.contains("workshops & makerspaces. We are"),
        "{}",
        a.description
    );
    assert!(
        a.description.contains("pipeline \u{2014} from build cache"),
        "{}",
        a.description
    );
    assert!(a.description.contains("Strong Rust or Go"));
    assert!(!a.description.contains("content-intro"));

    let b = find(&listing.postings, "4100000002");
    assert_eq!(
        b.role, "Data Analyst, Finance & Ops",
        "entities in titles decoded"
    );
    assert_eq!(b.location, "", "empty location stays empty");
    assert_eq!(
        b.work_mode,
        Some(WorkMode::Remote),
        "from 'fully remote' in the text"
    );
    assert_eq!(
        b.apply_url,
        "https://careers.brindlework.example/open-roles/4100000002?gh_jid=4100000002"
    );
    let comp = b.comp.as_ref().unwrap();
    assert_eq!(
        comp.display, "$98K – $121K",
        "salary range read from the text"
    );
    assert_eq!(comp.currency, Some(Currency::Usd));

    let c = find(&listing.postings, "4100000003");
    assert_eq!(c.location, "Austin, TX; Denver, CO; New York, NY");
    assert_eq!(c.work_mode, Some(WorkMode::Onsite), "title says On-site");
    assert_eq!(c.comp.as_ref().unwrap().display, "$28 – $34/hr");
    assert!(
        c.description.contains("tickets \u{2013} and fix"),
        "{}",
        c.description
    );
    assert!(
        !c.description.contains("track()"),
        "scripts dropped: {}",
        c.description
    );

    let d = find(&listing.postings, "4100000004");
    assert_eq!(d.location, "", "missing location");
    assert_eq!(
        d.posted,
        Some(Timestamp::parse("2026-11-10T12:00:00Z").unwrap()),
        "updated_at fallback"
    );
    assert_eq!(d.work_mode, None);
    assert_eq!(d.comp, None);
}

#[test]
fn greenhouse_questions_every_type() {
    let p = parse_greenhouse_job(GH_JOB_Q, &gh(), now()).unwrap();
    assert!(p.questions_known);
    assert_plain(&p);
    let ids: Vec<&str> = p.questions.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "first_name",
            "email",
            "resume",
            "cover_letter",
            "question_9100000001",
            "question_9100000002",
            "question_9100000003[]",
            "question_9100000004",
            "question_9100000005",
            "question_9100000006",
            "location",
            "veteran_status",
            "disability_status",
            "demographic_question_6100000001",
            "demographic_question_6100000002",
        ]
    );
    let q = |id: &str| p.questions.iter().find(|q| q.id == id).unwrap();

    let resume = q("resume");
    assert_eq!(
        (resume.kind, resume.required),
        (FormQuestionType::File, true)
    );
    assert_eq!(resume.label, "Resume/CV");
    assert_eq!(q("cover_letter").kind, FormQuestionType::File);
    assert!(!q("cover_letter").required);
    assert_eq!(q("question_9100000001").kind, FormQuestionType::Longtext);
    assert_eq!(q("first_name").kind, FormQuestionType::Text);

    let visa = q("question_9100000002");
    assert_eq!(visa.kind, FormQuestionType::Select);
    assert_eq!(visa.options, ["Yes", "No"]);
    assert_eq!(
        visa.label, "Will you now or in the future require visa sponsorship?",
        "trimmed"
    );

    let tools = q("question_9100000003[]");
    assert_eq!(tools.kind, FormQuestionType::Multiselect);
    assert_eq!(tools.options, ["Kubernetes", "Terraform", "Nomad"]);
    assert_eq!(
        q("question_9100000005").options,
        ["I have read the privacy notice."]
    );
    assert_eq!(
        q("question_9100000006").kind,
        FormQuestionType::Text,
        "unknown types read as text"
    );

    // Location: the hidden latitude/longitude fields are not questions.
    assert!(
        p.questions
            .iter()
            .all(|q| q.id != "latitude" && q.id != "longitude")
    );
    assert!(q("location").required);

    // Compliance: string values, options by label.
    let vet = q("veteran_status");
    assert_eq!(vet.kind, FormQuestionType::Select);
    assert_eq!(vet.options.len(), 3);
    assert!(!vet.required);

    // Demographics: `answer_options`, multi-select kept.
    let gender = q("demographic_question_6100000001");
    assert_eq!(gender.label, "Gender Identity (optional)");
    assert_eq!(gender.options.len(), 4);
    assert_eq!(
        q("demographic_question_6100000002").kind,
        FormQuestionType::Multiselect
    );

    let comp = p.comp.unwrap();
    assert_eq!(comp.low, Some(72_000));
}

#[test]
fn greenhouse_job_with_null_sections_and_without_questions() {
    let p = parse_greenhouse_job(GH_JOB_PLAIN, &gh(), now()).unwrap();
    assert!(p.questions_known);
    assert_eq!(p.questions.len(), 1);
    assert_eq!(p.questions[0].id, "resume");
    assert!(!p.questions[0].required);

    // A body without `questions` (the list shape) is not "known to have no questions".
    let listing: serde_json::Value = serde_json::from_str(GH_JOBS).unwrap();
    let one = listing["jobs"][0].to_string();
    let p = parse_greenhouse_job(&one, &gh(), now()).unwrap();
    assert!(!p.questions_known);
}

#[test]
fn greenhouse_odd_bodies() {
    assert!(
        parse_greenhouse_jobs(GH_EMPTY, &gh(), now())
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        parse_greenhouse_job(GH_404, &gh(), now()),
        Err(FeedError::Parse(_))
    ));
    assert!(matches!(
        parse_greenhouse_jobs("[]", &gh(), now()),
        Err(FeedError::Parse(_))
    ));
    assert!(matches!(
        parse_greenhouse_jobs("<html>", &gh(), now()),
        Err(FeedError::Parse(_))
    ));
    assert!(matches!(
        parse_greenhouse_jobs("{\"meta\":{}}", &gh(), now()),
        Err(FeedError::Parse(_))
    ));
    // Board slug case never reaches the key.
    let upper = board(Portal::Greenhouse, "BrindleWork", "");
    let list = parse_greenhouse_jobs(GH_JOBS, &upper, now()).unwrap();
    assert!(list.iter().all(|p| p.key.board == "brindlework"));
}

#[test]
fn lever_list() {
    let listing = lever_listing(LV_POSTINGS, &lv(), now()).unwrap();
    assert_eq!(listing.postings.len(), 4);
    assert_eq!(listing.skipped, 2);
    for p in &listing.postings {
        assert_plain(p);
        assert_eq!(p.company, "Quillmarsh");
        assert!(!p.questions_known && p.questions.is_empty());
        assert!(p.url.starts_with("https://jobs.lever.co/quillmarsh/"));
        assert!(p.apply_url.ends_with("/apply"));
    }

    let a = find(&listing.postings, "0f3c9a1e-1111-4a5b-9c2d-000000000001");
    assert_eq!(
        a.key.to_string(),
        "lever:quillmarsh:0f3c9a1e-1111-4a5b-9c2d-000000000001"
    );
    assert_eq!(a.work_mode, Some(WorkMode::Hybrid));
    assert_eq!(a.location, "New York, NY");
    assert_eq!(
        a.posted,
        Some(Timestamp::from_unix_millis(1_794_565_648_197))
    );
    assert_eq!(a.comp.as_ref().unwrap().display, "$118K – $142K");
    // Lists become text with their headings; `&amp;` decoded.
    assert!(
        a.description.contains("What you'll do"),
        "{}",
        a.description
    );
    assert!(
        a.description.contains("Kotlin & Postgres"),
        "{}",
        a.description
    );
    assert!(a.description.contains("Comfortable with Kafka"));
    assert!(
        a.description.contains("118,000 - 142,000 USD"),
        "additional kept"
    );

    let b = find(&listing.postings, "0f3c9a1e-2222-4a5b-9c2d-000000000002");
    assert_eq!(
        b.location, "Foster City, CA; San Diego, CA; Seattle, WA",
        "all locations"
    );
    assert_eq!(b.work_mode, Some(WorkMode::Onsite));
    assert!(
        b.description.contains("Field Technician \u{2013} keep"),
        "HTML used when plain is empty: {}",
        b.description
    );
    let comp = b.comp.as_ref().unwrap();
    assert_eq!(comp.display, "$31 – $38/hr");
    assert_eq!(comp.low, Some(31 * 2080));

    let c = find(&listing.postings, "0f3c9a1e-3333-4a5b-9c2d-000000000003");
    assert_eq!(c.work_mode, None, "unspecified");
    let comp = c.comp.as_ref().unwrap();
    assert_eq!(comp.display, "£58K – £66K", "salary from the text");
    assert_eq!(comp.currency, Some(Currency::Gbp));

    let d = find(&listing.postings, "0f3c9a1e-4444-4a5b-9c2d-000000000004");
    assert_eq!(d.work_mode, Some(WorkMode::Remote));
    assert_eq!(d.location, "Asia; Singapore");
    let comp = d.comp.as_ref().unwrap();
    assert_eq!(comp.display, "SGD 84K – SGD 96K");
    assert_eq!(comp.currency, None);
}

#[test]
fn lever_one_and_odd_bodies() {
    let p = parse_lever_posting(LV_POSTING, &lv(), now()).unwrap();
    assert_eq!(p.key.id, "0f3c9a1e-1111-4a5b-9c2d-000000000001");
    assert!(!p.questions_known);
    assert!(
        parse_lever_postings(LV_EMPTY, &lv(), now())
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        parse_lever_postings(LV_404, &lv(), now()),
        Err(FeedError::Parse(_))
    ));
    assert!(matches!(
        parse_lever_posting(LV_404, &lv(), now()),
        Err(FeedError::Parse(_))
    ));
    // Company from the slug when the board ref has none.
    let bare = board(Portal::Lever, "quill-marsh", "");
    assert_eq!(
        parse_lever_posting(LV_POSTING, &bare, now())
            .unwrap()
            .company,
        "Quill Marsh"
    );
}

#[test]
fn ashby_board() {
    let listing = ashby_listing(AB_BOARD, &ab(), now()).unwrap();
    assert_eq!(listing.postings.len(), 4, "unlisted job left out");
    assert_eq!(listing.skipped, 2, "empty title, broken shape");
    for p in &listing.postings {
        assert_plain(p);
        assert_eq!(
            p.key.board, "orrowind",
            "jobUrl casing does not reach the key"
        );
        assert!(!p.questions_known);
        assert!(p.apply_url.ends_with("/application"));
    }

    let a = find(&listing.postings, "6d1e2f30-aaaa-4bcd-8e9f-000000000001");
    assert_eq!(
        a.key.to_string(),
        "ashby:orrowind:6d1e2f30-aaaa-4bcd-8e9f-000000000001"
    );
    assert_eq!(
        a.role, "Staff Software Engineer, Search",
        "leading space trimmed"
    );
    assert_eq!(a.location, "San Francisco; New York City; Seattle");
    assert_eq!(a.work_mode, Some(WorkMode::Hybrid));
    assert_eq!(
        a.posted,
        Some(Timestamp::parse("2026-11-06T15:25:28.875Z").unwrap())
    );
    let comp = a.comp.as_ref().unwrap();
    assert_eq!(
        comp.display, "$240K – $310K",
        "the Salary component, not equity"
    );
    assert_eq!(comp.currency, Some(Currency::Usd));
    assert!(
        a.description
            .contains("Scale the ranking service (Rust, Elasticsearch)")
    );
    assert!(a.description.contains("About Orrowind"));

    let b = find(&listing.postings, "6d1e2f30-bbbb-4bcd-8e9f-000000000002");
    assert_eq!(b.work_mode, Some(WorkMode::Remote));
    assert_eq!(
        b.comp.as_ref().unwrap().display,
        "$34 – $41/hr",
        "from the text"
    );

    let c = find(&listing.postings, "6d1e2f30-cccc-4bcd-8e9f-000000000003");
    assert_eq!(c.work_mode, None, "null workplaceType");
    assert_eq!(c.comp, None, "commission without numbers is no pay");
    assert_eq!(
        c.description, "Open new accounts across the region.",
        "plain fallback"
    );

    let d = find(&listing.postings, "6d1e2f30-dddd-4bcd-8e9f-000000000004");
    assert_eq!(d.work_mode, Some(WorkMode::Onsite));
    assert_eq!(d.comp.as_ref().unwrap().display, "CAD 62K – CAD 70K");
}

#[test]
fn ashby_one_posting_and_odd_bodies() {
    let hidden = parse_ashby_job(
        AB_BOARD,
        &ab(),
        "6d1e2f30-eeee-4bcd-8e9f-000000000005",
        now(),
    )
    .unwrap();
    assert_eq!(
        hidden.role, "Confidential Search: Head of Finance",
        "unlisted found by id"
    );
    assert!(matches!(
        parse_ashby_job(AB_BOARD, &ab(), "nope", now()),
        Err(FeedError::NotFound(k)) if k.to_string() == "ashby:orrowind:nope"
    ));
    assert!(
        parse_ashby_board(AB_EMPTY, &ab(), now())
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        parse_ashby_board("{}", &ab(), now()),
        Err(FeedError::Parse(_))
    ));
}

#[test]
fn starter_boards_load() {
    let boards = load_boards(BOARDS).unwrap();
    assert!(boards.len() >= 20, "{}", boards.len());
    for portal in [Portal::Greenhouse, Portal::Lever, Portal::Ashby] {
        assert!(
            boards.iter().filter(|b| b.portal == portal).count() >= 5,
            "{portal}"
        );
    }
    for b in &boards {
        assert!(is_slug(&b.board) && !b.company.is_empty(), "{b:?}");
        assert_eq!(b.board, b.board.to_ascii_lowercase());
    }
    let mut keys: Vec<_> = boards.iter().map(|b| (b.portal, &b.board)).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), boards.len(), "no duplicates");
}

#[test]
fn keys_round_trip_through_posting_key() {
    let mut all = parse_greenhouse_jobs(GH_JOBS, &gh(), now()).unwrap();
    all.extend(parse_lever_postings(LV_POSTINGS, &lv(), now()).unwrap());
    all.extend(parse_ashby_board(AB_BOARD, &ab(), now()).unwrap());
    for p in &all {
        assert_eq!(
            nv_core::jd::posting_key(&p.url).as_ref(),
            Some(&p.key),
            "{}",
            p.url
        );
    }
}
