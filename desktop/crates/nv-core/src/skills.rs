//! The user's own skills are the keyword list. One matcher for ranking and tailoring.
//!
//! A posting asks for a confirmed skill when any of its accepted spellings occurs in the
//! posting text (`hits` rules; terms that are also English words must keep their capitals).
//! A posting keyword is covered when a confirmed skill is the same skill (alias table), or when
//! the keyword is a fragment of a skill's name that is not itself a known term (`Actions` of
//! `GitHub Actions`). `React Native` never covers `React`.

use crate::jd::{locate_in, posting_text};
use crate::lexicon;
use crate::text::{covered, hits, norm};
use crate::types::{AliasTable, MatchRules, Skill, SkillHit, SkillOverlap, Target};

// ---------------------------------------------------------------------------------------------
// What counts as a skill in a posting (round 4, `nostavio-port-fixes.md` §3.1)
// ---------------------------------------------------------------------------------------------

/// What decides whether a term in a posting is a skill. A term is a posting keyword only when it
/// is (a) in the built-in vocabulary (`lexicon`), (b) one of the user's confirmed skills or their aliases,
/// or (c) one of `extra`; and it is not one of `ignored`, not the posting's own company name and
/// not a built-in stop word (`lexicon::is_stop_word`; a word in `extra` is the user's own and
/// overrides the stop list, never `ignored`). No rule promotes a word for its capitals or its
/// place in a list.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeywordRules<'a> {
    /// The user's skills; only confirmed ones are vocabulary (the engine never uses a proposed
    /// skill).
    pub skills: &'a [Skill],
    /// `MatchRules::extra_keywords`.
    pub extra: &'a [String],
    /// `MatchRules::ignored_keywords`.
    pub ignored: &'a [String],
}

impl<'a> KeywordRules<'a> {
    /// The user's skills with the keyword lists of `rules`.
    pub fn new(skills: &'a [Skill], rules: &'a MatchRules) -> KeywordRules<'a> {
        KeywordRules {
            skills,
            extra: &rules.extra_keywords,
            ignored: &rules.ignored_keywords,
        }
    }

    /// The user's skills, no extra or ignored words.
    pub fn of_skills(skills: &'a [Skill]) -> KeywordRules<'a> {
        KeywordRules {
            skills,
            ..KeywordRules::default()
        }
    }

    /// `term` is ignored by the user (ignoring case, or an accepted spelling of an ignored word).
    pub fn ignores(&self, term: &str, aliases: &AliasTable) -> bool {
        self.ignored
            .iter()
            .map(|i| i.trim())
            .any(|i| !i.is_empty() && aliases.same(i, term.trim()))
    }

    /// `term` is one of the user's extra words.
    fn is_extra(&self, term: &str) -> bool {
        self.extra
            .iter()
            .any(|e| e.trim().eq_ignore_ascii_case(term.trim()))
    }
}

/// `term` names the posting's own employer (compared after normalising case, punctuation and
/// company suffixes, as the bank's name matching does).
pub fn is_company_name(term: &str, company: &str) -> bool {
    let k = crate::merge::name_key(term);
    !k.is_empty() && k == crate::merge::name_key(company)
}

/// The first spelling of `term` in `text` as the text writes it: case-sensitively for the
/// English-word terms (`Go`, `REST`), else ignoring case.
/// `folded` is `text.to_ascii_lowercase()`, made once by the caller for many terms.
fn spelled_in(text: &str, folded: &str, term: &str) -> Option<String> {
    let t = term.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(form) = lexicon::case_sensitive_form(t) {
        return locate_in(text, folded, form, true).map(|(a, b)| text[a..b].to_string());
    }
    if t.is_ascii() {
        locate_in(text, folded, t, false).map(|(a, b)| text[a..b].to_string())
    } else {
        hits(text, t).then(|| t.to_string())
    }
}

fn add_keyword(kws: &mut Vec<String>, k: &str) {
    let k = k.replace("**", "");
    let k = k.trim_end_matches(['.', ':']).trim();
    let n = k.chars().count();
    if (2..=40).contains(&n) || (n == 1 && lexicon::is_case_sensitive(k)) {
        kws.push(k.to_string());
    }
}

/// The keywords a posting asks for under `rules`, de-duplicated ignoring case and accepted
/// spellings (the alias table) in first-seen order: vocabulary terms (the parser's `tech` and `tools`, then other spellings of a term,
/// [`lexicon::SPELLINGS`]), the user's skills and aliases found in it, the user's extra words
/// found in it, the posting's domain words, and curated keyword lines (`Target::keywords`, the
/// user's own, split on `,;` and `/`). Then the rule-outs: ignored words, the employer's name,
/// stop words.
pub fn posting_keywords(target: &Target, rules: &KeywordRules<'_>) -> Vec<String> {
    let text = posting_text(target);
    let folded = text.to_ascii_lowercase();
    let raw = target.raw.as_str();
    let raw_folded = raw.to_ascii_lowercase();
    let aliases = AliasTable::with_skills(rules.skills);
    let mut kws: Vec<String> = Vec::new();
    for k in target.tech.iter().chain(&target.tools) {
        add_keyword(&mut kws, k);
    }
    for (spelling, _) in lexicon::spellings() {
        if let Some(found) = spelled_in(raw, &raw_folded, &spelling) {
            add_keyword(&mut kws, &found);
        }
    }
    for s in rules.skills.iter().filter(|s| s.confirmed) {
        for sp in spellings(s) {
            if let Some(found) = spelled_in(&text, &folded, sp) {
                add_keyword(&mut kws, &found);
            }
        }
    }
    let mut extra: Vec<String> = Vec::new();
    for e in rules.extra {
        if let Some(found) = spelled_in(&text, &folded, e) {
            add_keyword(&mut extra, &found);
        }
    }
    kws.extend(extra);
    for d in &target.domains {
        add_keyword(&mut kws, d);
    }
    for line in &target.keywords {
        for seg in line.split([',', ';']) {
            let seg = seg.trim();
            if seg.contains('/') && seg.chars().count() <= 60 {
                for part in seg.split('/') {
                    add_keyword(&mut kws, part);
                }
            } else {
                add_keyword(&mut kws, seg);
            }
        }
    }
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for k in kws {
        let low = k.to_lowercase();
        // One skill once: `vector database` inside `vector databases`, `Golang` beside `Go`.
        if seen.contains(&low) || out.iter().any(|o: &String| aliases.same(o, &k)) {
            continue;
        }
        seen.push(low);
        let stop = lexicon::is_stop_word(&k) && !rules.is_extra(&k);
        if stop || rules.ignores(&k, &aliases) || is_company_name(&k, &target.company) {
            continue;
        }
        out.push(k);
    }
    out
}

/// One required or preferred keyword of a posting, and the user's confirmed skill that covers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedSkill<'a> {
    /// As the posting spells it.
    pub keyword: String,
    pub by: Option<&'a Skill>,
}

/// Everything one reading of a posting against the user's skills yields: the overlap (what the
/// window and the reasons show) and the required and preferred skills (what the score counts).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PostingSkills<'a> {
    pub overlap: SkillOverlap,
    /// The posting's required skills (domain words left out), accepted spellings of one skill
    /// counted once, each with the confirmed skill that covers it. The rule for required is
    /// [`is_must`]'s.
    pub must: Vec<AskedSkill<'a>>,
    /// The preferred ones (never one already required).
    pub nice: Vec<AskedSkill<'a>>,
}

/// Read a posting against the user's skills under `rules` (one keyword pass for the overlap and
/// the asked skills).
pub fn posting_skills<'a>(
    skills: &'a [Skill],
    target: &Target,
    rules: &KeywordRules<'_>,
) -> PostingSkills<'a> {
    let aliases = AliasTable::with_skills(skills);
    let text = posting_text(target);
    let folded = text.to_ascii_lowercase();
    let mut found: Vec<(usize, usize, SkillHit)> = Vec::new();
    for (order, s) in skills.iter().filter(|s| s.confirmed).enumerate() {
        let excluded = spellings(s).iter().any(|sp| {
            rules.ignores(sp, &aliases)
                || is_company_name(sp, &target.company)
                || (lexicon::is_stop_word(sp) && !rules.is_extra(sp))
        });
        if excluded {
            continue;
        }
        if let Some((pos, spelled)) = find_skill(&text, &folded, s, &aliases) {
            found.push((
                pos,
                order,
                SkillHit {
                    skill_id: id_of(s),
                    spelled,
                },
            ));
        }
    }
    found.sort_by_key(|(pos, order, _)| (*pos, *order));
    let have = found.into_iter().map(|(_, _, h)| h).collect();

    let mut missing_must = Vec::new();
    let mut missing_nice = Vec::new();
    let mut must: Vec<AskedSkill<'a>> = Vec::new();
    let mut nice: Vec<AskedSkill<'a>> = Vec::new();
    for k in posting_keywords(target, rules) {
        if lexicon::is_domain(&k) {
            continue;
        }
        let by = covering_skill(skills, &k, &aliases);
        let required = is_must(target, &k, &aliases);
        if by.is_none() {
            if required {
                missing_must.push(k.clone());
            } else {
                missing_nice.push(k.clone());
            }
        }
        let list = if required { &mut must } else { &mut nice };
        if !list.iter().any(|a| aliases.same(&a.keyword, &k)) {
            list.push(AskedSkill { keyword: k, by });
        }
    }
    nice.retain(|n| !must.iter().any(|m| aliases.same(&m.keyword, &n.keyword)));
    // A skill that covers an asked keyword without being spelled in the posting (`LLM APIs`
    // for `LLM`) is had too, spelled as the posting spells the keyword.
    let mut have: Vec<SkillHit> = have;
    for a in must.iter().chain(&nice) {
        if let Some(s) = a.by
            && !have.iter().any(|h| h.skill_id == id_of(s))
        {
            have.push(SkillHit {
                skill_id: id_of(s),
                spelled: a.keyword.clone(),
            });
        }
    }
    PostingSkills {
        overlap: SkillOverlap {
            have,
            missing_must,
            missing_nice,
        },
        must,
        nice,
    }
}

/// Which confirmed skills the posting asks for (spelled as the posting spells them), and which
/// of the posting's keywords no confirmed skill covers, split into must-have and nice-to-have.
/// Unconfirmed skills are ignored. Accepted spellings count as one skill (`AliasTable::with_skills`).
///
/// `have` is ordered by first appearance in the posting (title, then requirement lines, then
/// the rest). Domain words (`fintech`) are subjects, not skills, and never count as missing.
/// Keywords found outside both requirement sections count as nice-to-have, unless the posting
/// has no must-have section at all. The keyword rules are the user's skills only (no extra or
/// ignored words): [`skills_in_posting_with`] takes them.
pub fn skills_in_posting(skills: &[Skill], target: &Target) -> SkillOverlap {
    skills_in_posting_with(skills, target, &KeywordRules::of_skills(skills))
}

/// [`skills_in_posting`] under `rules` (round 4: a skill the user ignores, or the employer's own
/// name, is neither had nor missing).
pub fn skills_in_posting_with(
    skills: &[Skill],
    target: &Target,
    rules: &KeywordRules<'_>,
) -> SkillOverlap {
    posting_skills(skills, target, rules).overlap
}

/// The skill's id, or the slug of its name when the id is empty.
pub(crate) fn id_of(s: &Skill) -> String {
    if s.id.trim().is_empty() {
        skill_id(&s.name)
    } else {
        s.id.clone()
    }
}

/// Name then aliases, de-duplicated ignoring case, empty ones dropped.
pub fn spellings(s: &Skill) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for n in std::iter::once(&s.name).chain(&s.aliases) {
        let n = n.trim();
        if !n.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(n)) {
            out.push(n);
        }
    }
    out
}

/// Every way a skill may be written: its spellings, the builtin variants of each, and the
/// singular of a plural spelling (`REST APIs` -> `REST API`), as `covered` accepts.
fn candidates(s: &Skill, aliases: &AliasTable) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |c: &str| {
        if !c.trim().is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(c)) {
            out.push(c.to_string());
        }
    };
    for sp in spellings(s) {
        push(sp);
        if sp.chars().count() > 3 && sp.ends_with(['s', 'S']) && sp.is_ascii() {
            push(&sp[..sp.len() - 1]);
        }
        for v in aliases.variants_of(sp) {
            push(v);
        }
    }
    out
}

/// Where a skill first occurs in `text` and how the text spells it there.
/// `folded` is `text.to_ascii_lowercase()`.
fn find_skill(
    text: &str,
    folded: &str,
    s: &Skill,
    aliases: &AliasTable,
) -> Option<(usize, String)> {
    let mut best: Option<(usize, String)> = None;
    for c in candidates(s, aliases) {
        let exact = lexicon::is_case_sensitive(&c);
        let hit = if c.is_ascii() {
            locate_in(text, folded, &c, exact).map(|(a, b)| (a, text[a..b].to_string()))
        } else if hits(text, &c) {
            Some((usize::MAX, c.clone()))
        } else {
            None
        };
        if let Some((pos, spelled)) = hit
            && best.as_ref().is_none_or(|(p, _)| pos < *p)
        {
            best = Some((pos, spelled));
        }
    }
    best
}

/// A skill and a posting keyword are the same skill, or the keyword is a fragment of the
/// skill's name that is not a known term in its own right, or (round 4 correction) the keyword
/// is whole words inside a multi-word skill the user wrote ([`whole_words_in`]: `LLM` in
/// `LLM APIs`, `Postgres` in `Postgres tooling`). Never the other way round (`LLM` does not
/// cover `LLM APIs`), never by substring (`Go` is not in `Google Cloud` nor in `Go-to-market`),
/// and never inside a skill that is itself one vocabulary term (`React Native` does not cover
/// `React`, a different framework).
pub(crate) fn skill_covers(skill: &Skill, keyword: &str, aliases: &AliasTable) -> bool {
    let k = keyword.trim();
    if k.is_empty() {
        return false;
    }
    let names = spellings(skill);
    let same = names.iter().any(|s| {
        aliases.same(s, k)
            || (covered(k, &s.to_lowercase(), aliases) && covered(s, &k.to_lowercase(), aliases))
    });
    if same {
        return true;
    }
    if names
        .iter()
        .any(|s| lexicon::category_of(s).is_none() && whole_words_in(k, s, aliases))
    {
        return true;
    }
    if lexicon::category_of(k).is_some() {
        return false;
    }
    names
        .iter()
        .any(|s| s.contains(' ') && covered(k, &s.to_lowercase(), aliases))
}

/// One word of a skill or keyword, without the punctuation around it (`(APIs),` -> `APIs`;
/// `C++`, `C#` and `.NET` keep theirs).
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !(c.is_alphanumeric() || matches!(c, '+' | '#' | '.')))
        .trim_end_matches('.')
}

/// `keyword` (or one of its accepted spellings) is a run of whole words inside `skill`, with
/// fewer words than `skill` has: words are split at spaces only, so a hyphenated word is one
/// word. The English-word terms (`Go`, `REST`, `ML`) must keep the vocabulary's capitals.
pub fn whole_words_in(keyword: &str, skill: &str, aliases: &AliasTable) -> bool {
    let words: Vec<&str> = skill.split_whitespace().map(bare).collect();
    if words.len() < 2 {
        return false;
    }
    let k = keyword.trim();
    let forms = std::iter::once(k.to_string()).chain(aliases.variants_of(k).iter().cloned());
    forms.into_iter().any(|form| {
        let fw: Vec<&str> = form.split_whitespace().map(bare).collect();
        if fw.is_empty() || fw.len() >= words.len() || fw.iter().any(|w| w.is_empty()) {
            return false;
        }
        let exact = lexicon::case_sensitive_form(&form);
        words.windows(fw.len()).any(|run| match exact {
            Some(cs) => run.join(" ") == cs,
            None => run.iter().zip(&fw).all(|(a, b)| a.eq_ignore_ascii_case(b)),
        })
    })
}

/// The first confirmed skill that covers `keyword`.
pub(crate) fn covering_skill<'a>(
    skills: &'a [Skill],
    keyword: &str,
    aliases: &AliasTable,
) -> Option<&'a Skill> {
    skills
        .iter()
        .filter(|s| s.confirmed)
        .find(|s| skill_covers(s, keyword, aliases))
}

/// The keyword comes from the posting's must-have lines (or the posting has none and the
/// keyword is not in its nice-to-have lines).
pub(crate) fn is_must(target: &Target, keyword: &str, aliases: &AliasTable) -> bool {
    let in_lines = |lines: &[String]| lines.iter().any(|l| covered(keyword, &norm(l), aliases));
    if in_lines(&target.must_haves) {
        return true;
    }
    if in_lines(&target.nice_to_haves) {
        return false;
    }
    target.must_haves.is_empty()
}

/// The id for a skill name: its slug (`PostgreSQL` -> `postgresql`, `C++` -> `c-plus-plus`,
/// `C#` -> `c-sharp`, `.NET` -> `dotnet`).
pub fn skill_id(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    let spelled = match lower.as_str() {
        "c++" => "c-plus-plus".to_string(),
        "c#" => "c-sharp".to_string(),
        ".net" => "dotnet".to_string(),
        "f#" => "f-sharp".to_string(),
        _ => lower.replace('+', "-plus").replace('#', "-sharp"),
    };
    let s = crate::jd::slug(&spelled);
    if s.is_empty() { lower } else { s }
}

/// The longest name [`skill_shaped`] accepts, in characters (after trimming).
pub const SKILL_NAME_MAX_CHARS: usize = 40;
/// The most words [`skill_shaped`] accepts.
pub const SKILL_NAME_MAX_WORDS: usize = 4;

/// `name` reads as a skill's name, not a phrase or a list (an import's `tech:` / `skills:`
/// item the vocabulary does not know is offered as a proposed skill only when it is): after
/// trimming, at most [`SKILL_NAME_MAX_WORDS`] words and [`SKILL_NAME_MAX_CHARS`] characters,
/// no `;`, no ` + `, at most one `/`, not ending in a full stop, and not starting with a
/// lower-case function word (`text::FUNCTION_WORDS`: `with`, `and`, `for`...).
pub fn skill_shaped(name: &str) -> bool {
    let n = name.trim();
    if n.is_empty()
        || n.chars().count() > SKILL_NAME_MAX_CHARS
        || n.split_whitespace().count() > SKILL_NAME_MAX_WORDS
        || n.contains(';')
        || n.contains(" + ")
        || n.matches('/').count() > 1
        || n.ends_with('.')
    {
        return false;
    }
    let first = n.split_whitespace().next().unwrap_or_default();
    let lower_case = first.chars().all(|c| !c.is_uppercase());
    !(lower_case && crate::text::FUNCTION_WORDS.contains(&first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{SkillCategory, SkillSource};

    #[test]
    fn skill_shaped_names_and_phrases() {
        for ok in [
            "Kelpwire",
            "Next.js",
            "LLM APIs",
            "CI/CD",
            "Google Cloud Run",
            "C++",
            "Apache Kafka Streams API",
            "  Tidewater SDK  ",
            "The Graph",
        ] {
            assert!(skill_shaped(ok), "{ok}");
        }
        for phrase in [
            "",
            "realtime sync between the dock tablets and the office",
            "Postgres; Redis; a queue",
            "React + Vite",
            "maps/routing/geocoding",
            "Edge functions for the billing webhooks.",
            "with a custom scheduler",
            "and Redis",
            "Dockside Manifest Reconciliation Service Toolkit",
            "Harbourmaster Telemetry Ingestion Pipeline v2",
        ] {
            assert!(!skill_shaped(phrase), "{phrase}");
        }
    }

    fn sk(name: &str, aliases: &[&str]) -> Skill {
        Skill {
            id: skill_id(name),
            name: name.into(),
            aliases: aliases.iter().map(|a| a.to_string()).collect(),
            category: SkillCategory::ToolsPlatforms,
            sources: vec![SkillSource::User],
            confirmed: true,
        }
    }

    #[test]
    fn ids() {
        assert_eq!(skill_id("PostgreSQL"), "postgresql");
        assert_eq!(skill_id("C++"), "c-plus-plus");
        assert_eq!(skill_id("Next.js"), "next-js");
    }

    #[test]
    fn covering_rules() {
        let a = AliasTable::builtin();
        assert!(skill_covers(&sk("GitHub Actions", &[]), "Actions", &a));
        assert!(skill_covers(&sk("PostgreSQL", &[]), "Postgres", &a));
        assert!(skill_covers(&sk("REST APIs", &[]), "REST API", &a));
        assert!(skill_covers(&sk("Go", &["Golang"]), "golang", &a));
        assert!(!skill_covers(&sk("React Native", &[]), "React", &a));
        assert!(!skill_covers(&sk("Java", &[]), "JavaScript", &a));
        assert!(!skill_covers(&sk("Go", &[]), "", &a));
    }

    /// Round 4 correction (item 5): a posting keyword is held when it is whole words inside a
    /// multi-word skill; never the other way round, never by substring.
    #[test]
    fn a_keyword_inside_a_multi_word_skill_is_held() {
        let a = AliasTable::builtin();
        // Held.
        assert!(skill_covers(&sk("LLM APIs", &[]), "LLM", &a));
        assert!(skill_covers(&sk("Postgres tooling", &[]), "Postgres", &a));
        assert!(skill_covers(&sk("Postgres tooling", &[]), "PostgreSQL", &a));
        assert!(skill_covers(&sk("RAG pipelines", &[]), "RAG", &a));
        assert!(skill_covers(&sk("Go services", &[]), "Go", &a));
        assert!(skill_covers(
            &sk("LLM APIs", &[]),
            "large language model",
            &a
        ));
        // Not the other way round.
        assert!(!skill_covers(&sk("LLM", &[]), "LLM APIs", &a));
        assert!(!skill_covers(&sk("Postgres", &[]), "Postgres tooling", &a));
        // Not by substring, nor across a hyphen, nor with an English word's lower case.
        assert!(!skill_covers(&sk("Google Cloud", &[]), "Go", &a));
        assert!(!skill_covers(&sk("Go-to-market planning", &[]), "Go", &a));
        assert!(!skill_covers(&sk("JavaScript tooling", &[]), "Java", &a));
        assert!(!skill_covers(&sk("go-live support", &[]), "Go", &a));
        assert!(!skill_covers(&sk("ragged edges", &[]), "RAG", &a));
        // Not inside a skill that is one vocabulary term of its own.
        assert!(!skill_covers(&sk("React Native", &[]), "React", &a));
        assert!(!skill_covers(&sk("Spring Boot", &[]), "Spring", &a));
        // A one-word skill is never "a part".
        assert!(!skill_covers(&sk("LLMOps", &[]), "LLM", &a));
    }

    #[test]
    fn a_required_keyword_held_by_a_multi_word_skill_is_not_missing() {
        let skills = vec![sk("LLM APIs", &[]), sk("RAG", &[]), sk("Python", &[])];
        let t = crate::jd::parse_posting(
            "AI Engineer\n\nRequirements\n- LLM experience\n- RAG\n- Python\n- Kubernetes\n",
            &crate::jd::ParseHints::default(),
        );
        let read = posting_skills(&skills, &t, &KeywordRules::of_skills(&skills));
        assert!(
            !read.overlap.missing_must.iter().any(|m| m == "LLM"),
            "{:?}",
            read.overlap
        );
        assert!(read.overlap.missing_must.iter().any(|m| m == "Kubernetes"));
        assert!(
            read.overlap.have.iter().any(|h| h.skill_id == "llm-apis"),
            "{:?}",
            read.overlap.have
        );
        let llm = read.must.iter().find(|m| m.keyword == "LLM").unwrap();
        assert_eq!(llm.by.map(|s| s.name.as_str()), Some("LLM APIs"));
    }
}
