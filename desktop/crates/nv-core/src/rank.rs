//! Ranking (port of `src/lib/jobs/rank.ts` and `rank.test.ts`): hard rules first, then a score
//! mapped to a 1 to 4 fit with up to three short reasons. Keywords come from the user's real
//! confirmed skills, not the fixed vocabulary. No 30-result cap: the host paginates.
//!
//! Round 4 (`nostavio-port-fixes.md` §3.2, §3.3): plain rules with defaults, the user's to
//! change in Settings (`MatchRules`), no AI.
//!
//! - **Parts and weights.** title, skills, mode, location, level, freshness and base, weighted by
//!   `MatchRules::weights` scaled to sum to 100 (defaults 40, 20, 10, 10, 10, 5, 5). The
//!   breakdown ([`breakdown_with`]) is the same list with the same numbers: every part's `max`
//!   is its scaled weight, and the parts plus `base` sum to `total`, the score.
//! - **Skills part.** `weight x (required skills the user has / required skills)`; when the
//!   posting states no required skills, the preferred ones; when it states none, half marks.
//!   Preferred skills add up to a tenth of the part on top (never past the weight). What counts
//!   as a skill is `skills::posting_keywords`' rule (§3.1).
//! - **Level part.** Full marks at a level the user wants (`experience::wanted_levels`), half
//!   one level away, nothing beyond; half when the posting's level is not stated; full when no
//!   wanted level is known.
//! - **Rule-outs** (kept in the catalog with a note, dropped by [`rank`]): work mode,
//!   sponsorship, salary (as before), then `In <country>, where you are not authorised`
//!   (`rule_out_other_countries`), `Asks N+ years` (`experience_gap_years`) and
//!   `<Level> role, above your level` (`rule_out_levels`).
//!
//! Every posting comes from an ATS board, so every one is direct-apply: `base` is given to every
//! posting (and "Direct apply" is not a reason, since it no longer tells postings apart).
//!
//! Round 3 (§4.2): one scorer serves the catalog ([`score_all_with`]: hard-rule rows kept with a
//! note, duplicates pointing at their best copy) and [`rank_with`] (the roles list: hard-rule
//! rows and duplicates dropped). The functions without `_with` take the default rules and no
//! known experience. `tests/catalog_golden.rs` pins every demo and fixture posting's score, fit
//! and reasons (regenerated on purpose in round 4).

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::experience::{effective_years, rung, wanted_levels};
use crate::jd::{comp_from_text, guess_comp, mode_from_description, mode_from_words, re};
use crate::skills::{AskedSkill, KeywordRules, id_of, posting_skills};
use crate::types::{
    Comp, JobFacts, MatchBreakdown, MatchPart, MatchRules, Posting, PostingFlag, PostingKey,
    Preferences, RankedPosting, ScoreWeights, Seniority, Skill, SkillOverlap, Timestamp, WorkMode,
};

/// Why a posting fails the preferences. Moved to `types` (it crosses the wire on `JobCard`);
/// re-exported here so callers compile unchanged.
pub use crate::types::HardRule;

/// The scorer's version, part of `rank_sig`: bump it when a weight or a rule changes, so every
/// stored score is recomputed. 2: round 4 (weights, level part, skills by required coverage,
/// three new rule-outs, the keyword rule). 3: round 4 correction (a required keyword that is
/// whole words inside a multi-word skill of the user's is held, `skills::whole_words_in`).
/// A host that starts on a catalog scored under another version re-ranks it at start.
pub const SCORER_VERSION: u32 = 3;

static DEFAULT_RULES: LazyLock<MatchRules> = LazyLock::new(MatchRules::default);

/// Everything the scorer reads besides the posting (round 4).
#[derive(Debug, Clone, Copy)]
pub struct MatchContext<'a> {
    pub prefs: &'a Preferences,
    /// The user's skills (only confirmed ones count).
    pub skills: &'a [Skill],
    pub rules: &'a MatchRules,
    /// The user's years of experience from the bank (`experience::years_of_experience`);
    /// `None` when not known.
    pub years: Option<f64>,
}

impl<'a> MatchContext<'a> {
    pub fn new(
        prefs: &'a Preferences,
        skills: &'a [Skill],
        rules: &'a MatchRules,
        years: Option<f64>,
    ) -> MatchContext<'a> {
        MatchContext {
            prefs,
            skills,
            rules,
            years,
        }
    }

    /// The default rules and no known experience (what the functions without `_with` use).
    pub fn defaults(prefs: &'a Preferences, skills: &'a [Skill]) -> MatchContext<'a> {
        MatchContext::new(prefs, skills, &DEFAULT_RULES, None)
    }

    /// The levels the user wants (their choice, else inferred from the years).
    pub fn wanted(&self) -> Vec<Seniority> {
        wanted_levels(self.prefs, self.years)
    }
}

/// The weights scaled to sum to 100, in [`ScoreWeights::parts`] order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weights {
    pub title: f64,
    pub skills: f64,
    pub mode: f64,
    pub location: f64,
    pub level: f64,
    pub freshness: f64,
    pub base: f64,
}

/// `w` scaled so the parts sum to 100. All zero: the defaults.
pub fn normalised(w: &ScoreWeights) -> Weights {
    let w = if w.parts().iter().all(|(_, v)| *v == 0) {
        ScoreWeights::default()
    } else {
        *w
    };
    let sum: f64 = w.parts().iter().map(|(_, v)| f64::from(*v)).sum();
    let k = |v: u8| f64::from(v) * 100.0 / sum;
    Weights {
        title: k(w.title),
        skills: k(w.skills),
        mode: k(w.mode),
        location: k(w.location),
        level: k(w.level),
        freshness: k(w.freshness),
        base: k(w.base),
    }
}

/// One posting to score, with its derived facts.
#[derive(Debug, Clone, Copy)]
pub struct ScoreInput<'a> {
    pub posting: &'a Posting,
    pub facts: &'a JobFacts,
}

/// One posting's score as the catalog stores it (`Store::set_scores`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobScore {
    pub key: PostingKey,
    /// 1 to 4.
    pub fit: u8,
    pub score: f64,
    /// At most 3 short phrases.
    pub reasons: Vec<String>,
    pub breakdown: MatchBreakdown,
    pub overlap: SkillOverlap,
    /// Kept with the rule and a note, never dropped.
    pub hard_rule: Option<HardRule>,
    pub hard_note: String,
    /// The best-scored posting with the same normalized role, company and location.
    pub dup_of: Option<PostingKey>,
}

/// Everything one scoring pass over a posting yields.
struct Assessed {
    breakdown: MatchBreakdown,
    reasons: Vec<String>,
    overlap: SkillOverlap,
    flags: Vec<PostingFlag>,
    age_secs: Option<i64>,
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn part(points: f64, max: f64, note: impl Into<String>) -> MatchPart {
    MatchPart {
        points: round2(points),
        max: round2(max),
        note: note.into(),
    }
}

fn fit_of(total: f64) -> u8 {
    if total >= 75.0 {
        4
    } else if total >= 55.0 {
        3
    } else if total >= 35.0 {
        2
    } else {
        1
    }
}

/// `senior` -> `Senior`.
fn capitalized(w: &str) -> String {
    let mut c = w.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The level a posting is written for: its title's level word, else the years it asks
/// (`facts::seniority_of`). Read from the posting itself, never from stored facts.
pub fn posting_level(p: &Posting) -> Option<Seniority> {
    crate::facts::seniority_of(&p.role, crate::facts::years_of(&p.description).0)
}

/// What the scorer reads from a posting's text, read once per posting (round 4 correction,
/// item 4): the parsed posting, the years it asks for, its level.
struct Read<'t> {
    target: &'t crate::types::Target,
    asks: Option<u8>,
    level: Option<Seniority>,
}

impl<'t> Read<'t> {
    fn new(p: &Posting, target: &'t crate::types::Target) -> Read<'t> {
        let asks = crate::facts::years_of(&p.description).0;
        Read {
            target,
            asks,
            level: crate::facts::seniority_of(&p.role, asks),
        }
    }
}

/// The skills part from (had, of) required and (had, of) preferred: (share of the part, note).
fn skills_share(must: (usize, usize), nice: (usize, usize)) -> (f64, String) {
    let ((have_m, n_m), (have_n, n_n)) = (must, nice);
    let share = |h: usize, n: usize| h as f64 / n as f64;
    if n_m > 0 {
        let bonus = if n_n > 0 {
            0.1 * share(have_n, n_n)
        } else {
            0.0
        };
        let note = if n_n > 0 {
            format!("{have_m} of {n_m} required, {have_n} of {n_n} preferred")
        } else {
            format!("{have_m} of {n_m} required")
        };
        ((share(have_m, n_m) + bonus).min(1.0), note)
    } else if n_n > 0 {
        (
            share(have_n, n_n),
            format!("None required; {have_n} of {n_n} preferred"),
        )
    } else {
        (0.5, "No skills stated".to_string())
    }
}

/// The level part: (share of the part, note).
fn level_share(level: Option<Seniority>, wanted: &[Seniority]) -> (f64, String) {
    if wanted.is_empty() {
        return (
            1.0,
            match level {
                Some(l) => format!("{}; any level", l.label()),
                None => "Any level".to_string(),
            },
        );
    }
    let Some(l) = level else {
        return (0.5, "Level not stated".to_string());
    };
    if wanted.contains(&l) {
        return (1.0, format!("{}, a level you want", l.label()));
    }
    let away = wanted
        .iter()
        .map(|w| rung(*w).abs_diff(rung(l)))
        .min()
        .unwrap_or(u8::MAX);
    if away <= 1 {
        (0.5, format!("{}, one level from yours", l.label()))
    } else {
        (0.0, format!("{}, beyond your levels", l.label()))
    }
}

/// How many of `xs` a confirmed skill covers, and how many there are.
fn had(xs: &[AskedSkill<'_>]) -> (usize, usize) {
    (xs.iter().filter(|a| a.by.is_some()).count(), xs.len())
}

/// The one scorer, term by term.
fn assess(p: &Posting, ctx: &MatchContext<'_>, now: Timestamp) -> Assessed {
    let target = crate::facts::target_of(p, now);
    assess_read(p, &Read::new(p, &target), ctx, now)
}

/// [`assess`] on what was read from the posting already.
fn assess_read(p: &Posting, r: &Read<'_>, ctx: &MatchContext<'_>, now: Timestamp) -> Assessed {
    let prefs = ctx.prefs;
    let skills = ctx.skills;
    let w = normalised(&ctx.rules.weights);
    let target = r.target;
    let read = posting_skills(skills, target, &KeywordRules::new(skills, ctx.rules));

    let mut reasons: Vec<String> = Vec::new();
    let tp = title_parts(&p.role, &prefs.roles);
    let title = tp.score;
    if title >= 0.8 {
        reasons.push("Title match".into());
    } else if title >= 0.4 {
        reasons.push("Close title".into());
    }

    let (kw, skills_note) = skills_share(had(&read.must), had(&read.nice));

    let mode_of = work_mode_of(p);
    let (mode, mode_note) = match mode_of {
        Some(m) if prefs.work_modes.contains(&m) => {
            reasons.push(m.label().into());
            (1.0, m.label().to_string())
        }
        Some(m) => (0.5, format!("{} (not asked for)", m.label())),
        None => (0.4, "Mode not stated".to_string()),
    };

    let remote_label = WorkMode::Remote.label();
    let where_ = p.location.to_lowercase();
    let place = prefs.locations.iter().find(|l| {
        let city = l.split(',').next().unwrap_or("").trim().to_lowercase();
        city.chars().count() > 1 && where_.contains(&city)
    });
    let (loc, loc_note) = if let Some(place) = place {
        let city = place.split(',').next().unwrap_or("").trim().to_string();
        if !reasons.iter().any(|r| r == remote_label) {
            reasons.push(city.clone());
        }
        (1.0, city)
    } else if mode_of == Some(WorkMode::Remote) && prefs.work_modes.contains(&WorkMode::Remote) {
        (1.0, remote_label.to_string())
    } else if prefs.relocate {
        (0.5, "Would relocate".to_string())
    } else {
        (0.0, "Not a place you named".to_string())
    };

    let (level, level_note) = level_share(r.level, &ctx.wanted());

    let age_secs = p.posted.map(|t| now.secs_since(t).max(0));
    let fresh = match age_secs.map(|s| s as f64 / 3600.0) {
        None => 0.3,
        Some(h) if h <= 24.0 => 1.0,
        Some(h) if h <= 72.0 => 0.7,
        Some(h) if h <= 168.0 => 0.4,
        Some(_) => 0.1,
    };
    let fresh_note = match age_secs {
        None => "Date not stated".to_string(),
        Some(s) if s < 86_400 => "Posted today".to_string(),
        Some(s) => format!("Posted {}d ago", s / 86_400),
    };

    // Keyword reasons last, as the user's own skill names.
    let overlap = read.overlap;
    let role_words: Vec<String> = prefs.roles.iter().flat_map(|r| tokens(r)).collect();
    let names = overlap.have.iter().filter_map(|h| {
        skills
            .iter()
            .find(|s| s.confirmed && id_of(s) == h.skill_id)
            .map(|s| s.name.clone())
    });
    for name in names
        .filter(|n| !role_words.contains(&n.to_lowercase()))
        .take(2)
    {
        reasons.push(name);
    }
    if age_secs.is_some_and(|s| s <= 86_400) {
        reasons.push("Posted today".into());
    }
    reasons.truncate(3);

    let title_note = if title >= 1.0 {
        "Exact title".to_string()
    } else {
        let n = if title >= 0.8 {
            "Title match"
        } else if title >= 0.4 {
            "Close title"
        } else if title > 0.0 {
            "A few title words"
        } else {
            "Different title"
        };
        match &tp.level {
            Some(word) if tp.lost > 0.0 => {
                format!("{n}; {} asked, not in the title", capitalized(word))
            }
            _ => n.to_string(),
        }
    };
    let parts = [
        part(w.title * title, w.title, title_note),
        part(w.skills * kw, w.skills, skills_note),
        part(w.mode * mode, w.mode, mode_note),
        part(w.location * loc, w.location, loc_note),
        part(w.level * level, w.level, level_note),
        part(w.freshness * fresh, w.freshness, fresh_note),
    ];
    let base = round2(w.base);
    let total = round2(parts.iter().map(|p| p.points).sum::<f64>() + base);
    let [title, skills_part, mode, location, level, freshness] = parts;
    let breakdown = MatchBreakdown {
        title,
        skills: skills_part,
        mode,
        location,
        level,
        freshness,
        base,
        total,
        fit: fit_of(total),
        scored_at: now,
    };
    Assessed {
        breakdown,
        reasons,
        overlap,
        flags: target.flags.clone(),
        age_secs,
    }
}

/// The score, term by term, with the reasons and the skill overlap, under the default rules and
/// no known experience ([`breakdown_with`]).
pub fn breakdown(
    posting: &Posting,
    facts: &JobFacts,
    prefs: &Preferences,
    skills: &[Skill],
    now: Timestamp,
) -> (MatchBreakdown, Vec<String>, SkillOverlap) {
    breakdown_with(posting, facts, &MatchContext::defaults(prefs, skills), now)
}

/// The score, term by term, with the reasons and the skill overlap. `total` equals the score
/// `rank_with` gives the same posting: the parts' points plus `base`, each rounded to cents
/// first, so the sum the window shows is exact. `facts` are not read: the scorer reads the
/// posting itself, so stored facts derived by an older reader never disagree with the score.
/// Owner: A.
pub fn breakdown_with(
    posting: &Posting,
    _facts: &JobFacts,
    ctx: &MatchContext<'_>,
    now: Timestamp,
) -> (MatchBreakdown, Vec<String>, SkillOverlap) {
    let a = assess(posting, ctx, now);
    (a.breakdown, a.reasons, a.overlap)
}

/// The hard rule a posting fails, with a one-line note, under the default rules and no known
/// experience ([`hard_rule_with`]).
pub fn hard_rule_noted(
    posting: &Posting,
    _facts: &JobFacts,
    prefs: &Preferences,
) -> Option<(HardRule, String)> {
    hard_rule_with(posting, &MatchContext::defaults(prefs, &[]))
}

/// The hard rule a posting fails, with its one-line note: `On-site only`, `No sponsorship`,
/// `Top of range below your minimum`, `In Germany, where you are not authorised`,
/// `Asks 10+ years`, `Staff role, above your level`. The first that fails, in that order.
/// Owner: A.
pub fn hard_rule_with(posting: &Posting, ctx: &MatchContext<'_>) -> Option<(HardRule, String)> {
    rule_of(posting, ctx)
}

/// [`score_all_with`] under the default rules and no known experience.
pub fn score_all(
    rows: &[ScoreInput<'_>],
    prefs: &Preferences,
    skills: &[Skill],
    now: Timestamp,
) -> Vec<JobScore> {
    score_all_with(rows, &MatchContext::defaults(prefs, skills), now)
}

/// Score every row (hard-rule failures kept with their rule and note; duplicates by a hash map
/// on `(norm(role), norm(company), norm(location))`, the others pointing at the best one with
/// `dup_of`). Order of the output is the order of `rows`. Owner: A.
pub fn score_all_with(
    rows: &[ScoreInput<'_>],
    ctx: &MatchContext<'_>,
    now: Timestamp,
) -> Vec<JobScore> {
    let mut out: Vec<JobScore> = rows
        .iter()
        .map(|r| {
            score_parsed(
                r.posting,
                &crate::facts::target_of(r.posting, now),
                ctx,
                now,
            )
        })
        .collect();
    let dedupe_rows: Vec<DedupeRow<'_>> = rows
        .iter()
        .zip(&out)
        .map(|(r, s)| DedupeRow {
            key: &r.posting.key,
            role: &r.posting.role,
            company: &r.posting.company,
            location: &r.posting.location,
            eligible: s.hard_rule.is_none(),
            fit: s.fit,
            score: s.score,
            posted: r.posting.posted,
        })
        .collect();
    let dups = dedupe(&dedupe_rows);
    for (s, d) in out.iter_mut().zip(dups) {
        s.dup_of = d;
    }
    out
}

/// One posting's score from its parsed text (`target`: `facts::target_of(posting, now)`), as
/// [`score_all_with`] gives it before duplicates are folded (`dup_of` unset). Round 4 correction
/// (item 4): the host parses a re-derived posting once for its facts and its score; the text is
/// read once for the score and the rule-outs together.
pub fn score_parsed(
    posting: &Posting,
    target: &crate::types::Target,
    ctx: &MatchContext<'_>,
    now: Timestamp,
) -> JobScore {
    let read = Read::new(posting, target);
    let a = assess_read(posting, &read, ctx, now);
    let hard = rule_read(posting, &read, ctx);
    let b = a.breakdown;
    JobScore {
        key: posting.key.clone(),
        fit: b.fit,
        score: b.total,
        reasons: a.reasons,
        breakdown: b,
        overlap: a.overlap,
        hard_rule: hard.as_ref().map(|(h, _)| *h),
        hard_note: hard.map(|(_, n)| n).unwrap_or_default(),
        dup_of: None,
    }
}

/// One row as [`dedupe`] sees it.
#[derive(Debug, Clone, Copy)]
pub struct DedupeRow<'a> {
    pub key: &'a PostingKey,
    pub role: &'a str,
    pub company: &'a str,
    pub location: &'a str,
    /// No hard rule fails.
    pub eligible: bool,
    pub fit: u8,
    pub score: f64,
    pub posted: Option<Timestamp>,
}

/// `a` sorts before `b` in the catalog order: eligible first, then fit, score, newest, key.
fn better(a: &DedupeRow<'_>, b: &DedupeRow<'_>) -> bool {
    use std::cmp::Ordering;
    let ord = b
        .eligible
        .cmp(&a.eligible)
        .then_with(|| b.fit.cmp(&a.fit))
        .then_with(|| b.score.total_cmp(&a.score))
        .then_with(|| match (a.posted, b.posted) {
            (Some(x), Some(y)) => y.cmp(&x),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        })
        .then_with(|| a.key.cmp(b.key));
    ord == Ordering::Less
}

/// Duplicates: rows with the same normalized role, company and location (one hash map pass).
/// The best of each group (eligible first, then fit, score, newest, key) is canonical (`None`);
/// every other row gets the canonical key. Order of the output is the order of `rows`.
pub fn dedupe(rows: &[DedupeRow<'_>]) -> Vec<Option<PostingKey>> {
    use std::collections::HashMap;
    let groups: Vec<(String, String, String)> = rows
        .iter()
        .map(|r| (norm(r.role), norm(r.company), norm(r.location)))
        .collect();
    let mut best: HashMap<&(String, String, String), usize> = HashMap::with_capacity(rows.len());
    for (i, g) in groups.iter().enumerate() {
        match best.get_mut(g) {
            Some(b) => {
                if better(&rows[i], &rows[*b]) {
                    *b = i;
                }
            }
            None => {
                best.insert(g, i);
            }
        }
    }
    rows.iter()
        .zip(&groups)
        .map(|(r, g)| {
            let canon = rows[*best.get(g)?].key;
            (canon != r.key).then(|| canon.clone())
        })
        .collect()
}

/// Which freshness bucket an age falls in (0: within 24 h, 1: 72 h, 2: 168 h, 3: older or
/// unknown). A stored score is recomputed when its posting crosses into another bucket.
/// Owner: A.
pub fn freshness_bucket(posted: Option<Timestamp>, now: Timestamp) -> u8 {
    let Some(posted) = posted else { return 3 };
    let h = now.secs_since(posted).max(0) as f64 / 3600.0;
    if h <= 24.0 {
        0
    } else if h <= 72.0 {
        1
    } else if h <= 168.0 {
        2
    } else {
        3
    }
}

/// The stability rule (§4.2): a stored score is recomputed only when the posting's content
/// changed (its facts were re-derived), the ranking signature changed, it was never scored, or
/// the posting crossed a freshness boundary since it was scored. Opening a job, a re-fetch with
/// the same content, or time passing inside one bucket never rescore it.
pub fn needs_rescore(
    content_changed: bool,
    stored_sig: &str,
    rank_sig: &str,
    posted: Option<Timestamp>,
    scored_at: Option<Timestamp>,
    now: Timestamp,
) -> bool {
    let Some(scored_at) = scored_at else {
        return true;
    };
    content_changed
        || stored_sig != rank_sig
        || freshness_bucket(posted, scored_at) != freshness_bucket(posted, now)
}

/// [`rank_sig_with`] under the default rules and no known experience.
pub fn rank_sig(prefs: &Preferences, skills: &[Skill]) -> String {
    rank_sig_with(&MatchContext::defaults(prefs, skills))
}

/// The ranking signature: SHA-256 (hex) over the preferences, the confirmed skills' ids and
/// aliases (sorted), the match rules, what the user's experience decides (the wanted levels and
/// the whole years the experience rule allows, so a job's months passing do not rescore the
/// catalog until a boundary is crossed) and [`SCORER_VERSION`]. A stored score whose signature
/// differs is stale.
pub fn rank_sig_with(ctx: &MatchContext<'_>) -> String {
    use sha2::{Digest, Sha256};
    let mut confirmed: Vec<(String, Vec<String>)> = ctx
        .skills
        .iter()
        .filter(|s| s.confirmed)
        .map(|s| {
            let mut aliases = s.aliases.clone();
            aliases.sort();
            (id_of(s), aliases)
        })
        .collect();
    confirmed.sort();
    let allowed = ctx.rules.experience_gap_years.and_then(|gap| {
        effective_years(ctx.prefs, ctx.years).map(|y| (y + f64::from(gap)).floor() as i64)
    });
    let mut input = serde_json::json!({
        "prefs": ctx.prefs,
        "skills": confirmed,
        "rules": ctx.rules,
        "wanted": ctx.wanted(),
        "allowedYears": allowed,
        "version": SCORER_VERSION,
    });
    // Round 5: the user's word tables (level words, aliases, topics), only when there are any
    // (no change leaves every stored signature as it was).
    if let Some(sig) = crate::tables::signature() {
        input["tables"] = serde_json::Value::String(sig);
    }
    hex::encode(Sha256::digest(input.to_string().as_bytes()))
}

/// The posting's work mode: the board's field, else clear words in the title and location,
/// else explicit phrases in the description (`actor.ts` `workModeOf`).
pub(crate) fn work_mode_of(p: &Posting) -> Option<WorkMode> {
    p.work_mode
        .or_else(|| mode_from_words(&format!("{} · {}", p.role, p.location)))
        .or_else(|| mode_from_description(&p.description))
}

/// Posted pay with numbers: the board's own numbers, else read from its display text, else a
/// range written in the description.
pub(crate) fn comp_of(p: &Posting) -> Option<Comp> {
    match &p.comp {
        Some(c) if c.high.is_some() => Some(c.clone()),
        Some(c) if !c.display.trim().is_empty() => {
            let read = comp_from_text(&c.display);
            Some(Comp {
                currency: c.currency.or(read.currency),
                ..read
            })
        }
        _ => {
            let found = guess_comp(&p.description);
            (!found.is_empty()).then(|| comp_from_text(&found))
        }
    }
}

/// [`rank_with`] under the default rules and no known experience.
pub fn rank(
    postings: &[Posting],
    prefs: &Preferences,
    skills: &[Skill],
    now: Timestamp,
) -> Vec<RankedPosting> {
    rank_with(postings, &MatchContext::defaults(prefs, skills), now)
}

/// Rank postings: drop hard-rule failures and duplicates (same key, or same normalized title and
/// company), score, sort best fit first, then score, then age, then key. Deterministic. Built
/// on the catalog's scorer (the terms of [`breakdown_with`]).
pub fn rank_with(
    postings: &[Posting],
    ctx: &MatchContext<'_>,
    now: Timestamp,
) -> Vec<RankedPosting> {
    let mut scored: Vec<RankedPosting> = postings
        .iter()
        .filter(|p| rule_of(p, ctx).is_none())
        .map(|p| {
            let a = assess(p, ctx, now);
            RankedPosting {
                posting: p.clone(),
                fit: a.breakdown.fit,
                score: a.breakdown.total,
                reasons: a.reasons,
                overlap: a.overlap,
                flags: a.flags,
                age_days: a
                    .age_secs
                    .map(|s| (s / 86_400).clamp(0, i64::from(u32::MAX)) as u32),
            }
        })
        .collect();
    scored.sort_by(|a, b| {
        b.fit
            .cmp(&a.fit)
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| match (a.posting.posted, b.posting.posted) {
                (Some(x), Some(y)) => y.cmp(&x),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| a.posting.key.cmp(&b.posting.key))
    });
    let mut keys = std::collections::HashSet::new();
    let mut pairs = std::collections::HashSet::new();
    let mut out = Vec::new();
    for r in scored {
        let pair = format!("{}|{}", norm(&r.posting.role), norm(&r.posting.company));
        if keys.contains(&r.posting.key) || pairs.contains(&pair) {
            continue;
        }
        keys.insert(r.posting.key.clone());
        pairs.insert(pair);
        out.push(r);
    }
    out
}

/// Words that say a remote posting is open everywhere.
const ANYWHERE: &[&str] = &["anywhere", "worldwide", "global", "globally", "any country"];

/// The country rule: the ISO codes the posting is placed in (its country field, its location
/// line's places, its offices). Empty when none is stated.
fn posting_countries(p: &Posting) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let mut add = |c: &'static str| {
        if !out.contains(&c) {
            out.push(c);
        }
    };
    if let Some(c) = crate::geo::iso_alpha2(p.country_raw.trim()) {
        add(c);
    }
    for c in crate::geo::location_isos(&p.location) {
        add(c);
    }
    for o in &p.offices {
        for c in crate::geo::location_isos(o) {
            add(c);
        }
    }
    out
}

/// `In <country>, where you are not authorised` when the rule applies.
fn country_rule(p: &Posting, prefs: &Preferences) -> Option<String> {
    let authorised: Vec<&'static str> = prefs
        .authorized_in
        .iter()
        .filter_map(|c| crate::geo::iso_alpha2(c).or_else(|| crate::geo::location_iso(c)))
        .collect();
    if authorised.is_empty() {
        return None;
    }
    let placed = posting_countries(p);
    let first = *placed.first()?;
    if placed.iter().any(|c| authorised.contains(c)) {
        return None;
    }
    // Remote and open to every country.
    if work_mode_of(p) == Some(WorkMode::Remote) {
        let low = format!("{} {}", p.location, p.offices.join(" ")).to_lowercase();
        if ANYWHERE.iter().any(|w| crate::text::hits(&low, w)) {
            return None;
        }
    }
    let name = crate::geo::country_name(first);
    let the = ["United ", "Netherlands", "Philippines", "Czech Republic"]
        .iter()
        .any(|w| name.starts_with(w));
    Some(format!(
        "In {}{name}, where you are not authorised",
        if the { "the " } else { "" }
    ))
}

/// The hard rule a posting fails with its note, and, for the mode rule, the posting's mode.
fn rule_of(posting: &Posting, ctx: &MatchContext<'_>) -> Option<(HardRule, String)> {
    let asks = crate::facts::years_of(&posting.description).0;
    rule_with_years(
        posting,
        asks,
        crate::facts::seniority_of(&posting.role, asks),
        ctx,
    )
}

/// [`rule_of`] on what was read from the posting already.
fn rule_read(
    posting: &Posting,
    r: &Read<'_>,
    ctx: &MatchContext<'_>,
) -> Option<(HardRule, String)> {
    rule_with_years(posting, r.asks, r.level, ctx)
}

/// The rule-outs, given the years the posting asks for and its level.
fn rule_with_years(
    posting: &Posting,
    asks: Option<u8>,
    level: Option<Seniority>,
    ctx: &MatchContext<'_>,
) -> Option<(HardRule, String)> {
    let prefs = ctx.prefs;
    let mode = work_mode_of(posting);
    if let Some(m) = mode
        && !prefs.work_modes.is_empty()
        && !prefs.work_modes.contains(&m)
    {
        return Some((HardRule::Mode, format!("{} only", m.label())));
    }
    if prefs.needs_sponsorship && refuses_sponsorship(&posting.description) {
        return Some((HardRule::Sponsorship, "No sponsorship".to_string()));
    }
    if let (Some(min), Some(comp)) = (prefs.salary_min, comp_of(posting))
        && let (Some(high), Some(cur)) = (comp.high, comp.currency)
        && cur == prefs.currency
        && high < min
    {
        return Some((
            HardRule::Salary,
            "Top of range below your minimum".to_string(),
        ));
    }
    if ctx.rules.rule_out_other_countries
        && let Some(note) = country_rule(posting, prefs)
    {
        return Some((HardRule::Country, note));
    }
    if let Some(gap) = ctx.rules.experience_gap_years
        && let Some(have) = effective_years(prefs, ctx.years)
        && let Some(asks) = asks
        && f64::from(asks) > have + f64::from(gap)
    {
        return Some((HardRule::Experience, format!("Asks {asks}+ years")));
    }
    if ctx.rules.rule_out_levels
        && let Some(level) = level
        && let Some(top) = ctx.wanted().into_iter().map(rung).max()
        && rung(level) > top + 1
    {
        return Some((
            HardRule::Level,
            format!("{} role, above your level", level.label()),
        ));
    }
    None
}

/// The hard rule a posting fails under the default rules and no known experience.
pub fn hard_rule(posting: &Posting, prefs: &Preferences) -> Option<HardRule> {
    hard_rule_with(posting, &MatchContext::defaults(prefs, &[])).map(|(r, _)| r)
}

const STOP: &[&str] = &[
    "and",
    "of",
    "the",
    "for",
    "a",
    "an",
    "to",
    "in",
    "at",
    "with",
    "senior",
    "junior",
    "lead",
    "staff",
    "principal",
    "head",
];

const LEVEL: &[&str] = &["senior", "lead", "staff", "principal", "head", "junior"];

/// Lower case; runs of anything but `a-z 0-9 + #` become one space; trimmed.
fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '+' || c == '#' {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out
}

fn tokens(s: &str) -> Vec<String> {
    norm(s)
        .split(' ')
        .filter(|w| w.len() > 1 && !STOP.contains(w))
        .map(String::from)
        .collect()
}

/// `term` occurs in lower-case `text` between non-alphanumeric characters (no plural).
fn word_in(text: &str, term: &str) -> bool {
    let t = term.to_lowercase();
    if t.is_empty() {
        return false;
    }
    let hay = text.as_bytes();
    let word = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let mut from = 0;
    while let Some(off) = text.get(from..).and_then(|r| r.find(t.as_str())) {
        let start = from + off;
        let end = start + t.len();
        if (start == 0 || !word(hay[start - 1])) && (end >= hay.len() || !word(hay[end])) {
            return true;
        }
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The title term: the best role's match, and for that role the share the level penalty took
/// (0 when none) and the level word it asks for.
struct TitleParts {
    score: f64,
    lost: f64,
    level: Option<String>,
}

fn title_parts(title: &str, roles: &[String]) -> TitleParts {
    let t = norm(title);
    let tt = tokens(title);
    let t_words: Vec<&str> = t.split(' ').collect();
    let mut best = TitleParts {
        score: 0.0,
        lost: 0.0,
        level: None,
    };
    for role in roles {
        let r = norm(role);
        if r.is_empty() {
            continue;
        }
        let asked = r.split(' ').find(|w| LEVEL.contains(w)).map(str::to_string);
        if t == r {
            return TitleParts {
                score: 1.0,
                lost: 0.0,
                level: asked,
            };
        }
        let rt = tokens(role);
        if rt.is_empty() {
            continue;
        }
        let (score, lost) = if word_in(&t, &r) {
            (0.9, 0.0)
        } else {
            let hit = rt.iter().filter(|w| tt.contains(w)).count();
            let s = if hit == rt.len() {
                0.8
            } else {
                hit as f64 / rt.len() as f64 * 0.6
            };
            // A level the role asks for ("Senior") that the posting lacks weakens the match.
            if r.split(' ')
                .any(|w| LEVEL.contains(&w) && !t_words.contains(&w))
            {
                (s * 0.75, s - s * 0.75)
            } else {
                (s, 0.0)
            }
        };
        if score > best.score {
            best = TitleParts {
                score,
                lost,
                level: asked,
            };
        }
    }
    best
}

/// 0..1: how well a title matches the best of the desired roles.
pub fn title_match(title: &str, roles: &[String]) -> f64 {
    title_parts(title, roles).score
}

re!(
    NO_SPONSOR,
    r"(?i)\b(no|not|unable to|cannot|can't|can not|won't|will not|does not|do not|doesn't|don't)\s+(provide|offer|sponsor|support|consider)\b[^.]{0,40}\b(visa|sponsorship|sponsor)|\bsponsorship\s+(is\s+)?(not|un)\s*(available|provided|offered|possible)|\bwithout\s+(the\s+need\s+for\s+)?(current\s+or\s+future\s+)?(visa\s+)?sponsorship|\bno\s+(visa\s+)?sponsorship\b"
);

/// The posting text says it will not sponsor a visa.
pub fn refuses_sponsorship(text: &str) -> bool {
    NO_SPONSOR.is_match(text)
}

/// `design systems` -> `Design systems`; short tokens (`sql`) -> `SQL`.
pub fn keyword_label(k: &str) -> String {
    if k.chars().count() <= 4 && !k.contains(char::is_whitespace) {
        return k.to_uppercase();
    }
    capitalized(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(keyword_label("design systems"), "Design systems");
        assert_eq!(keyword_label("b2b"), "B2B");
        assert_eq!(keyword_label("figma"), "Figma");
        assert_eq!(keyword_label(""), "");
    }

    #[test]
    fn norm_collapses_runs() {
        assert_eq!(norm("Senior  Product-Designer!"), "senior product designer");
        assert_eq!(norm("C++ / C#"), "c++ c#");
    }

    #[test]
    fn title_parts_report_the_level_penalty() {
        let roles = vec!["Senior Platform Engineer".to_string()];
        let p = title_parts("Platform Engineer", &roles);
        assert!((p.score - 0.6).abs() < 1e-9, "{}", p.score);
        assert!((p.lost - 0.2).abs() < 1e-9, "{}", p.lost);
        assert_eq!(p.level.as_deref(), Some("senior"));
        let q = title_parts("Senior Platform Engineer", &roles);
        assert_eq!((q.score, q.lost), (1.0, 0.0));
    }
}
