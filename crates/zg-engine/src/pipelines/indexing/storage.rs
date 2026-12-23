//! Storage operations used by indexing, with a small seam for pipeline tests.
//!
//! Phase 4 narrowing (2026-12-13): the trait is four semantic groups —
//! `plan_read`, `commit`, `record_status`, `finalize` — plus the two
//! documented seams `resolve_file_ids` (post-scan id allocation) and
//! `load_reusable_vectors` (prepare-time reuse reads). See the trait doc.

use std::path::PathBuf;

use crate::{
    EngineError, EngineResult,
    domain::{Entity, FileGraphResult, FileId, FileRecord},
    storage::{
        IndexStore,
        types::{BulkIngestFile, IndexedFragment, ReusableVector},
    },
};

/// Scope of a planning read. `Scoped` carries the pass's absolute scope
/// paths plus the workspace root; unfinished (interrupted) rows inside the
/// root are always folded into the effective scope by implementations.
pub(crate) enum PlanScope<'a> {
    Full,
    Scoped {
        root: &'a std::path::Path,
        paths: &'a [PathBuf],
    },
}

/// The planning snapshot for one indexing pass: every record the diff/classify
/// stage may look up, plus the lightweight epoch/unfinished views the pass
/// checks. `files` is every stored record for `Full`, or only the in-scope
/// records for `Scoped` (already filtered inside the storage, so scoped
/// passes never materialise the whole index). `unfinished_paths` is queried
/// only for `Scoped` (full passes never used it).
#[derive(Debug, Default)]
pub(crate) struct PlanRead {
    pub files: Vec<FileRecord>,
    pub unfinished_paths: Vec<PathBuf>,
    pub max_indexed_epoch_ms: Option<u64>,
    pub read_only: bool,
    pub fresh_build: bool,
}

/// Whether an absolute candidate path is inside any scope path (exact match
/// or under a scoped directory), mirroring `ChangeScope::contains`.
pub(crate) fn scope_contains(
    root: &std::path::Path,
    scopes: &[PathBuf],
    relative: &std::path::Path,
) -> bool {
    let candidate = root.join(relative);
    scopes
        .iter()
        .any(|scope| candidate == *scope || candidate.starts_with(scope))
}

/// One file's write, unified across the former replace/bulk/snapshot/delete
/// entry points so the pipeline has a single commit seam. Outcomes are
/// aligned with the flattened files in commit order (`Bulk` contributes one
/// outcome per bundled file), preserving per-file failure reporting.
pub(crate) enum FileCommit<'a> {
    Replace {
        file: &'a FileRecord,
        entities: &'a [Entity],
        entries: &'a [IndexedFragment],
        graph: &'a FileGraphResult,
    },
    Bulk(Vec<BulkIngestFile<'a>>),
    Snapshot {
        file: &'a FileRecord,
    },
    Delete {
        file_id: FileId,
    },
}

/// A file status marker recorded without touching its content rows.
pub(crate) enum FileStatusMark {
    Failed(String),
    Skipped(String),
}

/// Storage operations used by indexing (Phase 4 narrowing, 2026-12-13):
/// four semantic groups — `plan_read` (planning snapshot reads),
/// `commit` (all content writes), `record_status` (failed/skipped markers)
/// and `finalize` (maintenance). Two seams stay separate on purpose and are
/// not part of the snapshot: `resolve_file_ids` allocates identities after
/// the scan (planning phase two; allocation stays distinct from `commit`,
/// so allocating an id never invalidates the health trust record), and
/// `load_reusable_vectors` reads vectors per file during prepare (folding it
/// into `plan_read` would load every reusable vector up front).
pub(crate) trait IndexStorage: Send + Sync {
    fn plan_read(&self, scope: PlanScope<'_>) -> EngineResult<PlanRead>;
    fn resolve_file_ids(&self, paths: &[PathBuf]) -> EngineResult<Vec<FileId>>;
    fn commit(&self, commits: Vec<FileCommit<'_>>) -> EngineResult<Vec<Result<(), EngineError>>>;
    /// Single-file convenience over `commit` for callers that write one file
    /// at a time (incremental replace, snapshot refresh, stale delete).
    fn commit_one(&self, commit: FileCommit<'_>) -> EngineResult<()> {
        self.commit(vec![commit])?
            .into_iter()
            .next()
            .ok_or_else(|| EngineError::internal("storage commit returned no outcome"))?
    }
    fn record_status(&self, file: &FileRecord, mark: FileStatusMark) -> EngineResult<()>;
    /// Finalize writes and return per-stage maintenance durations.
    fn finalize(&self) -> EngineResult<Vec<(String, std::time::Duration)>>;
    /// Return fingerprinted vectors for one file. Implementations must enforce
    /// the file's Indexed completion marker before exposing reusable rows.
    /// The default keeps lightweight test storages from implementing reuse.
    fn load_reusable_vectors(
        &self,
        _file_id: FileId,
        _model: &str,
    ) -> EngineResult<std::collections::HashMap<String, ReusableVector>> {
        Ok(std::collections::HashMap::new())
    }
}

fn max_indexed_epoch_ms_in_records(files: &[FileRecord]) -> Option<u64> {
    files
        .iter()
        .filter_map(|file| file.index_status().indexed_epoch_ms())
        .max()
}

#[cfg(test)]
mod plan_read_tests {
    use super::max_indexed_epoch_ms_in_records;
    use crate::domain::{FileId, FileIndexStatus, FileRecord, FileSnapshot, SourcePath};

    fn file(id: u32, status: FileIndexStatus) -> FileRecord {
        FileRecord::new(
            FileId::new(id),
            SourcePath::new(format!("file-{id}.rs")).expect("valid source path"),
            FileSnapshot {
                size_bytes: 0,
                modified_epoch_ms: None,
                content_hash: Some([0; 32]),
            },
            status,
        )
        .expect("valid stored file")
    }

    #[test]
    fn full_plan_epoch_reduction_matches_indexed_statuses_only() {
        let files = vec![
            file(
                1,
                FileIndexStatus::Indexed {
                    indexed_epoch_ms: 50,
                    entity_count: 1,
                },
            ),
            file(2, FileIndexStatus::NotIndexed),
            file(3, FileIndexStatus::Deleting),
            file(4, FileIndexStatus::Failed { error: "x".into() }),
            file(
                5,
                FileIndexStatus::Skipped {
                    reason: "binary".into(),
                },
            ),
            file(
                6,
                FileIndexStatus::Indexed {
                    indexed_epoch_ms: 41,
                    entity_count: 2,
                },
            ),
        ];
        assert_eq!(max_indexed_epoch_ms_in_records(&files), Some(50));
        assert_eq!(
            max_indexed_epoch_ms_in_records(&files[1..5]),
            None,
            "non-indexed statuses must not contribute an epoch"
        );
    }
}

impl IndexStorage for IndexStore {
    fn plan_read(&self, scope: PlanScope<'_>) -> EngineResult<PlanRead> {
        let (files, unfinished_paths, max_indexed_epoch_ms) = match &scope {
            PlanScope::Full => {
                let files = self.list_files()?;
                let max_indexed_epoch_ms = max_indexed_epoch_ms_in_records(&files);
                (files, Vec::new(), max_indexed_epoch_ms)
            }
            PlanScope::Scoped { root, paths } => {
                let unfinished_paths = self.unfinished_file_paths()?;
                let mut effective: Vec<PathBuf> = paths.to_vec();
                effective.extend(unfinished_paths.iter().map(|path| root.join(path)));
                let ids: Vec<FileId> = self
                    .list_file_paths()?
                    .into_iter()
                    .filter(|(_, relative)| scope_contains(root, &effective, relative))
                    .map(|(id, _)| id)
                    .collect();
                let files = self.fetch_files(&ids)?.into_values().collect();
                let max_indexed_epoch_ms = self.max_indexed_epoch_ms()?;
                (files, unfinished_paths, max_indexed_epoch_ms)
            }
        };
        Ok(PlanRead {
            files,
            unfinished_paths,
            max_indexed_epoch_ms,
            read_only: self.is_read_only(),
            fresh_build: self.is_bulk_ingestion(),
        })
    }

    fn resolve_file_ids(&self, paths: &[PathBuf]) -> EngineResult<Vec<FileId>> {
        self.resolve_file_ids(paths)
    }

    fn commit(&self, commits: Vec<FileCommit<'_>>) -> EngineResult<Vec<Result<(), EngineError>>> {
        let mut outcomes = Vec::new();
        for commit in commits {
            match commit {
                FileCommit::Replace {
                    file,
                    entities,
                    entries,
                    graph,
                } => outcomes.push(self.replace_file_with_graph(file, entities, entries, graph)),
                FileCommit::Bulk(files) => {
                    outcomes.extend(self.bulk_ingest_files(&files)?);
                }
                FileCommit::Snapshot { file } => {
                    outcomes.push(self.update_file_snapshot(file));
                }
                FileCommit::Delete { file_id } => {
                    outcomes.push(self.delete_file(file_id));
                }
            }
        }
        Ok(outcomes)
    }

    fn record_status(&self, file: &FileRecord, mark: FileStatusMark) -> EngineResult<()> {
        match mark {
            FileStatusMark::Failed(error) => self.mark_file_failed(file, &error),
            FileStatusMark::Skipped(reason) => self.mark_file_skipped(file, &reason),
        }
    }

    fn finalize(&self) -> EngineResult<Vec<(String, std::time::Duration)>> {
        self.finalize_writes_detailed()
    }

    fn load_reusable_vectors(
        &self,
        file_id: FileId,
        model: &str,
    ) -> EngineResult<std::collections::HashMap<String, ReusableVector>> {
        self.load_reusable_vectors_for_file(file_id, model)
    }
}
