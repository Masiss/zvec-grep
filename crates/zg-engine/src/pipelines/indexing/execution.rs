//! Shared execution contracts for an indexing pass.
//!
//! Coordinates the application driver, pass coordinator, preparation and
//! commit workers without letting any worker depend on the coordinator.

use std::{path::PathBuf, sync::Arc, time::Duration};

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;
use zg_host_native::WorkspaceScannerPort;

use crate::{
    api::index::{
        options::WorkspaceChange,
        progress::{
            IndexEmbeddingProgress, IndexProgress, IndexProgressPhase, IndexProgressReporter,
        },
        result::{CounterEntry, SkippedFile, TimingEntry},
    },
    domain::{
        Content, Workspace,
        model::{EmbeddingModelInfo, EmbeddingResult},
    },
    models::{
        EmbeddingConcurrencyDefaults, EmbeddingOptions, EmbeddingPrepareOptions, ModelError,
        ModelRuntimeLease,
    },
};

use super::{model_progress, storage::IndexStorage};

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

#[derive(Clone, Copy)]
pub(super) struct ProgressBase {
    pub(super) files_succeeded: usize,
    pub(super) files_total: usize,
}

#[derive(Default)]
pub(super) struct IndexWriteStats {
    pub(super) files_indexed: usize,
    pub(super) files_failed: usize,
    pub(super) skipped_files: Vec<SkippedFile>,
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
    pub(super) embedding_requests: usize,
    pub(super) embedding_unique_inputs: usize,
    pub(super) embedding_cross_file_duplicates: usize,
}

/// Timing, last-observed value, and explicit high-water metric channels.
///
/// `timings` are durations (microseconds) with an optional event count and are
/// summed across passes. `counters` retain last-observed values; `peak_counters`
/// retain maxima for metrics whose names explicitly say `peak`. Keeping these
/// semantics separate avoids per-name aggregation conventions.
#[derive(Default)]
pub(crate) struct Metrics {
    pub(crate) timings: Vec<TimingEntry>,
    pub(crate) counters: Vec<CounterEntry>,
    pub(crate) peak_counters: Vec<CounterEntry>,
}

impl Metrics {
    pub(crate) fn record(&mut self, name: &str, duration: Duration, count: usize) {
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
    pub(crate) fn merge(&mut self, other: Metrics) {
        for entry in other.timings {
            if let Some(current) = self.timings.iter_mut().find(|item| item.name == entry.name) {
                current.duration_micros = current
                    .duration_micros
                    .saturating_add(entry.duration_micros);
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
        for counter in other.peak_counters {
            if let Some(current) = self
                .peak_counters
                .iter_mut()
                .find(|item| item.name == counter.name)
            {
                current.value = current.value.max(counter.value);
            } else {
                self.peak_counters.push(counter);
            }
        }
    }

    /// Records a high-water value across this accumulator and any later merges.
    pub(crate) fn measure_peak(&mut self, name: &str, value: u64) {
        if let Some(entry) = self
            .peak_counters
            .iter_mut()
            .find(|entry| entry.name == name)
        {
            entry.value = entry.value.max(value);
        } else {
            self.peak_counters.push(CounterEntry {
                name: name.to_owned(),
                value,
            });
        }
    }

    pub(crate) fn into_profile(self) -> (Vec<TimingEntry>, Vec<CounterEntry>) {
        let mut counters = self.counters;
        counters.extend(self.peak_counters);
        (self.timings, counters)
    }

    /// Records a value, not a duration. Later reports for the same name replace
    /// the earlier one so the result carries the last observed value.
    pub(crate) fn measure(&mut self, name: &str, value: u64) {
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
mod metrics_tests {
    use super::Metrics;

    #[test]
    fn peak_counters_keep_the_maximum_across_merges() {
        let mut first = Metrics::default();
        first.measure("last_value", 10);
        first.measure_peak("peak_value", 100);

        let mut second = Metrics::default();
        second.measure("last_value", 20);
        second.measure_peak("peak_value", 40);
        second.measure_peak("other_peak", 60);
        first.merge(second);

        let (_, counters) = first.into_profile();
        let value = |name: &str| {
            counters
                .iter()
                .find(|counter| counter.name == name)
                .map(|counter| counter.value)
        };
        assert_eq!(value("last_value"), Some(20));
        assert_eq!(value("peak_value"), Some(100));
        assert_eq!(value("other_peak"), Some(60));
    }
}

pub(super) fn report_indexing(
    context: &IndexingContext<'_>,
    stats: &IndexWriteStats,
    pending_count: usize,
    progress_base: Option<ProgressBase>,
    detail: Option<String>,
    embedding: Option<IndexEmbeddingProgress>,
) {
    report(
        context,
        IndexProgress {
            phase: IndexProgressPhase::Indexing,
            files_total: Some(progress_base.map_or(pending_count, |base| base.files_total)),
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
