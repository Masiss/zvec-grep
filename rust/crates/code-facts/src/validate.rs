use crate::types::*;
use std::collections::{HashMap, HashSet};

/// Validate structural invariants of a fact set against its source. Returns
/// up to 64 human-readable errors (empty means valid).
#[must_use]
pub fn validate_facts(source: &str, result: &AnalysisResult) -> Vec<String> {
    let mut errors = Vec::new();
    let len = source.len();
    let mut push = |msg: String| {
        if errors.len() < 64 {
            errors.push(msg);
        }
    };
    let facts = &result.facts;
    let caps = crate::events::Capabilities::for_profile(result.profile);
    for d in &result.diagnostics {
        if !d.span.is_valid(len) {
            push(format!("diagnostic span {}", d.span));
        }
    }
    for d in &facts.declarations {
        if !d.name.is_valid(len) || !d.span.is_valid(len) {
            push(format!("declaration span {} {}", d.name, d.span));
        }
    }
    let mut scope_ids = HashSet::new();
    for s in &facts.scopes {
        if !s.span.is_valid(len) || !scope_ids.insert(s.id) {
            push(format!("scope {} span/duplicate {}", s.id, s.span));
        }
    }
    for s in &facts.scopes {
        if let Some(parent) = s.parent
            && !scope_ids.contains(&parent)
        {
            push(format!("scope {} parent {} missing", s.id, parent));
        }
    }
    let mut binding_ids = HashSet::new();
    let declaration_ids: HashSet<u32> = facts.declarations.iter().map(|d| d.id).collect();
    for b in &facts.bindings {
        if !b.name.is_valid(len) || !b.declaration_span.is_valid(len) {
            push(format!("binding {} span", b.id));
        }
        if !scope_ids.contains(&b.scope_id) || !binding_ids.insert(b.id) {
            push(format!("binding {} scope {} / duplicate", b.id, b.scope_id));
        }
        if caps.declarations
            && let Some(id) = b.declaration_id
            && !declaration_ids.contains(&id)
        {
            push(format!("binding {} declaration {id} missing", b.id));
        }
    }
    for i in &facts.imports {
        if !binding_ids.contains(&i.binding_id)
            || !i.local.is_valid(len)
            || !i.imported.is_valid(len)
            || !i.module.is_valid(len)
        {
            push(format!("import {:?} {:?}", i.local, i.module));
        }
    }
    for e in &facts.exports {
        if !e.span.is_valid(len) {
            push(format!("export span {}", e.span));
        }
        if let Some(id) = e.binding_id
            && !binding_ids.contains(&id)
        {
            push(format!("export binding {id} missing"));
        }
    }
    let mut reference_candidates = 0usize;
    for r in &facts.references {
        if !r.name.is_valid(len) || !scope_ids.contains(&r.scope_id) {
            push(format!("reference span/scope {:?}", r.name));
        }
        match (r.resolution, r.binding_id) {
            (Resolution::Resolved, Some(id)) if binding_ids.contains(&id) => {}
            (Resolution::Unresolved, None) => {}
            _ => push(format!(
                "reference resolution mismatch {:?} {:?}",
                r.resolution, r.binding_id
            )),
        }
        if r.resolution == Resolution::Unresolved {
            reference_candidates += 1;
        }
    }
    let _ = reference_candidates;
    for m in &facts.members {
        if !m.object.is_valid(len) || !m.property.is_valid(len) || !m.span.is_valid(len) {
            push(format!("member spans {:?}", m.span));
        }
        if m.object.start > m.span.end || m.span.start > m.property.start {
            push(format!("member containment {:?}", m.span));
        }
    }
    for c in &facts.calls {
        if !c.callee.is_valid(len) || !c.span.is_valid(len) {
            push(format!("call span {:?}", c.span));
        }
        if let Some(id) = c.binding_id
            && !binding_ids.contains(&id)
        {
            push(format!("call binding {id} missing"));
        }
        if c.callee_kind == CalleeKind::Identifier && c.resolution == Resolution::Syntactic {
            push("identifier call marked syntactic".into());
        }
    }
    for o in &facts.operations {
        if !o.target.is_valid(len) || !o.root.is_valid(len) || !o.span.is_valid(len) {
            push(format!("operation spans {:?}", o.span));
        }
        match (o.resolution, o.binding_id) {
            (Resolution::Resolved, Some(id)) => {
                if caps.bindings && !binding_ids.contains(&id) {
                    push(format!("operation binding {id} missing"));
                }
            }
            (Resolution::Unresolved, None) | (Resolution::Syntactic, None) => {}
            _ => push(format!(
                "operation resolution mismatch {:?} {:?}",
                o.resolution, o.binding_id
            )),
        }
    }
    for e in &facts.expressions {
        if !e.span.is_valid(len) {
            push(format!("expression span {}", e.span));
        }
    }
    let mut blocks: HashMap<(u32, u32), CfgBlockKind> = HashMap::new();
    let mut functions = HashSet::new();
    for b in &facts.cfg_blocks {
        if !b.span.is_valid(len) || blocks.insert((b.function_id, b.block_id), b.kind).is_some() {
            push(format!(
                "cfg block {}:{} invalid/duplicate",
                b.function_id, b.block_id
            ));
        }
        functions.insert(b.function_id);
    }
    for fid in &functions {
        let entry = blocks
            .iter()
            .any(|((f, _), kind)| f == fid && *kind == CfgBlockKind::Entry);
        let exit = blocks
            .iter()
            .any(|((f, _), kind)| f == fid && *kind == CfgBlockKind::Exit);
        if !entry || !exit {
            push(format!("cfg function {fid} missing entry/exit"));
        }
    }
    for e in &facts.cfg_edges {
        let from_ok = blocks.contains_key(&(e.function_id, e.from));
        let to_ok = blocks.contains_key(&(e.function_id, e.to));
        if !e.span.is_valid(len) || !from_ok || !to_ok {
            push(format!(
                "cfg edge {}:{}->{} invalid",
                e.function_id, e.from, e.to
            ));
        }
    }
    errors
}

#[must_use]
pub fn is_valid(result: &AnalysisResult, source: &str) -> bool {
    validate_facts(source, result).is_empty()
}
