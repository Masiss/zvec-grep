//! Language adapter name/classification helpers (extracted from adapter.rs).

use super::*;

pub(in crate::extraction::code) fn field_text(node: Node<'_>, field: &str, source: &[u8]) -> Option<String> {
    node.child_by_field_name(field)
        .map(|child| text(child, source).to_owned())
}

pub(in crate::extraction::code) fn name_field(_node: Node<'_>, source: &[u8], scan: &ChildScan<'_>) -> Option<String> {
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

pub(in crate::extraction::code) fn classify_c_family(node: Node<'_>, scan: &ChildScan<'_>) -> Option<SymbolType> {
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

pub(in crate::extraction::code) fn classify_go(node: Node<'_>, scan: &ChildScan<'_>) -> Option<SymbolType> {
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

pub(in crate::extraction::code) fn extract_csharp_name(node: Node<'_>, source: &[u8], scan: &ChildScan<'_>) -> Option<String> {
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
        _ => scan.by_field("name").map(|child| text(child, source).to_owned()),
    }
}

pub(in crate::extraction::code) fn classify_csharp(node: Node<'_>, scan: &ChildScan<'_>) -> Option<SymbolType> {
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

pub(in crate::extraction::code) fn extract_csharp_signature(node: Node<'_>, source: &[u8], scan: &ChildScan<'_>) -> Option<String> {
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
        "enum_member_declaration" => scan.by_field("name").map(|child| text(child, source).to_owned()),
        _ => extract_generic_signature(node, source, Some(scan)),
    }
}

pub(in crate::extraction::code) fn extract_csharp_field_signature(node: Node<'_>, source: &[u8]) -> Option<String> {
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

pub(in crate::extraction::code) fn has_function_value(node: Node<'_>, scan: &ChildScan<'_>) -> bool {
    let value = scan.by_field("value").or_else(|| {
        scan.first_by_kinds(&["arrow_function", "function_expression"])
    });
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
        node.named_children(&mut cursor).any(contains_function_value)
    }
}

pub(in crate::extraction::code) fn exported_object_function_entities<'tree>(node: Node<'tree>, _source: &[u8]) -> Vec<Node<'tree>> {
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
        return scan
            .by_field("key")
            .map(|child| text(child, source).trim_matches(['\'', '"', '`']).to_owned());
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

const SIGNATURE_BODY_KINDS: &[&str] = &[
    "statement_block",
    "compound_statement",
    "block",
    "class_body",
    "declaration_list",
    "field_declaration_list",
    "accessor_list",
];

pub(in crate::extraction::code) fn extract_generic_signature(
    node: Node<'_>,
    source: &[u8],
    scan: Option<&ChildScan<'_>>,
) -> Option<String> {
    let known_body = scan.and_then(|scan| {
        scan.by_field("body")
            .or_else(|| scan.first_by_kinds(SIGNATURE_BODY_KINDS))
    });
    let mut raw = String::new();
    append_signature(node, source, node.end_byte(), false, &mut raw, known_body);
    let signature = raw.trim().trim_end_matches(['{', ';']).trim();
    (!signature.is_empty()).then(|| signature.to_owned())
}

pub(in crate::extraction::code) fn extract_signature_prefix(node: Node<'_>, source: &[u8], end_byte: usize) -> String {
    let mut prefix = String::new();
    append_signature(node, source, end_byte, false, &mut prefix, None);
    prefix
}

// Empty nested bodies preserve declaration suffixes, such as a C typedef's alias.
pub(in crate::extraction::code) fn append_signature(
    node: Node<'_>,
    source: &[u8],
    end_byte: usize,
    nested: bool,
    out: &mut String,
    known_body: Option<Node<'_>>,
) {
    // Exclude prose-bearing syntax by node kind, preserving literal types and defaults.
    if matches!(
        node.kind(),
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
        // A comment may be the only separator between two declaration tokens.
        out.push(' ');
        return;
    }
    let body = known_body.or_else(|| {
        node.child_by_field_name("body").or_else(|| {
            let mut cursor = node.walk();
            node.named_children(&mut cursor).find(|child| {
                SIGNATURE_BODY_KINDS.contains(&child.kind())
            })
        })
    });
    let body = body.or_else(|| {
        matches!(node.kind(), "property_declaration" | "indexer_declaration")
            .then(|| node.child_by_field_name("value"))
            .flatten()
    });
    let mut offset = node.start_byte();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.start_byte() >= end_byte {
            break;
        }
        out.push_str(std::str::from_utf8(&source[offset..child.start_byte()]).unwrap_or_default());
        if Some(child) == body {
            if !nested {
                return;
            }
            out.push_str("{}");
        } else if matches!(child.kind(), "object" | "object_expression")
            && matches!(
                node.kind(),
                "field_definition" | "public_field_definition" | "variable_declarator"
            )
            && node.child_by_field_name("value") == Some(child)
        {
            out.push_str("{}");
        } else {
            append_signature(child, source, child.end_byte(), true, out, None);
        }
        offset = child.end_byte();
    }
    out.push_str(std::str::from_utf8(&source[offset..end_byte]).unwrap_or_default());
}

#[allow(dead_code)]
pub(in crate::extraction::code) fn extract_preceding_csharp_doc(node: Node<'_>, source: &[u8]) -> Option<String> {
    let mut comments = Vec::new();
    let mut sibling = node.prev_named_sibling();
    while let Some(item) = sibling {
        if !is_comment(item) {
            break;
        }
        let raw = text(item, source).trim_start();
        if !(raw.starts_with("///") || raw.starts_with("/**")) {
            break;
        }
        comments.push(clean_comment_text(text(item, source)));
        sibling = item.prev_named_sibling();
    }
    comments.reverse();
    let doc = comments.join("\n").trim().to_owned();
    (!doc.is_empty()).then_some(doc)
}

#[allow(dead_code)]
pub(in crate::extraction::code) fn extract_preceding_doc(node: Node<'_>, source: &[u8]) -> Option<String> {
    let mut comments = Vec::new();
    let mut sibling = node.prev_named_sibling();
    while let Some(item) = sibling {
        // File documentation remains context for the leading declaration because
        // structured extraction has no separate file entity to carry it.
        let file_level = item
            .parent()
            .is_some_and(|parent| parent.kind() == "source_file");
        if item.kind() == "attribute_item" || (file_level && item.kind() == "inner_attribute_item")
        {
            if let Some(doc) = extract_rust_doc_attribute(item, source) {
                comments.push(doc);
            }
            sibling = item.prev_named_sibling();
            continue;
        }
        if !is_comment(item) || (!file_level && item.child_by_field_name("inner").is_some()) {
            break;
        }
        comments.push(clean_comment_text(text(item, source)));
        sibling = item.prev_named_sibling();
    }
    comments.reverse();
    let doc = comments.join("\n").trim().to_owned();
    (!doc.is_empty()).then_some(doc)
}

#[allow(dead_code)]
pub(in crate::extraction::code) fn is_comment(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "comment" | "line_comment" | "block_comment" | "documentation_comment"
    )
}

#[allow(dead_code)]
pub(in crate::extraction::code) fn extract_rust_inner_doc(node: Node<'_>, source: &[u8]) -> Option<String> {
    let body = node.child_by_field_name("body")?;
    let mut comments = Vec::new();
    let mut body_cursor = body.walk();
    for child in body.named_children(&mut body_cursor) {
        if child.kind() == "inner_attribute_item" {
            if let Some(doc) = extract_rust_doc_attribute(child, source) {
                comments.push(doc);
            }
        } else if is_comment(child) {
            if child.child_by_field_name("inner").is_some() {
                comments.push(clean_comment_text(text(child, source)));
            }
        } else {
            break;
        }
    }
    let doc = comments.join("\n").trim().to_owned();
    (!doc.is_empty()).then_some(doc)
}

#[allow(dead_code)]
pub(in crate::extraction::code) fn extract_rust_doc_attribute(node: Node<'_>, source: &[u8]) -> Option<String> {
    let attribute = {
        let mut cursor = node.walk();
        node.named_children(&mut cursor)
            .find(|child| child.kind() == "attribute")?
    };
    let name = {
        let mut cursor = attribute.walk();
        attribute
            .named_children(&mut cursor)
            .find(|child| !is_comment(*child))?
    };
    if name.kind() != "identifier" || text(name, source) != "doc" {
        return None;
    }
    let value = attribute.child_by_field_name("value")?;
    let literal = if attribute.has_error() && value.kind() == "string_literal" {
        // The grammar can recover Unicode escapes containing digit separators as
        // an error before the value node. Decode the complete literal in that case.
        let mut cursor = attribute.walk();
        let assignment = attribute
            .children(&mut cursor)
            .find(|child| child.kind() == "=")?;
        std::str::from_utf8(&source[assignment.end_byte()..attribute.end_byte()])
            .ok()?
            .trim()
    } else {
        text(value, source)
    };
    match value.kind() {
        "raw_string_literal" => {
            let (hashes, rest) = literal.strip_prefix('r')?.split_once('"')?;
            if !hashes.chars().all(|ch| ch == '#') {
                return None;
            }
            rest.strip_suffix(&format!("\"{hashes}")).map(str::to_owned)
        }
        "string_literal" => decode_rust_string(literal),
        // Macro values need expansion context; never treat their tokens as documentation.
        _ => None,
    }
}

pub(in crate::extraction::code) fn decode_rust_string(literal: &str) -> Option<String> {
    let mut chars = literal
        .strip_prefix('"')?
        .strip_suffix('"')?
        .chars()
        .peekable();
    let mut decoded = String::new();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            return None;
        }
        if ch != '\\' {
            decoded.push(ch);
            continue;
        }
        match chars.next()? {
            'n' => decoded.push('\n'),
            'r' => decoded.push('\r'),
            't' => decoded.push('\t'),
            '0' => decoded.push('\0'),
            ch @ ('\\' | '\'' | '"') => decoded.push(ch),
            'x' => {
                let high = chars.next()?.to_digit(16)?;
                let low = chars.next()?.to_digit(16)?;
                let code = high * 16 + low;
                if code > 0x7f {
                    return None;
                }
                decoded.push(char::from_u32(code)?);
            }
            'u' => {
                if chars.next()? != '{' {
                    return None;
                }
                let mut digits = String::new();
                loop {
                    match chars.next()? {
                        '}' => break,
                        '_' => {}
                        ch if ch.is_ascii_hexdigit() && digits.len() < 6 => digits.push(ch),
                        _ => return None,
                    }
                }
                decoded.push(char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?);
            }
            ch @ ('\n' | '\r') => {
                if ch == '\r' && chars.next()? != '\n' {
                    return None;
                }
                while chars
                    .next_if(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'))
                    .is_some()
                {}
            }
            _ => return None,
        }
    }
    Some(decoded)
}

pub(in crate::extraction::code) fn clean_comment_text(value: &str) -> String {
    let stripped = value
        .strip_prefix("/**")
        .or_else(|| value.strip_prefix("/*!"))
        .or_else(|| value.strip_prefix("/*"))
        .unwrap_or(value);
    let stripped = stripped.strip_suffix("*/").unwrap_or(stripped);
    stripped
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("//") {
                rest.strip_prefix(['/', '!']).unwrap_or(rest).trim_start()
            } else if let Some(rest) = trimmed.strip_prefix('#') {
                rest.trim_start()
            } else if let Some(rest) = trimmed.strip_prefix('*') {
                rest.trim_start()
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

pub(in crate::extraction::code) fn closest_ancestor<'tree>(mut node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    while let Some(parent) = node.parent() {
        if parent.kind() == kind {
            return Some(parent);
        }
        node = parent;
    }
    None
}

pub(in crate::extraction::code) fn find_descendant_by_kind<'tree>(node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    if node.kind() == kind {
        return Some(node);
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find_map(|child| find_descendant_by_kind(child, kind))
}

// Nodes without a matching symbol category remain unclassified.
pub(in crate::extraction::code) fn classify_code_node(node: Node<'_>, scan: &ChildScan<'_>) -> Option<SymbolType> {
    Some(match node.kind() {
        "decorated_definition" => {
            return inner_python_definition(node, scan).and_then(|inner| classify_code_node(inner, &ChildScan::scan(inner)));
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

