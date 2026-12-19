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
    domain::{Content, EntityMetadata, FileFormat, TextRange},
};

// Shared implementation helpers used by the format-specific extractors.
#[cfg(test)]
pub(crate) use service::{append_contents, lexical_text, lexical_text_len, lexical_text_parts};
pub(crate) use service::{
    lexical_fragment_text_len, lexical_fragment_text_parts, slice_fragment_content,
    vector_metadata_text_for,
};

use service::{chunk_options_for_metadata, validate_formats};

#[cfg(test)]
use service::{test_content, test_metadata, test_source};

pub(crate) fn source_kind(formats: &[FileFormat]) -> Option<SourceKind> {
    service::source_kind(formats)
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
