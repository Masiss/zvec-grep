use std::{
    borrow::Cow,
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
        Content, ContentKind, Entity, EntityFragment, EntityId, EntityMetadata, FileCategory,
        FileFormat, FileGraphResult, FileId, FileIndexStatus, FileRecord, FileSnapshot, FragmentId,
        Language, Range, SourcePath, Workspace,
        model::{EmbeddingModelInfo, EmbeddingResult},
    },
    extraction::{
        ExtractedEntity, ExtractionProfile, SourceKind, TextSource, extract_for_indexing,
        source_kind, vector_content_for_fragment,
    },
    file_selection::ScanPolicy,
    models::{
        EmbeddingConcurrencyDefaults, EmbeddingOptions, EmbeddingPrepareOptions, ModelError,
        ModelRuntimeLease,
    },
    storage::types::IndexedFragment,
    utils::{DecodeFailure, collapse_whitespace, decode_index_text, sha256},
};

use super::budget::{Budget, PREPARED_FILE_BYTES, SOURCE_FILE_BYTES};
#[cfg(test)]
use crate::storage::types::BulkIngestFile;
use super::storage::{FileCommit, FileStatusMark, IndexStorage, PlanScope};
use super::{input_budget::index_chunk_options, model_progress};
use super::commit_sink::{CommitMode, CommitSink};
#[cfg(test)]
use super::commit_sink::{bulk_commit_native_row_count, commit_incremental_file};
pub(super) use super::planning::{
    CandidateKind, DiffPlan, IndexCandidate, ScannedFile, compute_diff, delete_stale_files,
    file_is_unchanged, resolve_scanned_identities, resolve_status_modifications,
};
use super::embedding_control::{
    EmbeddingScheduler, embed_with_retry, resolve_index_batch_policy,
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

fn prepared_payload_bytes(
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

#[derive(Clone)]
/// One fragment of a prepared file. It deliberately does NOT own copies of
/// the fragment text: the owning `Entity` (by `entity_index`) retains the
/// content, and embedding/FTS strings are materialized transiently at the
/// embed and commit boundaries. Identifiers are likewise re-derived from
/// the entity at commit instead of being cloned per fragment.
struct PreparedFragment {
    model: Arc<str>,
    entity_index: u32,
    fragment_ordinal: u32,
    embedding_fingerprint: String,
    /// A stored vector whose manifest fingerprint proves the same embedding
    /// input, model identity, and fragment ordinal.
    reusable_vector: Option<Vec<f32>>,
    /// Set only when that verified vector came from this exact fragment key.
    reusable_same_identity: bool,
}

/// The fragment's slice of its entity content, borrowed for Full ranges and
/// owned for byte ranges (which are a minority of fragments).
fn slice_fragment_content<'a>(
    entity: &'a Entity,
    fragment: &EntityFragment,
) -> Result<Cow<'a, Content>, EngineError> {
    match (fragment.range, entity.content()) {
        (Range::Full, content) => Ok(Cow::Borrowed(content)),
        (Range::Byte(range), Content::Text(text) | Content::Code(text)) => {
            let start = usize::try_from(range.start_offset()).map_err(|_| {
                EngineError::invalid_argument("fragment start offset exceeds platform limits")
            })?;
            let end = usize::try_from(range.end_offset()).map_err(|_| {
                EngineError::invalid_argument("fragment end offset exceeds platform limits")
            })?;
            let selected = crate::utils::slice_text(text, start, end)?.to_owned();
            Ok(Cow::Owned(match entity.content() {
                Content::Code(_) => Content::Code(selected),
                _ => Content::Text(selected),
            }))
        }
        _ => Err(EngineError::invalid_argument(
            "fragments use Full or entity-relative byte ranges for text and code; images require Full",
        )),
    }
}

/// Effective embedding input for one entity fragment (metadata-prefixed
/// exactly as the model saw it at fingerprint time).
fn embedding_contents_for(
    entity: &Entity,
    fragment: &EntityFragment,
    max_chars: Option<usize>,
) -> Result<Vec<Content>, EngineError> {
    let content = slice_fragment_content(entity, fragment)?;
    Ok(vector_content_for_fragment(
        &content,
        entity.metadata(),
        max_chars,
    ))
}

impl PreparedFile {
    fn pending_embedding_count(&self) -> usize {
        self.fragments
            .iter()
            .filter(|fragment| fragment.reusable_vector.is_none())
            .count()
    }

    fn entity_of(&self, fragment: &PreparedFragment) -> &Entity {
        &self.entities[fragment.entity_index as usize]
    }

    /// Materializes this fragment's effective embedding input from its
    /// owning entity. Transient: callers drop it after the embed call.
    fn fragment_embedding_contents(
        &self,
        fragment: &PreparedFragment,
    ) -> Result<Vec<Content>, EngineError> {
        let entity = self.entity_of(fragment);
        let entity_fragment = &entity.fragments()[fragment.fragment_ordinal as usize];
        embedding_contents_for(entity, entity_fragment, self.embedding_max_chars)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct ReconcileStats {
    pub(super) rows_loaded: bool,
    pub(super) rows_hit: bool,
    pub(super) vectors_reused: usize,
    pub(super) content_addressed_reused: usize,
    pub(super) embeddings_computed: usize,
    pub(super) row_read_micros: u64,
    pub(super) vector_fetch_micros: u64,
}

struct PreparedFile {
    file: FileRecord,
    entities: Vec<Entity>,
    fragments: Vec<PreparedFragment>,
    graph: FileGraphResult,
    reconcile: ReconcileStats,
    prepared_payload_bytes: usize,
    /// Chunking bound the embedding inputs were fingerprinted with; the
    /// embed stage re-materializes identical inputs from entity content.
    embedding_max_chars: Option<usize>,
}

pub(super) struct PendingFileCommit {
    pub(super) file: FileRecord,
    pub(super) entities: Vec<Entity>,
    pub(super) entries: Vec<IndexedFragment>,
    pub(super) graph: FileGraphResult,
    pub(super) reconcile: ReconcileStats,
    pub(super) public_entities: usize,
}

enum PreparedCandidate {
    File(Box<PreparedFile>),
    Unchanged(FileRecord),
    /// Byte content that carries no text: skipped like the scanner's binary skips,
    /// so the rest of the pass publishes and the path is not retried as a failure.
    Skipped(FileRecord),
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

fn prepare_file_commit(
    file: PreparedFile,
    vectors: Vec<Vec<f32>>,
) -> Result<PendingFileCommit, EngineError> {
    let pending = file.pending_embedding_count();
    if pending != vectors.len() {
        return Err(EngineError::internal(format!(
            "entity/vector count mismatch: pending={pending} vectors={}",
            vectors.len()
        )));
    }
    let PreparedFile {
        file: record,
        entities,
        fragments,
        graph,
        reconcile,
        ..
    } = file;
    let public_entities = entities.len();
    let mut vectors = vectors.into_iter();
    let mut entries = Vec::with_capacity(fragments.len());
    for fragment in fragments {
        let entity = &entities[fragment.entity_index as usize];
        let entity_id = entity.id().clone();
        let fragment_id = FragmentId::new(&entity_id, fragment.fragment_ordinal);
        let entity_fragment = &entity.fragments()[fragment.fragment_ordinal as usize];
        let content = slice_fragment_content(entity, entity_fragment)?;
        let vector_reused = fragment.reusable_same_identity;
        let vector = match fragment.reusable_vector {
            Some(vector) => vector,
            None => vectors
                .next()
                .ok_or_else(|| EngineError::internal("missing embedding for a pending fragment"))?,
        };
        entries.push(IndexedFragment {
            model: fragment.model.to_string(),
            entity_id,
            fragment_id,
            fts_text: lexical_text(&content, entity.metadata()),
            input_fingerprint: fragment.embedding_fingerprint,
            vector,
            vector_reused,
        });
    }
    Ok(PendingFileCommit {
        file: record,
        entities,
        entries,
        graph,
        reconcile,
        public_entities,
    })
}

fn reconcile_prepared_fragments(
    storage: &dyn IndexStorage,
    file_id: FileId,
    entities: &[Entity],
    fragments: &mut [PreparedFragment],
) -> Result<ReconcileStats, EngineError> {
    if !embedding_reuse_enabled() {
        return Ok(ReconcileStats::default());
    }
    let reuse = reuse_existing_vectors(storage, file_id, entities, fragments)?;
    let mut reconcile = ReconcileStats {
        rows_hit: reuse.rows_hits > 0,
        ..ReconcileStats::default()
    };
    reconcile.vectors_reused = reuse.vectors_reused;
    reconcile.content_addressed_reused = reuse.content_addressed_reused;
    reconcile.vector_fetch_micros = reuse.vector_fetch_micros;
    Ok(reconcile)
}

enum CandidateFileState {
    Unchanged(FileRecord),
    Changed(FileRecord),
}

fn prepare_candidate_file(
    candidate: &IndexCandidate,
    source_bytes: &[u8],
) -> Result<CandidateFileState, EngineError> {
    let mut file = candidate.scanned.to_record()?;
    file.set_snapshot(FileSnapshot {
        size_bytes: u64::try_from(source_bytes.len())
            .map_err(|_| EngineError::invalid_argument("source byte length exceeds u64"))?,
        modified_epoch_ms: file.snapshot().modified_epoch_ms,
        content_hash: Some(sha256(source_bytes)),
    })?;
    if candidate.kind == CandidateKind::Modified
        && candidate.existing.as_ref().is_some_and(|existing| {
            existing.snapshot().size_bytes == file.snapshot().size_bytes
                && existing.snapshot().content_hash == file.snapshot().content_hash
        })
    {
        file.set_index_status(
            candidate
                .existing
                .as_ref()
                .expect("unchanged indexed file")
                .index_status()
                .clone(),
        )?;
        return Ok(CandidateFileState::Unchanged(file));
    }
    Ok(CandidateFileState::Changed(file))
}

/// Per-kind embedding model references resolved once per file on the
/// driver, so the CPU preparation stage needs no workspace/descriptor
/// access. Missing descriptor preserves the historical error.
fn embedding_routes(
    context: &IndexingContext<'_>,
) -> Result<HashMap<ContentKind, String>, EngineError> {
    let index = context.workspace.index().descriptor().ok_or_else(|| {
        EngineError::invalid_argument("indexing requires an enabled workspace")
    })?;
    let mut routes = HashMap::new();
    for kind in [ContentKind::Text, ContentKind::Code] {
        if let Some(info) = index.model_for(kind) {
            routes.insert(kind, info.model().reference());
        }
    }
    Ok(routes)
}

fn model_for_kind<'a>(
    routes: &HashMap<ContentKind, String>,
    embedding_models: &'a [Arc<dyn IndexEmbeddingRuntime>],
    kind: ContentKind,
) -> Result<&'a dyn IndexEmbeddingRuntime, EngineError> {
    if !matches!(kind, ContentKind::Text | ContentKind::Code) {
        return Err(EngineError::unsupported(
            "this version only supports text embedding",
        ));
    }
    let reference = routes.get(&kind).ok_or_else(|| {
        EngineError::unsupported(format!(
            "no embedding model configured for {} content",
            kind.as_str()
        ))
    })?;
    embedding_models
        .iter()
        .find(|model| model.info().model().reference() == *reference)
        .map(|model| &**model)
        .ok_or_else(|| {
            EngineError::invalid_argument(format!("embedding runtime is missing for {reference}"))
        })
}

async fn prepare_candidate(
    context: &IndexingContext<'_>,
    control: &TaskControl,
    candidate: IndexCandidate,
    routes: &Arc<HashMap<ContentKind, String>>,
    metrics: &mut Metrics,
) -> Result<PreparedCandidate, EngineError> {
    let read_started = Instant::now();
    let source = read_source(context.scanner, control, &candidate.scanned.discovered).await?;
    metrics.record("index_prepare_read_source", read_started.elapsed(), 1);
    let file = match prepare_candidate_file(&candidate, &source.bytes)? {
        CandidateFileState::Unchanged(file) => return Ok(PreparedCandidate::Unchanged(file)),
        CandidateFileState::Changed(file) => file,
    };
    let source_bytes = source.bytes;
    // CPU preparation (decode/extract/bind/fingerprint/reconcile) runs on
    // the blocking pool when the context carries owned storage/scanner
    // handles (production). The driver task suspends while it runs, so
    // Tokio runtime workers stay available for embedding tasks instead of
    // burning a worker on parse/walk. Preparation remains strictly
    // sequential: the driver awaits each file before preparing the next.
    // Without owned handles (unit tests) it runs inline as before.
    if let Some(storage_arc) = &context.commit_storage {
        let routes = Arc::clone(routes);
        let embedding_models = Arc::clone(&context.embedding_models);
        let storage = Arc::clone(storage_arc);
        let (result, scratch) = tokio::task::spawn_blocking(move || {
            let mut scratch = Metrics {
                timings: Vec::new(),
                counters: Vec::new(),
            };
            let result = prepare_candidate_cpu(
                &candidate,
                file,
                source_bytes,
                &embedding_models,
                &routes,
                &*storage,
                &mut scratch,
            );
            (result, scratch)
        })
        .await
        .map_err(|error| {
            EngineError::internal(format!("prepare task failed to join: {error}"))
        })?;
        metrics.merge(scratch);
        return result;
    }
    prepare_candidate_cpu(
        &candidate,
        file,
        source_bytes,
        &context.embedding_models,
        routes,
        context.storage,
        metrics,
    )
}

#[allow(clippy::too_many_arguments)]
fn prepare_candidate_cpu(
    candidate: &IndexCandidate,
    file: FileRecord,
    source_bytes: Vec<u8>,
    embedding_models: &[Arc<dyn IndexEmbeddingRuntime>],
    routes: &HashMap<ContentKind, String>,
    storage: &dyn IndexStorage,
    metrics: &mut Metrics,
) -> Result<PreparedCandidate, EngineError> {

    let formats = candidate
        .scanned
        .formats
        .as_ref()
        .ok_or_else(|| EngineError::internal("index candidate must have a detected format"))?;
    if !matches!(source_kind(formats), Some(SourceKind::Text)) {
        return Err(EngineError::unsupported(format!(
            "this version only indexes text content: {}",
            file.relative_path().display()
        )));
    }
    let decode_started = Instant::now();
    let source_text = match decode_index_text(formats, &source_bytes) {
        Ok(text) => text,
        Err(DecodeFailure::Binary) => {
            metrics.record("index_prepare_decode", decode_started.elapsed(), 1);
            return Ok(PreparedCandidate::Skipped(file));
        }
        Err(DecodeFailure::MalformedBom) => {
            metrics.record("index_prepare_decode", decode_started.elapsed(), 1);
            return Err(EngineError::invalid_argument(format!(
                "cannot extract text from {}: malformed BOM-marked text",
                file.relative_path().display()
            )));
        }
    };
    metrics.record("index_prepare_decode", decode_started.elapsed(), 1);
    metrics.measure(
        "index_prepare_source_buffer_capacity_bytes",
        (source_bytes.capacity()) as u64,
    );
    let decoded_capacity = match &source_text {
        Cow::Borrowed(_) => 0,
        Cow::Owned(text) => text.capacity(),
    };
    metrics.measure(
        "index_prepare_decode_owned_capacity_bytes",
        (decoded_capacity) as u64,
    );
    let model = model_for_kind(routes, embedding_models, ContentKind::Text)?;
    let chunk_options = index_chunk_options(model.info().max_input_tokens(), Some(&source_text));
    // Borrow the decoded text instead of cloning the whole file into a second
    // owned String: extraction clones only the entity substrings it keeps.
    // `source` (the read bytes) lives until after extraction below.
    metrics.measure(
        "index_prepare_text_source_capacity_bytes",
        source_text.len() as u64,
    );
    let text = TextSource {
        relative_path: file.relative_path().clone(),
        formats: formats.clone(),
        text: source_text,
    };
    let extract_started = Instant::now();
    let mut extraction_profile = ExtractionProfile::default();
    let extracted = extract_for_indexing(&text, chunk_options, &mut extraction_profile)?;
    metrics.record("index_prepare_extract", extract_started.elapsed(), 1);
    metrics.record(
        "index_prepare_code_parse",
        extraction_profile.parser,
        extraction_profile.parser_calls,
    );
    metrics.record(
        "index_prepare_code_ast_walk",
        extraction_profile.code_ast_walk,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_classify",
        extraction_profile.code_walk_classify,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_scan",
        extraction_profile.code_walk_scan,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_kind",
        extraction_profile.code_walk_kind,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_resolve",
        extraction_profile.code_walk_resolve,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_js_facts",
        extraction_profile.code_walk_js_facts,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_name",
        extraction_profile.code_walk_name,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_suffix",
        extraction_profile.code_walk_suffix,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_signature",
        extraction_profile.code_walk_signature,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_doc",
        extraction_profile.code_walk_doc,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_walk_extractors",
        extraction_profile.code_walk_extractors,
        extraction_profile.code_ast_walk_calls,
    );
    metrics.record(
        "index_prepare_code_script_scan",
        extraction_profile.code_script_scan,
        extraction_profile.code_script_scan_calls,
    );
    metrics.record(
        "index_prepare_code_entity_emission",
        extraction_profile.code_entity_emission,
        1,
    );
    metrics.record(
        "index_prepare_markdown_structure",
        extraction_profile.markdown_structure,
        extraction_profile.markdown_structure_calls,
    );
    metrics.record(
        "index_prepare_markdown_entity_emission",
        extraction_profile.markdown_entity_emission,
        1,
    );
    metrics.record(
        "index_prepare_text_entity_emission",
        extraction_profile.text_entity_emission,
        extraction_profile.entities,
    );
    metrics.record(
        "index_prepare_chunking",
        extraction_profile.chunking,
        extraction_profile.chunking_calls,
    );
    metrics.record(
        "index_prepare_range_validation",
        extraction_profile.range_validation,
        extraction_profile.entities,
    );
    metrics.measure(
        "index_prepare_extraction_entities",
        (extraction_profile.entities) as u64,
    );
    metrics.measure(
        "index_prepare_extraction_fragments",
        (extraction_profile.fragments) as u64,
    );
    metrics.measure(
        "index_prepare_retained_capacity_bytes",
        (extraction_profile.retained_capacity_bytes) as u64,
    );
    metrics.measure(
        "index_prepare_temporary_capacity_bytes",
        (extraction_profile.temporary_capacity_bytes) as u64,
    );
    let bind_started = Instant::now();
    let entities = bind_entities(file.id(), extracted.fragments)?;
    metrics.record(
        "index_prepare_bind_entities",
        bind_started.elapsed(),
        entities.len(),
    );
    // One interned model string per content kind, then an Arc clone per
    // entity: no per-entity ID map and no per-fragment model allocation.
    let mut model_by_kind: HashMap<ContentKind, Arc<str>> = HashMap::new();
    for entity in &entities {
        let kind = entity.content().kind();
        if !model_by_kind.contains_key(&kind) {
            let reference = model_for_kind(routes, embedding_models, kind)?
                .info()
                .model()
                .reference();
            model_by_kind.insert(kind, Arc::from(reference.as_str()));
        }
    }
    let owners: Vec<Arc<str>> = entities
        .iter()
        .map(|entity| Arc::clone(&model_by_kind[&entity.content().kind()]))
        .collect();
    let fragment_prepare_started = Instant::now();
    let mut fragments = prepare_fragments(&entities, &owners)?;
    metrics.record(
        "index_prepare_fragment_materialization",
        fragment_prepare_started.elapsed(),
        fragments.len(),
    );
    let fingerprint_started = Instant::now();
    // The model/identity prefix is identical for every fragment of a model;
    // hashing it once per model instead of JSON-encoding it per fragment
    // (the previous shape) removes a full serialization of the model info
    // and the fragment text for each of ~1.3M fragments on a large tree.
    let mut fingerprint_prefixes: HashMap<&str, Option<[u8; 32]>> = HashMap::new();
    for fragment in &mut fragments {
        let model = owners[fragment.entity_index as usize].as_ref();
        let prefix = match fingerprint_prefixes.get(model) {
            Some(prefix) => *prefix,
            None => {
                let runtime = embedding_models
                    .iter()
                    .find(|runtime| runtime.info().model().reference() == model)
                    .ok_or_else(|| EngineError::internal("embedding runtime disappeared"))?;
                let computed = if runtime.identity_is_stable() {
                    match runtime.embedding_identity() {
                        Some(identity) => {
                            Some(embedding_fingerprint_prefix(runtime.info(), &identity)?)
                        }
                        None => None,
                    }
                } else {
                    None
                };
                fingerprint_prefixes.insert(model, computed);
                computed
            }
        };
        // Transient materialization for hashing only; the fragment itself
        // retains no text copies (see PreparedFragment).
        let entity = &entities[fragment.entity_index as usize];
        let entity_fragment = &entity.fragments()[fragment.fragment_ordinal as usize];
        let contents =
            embedding_contents_for(entity, entity_fragment, chunk_options.max_chunk_chars)?;
        fragment.embedding_fingerprint = prefix.map_or_else(String::new, |prefix| {
            embedding_input_fingerprint_with_prefix(&prefix, &contents)
        });
    }
    metrics.record(
        "index_prepare_fingerprint",
        fingerprint_started.elapsed(),
        fragments.len(),
    );
    let reconcile_started = Instant::now();
    let mut reconcile = if candidate.kind == CandidateKind::Modified
        && let Some(existing) = candidate.existing.as_ref()
        && matches!(existing.index_status(), FileIndexStatus::Indexed { .. })
    {
        reconcile_prepared_fragments(storage, existing.id(), &entities, &mut fragments)?
    } else {
        ReconcileStats::default()
    };
    metrics.record(
        "index_prepare_reconcile_existing",
        reconcile_started.elapsed(),
        reconcile.vectors_reused,
    );
    reconcile.embeddings_computed = fragments
        .iter()
        .filter(|fragment| fragment.reusable_vector.is_none())
        .count();
    let prepared_payload_bytes = prepared_payload_bytes(
        extraction_profile
            .retained_capacity_bytes
            .saturating_add(extraction_profile.temporary_capacity_bytes),
        &entities,
        entities.capacity(),
        &fragments,
        fragments.capacity(),
        embedding_models,
    );
    Ok(PreparedCandidate::File(Box::new(PreparedFile {
        file,
        entities,
        fragments,
        graph: extracted.graph.unwrap_or_default(),
        reconcile,
        prepared_payload_bytes,
        embedding_max_chars: chunk_options.max_chunk_chars,
    })))
}

/// Reuse vectors only from completed file rows whose model and input
/// fingerprint match. Missing or invalid row evidence falls back to embedding.
#[derive(Default)]
struct ReconcileReuse {
    rows_hits: usize,
    vectors_reused: usize,
    content_addressed_reused: usize,
    vector_fetch_micros: u64,
}

fn reuse_existing_vectors(
    storage: &dyn IndexStorage,
    file_id: FileId,
    entities: &[Entity],
    fragments: &mut [PreparedFragment],
) -> Result<ReconcileReuse, EngineError> {
    let mut reuse = ReconcileReuse::default();
    // Distinct models via borrowed names, then one owned clone per distinct
    // model (not per fragment): the loop below mutates fragments while
    // comparing against the model name, so it cannot borrow from them.
    let models = fragments
        .iter()
        .filter(|fragment| !fragment.embedding_fingerprint.is_empty())
        .map(|fragment| &*fragment.model)
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();

    for model in models {
        let fetch_started = Instant::now();
        let rows = storage.load_reusable_vectors(file_id, &model)?;
        reuse.vector_fetch_micros = reuse
            .vector_fetch_micros
            .saturating_add(duration_micros(fetch_started.elapsed()));
        if rows.is_empty() {
            continue;
        }
        // Preference order per fragment: the row with the fragment's own id
        // first, then the smallest other row id — both filtered to rows a
        // fragment may reuse (fingerprint version 1, 32-byte canonical
        // fingerprint). Indexing valid rows by input fingerprint once makes
        // selection O(1) per fragment instead of a scan of all rows.
        let valid = |row: &crate::storage::types::ReusableVector| {
            row.fingerprint_version == 1 && row.canonical_fingerprint.len() == 32
        };
        let mut row_ids = rows.keys().collect::<Vec<_>>();
        row_ids.sort_unstable();
        let mut by_fingerprint: HashMap<[u8; 32], (&str, &crate::storage::types::ReusableVector)> =
            HashMap::new();
        for id in &row_ids {
            let row = &rows[*id];
            if !valid(row) {
                continue;
            }
            let Ok(fingerprint) = <[u8; 32]>::try_from(row.input_fingerprint.as_slice()) else {
                continue;
            };
            // row_ids is sorted, so the first row kept per fingerprint is
            // the smallest-id match the old linear scan would select.
            by_fingerprint
                .entry(fingerprint)
                .or_insert((id.as_str(), row));
        }
        for fragment in fragments.iter_mut().filter(|fragment| {
            fragment.reusable_vector.is_none()
                && &*fragment.model == model.as_str()
                && !fragment.embedding_fingerprint.is_empty()
        }) {
            let Ok(expected_input) = hex::decode(&fragment.embedding_fingerprint) else {
                continue;
            };
            let Ok(expected_input) = <[u8; 32]>::try_from(expected_input.as_slice()) else {
                continue;
            };
            let entity = &entities[fragment.entity_index as usize];
            let fragment_id = FragmentId::new(entity.id(), fragment.fragment_ordinal);
            let same_identity = fragment_id.as_str();
            let selected = rows
                .get(same_identity)
                .filter(|row| valid(row) && row.input_fingerprint == expected_input)
                .map(|row| (same_identity, row))
                .or_else(|| by_fingerprint.get(&expected_input).copied());
            let Some((id, row)) = selected else {
                continue;
            };
            reuse.rows_hits += 1;
            fragment.reusable_vector = Some(row.vector.clone());
            fragment.reusable_same_identity = id == same_identity;
            reuse.vectors_reused += 1;
            if id != same_identity {
                reuse.content_addressed_reused += 1;
            }
        }
    }
    Ok(reuse)
}

fn embedding_reuse_enabled() -> bool {
    !std::env::var("ZVEC_GREP_DISABLE_EMBEDDING_REUSE").is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

fn embedding_dedup_enabled() -> bool {
    !std::env::var("ZVEC_GREP_DISABLE_EMBEDDING_DEDUP").is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

fn duration_micros(duration: Duration) -> u64 {
    duration.as_micros().try_into().unwrap_or(u64::MAX)
}

/// Version of the effective embedding-input encoding. Bumping this invalidates
/// persisted fingerprints so old evidence cannot authorize a new function.
/// Version 3 hashes per-part content fingerprints under a cached
/// model/identity prefix instead of JSON-encoding the model and every input
/// for every fragment; persisted v2 fingerprints simply stop matching and
/// affected fragments are re-embedded once.
const EMBEDDING_FINGERPRINT_VERSION: u32 = 3;

/// Hash of everything about the embedding function that is constant across
/// fragments of one model: encoding version, serialized model info, and the
/// runtime identity string.
fn embedding_fingerprint_prefix(
    model: &crate::domain::model::EmbeddingModelInfo,
    identity: &str,
) -> Result<[u8; 32], EngineError> {
    let version = EMBEDDING_FINGERPRINT_VERSION.to_le_bytes();
    let model_json = serde_json::to_vec(model)
        .map_err(|error| EngineError::internal(format!("encode embedding fingerprint: {error}")))?;
    Ok(crate::utils::sha256_parts([
        version.as_slice(),
        model_json.as_slice(),
        identity.as_bytes(),
    ]))
}

/// Fingerprint one fragment's input under a precomputed model prefix. Each
/// content part contributes its own SHA-256 (see `Content::fingerprint`), so
/// the cost is one pass over the text bytes with no serialization allocs.
fn embedding_input_fingerprint_with_prefix(prefix: &[u8; 32], input: &[Content]) -> String {
    let version = EMBEDDING_FINGERPRINT_VERSION.to_le_bytes();
    let count = u64::try_from(input.len()).unwrap_or(u64::MAX).to_le_bytes();
    let mut parts: Vec<&[u8]> = Vec::with_capacity(3 + input.len());
    parts.push(version.as_slice());
    parts.push(prefix.as_slice());
    parts.push(count.as_slice());
    let part_fingerprints: Vec<[u8; 32]> = input.iter().map(Content::fingerprint).collect();
    parts.extend(
        part_fingerprints
            .iter()
            .map(|fingerprint| fingerprint.as_slice()),
    );
    hex::encode(crate::utils::sha256_parts(parts))
}

/// One-shot fingerprint for callers without a hot loop (tests). The indexing
/// hot path must use the prefix form above.
#[cfg(test)]
fn embedding_input_fingerprint(
    model: &crate::domain::model::EmbeddingModelInfo,
    identity: &str,
    input: &[Content],
) -> Result<String, EngineError> {
    let prefix = embedding_fingerprint_prefix(model, identity)?;
    Ok(embedding_input_fingerprint_with_prefix(&prefix, input))
}

fn prepare_fragments(
    entities: &[Entity],
    models: &[Arc<str>],
) -> Result<Vec<PreparedFragment>, EngineError> {
    // Validation only: bounds/UTF-8 checks preserve the historical error
    // site/taxonomy for bad ranges without materializing slice text (see
    // PreparedFragment).
    let mut fragments = Vec::new();
    for (entity_index, entity) in entities.iter().enumerate() {
        for (fragment_ordinal, entity_fragment) in
            entity.fragments().iter().enumerate()
        {
            validate_fragment_slice(entity, entity_fragment)?;
            fragments.push(PreparedFragment {
                model: Arc::clone(&models[entity_index]),
                entity_index: entity_index as u32,
                fragment_ordinal: fragment_ordinal as u32,
                embedding_fingerprint: String::new(),
                reusable_vector: None,
                reusable_same_identity: false,
            });
        }
    }
    Ok(fragments)
}

/// Bounds/UTF-8 validation identical to `slice_fragment_content`'s error
/// taxonomy, without allocating the slice.
fn validate_fragment_slice(
    entity: &Entity,
    fragment: &EntityFragment,
) -> Result<(), EngineError> {
    match (fragment.range, entity.content()) {
        (Range::Full, _) => Ok(()),
        (Range::Byte(range), Content::Text(text) | Content::Code(text)) => {
            let start = usize::try_from(range.start_offset()).map_err(|_| {
                EngineError::invalid_argument("fragment start offset exceeds platform limits")
            })?;
            let end = usize::try_from(range.end_offset()).map_err(|_| {
                EngineError::invalid_argument("fragment end offset exceeds platform limits")
            })?;
            crate::utils::slice_text(text, start, end)?;
            Ok(())
        }
        _ => Err(EngineError::invalid_argument(
            "fragments use Full or entity-relative byte ranges for text and code; images require Full",
        )),
    }
}

fn lexical_text(content: &Content, metadata: Option<&EntityMetadata>) -> String {
    let mut output = String::new();
    if let Some(metadata) = metadata {
        match metadata {
            EntityMetadata::Code(code) => {
                let scope = if code.language == Some(Language::CSharp) {
                    None
                } else {
                    code.scope.as_ref()
                };
                for value in [
                    code.symbol_name.as_ref(),
                    scope,
                    code.signature.as_ref(),
                    code.documentation.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    output.push_str(value);
                    output.push('\n');
                }
            }
            EntityMetadata::Markdown(markdown) => {
                for value in [&markdown.heading, &markdown.scope].into_iter().flatten() {
                    output.push_str(value);
                    output.push('\n');
                }
            }
        }
    }
    append_contents(&mut output, std::slice::from_ref(content));
    output
}

fn append_contents(output: &mut String, contents: &[Content]) {
    for content in contents {
        match content {
            Content::Text(text) | Content::Code(text) => {
                // Reserve the separator too: pushing it after an exact-fit text
                // would otherwise double the capacity of large FTS fragments.
                output.reserve(text.len().saturating_add(1));
                output.push_str(text);
            }
            Content::Image(image) => {
                output.push_str("[image:");
                output.push_str(image.format().as_str());
                output.push(']');
            }
        }
        output.push('\n');
    }
}

fn bind_entities(
    file_id: FileId,
    extracted: Vec<ExtractedEntity>,
) -> Result<Vec<Entity>, EngineError> {
    extracted
        .into_iter()
        .map(|entity| {
            let id = EntityId::new(file_id, &entity.content, entity.source_range)?;
            let fragments = entity
                .fragments
                .into_iter()
                .enumerate()
                .map(|(ordinal, fragment)| {
                    let ordinal = u32::try_from(ordinal).map_err(|_| {
                        EngineError::invalid_argument("fragment ordinal exceeds u32 limits")
                    })?;
                    Ok(EntityFragment {
                        id: FragmentId::new(&id, ordinal),
                        range: fragment.range,
                    })
                })
                .collect::<Result<Vec<_>, EngineError>>()?;
            Entity::new(
                id,
                file_id,
                entity.source_range,
                entity.content,
                entity.metadata,
                fragments,
            )
        })
        .collect()
}

pub(super) fn mark_file_failed(
    storage: &dyn IndexStorage,
    file: &FileRecord,
    stage: &str,
    error: &EngineError,
) -> Result<String, EngineError> {
    let reason = collapse_whitespace(&format!("{stage}: {error}"));
    storage
        .record_status(file, FileStatusMark::Failed(reason.to_owned()))
        .map_err(|mark_error| {
            EngineError::storage_failure(format!(
                "record failure for {}: {mark_error}; original={reason}",
                file.relative_path().display()
            ))
        })?;
    Ok(reason)
}

/// Records that a path carries no indexable text, keeping its snapshot so later
/// passes see it unchanged instead of re-reading it as new work.
fn mark_file_skipped(
    storage: &dyn IndexStorage,
    file: &FileRecord,
    reason: &str,
) -> Result<(), EngineError> {
    storage
        .record_status(file, FileStatusMark::Skipped(reason.to_owned()))
        .map_err(|mark_error| {
            EngineError::storage_failure(format!(
                "record skip for {}: {mark_error}",
                file.relative_path().display()
            ))
        })
}

fn record_file_failed(stats: &mut IndexWriteStats, file: &FileRecord, reason: &str) {
    stats.files_failed += 1;
    stats.failed_files.push(file.relative_path().to_path_buf());
    stats.failed_reasons.push(reason.to_owned());
}

struct EmbeddingBatchOutcome {
    outcomes: Vec<EmbeddedFileOutcome>,
    duration: Duration,
    requests: usize,
    unique_inputs: usize,
    cross_file_duplicates: usize,
}

#[derive(Default)]
struct EmbeddingDedup {
    /// Unique effective embedding inputs in first-seen order.
    contents: Vec<Vec<crate::domain::Content>>,
    /// For each pending fragment in input order, the index into `contents`.
    positions: Vec<usize>,
    requested: usize,
    cross_file_duplicates: usize,
}

#[derive(Clone, Hash, Eq, PartialEq)]
enum EmbeddingInputKey {
    /// Complete persisted embedding-function identity + effective input.
    Verified(Arc<str>, String),
    /// Backend cannot prove a cross-run identity, but identical effective
    /// inputs within this pass may still share one inference result. This key
    /// is never written to a sidecar.
    SamePass(Arc<str>, String),
    Unverified(usize),
}

/// Plans one embedding batch for both fresh and incremental runs: pending
/// fragments' inputs are materialized from their owning entities (the only
/// copies made), deduplicated by model+fingerprint/content identity. No
/// fragment-owned text exists to move or restore, so error fallback simply
/// re-materializes per file.
fn plan_embedding_batch(files: &[PreparedFile]) -> Result<EmbeddingDedup, ModelError> {
    let mut plan = EmbeddingDedup::default();
    // key -> (unique-content index, first file that requested it)
    let mut indices: HashMap<EmbeddingInputKey, (usize, usize)> = HashMap::new();
    let mut unverified = 0_usize;
    let dedup_enabled = embedding_dedup_enabled();
    for (file_index, file) in files.iter().enumerate() {
        for fragment in file.fragments.iter() {
            if fragment.reusable_vector.is_some() {
                continue;
            }
            plan.requested += 1;
            let contents = file
                .fragment_embedding_contents(fragment)
                .map_err(|error| {
                    ModelError::internal(format!(
                        "materialize embedding input for {}: {error}",
                        fragment.model
                    ))
                    .shared()
                })?;
            let key = embedding_input_key(fragment, &contents, dedup_enabled, &mut unverified);
            let index = if let Some(&(index, first_file)) = indices.get(&key) {
                if first_file != file_index {
                    plan.cross_file_duplicates += 1;
                }
                index
            } else {
                let index = plan.contents.len();
                plan.contents.push(contents);
                indices.insert(key, (index, file_index));
                index
            };
            plan.positions.push(index);
        }
    }
    Ok(plan)
}

fn embedding_input_key(
    fragment: &PreparedFragment,
    contents: &[Content],
    dedup_enabled: bool,
    unverified: &mut usize,
) -> EmbeddingInputKey {
    if !dedup_enabled {
        *unverified += 1;
        return EmbeddingInputKey::Unverified(*unverified);
    }
    if !fragment.embedding_fingerprint.is_empty() {
        return EmbeddingInputKey::Verified(
            Arc::clone(&fragment.model),
            fragment.embedding_fingerprint.clone(),
        );
    }
    // Same-pass dedup does not authorize persisted reuse. Hashing each part's
    // own fingerprint avoids serializing the content.
    let fingerprints: Vec<[u8; 32]> =
        contents.iter().map(|part| part.fingerprint()).collect();
    let version = EMBEDDING_FINGERPRINT_VERSION.to_le_bytes();
    let count = (fingerprints.len() as u64).to_le_bytes();
    let mut parts: Vec<&[u8]> = Vec::with_capacity(2 + fingerprints.len());
    parts.push(&version);
    parts.push(&count);
    parts.extend(
        fingerprints
            .iter()
            .map(|fingerprint| fingerprint.as_slice()),
    );
    EmbeddingInputKey::SamePass(
        Arc::clone(&fragment.model),
        hex::encode(crate::utils::sha256_parts(parts)),
    )
}

enum EmbeddedFileOutcome {
    Success {
        file: PreparedFile,
        vectors: Vec<Vec<f32>>,
    },
    Failed {
        file: PreparedFile,
        reason: String,
    },
}

async fn embed_single_prepared_file(
    file: PreparedFile,
    model: &Arc<dyn IndexEmbeddingRuntime>,
    signal: Option<CancellationToken>,
    progress: Option<IndexProgressReporter>,
    scheduler: &EmbeddingScheduler,
    started: Instant,
) -> Result<EmbeddingBatchOutcome, ModelError> {
    let (outcome, requests, unique_inputs) = match embed_file(
        &file,
        model,
        scheduler,
        signal.as_ref(),
        progress.clone(),
    )
    .await
    {
        Ok(result) => (
            EmbeddedFileOutcome::Success {
                file,
                vectors: result.embedding.vectors,
            },
            result.requests,
            result.unique_inputs,
        ),
        Err(error) if error.should_fail_fast() => return Err(error),
        Err(error) => (
            EmbeddedFileOutcome::Failed {
                file,
                reason: model_error_text(&error),
            },
            0,
            0,
        ),
    };
    Ok(EmbeddingBatchOutcome {
        outcomes: vec![outcome],
        duration: started.elapsed(),
        requests,
        unique_inputs,
        cross_file_duplicates: 0,
    })
}

async fn embed_prepared_files_owned(
    files: Vec<PreparedFile>,
    model: Arc<dyn IndexEmbeddingRuntime>,
    signal: Option<CancellationToken>,
    progress: Option<IndexProgressReporter>,
    scheduler: Arc<EmbeddingScheduler>,
    fresh_build: bool,
) -> Result<EmbeddingBatchOutcome, ModelError> {
    embed_prepared_files(files, model, signal, progress, scheduler, fresh_build).await
}

async fn embed_prepared_files(
    files: Vec<PreparedFile>,
    model: Arc<dyn IndexEmbeddingRuntime>,
    signal: Option<CancellationToken>,
    progress: Option<IndexProgressReporter>,
    scheduler: Arc<EmbeddingScheduler>,
    fresh_build: bool,
) -> Result<EmbeddingBatchOutcome, ModelError> {
    let started = Instant::now();
    if files.len() == 1
        && files[0].pending_embedding_count() > model.info().model().max_batch_size()
    {
        let file = files.into_iter().next().expect("one prepared file");
        return embed_single_prepared_file(file, &model, signal, progress, &scheduler, started).await;
    }
    let plan = plan_embedding_batch(&files)?;
    let EmbeddingDedup {
        contents,
        positions,
        requested,
        cross_file_duplicates,
    } = plan;
    let unique_inputs = contents.len();
    report_embedding_progress(progress.as_ref(), &scheduler, describe_files(&files));
    let result = embed_with_retry(
        &*model,
        &contents,
        &scheduler,
        signal.as_ref(),
        progress.clone(),
    )
    .await;
    let outcomes = match result {
        Ok(embedding) => split_embedding(
            files,
            &positions,
            unique_inputs,
            requested,
            embedding,
            fresh_build,
        ),
        Err(error) if error.should_fail_fast() => return Err(error),
        Err(_) => {
            // Inputs were materialized into the plan only; fragments still
            // hold no text copies, so per-file fallback re-materializes
            // from entities with nothing to restore.
            drop(contents);
            let mut outcomes = Vec::with_capacity(files.len());
            let mut fallback_requests = 0;
            let mut fallback_unique = 0;
            for file in files {
                match embed_file(
                    &file,
                    &*model,
                    &scheduler,
                    signal.as_ref(),
                    progress.clone(),
                )
                .await
                {
                    Ok(result) => {
                        fallback_requests += result.requests;
                        fallback_unique += result.unique_inputs;
                        outcomes.push(EmbeddedFileOutcome::Success {
                            file,
                            vectors: result.embedding.vectors,
                        });
                    }
                    Err(error) if error.should_fail_fast() => return Err(error),
                    Err(error) => outcomes.push(EmbeddedFileOutcome::Failed {
                        file,
                        reason: model_error_text(&error),
                    }),
                }
            }
            return Ok(EmbeddingBatchOutcome {
                outcomes,
                duration: started.elapsed(),
                requests: fallback_requests,
                unique_inputs: fallback_unique,
                cross_file_duplicates: 0,
            });
        }
    };
    Ok(EmbeddingBatchOutcome {
        outcomes,
        duration: started.elapsed(),
        requests: requested,
        unique_inputs,
        cross_file_duplicates,
    })
}

fn split_embedding(
    files: Vec<PreparedFile>,
    positions: &[usize],
    unique_inputs: usize,
    requested: usize,
    embedding: EmbeddingResult,
    fresh_build: bool,
) -> Vec<EmbeddedFileOutcome> {
    if embedding.vectors.len() != unique_inputs {
        let reason = format!(
            "embedding returned {} vectors for {} unique inputs ({} pending fragments)",
            embedding.vectors.len(),
            unique_inputs,
            requested,
        );
        return files
            .into_iter()
            .map(|file| EmbeddedFileOutcome::Failed {
                file,
                reason: reason.clone(),
            })
            .collect();
    }

    // Every position must address a returned vector and the position list
    // must cover every pending fragment; anything else is a dedup defect and
    // fails the batch instead of panicking the driver (or silently
    // substituting vector 0).
    let total_pending: usize = files.iter().map(|f| f.pending_embedding_count()).sum();
    if positions.len() != total_pending
        || positions
            .iter()
            .any(|&position| position >= embedding.vectors.len())
    {
        let reason = format!(
            "invalid embedding positions: {} positions for {} pending fragments, {} vectors",
            positions.len(),
            total_pending,
            embedding.vectors.len(),
        );
        return files
            .into_iter()
            .map(|file| EmbeddedFileOutcome::Failed {
                file,
                reason: reason.clone(),
            })
            .collect();
    }

    // Fresh builds move each vector into its sole output, or into the last
    // output that references a deduplicated input. Replacing builds preserve
    // the prior per-fragment clone behavior.
    let mut remaining_uses = if fresh_build {
        let mut remaining_uses = vec![0_usize; unique_inputs];
        for &position in positions {
            remaining_uses[position] += 1;
        }
        remaining_uses
    } else {
        Vec::new()
    };
    let mut vectors = embedding.vectors;
    let mut positions = positions.iter();
    files
        .into_iter()
        .map(|file| {
            let mut file_vectors = Vec::with_capacity(file.pending_embedding_count());
            for _ in 0..file.pending_embedding_count() {
                let position = positions
                    .next()
                    .copied()
                    .expect("validated positions cover every pending fragment");
                let vector = if fresh_build {
                    remaining_uses[position] -= 1;
                    if remaining_uses[position] == 0 {
                        std::mem::take(&mut vectors[position])
                    } else {
                        vectors[position].clone()
                    }
                } else {
                    vectors[position].clone()
                };
                file_vectors.push(vector);
            }
            EmbeddedFileOutcome::Success {
                file,
                vectors: file_vectors,
            }
        })
        .collect()
}


#[derive(Debug)]
struct EmbedFileResult {
    embedding: EmbeddingResult,
    requests: usize,
    unique_inputs: usize,
}

async fn embed_file(
    file: &PreparedFile,
    model: &dyn IndexEmbeddingRuntime,
    scheduler: &EmbeddingScheduler,
    signal: Option<&CancellationToken>,
    progress: Option<IndexProgressReporter>,
) -> Result<EmbedFileResult, ModelError> {
    let maximum = model.info().model().max_batch_size();
    let batch_signal = signal.map_or_else(CancellationToken::new, CancellationToken::child_token);
    let dedup = plan_embedding_batch(std::slice::from_ref(file))?;
    let unique_contents = dedup.contents;
    let mut running = FuturesUnordered::new();
    for (batch_index, fragments) in unique_contents.chunks(maximum).enumerate() {
        running.push(embed_fragment_batch(
            batch_index * maximum,
            fragments,
            model,
            scheduler,
            Some(&batch_signal),
            progress.clone(),
        ));
    }

    let mut batches = Vec::new();
    let mut first_error = None;
    while let Some(result) = running.next().await {
        match result {
            Ok(batch) => batches.push(batch),
            Err(error) => {
                if error.should_fail_fast() {
                    batch_signal.cancel();
                }
                if first_error.as_ref().is_none_or(|first: &ModelError| {
                    !first.should_fail_fast() && error.should_fail_fast()
                }) {
                    first_error = Some(error);
                }
            }
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    batches.sort_by_key(|batch| batch.start);
    let mut unique_vectors = Vec::with_capacity(unique_contents.len());
    let mut unique_truncated = Vec::new();
    for batch in batches {
        unique_vectors.extend(batch.embedding.vectors);
        unique_truncated.extend(
            batch
                .embedding
                .truncated
                .into_iter()
                .map(|index| batch.start + index),
        );
    }
    if unique_vectors.len() != unique_contents.len() {
        return Err(ModelError::internal(format!(
            "embedding returned {} vectors for {} unique inputs",
            unique_vectors.len(),
            unique_contents.len(),
        ))
        .shared());
    }
    let vectors = dedup
        .positions
        .iter()
        .map(|position| unique_vectors[*position].clone())
        .collect::<Vec<_>>();
    let truncated = dedup
        .positions
        .iter()
        .enumerate()
        .filter_map(|(pending_index, position)| {
            unique_truncated.contains(position).then_some(pending_index)
        })
        .collect::<Vec<_>>();
    Ok(EmbedFileResult {
        embedding: EmbeddingResult { vectors, truncated },
        requests: dedup.requested,
        unique_inputs: unique_contents.len(),
    })
}

struct FragmentBatchResult {
    start: usize,
    embedding: EmbeddingResult,
}

async fn embed_fragment_batch(
    start: usize,
    contents: &[Vec<crate::domain::Content>],
    model: &dyn IndexEmbeddingRuntime,
    scheduler: &EmbeddingScheduler,
    signal: Option<&CancellationToken>,
    progress: Option<IndexProgressReporter>,
) -> Result<FragmentBatchResult, ModelError> {
    match embed_with_retry(model, contents, scheduler, signal, progress.clone()).await {
        Ok(embedding) => Ok(FragmentBatchResult { start, embedding }),
        Err(error) if contents.len() == 1 || error.should_fail_fast() => Err(error),
        Err(_) => {
            let mut vectors = Vec::with_capacity(contents.len());
            let mut truncated = Vec::new();
            for (index, content) in contents.iter().enumerate() {
                let embedding = embed_with_retry(
                    model,
                    std::slice::from_ref(content),
                    scheduler,
                    signal,
                    progress.clone(),
                )
                .await
                .map_err(|error| {
                    error.wrap(
                        "Embedding fragment failed after one-by-one fallback",
                        Some(format!("fragmentOrdinal={}", start + index)),
                    )
                })?;
                let Some(vector) = embedding.vectors.into_iter().next() else {
                    return Err(ModelError::internal(
                        "embedding returned no vector for a fragment",
                    )
                    .shared());
                };
                vectors.push(vector);
                if !embedding.truncated.is_empty() {
                    truncated.push(index);
                }
            }
            Ok(FragmentBatchResult {
                start,
                embedding: EmbeddingResult { vectors, truncated },
            })
        }
    }
}

fn model_error_text(error: &ModelError) -> String {
    let mut parts = vec![error.code().to_owned()];
    parts.push(error.to_string());
    if let Some(context) = error.context() {
        parts.push(context.to_owned());
    }
    if let Some(cause) = error.cause() {
        parts.push(cause.to_owned());
    }
    parts.join(": ")
}

fn report_embedding_progress(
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

fn report(context: &IndexingContext<'_>, progress: IndexProgress) {
    if let Some(reporter) = &context.on_progress {
        reporter.report(progress);
    }
}

fn describe_files(files: &[PreparedFile]) -> String {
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
    timings: Vec<TimingEntry>,
    counters: Vec<CounterEntry>,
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
    fn merge(&mut self, other: Metrics) {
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
