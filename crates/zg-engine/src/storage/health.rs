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
pub(crate) const TEMP_FILE_NAME: &str = "health.json.tmp";
/// A day is short enough to notice bit rot and long enough to remove the probe
/// from the common no-op path.
const MAX_AGE_SECONDS: u64 = 24 * 60 * 60;
/// Bump when the verification contract changes (which collections are opened,
/// which failure shapes trigger a rebuild).
const CONTRACT: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TrustRecord {
    version: u32,
    schema_sha256: String,
    tree_bytes: u64,
    tree_fingerprint: String,
    engine: String,
    verified_at: u64,
}

fn record_path(index_dir: &Path) -> PathBuf {
    index_dir.join(FILE_NAME)
}

fn schema_sha256(index_dir: &Path) -> std::io::Result<String> {
    fs::read(index_dir.join("schema.json")).map(|bytes| sha256_hex(&bytes))
}

/// Fingerprint immutable native data files by relative path, size, and each
/// file's mtime. RocksDB rotates LOG/MANIFEST/OPTIONS and its WAL is transient,
/// so those files are deliberately excluded. Any traversal/metadata error
/// fails closed instead of recording a partial view of storage.
fn tree_fingerprint(index_dir: &Path) -> std::io::Result<(u64, String)> {
    fn walk(root: &Path, dir: &Path, files: &mut Vec<(PathBuf, u64, u64)>) -> std::io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name == FILE_NAME || name == TEMP_FILE_NAME)
            {
                continue;
            }
            let metadata = fs::symlink_metadata(&path)?;
            if metadata.is_dir() {
                walk(root, &path, files)?;
            } else if metadata.is_file() {
                let data = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| matches!(extension, "ipc" | "sst"));
                if !data {
                    continue;
                }
                let modified = metadata
                    .modified()?
                    .duration_since(UNIX_EPOCH)
                    .map_err(std::io::Error::other)?;
                let modified_nanos = u64::try_from(modified.as_nanos()).unwrap_or(u64::MAX);
                let relative = path.strip_prefix(root).map_err(std::io::Error::other)?;
                files.push((relative.to_path_buf(), metadata.len(), modified_nanos));
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    walk(index_dir, index_dir, &mut files)?;
    files.sort_by(|left, right| left.0.cmp(&right.0));
    let mut bytes = 0_u64;
    let mut fingerprint = Vec::new();
    for (path, size, modified_nanos) in files {
        let path = path.to_string_lossy();
        fingerprint.extend_from_slice(path.as_bytes());
        fingerprint.push(0);
        fingerprint.extend_from_slice(&size.to_le_bytes());
        fingerprint.extend_from_slice(&modified_nanos.to_le_bytes());
        bytes = bytes.saturating_add(size);
    }
    Ok((bytes, sha256_hex(&fingerprint)))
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
    let schema_sha256 = schema_sha256(index_dir).map_err(|error| {
        EngineError::storage_failure(format!("read schema for storage trust record: {error}"))
    })?;
    let (tree_bytes, tree_fingerprint) = tree_fingerprint(index_dir).map_err(|error| {
        EngineError::storage_failure(format!("fingerprint storage trust state: {error}"))
    })?;
    let record = TrustRecord {
        version: CONTRACT,
        schema_sha256,
        tree_bytes,
        tree_fingerprint,
        engine: env!("CARGO_PKG_VERSION").to_owned(),
        verified_at: now_seconds(),
    };
    let bytes = serde_json::to_vec(&record)
        .map_err(|error| EngineError::internal(format!("encode storage trust record: {error}")))?;
    let temporary = index_dir.join(TEMP_FILE_NAME);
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
    let Ok(schema_sha256) = schema_sha256(index_dir) else {
        return false;
    };
    let Ok((tree_bytes, tree_fingerprint)) = tree_fingerprint(index_dir) else {
        return false;
    };
    record.schema_sha256 == schema_sha256
        && record.tree_bytes == tree_bytes
        && record.tree_fingerprint == tree_fingerprint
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
    fn older_verification_contract_is_untrusted() {
        let (_directory, index) = fixture();
        write(&index).expect("write record");
        let mut record = read(&index).expect("record");
        record.version = CONTRACT - 1;
        fs::write(
            record_path(&index),
            serde_json::to_vec(&record).expect("encode old record"),
        )
        .expect("write old record");
        assert!(!trusted(&index));
    }

    #[test]
    fn same_size_data_file_rename_invalidates_the_record() {
        let (_directory, index) = fixture();
        write(&index).expect("write record");
        fs::rename(
            index.join("fragments/scalar.0.ipc"),
            index.join("fragments/scalar.1.ipc"),
        )
        .expect("rename native file");
        assert!(!trusted(&index));
    }

    #[test]
    fn missing_schema_fails_closed() {
        let (_directory, index) = fixture();
        write(&index).expect("write record");
        fs::remove_file(index.join("schema.json")).expect("remove schema");
        assert!(!trusted(&index));
        assert!(write(&index).is_err());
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
