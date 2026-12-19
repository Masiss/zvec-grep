use crate::events::*;
use crate::lexer::{Token, TokenKind, template_interpolations};
use crate::sink::EventSink;
use crate::types::*;

use super::Parser;

fn token_text_at<'a>(tokens: &[Token], source: &'a str, idx: usize) -> &'a str {
    tokens
        .get(idx)
        .map_or("", |t| &source[t.span.start as usize..t.span.end as usize])
}

fn skip_group_tokens(
    tokens: &[Token],
    source: &str,
    start: usize,
    open: &str,
    close: &str,
) -> usize {
    let mut i = start;
    let mut depth = 0i32;
    let mut steps = 0usize;
    while i < tokens.len() && steps < 100_000 {
        let text = token_text_at(tokens, source, i);
        if text == open {
            depth += 1;
        } else if text == close {
            depth -= 1;
            if depth <= 0 {
                return i + 1;
            }
        }
        if tokens[i].kind == TokenKind::Eof {
            return i;
        }
        i += 1;
        steps += 1;
    }
    i
}

fn skip_type_args_tokens(tokens: &[Token], source: &str, start: usize) -> Option<usize> {
    if token_text_at(tokens, source, start) != "<" {
        return None;
    }
    let mut i = start;
    let mut depth = 0i32;
    let mut steps = 0usize;
    while i < tokens.len() && steps < 512 {
        let token = tokens[i];
        if token.kind == TokenKind::Eof {
            return None;
        }
        if token.kind == TokenKind::Punct {
            match token_text_at(tokens, source, i) {
                "<" => depth += 1,
                ">" => depth -= 1,
                ">>" => depth -= 2,
                ">>>" => depth -= 3,
                _ => {}
            }
            if depth <= 0 {
                return if depth == 0 { Some(i + 1) } else { None };
            }
        }
        i += 1;
        steps += 1;
    }
    None
}

fn skip_type_tokens_deep(tokens: &[Token], source: &str, start: usize, depth: usize) -> usize {
    if depth > 32 || start >= tokens.len() {
        return start;
    }
    let mut i = start;
    let mut steps = 0usize;
    while i < tokens.len() && steps < 2000 {
        steps += 1;
        if i > start
            && tokens[i].line_break_before
            && tokens.get(i - 1).is_some_and(|prev| {
                matches!(
                    prev.kind,
                    TokenKind::String | TokenKind::Number | TokenKind::Template
                ) || (prev.kind == TokenKind::Punct
                    && matches!(
                        token_text_at(tokens, source, i - 1),
                        ")" | "]" | "}" | ">" | ">>" | ">>>"
                    ))
                    || (prev.kind == TokenKind::Ident
                        && !matches!(
                            token_text_at(tokens, source, i - 1),
                            "keyof"
                                | "typeof"
                                | "readonly"
                                | "infer"
                                | "new"
                                | "abstract"
                                | "asserts"
                                | "extends"
                                | "is"
                                | "in"
                                | "of"
                                | "instanceof"
                                | "as"
                                | "satisfies"
                                | "unique"
                        ))
            })
            && tokens[i].kind == TokenKind::Ident
            && !matches!(
                token_text_at(tokens, source, i),
                "extends"
                    | "is"
                    | "in"
                    | "of"
                    | "instanceof"
                    | "keyof"
                    | "typeof"
                    | "infer"
                    | "readonly"
                    | "new"
                    | "abstract"
                    | "asserts"
                    | "satisfies"
                    | "as"
                    | "unique"
            )
        {
            return i;
        }
        if i > start
            && tokens[i].line_break_before
            && matches!(
                token_text_at(tokens, source, i),
                "export"
                    | "import"
                    | "const"
                    | "let"
                    | "var"
                    | "function"
                    | "class"
                    | "interface"
                    | "type"
                    | "enum"
                    | "namespace"
                    | "module"
                    | "declare"
                    | "abstract"
                    | "if"
                    | "for"
                    | "while"
                    | "do"
                    | "switch"
                    | "try"
                    | "return"
                    | "throw"
                    | "break"
                    | "continue"
                    | "debugger"
                    | "with"
            )
        {
            return i;
        }
        let before = i;
        loop {
            let text = token_text_at(tokens, source, i);
            if tokens.get(i).is_some_and(|t| t.kind == TokenKind::Ident)
                && matches!(
                    text,
                    "keyof"
                        | "readonly"
                        | "unique"
                        | "typeof"
                        | "infer"
                        | "new"
                        | "abstract"
                        | "asserts"
                )
            {
                i += 1;
            } else {
                break;
            }
        }
        if i >= tokens.len() || tokens[i].kind == TokenKind::Eof {
            return i;
        }
        let token = tokens[i];
        let text = token_text_at(tokens, source, i);
        let mut consumed = false;
        match token.kind {
            TokenKind::Ident | TokenKind::String | TokenKind::Number | TokenKind::Template => {
                if text == "import" && token_text_at(tokens, source, i + 1) == "(" {
                    i = skip_group_tokens(tokens, source, i + 1, "(", ")");
                } else {
                    i += 1;
                }
                consumed = true;
            }
            TokenKind::Punct => match text {
                "(" => {
                    let inner_first = token_text_at(tokens, source, i + 1);
                    i = skip_group_tokens(tokens, source, i, "(", ")");
                    let function_like = inner_first != "(";
                    if function_like && token_text_at(tokens, source, i) == "=>" {
                        i += 1;
                        i = skip_type_tokens_deep(tokens, source, i, depth + 1);
                    }
                    consumed = true;
                }
                "[" => {
                    i = skip_group_tokens(tokens, source, i, "[", "]");
                    consumed = true;
                }
                "{" => {
                    i = skip_group_tokens(tokens, source, i, "{", "}");
                    consumed = true;
                }
                "<" => {
                    if let Some(after) = skip_type_args_tokens(tokens, source, i) {
                        i = after;
                        if token_text_at(tokens, source, i) == "(" {
                            i = skip_group_tokens(tokens, source, i, "(", ")");
                            if token_text_at(tokens, source, i) == "=>" {
                                i += 1;
                                i = skip_type_tokens_deep(tokens, source, i, depth + 1);
                            }
                        }
                        consumed = true;
                    }
                }
                "-" | "+"
                    if tokens
                        .get(i + 1)
                        .is_some_and(|t| t.kind == TokenKind::Number) =>
                {
                    i += 2;
                    consumed = true;
                }
                _ => {}
            },
            _ => {}
        }
        if !consumed {
            return i;
        }
        loop {
            let text = token_text_at(tokens, source, i);
            if text == "<" && i > 0 && tokens[i - 1].span.end == tokens[i].span.start {
                if let Some(after) = skip_type_args_tokens(tokens, source, i) {
                    i = after;
                    continue;
                }
                break;
            } else if text == "[" {
                i = skip_group_tokens(tokens, source, i, "[", "]");
                continue;
            } else if text == "."
                && tokens
                    .get(i + 1)
                    .is_some_and(|t| t.kind == TokenKind::Ident)
            {
                i += 2;
                continue;
            }
            break;
        }
        if token_text_at(tokens, source, i) == "is" {
            i += 1;
            let next = skip_type_tokens_deep(tokens, source, i, depth + 1);
            if next > i {
                i = next;
            }
            continue;
        }
        if matches!(token_text_at(tokens, source, i), "|" | "&") {
            i += 1;
            let next = skip_type_tokens_deep(tokens, source, i, depth + 1);
            if next > i {
                i = next;
            }
            continue;
        }
        if token_text_at(tokens, source, i) == "extends" {
            i += 1;
            let constraint = skip_type_tokens_deep(tokens, source, i, depth + 1);
            if constraint > i {
                i = constraint;
            }
            if token_text_at(tokens, source, i) == "?" {
                i += 1;
                let when_true = skip_type_tokens_deep(tokens, source, i, depth + 1);
                if when_true > i {
                    i = when_true;
                }
                if token_text_at(tokens, source, i) == ":" {
                    i += 1;
                    let when_false = skip_type_tokens_deep(tokens, source, i, depth + 1);
                    if when_false > i {
                        i = when_false;
                    }
                }
            }
            continue;
        }
        if i == before {
            return i;
        }
        break;
    }
    i
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ExprShape {
    Ident,
    Member,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ExprInfo {
    pub(crate) span: Span,
    pub(crate) shape: ExprShape,
    pub(crate) root_ident: Option<Span>,
    pub(crate) ident_span: Option<Span>,
    pub(crate) pending_ident: Option<Span>,
}

impl ExprInfo {
    fn other(span: Span) -> Self {
        Self {
            span,
            shape: ExprShape::Other,
            root_ident: None,
            ident_span: None,
            pending_ident: None,
        }
    }
}

impl<'a, 's, S: EventSink> Parser<'a, 's, S> {
    pub(crate) fn parse_expression(&mut self) -> ExprInfo {
        if self.halted || self.at_eof() {
            return ExprInfo::other(self.peek(0).span);
        }
        if !self.enter_depth() {
            return ExprInfo::other(self.peek(0).span);
        }
        let mut info = self.parse_assignment();
        self.flush_read(&mut info);
        self.leave_depth();
        info
    }

    pub(crate) fn flush_read(&mut self, info: &mut ExprInfo) {
        if let Some(ident) = info.pending_ident.take() {
            self.emit_reference(ident, AccessKind::Read);
        }
    }

    fn looks_like_destructuring_assignment(&self) -> bool {
        if self.halted || self.outline_mode {
            return false;
        }
        let start_text = token_text_at(&self.tokens, self.source, self.pos);
        if start_text == "{" || start_text == "[" {
            let close = if start_text == "{" { "}" } else { "]" };
            let Some(end) = self.find_matching_index(self.pos, start_text, close) else {
                return false;
            };
            return token_text_at(&self.tokens, self.source, end + 1) == "=";
        }
        if start_text == "(" {
            let Some(inner_idx) = self.pos.checked_add(1) else {
                return false;
            };
            let inner_text = token_text_at(&self.tokens, self.source, inner_idx);
            if inner_text != "{" && inner_text != "[" {
                return false;
            }
            let Some(close) = self.find_matching_index(self.pos, "(", ")") else {
                return false;
            };
            return token_text_at(&self.tokens, self.source, close + 1) == "=";
        }
        false
    }

    fn parse_assignment(&mut self) -> ExprInfo {
        if self.halted || self.at_eof() {
            return ExprInfo::other(self.peek(0).span);
        }
        if self.looks_like_destructuring_assignment() {
            let lhs_span = self.parse_assignment_pattern_target();
            if self.at_punct("=") {
                let op = self.bump();
                let rhs = self.parse_expression();
                let span = Span::new(lhs_span.start, rhs.span.end.max(op.span.end));
                self.emit_operation(
                    OperationKind::Write,
                    lhs_span,
                    TargetKind::Identifier,
                    lhs_span,
                    span,
                );
                self.emit_expression(ExpressionKind::Assignment, span);
                return ExprInfo::other(span);
            }
        }
        let mut lhs = self.parse_conditional();
        if self.halted {
            return lhs;
        }
        let Some((op_kind, op_span)) = self.assignment_operator() else {
            return lhs;
        };
        self.bump();
        if let Some(ident) = lhs.pending_ident.take() {
            let access = match op_kind {
                OperationKind::Write => AccessKind::Write,
                OperationKind::ReadWrite => AccessKind::ReadWrite,
                OperationKind::Update => AccessKind::Update,
                OperationKind::Read => AccessKind::Read,
            };
            self.emit_reference(ident, access);
            let rhs = self.parse_expression();
            let span = Span::new(lhs.span.start, rhs.span.end.max(op_span.end));
            self.emit_operation(op_kind, ident, TargetKind::Identifier, ident, span);
            self.emit_expression(ExpressionKind::Assignment, span);
            return ExprInfo::other(span);
        }
        let root = lhs
            .root_ident
            .unwrap_or_else(|| Span::new(lhs.span.start, lhs.span.start));
        self.flush_read(&mut lhs);
        let rhs = self.parse_expression();
        let span = Span::new(lhs.span.start, rhs.span.end.max(op_span.end));
        let target_kind = if lhs.shape == ExprShape::Member {
            TargetKind::Member
        } else {
            TargetKind::Identifier
        };
        self.emit_operation(op_kind, lhs.span, target_kind, root, span);
        self.emit_expression(ExpressionKind::Assignment, span);
        ExprInfo::other(span)
    }

    fn assignment_operator(&self) -> Option<(OperationKind, Span)> {
        let token = self.peek(0);
        if token.kind != TokenKind::Punct {
            return None;
        }
        let kind = match self.token_text(token) {
            "=" => OperationKind::Write,
            "+=" | "-=" | "*=" | "/=" | "%=" | "**=" | "<<=" | ">>=" | ">>>=" | "&=" | "|="
            | "^=" | "&&=" | "||=" | "??=" => OperationKind::ReadWrite,
            _ => return None,
        };
        Some((kind, token.span))
    }

    pub(crate) fn parse_conditional(&mut self) -> ExprInfo {
        let mut cond = self.parse_binary(0);
        if self.halted {
            return cond;
        }
        if self.at_punct("?") {
            let q = self.peek(0);
            // Avoid treating optional-chaining `?.` as a ternary.
            if q.kind == TokenKind::Punct && self.token_text(q) == "?" {
                self.bump();
                self.flush_read(&mut cond);
                let _ = self.parse_expression();
                self.expect_punct(":");
                let then = self.parse_expression();
                let span = Span::new(cond.span.start, then.span.end);
                self.emit_expression(ExpressionKind::Conditional, span);
                return ExprInfo::other(span);
            }
        }
        cond
    }

    fn binary_operator(&self) -> Option<(u8, bool, bool, Span)> {
        let token = self.peek(0);
        let text = self.token_text(token);
        let (prec, right_assoc, logical) = match (token.kind, text) {
            (TokenKind::Punct, "**") => (13, true, false),
            (TokenKind::Punct, "*" | "/" | "%") => (11, false, false),
            (TokenKind::Punct, "+" | "-") => (10, false, false),
            (TokenKind::Punct, "<<" | ">>" | ">>>") => (9, false, false),
            (TokenKind::Punct, "<" | "<=" | ">" | ">=") => (8, false, false),
            (TokenKind::Ident, "instanceof" | "in") => (8, false, false),
            (TokenKind::Punct, "==" | "!=" | "===" | "!==") => (7, false, false),
            (TokenKind::Punct, "&") => (6, false, false),
            (TokenKind::Punct, "^") => (5, false, false),
            (TokenKind::Punct, "|") => (4, false, false),
            (TokenKind::Punct, "&&") => (3, false, true),
            (TokenKind::Punct, "||" | "??") => (2, false, true),
            _ => return None,
        };
        Some((prec, right_assoc, logical, token.span))
    }

    fn parse_binary(&mut self, min_prec: u8) -> ExprInfo {
        let mut left = self.parse_unary();
        loop {
            if self.halted {
                break;
            }
            let Some((prec, right_assoc, logical, _op_span)) = self.binary_operator() else {
                break;
            };
            if prec < min_prec {
                break;
            }
            self.bump();
            self.flush_read(&mut left);
            let next_min = if right_assoc { prec } else { prec + 1 };
            let mut right = self.parse_binary(next_min);
            self.flush_read(&mut right);
            let span = Span::new(left.span.start, right.span.end);
            self.emit_expression(
                if logical {
                    ExpressionKind::Logical
                } else {
                    ExpressionKind::Binary
                },
                span,
            );
            left = ExprInfo::other(span);
        }
        left
    }

    fn parse_unary(&mut self) -> ExprInfo {
        if self.halted || self.at_eof() {
            return ExprInfo::other(self.peek(0).span);
        }
        if !self.enter_depth() {
            return ExprInfo::other(self.peek(0).span);
        }
        let result = self.parse_unary_inner();
        self.leave_depth();
        result
    }

    fn parse_unary_inner(&mut self) -> ExprInfo {
        if self.at_punct("<")
            && let Some(info) = self.try_parse_generic_arrow()
        {
            return info;
        }
        let token = self.peek(0);
        let text = self.token_text(token);
        if token.kind == TokenKind::Punct && matches!(text, "!" | "~" | "+" | "-")
            || token.kind == TokenKind::Ident
                && matches!(text, "typeof" | "void" | "delete" | "await" | "yield")
        {
            let op = self.bump();
            if text == "yield" {
                self.eat_punct("*");
            }
            let mut operand = self.parse_unary();
            self.flush_read(&mut operand);
            let span = Span::new(op.span.start, operand.span.end.max(op.span.end));
            self.emit_expression(
                if text == "await" {
                    ExpressionKind::Await
                } else {
                    ExpressionKind::Unary
                },
                span,
            );
            return ExprInfo::other(span);
        }
        if token.kind == TokenKind::Punct && matches!(text, "++" | "--") {
            let op = self.bump();
            let operand = self.parse_unary();
            let span = Span::new(op.span.start, operand.span.end.max(op.span.end));
            self.apply_update(operand, span);
            return ExprInfo::other(span);
        }
        if token.kind == TokenKind::Ident && text == "async" {
            if self.at_ident_at(1, "function") {
                let info = self.parse_function_expression(self.pos);
                return self.parse_postfix_from(info);
            }
            if self.generic_arrow_after_async() || self.looks_like_arrow_after_async() {
                let start_idx = self.pos;
                return self.parse_arrow_function(start_idx, true);
            }
        }
        if token.kind == TokenKind::Ident && (text == "function") {
            let info = self.parse_function_expression(self.pos);
            return self.parse_postfix_from(info);
        }
        if token.kind == TokenKind::Ident && text == "class" {
            let start_idx = self.pos;
            let _ = self.parse_class_decl(false, start_idx);
            let span = Span::new(token.span.start, self.previous_end().max(token.span.end));
            self.emit_expression(ExpressionKind::Class, span);
            return self.parse_postfix_from(ExprInfo::other(span));
        }
        if self.looks_like_arrow_here() {
            let start_idx = self.pos;
            return self.parse_arrow_function(start_idx, false);
        }
        self.parse_postfix()
    }

    fn looks_like_arrow_after_async(&self) -> bool {
        let next = self.peek(1);
        if next.kind == TokenKind::Ident {
            return self.at_punct_at(2, "=>");
        }
        if next.kind == TokenKind::Punct && self.token_text(next) == "(" {
            let save = self.pos;
            let probe = self.probe_arrow_after_paren(self.pos + 1);
            let _ = save;
            return probe;
        }
        false
    }

    fn looks_like_arrow_here(&self) -> bool {
        let token = self.peek(0);
        if token.kind == TokenKind::Ident {
            return self.at_punct_at(1, "=>");
        }
        if token.kind == TokenKind::Punct && self.token_text(token) == "(" {
            return self.probe_arrow_after_paren(self.pos);
        }
        false
    }

    fn probe_arrow_after_paren(&self, open_idx: usize) -> bool {
        let Some(close) = self.find_matching_index(open_idx, "(", ")") else {
            return false;
        };
        let mut idx = close + 1;
        if token_text_at(&self.tokens, self.source, idx) == ":" {
            idx = skip_type_tokens_deep(&self.tokens, self.source, idx + 1, 0);
        }
        token_text_at(&self.tokens, self.source, idx) == "=>"
    }

    fn parse_function_expression(&mut self, start_idx: usize) -> ExprInfo {
        let (decl_span, body_idx, close_idx) = self.scan_declaration_body(start_idx);
        self.pos = start_idx;
        self.eat_ident("async");
        let _ = self.eat_ident("function");
        self.eat_punct("*");
        let name = if self.peek(0).kind == TokenKind::Ident {
            Some(self.bump().span)
        } else {
            None
        };
        let function_id = self.begin_function(decl_span.start);
        self.emit_structure(STRUCT_FUNCTION, decl_span);
        self.emit_scope_enter(ScopeKind::Function, decl_span, Some(function_id));
        if let Some(name) = name {
            self.emit_binding(
                name,
                BindingKind::Function,
                decl_span,
                None,
                Some(function_id),
            );
        }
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
            self.parse_function_body(function_id, body, close_idx, decl_span.end);
        } else {
            if let Some(semi) = close_idx {
                self.skip_tokens_until_index(semi + 1);
            }
            self.finish_cfg(function_id, decl_span.end);
        }
        self.emit_scope_exit();
        self.emit_expression(ExpressionKind::Function, decl_span);
        ExprInfo::other(decl_span)
    }

    fn parse_arrow_function(&mut self, start_idx: usize, is_async: bool) -> ExprInfo {
        let start_pos = self.tokens.get(start_idx).map_or(0, |t| t.span.start);
        if is_async {
            self.pos = start_idx;
            self.eat_ident("async");
        }
        if self.at_punct("<")
            && let Some(after) = skip_type_args_tokens(&self.tokens, self.source, self.pos)
        {
            self.pos = after;
        }
        let arrow_start = self.peek(0).span.start;
        let arrow_line_probe = self.probe_arrow_body_span(self.pos);
        let scope_span = arrow_line_probe.unwrap_or(Span::new(start_pos, arrow_start));
        let function_id = self.begin_function(scope_span.start);
        self.emit_structure(STRUCT_FUNCTION, scope_span);
        self.emit_scope_enter(ScopeKind::Function, scope_span, Some(function_id));
        if self.peek(0).kind == TokenKind::Ident {
            let ctx = super::pattern::PatternContext {
                bind_kind: BindingKind::Param,
                external_var: false,
                stmt_span: self.peek(0).span,
                function_id: Some(function_id),
            };
            let _ = self.parse_binding_pattern(&ctx);
            if !self.at_punct("=>") {
                self.diag(DiagnosticKind::UnexpectedToken, self.peek(0).span);
            }
            self.eat_punct("=>");
        } else if self.at_punct("(") {
            self.parse_parameters(Some(function_id));
            if self.at_punct(":") {
                let after = skip_type_tokens_deep(&self.tokens, self.source, self.pos + 1, 0);
                if after > self.pos {
                    self.pos = after;
                }
            }
            if !self.at_punct("=>") {
                self.diag(DiagnosticKind::UnexpectedToken, self.peek(0).span);
            }
            self.eat_punct("=>");
        }
        if self.at_punct("{") {
            let body_idx = self.pos;
            let close_idx = self.find_matching_index(body_idx, "{", "}");
            let end_pos = close_idx.and_then(|idx| self.tokens.get(idx)).map_or_else(
                || u32::try_from(self.source.len()).unwrap_or(u32::MAX),
                |token| token.span.end,
            );
            if let Some(cfg) = self.cfg_mut() {
                // Scope span was provisional for block bodies; use body end
                // when updating CFG marks. ScopeFact span is emitted early by
                // design (streaming resolution), so it stays anchored at arrow
                // start..body opening; deterministic and valid.
                let _ = cfg;
            }
            self.parse_function_body(function_id, body_idx, close_idx, end_pos);
            self.emit_scope_exit();
            let span = Span::new(start_pos, end_pos.max(arrow_start));
            self.emit_expression(ExpressionKind::Arrow, span);
            ExprInfo::other(span)
        } else {
            let mut body = self.parse_expression();
            self.flush_read(&mut body);
            let end_pos = body.span.end;
            self.finish_cfg(function_id, end_pos);
            self.emit_scope_exit();
            let span = Span::new(start_pos, end_pos);
            self.emit_expression(ExpressionKind::Arrow, span);
            ExprInfo::other(span)
        }
    }

    fn probe_arrow_body_span(&self, from_idx: usize) -> Option<Span> {
        let start = self.tokens.get(from_idx)?.span.start;
        let mut idx = from_idx;
        let mut angle = 0i32;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        while idx < self.tokens.len() {
            let token = self.tokens[idx];
            if token.kind == TokenKind::Eof {
                return None;
            }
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
                    _ => {}
                }
                if text == "=>" && paren == 0 && bracket == 0 && brace == 0 && angle <= 0 {
                    let next = self.tokens.get(idx + 1)?;
                    if next.kind == TokenKind::Punct && self.token_text(*next) == "{" {
                        let close = self.find_matching_index(idx + 1, "{", "}")?;
                        let end = self.tokens.get(close)?.span.end;
                        return Some(Span::new(start, end));
                    }
                    return Some(Span::new(start, token.span.end));
                }
            }
            idx += 1;
        }
        None
    }

    fn apply_update(&mut self, mut operand: ExprInfo, span: Span) {
        if let Some(ident) = operand.pending_ident.take() {
            self.emit_reference(ident, AccessKind::Update);
            self.emit_operation(
                OperationKind::Update,
                ident,
                TargetKind::Identifier,
                ident,
                span,
            );
        } else {
            let root = operand
                .root_ident
                .unwrap_or_else(|| Span::new(operand.span.start, operand.span.start));
            self.flush_read(&mut operand);
            let target_kind = if operand.shape == ExprShape::Member {
                TargetKind::Member
            } else {
                TargetKind::Identifier
            };
            self.emit_operation(OperationKind::Update, operand.span, target_kind, root, span);
        }
        self.emit_expression(ExpressionKind::Update, span);
    }

    fn skip_type_arguments_before_call(&mut self) -> Option<Span> {
        if !self.at_punct("<") {
            return None;
        }
        if let Some(prev) = self.pos.checked_sub(1).and_then(|i| self.tokens.get(i))
            && prev.span.end != self.peek(0).span.start
        {
            return None;
        }
        let mut idx = self.pos;
        let mut depth = 0i32;
        let mut steps = 0usize;
        while idx < self.tokens.len() && steps < 512 {
            let token = self.tokens[idx];
            if token.kind == TokenKind::Eof {
                return None;
            }
            if token.kind == TokenKind::Punct {
                match self.token_text(token) {
                    "<" => depth += 1,
                    ">" => depth -= 1,
                    ">>" => depth -= 2,
                    ">>>" => depth -= 3,
                    _ => {}
                }
                if depth <= 0 {
                    if depth != 0 {
                        return None;
                    }
                    let next = self.tokens.get(idx + 1)?;
                    if next.kind == TokenKind::Eof {
                        return None;
                    }
                    let next_text = self.token_text(*next);
                    let valid_follow = (next.kind == TokenKind::Punct
                        && matches!(
                            next_text,
                            "(" | "."
                                | "["
                                | "?."
                                | ","
                                | ")"
                                | "]"
                                | "}"
                                | ";"
                                | ":"
                                | "?"
                                | "="
                                | "=>"
                                | "&&"
                                | "||"
                                | "??"
                        ))
                        || next.kind == TokenKind::Template;
                    if !valid_follow {
                        return None;
                    }
                    self.pos = idx + 1;
                    return Some(token.span);
                }
            }
            idx += 1;
            steps += 1;
        }
        None
    }

    fn parse_template_interpolations(&mut self, token: Token) {
        let interpolations = template_interpolations(self.source, token.span);
        if interpolations.is_empty() || self.outline_mode {
            return;
        }
        if !self.enter_depth() {
            return;
        }
        let saved_tokens = std::mem::take(&mut self.tokens);
        let saved_pos = self.pos;
        for span in interpolations {
            let start = span.start as usize;
            let end = (span.end as usize).min(self.source.len());
            if start >= end
                || !self.source.is_char_boundary(start)
                || !self.source.is_char_boundary(end)
            {
                continue;
            }
            let slice = &self.source[start..end];
            let mut lex = crate::lexer::tokenize(slice);
            let shift = span.start;
            for t in &mut lex.tokens {
                t.span = Span::new(
                    t.span.start.saturating_add(shift),
                    t.span.end.saturating_add(shift),
                );
            }
            for d in lex.diagnostics {
                self.diag_shifted(d.kind, d.span, shift);
            }
            self.tokens = lex.tokens;
            self.pos = 0;
            if self.halted || self.at_eof() {
                continue;
            }
            let _ = self.parse_expression();
        }
        self.tokens = saved_tokens;
        self.pos = saved_pos;
        self.leave_depth();
    }

    fn diag_shifted(&mut self, kind: DiagnosticKind, span: Span, shift: u32) {
        self.diag(
            kind,
            Span::new(
                span.start.saturating_add(shift),
                span.end.saturating_add(shift),
            ),
        );
    }

    pub(crate) fn parse_heritage_expression(&mut self) -> ExprInfo {
        let mut info = self.parse_postfix();
        if self.at_punct("<")
            && let Some(after) = skip_type_args_tokens(&self.tokens, self.source, self.pos)
        {
            self.pos = after;
        }
        self.flush_read(&mut info);
        info
    }

    pub(crate) fn parse_postfix(&mut self) -> ExprInfo {
        let info = self.parse_primary();
        self.parse_postfix_from(info)
    }

    fn parse_postfix_from(&mut self, mut info: ExprInfo) -> ExprInfo {
        loop {
            if self.halted {
                break;
            }
            if self.at_punct("?.") {
                let optional_span = self.peek(0).span;
                let next = self.peek(1);
                if next.kind == TokenKind::Punct && self.token_text(next) == "(" {
                    self.bump();
                    info = self.finish_call(info, true);
                } else if next.kind == TokenKind::Punct && self.token_text(next) == "[" {
                    self.bump();
                    info = self.finish_index_member(info, true);
                } else if next.kind == TokenKind::Punct && self.token_text(next) == "<" {
                    self.bump(); // ?.
                    if self.skip_type_arguments_before_call().is_some() && self.at_punct("(") {
                        info = self.finish_call(info, true);
                    }
                } else {
                    self.bump();
                    info = self.finish_dot_member(info, true, optional_span);
                }
                continue;
            }
            if self.at_punct(".") {
                let dot = self.bump();
                info = self.finish_dot_member(info, false, dot.span);
                continue;
            }
            if self.at_punct("[") {
                info = self.finish_index_member(info, false);
                continue;
            }
            if self.at_punct("<") && self.skip_type_arguments_before_call().is_some() {
                continue;
            }
            if self.at_punct("(") {
                info = self.finish_call(info, false);
                continue;
            }
            if self.at_punct("!") {
                let bang = self.bump();
                info.span.end = info.span.end.max(bang.span.end);
                continue;
            }
            if self.at_punct("++") || self.at_punct("--") {
                let op = self.bump();
                let span = Span::new(info.span.start, op.span.end);
                self.apply_update(info, span);
                info = ExprInfo::other(span);
                continue;
            }
            if self.at_ident("as") || self.at_ident("satisfies") {
                let kw = self.bump();
                let after = skip_type_tokens_deep(&self.tokens, self.source, self.pos, 0);
                if after > self.pos {
                    self.pos = after;
                    info.span.end = info.span.end.max(kw.span.end).max(self.previous_end());
                } else {
                    self.skip_type_assertion();
                    info.span.end = info.span.end.max(self.previous_end());
                }
                continue;
            }
            if self.peek(0).kind == TokenKind::Template {
                // Tagged template expression: treat as a call with one argument.
                let template = self.bump();
                if self.caps.expressions {
                    self.emit_expression(ExpressionKind::Template, template.span);
                }
                let callee_kind = self.callee_kind(info);
                self.flush_read(&mut info);
                let span = Span::new(info.span.start, template.span.end);
                self.emit_call(info.span, callee_kind, span, 1, false);
                self.emit_expression(ExpressionKind::Call, span);
                self.parse_template_interpolations(template);
                info = ExprInfo::other(span);
                continue;
            }
            break;
        }
        info
    }

    fn callee_kind(&self, info: ExprInfo) -> CalleeKind {
        if info.shape == ExprShape::Ident {
            CalleeKind::Identifier
        } else if info.shape == ExprShape::Member {
            CalleeKind::Member
        } else {
            CalleeKind::Other
        }
    }

    fn finish_dot_member(
        &mut self,
        mut base: ExprInfo,
        optional: bool,
        _dot_span: Span,
    ) -> ExprInfo {
        let root_before_flush = base.root_ident.or(base.pending_ident).unwrap_or(base.span);
        self.flush_read(&mut base);
        let prop = self.peek(0);
        let property_span = match prop.kind {
            TokenKind::Ident => {
                self.bump();
                prop.span
            }
            TokenKind::String => {
                self.bump();
                prop.span
            }
            TokenKind::Punct if self.token_text(prop) == "#" => {
                self.bump();
                let ident = self.peek(0);
                if ident.kind == TokenKind::Ident {
                    self.bump();
                    Span::new(prop.span.start, ident.span.end)
                } else {
                    prop.span
                }
            }
            _ => {
                self.diag(DiagnosticKind::UnexpectedToken, prop.span);
                prop.span
            }
        };
        let span = Span::new(base.span.start, property_span.end.max(base.span.end));
        self.emit_member(base.span, property_span, span, optional);
        self.emit_expression(ExpressionKind::Member, span);
        ExprInfo {
            span,
            shape: ExprShape::Member,
            root_ident: Some(root_before_flush),
            ident_span: None,
            pending_ident: None,
        }
    }

    fn finish_index_member(&mut self, mut base: ExprInfo, optional: bool) -> ExprInfo {
        let root_before_flush = base.root_ident.or(base.pending_ident).unwrap_or(base.span);
        self.flush_read(&mut base);
        self.bump(); // [
        let prop = self.parse_expression();
        let close = if self.at_punct("]") {
            self.bump().span
        } else {
            self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
            prop.span
        };
        let span = Span::new(base.span.start, close.end.max(base.span.end));
        self.emit_member(base.span, prop.span, span, optional);
        self.emit_expression(ExpressionKind::Member, span);
        ExprInfo {
            span,
            shape: ExprShape::Member,
            root_ident: Some(root_before_flush),
            ident_span: None,
            pending_ident: None,
        }
    }

    fn finish_call(&mut self, mut callee: ExprInfo, optional: bool) -> ExprInfo {
        let callee_kind = self.callee_kind(callee);
        let callee_span = callee.span;
        self.flush_read(&mut callee);
        self.bump(); // (
        let open = self.previous_end();
        let mut arg_count = 0u32;
        while !self.halted && !self.at_eof() && !self.at_punct(")") {
            let before = self.pos;
            if self.eat_punct(",") {
                continue;
            }
            self.eat_punct("...");
            let arg = self.parse_expression();
            let _ = arg;
            arg_count = arg_count.saturating_add(1);
            if self.at_punct(",") {
                self.bump();
            }
            if self.pos == before {
                self.bump();
            }
        }
        let close = if self.at_punct(")") {
            self.bump().span
        } else {
            self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
            Span::new(open, open)
        };
        let span = Span::new(callee_span.start, close.end.max(callee_span.end));
        self.emit_call(callee_span, callee_kind, span, arg_count, false);
        self.emit_expression(ExpressionKind::Call, span);
        if optional {
            // Optional calls still resolve to a call fact; no special field in
            // this minimal CallFact beyond the callee/member optional evidence.
        }
        ExprInfo::other(span)
    }

    fn parse_primary(&mut self) -> ExprInfo {
        let token = self.peek(0);
        if token.kind == TokenKind::Eof || self.halted {
            return ExprInfo::other(token.span);
        }
        match token.kind {
            TokenKind::Number | TokenKind::String | TokenKind::Regex => {
                self.bump();
                self.emit_expression(ExpressionKind::Literal, token.span);
                ExprInfo::other(token.span)
            }
            TokenKind::Template => {
                self.bump();
                self.emit_expression(ExpressionKind::Template, token.span);
                self.parse_template_interpolations(token);
                ExprInfo::other(token.span)
            }
            TokenKind::Ident => self.parse_identifier_primary(token),
            TokenKind::Punct if self.token_text(token) == "(" => self.parse_paren_or_arrow(),
            TokenKind::Punct if self.token_text(token) == "[" => self.parse_array_literal(),
            TokenKind::Punct if self.token_text(token) == "{" => self.parse_object_literal(),
            TokenKind::Punct if self.token_text(token) == "..." => {
                let op = self.bump();
                let mut inner = self.parse_expression();
                self.flush_read(&mut inner);
                let span = Span::new(op.span.start, inner.span.end);
                self.emit_expression(ExpressionKind::Spread, span);
                ExprInfo::other(span)
            }
            TokenKind::Punct if matches!(self.token_text(token), "<") => {
                let start_pos = token.span.start;
                if let Some(after) = skip_type_args_tokens(&self.tokens, self.source, self.pos)
                    && after > self.pos + 2
                    && self
                        .tokens
                        .get(after)
                        .is_some_and(|next| next.kind != TokenKind::Eof)
                {
                    self.pos = after;
                    let mut inner = self.parse_unary();
                    let span = Span::new(start_pos, inner.span.end.max(self.previous_end()));
                    inner.span = span;
                    return inner;
                }
                // Unsupported JSX/token primary: bounded recovery.
                self.diag(DiagnosticKind::UnexpectedToken, token.span);
                self.skip_balanced_jsx_or_angle();
                let span = Span::new(token.span.start, self.previous_end().max(token.span.end));
                ExprInfo::other(span)
            }
            _ => {
                self.diag(DiagnosticKind::UnexpectedToken, token.span);
                self.bump();
                ExprInfo::other(token.span)
            }
        }
    }

    fn parse_identifier_primary(&mut self, token: crate::lexer::Token) -> ExprInfo {
        let text = self.token_text(token);
        match text {
            "new" => self.parse_new_expression(),
            "function" => self.parse_function_expression(self.pos),
            "class" => {
                let start_idx = self.pos;
                let _ = self.parse_class_decl(false, start_idx);
                let span = Span::new(token.span.start, self.previous_end().max(token.span.end));
                self.emit_expression(ExpressionKind::Class, span);
                ExprInfo::other(span)
            }
            "import" if self.at_punct_at(1, "(") => {
                self.bump();
                self.emit_expression(ExpressionKind::Identifier, token.span);
                ExprInfo::other(token.span)
            }
            "import" if self.at_punct_at(1, ".") => {
                self.bump();
                self.bump();
                let end = if self.peek(0).kind == TokenKind::Ident {
                    self.bump().span.end
                } else {
                    token.span.end
                };
                ExprInfo::other(Span::new(token.span.start, end))
            }
            "true" | "false" | "null" | "this" | "super" => {
                self.bump();
                self.emit_expression(ExpressionKind::Literal, token.span);
                ExprInfo::other(token.span)
            }
            _ => {
                self.bump();
                self.emit_expression(ExpressionKind::Identifier, token.span);
                ExprInfo {
                    span: token.span,
                    shape: ExprShape::Ident,
                    root_ident: Some(token.span),
                    ident_span: Some(token.span),
                    pending_ident: Some(token.span),
                }
            }
        }
    }

    fn parse_new_expression(&mut self) -> ExprInfo {
        let new_tok = self.bump(); // new
        if self.at_punct(".") && self.peek(1).kind == TokenKind::Ident {
            self.bump();
            let end = self.bump().span.end;
            return ExprInfo::other(Span::new(new_tok.span.start, end));
        }
        let mut callee = if self.at_ident("new") {
            self.parse_new_expression()
        } else {
            self.parse_primary_no_new()
        };
        let mut type_args_end = None;
        // New expressions can have a member chain before constructor args.
        loop {
            if self.at_punct(".") {
                let dot = self.bump();
                callee = self.finish_dot_member(callee, false, dot.span);
            } else if self.at_punct("[") {
                callee = self.finish_index_member(callee, false);
            } else if self.at_punct("<") {
                if let Some(close) = self.skip_type_arguments_before_call() {
                    type_args_end = Some(close.end);
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        let callee_kind = self.callee_kind(callee);
        let callee_span = callee.span;
        self.flush_read(&mut callee);
        let mut arg_count = 0u32;
        let mut end = type_args_end
            .unwrap_or(callee_span.end)
            .max(callee_span.end);
        if self.at_punct("(") {
            self.bump();
            while !self.halted && !self.at_eof() && !self.at_punct(")") {
                let before = self.pos;
                if self.eat_punct(",") {
                    continue;
                }
                self.eat_punct("...");
                let _ = self.parse_expression();
                arg_count = arg_count.saturating_add(1);
                if self.at_punct(",") {
                    self.bump();
                }
                if self.pos == before {
                    self.bump();
                }
            }
            if self.at_punct(")") {
                end = self.bump().span.end;
            } else {
                self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
            }
        }
        let span = Span::new(new_tok.span.start, end.max(new_tok.span.end));
        self.emit_call(callee_span, callee_kind, span, arg_count, true);
        self.emit_expression(ExpressionKind::New, span);
        ExprInfo::other(span)
    }

    fn parse_primary_no_new(&mut self) -> ExprInfo {
        let token = self.peek(0);
        if token.kind == TokenKind::Ident && self.token_text(token) != "new" {
            return self.parse_identifier_primary(token);
        }
        if token.kind == TokenKind::String
            || token.kind == TokenKind::Number
            || token.kind == TokenKind::Regex
        {
            self.bump();
            self.emit_expression(ExpressionKind::Literal, token.span);
            return ExprInfo::other(token.span);
        }
        if token.kind == TokenKind::Punct && self.token_text(token) == "(" {
            return self.parse_paren_or_arrow();
        }
        if token.kind == TokenKind::Punct && self.token_text(token) == "[" {
            return self.parse_array_literal();
        }
        self.parse_primary()
    }

    fn parse_paren_or_arrow(&mut self) -> ExprInfo {
        let open = self.peek(0);
        if self.probe_arrow_after_paren(self.pos) {
            let start_idx = self.pos;
            return self.parse_arrow_function(start_idx, false);
        }
        self.bump(); // (
        let mut inner = if self.at_punct(")") {
            ExprInfo::other(open.span)
        } else {
            let mut first = self.parse_expression();
            while self.eat_punct(",") {
                if self.at_punct(")") {
                    break;
                }
                let mut next = self.parse_expression();
                self.flush_read(&mut next);
                first.span.end = next.span.end;
                first.shape = ExprShape::Other;
                first.root_ident = None;
                first.pending_ident = None;
            }
            first
        };
        let close = if self.at_punct(")") {
            self.bump().span
        } else {
            self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
            inner.span
        };
        inner.span = Span::new(open.span.start, close.end.max(inner.span.end));
        inner
    }

    fn parse_array_literal(&mut self) -> ExprInfo {
        let open = self.bump(); // [
        while !self.halted && !self.at_eof() && !self.at_punct("]") {
            let before = self.pos;
            if self.eat_punct(",") {
                continue;
            }
            if self.eat_punct("...") {
                let mut spread = self.parse_expression();
                self.flush_read(&mut spread);
            } else {
                let _ = self.parse_expression();
            }
            if self.at_punct(",") {
                self.bump();
            }
            if self.pos == before {
                self.bump();
            }
        }
        let close = if self.at_punct("]") {
            self.bump().span
        } else {
            self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
            Span::new(open.span.end, self.previous_end())
        };
        let span = Span::new(open.span.start, close.end.max(open.span.end));
        self.emit_expression(ExpressionKind::Array, span);
        ExprInfo::other(span)
    }

    fn parse_object_literal(&mut self) -> ExprInfo {
        let open = self.bump(); // {
        while !self.halted && !self.at_eof() && !self.at_punct("}") {
            let before = self.pos;
            if self.eat_punct(",") {
                continue;
            }
            if self.eat_punct("...") {
                let mut spread = self.parse_expression();
                self.flush_read(&mut spread);
            } else {
                self.parse_object_property();
            }
            if self.at_punct(",") {
                self.bump();
            }
            if self.pos == before {
                self.bump();
            }
        }
        let close = if self.at_punct("}") {
            self.bump().span
        } else {
            self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
            Span::new(open.span.end, self.previous_end())
        };
        let span = Span::new(open.span.start, close.end.max(open.span.end));
        self.emit_expression(ExpressionKind::Object, span);
        ExprInfo::other(span)
    }

    fn parse_object_property(&mut self) {
        while self.at_ident("get") || self.at_ident("set") || self.at_ident("async") {
            let next = self.peek(1);
            if next.kind == TokenKind::Punct
                && matches!(self.token_text(next), ":" | "," | "}" | "(")
            {
                break;
            }
            if self.at_ident("async")
                && (next.kind == TokenKind::Ident
                    || next.kind == TokenKind::Punct && matches!(self.token_text(next), "*" | "["))
            {
                self.bump();
                continue;
            }
            if (self.at_ident("get") || self.at_ident("set"))
                && (next.kind == TokenKind::Ident || next.kind == TokenKind::String)
            {
                self.bump();
                continue;
            }
            break;
        }
        self.eat_punct("*");
        if self.at_punct("[") {
            self.bump();
            let _ = self.parse_expression();
            self.eat_punct("]");
            if self.eat_punct(":") {
                let _ = self.parse_expression();
            } else if self.at_punct("(") {
                self.parse_object_method();
            }
            return;
        }
        let token = self.peek(0);
        match token.kind {
            TokenKind::Ident | TokenKind::String | TokenKind::Number => {
                let key = self.bump();
                if self.eat_punct(":") {
                    let _ = self.parse_expression();
                } else if self.at_punct("(") || self.at_punct("<") {
                    self.parse_object_method();
                } else if self.at_punct("=") {
                    self.bump();
                    let _ = self.parse_expression();
                    if token.kind == TokenKind::Ident {
                        self.emit_reference(key.span, AccessKind::Read);
                    }
                } else if token.kind == TokenKind::Ident {
                    self.emit_reference(key.span, AccessKind::Read);
                }
            }
            _ => {
                self.diag(DiagnosticKind::UnexpectedToken, token.span);
                self.bump();
            }
        }
    }

    fn parse_object_method(&mut self) {
        let start_idx = self.pos;
        let (span, body_idx, close_idx) = self.scan_declaration_body(start_idx);
        let function_id = self.begin_function(span.start);
        self.emit_scope_enter(ScopeKind::Function, span, Some(function_id));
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
            self.parse_function_body(function_id, body, close_idx, span.end);
        } else {
            if let Some(semi) = close_idx {
                self.skip_tokens_until_index(semi + 1);
            }
            self.finish_cfg(function_id, span.end);
        }
        self.emit_scope_exit();
    }

    fn skip_type_assertion(&mut self) {
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        let mut angle = 0i32;
        while !self.halted && !self.at_eof() {
            let token = self.peek(0);
            let text = self.token_text(token);
            if token.kind == TokenKind::Punct {
                if paren == 0
                    && bracket == 0
                    && brace == 0
                    && angle <= 0
                    && matches!(
                        text,
                        ";" | ","
                            | ")"
                            | "]"
                            | "}"
                            | "="
                            | "?"
                            | ":"
                            | "+"
                            | "-"
                            | "*"
                            | "/"
                            | "%"
                            | "&&"
                            | "||"
                            | "??"
                            | "=="
                            | "==="
                            | "!="
                            | "!=="
                            | "<="
                            | ">="
                            | "&&="
                            | "||="
                            | "??="
                            | "+="
                            | "-="
                            | "*="
                            | "/="
                            | "%="
                            | "&="
                            | "|="
                            | "^="
                            | ">"
                            | ">>"
                            | ">>>"
                            | "**"
                            | "?."
                    )
                {
                    return;
                }
                match text {
                    "(" => paren += 1,
                    ")" => {
                        if paren == 0 {
                            return;
                        }
                        paren -= 1;
                    }
                    "[" => bracket += 1,
                    "]" => {
                        if bracket == 0 {
                            return;
                        }
                        bracket -= 1;
                    }
                    "{" => brace += 1,
                    "}" => {
                        if brace == 0 {
                            return;
                        }
                        brace -= 1;
                    }
                    "<" => angle += 1,
                    ">" => {
                        if angle > 0 {
                            angle -= 1;
                        } else {
                            return;
                        }
                    }
                    ">>" => {
                        if angle >= 2 {
                            angle -= 2;
                        } else {
                            return;
                        }
                    }
                    ">>>" => {
                        if angle >= 3 {
                            angle -= 3;
                        } else {
                            return;
                        }
                    }
                    _ => {}
                }
            } else if token.kind == TokenKind::Ident
                && paren == 0
                && bracket == 0
                && brace == 0
                && angle <= 0
                && matches!(text, "as" | "satisfies" | "in" | "instanceof" | "of")
            {
                return;
            }
            self.bump();
        }
    }

    fn try_parse_generic_arrow(&mut self) -> Option<ExprInfo> {
        if !self.at_punct("<") {
            return None;
        }
        let start_idx = self.pos;
        let after = skip_type_args_tokens(&self.tokens, self.source, self.pos)?;
        if token_text_at(&self.tokens, self.source, after) != "("
            || !self.probe_arrow_after_paren(after)
        {
            return None;
        }
        Some(self.parse_arrow_function(start_idx, false))
    }

    fn generic_arrow_after_async(&self) -> bool {
        if !self.at_ident("async") || !self.at_punct_at(1, "<") {
            return false;
        }
        let Some(after) = skip_type_args_tokens(&self.tokens, self.source, self.pos + 1) else {
            return false;
        };
        token_text_at(&self.tokens, self.source, after) == "("
            && self.probe_arrow_after_paren(after)
    }

    fn skip_balanced_jsx_or_angle(&mut self) {
        if !self.at_punct("<") {
            return;
        }
        let start = self.peek(0).span.start;
        let mut depth = 0i32;
        let mut steps = 0usize;
        while !self.halted && !self.at_eof() && steps < 4096 {
            let token = self.peek(0);
            let text = self.token_text(token);
            if token.kind == TokenKind::Punct {
                if text == "<" {
                    depth += 1;
                } else if text == ">" {
                    depth -= 1;
                    self.bump();
                    if depth <= 0 {
                        return;
                    }
                    steps += 1;
                    continue;
                } else if text == "{" {
                    self.skip_group("{", "}");
                    steps += 1;
                    continue;
                }
            }
            self.bump();
            steps += 1;
        }
        let _ = start;
    }
}
