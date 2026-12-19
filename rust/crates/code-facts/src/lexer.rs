use crate::types::{DiagnosticFact, DiagnosticKind, Span};
use code_frontend::lex_core;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenKind {
    Ident,
    Number,
    String,
    Template,
    Regex,
    Punct,
    Eof,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub line_break_before: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LexOutput {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<DiagnosticFact>,
}

#[must_use]
pub fn tokenize(source: &str) -> LexOutput {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut tokens = Vec::new();
    let mut diagnostics = Vec::new();
    let mut i = 0usize;
    let mut line_break = false;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            if b == b'\n' || b == b'\r' {
                line_break = true;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i = lex_core::scan_line_comment(source, i);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let start = i;
            let scan = lex_core::scan_block_comment(source, i);
            line_break |= scan.has_line_break;
            i = scan.end;
            if !scan.closed {
                diagnostics.push(DiagnosticFact {
                    kind: DiagnosticKind::UnclosedDelimiter,
                    span: Span::new(
                        u32::try_from(start).unwrap_or(u32::MAX),
                        u32::try_from(len).unwrap_or(u32::MAX),
                    ),
                });
            }
            continue;
        }
        if b == b'\'' || b == b'"' {
            let start = i;
            i = lex_core::scan_quoted_end(source, i);
            let closed = lex_core::quoted_is_closed(source, start, i);
            if !closed {
                diagnostics.push(DiagnosticFact {
                    kind: DiagnosticKind::UnexpectedToken,
                    span: Span::new(
                        u32::try_from(start).unwrap_or(u32::MAX),
                        u32::try_from(i).unwrap_or(u32::MAX),
                    ),
                });
            }
            tokens.push(Token {
                kind: TokenKind::String,
                span: Span::new(
                    u32::try_from(start).unwrap_or(u32::MAX),
                    u32::try_from(i).unwrap_or(u32::MAX),
                ),
                line_break_before: std::mem::take(&mut line_break),
            });
            continue;
        }
        if b == b'`' {
            let start = i;
            let end = lex_core::scan_template(source, i);
            if end == len
                && !source[..]
                    .as_bytes()
                    .get(len.saturating_sub(1))
                    .is_some_and(|c| *c == b'`')
            {
                diagnostics.push(DiagnosticFact {
                    kind: DiagnosticKind::UnclosedDelimiter,
                    span: Span::new(
                        u32::try_from(start).unwrap_or(u32::MAX),
                        u32::try_from(len).unwrap_or(u32::MAX),
                    ),
                });
            }
            i = end;
            tokens.push(Token {
                kind: TokenKind::Template,
                span: Span::new(
                    u32::try_from(start).unwrap_or(u32::MAX),
                    u32::try_from(i).unwrap_or(u32::MAX),
                ),
                line_break_before: std::mem::take(&mut line_break),
            });
            continue;
        }
        if b == b'/'
            && regex_allowed(tokens.last().copied(), source)
            && let Some(end) = lex_core::scan_regex(source, i)
        {
            tokens.push(Token {
                kind: TokenKind::Regex,
                span: Span::new(
                    u32::try_from(i).unwrap_or(u32::MAX),
                    u32::try_from(end).unwrap_or(u32::MAX),
                ),
                line_break_before: std::mem::take(&mut line_break),
            });
            i = end;
            continue;
        }
        if (b == b'_' || b == b'$' || b.is_ascii_alphabetic() || b >= 0x80)
            && i < len
            && source.is_char_boundary(i)
        {
            if let Some(end) = lex_core::scan_identifier(source, i) {
                let start = i;
                i = end;
                tokens.push(Token {
                    kind: TokenKind::Ident,
                    span: Span::new(
                        u32::try_from(start).unwrap_or(u32::MAX),
                        u32::try_from(i).unwrap_or(u32::MAX),
                    ),
                    line_break_before: std::mem::take(&mut line_break),
                });
                continue;
            }
            if let Some(ch) = source[i..].chars().next() {
                if ch.is_whitespace() {
                    if matches!(ch, '\u{2028}' | '\u{2029}') {
                        line_break = true;
                    }
                    i += ch.len_utf8();
                    continue;
                }
            }
        }
        if b.is_ascii_digit() || (b == b'.' && i + 1 < len && bytes[i + 1].is_ascii_digit()) {
            let start = i;
            i = lex_core::scan_number(source, i);
            tokens.push(Token {
                kind: TokenKind::Number,
                span: Span::new(
                    u32::try_from(start).unwrap_or(u32::MAX),
                    u32::try_from(i).unwrap_or(u32::MAX),
                ),
                line_break_before: std::mem::take(&mut line_break),
            });
            continue;
        }
        let end = lex_core::scan_punct_group(source, i);
        tokens.push(Token {
            kind: TokenKind::Punct,
            span: Span::new(
                u32::try_from(i).unwrap_or(u32::MAX),
                u32::try_from(end).unwrap_or(u32::MAX),
            ),
            line_break_before: std::mem::take(&mut line_break),
        });
        i = end;
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(
            u32::try_from(len).unwrap_or(u32::MAX),
            u32::try_from(len).unwrap_or(u32::MAX),
        ),
        line_break_before: line_break,
    });
    LexOutput {
        tokens,
        diagnostics,
    }
}

impl Token {
    #[must_use]
    pub fn text(self, source: &str) -> &str {
        source
            .get(self.span.start as usize..self.span.end as usize)
            .unwrap_or("")
    }
}

fn regex_allowed(prev: Option<Token>, source: &str) -> bool {
    let Some(prev) = prev else {
        return true;
    };
    match prev.kind {
        TokenKind::Ident => lex_core::allows_expression_after_keyword(prev.text(source)),
        TokenKind::Number | TokenKind::String | TokenKind::Template | TokenKind::Regex => false,
        TokenKind::Punct => !matches!(prev.text(source), ")" | "]" | "}" | "++" | "--"),
        TokenKind::Eof => true,
    }
}

/// Return byte spans of `${...}` expression interiors inside a template token.
#[must_use]
pub fn template_interpolations(source: &str, span: Span) -> Vec<Span> {
    lex_core::template_interpolation_spans(source, span.start as usize, span.end as usize)
        .into_iter()
        .map(|(start, end)| {
            Span::new(
                u32::try_from(start).unwrap_or(u32::MAX),
                u32::try_from(end).unwrap_or(u32::MAX),
            )
        })
        .collect()
}
