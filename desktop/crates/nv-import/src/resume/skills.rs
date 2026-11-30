//! Skills lines: split on commas and category labels (`Languages: Rust, Go`), and the
//! vocabulary a bullet's skills are seen through.

use nv_core::{EffectiveRules, SkillCategory, lexicon};

use super::tables::{SKILL_LABELS, SPOKEN_LANGUAGES};
use crate::text::strip_bullet;

/// What a skills section gave.
#[derive(Debug, Default)]
pub struct SkillsRead {
    /// Each skill as written, with the label's category (`None`: no label category).
    pub skills: Vec<(String, Option<SkillCategory>)>,
    /// Spoken languages found under a `Languages:` label, as written.
    pub languages: Vec<String>,
    /// Lines under a label that means certifications (not skills).
    pub certifications: Vec<String>,
    /// Pieces too long to be a skill.
    pub unplaced: Vec<String>,
}

/// A label's normal form: lower case, `&` as `and`, the colon and spaces tidied.
pub fn label_key(label: &str) -> String {
    label
        .to_lowercase()
        .replace('&', " and ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn label_category(label: &str) -> Option<SkillCategory> {
    let k = label_key(label);
    SKILL_LABELS.iter().find(|(l, _)| *l == k).map(|(_, c)| *c)
}

fn is_certification_label(label: &str) -> bool {
    let k = label_key(label);
    k.starts_with("certification") || k.starts_with("licens") || k == "credentials"
}

/// Whether `item` (its parenthetical dropped) is a spoken language.
pub fn is_spoken(item: &str) -> bool {
    let base = item.split('(').next().unwrap_or("").trim().to_lowercase();
    let base = base
        .trim_end_matches(|c: char| !c.is_alphabetic())
        .split(" - ")
        .next()
        .unwrap_or("")
        .trim();
    let base = base.split(" – ").next().unwrap_or("").trim();
    SPOKEN_LANGUAGES.contains(&base)
        || base
            .split_whitespace()
            .next()
            .is_some_and(|w| SPOKEN_LANGUAGES.contains(&w) && base.split_whitespace().count() <= 3)
}

/// `Label: rest` when the line has a short label before a colon (or before a tab or a wide
/// gap); else `(None, line)`.
pub fn split_label(line: &str) -> (Option<&str>, &str) {
    if let Some((l, rest)) = line.split_once(':') {
        let l = l.trim();
        if !l.is_empty()
            && l.split_whitespace().count() <= 4
            && !l.contains(',')
            && !rest.starts_with("//")
        {
            return (Some(l), rest.trim());
        }
    }
    for sep in ["\t", "   "] {
        if let Some((l, rest)) = line.split_once(sep) {
            let l = l.trim();
            let rest = rest.trim();
            if !l.is_empty()
                && l.split_whitespace().count() <= 3
                && rest.contains(',')
                && !l.contains(',')
            {
                return (Some(l), rest);
            }
        }
    }
    (None, line.trim())
}

/// Split a list of items on `,` `;` `|` `•` `·` and wide gaps, outside parentheses. An item
/// whose parenthesis holds a list (`Python (pandas, NumPy)`) gives the outer item and each
/// inner one; a parenthesis without a list stays with its item (`Epic (EHR)`).
pub fn split_items(s: &str) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut spaces = 0;
    for c in s.chars() {
        if c == ' ' {
            spaces += 1;
        } else {
            spaces = 0;
        }
        match c {
            '(' | '[' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' => {
                depth -= 1;
                cur.push(c);
            }
            ',' | ';' | '|' | '•' | '·' | '\t' | '∙' if depth <= 0 => {
                raw.push(std::mem::take(&mut cur));
            }
            ' ' if depth <= 0 && spaces >= 3 => {
                raw.push(std::mem::take(&mut cur));
            }
            c => cur.push(c),
        }
    }
    raw.push(cur);
    let mut out = Vec::new();
    for item in raw {
        let item = tidy_item(&item);
        if item.is_empty() {
            continue;
        }
        if let (Some(open), true) = (item.find('('), item.ends_with(')')) {
            let inner = &item[open + 1..item.len() - 1];
            if inner.contains(',') || inner.contains(';') {
                let outer = tidy_item(&item[..open]);
                if !outer.is_empty() {
                    out.push(outer);
                }
                for i in inner.split([',', ';']) {
                    let i = tidy_item(i);
                    if !i.is_empty() {
                        out.push(i);
                    }
                }
                continue;
            }
        }
        out.push(item);
    }
    out
}

fn tidy_item(s: &str) -> String {
    let t = s.trim();
    let t = strip_bullet(t).unwrap_or(t);
    let t = t
        .trim_start_matches(['-', '–', '—', '*'])
        .trim()
        .trim_end_matches(['.', ',', ';', ':'])
        .trim();
    let t = t.strip_prefix("and ").unwrap_or(t);
    crate::text::squash(t)
}

/// Read the lines under a skills heading.
pub fn read_skills(lines: &[String]) -> SkillsRead {
    let mut out = SkillsRead::default();
    let mut carry: Option<String> = None;
    for line in lines {
        let t = line.trim();
        if t.is_empty() {
            carry = None;
            continue;
        }
        let t = strip_bullet(t).unwrap_or(t);
        let (label, rest) = split_label(t);
        let label: Option<String> = label.map(str::to_string).or_else(|| carry.clone());
        let ends_open = rest.ends_with(',') || rest.is_empty();
        if rest.is_empty() {
            carry = label;
            continue;
        }
        carry = if ends_open { label.clone() } else { None };
        let items = split_items(rest);
        if let Some(l) = label.as_deref()
            && is_certification_label(l)
        {
            out.certifications.extend(items);
            continue;
        }
        let category = label.as_deref().and_then(label_category);
        let spoken_label = label
            .as_deref()
            .is_some_and(|l| label_key(l).contains("language"));
        if spoken_label && !items.is_empty() && items.iter().all(|i| is_spoken(i)) {
            out.languages.extend(items);
            continue;
        }
        for item in items {
            if item.split_whitespace().count() > 8 || item.chars().count() > 80 {
                out.unplaced.push(item);
            } else if category.is_none() && is_spoken(&item) {
                // `Spanish (fluent)` among the skills: a language the person speaks.
                out.languages.push(item);
            } else {
                out.skills.push((item, category));
            }
        }
    }
    out
}

/// The skill words a bullet is read through: the rules' vocabulary (or the built-in lexicon
/// when the rules carry none), without the words that are also plain English (`Go`,
/// `Express`, single letters), which count only on a skills line.
pub fn vocabulary(rules: &EffectiveRules) -> Vec<String> {
    let base: Vec<String> = if rules.skill_words.is_empty() {
        lexicon::all_terms().map(|(t, _)| t.to_string()).collect()
    } else {
        rules.skill_words.clone()
    };
    base.into_iter()
        .filter(|t| t.chars().count() > 1 && !lexicon::is_case_sensitive(t))
        .collect()
}

/// The vocabulary terms (ignoring case) and the skills-line items (as written, capitals and
/// all, so `Operations` on the skills line is not `operations` in a sentence) seen in `text`
/// as whole words. Links are not looked in (`github.com/x` is not the skill GitHub). Each once.
pub fn skills_in(text: &str, vocab: &[String], listed: &[String]) -> Vec<String> {
    let text: String = text
        .split_whitespace()
        .filter(|w| {
            !super::contact::is_url(w.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';')))
        })
        .collect::<Vec<_>>()
        .join(" ");
    let lower = text.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for term in vocab {
        if term.chars().count() < 2 || term.split_whitespace().count() > 4 {
            continue;
        }
        if out.iter().any(|o| o.eq_ignore_ascii_case(term)) {
            continue;
        }
        if whole_word(&lower, &term.to_lowercase()) {
            out.push(term.clone());
        }
    }
    for term in listed {
        if term.chars().count() < 2 || term.split_whitespace().count() > 4 {
            continue;
        }
        if out.iter().any(|o| o.eq_ignore_ascii_case(term)) {
            continue;
        }
        if whole_word(&text, term) {
            out.push(term.clone());
        }
    }
    out
}

fn whole_word(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle) {
        let s = from + i;
        let e = s + needle.len();
        let before = hay[..s].chars().next_back();
        let after = hay[e..].chars().next();
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '+' && c != '#');
        if edge(before) && edge(after) {
            return true;
        }
        from = s + needle.chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Whether every comma item of `piece` is a vocabulary term (a project's stack piece).
pub fn is_stack(piece: &str, vocab: &[String]) -> bool {
    let items = split_items(piece);
    !items.is_empty()
        && items.len() >= 2
        && items.iter().all(|i| {
            vocab.iter().any(|v| v.eq_ignore_ascii_case(i)) || lexicon::category_of(i).is_some()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_and_labels() {
        assert_eq!(
            split_items("Python (pandas, NumPy), Go; Epic (EHR) | CI/CD"),
            vec!["Python", "pandas", "NumPy", "Go", "Epic (EHR)", "CI/CD"]
        );
        assert_eq!(
            split_label("Languages: Rust, Go"),
            (Some("Languages"), "Rust, Go")
        );
        assert_eq!(split_label("Rust, Go"), (None, "Rust, Go"));
        assert_eq!(
            split_label("https://x.example"),
            (None, "https://x.example")
        );
    }

    #[test]
    fn a_skills_section() {
        let lines: Vec<String> = [
            "Languages: Python, Go, Rust,",
            "SQL, Bash",
            "Tools: Docker, Kubernetes",
            "Spoken languages: English (native), Spanish (fluent)",
            "Certifications: BLS, ACLS",
            "Patient assessment, Wound care, IV therapy",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let r = read_skills(&lines);
        assert_eq!(r.languages, vec!["English (native)", "Spanish (fluent)"]);
        assert_eq!(r.certifications, vec!["BLS", "ACLS"]);
        let sql = r.skills.iter().find(|(n, _)| n == "SQL").unwrap();
        assert_eq!(sql.1, Some(SkillCategory::Languages));
        let wound = r.skills.iter().find(|(n, _)| n == "Wound care").unwrap();
        assert_eq!(wound.1, None);
        assert_eq!(r.skills.len(), 10);
    }

    #[test]
    fn skills_in_text() {
        let vocab = vocabulary(&EffectiveRules::default());
        let s = skills_in(
            "Moved the billing jobs to Kubernetes and PostgreSQL; go-live in C++",
            &vocab,
            &["Epic".to_string()],
        );
        assert!(s.contains(&"Kubernetes".to_string()) && s.contains(&"PostgreSQL".to_string()));
        assert!(!s.iter().any(|t| t == "Go" || t == "C"));
        assert!(whole_word("c++ and c#", "c++") && !whole_word("epically", "epic"));
    }
}
