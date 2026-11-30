//! The contact block: a name, an email, a phone, links and a place, by pattern.

use regex::Regex;
use std::sync::LazyLock;

use super::tables::{CONTACT_LABELS, REMOTE_WORDS};

/// What one contact piece is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Email(String),
    Phone(String),
    LinkedIn(String),
    GitHub(String),
    Website(String),
    Place(String),
    /// Not a contact pattern.
    Other(String),
}

static EMAIL: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:mailto:)?[a-z0-9._%+\-]+@[a-z0-9.\-]+\.[a-z]{2,}$").ok());
static URL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:https?://)?(?:www\.)?[a-z0-9][a-z0-9\-]*(?:\.[a-z0-9\-]+)*\.(?:com|org|net|io|dev|example|me|co|app|ai|edu|gov|uk|ca|de|fr|es|nl|au|in|info|biz|site|page|xyz|tech|design|us|eu|ch|se|no|fi|ie|nz|sg|jp|so|ly|to|gg|link|works|studio|blog|online|cc|tv)(?::\d+)?(?:/[^\s]*)?$").ok()
});
static US_PLACE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^[A-Z][A-Za-z.'\-]*(?: [A-Z][A-Za-z.'\-]*){0,3}, [A-Z]{2}(?: \d{5}(?:-\d{4})?)?$")
        .ok()
});

fn is(re: &LazyLock<Option<Regex>>, s: &str) -> bool {
    re.as_ref().is_some_and(|r| r.is_match(s))
}

/// A piece with its label (`Email:`, `Phone -`) dropped.
pub fn unlabel(piece: &str) -> &str {
    let t = piece.trim();
    if let Some((label, rest)) = t.split_once(':') {
        let l = label.trim().to_lowercase();
        if CONTACT_LABELS.contains(&l.as_str()) && !rest.starts_with("//") {
            return rest.trim();
        }
    }
    t
}

/// Whether `s` is a phone number: digits with `+ ( ) - . space` and 7 to 15 digits.
pub fn is_phone(s: &str) -> bool {
    let digits = s.chars().filter(char::is_ascii_digit).count();
    (7..=15).contains(&digits)
        && s.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '+' | '(' | ')' | '-' | '.' | ' ' | '/'))
        && !s.trim_start().starts_with('-')
        // `2019 - 2021` is a date range, not a phone.
        && !s.split(|c: char| !c.is_ascii_digit()).filter(|g| !g.is_empty()).all(|g| g.len() == 4)
}

pub fn is_email(s: &str) -> bool {
    is(&EMAIL, s)
}

pub fn is_url(s: &str) -> bool {
    !s.contains('@') && is(&URL, s)
}

/// Whether `s` reads as a place: `Portland, OR`, `Leeds, United Kingdom`, `Berlin`, `Remote`.
pub fn is_place(s: &str) -> bool {
    let t = s.trim().trim_end_matches('.');
    if t.is_empty() || t.len() > 60 || t.chars().any(|c| c.is_ascii_digit()) && !is(&US_PLACE, t) {
        return false;
    }
    let lower = t.to_lowercase();
    if REMOTE_WORDS.contains(&lower.as_str())
        || REMOTE_WORDS
            .iter()
            .any(|w| lower.starts_with(&format!("{w} ")) || lower.starts_with(&format!("{w},")))
            && t.split_whitespace().count() <= 4
    {
        return true;
    }
    if is(&US_PLACE, t) {
        return true;
    }
    let parts: Vec<&str> = t.split(',').map(str::trim).collect();
    if parts.iter().any(|p| p.is_empty()) || parts.len() > 3 {
        return false;
    }
    // Every word starts with a capital (a place name), and the last part is a known place.
    let capitalised = parts.iter().all(|p| {
        p.split_whitespace()
            .all(|w| w.chars().next().is_some_and(char::is_uppercase))
    });
    if !capitalised {
        return false;
    }
    let last = parts.last().copied().unwrap_or("");
    nv_core::geo::canonical_country(last).is_some() || nv_core::geo::is_place_name(last)
}

/// Whether a line looks like a person's name: two to five words of letters (and `.`, `-`,
/// `'`), each starting with a capital, no digits.
pub fn is_name(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().collect();
    if !(2..=5).contains(&words.len()) || line.len() > 60 {
        return false;
    }
    words.iter().all(|w| {
        w.chars().next().is_some_and(char::is_uppercase)
            && w.chars()
                .all(|c| c.is_alphabetic() || matches!(c, '.' | '-' | '\'' | '\u{2019}'))
    })
}

/// Read one piece.
pub fn classify(piece: &str) -> Piece {
    let p = unlabel(piece).trim_matches(|c: char| c == '<' || c == '>');
    let lower = p.to_lowercase();
    if is_email(p) {
        let p = p.strip_prefix("mailto:").unwrap_or(p);
        return Piece::Email(p.to_string());
    }
    if is_url(p) {
        if lower.contains("linkedin.com/") {
            return Piece::LinkedIn(p.to_string());
        }
        if lower.contains("github.com/") {
            return Piece::GitHub(p.to_string());
        }
        return Piece::Website(p.to_string());
    }
    if is_phone(p) {
        return Piece::Phone(p.to_string());
    }
    if is_place(p) {
        return Piece::Place(p.to_string());
    }
    Piece::Other(p.to_string())
}

/// Split a contact line into pieces on the usual separators (`|`, `•`, `·`, tabs, wide gaps).
pub fn pieces(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut spaces = 0;
    for c in line.chars() {
        let sep = matches!(
            c,
            '|' | '•' | '·' | '◦' | '⋅' | '‖' | '\t' | '⦁' | '∙' | '♦'
        );
        if c == ' ' {
            spaces += 1;
            if spaces >= 2 {
                push_piece(&mut out, &mut cur);
                continue;
            }
        } else {
            spaces = 0;
        }
        if sep {
            push_piece(&mut out, &mut cur);
        } else {
            cur.push(c);
        }
    }
    push_piece(&mut out, &mut cur);
    out
}

fn push_piece(out: &mut Vec<String>, cur: &mut String) {
    let t = cur.trim();
    if !t.is_empty() {
        out.push(t.to_string());
    }
    cur.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_pieces() {
        assert_eq!(
            pieces("juno@marsh.example | (555) 010-4477 |  Portland, OR"),
            vec!["juno@marsh.example", "(555) 010-4477", "Portland, OR"]
        );
        assert_eq!(
            classify("Email: juno@marsh.example"),
            Piece::Email("juno@marsh.example".into())
        );
        assert_eq!(
            classify("+1 555 010 4477"),
            Piece::Phone("+1 555 010 4477".into())
        );
        assert_eq!(classify("2019 - 2021"), Piece::Other("2019 - 2021".into()));
        assert_eq!(
            classify("linkedin.com/in/juno-marsh"),
            Piece::LinkedIn("linkedin.com/in/juno-marsh".into())
        );
        assert_eq!(
            classify("https://junomarsh.example"),
            Piece::Website("https://junomarsh.example".into())
        );
        assert_eq!(
            classify("Portland, OR 97201"),
            Piece::Place("Portland, OR 97201".into())
        );
        assert_eq!(classify("Remote"), Piece::Place("Remote".into()));
        assert_eq!(
            classify("Registered Nurse"),
            Piece::Other("Registered Nurse".into())
        );
        assert!(
            is_name("Juno Marsh") && is_name("PRIYA RAMANATHAN") && !is_name("Work History 2020")
        );
    }
}
