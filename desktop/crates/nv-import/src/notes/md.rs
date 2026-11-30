//! Markdown and LaTeX, as much as a notes folder needs: sections by heading, list items,
//! `key: value` items, fenced code blocks, and LaTeX-flavoured text made plain.

/// One section of a Markdown file: its heading (level and title) and its lines.
#[derive(Debug, Clone, Default)]
pub struct Section {
    pub level: usize,
    pub title: String,
    pub lines: Vec<String>,
}

/// The sections of a file, in order; lines before the first heading are a level-0 section
/// with no title. Lines inside fenced code blocks are never headings.
pub fn sections(text: &str) -> Vec<Section> {
    let mut out = vec![Section::default()];
    let mut fenced = false;
    for line in text.lines() {
        let t = line.trim_end();
        if t.trim_start().starts_with("```") || t.trim_start().starts_with("~~~") {
            fenced = !fenced;
        }
        if !fenced && let Some((level, title)) = heading(t) {
            out.push(Section {
                level,
                title,
                lines: Vec::new(),
            });
            continue;
        }
        if let Some(s) = out.last_mut() {
            s.lines.push(t.to_string());
        }
    }
    out
}

fn heading(line: &str) -> Option<(usize, String)> {
    let t = line.trim_start();
    let level = t.chars().take_while(|c| *c == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &t[level..];
    if !rest.starts_with(' ') {
        return None;
    }
    Some((
        level,
        plain_inline(rest.trim().trim_end_matches('#').trim()),
    ))
}

/// A list item's text (`- x`, `* x`, `+ x`, `1. x`, `1) x`) and its indent, or `None`.
pub fn list_item(line: &str) -> Option<(usize, String)> {
    let indent = line.len() - line.trim_start().len();
    let t = line.trim_start();
    if let Some(rest) = t
        .strip_prefix("- ")
        .or_else(|| t.strip_prefix("* "))
        .or_else(|| t.strip_prefix("+ "))
    {
        let rest = rest
            .strip_prefix("[ ] ")
            .or_else(|| rest.strip_prefix("[x] "))
            .unwrap_or(rest);
        return Some((indent, rest.trim().to_string()));
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits <= 3 {
        let rest = &t[digits..];
        if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some((indent, r.trim().to_string()));
        }
    }
    None
}

/// `**Key:** value`, `Key: value`, `Key — value` as `(key, value)`; the key plain, the value
/// plain.
pub fn key_value(item: &str) -> Option<(String, String)> {
    let t = plain_inline(item);
    let (k, v) = t.split_once(':').or_else(|| t.split_once(" — "))?;
    let k = k.trim();
    let v = v.trim();
    if k.is_empty() || k.split_whitespace().count() > 5 || v.starts_with("//") {
        return None;
    }
    Some((k.to_string(), v.to_string()))
}

/// Inline Markdown made plain: `**bold**`, `*em*`, `_em_`, `` `code` ``, `[text](url)` →
/// `text (url)` is not done: a link becomes its text.
pub fn plain_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if c == '['
            && let Some(close) = rest.find("](")
            && let Some(end) = rest[close..].find(')')
        {
            out.push_str(&rest[1..close]);
            rest = &rest[close + end + 1..];
            continue;
        }
        if rest.starts_with("**") || rest.starts_with("__") {
            rest = &rest[2..];
            continue;
        }
        if c == '`' || (c == '*' && !rest[1..].starts_with(' ')) {
            rest = &rest[1..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out.trim().to_string()
}

/// Inline Markdown made plain except bold, which stays as the app's `**bold**`: links become
/// their text, wiki links (`[[key]]`) their key, code marks and single-star emphasis go.
pub fn inline_keep_bold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("[[")
            && let Some(end) = rest.find("]]")
        {
            out.push_str(&rest[2..end]);
            rest = &rest[end + 2..];
            continue;
        }
        if c == '['
            && let Some(close) = rest.find("](")
            && let Some(end) = rest[close..].find(')')
        {
            out.push_str(&rest[1..close]);
            rest = &rest[close + end + 1..];
            continue;
        }
        if rest.starts_with("**") {
            out.push_str("**");
            rest = &rest[2..];
            continue;
        }
        if rest.starts_with("__") {
            out.push_str("**");
            rest = &rest[2..];
            continue;
        }
        if c == '`' || (c == '*' && !rest[1..].starts_with(' ')) {
            rest = &rest[1..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    crate::text::squash(&out)
}

/// The bold runs of a line, in order, as written inside the markers (`**x**`).
pub fn bold_runs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find("**") {
        let after = &rest[a + 2..];
        let Some(b) = after.find("**") else { break };
        let run = after[..b].trim();
        if !run.is_empty() {
            out.push(run.to_string());
        }
        rest = &after[b + 2..];
    }
    out
}

/// A line that starts with a bold run: `(the run, the rest after it)`.
pub fn leading_bold(s: &str) -> Option<(String, String)> {
    let t = s.trim_start();
    let after = t.strip_prefix("**")?;
    let end = after.find("**")?;
    Some((
        after[..end].trim().to_string(),
        after[end + 2..].trim().to_string(),
    ))
}

/// The YAML front matter of a Markdown file (a block between `---` lines at the very top) as
/// `key: value` pairs in order (values as written, quotes kept), and the rest of the file.
/// `None` when there is no front matter.
pub fn front_matter(text: &str) -> (Option<Vec<(String, String)>>, &str) {
    let t = text.trim_start_matches('\u{feff}');
    let mut lines = t.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return (None, t);
    };
    if first.trim_end() != "---" {
        return (None, t);
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut offset = first.len();
    for line in lines {
        offset += line.len();
        let l = line.trim_end();
        if l == "---" || l == "..." {
            return (Some(pairs), t.get(offset..).unwrap_or(""));
        }
        if l.trim().is_empty() || l.trim_start().starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once(':')
            && !k.starts_with(' ')
            && !k.trim().is_empty()
        {
            pairs.push((k.trim().to_string(), v.trim().to_string()));
        } else if let Some(last) = pairs.last_mut() {
            // A continued value (a wrapped line or a block list item).
            let more = l.trim().trim_start_matches("- ");
            if last.1.is_empty() {
                last.1 = more.to_string();
            } else {
                last.1.push_str(", ");
                last.1.push_str(more);
            }
        }
    }
    // No closing line: not front matter.
    (None, t)
}

/// A YAML flow list (`[a, b (c, d), "e"]`) as its items, split on commas outside parentheses
/// and brackets, quotes taken off. `None` when `v` is not a flow list.
pub fn flow_list(v: &str) -> Option<Vec<String>> {
    let t = v.trim();
    let inner = t.strip_prefix('[')?.strip_suffix(']')?;
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in inner.chars() {
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth <= 0 => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    Some(
        out.into_iter()
            .map(|s| s.trim().trim_matches(['"', '\'']).trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
    )
}

/// One list item with the lines that continue it (indented, not a new item) and the items
/// nested under it.
#[derive(Debug, Clone, Default)]
pub struct Item {
    pub text: String,
    pub children: Vec<String>,
}

/// The top-level list items of a section's lines, each with its continuation lines joined
/// and its nested items (any deeper level) listed. Lines outside any list are skipped.
pub fn list_items(lines: &[String]) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let mut base: Option<usize> = None;
    let mut in_child = false;
    for l in lines {
        if l.trim().is_empty() {
            in_child = false;
            continue;
        }
        match list_item(l) {
            Some((indent, t)) if base.is_none_or(|b| indent <= b) => {
                base = Some(indent);
                in_child = false;
                out.push(Item {
                    text: t,
                    children: Vec::new(),
                });
            }
            Some((_, t)) => {
                if let Some(it) = out.last_mut() {
                    it.children.push(t);
                    in_child = true;
                }
            }
            None => {
                let indented = l.starts_with(' ') || l.starts_with('\t');
                match out.last_mut() {
                    Some(it) if indented => {
                        let child = if in_child {
                            it.children.last_mut()
                        } else {
                            None
                        };
                        let target = match child {
                            Some(c) => c,
                            None => &mut it.text,
                        };
                        target.push(' ');
                        target.push_str(l.trim());
                    }
                    // A paragraph after the list ends it.
                    _ => {
                        base = None;
                        in_child = false;
                    }
                }
            }
        }
    }
    out
}

/// The fenced code blocks of a file: `(info string, body)`.
pub fn fenced_blocks(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur: Option<(String, String, String)> = None;
    for line in text.lines() {
        let t = line.trim_start();
        match cur.as_mut() {
            None => {
                if let Some(info) = t.strip_prefix("```").or_else(|| t.strip_prefix("~~~")) {
                    let fence = if t.starts_with("```") { "```" } else { "~~~" };
                    cur = Some((info.trim().to_lowercase(), String::new(), fence.into()));
                }
            }
            Some((info, body, fence)) => {
                if t.starts_with(fence.as_str()) {
                    out.push((std::mem::take(info), std::mem::take(body)));
                    cur = None;
                } else {
                    body.push_str(line);
                    body.push('\n');
                }
            }
        }
    }
    out
}

/// Commands whose argument is kept as plain text.
const KEEP: &[&str] = &[
    "textbf",
    "textit",
    "emph",
    "underline",
    "texttt",
    "textsc",
    "textrm",
    "textsf",
    "mbox",
    "text",
    "hl",
    "uline",
    "textnormal",
    "url",
    "textup",
    "textmd",
    "mathrm",
    "mathbf",
    "bf",
    "it",
    "tt",
    "sc",
    "small",
    "footnotesize",
    "large",
    "Large",
    "normalsize",
];

/// LaTeX-flavoured text made plain: `\textbf{x}` → the app's `**x**`, `\href{url}{text}` →
/// `text`, `\%` `\&` `\$` `\#` `\_` → the character, `--` → `–`, `---` → `—`, `~` (a
/// non-breaking space) → a space, ``` `` ``` and `''` → `"`, `$x$` → `x`, braces dropped, other
/// commands dropped (their braced argument kept): no backslash command survives. The plain
/// words are kept, never added to. This is the one transformation the notes reader makes to
/// what it copies (the "never invents" tests normalise both sides with it).
pub fn plain_latex(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                let Some(&n) = chars.get(i + 1) else {
                    i += 1;
                    continue;
                };
                if matches!(n, '%' | '&' | '$' | '#' | '_' | '{' | '}') {
                    out.push(n);
                    i += 2;
                    continue;
                }
                if n == '\\' {
                    out.push(' ');
                    i += 2;
                    continue;
                }
                if !n.is_ascii_alphabetic() {
                    // `\,` `\ ` `\-` and the like.
                    if n == ' ' || n == ',' {
                        out.push(' ');
                    }
                    i += 2;
                    continue;
                }
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_ascii_alphabetic() {
                    j += 1;
                }
                let name: String = chars[i + 1..j].iter().collect();
                // Bold is kept, as the app's `**bold**`.
                if name == "textbf" && chars.get(j) == Some(&'{') {
                    let end = skip_group(&chars, j);
                    let close = if end > j + 1 && chars.get(end - 1) == Some(&'}') {
                        end - 1
                    } else {
                        end
                    };
                    let inner: String = chars[j + 1..close.max(j + 1)].iter().collect();
                    let inner = plain_latex(&inner);
                    let inner = inner.trim_matches('*').trim();
                    if !inner.is_empty() {
                        out.push_str("**");
                        out.push_str(inner);
                        out.push_str("**");
                    }
                    i = end;
                    continue;
                }
                match name.as_str() {
                    "href" => {
                        // Skip the first group (the address); the second is kept.
                        if chars.get(j) == Some(&'{') {
                            j = skip_group(&chars, j);
                        }
                    }
                    "LaTeX" => out.push_str("LaTeX"),
                    "TeX" => out.push_str("TeX"),
                    "ldots" | "dots" => out.push_str("..."),
                    "textasciitilde" => out.push('~'),
                    "newline" | "quad" | "qquad" | "hfill" | "linebreak" => out.push(' '),
                    "textbullet" | "item" | "noindent" | "vspace" | "hspace" => {
                        if matches!(name.as_str(), "vspace" | "hspace")
                            && chars.get(j) == Some(&'{')
                        {
                            j = skip_group(&chars, j);
                        }
                    }
                    n if KEEP.contains(&n) => {}
                    _ => {}
                }
                // A space after a command word ends it and is not text.
                if chars.get(j) == Some(&' ') && !KEEP.contains(&name.as_str()) && name != "href" {
                    j += 1;
                }
                i = j;
            }
            '{' | '}' | '$' => i += 1,
            '~' => {
                out.push(' ');
                i += 1;
            }
            '-' if chars.get(i + 1) == Some(&'-') => {
                if chars.get(i + 2) == Some(&'-') {
                    out.push('—');
                    i += 3;
                } else {
                    out.push('–');
                    i += 2;
                }
            }
            '`' if chars.get(i + 1) == Some(&'`') => {
                out.push('"');
                i += 2;
            }
            '\'' if chars.get(i + 1) == Some(&'\'') => {
                out.push('"');
                i += 2;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    crate::text::squash(&out)
}

/// The index just past a `{...}` group starting at `at` (nested braces counted).
fn skip_group(chars: &[char], at: usize) -> usize {
    let mut depth = 0i32;
    let mut k = at;
    while k < chars.len() {
        match chars[k] {
            '\\' => k += 1,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return k + 1;
                }
            }
            _ => {}
        }
        k += 1;
    }
    chars.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latex_to_plain() {
        assert_eq!(
            plain_latex(
                r"Cut \textbf{p99 latency} by 40\% with \texttt{Rust} --- see \href{https://x.example}{the write-up}"
            ),
            "Cut **p99 latency** by 40% with Rust — see the write-up"
        );
        assert_eq!(
            plain_latex(r"2019--2021, R\&D, \emph{\textbf{nested}}~ok"),
            "2019–2021, R&D, **nested** ok"
        );
        assert_eq!(
            plain_latex(r"\textbf{Languages:} Rust, Python"),
            "**Languages:** Rust, Python"
        );
        assert_eq!(plain_latex(r"\LaTeX\ résumé $O(n)$"), "LaTeX résumé O(n)");
        assert_eq!(
            plain_latex(r"one \$6 VM, issue \#12, \texttt{rent\_split}, ``fast'' \textbf{x"),
            "one $6 VM, issue #12, rent_split, \"fast\" **x**"
        );
    }

    /// Round 5 correction: no backslash command survives the conversion.
    #[test]
    fn no_latex_command_survives() {
        for s in [
            r"\textbf{a} \unknown{b} \foo c \\ d \, e \textbf{\emph{f}} \href{u}{g} \vspace{2pt}",
            r"\textbf{unclosed",
            r"trailing \",
            r"\item x \newline y \ldots",
        ] {
            let p = plain_latex(s);
            assert!(
                !p.chars()
                    .zip(p.chars().skip(1))
                    .any(|(a, b)| a == '\\' && b.is_ascii_alphabetic()),
                "{s:?} -> {p:?}"
            );
        }
    }

    #[test]
    fn front_matter_flow_lists_and_items() {
        let (fm, body) = front_matter(
            "---\nrole: Builder\ntech: [Next.js 15, Supabase (Postgres, auth), \"Prisma 5\"]\n---\n# x\n",
        );
        let fm = fm.unwrap();
        assert_eq!(fm[0], ("role".into(), "Builder".into()));
        assert_eq!(
            flow_list(&fm[1].1).unwrap(),
            vec!["Next.js 15", "Supabase (Postgres, auth)", "Prisma 5"]
        );
        assert_eq!(body, "# x\n");
        assert!(front_matter("# no front matter\n---\n").0.is_none());
        let lines: Vec<String> = "- one\n  continued\n  - child\n- two\n\npara"
            .lines()
            .map(str::to_string)
            .collect();
        let items = list_items(&lines);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].text, "one continued");
        assert_eq!(items[0].children, vec!["child"]);
        assert_eq!(bold_runs("a **b** c **d e**"), vec!["b", "d e"]);
        assert_eq!(
            leading_bold("**No.** Nothing signed."),
            Some(("No.".into(), "Nothing signed.".into()))
        );
        assert_eq!(
            inline_keep_bold("see [[bank]] and [x](http://u) **b** `c`"),
            "see bank and x **b** c"
        );
    }

    #[test]
    fn markdown_bits() {
        assert_eq!(
            list_item("  - **Email:** a@b.example"),
            Some((2, "**Email:** a@b.example".into()))
        );
        assert_eq!(list_item("2. Remote"), Some((0, "Remote".into())));
        assert_eq!(list_item("2021 was"), None);
        assert_eq!(
            key_value("**Email:** a@b.example"),
            Some(("Email".into(), "a@b.example".into()))
        );
        assert_eq!(key_value("https://x.example"), None);
        assert_eq!(
            plain_inline("[Tidewatch](https://t.example) is *new*"),
            "Tidewatch is new"
        );
        let s = sections("intro\n# A\nx\n```\n# not a heading\n```\n## B\ny");
        assert_eq!(s.len(), 3);
        assert_eq!(s[2].title, "B");
        let f = fenced_blocks("a\n```json\n{\"x\": 1}\n```\nb");
        assert_eq!(f, vec![("json".to_string(), "{\"x\": 1}\n".to_string())]);
    }
}
