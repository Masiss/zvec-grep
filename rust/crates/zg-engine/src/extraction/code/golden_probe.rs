use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use serde_json::json;

use crate::domain::{Content, EntityMetadata, FileFormat, Range};
use crate::extraction::service::test_source;
use crate::extraction::{ChunkOptions, ExtractionProfile, extract_for_indexing};

fn parse_format(value: &str) -> FileFormat {
    match value {
        "C" => FileFormat::C,
        "Cpp" => FileFormat::Cpp,
        "CSharp" => FileFormat::CSharp,
        "Go" => FileFormat::Go,
        "Java" => FileFormat::Java,
        "JavaScript" => FileFormat::JavaScript,
        "Python" => FileFormat::Python,
        "Rust" => FileFormat::Rust,
        "TypeScript" => FileFormat::TypeScript,
        "Vue" => FileFormat::Vue,
        "Svelte" => FileFormat::Svelte,
        other => panic!("unsupported format {other}"),
    }
}

fn format_for_file(relative: &str, default_format: FileFormat) -> FileFormat {
    let extension = Path::new(relative)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "vue" => FileFormat::Vue,
        "svelte" => FileFormat::Svelte,
        "ts" | "tsx" | "mts" | "cts" => FileFormat::TypeScript,
        "js" | "jsx" | "mjs" | "cjs" => FileFormat::JavaScript,
        "py" | "pyi" => FileFormat::Python,
        "go" => FileFormat::Go,
        "java" => FileFormat::Java,
        "cs" => FileFormat::CSharp,
        "rs" => FileFormat::Rust,
        "c" | "h" if matches!(default_format, FileFormat::C | FileFormat::Cpp) => default_format,
        "c" => FileFormat::C,
        "h" | "hh" | "hpp" | "hxx" | "cc" | "cpp" | "cxx" => FileFormat::Cpp,
        _ => default_format,
    }
}

fn range_bytes(range: &Range) -> (usize, usize) {
    match range {
        Range::Text(range) => (range.start_byte_offset(), range.end_byte_offset()),
        _ => (0, 0),
    }
}

#[test]
#[ignore = "external golden dump; set GOLDEN_ROOT, GOLDEN_FORMAT, GOLDEN_OUT"]
fn golden_probe_dump() {
    let root = std::env::var("GOLDEN_ROOT").expect("GOLDEN_ROOT");
    let format = parse_format(&std::env::var("GOLDEN_FORMAT").expect("GOLDEN_FORMAT"));
    let out_path = std::env::var("GOLDEN_OUT").expect("GOLDEN_OUT");
    let root = Path::new(&root);
    let selection = std::fs::read_to_string(root.join("selection.tsv")).expect("selection.tsv");
    let out_file = File::create(&out_path).expect("create golden out");
    let mut out = BufWriter::new(out_file);
    let mut files = 0usize;
    let mut parse_errors = 0usize;
    let mut total_fragments = 0usize;
    let mut total_symbols = 0usize;
    for line in selection.lines() {
        if line.is_empty() {
            continue;
        }
        let relative = line.split('\t').next().expect("selection path");
        let path = root.join(relative);
        let bytes =
            std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let text = String::from_utf8_lossy(&bytes);
        let file_format = format_for_file(relative, format);
        let source = test_source(file_format, relative, &text);
        let mut profile = ExtractionProfile::default();
        let output = extract_for_indexing(&source, ChunkOptions::default(), &mut profile)
            .unwrap_or_else(|error| panic!("{}: {error:?}", path.display()));
        let mut symbols = 0usize;
        for entity in &output.fragments {
            total_fragments += 1;
            let Some(EntityMetadata::Code(meta)) = &entity.metadata else {
                continue;
            };
            symbols += 1;
            total_symbols += 1;
            let (start, end) = range_bytes(&entity.source_range);
            let content_bytes = match &entity.content {
                Content::Text(text) | Content::Code(text) => text.len(),
                _ => 0,
            };
            writeln!(
                out,
                "{}",
                json!({
                    "type": "entity",
                    "file": relative,
                    "symbol_type": meta.symbol_type.map(|kind| format!("{kind:?}")),
                    "name": meta.symbol_name,
                    "scope": meta.scope,
                    "signature": meta.signature,
                    "documentation": meta.documentation,
                    "start": start,
                    "end": end,
                    "content_bytes": content_bytes,
                })
            )
            .unwrap();
        }
        files += 1;
        parse_errors += profile.code_parse_error_fallbacks;
        writeln!(
            out,
            "{}",
            json!({
                "type": "file",
                "file": relative,
                "source_bytes": bytes.len(),
                "fragments": output.fragments.len(),
                "symbols": symbols,
                "parse_error_fallbacks": profile.code_parse_error_fallbacks,
            })
        )
        .unwrap();
    }
    out.flush().unwrap();
    println!(
        "files={files} parse_error_fallbacks={parse_errors} fragments={total_fragments} symbols={total_symbols} out={out_path}"
    );
}

#[test]
#[ignore = "external extraction benchmark; set BENCH_ROOT, BENCH_FORMAT, BENCH_OUT"]
fn extraction_bench_probe() {
    use std::time::Instant;

    let root = std::env::var("BENCH_ROOT").expect("BENCH_ROOT");
    let format = parse_format(&std::env::var("BENCH_FORMAT").expect("BENCH_FORMAT"));
    let out_path = std::env::var("BENCH_OUT").expect("BENCH_OUT");
    let root = Path::new(&root);
    let selection = std::fs::read_to_string(root.join("selection.tsv")).expect("selection.tsv");
    let mut profile = ExtractionProfile::default();
    let mut files = 0usize;
    let mut source_bytes = 0usize;
    let mut fragments = 0usize;
    let mut symbols = 0usize;
    let mut metadata_missing = 0usize;
    let started = Instant::now();
    for line in selection.lines() {
        if line.is_empty() {
            continue;
        }
        let relative = line.split('\t').next().expect("selection path");
        let bytes = std::fs::read(root.join(relative))
            .unwrap_or_else(|error| panic!("{relative}: {error}"));
        source_bytes += bytes.len();
        let text = String::from_utf8_lossy(&bytes);
        let file_format = format_for_file(relative, format);
        let source = test_source(file_format, relative, &text);
        let output = extract_for_indexing(&source, ChunkOptions::default(), &mut profile)
            .unwrap_or_else(|error| panic!("{relative}: {error:?}"));
        files += 1;
        for entity in &output.fragments {
            fragments += 1;
            if matches!(&entity.metadata, Some(EntityMetadata::Code(_))) {
                symbols += 1;
            } else {
                metadata_missing += 1;
            }
        }
    }
    let wall_micros = started.elapsed().as_micros().try_into().unwrap_or(u64::MAX);
    let millis =
        |duration: std::time::Duration| duration.as_micros().try_into().unwrap_or(u64::MAX);
    let summary = json!({
        "root": root,
        "format": format!("{format:?}"),
        "files": files,
        "source_bytes": source_bytes,
        "fragments": fragments,
        "symbols": symbols,
        "metadata_missing": metadata_missing,
        "wall_micros": wall_micros,
        "profile": {
            "parser_micros": millis(profile.parser),
            "code_ast_walk_micros": millis(profile.code_ast_walk),
            "code_script_scan_micros": millis(profile.code_script_scan),
            "code_entity_emission_micros": millis(profile.code_entity_emission),
            "chunking_micros": millis(profile.chunking),
            "parser_calls": profile.parser_calls,
            "code_parse_error_fallbacks": profile.code_parse_error_fallbacks,
            "code_ast_walk_calls": profile.code_ast_walk_calls,
            "code_script_scan_calls": profile.code_script_scan_calls,
            "chunking_calls": profile.chunking_calls,
            "retained_capacity_bytes": profile.retained_capacity_bytes,
            "temporary_capacity_bytes": profile.temporary_capacity_bytes,
        }
    });
    std::fs::write(&out_path, format!("{summary}\n")).expect("write bench summary");
    println!("{summary}");
}
