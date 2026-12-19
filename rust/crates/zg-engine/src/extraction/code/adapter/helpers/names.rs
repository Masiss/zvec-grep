use super::*;

pub(in crate::extraction::code) fn field_text(
    node: Node<'_>,
    field: &str,
    source: &[u8],
) -> Option<String> {
    node.child_by_field_name(field)
        .map(|child| text(child, source).to_owned())
}

pub(in crate::extraction::code) fn name_field(
    _node: Node<'_>,
    source: &[u8],
    scan: &ChildScan<'_>,
) -> Option<String> {
    scan.by_field("name")
        .map(|child| text(child, source).to_owned())
        .or_else(|| {
            scan.first_by_kinds(&["identifier", "property_identifier", "type_identifier"])
                .map(|child| text(child, source).to_owned())
        })
}

pub(in crate::extraction::code) fn is_c_function_type(kind: &str) -> bool {
    matches!(
        kind,
        "declaration" | "field_declaration" | "function_definition" | "macro_type_specifier"
    )
}

pub(in crate::extraction::code) fn extract_c_family_name(
    node: Node<'_>,
    source: &[u8],
    scan: &ChildScan<'_>,
) -> Option<String> {
    if is_c_function_type(node.kind()) {
        return extract_raw_c_function_name(node, source, scan)
            .map(|name| name.rsplit("::").next().unwrap_or(&name).to_owned());
    }
    if let Some(name) = scan.by_field("name") {
        return Some(text(find_identifier_leaf(name).unwrap_or(name), source).to_owned());
    }
    if node.kind() == "type_definition" {
        return scan
            .by_field("declarator")
            .and_then(find_identifier_leaf)
            .map(|name| text(name, source).to_owned());
    }
    None
}

pub(in crate::extraction::code) fn extract_raw_c_function_name(
    node: Node<'_>,
    source: &[u8],
    scan: &ChildScan<'_>,
) -> Option<String> {
    let declarator = scan
        .by_field("declarator")
        .or_else(|| find_descendant_by_kind(node, "function_declarator"));
    if let Some(name) = declarator.and_then(find_identifier_leaf) {
        let name = text(name, source);
        if is_simple_c_identifier(name) {
            return Some(name.to_owned());
        }
    }
    extract_c_function_name(
        declarator.map_or_else(|| text(node, source), |item| text(item, source)),
    )
}

pub(in crate::extraction::code) fn find_identifier_leaf(mut node: Node<'_>) -> Option<Node<'_>> {
    for _ in 0..16 {
        if node.kind() == "identifier"
            || node.kind().ends_with("_identifier")
            || matches!(node.kind(), "destructor_name" | "operator_name")
        {
            return Some(node);
        }
        if matches!(
            node.kind(),
            "array_declarator"
                | "function_declarator"
                | "init_declarator"
                | "parenthesized_declarator"
                | "pointer_declarator"
                | "reference_declarator"
        ) {
            node = node.child_by_field_name("declarator")?;
        } else {
            return None;
        }
    }
    None
}

pub(in crate::extraction::code) fn extract_c_function_name(value: &str) -> Option<String> {
    let mut last = None;
    for (index, character) in value.char_indices() {
        if character != '(' {
            continue;
        }
        let prefix = value[..index].trim_end();
        let start = prefix
            .char_indices()
            .rev()
            .find(|(_, item)| !item.is_ascii_alphanumeric() && !matches!(item, '_' | '~' | ':'))
            .map_or(0, |(offset, item)| offset + item.len_utf8());
        let candidate = &prefix[start..];
        if is_simple_c_identifier(candidate) {
            last = Some(candidate.to_owned());
        }
    }
    last
}

pub(in crate::extraction::code) fn is_simple_c_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.split("::").all(|part| {
            let part = part.strip_prefix('~').unwrap_or(part);
            let mut chars = part.chars();
            chars
                .next()
                .is_some_and(|character| character.is_ascii_alphabetic() || character == '_')
                && chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
        })
}

pub(in crate::extraction::code) fn classify_c_family(
    node: Node<'_>,
    scan: &ChildScan<'_>,
) -> Option<SymbolType> {
    match node.kind() {
        "type_definition" => {
            let definition = scan
                .by_field("type")
                .filter(|item| item.child_by_field_name("body").is_some());
            match definition.map(|item| item.kind()) {
                Some("struct_specifier") => Some(SymbolType::Class),
                Some("enum_specifier") => Some(SymbolType::Enum),
                Some("union_specifier") => None,
                _ => Some(SymbolType::Alias),
            }
        }
        "alias_declaration" => Some(SymbolType::Alias),
        "declaration" | "field_declaration"
            if find_descendant_by_kind(node, "function_declarator").is_some() =>
        {
            Some(SymbolType::Function)
        }
        _ => classify_code_node(node, scan),
    }
}

pub(in crate::extraction::code) fn classify_go(
    node: Node<'_>,
    scan: &ChildScan<'_>,
) -> Option<SymbolType> {
    match node.kind() {
        "type_alias" => Some(SymbolType::Alias),
        "type_spec" => match scan.by_field("type").map(|item| item.kind()) {
            Some("interface_type") => Some(SymbolType::Interface),
            Some("struct_type") => Some(SymbolType::Class),
            _ => None,
        },
        "method_elem" | "method_spec" => Some(SymbolType::Function),
        _ => classify_code_node(node, scan),
    }
}
