//! Facts read from postings without AI (round 3, §4.1), table by table. Fictional text only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use nv_core::facts::{
    country_of, derive, employment_of, sections_of, seniority_of, skills_view, sponsorship_of,
    target_of, years_of,
};
use nv_core::geo::{iso_alpha2, region_of};
use nv_core::*;

fn now() -> Timestamp {
    Timestamp::parse("2026-11-20T09:00:00Z").unwrap()
}

#[test]
fn seniority_from_title_words_first() {
    use Seniority::*;
    let rows: &[(&str, Option<u8>, Option<Seniority>)] = &[
        ("Software Engineering Intern", None, Some(Intern)),
        ("Backend Engineer (Co-op)", None, Some(Intern)),
        ("New Grad Software Engineer", None, Some(Entry)),
        ("Graduate Data Analyst", None, Some(Entry)),
        ("Junior Frontend Developer", Some(6), Some(Entry)),
        ("Associate Product Manager", None, Some(Entry)),
        ("Software Engineer I", None, Some(Entry)),
        ("Software Engineer II", None, Some(Mid)),
        ("Software Engineer III", None, Some(Senior)),
        ("Senior Platform Engineer", Some(1), Some(Senior)),
        ("Sr. Data Engineer", None, Some(Senior)),
        ("Staff Engineer, Ledger", None, Some(Staff)),
        ("Senior Staff Engineer", None, Some(Staff)),
        ("Tech Lead, Payments", None, Some(Staff)),
        ("Principal Engineer", None, Some(Principal)),
        ("Engineering Manager, Platform", None, Some(Manager)),
        ("Senior Engineering Manager", None, Some(Manager)),
        ("Manager, Site Reliability", None, Some(Manager)),
        ("Senior Product Manager", None, Some(Senior)),
        ("Director of Engineering", None, Some(Director)),
        ("Associate Director, Data", None, Some(Director)),
        ("VP of Engineering", None, Some(Executive)),
        ("Head of Design", None, Some(Executive)),
        ("Chief Technology Officer", None, Some(Executive)),
        // The title is silent: the years floor decides.
        ("Platform Engineer", Some(1), Some(Entry)),
        ("Platform Engineer", Some(3), Some(Mid)),
        ("Platform Engineer", Some(6), Some(Senior)),
        ("Platform Engineer", Some(10), Some(Staff)),
        ("Platform Engineer", None, None),
        // A lower-case `i` is a word, not a Roman numeral.
        ("Designer i guess", None, None),
    ];
    for (title, years, want) in rows {
        assert_eq!(seniority_of(title, *years), *want, "{title} {years:?}");
    }
}

/// A years requirement as `years_of` reads it: (at least, at most).
type YearsRange = (Option<u8>, Option<u8>);

#[test]
fn years_from_the_first_stated_requirement() {
    let rows: &[(&str, YearsRange)] = &[
        ("- 5+ years building backend services", (Some(5), None)),
        (
            "You have 3-5 years of experience with Go.",
            (Some(3), Some(5)),
        ),
        (
            "Ideally 2 to 4 years of professional experience",
            (Some(2), Some(4)),
        ),
        ("At least 7 years in infrastructure roles", (Some(7), None)),
        ("A minimum of five years of experience", (Some(5), None)),
        ("You bring 4 years of hands-on experience", (Some(4), None)),
        (
            "- 6+ years of experience\n- 10+ years preferred",
            (Some(6), None),
        ),
        // The company's own history is not a requirement.
        (
            "Fernway has 10 years of experience in freight.",
            (None, None),
        ),
        ("We were founded 12 years ago.", (None, None)),
        ("No years mentioned here.", (None, None)),
        ("40+ years of combined wisdom", (None, None)),
    ];
    for (text, want) in rows {
        assert_eq!(years_of(text), *want, "{text}");
    }
}

#[test]
fn employment_from_the_board_field_then_title_then_text() {
    use EmploymentType::*;
    let rows: &[(&str, &str, &str, Option<EmploymentType>)] = &[
        ("Full-time", "Engineer", "", Some(FullTime)),
        ("FullTime", "Engineer", "", Some(FullTime)),
        ("Full Time - Permanent", "Engineer", "", Some(FullTime)),
        ("Part-time", "Engineer", "", Some(PartTime)),
        ("Contract", "Engineer", "", Some(Contract)),
        ("Intern", "Engineer", "", Some(Internship)),
        ("Temporary", "Engineer", "", Some(Temporary)),
        ("", "Backend Engineer (Contract)", "", Some(Contract)),
        ("", "Summer Internship, Data", "", Some(Internship)),
        ("", "Part-time Support Engineer", "", Some(PartTime)),
        ("", "Engineer", "Employment type: Contract", Some(Contract)),
        (
            "",
            "Engineer",
            "This is a full-time position.",
            Some(FullTime),
        ),
        (
            "",
            "Engineer",
            "This is a paid internship for students.",
            Some(Internship),
        ),
        // A full-time on-site schedule says nothing about the contract.
        (
            "",
            "Engineer",
            "On-site full-time required, five days.",
            None,
        ),
        ("", "Engineer", "", None),
        ("Mystery", "Engineer", "", None),
    ];
    for (raw, title, text, want) in rows {
        assert_eq!(
            employment_of(raw, title, text),
            *want,
            "{raw} / {title} / {text}"
        );
    }
}

#[test]
fn country_from_the_board_field_else_the_location() {
    let rows: &[(&str, &str, Option<&str>)] = &[
        ("US", "Somewhere", Some("US")),
        ("United Kingdom", "", Some("GB")),
        ("DEU", "", Some("DE")),
        ("", "Seattle, WA", Some("US")),
        ("", "Berlin, Germany", Some("DE")),
        ("", "Remote (US)", Some("US")),
        ("", "Toronto, ON, Canada", Some("CA")),
        ("", "London; New York, NY", Some("GB")),
        ("", "Prague, Czech Republic", Some("CZ")),
        ("", "Remote", None),
        ("", "EMEA", None),
        ("", "", None),
        // An unreadable board field falls back to the location.
        ("Atlantis", "Lisbon, Portugal", Some("PT")),
    ];
    for (raw, loc, want) in rows {
        assert_eq!(country_of(raw, loc).as_deref(), *want, "{raw} / {loc}");
    }
}

#[test]
fn iso_codes_and_regions() {
    assert_eq!(iso_alpha2("United States"), Some("US"));
    assert_eq!(iso_alpha2("u.s.a."), Some("US"));
    assert_eq!(iso_alpha2("UK"), Some("GB"));
    assert_eq!(iso_alpha2("the Netherlands"), Some("NL"));
    assert_eq!(iso_alpha2("South Korea"), Some("KR"));
    assert_eq!(iso_alpha2("Narnia"), None);
    assert_eq!(iso_alpha2(""), None);

    let rows: &[(&str, Option<&str>)] = &[
        ("Seattle, WA", Some("WA")),
        ("San Francisco, CA", Some("CA")),
        ("Austin, Texas", Some("Texas")),
        ("Toronto, ON, Canada", Some("ON")),
        ("Munich, Bavaria, Germany", Some("Bavaria")),
        ("San Francisco, CA (Hybrid)", Some("CA")),
        ("Berlin, Germany", None),
        ("London", None),
        ("Remote (US)", None),
        ("Remote, US", None),
        ("Germany", None),
        ("", None),
    ];
    for (loc, want) in rows {
        assert_eq!(region_of(loc).as_deref(), *want, "{loc}");
    }
}

#[test]
fn sponsorship_is_read_only_when_stated() {
    let rows: &[(&str, Option<Sponsorship>)] = &[
        (
            "We do not sponsor visas for this role.",
            Some(Sponsorship::Refuses),
        ),
        ("Sponsorship is not available.", Some(Sponsorship::Refuses)),
        (
            "Visa sponsorship is available for this role.",
            Some(Sponsorship::Offers),
        ),
        ("We can offer visa sponsorship.", Some(Sponsorship::Offers)),
        ("We sponsor work visas.", Some(Sponsorship::Offers)),
        ("Great benefits and a sunny office.", None),
    ];
    for (text, want) in rows {
        assert_eq!(sponsorship_of(text), *want, "{text}");
    }
}

const POSTING_TEXT: &str = "Thornfield builds freight software for small carriers.

About the role
You will own the services that price every load.

What you'll do
- Design the pricing service in Rust
- Run it on Kubernetes

Required qualifications
- 5+ years building backend services
- Strong PostgreSQL

**Preferred qualifications**
- Kafka

What we're looking for:
- Clear writing

Minimum qualifications
- A degree or equivalent experience

Responsibilities:
- Review designs

Benefits
- Health cover
- 30 days off

Visa sponsorship is available. Security clearance is not required for this role, but a secret clearance helps.
Why do you want to work on freight pricing?";

fn posting() -> Posting {
    Posting {
        key: PostingKey::new(Portal::Greenhouse, "thornfield", "77"),
        company: "Thornfield".into(),
        role: "Senior Backend Engineer".into(),
        location: "Austin, Texas".into(),
        url: "https://job-boards.greenhouse.io/thornfield/jobs/77".into(),
        apply_url: "https://careers.thornfield.example/apply/77".into(),
        description: POSTING_TEXT.into(),
        department: "Engineering".into(),
        team: " Pricing ".into(),
        requisition_id: "R-0077".into(),
        employment_raw: "Full-time".into(),
        country_raw: "US".into(),
        comp: Some(Comp {
            display: "$150K – $185K".into(),
            low: Some(150_000),
            high: Some(185_000),
            currency: Some(Currency::Usd),
        }),
        ..Posting::default()
    }
}

#[test]
fn sections_with_kinds_including_the_known_gaps() {
    let s = sections_of(POSTING_TEXT);
    let heads: Vec<(&str, SectionKind)> = s.iter().map(|x| (x.heading.as_str(), x.kind)).collect();
    assert_eq!(
        heads,
        vec![
            ("", SectionKind::About),
            ("About the role", SectionKind::About),
            ("What you'll do", SectionKind::Do),
            ("Required qualifications", SectionKind::Must),
            ("Preferred qualifications", SectionKind::Nice),
            ("What we're looking for", SectionKind::Must),
            ("Minimum qualifications", SectionKind::Must),
            ("Responsibilities", SectionKind::Do),
            ("Benefits", SectionKind::Benefits),
        ]
    );
    assert_eq!(s[0].paragraphs.len(), 1);
    assert_eq!(
        s[2].bullets,
        vec!["Design the pricing service in Rust", "Run it on Kubernetes"]
    );
    assert_eq!(s[8].bullets, vec!["Health cover", "30 days off"]);
    // The closing lines stay with the last section as paragraphs.
    assert_eq!(s[8].paragraphs.len(), 2);
}

#[test]
fn sections_keep_sentences_that_look_like_headings_as_text() {
    let s = sections_of(
        "Intro line.\nYou have built distributed systems at scale\nExperience with Rust and Go\nSkills\n- Rust",
    );
    assert_eq!(s.len(), 2, "{s:?}");
    assert_eq!(s[0].paragraphs.len(), 3);
    assert_eq!(s[1].heading, "Skills");
    assert_eq!(s[1].kind, SectionKind::Must);
    assert!(sections_of("").is_empty());
    let odd =
        sections_of("## The Interview Process\n1. A call\n2. A take-home\nUnknown heading:\ntext");
    assert_eq!(odd[0].kind, SectionKind::Other);
    assert_eq!(odd[0].bullets, vec!["A call", "A take-home"]);
    assert_eq!(odd[1].heading, "Unknown heading");
}

#[test]
fn derive_reads_every_fact_and_guesses_none() {
    let p = posting();
    let t = target_of(&p, now());
    let f = derive(&p, &t);
    assert_eq!(f.seniority, Some(Seniority::Senior));
    assert_eq!(f.employment, Some(EmploymentType::FullTime));
    assert_eq!((f.years_min, f.years_max), (Some(5), None));
    assert_eq!(f.country.as_deref(), Some("US"));
    assert_eq!(f.region.as_deref(), Some("Texas"));
    assert_eq!(f.department, "Engineering");
    assert_eq!(f.team, "Pricing");
    assert_eq!(f.requisition_id, "R-0077");
    assert_eq!(f.comp.as_ref().and_then(|c| c.high), Some(185_000));
    assert_eq!(f.sponsorship, Some(Sponsorship::Offers));
    assert!(f.clearance, "the text mentions a security clearance");
    assert_eq!(f.apply_host, "careers.thornfield.example");
    assert!(f.must.iter().any(|m| m == "PostgreSQL"), "{:?}", f.must);
    assert!(f.nice.iter().any(|m| m == "Kafka"), "{:?}", f.nice);
    assert!(f.tech.iter().any(|m| m == "Rust"));
    assert_eq!(f.essay_prompts.len(), 1);
    // Nothing stated: nothing guessed.
    let bare = Posting {
        key: PostingKey::new(Portal::Lever, "x", "1"),
        role: "Platform Engineer".into(),
        ..Posting::default()
    };
    let f = derive(&bare, &target_of(&bare, now()));
    assert_eq!(f.seniority, None);
    assert_eq!(f.employment, None);
    assert_eq!(f.years_min, None);
    assert_eq!(f.country, None);
    assert_eq!(f.region, None);
    assert_eq!(f.work_mode, None);
    assert_eq!(f.comp, None);
    assert_eq!(f.sponsorship, None);
    assert!(!f.clearance);
    assert_eq!(f.apply_host, "");
}

#[test]
fn skills_view_marks_confirmed_skills_with_the_users_spelling() {
    let p = posting();
    let f = derive(&p, &target_of(&p, now()));
    let skill = |name: &str, confirmed: bool| Skill {
        id: nv_core::skills::skill_id(name),
        name: name.into(),
        aliases: Vec::new(),
        category: SkillCategory::ToolsPlatforms,
        sources: vec![SkillSource::User],
        confirmed,
    };
    let v = skills_view(&f, &[skill("Postgres", true), skill("Kafka", false)]);
    let pg = v.must.iter().find(|m| m.name == "PostgreSQL").unwrap();
    assert!(pg.have);
    assert_eq!(pg.via.as_deref(), Some("Postgres"));
    // An unconfirmed skill never counts.
    let kafka = v.nice.iter().find(|m| m.name == "Kafka").unwrap();
    assert!(!kafka.have);
    assert_eq!(kafka.via, None);
}
