use code_outline::{Declaration, DocumentationFragmentKind, ParseResult};

use crate::domain::FileFormat;

pub(super) fn normalize(
    source: &str,
    format: FileFormat,
    parsed: &ParseResult,
    declaration: &Declaration,
    index: usize,
    first_top_level: bool,
) -> Option<String> {
    if format == FileFormat::Rust {
        return normalize_rust(source, parsed, declaration, index, first_top_level);
    }
    let mut items = Vec::new();
    if let Some(range) = declaration.documentation {
        extract_comments(
            source,
            range.start() as usize,
            range.end() as usize,
            format,
            &mut items,
        );
    }
    if matches!(format, FileFormat::JavaScript | FileFormat::TypeScript) {
        if declaration.name.start() > declaration.range.start() {
            let mut wrapper_comments = Vec::new();
            extract_comments(
                source,
                declaration.range.start() as usize,
                declaration.name.start() as usize,
                format,
                &mut wrapper_comments,
            );
            for item in wrapper_comments {
                push_unique(&mut items, item);
            }
        }
        let mut before_comments = Vec::new();
        extract_immediately_preceding_comments(
            source,
            declaration.range.start() as usize,
            format,
            &mut before_comments,
        );
        for item in before_comments {
            push_unique(&mut items, item);
        }
    }
    join_items(items)
}

fn normalize_rust(
    source: &str,
    parsed: &ParseResult,
    declaration: &Declaration,
    index: usize,
    first_top_level: bool,
) -> Option<String> {
    let mut items = Vec::new();
    for fragment in &parsed.documentation_fragments {
        let owned = fragment.declaration_index == Some(index);
        let crate_level = fragment.declaration_index.is_none() && first_top_level;
        if !owned && !crate_level {
            continue;
        }
        let Some(raw) = fragment.range.text(source) else {
            continue;
        };
        let decoded = match fragment.kind {
            DocumentationFragmentKind::DocAttribute => decode_rust_doc_attribute(raw),
            DocumentationFragmentKind::InnerDoc if raw.trim_start().starts_with("#![") => {
                decode_rust_doc_attribute(raw)
            }
            DocumentationFragmentKind::OuterComment | DocumentationFragmentKind::InnerDoc => {
                Some(clean_comment_text(raw))
            }
        };
        if let Some(text) = decoded.filter(|text| !text.trim().is_empty()) {
            items.push((
                fragment.range.start() as usize,
                fragment.range.end() as usize,
                text,
            ));
        }
    }
    if let Some(range) = declaration.documentation {
        let mut comments = Vec::new();
        extract_comments(
            source,
            range.start() as usize,
            range.end() as usize,
            FileFormat::Rust,
            &mut comments,
        );
        for item in comments {
            if !items
                .iter()
                .any(|existing: &(usize, usize, String)| item.0 < existing.1 && existing.0 < item.1)
            {
                items.push(item);
            }
        }
    }
    join_items(items)
}

fn push_unique(items: &mut Vec<(usize, usize, String)>, item: (usize, usize, String)) {
    if !items
        .iter()
        .any(|existing| item.0 < existing.1 && existing.0 < item.1)
    {
        items.push(item);
    }
}

fn extract_immediately_preceding_comments(
    source: &str,
    before: usize,
    format: FileFormat,
    output: &mut Vec<(usize, usize, String)>,
) {
    let bytes = source.as_bytes();
    let mut cursor = before.min(bytes.len());
    loop {
        while cursor > 0 {
            let previous = source[..cursor].chars().next_back();
            match previous {
                Some(character) if character.is_whitespace() => {
                    cursor -= character.len_utf8();
                }
                _ => break,
            }
        }
        if cursor == 0 {
            return;
        }
        if source[..cursor].ends_with("*/") {
            let Some(start) = source[..cursor - 2].rfind("/*").map(|offset| offset) else {
                return;
            };
            extract_comments(source, start, cursor, format, output);
            cursor = start;
            continue;
        }
        if format != FileFormat::Python && source[..cursor].ends_with(|character| character != '\n')
        {
            let line_start = source[..cursor].rfind('\n').map_or(0, |offset| offset + 1);
            let line = &source[line_start..cursor];
            if line.trim_start().starts_with("//") {
                extract_comments(source, line_start, cursor, format, output);
                cursor = line_start;
                continue;
            }
        }
        return;
    }
}

fn join_items(mut items: Vec<(usize, usize, String)>) -> Option<String> {
    items.sort_by_key(|item| item.0);
    let joined = items
        .into_iter()
        .map(|(_, _, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    let joined = joined.trim();
    (!joined.is_empty()).then(|| joined.to_owned())
}

fn extract_comments(
    source: &str,
    start: usize,
    end: usize,
    format: FileFormat,
    output: &mut Vec<(usize, usize, String)>,
) {
    let Some(slice) = source.get(start..end) else {
        return;
    };
    let trimmed = slice.trim();
    if format == FileFormat::Python
        && (trimmed.starts_with("\"\"\"") || trimmed.starts_with("'''"))
        && trimmed.len() >= 6
    {
        let quote = &trimmed[..3];
        if let Some(inner) = trimmed
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            let cleaned = clean_docstring(inner);
            if !cleaned.is_empty() {
                output.push((start, end, cleaned));
                return;
            }
        }
    }
    let bytes = slice.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &slice[index..];
        if format == FileFormat::Python && rest.starts_with('#') {
            let line_end = rest.find('\n').map_or(slice.len(), |offset| index + offset);
            let raw = &slice[index..line_end];
            let text = clean_comment_text(raw);
            if !text.is_empty() {
                output.push((start + index, start + line_end, text));
            }
            index = line_end;
            continue;
        }
        if rest.starts_with("//") {
            let line_end = rest.find('\n').map_or(slice.len(), |offset| index + offset);
            let raw = &slice[index..line_end];
            let is_doc = raw.trim_start().starts_with("///");
            if format != FileFormat::CSharp || is_doc {
                let text = clean_comment_text(raw);
                if !text.is_empty() {
                    output.push((start + index, start + line_end, text));
                }
            }
            index = line_end;
            continue;
        }
        if rest.starts_with("/*") {
            let block_end = rest
                .find("*/")
                .map_or(slice.len(), |offset| index + offset + 2);
            let raw = &slice[index..block_end];
            let trimmed_raw = raw.trim_start();
            let is_doc = trimmed_raw.starts_with("/**");
            if format != FileFormat::CSharp || is_doc {
                let text = clean_comment_text(raw);
                if !text.is_empty() {
                    output.push((start + index, start + block_end, text));
                }
            }
            index = block_end;
            continue;
        }
        index += rest.chars().next().map_or(1, char::len_utf8);
    }
}

fn clean_docstring(inner: &str) -> String {
    let lines = inner.lines().map(str::trim).collect::<Vec<_>>();
    lines.join("\n").trim().to_owned()
}

pub(super) fn clean_comment_text(value: &str) -> String {
    let stripped = value
        .strip_prefix("/**")
        .or_else(|| value.strip_prefix("/*!"))
        .or_else(|| value.strip_prefix("/*"))
        .unwrap_or(value);
    let stripped = stripped.strip_suffix("*/").unwrap_or(stripped);
    stripped
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("//") {
                rest.strip_prefix(['/', '!']).unwrap_or(rest).trim_start()
            } else if let Some(rest) = trimmed.strip_prefix('#') {
                rest.trim_start()
            } else if let Some(rest) = trimmed.strip_prefix('*') {
                rest.trim_start()
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

fn decode_rust_doc_attribute(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let body = trimmed
        .strip_prefix("#![")
        .or_else(|| trimmed.strip_prefix("#["))?
        .strip_suffix(']')?;
    let rest = skip_rust_ws_and_comments(body)?;
    let rest = rest.strip_prefix("doc")?;
    if rest
        .chars()
        .next()
        .is_some_and(|character| character.is_alphanumeric() || matches!(character, '_' | ':'))
    {
        return None;
    }
    let rest = skip_rust_ws_and_comments(rest)?;
    let literal = rest.strip_prefix('=')?.trim();
    if literal.starts_with('r') {
        parse_rust_raw_string(literal)
    } else {
        decode_rust_string(literal)
    }
}

fn skip_rust_ws_and_comments(mut input: &str) -> Option<&str> {
    loop {
        input = input.trim_start();
        if input.starts_with("/*") {
            let end = input.find("*/")? + 2;
            input = &input[end..];
        } else if input.starts_with("//") {
            let end = input.find('\n').unwrap_or(input.len());
            input = &input[end..];
        } else {
            return Some(input);
        }
    }
}

fn parse_rust_raw_string(literal: &str) -> Option<String> {
    let rest = literal.strip_prefix('r')?;
    let hashes = rest
        .chars()
        .take_while(|character| *character == '#')
        .count();
    let rest = rest.get(hashes..)?.strip_prefix('"')?;
    let closing = format!("\"{}", "#".repeat(hashes));
    let content = rest.strip_suffix(&closing)?;
    Some(content.to_owned())
}

fn decode_rust_string(literal: &str) -> Option<String> {
    let mut chars = literal
        .strip_prefix('"')?
        .strip_suffix('"')?
        .chars()
        .peekable();
    let mut decoded = String::new();
    while let Some(character) = chars.next() {
        if character == '"' {
            return None;
        }
        if character != '\\' {
            decoded.push(character);
            continue;
        }
        match chars.next()? {
            'n' => decoded.push('\n'),
            'r' => decoded.push('\r'),
            't' => decoded.push('\t'),
            '0' => decoded.push('\0'),
            character @ ('\\' | '\'' | '"') => decoded.push(character),
            'x' => {
                let high = chars.next()?.to_digit(16)?;
                let low = chars.next()?.to_digit(16)?;
                let code = high * 16 + low;
                if code > 0x7f {
                    return None;
                }
                decoded.push(char::from_u32(code)?);
            }
            'u' => {
                if chars.next()? != '{' {
                    return None;
                }
                let mut digits = String::new();
                loop {
                    match chars.next()? {
                        '}' => break,
                        '_' => {}
                        character if character.is_ascii_hexdigit() && digits.len() < 6 => {
                            digits.push(character);
                        }
                        _ => return None,
                    }
                }
                decoded.push(char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?);
            }
            character @ ('\n' | '\r') => {
                if character == '\r' && chars.next()? != '\n' {
                    return None;
                }
                while chars
                    .next_if(|character| matches!(character, ' ' | '\t' | '\n' | '\r'))
                    .is_some()
                {}
            }
            _ => return None,
        }
    }
    Some(decoded)
}
