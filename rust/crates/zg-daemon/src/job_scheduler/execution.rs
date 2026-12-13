use super::completion::{
    finish_cancelled, job_error, lock, mark_finished, record_job_state, record_job_submit,
};
use super::*;

pub(super) fn create_job(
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

pub(super) fn spawn_job(inner: Arc<SchedulerInner>, job: Arc<ScheduledJob>) {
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

pub(super) fn spawn_request_cancellation(inner: &Arc<SchedulerInner>, job: &Arc<ScheduledJob>) {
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

pub(super) async fn run_claimed_job(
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

pub(super) fn finish_job(inner: &Arc<SchedulerInner>, job: &Arc<ScheduledJob>) {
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

pub(super) fn watch_coalescing_enabled(inner: &SchedulerInner) -> bool {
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

pub(super) fn watch_coalescing_delay(inner: &SchedulerInner, job: &ScheduledJob) -> Duration {
    if !watch_coalescing_enabled(inner) || lock(&job.view).snapshot.reason != JobReason::Watch {
        return Duration::ZERO;
    }
    lock(&job.watch_coalescing)
        .as_ref()
        .map_or(Duration::ZERO, |window| {
            window.delay_until_ready(Instant::now())
        })
}

pub(super) fn spawn_job_after(inner: Arc<SchedulerInner>, job: Arc<ScheduledJob>, delay: Duration) {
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
