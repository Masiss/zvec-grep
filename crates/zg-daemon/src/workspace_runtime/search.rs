//! Search freshness reporting and refresh-admission waits.

use std::{path::Path, time::Instant};

use zg_engine::{
    EngineError,
    api::context::{ContextOptions, ContextResult},
};
use zg_transport_mcp::{IndexOperationProvider, IndexOperationState, IndexRuntimeSnapshot};

use super::{
    SearchFreshness, WorkspaceRuntimeManager, lock,
    observability::record_refresh_admission,
};
use crate::job_scheduler::{IndexJobSnapshot, JobReason, JobState};

impl WorkspaceRuntimeManager {
    pub(super) fn search_freshness_for(&self, root: &Path) -> Result<SearchFreshness, EngineError> {
        Ok(self
            .existing_activity(Some(root))?
            .as_ref()
            .map(|runtime| runtime.search_freshness())
            .unwrap_or_default())
    }

    pub(super) fn finalize_search_reply(
        &self,
        reply: &mut ContextResult,
        before: SearchFreshness,
        after: SearchFreshness,
    ) {
        set_search_freshness(reply, before, after);
        let manual_update = self.job_for_root(&reply.root).is_some_and(|job| {
            job.reason == JobReason::Manual
                && matches!(job.state, JobState::Queued | JobState::Running)
        });
        let needs_repair = lock(&self.inner.runtimes)
            .get(&reply.root)
            .is_some_and(|runtime| lock(&runtime.index_status).needs_repair);
        reply.indexing = search_indexing_status(
            reply,
            IndexOperationProvider::runtime_snapshot(self, &reply.root).as_ref(),
            manual_update || needs_repair,
        );
    }
}

pub(super) fn set_search_freshness(
    reply: &mut ContextResult,
    before: SearchFreshness,
    after: SearchFreshness,
) {
    let stale = after.changed_since(before) || reply.has_stale_items();
    reply.freshness = Some(if stale { "possibly_stale" } else { "fresh" }.to_owned());
}

pub(super) fn search_indexing_status(
    reply: &ContextResult,
    runtime: Option<&IndexRuntimeSnapshot>,
    index_not_ready: bool,
) -> Option<zg_engine::api::context::result::ContextIndexingStatus> {
    use zg_engine::api::context::result::ContextIndexingStatus;

    let stats = runtime
        .and_then(|runtime| {
            runtime
                .index_status
                .as_ref()
                .or(runtime.completion_baseline.as_ref())
        })
        .and_then(|snapshot| snapshot.stats.as_ref());
    if reply.freshness.as_deref() != Some("possibly_stale") && !index_not_ready {
        return None;
    }
    let refresh_state = runtime.and_then(|runtime| runtime.job_state).map_or_else(
        || match reply.background_refresh.as_deref() {
            Some("scheduled") => "queued",
            Some("failed") => "failed",
            _ => "idle",
        },
        |state| match state {
            IndexOperationState::Queued => "queued",
            IndexOperationState::Running => "running",
            IndexOperationState::Succeeded => "succeeded",
            IndexOperationState::Failed => "failed",
            IndexOperationState::Cancelled => "cancelled",
        },
    );
    let mut completion = stats.map(|stats| (stats.files_unchanged, stats.files_scanned));
    if refresh_state == "running"
        && let Some(progress) = runtime.and_then(|runtime| runtime.progress.as_ref())
    {
        let succeeded = progress
            .files_indexed
            .map(|indexed| indexed.saturating_sub(progress.files_failed.unwrap_or(0)));
        completion = match completion {
            Some((completed, total)) => Some((
                completed.saturating_add(succeeded.unwrap_or(0)).min(total),
                total,
            )),
            None => succeeded.zip(progress.files_total),
        };
    }
    Some(ContextIndexingStatus {
        state: refresh_state.to_owned(),
        completed: completion.map(|(completed, _)| completed),
        total: completion.map(|(_, total)| total),
    })
}

pub(super) async fn wait_for_search_refresh<T>(
    request: &ContextOptions,
    work: impl std::future::Future<Output = Result<T, EngineError>>,
) -> Result<T, EngineError> {
    let cancelled = async {
        match &request.signal {
            Some(signal) => signal.cancelled().await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        biased;
        () = cancelled => Err(EngineError::cancelled("search refresh wait was cancelled")),
        result = work => result,
    }
}

pub(super) async fn wait_for_search_admission<T>(
    request: &ContextOptions,
    work: impl std::future::Future<Output = Result<T, EngineError>>,
) -> Result<T, EngineError> {
    let timeout = std::time::Duration::from_millis(request.lock_timeout_ms.unwrap_or(30_000));
    let started = Instant::now();
    let deadline = tokio::time::Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| EngineError::invalid_argument("workspace lock timeout is too large"))?;
    let result = tokio::time::timeout_at(deadline, work).await;
    record_refresh_admission(
        request,
        started.elapsed().as_millis(),
        if result.is_ok() {
            "admitted"
        } else {
            "timeout"
        },
    );
    result
        .map_err(|_| EngineError::resource_busy("timed out waiting for search refresh admission"))?
}

pub(super) fn ensure_refresh_succeeded(job: &IndexJobSnapshot) -> Result<(), EngineError> {
    if job.state == JobState::Succeeded {
        Ok(())
    } else {
        Err(job.error.as_ref().map_or_else(
            || EngineError::cancelled("index refresh did not complete successfully"),
            |error| EngineError::from_report(error.report.clone()),
        ))
    }
}
