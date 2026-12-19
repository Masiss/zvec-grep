//! Extraction routing and shared implementation helpers.

#[cfg(test)]
use super::TextSource;
use super::{
    ChunkOptions, ExtractedEntity, ExtractedEntityFragment, ExtractionOutput, ExtractionProfile,
    Source, SourceKind, code, image, markdown, text,
};
use std::time::Instant;

use std::borrow::Cow;

use crate::{
    EngineError,
    domain::{
        CodeMetadata, Content, Entity, EntityFragment, EntityMetadata, FileCategory, FileFormat,
        Language, MarkdownMetadata, Range,
    },
    utils::{collapse_whitespace, slice_text, take_utf16, utf16_len},
};

pub(super) fn extract<'source>(
    source: impl Into<Source<'source>>,
    options: ChunkOptions,
) -> Result<Vec<ExtractedEntity>, EngineError> {
    let output = extract_for_indexing(source, options, &mut ExtractionProfile::default())?;
    Ok(output.fragments)
}

/// The single extraction entry point. `profile` is always present so callers do
/// not choose between a profiled and a non-profiled variant; an unused profile
/// is a plain struct with no allocation behind it.
pub(super) fn extract_for_indexing<'source>(
    source: impl Into<Source<'source>>,
    options: ChunkOptions,
    profile: &mut ExtractionProfile,
) -> Result<ExtractionOutput, EngineError> {
    let output = extract_for_indexing_inner(source.into(), options, profile)?;
    profile.entities = output.fragments.len();
    profile.fragments = output
        .fragments
        .iter()
        .map(|entity| entity.fragments.len())
        .sum();
    profile.retained_capacity_bytes = retained_capacity_bytes(&output);
    Ok(output)
}

fn extract_for_indexing_inner(
    source: Source<'_>,
    options: ChunkOptions,
    profile: &mut ExtractionProfile,
) -> Result<ExtractionOutput, EngineError> {
    let source_text = match &source {
        Source::Text(source) => Some(source.text.as_ref()),
        Source::Image(_) => None,
    };
    let output = match source {
        Source::Text(source) if is_code_source(&source.formats) => {
            code::extract_for_indexing(source, options, profile)
        }
        Source::Image(source) => Ok(ExtractionOutput {
            fragments: image::extract(source),
            graph: None,
        }),
        Source::Text(source) if source.formats.contains(&FileFormat::Markdown) => {
            Ok(ExtractionOutput {
                fragments: markdown::extract(source, options, profile)?,
                graph: None,
            })
        }
        Source::Text(source) => Ok(ExtractionOutput {
            fragments: text::extract(source, options, profile)?,
            graph: None,
        }),
    }?;
    if let Some(source_text) = source_text {
        let validation_started = Instant::now();
        for entity in &output.fragments {
            if let Range::Text(range) = &entity.source_range {
                let original = crate::utils::slice_text(
                    source_text,
                    range.start_byte_offset(),
                    range.end_byte_offset(),
                )?;
                if !matches!(&entity.content, Content::Text(content) | Content::Code(content) if content == original)
                {
                    return Err(EngineError::internal(
                        "entity content differs from its source range",
                    ));
                }
            }
        }
        profile.range_validation = validation_started.elapsed();
    }
    Ok(output)
}

fn retained_capacity_bytes(output: &ExtractionOutput) -> usize {
    let mut bytes = output
        .fragments
        .capacity()
        .saturating_mul(std::mem::size_of::<ExtractedEntity>());
    for entity in &output.fragments {
        bytes = bytes
            .saturating_add(
                entity
                    .fragments
                    .capacity()
                    .saturating_mul(std::mem::size_of::<ExtractedEntityFragment>()),
            )
            .saturating_add(content_capacity(&entity.content))
            .saturating_add(metadata_capacity(entity.metadata.as_ref()));
    }
    bytes
}

fn content_capacity(content: &Content) -> usize {
    match content {
        Content::Text(text) | Content::Code(text) => text.capacity(),
        Content::Image(_) => 0,
    }
}

fn metadata_capacity(metadata: Option<&EntityMetadata>) -> usize {
    match metadata {
        Some(EntityMetadata::Code(metadata)) => [
            metadata.symbol_name.as_ref(),
            metadata.scope.as_ref(),
            metadata.signature.as_ref(),
            metadata.documentation.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(String::capacity)
        .sum(),
        Some(EntityMetadata::Markdown(metadata)) => {
            [metadata.heading.as_ref(), metadata.scope.as_ref()]
                .into_iter()
                .flatten()
                .map(String::capacity)
                .sum()
        }
        None => 0,
    }
}

pub(super) fn source_kind(formats: &[FileFormat]) -> Option<SourceKind> {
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

pub(super) fn is_code_source(formats: &[FileFormat]) -> bool {
    !has_category(formats, FileCategory::Data) && has_category(formats, FileCategory::Code)
}

fn has_category(formats: &[FileFormat], category: FileCategory) -> bool {
    formats
        .iter()
        .any(|format| format.categories().contains(&category))
}

pub(super) fn vector_content_for_fragment(
    content: &Content,
    metadata: Option<&EntityMetadata>,
    max_chars: Option<usize>,
) -> Vec<Content> {
    let metadata = vector_metadata_text(metadata, metadata_budget(max_chars));
    if metadata.is_empty() {
        return vec![content.clone()];
    }
    match content {
        Content::Text(text) | Content::Code(text) => {
            // Build the combined string once at exact capacity, straight
            // from the borrowed text: cloning the content first and then
            // rebuilding it here copied every fragment's text twice.
            let mut combined = String::with_capacity(metadata.len() + 1 + text.len());
            combined.push_str(&metadata);
            combined.push('\n');
            combined.push_str(text);
            vec![match content {
                Content::Text(_) => Content::Text(combined),
                _ => Content::Code(combined),
            }]
        }
        Content::Image(_) => vec![Content::Text(metadata), content.clone()],
    }
}

/// The metadata prefix `vector_content_for_fragment` would prepend,
/// exposed so fingerprinting can hash it in place without materializing
/// the combined embedding input.
pub(crate) fn vector_metadata_text_for(
    metadata: Option<&EntityMetadata>,
    max_chars: Option<usize>,
) -> String {
    vector_metadata_text(metadata, metadata_budget(max_chars))
}

/// Raw lexical (FTS) projection of one fragment: metadata values verbatim,
/// one per line, followed by the fragment content and a trailing newline.
/// Retained as the full-string test oracle for the borrowed-parts path. Note
/// this differs from `vector_metadata_text`: no labels, no whitespace
/// collapsing, no budget.
#[cfg(test)]
pub(crate) fn lexical_text(content: &Content, metadata: Option<&EntityMetadata>) -> String {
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

const MAX_LEXICAL_TEXT_PARTS: usize = 12;

/// Fixed-capacity borrowed pieces. Four code metadata lines plus four image
/// pieces can coexist: 4 * 2 + 4 = 12 maximum.
pub(crate) struct LexicalTextParts<'a> {
    parts: [&'a str; MAX_LEXICAL_TEXT_PARTS],
    len: usize,
}

impl<'a> LexicalTextParts<'a> {
    fn new() -> Self {
        Self {
            parts: [""; MAX_LEXICAL_TEXT_PARTS],
            len: 0,
        }
    }

    fn push(&mut self, part: &'a str) {
        assert!(
            self.len < MAX_LEXICAL_TEXT_PARTS,
            "lexical part bound exceeded"
        );
        self.parts[self.len] = part;
        self.len += 1;
    }

    fn push_line(&mut self, value: &'a str) {
        self.push(value);
        self.push("\n");
    }

    pub(crate) fn as_slice(&self) -> &[&'a str] {
        &self.parts[..self.len]
    }

    pub(crate) fn byte_len(&self) -> usize {
        self.as_slice()
            .iter()
            .fold(0usize, |len, part| len.saturating_add(part.len()))
    }
}

/// Borrowed pieces that concatenate byte-for-byte to the legacy full-string
/// representation checked by tests. This keeps fragment content and metadata
/// slices borrowed until native Doc construction without materializing a
/// combined lexical string.
pub(crate) fn lexical_text_parts<'a>(
    content: &'a Content,
    metadata: Option<&'a EntityMetadata>,
) -> LexicalTextParts<'a> {
    match content {
        Content::Text(text) | Content::Code(text) => lexical_text_parts_for_text(text, metadata),
        Content::Image(image) => {
            let mut parts = lexical_metadata_parts(metadata);
            parts.push("[image:");
            parts.push(image.format().as_str());
            parts.push("]");
            parts.push("\n");
            parts
        }
    }
}

fn lexical_text_parts_for_text<'a>(
    text: &'a str,
    metadata: Option<&'a EntityMetadata>,
) -> LexicalTextParts<'a> {
    let mut parts = lexical_metadata_parts(metadata);
    parts.push_line(text);
    parts
}

fn lexical_metadata_parts<'a>(metadata: Option<&'a EntityMetadata>) -> LexicalTextParts<'a> {
    let mut parts = LexicalTextParts::new();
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
                    parts.push_line(value);
                }
            }
            EntityMetadata::Markdown(markdown) => {
                for value in [&markdown.heading, &markdown.scope].into_iter().flatten() {
                    parts.push_line(value);
                }
            }
        }
    }
    parts
}

/// Build borrowed lexical parts directly from an entity-relative fragment range.
/// The content slice lifetime is tied to the owner entity; unlike
/// `slice_fragment_content`, this path never allocates an owned byte-range copy.
pub(crate) fn lexical_fragment_text_parts<'a>(
    entity: &'a Entity,
    fragment: &EntityFragment,
) -> Result<LexicalTextParts<'a>, EngineError> {
    match (fragment.range, entity.content()) {
        (Range::Full, content) => Ok(lexical_text_parts(content, entity.metadata())),
        (Range::Byte(range), Content::Text(text) | Content::Code(text)) => {
            let start = usize::try_from(range.start_offset()).map_err(|_| {
                EngineError::invalid_argument("fragment start offset exceeds platform limits")
            })?;
            let end = usize::try_from(range.end_offset()).map_err(|_| {
                EngineError::invalid_argument("fragment end offset exceeds platform limits")
            })?;
            let selected = slice_text(text, start, end)?;
            Ok(lexical_text_parts_for_text(selected, entity.metadata()))
        }
        _ => Err(EngineError::invalid_argument(
            "fragments use Full or entity-relative byte ranges for text and code; images require Full",
        )),
    }
}

/// Length of one fragment's lexical representation without materializing
/// byte-range content. This follows the same validation and composition path
/// as the borrowed-parts encoder.
pub(crate) fn lexical_fragment_text_len(
    entity: &Entity,
    fragment: &EntityFragment,
) -> Result<usize, EngineError> {
    lexical_fragment_text_parts(entity, fragment).map(|parts| parts.byte_len())
}

/// Length of the lexical representation for the same inputs, without
/// materializing it. Kept in lockstep by an equivalence test over metadata shapes.
#[cfg(test)]
pub(crate) fn lexical_text_len(content: &Content, metadata: Option<&EntityMetadata>) -> usize {
    let mut len = 0usize;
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
                    len = len.saturating_add(value.len()).saturating_add(1);
                }
            }
            EntityMetadata::Markdown(markdown) => {
                for value in [&markdown.heading, &markdown.scope].into_iter().flatten() {
                    len = len.saturating_add(value.len()).saturating_add(1);
                }
            }
        }
    }
    match content {
        Content::Text(text) | Content::Code(text) => {
            len = len.saturating_add(text.len()).saturating_add(1);
        }
        Content::Image(image) => {
            len = len
                .saturating_add("[image:]".len())
                .saturating_add(image.format().as_str().len())
                .saturating_add(1);
        }
    }
    len
}

#[cfg(test)]
pub(crate) fn append_contents(output: &mut String, contents: &[Content]) {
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

/// The fragment's slice of its entity content, borrowed for Full ranges and
/// owned for byte ranges (which are a minority of fragments).
pub(crate) fn slice_fragment_content<'a>(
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
            let selected = slice_text(text, start, end)?.to_owned();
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

#[cfg(test)]
pub(super) fn test_source(
    format: FileFormat,
    relative_path: &str,
    text: &str,
) -> TextSource<'static> {
    TextSource {
        relative_path: crate::domain::SourcePath::new(relative_path).expect("source path"),
        formats: vec![format],
        text: Cow::Owned(text.to_owned()),
    }
}

#[cfg(test)]
pub(super) fn test_metadata(entity: &ExtractedEntity) -> Option<&EntityMetadata> {
    entity.metadata.as_ref()
}

#[cfg(test)]
pub(super) fn test_content(entity: &ExtractedEntity) -> Content {
    entity.content.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_supported_sources_without_confusing_formats_and_reader_capabilities() {
        for (format, expected) in [
            (FileFormat::Rust, Some(SourceKind::Text)),
            (FileFormat::Markdown, Some(SourceKind::Text)),
            (FileFormat::Json, Some(SourceKind::Text)),
            (FileFormat::Png, Some(SourceKind::Image(FileFormat::Png))),
            (FileFormat::Svg, Some(SourceKind::Image(FileFormat::Svg))),
            (FileFormat::Pdf, None),
            (FileFormat::Word, None),
            (FileFormat::Unknown, None),
            (FileFormat::Binary, None),
        ] {
            assert_eq!(source_kind(&[format]), expected);
        }
        let mut source = test_source(
            FileFormat::Json,
            "tsconfig.json",
            "{\"compilerOptions\": {}}",
        );
        source.formats.push(FileFormat::TypeScript);
        assert!(!is_code_source(&source.formats));
        let fragments = extract(&source, ChunkOptions::default()).expect("data extraction");
        assert_eq!(fragments.len(), 1);
        assert_eq!(
            test_content(&fragments[0]),
            Content::Text(source.text.into_owned())
        );
        assert!(test_metadata(&fragments[0]).is_none());
    }

    #[test]
    #[ignore = "synthetic parser/chunking profile; run with the frozen fixture root and hash"]
    fn measure_frozen_extraction_profile_fixture() {
        use std::{fs, time::Instant};

        let root = std::path::PathBuf::from(
            std::env::var("ZG_EXTRACTION_PROFILE_FIXTURE")
                .expect("set ZG_EXTRACTION_PROFILE_FIXTURE to the frozen fixture directory"),
        );
        let expected_hash = std::env::var("ZG_EXTRACTION_PROFILE_SHA256")
            .expect("set ZG_EXTRACTION_PROFILE_SHA256 to the frozen manifest hash");
        let mut fixtures = Vec::new();
        for format_dir in ["rust", "vue", "markdown", "text"] {
            let directory = root.join(format_dir);
            let mut paths = fs::read_dir(&directory)
                .expect("fixture format directory")
                .map(|entry| entry.expect("fixture directory entry").path())
                .collect::<Vec<_>>();
            paths.sort();
            for path in paths {
                let relative = path
                    .strip_prefix(&root)
                    .expect("fixture is under root")
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = fs::read(&path).expect("fixture source");
                let format = match path.extension().and_then(|extension| extension.to_str()) {
                    Some("rs") => FileFormat::Rust,
                    Some("vue") => FileFormat::Vue,
                    Some("md") => FileFormat::Markdown,
                    Some("txt") => FileFormat::Text,
                    extension => panic!("unexpected fixture extension {extension:?}"),
                };
                fixtures.push((relative, bytes, format));
            }
        }
        fixtures.sort_by(|left, right| left.0.cmp(&right.0));
        let mut canonical = Vec::new();
        for (relative, bytes, _) in &fixtures {
            canonical.extend_from_slice(relative.as_bytes());
            canonical.push(0);
            canonical.extend_from_slice(bytes);
            canonical.push(0);
        }
        let actual_hash = crate::utils::sha256_hex(&canonical);
        assert_eq!(
            actual_hash, expected_hash,
            "frozen extraction fixture changed"
        );
        assert_eq!(fixtures.len(), 96);
        eprintln!(
            "EXTRACTION_PROFILE_DATASET sha256={actual_hash} files={}",
            fixtures.len()
        );

        let options = ChunkOptions {
            max_chunk_chars: Some(1_850),
            chunk_overlap_chars: Some(277),
        };
        for (relative, bytes, format) in fixtures {
            let source = TextSource {
                relative_path: crate::domain::SourcePath::new(relative.clone())
                    .expect("fixture source path"),
                formats: vec![format],
                text: Cow::Owned(String::from_utf8(bytes).expect("UTF-8 fixture source")),
            };
            let started = Instant::now();
            let mut profile = ExtractionProfile::default();
            let output = extract_for_indexing(&source, options, &mut profile)
                .expect("profile fixture extraction");
            let total_us = started.elapsed().as_micros();
            assert!(
                !output.fragments.is_empty(),
                "empty extraction for {relative}"
            );
            eprintln!(
                "EXTRACTION_PROFILE_SAMPLE path={relative} format={format:?} source_bytes={} total_us={total_us} parser_us={} parser_calls={} arena_collect_us={} arena_collect_calls={} arena_dp_us={} arena_dp_calls={} ast_walk_us={} ast_walk_calls={} script_scan_us={} script_scan_calls={} code_emit_us={} markdown_structure_us={} markdown_structure_calls={} markdown_emit_us={} text_emit_us={} chunk_us={} chunk_calls={} validate_us={} entities={} fragments={} retained_capacity_bytes={} temporary_capacity_bytes={}",
                source.text.len(),
                profile.parser.as_micros(),
                profile.parser_calls,
                profile.arena_collect.as_micros(),
                profile.arena_collect_calls,
                profile.arena_dp.as_micros(),
                profile.arena_dp_calls,
                profile.code_ast_walk.as_micros(),
                profile.code_ast_walk_calls,
                profile.code_script_scan.as_micros(),
                profile.code_script_scan_calls,
                profile.code_entity_emission.as_micros(),
                profile.markdown_structure.as_micros(),
                profile.markdown_structure_calls,
                profile.markdown_entity_emission.as_micros(),
                profile.text_entity_emission.as_micros(),
                profile.chunking.as_micros(),
                profile.chunking_calls,
                profile.range_validation.as_micros(),
                profile.entities,
                profile.fragments,
                profile.retained_capacity_bytes,
                profile.temporary_capacity_bytes,
            );
        }
    }

    #[test]
    fn profiled_extraction_reports_parser_chunking_and_retained_capacity() {
        let code = test_source(
            FileFormat::Rust,
            "fixture.rs",
            "pub fn harvest() { let fruit = 3; }",
        );
        let mut code_profile = ExtractionProfile::default();
        let code_output = extract_for_indexing(&code, ChunkOptions::default(), &mut code_profile)
            .expect("profile code extraction");
        assert!(!code_output.fragments.is_empty());
        assert!(code_profile.parser > std::time::Duration::ZERO);
        assert!(code_profile.code_ast_walk > std::time::Duration::ZERO);
        assert_eq!(code_profile.arena_collect_calls, 1);
        assert_eq!(code_profile.arena_dp_calls, 1);
        assert!(code_profile.arena_collect > std::time::Duration::ZERO);
        assert!(code_profile.arena_dp > std::time::Duration::ZERO);
        assert!(code_profile.chunking > std::time::Duration::ZERO);
        assert_eq!(code_profile.entities, code_output.fragments.len());
        assert!(code_profile.retained_capacity_bytes > code.text.len());
        assert!(code_profile.temporary_capacity_bytes > 0);

        let markdown = test_source(
            FileFormat::Markdown,
            "fixture.md",
            "# Harvest\n\nFruit from the orchard.\n",
        );
        let mut markdown_profile = ExtractionProfile::default();
        let markdown_output =
            extract_for_indexing(&markdown, ChunkOptions::default(), &mut markdown_profile)
                .expect("profile markdown extraction");
        assert_eq!(markdown_profile.entities, markdown_output.fragments.len());
        assert!(markdown_profile.markdown_structure > std::time::Duration::ZERO);
        assert!(markdown_profile.chunking > std::time::Duration::ZERO);
        assert!(markdown_profile.retained_capacity_bytes > 0);
        assert!(markdown_profile.temporary_capacity_bytes > 0);

        let text = test_source(FileFormat::Text, "fixture.txt", &"word ".repeat(2_000));
        let mut text_profile = ExtractionProfile::default();
        let text_output = extract_for_indexing(&text, ChunkOptions::default(), &mut text_profile)
            .expect("profile text extraction");
        assert!(text_output.fragments.len() > 1);
        assert!(text_profile.chunking > std::time::Duration::ZERO);
        assert!(text_profile.text_entity_emission > std::time::Duration::ZERO);
        assert!(text_profile.retained_capacity_bytes > text.text.len());
        assert!(text_profile.temporary_capacity_bytes > 0);
    }

    #[test]
    fn rejects_invalid_format_sets_without_requiring_file_records() {
        let mut source = test_source(FileFormat::Text, "fixture.txt", "source text");
        for formats in [
            vec![],
            vec![FileFormat::Rust, FileFormat::Rust],
            vec![FileFormat::Markdown, FileFormat::Unknown],
        ] {
            source.formats = formats;
            assert!(extract(&source, ChunkOptions::default()).is_err());
        }
    }
}
