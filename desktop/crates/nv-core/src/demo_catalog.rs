//! Round-3 demo data (`nostavio-jobs-portals-build.md`): a jobs catalog of 45 postings on the
//! nine Greenhouse, Lever and Ashby boards the feed reads (`.example` domains), catalog rows with
//! facts and scores, a few ruled out, closed and duplicated; marks; tracking rows covering every
//! outcome; one frozen snapshot. Three more fictional companies run account-gated company sites
//! (Workday, the vendor careers site, iCIMS): they are not boards and have no catalog rows, but
//! keep one posting each for their applications, all from pasted links: a mid-wizard one with a
//! `StepHelp` need and two sent ones; two portal sessions (one signed out) and three portal notes
//! (one proposed). Everything is invented.

use super::{ago_days, ago_mins, demo_now, log, step_usage};
use crate::rank::{MatchContext, breakdown_with, hard_rule_with};
use crate::types::*;

/// One catalog row as the store's `jobs` table holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct DemoJob {
    /// The list card (its `state` already reflects the demo's marks and applications).
    pub card: JobCard,
    pub facts: JobFacts,
    pub breakdown: MatchBreakdown,
    /// The user's skills found in it (`have`) and the ones it asks for that they lack.
    pub overlap: SkillOverlap,
    pub first_seen: Timestamp,
    /// When the board stopped listing it.
    pub closed: Option<Timestamp>,
    /// The posting it duplicates (same role, company and place).
    pub dup_of: Option<PostingKey>,
    /// `facts::content_hash` of the posting.
    pub content_hash: String,
}

/// The round-3 parts of the workspace.
pub(super) struct Round3 {
    pub jobs: Vec<DemoJob>,
    pub companies: Vec<CompanyInfo>,
    pub boards: Vec<BoardStatus>,
    pub marks: Vec<JobMarks>,
    pub jobs_seen: Timestamp,
    pub tracking: Vec<Tracking>,
    pub snapshots: Vec<PostingSnapshot>,
    pub portal_notes: Vec<PortalNote>,
    pub sessions: Vec<PortalSession>,
}

/// (company id, name, portal, board). The first nine are the demo's boards; the last three are
/// company sites on account-gated portals (no board, no catalog rows).
const COMPANIES: &[(&str, &str, Portal, &str)] = &[
    ("fernway", "Fernway", Portal::Greenhouse, "fernway"),
    ("halden", "Halden", Portal::Lever, "halden"),
    (
        "northcove-health",
        "Northcove Health",
        Portal::Greenhouse,
        "northcove",
    ),
    ("loomstack", "Loomstack", Portal::Ashby, "loomstack"),
    (
        "pinecrest-logistics",
        "Pinecrest Logistics",
        Portal::Lever,
        "pinecrest",
    ),
    (
        "saltmarsh-energy",
        "Saltmarsh Energy",
        Portal::Greenhouse,
        "saltmarsh",
    ),
    ("kestrel-pay", "Kestrel Pay", Portal::Ashby, "kestrelpay"),
    ("ombra-studio", "Ombra Studio", Portal::Ashby, "ombra"),
    (
        "glasswing-analytics",
        "Glasswing Analytics",
        Portal::Greenhouse,
        "glasswing",
    ),
    (
        "tallowind",
        "Tallowind",
        Portal::Workday,
        "tallowind.wd5.careers",
    ),
    (
        "brackenridge",
        "Brackenridge",
        Portal::Avature,
        "careers.brackenridge.example",
    ),
    (
        "cindervale",
        "Cindervale",
        Portal::Icims,
        "careers-cindervale",
    ),
];

/// The company's registrable domain.
fn domain_of(company_id: &str) -> String {
    let base = match company_id {
        "northcove-health" => "northcove",
        "pinecrest-logistics" => "pinecrest",
        "saltmarsh-energy" => "saltmarsh",
        "kestrel-pay" => "kestrelpay",
        "ombra-studio" => "ombra",
        "glasswing-analytics" => "glasswing",
        other => other,
    };
    format!("{base}.example")
}

fn company(id: &str) -> (&'static str, &'static str, Portal, &'static str) {
    COMPANIES
        .iter()
        .copied()
        .find(|c| c.0 == id)
        .unwrap_or(COMPANIES[0])
}

/// The company id of a posting's company name.
fn company_id_of(name: &str) -> String {
    COMPANIES
        .iter()
        .find(|c| c.1 == name)
        .map_or_else(|| crate::jd::slug(name), |c| c.0.to_string())
}

type Bundle = (&'static [&'static str], &'static [&'static str]);

const PLATFORM: Bundle = (
    &[
        "Kubernetes on AWS in production",
        "Terraform",
        "Go or Rust",
        "Observability with Prometheus",
    ],
    &["Envoy", "gRPC", "GitHub Actions"],
);
const BACKEND: Bundle = (
    &["Go or Python services", "PostgreSQL", "REST APIs"],
    &["Kafka", "gRPC"],
);
const SRE: Bundle = (
    &[
        "On-call experience",
        "Kubernetes and Docker",
        "Prometheus alerting",
        "Linux",
    ],
    &["Terraform", "Go"],
);
const DATA: Bundle = (
    &["Python", "SQL and PostgreSQL", "Airflow"],
    &["Kafka", "Snowflake"],
);
const SECURITY: Bundle = (
    &["Cloud security on AWS", "Threat modeling", "Linux"],
    &["Terraform", "Go"],
);
const FRONTEND: Bundle = (
    &["TypeScript and React", "Node.js APIs"],
    &["Next.js", "GraphQL"],
);
const MOBILE: Bundle = (&["Swift and iOS", "REST APIs"], &["GraphQL"]);
const MANAGER: Bundle = (
    &[
        "Leading platform teams",
        "Kubernetes",
        "Hiring and coaching",
    ],
    &["Terraform"],
);
const RUST: Bundle = (
    &["Rust in production", "Tokio and async I/O"],
    &["WebAssembly"],
);
const QA: Bundle = (&["Test automation", "TypeScript", "CI/CD"], &["Docker"]);
const INTERN: Bundle = (&["Python or Go", "Data structures"], &["Git"]);
const DESIGN: Bundle = (&["TypeScript and React", "Design systems"], &["Figma"]);

/// One catalog posting: (company id, posting id, role, location, mode, days ago, pay, department,
/// team, employment, years, skills).
type Seed = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    WorkMode,
    i64,
    Option<(&'static str, u64, u64)>,
    &'static str,
    &'static str,
    EmploymentType,
    Option<u8>,
    Bundle,
);

#[rustfmt::skip]
const SEEDS: &[Seed] = &[
    ("fernway", "4012401", "Staff Platform Engineer", "Remote (US)", WorkMode::Remote, 3, Some(("$190K – $230K", 190_000, 230_000)), "Engineering", "Platform", EmploymentType::FullTime, Some(8), PLATFORM),
    ("fernway", "4012402", "Software Engineer, Developer Experience", "Remote (US)", WorkMode::Remote, 6, Some(("$150K – $175K", 150_000, 175_000)), "Engineering", "Developer Experience", EmploymentType::FullTime, Some(3), FRONTEND),
    ("fernway", "4012403", "Senior Site Reliability Engineer", "Seattle, WA", WorkMode::Hybrid, 9, Some(("$170K – $200K", 170_000, 200_000)), "Engineering", "Reliability", EmploymentType::FullTime, Some(5), SRE),
    ("fernway", "4012404", "Engineering Manager, Platform", "Remote (US)", WorkMode::Remote, 12, Some(("$210K – $245K", 210_000, 245_000)), "Engineering", "Platform", EmploymentType::FullTime, Some(7), MANAGER),
    ("fernway", "4012405", "Data Engineer", "Remote (US)", WorkMode::Remote, 4, Some(("$145K – $170K", 145_000, 170_000)), "Data", "Analytics", EmploymentType::FullTime, Some(3), DATA),
    ("halden", "9a2b-halden-sre", "Site Reliability Engineer", "Berlin, Germany", WorkMode::Hybrid, 5, Some(("€75K – €90K", 75_000, 90_000)), "Engineering", "Infrastructure", EmploymentType::FullTime, Some(4), SRE),
    ("halden", "9a2c-halden-data", "Data Engineer", "Berlin, Germany", WorkMode::Hybrid, 55, Some(("€70K – €85K", 70_000, 85_000)), "Data", "Platform", EmploymentType::FullTime, Some(3), DATA),
    ("halden", "9a2d-halden-intern", "Software Engineering Intern", "Berlin, Germany", WorkMode::Onsite, 2, None, "Engineering", "Interns", EmploymentType::Internship, None, INTERN),
    ("halden", "9a2e-halden-staff", "Staff Backend Engineer", "Remote (EU)", WorkMode::Remote, 8, Some(("€95K – €115K", 95_000, 115_000)), "Engineering", "Core", EmploymentType::FullTime, Some(8), BACKEND),
    ("northcove-health", "5550131", "Platform Engineer", "Seattle, WA", WorkMode::Hybrid, 1, Some(("$155K – $185K", 155_000, 185_000)), "Engineering", "Platform", EmploymentType::FullTime, Some(4), PLATFORM),
    ("northcove-health", "5550132", "Data Engineer", "Remote (US)", WorkMode::Remote, 36, Some(("$150K – $175K", 150_000, 175_000)), "Data", "Clinical Data", EmploymentType::FullTime, Some(3), DATA),
    ("northcove-health", "5550133", "Security Engineer", "Seattle, WA", WorkMode::Onsite, 7, Some(("$160K – $190K", 160_000, 190_000)), "Security", "Infrastructure Security", EmploymentType::FullTime, Some(5), SECURITY),
    ("northcove-health", "5550134", "Backend Engineer, Integrations", "Remote (US)", WorkMode::Remote, 2, Some(("$140K – $160K", 140_000, 160_000)), "Engineering", "Integrations", EmploymentType::FullTime, Some(3), BACKEND),
    ("loomstack", "b81e-platform-eng", "Platform Engineer", "Remote", WorkMode::Remote, 2, Some(("$165K – $195K", 165_000, 195_000)), "Engineering", "Platform", EmploymentType::FullTime, Some(4), PLATFORM),
    ("loomstack", "b81f-staff-rust", "Staff Rust Engineer", "Remote", WorkMode::Remote, 10, Some(("$200K – $235K", 200_000, 235_000)), "Engineering", "Runtime", EmploymentType::FullTime, Some(8), RUST),
    ("loomstack", "b820-dev-advocate", "Developer Advocate", "Remote", WorkMode::Remote, 15, Some(("$120K – $140K", 120_000, 140_000)), "Marketing", "Developer Relations", EmploymentType::FullTime, Some(3), FRONTEND),
    ("loomstack", "b821-contract-sre", "Site Reliability Engineer (Contract)", "Remote", WorkMode::Remote, 6, None, "Engineering", "Reliability", EmploymentType::Contract, Some(5), SRE),
    ("pinecrest-logistics", "3c0a-platform", "Platform Engineer", "Portland, OR", WorkMode::Hybrid, 4, Some(("$150K – $170K", 150_000, 170_000)), "Technology", "Platform", EmploymentType::FullTime, Some(4), PLATFORM),
    ("pinecrest-logistics", "3c0b-backend", "Backend Engineer, Routing", "Portland, OR", WorkMode::Onsite, 11, Some(("$140K – $165K", 140_000, 165_000)), "Technology", "Routing", EmploymentType::FullTime, Some(3), BACKEND),
    ("pinecrest-logistics", "3c0c-sre-dup", "Site Reliability Engineer", "Portland, OR", WorkMode::Onsite, 9, None, "Technology", "Reliability", EmploymentType::FullTime, Some(4), SRE),
    ("pinecrest-logistics", "3c0d-data", "Data Analyst", "Portland, OR", WorkMode::Hybrid, 20, Some(("$95K – $115K", 95_000, 115_000)), "Analytics", "Operations", EmploymentType::FullTime, Some(2), DATA),
    ("saltmarsh-energy", "6100211", "Senior Platform Engineer", "Remote (US)", WorkMode::Remote, 2, Some(("$170K – $200K", 170_000, 200_000)), "Engineering", "Platform", EmploymentType::FullTime, Some(6), PLATFORM),
    ("saltmarsh-energy", "6100212", "Software Engineer, Grid Systems", "Denver, CO", WorkMode::Hybrid, 7, Some(("$135K – $160K", 135_000, 160_000)), "Engineering", "Grid", EmploymentType::FullTime, Some(3), BACKEND),
    ("saltmarsh-energy", "6100213", "Principal Engineer, Data", "Remote (US)", WorkMode::Remote, 18, Some(("$220K – $260K", 220_000, 260_000)), "Engineering", "Data", EmploymentType::FullTime, Some(10), DATA),
    ("saltmarsh-energy", "6100214", "Backend Engineer", "Remote (US)", WorkMode::Remote, 40, Some(("$150K – $175K", 150_000, 175_000)), "Engineering", "Billing", EmploymentType::FullTime, Some(3), BACKEND),
    ("kestrel-pay", "f00e-platform", "Platform Engineer", "New York, NY", WorkMode::Hybrid, 3, Some(("$165K – $195K", 165_000, 195_000)), "Engineering", "Platform", EmploymentType::FullTime, Some(4), PLATFORM),
    ("kestrel-pay", "f00f-ledger", "Senior Backend Engineer, Ledger", "New York, NY", WorkMode::Hybrid, 5, Some(("$185K – $215K", 185_000, 215_000)), "Engineering", "Ledger", EmploymentType::FullTime, Some(6), BACKEND),
    ("kestrel-pay", "f010-sre", "Site Reliability Engineer", "Remote (US)", WorkMode::Remote, 13, Some(("$160K – $185K", 160_000, 185_000)), "Engineering", "Reliability", EmploymentType::FullTime, Some(5), SRE),
    ("kestrel-pay", "f011-mobile", "iOS Engineer", "New York, NY", WorkMode::Onsite, 8, Some(("$150K – $180K", 150_000, 180_000)), "Engineering", "Mobile", EmploymentType::FullTime, Some(4), MOBILE),
    ("ombra-studio", "c0df-design-eng", "Design Engineer", "Remote (EU)", WorkMode::Remote, 22, None, "Design", "Studio", EmploymentType::FullTime, Some(3), DESIGN),
    ("ombra-studio", "c0e0-backend", "Backend Engineer", "Remote (EU)", WorkMode::Remote, 30, None, "Engineering", "Studio", EmploymentType::Contract, Some(3), BACKEND),
    ("glasswing-analytics", "7300421", "Backend Engineer, Data APIs", "Tacoma, WA", WorkMode::Hybrid, 2, Some(("$145K – $170K", 145_000, 170_000)), "Engineering", "Data APIs", EmploymentType::FullTime, Some(3), BACKEND),
    ("glasswing-analytics", "7300422", "Senior Data Platform Engineer", "Remote (US)", WorkMode::Remote, 5, Some(("$175K – $205K", 175_000, 205_000)), "Engineering", "Data Platform", EmploymentType::FullTime, Some(6), DATA),
    ("glasswing-analytics", "7300423", "Junior Software Engineer", "Tacoma, WA", WorkMode::Hybrid, 1, Some(("$105K – $125K", 105_000, 125_000)), "Engineering", "Analytics", EmploymentType::FullTime, Some(1), BACKEND),
    ("glasswing-analytics", "7300424", "Engineering Manager, Data Infrastructure", "Seattle, WA", WorkMode::Hybrid, 16, Some(("$205K – $240K", 205_000, 240_000)), "Engineering", "Data Infrastructure", EmploymentType::FullTime, Some(8), MANAGER),
    ("glasswing-analytics", "7300425", "QA Engineer (Part-time)", "Remote (US)", WorkMode::Remote, 3, None, "Engineering", "Quality", EmploymentType::PartTime, Some(2), QA),
    ("tallowind", "R-10422", "Platform Engineer", "Seattle, WA", WorkMode::Hybrid, 6, Some(("$160K – $190K", 160_000, 190_000)), "Technology", "Cloud Platform", EmploymentType::FullTime, Some(5), PLATFORM),
    ("brackenridge", "4471", "Senior Backend Engineer", "Remote (US)", WorkMode::Remote, 44, Some(("$170K – $200K", 170_000, 200_000)), "Engineering", "Core Services", EmploymentType::FullTime, Some(5), BACKEND),
    ("cindervale", "2231", "Backend Engineer, Logistics APIs", "Remote (US)", WorkMode::Remote, 25, Some(("$145K – $170K", 145_000, 170_000)), "Engineering", "Logistics", EmploymentType::FullTime, Some(3), BACKEND),
];

/// Postings the board no longer lists: (posting id, closed days ago).
const CLOSED: &[(&str, i64)] = &[
    ("c0de-fullstack", 3),
    ("c0e0-backend", 3),
    ("6100214", 6),
    ("9a2c-halden-data", 20),
];

/// Extra sentences per posting id (sponsorship, clearance).
const NOTES: &[(&str, &str)] = &[("5550133", "Active security clearance required.")];

fn slug_part(s: &str) -> String {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn employment_raw(e: EmploymentType) -> &'static str {
    match e {
        EmploymentType::FullTime => "Full-time",
        EmploymentType::PartTime => "Part-time",
        EmploymentType::Contract => "Contract",
        EmploymentType::Internship => "Internship",
        EmploymentType::Temporary => "Temporary",
    }
}

/// (ISO country, region) of a demo location line.
fn place(location: &str) -> (Option<&'static str>, Option<&'static str>) {
    let region = ["WA", "OR", "NY", "CO", "TX", "IL"]
        .into_iter()
        .find(|r| location.ends_with(&format!(", {r}")));
    let country = if location.contains("Germany") {
        Some("DE")
    } else if location.contains("Canada") {
        Some("CA")
    } else if location.contains("(EU)") {
        None
    } else {
        Some("US")
    };
    (country, region)
}

fn urls(portal: Portal, board: &str, id: &str, role: &str, location: &str) -> (String, String) {
    match portal {
        Portal::Workday => {
            let url = format!(
                "https://tallowind.wd5.myworkdayjobs.example/en-US/careers/job/{}/{}_{id}",
                slug_part(location),
                slug_part(role)
            );
            (url.clone(), format!("{url}/apply"))
        }
        Portal::Avature => (
            format!("https://{board}/careers/JobDetail/{}/{id}", slug_part(role)),
            format!("https://{board}/careers/ApplicationMethods?jobId={id}"),
        ),
        Portal::Icims => {
            let url = format!(
                "https://{board}.icims.example/jobs/{id}/{}/job",
                slug_part(role).to_lowercase()
            );
            (
                url,
                format!("https://{board}.icims.example/jobs/{id}/login"),
            )
        }
        _ => {
            let url = format!("https://careers.{board}.example/jobs/{id}");
            (url.clone(), format!("{url}/apply"))
        }
    }
}

fn currency_of(display: &str) -> Currency {
    if display.starts_with('€') {
        Currency::Eur
    } else {
        Currency::Usd
    }
}

/// The catalog postings beyond the original nine.
pub(super) fn postings() -> Vec<Posting> {
    SEEDS
        .iter()
        .map(
            |&(co, id, role, location, mode, days, comp, dept, team, emp, years, (must, nice))| {
                let (_, name, portal, board) = company(co);
                let (url, apply_url) = urls(portal, board, id, role, location);
                let (country, _) = place(location);
                let mut d = format!("{name} is hiring a {role} ({location}).\n\n");
                d.push_str(&format!(
                    "About the team:\nThe {team} team in {dept} builds and runs what the rest of {name} ships on.\n\n"
                ));
                d.push_str("What you'll do:\n- Design, build and operate production services\n- Work closely with product and design\n- Share on-call with your team\n\n");
                d.push_str("What you'll need:\n");
                if let Some(y) = years {
                    d.push_str(&format!("- {y}+ years of professional experience\n"));
                }
                for m in must {
                    d.push_str(&format!("- {m}\n"));
                }
                d.push_str("\nNice to have:\n");
                for n in nice {
                    d.push_str(&format!("- {n}\n"));
                }
                d.push_str("\nBenefits:\n- Health, dental and vision cover\n- A yearly learning budget\n");
                if let Some((_, note)) = NOTES.iter().find(|(k, _)| *k == id) {
                    d.push_str(&format!("\n{note}\n"));
                }
                let comp = comp.map(|(display, low, high)| Comp {
                    display: display.into(),
                    low: Some(low),
                    high: Some(high),
                    currency: Some(currency_of(display)),
                });
                Posting {
                    key: PostingKey::new(portal, board, id),
                    company: name.into(),
                    role: role.into(),
                    location: location.into(),
                    work_mode: Some(mode),
                    posted: Some(ago_days(days)),
                    comp: comp.clone(),
                    url,
                    apply_url,
                    description: d,
                    questions: Vec::new(),
                    questions_known: false,
                    fetched_at: ago_mins(120),
                    updated: Some(ago_days((days - 1).max(0))),
                    department: dept.into(),
                    team: team.into(),
                    employment_raw: employment_raw(emp).into(),
                    country_raw: country.unwrap_or_default().into(),
                    requisition_id: if portal == Portal::Workday {
                        id.into()
                    } else {
                        format!("REQ-{}", id.to_uppercase())
                    },
                    language: "en".into(),
                    offices: vec![location.into()],
                    comp_tiers: comp.into_iter().collect(),
                }
            },
        )
        .collect()
}

/// The demo's own level reading (a hand stand-in for `facts::seniority_of`).
fn seniority(role: &str, years: Option<u8>) -> Option<Seniority> {
    let r = format!(" {} ", role.to_lowercase().replace(',', " "));
    let has = |w: &str| r.contains(&format!(" {w} "));
    if has("intern") {
        Some(Seniority::Intern)
    } else if has("junior") {
        Some(Seniority::Entry)
    } else if has("director") {
        Some(Seniority::Director)
    } else if has("manager") {
        Some(Seniority::Manager)
    } else if has("principal") {
        Some(Seniority::Principal)
    } else if has("staff") {
        Some(Seniority::Staff)
    } else if has("senior") {
        Some(Seniority::Senior)
    } else if has("ii") {
        Some(Seniority::Mid)
    } else {
        match years {
            None => None,
            Some(y) if y <= 1 => Some(Seniority::Entry),
            Some(y) if y <= 4 => Some(Seniority::Mid),
            Some(_) => Some(Seniority::Senior),
        }
    }
}

fn employment_of(raw: &str) -> Option<EmploymentType> {
    EmploymentType::ALL
        .into_iter()
        .find(|e| employment_raw(*e) == raw)
}

fn years_of(description: &str) -> Option<u8> {
    description
        .lines()
        .find_map(|l| l.trim_start_matches("- ").split_once("+ years"))
        .and_then(|(n, _)| n.trim().parse().ok())
}

/// The facts of one posting (a hand stand-in for `facts::derive`).
fn facts(p: &Posting) -> JobFacts {
    let lines = |head: &str| -> Vec<String> {
        let mut out = Vec::new();
        let mut on = false;
        for l in p.description.lines() {
            if l.ends_with(':') {
                on = l.starts_with(head);
                continue;
            }
            if on && let Some(item) = l.strip_prefix("- ") {
                if item.contains("years of professional experience") {
                    continue;
                }
                out.push(item.to_string());
            }
        }
        out
    };
    let tech: Vec<String> = crate::lexicon::all_terms()
        .map(|(t, _)| t.to_string())
        .filter(|t| crate::text::hits(&p.description, t))
        .fold(Vec::new(), |mut acc, k| {
            if !acc.iter().any(|a: &String| a.eq_ignore_ascii_case(&k)) {
                acc.push(k);
            }
            acc
        });
    let (country, region) = place(&p.location);
    let years = years_of(&p.description);
    let text = p.description.to_lowercase();
    JobFacts {
        seniority: seniority(&p.role, years),
        employment: employment_of(&p.employment_raw).or(Some(EmploymentType::FullTime)),
        years_min: years,
        years_max: None,
        country: country.map(str::to_string),
        region: region.map(str::to_string),
        work_mode: p.work_mode,
        department: p.department.clone(),
        team: p.team.clone(),
        requisition_id: p.requisition_id.clone(),
        comp: p.comp.clone(),
        sponsorship: if text.contains("do not sponsor") {
            Some(Sponsorship::Refuses)
        } else if text.contains("sponsorship is available") {
            Some(Sponsorship::Offers)
        } else {
            None
        },
        clearance: text.contains("clearance required"),
        must: lines("What you"),
        nice: lines("Nice to have"),
        tech,
        tools: Vec::new(),
        domains: Vec::new(),
        essay_prompts: Vec::new(),
        flags: crate::jd::find_flags(&p.description, &p.location),
        apply_host: url::Url::parse(&p.apply_url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default(),
    }
}

/// The demo's ruled-out notes: the scorer's own for the round-4 rules, a richer hand-written
/// line for the older three.
fn hard_note(rule: HardRule, scorer_note: &str, p: &Posting) -> String {
    match rule {
        HardRule::Experience | HardRule::Level | HardRule::Country => scorer_note.to_string(),
        HardRule::Mode => format!(
            "{} in {}",
            p.work_mode.map_or("Mode", WorkMode::label),
            p.location
        ),
        HardRule::Salary => format!(
            "Pay tops out at {}",
            p.comp
                .as_ref()
                .and_then(|c| c.display.split('–').nth(1))
                .map_or("less", str::trim)
        ),
        HardRule::Sponsorship => "No visa sponsorship".into(),
    }
}

fn job_state(
    key: &PostingKey,
    apps: &[Application],
    marks: &[JobMarks],
    first_seen: Timestamp,
    seen: Timestamp,
) -> (JobState, bool, Option<String>) {
    let app = apps.iter().find(|a| &a.posting == key);
    let mark = marks.iter().find(|m| &m.key == key);
    let saved = mark.is_some_and(|m| m.saved.is_some());
    let state = match (app, mark) {
        (Some(a), _) if a.is_sent() => JobState::Applied,
        (Some(_), _) => JobState::Added,
        (None, Some(m)) if m.hidden.is_some() => JobState::Hidden,
        (None, Some(m)) if m.saved.is_some() => JobState::Saved,
        (None, Some(m)) if m.viewed.is_some() => JobState::Viewed,
        _ if first_seen > seen => JobState::New,
        _ => JobState::Viewed,
    };
    (state, saved, app.map(|a| a.id.clone()))
}

fn key_of(all: &[&Posting], id: &str) -> PostingKey {
    all.iter()
        .find(|p| p.key.id == id)
        .map(|p| p.key.clone())
        .unwrap_or_default()
}

/// The five applications round 3 adds: a mid-wizard one, and four sent ones whose tracking
/// carries the outcomes.
pub(super) fn applications(
    _view: &WorkspaceView,
    catalog: &[Posting],
    versions: &[ResumeVersion],
) -> Vec<Application> {
    let by_id = |id: &str| catalog.iter().find(|p| p.key.id == id);
    // (app id, posting id, status, minutes ago)
    let rows: &[(&str, &str, AppStatus, i64)] = &[
        ("app-tallowind", "R-10422", AppStatus::NeedsYou, 7),
        (
            "app-brackenridge",
            "4471",
            AppStatus::Submitted,
            60 * 24 * 40,
        ),
        ("app-cindervale", "2231", AppStatus::Submitted, 60 * 24 * 21),
        (
            "app-halden-data",
            "9a2c-halden-data",
            AppStatus::Submitted,
            60 * 24 * 52,
        ),
        (
            "app-northcove-data",
            "5550132",
            AppStatus::Submitted,
            60 * 24 * 33,
        ),
    ];
    let version = versions.iter().find(|v| v.id == "v-platform");
    let mut out = Vec::new();
    for (id, pid, status, mins) in rows {
        let Some(p) = by_id(pid) else { continue };
        let created = ago_mins(*mins + 30);
        let updated = ago_mins(*mins);
        let resume = Answer {
            question: "Resume/CV".into(),
            answer: "junomarsh_platform.pdf".into(),
            words: 1,
            confidence: Confidence::Ok,
            submitted: *status == AppStatus::Submitted,
            field_ref: None,
            library_id: None,
            source: RowSource::Draft,
            section: FillSection::Documents,
            rule: None,
            rule_note: None,
            options: Vec::new(),
        };
        let mut app = Application {
            id: (*id).into(),
            posting: p.key.clone(),
            company: p.company.clone(),
            role: p.role.clone(),
            location: p.location.clone(),
            url: p.url.clone(),
            status: *status,
            stage: if *status == AppStatus::Submitted {
                Stage::Submit
            } else {
                Stage::Fill
            },
            version_id: version.map(|v| v.id.clone()),
            tailor_step: Some(TailorStep::Reuse),
            answers: vec![resume.clone()],
            log: vec![
                log(created, Stage::Read, "read", "Posting read in the browser."),
                log(
                    created.add_secs(40),
                    Stage::Tailor,
                    "tailor",
                    "Reused an approved version; no AI.",
                ),
            ],
            created,
            updated,
            intent_written: *status == AppStatus::Submitted,
            ..Application::default()
        };
        // Usage only inside the demo's 30-day usage window (older runs have aged out of it).
        if *mins < 60 * 24 * 30 {
            app.usage
                .add("fill", step_usage(9_800, 1_300, 21_000, 4), Some(0.08));
        }
        let host = url::Url::parse(&p.apply_url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default();
        let proof = |confirmation: Option<&str>, headline: &str, signal: ConfirmSignal| Proof {
            confirmation_id: confirmation.map(str::to_string),
            submitted_at: updated,
            host: host.clone(),
            resume_file: "junomarsh_platform.pdf".into(),
            answers: vec![resume.clone()],
            fingerprint: format!("{:0>64}", id.len()),
            headline: headline.into(),
            signal,
        };
        match *id {
            "app-tallowind" => {
                app.wizard = Some(WizardProgress {
                    step: 3,
                    of: Some(7),
                    kind: crate::wizard::StepKind::Experience,
                    label: "My Experience".into(),
                    tenant: "tallowind.wd5".into(),
                    press: "Save and Continue".into(),
                });
                app.needs.push(Need {
                    id: "need-tallowind-step".into(),
                    kind: NeedKind::StepHelp,
                    prompt: "Finish this step".into(),
                    field_label: None,
                    options: Vec::new(),
                    created: updated,
                    ..Need::default()
                });
                app.log.push(log(
                    updated.add_secs(-240),
                    Stage::Fill,
                    "fill",
                    "Signed in on the company site; filled steps 1 and 2.",
                ));
                app.log.push(log(
                    updated,
                    Stage::Fill,
                    "fill",
                    "Step 3 of 7 needs you: this site is not set to continue by itself.",
                ));
            }
            "app-brackenridge" => {
                app.proof = Some(proof(
                    Some("BRK-4471-0098"),
                    "Application received",
                    ConfirmSignal::ApplicationsList,
                ));
            }
            "app-cindervale" => {
                app.proof = Some(proof(
                    None,
                    "Thank you for applying",
                    ConfirmSignal::CandidateHome,
                ));
            }
            "app-halden-data" => {
                app.proof = Some(proof(
                    Some("HLD-7731"),
                    "Application submitted",
                    ConfirmSignal::Page,
                ));
            }
            _ => {
                app.proof = Some(proof(
                    Some("NCH-5512"),
                    "Thanks for applying to Northcove Health",
                    ConfirmSignal::Page,
                ));
            }
        }
        if app.proof.is_some() {
            app.log.push(log(
                updated,
                Stage::Submit,
                "submit",
                "Confirmed by the site.",
            ));
        }
        out.push(app);
    }
    out
}

/// Everything else round 3 adds, built over the finished postings and applications.
pub(super) fn build(
    view: &WorkspaceView,
    settings: &Settings,
    postings: &[Posting],
    catalog: &[Posting],
    apps: &[Application],
) -> Round3 {
    let now = demo_now();
    let prefs = &settings.preferences;
    let years = crate::experience::years_of_experience(&view.identity, &view.notes, now);
    let ctx = MatchContext::new(prefs, &view.skills, &settings.match_rules, years);
    let all: Vec<&Posting> = postings.iter().chain(catalog).collect();
    let jobs_seen = ago_mins(60 * 30);

    let mark = |id: &str, viewed: bool, saved: bool, hidden: bool| JobMarks {
        key: key_of(&all, id),
        viewed: viewed.then(|| ago_days(1).add_secs(3_600)),
        saved: saved.then(|| ago_days(1).add_secs(3_700)),
        hidden: hidden.then(|| ago_days(1).add_secs(3_800)),
    };
    let marks = vec![
        mark("4012345", true, false, false),
        mark("5550120", true, false, false),
        mark("a7d3-rust-devtools", true, false, false),
        mark("4012402", true, true, false),
        mark("5550134", true, true, false),
        mark("f00f-ledger", true, false, false),
        mark("7300422", true, true, false),
        mark("6100211", true, false, false),
        mark("b81f-staff-rust", false, true, false),
        mark("3c0d-data", true, false, true),
        mark("f011-mobile", false, false, true),
    ];

    // The Jobs catalog holds what the feed reads: Greenhouse, Lever and Ashby boards. The three
    // company sites (Workday, the vendor careers site, iCIMS) keep their postings only for the
    // applications made from pasted links.
    let mut jobs = Vec::new();
    for p in all.iter().filter(|p| p.key.portal.has_public_board()) {
        let ruled = hard_rule_with(p, &ctx);
        let rule = ruled.as_ref().map(|(r, _)| *r);
        let f = facts(p);
        // Round 4: the real scorer, so the window draws the same parts the host stores.
        let (mut b, reasons, overlap) = breakdown_with(p, &f, &ctx, now);
        b.scored_at = ago_mins(118);
        let first_seen = p.posted.unwrap_or(p.fetched_at);
        let closed = CLOSED
            .iter()
            .find(|(id, _)| *id == p.key.id)
            .map(|(_, d)| ago_days(*d));
        let dup_of = (p.key.id == "3c0c-sre-dup").then(|| key_of(&all, "2b9e-sre"));
        let (state, saved, application_id) = job_state(&p.key, apps, &marks, first_seen, jobs_seen);
        let company_id = company_id_of(&p.company);
        let card = JobCard {
            key: p.key.clone(),
            company: p.company.clone(),
            company_id,
            icon_etag: None,
            role: p.role.clone(),
            location: p.location.clone(),
            facts: JobCardFacts {
                seniority: f.seniority,
                employment: f.employment,
                work_mode: f.work_mode,
                country: f.country.clone(),
                comp: p.comp.as_ref().map(|c| c.display.clone()),
                years_min: f.years_min,
            },
            posted: p.posted,
            fit: b.fit,
            score: b.total,
            reasons,
            have: overlap.have.len() as u16,
            missing_must: overlap.missing_must.len() as u16,
            hard_rule: rule,
            hard_note: ruled
                .map(|(r, note)| hard_note(r, &note, p))
                .unwrap_or_default(),
            closed: closed.is_some(),
            state,
            saved,
            application_id,
            portal: p.key.portal,
            // Round 5: set on one job by `demo_round5::history`.
            applied_before: None,
        };
        jobs.push(DemoJob {
            card,
            facts: f,
            breakdown: b,
            overlap,
            first_seen,
            closed,
            dup_of,
            content_hash: crate::facts::content_hash(p),
        });
    }

    let companies: Vec<CompanyInfo> = COMPANIES
        .iter()
        .map(|(id, name, _, _)| CompanyInfo {
            id: (*id).into(),
            name: (*name).into(),
            domain: Some(domain_of(id)),
            domain_source: Some(DomainSource::Starter),
            icon_state: IconState::None,
            icon_etag: None,
        })
        .collect();

    let boards: Vec<BoardStatus> = COMPANIES
        .iter()
        .filter(|c| c.2.has_public_board())
        .enumerate()
        .map(|(i, (id, name, portal, board))| {
            let open = jobs
                .iter()
                .filter(|j| j.card.key.board == *board && j.closed.is_none())
                .count() as u32;
            let failing = *id == "ombra-studio";
            BoardStatus {
                portal: *portal,
                board: (*board).into(),
                company_id: (*id).into(),
                company: (*name).into(),
                domain: Some(domain_of(id)),
                source: if i < 9 {
                    BoardSource::Settings
                } else {
                    BoardSource::User
                },
                added: ago_days(if i < 9 { 21 } else { 9 }),
                last_sweep: Some(ago_mins(120)),
                last_ok: Some(if failing { ago_days(3) } else { ago_mins(120) }),
                last_error: failing.then(|| "Board not found (404)".to_string()),
                last_error_at: failing.then(|| ago_mins(120)),
                open_count: open,
                failures: if failing { 2 } else { 0 },
            }
        })
        .collect();

    let sent_at = |id: &str| {
        apps.iter()
            .find(|a| a.id == id)
            .and_then(|a| a.proof.as_ref().map(|p| p.submitted_at))
    };
    let source_of = |id: &str| match id {
        // The company sites are not boards the feed reads: their applications came from
        // pasted links.
        "app-northcove" | "app-ombra" | "app-glasswing" | "app-tallowind" | "app-brackenridge"
        | "app-cindervale" => AppSource::Link,
        "app-halden-data" => AppSource::Jobs,
        "app-northcove-data" => AppSource::Company,
        _ => AppSource::Pad,
    };
    let entry = |outcome: Outcome, at: Timestamp| OutcomeEntry { outcome, at };
    let tracking: Vec<Tracking> = apps
        .iter()
        .map(|a| {
            let sent = sent_at(&a.id);
            let mut t = Tracking {
                application_id: a.id.clone(),
                source: source_of(&a.id),
                ..Tracking::default()
            };
            let history = match a.id.as_str() {
                "app-saltmarsh" => sent.map(|s| {
                    t.notes = "Recruiter screen booked; ask about the on-call rota.".into();
                    t.follow_up = Some("2026-11-24".into());
                    vec![
                        entry(Outcome::Waiting, s),
                        entry(Outcome::Interviewing, s.add_secs(20 * 3_600)),
                    ]
                }),
                "app-brackenridge" => sent.map(|s| {
                    t.notes = "Offer call went well; written offer due Friday.".into();
                    vec![
                        entry(Outcome::Waiting, s),
                        entry(Outcome::Interviewing, s.add_secs(10 * 86_400)),
                        entry(Outcome::Offer, ago_days(5)),
                    ]
                }),
                "app-cindervale" => sent.map(|s| {
                    vec![
                        entry(Outcome::Waiting, s),
                        entry(Outcome::Rejected, ago_days(10)),
                    ]
                }),
                "app-halden-data" => sent.map(|s| {
                    vec![
                        entry(Outcome::Waiting, s),
                        entry(Outcome::NoReply, ago_days(18)),
                    ]
                }),
                "app-northcove-data" => sent.map(|s| vec![entry(Outcome::Waiting, s)]),
                "app-ombra" => Some(vec![entry(Outcome::Withdrawn, a.updated)]),
                _ => None,
            };
            if let Some(h) = history {
                let last = h.last().cloned();
                t.outcome = last.as_ref().map(|e| e.outcome);
                t.outcome_at = last.map(|e| e.at);
                t.history = h;
            }
            // The suggestion shows 30 days after sending while nothing came back.
            if matches!(t.outcome, None | Some(Outcome::Waiting))
                && let Some(s) = sent
                && settings.tracking.no_reply_days > 0
            {
                t.no_reply_after =
                    Some(s.add_secs(i64::from(settings.tracking.no_reply_days) * 86_400));
            }
            t
        })
        .collect();

    let snapshots: Vec<PostingSnapshot> = apps
        .iter()
        .filter(|a| a.id == "app-saltmarsh")
        .filter_map(|a| {
            let p = all.iter().find(|p| p.key == a.posting)?;
            let facts = jobs
                .iter()
                .find(|j| j.card.key == a.posting)
                .map(|j| j.facts.clone())
                .unwrap_or_default();
            Some(PostingSnapshot {
                application_id: a.id.clone(),
                taken_at: a.created,
                frozen: true,
                posting: (*p).clone(),
                facts,
            })
        })
        .collect();

    let sessions = vec![
        PortalSession {
            portal: Portal::Workday,
            tenant: "tallowind.wd5".into(),
            company: "Tallowind".into(),
            state: SessionState::SignedIn,
            last_signed_in: Some(ago_mins(12)),
            last_checked: Some(ago_mins(7)),
            trust: TenantTrust::default(),
            shared_endpoint: false,
            watched_run: false,
        },
        PortalSession {
            portal: Portal::Avature,
            tenant: "careers.brackenridge.example".into(),
            company: "Brackenridge".into(),
            state: SessionState::SignedOut,
            last_signed_in: Some(ago_days(40)),
            last_checked: Some(ago_days(2)),
            trust: TenantTrust {
                auto_advance: true,
                auto_submit: false,
            },
            shared_endpoint: false,
            watched_run: false,
        },
    ];

    let portal_notes = vec![
        PortalNote {
            id: "note-tallowind-heard".into(),
            portal: Portal::Workday,
            tenant: "tallowind.wd5".into(),
            kind: PortalNoteKind::OptionName,
            state: PortalNoteState::Proposed,
            source: PortalNoteSource::Agent,
            application_id: Some("app-tallowind".into()),
            field: "How Did You Hear About Us?".into(),
            text: "Company website sits under Online; open Online first.".into(),
            seen: 1,
            created: ago_mins(9),
            decided: None,
        },
        PortalNote {
            id: "note-tallowind-steps".into(),
            portal: Portal::Workday,
            tenant: "tallowind.wd5".into(),
            kind: PortalNoteKind::Endpoint,
            state: PortalNoteState::Accepted,
            source: PortalNoteSource::Host,
            application_id: Some("app-tallowind".into()),
            field: "PUT".into(),
            text: "Step save · PUT /wd/{tenant}/{site}/step/{id}".into(),
            seen: 2,
            created: ago_mins(11),
            decided: Some(ago_mins(10)),
        },
        PortalNote {
            id: "note-brackenridge-date".into(),
            portal: Portal::Avature,
            tenant: "careers.brackenridge.example".into(),
            kind: PortalNoteKind::Widget,
            state: PortalNoteState::Accepted,
            source: PortalNoteSource::Agent,
            application_id: Some("app-brackenridge".into()),
            field: "Available start date".into(),
            text: "The date box takes MM/DD/YYYY typed; the calendar is optional.".into(),
            seen: 1,
            created: ago_days(40),
            decided: Some(ago_days(40)),
        },
    ];

    Round3 {
        jobs,
        companies,
        boards,
        marks,
        jobs_seen,
        tracking,
        snapshots,
        portal_notes,
        sessions,
    }
}

#[cfg(test)]
mod tests {
    use super::super::workspace;
    use super::*;

    #[test]
    fn the_round3_demo_covers_every_new_shape() {
        let ws = workspace();
        assert!(ws.postings.len() + ws.catalog.len() >= 45);
        // The catalog holds the boards the feed reads, nothing else.
        let public = ws
            .postings
            .iter()
            .chain(&ws.catalog)
            .filter(|p| p.key.portal.has_public_board())
            .count();
        assert_eq!(ws.jobs.len(), public);
        assert_eq!(ws.jobs.len(), 45);
        assert!(ws.jobs.iter().all(|j| j.card.portal.has_public_board()));
        assert!(ws.boards.iter().all(|b| b.portal.has_public_board()));
        assert_eq!(ws.companies.len(), 12);
        assert_eq!(ws.boards.len(), 9);
        let names: std::collections::BTreeSet<_> =
            ws.jobs.iter().map(|j| j.card.company.clone()).collect();
        assert_eq!(names.len(), 9);
        // The company sites keep their applications, from pasted links.
        for id in ["app-tallowind", "app-brackenridge", "app-cindervale"] {
            assert!(ws.application(id).is_some(), "{id}");
            let t = ws.tracking.iter().find(|t| t.application_id == id).unwrap();
            assert_eq!(t.source, AppSource::Link, "{id}");
        }
        assert!(ws.tracking.iter().all(|t| {
            let a = ws.application(&t.application_id).unwrap();
            t.source != AppSource::Jobs || a.posting.portal.has_public_board()
        }));
        assert!(
            ws.jobs
                .iter()
                .filter(|j| j.card.hard_rule.is_some())
                .count()
                >= 3
        );
        assert!(ws.jobs.iter().filter(|j| j.closed.is_some()).count() >= 3);
        assert!(ws.jobs.iter().any(|j| j.dup_of.is_some()));
        for o in Outcome::ALL {
            assert!(
                ws.tracking.iter().any(|t| t.outcome == Some(o)),
                "{o:?} missing"
            );
        }
        assert_eq!(ws.tracking.len(), ws.applications.len());
        assert_eq!(ws.snapshots.len(), 1);
        assert_eq!(ws.sessions.len(), 2);
        assert!(
            ws.sessions
                .iter()
                .any(|s| s.state == SessionState::SignedOut)
        );
        assert_eq!(ws.portal_notes.len(), 3);
        assert_eq!(
            ws.portal_notes
                .iter()
                .filter(|n| n.state == PortalNoteState::Proposed)
                .count(),
            1
        );
        let wiz = ws.application("app-tallowind").unwrap();
        assert_eq!(
            wiz.wizard.as_ref().map(|w| (w.step, w.of)),
            Some((3, Some(7)))
        );
        assert!(wiz.needs.iter().any(|n| n.kind == NeedKind::StepHelp));
        for p in ws.postings.iter().chain(&ws.catalog) {
            assert!(p.url.contains(".example/"), "{}", p.url);
            assert!(p.apply_url.contains(".example/"), "{}", p.apply_url);
        }
        for b in &ws.boards {
            assert!(b.domain.as_deref().is_some_and(|d| d.ends_with(".example")));
        }
        assert!(ws.view.profile.salary_rule.is_some());
        assert!(!ws.view.identity.address.line1.is_empty());
    }
}
