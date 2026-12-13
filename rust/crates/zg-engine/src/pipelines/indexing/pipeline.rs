use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use futures_util::{StreamExt, stream::FuturesUnordered};
use tokio::task::JoinHandle;

/// Running embedding batches on the blocking pool. See `push_embedding`
/// for why these are not runtime tasks. Completion order does not matter:
/// commits are per-file independent.
type RunningEmbeddings =
    FuturesUnordered<JoinHandle<Result<EmbeddingBatchOutcome, ModelError>>>;
use serde_json::json;

use super::resource_profile;
use tokio_util::sync::CancellationToken;
use zg_host_native::{
    DiscoveredFile, HostError, HostErrorSite, ReadBatchRequest, RootSpec, ScanRequest,
    SourceFile as HostSource, TaskControl, WorkspaceScannerPort,
};

#[cfg(test)]
use zg_host_native::ScanSnapshot;

use crate::{
    EngineError, ErrorSite,
    api::{
        index::{
            options::WorkspaceChange,
            progress::{
                DETAIL_FINALIZING_INDEX, DETAIL_INDEXING_COMPLETE, IndexEmbeddingProgress,
                IndexProgress, IndexProgressPhase, IndexProgressReporter,
            },
            result::{CounterEntry, IndexResult, SkippedFile, SkippedFileReason, TimingEntry},
        },
        info::result::IndexStats,
    },
    domain::{
        Content, ContentKind, Entity, EntityFragment, EntityMetadata, FileCategory,
        FileFormat, FileRecord, SourcePath, Workspace,
        model::{EmbeddingModelInfo, EmbeddingResult},
    },
    extraction::{
        SourceKind, source_kind, },
    file_selection::ScanPolicy,
    models::{
        EmbeddingConcurrencyDefaults, EmbeddingOptions, EmbeddingPrepareOptions, ModelError,
        ModelRuntimeLease,
    },
};

use super::budget::{Budget, PREPARED_FILE_BYTES, SOURCE_FILE_BYTES};
#[cfg(test)]
use crate::storage::types::BulkIngestFile;
use super::storage::{FileCommit, IndexStorage, PlanScope};
use super::{model_progress};
use super::commit_sink::{CommitMode, CommitSink};
#[cfg(test)]
use super::commit_sink::{bulk_commit_native_row_count, commit_incremental_file};
pub(super) use super::planning::{
    DiffPlan, ScannedFile, compute_diff, delete_stale_files,
    file_is_unchanged, resolve_scanned_identities, resolve_status_modifications,
};
pub(super) use super::prepare::*;
use super::embedding_control::{
    EmbeddingScheduler, resolve_index_batch_policy,
};

const MAX_SKIPPED_FILE_SAMPLES: usize = 20;
// All default file-size limits are at least this large.
const MIN_DEFAULT_FILE_SIZE_BYTES: u64 = 1024 * 1024;

#[async_trait]
pub(crate) trait IndexEmbeddingRuntime: Send + Sync {
    fn info(&self) -> &EmbeddingModelInfo;

    fn identity_is_stable(&self) -> bool {
        true
    }

    /// Complete embedding-function identity; `None` disables persisted reuse.
    fn embedding_identity(&self) -> Option<String> {
        None
    }

    fn concurrency_defaults(&self) -> EmbeddingConcurrencyDefaults;

    async fn prepare(
        &self,
        options: EmbeddingPrepareOptions,
        progress: Option<IndexProgressReporter>,
    ) -> Result<(), ModelError>;

    async fn embed(
        &self,
        contents: &[Vec<Content>],
        options: EmbeddingOptions,
        progress: Option<IndexProgressReporter>,
    ) -> Result<EmbeddingResult, ModelError>;
}

#[async_trait]
impl<T: IndexEmbeddingRuntime + ?Sized> IndexEmbeddingRuntime for Arc<T> {
    fn info(&self) -> &EmbeddingModelInfo {
        (**self).info()
    }

    fn identity_is_stable(&self) -> bool {
        (**self).identity_is_stable()
    }

    fn embedding_identity(&self) -> Option<String> {
        (**self).embedding_identity()
    }

    fn concurrency_defaults(&self) -> EmbeddingConcurrencyDefaults {
        (**self).concurrency_defaults()
    }

    async fn prepare(
        &self,
        options: EmbeddingPrepareOptions,
        progress: Option<IndexProgressReporter>,
    ) -> Result<(), ModelError> {
        (**self).prepare(options, progress).await
    }

    async fn embed(
        &self,
        contents: &[Vec<Content>],
        options: EmbeddingOptions,
        progress: Option<IndexProgressReporter>,
    ) -> Result<EmbeddingResult, ModelError> {
        (**self).embed(contents, options, progress).await
    }
}

#[async_trait]
impl IndexEmbeddingRuntime for ModelRuntimeLease {
    fn info(&self) -> &EmbeddingModelInfo {
        self.info()
    }

    fn identity_is_stable(&self) -> bool {
        self.identity_is_stable()
    }

    fn embedding_identity(&self) -> Option<String> {
        self.embedding_identity()
    }

    fn concurrency_defaults(&self) -> EmbeddingConcurrencyDefaults {
        self.concurrency_defaults()
    }

    async fn prepare(
        &self,
        options: EmbeddingPrepareOptions,
        progress: Option<IndexProgressReporter>,
    ) -> Result<(), ModelError> {
        self.prepare(options, progress.map(model_progress::for_index))
            .await
    }

    async fn embed(
        &self,
        contents: &[Vec<Content>],
        options: EmbeddingOptions,
        progress: Option<IndexProgressReporter>,
    ) -> Result<EmbeddingResult, ModelError> {
        self.embed(contents, options, progress.map(model_progress::for_index))
            .await
    }
}

pub(crate) struct IndexingContext<'context> {
    pub workspace: &'context Workspace,
    pub storage: &'context dyn IndexStorage,
    /// Owned handle for handing writes to a background commit worker. When
    /// `None` (unit tests constructing contexts directly), the commit sink
    /// falls back to writing synchronously on the driver.
    pub commit_storage: Option<Arc<dyn IndexStorage>>,
    pub scanner: &'context dyn WorkspaceScannerPort,
    /// Shared owners (not borrows) so embedding batches can be spawned as
    /// independent tasks that outlive this context's stack frame.
    pub embedding_models: Arc<[Arc<dyn IndexEmbeddingRuntime>]>,
    pub embedding_concurrency: Option<usize>,
    pub on_progress: Option<IndexProgressReporter>,
    pub signal: Option<CancellationToken>,
    pub changes: &'context [WorkspaceChange],
}

#[cfg(test)]
pub(crate) async fn index_workspace(
    context: &IndexingContext<'_>,
) -> Result<IndexResult, EngineError> {
    index_workspace_with_digest(context)
        .await
        .map(|(result, _digest)| result)
}

/// Like `index_workspace`, also returning the first pass's whole-tree
/// freshness digest when it scanned the whole tree (see `PlannedPass`), so
/// the service does not need a separate pre-pass walk for the sidecar.
pub(crate) async fn index_workspace_with_digest(
    context: &IndexingContext<'_>,
) -> Result<(IndexResult, Option<super::freshness_probe::TreeDigest>), EngineError> {
    validate_context(context)?;
    let started = Instant::now();
    resource_profile::snapshot(
        "index_pipeline_start",
        json!({"source_root": context.workspace.source_root().display().to_string()}),
    );
    let mut metrics = Metrics::default();
    let mut model_prepared = false;

    let first = run_index_pass(context, &mut metrics, None, &[], &mut model_prepared).await?;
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
    let optimize_stages = context
        .storage
        .finalize()
        .map_err(|error| {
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
    let (discovered_files, _) = classify_files_shared(
        workspace,
        snapshot.files,
        Arc::clone(&stored_files),
        &control,
    )
    .await?;
    let mut diff = compute_diff(discovered_files, &stored_files);
    if detailed {
        resolve_status_modifications(scanner, &control, &mut diff).await?;
    }

    let pending_files = stored_files
        .iter()
        .filter(|file| !file.index_status().is_indexed() && !file.index_status().is_skipped())
        .collect::<Vec<_>>();
    let indexed_files = stored_files
        .iter()
        .filter(|file| file.index_status().is_indexed())
        .collect::<Vec<_>>();

    Ok(IndexStats {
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
    })
}

#[derive(Clone, Copy)]
pub(super) struct ProgressBase {
    files_succeeded: usize,
    files_total: usize,
}

struct IndexPassResult {
    tree_digest: Option<super::freshness_probe::TreeDigest>,
    files_scanned: usize,
    diff: DiffPlan,
    stats: IndexWriteStats,
    skipped: Vec<SkippedFile>,
    skipped_counts: std::collections::BTreeMap<String, usize>,
}

#[derive(Default)]
pub(super) struct IndexWriteStats {
    pub(super) files_indexed: usize,
    pub(super) files_failed: usize,
    skipped_files: Vec<SkippedFile>,
    pub(super) entities_created: usize,
    pub(super) failed_files: Vec<PathBuf>,
    pub(super) failed_reasons: Vec<String>,
    pub(super) reconcile_row_reads: usize,
    pub(super) reconcile_row_hit_files: usize,
    pub(super) reconcile_row_miss_files: usize,
    pub(super) reconcile_vectors_reused: usize,
    pub(super) reconcile_content_addressed_reused: usize,
    pub(super) reconcile_embeddings_computed: usize,
    pub(super) reconcile_row_read_micros: u64,
    pub(super) reconcile_vector_fetch_micros: u64,
    embedding_requests: usize,
    embedding_unique_inputs: usize,
    embedding_cross_file_duplicates: usize,
}

/// One scan/classify/diff pass, shared by the real indexing pass and the
/// read-only no-op preflight. `resolve_ids` allocates pending file IDs and must
/// stay false for a read-only probe.
pub(crate) struct PlannedPass {
    diff: DiffPlan,
    pub(crate) skipped: Vec<SkippedFile>,
    pub(crate) skipped_counts: std::collections::BTreeMap<String, usize>,
    pub(crate) scanned_len: usize,
    pub(crate) scan_elapsed: Duration,
    pub(crate) diff_elapsed: Duration,
    /// Every stored row was written at or before the published manifest time.
    /// A row newer than the manifest means a pass committed storage but died
    /// before publication, so publication is still owed.
    pub(crate) published_state_current: bool,
    /// Whether the storage is a fresh bulk build (from the plan read), cached
    /// here so push sites never re-ask the storage mid-pass.
    pub(crate) fresh_build: bool,
    /// Freshness digest of the discovered tree, present only when this pass
    /// scanned the whole tree (no scoped changes, no retry subset). The
    /// service reuses it as the pre-pass side of the freshness bracket
    /// instead of walking the tree a second time.
    pub(crate) tree_digest: Option<super::freshness_probe::TreeDigest>,
}

impl PlannedPass {
    /// `true` when the pass would add, modify, delete or retry any file.
    pub(crate) fn has_work(&self) -> bool {
        !self.diff.candidates.is_empty() || !self.diff.deleted.is_empty()
    }

    pub(crate) fn unchanged(&self) -> usize {
        self.diff.unchanged
    }
}

/// Options that differ between the real pass and the read-only probe.
pub(crate) struct PlanOptions<'a> {
    /// Retry only these paths (second pass after failures).
    pub(crate) retry_paths: Option<&'a [PathBuf]>,
    /// Allocate pending file IDs; must stay false for a read-only probe.
    pub(crate) resolve_ids: bool,
    /// Manifest time of the currently published index, when it is being probed.
    pub(crate) published_ms: Option<u64>,
}

pub(crate) async fn plan_pass(
    workspace: &Workspace,
    storage: &dyn IndexStorage,
    scanner: &dyn WorkspaceScannerPort,
    changes: &[WorkspaceChange],
    signal: Option<CancellationToken>,
    options: PlanOptions<'_>,
) -> Result<PlannedPass, EngineError> {
    let PlanOptions {
        retry_paths,
        resolve_ids,
        published_ms,
    } = options;
    let full_scope = retry_paths.is_none() && changes.is_empty();
    let root = workspace.source_root();
    let mut scope = match retry_paths {
        Some(paths) => ChangeScope::Paths(paths.iter().map(|path| root.join(path)).collect()),
        None => ChangeScope::from_changes(root, changes)?,
    };
    // One planning snapshot for the whole pass. Scoped passes fold
    // unfinished repairs into the fetched set inside plan_read; the local
    // scope below expands identically for scan filtering. `workspace`
    // already carries this pass's timestamp, so the published comparison
    // must use the manifest that is still published (the snapshot epoch).
    let plan_scope = match &scope {
        ChangeScope::All => PlanScope::Full,
        ChangeScope::Paths(paths) => PlanScope::Scoped { root, paths },
    };
    let plan = storage.plan_read(plan_scope)?;
    if plan.read_only {
        return Err(EngineError::invalid_argument(
            "indexing requires writable workspace storage",
        ));
    }
    let published_state_current = match published_ms {
        None => true,
        Some(published) => plan
            .max_indexed_epoch_ms
            .is_none_or(|latest| latest <= published),
    };
    if matches!(scope, ChangeScope::Paths(_)) {
        scope.include_unfinished(root, &plan.unfinished_paths);
    }
    let mut existing = plan.files;
    if matches!(scope, ChangeScope::Paths(_)) {
        existing.sort_by(|left, right| {
            left.relative_path()
                .cmp(right.relative_path())
                .then_with(|| left.id().cmp(&right.id()))
        });
    }
    let fresh_build = plan.fresh_build;
    let existing = Arc::new(existing);
    let scan_started = Instant::now();
    let control = task_control(signal.clone());
    let snapshot = scanner
        .discover(
            &ScanRequest {
                roots: vec![host_root(workspace)?],
                scope_paths: scope.scan_paths(),
            },
            &control,
        )
        .await
        .map_err(map_host_error)?;
    let tree_digest = full_scope.then(|| super::freshness_probe::digest_of_slice(&snapshot.files));
    // Scanned files are within scope by construction, so the scoped
    // `existing` set above is a superset of what classification can look up.
    let (scan_result, classification_skips) = classify_files_shared(
        workspace,
        snapshot.files,
        Arc::clone(&existing),
        &control,
    )
    .await?;
    let (skipped, skipped_counts) = collect_skips(&snapshot.diagnostics, classification_skips);
    let mut scan_result = scope.filter_scanned(root, scan_result);
    if resolve_ids {
        resolve_scanned_identities(storage, &mut scan_result)?;
    }
    let scan_elapsed = scan_started.elapsed();
    let scanned_len = scan_result.len();
    let diff_started = Instant::now();
    let diff = compute_diff(scan_result, &existing);
    let diff_elapsed = diff_started.elapsed();
    Ok(PlannedPass {
        diff,
        skipped,
        skipped_counts,
        scanned_len,
        scan_elapsed,
        diff_elapsed,
        published_state_current,
        fresh_build,
        tree_digest,
    })
}

async fn run_index_pass(
    context: &IndexingContext<'_>,
    metrics: &mut Metrics,
    progress_base: Option<ProgressBase>,
    retry_paths: &[PathBuf],
    model_prepared: &mut bool,
) -> Result<IndexPassResult, EngineError> {
    throw_if_cancelled(context.signal.as_ref())?;
    report(
        context,
        IndexProgress {
            phase: IndexProgressPhase::Scanning,
            files_total: progress_base.map(|base| base.files_total),
            files_indexed: progress_base.map(|base| base.files_succeeded),
            files_failed: None,
            detail: Some(if progress_base.is_some() {
                "scanning retry candidates".to_owned()
            } else if context.changes.is_empty() {
                "scanning files".to_owned()
            } else {
                "scanning changed paths".to_owned()
            }),
            embedding: None,
        },
    );

    let plan_started = Instant::now();
    let planned = plan_pass(
        context.workspace,
        context.storage,
        context.scanner,
        context.changes,
        context.signal.clone(),
        PlanOptions {
            retry_paths: progress_base.is_some().then_some(retry_paths),
            resolve_ids: true,
            published_ms: None,
        },
    )
    .await?;
    metrics.record("index_scan", planned.scan_elapsed, planned.scanned_len);
    let fresh_build = planned.fresh_build;
    let mut diff = planned.diff;
    metrics.record("index_diff", planned.diff_elapsed, diff.files_scanned);
    // Wall span for the whole plan phase (discover + classify + diff). The
    // per-file `index_scan`/`index_diff` aggregates above are sums of call
    // durations on their own threads; this span is the pass-wall share, so
    // phase walls sum (with streaming/optimize) to the pass wall.
    metrics.record("index_plan", plan_started.elapsed(), 1);
    let mut skipped = planned.skipped;
    let mut skipped_counts = planned.skipped_counts;
    report(
        context,
        IndexProgress {
            phase: IndexProgressPhase::Scanning,
            files_total: Some(progress_base.map_or(diff.candidates.len(), |base| base.files_total)),
            files_indexed: Some(progress_base.map_or(0, |base| base.files_succeeded)),
            files_failed: None,
            detail: Some(format!(
                "{} candidates, {} deleted, {} unchanged",
                diff.candidates.len(),
                diff.deleted.len(),
                diff.unchanged
            )),
            embedding: None,
        },
    );

    resource_profile::snapshot(
        "scan_diff_complete",
        json!({
            "files_scanned": diff.files_scanned,
            "candidates": diff.candidates.len(),
            "deleted": diff.deleted.len(),
            "unchanged": diff.unchanged,
        }),
    );
    let control = task_control(context.signal.clone());
    let delete_started = Instant::now();
    delete_stale_files(context, &diff.deleted)?;
    metrics.record(
        "index_delete_stale",
        delete_started.elapsed(),
        diff.deleted.len(),
    );

    resource_profile::snapshot(
        "candidate_ingest_start",
        json!({"candidates": diff.candidates.len()}),
    );
    let streaming_started = Instant::now();
    let stats = index_candidates(
        context,
        &control,
        fresh_build,
        &mut diff,
        metrics,
        progress_base,
        model_prepared,
    )
    .await?;
    // Wall span of the prepare/embed/commit loop including its settle. The
    // aggregate `index_prepare`/`index_commit` timers measure busy time on
    // their own threads; the gap between this span and the larger of those
    // is fill/drain/barrier latency inside the loop.
    metrics.record("index_streaming", streaming_started.elapsed(), 1);
    resource_profile::snapshot(
        "candidate_ingest_end",
        json!({
            "files_indexed": stats.files_indexed,
            "files_failed": stats.files_failed,
            "embedding_requests": stats.embedding_requests,
            "embedding_unique_inputs": stats.embedding_unique_inputs,
        }),
    );
    for file in &stats.skipped_files {
        *skipped_counts.entry("binary".to_owned()).or_default() += 1;
        skipped.push(file.clone());
    }
    skipped.truncate(MAX_SKIPPED_FILE_SAMPLES);
    Ok(IndexPassResult {
        tree_digest: planned.tree_digest,
        files_scanned: diff.files_scanned,
        diff,
        stats,
        skipped,
        skipped_counts,
    })
}

pub(super) fn content_payload_bytes(content: &Content) -> usize {
    match content {
        Content::Text(text) | Content::Code(text) => text.capacity(),
        Content::Image(image) => image.data().len(),
    }
}

pub(super) fn metadata_payload_bytes(metadata: &EntityMetadata) -> usize {
    let strings = match metadata {
        EntityMetadata::Code(metadata) => [
            metadata.symbol_name.as_ref(),
            metadata.scope.as_ref(),
            metadata.signature.as_ref(),
            metadata.documentation.as_ref(),
        ],
        EntityMetadata::Markdown(metadata) => [
            metadata.heading.as_ref(),
            metadata.scope.as_ref(),
            None,
            None,
        ],
    };
    strings.into_iter().flatten().map(String::capacity).sum()
}

pub(super) fn prepared_payload_bytes(
    extraction_bytes: usize,
    entities: &[Entity],
    entity_capacity: usize,
    fragments: &[PreparedFragment],
    fragment_capacity: usize,
    embedding_models: &[Arc<dyn IndexEmbeddingRuntime>],
) -> usize {
    let entity_bytes = entities.iter().fold(
        entity_capacity * std::mem::size_of::<Entity>(),
        |total, entity| {
            total
                .saturating_add(entity.id().as_str().len())
                .saturating_add(content_payload_bytes(entity.content()))
                .saturating_add(entity.fragments().len() * std::mem::size_of::<EntityFragment>())
                .saturating_add(
                    entity
                        .fragments()
                        .iter()
                        .map(|fragment| fragment.id.as_str().len())
                        .sum::<usize>(),
                )
                .saturating_add(entity.metadata().map_or(0, metadata_payload_bytes))
        },
    );
    // Fragments retain no text copies anymore: entity content (counted
    // above), fingerprints, the shared model Arc, and any reusable vector
    // are all that stays resident. Embedding inputs and FTS text are
    // materialized transiently at embed/commit time.
    let fragment_bytes = fragments.iter().fold(
        fragment_capacity * std::mem::size_of::<PreparedFragment>(),
        |total, fragment| {
            let vector_bytes = fragment.reusable_vector.as_ref().map_or_else(
                || {
                    embedding_models
                        .iter()
                        .find(|runtime| {
                            runtime.info().model().reference().as_str() == &*fragment.model
                        })
                        .map_or(0, |runtime| {
                            runtime.info().dimension() * std::mem::size_of::<f32>()
                        })
                },
                |vector| vector.capacity() * std::mem::size_of::<f32>(),
            );
            total
                .saturating_add(std::mem::size_of::<Arc<str>>())
                .saturating_add(fragment.embedding_fingerprint.capacity())
                .saturating_add(vector_bytes)
        },
    );
    extraction_bytes
        .saturating_add(entity_bytes)
        .saturating_add(fragment_bytes)
}

async fn index_candidates(
    context: &IndexingContext<'_>,
    control: &TaskControl,
    fresh_build: bool,
    diff: &mut DiffPlan,
    metrics: &mut Metrics,
    progress_base: Option<ProgressBase>,
    model_prepared: &mut bool,
) -> Result<IndexWriteStats, EngineError> {
    let mut running: RunningEmbeddings = FuturesUnordered::new();
    let result = index_candidates_inner(
        context,
        control,
        fresh_build,
        diff,
        metrics,
        progress_base,
        model_prepared,
        &mut running,
    )
    .await;
    // Preparation and storage failures must also settle already-started native work
    // before the service releases model permits and the workspace writer.
    drain_embedding_futures(&mut running).await;
    result
}

#[expect(
    clippy::too_many_lines,
    reason = "the bounded prepare/schedule/drain loop is clearest as one linear orchestration"
)]
/// Everything one indexing pass mutates while it runs.
///
/// The loop used to thread seven locals through free functions, so every helper
/// took `context, diff, progress_base, metrics, stats, sink, budget, …` and each
/// call site had to get the order right. Each observation the loop makes now has
/// one owner, and the helpers are methods.
struct RunState<'a, 'context> {
    context: &'context IndexingContext<'context>,
    diff: &'a mut DiffPlan,
    progress_base: Option<ProgressBase>,
    metrics: &'a mut Metrics,
    stats: IndexWriteStats,
    budget: Budget,
    sink: CommitSink,
    scheduler: Arc<EmbeddingScheduler>,
    running: &'a mut RunningEmbeddings,
    /// Per-kind model routes, built lazily on first prepare and reused for
    /// the whole pass instead of re-resolving per file.
    routes: Option<Arc<HashMap<ContentKind, String>>>,
    batch: Vec<PreparedFile>,
    batch_fragments: usize,
    model_prepared: &'a mut bool,
    /// Cached at pass start from the plan read; push sites never re-ask
    /// the storage whether this run is a fresh build.
    fresh_build: bool,
}

impl<'a, 'context> RunState<'a, 'context> {
    fn report(&mut self, detail: Option<String>) {
        report_indexing(
            self.context,
            &self.stats,
            &*self.diff,
            self.progress_base,
            detail,
            None,
        );
    }

    /// Hands a finished file to the sink and reports it when the sink wrote it
    /// immediately rather than queuing it.
    async fn submit(&mut self, commit: PendingFileCommit) -> Result<(), EngineError> {
        let detail = self
            .sink
            .submit(
                self.context,
                &*self.diff,
                self.progress_base,
                self.metrics,
                &mut self.stats,
                &mut self.budget,
                commit,
            )
            .await?;
        if let Some(detail) = detail {
            self.report(Some(detail));
        }
        Ok(())
    }

    /// `reason` is the condition the caller observed; a direct call from the
    /// pass is either a window drain's tail or the end of the pass. Handing
    /// the batch to the background writer does not wait for it to finish.
    async fn flush_commits(&mut self, reason: &'static str) -> Result<(), EngineError> {
        self.sink
            .flush(
                self.context,
                &*self.diff,
                self.progress_base,
                self.metrics,
                &mut self.stats,
                &mut self.budget,
                reason,
            )
            .await
    }

    /// Waits for any background flush and applies its outcomes. The pass
    /// wrapper calls this on every exit path before returning, so storage is
    /// never closed under an in-flight write.
    async fn settle_commits(&mut self) -> Result<(), EngineError> {
        self.sink
            .settle_all_inflight(
                self.context,
                &*self.diff,
                self.progress_base,
                self.metrics,
                &mut self.stats,
                &mut self.budget,
            )
            .await
    }

    /// Pushes the batch that is currently filling, if it holds anything.
    async fn flush_batch(&mut self) -> Result<(), EngineError> {
        if self.batch.is_empty() {
            return Ok(());
        }
        ensure_model_prepared(self.context, self.model_prepared).await?;
        push_embedding(
            self.running,
            std::mem::take(&mut self.batch),
            self.context,
            self.fresh_build,
            Arc::clone(&self.scheduler),
        );
        self.batch_fragments = 0;
        Ok(())
    }

    /// Applies one embedding batch: counters first, then one decision per file.
    async fn apply_outcome(
        &mut self,
        outcome: Result<EmbeddingBatchOutcome, ModelError>,
    ) -> Result<(), EngineError> {
        let outcome = outcome.map_err(ModelError::into_engine_error)?;
        self.metrics
            .record("index_embedding", outcome.duration, outcome.unique_inputs);
        self.stats.embedding_requests += outcome.requests;
        self.stats.embedding_unique_inputs += outcome.unique_inputs;
        self.stats.embedding_cross_file_duplicates += outcome.cross_file_duplicates;
        for outcome in outcome.outcomes {
            throw_if_cancelled(self.context.signal.as_ref())?;
            match outcome {
                EmbeddedFileOutcome::Success { file, vectors } => {
                    let prepared_bytes = file.prepared_payload_bytes;
                    let commit = prepare_file_commit(file, vectors)?;
                    self.submit(commit).await?;
                    // Ownership of the payload moved to the commit queue;
                    // release the window charge now instead of at drain.
                    self.budget.release_prepared(prepared_bytes);
                }
                EmbeddedFileOutcome::Failed { file, reason } => {
                    let prepared_bytes = file.prepared_payload_bytes;
                    let reason = mark_file_failed(
                        self.context.storage,
                        &file.file,
                        "embed",
                        &EngineError::internal(format!("embedding failed: {reason}")),
                    )?;
                    record_file_failed(&mut self.stats, &file.file, &reason);
                    self.budget.release_prepared(prepared_bytes);
                    let detail = Some(format!("failed {}", file.file.relative_path().display()));
                    self.report(detail);
                }
            }
        }
        Ok(())
    }

    /// Waits for every running embedding batch.
    async fn drain_all(&mut self) -> Result<(), EngineError> {
        while let Some(outcome) = self.next_outcome().await {
            self.apply_outcome(outcome).await?;
        }
        Ok(())
    }

    async fn next_outcome(
        &mut self,
    ) -> Option<Result<EmbeddingBatchOutcome, ModelError>> {
        match self.running.next().await {
            Some(Ok(outcome)) => Some(outcome),
            Some(Err(join_error)) => Some(Err(
                ModelError::internal(format!("embedding task failed: {join_error}")).shared(),
            )),
            None => None,
        }
    }

    /// Takes one finished batch when the concurrency bound requires it.
    async fn drain_one_if_full(&mut self) -> Result<(), EngineError> {
        if self.running.len() < self.scheduler.inflight_target() {
            return Ok(());
        }
        if let Some(outcome) = self.next_outcome().await {
            self.apply_outcome(outcome).await?;
        }
        Ok(())
    }

    /// Window-drain push site: when the prepared window would overflow,
    /// hand the filling batch to embedding and the commit queue to the
    /// writer, then reset the window charge. Window boundary is a pacing
    /// point, not a barrier: running embedding tasks keep their prepared
    /// charges (released per outcome), and the permit bound in
    /// `drain_one_if_full` still backpressures when tasks pile up.
    async fn drain_window_if_needed(&mut self, next_source_bytes: u64) -> Result<(), EngineError> {
        if self.budget.window_needs_drain(next_source_bytes) {
            self.flush_batch().await?;
            self.flush_commits("window_drain").await?;
            self.budget.reset_source_window();
        }
        Ok(())
    }

    /// The single fold step for one prepared file: charge it to the budget,
    /// then either submit it directly (no fragments/embeddings), push it as
    /// an oversize single-file batch, or accumulate it into the filling
    /// batch (flushing first on overflow, and at the exact-full boundary).
    /// Returns `true` when the caller must hit the `drain_one_if_full`
    /// backpressure point, `false` for the no-embedding path, which skips
    /// the drain exactly as the loop's former `continue` did.
    async fn fold_prepared(
        &mut self,
        prepared: PreparedFile,
        max_batch_size: usize,
    ) -> Result<bool, EngineError> {
        if self
            .budget
            .prepared_file_exceeds(prepared.prepared_payload_bytes)
        {
            return Err(EngineError::resource_busy(format!(
                "prepared data for {} exceeds the indexing pipeline's {} MiB per-file byte limit ({} bytes)",
                prepared.file.relative_path().display(),
                PREPARED_FILE_BYTES / (1024 * 1024),
                prepared.prepared_payload_bytes,
            )));
        }
        self.budget.admit_prepared(prepared.prepared_payload_bytes);

        let pending_embeddings = prepared.pending_embedding_count();
        if prepared.fragments.is_empty() || pending_embeddings == 0 {
            let prepared_bytes = prepared.prepared_payload_bytes;
            let commit = prepare_file_commit(prepared, Vec::new())?;
            self.submit(commit).await?;
            self.budget.release_prepared(prepared_bytes);
            return Ok(false);
        }

        if pending_embeddings > max_batch_size {
            self.flush_batch().await?;
            ensure_model_prepared(self.context, self.model_prepared).await?;
            push_embedding(
                self.running,
                vec![prepared],
                self.context,
                self.fresh_build,
                Arc::clone(&self.scheduler),
            );
        } else {
            if self.batch_fragments > 0
                && self.batch_fragments + pending_embeddings > max_batch_size
            {
                self.flush_batch().await?;
            }
            self.batch_fragments += pending_embeddings;
            self.batch.push(prepared);
            if self.batch_fragments == max_batch_size {
                self.flush_batch().await?;
            }
        }
        Ok(true)
    }

    /// Pass-end push/drain site: flush the filling batch, wait for every
    /// running embedding batch, flush queued commits, then honour a
    /// cancellation requested during the drain.
    async fn finish_pass(&mut self) -> Result<(), EngineError> {
        self.flush_batch().await?;
        self.drain_all().await?;
        self.flush_commits("pass_end").await?;
        throw_if_cancelled(self.context.signal.as_ref())?;
        Ok(())
    }
}

async fn index_candidates_inner<'context>(
    context: &'context IndexingContext<'context>,
    control: &TaskControl,
    fresh_build: bool,
    diff: &mut DiffPlan,
    metrics: &mut Metrics,
    progress_base: Option<ProgressBase>,
    model_prepared: &mut bool,
    running: &mut RunningEmbeddings,
) -> Result<IndexWriteStats, EngineError> {
    let policy =
        resolve_index_batch_policy(context.embedding_concurrency, &*context.embedding_models[0])?;
    let scheduler = Arc::new(EmbeddingScheduler::new(policy));
    let max_batch_size = context.embedding_models[0].info().model().max_batch_size();
    let mut state = RunState {
        context,
        diff,
        progress_base,
        metrics,
        stats: IndexWriteStats::default(),
        budget: Budget::default(),
        sink: CommitSink::new(
            CommitMode::of(fresh_build),
            context.commit_storage.clone(),
        ),
        fresh_build,
        scheduler: Arc::clone(&scheduler),
        running,
        routes: None,
        batch: Vec::new(),
        batch_fragments: 0,
        model_prepared,
    };
    // The loop runs to a captured result so the background commit writer is
    // settled on every exit path, including hard errors mid-loop.
    let loop_result = run_candidate_loop(&mut state, control, max_batch_size).await;
    let settle_result = state.settle_commits().await;
    match (loop_result, settle_result) {
        (Err(error), _) => Err(error),
        (Ok(()), Err(error)) => Err(error),
        // Stats are taken only after settling, so the final flush batch's
        // outcomes (applied into `state.stats` by the settle) are included.
        (Ok(()), Ok(())) => Ok(std::mem::take(&mut state.stats)),
    }
}

async fn run_candidate_loop(
    state: &mut RunState<'_, '_>,
    control: &TaskControl,
    max_batch_size: usize,
) -> Result<(), EngineError> {
    let context = state.context;
    let candidates = std::mem::take(&mut state.diff.candidates);
    let scheduler = Arc::clone(&state.scheduler);
    report_indexing(
        context,
        &state.stats,
        &*state.diff,
        state.progress_base,
        None,
        Some(scheduler.snapshot()),
    );
    for mut candidate in candidates {
        throw_if_cancelled(context.signal.as_ref())?;
        let candidate_source_bytes = candidate.scanned.discovered.size_bytes.max(1);
        if state.budget.source_file_exceeds(candidate_source_bytes) {
            return Err(EngineError::invalid_argument(format!(
                "source file exceeds the indexing pipeline's {} MiB per-file byte limit: {}",
                SOURCE_FILE_BYTES / (1024 * 1024),
                candidate.scanned.relative_path.display(),
            )));
        }
        state.drain_window_if_needed(candidate_source_bytes).await?;
        state.budget.admit_candidate(candidate_source_bytes);
        state.report(Some(format!(
            "reading {}",
            candidate.scanned.relative_path.display()
        )));
        let prepare_started = Instant::now();
        // Captured before the candidate moves into preparation: the error
        // arms below report against the record/path without it.
        let candidate_path = candidate.scanned.relative_path.clone();
        let error_record = candidate.scanned.to_record();
        let prepared = if let Some(error) = candidate.scanned.detection_error.take() {
            Err(error)
        } else {
            let routes = match &state.routes {
                Some(routes) => Arc::clone(routes),
                None => {
                    let routes = Arc::new(embedding_routes(context)?);
                    state.routes = Some(Arc::clone(&routes));
                    routes
                }
            };
            prepare_candidate(context, control, candidate, &routes, &mut *state.metrics).await
        };
        state
            .metrics
            .record("index_prepare", prepare_started.elapsed(), 1);
        throw_if_cancelled(context.signal.as_ref())?;
        let prepared = match prepared {
            Ok(PreparedCandidate::Unchanged(file)) => {
                context
                    .storage
                    .commit_one(FileCommit::Snapshot { file: &file })?;
                state.diff.resolve_modified_as_unchanged();
                continue;
            }
            Ok(PreparedCandidate::File(prepared)) => *prepared,
            Ok(PreparedCandidate::Skipped(file)) => {
                mark_file_skipped(context.storage, &file, "binary")?;
                state.stats.skipped_files.push(SkippedFile {
                    path: file.relative_path().to_path_buf(),
                    reason: SkippedFileReason::Binary,
                    size_bytes: Some(file.snapshot().size_bytes),
                    limit_bytes: None,
                });
                state.report(Some(format!(
                    "skipped {}",
                    candidate_path.display()
                )));
                continue;
            }
            Err(error) if error.code() == EngineError::CANCELLED => {
                return Err(error);
            }
            Err(error) => {
                let file = error_record?;
                let reason = mark_file_failed(context.storage, &file, "prepare", &error)?;
                record_file_failed(&mut state.stats, &file, &reason);
                state.report(Some(format!(
                    "failed {}",
                    candidate_path.display()
                )));
                continue;
            }
        };
        // The fold step: no-embedding files submit and skip the drain;
        // oversize and accumulated files push, then hit the backpressure
        // point below. The concurrency bound is a real limit
        // (`running.len() < scheduler.inflight_target()` in
        // `drain_one_if_full`), so it stays explicit at this call site.
        if state.fold_prepared(prepared, max_batch_size).await? {
            state.drain_one_if_full().await?;
        }
    }

    state.finish_pass().await
}

async fn ensure_model_prepared(
    context: &IndexingContext<'_>,
    prepared: &mut bool,
) -> Result<(), EngineError> {
    if *prepared {
        return Ok(());
    }
    throw_if_cancelled(context.signal.as_ref())?;
    let model = &context.embedding_models[0];
    resource_profile::snapshot(
        "model_prepare_start",
        json!({"model": model.info().model().reference()}),
    );
    model
        .prepare(
            EmbeddingPrepareOptions {
                signal: context.signal.clone(),
                ..EmbeddingPrepareOptions::default()
            },
            context.on_progress.clone(),
        )
        .await
        .map_err(|error| {
            error
                .wrap(
                    "Unable to prepare embedding model",
                    Some(format!("model={}", model.info().model().reference())),
                )
                .into_engine_error()
        })?;
    throw_if_cancelled(context.signal.as_ref())?;
    resource_profile::snapshot("model_prepare_end", json!({}));
    *prepared = true;
    Ok(())
}

fn push_embedding(
    running: &mut RunningEmbeddings,
    files: Vec<PreparedFile>,
    context: &IndexingContext<'_>,
    fresh_build: bool,
    scheduler: Arc<EmbeddingScheduler>,
) {
    // Blocking-pool task: embedding no longer waits for the driver to poll
    // it, and its dedup/split CPU work no longer burns Tokio runtime workers
    // (the model also spawn_blockings its inference internally). Admission
    // is unchanged — the scheduler semaphore inside embed_with_retry still
    // bounds concurrent model calls, and the driver still bounds in-flight
    // batches via drain_one_if_full/drain_all. Completion order does not
    // matter because commits are per-file independent.
    let model = Arc::clone(&context.embedding_models[0]);
    let signal = context.signal.clone();
    let progress = context.on_progress.clone();
    let runtime = tokio::runtime::Handle::current();
    running.push(tokio::task::spawn_blocking(move || {
        runtime.block_on(async move {
            embed_prepared_files_owned(files, model, signal, progress, scheduler, fresh_build)
                .await
        })
    }));
}

async fn drain_embedding_futures(running: &mut RunningEmbeddings) {
    while running.next().await.is_some() {}
}

pub(super) fn report_embedding_progress(
    reporter: Option<&IndexProgressReporter>,
    scheduler: &EmbeddingScheduler,
    detail: String,
) {
    if let Some(reporter) = reporter {
        reporter.report(
            IndexProgress::phase(IndexProgressPhase::Indexing)
                .detail(detail)
                .embedding(scheduler.snapshot()),
        );
    }
}

pub(super) fn report_indexing(
    context: &IndexingContext<'_>,
    stats: &IndexWriteStats,
    diff: &DiffPlan,
    progress_base: Option<ProgressBase>,
    detail: Option<String>,
    embedding: Option<IndexEmbeddingProgress>,
) {
    report(
        context,
        IndexProgress {
            phase: IndexProgressPhase::Indexing,
            files_total: Some(progress_base.map_or(diff.pending_count(), |base| base.files_total)),
            files_indexed: Some(
                progress_base.map_or(0, |base| base.files_succeeded)
                    + stats.files_indexed
                    + stats.files_failed,
            ),
            files_failed: Some(stats.files_failed),
            detail,
            embedding,
        },
    );
}

pub(super) fn report(context: &IndexingContext<'_>, progress: IndexProgress) {
    if let Some(reporter) = &context.on_progress {
        reporter.report(progress);
    }
}

pub(super) fn describe_files(files: &[PreparedFile]) -> String {
    match files {
        [] => "embedding 0 files".to_owned(),
        [file] => format!("embedding {}", file.file.relative_path().display()),
        [first, ..] => format!(
            "embedding {} files, starting with {}",
            files.len(),
            first.file.relative_path().display()
        ),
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

pub(crate) fn host_root(workspace: &Workspace) -> Result<RootSpec, EngineError> {
    ScanPolicy::root_spec(workspace.source_root(), workspace.scan())
}

#[cfg(test)]
async fn classify_files(
    workspace: &Workspace,
    files: Vec<DiscoveredFile>,
    stored: &[FileRecord],
    control: &TaskControl,
) -> Result<(Vec<ScannedFile>, Vec<SkippedFile>), EngineError> {
    classify_files_shared(workspace, files, Arc::new(stored.to_vec()), control).await
}

/// F10: production callers hand ownership of the freshly listed stored-file
/// table to the blocking task via `Arc` (cloning the handle for their own
/// later diff/pending scans) instead of copying the whole table a second
/// time purely to satisfy `spawn_blocking`'s `'static` bound.
async fn classify_files_shared(
    workspace: &Workspace,
    files: Vec<DiscoveredFile>,
    stored: Arc<Vec<FileRecord>>,
    control: &TaskControl,
) -> Result<(Vec<ScannedFile>, Vec<SkippedFile>), EngineError> {
    let workspace = workspace.clone();
    let signal = control.cancellation.clone();
    tokio::task::spawn_blocking(move || {
        let mut skipped = Vec::new();
        let files = scanned_files(&workspace, files, &stored, &mut skipped, &signal)?;
        Ok((files, skipped))
    })
    .await
    .map_err(|error| EngineError::internal(format!("file classification worker failed: {error}")))?
}

fn scanned_files(
    workspace: &Workspace,
    files: Vec<DiscoveredFile>,
    stored: &[FileRecord],
    skipped: &mut Vec<SkippedFile>,
    signal: &CancellationToken,
) -> Result<Vec<ScannedFile>, EngineError> {
    let existing = stored
        .iter()
        .map(|file| (file.relative_path(), file))
        .collect::<HashMap<_, _>>();
    let mut scanned = Vec::with_capacity(files.len());
    throw_if_cancelled(Some(signal))?;
    for discovered in files {
        throw_if_cancelled(Some(signal))?;
        if discovered.root.as_path() != workspace.source_root() {
            return Err(EngineError::invalid_argument(
                "discovered file must belong to the workspace root",
            ));
        }
        let relative_path = SourcePath::new(discovered.relative_path.clone())?;
        let id = existing.get(&relative_path).map(|file| file.id());
        let absolute_path = workspace.source_path(&relative_path);
        // A saved successful index proves support, but larger files still need
        // classification when their limit depends on the format. This also
        // handles returning from an explicit size limit to the default limits.
        let known_limit = workspace
            .scan()
            .max_file_size_bytes()
            .unwrap_or(MIN_DEFAULT_FILE_SIZE_BYTES);
        if discovered.size_bytes <= known_limit
            && existing
                .get(&relative_path)
                .is_some_and(|file| file_is_unchanged(file, &discovered))
        {
            scanned.push(ScannedFile {
                id,
                relative_path,
                formats: None,
                discovered,
                detection_error: None,
            });
            continue;
        }
        let formats = match FileFormat::from_path(&absolute_path) {
            Ok(formats) => formats,
            Err(error) => {
                scanned.push(ScannedFile {
                    id,
                    relative_path,
                    formats: None,
                    discovered,
                    detection_error: Some(error),
                });
                continue;
            }
        };
        let explicit_maximum = workspace.scan().max_file_size_bytes();
        let maximum = explicit_maximum.unwrap_or_else(|| default_file_size_limit(&formats));
        let reason = match source_kind(&formats) {
            None | Some(SourceKind::Image(_)) => Some(
                if formats
                    .iter()
                    .any(|format| format.categories().contains(&FileCategory::Binary))
                {
                    SkippedFileReason::Binary
                } else {
                    SkippedFileReason::Unsupported
                },
            ),
            Some(_) if discovered.size_bytes > maximum => Some(SkippedFileReason::TooLarge),
            Some(_) => None,
        };
        if let Some(reason) = reason {
            if skipped.len() < MAX_SKIPPED_FILE_SAMPLES {
                skipped.push(SkippedFile {
                    path: absolute_path,
                    reason,
                    size_bytes: Some(discovered.size_bytes),
                    limit_bytes: (reason == SkippedFileReason::TooLarge).then_some(maximum),
                });
            }
            continue;
        }
        scanned.push(ScannedFile {
            id,
            relative_path,
            formats: Some(formats),
            discovered,
            detection_error: None,
        });
    }
    Ok(scanned)
}

fn default_file_size_limit(formats: &[FileFormat]) -> u64 {
    let has_category = |category| {
        formats
            .iter()
            .any(|format| format.categories().contains(&category))
    };
    if has_category(FileCategory::Image) {
        10 * 1024 * 1024
    } else if has_category(FileCategory::Data) {
        16 * 1024 * 1024
    } else if has_category(FileCategory::Code) {
        MIN_DEFAULT_FILE_SIZE_BYTES
    } else {
        256 * 1024 * 1024
    }
}

pub(super) async fn read_source(
    scanner: &dyn WorkspaceScannerPort,
    control: &TaskControl,
    file: &DiscoveredFile,
) -> Result<HostSource, EngineError> {
    let mut sources = scanner
        .read_batch(
            &ReadBatchRequest {
                files: vec![file.clone()],
            },
            control,
        )
        .await
        .map_err(map_host_error)?;
    if sources.len() != 1 {
        return Err(EngineError::internal(format!(
            "native scanner returned {} sources for one requested file",
            sources.len()
        )));
    }
    let source = sources.remove(0);
    if source.root != file.root || source.relative_path != file.relative_path {
        return Err(EngineError::internal(
            "native scanner returned bytes for a different source file",
        ));
    }
    if source.source_fingerprint != file.source_fingerprint
        || u64::try_from(source.bytes.len()).ok() != Some(file.size_bytes)
    {
        return Err(EngineError::resource_busy(format!(
            "source changed while being read: {}",
            file.relative_path.display()
        )));
    }
    Ok(source)
}

fn count_skips(
    native: &zg_host_native::SkippedByReason,
    classified: &[SkippedFile],
) -> std::collections::BTreeMap<String, usize> {
    let mut counts = std::collections::BTreeMap::from([
        ("empty".to_owned(), native.empty),
        ("too_large".to_owned(), native.too_large),
        ("unsupported".to_owned(), native.unsupported),
        ("binary".to_owned(), native.binary),
    ]);
    for file in classified {
        let reason = match file.reason {
            SkippedFileReason::Empty => "empty",
            SkippedFileReason::TooLarge => "too_large",
            SkippedFileReason::Unsupported => "unsupported",
            SkippedFileReason::Binary => "binary",
        };
        *counts.entry(reason.to_owned()).or_default() += 1;
    }
    counts
}

fn collect_skips(
    diagnostics: &zg_host_native::ScanDiagnostics,
    classified: Vec<SkippedFile>,
) -> (Vec<SkippedFile>, std::collections::BTreeMap<String, usize>) {
    let counts = count_skips(&diagnostics.skipped_by_reason, &classified);
    let mut skipped = skipped_files(diagnostics);
    skipped.extend(classified);
    skipped.truncate(MAX_SKIPPED_FILE_SAMPLES);
    (skipped, counts)
}

fn skipped_files(diagnostics: &zg_host_native::ScanDiagnostics) -> Vec<SkippedFile> {
    diagnostics
        .skipped_samples
        .iter()
        .map(|skipped| SkippedFile {
            path: skipped.path.clone(),
            reason: match skipped.reason {
                zg_host_native::SkippedFileReason::Empty => SkippedFileReason::Empty,
                zg_host_native::SkippedFileReason::TooLarge => SkippedFileReason::TooLarge,
                zg_host_native::SkippedFileReason::Unsupported => SkippedFileReason::Unsupported,
                zg_host_native::SkippedFileReason::Binary => SkippedFileReason::Binary,
            },
            size_bytes: skipped.size_bytes,
            limit_bytes: skipped.limit_bytes,
        })
        .collect()
}

#[derive(Debug)]
enum ChangeScope {
    All,
    Paths(Vec<PathBuf>),
}

impl ChangeScope {
    fn from_changes(
        workspace_root: &Path,
        changes: &[WorkspaceChange],
    ) -> Result<Self, EngineError> {
        if changes.is_empty()
            || changes
                .iter()
                .any(|change| matches!(change, WorkspaceChange::Rescan))
        {
            return Ok(Self::All);
        }
        let mut paths = Vec::new();
        for change in changes {
            let path = match change {
                WorkspaceChange::Upsert(path)
                | WorkspaceChange::Delete(path)
                | WorkspaceChange::RescanDirectory(path)
                | WorkspaceChange::DeletePrefix(path) => path,
                WorkspaceChange::Rescan => continue,
            };
            let relative = if path.is_absolute() {
                path.strip_prefix(workspace_root).map_err(|_| {
                    EngineError::invalid_argument(
                        "changed path must stay within the workspace root",
                    )
                })?
            } else {
                path.as_path()
            };
            if relative
                .components()
                .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
            {
                return Err(EngineError::invalid_argument(
                    "changed path must stay within the workspace root",
                ));
            }
            paths.push(workspace_root.join(relative));
        }
        paths.sort();
        paths.dedup();
        Ok(Self::Paths(paths))
    }

    /// A scoped update also repairs interrupted writes from previous runs.
    /// `unfinished` holds their relative paths, read without loading every
    /// stored record.
    fn include_unfinished(&mut self, root: &Path, unfinished: &[PathBuf]) {
        if let Self::Paths(paths) = self {
            paths.extend(unfinished.iter().map(|relative| root.join(relative)));
            paths.sort();
            paths.dedup();
        }
    }

    fn contains(&self, path: &Path) -> bool {
        match self {
            Self::All => true,
            Self::Paths(paths) => paths
                .iter()
                .any(|scope| path == scope || path.starts_with(scope)),
        }
    }

    fn scan_paths(&self) -> Vec<PathBuf> {
        match self {
            Self::All => Vec::new(),
            Self::Paths(paths) => paths.clone(),
        }
    }

    fn filter_scanned(&self, workspace_root: &Path, files: Vec<ScannedFile>) -> Vec<ScannedFile> {
        files
            .into_iter()
            .filter(|file| self.contains(&workspace_root.join(&file.relative_path)))
            .collect()
    }
}

pub(crate) fn task_control(signal: Option<CancellationToken>) -> TaskControl {
    TaskControl::new(signal.unwrap_or_default())
}

pub(super) fn throw_if_cancelled(
    signal: Option<&CancellationToken>,
) -> Result<(), EngineError> {
    if signal.is_some_and(CancellationToken::is_cancelled) {
        Err(EngineError::cancelled("indexing was cancelled"))
    } else {
        Ok(())
    }
}

pub(crate) fn map_host_error(error: HostError) -> EngineError {
    match error {
        HostError::InvalidArgument { message, origin } => {
            host_engine_error(EngineError::INVALID_ARGUMENT, message, origin)
        }
        HostError::StorageFailure {
            component,
            message,
            origin,
        } => host_engine_error(
            EngineError::STORAGE_FAILURE,
            format!("{component} failed: {message}"),
            origin,
        ),
        HostError::Cancelled { message, origin } => {
            host_engine_error(EngineError::CANCELLED, message, origin)
        }
        HostError::DeadlineExceeded { message, origin } => {
            host_engine_error(EngineError::DEADLINE_EXCEEDED, message, origin)
        }
        HostError::ResourceClosed { message, origin } => {
            host_engine_error(EngineError::RESOURCE_CLOSED, message, origin)
        }
        HostError::Internal { message, origin } => {
            host_engine_error(EngineError::INTERNAL, message, origin)
        }
    }
}

fn host_engine_error(code: &'static str, message: String, origin: HostErrorSite) -> EngineError {
    EngineError::new_at(
        code,
        message,
        ErrorSite::new(origin.file(), origin.line(), origin.column()),
    )
}

fn build_index_result(
    passes: &[IndexPassResult],
    duration: Duration,
    mut metrics: Metrics,
) -> IndexResult {
    let first = &passes[0];
    let final_pass = passes.last().expect("an index pass is always present");
    record_reconcile_timings(&mut metrics, passes);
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
        timings: metrics.timings,
        counters: metrics.counters,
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

/// Two metric channels with different semantics, kept apart so a consumer never
/// has to know per-name conventions.
///
/// `timings` are durations (microseconds) with an optional event count; they are
/// always summed across passes. `counters` are values (bytes, entities, outcomes)
/// reported as they are; a zero-duration timing used to stand in for them, which
/// made a byte count indistinguishable from a fast stage.
#[derive(Default)]
pub(super) struct Metrics {
    pub(super) timings: Vec<TimingEntry>,
    pub(super) counters: Vec<CounterEntry>,
}

impl Metrics {
    pub(super) fn record(&mut self, name: &str, duration: Duration, count: usize) {
        let duration_micros = duration.as_micros().try_into().unwrap_or(u64::MAX);
        if let Some(entry) = self.timings.iter_mut().find(|entry| entry.name == name) {
            entry.duration_micros = entry.duration_micros.saturating_add(duration_micros);
            entry.count = Some(entry.count.unwrap_or(0).saturating_add(count as u64));
        } else {
            self.timings.push(TimingEntry {
                name: name.to_owned(),
                duration_micros,
                count: Some(count.try_into().unwrap_or(u64::MAX)),
            });
        }
    }

    /// Merges another accumulator (e.g. a prepare worker's scratch metrics)
    /// into this one: timing totals/counts add, counters take the latest.
    pub(super) fn merge(&mut self, other: Metrics) {
        for entry in other.timings {
            if let Some(current) = self.timings.iter_mut().find(|item| item.name == entry.name) {
                current.duration_micros =
                    current.duration_micros.saturating_add(entry.duration_micros);
                current.count = Some(
                    current
                        .count
                        .unwrap_or(0)
                        .saturating_add(entry.count.unwrap_or(0)),
                );
            } else {
                self.timings.push(entry);
            }
        }
        for counter in other.counters {
            if let Some(current) = self
                .counters
                .iter_mut()
                .find(|item| item.name == counter.name)
            {
                current.value = counter.value;
            } else {
                self.counters.push(counter);
            }
        }
    }

    /// Records a value, not a duration. Later reports for the same name replace
    /// the earlier one so the result carries the last observed value.
    pub(super) fn measure(&mut self, name: &str, value: u64) {
        if let Some(entry) = self.counters.iter_mut().find(|entry| entry.name == name) {
            entry.value = value;
        } else {
            self.counters.push(CounterEntry {
                name: name.to_owned(),
                value,
            });
        }
    }
}

#[cfg(test)]
mod tests;
