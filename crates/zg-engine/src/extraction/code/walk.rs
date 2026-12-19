use std::time::Instant;

use super::adapter::CodeRecord;
use crate::{
    EngineError,
    domain::{CodeMetadata, Content, EntityMetadata, Range},
    utils::{line_byte_offsets, text_range_from_offsets},
};

use super::super::{
    ExtractedEntity, ExtractionProfile, chunk_options_for_metadata, chunking::text_fragments,
};

pub(super) fn records_capacity_bytes(records: &[CodeRecord]) -> usize {
    let mut bytes = records
        .len()
        .saturating_mul(std::mem::size_of::<CodeRecord>());
    for record in records {
        bytes = bytes
            .saturating_add(record.name.capacity())
            .saturating_add(record.scope.as_ref().map_or(0, String::capacity))
            .saturating_add(record.signature.as_ref().map_or(0, String::capacity))
            .saturating_add(record.documentation.as_ref().map_or(0, String::capacity));
    }
    bytes
}

pub(super) fn append_record(
    source: &super::TextSource<'_>,
    line_offsets: &[usize],
    record: &CodeRecord,
    max_chars: usize,
    overlap_chars: usize,
    output: &mut Vec<ExtractedEntity>,
    profile: &mut ExtractionProfile,
) -> Result<(), EngineError> {
    let metadata = EntityMetadata::Code(CodeMetadata {
        symbol_type: record.kind,
        symbol_name: Some(record.name.clone()),
        scope: record.scope.clone(),
        signature: record.signature.clone(),
        documentation: record.documentation.clone(),
        visibility: None,
        language: Some(record.language),
    });
    let (content_max, content_overlap) =
        chunk_options_for_metadata(max_chars, overlap_chars, Some(&metadata));
    let range = text_range_from_offsets(&source.text, line_offsets, record.start, record.end)?;
    let content = crate::utils::slice_text(&source.text, record.start, record.end)?.to_owned();
    let chunk_started = Instant::now();
    let fragments = text_fragments(&content, content_max, content_overlap);
    profile.record_chunking(chunk_started.elapsed());
    output.push(ExtractedEntity {
        index: output.len(),
        source_range: Range::Text(range),
        fragments,
        content: Content::Text(content),
        metadata: Some(metadata),
    });
    Ok(())
}

pub(super) fn append_csharp_gaps(
    source: &super::TextSource<'_>,
    line_offsets: &[usize],
    records: &[CodeRecord],
    max_chars: usize,
    overlap_chars: usize,
    output: &mut Vec<ExtractedEntity>,
    profile: &mut ExtractionProfile,
) -> Result<(), EngineError> {
    let mut ranges = records
        .iter()
        .filter_map(|record| {
            record
                .coverage
                .or(Some((record.start, record.end)))
                .filter(|(start, end)| start < end)
        })
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    let mut cursor = 0usize;
    for (start, end) in merged
        .into_iter()
        .chain([(source.text.len(), source.text.len())])
    {
        if cursor < start {
            append_gap(
                source,
                line_offsets,
                cursor,
                start,
                max_chars,
                overlap_chars,
                output,
                profile,
            )?;
        }
        cursor = cursor.max(end);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn append_gap(
    source: &super::TextSource<'_>,
    line_offsets: &[usize],
    start: usize,
    end: usize,
    max_chars: usize,
    overlap_chars: usize,
    output: &mut Vec<ExtractedEntity>,
    profile: &mut ExtractionProfile,
) -> Result<(), EngineError> {
    let raw = crate::utils::slice_text(&source.text, start, end)?;
    let Some(first) = raw.find(|character: char| !character.is_whitespace()) else {
        return Ok(());
    };
    if raw
        .chars()
        .all(|character| character.is_whitespace() || matches!(character, '{' | '}' | ';' | ','))
    {
        return Ok(());
    }
    let last = raw
        .char_indices()
        .rfind(|(_, character)| !character.is_whitespace())
        .map_or(first, |(offset, character)| offset + character.len_utf8());
    let trimmed_start = start + first;
    let trimmed_end = start + last;
    let range = text_range_from_offsets(&source.text, line_offsets, trimmed_start, trimmed_end)?;
    let content = crate::utils::slice_text(&source.text, trimmed_start, trimmed_end)?.to_owned();
    let chunk_started = Instant::now();
    let fragments = text_fragments(&content, max_chars, overlap_chars);
    profile.record_chunking(chunk_started.elapsed());
    output.push(ExtractedEntity {
        index: output.len(),
        source_range: Range::Text(range),
        fragments,
        content: Content::Code(content),
        metadata: None,
    });
    Ok(())
}

#[allow(dead_code)]
fn _line_offsets_marker() {
    let _ = line_byte_offsets;
}
