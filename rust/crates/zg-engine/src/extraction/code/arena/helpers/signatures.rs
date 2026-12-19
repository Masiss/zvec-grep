use super::*;

pub(in crate::extraction::code) fn extract_signature(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    match adapter.language() {
        Language::CSharp => extract_csharp_signature(arena, idx, source),
        Language::JavaScript | Language::TypeScript => {
            extract_javascript_signature(arena, idx, source)
        }
        Language::Python => {
            let definition = inner_python_definition(arena, idx).unwrap_or(idx);
            if definition == idx {
                extract_generic_signature(arena, idx, source, true)
            } else {
                extract_generic_signature(arena, definition, source, false)
            }
        }
        _ => extract_generic_signature(arena, idx, source, true),
    }
}

pub(in crate::extraction::code) fn extract_csharp_signature(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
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
        return Some(format!("namespace {}", arena.text(idx, source).trim()));
    }
    if arena.kind_is_id(idx, arena.id_variable_declarator) {
        extract_csharp_field_signature(arena, idx, source)
    } else if arena.kind_is_id(idx, arena.id_enum_member_declaration) {
        arena
            .by_field(idx, "name")
            .map(|child| arena.text(child, source).to_owned())
    } else {
        extract_generic_signature(arena, idx, source, true)
    }
}

pub(in crate::extraction::code) fn extract_csharp_field_signature(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    let name = field_text(arena, idx, "name", source)?;
    let declaration = arena.parent(idx)?;
    if !arena.kind_is_id(declaration, arena.id_variable_declaration) {
        return Some(name);
    }
    let type_name = field_text(arena, declaration, "type", source)?;
    let holder = arena.parent(declaration)?;
    let mut signature = String::new();
    if arena.kind_is_any(
        holder,
        &[arena.id_field_declaration, arena.id_event_field_declaration],
    ) {
        let mut child = arena.first_named_child(holder);
        while child != MAX_IDX {
            if arena.kind_is_id(child, arena.id_modifier) {
                signature.push_str(arena.text(child, source).trim());
                signature.push(' ');
            }
            child = arena.next_named_sibling(child);
        }
        if arena.kind_is_id(holder, arena.id_event_field_declaration) {
            signature.push_str("event ");
        }
    }
    signature.push_str(type_name.trim());
    signature.push(' ');
    signature.push_str(&name);
    Some(signature)
}

pub(in crate::extraction::code) fn extract_javascript_signature(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    let mut signature = if let Some(value) = arena.by_field(idx, "value").filter(|value| {
        arena.kind_is_any(
            *value,
            &[
                arena.id_arrow_function,
                arena.id_function_expression,
                arena.id_generator_function,
            ],
        )
    }) {
        let prefix =
            extract_signature_prefix(arena, idx, source, arena.node(value).start_byte as usize);
        format!(
            "{} {}",
            prefix.trim(),
            extract_generic_signature(arena, value, source, false)?
        )
    } else {
        extract_generic_signature(arena, idx, source, true)?
    };
    let mut declaration = idx;
    if let Some(parent) = arena.parent(idx).filter(|parent| {
        arena.kind_is_id(idx, arena.id_variable_declarator)
            && arena.kind_is_any(
                *parent,
                &[arena.id_lexical_declaration, arena.id_variable_declaration],
            )
    }) {
        // Legacy used `child_by_field_name("kind")` or the first child
        // (the unnamed keyword token). Over named nodes the fallback is
        // the leading alphabetic token at the parent's start byte.
        let keyword = match arena.by_field(parent, "kind") {
            Some(kind_idx) => arena.text(kind_idx, source).to_owned(),
            None => {
                let start = arena.node(parent).start_byte as usize;
                let end = source[start..]
                    .iter()
                    .position(|byte| !byte.is_ascii_alphabetic())
                    .map_or(source.len(), |offset| start + offset);
                if end == start {
                    return None;
                }
                std::str::from_utf8(&source[start..end]).ok()?.to_owned()
            }
        };
        signature = format!("{keyword} {signature}");
        declaration = parent;
    }
    while let Some(wrapper) = arena.parent(declaration).filter(|parent| {
        arena.kind_is_any(
            *parent,
            &[arena.id_ambient_declaration, arena.id_export_statement],
        )
    }) {
        let prefix = extract_signature_prefix(
            arena,
            wrapper,
            source,
            arena.node(declaration).start_byte as usize,
        );
        signature = format!("{} {signature}", prefix.trim());
        declaration = wrapper;
    }
    Some(signature)
}

pub(in crate::extraction::code) fn extract_generic_signature(
    arena: &Arena,
    idx: u32,
    source: &[u8],
    has_scan: bool,
) -> Option<String> {
    let known_body = has_scan.then(|| {
        arena.by_field(idx, "body").or_else(|| {
            arena.first_by_kinds(
                idx,
                &[
                    arena.id_statement_block,
                    arena.id_compound_statement,
                    arena.id_block,
                    arena.id_class_body,
                    arena.id_declaration_list,
                    arena.id_field_declaration_list,
                    arena.id_accessor_list,
                ],
            )
        })
    });
    let known_body = known_body.flatten();
    let mut raw = String::new();
    append_signature(
        arena,
        idx,
        source,
        arena.node(idx).end_byte as usize,
        false,
        &mut raw,
        known_body,
    );
    let signature = raw.trim().trim_end_matches(['{', ';']).trim();
    (!signature.is_empty()).then(|| signature.to_owned())
}

pub(in crate::extraction::code) fn extract_signature_prefix(
    arena: &Arena,
    idx: u32,
    source: &[u8],
    end_byte: usize,
) -> String {
    let mut prefix = String::new();
    append_signature(arena, idx, source, end_byte, false, &mut prefix, None);
    prefix
}

// Empty nested bodies preserve declaration suffixes, such as a C typedef's alias.
pub(in crate::extraction::code) fn append_signature(
    arena: &Arena,
    idx: u32,
    source: &[u8],
    end_byte: usize,
    nested: bool,
    out: &mut String,
    known_body: Option<u32>,
) {
    if arena.kind_is_any(
        idx,
        &[
            arena.id_comment,
            arena.id_line_comment,
            arena.id_block_comment,
            arena.id_documentation_comment,
            arena.id_attribute_item,
            arena.id_attribute_list,
            arena.id_inner_attribute_item,
            arena.id_attribute_specifier,
            arena.id_attribute_declaration,
            arena.id_annotation,
            arena.id_marker_annotation,
            arena.id_decorator,
            arena.id_constructor_initializer,
        ],
    ) {
        out.push(' ');
        return;
    }
    let body = known_body.or_else(|| {
        arena.by_field(idx, "body").or_else(|| {
            arena.first_by_kinds(
                idx,
                &[
                    arena.id_statement_block,
                    arena.id_compound_statement,
                    arena.id_block,
                    arena.id_class_body,
                    arena.id_declaration_list,
                    arena.id_field_declaration_list,
                    arena.id_accessor_list,
                ],
            )
        })
    });
    let body = body.or_else(|| {
        arena
            .kind_is_any(
                idx,
                &[arena.id_property_declaration, arena.id_indexer_declaration],
            )
            .then(|| arena.by_field(idx, "value"))
            .flatten()
    });
    let mut offset = arena.node(idx).start_byte as usize;
    let mut child = arena.first_named_child(idx);
    while child != MAX_IDX {
        let child_start = arena.node(child).start_byte as usize;
        let child_end = arena.node(child).end_byte as usize;
        if child_start >= end_byte {
            break;
        }
        out.push_str(std::str::from_utf8(&source[offset..child_start]).unwrap_or_default());
        if Some(child) == body {
            if !nested {
                return;
            }
            out.push_str("{}");
        } else if arena.kind_is_any(child, &[arena.id_object, arena.id_object_expression])
            && arena.kind_is_any(
                idx,
                &[
                    arena.id_field_definition,
                    arena.id_public_field_definition,
                    arena.id_variable_declarator,
                ],
            )
            && arena.by_field(idx, "value") == Some(child)
        {
            out.push_str("{}");
        } else {
            append_signature(arena, child, source, child_end, true, out, None);
        }
        offset = child_end;
        child = arena.next_named_sibling(child);
    }
    out.push_str(std::str::from_utf8(&source[offset..end_byte]).unwrap_or_default());
}

pub(in crate::extraction::code) fn preceding_doc(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    if adapter.language() == Language::CSharp {
        extract_preceding_csharp_doc(arena, idx, source)
    } else {
        extract_preceding_doc(arena, idx, source)
    }
}

pub(in crate::extraction::code) fn is_comment_kind(arena: &Arena, idx: u32) -> bool {
    arena.kind_is_any(
        idx,
        &[
            arena.id_comment,
            arena.id_line_comment,
            arena.id_block_comment,
            arena.id_documentation_comment,
        ],
    )
}

pub(in crate::extraction::code) fn extract_preceding_csharp_doc(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    let mut comments = Vec::new();
    let mut sibling = arena.prev_named_sibling(idx);
    while sibling != MAX_IDX {
        if !is_comment_kind(arena, sibling) {
            break;
        }
        let raw = arena.text(sibling, source).trim_start();
        if !(raw.starts_with("///") || raw.starts_with("/**")) {
            break;
        }
        comments.push(clean_comment_text(arena.text(sibling, source)));
        sibling = arena.prev_named_sibling(sibling);
    }
    comments.reverse();
    let doc = comments.join("\n").trim().to_owned();
    (!doc.is_empty()).then_some(doc)
}

pub(in crate::extraction::code) fn extract_preceding_doc(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    let mut comments = Vec::new();
    let mut sibling = arena.prev_named_sibling(idx);
    while sibling != MAX_IDX {
        let file_level = arena
            .parent(sibling)
            .is_some_and(|parent| arena.kind_is_id(parent, arena.id_source_file));
        if arena.kind_is_id(sibling, arena.id_attribute_item)
            || (file_level && arena.kind_is_id(sibling, arena.id_inner_attribute_item))
        {
            if let Some(doc) = extract_rust_doc_attribute(arena, sibling, source) {
                comments.push(doc);
            }
            sibling = arena.prev_named_sibling(sibling);
            continue;
        }
        if !is_comment_kind(arena, sibling)
            || (!file_level && arena.by_field(sibling, "inner").is_some())
        {
            break;
        }
        comments.push(clean_comment_text(arena.text(sibling, source)));
        sibling = arena.prev_named_sibling(sibling);
    }
    comments.reverse();
    let doc = comments.join("\n").trim().to_owned();
    (!doc.is_empty()).then_some(doc)
}

pub(in crate::extraction::code) fn extract_rust_inner_doc(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    let body = arena.by_field(idx, "body")?;
    let mut comments = Vec::new();
    let mut child = arena.first_named_child(body);
    while child != MAX_IDX {
        if arena.kind_is_id(child, arena.id_inner_attribute_item) {
            if let Some(doc) = extract_rust_doc_attribute(arena, child, source) {
                comments.push(doc);
            }
        } else if is_comment_kind(arena, child) {
            if arena.by_field(child, "inner").is_some() {
                comments.push(clean_comment_text(arena.text(child, source)));
            }
        } else {
            break;
        }
        child = arena.next_named_sibling(child);
    }
    let doc = comments.join("\n").trim().to_owned();
    (!doc.is_empty()).then_some(doc)
}

pub(in crate::extraction::code) fn extract_rust_doc_attribute(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    let attribute = {
        let mut child = arena.first_named_child(idx);
        let mut found = None;
        while child != MAX_IDX {
            if arena.kind_is_id(child, arena.id_attribute) {
                found = Some(child);
                break;
            }
            child = arena.node(child).next_sibling;
        }
        found?
    };
    let name = {
        let mut child = arena.first_named_child(attribute);
        let mut found = None;
        while child != MAX_IDX {
            if !is_comment_kind(arena, child) {
                found = Some(child);
                break;
            }
            child = arena.node(child).next_sibling;
        }
        found?
    };
    if !arena.kind_is_id(name, arena.id_identifier) || arena.text(name, source) != "doc" {
        return None;
    }
    let value = arena.by_field(attribute, "value")?;
    let literal = if arena.has_error(attribute) && arena.kind_is_id(value, arena.id_string_literal)
    {
        // Legacy found the unnamed "=" child; over named nodes the "="
        // byte between the name and the value is located in the source.
        let range_start = arena.node(name).end_byte as usize;
        let range_end = arena.node(value).start_byte as usize;
        let assignment_end = source[range_start..range_end]
            .iter()
            .position(|byte| *byte == b'=')?;
        let assignment_end = range_start + assignment_end + 1;
        std::str::from_utf8(&source[assignment_end..arena.node(attribute).end_byte as usize])
            .ok()?
            .trim()
            .to_owned()
    } else {
        arena.text(value, source).to_owned()
    };
    match arena.kind_id(value) {
        kind if kind == arena.id_raw_string_literal => {
            let (hashes, rest) = literal.strip_prefix('r')?.split_once('"')?;
            if !hashes.chars().all(|ch| ch == '#') {
                return None;
            }
            rest.strip_suffix(&format!("\"{hashes}")).map(str::to_owned)
        }
        kind if kind == arena.id_string_literal => decode_rust_string(&literal),
        _ => None,
    }
}

pub(in crate::extraction::code) fn extract_doc_ctx(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    source: &[u8],
    doc_stack: Option<&[Option<Option<String>>]>,
) -> Option<String> {
    let mut documentation = preceding_doc(adapter, arena, idx, source);
    match doc_stack {
        Some(stack) => {
            for entry in stack.iter().rev() {
                match entry {
                    None => break,
                    Some(Some(outer)) => {
                        documentation = Some(match documentation {
                            Some(inner) => format!("{outer}\n{inner}"),
                            None => outer.clone(),
                        });
                    }
                    Some(None) => {}
                }
            }
        }
        None => {
            let mut declaration = idx;
            while let Some(parent) = arena
                .parent(declaration)
                .filter(|parent| adapter_is_doc_wrapper(adapter, arena, *parent))
            {
                if let Some(outer) = preceding_doc(adapter, arena, parent, source) {
                    documentation = Some(match documentation {
                        Some(inner) => format!("{outer}\n{inner}"),
                        None => outer,
                    });
                }
                declaration = parent;
            }
        }
    }
    if adapter.language() == Language::Rust {
        let inner = extract_rust_inner_doc(arena, idx, source);
        documentation = match (documentation, inner) {
            (Some(outer), Some(inner)) => Some(format!("{outer}\n{inner}")),
            (outer, inner) => outer.or(inner),
        };
    }
    documentation
}

pub(in crate::extraction::code) fn adapter_is_doc_wrapper(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
) -> bool {
    match adapter.language() {
        Language::JavaScript | Language::TypeScript => arena.kind_is_any(
            idx,
            &[
                arena.id_export_statement,
                arena.id_ambient_declaration,
                arena.id_lexical_declaration,
                arena.id_variable_declaration,
            ],
        ),
        Language::CSharp => arena.kind_is_any(
            idx,
            &[
                arena.id_variable_declaration,
                arena.id_field_declaration,
                arena.id_event_field_declaration,
            ],
        ),
        Language::Go => arena.kind_is_id(idx, arena.id_type_declaration),
        _ => false,
    }
}
