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
mod tests {
    use std::collections::{BTreeSet, HashSet};

    use super::ExtractionProfile;

    use crate::domain::{
        CodeMetadata, Content, EntityMetadata, FileFormat, Language as CodeLanguage, Range,
        SymbolType, TextRange,
    };

    use super::super::{test_content, test_metadata};

    use super::super::{
        ChunkOptions, ExtractedEntity, extract, extract_for_indexing, test_source,
        vector_content_for_fragment,
    };

    fn named<'a>(
        fragments: &'a [super::ExtractedEntity],
        name: &str,
    ) -> &'a super::ExtractedEntity {
        fragments
            .iter()
            .find(|fragment| matches!(
                &test_metadata(fragment),
                Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(candidate), .. })) if candidate == name
            ))
            .unwrap_or_else(|| panic!("expected fragment for {name}"))
    }

    fn signature<'a>(fragments: &'a [super::ExtractedEntity], name: &str) -> &'a str {
        let Some(EntityMetadata::Code(metadata)) = test_metadata(named(fragments, name)) else {
            panic!("code metadata expected for {name}");
        };
        metadata.signature.as_deref().expect("signature expected")
    }

    fn assert_source_backed(source: &super::TextSource<'_>, entity: &super::ExtractedEntity) {
        let Content::Code(content) = &entity.content else {
            panic!("text entity expected");
        };
        let Range::Text(range) = entity.source_range else {
            panic!("text range expected");
        };
        assert_eq!(
            crate::utils::slice_text(
                &source.text,
                range.start_byte_offset(),
                range.end_byte_offset()
            )
            .expect("entity source range"),
            content
        );
        let mut covered = vec![false; content.len()];
        for fragment in &entity.fragments {
            let (start, end) = match fragment.range {
                Range::Full => (0, content.len()),
                Range::Byte(local) => (
                    usize::try_from(local.start_offset()).expect("fragment start"),
                    usize::try_from(local.end_offset()).expect("fragment end"),
                ),
                Range::Text(_) => panic!("fragments store byte offsets without text coordinates"),
            };
            assert!(start < end && end <= content.len());
            let selected = source
                .text
                .get(range.start_byte_offset() + start..range.start_byte_offset() + end)
                .expect("source slice");
            assert!(
                !selected.trim().is_empty(),
                "fragments contain searchable source"
            );
            covered[start..end].fill(true);
        }
        assert!(
            content.char_indices().all(|(offset, character)| {
                character.is_whitespace()
                    || covered[offset..offset + character.len_utf8()]
                        .iter()
                        .all(|value| *value)
            }),
            "fragments cover all non-whitespace source, including delimiters"
        );
    }

    #[test]
    fn preserves_typescript_metadata_scope_and_source_ranges() {
        let source = test_source(
            FileFormat::TypeScript,
            "contract.ts",
            &[
                "/** Adds one. */",
                "async function add(value: number): Promise<number> {",
                "  return helper(value);",
                "}",
                "export function publish() { return add(1); }",
                "class Box {",
                "  private value = 1;",
                "  static create() { return new Box(); }",
                "}",
            ]
            .join("\n"),
        );
        let fragments = extract(
            &source,
            ChunkOptions {
                max_chunk_chars: Some(500),
                chunk_overlap_chars: Some(50),
            },
        )
        .expect("typescript extraction");
        let add = named(&fragments, "add");
        let publish = named(&fragments, "publish");
        let create = named(&fragments, "create");
        assert_source_backed(&source, add);
        assert_source_backed(&source, publish);
        assert_source_backed(&source, create);
        assert_eq!(
            test_metadata(add).cloned(),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Function),
                symbol_name: Some("add".to_owned()),
                scope: None,
                signature: Some("async function add(value: number): Promise<number>".to_owned()),
                visibility: None,
                language: Some(CodeLanguage::TypeScript),
                documentation: Some("Adds one.".to_owned()),
            }))
        );
        assert!(matches!(
            &test_metadata(publish),
            Some(EntityMetadata::Code(CodeMetadata { signature: Some(signature), .. })) if signature == "export function publish()"
        ));
        assert_eq!(
            test_metadata(create).cloned(),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Function),
                symbol_name: Some("create".to_owned()),
                scope: Some("Box".to_owned()),
                signature: Some("static create()".to_owned()),
                visibility: None,
                language: Some(CodeLanguage::TypeScript),
                documentation: None,
            }))
        );
        assert!(matches!(
            *add.source_range(),
            Range::Text(range) if range.start_line() == 2
        ));
        assert!(matches!(
            *create.source_range(),
            Range::Text(range) if range.start_line() == 8
        ));
        assert_eq!(
            fragments
                .iter()
                .map(ExtractedEntity::index)
                .collect::<HashSet<_>>()
                .len(),
            fragments.len()
        );
        assert!(
            fragments
                .iter()
                .enumerate()
                .all(|(index, fragment)| fragment.index() == index)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn preserves_csharp_declarations_scope_signatures_and_ranges() {
        let source = test_source(
            FileFormat::CSharp,
            "Order.cs",
            &[
                "namespace Acme.Core;",
                "/// <summary>Order.</summary>",
                "public partial class Order : Entity",
                "{",
                "    /// Cached limit.",
                "    private const int Limit = 3;",
                "    public int Id { get; init; }",
                "    public string Name => _name;",
                "    public event EventHandler? Saved;",
                "    public int Add(int a, int b) => a + b;",
                "    public void Save() { }",
                "    public record Line(int Qty);",
                "    public struct Point { public int X; }",
                "    public interface IThing { void Run(); }",
                "    public enum Kind { A, B }",
                "}",
            ]
            .join("\n"),
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("csharp extraction");
        for name in [
            "Acme.Core",
            "Order",
            "Limit",
            "Id",
            "Name",
            "Saved",
            "Add",
            "Save",
            "Line",
            "Point",
            "X",
            "IThing",
            "Run",
            "Kind",
            "A",
            "B",
        ] {
            assert_source_backed(&source, named(&fragments, name));
        }
        let metadata = |name| {
            let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name))
            else {
                panic!("code metadata expected for {name}");
            };
            metadata
        };
        assert_eq!(metadata("Acme.Core").symbol_type, Some(SymbolType::Module));
        assert_eq!(metadata("Acme.Core").scope, None);
        assert_eq!(
            metadata("Acme.Core").signature.as_deref(),
            Some("namespace Acme.Core")
        );
        assert_eq!(metadata("Order").symbol_type, Some(SymbolType::Class));
        assert_eq!(metadata("Order").scope.as_deref(), Some("Acme.Core"));
        assert_eq!(
            metadata("Order").signature.as_deref(),
            Some("public partial class Order : Entity")
        );
        assert_eq!(
            metadata("Order").documentation.as_deref(),
            Some("<summary>Order.</summary>")
        );
        assert_eq!(metadata("Limit").symbol_type, Some(SymbolType::Value));
        assert_eq!(metadata("Limit").scope.as_deref(), Some("Acme.Core::Order"));
        assert_eq!(
            metadata("Limit").signature.as_deref(),
            Some("private const int Limit")
        );
        assert_eq!(
            metadata("Limit").documentation.as_deref(),
            Some("Cached limit.")
        );
        assert_eq!(metadata("Id").symbol_type, Some(SymbolType::Value));
        assert_eq!(metadata("Id").signature.as_deref(), Some("public int Id"));
        assert_eq!(
            metadata("Name").signature.as_deref(),
            Some("public string Name")
        );
        assert_eq!(
            metadata("Saved").signature.as_deref(),
            Some("public event EventHandler? Saved")
        );
        assert_eq!(metadata("Add").symbol_type, Some(SymbolType::Function));
        assert_eq!(
            metadata("Add").signature.as_deref(),
            Some("public int Add(int a, int b)")
        );
        assert_eq!(
            metadata("Save").signature.as_deref(),
            Some("public void Save()")
        );
        assert_eq!(metadata("Line").symbol_type, Some(SymbolType::Class));
        assert_eq!(metadata("Line").scope.as_deref(), Some("Acme.Core::Order"));
        assert_eq!(metadata("Point").symbol_type, Some(SymbolType::Class));
        assert_eq!(
            metadata("X").scope.as_deref(),
            Some("Acme.Core::Order::Point")
        );
        assert_eq!(metadata("IThing").symbol_type, Some(SymbolType::Interface));
        assert_eq!(
            metadata("Run").scope.as_deref(),
            Some("Acme.Core::Order::IThing")
        );
        assert_eq!(metadata("Kind").symbol_type, Some(SymbolType::Enum));
        assert_eq!(
            metadata("A").scope.as_deref(),
            Some("Acme.Core::Order::Kind")
        );
        assert!(matches!(
            *named(&fragments, "Order").source_range(),
            Range::Text(range) if range.start_line() == 3 && range.end_line() == 16
        ));
        assert!(matches!(
            *named(&fragments, "Acme.Core").source_range(),
            Range::Text(range) if range.start_line() == 1 && range.end_line() == 1
        ));
        assert_eq!(metadata("Order").language, Some(CodeLanguage::CSharp));
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn csharp_adversarial_declarations_and_gaps_are_source_backed() {
        let source = test_source(
            FileFormat::CSharp,
            "Edge.cs",
            &[
                "using System; // edge_using_marker",
                "namespace Edge",
                "{",
                "    // edge_comment_marker",
                "    [Obsolete]",
                "    public record struct Point(int X, int Y)",
                "    {",
                "        public int this[int index] => index;",
                "        public static Point operator +(Point left, Point right) => left;",
                "        void IFoo.Run<T>(T value) where T : class { }",
                "    }",
                "    public interface IFoo { void Run<T>(T value) where T : class; }",
                "    /// <summary>Documented class.</summary>",
                "    public class Documented { }",
                "    public class Café { public string Naïve { get; set; } = \"ok\"; }",
                "}",
            ]
            .join("\r\n"),
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("csharp edge extraction");
        for name in [
            "Point",
            "this",
            "operator+",
            "Run",
            "IFoo",
            "Café",
            "Naïve",
            "Documented",
        ] {
            let entity = named(&fragments, name);
            assert_source_backed(&source, entity);
        }
        let metadata = |name| {
            let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name))
            else {
                panic!("code metadata expected for {name}");
            };
            metadata
        };
        assert_eq!(metadata("Point").documentation, None);
        assert_eq!(
            metadata("Documented").documentation.as_deref(),
            Some("<summary>Documented class.</summary>")
        );
        assert_eq!(metadata("Point").symbol_type, Some(SymbolType::Class));
        assert_eq!(metadata("Point").scope.as_deref(), Some("Edge"));
        assert!(
            metadata("Point")
                .signature
                .as_deref()
                .is_some_and(|s| s.contains("record struct Point"))
        );
        assert_eq!(metadata("this").symbol_type, Some(SymbolType::Value));
        assert_eq!(
            metadata("operator+").symbol_type,
            Some(SymbolType::Function)
        );
        assert_eq!(metadata("Café").symbol_type, Some(SymbolType::Class));
        assert_eq!(metadata("Naïve").symbol_type, Some(SymbolType::Value));
        assert_eq!(metadata("Naïve").scope.as_deref(), Some("Edge::Café"));
        let gap = fragments
            .iter()
            .find(|fragment| {
                matches!(&fragment.content, Content::Code(text) if text.contains("edge_using_marker"))
            })
            .expect("using directive gap entity");
        assert!(test_metadata(gap).is_none());
        let comment_gap = fragments
            .iter()
            .find(|fragment| {
                matches!(&fragment.content, Content::Code(text) if text.contains("edge_comment_marker"))
            })
            .expect("comment gap entity");
        let Range::Text(range) = comment_gap.source_range else {
            panic!("gap range");
        };
        assert_eq!(range.start_line(), 3);
    }

    #[test]
    fn csharp_emits_overloads_partial_declarations_and_each_field_declarator() {
        let source = test_source(
            FileFormat::CSharp,
            "Overloads.cs",
            &[
                "namespace Demo",
                "{",
                "    public partial class Widget",
                "    {",
                "        public int A = 1, B = 2;",
                "        public void Run() => Helper();",
                "        public void Run(int value) { void Nested() { } Local(); }",
                "        void Local() { }",
                "    }",
                "}",
            ]
            .join("\n"),
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("csharp extraction");
        let names = fragments
            .iter()
            .filter_map(|fragment| match test_metadata(fragment) {
                Some(EntityMetadata::Code(metadata)) => metadata.symbol_name.clone(),
                _ => None,
            })
            .collect::<Vec<_>>();
        let count = |name: &str| names.iter().filter(|candidate| *candidate == name).count();
        assert_eq!(count("Widget"), 1);
        assert_eq!(count("A"), 1);
        assert_eq!(count("B"), 1);
        assert_eq!(count("Run"), 2, "overloads remain separate declarations");
        assert_eq!(count("Local"), 1, "member methods are declarations");
        assert_eq!(
            count("Nested"),
            1,
            "local functions are nested function entities"
        );
        assert_eq!(count("Helper"), 0);
        for name in ["A", "B", "Run"] {
            assert_source_backed(&source, named(&fragments, name));
        }
        let run = fragments
            .iter()
            .filter(|fragment| {
                matches!(test_metadata(fragment), Some(EntityMetadata::Code(metadata))
                    if metadata.symbol_name.as_deref() == Some("Run"))
            })
            .collect::<Vec<_>>();
        let signatures = run
            .iter()
            .map(|fragment| match test_metadata(fragment) {
                Some(EntityMetadata::Code(metadata)) => metadata
                    .signature
                    .as_deref()
                    .expect("overload signature")
                    .to_owned(),
                _ => panic!("code metadata"),
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(
            signatures,
            BTreeSet::from([
                "public void Run()".to_owned(),
                "public void Run(int value)".to_owned()
            ])
        );
        let b = named(&fragments, "B");
        assert!(matches!(
            test_metadata(b),
            Some(EntityMetadata::Code(CodeMetadata { scope: Some(scope), signature: Some(signature), .. }))
                if scope == "Demo::Widget" && signature == "public int B"
        ));
    }

    #[test]
    fn preserves_c_go_and_python_language_specific_metadata() {
        let c_source = test_source(
            FileFormat::C,
            "fixture.c",
            "typedef struct Widget { int value; } Widget;\nstatic int add(int a, int b) { return a + b; }",
        );
        let c = extract(&c_source, ChunkOptions::default()).expect("c extraction");
        assert_eq!(
            test_metadata(named(&c, "Widget")).cloned(),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Class),
                symbol_name: Some("Widget".to_owned()),
                scope: None,
                signature: Some("typedef struct Widget {} Widget".to_owned()),
                visibility: None,
                language: Some(CodeLanguage::C),
                documentation: None,
            }))
        );
        assert!(matches!(
            &test_metadata(named(&c, "add")),
            Some(EntityMetadata::Code(CodeMetadata { signature: Some(signature), .. })) if signature == "static int add(int a, int b)"
        ));

        let go_source = test_source(
            FileFormat::Go,
            "fixture.go",
            &[
                "package demo",
                "type Widget struct { value int }",
                "func (w *Widget) Value() int { return w.value }",
                "type Reader interface { Read() string }",
            ]
            .join("\n"),
        );
        let go = extract(&go_source, ChunkOptions::default()).expect("go extraction");
        assert_eq!(
            test_metadata(named(&go, "Value")).cloned(),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Function),
                symbol_name: Some("Value".to_owned()),
                scope: Some("Widget".to_owned()),
                signature: Some("func (w *Widget) Value() int".to_owned()),
                visibility: None,
                language: Some(CodeLanguage::Go),
                documentation: None,
            }))
        );
        assert!(matches!(
            &test_metadata(named(&go, "Reader")),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Interface),
                ..
            }))
        ));
        assert!(matches!(
            &test_metadata(named(&go, "Read")),
            Some(EntityMetadata::Code(CodeMetadata { scope: Some(scope), .. })) if scope == "Reader"
        ));

        let python_source = test_source(
            FileFormat::Python,
            "fixture.py",
            "class Service:\n    @staticmethod\n    async def fetch(value: str) -> str:\n        return value",
        );
        let python = extract(&python_source, ChunkOptions::default()).expect("python extraction");
        assert_eq!(
            test_metadata(named(&python, "fetch")).cloned(),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Function),
                symbol_name: Some("fetch".to_owned()),
                scope: Some("Service".to_owned()),
                signature: Some("async def fetch(value: str) -> str:".to_owned()),
                visibility: None,
                language: Some(CodeLanguage::Python),
                documentation: None,
            }))
        );
    }

    #[test]
    fn signatures_preserve_direct_exports_without_implementation_bodies() {
        let source = test_source(
            FileFormat::TypeScript,
            "signatures.ts",
            &[
                "export class Service {",
                "  static create() { return new Service(); }",
                "  private load = async (id: number) => { return id; };",
                "}",
                "export default async function start() { return new Service(); }",
                "export const read = (id: number) => id + 1, write = async () => { return 2; };",
                "const settings = { hidden: 'implementation' };",
                "export const wrapped = memo((id: number) => { return id; });",
                "export declare function declared(value: string): void;",
                "function configure(options = { mode: 'strict  mode' }) { return options; }",
            ]
            .join("\n"),
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("typescript extraction");
        for (name, expected) in [
            ("Service", "export class Service"),
            ("create", "static create()"),
            ("load", "private load = async (id: number) =>"),
            ("start", "export default async function start()"),
            ("read", "export const read = (id: number) =>"),
            ("write", "export const write = async () =>"),
            ("settings", "const settings = {}"),
            ("wrapped", "export const wrapped = memo((id: number) => {})"),
            (
                "declared",
                "export declare function declared(value: string): void",
            ),
            (
                "configure",
                "function configure(options = { mode: 'strict  mode' })",
            ),
        ] {
            assert_eq!(signature(&fragments, name), expected, "{name}");
        }
    }

    #[test]
    fn signatures_exclude_python_decorators_and_their_arguments() {
        let source = test_source(
            FileFormat::Python,
            "signatures.py",
            &[
                "@registered(name=\"Service  API\")",
                "class Service:",
                "    @staticmethod",
                "    @route(\"a  b\")",
                "    async def fetch(value: str) -> str:",
                "        return value",
            ]
            .join("\n"),
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("python extraction");
        assert_eq!(signature(&fragments, "Service"), "class Service:");
        assert_eq!(
            signature(&fragments, "fetch"),
            "async def fetch(value: str) -> str:"
        );
    }

    #[test]
    fn signatures_exclude_rust_diagnostic_messages() {
        let source = test_source(
            FileFormat::Rust,
            "signatures.rs",
            "#[diagnostic::on_unimplemented(note = \"consider adding Serialize to your type\")]\npub trait Serialize {}",
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("rust extraction");
        assert_eq!(signature(&fragments, "Serialize"), "pub trait Serialize");
    }

    #[test]
    fn signatures_exclude_rust_attributes_and_preserve_visibility_and_documentation() {
        let source = test_source(
            FileFormat::Rust,
            "signatures.rs",
            &[
                "#[must_use = \"use  the result\"]",
                "// Load a value.",
                "#[inline]",
                "/// Keep the result.",
                "pub(crate) async unsafe fn load(value: usize) -> usize { value }",
                "pub fn plain() {}",
            ]
            .join("\n"),
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("rust extraction");
        assert_eq!(
            signature(&fragments, "load"),
            "pub(crate) async unsafe fn load(value: usize) -> usize"
        );
        assert_eq!(signature(&fragments, "plain"), "pub fn plain()");
        assert!(matches!(
            test_metadata(named(&fragments, "load")),
            Some(EntityMetadata::Code(CodeMetadata { documentation: Some(doc), .. }))
                if doc == "Load a value.\nKeep the result."
        ));
    }

    #[test]
    fn documentation_preserves_rust_doc_attributes_in_source_order() {
        let source = test_source(
            FileFormat::Rust,
            "docs.rs",
            r###"/// First paragraph.
#[doc = "Searchable\n\"quoted\" \x74ext \u{4E2D}\\path"]
#[diagnostic::on_unimplemented(note = "diagnostic_only")]
#[doc = r##"Raw // text with "quotes" and #[markers]."##]
/** Last paragraph. */
pub trait Documented {}
#[doc(hidden)]
#[deprecated(note = "deprecated_only")]
pub fn undocumented() {}"###,
        );
        let entities = extract_for_indexing(
            &source,
            ChunkOptions::default(),
            &mut ExtractionProfile::default(),
        )
        .expect("extraction")
        .fragments;
        let entity = named(&entities, "Documented");
        assert_source_backed(&source, entity);
        let Some(EntityMetadata::Code(metadata)) = test_metadata(entity) else {
            panic!("code metadata expected");
        };
        assert_eq!(
            metadata.documentation.as_deref(),
            Some(
                "First paragraph.\nSearchable\n\"quoted\" text 中\\path\nRaw // text with \"quotes\" and #[markers].\nLast paragraph."
            )
        );
        assert_eq!(metadata.signature.as_deref(), Some("pub trait Documented"));
        assert!(matches!(
            test_metadata(named(&entities, "undocumented")),
            Some(EntityMetadata::Code(CodeMetadata {
                documentation: None,
                ..
            }))
        ));
    }

    #[test]
    fn documentation_follows_declaration_wrappers() {
        let fixtures = [
            (
                FileFormat::JavaScript,
                "docs.js",
                "/** Searchable documentation. */\nexport function read() {}",
                "read",
            ),
            (
                FileFormat::JavaScript,
                "docs.js",
                "/** Searchable documentation. */\nexport const read = () => {};",
                "read",
            ),
            (
                FileFormat::TypeScript,
                "docs.ts",
                "/** Searchable documentation. */\nexport declare function read(): void;",
                "read",
            ),
            (
                FileFormat::TypeScript,
                "docs.ts",
                "/** Searchable documentation. */\nexport default class Service {}",
                "Service",
            ),
            (
                FileFormat::Go,
                "docs.go",
                "package demo\n// Searchable documentation.\ntype Service struct {}",
                "Service",
            ),
            (
                FileFormat::C,
                "docs.c",
                "/** Searchable documentation. */\nstruct Service {};",
                "Service",
            ),
            (
                FileFormat::Cpp,
                "docs.cpp",
                "/** Searchable documentation. */\nclass Service {};",
                "Service",
            ),
            (
                FileFormat::Java,
                "Docs.java",
                "/** Searchable documentation. */\n@Deprecated\nclass Service {}",
                "Service",
            ),
            (
                FileFormat::Python,
                "docs.py",
                "# Searchable documentation.\n@registered\nclass Service:\n    pass",
                "Service",
            ),
        ];
        let mut missing = Vec::new();
        for (format, path, text, name) in fixtures {
            let source = test_source(format, path, text);
            let entities = extract_for_indexing(
                &source,
                ChunkOptions::default(),
                &mut ExtractionProfile::default(),
            )
            .expect("extraction")
            .fragments;
            let entity = named(&entities, name);
            assert_source_backed(&source, entity);
            let Some(EntityMetadata::Code(metadata)) = test_metadata(entity) else {
                panic!("code metadata expected");
            };
            if metadata.documentation.as_deref() != Some("Searchable documentation.") {
                missing.push((format, text, metadata.documentation.clone()));
            }
            assert!(
                !metadata
                    .signature
                    .as_deref()
                    .expect("signature")
                    .contains("Searchable")
            );
        }
        assert!(missing.is_empty(), "missing documentation: {missing:#?}");
    }

    #[test]
    fn documentation_keeps_rust_inner_docs_on_their_owner() {
        let source = test_source(
            FileFormat::Rust,
            "docs.rs",
            "//! Crate documentation.\n#![doc = \"Crate details.\"]\n/// Module summary.\npub mod service {\n    //! Inner module summary.\n    #![doc = \"Additional module details.\"]\n    /*! Final module details. */\n    pub fn undocumented() {}\n}",
        );
        let entities = extract_for_indexing(
            &source,
            ChunkOptions::default(),
            &mut ExtractionProfile::default(),
        )
        .expect("extraction")
        .fragments;
        assert!(matches!(
            test_metadata(named(&entities, "service")),
            Some(EntityMetadata::Code(CodeMetadata { documentation: Some(doc), .. }))
                if doc == "Crate documentation.\nCrate details.\nModule summary.\nInner module summary.\nAdditional module details.\nFinal module details."
        ));
        assert!(matches!(
            test_metadata(named(&entities, "undocumented")),
            Some(EntityMetadata::Code(CodeMetadata {
                documentation: None,
                ..
            }))
        ));
    }

    #[test]
    fn documentation_decodes_rust_strings_without_interpreting_other_attributes() {
        let fixtures = [
            (
                r#"#[ /* comment */ doc = r"literal \n text"]"#,
                Some(r"literal \n text"),
            ),
            (
                r#"#[doc = "first\tsecond\r\nthird\0end\'"]"#,
                Some("first\tsecond\r\nthird\0end'"),
            ),
            ("#[doc = \"first\\\n    second\"]", Some("firstsecond")),
            ("#[doc = \"first\\\r\n    second\"]", Some("firstsecond")),
            (r#"#[doc = "\u{1F600}"]"#, Some("😀")),
            (r#"#[doc = "\xFF"]"#, None),
            (r#"#[doc = "\u{D800}"]"#, None),
            (r#"#[doc = "\q"]"#, None),
            (r#"#[doc = include_str!("external.md")]"#, None),
            (r#"#[tool::doc = "attribute_only"]"#, None),
            (r#"#[other(doc = "attribute_only")]"#, None),
            (r#"#[doc(alias = "attribute_only")]"#, None),
        ];
        for (attribute, expected) in fixtures {
            let source = test_source(
                FileFormat::Rust,
                "docs.rs",
                &format!("{attribute}\npub fn read() {{}}"),
            );
            let entities = extract_for_indexing(
                &source,
                ChunkOptions::default(),
                &mut ExtractionProfile::default(),
            )
            .expect("extraction")
            .fragments;
            let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&entities, "read"))
            else {
                panic!("code metadata expected");
            };
            assert_eq!(metadata.documentation.as_deref(), expected, "{attribute}");
            assert_eq!(metadata.signature.as_deref(), Some("pub fn read()"));
        }
    }

    #[test]
    fn documentation_does_not_cross_symbol_boundaries() {
        let fixtures = [
            (
                FileFormat::TypeScript,
                "docs.ts",
                "/** Parent docs. */\nexport class Service { read() {} }\nexport function other() {}",
                "Service",
                "Parent docs.",
                &["read", "other"][..],
            ),
            (
                FileFormat::JavaScript,
                "docs.js",
                "/** Wrapper docs. */\nexport /* Local docs. */ function read() {}\nexport function other() {}",
                "read",
                "Wrapper docs.\nLocal docs.",
                &["other"],
            ),
            (
                FileFormat::Go,
                "docs.go",
                "package demo\n// Group docs.\ntype (\n// Local docs.\nService struct {}\n)\ntype Other struct {}",
                "Service",
                "Group docs.\nLocal docs.",
                &["Other"],
            ),
        ];
        for (format, path, text, name, expected, undocumented) in fixtures {
            let source = test_source(format, path, text);
            let entities = extract_for_indexing(
                &source,
                ChunkOptions::default(),
                &mut ExtractionProfile::default(),
            )
            .expect("extraction")
            .fragments;
            let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&entities, name)) else {
                panic!("code metadata expected");
            };
            assert_eq!(
                metadata.documentation.as_deref(),
                Some(expected),
                "{format:?}"
            );
            for name in undocumented {
                assert!(
                    matches!(
                        test_metadata(named(&entities, name)),
                        Some(EntityMetadata::Code(CodeMetadata {
                            documentation: None,
                            ..
                        }))
                    ),
                    "{format:?}: {name}"
                );
            }
        }
    }

    #[test]
    fn signatures_exclude_prose_across_languages() {
        let fixtures = [
            (
                FileFormat::Rust,
                "fixture.rs",
                r##"#[cfg_attr(feature = "std", deprecated(note = r#"use another type ] )"#))]
#[doc = "A human-readable type description."]
pub trait Serialize<T /* prose */>: Sized
where T: Send {
    #[must_use = "remember this type"]
    fn serialize(#[allow(unused, reason = "unused type")] value: T) -> Result<(), Error>;
}"##,
                &[
                    ("Serialize", "pub trait Serialize<T >: Sized where T: Send"),
                    ("serialize", "fn serialize( value: T) -> Result<(), Error>"),
                ][..],
            ),
            (
                FileFormat::TypeScript,
                "fixture.ts",
                r#"export /* exported prose */ default class Service {
    @deprecated("use another type")
    load: (value: string) => Result;
}
export /* export prose */ const read /* binding prose */ = (value: Input /* parameter prose */): Output => value;
interface Options {
    /** Top-level prose. */
    config?: {
        /** Nested type prose. */
        mode: "fast" | "safe";
    };
}"#,
                &[
                    ("Service", "export default class Service"),
                    ("load", "load: (value: string) => Result"),
                    ("read", "export const read = (value: Input ): Output =>"),
                    ("config", "config?: { mode: \"fast\" | \"safe\"; }"),
                ],
            ),
            (
                FileFormat::JavaScript,
                "fixture.js",
                "export /* export prose */ function read(value /* parameter prose */) { return value; }",
                &[("read", "export function read(value )")],
            ),
            (
                FileFormat::Java,
                "Fixture.java",
                r#"@Deprecated(since = "use another type")
public class Service {
    @SuppressWarnings("human type description")
    public String read(@Named("parameter prose") String value /* comment prose */) { return value; }
}"#,
                &[
                    ("Service", "public class Service"),
                    ("read", "public String read( String value )"),
                ],
            ),
            (
                FileFormat::Cpp,
                "fixture.cpp",
                r#"[[deprecated("use another type")]] int read(int value /* prose */) { return value; }"#,
                &[("read", "int read(int value )")],
            ),
            (
                FileFormat::C,
                "fixture.c",
                "__attribute__((deprecated(\"use another type\"))) int/**/read(int value) { return value; }",
                &[("read", "int read(int value)")],
            ),
            (
                FileFormat::Go,
                "fixture.go",
                "package demo\nfunc read(value /* prose */ string) string { return value }",
                &[("read", "func read(value string) string")],
            ),
            (
                FileFormat::Python,
                "fixture.py",
                "@deprecated(\"use another type\")\ndef read(\n    value: str, # parameter prose\n) -> str:\n    return value",
                &[("read", "def read( value: str, ) -> str:")],
            ),
        ];
        for (format, path, text, expected) in fixtures {
            let source = test_source(format, path, text);
            let entities = extract_for_indexing(
                &source,
                ChunkOptions::default(),
                &mut ExtractionProfile::default(),
            )
            .expect("code extraction for indexing")
            .fragments;
            for &(name, expected_signature) in expected {
                let entity = named(&entities, name);
                assert_source_backed(&source, entity);
                assert_eq!(
                    signature(&entities, name)
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                    expected_signature,
                    "{format:?}: {name}"
                );
            }
        }
    }

    #[test]
    fn signatures_preserve_literals_that_look_like_comments_or_attributes() {
        let source = test_source(
            FileFormat::TypeScript,
            "literals.ts",
            r##"export function read(value: "/*type*/" | "//type" = "//type", marker = "#[type]  @type") { return value; }"##,
        );
        let entities = extract_for_indexing(
            &source,
            ChunkOptions::default(),
            &mut ExtractionProfile::default(),
        )
        .expect("typescript extraction")
        .fragments;
        assert_eq!(
            signature(&entities, "read"),
            r##"export function read(value: "/*type*/" | "//type" = "//type", marker = "#[type]  @type")"##
        );
    }

    #[test]
    fn classifies_enums_across_languages() {
        let fixtures = [
            (
                FileFormat::C,
                "enum State { READY };",
                "State",
                Some(SymbolType::Enum),
            ),
            (
                FileFormat::C,
                "typedef enum { READY } State;",
                "State",
                Some(SymbolType::Enum),
            ),
            (
                FileFormat::Cpp,
                "enum class State { Ready };",
                "State",
                Some(SymbolType::Enum),
            ),
            (
                FileFormat::Java,
                "enum State { READY }",
                "State",
                Some(SymbolType::Enum),
            ),
            (
                FileFormat::Rust,
                "enum State { Ready }",
                "State",
                Some(SymbolType::Enum),
            ),
            (
                FileFormat::TypeScript,
                "enum State { Ready }",
                "State",
                Some(SymbolType::Enum),
            ),
        ];

        for (format, text, name, expected) in fixtures {
            let source = test_source(format, "fixture", text);
            let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
            let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name))
            else {
                panic!("expected code metadata for {format:?} {name}");
            };
            assert_eq!(metadata.symbol_type, expected, "{format:?}: {text}");
        }
    }

    #[test]
    fn classifies_classes_interfaces_and_aliases() {
        let fixtures = [
            (
                FileFormat::Cpp,
                "struct User {};",
                "User",
                Some(SymbolType::Class),
            ),
            (
                FileFormat::Java,
                "record User(int id) {}",
                "User",
                Some(SymbolType::Class),
            ),
            (
                FileFormat::Go,
                "package demo\ntype User struct { id int }",
                "User",
                Some(SymbolType::Class),
            ),
            (
                FileFormat::Rust,
                "struct User { id: u64 }",
                "User",
                Some(SymbolType::Class),
            ),
            (
                FileFormat::Rust,
                "impl Read for User { fn read(&self) {} }",
                "User",
                Some(SymbolType::Class),
            ),
            (
                FileFormat::Java,
                "@interface Label {}",
                "Label",
                Some(SymbolType::Interface),
            ),
            (
                FileFormat::Rust,
                "trait Read { fn read(&self); }",
                "Read",
                Some(SymbolType::Interface),
            ),
            (
                FileFormat::TypeScript,
                "interface Read { read(): void; }",
                "Read",
                Some(SymbolType::Interface),
            ),
            (
                FileFormat::C,
                "typedef int UserID;",
                "UserID",
                Some(SymbolType::Alias),
            ),
            (
                FileFormat::Go,
                "package demo\ntype UserID = int",
                "UserID",
                Some(SymbolType::Alias),
            ),
            (
                FileFormat::Rust,
                "type UserID = u64;",
                "UserID",
                Some(SymbolType::Alias),
            ),
            (
                FileFormat::TypeScript,
                "type UserID = number;",
                "UserID",
                Some(SymbolType::Alias),
            ),
        ];

        for (format, text, name, expected) in fixtures {
            let source = test_source(format, "fixture", text);
            let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
            let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name))
            else {
                panic!("expected code metadata for {format:?} {name}");
            };
            assert_eq!(metadata.symbol_type, expected, "{format:?}: {text}");
        }
    }

    #[test]
    fn keeps_unclassified_type_declarations_without_value_fallback() {
        let fixtures = [
            (
                FileFormat::Go,
                "package demo\ntype UserID int",
                "UserID",
                None,
            ),
            (
                FileFormat::Rust,
                "union Data { integer: u32, float: f32 }",
                "Data",
                None,
            ),
            (
                FileFormat::C,
                "typedef union { int integer; float real; } Data;",
                "Data",
                None,
            ),
        ];

        for (format, text, name, expected) in fixtures {
            let source = test_source(format, "fixture", text);
            let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
            let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name))
            else {
                panic!("expected code metadata for {format:?} {name}");
            };
            assert_eq!(metadata.symbol_type, expected, "{format:?}: {text}");
        }
    }

    #[test]
    fn cpp_namespaces_are_scopes_not_entities() {
        let source = test_source(
            FileFormat::Cpp,
            "fixture.cpp",
            "namespace api { int run() { return 1; } }",
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
        let names = fragments
            .iter()
            .filter_map(|fragment| match test_metadata(fragment) {
                Some(EntityMetadata::Code(metadata)) => metadata.symbol_name.as_deref(),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(names, ["run"]);
        let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, "run")) else {
            panic!("expected code metadata for run");
        };
        assert_eq!(metadata.scope.as_deref(), Some("api"));
    }

    #[test]
    fn extracts_named_modules_and_values_without_local_variable_expansion() {
        let fixtures = [
            (
                FileFormat::Rust,
                "mod api { pub fn run() {} }",
                "api",
                SymbolType::Module,
            ),
            (
                FileFormat::TypeScript,
                "namespace api { export function run() {} }",
                "api",
                SymbolType::Module,
            ),
            (
                FileFormat::TypeScript,
                "declare module 'api' { export function run(): void; }",
                "'api'",
                SymbolType::Module,
            ),
            (
                FileFormat::Rust,
                "const LIMIT: usize = 8;",
                "LIMIT",
                SymbolType::Value,
            ),
            (
                FileFormat::Rust,
                "static LIMIT: usize = 8;",
                "LIMIT",
                SymbolType::Value,
            ),
            (
                FileFormat::JavaScript,
                "const limit = 8;",
                "limit",
                SymbolType::Value,
            ),
            (
                FileFormat::TypeScript,
                "class User { name: string; }",
                "name",
                SymbolType::Value,
            ),
            (
                FileFormat::TypeScript,
                "interface User { name: string; }",
                "name",
                SymbolType::Value,
            ),
            (
                FileFormat::Java,
                "class User { int limit = 8; }",
                "limit",
                SymbolType::Value,
            ),
            (
                FileFormat::Java,
                "interface User { int LIMIT = 8; }",
                "LIMIT",
                SymbolType::Value,
            ),
        ];
        for (format, text, name, expected) in fixtures {
            let source = test_source(format, "fixture", text);
            let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
            assert!(
                matches!(
                    test_metadata(named(&fragments, name)),
                    Some(EntityMetadata::Code(CodeMetadata { symbol_type: Some(actual), .. })) if *actual == expected
                ),
                "{format:?}: {text}"
            );
        }

        let source = test_source(
            FileFormat::TypeScript,
            "locals.ts",
            "const limit = 8; function run() { const local = 1; return local; } const { nested } = input;",
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
        let names = fragments
            .iter()
            .filter_map(|fragment| match test_metadata(fragment) {
                Some(EntityMetadata::Code(metadata)) => metadata.symbol_name.as_deref(),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(names, ["limit", "run"]);
    }

    #[test]
    fn value_declarations_preserve_anonymous_class_methods() {
        for (format, text) in [
            (FileFormat::JavaScript, "const Worker = class { run() {} };"),
            (FileFormat::TypeScript, "const Worker = class { run() {} };"),
            (
                FileFormat::JavaScript,
                "class Host { Worker = class { run() {} }; }",
            ),
            (
                FileFormat::Java,
                "class Host { Object worker = new Object() { void run() {} }; }",
            ),
        ] {
            let source = test_source(format, "fixture", text);
            let fragments =
                extract(&source, ChunkOptions::default()).expect("anonymous class extraction");
            assert!(
                matches!(
                    test_metadata(named(&fragments, "run")),
                    Some(EntityMetadata::Code(CodeMetadata {
                        symbol_type: Some(SymbolType::Function),
                        ..
                    }))
                ),
                "{format:?}: {text}"
            );
        }
    }

    #[test]
    fn impl_class_keeps_method_metadata_and_complete_source() {
        let source = test_source(
            FileFormat::Rust,
            "fixture.rs",
            &format!(
                "impl User {{\n    fn name(&self) -> &str {{\n        \"{}\"\n    }}\n}}",
                "a".repeat(300)
            ),
        );
        let fragments = extract(
            &source,
            ChunkOptions {
                max_chunk_chars: Some(160),
                chunk_overlap_chars: Some(20),
            },
        )
        .expect("impl extraction");
        let owner = named(&fragments, "User");
        assert!(owner.fragments.len() > 1);
        assert!(matches!(
            test_metadata(owner),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Class),
                ..
            }))
        ));
        assert_source_backed(&source, owner);
        assert_eq!(owner.content, Content::Code(source.text.into_owned()));
        assert!(matches!(
            test_metadata(named(&fragments, "name")),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Function),
                ..
            }))
        ));
    }

    #[test]
    fn supports_the_typescript_language_matrix() {
        let fixtures = [
            (
                FileFormat::C,
                "fixture.c",
                "int add(int a, int b) { return a + b; }",
                "add",
            ),
            (
                FileFormat::Cpp,
                "fixture.cpp",
                "class Widget { public: int value() { return 1; } };",
                "Widget",
            ),
            (
                FileFormat::Go,
                "fixture.go",
                "package main\nfunc Add(a int, b int) int { return a + b }",
                "Add",
            ),
            (
                FileFormat::Java,
                "fixture.java",
                "class Widget { public int value() { return 1; } }",
                "Widget",
            ),
            (
                FileFormat::Python,
                "fixture.py",
                "class Widget:\n    def value(self):\n        return 1",
                "Widget",
            ),
            (
                FileFormat::Rust,
                "fixture.rs",
                "pub struct Widget { value: i32 }\nimpl Widget { pub fn value(&self) -> i32 { self.value } }",
                "Widget",
            ),
            (
                FileFormat::JavaScript,
                "fixture.js",
                "/** docs */\nexport class Widget { static value() { return 1; } }",
                "Widget",
            ),
            (
                FileFormat::TypeScript,
                "fixture.tsx",
                "export function Widget() { return <div>Hello</div>; }",
                "Widget",
            ),
        ];
        for (format, path, source_text, expected) in fixtures {
            let source = test_source(format, path, source_text);
            let fragments = extract(
                &source,
                ChunkOptions {
                    max_chunk_chars: Some(500),
                    chunk_overlap_chars: Some(50),
                },
            )
            .unwrap_or_else(|error| panic!("{format:?}: {error}"));
            assert!(
                fragments.iter().any(|fragment| matches!(
                    &test_metadata(fragment),
                    Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(name), .. })) if name == expected
                )),
                "{format:?} should expose {expected}"
            );
        }
    }

    #[test]
    fn long_entities_preserve_headers_delimiters_and_large_whitespace_gaps() {
        for (format, path, text) in [
            (
                FileFormat::TypeScript,
                "large.ts",
                format!(
                    "export function orchestrate() {{\r\n  load();\r\n{}  finalize();\r\n}}",
                    "\r\n".repeat(100)
                ),
            ),
            (
                FileFormat::Python,
                "spaced.py",
                format!(
                    "def spaced() -> str:\n    first_value = prepare()\n{}    return first_value",
                    "\n".repeat(100)
                ),
            ),
        ] {
            let source = test_source(format, path, &text);
            let entities = extract_for_indexing(
                &source,
                ChunkOptions {
                    max_chunk_chars: Some(120),
                    chunk_overlap_chars: Some(18),
                },
                &mut ExtractionProfile::default(),
            )
            .expect("structured source")
            .fragments;
            let entity = &entities[0];
            assert_source_backed(&source, entity);
            for fragment in &entity.fragments {
                let Content::Code(text) = &entity.content else {
                    panic!("text entity expected");
                };
                let Range::Byte(range) = fragment.range else {
                    panic!("chunked entity expected");
                };
                let start = usize::try_from(range.start_offset()).expect("fragment start");
                let end = usize::try_from(range.end_offset()).expect("fragment end");
                let content = Content::Code(text[start..end].to_owned());
                let vector =
                    vector_content_for_fragment(&content, entity.metadata.as_ref(), Some(120));
                let [Content::Code(vector)] = vector.as_slice() else {
                    panic!("text embedding");
                };
                assert!(crate::utils::utf16_len(vector) <= 120);
                assert!(vector.starts_with("symbol: function"));
            }
        }
    }

    #[test]
    fn remaps_component_script_blocks_and_preserves_fallbacks() {
        let source = test_source(
            FileFormat::Svelte,
            "fixture.svelte",
            &[
                "<h1>你好 😀</h1>",
                "<script>",
                "export const first = () => 1;",
                "</script>",
                "<p>中间</p>",
                "<script lang=\"ts\">",
                "export function second(value: number) { return value; }",
                "</script>",
            ]
            .join("\r\n"),
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("svelte extraction");
        let first = named(&fragments, "first");
        let second = named(&fragments, "second");
        assert_source_backed(&source, first);
        assert_source_backed(&source, second);
        assert!(matches!(
            first.source_range(),
            Range::Text(range) if range.start_line() == 3
        ));
        assert!(matches!(
            second.source_range(),
            Range::Text(range) if range.start_line() == 7
        ));

        let inline_script = test_source(
            FileFormat::Vue,
            "inline.vue",
            "<p>你好 😀</p><script>export function inline() { return 1; }</script>",
        );
        let fragments =
            extract(&inline_script, ChunkOptions::default()).expect("inline script extraction");
        let inline = named(&fragments, "inline");
        assert_source_backed(&inline_script, inline);
        let Range::Text(range) = inline.source_range() else {
            panic!("text range expected");
        };
        assert_eq!(range.start_line(), 1);
        assert_eq!(
            range.start_byte_column(),
            "<p>你好 😀</p><script>export ".len()
        );

        let plain_script = test_source(
            FileFormat::Vue,
            "plain.vue",
            "<template>你好 😀</template>\r\n<script lang=\"ts\">\r\n// 没有声明\r\n</script>",
        );
        let fallback = extract(&plain_script, ChunkOptions::default()).expect("script fallback");
        assert_eq!(fallback.len(), 1);
        assert_source_backed(&plain_script, &fallback[0]);
        assert_eq!(
            test_content(&fallback[0]),
            Content::Code("\r\n// 没有声明\r\n".to_owned())
        );
        assert!(test_metadata(&fallback[0]).is_none());
        assert!(matches!(
            fallback[0].source_range(),
            Range::Text(range) if range.end_line() == 4 && range.end_byte_column() == 0
        ));

        let no_script = test_source(FileFormat::Svelte, "plain.svelte", "<h1>No script</h1>");
        let fallback = extract(&no_script, ChunkOptions::default()).expect("component fallback");
        assert_eq!(fallback.len(), 1);
        assert_eq!(
            test_content(&fallback[0]),
            Content::Code(no_script.text.into_owned())
        );
        assert!(test_metadata(&fallback[0]).is_none());
    }

    #[test]
    fn preserves_local_fragment_ranges_across_component_script_blocks() {
        let body = (0..12)
            .map(|index| format!("  const value{index} = step({index});"))
            .collect::<Vec<_>>()
            .join("\r\n");
        let text = format!(
            "<p>你好 😀</p><script>export function first() {{\r\n{body}\r\n}}\r\n</script>\r\n\
             <script lang=\"ts\">export function second() {{\r\n{body}\r\n}}\r\n</script>"
        );
        for (format, path) in [
            (FileFormat::Vue, "fixture.vue"),
            (FileFormat::Svelte, "fixture.svelte"),
        ] {
            let source = test_source(format, path, &text);
            let fragments = extract(
                &source,
                ChunkOptions {
                    max_chunk_chars: Some(100),
                    chunk_overlap_chars: Some(10),
                },
            )
            .expect("component extraction");
            let first = named(&fragments, "first");
            let second = named(&fragments, "second");
            assert!(first.fragments.len() > 1);
            assert!(second.fragments.len() > 1);
            assert_ne!(first.index, second.index);
            for (index, entity) in fragments.iter().enumerate() {
                assert_eq!(entity.index, index);
                assert_source_backed(&source, entity);
            }
        }
    }

    #[test]
    fn unicode_windows_are_source_backed_and_character_bounded() {
        let source = test_source(
            FileFormat::TypeScript,
            "unicode.ts",
            &format!(
                "export function emoji() {{ return \"{}\"; }}",
                "😀".repeat(80)
            ),
        );
        for (max_chars, overlap_chars) in [(1, 0), (31, 7)] {
            let fragments = extract(
                &source,
                ChunkOptions {
                    max_chunk_chars: Some(max_chars),
                    chunk_overlap_chars: Some(overlap_chars),
                },
            )
            .expect("unicode extraction");
            let entity = named(&fragments, "emoji");
            assert!(entity.fragments.len() > 2);
            assert_source_backed(&source, entity);
            for fragment in &entity.fragments {
                let Content::Code(text) = &entity.content else {
                    panic!("text entity expected");
                };
                let Range::Byte(range) = fragment.range else {
                    panic!("chunked entity expected");
                };
                let start = usize::try_from(range.start_offset()).expect("fragment start");
                let end = usize::try_from(range.end_offset()).expect("fragment end");
                assert!(text[start..end].chars().count() <= max_chars);
            }
        }
    }

    #[test]
    fn reports_utf8_byte_offsets_before_structured_entities() {
        let source = test_source(
            FileFormat::TypeScript,
            "offsets.ts",
            "const prefix = \"你好 😀\";\r\nexport function afterEmoji() { return true; }",
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("offset extraction");
        let fragment = named(&fragments, "afterEmoji");
        assert_source_backed(&source, fragment);
        let Range::Text(range) = *fragment.source_range() else {
            panic!("text range expected");
        };
        assert_eq!(
            range,
            TextRange::from_coordinates(
                "const prefix = \"你好 😀\";\r\nexport ".len(),
                source.text.len(),
                2,
                2,
                "export ".len(),
                "export function afterEmoji() { return true; }".len(),
            )
            .expect("function coordinates")
        );
    }

    #[test]
    fn csharp_local_function_is_nested_entity_with_enclosing_breadcrumb() {
        let source = test_source(
            FileFormat::CSharp,
            "Service.cs",
            &[
                "namespace Acme {",
                "    class Service {",
                "        void Run() {",
                "            int Helper(int value) { return value + 1; }",
                "            _ = Helper(1);",
                "        }",
                "    }",
                "}",
            ]
            .join("\n"),
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("csharp extraction");
        let helper = named(&fragments, "Helper");
        assert_eq!(
            fragments
                .iter()
                .filter(|fragment| matches!(
                    &test_metadata(fragment),
                    Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(name), .. })) if name == "Helper"
                ))
                .count(),
            1,
            "local function emitted exactly once"
        );
        assert!(matches!(
            test_metadata(helper).cloned(),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Function),
                scope: Some(scope),
                ..
            })) if scope == "Acme::Service::Run"
        ));
    }

    #[test]
    fn python_nested_def_is_entity_with_enclosing_breadcrumb() {
        let source = test_source(
            FileFormat::Python,
            "nested.py",
            "def outer():\n    def inner():\n        return 1\n    return inner()",
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("python extraction");
        let inner = named(&fragments, "inner");
        assert!(matches!(
            test_metadata(inner).cloned(),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Function),
                scope: Some(scope),
                ..
            })) if scope == "outer"
        ));
    }

    #[test]
    fn python_decorated_function_nested_def_is_not_duplicated() {
        let source = test_source(
            FileFormat::Python,
            "decorated.py",
            "def register(function):\n    return function\n\n@register\ndef outer():\n    def inner():\n        return 1\n    return inner",
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("python extraction");
        for name in ["outer", "inner"] {
            assert_eq!(
                fragments
                    .iter()
                    .filter(|fragment| matches!(
                        &test_metadata(fragment),
                        Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(symbol), .. })) if symbol == name
                    ))
                    .count(),
                1,
                "{name} emitted exactly once"
            );
        }
        let inner = named(&fragments, "inner");
        assert!(matches!(
            test_metadata(inner).cloned(),
            Some(EntityMetadata::Code(CodeMetadata { scope: Some(scope), .. })) if scope == "outer"
        ));
    }

    #[test]
    fn javascript_nested_function_declaration_is_entity() {
        let source = test_source(
            FileFormat::JavaScript,
            "nested.js",
            "function outer() {\n  function inner() { return 1; }\n  return inner();\n}",
        );
        let fragments = extract(&source, ChunkOptions::default()).expect("javascript extraction");
        let inner = named(&fragments, "inner");
        assert!(matches!(
            test_metadata(inner).cloned(),
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Function),
                scope: Some(scope),
                ..
            })) if scope == "outer"
        ));
    }

    #[test]
    fn syntax_error_falls_back_to_plain_text_without_bogus_symbols() {
        let source = test_source(
            FileFormat::Python,
            "broken.py",
            "def broken():\n    return ) BROKEN_TOKEN_XYZZY",
        );
        let mut profile = ExtractionProfile::default();
        let output = extract_for_indexing(&source, ChunkOptions::default(), &mut profile)
            .expect("fallback extraction");
        assert_eq!(profile.code_parse_error_fallbacks, 1);
        assert!(!output.fragments.is_empty());
        assert!(
            output
                .fragments
                .iter()
                .all(|fragment| test_metadata(fragment).is_none()),
            "no entities are fabricated from the ERROR tree"
        );
        let text = output
            .fragments
            .iter()
            .map(|fragment| match test_content(fragment) {
                Content::Code(text) => text.clone(),
                _ => panic!("code fallback expected"),
            })
            .collect::<String>();
        assert!(
            text.contains("def broken"),
            "fallback keeps source searchable"
        );
        assert!(text.contains("BROKEN_TOKEN_XYZZY"));
    }

    /// Equivalence gate for the arena-native experiment: dumps, for every
    /// extracted entity, one canonical JSONL line (relative path, byte
    /// range, serialized metadata). Run twice (baseline branch and arena
    /// branch) over the same root and diff the outputs; they must be
    /// byte-identical. Env-gated, no-op without the variables.
    ///
    /// ZG_SNAPSHOT_ROOT=/path/to/root ZG_SNAPSHOT_OUT=/tmp/snap.jsonl \
    ///   cargo test -p zg-engine --lib dump_entity_metadata_snapshot
    #[test]
    fn dump_entity_metadata_snapshot() {
        let (Ok(root), Ok(out)) = (
            std::env::var("ZG_SNAPSHOT_ROOT"),
            std::env::var("ZG_SNAPSHOT_OUT"),
        ) else {
            return;
        };
        let root = std::path::PathBuf::from(root);
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if entry.file_name() != ".zvec-grep" && entry.file_name() != ".git" {
                        stack.push(path);
                    }
                } else {
                    files.push(path);
                }
            }
        }
        files.sort();
        let mut lines: Vec<String> = Vec::new();
        for path in &files {
            let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let Some(format) = FileFormat::ALL
                .iter()
                .copied()
                .find(|f| f != &FileFormat::Unknown && f.extensions().iter().any(|e| file_name.ends_with(&format!(".{e}"))))
            else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(path) else { continue };
            let relative = path
                .strip_prefix(&root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            let source = super::super::TextSource {
                relative_path: crate::domain::SourcePath::new(&relative)
                    .expect("relative path"),
                formats: vec![format],
                text: std::borrow::Cow::Owned(text),
            };
            let mut profile = ExtractionProfile::default();
            let Ok(extracted) =
                extract_for_indexing(&source, ChunkOptions::default(), &mut profile)
            else {
                lines.push(format!("{{\"path\":{},\"error\":true}}", serde_json::to_string(&relative).unwrap()));
                continue;
            };
            for entity in &extracted.fragments {
                let metadata = entity
                    .metadata
                    .as_ref()
                    .map(|m| serde_json::to_value(m).expect("metadata json"));
                lines.push(format!(
                    "{{\"metadata\":{},\"path\":{},\"range\":{}}}",
                    serde_json::to_string(&metadata).unwrap(),
                    serde_json::to_string(&relative).unwrap(),
                    serde_json::to_string(&entity.source_range).unwrap(),
                ));
            }
        }
        lines.sort();
        std::fs::write(&out, lines.join("\n") + "\n").expect("write snapshot");
    }

    #[test]
    fn unsupported_and_declaration_free_code_fall_back_to_plain_text() {
        for source in [
            test_source(FileFormat::Ruby, "fixture.rb", "puts 'hello'"),
            test_source(FileFormat::TypeScript, "plain.ts", "// no declarations"),
        ] {
            let fragments = extract(&source, ChunkOptions::default()).expect("fallback");
            assert_eq!(fragments.len(), 1);
            assert_eq!(
                test_content(&fragments[0]),
                Content::Code(source.text.into_owned())
            );
            assert!(test_metadata(&fragments[0]).is_none());
        }
    }
}
