//! Round 5 integration: the RULES page's level words, aliases and topics reach the engine
//! through the host (`services::rules::install_engine_tables`): after `rules.set` a stored
//! posting is read again (its level), a user's alias is a posting keyword covered by the
//! user's skill, a user's topic is no longer offered as a skill; `rules.reset` puts the
//! built-in tables back.
//!
//! One test in its own binary: the engine's tables are the host process's.
//! Fictional data only; every host stays offline.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::Arc;
use std::time::Duration;

use core_support::*;

use nv_core::{
    AliasRule, LevelWord, Posting, RuleSet, RuleTable, Seniority, TableEdits, Timestamp,
};
use nv_host::BrowserChoice;
use nv_proto::*;

async fn host(dir: &std::path::Path) -> TestHost {
    start_host(
        dir,
        inject(
            BrowserChoice::Custom(MultiFake::new(greenhouse_like())),
            Arc::new(nv_feed::FakeFeed::default()),
            ScriptedAgent::new(|_| Box::pin(async { Vec::new() })),
        ),
    )
    .await
}

fn posting(now: Timestamp) -> Posting {
    let mut p = nv_core::demo::synthetic::postings(1, 0x5eed_0202, now, 256).remove(0);
    p.role = "Team Lead, Harbour Data".into();
    p.description = "About the role\nA maritime logistics team.\n\n\
        Requirements\n- 3+ years with Pg\n- Python\n"
        .into();
    p
}

async fn level(t: &TestHost, p: &Posting) -> Option<Seniority> {
    t.client
        .call::<methods::JobsGet>(JobKeyParams { key: p.key.clone() })
        .await
        .unwrap()
        .card
        .facts
        .seniority
}

/// Wait (up to 30 s) for the host's re-read of the stored postings to land.
async fn level_becomes(t: &TestHost, p: &Posting, want: Option<Seniority>) {
    for _ in 0..300 {
        if level(t, p).await == want {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the level stayed {:?}, wanted {want:?}", level(t, p).await);
}

fn keywords(d: &nv_core::JobDetail) -> Vec<String> {
    d.skills
        .must
        .iter()
        .chain(&d.skills.nice)
        .map(|m| m.name.clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn level_words_aliases_and_topics_reach_the_engine() {
    let dir = temp();
    let t = host(dir.path()).await;
    let now = Timestamp::now();
    let p = posting(now);
    {
        let store = t.host.ctx.store().unwrap();
        store.upsert_posting(&p).unwrap();
        let target = nv_core::facts::target_of(&p, now);
        let facts = nv_core::facts::derive(&p, &target);
        let hash = nv_core::facts::content_hash(&p);
        store
            .upsert_jobs(&[nv_store::JobWrite {
                posting: &p,
                facts: &facts,
                company_id: "fiction",
                content_hash: &hash,
                seen: now,
            }])
            .unwrap();
    }
    assert_eq!(
        level(&t, &p).await,
        Some(Seniority::Staff),
        "`lead` is staff"
    );
    let get = || async {
        t.client
            .call::<methods::JobsGet>(JobKeyParams { key: p.key.clone() })
            .await
            .unwrap()
    };
    assert!(!keywords(&get().await).iter().any(|k| k == "Pg"));

    let set = RuleSet {
        level_words: TableEdits {
            add: vec![LevelWord {
                word: "team lead".into(),
                level: Seniority::Senior,
            }],
            remove: vec![LevelWord {
                word: "lead".into(),
                level: Seniority::Staff,
            }],
        },
        aliases: TableEdits {
            add: vec![AliasRule {
                alias: "Pg".into(),
                skill: "PostgreSQL".into(),
            }],
            remove: vec![],
        },
        topics: TableEdits {
            add: vec!["Harbour Data".into()],
            remove: vec![],
        },
        ..RuleSet::default()
    };
    t.client
        .call::<methods::RulesSet>(RulesSetParams { rules: set })
        .await
        .unwrap();
    assert!(nv_core::tables::signature().is_some());
    // Level words: the stored posting is read again.
    level_becomes(&t, &p, Some(Seniority::Senior)).await;
    // Aliases: the posting's spelling is a keyword now.
    let kws = keywords(&get().await);
    assert!(kws.iter().any(|k| k == "Pg"), "{kws:?}");
    // Topics: a résumé skill spelled like the user's topic is not offered as a skill.
    let review = t
        .client
        .call::<methods::ImportReviewBatches>(ImportReviewParams {
            batches: vec![nv_core::ImportBatch {
                skills: vec![nv_core::FoundSkill {
                    name: "Harbour Data".into(),
                    category: None,
                    seen_in: vec!["résumé".into()],
                    ..nv_core::FoundSkill::default()
                }],
                ..nv_core::ImportBatch::default()
            }],
        })
        .await
        .unwrap();
    assert!(review.rows.is_empty(), "{:?}", review.rows);
    assert!(review.not_imported[0].why.contains("topic"));

    // Reset: the built-in tables again, and the posting read again.
    t.client
        .call::<methods::RulesReset>(RulesResetParams {
            tables: vec![RuleTable::LevelWords, RuleTable::Aliases, RuleTable::Topics],
        })
        .await
        .unwrap();
    assert!(nv_core::tables::signature().is_none());
    level_becomes(&t, &p, Some(Seniority::Staff)).await;
    t.shutdown().await;
}
