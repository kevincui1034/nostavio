//! nv-core: Nostavio's domain types and pure engine.
//!
//! No IO, no async, no clocks, no randomness: time and ids are passed in. Everything else in the
//! workspace codes against [`types`] (build spec section 4) and the engine functions re-exported
//! here (section 5).
//!
//! Every module is finished and tested. Changes to [`types`], [`flow`]'s enums and the public
//! signatures are cross-crate contract changes.
//!
//! | Module | What | Status |
//! |---|---|---|
//! | [`types`] | the data contract (incl. `Application` run state, `Answer` source/section, `ResumeImport`) | done |
//! | [`text`] | `norm`, `hits`, `covered`, `AliasTable` | done |
//! | [`lexicon`] | technical terms by category | done (data) |
//! | [`jd`] | posting parser, `detect_portal`, `posting_key` | done |
//! | [`skills`] | `skills_in_posting` | done |
//! | [`rank`] | `rank`; round 4: `MatchContext`, the `_with` scorers, the new rule-outs | done |
//! | [`matcher`] | `match_themes`, `target_keywords`, `coverage` | done |
//! | [`bank`] | `harvest`, `seed_bank` | done |
//! | [`tailor`] | the ladder, `apply_gap_bullets`, `held_back_unverified`; round 4: `plan_tailor_fit`, `PageFit` | done |
//! | [`experience`] | round 4: years from the bank's jobs, wanted levels | done |
//! | [`letters`] | `assemble_letter` | done |
//! | [`answers`] | `build_fill_plan` (per answer mode), `match_answer`, `FillRow::to_answer` | done |
//! | [`repo`] | `detect_tech` | done |
//! | [`flow`] | `AppEvent`, `Effect`, `step` (with the usage budget), the well-known need answers | done; round-3 events ignored until owner E |
//! | `demo` | fictional workspace (feature `demo`) | done (round 3 data included) |
//!
//! Round 3 (`nostavio-jobs-portals-build.md` §4). Signatures final; bodies `todo!` unless noted.
//!
//! | Module | What | Owner |
//! |---|---|---|
//! | [`facts`] | `derive`, `seniority_of`, `years_of`, `employment_of`, `country_of`, `sections_of`; `content_hash` (done) | A |
//! | [`geo`] | `location_country`, `canonical_country` (moved, done); `iso_alpha2`, `region_of` | A |
//! | [`rank`] | `breakdown`, `hard_rule_noted`, `score_all`, `freshness_bucket`; `rank_sig` (done) | A |
//! | [`coverage`] | `question_coverage` | C |
//! | [`answer_rules`] | ordered preferences, start, pay, ratings, rows (`reconcile_rows`) | C |
//! | [`portal`] | `detect_portal`, `posting_key` (moved, done); `tenant_of`, `board_from_url`, `profile` (done, empty lexicons) | C |
//! | [`wizard`] | the step model: every type done; `classify_step`, `classify_control`, `decide`... | C |
//! | [`tracking`] | the no-reply rule, tracking patches, CSV rows | B |

pub mod answer_rules;
pub mod answers;
pub mod bank;
pub mod coverage;
/// Round 7: questions the rules cannot answer, asked directly or answered by Automatic mode's own rules.
pub mod direct;
pub mod experience;
pub mod facts;
pub mod flow;
pub mod geo;
/// Round 5, area C: the import review, what applying it writes, and the applied-before mark.
pub mod import_review;
pub mod jd;
pub mod letters;
pub mod lexicon;
pub mod matcher;
pub mod merge;
/// The macOS port: a computer name made safe to show (host chip, pairing).
pub mod names;
pub mod portal;
pub mod rank;
pub mod repo;
pub mod skills;
/// Round 5: the user's changes to the engine's word tables (level words, aliases, topics).
pub mod tables;
pub mod tailor;
pub mod text;
pub mod tracking;
pub mod types;
pub mod wizard;

#[cfg(feature = "demo")]
pub mod demo;

pub use answers::{
    DirectAnswers, FillPlan, FillRow, RowState, build_fill_plan, build_fill_plan_direct,
    match_answer,
};
pub use bank::harvest;
pub use flow::{AppEvent, BUDGET_CONTINUE, BUDGET_STOP, CONSENT_AGREE, CONSENT_SKIP, Effect, step};
pub use jd::{ParseHints, detect_portal, parse_posting, posting_key};
pub use letters::assemble_letter;
pub use matcher::{MatchResult, coverage, match_themes, target_keywords};
pub use rank::rank;
pub use repo::{DetectedTech, ManifestFile, detect_tech};
pub use skills::skills_in_posting;
pub use tailor::{
    PageFit, apply_gap_bullets, apply_overlay, mark_stale, plan_tailor, plan_tailor_fit,
};
pub use text::{covered, hits, norm};
pub use types::*;
