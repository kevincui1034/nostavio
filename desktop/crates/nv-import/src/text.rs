//! Text helpers shared by the readers (area A): decoding file bytes, bullet glyphs, entities,
//! a small XML token reader (DOCX and XLSX), and the "never invents" normal form the tests use.
//!
//! Plain functions over strings; nothing here reads a file.

/// File bytes as text: UTF-8 (a byte-order mark dropped), UTF-16 with a byte-order mark, else
/// Windows-1252 (what Excel writes as "CSV" on a Western Windows PC). Never fails; whether the
/// result is text at all is [`looks_like_text`]'s question.
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return utf16(rest, u16::from_be_bytes);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|b| cp1252(*b)).collect(),
    }
}

fn utf16(bytes: &[u8], f: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| f(*c)).collect();
    String::from_utf16_lossy(&units)
}

/// One Windows-1252 byte as a character (the five undefined bytes as U+FFFD).
pub fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{FFFD}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{FFFD}', 'Ž',
        '\u{FFFD}', '\u{FFFD}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ',
        '\u{FFFD}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// Whether decoded text is text: no NUL, and almost no other control characters or
/// replacement characters (binary garbage with a `.csv` or `.txt` name is not).
pub fn looks_like_text(text: &str) -> bool {
    let mut total = 0usize;
    let mut bad = 0usize;
    for c in text.chars() {
        total += 1;
        if c == '\0' {
            return false;
        }
        if (c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\u{c}')) || c == '\u{FFFD}' {
            bad += 1;
        }
    }
    total == 0 || bad * 50 <= total
}

/// Characters a line may start with to mark a bullet (besides `-`, `*`, `–`, `—`, `>`, which
/// need a space after them, and the private-use glyphs a Symbol font leaves in a PDF).
pub const BULLET_GLYPHS: &[char] = &[
    '•', '●', '▪', '◦', '○', '■', '□', '►', '▸', '‣', '⁃', '∙', '·', '✓', '✔', '➢', '➤', '❖', '◆',
    '◇', '★', '☐', '⦁',
];

fn is_glyph(c: char) -> bool {
    BULLET_GLYPHS.contains(&c) || ('\u{E000}'..='\u{F8FF}').contains(&c)
}

/// The text of a bullet line without its glyph, or `None` when the line is not a bullet.
pub fn strip_bullet(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let mut chars = t.char_indices();
    let (_, first) = chars.next()?;
    let rest_at = first.len_utf8();
    let rest = &t[rest_at..];
    if is_glyph(first) {
        let r = rest.trim_start();
        return (!r.is_empty()).then_some(r);
    }
    if matches!(first, '-' | '*' | '–' | '—' | '>' | '+')
        && rest.starts_with(|c: char| c.is_whitespace())
    {
        let r = rest.trim_start();
        return (!r.is_empty()).then_some(r);
    }
    None
}

/// A line with the odd spaces made plain: no-break and thin spaces to a space, zero-width
/// characters and soft hyphens removed, the end trimmed. Runs of spaces are kept (a column gap).
pub fn plain_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        match c {
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{AD}' => {}
            '\u{A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => {
                out.push(' ')
            }
            '\r' => {}
            c => out.push(c),
        }
    }
    out.trim_end().to_string()
}

/// Runs of whitespace to one space, trimmed.
pub fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words of `s`: lower case, split on anything that is not a letter or a digit.
pub fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The "never invents" normal form: each line without its bullet marker, then lower case, no
/// whitespace, no bullet glyphs, curly quotes made plain. An emitted value is honest when its
/// normal form is a substring of the source's (the corpus and property tests check this).
pub fn never_invents_form(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for line in s.lines() {
        let line = strip_bullet(line).unwrap_or(line);
        never_invents_line(line, &mut out);
    }
    out
}

fn never_invents_line(s: &str, out: &mut String) {
    for c in s.chars() {
        if c.is_whitespace() || is_glyph(c) {
            continue;
        }
        match c {
            '\u{2018}' | '\u{2019}' => out.push('\''),
            '\u{201C}' | '\u{201D}' => out.push('"'),
            c => out.extend(c.to_lowercase()),
        }
    }
}

/// `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;` and numeric references; anything else is kept.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => ent
                .get(2..)
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .and_then(char::from_u32),
            _ if ent.starts_with('#') => ent
                .get(1..)
                .and_then(|d| d.parse::<u32>().ok())
                .and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// One token of an XML document, as [`XmlTokens`] reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Xml<'a> {
    /// `<name attrs>` or `<name attrs/>`.
    Start {
        name: &'a str,
        attrs: &'a str,
        empty: bool,
    },
    /// `</name>`.
    End { name: &'a str },
    /// Character data between tags (entities not yet decoded).
    Text(&'a str),
}

/// A forgiving XML token reader: enough for WordprocessingML and SpreadsheetML (no DTDs, no
/// namespaces resolved; comments, processing instructions and CDATA markers are skipped).
pub struct XmlTokens<'a> {
    rest: &'a str,
}

impl<'a> XmlTokens<'a> {
    pub fn new(xml: &'a str) -> XmlTokens<'a> {
        XmlTokens { rest: xml }
    }
}

impl<'a> Iterator for XmlTokens<'a> {
    type Item = Xml<'a>;

    fn next(&mut self) -> Option<Xml<'a>> {
        loop {
            if self.rest.is_empty() {
                return None;
            }
            let Some(lt) = self.rest.find('<') else {
                let t = self.rest;
                self.rest = "";
                return Some(Xml::Text(t));
            };
            if lt > 0 {
                let t = &self.rest[..lt];
                self.rest = &self.rest[lt..];
                return Some(Xml::Text(t));
            }
            // At a `<`.
            if self.rest.starts_with("<!--") {
                self.rest = self.rest.find("-->").map_or("", |e| &self.rest[e + 3..]);
                continue;
            }
            if let Some(after) = self.rest.strip_prefix("<![CDATA[") {
                let end = after.find("]]>").unwrap_or(after.len());
                let t = &after[..end];
                self.rest = after.get(end + 3..).unwrap_or("");
                return Some(Xml::Text(t));
            }
            let Some(gt) = self.rest.find('>') else {
                self.rest = "";
                return None;
            };
            let inner = &self.rest[1..gt];
            self.rest = &self.rest[gt + 1..];
            if inner.starts_with('?') || inner.starts_with('!') {
                continue;
            }
            if let Some(name) = inner.strip_prefix('/') {
                return Some(Xml::End { name: name.trim() });
            }
            let empty = inner.ends_with('/');
            let inner = inner.trim_end_matches('/');
            let (name, attrs) = match inner.find(|c: char| c.is_whitespace()) {
                Some(i) => (&inner[..i], &inner[i..]),
                None => (inner, ""),
            };
            return Some(Xml::Start { name, attrs, empty });
        }
    }
}

/// The value of attribute `key` in a start tag's attribute text, entities decoded.
pub fn xml_attr(attrs: &str, key: &str) -> Option<String> {
    let mut rest = attrs;
    while let Some(i) = rest.find(key) {
        let before_ok = i == 0
            || rest[..i]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);
        let after = &rest[i + key.len()..];
        let after_trim = after.trim_start();
        if before_ok && let Some(eq) = after_trim.strip_prefix('=') {
            let eq = eq.trim_start();
            let quote = eq.chars().next()?;
            if quote == '"' || quote == '\'' {
                let body = &eq[1..];
                let end = body.find(quote)?;
                return Some(decode_entities(&body[..end]));
            }
        }
        rest = after;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_utf16_and_cp1252() {
        assert_eq!(decode(b"\xEF\xBB\xBFabc"), "abc");
        assert_eq!(decode(b"\xFF\xFEa\0b\0"), "ab");
        assert_eq!(decode(b"Caf\xE9 \x96 Ni\xF1o"), "Café – Niño");
        assert!(looks_like_text("Company,Role\nAcme,Engineer\n"));
        assert!(!looks_like_text("PK\u{3}\u{4}\u{14}\0\0"));
    }

    #[test]
    fn bullets() {
        assert_eq!(strip_bullet("• Led the team"), Some("Led the team"));
        assert_eq!(strip_bullet("  - Led"), Some("Led"));
        assert_eq!(strip_bullet("-Led"), None);
        assert_eq!(strip_bullet("Led"), None);
        assert_eq!(strip_bullet("\u{F0B7} Led"), Some("Led"));
        assert_eq!(strip_bullet("•"), None);
    }

    #[test]
    fn xml_tokens_and_attrs() {
        let toks: Vec<Xml<'_>> =
            XmlTokens::new("<?xml?><a x=\"1\"><b/>t&amp;<!-- c --></a>").collect();
        assert_eq!(toks.len(), 4);
        assert_eq!(
            toks[0],
            Xml::Start {
                name: "a",
                attrs: " x=\"1\"",
                empty: false
            }
        );
        assert_eq!(xml_attr(" r=\"A1\" t=\"s\"", "t").as_deref(), Some("s"));
        assert_eq!(xml_attr(" r=\"A1\" st=\"s\"", "t"), None);
        assert_eq!(
            decode_entities("a &lt;b&gt; &#233; &bogus; &"),
            "a <b> é &bogus; &"
        );
    }

    #[test]
    fn never_invents_form_ignores_layout() {
        assert_eq!(never_invents_form("• Led  the\nTeam"), "ledtheteam");
    }
}
