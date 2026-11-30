//! Engine-neutral preparation of a document's text: `**bold**` runs and the contact line.
//!
//! Both renderers use these so a Typst page and a LaTeX page say exactly the same thing.

/// A run of text, bold or not. The text is the user's, unescaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
}

/// Split `**bold**` markers into runs. Same rule as `tex.ts` (`/\*\*[^*]+\*\*/`): a marker pair
/// with at least one non-`*` character and no `*` between them is bold; anything else, including
/// a lone `**`, stays literal text.
pub fn bold_runs(s: &str) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut plain = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("**") {
        let after = &rest[start + 2..];
        let inner_len = after.find('*').unwrap_or(after.len());
        let closes = inner_len > 0 && after[inner_len..].starts_with("**");
        if closes {
            plain.push_str(&rest[..start]);
            if !plain.is_empty() {
                runs.push(Run {
                    text: std::mem::take(&mut plain),
                    bold: false,
                });
            }
            runs.push(Run {
                text: after[..inner_len].to_string(),
                bold: true,
            });
            rest = &after[inner_len + 2..];
        } else {
            // Not a bold span: keep one `*` literally and look again from the next character,
            // so `***x**` still finds `**x**`.
            plain.push_str(&rest[..start + 1]);
            rest = &rest[start + 1..];
        }
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        runs.push(Run {
            text: plain,
            bold: false,
        });
    }
    runs
}

/// Text with the bold markers removed (what a reader sees).
pub fn plain_text(s: &str) -> String {
    bold_runs(s).into_iter().map(|r| r.text).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactKind {
    /// Shown as-is (a phone number, a city).
    Text,
    /// `mailto:` link.
    Email,
    /// Web link.
    Link,
}

/// One item of the contact line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactItem {
    /// What is printed (scheme and trailing `/` dropped for links).
    pub text: String,
    pub kind: ContactKind,
    /// Link target; empty for `Text`.
    pub url: String,
}

fn classify(raw: &str) -> ContactItem {
    let s = raw.trim();
    let has_space = s.chars().any(char::is_whitespace);
    let lower = s.to_ascii_lowercase();
    if let Some(addr) = lower.strip_prefix("mailto:") {
        let text = s[s.len() - addr.len()..].to_string();
        return ContactItem {
            url: format!("mailto:{text}"),
            text,
            kind: ContactKind::Email,
        };
    }
    if !has_space && s.contains('@') && !lower.starts_with("http") {
        return ContactItem {
            text: s.to_string(),
            kind: ContactKind::Email,
            url: format!("mailto:{s}"),
        };
    }
    let has_scheme = lower.starts_with("https://") || lower.starts_with("http://");
    if has_scheme || (!has_space && looks_like_domain(s)) {
        let text = s
            .split_once("://")
            .map_or(s, |(_, rest)| rest)
            .trim_end_matches('/')
            .to_string();
        let url = if has_scheme {
            s.to_string()
        } else {
            format!("https://{s}")
        };
        return ContactItem {
            text,
            kind: ContactKind::Link,
            url,
        };
    }
    ContactItem {
        text: s.to_string(),
        kind: ContactKind::Text,
        url: String::new(),
    }
}

/// `host.tld[/path]` with an alphabetic TLD of two or more letters.
fn looks_like_domain(s: &str) -> bool {
    let host = s.split('/').next().unwrap_or("");
    match host.rsplit_once('.') {
        Some((name, tld)) => {
            !name.is_empty()
                && tld.len() >= 2
                && tld.chars().all(|c| c.is_ascii_alphabetic())
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        }
        None => false,
    }
}

/// Jake's two contact lines: phone-like text and the email first, then the web links.
/// Empty items are skipped; an empty line is dropped.
pub fn contact_lines(contact: &[String]) -> Vec<Vec<ContactItem>> {
    let items: Vec<ContactItem> = contact
        .iter()
        .filter(|c| !c.trim().is_empty())
        .map(|c| classify(c))
        .collect();
    let (first, links): (Vec<ContactItem>, Vec<ContactItem>) =
        items.into_iter().partition(|i| i.kind != ContactKind::Link);
    [first, links]
        .into_iter()
        .filter(|l| !l.is_empty())
        .collect()
}

/// A link item for an entry's `link` field (`brightwater.example`, `https://...`).
pub fn link_item(link: &str) -> Option<ContactItem> {
    let s = link.trim();
    if s.is_empty() {
        return None;
    }
    let item = classify(s);
    Some(match item.kind {
        ContactKind::Text => ContactItem {
            // Not URL-shaped: still a link, as the user typed it.
            url: format!("https://{s}"),
            kind: ContactKind::Link,
            text: item.text,
        },
        _ => item,
    })
}

/// Paragraphs of a letter body: split on blank lines, inner newlines joined with a space.
pub fn paragraphs(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    for line in body.lines() {
        if line.trim().is_empty() {
            if !cur.is_empty() {
                out.push(cur.join(" "));
                cur.clear();
            }
        } else {
            cur.push(line.trim());
        }
    }
    if !cur.is_empty() {
        out.push(cur.join(" "));
    }
    out
}

/// The salutation, paragraphs and sign-off of a letter. A body that already opens with
/// `Dear ...` or closes with `Best regards`/`Sincerely` keeps its own.
pub struct LetterParts {
    pub salutation: String,
    pub paragraphs: Vec<String>,
    pub closing: String,
}

pub fn letter_parts(body: &str) -> LetterParts {
    let mut paras = paragraphs(body);
    let mut salutation = "Dear Hiring Team,".to_string();
    if paras
        .first()
        .is_some_and(|p| p.to_ascii_lowercase().starts_with("dear ") && p.len() < 80)
    {
        salutation = paras.remove(0);
    }
    let mut closing = "Best regards,".to_string();
    if let Some(last) = paras.last() {
        let l = last.to_ascii_lowercase();
        let signoffs = [
            "best regards",
            "sincerely",
            "kind regards",
            "regards",
            "thank you,",
        ];
        if last.len() < 80 && signoffs.iter().any(|s| l.starts_with(s)) {
            closing = last.clone();
            paras.pop();
        }
    }
    LetterParts {
        salutation,
        paragraphs: paras,
        closing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(text: &str, bold: bool) -> Run {
        Run {
            text: text.into(),
            bold,
        }
    }

    #[test]
    fn bold_runs_follow_the_tex_ts_rule() {
        assert_eq!(
            bold_runs("Built **Kafka** in **Go**."),
            vec![
                r("Built ", false),
                r("Kafka", true),
                r(" in ", false),
                r("Go", true),
                r(".", false)
            ]
        );
        assert_eq!(bold_runs("a ** b"), vec![r("a ** b", false)]);
        assert_eq!(bold_runs("****"), vec![r("****", false)]);
        assert_eq!(bold_runs("x *y* z"), vec![r("x *y* z", false)]);
        assert_eq!(bold_runs("***b**"), vec![r("*", false), r("b", true)]);
        assert_eq!(plain_text("**A** and **B**"), "A and B");
    }

    #[test]
    fn contact_lines_split_text_and_links() {
        let c: Vec<String> = [
            "555-0187",
            "juno@marsh.example",
            "marsh.example",
            "https://code.example/juno/",
            "Tacoma, WA",
        ]
        .map(String::from)
        .to_vec();
        let lines = contact_lines(&c);
        assert_eq!(lines.len(), 2);
        let kinds: Vec<ContactKind> = lines[0].iter().map(|i| i.kind).collect();
        assert_eq!(
            kinds,
            vec![ContactKind::Text, ContactKind::Email, ContactKind::Text]
        );
        assert_eq!(lines[0][1].url, "mailto:juno@marsh.example");
        assert_eq!(lines[1][0].url, "https://marsh.example");
        assert_eq!(lines[1][1].text, "code.example/juno");
        assert_eq!(lines[1][1].url, "https://code.example/juno/");
    }

    #[test]
    fn letter_parts_keep_a_written_salutation() {
        let p = letter_parts("Dear Ada,\n\nOne\ntwo.\n\nThree.\n\nSincerely,");
        assert_eq!(p.salutation, "Dear Ada,");
        assert_eq!(p.paragraphs, vec!["One two.", "Three."]);
        assert_eq!(p.closing, "Sincerely,");
        let q = letter_parts("Only one.");
        assert_eq!(q.salutation, "Dear Hiring Team,");
        assert_eq!(q.closing, "Best regards,");
    }
}
