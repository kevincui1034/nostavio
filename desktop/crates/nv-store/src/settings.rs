//! Settings (single row) and the key-value table. Implemented.

use nv_core::{Settings, Timestamp};
use rusqlite::OptionalExtension;

use crate::util::{ms, to_json};
use crate::{Result, Store};

impl Store {
    /// The stored settings, or the defaults when none were saved.
    pub fn get_settings(&self) -> Result<Settings> {
        Ok(self
            .doc("SELECT json FROM settings WHERE id = 1", [])?
            .unwrap_or_default())
    }

    pub fn set_settings(&self, settings: &Settings, now: Timestamp) -> Result<()> {
        self.exec(
            "INSERT INTO settings (id, json, updated_ms) VALUES (1, ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET json = excluded.json, updated_ms = excluded.updated_ms",
            (to_json(settings)?, ms(now)),
        )?;
        Ok(())
    }

    pub fn kv_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT value FROM kv WHERE key = ?1")?
            .query_row([key], |r| r.get(0))
            .optional()?)
    }

    pub fn kv_set(&self, key: &str, value: &str) -> Result<()> {
        self.exec(
            "INSERT INTO kv (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            (key, value),
        )?;
        Ok(())
    }

    pub fn kv_delete(&self, key: &str) -> Result<()> {
        self.exec("DELETE FROM kv WHERE key = ?1", [key])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::SkillMatching;

    #[test]
    fn settings_default_then_round_trip() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.get_settings().unwrap(), Settings::default());
        let set = Settings {
            skill_matching: SkillMatching::AllPostingKeywords,
            reuse_slack: 3,
            ..Settings::default()
        };
        s.set_settings(&set, Timestamp::from_unix(10)).unwrap();
        s.set_settings(&set, Timestamp::from_unix(20)).unwrap();
        assert_eq!(s.get_settings().unwrap(), set);
    }

    #[test]
    fn kv() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.kv_get("a").unwrap(), None);
        s.kv_set("a", "1").unwrap();
        s.kv_set("a", "2").unwrap();
        assert_eq!(s.kv_get("a").unwrap().as_deref(), Some("2"));
        s.kv_delete("a").unwrap();
        assert_eq!(s.kv_get("a").unwrap(), None);
    }

    #[test]
    fn resume_imports_round_trip_newest_first() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.resume_imports().unwrap().is_empty());
        assert!(s.workspace_view().unwrap().resume_imports.is_empty());
        let r = nv_core::ResumeImport {
            file_name: "sample_resume.pdf".into(),
            imported_at: Timestamp::from_unix(1_800_000_000),
            notes_added: 3,
            bullets_added: 11,
        };
        let later = nv_core::ResumeImport {
            file_name: "sample_resume_v2.pdf".into(),
            imported_at: Timestamp::from_unix(1_800_000_600),
            notes_added: 0,
            bullets_added: 2,
        };
        s.add_resume_import(&r).unwrap();
        s.add_resume_import(&later).unwrap();
        assert_eq!(s.resume_imports().unwrap(), vec![later.clone(), r.clone()]);
        assert_eq!(
            s.workspace_view().unwrap().resume_imports,
            vec![later, r],
            "every import is kept"
        );
    }
}
