mod adapter;
mod outline;
mod script_blocks;
use self::script_blocks::extract_script_blocks;
mod walk;

pub(crate) use outline::code_outline;

use std::time::Instant;

use crate::{
    EngineError,
    domain::{Content, FileFormat},
    utils::line_byte_offsets,
};

use self::walk::{append_csharp_gaps, append_record, records_capacity_bytes};
use super::{
    ChunkOptions, ExtractedEntity, ExtractionOutput, ExtractionProfile, TextSource,
    chunk_options_for_metadata, text::extract_plain_text_entities, validate_formats,
};

const DEFAULT_CODE_CHUNK_CHARS: usize = 3_600;
const DEFAULT_CODE_CHUNK_OVERLAP_CHARS: usize = 540;
const COMPONENT_CODE_FORMATS: [FileFormat; 2] = [FileFormat::Vue, FileFormat::Svelte];

pub(super) fn extract_for_indexing(
    source: &TextSource<'_>,
    options: ChunkOptions,
    profile: &mut ExtractionProfile,
) -> Result<ExtractionOutput, EngineError> {
    extract_code(source, options, profile).map(|mut output| {
        for entity in &mut output.fragments {
            if let Content::Text(text) = &mut entity.content {
                entity.content = Content::Code(std::mem::take(text));
            }
        }
        output
    })
}

fn extract_code(
    source: &TextSource<'_>,
    options: ChunkOptions,
    profile: &mut ExtractionProfile,
) -> Result<ExtractionOutput, EngineError> {
    if !super::service::is_code_source(&source.formats) {
        return Ok(ExtractionOutput {
            fragments: Vec::new(),
            graph: None,
        });
    }
    validate_formats(&source.formats)?;
    let (max_chars, overlap_chars) = resolve_options(options)?;

    if source
        .formats
        .iter()
        .any(|format| COMPONENT_CODE_FORMATS.contains(format))
    {
        let fragments = extract_script_blocks(source, max_chars, overlap_chars, profile)?;
        return if fragments.is_empty() {
            Ok(ExtractionOutput {
                fragments: fallback(source, max_chars, overlap_chars, profile),
                graph: None,
            })
        } else {
            Ok(ExtractionOutput {
                fragments,
                graph: None,
            })
        };
    }

    let format = if source.formats.contains(&FileFormat::Cpp) {
        Some(FileFormat::Cpp)
    } else {
        source
            .formats
            .iter()
            .copied()
            .find(|format| adapter::outline_language(*format).is_some())
    };
    let Some(format) = format else {
        return Ok(ExtractionOutput {
            fragments: fallback(source, max_chars, overlap_chars, profile),
            graph: None,
        });
    };
    let Some(language) = adapter::code_language(format) else {
        return Ok(ExtractionOutput {
            fragments: fallback(source, max_chars, overlap_chars, profile),
            graph: None,
        });
    };

    let parse_started = Instant::now();
    let parsed = adapter::parse(source.text.as_ref(), format);
    profile.parser = profile.parser.saturating_add(parse_started.elapsed());
    profile.parser_calls = profile.parser_calls.saturating_add(1);
    let parsed = match parsed {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            return Ok(ExtractionOutput {
                fragments: fallback(source, max_chars, overlap_chars, profile),
                graph: None,
            });
        }
        Err(_) => {
            profile.code_parse_error_fallbacks =
                profile.code_parse_error_fallbacks.saturating_add(1);
            return Ok(ExtractionOutput {
                fragments: fallback(source, max_chars, overlap_chars, profile),
                graph: None,
            });
        }
    };

    let normalize_started = Instant::now();
    let records = adapter::records(source.text.as_ref(), format, &parsed, language);
    profile.code_ast_walk = profile
        .code_ast_walk
        .saturating_add(normalize_started.elapsed());
    profile.code_ast_walk_calls = profile.code_ast_walk_calls.saturating_add(1);
    profile.record_temporary_capacity(records_capacity_bytes(&records));

    let line_offsets = line_byte_offsets(source.text.as_ref());
    let mut output = Vec::new();
    let emission_started = Instant::now();
    for record in &records {
        append_record(
            source,
            &line_offsets,
            record,
            max_chars,
            overlap_chars,
            &mut output,
            profile,
        )?;
    }
    if format == FileFormat::CSharp {
        append_csharp_gaps(
            source,
            &line_offsets,
            &records,
            max_chars,
            overlap_chars,
            &mut output,
            profile,
        )?;
    }
    profile.code_entity_emission = profile
        .code_entity_emission
        .saturating_add(emission_started.elapsed());
    if output.is_empty() {
        Ok(ExtractionOutput {
            fragments: fallback(source, max_chars, overlap_chars, profile),
            graph: None,
        })
    } else {
        Ok(ExtractionOutput {
            fragments: output,
            graph: None,
        })
    }
}

fn resolve_options(options: ChunkOptions) -> Result<(usize, usize), EngineError> {
    let max_chars = options.max_chunk_chars.unwrap_or(DEFAULT_CODE_CHUNK_CHARS);
    let overlap_chars = options
        .chunk_overlap_chars
        .unwrap_or(DEFAULT_CODE_CHUNK_OVERLAP_CHARS);
    if max_chars == 0 {
        return Err(EngineError::invalid_argument(
            "code extractor requires a positive integer chunk size",
        ));
    }
    if overlap_chars >= max_chars {
        return Err(EngineError::invalid_argument(
            "code extractor requires overlap to be smaller than chunk size",
        ));
    }
    Ok((max_chars, overlap_chars))
}

fn fallback(
    source: &TextSource<'_>,
    max_chars: usize,
    overlap_chars: usize,
    profile: &mut ExtractionProfile,
) -> Vec<ExtractedEntity> {
    extract_plain_text_entities(source, max_chars, overlap_chars, profile)
}

// Keep the module-path visible to tests without exposing internal helpers.
#[allow(dead_code)]
fn _keep_chunk_options_reference() {
    let _ = chunk_options_for_metadata;
}

#[cfg(test)]
mod golden_probe;
#[cfg(test)]
mod tests;
