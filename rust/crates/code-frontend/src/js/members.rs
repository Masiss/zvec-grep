use super::Parser;
use crate::SymbolKind;
use crate::lexer::{Token, TokenKind};

impl<'a> Parser<'a> {
    pub(super) fn members(&mut self, interface: bool) -> usize {
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                self.unclosed(token.start, token.end);
                return token.end;
            }
            if self.is_punct(b'}') {
                return self.bump().end;
            }
            if self.is_punct(b';') || self.is_punct(b',') {
                self.bump();
                continue;
            }
            if self.take_trivia() {
                continue;
            }
            let before = token.start;
            self.member(interface);
            if self.peek(0).start == before && self.peek(0).kind != TokenKind::Eof {
                self.bump();
            }
        }
    }

    fn member(&mut self, interface: bool) {
        self.skip_decorators();
        let start = self.peek(0).start;
        let mut guarded = 0usize;
        loop {
            if guarded > 64 {
                break;
            }
            guarded += 1;
            if self.take_trivia() {
                continue;
            }
            let word = self.word_at(0).to_owned();
            let modifier = crate::grammar::is_member_modifier(word.as_str());
            if !modifier {
                break;
            }
            let next = self.peek(1);
            let modifier_context = match word.as_str() {
                "static" => {
                    next.kind != TokenKind::Punct(b'(')
                        && next.kind != TokenKind::Punct(b'=')
                        && next.kind != TokenKind::Punct(b';')
                        && next.kind != TokenKind::Punct(b':')
                }
                "get" | "set" => {
                    next.kind == TokenKind::Identifier
                        || next.kind == TokenKind::Literal
                        || next.kind == TokenKind::Punct(b'[')
                }
                "async" => {
                    next.kind == TokenKind::Identifier
                        || next.kind == TokenKind::Punct(b'*')
                        || next.kind == TokenKind::Punct(b'[')
                }
                _ => true,
            };
            if !modifier_context {
                break;
            }
            self.bump();
        }
        if self.is_punct(b'*') {
            self.bump();
        }
        if self.is_punct(b'{') {
            self.skip_brace_body();
            return;
        }
        if self.is_punct(b'[') {
            let name_start = self.peek(0).start;
            let end = self.skip_group(b'[', b']');
            if self.is_punct(b'(') || self.is_punct(b'<') {
                if self.is_punct(b'<') {
                    self.skip_angles();
                }
                let (delimiter, sig_end) = self.scan_header();
                let (end_range, _) = self.finish_callable_tail(delimiter);
                let name = Token {
                    kind: TokenKind::Identifier,
                    start: name_start,
                    end,
                };
                self.add(SymbolKind::Function, name, start, sig_end, end_range, false);
            } else if !interface {
                let (kind, name, end_range, sig_end) = self.scan_value(start, true);
                if let Some(name) = name {
                    self.add(kind, name, start, sig_end, end_range, false);
                }
            }
            return;
        }
        let name = self.peek(0);
        if !matches!(name.kind, TokenKind::Identifier | TokenKind::Literal) {
            self.skip_member_statement();
            return;
        }
        if matches!(name.kind, TokenKind::Literal) && !self.peek(1).accepts_member_tail() {
            self.skip_member_statement();
            return;
        }
        self.bump();
        while self.is_punct(b'?') || self.is_punct(b'!') {
            self.bump();
        }
        if self.is_punct(b'<') {
            self.skip_angles();
        }
        if self.is_punct(b'(') {
            let (delimiter, sig_end) = self.scan_header();
            let (end_range, _) = self.finish_callable_tail(delimiter);
            self.add(SymbolKind::Function, name, start, sig_end, end_range, false);
            return;
        }
        if self.is_punct(b'=') || self.is_punct(b':') || self.is_punct(b';') {
            let (kind, end_range, sig_end) = self.scan_field_tail(start, name, false);
            self.add(kind, name, start, sig_end, end_range, false);
            return;
        }
        if self.is_punct(b'}') {
            let end = self.peek(0).start;
            self.add(SymbolKind::Value, name, start, end, end, false);
            return;
        }
        self.skip_member_statement();
        let _ = interface;
    }

    fn skip_member_statement(&mut self) {
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        while self.peek(0).kind != TokenKind::Eof {
            let token = self.peek(0);
            if parens == 0
                && brackets == 0
                && braces == 0
                && matches!(token.kind, TokenKind::Punct(b';' | b'}' | b','))
            {
                if self.is_punct(b';') || self.is_punct(b',') {
                    self.bump();
                }
                return;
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
            self.bump();
        }
    }

    fn scan_field_tail(
        &mut self,
        start: usize,
        name: Token,
        stop_comma: bool,
    ) -> (SymbolKind, usize, usize) {
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        let mut angles = 0usize;
        let mut saw_equals = false;
        let mut top_arrow = false;
        let mut function_expr = false;
        let mut first_after_equals = true;
        let mut sig_end = name.end;
        let mut previous = name;
        let mut just_arrow = false;
        let mut end = name.end;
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
                if stop_comma && token.kind == TokenKind::Punct(b',') {
                    break;
                }
                if previous.end <= token.start
                    && self.line_break_between(previous.end, token.start)
                    && !just_arrow
                    && !self.is_continuation(previous)
                {
                    break;
                }
            }
            if token.kind == TokenKind::Punct(b'=')
                && self.peek(1).kind == TokenKind::Punct(b'>')
                && parens == 0
                && brackets == 0
                && braces == 0
                && angles == 0
                && saw_equals
            {
                self.bump();
                let arrow_end = self.bump().end;
                top_arrow = true;
                sig_end = arrow_end;
                end = arrow_end;
                previous = Token {
                    kind: TokenKind::Punct(b'>'),
                    start: arrow_end - 1,
                    end: arrow_end,
                };
                just_arrow = true;
                continue;
            }
            if parens == 0
                && brackets == 0
                && braces == 0
                && angles == 0
                && token.kind == TokenKind::Punct(b'=')
                && self.peek(1).kind != TokenKind::Punct(b'>')
            {
                saw_equals = true;
                first_after_equals = true;
                if token.start >= name.end {
                    // signature excludes the initializer assignment
                }
                self.bump();
                end = self.last_end;
                previous = token;
                just_arrow = false;
                continue;
            }
            if saw_equals && first_after_equals {
                let word = self.text(token);
                if token.kind == TokenKind::Identifier && (word == "function" || word == "class") {
                    if word == "function" {
                        function_expr = true;
                    }
                    first_after_equals = false;
                } else if !matches!(token.kind, TokenKind::Comment | TokenKind::DocComment) {
                    first_after_equals = false;
                }
            }
            match token.kind {
                TokenKind::Punct(b'(') => parens += 1,
                TokenKind::Punct(b')') => parens = parens.saturating_sub(1),
                TokenKind::Punct(b'[') => brackets += 1,
                TokenKind::Punct(b']') => brackets = brackets.saturating_sub(1),
                TokenKind::Punct(b'{') => braces += 1,
                TokenKind::Punct(b'}') => braces = braces.saturating_sub(1),
                TokenKind::Punct(b'<')
                    if parens == 0
                        && brackets == 0
                        && braces == 0
                        && (!saw_equals || {
                            let next = self.peek(1);
                            previous_allows_type_angles(
                                previous,
                                token,
                                next,
                                Some(self.text(previous)),
                            )
                        }) =>
                {
                    angles += 1
                }
                TokenKind::Punct(b'>')
                    if parens == 0
                        && brackets == 0
                        && braces == 0
                        && angles > 0
                        && !(previous.kind == TokenKind::Punct(b'=')
                            && previous.end == token.start) =>
                {
                    angles = angles.saturating_sub(1)
                }
                _ => {}
            }
            if !saw_equals && parens == 0 && brackets == 0 && braces == 0 && angles == 0 {
                sig_end = token.end;
            }
            if function_expr
                && parens == 0
                && brackets == 0
                && braces == 0
                && token.kind == TokenKind::Punct(b'{')
                && !top_arrow
            {
                sig_end = previous.end;
            }
            previous = self.bump();
            end = previous.end;
            just_arrow = false;
            if token.kind == TokenKind::Punct(b'=') && self.peek(0).kind == TokenKind::Punct(b'>') {
                just_arrow = false;
            }
        }
        let kind = if top_arrow || function_expr {
            SymbolKind::Function
        } else {
            SymbolKind::Value
        };
        let _ = start;
        (kind, end.max(name.end), sig_end.max(name.end))
    }

    fn scan_value(
        &mut self,
        start: usize,
        stop_comma: bool,
    ) -> (SymbolKind, Option<Token>, usize, usize) {
        let name = if self.peek(0).kind == TokenKind::Identifier {
            Some(self.bump())
        } else {
            None
        };
        let Some(name) = name else {
            let mut end = self.last_end;
            while self.peek(0).kind != TokenKind::Eof {
                let token = self.peek(0);
                if token.kind == TokenKind::Punct(b';') {
                    end = self.bump().end;
                    break;
                }
                if stop_comma && token.kind == TokenKind::Punct(b',') {
                    break;
                }
                if token.kind == TokenKind::Punct(b'}') {
                    break;
                }
                end = self.bump().end;
            }
            return (SymbolKind::Value, None, end, self.last_end);
        };
        while self.is_punct(b'?') || self.is_punct(b'!') {
            self.bump();
        }
        let next = self.peek(0);
        let line_break = self.line_break_between(name.end, next.start);
        if self.is_punct(b'(') && !line_break {
            let (delimiter, sig_end) = self.scan_header();
            let (end, _) = self.finish_callable_tail(delimiter);
            return (SymbolKind::Function, Some(name), end, sig_end);
        }
        if self.is_punct(b'=')
            || self.is_punct(b':')
            || self.is_punct(b';')
            || (stop_comma && !line_break)
        {
            let (kind, end, sig_end) = self.scan_field_tail(start, name, stop_comma);
            return (kind, Some(name), end, sig_end);
        }
        (
            SymbolKind::Value,
            Some(name),
            self.last_end.max(name.end),
            name.end,
        )
    }

    pub(super) fn variable_decl(&mut self, start: usize) {
        self.bump();
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                return;
            }
            if token.kind == TokenKind::Punct(b';') {
                self.bump();
                return;
            }
            if token.kind == TokenKind::Punct(b'}') {
                return;
            }
            if token.kind == TokenKind::Punct(b'{') || token.kind == TokenKind::Punct(b'[') {
                let mut bindings = Vec::new();
                self.binding_pattern(&mut bindings);
                let mut sig_end = self.trim_end(self.last_end);
                if !self.is_punct(b'=') {
                    if self.is_punct(b';')
                        || self.is_punct(b',')
                        || self.is_punct(b'}')
                        || self.peek(0).kind == TokenKind::Eof
                    {
                        if self.is_punct(b';') {
                            self.bump();
                        } else if self.is_punct(b',') {
                            self.bump();
                            continue;
                        }
                        return;
                    }
                    if self.scan_type_until_equals() {
                        sig_end = self.trim_end(self.last_end);
                    }
                }
                if !self.is_punct(b'=') {
                    if self.is_punct(b';') {
                        self.bump();
                    } else if self.is_punct(b',') {
                        self.bump();
                        continue;
                    }
                    return;
                }
                let (end, continue_next) = self.scan_binding_initializer();
                for binding in bindings {
                    self.add(SymbolKind::Value, binding, start, sig_end, end, false);
                }
                if continue_next {
                    continue;
                }
                return;
            }
            let (kind, name, end, sig_end) = self.scan_value(start, true);
            if let Some(name) = name {
                self.add(kind, name, start, sig_end, end, false);
            }
            if self.is_punct(b',') {
                self.bump();
                continue;
            }
            if self.is_punct(b';') {
                self.bump();
            }
            return;
        }
    }

    /// Parse a `{...}` / `[...]` binding pattern and collect only the bound
    /// identifier tokens in source order (not property keys or default
    /// expression identifiers). Returns the closing delimiter end.
    fn binding_pattern(&mut self, bindings: &mut Vec<Token>) -> usize {
        let open = self.peek(0);
        let close = match open.kind {
            TokenKind::Punct(b'{') => b'}',
            TokenKind::Punct(b'[') => b']',
            _ => return open.end,
        };
        self.bump();
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                self.unclosed(open.start, token.end);
                return token.end;
            }
            if matches!(token.kind, TokenKind::Comment | TokenKind::DocComment) {
                self.bump();
                continue;
            }
            if token.kind == TokenKind::Punct(close) {
                return self.bump().end;
            }
            if token.kind == TokenKind::Punct(b',') {
                self.bump();
                continue;
            }
            if self.is_ellipsis() {
                self.bump();
                self.bump();
                self.bump();
                self.binding_target(bindings);
                if self.is_punct(b'=') {
                    self.skip_binding_default(close);
                }
                continue;
            }
            if close == b'}' {
                if token.kind == TokenKind::Punct(b'[') {
                    self.skip_group(b'[', b']');
                    if self.is_punct(b':') {
                        self.bump();
                        self.binding_target(bindings);
                        if self.is_punct(b'=') {
                            self.skip_binding_default(close);
                        }
                    }
                    continue;
                }
                if token.kind == TokenKind::Identifier {
                    let key = self.bump();
                    if self.is_punct(b':') {
                        self.bump();
                        self.binding_target(bindings);
                        if self.is_punct(b'=') {
                            self.skip_binding_default(close);
                        }
                    } else {
                        bindings.push(key);
                        if self.is_punct(b'=') {
                            self.skip_binding_default(close);
                        }
                    }
                    continue;
                }
                // String/numeric property key or malformed token: consume it
                // and still recover a binding when followed by `:`.
                self.bump();
                if self.is_punct(b':') {
                    self.bump();
                    self.binding_target(bindings);
                    if self.is_punct(b'=') {
                        self.skip_binding_default(close);
                    }
                }
                continue;
            }
            self.binding_target(bindings);
            if self.is_punct(b'=') {
                self.skip_binding_default(close);
            }
        }
    }

    fn is_ellipsis(&mut self) -> bool {
        self.is_punct_at(0, b'.') && self.is_punct_at(1, b'.') && self.is_punct_at(2, b'.')
    }

    fn binding_target(&mut self, bindings: &mut Vec<Token>) {
        let token = self.peek(0);
        match token.kind {
            TokenKind::Punct(b'{') | TokenKind::Punct(b'[') => {
                self.binding_pattern(bindings);
            }
            TokenKind::Identifier => {
                bindings.push(self.bump());
            }
            TokenKind::Eof => {}
            _ => {
                // Keep malformed patterns progressing; nested delimiters are
                // skipped as a group so recovery does not double-index keys.
                if matches!(token.kind, TokenKind::Punct(b'(' | b'<' | b'{' | b'[')) {
                    match token.kind {
                        TokenKind::Punct(b'(') => {
                            self.skip_group(b'(', b')');
                        }
                        TokenKind::Punct(b'[') => {
                            self.skip_group(b'[', b']');
                        }
                        TokenKind::Punct(b'{') => {
                            self.skip_group(b'{', b'}');
                        }
                        _ => {
                            self.bump();
                        }
                    }
                } else {
                    self.bump();
                }
            }
        }
    }

    fn skip_binding_default(&mut self, pattern_close: u8) {
        self.bump(); // `=`
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                return;
            }
            if parens == 0
                && brackets == 0
                && braces == 0
                && (token.kind == TokenKind::Punct(pattern_close)
                    || matches!(token.kind, TokenKind::Punct(b',' | b';')))
            {
                return;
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
            self.bump();
        }
    }

    /// Consume a TypeScript type annotation between a binding pattern and its
    /// initializer `=`. Returns true when a top-level assignment `=` is found
    /// (left unconsumed), false when a statement terminator/brace is reached.
    fn scan_type_until_equals(&mut self) -> bool {
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        let mut angles = 0usize;
        loop {
            let token = self.peek(0);
            if token.kind == TokenKind::Eof {
                return false;
            }
            if parens == 0 && brackets == 0 && braces == 0 && angles == 0 {
                if token.kind == TokenKind::Punct(b'=')
                    && self.peek(1).kind != TokenKind::Punct(b'>')
                {
                    return true;
                }
                if matches!(token.kind, TokenKind::Punct(b';' | b',' | b'}')) {
                    return false;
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
            self.bump();
        }
    }

    fn scan_binding_initializer(&mut self) -> (usize, bool) {
        let equals = self.bump();
        let mut previous = equals;
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        let mut end = equals.end;
        loop {
            let next = self.peek(0);
            if next.kind == TokenKind::Eof {
                return (end, false);
            }
            if parens == 0 && brackets == 0 && braces == 0 {
                if next.kind == TokenKind::Punct(b';') {
                    return (self.bump().end, false);
                }
                if next.kind == TokenKind::Punct(b'}') {
                    return (end, false);
                }
                if next.kind == TokenKind::Punct(b',') {
                    self.bump();
                    return (end, true);
                }
                if previous.end <= next.start
                    && self.line_break_between(previous.end, next.start)
                    && !self.is_continuation(previous)
                {
                    return (end, false);
                }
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
            previous = self.bump();
            end = previous.end;
        }
    }

    fn is_continuation(&self, token: Token) -> bool {
        match token.kind {
            TokenKind::Punct(byte) => matches!(
                byte,
                b'=' | b':'
                    | b','
                    | b'.'
                    | b'('
                    | b'['
                    | b'{'
                    | b'+'
                    | b'-'
                    | b'*'
                    | b'/'
                    | b'%'
                    | b'&'
                    | b'|'
                    | b'^'
                    | b'?'
                    | b'<'
                    | b'@'
            ),
            _ => false,
        }
    }
}

trait TokenTail {
    fn accepts_member_tail(self) -> bool;
}

impl TokenTail for Token {
    fn accepts_member_tail(self) -> bool {
        matches!(
            self.kind,
            TokenKind::Punct(b':' | b'?' | b'!' | b'(' | b'<' | b'=' | b';')
        )
    }
}

fn previous_allows_type_angles(
    previous: Token,
    token: Token,
    next: Token,
    previous_text: Option<&str>,
) -> bool {
    match previous.kind {
        TokenKind::Identifier => {
            previous.end == token.start
                || (next.kind == TokenKind::Identifier
                    && matches!(previous_text, Some("async" | "function")))
        }
        TokenKind::Punct(b'=' | b'(' | b',') => next.kind == TokenKind::Identifier,
        _ => false,
    }
}
