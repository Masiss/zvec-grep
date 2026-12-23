//! Index lifecycle and operations that span multiple tables.

pub(super) const FRESH_STAGING_MARKER: &str = ".zg-fresh-staging";

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak,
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
        BULK_INGEST_NATIVE_BYTE_LIMIT, BULK_INGEST_NATIVE_ROW_LIMIT, BulkIngestFile,
        IndexedFragment, StorageSearchFilter, StorageSearchHit, StoredEntity, StoredFileAttributes,
        StoredSearchData, StoredSearchRankData, StoredSearchRankEntity,
        WorkspaceIndexStorageOptions, estimated_entity_bytes, estimated_fragment_bytes,
    },
    zvec::{
        WAL_RECOVERY_REQUIRED, corrupt, initialize, is_iterator_exclusion, recover_collection,
        write_docs,
    },
};
use crate::domain::model::EmbeddingModelInfo;
use crate::domain::{DirectoryId, FileGraphResult};

mod finalize;
mod maintenance;
mod open;
mod read;
mod resolution;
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
    state: RwLock<StoreState>,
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

mod validate;
pub(crate) use validate::StoreMode;
pub(crate) use validate::load_schema;
use validate::*;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tables_tests;

#[cfg(test)]
mod fresh_staging_crash_tests;

#[cfg(all(test, feature = "graph"))]
mod graph_tests;
