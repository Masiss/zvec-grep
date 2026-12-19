use super::*;

pub(in crate::extraction::code) fn should_index_javascript_typescript_entity(
    node: Node<'_>,
    scan: &ChildScan<'_>,
    has_function: bool,
    exported_nonempty: bool,
    in_exported_object: bool,
) -> bool {
    if node.kind() == "method_definition"
        && node
            .parent()
            .is_some_and(|parent| matches!(parent.kind(), "object" | "object_expression"))
    {
        return false;
    }
    if node.kind() == "pair" {
        return has_function && in_exported_object;
    }
    if !matches!(
        node.kind(),
        "field_definition" | "public_field_definition" | "variable_declarator"
    ) {
        return true;
    }
    if node.kind() == "variable_declarator" && exported_nonempty {
        return true;
    }
    if !has_function && find_descendant_by_kind(node, "class_body").is_some() {
        return false;
    }
    if node.kind() == "variable_declarator" {
        return scan
            .by_field("name")
            .is_some_and(|name| name.kind() == "identifier");
    }
    true
}

pub(in crate::extraction::code) fn has_function_value(
    node: Node<'_>,
    scan: &ChildScan<'_>,
) -> bool {
    let value = scan
        .by_field("value")
        .or_else(|| scan.first_by_kinds(&["arrow_function", "function_expression"]));
    let _ = node;
    value.is_some_and(contains_function_value)
}

pub(in crate::extraction::code) fn contains_function_value(node: Node<'_>) -> bool {
    if matches!(node.kind(), "arrow_function" | "function_expression") {
        return true;
    }
    if !matches!(node.kind(), "call_expression" | "arguments") {
        return false;
    }
    {
        let mut cursor = node.walk();
        node.named_children(&mut cursor)
            .any(contains_function_value)
    }
}

pub(in crate::extraction::code) fn exported_object_function_entities<'tree>(
    node: Node<'tree>,
    _source: &[u8],
) -> Vec<Node<'tree>> {
    if node.kind() != "variable_declarator" || closest_ancestor(node, "export_statement").is_none()
    {
        return Vec::new();
    }
    let Some(value) = node.child_by_field_name("value") else {
        return Vec::new();
    };
    if !matches!(value.kind(), "object" | "object_expression") {
        return Vec::new();
    }
    {
        let mut cursor = value.walk();
        value
            .named_children(&mut cursor)
            .filter(|child| {
                (child.kind() == "pair" && has_function_value(*child, &ChildScan::scan(*child)))
                    || child.kind() == "method_definition"
            })
            .collect()
    }
}

pub(in crate::extraction::code) fn exported_object_variable(node: Node<'_>) -> Option<Node<'_>> {
    let object =
        closest_ancestor(node, "object").or_else(|| closest_ancestor(node, "object_expression"))?;
    let variable = object.parent()?;
    (variable.kind() == "variable_declarator"
        && closest_ancestor(variable, "export_statement").is_some())
    .then_some(variable)
}

pub(in crate::extraction::code) fn extract_javascript_typescript_name(
    node: Node<'_>,
    source: &[u8],
    scan: &ChildScan<'_>,
) -> Option<String> {
    if node.kind() == "pair" {
        return scan.by_field("key").map(|child| {
            text(child, source)
                .trim_matches(['\'', '"', '`'])
                .to_owned()
        });
    }
    name_field(node, source, scan)
}

pub(in crate::extraction::code) fn classify_javascript_typescript(
    node: Node<'_>,
    scan: &ChildScan<'_>,
    has_function: bool,
) -> Option<SymbolType> {
    if node.kind() == "pair"
        || matches!(
            node.kind(),
            "field_definition" | "public_field_definition" | "variable_declarator"
        )
    {
        return Some(if has_function {
            SymbolType::Function
        } else {
            SymbolType::Value
        });
    }
    classify_code_node(node, scan)
}

pub(in crate::extraction::code) fn inner_python_definition<'tree>(
    node: Node<'tree>,
    scan: &ChildScan<'tree>,
) -> Option<Node<'tree>> {
    if node.kind() != "decorated_definition" {
        return None;
    }
    scan.first_by_kinds(&["function_definition", "class_definition"])
}

pub(in crate::extraction::code) fn extract_javascript_signature(
    node: Node<'_>,
    source: &[u8],
    scan: &ChildScan<'_>,
) -> Option<String> {
    let mut signature = if let Some(value) = scan.by_field("value").filter(|value| {
        matches!(
            value.kind(),
            "arrow_function" | "function_expression" | "generator_function"
        )
    }) {
        let prefix = extract_signature_prefix(node, source, value.start_byte());
        format!(
            "{} {}",
            prefix.trim(),
            extract_generic_signature(value, source, None)?
        )
    } else {
        extract_generic_signature(node, source, Some(scan))?
    };
    let mut declaration = node;
    if let Some(parent) = node.parent().filter(|parent| {
        node.kind() == "variable_declarator"
            && matches!(
                parent.kind(),
                "lexical_declaration" | "variable_declaration"
            )
    }) {
        let keyword = parent
            .child_by_field_name("kind")
            .or_else(|| parent.child(0))?;
        signature = format!("{} {signature}", text(keyword, source));
        declaration = parent;
    }
    while let Some(wrapper) = declaration
        .parent()
        .filter(|parent| matches!(parent.kind(), "ambient_declaration" | "export_statement"))
    {
        let prefix = extract_signature_prefix(wrapper, source, declaration.start_byte());
        signature = format!("{} {signature}", prefix.trim());
        declaration = wrapper;
    }
    Some(signature)
}
