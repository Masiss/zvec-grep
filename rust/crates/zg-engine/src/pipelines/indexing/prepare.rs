//! Per-file preparation and embedding for indexing: fragment preparation,
//! vector-reuse reconciliation, embedding batch planning and execution.
//! Extracted from `pipeline.rs`; the pass coordinator (`RunState`, candidate
//! loop) stays there.

use std::{
    borrow::Cow,
    collections::{HashMap},
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::{StreamExt, stream::FuturesUnordered};
use tokio_util::sync::CancellationToken;
use zg_host_native::{TaskControl};

use crate::{
    EngineError, api::index::{
        progress::{IndexProgressReporter},
    },
    domain::{
        Content, ContentKind, Entity, EntityFragment, EntityId, EntityMetadata, FileGraphResult, FileId, FileIndexStatus, FileRecord, FileSnapshot,
        FragmentId, Language, Range,
        model::EmbeddingResult,
    },
    extraction::{
        ExtractedEntity, ExtractionProfile, SourceKind, TextSource, extract_for_indexing,
        source_kind, vector_content_for_fragment,
    },
    models::{ModelError},
    storage::types::IndexedFragment,
    utils::{DecodeFailure, collapse_whitespace, decode_index_text, sha256},
};

use super::embedding_control::{
    EmbeddingScheduler, embed_with_retry, };
use super::input_budget::index_chunk_options;
use super::pipeline::{
    IndexEmbeddingRuntime, IndexWriteStats, IndexingContext, Metrics, prepared_payload_bytes,
    describe_files, read_source, report_embedding_progress,
};
use super::planning::{CandidateKind, IndexCandidate};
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

/// The fragment's slice of its entity content, borrowed for Full ranges and
/// owned for byte ranges (which are a minority of fragments).
pub(super) fn slice_fragment_content<'a>(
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
pub(super) fn prepare_candidate_cpu(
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
pub(super) struct ReconcileReuse {
    pub(super) rows_hits: usize,
    pub(super) vectors_reused: usize,
    pub(super) content_addressed_reused: usize,
    pub(super) vector_fetch_micros: u64,
}

pub(super) fn reuse_existing_vectors(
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

pub(super) fn embedding_reuse_enabled() -> bool {
    !std::env::var("ZVEC_GREP_DISABLE_EMBEDDING_REUSE").is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

pub(super) fn embedding_dedup_enabled() -> bool {
    !std::env::var("ZVEC_GREP_DISABLE_EMBEDDING_DEDUP").is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

pub(super) fn duration_micros(duration: Duration) -> u64 {
    duration.as_micros().try_into().unwrap_or(u64::MAX)
}

/// Version of the effective embedding-input encoding. Bumping this invalidates
/// persisted fingerprints so old evidence cannot authorize a new function.
/// Version 3 hashes per-part content fingerprints under a cached
/// model/identity prefix instead of JSON-encoding the model and every input
/// for every fragment; persisted v2 fingerprints simply stop matching and
/// affected fragments are re-embedded once.
pub(super) const EMBEDDING_FINGERPRINT_VERSION: u32 = 3;

/// Hash of everything about the embedding function that is constant across
/// fragments of one model: encoding version, serialized model info, and the
/// runtime identity string.
pub(super) fn embedding_fingerprint_prefix(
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
pub(super) fn embedding_input_fingerprint_with_prefix(prefix: &[u8; 32], input: &[Content]) -> String {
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
pub(super) fn embedding_input_fingerprint(
    model: &crate::domain::model::EmbeddingModelInfo,
    identity: &str,
    input: &[Content],
) -> Result<String, EngineError> {
    let prefix = embedding_fingerprint_prefix(model, identity)?;
    Ok(embedding_input_fingerprint_with_prefix(&prefix, input))
}

pub(super) fn prepare_fragments(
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
pub(super) fn validate_fragment_slice(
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

pub(super) fn lexical_text(content: &Content, metadata: Option<&EntityMetadata>) -> String {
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

pub(super) fn append_contents(output: &mut String, contents: &[Content]) {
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

pub(super) fn bind_entities(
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
pub(super) fn mark_file_skipped(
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

pub(super) fn record_file_failed(stats: &mut IndexWriteStats, file: &FileRecord, reason: &str) {
    stats.files_failed += 1;
    stats.failed_files.push(file.relative_path().to_path_buf());
    stats.failed_reasons.push(reason.to_owned());
}

pub(super) struct EmbeddingBatchOutcome {
    pub(super) outcomes: Vec<EmbeddedFileOutcome>,
    pub(super) duration: Duration,
    pub(super) requests: usize,
    pub(super) unique_inputs: usize,
    pub(super) cross_file_duplicates: usize,
}

#[derive(Default)]
pub(super) struct EmbeddingDedup {
    /// Unique effective embedding inputs in first-seen order.
    pub(super) contents: Vec<Vec<crate::domain::Content>>,
    /// For each pending fragment in input order, the index into `contents`.
    pub(super) positions: Vec<usize>,
    pub(super) requested: usize,
    pub(super) cross_file_duplicates: usize,
}

#[derive(Clone, Hash, Eq, PartialEq)]
pub(super) enum EmbeddingInputKey {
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
pub(super) fn plan_embedding_batch(files: &[PreparedFile]) -> Result<EmbeddingDedup, ModelError> {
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

pub(super) fn embedding_input_key(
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

pub(super) enum EmbeddedFileOutcome {
    Success {
        file: PreparedFile,
        vectors: Vec<Vec<f32>>,
    },
    Failed {
        file: PreparedFile,
        reason: String,
    },
}

pub(super) async fn embed_single_prepared_file(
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

pub(super) async fn embed_prepared_files_owned(
    files: Vec<PreparedFile>,
    model: Arc<dyn IndexEmbeddingRuntime>,
    signal: Option<CancellationToken>,
    progress: Option<IndexProgressReporter>,
    scheduler: Arc<EmbeddingScheduler>,
    fresh_build: bool,
) -> Result<EmbeddingBatchOutcome, ModelError> {
    embed_prepared_files(files, model, signal, progress, scheduler, fresh_build).await
}

pub(super) async fn embed_prepared_files(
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

pub(super) fn split_embedding(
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
pub(super) struct EmbedFileResult {
    pub(super) embedding: EmbeddingResult,
    pub(super) requests: usize,
    pub(super) unique_inputs: usize,
}

pub(super) async fn embed_file(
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

pub(super) struct FragmentBatchResult {
    pub(super) start: usize,
    pub(super) embedding: EmbeddingResult,
}

pub(super) async fn embed_fragment_batch(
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

pub(super) fn model_error_text(error: &ModelError) -> String {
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
