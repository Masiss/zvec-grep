use tree_sitter::Node;

use crate::domain::{FileFormat, Language, SymbolType};

#[derive(Clone, Copy, Debug)]
pub(super) struct LanguageAdapter {
    kind: Language,
    entity_types: &'static [&'static str],
    scope_types: &'static [&'static str],
}

const C: LanguageAdapter = LanguageAdapter {
    kind: Language::C,
    entity_types: &[
        "declaration",
        "field_declaration",
        "function_definition",
        "macro_type_specifier",
        "struct_specifier",
        "union_specifier",
        "enum_specifier",
        "type_definition",
    ],
    scope_types: &["struct_specifier", "union_specifier"],
};
const CPP: LanguageAdapter = LanguageAdapter {
    kind: Language::Cpp,
    entity_types: &[
        "alias_declaration",
        "declaration",
        "field_declaration",
        "function_definition",
        "macro_type_specifier",
        "class_specifier",
        "struct_specifier",
        "union_specifier",
        "enum_specifier",
    ],
    scope_types: &[
        "namespace_definition",
        "class_specifier",
        "struct_specifier",
        "union_specifier",
    ],
};
const CSHARP: LanguageAdapter = LanguageAdapter {
    kind: Language::CSharp,
    entity_types: &[
        "class_declaration",
        "constructor_declaration",
        "conversion_operator_declaration",
        "delegate_declaration",
        "destructor_declaration",
        "enum_declaration",
        "enum_member_declaration",
        "event_declaration",
        "event_field_declaration",
        "field_declaration",
        "file_scoped_namespace_declaration",
        "indexer_declaration",
        "interface_declaration",
        "local_function_statement",
        "method_declaration",
        "namespace_declaration",
        "operator_declaration",
        "property_declaration",
        "record_declaration",
        "struct_declaration",
    ],
    scope_types: &[
        "class_declaration",
        "enum_declaration",
        "file_scoped_namespace_declaration",
        "interface_declaration",
        "namespace_declaration",
        "record_declaration",
        "struct_declaration",
    ],
};
const GO: LanguageAdapter = LanguageAdapter {
    kind: Language::Go,
    entity_types: &[
        "function_declaration",
        "method_elem",
        "method_spec",
        "method_declaration",
        "type_alias",
        "type_spec",
    ],
    scope_types: &["type_spec"],
};
const JAVA: LanguageAdapter = LanguageAdapter {
    kind: Language::Java,
    entity_types: &[
        "annotation_type_declaration",
        "class_declaration",
        "constructor_declaration",
        "constant_declaration",
        "enum_declaration",
        "field_declaration",
        "interface_declaration",
        "method_declaration",
        "record_declaration",
    ],
    scope_types: &[
        "annotation_type_declaration",
        "class_declaration",
        "enum_declaration",
        "interface_declaration",
        "record_declaration",
    ],
};
const JAVASCRIPT: LanguageAdapter = LanguageAdapter {
    kind: Language::JavaScript,
    entity_types: &[
        "class_declaration",
        "field_definition",
        "function_declaration",
        "generator_function_declaration",
        "method_definition",
        "pair",
        "variable_declarator",
    ],
    scope_types: &["class_declaration"],
};
const PYTHON: LanguageAdapter = LanguageAdapter {
    kind: Language::Python,
    entity_types: &[
        "class_definition",
        "decorated_definition",
        "function_definition",
    ],
    scope_types: &["class_definition", "decorated_definition"],
};
const RUST: LanguageAdapter = LanguageAdapter {
    kind: Language::Rust,
    entity_types: &[
        "enum_item",
        "const_item",
        "function_item",
        "function_signature_item",
        "impl_item",
        "mod_item",
        "static_item",
        "struct_item",
        "trait_item",
        "type_item",
        "union_item",
    ],
    scope_types: &["impl_item", "mod_item", "trait_item"],
};
const TYPESCRIPT: LanguageAdapter = LanguageAdapter {
    kind: Language::TypeScript,
    entity_types: &[
        "abstract_class_declaration",
        "abstract_method_signature",
        "class_declaration",
        "enum_declaration",
        "field_definition",
        "function_declaration",
        "function_signature",
        "generator_function_declaration",
        "interface_declaration",
        "internal_module",
        "method_signature",
        "method_definition",
        "module",
        "pair",
        "property_signature",
        "public_field_definition",
        "type_alias_declaration",
        "variable_declarator",
    ],
    scope_types: &[
        "abstract_class_declaration",
        "class_declaration",
        "internal_module",
        "interface_declaration",
        "module",
    ],
};

pub(super) fn resolve_adapter(format: FileFormat) -> Option<&'static LanguageAdapter> {
    match format {
        FileFormat::C => Some(&C),
        FileFormat::Cpp => Some(&CPP),
        FileFormat::CSharp => Some(&CSHARP),
        FileFormat::Go => Some(&GO),
        FileFormat::Java => Some(&JAVA),
        FileFormat::JavaScript => Some(&JAVASCRIPT),
        FileFormat::Python => Some(&PYTHON),
        FileFormat::Rust => Some(&RUST),
        FileFormat::TypeScript => Some(&TYPESCRIPT),
        _ => None,
    }
}

#[allow(dead_code)]
impl LanguageAdapter {
    pub(super) const fn language(self) -> Language {
        self.kind
    }

    /// Kind strings interned by the arena module for its id tables.
    pub(super) const fn entity_type_kinds(self) -> &'static [&'static str] {
        self.entity_types
    }

    pub(super) const fn scope_type_kinds(self) -> &'static [&'static str] {
        self.scope_types
    }

    /// Whether this node's kind can be an entity or a scope, i.e. whether a
    /// ChildScan is worth taking before the should-index/enter checks.
    pub(super) fn needs_scan(self, node: Node<'_>) -> bool {
        self.entity_types.contains(&node.kind()) || self.scope_types.contains(&node.kind())
    }

    pub(super) fn is_entity(
        self,
        node: Node<'_>,
        scan: &ChildScan<'_>,
        has_function: bool,
        exported_nonempty: bool,
        in_exported_object: bool,
    ) -> bool {
        self.entity_types.contains(&node.kind())
            && self.should_index_entity(
                node,
                scan,
                has_function,
                exported_nonempty,
                in_exported_object,
            )
    }

    /// Legacy ancestor climb used by outline callers that have no walk
    /// context; the indexing walk passes the frame-tracked equivalent.
    pub(super) fn is_in_exported_object(self, node: Node<'_>) -> bool {
        exported_object_variable(node).is_some()
    }

    pub(super) fn has_function_value(self, node: Node<'_>, scan: &ChildScan<'_>) -> bool {
        has_function_value(node, scan)
    }

    pub(super) fn exported_object_entities<'tree>(
        self,
        node: Node<'tree>,
        source: &[u8],
    ) -> Vec<Node<'tree>> {
        exported_object_function_entities(node, source)
    }

    pub(super) fn is_scope(self, node: Node<'_>, scan: &ChildScan<'_>) -> bool {
        self.scope_types.contains(&node.kind()) && self.should_enter_scope(node, scan)
    }

    pub(super) fn resolve_entities<'tree>(
        self,
        node: Node<'tree>,
        _source: &[u8],
        scan: &ChildScan<'tree>,
        exported: &[Node<'tree>],
    ) -> Vec<Node<'tree>> {
        if matches!(self.kind, Language::JavaScript | Language::TypeScript)
            && node.kind() == "variable_declarator"
            && !exported.is_empty()
        {
            return exported.to_vec();
        }
        if self.kind == Language::CSharp {
            if matches!(
                node.kind(),
                "namespace_declaration" | "file_scoped_namespace_declaration"
            ) {
                return scan
                    .by_field("name")
                    .map_or_else(|| vec![node], |name| vec![name]);
            }
            if matches!(node.kind(), "field_declaration" | "event_field_declaration") {
                if !scan.field_declarators().is_empty() {
                    return scan.field_declarators().to_vec();
                }
            }
        }
        vec![node]
    }

    pub(super) fn enter_scope_node<'tree>(
        self,
        node: Node<'tree>,
        scan: &ChildScan<'tree>,
    ) -> Node<'tree> {
        match self.kind {
            Language::Go => scan.by_field("type").unwrap_or(node),
            Language::Python if node.kind() == "decorated_definition" => {
                inner_python_definition(node, scan)
                    .filter(|inner| inner.kind() == "class_definition")
                    .unwrap_or(node)
            }
            _ => node,
        }
    }

    /// Node whose children are walked to find entities nested inside `node`.
    /// A decorated Python definition wraps its function/class definition, so
    /// walking the inner definition avoids re-emitting it as a nested entity.
    pub(super) fn entity_descent_node<'tree>(
        self,
        node: Node<'tree>,
        scan: &ChildScan<'tree>,
    ) -> Node<'tree> {
        match self.kind {
            Language::Python if node.kind() == "decorated_definition" => {
                inner_python_definition(node, scan).unwrap_or(node)
            }
            _ => node,
        }
    }

    pub(super) fn extract_name(
        self,
        node: Node<'_>,
        source: &[u8],
        scan: &ChildScan<'_>,
    ) -> Option<String> {
        match self.kind {
            Language::C | Language::Cpp => extract_c_family_name(node, source, scan),
            Language::CSharp => extract_csharp_name(node, source, scan),
            Language::Go => scan.by_field("name").map(|child| text(child, source).to_owned()),
            Language::Java
                if matches!(node.kind(), "field_declaration" | "constant_declaration") =>
            {
                scan.by_field("declarator")
                    .and_then(|declarator| field_text(declarator, "name", source))
            }
            Language::Java => name_field(node, source, scan),
            Language::JavaScript | Language::TypeScript => {
                extract_javascript_typescript_name(node, source, scan)
            }
            Language::Python => {
                if node.kind() == "decorated_definition" {
                    inner_python_definition(node, scan)
                        .and_then(|inner| field_text(inner, "name", source))
                } else {
                    scan.by_field("name").map(|child| text(child, source).to_owned())
                }
            }
            Language::Rust => {
                if node.kind() == "impl_item" {
                    scan.by_field("type").map(|child| text(child, source).to_owned())
                } else {
                    scan.by_field("name").map(|child| text(child, source).to_owned())
                }
            }
        }
    }

    /// Extra breadcrumb segments to append for this entity on top of the
    /// ambient breadcrumb ([] for the common identity case).
    pub(super) fn scope_suffix(
        self,
        node: Node<'_>,
        source: &[u8],
        breadcrumb: &[String],
        scan: &ChildScan<'_>,
        exported_name: Option<&str>,
    ) -> Vec<String> {
        match self.kind {
            Language::C | Language::Cpp if is_c_function_type(node.kind()) => {
                let Some(name) = extract_raw_c_function_name(node, source, scan) else {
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
            Language::Go if node.kind() == "method_declaration" => {
                let Some(receiver) = scan.by_field("receiver") else {
                    return Vec::new();
                };
                let Some(receiver_type) = text(receiver, source)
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

    pub(super) fn classify(
        self,
        node: Node<'_>,
        scan: &ChildScan<'_>,
        has_function: bool,
    ) -> Option<SymbolType> {
        match self.kind {
            Language::C | Language::Cpp => classify_c_family(node, scan),
            Language::CSharp => classify_csharp(node, scan),
            Language::Go => classify_go(node, scan),
            Language::Java if node.kind() == "field_declaration" => Some(SymbolType::Value),
            Language::JavaScript | Language::TypeScript => {
                classify_javascript_typescript(node, scan, has_function)
            }
            _ => classify_code_node(node, scan),
        }
    }

    pub(super) fn extract_signature(
        self,
        node: Node<'_>,
        source: &[u8],
        scan: &ChildScan<'_>,
    ) -> Option<String> {
        match self.kind {
            Language::CSharp => extract_csharp_signature(node, source, scan),
            Language::JavaScript | Language::TypeScript => {
                extract_javascript_signature(node, source, scan)
            }
            Language::Python => {
                let definition = inner_python_definition(node, scan).unwrap_or(node);
                if definition.id() == node.id() {
                    extract_generic_signature(node, source, Some(scan))
                } else {
                    extract_generic_signature(definition, source, None)
                }
            }
            _ => extract_generic_signature(node, source, Some(scan)),
        }
    }

    pub(super) fn preceding_doc(self, node: Node<'_>, source: &[u8]) -> Option<String> {
        if self.kind == Language::CSharp {
            extract_preceding_csharp_doc(node, source)
        } else {
            extract_preceding_doc(node, source)
        }
    }

    /// Wrapper kinds whose preceding documentation attaches to entities
    /// inside them (see extract_doc). The indexing walk maintains a
    /// per-frame cache of these so entities do not re-climb per level.
    pub(super) fn is_doc_wrapper(self, kind: &str) -> bool {
        match self.kind {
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

    pub(super) fn extract_doc(self, node: Node<'_>, source: &[u8]) -> Option<String> {
        self.extract_doc_ctx(node, source, None)
    }

    /// `doc_stack` is the walk's per-frame wrapper-doc cache, outermost
    /// first: `None` entry = non-wrapper frame (stops the climb),
    /// `Some(doc)` = wrapper frame with its preceding doc precomputed.
    /// `None` stack falls back to climbing parents directly (outline).
    pub(super) fn extract_doc_ctx(
        self,
        node: Node<'_>,
        source: &[u8],
        doc_stack: Option<&[Option<Option<String>>]>,
    ) -> Option<String> {
        let mut documentation = self.preceding_doc(node, source);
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
                let mut declaration = node;
                while let Some(parent) = declaration
                    .parent()
                    .filter(|parent| self.is_doc_wrapper(parent.kind()))
                {
                    if let Some(outer) = self.preceding_doc(parent, source) {
                        documentation = Some(match documentation {
                            Some(inner) => format!("{outer}\n{inner}"),
                            None => outer,
                        });
                    }
                    declaration = parent;
                }
            }
        }
        if self.kind == Language::Rust {
            let inner = extract_rust_inner_doc(node, source);
            documentation = match (documentation, inner) {
                (Some(outer), Some(inner)) => Some(format!("{outer}\n{inner}")),
                (outer, inner) => outer.or(inner),
            };
        }
        documentation
    }

    fn should_index_entity(
        self,
        node: Node<'_>,
        scan: &ChildScan<'_>,
        has_function: bool,
        exported_nonempty: bool,
        in_exported_object: bool,
    ) -> bool {
        match self.kind {
            Language::C | Language::Cpp => {
                if matches!(node.kind(), "declaration" | "field_declaration") {
                    find_descendant_by_kind(node, "function_declarator").is_some()
                } else if node.kind() == "macro_type_specifier" {
                    // The text check is repeated by name extraction; keeping the node here
                    // lets malformed macro function types fall out when no name is found.
                    true
                } else {
                    true
                }
            }
            Language::JavaScript | Language::TypeScript => {
                should_index_javascript_typescript_entity(
                    node,
                    scan,
                    has_function,
                    exported_nonempty,
                    in_exported_object,
                )
            }
            Language::Java
                if matches!(node.kind(), "field_declaration" | "constant_declaration") =>
            {
                scan.count_kind("variable_declarator") == 1
                    && find_descendant_by_kind(node, "class_body").is_none()
            }
            _ => true,
        }
    }

    fn should_enter_scope(self, node: Node<'_>, scan: &ChildScan<'_>) -> bool {
        match self.kind {
            Language::Go if node.kind() == "type_spec" => scan
                .by_field("type")
                .is_some_and(|kind| matches!(kind.kind(), "interface_type" | "struct_type")),
            Language::Python if node.kind() == "decorated_definition" => {
                inner_python_definition(node, scan)
                    .is_some_and(|inner| inner.kind() == "class_definition")
            }
            _ => true,
        }
    }
}

/// One-pass scan of a node's direct named children: the grammar field each
/// child fills (when assigned) plus the child node. Every entity-metadata
/// helper (should-index, resolve, classify, name, signature body, scope
/// suffix) reads from this single scan instead of re-scanning the same
/// children through tree-sitter field lookups.
pub(super) struct ChildScan<'tree> {
    children: Vec<(Option<&'tree str>, Node<'tree>)>,
    field_declarators: Vec<Node<'tree>>,
}

impl<'tree> ChildScan<'tree> {
    pub(super) fn scan(node: Node<'tree>) -> Self {
        let mut children = Vec::new();
        let mut field_declarators = Vec::new();
        let mut cursor = node.walk();
        if cursor.goto_first_child() {
            loop {
                let child = cursor.node();
                // Keep unnamed children too: some grammar fields (e.g. a C#
                // operator token) point at anonymous nodes that
                // child_by_field_name would have found.
                children.push((cursor.field_name(), child));
                if child.kind() == "variable_declaration" {
                    let mut inner = child.walk();
                    field_declarators.extend(
                        child
                            .named_children(&mut inner)
                            .filter(|declarator| declarator.kind() == "variable_declarator"),
                    );
                }
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
        }
        Self {
            children,
            field_declarators,
        }
    }

    pub(super) fn by_field(&self, field: &str) -> Option<Node<'tree>> {
        self.children
            .iter()
            .find(|(child_field, _)| *child_field == Some(field))
            .map(|(_, child)| *child)
    }

    pub(super) fn first_by_kinds(&self, kinds: &[&str]) -> Option<Node<'tree>> {
        self.children
            .iter()
            .find(|(_, child)| kinds.contains(&child.kind()))
            .map(|(_, child)| *child)
    }

    pub(super) fn count_kind(&self, kind: &str) -> usize {
        self.children
            .iter()
            .filter(|(_, child)| child.kind() == kind)
            .count()
    }

    pub(super) fn field_declarators(&self) -> &[Node<'tree>] {
        &self.field_declarators
    }
}

pub(super) fn named_children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

pub(super) fn text<'source>(node: Node<'_>, source: &'source [u8]) -> &'source str {
    node.utf8_text(source).unwrap_or_default()
}

fn field_text(node: Node<'_>, field: &str, source: &[u8]) -> Option<String> {
    node.child_by_field_name(field)
        .map(|child| text(child, source).to_owned())
}

fn name_field(_node: Node<'_>, source: &[u8], scan: &ChildScan<'_>) -> Option<String> {
    scan.by_field("name")
        .map(|child| text(child, source).to_owned())
        .or_else(|| {
            scan.first_by_kinds(&["identifier", "property_identifier", "type_identifier"])
                .map(|child| text(child, source).to_owned())
        })

}

fn is_c_function_type(kind: &str) -> bool {
    matches!(
        kind,
        "declaration" | "field_declaration" | "function_definition" | "macro_type_specifier"
    )
}

fn extract_c_family_name(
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

fn extract_raw_c_function_name(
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

fn find_identifier_leaf(mut node: Node<'_>) -> Option<Node<'_>> {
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

pub(super) fn extract_c_function_name(value: &str) -> Option<String> {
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

pub(super) fn is_simple_c_identifier(value: &str) -> bool {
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

fn classify_c_family(node: Node<'_>, scan: &ChildScan<'_>) -> Option<SymbolType> {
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

fn classify_go(node: Node<'_>, scan: &ChildScan<'_>) -> Option<SymbolType> {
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

fn extract_csharp_name(node: Node<'_>, source: &[u8], scan: &ChildScan<'_>) -> Option<String> {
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

fn classify_csharp(node: Node<'_>, scan: &ChildScan<'_>) -> Option<SymbolType> {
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

fn extract_csharp_signature(node: Node<'_>, source: &[u8], scan: &ChildScan<'_>) -> Option<String> {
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

fn extract_csharp_field_signature(node: Node<'_>, source: &[u8]) -> Option<String> {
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

fn should_index_javascript_typescript_entity(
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

fn has_function_value(node: Node<'_>, scan: &ChildScan<'_>) -> bool {
    let value = scan.by_field("value").or_else(|| {
        scan.first_by_kinds(&["arrow_function", "function_expression"])
    });
    let _ = node;
    value.is_some_and(contains_function_value)
}

fn contains_function_value(node: Node<'_>) -> bool {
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

fn exported_object_function_entities<'tree>(node: Node<'tree>, _source: &[u8]) -> Vec<Node<'tree>> {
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

fn exported_object_variable(node: Node<'_>) -> Option<Node<'_>> {
    let object =
        closest_ancestor(node, "object").or_else(|| closest_ancestor(node, "object_expression"))?;
    let variable = object.parent()?;
    (variable.kind() == "variable_declarator"
        && closest_ancestor(variable, "export_statement").is_some())
    .then_some(variable)
}


fn extract_javascript_typescript_name(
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

fn classify_javascript_typescript(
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

fn inner_python_definition<'tree>(
    node: Node<'tree>,
    scan: &ChildScan<'tree>,
) -> Option<Node<'tree>> {
    if node.kind() != "decorated_definition" {
        return None;
    }
    scan.first_by_kinds(&["function_definition", "class_definition"])
}

fn extract_javascript_signature(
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

fn extract_generic_signature(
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

fn extract_signature_prefix(node: Node<'_>, source: &[u8], end_byte: usize) -> String {
    let mut prefix = String::new();
    append_signature(node, source, end_byte, false, &mut prefix, None);
    prefix
}

// Empty nested bodies preserve declaration suffixes, such as a C typedef's alias.
fn append_signature(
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
fn extract_preceding_csharp_doc(node: Node<'_>, source: &[u8]) -> Option<String> {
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
fn extract_preceding_doc(node: Node<'_>, source: &[u8]) -> Option<String> {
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
fn is_comment(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "comment" | "line_comment" | "block_comment" | "documentation_comment"
    )
}

#[allow(dead_code)]
fn extract_rust_inner_doc(node: Node<'_>, source: &[u8]) -> Option<String> {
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
fn extract_rust_doc_attribute(node: Node<'_>, source: &[u8]) -> Option<String> {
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

pub(super) fn decode_rust_string(literal: &str) -> Option<String> {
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

pub(super) fn clean_comment_text(value: &str) -> String {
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

fn closest_ancestor<'tree>(mut node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    while let Some(parent) = node.parent() {
        if parent.kind() == kind {
            return Some(parent);
        }
        node = parent;
    }
    None
}

fn find_descendant_by_kind<'tree>(node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    if node.kind() == kind {
        return Some(node);
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find_map(|child| find_descendant_by_kind(child, kind))
}

// Nodes without a matching symbol category remain unclassified.
fn classify_code_node(node: Node<'_>, scan: &ChildScan<'_>) -> Option<SymbolType> {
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
