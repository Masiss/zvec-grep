use crate::events::*;
use crate::sink::EventSink;
use crate::types::*;
use std::collections::HashMap;

struct ScopeState<'a> {
    id: u32,
    bindings: HashMap<&'a str, u32>,
}

/// Event consumer that resolves lexical names and materializes facts.
pub struct Resolver<'a> {
    source: &'a str,
    caps: Capabilities,
    facts: Facts,
    scopes: Vec<ScopeState<'a>>,
    next_scope_id: u32,
    next_binding_id: u32,
}

impl<'a> Resolver<'a> {
    #[must_use]
    pub fn new(source: &'a str, caps: Capabilities) -> Self {
        Self {
            source,
            caps,
            facts: Facts::default(),
            scopes: Vec::new(),
            next_scope_id: 1,
            next_binding_id: 1,
        }
    }

    #[must_use]
    pub fn finish(self) -> Facts {
        self.facts
    }

    fn slice(&self, start: u32, end: u32) -> &'a str {
        self.source.get(start as usize..end as usize).unwrap_or("")
    }

    fn current_scope_id(&self) -> u32 {
        self.scopes.last().map_or(0, |scope| scope.id)
    }

    fn resolve_name(&self, name: &str) -> (Resolution, Option<u32>) {
        if name.is_empty() {
            return (Resolution::Unresolved, None);
        }
        for scope in self.scopes.iter().rev() {
            if let Some(id) = scope.bindings.get(name) {
                return (Resolution::Resolved, Some(*id));
            }
        }
        (Resolution::Unresolved, None)
    }

    fn bind_name(
        &mut self,
        name_span: Span,
        kind: BindingKind,
        declaration_id: Option<u32>,
        declaration_span: Span,
        function_id: Option<u32>,
    ) -> u32 {
        let id = self.next_binding_id;
        self.next_binding_id = self.next_binding_id.saturating_add(1);
        let name = self.slice(name_span.start, name_span.end);
        let scope_id = self.current_scope_id();
        if let Some(scope) = self.scopes.last_mut()
            && !name.is_empty()
        {
            scope.bindings.insert(name, id);
        }
        if self.caps.bindings {
            self.facts.bindings.push(BindingFact {
                id,
                name: name_span,
                kind,
                scope_id,
                declaration_id,
                declaration_span,
                function_id,
            });
        }
        id
    }

    pub fn consume(&mut self, event: Event) {
        match event.kind {
            EV_DECLARATION => {
                if !self.caps.declarations {
                    return;
                }
                self.facts.declarations.push(DeclarationFact {
                    id: event.c,
                    kind: decl_kind_from_code(event.flags),
                    name: event.span(),
                    span: Span::new(event.a, event.b),
                    parent: (event.d != 0).then_some(event.d),
                });
            }
            EV_SCOPE_ENTER => {
                let id = self.next_scope_id;
                self.next_scope_id = self.next_scope_id.saturating_add(1);
                let parent = self.scopes.last().map(|scope| scope.id);
                let kind = scope_kind_from_code(event.flags);
                let function_id = (event.a != 0).then_some(event.a);
                self.scopes.push(ScopeState {
                    id,
                    bindings: HashMap::new(),
                });
                if self.caps.scopes {
                    self.facts.scopes.push(ScopeFact {
                        id,
                        parent,
                        kind,
                        span: event.span(),
                        function_id,
                    });
                }
            }
            EV_SCOPE_EXIT => {
                self.scopes.pop();
            }
            EV_DECLARE => {
                let kind = binding_kind_from_code(event.flags);
                let decl_id = (event.c != 0).then_some(event.c);
                let function_id = (event.d != 0).then_some(event.d);
                self.bind_name(
                    event.span(),
                    kind,
                    decl_id,
                    Span::new(event.a, event.b),
                    function_id,
                );
            }
            EV_IMPORT => {
                let kind = import_kind_from_code(event.flags);
                let local = event.span();
                let local_text = self.slice(local.start, local.end);
                let binding_id = self.bind_name(local, BindingKind::Import, None, local, None);
                if self.caps.imports {
                    let _ = local_text;
                    self.facts.imports.push(ImportFact {
                        local,
                        imported: Span::new(event.a, event.b),
                        module: Span::new(event.c, event.d),
                        kind,
                        binding_id,
                    });
                }
            }
            EV_EXPORT => {
                if !self.caps.exports {
                    return;
                }
                let exported = (event.start < event.end).then_some(event.span());
                let local = (event.a < event.b).then_some(Span::new(event.a, event.b));
                let (resolution, binding_id) = match local {
                    Some(span) => {
                        let name = self.slice(span.start, span.end);
                        self.resolve_name(name)
                    }
                    None => (Resolution::Syntactic, None),
                };
                let _ = resolution;
                let is_default = event.flags & 1 != 0;
                let span = if event.c <= event.d {
                    Span::new(event.c, event.d)
                } else {
                    event.span()
                };
                self.facts.exports.push(ExportFact {
                    exported,
                    local,
                    is_default,
                    span,
                    binding_id,
                });
            }
            EV_REFERENCE => {
                let span = event.span();
                let name = self.slice(span.start, span.end);
                if name.is_empty() {
                    return;
                }
                let access = access_from_code(event.flags);
                let (resolution, binding_id) = self.resolve_name(name);
                let scope_id = self.current_scope_id();
                if self.caps.references {
                    self.facts.references.push(ReferenceFact {
                        name: span,
                        access,
                        scope_id,
                        resolution,
                        binding_id,
                    });
                }
                if self.caps.operations && access == AccessKind::Read {
                    self.facts.operations.push(OperationFact {
                        kind: OperationKind::Read,
                        target: span,
                        target_kind: TargetKind::Identifier,
                        root: span,
                        span,
                        resolution,
                        binding_id,
                    });
                }
            }
            EV_MEMBER => {
                if !self.caps.members {
                    return;
                }
                self.facts.members.push(MemberFact {
                    object: Span::new(event.a, event.b),
                    property: event.span(),
                    span: Span::new(event.c, event.d),
                    optional: event.flags & 1 != 0,
                });
            }
            EV_CALL => {
                if !self.caps.calls {
                    return;
                }
                let callee = event.span();
                let callee_kind = callee_from_code((event.flags >> 1) & 0x3);
                let is_new = event.flags & 1 != 0;
                let (resolution, binding_id) = if callee_kind == CalleeKind::Identifier {
                    let name = self.slice(callee.start, callee.end);
                    self.resolve_name(name)
                } else {
                    (Resolution::Syntactic, None)
                };
                self.facts.calls.push(CallFact {
                    callee,
                    callee_kind,
                    span: Span::new(event.a, event.b),
                    arg_count: event.c,
                    is_new,
                    resolution,
                    binding_id,
                });
            }
            EV_OPERATION => {
                if !self.caps.operations {
                    return;
                }
                let target = event.span();
                let root = Span::new(event.c, event.d);
                let root_text = self.slice(root.start, root.end);
                let (resolution, binding_id) = self.resolve_name(root_text);
                let kind = operation_from_code(event.flags & 0xF);
                let target_kind = target_from_code((event.flags >> 4) & 1);
                let span = if event.a <= event.b {
                    Span::new(event.a, event.b)
                } else {
                    target
                };
                self.facts.operations.push(OperationFact {
                    kind,
                    target,
                    target_kind,
                    root,
                    span,
                    resolution,
                    binding_id,
                });
            }
            EV_EXPRESSION => {
                if !self.caps.expressions {
                    return;
                }
                self.facts.expressions.push(ExpressionFact {
                    kind: expression_from_code(event.flags),
                    span: event.span(),
                });
            }
            EV_CFG_BLOCK => {
                if !self.caps.cfg {
                    return;
                }
                self.facts.cfg_blocks.push(CfgBlockFact {
                    function_id: event.a,
                    block_id: event.b,
                    kind: cfg_block_from_code(event.c as u16),
                    span: event.span(),
                });
            }
            EV_CFG_EDGE => {
                if !self.caps.cfg {
                    return;
                }
                self.facts.cfg_edges.push(CfgEdgeFact {
                    function_id: event.a,
                    from: event.b,
                    to: event.c,
                    kind: cfg_edge_from_code(event.flags),
                    span: event.span(),
                });
            }
            _ => {}
        }
    }
}

impl EventSink for Resolver<'_> {
    fn emit(&mut self, event: Event) {
        self.consume(event);
    }
}
