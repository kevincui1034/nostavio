//! Round 3 (§5.2, decisions): who may arm the gate's allowances, checked on the host's source.
//!
//! - A step allowance (`Browser::allow_step`) is armed in exactly one function,
//!   `run/wizard.rs::arm_step`, called only by `advance` (a control the pure model classified as
//!   `Advance`), `upload_armed` (a file upload and its parse) and `user_step_allowance` (the
//!   user's own presses during takeover with a sign-in or step-help need open) — plus the
//!   zero-window `disarm`.
//! - The one-shot submit allowance (`Browser::allow_submit`) is armed only in `run/submit.rs`,
//!   in `allow_submit` (single page) and `wizard_allow_submit` (wizards), both reached only from
//!   `Effect::AllowSubmit`, which the state machine emits only for the first `IntentWritten`
//!   after a `SubmitApproved` (`nv-core/tests/flow_safety.rs` proves that part).
//! - The takeover service calls `user_step_allowance` and nothing else that arms.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// `(file relative to src, line number, line)` for every line calling `needle`.
fn calls(needle: &str) -> Vec<(String, usize, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let rel = f
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        for (i, line) in text.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("//") {
                continue;
            }
            if t.contains(needle) {
                out.push((rel.clone(), i + 1, t.to_string()));
            }
        }
    }
    out
}

/// The name of the function a line sits in (the nearest `fn` above it).
fn enclosing_fn(file: &str, line: usize) -> String {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file);
    let text = std::fs::read_to_string(src).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    for l in lines[..line].iter().rev() {
        let t = l.trim_start();
        for prefix in [
            "pub async fn ",
            "async fn ",
            "pub fn ",
            "fn ",
            "pub(crate) async fn ",
            "pub(crate) fn ",
        ] {
            if let Some(rest) = t.strip_prefix(prefix) {
                return rest
                    .split(['(', '<'])
                    .next()
                    .unwrap_or_default()
                    .to_string();
            }
        }
    }
    String::new()
}

#[test]
fn only_arm_step_arms_a_step_allowance() {
    let arms: Vec<_> = calls(".allow_step(")
        .into_iter()
        // The browser trait forwarding in the lazy Chrome wrapper is not a caller.
        .filter(|(f, _, l)| {
            !(f == "run/chrome.rs" && l.contains("allow_step(tab, window, max_requests)"))
        })
        .collect();
    assert_eq!(
        arms.len(),
        1,
        "allow_step is called in one place only: {arms:#?}"
    );
    let (file, line, _) = &arms[0];
    assert_eq!(file, "run/wizard.rs");
    assert_eq!(enclosing_fn(file, *line), "arm_step");

    // arm_step's callers: advance, upload_armed, user_step_allowance, and the zero-window disarm.
    let callers: Vec<String> = calls("arm_step(")
        .into_iter()
        .filter(|(_, _, l)| !l.contains("fn arm_step("))
        .map(|(f, n, _)| {
            assert_eq!(f, "run/wizard.rs", "arm_step called outside the driver");
            enclosing_fn(&f, n)
        })
        .collect();
    let mut names = callers.clone();
    names.sort();
    names.dedup();
    assert_eq!(
        names,
        vec!["advance", "disarm", "upload_armed", "user_step_allowance"],
        "{callers:?}"
    );
    // The disarm arms nothing: a zero window and no request.
    let text =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/run/wizard.rs"))
            .unwrap();
    assert!(text.contains("arm_step(ctx, tab, Duration::ZERO, 0, \"disarm\")"));
    // The takeover service reaches it only through user_step_allowance.
    let takeover: Vec<_> = calls("crate::run::wizard::")
        .into_iter()
        .filter(|(f, _, _)| f == "services/takeover.rs")
        .collect();
    assert!(
        takeover
            .iter()
            .all(|(_, _, l)| l.contains("user_step_allowance")),
        "{takeover:#?}"
    );
    assert_eq!(takeover.len(), 1);
}

#[test]
fn only_the_submit_effect_arms_the_submit_allowance() {
    let arms: Vec<_> = calls(".allow_submit(")
        .into_iter()
        .filter(|(f, _, _)| f != "run/chrome.rs")
        .collect();
    let fns: Vec<(String, String)> = arms
        .iter()
        .map(|(f, n, _)| (f.clone(), enclosing_fn(f, *n)))
        .collect();
    assert_eq!(
        fns,
        vec![
            ("run/submit.rs".to_string(), "allow_submit".to_string()),
            (
                "run/submit.rs".to_string(),
                "wizard_allow_submit".to_string()
            ),
        ],
        "{arms:#?}"
    );
    // Both are reached only from the AllowSubmit effect (and the wizard one only from the other).
    let entry: Vec<_> = calls("submit::allow_submit(")
        .into_iter()
        .map(|(f, n, _)| (f.clone(), enclosing_fn(&f, n)))
        .collect();
    for (f, func) in &entry {
        assert_eq!(f, "services/runloop.rs", "{entry:?}");
        assert!(func == "run_job" || func == "execute", "{entry:?}");
    }
    let wiz: Vec<_> = calls("wizard_allow_submit(")
        .into_iter()
        .filter(|(_, _, l)| !l.contains("fn wizard_allow_submit("))
        .map(|(f, n, _)| (f.clone(), enclosing_fn(&f, n)))
        .collect();
    assert_eq!(
        wiz,
        vec![("run/submit.rs".to_string(), "allow_submit".to_string())]
    );
}
