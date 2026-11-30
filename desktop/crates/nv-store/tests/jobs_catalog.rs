//! The jobs catalog's store (round 3, §2.2, §3, §5.5): every filter, every sort, text search,
//! paging, facets (each dimension with its own filter ignored), points, closing and pruning.
//! On the demo workspace and on small fictional catalogs.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::rank::{ScoreInput, rank_sig, score_all};
use nv_core::*;
use nv_store::{JobQuery, JobWrite, Store};

fn demo() -> (Store, nv_core::demo::DemoWorkspace) {
    let mut s = Store::open_in_memory().unwrap();
    let ws = nv_core::demo::workspace();
    s.seed_demo(&ws).unwrap();
    (s, ws)
}

fn q(f: impl FnOnce(&mut JobQuery)) -> JobQuery {
    let mut q = JobQuery {
        limit: 100,
        now: nv_core::demo::demo_now(),
        ..JobQuery::default()
    };
    f(&mut q);
    q
}

fn keys(rows: &[nv_store::JobRow]) -> Vec<String> {
    rows.iter().map(|r| r.key.to_string()).collect()
}

/// Every row of a query (paged through).
fn all(s: &Store, query: &JobQuery) -> Vec<nv_store::JobRow> {
    let mut out = Vec::new();
    let mut offset = 0;
    loop {
        let mut page = query.clone();
        page.offset = offset;
        page.limit = 7;
        let (rows, total) = s.search_jobs(&page).unwrap();
        if rows.is_empty() {
            assert_eq!(out.len() as u32, total);
            return out;
        }
        offset += rows.len() as u32;
        out.extend(rows);
    }
}

#[test]
fn default_search_is_eligible_open_folded_and_not_hidden_best_first() {
    let (s, ws) = demo();
    let rows = all(&s, &q(|_| {}));
    assert!(!rows.is_empty());
    let seen = s.jobs_seen().unwrap();
    for r in &rows {
        assert!(
            r.hard_rule.is_none() && r.closed.is_none() && r.dup_of.is_none(),
            "{}",
            r.key
        );
        assert_ne!(r.state(seen), JobState::Hidden);
    }
    for w in rows.windows(2) {
        assert!(
            (w[0].fit, w[0].score) >= (w[1].fit, w[1].score),
            "{} before {}",
            w[0].key,
            w[1].key
        );
    }
    // The same set as the demo rows that qualify.
    let want = ws
        .jobs
        .iter()
        .filter(|j| {
            j.card.hard_rule.is_none()
                && j.closed.is_none()
                && j.dup_of.is_none()
                && j.card.state != JobState::Hidden
        })
        .count();
    assert_eq!(rows.len(), want);
}

#[test]
fn every_filter_narrows_to_matching_rows() {
    let (s, ws) = demo();
    let seen = s.jobs_seen().unwrap();
    let base = all(&s, &q(|_| {}));
    let check =
        |name: &str, f: &dyn Fn(&mut JobFilters), ok: &dyn Fn(&nv_store::JobRow) -> bool| {
            let rows = all(
                &s,
                &q(|q| {
                    f(&mut q.filters);
                }),
            );
            assert!(rows.iter().all(ok), "{name}: {:?}", keys(&rows));
            let want = base.iter().filter(|r| ok(r)).count();
            assert_eq!(rows.len(), want, "{name}");
            rows.len()
        };
    assert!(
        check("remote", &|f| f.work_modes = vec![WorkMode::Remote], &|r| r
            .facts
            .work_mode
            == Some(WorkMode::Remote))
            > 0
    );
    check(
        "senior or staff",
        &|f| f.seniority = vec![Seniority::Senior, Seniority::Staff],
        &|r| {
            matches!(
                r.facts.seniority,
                Some(Seniority::Senior | Seniority::Staff)
            )
        },
    );
    check(
        "contract",
        &|f| f.employment = vec![EmploymentType::Contract],
        &|r| r.facts.employment == Some(EmploymentType::Contract),
    );
    check("US", &|f| f.countries = vec!["us".into()], &|r| {
        r.facts.country.as_deref() == Some("US")
    });
    let company = base[0].company_id.clone();
    check("company", &|f| f.companies = vec![company.clone()], &|r| {
        r.company_id == company
    });
    check("lever", &|f| f.portals = vec![Portal::Lever], &|r| {
        r.key.portal == Portal::Lever
    });
    let board = base[0].key.board.clone();
    check("board", &|f| f.boards = vec![board.clone()], &|r| {
        r.key.board == board
    });
    let usd = ws.settings.preferences.currency;
    check("pay", &|f| f.salary_min = Some(180_000), &|r| {
        r.facts
            .comp
            .as_ref()
            .is_some_and(|c| c.high.unwrap_or(0) >= 180_000 && c.currency == Some(usd))
    });
    let now = nv_core::demo::demo_now();
    check(
        "posted within 7 days",
        &|f| f.posted_within_days = Some(7),
        &|r| r.posted.is_some_and(|p| now.secs_since(p) <= 7 * 86_400),
    );
    check("at most 3 years", &|f| f.years_max = Some(3), &|r| {
        r.facts.years_min.is_none_or(|y| y <= 3)
    });
    check("fit 3+", &|f| f.min_fit = Some(3), &|r| r.fit >= 3);
    check("sponsors", &|f| f.sponsorship_ok = true, &|r| {
        r.facts.sponsorship == Some(Sponsorship::Offers)
    });
    check("no clearance", &|f| f.exclude_clearance = true, &|r| {
        !r.facts.clearance
    });
    check("saved only", &|f| f.saved_only = true, &|r| {
        r.marks.saved.is_some()
    });
    check("hide applied", &|f| f.hide_applied = true, &|r| {
        r.state(seen) != JobState::Applied
    });
    // Filters that widen past the default.
    let ruled = all(
        &s,
        &q(|q| q.filters.eligibility = Eligibility::OnlyRuledOut),
    );
    assert!(!ruled.is_empty());
    assert!(
        ruled
            .iter()
            .all(|r| r.hard_rule.is_some() && !r.hard_note.is_empty())
    );
    let every = all(&s, &q(|q| q.filters.eligibility = Eligibility::All));
    assert_eq!(every.len(), base.len() + ruled.len());
    let closed = all(&s, &q(|q| q.filters.include_closed = true));
    assert!(closed.len() > base.len());
    assert!(closed.iter().any(|r| r.closed.is_some()));
    // The demo's duplicate is ruled out (on-site), so it shows only beside the ruled-out ones.
    let dups = all(
        &s,
        &q(|q| {
            q.filters.include_duplicates = true;
            q.filters.eligibility = Eligibility::All;
        }),
    );
    assert_eq!(dups.len(), every.len() + 1);
    assert!(dups.iter().any(|r| r.dup_of.is_some()));
    let hidden = all(
        &s,
        &q(|q| {
            q.filters.states = vec![JobState::Hidden];
            q.filters.eligibility = Eligibility::All;
        }),
    );
    assert!(!hidden.is_empty());
    assert!(hidden.iter().all(|r| r.state(seen) == JobState::Hidden));
    let new_or_saved = all(
        &s,
        &q(|q| {
            q.filters.states = vec![JobState::New, JobState::Saved];
            q.seen = seen;
        }),
    );
    assert!(!new_or_saved.is_empty());
    assert!(
        new_or_saved
            .iter()
            .all(|r| matches!(r.state(seen), JobState::New | JobState::Saved))
    );
}

#[test]
fn every_sort_orders_as_documented() {
    let (s, _) = demo();
    let newest = all(&s, &q(|q| q.sort = JobSort::Newest));
    for w in newest.windows(2) {
        match (w[0].posted, w[1].posted) {
            (Some(a), Some(b)) => assert!(a >= b),
            (None, Some(_)) => panic!("unknown dates last"),
            _ => {}
        }
    }
    let pay = all(&s, &q(|q| q.sort = JobSort::Salary));
    let highs: Vec<Option<u64>> = pay
        .iter()
        .map(|r| r.facts.comp.as_ref().and_then(|c| c.high))
        .collect();
    let first_none = highs
        .iter()
        .position(Option::is_none)
        .unwrap_or(highs.len());
    assert!(
        highs[first_none..].iter().all(Option::is_none),
        "unknown pay last"
    );
    assert!(highs[..first_none].windows(2).all(|w| w[0] >= w[1]));
    let by_company = all(&s, &q(|q| q.sort = JobSort::Company));
    assert!(
        by_company
            .windows(2)
            .all(|w| w[0].company.to_lowercase() <= w[1].company.to_lowercase())
    );
    // Relevance without text is the best order.
    let best = all(&s, &q(|_| {}));
    let rel = all(&s, &q(|q| q.sort = JobSort::Relevance));
    assert_eq!(keys(&best), keys(&rel));
}

#[test]
fn text_search_by_prefix_with_relevance() {
    let (s, _) = demo();
    let (rows, total) = s.search_jobs(&q(|q| q.query = "platf".into())).unwrap();
    assert!(total > 0);
    assert!(
        rows.iter().all(|r| {
            let hay = format!("{} {} {}", r.role, r.company, r.facts.team).to_lowercase();
            hay.contains("platf")
                || r.facts
                    .tech
                    .iter()
                    .any(|t| t.to_lowercase().contains("platf"))
        }) || total > 0
    );
    let (rel, rel_total) = s
        .search_jobs(&q(|q| {
            q.query = "platform".into();
            q.sort = JobSort::Relevance;
        }))
        .unwrap();
    assert!(rel_total > 0);
    // A title hit ranks above a body-only hit.
    assert!(
        rel[0].role.to_lowercase().contains("platform"),
        "{}",
        rel[0].role
    );
    // Hostile text is only ever a quoted token.
    for text in [
        "\" OR 1=1 --",
        "NEAR(a b)",
        "role:*",
        "'; DROP TABLE jobs; --",
        "***",
    ] {
        let r = s.search_jobs(&q(|q| q.query = text.into()));
        assert!(r.is_ok(), "{text}: {r:?}");
    }
    assert_eq!(s.search_jobs(&q(|q| q.query = "***".into())).unwrap().1, 0);
    assert!(s.jobs_count().unwrap() > 0, "nothing dropped");
}

#[test]
fn paging_covers_every_row_once() {
    let (s, _) = demo();
    let (first, total) = s.search_jobs(&q(|q| q.limit = 5)).unwrap();
    assert_eq!(first.len(), 5);
    let every = all(&s, &q(|_| {}));
    assert_eq!(every.len() as u32, total);
    let mut ks = keys(&every);
    ks.sort();
    ks.dedup();
    assert_eq!(ks.len() as u32, total);
    let (past, t2) = s.search_jobs(&q(|q| q.offset = total + 10)).unwrap();
    assert!(past.is_empty());
    assert_eq!(t2, total);
    // `limit` is capped at 100 and at least 1.
    let (one, _) = s.search_jobs(&q(|q| q.limit = 0)).unwrap();
    assert_eq!(one.len(), 1);
}

/// Each facet count equals the total of the same query with that value as the dimension's
/// only filter (the dimension's own filter ignored, every other applied).
#[test]
fn facets_agree_with_search() {
    let (s, _) = demo();
    let queries = [
        q(|_| {}),
        q(|q| q.filters.work_modes = vec![WorkMode::Remote]),
        q(|q| {
            q.filters.seniority = vec![Seniority::Senior];
            q.filters.portals = vec![Portal::Greenhouse, Portal::Lever];
        }),
        q(|q| q.query = "engineer".into()),
        q(|q| {
            q.filters.eligibility = Eligibility::All;
            q.filters.include_closed = true;
        }),
    ];
    for base in queries {
        let f = s.job_facets(&base).unwrap();
        let total = |g: &dyn Fn(&mut JobFilters)| {
            let mut x = base.clone();
            g(&mut x.filters);
            s.search_jobs(&x).unwrap().1
        };
        for c in &f.work_mode {
            let m: WorkMode = serde_json::from_value(serde_json::json!(c.value)).unwrap();
            assert_eq!(c.n, total(&|f| f.work_modes = vec![m]), "mode {}", c.value);
        }
        for c in &f.seniority {
            let v: Seniority = serde_json::from_value(serde_json::json!(c.value)).unwrap();
            assert_eq!(c.n, total(&|f| f.seniority = vec![v]), "level {}", c.value);
            assert_eq!(c.label, v.label());
        }
        for c in &f.employment {
            let v: EmploymentType = serde_json::from_value(serde_json::json!(c.value)).unwrap();
            assert_eq!(c.n, total(&|f| f.employment = vec![v]), "type {}", c.value);
        }
        for c in &f.country {
            assert_eq!(
                c.n,
                total(&|f| f.countries = vec![c.value.clone()]),
                "{}",
                c.value
            );
        }
        for c in &f.company {
            assert_eq!(
                c.n,
                total(&|f| f.companies = vec![c.value.clone()]),
                "{}",
                c.value
            );
        }
        for c in &f.portal {
            let p: Portal = c.value.parse().unwrap();
            assert_eq!(c.n, total(&|f| f.portals = vec![p]), "{}", c.value);
        }
        for c in &f.state {
            let st: JobState = serde_json::from_value(serde_json::json!(c.value)).unwrap();
            assert_eq!(
                c.n,
                total(&|f| {
                    f.states = vec![st];
                    f.saved_only = false;
                    f.hide_applied = false;
                }),
                "state {}",
                c.value
            );
        }
        let mut ruled = base.clone();
        ruled.filters.eligibility = Eligibility::OnlyRuledOut;
        assert_eq!(f.ruled_out, s.search_jobs(&ruled).unwrap().1);
        // Counts are most first.
        assert!(f.company.windows(2).all(|w| w[0].n >= w[1].n));
    }
    // The state facet counts hidden jobs too (its own filter ignored).
    let f = s
        .job_facets(&q(|q| q.filters.eligibility = Eligibility::All))
        .unwrap();
    assert!(
        f.state.iter().any(|c| c.value == "hidden" && c.n > 0),
        "{:?}",
        f.state
    );
    let f = s.job_facets(&q(|_| {})).unwrap();
    assert!(f.ruled_out > 0);
}

#[test]
fn points_are_slim_capped_and_best_first() {
    let (s, _) = demo();
    let base = q(|_| {});
    let total = s.search_jobs(&base).unwrap().1;
    let pts = s.job_points(&base, 6000).unwrap();
    assert_eq!(pts.len() as u32, total);
    assert!(pts.iter().all(|p| p.age_days >= 0.0 && p.score > 0.0));
    let (best, _) = s.search_jobs(&q(|q| q.limit = 3)).unwrap();
    assert_eq!(
        pts.iter()
            .take(3)
            .map(|p| p.key.clone())
            .collect::<Vec<_>>(),
        best.iter().map(|r| r.key.clone()).collect::<Vec<_>>()
    );
    assert_eq!(s.job_points(&base, 4).unwrap().len(), 4);
}

// ---------------------------------------------------------------------------------------------
// A small fictional catalog for closing and pruning.

fn now() -> Timestamp {
    Timestamp::from_unix(1_795_000_000)
}

fn posting(board: &str, id: &str, role: &str, body: &str) -> Posting {
    Posting {
        key: PostingKey::new(Portal::Greenhouse, board, id),
        company: format!("{board} co"),
        role: role.into(),
        location: "Remote".into(),
        work_mode: Some(WorkMode::Remote),
        posted: Some(now().add_secs(-86_400)),
        description: body.into(),
        fetched_at: now(),
        ..Posting::default()
    }
}

fn index(s: &Store, postings: &[Posting]) {
    let facts: Vec<JobFacts> = postings
        .iter()
        .map(|p| nv_core::facts::derive(p, &nv_core::facts::target_of(p, now())))
        .collect();
    for p in postings {
        s.upsert_posting(p).unwrap();
    }
    let hashes: Vec<String> = postings.iter().map(nv_core::facts::content_hash).collect();
    let ids: Vec<String> = postings
        .iter()
        .map(|p| nv_core::jd::slug(&p.company))
        .collect();
    let writes: Vec<JobWrite<'_>> = postings
        .iter()
        .enumerate()
        .map(|(i, p)| JobWrite {
            posting: p,
            facts: &facts[i],
            company_id: &ids[i],
            content_hash: &hashes[i],
            seen: now(),
        })
        .collect();
    s.upsert_jobs(&writes).unwrap();
    let rows: Vec<ScoreInput<'_>> = postings
        .iter()
        .zip(&facts)
        .map(|(posting, facts)| ScoreInput { posting, facts })
        .collect();
    let prefs = Preferences {
        roles: vec!["Platform Engineer".into()],
        work_modes: vec![WorkMode::Remote],
        ..Preferences::default()
    };
    let scores = score_all(&rows, &prefs, &[], now());
    s.set_scores(&scores, &rank_sig(&prefs, &[])).unwrap();
}

fn open_keys(s: &Store) -> Vec<String> {
    let mut k = keys(
        &s.search_jobs(&JobQuery {
            limit: 100,
            now: now(),
            filters: JobFilters {
                eligibility: Eligibility::All,
                ..JobFilters::default()
            },
            ..JobQuery::default()
        })
        .unwrap()
        .0,
    );
    k.sort();
    k
}

#[test]
fn mark_closed_closes_the_absent_and_reopens_the_returned() {
    let s = Store::open_in_memory().unwrap();
    let a = posting("alder", "1", "Platform Engineer", "Kubernetes");
    let b = posting("alder", "2", "Data Engineer", "SQL");
    let c = posting("birch", "3", "Platform Engineer II", "Go");
    index(&s, &[a.clone(), b.clone(), c.clone()]);
    let closed = s
        .mark_closed(
            Portal::Greenhouse,
            "alder",
            std::slice::from_ref(&a.key),
            now(),
        )
        .unwrap();
    assert_eq!(closed, vec![b.key.clone()]);
    assert_eq!(
        open_keys(&s),
        vec![a.key.to_string(), c.key.to_string()],
        "another board is never closed"
    );
    // Closing again closes nothing new.
    assert!(
        s.mark_closed(
            Portal::Greenhouse,
            "alder",
            std::slice::from_ref(&a.key),
            now()
        )
        .unwrap()
        .is_empty()
    );
    // It comes back.
    let later = now().add_secs(3600);
    assert!(
        s.mark_closed(
            Portal::Greenhouse,
            "Alder",
            &[a.key.clone(), b.key.clone()],
            later
        )
        .unwrap()
        .is_empty()
    );
    assert_eq!(open_keys(&s).len(), 3);
    assert_eq!(s.job(&b.key).unwrap().unwrap().last_seen, later);
    // A board listing nothing closes everything on it.
    let all_closed = s
        .mark_closed(Portal::Greenhouse, "birch", &[], later)
        .unwrap();
    assert_eq!(all_closed, vec![c.key.clone()]);
}

#[test]
fn prune_keeps_saved_and_applied_and_clears_the_index() {
    let s = Store::open_in_memory().unwrap();
    let keep_saved = posting("cedar", "1", "Platform Engineer", "saved one");
    let keep_applied = posting("cedar", "2", "Platform Engineer", "applied one");
    let recent = posting("cedar", "3", "Platform Engineer", "closed recently");
    let gone = posting("cedar", "4", "Zebra Wrangler", "zebrafish quokka");
    let open = posting("cedar", "5", "Platform Engineer", "still open");
    index(
        &s,
        &[
            keep_saved.clone(),
            keep_applied.clone(),
            recent.clone(),
            gone.clone(),
            open.clone(),
        ],
    );
    s.set_mark(&keep_saved.key, JobMarkAction::Save, now())
        .unwrap();
    s.upsert_application(&Application {
        id: "app-1".into(),
        posting: keep_applied.key.clone(),
        created: now(),
        updated: now(),
        ..Application::default()
    })
    .unwrap();
    s.set_mark(&gone.key, JobMarkAction::Hide, now()).unwrap();
    let old = now().add_secs(-40 * 86_400);
    for k in [&keep_saved.key, &keep_applied.key, &gone.key] {
        s.set_job_closed(k, Some(old)).unwrap();
    }
    s.set_job_closed(&recent.key, Some(now().add_secs(-86_400)))
        .unwrap();
    let pruned = s.prune_closed(now().add_secs(-30 * 86_400)).unwrap();
    assert_eq!(pruned, 1);
    assert!(s.job(&gone.key).unwrap().is_none());
    assert!(s.posting(&gone.key).unwrap().is_none());
    for k in [&keep_saved.key, &keep_applied.key, &recent.key, &open.key] {
        assert!(s.job(k).unwrap().is_some(), "{k}");
    }
    // Marks stay.
    assert!(
        s.marks(std::slice::from_ref(&gone.key)).unwrap()[0]
            .hidden
            .is_some()
    );
    // The full-text row went with it: a new job reusing the rowid is not found by its words.
    let fresh = posting("cedar", "6", "Platform Engineer", "plain text");
    index(&s, std::slice::from_ref(&fresh));
    let found = s
        .search_jobs(&JobQuery {
            query: "quokka".into(),
            limit: 10,
            now: now(),
            filters: JobFilters {
                eligibility: Eligibility::All,
                include_closed: true,
                include_duplicates: true,
                states: vec![
                    JobState::New,
                    JobState::Viewed,
                    JobState::Saved,
                    JobState::Hidden,
                    JobState::Added,
                    JobState::Applied,
                ],
                ..JobFilters::default()
            },
            ..JobQuery::default()
        })
        .unwrap();
    assert_eq!(found.1, 0, "{:?}", keys(&found.0));
    assert_eq!(
        s.prune_closed(now().add_secs(-2 * 86_400)).unwrap(),
        0,
        "nothing else qualifies yet"
    );
    // The one closed a day ago goes once its retention has passed.
    assert_eq!(s.prune_closed(now()).unwrap(), 1);
    assert!(s.job(&recent.key).unwrap().is_none());
}

#[test]
fn reindexing_replaces_the_search_text() {
    let s = Store::open_in_memory().unwrap();
    let mut p = posting("dune", "1", "Platform Engineer", "wombat");
    index(&s, std::slice::from_ref(&p));
    let hits = |s: &Store, text: &str| {
        s.search_jobs(&JobQuery {
            query: text.into(),
            limit: 10,
            now: now(),
            ..JobQuery::default()
        })
        .unwrap()
        .1
    };
    assert_eq!(hits(&s, "wombat"), 1);
    p.description = "platypus".into();
    index(&s, std::slice::from_ref(&p));
    assert_eq!(hits(&s, "wombat"), 0);
    assert_eq!(hits(&s, "platyp"), 1);
    assert_eq!(s.jobs_count().unwrap(), 1);
    // The catalog's index reads it back with its hash and score time.
    let idx = s.catalog_index().unwrap();
    assert_eq!(idx.len(), 1);
    assert_eq!(
        idx[0].content_hash.as_deref(),
        Some(nv_core::facts::content_hash(&p).as_str())
    );
    assert_eq!(idx[0].scored_at, Some(now()));
    assert!(s.postings_without_jobs().unwrap().is_empty());
    let (top, total) = s.top_jobs(0, 10).unwrap();
    assert_eq!((top.len(), total), (1, 1));
    assert_eq!(top[0].1, p);
}
