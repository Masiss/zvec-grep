//! Job scheduler core operations (extracted from job_scheduler.rs).

use super::*;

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

    pub(crate) fn reserve_slot(&self) -> Result<(), SchedulerError> {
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
