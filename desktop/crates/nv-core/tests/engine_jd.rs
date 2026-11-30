//! The zero-AI posting parser and link parsing (ported from `engine.test.ts` "posting parser"
//! plus the link shapes in the build spec). Every posting here is fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::jd::{
    find_flags, find_questions, guess_comp, guess_job_type, guess_work_mode, split_postings,
};
use nv_core::*;

const BAKERY: &str = "Frontend Engineer at Crumbline

Crumbline builds ordering software for small neighbourhood bakeries, so a baker can take orders, plan the morning bake and get paid without a spreadsheet.

What you'll do
- Build the order screens bakers use every morning

Requirements
- 3+ years building production React and TypeScript apps
- Comfortable with Next.js and server rendering
- Tests that matter, written with Playwright
- Payments work with Stripe

Nice to have
- GraphQL schema design
- Accessibility audits

Why do you want to work on software for small bakeries?

Location: Remote (US)
Salary: $120,000 - $150,000 per year";

fn hints(now: Timestamp) -> ParseHints {
    ParseHints {
        now,
        ..ParseHints::default()
    }
}

#[test]
fn reads_company_role_requirements_and_questions() {
    let t = parse_posting(BAKERY, &hints(demo::demo_now()));
    assert_eq!(t.company, "Crumbline");
    assert_eq!(t.role, "Frontend Engineer");
    assert_eq!(t.must_haves.len(), 4, "{:?}", t.must_haves);
    assert_eq!(t.nice_to_haves.len(), 2, "{:?}", t.nice_to_haves);
    assert_eq!(
        t.questions,
        vec!["Why do you want to work on software for small bakeries?"]
    );
    for term in ["React", "TypeScript", "Next.js", "Playwright", "GraphQL"] {
        assert!(t.tech.iter().any(|x| x == term), "{term} in {:?}", t.tech);
    }
    assert!(t.tools.iter().any(|x| x == "Stripe"));
    assert_eq!(t.location, "Remote (US)");
    assert_eq!(t.work_mode, Some(WorkMode::Remote));
    assert_eq!(t.comp, "$120,000 - $150,000 per year");
    assert_eq!(t.id, "crumbline-frontend-engineer");
    assert_eq!(t.source, "pasted");
    assert_eq!(t.portal, Portal::Other);
    assert_eq!(t.created, demo::demo_now());
    assert!(t.summary.starts_with("Crumbline builds ordering software"));
}

#[test]
fn coverage_keywords_come_from_the_postings_own_terms() {
    let t = parse_posting(BAKERY, &hints(demo::demo_now()));
    let kws = target_keywords(&t);
    for k in [
        "React",
        "TypeScript",
        "Next.js",
        "Playwright",
        "Stripe",
        "GraphQL",
    ] {
        assert!(kws.iter().any(|x| x == k), "{k} in {kws:?}");
    }
    // Case-insensitively unique.
    let mut low: Vec<String> = kws.iter().map(|k| k.to_lowercase()).collect();
    low.sort();
    low.dedup();
    assert_eq!(low.len(), kws.len());
}

#[test]
fn hints_win_over_guesses() {
    let h = ParseHints {
        company: Some("Fernway".into()),
        role: Some("Senior Platform Engineer".into()),
        location: Some("Berlin, Germany".into()),
        source: Some("https://boards.greenhouse.io/fernway/jobs/4012345?gh_src=x".into()),
        comp: Some("€80K – €95K".into()),
        work_mode: Some(WorkMode::Hybrid),
        now: demo::demo_now(),
        ..ParseHints::default()
    };
    let t = parse_posting(BAKERY, &h);
    assert_eq!(t.company, "Fernway");
    assert_eq!(t.role, "Senior Platform Engineer");
    assert_eq!(t.portal, Portal::Greenhouse);
    assert_eq!(
        t.posting.as_ref().map(ToString::to_string).as_deref(),
        Some("greenhouse:fernway:4012345")
    );
    assert_eq!(t.work_mode, Some(WorkMode::Hybrid));
    assert_eq!(t.comp, "€80K – €95K");
    assert!(
        t.flags
            .iter()
            .any(|f| f.kind == PostingFlagKind::Country && !f.hard),
        "{:?}",
        t.flags
    );
}

#[test]
fn english_words_are_not_skills() {
    let t = parse_posting(
        "Backend Engineer at Tessel\n\nRequirements\n- Help the rest of the team go further\n- A swift, express style of review\n",
        &hints(Timestamp::UNIX_EPOCH),
    );
    for not in ["REST", "Go", "Swift", "Express"] {
        assert!(
            !t.tech.iter().chain(&t.tools).any(|x| x == not),
            "{not}: {t:?}"
        );
    }
    let t = parse_posting(
        "Requirements\n- Strong Go and REST APIs\n",
        &hints(Timestamp::UNIX_EPOCH),
    );
    assert!(t.tech.iter().any(|x| x == "Go"));
    assert!(t.tools.iter().any(|x| x == "REST"));
}

#[test]
fn flags_a_stated_years_floor_but_not_company_history() {
    let has = |text: &str, kind| find_flags(text, "").iter().any(|f| f.kind == kind);
    assert!(has(
        "Requires 5+ years of experience in logistics",
        PostingFlagKind::Experience
    ));
    assert!(!has(
        "We bring 10 years of experience building payroll.",
        PostingFlagKind::Experience
    ));
    assert!(has("At least 8 years with Go", PostingFlagKind::Experience));
    assert!(find_flags("At least 8 years with Go", "")[0].hard);
    assert!(find_flags("Must hold an active TS/SCI clearance", "")[0].hard);
    assert!(
        find_flags("A role", "Toronto, Canada")
            .iter()
            .any(|f| f.kind == PostingFlagKind::Country)
    );
    assert!(has(
        "This position is in office 5 days a week, required.",
        PostingFlagKind::Onsite
    ));
    assert!(has(
        "We are unable to sponsor visas.",
        PostingFlagKind::Citizenship
    ));
    let closed = find_flags("Sorry, this job has been closed.", "");
    assert!(
        closed
            .iter()
            .any(|f| f.kind == PostingFlagKind::Closed && f.hard)
    );
    assert!(find_flags("", "").is_empty());
}

#[test]
fn old_postings_are_flagged_stale() {
    let now = demo::demo_now();
    let h = ParseHints {
        posted: Some(now.add_secs(-45 * 86_400)),
        now,
        ..ParseHints::default()
    };
    let t = parse_posting(BAKERY, &h);
    assert!(t.flags.iter().any(|f| f.kind == PostingFlagKind::Stale));
    let fresh = ParseHints {
        posted: Some(now.add_secs(-2 * 86_400)),
        now,
        ..ParseHints::default()
    };
    assert!(
        !parse_posting(BAKERY, &fresh)
            .flags
            .iter()
            .any(|f| f.kind == PostingFlagKind::Stale)
    );
}

#[test]
fn splits_several_postings_on_a_line_of_dashes() {
    let three = [BAKERY, BAKERY, BAKERY].join("\n\n---\n\n");
    assert_eq!(split_postings(&three).len(), 3);
    assert_eq!(split_postings("short\n---\nalso short").len(), 0);
    assert_eq!(split_postings(BAKERY).len(), 1);
}

#[test]
fn questions_work_mode_comp_and_job_type() {
    assert_eq!(
        find_questions(
            "- Tell us about a time you shipped something you were proud of.\n- What is 2+2?"
        ),
        vec!["Tell us about a time you shipped something you were proud of."]
    );
    assert_eq!(guess_work_mode("", "Remote (EU)"), Some(WorkMode::Remote));
    assert_eq!(
        guess_work_mode(
            "This is a hybrid role, 3 days a week in the office.",
            "Austin"
        ),
        Some(WorkMode::Hybrid)
    );
    assert_eq!(
        guess_work_mode("This role is on-site in our lab.", ""),
        Some(WorkMode::Onsite)
    );
    assert_eq!(guess_work_mode("We make ledgers.", "Austin, TX"), None);
    assert_eq!(guess_comp("Pay: $165K – $195K a year"), "$165K – $195K");
    assert_eq!(guess_comp("€80k to €95k"), "€80k to €95k");
    assert_eq!(guess_comp("401k matching"), "");
    let tech = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(guess_job_type("Applied AI Engineer", &[]), JobType::MlAi);
    assert_eq!(
        guess_job_type("Senior Platform Engineer", &[]),
        JobType::Backend
    );
    assert_eq!(
        guess_job_type("Software Engineer", &tech(&["React", "Go"])),
        JobType::Fullstack
    );
    assert_eq!(
        guess_job_type("Software Engineer", &tech(&["React"])),
        JobType::Frontend
    );
    assert_eq!(guess_job_type("Pastry Chef", &[]), JobType::Other);
}

#[test]
fn posting_keys_from_every_link_shape() {
    let gh = "greenhouse:fernway:4012345";
    for url in [
        "https://boards.greenhouse.io/fernway/jobs/4012345",
        "https://boards.greenhouse.io/fernway/jobs/4012345?gh_src=a1b2c3&utm_source=feed",
        "https://job-boards.greenhouse.io/fernway/jobs/4012345#app",
        "https://job-boards.eu.greenhouse.io/fernway/jobs/4012345",
        "boards.greenhouse.io/Fernway/jobs/4012345",
        "https://boards.greenhouse.io/embed/job_app?for=fernway&token=4012345",
        "https://boards.greenhouse.io/fernway?gh_jid=4012345",
        "https://careers.fernway.example/open-roles?gh_jid=4012345&utm_medium=social",
        "https://fernway-hq.example/careers/?for=fernway&gh_jid=4012345",
    ] {
        let key = posting_key(url).unwrap_or_else(|| panic!("no key for {url}"));
        assert_eq!(key.to_string(), gh, "{url}");
        assert_eq!(detect_portal(url), Portal::Greenhouse, "{url}");
    }
    let lever = "lever:halden:8c1f2a90-1111-4222-8333-944445555666";
    for url in [
        "https://jobs.lever.co/halden/8c1f2a90-1111-4222-8333-944445555666",
        "https://jobs.lever.co/halden/8c1f2a90-1111-4222-8333-944445555666/apply",
        "https://jobs.lever.co/halden/8C1F2A90-1111-4222-8333-944445555666?lever-source=feed",
        "https://jobs.eu.lever.co/halden/8c1f2a90-1111-4222-8333-944445555666",
    ] {
        assert_eq!(
            posting_key(url).map(|k| k.to_string()).as_deref(),
            Some(lever),
            "{url}"
        );
    }
    let ashby = "ashby:loomstack:0f6e1d2c-aaaa-4bbb-8ccc-0123456789ab";
    for url in [
        "https://jobs.ashbyhq.com/loomstack/0f6e1d2c-aaaa-4bbb-8ccc-0123456789ab",
        "https://jobs.ashbyhq.com/Loomstack/0f6e1d2c-aaaa-4bbb-8ccc-0123456789ab/application?utm_source=x",
        "https://loomstack.example/careers?ashby_jid=0f6e1d2c-aaaa-4bbb-8ccc-0123456789ab",
    ] {
        assert_eq!(
            posting_key(url).map(|k| k.to_string()).as_deref(),
            Some(ashby),
            "{url}"
        );
    }
    // The key round-trips through its display form.
    let k: PostingKey = gh.parse().unwrap();
    assert_eq!(
        posting_key("https://boards.greenhouse.io/fernway/jobs/4012345"),
        Some(k)
    );
}

#[test]
fn links_that_name_no_single_posting() {
    for url in [
        "",
        "   ",
        "not a url",
        "https://jobs.lever.co/halden",
        "https://jobs.lever.co/halden/apply",
        "https://boards.greenhouse.io/fernway",
        "https://boards.greenhouse.io/fernway/jobs/not-a-number",
        "https://jobs.ashbyhq.com/loomstack",
        "https://careers.example/jobs/12345",
        "ftp://boards.greenhouse.io/fernway/jobs/4012345",
        "https://boards.greenhouse.io/fern:way/jobs/1",
        "https://ünïcode.example/?gh_jid=",
    ] {
        assert_eq!(posting_key(url), None, "{url:?}");
    }
    let huge = format!("https://boards.greenhouse.io/{}/jobs/1", "a".repeat(10_000));
    assert_eq!(posting_key(&huge), None);
}

#[test]
fn portals_of_other_hosts() {
    assert_eq!(
        detect_portal("https://acme.wd5.myworkdayjobs.com/en-US/careers/job/Seattle/Engineer_R123"),
        Portal::Workday
    );
    assert_eq!(
        detect_portal("https://apply.workable.com/acme/j/ABC123/"),
        Portal::Workable
    );
    assert_eq!(
        detect_portal("https://careers-acme.icims.com/jobs/1234/job"),
        Portal::Icims
    );
    // Round 3 (§4.5): a `/careers/JobDetail` page is the vendor careers-site family (working
    // name `Avature`); `Phenom` is only its own hosts.
    assert_eq!(
        detect_portal("https://jobs.acme.example/careers/jobdetail?id=1"),
        Portal::Avature
    );
    assert_eq!(
        detect_portal("https://acme.phenompeople.com/us/en/job/1"),
        Portal::Phenom
    );
    assert_eq!(detect_portal("https://acme.example/jobs"), Portal::Other);
    assert_eq!(detect_portal(""), Portal::Other);
}

#[test]
fn odd_text_never_panics() {
    let odd = [
        String::new(),
        "\n\n\r\n".to_string(),
        "日本語の求人。Rust と Go を使います。\n- 要件: Kubernetes".to_string(),
        "Requirements:\n".repeat(2_000),
        format!("Requirements\n- {}\n", "Rust ".repeat(50_000)),
        "💥🔥 Engineer at 🚀\n- ✨ React ✨".to_string(),
        "$$$ – $$$ / k k k".to_string(),
        "\u{2014}\u{2013}\u{2019}\u{2018}".repeat(100),
    ];
    for text in &odd {
        let t = parse_posting(text, &hints(Timestamp::UNIX_EPOCH));
        let _ = target_keywords(&t);
        let _ = split_postings(text);
        let _ = find_flags(text, text);
        let _ = guess_comp(text);
        assert!(!t.id.is_empty());
    }
}
