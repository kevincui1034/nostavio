//! Portal keys and per-family portal knowledge (round 3, §4.5).
//!
//! - [`detect_portal`]: host-suffix and path rules only (never a bare substring), so
//!   `myworkdayjobs.com.evil.example` is `Other`. A `/careers/JobDetail` page is `Avature` (a
//!   working name: the vendor is inferred from the URL shape and unconfirmed); `Phenom` is only
//!   its own hosts.
//! - [`posting_key`]: the Greenhouse, Lever and Ashby shapes exactly as before, plus Workday,
//!   Avature, iCIMS, Oracle, SmartRecruiters and Workable (the key table in §4.5).
//! - [`tenant_of`] / [`tenant_of_key`]: the company site a posting belongs to (the unit of
//!   sign-in, trust and pacing).
//! - [`board_from_url`]: a careers page link as a board the feed reads.
//! - [`posting_from_jsonld`]: a posting from schema.org `JobPosting` JSON-LD.
//! - [`profile`]: the static [`PortalProfile`] per family.
//!
//! **Loopback replicas.** The sandbox's local replica forms (`fixtures/forms/README.md`) are
//! recognised on loopback hosts only (`127.0.0.1`, `localhost`, `[::1]`), by their first path
//! segment: `/wd/{t}/...` is Workday, `/av/{t}/...` Avature, `/ic/{t}/...` iCIMS and
//! `/shared/{t}/...` `Other`. Their boards carry `sandbox` as the second label
//! (`{t}.sandbox.{site}` for Workday, `{t}.sandbox` for the rest) and their tenant is `{t}`, so
//! the sandbox runs the same code as a real site and a replica key can never equal a real one.
//!
//! The original URL is always kept in `Posting.url`; never rebuild a URL from a key.
//!
//! Owner: C (fill engine).

use serde_json::Value;
use url::Url;

use crate::types::{BoardRef, Portal, Posting, PostingKey, Timestamp, WorkMode};
use crate::wizard::StepKind;

// ---------------------------------------------------------------------------------------------
// URL helpers
// ---------------------------------------------------------------------------------------------

fn parse_link(raw: &str) -> Option<Url> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 4096 {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let with_scheme = if lower.starts_with("http://") || lower.starts_with("https://") {
        t.to_string()
    } else if t.contains("://") {
        return None;
    } else {
        format!("https://{t}")
    };
    let u = Url::parse(&with_scheme).ok()?;
    matches!(u.scheme(), "http" | "https").then_some(u)
}

fn query(u: &Url, name: &str) -> Option<String> {
    u.query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn clean_board(s: &str) -> Option<String> {
    let b = s.trim().to_lowercase();
    let ok = !b.is_empty()
        && b.len() <= 100
        && b.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    ok.then_some(b)
}

fn clean_id(s: &str, digits_only: bool) -> Option<String> {
    let id = s.trim();
    let ok = !id.is_empty()
        && id.len() <= 100
        && if digits_only {
            id.chars().all(|c| c.is_ascii_digit())
        } else {
            id.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
    ok.then(|| {
        if digits_only {
            id.to_string()
        } else {
            id.to_lowercase()
        }
    })
}

/// A board guess for an embed on an employer's own site: the first host label that is not a
/// generic prefix (`careers.acme.example` -> `acme`).
fn board_from_host(host: &str) -> Option<String> {
    const GENERIC: &[&str] = &[
        "www", "careers", "career", "jobs", "job", "boards", "apply", "work",
    ];
    let labels: Vec<&str> = host.split('.').filter(|l| !l.is_empty()).collect();
    if labels.len() < 2 {
        return None;
    }
    let rest = &labels[..labels.len() - 1];
    rest.iter()
        .find(|l| !GENERIC.contains(l))
        .and_then(|l| clean_board(l))
}

fn host_of(u: &Url) -> Option<String> {
    let h = u.host_str()?.trim_end_matches('.').to_lowercase();
    (!h.is_empty()).then_some(h)
}

fn segments(u: &Url) -> Vec<String> {
    u.path_segments()
        .map(|s| {
            s.filter(|x| !x.is_empty())
                .map(|x| percent_decode(x).unwrap_or_else(|| x.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// `%20` and friends in a path segment (ASCII only; anything odd leaves the segment as is).
fn percent_decode(s: &str) -> Option<String> {
    if !s.contains('%') {
        return Some(s.to_string());
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn host_is(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

fn is_loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1")
}

/// `wd1` .. `wd999`.
fn is_wd_label(l: &str) -> bool {
    l.len() >= 3
        && l.len() <= 5
        && l.starts_with("wd")
        && l[2..].chars().all(|c| c.is_ascii_digit())
}

/// A locale path segment: `en-US`, `en_US`, `fr`.
fn is_locale(s: &str) -> bool {
    let b = s.as_bytes();
    match b.len() {
        2 => b.iter().all(u8::is_ascii_alphabetic),
        5 => {
            b[..2].iter().all(u8::is_ascii_alphabetic)
                && (b[2] == b'-' || b[2] == b'_')
                && b[3..].iter().all(u8::is_ascii_alphabetic)
        }
        _ => false,
    }
}

fn eq_ci(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// The replica family on a loopback host: (`wd` | `av` | `ic` | `shared`, tenant slug, the
/// segments after the tenant).
fn replica(u: &Url) -> Option<(&'static str, String, Vec<String>)> {
    let host = host_of(u)?;
    if !is_loopback(&host) {
        return None;
    }
    let segs = segments(u);
    let family = match segs.first().map(String::as_str) {
        Some("wd") => "wd",
        Some("av") => "av",
        Some("ic") => "ic",
        Some("shared") => "shared",
        _ => return None,
    };
    let t = segs.get(1).and_then(|s| clean_board(s))?;
    if t.contains('.') {
        return None;
    }
    Some((family, t, segs[2..].to_vec()))
}

const SANDBOX: &str = "sandbox";

// ---------------------------------------------------------------------------------------------
// detect_portal
// ---------------------------------------------------------------------------------------------

/// The pages of the vendor careers-site family after a `careers` segment.
const AVATURE_PAGES: &[&str] = &[
    "jobdetail",
    "applicationmethods",
    "applicationform",
    "register",
    "login",
    "talentnetwork",
    "yourapplications",
    "myapplications",
];

/// The ATS behind a URL, by host suffix and path rules only (no bare substring). Unknown hosts
/// are `Portal::Other`.
pub fn detect_portal(url: &str) -> Portal {
    if let Some(key) = posting_key(url) {
        return key.portal;
    }
    let Some(u) = parse_link(url) else {
        return Portal::Other;
    };
    let Some(host) = host_of(&u) else {
        return Portal::Other;
    };
    if let Some((family, _, _)) = replica(&u) {
        return match family {
            "wd" => Portal::Workday,
            "av" => Portal::Avature,
            "ic" => Portal::Icims,
            _ => Portal::Other,
        };
    }
    if host_is(&host, "greenhouse.io") {
        return Portal::Greenhouse;
    }
    if host_is(&host, "lever.co") {
        return Portal::Lever;
    }
    if host_is(&host, "ashbyhq.com") {
        return Portal::Ashby;
    }
    if host_is(&host, "workable.com") {
        return Portal::Workable;
    }
    if host_is(&host, "myworkdayjobs.com") || host_is(&host, "myworkdaysite.com") {
        return Portal::Workday;
    }
    if host_is(&host, "icims.com") {
        return Portal::Icims;
    }
    if host_is(&host, "smartrecruiters.com") {
        return Portal::SmartRecruiters;
    }
    if host_is(&host, "oraclecloud.com")
        && host.split('.').any(|l| l == "fa")
        && u.path()
            .to_ascii_lowercase()
            .contains("/hcmui/candidateexperience")
    {
        return Portal::Oracle;
    }
    if host_is(&host, "phenompeople.com") {
        return Portal::Phenom;
    }
    if host_is(&host, "avature.net") || avature_page(&segments(&u)).is_some() {
        return Portal::Avature;
    }
    Portal::Other
}

/// The index of the `careers` segment followed by one of the family's pages.
fn avature_page(segs: &[String]) -> Option<usize> {
    segs.windows(2)
        .position(|w| eq_ci(&w[0], "careers") && AVATURE_PAGES.iter().any(|p| eq_ci(&w[1], p)))
}

// ---------------------------------------------------------------------------------------------
// posting_key
// ---------------------------------------------------------------------------------------------

/// Canonical dedupe key from any link form: board pages, `?gh_jid=` embeds, apply pages,
/// Lever `/apply` suffixes, Ashby `/application`; Workday, the vendor careers sites, iCIMS,
/// Oracle, SmartRecruiters and Workable (§4.5), and the loopback replicas. `None` for links that
/// do not identify one posting on a supported system. Tracking parameters are ignored.
pub fn posting_key(url: &str) -> Option<PostingKey> {
    let u = parse_link(url)?;
    let host = host_of(&u)?;
    let segs: Vec<&str> = u
        .path_segments()
        .map(|s| s.filter(|x| !x.is_empty()).collect())
        .unwrap_or_default();

    if host == "greenhouse.io" || host.ends_with(".greenhouse.io") {
        // boards.greenhouse.io/embed/job_app?for=acme&token=123
        if segs.first() == Some(&"embed") {
            let board = query(&u, "for").and_then(|b| clean_board(&b))?;
            let id = query(&u, "token")
                .or_else(|| query(&u, "gh_jid"))
                .and_then(|i| clean_id(&i, true))?;
            return Some(PostingKey::new(Portal::Greenhouse, board, id));
        }
        // {board}/jobs/{id}
        if let Some(i) = segs.iter().position(|s| *s == "jobs")
            && i >= 1
            && let Some(id) = segs.get(i + 1).and_then(|s| clean_id(s, true))
            && let Some(board) = clean_board(segs[i - 1])
        {
            return Some(PostingKey::new(Portal::Greenhouse, board, id));
        }
        // {board}?gh_jid={id}
        let id = query(&u, "gh_jid").and_then(|i| clean_id(&i, true))?;
        let board = query(&u, "for")
            .or_else(|| segs.first().map(|s| s.to_string()))
            .and_then(|b| clean_board(&b))?;
        return Some(PostingKey::new(Portal::Greenhouse, board, id));
    }

    if host == "jobs.lever.co" || (host.starts_with("jobs.") && host.ends_with(".lever.co")) {
        let board = segs.first().and_then(|s| clean_board(s))?;
        let id = segs.get(1).and_then(|s| clean_id(s, false))?;
        if id == "apply" {
            return None;
        }
        return Some(PostingKey::new(Portal::Lever, board, id));
    }

    if host == "jobs.ashbyhq.com" {
        let board = segs.first().and_then(|s| clean_board(s))?;
        let id = segs.get(1).and_then(|s| clean_id(s, false))?;
        if id == "application" || id == "embed" {
            return None;
        }
        return Some(PostingKey::new(Portal::Ashby, board, id));
    }

    if let Some(k) = gated_key(&u, &host) {
        return Some(k);
    }

    // An employer's own careers page with an embedded board.
    if let Some(id) = query(&u, "gh_jid").and_then(|i| clean_id(&i, true)) {
        let board = query(&u, "for")
            .and_then(|b| clean_board(&b))
            .or_else(|| board_from_host(&host))?;
        return Some(PostingKey::new(Portal::Greenhouse, board, id));
    }
    if let Some(id) = query(&u, "ashby_jid").and_then(|i| clean_id(&i, false)) {
        let board = board_from_host(&host)?;
        return Some(PostingKey::new(Portal::Ashby, board, id));
    }
    None
}

/// Words after the requisition segment that are actions, not part of the posting's path.
const WORKDAY_ACTIONS: &[&str] = &[
    "apply",
    "autofillwithresume",
    "applymanually",
    "usemylastapplication",
    "login",
];

/// Workday: the segments after `{site}` (`job/{loc}/{slug}_{req}[/apply...]` or
/// `apply/{req}/...`) -> the requisition id.
fn workday_req(after_site: &[String]) -> Option<String> {
    match after_site
        .first()
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("job") | Some("details") => {
            let seg = after_site[1..]
                .iter()
                .filter(|s| !WORKDAY_ACTIONS.iter().any(|a| eq_ci(s, a)))
                .rfind(|s| s.contains('_'))?;
            let (_, req) = seg.rsplit_once('_')?;
            clean_id(req, false)
        }
        Some("apply") => after_site.get(1).and_then(|s| clean_id(s, false)),
        _ => None,
    }
}

/// The key of a posting on a gated portal or a loopback replica.
fn gated_key(u: &Url, host: &str) -> Option<PostingKey> {
    if let Some((family, t, rest)) = replica(u) {
        return match family {
            "wd" => {
                let site = rest.first().and_then(|s| clean_board(s))?;
                let req = workday_req(&rest[1..])?;
                Some(PostingKey::new(
                    Portal::Workday,
                    format!("{t}.{SANDBOX}.{site}"),
                    req,
                ))
            }
            "av" => avature_id(u, &rest)
                .map(|id| PostingKey::new(Portal::Avature, format!("{t}.{SANDBOX}"), id)),
            "ic" => {
                (rest.first().map(String::as_str) == Some("jobs")).then_some(())?;
                let id = rest.get(1).and_then(|s| clean_id(s, true))?;
                Some(PostingKey::new(Portal::Icims, format!("{t}.{SANDBOX}"), id))
            }
            _ => {
                // /shared/{t}/apply/{id}[/...]
                (rest.first().map(String::as_str) == Some("apply")).then_some(())?;
                let id = rest.get(1).and_then(|s| clean_id(s, false))?;
                Some(PostingKey::new(Portal::Other, format!("{t}.{SANDBOX}"), id))
            }
        };
    }
    let labels: Vec<&str> = host.split('.').collect();
    let segs = segments(u);

    // {t}.wd{n}.myworkdayjobs.com/[locale/]{site}/job/.../{slug}_{req}
    if labels.len() == 4
        && labels[2] == "myworkdayjobs"
        && labels[3] == "com"
        && is_wd_label(labels[1])
    {
        let t = clean_board(labels[0]).filter(|t| !t.contains('.'))?;
        let start = usize::from(segs.first().is_some_and(|s| is_locale(s)));
        let site = segs.get(start).and_then(|s| clean_board(s))?;
        let req = workday_req(segs.get(start + 1..)?)?;
        return Some(PostingKey::new(
            Portal::Workday,
            format!("{t}.{}.{site}", labels[1]),
            req,
        ));
    }
    // wd{n}.myworkdaysite.com/[locale/]recruiting/{t}/{site}/job/.../{slug}_{req}
    if labels.len() == 3
        && labels[1] == "myworkdaysite"
        && labels[2] == "com"
        && is_wd_label(labels[0])
    {
        let start = usize::from(segs.first().is_some_and(|s| is_locale(s)));
        if !segs.get(start).is_some_and(|s| eq_ci(s, "recruiting")) {
            return None;
        }
        let t = segs.get(start + 1).and_then(|s| clean_board(s))?;
        let site = segs.get(start + 2).and_then(|s| clean_board(s))?;
        let req = workday_req(segs.get(start + 3..)?)?;
        return Some(PostingKey::new(
            Portal::Workday,
            format!("{t}.{}.{site}", labels[0]),
            req,
        ));
    }
    // {x}.icims.com/jobs/{id}/...
    if labels.len() == 3 && labels[1] == "icims" && labels[2] == "com" {
        let board = clean_board(labels[0])?;
        let i = segs.iter().position(|s| eq_ci(s, "jobs"))?;
        let id = segs.get(i + 1).and_then(|s| clean_id(s, true))?;
        return Some(PostingKey::new(Portal::Icims, board, id));
    }
    // {pod}.fa.{region}.oraclecloud.com/hcmUI/CandidateExperience/{lang}/sites/{site}/job/{id}
    if labels.len() == 5 && labels[1] == "fa" && labels[3] == "oraclecloud" && labels[4] == "com" {
        let pod = clean_board(labels[0])?;
        let lower: Vec<String> = segs.iter().map(|s| s.to_ascii_lowercase()).collect();
        if lower.first().map(String::as_str) != Some("hcmui")
            || lower.get(1).map(String::as_str) != Some("candidateexperience")
        {
            return None;
        }
        let si = lower.iter().position(|s| s == "sites")?;
        let site = segs.get(si + 1).and_then(|s| clean_board(s))?;
        let ji = lower.iter().skip(si + 2).position(|s| s == "job")? + si + 2;
        let id = segs.get(ji + 1).and_then(|s| clean_id(s, true))?;
        return Some(PostingKey::new(Portal::Oracle, format!("{pod}.{site}"), id));
    }
    // jobs.smartrecruiters.com/{company}/{id}-slug
    if host == "jobs.smartrecruiters.com" {
        let company = segs.first().and_then(|s| clean_board(s))?;
        let seg = segs.get(1)?;
        let digits: String = seg.chars().take_while(char::is_ascii_digit).collect();
        let rest = &seg[digits.len()..];
        if digits.len() < 5 || !(rest.is_empty() || rest.starts_with('-')) {
            return None;
        }
        return Some(PostingKey::new(Portal::SmartRecruiters, company, digits));
    }
    // apply.workable.com/{account}/j/{shortcode}[/apply]
    if host == "apply.workable.com" {
        let account = segs.first().and_then(|s| clean_board(s))?;
        if !segs.get(1).is_some_and(|s| s == "j") {
            return None;
        }
        let code = segs.get(2).and_then(|s| clean_id(s, false))?;
        return Some(PostingKey::new(Portal::Workable, account, code));
    }
    // The vendor careers-site family on its own host: /…/careers/JobDetail[/{slug}]/{id}.
    if let Some(id) = avature_id(u, &segs) {
        let board = clean_board(host)?;
        return Some(PostingKey::new(Portal::Avature, board, id));
    }
    None
}

/// The job id of a vendor careers-site page: the last all-digit segment after
/// `careers/JobDetail`, or the `jobId` query on one of the family's pages.
fn avature_id(u: &Url, segs: &[String]) -> Option<String> {
    let i = avature_page(segs)?;
    if eq_ci(&segs[i + 1], "jobdetail")
        && let Some(id) = segs[i + 2..]
            .iter()
            .rev()
            .find(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .and_then(|s| clean_id(s, true))
    {
        return Some(id);
    }
    query(u, "jobId").and_then(|q| clean_id(&q, false))
}

// ---------------------------------------------------------------------------------------------
// Tenants and boards
// ---------------------------------------------------------------------------------------------

/// The company site a URL belongs to, per the key table in §4.5: Workday `{t}.wd{n}`, the vendor
/// careers sites, iCIMS and Oracle the host, SmartRecruiters the company slug, Workable the
/// account; Greenhouse, Lever and Ashby the board; a loopback replica its `{t}`. Works on the
/// posting page and on the portal's sign-in, step and applications pages. `None` for anything
/// not recognised (near misses included).
pub fn tenant_of(url: &str) -> Option<String> {
    let u = parse_link(url)?;
    let host = host_of(&u)?;
    if let Some((_, t, _)) = replica(&u) {
        return Some(t);
    }
    let labels: Vec<&str> = host.split('.').collect();
    match detect_portal(url) {
        Portal::Workday => {
            if labels.len() == 4
                && labels[2] == "myworkdayjobs"
                && labels[3] == "com"
                && is_wd_label(labels[1])
            {
                let t = clean_board(labels[0])?;
                return Some(format!("{t}.{}", labels[1]));
            }
            if labels.len() == 3 && labels[1] == "myworkdaysite" && is_wd_label(labels[0]) {
                let segs = segments(&u);
                let i = segs.iter().position(|s| eq_ci(s, "recruiting"))?;
                let t = segs.get(i + 1).and_then(|s| clean_board(s))?;
                return Some(format!("{t}.{}", labels[0]));
            }
            None
        }
        Portal::Icims => (labels.len() == 3 && labels[1] == "icims").then_some(host),
        Portal::Oracle => (labels.len() == 5 && labels[1] == "fa").then_some(host),
        Portal::Avature => clean_board(&host),
        Portal::SmartRecruiters | Portal::Workable
            if host == "jobs.smartrecruiters.com" || host == "apply.workable.com" =>
        {
            posting_key(url)
                .map(|k| k.board)
                .or_else(|| segments(&u).first().and_then(|s| clean_board(s)))
                .filter(|b| !b.contains('.'))
        }
        Portal::SmartRecruiters | Portal::Workable => None,
        Portal::Greenhouse | Portal::Lever | Portal::Ashby => posting_key(url)
            .map(|k| k.board)
            .or_else(|| board_from_url(url).map(|b| b.board)),
        Portal::Phenom | Portal::Other => None,
    }
}

/// The tenant of a stored key (the same tenant [`tenant_of`] gives for the posting's URL).
/// Oracle keys do not carry the host's region, so they give `None`: use `tenant_of(&posting.url)`.
pub fn tenant_of_key(key: &PostingKey) -> Option<String> {
    let b = key.board.as_str();
    if b.is_empty() {
        return None;
    }
    let labels: Vec<&str> = b.split('.').collect();
    let sandbox = labels.get(1) == Some(&SANDBOX);
    match key.portal {
        Portal::Workday => {
            if labels.len() == 3 && is_wd_label(labels[1]) {
                Some(format!("{}.{}", labels[0], labels[1]))
            } else if labels.len() == 3 && sandbox {
                Some(labels[0].to_string())
            } else {
                None
            }
        }
        Portal::Avature | Portal::Icims | Portal::Other if sandbox && labels.len() == 2 => {
            Some(labels[0].to_string())
        }
        Portal::Avature => Some(b.to_string()),
        Portal::Icims => (!b.contains('.')).then(|| format!("{b}.icims.com")),
        Portal::Oracle | Portal::Phenom | Portal::Other => None,
        Portal::SmartRecruiters
        | Portal::Workable
        | Portal::Greenhouse
        | Portal::Lever
        | Portal::Ashby => Some(b.to_string()),
    }
}

/// `fernway` -> `Fernway`, `northcove-health` -> `Northcove Health`.
fn display_guess(slug: &str) -> String {
    slug.split(['-', '_', '.'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Greenhouse path segments that are not a board.
const GREENHOUSE_RESERVED: &[&str] = &["embed", "v1", "api", "jobs", "boards"];

/// A careers page link as a board the feed can read (`boards.resolve`): the portal and board
/// slug, `company` a display guess from the slug, `domain` `None`. `None` when the link is not a
/// Greenhouse, Lever or Ashby board (`NOT A BOARD WE READ`).
pub fn board_from_url(url: &str) -> Option<BoardRef> {
    let u = parse_link(url)?;
    let host = host_of(&u)?;
    let segs: Vec<String> = segments(&u);
    let first = segs.first().map(String::as_str);
    let make = |portal: Portal, board: String| BoardRef {
        portal,
        company: display_guess(&board),
        board,
        domain: None,
    };
    if host_is(&host, "greenhouse.io") {
        if let Some(b) = query(&u, "for").and_then(|b| clean_board(&b)) {
            return Some(make(Portal::Greenhouse, b));
        }
        // boards-api.greenhouse.io/v1/boards/{board}/jobs
        if first == Some("v1") && segs.get(1).map(String::as_str) == Some("boards") {
            let b = segs.get(2).and_then(|s| clean_board(s))?;
            return Some(make(Portal::Greenhouse, b));
        }
        let b = first.and_then(clean_board)?;
        if GREENHOUSE_RESERVED.contains(&b.as_str()) || b.contains('.') {
            return None;
        }
        return Some(make(Portal::Greenhouse, b));
    }
    if host == "jobs.lever.co" || (host.starts_with("jobs.") && host.ends_with(".lever.co")) {
        let b = first.and_then(clean_board)?;
        return (!b.contains('.') && b != "apply").then(|| make(Portal::Lever, b));
    }
    if host == "jobs.ashbyhq.com" {
        let b = first.and_then(clean_board)?;
        return (!b.contains('.') && b != "api" && b != "embed").then(|| make(Portal::Ashby, b));
    }
    // An employer's careers page embedding a Greenhouse board names it with `for=`.
    if query(&u, "gh_jid").is_some() || u.path().contains("embed") {
        let b = query(&u, "for").and_then(|b| clean_board(&b))?;
        return (!b.contains('.')).then(|| make(Portal::Greenhouse, b));
    }
    None
}

// ---------------------------------------------------------------------------------------------
// schema.org JobPosting
// ---------------------------------------------------------------------------------------------

/// Longest JSON-LD script read.
const MAX_JSONLD: usize = 2 * 1024 * 1024;
/// Longest description kept.
const MAX_DESCRIPTION: usize = 200_000;

fn is_job_posting(v: &Value) -> bool {
    match v.get("@type") {
        Some(Value::String(s)) => s.eq_ignore_ascii_case("JobPosting"),
        Some(Value::Array(a)) => a.iter().any(|t| {
            t.as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("JobPosting"))
        }),
        _ => false,
    }
}

/// The first `JobPosting` object: top level, inside an array, or in `@graph` (two levels deep
/// at most).
fn find_job_posting(v: &Value, depth: u8) -> Option<&Value> {
    if depth > 3 {
        return None;
    }
    match v {
        Value::Object(_) if is_job_posting(v) => Some(v),
        Value::Object(m) => m.get("@graph").and_then(|g| find_job_posting(g, depth + 1)),
        Value::Array(a) => a.iter().find_map(|x| find_job_posting(x, depth + 1)),
        _ => None,
    }
}

/// A string field, or the `name` (or `value`) of an object, or the first of an array.
fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Object(m)) => text_of(m.get("name").or_else(|| m.get("value"))),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| text_of(Some(x)))
            .find(|s| !s.is_empty())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn place_of(loc: &Value) -> String {
    let addr = loc.get("address").unwrap_or(loc);
    if let Value::String(s) = addr {
        return s.trim().to_string();
    }
    let parts: Vec<String> = ["addressLocality", "addressRegion", "addressCountry"]
        .iter()
        .map(|k| text_of(addr.get(*k)))
        .filter(|s| !s.is_empty())
        .collect();
    let mut out: Vec<String> = Vec::new();
    for p in parts {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    }
    out.join(", ")
}

/// HTML to plain text: block ends become line breaks, list items get a dash, tags are dropped,
/// the common entities decoded, blank runs collapsed. Not a parser: enough for a description.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len().min(MAX_DESCRIPTION));
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for t in chars.by_ref() {
                if t == '>' {
                    break;
                }
                if tag.len() < 32 {
                    tag.push(t.to_ascii_lowercase());
                }
            }
            let name: String = tag
                .trim_start_matches('/')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            match name.as_str() {
                "br" | "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol"
                | "tr" | "section" => out.push('\n'),
                "li" if !tag.starts_with('/') => out.push_str("\n- "),
                _ => {}
            }
        } else {
            out.push(c);
        }
        if out.len() > MAX_DESCRIPTION {
            break;
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&rsquo;", "'")
        .replace("&lsquo;", "'")
        .replace("&ndash;", "-")
        .replace("&mdash;", "-");
    let mut lines: Vec<String> = Vec::new();
    for l in decoded.lines() {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() || l == "-" {
            if lines.last().is_some_and(|x| !x.is_empty()) {
                lines.push(String::new());
            }
            continue;
        }
        lines.push(l);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n")
}

/// A posting from a page's schema.org `JobPosting` JSON-LD (`json` is the script's text), for
/// postings on gated portals read in the browser. Tolerant of arrays, `@graph` and missing
/// fields; the title is required. `url` is the page it came from (kept as `Posting.url`) and
/// must give a posting key; any URL inside the JSON is ignored (never used to navigate). `None`
/// when the JSON is not a usable `JobPosting`.
pub fn posting_from_jsonld(json: &str, url: &str, now: Timestamp) -> Option<Posting> {
    if json.len() > MAX_JSONLD {
        return None;
    }
    let v: Value = serde_json::from_str(json.trim()).ok()?;
    let jp = find_job_posting(&v, 0)?;
    let role = html_to_text(&text_of(jp.get("title")));
    if role.is_empty() {
        return None;
    }
    let key = posting_key(url)?;
    let company = text_of(jp.get("hiringOrganization"));
    let mut offices: Vec<String> = match jp.get("jobLocation") {
        Some(Value::Array(a)) => a.iter().map(place_of).collect(),
        Some(l @ Value::Object(_)) => vec![place_of(l)],
        Some(Value::String(s)) => vec![s.trim().to_string()],
        _ => Vec::new(),
    };
    offices.retain(|o| !o.is_empty());
    offices.dedup();
    let remote = text_of(jp.get("jobLocationType")).eq_ignore_ascii_case("TELECOMMUTE");
    let location = offices.first().cloned().unwrap_or_else(|| {
        if remote {
            "Remote".into()
        } else {
            String::new()
        }
    });
    let employment_raw = match jp.get("employmentType") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        other => text_of(other),
    };
    let date = |k: &str| Timestamp::parse(&text_of(jp.get(k))).ok();
    let country_raw = jp
        .get("jobLocation")
        .map(|l| match l {
            Value::Array(a) => a.first().cloned().unwrap_or(Value::Null),
            other => other.clone(),
        })
        .map(|l| text_of(l.get("address").and_then(|a| a.get("addressCountry"))))
        .unwrap_or_default();
    let mut description = html_to_text(&text_of(jp.get("description")));
    if description.len() > MAX_DESCRIPTION {
        let mut cut = MAX_DESCRIPTION;
        while !description.is_char_boundary(cut) {
            cut -= 1;
        }
        description.truncate(cut);
    }
    Some(Posting {
        key,
        company,
        role,
        location,
        work_mode: remote.then_some(WorkMode::Remote),
        posted: date("datePosted"),
        comp: None,
        url: url.trim().to_string(),
        apply_url: String::new(),
        description,
        questions: Vec::new(),
        questions_known: false,
        fetched_at: now,
        updated: date("dateModified"),
        department: text_of(jp.get("occupationalCategory")),
        team: String::new(),
        employment_raw,
        country_raw,
        // A `PropertyValue` identifier names the issuer in `name` and the id in `value`.
        requisition_id: match jp.get("identifier") {
            Some(Value::Object(m)) => text_of(m.get("value").or_else(|| m.get("name"))),
            other => text_of(other),
        },
        language: text_of(jp.get("inLanguage")),
        offices,
        comp_tiers: Vec::new(),
    })
}

// ---------------------------------------------------------------------------------------------
// The application's sites (the tab's pin)
// ---------------------------------------------------------------------------------------------

/// The registrable part of a host, approximately: an IP address as is, otherwise the last two
/// labels (three for `co.uk`-style suffixes). Good enough to tell a page's own API host from a
/// third party; it is not the public suffix list. (The submit gate's `site_of`.)
pub fn site_of(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return host;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() <= 2 {
        return host;
    }
    let n = labels.len();
    let second = labels[n - 2];
    let take = if labels[n - 1].len() == 2
        && matches!(
            second,
            "co" | "com" | "org" | "net" | "ac" | "gov" | "edu" | "ne" | "or"
        ) {
        3
    } else {
        2
    };
    labels[n - take..].join(".")
}

/// `127.0.0.1`, `localhost` and `[::1]` (as a URL's host string gives them).
pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    is_loopback(&h) || h == "[::1]"
}

/// Hosting platforms whose sub-domains belong to different employers: an apply link on one of
/// them pins its exact host, never the whole platform (`acme.wd5.myworkdayjobs.com`, not every
/// Workday tenant).
const PLATFORM_DOMAINS: &[&str] = &[
    "greenhouse.io",
    "lever.co",
    "ashbyhq.com",
    "workable.com",
    "myworkdayjobs.com",
    "myworkdaysite.com",
    "myworkday.com",
    "icims.com",
    "oraclecloud.com",
    "smartrecruiters.com",
    "phenompeople.com",
    "avature.net",
];

/// The fixed hosts a portal family's own forms post to and show, on top of the apply link's:
/// Greenhouse's and Lever's board and API hosts (an employer page embedding the board posts
/// there), Ashby's, SmartRecruiters' and Workable's apply hosts. The tenant families (Workday,
/// iCIMS, Oracle, the vendor careers sites) live on the apply link's own host.
pub fn portal_hosts(portal: Portal) -> &'static [&'static str] {
    match portal {
        Portal::Greenhouse => &[
            "boards.greenhouse.io",
            "job-boards.greenhouse.io",
            "boards.eu.greenhouse.io",
            "job-boards.eu.greenhouse.io",
            "boards-api.greenhouse.io",
            "boards-api.eu.greenhouse.io",
        ],
        Portal::Lever => &[
            "jobs.lever.co",
            "jobs.eu.lever.co",
            "api.lever.co",
            "api.eu.lever.co",
        ],
        Portal::Ashby => &["jobs.ashbyhq.com", "api.ashbyhq.com"],
        Portal::SmartRecruiters => &["jobs.smartrecruiters.com"],
        Portal::Workable => &["apply.workable.com"],
        Portal::Workday
        | Portal::Icims
        | Portal::Oracle
        | Portal::Avature
        | Portal::Phenom
        | Portal::Other => &[],
    }
}

/// The sites an application's tab may show while Nostavio reads or fills it (round 8, the
/// site pin): recorded when the tab is opened, from the apply link and the portal family.
///
/// - The apply link's host: on a hosting platform ([`PLATFORM_DOMAINS`]) that exact host; on
///   an employer's own domain its whole registrable site ([`site_of`]: `careers.acme.example`
///   pins `acme.example`, so `apply.acme.example` is the same site).
/// - The portal family's own fixed hosts ([`portal_hosts`]), exact.
///
/// [`SitePin::allows`] also requires `https`, or `http` on a loopback host (the replicas): a
/// plain `http` page elsewhere is never form work. An identity provider's sign-in page is off
/// the pin by design: the user signs in there, in the takeover view; Nostavio does nothing on it.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SitePin {
    /// Registrable sites: any host whose [`site_of`] is one of these.
    pub sites: Vec<String>,
    /// Exact hosts.
    pub hosts: Vec<String>,
}

impl SitePin {
    /// The pin for an application whose tab opens `apply_url`, on `portal`. Empty when the link
    /// has no host (nothing is then allowed).
    pub fn for_apply(apply_url: &str, portal: Portal) -> SitePin {
        let mut pin = SitePin::default();
        if let Some(host) = Url::parse(apply_url.trim()).ok().and_then(|u| host_of(&u)) {
            if PLATFORM_DOMAINS.iter().any(|d| host_is(&host, d)) {
                pin.hosts.push(host);
            } else {
                pin.sites.push(site_of(&host));
            }
        }
        for h in portal_hosts(portal) {
            if !pin.hosts.iter().any(|x| x == h) {
                pin.hosts.push((*h).to_string());
            }
        }
        pin
    }

    pub fn is_empty(&self) -> bool {
        self.sites.is_empty() && self.hosts.is_empty()
    }

    /// `host` (any case, a trailing dot ignored) is one of the pinned hosts or on a pinned site.
    pub fn allows_host(&self, host: &str) -> bool {
        let h = host.trim_end_matches('.').to_ascii_lowercase();
        if h.is_empty() {
            return false;
        }
        self.hosts.contains(&h) || self.sites.contains(&site_of(&h))
    }

    /// `url` is form work's ground: `https` on a pinned host or site, or `http` on a pinned
    /// loopback host. Anything else (another site, plain `http` elsewhere, `about:`, `data:`, a
    /// browser error page) is not.
    pub fn allows(&self, url: &str) -> bool {
        let Ok(u) = Url::parse(url) else {
            return false;
        };
        let Some(host) = host_of(&u) else {
            return false;
        };
        let scheme_ok = match u.scheme() {
            "https" => true,
            "http" => is_loopback_host(&host),
            _ => false,
        };
        scheme_ok && self.allows_host(&host)
    }
}

/// How a URL off the pin is named to the user: its host, else its scheme (`about:blank` reads
/// `about`). Never a path or a query.
pub fn shown_host(url: &str) -> String {
    match Url::parse(url) {
        Ok(u) => host_of(&u).unwrap_or_else(|| u.scheme().to_string()),
        Err(_) => "another page".to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Per-family knowledge
// ---------------------------------------------------------------------------------------------

/// Static knowledge about one portal family (`profile`). Every lexicon is matched against
/// normalized text (`text::norm`, punctuation trimmed). Generic only: no employer names, no
/// person-specific values.
///
/// What is known from real use versus expected shape: the Workday and vendor careers-site
/// lexicons come from the user's own working notes on those families; the iCIMS, Oracle,
/// SmartRecruiters and Workable ones are expected shape, untested. Every gate pattern and
/// confirmation URL is a loopback replica shape (`fixtures/forms/README.md`), because the real
/// endpoints are unknown; [`PortalProfile::applications_url`] is set only where the real list's
/// address is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortalProfile {
    pub portal: Portal,
    /// Control labels that move to the next step (`save and continue`, `next`), matched as the
    /// whole label.
    pub advance: &'static [&'static str],
    pub back: &'static [&'static str],
    /// Words that submit (`submit`, `send`), on top of the words every family shares
    /// ([`wizard::SUBMIT_WORDS`](crate::wizard::SUBMIT_WORDS)). A label with one of these words
    /// is never `Advance`.
    pub submit: &'static [&'static str],
    /// Step headings and the step kind each names (`my experience` -> `Experience`), on top of
    /// the headings every family shares.
    pub step_headings: &'static [(&'static str, StepKind)],
    /// Page signals of the account gate (`sign in`, `create account`).
    pub sign_in: &'static [&'static str],
    /// Page signals of a session the site no longer accepts.
    pub stale: &'static [&'static str],
    /// The applications list, as a template over the posting URL's parts: `{origin}`,
    /// `{tenant}`, `{site}` (Workday's site path), `{lang}`. `None`: unknown or the family has
    /// none. Resolve it with [`applications_url`], which also knows the loopback replicas.
    pub applications_url: Option<&'static str>,
    /// Words that mark a row of the applications list (`submitted`, `in review`).
    pub applied_row_hints: &'static [&'static str],
    /// Confirmation page phrases.
    pub confirmation: &'static [&'static str],
    /// Confirmation URL shapes (glob, `*` any run).
    pub confirmation_urls: &'static [&'static str],
    /// Pressing Enter in a field may submit: never send Enter.
    pub no_enter_key: bool,
    /// Gate patterns (`nv_browser::GatePolicy::from_profile`): the final submit's endpoints...
    pub gate_submit: &'static [&'static str],
    /// ...the step-save endpoints that always pass...
    pub gate_step_pass: &'static [&'static str],
    /// ...and body markers that make any request a submit.
    pub gate_submit_body: &'static [&'static str],
}

impl PortalProfile {
    /// Round 8: the host may arm a step allowance for its own press (an `Advance` control, an
    /// upload) only where the final submit has a URL pattern of its own (`gate_submit`).
    /// Elsewhere a step allowance armed for a `Next` press could let the final submit through as
    /// a "step save", since nothing tells the two apart: on such a portal the host never
    /// continues a step by itself, whatever the company site's trust, and every step's button is
    /// the user's to press, as in a supervised run (the user's own presses in the takeover view
    /// keep their short allowance).
    pub fn host_steps_allowed(&self) -> bool {
        !self.gate_submit.is_empty()
    }

    /// A profile with every lexicon empty.
    pub const fn empty(portal: Portal) -> PortalProfile {
        PortalProfile {
            portal,
            advance: &[],
            back: &[],
            submit: &[],
            step_headings: &[],
            sign_in: &[],
            stale: &[],
            applications_url: None,
            applied_row_hints: &[],
            confirmation: &[],
            confirmation_urls: &[],
            no_enter_key: false,
            gate_submit: &[],
            gate_step_pass: &[],
            gate_submit_body: &[],
        }
    }
}

use StepKind as K;

const BACK: &[&str] = &["back", "previous", "go back", "previous step", "prev"];
const STALE: &[&str] = &[
    "session expired",
    "session has expired",
    "your session has expired",
    "session timed out",
    "your session has timed out",
    "please sign in again",
    "please log in again",
    "you have been signed out",
    "you have been logged out",
];
const SIGN_IN: &[&str] = &[
    "sign in",
    "log in",
    "login",
    "create account",
    "create an account",
    "register",
    "already registered",
    "forgot your password",
    "forgot password",
];
const APPLIED_HINTS: &[&str] = &[
    "submitted",
    "application received",
    "received",
    "in review",
    "under review",
    "under consideration",
    "in progress",
    "reviewing",
    "assessment",
    "interview",
    "offer",
    "not selected",
    "no longer under consideration",
    "withdrawn",
    "closed",
    "applied",
];
const CONFIRMATION: &[&str] = &[
    "thank you for applying",
    "thanks for applying",
    "application submitted",
    "your application has been submitted",
    "application received",
    "your application has been received",
    "we have received your application",
    "we've received your application",
    "thank you for your application",
];

static GREENHOUSE: PortalProfile = PortalProfile {
    back: BACK,
    stale: STALE,
    confirmation: CONFIRMATION,
    no_enter_key: true,
    ..PortalProfile::empty(Portal::Greenhouse)
};
static LEVER: PortalProfile = PortalProfile {
    back: BACK,
    stale: STALE,
    confirmation: CONFIRMATION,
    no_enter_key: true,
    ..PortalProfile::empty(Portal::Lever)
};
static ASHBY: PortalProfile = PortalProfile {
    back: BACK,
    stale: STALE,
    confirmation: CONFIRMATION,
    no_enter_key: true,
    ..PortalProfile::empty(Portal::Ashby)
};

/// Workday (from the user's working notes on the family; tenants differ, so headings are
/// matched as the family names them and anything else is read per page).
static WORKDAY: PortalProfile = PortalProfile {
    portal: Portal::Workday,
    advance: &["save and continue", "next", "continue"],
    back: BACK,
    submit: &["submit"],
    step_headings: &[
        ("my information", K::Personal),
        ("my experience", K::Experience),
        ("application questions", K::Questions),
        ("additional questions", K::Questions),
        ("voluntary disclosures", K::Disclosures),
        ("self identify", K::SelfIdentify),
        ("self-identify", K::SelfIdentify),
        ("autofill with resume", K::ResumeUpload),
        ("review", K::Review),
        ("start your application", K::Entry),
    ],
    sign_in: &[
        "sign in",
        "create account",
        "create an account",
        "already have an account",
        "forgot your password",
        "verify your email",
    ],
    stale: STALE,
    applications_url: Some("{origin}/{site}/userHome"),
    applied_row_hints: APPLIED_HINTS,
    confirmation: &[
        "application submitted",
        "thank you for applying",
        "your application has been submitted",
        "thanks for applying",
    ],
    confirmation_urls: &["*/wd/*/apply/*/confirmation*"],
    no_enter_key: true,
    gate_submit: &["*/wd/*/apply/*/submit*"],
    gate_step_pass: &[
        "http://127.0.0.1:*/wd/*/apply/*/step/*",
        "http://localhost:*/wd/*/apply/*/step/*",
    ],
    gate_submit_body: &["\"action\":\"submit\""],
};

/// The vendor careers-site family (working name `Avature`, inferred from URL shape and
/// unconfirmed), from the user's working notes on two such sites.
static AVATURE: PortalProfile = PortalProfile {
    portal: Portal::Avature,
    advance: &["continue", "next", "save and continue"],
    back: BACK,
    submit: &["submit", "submit application"],
    step_headings: &[
        ("select your resume", K::ResumeUpload),
        ("choose an option to apply", K::ResumeUpload),
        ("personal information", K::Personal),
        ("personal info", K::Personal),
        ("experience and education", K::Experience),
        ("work experience", K::Experience),
        ("education history", K::Education),
        ("languages", K::Questions),
        ("resume and cover letter", K::Documents),
        ("questionnaire", K::Disclosures),
        ("job specific questions", K::Questions),
        ("questions", K::Questions),
        ("review and submit", K::Review),
        ("review", K::Review),
        ("summary", K::Review),
        ("join our talent network", K::TalentNetwork),
        ("talent network", K::TalentNetwork),
        ("how would you like to apply", K::Entry),
    ],
    sign_in: &[
        "sign in",
        "login",
        "log in",
        "already registered",
        "register",
        "create account",
        "forgot your password",
    ],
    stale: STALE,
    applications_url: Some("{origin}/{lang}/careers/YourApplications"),
    applied_row_hints: APPLIED_HINTS,
    confirmation: &[
        "thank you for applying",
        "thanks for applying",
        "application submitted",
        "your application has been received",
    ],
    confirmation_urls: &["*/careers/Confirmation*", "*/careers/confirmation*"],
    no_enter_key: true,
    gate_submit: &["*/careers/ApplicationForm/submit*"],
    gate_step_pass: &[],
    gate_submit_body: &["action=submit"],
};

/// iCIMS: expected shape, untested on a real site.
static ICIMS: PortalProfile = PortalProfile {
    portal: Portal::Icims,
    advance: &["next", "continue", "save and continue", "next step"],
    back: BACK,
    submit: &["submit", "submit application"],
    step_headings: &[
        ("contact information", K::Personal),
        ("candidate profile", K::Personal),
        ("profile", K::Personal),
        ("résumé", K::ResumeUpload),
        ("resume", K::ResumeUpload),
        ("screening questions", K::Questions),
        ("eeo", K::Disclosures),
        ("review", K::Review),
    ],
    sign_in: &[
        "enter your email",
        "email address",
        "log in",
        "login",
        "sign in",
        "create a profile",
        "forgot password",
    ],
    stale: STALE,
    applications_url: None,
    applied_row_hints: APPLIED_HINTS,
    confirmation: &[
        "thank you for your interest",
        "thank you for applying",
        "application submitted",
    ],
    confirmation_urls: &["*/candidate/confirmation*"],
    no_enter_key: true,
    gate_submit: &["*/candidate/submit*"],
    gate_step_pass: &[],
    gate_submit_body: &["submit_application=1"],
};

/// Oracle Recruiting: expected shape, untested. No submit pattern: the host never continues a
/// step by itself here ([`PortalProfile::host_steps_allowed`]); the user presses each one.
static ORACLE: PortalProfile = PortalProfile {
    portal: Portal::Oracle,
    advance: &["next", "continue"],
    back: BACK,
    submit: &["submit"],
    step_headings: &[
        ("contact information", K::Personal),
        ("experience", K::Experience),
        ("education", K::Education),
        ("supporting documents", K::Documents),
        ("application questions", K::Questions),
        ("questions", K::Questions),
        ("disability", K::SelfIdentify),
        ("diversity", K::Disclosures),
        ("review", K::Review),
    ],
    sign_in: &[
        "enter your email",
        "verification code",
        "verify your identity",
        "sign in",
    ],
    stale: STALE,
    applications_url: None,
    applied_row_hints: APPLIED_HINTS,
    confirmation: CONFIRMATION,
    confirmation_urls: &[],
    no_enter_key: true,
    gate_submit: &[],
    gate_step_pass: &[],
    gate_submit_body: &[],
};

/// SmartRecruiters: expected shape (usually one page), untested. No submit pattern: the host
/// never continues a step by itself here ([`PortalProfile::host_steps_allowed`]).
static SMARTRECRUITERS: PortalProfile = PortalProfile {
    portal: Portal::SmartRecruiters,
    advance: &["next", "continue"],
    back: BACK,
    submit: &["submit", "submit application"],
    step_headings: &[
        ("personal information", K::Personal),
        ("experience", K::Experience),
        ("education", K::Education),
        ("questions", K::Questions),
        ("review", K::Review),
    ],
    sign_in: SIGN_IN,
    stale: STALE,
    applications_url: None,
    applied_row_hints: APPLIED_HINTS,
    confirmation: CONFIRMATION,
    confirmation_urls: &[],
    no_enter_key: true,
    gate_submit: &[],
    gate_step_pass: &[],
    gate_submit_body: &[],
};

/// Workable: expected shape (one page or a short wizard), untested. No submit pattern: the host
/// never continues a step by itself here ([`PortalProfile::host_steps_allowed`]).
static WORKABLE: PortalProfile = PortalProfile {
    portal: Portal::Workable,
    advance: &["next", "continue"],
    back: BACK,
    submit: &["submit", "submit application"],
    step_headings: &[
        ("personal information", K::Personal),
        ("profile", K::Personal),
        ("details", K::Personal),
        ("questions", K::Questions),
        ("review", K::Review),
    ],
    sign_in: SIGN_IN,
    stale: STALE,
    applications_url: None,
    applied_row_hints: APPLIED_HINTS,
    confirmation: CONFIRMATION,
    confirmation_urls: &[],
    no_enter_key: true,
    gate_submit: &[],
    gate_step_pass: &[],
    gate_submit_body: &[],
};

static PHENOM: PortalProfile = PortalProfile {
    back: BACK,
    stale: STALE,
    sign_in: SIGN_IN,
    applied_row_hints: APPLIED_HINTS,
    confirmation: CONFIRMATION,
    no_enter_key: true,
    ..PortalProfile::empty(Portal::Phenom)
};

/// An unknown site, and the adversarial loopback replica (`/shared/`). The gate patterns stay
/// empty: nothing about an unknown site's endpoints is known, so the host never continues a step
/// by itself here ([`PortalProfile::host_steps_allowed`]); the user presses each one.
static OTHER: PortalProfile = PortalProfile {
    portal: Portal::Other,
    advance: &["continue", "next", "save and continue", "next step"],
    back: BACK,
    submit: &["submit"],
    step_headings: &[],
    sign_in: SIGN_IN,
    stale: STALE,
    applications_url: None,
    applied_row_hints: APPLIED_HINTS,
    confirmation: CONFIRMATION,
    confirmation_urls: &["*/shared/*/apply/*/done*"],
    no_enter_key: true,
    gate_submit: &[],
    gate_step_pass: &[],
    gate_submit_body: &[],
};

/// The static profile of a portal family. Never panics.
pub fn profile(portal: Portal) -> &'static PortalProfile {
    match portal {
        Portal::Greenhouse => &GREENHOUSE,
        Portal::Lever => &LEVER,
        Portal::Ashby => &ASHBY,
        Portal::Workable => &WORKABLE,
        Portal::Workday => &WORKDAY,
        Portal::Phenom => &PHENOM,
        Portal::Icims => &ICIMS,
        Portal::Avature => &AVATURE,
        Portal::Oracle => &ORACLE,
        Portal::SmartRecruiters => &SMARTRECRUITERS,
        Portal::Other => &OTHER,
    }
}

/// `*` matches any run of characters (case-insensitive), the shape of
/// [`PortalProfile::confirmation_urls`].
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] != '*' && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// The URL is one of the family's confirmation shapes.
pub fn is_confirmation_url(p: &PortalProfile, url: &str) -> bool {
    !url.is_empty() && p.confirmation_urls.iter().any(|g| glob_match(g, url))
}

/// The applications list for a posting or step URL: the family's template filled from the URL
/// (`{origin}`, `{tenant}`, `{site}`, `{lang}`), or the replica's list on a loopback host. `None`
/// when the family's list is unknown or a part is missing. Never fetched by nv-core.
pub fn applications_url(url: &str) -> Option<String> {
    let u = parse_link(url)?;
    let origin = u.origin().ascii_serialization();
    if let Some((family, t, rest)) = replica(&u) {
        return match family {
            "wd" => {
                let site = rest.first().and_then(|s| clean_board(s))?;
                Some(format!(
                    "{origin}/wd/{t}/{site}/userHome/applications?offset=0&limit=20"
                ))
            }
            "av" => Some(format!(
                "{origin}/av/{t}/careers/MyApplications?offset=0&size=10"
            )),
            "ic" => Some(format!("{origin}/ic/{t}/candidate/applications")),
            _ => Some(format!("{origin}/shared/{t}/applications")),
        };
    }
    let portal = detect_portal(url);
    let template = profile(portal).applications_url?;
    let segs = segments(&u);
    let lang = segs.first().filter(|s| is_locale(s)).cloned();
    let site = match portal {
        Portal::Workday => {
            let start = usize::from(lang.is_some());
            segs.get(start).and_then(|s| clean_board(s))
        }
        _ => None,
    };
    if template.contains("{lang}") && lang.is_none() {
        return None;
    }
    if template.contains("{site}") && site.is_none() {
        return None;
    }
    let tenant = tenant_of(url).unwrap_or_default();
    Some(
        template
            .replace("{origin}", &origin)
            .replace("{tenant}", &tenant)
            .replace("{site}", site.as_deref().unwrap_or_default())
            .replace("{lang}", lang.as_deref().unwrap_or_default()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_portal_has_a_profile() {
        for p in Portal::ALL {
            assert_eq!(profile(p).portal, p);
        }
    }

    #[test]
    fn moved_key_functions_behave_as_before() {
        let k = posting_key("https://boards.greenhouse.io/fernway/jobs/4012345").unwrap();
        assert_eq!(k.to_string(), "greenhouse:fernway:4012345");
        assert_eq!(
            crate::jd::posting_key("https://jobs.lever.co/halden/8c1f2a90-halden-be"),
            posting_key("https://jobs.lever.co/halden/8c1f2a90-halden-be")
        );
        assert_eq!(
            detect_portal("https://acme.wd5.myworkdayjobs.com/en-US/careers/job/x_R1"),
            Portal::Workday
        );
    }

    #[test]
    fn globs() {
        assert!(glob_match(
            "*/wd/*/confirmation*",
            "http://127.0.0.1:9/wd/t/s/apply/R1/confirmation"
        ));
        assert!(!glob_match(
            "*/wd/*/confirmation*",
            "http://127.0.0.1:9/wd/t/s/apply/R1/step/2"
        ));
        assert!(glob_match("a*", "A"));
        assert!(glob_match("*", ""));
    }

    /// Round 8 (B3): what each apply link pins.
    #[test]
    fn the_site_pin() {
        let own = SitePin::for_apply("https://careers.fernway.example/jobs/12", Portal::Other);
        assert_eq!(own.sites, vec!["fernway.example"]);
        assert!(own.allows("https://apply.fernway.example/x"));
        assert!(own.allows("https://CAREERS.fernway.example./x"));
        assert!(!own.allows("https://fernway.example.evil.example/x"));
        assert!(
            !own.allows("http://careers.fernway.example/jobs/12"),
            "http"
        );
        assert!(!own.allows("about:blank"));
        assert!(!own.allows("chrome-error://chromewebdata/"));
        // A tenant on a hosting platform pins its own host, never the whole platform.
        let wd = SitePin::for_apply(
            "https://acme.wd5.myworkdayjobs.com/en-US/careers/job/x_R1/apply",
            Portal::Workday,
        );
        assert_eq!(wd.hosts, vec!["acme.wd5.myworkdayjobs.com"]);
        assert!(wd.sites.is_empty());
        assert!(!wd.allows("https://birch.wd5.myworkdayjobs.com/x"));
        // A Greenhouse board pins its own host and Greenhouse's board and API hosts.
        let gh = SitePin::for_apply(
            "https://boards.greenhouse.io/fernway/jobs/1",
            Portal::Greenhouse,
        );
        assert!(gh.allows("https://boards-api.greenhouse.io/v1/boards/fernway/jobs/1"));
        assert!(!gh.allows("https://jobs.lever.co/halden/1"));
        // The loopback replicas: http on this PC, any port, never `localhost` for `127.0.0.1`.
        let replica = SitePin::for_apply("http://127.0.0.1:5000/wd/acme/apply", Portal::Workday);
        assert!(replica.allows("http://127.0.0.1:61000/wd/acme/apply/step/2"));
        assert!(!replica.allows("http://localhost:5000/wd/acme/apply"));
        assert!(
            SitePin::for_apply("not a link", Portal::Other)
                .sites
                .is_empty()
        );
        assert!(!SitePin::default().allows("https://a.example/"));
        assert_eq!(
            shown_host("https://login.idp.example/a?b=c"),
            "login.idp.example"
        );
        assert_eq!(shown_host("about:blank"), "about");
    }

    /// Round 8 (B4a): the host continues a step by itself only where the final submit has a
    /// pattern of its own.
    #[test]
    fn host_steps_only_where_the_submit_has_a_pattern() {
        for p in [Portal::Workday, Portal::Avature, Portal::Icims] {
            assert!(profile(p).host_steps_allowed(), "{p:?}");
        }
        for p in [
            Portal::Oracle,
            Portal::SmartRecruiters,
            Portal::Workable,
            Portal::Phenom,
            Portal::Other,
            Portal::Greenhouse,
            Portal::Lever,
            Portal::Ashby,
        ] {
            assert!(!profile(p).host_steps_allowed(), "{p:?}");
        }
    }

    #[test]
    fn percent_decoding_is_safe() {
        assert_eq!(percent_decode("a%20b").as_deref(), Some("a b"));
        assert_eq!(percent_decode("a%2"), None);
        assert_eq!(percent_decode("plain").as_deref(), Some("plain"));
    }
}
