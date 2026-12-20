//! What a maintenance run leaves owed, as a pure decision.
//!
//! `finalize_writes_detailed` coordinates five facts: the `dirty` bitmask (per
//! collection), `needs_optimize` (mirrored by the durable `optimize.pending`
//! marker), `forced_maintenance` (a fresh build seals everything), `optimizing`
//! (a run is in flight) and `write_generation` (writes that arrived during the
//! run). Several of them are legitimately true at once, so they are not
//! alternatives of one enum.
//!
//! The rules that *are* decision-shaped — what the run leaves behind — are
//! extracted here so they can be table-tested without native storage. The
//! transition table is in `docs/store-maintenance-state-20261210.md`.
//!
//! The maintenance planning, GC policy, lease, and table-opening helpers used
//! by `IndexStore` live below the settle rules.

/// Collections whose writes are not yet folded into their indexes.
pub(super) type Dirty = u8;

/// What one maintenance run actually did, and what it could not.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct RunOutcome {
    /// Bits this run settled. Only these may be cleared.
    pub acted: Dirty,
    /// Bits the run had to leave for the next attempt, or `None`.
    pub deferred: Option<Dirty>,
}

/// What the state should hold after the run.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Settled {
    pub dirty: Dirty,
    pub forced: bool,
    /// Whether the next pass must run maintenance again, which is also whether
    /// the durable marker stays.
    pub owes_work: bool,
}

/// The rules, in the order they matter.
///
/// A generation change means a concurrent writer reused one of the bits this run
/// settled, so nothing is cleared: the run's view of the dirty set no longer
/// describes the store. A deferred bit is re-ORed because the run consumed it
/// from the snapshot without settling it. Only when the generation is unchanged,
/// nothing is left dirty, nothing is deferred and no forced flag remains is the
/// work considered settled and the marker removed.
pub(super) const fn settle(
    dirty: Dirty,
    forced: bool,
    run_generation: u64,
    current_generation: u64,
    outcome: RunOutcome,
) -> Settled {
    if current_generation != run_generation {
        // Writes arrived in flight: keep every bit and the forced flag.
        return Settled {
            dirty,
            forced,
            owes_work: true,
        };
    }
    let mut next = dirty & !outcome.acted;
    if let Some(retained) = outcome.deferred {
        next |= retained;
    }
    let forced_next = forced && outcome.deferred.is_some();
    Settled {
        dirty: next,
        forced: forced_next,
        owes_work: next != 0 || forced_next || outcome.deferred.is_some(),
    }
}

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crate::{EngineError, EngineResult, domain::MaintenanceConfig};

use super::{
    DIRTY_DIRECTORIES, DIRTY_ENTITIES, DIRTY_FILES, DIRTY_FRAGMENTS, Directories,
    EmbeddingModelInfo, Entities, Files, Fragments, MaintenanceLeaseMode, OptimizeStageTimings,
    StoreHooks, WorkspaceIndexStorageOptions, acquire_storage_lock, collection_names,
    is_iterator_exclusion, load_schema, prepare_storage, recover_collection,
};

pub(super) struct MaintenanceRun {
    pub(super) timings: OptimizeStageTimings,
    /// Dirty collection bits that have been flushed/settled and may be cleared.
    pub(super) acted: u8,
    /// Collection bit whose selected native action was deferred; keep it dirty.
    pub(super) deferred: Option<u8>,
}

pub(super) struct PlanCandidate {
    pub(super) collection: CollectionRef,
    pub(super) plan: zg_zvec_fp16::MaintenancePlan,
    pub(super) segment_cap_docs: u64,
}

#[derive(Debug, Clone)]
pub(super) enum CollectionRef {
    Fragments(String),
    Entities,
    Files,
    Directories,
}

impl CollectionRef {
    pub(super) fn bit(&self) -> u8 {
        match self {
            Self::Fragments(_) => DIRTY_FRAGMENTS,
            Self::Entities => DIRTY_ENTITIES,
            Self::Files => DIRTY_FILES,
            Self::Directories => DIRTY_DIRECTORIES,
        }
    }

    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Fragments(_) => "fragments",
            Self::Entities => "entities",
            Self::Files => "files",
            Self::Directories => "directories",
        }
    }
}

#[derive(Debug)]
pub(super) struct PlanAction {
    pub(super) collection: CollectionRef,
    pub(super) action: MaintenanceAction,
    pub(super) segment_cap_docs: u64,
}

#[derive(Debug, Clone)]
pub(super) enum MaintenanceAction {
    Seal,
    BuildIndexes,
    Evacuate(Vec<u64>),
    Consolidate(Vec<u64>),
}

impl MaintenanceAction {
    pub(super) fn priority(&self) -> u8 {
        match self {
            Self::Seal => 3,
            Self::BuildIndexes => 2,
            Self::Evacuate(_) => 1,
            Self::Consolidate(_) => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GcPolicy {
    pub(super) min_garbage: f64,
    pub(super) min_efficiency: f64,
    pub(super) budget_docs: u64,
}

pub(super) fn gc_policy(
    config: Option<&MaintenanceConfig>,
    cap: u64,
    test_override_cap: u64,
) -> GcPolicy {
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

pub(super) fn effective_segment_cap(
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

pub(super) fn decide_maintenance_with_policy(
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

pub(super) fn dynamic_target(plan: &zg_zvec_fp16::MaintenancePlan, cap: u64) -> usize {
    let live: u64 = plan.segments.iter().map(|segment| segment.live_docs).sum();
    let base = usize::try_from(live.div_ceil(cap.max(1)))
        .unwrap_or(usize::MAX)
        .max(1);
    (base + base.div_ceil(4).max(2)).clamp(2, 64)
}

pub(super) struct MaintenanceLease {
    _process: Option<std::sync::MutexGuard<'static, ()>>,
    _file: Option<std::fs::File>,
}

static MAINTENANCE_PROCESS_LEASE: std::sync::OnceLock<std::sync::Mutex<()>> =
    std::sync::OnceLock::new();

impl MaintenanceLease {
    pub(super) fn try_acquire(mode: MaintenanceLeaseMode) -> Option<Self> {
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

pub(super) fn lock_maintenance_file() -> Option<std::fs::File> {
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

pub(super) fn optimize_with_backoff(
    mut operation: impl FnMut() -> EngineResult<()>,
) -> EngineResult<()> {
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

pub(super) fn open_tables(
    path: &Path,
    schema: &[EmbeddingModelInfo],
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
    staging_root: Option<&Path>,
    hooks: &StoreHooks,
) -> EngineResult<(Files, Directories, Entities, Arc<Fragments>)> {
    let directories = if read_only && staging_root.is_none() {
        Directories::open_lazy_read_only(path, segment_max_docs, enable_wal)
    } else {
        Directories::open_with_segment_cap(
            path,
            read_only,
            segment_max_docs,
            enable_wal,
            staging_root,
        )?
    };
    Ok((
        Files::open_with_segment_cap(path, read_only, segment_max_docs, enable_wal, staging_root)?,
        directories,
        Entities::open_with_segment_cap(
            path,
            read_only,
            segment_max_docs,
            enable_wal,
            staging_root,
        )?,
        Arc::new(Fragments::open_with_segment_cap(
            path,
            schema,
            read_only,
            segment_max_docs,
            enable_wal,
            staging_root,
            Arc::clone(&hooks.optimize),
        )?),
    ))
}

pub(super) fn recover_wal(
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
pub(super) fn optimize_collections(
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

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: Dirty = 1 << 2;

    fn run(acted: Dirty, deferred: Option<Dirty>) -> RunOutcome {
        RunOutcome { acted, deferred }
    }

    /// One row per reachable combination of the five facts.
    #[test]
    fn the_settle_table() {
        struct Row {
            name: &'static str,
            dirty: Dirty,
            forced: bool,
            generation_changed: bool,
            outcome: RunOutcome,
            expect: Settled,
        }
        let rows = [
            Row {
                name: "settles everything it acted on",
                dirty: FILES,
                forced: false,
                generation_changed: false,
                outcome: run(FILES, None),
                expect: Settled {
                    dirty: 0,
                    forced: false,
                    owes_work: false,
                },
            },
            Row {
                name: "keeps a bit this run did not act on",
                dirty: FILES | (1 << 0),
                forced: false,
                generation_changed: false,
                outcome: run(FILES, None),
                expect: Settled {
                    dirty: 1 << 0,
                    forced: false,
                    owes_work: true,
                },
            },
            Row {
                name: "a forced run clears the forced flag once it acted",
                dirty: FILES,
                forced: true,
                generation_changed: false,
                outcome: run(FILES, None),
                expect: Settled {
                    dirty: 0,
                    forced: false,
                    owes_work: false,
                },
            },
            Row {
                name: "a forced run that deferred keeps the flag",
                dirty: FILES,
                forced: true,
                generation_changed: false,
                outcome: run(0, Some(FILES)),
                expect: Settled {
                    dirty: FILES,
                    forced: true,
                    owes_work: true,
                },
            },
            Row {
                name: "a deferred bit is re-ORed even if acted on",
                dirty: FILES,
                forced: false,
                generation_changed: false,
                outcome: run(FILES, Some(1 << 0)),
                expect: Settled {
                    dirty: 1 << 0,
                    forced: false,
                    owes_work: true,
                },
            },
            Row {
                name: "a generation change preserves every bit and the flag",
                dirty: FILES,
                forced: true,
                generation_changed: true,
                outcome: run(FILES, None),
                expect: Settled {
                    dirty: FILES,
                    forced: true,
                    owes_work: true,
                },
            },
            Row {
                name: "a run with nothing dirty is settled",
                dirty: 0,
                forced: false,
                generation_changed: false,
                outcome: run(0, None),
                expect: Settled {
                    dirty: 0,
                    forced: false,
                    owes_work: false,
                },
            },
        ];
        for row in rows {
            let settled = settle(
                row.dirty,
                row.forced,
                7,
                if row.generation_changed { 8 } else { 7 },
                row.outcome,
            );
            assert_eq!(settled, row.expect, "{}", row.name);
            assert_eq!(
                settled.owes_work,
                settled.dirty != 0 || settled.forced || row.outcome.deferred.is_some(),
                "{}: the marker must mirror the debt",
                row.name
            );
        }
    }

    #[test]
    fn a_deferred_run_always_owes_work() {
        for dirty in [0, FILES] {
            let settled = settle(dirty, false, 1, 1, run(0, Some(FILES)));
            assert!(settled.owes_work, "deferral is debt even with no bits left");
        }
    }

    #[test]
    fn a_settled_run_never_owes_work() {
        let settled = settle(FILES, false, 3, 3, run(FILES, None));
        assert!(!settled.owes_work);
        assert!(settled.dirty == 0 && !settled.forced);
    }
}
