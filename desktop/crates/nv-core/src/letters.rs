//! Cover letters assembled from approved paragraphs, no AI (port of `offline.ts` `starterLetter`,
//! shaped by the skill's cover-letter structure).
//!
//! Shape: a salutation; who I am and the role (plus the optional company hook); the proof points
//! chosen by matched themes; a short close; the sign-off. Every sentence is the user's own
//! (self-intro, cover points, a verified bullet) or a fixed plain template sentence. The voice
//! bans are applied to the result: a sentence holding a banned phrase is dropped, and dash and
//! colon bans rewrite those marks as commas (`2019 – 2021` becomes `2019 to 2021`).

use crate::jd::posting_text;
use crate::matcher::match_themes;
use crate::text::hits;
use crate::types::{CoverPoint, Target, WorkspaceView};

/// How many proof points the letter carries.
const MAX_POINTS: usize = 2;

/// The voice bans, read once.
struct Bans {
    dashes: bool,
    colons: bool,
    phrases: Vec<String>,
}

impl Bans {
    fn new(bans: &[String]) -> Bans {
        let mut b = Bans {
            dashes: false,
            colons: false,
            phrases: Vec::new(),
        };
        for ban in bans {
            let low = ban.to_lowercase();
            if low.contains("dash") {
                b.dashes = true;
                continue;
            }
            if low.contains("colon") {
                b.colons = true;
                continue;
            }
            for p in low.split([',', ';']) {
                let p = p.trim().trim_matches(['"', '\'']);
                if !p.is_empty() && !b.phrases.iter().any(|x| x == p) {
                    b.phrases.push(p.to_string());
                }
            }
        }
        b
    }

    /// Rewrite banned marks, then drop sentences that hold a banned phrase. `""` when nothing
    /// is left.
    fn clean(&self, text: &str) -> String {
        let mut t = text.trim().to_string();
        if self.dashes {
            t = undash(&t);
        }
        if self.colons {
            t = t.replace(": ", ", ");
        }
        sentences(&t)
            .into_iter()
            .filter(|s| !self.phrases.iter().any(|p| hits(s, p)))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Em and en dashes to commas; a dash between two numbers to `to`.
fn undash(t: &str) -> String {
    let chars: Vec<char> = t.chars().collect();
    let mut out = String::with_capacity(t.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\u{2014}' || c == '\u{2013}' {
            let prev = out.trim_end().chars().last();
            let mut j = i + 1;
            while j < chars.len() && chars[j] == ' ' {
                j += 1;
            }
            let next = chars.get(j).copied();
            let numeric = prev.is_some_and(|p| p.is_ascii_digit())
                && next.is_some_and(|n| n.is_ascii_digit());
            let trimmed = out.trim_end().len();
            out.truncate(trimmed);
            out.push_str(if numeric { " to " } else { ", " });
            i = j;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out.replace(" ,", ",").replace(",,", ",")
}

/// Split after `.`, `!` or `?` followed by whitespace.
fn sentences(t: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        cur.push(c);
        if matches!(c, '.' | '!' | '?') && chars.peek().is_some_and(|n| n.is_whitespace()) {
            let s = cur.trim().to_string();
            if !s.is_empty() {
                out.push(s);
            }
            cur.clear();
        }
    }
    let s = cur.trim().to_string();
    if !s.is_empty() {
        out.push(s);
    }
    out
}

fn known(s: &str, unknown: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty() && !t.eq_ignore_ascii_case(unknown)).then(|| t.to_string())
}

fn fill(s: &str, company: Option<&str>, role: Option<&str>) -> String {
    s.replace("{company}", company.unwrap_or("your team"))
        .replace("{role}", role.unwrap_or("this role"))
}

/// Assemble a letter from cover points chosen by matched themes, company and role filled in.
/// `hook`: the optional one or two company-specific sentences (written once per company by the
/// small model and reused). Obeys `ws.voice.bans`.
///
/// Returns the whole letter text from the salutation to the sign-off, paragraphs separated by a
/// blank line; the renderer adds the letterhead and date. Cover points and the hook may use
/// `{company}` and `{role}` placeholders.
pub fn assemble_letter(ws: &WorkspaceView, target: &Target, hook: Option<&str>) -> String {
    let bans = Bans::new(&ws.voice.bans);
    let company = known(&target.company, "Unknown company");
    let role = known(&target.role, "Unknown role");
    let (co, ro) = (company.as_deref(), role.as_deref());

    // Proof points: cover points of the best-matched themes first.
    let m = match_themes(&ws.bank, &posting_text(target));
    let rank_of = |c: &CoverPoint| {
        c.themes
            .iter()
            .filter_map(|t| m.themes.iter().position(|x| &x.id == t))
            .min()
    };
    let mut ranked: Vec<(usize, usize, &CoverPoint)> = ws
        .bank
        .cover
        .iter()
        .enumerate()
        .filter_map(|(i, c)| rank_of(c).map(|r| (r, i, c)))
        .collect();
    ranked.sort_by_key(|(r, i, _)| (*r, *i));
    let mut points: Vec<String> = ranked
        .iter()
        .map(|(_, _, c)| bans.clean(&fill(&c.skeleton, co, ro)))
        .filter(|p| !p.is_empty())
        .take(MAX_POINTS)
        .collect();
    if points.is_empty() {
        let center = ws
            .note(&ws.identity.centerpiece)
            .or_else(|| ws.notes.first());
        if let Some(b) = center.and_then(|n| n.bullets.iter().find(|b| b.verified)) {
            let p = bans.clean(&b.text.replace("**", ""));
            if !p.is_empty() {
                points.push(p);
            }
        }
    }

    let name = ws.identity.name.trim();
    let intro = known(&ws.identity.self_intro, "")
        .or_else(|| (!name.is_empty()).then(|| format!("I'm {name}.")))
        .unwrap_or_default();
    let about = match (ro, co) {
        (Some(r), Some(c)) => format!("I'm writing about the {r} role at {c}."),
        (Some(r), None) => format!("I'm writing about the {r} role."),
        (None, Some(c)) => format!("I'm writing about the open role at {c}."),
        (None, None) => "I'm writing about the open role.".to_string(),
    };
    let hook = hook.map(|h| fill(h, co, ro)).unwrap_or_default();
    let opening = bans.clean(&[intro, about, hook].join(" "));
    let close = bans.clean("Thank you for reading. I'd be glad to talk through any of this.");

    let mut paragraphs = vec!["Dear Hiring Team,".to_string()];
    paragraphs.extend(
        [opening, points.join(" "), close]
            .into_iter()
            .filter(|p| !p.is_empty()),
    );
    paragraphs.push(if name.is_empty() {
        "Best regards,".to_string()
    } else {
        format!("Best regards,\n{name}")
    });
    paragraphs.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashes_and_sentences() {
        assert_eq!(undash("fast — and calm"), "fast, and calm");
        assert_eq!(undash("2019 – 2021"), "2019 to 2021");
        assert_eq!(undash("—"), ", ");
        assert_eq!(sentences("One. Two! Three"), vec!["One.", "Two!", "Three"]);
        assert!(sentences("").is_empty());
    }

    #[test]
    fn bans_drop_sentences() {
        let b = Bans::new(&["em dashes".into(), "passionate, synergy".into()]);
        assert_eq!(
            b.clean("I am passionate about it. I built a ledger — in Go."),
            "I built a ledger, in Go."
        );
    }
}
