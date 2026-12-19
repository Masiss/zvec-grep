use crate::SymbolKind;
use crate::lexer::{Cursor, Token, TokenKind, js::Lexer};
use crate::{Declaration, Diagnostic, DiagnosticKind, ParseResult, ScopeId, TextRange};

mod members;

struct Parser<'a> {
    source: &'a str,
    cursor: Cursor<Lexer<'a>>,
    result: ParseResult,
    scopes: Vec<ScopeId>,
    pending_doc: Option<(usize, usize)>,
    last_end: usize,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            cursor: Cursor::new(Lexer::new(source)),
            result: ParseResult::default(),
            scopes: Vec::new(),
            pending_doc: None,
            last_end: 0,
        }
    }

    fn parse(mut self) -> ParseResult {
        self.items(false);
        self.result
    }

    fn peek(&mut self, index: usize) -> Token {
        self.cursor.peek(index)
    }

    fn bump(&mut self) -> Token {
        let token = self.cursor.bump();
        self.last_end = token.end;
        token
    }

    fn text(&self, token: Token) -> &'a str {
        self.source.get(token.start..token.end).unwrap_or("")
    }

    fn word_at(&mut self, index: usize) -> &'a str {
        let source = self.source;
        let token = self.peek(index);
        source.get(token.start..token.end).unwrap_or("")
    }

    fn is_punct(&mut self, byte: u8) -> bool {
        self.peek(0).kind == TokenKind::Punct(byte)
    }

    fn is_punct_at(&mut self, index: usize, byte: u8) -> bool {
        self.peek(index).kind == TokenKind::Punct(byte)
    }

    fn is_word(&mut self, word: &str) -> bool {
        let token = self.peek(0);
        token.kind == TokenKind::Identifier && self.text(token) == word
    }

    fn take_trivia(&mut self) -> bool {
        let token = self.peek(0);
        if !matches!(token.kind, TokenKind::Comment | TokenKind::DocComment) {
            return false;
        }
        self.bump();
        if token.kind == TokenKind::DocComment {
            self.pending_doc = Some(
                self.pending_doc
                    .map_or((token.start, token.end), |(start, _)| (start, token.end)),
            );
        } else {
            self.pending_doc = None;
        }
        true
    }

    fn trim_end(&self, mut end: usize) -> usize {
        while end > 0 && self.source.as_bytes()[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        end
    }

    fn line_break_between(&self, start: usize, end: usize) -> bool {
        self.source
            .as_bytes()
            .get(start..end)
            .is_some_and(|bytes| bytes.contains(&b'\n') || bytes.contains(&b'\r'))
    }

    fn unclosed(&mut self, start: usize, end: usize) {
        self.result.diagnostics.push(Diagnostic {
            range: TextRange::from_usize(start, end),
            kind: DiagnosticKind::UnclosedDelimiter,
        });
    }

    fn add(
        &mut self,
        kind: SymbolKind,
        name: Token,
        start: usize,
        signature_end: usize,
        end: usize,
        own_scope: bool,
    ) -> usize {
        let index = self.result.declarations.len();
        let end = end.max(start);
        let signature_end = self.trim_end(signature_end).min(end).max(start);
        self.result.declarations.push(Declaration {
            kind,
            name: TextRange::from_usize(name.start, name.end),
            range: TextRange::from_usize(start, end),
            signature: TextRange::from_usize(start, signature_end),
            parent_scope: self.scopes.last().copied(),
            own_scope: own_scope.then_some(ScopeId(index as u32)),
            documentation: self
                .pending_doc
                .take()
                .map(|(a, b)| TextRange::from_usize(a, b)),
        });
        index
    }

    fn items(&mut self, stop_at_brace: bool) -> usize {
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                if stop_at_brace {
                    self.unclosed(token.start, token.end);
                }
                return token.end;
            }
            if self.is_punct(b'}') {
                if stop_at_brace {
                    return self.bump().end;
                }
                self.bump();
                continue;
            }
            if self.is_punct(b';') {
                self.bump();
                continue;
            }
            if self.take_trivia() {
                continue;
            }
            let before = token.start;
            self.item();
            if self.peek(0).start == before && self.peek(0).kind != TokenKind::Eof {
                self.bump();
            }
        }
    }

    fn item(&mut self) {
        self.skip_decorators();
        let start = self.peek(0).start;
        let mut saw_export = false;
        loop {
            if self.take_trivia() {
                continue;
            }
            if self.is_word("export") {
                self.bump();
                saw_export = true;
                continue;
            }
            if self.is_word("default") && saw_export {
                self.bump();
                continue;
            }
            let next_token = self.peek(1);
            let is_global =
                next_token.kind == TokenKind::Identifier && self.text(next_token) == "global";
            if self.is_word("declare") && is_global && self.peek(2).kind == TokenKind::Punct(b'{') {
                self.bump();
                self.bump();
                self.bump();
                self.items(true);
                return;
            }
            if self.is_word("declare") || (self.is_word("abstract") && self.word_at(1) == "class") {
                self.bump();
                continue;
            }
            if self.is_word("async") && self.word_at(1) == "function" {
                self.bump();
                continue;
            }
            break;
        }
        let word = self.word_at(0).to_owned();
        match word.as_str() {
            "function" => self.function_decl(start),
            "class" => self.class_decl(start),
            "interface" => self.interface_decl(start),
            "enum" => self.enum_decl(start),
            "type" if self.is_punct_at(1, b'=') || self.peek(1).kind == TokenKind::Identifier => {
                self.type_alias(start)
            }
            "namespace" | "module" => self.module_decl(start),
            "const" if self.word_at(1) == "enum" => {
                self.bump();
                self.enum_decl(start)
            }
            "const" | "let" | "var" => self.variable_decl(start),
            "import" => self.skip_statement(),
            _ => self.skip_statement(),
        }
    }

    fn skip_decorators(&mut self) {
        while self.is_punct(b'@') {
            self.bump();
            if self.peek(0).kind == TokenKind::Identifier {
                self.bump();
            }
            while self.is_punct(b'.') {
                self.bump();
                if self.peek(0).kind == TokenKind::Identifier {
                    self.bump();
                }
            }
            if self.is_punct(b'(') {
                self.skip_group(b'(', b')');
            }
        }
    }

    fn skip_group(&mut self, open: u8, close: u8) -> usize {
        let first = self.peek(0);
        if first.kind != TokenKind::Punct(open) {
            return first.end;
        }
        self.bump();
        let mut depth = 1usize;
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                self.unclosed(first.start, token.end);
                return token.end;
            }
            self.bump();
            if token.kind == TokenKind::Punct(open) {
                depth += 1;
            } else if token.kind == TokenKind::Punct(close) {
                depth -= 1;
                if depth == 0 {
                    return token.end;
                }
            }
        }
    }

    fn skip_brace_body(&mut self) {
        let open = self.peek(0);
        if open.kind != TokenKind::Punct(b'{') {
            return;
        }
        self.bump();
        let mut depth = 1usize;
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                self.unclosed(open.start, token.end);
                return;
            }
            self.bump();
            if token.kind == TokenKind::Punct(b'{') {
                depth += 1;
            } else if token.kind == TokenKind::Punct(b'}') {
                depth -= 1;
                if depth == 0 {
                    return;
                }
            }
        }
    }

    fn skip_statement(&mut self) {
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        let mut previous = Token::EOF;
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                return;
            }
            if parens == 0 && brackets == 0 && braces == 0 {
                if token.kind == TokenKind::Punct(b';') {
                    self.bump();
                    return;
                }
                if token.kind == TokenKind::Punct(b'}') {
                    return;
                }
                if previous.kind != TokenKind::Eof
                    && self.line_break_between(previous.end, token.start)
                    && self.is_statement_starter(token)
                {
                    return;
                }
            }
            match token.kind {
                TokenKind::Punct(b'(') => parens += 1,
                TokenKind::Punct(b')') => parens = parens.saturating_sub(1),
                TokenKind::Punct(b'[') => brackets += 1,
                TokenKind::Punct(b']') => brackets = brackets.saturating_sub(1),
                TokenKind::Punct(b'{') => braces += 1,
                TokenKind::Punct(b'}') => braces = braces.saturating_sub(1),
                _ => {}
            }
            previous = self.bump();
        }
    }

    fn is_statement_starter(&self, token: Token) -> bool {
        token.kind == TokenKind::Identifier
            && crate::grammar::is_outline_statement_starter(self.text(token))
    }

    fn function_decl(&mut self, start: usize) {
        self.bump();
        if self.is_punct(b'*') {
            self.bump();
        }
        let name = if self.peek(0).kind == TokenKind::Identifier {
            Some(self.bump())
        } else {
            None
        };
        let (delimiter, sig_end) = self.scan_header();
        let (end, _) = self.finish_callable_tail(delimiter);
        if let Some(name) = name {
            self.add(SymbolKind::Function, name, start, sig_end, end, false);
        }
    }

    fn scan_header(&mut self) -> (Token, usize) {
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut angles = 0usize;
        let mut in_return_type = false;
        let mut expect_type_token = false;
        let mut sig_end = self.peek(0).start;
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                return (token, sig_end);
            }
            if parens == 0 && brackets == 0 {
                if token.kind == TokenKind::Punct(b'{') && in_return_type && expect_type_token {
                    self.skip_brace_body();
                    sig_end = self.last_end;
                    expect_type_token = false;
                    continue;
                }
                if matches!(token.kind, TokenKind::Punct(b'{' | b';' | b'}')) {
                    return (token, sig_end);
                }
            }
            let at_top_before = parens == 0 && brackets == 0;
            if at_top_before && token.kind == TokenKind::Punct(b':') && angles == 0 {
                in_return_type = true;
                expect_type_token = true;
            }
            match token.kind {
                TokenKind::Punct(b'(') => {
                    parens += 1;
                }
                TokenKind::Punct(b')') => {
                    parens = parens.saturating_sub(1);
                }
                TokenKind::Punct(b'[') => {
                    brackets += 1;
                }
                TokenKind::Punct(b']') => {
                    brackets = brackets.saturating_sub(1);
                }
                TokenKind::Punct(b'<') if at_top_before => {
                    angles += 1;
                }
                TokenKind::Punct(b'>') if at_top_before => {
                    angles = angles.saturating_sub(1);
                }
                _ => {}
            }
            if in_return_type && parens == 0 && brackets == 0 {
                match token.kind {
                    TokenKind::Identifier => {
                        let text = self.text(token);
                        let type_prefix = matches!(
                            text,
                            "readonly"
                                | "keyof"
                                | "typeof"
                                | "infer"
                                | "unique"
                                | "new"
                                | "abstract"
                                | "asserts"
                                | "is"
                                | "out"
                                | "in"
                                | "const"
                        );
                        if expect_type_token && !type_prefix {
                            expect_type_token = false;
                        }
                    }
                    TokenKind::Literal => {
                        expect_type_token = false;
                    }
                    TokenKind::Punct(b'|' | b'&' | b'=') => {
                        expect_type_token = true;
                    }
                    TokenKind::Punct(b'>') => {
                        expect_type_token = false;
                    }
                    TokenKind::Punct(b'<') => {
                        expect_type_token = true;
                    }
                    TokenKind::Punct(b',') if angles > 0 => {
                        expect_type_token = true;
                    }
                    TokenKind::Punct(b')' | b']') => {
                        expect_type_token = false;
                    }
                    _ => {}
                }
            }
            sig_end = self.bump().end;
        }
    }

    fn finish_callable_tail(&mut self, delimiter: Token) -> (usize, usize) {
        let mut end = delimiter.end;
        if delimiter.kind == TokenKind::Punct(b'{') {
            self.skip_brace_body();
            end = self.last_end;
        } else if delimiter.kind == TokenKind::Punct(b';') {
            self.bump();
            end = self.last_end;
        } else if delimiter.kind == TokenKind::Eof {
            self.unclosed(delimiter.start, delimiter.end);
        }
        (end, delimiter.end)
    }

    fn class_decl(&mut self, start: usize) {
        self.bump();
        let name = if self.peek(0).kind == TokenKind::Identifier
            && !matches!(self.word_at(0), "extends" | "implements")
        {
            Some(self.bump())
        } else {
            None
        };
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut sig_end = name.map_or(start, |name| name.end);
        let delimiter = loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof
                || (parens == 0
                    && brackets == 0
                    && matches!(token.kind, TokenKind::Punct(b'{' | b';' | b'}')))
            {
                break token;
            }
            match token.kind {
                TokenKind::Punct(b'(') => parens += 1,
                TokenKind::Punct(b')') => parens = parens.saturating_sub(1),
                TokenKind::Punct(b'[') => brackets += 1,
                TokenKind::Punct(b']') => brackets = brackets.saturating_sub(1),
                TokenKind::Punct(b'<') if parens == 0 && brackets == 0 => {
                    self.skip_angles();
                    sig_end = self.last_end;
                    continue;
                }
                _ => {}
            }
            self.bump();
            sig_end = self.last_end;
        };
        let Some(name) = name else {
            if delimiter.kind == TokenKind::Punct(b'{') {
                self.skip_brace_body();
            } else if delimiter.kind == TokenKind::Punct(b';') {
                self.bump();
            }
            return;
        };
        if delimiter.kind == TokenKind::Punct(b'{') {
            self.bump();
            let index = self.result.declarations.len();
            self.add(SymbolKind::Class, name, start, sig_end, self.last_end, true);
            self.scopes.push(ScopeId(index as u32));
            let end = self.members(false);
            self.scopes.pop();
            self.result.declarations[index].range = TextRange::from_usize(start, end);
        } else if delimiter.kind == TokenKind::Punct(b';') {
            let end = self.bump().end;
            self.add(SymbolKind::Class, name, start, sig_end, end, false);
        } else {
            self.add(
                SymbolKind::Class,
                name,
                start,
                sig_end,
                delimiter.end,
                false,
            );
        }
    }

    fn interface_decl(&mut self, start: usize) {
        self.bump();
        let name = if self.peek(0).kind == TokenKind::Identifier {
            Some(self.bump())
        } else {
            None
        };
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut sig_end = name.map_or(start, |name| name.end);
        let delimiter = loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof
                || (parens == 0
                    && brackets == 0
                    && matches!(token.kind, TokenKind::Punct(b'{' | b';' | b'}')))
            {
                break token;
            }
            match token.kind {
                TokenKind::Punct(b'(') => parens += 1,
                TokenKind::Punct(b')') => parens = parens.saturating_sub(1),
                TokenKind::Punct(b'[') => brackets += 1,
                TokenKind::Punct(b']') => brackets = brackets.saturating_sub(1),
                TokenKind::Punct(b'<') if parens == 0 && brackets == 0 => {
                    self.skip_angles();
                    sig_end = self.last_end;
                    continue;
                }
                _ => {}
            }
            self.bump();
            sig_end = self.last_end;
        };
        let Some(name) = name else {
            if delimiter.kind == TokenKind::Punct(b'{') {
                self.skip_brace_body();
            } else if delimiter.kind == TokenKind::Punct(b';') {
                self.bump();
            }
            return;
        };
        if delimiter.kind == TokenKind::Punct(b'{') {
            self.bump();
            let index = self.result.declarations.len();
            self.add(
                SymbolKind::Interface,
                name,
                start,
                sig_end,
                self.last_end,
                true,
            );
            self.scopes.push(ScopeId(index as u32));
            let end = self.members(true);
            self.scopes.pop();
            self.result.declarations[index].range = TextRange::from_usize(start, end);
        } else {
            let end = if delimiter.kind == TokenKind::Punct(b';') {
                self.bump().end
            } else {
                delimiter.end
            };
            self.add(SymbolKind::Interface, name, start, sig_end, end, false);
        }
    }

    fn enum_decl(&mut self, start: usize) {
        self.bump();
        let name = if self.peek(0).kind == TokenKind::Identifier {
            Some(self.bump())
        } else {
            None
        };
        let delimiter = loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof
                || matches!(token.kind, TokenKind::Punct(b'{' | b';' | b'}'))
            {
                break token;
            }
            self.bump();
        };
        let Some(name) = name else {
            if delimiter.kind == TokenKind::Punct(b'{') {
                self.skip_brace_body();
            }
            return;
        };
        let sig_end = self.last_end.max(name.end);
        if delimiter.kind == TokenKind::Punct(b'{') {
            self.bump();
            let index = self.result.declarations.len();
            self.add(SymbolKind::Enum, name, start, sig_end, self.last_end, true);
            self.scopes.push(ScopeId(index as u32));
            let end = self.enum_members();
            self.scopes.pop();
            self.result.declarations[index].range = TextRange::from_usize(start, end);
        } else {
            let end = if delimiter.kind == TokenKind::Punct(b';') {
                self.bump().end
            } else {
                delimiter.end
            };
            self.add(SymbolKind::Enum, name, start, sig_end, end, false);
        }
    }

    fn enum_members(&mut self) -> usize {
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                self.unclosed(token.start, token.end);
                return token.end;
            }
            if self.is_punct(b'}') {
                return self.bump().end;
            }
            if self.take_trivia() {
                continue;
            }
            let name = self.peek(0);
            if name.kind != TokenKind::Identifier && name.kind != TokenKind::Literal {
                self.bump();
                continue;
            }
            self.bump();
            let mut end = name.end;
            let mut parens = 0usize;
            let mut brackets = 0usize;
            let mut braces = 0usize;
            loop {
                let next = self.peek(0);
                if next.kind == TokenKind::Eof
                    || (parens == 0
                        && brackets == 0
                        && braces == 0
                        && matches!(next.kind, TokenKind::Punct(b',' | b'}')))
                {
                    break;
                }
                match next.kind {
                    TokenKind::Punct(b'(') => parens += 1,
                    TokenKind::Punct(b')') => parens = parens.saturating_sub(1),
                    TokenKind::Punct(b'[') => brackets += 1,
                    TokenKind::Punct(b']') => brackets = brackets.saturating_sub(1),
                    TokenKind::Punct(b'{') => braces += 1,
                    TokenKind::Punct(b'}') => braces = braces.saturating_sub(1),
                    _ => {}
                }
                end = self.bump().end;
            }
            self.add(SymbolKind::Value, name, name.start, end, end, false);
            if self.is_punct(b',') {
                self.bump();
            }
        }
    }

    fn type_alias(&mut self, start: usize) {
        self.bump();
        let name = if self.peek(0).kind == TokenKind::Identifier {
            Some(self.bump())
        } else {
            None
        };
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        let mut angles = 0usize;
        let mut previous = Token::EOF;
        let mut end = self.last_end;
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                break;
            }
            if parens == 0 && brackets == 0 && braces == 0 && angles == 0 {
                if token.kind == TokenKind::Punct(b';') {
                    end = self.bump().end;
                    break;
                }
                if token.kind == TokenKind::Punct(b'}') {
                    break;
                }
                if previous.kind != TokenKind::Eof
                    && self.line_break_between(previous.end, token.start)
                    && self.is_statement_starter(token)
                {
                    break;
                }
            }
            match token.kind {
                TokenKind::Punct(b'(') => parens += 1,
                TokenKind::Punct(b')') => parens = parens.saturating_sub(1),
                TokenKind::Punct(b'[') => brackets += 1,
                TokenKind::Punct(b']') => brackets = brackets.saturating_sub(1),
                TokenKind::Punct(b'{') => braces += 1,
                TokenKind::Punct(b'}') => braces = braces.saturating_sub(1),
                TokenKind::Punct(b'<') => angles += 1,
                TokenKind::Punct(b'>') => angles = angles.saturating_sub(1),
                _ => {}
            }
            previous = self.bump();
            end = previous.end;
        }
        if let Some(name) = name {
            self.add(SymbolKind::Alias, name, start, end, end, false);
        }
    }

    fn module_decl(&mut self, start: usize) {
        self.bump();
        let mut name_token: Option<Token> = None;
        let mut header_end = self.last_end;
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof
                || matches!(token.kind, TokenKind::Punct(b'{' | b';' | b'}'))
            {
                break;
            }
            if token.kind == TokenKind::Identifier || token.kind == TokenKind::Literal {
                if let Some(first) = name_token {
                    name_token = Some(Token {
                        kind: TokenKind::Identifier,
                        start: first.start,
                        end: token.end,
                    });
                } else {
                    name_token = Some(token);
                }
            }
            header_end = self.bump().end;
        }
        let Some(name) = name_token else {
            self.skip_statement();
            return;
        };
        if self.is_punct(b'{') {
            let open = self.bump();
            let index = self.result.declarations.len();
            self.add(
                SymbolKind::Module,
                name,
                start,
                header_end.max(open.start),
                open.end,
                true,
            );
            self.scopes.push(ScopeId(index as u32));
            let end = self.items(true);
            self.scopes.pop();
            self.result.declarations[index].range = TextRange::from_usize(start, end);
        } else if self.is_punct(b';') {
            let end = self.bump().end;
            self.add(SymbolKind::Module, name, start, header_end, end, false);
        } else {
            self.add(
                SymbolKind::Module,
                name,
                start,
                header_end,
                self.last_end,
                false,
            );
        }
    }

    fn skip_angles(&mut self) {
        if !self.is_punct(b'<') {
            return;
        }
        let open = self.bump();
        let mut depth = 1usize;
        while depth > 0 {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                self.unclosed(open.start, token.end);
                return;
            }
            self.bump();
            match token.kind {
                TokenKind::Punct(b'<') => depth += 1,
                TokenKind::Punct(b'>') => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
}

pub(super) fn parse(source: &str) -> ParseResult {
    Parser::new(source).parse()
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
