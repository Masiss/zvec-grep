use crate::lexer::TokenKind;
use crate::sink::EventSink;
use crate::types::*;

use super::Parser;

#[derive(Clone, Copy, Debug)]
pub(crate) struct PatternContext {
    pub(crate) bind_kind: BindingKind,
    pub(crate) external_var: bool,
    pub(crate) stmt_span: Span,
    pub(crate) function_id: Option<u32>,
}

impl<'a, 's, S: EventSink> Parser<'a, 's, S> {
    pub(crate) fn parse_binding_pattern(&mut self, ctx: &PatternContext) -> Vec<Span> {
        if self.halted {
            return Vec::new();
        }
        if !self.enter_depth() {
            return Vec::new();
        }
        let names = self.parse_binding_pattern_inner(ctx);
        self.leave_depth();
        names
    }

    fn parse_binding_pattern_inner(&mut self, ctx: &PatternContext) -> Vec<Span> {
        let mut names = Vec::new();
        if self.at_punct("{") {
            self.bump();
            while !self.halted && !self.at_eof() && !self.at_punct("}") {
                let before = self.pos;
                if self.eat_punct(",") {
                    continue;
                }
                if self.eat_punct("...") {
                    let mut nested = self.parse_binding_pattern(ctx);
                    names.append(&mut nested);
                    if !self.at_punct("}") && !self.at_punct(",") {
                        self.diag(DiagnosticKind::UnexpectedToken, self.peek(0).span);
                    }
                    continue;
                }
                if self.at_punct("[") {
                    self.bump();
                    if self.outline_mode {
                        self.skip_until_closing("]");
                    } else {
                        let _ = self.parse_expression();
                    }
                    self.eat_punct("]");
                    if self.eat_punct(":") {
                        let mut nested = self.parse_binding_pattern(ctx);
                        names.append(&mut nested);
                    }
                    self.parse_optional_pattern_default();
                } else {
                    let key = self.peek(0);
                    match key.kind {
                        TokenKind::Ident => {
                            self.bump();
                            if self.eat_punct(":") {
                                let mut nested = self.parse_binding_pattern(ctx);
                                names.append(&mut nested);
                                self.parse_optional_pattern_default();
                            } else {
                                self.emit_pattern_name(key.span, ctx);
                                names.push(key.span);
                                self.parse_optional_pattern_default();
                            }
                        }
                        TokenKind::String | TokenKind::Number => {
                            self.bump();
                            if self.eat_punct(":") {
                                let mut nested = self.parse_binding_pattern(ctx);
                                names.append(&mut nested);
                                self.parse_optional_pattern_default();
                            } else {
                                self.diag(DiagnosticKind::UnexpectedToken, key.span);
                            }
                        }
                        TokenKind::Punct if self.token_text(key) == ":" => {
                            self.bump();
                        }
                        _ => {
                            self.diag(DiagnosticKind::UnexpectedToken, key.span);
                            self.bump();
                        }
                    }
                }
                if self.at_punct(",") {
                    self.bump();
                }
                if self.pos == before {
                    self.bump();
                }
            }
            self.eat_punct("}");
        } else if self.at_punct("[") {
            self.bump();
            while !self.halted && !self.at_eof() && !self.at_punct("]") {
                let before = self.pos;
                if self.eat_punct(",") {
                    continue;
                }
                if self.eat_punct("...") {
                    let mut nested = self.parse_binding_pattern(ctx);
                    names.append(&mut nested);
                } else {
                    let mut nested = self.parse_binding_pattern(ctx);
                    names.append(&mut nested);
                    self.parse_optional_pattern_default();
                }
                if self.at_punct(",") {
                    self.bump();
                }
                if self.pos == before {
                    self.bump();
                }
            }
            self.eat_punct("]");
        } else {
            let token = self.peek(0);
            if token.kind == TokenKind::Ident && !is_reserved_binding_word(self.token_text(token)) {
                self.bump();
                self.emit_pattern_name(token.span, ctx);
                names.push(token.span);
            } else if token.kind == TokenKind::Ident {
                // Binding names like `default` can appear in destructuring
                // imports/exports; accept them as ordinary identifiers here.
                self.bump();
                self.emit_pattern_name(token.span, ctx);
                names.push(token.span);
            } else if !matches!(token.kind, TokenKind::Eof) {
                self.diag(DiagnosticKind::UnexpectedToken, token.span);
                if !matches!(self.token_text(token), "}" | "]" | ")" | "," | ";" | "=") {
                    self.bump();
                }
            }
        }
        names
    }

    fn parse_optional_pattern_default(&mut self) {
        if !self.eat_punct("=") {
            return;
        }
        if self.outline_mode {
            self.skip_expression_until_pattern_separator();
        } else {
            let _ = self.parse_expression();
        }
    }

    fn emit_pattern_name(&mut self, name: Span, ctx: &PatternContext) {
        if self.outline_mode {
            if ctx.external_var {
                let parent = self.current_decl_parent();
                self.emit_declaration(DeclarationKind::Variable, name, ctx.stmt_span, parent);
            }
            return;
        }
        let decl_span = match ctx.bind_kind {
            BindingKind::Param | BindingKind::Catch => name,
            _ => ctx.stmt_span,
        };
        let declaration_id = if ctx.external_var {
            let parent = self.current_decl_parent();
            Some(self.emit_declaration(DeclarationKind::Variable, name, ctx.stmt_span, parent))
        } else {
            None
        };
        self.emit_binding(
            name,
            ctx.bind_kind,
            decl_span,
            declaration_id,
            ctx.function_id,
        );
    }

    pub(crate) fn parse_assignment_pattern_target(&mut self) -> Span {
        if self.halted {
            return self.peek(0).span;
        }
        if !self.enter_depth() {
            return self.peek(0).span;
        }
        let span = self.parse_assignment_pattern_target_inner();
        self.leave_depth();
        span
    }

    fn parse_assignment_pattern_target_inner(&mut self) -> Span {
        if self.at_punct("(") {
            let open = self.bump();
            let inner = self.parse_assignment_pattern_target_inner();
            let close = if self.at_punct(")") {
                self.bump().span
            } else {
                self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
                inner
            };
            return Span::new(open.span.start, close.end.max(open.span.end));
        }
        if self.at_punct("{") {
            let open = self.bump();
            let mut end = open.span.end;
            while !self.halted && !self.at_eof() && !self.at_punct("}") {
                let before = self.pos;
                if self.eat_punct(",") {
                    continue;
                }
                if self.eat_punct("...") {
                    let _ = self.parse_assignment_target_item();
                    end = self.previous_end();
                    if self.at_punct(",") {
                        self.bump();
                    }
                    if self.pos == before {
                        self.bump();
                    }
                    continue;
                }
                if self.at_punct("[") {
                    self.bump();
                    let _ = self.parse_expression();
                    if self.at_punct("]") {
                        end = self.bump().span.end;
                    } else {
                        self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
                    }
                    if self.eat_punct(":") {
                        end = self.parse_assignment_pattern_target_inner().end.max(end);
                    } else if self.at_punct("=") {
                        self.bump();
                        let _ = self.parse_expression();
                        end = self.previous_end();
                    }
                } else {
                    let key = self.peek(0);
                    let is_key = matches!(
                        key.kind,
                        TokenKind::Ident | TokenKind::String | TokenKind::Number
                    );
                    if is_key {
                        self.bump();
                        if self.eat_punct(":") {
                            let span = self.parse_assignment_target_item();
                            end = span.end.max(self.previous_end()).max(end);
                            if self.eat_punct("=") {
                                let _ = self.parse_expression();
                                end = self.previous_end();
                            }
                        } else if key.kind == TokenKind::Ident {
                            self.emit_reference(key.span, AccessKind::Write);
                            end = key.span.end.max(end);
                            if self.eat_punct("=") {
                                let _ = self.parse_expression();
                                end = self.previous_end();
                            }
                        } else {
                            self.diag(DiagnosticKind::UnexpectedToken, key.span);
                        }
                    } else {
                        self.diag(DiagnosticKind::UnexpectedToken, key.span);
                        self.bump();
                    }
                }
                if self.at_punct(",") {
                    self.bump();
                }
                if self.pos == before {
                    self.bump();
                }
            }
            let close = if self.at_punct("}") {
                self.bump().span.end
            } else {
                self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
                end
            };
            return Span::new(open.span.start, close.max(open.span.end));
        }
        if self.at_punct("[") {
            let open = self.bump();
            let mut end = open.span.end;
            while !self.halted && !self.at_eof() && !self.at_punct("]") {
                let before = self.pos;
                if self.eat_punct(",") {
                    continue;
                }
                let _ = self.eat_punct("...");
                let span = self.parse_assignment_target_item();
                end = span.end.max(end);
                if self.eat_punct("=") {
                    let _ = self.parse_expression();
                    end = self.previous_end();
                }
                if self.at_punct(",") {
                    self.bump();
                }
                if self.pos == before {
                    self.bump();
                }
            }
            let close = if self.at_punct("]") {
                self.bump().span.end
            } else {
                self.diag(DiagnosticKind::UnclosedDelimiter, self.peek(0).span);
                end
            };
            return Span::new(open.span.start, close.max(open.span.end));
        }
        self.parse_assignment_target_item()
    }

    fn parse_assignment_target_item(&mut self) -> Span {
        if self.at_punct("{") || self.at_punct("[") {
            return self.parse_assignment_pattern_target_inner();
        }
        let mut info = self.parse_conditional();
        if let Some(ident) = info.pending_ident.take() {
            self.emit_reference(ident, AccessKind::Write);
            return ident;
        }
        self.flush_read(&mut info);
        info.span
    }

    pub(crate) fn parse_parameters(&mut self, function_id: Option<u32>) {
        if !self.at_punct("(") {
            return;
        }
        self.bump();
        while !self.halted && !self.at_eof() && !self.at_punct(")") {
            let before = self.pos;
            if self.at_punct("@") {
                self.skip_decorators();
            }
            loop {
                let is_modifier = self.peek(0).kind == TokenKind::Ident
                    && code_frontend::grammar::is_parameter_property_modifier(
                        self.token_text(self.peek(0)),
                    );
                if is_modifier {
                    let next = self.peek(1);
                    let used_as_name = next.kind == TokenKind::Punct
                        && matches!(self.token_text(next), ":" | "=" | "," | ")" | "?" | "!");
                    if used_as_name {
                        break;
                    }
                    self.bump();
                } else {
                    break;
                }
            }
            if self.at_ident("this") {
                self.bump();
                self.eat_punct("?");
                if self.at_punct(":") {
                    self.skip_type_annotation_until(&[",", ")", "="], None);
                }
                if self.eat_punct("=") {
                    let _ = self.parse_expression();
                }
                if self.at_punct(",") {
                    self.bump();
                }
                continue;
            }
            self.eat_punct("...");
            let ctx = PatternContext {
                bind_kind: BindingKind::Param,
                external_var: false,
                stmt_span: self.peek(0).span,
                function_id,
            };
            let names = self.parse_binding_pattern(&ctx);
            if names.is_empty() {
                // `this`-less malformed parameter: keep progress.
                if self.pos == before {
                    self.bump();
                }
            }
            self.eat_punct("?");
            if self.at_punct(":") {
                self.skip_type_annotation_until(&[",", ")", "="], None);
            }
            if self.eat_punct("=") {
                let _ = self.parse_expression();
            }
            if self.at_punct(",") || (!self.at_punct(")") && self.pos == before) {
                self.bump();
            }
        }
        self.eat_punct(")");
    }

    /// Consume `: type` up to a top-level stop token (or optional index limit).
    pub(crate) fn skip_type_annotation_until(&mut self, stops: &[&str], limit: Option<usize>) {
        self.eat_punct(":");
        let start_pos = self.pos;
        let mut angle = 0i32;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        while !self.halted && !self.at_eof() {
            if let Some(limit) = limit
                && self.pos >= limit
            {
                return;
            }
            let token = self.peek(0);
            let text = self.token_text(token);
            if angle <= 0
                && paren == 0
                && bracket == 0
                && brace == 0
                && self.pos > start_pos
                && token.line_break_before
                && token.kind == TokenKind::Ident
                && !matches!(
                    text,
                    "extends"
                        | "is"
                        | "in"
                        | "of"
                        | "keyof"
                        | "typeof"
                        | "readonly"
                        | "infer"
                        | "new"
                        | "abstract"
                        | "asserts"
                        | "satisfies"
                        | "as"
                        | "unique"
                )
                && self
                    .tokens
                    .get(self.pos.saturating_sub(1))
                    .is_some_and(|prev| {
                        matches!(
                            prev.kind,
                            TokenKind::String | TokenKind::Number | TokenKind::Template
                        ) || (prev.kind == TokenKind::Punct
                            && matches!(
                                self.token_text(*prev),
                                ")" | "]" | "}" | ">" | ">>" | ">>>"
                            ))
                            || (prev.kind == TokenKind::Ident
                                && !matches!(
                                    self.token_text(*prev),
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
            {
                return;
            }
            if angle <= 0 && paren == 0 && bracket == 0 && brace == 0 && stops.contains(&text) {
                return;
            }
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
                    ";" if paren == 0 && bracket == 0 && brace == 0 && angle <= 0 => return,
                    _ => {}
                }
            }
            self.bump();
        }
    }

    pub(crate) fn skip_angle_generics(&mut self) {
        if !self.at_punct("<") {
            return;
        }
        let mut depth = 0i32;
        while !self.halted && !self.at_eof() {
            let token = self.peek(0);
            let text = self.token_text(token);
            if token.kind == TokenKind::Punct {
                match text {
                    "<" => depth += 1,
                    ">" => depth -= 1,
                    ">>" => depth -= 2,
                    ">>>" => depth -= 3,
                    "(" | "[" | "{" => {
                        let (open, close) = match text {
                            "(" => ("(", ")"),
                            "[" => ("[", "]"),
                            _ => ("{", "}"),
                        };
                        self.skip_group(open, close);
                        if depth <= 0 {
                            return;
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            self.bump();
            if depth <= 0 {
                return;
            }
        }
    }

    pub(crate) fn skip_expression_until_pattern_separator(&mut self) {
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        while !self.halted && !self.at_eof() {
            let token = self.peek(0);
            let text = self.token_text(token);
            if token.kind == TokenKind::Punct {
                if paren == 0
                    && bracket == 0
                    && brace == 0
                    && matches!(text, "," | "}" | "]" | ")" | ";")
                {
                    return;
                }
                match text {
                    "(" => paren += 1,
                    ")" => paren = paren.saturating_sub(1),
                    "[" => bracket += 1,
                    "]" => bracket = bracket.saturating_sub(1),
                    "{" => brace += 1,
                    "}" => brace = brace.saturating_sub(1),
                    _ => {}
                }
            }
            self.bump();
        }
    }

    pub(crate) fn skip_until_closing(&mut self, close: &str) {
        let open = match close {
            "]" => "[",
            "}" => "{",
            ")" => "(",
            _ => return,
        };
        let mut depth = 0usize;
        while !self.halted && !self.at_eof() {
            if self.at_punct(open) {
                depth += 1;
            } else if self.at_punct(close) {
                if depth == 0 {
                    return;
                }
                depth -= 1;
            }
            self.bump();
        }
    }
}

fn is_reserved_binding_word(text: &str) -> bool {
    matches!(
        text,
        "if" | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "return"
            | "throw"
            | "try"
            | "catch"
            | "finally"
            | "new"
            | "delete"
            | "typeof"
            | "void"
            | "in"
            | "instanceof"
            | "class"
            | "function"
            | "const"
            | "let"
            | "var"
            | "import"
            | "export"
            | "extends"
            | "implements"
            | "interface"
            | "enum"
            | "true"
            | "false"
            | "null"
    )
}
