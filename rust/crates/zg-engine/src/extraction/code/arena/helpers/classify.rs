use super::*;

pub(in crate::extraction::code) fn extract_csharp_name(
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
        Some(arena.text(idx, source).trim().to_owned())
    } else if arena.kind_is_id(idx, arena.id_operator_declaration) {
        arena
            .by_field(idx, "operator")
            .map(|operator| format!("operator{}", arena.text(operator, source)))
    } else if arena.kind_is_id(idx, arena.id_conversion_operator_declaration) {
        arena
            .by_field(idx, "type")
            .map(|target| format!("operator {}", arena.text(target, source).trim()))
    } else if arena.kind_is_id(idx, arena.id_indexer_declaration) {
        Some("this".to_owned())
    } else {
        arena
            .by_field(idx, "name")
            .map(|child| arena.text(child, source).to_owned())
    }
}

pub(in crate::extraction::code) fn scope_suffix(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    source: &[u8],
    breadcrumb: &[String],
    exported_name: Option<&str>,
) -> Vec<String> {
    match adapter.language() {
        Language::C | Language::Cpp if is_c_function_type(arena, idx) => {
            let Some(name) = extract_raw_c_function_name(arena, idx, source) else {
                return Vec::new();
            };
            let mut qualifier = name
                .split("::")
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            qualifier.pop();
            if qualifier.is_empty() {
                return Vec::new();
            }
            if breadcrumb.last() == qualifier.first() {
                qualifier.remove(0);
            }
            qualifier
        }
        Language::Go if arena.kind_is_id(idx, arena.id_method_declaration) => {
            let Some(receiver) = arena.by_field(idx, "receiver") else {
                return Vec::new();
            };
            let Some(receiver_type) = arena
                .text(receiver, source)
                .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
                .rfind(|part| !part.is_empty())
            else {
                return Vec::new();
            };
            vec![receiver_type.to_owned()]
        }
        Language::JavaScript | Language::TypeScript => {
            exported_name.map_or_else(Vec::new, |name| vec![name.to_owned()])
        }
        _ => Vec::new(),
    }
}

pub(in crate::extraction::code) fn classify(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    has_function: bool,
) -> Option<SymbolType> {
    match adapter.language() {
        Language::C | Language::Cpp => classify_c_family(arena, idx),
        Language::CSharp => classify_csharp(arena, idx),
        Language::Go => classify_go(arena, idx),
        Language::Java if arena.kind_is_id(idx, arena.id_field_declaration) => {
            Some(SymbolType::Value)
        }
        Language::JavaScript | Language::TypeScript => {
            if arena.kind_is_any(
                idx,
                &[
                    arena.id_pair,
                    arena.id_field_definition,
                    arena.id_public_field_definition,
                    arena.id_variable_declarator,
                ],
            ) {
                return Some(if has_function {
                    SymbolType::Function
                } else {
                    SymbolType::Value
                });
            }
            classify_code_node(arena, idx)
        }
        _ => classify_code_node(arena, idx),
    }
}

pub(in crate::extraction::code) fn classify_c_family(
    arena: &Arena,
    idx: u32,
) -> Option<SymbolType> {
    if arena.kind_is_id(idx, arena.id_type_definition) {
        let definition = arena
            .by_field(idx, "type")
            .filter(|item| arena.by_field(*item, "body").is_some());
        match definition.map(|item| arena.kind_id(item)) {
            Some(kind) if kind == arena.id_struct_specifier => Some(SymbolType::Class),
            Some(kind) if kind == arena.id_enum_specifier => Some(SymbolType::Enum),
            Some(kind) if kind == arena.id_union_specifier => None,
            _ => Some(SymbolType::Alias),
        }
    } else if arena.kind_is_id(idx, arena.id_alias_declaration) {
        Some(SymbolType::Alias)
    } else if arena.kind_is_any(idx, &[arena.id_declaration, arena.id_field_declaration])
        && arena.has_function_declarator(idx)
    {
        Some(SymbolType::Function)
    } else {
        classify_code_node(arena, idx)
    }
}

pub(in crate::extraction::code) fn classify_go(arena: &Arena, idx: u32) -> Option<SymbolType> {
    if arena.kind_is_id(idx, arena.id_type_alias) {
        Some(SymbolType::Alias)
    } else if arena.kind_is_id(idx, arena.id_type_spec) {
        match arena.by_field(idx, "type").map(|item| arena.kind_id(item)) {
            Some(kind) if kind == arena.id_interface_type => Some(SymbolType::Interface),
            Some(kind) if kind == arena.id_struct_type => Some(SymbolType::Class),
            _ => None,
        }
    } else if arena.kind_is_any(idx, &[arena.id_method_elem, arena.id_method_spec]) {
        Some(SymbolType::Function)
    } else {
        classify_code_node(arena, idx)
    }
}

pub(in crate::extraction::code) fn classify_csharp(arena: &Arena, idx: u32) -> Option<SymbolType> {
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
        return Some(SymbolType::Module);
    }
    if arena.kind_is_any(
        idx,
        &[
            arena.id_class_declaration,
            arena.id_delegate_declaration,
            arena.id_record_declaration,
            arena.id_struct_declaration,
        ],
    ) {
        Some(SymbolType::Class)
    } else if arena.kind_is_id(idx, arena.id_interface_declaration) {
        Some(SymbolType::Interface)
    } else if arena.kind_is_id(idx, arena.id_enum_declaration) {
        Some(SymbolType::Enum)
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_namespace_declaration,
            arena.id_file_scoped_namespace_declaration,
        ],
    ) {
        Some(SymbolType::Module)
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_constructor_declaration,
            arena.id_conversion_operator_declaration,
            arena.id_destructor_declaration,
            arena.id_local_function_statement,
            arena.id_method_declaration,
            arena.id_operator_declaration,
        ],
    ) {
        Some(SymbolType::Function)
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_enum_member_declaration,
            arena.id_event_declaration,
            arena.id_event_field_declaration,
            arena.id_field_declaration,
            arena.id_indexer_declaration,
            arena.id_property_declaration,
            arena.id_variable_declarator,
        ],
    ) {
        Some(SymbolType::Value)
    } else {
        classify_code_node(arena, idx)
    }
}

// Nodes without a matching symbol category remain unclassified.
pub(in crate::extraction::code) fn classify_code_node(
    arena: &Arena,
    idx: u32,
) -> Option<SymbolType> {
    if arena.kind_is_id(idx, arena.id_decorated_definition) {
        inner_python_definition(arena, idx).and_then(|inner| classify_code_node(arena, inner))
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_alias_declaration,
            arena.id_type_alias,
            arena.id_type_alias_declaration,
            arena.id_type_item,
        ],
    ) {
        Some(SymbolType::Alias)
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_abstract_class_declaration,
            arena.id_class_declaration,
            arena.id_class_definition,
            arena.id_class_specifier,
            arena.id_impl_item,
            arena.id_record_declaration,
            arena.id_struct_item,
            arena.id_struct_specifier,
        ],
    ) {
        Some(SymbolType::Class)
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_enum_declaration,
            arena.id_enum_item,
            arena.id_enum_specifier,
        ],
    ) {
        Some(SymbolType::Enum)
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_abstract_method_signature,
            arena.id_constructor_declaration,
            arena.id_function_declaration,
            arena.id_function_definition,
            arena.id_function_item,
            arena.id_function_signature,
            arena.id_function_signature_item,
            arena.id_generator_function_declaration,
            arena.id_macro_type_specifier,
            arena.id_method_declaration,
            arena.id_method_definition,
            arena.id_method_elem,
            arena.id_method_signature,
            arena.id_method_spec,
        ],
    ) {
        Some(SymbolType::Function)
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_annotation_type_declaration,
            arena.id_interface_declaration,
            arena.id_trait_item,
        ],
    ) {
        Some(SymbolType::Interface)
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_internal_module,
            arena.id_mod_item,
            arena.id_module,
            arena.id_namespace_definition,
        ],
    ) {
        Some(SymbolType::Module)
    } else if arena.kind_is_any(
        idx,
        &[
            arena.id_const_item,
            arena.id_constant_declaration,
            arena.id_property_signature,
            arena.id_static_item,
        ],
    ) {
        Some(SymbolType::Value)
    } else {
        None
    }
}
