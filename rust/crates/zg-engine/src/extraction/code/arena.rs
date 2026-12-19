//! Arena-native tree representation for the indexing walk.
//!
//! One preorder tree-cursor pass over the named nodes of a parsed tree
//! (plus unnamed nodes that carry a grammar field, e.g. a C# operator
//! token: the legacy ChildScan kept those because field lookups can
//! resolve to them; the walk itself still visits named nodes only)
//! builds a flat `Vec<ArenaNode>`. Kinds and field names are interned to
//! `u16` ids (per file); all walk-time navigation is index arithmetic over
//! child/sibling/parent links plus reverse-preorder DP flags. If any
//! ERROR node is seen during collect the whole collect aborts and the
//! caller takes the plain-text fallback (replacing the old separate
//! `contains_error_node` pre-scan).

use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use tree_sitter::Node;

use crate::domain::{Language, SymbolType};

use super::super::spi::ExtractionProfile;
use super::adapter::{
    LanguageAdapter, clean_comment_text, decode_rust_string, extract_c_function_name,
    is_simple_c_identifier,
};

pub(super) const MAX_IDX: u32 = u32::MAX;

const FLAG_HAS_FUNCTION_DECLARATOR: u8 = 1 << 0;
const FLAG_HAS_CLASS_BODY: u8 = 1 << 1;
const FLAG_CONTAINS_FUNCTION_VALUE: u8 = 1 << 2;
const FLAG_HAS_ERROR: u8 = 1 << 3;

#[derive(Debug)]
pub(super) struct ArenaNode {
    pub(super) kind: u16,
    pub(super) field_id: u16,
    pub(super) start_byte: u32,
    pub(super) end_byte: u32,
    pub(super) start_row: u32,
    pub(super) start_col: u32,
    pub(super) end_row: u32,
    pub(super) end_col: u32,
    pub(super) first_child: u32,
    pub(super) next_sibling: u32,
    pub(super) prev_sibling: u32,
    pub(super) parent: u32,
    pub(super) subtree_end: u32,
    pub(super) flags: u8,
    pub(super) is_named: bool,
}

pub(super) enum CollectError {
    HasError,
}

#[derive(Debug)]
pub(super) struct Arena {
    nodes: Vec<ArenaNode>,
    kind_strs: Vec<String>,
    kind_map: HashMap<String, u16>,
    // Grammar numeric id -> arena id: the collect hot loop keys these by
    // tree-sitter's u16 kind/field ids instead of hashing names per node.
    // Arena ids and string tables are assigned in the same encounter
    // order as the name-keyed maps, so outputs are identical. Indexed by
    // grammar id (grow-on-demand); arena id 0 is the reserved empty-string
    // sentinel never assigned to a real kind/field, so 0 marks a miss.
    kind_id_map: Vec<u16>,
    field_strs: Vec<String>,
    field_map: HashMap<String, u16>,
    field_id_map: Vec<u16>,
    entity_ids: HashSet<u16>,
    scope_ids: HashSet<u16>,
    // Arena ids whose kind ends in `_identifier` (plus `identifier`,
    // `destructor_name`, `operator_name`), built once at the end of
    // collect from the interned kind strings.
    identifier_like_ids: HashSet<u16>,
    pub(super) id_function_declarator: u16,
    pub(super) id_class_body: u16,
    pub(super) id_arrow_function: u16,
    pub(super) id_function_expression: u16,
    pub(super) id_call_expression: u16,
    pub(super) id_arguments: u16,
    // Pre-interned arena ids for every literal kind compared on the
    // walk/arena hot path (walk frames, classify, names, signatures);
    // comparisons against these are u16 equality, never string compares.
    // A kind absent from this file's grammar simply never matches.
    pub(super) id_abstract_class_declaration: u16,
    pub(super) id_abstract_method_signature: u16,
    pub(super) id_accessor_list: u16,
    pub(super) id_alias_declaration: u16,
    pub(super) id_ambient_declaration: u16,
    pub(super) id_annotation: u16,
    pub(super) id_annotation_type_declaration: u16,
    pub(super) id_array_declarator: u16,
    pub(super) id_attribute: u16,
    pub(super) id_attribute_declaration: u16,
    pub(super) id_attribute_item: u16,
    pub(super) id_attribute_list: u16,
    pub(super) id_attribute_specifier: u16,
    pub(super) id_block: u16,
    pub(super) id_block_comment: u16,
    pub(super) id_class_declaration: u16,
    pub(super) id_class_definition: u16,
    pub(super) id_class_specifier: u16,
    pub(super) id_comment: u16,
    pub(super) id_compilation_unit: u16,
    pub(super) id_compound_statement: u16,
    pub(super) id_const_item: u16,
    pub(super) id_constant_declaration: u16,
    pub(super) id_constructor_declaration: u16,
    pub(super) id_constructor_initializer: u16,
    pub(super) id_conversion_operator_declaration: u16,
    pub(super) id_declaration: u16,
    pub(super) id_declaration_list: u16,
    pub(super) id_decorated_definition: u16,
    pub(super) id_decorator: u16,
    pub(super) id_delegate_declaration: u16,
    pub(super) id_destructor_declaration: u16,
    pub(super) id_destructor_name: u16,
    pub(super) id_documentation_comment: u16,
    pub(super) id_enum_declaration: u16,
    pub(super) id_enum_item: u16,
    pub(super) id_enum_member_declaration: u16,
    pub(super) id_enum_specifier: u16,
    pub(super) id_event_declaration: u16,
    pub(super) id_event_field_declaration: u16,
    pub(super) id_export_statement: u16,
    pub(super) id_field_declaration: u16,
    pub(super) id_field_declaration_list: u16,
    pub(super) id_field_definition: u16,
    pub(super) id_file_scoped_namespace_declaration: u16,
    pub(super) id_function_declaration: u16,
    pub(super) id_function_definition: u16,
    pub(super) id_function_item: u16,
    pub(super) id_function_signature: u16,
    pub(super) id_function_signature_item: u16,
    pub(super) id_generator_function: u16,
    pub(super) id_generator_function_declaration: u16,
    pub(super) id_identifier: u16,
    pub(super) id_impl_item: u16,
    pub(super) id_indexer_declaration: u16,
    pub(super) id_init_declarator: u16,
    pub(super) id_inner_attribute_item: u16,
    pub(super) id_interface_declaration: u16,
    pub(super) id_interface_type: u16,
    pub(super) id_internal_module: u16,
    pub(super) id_lexical_declaration: u16,
    pub(super) id_line_comment: u16,
    pub(super) id_local_function_statement: u16,
    pub(super) id_macro_type_specifier: u16,
    pub(super) id_marker_annotation: u16,
    pub(super) id_method_declaration: u16,
    pub(super) id_method_definition: u16,
    pub(super) id_method_elem: u16,
    pub(super) id_method_signature: u16,
    pub(super) id_method_spec: u16,
    pub(super) id_mod_item: u16,
    pub(super) id_modifier: u16,
    pub(super) id_module: u16,
    pub(super) id_namespace_declaration: u16,
    pub(super) id_namespace_definition: u16,
    pub(super) id_object: u16,
    pub(super) id_object_expression: u16,
    pub(super) id_operator_declaration: u16,
    pub(super) id_operator_name: u16,
    pub(super) id_pair: u16,
    pub(super) id_parenthesized_declarator: u16,
    pub(super) id_pointer_declarator: u16,
    pub(super) id_property_declaration: u16,
    pub(super) id_property_identifier: u16,
    pub(super) id_property_signature: u16,
    pub(super) id_public_field_definition: u16,
    pub(super) id_qualified_name: u16,
    pub(super) id_raw_string_literal: u16,
    pub(super) id_record_declaration: u16,
    pub(super) id_reference_declarator: u16,
    pub(super) id_source_file: u16,
    pub(super) id_statement_block: u16,
    pub(super) id_static_item: u16,
    pub(super) id_string_literal: u16,
    pub(super) id_struct_declaration: u16,
    pub(super) id_struct_item: u16,
    pub(super) id_struct_specifier: u16,
    pub(super) id_struct_type: u16,
    pub(super) id_trait_item: u16,
    pub(super) id_type_alias: u16,
    pub(super) id_type_alias_declaration: u16,
    pub(super) id_type_declaration: u16,
    pub(super) id_type_definition: u16,
    pub(super) id_type_identifier: u16,
    pub(super) id_type_item: u16,
    pub(super) id_type_spec: u16,
    pub(super) id_union_specifier: u16,
    pub(super) id_variable_declaration: u16,
    pub(super) id_variable_declarator: u16,
}

fn intern_name(map: &mut HashMap<String, u16>, strings: &mut Vec<String>, name: &str) -> u16 {
    if let Some(&id) = map.get(name) {
        return id;
    }
    let id = strings.len() as u16;
    strings.push(name.to_owned());
    map.insert(name.to_owned(), id);
    id
}

fn cached_or_insert_id(
    cache: &mut Vec<u16>,
    grammar_id: u16,
    insert: impl FnOnce() -> Option<u16>,
) -> Option<u16> {
    let index = grammar_id as usize;
    if index < cache.len() && cache[index] != 0 {
        return Some(cache[index]);
    }
    let id = insert()?;
    if index >= cache.len() {
        cache.resize(index + 1, 0);
    }
    cache[index] = id;
    Some(id)
}

impl Arena {
    fn intern_kind(&mut self, kind: &str) -> u16 {
        intern_name(&mut self.kind_map, &mut self.kind_strs, kind)
    }

    fn intern_field(&mut self, field: &str) -> u16 {
        intern_name(&mut self.field_map, &mut self.field_strs, field)
    }

    fn intern_kind_by_grammar_id<'tree>(
        &mut self,
        grammar_id: u16,
        kind: impl FnOnce() -> &'tree str,
    ) -> u16 {
        let (cache, names, strings) = (
            &mut self.kind_id_map,
            &mut self.kind_map,
            &mut self.kind_strs,
        );
        cached_or_insert_id(cache, grammar_id, || {
            Some(intern_name(names, strings, kind()))
        })
        .expect("kind lookup always inserts")
    }

    fn intern_field_by_grammar_id<'tree>(
        &mut self,
        grammar_id: u16,
        field: impl FnOnce() -> Option<&'tree str>,
    ) -> Option<u16> {
        let (cache, names, strings) = (
            &mut self.field_id_map,
            &mut self.field_map,
            &mut self.field_strs,
        );
        cached_or_insert_id(cache, grammar_id, || {
            field().map(|field| intern_name(names, strings, field))
        })
    }

    fn kind_id_of(&self, kind: &str) -> u16 {
        self.kind_map.get(kind).copied().unwrap_or(0)
    }

    fn field_id_of(&self, field: &str) -> u16 {
        self.field_map.get(field).copied().unwrap_or(0)
    }

    pub(super) fn collect(
        root: Node<'_>,
        adapter: &LanguageAdapter,
        profile: &mut ExtractionProfile,
    ) -> Result<Self, CollectError> {
        let collect_started = Instant::now();
        profile.arena_collect_calls = profile.arena_collect_calls.saturating_add(1);
        let mut arena = Self {
            nodes: Vec::new(),
            kind_strs: vec![String::new()],
            kind_map: HashMap::new(),
            kind_id_map: Vec::new(),
            field_strs: vec![String::new()],
            field_map: HashMap::new(),
            field_id_map: Vec::new(),
            entity_ids: HashSet::new(),
            scope_ids: HashSet::new(),
            identifier_like_ids: HashSet::new(),
            id_function_declarator: 0,
            id_class_body: 0,
            id_arrow_function: 0,
            id_function_expression: 0,
            id_call_expression: 0,
            id_arguments: 0,
            id_abstract_class_declaration: 0,
            id_abstract_method_signature: 0,
            id_accessor_list: 0,
            id_alias_declaration: 0,
            id_ambient_declaration: 0,
            id_annotation: 0,
            id_annotation_type_declaration: 0,
            id_array_declarator: 0,
            id_attribute: 0,
            id_attribute_declaration: 0,
            id_attribute_item: 0,
            id_attribute_list: 0,
            id_attribute_specifier: 0,
            id_block: 0,
            id_block_comment: 0,
            id_class_declaration: 0,
            id_class_definition: 0,
            id_class_specifier: 0,
            id_comment: 0,
            id_compilation_unit: 0,
            id_compound_statement: 0,
            id_const_item: 0,
            id_constant_declaration: 0,
            id_constructor_declaration: 0,
            id_constructor_initializer: 0,
            id_conversion_operator_declaration: 0,
            id_declaration: 0,
            id_declaration_list: 0,
            id_decorated_definition: 0,
            id_decorator: 0,
            id_delegate_declaration: 0,
            id_destructor_declaration: 0,
            id_destructor_name: 0,
            id_documentation_comment: 0,
            id_enum_declaration: 0,
            id_enum_item: 0,
            id_enum_member_declaration: 0,
            id_enum_specifier: 0,
            id_event_declaration: 0,
            id_event_field_declaration: 0,
            id_export_statement: 0,
            id_field_declaration: 0,
            id_field_declaration_list: 0,
            id_field_definition: 0,
            id_file_scoped_namespace_declaration: 0,
            id_function_declaration: 0,
            id_function_definition: 0,
            id_function_item: 0,
            id_function_signature: 0,
            id_function_signature_item: 0,
            id_generator_function: 0,
            id_generator_function_declaration: 0,
            id_identifier: 0,
            id_impl_item: 0,
            id_indexer_declaration: 0,
            id_init_declarator: 0,
            id_inner_attribute_item: 0,
            id_interface_declaration: 0,
            id_interface_type: 0,
            id_internal_module: 0,
            id_lexical_declaration: 0,
            id_line_comment: 0,
            id_local_function_statement: 0,
            id_macro_type_specifier: 0,
            id_marker_annotation: 0,
            id_method_declaration: 0,
            id_method_definition: 0,
            id_method_elem: 0,
            id_method_signature: 0,
            id_method_spec: 0,
            id_mod_item: 0,
            id_modifier: 0,
            id_module: 0,
            id_namespace_declaration: 0,
            id_namespace_definition: 0,
            id_object: 0,
            id_object_expression: 0,
            id_operator_declaration: 0,
            id_operator_name: 0,
            id_pair: 0,
            id_parenthesized_declarator: 0,
            id_pointer_declarator: 0,
            id_property_declaration: 0,
            id_property_identifier: 0,
            id_property_signature: 0,
            id_public_field_definition: 0,
            id_qualified_name: 0,
            id_raw_string_literal: 0,
            id_record_declaration: 0,
            id_reference_declarator: 0,
            id_source_file: 0,
            id_statement_block: 0,
            id_static_item: 0,
            id_string_literal: 0,
            id_struct_declaration: 0,
            id_struct_item: 0,
            id_struct_specifier: 0,
            id_struct_type: 0,
            id_trait_item: 0,
            id_type_alias: 0,
            id_type_alias_declaration: 0,
            id_type_declaration: 0,
            id_type_definition: 0,
            id_type_identifier: 0,
            id_type_item: 0,
            id_type_spec: 0,
            id_union_specifier: 0,
            id_variable_declaration: 0,
            id_variable_declarator: 0,
        };
        for kind in adapter.entity_type_kinds() {
            let id = arena.intern_kind(kind);
            arena.entity_ids.insert(id);
        }
        for kind in adapter.scope_type_kinds() {
            let id = arena.intern_kind(kind);
            arena.scope_ids.insert(id);
        }
        arena.id_function_declarator = arena.intern_kind("function_declarator");
        arena.id_class_body = arena.intern_kind("class_body");
        arena.id_arrow_function = arena.intern_kind("arrow_function");
        arena.id_function_expression = arena.intern_kind("function_expression");
        arena.id_call_expression = arena.intern_kind("call_expression");
        arena.id_arguments = arena.intern_kind("arguments");
        let id_error = arena.intern_kind("ERROR");

        // Single preorder tree-cursor pass over all nodes; unnamed leaves
        // are skipped (they carry no walk-visible structure). `path[d]`
        // is the arena index of the named node at all-node depth `d`
        // (MAX_IDX when the node at that depth is unnamed).
        let mut cursor = root.walk();
        // Per-parent last-child tracker, aligned with `arena.nodes` by
        // index: sibling links are fused into this pass (see below)
        // instead of a separate link_children traversal.
        let mut last_child: Vec<u32> = Vec::new();
        let mut depth: usize = 0;
        let mut path: Vec<u32> = Vec::new();
        loop {
            let node = cursor.node();
            let cursor_field_id = cursor.field_id();
            let fallback_field_name = cursor_field_id
                .is_none()
                .then(|| cursor.field_name())
                .flatten();
            if node.is_named() || cursor_field_id.is_some() || fallback_field_name.is_some() {
                let kind_id = arena.intern_kind_by_grammar_id(node.kind_id(), || node.kind());
                if kind_id == id_error {
                    profile.arena_collect = profile
                        .arena_collect
                        .saturating_add(collect_started.elapsed());
                    return Err(CollectError::HasError);
                }
                let field_id = match cursor_field_id {
                    Some(grammar_field_id) => arena
                        .intern_field_by_grammar_id(grammar_field_id.get(), || cursor.field_name())
                        .unwrap_or(0),
                    None => fallback_field_name
                        .map(|field| arena.intern_field(field))
                        .unwrap_or(0),
                };
                let parent = if depth == 0 {
                    MAX_IDX
                } else {
                    path[..depth]
                        .iter()
                        .rev()
                        .find(|&&candidate| candidate != MAX_IDX)
                        .copied()
                        .unwrap_or(MAX_IDX)
                };
                let start = node.start_position();
                let end = node.end_position();
                let idx = arena.nodes.len() as u32;
                arena.nodes.push(ArenaNode {
                    kind: kind_id,
                    field_id,
                    start_byte: node.start_byte() as u32,
                    end_byte: node.end_byte() as u32,
                    start_row: start.row as u32,
                    start_col: start.column as u32,
                    end_row: end.row as u32,
                    end_col: end.column as u32,
                    first_child: MAX_IDX,
                    next_sibling: MAX_IDX,
                    prev_sibling: MAX_IDX,
                    parent,
                    subtree_end: idx,
                    flags: if node.has_error() { FLAG_HAS_ERROR } else { 0 },
                    is_named: node.is_named(),
                });
                last_child.push(MAX_IDX);
                if parent != MAX_IDX {
                    let parent_idx = parent as usize;
                    let prev = last_child[parent_idx];
                    arena.nodes[idx as usize].prev_sibling = prev;
                    if prev != MAX_IDX {
                        arena.nodes[prev as usize].next_sibling = idx;
                    } else {
                        arena.nodes[parent_idx].first_child = idx;
                    }
                    last_child[parent_idx] = idx;
                }
                if path.len() == depth {
                    path.push(idx);
                } else {
                    path[depth] = idx;
                }
            } else if path.len() == depth {
                path.push(MAX_IDX);
            } else {
                path[depth] = MAX_IDX;
            }

            // Advance to the next node in preorder.
            if cursor.goto_first_child() {
                depth += 1;
                continue;
            }
            let mut advanced = false;
            loop {
                if cursor.goto_next_sibling() {
                    advanced = true;
                    break;
                }
                if !cursor.goto_parent() {
                    break;
                }
                depth -= 1;
            }
            if !advanced {
                break;
            }
        }

        arena.id_abstract_class_declaration = arena.kind_id_of("abstract_class_declaration");
        arena.id_abstract_method_signature = arena.kind_id_of("abstract_method_signature");
        arena.id_accessor_list = arena.kind_id_of("accessor_list");
        arena.id_alias_declaration = arena.kind_id_of("alias_declaration");
        arena.id_ambient_declaration = arena.kind_id_of("ambient_declaration");
        arena.id_annotation = arena.kind_id_of("annotation");
        arena.id_annotation_type_declaration = arena.kind_id_of("annotation_type_declaration");
        arena.id_array_declarator = arena.kind_id_of("array_declarator");
        arena.id_attribute = arena.kind_id_of("attribute");
        arena.id_attribute_declaration = arena.kind_id_of("attribute_declaration");
        arena.id_attribute_item = arena.kind_id_of("attribute_item");
        arena.id_attribute_list = arena.kind_id_of("attribute_list");
        arena.id_attribute_specifier = arena.kind_id_of("attribute_specifier");
        arena.id_block = arena.kind_id_of("block");
        arena.id_block_comment = arena.kind_id_of("block_comment");
        arena.id_class_declaration = arena.kind_id_of("class_declaration");
        arena.id_class_definition = arena.kind_id_of("class_definition");
        arena.id_class_specifier = arena.kind_id_of("class_specifier");
        arena.id_comment = arena.kind_id_of("comment");
        arena.id_compilation_unit = arena.kind_id_of("compilation_unit");
        arena.id_compound_statement = arena.kind_id_of("compound_statement");
        arena.id_const_item = arena.kind_id_of("const_item");
        arena.id_constant_declaration = arena.kind_id_of("constant_declaration");
        arena.id_constructor_declaration = arena.kind_id_of("constructor_declaration");
        arena.id_constructor_initializer = arena.kind_id_of("constructor_initializer");
        arena.id_conversion_operator_declaration =
            arena.kind_id_of("conversion_operator_declaration");
        arena.id_declaration = arena.kind_id_of("declaration");
        arena.id_declaration_list = arena.kind_id_of("declaration_list");
        arena.id_decorated_definition = arena.kind_id_of("decorated_definition");
        arena.id_decorator = arena.kind_id_of("decorator");
        arena.id_delegate_declaration = arena.kind_id_of("delegate_declaration");
        arena.id_destructor_declaration = arena.kind_id_of("destructor_declaration");
        arena.id_destructor_name = arena.kind_id_of("destructor_name");
        arena.id_documentation_comment = arena.kind_id_of("documentation_comment");
        arena.id_enum_declaration = arena.kind_id_of("enum_declaration");
        arena.id_enum_item = arena.kind_id_of("enum_item");
        arena.id_enum_member_declaration = arena.kind_id_of("enum_member_declaration");
        arena.id_enum_specifier = arena.kind_id_of("enum_specifier");
        arena.id_event_declaration = arena.kind_id_of("event_declaration");
        arena.id_event_field_declaration = arena.kind_id_of("event_field_declaration");
        arena.id_export_statement = arena.kind_id_of("export_statement");
        arena.id_field_declaration = arena.kind_id_of("field_declaration");
        arena.id_field_declaration_list = arena.kind_id_of("field_declaration_list");
        arena.id_field_definition = arena.kind_id_of("field_definition");
        arena.id_file_scoped_namespace_declaration =
            arena.kind_id_of("file_scoped_namespace_declaration");
        arena.id_function_declaration = arena.kind_id_of("function_declaration");
        arena.id_function_definition = arena.kind_id_of("function_definition");
        arena.id_function_item = arena.kind_id_of("function_item");
        arena.id_function_signature = arena.kind_id_of("function_signature");
        arena.id_function_signature_item = arena.kind_id_of("function_signature_item");
        arena.id_generator_function = arena.kind_id_of("generator_function");
        arena.id_generator_function_declaration =
            arena.kind_id_of("generator_function_declaration");
        arena.id_identifier = arena.kind_id_of("identifier");
        arena.id_impl_item = arena.kind_id_of("impl_item");
        arena.id_indexer_declaration = arena.kind_id_of("indexer_declaration");
        arena.id_init_declarator = arena.kind_id_of("init_declarator");
        arena.id_inner_attribute_item = arena.kind_id_of("inner_attribute_item");
        arena.id_interface_declaration = arena.kind_id_of("interface_declaration");
        arena.id_interface_type = arena.kind_id_of("interface_type");
        arena.id_internal_module = arena.kind_id_of("internal_module");
        arena.id_lexical_declaration = arena.kind_id_of("lexical_declaration");
        arena.id_line_comment = arena.kind_id_of("line_comment");
        arena.id_local_function_statement = arena.kind_id_of("local_function_statement");
        arena.id_macro_type_specifier = arena.kind_id_of("macro_type_specifier");
        arena.id_marker_annotation = arena.kind_id_of("marker_annotation");
        arena.id_method_declaration = arena.kind_id_of("method_declaration");
        arena.id_method_definition = arena.kind_id_of("method_definition");
        arena.id_method_elem = arena.kind_id_of("method_elem");
        arena.id_method_signature = arena.kind_id_of("method_signature");
        arena.id_method_spec = arena.kind_id_of("method_spec");
        arena.id_mod_item = arena.kind_id_of("mod_item");
        arena.id_modifier = arena.kind_id_of("modifier");
        arena.id_module = arena.kind_id_of("module");
        arena.id_namespace_declaration = arena.kind_id_of("namespace_declaration");
        arena.id_namespace_definition = arena.kind_id_of("namespace_definition");
        arena.id_object = arena.kind_id_of("object");
        arena.id_object_expression = arena.kind_id_of("object_expression");
        arena.id_operator_declaration = arena.kind_id_of("operator_declaration");
        arena.id_operator_name = arena.kind_id_of("operator_name");
        arena.id_pair = arena.kind_id_of("pair");
        arena.id_parenthesized_declarator = arena.kind_id_of("parenthesized_declarator");
        arena.id_pointer_declarator = arena.kind_id_of("pointer_declarator");
        arena.id_property_declaration = arena.kind_id_of("property_declaration");
        arena.id_property_identifier = arena.kind_id_of("property_identifier");
        arena.id_property_signature = arena.kind_id_of("property_signature");
        arena.id_public_field_definition = arena.kind_id_of("public_field_definition");
        arena.id_qualified_name = arena.kind_id_of("qualified_name");
        arena.id_raw_string_literal = arena.kind_id_of("raw_string_literal");
        arena.id_record_declaration = arena.kind_id_of("record_declaration");
        arena.id_reference_declarator = arena.kind_id_of("reference_declarator");
        arena.id_source_file = arena.kind_id_of("source_file");
        arena.id_statement_block = arena.kind_id_of("statement_block");
        arena.id_static_item = arena.kind_id_of("static_item");
        arena.id_string_literal = arena.kind_id_of("string_literal");
        arena.id_struct_declaration = arena.kind_id_of("struct_declaration");
        arena.id_struct_item = arena.kind_id_of("struct_item");
        arena.id_struct_specifier = arena.kind_id_of("struct_specifier");
        arena.id_struct_type = arena.kind_id_of("struct_type");
        arena.id_trait_item = arena.kind_id_of("trait_item");
        arena.id_type_alias = arena.kind_id_of("type_alias");
        arena.id_type_alias_declaration = arena.kind_id_of("type_alias_declaration");
        arena.id_type_declaration = arena.kind_id_of("type_declaration");
        arena.id_type_definition = arena.kind_id_of("type_definition");
        arena.id_type_identifier = arena.kind_id_of("type_identifier");
        arena.id_type_item = arena.kind_id_of("type_item");
        arena.id_type_spec = arena.kind_id_of("type_spec");
        arena.id_union_specifier = arena.kind_id_of("union_specifier");
        arena.id_variable_declaration = arena.kind_id_of("variable_declaration");
        arena.id_variable_declarator = arena.kind_id_of("variable_declarator");

        for (id, kind) in arena.kind_strs.iter().enumerate() {
            if kind == "identifier"
                || kind.ends_with("_identifier")
                || kind == "destructor_name"
                || kind == "operator_name"
            {
                arena.identifier_like_ids.insert(id as u16);
            }
        }
        profile.arena_collect = profile
            .arena_collect
            .saturating_add(collect_started.elapsed());
        let dp_started = Instant::now();
        arena.compute_dp();
        profile.arena_dp = profile.arena_dp.saturating_add(dp_started.elapsed());
        profile.arena_dp_calls = profile.arena_dp_calls.saturating_add(1);
        Ok(arena)
    }

    /// Reverse-preorder DP. `contains_function_value` keeps the exact
    /// legacy recursion: an arrow/function expression is true;
    /// call_expression/arguments are true iff any named child is true;
    /// every other kind is false regardless of descendants.
    /// `contains_function_declarator` / `contains_class_body` are
    /// descendant-or-self (matching `find_descendant_by_kind`).
    fn compute_dp(&mut self) {
        for idx in (0..self.nodes.len()).rev() {
            let kind = self.nodes[idx].kind;
            let mut flags = self.nodes[idx].flags & FLAG_HAS_ERROR;
            if kind == self.id_function_declarator {
                flags |= FLAG_HAS_FUNCTION_DECLARATOR;
            }
            if kind == self.id_class_body {
                flags |= FLAG_HAS_CLASS_BODY;
            }
            if kind == self.id_arrow_function || kind == self.id_function_expression {
                flags |= FLAG_CONTAINS_FUNCTION_VALUE;
            }
            let is_call_chain = kind == self.id_call_expression || kind == self.id_arguments;
            let mut subtree_end = idx as u32;
            let mut child = self.nodes[idx].first_child;
            while child != MAX_IDX {
                let child_node = &self.nodes[child as usize];
                flags |= child_node.flags
                    & (FLAG_HAS_FUNCTION_DECLARATOR | FLAG_HAS_CLASS_BODY | FLAG_HAS_ERROR);
                if is_call_chain && child_node.flags & FLAG_CONTAINS_FUNCTION_VALUE != 0 {
                    flags |= FLAG_CONTAINS_FUNCTION_VALUE;
                }
                subtree_end = subtree_end.max(child_node.subtree_end);
                child = child_node.next_sibling;
            }
            self.nodes[idx].flags = flags;
            self.nodes[idx].subtree_end = subtree_end;
        }
    }

    #[inline]
    pub(super) fn node(&self, idx: u32) -> &ArenaNode {
        &self.nodes[idx as usize]
    }

    #[inline]
    pub(super) fn kind_id(&self, idx: u32) -> u16 {
        self.nodes[idx as usize].kind
    }

    #[inline]
    pub(super) fn kind_is_id(&self, idx: u32, kind: u16) -> bool {
        self.kind_id(idx) == kind
    }

    #[inline]
    pub(super) fn kind_is_any(&self, idx: u32, kinds: &[u16]) -> bool {
        kinds.contains(&self.kind_id(idx))
    }

    #[inline]
    pub(super) fn is_identifier_like(&self, idx: u32) -> bool {
        self.identifier_like_ids.contains(&self.kind_id(idx))
    }

    #[inline]
    pub(super) fn parent(&self, idx: u32) -> Option<u32> {
        let parent = self.nodes[idx as usize].parent;
        (parent != MAX_IDX).then_some(parent)
    }

    #[inline]

    pub(super) fn first_named_child(&self, idx: u32) -> u32 {
        let mut child = self.nodes[idx as usize].first_child;
        while child != MAX_IDX && !self.nodes[child as usize].is_named {
            child = self.nodes[child as usize].next_sibling;
        }
        child
    }

    pub(super) fn next_named_sibling(&self, idx: u32) -> u32 {
        let mut sibling = self.nodes[idx as usize].next_sibling;
        while sibling != MAX_IDX && !self.nodes[sibling as usize].is_named {
            sibling = self.nodes[sibling as usize].next_sibling;
        }
        sibling
    }

    pub(super) fn prev_named_sibling(&self, idx: u32) -> u32 {
        let mut sibling = self.nodes[idx as usize].prev_sibling;
        while sibling != MAX_IDX && !self.nodes[sibling as usize].is_named {
            sibling = self.nodes[sibling as usize].prev_sibling;
        }
        sibling
    }

    pub(super) fn has_function_declarator(&self, idx: u32) -> bool {
        self.nodes[idx as usize].flags & FLAG_HAS_FUNCTION_DECLARATOR != 0
    }

    pub(super) fn has_class_body(&self, idx: u32) -> bool {
        self.nodes[idx as usize].flags & FLAG_HAS_CLASS_BODY != 0
    }

    pub(super) fn contains_function_value(&self, idx: u32) -> bool {
        self.nodes[idx as usize].flags & FLAG_CONTAINS_FUNCTION_VALUE != 0
    }

    pub(super) fn has_error(&self, idx: u32) -> bool {
        self.nodes[idx as usize].flags & FLAG_HAS_ERROR != 0
    }

    /// First direct child (sibling chain) carrying `field`.
    pub(super) fn by_field(&self, idx: u32, field: &str) -> Option<u32> {
        let field_id = self.field_id_of(field);
        if field_id == 0 {
            return None;
        }
        let mut child = self.nodes[idx as usize].first_child;
        while child != MAX_IDX {
            if self.nodes[child as usize].field_id == field_id {
                return Some(child);
            }
            child = self.nodes[child as usize].next_sibling;
        }
        None
    }

    pub(super) fn first_by_kinds(&self, idx: u32, kinds: &[u16]) -> Option<u32> {
        let mut child = self.nodes[idx as usize].first_child;
        while child != MAX_IDX {
            if kinds.contains(&self.kind_id(child)) {
                return Some(child);
            }
            child = self.nodes[child as usize].next_sibling;
        }
        None
    }

    pub(super) fn count_kind(&self, idx: u32, kind: u16) -> usize {
        let mut count = 0;
        let mut child = self.nodes[idx as usize].first_child;
        while child != MAX_IDX {
            if self.kind_is_id(child, kind) {
                count += 1;
            }
            child = self.nodes[child as usize].next_sibling;
        }
        count
    }

    /// Replicates the ChildScan field-declarator harvest for C# fields:
    /// variable_declarator direct children of variable_declaration
    /// direct children.
    pub(super) fn field_declarators(&self, idx: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut child = self.nodes[idx as usize].first_child;
        while child != MAX_IDX {
            if self.kind_is_id(child, self.id_variable_declaration) {
                let mut inner = self.nodes[child as usize].first_child;
                while inner != MAX_IDX {
                    if self.kind_is_id(inner, self.id_variable_declarator) {
                        out.push(inner);
                    }
                    inner = self.nodes[inner as usize].next_sibling;
                }
            }
            child = self.nodes[child as usize].next_sibling;
        }
        out
    }

    /// First descendant-or-self with `kind_id` in preorder, searching
    /// only the contiguous subtree index range `[idx, subtree_end]`.
    pub(super) fn first_in_subtree(&self, idx: u32, kind_id: u16) -> Option<u32> {
        let end = self.nodes[idx as usize].subtree_end;
        (idx..=end).find(|&candidate| self.nodes[candidate as usize].kind == kind_id)
    }

    pub(super) fn closest_ancestor(&self, mut idx: u32, kind: u16) -> Option<u32> {
        while let Some(parent) = self.parent(idx) {
            if self.kind_is_id(parent, kind) {
                return Some(parent);
            }
            idx = parent;
        }
        None
    }

    pub(super) fn text<'a>(&self, idx: u32, source: &'a [u8]) -> &'a str {
        let node = &self.nodes[idx as usize];
        std::str::from_utf8(&source[node.start_byte as usize..node.end_byte as usize])
            .unwrap_or_default()
    }

    pub(super) fn needs_scan(&self, idx: u32) -> bool {
        let kind = self.nodes[idx as usize].kind;
        self.entity_ids.contains(&kind) || self.scope_ids.contains(&kind)
    }
}

#[cfg(test)]
mod numeric_id_cache_tests {
    use super::cached_or_insert_id;

    #[test]
    fn cache_hit_does_not_evaluate_name_lookup() {
        let mut cache = vec![0, 7];
        let hit = cached_or_insert_id(&mut cache, 1, || panic!("cache hit evaluated lookup"));
        assert_eq!(hit, Some(7));
    }

    #[test]
    fn cache_miss_evaluates_and_stores_lookup() {
        let mut cache = Vec::new();
        let miss = cached_or_insert_id(&mut cache, 3, || Some(11));
        assert_eq!(miss, Some(11));
        assert_eq!(cache, vec![0, 0, 0, 11]);
    }

    #[test]
    fn absent_field_name_preserves_zero_fallback_without_caching() {
        let mut cache = Vec::new();
        assert_eq!(cached_or_insert_id(&mut cache, 3, || None), None);
        assert!(cache.is_empty());
    }
}

mod helpers;
pub(super) use helpers::*;
