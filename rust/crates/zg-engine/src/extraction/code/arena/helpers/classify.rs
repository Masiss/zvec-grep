use super::*;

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

