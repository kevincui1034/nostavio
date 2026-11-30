//! Migration 8's data step (round 4, `nostavio-port-fixes.md` §2.2). Runs after
//! `0008_bank_history.sql`, inside the same transaction, on the raw JSON (never through the
//! typed repositories, which follow the current types and may change again):
//!
//! * every note bullet gets `confirmed` and `origin`. The origin is the note's source: an
//!   imported note's bullets come from the last imported résumé file (`Resume { file }`), a
//!   repository note's from its repository (`Repo { source_id }`, the first `repo_sources` row
//!   that feeds it), a described note's from the user. Every bullet is confirmed except a
//!   repository note's unverified ones: before round 4 those were the scan's proposals (each
//!   sync replaced them), so they stay proposed;
//! * every permit and citizenship fact `{ country, holds }` becomes `{ country, answer }`
//!   (`holds: true` is `yes`, `false` is `no`);
//! * the kv `resume_import` row becomes the first `resume_imports` row, with the notes the
//!   résumé left in the bank (source `import`) and their bullets as its counts, and the kv key
//!   is deleted.
//!
//! A value already in the new shape is left as it is, so the step is safe to run twice.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::util::{from_json, to_json};
use crate::workspace::RESUME_IMPORT_KEY;
use crate::{Result, Store};

/// The keys of `ApplicationProfile` that hold `CountryFact` lists.
const COUNTRY_FACT_KEYS: [&str; 3] = ["workPermit", "residencePermit", "citizenship"];

pub(crate) fn migrate_8(s: &Store) -> Result<()> {
    let last_import: Option<Value> = s
        .kv_get(RESUME_IMPORT_KEY)?
        .map(|j| from_json::<Value>(&j))
        .transpose()?;
    let file = last_import
        .as_ref()
        .and_then(|v| v.get("fileName"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    // note id -> the repository that feeds it.
    let mut repo_of: BTreeMap<String, String> = BTreeMap::new();
    {
        let mut stmt = s
            .conn
            .prepare("SELECT id, note_id FROM repo_sources ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, note) = row?;
            repo_of.entry(note).or_insert(id);
        }
    }

    // Notes: bullets gain `confirmed` and `origin`.
    let notes: Vec<(String, String)> = {
        let mut stmt = s.conn.prepare("SELECT id, json FROM notes ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.collect::<std::result::Result<_, _>>()?
    };
    let (mut imported_notes, mut imported_bullets) = (0u32, 0u32);
    for (id, text) in notes {
        let mut note: Value = from_json(&text)?;
        let kind = note
            .pointer("/source/kind")
            .and_then(Value::as_str)
            .unwrap_or("manual")
            .to_string();
        let repo_note = kind == "github" || kind == "local";
        let origin = match kind.as_str() {
            "import" => json!({ "kind": "resume", "file": file }),
            _ if repo_note => json!({
                "kind": "repo",
                "sourceId": repo_of.get(&id).cloned().unwrap_or_default(),
            }),
            _ => json!({ "kind": "user" }),
        };
        let mut count = 0u32;
        if let Some(bullets) = note.get_mut("bullets").and_then(Value::as_array_mut) {
            for b in bullets.iter_mut().filter_map(Value::as_object_mut) {
                count += 1;
                let verified = b.get("verified").and_then(Value::as_bool).unwrap_or(false);
                b.entry("confirmed")
                    .or_insert(Value::Bool(!(repo_note && !verified)));
                b.entry("origin").or_insert_with(|| origin.clone());
            }
        }
        if kind == "import" {
            imported_notes += 1;
            imported_bullets += count;
        }
        s.exec(
            "UPDATE notes SET json = ?1 WHERE id = ?2",
            (to_json(&note)?, &id),
        )?;
    }

    // The profile: permit answers.
    let profile: Option<String> = {
        let mut stmt = s.conn.prepare("SELECT json FROM profile WHERE id = 1")?;
        let mut rows = stmt.query([])?;
        match rows.next()? {
            Some(r) => Some(r.get(0)?),
            None => None,
        }
    };
    if let Some(text) = profile {
        let mut p: Value = from_json(&text)?;
        for key in COUNTRY_FACT_KEYS {
            if let Some(list) = p.get_mut(key).and_then(Value::as_array_mut) {
                for f in list.iter_mut().filter_map(Value::as_object_mut) {
                    permit_answer(f);
                }
            }
        }
        s.exec("UPDATE profile SET json = ?1 WHERE id = 1", [to_json(&p)?])?;
    }

    // The last import becomes the first row of the history.
    if let Some(mut import) = last_import {
        let at_ms = import
            .get("importedAt")
            .cloned()
            .and_then(|v| serde_json::from_value::<nv_core::Timestamp>(v).ok())
            .map(|t| t.unix_millis())
            .unwrap_or(0);
        if let Some(o) = import.as_object_mut() {
            o.entry("notesAdded").or_insert(json!(imported_notes));
            o.entry("bulletsAdded").or_insert(json!(imported_bullets));
        }
        s.exec(
            "INSERT INTO resume_imports (imported_ms, json) VALUES (?1, ?2)",
            (at_ms, to_json(&import)?),
        )?;
        s.kv_delete(RESUME_IMPORT_KEY)?;
    }
    Ok(())
}

/// `{ country, holds }` -> `{ country, answer }`; a fact with `answer` already is kept.
fn permit_answer(f: &mut Map<String, Value>) {
    let holds = f.remove("holds");
    if f.contains_key("answer") {
        return;
    }
    let yes = holds.and_then(|h| h.as_bool()).unwrap_or(false);
    f.insert("answer".into(), json!(if yes { "yes" } else { "no" }));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::{DB_FILE, MIGRATIONS, SCHEMA_VERSION};
    use nv_core::{BulletOrigin, PermitAnswer, ResumeImport, Timestamp};
    use rusqlite::Connection;

    /// A version-7 database (every round-3 install) with fictional rows in the old shapes.
    fn version_7(path: &std::path::Path) {
        let conn = Connection::open(path).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        for (_, sql) in &MIGRATIONS[..7] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 7).unwrap();
        let note = |id: &str, kind: &str, bullets: Value| {
            json!({
                "id": id, "name": id, "kind": "project", "role": "", "dates": "", "link": "",
                "summary": "", "skills": [], "tech": [], "domains": [],
                "bullets": bullets,
                "source": { "kind": kind, "ref": "fictional", "lastSynced": null },
            })
        };
        let rows = [
            note(
                "alder-works",
                "import",
                json!([
                    { "id": "aw-1", "text": "Shipped a fictional thing.", "verified": true },
                    { "id": "aw-2", "text": "Cut a fictional cost (verify)", "verified": false },
                ]),
            ),
            note(
                "brindle-cli",
                "github",
                json!([
                    { "id": "bc-1", "text": "Kept one.", "verified": true },
                    { "id": "bc-2", "text": "Proposed one.", "verified": false },
                ]),
            ),
            note(
                "copper-notes",
                "manual",
                json!([{ "id": "cn-1", "text": "Wrote it myself.", "verified": true }]),
            ),
        ];
        for (i, n) in rows.iter().enumerate() {
            conn.execute(
                "INSERT INTO notes (id, kind, position, json, updated_ms) VALUES (?1, 'project', ?2, ?3, 1)",
                rusqlite::params![n["id"].as_str().unwrap(), i as i64, n.to_string()],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO repo_sources (id, note_id, json) VALUES ('repo-brindle', 'brindle-cli', '{}')",
            [],
        )
        .unwrap();
        let profile = json!({
            "workPermit": [
                { "country": "United States", "holds": true },
                { "country": "Canada", "holds": false },
            ],
            "citizenship": [{ "country": "United States", "holds": true }],
            "salary": "fictional",
        });
        conn.execute(
            "INSERT INTO profile (id, json, updated_ms) VALUES (1, ?1, 1)",
            [profile.to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO kv (key, value) VALUES ('resume_import', ?1)",
            [
                json!({ "fileName": "sample_cv.pdf", "importedAt": "2026-11-01T09:00:00Z" })
                    .to_string(),
            ],
        )
        .unwrap();
    }

    #[test]
    fn a_version_7_database_keeps_its_bank_in_the_round_4_shapes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DB_FILE);
        version_7(&path);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        // Round 5 moved the schema to 9; a version-7 file still passes through round 4's step.
        const { assert!(SCHEMA_VERSION >= 8) };
        assert!(store.integrity_ok().unwrap());

        let aw = store.note("alder-works").unwrap().unwrap();
        let resume = BulletOrigin::Resume {
            file: "sample_cv.pdf".into(),
        };
        assert!(aw.bullets.iter().all(|b| b.confirmed && b.origin == resume));
        assert!(!aw.bullets[1].verified, "the (verify) marker is kept");

        let bc = store.note("brindle-cli").unwrap().unwrap();
        let repo = BulletOrigin::Repo {
            source_id: "repo-brindle".into(),
        };
        assert!(bc.bullets.iter().all(|b| b.origin == repo));
        assert!(bc.bullets[0].confirmed);
        assert!(
            !bc.bullets[1].confirmed,
            "a repository's unverified bullet was a proposal and stays one"
        );

        let cn = store.note("copper-notes").unwrap().unwrap();
        assert!(cn.bullets[0].confirmed);
        assert_eq!(cn.bullets[0].origin, BulletOrigin::User);

        let p = store.profile().unwrap();
        assert_eq!(p.work_permit[0].answer, PermitAnswer::Yes);
        assert_eq!(p.work_permit[1].answer, PermitAnswer::No);
        assert_eq!(p.citizenship[0].answer, PermitAnswer::Yes);
        assert_eq!(p.salary, "fictional", "everything else is untouched");
        let raw: String = store
            .conn
            .query_row("SELECT json FROM profile WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert!(!raw.contains("holds"), "{raw}");

        assert_eq!(
            store.resume_imports().unwrap(),
            vec![ResumeImport {
                file_name: "sample_cv.pdf".into(),
                imported_at: Timestamp::parse("2026-11-01T09:00:00Z").unwrap(),
                notes_added: 1,
                bullets_added: 2,
            }]
        );
        assert_eq!(store.kv_get(RESUME_IMPORT_KEY).unwrap(), None);
        drop(store);

        // Reopening at version 8 changes nothing.
        let again = Store::open(&path).unwrap();
        assert_eq!(again.resume_imports().unwrap().len(), 1);
        assert_eq!(again.note("brindle-cli").unwrap().unwrap(), bc);
    }

    #[test]
    fn the_step_is_idempotent_on_new_shapes() {
        let store = Store::open_in_memory().unwrap();
        let mut f = Map::new();
        f.insert("country".into(), json!("Canada"));
        f.insert("answer".into(), json!("notApplicable"));
        permit_answer(&mut f);
        assert_eq!(f["answer"], "notApplicable");
        // A fresh database has nothing to move.
        migrate_8(&store).unwrap();
        assert!(store.resume_imports().unwrap().is_empty());
    }
}
