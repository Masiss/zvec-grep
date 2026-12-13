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

mod helpers;
pub(super) use helpers::*;
