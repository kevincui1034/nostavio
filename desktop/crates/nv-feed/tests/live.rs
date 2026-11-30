//! Opt-in tests against the real boards. Run by hand:
//! `cargo test -p nv-feed --features demo --test live -- --ignored --nocapture`

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::{Portal, Posting, Timestamp};
use nv_feed::*;

const BOARDS: &str = include_str!("../../../fixtures/boards.json");

/// The invariants every parsed posting keeps.
fn check(p: &Posting) {
    assert!(!p.role.trim().is_empty(), "{}: empty role", p.key);
    assert!(
        is_slug(&p.key.board) && is_slug(&p.key.id),
        "{}: bad key",
        p.key
    );
    assert_eq!(p.key.board, p.key.board.to_ascii_lowercase(), "{}", p.key);
    assert_eq!(
        p.key.to_string().parse::<nv_core::PostingKey>().as_ref(),
        Ok(&p.key)
    );
    assert!(p.url.starts_with("https://"), "{}: {}", p.key, p.url);
    let d = &p.description;
    let tag = regex::Regex::new(r"</?[a-zA-Z][a-zA-Z0-9]*(\s[^>]*)?/?>").unwrap();
    assert!(
        !tag.is_match(d),
        "{}: tag in description: {:?}",
        p.key,
        tag.find(d)
    );
    for ent in ["&lt;", "&gt;", "&amp;", "&nbsp;", "&quot;"] {
        assert!(!d.contains(ent), "{}: `{ent}` in description", p.key);
    }
}

#[tokio::test]
#[ignore = "live: makes 2 GET requests to public board APIs"]
async fn live_sweep_two_boards() {
    let boards = load_boards(BOARDS).unwrap();
    // Two small boards on two systems.
    let pick: Vec<_> = boards
        .into_iter()
        .filter(|b| {
            (b.portal == Portal::Greenhouse && b.board == "discord")
                || (b.portal == Portal::Ashby && b.board == "posthog")
        })
        .collect();
    assert_eq!(pick.len(), 2);
    let feed = HttpFeed::new().unwrap();
    let report = sweep(&feed, &pick, Timestamp::now()).await;
    for f in &report.failed_boards {
        eprintln!("failed: {}:{} {}", f.board.portal, f.board.board, f.error);
    }
    assert!(report.failed_boards.is_empty());
    assert_eq!(report.swept.len(), 2);
    assert!(!report.postings.is_empty());
    for p in &report.postings {
        check(p);
    }
    let with_comp = report.postings.iter().filter(|p| p.comp.is_some()).count();
    let with_mode = report
        .postings
        .iter()
        .filter(|p| p.work_mode.is_some())
        .count();
    eprintln!(
        "live: {} postings, {} skipped, {} with pay, {} with work mode",
        report.postings.len(),
        report.skipped,
        with_comp,
        with_mode
    );
}

/// Parses saved raw API responses (kept outside the repo; never committed) and checks the same
/// invariants. `NV_FEED_RAW_DIR` holds files named `gh-<board>.json`, `ghq-<board>.json`,
/// `lv-<board>.json`, `ab-<board>.json`. No network.
#[test]
#[ignore = "needs NV_FEED_RAW_DIR with saved responses"]
fn saved_raw_responses_parse() {
    let Ok(dir) = std::env::var("NV_FEED_RAW_DIR") else {
        eprintln!("NV_FEED_RAW_DIR not set");
        return;
    };
    let now = Timestamp::now();
    let mut total = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let Some((kind, slug)) = name.split_once('-') else {
            continue;
        };
        let body = std::fs::read_to_string(&path).unwrap();
        let portal = match kind {
            "gh" | "ghq" | "ghp" => Portal::Greenhouse,
            "lv" | "lvone" => Portal::Lever,
            "ab" => Portal::Ashby,
            _ => continue,
        };
        let b = nv_core::BoardRef {
            portal,
            board: slug.into(),
            company: String::new(),
            domain: None,
        };
        let (postings, skipped) = match kind {
            "ghq" if slug == "missing" => continue,
            "ghq" => match parse_greenhouse_job(&body, &b, now) {
                Ok(p) => (vec![p], 0),
                // A request without an id answers the list.
                Err(_) => {
                    let l = greenhouse_listing(&body, &b, now).unwrap();
                    (l.postings, l.skipped)
                }
            },
            "lvone" => (vec![parse_lever_posting(&body, &b, now).unwrap()], 0),
            "gh" | "ghp" => {
                let l = greenhouse_listing(&body, &b, now).unwrap();
                (l.postings, l.skipped)
            }
            "lv" => match lever_listing(&body, &b, now) {
                Ok(l) => (l.postings, l.skipped),
                Err(e) => {
                    eprintln!("{name}: {e}");
                    continue;
                }
            },
            _ => {
                let l = ashby_listing(&body, &b, now).unwrap();
                (l.postings, l.skipped)
            }
        };
        for p in &postings {
            check(p);
        }
        let comp = postings.iter().filter(|p| p.comp.is_some()).count();
        let mode = postings.iter().filter(|p| p.work_mode.is_some()).count();
        let q: usize = postings.iter().map(|p| p.questions.len()).sum();
        eprintln!(
            "{name}: {} postings, {skipped} skipped, {comp} pay, {mode} mode, {q} questions",
            postings.len()
        );
        // Real boards do carry the odd unusable entry (an empty title); never more than a few.
        assert!(
            skipped <= postings.len() / 50 + 1,
            "{name}: {skipped} skipped"
        );
        total += postings.len();
    }
    eprintln!("total {total}");
}
