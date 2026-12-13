//! Language adapter tables (extracted from adapter.rs).

use super::*;

pub(super) const C: LanguageAdapter = LanguageAdapter {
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
pub(super) const CPP: LanguageAdapter = LanguageAdapter {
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
pub(super) const CSHARP: LanguageAdapter = LanguageAdapter {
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
pub(super) const GO: LanguageAdapter = LanguageAdapter {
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
pub(super) const JAVA: LanguageAdapter = LanguageAdapter {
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
pub(super) const JAVASCRIPT: LanguageAdapter = LanguageAdapter {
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
pub(super) const PYTHON: LanguageAdapter = LanguageAdapter {
    kind: Language::Python,
    entity_types: &[
        "class_definition",
        "decorated_definition",
        "function_definition",
    ],
    scope_types: &["class_definition", "decorated_definition"],
};
pub(super) const RUST: LanguageAdapter = LanguageAdapter {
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
pub(super) const TYPESCRIPT: LanguageAdapter = LanguageAdapter {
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

