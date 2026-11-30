//! The GitHub reader against a loopback stand-in serving recorded, fictional API answers
//! (`desktop/fixtures/import/projects/github/juno-marsh.json`). No test touches the network.
//! Covered: a user with five repositories over two pages (and a fork left out), a rate-limited
//! run that keeps partial results, a list refused by the limit, a 404 user, the request caps,
//! the on-disk cache's conditional requests, the user agent, a missing `gh`.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use nv_core::{EffectiveRules, ImportSource, ScanRules};
use nv_import::github::{GithubClient, USER_AGENT, read_with_gh_at};
use nv_import::{ImportError, Limits};

/// One request the stand-in saw.
#[derive(Debug, Clone)]
struct Seen {
    path: String,
    headers: HashMap<String, String>,
}

struct StandIn {
    base: String,
    log: Arc<Mutex<Vec<Seen>>>,
}

impl StandIn {
    fn seen(&self) -> Vec<Seen> {
        self.log.lock().unwrap().clone()
    }
}

/// Serve the recorded routes; after `limit_after` requests every answer is GitHub's
/// rate-limit refusal.
fn stand_in(limit_after: Option<usize>) -> StandIn {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/import/projects/github/juno-marsh.json");
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let routes = doc["routes"].as_object().unwrap().clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let log2 = Arc::clone(&log);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut headers = HashMap::new();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':') {
                    headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let n = {
                let mut l = log2.lock().unwrap();
                l.push(Seen {
                    path: path.clone(),
                    headers: headers.clone(),
                });
                l.len()
            };
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let mut extra: Vec<(String, String)> = Vec::new();
            let (status, body) = if limit_after.is_some_and(|k| n > k) {
                extra.push(("x-ratelimit-remaining".into(), "0".into()));
                extra.push(("x-ratelimit-reset".into(), (now + 600).to_string()));
                (403, r#"{"message":"API rate limit exceeded"}"#.to_string())
            } else if let Some(route) = routes.get(&path) {
                let status = route.get("status").and_then(|s| s.as_u64()).unwrap_or(200);
                let mut etag = None;
                if let Some(hs) = route.get("headers").and_then(|h| h.as_object()) {
                    for (k, v) in hs {
                        let v = v.as_str().unwrap().to_string();
                        if k == "etag" {
                            etag = Some(v.clone());
                        }
                        extra.push((k.clone(), v));
                    }
                }
                let body = match (route.get("json"), route.get("text")) {
                    (Some(j), _) => j.to_string(),
                    (None, Some(t)) => t.as_str().unwrap().to_string(),
                    _ => String::new(),
                };
                if etag.is_some() && headers.get("if-none-match") == etag.as_ref() {
                    (304, String::new())
                } else {
                    (status as u16, body)
                }
            } else {
                (404, r#"{"message":"Not Found"}"#.to_string())
            };
            extra.push(("x-ratelimit-remaining".into(), "50".into()));
            let mut out = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            let mut said_remaining = false;
            for (k, v) in &extra {
                if k == "x-ratelimit-remaining" {
                    if said_remaining {
                        continue;
                    }
                    said_remaining = true;
                }
                out.push_str(&format!("{k}: {v}\r\n"));
            }
            out.push_str("\r\n");
            out.push_str(&body);
            let _ = stream.write_all(out.as_bytes());
            let _ = stream.flush();
        }
    });
    StandIn { base, log }
}

fn rules() -> EffectiveRules {
    let mut r = nv_import::deps::builtin_rules();
    r.scan = ScanRules::default();
    r
}

fn has(v: &[String], s: &str) -> bool {
    v.iter().any(|x| x == s)
}

#[test]
fn reads_a_user_with_five_repositories_over_two_pages() {
    let s = stand_in(None);
    let client = GithubClient::new(&s.base, None);
    let batch = client
        .read_user("juno-marsh", &rules(), &Limits::default())
        .unwrap();
    assert_eq!(
        batch.source,
        ImportSource::GitHub {
            user: "juno-marsh".into()
        }
    );
    let names: Vec<&str> = batch.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Tidewatch",
            "Kelp Notes",
            "Ledgerline",
            "harbor-cli",
            "Quick Sketch"
        ]
    );
    // The fork is left out, and said.
    assert!(
        batch
            .not_imported
            .iter()
            .any(|x| x.what == "awesome-tides" && x.why.contains("fork"))
    );
    assert_eq!(batch.reader.reader, "github");
    assert_eq!(batch.reader.score, 100);

    let tide = &batch.entries[0];
    let card = tide.facts.as_ref().unwrap();
    for st in [
        "Next.js",
        "React",
        "Prisma",
        "PostgreSQL",
        "TypeScript",
        "Tailwind",
        "Docker",
        "GitHub Actions",
    ] {
        assert!(has(&card.stack, st), "{st}: {:?}", card.stack);
    }
    // node_modules and the minified file are not counted; `.env` is not even listed.
    assert_eq!(card.languages[0].language, "TypeScript");
    assert_eq!(card.languages[0].files, 4);
    assert!(!card.languages.iter().any(|l| l.language == "JavaScript"));
    assert_eq!(card.manifests, vec!["package.json"]);
    assert_eq!(card.readme_title.as_deref(), Some("Tidewatch"));
    assert_eq!(
        card.remote.as_deref(),
        Some("https://github.com/juno-marsh/tidewatch.git")
    );
    assert_eq!(card.folder, None);
    assert_eq!(card.commits, None);
    assert_eq!(tide.link, "https://github.com/juno-marsh/tidewatch");
    assert_eq!(tide.dates, "Mar 2024 \u{2013} Aug 2025");
    assert_eq!(tide.summary, "Tide tables for small harbours");

    // Topics that are vocabulary skills join the entry; others do not.
    let kelp = &batch.entries[1];
    assert!(has(&kelp.skills, "FastAPI") && has(&kelp.skills, "PostgreSQL"));
    assert!(!kelp.skills.iter().any(|x| x.contains("marine")));
    // A base64 contents answer is decoded; a missing README is no error.
    let sketch = &batch.entries[4];
    let sc = sketch.facts.as_ref().unwrap();
    assert_eq!(sc.stack, vec!["Flutter", "Firebase", "SQLite"]);
    let ledger = &batch.entries[2];
    assert_eq!(ledger.facts.as_ref().unwrap().readme_title, None);
    assert!(has(&ledger.facts.as_ref().unwrap().stack, "Axum"));
    // Go module paths with versions; topics `golang` → Go.
    let harbor = &batch.entries[3];
    assert!(has(&harbor.skills, "Go") && has(&harbor.skills, "gRPC"));

    // Every skill is a vocabulary term with the repositories it was seen in.
    for sk in &batch.skills {
        assert!(nv_core::lexicon::is_skill_term(&sk.name), "{}", sk.name);
        assert!(!sk.seen_in.is_empty());
    }

    // Two list pages, then the tree, README and manifest of each: 17 requests, politely made.
    let seen = s.seen();
    assert_eq!(
        seen.len(),
        17,
        "{:#?}",
        seen.iter().map(|x| &x.path).collect::<Vec<_>>()
    );
    assert!(
        seen[0].path.starts_with("/users/juno-marsh/repos?") && seen[0].path.ends_with("page=1")
    );
    assert!(seen[1].path.ends_with("page=2"));
    for x in &seen {
        assert_eq!(
            x.headers.get("user-agent").map(String::as_str),
            Some(USER_AGENT)
        );
        assert!(!USER_AGENT.contains("juno"));
        assert!(x.headers.contains_key("accept"));
        assert!(x.headers.contains_key("x-github-api-version"));
        assert!(!x.headers.contains_key("authorization"));
        assert!(!x.path.contains("awesome-tides"));
    }
}

#[test]
fn a_rate_limited_run_keeps_partial_results() {
    // Six answers, then the limit: both pages, Tidewatch whole, Kelp Notes' tree.
    let s = stand_in(Some(6));
    let client = GithubClient::new(&s.base, None);
    let batch = client
        .read_user("juno-marsh", &rules(), &Limits::default())
        .unwrap();
    assert_eq!(batch.entries.len(), 5);
    assert!(has(
        &batch.entries[0].facts.as_ref().unwrap().stack,
        "Next.js"
    ));
    let note = batch
        .not_imported
        .iter()
        .find(|x| x.why.contains("hourly limit"))
        .unwrap();
    assert_eq!(note.what, "ledgerline, harbor-cli, quick-sketch");
    assert!(note.why.contains("minutes"), "{}", note.why);
    assert_eq!(batch.reader.score, 60);
    // The rest still have their list facts.
    let harbor = batch
        .entries
        .iter()
        .find(|e| e.name == "Harbor Cli")
        .unwrap();
    assert_eq!(harbor.summary, "Book berths from the terminal");
    assert_eq!(harbor.facts.as_ref().unwrap().languages[0].language, "Go");
    // After the refusal the client asked no more.
    assert_eq!(s.seen().len(), 7);
}

#[test]
fn a_list_refused_by_the_limit_says_when_to_try_again() {
    let s = stand_in(Some(0));
    let client = GithubClient::new(&s.base, None);
    match client.read_user("juno-marsh", &rules(), &Limits::default()) {
        Err(ImportError::RateLimited {
            retry_after_secs: Some(secs),
        }) => assert!((500..=600).contains(&secs), "{secs}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.seen().len(), 1);
}

#[test]
fn an_unknown_user_is_not_found_and_a_bad_name_is_refused() {
    let s = stand_in(None);
    let client = GithubClient::new(&s.base, None);
    assert!(matches!(
        client.read_user("nobody-here", &rules(), &Limits::default()),
        Err(ImportError::NotFound(_))
    ));
    for bad in ["../etc", "juno marsh", "a/b", "", "-lead"] {
        assert!(
            matches!(
                client.read_user(bad, &rules(), &Limits::default()),
                Err(ImportError::Refused(_))
            ),
            "{bad}"
        );
    }
    // A pasted profile link or `@name` is read as the name.
    let b = client
        .read_user(
            "https://github.com/juno-marsh/",
            &rules(),
            &Limits::default(),
        )
        .unwrap();
    assert_eq!(b.entries.len(), 5);
    assert_eq!(s.seen().len(), 1 + 17);
}

#[test]
fn the_request_caps_are_honoured() {
    let s = stand_in(None);
    let client = GithubClient::new(&s.base, None).with_caps(5, 6);
    let batch = client
        .read_user("juno-marsh", &rules(), &Limits::default())
        .unwrap();
    assert_eq!(s.seen().len(), 5);
    assert_eq!(batch.entries.len(), 5);
    let note = batch
        .not_imported
        .iter()
        .find(|x| x.why.contains("cap of 5"))
        .unwrap();
    assert!(note.what.contains("kelp-notes"));
    // One request a repository: the trees only.
    let s = stand_in(None);
    let client = GithubClient::new(&s.base, None).with_caps(60, 1);
    let batch = client
        .read_user("juno-marsh", &rules(), &Limits::default())
        .unwrap();
    assert_eq!(s.seen().len(), 2 + 5);
    for e in &batch.entries {
        assert!(e.facts.as_ref().unwrap().manifests.is_empty());
    }
    // The stack still has what the tree's files say.
    assert!(has(
        &batch.entries[0].facts.as_ref().unwrap().stack,
        "Docker"
    ));
}

#[test]
fn a_second_run_asks_conditionally_from_the_cache() {
    let cache = tempfile::tempdir().unwrap();
    let s = stand_in(None);
    let client = GithubClient::new(&s.base, Some(cache.path().to_path_buf()));
    let first = client
        .read_user("juno-marsh", &rules(), &Limits::default())
        .unwrap();
    let n = s.seen().len();
    assert!(
        s.seen()
            .iter()
            .all(|x| !x.headers.contains_key("if-none-match"))
    );
    let second = client
        .read_user("juno-marsh", &rules(), &Limits::default())
        .unwrap();
    let again = &s.seen()[n..];
    assert_eq!(again.len(), n);
    // Every answer that had an ETag is asked for with it (the 404 README had none).
    let conditional = again
        .iter()
        .filter(|x| x.headers.contains_key("if-none-match"))
        .count();
    assert_eq!(conditional, n - 1);
    assert_eq!(first.entries, second.entries);
    assert_eq!(first.skills, second.skills);
    assert!(std::fs::read_dir(cache.path()).unwrap().count() >= 16);
}

#[test]
fn private_repositories_need_the_pcs_gh() {
    let r = read_with_gh_at(
        Path::new("nv-no-such-gh-program"),
        "juno-marsh",
        &rules(),
        &Limits::default(),
    );
    match r {
        Err(ImportError::Unsupported(why)) => assert!(why.contains("gh"), "{why}"),
        other => panic!("{other:?}"),
    }
}
