pub(crate) mod js;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TokenKind {
    Identifier,
    Literal,
    Comment,
    DocComment,
    Punct(u8),
    Compound,
    Eof,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) start: usize,
    pub(crate) end: usize,
}
impl Token {
    pub(crate) const EOF: Self = Self {
        kind: TokenKind::Eof,
        start: 0,
        end: 0,
    };
    #[cfg(test)]
    pub(crate) fn text(self, source: &str) -> Option<&str> {
        source.get(self.start..self.end)
    }
}
pub(crate) trait TokenSource {
    fn next_token(&mut self) -> Token;
}
pub(crate) struct Cursor<S: TokenSource> {
    source: S,
    buffered: [Option<Token>; 4],
    head: usize,
    len: usize,
}
impl<S: TokenSource> Cursor<S> {
    pub(crate) fn new(source: S) -> Self {
        Self {
            source,
            buffered: [None; 4],
            head: 0,
            len: 0,
        }
    }
    pub(crate) fn peek(&mut self, index: usize) -> Token {
        let target = index.min(3);
        while self.len <= target {
            let token = self.source.next_token();
            let slot = (self.head + self.len) % 4;
            self.buffered[slot] = Some(token);
            self.len += 1;
            if token.kind == TokenKind::Eof {
                break;
            }
        }
        if target < self.len {
            self.buffered[(self.head + target) % 4].unwrap_or(Token::EOF)
        } else {
            self.buffered[(self.head + self.len - 1) % 4].unwrap_or(Token::EOF)
        }
    }
    pub(crate) fn bump(&mut self) -> Token {
        let token = self.peek(0);
        if token.kind != TokenKind::Eof {
            self.buffered[self.head] = None;
            self.head = (self.head + 1) % 4;
            self.len -= 1;
        }
        token
    }
}
