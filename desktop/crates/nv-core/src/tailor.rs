//! The cheapest-step ladder (build spec section 5). Selects from confirmed material only; it
//! cannot write a sentence that is not already in a note or the bank, and it holds back
//! `(verify)` bullets.
//!
//! Invariants, each with a test (`tests/engine_tailor.rs`): under `MySkills` no unconfirmed
//! term appears in a doc; overlay terms appear only in the skills section; a `(verify)` bullet
//! never ships; reuse returns a byte-identical doc; the same inputs give the same plan.
//!
//! Round 4 (`nostavio-port-fixes.md` §3.4): the assembly fills the page deterministically, no
//! AI, by `Settings::assembly` (`AssemblyRules`):
//!
//! 1. Rank the bank's entries and bullets against the posting (bullets by keyword, theme,
//!    metric and bank strength; entries by keyword and theme fit, a real job a little ahead).
//! 2. The jobs the user holds now (`Present`) are always in when `keep_current_jobs` is on,
//!    first, with their best bullet.
//! 3. Entries and bullets are added in rank order (every relevant entry's core of three job or
//!    two project bullets, then their further bullets, then the same for entries the posting
//!    finds nothing in), at most `max_bullets_per_entry` per entry,
//!    while the page test still passes ([`PageFit`]: the host passes one backed by the
//!    renderer's own page count for the active template; [`plan_tailor`] uses the line
//!    estimate). The longest fitting run of additions is found by halving, then EVERY later
//!    addition is tried once, in order (one that does not fit is skipped, the next is tried), so
//!    the assembly stops only when no remaining candidate fits. At most `1 + ceil(log2(n)) + n`
//!    page tests for `n` possible additions ([`max_fit_tests`]). With `fill_page` off, the
//!    additions stop at the core (three bullets a job, two a project, the two or three most
//!    relevant projects), cut back only to fit.
//!
//!    Round 4 correction: the plan says how the page filled ([`FillReport`]): when every
//!    candidate is on the page and its last line ends above the bottom tenth, the bank ran out
//!    of confirmed material (`ran_out_of_material`), with the counts of what the rules kept off
//!    (unconfirmed, `(verify)`, naming an unconfirmed skill, past the per-entry cap). Whether a
//!    bullet is proposed or `(verify)` is read from its own note only (a copy of its text in
//!    another note, such as a repository's proposal for the same project, never hides it).
//! 4. Skills: the posting's matched skills first in each category, then (with
//!    `fill_skill_lines`) the user's other confirmed skills in that category until the line is
//!    full; every category with a skill is kept.
//! 5. Only confirmed bullets (`NoteBullet::confirmed`) and confirmed skills are eligible, in
//!    every mode.
//! 6. Bold goes only on real posting keywords (§3.1), never a domain word.
//! 7. Variety (after a real notes-folder import): a bank may hold several wordings of one
//!    accomplishment (variants written for different targets). Within one entry a bullet is
//!    not a candidate when it is a [`near_duplicate`] of a higher-ranked bullet of that entry
//!    (by `AssemblyRules::variety`), so the variant ranked higher for this posting wins and
//!    the room goes to the entry's other bullets; the skipped ones are counted
//!    (`FillReport::near_duplicates`) and listed in `left_off`. The rule is per entry: the
//!    bullets of two different entries are never compared here.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use crate::jd::{posting_text, term_in};
use crate::lexicon::{self, category_of};
use crate::matcher::{MatchResult, coverage, match_themes};
use crate::skills::{KeywordRules, covering_skill, is_must, skill_covers, spellings};
use crate::text::{covered, norm};
use crate::types::{
    AliasTable, AssemblyRules, Coverage, FillReport, GapBullet, GapFill, GapRequest,
    KeywordOverlay, NoteKind, ProjectNote, ResumeBullet, ResumeDoc, ResumeEducation, ResumeEntry,
    ResumeVersion, Skill, SkillCategory, SkillLine, SkillMatching, SkillSource, TailorInput,
    TailorPlan, TailorStep, Target, WorkspaceView,
};

/// At most this many gap requests per application.
const MAX_GAP_REQUESTS: usize = 2;
/// Page budget in footnote-size lines for Jake's template (the estimate [`EstimateFit`] uses).
pub const PAGE_BUDGET: f64 = 61.0;
const CHARS_PER_LINE: usize = 118;
/// A skills line's width in characters, its label included (Jake's template, one printed line).
const SKILL_LINE_CHARS: usize = 112;
/// A real job's head start over a project of the same relevance.
const JOB_BONUS: f64 = 1.5;
/// The core of an entry when `fill_page` is off: bullets of a job, of a project.
const CORE_JOB_BULLETS: usize = 3;
const CORE_PROJECT_BULLETS: usize = 2;

fn plain(s: &str) -> String {
    s.replace("**", "")
}

fn snippet(s: &str) -> String {
    let p = plain(s);
    if p.chars().count() > 70 {
        format!("{}...", p.chars().take(70).collect::<String>().trim_end())
    } else {
        p
    }
}

// ---------------------------------------------------------------------------------------------
// The page test
// ---------------------------------------------------------------------------------------------

/// "Does this document still fit on one page?" The pure engine cannot render: the host passes
/// one backed by the renderer's page count for the active template.
pub trait PageFit {
    fn fits(&self, doc: &ResumeDoc) -> bool;
    /// Where the document's last line ends, as a share of the page's height (0 the top, 1 the
    /// bottom edge), when this page test can measure it; `None` when it cannot. Read once, on
    /// the finished document, for [`FillReport`].
    fn bottom(&self, doc: &ResumeDoc) -> Option<f64> {
        let _ = doc;
        None
    }
}

impl<F: Fn(&ResumeDoc) -> bool> PageFit for F {
    fn fits(&self, doc: &ResumeDoc) -> bool {
        self(doc)
    }
}

/// The line estimate: [`estimate_lines`] within [`PAGE_BUDGET`].
#[derive(Debug, Clone, Copy, Default)]
pub struct EstimateFit;

impl PageFit for EstimateFit {
    fn fits(&self, doc: &ResumeDoc) -> bool {
        estimate_lines(doc) <= PAGE_BUDGET
    }

    fn bottom(&self, doc: &ResumeDoc) -> Option<f64> {
        Some((estimate_lines(doc) / PAGE_BUDGET).clamp(0.0, 1.0))
    }
}

/// The share of the page the last line must reach for the page to count as full (the bottom
/// tenth).
pub const FULL_PAGE: f64 = 0.9;

/// The most page tests one assembly makes for `n` possible additions:
/// `1 + ceil(log2(n)) + n`. The longest fitting run is found by halving; every addition after
/// it is then tried once (round 4 correction: no addition is left untried while one might still
/// fit), and the finished page is measured once.
pub fn max_fit_tests(n: usize) -> usize {
    let halvings = if n <= 1 {
        0
    } else {
        (usize::BITS - (n - 1).leading_zeros()) as usize
    };
    1 + halvings + n
}

// ---------------------------------------------------------------------------------------------
// The ladder
// ---------------------------------------------------------------------------------------------

/// [`plan_tailor_fit`] with the line estimate as the page test ([`EstimateFit`]).
pub fn plan_tailor(input: &TailorInput<'_>) -> TailorPlan {
    plan_tailor_fit(input, &EstimateFit)
}

/// Plan one application's résumé: Reuse, else Assemble (filling the page against `fit`, the
/// rules in `settings.assembly`), plus `gap_requests` under `MustHavesOnly`, plus the overlay
/// under `AllPostingKeywords`. Never calls AI.
///
/// `K` is the posting's keywords under the user's keyword rules (`settings.match_rules`), with
/// accepted spellings of one skill counted once, topics left out (`fintech`, `observability`:
/// subjects, not skills; they still rank the bullets). `gaps` are the keywords of `K` that no
/// confirmed skill covers and the document does not already contain. `plan.doc` never carries the
/// overlay: `apply_overlay` adds it at render time, per application.
pub fn plan_tailor_fit(input: &TailorInput<'_>, fit: &dyn PageFit) -> TailorPlan {
    let ws = input.ws;
    let aliases = input.aliases;
    // Round 4 correction: topics (`lexicon::TOPICS`) rank bullets but are never skills: not in
    // `K`, so never in the coverage, MISSING, the gaps or the bold.
    let ranked = posting_keywords(input.target, ws, &input.settings.match_rules, aliases);
    let k: Vec<String> = ranked
        .iter()
        .filter(|kw| !lexicon::is_topic(kw))
        .cloned()
        .collect();
    let unconfirmed = unconfirmed_terms(&ws.skills, aliases);

    let candidate = assemble(
        ws,
        input.target,
        &ranked,
        &k,
        aliases,
        &unconfirmed,
        &input.settings.assembly,
        fit,
    );
    let best = coverage(&k, &doc_text(&candidate.doc), aliases);

    // Step 3: reuse the approved version closest to the best the bank can do.
    let reusable = input
        .versions
        .iter()
        .filter(|v| v.is_approved() && !v.stale && v.template == input.settings.template)
        .filter(|v| version_is_clean(v, ws, aliases, &unconfirmed))
        .map(|v| (v, coverage(&k, &doc_text(&v.doc), aliases)))
        .max_by(|(a, ca), (b, cb)| {
            ca.covered
                .len()
                .cmp(&cb.covered.len())
                .then_with(|| a.created.cmp(&b.created))
                .then_with(|| b.id.cmp(&a.id))
        });
    if let Some((v, cov)) = reusable
        && best.covered.len().saturating_sub(cov.covered.len())
            <= usize::from(input.settings.reuse_slack)
    {
        let gaps = gaps_for(&k, &cov, &ws.skills, aliases);
        return TailorPlan {
            step: TailorStep::Reuse,
            version_id: Some(v.id.clone()),
            doc: v.doc.clone(),
            coverage: cov,
            overlay: overlay_for(input, &gaps),
            gaps,
            gap_requests: Vec::new(),
            left_off: Vec::new(),
            fill: FillReport::default(),
            gap_note: None,
        };
    }

    // Step 4: a new version from confirmed material.
    let mut candidate = candidate;
    let mut best = best;
    let mut gaps = gaps_for(&k, &best, &ws.skills, aliases);
    let (gap_requests, gap_note) = if input.settings.gap_fill == GapFill::MustHavesOnly {
        let wanted = gap_requests(ws, input.target, &k, &candidate.doc, aliases);
        // Round 7 correction: a saved, confirmed bullet that says the keyword goes in first.
        let saved = SavedBullets {
            ws,
            k: &k,
            gaps: &gaps,
            unconfirmed: &unconfirmed,
            aliases,
            rules: &input.settings.assembly,
            fit,
        };
        let (doc, wanted, reused) = saved.reuse(candidate.doc, wanted);
        candidate.doc = doc;
        if !reused.is_empty() {
            best = coverage(&k, &doc_text(&candidate.doc), aliases);
            gaps = gaps_for(&k, &best, &ws.skills, aliases);
        }
        let none_left = wanted.is_empty();
        let (asked, note) = room_for_gaps(wanted, &k, &candidate.doc, &candidate.fill, aliases);
        let mut lines: Vec<String> = reused
            .iter()
            .map(|kw| format!("Reused a saved bullet for {kw}; no AI."))
            .collect();
        if !(none_left && !reused.is_empty()) {
            lines.push(note);
        }
        (asked, lines.join(" "))
    } else {
        (
            Vec::new(),
            "No gap bullets asked for: gap filling is off.".to_string(),
        )
    };
    TailorPlan {
        step: TailorStep::Assemble,
        version_id: None,
        doc: candidate.doc,
        coverage: best,
        overlay: overlay_for(input, &gaps),
        gaps,
        gap_requests,
        left_off: candidate.left_off,
        fill: candidate.fill,
        gap_note: Some(Box::new(gap_note)),
    }
}

/// Whether the assembled page has room for one more bullet: measured, its last line ends above
/// the bottom tenth ([`FULL_PAGE`]); not measured, nothing was left off for want of room.
pub fn page_has_room(fill: &FillReport) -> bool {
    match fill.bottom_pct {
        Some(p) => f64::from(p) < FULL_PAGE * 100.0,
        None => fill.did_not_fit == 0,
    }
}

/// Round 5 correction: a gap bullet is asked for only when its required keyword is uncovered
/// (`wanted`, from [`gap_requests`]) AND the page has room, or the bullet would replace a
/// lower-ranked one: a bullet on the page that names none of the posting's keywords `k`, in
/// the gap's own entry first, else (from the bottom up) in an entry that keeps another bullet.
/// Returns the requests to send and the sentence the log says about them.
pub fn room_for_gaps(
    wanted: Vec<GapRequest>,
    k: &[String],
    doc: &ResumeDoc,
    fill: &FillReport,
    aliases: &AliasTable,
) -> (Vec<GapRequest>, String) {
    if wanted.is_empty() {
        return (
            Vec::new(),
            "No gap bullets asked for: every required keyword is covered, or none has a \
             confirmed skill and an entry on the page to write it from."
                .to_string(),
        );
    }
    let names = |r: &[GapRequest]| {
        r.iter()
            .map(|g| g.keyword.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if page_has_room(fill) {
        let note = format!(
            "Gap bullets asked for ({}): required, no bullet says them, and the page has room.",
            names(&wanted)
        );
        return (wanted, note);
    }
    let names_no_keyword = |text: &str| -> bool {
        let t = norm(&plain(text));
        !k.iter().any(|kw| covered(kw, &t, aliases))
    };
    let entries: Vec<&ResumeEntry> = doc.experience.iter().chain(&doc.projects).collect();
    let mut claimed: Vec<String> = Vec::new();
    let mut asked: Vec<GapRequest> = Vec::new();
    let mut dropped: Vec<GapRequest> = Vec::new();
    for mut r in wanted {
        let own = entries
            .iter()
            .filter(|e| e.note_id == r.note_id)
            .flat_map(|e| e.bullets.iter().rev());
        let others = entries
            .iter()
            .rev()
            .filter(|e| e.note_id != r.note_id && e.bullets.len() >= 2)
            .flat_map(|e| e.bullets.iter().rev());
        let pick = own
            .chain(others)
            .find(|b| !claimed.contains(&b.id) && names_no_keyword(&b.text))
            .map(|b| b.id.clone());
        match pick {
            Some(id) => {
                claimed.push(id.clone());
                r.replaces = Some(id);
                asked.push(r);
            }
            None => dropped.push(r),
        }
    }
    let mut note = Vec::new();
    if !asked.is_empty() {
        note.push(format!(
            "Gap bullets asked for ({}): required, no bullet says them; the page is full, so \
             each replaces a bullet that names no posting keyword.",
            names(&asked)
        ));
    }
    if !dropped.is_empty() {
        note.push(format!(
            "No gap bullet asked for ({}): required and uncovered, but the page is full and \
             every bullet on it names a posting keyword.",
            names(&dropped)
        ));
    }
    (asked, note.join(" "))
}

/// `K`: the posting's keywords under the user's keyword rules (their skills, extra and ignored
/// words), with accepted spellings of one skill counted once.
fn posting_keywords(
    target: &Target,
    ws: &WorkspaceView,
    rules: &crate::types::MatchRules,
    aliases: &AliasTable,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for kw in crate::skills::posting_keywords(target, &KeywordRules::new(&ws.skills, rules)) {
        if !out.iter().any(|o| aliases.same(o, &kw)) {
            out.push(kw);
        }
    }
    out
}

/// Spellings of unconfirmed skills that no confirmed skill shares.
fn unconfirmed_terms(skills: &[Skill], aliases: &AliasTable) -> Vec<String> {
    let confirmed: Vec<&str> = skills
        .iter()
        .filter(|s| s.confirmed)
        .flat_map(spellings)
        .collect();
    let mut out: Vec<String> = Vec::new();
    for s in skills.iter().filter(|s| !s.confirmed) {
        for sp in spellings(s) {
            if !confirmed.iter().any(|c| aliases.same(c, sp)) && !out.iter().any(|o| o == sp) {
                out.push(sp.to_string());
            }
        }
    }
    out
}

fn mentions<'a>(text: &str, terms: &'a [String]) -> Option<&'a str> {
    let p = plain(text);
    terms.iter().find(|t| term_in(&p, t)).map(String::as_str)
}

/// A `(verify)` bullet: unverified in its note, or carrying the marker itself.
fn is_unverified(ws: &WorkspaceView, id: &str, text: &str) -> bool {
    let key = norm(&plain(text));
    text.to_lowercase().contains("(verify)")
        || ws.notes.iter().any(|n| {
            n.bullets
                .iter()
                .any(|b| !b.verified && (b.id == id || norm(&plain(&b.text)) == key))
        })
}

/// A proposed bullet (round 4): one the user has not confirmed, in its note, by id or text. It
/// is never used, wherever a copy of it sits (the bank, a stored version).
fn is_unconfirmed(ws: &WorkspaceView, id: &str, text: &str) -> bool {
    let key = norm(&plain(text));
    ws.notes.iter().any(|n| {
        n.bullets
            .iter()
            .any(|b| !b.confirmed && (b.id == id || norm(&plain(&b.text)) == key))
    })
}

/// How many `(verify)` bullets were held back from `doc`: the unverified bullets (in the note,
/// or bank bullets carrying the marker) of the notes and jobs `doc` has entries for. The host
/// sets `DraftChecks::unverified` from this after `nv_render::verify`, which cannot see them in
/// the PDF.
pub fn held_back_unverified(ws: &WorkspaceView, doc: &ResumeDoc) -> u32 {
    let mut ids: Vec<&str> = Vec::new();
    for e in doc.experience.iter().chain(&doc.projects) {
        let note_id = e.note_id.as_str();
        let from_note = ws
            .note(note_id)
            .into_iter()
            .flat_map(|n| &n.bullets)
            .filter(|b| !b.verified || b.text.to_lowercase().contains("(verify)"))
            .map(|b| b.id.as_str());
        let from_bank = ws
            .bank
            .bullets
            .iter()
            .filter(|b| b.project == note_id && b.text.to_lowercase().contains("(verify)"))
            .map(|b| b.id.as_str());
        for id in from_note.chain(from_bank) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    u32::try_from(ids.len()).unwrap_or(u32::MAX)
}

/// An approved version may be reused only if it still holds nothing but confirmed material.
fn version_is_clean(
    v: &ResumeVersion,
    ws: &WorkspaceView,
    aliases: &AliasTable,
    unconfirmed: &[String],
) -> bool {
    let bullets_ok = v
        .doc
        .experience
        .iter()
        .chain(&v.doc.projects)
        .flat_map(|e| &e.bullets)
        .all(|b| {
            !is_unverified(ws, &b.id, &b.text)
                && !is_unconfirmed(ws, &b.id, &b.text)
                && mentions(&b.text, unconfirmed).is_none()
        });
    let skills_ok = v
        .doc
        .skills
        .iter()
        .flat_map(|l| &l.items)
        .all(|i| covering_skill(&ws.skills, i, aliases).is_some());
    bullets_ok && skills_ok
}

fn gaps_for(k: &[String], cov: &Coverage, skills: &[Skill], aliases: &AliasTable) -> Vec<String> {
    k.iter()
        .filter(|kw| {
            !lexicon::is_domain(kw)
                && !cov.covered.contains(kw)
                && covering_skill(skills, kw, aliases).is_none()
        })
        .cloned()
        .collect()
}

fn overlay_for(input: &TailorInput<'_>, gaps: &[String]) -> KeywordOverlay {
    match input.settings.skill_matching {
        SkillMatching::MySkills => KeywordOverlay::default(),
        SkillMatching::AllPostingKeywords => KeywordOverlay {
            added: gaps.to_vec(),
        },
    }
}

/// Round 7 correction: before a gap bullet is asked for, a bullet already saved in the bank
/// (`bank::harvest` keeps approved bullets with the keywords they cover) for an entry on the
/// page that says the keyword is put in, by the assembly rules: added when the entry is under
/// `max_bullets_per_entry`, else in place of a bullet on that entry that names none of the
/// posting's keywords; only when the page still fits. Only confirmed material: a bank bullet
/// that its note holds as proposed or `(verify)`, that names an unconfirmed skill or a gap
/// keyword, or that repeats a bullet already chosen for the entry is never used.
struct SavedBullets<'a> {
    ws: &'a WorkspaceView,
    k: &'a [String],
    gaps: &'a [String],
    unconfirmed: &'a [String],
    aliases: &'a AliasTable,
    rules: &'a AssemblyRules,
    fit: &'a dyn PageFit,
}

impl SavedBullets<'_> {
    /// The doc with the saved bullets placed, the requests still to ask for, and the keywords a
    /// saved bullet answered.
    fn reuse(
        &self,
        mut doc: ResumeDoc,
        wanted: Vec<GapRequest>,
    ) -> (ResumeDoc, Vec<GapRequest>, Vec<String>) {
        let mut left = Vec::new();
        let mut reused = Vec::new();
        for r in wanted {
            match self.place(&doc, &r) {
                Some(next) => {
                    doc = next;
                    reused.push(r.keyword.clone());
                }
                None => left.push(r),
            }
        }
        (doc, left, reused)
    }

    /// The bank bullets that may answer `r`, best first (most of the posting's keywords).
    fn candidates(&self, doc: &ResumeDoc, r: &GapRequest) -> Vec<&crate::types::BankBullet> {
        let Some(note) = self.ws.note(&r.note_id) else {
            return Vec::new();
        };
        let on_page: Vec<String> = doc
            .experience
            .iter()
            .chain(&doc.projects)
            .flat_map(|e| &e.bullets)
            .flat_map(|b| {
                [
                    b.id.clone(),
                    b.bank_id.clone().unwrap_or_default(),
                    norm(&plain(&b.text)),
                ]
            })
            .collect();
        let mut out: Vec<(usize, &crate::types::BankBullet)> = self
            .ws
            .bank
            .bullets
            .iter()
            .filter(|b| b.project == r.note_id)
            .filter(|b| {
                let text = norm(&plain(&b.text));
                !text.trim().is_empty()
                    && !b.text.to_lowercase().contains("(verify)")
                    && !on_page.contains(&b.id)
                    && !on_page.contains(&text)
                    && !note_unverified(note, &b.id, &b.text)
                    && !note_unconfirmed(note, &b.id, &b.text)
                    && mentions(&b.text, self.unconfirmed).is_none()
                    && !self.gaps.iter().any(|g| covered(g, &text, self.aliases))
                    && (covered(&r.keyword, &text, self.aliases)
                        || b.keywords.iter().any(|x| self.aliases.same(x, &r.keyword)))
            })
            .map(|b| {
                let text = norm(&plain(&b.text));
                let n = self
                    .k
                    .iter()
                    .filter(|kw| covered(kw, &text, self.aliases))
                    .count();
                (n, b)
            })
            .collect();
        out.sort_by_key(|x| std::cmp::Reverse(x.0));
        out.into_iter().map(|(_, b)| b).collect()
    }

    /// `doc` with one saved bullet for `r` placed, when one fits.
    fn place(&self, doc: &ResumeDoc, r: &GapRequest) -> Option<ResumeDoc> {
        let max = usize::from(self.rules.max_bullets_per_entry);
        let names_no_keyword = |text: &str| {
            let t = norm(&plain(text));
            !self.k.iter().any(|kw| covered(kw, &t, self.aliases))
        };
        for b in self.candidates(doc, r) {
            let bullet = ResumeBullet {
                id: b.id.clone(),
                text: reaim_bold(&b.text, self.k),
                note_id: r.note_id.clone(),
                bank_id: Some(b.id.clone()),
            };
            let i = doc
                .experience
                .iter()
                .chain(&doc.projects)
                .position(|e| e.note_id == r.note_id)?;
            let n_exp = doc.experience.len();
            let entry = if i < n_exp {
                &doc.experience[i]
            } else {
                &doc.projects[i - n_exp]
            };
            if self.rules.variety > 0
                && entry
                    .bullets
                    .iter()
                    .any(|x| near_duplicate(&x.text, &bullet.text, self.rules.variety))
            {
                continue;
            }
            let with = |change: &dyn Fn(&mut ResumeEntry)| {
                let mut d = doc.clone();
                let e = if i < n_exp {
                    &mut d.experience[i]
                } else {
                    &mut d.projects[i - n_exp]
                };
                change(e);
                d
            };
            if entry.bullets.len() < max {
                let added = with(&|e| e.bullets.push(bullet.clone()));
                if self.fit.fits(&added) {
                    return Some(added);
                }
            }
            // In place of the lowest bullet on the entry that names no posting keyword.
            if let Some(j) = entry
                .bullets
                .iter()
                .rposition(|x| names_no_keyword(&x.text))
            {
                let swapped = with(&|e| e.bullets[j] = bullet.clone());
                if self.fit.fits(&swapped) {
                    return Some(swapped);
                }
            }
        }
        None
    }
}

/// Step 5: must-have keywords a confirmed skill covers and a note in the document supports,
/// but no bullet says. At most two.
fn gap_requests(
    ws: &WorkspaceView,
    target: &Target,
    k: &[String],
    doc: &ResumeDoc,
    aliases: &AliasTable,
) -> Vec<GapRequest> {
    let bullet_text = norm(
        &doc.experience
            .iter()
            .chain(&doc.projects)
            .flat_map(|e| e.bullets.iter().map(|b| plain(&b.text)))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let in_doc: Vec<&str> = doc
        .experience
        .iter()
        .chain(&doc.projects)
        .map(|e| e.note_id.as_str())
        .collect();
    let mut out = Vec::new();
    for kw in k {
        if out.len() >= MAX_GAP_REQUESTS {
            break;
        }
        if lexicon::is_domain(kw)
            || !is_must(target, kw, aliases)
            || covered(kw, &bullet_text, aliases)
        {
            continue;
        }
        let Some(skill) = covering_skill(&ws.skills, kw, aliases) else {
            continue;
        };
        let supports = |n: &ProjectNote| {
            skill
                .sources
                .iter()
                .any(|s| matches!(s, SkillSource::Repo { note_id } if *note_id == n.id))
                || n.tech
                    .iter()
                    .chain(&n.skills)
                    .any(|t| skill_covers(skill, t, aliases))
        };
        let Some(note) = in_doc
            .iter()
            .filter_map(|id| ws.note(id))
            .find(|n| supports(n))
        else {
            continue;
        };
        let mut facts = Vec::new();
        if !note.summary.trim().is_empty() {
            facts.push(note.summary.clone());
        }
        if !note.tech.is_empty() {
            facts.push(format!("Tech: {}", note.tech.join(", ")));
        }
        facts.extend(
            note.bullets
                .iter()
                .filter(|b| b.verified && b.confirmed)
                .take(3)
                .map(|b| plain(&b.text)),
        );
        out.push(GapRequest {
            keyword: kw.clone(),
            note_id: note.id.clone(),
            facts,
            replaces: None,
        });
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Assembling a candidate (port of tailor.ts `tailor`; round 4: filled against the page test)
// ---------------------------------------------------------------------------------------------

struct Scored {
    bullet: ResumeBullet,
    score: f64,
}

struct Candidate {
    doc: ResumeDoc,
    left_off: Vec<String>,
    fill: FillReport,
}

/// What the rules kept off the page before the fill (for `left_off` and [`FillReport`]).
#[derive(Default)]
struct Held {
    /// `left_off` lines for bullets naming an unconfirmed skill.
    lines: Vec<String>,
    unconfirmed: u32,
    unverified: u32,
    names_unconfirmed_skill: u32,
    /// Bullets skipped as near-duplicates of a better one in their entry.
    near_duplicates: u32,
}

/// A bullet of `note` (by id, or by text) is proposed (round 4): the user has not confirmed it.
/// Read from the bullet's own note only.
fn note_unconfirmed(note: &ProjectNote, id: &str, text: &str) -> bool {
    let key = norm(&plain(text));
    note.bullets
        .iter()
        .any(|b| !b.confirmed && (b.id == id || norm(&plain(&b.text)) == key))
}

/// A bullet of `note` (by id, or by text) carries `(verify)`. Read from its own note only.
fn note_unverified(note: &ProjectNote, id: &str, text: &str) -> bool {
    let key = norm(&plain(text));
    text.to_lowercase().contains("(verify)")
        || note
            .bullets
            .iter()
            .any(|b| !b.verified && (b.id == id || norm(&plain(&b.text)) == key))
}

/// Usable bullets for one note, best first: bank bullets (verbatim apart from bold), then the
/// note's own verified bullets not already banked. Only confirmed bullets are usable (a bank
/// copy of a proposed bullet is not); `(verify)` bullets and bullets naming an unconfirmed skill
/// are held back (the latter are reported in `held`). Bold is re-aimed at `bold` only. Whether a
/// bullet is proposed or `(verify)` is read from this note alone.
#[allow(clippy::too_many_arguments)]
fn score_bullets(
    note: &ProjectNote,
    ws: &WorkspaceView,
    k: &[String],
    bold: &[String],
    aliases: &AliasTable,
    matched: &[String],
    unconfirmed: &[String],
    held: &mut Held,
) -> Vec<Scored> {
    held.unconfirmed += note.bullets.iter().filter(|b| !b.confirmed).count() as u32;
    held.unverified += note
        .bullets
        .iter()
        .filter(|b| b.confirmed && (!b.verified || b.text.to_lowercase().contains("(verify)")))
        .count() as u32;
    struct Raw<'a> {
        id: &'a str,
        text: &'a str,
        bank: Option<&'a crate::types::BankBullet>,
    }
    let mut raw: Vec<Raw<'_>> = Vec::new();
    for b in ws.bank.bullets.iter().filter(|b| b.project == note.id) {
        raw.push(Raw {
            id: &b.id,
            text: &b.text,
            bank: Some(b),
        });
    }
    for b in note.bullets.iter().filter(|b| b.verified && b.confirmed) {
        let key = norm(&plain(&b.text));
        let banked = raw
            .iter()
            .any(|r| r.id == b.id || norm(&plain(r.text)) == key);
        if !banked {
            raw.push(Raw {
                id: &b.id,
                text: &b.text,
                bank: None,
            });
        }
    }
    let mut out: Vec<Scored> = Vec::new();
    let mut i = 0usize;
    for r in raw {
        if r.text.trim().is_empty()
            || note_unverified(note, r.id, r.text)
            || note_unconfirmed(note, r.id, r.text)
        {
            continue;
        }
        if let Some(term) = mentions(r.text, unconfirmed) {
            held.names_unconfirmed_skill += 1;
            held.lines.push(format!(
                "{}: \"{}\" (names {term}, not a confirmed skill)",
                note.name,
                snippet(r.text)
            ));
            continue;
        }
        let low = norm(&plain(r.text));
        let kw = k
            .iter()
            .filter(|kw| {
                covered(kw, &low, aliases)
                    || r.bank
                        .is_some_and(|b| b.keywords.iter().any(|x| aliases.same(x, kw)))
            })
            .count();
        let theme_bonus = r.bank.map_or(0, |b| {
            b.themes.iter().filter(|t| matched.contains(t)).count() * 2
        });
        let metric = if r.text.chars().any(|c| c.is_ascii_digit()) {
            0.5
        } else {
            0.0
        };
        let banked = if r.bank.is_some() { 0.5 } else { 0.0 };
        out.push(Scored {
            bullet: ResumeBullet {
                id: r.id.to_string(),
                text: reaim_bold(r.text, bold),
                note_id: note.id.clone(),
                bank_id: r.bank.map(|b| b.id.clone()),
            },
            score: kw as f64 * 1.5 + theme_bonus as f64 + metric + banked - i as f64 * 0.05,
        });
        i += 1;
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

/// How many leading content words two bullets must share to be one accomplishment.
pub const SAME_OPENING_WORDS: usize = 6;

/// Round 6: the fewest built-in vocabulary skills each bullet must name for the shared-stack
/// test of [`near_duplicate`].
pub const SAME_STACK_MIN_SKILLS: usize = 3;
/// The skill sets' Jaccard (percent) at which two bullets build on one stack.
pub const SAME_STACK_SKILL_JACCARD: usize = 75;
/// The content words' Jaccard (percent) two same-stack bullets need to be one accomplishment
/// (under it they describe different things built with the same stack).
pub const SAME_STACK_CONTENT_JACCARD: usize = 25;

/// The built-in vocabulary's skills a bullet names (`lexicon::all_terms`, other spellings
/// folded to their term), lower case. A case-sensitive term (`Go`, `R`) counts only as written.
pub fn vocabulary_skills(text: &str) -> BTreeSet<String> {
    let plain = text.replace("**", "");
    let lower = crate::text::norm(&plain);
    let mut out = BTreeSet::new();
    for (term, _) in crate::lexicon::all_terms() {
        let t = term.to_lowercase();
        let found = crate::text::hits(&lower, &t)
            && (!crate::lexicon::is_case_sensitive(term) || plain.contains(term));
        if found {
            out.insert(t);
        }
    }
    for (alias, term) in crate::lexicon::spellings() {
        if crate::lexicon::is_skill_term(&term)
            && !crate::lexicon::is_case_sensitive(&term)
            && crate::text::hits(&lower, &alias.to_lowercase())
        {
            out.insert(term.to_lowercase());
        }
    }
    out
}

/// Two bullets are wordings of one accomplishment: over their content words
/// ([`crate::text::content_tokens`]: lower case, bold and punctuation removed, function words
/// left out), the token Jaccard is at least `variety` percent, or both open with the same
/// [`SAME_OPENING_WORDS`] content words, or (round 6) they build on one stack and say much the
/// same: each names at least [`SAME_STACK_MIN_SKILLS`] vocabulary skills, the skill sets'
/// Jaccard is at least [`SAME_STACK_SKILL_JACCARD`] percent and the content words' at least
/// [`SAME_STACK_CONTENT_JACCARD`] percent. `variety` 0 switches the rule off (never). The rule
/// is applied within one entry.
pub fn near_duplicate(a: &str, b: &str, variety: u8) -> bool {
    if variety == 0 {
        return false;
    }
    let ta = crate::text::content_tokens(a);
    let tb = crate::text::content_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    if ta.len() >= SAME_OPENING_WORDS
        && tb.len() >= SAME_OPENING_WORDS
        && ta[..SAME_OPENING_WORDS] == tb[..SAME_OPENING_WORDS]
    {
        return true;
    }
    let sa: BTreeSet<&str> = ta.iter().map(String::as_str).collect();
    let sb: BTreeSet<&str> = tb.iter().map(String::as_str).collect();
    let inter = sa.intersection(&sb).count();
    let union = sa.union(&sb).count();
    // inter / union >= variety / 100, in integers.
    if union > 0 && inter * 100 >= usize::from(variety) * union {
        return true;
    }
    // Round 6: the same stack, much the same words.
    if union == 0 || inter * 100 < SAME_STACK_CONTENT_JACCARD * union {
        return false;
    }
    let ka = vocabulary_skills(a);
    let kb = vocabulary_skills(b);
    if ka.len() < SAME_STACK_MIN_SKILLS || kb.len() < SAME_STACK_MIN_SKILLS {
        return false;
    }
    let ki = ka.intersection(&kb).count();
    let ku = ka.union(&kb).count();
    ku > 0 && ki * 100 >= SAME_STACK_SKILL_JACCARD * ku
}

/// An entry's bullets (best first) without the near-duplicates of a better one (the variant
/// ranked higher for the posting stays). Returns the kept bullets and the ones skipped.
fn drop_near_duplicates(bullets: Vec<Scored>, variety: u8) -> (Vec<Scored>, Vec<Scored>) {
    if variety == 0 {
        return (bullets, Vec::new());
    }
    let mut kept: Vec<Scored> = Vec::new();
    let mut skipped: Vec<Scored> = Vec::new();
    for s in bullets {
        if kept
            .iter()
            .any(|k| near_duplicate(&k.bullet.text, &s.bullet.text, variety))
        {
            skipped.push(s);
        } else {
            kept.push(s);
        }
    }
    (kept, skipped)
}

fn note_score(note: &ProjectNote, k: &[String], m: &MatchResult, aliases: &AliasTable) -> f64 {
    let text = norm(
        &std::iter::once(note.summary.clone())
            .chain(note.tech.iter().cloned())
            .chain(note.skills.iter().cloned())
            .chain(note.domains.iter().cloned())
            .chain(
                note.bullets
                    .iter()
                    .filter(|b| b.verified && b.confirmed)
                    .map(|b| plain(&b.text)),
            )
            .collect::<Vec<_>>()
            .join(" "),
    );
    let kw = k.iter().filter(|kw| covered(kw, &text, aliases)).count();
    let theme: usize = m
        .themes
        .iter()
        .filter(|t| t.projects.contains(&note.id))
        .map(|t| t.hits.len())
        .sum();
    kw as f64 + theme as f64 * 1.5
}

fn entry_for(ws: &WorkspaceView, note_id: &str, bullets: Vec<ResumeBullet>) -> ResumeEntry {
    if let Some(job) = ws.identity.experiences.iter().find(|e| e.id == note_id) {
        return ResumeEntry {
            note_id: note_id.to_string(),
            heading: job.company.clone(),
            sub: job.title.clone(),
            dates: job.dates.clone(),
            location: job.location.clone(),
            link: job.link.clone(),
            bullets,
        };
    }
    match ws.note(note_id) {
        Some(n) => ResumeEntry {
            note_id: note_id.to_string(),
            heading: n.name.clone(),
            sub: n.role.clone(),
            dates: n.dates.clone(),
            location: String::new(),
            link: n.link.clone(),
            bullets,
        },
        None => ResumeEntry {
            note_id: note_id.to_string(),
            heading: note_id.to_string(),
            bullets,
            ..ResumeEntry::default()
        },
    }
}

fn pick_coursework(pool: &[String], jd: &str) -> Vec<String> {
    let low = norm(jd);
    let mut scored: Vec<(f64, &String)> = pool
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let words = c
                .to_lowercase()
                .split_whitespace()
                .filter(|w| w.chars().count() > 3 && low.contains(w))
                .count();
            (words as f64 - i as f64 * 0.01, c)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(5).map(|(_, c)| c.clone()).collect()
}

/// The skills section. Per category: confirmed skills the posting asks for first (in posting
/// order, spelled as the posting spells them when the alias table says it is the same skill),
/// then the ones the `notes` evidence (their tech and skills lists, a repository note, the
/// bullets in `bullet_text`), then, when `fill` is on, the user's other confirmed skills; until
/// the line is full ([`SKILL_LINE_CHARS`]). A category with at least one skill is kept.
/// Unconfirmed skills never appear.
fn pick_skills(
    ws: &WorkspaceView,
    notes: &[&ProjectNote],
    bullet_text: &str,
    k: &[String],
    m: &MatchResult,
    aliases: &AliasTable,
    fill: bool,
) -> Vec<SkillLine> {
    let bullet_text = norm(bullet_text);
    let evidenced = |s: &Skill| {
        let names = spellings(s);
        notes.iter().any(|n| {
            n.tech
                .iter()
                .chain(&n.skills)
                .any(|t| names.iter().any(|sp| aliases.same(sp, t)))
                || s.sources
                    .iter()
                    .any(|src| matches!(src, SkillSource::Repo { note_id } if *note_id == n.id))
        }) || names.iter().any(|sp| covered(sp, &bullet_text, aliases))
    };
    let asked_at = |s: &Skill| k.iter().position(|kw| skill_covers(s, kw, aliases));
    let fragment_rank = |s: &Skill| {
        let names = spellings(s);
        m.skills
            .values()
            .flatten()
            .position(|i| names.iter().any(|sp| aliases.same(sp, i)))
            .unwrap_or(usize::MAX)
    };
    // (asked position, not evidenced, theme fragment rank, the user's order, skill)
    let mut chosen: Vec<(Option<usize>, bool, usize, usize, &Skill)> = ws
        .confirmed_skills()
        .enumerate()
        .filter_map(|(order, s)| {
            let asked = asked_at(s);
            let ev = evidenced(s);
            (asked.is_some() || ev || fill).then(|| (asked, !ev, fragment_rank(s), order, s))
        })
        .collect();
    chosen.sort_by_key(|(asked, not_ev, frag, order, _)| {
        (asked.is_none(), *asked, *not_ev, *frag, *order)
    });

    let mut lines: Vec<SkillLine> = Vec::new();
    for cat in SkillCategory::ALL {
        let label = cat.label();
        let mut items: Vec<String> = Vec::new();
        let mut width = label.chars().count() + 2;
        for (_, _, _, _, s) in chosen.iter().filter(|c| c.4.category == cat) {
            let names = spellings(s);
            let spelled = k
                .iter()
                .find(|kw| names.iter().any(|sp| aliases.same(sp, kw)))
                .cloned()
                .unwrap_or_else(|| s.name.clone());
            if items.iter().any(|i| i.eq_ignore_ascii_case(&spelled)) {
                continue;
            }
            let add = spelled.chars().count() + if items.is_empty() { 0 } else { 2 };
            if !items.is_empty() && width + add > SKILL_LINE_CHARS {
                break;
            }
            width += add;
            items.push(spelled);
        }
        if !items.is_empty() {
            lines.push(SkillLine {
                category: label.to_string(),
                items,
            });
        }
    }
    lines
}

/// One job or project that may go on the page.
struct Pool<'a> {
    note: Option<&'a ProjectNote>,
    note_id: String,
    heading: String,
    is_job: bool,
    /// A current job kept by `keep_current_jobs`: always on the page, first.
    forced: bool,
    /// Identity order for jobs, bank order for projects.
    order: usize,
    relevance: f64,
    bullets: Vec<Scored>,
    /// Bullets skipped as near-duplicates of a better one in `bullets` (their texts).
    variants: Vec<String>,
}

/// The job's dates end in `Present` (or `Current`, `Now`, `Ongoing`).
fn is_current(dates: &str) -> bool {
    dates
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| matches!(w, "present" | "current" | "now" | "today" | "ongoing"))
}

/// The document for one choice of bullets (`taken[pool][bullet]`).
fn build_doc(
    ws: &WorkspaceView,
    base: &ResumeDoc,
    pools: &[Pool<'_>],
    taken: &[Vec<bool>],
) -> ResumeDoc {
    let entry = |i: usize| {
        let p = &pools[i];
        let bullets: Vec<ResumeBullet> = p
            .bullets
            .iter()
            .zip(&taken[i])
            .filter(|(_, t)| **t)
            .map(|(s, _)| s.bullet.clone())
            .collect();
        (p.forced || !bullets.is_empty()).then(|| entry_for(ws, &p.note_id, bullets))
    };
    let mut jobs: Vec<(usize, ResumeEntry)> = Vec::new();
    let mut projects: Vec<ResumeEntry> = Vec::new();
    for (i, p) in pools.iter().enumerate() {
        if let Some(e) = entry(i) {
            if p.is_job {
                jobs.push((p.order, e));
            } else {
                projects.push(e);
            }
        }
    }
    // Jobs in the identity's order; projects in rank order (the order of `pools`).
    jobs.sort_by_key(|(o, _)| *o);
    ResumeDoc {
        experience: jobs.into_iter().map(|(_, e)| e).collect(),
        projects,
        ..base.clone()
    }
}

/// The longest run of `seq` that fits, by halving (at most `1 + ceil(log2(n))` page tests; an
/// empty run is assumed to fit), then, when `more` is set, every later addition tried once in
/// order (one that fits is kept, one that does not is skipped and the next is tried), so the
/// result stops only where no remaining addition fits. Adding never shortens the page, so an
/// addition that did not fit never would later. Returns the choice and the additions that
/// did not fit (those after the run, when `more` is off).
fn fill_against(
    ws: &WorkspaceView,
    base: &ResumeDoc,
    pools: &[Pool<'_>],
    seed: &[Vec<bool>],
    seq: &[(usize, usize)],
    fit: &dyn PageFit,
    more: bool,
) -> (Vec<Vec<bool>>, Vec<(usize, usize)>) {
    let with = |n: usize| {
        let mut t = seed.to_vec();
        for &(p, j) in &seq[..n] {
            t[p][j] = true;
        }
        t
    };
    let fits = |t: &[Vec<bool>]| fit.fits(&build_doc(ws, base, pools, t));
    let n = seq.len();
    let all = with(n);
    if n == 0 || fits(&all) {
        return (all, Vec::new());
    }
    // fits(lo) is assumed, fits(n) failed: the answer is in [lo, hi].
    let (mut lo, mut hi) = (0usize, n - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(&with(mid)) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut taken = with(lo);
    // seq[lo] did not fit (the run stops before it).
    let mut rejected: Vec<(usize, usize)> = vec![seq[lo]];
    for &(p, j) in seq.iter().skip(lo + 1) {
        if !more {
            rejected.push((p, j));
            continue;
        }
        let mut t = taken.clone();
        t[p][j] = true;
        if fits(&t) {
            taken = t;
        } else {
            rejected.push((p, j));
        }
    }
    (taken, rejected)
}

/// `ranked`: the posting's keywords with its topics, what ranks the bullets and entries; `k`:
/// the skills among them (`K`), what is bolded and what orders the skills section.
#[allow(clippy::too_many_arguments)]
fn assemble(
    ws: &WorkspaceView,
    target: &Target,
    ranked: &[String],
    k: &[String],
    aliases: &AliasTable,
    unconfirmed: &[String],
    rules: &AssemblyRules,
    fit: &dyn PageFit,
) -> Candidate {
    let jd = posting_text(target);
    let m = match_themes(&ws.bank, &jd);
    let matched: Vec<String> = m.themes.iter().map(|t| t.id.clone()).collect();
    // Bold only real keywords: skills, never a topic.
    let bold: Vec<String> = k.to_vec();
    let mut held = Held::default();
    let max = usize::from(rules.max_bullets_per_entry);

    // 1. Rank the entries and their bullets.
    let mut pools: Vec<Pool<'_>> = Vec::new();
    for (i, job) in ws.identity.experiences.iter().enumerate() {
        let note = ws.note(&job.id);
        let bullets = note.map_or_else(Vec::new, |n| {
            score_bullets(
                n,
                ws,
                ranked,
                &bold,
                aliases,
                &matched,
                unconfirmed,
                &mut held,
            )
        });
        let (bullets, variants) = drop_near_duplicates(bullets, rules.variety);
        held.near_duplicates += u32::try_from(variants.len()).unwrap_or(u32::MAX);
        let forced = rules.keep_current_jobs && is_current(&job.dates);
        if bullets.is_empty() && !forced {
            continue;
        }
        pools.push(Pool {
            note,
            note_id: job.id.clone(),
            heading: job.company.clone(),
            is_job: true,
            forced,
            order: i,
            relevance: note.map_or(0.0, |n| note_score(n, ranked, &m, aliases)) + JOB_BONUS,
            bullets,
            variants: variants.into_iter().map(|s| s.bullet.text).collect(),
        });
    }
    for (i, n) in ws.notes.iter().enumerate().filter(|(_, n)| {
        n.kind == NoteKind::Project && !ws.identity.experiences.iter().any(|e| e.id == n.id)
    }) {
        let bullets = score_bullets(
            n,
            ws,
            ranked,
            &bold,
            aliases,
            &matched,
            unconfirmed,
            &mut held,
        );
        let (bullets, variants) = drop_near_duplicates(bullets, rules.variety);
        held.near_duplicates += u32::try_from(variants.len()).unwrap_or(u32::MAX);
        if !bullets.is_empty() {
            pools.push(Pool {
                note: Some(n),
                note_id: n.id.clone(),
                heading: n.name.clone(),
                is_job: false,
                forced: false,
                order: i,
                relevance: note_score(n, ranked, &m, aliases),
                bullets,
                variants: variants.into_iter().map(|s| s.bullet.text).collect(),
            });
        }
    }
    // Kept current jobs first (in the identity's order), then by relevance, a job before a
    // project, then the original order.
    pools.sort_by(|a, b| {
        b.forced
            .cmp(&a.forced)
            .then_with(|| {
                if a.forced {
                    a.order.cmp(&b.order)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| b.relevance.total_cmp(&a.relevance))
            .then_with(|| b.is_job.cmp(&a.is_job))
            .then_with(|| a.order.cmp(&b.order))
    });

    // The core: three bullets a job, two a project; without `fill_page`, only the two or three
    // most relevant projects (two or more relevant ones: those, at most three; else the first
    // three).
    let core = |p: &Pool<'_>| {
        let c = if p.is_job {
            CORE_JOB_BULLETS
        } else {
            CORE_PROJECT_BULLETS
        };
        c.min(max).min(p.bullets.len())
    };
    let projects: Vec<usize> = (0..pools.len()).filter(|i| !pools[*i].is_job).collect();
    let relevant = projects
        .iter()
        .filter(|i| pools[**i].relevance > 0.0)
        .count();
    let core_projects = if relevant >= 2 {
        relevant.min(3)
    } else {
        projects.len().min(3)
    };
    let allowed = |i: usize| {
        rules.fill_page
            || pools[i].is_job
            || projects
                .iter()
                .position(|p| *p == i)
                .is_some_and(|r| r < core_projects)
    };

    // 2. Kept current jobs start with their best bullet.
    let mut seed: Vec<Vec<bool>> = pools.iter().map(|p| vec![false; p.bullets.len()]).collect();
    for (i, p) in pools.iter().enumerate() {
        if p.forced && max > 0 && !p.bullets.is_empty() {
            seed[i][0] = true;
        }
    }
    // 3. Additions in rank order: every relevant entry's core, then the rest of their bullets
    //    up to the cap; then the same for the entries the posting finds nothing in (a kept
    //    current job is always relevant).
    let relevant_entry =
        |p: &Pool<'_>| p.forced || p.relevance > if p.is_job { JOB_BONUS } else { 0.0 };
    let mut seq: Vec<(usize, usize)> = Vec::new();
    for want in [true, false] {
        let group: Vec<usize> = (0..pools.len())
            .filter(|i| relevant_entry(&pools[*i]) == want && allowed(*i))
            .collect();
        for &i in &group {
            let n = core(&pools[i]);
            seq.extend(
                seed[i]
                    .iter()
                    .take(n)
                    .enumerate()
                    .filter(|(_, seeded)| !**seeded)
                    .map(|(j, _)| (i, j)),
            );
        }
        if rules.fill_page {
            for &i in &group {
                let p = &pools[i];
                for j in core(p)..max.min(p.bullets.len()) {
                    seq.push((i, j));
                }
            }
        }
    }

    // 4. The skills section, fixed while the page fills (it evidences from every candidate).
    let id = &ws.identity;
    let education = id
        .education
        .iter()
        .enumerate()
        .map(|(i, e)| ResumeEducation {
            coursework: if i == 0 {
                pick_coursework(&id.coursework, &jd)
            } else {
                Vec::new()
            },
            ..ResumeEducation::from(e)
        })
        .collect();
    let all_notes: Vec<&ProjectNote> = pools.iter().filter_map(|p| p.note).collect();
    let all_text = pools
        .iter()
        .flat_map(|p| p.bullets.iter().map(|s| plain(&s.bullet.text)))
        .collect::<Vec<_>>()
        .join("\n");
    let mut base = ResumeDoc {
        name: id.name.clone(),
        contact: [&id.phone, &id.email, &id.website, &id.linkedin, &id.github]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .collect(),
        education,
        experience: Vec::new(),
        projects: Vec::new(),
        skills: Vec::new(),
    };
    base.skills = pick_skills(
        ws,
        &all_notes,
        &all_text,
        k,
        &m,
        aliases,
        rules.fill_skill_lines,
    );

    let (taken, rejected) = fill_against(ws, &base, &pools, &seed, &seq, fit, rules.fill_page);
    let mut doc = build_doc(ws, &base, &pools, &taken);
    if !rules.fill_skill_lines {
        // Only what the page now evidences (never longer than before, so it still fits).
        let in_doc: Vec<&ProjectNote> = doc
            .experience
            .iter()
            .chain(&doc.projects)
            .filter_map(|e| ws.note(&e.note_id))
            .collect();
        let text = doc
            .experience
            .iter()
            .chain(&doc.projects)
            .flat_map(|e| e.bullets.iter().map(|b| plain(&b.text)))
            .collect::<Vec<_>>()
            .join("\n");
        doc.skills = pick_skills(ws, &in_doc, &text, k, &m, aliases, false);
    }

    // What did not make the page.
    let mut left_off: Vec<String> = Vec::new();
    for (i, p) in pools.iter().enumerate() {
        let present = p.forced || taken[i].iter().any(|t| *t);
        if !present {
            left_off.push(if p.is_job {
                format!("{} (job not selected)", p.heading)
            } else {
                format!("{} (project not selected)", p.heading)
            });
            continue;
        }
        for &(_, j) in seq.iter().filter(|(pi, j)| *pi == i && !taken[i][*j]) {
            left_off.push(format!(
                "{}: \"{}\"",
                p.heading,
                snippet(&p.bullets[j].bullet.text)
            ));
        }
    }
    // Then what the rules kept off: other wordings of a bullet, bullets naming an unconfirmed
    // skill.
    for p in pools.iter().filter(|p| !p.variants.is_empty()) {
        for v in &p.variants {
            left_off.push(format!(
                "{}: \"{}\" (another wording of a higher-ranked bullet)",
                p.heading,
                snippet(v)
            ));
        }
    }
    left_off.extend(held.lines);

    // How the page filled: the bank ran out when every candidate is on the page and the page
    // is not full (or cannot be measured).
    let over_cap: usize = pools
        .iter()
        .map(|p| p.bullets.len().saturating_sub(max))
        .sum();
    let bottom = fit.bottom(&doc);
    let full = bottom.is_some_and(|b| b >= FULL_PAGE);
    let fill = FillReport {
        ran_out_of_material: rules.fill_page && rejected.is_empty() && !full,
        bottom_pct: bottom.map(|b| (b * 100.0).round().clamp(0.0, 100.0) as u8),
        did_not_fit: u32::try_from(rejected.len()).unwrap_or(u32::MAX),
        unconfirmed: held.unconfirmed,
        unverified: held.unverified,
        names_unconfirmed_skill: held.names_unconfirmed_skill,
        over_cap: u32::try_from(over_cap).unwrap_or(u32::MAX),
        near_duplicates: held.near_duplicates,
    };
    Candidate {
        doc,
        left_off,
        fill,
    }
}

// ---------------------------------------------------------------------------------------------
// Page budget
// ---------------------------------------------------------------------------------------------

/// Rough page budget in footnote-size lines for Jake's template; the renderer measures for real.
pub fn estimate_lines(doc: &ResumeDoc) -> f64 {
    let mut n = 4.0; // name + contact
    let bullets = |e: &ResumeEntry| -> f64 {
        e.bullets
            .iter()
            .map(|b| plain(&b.text).chars().count().div_ceil(CHARS_PER_LINE) as f64)
            .sum()
    };
    if !doc.education.is_empty() {
        n += 1.6
            + doc
                .education
                .iter()
                .map(|e| 2.4 + if e.coursework.is_empty() { 0.0 } else { 1.0 })
                .sum::<f64>();
    }
    if !doc.experience.is_empty() {
        n += 1.6 + doc.experience.iter().map(|e| 2.5 + bullets(e)).sum::<f64>();
    }
    if !doc.projects.is_empty() {
        n += 1.6 + doc.projects.iter().map(|e| 1.4 + bullets(e)).sum::<f64>();
    }
    if !doc.skills.is_empty() {
        n += 1.6 + doc.skills.len() as f64 * 1.15;
    }
    n
}

// ---------------------------------------------------------------------------------------------
// After the plan
// ---------------------------------------------------------------------------------------------

/// Place approved gap bullets into the plan's doc (under their notes), recompute coverage and
/// gaps, set `step = GapFill`. Bullets for notes not in the doc add that note's entry.
///
/// Only bullets answering one of the plan's `gap_requests` (same keyword and note) are placed,
/// and never one that names a gap keyword (that would claim a skill the user has not
/// confirmed) or carries `(verify)`. Answered requests leave `gap_requests`. When nothing is
/// placed the plan comes back unchanged. A note not in the doc gets a proper entry from `ws`
/// (heading, role, dates and link from the note, or from the job when the note is one of the
/// identity's experiences, which go under experience). Coverage is recomputed with `aliases`
/// (pass the same table `plan_tailor` got); keywords already covered stay covered.
pub fn apply_gap_bullets(
    plan: TailorPlan,
    bullets: Vec<GapBullet>,
    ws: &WorkspaceView,
    aliases: &AliasTable,
) -> TailorPlan {
    let mut plan = plan;
    let mut placed = 0;
    for g in bullets {
        let text = g.text.trim();
        if text.is_empty() || text.to_lowercase().contains("(verify)") {
            continue;
        }
        let Some(ri) = plan
            .gap_requests
            .iter()
            .position(|r| r.note_id == g.note_id && r.keyword.eq_ignore_ascii_case(&g.keyword))
        else {
            continue;
        };
        let low = norm(&plain(text));
        if plan.gaps.iter().any(|gap| covered(gap, &low, aliases)) {
            continue;
        }
        let exists = plan
            .doc
            .experience
            .iter()
            .chain(&plan.doc.projects)
            .flat_map(|e| &e.bullets)
            .any(|b| b.id == g.id);
        if exists {
            continue;
        }
        let bullet = ResumeBullet {
            id: g.id.clone(),
            text: text.to_string(),
            note_id: g.note_id.clone(),
            bank_id: None,
        };
        // Round 5 correction: on a full page the gap bullet takes the place of the
        // lower-ranked bullet the request named.
        if let Some(old) = plan.gap_requests[ri].replaces.clone() {
            for e in plan
                .doc
                .experience
                .iter_mut()
                .chain(plan.doc.projects.iter_mut())
            {
                e.bullets.retain(|b| b.id != old);
            }
        }
        let doc = &mut plan.doc;
        if let Some(e) = doc
            .experience
            .iter_mut()
            .chain(doc.projects.iter_mut())
            .find(|e| e.note_id == g.note_id)
        {
            e.bullets.push(bullet);
        } else if ws.identity.experiences.iter().any(|j| j.id == g.note_id) {
            doc.experience.push(entry_for(ws, &g.note_id, vec![bullet]));
        } else {
            doc.projects.push(entry_for(ws, &g.note_id, vec![bullet]));
        }
        plan.gap_requests.remove(ri);
        placed += 1;
    }
    if placed == 0 {
        return plan;
    }
    let text = norm(&doc_text(&plan.doc));
    let (newly, still): (Vec<String>, Vec<String>) = plan
        .coverage
        .missing
        .iter()
        .cloned()
        .partition(|k| covered(k, &text, aliases));
    let mut cov = plan.coverage.clone();
    cov.covered.extend(newly);
    cov.missing = still;
    let total = cov.total();
    cov.pct = if total == 0 {
        0
    } else {
        ((100 * cov.covered.len()) as f64 / total as f64).round() as u8
    };
    plan.gaps.retain(|g| !cov.covered.contains(g));
    plan.overlay.added.retain(|g| !cov.covered.contains(g));
    plan.coverage = cov;
    plan.step = TailorStep::GapFill;
    plan.version_id = None;
    plan
}

/// Append overlay keywords to the matching skills category (lexicon category, else
/// `Tools/Platforms`). Touches the skills section only.
pub fn apply_overlay(doc: &ResumeDoc, overlay: &KeywordOverlay) -> ResumeDoc {
    let mut out = doc.clone();
    let rank = |label: &str| {
        SkillCategory::from_label(label)
            .and_then(|c| SkillCategory::ALL.iter().position(|x| *x == c))
            .unwrap_or(SkillCategory::ALL.len())
    };
    for kw in &overlay.added {
        let kw = kw.trim();
        if kw.is_empty() {
            continue;
        }
        let label = category_of(kw)
            .unwrap_or(SkillCategory::ToolsPlatforms)
            .label();
        if let Some(line) = out.skills.iter_mut().find(|l| l.category == label) {
            if !line.items.iter().any(|i| i.eq_ignore_ascii_case(kw)) {
                line.items.push(kw.to_string());
            }
        } else {
            let at = out
                .skills
                .iter()
                .position(|l| rank(&l.category) > rank(label))
                .unwrap_or(out.skills.len());
            out.skills.insert(
                at,
                SkillLine {
                    category: label.to_string(),
                    items: vec![kw.to_string()],
                },
            );
        }
    }
    out
}

fn find_ascii_ci(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len())
        .find(|&i| hay[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

/// The only edit a reused bullet may receive: move the bold onto the target's words (at most 4).
/// Round 4: a sentence holding none of them carries no bold at all (bold only real keywords).
pub fn reaim_bold(text: &str, keywords: &[String]) -> String {
    let plain_text = plain(text);
    let hay = plain_text.as_bytes();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut sorted: Vec<&String> = keywords.iter().filter(|k| !k.trim().is_empty()).collect();
    sorted.sort_by_key(|k| Reverse(k.chars().count()));
    for k in sorted {
        if spans.len() >= 4 {
            break;
        }
        let kb = k.as_bytes();
        let mut from = 0;
        while let Some(i) = find_ascii_ci(hay, kb, from) {
            let end = i + kb.len();
            let boundary = (i == 0 || !hay[i - 1].is_ascii_alphanumeric())
                && (end >= hay.len() || !hay[end].is_ascii_alphanumeric());
            let overlaps = spans.iter().any(|(s, e)| i < *e && end > *s);
            if boundary
                && !overlaps
                && plain_text.is_char_boundary(i)
                && plain_text.is_char_boundary(end)
            {
                spans.push((i, end));
                break;
            }
            from = end;
        }
    }
    if spans.is_empty() {
        // Round 4: bold goes only on real keywords; with none in the sentence, none is bold.
        return plain_text;
    }
    spans.sort_unstable();
    let mut out = String::with_capacity(plain_text.len() + spans.len() * 4);
    let mut at = 0;
    for (s, e) in spans {
        out.push_str(&plain_text[at..s]);
        out.push_str("**");
        out.push_str(&plain_text[s..e]);
        out.push_str("**");
        at = e;
    }
    out.push_str(&plain_text[at..]);
    out
}

/// Mark versions built on any changed note as stale.
pub fn mark_stale(versions: &mut [ResumeVersion], changed_note_ids: &[String]) {
    for v in versions.iter_mut() {
        if v.note_ids()
            .any(|n| changed_note_ids.iter().any(|c| c == n))
        {
            v.stale = true;
        }
    }
}

/// The document's plain text (bold markers removed), in reading order. Coverage runs on this.
pub fn doc_text(doc: &ResumeDoc) -> String {
    let mut lines: Vec<String> = Vec::new();
    for e in &doc.education {
        lines.push(e.school.clone());
        lines.push(e.degree.clone());
        lines.extend(e.coursework.iter().cloned());
    }
    for e in doc.experience.iter().chain(doc.projects.iter()) {
        lines.push(e.heading.clone());
        lines.push(e.sub.clone());
        lines.extend(e.bullets.iter().map(|b| b.text.replace("**", "")));
    }
    for s in &doc.skills {
        lines.extend(s.items.iter().cloned());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_marks_only_versions_on_changed_notes() {
        let ws = crate::demo::workspace();
        let mut versions = ws.versions.clone();
        let first_note = versions[0].doc.experience[0].note_id.clone();
        mark_stale(&mut versions, &[first_note]);
        assert!(versions.iter().all(|v| v.stale));
        let mut versions = ws.versions.clone();
        mark_stale(&mut versions, &["no-such-note".to_string()]);
        assert!(versions.iter().all(|v| !v.stale));
    }

    #[test]
    fn doc_text_drops_bold() {
        let ws = crate::demo::workspace();
        let t = doc_text(&ws.versions[0].doc);
        assert!(!t.contains("**"));
        assert!(t.contains(&ws.versions[0].doc.experience[0].heading));
    }

    #[test]
    fn reaim_handles_odd_text() {
        assert_eq!(reaim_bold("", &["Rust".into()]), "");
        assert_eq!(
            reaim_bold("Ünïcode then rust", &["Rust".into()]),
            "Ünïcode then **rust**"
        );
        assert_eq!(reaim_bold("x", &["".into(), "longer".into()]), "x");
    }
}
