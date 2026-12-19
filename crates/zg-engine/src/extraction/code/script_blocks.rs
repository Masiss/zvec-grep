//! Script block extraction for HTML-like sources (extracted from code.rs).
use super::*;
use crate::domain::Range;
use crate::utils::line_byte_offsets;

#[derive(Debug)]
pub(super) struct ScriptBlock<'source> {
    pub(super) text: &'source str,
    pub(super) format: FileFormat,
    pub(super) jsx: bool,
    pub(super) start_byte_offset: usize,
}

pub(super) fn extract_script_blocks(
    source: &TextSource<'_>,
    max_chars: usize,
    overlap_chars: usize,
    profile: &mut ExtractionProfile,
) -> Result<Vec<ExtractedEntity>, EngineError> {
    let scan_started = Instant::now();
    let blocks = find_script_blocks(&source.text);
    profile.code_script_scan = profile
        .code_script_scan
        .saturating_add(scan_started.elapsed());
    profile.code_script_scan_calls = profile.code_script_scan_calls.saturating_add(1);
    let line_offsets = line_byte_offsets(&source.text);
    let mut fragments = Vec::new();
    for block in blocks {
        let mut block_source = source.clone();
        block_source.formats = vec![block.format];
        block_source.text = std::borrow::Cow::Borrowed(block.text);
        let _ = block.jsx;
        let block_fragments = extract_code(
            &block_source,
            ChunkOptions {
                max_chunk_chars: Some(max_chars),
                chunk_overlap_chars: Some(overlap_chars),
            },
            profile,
        )?
        .fragments;
        let remap_started = Instant::now();
        let remapped = remap_script_block_entities(
            source,
            block_fragments,
            fragments.len(),
            &line_offsets,
            block.start_byte_offset,
        );
        fragments.extend(remapped);
        profile.code_entity_emission = profile
            .code_entity_emission
            .saturating_add(remap_started.elapsed());
    }
    Ok(fragments)
}

pub(super) fn find_script_blocks(value: &str) -> Vec<ScriptBlock<'_>> {
    let bytes = value.as_bytes();
    let mut blocks = Vec::new();
    let mut cursor = 0;
    while let Some(open) = find_ascii_case_insensitive(bytes, b"<script", cursor) {
        let after_name = open + b"<script".len();
        if bytes
            .get(after_name)
            .is_some_and(|byte| *byte != b'>' && !byte.is_ascii_whitespace())
        {
            cursor = after_name;
            continue;
        }
        let Some(tag_end_relative) = bytes[after_name..].iter().position(|byte| *byte == b'>')
        else {
            break;
        };
        let tag_end = after_name + tag_end_relative;
        let content_start = tag_end + 1;
        let Some(close) = find_ascii_case_insensitive(bytes, b"</script>", content_start) else {
            break;
        };
        let attrs = &value[after_name..tag_end];
        let (format, jsx) = script_block_format(attrs);
        blocks.push(ScriptBlock {
            text: &value[content_start..close],
            format,
            jsx,
            start_byte_offset: content_start,
        });
        cursor = close + b"</script>".len();
    }
    blocks
}

pub(super) fn find_ascii_case_insensitive(
    haystack: &[u8],
    needle: &[u8],
    start: usize,
) -> Option<usize> {
    haystack
        .get(start..)?
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
        .map(|offset| start + offset)
}

pub(super) fn script_block_format(attrs: &str) -> (FileFormat, bool) {
    let bytes = attrs.as_bytes();
    let Some(position) = find_ascii_case_insensitive(bytes, b"lang", 0) else {
        return (FileFormat::JavaScript, false);
    };
    let mut index = position + 4;
    while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
        index += 1;
    }
    if bytes.get(index) != Some(&b'=') {
        return (FileFormat::JavaScript, false);
    }
    index += 1;
    while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
        index += 1;
    }
    let quote = bytes
        .get(index)
        .copied()
        .filter(|byte| matches!(byte, b'\'' | b'"'));
    if quote.is_some() {
        index += 1;
    }
    let start = index;
    while bytes
        .get(index)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        index += 1;
    }
    match attrs[start..index].to_ascii_lowercase().as_str() {
        "ts" | "typescript" => (FileFormat::TypeScript, false),
        "tsx" => (FileFormat::TypeScript, true),
        "jsx" => (FileFormat::JavaScript, true),
        _ => (FileFormat::JavaScript, false),
    }
}

pub(super) fn remap_script_block_entities(
    source: &TextSource<'_>,
    fragments: Vec<ExtractedEntity>,
    start_index: usize,
    line_offsets: &[usize],
    start_byte_offset: usize,
) -> Vec<ExtractedEntity> {
    fragments
        .into_iter()
        .map(|mut entity| {
            entity.index += start_index;
            if let Range::Text(range) = &mut entity.source_range {
                *range = crate::domain::text_range_from_offsets(
                    &source.text,
                    line_offsets,
                    start_byte_offset + range.start_byte_offset(),
                    start_byte_offset + range.end_byte_offset(),
                )
                .expect("script coordinates refer to the full source");
            }
            entity
        })
        .collect()
}
