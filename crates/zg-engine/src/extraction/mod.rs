//! Deterministic source extraction used by the indexing and lexical-enrichment paths.

mod chunking;
mod code;
mod image;
mod markdown;
mod service;
mod spi;
mod text;

#[cfg(test)]
mod tests;

pub(crate) use code::code_outline;

// Extraction sources.
pub(crate) use spi::{ImageSource, Source, SourceKind, TextSource};

// Chunking options.
pub(crate) use spi::ChunkOptions;

// Indexing output.
pub(crate) use spi::{
    ExtractedEntity, ExtractedEntityFragment, ExtractionOutput, ExtractionProfile,
};

use crate::{
    EngineError,
    domain::{
        CodeMetadata, Content, EntityMetadata, FileCategory, FileFormat, MarkdownMetadata,
        TextRange,
    },
    utils::{collapse_whitespace, take_utf16, utf16_len},
};

// Shared implementation helpers used by the format-specific extractors.
#[cfg(test)]
pub(crate) use service::{append_contents, lexical_text, lexical_text_len, lexical_text_parts};
pub(crate) use service::{
    lexical_fragment_text_len, lexical_fragment_text_parts, slice_fragment_content,
    vector_metadata_text_for,
};

#[cfg(test)]
use service::{test_content, test_metadata, test_source};

pub(crate) fn source_kind(formats: &[FileFormat]) -> Option<SourceKind> {
    if let Some(format) = formats
        .iter()
        .find(|format| format.categories().contains(&FileCategory::Image))
    {
        return Some(SourceKind::Image(*format));
    }
    if has_category(formats, FileCategory::Code)
        || has_category(formats, FileCategory::Data)
        || formats.iter().any(|format| {
            matches!(
                format,
                FileFormat::AsciiDoc
                    | FileFormat::Eml
                    | FileFormat::Markdown
                    | FileFormat::Mhtml
                    | FileFormat::Org
                    | FileFormat::Rst
                    | FileFormat::Rtf
                    | FileFormat::Srt
                    | FileFormat::Text
                    | FileFormat::WebVtt
            )
        })
    {
        Some(SourceKind::Text)
    } else {
        None
    }
}

pub(crate) fn is_code_source(formats: &[FileFormat]) -> bool {
    !has_category(formats, FileCategory::Data) && has_category(formats, FileCategory::Code)
}

fn has_category(formats: &[FileFormat], category: FileCategory) -> bool {
    formats
        .iter()
        .any(|format| format.categories().contains(&category))
}

pub(crate) fn extract<'source>(
    source: impl Into<Source<'source>>,
    options: ChunkOptions,
) -> Result<Vec<ExtractedEntity>, EngineError> {
    service::extract(source, options)
}

pub(crate) fn extract_for_indexing<'source>(
    source: impl Into<Source<'source>>,
    options: ChunkOptions,
    profile: &mut ExtractionProfile,
) -> Result<ExtractionOutput, EngineError> {
    service::extract_for_indexing(source, options, profile)
}

pub(crate) fn vector_content_for_fragment(
    content: &Content,
    metadata: Option<&EntityMetadata>,
    max_chars: Option<usize>,
) -> Vec<Content> {
    service::vector_content_for_fragment(content, metadata, max_chars)
}

pub(super) fn validate_formats(formats: &[FileFormat]) -> Result<(), EngineError> {
    if formats.is_empty()
        || (formats.len() > 1 && formats.contains(&FileFormat::Unknown))
        || formats
            .iter()
            .enumerate()
            .any(|(index, format)| formats[..index].contains(format))
    {
        return Err(EngineError::invalid_argument(
            "source formats must be non-empty and unique; unknown must stand alone",
        ));
    }
    Ok(())
}

pub(super) fn chunk_options_for_metadata(
    max_chunk_chars: usize,
    chunk_overlap_chars: usize,
    metadata: Option<&EntityMetadata>,
) -> (usize, usize) {
    let metadata_text = vector_metadata_text(metadata, metadata_budget(Some(max_chunk_chars)));
    let separator_chars = usize::from(!metadata_text.is_empty());
    let content_max = max_chunk_chars
        .saturating_sub(utf16_len(&metadata_text) + separator_chars)
        .max(1);
    let overlap = chunk_overlap_chars.min(content_max.saturating_sub(1));
    (content_max, overlap)
}

pub(super) fn fit_text_to_chars(value: &str, max_chars: usize) -> String {
    if utf16_len(value) <= max_chars {
        return value.to_owned();
    }
    if max_chars <= 3 {
        return ".".repeat(max_chars);
    }
    let prefix = take_utf16(value, max_chars - 3).trim_end();
    format!("{prefix}...")
}

fn vector_metadata_text(metadata: Option<&EntityMetadata>, max_chars: Option<usize>) -> String {
    let Some(metadata) = metadata else {
        return String::new();
    };

    let lines = match metadata {
        EntityMetadata::Code(CodeMetadata {
            symbol_type,
            symbol_name,
            scope,
            signature,
            documentation,
            language,
            ..
        }) => vec![
            match (symbol_type, symbol_name) {
                (Some(kind), Some(name)) => Some(format!("symbol: {} {name}", kind.as_str())),
                (Some(kind), None) => Some(format!("symbol: {}", kind.as_str())),
                (None, Some(name)) => Some(format!("symbol: {name}")),
                (None, None) => None,
            },
            (*language != Some(crate::domain::Language::CSharp))
                .then(|| scope.as_ref().map(|value| format!("scope: {value}")))
                .flatten(),
            signature
                .as_ref()
                .map(|value| format!("signature: {}", collapse_whitespace(value))),
            documentation
                .as_ref()
                .map(|value| format!("doc: {}", collapse_whitespace(value))),
        ],
        EntityMetadata::Markdown(MarkdownMetadata {
            heading,
            level,
            scope,
        }) => vec![
            heading.as_ref().map(|value| format!("heading: {value}")),
            level.map(|value| format!("heading_level: {value}")),
            scope.as_ref().map(|value| format!("scope: {value}")),
        ],
    };

    let text = lines.into_iter().flatten().collect::<Vec<_>>().join("\n");
    // No eager clone: `map_or` would evaluate `text.clone()` even when a
    // limit is present.
    match max_chars {
        None => text,
        Some(limit) => fit_text_to_chars(&text, limit),
    }
}

fn metadata_budget(max_chars: Option<usize>) -> Option<usize> {
    max_chars.map(|value| value / 4)
}
