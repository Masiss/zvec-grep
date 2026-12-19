use crate::lexer::TokenKind;
use crate::sink::EventSink;
use crate::types::*;

use super::Parser;

struct ExportedDecl {
    names: Vec<Span>,
    span: Span,
}

impl<'a, 's, S: EventSink> Parser<'a, 's, S> {
    pub(crate) fn parse_import_decl(&mut self) {
        if self.outline_mode || !self.caps.needs_identity() {
            self.skip_to_end_of_statement();
            return;
        }
        self.bump(); // import
        if self.peek(0).kind == TokenKind::String {
            self.bump();
            self.skip_semicolon();
            return;
        }
        if self.at_ident("type") && !self.at_punct_at(1, ",") && !self.at_ident_at(1, "from") {
            self.skip_to_end_of_statement();
            return;
        }
        let mut specs: Vec<(Span, Span, ImportKind)> = Vec::new();
        if self.peek(0).kind == TokenKind::Ident && !self.at_ident("from") {
            let local = self.bump().span;
            specs.push((local, local, ImportKind::Default));
            self.eat_punct(",");
        }
        if self.eat_punct("*") {
            if self.eat_ident("as") {
                if self.peek(0).kind == TokenKind::Ident {
                    let local = self.bump().span;
                    specs.push((local, local, ImportKind::Namespace));
                } else {
                    self.diag(DiagnosticKind::UnexpectedToken, self.peek(0).span);
                }
            }
        } else if self.at_punct("{") {
            self.bump();
            while !self.halted && !self.at_eof() && !self.at_punct("}") {
                let before = self.pos;
                if self.eat_punct(",") {
                    continue;
                }
                if self.at_ident("type")
                    && matches!(self.peek(1).kind, TokenKind::Ident | TokenKind::String)
                    && !self.at_ident_at(1, "as")
                {
                    self.bump();
                    self.skip_import_specifier();
                } else if let Some(imported) = self.parse_module_name_span() {
                    let mut local = imported;
                    if self.eat_ident("as") {
                        if let Some(alias) = self.parse_module_name_span() {
                            local = alias;
                        } else {
                            self.diag(DiagnosticKind::UnexpectedToken, self.peek(0).span);
                        }
                    }
                    specs.push((local, imported, ImportKind::Named));
                    self.skip_import_specifier();
                } else {
                    self.skip_import_specifier();
                }
                if self.at_punct(",") {
                    self.bump();
                }
                if self.pos == before {
                    self.bump();
                }
            }
            self.eat_punct("}");
        }
        let mut module = Span::new(0, 0);
        if self.eat_ident("from") {
            if let Some(span) = self.parse_module_name_span() {
                module = span;
            } else {
                self.diag(DiagnosticKind::UnexpectedToken, self.peek(0).span);
            }
        }
        for (local, imported, kind) in specs {
            self.emit_import(local, imported, module, kind);
        }
        self.skip_semicolon();
    }

    fn skip_import_specifier(&mut self) {
        while !self.halted && !self.at_eof() && !self.at_punct(",") && !self.at_punct("}") {
            self.bump();
        }
    }

    fn parse_module_name_span(&mut self) -> Option<Span> {
        let token = self.peek(0);
        match token.kind {
            TokenKind::String => {
                self.bump();
                Some(super::types::interior_string_span(self.source, token.span))
            }
            TokenKind::Ident => {
                self.bump();
                Some(token.span)
            }
            _ => None,
        }
    }

    pub(crate) fn parse_export_statement(&mut self, decl_ctx: bool) {
        let export_start_idx = self.pos;
        if self.outline_mode {
            self.parse_export_outline(decl_ctx, export_start_idx);
            return;
        }
        let export_start = self.peek(0).span.start;
        self.bump(); // export
        if self.at_punct("@") {
            self.skip_decorators();
        }
        if self.at_ident("import") {
            self.skip_to_end_of_statement();
            return;
        }
        if self.at_ident("default") {
            let default_kw = self.bump();
            if self.starts_exported_declaration() {
                let Some(decl) = self.parse_exported_declaration(decl_ctx) else {
                    self.skip_semicolon();
                    return;
                };
                let local = decl.names.first().copied();
                let span = Span::new(export_start, self.previous_end());
                self.emit_export(Some(default_kw.span), local, true, span);
            } else {
                let mut expr = self.parse_expression();
                let local = expr.ident_span;
                self.flush_read(&mut expr);
                self.skip_semicolon();
                let span = Span::new(export_start, self.previous_end());
                self.emit_export(Some(default_kw.span), local, true, span);
            }
            return;
        }
        if self.at_punct("{") {
            self.parse_export_list(export_start);
            return;
        }
        if self.at_punct("*") {
            self.bump();
            let mut exported = None;
            if self.eat_ident("as")
                && let Some(span) = self.parse_module_name_span()
            {
                exported = Some(span);
            }
            if self.eat_ident("from") {
                let _ = self.parse_module_name_span();
            }
            self.skip_semicolon();
            let span = Span::new(export_start, self.previous_end());
            self.emit_export(exported, None, false, span);
            return;
        }
        if self.at_punct("=") {
            self.bump();
            let _ = self.parse_expression();
            self.skip_semicolon();
            return;
        }
        if self.at_ident("type") && (self.at_punct_at(1, "{") || self.at_punct_at(1, "*")) {
            self.skip_to_end_of_statement();
            return;
        }
        if let Some(decl) = self.parse_exported_declaration(decl_ctx) {
            for name in &decl.names {
                self.emit_export(Some(*name), Some(*name), false, decl.span);
            }
        } else {
            self.skip_semicolon();
        }
    }

    fn parse_export_outline(&mut self, decl_ctx: bool, export_start_idx: usize) {
        self.bump(); // export
        if self.at_punct("@") {
            self.skip_decorators();
        }
        if self.at_ident("import") {
            self.skip_to_end_of_statement();
            return;
        }
        if self.at_ident("default") {
            self.bump();
            if self.starts_exported_declaration() {
                let _ = self.parse_exported_declaration(decl_ctx);
            } else {
                self.skip_to_end_of_statement();
            }
            return;
        }
        if self.at_punct("{") || self.at_punct("*") || self.at_punct("=") {
            self.skip_to_end_of_statement();
            return;
        }
        if self.at_ident("type") && (self.at_punct_at(1, "{") || self.at_punct_at(1, "*")) {
            self.skip_to_end_of_statement();
            return;
        }
        if self.parse_exported_declaration(decl_ctx).is_none() {
            let _ = export_start_idx;
            self.skip_to_end_of_statement();
        }
    }

    fn parse_export_list(&mut self, export_start: u32) {
        self.bump(); // {
        let mut specs: Vec<(Span, Span)> = Vec::new();
        while !self.halted && !self.at_eof() && !self.at_punct("}") {
            let before = self.pos;
            if self.eat_punct(",") {
                continue;
            }
            if self.at_ident("type")
                && matches!(self.peek(1).kind, TokenKind::Ident | TokenKind::String)
            {
                self.bump();
                self.skip_export_specifier();
                continue;
            }
            if let Some(local) = self.parse_module_name_span() {
                let mut exported = local;
                if self.eat_ident("as")
                    && let Some(name) = self.parse_module_name_span()
                {
                    exported = name;
                }
                specs.push((local, exported));
            }
            self.skip_export_specifier();
            if self.at_punct(",") {
                self.bump();
            }
            if self.pos == before {
                self.bump();
            }
        }
        self.eat_punct("}");
        let mut from = false;
        if self.eat_ident("from") {
            from = true;
            let _ = self.parse_module_name_span();
        }
        self.skip_semicolon();
        let whole_span = Span::new(export_start, self.previous_end());
        for (local, exported) in specs {
            self.emit_export(
                Some(exported),
                if from { None } else { Some(local) },
                false,
                if from {
                    whole_span
                } else {
                    Span::new(local.start, exported.end)
                },
            );
        }
    }

    fn skip_export_specifier(&mut self) {
        while !self.halted && !self.at_eof() && !self.at_punct(",") && !self.at_punct("}") {
            self.bump();
        }
    }

    fn starts_exported_declaration(&self) -> bool {
        self.at_ident("function")
            || (self.at_ident("async") && self.at_ident_at(1, "function"))
            || self.at_ident("class")
            || (self.at_ident("abstract") && self.at_ident_at(1, "class"))
            || self.at_ident("interface")
            || self.at_ident("type")
            || self.at_ident("enum")
            || (self.at_ident("const") && self.at_ident_at(1, "enum"))
            || (self.at_ident("namespace") && matches!(self.peek(1).kind, TokenKind::Ident))
            || (self.at_ident("module")
                && matches!(self.peek(1).kind, TokenKind::Ident | TokenKind::String))
            || self.at_ident("declare")
            || self.at_ident("const")
            || self.at_ident("let")
            || self.at_ident("var")
    }

    fn parse_exported_declaration(&mut self, decl_ctx: bool) -> Option<ExportedDecl> {
        if self.at_ident("declare") {
            self.bump();
            if self.at_ident("global") {
                self.bump();
                if self.at_punct("{") {
                    self.skip_group("{", "}");
                } else {
                    self.skip_semicolon();
                }
                return None;
            }
            return self.parse_exported_declaration(decl_ctx);
        }
        if self.at_ident("const") && !self.at_ident_at(1, "enum") {
            let start_idx = self.pos;
            let (span, _) = self.scan_statement_span_and_end(start_idx);
            let names = self.parse_var_statement(decl_ctx, true);
            return Some(ExportedDecl { names, span });
        }
        if self.at_ident("let") || self.at_ident("var") {
            let start_idx = self.pos;
            let (span, _) = self.scan_statement_span_and_end(start_idx);
            let names = self.parse_var_statement(decl_ctx, true);
            return Some(ExportedDecl { names, span });
        }
        if self.at_ident("type") && !self.at_punct_at(1, "{") && !self.at_punct_at(1, "*") {
            let start_idx = self.pos;
            let (span, _) = self.scan_type_alias_span(start_idx);
            let name = self.parse_type_alias_decl(decl_ctx, start_idx);
            return name.map(|name| ExportedDecl {
                names: vec![name],
                span,
            });
        }
        let start_idx = self.pos;
        let declaration_span = if self.at_ident("function")
            || (self.at_ident("async") && self.at_ident_at(1, "function"))
            || self.at_ident("class")
            || (self.at_ident("abstract") && self.at_ident_at(1, "class"))
            || self.at_ident("interface")
            || self.at_ident("enum")
            || (self.at_ident("const") && self.at_ident_at(1, "enum"))
            || (self.at_ident("namespace") && matches!(self.peek(1).kind, TokenKind::Ident))
            || (self.at_ident("module")
                && matches!(self.peek(1).kind, TokenKind::Ident | TokenKind::String))
        {
            Some(self.scan_declaration_body(start_idx).0)
        } else {
            None
        }?;
        let name = if self.at_ident("function")
            || (self.at_ident("async") && self.at_ident_at(1, "function"))
        {
            self.parse_function_decl(decl_ctx, start_idx)
        } else if self.at_ident("abstract") || self.at_ident("class") {
            self.parse_class_decl(decl_ctx, start_idx)
        } else if self.at_ident("interface") {
            self.parse_interface_decl(decl_ctx, start_idx)
        } else if self.at_ident("enum") || (self.at_ident("const") && self.at_ident_at(1, "enum")) {
            self.parse_enum_decl(decl_ctx, start_idx)
        } else if (self.at_ident("namespace") && matches!(self.peek(1).kind, TokenKind::Ident))
            || (self.at_ident("module")
                && matches!(self.peek(1).kind, TokenKind::Ident | TokenKind::String))
        {
            self.parse_namespace_decl(decl_ctx, start_idx)
        } else {
            self.skip_statement_from_public(start_idx);
            None
        };
        Some(ExportedDecl {
            names: name.into_iter().collect(),
            span: declaration_span,
        })
    }

    fn skip_statement_from_public(&mut self, start_idx: usize) {
        let (_, end_idx) = self.scan_statement_span_and_end(start_idx);
        self.pos = end_idx.min(self.tokens.len());
    }
}
