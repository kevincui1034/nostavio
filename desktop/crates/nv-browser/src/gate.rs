//! The submit gate's rules, kept pure so they can be tested without a browser.
//!
//! Every tab Nostavio opens has `Fetch.enable` on from before its first navigation, pausing
//! every request that can carry a body (resource types in [`FETCH_RESOURCE_TYPES`]; scripts,
//! images, styles, fonts and media are always GET and are not paused). Each paused request is
//! put through [`classify`]:
//!
//! - `GET`, `HEAD` and `OPTIONS` always pass.
//! - Any other method is **gated** when one of these holds:
//!   1. the URL matches a known submit endpoint ([`crate::submit_patterns`] for Greenhouse and
//!      Lever, plus any extra patterns the caller added);
//!   2. it is a document navigation (a form `POST`, in the tab, a frame or a popup it opened);
//!   3. its body is `multipart/form-data` or `application/x-www-form-urlencoded` (a `fetch` or
//!      XHR posting a `FormData` or form fields), to any host;
//!   4. it goes to the same site as the tab's page and its path reads like a submission
//!      (`apply`, `application`, `submit`, `candidate`, `job`, `career`, `form`).
//!
//! A gated request is failed unless the tab holds an allowance (see `allow_submit`), and
//! (round 8) the request goes to the tab's own pinned site ([`allowance_applies`]): a held
//! request to any other site stays held and is reported (`SubmitBlocked`) while the allowance
//! waits for the site's own submit.
//!
//! **Limits, plainly.** Rules 2 to 4 are a heuristic for sites without known patterns. They do
//! not catch: a JSON (or other non-form) `POST` to another site; a JSON `POST` to the same site
//! on a path without those words; WebSocket or WebRTC traffic; a service worker's own
//! background requests (tabs bypass service workers for their own requests, but a worker can
//! still send on its own); a submission made with `GET`. This is why unknown sites never get an
//! automatic submit: the host leaves the final click to the user, and the gate is a backstop.
//! They can also block more than the submit (an autosave or a résumé pre-upload sent as
//! multipart); those show up as `SubmitBlocked` events with their URL.
//!
//! # Round 3: wizard steps (`nostavio-jobs-portals-build.md` §5.2)
//!
//! [`classify`] is unchanged for every existing caller. Multi-step portals use
//! [`classify_with_policy`] with the tab's [`GatePolicy`]. Order for a non-GET request:
//!
//! 1. it matches a known submit endpoint, `policy.submit`, or its body carries a
//!    `policy.submit_body` marker: **gated**; only the one-shot submit allowance passes it, never
//!    a step allowance;
//! 2. it matches `policy.step_pass`: [`GateVerdict::StepSave`] (passes);
//! 3. it matches today's heuristics (rules 2 to 4 above): `StepSave` only while a step
//!    allowance is live (same site, inside its window, under its request cap), else gated;
//! 4. otherwise it passes as today.
//!
//! The step allowance is armed only by the host's wizard driver, around a control the pure model
//! classified as `Advance` (or a file upload); never during an agent run or a takeover.

/// Resource types paused by `Fetch.enable` (the ones that can carry a non-GET body).
pub const FETCH_RESOURCE_TYPES: &[&str] =
    &["Document", "XHR", "Fetch", "Ping", "Other", "EventSource"];

/// Greenhouse application endpoints: the classic hosted board (`boards.greenhouse.io`), the
/// newer job board (`job-boards.greenhouse.io`), their EU hosts, the embedded board
/// (`/embed/job_app`), and the job board API's application `POST`
/// (`boards-api.greenhouse.io/v1/boards/{board}/jobs/{id}`). Only non-GET requests are gated,
/// so these may be broad.
pub const GREENHOUSE_SUBMIT: &[&str] = &[
    "*://boards.greenhouse.io/*/jobs/*",
    "*://boards.eu.greenhouse.io/*/jobs/*",
    "*://job-boards.greenhouse.io/*/jobs/*",
    "*://job-boards.eu.greenhouse.io/*/jobs/*",
    "*://boards.greenhouse.io/embed/job_app*",
    "*://boards.eu.greenhouse.io/embed/job_app*",
    "*://job-boards.greenhouse.io/embed/job_app*",
    "*://job-boards.eu.greenhouse.io/embed/job_app*",
    "*://boards-api.greenhouse.io/v1/boards/*/jobs/*",
    "*://boards-api.eu.greenhouse.io/v1/boards/*/jobs/*",
];

/// Lever application endpoints: the hosted apply form (`jobs.lever.co/{site}/{id}/apply`,
/// and the EU host) and the postings API's apply `POST` (`api.lever.co/v0/postings/...`).
pub const LEVER_SUBMIT: &[&str] = &[
    "*://jobs.lever.co/*/apply*",
    "*://jobs.eu.lever.co/*/apply*",
    "*://api.lever.co/v0/postings/*",
    "*://api.eu.lever.co/v0/postings/*",
];

const SUBMIT_WORDS: &[&str] = &[
    "apply",
    "application",
    "submit",
    "candidate",
    "job",
    "career",
    "form",
];

/// Why the gate held a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GateReason {
    /// Matches a known submit endpoint pattern.
    KnownEndpoint,
    /// A non-GET document navigation (a form post).
    FormNavigation,
    /// A form-encoded or multipart body.
    FormBody,
    /// Same site as the page, on a path that reads like a submission.
    SameSiteSubmit,
    /// Matches the tab policy's `submit` patterns (round 3).
    PolicySubmit,
    /// The body carries one of the tab policy's `submit_body` markers (round 3).
    SubmitBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GateVerdict {
    Pass,
    /// A wizard step's save: it passes, is reported as `BrowserEvent::StepPassed` (method and
    /// path shape only) and counts against a live step allowance. Only [`classify_with_policy`]
    /// returns it.
    StepSave,
    Gate(GateReason),
}

/// One tab's gate patterns for a multi-step portal (globs with `Fetch.RequestPattern`
/// semantics, see [`glob_match`]; body markers are plain substrings). Empty: today's rules.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GatePolicy {
    /// The final submit's endpoints: only the one-shot submit allowance passes them.
    pub submit: Vec<String>,
    /// Step-save endpoints that always pass.
    pub step_pass: Vec<String>,
    /// Body markers that make any request a submit (`"action":"submit"`).
    pub submit_body: Vec<String>,
}

impl GatePolicy {
    /// The policy a portal family's profile states (`nv_core::portal::profile`).
    pub fn from_profile(p: &nv_core::portal::PortalProfile) -> GatePolicy {
        let own = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        GatePolicy {
            submit: own(p.gate_submit),
            step_pass: own(p.gate_step_pass),
            submit_body: own(p.gate_submit_body),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.submit.is_empty() && self.step_pass.is_empty() && self.submit_body.is_empty()
    }
}

/// [`classify`] with a tab's [`GatePolicy`] and whether a step allowance is live for this
/// request (the caller checks same site, window and cap). `body` is the request's post data when
/// the browser exposes it. See the module docs for the order.
pub fn classify_with_policy(
    req: &GateRequest<'_>,
    body: Option<&str>,
    extra_patterns: &[String],
    policy: &GatePolicy,
    step_live: bool,
) -> GateVerdict {
    let method = req.method.to_ascii_uppercase();
    if matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS") {
        return GateVerdict::Pass;
    }
    let today = classify(req, extra_patterns);
    // 1. Submissions: only the one-shot submit allowance.
    if today == GateVerdict::Gate(GateReason::KnownEndpoint) {
        return today;
    }
    if policy.submit.iter().any(|p| glob_match(p, req.url)) {
        return GateVerdict::Gate(GateReason::PolicySubmit);
    }
    if let Some(b) = body
        && policy
            .submit_body
            .iter()
            .any(|m| !m.is_empty() && b.contains(m.as_str()))
    {
        return GateVerdict::Gate(GateReason::SubmitBody);
    }
    // 2. Known step saves.
    if policy.step_pass.iter().any(|p| glob_match(p, req.url)) {
        return GateVerdict::StepSave;
    }
    // 3. Today's heuristics: a step save only under a live step allowance.
    match today {
        GateVerdict::Gate(_) if step_live => GateVerdict::StepSave,
        // 4. Everything else as today.
        other => other,
    }
}

/// The most body bytes the gate reads to look for `submit_body` markers. A longer body counts as
/// unreadable (the unread part could hold a marker).
pub const BODY_SCAN_MAX: usize = 1 << 20;

/// A paused request's body as the gate could read it (`Fetch.requestPaused`'s `postData` and
/// `postDataEntries`). Never logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PausedBody {
    /// No body.
    None,
    /// The readable text: the raw bytes (lossy UTF-8), then for form bodies each text field as
    /// `name=value` (multipart parts without a file name, URL-encoded pairs decoded), so a marker
    /// like `action=submit` is found whatever the encoding. File parts are not readable and are
    /// skipped (Chrome does not hand them over).
    Text(String),
    /// The browser says there is a body but gave none of it, or it is longer than
    /// [`BODY_SCAN_MAX`]: it may hold a marker the gate cannot see.
    Unreadable,
}

impl PausedBody {
    pub fn text(&self) -> Option<&str> {
        match self {
            PausedBody::Text(t) => Some(t),
            _ => None,
        }
    }
}

/// Read a `Fetch.requestPaused` `request` object's body (see [`PausedBody`]).
pub fn body_of(request: &serde_json::Value, content_type: Option<&str>) -> PausedBody {
    use base64::Engine as _;
    let mut raw: Vec<u8> = Vec::new();
    let mut any = false;
    if let Some(entries) = request.get("postDataEntries").and_then(|e| e.as_array()) {
        for e in entries {
            // An entry without bytes is a file or blob element: not readable here.
            let Some(b) = e.get("bytes").and_then(|b| b.as_str()) else {
                continue;
            };
            any = true;
            match base64::engine::general_purpose::STANDARD.decode(b) {
                Ok(bytes) => raw.extend_from_slice(&bytes),
                Err(_) => return PausedBody::Unreadable,
            }
            if raw.len() > BODY_SCAN_MAX {
                return PausedBody::Unreadable;
            }
        }
        if any {
            return text_body(&raw, content_type);
        }
        if let Some(p) = request.get("postData").and_then(|p| p.as_str()) {
            return text_body(p.as_bytes(), content_type);
        }
        let multipart =
            content_type.is_some_and(|c| c.to_ascii_lowercase().starts_with("multipart/form-data"));
        // Only file elements in a multipart body: no text part to read. Anything else with no
        // readable entry is unreadable.
        return if multipart && !entries.is_empty() {
            PausedBody::Text(String::new())
        } else {
            PausedBody::Unreadable
        };
    }
    if let Some(p) = request.get("postData").and_then(|p| p.as_str()) {
        return text_body(p.as_bytes(), content_type);
    }
    if request.get("hasPostData").and_then(|h| h.as_bool()) == Some(true) {
        return PausedBody::Unreadable;
    }
    PausedBody::None
}

fn text_body(raw: &[u8], content_type: Option<&str>) -> PausedBody {
    if raw.len() > BODY_SCAN_MAX {
        return PausedBody::Unreadable;
    }
    let mut text = String::from_utf8_lossy(raw).into_owned();
    let ct = content_type.unwrap_or("").to_ascii_lowercase();
    if ct.starts_with("application/x-www-form-urlencoded") {
        let pairs: Vec<String> = url::form_urlencoded::parse(raw)
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        text.push('\n');
        text.push_str(&pairs.join("&"));
    } else if ct.starts_with("multipart/form-data")
        && let Some(boundary) = boundary_of(&ct, content_type.unwrap_or(""))
    {
        let pairs = multipart_text_fields(&text, &boundary);
        text.push('\n');
        text.push_str(&pairs.join("&"));
    }
    PausedBody::Text(text)
}

/// The multipart boundary, with its original case (`ct` is lower case, `original` is not).
fn boundary_of(ct: &str, original: &str) -> Option<String> {
    let at = ct.find("boundary=")? + "boundary=".len();
    let b = original
        .get(at..)?
        .split(';')
        .next()?
        .trim()
        .trim_matches('"');
    (!b.is_empty()).then(|| b.to_string())
}

/// `name=value` for every multipart part without a file name.
fn multipart_text_fields(body: &str, boundary: &str) -> Vec<String> {
    let sep = format!("--{boundary}");
    body.split(sep.as_str())
        .filter_map(|part| {
            let (head, value) = part.split_once("\r\n\r\n")?;
            let disp = head
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-disposition"))?;
            if disp.to_ascii_lowercase().contains("filename=") {
                return None;
            }
            let name = disp.split("name=\"").nth(1)?.split('"').next()?;
            Some(format!("{name}={}", value.trim_end_matches("\r\n")))
        })
        .collect()
}

/// The gate's verdict for a paused request: [`classify_with_policy`] on the readable body, with
/// one more rule first: when the policy has `submit_body` markers and the body cannot be read
/// (or is too long to read whole), the request is a submit (`SubmitBody`), since a marker may
/// hide in it. With an empty policy this is [`classify_with_policy`] exactly (and so
/// [`classify`]).
pub fn classify_paused(
    req: &GateRequest<'_>,
    body: &PausedBody,
    extra_patterns: &[String],
    policy: &GatePolicy,
    step_live: bool,
) -> GateVerdict {
    let method = req.method.to_ascii_uppercase();
    if matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS") {
        return GateVerdict::Pass;
    }
    if *body == PausedBody::Unreadable && policy.submit_body.iter().any(|m| !m.is_empty()) {
        return GateVerdict::Gate(GateReason::SubmitBody);
    }
    classify_with_policy(req, body.text(), extra_patterns, policy, step_live)
}

/// The reasons today's heuristics give (rules 2 to 4 of [`classify`]): the ones a live step
/// allowance may pass as a step save. The others (a known endpoint, a policy submit pattern, a
/// body marker) are submits: only the one-shot submit allowance passes them.
pub fn is_heuristic(reason: GateReason) -> bool {
    matches!(
        reason,
        GateReason::FormNavigation | GateReason::FormBody | GateReason::SameSiteSubmit
    )
}

/// A URL's path with ids replaced (`/wd/acme/step/2f9c1e` -> `/wd/acme/step/{id}`): a segment
/// with a digit (letters, digits, `-`, `_` only) or a long hex run becomes `{id}`; no query, no
/// host. For `StepPassed` and the host's `Endpoint` notes.
pub fn path_shape(url: &str) -> String {
    let Ok(u) = url::Url::parse(url) else {
        return String::new();
    };
    let segs: Vec<String> = u
        .path_segments()
        .map(|s| {
            s.map(|seg| {
                let has_digit = seg.chars().any(|c| c.is_ascii_digit());
                let plain = seg
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                let hexish =
                    seg.len() >= 8 && seg.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
                if (has_digit && plain) || hexish {
                    "{id}".to_string()
                } else {
                    seg.to_string()
                }
            })
            .collect()
        })
        .unwrap_or_default();
    format!("/{}", segs.join("/"))
}

/// One paused request, as the gate sees it.
#[derive(Debug, Clone, Copy)]
pub struct GateRequest<'a> {
    pub url: &'a str,
    pub method: &'a str,
    /// CDP `Network.ResourceType` (`Document`, `XHR`, `Fetch`, ...).
    pub resource_type: &'a str,
    pub content_type: Option<&'a str>,
    /// The tab's top-level page URL.
    pub top_url: &'a str,
}

/// Decide whether a paused request is a submission the gate must hold.
pub fn classify(req: &GateRequest<'_>, extra_patterns: &[String]) -> GateVerdict {
    let method = req.method.to_ascii_uppercase();
    if matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS") {
        return GateVerdict::Pass;
    }
    let known = crate::submit_patterns(nv_core::Portal::Greenhouse)
        .iter()
        .chain(crate::submit_patterns(nv_core::Portal::Lever))
        .copied()
        .chain(extra_patterns.iter().map(String::as_str))
        .any(|p| glob_match(p, req.url));
    if known {
        return GateVerdict::Gate(GateReason::KnownEndpoint);
    }
    if req.resource_type.eq_ignore_ascii_case("Document") {
        return GateVerdict::Gate(GateReason::FormNavigation);
    }
    if let Some(ct) = req.content_type {
        let ct = ct.to_ascii_lowercase();
        if ct.starts_with("multipart/form-data")
            || ct.starts_with("application/x-www-form-urlencoded")
        {
            return GateVerdict::Gate(GateReason::FormBody);
        }
    }
    if let (Ok(u), Ok(top)) = (url::Url::parse(req.url), url::Url::parse(req.top_url))
        && let (Some(h), Some(th)) = (u.host_str(), top.host_str())
        && site_of(h) == site_of(th)
    {
        let path = u.path().to_ascii_lowercase();
        if SUBMIT_WORDS.iter().any(|w| path.contains(w)) {
            return GateVerdict::Gate(GateReason::SameSiteSubmit);
        }
    }
    GateVerdict::Pass
}

/// The registrable part of a host, approximately: an IP address as is, otherwise the last two
/// labels (three for `co.uk`-style suffixes). Good enough to tell a page's own API host from a
/// third party; it is not the public suffix list. (`nv_core::portal::site_of`, which the site
/// pin uses too.)
pub fn site_of(host: &str) -> String {
    nv_core::portal::site_of(host)
}

/// Round 8 (B4b): may a held submit-looking request spend the tab's one-shot submit allowance?
/// Only one to the tab's own site ([`crate::SitePin::allows`]: a pinned host or site, `https`,
/// or `http` on this PC). Anything else stays held and is reported, and the allowance waits.
pub fn allowance_applies(pin: &crate::SitePin, request_url: &str) -> bool {
    pin.allows(request_url)
}

/// Wildcard match with `Fetch.RequestPattern.urlPattern` semantics: `*` is zero or more
/// characters, `?` exactly one, and a backslash escapes the next character.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Tok {
        Star,
        Any,
        Lit(char),
    }
    let mut toks = Vec::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        toks.push(match c {
            '*' => Tok::Star,
            '?' => Tok::Any,
            '\\' => Tok::Lit(chars.next().unwrap_or('\\')),
            c => Tok::Lit(c),
        });
    }
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0usize, 0usize);
    let mut back: Option<(usize, usize)> = None;
    while t < text.len() {
        match toks.get(p) {
            Some(Tok::Star) => {
                back = Some((p, t));
                p += 1;
            }
            Some(Tok::Any) => {
                p += 1;
                t += 1;
            }
            Some(Tok::Lit(c)) if *c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match back {
                Some((bp, bt)) => {
                    p = bp + 1;
                    t = bt + 1;
                    back = Some((bp, bt + 1));
                }
                None => return false,
            },
        }
    }
    toks[p..].iter().all(|t| *t == Tok::Star)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req<'a>(
        url: &'a str,
        method: &'a str,
        rt: &'a str,
        ct: Option<&'a str>,
        top: &'a str,
    ) -> GateRequest<'a> {
        GateRequest {
            url,
            method,
            resource_type: rt,
            content_type: ct,
            top_url: top,
        }
    }

    #[test]
    fn glob_semantics() {
        assert!(glob_match("*", ""));
        assert!(glob_match("*", "anything"));
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "ac"));
        assert!(glob_match(
            "*://jobs.lever.co/*/apply*",
            "https://jobs.lever.co/fernway/0b1c/apply"
        ));
        assert!(glob_match(
            "*://jobs.lever.co/*/apply*",
            "https://jobs.lever.co/fernway/0b1c/apply?lever-source=x"
        ));
        assert!(!glob_match(
            "*://jobs.lever.co/*/apply*",
            "https://jobs.lever.co/fernway/0b1c"
        ));
        assert!(glob_match(r"a\*b", "a*b"));
        assert!(!glob_match(r"a\*b", "axb"));
        assert!(glob_match("*a*b*c", "xxaxxbxxc"));
        assert!(!glob_match("*a*b*c", "xxaxxcxxb"));
    }

    #[test]
    fn known_shapes_match() {
        let gh = crate::submit_patterns(nv_core::Portal::Greenhouse);
        let any = |u: &str| gh.iter().any(|p| glob_match(p, u));
        assert!(any("https://boards.greenhouse.io/fernway/jobs/4012345"));
        assert!(any(
            "https://boards.greenhouse.io/embed/job_app?for=fernway&token=4012345"
        ));
        assert!(any("https://job-boards.greenhouse.io/fernway/jobs/4012345"));
        assert!(any(
            "https://job-boards.eu.greenhouse.io/fernway/jobs/4012345"
        ));
        assert!(any(
            "https://boards-api.greenhouse.io/v1/boards/fernway/jobs/4012345"
        ));
        assert!(!any("https://boards.greenhouse.io/fernway"));
        assert!(!any("https://www.fernway.example/careers"));
        let lever = crate::submit_patterns(nv_core::Portal::Lever);
        assert!(
            lever
                .iter()
                .any(|p| glob_match(p, "https://jobs.lever.co/halden/5f3e-aa/apply"))
        );
        assert!(
            lever
                .iter()
                .any(|p| glob_match(p, "https://api.lever.co/v0/postings/halden/5f3e-aa?key=k"))
        );
        assert!(
            !lever
                .iter()
                .any(|p| glob_match(p, "https://jobs.lever.co/parseResume"))
        );
        assert!(crate::submit_patterns(nv_core::Portal::Ashby).is_empty());
    }

    #[test]
    fn classify_rules() {
        let top = "https://careers.fernway.example/jobs/12";
        let pass = GateVerdict::Pass;
        // Reads always pass.
        assert_eq!(classify(&req(top, "GET", "Document", None, top), &[]), pass);
        assert_eq!(
            classify(&req(top, "OPTIONS", "Preflight", None, top), &[]),
            pass
        );
        // Known endpoints, whatever the page.
        assert_eq!(
            classify(
                &req(
                    "https://jobs.lever.co/halden/x/apply",
                    "POST",
                    "XHR",
                    Some("application/json"),
                    "https://jobs.lever.co/halden/x/apply"
                ),
                &[]
            ),
            GateVerdict::Gate(GateReason::KnownEndpoint)
        );
        // Form navigation anywhere.
        assert_eq!(
            classify(
                &req("https://elsewhere.example/x", "POST", "Document", None, top),
                &[]
            ),
            GateVerdict::Gate(GateReason::FormNavigation)
        );
        // Form bodies anywhere.
        assert_eq!(
            classify(
                &req(
                    "https://elsewhere.example/x",
                    "POST",
                    "Fetch",
                    Some("multipart/form-data; boundary=x"),
                    top
                ),
                &[]
            ),
            GateVerdict::Gate(GateReason::FormBody)
        );
        // Same-site JSON on a submit-looking path.
        assert_eq!(
            classify(
                &req(
                    "https://api.fernway.example/v2/applications",
                    "POST",
                    "Fetch",
                    Some("application/json"),
                    top
                ),
                &[]
            ),
            GateVerdict::Gate(GateReason::SameSiteSubmit)
        );
        // Analytics: same-site JSON on another path, and third-party JSON, pass (stated limit).
        assert_eq!(
            classify(
                &req(
                    "https://careers.fernway.example/telemetry",
                    "POST",
                    "Ping",
                    Some("text/plain"),
                    top
                ),
                &[]
            ),
            pass
        );
        assert_eq!(
            classify(
                &req(
                    "https://metrics.other.example/apply",
                    "POST",
                    "XHR",
                    Some("application/json"),
                    top
                ),
                &[]
            ),
            pass
        );
        // Extra patterns.
        assert_eq!(
            classify(
                &req(
                    "http://127.0.0.1:5000/x/apply",
                    "POST",
                    "XHR",
                    Some("application/json"),
                    "about:blank"
                ),
                &["http://127.0.0.1:*/x/apply".to_string()]
            ),
            GateVerdict::Gate(GateReason::KnownEndpoint)
        );
    }

    #[test]
    fn policy_order() {
        let top = "http://127.0.0.1:5000/wd/acme/apply/step-2";
        let policy = GatePolicy {
            submit: vec!["http://127.0.0.1:*/wd/*/submit*".into()],
            step_pass: vec!["http://127.0.0.1:*/wd/*/step/*".into()],
            submit_body: vec![r#""action":"submit""#.into()],
        };
        let xhr = |url: &'static str| req(url, "POST", "XHR", Some("application/json"), top);
        // 1. Submit patterns and body markers: gated, whatever the step allowance.
        for live in [false, true] {
            assert_eq!(
                classify_with_policy(
                    &xhr("http://127.0.0.1:5000/wd/acme/submit"),
                    None,
                    &[],
                    &policy,
                    live
                ),
                GateVerdict::Gate(GateReason::PolicySubmit)
            );
            assert_eq!(
                classify_with_policy(
                    &xhr("http://127.0.0.1:5000/wd/acme/step/3"),
                    Some(r#"{"action":"submit"}"#),
                    &[],
                    &policy,
                    live
                ),
                GateVerdict::Gate(GateReason::SubmitBody)
            );
        }
        // Known endpoints stay gated.
        assert_eq!(
            classify_with_policy(
                &req("https://jobs.lever.co/x/y/apply", "POST", "XHR", None, top),
                None,
                &[],
                &policy,
                true
            ),
            GateVerdict::Gate(GateReason::KnownEndpoint)
        );
        // 2. Step saves pass.
        assert_eq!(
            classify_with_policy(
                &xhr("http://127.0.0.1:5000/wd/acme/step/3"),
                None,
                &[],
                &policy,
                false
            ),
            GateVerdict::StepSave
        );
        // 3. Heuristics: a step save only under a live allowance.
        let form = req(
            "http://127.0.0.1:5000/wd/acme/apply/save",
            "POST",
            "XHR",
            Some("multipart/form-data; boundary=x"),
            top,
        );
        assert_eq!(
            classify_with_policy(&form, None, &[], &policy, false),
            GateVerdict::Gate(GateReason::FormBody)
        );
        assert_eq!(
            classify_with_policy(&form, None, &[], &policy, true),
            GateVerdict::StepSave
        );
        // 4. Others pass; reads always pass.
        assert_eq!(
            classify_with_policy(
                &xhr("http://127.0.0.1:5000/telemetry"),
                None,
                &[],
                &policy,
                false
            ),
            GateVerdict::Pass
        );
        assert_eq!(
            classify_with_policy(
                &req(top, "GET", "Document", None, top),
                None,
                &[],
                &policy,
                false
            ),
            GateVerdict::Pass
        );
        // An empty policy is today's rules exactly.
        let none = GatePolicy::default();
        assert!(none.is_empty());
        assert_eq!(
            classify_with_policy(&form, None, &[], &none, false),
            classify(&form, &[])
        );
    }

    #[test]
    fn path_shapes_hide_ids() {
        assert_eq!(
            path_shape("http://127.0.0.1:5000/wd/acme/step/2f9c1e44-aa?x=1"),
            "/wd/acme/step/{id}"
        );
        assert_eq!(
            path_shape("https://a.example/jobs/12345/apply"),
            "/jobs/{id}/apply"
        );
        assert_eq!(path_shape("not a url"), "");
    }

    #[test]
    fn bodies_are_read_for_markers() {
        use base64::Engine as _;
        let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
        // JSON in postData.
        let r = serde_json::json!({ "postData": r#"{"action":"submit"}"#, "hasPostData": true });
        assert_eq!(
            body_of(&r, Some("application/json")).text(),
            Some(r#"{"action":"submit"}"#)
        );
        // URL-encoded: the decoded pairs are appended.
        let r = serde_json::json!({ "postDataEntries": [{ "bytes": b64("a=1&action=sub%6Dit") }] });
        assert!(
            body_of(&r, Some("application/x-www-form-urlencoded"))
                .text()
                .unwrap()
                .contains("action=submit")
        );
        // Multipart: text parts become name=value; file parts (no bytes) are skipped.
        let ct = "multipart/form-data; boundary=----X1";
        let part = "------X1\r\nContent-Disposition: form-data; name=\"submit_application\"\r\n\r\n1\r\n------X1\r\nContent-Disposition: form-data; name=\"resume\"; filename=\"cv.pdf\"\r\nContent-Type: application/pdf\r\n\r\n";
        let r = serde_json::json!({ "postDataEntries": [{ "bytes": b64(part) }, {}, { "bytes": b64("\r\n------X1--\r\n") }] });
        let t = body_of(&r, Some(ct));
        assert!(t.text().unwrap().contains("submit_application=1"), "{t:?}");
        assert!(!t.text().unwrap().contains("resume="));
        // Only a file: nothing to read, and nothing hidden.
        let r = serde_json::json!({ "postDataEntries": [{}], "hasPostData": true });
        assert_eq!(body_of(&r, Some(ct)), PausedBody::Text(String::new()));
        // A body the browser did not hand over, or one too long: unreadable.
        let r = serde_json::json!({ "hasPostData": true });
        assert_eq!(
            body_of(&r, Some("application/json")),
            PausedBody::Unreadable
        );
        let r = serde_json::json!({ "postDataEntries": [{}], "hasPostData": true });
        assert_eq!(
            body_of(&r, Some("application/json")),
            PausedBody::Unreadable
        );
        let big = "x".repeat(BODY_SCAN_MAX + 1);
        let r = serde_json::json!({ "postData": big });
        assert_eq!(body_of(&r, None), PausedBody::Unreadable);
        assert_eq!(body_of(&serde_json::json!({}), None), PausedBody::None);
    }

    #[test]
    fn unreadable_bodies_are_submits_only_under_markers() {
        let top = "http://127.0.0.1:5000/av/acme/careers/ApplicationForm?step=2";
        let r = req(
            "http://127.0.0.1:5000/av/acme/careers/ApplicationForm?step=2",
            "POST",
            "Document",
            Some("application/x-www-form-urlencoded"),
            top,
        );
        let marked = GatePolicy {
            submit_body: vec!["action=submit".into()],
            ..GatePolicy::default()
        };
        for live in [false, true] {
            assert_eq!(
                classify_paused(&r, &PausedBody::Unreadable, &[], &marked, live),
                GateVerdict::Gate(GateReason::SubmitBody)
            );
        }
        assert_eq!(
            classify_paused(
                &r,
                &PausedBody::Text("step=2&first=Juno".into()),
                &[],
                &marked,
                true
            ),
            GateVerdict::StepSave
        );
        assert_eq!(
            classify_paused(
                &r,
                &PausedBody::Text("x\naction=submit".into()),
                &[],
                &marked,
                true
            ),
            GateVerdict::Gate(GateReason::SubmitBody)
        );
        // An empty policy: today's rules exactly, readable or not.
        let none = GatePolicy::default();
        for body in [
            PausedBody::Unreadable,
            PausedBody::None,
            PausedBody::Text("action=submit".into()),
        ] {
            assert_eq!(
                classify_paused(&r, &body, &[], &none, false),
                classify(&r, &[])
            );
        }
        assert!(is_heuristic(GateReason::FormNavigation));
        assert!(!is_heuristic(GateReason::PolicySubmit));
        assert!(!is_heuristic(GateReason::KnownEndpoint));
        assert!(!is_heuristic(GateReason::SubmitBody));
    }

    /// Round 8 (B4b): the table of who may spend the one-shot submit allowance.
    #[test]
    fn the_submit_allowance_is_for_the_tabs_own_site() {
        use crate::SitePin;
        use nv_core::Portal;
        let own = SitePin::for_apply(
            "https://careers.fernway.example/jobs/12/apply",
            Portal::Other,
        );
        let gh = SitePin::for_apply(
            "https://www.halden.example/careers?gh_jid=4012345",
            Portal::Greenhouse,
        );
        let wd = SitePin::for_apply(
            "https://acme.wd5.myworkdayjobs.com/en-US/careers/job/x_R1/apply",
            Portal::Workday,
        );
        let replica = SitePin::for_apply("http://127.0.0.1:5000/wd/acme/apply", Portal::Workday);
        for (pin, url, ok) in [
            // The site's own submit, on its host or another host of its site.
            (&own, "https://careers.fernway.example/jobs/12/apply", true),
            (&own, "https://api.fernway.example/v2/applications", true),
            // Another site, a look-alike, plain http, a non-web scheme.
            (&own, "https://metrics.other.example/apply", false),
            (&own, "https://fernway.example.evil.example/apply", false),
            (&own, "http://careers.fernway.example/jobs/12/apply", false),
            (&own, "data:text/plain,x", false),
            // An embedded Greenhouse board posts to Greenhouse's own hosts.
            (
                &gh,
                "https://boards.greenhouse.io/embed/job_app?for=halden&token=4012345",
                true,
            ),
            (&gh, "https://www.halden.example/apply", true),
            (&gh, "https://jobs.lever.co/halden/x/apply", false),
            // A Workday tenant is its own host, never the whole platform.
            (
                &wd,
                "https://acme.wd5.myworkdayjobs.com/wday/cxs/acme/careers/apply",
                true,
            ),
            (
                &wd,
                "https://other.wd5.myworkdayjobs.com/wday/cxs/other/careers/apply",
                false,
            ),
            // The replicas: http on this PC.
            (
                &replica,
                "http://127.0.0.1:5000/wd/acme/apply/R1/submit",
                true,
            ),
            (
                &replica,
                "http://localhost:5000/wd/acme/apply/R1/submit",
                false,
            ),
        ] {
            assert_eq!(allowance_applies(pin, url), ok, "{url} with {pin:?}");
        }
        assert!(!allowance_applies(
            &SitePin::default(),
            "https://a.example/x"
        ));
    }

    #[test]
    fn sites() {
        assert_eq!(site_of("careers.fernway.example"), "fernway.example");
        assert_eq!(site_of("a.b.halden.co.uk"), "halden.co.uk");
        assert_eq!(site_of("127.0.0.1"), "127.0.0.1");
        assert_eq!(site_of("localhost"), "localhost");
    }
}
