//! Bounded resident index-job scheduling with per-root writer serialization.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use async_trait::async_trait;
use thiserror::Error;
use tokio::sync::{Notify, Semaphore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zg_engine::{
    EngineError, ErrorReport,
    api::index::{
        IndexOptions, IndexResult,
        options::{ScanRulesUpdate, WorkspaceChange},
    },
    api::info::InfoOptions,
};


mod completion;
mod execution;
mod merge;

use self::completion::{finish_cancelled, lock, mark_finished, record_job_attach, wait_for_job};
#[cfg(test)]
use self::completion::job_error;
use self::execution::{create_job, spawn_job};
use self::merge::{has_selection_update, merge_job_options, needs_followup, supersede_watch};

const MAX_PERSISTED_ERROR_CHARS: usize = 512;
// Finished jobs remain available for late waiters without growing resident history forever.
const MAX_RETAINED_FINISHED_JOBS: usize = 256;

#[async_trait]
pub(crate) trait IndexExecutor: Send + Sync {
    async fn index(&self, options: IndexOptions) -> Result<IndexResult, EngineError>;

    async fn drop_index(&self, _options: InfoOptions) -> Result<bool, EngineError> {
        Ok(false)
    }

    async fn maintain(&self, _root: PathBuf) -> Result<(), EngineError> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum JobReason {
    Manual,
    Watch,
}

/// The scheduler's job state is the protocol's [`JobViewState`]: one
/// definition for the scheduler, the wire protocol and the MCP transport,
/// instead of a private copy converted back and forth variant by variant.
pub(crate) use zg_daemon_protocol::JobViewState as JobState;

impl JobView {
    /// The invariant every observer relies on, checked in one place.
    fn publication_is_consistent(&self) -> bool {
        !self.snapshot.state.promises_result() || self.result.is_some()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct JobError {
    pub report: ErrorReport,
    pub retryable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct IndexJobSnapshot {
    pub id: Uuid,
    pub canonical_root: PathBuf,
    pub reason: JobReason,
    pub state: JobState,
    pub progress: Option<zg_engine::api::index::progress::IndexProgress>,
    pub error: Option<JobError>,
}

#[derive(Clone, Debug)]
pub(crate) struct SubmitIndexJobResult {
    pub job: IndexJobSnapshot,
    pub reused: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct IndexJobCompletion {
    pub job: IndexJobSnapshot,
    pub result: Option<IndexResult>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SchedulerConfig {
    pub concurrency: usize,
    pub queue_capacity: usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SchedulerLaneLimits {
    pub manual_concurrency: usize,
    pub watch_concurrency: usize,
}

impl Default for SchedulerLaneLimits {
    fn default() -> Self {
        Self {
            manual_concurrency: 1,
            watch_concurrency: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SchedulerSnapshot {
    pub queued: usize,
    pub running: usize,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            concurrency: 2,
            queue_capacity: 64,
        }
    }
}

#[derive(Debug, Error)]
pub(crate) enum SchedulerError {
    #[error("the daemon job scheduler is shutting down")]
    Closed,
    #[error("the daemon index queue is full")]
    QueueFull,
    #[error("unknown daemon index job {0}")]
    UnknownJob(Uuid),
}

#[derive(Clone)]
pub(crate) struct IndexJobScheduler {
    inner: Arc<SchedulerInner>,
}

struct SchedulerInner {
    executor: Arc<dyn IndexExecutor>,
    permits: Semaphore,
    manual_permits: Semaphore,
    watch_permits: Semaphore,
    state: Mutex<SchedulerState>,
    outstanding: AtomicUsize,
    closed: AtomicBool,
    drained: Notify,
    config: SchedulerConfig,
    #[cfg(test)]
    watch_coalescing_enabled: AtomicBool,
}

#[derive(Default)]
struct SchedulerState {
    jobs: HashMap<Uuid, Arc<ScheduledJob>>,
    active_by_root: HashMap<PathBuf, Arc<ScheduledJob>>,
    followup_by_root: HashMap<PathBuf, Arc<ScheduledJob>>,
    latest_by_root: HashMap<PathBuf, Arc<ScheduledJob>>,
    finished_job_ids: VecDeque<Uuid>,
}

impl SchedulerState {
    fn remove_finished_job(&mut self, id: Uuid) {
        // Existing waiters own the job independently of these lookup tables.
        if let Some(job) = self.jobs.remove(&id)
            && self
                .latest_by_root
                .get(&job.canonical_root)
                .is_some_and(|latest| latest.id == id)
        {
            self.latest_by_root.remove(&job.canonical_root);
        }
    }
}

/// Everything a job publishes under one lock.
///
/// `state` and `result` are read by different callers — a status query wants the
/// snapshot, a completion waiter wants both — and they used to live under
/// separate mutexes, so `state == Succeeded` with `result == None` was reachable
/// for any observer reading between the two writes. Holding them together makes
/// that pair inseparable: a terminal `state` is published only when the value it
/// promises is already there.
///
/// # Job state-transition table
///
/// States are [`JobState`] (`Queued`, `Running`, `Succeeded`, `Failed`,
/// `Cancelled`); the last three are terminal. Enforced by `submit`,
/// `cancel_job`/`cancel_root`, `spawn_job`/`run_claimed_job`, `finish_job`,
/// and `supersede_watch`/`finish_cancelled` in this module.
///
/// | From | Event | To | Effects in the same publication |
/// |---|---|---|---|
/// | — (submit, no active job) | admission | `Queued` | `result`/`error`/`progress` `None`, `options` `Some`, `blocked_by` `None`, `finished` false |
/// | `Queued` | submit coalesces (incl. watch-lane queue merge and followup merge) | `Queued` | options + pending changes merged via `IndexOptions::merge_from`; reason may promote `Watch` → `Manual`; watch-coalescing window noted |
/// | `Queued` | lane + global permits acquired (`spawn_job` claim) | `Running` | `started_at` set, `options` taken (`None`), progress may appear |
/// | `Queued` | watch coalescing delay pending (`spawn_job_after`) | `Queued` | no change until debounce/max-wait elapses, promotion, or cancellation |
/// | `Queued` | cancel of followup, `cancel_root`, or shutdown | `Cancelled` | `finish_cancelled`: `error` `Some`, `result` `None`; then `mark_finished` |
/// | `Queued` | cancellation token fired (active job, closed scheduler, lane closed) | `Cancelled` | same as above, via the `spawn_job` cancelled branch |
/// | `Queued` (watch) | manual submit supersedes a *running* watch (`supersede_watch`) | — | the running watch's token is cancelled (row below); a queued watch is merged/promoted instead, never superseded |
/// | `Running` | executor returns `Ok` | `Succeeded` | `result` set to `Some` under this lock before/with the state; `error` stays `None` |
/// | `Running` | executor returns a non-cancelled error | `Failed` | `error` `Some`, `result` `None` |
/// | `Running` | executor returns a `CANCELLED`-code error | `Cancelled` | `error` `Some`, `result` `None` |
/// | `Running` | cancel requested (`cancel_job` on active, `cancel_root`, shutdown, request signal on an unshared job) | `Running` → `Cancelled` | only the token is cancelled here; the transition happens when the executor returns (an `Ok` racing the token still yields `Succeeded`) |
/// | terminal | any event | terminal | rejected: `cancel_job` returns `false`, no publication changes |
///
/// `finish_job`/`mark_finished` run after every terminal publication: the
/// followup (if any) is promoted to active and spawned (after its coalescing
/// delay), `options` are dropped, `finished` is set and waiters notified.
/// Terminal jobs are retained until `MAX_RETAINED_FINISHED_JOBS` eviction or
/// `forget_root`.
///
/// Invariants an observer may rely on: `Queued`/`Running` ⇒ `result` and
/// `error` are `None`; `Succeeded` ⇒ `result` is `Some`; `Failed`/`Cancelled`
/// ⇒ `error` is `Some` and `result` is `None`. Illegal: `Succeeded` with
/// `result == None`, any transition out of a terminal state.
///
/// Representation: this table does not support collapsing the job into a
/// single enum. `blocked_by`, `watch_coalescing`, and `pending_changes`
/// legitimately coexist with `Queued`; `progress` with `Running`;
/// `result`/`error` with the terminal states. The one illegal pair the
/// audit called out is already unrepresentable because `state` and `result`
/// are published from this one cell; the table test in `mod tests` pins the
/// remaining rows.
struct JobView {
    snapshot: IndexJobSnapshot,
    /// Set exactly once, by whichever path moved `snapshot.state` to a terminal
    /// variant that carries a value.
    result: Option<IndexResult>,
}

struct ScheduledJob {
    id: Uuid,
    canonical_root: PathBuf,
    trace_id: Mutex<Option<String>>,
    blocked_by: Mutex<Option<Uuid>>,
    submitted_at: Instant,
    started_at: Mutex<Option<Instant>>,
    view: Mutex<JobView>,
    options: Mutex<Option<IndexOptions>>,
    pending_changes: Mutex<Vec<WorkspaceChange>>,
    cancellation: CancellationToken,
    shared: AtomicBool,
    finished: AtomicBool,
    completed: Notify,
    coalescing_wakeup: Notify,
    lane_wakeup: Notify,
    watch_coalescing: Mutex<Option<WatchCoalescing>>,
}

const WATCH_COALESCE_DEBOUNCE: Duration = Duration::from_millis(750);
const WATCH_COALESCE_MAX_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
struct WatchCoalescing {
    started_at: Instant,
    last_event_at: Instant,
}

impl WatchCoalescing {
    fn now() -> Self {
        let now = Instant::now();
        Self {
            started_at: now,
            last_event_at: now,
        }
    }

    fn note_event(&mut self) {
        self.last_event_at = Instant::now();
    }

    fn delay_until_ready(&self, now: Instant) -> Duration {
        let debounce_at = self.last_event_at + WATCH_COALESCE_DEBOUNCE;
        let max_wait_at = self.started_at + WATCH_COALESCE_MAX_WAIT;
        debounce_at.min(max_wait_at).saturating_duration_since(now)
    }
}

#[cfg(test)]
impl IndexJobScheduler {
    fn set_watch_coalescing_for_benchmark(&self, enabled: bool) {
        self.inner
            .watch_coalescing_enabled
            .store(enabled, Ordering::Release);
    }
}

mod scheduler;

#[cfg(test)]
mod tests;
