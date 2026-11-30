//! A large fictional catalog: deterministic synthetic postings for the store's scale test
//! (`nv-store/tests/jobs_scale.rs`, 20,000 of them) and the sandbox's `--sandbox-jobs <n>`.
//!
//! Everything is invented: 400 companies named from two word lists, sixteen roles, nine places,
//! descriptions of shuffled engineering words. Keys are on Greenhouse, Lever and Ashby boards no
//! real board uses (`{company}-synthetic`); every link is on a reserved `.example` domain. No
//! randomness: the same index always gives the same posting.

use crate::types::*;

/// A small deterministic generator (a 64-bit LCG; nothing random).
#[derive(Debug, Clone)]
pub struct Lcg(pub u64);

impl Lcg {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    pub fn pick<'a>(&mut self, xs: &'a [&'a str]) -> &'a str {
        xs[(self.next_u64() as usize) % xs.len()]
    }
}

/// How many companies the postings spread over.
pub const COMPANIES: usize = 400;

pub const ROLES: &[&str] = &[
    "Platform Engineer",
    "Senior Platform Engineer",
    "Backend Engineer",
    "Staff Backend Engineer",
    "Data Engineer",
    "Site Reliability Engineer",
    "Frontend Engineer",
    "Product Designer",
    "Engineering Manager",
    "Machine Learning Engineer",
    "Security Engineer",
    "Mobile Engineer",
    "Software Engineer II",
    "Principal Engineer",
    "Data Analyst",
    "Solutions Architect",
];

pub const PLACES: &[&str] = &[
    "Remote (US)",
    "Seattle, WA",
    "Austin, TX",
    "New York, NY",
    "London, UK",
    "Berlin, Germany",
    "Toronto, ON, Canada",
    "Lisbon, Portugal",
    "Remote",
];

pub const WORDS: &[&str] = &[
    "build",
    "services",
    "pipelines",
    "kubernetes",
    "terraform",
    "rust",
    "golang",
    "postgres",
    "kafka",
    "observability",
    "latency",
    "customers",
    "freight",
    "ledger",
    "payments",
    "design",
    "reliability",
    "incident",
    "review",
    "mentor",
    "roadmap",
    "systems",
    "distributed",
    "queues",
    "storage",
    "search",
    "ranking",
    "metrics",
    "python",
    "typescript",
    "react",
    "accessibility",
    "security",
    "compliance",
    "budget",
    "teams",
    "ownership",
    "on-call",
    "migration",
    "scale",
];

const NAME_A: [&str; 20] = [
    "Alder",
    "Brindle",
    "Cobalt",
    "Dunmore",
    "Ember",
    "Fallow",
    "Gorse",
    "Heron",
    "Ironleaf",
    "Juniper",
    "Kittiwake",
    "Lumen",
    "Moraine",
    "Nettle",
    "Oriel",
    "Pallet",
    "Quarry",
    "Rowan",
    "Sedge",
    "Thistle",
];
const NAME_B: [&str; 20] = [
    "Works",
    "Labs",
    "Systems",
    "Freight",
    "Health",
    "Analytics",
    "Robotics",
    "Energy",
    "Logic",
    "Foods",
    "Ledger",
    "Studio",
    "Maps",
    "Mobility",
    "Cloud",
    "Signal",
    "Grid",
    "Bio",
    "Forge",
    "Supply",
];

/// The `c`th fictional company's name (`c` below [`COMPANIES`]).
pub fn company_name(c: usize) -> String {
    let c = c % COMPANIES;
    format!("{} {}", NAME_A[c % 20], NAME_B[(c / 20) % 20])
}

/// A description of about `bytes` bytes: a line naming the company, then requirement bullets.
pub fn description(g: &mut Lcg, company: &str, bytes: usize) -> String {
    let mut s = format!("{company} builds fictional things.\n\nRequirements\n");
    while s.len() < bytes {
        let line: Vec<&str> = (0..12).map(|_| g.pick(WORDS)).collect();
        s.push_str("- ");
        s.push_str(&line.join(" "));
        s.push('\n');
    }
    s.truncate(bytes);
    s
}

/// The `i`th synthetic posting, posted up to 40 days before `now`, with a description of
/// `desc_bytes` bytes. Draws from `g` in a fixed order, so one generator gives one catalog.
pub fn posting(g: &mut Lcg, i: usize, now: Timestamp, desc_bytes: usize) -> Posting {
    let c = i % COMPANIES;
    let portal = [Portal::Greenhouse, Portal::Lever, Portal::Ashby][c % 3];
    let company = company_name(c);
    let slug: String = company
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let board = format!("{slug}-synthetic");
    let high = 90_000 + (g.next_u64() % 200) * 1_000;
    let role = g.pick(ROLES).to_string();
    let location = g.pick(PLACES).to_string();
    let work_mode = [
        Some(WorkMode::Remote),
        Some(WorkMode::Hybrid),
        Some(WorkMode::Onsite),
        None,
    ][(g.next_u64() % 4) as usize];
    let posted = Some(now.add_secs(-((g.next_u64() % (40 * 86_400)) as i64)));
    let url = format!("https://careers.{slug}.example/jobs/{i}");
    Posting {
        key: PostingKey::new(portal, board, format!("{i}")),
        company: company.clone(),
        role,
        location,
        work_mode,
        posted,
        comp: (!i.is_multiple_of(5)).then(|| Comp {
            display: format!("${}K", high / 1000),
            low: Some(high - 30_000),
            high: Some(high),
            currency: Some(Currency::Usd),
        }),
        apply_url: format!("{url}/apply"),
        url,
        description: description(g, &company, desc_bytes),
        fetched_at: now,
        ..Posting::default()
    }
}

/// `n` synthetic postings from a fresh generator seeded with `seed`.
pub fn postings(n: usize, seed: u64, now: Timestamp, desc_bytes: usize) -> Vec<Posting> {
    let mut g = Lcg(seed);
    (0..n)
        .map(|i| posting(&mut g, i, now, desc_bytes))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_is_fictional_deterministic_and_unique() {
        let now = Timestamp::from_unix(1_795_000_000);
        let a = postings(1_200, 7, now, 1_024);
        let b = postings(1_200, 7, now, 1_024);
        assert_eq!(a, b);
        let keys: std::collections::HashSet<_> = a.iter().map(|p| p.key.clone()).collect();
        assert_eq!(keys.len(), a.len());
        let names: std::collections::HashSet<_> = (0..COMPANIES).map(company_name).collect();
        assert_eq!(names.len(), COMPANIES, "every company has its own name");
        for p in &a {
            assert!(p.url.starts_with("https://careers.") && p.url.contains(".example/"));
            assert!(p.apply_url.ends_with("/apply"));
            assert!(p.key.board.ends_with("-synthetic"));
            assert_eq!(p.description.len(), 1_024);
            assert!(p.posted.is_some_and(|t| t <= now));
        }
    }
}
