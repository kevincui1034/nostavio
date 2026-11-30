//! The data folder: `%LOCALAPPDATA%\Nostavio\` (`nostavio.db`, `host.json`, `host.lock`,
//! `versions\`, `uploads\`, `templates\`, `repos\`, `runs\`, `chrome-profile\`, `logs\`).
//! Overridable with `--data-dir`.

use std::path::{Path, PathBuf};

use anyhow::Context as _;

/// The default data folder.
pub fn default_data_dir() -> anyhow::Result<PathBuf> {
    let base = directories::BaseDirs::new().context("no home folder for this user")?;
    Ok(base.data_local_dir().join("Nostavio"))
}

/// Folders inside the data folder.
#[derive(Debug, Clone)]
pub struct DataDir {
    pub root: PathBuf,
}

impl DataDir {
    /// Create the folder tree if missing.
    pub fn create(root: PathBuf) -> anyhow::Result<DataDir> {
        let d = DataDir { root };
        for sub in [d.versions(), d.uploads(), d.templates(), d.runs(), d.logs()] {
            std::fs::create_dir_all(&sub).with_context(|| format!("creating {}", sub.display()))?;
        }
        Ok(d)
    }

    pub fn db(&self) -> PathBuf {
        self.root.join(nv_store::DB_FILE)
    }

    /// Port and local token for the window (`nv_proto::LocalEndpoint`).
    pub fn endpoint(&self) -> PathBuf {
        self.root.join(nv_proto::LOCAL_ENDPOINT_FILE)
    }

    /// Single-instance lock file.
    pub fn lock(&self) -> PathBuf {
        self.root.join("host.lock")
    }

    /// Rendered résumé versions (`versions/<id>.pdf`, reusable across applications).
    pub fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }

    /// The files one application uploads (`uploads/<application id>/`): its résumé copy (with
    /// the per-application keyword overlay, if any) under a readable name, and its cover letter.
    pub fn uploads(&self) -> PathBuf {
        self.root.join("uploads")
    }

    /// The folder of one application's upload files.
    pub fn uploads_for(&self, application_id: &str) -> PathBuf {
        self.uploads().join(safe_component(application_id))
    }

    /// Rebuilt résumé templates (`templates/<id>.typ`); `jake` is built in.
    pub fn templates(&self) -> PathBuf {
        self.root.join("templates")
    }

    /// Clones of connected repositories given as URLs (`repos/<id>`).
    pub fn repos(&self) -> PathBuf {
        self.root.join("repos")
    }

    /// One folder per Claude Code run (the only folder a run may touch).
    pub fn runs(&self) -> PathBuf {
        self.root.join("runs")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn chrome_profile(&self) -> PathBuf {
        nv_browser::profile_dir(&self.root)
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    /// `path` relative to the data folder, with forward slashes (stored in rows), or `None` when
    /// it is outside.
    pub fn relative(&self, path: &Path) -> Option<String> {
        path.strip_prefix(&self.root)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
    }
}

/// A file or folder name made only of `[A-Za-z0-9._-]` (ids are UUID-like already; this keeps
/// a hostile id from walking out of the folder).
pub fn safe_component(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = out.trim_matches('.');
    if trimmed.is_empty() {
        "_".to_string()
    } else {
        trimmed.to_string()
    }
}
