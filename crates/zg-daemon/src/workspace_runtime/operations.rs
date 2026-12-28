//! `IndexOperationProvider` implementation delegating to the runtime manager.

use std::path::Path;

use tracing::warn;
use zg_engine::{
    EngineError, ZvecGrep,
    api::{
        context::{ContextOptions, ContextResult, options::RefreshPolicy},
        index::IndexOptions,
        info::{InfoOptions, InfoResult},
        retrieval::{RetrievalRefreshDisposition, RetrievalRequest, RetrievalResult},
    },
};
use zg_transport_mcp::{
    IndexOperationError, IndexOperationProvider, IndexOperationResult, IndexRuntimeSnapshot,
};

use super::{
    WorkspaceRuntimeError, WorkspaceRuntimeManager, canonical_root, lock,
    search::{wait_for_search_admission, wait_for_search_refresh},
};
use crate::job_scheduler::JobState;

#[async_trait::async_trait]
impl IndexOperationProvider for WorkspaceRuntimeManager {
    fn supports_background_indexing(&self) -> bool {
        true
    }

    fn supports_retrieval(&self) -> bool {
        true
    }
    async fn submit_index(
        &self,
        options: IndexOptions,
        wait: bool,
    ) -> Result<IndexOperationResult, EngineError> {
        let submitted = WorkspaceRuntimeManager::submit_index(self, options, wait)
            .await
            .map_err(WorkspaceRuntimeError::into_engine_error)?;
        Ok(IndexOperationResult {
            root: submitted.job.canonical_root,
            job_id: submitted.job.id.to_string(),
            state: submitted.job.state,
            reused: submitted.reused,
            error: submitted.job.error.map(|error| IndexOperationError {
                report: error.report,
                retryable: error.retryable,
            }),
            result: submitted.result,
        })
    }

    async fn info(
        &self,
        engine: &ZvecGrep,
        options: InfoOptions,
    ) -> Result<InfoResult, EngineError> {
        WorkspaceRuntimeManager::info(self, engine, options).await
    }

    async fn search(
        &self,
        engine: &ZvecGrep,
        mut request: ContextOptions,
    ) -> Result<ContextResult, EngineError> {
        // In-process callers without a request token must still be interruptible at shutdown.
        if request.signal.is_none() {
            request.signal = Some(self.inner.shutdown.child_token());
        }
        if request.rg {
            return engine.context(request).await;
        }
        let _activity = self.existing_activity(request.root.as_deref())?;
        let before = _activity
            .as_ref()
            .map(|runtime| runtime.search_freshness())
            .unwrap_or_default();
        let policy = request.refresh.unwrap_or(if request.auto_update {
            RefreshPolicy::Background
        } else {
            RefreshPolicy::Off
        });
        request.auto_update = false;
        request.refresh = Some(policy);
        let options = IndexOptions {
            root: request.root.clone(),
            on_progress: request.on_progress.clone(),
            signal: request.signal.clone(),
            allow_remote: request.allow_remote,
            authorized_remote: request.authorized_remote.clone(),
            embedding_concurrency: request.embedding_concurrency,
            lock_timeout_ms: request.lock_timeout_ms,
            runtime_device: request.device,
            runtime_model_cache: request.model_cache.clone(),
            ..IndexOptions::default()
        };
        if matches!(policy, RefreshPolicy::Off | RefreshPolicy::Background) {
            // Query first so our own refresh cannot lock out the current-index read.
            // A successful query also proves that this operation is not creating an index.
            let mut reply = engine.context(request).await?;
            let mut options = options;
            options.root = Some(reply.root.clone());
            reply.background_refresh = Some(if policy == RefreshPolicy::Off {
                "off".to_owned()
            } else {
                match self.refresh_index(options, false).await {
                    Ok(true) => "scheduled".to_owned(),
                    Ok(false) => "idle".to_owned(),
                    Err(error) => {
                        warn!(%error, "search background refresh could not be scheduled");
                        "failed".to_owned()
                    }
                }
            });
            let after = self.search_freshness_for(&reply.root)?;
            self.finalize_search_reply(&mut reply, before, after);
            return Ok(reply);
        }
        let requested_root = canonical_root(request.root.as_deref())
            .map_err(WorkspaceRuntimeError::into_engine_error)?;
        let root = lock(&self.inner.runtimes)
            .keys()
            .filter(|root| requested_root.starts_with(root))
            .max_by_key(|root| root.components().count())
            .cloned()
            .unwrap_or(requested_root);
        let _refresh_activity = wait_for_search_refresh(&request, async {
            let info = wait_for_search_admission(&request, async {
                self.inner
                    .scheduler
                    .wait_for_root_idle_with_progress(&root, request.on_progress.clone())
                    .await;
                // Metadata admission also waits on writers outside this daemon.
                engine
                    .info(InfoOptions {
                        root: request.root.clone(),
                        include_status: false,
                    })
                    .await
            })
            .await?;
            info.compatibility
                .ensure_compatible()
                .map_err(|error| error.with_workspace_root(&info.root))?;
            if !info.indexed {
                // Preserve the engine's missing-index error without silently creating one.
                return Ok(None);
            }
            let activity = self.runtime(info.root.clone(), &options)?;
            let mut options = options;
            options.root = Some(info.root);
            self.refresh_index(options, true).await?;
            Ok(Some(activity))
        })
        .await?;
        // Resident Wait reconciles delivered watcher events. OS notifications
        // still in flight belong to a later refresh, not a second disk scan.
        let before = _refresh_activity
            .as_ref()
            .map(|runtime| runtime.search_freshness())
            .unwrap_or_default();
        let mut reply = engine.context_after_refresh(request).await?;
        let after = _refresh_activity
            .as_ref()
            .map(|runtime| runtime.search_freshness())
            .unwrap_or_default();
        reply.background_refresh = Some("idle".to_owned());
        self.finalize_search_reply(&mut reply, before, after);
        Ok(reply)
    }

    async fn retrieve(
        &self,
        engine: &ZvecGrep,
        mut request: RetrievalRequest,
    ) -> Result<RetrievalResult, EngineError> {
        if request.signal.is_none() {
            request.signal = Some(self.inner.shutdown.child_token());
        }
        let _activity = self.existing_activity(Some(&request.root))?;
        let before = _activity
            .as_ref()
            .map(|runtime| runtime.search_freshness())
            .unwrap_or_default();
        let policy = request.refresh.unwrap_or(RefreshPolicy::Off);
        request.refresh = Some(policy);
        let index_options = IndexOptions {
            root: Some(request.root.clone()),
            signal: request.signal.clone(),
            allow_remote: request.allow_remote,
            authorized_remote: request.authorized_remote.clone(),
            ..IndexOptions::default()
        };
        if matches!(policy, RefreshPolicy::Off | RefreshPolicy::Background) {
            let mut result = engine.retrieve(request.clone()).await?;
            let disposition = if policy == RefreshPolicy::Off {
                RetrievalRefreshDisposition::Off
            } else {
                match self
                    .refresh_index(
                        IndexOptions {
                            root: Some(result.workspace_root.clone()),
                            ..index_options
                        },
                        false,
                    )
                    .await
                {
                    Ok(true) => RetrievalRefreshDisposition::Scheduled,
                    Ok(false) => RetrievalRefreshDisposition::Idle,
                    Err(error) => {
                        warn!(%error, "retrieval background refresh could not be scheduled");
                        RetrievalRefreshDisposition::Failed
                    }
                }
            };
            result.refresh = disposition;
            for observation in &mut result.observations {
                observation.refresh_disposition = Some(
                    match disposition {
                        RetrievalRefreshDisposition::Off => "off",
                        RetrievalRefreshDisposition::Scheduled => "scheduled",
                        RetrievalRefreshDisposition::Idle => "idle",
                        RetrievalRefreshDisposition::Failed => "failed",
                        RetrievalRefreshDisposition::CurrentView => "current_view",
                        RetrievalRefreshDisposition::WaitSatisfied => "wait_satisfied",
                    }
                    .to_owned(),
                );
            }
            return Ok(result);
        }

        let control = ContextOptions {
            root: Some(request.root.clone()),
            refresh: Some(policy),
            signal: request.signal.clone(),
            ..ContextOptions::default()
        };
        let requested_root = canonical_root(Some(&request.root))
            .map_err(WorkspaceRuntimeError::into_engine_error)?;
        let root = lock(&self.inner.runtimes)
            .keys()
            .filter(|root| requested_root.starts_with(root))
            .max_by_key(|root| root.components().count())
            .cloned()
            .unwrap_or(requested_root);
        let _refresh_activity = wait_for_search_refresh(&control, async {
            let info = wait_for_search_admission(&control, async {
                self.inner.scheduler.wait_for_root_idle(&root).await;
                engine
                    .info(InfoOptions {
                        root: Some(request.root.clone()),
                        include_status: false,
                    })
                    .await
            })
            .await?;
            info.compatibility
                .ensure_compatible()
                .map_err(|error| error.with_workspace_root(&info.root))?;
            if !info.indexed {
                return Ok(None);
            }
            let activity = self.runtime(info.root.clone(), &index_options)?;
            let mut options = index_options.clone();
            options.root = Some(info.root);
            self.refresh_index(options, true).await?;
            Ok(Some(activity))
        })
        .await?;
        // The engine intentionally repeats its normal Wait check until a trusted
        // resident refresh handoff is designed. The duplicate work is measured.
        let mut result = engine.retrieve(request).await?;
        let after = _refresh_activity
            .as_ref()
            .map(|runtime| runtime.search_freshness())
            .unwrap_or_default();
        result.refresh = RetrievalRefreshDisposition::WaitSatisfied;
        for observation in &mut result.observations {
            observation.refresh_disposition = Some(if after.changed_since(before) {
                "wait_changed".to_owned()
            } else {
                "wait_idle".to_owned()
            });
        }
        Ok(result)
    }

    async fn drop_index(&self, options: InfoOptions) -> Result<bool, EngineError> {
        WorkspaceRuntimeManager::drop_index(self, options)
            .await
            .map_err(WorkspaceRuntimeError::into_engine_error)
    }

    fn runtime_snapshot(&self, root: &Path) -> Option<IndexRuntimeSnapshot> {
        let canonical_root = std::fs::canonicalize(root).ok()?;
        let runtime = lock(&self.inner.runtimes).get(&canonical_root).cloned()?;
        let snapshot = WorkspaceRuntimeManager::runtime_snapshot(self, &canonical_root);
        let job = self.job_for_root(&canonical_root);
        let active = job
            .as_ref()
            .is_some_and(|job| matches!(job.state, JobState::Queued | JobState::Running));
        let index_status = if active {
            None
        } else {
            let cache = lock(&runtime.index_status);
            let current_job = job.as_ref().map(|job| (job.id, job.state));
            (cache.job == current_job)
                .then(|| cache.snapshot.clone())
                .flatten()
        };
        Some(IndexRuntimeSnapshot {
            index_status,
            completion_baseline: active
                .then(|| lock(&runtime.index_status).completion_baseline.clone())
                .flatten(),
            watcher_active: snapshot.watcher_active,
            dirty_revision: snapshot.dirty_revision,
            indexed_revision: snapshot.indexed_revision,
            active_job_id: job.as_ref().map(|job| job.id.to_string()),
            job_state: job.as_ref().map(|job| job.state),
            progress: job.as_ref().and_then(|job| job.progress.clone()),
            error: job.and_then(|job| {
                job.error.map(|error| IndexOperationError {
                    report: error.report,
                    retryable: error.retryable,
                })
            }),
        })
    }
}
