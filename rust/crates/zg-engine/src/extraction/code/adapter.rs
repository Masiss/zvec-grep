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

mod helpers;
pub(super) use helpers::*;
