use crate::events::*;
use crate::lexer::TokenKind;
use crate::sink::EventSink;
use crate::types::*;

use super::Parser;

impl<'a, 's, S: EventSink> Parser<'a, 's, S> {
    pub(crate) fn parse_type_alias_decl(
        &mut self,
        decl_ctx: bool,
        start_idx: usize,
    ) -> Option<Span> {
        let (span, end_idx) = self.scan_type_alias_span(start_idx);
        self.pos = start_idx;
        if !self.eat_ident("type") {
            self.skip_statement_from(start_idx);
            return None;
        }
        let name = if self.peek(0).kind == TokenKind::Ident {
            Some(self.bump().span)
        } else {
            None
        };
        if let Some(name) = name
            && decl_ctx
        {
            let parent = self.current_decl_parent();
            self.emit_declaration(DeclarationKind::TypeAlias, name, span, parent);
        }
        self.pos = end_idx.min(self.tokens.len());
        if self.at_punct(";") {
            self.bump();
        }
        name
    }

    pub(crate) fn parse_class_decl(&mut self, decl_ctx: bool, start_idx: usize) -> Option<Span> {
        let (decl_span, body_idx, close_idx) = self.scan_declaration_body(start_idx);
        self.pos = start_idx;
        self.eat_ident("abstract");
        if !self.eat_ident("class") {
            self.skip_statement_from(start_idx);
            return None;
        }
        let name = if self.peek(0).kind == TokenKind::Ident
            && !self.at_ident("extends")
            && !self.at_ident("implements")
        {
            Some(self.bump().span)
        } else {
            None
        };
        if self.outline_mode {
            let mut decl_id = None;
            if let Some(name) = name
                && decl_ctx
            {
                let parent = self.current_decl_parent();
                decl_id =
                    Some(self.emit_declaration(DeclarationKind::Class, name, decl_span, parent));
            }
            if let Some(id) = decl_id {
                self.push_decl_parent(id);
            }
            self.skip_class_header_to_body(body_idx);
            if let Some(body) = body_idx {
                self.pos = body + 1;
                let end = close_idx.unwrap_or(self.tokens.len());
                while !self.halted && self.pos < end && !self.at_eof() && !self.at_punct("}") {
                    let before = self.pos;
                    self.parse_class_member(decl_ctx);
                    if self.pos == before {
                        self.bump();
                    }
                }
                self.pos = close_idx.map_or(end, |idx| (idx + 1).min(self.tokens.len()));
            } else {
                self.pos =
                    close_idx.map_or(self.tokens.len(), |idx| (idx + 1).min(self.tokens.len()));
            }
            if decl_id.is_some() {
                self.pop_decl_parent();
            }
            return name;
        }
        let decl_id = if decl_ctx {
            name.map(|name| {
                let parent = self.current_decl_parent();
                self.emit_declaration(DeclarationKind::Class, name, decl_span, parent)
            })
        } else {
            None
        };
        if let Some(name) = name {
            self.emit_binding(name, BindingKind::Class, decl_span, decl_id, None);
        }
        self.emit_structure(STRUCT_CLASS, decl_span);
        if self.at_punct("<") {
            self.skip_angle_generics();
        }
        if self.eat_ident("extends") {
            let _ = self.parse_heritage_expression();
        }
        self.skip_class_header_to_body(body_idx);
        if let Some(body) = body_idx {
            if self.pos < body {
                self.skip_tokens_until_index(body);
            }
            if let Some(id) = decl_id {
                self.push_decl_parent(id);
            }
            self.emit_scope_enter(ScopeKind::Class, decl_span, None);
            self.bump(); // {
            let end = close_idx.unwrap_or(self.tokens.len());
            while !self.halted && self.pos < end && !self.at_punct("}") && !self.at_eof() {
                let before = self.pos;
                self.parse_class_member(decl_ctx);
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
            if decl_id.is_some() {
                self.pop_decl_parent();
            }
            self.pos =
                close_idx.map_or(self.pos, |idx| self.pos.max(idx + 1).min(self.tokens.len()));
        } else {
            self.pos = close_idx.map_or(self.pos, |idx| (idx + 1).min(self.tokens.len()));
        }
        name
    }

    fn skip_class_header_to_body(&mut self, body_idx: Option<usize>) {
        if let Some(body) = body_idx {
            if self.pos < body {
                self.skip_tokens_until_index(body);
            }
        } else {
            self.skip_to_end_of_statement();
        }
    }

    fn parse_class_member(&mut self, decl_ctx: bool) {
        if self.at_punct(";") {
            self.bump();
            return;
        }
        self.skip_decorators();
        let member_start_idx = self.pos;
        let member_start = self.peek(0).span.start;
        self.consume_member_modifiers();
        if self.at_punct("{") {
            if self.outline_mode {
                self.skip_group("{", "}");
            } else {
                self.parse_block_statement(false);
            }
            return;
        }
        if self.at_punct("*") {
            self.bump();
        }
        let Some(name_span) = self.parse_member_name() else {
            self.diag(DiagnosticKind::UnexpectedToken, self.peek(0).span);
            self.skip_class_member_tail(member_start_idx);
            return;
        };
        self.eat_punct("?");
        self.eat_punct("!");
        let is_method = self.looks_like_method();
        if is_method {
            let (method_span, body_idx, close_idx) = self.scan_declaration_body(member_start_idx);
            if self.outline_mode {
                if decl_ctx {
                    let parent = self.current_decl_parent();
                    self.emit_declaration(DeclarationKind::Method, name_span, method_span, parent);
                }
                self.pos = close_idx.map_or_else(
                    || self.token_index_after(method_span.end),
                    |idx| (idx + 1).min(self.tokens.len()),
                );
                return;
            }
            let function_id = self.begin_function(method_span.start);
            let decl_id = if decl_ctx {
                let parent = self.current_decl_parent();
                Some(self.emit_declaration(DeclarationKind::Method, name_span, method_span, parent))
            } else {
                None
            };
            self.emit_binding(
                name_span,
                BindingKind::Method,
                method_span,
                decl_id,
                Some(function_id),
            );
            self.emit_structure(STRUCT_FUNCTION, method_span);
            self.emit_scope_enter(ScopeKind::Function, method_span, Some(function_id));
            if self.at_punct("<") {
                self.skip_angle_generics();
            }
            if self.at_punct("(") {
                self.parse_parameters(Some(function_id));
            }
            if let Some(body) = body_idx {
                if self.pos < body {
                    self.skip_tokens_until_index(body);
                }
                self.parse_function_body(function_id, body, close_idx, method_span.end);
            } else {
                if let Some(semi) = close_idx {
                    self.skip_tokens_until_index(semi + 1);
                }
                self.finish_cfg(function_id, method_span.end);
            }
            self.emit_scope_exit();
            return;
        }
        let (field_span, field_end_idx) = self.scan_class_field_span(member_start_idx);
        let _ = member_start;
        if self.outline_mode {
            if decl_ctx {
                let parent = self.current_decl_parent();
                self.emit_declaration(DeclarationKind::Property, name_span, field_span, parent);
            }
            self.pos = field_end_idx.min(self.tokens.len());
            return;
        }
        if decl_ctx {
            let parent = self.current_decl_parent();
            self.emit_declaration(DeclarationKind::Property, name_span, field_span, parent);
        }
        if self.at_punct(":") {
            self.skip_type_annotation_until(&["=", ";", "}"], Some(field_end_idx));
        }
        if self.eat_punct("=") {
            let _ = self.parse_expression();
        }
        if self.at_punct(";") {
            self.bump();
        }
        if self.pos < field_end_idx {
            self.pos = field_end_idx.min(self.tokens.len());
        }
    }

    fn consume_member_modifiers(&mut self) {
        loop {
            let token = self.peek(0);
            if token.kind != TokenKind::Ident {
                return;
            }
            let text = self.token_text(token);
            let is_modifier = code_frontend::grammar::is_member_modifier(text);
            if !is_modifier {
                return;
            }
            let next = self.peek(1);
            let next_text = self.token_text(next);
            let next_is_member_tail = next.kind == TokenKind::Punct
                && matches!(
                    next_text,
                    "(" | ":" | "=" | ";" | "?" | "!" | "<" | "}" | ","
                );
            if next_is_member_tail && text != "static" {
                return;
            }
            if text == "static" && next.kind == TokenKind::Punct && next_text == "{" {
                self.bump();
                return;
            }
            self.bump();
        }
    }

    fn parse_member_name(&mut self) -> Option<Span> {
        let token = self.peek(0);
        match token.kind {
            TokenKind::Ident => {
                self.bump();
                Some(token.span)
            }
            TokenKind::String => {
                self.bump();
                Some(interior_string_span(self.source, token.span))
            }
            TokenKind::Number => {
                self.bump();
                Some(token.span)
            }
            TokenKind::Punct if self.token_text(token) == "#" => {
                self.bump();
                let ident = self.peek(0);
                if ident.kind == TokenKind::Ident {
                    self.bump();
                    Some(Span::new(token.span.start, ident.span.end))
                } else {
                    Some(token.span)
                }
            }
            TokenKind::Punct if self.token_text(token) == "[" => {
                let open_idx = self.pos;
                let close_idx = self.find_matching_index(open_idx, "[", "]");
                let end = close_idx.map_or(token.span.end, |idx| self.tokens[idx].span.end);
                self.bump();
                if self.outline_mode {
                    self.skip_until_closing("]");
                } else {
                    let _ = self.parse_expression();
                }
                self.eat_punct("]");
                Some(Span::new(token.span.start, end))
            }
            _ => None,
        }
    }

    fn looks_like_method(&self) -> bool {
        if self.at_punct("(") {
            return true;
        }
        if !self.at_punct("<") {
            return false;
        }
        let mut idx = self.pos;
        let mut depth = 0i32;
        while idx < self.tokens.len() {
            let token = self.tokens[idx];
            if token.kind == TokenKind::Eof {
                return false;
            }
            let text = self.token_text(token);
            if token.kind == TokenKind::Punct {
                match text {
                    "<" => depth += 1,
                    ">" => depth -= 1,
                    ">>" => depth -= 2,
                    ">>>" => depth -= 3,
                    _ => {}
                }
                if depth <= 0 {
                    let next = self.tokens.get(idx + 1).copied();
                    return next
                        .is_some_and(|t| t.kind == TokenKind::Punct && self.token_text(t) == "(");
                }
            }
            idx += 1;
        }
        false
    }

    fn scan_class_field_span(&self, start_idx: usize) -> (Span, usize) {
        let (span, end_idx) = self.scan_statement_span_and_end(start_idx);
        // A field may end at `}` of the class body without a semicolon.
        if let Some(first) = self.tokens.get(start_idx)
            && span.end < first.span.start
        {
            return (first.span, start_idx + 1);
        }
        (span, end_idx)
    }

    fn skip_class_member_tail(&mut self, start_idx: usize) {
        let (_, end_idx) = self.scan_statement_span_and_end(start_idx);
        self.pos = end_idx.min(self.tokens.len());
    }

    fn token_index_after(&self, byte_end: u32) -> usize {
        self.tokens
            .iter()
            .position(|token| token.span.end > byte_end)
            .unwrap_or(self.tokens.len())
    }

    pub(crate) fn parse_interface_decl(
        &mut self,
        decl_ctx: bool,
        start_idx: usize,
    ) -> Option<Span> {
        let (decl_span, body_idx, close_idx) = self.scan_declaration_body(start_idx);
        self.pos = start_idx;
        if !self.eat_ident("interface") {
            self.skip_statement_from(start_idx);
            return None;
        }
        let name = if self.peek(0).kind == TokenKind::Ident {
            Some(self.bump().span)
        } else {
            None
        };
        let decl_id = if let Some(name) = name {
            if decl_ctx {
                let parent = self.current_decl_parent();
                Some(self.emit_declaration(DeclarationKind::Interface, name, decl_span, parent))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(id) = decl_id {
            self.push_decl_parent(id);
        }
        if let Some(body) = body_idx {
            if self.pos < body {
                self.skip_tokens_until_index(body);
            }
            let end = close_idx.unwrap_or(self.tokens.len());
            self.pos = body + 1;
            while !self.halted && self.pos < end && !self.at_eof() && !self.at_punct("}") {
                let before = self.pos;
                self.parse_interface_member(decl_ctx);
                if self.pos == before {
                    self.bump();
                }
            }
            self.pos = close_idx.map_or(end, |idx| (idx + 1).min(self.tokens.len()));
        } else {
            self.pos = close_idx.map_or(self.tokens.len(), |idx| (idx + 1).min(self.tokens.len()));
        }
        if decl_id.is_some() {
            self.pop_decl_parent();
        }
        name
    }

    fn parse_interface_member(&mut self, decl_ctx: bool) {
        if self.at_punct(";") || self.at_punct(",") {
            self.bump();
            return;
        }
        while self.at_ident("readonly") || self.at_ident("static") {
            self.bump();
        }
        if self.at_punct("(")
            || self.at_punct("<")
            || self.at_ident("new")
            || self.at_ident("get")
            || self.at_ident("set")
        {
            self.skip_interface_signature();
            return;
        }
        if self.at_punct("[") {
            self.skip_interface_signature();
            return;
        }
        let name_span = match self.peek(0).kind {
            TokenKind::Ident | TokenKind::Number => Some(self.bump().span),
            TokenKind::String => {
                let token = self.bump();
                Some(interior_string_span(self.source, token.span))
            }
            _ => None,
        };
        let Some(name_span) = name_span else {
            self.skip_interface_signature();
            return;
        };
        self.eat_punct("?");
        self.eat_punct("!");
        let is_method = self.looks_like_method();
        if decl_ctx {
            let parent = self.current_decl_parent();
            self.emit_declaration(
                if is_method {
                    DeclarationKind::Method
                } else {
                    DeclarationKind::Property
                },
                name_span,
                name_span,
                parent,
            );
        }
        self.skip_interface_signature();
    }

    fn skip_interface_signature(&mut self) {
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut angle = 0i32;
        let mut brace = 0usize;
        while !self.halted && !self.at_eof() {
            let token = self.peek(0);
            let text = self.token_text(token);
            if paren == 0 && bracket == 0 && angle <= 0 && brace == 0 {
                if text == ";" || text == "," || text == "}" {
                    if text == ";" || text == "," {
                        self.bump();
                    }
                    return;
                }
                if token.line_break_before
                    && matches!(token.kind, TokenKind::Ident | TokenKind::String)
                {
                    let prev = if self.pos > 0 {
                        self.token_text(self.tokens[self.pos - 1])
                    } else {
                        ""
                    };
                    if !super::decl::is_line_continuation(prev, text) {
                        return;
                    }
                }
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
                    "<" => angle += 1,
                    ">" => angle = (angle - 1).max(0),
                    ">>" => angle = (angle - 2).max(0),
                    ">>>" => angle = (angle - 3).max(0),
                    _ => {}
                }
            }
            self.bump();
        }
    }

    pub(crate) fn parse_enum_decl(&mut self, decl_ctx: bool, start_idx: usize) -> Option<Span> {
        let (decl_span, body_idx, close_idx) = self.scan_declaration_body(start_idx);
        self.pos = start_idx;
        self.eat_ident("const");
        if !self.eat_ident("enum") {
            self.skip_statement_from(start_idx);
            return None;
        }
        let name = if self.peek(0).kind == TokenKind::Ident {
            Some(self.bump().span)
        } else {
            None
        };
        let decl_id = if let Some(name) = name {
            if decl_ctx {
                let parent = self.current_decl_parent();
                Some(self.emit_declaration(DeclarationKind::Enum, name, decl_span, parent))
            } else {
                None
            }
        } else {
            None
        };
        if !self.outline_mode
            && let Some(name) = name
        {
            self.emit_binding(name, BindingKind::Enum, decl_span, decl_id, None);
        }
        if let Some(id) = decl_id {
            self.push_decl_parent(id);
        }
        if let Some(body) = body_idx {
            if self.pos < body {
                self.skip_tokens_until_index(body);
            }
            let end = close_idx.unwrap_or(self.tokens.len());
            self.pos = body + 1;
            while !self.halted && self.pos < end && !self.at_eof() && !self.at_punct("}") {
                let before = self.pos;
                if self.eat_punct(",") {
                    continue;
                }
                let name_span = match self.peek(0).kind {
                    TokenKind::Ident | TokenKind::Number => Some(self.bump().span),
                    TokenKind::String => {
                        let token = self.bump();
                        Some(interior_string_span(self.source, token.span))
                    }
                    _ => None,
                };
                if let Some(name_span) = name_span {
                    if decl_ctx {
                        let parent = self.current_decl_parent();
                        self.emit_declaration(
                            DeclarationKind::EnumMember,
                            name_span,
                            name_span,
                            parent,
                        );
                    }
                    if self.eat_punct("=") {
                        if self.outline_mode {
                            self.skip_expression_until_pattern_separator();
                        } else {
                            let _ = self.parse_expression();
                        }
                    }
                } else {
                    self.skip_expression_until_pattern_separator();
                }
                if self.at_punct(",") {
                    self.bump();
                }
                if self.pos == before {
                    self.bump();
                }
            }
            self.pos = close_idx.map_or(end, |idx| (idx + 1).min(self.tokens.len()));
        } else {
            self.pos = close_idx.map_or(self.tokens.len(), |idx| (idx + 1).min(self.tokens.len()));
        }
        if decl_id.is_some() {
            self.pop_decl_parent();
        }
        name
    }

    pub(crate) fn parse_namespace_decl(
        &mut self,
        decl_ctx: bool,
        start_idx: usize,
    ) -> Option<Span> {
        let (decl_span, body_idx, close_idx) = self.scan_declaration_body(start_idx);
        self.pos = start_idx;
        if !(self.eat_ident("namespace") || self.eat_ident("module")) {
            self.skip_statement_from(start_idx);
            return None;
        }
        let name_start = self.peek(0).span.start;
        let first = self.peek(0);
        let mut simple_binding = None;
        let mut name_end = first.span.end;
        if first.kind == TokenKind::String {
            self.bump();
            name_end = first.span.end;
        } else if first.kind == TokenKind::Ident {
            let first_tok = self.bump();
            simple_binding = Some(first_tok.span);
            name_end = first_tok.span.end;
            while self.eat_punct(".") {
                let seg = self.peek(0);
                if seg.kind == TokenKind::Ident {
                    self.bump();
                    name_end = seg.span.end;
                } else {
                    break;
                }
            }
        } else {
            self.diag(DiagnosticKind::UnexpectedToken, first.span);
        }
        let name_span = Span::new(name_start, name_end);
        let decl_id = if decl_ctx {
            let parent = self.current_decl_parent();
            Some(self.emit_declaration(DeclarationKind::Module, name_span, decl_span, parent))
        } else {
            None
        };
        if !self.outline_mode
            && let Some(binding_span) = simple_binding
        {
            self.emit_binding(
                binding_span,
                BindingKind::Namespace,
                decl_span,
                decl_id,
                None,
            );
        }
        if let Some(id) = decl_id {
            self.push_decl_parent(id);
        }
        if self.outline_mode {
            if let Some(body) = body_idx {
                self.pos = body + 1;
                let end = close_idx.unwrap_or(self.tokens.len());
                while !self.halted && self.pos < end && !self.at_eof() && !self.at_punct("}") {
                    let before = self.pos;
                    self.parse_statement(decl_ctx);
                    if self.pos == before {
                        self.bump();
                    }
                }
                self.pos = close_idx.map_or(end, |idx| (idx + 1).min(self.tokens.len()));
            } else {
                self.pos =
                    close_idx.map_or(self.tokens.len(), |idx| (idx + 1).min(self.tokens.len()));
            }
        } else {
            self.emit_scope_enter(ScopeKind::Namespace, decl_span, None);
            if let Some(body) = body_idx {
                if self.pos < body {
                    self.skip_tokens_until_index(body);
                }
                self.bump();
                let end = close_idx.unwrap_or(self.tokens.len());
                while !self.halted && self.pos < end && !self.at_eof() && !self.at_punct("}") {
                    let before = self.pos;
                    self.parse_statement(decl_ctx);
                    if self.pos == before {
                        self.bump();
                    }
                }
                if self.at_punct("}") {
                    self.bump();
                } else {
                    self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
                }
                self.pos =
                    close_idx.map_or(self.pos, |idx| self.pos.max(idx + 1).min(self.tokens.len()));
            } else {
                self.pos = close_idx.map_or(self.pos, |idx| (idx + 1).min(self.tokens.len()));
            }
            self.emit_scope_exit();
        }
        if decl_id.is_some() {
            self.pop_decl_parent();
        }
        Some(name_span)
    }
}

pub(crate) fn interior_string_span(source: &str, span: Span) -> Span {
    let start = span.start as usize;
    let end = span.end as usize;
    let bytes = source.as_bytes();
    if end > start + 1
        && matches!(bytes.get(start), Some(b'\'' | b'"'))
        && bytes.get(end - 1) == bytes.get(start)
    {
        Span::new(span.start + 1, span.end - 1)
    } else {
        span
    }
}
