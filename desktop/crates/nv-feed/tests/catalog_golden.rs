//! Golden scores for the recorded feed fixtures (round 3, §4.2 "Same numbers"): every fictional
//! fixture posting, parsed and scored under the demo's preferences and skills. The table was
//! recorded from the round-2 parsers and `rank` before either was changed; extending the
//! parsers (new `Posting` fields) and rebuilding the scorer must leave it as it is. Regenerated
//! on purpose in round 4 (`SCORER_VERSION` 2).
//!
//! Regenerate (only with a scorer version bump): `NV_GOLDEN_PRINT=1 cargo test -p nv-feed
//! --features demo --test catalog_golden -- --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::rank::hard_rule;
use nv_core::{BoardRef, Portal, Posting, Timestamp, rank};
use nv_feed::*;

const GH_JOBS: &str = include_str!("../../../fixtures/feed/greenhouse-jobs.json");
const GH_JOB_Q: &str = include_str!("../../../fixtures/feed/greenhouse-job-questions.json");
const GH_JOB_PLAIN: &str = include_str!("../../../fixtures/feed/greenhouse-job-plain.json");
const LV_POSTINGS: &str = include_str!("../../../fixtures/feed/lever-postings.json");
const LV_POSTING: &str = include_str!("../../../fixtures/feed/lever-posting.json");
const AB_BOARD: &str = include_str!("../../../fixtures/feed/ashby-board.json");

fn now() -> Timestamp {
    Timestamp::parse("2026-11-20T12:00:00Z").unwrap()
}

fn board(portal: Portal, slug: &str, company: &str) -> BoardRef {
    BoardRef {
        portal,
        board: slug.into(),
        company: company.into(),
        domain: None,
    }
}

fn postings() -> Vec<Posting> {
    let gh = board(Portal::Greenhouse, "brindlework", "Brindlework");
    let lv = board(Portal::Lever, "quillmarsh", "Quillmarsh");
    let ab = board(Portal::Ashby, "orrowind", "Orrowind");
    let mut all = parse_greenhouse_jobs(GH_JOBS, &gh, now()).unwrap();
    all.push(parse_greenhouse_job(GH_JOB_Q, &gh, now()).unwrap());
    all.push(parse_greenhouse_job(GH_JOB_PLAIN, &gh, now()).unwrap());
    all.extend(parse_lever_postings(LV_POSTINGS, &lv, now()).unwrap());
    all.push(parse_lever_posting(LV_POSTING, &lv, now()).unwrap());
    all.extend(parse_ashby_board(AB_BOARD, &ab, now()).unwrap());
    all
}

fn table() -> String {
    let ws = nv_core::demo::workspace();
    let mut sets = vec![(
        "demo",
        ws.settings.preferences.clone(),
        ws.view.skills.clone(),
    )];
    let mut open = ws.settings.preferences.clone();
    open.work_modes.clear();
    open.relocate = true;
    sets.push(("open", open, ws.view.skills.clone()));
    let mut out = String::new();
    for (name, prefs, skills) in sets {
        for p in postings() {
            let line = match hard_rule(&p, &prefs) {
                Some(r) => format!("{name}|{}|ruled {r:?}", p.key),
                None => {
                    let r = &rank(std::slice::from_ref(&p), &prefs, &skills, now())[0];
                    format!(
                        "{name}|{}|{:.2}|{}|{}",
                        p.key,
                        r.score,
                        r.fit,
                        r.reasons.join(",")
                    )
                }
            };
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

const GOLDEN: &str = include_str!("catalog_golden.txt");

#[test]
fn fixture_scores_are_unchanged() {
    let got = table();
    if std::env::var_os("NV_GOLDEN_PRINT").is_some() {
        eprintln!("{got}");
        return;
    }
    let want: Vec<&str> = GOLDEN.lines().filter(|l| !l.is_empty()).collect();
    let got: Vec<&str> = got.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(got, want);
}

/// `score_all` over the derived facts agrees with the table for every fixture posting.
#[test]
fn fixture_scores_through_score_all() {
    let ws = nv_core::demo::workspace();
    let prefs = ws.settings.preferences.clone();
    let all = postings();
    let facts: Vec<_> = all
        .iter()
        .map(|p| {
            let t = nv_core::parse_posting(&p.description, &nv_core::ParseHints::default());
            nv_core::facts::derive(p, &t)
        })
        .collect();
    let rows: Vec<_> = all
        .iter()
        .zip(&facts)
        .map(|(posting, facts)| nv_core::rank::ScoreInput { posting, facts })
        .collect();
    let scores = nv_core::rank::score_all(&rows, &prefs, &ws.view.skills, now());
    let want: Vec<&str> = GOLDEN.lines().filter(|l| l.starts_with("demo|")).collect();
    for ((p, s), w) in all.iter().zip(&scores).zip(&want) {
        let line = match s.hard_rule {
            Some(r) => format!("demo|{}|ruled {r:?}", p.key),
            None => format!(
                "demo|{}|{:.2}|{}|{}",
                p.key,
                s.score,
                s.fit,
                s.reasons.join(",")
            ),
        };
        assert_eq!(&line, w);
    }
}
