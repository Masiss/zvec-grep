use super::*;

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

pub(in crate::extraction::code) fn extract_signature_prefix(
    node: Node<'_>,
    source: &[u8],
    end_byte: usize,
) -> String {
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
            node.named_children(&mut cursor)
                .find(|child| SIGNATURE_BODY_KINDS.contains(&child.kind()))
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
pub(in crate::extraction::code) fn extract_preceding_csharp_doc(
    node: Node<'_>,
    source: &[u8],
) -> Option<String> {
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
pub(in crate::extraction::code) fn extract_preceding_doc(
    node: Node<'_>,
    source: &[u8],
) -> Option<String> {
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
pub(in crate::extraction::code) fn extract_rust_inner_doc(
    node: Node<'_>,
    source: &[u8],
) -> Option<String> {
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
pub(in crate::extraction::code) fn extract_rust_doc_attribute(
    node: Node<'_>,
    source: &[u8],
) -> Option<String> {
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

pub(in crate::extraction::code) fn closest_ancestor<'tree>(
    mut node: Node<'tree>,
    kind: &str,
) -> Option<Node<'tree>> {
    while let Some(parent) = node.parent() {
        if parent.kind() == kind {
            return Some(parent);
        }
        node = parent;
    }
    None
}

pub(in crate::extraction::code) fn find_descendant_by_kind<'tree>(
    node: Node<'tree>,
    kind: &str,
) -> Option<Node<'tree>> {
    if node.kind() == kind {
        return Some(node);
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find_map(|child| find_descendant_by_kind(child, kind))
}

// Nodes without a matching symbol category remain unclassified.
pub(in crate::extraction::code) fn classify_code_node(
    node: Node<'_>,
    scan: &ChildScan<'_>,
) -> Option<SymbolType> {
    Some(match node.kind() {
        "decorated_definition" => {
            return inner_python_definition(node, scan)
                .and_then(|inner| classify_code_node(inner, &ChildScan::scan(inner)));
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
