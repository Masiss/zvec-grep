//! Storage operations used by indexing, with a small seam for pipeline tests.
//!
//! Narrowing note (Phase 4 inventory, 2026-12-13): this trait's 17 methods
//! are 10 required operations, `is_fresh_build`, and 6 defaulted ones.
//! `IndexStore` overrides every default with a direct native query, so the
//! defaults (which derive some views from `list_files`) only serve the
//! in-memory test double in `pipeline.rs` tests; removing them would churn
//! that double without changing the production path. The required write
//! operations (`replace_file`, `bulk_ingest_files`, `update_file_snapshot`,
//! `mark_file_failed`, `mark_file_skipped`, `delete_file`) have distinct
//! semantics and do not collapse into fewer operations without either
//! widening payloads or losing per-file failure reporting. Until a caller
//! can compute a view from the core ops without a full scan on the hot path,
//! the trait stays as is; do not add new defaulted derived methods.

use std::{
    collections::HashMap,
    path::PathBuf,
};

use crate::{
    EngineError, EngineResult,
    domain::{Entity, FileGraphResult, FileId, FileIndexStatus, FileRecord},
    storage::{
        IndexStore,
        types::{BulkIngestFile, IndexedFragment, ReusableVector},
    },
};

pub(crate) trait IndexStorage: Send + Sync {
    fn is_read_only(&self) -> bool;
    /// True only for an unpublished, empty generation built via bulk ingestion.
    fn is_fresh_build(&self) -> bool {
        false
    }
    fn list_files(&self) -> EngineResult<Vec<FileRecord>>;
    /// `(id, relative path)` for every stored file, without loading records.
    /// The default derives it from `list_files` for lightweight test storages.
    fn list_file_paths(&self) -> EngineResult<Vec<(FileId, PathBuf)>> {
        Ok(self
            .list_files()?
            .into_iter()
            .map(|file| (file.id(), file.relative_path().as_path().to_path_buf()))
            .collect())
    }
    /// Records for the given ids only, for scoped passes on large indexes.
    /// The default derives it from `list_files`.
    fn fetch_files(
        &self,
        ids: &[FileId],
    ) -> EngineResult<HashMap<FileId, FileRecord>> {
        let wanted: std::collections::HashSet<FileId> = ids.iter().copied().collect();
        Ok(self
            .list_files()?
            .into_iter()
            .filter(|file| wanted.contains(&file.id()))
            .map(|file| (file.id(), file))
            .collect())
    }
    /// Relative paths stored as NotIndexed or Deleting (interrupted writes a
    /// scoped pass must repair). The default derives it from `list_files`.
    fn unfinished_paths(&self) -> EngineResult<Vec<PathBuf>> {
        Ok(self
            .list_files()?
            .into_iter()
            .filter(|file| {
                matches!(
                    file.index_status(),
                    FileIndexStatus::NotIndexed | FileIndexStatus::Deleting
                )
            })
            .map(|file| file.relative_path().as_path().to_path_buf())
            .collect())
    }
    /// Greatest indexed epoch across stored files. The default derives it
    /// from `list_files`.
    fn max_indexed_epoch_ms(&self) -> EngineResult<Option<u64>> {
        Ok(self
            .list_files()?
            .iter()
            .filter_map(|file| file.index_status().indexed_epoch_ms())
            .max())
    }
    fn resolve_file_ids(&self, paths: &[PathBuf]) -> EngineResult<Vec<FileId>>;
    fn replace_file(
        &self,
        file: &FileRecord,
        entities: &[Entity],
        entries: &[IndexedFragment],
        graph: &FileGraphResult,
    ) -> EngineResult<()>;
    /// Insert a bounded set of files into an empty staged generation. The result
    /// is aligned with `files`; invalid file payloads can fail independently,
    /// while native/storage failures abort the batch.
    fn bulk_ingest_files(
        &self,
        files: &[BulkIngestFile<'_>],
    ) -> EngineResult<Vec<Result<(), EngineError>>>;
    fn update_file_snapshot(&self, file: &FileRecord) -> EngineResult<()>;
    fn mark_file_failed(&self, file: &FileRecord, error: &str) -> EngineResult<()>;
    fn mark_file_skipped(&self, file: &FileRecord, reason: &str) -> EngineResult<()>;
    fn delete_file(&self, file_id: FileId) -> EngineResult<()>;
    fn finalize_writes(&self) -> EngineResult<()>;
    /// Per-stage maintenance wall durations for the last finalization. The
    /// default keeps lightweight test storages from implementing telemetry.
    fn finalize_writes_detailed(&self) -> EngineResult<Vec<(String, std::time::Duration)>> {
        self.finalize_writes().map(|()| Vec::new())
    }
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

impl IndexStorage for IndexStore {
    fn is_read_only(&self) -> bool {
        self.is_read_only()
    }

    fn is_fresh_build(&self) -> bool {
        self.is_bulk_ingestion()
    }

    fn list_files(&self) -> EngineResult<Vec<FileRecord>> {
        self.list_files()
    }

    fn list_file_paths(&self) -> EngineResult<Vec<(FileId, PathBuf)>> {
        self.list_file_paths()
    }

    fn fetch_files(
        &self,
        ids: &[FileId],
    ) -> EngineResult<HashMap<FileId, FileRecord>> {
        self.fetch_files(ids)
    }

    fn unfinished_paths(&self) -> EngineResult<Vec<PathBuf>> {
        self.unfinished_file_paths()
    }

    fn max_indexed_epoch_ms(&self) -> EngineResult<Option<u64>> {
        self.max_indexed_epoch_ms()
    }

    fn resolve_file_ids(&self, paths: &[PathBuf]) -> EngineResult<Vec<FileId>> {
        self.resolve_file_ids(paths)
    }

    fn replace_file(
        &self,
        file: &FileRecord,
        entities: &[Entity],
        entries: &[IndexedFragment],
        graph: &FileGraphResult,
    ) -> EngineResult<()> {
        self.replace_file_with_graph(file, entities, entries, graph)
    }

    fn bulk_ingest_files(
        &self,
        files: &[BulkIngestFile<'_>],
    ) -> EngineResult<Vec<Result<(), EngineError>>> {
        self.bulk_ingest_files(files)
    }

    fn update_file_snapshot(&self, file: &FileRecord) -> EngineResult<()> {
        self.update_file_snapshot(file)
    }

    fn mark_file_failed(&self, file: &FileRecord, error: &str) -> EngineResult<()> {
        self.mark_file_failed(file, error)
    }

    fn mark_file_skipped(&self, file: &FileRecord, reason: &str) -> EngineResult<()> {
        self.mark_file_skipped(file, reason)
    }

    fn delete_file(&self, file_id: FileId) -> EngineResult<()> {
        self.delete_file(file_id)
    }

    fn finalize_writes(&self) -> EngineResult<()> {
        self.finalize_writes()
    }

    fn finalize_writes_detailed(&self) -> EngineResult<Vec<(String, std::time::Duration)>> {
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
