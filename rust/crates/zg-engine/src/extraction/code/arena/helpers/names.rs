use super::*;

pub(in crate::extraction::code) fn is_c_function_type(arena: &Arena, idx: u32) -> bool {
    arena.kind_is_any(
        idx,
        &[
            arena.id_declaration,
            arena.id_field_declaration,
            arena.id_function_definition,
            arena.id_macro_type_specifier,
        ],
    )
}

pub(in crate::extraction::code) fn find_identifier_leaf(
    arena: &Arena,
    mut idx: u32,
) -> Option<u32> {
    for _ in 0..16 {
        if arena.is_identifier_like(idx) {
            return Some(idx);
        }
        if arena.kind_is_any(
            idx,
            &[
                arena.id_array_declarator,
                arena.id_function_declarator,
                arena.id_init_declarator,
                arena.id_parenthesized_declarator,
                arena.id_pointer_declarator,
                arena.id_reference_declarator,
            ],
        ) {
            idx = arena.by_field(idx, "declarator")?;
        } else {
            return None;
        }
    }
    None
}

pub(in crate::extraction::code) fn extract_raw_c_function_name(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    let declarator = arena
        .by_field(idx, "declarator")
        .or_else(|| arena.first_in_subtree(idx, arena.id_function_declarator));
    if let Some(name) = declarator.and_then(|item| find_identifier_leaf(arena, item)) {
        let name = arena.text(name, source);
        if is_simple_c_identifier(name) {
            return Some(name.to_owned());
        }
    }
    extract_c_function_name(
        declarator.map_or_else(|| arena.text(idx, source), |item| arena.text(item, source)),
    )
}

pub(in crate::extraction::code) fn extract_c_family_name(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    if is_c_function_type(arena, idx) {
        return extract_raw_c_function_name(arena, idx, source)
            .map(|name| name.rsplit("::").next().unwrap_or(&name).to_owned());
    }
    if let Some(name) = arena.by_field(idx, "name") {
        return Some(
            arena
                .text(find_identifier_leaf(arena, name).unwrap_or(name), source)
                .to_owned(),
        );
    }
    if arena.kind_is_id(idx, arena.id_type_definition) {
        return arena
            .by_field(idx, "declarator")
            .and_then(|item| find_identifier_leaf(arena, item))
            .map(|name| arena.text(name, source).to_owned());
    }
    None
}

pub(in crate::extraction::code) fn name_field(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    arena
        .by_field(idx, "name")
        .map(|child| arena.text(child, source).to_owned())
        .or_else(|| {
            arena
                .first_by_kinds(
                    idx,
                    &[
                        arena.id_identifier,
                        arena.id_property_identifier,
                        arena.id_type_identifier,
                    ],
                )
                .map(|child| arena.text(child, source).to_owned())
        })
}

pub(in crate::extraction::code) fn field_text(
    arena: &Arena,
    idx: u32,
    field: &str,
    source: &[u8],
) -> Option<String> {
    arena
        .by_field(idx, field)
        .map(|child| arena.text(child, source).to_owned())
}

pub(in crate::extraction::code) fn has_function_value(arena: &Arena, idx: u32) -> bool {
    let value = arena.by_field(idx, "value").or_else(|| {
        arena.first_by_kinds(
            idx,
            &[arena.id_arrow_function, arena.id_function_expression],
        )
    });
    value.is_some_and(|item| arena.contains_function_value(item))
}

pub(in crate::extraction::code) fn exported_object_function_entities(
    arena: &Arena,
    idx: u32,
) -> Vec<u32> {
    if !arena.kind_is_id(idx, arena.id_variable_declarator)
        || arena
            .closest_ancestor(idx, arena.id_export_statement)
            .is_none()
    {
        return Vec::new();
    }
    let Some(value) = arena.by_field(idx, "value") else {
        return Vec::new();
    };
    if !arena.kind_is_any(value, &[arena.id_object, arena.id_object_expression]) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut child = arena.first_named_child(value);
    while child != MAX_IDX {
        if (arena.kind_is_id(child, arena.id_pair) && has_function_value(arena, child))
            || arena.kind_is_id(child, arena.id_method_definition)
        {
            out.push(child);
        }
        child = arena.next_named_sibling(child);
    }
    out
}

pub(in crate::extraction::code) fn exported_object_entities(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
) -> Vec<u32> {
    let _ = adapter;
    exported_object_function_entities(arena, idx)
}

pub(in crate::extraction::code) fn inner_python_definition(arena: &Arena, idx: u32) -> Option<u32> {
    if !arena.kind_is_id(idx, arena.id_decorated_definition) {
        return None;
    }
    arena.first_by_kinds(
        idx,
        &[arena.id_function_definition, arena.id_class_definition],
    )
}

pub(in crate::extraction::code) fn should_index_entity(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    has_function: bool,
    exported_nonempty: bool,
    in_exported_object: bool,
) -> bool {
    match adapter.language() {
        Language::C | Language::Cpp => {
            if arena.kind_is_any(idx, &[arena.id_declaration, arena.id_field_declaration]) {
                arena.has_function_declarator(idx)
            } else {
                true
            }
        }
        Language::JavaScript | Language::TypeScript => should_index_javascript_typescript_entity(
            arena,
            idx,
            has_function,
            exported_nonempty,
            in_exported_object,
        ),
        Language::Java
            if arena.kind_is_any(
                idx,
                &[arena.id_field_declaration, arena.id_constant_declaration],
            ) =>
        {
            arena.count_kind(idx, arena.id_variable_declarator) == 1 && !arena.has_class_body(idx)
        }
        _ => true,
    }
}

pub(in crate::extraction::code) fn should_index_javascript_typescript_entity(
    arena: &Arena,
    idx: u32,
    has_function: bool,
    exported_nonempty: bool,
    in_exported_object: bool,
) -> bool {
    if arena.kind_is_id(idx, arena.id_method_definition)
        && arena.parent(idx).is_some_and(|parent| {
            arena.kind_is_any(parent, &[arena.id_object, arena.id_object_expression])
        })
    {
        return false;
    }
    if arena.kind_is_id(idx, arena.id_pair) {
        return has_function && in_exported_object;
    }
    if !arena.kind_is_any(
        idx,
        &[
            arena.id_field_definition,
            arena.id_public_field_definition,
            arena.id_variable_declarator,
        ],
    ) {
        return true;
    }
    if arena.kind_is_id(idx, arena.id_variable_declarator) && exported_nonempty {
        return true;
    }
    if !has_function && arena.has_class_body(idx) {
        return false;
    }
    if arena.kind_is_id(idx, arena.id_variable_declarator) {
        return arena
            .by_field(idx, "name")
            .is_some_and(|name| arena.kind_is_id(name, arena.id_identifier));
    }
    true
}

pub(in crate::extraction::code) fn should_enter_scope(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
) -> bool {
    match adapter.language() {
        Language::Go if arena.kind_is_id(idx, arena.id_type_spec) => {
            arena.by_field(idx, "type").is_some_and(|kind| {
                arena.kind_is_any(kind, &[arena.id_interface_type, arena.id_struct_type])
            })
        }
        Language::Python if arena.kind_is_id(idx, arena.id_decorated_definition) => {
            inner_python_definition(arena, idx)
                .is_some_and(|inner| arena.kind_is_id(inner, arena.id_class_definition))
        }
        _ => true,
    }
}

pub(in crate::extraction::code) fn is_scope(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
) -> bool {
    arena.scope_ids.contains(&arena.node(idx).kind) && should_enter_scope(adapter, arena, idx)
}

pub(in crate::extraction::code) fn is_entity(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    has_function: bool,
    exported_nonempty: bool,
    in_exported_object: bool,
) -> bool {
    arena.entity_ids.contains(&arena.node(idx).kind)
        && should_index_entity(
            adapter,
            arena,
            idx,
            has_function,
            exported_nonempty,
            in_exported_object,
        )
}

pub(in crate::extraction::code) fn resolve_entities(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    exported: &[u32],
) -> Vec<u32> {
    if matches!(
        adapter.language(),
        Language::JavaScript | Language::TypeScript
    ) && arena.kind_is_id(idx, arena.id_variable_declarator)
        && !exported.is_empty()
    {
        return exported.to_vec();
    }
    if adapter.language() == Language::CSharp {
        if arena.kind_is_any(
            idx,
            &[
                arena.id_namespace_declaration,
                arena.id_file_scoped_namespace_declaration,
            ],
        ) {
            return arena
                .by_field(idx, "name")
                .map_or_else(|| vec![idx], |name| vec![name]);
        }
        if arena.kind_is_any(
            idx,
            &[arena.id_field_declaration, arena.id_event_field_declaration],
        ) {
            let declarators = arena.field_declarators(idx);
            if !declarators.is_empty() {
                return declarators;
            }
        }
    }
    vec![idx]
}

pub(in crate::extraction::code) fn enter_scope_node(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
) -> u32 {
    match adapter.language() {
        Language::Go => arena.by_field(idx, "type").unwrap_or(idx),
        Language::Python if arena.kind_is_id(idx, arena.id_decorated_definition) => {
            inner_python_definition(arena, idx)
                .filter(|inner| arena.kind_is_id(*inner, arena.id_class_definition))
                .unwrap_or(idx)
        }
        _ => idx,
    }
}

pub(in crate::extraction::code) fn entity_descent_node(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
) -> u32 {
    match adapter.language() {
        Language::Python if arena.kind_is_id(idx, arena.id_decorated_definition) => {
            inner_python_definition(arena, idx).unwrap_or(idx)
        }
        _ => idx,
    }
}

pub(in crate::extraction::code) fn extract_name(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    match adapter.language() {
        Language::C | Language::Cpp => extract_c_family_name(arena, idx, source),
        Language::CSharp => extract_csharp_name(arena, idx, source),
        Language::Go => arena
            .by_field(idx, "name")
            .map(|child| arena.text(child, source).to_owned()),
        Language::Java
            if arena.kind_is_any(
                idx,
                &[arena.id_field_declaration, arena.id_constant_declaration],
            ) =>
        {
            arena
                .by_field(idx, "declarator")
                .and_then(|declarator| field_text(arena, declarator, "name", source))
        }
        Language::Java => name_field(arena, idx, source),
        Language::JavaScript | Language::TypeScript => {
            if arena.kind_is_id(idx, arena.id_pair) {
                arena.by_field(idx, "key").map(|child| {
                    arena
                        .text(child, source)
                        .trim_matches(['\'', '"', '`'])
                        .to_owned()
                })
            } else {
                name_field(arena, idx, source)
            }
        }
        Language::Python => {
            if arena.kind_is_id(idx, arena.id_decorated_definition) {
                inner_python_definition(arena, idx)
                    .and_then(|inner| field_text(arena, inner, "name", source))
            } else {
                arena
                    .by_field(idx, "name")
                    .map(|child| arena.text(child, source).to_owned())
            }
        }
        Language::Rust => {
            if arena.kind_is_id(idx, arena.id_impl_item) {
                arena
                    .by_field(idx, "type")
                    .map(|child| arena.text(child, source).to_owned())
            } else {
                arena
                    .by_field(idx, "name")
                    .map(|child| arena.text(child, source).to_owned())
            }
        }
    }
}
