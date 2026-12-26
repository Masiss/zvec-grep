//! CommitSink operations (extracted from commit_sink.rs).

use super::*;

impl CommitSink {
    pub(in crate::pipelines::indexing) fn new(
        mode: CommitMode,
        storage_arc: Option<Arc<dyn IndexStorage>>,
    ) -> Self {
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

    pub(in crate::pipelines::indexing) fn is_streaming(&self) -> bool {
        self.mode == CommitMode::Streaming
    }

    /// Hands one finished commit to the chosen path.
    ///
    /// A replacing sink writes it now and returns the detail to report; a
    /// streaming sink queues it and returns `None`, because its detail arrives
    /// with the batch that flushes it.
    pub(in crate::pipelines::indexing) async fn submit(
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
    pub(in crate::pipelines::indexing) async fn flush(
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
        // These immutable totals were computed once at admission and are the
        // exact accounting values carried into the in-flight batch. Do not
        // walk every entity and fragment payload again just to reconstruct
        // rows/bytes at flush time.
        let files = std::mem::take(&mut self.queue_files);
        let rows = std::mem::take(&mut self.queue_rows);
        let bytes = std::mem::take(&mut self.queue_bytes);
        let commits = std::mem::take(&mut self.queue);
        debug_assert_eq!(files, commits.len());
        debug_assert_eq!(
            rows,
            commits.iter().map(pending_commit_row_count).sum::<usize>()
        );
        debug_assert_eq!(
            bytes,
            commits
                .iter()
                .map(pending_commit_payload_bytes)
                .sum::<usize>()
        );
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
                tokio::task::spawn_blocking(move || commit_bulk_files(&*storage_arc, commits));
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
    pub(in crate::pipelines::indexing) async fn settle_all_inflight(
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
    pub(in crate::pipelines::indexing) async fn settle_inflight(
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
    pub(super) fn apply_flush_outcome(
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
        metrics.measure_peak(
            "index_budget_resident_pre_drain_peak_bytes",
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
                diff.pending_count(),
                progress_base,
                Some(outcome.detail),
                None,
            );
        }
        Ok(())
    }
}
