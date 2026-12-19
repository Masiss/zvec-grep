//! Shared JS/TS lexical scanning primitives.
//!
//! Both tokenization adapters (streaming outline tokens and grouped deep-fact
//! tokens) call these routines for source-level lexical units. Context policy,
//! token grouping, comment emission and diagnostics remain adapter-specific.

use unicode_ident::{is_xid_continue, is_xid_start};

/// Punctuation sequences recognized as one deep-fact token.
pub const MULTI_PUNCT: &[&str] = &[
    ">>>=", ">>=", "<<=", ">>>", "===", "!==", "**=", "&&=", "||=", "??=", "...", "=>", "==", "!=",
    "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
    "**", "<<", ">>", "::",
];

/// Keywords after which an expression (and therefore a regex or JSX element)
/// can start. Shared lexical grammar across both tokenization adapters.
#[must_use]
#[inline]
pub fn allows_expression_after_keyword(word: &str) -> bool {
    matches!(
        word,
        "return"
            | "case"
            | "throw"
            | "typeof"
            | "void"
            | "delete"
            | "in"
            | "of"
            | "new"
            | "yield"
            | "await"
            | "else"
            | "do"
            | "instanceof"
    )
}

/// Scan a Unicode identifier without `#` support. Returns the exclusive end.
#[must_use]
#[inline]
pub fn scan_identifier(source: &str, start: usize) -> Option<usize> {
    scan_identifier_impl(source, start, false)
}

/// Scan an identifier including the private-name `#` prefix form.
#[must_use]
#[inline]
pub fn scan_identifier_with_hash(source: &str, start: usize) -> Option<usize> {
    scan_identifier_impl(source, start, true)
}

#[inline]
fn scan_identifier_impl(source: &str, start: usize, allow_hash: bool) -> Option<usize> {
    let bytes = source.as_bytes();
    if start >= bytes.len() || !source.is_char_boundary(start) {
        return None;
    }
    let mut i = start;
    if allow_hash && bytes[start] == b'#' {
        i += 1;
        if i >= bytes.len() || !source.is_char_boundary(i) {
            return None;
        }
        let next = bytes[i];
        if !(next == b'_' || next == b'$' || next.is_ascii_alphabetic() || next >= 128) {
            return None;
        }
    }
    let first = source[i..].chars().next()?;
    if !(first == '_' || first == '$' || is_xid_start(first)) {
        return None;
    }
    i += first.len_utf8();
    while i < bytes.len() {
        if !source.is_char_boundary(i) {
            break;
        }
        let next = source[i..].chars().next()?;
        if next == '_'
            || next == '$'
            || is_xid_continue(next)
            || next == '\u{200c}'
            || next == '\u{200d}'
        {
            i += next.len_utf8();
        } else {
            break;
        }
    }
    Some(i)
}

/// Scan a quoted JS string. Returns the exclusive end, stopping at an
/// unescaped newline or EOF just like the deep-fact lexer.
#[must_use]
#[inline]
pub fn scan_quoted_end(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let Some(&quote) = bytes.get(start) else {
        return start;
    };
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = (i + 2).min(bytes.len()),
            b'\n' | b'\r' => return i,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// Whether a quoted scan ending at `end` found its closing quote.
#[must_use]
#[inline]
pub fn quoted_is_closed(source: &str, start: usize, end: usize) -> bool {
    let bytes = source.as_bytes();
    end > start + 1 && end <= bytes.len() && bytes.get(end - 1) == bytes.get(start)
}

/// Scan a numeric literal starting at its first digit (or leading dot).
#[must_use]
#[inline]
pub fn scan_number(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut p = (start + 1).min(len);
    while p < len {
        let byte = bytes[p];
        if byte.is_ascii_alphanumeric()
            || byte == b'_'
            || byte == b'.'
            || ((byte == b'+' || byte == b'-') && matches!(bytes.get(p - 1), Some(b'e' | b'E')))
        {
            p += 1;
        } else {
            break;
        }
    }
    p
}

/// Scan a regex literal starting at `/`, including flags.
#[must_use]
pub fn scan_regex(source: &str, start: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = start + 1;
    if i >= len || matches!(bytes[i], b'/' | b'*' | b'\n') {
        return None;
    }
    let mut in_class = false;
    while i < len {
        match bytes[i] {
            b'\\' => i = (i + 2).min(len),
            b'\n' | b'\r' => return None,
            b']' if in_class => {
                in_class = false;
                i += 1;
            }
            b'[' if !in_class => {
                in_class = true;
                i += 1;
            }
            b'/' if !in_class => {
                i += 1;
                while i < len && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                return Some(i);
            }
            _ => i += 1,
        }
    }
    None
}

/// Find the closing `}` of a template interpolation `${ ... }` starting at
/// `start` (just after `${`). Returns the byte index of `}`.
#[must_use]
pub fn scan_template_interpolation_end(source: &str, start: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = start;
    let mut depth = 1usize;
    let mut regex_ok = true;
    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && !matches!(bytes[i], b'\n' | b'\r') {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if b == b'/' && regex_ok {
            if let Some(end) = scan_regex(source, i) {
                i = end;
                regex_ok = false;
                continue;
            }
        }
        if b == b'\'' || b == b'"' {
            i = scan_quoted_end(source, i);
            regex_ok = false;
            continue;
        }
        if b == b'`' {
            i = scan_template(source, i);
            regex_ok = false;
            continue;
        }
        if b == b'{' {
            depth += 1;
            i += 1;
            regex_ok = true;
            continue;
        }
        if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
            i += 1;
            regex_ok = false;
            continue;
        }
        if let Some(end) = scan_identifier(source, i) {
            let word = &source[i..end];
            regex_ok = matches!(
                word,
                "return"
                    | "throw"
                    | "case"
                    | "delete"
                    | "void"
                    | "typeof"
                    | "new"
                    | "in"
                    | "of"
                    | "instanceof"
                    | "yield"
                    | "await"
                    | "else"
                    | "do"
                    | "if"
                    | "while"
                    | "for"
                    | "switch"
                    | "catch"
                    | "finally"
                    | "try"
            );
            i = end;
            continue;
        }
        if b.is_ascii_digit() {
            i = scan_number(source, i);
            regex_ok = false;
            continue;
        }
        if (b == b'+' && i + 1 < len && bytes[i + 1] == b'+')
            || (b == b'-' && i + 1 < len && bytes[i + 1] == b'-')
        {
            i += 2;
            regex_ok = false;
            continue;
        }
        regex_ok = matches!(
            b,
            b'(' | b'['
                | b','
                | b';'
                | b':'
                | b'='
                | b'+'
                | b'-'
                | b'*'
                | b'/'
                | b'%'
                | b'&'
                | b'|'
                | b'^'
                | b'!'
                | b'~'
                | b'?'
                | b'<'
                | b'>'
        );
        i += 1;
    }
    None
}

/// Scan a template literal from its opening backtick to its exclusive end.
#[must_use]
#[inline]
pub fn scan_template(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = start + 1;
    while i < len {
        match bytes[i] {
            b'\\' => i = (i + 2).min(len),
            b'`' => return i + 1,
            b'$' if i + 1 < len && bytes[i + 1] == b'{' => {
                if let Some(close) = scan_template_interpolation_end(source, i + 2) {
                    i = close + 1;
                } else {
                    return len;
                }
            }
            _ => i += 1,
        }
    }
    len
}

/// Scan a line comment starting at `//`, excluding the newline.
#[must_use]
#[inline]
pub fn scan_line_comment(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let mut i = start;
    while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
        i += 1;
    }
    i
}

/// Result of scanning a block comment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockCommentScan {
    pub end: usize,
    pub is_doc: bool,
    pub closed: bool,
    pub has_line_break: bool,
}

/// Scan a block comment starting at `/*`.
#[must_use]
pub fn scan_block_comment(source: &str, start: usize) -> BlockCommentScan {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let is_doc = bytes.get(start + 2) == Some(&b'*') && bytes.get(start + 3) != Some(&b'/');
    let mut i = (start + 2).min(len);
    let mut has_line_break = false;
    while i + 1 < len {
        let b = bytes[i];
        if b == b'\n' || b == b'\r' {
            has_line_break = true;
        }
        if b == b'*' && bytes[i + 1] == b'/' {
            return BlockCommentScan {
                end: i + 2,
                is_doc,
                closed: true,
                has_line_break,
            };
        }
        i += 1;
    }
    // Match both existing lexers' unclosed-comment normalization to EOF.
    if i < len && (bytes[i] == b'\n' || bytes[i] == b'\r') {
        has_line_break = true;
    }
    BlockCommentScan {
        end: len,
        is_doc,
        closed: false,
        has_line_break,
    }
}

/// Scan one punctuation sequence, honoring deep grouped operators first.
#[must_use]
#[inline]
pub fn scan_punct_group(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let len = bytes.len();
    if let Some(rest) = source.get(start..) {
        for op in MULTI_PUNCT {
            if rest.starts_with(op) {
                return start + op.len();
            }
        }
    }
    if start < len && source.is_char_boundary(start) {
        let width = source[start..].chars().next().map_or(1, char::len_utf8);
        (start + width).min(len).max((start + 1).min(len))
    } else {
        (start + 1).min(len)
    }
}

/// Find template interpolation ranges within a template token span.
#[must_use]
pub fn template_interpolation_spans(
    source: &str,
    token_start: usize,
    token_end: usize,
) -> Vec<(usize, usize)> {
    let end = token_end.min(source.len());
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = token_start.saturating_add(1);
    while i < end {
        match bytes[i] {
            b'\\' => i = (i + 2).min(end),
            b'$' if i + 1 < end && bytes[i + 1] == b'{' => {
                let inner_start = i + 2;
                match scan_template_interpolation_end(source, inner_start) {
                    Some(close) if close < end => {
                        out.push((inner_start, close));
                        i = close + 1;
                    }
                    _ => break,
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// Expression-start punctuation classification used by the outline JS lexer.
#[must_use]
#[inline]
pub fn punct_allows_expression_start(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b'['
            | b'{'
            | b','
            | b';'
            | b':'
            | b'='
            | b'!'
            | b'?'
            | b'&'
            | b'|'
            | b'+'
            | b'-'
            | b'*'
            | b'%'
            | b'^'
            | b'~'
            | b'@'
            | b'/'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_scanners_cover_edge_cases() {
        assert_eq!(scan_identifier("alpha9", 0), Some(6));
        assert_eq!(scan_identifier_with_hash("#private", 0), Some(8));
        assert_eq!(scan_identifier("#1", 0), None);
        assert_eq!(scan_quoted_end("'a\\'b' + x", 0), 6);
        assert!(quoted_is_closed("'a\\'b'", 0, 6));
        assert_eq!(scan_template("`a ${`b`} c`", 0), 12);
        assert_eq!(scan_regex("/a[b/]c/gi + x", 0), Some(10));
        assert_eq!(scan_number("0x1f + 1", 0), 4);
        assert_eq!(scan_punct_group("a => b", 2), 4);
        assert_eq!(scan_template_interpolation_end("{x:1} }", 0), Some(6));
        assert_eq!(scan_template_interpolation_end("x + 1}", 0), Some(5));
    }
}
