//! Round 5: the user's changes to the engine's own word tables (Settings, `RULES`), as the
//! engine reads them. The built-in tables stay where they were (`lexicon::SPELLINGS`,
//! `lexicon::TOPICS`, `text::AliasTable::builtin`, `facts::seniority_of`'s level words); this
//! module holds only the differences the user made and is consulted wherever those tables are
//! read:
//!
//! - **level words** (`RuleSet::level_words`): a removed word no longer names a level in a
//!   title, an added one names its level (the most specific level in a title still wins);
//! - **aliases** (`RuleSet::aliases`): an added `alias -> skill` is another spelling of that
//!   skill both ways (`AliasTable::builtin`, a posting's keywords, a term's category), a
//!   removed built-in one is not;
//! - **topics** (`RuleSet::topics`): an added word is a topic (ranks bullets, never a skill), a
//!   removed built-in one is not.
//!
//! The host installs the tables in force with [`install`] when it starts and on every rules
//! change; a test changes them for its own thread only with [`with`]. [`signature`] is part of
//! the ranking signature and of the facts hash, so a change re-ranks and re-derives once. With
//! no changes, everything reads exactly as before (and hashes as before).

use std::cell::RefCell;
use std::sync::{Arc, RwLock};

use crate::types::{RuleSet, Seniority};

/// The user's differences to the engine's word tables, normalised (lower case, trimmed).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EngineTables {
    /// Added level words: the word's tokens (lower case) and its level.
    pub level_add: Vec<(Vec<String>, Seniority)>,
    /// Removed built-in level words (lower case, as the RULES page lists them).
    pub level_remove: Vec<String>,
    /// Added `alias -> skill` pairs, as written.
    pub alias_add: Vec<(String, String)>,
    /// Removed built-in `alias -> skill` pairs (lower case).
    pub alias_remove: Vec<(String, String)>,
    /// Added topics (lower case).
    pub topic_add: Vec<String>,
    /// Removed built-in topics (lower case).
    pub topic_remove: Vec<String>,
}

fn low(s: &str) -> String {
    s.trim().to_lowercase()
}

/// A level word's tokens, split as a title is (`co-op` -> `co`, `op`).
pub(crate) fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

impl EngineTables {
    /// The engine's part of a stored rule set (the other tables are the readers').
    pub fn from_rules(set: &RuleSet) -> EngineTables {
        let mut t = EngineTables::default();
        for l in &set.level_words.add {
            let toks = tokens(&l.word);
            if !toks.is_empty() {
                t.level_add.push((toks, l.level));
            }
        }
        t.level_remove = set
            .level_words
            .remove
            .iter()
            .map(|l| low(&l.word))
            .filter(|w| !w.is_empty())
            .collect();
        t.alias_add = set
            .aliases
            .add
            .iter()
            .filter(|a| !a.alias.trim().is_empty() && !a.skill.trim().is_empty())
            .map(|a| (a.alias.trim().to_string(), a.skill.trim().to_string()))
            .collect();
        t.alias_remove = set
            .aliases
            .remove
            .iter()
            .map(|a| (low(&a.alias), low(&a.skill)))
            .collect();
        t.topic_add = set
            .topics
            .add
            .iter()
            .map(|w| low(w))
            .filter(|w| !w.is_empty())
            .collect();
        t.topic_remove = set.topics.remove.iter().map(|w| low(w)).collect();
        t
    }

    /// No difference to any table.
    pub fn is_empty(&self) -> bool {
        self == &EngineTables::default()
    }

    /// A built-in level word the user removed (`co-op`, `vice president`, `III`).
    pub fn level_removed(&self, word: &str) -> bool {
        let w = low(word);
        self.level_remove.contains(&w)
    }

    /// The levels the user's added words name in `title_tokens` (lower case).
    pub fn level_hits(&self, title_tokens: &[String]) -> Vec<Seniority> {
        self.level_add
            .iter()
            .filter(|(toks, _)| {
                title_tokens
                    .windows(toks.len())
                    .any(|w| w.iter().zip(toks).all(|(a, b)| a == b))
            })
            .map(|(_, l)| *l)
            .collect()
    }

    /// A built-in alias pair the user removed.
    pub fn alias_removed(&self, alias: &str, skill: &str) -> bool {
        let (a, s) = (low(alias), low(skill));
        self.alias_remove.iter().any(|(x, y)| *x == a && *y == s)
    }

    /// A built-in topic the user removed.
    pub fn topic_removed(&self, topic: &str) -> bool {
        let t = low(topic);
        self.topic_remove.contains(&t)
    }

    /// A topic the user added.
    pub fn topic_added(&self, topic: &str) -> bool {
        let t = low(topic);
        self.topic_add.contains(&t)
    }

    /// SHA-256 (hex) over the differences.
    fn hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let input = format!("{self:?}");
        hex::encode(Sha256::digest(input.as_bytes()))
    }
}

/// The process's tables in force (the host's), `None`: the built-in tables only.
static GLOBAL: RwLock<Option<Arc<EngineTables>>> = RwLock::new(None);

thread_local! {
    /// A test's own tables for its thread ([`with`]); `Some(None)`: the built-in tables.
    static LOCAL: RefCell<Option<Option<Arc<EngineTables>>>> = const { RefCell::new(None) };
}

/// Install the tables in force for the whole process (the host: at start and on every rules
/// change). Empty differences install nothing (the built-in tables).
pub fn install(tables: EngineTables) {
    let next = (!tables.is_empty()).then(|| Arc::new(tables));
    if let Ok(mut g) = GLOBAL.write() {
        *g = next;
    }
}

/// Run `f` with `tables` in force on this thread only (tests), whatever the process holds.
pub fn with<R>(tables: EngineTables, f: impl FnOnce() -> R) -> R {
    let next = (!tables.is_empty()).then(|| Arc::new(tables));
    let before = LOCAL.with(|l| l.replace(Some(next)));
    struct Restore(Option<Option<Arc<EngineTables>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let b = self.0.take();
            LOCAL.with(|l| *l.borrow_mut() = b);
        }
    }
    let _restore = Restore(before);
    f()
}

/// The tables in force here: this thread's own ([`with`]), else the process's.
pub fn current() -> Option<Arc<EngineTables>> {
    if let Some(local) = LOCAL.with(|l| l.borrow().clone()) {
        return local;
    }
    GLOBAL.read().ok().and_then(|g| g.clone())
}

/// A short fingerprint of the tables in force, `None` with none: part of the ranking
/// signature and of the facts hash, so a change rescores and re-derives once and no change
/// leaves every stored signature as it was.
pub fn signature() -> Option<String> {
    current().map(|t| t.hash()[..16].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AliasRule, LevelWord, TableEdits};

    #[test]
    fn from_rules_normalises_and_with_is_per_thread() {
        let set = RuleSet {
            level_words: TableEdits {
                add: vec![LevelWord {
                    word: "Team Lead".into(),
                    level: Seniority::Senior,
                }],
                remove: vec![LevelWord {
                    word: "Lead".into(),
                    level: Seniority::Staff,
                }],
            },
            aliases: TableEdits {
                add: vec![AliasRule {
                    alias: "Pg".into(),
                    skill: "PostgreSQL".into(),
                }],
                remove: vec![],
            },
            ..RuleSet::default()
        };
        let t = EngineTables::from_rules(&set);
        assert!(t.level_removed("lead") && !t.level_removed("senior"));
        assert_eq!(
            t.level_hits(&tokens("Team Lead, Payments")),
            vec![Seniority::Senior]
        );
        assert!(EngineTables::from_rules(&RuleSet::default()).is_empty());
        assert!(current().is_none() || signature().is_some());
        let inside = with(t.clone(), signature);
        assert!(inside.is_some());
        let other = std::thread::spawn(|| LOCAL.with(|l| l.borrow().is_none()))
            .join()
            .unwrap();
        assert!(other, "another thread never sees this thread's tables");
    }
}
