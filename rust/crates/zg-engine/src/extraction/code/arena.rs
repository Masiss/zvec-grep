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

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::domain::{Language, SymbolType};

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
    // order as the name-keyed maps, so outputs are identical.
    kind_id_map: HashMap<u16, u16>,
    field_strs: Vec<String>,
    field_map: HashMap<String, u16>,
    field_id_map: HashMap<u16, u16>,
    entity_ids: HashSet<u16>,
    scope_ids: HashSet<u16>,
    id_function_declarator: u16,
    id_class_body: u16,
    id_arrow_function: u16,
    id_function_expression: u16,
    id_call_expression: u16,
    id_arguments: u16,
}

impl Arena {
    fn intern_kind(&mut self, kind: &str) -> u16 {
        if let Some(&id) = self.kind_map.get(kind) {
            return id;
        }
        let id = self.kind_strs.len() as u16;
        self.kind_strs.push(kind.to_owned());
        self.kind_map.insert(kind.to_owned(), id);
        id
    }

    fn intern_field(&mut self, field: &str) -> u16 {
        if let Some(&id) = self.field_map.get(field) {
            return id;
        }
        let id = self.field_strs.len() as u16;
        self.field_strs.push(field.to_owned());
        self.field_map.insert(field.to_owned(), id);
        id
    }

    fn intern_kind_by_grammar_id(&mut self, grammar_id: u16, kind: &str) -> u16 {
        if let Some(&id) = self.kind_id_map.get(&grammar_id) {
            return id;
        }
        let id = self.intern_kind(kind);
        self.kind_id_map.insert(grammar_id, id);
        id
    }

    fn intern_field_by_grammar_id(&mut self, grammar_id: u16, field: &str) -> u16 {
        if let Some(&id) = self.field_id_map.get(&grammar_id) {
            return id;
        }
        let id = self.intern_field(field);
        self.field_id_map.insert(grammar_id, id);
        id
    }

    fn field_id_of(&self, field: &str) -> u16 {
        self.field_map.get(field).copied().unwrap_or(0)
    }

    pub(super) fn collect(root: Node<'_>, adapter: &LanguageAdapter) -> Result<Self, CollectError> {
        let mut arena = Self {
            nodes: Vec::new(),
            kind_strs: vec![String::new()],
            kind_map: HashMap::new(),
            kind_id_map: HashMap::new(),
            field_strs: vec![String::new()],
            field_map: HashMap::new(),
            field_id_map: HashMap::new(),
            entity_ids: HashSet::new(),
            scope_ids: HashSet::new(),
            id_function_declarator: 0,
            id_class_body: 0,
            id_arrow_function: 0,
            id_function_expression: 0,
            id_call_expression: 0,
            id_arguments: 0,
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
            let cursor_field = cursor.field_name();
            if node.is_named() || cursor_field.is_some() {
                let kind_id =
                    arena.intern_kind_by_grammar_id(node.kind_id(), node.kind());
                if kind_id == id_error {
                    return Err(CollectError::HasError);
                }
                let field_id = match (cursor.field_id(), cursor_field) {
                    (Some(grammar_field_id), Some(field)) => {
                        arena.intern_field_by_grammar_id(grammar_field_id.get(), field)
                    }
                    (_, Some(field)) => arena.intern_field(field),
                    (Some(_), None) => 0,
                    (None, None) => 0,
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

        arena.compute_dp();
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
                    & (FLAG_HAS_FUNCTION_DECLARATOR
                        | FLAG_HAS_CLASS_BODY
                        | FLAG_HAS_ERROR);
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
    pub(super) fn kind_str(&self, idx: u32) -> &str {
        &self.kind_strs[self.nodes[idx as usize].kind as usize]
    }

    #[inline]
    pub(super) fn kind_is(&self, idx: u32, kind: &str) -> bool {
        self.kind_str(idx) == kind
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

    pub(super) fn first_by_kinds(&self, idx: u32, kinds: &[&str]) -> Option<u32> {
        let mut child = self.nodes[idx as usize].first_child;
        while child != MAX_IDX {
            if kinds.contains(&self.kind_str(child)) {
                return Some(child);
            }
            child = self.nodes[child as usize].next_sibling;
        }
        None
    }

    pub(super) fn count_kind(&self, idx: u32, kind: &str) -> usize {
        let mut count = 0;
        let mut child = self.nodes[idx as usize].first_child;
        while child != MAX_IDX {
            if self.kind_is(child, kind) {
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
            if self.kind_is(child, "variable_declaration") {
                let mut inner = self.nodes[child as usize].first_child;
                while inner != MAX_IDX {
                    if self.kind_is(inner, "variable_declarator") {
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

    pub(super) fn closest_ancestor(&self, mut idx: u32, kind: &str) -> Option<u32> {
        while let Some(parent) = self.parent(idx) {
            if self.kind_is(parent, kind) {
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

fn is_c_function_type(kind: &str) -> bool {
    matches!(
        kind,
        "declaration" | "field_declaration" | "function_definition" | "macro_type_specifier"
    )
}

fn find_identifier_leaf(arena: &Arena, mut idx: u32) -> Option<u32> {
    for _ in 0..16 {
        let kind = arena.kind_str(idx);
        if kind == "identifier"
            || kind.ends_with("_identifier")
            || matches!(kind, "destructor_name" | "operator_name")
        {
            return Some(idx);
        }
        if matches!(
            kind,
            "array_declarator"
                | "function_declarator"
                | "init_declarator"
                | "parenthesized_declarator"
                | "pointer_declarator"
                | "reference_declarator"
        ) {
            idx = arena.by_field(idx, "declarator")?;
        } else {
            return None;
        }
    }
    None
}

fn extract_raw_c_function_name(
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    let declarator = arena
        .by_field(idx, "declarator")
        .or_else(|| arena.first_in_subtree(idx, arena.id_function_declarator));
    if let Some(name) = declarator.and_then(|item| find_identifier_leaf(arena, item)) {
        let name = arena.text(name, source);
        if is_simple_c_identifier(name) {
            return Some(name.to_owned());
        }
    }
    extract_c_function_name(
        declarator.map_or_else(
            || arena.text(idx, source),
            |item| arena.text(item, source),
        ),
    )
}

fn extract_c_family_name(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    if is_c_function_type(arena.kind_str(idx)) {
        return extract_raw_c_function_name(arena, idx, source)
            .map(|name| name.rsplit("::").next().unwrap_or(&name).to_owned());
    }
    if let Some(name) = arena.by_field(idx, "name") {
        return Some(
            arena
                .text(find_identifier_leaf(arena, name).unwrap_or(name), source)
                .to_owned(),
        );
    }
    if arena.kind_is(idx, "type_definition") {
        return arena
            .by_field(idx, "declarator")
            .and_then(|item| find_identifier_leaf(arena, item))
            .map(|name| arena.text(name, source).to_owned());
    }
    None
}

fn name_field(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    arena
        .by_field(idx, "name")
        .map(|child| arena.text(child, source).to_owned())
        .or_else(|| {
            arena
                .first_by_kinds(idx, &["identifier", "property_identifier", "type_identifier"])
                .map(|child| arena.text(child, source).to_owned())
        })
}

fn field_text(arena: &Arena, idx: u32, field: &str, source: &[u8]) -> Option<String> {
    arena
        .by_field(idx, field)
        .map(|child| arena.text(child, source).to_owned())
}

pub(super) fn has_function_value(arena: &Arena, idx: u32) -> bool {
    let value = arena
        .by_field(idx, "value")
        .or_else(|| arena.first_by_kinds(idx, &["arrow_function", "function_expression"]));
    value.is_some_and(|item| arena.contains_function_value(item))
}

fn exported_object_function_entities(arena: &Arena, idx: u32) -> Vec<u32> {
    if !arena.kind_is(idx, "variable_declarator")
        || arena.closest_ancestor(idx, "export_statement").is_none()
    {
        return Vec::new();
    }
    let Some(value) = arena.by_field(idx, "value") else {
        return Vec::new();
    };
    if !matches!(arena.kind_str(value), "object" | "object_expression") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut child = arena.first_named_child(value);
    while child != MAX_IDX {
        if (arena.kind_is(child, "pair") && has_function_value(arena, child))
            || arena.kind_is(child, "method_definition")
        {
            out.push(child);
        }
        child = arena.next_named_sibling(child);
    }
    out
}

pub(super) fn exported_object_entities(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
) -> Vec<u32> {
    let _ = adapter;
    exported_object_function_entities(arena, idx)
}

fn inner_python_definition(arena: &Arena, idx: u32) -> Option<u32> {
    if !arena.kind_is(idx, "decorated_definition") {
        return None;
    }
    arena.first_by_kinds(idx, &["function_definition", "class_definition"])
}

fn should_index_entity(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    has_function: bool,
    exported_nonempty: bool,
    in_exported_object: bool,
) -> bool {
    match adapter.language() {
        Language::C | Language::Cpp => {
            if matches!(arena.kind_str(idx), "declaration" | "field_declaration") {
                arena.has_function_declarator(idx)
            } else {
                true
            }
        }
        Language::JavaScript | Language::TypeScript => {
            should_index_javascript_typescript_entity(
                arena,
                idx,
                has_function,
                exported_nonempty,
                in_exported_object,
            )
        }
        Language::Java
            if matches!(
                arena.kind_str(idx),
                "field_declaration" | "constant_declaration"
            ) =>
        {
            arena.count_kind(idx, "variable_declarator") == 1 && !arena.has_class_body(idx)
        }
        _ => true,
    }
}

fn should_index_javascript_typescript_entity(
    arena: &Arena,
    idx: u32,
    has_function: bool,
    exported_nonempty: bool,
    in_exported_object: bool,
) -> bool {
    if arena.kind_is(idx, "method_definition")
        && arena
            .parent(idx)
            .is_some_and(|parent| matches!(arena.kind_str(parent), "object" | "object_expression"))
    {
        return false;
    }
    if arena.kind_is(idx, "pair") {
        return has_function && in_exported_object;
    }
    if !matches!(
        arena.kind_str(idx),
        "field_definition" | "public_field_definition" | "variable_declarator"
    ) {
        return true;
    }
    if arena.kind_is(idx, "variable_declarator") && exported_nonempty {
        return true;
    }
    if !has_function && arena.has_class_body(idx) {
        return false;
    }
    if arena.kind_is(idx, "variable_declarator") {
        return arena
            .by_field(idx, "name")
            .is_some_and(|name| arena.kind_is(name, "identifier"));
    }
    true
}

fn should_enter_scope(adapter: &LanguageAdapter, arena: &Arena, idx: u32) -> bool {
    match adapter.language() {
        Language::Go if arena.kind_is(idx, "type_spec") => arena
            .by_field(idx, "type")
            .is_some_and(|kind| matches!(arena.kind_str(kind), "interface_type" | "struct_type")),
        Language::Python if arena.kind_is(idx, "decorated_definition") => inner_python_definition(arena, idx)
            .is_some_and(|inner| arena.kind_is(inner, "class_definition")),
        _ => true,
    }
}

pub(super) fn is_scope(adapter: &LanguageAdapter, arena: &Arena, idx: u32) -> bool {
    arena.scope_ids.contains(&arena.node(idx).kind) && should_enter_scope(adapter, arena, idx)
}

pub(super) fn is_entity(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    has_function: bool,
    exported_nonempty: bool,
    in_exported_object: bool,
) -> bool {
    arena.entity_ids.contains(&arena.node(idx).kind)
        && should_index_entity(
            adapter,
            arena,
            idx,
            has_function,
            exported_nonempty,
            in_exported_object,
        )
}

pub(super) fn resolve_entities(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    exported: &[u32],
) -> Vec<u32> {
    if matches!(
        adapter.language(),
        Language::JavaScript | Language::TypeScript
    ) && arena.kind_is(idx, "variable_declarator")
        && !exported.is_empty()
    {
        return exported.to_vec();
    }
    if adapter.language() == Language::CSharp {
        if matches!(
            arena.kind_str(idx),
            "namespace_declaration" | "file_scoped_namespace_declaration"
        ) {
            return arena
                .by_field(idx, "name")
                .map_or_else(|| vec![idx], |name| vec![name]);
        }
        if matches!(
            arena.kind_str(idx),
            "field_declaration" | "event_field_declaration"
        ) {
            let declarators = arena.field_declarators(idx);
            if !declarators.is_empty() {
                return declarators;
            }
        }
    }
    vec![idx]
}

pub(super) fn enter_scope_node(adapter: &LanguageAdapter, arena: &Arena, idx: u32) -> u32 {
    match adapter.language() {
        Language::Go => arena.by_field(idx, "type").unwrap_or(idx),
        Language::Python if arena.kind_is(idx, "decorated_definition") => {
            inner_python_definition(arena, idx)
                .filter(|inner| arena.kind_is(*inner, "class_definition"))
                .unwrap_or(idx)
        }
        _ => idx,
    }
}

pub(super) fn entity_descent_node(adapter: &LanguageAdapter, arena: &Arena, idx: u32) -> u32 {
    match adapter.language() {
        Language::Python if arena.kind_is(idx, "decorated_definition") => {
            inner_python_definition(arena, idx).unwrap_or(idx)
        }
        _ => idx,
    }
}

pub(super) fn extract_name(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    match adapter.language() {
        Language::C | Language::Cpp => extract_c_family_name(arena, idx, source),
        Language::CSharp => extract_csharp_name(arena, idx, source),
        Language::Go => arena
            .by_field(idx, "name")
            .map(|child| arena.text(child, source).to_owned()),
        Language::Java
            if matches!(
                arena.kind_str(idx),
                "field_declaration" | "constant_declaration"
            ) =>
        {
            arena
                .by_field(idx, "declarator")
                .and_then(|declarator| field_text(arena, declarator, "name", source))
        }
        Language::Java => name_field(arena, idx, source),
        Language::JavaScript | Language::TypeScript => {
            if arena.kind_is(idx, "pair") {
                arena
                    .by_field(idx, "key")
                    .map(|child| arena.text(child, source).trim_matches(['\'', '"', '`']).to_owned())
            } else {
                name_field(arena, idx, source)
            }
        }
        Language::Python => {
            if arena.kind_is(idx, "decorated_definition") {
                inner_python_definition(arena, idx)
                    .and_then(|inner| field_text(arena, inner, "name", source))
            } else {
                arena
                    .by_field(idx, "name")
                    .map(|child| arena.text(child, source).to_owned())
            }
        }
        Language::Rust => {
            if arena.kind_is(idx, "impl_item") {
                arena
                    .by_field(idx, "type")
                    .map(|child| arena.text(child, source).to_owned())
            } else {
                arena
                    .by_field(idx, "name")
                    .map(|child| arena.text(child, source).to_owned())
            }
        }
    }
}

fn extract_csharp_name(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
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

pub(super) fn scope_suffix(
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

pub(super) fn classify(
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

fn classify_c_family(arena: &Arena, idx: u32) -> Option<SymbolType> {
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

fn classify_go(arena: &Arena, idx: u32) -> Option<SymbolType> {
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

fn classify_csharp(arena: &Arena, idx: u32) -> Option<SymbolType> {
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
fn classify_code_node(arena: &Arena, idx: u32) -> Option<SymbolType> {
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

pub(super) fn extract_signature(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    match adapter.language() {
        Language::CSharp => extract_csharp_signature(arena, idx, source),
        Language::JavaScript | Language::TypeScript => {
            extract_javascript_signature(arena, idx, source)
        }
        Language::Python => {
            let definition = inner_python_definition(arena, idx).unwrap_or(idx);
            if definition == idx {
                extract_generic_signature(arena, idx, source, true)
            } else {
                extract_generic_signature(arena, definition, source, false)
            }
        }
        _ => extract_generic_signature(arena, idx, source, true),
    }
}

fn extract_csharp_signature(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    if matches!(arena.kind_str(idx), "identifier" | "qualified_name")
        && arena.parent(idx).is_some_and(|parent| {
            matches!(
                arena.kind_str(parent),
                "namespace_declaration" | "file_scoped_namespace_declaration"
            )
        })
    {
        return Some(format!("namespace {}", arena.text(idx, source).trim()));
    }
    match arena.kind_str(idx) {
        "variable_declarator" => extract_csharp_field_signature(arena, idx, source),
        "enum_member_declaration" => arena
            .by_field(idx, "name")
            .map(|child| arena.text(child, source).to_owned()),
        _ => extract_generic_signature(arena, idx, source, true),
    }
}

fn extract_csharp_field_signature(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let name = field_text(arena, idx, "name", source)?;
    let declaration = arena.parent(idx)?;
    if !arena.kind_is(declaration, "variable_declaration") {
        return Some(name);
    }
    let type_name = field_text(arena, declaration, "type", source)?;
    let holder = arena.parent(declaration)?;
    let mut signature = String::new();
    if matches!(
        arena.kind_str(holder),
        "field_declaration" | "event_field_declaration"
    ) {
        let mut child = arena.first_named_child(holder);
        while child != MAX_IDX {
            if arena.kind_is(child, "modifier") {
                signature.push_str(arena.text(child, source).trim());
                signature.push(' ');
            }
            child = arena.next_named_sibling(child);
        }
        if arena.kind_is(holder, "event_field_declaration") {
            signature.push_str("event ");
        }
    }
    signature.push_str(type_name.trim());
    signature.push(' ');
    signature.push_str(&name);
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

fn extract_javascript_signature(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let mut signature = if let Some(value) = arena.by_field(idx, "value").filter(|value| {
        matches!(
            arena.kind_str(*value),
            "arrow_function" | "function_expression" | "generator_function"
        )
    }) {
        let prefix = extract_signature_prefix(arena, idx, source, arena.node(value).start_byte as usize);
        format!(
            "{} {}",
            prefix.trim(),
            extract_generic_signature(arena, value, source, false)?
        )
    } else {
        extract_generic_signature(arena, idx, source, true)?
    };
    let mut declaration = idx;
    if let Some(parent) = arena.parent(idx).filter(|parent| {
        arena.kind_is(idx, "variable_declarator")
            && matches!(
                arena.kind_str(*parent),
                "lexical_declaration" | "variable_declaration"
            )
    }) {
        // Legacy used `child_by_field_name("kind")` or the first child
        // (the unnamed keyword token). Over named nodes the fallback is
        // the leading alphabetic token at the parent's start byte.
        let keyword = match arena.by_field(parent, "kind") {
            Some(kind_idx) => arena.text(kind_idx, source).to_owned(),
            None => {
                let start = arena.node(parent).start_byte as usize;
                let end = source[start..]
                    .iter()
                    .position(|byte| !byte.is_ascii_alphabetic())
                    .map_or(source.len(), |offset| start + offset);
                if end == start {
                    return None;
                }
                std::str::from_utf8(&source[start..end]).ok()?.to_owned()
            }
        };
        signature = format!("{keyword} {signature}");
        declaration = parent;
    }
    while let Some(wrapper) = arena.parent(declaration).filter(|parent| {
        matches!(
            arena.kind_str(*parent),
            "ambient_declaration" | "export_statement"
        )
    }) {
        let prefix = extract_signature_prefix(
            arena,
            wrapper,
            source,
            arena.node(declaration).start_byte as usize,
        );
        signature = format!("{} {signature}", prefix.trim());
        declaration = wrapper;
    }
    Some(signature)
}

fn extract_generic_signature(
    arena: &Arena,
    idx: u32,
    source: &[u8],
    has_scan: bool,
) -> Option<String> {
    let known_body = has_scan.then(|| {
        arena
            .by_field(idx, "body")
            .or_else(|| arena.first_by_kinds(idx, SIGNATURE_BODY_KINDS))
    });
    let known_body = known_body.flatten();
    let mut raw = String::new();
    append_signature(
        arena,
        idx,
        source,
        arena.node(idx).end_byte as usize,
        false,
        &mut raw,
        known_body,
    );
    let signature = raw.trim().trim_end_matches(['{', ';']).trim();
    (!signature.is_empty()).then(|| signature.to_owned())
}

fn extract_signature_prefix(
    arena: &Arena,
    idx: u32,
    source: &[u8],
    end_byte: usize,
) -> String {
    let mut prefix = String::new();
    append_signature(arena, idx, source, end_byte, false, &mut prefix, None);
    prefix
}

// Empty nested bodies preserve declaration suffixes, such as a C typedef's alias.
fn append_signature(
    arena: &Arena,
    idx: u32,
    source: &[u8],
    end_byte: usize,
    nested: bool,
    out: &mut String,
    known_body: Option<u32>,
) {
    if matches!(
        arena.kind_str(idx),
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
        out.push(' ');
        return;
    }
    let body = known_body.or_else(|| {
        arena
            .by_field(idx, "body")
            .or_else(|| arena.first_by_kinds(idx, SIGNATURE_BODY_KINDS))
    });
    let body = body.or_else(|| {
        matches!(
            arena.kind_str(idx),
            "property_declaration" | "indexer_declaration"
        )
        .then(|| arena.by_field(idx, "value"))
        .flatten()
    });
    let mut offset = arena.node(idx).start_byte as usize;
    let mut child = arena.first_named_child(idx);
    while child != MAX_IDX {
        let child_start = arena.node(child).start_byte as usize;
        let child_end = arena.node(child).end_byte as usize;
        if child_start >= end_byte {
            break;
        }
        out.push_str(
            std::str::from_utf8(&source[offset..child_start]).unwrap_or_default(),
        );
        if Some(child) == body {
            if !nested {
                return;
            }
            out.push_str("{}");
        } else if matches!(arena.kind_str(child), "object" | "object_expression")
            && matches!(
                arena.kind_str(idx),
                "field_definition" | "public_field_definition" | "variable_declarator"
            )
            && arena.by_field(idx, "value") == Some(child)
        {
            out.push_str("{}");
        } else {
            append_signature(arena, child, source, child_end, true, out, None);
        }
        offset = child_end;
        child = arena.next_named_sibling(child);
    }
    out.push_str(std::str::from_utf8(&source[offset..end_byte]).unwrap_or_default());
}

pub(super) fn preceding_doc(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    source: &[u8],
) -> Option<String> {
    if adapter.language() == Language::CSharp {
        extract_preceding_csharp_doc(arena, idx, source)
    } else {
        extract_preceding_doc(arena, idx, source)
    }
}

fn is_comment_kind(kind: &str) -> bool {
    matches!(
        kind,
        "comment" | "line_comment" | "block_comment" | "documentation_comment"
    )
}

fn extract_preceding_csharp_doc(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let mut comments = Vec::new();
    let mut sibling = arena.prev_named_sibling(idx);
    while sibling != MAX_IDX {
        if !is_comment_kind(arena.kind_str(sibling)) {
            break;
        }
        let raw = arena.text(sibling, source).trim_start();
        if !(raw.starts_with("///") || raw.starts_with("/**")) {
            break;
        }
        comments.push(clean_comment_text(arena.text(sibling, source)));
        sibling = arena.prev_named_sibling(sibling);
    }
    comments.reverse();
    let doc = comments.join("\n").trim().to_owned();
    (!doc.is_empty()).then_some(doc)
}

fn extract_preceding_doc(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let mut comments = Vec::new();
    let mut sibling = arena.prev_named_sibling(idx);
    while sibling != MAX_IDX {
        let file_level = arena
            .parent(sibling)
            .is_some_and(|parent| arena.kind_is(parent, "source_file"));
        if arena.kind_is(sibling, "attribute_item")
            || (file_level && arena.kind_is(sibling, "inner_attribute_item"))
        {
            if let Some(doc) = extract_rust_doc_attribute(arena, sibling, source) {
                comments.push(doc);
            }
            sibling = arena.prev_named_sibling(sibling);
            continue;
        }
        if !is_comment_kind(arena.kind_str(sibling))
            || (!file_level && arena.by_field(sibling, "inner").is_some())
        {
            break;
        }
        comments.push(clean_comment_text(arena.text(sibling, source)));
        sibling = arena.prev_named_sibling(sibling);
    }
    comments.reverse();
    let doc = comments.join("\n").trim().to_owned();
    (!doc.is_empty()).then_some(doc)
}

fn extract_rust_inner_doc(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let body = arena.by_field(idx, "body")?;
    let mut comments = Vec::new();
    let mut child = arena.first_named_child(body);
    while child != MAX_IDX {
        if arena.kind_is(child, "inner_attribute_item") {
            if let Some(doc) = extract_rust_doc_attribute(arena, child, source) {
                comments.push(doc);
            }
        } else if is_comment_kind(arena.kind_str(child)) {
            if arena.by_field(child, "inner").is_some() {
                comments.push(clean_comment_text(arena.text(child, source)));
            }
        } else {
            break;
        }
        child = arena.next_named_sibling(child);
    }
    let doc = comments.join("\n").trim().to_owned();
    (!doc.is_empty()).then_some(doc)
}

fn extract_rust_doc_attribute(arena: &Arena, idx: u32, source: &[u8]) -> Option<String> {
    let attribute = {
        let mut child = arena.first_named_child(idx);
        let mut found = None;
        while child != MAX_IDX {
            if arena.kind_is(child, "attribute") {
                found = Some(child);
                break;
            }
            child = arena.node(child).next_sibling;
        }
        found?
    };
    let name = {
        let mut child = arena.first_named_child(attribute);
        let mut found = None;
        while child != MAX_IDX {
            if !is_comment_kind(arena.kind_str(child)) {
                found = Some(child);
                break;
            }
            child = arena.node(child).next_sibling;
        }
        found?
    };
    if !arena.kind_is(name, "identifier") || arena.text(name, source) != "doc" {
        return None;
    }
    let value = arena.by_field(attribute, "value")?;
    let literal = if arena.has_error(attribute) && arena.kind_is(value, "string_literal") {
        // Legacy found the unnamed "=" child; over named nodes the "="
        // byte between the name and the value is located in the source.
        let range_start = arena.node(name).end_byte as usize;
        let range_end = arena.node(value).start_byte as usize;
        let assignment_end = source[range_start..range_end]
            .iter()
            .position(|byte| *byte == b'=')?;
        let assignment_end = range_start + assignment_end + 1;
        std::str::from_utf8(&source[assignment_end..arena.node(attribute).end_byte as usize])
            .ok()?
            .trim()
            .to_owned()
    } else {
        arena.text(value, source).to_owned()
    };
    match arena.kind_str(value) {
        "raw_string_literal" => {
            let (hashes, rest) = literal.strip_prefix('r')?.split_once('"')?;
            if !hashes.chars().all(|ch| ch == '#') {
                return None;
            }
            rest.strip_suffix(&format!("\"{hashes}")).map(str::to_owned)
        }
        "string_literal" => decode_rust_string(&literal),
        _ => None,
    }
}

pub(super) fn extract_doc_ctx(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
    source: &[u8],
    doc_stack: Option<&[Option<Option<String>>]>,
) -> Option<String> {
    let mut documentation = preceding_doc(adapter, arena, idx, source);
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
            let mut declaration = idx;
            while let Some(parent) = arena
                .parent(declaration)
                .filter(|parent| adapter_is_doc_wrapper(adapter, arena, *parent))
            {
                if let Some(outer) = preceding_doc(adapter, arena, parent, source) {
                    documentation = Some(match documentation {
                        Some(inner) => format!("{outer}\n{inner}"),
                        None => outer,
                    });
                }
                declaration = parent;
            }
        }
    }
    if adapter.language() == Language::Rust {
        let inner = extract_rust_inner_doc(arena, idx, source);
        documentation = match (documentation, inner) {
            (Some(outer), Some(inner)) => Some(format!("{outer}\n{inner}")),
            (outer, inner) => outer.or(inner),
        };
    }
    documentation
}

pub(super) fn adapter_is_doc_wrapper(
    adapter: &LanguageAdapter,
    arena: &Arena,
    idx: u32,
) -> bool {
    let kind = arena.kind_str(idx);
    match adapter.language() {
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
