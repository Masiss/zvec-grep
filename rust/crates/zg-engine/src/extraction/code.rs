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
        if let Some(pos) = pool
            .iter()
            .position(|(pooled_format, pooled_jsx, _)| *pooled_format == format && *pooled_jsx == jsx)
        {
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
    let arena = match Arena::collect(tree.root_node(), adapter) {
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
    walk_arena(
        &arena,
        adapter,
        bytes,
        &mut root_breadcrumb,
        &mut entities,
        profile,
        &mut walk_ctx,
    );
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
    if arena.kind_is(node, "export_statement") {
        ctx.in_export = true;
    }
    let mut saved_exported = None;
    if matches!(arena.kind_str(target), "object" | "object_expression") {
        let new_val = if ctx.in_export && arena.kind_is(node, "variable_declarator") {
            arena::extract_name(adapter, arena, node, source)
        } else {
            None
        };
        saved_exported = Some(std::mem::replace(&mut ctx.exported_name, new_val));
    }
    if arena::adapter_is_doc_wrapper(adapter, arena, target) {
        ctx.doc_stack.push(Some(arena::preceding_doc(adapter, arena, target, source)));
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
        && arena.kind_is(target, "compilation_unit"))
        .then(|| {
            let mut found = None;
            let mut child = arena.first_named_child(target);
            while child != MAX_IDX {
                if arena.kind_is(child, "file_scoped_namespace_declaration") {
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
fn walk_arena(
    arena: &Arena,
    adapter: &LanguageAdapter,
    source: &[u8],
    breadcrumb: &mut Vec<String>,
    out: &mut Vec<CodeEntity>,
    profile: &mut ExtractionProfile,
    ctx: &mut WalkContext,
) {
    let mut stack: Vec<WalkFrame> = Vec::new();
    push_walk_frame(&mut stack, arena, adapter, source, 0, false, false, None, breadcrumb);
    loop {
        let Some(frame) = stack.last() else { break };
        let frame_node = frame.node;
        let frame_functions_only = frame.functions_only;
        let child = frame.next_child;
        if child == MAX_IDX {
            let frame = stack.pop().expect("last frame");
            if let Some(saved) = frame.saved_breadcrumb {
                let _ = std::mem::take(breadcrumb);
                *breadcrumb = saved;
            }
            if let Some(saved_ctx) = frame.saved_ctx {
                exit_child_ctx(ctx, saved_ctx);
            }
            if frame.pushed {
                breadcrumb.pop();
            }
            if let Some(parent) = stack.last_mut()
                && let Some(swapped) = parent.pending_swapped.take()
            {
                *breadcrumb = swapped;
            }
            continue;
        }
        stack.last_mut().expect("last frame").next_child = arena.next_named_sibling(child);

        // The file-scoped namespace declaration itself keeps the ambient
        // breadcrumb; restore the file stack when this child finishes.
        if arena.kind_is(child, "file_scoped_namespace_declaration") {
            let saved_snapshot = stack.last().and_then(|frame| frame.saved_breadcrumb.clone());
            if let Some(saved) = saved_snapshot {
                let file_stack = std::mem::take(breadcrumb);
                breadcrumb.clone_from(&saved);
                stack.last_mut().expect("last frame").pending_swapped = Some(file_stack);
            }
        }

        // The scan timer measures the arena child-range need check; all
        // field lookups below scan the child's sibling range on demand.
        let scan_started = Instant::now();
        let scan_needed = arena.needs_scan(child);
        profile.code_walk_scan = profile
            .code_walk_scan
            .saturating_add(scan_started.elapsed());
        let kind_started = Instant::now();
        // JS facts are computed once here and shared by should-index,
        // classify and resolve instead of each re-scanning the subtree.
        let (has_function, exported) = if matches!(
            adapter.language(),
            crate::domain::Language::JavaScript | crate::domain::Language::TypeScript
        ) && scan_needed
        {
            let exported = if arena.kind_is(child, "variable_declarator") && ctx.in_export {
                arena::exported_object_entities(adapter, arena, child)
            } else {
                Vec::new()
            };
            let has_function = matches!(
                arena.kind_str(child),
                "pair" | "field_definition" | "public_field_definition" | "variable_declarator"
            ) && arena::has_function_value(arena, child);
            (has_function, exported)
        } else {
            (false, Vec::new())
        };
        let js_facts_elapsed = kind_started.elapsed();
        profile.code_walk_js_facts = profile
            .code_walk_js_facts
            .saturating_add(js_facts_elapsed);
        let is_scope = scan_needed && arena::is_scope(adapter, arena, child);
        let is_entity = scan_needed
            && arena::is_entity(
                adapter,
                arena,
                child,
                has_function,
                !exported.is_empty(),
                ctx.exported_name.is_some(),
            );
        // code_walk_kind excludes the js_facts subset recorded above, so
        // kind + js_facts == the whole kind_started span without double
        // counting.
        profile.code_walk_kind = profile
            .code_walk_kind
            .saturating_add(kind_started.elapsed().saturating_sub(js_facts_elapsed));
        let resolve_started = Instant::now();
        let resolved_entities =
            is_entity.then(|| arena::resolve_entities(adapter, arena, child, &exported));
        profile.code_walk_resolve = profile
            .code_walk_resolve
            .saturating_add(resolve_started.elapsed());
        let mut child_name: Option<String> = None;
        let mut child_name_captured = false;
        // Remapped JS members take their scope suffix from the exported
        // variable itself; capture its name once here (the per-entity
        // ancestor climb this replaces ran per emitted member).
        let child_exported_name: Option<String> = if exported.is_empty() {
            None
        } else {
            let name = arena::extract_name(adapter, arena, child, source);
            child_name.clone_from(&name);
            child_name_captured = true;
            name
        };
        if let Some(resolved) = &resolved_entities {
            for &entity in resolved {
                // `entity` may be a descendant of `child` (remapped); its
                // facts come from its own arena links/DP flags.
                let entity_started = Instant::now();
                let entity_has_function = if entity == child {
                    has_function
                } else {
                    arena::has_function_value(arena, entity)
                };
                let symbol_type = arena::classify(adapter, arena, entity, entity_has_function);
                profile.code_walk_classify = profile
                    .code_walk_classify
                    .saturating_add(entity_started.elapsed());
                // Inside a non-scope entity's body only nested functions are
                // emitted; locals (values, types) stay unexpanded. Entering
                // a scope resets this restriction for its interior.
                if frame_functions_only && symbol_type != Some(SymbolType::Function) {
                    continue;
                }
                let extractor_started = Instant::now();
                let name_started = Instant::now();
                let name = arena::extract_name(adapter, arena, entity, source);
                let mut sub_name = name_started.elapsed();
                if entity == child {
                    child_name = name.clone();
                    child_name_captured = true;
                }
                // Join the scope string at emission instead of cloning the
                // whole breadcrumb Vec<String> per entity.
                let suffix_started = Instant::now();
                let entity_exported_name: Option<&str> = if entity == child {
                    ctx.exported_name.as_deref()
                } else {
                    child_exported_name
                        .as_deref()
                        .or(ctx.exported_name.as_deref())
                };
                let suffix = arena::scope_suffix(
                    adapter,
                    arena,
                    entity,
                    source,
                    breadcrumb,
                    entity_exported_name,
                );
                let scope = if breadcrumb.is_empty() && suffix.is_empty() {
                    None
                } else {
                    let parts = breadcrumb.len() + suffix.len();
                    let capacity = breadcrumb
                        .iter()
                        .chain(suffix.iter())
                        .map(String::len)
                        .sum::<usize>()
                        + 2 * parts.saturating_sub(1);
                    let mut joined = String::with_capacity(capacity);
                    for (index, part) in breadcrumb.iter().chain(suffix.iter()).enumerate() {
                        if index > 0 {
                            joined.push_str("::");
                        }
                        joined.push_str(part);
                    }
                    Some(joined)
                };
                let mut sub_suffix = suffix_started.elapsed();
                let signature_started = Instant::now();
                let signature = arena::extract_signature(adapter, arena, entity, source);
                let mut sub_signature = signature_started.elapsed();
                let doc_started = Instant::now();
                let documentation = if entity == child {
                    arena::extract_doc_ctx(adapter, arena, entity, source, Some(&ctx.doc_stack))
                } else {
                    arena::extract_doc_ctx(adapter, arena, entity, source, None)
                };
                let mut sub_doc = doc_started.elapsed();
                out.push(CodeEntity {
                    node_idx: entity,
                    language: adapter.language(),
                    name,
                    symbol_type,
                    scope,
                    signature,
                    documentation,
                });
                // Disjoint accounting: sub-buckets are recorded once, from
                // durations accumulated above, and the parent bucket takes
                // only the residual (scope join + struct push) so the child
                // metrics never sum beyond their parent.
                let extractor_total = extractor_started.elapsed();
                profile.code_walk_name = profile.code_walk_name.saturating_add(sub_name);
                profile.code_walk_suffix =
                    profile.code_walk_suffix.saturating_add(sub_suffix);
                profile.code_walk_signature =
                    profile.code_walk_signature.saturating_add(sub_signature);
                profile.code_walk_doc = profile.code_walk_doc.saturating_add(sub_doc);
                let sub_total = sub_name + sub_suffix + sub_signature + sub_doc;
                profile.code_walk_extractors = profile
                    .code_walk_extractors
                    .saturating_add(extractor_total.saturating_sub(sub_total));
                let _ = (&mut sub_name, &mut sub_suffix, &mut sub_signature, &mut sub_doc);
            }
        }

        if is_scope {
            if !child_name_captured {
                child_name = arena::extract_name(adapter, arena, child, source);
            }
            let pushed = child_name.is_some();
            if let Some(name) = child_name {
                breadcrumb.push(name);
            }
            let target = arena::enter_scope_node(adapter, arena, child);
            let saved_ctx = enter_child_ctx(ctx, adapter, arena, source, frame_node, target);
            push_walk_frame(&mut stack, arena, adapter, source, target, false, pushed, Some(saved_ctx), breadcrumb);
        } else if is_entity {
            // Entities that are not scopes (methods, functions) can still
            // contain nested entities (C# local functions, nested defs).
            // Descend with the breadcrumb extended by this entity's name,
            // unless resolve_entities remapped this node to descendant
            // entities (C# field declarators, JS exported-object members):
            // those are already emitted above and descending would
            // re-emit them.
            let remapped = resolved_entities
                .as_deref()
                .is_some_and(|resolved| resolved.len() != 1 || resolved[0] != child);
            if !remapped {
                if !child_name_captured {
                    child_name = arena::extract_name(adapter, arena, child, source);
                }
                let pushed = child_name.is_some();
                if let Some(name) = child_name {
                    breadcrumb.push(name);
                }
                let target = arena::entity_descent_node(adapter, arena, child);
                let saved_ctx = enter_child_ctx(ctx, adapter, arena, source, frame_node, target);
                push_walk_frame(&mut stack, arena, adapter, source, target, true, pushed, Some(saved_ctx), breadcrumb);
            } else if let Some(parent) = stack.last_mut()
                && let Some(swapped) = parent.pending_swapped.take()
            {
                *breadcrumb = swapped;
            }
        } else {
            let saved_ctx = enter_child_ctx(ctx, adapter, arena, source, frame_node, child);
            push_walk_frame(&mut stack, arena, adapter, source, child, frame_functions_only, false, Some(saved_ctx), breadcrumb);
        }
    }
}


/// Whole-declaration spans used to decide which C# source bytes are not covered.
/// Field declarators and namespace name nodes are resolved entities; their
/// enclosing declarations carry the actual source text.
fn csharp_coverage_ranges(entities: &[CodeEntity], arena: &Arena) -> Vec<(usize, usize)> {
    let mut ranges = entities
        .iter()
        .map(|entity| {
            let idx = entity.node_idx;
            let range_of = |node_idx: u32| {
                let node = arena.node(node_idx);
                (node.start_byte as usize, node.end_byte as usize)
            };
            if matches!(arena.kind_str(idx), "identifier" | "qualified_name")
                && arena.parent(idx).is_some_and(|parent| {
                    matches!(
                        arena.kind_str(parent),
                        "namespace_declaration" | "file_scoped_namespace_declaration"
                    )
                })
            {
                // A block namespace entity carries only its name; covering its body
                // would hide comments/usings inside it without indexing them. Cover
                // the declaration header instead and let gaps cover the rest.
                return arena.parent(idx).map_or_else(
                    || range_of(idx),
                    |parent| {
                        if arena.kind_is(parent, "namespace_declaration") {
                            let end = arena
                                .by_field(parent, "body")
                                .map_or_else(|| range_of(parent).1, |body| range_of(body).0);
                            (range_of(parent).0, end)
                        } else {
                            range_of(parent)
                        }
                    },
                );
            }
            let node_idx = if arena.kind_is(idx, "variable_declarator") {
                arena
                    .parent(idx)
                    .and_then(|declaration| arena.parent(declaration))
                    .filter(|holder| {
                        matches!(
                            arena.kind_str(*holder),
                            "field_declaration" | "event_field_declaration"
                        )
                    })
                    .or_else(|| arena.parent(idx))
                    .unwrap_or(idx)
            } else {
                idx
            };
            range_of(node_idx)
        })
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        if start >= end {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    merged
}

fn append_csharp_gap_entities(
    source: &TextSource<'_>,
    covered: &[(usize, usize)],
    max_chars: usize,
    overlap_chars: usize,
    output: &mut Vec<ExtractedEntity>,
    profile: &mut ExtractionProfile,
) -> Result<(), EngineError> {
    let line_offsets = line_byte_offsets(&source.text);
    let mut cursor = 0;
    for (start, end) in covered
        .iter()
        .copied()
        .chain([(source.text.len(), source.text.len())])
    {
        if cursor < start {
            append_gap(
                source,
                &line_offsets,
                cursor,
                start,
                max_chars,
                overlap_chars,
                output,
                profile,
            )?;
        }
        cursor = cursor.max(end);
    }
    Ok(())
}

fn append_gap(
    source: &TextSource<'_>,
    line_offsets: &[usize],
    start: usize,
    end: usize,
    max_chars: usize,
    overlap_chars: usize,
    output: &mut Vec<ExtractedEntity>,
    profile: &mut ExtractionProfile,
) -> Result<(), EngineError> {
    let raw = crate::utils::slice_text(&source.text, start, end)?;
    let Some(first) = raw.find(|character: char| !character.is_whitespace()) else {
        return Ok(());
    };
    if raw
        .chars()
        .all(|character| character.is_whitespace() || matches!(character, '{' | '}' | ';' | ','))
    {
        return Ok(());
    }
    let last = raw
        .char_indices()
        .rfind(|(_, character)| !character.is_whitespace())
        .map_or(first, |(offset, character)| offset + character.len_utf8());
    let trimmed_start = start + first;
    let trimmed_end = start + last;
    let range = text_range_from_offsets(&source.text, line_offsets, trimmed_start, trimmed_end)?;
    let content = crate::utils::slice_text(&source.text, trimmed_start, trimmed_end)?.to_owned();
    output.push(ExtractedEntity {
        index: output.len(),
        source_range: Range::Text(range),
        fragments: {
            let chunk_started = Instant::now();
            let fragments = text_fragments(&content, max_chars, overlap_chars);
            profile.record_chunking(chunk_started.elapsed());
            fragments
        },
        content: Content::Code(content),
        metadata: None,
    });
    Ok(())
}

fn append_entity(
    source: &TextSource<'_>,
    entity: CodeEntity,
    arena: &Arena,
    max_chars: usize,
    overlap_chars: usize,
    output: &mut Vec<ExtractedEntity>,
    profile: &mut ExtractionProfile,
) {
    let node_idx = entity.node_idx;
    let metadata = code_entity_metadata(entity);
    let (content_max, content_overlap) =
        chunk_options_for_metadata(max_chars, overlap_chars, Some(&metadata));
    let node = arena.node(node_idx);
    let range = TextRange::from_coordinates(
        node.start_byte as usize,
        node.end_byte as usize,
        node.start_row as usize + 1,
        node.end_row as usize + 1,
        node.start_col as usize,
        node.end_col as usize,
    )
    .expect("parser coordinates refer to source text");
    let content = crate::utils::slice_text(
        &source.text,
        range.start_byte_offset(),
        range.end_byte_offset(),
    )
    .expect("parser range is valid UTF-8")
    .to_owned();
    output.push(ExtractedEntity {
        index: output.len(),
        source_range: Range::Text(range),
        fragments: {
            let chunk_started = Instant::now();
            let fragments = text_fragments(&content, content_max, content_overlap);
            profile.record_chunking(chunk_started.elapsed());
            fragments
        },
        content: Content::Text(content),
        metadata: Some(metadata),
    });
}

fn code_entity_metadata(entity: CodeEntity) -> EntityMetadata {
    EntityMetadata::Code(CodeMetadata {
        symbol_type: entity.symbol_type,
        symbol_name: entity.name,
        scope: entity.scope,
        signature: entity.signature,
        documentation: entity.documentation,
        visibility: None,
        language: Some(entity.language),
    })
}

#[derive(Debug)]
struct ScriptBlock<'source> {
    text: &'source str,
    format: FileFormat,
    jsx: bool,
    start_byte_offset: usize,
}

fn extract_script_blocks(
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
        let block_fragments = extract_code(
            &block_source,
            ChunkOptions {
                max_chunk_chars: Some(max_chars),
                chunk_overlap_chars: Some(overlap_chars),
            },
            block.jsx,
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

fn find_script_blocks(value: &str) -> Vec<ScriptBlock<'_>> {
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

fn find_ascii_case_insensitive(haystack: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    haystack
        .get(start..)?
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
        .map(|offset| start + offset)
}

fn script_block_format(attrs: &str) -> (FileFormat, bool) {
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

fn remap_script_block_entities(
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
                *range = crate::utils::text_range_from_offsets(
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

#[cfg(test)]
mod tests;

