//! Search projections: one zvec collection per embedding model, with FTS and FP16 vectors.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Injected optimize-stage hook shared by the store and fragment tables.
/// Production instances are inert (no delay, no failure); tests install a
/// configured instance at construction and observe `active` through their
/// own `Arc` clone.
pub(crate) struct OptimizeHook {
    delay_ms: AtomicU64,
    fail: AtomicBool,
    active: AtomicBool,
}

impl Default for OptimizeHook {
    fn default() -> Self {
        Self::new(0, false)
    }
}

impl OptimizeHook {
    pub(crate) fn new(delay_ms: u64, fail: bool) -> Self {
        Self {
            delay_ms: AtomicU64::new(delay_ms),
            fail: AtomicBool::new(fail),
            active: AtomicBool::new(false),
        }
    }

    #[cfg(test)]
    pub(crate) fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn set_failure(&self, fail: bool) {
        self.fail.store(fail, Ordering::Release);
    }

    /// Applies the configured delay/failure once. A triggered failure clears
    /// both the delay and the failure flag, matching the former test hooks.
    pub(crate) fn run(&self, failure_message: &str) -> EngineResult<()> {
        let delay_ms = self.delay_ms.load(Ordering::Acquire);
        if delay_ms > 0 {
            self.active.store(true, Ordering::Release);
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            self.active.store(false, Ordering::Release);
        }
        if self.fail.swap(false, Ordering::AcqRel) {
            self.delay_ms.store(0, Ordering::Release);
            return Err(crate::EngineError::storage_failure(failure_message));
        }
        Ok(())
    }
}

use zvec_rust::{
    Collection, CollectionSchema, DataType, Doc, FieldSchema, Fts, IndexParams, MetricType,
    SearchQuery,
};

use super::{
    path::{file_membership_doc, file_membership_schema},
    types::{
        IndexedFragment, StoragePathFilter, StorageSearchFilter, StorageSearchHit,
        StorageSearchPath,
    },
    zvec::{
        WRITE_BATCH, collect_entity_ids, collect_string_ids, corrupt, create_collection_with_wal,
        delete_keys, doc_key, fetch_map, jieba_dict_dir, native, open_collection_with_staging,
        open_fragment_collection_with_staging, open_fragment_collection_with_wal, quote, scalar,
        segment_cap_docs, string_field, u32_field, write_docs,
    },
};
use crate::{
    EngineError, EngineResult,
    domain::{
        CodeMetadata, DirectoryId, Entity, EntityFragment, EntityId, EntityMetadata, FTS_CONFIG,
        FileId, FileRecord, FragmentId, IndexField, SourcePath,
        model::{EmbeddingMetric, EmbeddingModelInfo},
    },
    utils::sha256_hex_parts,
};

const MAX_TOP_K: usize = 100_000;

/// A zero-length IPC forward block is an incomplete native write, never an
/// empty collection representation. Check only scalar forward files here: the
/// engine already fingerprints all immutable IPC/SST files before this probe.
fn verify_scalar_forward_files(collection: &Path) -> EngineResult<()> {
    let mut pending = vec![collection.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let entries = fs::read_dir(&directory).map_err(|error| {
            EngineError::storage_failure(format!(
                "inspect native collection {}: {error}",
                directory.display()
            ))
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                EngineError::storage_failure(format!(
                    "inspect native collection {}: {error}",
                    directory.display()
                ))
            })?;
            let path = entry.path();
            let file_type = entry.file_type().map_err(|error| {
                EngineError::storage_failure(format!(
                    "inspect native storage {}: {error}",
                    path.display()
                ))
            })?;
            if file_type.is_dir() {
                pending.push(path);
            } else if file_type.is_file()
                && path.extension().is_some_and(|extension| extension == "ipc")
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("scalar."))
            {
                let metadata = entry.metadata().map_err(|error| {
                    EngineError::storage_failure(format!(
                        "inspect native storage {}: {error}",
                        path.display()
                    ))
                })?;
                if metadata.len() == 0 {
                    return Err(EngineError::storage_failure(format!(
                        "corrupt persisted scalar forward store: empty IPC block {}",
                        path.display()
                    )));
                }
            }
        }
    }
    Ok(())
}

pub(super) struct Fragments {
    root: PathBuf,
    embeddings: Vec<EmbeddingModelInfo>,
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
    staging_root: Option<PathBuf>,
    optimize_hook: Arc<OptimizeHook>,
    /// Native collections are opened on first use. A no-op indexing pass must
    /// not pay the vector/FTS index initialization cost (measured at ~330 ms
    /// cold on a 54 MB index, size-independent).
    indexes: OnceLock<BTreeMap<String, Arc<Collection>>>,
    indexes_init: Mutex<()>,
}

impl Fragments {
    /// Validates the schema inputs and remembers them; no native collection is
    /// opened here.
    #[cfg(test)]
    pub(super) fn open(
        root: &Path,
        embeddings: &[EmbeddingModelInfo],
        read_only: bool,
    ) -> EngineResult<Self> {
        Self::open_with_segment_cap(
            root,
            embeddings,
            read_only,
            crate::domain::MaintenanceConfig::default_for_new_index().segment_max_docs(),
            true,
            None,
            Arc::new(OptimizeHook::default()),
        )
    }

    pub(super) fn open_with_segment_cap(
        root: &Path,
        embeddings: &[EmbeddingModelInfo],
        read_only: bool,
        segment_max_docs: u64,
        enable_wal: bool,
        staging_root: Option<&Path>,
        optimize_hook: Arc<OptimizeHook>,
    ) -> EngineResult<Self> {
        let mut names = BTreeSet::new();
        for embedding in embeddings {
            u32::try_from(embedding.dimension())
                .ok()
                .filter(|value| (1..=20_000).contains(value))
                .ok_or_else(|| {
                    EngineError::invalid_argument(
                        "storage embedding dimension must be between 1 and 20,000",
                    )
                })?;
            if !names.insert(embedding.model().reference()) {
                return Err(EngineError::invalid_argument("duplicate embedding model"));
            }
        }
        let fragments = Self {
            root: root.to_path_buf(),
            embeddings: embeddings.to_vec(),
            read_only,
            segment_max_docs,
            enable_wal,
            staging_root: staging_root.map(Path::to_path_buf),
            optimize_hook,
            indexes: OnceLock::new(),
            indexes_init: Mutex::new(()),
        };
        // New storage must publish a complete layout immediately; existing
        // collections are opened only when a pass actually needs them.
        for embedding in &fragments.embeddings {
            let collection_path = fragments.root.join(fragment_collection_name(embedding));
            if !crate::utils::directory_exists(&collection_path)? {
                if read_only {
                    return Err(EngineError::not_found(format!(
                        "index collection does not exist: {}",
                        collection_path.display()
                    )));
                }
                fragments.ensure_indexes()?;
                break;
            }
        }
        Ok(fragments)
    }

    #[cfg(test)]
    pub(super) fn is_open(&self) -> bool {
        self.indexes.get().is_some()
    }

    /// Test-only access to the opened native collections.
    #[cfg(test)]
    pub(super) fn indexes(&self) -> &BTreeMap<String, Arc<Collection>> {
        self.ensure_indexes().expect("fragment collections")
    }

    /// Opens every fragment collection once, validates its native indexes,
    /// and rejects empty scalar IPC blocks before they can be used lazily.
    /// This is an indexing/diagnostic probe, never a query path.
    pub(super) fn verify_storage(&self) -> EngineResult<()> {
        self.ensure_indexes()?;
        for embedding in &self.embeddings {
            let collection = self.root.join(fragment_collection_name(embedding));
            verify_scalar_forward_files(&collection)?;
        }
        Ok(())
    }

    pub(super) fn finish_staging(&self) -> EngineResult<()> {
        for collection in self.ensure_indexes()?.values() {
            native(collection.finish_staging(), "finish fragment staging")?;
        }
        Ok(())
    }

    fn ensure_indexes(&self) -> EngineResult<&BTreeMap<String, Arc<Collection>>> {
        if let Some(indexes) = self.indexes.get() {
            return Ok(indexes);
        }
        let _init = crate::utils::lock_mutex(&self.indexes_init);
        if let Some(indexes) = self.indexes.get() {
            return Ok(indexes);
        }
        let mut indexes = BTreeMap::new();
        for embedding in &self.embeddings {
            let dimension = u32::try_from(embedding.dimension())
                .ok()
                .filter(|value| (1..=20_000).contains(value))
                .ok_or_else(|| {
                    EngineError::invalid_argument(
                        "storage embedding dimension must be between 1 and 20,000",
                    )
                })?;
            let metric = match embedding.metric() {
                EmbeddingMetric::Cosine => MetricType::Cosine,
                EmbeddingMetric::DotProduct => MetricType::Ip,
                EmbeddingMetric::Euclidean => MetricType::L2,
            };
            let name = fragment_collection_name(embedding);
            let path = self.root.join(&name);
            let collection = if let Some(staging_root) = &self.staging_root {
                if crate::utils::directory_exists(&path)? {
                    open_fragment_collection_with_staging(&path, staging_root)?
                } else {
                    open_collection_with_staging(
                        &path,
                        fragments_schema(dimension, metric)?,
                        self.segment_max_docs,
                        staging_root,
                    )?
                }
            } else if crate::utils::directory_exists(&path)? {
                open_fragment_collection_with_wal(&path, self.read_only, self.enable_wal)?
            } else {
                create_collection_with_wal(
                    &path,
                    fragments_schema(dimension, metric)?,
                    self.read_only,
                    self.segment_max_docs,
                    self.enable_wal,
                )?
            };
            indexes.insert(embedding.model().reference(), Arc::new(collection));
        }
        let _ = self.indexes.set(indexes);
        Ok(self.indexes.get().expect("initialized"))
    }
}

mod helpers;
pub(super) use helpers::*;

mod maintenance;
mod read;
mod write;

#[cfg(test)]
mod tests;
