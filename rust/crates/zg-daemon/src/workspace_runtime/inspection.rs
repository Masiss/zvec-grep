//! Status inspection, runtime snapshots, and job lookup for resident workspaces.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};

use zg_engine::{
    EngineError, ZvecGrep,
    api::{
        index::IndexOptions,
        info::{InfoOptions, InfoResult},
    },
};

use super::{
    DetachedCompletion, RuntimeIndexSubmission, RuntimeManagerSnapshot,
    WorkspaceRuntimeError, WorkspaceRuntimeSnapshot, lock, lifecycle::RuntimeActivity,
    completions::MAX_RETAINED_DETACHED_COMPLETIONS,
};
use crate::job_scheduler::{IndexJobSnapshot, JobState};

impl super::WorkspaceRuntimeManager {
    /// Explicit inspection always reads disk. The runtime keeps the observation for cheap
    /// runtime snapshots, never as permission to skip a later freshness check.
    pub(crate) async fn info(
        &self,
        engine: &ZvecGrep,
        options: InfoOptions,
    ) -> Result<InfoResult, EngineError> {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(EngineError::resource_closed(
                "workspace runtimes have been closed",
            ));
        }
        let _activity = self.existing_activity(options.root.as_deref())?;
        if !options.include_status {
            return engine.info(options).await;
        }
        // Resolve a subdirectory to the owning workspace before taking a cache epoch.
        let metadata = engine
            .info(InfoOptions {
                root: options.root.clone(),
                include_status: false,
            })
            .await?;
        let runtime = self.runtime(
            metadata.root.clone(),
            &IndexOptions {
                root: Some(metadata.root.clone()),
                ..IndexOptions::default()
            },
        )?;
        loop {
            if let Some(guard) = runtime.status_flight.claim() {
                let result = self
                    .inspect_status(&runtime, engine, metadata.root.clone())
                    .await;
                runtime.status_flight.finish(result.as_ref().ok());
                drop(guard);
                return result;
            }
            if let Some(shared) = runtime.status_flight.join().await {
                return Ok(shared);
            }
            // The leader failed or was cancelled without a shareable
            // result; contend for leadership and inspect ourselves.
        }
    }

    pub(super) async fn inspect_status(
        &self,
        runtime: &RuntimeActivity,
        engine: &ZvecGrep,
        root: PathBuf,
    ) -> Result<InfoResult, EngineError> {
        let epoch = lock(&runtime.index_status).invalidate();
        let observed_job = self
            .job_for_root(&runtime.canonical_root)
            .map(|job| (job.id, job.state));
        let mut info = engine
            .info(InfoOptions {
                root: Some(root),
                include_status: true,
            })
            .await?;
        let current_job = self.job_for_root(&info.root).map(|job| (job.id, job.state));
        let busy = current_job
            .is_some_and(|(_, state)| matches!(state, JobState::Queued | JobState::Running));
        // Never restore ready after a watcher notification or job transition.
        if busy || current_job != observed_job || !runtime.record_status(epoch, &info, current_job)
        {
            info.status = None;
        }
        Ok(info)
    }


    pub(super) fn invalidate_status(&self, root: &Path) {
        if let Some(runtime) = lock(&self.inner.runtimes).get(root) {
            runtime.invalidate_status();
        }
    }

    pub(crate) fn snapshot(&self) -> RuntimeManagerSnapshot {
        RuntimeManagerSnapshot {
            active_runtimes: lock(&self.inner.runtimes).len(),
            jobs: self.inner.scheduler.snapshot(),
        }
    }

    pub(crate) fn runtime_snapshot(&self, canonical_root: &Path) -> WorkspaceRuntimeSnapshot {
        lock(&self.inner.runtimes).get(canonical_root).map_or_else(
            WorkspaceRuntimeSnapshot::default,
            |runtime| WorkspaceRuntimeSnapshot {
                watcher_active: runtime.watcher_active.load(Ordering::Acquire),
                dirty_revision: runtime.dirty_revision.load(Ordering::Acquire),
                indexed_revision: runtime.indexed_revision.load(Ordering::Acquire),
            },
        )
    }

    pub(crate) fn job_for_root(&self, canonical_root: &Path) -> Option<IndexJobSnapshot> {
        self.inner
            .scheduler
            .get_by_root(&canonical_root.to_path_buf())
    }

    pub(crate) fn job_views(&self) -> Vec<zg_daemon_protocol::JobView> {
        self.inner.scheduler.job_views()
    }

    #[cfg(test)]
    pub(crate) async fn wait_index_job(
        &self,
        id: uuid::Uuid,
    ) -> Result<RuntimeIndexSubmission, WorkspaceRuntimeError> {
        self.wait_index_job_with_progress(id, None).await
    }

    pub(crate) async fn wait_index_job_with_progress(
        &self,
        id: uuid::Uuid,
        reporter: Option<zg_engine::api::index::progress::IndexProgressReporter>,
    ) -> Result<RuntimeIndexSubmission, WorkspaceRuntimeError> {
        let completed = self
            .inner
            .scheduler
            .wait_with_progress(id, reporter)
            .await?;
        let detached_completion = lock(&self.inner.detached_completions).get(&id).cloned();
        if let Some(completion) = detached_completion {
            completion.wait().await;
        }
        Ok(RuntimeIndexSubmission {
            job: completed.job,
            reused: true,
            result: completed.result,
        })
    }

    pub(crate) fn cancel_job(&self, id: uuid::Uuid) -> bool {
        self.inner.scheduler.cancel_job(id)
    }

    pub(super) fn detached_completion(&self, id: uuid::Uuid) -> Arc<DetachedCompletion> {
        let mut completions = lock(&self.inner.detached_completions);
        if completions.len() >= MAX_RETAINED_DETACHED_COMPLETIONS {
            let finished = completions
                .iter()
                .filter(|(_, completion)| completion.pending.load(Ordering::Acquire) == 0)
                .map(|(id, _)| *id)
                .collect::<Vec<_>>();
            for id in finished {
                if completions.len() < MAX_RETAINED_DETACHED_COMPLETIONS {
                    break;
                }
                completions.remove(&id);
            }
        }
        Arc::clone(
            completions
                .entry(id)
                .or_insert_with(|| Arc::new(DetachedCompletion::new())),
        )
    }
}
