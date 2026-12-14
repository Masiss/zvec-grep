#[cfg(test)]
use async_trait::async_trait;

#[cfg(test)]
use crate::{
    domain::model::EmbeddingResult,
    models::{EmbeddingConcurrencyDefaults, EmbeddingOptions},
};

use std::{
    collections::{HashMap, VecDeque},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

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
                IndexEmbeddingProgress,
                IndexProgress, IndexProgressPhase, IndexProgressReporter,
            },
            result::{CounterEntry, SkippedFile, SkippedFileReason, TimingEntry},
        },
        
    },
    domain::{
        Content, ContentKind, Entity, EntityFragment, EntityMetadata, FileCategory,
        FileFormat, FileRecord, SourcePath, Workspace,
    },
    extraction::{
        SourceKind, source_kind, },
    file_selection::ScanPolicy,
    models::{
        EmbeddingPrepareOptions, ModelError,
        
    },
};

use super::budget::{Budget, PREPARED_FILE_BYTES, SOURCE_FILE_BYTES};
#[cfg(test)]
use crate::storage::types::BulkIngestFile;
use super::storage::{FileCommit, IndexStorage, PlanScope};
use super::commit_sink::{CommitMode, CommitSink};
#[cfg(test)]
use super::commit_sink::{bulk_commit_native_row_count, commit_incremental_file};
pub(super) use super::planning::{
    DiffPlan, IndexCandidate, ScannedFile, compute_diff, delete_stale_files,
    file_is_unchanged, resolve_scanned_identities,
};
pub(super) use super::prepare::*;
pub(crate) use super::entry::{
    IndexEmbeddingRuntime, IndexingContext, get_workspace_index_status,
    index_workspace_with_digest,
};
#[cfg(test)]
pub(crate) use super::entry::index_workspace;
pub(super) use super::entry::{IndexPassResult, IndexWriteStats, ProgressBase};
use super::embedding_control::{
    EmbeddingScheduler, resolve_index_batch_policy,
};

const MAX_SKIPPED_FILE_SAMPLES: usize = 20;
// All default file-size limits are at least this large.
const MIN_DEFAULT_FILE_SIZE_BYTES: u64 = 1024 * 1024;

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

pub(super) async fn run_index_pass(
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

/// Upper bound on files whose CPU preparation runs at once inside one
/// window. The byte window (budget source/prepared charges) is the primary
/// resident bound; this count additionally bounds simultaneous extraction
/// transients (syntax trees/arenas are a multiple of source size) and the
/// number of blocking-pool threads each holding a pooled parser. Four keeps
/// parse/extract overlapped with the already-parallel embedding/commit
/// stages without letting preparation dominate all cores.
const MAX_INFLIGHT_PREPARES: usize = 4;

/// Apply one candidate's prepare outcome exactly as the former sequential
/// driver did: snapshot-commit unchanged files, fold changed files into the
/// embedding/commit flow, mark skipped/failed files, and propagate
/// cancellation (and hard fold errors) out of the pass.
async fn handle_prepare_outcome(
    state: &mut RunState<'_, '_>,
    candidate_path: &SourcePath,
    error_record: Result<FileRecord, EngineError>,
    prepared: Result<PreparedCandidate, EngineError>,
    max_batch_size: usize,
) -> Result<(), EngineError> {
    let context = state.context;
    match prepared {
        Ok(PreparedCandidate::Unchanged(file)) => {
            context
                .storage
                .commit_one(FileCommit::Snapshot { file: &file })?;
            state.diff.resolve_modified_as_unchanged();
            Ok(())
        }
        Ok(PreparedCandidate::File(prepared)) => {
            // The fold step: no-embedding files submit and skip the drain;
            // oversize and accumulated files push, then hit the backpressure
            // point. Completion order does not matter here: embedding
            // batches already complete unordered and commits are per-file
            // independent (see `push_embedding`).
            if state.fold_prepared(*prepared, max_batch_size).await? {
                state.drain_one_if_full().await?;
            }
            Ok(())
        }
        Ok(PreparedCandidate::Skipped(file)) => {
            mark_file_skipped(context.storage, &file, "binary")?;
            state.stats.skipped_files.push(SkippedFile {
                path: file.relative_path().to_path_buf(),
                reason: SkippedFileReason::Binary,
                size_bytes: Some(file.snapshot().size_bytes),
                limit_bytes: None,
            });
            state.report(Some(format!("skipped {}", candidate_path.display())));
            Ok(())
        }
        Err(error) if error.code() == EngineError::CANCELLED => Err(error),
        Err(error) => {
            let file = error_record?;
            let reason = mark_file_failed(context.storage, &file, "prepare", &error)?;
            record_file_failed(&mut state.stats, &file, &reason);
            state.report(Some(format!("failed {}", candidate_path.display())));
            Ok(())
        }
    }
}

/// Sequential per-file preparation of one window: the pre-existing path,
/// used when the context has no owned storage handle (unit tests run the
/// CPU stage inline) and as the per-file-isolation fallback when a batched
/// host read fails (the host batch is all-or-nothing).
async fn process_window_sequential(
    state: &mut RunState<'_, '_>,
    control: &TaskControl,
    window: Vec<IndexCandidate>,
    routes: &Arc<HashMap<ContentKind, String>>,
    max_batch_size: usize,
) -> Result<(), EngineError> {
    for candidate in window {
        throw_if_cancelled(state.context.signal.as_ref())?;
        let candidate_path = candidate.scanned.relative_path.clone();
        let error_record = candidate.scanned.to_record();
        state.report(Some(format!("reading {}", candidate_path.display())));
        let prepare_started = Instant::now();
        let context = state.context;
        let prepared =
            prepare_candidate(context, control, candidate, routes, &mut *state.metrics).await;
        state
            .metrics
            .record("index_prepare", prepare_started.elapsed(), 1);
        throw_if_cancelled(state.context.signal.as_ref())?;
        handle_prepare_outcome(
            state,
            &candidate_path,
            error_record,
            prepared,
            max_batch_size,
        )
        .await?;
    }
    Ok(())
}

/// Prepare one budget window: batch-read its sources through a single host
/// `read_batch` call, then run CPU preparation for up to
/// `MAX_INFLIGHT_PREPARES` files concurrently on the blocking pool, folding
/// each outcome into the existing embed/commit flow as it completes.
///
/// RAM: the window was admitted under the existing budget before this call
/// (source bytes sum to at most `SOURCE_FILE_BYTES`, the same pacing window
/// as before), so all sources of the window resident at once add at most
/// that one window over the sequential path's single in-flight source.
/// Prepared payloads still enter through `fold_prepared`'s existing budget
/// charges, batching and queue bounds unchanged. No budget constant grows.
///
/// Cancellation is checked before dispatch and at each fold. In-flight CPU
/// prepares are not interruptible; on cancellation the remaining tasks are
/// awaited to completion and their results discarded, bounded by the
/// per-file source-size limit already enforced by the caller.
async fn process_prepare_window(
    state: &mut RunState<'_, '_>,
    control: &TaskControl,
    window: Vec<IndexCandidate>,
    max_batch_size: usize,
) -> Result<(), EngineError> {
    let routes = match &state.routes {
        Some(routes) => Arc::clone(routes),
        None => {
            let routes = Arc::new(embedding_routes(state.context)?);
            state.routes = Some(Arc::clone(&routes));
            routes
        }
    };
    // Without owned storage handles the CPU stage runs inline (unit tests);
    // keep the exact sequential path there.
    if state.context.commit_storage.is_none() {
        return process_window_sequential(state, control, window, &routes, max_batch_size).await;
    }
    throw_if_cancelled(state.context.signal.as_ref())?;
    if window.len() > 1 {
        state.report(Some(format!(
            "reading {} (+{} in window)",
            window[0].scanned.relative_path.display(),
            window.len() - 1
        )));
    }
    let files: Vec<DiscoveredFile> = window
        .iter()
        .map(|candidate| candidate.scanned.discovered.clone())
        .collect();
    let read_started = Instant::now();
    let sources = match read_sources_batch(state.context.scanner, control, &files).await {
        Ok(sources) => sources,
        Err(error) if error.code() == EngineError::CANCELLED => return Err(error),
        Err(_) => {
            // Host batch read is all-or-nothing; re-read per file so one bad
            // source fails only its own file, as before.
            return process_window_sequential(state, control, window, &routes, max_batch_size)
                .await;
        }
    };
    // One batch read elapsed for the window, charged once with the file
    // count: the host reads sequentially inside the batch, so this total is
    // comparable to the former sum of per-file read calls.
    state.metrics.record(
        "index_prepare_read_source",
        read_started.elapsed(),
        files.len(),
    );
    let mut by_key: HashMap<(PathBuf, PathBuf), HostSource> = HashMap::with_capacity(sources.len());
    for source in sources {
        by_key.insert((source.root.clone(), source.relative_path.clone()), source);
    }

    struct PendingPrepare {
        candidate: IndexCandidate,
        file: FileRecord,
        source_bytes: Vec<u8>,
        candidate_path: SourcePath,
        error_record: Result<FileRecord, EngineError>,
    }
    let mut pending: VecDeque<PendingPrepare> = VecDeque::new();
    for candidate in window {
        let candidate_path = candidate.scanned.relative_path.clone();
        let error_record = candidate.scanned.to_record();
        let discovered = &candidate.scanned.discovered;
        let key = (discovered.root.clone(), discovered.relative_path.clone());
        match by_key.remove(&key) {
            None => {
                state.metrics.record(
                    "index_prepare",
                    read_started.elapsed() / (files.len() as u32).max(1),
                    1,
                );
                handle_prepare_outcome(
                    state,
                    &candidate_path,
                    error_record,
                    Err(EngineError::internal(format!(
                        "native scanner returned no source for {}",
                        candidate_path.display()
                    ))),
                    max_batch_size,
                )
                .await?;
            }
            Some(source) => match validate_source_for(discovered, &source) {
                Err(error) => {
                    state.metrics.record(
                        "index_prepare",
                        read_started.elapsed() / (files.len() as u32).max(1),
                        1,
                    );
                    handle_prepare_outcome(
                        state,
                        &candidate_path,
                        error_record,
                        Err(error),
                        max_batch_size,
                    )
                    .await?;
                }
                Ok(()) => match prepare_candidate_file(&candidate, &source.bytes) {
                    Err(error) => {
                        state.metrics.record(
                            "index_prepare",
                            read_started.elapsed() / (files.len() as u32).max(1),
                            1,
                        );
                        handle_prepare_outcome(
                            state,
                            &candidate_path,
                            error_record,
                            Err(error),
                            max_batch_size,
                        )
                        .await?;
                    }
                    Ok(CandidateFileState::Unchanged(file)) => {
                        state.metrics.record(
                            "index_prepare",
                            read_started.elapsed() / (files.len() as u32).max(1),
                            1,
                        );
                        handle_prepare_outcome(
                            state,
                            &candidate_path,
                            error_record,
                            Ok(PreparedCandidate::Unchanged(file)),
                            max_batch_size,
                        )
                        .await?;
                    }
                    Ok(CandidateFileState::Changed(file)) => {
                        pending.push_back(PendingPrepare {
                            candidate,
                            file,
                            source_bytes: source.bytes,
                            candidate_path,
                            error_record,
                        });
                    }
                },
            },
        }
    }

    let storage_arc = Arc::clone(state.context.commit_storage.as_ref().expect("checked above"));
    let embedding_models = Arc::clone(&state.context.embedding_models);
    let mut running = FuturesUnordered::new();
    while !pending.is_empty() || !running.is_empty() {
        while running.len() < MAX_INFLIGHT_PREPARES {
            let Some(item) = pending.pop_front() else { break };
            if let Err(error) = throw_if_cancelled(state.context.signal.as_ref()) {
                while running.next().await.is_some() {}
                return Err(error);
            }
            let PendingPrepare {
                candidate,
                file,
                source_bytes,
                candidate_path,
                error_record,
            } = item;
            let started = Instant::now();
            let handle = spawn_prepare_candidate_cpu(
                Arc::clone(&storage_arc),
                Arc::clone(&embedding_models),
                Arc::clone(&routes),
                candidate,
                file,
                source_bytes,
            );
            running.push(async move {
                let joined = handle.await.map_err(|error| {
                    EngineError::internal(format!("prepare task failed to join: {error}"))
                });
                (candidate_path, error_record, joined, started)
            });
        }
        let Some((candidate_path, error_record, joined, started)) = running.next().await else {
            break;
        };
        let prepared = match joined {
            Ok((result, scratch)) => {
                state.metrics.merge(scratch);
                state
                    .metrics
                    .record("index_prepare", started.elapsed(), 1);
                result
            }
            Err(error) => Err(error),
        };
        if let Err(error) = throw_if_cancelled(state.context.signal.as_ref()) {
            while running.next().await.is_some() {}
            return Err(error);
        }
        handle_prepare_outcome(
            state,
            &candidate_path,
            error_record,
            prepared,
            max_batch_size,
        )
        .await?;
    }
    Ok(())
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
    let mut candidates = candidates.into_iter().peekable();
    while let Some(mut candidate) = candidates.next() {
        throw_if_cancelled(context.signal.as_ref())?;
        let candidate_source_bytes = candidate.scanned.discovered.size_bytes.max(1);
        if state.budget.source_file_exceeds(candidate_source_bytes) {
            return Err(EngineError::invalid_argument(format!(
                "source file exceeds the indexing pipeline's {} MiB per-file byte limit: {}",
                SOURCE_FILE_BYTES / (1024 * 1024),
                candidate.scanned.relative_path.display(),
            )));
        }
        // Detection failures never read or prepare; handle them singly with
        // the same prologue (drain/admit/report) as before.
        if candidate.scanned.detection_error.is_some() {
            state.drain_window_if_needed(candidate_source_bytes).await?;
            state.budget.admit_candidate(candidate_source_bytes);
            let candidate_path = candidate.scanned.relative_path.clone();
            let error_record = candidate.scanned.to_record();
            state.report(Some(format!("reading {}", candidate_path.display())));
            let prepare_started = Instant::now();
            let error = candidate
                .scanned
                .detection_error
                .take()
                .expect("detection error checked above");
            state
                .metrics
                .record("index_prepare", prepare_started.elapsed(), 1);
            throw_if_cancelled(context.signal.as_ref())?;
            handle_prepare_outcome(state, &candidate_path, error_record, Err(error), max_batch_size)
                .await?;
            continue;
        }
        // Admit a window under the existing budget: at most the source-byte
        // window (plus the first file after a drain), exactly the pacing the
        // sequential loop applied per candidate. A window that starts with
        // a drain holds one file, mirroring the per-candidate drain checks
        // that follow it in the sequential loop.
        let mut window = Vec::new();
        if state.budget.window_needs_drain(candidate_source_bytes) {
            state.drain_window_if_needed(candidate_source_bytes).await?;
            state.budget.admit_candidate(candidate_source_bytes);
            window.push(candidate);
        } else {
            state.budget.admit_candidate(candidate_source_bytes);
            window.push(candidate);
            while let Some(next) = candidates.peek() {
                if next.scanned.detection_error.is_some() {
                    break;
                }
                let next_bytes = next.scanned.discovered.size_bytes.max(1);
                if state.budget.source_file_exceeds(next_bytes)
                    || state.budget.window_needs_drain(next_bytes)
                {
                    break;
                }
                throw_if_cancelled(context.signal.as_ref())?;
                state.budget.admit_candidate(next_bytes);
                window.push(candidates.next().expect("peeked candidate"));
            }
        }
        process_prepare_window(state, control, window, max_batch_size).await?;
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

pub(super) mod helpers;
pub(crate) use helpers::*;

#[cfg(test)]
mod tests;
