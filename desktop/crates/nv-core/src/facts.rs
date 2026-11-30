//! Facts read from a posting without AI (round 3, §4.1): level, employment type, years, country,
//! the description's sections, and the content hash the catalog derives on.
//!
//! A value that cannot be read is `None` (the window prints `NOT STATED`); nothing is guessed.
//! Round 4: seniority also scores and may rule a posting out (`rank`, §3.2); the early-career
//! words (`Early Career`, `New Grad`, `University Grad`) read as Entry.
//!
//! Owner: A (catalog).

use sha2::{Digest, Sha256};

use crate::jd::{BULLET_LINE, HEADING_HASH, HEADING_TAIL, ParseHints, Re, parse_posting, re};
use crate::skills::{covering_skill, skills_in_posting};
use crate::types::{
    AliasTable, EmploymentType, JobFacts, JobSection, Posting, PostingFlagKind, SectionKind,
    Seniority, Skill, SkillMark, SkillsView, Sponsorship, Target, Timestamp,
};

/// The parsed posting the catalog and the scorer read: `jd::parse_posting` over the
/// description with the board's own fields as hints (the same hints `rank` has always used).
pub fn target_of(posting: &Posting, now: Timestamp) -> Target {
    let hints = ParseHints {
        company: Some(posting.company.clone()),
        role: Some(posting.role.clone()),
        location: Some(posting.location.clone()),
        source: (!posting.url.is_empty()).then(|| posting.url.clone()),
        posted: posting.posted,
        comp: posting.comp.as_ref().map(|c| c.display.clone()),
        work_mode: crate::rank::work_mode_of(posting),
        posting: Some(posting.key.clone()),
        now,
    };
    parse_posting(&posting.description, &hints)
}

/// Every fact of one posting. `target` is `jd::parse_posting` over the same posting
/// ([`target_of`]). Owner: A.
pub fn derive(posting: &Posting, target: &Target) -> JobFacts {
    let text = &posting.description;
    let (years_min, years_max) = years_of(text);
    let keywords = skills_in_posting(&[], target);
    let apply = if posting.apply_url.trim().is_empty() {
        &posting.url
    } else {
        &posting.apply_url
    };
    JobFacts {
        seniority: seniority_of(&posting.role, years_min),
        employment: employment_of(&posting.employment_raw, &posting.role, text),
        years_min,
        years_max,
        // The location line first, then the board's first office (which can carry the
        // address's region and country, `San Francisco, California, United States`).
        country: country_of(&posting.country_raw, &posting.location)
            .or_else(|| posting.offices.first().and_then(|o| country_of("", o))),
        region: crate::geo::region_of(&posting.location).or_else(|| {
            posting
                .offices
                .first()
                .and_then(|o| crate::geo::region_of(o))
        }),
        work_mode: crate::rank::work_mode_of(posting),
        department: posting.department.trim().to_string(),
        team: posting.team.trim().to_string(),
        requisition_id: posting.requisition_id.trim().to_string(),
        comp: crate::rank::comp_of(posting),
        sponsorship: sponsorship_of(text),
        clearance: target
            .flags
            .iter()
            .any(|f| f.kind == PostingFlagKind::Clearance),
        must: keywords.missing_must,
        nice: keywords.missing_nice,
        tech: target.tech.clone(),
        tools: target.tools.clone(),
        domains: target.domains.clone(),
        essay_prompts: target.questions.clone(),
        flags: target.flags.clone(),
        apply_host: host_of(apply),
    }
}

/// The host of a URL, lower case; empty when there is none.
fn host_of(u: &str) -> String {
    url::Url::parse(u.trim())
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Seniority

/// Title words, lower case, split on anything but letters and digits; the original casing kept
/// beside each (Roman numerals are only read in capitals).
fn title_words(title: &str) -> Vec<(String, String)> {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| (w.to_lowercase(), w.to_string()))
        .collect()
}

/// `manager` names a people manager unless a word before it makes it a discipline
/// (`Product Manager`, `Program Manager`).
const NOT_PEOPLE_MANAGER: &[&str] = &[
    "product",
    "program",
    "programme",
    "project",
    "account",
    "accounts",
    "success",
    "partner",
    "partnerships",
    "community",
    "release",
    "delivery",
    "case",
    "office",
    "territory",
    "campaign",
];

/// The level a title names, by title tokens first (intern, internship, co-op; early career, new
/// grad, new graduate, university grad, graduate programme, entry level, junior, associate, `I`;
/// `II`; senior, sr, `III`; staff; principal; lead; manager; director; vp, head, chief), then by
/// `years_min` only when the title is silent: an explicit level word in the title always wins
/// over a years figure in the body. Owner: A.
///
/// When several words appear the most specific one wins: intern, then the executive words, then
/// director, a people manager, principal, staff and lead, senior, mid, entry (`Senior
/// Engineering Manager` is a manager, `Associate Director` a director, `Senior Staff Engineer`
/// staff). `lead` reads as staff. Years: under 2 entry, 2 to 4 mid, 5 to 7 senior, 8 or more
/// staff.
pub fn seniority_of(title: &str, years_min: Option<u8>) -> Option<Seniority> {
    let words = title_words(title);
    // Round 5: the user's level words (Settings, `RULES`): a removed built-in word no longer
    // counts, an added one names its level; the most specific level still wins.
    let tables = crate::tables::current();
    let off = |w: &str| tables.as_ref().is_some_and(|t| t.level_removed(w));
    let has = |w: &str| words.iter().any(|(l, _)| l == w);
    let pair = |a: &str, b: &str| words.windows(2).any(|p| p[0].0 == a && p[1].0 == b);
    let roman = |r: &str| !off(r) && words.iter().any(|(_, orig)| orig == r);
    let word = |w: &str| !off(w) && has(w);
    let people_manager = !off("manager")
        && words.iter().enumerate().any(|(i, (l, _))| {
            (l == "manager" || l == "managers")
                && !(i > 0 && NOT_PEOPLE_MANAGER.contains(&words[i - 1].0.as_str()))
        });
    let builtin = if word("intern")
        || word("internship")
        || (!off("co-op") && (pair("co", "op") || has("coop")))
    {
        Some(Seniority::Intern)
    } else if (!off("vp") && (has("vp") || has("svp") || has("evp")))
        || (!off("vice president") && pair("vice", "president"))
        || word("head")
        || word("chief")
    {
        Some(Seniority::Executive)
    } else if word("director") {
        Some(Seniority::Director)
    } else if people_manager {
        Some(Seniority::Manager)
    } else if word("principal") {
        Some(Seniority::Principal)
    } else if word("staff") || word("lead") {
        Some(Seniority::Staff)
    } else if word("senior") || word("sr") || roman("III") {
        Some(Seniority::Senior)
    } else if roman("II") || (!off("mid level") && pair("mid", "level")) || word("intermediate") {
        Some(Seniority::Mid)
    } else if word("junior")
        || word("jr")
        || word("graduate")
        || (!off("new grad") && has("grad"))
        || (!off("early career") && pair("early", "career"))
        || (!off("entry level") && pair("entry", "level"))
        || word("associate")
        || roman("I")
    {
        Some(Seniority::Entry)
    } else {
        None
    };
    let lower: Vec<String> = words.iter().map(|(l, _)| l.clone()).collect();
    let added = tables
        .as_ref()
        .map(|t| t.level_hits(&lower))
        .unwrap_or_default();
    let level = builtin
        .into_iter()
        .chain(added)
        .min_by_key(|l| level_rank(*l));
    level.or_else(|| {
        years_min.map(|y| match y {
            0..=1 => Seniority::Entry,
            2..=4 => Seniority::Mid,
            5..=7 => Seniority::Senior,
            _ => Seniority::Staff,
        })
    })
}

/// How specific a level is when a title names several (lower wins): intern, the executive
/// words, director, manager, principal, staff, senior, mid, entry.
fn level_rank(l: Seniority) -> u8 {
    match l {
        Seniority::Intern => 0,
        Seniority::Executive => 1,
        Seniority::Director => 2,
        Seniority::Manager => 3,
        Seniority::Principal => 4,
        Seniority::Staff => 5,
        Seniority::Senior => 6,
        Seniority::Mid => 7,
        Seniority::Entry => 8,
    }
}

// ---------------------------------------------------------------------------------------------
// Years

const NUM: &str =
    r"(\d{1,2}|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|fifteen)";

fn number(s: &str) -> Option<u8> {
    let n = match s {
        "one" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        "eleven" => 11,
        "twelve" => 12,
        "fifteen" => 15,
        d => d.parse().ok()?,
    };
    (1..30).contains(&n).then_some(n)
}

re!(
    Y_RANGE,
    &format!(r"(?i)\b{NUM}\s*(?:-|–|—|to)\s*{NUM}\+?\s*(?:years?|yrs?)\b(?:'|’)?(.{{0,60}})")
);
re!(Y_PLUS, &format!(r"(?i)\b{NUM}\s*\+\s*(?:years?|yrs?)\b"));
re!(
    Y_FLOOR,
    &format!(
        r"(?i)\b(?:at least|a minimum of|minimum of|minimum|min\.?|no less than)\s+{NUM}\s*(?:years?|yrs?)\b"
    )
);
re!(
    Y_PLAIN,
    &format!(
        r"(?i)\b{NUM}\s+(?:years?|yrs?)(?:'|’)?\s+(?:of\s+)?(?:[\w/+#.-]+\s+){{0,4}}?experience\b"
    )
);
re!(
    Y_CUE,
    r"(?i)\b(you|your|require[sd]?|requirements?|need|must|looking for|bring|ideally|candidates?)\b"
);
re!(
    Y_EXPERIENCE,
    r"(?i)\b(experience|exp\.?|professional|industry|working)\b"
);

/// The years of experience a posting asks for: `(min, max)` (`5+ years` -> `(Some(5), None)`,
/// `3-5 years` -> `(Some(3), Some(5))`). The first stated requirement in the text counts (the
/// headline ask comes before the extras); a company describing its own history (`our 10 years of
/// experience`) does not: a plain `N years of experience` counts only on a line that addresses
/// the candidate or a bullet. Owner: A.
pub fn years_of(text: &str) -> (Option<u8>, Option<u8>) {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        // (position in the line, min, max)
        let mut found: Vec<(usize, u8, Option<u8>)> = Vec::new();
        for c in Y_RANGE.captures_iter(line) {
            let (Some(m), Some(a), Some(b)) = (c.get(0), c.get(1), c.get(2)) else {
                continue;
            };
            let tail = c.get(3).map_or("", |t| t.as_str());
            if !Y_EXPERIENCE.is_match(tail) {
                continue;
            }
            if let (Some(lo), Some(hi)) = (
                number(&a.as_str().to_lowercase()),
                number(&b.as_str().to_lowercase()),
            ) && lo <= hi
            {
                found.push((m.start(), lo, Some(hi)));
            }
        }
        for re in [&*Y_PLUS, &*Y_FLOOR] {
            for c in re.captures_iter(line) {
                if let (Some(m), Some(n)) = (c.get(0), c.get(1))
                    && let Some(n) = number(&n.as_str().to_lowercase())
                {
                    found.push((m.start(), n, None));
                }
            }
        }
        let addressed = Y_CUE.is_match(line) || BULLET_LINE.is_match(raw);
        if addressed {
            for c in Y_PLAIN.captures_iter(line) {
                if let (Some(m), Some(n)) = (c.get(0), c.get(1))
                    && let Some(n) = number(&n.as_str().to_lowercase())
                {
                    found.push((m.start(), n, None));
                }
            }
        }
        // Overlapping readings of one phrase: the range wins over its own `N years` tail.
        found.sort_by_key(|(pos, _, max)| (*pos, max.is_none()));
        if let Some((_, lo, hi)) = found.first() {
            return (Some(*lo), *hi);
        }
    }
    (None, None)
}

// ---------------------------------------------------------------------------------------------
// Employment type

/// A board's employment field (`Full-time`, `FullTime`, `Contract`, `Full Time - Permanent`).
fn employment_raw(raw: &str) -> Option<EmploymentType> {
    let k: String = raw
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if k.is_empty() {
        return None;
    }
    let starts = |p: &str| k.starts_with(p);
    if starts("intern") || starts("coop") || starts("apprentice") {
        Some(EmploymentType::Internship)
    } else if starts("parttime") {
        Some(EmploymentType::PartTime)
    } else if starts("contract") || starts("freelance") || starts("consult") {
        Some(EmploymentType::Contract)
    } else if starts("temp") || starts("seasonal") || starts("fixedterm") {
        Some(EmploymentType::Temporary)
    } else if starts("fulltime") || starts("permanent") || starts("regular") || k == "salaried" {
        Some(EmploymentType::FullTime)
    } else {
        None
    }
}

re!(E_TITLE_INTERN, r"(?i)\b(intern|internship|co-?op)\b");
re!(
    E_TITLE_CONTRACT,
    r"(?i)\b(contract|contractor|freelance|fixed[- ]term)\b"
);
re!(E_TITLE_PART, r"(?i)\bpart[- ]?time\b");
re!(E_TITLE_TEMP, r"(?i)\b(temporary|temp|seasonal)\b");
re!(E_TITLE_FULL, r"(?i)\bfull[- ]?time\b");
re!(
    E_TEXT,
    r"(?i)\b(?:employment type|job type|position type|type of employment)\s*[:\-]\s*(full[- ]?time|part[- ]?time|contract(?:or)?|temporary|internship|permanent)|\b(?:this is an?|we are hiring an?|we're hiring an?|it is an?|is an?)\s+(full[- ]?time|part[- ]?time|contract|temporary|paid)\s+(?:\w+\s+){0,2}?(role|position|job|opportunity|internship|contract)\b"
);

/// Employment type from the board's field, else the title, else an explicit statement in the
/// text (`Employment type: Contract`, `This is a full-time position`). Owner: A.
pub fn employment_of(raw: &str, title: &str, text: &str) -> Option<EmploymentType> {
    if let Some(e) = employment_raw(raw) {
        return Some(e);
    }
    if E_TITLE_INTERN.is_match(title) {
        return Some(EmploymentType::Internship);
    }
    if E_TITLE_CONTRACT.is_match(title) {
        return Some(EmploymentType::Contract);
    }
    if E_TITLE_PART.is_match(title) {
        return Some(EmploymentType::PartTime);
    }
    if E_TITLE_TEMP.is_match(title) {
        return Some(EmploymentType::Temporary);
    }
    if E_TITLE_FULL.is_match(title) {
        return Some(EmploymentType::FullTime);
    }
    let c = E_TEXT.captures(text)?;
    if let Some(field) = c.get(1) {
        return employment_raw(field.as_str());
    }
    let kind = c.get(2)?.as_str().to_lowercase();
    let noun = c.get(3).map_or("", |m| m.as_str()).to_lowercase();
    if kind == "paid" {
        return (noun == "internship").then_some(EmploymentType::Internship);
    }
    if noun == "internship" {
        return Some(EmploymentType::Internship);
    }
    employment_raw(&kind)
}

// ---------------------------------------------------------------------------------------------
// Country, sponsorship

/// ISO alpha-2 country from the board's country field, else the location line. Owner: A.
pub fn country_of(raw: &str, location: &str) -> Option<String> {
    let raw = raw.trim();
    if !raw.is_empty()
        && let Some(c) = crate::geo::iso_alpha2(raw)
    {
        return Some(c.to_string());
    }
    crate::geo::location_iso(location).map(str::to_string)
}

re!(
    OFFERS_SPONSOR,
    r"(?i)\b(we|the company|this role|this position)\s+(can|will|do|does|are able to|is able to)\s+(offer|provide|support|sponsor)\b[^.]{0,30}\b(visa|sponsorship|sponsor)|\b(visa\s+)?sponsorship\s+(is\s+)?(available|offered|provided|possible)\b|\bwe\s+sponsor\s+(work\s+)?visas?\b|\boffers?\s+visa\s+sponsorship\b"
);

/// What the text says about visa sponsorship: a refusal wins over an offer (`Sponsorship is not
/// available` is a refusal). `None` when it says nothing.
pub fn sponsorship_of(text: &str) -> Option<Sponsorship> {
    if crate::rank::refuses_sponsorship(text) {
        Some(Sponsorship::Refuses)
    } else if OFFERS_SPONSOR.is_match(text) {
        Some(Sponsorship::Offers)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------------------------
// Sections

re!(
    S_MUST,
    r"(?i)^(?:the\s+)?(requirements?|required qualifications?|required skills( and experience)?|minimum qualifications?|basic qualifications?|qualifications?|what you('|’)?ll need|what you will need|what you need|what we('|’)?re looking for|what we are looking for|we('|’)?re looking for|who you are|you have|you are|you('|’)?ll have|you might be a fit|must[- ]haves?|about you|skills( and experience)?|what you bring|what you('|’)?ll bring|your background|your experience|experience)\b"
);
re!(
    S_NICE,
    r"(?i)^(nice[- ]to[- ]haves?|preferred( qualifications?| skills| experience)?|bonus( points)?|pluses|it('|’)?s a plus|extra credit|ideally|even better|great to have|good to have|desired( qualifications?| skills)?)\b"
);
re!(
    S_DO,
    r"(?i)^(responsibilities|key responsibilities|your responsibilities|duties|what you('|’)?ll do|what you will do|what you('|’)?ll be doing|what you will be doing|what you('|’)?ll work on|in this role|day[- ]to[- ]day|your role|your impact|the work|how you('|’)?ll make an impact|your mission|what the job involves)\b"
);
re!(
    S_BENEFITS,
    r"(?i)^(benefits|perks|what we offer|we offer|compensation|pay|salary|total rewards|our benefits|why join( us)?|why work (here|with us|at)|what('|’)?s in it for you|life at)\b"
);
re!(
    S_ABOUT,
    r"(?i)^(about|who we are|our (mission|story|company|team|values|stack)|overview|company overview|role overview|position overview|summary|position summary|job summary|the role|the opportunity|the team|the company|job description|description|introduction)\b"
);
re!(
    S_OTHER,
    r"(?i)^(how to apply|equal opportunity|equal employment|eeo|location|locations|work location|the interview process|interview process|our process|hiring process|accommodations?|diversity|privacy|notice)\b"
);
re!(
    S_WEAK,
    r"(?i)^(you have|you are|you will|you('|’)?ll|experience|your experience|pay|salary|description|summary|introduction|notice|privacy|locations?|duties|ideally)\b"
);
re!(S_BOLD, r"^\s*(\*\*|__)(.+?)(\*\*|__)\s*:?\s*$");

/// A heading line's text and kind, or `None` for a body line.
fn heading_of(raw: &str) -> Option<(String, SectionKind)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || BULLET_LINE.is_match(raw) {
        return None;
    }
    let marked = trimmed.starts_with('#') || S_BOLD.is_match(trimmed);
    let inner = S_BOLD
        .captures(trimmed)
        .and_then(|c| c.get(2).map(|m| m.as_str().to_string()))
        .unwrap_or_else(|| trimmed.to_string());
    let head = HEADING_HASH.replace_all(&inner, "");
    let colon = head.trim_end().ends_with(':');
    let head = HEADING_TAIL.replace_all(head.trim(), "");
    let head = head.trim().to_string();
    let n = head.chars().count();
    if n == 0 || n > 60 || head.ends_with(['.', '!', '?', ',', ';']) {
        return None;
    }
    let words = head.split_whitespace().count();
    if words > 8 {
        return None;
    }
    let kinds: [(&Re, SectionKind); 6] = [
        (&*S_NICE, SectionKind::Nice),
        (&*S_MUST, SectionKind::Must),
        (&*S_DO, SectionKind::Do),
        (&*S_BENEFITS, SectionKind::Benefits),
        (&*S_ABOUT, SectionKind::About),
        (&*S_OTHER, SectionKind::Other),
    ];
    let known = kinds.iter().find_map(|(re, kind)| {
        re.find(&head)
            .map(|m| (*kind, head[m.end()..].split_whitespace().count()))
    });
    // A known heading counts when marked (`#`, bold, a colon) or when little follows its words
    // (`About the role`); a weak one (`You have`, `Experience`) only when nothing does, so a
    // sentence that happens to start the same way stays body text.
    let weak = S_WEAK.is_match(&head);
    match known {
        Some((kind, tail)) if marked || colon || (tail <= 3 && !(weak && tail > 0)) => {
            Some((head, kind))
        }
        _ if marked || colon => Some((head, SectionKind::Other)),
        _ => None,
    }
}

/// The description cut into its sections (about, what you will do, must, nice, benefits): each
/// heading starts one, the text before the first is the opening (`heading` empty, kind
/// `About`), bullets are kept apart from paragraphs, and empty sections are dropped. Owner: A.
pub fn sections_of(description: &str) -> Vec<JobSection> {
    let mut out: Vec<JobSection> = vec![JobSection {
        kind: SectionKind::About,
        ..JobSection::default()
    }];
    for raw in description.replace('\r', "").lines() {
        if raw.trim().is_empty() {
            continue;
        }
        if let Some((heading, kind)) = heading_of(raw) {
            out.push(JobSection {
                heading,
                kind,
                ..JobSection::default()
            });
            continue;
        }
        let Some(cur) = out.last_mut() else { continue };
        let line: String = BULLET_LINE
            .replace_all(raw, "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if line.is_empty() {
            continue;
        }
        if BULLET_LINE.is_match(raw) {
            cur.bullets.push(line);
        } else {
            cur.paragraphs.push(line);
        }
    }
    out.retain(|s| !(s.paragraphs.is_empty() && s.bullets.is_empty()));
    out
}

// ---------------------------------------------------------------------------------------------
// Skills view

/// The posting's required and preferred keywords, each marked have or missing against the
/// user's CONFIRMED skills (aliases count as the same skill); `via` is the user's own spelling
/// when it differs from the posting's (`Postgres` for `PostgreSQL`).
pub fn skills_view(facts: &JobFacts, skills: &[Skill]) -> SkillsView {
    let aliases = AliasTable::with_skills(skills);
    let mark = |name: &String| {
        let by = covering_skill(skills, name, &aliases);
        SkillMark {
            name: name.clone(),
            have: by.is_some(),
            via: by
                .map(|s| s.name.clone())
                .filter(|n| !n.eq_ignore_ascii_case(name)),
        }
    };
    SkillsView {
        must: facts.must.iter().map(mark).collect(),
        nice: facts.nice.iter().map(mark).collect(),
    }
}

/// Round 4: the posting's required and preferred skills read under the user's own keyword rules
/// (their skills and aliases, `MatchRules::extra_keywords` and `ignored_keywords`), each marked
/// have or missing: the same reading the score's skills part counts (`rank`), so the MATCH
/// sheet and the score agree. Stored facts were derived without the user's rules; this is read
/// from the posting itself.
pub fn skills_view_for(
    posting: &Posting,
    skills: &[Skill],
    rules: &crate::types::MatchRules,
    now: Timestamp,
) -> SkillsView {
    let target = target_of(posting, now);
    let read = crate::skills::posting_skills(
        skills,
        &target,
        &crate::skills::KeywordRules::new(skills, rules),
    );
    let mark = |a: &crate::skills::AskedSkill<'_>| SkillMark {
        name: a.keyword.clone(),
        have: a.by.is_some(),
        via: a
            .by
            .map(|s| s.name.clone())
            .filter(|n| !n.eq_ignore_ascii_case(&a.keyword)),
    };
    SkillsView {
        must: read.must.iter().map(mark).collect(),
        nice: read.nice.iter().map(mark).collect(),
    }
}

/// SHA-256 (hex) over everything in a posting that facts are derived from: the posting as
/// stored, with `fetched_at` cleared (a re-fetch alone never re-derives).
///
/// Round 4: the hash also covers [`FACTS_VERSION`], so a change to how facts are read (the
/// early-career level words, the keyword rules) re-derives every stored posting on the next
/// sweep, as a changed posting would be.
pub fn content_hash(posting: &Posting) -> String {
    let mut p = posting.clone();
    p.fetched_at = Timestamp::UNIX_EPOCH;
    let json = serde_json::to_vec(&p).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(FACTS_VERSION.as_bytes());
    // Round 5: the user's word tables in force (none: the hash is as before).
    if let Some(sig) = crate::tables::signature() {
        h.update(sig.as_bytes());
    }
    h.update(&json);
    hex::encode(h.finalize())
}

/// The version of the fact readers, part of [`content_hash`]: bump it when `derive` reads a
/// posting differently. 3: round 4 correction (the topics table, `lexicon::TOPICS`, which
/// `JobFacts::domains` is read with). The host re-derives every stored posting whose hash
/// differs at start, from the stored postings (`FeedService::refresh_stored`).
pub const FACTS_VERSION: &str = "facts-3\n";

/// The facts version in force: [`FACTS_VERSION`], plus the fingerprint of the user's word
/// tables when there are any (`tables::signature`). The host keeps it (kv
/// `catalog.facts_version`) and re-derives the stored postings when it differs.
pub fn facts_version() -> String {
    match crate::tables::signature() {
        Some(sig) => format!("{}+{sig}", FACTS_VERSION.trim()),
        None => FACTS_VERSION.trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_hash_ignores_the_fetch_time() {
        let a = Posting {
            role: "Platform Engineer".into(),
            fetched_at: Timestamp::from_unix(1),
            ..Posting::default()
        };
        let b = Posting {
            fetched_at: Timestamp::from_unix(2),
            ..a.clone()
        };
        assert_eq!(content_hash(&a), content_hash(&b));
        let c = Posting {
            description: "changed".into(),
            ..a.clone()
        };
        assert_ne!(content_hash(&a), content_hash(&c));
        assert_eq!(content_hash(&a).len(), 64);
    }

    #[test]
    fn numbers_in_words() {
        assert_eq!(number("five"), Some(5));
        assert_eq!(number("12"), Some(12));
        assert_eq!(number("0"), None);
        assert_eq!(number("40"), None);
    }
}
