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
//! Missing/foreign sidecars, changed scan rules, and failed walks fall back to
//! the original status scan. When a matching sidecar proves the tree changed,
//! retain that metadata-only snapshot for status classification instead of
//! immediately walking the same tree again. The later writer-side index
//! preflight still rechecks under its own lock.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use zg_host_native::{DiscoveredFile, ScanRequest, ScanSnapshot, WorkspaceScannerPort};

use super::scan::{host_root, task_control};
use crate::{
    domain::{Workspace, WorkspaceLayout},
    utils::sha256_hex,
};

const SIDECAR_VERSION: u32 = 2;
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

/// Outcome of a sidecar-backed stat-only walk. A changed snapshot can be
/// classified against stored rows without repeating discovery; unproven cases
/// retain the original full status scan.
pub(super) enum ProbeResult {
    Unavailable,
    Unchanged,
    Changed(ScanSnapshot),
}

/// Whole-tree digest used by the indexing pipeline before and after a pass
/// when deciding whether a settled sidecar may be published.
pub(super) async fn capture(
    scanner: &NativeScannerPort,
    workspace: &Workspace,
    signal: Option<CancellationToken>,
) -> Option<TreeDigest> {
    let snapshot = capture_snapshot(scanner, workspace, signal).await?;
    Some(digest_of_slice(&snapshot.files))
}

async fn capture_snapshot(
    scanner: &NativeScannerPort,
    workspace: &Workspace,
    signal: Option<CancellationToken>,
) -> Option<ScanSnapshot> {
    let root = host_root(workspace).ok()?;
    scanner
        .discover_without_fingerprints(
            &ScanRequest {
                roots: vec![root],
                scope_paths: Vec::new(),
            },
            &task_control(signal),
        )
        .await
        .ok()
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
    let mut canonical = Vec::new();
    canonical.extend_from_slice(b"zvec-grep/freshness-digest/v2\0");
    canonical.extend_from_slice(&(sorted.len() as u64).to_le_bytes());
    for file in sorted {
        let path = path_identity_bytes(&file.relative_path);
        canonical.extend_from_slice(&(path.len() as u64).to_le_bytes());
        canonical.extend_from_slice(&path);
        canonical.extend_from_slice(&file.size_bytes.to_le_bytes());
        match file.modified_epoch_ms {
            Some(modified_epoch_ms) => {
                canonical.push(1);
                canonical.extend_from_slice(&modified_epoch_ms.to_le_bytes());
            }
            None => canonical.push(0),
        }
    }
    TreeDigest {
        file_count: files.len(),
        digest: sha256_hex(&canonical),
    }
}

#[cfg(unix)]
fn path_identity_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;

    path.as_os_str().as_bytes().to_vec()
}

#[cfg(windows)]
fn path_identity_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;

    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(not(any(unix, windows)))]
fn path_identity_bytes(path: &Path) -> Vec<u8> {
    path.as_os_str().as_encoded_bytes().to_vec()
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

/// Probe the current tree when the sidecar is tied to this exact published
/// generation and scan configuration. Keep a changed snapshot for the status
/// check; only uncertain cases need a separate full discovery.
pub(super) async fn probe(
    scanner: &NativeScannerPort,
    workspace: &Workspace,
    layout: &WorkspaceLayout,
    signal: Option<CancellationToken>,
) -> ProbeResult {
    let Some(sidecar) = read(layout) else {
        return ProbeResult::Unavailable;
    };
    if !identity_matches(&sidecar, workspace) {
        return ProbeResult::Unavailable;
    }
    let Some(snapshot) = capture_snapshot(scanner, workspace, signal).await else {
        return ProbeResult::Unavailable;
    };
    let digest = digest_of_slice(&snapshot.files);
    if digest.file_count == sidecar.file_count && digest.digest == sidecar.digest {
        ProbeResult::Unchanged
    } else {
        ProbeResult::Changed(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn discovered(path: &str, size: u64, modified: Option<u64>) -> DiscoveredFile {
        discovered_path(PathBuf::from(path), size, modified)
    }

    fn discovered_path(relative_path: PathBuf, size: u64, modified: Option<u64>) -> DiscoveredFile {
        DiscoveredFile {
            root: PathBuf::from("/w"),
            relative_path,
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
        assert_ne!(with_none, with_zero);
    }

    #[cfg(unix)]
    #[test]
    fn digest_preserves_non_utf8_path_identity() {
        use std::os::unix::ffi::OsStringExt;

        let raw_path = PathBuf::from(std::ffi::OsString::from_vec(b"src/\xff.rs".to_vec()));
        let replacement_path = PathBuf::from("src/�.rs");
        assert_eq!(
            raw_path.display().to_string(),
            replacement_path.display().to_string()
        );
        assert_ne!(
            digest_of(vec![discovered_path(raw_path, 10, Some(42))]),
            digest_of(vec![discovered_path(replacement_path, 10, Some(42))])
        );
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

    #[test]
    fn a_v1_sidecar_is_invalidated() {
        let directory = tempfile::tempdir().expect("tempdir");
        let layout = WorkspaceLayout::new(directory.path().to_path_buf()).expect("layout");
        let legacy = FreshnessSidecar {
            version: 1,
            storage_generation: Some("gen-1".to_owned()),
            updated_time: 42,
            scan_fingerprint: "fp".to_owned(),
            file_count: 3,
            digest: "abc".to_owned(),
        };
        let bytes = serde_json::to_vec(&legacy).expect("encode");
        crate::utils::atomic_write(&sidecar_path(&layout), &bytes).expect("write");
        assert_eq!(read(&layout), None);
    }
}
