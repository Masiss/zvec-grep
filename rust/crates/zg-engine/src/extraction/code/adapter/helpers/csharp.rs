use super::*;

pub(in crate::extraction::code) fn extract_csharp_name(
    node: Node<'_>,
    source: &[u8],
    scan: &ChildScan<'_>,
) -> Option<String> {
    match node.kind() {
        "identifier" | "qualified_name"
            if node.parent().is_some_and(|parent| {
                matches!(
                    parent.kind(),
                    "namespace_declaration" | "file_scoped_namespace_declaration"
                )
            }) =>
        {
            Some(text(node, source).trim().to_owned())
        }
        "operator_declaration" => scan
            .by_field("operator")
            .map(|operator| format!("operator{}", text(operator, source))),
        "conversion_operator_declaration" => scan
            .by_field("type")
            .map(|target| format!("operator {}", text(target, source).trim())),
        "indexer_declaration" => Some("this".to_owned()),
        _ => scan
            .by_field("name")
            .map(|child| text(child, source).to_owned()),
    }
}

pub(in crate::extraction::code) fn classify_csharp(
    node: Node<'_>,
    scan: &ChildScan<'_>,
) -> Option<SymbolType> {
    if matches!(node.kind(), "identifier" | "qualified_name")
        && node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "namespace_declaration" | "file_scoped_namespace_declaration"
            )
        })
    {
        return Some(SymbolType::Module);
    }
    Some(match node.kind() {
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
        _ => return classify_code_node(node, scan),
    })
}

pub(in crate::extraction::code) fn extract_csharp_signature(
    node: Node<'_>,
    source: &[u8],
    scan: &ChildScan<'_>,
) -> Option<String> {
    if matches!(node.kind(), "identifier" | "qualified_name")
        && node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "namespace_declaration" | "file_scoped_namespace_declaration"
            )
        })
    {
        return Some(format!("namespace {}", text(node, source).trim()));
    }
    match node.kind() {
        "variable_declarator" => extract_csharp_field_signature(node, source),
        "enum_member_declaration" => scan
            .by_field("name")
            .map(|child| text(child, source).to_owned()),
        _ => extract_generic_signature(node, source, Some(scan)),
    }
}

pub(in crate::extraction::code) fn extract_csharp_field_signature(
    node: Node<'_>,
    source: &[u8],
) -> Option<String> {
    let name = field_text(node, "name", source)?;
    let declaration = node.parent()?;
    if declaration.kind() != "variable_declaration" {
        return Some(name);
    }
    let type_name = field_text(declaration, "type", source)?;
    let holder = declaration.parent()?;
    let mut signature = String::new();
    if matches!(
        holder.kind(),
        "field_declaration" | "event_field_declaration"
    ) {
        let mut holder_cursor = holder.walk();
        for child in holder.named_children(&mut holder_cursor) {
            if child.kind() == "modifier" {
                signature.push_str(text(child, source).trim());
                signature.push(' ');
            }
        }
        if holder.kind() == "event_field_declaration" {
            signature.push_str("event ");
        }
    }
    signature.push_str(type_name.trim());
    signature.push(' ');
    signature.push_str(&name);
    Some(signature)
}
