//! Pieces the three parsers share.

use nv_core::{BoardRef, Posting};
use serde_json::Value;

use crate::{FeedError, Result};

/// Postings parsed from one board response, plus how many entries were unreadable and skipped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BoardListing {
    pub postings: Vec<Posting>,
    /// Entries that were not a usable posting (wrong shape, no id, no title). Never fatal.
    pub skipped: usize,
}

/// The id at `v[key]` (a number on Greenhouse, a string on Lever and Ashby), when it is a safe
/// path segment.
pub(crate) fn id_at(v: &Value, key: &str) -> Option<String> {
    let s = match v.get(key)? {
        Value::Number(n) => n.as_u64()?.to_string(),
        Value::String(s) => s.trim().to_string(),
        _ => return None,
    };
    is_slug(&s).then_some(s)
}

/// `v[key]` when it is a string (numbers are not coerced). Any other shape is "missing".
pub(crate) fn str_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str()
}

/// `v[key]` as text, trimmed; empty when missing or not a string.
pub(crate) fn text_at(v: &Value, key: &str) -> String {
    str_at(v, key)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// `v[key]` when it is a number.
pub(crate) fn num_at(v: &Value, key: &str) -> Option<f64> {
    v.get(key)?.as_f64()
}

/// `v[key]` when it is a boolean.
pub(crate) fn bool_at(v: &Value, key: &str) -> Option<bool> {
    v.get(key)?.as_bool()
}

/// `v[key]` when it is an array (empty otherwise).
pub(crate) fn arr_at<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// `v[key]` as text when it is a string or a whole number (requisition ids come as either),
/// cleaned to one line; empty otherwise.
pub(crate) fn code_at(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => crate::text::clean_line(s),
        Some(Value::Number(n)) => n.as_u64().map(|n| n.to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// `v[key]` as a timestamp: an RFC 3339 string, or Unix milliseconds.
pub(crate) fn time_at(v: &Value, key: &str) -> Option<nv_core::Timestamp> {
    match v.get(key)? {
        Value::String(s) => nv_core::Timestamp::parse(s.trim()).ok(),
        Value::Number(n) => n
            .as_i64()
            .filter(|ms| *ms > 0)
            .map(nv_core::Timestamp::from_unix_millis),
        _ => None,
    }
}

/// Push `s` (cleaned) unless it is empty or already there (ignoring case).
pub(crate) fn push_unique(out: &mut Vec<String>, s: &str) {
    let s = crate::text::clean_line(s);
    if !s.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&s)) {
        out.push(s);
    }
}

/// Board slugs and posting ids: letters, digits, `-`, `_`, `.`; 1 to 100 characters.
/// Anything else never reaches a URL or a key.
pub fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// `PostingKey::board` is lower case.
pub(crate) fn key_board(board: &BoardRef) -> String {
    board.board.trim().to_ascii_lowercase()
}

/// The board's display name, else one made from the slug.
pub(crate) fn company_of(board: &BoardRef, from_board: Option<&str>) -> String {
    let given = from_board.map(crate::text::clean_line).unwrap_or_default();
    if !given.is_empty() {
        return given;
    }
    let named = board.company.trim();
    if !named.is_empty() {
        return named.to_string();
    }
    crate::text::name_of(&key_board(board))
}

/// An absolute http(s) URL, or `None`.
pub(crate) fn http_url(s: Option<&str>) -> Option<String> {
    let s = s?.trim();
    let u = url::Url::parse(s).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

/// The top-level array of a board response: the body itself (`key = None`) or one field of an
/// object. A body that is not that shape is a parse error for the whole board.
pub(crate) fn items(json: &str, key: Option<&str>) -> Result<Vec<Value>> {
    let v: Value = serde_json::from_str(json).map_err(|e| FeedError::Parse(e.to_string()))?;
    let arr = match key {
        None => v,
        Some(k) => match v {
            Value::Object(mut o) => o
                .remove(k)
                .ok_or_else(|| FeedError::Parse(format!("no `{k}` in the board response")))?,
            _ => {
                return Err(FeedError::Parse(
                    "the board response is not an object".into(),
                ));
            }
        },
    };
    match arr {
        Value::Array(a) => Ok(a),
        _ => Err(FeedError::Parse(
            "the board response has no posting list".into(),
        )),
    }
}

/// Map each item with `one`; `None` means unreadable, which is counted, not fatal.
pub(crate) fn collect<F>(items: &[Value], what: &str, mut one: F) -> BoardListing
where
    F: FnMut(&Value) -> Option<Posting>,
{
    let mut out = BoardListing::default();
    for item in items {
        match one(item) {
            Some(p) => out.postings.push(p),
            None => out.skipped += 1,
        }
    }
    if out.skipped > 0 {
        tracing::warn!(
            board = what,
            skipped = out.skipped,
            "skipped unreadable postings"
        );
    }
    out
}
