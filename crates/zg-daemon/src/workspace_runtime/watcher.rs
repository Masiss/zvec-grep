//! Native watcher activation, configuration, and the watcher event loop.

use std::{
    path::Path,
    sync::{Arc, Weak, atomic::Ordering},
};

use crate::job_scheduler::JobState;
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;
use tracing::warn;
use zg_engine::{
    EngineError,
    api::index::{IndexOptions, options::WorkspaceChange as IndexChange},
};
use zg_host_native::{
    AllowAllPaths, HostError, RootSpec, TaskControl, WatchRequest, WorkspaceChange,
    WorkspaceWatchSessionPort,
};

use super::{
    RuntimeActivity, RuntimeManagerInner, WorkspaceRuntime, WorkspaceRuntimeError,
    WorkspaceRuntimeManager, lock, map_host_error,
    observability::{lifecycle_profiler, record_watcher_batch},
};
use crate::job_scheduler::JobReason;

pub(super) struct WatcherHandle {
    configured_job: Option<uuid::Uuid>,
    barrier: mpsc::Sender<oneshot::Sender<()>>,
    cancellation: CancellationToken,
    session: Arc<dyn WorkspaceWatchSessionPort>,
    task: JoinHandle<()>,
}

impl WatcherHandle {
    pub(super) async fn close(self) -> Result<(), WorkspaceRuntimeError> {
        self.cancellation.cancel();
        let close_result = self.session.close().await;
        let join_result = self.task.await;
        close_result?;
        join_result.map_err(|error| {
            WorkspaceRuntimeError::Watcher(HostError::internal(format!(
                "workspace watcher orchestration failed: {error}"
            )))
        })?;
        Ok(())
    }

    async fn wait_for_pending_batches(&self) -> Result<(), EngineError> {
        let (sender, receiver) = oneshot::channel();
        self.barrier
            .send(sender)
            .await
            .map_err(|_| EngineError::resource_closed("workspace watcher has stopped"))?;
        receiver
            .await
            .map_err(|_| EngineError::resource_closed("workspace watcher barrier was interrupted"))
    }
}

impl super::WorkspaceRuntimeManager {
    pub(super) async fn flush_watcher(
        &self,
        runtime: &WorkspaceRuntime,
    ) -> Result<(), EngineError> {
        let watcher = runtime.watcher.lock().await;
        let Some(handle) = watcher.as_ref() else {
            return Err(EngineError::resource_closed(
                "workspace watcher is not active",
            ));
        };
        handle
            .session
            .flush_pending()
            .await
            .map_err(map_host_error)?;
        handle.wait_for_pending_batches().await
    }

    pub(super) async fn on_index_succeeded(
        &self,
        runtime: Arc<WorkspaceRuntime>,
        job_id: uuid::Uuid,
        revision: u64,
        template: IndexOptions,
        reconfigure: bool,
    ) -> Result<(), WorkspaceRuntimeError> {
        let Some(_activity) = RuntimeActivity::begin(&runtime, false) else {
            return Ok(());
        };
        runtime
            .indexed_revision
            .fetch_max(revision, Ordering::AcqRel);
        let result = if reconfigure {
            self.configure_watcher(Arc::clone(&runtime), Some((job_id, template)))
                .await
        } else {
            *lock(&runtime.index_template) = template;
            self.ensure_watching(Arc::clone(&runtime)).await
        };
        if result.is_err() {
            // A successor may already hold the workspace write lock. Keep the old
            // session alive and retry the pending policy after the writer drains.
            let manager = self.clone();
            tokio::spawn(async move {
                manager
                    .inner
                    .scheduler
                    .wait_for_root_idle(&runtime.canonical_root)
                    .await;
                if let Err(error) = manager.ensure_watching(Arc::clone(&runtime)).await {
                    warn!(%error, "pending watcher configuration could not be activated");
                }
            });
        }
        result
    }

    pub(super) fn ensure_watching(
        &self,
        runtime: Arc<WorkspaceRuntime>,
    ) -> futures::future::BoxFuture<'_, Result<(), WorkspaceRuntimeError>> {
        // Watch completion may trigger replacement of its own session; erase the
        // future type to break the configure -> watch loop -> configure type cycle.
        Box::pin(self.configure_watcher(runtime, None))
    }

    pub(super) async fn configure_watcher(
        &self,
        runtime: Arc<WorkspaceRuntime>,
        completed: Option<(uuid::Uuid, IndexOptions)>,
    ) -> Result<(), WorkspaceRuntimeError> {
        let profiler = lifecycle_profiler();
        let _profile = profiler
            .as_ref()
            .map(|profiler| profiler.start("watcher.start", None));
        if self.inner.closed.load(Ordering::Acquire) {
            return Ok(());
        }
        let Some(_activity) = RuntimeActivity::begin(&runtime, false) else {
            return Ok(());
        };
        let mut watcher = runtime.watcher.lock().await;
        if runtime.is_retired() || self.inner.closed.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Some(completed) = completed {
            *lock(&runtime.pending_watcher_configuration) = Some(completed);
        }
        let pending = lock(&runtime.pending_watcher_configuration).clone();
        let configured_job = pending.as_ref().map(|(id, _)| *id);
        if let Some(handle) = watcher.as_ref()
            && !handle.task.is_finished()
            && (configured_job.is_none() || handle.configured_job == configured_job)
        {
            lock(&runtime.pending_watcher_configuration).take();
            return Ok(());
        }
        runtime.require_reconciliation();
        let cancellation = self.inner.shutdown.child_token();
        let session = self
            .inner
            .watcher_factory
            .watch(
                &WatchRequest {
                    // The native factory resolves saved engine policy; test factories
                    // can still use this request solely as a root identifier.
                    root: RootSpec::new(runtime.canonical_root.clone(), Arc::new(AllowAllPaths)),
                },
                &TaskControl::new(cancellation.clone()),
            )
            .await?;
        if runtime.is_retired() || self.inner.closed.load(Ordering::Acquire) {
            cancellation.cancel();
            session.close().await?;
            return Ok(());
        }
        // Prepare the new policy before retiring the current session. A failed
        // initialization leaves the previous watcher running.
        if let Some(previous) = watcher.take() {
            previous.cancellation.cancel();
            if let Err(error) = previous.session.close().await {
                warn!(%error, "previous watcher close failed during replacement");
            }
            if let Err(error) = previous.task.await {
                warn!(%error, "previous watcher task failed during replacement");
            }
        }
        if let Some((_, template)) = pending {
            *lock(&runtime.index_template) = template;
            lock(&runtime.pending_watcher_configuration).take();
        }
        runtime.watcher_active.store(true, Ordering::Release);
        let weak_inner = Arc::downgrade(&self.inner);
        let weak_runtime = Arc::downgrade(&runtime);
        let task_session = Arc::clone(&session);
        let task_cancellation = cancellation.clone();
        let (barrier, barriers) = mpsc::channel(1);
        let task = tokio::spawn(async move {
            watch_loop(
                weak_inner,
                weak_runtime,
                task_session,
                task_cancellation,
                barriers,
            )
            .await;
        });
        let handle = watcher.insert(WatcherHandle {
            configured_job,
            barrier,
            cancellation,
            session,
            task,
        });
        // Cover the interval between indexing and installing a watcher, including
        // first activation. A barrier ensures the daemon has queued the reconciliation.
        handle.session.flush().await?;
        handle.wait_for_pending_batches().await?;
        Ok(())
    }

    pub(super) async fn stop_watching(
        &self,
        canonical_root: &Path,
    ) -> Result<(), WorkspaceRuntimeError> {
        let profiler = lifecycle_profiler();
        let _profile = profiler
            .as_ref()
            .map(|profiler| profiler.start("watcher.stop", None));
        let runtime = lock(&self.inner.runtimes).get(canonical_root).cloned();
        let Some(runtime) = runtime else {
            return Ok(());
        };
        Self::close_watcher(&runtime).await
    }
}

pub(super) async fn watch_loop(
    weak_inner: Weak<RuntimeManagerInner>,
    weak_runtime: Weak<WorkspaceRuntime>,
    session: Arc<dyn WorkspaceWatchSessionPort>,
    cancellation: CancellationToken,
    mut barriers: mpsc::Receiver<oneshot::Sender<()>>,
) {
    let control = TaskControl::new(cancellation);
    loop {
        let changes = tokio::select! {
            biased;
            batch = session.next_changes(&control) => batch,
            Some(acknowledge) = barriers.recv() => {
                let _ = acknowledge.send(());
                continue;
            }
        };
        let batch = match changes {
            Ok(batch) => batch,
            Err(HostError::Cancelled { .. } | HostError::ResourceClosed { .. }) => break,
            Err(error) => {
                warn!(%error, "workspace watcher session stopped");
                break;
            }
        };
        if batch.changes.is_empty() {
            continue;
        }
        let (Some(inner), Some(runtime)) = (weak_inner.upgrade(), weak_runtime.upgrade()) else {
            break;
        };
        if inner.closed.load(Ordering::Acquire) {
            break;
        }
        let Some(activity) = RuntimeActivity::begin(&runtime, false) else {
            break;
        };
        {
            let mut cache = lock(&runtime.index_status);
            cache.invalidate();
            cache.completion_baseline = None;
        }
        let revision = runtime.dirty_revision.fetch_add(1, Ordering::AcqRel) + 1;
        if batch.changes.iter().any(|change| {
            matches!(
                change,
                WorkspaceChange::Upsert(_)
                    | WorkspaceChange::Delete(_)
                    | WorkspaceChange::DeletePrefix(_)
            )
        }) {
            runtime.observe_file_changes(revision);
        }
        // One-operation consent must never authorize later watcher jobs.
        let mut options = lock(&runtime.index_template).clone();
        options.root = Some(runtime.canonical_root.clone());
        options.trace_id = None;
        options.changes = batch.changes;
        let change_count = options.changes.len();
        let rescan = options.changes.contains(&IndexChange::Rescan);
        if rescan {
            runtime.require_reconciliation();
        }
        let Ok(submitted) = runtime.submit_tracked(&inner.scheduler, options, JobReason::Watch)
        else {
            continue;
        };
        record_watcher_batch(
            &runtime.canonical_root,
            change_count,
            submitted.job.id,
            rescan,
        );
        let manager = WorkspaceRuntimeManager { inner };
        tokio::spawn(async move {
            let runtime = activity;
            let Ok(completed) = manager.inner.scheduler.wait(submitted.job.id).await else {
                runtime.forget_job_proof(submitted.job.id);
                return;
            };
            runtime.complete_job(&completed);
            if completed.job.state != JobState::Succeeded {
                return;
            }
            if let Err(error) = manager.ensure_watching(Arc::clone(&runtime)).await {
                warn!(%error, "watch successor could not activate pending configuration");
            }
        });
    }
    if let Some(runtime) = weak_runtime.upgrade() {
        runtime.require_reconciliation();
        runtime.watcher_active.store(false, Ordering::Release);
    }
}

impl WorkspaceRuntimeManager {
    pub(super) async fn close_watcher(
        runtime: &WorkspaceRuntime,
    ) -> Result<(), WorkspaceRuntimeError> {
        let handle = runtime.watcher.lock().await.take();
        let Some(handle) = handle else {
            return Ok(());
        };
        runtime
            .watcher_active
            .store(false, std::sync::atomic::Ordering::Release);
        handle.close().await
    }
}
