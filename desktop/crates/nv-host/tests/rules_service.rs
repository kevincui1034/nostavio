//! Round 5, area C: the rules as data (`nostavio-round5-build.md` §2.2, §3 C): `rules.get` shows
//! the built-in tables, the user's differences and the rules in force; a word the user adds is a
//! skill both to the résumé reader and in a posting, a built-in word the user removes leaves the
//! posting; a stop word is refused unless it is the user's own extra keyword; export then import
//! on a fresh store; reset per table and whole.
//!
//! Fictional data only; every host stays offline.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;
mod import_support;

use std::sync::Arc;

use core_support::*;
use import_support::*;
use nv_core::{
    ImportSource, JobFacts, Posting, RuleSet, RuleTable, ScanMode, ScanRules, TableEdits, Timestamp,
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

fn words(add: &[&str], remove: &[&str]) -> TableEdits<String> {
    TableEdits {
        add: add.iter().map(|s| s.to_string()).collect(),
        remove: remove.iter().map(|s| s.to_string()).collect(),
    }
}

/// One catalog posting asking for Kafka and phlebotomy.
fn posting(now: Timestamp) -> Posting {
    let mut p = nv_core::demo::synthetic::postings(1, 0x5eed_0101, now, 256).remove(0);
    p.description = "About the role\nYou will run the clinic's sample pipeline.\n\n\
        Requirements\n- 3+ years with Kafka\n- Phlebotomy certification\n- Python\n"
        .into();
    p
}

fn names(v: &nv_core::SkillsView) -> Vec<String> {
    v.must
        .iter()
        .chain(&v.nice)
        .map(|m| m.name.to_lowercase())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_users_word_becomes_a_skill_and_a_removed_one_leaves() {
    let dir = temp();
    let t = host(dir.path()).await;
    let now = Timestamp::now();
    let p = posting(now);
    {
        let store = t.host.ctx.store().unwrap();
        store.upsert_posting(&p).unwrap();
        let facts = JobFacts::default();
        store
            .upsert_jobs(&[nv_store::JobWrite {
                posting: &p,
                facts: &facts,
                company_id: "fiction",
                content_hash: "h",
                seen: now,
            }])
            .unwrap();
    }
    // The built-in tables, no differences, the rules in force the same.
    let view = t.client.call::<methods::RulesGet>(Empty {}).await.unwrap();
    assert_eq!(view.set, RuleSet::default());
    assert_eq!(view.effective, view.builtin);
    assert!(view.builtin.dependency_skills.len() > 100);
    assert!(!view.builtin.resume_headings.is_empty());
    let before = t
        .client
        .call::<methods::JobsGet>(JobKeyParams { key: p.key.clone() })
        .await
        .unwrap();
    let b = names(&before.skills);
    assert!(b.contains(&"kafka".to_string()), "{b:?}");
    assert!(!b.contains(&"phlebotomy".to_string()), "{b:?}");

    let set = RuleSet {
        skill_words: words(&["Phlebotomy"], &["Kafka"]),
        ..RuleSet::default()
    };
    let view = t
        .client
        .call::<methods::RulesSet>(RulesSetParams { rules: set.clone() })
        .await
        .unwrap();
    assert_eq!(view.set.skill_words, set.skill_words);
    assert!(view.effective.skill_words.iter().any(|w| w == "Phlebotomy"));
    assert!(!view.effective.skill_words.iter().any(|w| w == "Kafka"));
    let after = t
        .client
        .call::<methods::JobsGet>(JobKeyParams { key: p.key.clone() })
        .await
        .unwrap();
    let a = names(&after.skills);
    assert!(a.contains(&"phlebotomy".to_string()), "{a:?}");
    assert!(!a.contains(&"kafka".to_string()), "{a:?}");

    // The résumé reader takes the same words.
    let resume = dir.path().join("cv.txt");
    std::fs::write(
        &resume,
        "Robin Vale\nrobin@vale.example | 555-0142\n\nEXPERIENCE\n\
         Clinic Nurse, Harbour Clinic, Halifax, NS | Jan 2020 - Present\n\
         - Drew blood by phlebotomy for 40 patients a day\n- Streamed lab results through Kafka\n",
    )
    .unwrap();
    let batch = t
        .client
        .call::<methods::ImportRead>(ImportReadParams {
            source: ImportSource::Resume {
                file: "cv.txt".into(),
            },
            path: Some(resume.to_string_lossy().into_owned()),
            upload: None,
            columns: None,
        })
        .await
        .unwrap();
    let found: Vec<String> = batch.skills.iter().map(|s| s.name.to_lowercase()).collect();
    assert!(found.contains(&"phlebotomy".to_string()), "{found:?}");
    assert!(!found.contains(&"kafka".to_string()), "{found:?}");

    // A stop word is refused, unless the user made it their own extra keyword first.
    let e = t
        .client
        .call::<methods::RulesSet>(RulesSetParams {
            rules: RuleSet {
                skill_words: words(&["software"], &[]),
                ..RuleSet::default()
            },
        })
        .await
        .unwrap_err();
    assert!(
        message(&e).contains("never reads as a skill"),
        "{}",
        message(&e)
    );
    let mut settings = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    settings.match_rules.extra_keywords.push("Software".into());
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams { settings })
        .await
        .unwrap();
    t.client
        .call::<methods::RulesSet>(RulesSetParams {
            rules: RuleSet {
                skill_words: words(&["software"], &[]),
                ..RuleSet::default()
            },
        })
        .await
        .unwrap();
    // A control character or an over-long entry is refused.
    let e = t
        .client
        .call::<methods::RulesSet>(RulesSetParams {
            rules: RuleSet {
                topics: words(&["bad\u{7}word"], &[]),
                ..RuleSet::default()
            },
        })
        .await
        .unwrap_err();
    assert_eq!(remote(e).code, ErrorCode::BadRequest);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn export_import_on_a_fresh_store_and_reset() {
    let dir = temp();
    let t = host(dir.path()).await;
    let scan = ScanRules {
        mode: ScanMode::PickedFolders,
        folders: vec![dir.path().join("work").to_string_lossy().into_owned()],
        depth: 3,
        skip: vec!["archive".into()],
    };
    let set = RuleSet {
        skill_words: words(&["Phlebotomy"], &["Kafka"]),
        topics: words(&["maritime"], &[]),
        aliases: TableEdits {
            add: vec![nv_core::AliasRule {
                alias: "pg".into(),
                skill: "PostgreSQL".into(),
            }],
            remove: vec![],
        },
        scan: Some(scan.clone()),
        ..RuleSet::default()
    };
    t.client
        .call::<methods::RulesSet>(RulesSetParams { rules: set.clone() })
        .await
        .unwrap();
    // A set without scan rules keeps the stored ones.
    let view = t
        .client
        .call::<methods::RulesSet>(RulesSetParams {
            rules: RuleSet {
                scan: None,
                ..set.clone()
            },
        })
        .await
        .unwrap();
    assert_eq!(view.set.scan, Some(scan.clone()));
    let file = t
        .client
        .call::<methods::RulesExport>(Empty {})
        .await
        .unwrap();
    assert!(file.file_name.starts_with("nostavio-rules-") && file.file_name.ends_with(".json"));
    assert_eq!(file.mime, "application/json");
    let doc: serde_json::Value = serde_json::from_slice(&file.data.0).unwrap();
    assert_eq!(doc["version"], 1);
    t.shutdown().await;

    // A fresh store takes the file whole.
    let dir2 = temp();
    let t2 = host(dir2.path()).await;
    let view = t2
        .client
        .call::<methods::RulesImport>(RulesImportParams {
            data: file.data.clone(),
        })
        .await
        .unwrap();
    assert_eq!(view.set, set);
    assert_eq!(view.effective.scan, scan);
    // Not a rules file: a sentence.
    let e = t2
        .client
        .call::<methods::RulesImport>(RulesImportParams {
            data: Bytes(b"{\"hello\": 1}".to_vec()),
        })
        .await
        .unwrap_err();
    assert!(message(&e).contains("not a rules file"));
    // Reset one table, then the rest.
    let view = t2
        .client
        .call::<methods::RulesReset>(RulesResetParams {
            tables: vec![RuleTable::SkillWords],
        })
        .await
        .unwrap();
    assert!(view.set.skill_words.is_empty());
    assert!(!view.set.topics.is_empty() && view.set.scan.is_some());
    let view = t2
        .client
        .call::<methods::RulesReset>(RulesResetParams { tables: vec![] })
        .await
        .unwrap();
    assert_eq!(view.set, RuleSet::default());
    assert_eq!(view.effective, view.builtin);
    t2.shutdown().await;
}
