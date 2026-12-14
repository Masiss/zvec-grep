//! Vector reuse for unchanged fragments (extracted from prepare.rs).

use super::*;

#[derive(Default)]
pub(in crate::pipelines::indexing) struct ReconcileReuse {
    pub(super) rows_hits: usize,
    pub(super) vectors_reused: usize,
    pub(super) content_addressed_reused: usize,
    pub(super) vector_fetch_micros: u64,
}

pub(in crate::pipelines::indexing) fn reuse_existing_vectors(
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

pub(in crate::pipelines::indexing) fn embedding_reuse_enabled() -> bool {
    !std::env::var("ZVEC_GREP_DISABLE_EMBEDDING_REUSE").is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

pub(in crate::pipelines::indexing) fn duration_micros(duration: Duration) -> u64 {
    duration.as_micros().try_into().unwrap_or(u64::MAX)
}

/// Version of the effective embedding-input encoding. Bumping this invalidates
/// persisted fingerprints so old evidence cannot authorize a new function.
/// Version 3 hashes per-part content fingerprints under a cached
/// model/identity prefix instead of JSON-encoding the model and every input
/// for every fragment; persisted v2 fingerprints simply stop matching and
/// affected fragments are re-embedded once.
pub(in crate::pipelines::indexing) const EMBEDDING_FINGERPRINT_VERSION: u32 = 3;

/// Hash of everything about the embedding function that is constant across
/// fragments of one model: encoding version, serialized model info, and the
/// runtime identity string.
pub(in crate::pipelines::indexing) fn embedding_fingerprint_prefix(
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
pub(in crate::pipelines::indexing) fn embedding_input_fingerprint_with_prefix(prefix: &[u8; 32], input: &[Content]) -> String {
    let part_fingerprints: Vec<[u8; 32]> = input.iter().map(Content::fingerprint).collect();
    fingerprint_with_part_hashes(prefix, &part_fingerprints)
}

fn fingerprint_with_part_hashes(prefix: &[u8; 32], part_fingerprints: &[[u8; 32]]) -> String {
    let version = EMBEDDING_FINGERPRINT_VERSION.to_le_bytes();
    let count = u64::try_from(part_fingerprints.len())
        .unwrap_or(u64::MAX)
        .to_le_bytes();
    let mut parts: Vec<&[u8]> = Vec::with_capacity(3 + part_fingerprints.len());
    parts.push(version.as_slice());
    parts.push(prefix.as_slice());
    parts.push(count.as_slice());
    parts.extend(
        part_fingerprints
            .iter()
            .map(|fingerprint| fingerprint.as_slice()),
    );
    hex::encode(crate::utils::sha256_parts(parts))
}

/// Clone-free form of `embedding_input_fingerprint_with_prefix` over
/// `embedding_contents_for(entity, fragment, max_chars)`: hashes the
/// borrowed fragment text (and the metadata prefix the embedding input
/// would carry) in place instead of materializing a cloned `Content`
/// per fragment just to hash it. Falls back to the materializing path
/// for image content, which the text prepare pipeline never produces.
pub(in crate::pipelines::indexing) fn embedding_fingerprint_for_fragment(
    prefix: &[u8; 32],
    entity: &Entity,
    fragment: &EntityFragment,
    max_chars: Option<usize>,
) -> Result<String, EngineError> {
    let (tag, text): (&[u8], &str) = match (fragment.range, entity.content()) {
        (Range::Full, Content::Text(text)) => (b"text", text.as_str()),
        (Range::Full, Content::Code(text)) => (b"code", text.as_str()),
        (Range::Byte(range), Content::Text(text)) => {
            (b"text", byte_range_text(text, range)?)
        }
        (Range::Byte(range), Content::Code(text)) => {
            (b"code", byte_range_text(text, range)?)
        }
        _ => {
            let contents = embedding_contents_for(entity, fragment, max_chars)?;
            return Ok(embedding_input_fingerprint_with_prefix(prefix, &contents));
        }
    };
    let metadata = crate::extraction::vector_metadata_text_for(entity.metadata(), max_chars);
    // `sha256_parts` updates sequentially, so hashing the tag, metadata
    // and text as separate parts equals hashing the combined string the
    // materializing path builds (kind tag included, per
    // `Content::fingerprint`).
    let part = if metadata.is_empty() {
        crate::utils::sha256_parts([tag, text.as_bytes()])
    } else {
        crate::utils::sha256_parts([tag, metadata.as_bytes(), b"\n", text.as_bytes()])
    };
    Ok(fingerprint_with_part_hashes(prefix, &[part]))
}

fn byte_range_text(text: &str, range: crate::domain::ByteRange) -> Result<&str, EngineError> {
    let start = usize::try_from(range.start_offset())
        .map_err(|_| EngineError::invalid_argument("fragment start offset exceeds platform limits"))?;
    let end = usize::try_from(range.end_offset())
        .map_err(|_| EngineError::invalid_argument("fragment end offset exceeds platform limits"))?;
    crate::utils::slice_text(text, start, end)
}

/// One-shot fingerprint for callers without a hot loop (tests). The indexing
/// hot path must use the prefix form above.
#[cfg(test)]
pub(in crate::pipelines::indexing) fn embedding_input_fingerprint(
    model: &crate::domain::model::EmbeddingModelInfo,
    identity: &str,
    input: &[Content],
) -> Result<String, EngineError> {
    let prefix = embedding_fingerprint_prefix(model, identity)?;
    Ok(embedding_input_fingerprint_with_prefix(&prefix, input))
}

pub(in crate::pipelines::indexing) fn prepare_fragments(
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
pub(in crate::pipelines::indexing) fn validate_fragment_slice(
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

pub(in crate::pipelines::indexing) fn lexical_text(content: &Content, metadata: Option<&EntityMetadata>) -> String {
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

pub(in crate::pipelines::indexing) fn append_contents(output: &mut String, contents: &[Content]) {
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

pub(in crate::pipelines::indexing) fn bind_entities(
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

pub(in crate::pipelines::indexing) fn mark_file_failed(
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
pub(in crate::pipelines::indexing) fn mark_file_skipped(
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

pub(in crate::pipelines::indexing) fn record_file_failed(stats: &mut IndexWriteStats, file: &FileRecord, reason: &str) {
    stats.files_failed += 1;
    stats.failed_files.push(file.relative_path().to_path_buf());
    stats.failed_reasons.push(reason.to_owned());
}

