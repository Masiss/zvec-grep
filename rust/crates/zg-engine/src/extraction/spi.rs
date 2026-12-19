//! Prepared inputs and indexing options for extraction.

use std::{borrow::Cow, time::Duration};

use crate::domain::{
    Content, EntityMetadata, FileFormat, FileGraphResult, ImageContent, Range, SourcePath,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TextSource<'a> {
    pub relative_path: SourcePath,
    pub formats: Vec<FileFormat>,
    /// Borrowed decoded text when the source bytes are already valid for the
    /// declared encoding. Callers that hold the bytes alive across extraction
    /// (the indexing pipeline) avoid cloning the whole file into a second
    /// owned String only to clone substrings back out as entity contents.
    pub text: Cow<'a, str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ImageSource {
    pub content: ImageContent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SourceKind {
    Text,
    Image(FileFormat),
}

#[derive(Clone, Copy)]
pub(crate) enum Source<'source> {
    Text(&'source TextSource<'source>),
    Image(&'source ImageSource),
}

impl<'source> From<&'source TextSource<'source>> for Source<'source> {
    fn from(source: &'source TextSource<'source>) -> Self {
        Self::Text(source)
    }
}

impl<'source> From<&'source ImageSource> for Source<'source> {
    fn from(source: &'source ImageSource) -> Self {
        Self::Image(source)
    }
}

/// Chunk limits count UTF-16 code units, independently of UTF-8 text storage.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ChunkOptions {
    pub max_chunk_chars: Option<usize>,
    pub chunk_overlap_chars: Option<usize>,
}

/// One semantic entity with complete source content and its retrieval ranges.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ExtractedEntity {
    pub index: usize,
    pub source_range: Range,
    pub content: Content,
    pub metadata: Option<EntityMetadata>,
    pub fragments: Vec<ExtractedEntityFragment>,
}

/// Full content or UTF-8 byte offsets in the owning entity's text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ExtractedEntityFragment {
    pub range: Range,
}

/// Per-source extraction result: search fragments plus an optional code graph.
///
/// The graph is produced by the code path once the walk-time edge collection
/// and file-local partition are implemented; every other source kind returns
/// `None`.
#[derive(Clone, Debug, Default)]
pub(crate) struct ExtractionProfile {
    pub parser: Duration,
    pub code_ast_walk: Duration,
    pub arena_collect: Duration,
    pub arena_dp: Duration,
    pub extraction_walk: Duration,
    pub code_walk_classify: Duration,
    pub code_walk_scan: Duration,
    pub code_walk_kind: Duration,
    pub code_walk_resolve: Duration,
    pub code_walk_js_facts: Duration,
    pub code_walk_name: Duration,
    pub code_walk_suffix: Duration,
    pub code_walk_signature: Duration,
    pub code_walk_doc: Duration,
    pub code_walk_extractors: Duration,
    pub code_script_scan: Duration,
    pub code_entity_emission: Duration,
    pub markdown_structure: Duration,
    pub markdown_entity_emission: Duration,
    pub text_entity_emission: Duration,
    pub chunking: Duration,
    pub range_validation: Duration,
    pub parser_calls: usize,
    pub code_parse_error_fallbacks: usize,
    pub code_ast_walk_calls: usize,
    pub arena_collect_calls: usize,
    pub arena_dp_calls: usize,
    pub code_script_scan_calls: usize,
    pub markdown_structure_calls: usize,
    pub chunking_calls: usize,
    pub entities: usize,
    pub fragments: usize,
    /// Sum of retained String/Vec capacities in extraction output; not total allocator traffic.
    pub retained_capacity_bytes: usize,
    /// Explicit temporary Vec/String capacities observed during extraction; not parser-internal allocations.
    pub temporary_capacity_bytes: usize,
}

impl ExtractionProfile {
    pub(crate) fn record_chunking(&mut self, elapsed: Duration) {
        self.chunking = self.chunking.saturating_add(elapsed);
        self.chunking_calls = self.chunking_calls.saturating_add(1);
    }

    pub(crate) fn record_temporary_capacity(&mut self, bytes: usize) {
        self.temporary_capacity_bytes = self.temporary_capacity_bytes.saturating_add(bytes);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ExtractionOutput {
    pub fragments: Vec<ExtractedEntity>,
    pub graph: Option<FileGraphResult>,
}

#[cfg(test)]
impl ExtractedEntity {
    pub(crate) fn index(&self) -> usize {
        self.index
    }
    pub(crate) fn source_range(&self) -> &Range {
        &self.source_range
    }
}
