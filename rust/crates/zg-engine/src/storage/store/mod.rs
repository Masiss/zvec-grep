//! Index lifecycle and operations that span multiple tables.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, RwLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};


/// Cross-process maintenance lease policy, resolved once when a store is
/// opened (the `ZVEC_GREP_MAINTENANCE_LEASE` environment read happens in
/// [`StoreHooks::production`], never per acquire).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MaintenanceLeaseMode {
    /// No lease is taken; native maintenance proceeds locally.
    #[default]
    Bypass,
    /// Take the machine-wide process/file lease before native maintenance.
    Acquire,
    /// Behave as if another owner holds the lease (test injection).
    #[cfg(test)]
    Busy,
}

/// Gate that can pause a finalize pass right after it claims its snapshot of
/// work. Production gates are never armed, so the pause is a no-op.
#[derive(Debug, Default)]
pub(crate) struct FinalizeGate {
    pause_after_snapshot: AtomicBool,
    snapshot_reached: AtomicBool,
    snapshot_release: AtomicBool,
}

impl FinalizeGate {
    #[cfg(test)]
    pub(crate) fn arm(&self) {
        self.snapshot_reached.store(false, Ordering::SeqCst);
        self.snapshot_release.store(false, Ordering::SeqCst);
        self.pause_after_snapshot.store(true, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn snapshot_reached(&self) -> bool {
        self.snapshot_reached.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn release(&self) {
        self.snapshot_release.store(true, Ordering::SeqCst);
    }

    fn pause_after_snapshot(&self) {
        if self.pause_after_snapshot.swap(false, Ordering::SeqCst) {
            self.snapshot_reached.store(true, Ordering::SeqCst);
            while !self.snapshot_release.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            self.snapshot_reached.store(false, Ordering::SeqCst);
        }
    }
}

/// Count/total/max of state-lock waits, recorded on every state acquisition.
#[derive(Debug, Default)]
pub(crate) struct StateLockWaitTelemetry {
    count: AtomicU64,
    total_ns: AtomicU64,
    max_ns: AtomicU64,
}

impl StateLockWaitTelemetry {
    pub(crate) fn record(&self, wait_ns: u64) {
        self.count.fetch_add(1, Ordering::Relaxed);
        self.total_ns.fetch_add(wait_ns, Ordering::Relaxed);
        self.max_ns.fetch_max(wait_ns, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn take(&self) -> (u64, u64, u64) {
        (
            self.count.swap(0, Ordering::Relaxed),
            self.total_ns.swap(0, Ordering::Relaxed),
            self.max_ns.swap(0, Ordering::Relaxed),
        )
    }
}

/// Per-store injected behavior: production values are inert except for the
/// lease policy resolved from the environment at open. Tests construct a
/// store with the hooks they need and keep `Arc` clones of the inner hook
/// objects to drive/observe them. When the shared-store registry returns an
/// already-open store, the existing store's hooks win.
#[derive(Clone)]
pub(crate) struct StoreHooks {
    /// Test-only planner cap override; `0` means "use the persisted config".
    pub(crate) segment_cap_override: u64,
    pub(crate) lease_mode: MaintenanceLeaseMode,
    pub(crate) optimize: Arc<super::fragments::OptimizeHook>,
    pub(crate) finalize_gate: Arc<FinalizeGate>,
    pub(crate) state_lock_wait: Arc<StateLockWaitTelemetry>,
}

impl Default for StoreHooks {
    fn default() -> Self {
        Self::production()
    }
}

impl StoreHooks {
    pub(crate) fn production() -> Self {
        let env_mode = std::env::var_os("ZVEC_GREP_MAINTENANCE_LEASE");
        let env_mode = env_mode.as_deref().and_then(std::ffi::OsStr::to_str);
        // Tests bypass the real cross-process lease by default; `on`
        // exercises it (in-process mutex and file lock) without changing
        // production behavior. `off` is honored only in test builds: in
        // production it is ignored so an ambient environment variable can
        // never silently disable cross-process maintenance exclusion.
        let lease_mode = match env_mode {
            Some("off") if cfg!(test) => MaintenanceLeaseMode::Bypass,
            Some("on") => MaintenanceLeaseMode::Acquire,
            _ if cfg!(test) => MaintenanceLeaseMode::Bypass,
            _ => MaintenanceLeaseMode::Acquire,
        };
        Self {
            segment_cap_override: 0,
            lease_mode,
            optimize: Arc::new(super::fragments::OptimizeHook::default()),
            finalize_gate: Arc::new(FinalizeGate::default()),
            state_lock_wait: Arc::new(StateLockWaitTelemetry::default()),
        }
    }
}

use serde::{Deserialize, Serialize};
use serde_json::json;
#[cfg(test)]
use zvec_rust::Collection;

use crate::{
    EngineError, EngineResult,
    domain::{Entity, FileId, FileIndexStatus, FileRecord, MaintenanceConfig},
    pipelines::indexing::resource_profile,
    utils::{
        atomic_write as write_record, directory_exists, ensure_directory, file_exists,
        reject_symlink, sync_directory,
    },
};

#[cfg(feature = "graph")]
use super::graph::{self, OpenMode, SqliteGraphStorage};

use super::{
    directories::Directories,
    entities::Entities,
    files::Files,
    fragments::{self, Fragments},
    types::{
        BULK_INGEST_NATIVE_ROW_LIMIT, BulkIngestFile, IndexedFragment, StorageSearchFilter,
        StorageSearchHit, StoredEntity, StoredFileAttributes, StoredSearchData,
        WorkspaceIndexStorageOptions,
    },
    zvec::{
        WAL_RECOVERY_REQUIRED, corrupt, initialize, is_iterator_exclusion, recover_collection,
        write_docs,
    },
};
use crate::domain::{DirectoryId, FileGraphResult};
use crate::domain::model::EmbeddingModelInfo;

mod maintenance;
mod resolution;

type StoreRegistry = Mutex<HashMap<PathBuf, Weak<SharedStore>>>;
static STORES: OnceLock<StoreRegistry> = OnceLock::new();

struct SharedStore {
    path: PathBuf,
    state: Mutex<StoreState>,
    /// Serializes native iterator lifetimes against native maintenance.
    ///
    /// The native collection refuses (and in 0.8.x can abort on) a concurrent
    /// `optimize` while a `DocIterator` is open. Iterator readers take this
    /// gate shared; a maintenance pass takes it exclusive before it touches
    /// native state. Lock order is always gate then `state`.
    maintenance: RwLock<()>,
    schema: Vec<EmbeddingModelInfo>,
    read_only: bool,
    hooks: StoreHooks,
    // The native handles must close before the operating-system lock is released.
    _lock: File,
}

// Stage wall durations from one finalization. Fragments and scalar collections
// run concurrently, so these durations are not additive.
pub(crate) type OptimizeStageTimings = Vec<(String, Duration)>;

const DIRTY_DIRECTORIES: u8 = 1 << 0;
const DIRTY_ENTITIES: u8 = 1 << 1;
const DIRTY_FILES: u8 = 1 << 2;
const DIRTY_FRAGMENTS: u8 = 1 << 3;
const DIRTY_ALL: u8 = DIRTY_DIRECTORIES | DIRTY_ENTITIES | DIRTY_FILES | DIRTY_FRAGMENTS;

struct StoreState {
    files: Files,
    directories: Directories,
    entities: Entities,
    // Fragments are cloned out of the state lock for native maintenance. All
    // fragment methods are &self; the store lock still serializes table writes.
    fragments: Arc<Fragments>,
    #[cfg(feature = "graph")]
    graph: Option<SqliteGraphStorage>,
    maintenance: MaintenanceState,
    maintenance_config: Option<MaintenanceConfig>,
    write_generation: u64,
    /// Number of accepted writes since the storage was opened. `close` uses it
    /// to skip the native flush for a session that changed nothing.
    writes: u64,
    closed: bool,
}

/// Maintenance debt and run state (F9). The fields legitimately coexist — a
/// collection can be dirty, maintenance forced, and written to during a run —
/// so this groups them without pretending they are one enum variant.
///
/// Invariants, all under the state lock:
/// - `needs_optimize` mirrors the durable `marker` file: it is set when the
///   marker is written and cleared only after the marker is removed, so a
///   crash can only cause a safe extra retry, never lost maintenance.
/// - `dirty` bits are per-collection debt, independent of the marker.
/// - `forced` (a full build must finish every dirty collection this pass
///   instead of deferring) implies `needs_optimize` once a run is claimed.
/// - `running` is the re-entrancy guard: true only between claiming a run in
///   `finalize_writes_detailed` and settling/clearing it.
struct MaintenanceState {
    marker: PathBuf,
    needs_optimize: bool,
    forced: bool,
    dirty: u8,
    running: bool,
}

pub(crate) struct IndexStore {
    shared: Mutex<Option<Arc<SharedStore>>>,
    read_only: bool,
    bulk_ingestion: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SchemaRecord {
    path_encoding: PathEncoding,
    embeddings: Vec<EmbeddingModelInfo>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PathEncoding {
    Components,
}

impl SchemaRecord {
    fn new(embeddings: &[EmbeddingModelInfo]) -> Self {
        Self {
            path_encoding: PathEncoding::Components,
            embeddings: embeddings.to_vec(),
        }
    }

    fn embeddings(self) -> EngineResult<Vec<EmbeddingModelInfo>> {
        validate_models(&self.embeddings).map_err(|error| {
            EngineError::storage_failure(format!(
                "invalid stored embedding model information: {error}"
            ))
        })?;
        Ok(self.embeddings)
    }
}

fn validate_models(embeddings: &[EmbeddingModelInfo]) -> EngineResult<()> {
    if embeddings.is_empty() {
        return Err(EngineError::invalid_argument(
            "at least one embedding model is required",
        ));
    }
    let mut models = std::collections::HashSet::new();
    let mut collections = HashSet::new();
    for embedding in embeddings {
        if !(1..=20_000).contains(&embedding.dimension()) {
            return Err(EngineError::invalid_argument(
                "embedding dimension must be in 1..=20,000",
            ));
        }
        if !models.insert(embedding.model().reference()) {
            return Err(EngineError::invalid_argument(
                "embedding model references must be unique",
            ));
        }
        let collection = fragments::fragment_collection_name(embedding);
        if !collections.insert(collection.clone()) {
            return Err(EngineError::invalid_argument(format!(
                "embedding models share index collection {collection}; use different models"
            )));
        }
    }
    Ok(())
}

/// How a write session drives the native store.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StoreMode {
    /// Replace one file at a time through the incremental writer.
    Incremental,
    /// A fresh build, where rows stream through the micro-batch writer.
    BulkIngestion,
}

impl IndexStore {
    /// Opens the common case: incremental writes, no maintenance configuration.
    pub(crate) fn open(options: WorkspaceIndexStorageOptions) -> EngineResult<Self> {
        Self::open_with(options, StoreMode::Incremental, None)
    }

    /// The only other entry point: the caller states the write mode and, if it
    /// has one, the maintenance configuration.
    pub(crate) fn open_with(
        options: WorkspaceIndexStorageOptions,
        mode: StoreMode,
        maintenance_config: Option<MaintenanceConfig>,
    ) -> EngineResult<Self> {
        // Graph extraction and resolution are not enabled in this release.
        // Re-enabling graph indexing requires rebuilding any unmaintained graph.
        Self::open_with_mode(options, false, maintenance_config, mode, StoreHooks::production())
    }

    /// Opens with injected hooks (see [`StoreHooks`]); production callers use
    /// [`Self::open`]/[`Self::open_with`], which resolve production hooks.
    #[cfg(test)]
    pub(crate) fn open_with_hooks(
        options: WorkspaceIndexStorageOptions,
        hooks: StoreHooks,
    ) -> EngineResult<Self> {
        Self::open_with_mode(options, false, None, StoreMode::Incremental, hooks)
    }

    pub(crate) const fn is_bulk_ingestion(&self) -> bool {
        self.bulk_ingestion
    }

    /// Graph storage is not enabled in this release, so this exists only for the
    /// graph tests that assert the schema and write paths stay intact.
    #[cfg(test)]
    fn open_with_graph(
        options: WorkspaceIndexStorageOptions,
        graph_enabled: bool,
        maintenance_config: Option<MaintenanceConfig>,
    ) -> EngineResult<Self> {
        Self::open_with_mode(
            options,
            graph_enabled,
            maintenance_config,
            StoreMode::Incremental,
            StoreHooks::production(),
        )
    }

    fn open_with_mode(
        options: WorkspaceIndexStorageOptions,
        graph_enabled: bool,
        maintenance_config: Option<MaintenanceConfig>,
        mode: StoreMode,
        hooks: StoreHooks,
    ) -> EngineResult<Self> {
        let bulk_ingestion = mode == StoreMode::BulkIngestion;
        #[cfg(not(feature = "graph"))]
        let _ = graph_enabled;
        if let WorkspaceIndexStorageOptions::ReadWrite { embeddings, .. } = &options {
            validate_models(embeddings)?;
        }
        initialize()?;
        let home = options.storage_path();
        if !home.is_absolute() {
            return Err(EngineError::invalid_argument(
                "storage path must be absolute",
            ));
        }
        let read_only = options.is_read_only();
        let outer = home
            .file_name()
            .and_then(|_| home.parent())
            .map(Path::to_path_buf);
        if read_only {
            directory_exists(home)?;
        } else {
            ensure_directory(home)?;
        }
        let path = fs::canonicalize(home)
            .map_err(|error| io_error("locate index directory", home, &error))?;
        let mut registry = registry()?;
        if let Some(shared) = registry.get(&path).and_then(Weak::upgrade) {
            // The already-open store's hooks win; `hooks` applies only when
            // this call creates the shared store.
            if read_only && shared.read_only {
                return Ok(Self {
                    shared: Mutex::new(Some(shared)),
                    read_only,
                    bulk_ingestion,
                });
            }
            return Err(EngineError::resource_busy(
                "workspace storage is already open",
            ));
        }
        let (mut lock, mut schema) = prepare_storage(&path, options.clone())?;
        let optimize_marker = path.join("optimize.pending");
        let needs_optimize = file_exists(&optimize_marker)?;
        let segment_max_docs = maintenance_config.as_ref().map_or_else(
            || MaintenanceConfig::default_for_new_index().segment_max_docs(),
            MaintenanceConfig::segment_max_docs,
        );
        let tables = open_tables(&path, &schema, read_only, segment_max_docs, !bulk_ingestion, &hooks);
        let (files, directories, entities, fragments) = match tables {
            Err(error) if read_only && error.code() == WAL_RECOVERY_REQUIRED => {
                // open_tables drops every partial native reader before recovery.
                (lock, schema) = recover_wal(&path, options, lock)?;
                open_tables(&path, &schema, true, segment_max_docs, true, &hooks)?
            }
            result => result?,
        };
        // Ordinary readers do not depend on the graph's availability.
        #[cfg(feature = "graph")]
        let graph = if read_only || !graph_enabled {
            None
        } else {
            let graph_path = path.join("graph").join("graph.sqlite");
            // Current extractors produce no graph, so pre-graph indexes can
            // initialize an empty database without rebuilding canonical data.
            let graph =
                SqliteGraphStorage::open(&graph_path, OpenMode::ReadWrite).map_err(graph_error)?;
            sync_directory(&path.join("graph"))?;
            Some(graph)
        };
        if !read_only {
            directories.load()?;
        }
        if !read_only {
            // Repeat the same range after failures that leave directories in place.
            sync_directory(&path)?;
            if let Some(outer) = outer {
                sync_directory(&outer)?;
            }
        }
        let shared = Arc::new(SharedStore {
            path: path.clone(),
            maintenance: RwLock::new(()),
            state: Mutex::new(StoreState {
                files,
                directories,
                entities,
                fragments,
                #[cfg(feature = "graph")]
                graph,
                maintenance: MaintenanceState {
                    marker: optimize_marker,
                    needs_optimize,
                    forced: false,
                    dirty: if needs_optimize { DIRTY_ALL } else { 0 },
                    running: false,
                },
                maintenance_config,
                write_generation: 0,
                writes: 0,
                closed: false,
            }),
            schema,
            read_only,
            hooks,
            _lock: lock,
        });
        registry.insert(path, Arc::downgrade(&shared));
        Ok(Self {
            shared: Mutex::new(Some(shared)),
            read_only,
            bulk_ingestion,
        })
    }

    pub(crate) fn delete(storage_path: &Path) -> EngineResult<()> {
        if !directory_exists(storage_path)? {
            return Ok(());
        }
        let home = fs::canonicalize(storage_path)
            .map_err(|error| io_error("locate storage", storage_path, &error))?;
        let path = home.clone();
        let mut registry = registry()?;
        if registry.get(&path).and_then(Weak::upgrade).is_some() {
            return Err(EngineError::resource_busy(
                "cannot delete open workspace storage",
            ));
        }
        // The caller's workspace write lock prevents new opens while this inner lock is closed.
        drop(acquire_storage_lock(&home, false)?);
        fs::remove_dir_all(&path)
            .map_err(|error| io_error("delete workspace storage", &path, &error))?;
        if let Some(parent) = home.parent() {
            sync_directory(parent)?;
        }
        registry.remove(&path);
        Ok(())
    }

    fn shared(&self) -> EngineResult<Arc<SharedStore>> {
        self.shared
            .lock()
            .map_err(|_| EngineError::internal("storage lease lock was poisoned"))?
            .as_ref()
            .cloned()
            .ok_or_else(|| EngineError::resource_closed("workspace storage is closed"))
    }

    fn read<T>(&self, operation: impl FnOnce(&StoreState) -> EngineResult<T>) -> EngineResult<T> {
        let shared = self.shared()?;
        let lock_started = Instant::now();
        let state = lock_state(&shared)?;
        shared.hooks.state_lock_wait.record(
            u64::try_from(lock_started.elapsed().as_nanos()).unwrap_or(u64::MAX),
        );
        assert_usable(&state)?;
        operation(&state)
    }

    fn write<T>(
        &self,
        operation: impl FnOnce(&mut StoreState) -> EngineResult<T>,
    ) -> EngineResult<T> {
        self.write_with(true, operation)
    }

    /// Like [`Self::write`], for an operation that only extends an allocation
    /// sequence and never touches the index data.
    ///
    /// Such an operation cannot make existing rows stale, so it does not drop the
    /// storage trust record: an interrupted reservation leaks IDs, which nothing
    /// references, and the next session still probes recovery on its own terms.
    fn write_allocation<T>(
        &self,
        operation: impl FnOnce(&mut StoreState) -> EngineResult<T>,
    ) -> EngineResult<T> {
        self.write_with(false, operation)
    }

    fn write_with<T>(
        &self,
        invalidate_trust: bool,
        operation: impl FnOnce(&mut StoreState) -> EngineResult<T>,
    ) -> EngineResult<T> {
        if self.read_only {
            return Err(EngineError::permission_denied(
                "cannot write read-only workspace storage",
            ));
        }
        let shared = self.shared()?;
        let lock_started = Instant::now();
        let mut state = lock_state(&shared)?;
        shared.hooks.state_lock_wait.record(
            u64::try_from(lock_started.elapsed().as_nanos()).unwrap_or(u64::MAX),
        );
        assert_usable(&state)?;
        if invalidate_trust && state.writes == 0 {
            // Invalidate before entering the operation: a native write can
            // partially mutate storage and then return an error or crash. If we
            // waited for a successful return, the old trust record could
            // survive that partial mutation and suppress the recovery probe.
            let record = shared.path.join(crate::storage::health::FILE_NAME);
            crate::storage::health::remove(&shared.path)
                .map_err(|error| io_error("invalidate storage trust record", &record, &error))?;
        }
        operation(&mut state)
    }

    /// Whether the entity and fragment collections were opened in this session.
    #[cfg(test)]
    pub(crate) fn opened_collections_for_test(&self) -> (bool, bool) {
        self.read(|state| Ok((state.entities.is_open(), state.fragments.is_open())))
            .expect("storage state")
    }

    #[cfg(test)]
    pub(crate) fn wrote_anything_for_test(&self) -> bool {
        self.read(|state| Ok(state.writes > 0))
            .expect("storage state")
    }

    #[cfg(test)]
    pub(crate) fn take_state_lock_wait_telemetry_for_test(&self) -> (u64, u64, u64) {
        self.shared()
            .expect("storage state")
            .hooks
            .state_lock_wait
            .take()
    }

    /// Clone the scalar collection handles for handle-lifetime and native
    /// concurrency regression tests.
    #[cfg(test)]
    pub(crate) fn scalar_handles_for_test(
        &self,
    ) -> EngineResult<(Arc<Collection>, Arc<Collection>, Arc<Collection>)> {
        let shared = self.shared()?;
        let state = lock_state(&shared)?;
        Ok((
            state.directories.handle(),
            state.entities.handle(),
            state.files.handle(),
        ))
    }

    /// Forces the native fragment collections (FTS and vector indexes) to
    /// open so their checksums are validated. Diagnostics only; no mutation.
    pub(crate) fn verify_storage(&self) -> EngineResult<()> {
        let shared = self.shared()?;
        let state = lock_state(&shared)?;
        // Tables are opened eagerly, but opening a collection reads only native
        // metadata. Read one row set per table so a damaged table surfaces here
        // instead of on first use; entity payloads are only checked when fetched.
        state.files.list()?;
        state.directories.load()?;
        state.fragments.verify_storage()
    }

    pub(crate) fn is_read_only(&self) -> bool {
        self.read_only
    }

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

    #[cfg(test)]
    pub(crate) fn replace_file(
        &self,
        file: &FileRecord,
        entities: &[Entity],
        entries: &[IndexedFragment],
    ) -> EngineResult<()> {
        self.replace_file_with_graph(file, entities, entries, &FileGraphResult::default())
    }

    pub(crate) fn load_reusable_vectors_for_file(
        &self,
        file_id: FileId,
        model: &str,
    ) -> EngineResult<HashMap<String, crate::storage::types::ReusableVector>> {
        self.read(|state| {
            let file = state.files.fetch(&[file_id])?.remove(&file_id);
            if !file
                .is_some_and(|file| matches!(file.index_status(), FileIndexStatus::Indexed { .. }))
            {
                return Ok(HashMap::new());
            }
            state.fragments.load_vectors_for_file(model, file_id.get())
        })
    }

    /// Replace canonical content and relationships under the same store lock.
    pub(crate) fn replace_file_with_graph(
        &self,
        file: &FileRecord,
        entities: &[Entity],
        entries: &[IndexedFragment],
        graph: &FileGraphResult,
    ) -> EngineResult<()> {
        let shared = self.shared()?;
        validate_batch(file, entities, entries, &shared.schema)?;
        #[cfg(feature = "graph")]
        SqliteGraphStorage::validate_snapshot(file.id().get(), graph).map_err(graph_error)?;
        let ids: HashSet<_> = entities.iter().map(|entity| entity.id().as_str()).collect();
        if graph
            .nodes
            .iter()
            .any(|node| !ids.contains(node.id.as_str()))
        {
            return Err(EngineError::invalid_argument(
                "graph entity is absent from canonical file entities",
            ));
        }
        let mut file = file.clone();
        file.set_index_status(FileIndexStatus::Indexed {
            indexed_epoch_ms: now_epoch_ms()?,
            entity_count: u64::try_from(entities.len())
                .map_err(|_| EngineError::invalid_argument("entity count exceeds u64"))?,
        })?;
        self.write(|state| replace_file(state, &file, entities, entries, graph))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "batch validation, projection preparation, and ordered writes share one store lock"
    )]
    pub(crate) fn bulk_ingest_files(
        &self,
        files: &[BulkIngestFile<'_>],
    ) -> EngineResult<Vec<Result<(), EngineError>>> {
        if !self.bulk_ingestion {
            return Err(EngineError::invalid_argument(
                "bulk ingestion requires a fresh staged index",
            ));
        }
        if self.read_only {
            return Err(EngineError::invalid_argument(
                "cannot bulk-ingest into read-only index storage",
            ));
        }
        let shared = self.shared()?;
        let schema = shared.schema.clone();

        // Phase 1 (state lock, short): validate the batch against current
        // state and resolve directories. Directory creation persists its own
        // rows under the lock, exactly as before.
        struct PreparedBulk {
            directories: Vec<DirectoryId>,
            completed_file: FileRecord,
            #[cfg_attr(not(feature = "graph"), allow(dead_code))]
            graph: FileGraphResult,
        }
        let (results, prepared): (Vec<Option<Result<(), EngineError>>>, Vec<(usize, PreparedBulk)>) =
            self.write(|state| {
                let mut results: Vec<Option<Result<(), EngineError>>> =
                    (0..files.len()).map(|_| None).collect();
                let mut file_ids = HashSet::new();
                let mut entity_ids = HashSet::new();
                let mut fragment_ids = HashSet::new();
                let mut valid: Vec<(usize, &BulkIngestFile<'_>)> = Vec::new();

                for (position, input) in files.iter().enumerate() {
                    let validation = (|| {
                        state.files.validate(input.file)?;
                        #[cfg(feature = "graph")]
                        if state.graph.is_none()
                            && (!input.graph.nodes.is_empty()
                                || !input.graph.edges.is_empty()
                                || !input.graph.pending_refs.is_empty())
                        {
                            return Err(graph_disabled());
                        }
                        #[cfg(not(feature = "graph"))]
                        if !input.graph.nodes.is_empty()
                            || !input.graph.edges.is_empty()
                            || !input.graph.pending_refs.is_empty()
                        {
                            return Err(graph_disabled());
                        }
                        validate_batch(input.file, input.entities, input.entries, &schema)?;
                        #[cfg(feature = "graph")]
                        SqliteGraphStorage::validate_snapshot(input.file.id().get(), input.graph)
                            .map_err(graph_error)?;

                        if !file_ids.insert(input.file.id()) {
                            return Err(EngineError::invalid_argument(
                                "duplicate file in fresh-build ingestion batch",
                            ));
                        }
                        let current_entities: HashSet<_> = input
                            .entities
                            .iter()
                            .map(|entity| entity.id().as_str())
                            .collect();
                        let current_fragments: HashSet<_> = input
                            .entries
                            .iter()
                            .map(|entry| entry.fragment_id.as_str())
                            .collect();
                        if current_entities.len() != input.entities.len()
                            || current_fragments.len() != input.entries.len()
                            || current_entities.iter().any(|id| entity_ids.contains(*id))
                            || current_fragments
                                .iter()
                                .any(|id| fragment_ids.contains(*id))
                        {
                            return Err(EngineError::invalid_argument(
                                "duplicate entity or fragment identity across fresh-build files",
                            ));
                        }
                        entity_ids.extend(current_entities);
                        fragment_ids.extend(current_fragments);
                        Ok(())
                    })();
                    match validation {
                        Ok(()) => valid.push((position, input)),
                        Err(error) if error.code() == EngineError::INVALID_ARGUMENT => {
                            results[position] = Some(Err(error));
                        }
                        Err(error) => return Err(error),
                    }
                }

                if valid.is_empty() {
                    return Ok((results, Vec::new()));
                }

                state.maintenance.needs_optimize = true;
                state.maintenance.dirty |= DIRTY_DIRECTORIES;
                let mut prepared = Vec::with_capacity(valid.len());
                for (position, input) in valid {
                    let directories = state.directories.ensure(input.file.relative_path())?;
                    let mut completed_file = input.file.clone();
                    if matches!(completed_file.index_status(), FileIndexStatus::NotIndexed) {
                        completed_file.set_index_status(FileIndexStatus::Indexed {
                            indexed_epoch_ms: now_epoch_ms()?,
                            entity_count: u64::try_from(input.entities.len()).map_err(|_| {
                                EngineError::invalid_argument("entity count exceeds u64")
                            })?,
                        })?;
                    }
                    prepared.push((
                        position,
                        PreparedBulk {
                            directories,
                            graph: input.graph.clone(),
                            completed_file,
                        },
                    ));
                }
                Ok((results, prepared))
            })?;

        if prepared.is_empty() {
            return Ok(results
                .into_iter()
                .map(|result| result.unwrap_or(Ok(())))
                .collect());
        }

        // Phase 2 (NO state lock): encode and write native rows through the
        // collection handles cloned out of phase 1's lock. The handles are
        // Arc-backed and their lazy open is OnceLock/atomic, so concurrent
        // readers are safe. Two commit slots may overlap their Rust encode
        // phases; the store lock guards only setup/validation and
        // publication, while same-collection native mutations serialize
        // inside the collection write lock.
        let profiling = resource_profile::enabled();
        let phase2_start_ns = profiling.then(resource_profile::monotonic_ns).flatten();
        let mut entity_encode = resource_profile::WriteTiming::new();
        let mut entity_write = resource_profile::WriteTiming::new();
        let mut fragment_owners = resource_profile::WriteTiming::new();
        let mut fragment_prepare = resource_profile::WriteTiming::new();
        let mut fragment_write = resource_profile::WriteTiming::new();
        let (entities_handle, fragment_handles) = self.write(|state| {
            assert_usable(state)?;
            Ok((
                state.entities.collection_handle()?,
                state.fragments.collection_handles()?,
            ))
        })?;
        for (position, prep) in &prepared {
            let input = &files[*position];
            for entities in input.entities.chunks(BULK_INGEST_NATIVE_ROW_LIMIT) {
                let docs = entity_encode.measure(profiling, || Entities::prepare(entities))?;
                entity_write.measure(profiling, || {
                    write_docs(
                        &entities_handle,
                        docs,
                        "write entities and canonical fragments",
                    )
                })?;
            }
            let owners =
                fragment_owners.measure(profiling, || Fragments::encode_owners(&input.entities))?;
            let fragment_index = Fragments::fragment_index(&input.entities);
            for entries in input.entries.chunks(BULK_INGEST_NATIVE_ROW_LIMIT) {
                let projections = fragment_prepare.measure(profiling, || {
                    Fragments::prepare_with_owners(
                        input.file,
                        entries,
                        &prep.directories,
                        &owners,
                        &fragment_index,
                    )
                })?;
                for (model, docs) in projections {
                    let collection = fragment_handles.get(&model).ok_or_else(|| {
                        EngineError::invalid_argument(format!(
                            "unknown embedding model {model:?}"
                        ))
                    })?;
                    fragment_write.measure(profiling, || {
                        write_docs(collection, docs, "write model fragments")
                    })?;
                }
            }
        }
        if profiling {
            let phase2_end_ns = resource_profile::monotonic_ns();
            resource_profile::checkpoint(
                "bulk_store_encode_write",
                json!({
                    "start_monotonic_ns": phase2_start_ns,
                    "end_monotonic_ns": phase2_end_ns,
                    "files": prepared.len(),
                    "entity_encode": entity_encode.details(),
                    "entity_write": entity_write.details(),
                    "fragment_owners": fragment_owners.details(),
                    "fragment_prepare": fragment_prepare.details(),
                    "fragment_write": fragment_write.details(),
                }),
            );
        }

        // Phase 3 (state lock, short): graph snapshots, file rows, counters.
        // File rows go last, as before, so a failure above never publishes a
        // file record for rows that were not written.
        self.write(|state| {
            assert_usable(state)?;
            #[cfg(feature = "graph")]
            {
                let mut graph = state.graph.as_mut();
                if graph.is_some() {
                    for (position, prep) in &prepared {
                        graph
                            .as_mut()
                            .expect("graph present checked above")
                            .write_file_graph(
                                files[*position].file.id().get(),
                                &prep.graph,
                                &[],
                            )
                            .map_err(graph_error)?;
                    }
                }
            }
            let file_rows = prepared
                .iter()
                .map(|(_, prep)| {
                    (
                        &prep.completed_file,
                        prep.directories.as_slice(),
                    )
                })
                .collect::<Vec<_>>();
            state.files.write_batch(&file_rows)?;
            state.write_generation = state
                .write_generation
                .wrapping_add(u64::try_from(prepared.len()).unwrap_or(u64::MAX));
            state.writes = state
                .writes
                .saturating_add(u64::try_from(prepared.len()).unwrap_or(u64::MAX));
            state.maintenance.needs_optimize = true;
            state.maintenance.dirty |= DIRTY_FILES | DIRTY_ENTITIES | DIRTY_FRAGMENTS | DIRTY_DIRECTORIES;
            Ok(())
        })?;

        let mut results = results;
        for (position, _) in &prepared {
            results[*position] = Some(Ok(()));
        }
        Ok(results
            .into_iter()
            .map(|result| result.unwrap_or(Ok(())))
            .collect())
    }

    pub(crate) fn mark_file_failed(&self, file: &FileRecord, error: &str) -> EngineResult<()> {
        if self.bulk_ingestion {
            let mut failed = file.clone();
            failed.set_index_status(FileIndexStatus::Failed {
                error: error.to_owned(),
            })?;
            let batch = [BulkIngestFile {
                file: &failed,
                entities: &[],
                entries: &[],
                graph: &FileGraphResult::default(),
            }];
            return self
                .bulk_ingest_files(&batch)?
                .into_iter()
                .next()
                .unwrap_or(Ok(()));
        }
        let mut file = file.clone();
        file.set_index_status(FileIndexStatus::Failed {
            error: error.to_owned(),
        })?;
        self.write(|state| replace_file(state, &file, &[], &[], &FileGraphResult::default()))
    }

    /// Persist why a path carries no indexable text, keeping its snapshot so a
    /// later pass sees it unchanged instead of re-reading and re-reporting it.
    pub(crate) fn mark_file_skipped(&self, file: &FileRecord, reason: &str) -> EngineResult<()> {
        if self.bulk_ingestion {
            let mut skipped = file.clone();
            skipped.set_index_status(FileIndexStatus::Skipped {
                reason: reason.to_owned(),
            })?;
            let batch = [BulkIngestFile {
                file: &skipped,
                entities: &[],
                entries: &[],
                graph: &FileGraphResult::default(),
            }];
            return self
                .bulk_ingest_files(&batch)?
                .into_iter()
                .next()
                .unwrap_or(Ok(()));
        }
        let mut file = file.clone();
        file.set_index_status(FileIndexStatus::Skipped {
            reason: reason.to_owned(),
        })?;
        self.write(|state| replace_file(state, &file, &[], &[], &FileGraphResult::default()))
    }

    pub(crate) fn update_file_snapshot(&self, file: &FileRecord) -> EngineResult<()> {
        self.write(|state| {
            let existing = state.files.fetch(&[file.id()])?.remove(&file.id());
            let valid = existing.as_ref().is_some_and(|existing| {
                existing.index_status().is_indexed()
                    && existing.index_status() == file.index_status()
                    && existing.relative_path() == file.relative_path()
                    && existing.snapshot().size_bytes == file.snapshot().size_bytes
                    && existing.snapshot().content_hash == file.snapshot().content_hash
            });
            if !valid {
                return Err(EngineError::invalid_argument(
                    "snapshot refresh requires the same indexed file, content hash and size",
                ));
            }
            let directories = state.directories.ensure(file.relative_path())?;
            state.write_generation = state.write_generation.wrapping_add(1);
            state.writes = state.writes.saturating_add(1);
            state.maintenance.dirty |= DIRTY_FILES;
            state.files.put(file, &directories)
        })
    }

    pub(crate) fn delete_file(&self, file_id: FileId) -> EngineResult<()> {
        self.write(|state| {
            state.write_generation = state.write_generation.wrapping_add(1);
            state.writes = state.writes.saturating_add(1);
            state.maintenance.needs_optimize = true;
            state.maintenance.dirty = DIRTY_FILES | DIRTY_ENTITIES | DIRTY_FRAGMENTS;
            let old_ids = invalidation_entity_ids(state, file_id)?;
            state.files.mark_deleting(file_id)?;
            #[cfg(feature = "graph")]
            if let Some(graph) = state.graph.as_mut() {
                graph
                    .delete_file_graph(file_id.get(), &old_ids)
                    .map_err(graph_error)?;
            }
            #[cfg(not(feature = "graph"))]
            let _ = &old_ids;
            state.fragments.delete_file(file_id)?;
            state.entities.delete_file(file_id)?;
            state.files.delete(file_id)
        })?;
        Ok(())
    }

    /// Build indexes and compact accepted writes when needed.
    ///
    /// Native fragment maintenance runs outside the store state lock. The
    /// persistent marker remains the crash-retry barrier, and the generation
    /// check preserves optimization debt from writes that arrive while native
    /// work is in flight. Directory/entity/file maintenance stays under the
    /// store lock because those tables still require mutable handles. The
    /// stages run sequentially: the M3-B overlap candidate was rejected after
    /// it increased concurrent-reader latency (see docs/release/BENCHMARK-RESULTS.md).
    pub(crate) fn finalize_writes(&self) -> EngineResult<()> {
        self.finalize_writes_detailed().map(|_| ())
    }

    /// Forces the next finalize to finish every dirty collection now.
    ///
    /// A fresh build is the maintenance opportunity: its writing segments are
    /// what queries open, so a bounded policy must not leave them unsealed.
    pub(crate) fn force_maintenance(&self) -> EngineResult<()> {
        self.write(|state| {
            state.write_generation = state.write_generation.wrapping_add(1);
            state.maintenance.forced = true;
            Ok(())
        })
    }

    /// Same as [`Self::finalize_writes`], also returning each maintenance
    /// stage's wall duration.
    pub(crate) fn finalize_writes_detailed(&self) -> EngineResult<OptimizeStageTimings> {
        if self.read_only {
            return Ok(Vec::new());
        }
        let shared = self.shared()?;
        let _maintenance = shared
            .maintenance
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let work = self.write(|state| {
            if state.maintenance.running {
                return Ok(None);
            }
            if state.maintenance.needs_optimize || state.maintenance.dirty != 0 || state.maintenance.forced {
                state.maintenance.needs_optimize = true;
                state.maintenance.running = true;
                write_record(&state.maintenance.marker, b"")?;
                let fragments =
                    (state.maintenance.dirty & DIRTY_FRAGMENTS != 0).then(|| Arc::clone(&state.fragments));
                return Ok(Some((
                    fragments,
                    state.maintenance.dirty,
                    state.write_generation,
                    state.maintenance.forced,
                )));
            }
            Ok(None)
        })?;
        let Some((fragments, dirty, generation, forced)) = work else {
            return Ok(Vec::new());
        };
        shared.hooks.finalize_gate.pause_after_snapshot();
        let run = self.run_maintenance(&fragments, dirty, forced);
        let (timings, acted, deferred) = match run {
            Ok(run) => (run.timings, run.acted, run.deferred),
            Err(error) => {
                let _ = self.write(|state| {
                    state.maintenance.running = false;
                    Ok::<(), EngineError>(())
                });
                return Err(error);
            }
        };
        self.write(|state| {
            state.maintenance.running = false;
            // The rules live in `maintenance::settle`, where the transition table
            // asserts them: a generation change preserves everything, a deferred
            // bit is re-ORed, and only a run with nothing left clears the marker.
            let settled = maintenance::settle(
                state.maintenance.dirty,
                state.maintenance.forced,
                generation,
                state.write_generation,
                maintenance::RunOutcome { acted, deferred },
            );
            state.maintenance.dirty = settled.dirty;
            state.maintenance.forced = settled.forced;
            if !settled.owes_work {
                fs::remove_file(&state.maintenance.marker).map_err(|error| {
                    io_error("clear pending optimization", &state.maintenance.marker, &error)
                })?;
                state.maintenance.needs_optimize = false;
            } else {
                state.maintenance.needs_optimize = true;
            }
            Ok(())
        })?;
        if deferred.is_some() {
            return Err(EngineError::resource_busy(
                "maintenance action deferred because the machine-wide maintenance lease is busy; retry to settle the durable pending marker",
            ));
        }
        Ok(timings)
    }

    /// Finishes every dirty collection after a fresh build. Unlike the normal
    /// one-action rotation this seals each writing segment and builds every
    /// missing index, so the first query sees a complete index.
    fn finish_forced_maintenance(
        &self,
        fragments: &Option<Arc<Fragments>>,
        dirty: u8,
    ) -> EngineResult<OptimizeStageTimings> {
        let mut timings: OptimizeStageTimings = Vec::new();
        if let Some(fragments) = fragments {
            resource_profile::snapshot("fragment_seal_start", json!({}));
            let started = Instant::now();
            optimize_with_backoff(|| fragments.seal_all())?;
            timings.push(("index_forced_seal_fragments".to_owned(), started.elapsed()));
            resource_profile::snapshot(
                "fragment_seal_end",
                json!({"elapsed_us": started.elapsed().as_micros()}),
            );
            resource_profile::snapshot("fragment_index_build_start", json!({}));
            let started = Instant::now();
            optimize_with_backoff(|| fragments.build_indexes())?;
            let elapsed = started.elapsed();
            timings.push(("index_forced_build_fragment_indexes".to_owned(), elapsed));
            resource_profile::snapshot(
                "fragment_index_build_end",
                json!({"elapsed_us": elapsed.as_micros()}),
            );
        }
        resource_profile::snapshot("scalar_seal_start", json!({}));
        let started = Instant::now();
        self.write(|state| {
            if dirty & DIRTY_DIRECTORIES != 0 {
                state.directories.seal()?;
            }
            if dirty & DIRTY_ENTITIES != 0 {
                state.entities.seal()?;
            }
            if dirty & DIRTY_FILES != 0 {
                state.files.seal()?;
            }
            Ok(())
        })?;
        timings.push(("index_forced_seal_scalars".to_owned(), started.elapsed()));
        resource_profile::snapshot(
            "scalar_seal_end",
            json!({"elapsed_us": started.elapsed().as_micros()}),
        );
        resource_profile::snapshot("scalar_index_build_start", json!({}));
        let started = Instant::now();
        self.write(|state| {
            if dirty & DIRTY_DIRECTORIES != 0 {
                state.directories.build_indexes()?;
            }
            if dirty & DIRTY_ENTITIES != 0 {
                state.entities.build_indexes()?;
            }
            if dirty & DIRTY_FILES != 0 {
                state.files.build_indexes()?;
            }
            Ok(())
        })?;
        timings.push((
            "index_forced_build_scalar_indexes".to_owned(),
            started.elapsed(),
        ));
        resource_profile::snapshot(
            "scalar_index_build_end",
            json!({"elapsed_us": started.elapsed().as_micros()}),
        );
        Ok(timings)
    }

    /// Flushes every dirty collection, then runs at most one planned action.
    fn run_maintenance(
        &self,
        fragments: &Option<Arc<Fragments>>,
        dirty: u8,
        forced: bool,
    ) -> EngineResult<MaintenanceRun> {
        let hooks = self.shared()?.hooks.clone();
        let mut timings: OptimizeStageTimings = Vec::new();

        if let Some(fragments) = fragments {
            if dirty & DIRTY_FRAGMENTS != 0 {
                let started = Instant::now();
                fragments.flush()?;
                timings.push(("index_flush_fragments".to_owned(), started.elapsed()));
            }
        }
        let flush_started = Instant::now();
        self.write(|state| {
            if dirty & DIRTY_DIRECTORIES != 0 {
                state.directories.flush()?;
            }
            if dirty & DIRTY_ENTITIES != 0 {
                state.entities.flush()?;
            }
            if dirty & DIRTY_FILES != 0 {
                state.files.flush()?;
            }
            Ok(())
        })?;
        timings.push(("index_flush_scalars".to_owned(), flush_started.elapsed()));

        if forced {
            timings.extend(self.finish_forced_maintenance(fragments, dirty)?);
            return Ok(MaintenanceRun {
                timings,
                acted: dirty,
                deferred: None,
            });
        }

        let config = self.read(|state| Ok(state.maintenance_config.clone()))?;
        let mut candidates: Vec<PlanCandidate> = Vec::new();
        if let Some(fragments) = fragments {
            for (name, plan, actual_cap) in fragments.plans()? {
                candidates.push(PlanCandidate {
                    collection: CollectionRef::Fragments(name.clone()),
                    plan,
                    segment_cap_docs: effective_segment_cap(actual_cap, config.as_ref(), &name, hooks.segment_cap_override)?,
                });
            }
        }
        let scalars = self.write(|state| {
            let mut out = Vec::new();
            if dirty & DIRTY_ENTITIES != 0 {
                let (plan, actual_cap) = state.entities.maintenance_plan()?;
                out.push(PlanCandidate {
                    collection: CollectionRef::Entities,
                    plan,
                    segment_cap_docs: effective_segment_cap(
                        actual_cap,
                        state.maintenance_config.as_ref(),
                        "entities",
                        hooks.segment_cap_override,
                    )?,
                });
            }
            if dirty & DIRTY_FILES != 0 {
                let (plan, actual_cap) = state.files.maintenance_plan()?;
                out.push(PlanCandidate {
                    collection: CollectionRef::Files,
                    plan,
                    segment_cap_docs: effective_segment_cap(
                        actual_cap,
                        state.maintenance_config.as_ref(),
                        "files",
                        hooks.segment_cap_override,
                    )?,
                });
            }
            if dirty & DIRTY_DIRECTORIES != 0 {
                let (plan, actual_cap) = state.directories.maintenance_plan()?;
                out.push(PlanCandidate {
                    collection: CollectionRef::Directories,
                    plan,
                    segment_cap_docs: effective_segment_cap(
                        actual_cap,
                        state.maintenance_config.as_ref(),
                        "directories",
                        hooks.segment_cap_override,
                    )?,
                });
            }
            Ok(out)
        })?;
        candidates.extend(scalars);

        let cursor_path =
            self.write(|state| Ok(state.maintenance.marker.with_file_name("gc.cursor")))?;
        let cursor = std::fs::read(&cursor_path)
            .ok()
            .and_then(|bytes| bytes.first().copied())
            .map(usize::from)
            .unwrap_or(0);
        let actions: Vec<Option<MaintenanceAction>> = candidates
            .iter()
            .map(|candidate| {
                decide_maintenance_with_policy(
                    &candidate.plan,
                    candidate.segment_cap_docs,
                    gc_policy(config.as_ref(), candidate.segment_cap_docs, hooks.segment_cap_override),
                )
            })
            .collect();
        // SEAL outranks everything and stays in fixed order; otherwise rotate
        // so a busy collection cannot starve the others.
        let chosen_index = actions
            .iter()
            .position(|action| matches!(action, Some(MaintenanceAction::Seal)))
            .or_else(|| {
                if candidates.is_empty() {
                    return None;
                }
                let start = cursor % candidates.len();
                (0..candidates.len())
                    .map(|offset| (start + offset) % candidates.len())
                    .find(|index| actions[*index].is_some())
            });
        let chosen = chosen_index.map(|index| {
            (
                actions[index]
                    .as_ref()
                    .map_or(0, MaintenanceAction::priority),
                PlanAction {
                    collection: candidates[index].collection.clone(),
                    action: actions[index].as_ref().expect("action").clone(),
                    segment_cap_docs: candidates[index].segment_cap_docs,
                },
            )
        });
        if let Some(index) = chosen_index {
            let next = u8::try_from((index + 1) % candidates.len()).unwrap_or(0);
            let _ = std::fs::write(&cursor_path, [next]);
        }

        let Some((_, action)) = chosen else {
            // Everything was flushed and no collection needs an action.
            return Ok(MaintenanceRun {
                timings,
                acted: dirty,
                deferred: None,
            });
        };

        // The process-wide lease limits native maintenance actions only. Flush,
        // forced fresh-build sealing, and settling a no-action pass are local
        // correctness work and must not be skipped when another workspace acts.
        let Some(_lease) = MaintenanceLease::try_acquire(hooks.lease_mode) else {
            let retained = action.collection.bit();
            return Ok(MaintenanceRun {
                timings,
                acted: dirty & !retained,
                deferred: Some(retained),
            });
        };

        hooks.optimize.run("injected dirty optimize failure")?;
        let started = Instant::now();
        let result = match (&action.collection, &action.action) {
            (CollectionRef::Fragments(_name), MaintenanceAction::Seal) => fragments
                .as_ref()
                .ok_or_else(|| EngineError::internal("fragment collections are not open"))
                .and_then(|fragments| optimize_with_backoff(|| fragments.seal_all())),
            (CollectionRef::Fragments(_name), MaintenanceAction::BuildIndexes) => fragments
                .as_ref()
                .ok_or_else(|| EngineError::internal("fragment collections are not open"))
                .and_then(|fragments| optimize_with_backoff(|| fragments.build_indexes())),
            (
                CollectionRef::Fragments(name),
                MaintenanceAction::Evacuate(ids) | MaintenanceAction::Consolidate(ids),
            ) => fragments
                .as_ref()
                .ok_or_else(|| EngineError::internal("fragment collections are not open"))
                .and_then(|fragments| {
                    optimize_with_backoff(|| {
                        fragments.optimize_segments(name, ids, action.segment_cap_docs)
                    })
                }),
            (CollectionRef::Entities, operation) => optimize_with_backoff(|| match operation {
                MaintenanceAction::Seal => self.write(|state| state.entities.seal()),
                MaintenanceAction::BuildIndexes => {
                    self.write(|state| state.entities.build_indexes())
                }
                MaintenanceAction::Evacuate(ids) | MaintenanceAction::Consolidate(ids) => self
                    .write(|state| {
                        state
                            .entities
                            .optimize_segments(ids, action.segment_cap_docs)
                    }),
            }),
            (CollectionRef::Files, operation) => optimize_with_backoff(|| match operation {
                MaintenanceAction::Seal => self.write(|state| state.files.seal()),
                MaintenanceAction::BuildIndexes => self.write(|state| state.files.build_indexes()),
                MaintenanceAction::Evacuate(ids) | MaintenanceAction::Consolidate(ids) => {
                    self.write(|state| state.files.optimize_segments(ids, action.segment_cap_docs))
                }
            }),
            (CollectionRef::Directories, operation) => optimize_with_backoff(|| match operation {
                MaintenanceAction::Seal => self.write(|state| state.directories.seal()),
                MaintenanceAction::BuildIndexes => {
                    self.write(|state| state.directories.build_indexes())
                }
                MaintenanceAction::Evacuate(ids) | MaintenanceAction::Consolidate(ids) => self
                    .write(|state| {
                        state
                            .directories
                            .optimize_segments(ids, action.segment_cap_docs)
                    }),
            }),
        };
        timings.push((
            format!("index_optimize_{}", action.collection.label()),
            started.elapsed(),
        ));
        match result {
            Ok(()) => Ok(MaintenanceRun {
                timings,
                acted: dirty,
                deferred: None,
            }),
            Err(error) if is_iterator_exclusion(&error) => {
                timings.push(("index_optimize_deferred".to_owned(), Duration::ZERO));
                let bit = action.collection.bit();
                Ok(MaintenanceRun {
                    timings,
                    acted: dirty & !bit,
                    deferred: Some(bit),
                })
            }
            Err(error) => Err(error),
        }
    }

    /// Test probe: acquire and release the state lock without touching the
    /// maintenance gate or any native iterator.
    #[cfg(test)]
    pub(crate) fn probe_state_lock(&self) -> EngineResult<()> {
        self.read(|_| Ok(()))
    }

    #[cfg(test)]
    fn finalize_writes_with(
        &self,
        optimize: impl FnOnce(&mut StoreState) -> EngineResult<()>,
    ) -> EngineResult<()> {
        if self.read_only {
            return Ok(());
        }
        self.write(|state| {
            // Also finish indexes created by versions that only flushed writes.
            if state.maintenance.needs_optimize || state.fragments.needs_optimize()? {
                state.maintenance.needs_optimize = true;
                // Fragments can finish before another collection fails. Persist retry
                // intent before starting any worker so reopening retains that work.
                write_record(&state.maintenance.marker, b"")?;
                optimize(state)?;
                fs::remove_file(&state.maintenance.marker).map_err(|error| {
                    io_error("clear pending optimization", &state.maintenance.marker, &error)
                })?;
                // A crash before this removal persists can only cause a safe extra retry.
                state.maintenance.needs_optimize = false;
                state.maintenance.dirty = 0;
            }
            Ok(())
        })
    }

    pub(crate) fn close(&self) -> EngineResult<()> {
        if self.read_only {
            let mut lease = self
                .shared
                .lock()
                .map_err(|_| EngineError::internal("storage lease lock was poisoned"))?;
            let _ = lease.take();
            return Ok(());
        }
        // Do not hold the lease lock while waiting: finalize_writes needs the
        // same lock to reacquire the state mutex and clear `optimizing`.
        let shared = {
            let lease = self
                .shared
                .lock()
                .map_err(|_| EngineError::internal("storage lease lock was poisoned"))?;
            lease.as_ref().cloned()
        };
        let Some(shared) = shared else {
            return Ok(());
        };
        let mut state = lock_state(&shared)?;
        // Native fragment maintenance may be outside the state lock. Wait for it
        // before flushing or releasing the storage lease.
        while state.maintenance.running {
            drop(state);
            std::thread::yield_now();
            state = lock_state(&shared)?;
        }
        drop(state);
        // Serialize the final flush through the lease. A concurrent close may
        // have won the race; in that case it owns the flush.
        let mut lease = self
            .shared
            .lock()
            .map_err(|_| EngineError::internal("storage lease lock was poisoned"))?;
        let Some(shared) = lease.take() else {
            return Ok(());
        };
        let mut state = lock_state(&shared)?;
        // Reject a write that acquired its Arc before close but is still waiting
        // for this lock. A successful close commits every accepted write.
        state.closed = true;
        // A session that accepted no write and owes no maintenance has nothing
        // to flush; skipping it leaves the native collections byte-identical.
        // A session that closes with pending maintenance must leave the debt
        // durable so a reopened store finishes the indexes instead of leaving
        // an unindexed writing segment forever.
        if state.maintenance.dirty != 0 || state.maintenance.needs_optimize {
            write_record(&state.maintenance.marker, b"")?;
        }
        let flush_result = if state.writes == 0 && state.maintenance.dirty == 0 && !state.maintenance.needs_optimize {
            Ok(())
        } else {
            flush(&state)
        };
        #[cfg(feature = "graph")]
        let graph_close = state
            .graph
            .take()
            .map_or(Ok(()), |graph| graph.close().map_err(graph_error));
        #[cfg(not(feature = "graph"))]
        let graph_close: EngineResult<()> = Ok(());
        let result = flush_result.and(graph_close);
        if result.is_ok() && !shared.read_only && (state.writes > 0 || state.maintenance.dirty != 0) {
            // Collections are already open, so this is the cheap half of the
            // probe (row reads plus the native handles the session just used).
            // Only a session that could have changed storage re-records trust.
            let verified = state
                .files
                .list()
                .and_then(|_| state.directories.load())
                .and_then(|_| state.fragments.verify_storage());
            match verified {
                Ok(()) => {
                    if let Err(error) = crate::storage::health::write(&shared.path) {
                        tracing::warn!(%error, "could not record verified storage state");
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "storage did not verify after writing; no trust record");
                }
            }
        }
        result
    }
}

struct MaintenanceRun {
    timings: OptimizeStageTimings,
    /// Dirty collection bits that have been flushed/settled and may be cleared.
    acted: u8,
    /// Collection bit whose selected native action was deferred; keep it dirty.
    deferred: Option<u8>,
}

struct PlanCandidate {
    collection: CollectionRef,
    plan: zg_zvec_fp16::MaintenancePlan,
    segment_cap_docs: u64,
}

#[derive(Debug, Clone)]
enum CollectionRef {
    Fragments(String),
    Entities,
    Files,
    Directories,
}

impl CollectionRef {
    fn bit(&self) -> u8 {
        match self {
            Self::Fragments(_) => DIRTY_FRAGMENTS,
            Self::Entities => DIRTY_ENTITIES,
            Self::Files => DIRTY_FILES,
            Self::Directories => DIRTY_DIRECTORIES,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Fragments(_) => "fragments",
            Self::Entities => "entities",
            Self::Files => "files",
            Self::Directories => "directories",
        }
    }
}

#[derive(Debug)]
struct PlanAction {
    collection: CollectionRef,
    action: MaintenanceAction,
    segment_cap_docs: u64,
}

#[derive(Debug, Clone)]
enum MaintenanceAction {
    Seal,
    BuildIndexes,
    Evacuate(Vec<u64>),
    Consolidate(Vec<u64>),
}

impl MaintenanceAction {
    fn priority(&self) -> u8 {
        match self {
            Self::Seal => 3,
            Self::BuildIndexes => 2,
            Self::Evacuate(_) => 1,
            Self::Consolidate(_) => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GcPolicy {
    min_garbage: f64,
    min_efficiency: f64,
    budget_docs: u64,
}

fn gc_policy(config: Option<&MaintenanceConfig>, cap: u64, test_override_cap: u64) -> GcPolicy {
    let test_override = test_override_cap > 0;
    GcPolicy {
        min_garbage: config.map_or(0.40, MaintenanceConfig::gc_min_garbage),
        min_efficiency: config.map_or(0.50, MaintenanceConfig::gc_min_efficiency),
        budget_docs: if test_override {
            cap
        } else {
            config.map_or(cap, MaintenanceConfig::gc_budget_docs)
        },
    }
}

fn effective_segment_cap(
    actual_cap: u64,
    config: Option<&MaintenanceConfig>,
    collection: &str,
    override_cap: u64,
) -> EngineResult<u64> {
    if override_cap > 0 {
        return Ok(override_cap);
    }
    if let Some(config) = config
        && actual_cap != config.segment_max_docs()
    {
        return Err(EngineError::index_incompatible(format!(
            "collection {collection} has native segment cap {actual_cap}, but workspace maintenanceConfig records {}; rebuild the index to change caps",
            config.segment_max_docs(),
        )));
    }
    Ok(actual_cap)
}

fn decide_maintenance_with_policy(
    plan: &zg_zvec_fp16::MaintenancePlan,
    cap: u64,
    policy: GcPolicy,
) -> Option<MaintenanceAction> {
    if plan.writing_docs >= cap {
        return Some(MaintenanceAction::Seal);
    }
    if plan
        .segments
        .iter()
        .any(|segment| !segment.vector_index_ready)
    {
        return Some(MaintenanceAction::BuildIndexes);
    }
    let budget = policy.budget_docs;
    let target = dynamic_target(plan, cap);
    let mut eligible: Vec<(f64, &zg_zvec_fp16::MaintenanceSegment)> = plan
        .segments
        .iter()
        .filter(|segment| segment.physical_docs > 0)
        .filter_map(|segment| {
            if segment.live_docs >= segment.physical_docs {
                return None;
            }
            let garbage = 1.0 - segment.live_docs as f64 / segment.physical_docs as f64;
            let efficiency = garbage / ((1.0 - garbage) * 1.3);
            (garbage >= policy.min_garbage && efficiency >= policy.min_efficiency)
                .then_some((efficiency, segment))
        })
        .collect();
    eligible.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut ids = Vec::new();
    let mut used = 0_u64;
    for (_, segment) in eligible {
        if segment.physical_docs <= budget.saturating_sub(used) {
            ids.push(segment.id as u64);
            used += segment.physical_docs;
        }
    }
    if !ids.is_empty() {
        return Some(MaintenanceAction::Evacuate(ids));
    }
    if plan.segments.len() > target {
        let mut by_size: Vec<_> = plan
            .segments
            .iter()
            .filter(|segment| segment.physical_docs > 0)
            .collect();
        by_size.sort_by_key(|segment| segment.physical_docs);
        let want = plan.segments.len() - target + 1;
        let mut ids = Vec::new();
        let mut used = 0_u64;
        for segment in by_size {
            if ids.len() >= want {
                break;
            }
            if segment.physical_docs <= budget.saturating_sub(used) {
                ids.push(segment.id as u64);
                used += segment.physical_docs;
            }
        }
        if ids.len() >= 2 {
            return Some(MaintenanceAction::Consolidate(ids));
        }
    }
    None
}

fn dynamic_target(plan: &zg_zvec_fp16::MaintenancePlan, cap: u64) -> usize {
    let live: u64 = plan.segments.iter().map(|segment| segment.live_docs).sum();
    let base = usize::try_from(live.div_ceil(cap.max(1)))
        .unwrap_or(usize::MAX)
        .max(1);
    (base + base.div_ceil(4).max(2)).clamp(2, 64)
}

struct MaintenanceLease {
    _process: Option<std::sync::MutexGuard<'static, ()>>,
    _file: Option<std::fs::File>,
}

static MAINTENANCE_PROCESS_LEASE: std::sync::OnceLock<std::sync::Mutex<()>> =
    std::sync::OnceLock::new();

impl MaintenanceLease {
    fn try_acquire(mode: MaintenanceLeaseMode) -> Option<Self> {
        match mode {
            #[cfg(test)]
            MaintenanceLeaseMode::Busy => return None,
            MaintenanceLeaseMode::Bypass => {
                return Some(Self {
                    _process: None,
                    _file: None,
                });
            }
            MaintenanceLeaseMode::Acquire => {}
        }
        let mutex = MAINTENANCE_PROCESS_LEASE.get_or_init(|| std::sync::Mutex::new(()));
        let process = mutex.try_lock().ok()?;
        let file = lock_maintenance_file()?;
        Some(Self {
            _process: Some(process),
            _file: Some(file),
        })
    }
}

fn lock_maintenance_file() -> Option<std::fs::File> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    let directory = base.join("zvec-grep");
    fs::create_dir_all(&directory).ok()?;
    let file = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(directory.join("maintenance.lock"))
        .ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(_) => None,
    }
}

fn optimize_with_backoff(mut operation: impl FnMut() -> EngineResult<()>) -> EngineResult<()> {
    let mut delay = Duration::from_millis(25);
    loop {
        match operation() {
            Ok(()) => return Ok(()),
            Err(error) if is_iterator_exclusion(&error) && delay <= Duration::from_millis(100) => {
                std::thread::sleep(delay);
                delay *= 2;
            }
            Err(error) => return Err(error),
        }
    }
}

fn open_tables(
    path: &Path,
    schema: &[EmbeddingModelInfo],
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
    hooks: &StoreHooks,
) -> EngineResult<(Files, Directories, Entities, Arc<Fragments>)> {
    Ok((
        Files::open_with_segment_cap(path, read_only, segment_max_docs, enable_wal)?,
        Directories::open_with_segment_cap(path, read_only, segment_max_docs, enable_wal)?,
        Entities::open_with_segment_cap(path, read_only, segment_max_docs, enable_wal)?,
        Arc::new(Fragments::open_with_segment_cap(
            path,
            schema,
            read_only,
            segment_max_docs,
            enable_wal,
            Arc::clone(&hooks.optimize),
        )?),
    ))
}

fn recover_wal(
    path: &Path,
    options: WorkspaceIndexStorageOptions,
    shared_lock: File,
) -> EngineResult<(File, Vec<EmbeddingModelInfo>)> {
    // Keep the caller's workspace read lock to prevent publication, but release
    // shared storage access before acquiring the exclusive recovery lock.
    drop(shared_lock);
    let recovery_lock = acquire_storage_lock(path, false)?;
    let schema = load_schema(path, options.clone())?;
    for collection in collection_names(&schema) {
        recover_collection(&path.join(collection))?;
    }
    drop(recovery_lock);

    // Read sessions must retain a shared, not exclusive, lock after recovery.
    prepare_storage(path, options)
}

#[cfg(test)]
fn optimize_collections(
    operations: [&(dyn Fn() -> EngineResult<()> + Sync); 4],
) -> EngineResult<()> {
    std::thread::scope(|scope| {
        let workers = operations.map(|optimize| scope.spawn(optimize));
        let mut result = Ok(());
        // Keep the store locked until every collection settles, even after an error.
        for worker in workers {
            let next = worker.join().unwrap_or_else(|_| {
                Err(EngineError::internal("collection optimize worker panicked"))
            });
            result = result.and(next);
        }
        result
    })
}

// Cross-table writes stay under the store's single writer lock.
fn replace_file(
    state: &mut StoreState,
    file: &FileRecord,
    entities: &[Entity],
    entries: &[IndexedFragment],
    graph: &FileGraphResult,
) -> EngineResult<()> {
    #[cfg(feature = "graph")]
    if state.graph.is_none()
        && (!graph.nodes.is_empty() || !graph.edges.is_empty() || !graph.pending_refs.is_empty())
    {
        return Err(graph_disabled());
    }
    #[cfg(not(feature = "graph"))]
    if !graph.nodes.is_empty() || !graph.edges.is_empty() || !graph.pending_refs.is_empty() {
        return Err(graph_disabled());
    }
    state.write_generation = state.write_generation.wrapping_add(1);
    state.writes = state.writes.saturating_add(1);
    state.files.validate(file)?;
    state.entities.validate_ownership(entities, file.id())?;
    state.fragments.validate_ownership(entries, file.id())?;
    let existing = state.files.fetch(&[file.id()])?.remove(&file.id());
    let path_changed = existing
        .as_ref()
        .is_none_or(|old| old.relative_path() != file.relative_path());
    state.maintenance.needs_optimize = true;
    state.maintenance.dirty = DIRTY_FILES | DIRTY_ENTITIES | DIRTY_FRAGMENTS;
    if existing.is_none() || path_changed {
        state.maintenance.dirty |= DIRTY_DIRECTORIES;
    }
    let directories = state.directories.ensure(file.relative_path())?;
    // Encode all replacements before changing any previous rows. Stable IDs let
    // us retain unchanged canonical entities and model projections while
    // deleting only records no longer present in the new file snapshot.
    let mut fragment_docs = Fragments::prepare(file, entities, entries, &directories)?;
    let old_entity_ids = state.entities.list_ids_for_file(file.id())?;
    let old_entity_set: HashSet<_> = old_entity_ids.iter().cloned().collect();
    let new_entity_set: HashSet<_> = entities
        .iter()
        .map(|entity| entity.id().as_str().to_owned())
        .collect();
    let common_entity_ids = entities
        .iter()
        .filter(|entity| old_entity_set.contains(entity.id().as_str()))
        .map(|entity| entity.id().clone())
        .collect::<Vec<_>>();
    let old_entities = state.entities.fetch(&common_entity_ids)?;
    let unchanged_entities: HashSet<_> = entities
        .iter()
        .filter(|entity| old_entities.get(entity.id()) == Some(*entity))
        .map(|entity| entity.id().as_str().to_owned())
        .collect();
    let changed_entities = entities
        .iter()
        .filter(|entity| !unchanged_entities.contains(entity.id().as_str()))
        .cloned()
        .collect::<Vec<_>>();
    let entity_docs = Entities::prepare(&changed_entities)?;
    let stale_entity_ids = old_entity_ids
        .iter()
        .filter(|id| !new_entity_set.contains(*id))
        .cloned()
        .collect::<Vec<_>>();

    let old_fragment_ids = state.fragments.list_ids_for_file(file.id())?;
    let current_fragment_ids: BTreeMap<String, HashSet<String>> =
        entries.iter().fold(BTreeMap::new(), |mut by_model, entry| {
            by_model
                .entry(entry.model.clone())
                .or_default()
                .insert(entry.fragment_id.as_str().to_owned());
            by_model
        });
    let reusable_ids = if path_changed {
        BTreeMap::new()
    } else {
        entries.iter().filter(|entry| entry.vector_reused).fold(
            BTreeMap::<String, HashSet<String>>::new(),
            |mut by_model, entry| {
                by_model
                    .entry(entry.model.clone())
                    .or_default()
                    .insert(entry.fragment_id.as_str().to_owned());
                by_model
            },
        )
    };
    state
        .fragments
        .retain_unchanged(&mut fragment_docs, &reusable_ids)?;
    let stale_fragment_ids: BTreeMap<String, Vec<String>> = old_fragment_ids
        .into_iter()
        .map(|(model, old_ids)| {
            let new_ids = current_fragment_ids.get(&model);
            let stale = old_ids
                .into_iter()
                .filter(|id| !new_ids.is_some_and(|ids| ids.contains(id)))
                .collect();
            (model, stale)
        })
        .collect();
    let _old_ids = old_entity_ids;
    let mut unfinished = file.clone();
    unfinished.set_index_status(FileIndexStatus::NotIndexed)?;
    state.files.put(&unfinished, &directories)?;
    // zvec writes are durable on success: record retry intent before advancing SQLite.
    #[cfg(feature = "graph")]
    if let Some(storage) = state.graph.as_mut() {
        storage
            .write_file_graph(file.id().get(), graph, &_old_ids)
            .map_err(graph_error)?;
    }
    state.entities.delete_ids(&stale_entity_ids)?;
    state.entities.write(entity_docs)?;
    state.fragments.write(fragment_docs)?;
    state.fragments.delete_ids(&stale_fragment_ids)?;
    // Indexed is the publication marker: all content must already be durable.
    state.files.put(file, &directories)
}

fn invalidation_entity_ids(state: &StoreState, file_id: FileId) -> EngineResult<Vec<String>> {
    #[cfg(feature = "graph")]
    {
        let Some(graph) = state.graph.as_ref() else {
            return Ok(Vec::new());
        };
        // An empty graph has no incoming relationships to invalidate. Avoid a
        // canonical entity scan on every file while extractors produce no graph.
        if graph.is_empty().map_err(graph_error)? {
            return Ok(Vec::new());
        }
        state.entities.list_ids_for_file(file_id)
    }
    #[cfg(not(feature = "graph"))]
    {
        let _ = (state, file_id);
        Ok(Vec::new())
    }
}

fn graph_disabled() -> EngineError {
    EngineError::unsupported("graph indexing is disabled")
}

#[cfg(feature = "graph")]
fn graph_error(error: graph::Error) -> EngineError {
    match error {
        graph::Error::InvalidInput(message) => EngineError::invalid_argument(message),
        error => EngineError::storage_failure(format!("workspace graph operation failed: {error}")),
    }
}

fn load_search_hits(
    state: &StoreState,
    hits: &[StorageSearchHit],
) -> EngineResult<StoredSearchData> {
    // Dedup by borrowed identity first so a repeated hit entity costs no
    // `EntityId` clone; only first sightings are owned for the fetch.
    let mut seen_entities = HashSet::new();
    let mut entity_ids = Vec::new();
    for hit in hits {
        if seen_entities.insert(&hit.entity_id) {
            entity_ids.push(hit.entity_id.clone());
        }
    }
    let mut seen_files = HashSet::new();
    let mut file_ids = Vec::new();
    for hit in hits {
        if seen_files.insert(hit.file_id) {
            file_ids.push(hit.file_id);
        }
    }
    let stored_entities = state.entities.fetch(&entity_ids)?;
    // One shared `Arc<FileRecord>` per distinct file (F11), instead of a
    // full clone for every entity that references the file.
    let files = state
        .files
        .fetch(&file_ids)?
        .into_iter()
        .map(|(id, file)| (id, Arc::new(file)))
        .collect::<HashMap<_, _>>();
    let mut entities = HashMap::new();
    let mut fragment_index = HashMap::new();
    for entity in stored_entities.into_values() {
        // A replacement or deletion can stop between collection writes.
        let Some(file) = files.get(&entity.file_id()) else {
            continue;
        };
        let entity_id = entity.id().clone();
        for (index, fragment) in entity.fragments().iter().enumerate() {
            if fragment_index
                .insert(fragment.id.as_str().to_owned(), (entity_id.clone(), index))
                .is_some()
            {
                return Err(corrupt("duplicate canonical fragment identity"));
            }
        }
        entities.insert(
            entity_id,
            StoredEntity {
                entity,
                file: Arc::clone(file),
            },
        );
    }
    for hit in hits {
        if let Some(owner) = entities.get(&hit.entity_id)
            && owner.file.id() != hit.file_id
        {
            return Err(corrupt("search identities differ from their stored entity"));
        }
    }
    Ok(StoredSearchData {
        entities,
        fragment_index,
    })
}

fn flush(state: &StoreState) -> EngineResult<()> {
    state.directories.flush()?;
    state.entities.flush()?;
    state.fragments.flush()?;
    state.files.flush()
}

fn assert_usable(state: &StoreState) -> EngineResult<()> {
    if state.closed {
        return Err(EngineError::resource_closed("workspace storage is closed"));
    }
    Ok(())
}

fn validate_batch(
    file: &FileRecord,
    entities: &[Entity],
    entries: &[IndexedFragment],
    schema: &[EmbeddingModelInfo],
) -> EngineResult<()> {
    let mut entity_ids = HashSet::new();
    let mut fragment_ids = HashSet::new();
    for entity in entities {
        if entity.file_id() != file.id() {
            return Err(EngineError::invalid_argument(
                "entity belongs to a different file",
            ));
        }
        if !entity_ids.insert(entity.id()) {
            return Err(EngineError::invalid_argument("duplicate entity id"));
        }
        for fragment in entity.fragments() {
            if !fragment_ids.insert(&fragment.id) {
                return Err(EngineError::invalid_argument("duplicate fragment id"));
            }
        }
    }
    fragments::validate_projections(entities, entries)?;
    for entry in entries {
        validate_vector(&entry.vector, model_schema(schema, &entry.model)?)?;
    }
    Ok(())
}

fn model_schema<'a>(
    schemas: &'a [EmbeddingModelInfo],
    model: &str,
) -> EngineResult<&'a EmbeddingModelInfo> {
    schemas
        .iter()
        .find(|schema| schema.model().reference() == model)
        .ok_or_else(|| EngineError::invalid_argument(format!("unknown embedding model {model:?}")))
}

fn validate_vector(vector: &[f32], schema: &EmbeddingModelInfo) -> EngineResult<()> {
    if vector.len() != schema.dimension() || vector.iter().any(|value| !value.is_finite()) {
        return Err(EngineError::invalid_argument(format!(
            "expected a finite {}-dimensional vector, got {} values",
            schema.dimension(),
            vector.len()
        )));
    }
    Ok(())
}

fn collection_names(schema: &[EmbeddingModelInfo]) -> impl Iterator<Item = String> + '_ {
    [
        "files".to_owned(),
        "directories".to_owned(),
        "entities".to_owned(),
    ]
    .into_iter()
    .chain(schema.iter().map(fragments::fragment_collection_name))
}

pub(crate) fn load_schema(
    path: &Path,
    options: WorkspaceIndexStorageOptions,
) -> EngineResult<Vec<EmbeddingModelInfo>> {
    let descriptor = path.join("schema.json");
    if file_exists(&descriptor)? {
        let schema = read_json::<SchemaRecord>(&descriptor)
            .map_err(|error| {
                EngineError::storage_failure(format!(
                    "unsupported or invalid storage schema: {error}; rebuild the index"
                ))
            })?
            .embeddings()?;
        if let WorkspaceIndexStorageOptions::ReadWrite { embeddings, .. } = &options {
            if schema.len() != embeddings.len() {
                return Err(EngineError::invalid_argument(
                    "embedding model set changed; rebuild the index",
                ));
            }
            for stored in &schema {
                let current =
                    model_schema(embeddings, &stored.model().reference()).map_err(|_| {
                        EngineError::invalid_argument(
                            "embedding model set changed; rebuild the index",
                        )
                    })?;
                stored.ensure_index_compatible(current).map_err(|error| {
                    error.with_help("Rebuild the index with `zg --index --rebuild`.")
                })?;
            }
        }
        for collection in collection_names(&schema) {
            let collection_path = path.join(&collection);
            if !directory_exists(&collection_path)? {
                return Err(EngineError::storage_failure(format!(
                    "index collection {collection} is missing; rebuild the index"
                )));
            }
        }
        return Ok(schema);
    }
    if fs::read_dir(path)
        .map_err(|error| io_error("inspect storage directory", path, &error))?
        .find(|entry| {
            entry
                .as_ref()
                .map_or(true, |entry| entry.file_name() != "storage.lock")
        })
        .transpose()
        .map_err(|error| io_error("inspect storage entry", path, &error))?
        .is_some()
    {
        return Err(EngineError::storage_failure(
            "existing workspace storage is missing its schema; rebuild the index",
        ));
    }
    let WorkspaceIndexStorageOptions::ReadWrite { embeddings, .. } = options else {
        return Err(EngineError::not_found(
            "workspace storage schema does not exist",
        ));
    };
    validate_models(&embeddings)?;
    write_record(
        &descriptor,
        &serde_json::to_vec(&SchemaRecord::new(&embeddings)).map_err(|error| json_error(&error))?,
    )?;
    Ok(embeddings)
}

fn registry() -> EngineResult<MutexGuard<'static, HashMap<PathBuf, Weak<SharedStore>>>> {
    let mut stores = STORES
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| EngineError::internal("storage registry lock was poisoned"))?;
    stores.retain(|_, store| store.strong_count() != 0);
    Ok(stores)
}

fn lock_state(shared: &SharedStore) -> EngineResult<MutexGuard<'_, StoreState>> {
    shared
        .state
        .lock()
        .map_err(|_| EngineError::internal("workspace storage lock was poisoned"))
}

fn prepare_storage(
    path: &Path,
    options: WorkspaceIndexStorageOptions,
) -> EngineResult<(File, Vec<EmbeddingModelInfo>)> {
    let lock = acquire_storage_lock(path, options.is_read_only())?;
    Ok((lock, load_schema(path, options)?))
}

fn acquire_storage_lock(home: &Path, shared: bool) -> EngineResult<File> {
    let path = home.join("storage.lock");
    reject_symlink(&path)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|error| io_error("open storage lock", &path, &error))?;
    let result = if shared {
        file.try_lock_shared()
    } else {
        file.try_lock()
    };
    result.map_err(|error| storage_lock_error(home, error))?;
    Ok(file)
}

fn storage_lock_error(home: &Path, error: std::fs::TryLockError) -> EngineError {
    match error {
        std::fs::TryLockError::WouldBlock => EngineError::resource_busy(format!(
            "workspace storage is locked by another reader or writer: {}",
            home.display()
        )),
        std::fs::TryLockError::Error(error) => io_error("lock workspace storage", home, &error),
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> EngineResult<T> {
    let bytes = fs::read(path).map_err(|error| io_error("read storage record", path, &error))?;
    serde_json::from_slice(&bytes).map_err(|error| {
        EngineError::storage_failure(format!(
            "invalid storage record {}: {error}",
            path.display()
        ))
    })
}

pub(super) fn io_error(action: &str, path: &Path, error: &std::io::Error) -> EngineError {
    EngineError::from_io(
        format!("cannot {action} {}: {error}", path.display()),
        error,
    )
}

fn json_error(error: &serde_json::Error) -> EngineError {
    EngineError::storage_failure(format!("cannot encode storage record: {error}"))
}

fn now_epoch_ms() -> EngineResult<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|value| u64::try_from(value.as_millis()).ok())
        .ok_or_else(|| EngineError::internal("system clock cannot represent the index timestamp"))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tables_tests;

#[cfg(all(test, feature = "graph"))]
mod graph_tests;
