//! Crash recovery belongs to desktop startup, never to a window or IPC request.

use mosu_ai::{AiStore, StoreError};
use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;

// Do not lock SQLite's own database, WAL or SHM files. Closing the last handle
// releases the OS lock even on a crash. Keep this sidecar at a stable path.
fn lock_file(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_added_extension("session.lock"))
}

/// Acquire before creating/retrying a turn and hold through its final DB update.
/// Multiple conversations can run together, including in separate instances.
pub(crate) struct ActiveTurn {
    _lock: File,
}

impl ActiveTurn {
    pub(crate) fn acquire(path: &Path) -> io::Result<Self> {
        let file = lock_file(path)?;
        file.lock_shared()?;
        Ok(Self { _lock: file })
    }
}

pub(crate) fn recover_at_startup(path: &Path) -> Result<usize, StoreError> {
    if !path.try_exists()? {
        return Ok(0);
    }
    let file = lock_file(path)?;
    match file.try_lock() {
        Ok(()) => AiStore::open(path)?.recover_interrupted(),
        // Another instance is running a turn or already handling recovery.
        Err(TryLockError::WouldBlock) => Ok(0),
        Err(TryLockError::Error(err)) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests;
