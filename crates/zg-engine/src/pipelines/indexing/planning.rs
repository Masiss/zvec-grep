//! Scan/diff planning for indexing passes: classification of scanned files
//! against stored records and the resulting `DiffPlan`. Extracted from
//! `pipeline.rs`; the pass coordinator stays there.

use std::collections::HashMap;

use zg_host_native::{DiscoveredFile, TaskControl, WorkspaceScannerPort};

use crate::domain::{FileFormat, FileId, FileIndexStatus, FileRecord, FileSnapshot, SourcePath};
use crate::{EngineError, utils::sha256};

// Direct sources, not the `pipeline` coordinator re-exports: planning is a
// lower layer than the pass coordinator, so it must not depend on it (G5).
use super::entry::IndexingContext;
use super::pipeline::helpers::{read_source, throw_if_cancelled};
use super::storage::{FileCommit, IndexStorage};

#[derive(Default)]
pub(super) struct DiffPlan {
    pub(super) files_scanned: usize,
    pub(super) added: usize,
    pub(super) modified: usize,
    pub(super) pending: usize,
    pub(super) unchanged: usize,
    pub(super) deleted: Vec<FileRecord>,
    pub(super) candidates: Vec<IndexCandidate>,
}

impl DiffPlan {
    pub(super) const fn pending_count(&self) -> usize {
        self.added + self.modified + self.pending
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CandidateKind {
    Added,
    Modified,
    Pending,
}

pub(super) struct IndexCandidate {
    pub(super) kind: CandidateKind,
    pub(super) scanned: ScannedFile,
    pub(super) existing: Option<FileRecord>,
}

pub(crate) struct ScannedFile {
    pub(super) id: Option<FileId>,
    pub(super) relative_path: SourcePath,
    /// Runtime formats, absent when detection is skipped or fails.
    pub(super) formats: Option<Vec<FileFormat>>,
    pub(super) discovered: DiscoveredFile,
    pub(super) detection_error: Option<EngineError>,
}

impl ScannedFile {
    pub(super) fn to_record(&self) -> Result<FileRecord, EngineError> {
        FileRecord::new(
            self.id
                .ok_or_else(|| EngineError::internal("file must be registered before indexing"))?,
            self.relative_path.clone(),
            FileSnapshot {
                size_bytes: self.discovered.size_bytes,
                modified_epoch_ms: self.discovered.modified_epoch_ms,
                content_hash: None,
            },
            FileIndexStatus::NotIndexed,
        )
    }
}

pub(super) fn delete_stale_files(
    context: &IndexingContext<'_>,
    deleted: &[FileRecord],
) -> Result<(), EngineError> {
    for file in deleted {
        throw_if_cancelled(context.signal.as_ref())?;
        context
            .storage
            .commit_one(FileCommit::Delete { file_id: file.id() })
            .map_err(|error| {
                EngineError::storage_failure(format!(
                    "delete stale file {}: {error}",
                    file.relative_path().display()
                ))
            })?;
    }
    Ok(())
}

pub(super) fn resolve_scanned_identities(
    storage: &dyn IndexStorage,
    scanned: &mut [ScannedFile],
) -> Result<(), EngineError> {
    let paths = scanned
        .iter()
        .filter(|scan| scan.id.is_none())
        .map(|scan| scan.relative_path.to_path_buf())
        .collect::<Vec<_>>();
    if paths.is_empty() {
        return Ok(());
    }
    let ids = storage.resolve_file_ids(&paths)?;
    if ids.len() != paths.len() {
        return Err(EngineError::storage_failure(
            "storage returned an incorrect number of file IDs",
        ));
    }
    for (scan, id) in scanned.iter_mut().filter(|scan| scan.id.is_none()).zip(ids) {
        scan.id = Some(id);
    }
    Ok(())
}

pub(super) fn compute_diff(scanned: Vec<ScannedFile>, existing_files: &[FileRecord]) -> DiffPlan {
    // References into the caller's slice: cloning every stored row (and its
    // path) just to index by path doubles plan-phase metadata traffic.
    // Rows are cloned only where the plan itself must own them (candidates
    // and deletions).
    let mut existing_by_path = existing_files
        .iter()
        .map(|file| (file.relative_path(), file))
        .collect::<HashMap<_, _>>();
    let mut plan = DiffPlan {
        files_scanned: scanned.len(),
        ..DiffPlan::default()
    };

    for scanned in scanned {
        let existing = existing_by_path.remove(&scanned.relative_path);
        let kind = match &existing {
            Some(file) if matches!(file.index_status(), FileIndexStatus::Deleting) => {
                plan.deleted.push((*file).clone());
                continue;
            }
            None => CandidateKind::Added,
            Some(existing)
                if existing.index_status().is_skipped()
                    && scanned.detection_error.is_none()
                    && snapshot_matches(existing, &scanned.discovered) =>
            {
                // Binary content that has not changed stays settled: it is not
                // pending work, and re-reading it would only produce the same skip.
                plan.unchanged += 1;
                continue;
            }
            Some(existing) if !existing.index_status().is_indexed() => CandidateKind::Pending,
            Some(existing)
                if scanned.detection_error.is_none()
                    && file_is_unchanged(existing, &scanned.discovered) =>
            {
                plan.unchanged += 1;
                continue;
            }
            Some(_) => CandidateKind::Modified,
        };
        plan.increment(kind);
        plan.candidates.push(IndexCandidate {
            kind,
            scanned,
            existing: existing.cloned(),
        });
    }
    plan.deleted.extend(existing_by_path.into_values().cloned());
    plan.deleted
        .sort_by(|left, right| left.relative_path().cmp(right.relative_path()));
    plan
}

pub(super) fn file_is_unchanged(existing: &FileRecord, discovered: &DiscoveredFile) -> bool {
    existing.index_status().is_indexed() && snapshot_matches(existing, discovered)
}

/// Whether the discovered file carries the same snapshot as the stored row, so a
/// settled status (indexed or skipped) still answers for the path.
fn snapshot_matches(existing: &FileRecord, discovered: &DiscoveredFile) -> bool {
    existing.snapshot().modified_epoch_ms.is_some()
        && existing.snapshot().size_bytes == discovered.size_bytes
        && existing.snapshot().modified_epoch_ms == discovered.modified_epoch_ms
        && existing.snapshot().content_hash.is_some()
}

impl DiffPlan {
    fn increment(&mut self, kind: CandidateKind) {
        match kind {
            CandidateKind::Added => self.added += 1,
            CandidateKind::Modified => self.modified += 1,
            CandidateKind::Pending => self.pending += 1,
        }
    }

    pub(super) fn resolve_modified_as_unchanged(&mut self) {
        self.modified = self.modified.saturating_sub(1);
        self.unchanged += 1;
    }
}

pub(super) async fn resolve_status_modifications(
    scanner: &dyn WorkspaceScannerPort,
    control: &TaskControl,
    diff: &mut DiffPlan,
) -> Result<(), EngineError> {
    let mut same_content = 0;
    for candidate in &diff.candidates {
        if candidate.kind != CandidateKind::Modified || candidate.scanned.detection_error.is_some()
        {
            continue;
        }
        let source = read_source(scanner, control, &candidate.scanned.discovered).await?;
        let hash = sha256(&source.bytes);
        if candidate.existing.as_ref().is_some_and(|existing| {
            existing.snapshot().size_bytes == candidate.scanned.discovered.size_bytes
                && existing.snapshot().content_hash == Some(hash)
        }) {
            same_content += 1;
        }
    }
    diff.modified = diff.modified.saturating_sub(same_content);
    diff.unchanged += same_content;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use zg_host_native::DiscoveredFile;

    use crate::domain::{FileId, FileIndexStatus, FileRecord, FileSnapshot, SourcePath};

    use super::{ScannedFile, compute_diff};

    fn stored(id: u32, relative: &str, status: FileIndexStatus) -> FileRecord {
        FileRecord::new(
            FileId::new(id),
            SourcePath::new(relative).expect("fixture path"),
            FileSnapshot {
                size_bytes: 10,
                modified_epoch_ms: Some(100),
                content_hash: Some([7u8; 32]),
            },
            status,
        )
        .expect("fixture record")
    }

    fn scanned(id: Option<u32>, relative: &str) -> ScannedFile {
        ScannedFile {
            id: id.map(FileId::new),
            relative_path: SourcePath::new(relative).expect("fixture path"),
            formats: None,
            discovered: DiscoveredFile {
                root: PathBuf::from("/"),
                relative_path: PathBuf::from(relative),
                size_bytes: 10,
                modified_epoch_ms: Some(100),
                source_fingerprint: String::new(),
            },
            detection_error: None,
        }
    }

    #[test]
    fn diff_classifies_added_pending_unchanged_and_deleted() {
        let indexed = stored(
            1,
            "a.rs",
            FileIndexStatus::Indexed {
                indexed_epoch_ms: 1,
                entity_count: 1,
            },
        );
        let pending = stored(2, "b.rs", FileIndexStatus::NotIndexed);
        let stale = stored(
            3,
            "gone.rs",
            FileIndexStatus::Indexed {
                indexed_epoch_ms: 1,
                entity_count: 1,
            },
        );
        let plan = compute_diff(
            vec![
                scanned(Some(1), "a.rs"),
                scanned(Some(2), "b.rs"),
                scanned(None, "new.rs"),
            ],
            &[indexed, pending, stale],
        );
        assert_eq!(plan.added, 1);
        assert_eq!(plan.pending, 1);
        assert_eq!(plan.unchanged, 1);
        assert_eq!(plan.deleted.len(), 1);
        assert_eq!(plan.pending_count(), 2);
    }
}
