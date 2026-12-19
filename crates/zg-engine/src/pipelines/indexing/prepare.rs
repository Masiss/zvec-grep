//! Per-file preparation and embedding for indexing: fragment preparation,
//! vector-reuse reconciliation, embedding batch planning and execution.
//! Extracted from `pipeline.rs`; the pass coordinator (`RunState`, candidate
//! loop) stays there.

use std::{
    borrow::Cow,
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use zg_host_native::TaskControl;

use crate::{
    EngineError,
    domain::{
        Content, ContentKind, Entity, EntityFragment, EntityId, EntityMetadata, FileGraphResult,
        FileId, FileIndexStatus, FileRecord, FileSnapshot, FragmentId, Range,
    },
    extraction::{
        ExtractedEntity, ExtractionProfile, SourceKind, TextSource, extract_for_indexing,
        source_kind, vector_content_for_fragment,
    },
    storage::types::IndexedFragment,
    utils::{DecodeFailure, collapse_whitespace, decode_index_text, sha256},
};

pub(super) use crate::extraction::slice_fragment_content;

use super::execution::{IndexEmbeddingRuntime, IndexWriteStats, IndexingContext, Metrics};
use super::input_budget::index_chunk_options;
use super::planning::{CandidateKind, IndexCandidate};
use super::scan::read_source;
use super::storage::{FileStatusMark, IndexStorage};

#[derive(Clone)]
/// One fragment of a prepared file. It deliberately does NOT own copies of
/// the fragment text: the owning `Entity` (by `entity_index`) retains the
/// content, and embedding/FTS strings are materialized transiently at the
/// embed and commit boundaries. Identifiers are likewise re-derived from
/// the entity at commit instead of being cloned per fragment.
pub(super) struct PreparedFragment {
    pub(super) model: Arc<str>,
    pub(super) entity_index: u32,
    pub(super) fragment_ordinal: u32,
    pub(super) embedding_fingerprint: String,
    /// A stored vector whose manifest fingerprint proves the same embedding
    /// input, model identity, and fragment ordinal.
    pub(super) reusable_vector: Option<Vec<f32>>,
    /// Set only when that verified vector came from this exact fragment key.
    pub(super) reusable_same_identity: bool,
}

/// Effective embedding input for one entity fragment (metadata-prefixed
/// exactly as the model saw it at fingerprint time).
pub(super) fn embedding_contents_for(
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
    pub(super) fn pending_embedding_count(&self) -> usize {
        self.fragments
            .iter()
            .filter(|fragment| fragment.reusable_vector.is_none())
            .count()
    }

    pub(super) fn entity_of(&self, fragment: &PreparedFragment) -> &Entity {
        &self.entities[fragment.entity_index as usize]
    }

    /// Materializes this fragment's effective embedding input from its
    /// owning entity. Transient: callers drop it after the embed call.
    pub(super) fn fragment_embedding_contents(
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

pub(super) struct PreparedFile {
    pub(super) file: FileRecord,
    pub(super) entities: Vec<Entity>,
    pub(super) fragments: Vec<PreparedFragment>,
    pub(super) graph: FileGraphResult,
    pub(super) reconcile: ReconcileStats,
    pub(super) prepared_payload_bytes: usize,
    /// Chunking bound the embedding inputs were fingerprinted with; the
    /// embed stage re-materializes identical inputs from entity content.
    pub(super) embedding_max_chars: Option<usize>,
}

pub(super) struct PendingFileCommit {
    pub(super) file: FileRecord,
    pub(super) entities: Vec<Entity>,
    pub(super) entries: Vec<IndexedFragment>,
    pub(super) graph: FileGraphResult,
    pub(super) reconcile: ReconcileStats,
    pub(super) public_entities: usize,
}

pub(super) enum PreparedCandidate {
    File(Box<PreparedFile>),
    Unchanged(FileRecord),
    /// Byte content that carries no text: skipped like the scanner's binary skips,
    /// so the rest of the pass publishes and the path is not retried as a failure.
    Skipped(FileRecord),
}

pub(super) fn prepare_file_commit(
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

pub(super) fn reconcile_prepared_fragments(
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

pub(super) enum CandidateFileState {
    Unchanged(FileRecord),
    Changed(FileRecord),
}

pub(super) fn prepare_candidate_file(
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
pub(super) fn embedding_routes(
    context: &IndexingContext<'_>,
) -> Result<HashMap<ContentKind, String>, EngineError> {
    let index =
        context.workspace.index().descriptor().ok_or_else(|| {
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

pub(super) fn model_for_kind<'a>(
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

pub(super) async fn prepare_candidate(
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
    let mut source_bytes = source.bytes;
    // CPU preparation runs on a blocking worker when the context carries
    // owned storage handles. The production window path uses a scanner-owned
    // blocking worker to chain each read directly into this CPU stage; this
    // single-file entry point remains for sequential callers and tests.
    if let Some(storage_arc) = &context.commit_storage {
        let (result, scratch) = spawn_prepare_candidate_cpu(
            Arc::clone(storage_arc),
            Arc::clone(&context.embedding_models),
            Arc::clone(routes),
            candidate,
            file,
            source_bytes,
        )
        .await
        .map_err(|error| EngineError::internal(format!("prepare task failed to join: {error}")))?;
        metrics.merge(scratch);
        return result;
    }
    prepare_candidate_cpu(
        &candidate,
        file,
        &mut source_bytes,
        &context.embedding_models,
        routes,
        context.storage,
        metrics,
    )
}

/// Spawn one file's CPU preparation on the blocking pool.
///
/// The candidate, file record and source bytes are owned by the task;
/// `routes` and `embedding_models` are shared read-only `Arc`s, and
/// `storage` is `Arc<dyn IndexStorage>` (`Send + Sync`). The CPU stage only
/// reads model metadata and reusable vectors; inference stays in the embedding
/// stage. Metrics are returned as per-task scratch for the driver to merge.
pub(super) fn spawn_prepare_candidate_cpu(
    storage: Arc<dyn IndexStorage>,
    embedding_models: Arc<[Arc<dyn IndexEmbeddingRuntime>]>,
    routes: Arc<HashMap<ContentKind, String>>,
    candidate: IndexCandidate,
    file: FileRecord,
    source_bytes: Vec<u8>,
) -> tokio::task::JoinHandle<(Result<PreparedCandidate, EngineError>, Metrics)> {
    tokio::task::spawn_blocking(move || {
        let mut scratch = Metrics {
            timings: Vec::new(),
            counters: Vec::new(),
            peak_counters: Vec::new(),
        };
        let mut source_bytes = source_bytes;
        let result = prepare_candidate_cpu(
            &candidate,
            file,
            &mut source_bytes,
            &embedding_models,
            &routes,
            &*storage,
            &mut scratch,
        );
        (result, scratch)
    })
}

#[allow(clippy::too_many_arguments)]
mod embed;

pub(super) use embed::{EmbeddedFileOutcome, EmbeddingBatchOutcome, embed_prepared_files_owned};

#[cfg(test)]
pub(super) use embed::{embed_file, plan_embedding_batch};

mod reuse;
pub(super) use reuse::*;

mod cpu;
pub(super) use cpu::prepare_candidate_cpu;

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
