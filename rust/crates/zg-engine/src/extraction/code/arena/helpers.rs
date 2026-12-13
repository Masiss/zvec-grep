//! Arena name/classification helpers (extracted from arena.rs).

use super::*;

pub(in crate::extraction::code) fn is_c_function_type(kind: &str) -> bool {
    matches!(
        kind,
        "declaration" | "field_declaration" | "function_definition" | "macro_type_specifier"
    )
}

pub(in crate::extraction::code) fn find_identifier_leaf(arena: &Arena, mut idx: u32) -> Option<u32> {
    for _ in 0..16 {
        let kind = arena.kind_str(idx);
        if kind == "identifier"
            || kind.ends_with("_identifier")
            || matches!(kind, "destructor_name" | "operator_name")
        {
            return Some(idx);
        }
        if matches!(
            kind,
            "array_declarator"
                | "function_declarator"
                | "init_declarator"
                | "parenthesized_declarator"
                | "pointer_declarator"
                | "reference_declarator"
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
        declarator.map_or_else(
            || arena.text(idx, source),
            |item| arena.text(item, source),
        ),
    )
}

pub(in crate::extraction::code) fn extract_c_family_name(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    if is_c_function_type(arena.kind_str(idx)) {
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
    if arena.kind_is(idx, "type_definition") {
        return arena
            .by_field(idx, "declarator")
            .and_then(|item| find_identifier_leaf(arena, item))
            .map(|name| arena.text(name, source).to_owned());
    }
    None
}

pub(in crate::extraction::code) fn name_field(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    arena
        .by_field(idx, "name")
        .map(|child| arena.text(child, source).to_owned())
        .or_else(|| {
            arena
                .first_by_kinds(idx, &["identifier", "property_identifier", "type_identifier"])
                .map(|child| arena.text(child, source).to_owned())
        })
}

pub(in crate::extraction::code) fn field_text(arena: &Arena, idx: u32, field: &str, source: &[u8]) -> Option<String> {
    arena
        .by_field(idx, field)
        .map(|child| arena.text(child, source).to_owned())
}

pub(in crate::extraction::code) fn has_function_value(arena: &Arena, idx: u32) -> bool {
    let value = arena
        .by_field(idx, "value")
        .or_else(|| arena.first_by_kinds(idx, &["arrow_function", "function_expression"]));
    value.is_some_and(|item| arena.contains_function_value(item))
}

pub(in crate::extraction::code) fn exported_object_function_entities(arena: &Arena, idx: u32) -> Vec<u32> {
    if !arena.kind_is(idx, "variable_declarator")
        || arena.closest_ancestor(idx, "export_statement").is_none()
    {
        return Vec::new();
    }
    let Some(value) = arena.by_field(idx, "value") else {
        return Vec::new();
    };
    if !matches!(arena.kind_str(value), "object" | "object_expression") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut child = arena.first_named_child(value);
    while child != MAX_IDX {
        if (arena.kind_is(child, "pair") && has_function_value(arena, child))
            || arena.kind_is(child, "method_definition")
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
    if !arena.kind_is(idx, "decorated_definition") {
        return None;
    }
    arena.first_by_kinds(idx, &["function_definition", "class_definition"])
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
            if matches!(arena.kind_str(idx), "declaration" | "field_declaration") {
                arena.has_function_declarator(idx)
            } else {
                true
            }
        }
        Language::JavaScript | Language::TypeScript => {
            should_index_javascript_typescript_entity(
                arena,
                idx,
                has_function,
                exported_nonempty,
                in_exported_object,
            )
        }
        Language::Java
            if matches!(
                arena.kind_str(idx),
                "field_declaration" | "constant_declaration"
            ) =>
        {
            arena.count_kind(idx, "variable_declarator") == 1 && !arena.has_class_body(idx)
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
    if arena.kind_is(idx, "method_definition")
        && arena
            .parent(idx)
            .is_some_and(|parent| matches!(arena.kind_str(parent), "object" | "object_expression"))
    {
        return false;
    }
    if arena.kind_is(idx, "pair") {
        return has_function && in_exported_object;
    }
    if !matches!(
        arena.kind_str(idx),
        "field_definition" | "public_field_definition" | "variable_declarator"
    ) {
        return true;
    }
    if arena.kind_is(idx, "variable_declarator") && exported_nonempty {
        return true;
    }
    if !has_function && arena.has_class_body(idx) {
        return false;
    }
    if arena.kind_is(idx, "variable_declarator") {
        return arena
            .by_field(idx, "name")
            .is_some_and(|name| arena.kind_is(name, "identifier"));
    }
    true
}

pub(in crate::extraction::code) fn should_enter_scope(adapter: &LanguageAdapter, arena: &Arena, idx: u32) -> bool {
    match adapter.language() {
        Language::Go if arena.kind_is(idx, "type_spec") => arena
            .by_field(idx, "type")
            .is_some_and(|kind| matches!(arena.kind_str(kind), "interface_type" | "struct_type")),
        Language::Python if arena.kind_is(idx, "decorated_definition") => inner_python_definition(arena, idx)
            .is_some_and(|inner| arena.kind_is(inner, "class_definition")),
        _ => true,
    }
}

pub(in crate::extraction::code) fn is_scope(adapter: &LanguageAdapter, arena: &Arena, idx: u32) -> bool {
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
    ) && arena.kind_is(idx, "variable_declarator")
        && !exported.is_empty()
    {
        return exported.to_vec();
    }
    if adapter.language() == Language::CSharp {
        if matches!(
            arena.kind_str(idx),
            "namespace_declaration" | "file_scoped_namespace_declaration"
        ) {
            return arena
                .by_field(idx, "name")
                .map_or_else(|| vec![idx], |name| vec![name]);
        }
        if matches!(
            arena.kind_str(idx),
            "field_declaration" | "event_field_declaration"
        ) {
            let declarators = arena.field_declarators(idx);
            if !declarators.is_empty() {
                return declarators;
            }
        }
    }
    vec![idx]
}

pub(in crate::extraction::code) fn enter_scope_node(adapter: &LanguageAdapter, arena: &Arena, idx: u32) -> u32 {
    match adapter.language() {
        Language::Go => arena.by_field(idx, "type").unwrap_or(idx),
        Language::Python if arena.kind_is(idx, "decorated_definition") => {
            inner_python_definition(arena, idx)
                .filter(|inner| arena.kind_is(*inner, "class_definition"))
                .unwrap_or(idx)
        }
        _ => idx,
    }
}

pub(in crate::extraction::code) fn entity_descent_node(adapter: &LanguageAdapter, arena: &Arena, idx: u32) -> u32 {
    match adapter.language() {
        Language::Python if arena.kind_is(idx, "decorated_definition") => {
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
            if matches!(
                arena.kind_str(idx),
                "field_declaration" | "constant_declaration"
            ) =>
        {
            arena
                .by_field(idx, "declarator")
                .and_then(|declarator| field_text(arena, declarator, "name", source))
        }
        Language::Java => name_field(arena, idx, source),
        Language::JavaScript | Language::TypeScript => {
            if arena.kind_is(idx, "pair") {
                arena
                    .by_field(idx, "key")
                    .map(|child| arena.text(child, source).trim_matches(['\'', '"', '`']).to_owned())
            } else {
                name_field(arena, idx, source)
            }
        }
        Language::Python => {
            if arena.kind_is(idx, "decorated_definition") {
                inner_python_definition(arena, idx)
                    .and_then(|inner| field_text(arena, inner, "name", source))
            } else {
                arena
                    .by_field(idx, "name")
                    .map(|child| arena.text(child, source).to_owned())
            }
        }
        Language::Rust => {
            if arena.kind_is(idx, "impl_item") {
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

pub(in crate::extraction::code) fn extract_csharp_name(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    match arena.kind_str(idx) {
        "identifier" | "qualified_name"
            if arena.parent(idx).is_some_and(|parent| {
                matches!(
                    arena.kind_str(parent),
                    "namespace_declaration" | "file_scoped_namespace_declaration"
                )
            }) =>
        {
            Some(arena.text(idx, source).trim().to_owned())
        }
        "operator_declaration" => arena
            .by_field(idx, "operator")
            .map(|operator| format!("operator{}", arena.text(operator, source))),
        "conversion_operator_declaration" => arena
            .by_field(idx, "type")
            .map(|target| format!("operator {}", arena.text(target, source).trim())),
        "indexer_declaration" => Some("this".to_owned()),
        _ => arena
            .by_field(idx, "name")
            .map(|child| arena.text(child, source).to_owned()),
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
        Language::C | Language::Cpp if is_c_function_type(arena.kind_str(idx)) => {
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
        Language::Go if arena.kind_is(idx, "method_declaration") => {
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
        Language::Java if arena.kind_is(idx, "field_declaration") => Some(SymbolType::Value),
        Language::JavaScript | Language::TypeScript => {
            if arena.kind_is(idx, "pair")
                || matches!(
                    arena.kind_str(idx),
                    "field_definition" | "public_field_definition" | "variable_declarator"
                )
            {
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

pub(in crate::extraction::code) fn classify_c_family(arena: &Arena, idx: u32) -> Option<SymbolType> {
    match arena.kind_str(idx) {
        "type_definition" => {
            let definition = arena
                .by_field(idx, "type")
                .filter(|item| arena.by_field(*item, "body").is_some());
            match definition.map(|item| arena.kind_str(item)) {
                Some("struct_specifier") => Some(SymbolType::Class),
                Some("enum_specifier") => Some(SymbolType::Enum),
                Some("union_specifier") => None,
                _ => Some(SymbolType::Alias),
            }
        }
        "alias_declaration" => Some(SymbolType::Alias),
        "declaration" | "field_declaration" if arena.has_function_declarator(idx) => {
            Some(SymbolType::Function)
        }
        _ => classify_code_node(arena, idx),
    }
}

pub(in crate::extraction::code) fn classify_go(arena: &Arena, idx: u32) -> Option<SymbolType> {
    match arena.kind_str(idx) {
        "type_alias" => Some(SymbolType::Alias),
        "type_spec" => match arena.by_field(idx, "type").map(|item| arena.kind_str(item)) {
            Some("interface_type") => Some(SymbolType::Interface),
            Some("struct_type") => Some(SymbolType::Class),
            _ => None,
        },
        "method_elem" | "method_spec" => Some(SymbolType::Function),
        _ => classify_code_node(arena, idx),
    }
}

pub(in crate::extraction::code) fn classify_csharp(arena: &Arena, idx: u32) -> Option<SymbolType> {
    if matches!(arena.kind_str(idx), "identifier" | "qualified_name")
        && arena.parent(idx).is_some_and(|parent| {
            matches!(
                arena.kind_str(parent),
                "namespace_declaration" | "file_scoped_namespace_declaration"
            )
        })
    {
        return Some(SymbolType::Module);
    }
    Some(match arena.kind_str(idx) {
        "class_declaration"
        | "delegate_declaration"
        | "record_declaration"
        | "struct_declaration" => SymbolType::Class,
        "interface_declaration" => SymbolType::Interface,
        "enum_declaration" => SymbolType::Enum,
        "namespace_declaration" | "file_scoped_namespace_declaration" => SymbolType::Module,
        "constructor_declaration"
        | "conversion_operator_declaration"
        | "destructor_declaration"
        | "local_function_statement"
        | "method_declaration"
        | "operator_declaration" => SymbolType::Function,
        "enum_member_declaration"
        | "event_declaration"
        | "event_field_declaration"
        | "field_declaration"
        | "indexer_declaration"
        | "property_declaration"
        | "variable_declarator" => SymbolType::Value,
        _ => return classify_code_node(arena, idx),
    })
}

// Nodes without a matching symbol category remain unclassified.
pub(in crate::extraction::code) fn classify_code_node(arena: &Arena, idx: u32) -> Option<SymbolType> {
    Some(match arena.kind_str(idx) {
        "decorated_definition" => {
            return inner_python_definition(arena, idx)
                .and_then(|inner| classify_code_node(arena, inner));
        }
        "alias_declaration" | "type_alias" | "type_alias_declaration" | "type_item" => {
            SymbolType::Alias
        }
        "abstract_class_declaration"
        | "class_declaration"
        | "class_definition"
        | "class_specifier"
        | "impl_item"
        | "record_declaration"
        | "struct_item"
        | "struct_specifier" => SymbolType::Class,
        "enum_declaration" | "enum_item" | "enum_specifier" => SymbolType::Enum,
        "abstract_method_signature"
        | "constructor_declaration"
        | "function_declaration"
        | "function_definition"
        | "function_item"
        | "function_signature"
        | "function_signature_item"
        | "generator_function_declaration"
        | "macro_type_specifier"
        | "method_declaration"
        | "method_definition"
        | "method_elem"
        | "method_signature"
        | "method_spec" => SymbolType::Function,
        "annotation_type_declaration" | "interface_declaration" | "trait_item" => {
            SymbolType::Interface
        }
        "internal_module" | "mod_item" | "module" | "namespace_definition" => SymbolType::Module,
        "const_item" | "constant_declaration" | "property_signature" | "static_item" => {
            SymbolType::Value
        }
        _ => return None,
    })
}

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

pub(in crate::extraction::code) fn extract_csharp_signature(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    if matches!(arena.kind_str(idx), "identifier" | "qualified_name")
        && arena.parent(idx).is_some_and(|parent| {
            matches!(
                arena.kind_str(parent),
                "namespace_declaration" | "file_scoped_namespace_declaration"
            )
        })
    {
        return Some(format!("namespace {}", arena.text(idx, source).trim()));
    }
    match arena.kind_str(idx) {
        "variable_declarator" => extract_csharp_field_signature(arena, idx, source),
        "enum_member_declaration" => arena
            .by_field(idx, "name")
            .map(|child| arena.text(child, source).to_owned()),
        _ => extract_generic_signature(arena, idx, source, true),
    }
}

pub(in crate::extraction::code) fn extract_csharp_field_signature(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let name = field_text(arena, idx, "name", source)?;
    let declaration = arena.parent(idx)?;
    if !arena.kind_is(declaration, "variable_declaration") {
        return Some(name);
    }
    let type_name = field_text(arena, declaration, "type", source)?;
    let holder = arena.parent(declaration)?;
    let mut signature = String::new();
    if matches!(
        arena.kind_str(holder),
        "field_declaration" | "event_field_declaration"
    ) {
        let mut child = arena.first_named_child(holder);
        while child != MAX_IDX {
            if arena.kind_is(child, "modifier") {
                signature.push_str(arena.text(child, source).trim());
                signature.push(' ');
            }
            child = arena.next_named_sibling(child);
        }
        if arena.kind_is(holder, "event_field_declaration") {
            signature.push_str("event ");
        }
    }
    signature.push_str(type_name.trim());
    signature.push(' ');
    signature.push_str(&name);
    Some(signature)
}

const SIGNATURE_BODY_KINDS: &[&str] = &[
    "statement_block",
    "compound_statement",
    "block",
    "class_body",
    "declaration_list",
    "field_declaration_list",
    "accessor_list",
];

pub(in crate::extraction::code) fn extract_javascript_signature(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let mut signature = if let Some(value) = arena.by_field(idx, "value").filter(|value| {
        matches!(
            arena.kind_str(*value),
            "arrow_function" | "function_expression" | "generator_function"
        )
    }) {
        let prefix = extract_signature_prefix(arena, idx, source, arena.node(value).start_byte as usize);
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
        arena.kind_is(idx, "variable_declarator")
            && matches!(
                arena.kind_str(*parent),
                "lexical_declaration" | "variable_declaration"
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
        matches!(
            arena.kind_str(*parent),
            "ambient_declaration" | "export_statement"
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
        arena
            .by_field(idx, "body")
            .or_else(|| arena.first_by_kinds(idx, SIGNATURE_BODY_KINDS))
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
    if matches!(
        arena.kind_str(idx),
        "comment"
            | "line_comment"
            | "block_comment"
            | "documentation_comment"
            | "attribute_item"
            | "attribute_list"
            | "inner_attribute_item"
            | "attribute_specifier"
            | "attribute_declaration"
            | "annotation"
            | "marker_annotation"
            | "decorator"
            | "constructor_initializer"
    ) {
        out.push(' ');
        return;
    }
    let body = known_body.or_else(|| {
        arena
            .by_field(idx, "body")
            .or_else(|| arena.first_by_kinds(idx, SIGNATURE_BODY_KINDS))
    });
    let body = body.or_else(|| {
        matches!(
            arena.kind_str(idx),
            "property_declaration" | "indexer_declaration"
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
        out.push_str(
            std::str::from_utf8(&source[offset..child_start]).unwrap_or_default(),
        );
        if Some(child) == body {
            if !nested {
                return;
            }
            out.push_str("{}");
        } else if matches!(arena.kind_str(child), "object" | "object_expression")
            && matches!(
                arena.kind_str(idx),
                "field_definition" | "public_field_definition" | "variable_declarator"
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

pub(in crate::extraction::code) fn is_comment_kind(kind: &str) -> bool {
    matches!(
        kind,
        "comment" | "line_comment" | "block_comment" | "documentation_comment"
    )
}

pub(in crate::extraction::code) fn extract_preceding_csharp_doc(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let mut comments = Vec::new();
    let mut sibling = arena.prev_named_sibling(idx);
    while sibling != MAX_IDX {
        if !is_comment_kind(arena.kind_str(sibling)) {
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

pub(in crate::extraction::code) fn extract_preceding_doc(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let mut comments = Vec::new();
    let mut sibling = arena.prev_named_sibling(idx);
    while sibling != MAX_IDX {
        let file_level = arena
            .parent(sibling)
            .is_some_and(|parent| arena.kind_is(parent, "source_file"));
        if arena.kind_is(sibling, "attribute_item")
            || (file_level && arena.kind_is(sibling, "inner_attribute_item"))
        {
            if let Some(doc) = extract_rust_doc_attribute(arena, sibling, source) {
                comments.push(doc);
            }
            sibling = arena.prev_named_sibling(sibling);
            continue;
        }
        if !is_comment_kind(arena.kind_str(sibling))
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

pub(in crate::extraction::code) fn extract_rust_inner_doc(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let body = arena.by_field(idx, "body")?;
    let mut comments = Vec::new();
    let mut child = arena.first_named_child(body);
    while child != MAX_IDX {
        if arena.kind_is(child, "inner_attribute_item") {
            if let Some(doc) = extract_rust_doc_attribute(arena, child, source) {
                comments.push(doc);
            }
        } else if is_comment_kind(arena.kind_str(child)) {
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

pub(in crate::extraction::code) fn extract_rust_doc_attribute(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let attribute = {
        let mut child = arena.first_named_child(idx);
        let mut found = None;
        while child != MAX_IDX {
            if arena.kind_is(child, "attribute") {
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
            if !is_comment_kind(arena.kind_str(child)) {
                found = Some(child);
                break;
            }
            child = arena.node(child).next_sibling;
        }
        found?
    };
    if !arena.kind_is(name, "identifier") || arena.text(name, source) != "doc" {
        return None;
    }
    let value = arena.by_field(attribute, "value")?;
    let literal = if arena.has_error(attribute) && arena.kind_is(value, "string_literal") {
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
    match arena.kind_str(value) {
        "raw_string_literal" => {
            let (hashes, rest) = literal.strip_prefix('r')?.split_once('"')?;
            if !hashes.chars().all(|ch| ch == '#') {
                return None;
            }
            rest.strip_suffix(&format!("\"{hashes}")).map(str::to_owned)
        }
        "string_literal" => decode_rust_string(&literal),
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
    let kind = arena.kind_str(idx);
    match adapter.language() {
        Language::JavaScript | Language::TypeScript => matches!(
            kind,
            "export_statement"
                | "ambient_declaration"
                | "lexical_declaration"
                | "variable_declaration"
        ),
        Language::CSharp => matches!(
            kind,
            "variable_declaration" | "field_declaration" | "event_field_declaration"
        ),
        Language::Go => kind == "type_declaration",
        _ => false,
    }
}

