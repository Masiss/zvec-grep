use crate::cfg::{CfgBuilder, LoopTargets};
use crate::events::*;
use crate::lexer::{LexOutput, Token, TokenKind};
use crate::sink::EventSink;
use crate::types::*;

mod control;
mod decl;
mod expr;
mod imports;
mod pattern;
mod types;

pub(crate) const MAX_DEPTH: u32 = 192;
const MAX_DIAGNOSTICS: usize = 256;

#[derive(Clone, Debug, Default)]
pub struct ParseOutput {
    pub diagnostics: Vec<DiagnosticFact>,
    pub diagnostic_count: u64,
    pub events_emitted: u64,
    pub tokens: u64,
    pub max_depth: u32,
    pub halted: bool,
}

pub struct Parser<'a, 's, S: EventSink> {
    pub(crate) source: &'a str,
    pub(crate) tokens: Vec<Token>,
    pub(crate) pos: usize,
    pub(crate) sink: &'s mut S,
    pub(crate) caps: Capabilities,
    pub(crate) outline_mode: bool,
    pub(crate) emit_structure: bool,
    pub(crate) diagnostics: Vec<DiagnosticFact>,
    pub(crate) diagnostic_count: u64,
    pub(crate) next_decl_id: u32,
    pub(crate) next_function_id: u32,
    pub(crate) decl_stack: Vec<u32>,
    pub(crate) cfg_stack: Vec<CfgBuilder>,
    pub(crate) depth: u32,
    pub(crate) max_depth: u32,
    pub(crate) halted: bool,
    pub(crate) steps: u64,
    pub(crate) max_steps: u64,
    pub(crate) events_emitted: u64,
}

impl<'a, 's, S: EventSink> Parser<'a, 's, S> {
    #[must_use]
    pub fn new(
        source: &'a str,
        lex: LexOutput,
        sink: &'s mut S,
        caps: Capabilities,
        outline_mode: bool,
        emit_structure: bool,
    ) -> Self {
        let max_steps = (source.len() as u64)
            .saturating_mul(16)
            .saturating_add(4096);
        Self {
            source,
            tokens: lex.tokens,
            pos: 0,
            sink,
            caps,
            outline_mode,
            emit_structure,
            diagnostics: lex.diagnostics,
            diagnostic_count: 0,
            next_decl_id: 1,
            next_function_id: 1,
            decl_stack: Vec::new(),
            cfg_stack: Vec::new(),
            depth: 0,
            max_depth: 0,
            halted: false,
            steps: 0,
            max_steps,
            events_emitted: 0,
        }
    }

    #[must_use]
    pub fn parse(mut self) -> ParseOutput {
        self.parse_module();
        let diagnostic_count = self.diagnostic_count.max(self.diagnostics.len() as u64);
        ParseOutput {
            diagnostics: self.diagnostics,
            diagnostic_count,
            events_emitted: self.events_emitted,
            tokens: self.tokens.len() as u64,
            max_depth: self.max_depth,
            halted: self.halted,
        }
    }

    pub(crate) fn step(&mut self) -> bool {
        self.steps = self.steps.saturating_add(1);
        if self.steps > self.max_steps {
            self.diag(DiagnosticKind::RecursionLimit, self.peek(0).span);
            self.halted = true;
            return false;
        }
        !self.halted
    }

    pub(crate) fn diag(&mut self, kind: DiagnosticKind, span: Span) {
        self.diagnostic_count = self.diagnostic_count.saturating_add(1);
        if self.diagnostics.len() < MAX_DIAGNOSTICS {
            self.diagnostics.push(DiagnosticFact { kind, span });
        }
    }

    pub(crate) fn enter_depth(&mut self) -> bool {
        if self.depth >= MAX_DEPTH {
            self.diag(DiagnosticKind::RecursionLimit, self.peek(0).span);
            self.halted = true;
            return false;
        }
        self.depth += 1;
        self.max_depth = self.max_depth.max(self.depth);
        true
    }

    pub(crate) fn leave_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    pub(crate) fn eof_token(&self) -> Token {
        let end = u32::try_from(self.source.len()).unwrap_or(u32::MAX);
        Token {
            kind: TokenKind::Eof,
            span: Span::new(end, end),
            line_break_before: false,
        }
    }

    pub(crate) fn peek(&self, offset: usize) -> Token {
        self.tokens
            .get(self.pos + offset)
            .copied()
            .unwrap_or_else(|| self.eof_token())
    }

    pub(crate) fn token_text(&self, token: Token) -> &'a str {
        token.text(self.source)
    }

    pub(crate) fn at_eof(&self) -> bool {
        self.peek(0).kind == TokenKind::Eof
    }

    pub(crate) fn at_punct(&self, text: &str) -> bool {
        let token = self.peek(0);
        token.kind == TokenKind::Punct && self.token_text(token) == text
    }

    pub(crate) fn at_punct_at(&self, offset: usize, text: &str) -> bool {
        let token = self.peek(offset);
        token.kind == TokenKind::Punct && self.token_text(token) == text
    }

    pub(crate) fn at_ident(&self, text: &str) -> bool {
        let token = self.peek(0);
        token.kind == TokenKind::Ident && self.token_text(token) == text
    }

    pub(crate) fn at_ident_at(&self, offset: usize, text: &str) -> bool {
        let token = self.peek(offset);
        token.kind == TokenKind::Ident && self.token_text(token) == text
    }

    pub(crate) fn bump(&mut self) -> Token {
        let token = self.peek(0);
        if token.kind != TokenKind::Eof && self.pos < self.tokens.len() {
            self.pos += 1;
        }
        token
    }

    pub(crate) fn eat_punct(&mut self, text: &str) -> bool {
        if self.at_punct(text) {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(crate) fn eat_ident(&mut self, text: &str) -> bool {
        if self.at_ident(text) {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(crate) fn expect_punct(&mut self, text: &str) -> bool {
        if self.eat_punct(text) {
            true
        } else {
            self.diag(DiagnosticKind::UnexpectedToken, self.peek(0).span);
            false
        }
    }

    pub(crate) fn emit(&mut self, event: Event) {
        self.sink.emit(event);
        self.events_emitted = self.events_emitted.saturating_add(1);
    }

    pub(crate) fn emit_structure(&mut self, kind: u16, span: Span) {
        if self.emit_structure {
            self.emit(Event::new(EV_STRUCT, kind, span.start, span.end));
        }
    }

    pub(crate) fn emit_scope_enter(
        &mut self,
        kind: ScopeKind,
        span: Span,
        function_id: Option<u32>,
    ) {
        if !self.caps.needs_identity() {
            return;
        }
        self.emit(
            Event::new(EV_SCOPE_ENTER, scope_kind_code(kind), span.start, span.end)
                .with_a(function_id.unwrap_or(0)),
        );
    }

    pub(crate) fn emit_scope_exit(&mut self) {
        if self.caps.needs_identity() {
            self.emit(Event::new(EV_SCOPE_EXIT, 0, 0, 0));
        }
    }

    pub(crate) fn emit_declaration(
        &mut self,
        kind: DeclarationKind,
        name: Span,
        span: Span,
        parent: Option<u32>,
    ) -> u32 {
        let id = self.next_decl_id;
        self.next_decl_id = self.next_decl_id.saturating_add(1);
        if self.outline_mode || self.caps.declarations || self.caps.bindings {
            self.emit(
                Event::new(EV_DECLARATION, decl_kind_code(kind), name.start, name.end)
                    .with_a(span.start)
                    .with_b(span.end)
                    .with_c(id)
                    .with_d(parent.unwrap_or(0)),
            );
        }
        id
    }

    pub(crate) fn emit_binding(
        &mut self,
        name: Span,
        kind: BindingKind,
        declaration_span: Span,
        declaration_id: Option<u32>,
        function_id: Option<u32>,
    ) {
        if self.outline_mode || !self.caps.needs_binding_events() {
            return;
        }
        self.emit(
            Event::new(EV_DECLARE, binding_kind_code(kind), name.start, name.end)
                .with_a(declaration_span.start)
                .with_b(declaration_span.end)
                .with_c(declaration_id.unwrap_or(0))
                .with_d(function_id.unwrap_or(0)),
        );
    }

    pub(crate) fn emit_reference(&mut self, span: Span, access: AccessKind) {
        if self.outline_mode || !self.caps.needs_reference_events() {
            return;
        }
        self.emit(Event::new(
            EV_REFERENCE,
            access_code(access),
            span.start,
            span.end,
        ));
    }

    pub(crate) fn emit_operation(
        &mut self,
        kind: OperationKind,
        target: Span,
        target_kind: TargetKind,
        root: Span,
        span: Span,
    ) {
        if self.outline_mode || !self.caps.operations {
            return;
        }
        let flags = operation_code(kind) | (target_code(target_kind) << 4);
        self.emit(
            Event::new(EV_OPERATION, flags, target.start, target.end)
                .with_a(span.start)
                .with_b(span.end)
                .with_c(root.start)
                .with_d(root.end),
        );
    }

    pub(crate) fn emit_member(&mut self, object: Span, property: Span, span: Span, optional: bool) {
        if self.outline_mode || !self.caps.members {
            return;
        }
        self.emit(
            Event::new(EV_MEMBER, u16::from(optional), property.start, property.end)
                .with_a(object.start)
                .with_b(object.end)
                .with_c(span.start)
                .with_d(span.end),
        );
    }

    pub(crate) fn emit_call(
        &mut self,
        callee: Span,
        callee_kind: CalleeKind,
        span: Span,
        arg_count: u32,
        is_new: bool,
    ) {
        if self.outline_mode || !self.caps.calls {
            return;
        }
        let flags = (callee_code(callee_kind) << 1) | u16::from(is_new);
        self.emit(
            Event::new(EV_CALL, flags, callee.start, callee.end)
                .with_a(span.start)
                .with_b(span.end)
                .with_c(arg_count),
        );
    }

    pub(crate) fn emit_expression(&mut self, kind: ExpressionKind, span: Span) {
        if !self.outline_mode && self.caps.expressions {
            self.emit(Event::new(
                EV_EXPRESSION,
                expression_code(kind),
                span.start,
                span.end,
            ));
        }
    }

    pub(crate) fn emit_import(
        &mut self,
        local: Span,
        imported: Span,
        module: Span,
        kind: ImportKind,
    ) {
        if self.outline_mode {
            return;
        }
        let kind_code = match kind {
            ImportKind::Default => 1,
            ImportKind::Named => 2,
            ImportKind::Namespace => 3,
        };
        self.emit(
            Event::new(EV_IMPORT, kind_code, local.start, local.end)
                .with_a(imported.start)
                .with_b(imported.end)
                .with_c(module.start)
                .with_d(module.end),
        );
    }

    pub(crate) fn emit_export(
        &mut self,
        exported: Option<Span>,
        local: Option<Span>,
        is_default: bool,
        span: Span,
    ) {
        if self.outline_mode || !self.caps.exports {
            return;
        }
        let exp = exported.unwrap_or(Span::new(0, 0));
        let loc = local.unwrap_or(Span::new(0, 0));
        self.emit(
            Event::new(EV_EXPORT, u16::from(is_default), exp.start, exp.end)
                .with_a(loc.start)
                .with_b(loc.end)
                .with_c(span.start)
                .with_d(span.end),
        );
    }

    pub(crate) fn emit_cfg_block(
        &mut self,
        function_id: u32,
        block_id: u32,
        kind: CfgBlockKind,
        span: Span,
    ) {
        if !self.outline_mode && self.caps.cfg {
            self.emit(
                Event::new(EV_CFG_BLOCK, 0, span.start, span.end)
                    .with_a(function_id)
                    .with_b(block_id)
                    .with_c(u32::from(cfg_block_code(kind))),
            );
        }
    }

    pub(crate) fn emit_cfg_edge(
        &mut self,
        function_id: u32,
        from: u32,
        to: u32,
        kind: CfgEdgeKind,
        span: Span,
    ) {
        if !self.outline_mode && self.caps.cfg {
            self.emit(
                Event::new(EV_CFG_EDGE, cfg_edge_code(kind), span.start, span.end)
                    .with_a(function_id)
                    .with_b(from)
                    .with_c(to),
            );
        }
    }

    pub(crate) fn start_cfg(&mut self, function_id: u32, start: u32) {
        if self.caps.cfg && !self.outline_mode {
            self.cfg_stack.push(CfgBuilder::new(function_id, start));
        }
    }

    pub(crate) fn finish_cfg(&mut self, function_id: u32, end_pos: u32) {
        if !self.caps.cfg || self.outline_mode {
            return;
        }
        let Some(cfg) = self.cfg_stack.pop() else {
            return;
        };
        let (blocks, edges) = cfg.finish(end_pos);
        for (block_id, kind, span) in blocks {
            self.emit_cfg_block(function_id, block_id, kind, span);
        }
        for (from, to, kind, span) in edges {
            self.emit_cfg_edge(function_id, from, to, kind, span);
        }
    }

    pub(crate) fn cfg_mut(&mut self) -> Option<&mut CfgBuilder> {
        if self.caps.cfg && !self.outline_mode {
            self.cfg_stack.last_mut()
        } else {
            None
        }
    }

    pub(crate) fn cfg_alloc(&mut self, kind: CfgBlockKind, pos: u32) -> Option<u32> {
        self.cfg_mut().map(|cfg| cfg.alloc(kind, pos))
    }

    pub(crate) fn cfg_edge_from_current(&mut self, to: u32, kind: CfgEdgeKind, pos: u32) {
        if let Some(cfg) = self.cfg_mut() {
            cfg.edge_from_current(to, kind, pos);
        }
    }

    pub(crate) fn cfg_edge_between(&mut self, from: u32, to: u32, kind: CfgEdgeKind, pos: u32) {
        if let Some(cfg) = self.cfg_mut() {
            cfg.edge_between(from, to, kind, pos);
        }
    }

    pub(crate) fn cfg_set_current(&mut self, block: Option<u32>) {
        if let Some(cfg) = self.cfg_mut() {
            cfg.set_current(block);
        }
    }

    pub(crate) fn cfg_current(&self) -> Option<u32> {
        if self.caps.cfg && !self.outline_mode {
            self.cfg_stack.last().and_then(CfgBuilder::current)
        } else {
            None
        }
    }

    pub(crate) fn cfg_finish_current(&mut self, kind: CfgEdgeKind, pos: u32) {
        if let Some(cfg) = self.cfg_mut() {
            cfg.finish_current(kind, pos);
        }
    }

    pub(crate) fn cfg_mark(&mut self, pos: u32) {
        if let Some(cfg) = self.cfg_mut() {
            cfg.mark(pos);
        }
    }

    pub(crate) fn cfg_push_loop(&mut self, targets: LoopTargets) {
        if let Some(cfg) = self.cfg_mut() {
            cfg.push_loop(targets);
        }
    }

    pub(crate) fn cfg_pop_loop(&mut self) {
        if let Some(cfg) = self.cfg_mut() {
            cfg.pop_loop();
        }
    }

    pub(crate) fn cfg_loop_targets(&self) -> Option<LoopTargets> {
        if self.caps.cfg && !self.outline_mode {
            self.cfg_stack.last().and_then(CfgBuilder::loop_targets)
        } else {
            None
        }
    }

    pub(crate) fn cfg_push_exception(&mut self, target: u32) {
        if let Some(cfg) = self.cfg_mut() {
            cfg.push_exception(target);
        }
    }

    pub(crate) fn cfg_pop_exception(&mut self) {
        if let Some(cfg) = self.cfg_mut() {
            cfg.pop_exception();
        }
    }

    pub(crate) fn cfg_exception_target(&self) -> Option<u32> {
        if self.caps.cfg && !self.outline_mode {
            self.cfg_stack.last().and_then(CfgBuilder::exception_target)
        } else {
            None
        }
    }

    pub(crate) fn begin_function(&mut self, start: u32) -> u32 {
        let id = self.next_function_id;
        self.next_function_id = self.next_function_id.saturating_add(1);
        self.start_cfg(id, start);
        id
    }

    pub(crate) fn current_decl_parent(&self) -> Option<u32> {
        self.decl_stack.last().copied()
    }

    pub(crate) fn push_decl_parent(&mut self, id: u32) {
        self.decl_stack.push(id);
    }

    pub(crate) fn pop_decl_parent(&mut self) {
        self.decl_stack.pop();
    }

    fn parse_module(&mut self) {
        let len = u32::try_from(self.source.len()).unwrap_or(u32::MAX);
        self.emit_structure(STRUCT_BLOCK, Span::new(0, len));
        self.emit_scope_enter(ScopeKind::Module, Span::new(0, len), None);
        while !self.halted && !self.at_eof() {
            let before = self.pos;
            self.parse_statement(true);
            if self.pos == before {
                self.bump();
            }
        }
        self.emit_scope_exit();
    }

    pub(crate) fn skip_semicolon(&mut self) {
        if self.at_punct(";") {
            self.bump();
        }
    }

    pub(crate) fn skip_group(&mut self, open: &str, close: &str) {
        if !self.at_punct(open) {
            return;
        }
        let mut depth = 0usize;
        while !self.halted && !self.at_eof() {
            if self.at_punct(open) {
                depth += 1;
            } else if self.at_punct(close) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    self.bump();
                    return;
                }
            }
            self.bump();
        }
        self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
    }

    pub(crate) fn find_matching_index(
        &self,
        open_idx: usize,
        open: &str,
        close: &str,
    ) -> Option<usize> {
        let mut depth = 0usize;
        let mut idx = open_idx;
        while idx < self.tokens.len() {
            let token = self.tokens[idx];
            if token.kind == TokenKind::Eof {
                return None;
            }
            if token.kind == TokenKind::Punct && self.token_text(token) == open {
                depth += 1;
            } else if token.kind == TokenKind::Punct && self.token_text(token) == close {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(idx);
                }
            }
            idx += 1;
        }
        None
    }

    pub(crate) fn skip_to_end_of_statement(&mut self) {
        let start = self.pos;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        while !self.halted && !self.at_eof() {
            let token = self.peek(0);
            let text = self.token_text(token);
            if paren == 0
                && bracket == 0
                && brace == 0
                && self.pos > start
                && token.line_break_before
                && self
                    .tokens
                    .get(self.pos.saturating_sub(1))
                    .is_some_and(|prev| self.token_ends_asi(*prev))
                && self.token_starts_asi(token)
            {
                return;
            }
            if token.kind == TokenKind::Punct {
                match text {
                    "(" => paren += 1,
                    ")" => paren = paren.saturating_sub(1),
                    "[" => bracket += 1,
                    "]" => bracket = bracket.saturating_sub(1),
                    "{" => brace += 1,
                    "}" => {
                        if brace == 0 {
                            return;
                        }
                        brace -= 1;
                    }
                    ";" if paren == 0 && bracket == 0 && brace == 0 => {
                        self.bump();
                        return;
                    }
                    _ => {}
                }
            }
            self.bump();
        }
    }

    fn token_ends_asi(&self, token: Token) -> bool {
        match token.kind {
            TokenKind::String | TokenKind::Number | TokenKind::Template | TokenKind::Regex => true,
            TokenKind::Punct => matches!(self.token_text(token), ")" | "]" | "}" | "++" | "--"),
            TokenKind::Ident => {
                code_frontend::grammar::is_deep_asi_continuation(self.token_text(token))
            }
            TokenKind::Eof => false,
        }
    }

    fn token_starts_asi(&self, token: Token) -> bool {
        match token.kind {
            TokenKind::String | TokenKind::Number => true,
            TokenKind::Punct => matches!(self.token_text(token), "@" | "#"),
            TokenKind::Ident => {
                code_frontend::grammar::is_deep_statement_starter(self.token_text(token))
            }
            TokenKind::Template | TokenKind::Regex | TokenKind::Eof => false,
        }
    }
}
