//! The site's own confirmation signal, and the proof fingerprint. Pure.
//!
//! A submission counts as confirmed only after the submit gate let the request through
//! (`BrowserEvent::SubmitAllowed`) AND the page then shows one of these:
//!
//! - a URL on a confirmation route: a path segment `confirmation`, `thanks`, `thank-you`,
//!   `thank_you`, `thankyou`, `submitted`, `application_confirmation`, `success`, or a query
//!   `submitted=true`; Lever's `/<site>/<id>/thanks` and Greenhouse's `/confirmation` are the
//!   shapes this is written for;
//! - a title or heading (or the first lines of the page text, when the browser can read them)
//!   that states it: "application received", "application submitted", "thank you for applying",
//!   "thanks for your application", "we have received your application"...
//!
//! and none of the failure words (`could not`, `failed`, `error`, `is required`, `try again`).

use sha2::{Digest, Sha256};

use nv_core::Answer;

const URL_SEGMENTS: &[&str] = &[
    "confirmation",
    "confirm",
    "thanks",
    "thank-you",
    "thank_you",
    "thankyou",
    "submitted",
    "application_confirmation",
    "success",
];

const PHRASES: &[&str] = &[
    "application received",
    "application was received",
    "application has been received",
    "application submitted",
    "application was submitted",
    "application has been submitted",
    "application sent",
    "application was sent",
    "application has been sent",
    "thank you for applying",
    "thanks for applying",
    "thank you for your application",
    "thanks for your application",
    "thank you for submitting",
    "thank you for your interest",
    "we have received your application",
    "we've received your application",
    "we received your application",
    "your application is complete",
];

const FAILURES: &[&str] = &[
    "could not",
    "couldn't",
    "failed",
    "error",
    "is required",
    "try again",
    "not submitted",
];

fn words(s: &str) -> String {
    let lower = s.to_lowercase().replace(['\u{2019}', '`'], "'");
    lower
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The URL is on a confirmation route.
pub fn url_confirms(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else {
        return false;
    };
    if !matches!(u.scheme(), "http" | "https") {
        return false;
    }
    let path_hit = u
        .path_segments()
        .into_iter()
        .flatten()
        .any(|s| URL_SEGMENTS.contains(&s.to_ascii_lowercase().as_str()));
    let query_hit = u
        .query_pairs()
        .any(|(k, v)| k.eq_ignore_ascii_case("submitted") && v.eq_ignore_ascii_case("true"));
    path_hit || query_hit
}

/// The text states the application went through (and does not say it failed).
pub fn text_confirms(text: &str) -> bool {
    let t = words(text);
    if t.is_empty() || FAILURES.iter().any(|f| t.contains(f)) {
        return false;
    }
    PHRASES.iter().any(|p| t.contains(p))
}

/// The confirmation signal, as text to quote in the proof, when the page shows one.
/// `texts`: title, headings and the start of the page text, most specific first.
pub fn signal(url: &str, texts: &[&str]) -> Option<String> {
    let failing = texts
        .iter()
        .any(|t| FAILURES.iter().any(|f| words(t).contains(f)) && !text_confirms(t));
    if let Some(t) = texts.iter().find(|t| text_confirms(t)) {
        return Some(short(t.trim(), 200));
    }
    if url_confirms(url) && !failing {
        return Some(
            texts
                .iter()
                .map(|t| t.trim())
                .find(|t| !t.is_empty())
                .map(|t| short(t, 200))
                .unwrap_or_else(|| "Confirmation page".to_string()),
        );
    }
    None
}

/// An application number the page shows (`Application ID: AB-1234`, `Reference #98765`).
pub fn confirmation_id(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    for key in [
        "application number",
        "application id",
        "application #",
        "confirmation number",
        "confirmation #",
        "reference number",
        "reference #",
        "reference",
    ] {
        let Some(at) = lower.find(key) else { continue };
        let rest = &text[at + key.len()..];
        let sep = |c: char| c.is_whitespace() || matches!(c, ':' | '#' | '-');
        let mut rest = rest.trim_start_matches(sep);
        // `Your confirmation number is NV-20010.`: a linking word before the number.
        for word in ["is ", "was ", "IS ", "Is "] {
            if let Some(after) = rest.strip_prefix(word) {
                rest = after.trim_start_matches(sep);
                break;
            }
        }
        let token: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        if token.len() >= 4 && token.chars().any(|c| c.is_ascii_digit()) {
            return Some(token);
        }
    }
    None
}

/// SHA-256 (hex) over the résumé file's hash and the answers sent, in order. Two submissions
/// of the same résumé with the same answers have the same fingerprint.
pub fn fingerprint(resume_sha256: &str, answers: &[Answer]) -> String {
    let mut h = Sha256::new();
    h.update(b"nostavio-proof-v1\n");
    h.update(resume_sha256.as_bytes());
    h.update(b"\n");
    for a in answers {
        h.update(a.question.trim().as_bytes());
        h.update(b"\t");
        h.update(a.answer.trim().as_bytes());
        h.update(b"\n");
    }
    hex::encode(h.finalize())
}

/// Round 3: a wizard's fingerprint: [`fingerprint`] over the résumé's hash joined with the review
/// page's digest (`run::wizard::review_digest`), so the submit click is refused when the review
/// no longer shows what was approved.
pub fn wizard_fingerprint(resume_sha256: &str, review_digest: &str, answers: &[Answer]) -> String {
    fingerprint(&format!("{resume_sha256}\nreview:{review_digest}"), answers)
}

/// Round 3: what a company site's own list page is: its candidate home (a dashboard) or its
/// applications list.
pub fn list_signal(url: &str) -> nv_core::ConfirmSignal {
    let path = reqwest::Url::parse(url)
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_default();
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if matches!(last, "userhome" | "home" | "dashboard" | "candidatehome") {
        nv_core::ConfirmSignal::CandidateHome
    } else {
        nv_core::ConfirmSignal::ApplicationsList
    }
}

/// The first `max` characters.
pub fn short(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().count() > max {
        out.push_str("...");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_shapes() {
        assert!(url_confirms("https://jobs.lever.co/halden/1b2c3d/thanks"));
        assert!(url_confirms(
            "https://boards.greenhouse.io/fernway/jobs/4012345/confirmation"
        ));
        assert!(url_confirms("https://x.example/apply?submitted=true"));
        assert!(!url_confirms(
            "https://boards.greenhouse.io/fernway/jobs/4012345"
        ));
        assert!(text_confirms("Application received"));
        assert!(text_confirms("Thank you for applying to Fernway!"));
        assert!(text_confirms("We've received your application."));
        assert!(!text_confirms("Could not submit. Try again."));
        assert!(!text_confirms("Senior Platform Engineer"));
        assert_eq!(
            signal(
                "http://127.0.0.1:9/x",
                &["Received", "Application received"]
            )
            .as_deref(),
            Some("Application received")
        );
        assert_eq!(
            signal("https://jobs.lever.co/a/b/thanks", &["", "Halden"]).as_deref(),
            Some("Halden")
        );
        assert_eq!(
            signal(
                "https://jobs.lever.co/a/b/thanks",
                &["This field is required"]
            ),
            None
        );
        assert_eq!(
            confirmation_id("Thanks! Your application number: GH-20931.").as_deref(),
            Some("GH-20931")
        );
        assert_eq!(confirmation_id("Thank you for applying."), None);
        // Live walkthrough (Workday-like replica): a linking word before the number.
        assert_eq!(
            confirmation_id(
                "Thank you for applying to Site Reliability Engineer at Pinecrest Logistics. \
                 Your confirmation number is NV-20010."
            )
            .as_deref(),
            Some("NV-20010")
        );
        assert_eq!(confirmation_id("Your reference is pending."), None);
        let a = fingerprint("abc", &[]);
        assert_eq!(a.len(), 64);
        assert_eq!(a, fingerprint("abc", &[]));
        assert_ne!(a, fingerprint("abd", &[]));
        // A wizard's fingerprint changes with the review page.
        let w = wizard_fingerprint("abc", "d1", &[]);
        assert_eq!(w, wizard_fingerprint("abc", "d1", &[]));
        assert_ne!(w, wizard_fingerprint("abc", "d2", &[]));
        assert_ne!(w, a);
    }

    #[test]
    fn list_pages() {
        use nv_core::ConfirmSignal as S;
        assert_eq!(
            list_signal("http://127.0.0.1:9/wd/t/careers/userHome"),
            S::CandidateHome
        );
        assert_eq!(
            list_signal("http://127.0.0.1:9/wd/t/careers/userHome/applications?offset=0"),
            S::ApplicationsList
        );
        assert_eq!(
            list_signal("http://127.0.0.1:9/ic/t/candidate/dashboard"),
            S::CandidateHome
        );
        assert_eq!(
            list_signal("http://127.0.0.1:9/av/t/careers/MyApplications?offset=0&size=10"),
            S::ApplicationsList
        );
    }
}
