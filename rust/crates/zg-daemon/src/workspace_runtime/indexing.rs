//! Foreground and background index submission and refresh reconciliation.

use std::sync::{Arc, atomic::Ordering};

use tokio_util::sync::CancellationToken;
use tracing::warn;
use zg_engine::{
    EngineError,
    api::index::{
        IndexOptions,
        options::{ScanRulesUpdate, WorkspaceChange as IndexChange},
    },
};

use super::{
    DetachedCompletion, RuntimeIndexSubmission, WorkspaceRuntimeError, canonical_root,
    index_template,
    lifecycle::RuntimeActivity,
    observability::{lifecycle_profiler, record_watcher_batch},
    search::ensure_refresh_succeeded,
};
use crate::job_scheduler::{JobReason, JobState, SchedulerError};

impl super::WorkspaceRuntimeManager {
    pub(crate) async fn submit_index(
        &self,
        options: IndexOptions,
        wait: bool,
    ) -> Result<RuntimeIndexSubmission, WorkspaceRuntimeError> {
        self.submit_index_inner(options, wait, false).await
    }

    pub(crate) async fn submit_index_stream(
        &self,
        options: IndexOptions,
    ) -> Result<RuntimeIndexSubmission, WorkspaceRuntimeError> {
        self.submit_index_inner(options, false, true).await
    }

    pub(super) async fn submit_index_inner(
        &self,
        mut options: IndexOptions,
        wait: bool,
        preserve_signal_for_detached: bool,
    ) -> Result<RuntimeIndexSubmission, WorkspaceRuntimeError> {
        let profiler = lifecycle_profiler();
        let _profile = profiler
            .as_ref()
            .map(|profiler| profiler.start("runtime.startup", None));
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(WorkspaceRuntimeError::Scheduler(SchedulerError::Closed));
        }
        let reporter = options.on_progress.take();
        if options
            .signal
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(WorkspaceRuntimeError::Engine(EngineError::cancelled(
                "index request was cancelled",
            )));
        }
        if !wait && !preserve_signal_for_detached {
            // A detached job outlives the request that created it unless a streaming
            // foreground request explicitly retains its cancellation signal.
            options.signal = None;
        }
        let canonical_root = canonical_root(options.root.as_deref())?;
        options.root = Some(canonical_root.clone());
        let runtime = self.runtime(canonical_root, &options)?;
        let reconfigure = options.reset_paths || options.scan != ScanRulesUpdate::default();
        let template = index_template(&options);
        runtime.require_reconciliation();
        let target_revision = runtime.dirty_revision.load(Ordering::Acquire);
        let submitted =
            runtime.submit_tracked(&self.inner.scheduler, options, JobReason::Manual)?;
        let detached_completion = (!wait).then(|| self.detached_completion(submitted.job.id));
        if let Some(completion) = &detached_completion {
            completion.begin();
        }
        self.spawn_index_completion(
            runtime.continuation(),
            submitted.job.id,
            target_revision,
            template.clone(),
            reconfigure,
            detached_completion,
        );
        if !wait {
            return Ok(RuntimeIndexSubmission {
                job: submitted.job,
                reused: submitted.reused,
                result: None,
            });
        }

        let completed = self
            .inner
            .scheduler
            .wait_with_progress(submitted.job.id, reporter)
            .await?;
        runtime.complete_job(&completed);
        if completed.job.state == JobState::Succeeded
            && let Err(error) = self
                .on_index_succeeded(
                    Arc::clone(&runtime),
                    completed.job.id,
                    target_revision,
                    template,
                    reconfigure,
                )
                .await
        {
            warn!(%error, root = %completed.job.canonical_root.display(), "index succeeded but watcher activation failed");
        }
        if completed.job.state == JobState::Succeeded {
            // Policy installation acknowledges its reconciliation before returning.
            // A caller waiting for indexing must not race that followup writer.
            self.inner
                .scheduler
                .wait_for_root_idle(&runtime.canonical_root)
                .await;
            if let Err(error) = self.ensure_watching(Arc::clone(&runtime)).await {
                warn!(%error, "index completed with pending watcher configuration");
            } else if let Err(error) = self.flush_watcher(&runtime).await {
                warn!(%error, "could not flush pending workspace changes after indexing");
            }
            // A filesystem event buffered during a rebuild can still be waiting for
            // debounce after the manual writer exits. Apply the admitted watch jobs
            // and their status invalidations before the next readiness inspection.
            runtime.settle_jobs(&self.inner.scheduler, None).await;
        }
        Ok(RuntimeIndexSubmission {
            job: completed.job,
            reused: submitted.reused,
            result: completed.result,
        })
    }

    pub(super) fn spawn_index_completion(
        &self,
        activity: RuntimeActivity,
        job_id: uuid::Uuid,
        target_revision: u64,
        template: IndexOptions,
        reconfigure: bool,
        detached_completion: Option<Arc<DetachedCompletion>>,
    ) {
        let manager = self.clone();
        tokio::spawn(async move {
            let Ok(completed) = manager.inner.scheduler.wait(job_id).await else {
                activity.forget_job_proof(job_id);
                if let Some(completion) = detached_completion {
                    completion.finish();
                }
                return;
            };
            activity.complete_job(&completed);
            if completed.job.state == JobState::Succeeded {
                let _ = manager
                    .on_index_succeeded(
                        Arc::clone(&activity),
                        completed.job.id,
                        target_revision,
                        template,
                        reconfigure,
                    )
                    .await;
            }
            if let Some(completion) = detached_completion {
                completion.finish();
            }
        });
    }

    /// Returns whether refresh work was scheduled or is already in flight.
    #[allow(clippy::too_many_lines)]
    pub(super) async fn refresh_index(
        &self,
        mut options: IndexOptions,
        wait: bool,
    ) -> Result<bool, EngineError> {
        let profiler = lifecycle_profiler();
        let _profile = profiler
            .as_ref()
            .map(|profiler| profiler.start("runtime.reconcile", None));
        let root = canonical_root(options.root.as_deref())
            .map_err(WorkspaceRuntimeError::into_engine_error)?;
        let runtime = self.runtime(root.clone(), &options)?;
        let reporter = options.on_progress.take();
        if !wait {
            // A submitted background job outlives the request that created it.
            options.signal = None;
        }
        let mut scheduled = false;
        loop {
            let refresh = if wait {
                runtime.refresh.lock().await
            } else {
                let Ok(refresh) = runtime.refresh.try_lock() else {
                    return Ok(true);
                };
                refresh
            };
            if !wait
                && let Some(job) = self.job_for_root(&root)
                && matches!(job.state, JobState::Queued | JobState::Running)
            {
                return Ok(true);
            }
            self.ensure_watching(Arc::clone(&runtime))
                .await
                .map_err(WorkspaceRuntimeError::into_engine_error)?;
            self.flush_watcher(&runtime).await?;
            if !wait
                && let Some(job) = self.job_for_root(&root)
                && matches!(job.state, JobState::Queued | JobState::Running)
            {
                return Ok(true);
            }
            // Apply proofs ourselves as well: completion callbacks can be scheduled
            // after scheduler waiters, and must not cause a duplicate reconciliation.
            if !runtime.settle_completed_jobs(&self.inner.scheduler)
                || self.inner.scheduler.has_active_root(&root)
            {
                if !wait {
                    return Ok(true);
                }
                // Coordination covers admission only. Every waiting request can
                // subscribe to shared jobs while another request waits for them.
                drop(refresh);
                self.inner
                    .scheduler
                    .wait_for_root_idle_with_progress(&root, reporter.clone())
                    .await;
                runtime
                    .settle_jobs(&self.inner.scheduler, reporter.clone())
                    .await;
                // The watcher may have buffered changes during the existing job.
                // Reacquire coordination and drain it before trusting the proof.
                continue;
            }
            if runtime.is_reconciled() {
                return Ok(scheduled);
            }
            runtime.invalidate_status();
            options.changes = vec![IndexChange::Rescan];
            let submitted = runtime
                .submit_tracked(&self.inner.scheduler, options.clone(), JobReason::Watch)
                .map_err(|error| WorkspaceRuntimeError::from(error).into_engine_error())?;
            record_watcher_batch(
                &runtime.canonical_root,
                options.changes.len(),
                submitted.job.id,
                true,
            );
            scheduled = true;
            {
                let manager = self.clone();
                let runtime = runtime.continuation();
                let job_id = submitted.job.id;
                tokio::spawn(async move {
                    let Ok(completed) = manager.inner.scheduler.wait(job_id).await else {
                        runtime.forget_job_proof(job_id);
                        return;
                    };
                    runtime.complete_job(&completed);
                    if completed.job.state == JobState::Succeeded
                        && let Err(error) = manager.ensure_watching(Arc::clone(&runtime)).await
                    {
                        warn!(%error, "search refresh watcher activation failed");
                    }
                });
            }
            if !wait {
                return Ok(true);
            }
            drop(refresh);
            let completed = self
                .inner
                .scheduler
                .wait_with_progress(submitted.job.id, reporter.clone())
                .await
                .map_err(|error| WorkspaceRuntimeError::from(error).into_engine_error())?;
            runtime.complete_job(&completed);
            ensure_refresh_succeeded(&completed.job)?;
            if completed
                .result
                .as_ref()
                .is_none_or(|result| result.files_failed != 0)
            {
                return Err(EngineError::storage_failure(
                    "index refresh left failed files",
                ));
            }
            // Flush again after indexing to include events that arrived during it.
        }
    }
}
