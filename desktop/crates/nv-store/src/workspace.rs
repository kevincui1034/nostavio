//! The user's material: identity, profile, voice, notes, the bank, skills, the answer library,
//! résumé versions and connected repositories.

use std::collections::BTreeMap;

use nv_core::{
    ApplicationProfile, Bank, BankBullet, CoverPoint, Identity, LibraryAnswer, ProjectNote,
    RepoSource, ResumeImport, ResumeVersion, Skill, Theme, Timestamp, Voice, WorkspaceView,
};

use crate::util::{enum_str, from_json, ms, not_found, to_json};
use crate::{Durability, Result, Store};

/// `kv` key of the last résumé import before schema 8 (round 4). Migration 8 moves it into the
/// `resume_imports` table and deletes it; nothing writes it any more.
pub const RESUME_IMPORT_KEY: &str = "resume_import";

impl Store {
    // ------------------------------------------------------------ identity, profile, voice

    pub fn identity(&self) -> Result<Identity> {
        Ok(self
            .doc("SELECT json FROM identity WHERE id = 1", [])?
            .unwrap_or_default())
    }

    pub fn set_identity(&self, identity: &Identity, now: Timestamp) -> Result<()> {
        self.exec(
            "INSERT INTO identity (id, json, updated_ms) VALUES (1, ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET json = excluded.json, updated_ms = excluded.updated_ms",
            (to_json(identity)?, ms(now)),
        )?;
        Ok(())
    }

    pub fn profile(&self) -> Result<ApplicationProfile> {
        Ok(self
            .doc("SELECT json FROM profile WHERE id = 1", [])?
            .unwrap_or_default())
    }

    pub fn set_profile(&self, profile: &ApplicationProfile, now: Timestamp) -> Result<()> {
        self.exec(
            "INSERT INTO profile (id, json, updated_ms) VALUES (1, ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET json = excluded.json, updated_ms = excluded.updated_ms",
            (to_json(profile)?, ms(now)),
        )?;
        Ok(())
    }

    pub fn voice(&self) -> Result<Voice> {
        Ok(self
            .doc("SELECT voice_json FROM profile WHERE id = 1", [])?
            .unwrap_or_default())
    }

    pub fn set_voice(&self, voice: &Voice, now: Timestamp) -> Result<()> {
        self.exec(
            "INSERT INTO profile (id, json, voice_json, updated_ms) VALUES (1, '{}', ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET voice_json = excluded.voice_json, updated_ms = excluded.updated_ms",
            (to_json(voice)?, ms(now)),
        )?;
        Ok(())
    }

    // ------------------------------------------------------------ notes

    /// Jobs first in their stored order, then projects.
    pub fn notes(&self) -> Result<Vec<ProjectNote>> {
        self.docs(
            "SELECT json FROM notes ORDER BY CASE kind WHEN 'job' THEN 0 ELSE 1 END, position, id",
            [],
        )
    }

    pub fn note(&self, id: &str) -> Result<Option<ProjectNote>> {
        self.doc("SELECT json FROM notes WHERE id = ?1", [id])
    }

    /// Insert or replace a note (keeps its position when it exists, else appends).
    pub fn upsert_note(&self, note: &ProjectNote, now: Timestamp) -> Result<()> {
        self.exec(
            "INSERT INTO notes (id, kind, position, json, updated_ms)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position), -1) + 1 FROM notes), ?3, ?4)
             ON CONFLICT (id) DO UPDATE SET kind = excluded.kind, json = excluded.json,
                 updated_ms = excluded.updated_ms",
            (&note.id, enum_str(&note.kind), to_json(note)?, ms(now)),
        )?;
        Ok(())
    }

    /// Remove a note and its bank bullets, take it out of every theme's project list, and
    /// detach its repository source (the source stays, with `note_id = ""`). One transaction.
    /// Versions built on the note are not touched: call `mark_versions_stale`. `NotFound` when
    /// absent.
    pub fn remove_note(&self, id: &str) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            if s.exec("DELETE FROM notes WHERE id = ?1", [id])? == 0 {
                return Err(not_found("note", id));
            }
            s.exec("DELETE FROM bank_bullets WHERE note_id = ?1", [id])?;
            let themes: Vec<(String, String)> = {
                let mut stmt = s.conn.prepare_cached(
                    "SELECT t.id, t.json FROM themes t
                     WHERE EXISTS (SELECT 1 FROM json_each(t.json, '$.projects') WHERE value = ?1)",
                )?;
                let rows = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<std::result::Result<_, _>>()?
            };
            for (theme_id, json) in themes {
                let mut theme: Theme = from_json(&json)?;
                theme.projects.retain(|p| p != id);
                s.exec(
                    "UPDATE themes SET json = ?2 WHERE id = ?1",
                    (&theme_id, to_json(&theme)?),
                )?;
            }
            let repos: Vec<RepoSource> =
                s.docs("SELECT json FROM repo_sources WHERE note_id = ?1", [id])?;
            for mut repo in repos {
                repo.note_id = String::new();
                s.upsert_repo(&repo)?;
            }
            Ok(())
        })
    }

    // ------------------------------------------------------------ bank

    /// Themes (with their skills map), bullets and cover points, in stored order.
    pub fn bank(&self) -> Result<Bank> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT json, skills_json FROM themes ORDER BY position, id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut themes: Vec<Theme> = Vec::new();
        let mut skills: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
        for row in rows {
            let (theme_json, skills_json) = row?;
            let theme: Theme = from_json(&theme_json)?;
            let map: BTreeMap<String, Vec<String>> = from_json(&skills_json)?;
            if !map.is_empty() {
                skills.insert(theme.id.clone(), map);
            }
            themes.push(theme);
        }
        let bullets: Vec<BankBullet> =
            self.docs("SELECT json FROM bank_bullets ORDER BY position, id", [])?;
        let cover: Vec<CoverPoint> =
            self.docs("SELECT json FROM cover_points ORDER BY position, id", [])?;
        Ok(Bank {
            themes,
            bullets,
            cover,
            skills,
        })
    }

    /// Replace the whole bank (themes, bullets, cover points, theme skills) in one transaction.
    /// Skills keyed by a theme id that is not in `bank.themes` have no row to live on and are
    /// dropped.
    pub fn set_bank(&self, bank: &Bank) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            s.exec("DELETE FROM themes", [])?;
            s.exec("DELETE FROM bank_bullets", [])?;
            s.exec("DELETE FROM cover_points", [])?;
            for (i, t) in bank.themes.iter().enumerate() {
                let skills = bank.skills.get(&t.id).cloned().unwrap_or_default();
                s.exec(
                    "INSERT INTO themes (id, position, json, skills_json) VALUES (?1, ?2, ?3, ?4)",
                    (&t.id, i as i64, to_json(t)?, to_json(&skills)?),
                )?;
            }
            for (i, b) in bank.bullets.iter().enumerate() {
                s.exec(
                    "INSERT INTO bank_bullets (id, note_id, position, json) VALUES (?1, ?2, ?3, ?4)",
                    (&b.id, &b.project, i as i64, to_json(b)?),
                )?;
            }
            for (i, c) in bank.cover.iter().enumerate() {
                s.exec(
                    "INSERT INTO cover_points (id, position, json) VALUES (?1, ?2, ?3)",
                    (&c.id, i as i64, to_json(c)?),
                )?;
            }
            Ok(())
        })
    }

    /// Insert (at the end) or replace a bank bullet in place.
    pub fn upsert_bank_bullet(&self, bullet: &BankBullet) -> Result<()> {
        self.exec(
            "INSERT INTO bank_bullets (id, note_id, position, json)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position), -1) + 1 FROM bank_bullets), ?3)
             ON CONFLICT (id) DO UPDATE SET note_id = excluded.note_id, json = excluded.json",
            (&bullet.id, &bullet.project, to_json(bullet)?),
        )?;
        Ok(())
    }

    /// Remove one bank bullet. `NotFound` when absent.
    pub fn remove_bank_bullet(&self, id: &str) -> Result<()> {
        if self.exec("DELETE FROM bank_bullets WHERE id = ?1", [id])? == 0 {
            return Err(not_found("bank bullet", id));
        }
        Ok(())
    }

    /// Insert (at the end) or replace a cover-letter point in place.
    pub fn upsert_cover_point(&self, point: &CoverPoint) -> Result<()> {
        self.exec(
            "INSERT INTO cover_points (id, position, json)
             VALUES (?1, (SELECT COALESCE(MAX(position), -1) + 1 FROM cover_points), ?2)
             ON CONFLICT (id) DO UPDATE SET json = excluded.json",
            (&point.id, to_json(point)?),
        )?;
        Ok(())
    }

    /// `NotFound` when absent.
    pub fn remove_cover_point(&self, id: &str) -> Result<()> {
        if self.exec("DELETE FROM cover_points WHERE id = ?1", [id])? == 0 {
            return Err(not_found("cover point", id));
        }
        Ok(())
    }

    // ------------------------------------------------------------ skills

    /// All skills, confirmed first, then by name, then by id.
    pub fn skills(&self) -> Result<Vec<Skill>> {
        self.docs(
            "SELECT json FROM skills ORDER BY confirmed DESC, name COLLATE NOCASE, id",
            [],
        )
    }

    pub fn skill(&self, id: &str) -> Result<Option<Skill>> {
        self.doc("SELECT json FROM skills WHERE id = ?1", [id])
    }

    pub fn upsert_skill(&self, skill: &Skill) -> Result<()> {
        self.exec(
            "INSERT INTO skills (id, name, category, confirmed, json) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, category = excluded.category,
                 confirmed = excluded.confirmed, json = excluded.json",
            (
                &skill.id,
                &skill.name,
                enum_str(&skill.category),
                skill.confirmed,
                to_json(skill)?,
            ),
        )?;
        Ok(())
    }

    /// `NotFound` when absent.
    pub fn remove_skill(&self, id: &str) -> Result<()> {
        if self.exec("DELETE FROM skills WHERE id = ?1", [id])? == 0 {
            return Err(not_found("skill", id));
        }
        Ok(())
    }

    /// Set `confirmed`; returns the updated skill. `NotFound` when absent.
    pub fn set_skill_confirmed(&self, id: &str, confirmed: bool) -> Result<Skill> {
        self.atomic(Durability::Normal, |s| {
            let mut skill = s.skill(id)?.ok_or_else(|| not_found("skill", id))?;
            if skill.confirmed != confirmed {
                skill.confirmed = confirmed;
                s.upsert_skill(&skill)?;
            }
            Ok(skill)
        })
    }

    // ------------------------------------------------------------ answer library

    /// By normalized question, then id.
    pub fn library(&self) -> Result<Vec<LibraryAnswer>> {
        self.docs("SELECT json FROM answers ORDER BY question_norm, id", [])
    }

    pub fn answer(&self, id: &str) -> Result<Option<LibraryAnswer>> {
        self.doc("SELECT json FROM answers WHERE id = ?1", [id])
    }

    /// Library answers whose normalized question is exactly `question_norm`, by id.
    pub fn answers_for(&self, question_norm: &str) -> Result<Vec<LibraryAnswer>> {
        self.docs(
            "SELECT json FROM answers WHERE question_norm = ?1 ORDER BY id",
            [question_norm],
        )
    }

    pub fn upsert_answer(&self, answer: &LibraryAnswer) -> Result<()> {
        self.exec(
            "INSERT INTO answers (id, question_norm, json) VALUES (?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET question_norm = excluded.question_norm, json = excluded.json",
            (&answer.id, &answer.question_norm, to_json(answer)?),
        )?;
        Ok(())
    }

    /// `NotFound` when absent.
    pub fn remove_answer(&self, id: &str) -> Result<()> {
        if self.exec("DELETE FROM answers WHERE id = ?1", [id])? == 0 {
            return Err(not_found("answer", id));
        }
        Ok(())
    }

    /// Everything the engine reads, in one value (one read snapshot).
    pub fn workspace_view(&self) -> Result<WorkspaceView> {
        self.read_snapshot(|s| {
            Ok(WorkspaceView {
                identity: s.identity()?,
                profile: s.profile()?,
                voice: s.voice()?,
                notes: s.notes()?,
                bank: s.bank()?,
                skills: s.skills()?,
                library: s.library()?,
                resume_imports: s.resume_imports()?,
            })
        })
    }

    // ------------------------------------------------------------ résumé import

    /// Every résumé import (table `resume_imports`, round 4), newest first; empty before the
    /// first.
    pub fn resume_imports(&self) -> Result<Vec<ResumeImport>> {
        self.docs(
            "SELECT json FROM resume_imports ORDER BY imported_ms DESC, id DESC",
            [],
        )
    }

    /// Record one more résumé import. The history only grows: nothing is replaced.
    pub fn add_resume_import(&self, import: &ResumeImport) -> Result<()> {
        self.exec(
            "INSERT INTO resume_imports (imported_ms, json) VALUES (?1, ?2)",
            (ms(import.imported_at), to_json(import)?),
        )?;
        Ok(())
    }

    // ------------------------------------------------------------ résumé versions

    /// Newest first.
    pub fn versions(&self) -> Result<Vec<ResumeVersion>> {
        self.docs("SELECT json FROM versions ORDER BY created_ms DESC, id", [])
    }

    pub fn version(&self, id: &str) -> Result<Option<ResumeVersion>> {
        self.doc("SELECT json FROM versions WHERE id = ?1", [id])
    }

    pub fn upsert_version(&self, v: &ResumeVersion) -> Result<()> {
        self.exec(
            "INSERT INTO versions (id, created_ms, approved_ms, stale, template, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (id) DO UPDATE SET approved_ms = excluded.approved_ms,
                 stale = excluded.stale, template = excluded.template, json = excluded.json",
            (
                &v.id,
                ms(v.created),
                v.approved_at.map(ms),
                v.stale,
                &v.template,
                to_json(v)?,
            ),
        )?;
        Ok(())
    }

    /// Set `approved_at`; returns the version. `NotFound` when absent. A version that is
    /// already approved keeps its first approval time.
    pub fn approve_version(&self, id: &str, at: Timestamp) -> Result<ResumeVersion> {
        self.atomic(Durability::Normal, |s| {
            let mut v = s.version(id)?.ok_or_else(|| not_found("version", id))?;
            if v.approved_at.is_none() {
                v.approved_at = Some(at);
                s.upsert_version(&v)?;
            }
            Ok(v)
        })
    }

    /// Mark versions built on any of these notes stale (`nv_core::mark_stale`). Returns the ids
    /// of every version built on them (newest first), including any that were already stale,
    /// so the call is idempotent. One transaction.
    pub fn mark_versions_stale(&self, changed_note_ids: &[String]) -> Result<Vec<String>> {
        if changed_note_ids.is_empty() {
            return Ok(Vec::new());
        }
        self.atomic(Durability::Normal, |s| {
            let before = s.versions()?;
            let mut after = before.clone();
            nv_core::mark_stale(&mut after, changed_note_ids);
            let mut ids = Vec::new();
            for (old, new) in before.iter().zip(after.iter()) {
                let built_on = new
                    .note_ids()
                    .any(|n| changed_note_ids.iter().any(|c| c == n));
                if !built_on {
                    continue;
                }
                if old.stale != new.stale {
                    s.upsert_version(new)?;
                }
                ids.push(new.id.clone());
            }
            Ok(ids)
        })
    }

    // ------------------------------------------------------------ repositories

    pub fn repos(&self) -> Result<Vec<RepoSource>> {
        self.docs("SELECT json FROM repo_sources ORDER BY id", [])
    }

    pub fn repo(&self, id: &str) -> Result<Option<RepoSource>> {
        self.doc("SELECT json FROM repo_sources WHERE id = ?1", [id])
    }

    pub fn upsert_repo(&self, repo: &RepoSource) -> Result<()> {
        self.exec(
            "INSERT INTO repo_sources (id, note_id, json) VALUES (?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET note_id = excluded.note_id, json = excluded.json",
            (&repo.id, &repo.note_id, to_json(repo)?),
        )?;
        Ok(())
    }

    /// Remove a repository source (its note stays). `NotFound` when absent.
    pub fn remove_repo(&self, id: &str) -> Result<()> {
        if self.exec("DELETE FROM repo_sources WHERE id = ?1", [id])? == 0 {
            return Err(not_found("repository", id));
        }
        Ok(())
    }
}
