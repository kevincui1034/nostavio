//! nv-import: "Bring your work in" (`nostavio-round5-build.md` §1, §3 A and B;
//! `nostavio-import-simplify.md` §2).
//!
//! Every reader is plain code: bytes or a folder in, an [`ImportBatch`] out. No reader touches
//! the network (except [`github`], which is its whole job) or the bank; nothing a reader finds
//! is used until the user confirms it in the review (the host, area C). Readers never guess:
//! what they cannot place goes to `ImportBatch::not_imported` or `ReaderReport::unplaced`. Each
//! takes the rules in force (`nv_core::EffectiveRules`) and the [`Limits`].
//!
//! | Module | What | Owner |
//! |---|---|---|
//! | [`resume`] | a résumé's text: sections by heading words, entries by date ranges, bullets, skills lines, the contact block, a self-score | A |
//! | [`linkedin`] | the "Get a copy of your data" zip's CSV files | A |
//! | [`applications`] | a tracker's CSV or XLSX, column guessing with a caller override | A |
//! | [`notes`] | a notes folder: layout detection, the `resume-tailor` workspace first | A |
//! | [`projects`] | the project finder (markers, two levels, skipping dependency and build folders) and each project's fact card | B |
//! | [`github`] | a user's repositories through the public API (polite, cached, rate-limit aware), private ones through the PC's signed-in `gh` | B |
//! | [`deps`] | the dependency-to-skill and marker-to-skill tables (several hundred entries) | B |
//!
//! Round 5 foundation: every signature is final; every reader returns [`ImportError::NotBuilt`]
//! and every built-in table is empty until its owner lands.

pub mod applications;
pub mod deps;
pub mod github;
pub mod linkedin;
pub mod notes;
pub mod projects;
pub mod resume;

// Area A's shared parts: dates, a résumé file's text, tables (CSV, XLSX, Markdown), text
// helpers, the strict zip reader.
pub mod dates;
pub mod extract;
pub mod table;
pub mod text;
mod zip;

pub use nv_core::ImportBatch;

/// Why a reader gave no batch. Messages are sentences the window can show; they never quote
/// the file's contents.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// The reader is not built yet (round 5 foundation; names the reader).
    #[error("The {0} reader is not built yet.")]
    NotBuilt(&'static str),
    /// Over one of the [`Limits`] (names which).
    #[error("That is too large to read ({0}).")]
    TooLarge(&'static str),
    /// Not a file this reader reads (a scanned image, an unknown format).
    #[error("That is not a file we can read: {0}")]
    Unsupported(String),
    /// Readable in principle, but broken or empty.
    #[error("That file could not be read: {0}")]
    Unreadable(String),
    /// Refused for safety (a path leaving the zip, a link loop, a formula).
    #[error("That was refused: {0}")]
    Refused(String),
    /// A folder or file that is not there.
    #[error("That is not on this PC: {0}")]
    NotFound(String),
    /// GitHub's public API limit; try again after `retry_after_secs`, when known.
    #[error("GitHub asked us to wait before reading more.")]
    RateLimited { retry_after_secs: Option<u64> },
    /// The network or the GitHub API failed.
    #[error("GitHub could not be reached: {0}")]
    Network(String),
    #[error("Reading failed: {0}")]
    Io(#[from] std::io::Error),
    /// Security round (H3): the host's sandbox stopped the reading (a time or memory limit, the
    /// child process ended); the sentence is the host's, shown as it is.
    #[error("{0}")]
    Stopped(String),
}

/// How much a reader may take in. The same for every reader; the host passes the defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest file read whole (a résumé, a zip, a tracker, one notes file).
    pub max_file_bytes: u64,
    /// The most entries a zip may list.
    pub max_zip_entries: u32,
    /// The most a zip may expand to, all entries together.
    pub max_zip_expanded_bytes: u64,
    /// The most files one scan (the project finder, one project's fact card, a notes folder)
    /// looks at before it stops and says so.
    pub max_scan_files: u32,
}

/// Why a scan was asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopWhy {
    /// The user pressed `Stop`.
    Asked,
    /// The scan ran for as long as it may.
    TimeLimit,
}

/// A request to stop a scan that is running on another thread (the project finder). The scan
/// looks at it between folders and between projects, returns what it has so far and says what
/// it left out; a scan nobody stops never sees it set. Cheap to clone: every clone is the same
/// request.
#[derive(Debug, Clone, Default)]
pub struct Stop(std::sync::Arc<std::sync::atomic::AtomicU8>);

impl Stop {
    pub fn new() -> Stop {
        Stop::default()
    }

    /// Ask the scan to stop. The first reason given is kept.
    pub fn request(&self, why: StopWhy) {
        let code = match why {
            StopWhy::Asked => 1,
            StopWhy::TimeLimit => 2,
        };
        let _ = self.0.compare_exchange(
            0,
            code,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        );
    }

    /// Whether `other` is this same request (a clone of it).
    pub fn same(&self, other: &Stop) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }

    /// Why the scan should stop, or `None` to go on.
    pub fn why(&self) -> Option<StopWhy> {
        match self.0.load(std::sync::atomic::Ordering::SeqCst) {
            0 => None,
            1 => Some(StopWhy::Asked),
            _ => Some(StopWhy::TimeLimit),
        }
    }
}

impl StopWhy {
    /// `stopped when you pressed Stop` / `stopped at the time limit`.
    pub fn words(self) -> &'static str {
        match self {
            StopWhy::Asked => "stopped when you pressed Stop",
            StopWhy::TimeLimit => "stopped at the time limit",
        }
    }
}

impl Limits {
    pub const DEFAULT_MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
    pub const DEFAULT_MAX_ZIP_ENTRIES: u32 = 500;
    pub const DEFAULT_MAX_ZIP_EXPANDED_BYTES: u64 = 100 * 1024 * 1024;
    pub const DEFAULT_MAX_SCAN_FILES: u32 = 100_000;
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_file_bytes: Limits::DEFAULT_MAX_FILE_BYTES,
            max_zip_entries: Limits::DEFAULT_MAX_ZIP_ENTRIES,
            max_zip_expanded_bytes: Limits::DEFAULT_MAX_ZIP_EXPANDED_BYTES,
            max_scan_files: Limits::DEFAULT_MAX_SCAN_FILES,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::EffectiveRules;

    #[test]
    fn limits_default() {
        let l = Limits::default();
        assert_eq!(l.max_file_bytes, 20 * 1024 * 1024);
        assert_eq!(l.max_zip_entries, 500);
        assert!(l.max_zip_expanded_bytes > l.max_file_bytes);
        assert!(l.max_scan_files > 0);
    }

    /// Round 5: every reader is built (area A's tests are in their modules and in `tests/`,
    /// area B's in `tests/projects_*.rs` and `tests/github_*.rs`); `NotBuilt` stays for readers
    /// added later.
    #[test]
    fn not_built_names_the_reader() {
        assert!(
            ImportError::NotBuilt("resume")
                .to_string()
                .contains("resume")
        );
        let rules = EffectiveRules::default();
        let batch = projects::read(&[], &rules, None, &Limits::default());
        assert!(batch.is_ok_and(|b| b.entries.is_empty()));
    }
}
