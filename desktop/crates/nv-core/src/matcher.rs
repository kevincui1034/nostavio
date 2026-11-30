//! Deterministic matcher (port of `match.ts`, itself a port of the skill's `jd-match.mjs`).
//! `match_themes` scores a posting against bank themes by trigger hits; `coverage` reports which
//! keywords a text contains.
//!
//! Same definitions as the script (`norm`, `hits`, `covered`, the variant table, the keyword
//! rule), so counts agree with the skill.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::text::{covered, hits, norm};
use crate::types::{AliasTable, Bank, Coverage, Target};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeMatch {
    pub id: String,
    /// Triggers that hit.
    pub hits: Vec<String>,
    pub anchor: String,
    pub projects: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulletMatch {
    pub id: String,
    pub project: String,
    /// Matched theme ids only.
    pub themes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchResult {
    /// Most hits first.
    pub themes: Vec<ThemeMatch>,
    pub bullets: Vec<BulletMatch>,
    /// Cover point ids.
    pub cover: Vec<String>,
    /// Category label -> items, from matched themes' skills.
    pub skills: BTreeMap<String, Vec<String>>,
}

/// Score a posting text against the bank's themes.
pub fn match_themes(bank: &Bank, jd_text: &str) -> MatchResult {
    let jd = norm(jd_text);
    let mut themes: Vec<ThemeMatch> = bank
        .themes
        .iter()
        .filter_map(|t| {
            let matched: Vec<String> = t
                .triggers
                .iter()
                .filter(|tr| hits(&jd, tr))
                .cloned()
                .collect();
            (!matched.is_empty()).then(|| ThemeMatch {
                id: t.id.clone(),
                hits: matched,
                anchor: t.anchor.clone(),
                projects: t.projects.clone(),
            })
        })
        .collect();
    // Stable: equal counts keep bank order, as `Array.prototype.sort` does.
    themes.sort_by_key(|t| std::cmp::Reverse(t.hits.len()));
    let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
    let is_matched = |id: &String| ids.contains(&id.as_str());
    let bullets = bank
        .bullets
        .iter()
        .filter(|b| b.themes.iter().any(is_matched))
        .map(|b| BulletMatch {
            id: b.id.clone(),
            project: b.project.clone(),
            themes: b.themes.iter().filter(|t| is_matched(t)).cloned().collect(),
        })
        .collect();
    let cover = bank
        .cover
        .iter()
        .filter(|c| c.themes.iter().any(is_matched))
        .map(|c| c.id.clone())
        .collect();
    let mut skills: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in &themes {
        if let Some(frag) = bank.skills.get(&t.id) {
            for (cat, items) in frag {
                let list = skills.entry(cat.clone()).or_default();
                for i in items {
                    if !list.contains(i) {
                        list.push(i.clone());
                    }
                }
            }
        }
    }
    MatchResult {
        themes,
        bullets,
        cover,
        skills,
    }
}

/// Keywords a target asks for, de-duplicated case-insensitively in first-seen order, under the
/// built-in vocabulary alone (no user skills, no extra or ignored words):
/// [`crate::skills::posting_keywords`] with the default rules. Round 4 (§3.1): the `jd-match.mjs`
/// rule that promoted capitalised words from requirement prose is gone; a keyword comes from
/// the vocabulary, the user's skills or the user's extra words only.
pub fn target_keywords(t: &Target) -> Vec<String> {
    crate::skills::posting_keywords(t, &crate::skills::KeywordRules::default())
}

/// Which `keywords` occur in `text` (bold markers ignored). `pct` is rounded; 0 when no keywords.
pub fn coverage(keywords: &[String], text: &str, aliases: &AliasTable) -> Coverage {
    let text = norm(&text.replace("**", " "));
    if keywords.is_empty() {
        return Coverage::default();
    }
    let (yes, no): (Vec<&String>, Vec<&String>) =
        keywords.iter().partition(|k| covered(k, &text, aliases));
    let pct = ((100 * yes.len()) as f64 / keywords.len() as f64).round() as u8;
    Coverage {
        pct,
        covered: yes.into_iter().cloned().collect(),
        missing: no.into_iter().cloned().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_counts() {
        let kws: Vec<String> = ["Rust", "PostgreSQL", "Kafka"].map(String::from).to_vec();
        let c = coverage(
            &kws,
            "Built in **Rust** on postgres",
            &AliasTable::builtin(),
        );
        assert_eq!(c.covered, vec!["Rust", "PostgreSQL"]);
        assert_eq!(c.missing, vec!["Kafka"]);
        assert_eq!(c.pct, 67);
        assert_eq!(c.label(), "2 OF 3 KEYWORDS");
    }

    #[test]
    fn capitals_and_list_places_never_make_a_keyword() {
        // Round 4 replaces the `jd-match.mjs` token rule: only vocabulary terms count.
        let t = crate::jd::parse_posting(
            "Requirements\n- Strong Go or Rust, plus Envoy. Kubernetes on AWS.\n- Own our GitHub Actions and CI/CD setup\n- Mentored by Ada Byron and Grace Halley\n",
            &crate::jd::ParseHints::default(),
        );
        let kws = target_keywords(&t);
        for k in [
            "Go",
            "Rust",
            "Envoy",
            "Kubernetes",
            "AWS",
            "GitHub Actions",
            "CI/CD",
        ] {
            assert!(kws.iter().any(|x| x == k), "{k} in {kws:?}");
        }
        for not in [
            "Strong", "Own", "Actions", "Ada", "Byron", "Grace", "Halley", "Mentored",
        ] {
            assert!(!kws.iter().any(|x| x == not), "{not} in {kws:?}");
        }
    }
}
