//! Synchronous read-to-prepare visitor used by the production indexing path.

use super::super::prepare::{
    CandidateFileState, PreparedCandidate, prepare_candidate_cpu, prepare_candidate_file,
};
use crate::{
    EngineError,
    domain::{ContentKind, FileRecord, SourcePath},
    pipelines::indexing::{
        execution::{IndexEmbeddingRuntime, Metrics},
        planning::IndexCandidate,
        scan::{map_host_error, validate_source_parts},
        storage::IndexStorage,
    },
};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Instant,
};
use tokio::sync::{mpsc, oneshot};
use zg_host_native::{DiscoveredFile, HostError};
use zg_host_native::{SourceBatchVisitor, SourceReadView};

pub(super) struct PrepareOutcomeEvent {
    pub(super) candidate_path: SourcePath,
    pub(super) error_record: Result<FileRecord, EngineError>,
    pub(super) prepared: Result<PreparedCandidate, EngineError>,
    pub(super) metrics: Metrics,
    pub(super) acknowledged: oneshot::Sender<()>,
}

pub(super) struct PrepareWindowVisitor {
    candidates: VecDeque<IndexCandidate>,
    storage: Arc<dyn IndexStorage>,
    embedding_models: Arc<[Arc<dyn IndexEmbeddingRuntime>]>,
    routes: Arc<HashMap<ContentKind, String>>,
    outcomes: mpsc::Sender<PrepareOutcomeEvent>,
}

impl PrepareWindowVisitor {
    pub(super) fn new(
        candidates: Vec<IndexCandidate>,
        storage: Arc<dyn IndexStorage>,
        embedding_models: Arc<[Arc<dyn IndexEmbeddingRuntime>]>,
        routes: Arc<HashMap<ContentKind, String>>,
        outcomes: mpsc::Sender<PrepareOutcomeEvent>,
    ) -> Self {
        Self {
            candidates: candidates.into(),
            storage,
            embedding_models,
            routes,
            outcomes,
        }
    }

    fn take_candidate(&mut self, requested: &DiscoveredFile) -> Result<IndexCandidate, HostError> {
        let candidate = self.candidates.pop_front().ok_or_else(|| {
            HostError::internal("scanner visited more files than the prepare window requested")
        })?;
        if candidate.scanned.discovered != *requested {
            return Err(HostError::internal(
                "scanner visit order did not match the prepare window",
            ));
        }
        Ok(candidate)
    }

    fn emit(
        &self,
        candidate: &IndexCandidate,
        error_record: Result<FileRecord, EngineError>,
        prepared: Result<PreparedCandidate, EngineError>,
        metrics: Metrics,
    ) -> Result<(), HostError> {
        let (acknowledged, wait_for_acknowledgement) = oneshot::channel();
        self.outcomes
            .blocking_send(PrepareOutcomeEvent {
                candidate_path: candidate.scanned.relative_path.clone(),
                error_record,
                prepared,
                metrics,
                acknowledged,
            })
            .map_err(|_| HostError::cancelled("prepare outcome receiver was dropped"))?;
        wait_for_acknowledgement
            .blocking_recv()
            .map_err(|_| HostError::cancelled("prepare outcome was not acknowledged"))
    }

    fn prepare(
        &self,
        candidate: &mut IndexCandidate,
        requested: &DiscoveredFile,
        source: &mut SourceReadView<'_>,
        metrics: &mut Metrics,
    ) -> Result<PreparedCandidate, EngineError> {
        validate_source_parts(
            requested,
            source.root,
            source.relative_path,
            source.source_fingerprint,
            source.bytes.len(),
        )?;
        if let Some(error) = candidate.scanned.detection_error.take() {
            return Err(error);
        }
        match prepare_candidate_file(candidate, source.bytes)? {
            CandidateFileState::Unchanged(file) => Ok(PreparedCandidate::Unchanged(file)),
            CandidateFileState::Changed(file) => prepare_candidate_cpu(
                candidate,
                file,
                source.bytes,
                &self.embedding_models,
                &self.routes,
                &*self.storage,
                metrics,
            ),
        }
    }
}

impl SourceBatchVisitor for PrepareWindowVisitor {
    fn visit_source(
        &mut self,
        requested: &DiscoveredFile,
        mut source: SourceReadView<'_>,
    ) -> Result<(), HostError> {
        let mut candidate = self.take_candidate(requested)?;
        let error_record = candidate.scanned.to_record();
        let mut metrics = Metrics::default();
        metrics.record("index_prepare_read_source", source.read_elapsed, 1);
        let prepare_started = Instant::now();
        let prepared = self.prepare(&mut candidate, requested, &mut source, &mut metrics);
        let elapsed = source
            .read_elapsed
            .saturating_add(prepare_started.elapsed());
        metrics.record("index_prepare", elapsed, 1);
        source.clear_reusable_buffer();
        self.emit(&candidate, error_record, prepared, metrics)
    }

    fn visit_error(
        &mut self,
        requested: &DiscoveredFile,
        error: HostError,
        read_elapsed: std::time::Duration,
    ) -> Result<(), HostError> {
        let candidate = self.take_candidate(requested)?;
        let error_record = candidate.scanned.to_record();
        let mut metrics = Metrics::default();
        metrics.record("index_prepare_read_source", read_elapsed, 1);
        metrics.record("index_prepare", read_elapsed, 1);
        self.emit(
            &candidate,
            error_record,
            Err(map_host_error(error)),
            metrics,
        )
    }

    fn finish(&mut self) -> Result<(), HostError> {
        if self.candidates.is_empty() {
            Ok(())
        } else {
            Err(HostError::internal(format!(
                "scanner visited {} fewer files than requested",
                self.candidates.len()
            )))
        }
    }
}
