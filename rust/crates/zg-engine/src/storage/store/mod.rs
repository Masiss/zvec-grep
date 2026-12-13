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
mod finalize;
mod open;
mod read;
mod write;

use maintenance::{
    CollectionRef, MaintenanceAction, MaintenanceLease, MaintenanceRun, PlanAction, PlanCandidate,
    decide_maintenance_with_policy, effective_segment_cap, gc_policy, open_tables,
    optimize_with_backoff, recover_wal,
};
#[cfg(test)]
use maintenance::{GcPolicy, optimize_collections};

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
