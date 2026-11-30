//! Text matching shared by ranking, tailoring and PDF checks. Same definitions as the skill's
//! `jd-match.mjs` (`norm`, `hits`, `covered`, the variant table) so counts agree with it.
//!
//! Implemented now (foundation). Owner of the engine (nv-core) may extend `AliasTable`, but the
//! three functions' behaviour is fixed by the skill.

use std::collections::BTreeMap;

use crate::types::{AliasTable, Skill};

/// Lower case, curly single quotes to `'`, runs of whitespace to one space (not trimmed).
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !in_space {
                out.push(' ');
                in_space = true;
            }
            continue;
        }
        in_space = false;
        match ch {
            '\u{2019}' | '\u{2018}' => out.push('\''),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

fn is_word(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit()
}

/// `trigger` occurs in `text` at word-ish boundaries, optionally followed by a plural `s`, so
/// "render" does not hit "surrender". Case-insensitive.
/// Regex form: `(^|[^a-z0-9])<trigger>s?($|[^a-z0-9])`.
pub fn hits(text: &str, trigger: &str) -> bool {
    hits_lower(&lower(text), trigger)
}

/// `text` in lower case, borrowed when it already is (no copy of a long posting per call).
pub(crate) fn lower(text: &str) -> std::borrow::Cow<'_, str> {
    let already = if text.is_ascii() {
        !text.bytes().any(|b| b.is_ascii_uppercase())
    } else {
        text.chars().all(|c| {
            let mut l = c.to_lowercase();
            l.next() == Some(c) && l.next().is_none()
        })
    };
    if already {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned(text.to_lowercase())
    }
}

/// [`hits`] on a `text` the caller already lower-cased (round 4 correction: the posting
/// parser and the catalog's scorer test hundreds of terms against one long text).
pub(crate) fn hits_lower(text: &str, trigger: &str) -> bool {
    let t = trigger.trim().to_lowercase();
    if t.is_empty() {
        return false;
    }
    let hay = text.as_bytes();
    let needle = t.as_bytes();
    let boundary_at = |i: usize| i >= hay.len() || !is_word(hay[i]);
    let mut from = 0;
    while let Some(off) = text.get(from..).and_then(|rest| rest.find(t.as_str())) {
        let start = from + off;
        let end = start + needle.len();
        let before_ok = start == 0 || !is_word(hay[start - 1]);
        let after_ok = boundary_at(end) || (hay.get(end) == Some(&b's') && boundary_at(end + 1));
        if before_ok && after_ok {
            return true;
        }
        // Advance by one char (keep UTF-8 boundaries).
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The runs of ASCII letters and digits of one text and where each starts, for testing many
/// terms against the same long text (round 4 correction, item 4: the posting parser tests every
/// vocabulary term against every posting). [`WordIndex::find`] gives what `hits` (on a
/// lower-cased text) and `jd::hits_exact` (on the text as written) give, without scanning the
/// text once per term.
pub(crate) struct WordIndex<'a> {
    text: &'a str,
    runs: std::collections::HashMap<&'a str, Vec<usize>>,
}

fn alnum(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

impl<'a> WordIndex<'a> {
    pub(crate) fn new(text: &'a str) -> WordIndex<'a> {
        let hay = text.as_bytes();
        let mut runs: std::collections::HashMap<&'a str, Vec<usize>> =
            std::collections::HashMap::new();
        let mut i = 0;
        while i < hay.len() {
            if alnum(hay[i]) {
                let start = i;
                while i < hay.len() && alnum(hay[i]) {
                    i += 1;
                }
                // ASCII bytes only, so these are char boundaries.
                if let Some(run) = text.get(start..i) {
                    runs.entry(run).or_default().push(start);
                }
            } else {
                i += 1;
            }
        }
        WordIndex { text, runs }
    }

    fn after_ok(&self, end: usize) -> bool {
        let hay = self.text.as_bytes();
        let boundary = |i: usize| i >= hay.len() || !alnum(hay[i]);
        boundary(end) || (hay.get(end) == Some(&b's') && boundary(end + 1))
    }

    /// `needle` occurs byte for byte, starting at the start of a run and ending at a boundary
    /// (a plural `s` allowed after it): `hits` on a lower-cased text and needle, or
    /// `hits_exact` on the text as written.
    pub(crate) fn contains(&self, needle: &str) -> bool {
        let n = needle.trim();
        let nb = n.as_bytes();
        if nb.is_empty() {
            return false;
        }
        if !n.is_ascii() || !alnum(nb[0]) {
            // Not indexable: the plain scan (same boundaries).
            return scan(self.text, n);
        }
        let k = nb.iter().position(|b| !alnum(*b)).unwrap_or(nb.len());
        let Some(first) = n.get(..k) else {
            return false;
        };
        if k == nb.len() {
            return self.runs.contains_key(first)
                || self.runs.contains_key(format!("{first}s").as_str());
        }
        self.runs.get(first).is_some_and(|starts| {
            starts
                .iter()
                .any(|&s| self.text.as_bytes()[s..].starts_with(nb) && self.after_ok(s + nb.len()))
        })
    }
}

/// `needle` in `text` byte for byte at ASCII letter-or-digit boundaries, a plural `s` allowed
/// after (the shared rule of `hits` and `jd::hits_exact`).
fn scan(text: &str, needle: &str) -> bool {
    let hay = text.as_bytes();
    let boundary = |i: usize| i >= hay.len() || !alnum(hay[i]);
    let mut from = 0;
    while let Some(off) = text.get(from..).and_then(|rest| rest.find(needle)) {
        let start = from + off;
        let end = start + needle.len();
        let before_ok = start == 0 || !alnum(hay[start - 1]);
        let after_ok = boundary(end) || (hay.get(end) == Some(&b's') && boundary(end + 1));
        if before_ok && after_ok {
            return true;
        }
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// `keyword` counts as present in `text`: a direct hit, a singular form of a plural keyword
/// (`APIs` -> `API`), or any accepted spelling from `aliases`.
pub fn covered(keyword: &str, text: &str, aliases: &AliasTable) -> bool {
    let k = keyword.to_lowercase();
    let text = lower(text);
    if hits_lower(&text, &k) {
        return true;
    }
    if k.chars().count() > 3 && k.ends_with('s') && hits_lower(&text, &k[..k.len() - 1]) {
        return true;
    }
    aliases.variants_of(&k).iter().any(|v| hits_lower(&text, v))
}

impl AliasTable {
    /// The `jd-match.mjs` variant table. Round 4 (`nostavio-port-fixes.md` §3.1): every pair
    /// maps both ways (`Postgres`/`PostgreSQL`, `JS`/`JavaScript`, `ML`/`machine learning`,
    /// `LLM`/`large language model`), plus the language-model spellings the port test missed.
    pub fn builtin() -> AliasTable {
        let pairs: &[(&str, &[&str])] = &[
            ("postgresql", &["postgres"]),
            ("postgres", &["postgresql"]),
            ("javascript", &["js"]),
            ("js", &["javascript"]),
            ("typescript", &["ts"]),
            ("ts", &["typescript"]),
            ("next.js", &["nextjs", "next js"]),
            ("nextjs", &["next.js", "next js"]),
            ("node.js", &["nodejs", "node"]),
            ("nodejs", &["node.js"]),
            ("react native", &["react-native"]),
            ("react-native", &["react native"]),
            ("ci/cd", &["ci cd", "cicd"]),
            ("cicd", &["ci/cd", "ci cd"]),
            ("rest apis", &["rest api", "rest"]),
            ("rest api", &["rest apis", "rest"]),
            ("rest", &["rest apis", "rest api"]),
            ("kubernetes", &["k8s"]),
            ("k8s", &["kubernetes"]),
            ("go", &["golang"]),
            ("golang", &["go"]),
            ("ml", &["machine learning"]),
            ("machine learning", &["ml"]),
            (
                "llm",
                &["large language model", "large language models", "llms"],
            ),
            (
                "llms",
                &["llm", "large language model", "large language models"],
            ),
            ("large language model", &["llm", "llms"]),
            ("large language models", &["llm", "llms"]),
            (
                "rag",
                &[
                    "retrieval-augmented generation",
                    "retrieval augmented generation",
                ],
            ),
            ("retrieval-augmented generation", &["rag"]),
            ("retrieval augmented generation", &["rag"]),
            (
                "vector databases",
                &["vector database", "vector store", "vector stores"],
            ),
            ("vector database", &["vector databases", "vector store"]),
            ("vector store", &["vector databases", "vector database"]),
            ("fine-tuning", &["fine tuning", "finetuning"]),
            ("fine tuning", &["fine-tuning", "finetuning"]),
            ("finetuning", &["fine-tuning", "fine tuning"]),
            ("embeddings", &["embedding models", "embedding"]),
            ("embedding models", &["embeddings"]),
        ];
        let mut variants = pairs
            .iter()
            .map(|(k, vs)| (k.to_string(), vs.iter().map(|v| v.to_string()).collect()))
            .collect::<BTreeMap<String, Vec<String>>>();
        // Round 5: the user's aliases (Settings, `RULES`): a removed pair is no longer the same
        // skill either way, an added one is, both ways.
        if let Some(t) = crate::tables::current() {
            for (a, s) in &t.alias_remove {
                if let Some(v) = variants.get_mut(a) {
                    v.retain(|x| x != s);
                }
                if let Some(v) = variants.get_mut(s) {
                    v.retain(|x| x != a);
                }
            }
            for (a, s) in &t.alias_add {
                let (a, s) = (a.to_lowercase(), s.to_lowercase());
                if a == s {
                    continue;
                }
                for (k, v) in [(&a, &s), (&s, &a)] {
                    let e = variants.entry(k.clone()).or_default();
                    if !e.contains(v) {
                        e.push(v.clone());
                    }
                }
            }
        }
        AliasTable { variants }
    }

    /// The builtin table plus every confirmed skill's spellings, each pointing at the others.
    pub fn with_skills(skills: &[Skill]) -> AliasTable {
        let mut table = AliasTable::builtin();
        for s in skills.iter().filter(|s| s.confirmed) {
            let mut names: Vec<String> = std::iter::once(&s.name)
                .chain(s.aliases.iter())
                .map(|n| n.to_lowercase())
                .collect();
            names.dedup();
            for n in &names {
                let entry = table.variants.entry(n.clone()).or_default();
                for other in names.iter().filter(|o| *o != n) {
                    if !entry.contains(other) {
                        entry.push(other.clone());
                    }
                }
            }
        }
        table
    }

    /// Other spellings of `keyword` (lower case). Empty when none.
    pub fn variants_of(&self, keyword: &str) -> &[String] {
        self.variants
            .get(&keyword.to_lowercase())
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// `a` and `b` are the same skill (equal ignoring case, or listed as variants).
    pub fn same(&self, a: &str, b: &str) -> bool {
        let (a, b) = (a.to_lowercase(), b.to_lowercase());
        a == b || self.variants_of(&a).contains(&b)
    }
}

/// English function words: say nothing about what a sentence or a name is about. Lower case.
/// Used to compare two bullets' wording (`tailor::near_duplicate`) and to tell a skill name
/// from a phrase (`skills::skill_shaped`).
#[rustfmt::skip]
pub const FUNCTION_WORDS: &[&str] = &[
    "a", "an", "and", "the", "of", "for", "in", "at", "to", "with", "on", "or", "by", "from",
    "into", "onto", "as", "is", "are", "was", "were", "be", "been", "that", "this", "these",
    "those", "it", "its", "so", "than", "then", "each", "every", "per", "via", "over", "under",
    "across", "their", "our", "my", "we", "i", "which", "who", "while", "when", "before",
    "after", "up", "out", "all", "both", "using", "used", "plus", "also", "but", "not", "no",
    "any", "some", "such", "about", "between", "through", "within", "without", "etc",
];

/// The content words of `s`, in order: lower case, bold markers and punctuation removed (a
/// word's letters and digits kept together: `Next.js` is `nextjs`), [`FUNCTION_WORDS`] left
/// out.
pub fn content_tokens(s: &str) -> Vec<String> {
    s.replace("**", "")
        .to_lowercase()
        .split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
        })
        .filter(|w| !w.is_empty() && !FUNCTION_WORDS.contains(&w.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_tokens_drop_bold_punctuation_and_function_words() {
        assert_eq!(
            content_tokens(
                "Built a **full-stack** AI platform on Next.js, TypeScript and the web."
            ),
            [
                "built",
                "fullstack",
                "ai",
                "platform",
                "nextjs",
                "typescript",
                "web"
            ]
        );
        assert!(content_tokens("— and the —").is_empty());
    }
    use crate::types::{SkillCategory, SkillSource};

    #[test]
    fn norm_matches_jd_match() {
        assert_eq!(norm("It\u{2019}s  A\n\tTest"), "it's a test");
    }

    #[test]
    fn hits_respects_boundaries_and_plurals() {
        assert!(hits("we render pages", "render"));
        assert!(!hits("we surrender", "render"));
        assert!(hits("Strong APIs and React", "api"));
        assert!(hits("next.js, typescript", "Next.js"));
        assert!(!hits("reactive", "react"));
        assert!(hits("c++ and rust", "c++"));
        assert!(!hits("anything", ""));
    }

    #[test]
    fn covered_uses_variants_and_singulars() {
        let a = AliasTable::builtin();
        assert!(covered("PostgreSQL", "postgres in production", &a));
        assert!(covered("REST APIs", "a rest api", &a));
        assert!(covered("Kubernetes", "k8s clusters", &a));
        assert!(!covered("Go", "google", &a));
    }

    #[test]
    fn confirmed_skill_aliases_join_the_table() {
        let s = Skill {
            id: "tokio".into(),
            name: "Tokio".into(),
            aliases: vec!["tokio-rs".into()],
            category: SkillCategory::FrameworksLibraries,
            sources: vec![SkillSource::User],
            confirmed: true,
        };
        let a = AliasTable::with_skills(&[s]);
        assert!(covered("Tokio", "built on tokio-rs", &a));
        assert!(a.same("TOKIO", "tokio-rs"));
    }
}
