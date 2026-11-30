//! Ashby public job posting API (`api.ashbyhq.com/posting-api/job-board/{board}`).
//! No questions, and no single-posting endpoint: one posting is found in its board.
//!
//! What the API really sends (checked live 2026-11-20, beyond the docs):
//! - Each job has an `id` (undocumented) and its own `compensation` object (the docs' example
//!   shows `compensation` beside `jobs`).
//! - `workplaceType` and `isRemote` can both be `null`; `isRemote` is also `true` for Hybrid.
//! - `address` can be `null` or `{"postalAddress": {}}`.
//! - `jobUrl` keeps the board's own casing (`/PostHog/...`) while the API slug is lower case.
//! - Titles can have leading spaces; `summaryComponents[].currencyCode` can be missing.
//! - A board answers 15 MB with `includeCompensation=true` (the largest seen).

use nv_core::{BoardRef, Portal, Posting, PostingKey, Timestamp};
use serde_json::Value;

use crate::common::{
    BoardListing, arr_at, bool_at, code_at, collect, company_of, http_url, id_at, items, key_board,
    num_at, push_unique, str_at, text_at, time_at,
};

/// One field of `v.address.postalAddress`, cleaned; empty when any level is missing or null.
fn postal(v: &Value, field: &str) -> String {
    v.get("address")
        .and_then(|a| a.get("postalAddress"))
        .map(|p| clean_line(&text_at(p, field)))
        .unwrap_or_default()
}

/// An office as the board places it: its name, then the address's region and country when
/// the board gives them and the name does not already say them (`San Francisco, California,
/// United States`). A country field listing several (`US | EU`) is left out.
fn office(name: &str, v: &Value) -> String {
    if name.trim().is_empty() {
        return String::new();
    }
    let mut parts = vec![name.trim().to_string()];
    let low = name.to_lowercase();
    for field in ["addressRegion", "addressCountry"] {
        let p = postal(v, field);
        if !p.is_empty() && !p.contains(['|', '/', ';']) && !low.contains(&p.to_lowercase()) {
            parts.push(p);
        }
    }
    parts.join(", ")
}
use crate::text::{
    PayInterval, clean_line, comp_from_range, comp_from_text, html_to_text, work_mode_of,
};
use crate::{FeedError, Result};

/// The hosted posting page for a board and id.
pub fn ashby_url(board: &str, id: &str) -> String {
    format!("https://jobs.ashbyhq.com/{board}/{id}")
}

/// `GET /posting-api/job-board/{board}?includeCompensation=true` body -> listed postings plus
/// the skipped count. Unlisted jobs (`isListed: false`) are left out, not counted.
pub fn ashby_listing(json: &str, board: &BoardRef, now: Timestamp) -> Result<BoardListing> {
    let jobs = items(json, Some("jobs"))?;
    let listed: Vec<Value> = jobs
        .into_iter()
        .filter(|j| bool_at(j, "isListed") != Some(false))
        .collect();
    Ok(collect(&listed, &board.board, |v| posting(v, board, now)))
}

/// `GET /posting-api/job-board/{board}?includeCompensation=true` body -> postings.
pub fn parse_ashby_board(json: &str, board: &BoardRef, now: Timestamp) -> Result<Vec<Posting>> {
    Ok(ashby_listing(json, board, now)?.postings)
}

/// One posting from a board body by id, including an unlisted one (reachable by direct link).
pub fn parse_ashby_job(json: &str, board: &BoardRef, id: &str, now: Timestamp) -> Result<Posting> {
    let jobs = items(json, Some("jobs"))?;
    let job = jobs
        .iter()
        .find(|j| id_at(j, "id").is_some_and(|i| i.eq_ignore_ascii_case(id)))
        .ok_or_else(|| FeedError::NotFound(PostingKey::new(Portal::Ashby, key_board(board), id)))?;
    posting(job, board, now)
        .ok_or_else(|| FeedError::Parse("the Ashby job has no id or title".into()))
}

fn posting(v: &Value, board: &BoardRef, now: Timestamp) -> Option<Posting> {
    if !v.is_object() {
        return None;
    }
    let id = id_at(v, "id")?;
    let role = clean_line(&text_at(v, "title"));
    if role.is_empty() {
        return None;
    }
    let slug = key_board(board);
    let mut places: Vec<String> = Vec::new();
    let primary = clean_line(&text_at(v, "location"));
    if !primary.is_empty() {
        places.push(primary.clone());
    }
    for s in arr_at(v, "secondaryLocations") {
        let p = clean_line(&text_at(s, "location"));
        if !p.is_empty() && !places.contains(&p) {
            places.push(p);
        }
    }
    let location = places.join("; ");
    let html = str_at(v, "descriptionHtml")
        .map(html_to_text)
        .unwrap_or_default();
    let description = if html.is_empty() {
        text_at(v, "descriptionPlain")
    } else {
        html
    };
    let comp = v
        .get("compensation")
        .and_then(|c| {
            arr_at(c, "summaryComponents")
                .iter()
                .filter(|s| str_at(s, "compensationType") == Some("Salary"))
                .find_map(|s| {
                    comp_from_range(
                        num_at(s, "minValue").unwrap_or(0.0),
                        num_at(s, "maxValue").unwrap_or(0.0),
                        &text_at(s, "currencyCode"),
                        PayInterval::from_ashby(str_at(s, "interval").unwrap_or(""))?,
                    )
                })
                .or_else(|| comp_from_text(&text_at(c, "scrapeableCompensationSalarySummary")))
        })
        .or_else(|| comp_from_text(&description));
    let posted = str_at(v, "publishedAt").and_then(|s| Timestamp::parse(s).ok());
    let url = http_url(str_at(v, "jobUrl")).unwrap_or_else(|| ashby_url(&slug, &id));
    let apply_url = http_url(str_at(v, "applyUrl")).unwrap_or_else(|| format!("{url}/application"));
    // Round 3: the board's own fields, as written. `address` can be null or empty.
    let country_raw = postal(v, "addressCountry");
    let mut offices: Vec<String> = Vec::new();
    push_unique(&mut offices, &office(&primary, v));
    for s in arr_at(v, "secondaryLocations") {
        push_unique(
            &mut offices,
            &office(&clean_line(&text_at(s, "location")), s),
        );
    }
    let tiers: Vec<_> = v
        .get("compensation")
        .map(|c| arr_at(c, "compensationTiers"))
        .unwrap_or(&[])
        .iter()
        .filter_map(|t| {
            arr_at(t, "components")
                .iter()
                .filter(|s| str_at(s, "compensationType") == Some("Salary"))
                .find_map(|s| {
                    comp_from_range(
                        num_at(s, "minValue").unwrap_or(0.0),
                        num_at(s, "maxValue").unwrap_or(0.0),
                        &text_at(s, "currencyCode"),
                        PayInterval::from_ashby(str_at(s, "interval").unwrap_or(""))?,
                    )
                })
        })
        .collect();
    Some(Posting {
        updated: time_at(v, "updatedAt"),
        department: clean_line(&text_at(v, "department")),
        team: clean_line(&text_at(v, "team")),
        employment_raw: clean_line(&text_at(v, "employmentType")),
        country_raw,
        requisition_id: code_at(v, "requisitionId"),
        offices,
        comp_tiers: if tiers.len() > 1 { tiers } else { Vec::new() },
        key: PostingKey::new(Portal::Ashby, slug, id),
        company: company_of(board, None),
        work_mode: work_mode_of(
            str_at(v, "workplaceType").unwrap_or(""),
            &role,
            &location,
            &description,
        ),
        role,
        location,
        posted,
        comp,
        url,
        apply_url,
        description,
        questions: Vec::new(),
        questions_known: false,
        fetched_at: now,
        ..Posting::default()
    })
}
