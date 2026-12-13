use std::{
    borrow::Cow,
    collections::HashMap,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
use tokio::sync::Notify;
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
        model::{EmbeddingModelInfo, EmbeddingPurpose, EmbeddingResult},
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
    storage::types::{BULK_INGEST_NATIVE_ROW_LIMIT, BulkIngestFile, IndexedFragment},
    utils::{DecodeFailure, collapse_whitespace, decode_index_text, sha256},
};

use super::budget::{
    Budget, PREPARED_FILE_BYTES, QUEUED_COMMIT_BYTES, QUEUED_COMMIT_FILES, QUEUED_COMMIT_ROWS,
    SOURCE_FILE_BYTES,
};
use super::{input_budget::index_chunk_options, model_progress, storage::IndexStorage};

const MAX_SKIPPED_FILE_SAMPLES: usize = 20;
// All default file-size limits are at least this large.
const MIN_DEFAULT_FILE_SIZE_BYTES: u64 = 1024 * 1024;
const EMBEDDING_TRANSIENT_MAX_RETRIES: usize = 3;
const EMBEDDING_RATE_LIMIT_MAX_RETRIES: usize = 6;
const EMBEDDING_TRANSIENT_RETRY_BASE_DELAY: Duration = Duration::from_millis(500);
const EMBEDDING_RATE_LIMIT_RETRY_BASE_DELAY: Duration = Duration::from_secs(2);
const EMBEDDING_TRANSIENT_RETRY_MAX_DELAY: Duration = Duration::from_secs(8);
const EMBEDDING_RATE_LIMIT_RETRY_MAX_DELAY: Duration = Duration::from_secs(30);
const EMBEDDING_RETRY_JITTER_MILLIS: u64 = 500;
const EMBEDDING_SUCCESS_STREAK_MIN: usize = 4;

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
        .finalize_writes_detailed()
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
    let stored_files = storage.list_files()?;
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
    let (discovered_files, _) =
        classify_files(workspace, snapshot.files, &stored_files, &control).await?;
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
struct ProgressBase {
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
struct IndexWriteStats {
    files_indexed: usize,
    files_failed: usize,
    skipped_files: Vec<SkippedFile>,
    entities_created: usize,
    failed_files: Vec<PathBuf>,
    failed_reasons: Vec<String>,
    reconcile_row_reads: usize,
    reconcile_row_hit_files: usize,
    reconcile_row_miss_files: usize,
    reconcile_vectors_reused: usize,
    reconcile_content_addressed_reused: usize,
    reconcile_embeddings_computed: usize,
    reconcile_row_read_micros: u64,
    reconcile_vector_fetch_micros: u64,
    embedding_requests: usize,
    embedding_unique_inputs: usize,
    embedding_cross_file_duplicates: usize,
}

#[derive(Default)]
struct DiffPlan {
    files_scanned: usize,
    added: usize,
    modified: usize,
    pending: usize,
    unchanged: usize,
    deleted: Vec<FileRecord>,
    candidates: Vec<IndexCandidate>,
}

impl DiffPlan {
    const fn pending_count(&self) -> usize {
        self.added + self.modified + self.pending
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CandidateKind {
    Added,
    Modified,
    Pending,
}

struct IndexCandidate {
    kind: CandidateKind,
    scanned: ScannedFile,
    existing: Option<FileRecord>,
}

struct ScannedFile {
    id: Option<FileId>,
    relative_path: SourcePath,
    /// Runtime formats, absent when detection is skipped or fails.
    formats: Option<Vec<FileFormat>>,
    discovered: DiscoveredFile,
    detection_error: Option<EngineError>,
}

impl ScannedFile {
    fn to_record(&self) -> Result<FileRecord, EngineError> {
        FileRecord::new(
            self.id
                .ok_or_else(|| EngineError::internal("file must be registered before indexing"))?,
            self.relative_path.clone(),
            FileSnapshot {
                size_bytes: self.discovered.size_bytes,
                modified_epoch_ms: self.discovered.modified_epoch_ms,
                content_hash: None,
            },
            FileIndexStatus::NotIndexed,
        )
    }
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
    // `workspace` already carries this pass's timestamp, so the comparison must
    // use the manifest that is still published. A scoped pass must not load
    // every stored record just to answer this: one projected epoch scan.
    let published_state_current = match published_ms {
        None => true,
        Some(published) => storage
            .max_indexed_epoch_ms()?
            .is_none_or(|latest| latest <= published),
    };
    if matches!(scope, ChangeScope::Paths(_)) {
        let unfinished = storage.unfinished_paths()?;
        scope.include_unfinished(root, &unfinished);
    }
    // Full passes need every record anyway; scoped passes fetch only the
    // records inside their scope (plus unfinished repairs added above).
    let existing = match &scope {
        ChangeScope::All => storage.list_files()?,
        ChangeScope::Paths(_) => {
            let ids: Vec<FileId> = storage
                .list_file_paths()?
                .into_iter()
                .filter(|(_, relative)| scope.contains(&root.join(relative)))
                .map(|(id, _)| id)
                .collect();
            let mut records: Vec<FileRecord> =
                storage.fetch_files(&ids)?.into_values().collect();
            records.sort_by(|left, right| {
                left.relative_path()
                    .cmp(right.relative_path())
                    .then_with(|| left.id().cmp(&right.id()))
            });
            records
        }
    };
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
    let (scan_result, classification_skips) =
        classify_files(workspace, snapshot.files, &existing, &control).await?;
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

fn delete_stale_files(
    context: &IndexingContext<'_>,
    deleted: &[FileRecord],
) -> Result<(), EngineError> {
    for file in deleted {
        throw_if_cancelled(context.signal.as_ref())?;
        context.storage.delete_file(file.id()).map_err(|error| {
            EngineError::storage_failure(format!(
                "delete stale file {}: {error}",
                file.relative_path().display()
            ))
        })?;
    }
    Ok(())
}

fn resolve_scanned_identities(
    storage: &dyn IndexStorage,
    scanned: &mut [ScannedFile],
) -> Result<(), EngineError> {
    let paths = scanned
        .iter()
        .filter(|scan| scan.id.is_none())
        .map(|scan| scan.relative_path.to_path_buf())
        .collect::<Vec<_>>();
    if paths.is_empty() {
        return Ok(());
    }
    let ids = storage.resolve_file_ids(&paths)?;
    if ids.len() != paths.len() {
        return Err(EngineError::storage_failure(
            "storage returned an incorrect number of file IDs",
        ));
    }
    for (scan, id) in scanned.iter_mut().filter(|scan| scan.id.is_none()).zip(ids) {
        scan.id = Some(id);
    }
    Ok(())
}

fn content_payload_bytes(content: &Content) -> usize {
    match content {
        Content::Text(text) | Content::Code(text) => text.capacity(),
        Content::Image(image) => image.data().len(),
    }
}

fn metadata_payload_bytes(metadata: &EntityMetadata) -> usize {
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

fn compute_diff(scanned: Vec<ScannedFile>, existing_files: &[FileRecord]) -> DiffPlan {
    // References into the caller's slice: cloning every stored row (and its
    // path) just to index by path doubles plan-phase metadata traffic.
    // Rows are cloned only where the plan itself must own them (candidates
    // and deletions).
    let mut existing_by_path = existing_files
        .iter()
        .map(|file| (file.relative_path(), file))
        .collect::<HashMap<_, _>>();
    let mut plan = DiffPlan {
        files_scanned: scanned.len(),
        ..DiffPlan::default()
    };

    for scanned in scanned {
        let existing = existing_by_path.remove(&scanned.relative_path);
        let kind = match &existing {
            Some(file) if matches!(file.index_status(), FileIndexStatus::Deleting) => {
                plan.deleted.push((*file).clone());
                continue;
            }
            None => CandidateKind::Added,
            Some(existing)
                if existing.index_status().is_skipped()
                    && scanned.detection_error.is_none()
                    && snapshot_matches(existing, &scanned.discovered) =>
            {
                // Binary content that has not changed stays settled: it is not
                // pending work, and re-reading it would only produce the same skip.
                plan.unchanged += 1;
                continue;
            }
            Some(existing) if !existing.index_status().is_indexed() => CandidateKind::Pending,
            Some(existing)
                if scanned.detection_error.is_none()
                    && file_is_unchanged(existing, &scanned.discovered) =>
            {
                plan.unchanged += 1;
                continue;
            }
            Some(_) => CandidateKind::Modified,
        };
        plan.increment(kind);
        plan.candidates.push(IndexCandidate {
            kind,
            scanned,
            existing: existing.cloned(),
        });
    }
    plan.deleted.extend(existing_by_path.into_values().cloned());
    plan.deleted
        .sort_by(|left, right| left.relative_path().cmp(right.relative_path()));
    plan
}

fn file_is_unchanged(existing: &FileRecord, discovered: &DiscoveredFile) -> bool {
    existing.index_status().is_indexed() && snapshot_matches(existing, discovered)
}

/// Whether the discovered file carries the same snapshot as the stored row, so a
/// settled status (indexed or skipped) still answers for the path.
fn snapshot_matches(existing: &FileRecord, discovered: &DiscoveredFile) -> bool {
    existing.snapshot().modified_epoch_ms.is_some()
        && existing.snapshot().size_bytes == discovered.size_bytes
        && existing.snapshot().modified_epoch_ms == discovered.modified_epoch_ms
        && existing.snapshot().content_hash.is_some()
}

impl DiffPlan {
    fn increment(&mut self, kind: CandidateKind) {
        match kind {
            CandidateKind::Added => self.added += 1,
            CandidateKind::Modified => self.modified += 1,
            CandidateKind::Pending => self.pending += 1,
        }
    }

    fn resolve_modified_as_unchanged(&mut self) {
        self.modified = self.modified.saturating_sub(1);
        self.unchanged += 1;
    }
}

async fn resolve_status_modifications(
    scanner: &dyn WorkspaceScannerPort,
    control: &TaskControl,
    diff: &mut DiffPlan,
) -> Result<(), EngineError> {
    let mut same_content = 0;
    for candidate in &diff.candidates {
        if candidate.kind != CandidateKind::Modified || candidate.scanned.detection_error.is_some()
        {
            continue;
        }
        let source = read_source(scanner, control, &candidate.scanned.discovered).await?;
        let hash = sha256(&source.bytes);
        if candidate.existing.as_ref().is_some_and(|existing| {
            existing.snapshot().size_bytes == candidate.scanned.discovered.size_bytes
                && existing.snapshot().content_hash == Some(hash)
        }) {
            same_content += 1;
        }
    }
    diff.modified = diff.modified.saturating_sub(same_content);
    diff.unchanged += same_content;
    Ok(())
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
struct ReconcileStats {
    rows_loaded: bool,
    rows_hit: bool,
    vectors_reused: usize,
    content_addressed_reused: usize,
    embeddings_computed: usize,
    row_read_micros: u64,
    vector_fetch_micros: u64,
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

struct PendingFileCommit {
    file: FileRecord,
    entities: Vec<Entity>,
    entries: Vec<IndexedFragment>,
    graph: FileGraphResult,
    reconcile: ReconcileStats,
    public_entities: usize,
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
    diff: &mut DiffPlan,
    metrics: &mut Metrics,
    progress_base: Option<ProgressBase>,
    model_prepared: &mut bool,
) -> Result<IndexWriteStats, EngineError> {
    let mut running: RunningEmbeddings = FuturesUnordered::new();
    let result = index_candidates_inner(
        context,
        control,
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
            self.context.storage.is_fresh_build(),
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
}

async fn index_candidates_inner<'context>(
    context: &'context IndexingContext<'context>,
    control: &TaskControl,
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
            CommitMode::of(context.storage),
            context.commit_storage.clone(),
        ),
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
        if state.budget.window_needs_drain(candidate_source_bytes) {
            // Window boundary is a pacing point, not a barrier: hand the
            // filling batch to embedding and the commit queue to the writer,
            // then keep preparing. Running embedding tasks keep their
            // prepared charges (released per outcome), and the permit bound
            // in `drain_one_if_full` still backpressures when tasks pile up.
            // The pass end still drains everything before returning.
            state.flush_batch().await?;
            state.flush_commits("window_drain").await?;
            state.budget.reset_source_window();
        }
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
                context.storage.update_file_snapshot(&file)?;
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
        if state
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
        state.budget.admit_prepared(prepared.prepared_payload_bytes);

        let pending_embeddings = prepared.pending_embedding_count();
        if prepared.fragments.is_empty() || pending_embeddings == 0 {
            let prepared_bytes = prepared.prepared_payload_bytes;
            let commit = prepare_file_commit(prepared, Vec::new())?;
            state.submit(commit).await?;
            state.budget.release_prepared(prepared_bytes);
            continue;
        }

        if pending_embeddings > max_batch_size {
            state.flush_batch().await?;
            ensure_model_prepared(context, state.model_prepared).await?;
            push_embedding(
                state.running,
                vec![prepared],
                context,
                context.storage.is_fresh_build(),
                Arc::clone(&state.scheduler),
            );
        } else {
            if state.batch_fragments > 0
                && state.batch_fragments + pending_embeddings > max_batch_size
            {
                state.flush_batch().await?;
            }
            state.batch_fragments += pending_embeddings;
            state.batch.push(prepared);
            if state.batch_fragments == max_batch_size {
                state.flush_batch().await?;
            }
        }

        // The concurrency bound is a real limit, so it stays visible here.
        state.drain_one_if_full().await?;
    }

    state.flush_batch().await?;
    state.drain_all().await?;
    state.flush_commits("pass_end").await?;
    throw_if_cancelled(context.signal.as_ref())?;
    Ok(())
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

#[expect(
    clippy::too_many_arguments,
    reason = "bounded bulk-commit batching updates timing, counters, and progress together"
)]
/// Native rows one prepared commit will write. Mirrors the count the store uses
/// to decide its own batch boundary.
fn pending_commit_row_count(commit: &PendingFileCommit) -> usize {
    bulk_commit_native_row_count(
        commit.entities.len(),
        commit.entries.len(),
        commit.file.relative_path().as_path(),
    )
}

/// Bytes one prepared commit keeps resident until it is flushed. Content,
/// fragment text, metadata strings and vectors, which is what the queue holds.
fn pending_commit_payload_bytes(commit: &PendingFileCommit) -> usize {
    // Graph and file-record payloads are part of the resident commit; the
    // graph is currently empty for the built-in extractors, but the queue
    // accounting must not silently understate it if they start emitting.
    let mut bytes = std::mem::size_of_val(&commit.file)
        .saturating_add(commit.file.relative_path().as_path().as_os_str().len());
    for node in &commit.graph.nodes {
        bytes = bytes.saturating_add(std::mem::size_of_val(node));
    }
    for edge in &commit.graph.edges {
        bytes = bytes.saturating_add(std::mem::size_of_val(edge));
    }
    for pending in &commit.graph.pending_refs {
        bytes = bytes.saturating_add(std::mem::size_of_val(pending));
    }
    for entity in &commit.entities {
        bytes = bytes
            .saturating_add(std::mem::size_of::<Entity>())
            .saturating_add(content_payload_bytes(entity.content()))
            .saturating_add(entity.metadata().map_or(0, metadata_payload_bytes));
    }
    for entry in &commit.entries {
        bytes = bytes
            .saturating_add(std::mem::size_of::<IndexedFragment>())
            .saturating_add(entry.fts_text.capacity())
            .saturating_add(entry.input_fingerprint.len())
            .saturating_add(entry.vector.len() * std::mem::size_of::<f32>());
    }
    bytes
}

fn bulk_commit_native_row_count(
    entity_rows: usize,
    fragment_rows: usize,
    relative_path: &Path,
) -> usize {
    let possible_directory_rows = relative_path
        .components()
        .filter(|component| matches!(component, Component::Normal(_)))
        .count()
        .saturating_sub(1);
    entity_rows
        .saturating_add(fragment_rows)
        .saturating_add(1) // file row
        .saturating_add(possible_directory_rows)
}

/// Where a finished file commit goes. Decided once per run from the store mode,
/// so no call site re-asks the storage whether this is a fresh build.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CommitMode {
    /// A fresh build streams through the store's micro-batch writer.
    Streaming,
    /// An incremental run replaces one file at a time.
    Replacing,
}

impl CommitMode {
    fn of(storage: &dyn IndexStorage) -> Self {
        if storage.is_fresh_build() {
            Self::Streaming
        } else {
            Self::Replacing
        }
    }
}

/// One place where a finished commit is written, whichever path the run uses.
///
/// Streaming flushes run on a background blocking task when the context
/// carries an owned storage handle: the driver hands over a full queue and
/// keeps preparing, and outcomes are applied when the flush settles. At most
/// one flush is in flight at a time, preserving the store's sequential
/// bulk-ingest contract. Without an owned handle (unit tests) the sink falls
/// back to writing synchronously on the driver.
/// Background flushes that may be handed to the writer ahead of settlement.
/// Two slots let the driver fill the next batch while the previous one is
/// still writing; the store's own write lock keeps native calls sequential
/// and outcomes are always applied oldest-first.
const MAX_IN_FLIGHT_FLUSHES: usize = 2;

struct CommitSink {
    mode: CommitMode,
    queue: Vec<PendingFileCommit>,
    /// Queue-local accounting for flush triggers. The budget counts queue
    /// plus in-flight together (the resident bound); triggers must look at
    /// the queue alone or a still-running flush would shrink every batch.
    queue_files: usize,
    queue_rows: usize,
    queue_bytes: usize,
    oldest_queued_at: Option<Instant>,
    in_flight: std::collections::VecDeque<InFlightFlush>,
    storage_arc: Option<Arc<dyn IndexStorage>>,
}

struct InFlightFlush {
    handle: tokio::task::JoinHandle<Result<FlushBatchOutcome, EngineError>>,
    files: usize,
    rows: usize,
    bytes: usize,
    reason: &'static str,
    profile: Option<(u64, Option<u128>)>,
}

impl CommitSink {
    fn new(mode: CommitMode, storage_arc: Option<Arc<dyn IndexStorage>>) -> Self {
        Self {
            mode,
            queue: Vec::new(),
            queue_files: 0,
            queue_rows: 0,
            queue_bytes: 0,
            oldest_queued_at: None,
            in_flight: std::collections::VecDeque::new(),
            storage_arc,
        }
    }

    fn is_streaming(&self) -> bool {
        self.mode == CommitMode::Streaming
    }

    /// Hands one finished commit to the chosen path.
    ///
    /// A replacing sink writes it now and returns the detail to report; a
    /// streaming sink queues it and returns `None`, because its detail arrives
    /// with the batch that flushes it.
    async fn submit(
        &mut self,
        context: &IndexingContext<'_>,
        diff: &DiffPlan,
        progress_base: Option<ProgressBase>,
        metrics: &mut Metrics,
        stats: &mut IndexWriteStats,
        budget: &mut Budget,
        commit: PendingFileCommit,
    ) -> Result<Option<String>, EngineError> {
        if !self.is_streaming() {
            let started = Instant::now();
            let detail = commit_incremental_file(context.storage, &commit, stats)?;
            metrics.record("index_commit", started.elapsed(), 1);
            return Ok(Some(detail));
        }
        let rows = pending_commit_row_count(&commit);
        let bytes = pending_commit_payload_bytes(&commit);
        let queue_bound_reached = self.queue_files >= QUEUED_COMMIT_FILES
            || self.queue_rows.saturating_add(rows) > QUEUED_COMMIT_ROWS
            || self.queue_bytes.saturating_add(bytes) > QUEUED_COMMIT_BYTES;
        let resident_bound_reached = budget
            .queued_commit_bytes()
            .saturating_add(bytes)
            > QUEUED_COMMIT_BYTES;
        if queue_bound_reached || resident_bound_reached {
            self.flush(
                context,
                diff,
                progress_base,
                metrics,
                stats,
                budget,
                "queue_bound",
            )
            .await?;
        }
        budget.admit_commit(rows, bytes);
        let fills = self.queue_files.saturating_add(1) >= QUEUED_COMMIT_FILES
            || self.queue_rows.saturating_add(rows) >= QUEUED_COMMIT_ROWS
            || self.queue_bytes.saturating_add(bytes) >= QUEUED_COMMIT_BYTES;
        if self.queue.is_empty() && resource_profile::enabled() {
            self.oldest_queued_at = Some(Instant::now());
        }
        self.queue_files += 1;
        self.queue_rows += rows;
        self.queue_bytes += bytes;
        self.queue.push(commit);
        if fills {
            self.flush(
                context,
                diff,
                progress_base,
                metrics,
                stats,
                budget,
                "queue_full",
            )
            .await?;
        }
        Ok(None)
    }

    /// Hands every queued commit to the writer as one native batch: settling
    /// any previous flush first, then spawning this one without waiting for
    /// it. A no-op for a replacing sink and for an empty queue.
    ///
    /// `reason` names the condition that decided to flush, so the profile can
    /// separate a full batch from a window drain's tail.
    async fn flush(
        &mut self,
        context: &IndexingContext<'_>,
        diff: &DiffPlan,
        progress_base: Option<ProgressBase>,
        metrics: &mut Metrics,
        stats: &mut IndexWriteStats,
        budget: &mut Budget,
        reason: &'static str,
    ) -> Result<(), EngineError> {
        if self.queue.is_empty() {
            return Ok(());
        }
        if self.in_flight.len() >= MAX_IN_FLIGHT_FLUSHES {
            self.settle_inflight(context, diff, progress_base, metrics, stats, budget)
                .await?;
        }
        let oldest_queue_age = self.oldest_queued_at.take().map(|time| time.elapsed());
        let commits = std::mem::take(&mut self.queue);
        self.queue_files = 0;
        self.queue_rows = 0;
        self.queue_bytes = 0;
        let files = commits.len();
        let rows: usize = commits.iter().map(pending_commit_row_count).sum();
        let bytes: usize = commits.iter().map(pending_commit_payload_bytes).sum();
        let profile = resource_profile::enabled().then(|| {
            let operation_id = resource_profile::next_operation_id();
            resource_profile::checkpoint(
                "bulk_commit_start",
                json!({
                    "operation_id": operation_id,
                    "reason": reason,
                    "files": files,
                    "native_rows": rows,
                    "native_row_limit": BULK_INGEST_NATIVE_ROW_LIMIT,
                    "oversized_single_file": files == 1 && rows > BULK_INGEST_NATIVE_ROW_LIMIT,
                    "oldest_queue_age_us": oldest_queue_age.map(|age| age.as_micros()),
                }),
            );
            (operation_id, resource_profile::monotonic_ns())
        });
        if let Some(storage_arc) = &self.storage_arc {
            let storage_arc = Arc::clone(storage_arc);
            let handle = tokio::task::spawn_blocking(move || {
                commit_bulk_files(&*storage_arc, commits)
            });
            self.in_flight.push_back(InFlightFlush {
                handle,
                files,
                rows,
                bytes,
                reason,
                profile,
            });
            return Ok(());
        }
        let result = commit_bulk_files(context.storage, commits);
        self.apply_flush_outcome(
            result,
            profile,
            files,
            rows,
            bytes,
            reason,
            context,
            diff,
            progress_base,
            metrics,
            stats,
            budget,
        )
    }

    /// Waits for every background flush oldest-first and applies outcomes.
    /// Called unconditionally before the pass returns, so storage is never
    /// closed under an in-flight write. Every slot is drained even when an
    /// earlier outcome fails (first error retained): dropping a
    /// `JoinHandle` would detach a still-running native write.
    async fn settle_all_inflight(
        &mut self,
        context: &IndexingContext<'_>,
        diff: &DiffPlan,
        progress_base: Option<ProgressBase>,
        metrics: &mut Metrics,
        stats: &mut IndexWriteStats,
        budget: &mut Budget,
    ) -> Result<(), EngineError> {
        let mut first_error: Option<EngineError> = None;
        while !self.in_flight.is_empty() {
            if let Err(error) = self
                .settle_inflight(context, diff, progress_base, metrics, stats, budget)
                .await
            {
                first_error.get_or_insert(error);
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Waits for the oldest background flush and applies its outcomes.
    async fn settle_inflight(
        &mut self,
        context: &IndexingContext<'_>,
        diff: &DiffPlan,
        progress_base: Option<ProgressBase>,
        metrics: &mut Metrics,
        stats: &mut IndexWriteStats,
        budget: &mut Budget,
    ) -> Result<(), EngineError> {
        let Some(in_flight) = self.in_flight.pop_front() else {
            return Ok(());
        };
        let result = in_flight
            .handle
            .await
            .map_err(|error| {
                EngineError::internal(format!("bulk commit task failed to join: {error}"))
            })
            .and_then(|outcome| outcome);
        self.apply_flush_outcome(
            result,
            in_flight.profile,
            in_flight.files,
            in_flight.rows,
            in_flight.bytes,
            in_flight.reason,
            context,
            diff,
            progress_base,
            metrics,
            stats,
            budget,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_flush_outcome(
        &self,
        result: Result<FlushBatchOutcome, EngineError>,
        profile: Option<(u64, Option<u128>)>,
        files: usize,
        rows: usize,
        bytes: usize,
        reason: &'static str,
        context: &IndexingContext<'_>,
        diff: &DiffPlan,
        progress_base: Option<ProgressBase>,
        metrics: &mut Metrics,
        stats: &mut IndexWriteStats,
        budget: &mut Budget,
    ) -> Result<(), EngineError> {
        if let Some((operation_id, start_monotonic_ns)) = profile {
            let (elapsed, thread_cpu, success) = match &result {
                Ok(batch) => (batch.elapsed, batch.thread_cpu, true),
                Err(_) => (Duration::ZERO, None, false),
            };
            resource_profile::checkpoint(
                "bulk_commit_end",
                json!({
                    "operation_id": operation_id,
                    "reason": reason,
                    "files": files,
                    "native_rows": rows,
                    "elapsed_us": elapsed.as_micros(),
                    "thread_cpu_us": thread_cpu.map(|cpu| cpu.as_micros()),
                    "start_monotonic_ns": start_monotonic_ns,
                    "end_monotonic_ns": resource_profile::monotonic_ns(),
                    "success": success,
                }),
            );
        }
        let batch = result?;
        // One timed entry per flush: the count is flushes, not files, so the
        // average is a per-batch cost. The resident measures below read the
        // pre-drain accounting (the peak this flush empties); only this
        // batch's share is drained, because newer commits may already be
        // queued behind it.
        metrics.record("index_commit", batch.elapsed, 1);
        metrics.measure(
            "index_budget_resident_bytes",
            budget.accounted_resident_bytes() as u64,
        );
        metrics.measure(
            "index_budget_ceiling_bytes",
            Budget::resident_upper_bound_bytes() as u64,
        );
        budget.drain_commits_partial(files, rows, bytes);
        for outcome in batch.outcomes {
            apply_commit_delta(stats, &outcome.delta);
            report_indexing(context, stats, diff, progress_base, Some(outcome.detail), None);
        }
        Ok(())
    }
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

/// Per-file stat changes produced by a commit, applied by the driver when
/// the outcome comes back. A background commit worker must not mutate driver
/// stats, so its writes return deltas instead.
#[derive(Default)]
struct CommitDelta {
    files_indexed: usize,
    entities_created: usize,
    failed: Option<(std::path::PathBuf, String)>,
    reconcile_row_reads: usize,
    reconcile_row_hit_files: usize,
    reconcile_row_miss_files: usize,
    reconcile_vectors_reused: usize,
    reconcile_content_addressed_reused: usize,
    reconcile_embeddings_computed: usize,
    reconcile_row_read_micros: u64,
    reconcile_vector_fetch_micros: u64,
}

fn apply_commit_delta(stats: &mut IndexWriteStats, delta: &CommitDelta) {
    stats.files_indexed += delta.files_indexed;
    stats.entities_created += delta.entities_created;
    if let Some((path, reason)) = &delta.failed {
        stats.files_failed += 1;
        stats.failed_files.push(path.clone());
        stats.failed_reasons.push(reason.clone());
    }
    stats.reconcile_row_reads += delta.reconcile_row_reads;
    stats.reconcile_row_hit_files += delta.reconcile_row_hit_files;
    stats.reconcile_row_miss_files += delta.reconcile_row_miss_files;
    stats.reconcile_vectors_reused += delta.reconcile_vectors_reused;
    stats.reconcile_content_addressed_reused += delta.reconcile_content_addressed_reused;
    stats.reconcile_embeddings_computed += delta.reconcile_embeddings_computed;
    stats.reconcile_row_read_micros = stats
        .reconcile_row_read_micros
        .saturating_add(delta.reconcile_row_read_micros);
    stats.reconcile_vector_fetch_micros = stats
        .reconcile_vector_fetch_micros
        .saturating_add(delta.reconcile_vector_fetch_micros);
}

struct CommitOutcome {
    detail: String,
    delta: CommitDelta,
}

struct FlushBatchOutcome {
    outcomes: Vec<CommitOutcome>,
    elapsed: Duration,
    thread_cpu: Option<Duration>,
}

fn commit_incremental_file(
    storage: &dyn IndexStorage,
    commit: &PendingFileCommit,
    stats: &mut IndexWriteStats,
) -> Result<String, EngineError> {
    if let Err(error) = storage.replace_file(
        &commit.file,
        &commit.entities,
        &commit.entries,
        &commit.graph,
    ) {
        if error.code() == EngineError::INVALID_ARGUMENT {
            let (detail, delta) = record_invalid_commit(storage, commit, &error)?;
            apply_commit_delta(stats, &delta);
            return Ok(detail);
        }
        return Err(EngineError::storage_failure(format!(
            "replace file {}: {error}",
            commit.file.relative_path().display()
        )));
    }
    let (detail, delta) = finish_file_commit(commit);
    apply_commit_delta(stats, &delta);
    Ok(detail)
}

/// Writes one bulk batch and returns per-file outcomes without touching
/// driver stats, so it can run on a background thread while the driver keeps
/// preparing. Elapsed/thread-CPU are measured here because the native call
/// happens here.
fn commit_bulk_files(
    storage: &dyn IndexStorage,
    mut commits: Vec<PendingFileCommit>,
) -> Result<FlushBatchOutcome, EngineError> {
    let started = Instant::now();
    let cpu_started = resource_profile::thread_cpu_time();
    if commits.is_empty() {
        return Ok(FlushBatchOutcome {
            outcomes: Vec::new(),
            elapsed: started.elapsed(),
            thread_cpu: None,
        });
    }
    let inputs = commits
        .iter()
        .map(|commit| BulkIngestFile {
            file: &commit.file,
            entities: &commit.entities,
            entries: &commit.entries,
            graph: &commit.graph,
        })
        .collect::<Vec<_>>();
    let results = storage.bulk_ingest_files(&inputs)?;
    if results.len() != commits.len() {
        return Err(EngineError::internal(
            "bulk ingestion returned an incorrect result count",
        ));
    }
    let mut outcomes = Vec::with_capacity(commits.len());
    for (commit, result) in commits.drain(..).zip(results) {
        match result {
            Ok(()) => {
                let (detail, delta) = finish_file_commit(&commit);
                outcomes.push(CommitOutcome { detail, delta });
            }
            Err(error) if error.code() == EngineError::INVALID_ARGUMENT => {
                let (detail, delta) = record_invalid_commit(storage, &commit, &error)?;
                outcomes.push(CommitOutcome { detail, delta });
            }
            Err(error) => {
                return Err(EngineError::storage_failure(format!(
                    "bulk-ingest file {}: {error}",
                    commit.file.relative_path().display()
                )));
            }
        }
    }
    let thread_cpu = resource_profile::thread_cpu_time()
        .zip(cpu_started)
        .and_then(|(end, start)| end.checked_sub(start));
    Ok(FlushBatchOutcome {
        outcomes,
        elapsed: started.elapsed(),
        thread_cpu,
    })
}

fn record_invalid_commit(
    storage: &dyn IndexStorage,
    commit: &PendingFileCommit,
    error: &EngineError,
) -> Result<(String, CommitDelta), EngineError> {
    let reason = mark_file_failed(storage, &commit.file, "validate", error)?;
    Ok((
        format!("failed {}", commit.file.relative_path().display()),
        CommitDelta {
            failed: Some((commit.file.relative_path().to_path_buf(), reason)),
            ..CommitDelta::default()
        },
    ))
}

fn finish_file_commit(commit: &PendingFileCommit) -> (String, CommitDelta) {
    let reconcile = &commit.reconcile;
    let delta = CommitDelta {
        files_indexed: 1,
        entities_created: commit.public_entities,
        reconcile_row_reads: usize::from(reconcile.rows_loaded),
        reconcile_row_hit_files: usize::from(reconcile.rows_hit),
        reconcile_row_miss_files: usize::from(reconcile.rows_loaded && !reconcile.rows_hit),
        reconcile_vectors_reused: reconcile.vectors_reused,
        reconcile_content_addressed_reused: reconcile.content_addressed_reused,
        reconcile_embeddings_computed: reconcile.embeddings_computed,
        reconcile_row_read_micros: reconcile.row_read_micros,
        reconcile_vector_fetch_micros: reconcile.vector_fetch_micros,
        ..CommitDelta::default()
    };
    (
        format!("indexed {}", commit.file.relative_path().display()),
        delta,
    )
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

fn mark_file_failed(
    storage: &dyn IndexStorage,
    file: &FileRecord,
    stage: &str,
    error: &EngineError,
) -> Result<String, EngineError> {
    let reason = collapse_whitespace(&format!("{stage}: {error}"));
    storage
        .mark_file_failed(file, &reason)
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
        .mark_file_skipped(file, reason)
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

async fn embed_with_retry(
    model: &dyn IndexEmbeddingRuntime,
    contents: &[Vec<Content>],
    scheduler: &EmbeddingScheduler,
    signal: Option<&CancellationToken>,
    progress: Option<IndexProgressReporter>,
) -> Result<EmbeddingResult, ModelError> {
    let mut attempt = 0;
    loop {
        if signal.is_some_and(CancellationToken::is_cancelled) {
            return Err(ModelError::cancelled("embedding was cancelled"));
        }
        let permit = scheduler.acquire(signal).await?;
        let result = model
            .embed(
                contents,
                EmbeddingOptions {
                    purpose: EmbeddingPurpose::Document,
                    signal: signal.cloned(),
                    ..EmbeddingOptions::default()
                },
                progress.clone(),
            )
            .await;
        drop(permit);
        match result {
            Ok(result) => {
                scheduler.record_success();
                return Ok(result);
            }
            Err(error) => {
                let retry = classify_embedding_retry(&error);
                if !retry.retryable || attempt >= maximum_retry_attempts(retry) {
                    return Err(error);
                }
                let delay = retry_delay(attempt, retry);
                scheduler.record_retryable_failure(retry.rate_limited, delay);
                abortable_delay(delay, signal).await?;
                attempt += 1;
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct RetryClassification {
    retryable: bool,
    rate_limited: bool,
    retry_after: Option<Duration>,
}

fn classify_embedding_retry(error: &ModelError) -> RetryClassification {
    RetryClassification {
        retryable: error.is_retryable(),
        rate_limited: error.is_rate_limited(),
        retry_after: error.retry_after(),
    }
}

fn maximum_retry_attempts(retry: RetryClassification) -> usize {
    if retry.rate_limited {
        EMBEDDING_RATE_LIMIT_MAX_RETRIES
    } else {
        EMBEDDING_TRANSIENT_MAX_RETRIES
    }
}

fn retry_delay(attempt: usize, retry: RetryClassification) -> Duration {
    if let Some(retry_after) = retry.retry_after {
        return retry_after;
    }
    let (base, maximum) = if retry.rate_limited {
        (
            EMBEDDING_RATE_LIMIT_RETRY_BASE_DELAY,
            EMBEDDING_RATE_LIMIT_RETRY_MAX_DELAY,
        )
    } else {
        (
            EMBEDDING_TRANSIENT_RETRY_BASE_DELAY,
            EMBEDDING_TRANSIENT_RETRY_MAX_DELAY,
        )
    };
    let multiplier = 1_u32
        .checked_shl(attempt.try_into().unwrap_or(u32::MAX))
        .unwrap_or(u32::MAX);
    let exponential = base.saturating_mul(multiplier);
    exponential
        .saturating_add(Duration::from_millis(pseudo_jitter()))
        .min(maximum)
}

async fn abortable_delay(
    duration: Duration,
    signal: Option<&CancellationToken>,
) -> Result<(), ModelError> {
    if duration.is_zero() {
        return Ok(());
    }
    if let Some(signal) = signal {
        tokio::select! {
            () = tokio::time::sleep(duration) => Ok(()),
            () = signal.cancelled() => Err(ModelError::cancelled("embedding was cancelled")),
        }
    } else {
        tokio::time::sleep(duration).await;
        Ok(())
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

fn pseudo_jitter() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::from(duration.subsec_nanos()) % EMBEDDING_RETRY_JITTER_MILLIS
        })
}

#[derive(Clone, Copy)]
struct EmbeddingConcurrencyPolicy {
    initial: usize,
    minimum: usize,
    maximum: usize,
    adaptive: bool,
}

fn resolve_index_batch_policy(
    requested: Option<usize>,
    model: &dyn IndexEmbeddingRuntime,
) -> Result<EmbeddingConcurrencyPolicy, EngineError> {
    if requested == Some(0) {
        return resolve_embedding_policy(requested, model.concurrency_defaults());
    }
    resolve_embedding_policy(
        crate::models::batch_concurrency(&model.info().model().reference(), requested),
        model.concurrency_defaults(),
    )
}

fn resolve_embedding_policy(
    requested: Option<usize>,
    defaults: EmbeddingConcurrencyDefaults,
) -> Result<EmbeddingConcurrencyPolicy, EngineError> {
    if requested == Some(0) {
        return Err(EngineError::invalid_argument(
            "embedding_concurrency must be greater than zero",
        ));
    }
    if let Some(requested) = requested {
        return Ok(EmbeddingConcurrencyPolicy {
            initial: requested,
            minimum: 1,
            maximum: requested,
            adaptive: requested > 1,
        });
    }

    let initial = defaults.initial.max(1);
    let maximum = defaults.maximum.max(initial);
    Ok(EmbeddingConcurrencyPolicy {
        initial,
        minimum: initial.min(4),
        maximum,
        adaptive: maximum > 1,
    })
}

struct EmbeddingScheduler {
    policy: EmbeddingConcurrencyPolicy,
    state: Mutex<SchedulerState>,
    notify: Notify,
}

struct SchedulerState {
    active: usize,
    current: usize,
    cooldown_until: Option<Instant>,
    retryable_failures: usize,
    success_streak: usize,
}

impl EmbeddingScheduler {
    fn new(policy: EmbeddingConcurrencyPolicy) -> Self {
        Self {
            policy,
            state: Mutex::new(SchedulerState {
                active: 0,
                current: policy.initial,
                cooldown_until: None,
                retryable_failures: 0,
                success_streak: 0,
            }),
            notify: Notify::new(),
        }
    }

    /// How many spawned batches the driver should keep in flight. This is
    /// the adaptive permit count actually being issued, not the policy
    /// maximum: tasks beyond the permit count only queue inside the
    /// scheduler while occupying driver slots, so the driver would believe
    /// more embeddings are running than the model is executing.
    fn inflight_target(&self) -> usize {
        self.lock_state().current.max(1)
    }

    async fn acquire(
        &self,
        signal: Option<&CancellationToken>,
    ) -> Result<SchedulerPermit<'_>, ModelError> {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if signal.is_some_and(CancellationToken::is_cancelled) {
                return Err(ModelError::cancelled(
                    "embedding was cancelled while waiting for capacity",
                ));
            }
            let cooldown = {
                let state = self.lock_state();
                state
                    .cooldown_until
                    .and_then(|deadline| deadline.checked_duration_since(Instant::now()))
            };
            if let Some(duration) = cooldown {
                abortable_delay(duration, signal).await?;
                continue;
            }

            {
                let mut state = self.lock_state();
                if state.active < state.current {
                    state.active += 1;
                    return Ok(SchedulerPermit { scheduler: self });
                }
            }
            if let Some(signal) = signal {
                tokio::select! {
                    () = notified.as_mut() => {}
                    () = signal.cancelled() => {
                        return Err(ModelError::cancelled(
                            "embedding was cancelled while waiting for capacity",
                        ));
                    }
                }
            } else {
                notified.await;
            }
        }
    }

    fn release(&self) {
        let mut state = self.lock_state();
        state.active = state.active.saturating_sub(1);
        drop(state);
        self.notify.notify_waiters();
    }

    fn record_success(&self) {
        let mut state = self.lock_state();
        if !self.policy.adaptive || state.current >= self.policy.maximum {
            return;
        }
        state.success_streak += 1;
        if state.success_streak < EMBEDDING_SUCCESS_STREAK_MIN.max(state.current * 2) {
            return;
        }
        state.current += 1;
        state.success_streak = 0;
        drop(state);
        self.notify.notify_waiters();
    }

    fn record_retryable_failure(&self, rate_limited: bool, delay: Duration) {
        let mut state = self.lock_state();
        state.retryable_failures += 1;
        if rate_limited && !delay.is_zero() {
            let deadline = Instant::now() + delay;
            state.cooldown_until = Some(
                state
                    .cooldown_until
                    .map_or(deadline, |current| current.max(deadline)),
            );
        }
        if self.policy.adaptive {
            state.current = (state.current / 2).max(self.policy.minimum);
            state.success_streak = 0;
        }
    }

    fn snapshot(&self) -> IndexEmbeddingProgress {
        let state = self.lock_state();
        IndexEmbeddingProgress {
            concurrency: Some(state.current),
            max_concurrency: Some(self.policy.maximum),
            retryable_failures: Some(state.retryable_failures),
            ..IndexEmbeddingProgress::default()
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, SchedulerState> {
        crate::utils::lock_mutex(&self.state)
    }
}

struct SchedulerPermit<'scheduler> {
    scheduler: &'scheduler EmbeddingScheduler,
}

impl Drop for SchedulerPermit<'_> {
    fn drop(&mut self) {
        self.scheduler.release();
    }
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

fn report_indexing(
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
    if context.storage.is_read_only() {
        return Err(EngineError::invalid_argument(
            "indexing requires writable workspace storage",
        ));
    }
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

async fn classify_files(
    workspace: &Workspace,
    files: Vec<DiscoveredFile>,
    stored: &[FileRecord],
    control: &TaskControl,
) -> Result<(Vec<ScannedFile>, Vec<SkippedFile>), EngineError> {
    let workspace = workspace.clone();
    let stored = stored.to_vec();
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

async fn read_source(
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

fn throw_if_cancelled(signal: Option<&CancellationToken>) -> Result<(), EngineError> {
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
struct Metrics {
    timings: Vec<TimingEntry>,
    counters: Vec<CounterEntry>,
}

impl Metrics {
    fn record(&mut self, name: &str, duration: Duration, count: usize) {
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
    fn measure(&mut self, name: &str, value: u64) {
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
mod tests {
    use super::super::budget;
    use crate::storage::types::ReusableVector;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use futures_util::FutureExt;
    use tempfile::tempdir;
    use tokio::time::sleep;
    use zg_host_native::NativeScanner;

    use crate::{
        EngineResult,
        api::index::progress::IndexProgressPhase,
        domain::{
            Content, IndexDescriptor,
            model::{EmbeddingMetric, EmbeddingModelInfo},
        },
    };

    use super::*;

    #[test]
    fn lexical_text_reserves_the_trailing_separator_with_large_fragments() {
        for text in ["a".repeat(1024), "dữ liệu 🦀\n".repeat(128)] {
            for content in [Content::Text(text.clone()), Content::Code(text.clone())] {
                let output = lexical_text(&content, None);
                assert_eq!(output, format!("{text}\n"));
                assert!(
                    output.capacity() <= output.len() + output.len() / 8 + 16,
                    "the final newline must not double the fragment buffer: len={}, capacity={}",
                    output.len(),
                    output.capacity()
                );
            }
        }
    }

    #[test]
    fn lexical_append_preserves_existing_prefix_and_content_separators() {
        let mut output = "heading\n".to_owned();
        append_contents(
            &mut output,
            &[
                Content::Text("alpha\n".to_owned()),
                Content::Code("β\0".to_owned()),
                Content::Text(String::new()),
            ],
        );
        assert_eq!(output, "heading\nalpha\n\nβ\0\n\n");
    }

    #[test]
    fn declaration_documentation_reaches_lexical_and_embedding_inputs() {
        let fixtures = [
            (
                FileFormat::Rust,
                "docs.rs",
                "#[doc = \"recallneedle\"]\n#[diagnostic::on_unimplemented(note = \"diagnostic_only\")]\npub trait Documented {}",
            ),
            (
                FileFormat::JavaScript,
                "docs.js",
                "/** recallneedle */\nexport const read = () => {};",
            ),
            (
                FileFormat::TypeScript,
                "docs.ts",
                "/** recallneedle */\nexport declare function read(): void;",
            ),
            (
                FileFormat::Go,
                "docs.go",
                "package demo\n// recallneedle\ntype Service struct {}",
            ),
        ];
        for (format, path, text) in fixtures {
            let source = TextSource {
                relative_path: SourcePath::new(path).expect("source path"),
                formats: vec![format],
                text: std::borrow::Cow::Borrowed(text),
            };
            let options = crate::extraction::ChunkOptions::default();
            let extracted =
                extract_for_indexing(&source, options, &mut ExtractionProfile::default())
                    .expect("extract code");
            let entities =
                bind_entities(FileId::new(42), extracted.fragments).expect("bind entities");
            assert_eq!(entities.len(), 1, "{format:?}");
            let entity = &entities[0];
            let Some(EntityMetadata::Code(metadata)) = entity.metadata() else {
                panic!("code metadata expected");
            };
            assert!(
                !metadata
                    .signature
                    .as_deref()
                    .expect("signature")
                    .contains("recallneedle")
            );
            let Content::Code(content) = entity.content() else {
                panic!("code content expected");
            };
            assert!(!content.contains("recallneedle"));
            let models = vec![Arc::from("fixture/model"); entities.len()];
            let prepared = prepare_fragments(&entities, &models).expect("index inputs");
            assert!(!prepared.is_empty());
            for item in prepared {
                let entity = &entities[item.entity_index as usize];
                let entity_fragment =
                    &entity.fragments()[item.fragment_ordinal as usize];
                let content =
                    slice_fragment_content(entity, entity_fragment).expect("slice");
                let fts_text = lexical_text(&content, entity.metadata());
                assert!(fts_text.contains("recallneedle"), "{format:?}");
                let contents = embedding_contents_for(
                    entity,
                    entity_fragment,
                    options.max_chunk_chars,
                )
                .expect("embedding inputs");
                let [Content::Code(embedding_text)] = contents.as_slice() else {
                    panic!("code embedding expected");
                };
                assert!(embedding_text.contains("recallneedle"), "{format:?}");
                assert!(!fts_text.contains("diagnostic_only"));
                assert!(!embedding_text.contains("diagnostic_only"));
            }
        }
    }

    #[test]
    fn binding_preserves_complete_entities_and_independent_fragment_ids() {
        let source = TextSource {
            relative_path: SourcePath::new("README.md").expect("source path"),
            formats: vec![FileFormat::Markdown],
            text: std::borrow::Cow::Owned(format!(
                "preamble\n\n# Heading\n\n{}",
                "source contents ".repeat(80)
            )),
        };
        let options = crate::extraction::ChunkOptions {
            max_chunk_chars: Some(64),
            chunk_overlap_chars: Some(0),
        };
        let extracted = extract_for_indexing(&source, options, &mut ExtractionProfile::default())
            .expect("extract markdown");
        let file_id = FileId::new(42);
        let entities = bind_entities(file_id, extracted.fragments.clone()).expect("bind entities");
        let mut reordered = extracted.fragments;
        reordered.reverse();
        for (index, entity) in reordered.iter_mut().enumerate() {
            entity.index = index + 100;
        }
        let mut rebound = bind_entities(file_id, reordered).expect("bind reordered entities");
        rebound.reverse();
        assert_eq!(entities, rebound);
        let mut ids = HashSet::new();
        for entity in &entities {
            assert!(ids.insert(entity.id().as_str()));
            for (ordinal, fragment) in entity.fragments().iter().enumerate() {
                assert!(ids.insert(fragment.id.as_str()));
                assert_eq!(
                    fragment.id.as_str(),
                    format!("{}{:08x}", entity.id().as_str(), ordinal)
                );
            }
            if let crate::domain::Range::Text(range) = entity.source_range() {
                assert_eq!(
                    entity.content(),
                    &Content::Text(
                        crate::utils::slice_text(
                            &source.text,
                            range.start_byte_offset(),
                            range.end_byte_offset()
                        )
                        .expect("source range")
                        .into()
                    )
                );
            }
        }
        let models = vec![Arc::from("fixture/model"); entities.len()];
        let prepared =
            prepare_fragments(&entities, &models).expect("embedding inputs");
        assert_eq!(
            prepared.len(),
            entities
                .iter()
                .map(|entity| entity.fragments().len())
                .sum::<usize>()
        );
        let section = entities
            .iter()
            .find(|entity| entity.fragments().len() > 1)
            .expect("long section");
        for item in prepared
            .iter()
            .filter(|item| entities[item.entity_index as usize].id() == section.id())
        {
            let entity = &entities[item.entity_index as usize];
            let entity_fragment = &entity.fragments()[item.fragment_ordinal as usize];
            let contents =
                embedding_contents_for(entity, entity_fragment, options.max_chunk_chars)
                    .expect("embedding inputs");
            let [Content::Text(text)] = contents.as_slice() else {
                panic!("text embedding")
            };
            assert!(text.starts_with("heading: "));
            assert!(crate::utils::utf16_len(text) <= 64);
        }
    }

    #[test]
    fn embedding_fingerprint_binds_function_identity_and_input() {
        let info = EmbeddingModelInfo::new(
            crate::domain::model::ModelInfo::new(
                "local".to_owned(),
                "fixture".to_owned(),
                [crate::domain::ContentKind::Text],
                4,
            )
            .expect("model info"),
            2,
            EmbeddingMetric::Cosine,
            Some(64),
            None,
        )
        .expect("embedding info");
        let input = vec![Content::Text("same bytes".to_owned())];
        let baseline =
            embedding_input_fingerprint(&info, "artifact-a", &input).expect("fingerprint");
        assert_eq!(
            baseline,
            embedding_input_fingerprint(&info, "artifact-a", &input).expect("stable"),
        );
        assert_ne!(
            baseline,
            embedding_input_fingerprint(&info, "artifact-b", &input).expect("other artifact"),
            "a different embedding function must not authorize reuse",
        );
        assert_ne!(
            baseline,
            embedding_input_fingerprint(
                &info,
                "artifact-a",
                &[Content::Text("other bytes".to_owned())],
            )
            .expect("other input"),
        );
        // A v1 sidecar (pre-E2) hashes only (version=1, model, input). The
        // version/identity change must make it a permanent cache miss rather
        // than silently authorizing reuse under the new function identity.
        let legacy = crate::utils::sha256_hex(
            &serde_json::to_vec(&(1_u32, &info, &input)).expect("legacy fingerprint"),
        );
        assert_ne!(baseline, legacy);

        // Artifact/config changes are represented in model metadata even when
        // the opaque backend identity string is unchanged.
        let changed_config = EmbeddingModelInfo::new(
            crate::domain::model::ModelInfo::new(
                "local".to_owned(),
                "fixture".to_owned(),
                [crate::domain::ContentKind::Text],
                4,
            )
            .expect("model info"),
            3,
            EmbeddingMetric::Cosine,
            Some(128),
            None,
        )
        .expect("changed embedding info");
        assert_ne!(
            baseline,
            embedding_input_fingerprint(&changed_config, "artifact-a", &input)
                .expect("changed config fingerprint"),
        );

        // Backend implementation/revision upgrades use the same opaque
        // identity contract as artifact/template changes.
        assert_ne!(
            embedding_input_fingerprint(&info, "backend-build-a", &input).expect("old backend"),
            embedding_input_fingerprint(&info, "backend-build-b", &input).expect("new backend"),
        );
    }

    #[test]
    fn dedup_shares_vectors_without_merging_canonical_identity_or_fts() {
        // Both files carry the same persisted fingerprint (helper default),
        // so their inputs embed once while entity identities stay distinct.
        let files = vec![
            prepared_test_file(&["alpha"], 0),
            prepared_test_file(&["beta"], 1),
        ];
        let plan = plan_embedding_batch(&files).expect("plan batch");
        assert_eq!(plan.requested, 2);
        assert_eq!(plan.contents.len(), 1, "identical inputs embed once");
        assert_eq!(plan.positions, vec![0, 0]);
        assert_ne!(files[0].entities[0].id(), files[1].entities[0].id());
        assert_ne!(
            files[0]
                .fragment_embedding_contents(&files[0].fragments[0])
                .expect("materialize"),
            files[1]
                .fragment_embedding_contents(&files[1].fragments[0])
                .expect("materialize")
        );
    }

    #[test]
    fn dedup_without_persisted_identity_is_same_pass_only() {
        let mut files = vec![
            prepared_test_file(&["alpha"], 0),
            prepared_test_file(&["alpha"], 1),
            prepared_test_file(&["beta"], 2),
        ];
        for file in &mut files {
            file.fragments[0].embedding_fingerprint = String::new();
        }
        let plan = plan_embedding_batch(&files).expect("plan batch");
        assert_eq!(plan.requested, 3);
        assert_eq!(
            plan.contents.len(),
            2,
            "identical inputs share one same-pass inference"
        );
        assert_eq!(plan.positions, vec![0, 0, 1]);
        assert_eq!(plan.cross_file_duplicates, 1);
    }

    #[test]
    fn fresh_batch_materializes_unique_inputs_without_retaining_copies() {
        let mut files = vec![
            prepared_test_file(&["same"], 0),
            prepared_test_file(&["same"], 1),
            prepared_test_file(&["reused"], 2),
        ];
        files[2].fragments[0].reusable_vector = Some(vec![1.0, 0.0]);
        let expected = vec![Content::Text("same".to_owned())];

        let plan = plan_embedding_batch(&files).expect("plan batch");
        assert_eq!(plan.requested, 2);
        assert_eq!(plan.contents, vec![expected.clone()]);
        assert_eq!(plan.positions, vec![0, 0]);
        // Inputs re-materialize identically from entities on demand (the
        // fallback path relies on this; nothing was moved out of fragments).
        assert_eq!(
            files[0]
                .fragment_embedding_contents(&files[0].fragments[0])
                .expect("materialize"),
            expected.clone()
        );
        assert_eq!(
            files[1]
                .fragment_embedding_contents(&files[1].fragments[0])
                .expect("materialize"),
            expected
        );
        assert_eq!(files[2].pending_embedding_count(), 0);
    }

    #[test]
    fn prepared_content_and_fts_stay_with_their_fragment_vectors_at_commit() {
        use crate::domain::{ByteRange, MarkdownMetadata};

        let bodies = [" 中😀\0\r\n", "尾巴\n"];
        let file_id = FileId::new(42);
        let content = Content::Text(bodies.concat());
        let entity_id = EntityId::new(file_id, &content, Range::Full).expect("entity id");
        let entity = Entity::new(
            entity_id.clone(),
            file_id,
            Range::Full,
            content,
            Some(EntityMetadata::Markdown(MarkdownMetadata {
                heading: Some("Heading".into()),
                scope: Some("Parent".into()),
                level: Some(2),
            })),
            vec![
                EntityFragment {
                    id: FragmentId::new(&entity_id, 0),
                    range: Range::Byte(ByteRange::new(0, 11).expect("first range")),
                },
                EntityFragment {
                    id: FragmentId::new(&entity_id, 1),
                    range: Range::Byte(ByteRange::new(11, 18).expect("second range")),
                },
            ],
        )
        .expect("entity");
        let entities = vec![entity];
        let models = vec![Arc::from("fixture/model")];
        let fragments = prepare_fragments(&entities, &models).expect("prepare fragments");
        let storage = MemoryStorage::default();
        let graph = FileGraphResult {
            pending_refs: vec![crate::domain::PendingRef {
                owner_id: format!("f{}", file_id.get()),
                ref_name: "target".into(),
                receiver_name: None,
                ref_kind: crate::domain::GraphEdgeKind::Calls,
                arity: None,
                line: 1,
                column: 0,
                status: crate::domain::PendingRefStatus::Pending,
                metadata: std::collections::BTreeMap::new(),
            }],
            ..FileGraphResult::default()
        };
        let prepared = PreparedFile {
            file: FileRecord::new(
                file_id,
                SourcePath::new("file.md").expect("path"),
                FileSnapshot {
                    size_bytes: 18,
                    modified_epoch_ms: None,
                    content_hash: Some(crate::utils::sha256(bodies.concat().as_bytes())),
                },
                FileIndexStatus::NotIndexed,
            )
            .expect("file record"),
            entities,
            fragments,
            graph: graph.clone(),
            reconcile: ReconcileStats::default(),
            prepared_payload_bytes: 0,
            embedding_max_chars: None,
        };
        // Both projections materialize identically from entity content.
        for (fragment, body) in prepared.fragments.iter().zip(bodies) {
            let entity = &prepared.entities[fragment.entity_index as usize];
            let entity_fragment = &entity.fragments()[fragment.fragment_ordinal as usize];
            let content = slice_fragment_content(entity, entity_fragment).expect("slice");
            assert_eq!(
                lexical_text(&content, entity.metadata()),
                format!("Heading\nParent\n{body}\n")
            );
            let contents = prepared
                .fragment_embedding_contents(fragment)
                .expect("embedding inputs");
            let [Content::Text(embedding)] = contents.as_slice() else {
                panic!("text embedding");
            };
            assert!(embedding.starts_with("heading: Heading\n"));
            assert!(embedding.ends_with(body));
        }
        let vectors = vec![vec![1.0, 0.0], vec![0.0, 1.0]];
        // The store's incremental path: what `CommitSink` picks when the run is
        // not a fresh build. The streaming path has its own coverage in
        // `storage/store` and in `fresh_build_bulk_commits_multiple_files_together`.
        let commit = prepare_file_commit(prepared, vectors.clone()).expect("prepare commit");
        commit_incremental_file(&storage, &commit, &mut IndexWriteStats::default())
            .expect("commit prepared fragments");
        assert_eq!(
            storage.graphs.lock().expect("stored graph")[&file_id],
            graph
        );
        let entries = storage.entries.lock().expect("stored entries");
        for (((entry, body), vector), ordinal) in entries[&file_id]
            .iter()
            .zip(bodies)
            .zip(vectors)
            .zip(0_u32..)
        {
            assert_eq!(entry.entity_id, entity_id);
            assert_eq!(entry.fragment_id, FragmentId::new(&entity_id, ordinal));
            assert_eq!(entry.model, "fixture/model");
            assert_eq!(entry.vector, vector);
            assert_eq!(entry.fts_text, format!("Heading\nParent\n{body}\n"));
        }
    }

    #[derive(Default)]
    struct MemoryStorage {
        files: Mutex<Vec<FileRecord>>,
        bulk_ingestion: AtomicBool,
        bulk_batches: Mutex<Vec<Vec<FileId>>>,
        graphs: Mutex<HashMap<FileId, FileGraphResult>>,
        entries: Mutex<HashMap<FileId, Vec<IndexedFragment>>>,
        identities: Mutex<HashMap<PathBuf, FileId>>,
        resolved_paths: Mutex<Vec<Vec<PathBuf>>>,
        finalized: AtomicUsize,
        failed_markers: AtomicUsize,
        fail_replacements_once: Mutex<HashSet<FileId>>,
        fail_snapshot_updates: AtomicBool,
        snapshot_update_failed: Notify,
        reusable_vectors: Mutex<HashMap<String, ReusableVector>>,
        fail_vector_fetch: AtomicBool,
    }

    impl IndexStorage for MemoryStorage {
        fn is_read_only(&self) -> bool {
            false
        }

        fn is_fresh_build(&self) -> bool {
            self.bulk_ingestion.load(Ordering::Acquire)
        }

        fn bulk_ingest_files(
            &self,
            files: &[BulkIngestFile<'_>],
        ) -> EngineResult<Vec<Result<(), EngineError>>> {
            crate::utils::lock_mutex(&self.bulk_batches)
                .push(files.iter().map(|file| file.file.id()).collect());
            let mut results = Vec::with_capacity(files.len());
            for file in files {
                match self.replace_file(file.file, file.entities, file.entries, file.graph) {
                    Ok(()) => results.push(Ok(())),
                    Err(error) if error.code() == EngineError::INVALID_ARGUMENT => {
                        results.push(Err(error));
                    }
                    Err(error) => return Err(error),
                }
            }
            Ok(results)
        }

        fn resolve_file_ids(&self, paths: &[PathBuf]) -> EngineResult<Vec<FileId>> {
            self.resolved_paths
                .lock()
                .expect("record allocation")
                .push(paths.to_vec());
            let mut identities = crate::utils::lock_mutex(&self
                .identities);
            paths
                .iter()
                .map(|path| {
                    if let Some(id) = identities.get(path) {
                        return Ok(*id);
                    }
                    let id = FileId::new(u32::try_from(identities.len()).expect("fixture ID"));
                    identities.insert(path.clone(), id);
                    Ok(id)
                })
                .collect()
        }

        fn list_files(&self) -> EngineResult<Vec<FileRecord>> {
            Ok(crate::utils::lock_mutex(&self
                .files)
                .clone())
        }

        fn replace_file(
            &self,
            file: &FileRecord,
            entities: &[Entity],
            entries: &[IndexedFragment],
            graph: &FileGraphResult,
        ) -> EngineResult<()> {
            if self
                .fail_replacements_once
                .lock()
                .expect("failure injection")
                .remove(&file.id())
            {
                return Err(EngineError::storage_failure("injected replacement failure"));
            }
            self.graphs
                .lock()
                .expect("stored graphs")
                .insert(file.id(), graph.clone());
            let mut stored = file.clone();
            stored.set_index_status(FileIndexStatus::Indexed {
                indexed_epoch_ms: 1,
                entity_count: entities.len() as u64,
            })?;
            self.entries
                .lock()
                .expect("stored entries")
                .insert(file.id(), entries.to_vec());
            let mut vectors = self.reusable_vectors.lock().expect("reusable vectors");
            for entry in entries {
                let input_fingerprint = if entry.input_fingerprint.is_empty() {
                    vec![0; 32]
                } else {
                    hex::decode(&entry.input_fingerprint).unwrap_or_default()
                };
                vectors.insert(
                    entry.fragment_id.as_str().to_owned(),
                    ReusableVector {
                        vector: entry.vector.clone(),
                        input_fingerprint,
                        canonical_fingerprint: vec![1; 32],
                        fingerprint_version: 1,
                    },
                );
            }
            drop(vectors);
            let mut files = crate::utils::lock_mutex(&self.files);
            if let Some(existing) = files
                .iter_mut()
                .find(|existing| existing.id() == stored.id())
            {
                *existing = stored;
            } else {
                files.push(stored);
            }
            Ok(())
        }

        fn update_file_snapshot(&self, file: &FileRecord) -> EngineResult<()> {
            if self.fail_snapshot_updates.load(Ordering::Acquire) {
                self.snapshot_update_failed.notify_one();
                return Err(EngineError::storage_failure(
                    "injected snapshot update failure",
                ));
            }
            let mut files = self.files.lock().expect("files");
            let stored = files
                .iter_mut()
                .find(|stored| stored.id() == file.id())
                .expect("existing file");
            stored.set_snapshot(file.snapshot().clone())
        }

        fn mark_file_failed(&self, file: &FileRecord, error: &str) -> EngineResult<()> {
            self.failed_markers.fetch_add(1, Ordering::AcqRel);
            self.graphs
                .lock()
                .expect("stored graphs")
                .remove(&file.id());
            self.entries
                .lock()
                .expect("stored entries")
                .remove(&file.id());
            let mut stored = file.clone();
            stored.set_index_status(FileIndexStatus::Failed {
                error: error.to_owned(),
            })?;
            let mut files = crate::utils::lock_mutex(&self.files);
            if let Some(existing) = files
                .iter_mut()
                .find(|existing| existing.id() == stored.id())
            {
                *existing = stored;
            } else {
                files.push(stored);
            }
            Ok(())
        }

        fn mark_file_skipped(&self, file: &FileRecord, reason: &str) -> EngineResult<()> {
            self.graphs
                .lock()
                .expect("stored graphs")
                .remove(&file.id());
            self.entries
                .lock()
                .expect("stored entries")
                .remove(&file.id());
            let mut stored = file.clone();
            stored.set_index_status(FileIndexStatus::Skipped {
                reason: reason.to_owned(),
            })?;
            let mut files = crate::utils::lock_mutex(&self.files);
            if let Some(existing) = files
                .iter_mut()
                .find(|existing| existing.id() == stored.id())
            {
                *existing = stored;
            } else {
                files.push(stored);
            }
            Ok(())
        }

        fn delete_file(&self, file_id: FileId) -> EngineResult<()> {
            self.graphs.lock().expect("stored graphs").remove(&file_id);
            self.entries
                .lock()
                .expect("stored entries")
                .remove(&file_id);
            crate::utils::lock_mutex(&self.files)
                .retain(|file| file.id() != file_id);
            Ok(())
        }

        fn finalize_writes(&self) -> EngineResult<()> {
            self.finalized.fetch_add(1, Ordering::AcqRel);
            Ok(())
        }

        fn load_reusable_vectors(
            &self,
            file_id: FileId,
            _model: &str,
        ) -> EngineResult<HashMap<String, ReusableVector>> {
            if self
                .fail_vector_fetch
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                return Err(EngineError::storage_failure(
                    "injected vector readback failure",
                ));
            }
            let is_indexed = self.files.lock().expect("files").iter().any(|file| {
                file.id() == file_id
                    && matches!(file.index_status(), FileIndexStatus::Indexed { .. })
            });
            if !is_indexed {
                return Ok(HashMap::new());
            }
            Ok(self
                .reusable_vectors
                .lock()
                .expect("reusable vectors")
                .clone())
        }
    }

    struct RecordingScanner {
        inner: NativeScanner,
        requests: Mutex<Vec<ScanRequest>>,
        reads: AtomicUsize,
        cancel_reads: AtomicBool,
    }

    impl RecordingScanner {
        fn new() -> Self {
            Self {
                inner: NativeScanner::default(),
                requests: Mutex::new(Vec::new()),
                reads: AtomicUsize::new(0),
                cancel_reads: AtomicBool::new(false),
            }
        }
    }

    #[async_trait]
    impl WorkspaceScannerPort for RecordingScanner {
        async fn discover(
            &self,
            request: &ScanRequest,
            control: &TaskControl,
        ) -> Result<ScanSnapshot, HostError> {
            crate::utils::lock_mutex(&self.requests)
                .push(request.clone());
            self.inner.discover(request, control).await
        }

        async fn read_batch(
            &self,
            request: &ReadBatchRequest,
            control: &TaskControl,
        ) -> Result<Vec<HostSource>, HostError> {
            self.reads.fetch_add(1, Ordering::AcqRel);
            if self.cancel_reads.load(Ordering::Acquire) {
                return Err(HostError::cancelled("cancelled while reading source"));
            }
            self.inner.read_batch(request, control).await
        }
    }

    struct ConcurrentModel {
        info: EmbeddingModelInfo,
        prepare_calls: AtomicUsize,
        prepare_failures: AtomicUsize,
        calls: AtomicUsize,
        active: AtomicUsize,
        maximum_active: AtomicUsize,
        fail_embeddings: bool,
        fail_shared: bool,
        transient_failures: AtomicUsize,
        rejected_text: Option<&'static str>,
    }

    struct DrainingFailureModel {
        info: EmbeddingModelInfo,
        fail_first: bool,
        calls: AtomicUsize,
        active: AtomicUsize,
        calls_changed: Notify,
        failure_emitted: AtomicBool,
        failure_changed: Notify,
        released: AtomicBool,
        release_changed: Notify,
    }

    struct UnknownModifiedScanner(NativeScanner);

    #[async_trait]
    impl WorkspaceScannerPort for UnknownModifiedScanner {
        async fn discover(
            &self,
            request: &ScanRequest,
            control: &TaskControl,
        ) -> Result<ScanSnapshot, HostError> {
            let mut snapshot = self.0.discover(request, control).await?;
            for file in &mut snapshot.files {
                file.modified_epoch_ms = None;
                file.source_fingerprint = format!("unknown-mtime:{}", file.size_bytes);
            }
            Ok(snapshot)
        }

        async fn read_batch(
            &self,
            request: &ReadBatchRequest,
            control: &TaskControl,
        ) -> Result<Vec<HostSource>, HostError> {
            let mut sources = self.0.read_batch(request, control).await?;
            for file in &mut sources {
                file.source_fingerprint = format!("unknown-mtime:{}", file.bytes.len());
            }
            Ok(sources)
        }
    }

    impl ConcurrentModel {
        fn new() -> Self {
            Self {
                info: EmbeddingModelInfo::new(
                    crate::domain::model::ModelInfo::new(
                        "local".to_owned(),
                        "test".to_owned(),
                        [
                            crate::domain::ContentKind::Text,
                            crate::domain::ContentKind::Code,
                            crate::domain::ContentKind::Image,
                        ],
                        1,
                    )
                    .expect("valid model metadata"),
                    2,
                    EmbeddingMetric::Cosine,
                    Some(64),
                    None,
                )
                .expect("valid embedding metadata"),
                prepare_calls: AtomicUsize::new(0),
                prepare_failures: AtomicUsize::new(0),
                calls: AtomicUsize::new(0),
                active: AtomicUsize::new(0),
                maximum_active: AtomicUsize::new(0),
                fail_embeddings: false,
                fail_shared: false,
                transient_failures: AtomicUsize::new(0),
                rejected_text: None,
            }
        }
    }

    impl DrainingFailureModel {
        fn new() -> Self {
            Self {
                fail_first: true,
                info: EmbeddingModelInfo::new(
                    crate::domain::model::ModelInfo::new(
                        "local".to_owned(),
                        "test".to_owned(),
                        [
                            crate::domain::ContentKind::Text,
                            crate::domain::ContentKind::Code,
                            crate::domain::ContentKind::Image,
                        ],
                        1,
                    )
                    .expect("valid model metadata"),
                    2,
                    EmbeddingMetric::Cosine,
                    Some(64),
                    None,
                )
                .expect("valid embedding metadata"),
                calls: AtomicUsize::new(0),
                active: AtomicUsize::new(0),
                calls_changed: Notify::new(),
                failure_emitted: AtomicBool::new(false),
                failure_changed: Notify::new(),
                released: AtomicBool::new(false),
                release_changed: Notify::new(),
            }
        }

        async fn wait_for_both_calls(&self) {
            loop {
                let notified = self.calls_changed.notified();
                if self.calls.load(Ordering::Acquire) >= 2 {
                    return;
                }
                notified.await;
            }
        }

        async fn wait_for_release(&self) {
            loop {
                let notified = self.release_changed.notified();
                if self.released.load(Ordering::Acquire) {
                    return;
                }
                notified.await;
            }
        }

        fn release(&self) {
            self.released.store(true, Ordering::Release);
            self.release_changed.notify_waiters();
        }
    }

    #[async_trait]
    impl IndexEmbeddingRuntime for ConcurrentModel {
        fn info(&self) -> &EmbeddingModelInfo {
            &self.info
        }

        fn concurrency_defaults(&self) -> EmbeddingConcurrencyDefaults {
            EmbeddingConcurrencyDefaults {
                initial: 2,
                maximum: 2,
            }
        }

        async fn prepare(
            &self,
            options: EmbeddingPrepareOptions,
            _progress: Option<IndexProgressReporter>,
        ) -> Result<(), ModelError> {
            self.prepare_calls.fetch_add(1, Ordering::AcqRel);
            if options
                .signal
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
            {
                return Err(ModelError::cancelled("fixture preparation was cancelled"));
            }
            if self
                .prepare_failures
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |remaining| {
                    remaining.checked_sub(1)
                })
                .is_ok()
            {
                return Err(ModelError::storage_failure(
                    "injected model preparation failure",
                ));
            }
            Ok(())
        }

        async fn embed(
            &self,
            contents: &[Vec<Content>],
            _options: EmbeddingOptions,
            _progress: Option<IndexProgressReporter>,
        ) -> Result<EmbeddingResult, ModelError> {
            self.calls.fetch_add(1, Ordering::AcqRel);
            if self
                .transient_failures
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |remaining| {
                    remaining.checked_sub(1)
                })
                .is_ok()
            {
                return Err(ModelError::internal("injected transient embedding failure")
                    .transient(Some(Duration::ZERO)));
            }
            if self.fail_shared {
                return Err(ModelError::storage_failure(
                    "injected shared embedding failure",
                ));
            }
            if self.fail_embeddings {
                return Err(ModelError::internal("injected embedding failure"));
            }
            if self.rejected_text.is_some_and(|rejected| {
                contents.iter().flatten().any(
                    |content| matches!(content, Content::Text(text) if text.contains(rejected)),
                )
            }) {
                return Err(ModelError::invalid_argument(
                    "injected request-specific embedding failure",
                ));
            }
            let active = self.active.fetch_add(1, Ordering::AcqRel) + 1;
            self.maximum_active.fetch_max(active, Ordering::AcqRel);
            sleep(Duration::from_millis(10)).await;
            self.active.fetch_sub(1, Ordering::AcqRel);
            Ok(EmbeddingResult {
                vectors: contents.iter().map(|_| vec![1.0, 0.0]).collect(),
                truncated: Vec::new(),
            })
        }
    }

    #[async_trait]
    impl IndexEmbeddingRuntime for DrainingFailureModel {
        fn info(&self) -> &EmbeddingModelInfo {
            &self.info
        }

        fn concurrency_defaults(&self) -> EmbeddingConcurrencyDefaults {
            EmbeddingConcurrencyDefaults {
                initial: 2,
                maximum: 2,
            }
        }

        async fn prepare(
            &self,
            _options: EmbeddingPrepareOptions,
            _progress: Option<IndexProgressReporter>,
        ) -> Result<(), ModelError> {
            Ok(())
        }

        async fn embed(
            &self,
            contents: &[Vec<Content>],
            _options: EmbeddingOptions,
            _progress: Option<IndexProgressReporter>,
        ) -> Result<EmbeddingResult, ModelError> {
            let call = self.calls.fetch_add(1, Ordering::AcqRel);
            self.active.fetch_add(1, Ordering::AcqRel);
            self.calls_changed.notify_waiters();
            self.wait_for_both_calls().await;

            if call == 0 {
                self.active.fetch_sub(1, Ordering::AcqRel);
                if !self.fail_first {
                    return Ok(EmbeddingResult {
                        vectors: contents.iter().map(|_| vec![1.0, 0.0]).collect(),
                        truncated: Vec::new(),
                    });
                }
                self.failure_emitted.store(true, Ordering::Release);
                self.failure_changed.notify_waiters();
                return Err(ModelError::storage_failure(
                    "injected terminal embedding failure",
                ));
            }

            // Intentionally ignore cancellation to model native work that has already
            // entered a blocking inference runtime and must be drained by its caller.
            self.wait_for_release().await;
            self.active.fetch_sub(1, Ordering::AcqRel);
            Ok(EmbeddingResult {
                vectors: contents.iter().map(|_| vec![1.0, 0.0]).collect(),
                truncated: Vec::new(),
            })
        }
    }

    fn prepared_test_file(texts: &[&str], ordinal: u32) -> PreparedFile {
        let file_id = FileId::new(100 + ordinal);
        let mut entities = Vec::with_capacity(texts.len());
        let mut fragments = Vec::with_capacity(texts.len());
        for (index, text) in texts.iter().enumerate() {
            let content = Content::Text((*text).to_owned());
            let entity_id =
                EntityId::new(file_id, &content, Range::Full).expect("fixture entity ID");
            entities.push(
                Entity::new(
                    entity_id.clone(),
                    file_id,
                    Range::Full,
                    content,
                    None,
                    vec![EntityFragment {
                        id: FragmentId::new(&entity_id, 0),
                        range: Range::Full,
                    }],
                )
                .expect("entity"),
            );
            fragments.push(PreparedFragment {
                model: Arc::from("local/test"),
                entity_index: index as u32,
                fragment_ordinal: 0,
                embedding_fingerprint: "a".repeat(64),
                reusable_vector: None,
                reusable_same_identity: false,
            });
        }
        PreparedFile {
            file: FileRecord::new(
                file_id,
                SourcePath::new(format!("file-{ordinal}.txt")).expect("source path"),
                FileSnapshot {
                    size_bytes: 0,
                    modified_epoch_ms: None,
                    content_hash: None,
                },
                FileIndexStatus::NotIndexed,
            )
            .expect("file record"),
            entities,
            fragments,
            graph: FileGraphResult::default(),
            reconcile: ReconcileStats::default(),
            prepared_payload_bytes: 0,
            embedding_max_chars: None,
        }
    }

    fn workspace(root: &Path) -> Workspace {
        Workspace::new(
            root,
            crate::domain::WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout"),
            crate::domain::ScanRules::default(),
            Some(crate::workspace::CURRENT_INDEX_VERSION),
            Some(uuid::Uuid::new_v4().to_string()),
            1,
            1,
            crate::domain::IndexState::Enabled(Box::new(
                IndexDescriptor::new(
                    EmbeddingModelInfo::new(
                        crate::domain::model::ModelInfo::new(
                            "local".to_owned(),
                            "test".to_owned(),
                            [
                                crate::domain::ContentKind::Text,
                                crate::domain::ContentKind::Code,
                                crate::domain::ContentKind::Image,
                            ],
                            32,
                        )
                        .expect("valid model metadata"),
                        2,
                        EmbeddingMetric::Cosine,
                        Some(64),
                        None,
                    )
                    .expect("valid embedding metadata"),
                    std::collections::BTreeMap::new(),
                    std::collections::BTreeMap::new(),
                    crate::domain::FTS_CONFIG,
                )
                .expect("index descriptor"),
            )),
        )
        .expect("workspace")
    }

    fn with_scan_rules(
        workspace: &Workspace,
        update: &crate::api::index::options::ScanRulesUpdate,
    ) -> Workspace {
        Workspace::new(
            workspace.source_root(),
            workspace.layout().clone(),
            update.apply(workspace.scan()).expect("scan rules"),
            workspace.index_version(),
            workspace.storage_generation().map(str::to_owned),
            workspace.created_epoch_ms(),
            workspace.updated_epoch_ms(),
            workspace.index().clone(),
        )
        .expect("workspace")
    }

    #[tokio::test]
    async fn replacement_errors_abort_without_file_retry_or_finalization() {
        // Zero-byte files are skipped by scanning; whitespace reaches the no-fragment commit.
        for (source, embedding_calls) in [("indexable text", 1), (" \n", 0)] {
            let directory = tempdir().expect("workspace");
            std::fs::write(directory.path().join("file.txt"), source).expect("source");
            let workspace = workspace(directory.path());
            let scanner = RecordingScanner::new();
            let storage = MemoryStorage::default();
            let file_id = storage
                .resolve_file_ids(&[PathBuf::from("file.txt")])
                .expect("file identity")[0];
            storage
                .fail_replacements_once
                .lock()
                .expect("failure injection")
                .insert(file_id);
            let model = Arc::new(ConcurrentModel::new());

            let error = index_workspace(&IndexingContext {
                workspace: &workspace,
                storage: &storage,
                commit_storage: None,
                scanner: &scanner,
                embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
                embedding_concurrency: None,
                on_progress: None,
                signal: None,
                changes: &[],
            })
            .await
            .expect_err("a storage failure must abort indexing");

            assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
            assert!(error.to_string().contains("injected replacement failure"));
            assert_eq!(scanner.requests.lock().expect("scan requests").len(), 1);
            assert_eq!(
                model.prepare_calls.load(Ordering::Acquire),
                embedding_calls,
                "only a real embedding batch prepares the model"
            );
            assert_eq!(model.calls.load(Ordering::Acquire), embedding_calls);
            // These storage operations remain usable after the replacement fails,
            // so neither failed-file recovery nor finalization may hide the error.
            assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
            assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
            assert!(storage.list_files().expect("stored files").is_empty());
        }
    }

    #[tokio::test]
    async fn embedding_errors_remain_file_failures_after_retry() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let mut model = ConcurrentModel::new();
        model.fail_embeddings = true;
        let model = Arc::new(model);

        let result = index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        })
        .await
        .expect("embedding errors allow the index to finish");

        assert_eq!(result.files_failed, 1);
        assert_eq!(storage.failed_markers.load(Ordering::Acquire), 2);
        assert_eq!(storage.finalized.load(Ordering::Acquire), 1);
        let requests = scanner.requests.lock().expect("scan requests");
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[1].scope_paths,
            vec![workspace.source_root().join("file.txt")]
        );
        let files = storage.list_files().expect("stored files");
        let FileIndexStatus::Failed { error } = files[0].index_status() else {
            panic!("embedding failure must remain attached to the file");
        };
        assert!(error.contains("injected embedding failure"));
        assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
        assert_eq!(model.calls.load(Ordering::Acquire), 4);
    }

    #[tokio::test]
    async fn preparation_failure_aborts_once_and_a_later_operation_can_retry() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let model = Arc::new(ConcurrentModel::new());
        model.prepare_failures.store(1, Ordering::Release);
        let context = IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        };

        let error = index_workspace(&context)
            .await
            .expect_err("shared preparation failure must abort indexing");
        assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
        assert!(
            error
                .to_string()
                .contains("injected model preparation failure")
        );
        assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
        assert_eq!(model.calls.load(Ordering::Acquire), 0);
        assert_eq!(scanner.requests.lock().expect("scan requests").len(), 1);
        assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
        assert_eq!(storage.finalized.load(Ordering::Acquire), 0);

        let result = index_workspace(&context)
            .await
            .expect("a later indexing operation retries preparation");
        assert_eq!(result.files_failed, 0);
        assert_eq!(model.prepare_calls.load(Ordering::Acquire), 2);
        assert_eq!(model.calls.load(Ordering::Acquire), 1);
        assert_eq!(storage.finalized.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn shared_embedding_failure_aborts_without_file_or_pass_fallback() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let mut model = ConcurrentModel::new();
        model.fail_shared = true;
        let model = Arc::new(model);

        let error = index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        })
        .await
        .expect_err("shared embedding failure must abort indexing");

        assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
        assert!(
            error
                .to_string()
                .contains("injected shared embedding failure")
        );
        assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
        assert_eq!(model.calls.load(Ordering::Acquire), 1);
        assert_eq!(scanner.requests.lock().expect("scan requests").len(), 1);
        assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
        assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn fail_fast_drains_other_index_batches_before_returning() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("first.txt"), "first text").expect("first source");
        std::fs::write(directory.path().join("second.txt"), "second text").expect("second source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let model = Arc::new(DrainingFailureModel::new());
        let context = IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: Some(2),
            on_progress: None,
            signal: None,
            changes: &[],
        };
        let operation = index_workspace(&context);
        tokio::pin!(operation);

        loop {
            let failure = model.failure_changed.notified();
            if model.failure_emitted.load(Ordering::Acquire) {
                break;
            }
            tokio::select! {
                result = operation.as_mut() => {
                    panic!(
                        "indexing returned before the other embedding batch settled: result={result:?}, active={}",
                        model.active.load(Ordering::Acquire)
                    );
                }
                () = failure => {}
            }
        }

        assert_eq!(model.calls.load(Ordering::Acquire), 2);
        assert_eq!(model.active.load(Ordering::Acquire), 1);
        assert!(operation.as_mut().now_or_never().is_none());

        model.release();
        let error = operation
            .await
            .expect_err("the original terminal failure must be returned");
        assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
        assert_eq!(model.active.load(Ordering::Acquire), 0);
        assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn snapshot_failure_drains_other_index_batches_before_returning() {
        let directory = tempdir().expect("workspace");
        for (name, text) in [
            ("first.txt", "first text"),
            ("second.txt", "second text"),
            ("third.txt", "unchanged text"),
        ] {
            std::fs::write(directory.path().join(name), text).expect("source");
        }
        let workspace = workspace(directory.path());
        let scanner = NativeScanner::default();
        let storage = MemoryStorage::default();
        let id = storage
            .resolve_file_ids(&[PathBuf::from("third.txt")])
            .expect("existing file ID")[0];
        storage.files.lock().expect("files").push(
            FileRecord::new(
                id,
                SourcePath::new("third.txt").expect("path"),
                FileSnapshot {
                    size_bytes: 14,
                    modified_epoch_ms: Some(1),
                    content_hash: Some(crate::utils::sha256(b"unchanged text")),
                },
                FileIndexStatus::Indexed {
                    indexed_epoch_ms: 1,
                    entity_count: 0,
                },
            )
            .expect("existing file"),
        );
        storage.fail_snapshot_updates.store(true, Ordering::Release);
        let mut model = DrainingFailureModel::new();
        model.fail_first = false;
        let model = Arc::new(model);
        let context = IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: Some(2),
            on_progress: None,
            signal: None,
            changes: &[],
        };
        let operation = index_workspace(&context);
        tokio::pin!(operation);
        tokio::select! {
            result = operation.as_mut() => {
                panic!("indexing returned before the other embedding batch settled: {result:?}");
            }
            () = storage.snapshot_update_failed.notified() => {}
        }
        assert_eq!(model.calls.load(Ordering::Acquire), 2);
        assert_eq!(model.active.load(Ordering::Acquire), 1);
        assert!(operation.as_mut().now_or_never().is_none());

        model.release();
        let error = operation.await.expect_err("snapshot update failure");
        assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
        assert!(error.message().contains("injected snapshot update failure"));
        assert_eq!(model.active.load(Ordering::Acquire), 0);
        assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn fail_fast_drains_other_fragment_batches_before_returning() {
        let model = Arc::new(DrainingFailureModel::new());
        let scheduler = EmbeddingScheduler::new(
            resolve_embedding_policy(Some(2), model.concurrency_defaults())
                .expect("concurrency policy"),
        );
        let mut file = prepared_test_file(&["first fragment", "second fragment"], 0);
        // Distinct effective inputs: dedup must not merge them into one
        // batch, which this scheduler-drain test relies on.
        file.fragments[0].embedding_fingerprint = "a".repeat(64);
        file.fragments[1].embedding_fingerprint = "b".repeat(64);
        let operation = embed_file(&file, &model, &scheduler, None, None);
        tokio::pin!(operation);

        loop {
            let failure = model.failure_changed.notified();
            if model.failure_emitted.load(Ordering::Acquire) {
                break;
            }
            tokio::select! {
                result = operation.as_mut() => {
                    let _ = result;
                    panic!("file embedding returned before the other fragment batch settled");
                }
                () = failure => {}
            }
        }

        assert_eq!(model.calls.load(Ordering::Acquire), 2);
        assert_eq!(model.active.load(Ordering::Acquire), 1);
        assert!(operation.as_mut().now_or_never().is_none());

        model.release();
        let error = operation
            .await
            .expect_err("the original terminal failure must be returned");
        assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
        assert_eq!(model.active.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn exhausted_transient_failure_aborts_after_one_bounded_retry_budget() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let model = Arc::new(ConcurrentModel::new());
        model
            .transient_failures
            .store(EMBEDDING_TRANSIENT_MAX_RETRIES + 1, Ordering::Release);

        index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        })
        .await
        .expect_err("exhausted transient failures must abort indexing");

        assert_eq!(
            model.calls.load(Ordering::Acquire),
            EMBEDDING_TRANSIENT_MAX_RETRIES + 1
        );
        assert_eq!(scanner.requests.lock().expect("scan requests").len(), 1);
        assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
        assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn request_specific_failure_keeps_targeted_file_fallback() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("good.txt"), "good content").expect("good source");
        std::fs::write(directory.path().join("bad.txt"), "bad content").expect("bad source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let mut model = ConcurrentModel::new();
        {
            let mut metadata = serde_json::to_value(&model.info).expect("model metadata");
            metadata["model"]["maxBatchSize"] = serde_json::json!(32);
            model.info = serde_json::from_value(metadata).expect("valid model metadata");
        }
        model.rejected_text = Some("bad");
        let model = Arc::new(model);

        let result = index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        })
        .await
        .expect("request-specific failures remain file failures");

        assert_eq!(result.files_failed, 1);
        assert_eq!(result.entities_created, 1);
        assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
        assert_eq!(model.calls.load(Ordering::Acquire), 5);
        let files = storage.list_files().expect("stored files");
        assert_eq!(files.len(), 2);
        assert_eq!(
            files
                .iter()
                .filter(|file| file.index_status().is_indexed())
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn pre_cancelled_index_does_not_prepare_the_model() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let model = Arc::new(ConcurrentModel::new());
        let signal = CancellationToken::new();
        signal.cancel();

        let error = index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: Some(signal),
            changes: &[],
        })
        .await
        .expect_err("pre-cancelled indexing must stop before preparation");

        assert_eq!(error.code(), EngineError::CANCELLED);
        assert_eq!(model.prepare_calls.load(Ordering::Acquire), 0);
        assert_eq!(model.calls.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn cancelled_source_preparation_preserves_previously_indexed_content() {
        let directory = tempdir().expect("workspace");
        let path = directory.path().join("file.txt");
        std::fs::write(&path, "original source").expect("source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let model = Arc::new(ConcurrentModel::new());
        let context = IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        };
        index_workspace(&context).await.expect("initial index");
        let files = storage.list_files().expect("files");
        let entries = storage.entries.lock().expect("entries").clone();
        let model_calls = model.calls.load(Ordering::Acquire);
        std::fs::write(&path, "changed source with different size").expect("update");
        scanner.cancel_reads.store(true, Ordering::Release);

        let error = index_workspace(&context)
            .await
            .expect_err("read cancellation must stop indexing");

        assert_eq!(error.code(), EngineError::CANCELLED);
        assert_eq!(storage.list_files().expect("files"), files);
        assert_eq!(*storage.entries.lock().expect("entries"), entries);
        assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
        assert_eq!(model.calls.load(Ordering::Acquire), model_calls);
    }

    #[tokio::test]
    async fn unchanged_content_updates_snapshot_and_lightweight_status_skips_reads() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("file.txt"), "unchanged source").expect("source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let model = Arc::new(ConcurrentModel::new());
        let context = IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        };
        index_workspace(&context).await.expect("initial index");
        let original = storage.list_files().expect("files")[0].clone();
        let mut outdated = original.clone();
        outdated
            .set_snapshot(FileSnapshot {
                modified_epoch_ms: Some(1),
                ..original.snapshot().clone()
            })
            .expect("old snapshot");
        storage.update_file_snapshot(&outdated).expect("old mtime");
        let reads = scanner.reads.load(Ordering::Acquire);
        let model_calls = model.calls.load(Ordering::Acquire);

        let light = get_workspace_index_status(&workspace, &storage, &scanner, None, false)
            .await
            .expect("lightweight status");
        assert_eq!(light.files_modified, 1);
        assert_eq!(scanner.reads.load(Ordering::Acquire), reads);
        let detailed = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
            .await
            .expect("detailed status");
        assert_eq!(detailed.files_modified, 0);
        assert_eq!(scanner.reads.load(Ordering::Acquire), reads + 1);

        let result = index_workspace(&context).await.expect("refresh snapshot");
        assert_eq!(result.files_unchanged, 1);
        assert_eq!(storage.list_files().expect("files"), [original]);
        assert_eq!(model.calls.load(Ordering::Acquire), model_calls);
        let reads = scanner.reads.load(Ordering::Acquire);
        index_workspace(&context).await.expect("unchanged index");
        assert_eq!(scanner.reads.load(Ordering::Acquire), reads);
    }

    #[tokio::test]
    async fn unsupported_model_schemas_fail_before_embedding_or_storage_writes() {
        use std::collections::BTreeMap;
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("note.txt"), "text").expect("source");
        let first = Arc::new(ConcurrentModel::new());
        let mut second = ConcurrentModel::new();
        {
            let mut metadata = serde_json::to_value(&second.info).expect("model metadata");
            metadata["model"]["name"] = serde_json::json!("image");
            second.info = serde_json::from_value(metadata).expect("valid model metadata");
        }
        {
            let mut metadata = serde_json::to_value(&second.info).expect("model metadata");
            metadata["maxImageBytes"] = serde_json::json!(1024);
            second.info = serde_json::from_value(metadata).expect("valid model metadata");
        }
        let second = Arc::new(second);
        let storage = MemoryStorage::default();
        let scanner = NativeScanner::default();
        for multiple in [true, false] {
            let mut workspace = workspace(directory.path());
            workspace = {
                let index = crate::domain::IndexState::Enabled(Box::new(
                    IndexDescriptor::new(
                        first.info.clone(),
                        BTreeMap::from([(ContentKind::Image, second.info.clone())]),
                        std::collections::BTreeMap::new(),
                        crate::domain::FTS_CONFIG,
                    )
                    .expect("index descriptor"),
                ));
                crate::domain::Workspace::new(
                    workspace.source_root(),
                    workspace.layout().clone(),
                    workspace.scan().clone(),
                    if matches!(index, crate::domain::IndexState::Enabled(_)) {
                        workspace
                            .index_version()
                            .or(Some(crate::workspace::CURRENT_INDEX_VERSION))
                    } else {
                        None
                    },
                    if matches!(index, crate::domain::IndexState::Enabled(_)) {
                        workspace.storage_generation().map(str::to_owned)
                    } else {
                        None
                    },
                    workspace.created_epoch_ms(),
                    workspace.updated_epoch_ms(),
                    index,
                )
                .expect("workspace")
            };
            let models: Arc<[Arc<dyn IndexEmbeddingRuntime>]> = if multiple {
                Arc::from([
                    Arc::clone(&first) as Arc<dyn IndexEmbeddingRuntime>,
                    Arc::clone(&second) as Arc<dyn IndexEmbeddingRuntime>,
                ])
            } else {
                Arc::from([Arc::clone(&second) as Arc<dyn IndexEmbeddingRuntime>])
            };
            let context = IndexingContext {
                workspace: &workspace,
                storage: &storage,
                commit_storage: None,
                scanner: &scanner,
                embedding_models: Arc::clone(&models),
                embedding_concurrency: None,
                on_progress: None,
                signal: None,
                changes: &[],
            };
            index_workspace(&context)
                .await
                .expect_err("unsupported model schema");
            assert_eq!(first.calls.load(Ordering::Acquire), 0);
            assert_eq!(second.calls.load(Ordering::Acquire), 0);
            assert!(storage.entries.lock().expect("entries").is_empty());
            assert!(storage.list_files().expect("files").is_empty());
        }
    }

    #[tokio::test]
    async fn unchanged_files_skip_allocation_and_updates_reuse_record_ids() {
        let directory = tempdir().expect("temporary directory");
        let path = directory.path().join("file.txt");
        std::fs::write(&path, "alpha").expect("source");
        let workspace = workspace(directory.path());
        let scanner = UnknownModifiedScanner(NativeScanner::default());
        let storage = MemoryStorage::default();
        let status = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
            .await
            .expect("status");
        assert_eq!(status.files_added, 1);
        assert!(storage.identities.lock().expect("catalog").is_empty());
        let model = Arc::new(ConcurrentModel::new());
        let context = IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        };
        index_workspace(&context).await.expect("initial index");
        assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
        let id = storage.list_files().expect("files")[0].id();
        assert_eq!(storage.resolved_paths.lock().expect("calls").len(), 1);
        index_workspace(&context).await.expect("unchanged index");
        assert_eq!(
            model.prepare_calls.load(Ordering::Acquire),
            1,
            "an unchanged operation must not prepare the model"
        );
        assert_eq!(storage.resolved_paths.lock().expect("calls").len(), 1);

        assert_eq!(
            storage
                .identities
                .lock()
                .expect("catalog")
                .get(Path::new("file.txt")),
            Some(&id)
        );
        std::fs::write(&path, "changed content").expect("update");
        std::fs::write(directory.path().join("new.txt"), "new source").expect("new source");
        let status = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
            .await
            .expect("updated status");
        assert_eq!(status.files_added, 1);
        assert_eq!(status.files_modified, 1);
        assert_eq!(status.files_deleted, 0);
        assert_eq!(storage.identities.lock().expect("catalog").len(), 1);
        let result = index_workspace(&context).await.expect("incremental index");
        assert_eq!(result.files_added, 1);
        assert_eq!(result.files_modified, 1);
        let files = storage.list_files().expect("files");
        assert_eq!(
            files
                .iter()
                .find(|file| file.relative_path().as_path() == Path::new("file.txt"))
                .expect("original file")
                .id(),
            id
        );
        assert_ne!(files[0].id(), files[1].id());
        assert_eq!(
            *storage.resolved_paths.lock().expect("calls"),
            [
                vec![PathBuf::from("file.txt")],
                vec![PathBuf::from("new.txt")],
            ]
        );
    }

    #[test]
    fn bulk_commit_flushes_before_adding_a_file_that_would_cross_the_row_budget() {
        assert_eq!(bulk_commit_native_row_count(0, 0, Path::new("a/b.rs")), 2);
        assert_eq!(
            bulk_commit_native_row_count(10, 20, Path::new("root.rs")),
            31
        );
        let mut budget = Budget::default();
        assert!(!budget.commit_needs_flush_before(20_065, 0));
        budget.admit_commit(1_000, 0);
        assert!(!budget.commit_needs_flush_before(24, 0));
        assert!(budget.commit_needs_flush_before(25, 0));

        let mut full = Budget::default();
        for _ in 0..budget::QUEUED_COMMIT_FILES {
            full.admit_commit(1, 0);
        }
        assert!(full.commit_needs_flush_before(1, 0));
    }

    #[test]
    fn queued_commit_bytes_flush_before_the_queue_grows_past_one_window() {
        let mut budget = Budget::default();
        budget.admit_commit(1, budget::QUEUED_COMMIT_BYTES);
        assert!(
            budget.commit_needs_flush_before(1, 1),
            "a queue already at the byte ceiling must flush before accepting more"
        );
    }

    #[test]
    fn pipeline_window_drains_before_adding_another_candidate_past_budget() {
        let mut budget = Budget::default();
        assert!(!budget.window_needs_drain(SOURCE_FILE_BYTES));
        budget.admit_candidate(SOURCE_FILE_BYTES - 10);
        assert!(!budget.window_needs_drain(10));
        assert!(budget.window_needs_drain(11));

        assert!(budget.source_file_exceeds(SOURCE_FILE_BYTES + 1));
        assert!(!budget.source_file_exceeds(SOURCE_FILE_BYTES));
        assert!(!budget.prepared_file_exceeds(PREPARED_FILE_BYTES));
        assert!(budget.prepared_file_exceeds(PREPARED_FILE_BYTES + 1));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn classification_keeps_distinct_non_unicode_paths_and_existing_ids() {
        use std::os::unix::ffi::OsStrExt;
        let directory = tempdir().expect("temporary directory");
        let paths = [b"source-\xff.txt".as_slice(), b"source-\xfe.txt".as_slice()]
            .map(|bytes| PathBuf::from(std::ffi::OsStr::from_bytes(bytes)));
        assert_eq!(paths[0].to_string_lossy(), paths[1].to_string_lossy());
        let workspace = workspace(directory.path());
        let discovered = paths
            .iter()
            .map(|path| DiscoveredFile {
                root: workspace.source_root().to_path_buf(),
                relative_path: path.clone(),
                size_bytes: 4,
                modified_epoch_ms: None,
                source_fingerprint: String::new(),
            })
            .collect::<Vec<_>>();
        let control = TaskControl::default();
        let (first, _) = classify_files(&workspace, discovered.clone(), &[], &control)
            .await
            .expect("classify");
        assert!(first.iter().all(|scan| scan.id.is_none()));
        assert_ne!(first[0].relative_path, first[1].relative_path);
        assert!(first[0].to_record().is_err());
        let initial = compute_diff(first, &[]);
        assert_eq!(initial.added, 2);
        assert!(initial.deleted.is_empty());
        let stored = initial
            .candidates
            .into_iter()
            .enumerate()
            .map(|(index, candidate)| {
                let mut scan = candidate.scanned;
                scan.id = Some(FileId::new(u32::try_from(index + 1).expect("fixture ID")));
                scan.to_record().expect("registered source")
            })
            .collect::<Vec<_>>();
        let (second, _) = classify_files(&workspace, discovered, &stored, &control)
            .await
            .expect("reclassify");
        for (scan, stored) in second.iter().zip(&stored) {
            assert_eq!(scan.id, Some(stored.id()));
            assert_eq!(&scan.relative_path, stored.relative_path());
        }
        let diff = compute_diff(second, &stored);
        assert_eq!(diff.pending, 2);
        assert_eq!(diff.added, 0);
        assert!(diff.deleted.is_empty());
    }

    #[tokio::test]
    async fn unknown_mtime_uses_content_hash_and_reports_indexed_snapshot_bytes() {
        let directory = tempdir().expect("temporary directory");
        let path = directory.path().join("file.txt");
        std::fs::write(&path, "alpha").expect("source");
        let workspace = workspace(directory.path());
        let scanner = UnknownModifiedScanner(NativeScanner::default());
        let storage = MemoryStorage::default();
        let model = Arc::new(ConcurrentModel::new());
        let context = IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        };
        index_workspace(&context).await.expect("initial index");
        let calls = model.calls.load(Ordering::Acquire);
        let unchanged = index_workspace(&context).await.expect("same bytes");
        assert_eq!(unchanged.files_unchanged, 1);
        assert_eq!(model.calls.load(Ordering::Acquire), calls);

        std::fs::write(&path, "bravo").expect("same size, different bytes");
        let status = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
            .await
            .expect("status");
        assert_eq!(status.files_modified, 1);
        assert_eq!(status.indexed_size_bytes, 5);
        let changed = index_workspace(&context).await.expect("changed bytes");
        assert_eq!(changed.files_modified, 1);
        assert!(model.calls.load(Ordering::Acquire) > calls);
        let files = storage.list_files().expect("stored files");
        assert_eq!(files[0].snapshot().modified_epoch_ms, None);
        assert_eq!(files[0].snapshot().size_bytes, 5);
        assert_eq!(files[0].snapshot().content_hash, Some(sha256(b"bravo")));
        assert!(files[0].index_status().is_indexed());

        storage
            .mark_file_failed(&files[0], "test failure")
            .expect("failed state");
        let status = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
            .await
            .expect("failed status");
        assert_eq!(status.files_failed, 1);
        assert_eq!(status.indexed_size_bytes, 0);
        assert_eq!(status.entities_indexed, 0);
    }

    #[tokio::test]
    async fn fresh_build_bulk_commits_multiple_files_together() {
        let directory = tempdir().expect("temporary directory");
        for name in ["a.txt", "b.txt"] {
            std::fs::write(directory.path().join(name), format!("source {name}"))
                .expect("fixture file");
        }
        let workspace = workspace(directory.path());
        let scanner = NativeScanner::default();
        let storage = MemoryStorage {
            bulk_ingestion: AtomicBool::new(true),
            ..MemoryStorage::default()
        };
        let model = Arc::new(ConcurrentModel::new());
        let context = IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: Some(2),
            on_progress: None,
            signal: None,
            changes: &[],
        };

        let result = index_workspace(&context).await.expect("fresh build");

        assert_eq!(result.files_added, 2);
        assert_eq!(storage.list_files().expect("files").len(), 2);
        // Batch membership is the contract; intra-batch order follows
        // embedding completion order, which is intentionally concurrent.
        let mut batches = storage.bulk_batches.lock().expect("bulk batches").clone();
        for batch in &mut batches {
            batch.sort_by_key(|file_id| file_id.get());
        }
        assert_eq!(batches, [vec![FileId::new(0), FileId::new(1)]]);
    }

    #[tokio::test]
    async fn indexes_incrementally_reuses_unchanged_files_and_honors_concurrency() {
        let directory = tempdir().expect("temporary directory");
        for index in 0..4 {
            std::fs::write(
                directory.path().join(format!("file-{index}.txt")),
                format!("content {index}"),
            )
            .expect("fixture file");
        }
        let workspace = workspace(directory.path());
        let scanner = NativeScanner::default();
        let storage = Arc::new(MemoryStorage::default());
        let model = Arc::new(ConcurrentModel::new());
        let progress = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&progress);
        let captured_storage = Arc::clone(&storage);
        let reporter = IndexProgressReporter::new(move |value| {
            crate::utils::lock_mutex(&captured)
                .push((value, captured_storage.finalized.load(Ordering::Acquire)));
        });
        let context = IndexingContext {
            workspace: &workspace,
            storage: storage.as_ref(),
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: Some(2),
            on_progress: Some(reporter),
            signal: None,
            changes: &[],
        };

        let first = index_workspace(&context).await.expect("initial index");
        assert_eq!(first.files_added, 4);
        assert_eq!(first.entities_created, 4);
        assert_eq!(storage.list_files().expect("stored files").len(), 4);
        assert_eq!(model.maximum_active.load(Ordering::Acquire), 2);
        assert_eq!(
            crate::utils::lock_mutex(&progress)
                .iter()
                .filter(|(item, _)| matches!(
                    item.phase,
                    IndexProgressPhase::Finalizing | IndexProgressPhase::Done
                ))
                .map(|(item, finalized)| (item.phase, *finalized))
                .collect::<Vec<_>>(),
            [
                (IndexProgressPhase::Finalizing, 0),
                (IndexProgressPhase::Done, 1)
            ]
        );

        let calls = model.calls.load(Ordering::Acquire);
        let prepare_calls = model.prepare_calls.load(Ordering::Acquire);
        let second = index_workspace(&context).await.expect("unchanged index");
        assert_eq!(second.files_unchanged, 4);
        assert_eq!(second.entities_created, 0);
        assert_eq!(model.calls.load(Ordering::Acquire), calls);
        assert_eq!(model.prepare_calls.load(Ordering::Acquire), prepare_calls);

        std::fs::write(directory.path().join("file-0.txt"), "changed and longer")
            .expect("modified file");
        let third = index_workspace(&context).await.expect("modified index");
        assert_eq!(third.files_modified, 1);
        assert_eq!(third.files_unchanged, 3);

        std::fs::remove_file(directory.path().join("file-3.txt")).expect("deleted file");
        let fourth = index_workspace(&context).await.expect("deleted index");
        assert_eq!(fourth.files_deleted, 1);
        assert_eq!(storage.list_files().expect("stored files").len(), 3);
        assert_eq!(storage.finalized.load(Ordering::Acquire), 4);
    }

    #[tokio::test]
    async fn changed_paths_limit_diff_and_storage_mutation_scope() {
        let directory = tempdir().expect("temporary directory");
        let root = directory.path().canonicalize().expect("source root");
        let first_path = root.join("first.txt");
        let second_path = root.join("second.txt");
        std::fs::write(&first_path, "first").expect("first fixture");
        std::fs::write(&second_path, "second").expect("second fixture");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let model = Arc::new(ConcurrentModel::new());
        index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: Some(2),
            on_progress: None,
            signal: None,
            changes: &[],
        })
        .await
        .expect("initial index");

        std::fs::write(&first_path, "first changed").expect("first modified");
        std::fs::write(&second_path, "second changed").expect("second modified");
        let changes = [WorkspaceChange::Upsert(first_path.clone())];
        let result = index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: Some(2),
            on_progress: None,
            signal: None,
            changes: &changes,
        })
        .await
        .expect("narrow index");

        let requests = crate::utils::lock_mutex(&scanner
            .requests);
        assert!(requests[0].scope_paths.is_empty());
        assert_eq!(
            requests[1].scope_paths.as_slice(),
            std::slice::from_ref(&first_path)
        );
        assert_eq!(result.files_scanned, 1);
        assert_eq!(result.files_modified, 1);
        let stored = storage.list_files().expect("stored files");
        let untouched = stored
            .iter()
            .find(|file| file.relative_path().as_path() == Path::new("second.txt"))
            .expect("second stored file");
        let changed_hash = sha256(b"second changed");
        assert_ne!(untouched.snapshot().content_hash, Some(changed_hash));
    }

    #[tokio::test]
    async fn scoped_index_repairs_unfinished_files_and_completes_deletions() {
        let directory = tempdir().expect("temporary directory");
        let root = directory.path().canonicalize().expect("source root");
        for name in [
            "requested",
            "repair",
            "missing",
            "excluded",
            "deleting",
            "failed",
        ] {
            std::fs::write(root.join(format!("{name}.txt")), name).expect("fixture file");
        }
        let mut workspace = workspace(&root);
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let model = Arc::new(ConcurrentModel::new());
        index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        })
        .await
        .expect("initial index");

        let repair_id = {
            let mut files = storage.files.lock().expect("stored files");
            for file in files.iter_mut() {
                let status = match file
                    .relative_path()
                    .file_stem()
                    .and_then(|name| name.to_str())
                {
                    Some("repair" | "missing" | "excluded") => FileIndexStatus::NotIndexed,
                    Some("deleting") => FileIndexStatus::Deleting,
                    Some("failed") => FileIndexStatus::Failed {
                        error: "previous failure".to_owned(),
                    },
                    _ => file.index_status().clone(),
                };
                file.set_index_status(status).expect("file status");
            }
            files
                .iter()
                .find(|file| file.relative_path().as_path() == Path::new("repair.txt"))
                .expect("repair file")
                .id()
        };
        std::fs::remove_file(root.join("missing.txt")).expect("remove source");
        std::fs::write(root.join("requested.txt"), "requested changed").expect("change source");
        let mut globs = workspace.scan().globs().to_vec();
        globs.push("!excluded.txt".into());
        workspace = with_scan_rules(
            &workspace,
            &crate::api::index::options::ScanRulesUpdate {
                globs: Some(globs),
                ..Default::default()
            },
        );
        let changes = [WorkspaceChange::Upsert(PathBuf::from("requested.txt"))];
        let result = index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &changes,
        })
        .await
        .expect("repair during scoped update");
        assert_eq!(result.files_deleted, 3);
        assert_eq!(result.files_pending, 1);
        assert_eq!(result.files_failed, 0);
        assert_eq!(result.files_modified, 1);
        let files = storage.list_files().expect("stored files");
        assert_eq!(files.len(), 3);
        let repaired = files
            .iter()
            .find(|file| file.id() == repair_id)
            .expect("identity retained");
        assert!(repaired.index_status().is_indexed());
        assert!(
            files
                .iter()
                .any(|file| matches!(file.index_status(), FileIndexStatus::Failed { .. }))
        );
        assert!(
            root.join("deleting.txt").exists(),
            "delete intent must win over source existence"
        );
        let requests = scanner.requests.lock().expect("scan requests");
        assert_eq!(requests.len(), 2);
        let scope = &requests[1].scope_paths;
        assert!(scope.contains(&root.join("repair.txt")));
        assert!(!scope.contains(&root.join("failed.txt")));
    }

    #[test]
    fn changed_paths_share_the_workspace_base_and_reject_outside_paths() {
        let directory = tempdir().expect("temporary directory");
        let root = directory.path().join("workspace");
        let absolute = root.join("nested/source.rs");
        let scope = ChangeScope::from_changes(
            &root,
            &[
                WorkspaceChange::Upsert(PathBuf::from("nested/source.rs")),
                WorkspaceChange::Upsert(absolute.clone()),
            ],
        )
        .expect("workspace-relative change scope");
        assert_eq!(scope.scan_paths(), std::slice::from_ref(&absolute));
        assert!(scope.contains(&absolute));
        assert!(!scope.contains(&root.join("source.rs")));

        for path in [
            PathBuf::from("../outside.rs"),
            directory.path().join("outside.rs"),
            root.join("../outside.rs"),
        ] {
            assert!(ChangeScope::from_changes(&root, &[WorkspaceChange::Upsert(path)]).is_err());
        }
    }

    #[tokio::test]
    async fn indexes_catalog_sources_and_shebang_scripts_only() {
        let directory = tempdir().expect("temporary directory");
        std::fs::write(directory.path().join("readable"), "ordinary text 中文 😀").expect("text");
        std::fs::write(directory.path().join("known.txt"), "ordinary text 中文 😀")
            .expect("catalog text");
        std::fs::write(directory.path().join("script"), "#!/bin/sh\necho hello\n")
            .expect("shebang script");
        let mut utf16 = vec![0xff, 0xfe];
        utf16.extend("UTF-16 文本 😀".encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(directory.path().join("encoded"), utf16).expect("UTF-16");
        std::fs::write(
            directory.path().join("database"),
            b"SQLite format 3\0payload",
        )
        .expect("database");
        std::fs::write(directory.path().join("unrecognized"), [0, 1, 2, 3]).expect("binary");
        std::fs::write(
            directory.path().join("document.pdf"),
            b"%PDF-1.7\nASCII-only syntax",
        )
        .expect("PDF");
        let workspace = workspace(directory.path());
        let scanner = NativeScanner::default();
        let storage = MemoryStorage::default();
        let model = Arc::new(ConcurrentModel::new());
        let result = index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: Some(1),
            on_progress: None,
            signal: None,
            changes: &[],
        })
        .await
        .expect("index supported sources");
        assert_eq!(result.files_added, 2);
        let files = storage.list_files().expect("files");
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|file| file.index_status().is_indexed()));
        assert_eq!(storage.identities.lock().expect("catalog").len(), 2);
        assert_eq!(result.skipped.len(), 5);
    }

    #[tokio::test]
    async fn classification_errors_stay_with_files_and_missing_timestamps_are_not_cached() {
        let directory = tempdir().expect("temporary directory");
        let path = directory.path().join("fixture");
        std::fs::write(&path, "#!/bin/sh\necho hello\n").expect("fixture");
        let workspace = workspace(directory.path());
        let discovered = DiscoveredFile {
            root: workspace.source_root().to_path_buf(),
            relative_path: PathBuf::from("fixture"),
            size_bytes: 21,
            modified_epoch_ms: None,
            source_fingerprint: "metadata-v1:21:unknown".to_owned(),
        };
        let control = TaskControl::default();
        let (first, _) = classify_files(&workspace, vec![discovered.clone()], &[], &control)
            .await
            .expect("classify");
        let mut scan = first.into_iter().next().expect("scanned file");
        scan.id = Some(FileId::new(1));
        let mut stored = scan.to_record().expect("registered source");
        stored
            .set_snapshot(FileSnapshot {
                content_hash: Some(crate::utils::sha256(b"previous hash")),
                ..stored.snapshot().clone()
            })
            .expect("file snapshot");
        stored
            .set_index_status(FileIndexStatus::Indexed {
                indexed_epoch_ms: 1,
                entity_count: 1,
            })
            .expect("file status");
        let (second, _) = classify_files(
            &workspace,
            vec![discovered.clone()],
            &[stored.clone()],
            &control,
        )
        .await
        .expect("reclassify");
        assert_eq!(
            second[0].formats.as_deref(),
            Some([FileFormat::Shell].as_slice())
        );
        assert_eq!(compute_diff(second, &[stored]).modified, 1);
        std::fs::remove_file(path).expect("remove source during scan");
        let (missing, _) = classify_files(&workspace, vec![discovered], &[], &control)
            .await
            .expect("per-file failure");
        assert_eq!(missing.len(), 1);
        assert_eq!(
            missing[0].detection_error.as_ref().expect("error").code(),
            EngineError::NOT_FOUND
        );
        control.cancellation.cancel();
        assert!(
            classify_files(&workspace, Vec::new(), &[], &control)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn unchanged_files_skip_detection_but_pending_files_are_reclassified() {
        let directory = tempdir().expect("temporary directory");
        let workspace = workspace(directory.path());
        let discovered = DiscoveredFile {
            root: workspace.source_root().to_path_buf(),
            relative_path: PathBuf::from("no-extension"),
            size_bytes: 4,
            modified_epoch_ms: Some(1),
            source_fingerprint: String::new(),
        };
        let mut stored = FileRecord::new(
            FileId::new(1),
            SourcePath::new("no-extension").expect("path"),
            FileSnapshot {
                size_bytes: 4,
                modified_epoch_ms: Some(1),
                content_hash: Some(crate::utils::sha256(b"existing hash")),
            },
            FileIndexStatus::Indexed {
                indexed_epoch_ms: 1,
                entity_count: 1,
            },
        )
        .expect("file record");
        let control = TaskControl::default();
        // No source exists: a format probe would fail. Discovery and the saved
        // snapshot are sufficient to retain a successful unchanged index.
        let (scanned, skipped) = classify_files(
            &workspace,
            vec![discovered.clone()],
            std::slice::from_ref(&stored),
            &control,
        )
        .await
        .expect("unchanged classification");
        assert!(skipped.is_empty());
        assert!(scanned[0].detection_error.is_none());
        assert_eq!(
            compute_diff(scanned, std::slice::from_ref(&stored)).unchanged,
            1
        );

        for status in [
            FileIndexStatus::NotIndexed,
            FileIndexStatus::Failed {
                error: "previous failure".to_owned(),
            },
        ] {
            stored.set_index_status(status).expect("file status");
            let (pending, _) = classify_files(
                &workspace,
                vec![discovered.clone()],
                std::slice::from_ref(&stored),
                &control,
            )
            .await
            .expect("pending classification");
            assert_eq!(
                pending[0]
                    .detection_error
                    .as_ref()
                    .expect("source must be read")
                    .code(),
                EngineError::NOT_FOUND
            );
            assert_eq!(
                compute_diff(pending, std::slice::from_ref(&stored)).pending,
                1
            );
        }
    }

    #[tokio::test]
    async fn tighter_size_limits_recheck_unchanged_files() {
        let directory = tempdir().expect("temporary directory");
        std::fs::write(directory.path().join("large.rs"), "fn main() {}\n")
            .expect("source for format validation");
        let mut workspace = workspace(directory.path());
        workspace = with_scan_rules(
            &workspace,
            &crate::api::index::options::ScanRulesUpdate {
                max_file_size_bytes: Some(Some(3 * MIN_DEFAULT_FILE_SIZE_BYTES)),
                ..Default::default()
            },
        );
        let discovered = DiscoveredFile {
            root: workspace.source_root().to_path_buf(),
            relative_path: PathBuf::from("large.rs"),
            size_bytes: 2 * MIN_DEFAULT_FILE_SIZE_BYTES,
            modified_epoch_ms: Some(1),
            source_fingerprint: String::new(),
        };
        let stored = FileRecord::new(
            FileId::new(1),
            SourcePath::new("large.rs").expect("path"),
            FileSnapshot {
                size_bytes: discovered.size_bytes,
                modified_epoch_ms: discovered.modified_epoch_ms,
                content_hash: Some(crate::utils::sha256(b"existing hash")),
            },
            FileIndexStatus::Indexed {
                indexed_epoch_ms: 1,
                entity_count: 1,
            },
        )
        .expect("file record");
        let control = TaskControl::default();
        let (scanned, _) = classify_files(
            &workspace,
            vec![discovered.clone()],
            std::slice::from_ref(&stored),
            &control,
        )
        .await
        .expect("explicit limit");
        assert_eq!(
            compute_diff(scanned, std::slice::from_ref(&stored)).unchanged,
            1
        );

        for maximum in [None, Some(0)] {
            workspace = with_scan_rules(
                &workspace,
                &crate::api::index::options::ScanRulesUpdate {
                    max_file_size_bytes: Some(maximum),
                    ..Default::default()
                },
            );
            let (scanned, skipped) = classify_files(
                &workspace,
                vec![discovered.clone()],
                std::slice::from_ref(&stored),
                &control,
            )
            .await
            .expect("tighter size limit");
            assert!(scanned.is_empty());
            assert_eq!(skipped[0].reason, SkippedFileReason::TooLarge);
            assert_eq!(
                skipped[0].limit_bytes,
                Some(maximum.unwrap_or(MIN_DEFAULT_FILE_SIZE_BYTES))
            );
            assert_eq!(
                compute_diff(scanned, std::slice::from_ref(&stored)).deleted,
                std::slice::from_ref(&stored)
            );
        }
    }

    #[tokio::test]
    async fn large_unchanged_extensionless_text_is_skipped_after_classification() {
        let directory = tempdir().expect("temporary directory");
        let workspace = workspace(directory.path());
        let size = MIN_DEFAULT_FILE_SIZE_BYTES + 1;
        std::fs::write(
            directory.path().join("notes"),
            vec![b'x'; usize::try_from(size).expect("test size")],
        )
        .expect("extensionless text");
        let discovered = DiscoveredFile {
            root: workspace.source_root().to_path_buf(),
            relative_path: PathBuf::from("notes"),
            size_bytes: size,
            modified_epoch_ms: Some(1),
            source_fingerprint: String::new(),
        };
        let stored = FileRecord::new(
            FileId::new(1),
            SourcePath::new("notes").expect("path"),
            FileSnapshot {
                size_bytes: size,
                modified_epoch_ms: Some(1),
                content_hash: Some(crate::utils::sha256(b"existing hash")),
            },
            FileIndexStatus::Indexed {
                indexed_epoch_ms: 1,
                entity_count: 1,
            },
        )
        .expect("file record");
        let (scanned, skipped) = classify_files(
            &workspace,
            vec![discovered],
            std::slice::from_ref(&stored),
            &TaskControl::default(),
        )
        .await
        .expect("text classification");
        assert!(scanned.is_empty());
        assert_eq!(skipped[0].reason, SkippedFileReason::Unsupported);
        assert_eq!(compute_diff(scanned, &[stored]).deleted.len(), 1);
    }

    #[test]
    fn keeps_host_errors_outside_the_engine_api_boundary() {
        let origin_line = line!() + 1;
        let error = map_host_error(HostError::cancelled("native host operation was cancelled"));
        assert_eq!(error.code(), EngineError::CANCELLED);
        assert!(
            error
                .origin()
                .file
                .ends_with("src/pipelines/indexing/pipeline.rs")
        );
        assert_eq!(error.origin().line, origin_line);
        let invalid = map_host_error(HostError::invalid_argument("bad root"));
        assert_eq!(invalid.code(), EngineError::INVALID_ARGUMENT);
    }
}
