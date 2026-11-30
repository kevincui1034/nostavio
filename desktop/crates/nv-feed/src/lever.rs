//! Lever postings API (`api.lever.co/v0/postings/{site}`). No questions in the public API.
//!
//! What the API really sends (checked live 2026-11-20, beyond the docs):
//! - `workplaceType` is `onsite`, `remote`, `hybrid` or `unspecified` (the docs say `on-site`).
//! - `createdAt` (milliseconds) is present though undocumented.
//! - `descriptionPlain` can be empty while `description` holds the text, so the HTML is used.
//! - `salaryRange.interval` includes `per-year-salary`, `per-hour-wage`, `bi-week-salary`.
//! - `lists[].content` is `<li>` items without a `<ul>`.
//! - An unknown site answers 404 `{"ok":false,"error":"Document not found"}`; a site with no
//!   openings answers `[]`.

use nv_core::{BoardRef, Portal, Posting, PostingKey, Timestamp};
use serde_json::Value;

use crate::common::{
    BoardListing, arr_at, code_at, collect, company_of, http_url, id_at, items, key_board, num_at,
    push_unique, str_at, text_at, time_at,
};
use crate::text::{
    PayInterval, clean_line, comp_from_range, comp_from_text, html_to_text, work_mode_of,
};
use crate::{FeedError, Result};

/// The hosted posting page for a site and id.
pub fn lever_url(site: &str, id: &str) -> String {
    format!("https://jobs.lever.co/{site}/{id}")
}

/// `GET /v0/postings/{site}?mode=json` body -> postings plus the skipped count.
pub fn lever_listing(json: &str, board: &BoardRef, now: Timestamp) -> Result<BoardListing> {
    let all = items(json, None)?;
    Ok(collect(&all, &board.board, |v| posting(v, board, now)))
}

/// `GET /v0/postings/{site}?mode=json` body -> postings.
pub fn parse_lever_postings(json: &str, board: &BoardRef, now: Timestamp) -> Result<Vec<Posting>> {
    Ok(lever_listing(json, board, now)?.postings)
}

/// `GET /v0/postings/{site}/{id}?mode=json` body (one object) -> one posting.
pub fn parse_lever_posting(json: &str, board: &BoardRef, now: Timestamp) -> Result<Posting> {
    let v: Value = serde_json::from_str(json).map_err(|e| FeedError::Parse(e.to_string()))?;
    posting(&v, board, now)
        .ok_or_else(|| FeedError::Parse("the Lever posting has no id or title".into()))
}

fn posting(v: &Value, board: &BoardRef, now: Timestamp) -> Option<Posting> {
    if !v.is_object() {
        return None;
    }
    let id = id_at(v, "id")?;
    let role = clean_line(&text_at(v, "text"));
    if role.is_empty() {
        return None;
    }
    let site = key_board(board);
    let empty = Value::Null;
    let cats = v
        .get("categories")
        .filter(|c| c.is_object())
        .unwrap_or(&empty);
    let mut places: Vec<String> = Vec::new();
    let primary = clean_line(&text_at(cats, "location"));
    if !primary.is_empty() {
        places.push(primary);
    }
    for p in arr_at(cats, "allLocations")
        .iter()
        .filter_map(Value::as_str)
    {
        let p = clean_line(p);
        if !p.is_empty() && !places.contains(&p) {
            places.push(p);
        }
    }
    let location = places.join("; ");

    let mut parts: Vec<String> = Vec::new();
    let body = html_or_plain(v, "description", "descriptionPlain");
    if !body.is_empty() {
        parts.push(body);
    }
    for list in arr_at(v, "lists") {
        let head = clean_line(&text_at(list, "text"));
        let items = str_at(list, "content")
            .map(html_to_text)
            .unwrap_or_default();
        let block = [head, items]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if !block.is_empty() {
            parts.push(block);
        }
    }
    let additional = html_or_plain(v, "additional", "additionalPlain");
    if !additional.is_empty() {
        parts.push(additional);
    }
    let description = parts.join("\n\n");

    let comp = v
        .get("salaryRange")
        .filter(|s| s.is_object())
        .and_then(|s| {
            let interval = PayInterval::from_lever(str_at(s, "interval").unwrap_or("per-year"))?;
            comp_from_range(
                num_at(s, "min").unwrap_or(0.0),
                num_at(s, "max").unwrap_or(0.0),
                &text_at(s, "currency"),
                interval,
            )
        })
        .or_else(|| comp_from_text(&text_at(v, "salaryDescriptionPlain")))
        .or_else(|| comp_from_text(&description));
    let posted = num_at(v, "createdAt").map(|ms| Timestamp::from_unix_millis(ms as i64));
    let url = http_url(str_at(v, "hostedUrl")).unwrap_or_else(|| lever_url(&site, &id));
    let apply_url = http_url(str_at(v, "applyUrl")).unwrap_or_else(|| format!("{url}/apply"));
    // Round 3: the board's own fields, as written (`categories` may be missing or a string).
    let mut offices: Vec<String> = Vec::new();
    for p in &places {
        push_unique(&mut offices, p);
    }
    Some(Posting {
        updated: time_at(v, "updatedAt"),
        department: clean_line(&text_at(cats, "department")),
        team: clean_line(&text_at(cats, "team")),
        employment_raw: clean_line(&text_at(cats, "commitment")),
        country_raw: text_at(v, "country"),
        requisition_id: code_at(v, "requisitionCode"),
        offices,
        key: PostingKey::new(Portal::Lever, site, id),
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

/// The HTML field as text, else the plain one.
fn html_or_plain(v: &Value, html: &str, plain: &str) -> String {
    let from_html = str_at(v, html).map(html_to_text).unwrap_or_default();
    if from_html.is_empty() {
        text_at(v, plain)
    } else {
        from_html
    }
}
