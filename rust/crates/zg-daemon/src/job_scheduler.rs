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

impl IndexJobScheduler {
    #[cfg(test)]
    pub(crate) fn new(executor: Arc<dyn IndexExecutor>, config: SchedulerConfig) -> Self {
        Self::new_with_lanes(executor, config, SchedulerLaneLimits::default())
    }

    pub(crate) fn new_with_lanes(
        executor: Arc<dyn IndexExecutor>,
        config: SchedulerConfig,
        lanes: SchedulerLaneLimits,
    ) -> Self {
        let concurrency = config.concurrency.max(1);
        Self {
            inner: Arc::new(SchedulerInner {
                executor,
                permits: Semaphore::new(concurrency),
                manual_permits: Semaphore::new(lanes.manual_concurrency.max(1)),
                watch_permits: Semaphore::new(lanes.watch_concurrency.max(1)),
                state: Mutex::new(SchedulerState::default()),
                outstanding: AtomicUsize::new(0),
                closed: AtomicBool::new(false),
                drained: Notify::new(),
                config: SchedulerConfig {
                    concurrency,
                    queue_capacity: config.queue_capacity,
                },
                #[cfg(test)]
                watch_coalescing_enabled: AtomicBool::new(false),
            }),
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn submit(
        &self,
        canonical_root: PathBuf,
        mut options: IndexOptions,
        reason: JobReason,
    ) -> Result<SubmitIndexJobResult, SchedulerError> {
        // Changing the saved corpus can affect paths outside a narrow watcher batch.
        if has_selection_update(&options) {
            options.changes.clear();
        }
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(SchedulerError::Closed);
        }
        let mut state = lock(&self.inner.state);
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(SchedulerError::Closed);
        }
        let attach_trace = options.trace_id.clone();
        if let Some(active) = state.active_by_root.get(&canonical_root).cloned() {
            let active_snapshot = lock(&active.view).snapshot.clone();
            let has_followup = state.followup_by_root.contains_key(&canonical_root);
            let needs_followup = has_followup || needs_followup(reason, &active_snapshot, &options);
            let slot_reserved =
                needs_followup && active_snapshot.state != JobState::Queued && !has_followup;
            if slot_reserved {
                // Admission must succeed before sharing or superseding active work.
                self.reserve_slot()?;
            }
            // Once another caller relies on a job, request cancellation must not stop it.
            active.shared.store(true, Ordering::Release);
            supersede_watch(reason, &active_snapshot, &active, &mut options);
            if needs_followup && active_snapshot.state == JobState::Queued {
                let queued_full_manual = active_snapshot.reason == JobReason::Manual
                    && reason == JobReason::Watch
                    && lock(&active.options)
                        .as_ref()
                        .is_some_and(|options| options.changes.is_empty());
                if !queued_full_manual {
                    merge_job_options(&active, options);
                }
                if reason == JobReason::Watch
                    && let Some(window) = lock(&active.watch_coalescing).as_mut()
                {
                    window.note_event();
                    active.coalescing_wakeup.notify_waiters();
                }
                if reason == JobReason::Manual {
                    lock(&active.view).snapshot.reason = JobReason::Manual;
                    active.coalescing_wakeup.notify_waiters();
                    active.lane_wakeup.notify_waiters();
                }
                if reason == JobReason::Manual && attach_trace.is_some() {
                    (*lock(&active.trace_id)).clone_from(&attach_trace);
                    record_job_attach(&active.canonical_root, active.id, attach_trace.as_deref());
                }
                return Ok(SubmitIndexJobResult {
                    job: lock(&active.view).snapshot.clone(),
                    reused: true,
                });
            }
            if needs_followup {
                if let Some(followup) = state.followup_by_root.get(&canonical_root) {
                    followup.shared.store(true, Ordering::Release);
                    merge_job_options(followup, options);
                    if reason == JobReason::Watch
                        && let Some(window) = lock(&followup.watch_coalescing).as_mut()
                    {
                        window.note_event();
                        followup.coalescing_wakeup.notify_waiters();
                    }
                    if reason == JobReason::Manual {
                        lock(&followup.view).snapshot.reason = JobReason::Manual;
                        followup.coalescing_wakeup.notify_waiters();
                        followup.lane_wakeup.notify_waiters();
                    }
                    if reason == JobReason::Manual && attach_trace.is_some() {
                        (*lock(&followup.trace_id)).clone_from(&attach_trace);
                        record_job_attach(
                            &followup.canonical_root,
                            followup.id,
                            attach_trace.as_deref(),
                        );
                    }
                    return Ok(SubmitIndexJobResult {
                        job: lock(&followup.view).snapshot.clone(),
                        reused: true,
                    });
                }
                if !slot_reserved {
                    self.reserve_slot()?;
                }
                let followup = create_job(canonical_root.clone(), options, reason, Some(active.id));
                let snapshot = lock(&followup.view).snapshot.clone();
                state.jobs.insert(followup.id, Arc::clone(&followup));
                state.followup_by_root.insert(canonical_root, followup);
                return Ok(SubmitIndexJobResult {
                    job: snapshot,
                    reused: true,
                });
            }
            if reason == JobReason::Manual && attach_trace.is_some() {
                (*lock(&active.trace_id)).clone_from(&attach_trace);
                record_job_attach(&active.canonical_root, active.id, attach_trace.as_deref());
            }
            return Ok(SubmitIndexJobResult {
                job: active_snapshot,
                reused: true,
            });
        }

        self.reserve_slot()?;
        let job = create_job(canonical_root.clone(), options, reason, None);
        let snapshot = lock(&job.view).snapshot.clone();
        state.jobs.insert(job.id, Arc::clone(&job));
        state
            .active_by_root
            .insert(canonical_root, Arc::clone(&job));
        state
            .latest_by_root
            .insert(job.canonical_root.clone(), Arc::clone(&job));
        drop(state);
        spawn_job(Arc::clone(&self.inner), job);

        Ok(SubmitIndexJobResult {
            job: snapshot,
            reused: false,
        })
    }

    pub(crate) async fn wait(&self, id: Uuid) -> Result<IndexJobCompletion, SchedulerError> {
        self.wait_with_progress(id, None).await
    }

    pub(crate) async fn wait_with_progress(
        &self,
        id: Uuid,
        reporter: Option<zg_engine::api::index::progress::IndexProgressReporter>,
    ) -> Result<IndexJobCompletion, SchedulerError> {
        let job = lock(&self.inner.state)
            .jobs
            .get(&id)
            .cloned()
            .ok_or(SchedulerError::UnknownJob(id))?;
        Ok(wait_for_job(&job, reporter).await)
    }

    pub(crate) fn snapshot(&self) -> SchedulerSnapshot {
        let state = lock(&self.inner.state);
        let mut snapshot = SchedulerSnapshot::default();
        for job in state.jobs.values() {
            match lock(&job.view).snapshot.state {
                JobState::Queued => snapshot.queued += 1,
                JobState::Running => snapshot.running += 1,
                JobState::Succeeded | JobState::Failed | JobState::Cancelled => {}
            }
        }
        snapshot
    }

    pub(crate) fn job_views(&self) -> Vec<zg_daemon_protocol::JobView> {
        let state = lock(&self.inner.state);
        let now = Instant::now();
        let mut jobs = state
            .jobs
            .values()
            .map(|job| {
                let snapshot = lock(&job.view).snapshot.clone();
                let blocker = state
                    .active_by_root
                    .get(&job.canonical_root)
                    .filter(|active| active.id != job.id)
                    .map(|active| active.id);
                zg_daemon_protocol::JobView {
                    id: snapshot.id,
                    root: snapshot.canonical_root,
                    reason: match snapshot.reason {
                        JobReason::Manual => zg_daemon_protocol::JobViewReason::Manual,
                        JobReason::Watch => zg_daemon_protocol::JobViewReason::Watch,
                    },
                    state: snapshot.state,
                    phase: snapshot
                        .progress
                        .as_ref()
                        .map(|progress| match progress.phase {
                            zg_engine::api::index::progress::IndexProgressPhase::Scanning => {
                                zg_daemon_protocol::JobViewPhase::Scanning
                            }
                            zg_engine::api::index::progress::IndexProgressPhase::Indexing => {
                                zg_daemon_protocol::JobViewPhase::Indexing
                            }
                            zg_engine::api::index::progress::IndexProgressPhase::Finalizing => {
                                zg_daemon_protocol::JobViewPhase::Finalizing
                            }
                            zg_engine::api::index::progress::IndexProgressPhase::Done => {
                                zg_daemon_protocol::JobViewPhase::Done
                            }
                        }),
                    progress: snapshot.progress.map(|progress| {
                        zg_daemon_protocol::JobViewProgress {
                            files_indexed: progress.files_indexed,
                            files_total: progress.files_total,
                            files_failed: progress.files_failed,
                            detail: progress.detail,
                        }
                    }),
                    waited_millis: u64::try_from(
                        lock(&job.started_at)
                            .unwrap_or(now)
                            .saturating_duration_since(job.submitted_at)
                            .as_millis(),
                    )
                    .unwrap_or(u64::MAX),
                    blocking_job_id: blocker,
                }
            })
            .collect::<Vec<_>>();
        jobs.sort_by(|left, right| {
            let rank = |state| match state {
                zg_daemon_protocol::JobViewState::Running => 0,
                zg_daemon_protocol::JobViewState::Queued => 1,
                _ => 2,
            };
            rank(left.state)
                .cmp(&rank(right.state))
                .then_with(|| left.root.cmp(&right.root))
                .then_with(|| left.id.cmp(&right.id))
        });
        jobs
    }

    pub(crate) fn cancel_job(&self, id: Uuid) -> bool {
        let mut state = lock(&self.inner.state);
        let Some(job) = state.jobs.get(&id).cloned() else {
            return false;
        };
        if !matches!(
            lock(&job.view).snapshot.state,
            JobState::Queued | JobState::Running
        ) {
            return false;
        }
        let root = &job.canonical_root;
        if state
            .followup_by_root
            .get(root)
            .is_some_and(|followup| followup.id == id)
        {
            state.followup_by_root.remove(root);
            job.cancellation.cancel();
            finish_cancelled(&job, "indexing was cancelled");
            mark_finished(&self.inner, &mut state, &job, None);
            return true;
        }
        if state
            .active_by_root
            .get(root)
            .is_some_and(|active| active.id == id)
        {
            job.cancellation.cancel();
            return true;
        }
        false
    }

    pub(crate) fn get_by_root(&self, canonical_root: &PathBuf) -> Option<IndexJobSnapshot> {
        lock(&self.inner.state)
            .latest_by_root
            .get(canonical_root)
            .map(|job| lock(&job.view).snapshot.clone())
    }

    pub(crate) fn has_active_root(&self, canonical_root: &PathBuf) -> bool {
        let state = lock(&self.inner.state);
        state.active_by_root.contains_key(canonical_root)
            || state.followup_by_root.contains_key(canonical_root)
    }

    pub(crate) fn cancel_root(&self, canonical_root: &PathBuf) -> bool {
        let (active, followup) = {
            let mut state = lock(&self.inner.state);
            let active = state.active_by_root.get(canonical_root).cloned();
            let followup = state.followup_by_root.remove(canonical_root);
            if let Some(ref followup) = followup {
                followup.cancellation.cancel();
                finish_cancelled(followup, "indexing was cancelled");
                mark_finished(&self.inner, &mut state, followup, None);
            }
            (active, followup)
        };
        if let Some(active) = active {
            active.cancellation.cancel();
            true
        } else {
            followup.is_some()
        }
    }

    /// Cancel remaining work and release a root's retained history. Call after
    /// draining the root; otherwise active jobs enter retention when they finish.
    pub(crate) fn forget_root(&self, canonical_root: &PathBuf) {
        self.cancel_root(canonical_root);
        let mut state = lock(&self.inner.state);
        let forgotten = state
            .jobs
            .values()
            .filter(|job| {
                job.canonical_root == *canonical_root && job.finished.load(Ordering::Acquire)
            })
            .map(|job| job.id)
            .collect::<Vec<_>>();
        for id in forgotten {
            state.remove_finished_job(id);
        }
        let SchedulerState {
            jobs,
            finished_job_ids,
            ..
        } = &mut *state;
        finished_job_ids.retain(|id| jobs.contains_key(id));
    }

    pub(crate) async fn wait_for_root_idle(&self, canonical_root: &PathBuf) {
        self.wait_for_root_idle_with_progress(canonical_root, None)
            .await;
    }

    pub(crate) async fn wait_for_root_idle_with_progress(
        &self,
        canonical_root: &PathBuf,
        reporter: Option<zg_engine::api::index::progress::IndexProgressReporter>,
    ) {
        loop {
            let active = lock(&self.inner.state)
                .active_by_root
                .get(canonical_root)
                .cloned();
            let Some(active) = active else {
                return;
            };
            wait_for_job(&active, reporter.clone()).await;
        }
    }

    pub(crate) async fn shutdown(&self) {
        if !self.inner.closed.swap(true, Ordering::AcqRel) {
            let active = {
                let mut state = lock(&self.inner.state);
                let active = state.active_by_root.values().cloned().collect::<Vec<_>>();
                let followups = state
                    .followup_by_root
                    .drain()
                    .map(|(_, job)| job)
                    .collect::<Vec<_>>();
                for job in followups {
                    job.cancellation.cancel();
                    finish_cancelled(
                        &job,
                        "indexing was cancelled because the daemon is shutting down",
                    );
                    mark_finished(&self.inner, &mut state, &job, None);
                }
                active
            };
            for job in active {
                job.cancellation.cancel();
            }
            self.inner.permits.close();
        }
        loop {
            let notified = self.inner.drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.inner.outstanding.load(Ordering::Acquire) == 0 {
                return;
            }
            notified.await;
        }
    }

    fn reserve_slot(&self) -> Result<(), SchedulerError> {
        let maximum_outstanding = self
            .inner
            .config
            .concurrency
            .saturating_add(self.inner.config.queue_capacity);
        let previous = self.inner.outstanding.fetch_add(1, Ordering::AcqRel);
        if previous >= maximum_outstanding {
            self.inner.outstanding.fetch_sub(1, Ordering::AcqRel);
            return Err(SchedulerError::QueueFull);
        }
        Ok(())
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

fn create_job(
    canonical_root: PathBuf,
    options: IndexOptions,
    reason: JobReason,
    blocked_by: Option<Uuid>,
) -> Arc<ScheduledJob> {
    let id = Uuid::new_v4();
    let trace_id = options.trace_id.clone();
    record_job_submit(&canonical_root, reason, id, trace_id.as_deref());
    let pending_changes = options.changes.clone();
    Arc::new(ScheduledJob {
        id,
        canonical_root: canonical_root.clone(),
        trace_id: Mutex::new(trace_id),
        blocked_by: Mutex::new(blocked_by),
        submitted_at: Instant::now(),
        started_at: Mutex::new(None),
        view: Mutex::new(JobView {
            snapshot: IndexJobSnapshot {
                id,
                canonical_root,
                reason,
                state: JobState::Queued,
                progress: None,
                error: None,
            },
            result: None,
        }),
        options: Mutex::new(Some(options)),
        pending_changes: Mutex::new(pending_changes),
        cancellation: CancellationToken::new(),
        shared: AtomicBool::new(reason == JobReason::Watch),
        finished: AtomicBool::new(false),
        completed: Notify::new(),
        coalescing_wakeup: Notify::new(),
        lane_wakeup: Notify::new(),
        watch_coalescing: Mutex::new((reason == JobReason::Watch).then(WatchCoalescing::now)),
    })
}

fn spawn_job(inner: Arc<SchedulerInner>, job: Arc<ScheduledJob>) {
    spawn_request_cancellation(&inner, &job);
    tokio::spawn(async move {
        let (lane_permit, permit, options) = loop {
            // A queued watch can be promoted while waiting for its lane. Enable the
            // notification before reading the reason so a promotion cannot be missed.
            let notified = job.lane_wakeup.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let reason = lock(&job.view).snapshot.reason;
            let lane = match reason {
                JobReason::Manual => &inner.manual_permits,
                JobReason::Watch => &inner.watch_permits,
            };
            let lane_permit = tokio::select! {
                () = job.cancellation.cancelled() => {
                    finish_cancelled(&job, "indexing was cancelled");
                    finish_job(&inner, &job);
                    return;
                }
                () = &mut notified => continue,
                permit = lane.acquire() => permit,
            };
            let Ok(lane_permit) = lane_permit else {
                finish_cancelled(&job, "the daemon job scheduler closed");
                finish_job(&inner, &job);
                return;
            };
            let permit = tokio::select! {
                () = job.cancellation.cancelled() => {
                    drop(lane_permit);
                    finish_cancelled(&job, "indexing was cancelled");
                    finish_job(&inner, &job);
                    return;
                }
                () = &mut notified => {
                    drop(lane_permit);
                    continue;
                }
                permit = inner.permits.acquire() => permit,
            };
            let Ok(permit) = permit else {
                drop(lane_permit);
                finish_cancelled(&job, "the daemon job scheduler closed");
                finish_job(&inner, &job);
                return;
            };
            let state = lock(&inner.state);
            if job.finished.load(Ordering::Acquire) {
                drop(state);
                drop(permit);
                drop(lane_permit);
                return;
            }
            if job.cancellation.is_cancelled() || inner.closed.load(Ordering::Acquire) {
                let message = if inner.closed.load(Ordering::Acquire) {
                    "the daemon job scheduler closed"
                } else {
                    "indexing was cancelled"
                };
                drop(state);
                drop(permit);
                drop(lane_permit);
                finish_cancelled(&job, message);
                finish_job(&inner, &job);
                return;
            }
            if lock(&job.view).snapshot.reason != reason {
                drop(state);
                drop(permit);
                drop(lane_permit);
                continue;
            }
            // submit inspects state and merges options under this same lock.
            // Claiming must be atomic with that decision or a queued grant can be lost.
            *lock(&job.started_at) = Some(Instant::now());
            let running_snapshot = {
                let mut view = lock(&job.view);
                let snapshot = &mut view.snapshot;
                snapshot.state = JobState::Running;
                snapshot.clone()
            };
            let options = lock(&job.options)
                .take()
                .expect("a queued daemon job must retain its index options");
            drop(state);
            record_job_state(
                "runtime.job_running",
                &job,
                &running_snapshot,
                *lock(&job.blocked_by),
            );
            break (lane_permit, permit, options);
        };
        run_claimed_job(&inner, &job, lane_permit, permit, options).await;
    });
}

fn spawn_request_cancellation(inner: &Arc<SchedulerInner>, job: &Arc<ScheduledJob>) {
    if let Some(signal) = lock(&job.options)
        .as_ref()
        .and_then(|options| options.signal.clone())
    {
        let inner = Arc::clone(inner);
        let job = Arc::clone(job);
        tokio::spawn(async move {
            let completed = job.completed.notified();
            tokio::pin!(completed);
            completed.as_mut().enable();
            if job.finished.load(Ordering::Acquire) {
                return;
            }
            tokio::select! {
                () = completed => {},
                () = signal.cancelled() => {
                    let _state = lock(&inner.state);
                    if !job.shared.load(Ordering::Acquire) {
                        job.cancellation.cancel();
                    }
                }
            }
        });
    }
}

async fn run_claimed_job(
    inner: &Arc<SchedulerInner>,
    job: &Arc<ScheduledJob>,
    _lane_permit: tokio::sync::SemaphorePermit<'_>,
    _permit: tokio::sync::SemaphorePermit<'_>,
    mut options: IndexOptions,
) {
    // Decide after coalescing so explicit manual jobs retain creation permission.
    options.require_existing_index = lock(&job.view).snapshot.reason == JobReason::Watch;
    options.signal = Some(job.cancellation.clone());
    let weak_job = Arc::downgrade(job);
    options.on_progress = Some(
        zg_engine::api::index::progress::IndexProgressReporter::new(move |progress| {
            if let Some(job) = weak_job.upgrade() {
                lock(&job.view).snapshot.progress = Some(progress);
            }
        })
        .prioritize_model_progress(),
    );
    let outcome = inner.executor.index(options).await;
    match outcome {
        Ok(result) => {
            let mut view = lock(&job.view);
            view.result = Some(result);
            view.snapshot.state = JobState::Succeeded;
        }
        Err(error) => {
            let state = if error.code() == EngineError::CANCELLED {
                JobState::Cancelled
            } else {
                JobState::Failed
            };
            let mut view = lock(&job.view);
            view.snapshot.state = state;
            view.snapshot.error = Some(job_error(error));
        }
    }
    finish_job(inner, job);
}

fn finish_job(inner: &Arc<SchedulerInner>, job: &Arc<ScheduledJob>) {
    let followup = {
        let mut state = lock(&inner.state);
        if state
            .active_by_root
            .get(&job.canonical_root)
            .is_some_and(|active| active.id == job.id)
        {
            state.active_by_root.remove(&job.canonical_root);
        }
        let followup = state.followup_by_root.remove(&job.canonical_root);
        if let Some(followup) = &followup {
            state
                .active_by_root
                .insert(job.canonical_root.clone(), Arc::clone(followup));
            state
                .latest_by_root
                .insert(job.canonical_root.clone(), Arc::clone(followup));
        }
        let blocker = *lock(&job.blocked_by);
        // Publish completion and retention before the root can be observed as idle.
        mark_finished(inner, &mut state, job, blocker);
        followup
    };
    if let Some(followup) = followup {
        if inner.closed.load(Ordering::Acquire) {
            finish_cancelled(&followup, "the daemon job scheduler closed");
            finish_job(inner, &followup);
        } else {
            let delay = watch_coalescing_delay(inner, &followup);
            spawn_job_after(Arc::clone(inner), followup, delay);
        }
    }
}

fn watch_coalescing_enabled(inner: &SchedulerInner) -> bool {
    #[cfg(test)]
    {
        inner.watch_coalescing_enabled.load(Ordering::Acquire)
    }
    #[cfg(not(test))]
    {
        let _ = inner;
        true
    }
}

fn watch_coalescing_delay(inner: &SchedulerInner, job: &ScheduledJob) -> Duration {
    if !watch_coalescing_enabled(inner) || lock(&job.view).snapshot.reason != JobReason::Watch {
        return Duration::ZERO;
    }
    lock(&job.watch_coalescing)
        .as_ref()
        .map_or(Duration::ZERO, |window| {
            window.delay_until_ready(Instant::now())
        })
}

fn spawn_job_after(inner: Arc<SchedulerInner>, job: Arc<ScheduledJob>, delay: Duration) {
    if delay.is_zero() {
        spawn_job(inner, job);
        return;
    }
    tokio::spawn(async move {
        loop {
            let notified = job.coalescing_wakeup.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if lock(&job.view).snapshot.reason != JobReason::Watch {
                spawn_job(Arc::clone(&inner), Arc::clone(&job));
                return;
            }
            let delay = watch_coalescing_delay(&inner, &job);
            if delay.is_zero() {
                spawn_job(Arc::clone(&inner), Arc::clone(&job));
                return;
            }
            tokio::select! {
                () = job.cancellation.cancelled() => {
                    if !job.finished.load(Ordering::Acquire) {
                        finish_cancelled(&job, "indexing was cancelled");
                        finish_job(&inner, &job);
                    }
                    return;
                }
                () = notified => {}
                () = tokio::time::sleep(delay) => {
                    spawn_job(Arc::clone(&inner), Arc::clone(&job));
                    return;
                }
            }
        }
    });
}

fn has_selection_update(options: &IndexOptions) -> bool {
    options.reset_paths || options.scan != ScanRulesUpdate::default()
}

fn needs_followup(reason: JobReason, active: &IndexJobSnapshot, options: &IndexOptions) -> bool {
    reason == JobReason::Watch
        || active.reason == JobReason::Watch
        || options.rebuild
        || has_selection_update(options)
}

fn supersede_watch(
    reason: JobReason,
    active: &IndexJobSnapshot,
    active_job: &Arc<ScheduledJob>,
    options: &mut IndexOptions,
) {
    if reason != JobReason::Manual
        || active.reason != JobReason::Watch
        || active.state != JobState::Running
    {
        return;
    }
    if !options.changes.is_empty() && !options.rebuild {
        merge_changes(
            &mut options.changes,
            lock(&active_job.pending_changes).iter().cloned(),
        );
    }
    active_job.cancellation.cancel();
}

fn merge_changes(
    current: &mut Vec<WorkspaceChange>,
    incoming: impl IntoIterator<Item = WorkspaceChange>,
) {
    let incoming = incoming.into_iter().collect::<Vec<_>>();
    if incoming.is_empty() {
        current.clear();
        return;
    }
    if current.is_empty() {
        return;
    }
    if incoming
        .iter()
        .any(|change| matches!(change, WorkspaceChange::Rescan))
    {
        *current = vec![WorkspaceChange::Rescan];
        return;
    }
    if current
        .iter()
        .any(|change| matches!(change, WorkspaceChange::Rescan))
    {
        return;
    }
    for change in incoming {
        if let Some(path) = change_path(&change) {
            current.retain(|existing| change_path(existing) != Some(path));
        }
        current.push(change);
    }
}

fn merge_job_options(job: &ScheduledJob, incoming: IndexOptions) {
    let incoming_changes = incoming.changes.clone();
    let full_scan = incoming.changes.is_empty();
    if let Some(current) = lock(&job.options).as_mut() {
        current.merge_from(incoming);
    }
    let mut pending = lock(&job.pending_changes);
    if full_scan {
        pending.clear();
    } else {
        merge_changes(&mut pending, incoming_changes);
    }
}

fn change_path(
    change: &zg_engine::api::index::options::WorkspaceChange,
) -> Option<&std::path::Path> {
    use zg_engine::api::index::options::WorkspaceChange;
    match change {
        WorkspaceChange::Upsert(path)
        | WorkspaceChange::Delete(path)
        | WorkspaceChange::RescanDirectory(path)
        | WorkspaceChange::DeletePrefix(path) => Some(path),
        WorkspaceChange::Rescan => None,
    }
}

#[track_caller]
fn finish_cancelled(job: &ScheduledJob, message: &str) {
    let mut view = lock(&job.view);
    view.snapshot.state = JobState::Cancelled;
    view.snapshot.error = Some(job_error(EngineError::cancelled(message)));
}

fn job_error(error: EngineError) -> JobError {
    let retryable = error.is_retryable();
    let mut report = error.into_report();
    report.message = redact_job_error_text(&report.message);
    report.help = report.help.map(|help| redact_job_error_text(&help));
    JobError { report, retryable }
}

fn redact_job_error_text(message: &str) -> String {
    let redacted = zg_observability::redact_sensitive_text(message);
    let mut characters = redacted.chars();
    let mut truncated = characters
        .by_ref()
        .take(MAX_PERSISTED_ERROR_CHARS)
        .collect::<String>();
    if characters.next().is_some() {
        truncated.push('\u{2026}');
    }
    truncated
}

async fn wait_for_job(
    job: &ScheduledJob,
    reporter: Option<zg_engine::api::index::progress::IndexProgressReporter>,
) -> IndexJobCompletion {
    let mut previous = None;
    loop {
        let notified = job.completed.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        // Observe completion before copying the snapshot so a terminal result can
        // never be returned with an earlier queued/running snapshot.
        let finished = job.finished.load(Ordering::Acquire);
        // Both halves come from one lock, and the guard is released before the
        // wait below: a terminal state is only ever observed with the value it
        // promises.
        let (snapshot, completion) = {
            let view = lock(&job.view);
            (
                view.snapshot.clone(),
                finished.then(|| view.result.clone()).flatten(),
            )
        };
        if let Some(reporter) = &reporter
            && snapshot.progress != previous
        {
            if let Some(progress) = &snapshot.progress {
                reporter.report(progress.clone());
            }
            previous.clone_from(&snapshot.progress);
        }
        if finished {
            return IndexJobCompletion {
                job: snapshot,
                result: completion,
            };
        }
        tokio::select! {
            () = notified => {},
            () = tokio::time::sleep(std::time::Duration::from_millis(100)), if reporter.is_some() => {},
        }
    }
}

fn record_job_submit(root: &Path, reason: JobReason, id: Uuid, trace_id: Option<&str>) {
    if !zg_observability::enabled() {
        return;
    }
    let fields = serde_json::json!({
        "trace_id": trace_id.map(str::to_owned),
        "job_id": id.to_string(),
        "root_id": zg_observability::source_identity(root),
        "reason": match reason { JobReason::Manual => "manual", JobReason::Watch => "watch" },
        "state": "queued",
    });
    std::thread::spawn(move || zg_observability::emit("runtime", "runtime.job_submit", fields));
}

fn record_job_attach(root: &Path, job_id: Uuid, trace_id: Option<&str>) {
    if !zg_observability::enabled() || trace_id.is_none() {
        return;
    }
    let fields = serde_json::json!({
        "trace_id": trace_id.map(str::to_owned),
        "job_id": job_id.to_string(),
        "root_id": zg_observability::source_identity(root),
        "event": "attached",
    });
    std::thread::spawn(move || zg_observability::emit("runtime", "runtime.job_attached", fields));
}

fn record_job_state(
    event: &str,
    job: &ScheduledJob,
    snapshot: &IndexJobSnapshot,
    blocker: Option<Uuid>,
) {
    if !zg_observability::enabled() {
        return;
    }
    let waited = lock(&job.started_at)
        .unwrap_or(job.submitted_at)
        .saturating_duration_since(job.submitted_at)
        .as_millis();
    let fields = serde_json::json!({
        "trace_id": lock(&job.trace_id).clone(),
        "job_id": snapshot.id.to_string(),
        "root_id": zg_observability::source_identity(&snapshot.canonical_root),
        "reason": match snapshot.reason { JobReason::Manual => "manual", JobReason::Watch => "watch" },
        "state": match snapshot.state {
            JobState::Queued => "queued",
            JobState::Running => "running",
            JobState::Succeeded => "succeeded",
            JobState::Failed => "failed",
            JobState::Cancelled => "cancelled",
        },
        "phase": snapshot.progress.as_ref().map(|progress| format!("{:?}", progress.phase)),
        "waited_ms": waited,
        "blocking_job_id": blocker.map(|id| id.to_string()),
        "error_code": snapshot.error.as_ref().map(|error| error.report.code.clone()),
        "progress": snapshot.progress.as_ref().map(|progress| serde_json::json!({
            "files_indexed": progress.files_indexed,
            "files_total": progress.files_total,
            "files_failed": progress.files_failed,
            "detail": progress.detail,
        })),
    });
    let event = event.to_owned();
    std::thread::spawn(move || {
        let mut fields = fields;
        fields["resource"] = serde_json::to_value(zg_observability::resource_sample())
            .unwrap_or(serde_json::Value::Null);
        zg_observability::emit("runtime", &event, fields);
    });
}

fn mark_finished(
    inner: &SchedulerInner,
    state: &mut SchedulerState,
    job: &ScheduledJob,
    blocker: Option<Uuid>,
) {
    let finished_snapshot = {
        let view = lock(&job.view);
        // Completion is only published for a terminal state, and a terminal
        // state that promises a result carries it, because both live in one cell.
        debug_assert!(view.snapshot.state.is_terminal());
        debug_assert!(view.publication_is_consistent());
        view.snapshot.clone()
    };
    record_job_state("runtime.job_finish", job, &finished_snapshot, blocker);
    // Queued cancellations never pass their options to the executor. Release
    // credentials and caller callbacks instead of pinning them in job history.
    lock(&job.options).take();
    state.finished_job_ids.push_back(job.id);
    while state.finished_job_ids.len() > MAX_RETAINED_FINISHED_JOBS {
        if let Some(oldest) = state.finished_job_ids.pop_front() {
            state.remove_finished_job(oldest);
        }
    }
    job.finished.store(true, Ordering::Release);
    job.completed.notify_waiters();
    if inner.outstanding.fetch_sub(1, Ordering::AcqRel) == 1 {
        inner.drained.notify_waiters();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests;

