//! The cheapest-step ladder and assembled letters. One test per spec invariant (build spec
//! section 5), plus the honesty, page-budget and bold tests ported from `engine.test.ts`.
//! The demo workspace and the extra text here are fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::demo::{DemoWorkspace, workspace};
use nv_core::tailor::{self, doc_text, estimate_lines, reaim_bold};
use nv_core::*;

fn plain(s: &str) -> String {
    s.replace("**", "")
}

fn target_for(ws: &DemoWorkspace, board: &str) -> Target {
    let p = ws.postings.iter().find(|p| p.key.board == board).unwrap();
    posting_target(ws, p, &p.description)
}

fn posting_target(ws: &DemoWorkspace, p: &Posting, text: &str) -> Target {
    parse_posting(
        text,
        &ParseHints {
            company: Some(p.company.clone()),
            role: Some(p.role.clone()),
            location: Some(p.location.clone()),
            source: Some(p.url.clone()),
            posting: Some(p.key.clone()),
            now: ws.now,
            ..ParseHints::default()
        },
    )
}

fn plan(
    view: &WorkspaceView,
    t: &Target,
    versions: &[ResumeVersion],
    settings: &Settings,
) -> TailorPlan {
    let aliases = AliasTable::with_skills(&view.skills);
    plan_tailor(&TailorInput {
        ws: view,
        target: t,
        versions,
        settings,
        aliases: &aliases,
    })
}

fn bullets(doc: &ResumeDoc) -> Vec<&ResumeBullet> {
    doc.experience
        .iter()
        .chain(&doc.projects)
        .flat_map(|e| &e.bullets)
        .collect()
}

fn boards(ws: &DemoWorkspace) -> Vec<String> {
    ws.postings.iter().map(|p| p.key.board.clone()).collect()
}

fn unconfirmed(view: &WorkspaceView) -> Vec<String> {
    view.skills
        .iter()
        .filter(|s| !s.confirmed)
        .map(|s| s.name.clone())
        .collect()
}

fn approved(id: &str, doc: ResumeDoc, ws: &DemoWorkspace) -> ResumeVersion {
    ResumeVersion {
        id: id.into(),
        created: ws.now,
        template: "jake".into(),
        bullet_ids: bullets(&doc).iter().map(|b| b.id.clone()).collect(),
        doc,
        approved_at: Some(ws.now),
        step: TailorStep::Assemble,
        ..ResumeVersion::default()
    }
}

// ---------------------------------------------------------------------------------------------
// Invariants
// ---------------------------------------------------------------------------------------------

#[test]
fn invariant_my_skills_puts_no_unconfirmed_term_in_a_doc() {
    let ws = workspace();
    assert_eq!(ws.settings.skill_matching, SkillMatching::MySkills);
    let terms = unconfirmed(&ws.view);
    assert_eq!(terms.len(), 4);
    for board in boards(&ws) {
        let t = target_for(&ws, &board);
        for versions in [&[][..], &ws.versions[..]] {
            let p = plan(&ws.view, &t, versions, &ws.settings);
            let text = doc_text(&p.doc);
            for term in &terms {
                assert!(!hits(&text, term), "{board}: {term} in the doc");
            }
            assert!(p.overlay.added.is_empty());
        }
    }
    // The Loomstack posting asks for WebAssembly, which is only a proposed skill: a gap.
    let p = plan(&ws.view, &target_for(&ws, "loomstack"), &[], &ws.settings);
    assert!(p.gaps.contains(&"WebAssembly".to_string()), "{:?}", p.gaps);
}

#[test]
fn invariant_a_bullet_naming_an_unconfirmed_skill_is_held_back() {
    let ws = workspace();
    let mut view = ws.view.clone();
    let tw = view.notes.iter_mut().find(|n| n.id == "tidewatch").unwrap();
    tw.bullets.push(NoteBullet {
        id: "tw-http".into(),
        text: "Served the query API over **Axum** with **Rust** and **Tokio**, answering 2,000 requests a second.".into(),
        verified: true,
        ..Default::default()
    });
    let t = target_for(&ws, "loomstack");
    let p = plan(&view, &t, &[], &ws.settings);
    assert!(!hits(&doc_text(&p.doc), "Axum"));
    assert!(
        p.left_off.iter().any(|l| l.contains("Axum")),
        "{:?}",
        p.left_off
    );
    // Once confirmed, it may ship.
    view.skills
        .iter_mut()
        .find(|s| s.name == "Axum")
        .unwrap()
        .confirmed = true;
    let p = plan(&view, &t, &[], &ws.settings);
    assert!(bullets(&p.doc).iter().any(|b| b.id == "tw-http"));
}

#[test]
fn invariant_overlay_terms_appear_only_in_the_skills_section() {
    let ws = workspace();
    let settings = Settings {
        skill_matching: SkillMatching::AllPostingKeywords,
        ..ws.settings.clone()
    };
    let t = target_for(&ws, "fernway");
    let p = plan(&ws.view, &t, &[], &settings);
    assert_eq!(p.overlay.added, p.gaps);
    for k in ["Pulumi", "Datadog", "Envoy"] {
        assert!(p.overlay.added.contains(&k.to_string()), "{:?}", p.overlay);
    }
    let text = doc_text(&p.doc);
    for k in &p.overlay.added {
        assert!(!hits(&text, k), "{k} already in the plan's doc");
    }
    let shown = apply_overlay(&p.doc, &p.overlay);
    assert_eq!(shown.name, p.doc.name);
    assert_eq!(shown.contact, p.doc.contact);
    assert_eq!(shown.education, p.doc.education);
    assert_eq!(shown.experience, p.doc.experience);
    assert_eq!(shown.projects, p.doc.projects);
    let skills: Vec<&String> = shown.skills.iter().flat_map(|l| &l.items).collect();
    for k in &p.overlay.added {
        assert!(skills.contains(&k), "{k} not in skills");
        assert!(
            !bullets(&shown).iter().any(|b| hits(&b.text, k)),
            "{k} in a bullet"
        );
    }
    let tools = shown
        .skills
        .iter()
        .find(|l| l.category == "Tools/Platforms")
        .unwrap();
    assert!(tools.items.contains(&"Datadog".to_string()));
    // A reused version never carries the overlay; it is applied per application.
    let reused = plan(&ws.view, &t, &ws.versions, &settings);
    assert_eq!(reused.step, TailorStep::Reuse);
    assert_eq!(&reused.doc, &ws.version("v-platform").unwrap().doc);
    assert!(!reused.overlay.added.is_empty());
}

#[test]
fn apply_overlay_adds_missing_categories_in_order() {
    let doc = ResumeDoc {
        skills: vec![SkillLine {
            category: "Tools/Platforms".into(),
            items: vec!["AWS".into()],
        }],
        ..ResumeDoc::default()
    };
    let overlay = KeywordOverlay {
        added: vec!["Elixir".into(), "aws".into(), "HIPAA".into(), " ".into()],
    };
    let out = apply_overlay(&doc, &overlay);
    assert_eq!(out.skills[0].category, "Languages");
    assert_eq!(out.skills[0].items, vec!["Elixir"]);
    assert_eq!(out.skills[1].items, vec!["AWS", "HIPAA"]);
    assert_eq!(apply_overlay(&doc, &KeywordOverlay::default()), doc);
}

#[test]
fn invariant_a_verify_bullet_never_ships() {
    let ws = workspace();
    let held: Vec<(String, String)> = ws
        .view
        .notes
        .iter()
        .flat_map(|n| n.bullets.iter().filter(|b| !b.verified))
        .map(|b| (b.id.clone(), plain(&b.text)))
        .collect();
    // Round 4: the demo's proposed bullets are unverified too; one confirmed `(verify)` bullet.
    let marked: Vec<&NoteBullet> = ws
        .view
        .notes
        .iter()
        .flat_map(|n| n.bullets.iter().filter(|b| !b.verified && b.confirmed))
        .collect();
    assert_eq!(marked.len(), 1);
    assert!(held.len() > 1, "and proposed ones");
    // Even when the bank holds a copy of it.
    let mut view = ws.view.clone();
    let oncall = &(marked[0].id.clone(), plain(&marked[0].text));
    view.bank.bullets.push(BankBullet {
        id: oncall.0.clone(),
        project: "brightwater".into(),
        themes: vec!["platform-infra".into(), "observability".into()],
        text: oncall.1.clone(),
        source: "import".into(),
        template: "jake".into(),
        keywords: vec!["on-call".into()],
    });
    for board in boards(&ws) {
        let t = target_for(&ws, &board);
        for v in [&ws.view, &view] {
            let p = plan(v, &t, &[], &ws.settings);
            for b in bullets(&p.doc) {
                assert_ne!(b.id, oncall.0, "{board}");
                assert_ne!(plain(&b.text), oncall.1, "{board}");
                for h in &held {
                    assert_ne!(b.id, h.0, "{board}");
                }
            }
        }
    }
    // A stored version holding it is never reused.
    let mut tainted = ws.version("v-platform").unwrap().clone();
    tainted.doc.experience[0].bullets.push(ResumeBullet {
        id: oncall.0.clone(),
        text: oncall.1.clone(),
        note_id: "brightwater".into(),
        bank_id: None,
    });
    let p = plan(
        &ws.view,
        &target_for(&ws, "fernway"),
        &[tainted],
        &ws.settings,
    );
    assert_eq!(p.step, TailorStep::Assemble);
}

#[test]
fn invariant_reuse_returns_the_stored_doc_byte_for_byte() {
    let ws = workspace();
    let p = plan(
        &ws.view,
        &target_for(&ws, "fernway"),
        &ws.versions,
        &ws.settings,
    );
    assert_eq!(p.step, TailorStep::Reuse);
    assert_eq!(p.version_id.as_deref(), Some("v-platform"));
    let stored = ws.version("v-platform").unwrap();
    assert_eq!(
        serde_json::to_vec(&p.doc).unwrap(),
        serde_json::to_vec(&stored.doc).unwrap()
    );
    assert_eq!(doc_text(&p.doc), doc_text(&stored.doc));
    assert!(p.gap_requests.is_empty());
    assert!(!p.step.used_ai());
}

#[test]
fn invariant_the_same_inputs_give_the_same_plan() {
    let ws = workspace();
    let settings = Settings {
        skill_matching: SkillMatching::AllPostingKeywords,
        ..ws.settings.clone()
    };
    for board in boards(&ws) {
        let t = target_for(&ws, &board);
        for versions in [&[][..], &ws.versions[..]] {
            let a = plan(&ws.view, &t, versions, &settings);
            let b = plan(&ws.view, &t, versions, &settings);
            assert_eq!(a, b, "{board}");
            assert_eq!(
                serde_json::to_string(&a).unwrap(),
                serde_json::to_string(&b).unwrap()
            );
        }
    }
}

#[test]
fn invariant_a_second_posting_with_the_same_keywords_plans_reuse() {
    let ws = workspace();
    let fernway = ws
        .postings
        .iter()
        .find(|p| p.key.board == "fernway")
        .unwrap();
    let first = plan(&ws.view, &target_for(&ws, "fernway"), &[], &ws.settings);
    assert_eq!(first.step, TailorStep::Assemble);
    assert!(first.version_id.is_none());
    let v = approved("v-new", first.doc.clone(), &ws);

    // Another employer, another title, the same requirement lines.
    let other = Posting {
        key: PostingKey::new(
            Portal::Lever,
            "tessel",
            "11111111-2222-4333-8444-555555555555",
        ),
        company: "Tessel".into(),
        role: "Infrastructure Engineer".into(),
        ..fernway.clone()
    };
    let text = fernway.description.replace("Fernway", "Tessel");
    let second = plan(
        &ws.view,
        &posting_target(&ws, &other, &text),
        std::slice::from_ref(&v),
        &ws.settings,
    );
    assert_eq!(second.step, TailorStep::Reuse);
    assert_eq!(second.version_id.as_deref(), Some("v-new"));
    assert_eq!(second.doc, v.doc);
    assert_eq!(second.coverage, first.coverage);

    // Not when the version is stale, unapproved, or on another template.
    let t = posting_target(&ws, &other, &text);
    for bad in [
        ResumeVersion {
            stale: true,
            ..v.clone()
        },
        ResumeVersion {
            approved_at: None,
            ..v.clone()
        },
        ResumeVersion {
            template: "classic".into(),
            ..v.clone()
        },
    ] {
        assert_eq!(
            plan(&ws.view, &t, &[bad], &ws.settings).step,
            TailorStep::Assemble
        );
    }
}

#[test]
fn reuse_slack_decides_between_reuse_and_assemble() {
    let ws = workspace();
    let t = target_for(&ws, "fernway");
    let best = plan(&ws.view, &t, &[], &ws.settings);
    // A thin version covering far less than the bank can.
    let mut thin = approved("v-thin", best.doc.clone(), &ws);
    thin.doc.experience.truncate(1);
    thin.doc.experience[0].bullets.truncate(1);
    thin.doc.projects.clear();
    thin.doc.skills.clear();
    let p = plan(&ws.view, &t, std::slice::from_ref(&thin), &ws.settings);
    assert_eq!(p.step, TailorStep::Assemble);
    let lax = Settings {
        reuse_slack: 50,
        ..ws.settings.clone()
    };
    assert_eq!(plan(&ws.view, &t, &[thin], &lax).step, TailorStep::Reuse);
}

// ---------------------------------------------------------------------------------------------
// Selection, honesty, budget
// ---------------------------------------------------------------------------------------------

#[test]
fn only_sentences_from_the_notes_and_bank_verbatim_apart_from_bold() {
    let ws = workspace();
    let known: Vec<String> = ws
        .view
        .notes
        .iter()
        .flat_map(|n| n.bullets.iter().filter(|b| b.verified))
        .map(|b| plain(&b.text))
        .chain(ws.view.bank.bullets.iter().map(|b| plain(&b.text)))
        .collect();
    for board in boards(&ws) {
        let p = plan(&ws.view, &target_for(&ws, &board), &[], &ws.settings);
        let used = bullets(&p.doc);
        assert!(used.len() > 4, "{board}");
        for b in used {
            assert!(known.contains(&plain(&b.text)), "{board}: {}", b.text);
        }
    }
}

#[test]
fn keeps_every_real_job_and_stays_inside_the_page_budget() {
    let ws = workspace();
    for board in boards(&ws) {
        let p = plan(&ws.view, &target_for(&ws, &board), &[], &ws.settings);
        let jobs: Vec<&str> = p
            .doc
            .experience
            .iter()
            .map(|e| e.note_id.as_str())
            .collect();
        assert_eq!(jobs, vec!["brightwater", "quillmark"], "{board}");
        assert!(p.doc.experience.iter().all(|e| e.bullets.len() >= 3));
        assert!((1..=3).contains(&p.doc.projects.len()));
        assert!(estimate_lines(&p.doc) <= 61.0);
        assert_eq!(p.doc.experience[0].heading, "Brightwater Freight");
        assert_eq!(p.doc.name, "Juno Marsh");
    }
}

#[test]
fn skills_are_confirmed_and_spelled_as_the_posting_spells_them() {
    let ws = workspace();
    let p = ws
        .postings
        .iter()
        .find(|p| p.key.board == "halden")
        .unwrap();
    let text = "Backend Engineer at Halden\n\nRequirements\n- Production Golang services\n- Postgres and SQL tuning\n- Kafka\n";
    let t = posting_target(&ws, p, text);
    let plan = plan(&ws.view, &t, &[], &ws.settings);
    let items: Vec<&String> = plan.doc.skills.iter().flat_map(|l| &l.items).collect();
    for k in ["Golang", "Postgres", "SQL", "Kafka"] {
        assert!(items.iter().any(|i| *i == k), "{k} in {items:?}");
    }
    assert!(!items.iter().any(|i| *i == "Go" || *i == "PostgreSQL"));
    let langs = &plan.doc.skills[0];
    assert_eq!(langs.category, "Languages");
    // Posting keywords first (lexicon terms, then the prose tokens), then the rest.
    assert_eq!(langs.items[..2], ["SQL", "Golang"], "{langs:?}");
    let aliases = AliasTable::with_skills(&ws.view.skills);
    for i in items {
        assert!(
            ws.view.confirmed_skills().any(|s| std::iter::once(&s.name)
                .chain(&s.aliases)
                .any(|n| aliases.same(n, i))),
            "{i} is not a confirmed skill"
        );
    }
}

/// A long (three-line) bullet; `n` 2 to 5 give four different accomplishments (not wordings of
/// one, which the assembly would keep only one of).
fn long(n: usize, what: &str) -> String {
    match n % 4 {
        2 => format!(
            "Rebuilt the {what} pipeline end to end so {n} regional depots could publish schedules without manual exports, cutting the nightly run from {n}0 minutes to {n} and removing three hand-kept spreadsheets that the operations team had relied on for years before."
        ),
        3 => format!(
            "Designed a replay tool for {what} topics that lets support staff reproduce any customer complaint from the last {n} weeks on a laptop, which turned week-long investigations into afternoon fixes and gave product managers real traces to plan with."
        ),
        0 => format!(
            "Mentored {n} new hires through their first quarter on the {what} codebase with paired reviews, written onboarding guides and a sandbox cluster of their own, so every one of them shipped a production change within a fortnight of starting there."
        ),
        _ => format!(
            "Negotiated the retirement of a legacy vendor contract after proving the {what} rewrite handled {n}x the seasonal peak load, saving a six-figure annual licence fee and freeing two engineers from on-call duty on a system nobody wanted to touch."
        ),
    }
}

#[test]
fn trimming_shrinks_projects_first_and_keeps_three_bullets_per_job() {
    let ws = workspace();
    let mut view = ws.view.clone();
    for note in &mut view.notes {
        let base = note.id.clone();
        for i in 0..4 {
            note.bullets.push(NoteBullet {
                id: format!("{base}-long-{i}"),
                text: long(i + 2, &format!("{base} Kafka")),
                verified: true,
                ..Default::default()
            });
        }
    }
    let p = plan(&view, &target_for(&ws, "saltmarsh"), &[], &ws.settings);
    assert!(estimate_lines(&p.doc) <= 61.0, "{}", estimate_lines(&p.doc));
    for e in &p.doc.experience {
        assert!(
            e.bullets.len() >= 3,
            "{} has {}",
            e.heading,
            e.bullets.len()
        );
    }
    assert!(p.doc.projects.len() <= 3);
    // Something had to go, and the first thing to go was a project bullet.
    assert!(
        ["Tidewatch:", "Ledgerline:", "Harbor Map:"]
            .iter()
            .any(|h| p.left_off.first().is_some_and(|l| l.starts_with(h))),
        "{:?}",
        p.left_off
    );
    // Project bullets went before any job bullet.
    let is_job_cut =
        |l: &String| l.starts_with("Brightwater Freight:") || l.starts_with("Quillmark:");
    let is_project_bullet_cut = |l: &String| {
        ["Tidewatch:", "Ledgerline:", "Harbor Map:"]
            .iter()
            .any(|h| l.starts_with(h))
    };
    let first_job_cut = p.left_off.iter().position(is_job_cut);
    let last_project_bullet_cut = p.left_off.iter().rposition(is_project_bullet_cut);
    assert!(last_project_bullet_cut.is_some(), "{:?}", p.left_off);
    if let (Some(j), Some(pr)) = (first_job_cut, last_project_bullet_cut) {
        assert!(pr < j, "{:?}", p.left_off);
    }
}

/// Round 4 (§3.4) replaces the round-2 trimming ladder (third project, coursework, then job
/// bullets down to three): the page is filled in rank order against the page test instead, the
/// current job kept first, at most `max_bullets_per_entry` bullets an entry.
#[test]
fn a_heavy_workspace_fills_in_rank_order_inside_the_page_budget() {
    let ws = workspace();
    let mut view = ws.view.clone();
    for note in view.notes.iter_mut().filter(|n| n.kind == NoteKind::Job) {
        let base = note.id.clone();
        for i in 0..6 {
            note.bullets.push(NoteBullet {
                id: format!("{base}-xl-{i}"),
                text: format!("{} {}", long(i + 2, "Kafka"), long(i + 3, "Postgres")),
                verified: true,
                ..Default::default()
            });
        }
    }
    view.bank.bullets.clear();
    let p = plan(&view, &target_for(&ws, "saltmarsh"), &[], &ws.settings);
    assert!(estimate_lines(&p.doc) <= 61.0, "{}", estimate_lines(&p.doc));
    // The current job is kept (and first).
    assert_eq!(p.doc.experience[0].note_id, "brightwater");
    let cap = usize::from(ws.settings.assembly.max_bullets_per_entry);
    for e in p.doc.experience.iter().chain(&p.doc.projects) {
        assert!(
            e.bullets.len() <= cap,
            "{} has {}",
            e.heading,
            e.bullets.len()
        );
        assert!(!e.bullets.is_empty() || e.note_id == "brightwater");
    }
    // Something did not fit, and it is listed.
    assert!(!p.left_off.is_empty());
    // Nothing more fits: any one left-off bullet of an entry on the page would overflow.
    assert!(
        estimate_lines(&p.doc) > 61.0 - 8.0,
        "{}",
        estimate_lines(&p.doc)
    );
}

#[test]
fn reaims_bold_without_changing_the_sentence() {
    let s = "Built a **Python** job that loads rows into PostgreSQL nightly.";
    let out = reaim_bold(s, &["PostgreSQL".into()]);
    assert_eq!(plain(&out), plain(s));
    assert!(out.contains("**PostgreSQL**"));
    assert!(!out.contains("**Python**"));
    // Round 4: bold only real keywords; a sentence holding none carries no bold at all.
    assert_eq!(reaim_bold(s, &["Kubernetes".into()]), plain(s));
    let many: Vec<String> = ["a", "b", "c", "d", "e"].map(String::from).to_vec();
    assert_eq!(reaim_bold("a b c d e", &many).matches("**").count(), 8);
}

#[test]
fn page_estimate() {
    assert_eq!(estimate_lines(&ResumeDoc::default()), 4.0);
    let ws = workspace();
    let n = estimate_lines(&ws.version("v-platform").unwrap().doc);
    assert!(n > 30.0 && n < 61.0, "{n}");
}

// ---------------------------------------------------------------------------------------------
// Gap filling
// ---------------------------------------------------------------------------------------------

#[test]
fn gap_requests_only_for_supported_must_haves_at_most_two() {
    let ws = workspace();
    let t = target_for(&ws, "fernway");
    let p = plan(&ws.view, &t, &[], &ws.settings);
    assert_eq!(ws.settings.gap_fill, GapFill::MustHavesOnly);
    assert!(!p.gap_requests.is_empty() && p.gap_requests.len() <= 2);
    let aliases = AliasTable::with_skills(&ws.view.skills);
    let bullet_text = bullets(&p.doc)
        .iter()
        .map(|b| plain(&b.text))
        .collect::<Vec<_>>()
        .join("\n");
    for r in &p.gap_requests {
        assert!(!p.gaps.contains(&r.keyword), "{} is a gap", r.keyword);
        assert!(!covered(&r.keyword, &norm(&bullet_text), &aliases));
        assert!(
            p.doc
                .experience
                .iter()
                .chain(&p.doc.projects)
                .any(|e| e.note_id == r.note_id)
        );
        assert!(!r.facts.is_empty());
        assert!(
            r.facts.iter().all(|f| !f.contains("on-call rotation")),
            "a (verify) fact was sent"
        );
    }
    let off = Settings {
        gap_fill: GapFill::Off,
        ..ws.settings.clone()
    };
    assert!(plan(&ws.view, &t, &[], &off).gap_requests.is_empty());
}

#[test]
fn approved_gap_bullets_are_placed_under_their_notes() {
    let ws = workspace();
    let p = plan(&ws.view, &target_for(&ws, "fernway"), &[], &ws.settings);
    let r = p.gap_requests[0].clone();
    let before = p.coverage.covered.len();
    let good = GapBullet {
        id: "gap-1".into(),
        keyword: r.keyword.clone(),
        note_id: r.note_id.clone(),
        text: format!(
            "Ran the shared **{}** footprint for 40 services, with budgets and tagging that cut idle spend by a third.",
            r.keyword
        ),
    };
    let unasked = GapBullet {
        id: "gap-2".into(),
        keyword: "Cobol".into(),
        ..good.clone()
    };
    let claims_a_gap = GapBullet {
        id: "gap-3".into(),
        text: format!("Managed {} with Pulumi.", r.keyword),
        ..good.clone()
    };
    let aliases = AliasTable::with_skills(&ws.view.skills);
    let out = apply_gap_bullets(
        p.clone(),
        vec![unasked, claims_a_gap, good],
        &ws.view,
        &aliases,
    );
    assert_eq!(out.step, TailorStep::GapFill);
    assert!(out.version_id.is_none());
    let entry = out
        .doc
        .experience
        .iter()
        .chain(&out.doc.projects)
        .find(|e| e.note_id == r.note_id)
        .unwrap();
    assert!(entry.bullets.iter().any(|b| b.id == "gap-1"));
    let ids: Vec<&str> = bullets(&out.doc).iter().map(|b| b.id.as_str()).collect();
    assert!(!ids.contains(&"gap-2") && !ids.contains(&"gap-3"));
    // The skills line already covered the keyword; coverage never goes down.
    assert!(out.coverage.covered.contains(&r.keyword));
    assert!(out.coverage.covered.len() >= before);
    assert_eq!(out.coverage.total(), p.coverage.total());
    assert!(!out.gap_requests.iter().any(|x| x.keyword == r.keyword));
    // Nothing placed: the plan comes back unchanged.
    assert_eq!(
        apply_gap_bullets(p.clone(), Vec::new(), &ws.view, &aliases),
        p
    );
}

#[test]
fn a_gap_bullet_for_a_note_outside_the_doc_adds_its_entry() {
    let p = TailorPlan {
        step: TailorStep::Assemble,
        coverage: Coverage {
            pct: 0,
            covered: vec![],
            missing: vec!["Terraform".into()],
        },
        gap_requests: vec![GapRequest {
            keyword: "Terraform".into(),
            note_id: "side-project".into(),
            facts: vec!["A note".into()],
            replaces: None,
        }],
        ..TailorPlan::default()
    };
    let ws = WorkspaceView {
        notes: vec![ProjectNote {
            id: "side-project".into(),
            name: "Fieldglass".into(),
            kind: NoteKind::Project,
            role: "Sole developer".into(),
            dates: "2025".into(),
            link: "fieldglass.example".into(),
            ..ProjectNote::default()
        }],
        ..WorkspaceView::default()
    };
    let out = apply_gap_bullets(
        p,
        vec![GapBullet {
            id: "g".into(),
            keyword: "terraform".into(),
            note_id: "side-project".into(),
            text: "Wrote the **Terraform** modules for a three-region test bed.".into(),
        }],
        &ws,
        &AliasTable::builtin(),
    );
    assert_eq!(out.doc.projects.len(), 1);
    let e = &out.doc.projects[0];
    assert_eq!(e.note_id, "side-project");
    // A proper entry from the note, not a bare one headed by its id.
    assert_eq!(e.heading, "Fieldglass");
    assert_eq!(e.sub, "Sole developer");
    assert_eq!(e.dates, "2025");
    assert_eq!(e.link, "fieldglass.example");
    assert_eq!(out.coverage.pct, 100);
}

#[test]
fn a_gap_bullet_for_a_job_outside_the_doc_goes_under_experience() {
    let ws = workspace();
    let job = ws.view.identity.experiences[0].clone();
    let p = TailorPlan {
        step: TailorStep::Assemble,
        coverage: Coverage {
            pct: 0,
            covered: vec![],
            missing: vec!["Terraform".into()],
        },
        gap_requests: vec![GapRequest {
            keyword: "Terraform".into(),
            note_id: job.id.clone(),
            facts: vec![],
            replaces: None,
        }],
        ..TailorPlan::default()
    };
    let out = apply_gap_bullets(
        p,
        vec![GapBullet {
            id: "g".into(),
            keyword: "Terraform".into(),
            note_id: job.id.clone(),
            text: "Moved the **Terraform** state for 30 services into one reviewed layout.".into(),
        }],
        &ws.view,
        &AliasTable::builtin(),
    );
    assert!(out.doc.projects.is_empty());
    assert_eq!(out.doc.experience.len(), 1);
    assert_eq!(out.doc.experience[0].heading, job.company);
    assert_eq!(out.doc.experience[0].sub, job.title);
    assert_eq!(out.doc.experience[0].dates, job.dates);
}

#[test]
fn gap_bullet_coverage_uses_the_callers_alias_table() {
    // `Fernscript` is a fictional skill spelled `fscript` in the bullet. Only the caller's
    // table (the user's confirmed skill aliases) knows the two are the same.
    let p = TailorPlan {
        step: TailorStep::Assemble,
        coverage: Coverage {
            pct: 0,
            covered: vec![],
            missing: vec!["Fernscript".into()],
        },
        gap_requests: vec![GapRequest {
            keyword: "Fernscript".into(),
            note_id: "side-project".into(),
            facts: vec![],
            replaces: None,
        }],
        ..TailorPlan::default()
    };
    let bullet = GapBullet {
        id: "g".into(),
        keyword: "Fernscript".into(),
        note_id: "side-project".into(),
        text: "Wrote the build tooling in **fscript** for four teams.".into(),
    };
    let skills = vec![Skill {
        id: "fernscript".into(),
        name: "Fernscript".into(),
        aliases: vec!["fscript".into()],
        confirmed: true,
        ..Skill::default()
    }];
    let ws = WorkspaceView::default();
    let with = apply_gap_bullets(
        p.clone(),
        vec![bullet.clone()],
        &ws,
        &AliasTable::with_skills(&skills),
    );
    assert_eq!(with.coverage.covered, vec!["Fernscript".to_string()]);
    assert_eq!(with.coverage.pct, 100);
    let without = apply_gap_bullets(p, vec![bullet], &ws, &AliasTable::builtin());
    assert!(without.coverage.covered.is_empty());
    assert_eq!(without.coverage.missing, vec!["Fernscript".to_string()]);
}

// ---------------------------------------------------------------------------------------------
// Letters
// ---------------------------------------------------------------------------------------------

#[test]
fn letters_are_assembled_from_the_users_own_points() {
    let ws = workspace();
    let t = target_for(&ws, "fernway");
    let letter = assemble_letter(&ws.view, &t, None);
    assert!(letter.starts_with("Dear Hiring Team,\n\n"));
    assert!(letter.contains("Senior Platform Engineer role at Fernway"));
    assert!(letter.contains(&ws.view.identity.self_intro));
    assert!(letter.ends_with("Best regards,\nJuno Marsh"));
    // The cover points of the best-matched themes, verbatim.
    let points: Vec<&str> = ws
        .view
        .bank
        .cover
        .iter()
        .map(|c| c.skeleton.as_str())
        .collect();
    assert!(
        points.iter().filter(|p| letter.contains(*p)).count() == 2,
        "{letter}"
    );
    assert_eq!(letter, assemble_letter(&ws.view, &t, None));
}

#[test]
fn letters_take_a_hook_and_obey_the_voice_bans() {
    let ws = workspace();
    let t = target_for(&ws, "fernway");
    let hook =
        "Freight that arrives on time matters to {company} — and to me. I am passionate about it.";
    let letter = assemble_letter(&ws.view, &t, Some(hook));
    assert!(letter.contains("Freight that arrives on time matters to Fernway, and to me."));
    assert!(!letter.contains('\u{2014}'));
    assert!(!letter.to_lowercase().contains("passionate"));
    // No bans: the hook is kept as written.
    let mut free = ws.view.clone();
    free.voice.bans.clear();
    assert!(assemble_letter(&free, &t, Some(hook)).contains("passionate"));
}

#[test]
fn letters_fall_back_to_the_centerpiece_bullet() {
    let ws = workspace();
    let mut view = ws.view.clone();
    view.bank.cover.clear();
    let letter = assemble_letter(&view, &target_for(&ws, "fernway"), None);
    let first = view
        .note("brightwater")
        .unwrap()
        .bullets
        .iter()
        .find(|b| b.verified)
        .unwrap();
    assert!(letter.contains(&plain(&first.text)));
    // Unknown company and role, empty identity: still a letter.
    let empty = assemble_letter(&WorkspaceView::default(), &Target::default(), None);
    assert!(empty.starts_with("Dear Hiring Team,"));
    assert!(empty.contains("the open role"));
    assert!(empty.ends_with("Best regards,"));
}

#[test]
fn held_back_unverified_bullets_are_counted_for_the_checks() {
    let note = |id: &str| ProjectNote {
        id: id.into(),
        name: id.into(),
        kind: NoteKind::Project,
        bullets: vec![
            NoteBullet {
                id: format!("{id}-ok"),
                text: "Shipped a fictional queue.".into(),
                verified: true,
                ..Default::default()
            },
            NoteBullet {
                id: format!("{id}-unsure"),
                text: "Cut costs by a third (verify)".into(),
                verified: false,
                ..Default::default()
            },
        ],
        ..ProjectNote::default()
    };
    let ws = WorkspaceView {
        notes: vec![note("alpha"), note("beta")],
        bank: Bank {
            bullets: vec![BankBullet {
                id: "bank-alpha-1".into(),
                project: "alpha".into(),
                text: "Halved build times (verify)".into(),
                ..BankBullet::default()
            }],
            ..Bank::default()
        },
        ..WorkspaceView::default()
    };
    let doc = |notes: &[&str]| ResumeDoc {
        projects: notes
            .iter()
            .map(|n| ResumeEntry {
                note_id: (*n).into(),
                ..ResumeEntry::default()
            })
            .collect(),
        ..ResumeDoc::default()
    };
    assert_eq!(tailor::held_back_unverified(&ws, &doc(&["alpha"])), 2);
    assert_eq!(
        tailor::held_back_unverified(&ws, &doc(&["alpha", "beta"])),
        3
    );
    assert_eq!(tailor::held_back_unverified(&ws, &doc(&[])), 0);
    // The demo's plan: whatever it holds back is counted, and nothing it shows is.
    let demo = workspace();
    let p = plan(
        &demo.view,
        &target_for(&demo, "fernway"),
        &[],
        &demo.settings,
    );
    let n = tailor::held_back_unverified(&demo.view, &p.doc);
    assert!(n >= 1, "the demo has an unverified bullet: {n}");
    assert!(!doc_text(&p.doc).to_lowercase().contains("(verify)"));
}

// ---------------------------------------------------------------------------------------------
// Round 5 correction: gap bullets only for uncovered required keywords AND room on the page (or
// a lower-ranked bullet to replace); the plan says why in its log note.
// ---------------------------------------------------------------------------------------------

/// A page test whose finished page ends at the given share of the page.
struct EndsAt(f64);

impl tailor::PageFit for EndsAt {
    fn fits(&self, doc: &ResumeDoc) -> bool {
        estimate_lines(doc) <= tailor::PAGE_BUDGET
    }
    fn bottom(&self, _doc: &ResumeDoc) -> Option<f64> {
        Some(self.0)
    }
}

fn plan_fit(ws: &DemoWorkspace, t: &Target, fit: &dyn tailor::PageFit) -> TailorPlan {
    let aliases = AliasTable::with_skills(&ws.view.skills);
    plan_tailor_fit(
        &TailorInput {
            ws: &ws.view,
            target: t,
            versions: &[],
            settings: &ws.settings,
            aliases: &aliases,
        },
        fit,
    )
}

#[test]
fn gap_bullets_are_asked_for_only_with_room_or_a_lower_ranked_bullet_to_replace() {
    let ws = workspace();
    let t = target_for(&ws, "fernway");
    let aliases = AliasTable::with_skills(&ws.view.skills);
    // Room on the page: asked for, replacing nothing, and the note says so.
    let roomy = plan_fit(&ws, &t, &EndsAt(0.6));
    assert!(!roomy.gap_requests.is_empty());
    assert!(roomy.gap_requests.iter().all(|r| r.replaces.is_none()));
    let note = roomy.gap_note.clone().unwrap();
    assert!(note.contains("the page has room"), "{note}");
    // A full page: each request asked for names a bullet on the page that says none of the
    // posting's keywords, a different one each; the rest are not asked for, and said so.
    let full = plan_fit(&ws, &t, &EndsAt(0.97));
    let k: Vec<String> = full
        .coverage
        .covered
        .iter()
        .chain(&full.coverage.missing)
        .cloned()
        .collect();
    let mut seen: Vec<String> = Vec::new();
    for r in &full.gap_requests {
        let id = r
            .replaces
            .clone()
            .expect("a full page names what it replaces");
        let b = bullets(&full.doc)
            .into_iter()
            .find(|b| b.id == id)
            .expect("the replaced bullet is on the page");
        let text = norm(&plain(&b.text));
        assert!(
            !k.iter().any(|kw| covered(kw, &text, &aliases)),
            "{}",
            b.text
        );
        assert!(!seen.contains(&id));
        seen.push(id);
    }
    let note = full.gap_note.clone().unwrap();
    assert!(note.contains("the page is full"), "{note}");
    assert!(full.gap_requests.len() <= roomy.gap_requests.len());
    // Gap filling off: nothing asked for, and the note says why.
    let off = Settings {
        gap_fill: GapFill::Off,
        ..ws.settings.clone()
    };
    let p = plan(&ws.view, &t, &[], &off);
    assert!(p.gap_requests.is_empty());
    assert_eq!(
        p.gap_note.as_deref().map(String::as_str),
        Some("No gap bullets asked for: gap filling is off.")
    );
    // A reused version carries no note.
    let v = approved("v-fern", roomy.doc.clone(), &ws);
    let reused = plan(&ws.view, &t, &[v], &ws.settings);
    assert_eq!(reused.step, TailorStep::Reuse);
    assert_eq!(reused.gap_note, None);
}

fn entry(note: &str, texts: &[(&str, &str)]) -> ResumeEntry {
    ResumeEntry {
        note_id: note.into(),
        heading: note.into(),
        bullets: texts
            .iter()
            .map(|(id, text)| ResumeBullet {
                id: (*id).into(),
                text: (*text).into(),
                note_id: note.into(),
                bank_id: None,
            })
            .collect(),
        ..ResumeEntry::default()
    }
}

fn request(kw: &str, note: &str) -> GapRequest {
    GapRequest {
        keyword: kw.into(),
        note_id: note.into(),
        facts: vec!["A fictional fact.".into()],
        replaces: None,
    }
}

#[test]
fn on_a_full_page_a_gap_bullet_needs_a_lower_ranked_bullet_to_replace() {
    let aliases = AliasTable::default();
    let k: Vec<String> = vec!["Rust".into(), "Kafka".into(), "Terraform".into()];
    let full = FillReport {
        bottom_pct: Some(96),
        ..FillReport::default()
    };
    // Every bullet names a posting keyword: nothing is asked for, and the note says why.
    let doc = ResumeDoc {
        experience: vec![entry(
            "harbour",
            &[
                ("b1", "Moved dispatch to **Rust** workers."),
                ("b2", "Fed carriers through **Kafka** in under a minute."),
            ],
        )],
        ..ResumeDoc::default()
    };
    let (asked, note) = tailor::room_for_gaps(
        vec![request("Terraform", "harbour")],
        &k,
        &doc,
        &full,
        &aliases,
    );
    assert!(asked.is_empty());
    assert_eq!(
        note,
        "No gap bullet asked for (Terraform): required and uncovered, but the page is full and every bullet on it names a posting keyword."
    );
    // Bullets that name none: each gap bullet would replace one (its own entry first, then
    // from the bottom up), never the same one twice.
    let mut doc2 = doc.clone();
    doc2.experience[0]
        .bullets
        .push(entry("harbour", &[("b3", "Mentored two interns.")]).bullets[0].clone());
    doc2.projects.push(entry(
        "tidewatch",
        &[
            ("p1", "Ran a small tide service."),
            ("p2", "Kept it cheap."),
        ],
    ));
    let (asked, note) = tailor::room_for_gaps(
        vec![request("Terraform", "harbour"), request("Kafka", "other")],
        &k,
        &doc2,
        &full,
        &aliases,
    );
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].replaces.as_deref(), Some("b3"));
    assert_eq!(asked[1].replaces.as_deref(), Some("p2"));
    assert!(
        note.contains("each replaces a bullet that names no posting keyword"),
        "{note}"
    );
    // Room on the page: asked for as they are.
    let roomy = FillReport {
        bottom_pct: Some(70),
        ..FillReport::default()
    };
    let (asked, note) = tailor::room_for_gaps(
        vec![request("Terraform", "harbour")],
        &k,
        &doc,
        &roomy,
        &aliases,
    );
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].replaces, None);
    assert!(note.ends_with("the page has room."), "{note}");
    // Nothing uncovered: nothing asked for.
    let (asked, note) = tailor::room_for_gaps(Vec::new(), &k, &doc, &roomy, &aliases);
    assert!(asked.is_empty() && note.starts_with("No gap bullets asked for"));
    // Unmeasured: room unless something was left off for want of it.
    assert!(tailor::page_has_room(&FillReport::default()));
    assert!(!tailor::page_has_room(&FillReport {
        did_not_fit: 2,
        ..FillReport::default()
    }));
}

#[test]
fn a_gap_bullet_takes_the_place_of_the_bullet_its_request_names() {
    let ws = workspace();
    let aliases = AliasTable::with_skills(&ws.view.skills);
    let p = TailorPlan {
        step: TailorStep::Assemble,
        doc: ResumeDoc {
            projects: vec![entry(
                "side-project",
                &[
                    ("keep", "Built the tide alerts."),
                    ("old", "Mentored two interns."),
                ],
            )],
            ..ResumeDoc::default()
        },
        gap_requests: vec![GapRequest {
            replaces: Some("old".into()),
            ..request("Terraform", "side-project")
        }],
        ..TailorPlan::default()
    };
    let out = apply_gap_bullets(
        p,
        vec![GapBullet {
            id: "gap-1".into(),
            keyword: "Terraform".into(),
            note_id: "side-project".into(),
            text: "Kept the harbour service in one **Terraform** module.".into(),
        }],
        &ws.view,
        &aliases,
    );
    let ids: Vec<&str> = out.doc.projects[0]
        .bullets
        .iter()
        .map(|b| b.id.as_str())
        .collect();
    assert_eq!(ids, vec!["keep", "gap-1"]);
    assert_eq!(out.step, TailorStep::GapFill);
}

// ---------------------------------------------------------------------------------------------
// Round 7 correction: a saved gap bullet is reused for the same keyword, without AI.
// ---------------------------------------------------------------------------------------------

/// The first application's gap bullet, approved and harvested: the bank it leaves behind, the
/// keyword and the bank id of the saved bullet.
fn after_one_gap_bullet(ws: &DemoWorkspace) -> (WorkspaceView, String, String) {
    let t = target_for(ws, "fernway");
    let aliases = AliasTable::with_skills(&ws.view.skills);
    let p = plan(&ws.view, &t, &[], &ws.settings);
    let r = p.gap_requests[0].clone();
    let good = GapBullet {
        id: "gap-1".into(),
        keyword: r.keyword.clone(),
        note_id: r.note_id.clone(),
        text: format!(
            "Ran the shared **{}** footprint for 40 services, with budgets and tagging that cut idle spend by a third.",
            r.keyword
        ),
    };
    let out = apply_gap_bullets(p, vec![good], &ws.view, &aliases);
    let mut v = approved("v-gap", out.doc.clone(), ws);
    v.covered = out.coverage.covered.clone();
    let (bank, added) = harvest(&ws.view.bank, &v);
    let saved = bank
        .bullets
        .iter()
        .find(|b| added.contains(&b.id) && b.text.contains("footprint for 40 services"))
        .expect("the gap bullet is saved")
        .id
        .clone();
    let mut view = ws.view.clone();
    view.bank = bank;
    (view, r.keyword, saved)
}

fn has_bullet(doc: &ResumeDoc, bank_id: &str) -> bool {
    bullets(doc)
        .iter()
        .any(|b| b.bank_id.as_deref() == Some(bank_id))
}

fn bullet_count(doc: &ResumeDoc) -> usize {
    bullets(doc).len()
}

/// The second application with the same keyword asks no gap bullet for it: the saved one is
/// on the page (here assembly ranks it in; below, with `Fill the page` off, the reuse step adds
/// a saved bullet the core left out), the page stays one page, and the log says so.
#[test]
fn a_saved_bullet_answers_the_same_keyword_on_the_next_application() {
    let ws = workspace();
    let (view, kw, saved) = after_one_gap_bullet(&ws);
    let t = target_for(&ws, "fernway");
    let p = plan(&view, &t, &[], &ws.settings);
    assert!(
        !p.gap_requests.iter().any(|r| r.keyword == kw),
        "{:?}",
        p.gap_requests
    );
    assert!(has_bullet(&p.doc, &saved));
    assert!(estimate_lines(&p.doc) <= tailor::PAGE_BUDGET);

    // `Fill the page` off: the core leaves the Kubernetes bullet out; it is saved in the bank
    // and its entry has room, so it goes in instead of a gap bullet.
    let mut st = ws.settings.clone();
    st.assembly.fill_page = false;
    let p = plan(&view, &t, &[], &st);
    let note = p.gap_note.clone().unwrap();
    assert!(
        note.contains("Reused a saved bullet for Kubernetes; no AI."),
        "{note}"
    );
    assert!(!p.gap_requests.iter().any(|r| r.keyword == "Kubernetes"));
    assert!(has_bullet(&p.doc, "bw-deploys"));
    assert!(p.coverage.covered.iter().any(|k| k == "Kubernetes"));
    assert!(estimate_lines(&p.doc) <= tailor::PAGE_BUDGET, "one page");
    let entry = p
        .doc
        .experience
        .iter()
        .find(|e| e.note_id == "brightwater")
        .unwrap();
    assert!(entry.bullets.len() <= usize::from(st.assembly.max_bullets_per_entry));
}

/// When the saved bullet does not fit (the page has no line for it and every bullet on the
/// entry names a posting keyword), the gap bullet is asked for as before.
#[test]
fn a_saved_bullet_that_does_not_fit_leaves_the_request() {
    let ws = workspace();
    let (view, _, _) = after_one_gap_bullet(&ws);
    let t = target_for(&ws, "fernway");
    let mut st = ws.settings.clone();
    st.assembly.fill_page = false;
    let roomy = plan(&view, &t, &[], &st);
    // A page that holds exactly what the core takes, and not one bullet more.
    let cap = bullet_count(&roomy.doc) - 1;
    let fit = move |d: &ResumeDoc| bullet_count(d) <= cap;
    let aliases = AliasTable::with_skills(&view.skills);
    let p = plan_tailor_fit(
        &TailorInput {
            ws: &view,
            target: &t,
            versions: &[],
            settings: &st,
            aliases: &aliases,
        },
        &fit,
    );
    assert!(bullet_count(&p.doc) <= cap);
    assert!(!has_bullet(&p.doc, "bw-deploys"));
    let note = p.gap_note.clone().unwrap();
    assert!(!note.contains("Reused a saved bullet"), "{note}");
    assert!(
        p.gap_requests.iter().any(|r| r.keyword == "Kubernetes") || note.contains("Kubernetes"),
        "asked as before (or said why not): {note}"
    );
}

/// Nothing unconfirmed is reused: a saved bullet its note holds as proposed stays out.
#[test]
fn an_unconfirmed_saved_bullet_is_never_reused() {
    let ws = workspace();
    let (mut view, _, _) = after_one_gap_bullet(&ws);
    let deploys = view
        .bank
        .bullets
        .iter()
        .find(|b| b.id == "bw-deploys")
        .unwrap()
        .text
        .clone();
    let note = view
        .notes
        .iter_mut()
        .find(|n| n.id == "brightwater")
        .unwrap();
    let key = norm(&plain(&deploys));
    let mut marked = 0;
    for b in note.bullets.iter_mut() {
        if norm(&plain(&b.text)) == key {
            b.confirmed = false;
            marked += 1;
        }
    }
    if marked == 0 {
        note.bullets.push(NoteBullet {
            id: "bw-deploys".into(),
            text: deploys.clone(),
            confirmed: false,
            ..NoteBullet::default()
        });
    }
    let t = target_for(&ws, "fernway");
    let mut st = ws.settings.clone();
    st.assembly.fill_page = false;
    let p = plan(&view, &t, &[], &st);
    assert!(!has_bullet(&p.doc, "bw-deploys"));
    assert!(
        !p.gap_note
            .clone()
            .unwrap()
            .contains("Reused a saved bullet for Kubernetes")
    );
}
