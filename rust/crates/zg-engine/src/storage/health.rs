//! Trust record for an already verified index.
//!
//! `verify_storage` opens every native collection, which is the expensive probe
//! that keeps a damaged index from bricking `--index` (see `service.rs`). The
//! probe is only needed when the stored index cannot be trusted, so this module
//! records the state that was verified and lets the next pass skip the probe
//! while the state is unchanged, the previous shutdown was clean, and the record
//! is recent.
//!
//! The record is not a replacement for verification: it is invalidated before
//! the first write of a session (a crash therefore leaves no record), written
//! only after a successful verify, and refreshed by a time backstop so silent
//! corruption cannot hide forever.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{EngineError, EngineResult, utils::sha256_hex};

pub(crate) const FILE_NAME: &str = "health.json";
/// A day is short enough to notice bit rot and long enough to remove the probe
/// from the common no-op path.
const MAX_AGE_SECONDS: u64 = 24 * 60 * 60;
/// Bump when the verification contract changes (which collections are opened,
/// which failure shapes trigger a rebuild).
const CONTRACT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TrustRecord {
    version: u32,
    schema_sha256: String,
    tree_bytes: u64,
    tree_mtime_nanos: u64,
    engine: String,
    verified_at: u64,
}

impl TrustRecord {
    pub(crate) fn verified_at(&self) -> u64 {
        self.verified_at
    }
}

fn record_path(index_dir: &Path) -> PathBuf {
    index_dir.join(FILE_NAME)
}

fn schema_sha256(index_dir: &Path) -> String {
    match fs::read(index_dir.join("schema.json")) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(_) => "missing".to_owned(),
    }
}

/// Size and newest mtime over the index tree, excluding the record itself.
/// A truncated or replaced native file changes this without any write going
/// through the engine, which is what makes it a useful invalidation signal.
fn tree_stat(index_dir: &Path) -> (u64, u64) {
    fn walk(dir: &Path, bytes: &mut u64, newest: &mut u64) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name().is_some_and(|name| name == FILE_NAME) {
                continue;
            }
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.is_dir() {
                walk(&path, bytes, newest);
            } else if metadata.is_file() {
                // RocksDB rotates LOG/MANIFEST/OPTIONS on every open and the WAL
                // is transient, so only immutable data files describe integrity.
                let data = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| matches!(extension, "ipc" | "sst"));
                if !data {
                    continue;
                }
                *bytes = bytes.saturating_add(metadata.len());
                if let Ok(modified) = metadata.modified()
                    && let Ok(since) = modified.duration_since(UNIX_EPOCH)
                {
                    let nanos = u64::try_from(since.as_nanos()).unwrap_or(u64::MAX);
                    *newest = (*newest).max(nanos);
                }
            }
        }
    }
    let mut bytes = 0;
    let mut newest = 0;
    walk(index_dir, &mut bytes, &mut newest);
    (bytes, newest)
}

pub(crate) fn read(index_dir: &Path) -> Option<TrustRecord> {
    let bytes = fs::read(record_path(index_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn remove(index_dir: &Path) -> std::io::Result<()> {
    match fs::remove_file(record_path(index_dir)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Writes a record for the current index state. The caller must have verified
/// the storage that this fingerprint describes.
pub(crate) fn write(index_dir: &Path) -> EngineResult<()> {
    let (tree_bytes, tree_mtime_nanos) = tree_stat(index_dir);
    let record = TrustRecord {
        version: CONTRACT,
        schema_sha256: schema_sha256(index_dir),
        tree_bytes,
        tree_mtime_nanos,
        engine: env!("CARGO_PKG_VERSION").to_owned(),
        verified_at: now_seconds(),
    };
    let bytes = serde_json::to_vec(&record)
        .map_err(|error| EngineError::internal(format!("encode storage trust record: {error}")))?;
    let temporary = index_dir.join(format!("{FILE_NAME}.tmp"));
    fs::write(&temporary, bytes).map_err(|error| {
        EngineError::storage_failure(format!("write storage trust record: {error}"))
    })?;
    fs::rename(&temporary, record_path(index_dir)).map_err(|error| {
        EngineError::storage_failure(format!("publish storage trust record: {error}"))
    })
}

/// True when the stored index matches a record that was verified recently.
/// Any doubt (missing/unparseable record, changed fingerprint, clock beyond the
/// backstop) returns false so the caller runs the real probe.
pub(crate) fn trusted(index_dir: &Path) -> bool {
    let Some(record) = read(index_dir) else {
        return false;
    };
    if record.version != CONTRACT || record.engine != env!("CARGO_PKG_VERSION") {
        return false;
    }
    let now = now_seconds();
    // Reject both an expired record and one stamped in the future (a clock
    // change must not extend trust indefinitely).
    if record.verified_at > now.saturating_add(60)
        || now.saturating_sub(record.verified_at) > MAX_AGE_SECONDS
    {
        return false;
    }
    let (tree_bytes, tree_mtime_nanos) = tree_stat(index_dir);
    let schema_ok = record.schema_sha256 == schema_sha256(index_dir);
    let bytes_ok = record.tree_bytes == tree_bytes;
    let mtime_ok = record.tree_mtime_nanos == tree_mtime_nanos;
    schema_ok && bytes_ok && mtime_ok
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("fixture");
        let index = directory.path().join("index");
        fs::create_dir_all(index.join("fragments")).expect("index");
        fs::write(index.join("schema.json"), b"{\"v\":1}").expect("schema");
        fs::write(index.join("fragments/scalar.0.ipc"), b"0123456789").expect("native");
        let manifest = directory.path().join("manifest.json");
        fs::write(&manifest, b"{\"generation\":\"a\"}").expect("manifest");
        (directory, index)
    }

    #[test]
    fn a_fresh_record_is_trusted_until_the_state_changes() {
        let (_directory, index) = fixture();
        let _ = index.parent();
        assert!(!trusted(&index));
        write(&index).expect("write record");
        assert!(trusted(&index));
        // Any native change invalidates it, even without an engine write.
        fs::write(index.join("fragments/scalar.0.ipc"), b"0123").expect("truncate");
        assert!(!trusted(&index));
        // A new record accepts the new state.
        write(&index).expect("rewrite record");
        assert!(trusted(&index));
    }

    #[test]
    fn removing_an_absent_record_is_not_an_error() {
        let (_directory, index) = fixture();
        remove(&index).expect("absent");
        write(&index).expect("write");
        remove(&index).expect("present");
        assert!(read(&index).is_none());
    }

    #[test]
    fn a_record_older_than_the_backstop_is_not_trusted() {
        let (_directory, index) = fixture();
        write(&index).expect("write record");
        let mut record = read(&index).expect("record");
        record.verified_at = now_seconds().saturating_sub(MAX_AGE_SECONDS + 1);
        fs::write(
            record_path(&index),
            serde_json::to_vec(&record).expect("encode"),
        )
        .expect("rewrite");
        assert!(!trusted(&index));
    }
}
