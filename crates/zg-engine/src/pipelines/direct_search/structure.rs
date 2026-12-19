use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use crate::{
    api::context::result::{StructureEnrichmentDiagnostics, StructureEnrichmentSource},
    domain::{
        CodeMetadata, EntityMetadata, FileCategory, FileFormat, MarkdownMetadata, Range,
        SourcePath, TextRange,
    },
    extraction::{ChunkOptions, ExtractedEntity, TextSource, extract},
    utils::{decode_text, line_byte_offsets},
};

use crate::lexical::types::LexicalMatch;

pub(crate) struct StructureEnrichmentResult {
    pub items: Vec<EnrichedLexicalMatch>,
    pub diagnostics: StructureEnrichmentDiagnostics,
}

pub(crate) struct EnrichedLexicalMatch {
    pub matched: LexicalMatch,
    pub container: Option<LexicalContainer>,
}

pub(crate) struct LexicalContainer {
    pub range: Range,
    pub entity_range: Range,
    pub metadata: Option<EntityMetadata>,
}

struct StructuralFragment {
    entity_index: usize,
    entity_range: Range,
    range: Range,
}

struct StructuralSource {
    fragments: Vec<StructuralFragment>,
    metadata: HashMap<usize, EntityMetadata>,
}

pub(crate) fn enrich_lexical_matches_with_structure(
    root: &Path,
    items: Vec<LexicalMatch>,
    max_file_size_bytes: Option<u64>,
    file_limit: usize,
) -> StructureEnrichmentResult {
    let matched_files = unique_lexical_file_paths(&items);
    let mut sources_by_file = HashMap::new();
    let mut parsed_files = 0;
    for path in matched_files.iter().take(file_limit) {
        let source = parse_structural_source(root, path, max_file_size_bytes);
        if source.is_some() {
            parsed_files += 1;
        }
        sources_by_file.insert(path.clone(), source);
    }

    let mut enriched_items = 0;
    let mut enriched_files = HashSet::new();
    let mut enriched = Vec::with_capacity(items.len());
    for item in unique_lexical_matches(items) {
        let container = if let Some(source) = sources_by_file
            .get(item.absolute_path())
            .and_then(Option::as_ref)
            && let Some(container) = smallest_containing_fragment(
                source,
                item.excerpt_range.as_ref().unwrap_or(&item.range),
            ) {
            enriched_items += 1;
            enriched_files.insert(item.absolute_path().to_path_buf());
            Some(LexicalContainer {
                range: container.range,
                entity_range: container.entity_range,
                metadata: source.metadata.get(&container.entity_index).cloned(),
            })
        } else {
            None
        };
        enriched.push(EnrichedLexicalMatch {
            matched: item,
            container,
        });
    }

    let matched_count = matched_files.len();
    StructureEnrichmentResult {
        items: enriched,
        diagnostics: StructureEnrichmentDiagnostics {
            source: StructureEnrichmentSource::StructuralExtraction,
            file_limit,
            matched_files: matched_count,
            parsed_files,
            enriched_files: enriched_files.len(),
            enriched_items,
            skipped_files: matched_count.saturating_sub(parsed_files),
            truncated: matched_count > file_limit,
        },
    }
}

pub(super) fn lexical_matches_without_structure(
    items: Vec<LexicalMatch>,
) -> impl Iterator<Item = EnrichedLexicalMatch> {
    unique_lexical_matches(items).map(|matched| EnrichedLexicalMatch {
        matched,
        container: None,
    })
}

fn unique_lexical_matches(mut items: Vec<LexicalMatch>) -> impl Iterator<Item = LexicalMatch> {
    // Keep first-hit order and every coordinate field while storing each path only once.
    let mut seen: HashMap<PathBuf, HashSet<TextRange>> = HashMap::new();
    items.retain(|item| {
        if let Some(ranges) = seen.get_mut(item.absolute_path()) {
            ranges.insert(item.range)
        } else {
            seen.insert(
                item.absolute_path().to_path_buf(),
                HashSet::from([item.range]),
            );
            true
        }
    });
    // Reuse the input allocation and let the final collector reserve the exact hit count.
    items.into_iter().enumerate().map(|(index, mut item)| {
        item.rank = index + 1;
        item
    })
}

fn unique_lexical_file_paths(items: &[LexicalMatch]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter(|item| seen.insert(item.absolute_path()))
        .map(|item| item.absolute_path().to_path_buf())
        .collect()
}

fn parse_structural_source(
    root: &Path,
    absolute_path: &Path,
    explicit_max_size: Option<u64>,
) -> Option<StructuralSource> {
    // Direct lexical searches may target a single file or files outside the requested root.
    // Use the filename as the relative path when the requested root is not a parent.
    let relative_path = match absolute_path.strip_prefix(root) {
        Ok(relative) if !relative.as_os_str().is_empty() => relative,
        _ => Path::new(absolute_path.file_name()?),
    };
    let metadata = fs::metadata(absolute_path).ok()?;
    if !metadata.is_file() || metadata.len() == 0 {
        return None;
    }
    let formats = FileFormat::from_path(absolute_path).ok()?;
    let code = formats
        .iter()
        .any(|format| format.categories().contains(&FileCategory::Code));
    let markdown = formats.contains(&FileFormat::Markdown);
    if !code && !markdown {
        return None;
    }
    let maximum = explicit_max_size.unwrap_or(if code { 1_048_576 } else { 268_435_456 });
    if metadata.len() > maximum {
        return None;
    }
    let bytes = fs::read(absolute_path).ok()?;
    let text = decode_text(&bytes, true)?.into_owned();
    let source = TextSource {
        relative_path: SourcePath::new(relative_path).ok()?,
        formats,
        text: std::borrow::Cow::Owned(text),
    };
    let entities = extract(&source, ChunkOptions::default()).ok()?;
    let structural = collect_structural_fragments(entities);
    if structural.fragments.is_empty() {
        return None;
    }
    Some(structural)
}

fn collect_structural_fragments(entities: Vec<ExtractedEntity>) -> StructuralSource {
    let mut metadata = HashMap::new();
    let mut fragments = Vec::new();
    for entity in entities {
        let Some(value) = entity.metadata else {
            continue;
        };
        metadata.insert(entity.index, value);
        // The full entity remains a structural container for matches spanning
        // several retrieval ranges. It does not create a retrieval fragment.
        fragments.push(StructuralFragment {
            entity_index: entity.index,
            entity_range: entity.source_range,
            range: entity.source_range,
        });
        let (crate::domain::Content::Text(content) | crate::domain::Content::Code(content)) =
            &entity.content
        else {
            continue;
        };
        let line_offsets = line_byte_offsets(content);
        for fragment in entity.fragments {
            let (Range::Text(source_range), Range::Byte(local_range)) =
                (entity.source_range, fragment.range)
            else {
                continue;
            };
            let (Ok(start), Ok(end)) = (
                usize::try_from(local_range.start_offset()),
                usize::try_from(local_range.end_offset()),
            ) else {
                continue;
            };
            let Ok(range) =
                crate::domain::text_range_from_offsets(content, &line_offsets, start, end)
                    .and_then(|local| crate::domain::map_text_range(local, source_range))
            else {
                continue;
            };
            fragments.push(StructuralFragment {
                entity_index: entity.index,
                entity_range: entity.source_range,
                range: Range::Text(range),
            });
        }
    }
    StructuralSource {
        fragments,
        metadata,
    }
}

fn smallest_containing_fragment<'fragment>(
    source: &'fragment StructuralSource,
    inner: &TextRange,
) -> Option<&'fragment StructuralFragment> {
    source
        .fragments
        .iter()
        .filter(|fragment| match fragment.range {
            Range::Text(_) => fragment
                .range
                .contains(&Range::Text(*inner))
                .expect("text ranges have the same kind"),
            _ => false,
        })
        .min_by(|left, right| compare_fragment_container(source, left, right))
}

fn compare_fragment_container(
    source: &StructuralSource,
    left: &StructuralFragment,
    right: &StructuralFragment,
) -> std::cmp::Ordering {
    fragment_byte_span(left)
        .cmp(&fragment_byte_span(right))
        .then_with(|| {
            metadata_specificity(source.metadata.get(&right.entity_index)).cmp(
                &metadata_specificity(source.metadata.get(&left.entity_index)),
            )
        })
        .then_with(|| left.entity_index.cmp(&right.entity_index))
}

fn fragment_byte_span(fragment: &StructuralFragment) -> usize {
    match &fragment.range {
        Range::Text(range) => range
            .end_byte_offset()
            .saturating_sub(range.start_byte_offset()),
        _ => usize::MAX,
    }
}

fn metadata_specificity(metadata: Option<&EntityMetadata>) -> u8 {
    match metadata {
        Some(EntityMetadata::Code(CodeMetadata { symbol_name, .. })) => {
            if symbol_name.is_some() {
                2
            } else {
                1
            }
        }
        Some(EntityMetadata::Markdown(MarkdownMetadata { heading, .. })) => {
            u8::from(heading.is_some())
        }
        None => 0,
    }
}

#[cfg(test)]
mod tests;
