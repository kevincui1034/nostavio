//! Single instance: an exclusive lock on `host.lock` in the data folder, held for the process
//! lifetime. A second host on the same data folder exits at once.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum InstanceError {
    #[error("another nostavio-host is already running on this data folder")]
    AlreadyRunning,
    #[error("cannot open the lock file: {0}")]
    Io(#[from] std::io::Error),
}

/// Held while the host runs; dropping it releases the lock.
#[derive(Debug)]
pub struct InstanceGuard {
    _file: File,
}

pub fn acquire(lock_path: &Path) -> Result<InstanceGuard, InstanceError> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)?;
    match file.try_lock() {
        Ok(()) => Ok(InstanceGuard { _file: file }),
        Err(TryLockError::WouldBlock) => Err(InstanceError::AlreadyRunning),
        Err(TryLockError::Error(e)) => Err(InstanceError::Io(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_guard_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("host.lock");
        let g = acquire(&p).unwrap();
        assert!(matches!(acquire(&p), Err(InstanceError::AlreadyRunning)));
        drop(g);
        acquire(&p).unwrap();
    }
}
