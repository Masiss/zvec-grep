//! CPU candidate preparation (extracted from prepare.rs).

use super::*;

pub(in crate::pipelines::indexing) fn prepare_candidate_cpu(
    candidate: &IndexCandidate,
    file: FileRecord,
    source_bytes: &mut Vec<u8>,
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
        source_bytes.capacity() as u64,
    );
    metrics.measure_peak(
        "index_prepare_source_buffer_peak_capacity_bytes",
        source_bytes.capacity() as u64,
    );
    let decoded_capacity = match &source_text {
        Cow::Borrowed(_) => 0,
        Cow::Owned(text) => text.capacity(),
    };
    metrics.measure(
        "index_prepare_decode_owned_capacity_bytes",
        decoded_capacity as u64,
    );
    metrics.measure_peak(
        "index_prepare_decode_owned_peak_capacity_bytes",
        decoded_capacity as u64,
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
    metrics.measure_peak(
        "index_prepare_text_source_peak_bytes",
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
    drop(text);
    source_bytes.clear();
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
        "index_prepare_code_arena_collect",
        extraction_profile.arena_collect,
        extraction_profile.arena_collect_calls,
    );
    metrics.record(
        "index_prepare_code_arena_dp",
        extraction_profile.arena_dp,
        extraction_profile.arena_dp_calls,
    );
    metrics.record(
        "index_prepare_code_extraction_walk",
        extraction_profile.extraction_walk,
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
        extraction_profile.retained_capacity_bytes as u64,
    );
    metrics.measure_peak(
        "index_prepare_retained_peak_capacity_bytes",
        extraction_profile.retained_capacity_bytes as u64,
    );
    metrics.measure(
        "index_prepare_temporary_capacity_bytes",
        extraction_profile.temporary_capacity_bytes as u64,
    );
    metrics.measure_peak(
        "index_prepare_temporary_peak_capacity_bytes",
        extraction_profile.temporary_capacity_bytes as u64,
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
        // Hash the borrowed fragment text in place: materializing the
        // embedding input here cloned every fragment's text only to
        // hash the clone (the embed stage materializes its own copy).
        let entity = &entities[fragment.entity_index as usize];
        let entity_fragment = &entity.fragments()[fragment.fragment_ordinal as usize];
        fragment.embedding_fingerprint = match prefix {
            None => String::new(),
            Some(prefix) => embedding_fingerprint_for_fragment(
                &prefix,
                entity,
                entity_fragment,
                chunk_options.max_chunk_chars,
            )?,
        };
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
    metrics.measure_peak(
        "index_prepare_prepared_payload_peak_bytes",
        prepared_payload_bytes as u64,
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
