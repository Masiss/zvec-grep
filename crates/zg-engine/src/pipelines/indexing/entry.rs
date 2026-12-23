//! Indexing application entry points and read-only workspace index-status probe.
//!
//! Shared execution contracts live in `execution.rs`; the pass coordinator
//! (`plan_pass`, `run_index_pass`, `RunState`) lives in `pipeline.rs`.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::json;
use tokio_util::sync::CancellationToken;
use zg_host_native::{ScanRequest, ScanSnapshot, TaskControl, WorkspaceScannerPort};

use crate::{
    EngineError,
    api::{
        index::{
            progress::{
                DETAIL_FINALIZING_INDEX, DETAIL_INDEXING_COMPLETE, IndexProgress,
                IndexProgressPhase,
            },
            result::IndexResult,
        },
        info::result::IndexStats,
    },
    domain::{FileRecord, Workspace},
};

use super::embedding_control::resolve_index_batch_policy;
use super::execution::{IndexingContext, Metrics, ProgressBase, report};
use super::pipeline::{IndexPassResult, PlannedPass, run_index_pass};
use super::planning::{DiffPlan, compute_diff, resolve_status_modifications};
use super::resource_profile;
use super::scan::{
    classify_files_shared, host_root, map_host_error, task_control, throw_if_cancelled,
};
use super::storage::{IndexStorage, PlanScope};

#[cfg(test)]
pub(crate) async fn index_workspace(
    context: &IndexingContext<'_>,
) -> Result<IndexResult, EngineError> {
    index_workspace_with_digest(context, None)
        .await
        .map(|(result, _digest)| result)
}

/// Like `index_workspace`, also returning the first pass's whole-tree
/// freshness digest when it scanned the whole tree (see `PlannedPass`), so
/// the service does not need a separate pre-pass walk for the sidecar.
pub(crate) async fn index_workspace_with_digest(
    context: &IndexingContext<'_>,
    precomputed_plan: Option<PlannedPass>,
) -> Result<(IndexResult, Option<super::freshness_probe::TreeDigest>), EngineError> {
    validate_context(context)?;
    let started = Instant::now();
    resource_profile::snapshot(
        "index_pipeline_start",
        json!({"source_root": context.workspace.source_root().display().to_string()}),
    );
    let mut metrics = Metrics::default();
    let mut model_prepared = false;

    let first = run_index_pass(
        context,
        &mut metrics,
        None,
        &[],
        &mut model_prepared,
        precomputed_plan,
    )
    .await?;
    let before_digest = first.tree_digest.clone();
    let mut passes = vec![first];
    if passes[0].stats.files_failed > 0 {
        let succeeded = passes[0].stats.files_indexed;
        let files_total = passes[0].diff.pending_count();
        report(
            context,
            IndexProgress {
                phase: IndexProgressPhase::Scanning,
                files_total: Some(files_total),
                files_indexed: Some(succeeded),
                files_failed: Some(passes[0].stats.files_failed),
                detail: Some(format!(
                    "retrying {} failed files",
                    passes[0].stats.files_failed
                )),
                embedding: None,
            },
        );
        passes.push(
            run_index_pass(
                context,
                &mut metrics,
                Some(ProgressBase {
                    files_succeeded: succeeded,
                    files_total,
                }),
                &passes[0].stats.failed_files,
                &mut model_prepared,
                None,
            )
            .await?,
        );
    }

    throw_if_cancelled(context.signal.as_ref())?;
    let final_pass = passes.last().expect("an index pass is always present");
    report(
        context,
        IndexProgress::phase(IndexProgressPhase::Finalizing)
            .files(
                final_pass.diff.pending_count(),
                final_pass.stats.files_indexed + final_pass.stats.files_failed,
                final_pass.stats.files_failed,
            )
            .detail(DETAIL_FINALIZING_INDEX.to_owned()),
    );
    resource_profile::snapshot("finalize_start", json!({}));
    let finalize_started = Instant::now();
    let optimize_stages = context.storage.finalize().map_err(|error| {
        if error.code() == EngineError::RESOURCE_BUSY {
            error
        } else {
            EngineError::storage_failure(format!("failed to finalize index storage: {error}"))
        }
    })?;
    metrics.record("index_optimize", finalize_started.elapsed(), 1);
    resource_profile::snapshot(
        "finalize_end",
        json!({"elapsed_us": finalize_started.elapsed().as_micros()}),
    );
    // Stages run sequentially. Fragment maintenance happens outside the store
    // state lock; scalar maintenance holds it. Durations are wall durations,
    // not additive shares of `index_optimize`.
    for (name, duration) in optimize_stages {
        metrics.record(&name, duration, 1);
    }

    let result = build_index_result(&passes, started.elapsed(), metrics);
    resource_profile::snapshot(
        "index_pipeline_result_ready",
        json!({
            "elapsed_us": started.elapsed().as_micros(),
            "files_scanned": result.files_scanned,
            "files_added": result.files_added,
            "files_modified": result.files_modified,
            "files_failed": result.files_failed,
            "entities_created": result.entities_created,
        }),
    );
    if result.files_failed > 0 {
        report(
            context,
            IndexProgress::phase(IndexProgressPhase::Done)
                .files(
                    final_pass.diff.pending_count(),
                    final_pass.stats.files_indexed,
                    result.files_failed,
                )
                .detail("indexing completed with failed files".to_owned()),
        );
        return Ok((result, before_digest));
    }

    report(
        context,
        IndexProgress::phase(IndexProgressPhase::Done)
            .files(
                final_pass.diff.pending_count(),
                final_pass.stats.files_indexed,
                0,
            )
            .detail(DETAIL_INDEXING_COMPLETE.to_owned()),
    );
    Ok((result, before_digest))
}

pub(crate) async fn get_workspace_index_status(
    workspace: &Workspace,
    storage: &dyn IndexStorage,
    scanner: &dyn WorkspaceScannerPort,
    signal: Option<CancellationToken>,
    detailed: bool,
) -> Result<IndexStats, EngineError> {
    let stored_files = Arc::new(storage.plan_read(PlanScope::Full)?.files);
    let control = task_control(signal);
    let snapshot = scanner
        .discover(
            &ScanRequest {
                roots: vec![host_root(workspace)?],
                scope_paths: Vec::new(),
            },
            &control,
        )
        .await
        .map_err(map_host_error)?;
    let mut diff = status_diff(workspace, &stored_files, snapshot, &control).await?;
    if detailed {
        resolve_status_modifications(scanner, &control, &mut diff).await?;
    }
    Ok(index_stats(&diff, &stored_files))
}

/// Classifies an already-discovered tree against the current read-only index.
/// Used only for the non-detailed query refresh check, where the sidecar probe
/// has already walked the tree and retained its snapshot.
pub(crate) async fn get_workspace_index_status_from_snapshot(
    workspace: &Workspace,
    storage: &dyn IndexStorage,
    snapshot: ScanSnapshot,
    signal: Option<CancellationToken>,
) -> Result<IndexStats, EngineError> {
    let stored_files = Arc::new(storage.plan_read(PlanScope::Full)?.files);
    let control = task_control(signal);
    let diff = status_diff(workspace, &stored_files, snapshot, &control).await?;
    Ok(index_stats(&diff, &stored_files))
}

async fn status_diff(
    workspace: &Workspace,
    stored_files: &Arc<Vec<FileRecord>>,
    snapshot: ScanSnapshot,
    control: &TaskControl,
) -> Result<DiffPlan, EngineError> {
    let (discovered_files, _) =
        classify_files_shared(workspace, snapshot.files, Arc::clone(stored_files), control).await?;
    Ok(compute_diff(discovered_files, stored_files))
}

fn index_stats(diff: &DiffPlan, stored_files: &[FileRecord]) -> IndexStats {
    let pending_files = stored_files
        .iter()
        .filter(|file| !file.index_status().is_indexed() && !file.index_status().is_skipped())
        .collect::<Vec<_>>();
    let indexed_files = stored_files
        .iter()
        .filter(|file| file.index_status().is_indexed())
        .collect::<Vec<_>>();

    IndexStats {
        files_scanned: diff.files_scanned,
        files_stored: stored_files.len(),
        files_indexed: indexed_files.len(),
        entities_indexed: indexed_files
            .iter()
            .map(|file| file.index_status().entity_count())
            .sum(),
        indexed_size_bytes: indexed_files
            .iter()
            .map(|file| file.snapshot().size_bytes)
            .sum(),
        files_pending: pending_files.len(),
        failed_files: pending_files
            .iter()
            .filter_map(|file| {
                file.index_status()
                    .error()
                    .map(|reason| crate::api::info::result::FailedFile {
                        path: file.relative_path().to_path_buf(),
                        reason: reason.to_owned(),
                    })
            })
            .collect(),
        files_failed: pending_files
            .iter()
            .filter(|file| file.index_status().error().is_some())
            .count(),
        files_added: diff.added,
        files_modified: diff.modified,
        files_deleted: diff.deleted.len(),
        files_unchanged: diff.unchanged,
    }
}

fn validate_context(context: &IndexingContext<'_>) -> Result<(), EngineError> {
    // Writability is checked against the plan snapshot in plan_pass.
    if !context.workspace.index_enabled() {
        return Err(EngineError::invalid_argument(
            "indexing requires an enabled workspace",
        ));
    }
    if context.embedding_models.len() != 1 {
        return Err(EngineError::invalid_argument(
            "indexing requires exactly one embedding model",
        ));
    }
    let index = context
        .workspace
        .index()
        .descriptor()
        .expect("enabled workspace");
    if context.embedding_models.len() != index.embeddings().len() {
        return Err(EngineError::invalid_argument(
            "runtime models differ from workspace models",
        ));
    }
    for model in context.embedding_models.iter() {
        let schema = index
            .embeddings()
            .into_iter()
            .find(|schema| schema.model().reference() == model.info().model().reference())
            .ok_or_else(|| {
                EngineError::invalid_argument("runtime model is not in workspace index")
            })?;
        schema
            .ensure_index_compatible(model.info())
            .map_err(|error| error.with_help("Rebuild the index with `zg --index --rebuild`."))?;
        let _ = resolve_index_batch_policy(context.embedding_concurrency, &**model)?;
    }
    Ok(())
}

fn build_index_result(
    passes: &[IndexPassResult],
    duration: Duration,
    mut metrics: Metrics,
) -> IndexResult {
    let first = &passes[0];
    let final_pass = passes.last().expect("an index pass is always present");
    record_reconcile_timings(&mut metrics, passes);
    let (timings, counters) = metrics.into_profile();
    IndexResult {
        files_scanned: first.files_scanned,
        files_added: passes.iter().map(|pass| pass.diff.added).sum(),
        files_modified: passes.iter().map(|pass| pass.diff.modified).sum(),
        files_pending: passes.iter().map(|pass| pass.diff.pending).sum(),
        files_deleted: passes.iter().map(|pass| pass.diff.deleted.len()).sum(),
        files_unchanged: first.diff.unchanged,
        files_failed: final_pass.stats.files_failed,
        failed_files: final_pass
            .stats
            .failed_files
            .iter()
            .zip(&final_pass.stats.failed_reasons)
            .map(|(path, reason)| crate::api::info::result::FailedFile {
                path: path.clone(),
                reason: reason.clone(),
            })
            .collect(),
        entities_created: passes.iter().map(|pass| pass.stats.entities_created).sum(),
        duration_micros: duration.as_micros().try_into().unwrap_or(u64::MAX),
        timings,
        counters,
        skipped: first.skipped.clone(),
        skipped_counts: first.skipped_counts.clone(),
    }
}

fn record_reconcile_timings(metrics: &mut Metrics, passes: &[IndexPassResult]) {
    let mut reads = 0;
    let mut hit_files = 0;
    let mut miss_files = 0;
    let mut reused = 0;
    let mut content_addressed = 0;
    let mut embeddings = 0;
    let mut read_micros = 0_u64;
    let mut fetch_micros = 0_u64;
    let mut embedding_requests = 0;
    let mut embedding_unique = 0;
    let mut cross_file_duplicates = 0;
    for pass in passes {
        let stats = &pass.stats;
        embedding_requests += stats.embedding_requests;
        embedding_unique += stats.embedding_unique_inputs;
        cross_file_duplicates += stats.embedding_cross_file_duplicates;
        reads += stats.reconcile_row_reads;
        hit_files += stats.reconcile_row_hit_files;
        miss_files += stats.reconcile_row_miss_files;
        reused += stats.reconcile_vectors_reused;
        content_addressed += stats.reconcile_content_addressed_reused;
        embeddings += stats.reconcile_embeddings_computed;
        read_micros = read_micros.saturating_add(stats.reconcile_row_read_micros);
        fetch_micros = fetch_micros.saturating_add(stats.reconcile_vector_fetch_micros);
    }
    metrics.record(
        "index_reconcile_row_read",
        Duration::from_micros(read_micros),
        reads,
    );
    metrics.measure("index_reconcile_row_hit", (hit_files) as u64);
    metrics.measure("index_reconcile_row_miss", (miss_files) as u64);
    metrics.record(
        "index_reconcile_vector_fetch",
        Duration::from_micros(fetch_micros),
        reused,
    );
    metrics.measure("index_reconcile_embeddings_computed", (embeddings) as u64);
    metrics.measure(
        "index_reconcile_content_addressed_reused",
        (content_addressed) as u64,
    );
    metrics.measure("index_embedding_requests", (embedding_requests) as u64);
    metrics.measure("index_embedding_unique_inputs", (embedding_unique) as u64);
    metrics.measure(
        "index_embedding_cross_file_duplicates",
        (cross_file_duplicates) as u64,
    );
}
