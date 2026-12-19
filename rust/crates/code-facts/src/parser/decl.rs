use crate::events::*;
use crate::lexer::TokenKind;
use crate::sink::EventSink;
use crate::types::*;

use super::Parser;

impl<'a, 's, S: EventSink> Parser<'a, 's, S> {
    pub(crate) fn parse_statement(&mut self, decl_ctx: bool) {
        if self.halted || self.at_eof() {
            return;
        }
        if !self.enter_depth() || !self.step() {
            if self.depth > 0 {
                self.leave_depth();
            }
            return;
        }
        let start = self.peek(0).span.start;
        let before = self.pos;
        if self.at_punct("@") {
            self.skip_decorators();
        }
        if self.outline_mode {
            self.parse_outline_statement(decl_ctx);
        } else {
            self.parse_statement_full(decl_ctx);
        }
        if self.pos == before && !self.halted && !self.at_eof() {
            self.bump();
        }
        let after = self.previous_end();
        let span = Span::new(start, after.max(start));
        self.emit_structure(STRUCT_STATEMENT, span);
        self.cfg_mark(span.end);
        self.leave_depth();
    }

    pub(crate) fn skip_decorators(&mut self) {
        while self.at_punct("@") {
            if self.outline_mode {
                self.bump();
                if self.peek(0).kind == TokenKind::Ident {
                    self.bump();
                }
                while self.eat_punct(".") {
                    if self.peek(0).kind == TokenKind::Ident {
                        self.bump();
                    }
                }
                if self.at_punct("(") {
                    self.skip_group("(", ")");
                }
            } else {
                self.bump();
                let _ = self.parse_expression();
            }
        }
    }

    pub(crate) fn previous_end(&self) -> u32 {
        if self.pos == 0 {
            return 0;
        }
        self.tokens
            .get(self.pos - 1)
            .map_or(0, |token| token.span.end)
    }

    fn parse_statement_full(&mut self, decl_ctx: bool) {
        if self.at_punct(";") {
            self.bump();
            return;
        }
        if self.at_punct("{") {
            self.parse_block_statement(decl_ctx);
            return;
        }
        if self.at_ident("import") && !self.at_punct_at(1, "(") && !self.at_punct_at(1, ".") {
            self.parse_import_decl();
            return;
        }
        if self.at_ident("export") {
            self.parse_export_statement(decl_ctx);
            return;
        }
        if self.at_ident("async") && self.at_ident_at(1, "function") {
            let start_idx = self.pos;
            self.parse_function_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("function") {
            let start_idx = self.pos;
            self.parse_function_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("abstract") && self.at_ident_at(1, "class") {
            self.bump();
            let start_idx = self.pos;
            self.parse_class_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("class") {
            let start_idx = self.pos;
            self.parse_class_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("interface") && self.peek(1).kind == TokenKind::Ident {
            let start_idx = self.pos;
            self.parse_interface_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("type") && self.is_type_alias_start() {
            let start_idx = self.pos;
            self.parse_type_alias_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("enum") || (self.at_ident("const") && self.at_ident_at(1, "enum")) {
            let start_idx = self.pos;
            self.parse_enum_decl(decl_ctx, start_idx);
            return;
        }
        if (self.at_ident("namespace") && matches!(self.peek(1).kind, TokenKind::Ident))
            || (self.at_ident("module")
                && matches!(self.peek(1).kind, TokenKind::Ident | TokenKind::String))
        {
            let start_idx = self.pos;
            self.parse_namespace_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("declare") {
            self.bump();
            if self.at_ident("global") {
                self.bump();
                if self.at_punct("{") {
                    self.skip_group("{", "}");
                } else {
                    self.skip_semicolon();
                }
            } else {
                self.parse_statement_full(decl_ctx);
            }
            return;
        }
        if (self.at_ident("const") || self.at_ident("let") || self.at_ident("var"))
            && !(self.at_ident("const") && self.at_ident_at(1, "enum"))
        {
            self.parse_var_statement(decl_ctx, true);
            return;
        }
        if let Some(keyword) = self.control_keyword() {
            self.parse_control_statement(decl_ctx, keyword);
            return;
        }
        if self.at_ident("debugger") {
            self.bump();
            self.skip_semicolon();
            return;
        }
        let token = self.peek(0);
        if token.kind == TokenKind::Ident && self.at_punct_at(1, ":") {
            self.bump();
            self.bump();
            self.parse_statement(decl_ctx);
            return;
        }
        self.parse_expression_statement(decl_ctx);
    }

    fn is_type_alias_start(&self) -> bool {
        let name = self.peek(1);
        if name.kind != TokenKind::Ident {
            return false;
        }
        let next = self.peek(2);
        next.kind == TokenKind::Punct && matches!(self.token_text(next), "=" | "<")
    }

    fn control_keyword(&self) -> Option<&'static str> {
        let token = self.peek(0);
        if token.kind != TokenKind::Ident {
            return None;
        }
        let text = self.token_text(token);
        match text {
            "if" => Some("if"),
            "while" => Some("while"),
            "do" => Some("do"),
            "for" => Some("for"),
            "try" => Some("try"),
            "switch" => Some("switch"),
            "return" => Some("return"),
            "throw" => Some("throw"),
            "break" => Some("break"),
            "continue" => Some("continue"),
            _ => None,
        }
    }

    fn parse_outline_statement(&mut self, decl_ctx: bool) {
        if self.at_punct(";") {
            self.bump();
            return;
        }
        if self.at_punct("{") {
            self.skip_group("{", "}");
            return;
        }
        if self.at_ident("import") && !self.at_punct_at(1, "(") && !self.at_punct_at(1, ".") {
            self.skip_to_end_of_statement();
            return;
        }
        if self.at_ident("export") {
            self.parse_export_statement(decl_ctx);
            return;
        }
        if self.at_ident("declare") {
            self.bump();
            if self.at_ident("global") {
                self.bump();
                if self.at_punct("{") {
                    self.skip_group("{", "}");
                } else {
                    self.skip_semicolon();
                }
            } else {
                self.parse_outline_statement(decl_ctx);
            }
            return;
        }
        if self.at_ident("async") && self.at_ident_at(1, "function") {
            let start_idx = self.pos;
            self.parse_function_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("function") {
            let start_idx = self.pos;
            self.parse_function_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("abstract") && self.at_ident_at(1, "class") {
            self.bump();
            let start_idx = self.pos;
            self.parse_class_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("class") {
            let start_idx = self.pos;
            self.parse_class_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("interface") && self.peek(1).kind == TokenKind::Ident {
            let start_idx = self.pos;
            self.parse_interface_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("type") && self.is_type_alias_start() {
            let start_idx = self.pos;
            self.parse_type_alias_decl(decl_ctx, start_idx);
            return;
        }
        if self.at_ident("enum") || (self.at_ident("const") && self.at_ident_at(1, "enum")) {
            let start_idx = self.pos;
            self.parse_enum_decl(decl_ctx, start_idx);
            return;
        }
        if (self.at_ident("namespace") && matches!(self.peek(1).kind, TokenKind::Ident))
            || (self.at_ident("module")
                && matches!(self.peek(1).kind, TokenKind::Ident | TokenKind::String))
        {
            let start_idx = self.pos;
            self.parse_namespace_decl(decl_ctx, start_idx);
            return;
        }
        if (self.at_ident("const") || self.at_ident("let") || self.at_ident("var"))
            && !(self.at_ident("const") && self.at_ident_at(1, "enum"))
        {
            self.parse_var_statement(decl_ctx, true);
            return;
        }
        self.skip_to_end_of_statement();
    }

    pub(crate) fn parse_block_statement(&mut self, _decl_ctx: bool) {
        let open_idx = self.pos;
        let close_idx = self.find_matching_index(open_idx, "{", "}");
        let start = self.peek(0).span.start;
        let end = close_idx.and_then(|idx| self.tokens.get(idx)).map_or_else(
            || u32::try_from(self.source.len()).unwrap_or(u32::MAX),
            |t| t.span.end,
        );
        let span = Span::new(start, end);
        self.emit_structure(STRUCT_BLOCK, span);
        self.emit_scope_enter(ScopeKind::Block, span, None);
        self.bump();
        while !self.halted && !self.at_eof() && !self.at_punct("}") {
            let before = self.pos;
            self.parse_statement(false);
            if self.pos == before {
                self.bump();
            }
        }
        if self.at_punct("}") {
            self.bump();
        } else {
            self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
        }
        self.emit_scope_exit();
    }

    /// Find the body brace/semicolon span of a declaration using token-level
    /// lookahead shared by outline and full modes.
    pub(crate) fn scan_declaration_body(
        &self,
        start_idx: usize,
    ) -> (Span, Option<usize>, Option<usize>) {
        let start = self
            .tokens
            .get(start_idx)
            .map_or(0, |token| token.span.start);
        let mut idx = start_idx;
        let mut angle = 0i32;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        while idx < self.tokens.len() {
            let token = self.tokens[idx];
            if token.kind == TokenKind::Eof {
                break;
            }
            let text = self.token_text(token);
            if token.kind == TokenKind::Punct {
                match text {
                    "(" => paren += 1,
                    ")" => paren = paren.saturating_sub(1),
                    "[" => bracket += 1,
                    "]" => bracket = bracket.saturating_sub(1),
                    "<" => angle += 1,
                    ">" => angle = (angle - 1).max(0),
                    ">>" => angle = (angle - 2).max(0),
                    ">>>" => angle = (angle - 3).max(0),
                    "{" if paren == 0 && bracket == 0 && angle == 0 => {
                        let close = self.find_matching_index(idx, "{", "}");
                        let prev_is_type = idx > start_idx
                            && self
                                .tokens
                                .get(idx - 1)
                                .is_some_and(|prev| match prev.kind {
                                    TokenKind::Punct => {
                                        matches!(self.token_text(*prev), ":" | "|" | "&" | "=>")
                                    }
                                    TokenKind::Ident => matches!(
                                        self.token_text(*prev),
                                        "readonly"
                                            | "keyof"
                                            | "typeof"
                                            | "infer"
                                            | "unique"
                                            | "new"
                                            | "abstract"
                                            | "asserts"
                                            | "extends"
                                            | "is"
                                    ),
                                    _ => false,
                                });
                        if prev_is_type && let Some(close_idx) = close {
                            idx = close_idx + 1;
                            continue;
                        }
                        let end = close
                            .and_then(|close_idx| self.tokens.get(close_idx))
                            .map_or_else(
                                || u32::try_from(self.source.len()).unwrap_or(u32::MAX),
                                |token| token.span.end,
                            );
                        return (Span::new(start, end), Some(idx), close);
                    }
                    ";" if paren == 0 && bracket == 0 && angle == 0 => {
                        return (Span::new(start, token.span.end), None, Some(idx));
                    }
                    _ => {}
                }
            }
            idx += 1;
        }
        let end = self.tokens.last().map_or(start, |token| token.span.end);
        (Span::new(start, end), None, None)
    }

    pub(crate) fn scan_type_alias_span(&self, start_idx: usize) -> (Span, usize) {
        let start = self.tokens.get(start_idx).map_or(0, |t| t.span.start);
        let mut idx = start_idx;
        let mut angle = 0i32;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        let mut end = start;
        while idx < self.tokens.len() {
            let token = self.tokens[idx];
            if token.kind == TokenKind::Eof {
                return (Span::new(start, end.max(start)), idx);
            }
            let text = self.token_text(token);
            if idx > start_idx
                && token.line_break_before
                && angle == 0
                && paren == 0
                && bracket == 0
                && brace == 0
            {
                let prev = self.tokens[idx - 1];
                if !is_line_continuation(self.token_text(prev), text) {
                    return (Span::new(start, end.max(start)), idx);
                }
            }
            if token.kind == TokenKind::Punct {
                match text {
                    ";" if angle == 0 && paren == 0 && bracket == 0 && brace == 0 => {
                        return (Span::new(start, token.span.end), idx + 1);
                    }
                    "(" => paren += 1,
                    ")" => paren = paren.saturating_sub(1),
                    "[" => bracket += 1,
                    "]" => bracket = bracket.saturating_sub(1),
                    "{" => brace += 1,
                    "}" => brace = brace.saturating_sub(1),
                    "<" => angle += 1,
                    ">" => angle = (angle - 1).max(0),
                    ">>" => angle = (angle - 2).max(0),
                    ">>>" => angle = (angle - 3).max(0),
                    _ => {}
                }
            }
            end = token.span.end;
            idx += 1;
        }
        (Span::new(start, end.max(start)), idx)
    }

    pub(crate) fn scan_statement_span_and_end(&self, start_idx: usize) -> (Span, usize) {
        let start = self.tokens.get(start_idx).map_or(0, |t| t.span.start);
        let mut idx = start_idx;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        let mut end = start;
        while idx < self.tokens.len() {
            let token = self.tokens[idx];
            if token.kind == TokenKind::Eof {
                return (Span::new(start, end.max(start)), idx);
            }
            let text = self.token_text(token);
            if idx > start_idx
                && token.line_break_before
                && paren == 0
                && bracket == 0
                && brace == 0
            {
                let prev = self.tokens[idx - 1];
                if !is_line_continuation(self.token_text(prev), text) {
                    return (Span::new(start, end.max(start)), idx);
                }
            }
            if token.kind == TokenKind::Punct {
                match text {
                    ";" if paren == 0 && bracket == 0 && brace == 0 => {
                        return (Span::new(start, token.span.end), idx + 1);
                    }
                    "(" => paren += 1,
                    ")" => paren = paren.saturating_sub(1),
                    "[" => bracket += 1,
                    "]" => bracket = bracket.saturating_sub(1),
                    "{" => brace += 1,
                    "}" => {
                        if brace == 0 {
                            return (Span::new(start, end.max(start)), idx);
                        }
                        brace -= 1;
                    }
                    _ => {}
                }
            }
            end = token.span.end;
            idx += 1;
        }
        (Span::new(start, end.max(start)), idx)
    }

    pub(crate) fn skip_tokens_until_index(&mut self, target_idx: usize) {
        while !self.halted && self.pos < target_idx && !self.at_eof() {
            self.bump();
        }
    }

    pub(crate) fn parse_function_decl(&mut self, decl_ctx: bool, start_idx: usize) -> Option<Span> {
        let (decl_span, body_idx, close_idx) = self.scan_declaration_body(start_idx);
        self.pos = start_idx;
        self.eat_ident("async");
        if !self.eat_ident("function") {
            self.skip_statement_from(start_idx);
            return None;
        }
        self.eat_punct("*");
        let name_span = if self.peek(0).kind == TokenKind::Ident && !self.at_ident("extends") {
            Some(self.bump().span)
        } else {
            None
        };
        if self.outline_mode {
            if let Some(name) = name_span
                && decl_ctx
            {
                let parent = self.current_decl_parent();
                self.emit_declaration(DeclarationKind::Function, name, decl_span, parent);
            }
            self.skip_statement_from(start_idx);
            return name_span;
        }
        let function_id = self.begin_function(decl_span.start);
        let decl_id = if decl_ctx {
            name_span.map(|name| {
                let parent = self.current_decl_parent();
                self.emit_declaration(DeclarationKind::Function, name, decl_span, parent)
            })
        } else {
            None
        };
        if let Some(name) = name_span {
            self.emit_binding(
                name,
                BindingKind::Function,
                decl_span,
                decl_id,
                Some(function_id),
            );
        }
        self.emit_structure(STRUCT_FUNCTION, decl_span);
        self.emit_scope_enter(ScopeKind::Function, decl_span, Some(function_id));
        if self.at_punct("<") {
            self.skip_angle_generics();
        }
        if self.at_punct("(") {
            self.parse_parameters(Some(function_id));
        }
        if self.at_punct(":") {
            if let Some(body) = body_idx {
                self.skip_tokens_until_index(body);
            } else if let Some(semi) = close_idx {
                self.skip_tokens_until_index(semi);
            }
        }
        if let Some(body) = body_idx {
            if self.pos < body {
                self.skip_tokens_until_index(body);
            }
            self.parse_function_body(function_id, body, close_idx, decl_span.end);
        } else {
            if let Some(semi) = close_idx {
                self.skip_tokens_until_index(semi + 1);
            }
            self.finish_cfg(function_id, decl_span.end);
            self.cfg_mark(decl_span.end);
        }
        self.emit_scope_exit();
        name_span
    }

    pub(crate) fn parse_function_body(
        &mut self,
        function_id: u32,
        body_idx: usize,
        close_idx: Option<usize>,
        end_pos: u32,
    ) {
        if body_idx >= self.tokens.len() {
            self.finish_cfg(function_id, end_pos);
            return;
        }
        let open_span = self.tokens[body_idx].span;
        let close_end = close_idx.and_then(|idx| self.tokens.get(idx)).map_or_else(
            || u32::try_from(self.source.len()).unwrap_or(u32::MAX),
            |token| token.span.end,
        );
        let block_span = Span::new(open_span.start, close_end);
        self.emit_structure(STRUCT_BLOCK, block_span);
        self.pos = body_idx + 1;
        if self.caps.cfg {
            self.cfg_mark(open_span.end);
        }
        while !self.halted && !self.at_eof() && !self.at_punct("}") {
            let before = self.pos;
            self.parse_statement(false);
            if self.pos == before {
                self.bump();
            }
        }
        if self.at_punct("}") {
            self.cfg_mark(self.peek(0).span.end);
            self.bump();
        } else {
            self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
        }
        let end = if let Some(close) = close_idx {
            self.pos = self.pos.max(close + 1).min(self.tokens.len());
            self.tokens
                .get(close)
                .map_or(close_end, |token| token.span.end)
        } else {
            close_end
        };
        self.finish_cfg(function_id, end);
    }

    pub(crate) fn skip_statement_from(&mut self, start_idx: usize) {
        let (_, end_idx) = self.scan_statement_span_and_end(start_idx);
        self.pos = end_idx.min(self.tokens.len());
    }

    pub(crate) fn parse_var_statement(
        &mut self,
        decl_ctx: bool,
        consume_semicolon: bool,
    ) -> Vec<Span> {
        let start_idx = self.pos;
        let (stmt_span, end_idx) = self.scan_statement_span_and_end(start_idx);
        let keyword = self.token_text(self.peek(0));
        let kind = match keyword {
            "var" => BindingKind::Var,
            "let" => BindingKind::Let,
            _ => BindingKind::Const,
        };
        self.bump();
        let mut names = Vec::new();
        if self.outline_mode {
            self.outline_var_declarators(decl_ctx, stmt_span, kind, end_idx, &mut names);
            self.pos = end_idx.min(self.tokens.len());
            return names;
        }
        while !self.halted && !self.at_eof() && self.pos < end_idx {
            let before_pos = self.pos;
            let ctx = super::pattern::PatternContext {
                bind_kind: kind,
                external_var: decl_ctx,
                stmt_span,
                function_id: None,
            };
            let mut bound = self.parse_binding_pattern(&ctx);
            names.append(&mut bound);
            self.eat_punct("!");
            self.eat_punct("?");
            if self.at_punct(":") {
                self.skip_type_annotation_until(&["=", ",", ";"], Some(end_idx));
            }
            if self.eat_punct("=") {
                let _ = self.parse_expression();
            }
            if self.at_punct(",") {
                self.bump();
                continue;
            }
            if self.pos == before_pos {
                self.bump();
            }
            break;
        }
        if consume_semicolon {
            self.skip_semicolon();
        }
        if self.pos < end_idx && self.at_punct(";") {
            self.pos = (self.pos + 1).min(self.tokens.len());
        }
        names
    }

    fn outline_var_declarators(
        &mut self,
        decl_ctx: bool,
        stmt_span: Span,
        kind: BindingKind,
        end_idx: usize,
        names: &mut Vec<Span>,
    ) {
        while !self.halted && !self.at_eof() && self.pos < end_idx {
            let before = self.pos;
            let ctx = super::pattern::PatternContext {
                bind_kind: kind,
                external_var: decl_ctx,
                stmt_span,
                function_id: None,
            };
            let mut bound = self.parse_binding_pattern(&ctx);
            names.append(&mut bound);
            self.eat_punct("!");
            self.eat_punct("?");
            if self.at_punct(":") {
                self.skip_type_annotation_until(&["=", ",", ";"], Some(end_idx));
            }
            if self.eat_punct("=") {
                self.skip_expression_until_comma_or(end_idx);
            }
            if self.at_punct(",") {
                self.bump();
            } else {
                break;
            }
            if self.pos == before {
                self.bump();
            }
        }
        if self.at_punct(";") {
            self.bump();
        }
    }

    pub(crate) fn skip_expression_until_comma_or(&mut self, end_idx: usize) {
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        let mut angle = 0i32;
        while !self.halted && !self.at_eof() && self.pos < end_idx {
            let token = self.peek(0);
            let text = self.token_text(token);
            if token.kind == TokenKind::Punct {
                match text {
                    "(" => paren += 1,
                    ")" => paren = paren.saturating_sub(1),
                    "[" => bracket += 1,
                    "]" => bracket = bracket.saturating_sub(1),
                    "{" => brace += 1,
                    "}" => brace = brace.saturating_sub(1),
                    "<" => angle += 1,
                    ">" => angle = (angle - 1).max(0),
                    ">>" => angle = (angle - 2).max(0),
                    ">>>" => angle = (angle - 3).max(0),
                    "," if paren == 0 && bracket == 0 && brace == 0 && angle <= 0 => return,
                    ";" if paren == 0 && bracket == 0 && brace == 0 && angle <= 0 => return,
                    _ => {}
                }
            }
            self.bump();
        }
    }

    pub(crate) fn parse_expression_statement(&mut self, _decl_ctx: bool) {
        let before = self.pos;
        let _ = self.parse_expression();
        self.skip_semicolon();
        if self.pos == before && !self.at_eof() && !self.halted {
            self.bump();
        }
    }
}

pub(crate) fn is_line_continuation(prev: &str, next: &str) -> bool {
    if code_frontend::grammar::is_line_starter_keyword(next) {
        return false;
    }
    let prev_continues = matches!(
        prev,
        "=" | "+="
            | "-="
            | "*="
            | "/="
            | "%="
            | "**="
            | "&&="
            | "||="
            | "??="
            | "&="
            | "|="
            | "^="
            | "<<="
            | ">>="
            | ">>>="
            | ","
            | "."
            | "?."
            | ":"
            | "?"
            | "=>"
            | "+"
            | "-"
            | "*"
            | "/"
            | "%"
            | "**"
            | "&&"
            | "||"
            | "??"
            | "&"
            | "|"
            | "^"
            | "<"
            | ">"
            | "<="
            | ">="
            | "=="
            | "==="
            | "!="
            | "!=="
            | "<<"
            | ">>"
            | ">>>"
            | "("
            | "["
            | "{"
            | "!"
            | "~"
            | "@"
            | "extends"
            | "is"
            | "in"
            | "instanceof"
            | "of"
            | "keyof"
            | "typeof"
            | "infer"
            | "readonly"
            | "new"
            | "as"
            | "satisfies"
            | "unique"
            | "asserts"
            | "abstract"
    );
    let next_continues = matches!(
        next,
        "." | "?."
            | "="
            | "+="
            | "-="
            | "*="
            | "/="
            | "%="
            | "&&"
            | "||"
            | "??"
            | "?"
            | ":"
            | "=>"
            | "+"
            | "-"
            | "*"
            | "/"
            | "%"
            | "&&="
            | "||="
            | "??="
            | "&"
            | "|"
            | "^"
            | "<"
            | ">"
            | "<="
            | ">="
            | "=="
            | "==="
            | "!="
            | "!=="
            | "<<"
            | ">>"
            | ">>>"
            | "("
            | "["
            | "{"
            | ","
    );
    prev_continues || next_continues
}
