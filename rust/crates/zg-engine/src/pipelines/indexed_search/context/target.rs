use std::{fs, io::Read, path::Path};

use crate::{
    EngineError,
    api::context::result::{ContentRange, ContextContentRole, ContextItemStatus},
    domain::{Content, FileRecord, Range, TextRange},
};

use super::super::pipeline::SearchHit;

pub(super) struct ContextItemTarget {
    pub(super) content: String,
    pub(super) content_range: ContentRange,
    pub(super) content_role: ContextContentRole,
    pub(super) excerpt_range: Option<ContentRange>,
}

/// Stored entity byte offsets are relative to decoded text, while evidence
/// requests use offsets into the original source bytes. For UTF-8 BOM files
/// the two coordinate spaces differ by exactly three bytes. Other BOMs cannot
/// be translated by a constant offset and are left unchanged so verification
/// fails closed.
fn source_bom_shift(workspace_root: &Path, relative_path: &Path) -> usize {
    let Ok(mut file) = fs::File::open(workspace_root.join(relative_path)) else {
        return 0;
    };
    let mut head = [0u8; 4];
    let Ok(count) = file.read(&mut head) else {
        return 0;
    };
    if count >= 3 && head.starts_with(&[0xef, 0xbb, 0xbf]) {
        3
    } else {
        0
    }
}

fn shifted_text_range(range: TextRange, shift: usize) -> Result<TextRange, EngineError> {
    if shift == 0 {
        return Ok(range);
    }
    let start = range
        .start_byte_offset()
        .checked_add(shift)
        .ok_or_else(|| EngineError::storage_failure("BOM-adjusted offset overflow"))?;
    let end = range
        .end_byte_offset()
        .checked_add(shift)
        .ok_or_else(|| EngineError::storage_failure("BOM-adjusted offset overflow"))?;
    let start_column = if range.start_line() == 1 {
        range.start_byte_column().saturating_add(shift)
    } else {
        range.start_byte_column()
    };
    let end_column = if range.end_line() == 1 {
        range.end_byte_column().saturating_add(shift)
    } else {
        range.end_byte_column()
    };
    TextRange::from_coordinates(
        start,
        end,
        range.start_line(),
        range.end_line(),
        start_column,
        end_column,
    )
    .map_err(|error| EngineError::storage_failure(format!("invalid BOM-adjusted range: {error}")))
}

pub(super) fn context_item_target(
    hit: &SearchHit,
    workspace_root: &Path,
) -> Result<ContextItemTarget, EngineError> {
    let shift = source_bom_shift(workspace_root, hit.file.relative_path().as_ref());
    let entity_source = match hit.entity.source_range() {
        Range::Text(range) => Range::Text(shifted_text_range(range, shift)?),
        other => other,
    };
    let Some(evidence) = hit.evidence.first() else {
        return Ok(ContextItemTarget {
            content: content_to_text(hit.entity.content()),
            content_range: entity_source.into(),
            content_role: ContextContentRole::Source,
            excerpt_range: None,
        });
    };
    let fragment = &evidence.fragment;
    let invalid_fragment = |error| {
        EngineError::storage_failure(format!(
            "invalid search fragment {}: {error}",
            fragment.id.as_str()
        ))
    };
    let (content, excerpt_range) = match (fragment.range, hit.entity.content()) {
        (Range::Full, content) => (content_to_text(content), None),
        (Range::Byte(range), Content::Text(text) | Content::Code(text)) => {
            let start = usize::try_from(range.start_offset()).map_err(|_| {
                invalid_fragment(EngineError::invalid_argument(
                    "fragment start offset exceeds platform limits",
                ))
            })?;
            let end = usize::try_from(range.end_offset()).map_err(|_| {
                invalid_fragment(EngineError::invalid_argument(
                    "fragment end offset exceeds platform limits",
                ))
            })?;
            let content = crate::utils::slice_text(text, start, end).map_err(invalid_fragment)?;
            let lines = crate::utils::line_byte_offsets(text);
            let local = crate::utils::text_range_from_offsets(text, &lines, start, end)
                .map_err(invalid_fragment)?;
            let source = match entity_source {
                Range::Full => local,
                Range::Text(origin) => {
                    crate::utils::map_text_range(local, origin).map_err(invalid_fragment)?
                }
                Range::Byte(_) => {
                    return Err(invalid_fragment(EngineError::invalid_argument(
                        "fragment content coordinates cannot be mapped to this entity source",
                    )));
                }
            };
            (content.to_owned(), Some(Range::Text(source).into()))
        }
        _ => {
            return Err(invalid_fragment(EngineError::invalid_argument(
                "fragments use Full or entity-relative byte ranges for text and code; images require Full",
            )));
        }
    };
    Ok(ContextItemTarget {
        content,
        content_range: excerpt_range
            .clone()
            .unwrap_or_else(|| entity_source.into()),
        content_role: ContextContentRole::Source,
        excerpt_range,
    })
}

pub(in crate::pipelines) fn file_freshness_status(
    workspace_root: &Path,
    file: &FileRecord,
) -> ContextItemStatus {
    let absolute_path = workspace_root.join(file.relative_path());
    let metadata = match fs::metadata(&absolute_path) {
        Ok(metadata) => metadata,
        Err(error) => {
            // Missing sources prove drift; inaccessible metadata alone does not.
            return if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) {
                ContextItemStatus::PossiblyStale
            } else {
                ContextItemStatus::Fresh
            };
        }
    };
    if !metadata.is_file() {
        return ContextItemStatus::PossiblyStale;
    }
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|duration| duration.as_millis().try_into().ok());
    if metadata.len() == file.snapshot().size_bytes
        && modified.is_some()
        && modified == file.snapshot().modified_epoch_ms
    {
        return ContextItemStatus::Fresh;
    }
    if let Some(expected) = &file.snapshot().content_hash
        && let Ok(bytes) = fs::read(&absolute_path)
    {
        return if crate::utils::sha256(&bytes) == *expected {
            ContextItemStatus::Fresh
        } else {
            ContextItemStatus::PossiblyStale
        };
    }
    let metadata_changed = metadata.len() != file.snapshot().size_bytes
        || modified
            .zip(file.snapshot().modified_epoch_ms)
            .is_some_and(|(current, indexed)| current != indexed);
    if metadata_changed {
        ContextItemStatus::PossiblyStale
    } else {
        // Missing index, timestamp or hash information is not proof of an update.
        ContextItemStatus::Fresh
    }
}

fn content_to_text(content: &Content) -> String {
    match content {
        Content::Text(text) | Content::Code(text) => text.clone(),
        Content::Image(image) => format!(
            "[image:{} bytes={}]",
            image.format().as_str(),
            image.data().len()
        ),
    }
}
