//! Greenhouse job board API (`boards-api.greenhouse.io/v1/boards/{board}/...`).
//!
//! What the API really sends (checked live 2026-11-20, beyond the docs):
//! - `content` is HTML escaped once more (`&lt;p&gt;`, `&amp;nbsp;`): decode, then convert.
//! - List items carry `company_name` and `first_published` (undocumented).
//! - `absolute_url` is often the employer's own site (`https://<employer>/jobs?gh_jid=123`), which
//!   names no board, so `Posting::url` is the canonical hosted link and `apply_url` keeps
//!   `absolute_url`.
//! - `pay_transparency=true` adds `pay_input_ranges` to list items too, not only single jobs.
//! - `compliance` and `demographic_questions` are `null` when absent, not missing.
//! - A question has one or more `fields`; the first non-hidden one is the question (Resume/CV is
//!   `resume` (file) plus a `resume_text` alternative). Select `values[].value` is a number or a
//!   string depending on the section.

use nv_core::{BoardRef, FormQuestion, FormQuestionType, Portal, Posting, PostingKey, Timestamp};
use serde_json::Value;

use crate::common::{
    BoardListing, arr_at, bool_at, code_at, collect, company_of, http_url, id_at, items, key_board,
    num_at, push_unique, str_at, text_at, time_at,
};
use crate::text::{
    PayInterval, clean_line, comp_from_range, comp_from_text, greenhouse_html_to_text, work_mode_of,
};
use crate::{FeedError, Result};

/// The hosted posting page for a board and id. `nv_core::posting_key` reads this form back.
pub fn greenhouse_url(board: &str, id: &str) -> String {
    format!("https://job-boards.greenhouse.io/{board}/jobs/{id}")
}

/// `GET /v1/boards/{board}/jobs?content=true` body -> postings plus the skipped count.
pub fn greenhouse_listing(json: &str, board: &BoardRef, now: Timestamp) -> Result<BoardListing> {
    let jobs = items(json, Some("jobs"))?;
    Ok(collect(&jobs, &board.board, |v| posting(v, board, now)))
}

/// `GET /v1/boards/{board}/jobs?content=true` body -> postings (content is HTML-escaped HTML).
pub fn parse_greenhouse_jobs(json: &str, board: &BoardRef, now: Timestamp) -> Result<Vec<Posting>> {
    Ok(greenhouse_listing(json, board, now)?.postings)
}

/// `GET /v1/boards/{board}/jobs/{id}?questions=true` body -> one posting with `questions`.
pub fn parse_greenhouse_job(json: &str, board: &BoardRef, now: Timestamp) -> Result<Posting> {
    let v: Value = serde_json::from_str(json).map_err(|e| FeedError::Parse(e.to_string()))?;
    posting(&v, board, now)
        .ok_or_else(|| FeedError::Parse("the Greenhouse job has no id or title".into()))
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
    let location = match v.get("location") {
        Some(Value::Object(_)) => v.get("location").map(|l| text_at(l, "name")),
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    }
    .map(|s| clean_line(&s))
    .unwrap_or_default();
    let description = str_at(v, "content")
        .map(greenhouse_html_to_text)
        .unwrap_or_default();
    let posted = ["first_published", "updated_at"]
        .iter()
        .find_map(|k| str_at(v, k).and_then(|s| Timestamp::parse(s).ok()));
    let comp = arr_at(v, "pay_input_ranges")
        .iter()
        .find_map(|r| {
            let min = num_at(r, "min_cents").unwrap_or(0.0) / 100.0;
            let max = num_at(r, "max_cents").unwrap_or(0.0) / 100.0;
            comp_from_range(min, max, &text_at(r, "currency_type"), PayInterval::Year)
        })
        .or_else(|| comp_from_text(&description));
    let url = greenhouse_url(&slug, &id);
    let apply_url = http_url(str_at(v, "absolute_url")).unwrap_or_else(|| url.clone());
    let questions_known = v.get("questions").is_some_and(Value::is_array);
    let questions = if questions_known {
        questions_of(v)
    } else {
        Vec::new()
    };
    // Round 3: the board's own fields, as written. Every one may be missing or null.
    let mut departments: Vec<String> = Vec::new();
    for d in arr_at(v, "departments") {
        push_unique(&mut departments, &text_at(d, "name"));
    }
    let mut offices: Vec<String> = Vec::new();
    push_unique(&mut offices, &location);
    for o in arr_at(v, "offices") {
        push_unique(&mut offices, &text_at(o, "name"));
    }
    let tiers: Vec<_> = arr_at(v, "pay_input_ranges")
        .iter()
        .filter_map(|r| {
            let min = num_at(r, "min_cents").unwrap_or(0.0) / 100.0;
            let max = num_at(r, "max_cents").unwrap_or(0.0) / 100.0;
            comp_from_range(min, max, &text_at(r, "currency_type"), PayInterval::Year)
        })
        .collect();
    // Greenhouse has no employment field; boards often keep one in custom metadata.
    let employment_raw = arr_at(v, "metadata")
        .iter()
        .find(|m| {
            let name = text_at(m, "name").to_ascii_lowercase();
            name.contains("employment") || name.contains("time type") || name == "job type"
        })
        .and_then(|m| str_at(m, "value"))
        .map(clean_line)
        .unwrap_or_default();
    Some(Posting {
        updated: time_at(v, "updated_at"),
        department: departments.join(", "),
        employment_raw,
        requisition_id: code_at(v, "requisition_id"),
        language: text_at(v, "language"),
        offices,
        comp_tiers: if tiers.len() > 1 { tiers } else { Vec::new() },
        key: PostingKey::new(Portal::Greenhouse, slug, id),
        company: company_of(board, str_at(v, "company_name")),
        work_mode: work_mode_of("", &role, &location, &description),
        role,
        location,
        posted,
        comp,
        url,
        apply_url,
        description,
        questions,
        questions_known,
        fetched_at: now,
        ..Posting::default()
    })
}

/// Every form field the job exposes: `questions`, `location_questions`, each `compliance`
/// section's questions, and `demographic_questions.questions`. Ids are unique per posting.
fn questions_of(v: &Value) -> Vec<FormQuestion> {
    let mut out: Vec<FormQuestion> = Vec::new();
    let mut push = |q: FormQuestion| {
        if !out.iter().any(|o| o.id == q.id) {
            out.push(q);
        }
    };
    for q in arr_at(v, "questions") {
        if let Some(q) = question(q) {
            push(q);
        }
    }
    for q in arr_at(v, "location_questions") {
        if let Some(q) = question(q) {
            push(q);
        }
    }
    for section in arr_at(v, "compliance") {
        for q in arr_at(section, "questions") {
            if let Some(q) = question(q) {
                push(q);
            }
        }
    }
    if let Some(demo) = v.get("demographic_questions") {
        for q in arr_at(demo, "questions") {
            if let Some(q) = demographic(q) {
                push(q);
            }
        }
    }
    out
}

/// Greenhouse field `type` to the form type. `input_hidden` is filled by the page itself
/// (latitude, longitude) and is not a question.
fn kind_of(t: &str) -> Option<FormQuestionType> {
    Some(match t {
        "input_hidden" => return None,
        "input_file" => FormQuestionType::File,
        "textarea" => FormQuestionType::Longtext,
        "multi_value_single_select" => FormQuestionType::Select,
        "multi_value_multi_select" => FormQuestionType::Multiselect,
        "boolean" | "input_checkbox" => FormQuestionType::Boolean,
        _ => FormQuestionType::Text,
    })
}

fn labels(options: &[Value]) -> Vec<String> {
    options
        .iter()
        .filter_map(|o| str_at(o, "label"))
        .map(clean_line)
        .filter(|s| !s.is_empty())
        .collect()
}

fn question(q: &Value) -> Option<FormQuestion> {
    let (field, kind) = arr_at(q, "fields").iter().find_map(|f| {
        let name = text_at(f, "name");
        let kind = kind_of(str_at(f, "type").unwrap_or("input_text"))?;
        (!name.is_empty()).then_some((f, kind))
    })?;
    let id = text_at(field, "name");
    let label = clean_line(&text_at(q, "label"));
    Some(FormQuestion {
        label: if label.is_empty() { id.clone() } else { label },
        id,
        required: bool_at(q, "required").unwrap_or(false),
        kind,
        options: labels(arr_at(field, "values")),
    })
}

/// Demographic questions have a numeric `id` and `answer_options`, no field `name`; the id is
/// `demographic_question_{id}`.
fn demographic(q: &Value) -> Option<FormQuestion> {
    let n = q.get("id")?.as_u64()?;
    let id = format!("demographic_question_{n}");
    let label = clean_line(&text_at(q, "label"));
    Some(FormQuestion {
        label: if label.is_empty() { id.clone() } else { label },
        id,
        required: bool_at(q, "required").unwrap_or(false),
        kind: kind_of(str_at(q, "type").unwrap_or("multi_value_single_select"))?,
        options: labels(arr_at(q, "answer_options")),
    })
}
