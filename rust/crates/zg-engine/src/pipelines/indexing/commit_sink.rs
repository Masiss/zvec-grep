//! Ordered commit queue for finished files: queue-local accounting,
//! in-flight background flushes, oldest-first completion, and drain.

use std::{
    path::{Component, Path},
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::json;

use super::budget::{Budget, QUEUED_COMMIT_BYTES, QUEUED_COMMIT_FILES, QUEUED_COMMIT_ROWS};
use super::pipeline::{
    content_payload_bytes, mark_file_failed, metadata_payload_bytes, report_indexing, DiffPlan,
    IndexWriteStats, IndexingContext, Metrics, PendingFileCommit, ProgressBase,
};
use super::resource_profile;
use super::storage::{FileCommit, IndexStorage};
use crate::{
    domain::Entity,
    storage::types::{BulkIngestFile, IndexedFragment, BULK_INGEST_NATIVE_ROW_LIMIT},
    EngineError,
};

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

pub(super) fn bulk_commit_native_row_count(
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
pub(super) enum CommitMode {
    /// A fresh build streams through the store's micro-batch writer.
    Streaming,
    /// An incremental run replaces one file at a time.
    Replacing,
}

impl CommitMode {
    pub(super) fn of(fresh_build: bool) -> Self {
        if fresh_build {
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

pub(super) struct CommitSink {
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
    pub(super) fn new(mode: CommitMode, storage_arc: Option<Arc<dyn IndexStorage>>) -> Self {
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
    pub(super) async fn submit(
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
        let resident_bound_reached =
            budget.queued_commit_bytes().saturating_add(bytes) > QUEUED_COMMIT_BYTES;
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
    pub(super) async fn flush(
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
            let handle =
                tokio::task::spawn_blocking(move || {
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
    pub(super) async fn settle_all_inflight(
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
            report_indexing(
                context,
                stats,
                diff,
                progress_base,
                Some(outcome.detail),
                None,
            );
        }
        Ok(())
    }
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

pub(super) fn commit_incremental_file(
    storage: &dyn IndexStorage,
    commit: &PendingFileCommit,
    stats: &mut IndexWriteStats,
) -> Result<String, EngineError> {
    if let Err(error) = storage.commit_one(FileCommit::Replace {
        file: &commit.file,
        entities: &commit.entities,
        entries: &commit.entries,
        graph: &commit.graph,
    }) {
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
    let results = storage.commit(vec![FileCommit::Bulk(inputs)])?;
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
