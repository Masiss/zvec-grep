//! Metadata-only freshness proof for the query path.
//!
//! The `Wait` refresh policy used to answer "did the tree change?" by opening
//! the native storage read-only, deserializing every stored file record, walking
//! the tree and diffing — on every query. The decision it reached compares
//! exactly three facts per file: relative path, size and modified time
//! (`snapshot_matches`, with `detailed = false`). This module proves the same
//! statement cheaper: at publish time the pass records a digest of those three
//! facts for the whole discovered tree, and a query recomputes the digest from a
//! stat-only walk. Equal digest, same conclusion as the full check.
//!
//! Anything short of an exact match — no sidecar, a different generation,
//! changed scan rules, a walk that fails — falls back to the original full
//! check, so the probe can only skip work, never change an answer. The
//! guarantee is deliberately the metadata-level one the query path already
//! had; the content-hash proof remains where it belongs, in the indexing
//! pass's clean-scan fast path.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use zg_host_native::{DiscoveredFile, ScanRequest, WorkspaceScannerPort};

use super::pipeline::{host_root, task_control};
use crate::{
    domain::{Workspace, WorkspaceLayout},
    utils::sha256_hex,
};

const SIDECAR_VERSION: u32 = 1;
const SIDECAR_FILE: &str = "freshness.json";

/// What one published generation knows about the tree it indexed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct FreshnessSidecar {
    version: u32,
    storage_generation: Option<String>,
    updated_time: u64,
    scan_fingerprint: String,
    file_count: usize,
    digest: String,
}

/// The digest and count of one discovered tree, or `None` when the walk fails.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TreeDigest {
    pub(super) file_count: usize,
    pub(super) digest: String,
}

/// A stat-only walk of the workspace tree, reduced to the same three facts per
/// file the diff compares. Discovery applies the workspace scan rules, so the
/// set is the one classification would see.
pub(super) async fn capture(
    scanner: &NativeScannerPort,
    workspace: &Workspace,
    signal: Option<CancellationToken>,
) -> Option<TreeDigest> {
    let root = host_root(workspace).ok()?;
    let snapshot = scanner
        .discover(
            &ScanRequest {
                roots: vec![root],
                scope_paths: Vec::new(),
            },
            &task_control(signal),
        )
        .await
        .ok()?;
    Some(digest_of_slice(&snapshot.files))
}

/// The scanner surface this module needs, matching `NativeScanner`'s port.
pub(super) type NativeScannerPort = dyn WorkspaceScannerPort;

/// `(path, size, modified_epoch_ms)` for every discovered file, canonical order.
#[cfg(test)]
fn digest_of(files: Vec<DiscoveredFile>) -> TreeDigest {
    digest_of_slice(&files)
}

/// Slice form so a caller that already discovered the tree (the indexing
/// plan pass) can take the same digest without a second walk.
pub(crate) fn digest_of_slice(files: &[DiscoveredFile]) -> TreeDigest {
    let mut sorted: Vec<&DiscoveredFile> = files.iter().collect();
    sorted.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    let mut canonical = String::with_capacity(sorted.len() * 48);
    for file in sorted {
        canonical.push_str(&file.relative_path.display().to_string());
        canonical.push('\0');
        canonical.push_str(&file.size_bytes.to_string());
        canonical.push('\0');
        canonical.push_str(&file.modified_epoch_ms.unwrap_or_default().to_string());
        canonical.push('\n');
    }
    TreeDigest {
        file_count: files.len(),
        digest: sha256_hex(canonical.as_bytes()),
    }
}

fn scan_fingerprint(workspace: &Workspace) -> String {
    // ScanRules is the persisted manifest shape; any rule change changes the
    // fingerprint and misses the probe, returning to the full check.
    let bytes = serde_json::to_vec(workspace.scan()).unwrap_or_default();
    sha256_hex(&bytes)
}

fn sidecar_path(layout: &WorkspaceLayout) -> PathBuf {
    layout.storage_dir().join(SIDECAR_FILE)
}

/// Writes the sidecar for a pass that published `updated_time` with no failed
/// or pending files, provided the tree did not change under the pass
/// (`before == after`). Best-effort by design: a missing or stale sidecar only
/// costs the next query the full check.
pub(super) fn write_if_settled(
    layout: &WorkspaceLayout,
    workspace: &Workspace,
    updated_time: u64,
    before: Option<&TreeDigest>,
    after: Option<&TreeDigest>,
    failed_or_pending: bool,
) {
    if failed_or_pending {
        return;
    }
    let (Some(before), Some(after)) = (before, after) else {
        return;
    };
    if before != after {
        return;
    }
    let sidecar = FreshnessSidecar {
        version: SIDECAR_VERSION,
        storage_generation: workspace.storage_generation().map(ToOwned::to_owned),
        updated_time,
        scan_fingerprint: scan_fingerprint(workspace),
        file_count: after.file_count,
        digest: after.digest.clone(),
    };
    let Ok(bytes) = serde_json::to_vec(&sidecar) else {
        return;
    };
    let _ = crate::utils::atomic_write(&sidecar_path(layout), &bytes);
}

fn read(layout: &WorkspaceLayout) -> Option<FreshnessSidecar> {
    let bytes = std::fs::read(sidecar_path(layout)).ok()?;
    let sidecar: FreshnessSidecar = serde_json::from_slice(&bytes).ok()?;
    (sidecar.version == SIDECAR_VERSION).then_some(sidecar)
}

/// Whether the sidecar describes this exact published generation and scan
/// configuration. Pure, so the identity rules are testable without a scanner.
fn identity_matches(sidecar: &FreshnessSidecar, workspace: &Workspace) -> bool {
    sidecar.storage_generation.as_deref() == workspace.storage_generation()
        && sidecar.updated_time == workspace.updated_epoch_ms()
        && sidecar.scan_fingerprint == scan_fingerprint(workspace)
}

/// The query-path question, answered without opening storage: `true` only when
/// a sidecar for this generation proves the discovered tree is unchanged.
pub(super) async fn proves_unchanged(
    scanner: &NativeScannerPort,
    workspace: &Workspace,
    layout: &WorkspaceLayout,
    signal: Option<CancellationToken>,
) -> bool {
    let Some(sidecar) = read(layout) else {
        return false;
    };
    if !identity_matches(&sidecar, workspace) {
        return false;
    }
    match capture(scanner, workspace, signal).await {
        Some(digest) => digest.file_count == sidecar.file_count && digest.digest == sidecar.digest,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn discovered(path: &str, size: u64, modified: Option<u64>) -> DiscoveredFile {
        DiscoveredFile {
            root: PathBuf::from("/w"),
            relative_path: PathBuf::from(path),
            size_bytes: size,
            modified_epoch_ms: modified,
            source_fingerprint: String::new(),
        }
    }

    #[test]
    fn digest_ignores_discovery_order() {
        let forward = vec![
            discovered("a.rs", 10, Some(1)),
            discovered("dir/b.rs", 20, Some(2)),
        ];
        let backward = vec![
            discovered("dir/b.rs", 20, Some(2)),
            discovered("a.rs", 10, Some(1)),
        ];
        assert_eq!(digest_of(forward), digest_of(backward));
    }

    #[test]
    fn digest_changes_with_any_compared_fact() {
        let base = digest_of(vec![discovered("a.rs", 10, Some(1))]);
        assert_ne!(base, digest_of(vec![discovered("a.rs", 11, Some(1))]));
        assert_ne!(base, digest_of(vec![discovered("a.rs", 10, Some(2))]));
        assert_ne!(base, digest_of(vec![discovered("b.rs", 10, Some(1))]));
        assert_ne!(base, digest_of(vec![discovered("a.rs", 10, None)]));
        assert_ne!(
            base,
            digest_of(vec![
                discovered("a.rs", 10, Some(1)),
                discovered("b.rs", 1, Some(1)),
            ])
        );
    }

    #[test]
    fn a_missing_mtime_is_a_fact_not_a_wildcard() {
        // `snapshot_matches` requires a stored mtime; two walks that both lack
        // one must not silently compare equal to a sidecar that has one.
        let with_none = digest_of(vec![discovered("a.rs", 10, None)]);
        let with_zero = digest_of(vec![discovered("a.rs", 10, Some(0))]);
        assert_eq!(with_none, with_zero);
    }

    #[test]
    fn sidecar_round_trips_through_the_layout_directory() {
        let directory = tempfile::tempdir().expect("tempdir");
        let layout = WorkspaceLayout::new(directory.path().to_path_buf()).expect("layout");
        let sidecar = FreshnessSidecar {
            version: SIDECAR_VERSION,
            storage_generation: Some("gen-1".to_owned()),
            updated_time: 42,
            scan_fingerprint: "fp".to_owned(),
            file_count: 3,
            digest: "abc".to_owned(),
        };
        let bytes = serde_json::to_vec(&sidecar).expect("encode");
        crate::utils::atomic_write(&sidecar_path(&layout), &bytes).expect("write");
        assert_eq!(read(&layout), Some(sidecar));
    }

    #[test]
    fn a_corrupt_or_foreign_sidecar_reads_as_absent() {
        let directory = tempfile::tempdir().expect("tempdir");
        let layout = WorkspaceLayout::new(directory.path().to_path_buf()).expect("layout");
        std::fs::write(sidecar_path(&layout), b"not json").expect("write");
        assert_eq!(read(&layout), None);
        let foreign = FreshnessSidecar {
            version: SIDECAR_VERSION + 1,
            storage_generation: None,
            updated_time: 0,
            scan_fingerprint: String::new(),
            file_count: 0,
            digest: String::new(),
        };
        let bytes = serde_json::to_vec(&foreign).expect("encode");
        crate::utils::atomic_write(&sidecar_path(&layout), &bytes).expect("write");
        assert_eq!(read(&layout), None);
    }
}
