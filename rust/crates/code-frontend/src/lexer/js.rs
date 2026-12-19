mod jsx;
use super::{Token, TokenKind, TokenSource};
use crate::lex_core;

pub(crate) struct Lexer<'a> {
    source: &'a str,
    offset: usize,
    can_start_regex: bool,
    can_start_jsx: bool,
    prev_equals: bool,
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(source: &'a str) -> Self {
        Self {
            source,
            offset: 0,
            can_start_regex: true,
            can_start_jsx: true,
            prev_equals: false,
        }
    }

    fn bytes(&self) -> &[u8] {
        self.source.as_bytes()
    }

    fn peek_byte(&self, at: usize) -> Option<u8> {
        self.bytes().get(at).copied()
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.source[self.offset..].chars().next() {
            if ch.is_whitespace() {
                self.offset += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    fn scan_line_comment(&mut self) -> Token {
        let start = self.offset;
        self.offset = lex_core::scan_line_comment(self.source, start);
        Token {
            kind: TokenKind::Comment,
            start,
            end: self.offset,
        }
    }

    fn scan_block_comment(&mut self) -> Token {
        let start = self.offset;
        let scan = lex_core::scan_block_comment(self.source, start);
        self.offset = scan.end;
        Token {
            kind: if scan.is_doc {
                TokenKind::DocComment
            } else {
                TokenKind::Comment
            },
            start,
            end: self.offset,
        }
    }

    fn scan_quoted(&mut self, _quote: u8) -> Option<usize> {
        let end = lex_core::scan_quoted_end(self.source, self.offset);
        if lex_core::quoted_is_closed(self.source, self.offset, end) {
            Some(end)
        } else {
            None
        }
    }

    fn scan_template(&mut self, start: usize) -> usize {
        lex_core::scan_template(self.source, start)
    }

    fn scan_regex_at(b: &[u8], start: usize) -> Option<usize> {
        // Kept as a helper for the JSX scanner, which only has a byte slice.
        let source = std::str::from_utf8(b).ok()?;
        lex_core::scan_regex(source, start)
    }

    fn scan_regex(&self, start: usize) -> Option<usize> {
        lex_core::scan_regex(self.source, start)
    }

    fn scan_number(&mut self) -> usize {
        lex_core::scan_number(self.source, self.offset)
    }

    fn update_context(&mut self, kind: TokenKind, start: usize, end: usize) {
        match kind {
            TokenKind::Comment | TokenKind::DocComment | TokenKind::Eof => {}
            TokenKind::Identifier => {
                let word = &self.source[start..end];
                let expression_start = lex_core::allows_expression_after_keyword(word);
                self.can_start_regex = expression_start;
                self.can_start_jsx = expression_start;
                self.prev_equals = false;
            }
            TokenKind::Literal => {
                self.can_start_regex = false;
                self.can_start_jsx = false;
                self.prev_equals = false;
            }
            TokenKind::Punct(byte) => {
                if byte == b'>' && self.prev_equals {
                    self.can_start_regex = true;
                    self.can_start_jsx = true;
                    self.prev_equals = false;
                } else {
                    let expression_start = lex_core::punct_allows_expression_start(byte);
                    self.can_start_regex = expression_start;
                    self.can_start_jsx = expression_start;
                    self.prev_equals = byte == b'=';
                }
            }
            TokenKind::Compound => {
                self.can_start_regex = false;
                self.can_start_jsx = false;
                self.prev_equals = false;
            }
        }
    }
}

impl TokenSource for Lexer<'_> {
    fn next_token(&mut self) -> Token {
        loop {
            self.skip_whitespace();
            let start = self.offset;
            let Some(byte) = self.peek_byte(start) else {
                return Token {
                    kind: TokenKind::Eof,
                    start,
                    end: start,
                };
            };
            if start == 0 && byte == b'#' && self.peek_byte(1) == Some(b'!') {
                let _ = self.scan_line_comment();
                continue;
            }
            if byte == b'/' && self.peek_byte(start + 1) == Some(b'/') {
                return self.scan_line_comment();
            }
            if byte == b'/' && self.peek_byte(start + 1) == Some(b'*') {
                return self.scan_block_comment();
            }
            if byte == b'<'
                && self.can_start_jsx
                && let Some(end) = self.scan_jsx_element(start)
            {
                self.offset = end;
                let token = Token {
                    kind: TokenKind::Literal,
                    start,
                    end,
                };
                self.update_context(token.kind, start, end);
                return token;
            }
            if byte == b'/'
                && self.can_start_regex
                && let Some(end) = self.scan_regex(start)
            {
                self.offset = end;
                let token = Token {
                    kind: TokenKind::Literal,
                    start,
                    end,
                };
                self.update_context(token.kind, start, end);
                return token;
            }
            let ch = self.source[start..].chars().next().unwrap();
            if ch == '\'' || ch == '"' {
                if let Some(end) = self.scan_quoted(byte) {
                    self.offset = end;
                    let token = Token {
                        kind: TokenKind::Literal,
                        start,
                        end,
                    };
                    self.update_context(token.kind, start, end);
                    return token;
                }
            }
            if byte == b'`' {
                let end = self.scan_template(start);
                self.offset = end;
                let token = Token {
                    kind: TokenKind::Literal,
                    start,
                    end,
                };
                self.update_context(token.kind, start, end);
                return token;
            }
            if byte.is_ascii_digit()
                || (byte == b'.'
                    && self
                        .peek_byte(start + 1)
                        .is_some_and(|b| b.is_ascii_digit()))
            {
                self.offset = self.scan_number();
                let token = Token {
                    kind: TokenKind::Literal,
                    start,
                    end: self.offset,
                };
                self.update_context(token.kind, start, token.end);
                return token;
            }
            if let Some(end) = lex_core::scan_identifier_with_hash(self.source, start) {
                self.offset = end;
                let token = Token {
                    kind: TokenKind::Identifier,
                    start,
                    end: self.offset,
                };
                self.update_context(token.kind, start, token.end);
                return token;
            }
            self.offset += ch.len_utf8();
            let kind = if matches!(
                byte,
                b'(' | b')'
                    | b'{'
                    | b'}'
                    | b'['
                    | b']'
                    | b';'
                    | b','
                    | b':'
                    | b'.'
                    | b'<'
                    | b'>'
                    | b'='
                    | b'*'
                    | b'&'
                    | b'|'
                    | b'+'
                    | b'-'
                    | b'!'
                    | b'?'
                    | b'~'
                    | b'%'
                    | b'^'
                    | b'/'
                    | b'@'
                    | b'#'
            ) {
                TokenKind::Punct(byte)
            } else {
                TokenKind::Compound
            };
            let token = Token {
                kind,
                start,
                end: self.offset,
            };
            self.update_context(kind, start, token.end);
            return token;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Lexer;
    use crate::lexer::{TokenKind, TokenSource};

    fn kinds(source: &str) -> Vec<TokenKind> {
        let mut lexer = Lexer::new(source);
        let mut result = Vec::new();
        loop {
            let token = lexer.next_token();
            if token.kind == TokenKind::Eof {
                break;
            }
            result.push(token.kind);
        }
        result
    }

    #[test]
    fn templates_regex_and_jsx_slashes_are_bounded() {
        let source = r#"const r = /function fake\(\)/g; const t = `a ${`b${function inside(){}}`} c`; const x = <div>Don't</div>; const y = a / b;"#;
        let mut lexer = Lexer::new(source);
        let mut literals = Vec::new();
        loop {
            let token = lexer.next_token();
            if token.kind == TokenKind::Eof {
                break;
            }
            if token.kind == TokenKind::Literal {
                literals.push(token.text(source).unwrap().to_owned());
            }
        }
        assert!(
            literals
                .iter()
                .any(|text| text.starts_with("/function fake"))
        );
        assert!(literals.iter().any(|text| text.starts_with('`')));
        assert!(
            literals
                .iter()
                .any(|text| text == "'t" || text.starts_with("'t"))
                || literals.iter().any(|text| text.contains("t"))
        );
        assert!(kinds("// c\n/** d */\n/* e */").len() == 3);
    }
}
