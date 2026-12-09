//! Storage operations used by indexing, with a small seam for pipeline tests.

use std::path::PathBuf;

use crate::{
    EngineError, EngineResult,
    domain::{Entity, FileGraphResult, FileId, FileRecord},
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
