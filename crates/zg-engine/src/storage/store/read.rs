//! IndexStore read entry points: file listing and search.

use super::*;

impl IndexStore {
    pub(crate) fn list_files(&self) -> EngineResult<Vec<FileRecord>> {
        let shared = self.shared()?;
        let _iterators = shared
            .maintenance
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.read(|state| state.files.list())
    }

    pub(crate) fn unfinished_file_paths(&self) -> EngineResult<Vec<PathBuf>> {
        let shared = self.shared()?;
        let _iterators = shared
            .maintenance
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.read(|state| state.files.unfinished_paths())
    }

    pub(crate) fn max_indexed_epoch_ms(&self) -> EngineResult<Option<u64>> {
        let shared = self.shared()?;
        let _iterators = shared
            .maintenance
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.read(|state| state.files.max_indexed_epoch_ms())
    }

    pub(crate) fn fetch_files(
        &self,
        ids: &[FileId],
    ) -> EngineResult<std::collections::HashMap<FileId, FileRecord>> {
        let shared = self.shared()?;
        let _iterators = shared
            .maintenance
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.read(|state| state.files.fetch(ids))
    }

    pub(crate) fn list_file_paths(&self) -> EngineResult<Vec<(FileId, PathBuf)>> {
        let shared = self.shared()?;
        let _iterators = shared
            .maintenance
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.read(|state| state.files.list_paths())
    }

    pub(crate) fn list_file_attributes(&self) -> EngineResult<Vec<StoredFileAttributes>> {
        let shared = self.shared()?;
        let _iterators = shared
            .maintenance
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.read(|state| state.files.list_attributes())
    }

    pub(crate) fn resolve_file_ids(&self, paths: &[PathBuf]) -> EngineResult<Vec<FileId>> {
        self.write_allocation(|state| state.files.resolve_ids(paths))
    }

    pub(crate) fn has_non_unicode_file_names(&self) -> EngineResult<bool> {
        self.read(|state| state.files.has_non_unicode_file_names())
    }

    pub(crate) fn load_search_hits(
        &self,
        hits: &[StorageSearchHit],
    ) -> EngineResult<StoredSearchData> {
        self.read(|state| load_search_hits(state, hits))
    }

    pub(crate) fn load_search_rank_data(
        &self,
        hits: &[StorageSearchHit],
    ) -> EngineResult<StoredSearchRankData> {
        self.read(|state| load_search_rank_data(state, hits))
    }

    pub(crate) fn search_fts(
        &self,
        query: &str,
        limit: usize,
        filter: Option<&StorageSearchFilter>,
    ) -> EngineResult<Vec<StorageSearchHit>> {
        self.read(|state| {
            if limit == 0 || fragments::empty_filter(filter) {
                return Ok(Vec::new());
            }
            let filter = fragments::build_filter(filter, &|path| state.directories.get(path))?;
            state.fragments.search_fts(query, limit, filter.as_deref())
        })
    }

    pub(crate) fn search_vector(
        &self,
        model: &str,
        vector: &[f32],
        limit: usize,
        filter: Option<&StorageSearchFilter>,
    ) -> EngineResult<Vec<StorageSearchHit>> {
        let shared = self.shared()?;
        validate_vector(vector, model_schema(&shared.schema, model)?)?;
        self.read(|state| {
            if limit == 0 || fragments::empty_filter(filter) {
                return Ok(Vec::new());
            }
            let filter = fragments::build_filter(filter, &|path| state.directories.get(path))?;
            state
                .fragments
                .search_vector(model, vector, limit, filter.as_deref())
        })
    }
}
