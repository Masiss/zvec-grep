//! Arena walking for code extraction (extracted from code.rs).

use super::*;

pub(super) fn walk_arena(
    arena: &Arena,
    adapter: &LanguageAdapter,
    source: &[u8],
    breadcrumb: &mut Vec<String>,
    out: &mut Vec<CodeEntity>,
    profile: &mut ExtractionProfile,
    ctx: &mut WalkContext,
) {
    let mut stack: Vec<WalkFrame> = Vec::new();
    push_walk_frame(
        &mut stack, arena, adapter, source, 0, false, false, None, breadcrumb,
    );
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
        if arena.kind_is_id(child, arena.id_file_scoped_namespace_declaration) {
            let saved_snapshot = stack
                .last()
                .and_then(|frame| frame.saved_breadcrumb.clone());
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
            let exported = if arena.kind_is_id(child, arena.id_variable_declarator) && ctx.in_export
            {
                arena::exported_object_entities(adapter, arena, child)
            } else {
                Vec::new()
            };
            let has_function = arena.kind_is_any(
                child,
                &[
                    arena.id_pair,
                    arena.id_field_definition,
                    arena.id_public_field_definition,
                    arena.id_variable_declarator,
                ],
            ) && arena::has_function_value(arena, child);
            (has_function, exported)
        } else {
            (false, Vec::new())
        };
        let js_facts_elapsed = kind_started.elapsed();
        profile.code_walk_js_facts = profile.code_walk_js_facts.saturating_add(js_facts_elapsed);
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
                profile.code_walk_suffix = profile.code_walk_suffix.saturating_add(sub_suffix);
                profile.code_walk_signature =
                    profile.code_walk_signature.saturating_add(sub_signature);
                profile.code_walk_doc = profile.code_walk_doc.saturating_add(sub_doc);
                let sub_total = sub_name + sub_suffix + sub_signature + sub_doc;
                profile.code_walk_extractors = profile
                    .code_walk_extractors
                    .saturating_add(extractor_total.saturating_sub(sub_total));
                let _ = (
                    &mut sub_name,
                    &mut sub_suffix,
                    &mut sub_signature,
                    &mut sub_doc,
                );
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
            push_walk_frame(
                &mut stack,
                arena,
                adapter,
                source,
                target,
                false,
                pushed,
                Some(saved_ctx),
                breadcrumb,
            );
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
                push_walk_frame(
                    &mut stack,
                    arena,
                    adapter,
                    source,
                    target,
                    true,
                    pushed,
                    Some(saved_ctx),
                    breadcrumb,
                );
            } else if let Some(parent) = stack.last_mut()
                && let Some(swapped) = parent.pending_swapped.take()
            {
                *breadcrumb = swapped;
            }
        } else {
            let saved_ctx = enter_child_ctx(ctx, adapter, arena, source, frame_node, child);
            push_walk_frame(
                &mut stack,
                arena,
                adapter,
                source,
                child,
                frame_functions_only,
                false,
                Some(saved_ctx),
                breadcrumb,
            );
        }
    }
}

/// Whole-declaration spans used to decide which C# source bytes are not covered.
/// Field declarators and namespace name nodes are resolved entities; their
/// enclosing declarations carry the actual source text.
pub(super) fn csharp_coverage_ranges(
    entities: &[CodeEntity],
    arena: &Arena,
) -> Vec<(usize, usize)> {
    let mut ranges = entities
        .iter()
        .map(|entity| {
            let idx = entity.node_idx;
            let range_of = |node_idx: u32| {
                let node = arena.node(node_idx);
                (node.start_byte as usize, node.end_byte as usize)
            };
            if arena.kind_is_any(idx, &[arena.id_identifier, arena.id_qualified_name])
                && arena.parent(idx).is_some_and(|parent| {
                    arena.kind_is_any(
                        parent,
                        &[
                            arena.id_namespace_declaration,
                            arena.id_file_scoped_namespace_declaration,
                        ],
                    )
                })
            {
                // A block namespace entity carries only its name; covering its body
                // would hide comments/usings inside it without indexing them. Cover
                // the declaration header instead and let gaps cover the rest.
                return arena.parent(idx).map_or_else(
                    || range_of(idx),
                    |parent| {
                        if arena.kind_is_id(parent, arena.id_namespace_declaration) {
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
            let node_idx = if arena.kind_is_id(idx, arena.id_variable_declarator) {
                arena
                    .parent(idx)
                    .and_then(|declaration| arena.parent(declaration))
                    .filter(|holder| {
                        arena.kind_is_any(
                            *holder,
                            &[arena.id_field_declaration, arena.id_event_field_declaration],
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

pub(super) fn append_csharp_gap_entities(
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

pub(super) fn append_gap(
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

pub(super) fn append_entity(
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

pub(super) fn code_entity_metadata(entity: CodeEntity) -> EntityMetadata {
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
