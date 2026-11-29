//! Measurement only: what share of the text embedded for a fragment is its
//! metadata prefix (`symbol: …`, `scope: …`, `signature: …`, `doc: …`)?
//!
//! This module is `#[cfg(test)]` and its single test is `#[ignore]`d; it never
//! changes indexing behaviour and never writes outside stdout. Run it with
//! `cargo test -p zg-engine --lib metadata_share -- --ignored --nocapture`.
//!
//! Environment:
//! - `METADATA_SHARE_ROOT` corpus root (required; the test prints an error
//!   object and returns when it is unset)
//! - `METADATA_SHARE_GLOB` file glob relative to the root (default `**/*.rs`)
//! - `METADATA_SHARE_LIMIT` maximum files (default `400`)
//!
//! Output is one JSON object on a single stdout line prefixed with
//! `METADATA_SHARE_JSON `, so the test harness noise can be filtered out.

use std::{
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
};

use crate::{
    domain::{CodeMetadata, Content, EntityMetadata, FileFormat, Range, SourcePath},
    utils::{slice_text, utf16_len},
};

use super::{
    ChunkOptions, ExtractedEntity, TextSource, extract_for_indexing, vector_content_for_fragment,
};

const MAX_INPUT_TOKENS: usize = 1024;
const DEFAULT_LIMIT: usize = 400;
const CHARS_PER_TOKEN_ESTIMATE: f64 = 1.85;
const SKIPPED_DIRS: &[&str] = &[".git", "node_modules", "obj", "target"];

#[test]
#[ignore = "measurement instrument; needs METADATA_SHARE_ROOT"]
fn metadata_share() {
    let Ok(root) = std::env::var("METADATA_SHARE_ROOT") else {
        print_json(&serde_json::json!({
            "instrument": "extraction::metadata_share",
            "error": "METADATA_SHARE_ROOT is not set",
        }));
        return;
    };
    let glob = std::env::var("METADATA_SHARE_GLOB").unwrap_or_else(|_| "**/*.rs".to_owned());
    let limit = std::env::var("METADATA_SHARE_LIMIT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_LIMIT);
    let root_path = PathBuf::from(&root);
    if !root_path.is_dir() {
        print_json(&serde_json::json!({
            "instrument": "extraction::metadata_share",
            "error": "METADATA_SHARE_ROOT is not a directory",
            "corpus_root": root,
        }));
        return;
    }
    let Ok(glob) = globset::Glob::new(&glob) else {
        print_json(&serde_json::json!({
            "instrument": "extraction::metadata_share",
            "error": "METADATA_SHARE_GLOB is not a valid glob",
        }));
        return;
    };
    let matcher = glob.compile_matcher();
    let mut files = Vec::new();
    collect_files(&root_path, &root_path, &matcher, limit, &mut files);
    files.sort();

    let mut stats = Stats::default();
    for path in &files {
        stats.matched_files += 1;
        let Ok(bytes) = std::fs::read(path) else {
            stats.skipped_unreadable += 1;
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            stats.skipped_non_utf8 += 1;
            continue;
        };
        let Ok(formats) = FileFormat::from_path(path) else {
            stats.skipped_unsupported += 1;
            continue;
        };
        if !super::service::is_code_source(&formats) {
            stats.skipped_unsupported += 1;
            continue;
        }
        let Ok(relative_path) = path.strip_prefix(&root_path) else {
            stats.skipped_unsupported += 1;
            continue;
        };
        let Ok(relative_path) = SourcePath::new(relative_path) else {
            stats.skipped_unsupported += 1;
            continue;
        };
        let source = TextSource {
            relative_path,
            formats,
            text,
        };
        let options = crate::pipelines::indexing::test_index_chunk_options(
            Some(MAX_INPUT_TOKENS),
            Some(&source.text),
        );
        match catch_unwind(AssertUnwindSafe(|| extract_for_indexing(&source, options))) {
            Ok(Ok(output)) => {
                stats.parsed_files += 1;
                record_entities(&output.fragments, options, &mut stats);
            }
            Ok(Err(_)) => stats.extract_errors += 1,
            Err(_) => stats.panics += 1,
        }
    }

    report(&root, &matcher.glob().glob().to_string(), limit, &mut stats);
}

fn collect_files(
    root: &Path,
    directory: &Path,
    matcher: &globset::GlobMatcher,
    limit: usize,
    files: &mut Vec<PathBuf>,
) {
    if files.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut children = entries
        .flatten()
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    children.sort();
    for path in children {
        if files.len() >= limit {
            return;
        }
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            let skipped = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| SKIPPED_DIRS.contains(&name));
            if !skipped {
                collect_files(root, &path, matcher, limit, files);
            }
        } else if metadata.is_file()
            && let Ok(relative) = path.strip_prefix(root)
            && matcher.is_match(relative)
        {
            files.push(path);
        }
    }
}

fn record_entities(entities: &[ExtractedEntity], options: ChunkOptions, stats: &mut Stats) {
    let max_chars = options.max_chunk_chars;
    if let Some(max) = max_chars {
        *stats.chunk_max_chars.entry(max).or_insert(0) += 1;
    }
    for entity in entities {
        stats.entities += 1;
        let chunked = entity.fragments.len() > 1;
        if chunked {
            stats.chunked_entities += 1;
        }
        let symbol_type = symbol_type(entity.metadata.as_ref());
        let (metadata_chars, truncated) = metadata_stats(entity.metadata.as_ref(), max_chars);
        for fragment in &entity.fragments {
            let Some(text) = fragment_text(entity, &fragment.range) else {
                stats.skipped_fragments += 1;
                continue;
            };
            let content_chars = utf16_len(text);
            if content_chars == 0 {
                continue;
            }
            let ratio = metadata_chars as f64 / content_chars as f64;
            stats.fragments += 1;
            stats.metadata_chars.push(metadata_chars);
            stats.content_chars.push(content_chars);
            stats.ratios.push(ratio);
            if chunked {
                stats.chunked_ratios.push(ratio);
            } else {
                stats.single_fragment_ratios.push(ratio);
            }
            if metadata_chars > 0 {
                stats.fragments_with_metadata += 1;
            }
            if truncated {
                stats.truncated_fragments += 1;
            }
            if metadata_chars > content_chars {
                stats.metadata_gt_content += 1;
            }
            let entry = stats.by_symbol_type.entry(symbol_type).or_default();
            entry.fragments += 1;
            entry.metadata_chars.push(metadata_chars);
            entry.content_chars.push(content_chars);
            entry.ratios.push(ratio);
            if metadata_chars > content_chars {
                entry.metadata_gt_content += 1;
            }
        }
    }
}

/// Mirrors `prepare_fragments` in the indexing pipeline: the fragment text is
/// the source slice at the fragment range.
fn fragment_text<'entity>(entity: &'entity ExtractedEntity, range: &Range) -> Option<&'entity str> {
    let text = match &entity.content {
        Content::Text(text) | Content::Code(text) => text.as_str(),
        Content::Image(_) => return None,
    };
    match range {
        Range::Full => Some(text),
        Range::Byte(range) => {
            let start = usize::try_from(range.start_offset()).ok()?;
            let end = usize::try_from(range.end_offset()).ok()?;
            slice_text(text, start, end).ok()
        }
        Range::Text(_) => None,
    }
}

/// Returns the metadata text length the embedding path prepends and whether
/// the `max_chars / 4` metadata budget truncated it.
///
/// `vector_content_for_fragment` is the exact embedding path, so passing empty
/// content turns its result into the metadata line plus one `\n` separator.
fn metadata_stats(metadata: Option<&EntityMetadata>, max_chars: Option<usize>) -> (usize, bool) {
    let Some(metadata) = metadata else {
        return (0, false);
    };
    let empty = Content::Text(String::new());
    let embedded = metadata_prefix_len(&vector_content_for_fragment(
        &empty,
        Some(metadata),
        max_chars,
    ));
    let full = metadata_prefix_len(&vector_content_for_fragment(&empty, Some(metadata), None));
    let truncated = max_chars.is_some_and(|max| full > max / 4);
    (embedded, truncated)
}

fn metadata_prefix_len(contents: &[Content]) -> usize {
    match contents.first() {
        Some(Content::Text(text) | Content::Code(text)) => utf16_len(text).saturating_sub(1),
        _ => 0,
    }
}

fn symbol_type(metadata: Option<&EntityMetadata>) -> &'static str {
    match metadata {
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(kind),
            ..
        })) => kind.as_str(),
        Some(EntityMetadata::Code(_)) => "untyped",
        Some(EntityMetadata::Markdown(_)) => "markdown",
        None => "none",
    }
}

fn report(root: &str, glob: &str, limit: usize, stats: &mut Stats) {
    let metadata = pcts_usize(&mut stats.metadata_chars);
    let content = pcts_usize(&mut stats.content_chars);
    let ratio = pcts_f64(&mut stats.ratios);
    let single = pcts_f64(&mut stats.single_fragment_ratios);
    let chunked = pcts_f64(&mut stats.chunked_ratios);
    let fragment_share = |count: usize| share(count, stats.fragments);

    let mut histogram = serde_json::Map::new();
    for (max, files) in &stats.chunk_max_chars {
        histogram.insert(max.to_string(), serde_json::json!(files));
    }

    let mut by_symbol_type = serde_json::Map::new();
    for (kind, entry) in &stats.by_symbol_type {
        let mut metadata_chars = entry.metadata_chars.clone();
        let mut content_chars = entry.content_chars.clone();
        let mut ratios = entry.ratios.clone();
        by_symbol_type.insert(
            (*kind).to_owned(),
            serde_json::json!({
                "fragments": entry.fragments,
                "metadata_chars_p50": percentile_usize(&mut metadata_chars, 50.0),
                "content_chars_p50": percentile_usize(&mut content_chars, 50.0),
                "ratio_p50": round4(percentile_f64(&mut ratios, 50.0)),
                "metadata_gt_content_share": share(entry.metadata_gt_content, entry.fragments),
            }),
        );
    }

    print_json(&serde_json::json!({
        "instrument": "extraction::metadata_share",
        "units": "utf16_code_units",
        "corpus_root": root,
        "glob": glob,
        "file_limit": limit,
        "files": {
            "matched": stats.matched_files,
            "parsed": stats.parsed_files,
            "skipped_non_utf8": stats.skipped_non_utf8,
            "skipped_unreadable": stats.skipped_unreadable,
            "skipped_unsupported": stats.skipped_unsupported,
            "extract_errors": stats.extract_errors,
            "panics": stats.panics,
        },
        "chunk_options": {
            "max_input_tokens": MAX_INPUT_TOKENS,
            "max_chunk_chars_histogram": histogram,
        },
        "entities": {
            "total": stats.entities,
            "chunked": stats.chunked_entities,
            "single_fragment": stats.entities.saturating_sub(stats.chunked_entities),
        },
        "fragments": {
            "total": stats.fragments,
            "with_metadata": stats.fragments_with_metadata,
            "metadata_truncated": stats.truncated_fragments,
            "metadata_gt_content": stats.metadata_gt_content,
            "metadata_gt_content_share": fragment_share(stats.metadata_gt_content),
            "skipped_unreadable_ranges": stats.skipped_fragments,
        },
        "percentiles": {
            "metadata_chars": metadata.to_json(),
            "content_chars": content.to_json(),
            "ratio": ratio.to_json(),
        },
        "single_fragment_entities": {
            "count": stats.single_fragment_ratios.len(),
            "ratio": single.to_json(),
        },
        "chunked_entities": {
            "count": stats.chunked_ratios.len(),
            "ratio": chunked.to_json(),
        },
        "by_symbol_type": by_symbol_type,
        "estimated_tokens_at_1_85_chars_per_token": {
            "estimate": true,
            "chars_per_token": CHARS_PER_TOKEN_ESTIMATE,
            "metadata_chars_p50": metadata.p50,
            "content_chars_p50": content.p50,
            "metadata_tokens_p50": round2(metadata.p50 as f64 / CHARS_PER_TOKEN_ESTIMATE),
            "content_tokens_p50": round2(content.p50 as f64 / CHARS_PER_TOKEN_ESTIMATE),
            "ratio_p50": ratio.p50,
        },
    }));
}

fn print_json(value: &serde_json::Value) {
    println!(
        "METADATA_SHARE_JSON {}",
        serde_json::to_string(value).expect("metadata share report is serializable")
    );
}

fn share(count: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        round4(count as f64 / total as f64)
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

/// Nearest-rank percentile: `ceil(p / 100 * n)`-th smallest value.
fn percentile_usize(sorted: &mut [usize], percentile: f64) -> usize {
    if sorted.is_empty() {
        return 0;
    }
    sorted.sort_unstable();
    let rank = ((percentile / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn percentile_f64(values: &mut [f64], percentile: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let rank = ((percentile / 100.0) * values.len() as f64).ceil() as usize;
    values[rank.clamp(1, values.len()) - 1]
}

struct Pcts {
    p10: usize,
    p50: usize,
    p90: usize,
    p99: usize,
    max: usize,
}

impl Pcts {
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "p10": self.p10,
            "p50": self.p50,
            "p90": self.p90,
            "p99": self.p99,
            "max": self.max,
        })
    }
}

struct PctsF {
    p10: f64,
    p50: f64,
    p90: f64,
    p99: f64,
    max: f64,
}

impl PctsF {
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "p10": round4(self.p10),
            "p50": round4(self.p50),
            "p90": round4(self.p90),
            "p99": round4(self.p99),
            "max": round4(self.max),
        })
    }
}

fn pcts_usize(values: &mut [usize]) -> Pcts {
    values.sort_unstable();
    Pcts {
        p10: percentile_usize(values, 10.0),
        p50: percentile_usize(values, 50.0),
        p90: percentile_usize(values, 90.0),
        p99: percentile_usize(values, 99.0),
        max: values.last().copied().unwrap_or(0),
    }
}

fn pcts_f64(values: &mut [f64]) -> PctsF {
    values.sort_by(f64::total_cmp);
    PctsF {
        p10: percentile_f64(values, 10.0),
        p50: percentile_f64(values, 50.0),
        p90: percentile_f64(values, 90.0),
        p99: percentile_f64(values, 99.0),
        max: values.last().copied().unwrap_or(0.0),
    }
}

#[derive(Default)]
struct Stats {
    matched_files: usize,
    parsed_files: usize,
    skipped_non_utf8: usize,
    skipped_unreadable: usize,
    skipped_unsupported: usize,
    extract_errors: usize,
    panics: usize,
    entities: usize,
    chunked_entities: usize,
    fragments: usize,
    fragments_with_metadata: usize,
    truncated_fragments: usize,
    metadata_gt_content: usize,
    skipped_fragments: usize,
    metadata_chars: Vec<usize>,
    content_chars: Vec<usize>,
    ratios: Vec<f64>,
    single_fragment_ratios: Vec<f64>,
    chunked_ratios: Vec<f64>,
    chunk_max_chars: BTreeMap<usize, usize>,
    by_symbol_type: BTreeMap<&'static str, TypeStats>,
}

#[derive(Default)]
struct TypeStats {
    fragments: usize,
    metadata_chars: Vec<usize>,
    content_chars: Vec<usize>,
    ratios: Vec<f64>,
    metadata_gt_content: usize,
}
