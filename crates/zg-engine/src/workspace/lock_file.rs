//! Low-level file lock handles and nonblocking lock acquisition.

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    path::Path,
};

use crate::{
    EngineError,
    domain::WorkspaceLayout,
    utils::{directory_exists, reject_symlink},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LockMode {
    Shared,
    Exclusive,
    /// A rebuild writer. Writer intent is held **exclusively** for the whole
    /// pass so other writers (incremental, maintain, drop, a second rebuild)
    /// queue on intent, but the workspace/read-cache barrier is held only
    /// outside the staging phase and released while the new generation is
    /// built in the staged directory. Readers are then admitted against the
    /// previously published generation (see `try_acquire_workspace_read`),
    /// and the barrier is re-acquired before publication swaps directories.
    Rebuild,
}

#[derive(Debug)]
pub(crate) struct LockGuard {
    // Release the cache barrier before allowing new workspace readers.
    pub(super) _read_cache: Option<File>,
    // Closing the file releases the lock. Keep its path in place so every
    // process continues to lock the same file. Optional so a rebuild writer
    // can release the workspace barrier during staging while keeping intent.
    pub(super) _file: Option<File>,
    // Keep writer intent until both residency and the workspace lock are released.
    pub(super) _intent: Option<File>,
}

impl LockGuard {
    /// Release the read-cache and workspace barriers, keeping writer intent.
    ///
    /// Release order mirrors guard drop order (cache barrier first). Used by
    /// a rebuild writer once its staged build has been prepared: readers may
    /// then be admitted against the previously published generation, while
    /// other writers still queue on the exclusively held intent lock. The
    /// barrier is re-acquired before publication via
    /// [`LockWait::acquire_publish_barrier`].
    pub(crate) fn release_workspace_barrier(&mut self) {
        drop(self._read_cache.take());
        drop(self._file.take());
    }
}

pub(crate) fn try_acquire_file_lock(
    lock_path: &Path,
    mode: LockMode,
    operation: &str,
) -> Result<LockGuard, EngineError> {
    let file = open_lock_file(lock_path, operation)?;
    let result = match mode {
        LockMode::Shared => file.try_lock_shared(),
        LockMode::Exclusive | LockMode::Rebuild => file.try_lock(),
    };
    result.map_err(|error| match error {
        TryLockError::WouldBlock => EngineError::resource_busy(format!(
            "lock is busy: lock={} operation={operation}",
            lock_path.display(),
        )),
        TryLockError::Error(error) => EngineError::from_io(
            format!(
                "acquire file lock {} operation={operation}",
                lock_path.display()
            ),
            &error,
        ),
    })?;
    Ok(LockGuard {
        _file: Some(file),
        _read_cache: None,
        _intent: None,
    })
}

pub(crate) fn try_lock_handle(file: &File, mode: LockMode) -> Result<bool, EngineError> {
    match match mode {
        LockMode::Shared => file.try_lock_shared(),
        LockMode::Exclusive | LockMode::Rebuild => file.try_lock(),
    } {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(EngineError::from_io("acquire file lock", &error)),
    }
}

pub(crate) fn open_lock_file(lock_path: &Path, operation: &str) -> Result<File, EngineError> {
    for path in [Some(lock_path), lock_path.parent()].into_iter().flatten() {
        reject_symlink(path)?;
    }
    let parent = lock_path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| {
        EngineError::from_io(
            format!(
                "create lock directory {} operation={operation}",
                parent.display()
            ),
            &error,
        )
    })?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.mode(0o600);
    }
    options.open(lock_path).map_err(|error| {
        EngineError::from_io(
            format!(
                "open lock file {} operation={operation}",
                lock_path.display()
            ),
            &error,
        )
    })
}

/// Probe without creating paths that may have been removed with the workspace.
pub(crate) fn can_retain_read_cache(layout: &WorkspaceLayout) -> bool {
    if !directory_exists(layout.storage_dir()).is_ok_and(|exists| exists)
        || reject_symlink(layout.locks_dir()).is_err()
        || reject_symlink(layout.workspace_lock_path()).is_err()
    {
        return false;
    }
    let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .open(layout.workspace_lock_path())
    else {
        return false;
    };
    file.try_lock_shared().is_ok()
}
