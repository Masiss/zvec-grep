mod adapter;
mod arena;
mod outline;

pub(crate) use outline::code_outline;

use std::time::Instant;

use tree_sitter::{Language, Parser};

use crate::{
    EngineError,
    domain::{CodeMetadata, Content, EntityMetadata, FileFormat, Range, SymbolType},
    utils::{line_byte_offsets, text_range_from_offsets},
};

use self::adapter::{LanguageAdapter, resolve_adapter};
use self::arena::{Arena, CollectError, MAX_IDX};
use super::{
    ChunkOptions, ExtractedEntity, ExtractionOutput, ExtractionProfile, TextRange, TextSource,
    chunk_options_for_metadata, chunking::text_fragments, text::extract_plain_text_entities,
    validate_formats,
};

thread_local! {
    /// Per-thread parser reuse: `Parser::new` drops the parser's internal
    /// stacks/pools, and re-creating one per file measured ~6% of total
    /// parse time on the subset corpus. Keyed by (format, jsx) because the
    /// TypeScript/TSX grammars differ.
    static PARSER_POOL: std::cell::RefCell<Vec<(FileFormat, bool, Parser)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn take_pooled_parser(format: FileFormat, jsx: bool) -> Parser {
    PARSER_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if let Some(pos) = pool.iter().position(|(pooled_format, pooled_jsx, _)| {
            *pooled_format == format && *pooled_jsx == jsx
        }) {
            pool.swap_remove(pos).2
        } else {
            Parser::new()
        }
    })
}

fn return_pooled_parser(format: FileFormat, jsx: bool, parser: Parser) {
    PARSER_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < 4 {
            pool.push((format, jsx, parser));
        }
    });
}

const DEFAULT_CODE_CHUNK_CHARS: usize = 3_600;
const DEFAULT_CODE_CHUNK_OVERLAP_CHARS: usize = 540;
const COMPONENT_CODE_FORMATS: [FileFormat; 2] = [FileFormat::Vue, FileFormat::Svelte];

pub(super) fn extract_for_indexing(
    source: &TextSource<'_>,
    options: ChunkOptions,
    profile: &mut ExtractionProfile,
) -> Result<ExtractionOutput, EngineError> {
    let jsx = source
        .relative_path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("tsx"));
    extract_code(source, options, jsx, profile).map(|mut output| {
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
    jsx: bool,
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
            .find(|format| resolve_adapter(*format).is_some())
    };
    let Some((adapter, language)) =
        format.and_then(|format| Some((resolve_adapter(format)?, grammar(format, jsx)?)))
    else {
        return Ok(ExtractionOutput {
            fragments: fallback(source, max_chars, overlap_chars, profile),
            graph: None,
        });
    };

    let format = format.expect("resolved adapter implies a format");
    let mut parser = take_pooled_parser(format, jsx);
    if parser.set_language(&language).is_err() {
        return_pooled_parser(format, jsx, parser);
        return Ok(ExtractionOutput {
            fragments: fallback(source, max_chars, overlap_chars, profile),
            graph: None,
        });
    }
    let parse_started = Instant::now();
    let tree = parser.parse(source.text.as_ref(), None);
    return_pooled_parser(format, jsx, parser);
    profile.parser = profile.parser.saturating_add(parse_started.elapsed());
    profile.parser_calls = profile.parser_calls.saturating_add(1);
    let Some(tree) = tree else {
        return Ok(ExtractionOutput {
            fragments: fallback(source, max_chars, overlap_chars, profile),
            graph: None,
        });
    };
    let bytes = source.text.as_bytes();
    let mut entities = Vec::new();
    let walk_started = Instant::now();
    // Arena collect is the single pass that also detects ERROR nodes
    // (syntax errors or grammar mismatch): a tree containing any yields
    // fabricated or partial entities, so fall back to text chunking like
    // the other failures. MISSING-only trees (e.g. a semicolon inserted
    // at EOF) carry no fabricated entities and are still extracted.
    // Collect+DP time is charged inside code_ast_walk.
    let arena = match Arena::collect(tree.root_node(), adapter, profile) {
        Ok(arena) => arena,
        Err(CollectError::HasError) => {
            profile.code_ast_walk = profile.code_ast_walk.saturating_add(walk_started.elapsed());
            profile.code_parse_error_fallbacks =
                profile.code_parse_error_fallbacks.saturating_add(1);
            return Ok(ExtractionOutput {
                fragments: fallback(source, max_chars, overlap_chars, profile),
                graph: None,
            });
        }
    };
    let mut root_breadcrumb: Vec<String> = Vec::new();
    let mut walk_ctx = WalkContext::default();
    let extraction_walk_started = Instant::now();
    walk_arena(
        &arena,
        adapter,
        bytes,
        &mut root_breadcrumb,
        &mut entities,
        profile,
        &mut walk_ctx,
    );
    profile.extraction_walk = profile
        .extraction_walk
        .saturating_add(extraction_walk_started.elapsed());
    profile.code_ast_walk = profile.code_ast_walk.saturating_add(walk_started.elapsed());
    profile.code_ast_walk_calls = profile.code_ast_walk_calls.saturating_add(1);
    profile.record_temporary_capacity(code_entity_capacity_bytes(&entities, entities.capacity()));

    let coverage = (adapter.language() == crate::domain::Language::CSharp)
        .then(|| csharp_coverage_ranges(&entities, &arena));
    let mut output = Vec::new();
    let emission_started = Instant::now();
    for entity in entities {
        append_entity(
            source,
            entity,
            &arena,
            max_chars,
            overlap_chars,
            &mut output,
            profile,
        );
    }
    if let Some(ranges) = coverage {
        append_csharp_gap_entities(
            source,
            &ranges,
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

fn grammar(format: FileFormat, jsx: bool) -> Option<Language> {
    Some(match format {
        FileFormat::C => tree_sitter_c::LANGUAGE.into(),
        FileFormat::Cpp => tree_sitter_cpp::LANGUAGE.into(),
        FileFormat::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
        FileFormat::Go => tree_sitter_go::LANGUAGE.into(),
        FileFormat::Java => tree_sitter_java::LANGUAGE.into(),
        FileFormat::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        FileFormat::Python => tree_sitter_python::LANGUAGE.into(),
        FileFormat::Rust => tree_sitter_rust::LANGUAGE.into(),
        FileFormat::TypeScript if !jsx => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        FileFormat::TypeScript => tree_sitter_typescript::LANGUAGE_TSX.into(),
        _ => return None,
    })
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

#[derive(Debug)]
struct CodeEntity {
    node_idx: u32,
    language: crate::domain::Language,
    name: Option<String>,
    symbol_type: Option<SymbolType>,
    scope: Option<String>,
    signature: Option<String>,
    documentation: Option<String>,
}

fn code_entity_capacity_bytes(entities: &[CodeEntity], vector_capacity: usize) -> usize {
    let mut bytes = vector_capacity.saturating_mul(std::mem::size_of::<CodeEntity>());
    for entity in entities {
        bytes = bytes
            .saturating_add(entity.scope.as_ref().map_or(0, String::capacity))
            .saturating_add(entity.name.as_ref().map_or(0, String::capacity))
            .saturating_add(entity.signature.as_ref().map_or(0, String::capacity))
            .saturating_add(entity.documentation.as_ref().map_or(0, String::capacity));
    }
    bytes
}

/// Per-descent-path facts the walk already knows, threaded down so
/// metadata extractors do not re-climb ancestors the walk has visited:
/// whether the current frame is inside an `export_statement`, the name
/// of the exported variable whose object literal encloses the current
/// frame (scope suffix for JS/TS members), and one preceding-doc entry
/// per descended frame (wrapper-doc cache for extract_doc).
#[derive(Default)]
struct WalkContext {
    in_export: bool,
    exported_name: Option<String>,
    doc_stack: Vec<Option<Option<String>>>,
}

struct SavedWalkCtx {
    in_export: bool,
    exported_name: Option<Option<String>>,
}

fn enter_child_ctx(
    ctx: &mut WalkContext,
    adapter: &LanguageAdapter,
    arena: &Arena,
    source: &[u8],
    node: u32,
    target: u32,
) -> SavedWalkCtx {
    let saved_in_export = ctx.in_export;
    if arena.kind_is_id(node, arena.id_export_statement) {
        ctx.in_export = true;
    }
    let mut saved_exported = None;
    if arena.kind_is_any(target, &[arena.id_object, arena.id_object_expression]) {
        let new_val = if ctx.in_export && arena.kind_is_id(node, arena.id_variable_declarator) {
            arena::extract_name(adapter, arena, node, source)
        } else {
            None
        };
        saved_exported = Some(std::mem::replace(&mut ctx.exported_name, new_val));
    }
    if arena::adapter_is_doc_wrapper(adapter, arena, target) {
        ctx.doc_stack
            .push(Some(arena::preceding_doc(adapter, arena, target, source)));
    } else {
        ctx.doc_stack.push(None);
    }
    SavedWalkCtx {
        in_export: saved_in_export,
        exported_name: saved_exported,
    }
}

fn exit_child_ctx(ctx: &mut WalkContext, saved: SavedWalkCtx) {
    ctx.in_export = saved.in_export;
    if let Some(old) = saved.exported_name {
        ctx.exported_name = old;
    }
    ctx.doc_stack.pop();
}

/// One explicit stack frame of the arena walk, replacing the former
/// recursive `walk_code_node` call. `saved_ctx`/`pushed` describe the
/// descent from the parent frame into this frame's node;
/// `saved_breadcrumb` is a C# file-scoped-namespace swap taken on entry;
/// `pending_swapped` is the breadcrumb to restore in the parent frame
/// once the current child (and its whole subtree) finishes.
struct WalkFrame {
    node: u32,
    next_child: u32,
    functions_only: bool,
    pushed: bool,
    saved_ctx: Option<SavedWalkCtx>,
    saved_breadcrumb: Option<Vec<String>>,
    pending_swapped: Option<Vec<String>>,
}

#[allow(clippy::too_many_arguments)]
fn push_walk_frame(
    stack: &mut Vec<WalkFrame>,
    arena: &Arena,
    adapter: &LanguageAdapter,
    source: &[u8],
    target: u32,
    functions_only: bool,
    pushed: bool,
    saved_ctx: Option<SavedWalkCtx>,
    breadcrumb: &mut Vec<String>,
) {
    // A file-scoped namespace applies to its following siblings in the
    // compilation unit, not to its own children (the grammar keeps the
    // declaration standalone).
    let file_namespace = (adapter.language() == crate::domain::Language::CSharp
        && arena.kind_is_id(target, arena.id_compilation_unit))
    .then(|| {
        let mut found = None;
        let mut child = arena.first_named_child(target);
        while child != MAX_IDX {
            if arena.kind_is_id(child, arena.id_file_scoped_namespace_declaration) {
                if let Some(name) = arena.by_field(child, "name") {
                    found = Some(arena.text(name, source).trim().to_owned());
                    break;
                }
            }
            child = arena.next_named_sibling(child);
        }
        found
    })
    .flatten()
    .filter(|name| !name.is_empty());
    let saved_breadcrumb = file_namespace.map(|name| {
        let saved = std::mem::take(breadcrumb);
        breadcrumb.push(name);
        saved
    });
    stack.push(WalkFrame {
        node: target,
        next_child: arena.first_named_child(target),
        functions_only,
        pushed,
        saved_ctx,
        saved_breadcrumb,
        pending_swapped: None,
    });
}

/// Stackless preorder walk over arena indices, reproducing the former
/// recursive walk's emission and descent decisions exactly.
mod walk;
use walk::*;

mod script_blocks;
use script_blocks::*;

#[cfg(test)]
mod tests;
