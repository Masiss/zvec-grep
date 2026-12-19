//! Structural summaries of stored source, without reading current workspace files.

use std::path::Path;

use code_outline::{Declaration, Language as OutlineLanguage, SymbolKind};

use crate::domain::{Content, EntityMetadata, FileFormat, Language, SymbolType};

use super::adapter;

const MAX_CALLS: usize = 24;
const MAX_MEMBERS: usize = 32;
const MAX_LINE_CHARS: usize = 180;
const MAX_OUTLINE_CHARS: usize = 3_600;

pub(crate) fn code_outline(
    path: &Path,
    content: &Content,
    metadata: Option<&EntityMetadata>,
) -> Option<String> {
    let Some(EntityMetadata::Code(metadata)) = metadata else {
        return None;
    };
    let structural = matches!(
        metadata.symbol_type,
        Some(SymbolType::Class | SymbolType::Interface | SymbolType::Module)
    );
    if !structural && metadata.symbol_type != Some(SymbolType::Function) {
        return None;
    }
    let (Content::Code(source) | Content::Text(source)) = content else {
        return None;
    };
    let format = outline_format(path, metadata.language)?;
    let language = outline_language(format)?;
    let name = metadata.symbol_name.as_deref();
    let header = outline_header(source);
    if structural {
        let parsed = code_outline::parse_outline(source, language).ok()?;
        let target = find_declaration(&parsed.declarations, source, name)?;
        let members = collect_members(source, format, &parsed.declarations, target);
        let mut details = Vec::new();
        if !members.is_empty() {
            details.push("members:".to_owned());
            details.extend(members.into_iter().map(|member| format!("- {member}")));
        }
        let outline = if details.is_empty() {
            header
        } else {
            format!("{header}\n\n{}", details.join("\n"))
        };
        return Some(clip(outline.trim(), MAX_OUTLINE_CHARS));
    }
    let calls = collect_calls(source, format, name)?;
    if calls.is_empty() {
        return None;
    }
    let outline = format!("{header}\n\ncalls: {}", calls.join(", "));
    Some(clip(outline.trim(), MAX_OUTLINE_CHARS))
}

fn outline_format(path: &Path, language: Option<Language>) -> Option<FileFormat> {
    if let Some(language) = language {
        return Some(match language {
            Language::C => FileFormat::C,
            Language::Cpp => FileFormat::Cpp,
            Language::CSharp => FileFormat::CSharp,
            Language::Go => FileFormat::Go,
            Language::Java => FileFormat::Java,
            Language::JavaScript => FileFormat::JavaScript,
            Language::Python => FileFormat::Python,
            Language::Rust => FileFormat::Rust,
            Language::TypeScript => FileFormat::TypeScript,
        });
    }
    let formats = FileFormat::from_file_name(path.file_name()?);
    if formats.contains(&FileFormat::Cpp) {
        Some(FileFormat::Cpp)
    } else if formats
        .iter()
        .any(|format| matches!(format, FileFormat::Vue | FileFormat::Svelte))
    {
        // Component entities already contain extracted script source.
        Some(FileFormat::TypeScript)
    } else {
        formats
            .into_iter()
            .find(|format| outline_language(*format).is_some())
    }
}

fn outline_language(format: FileFormat) -> Option<OutlineLanguage> {
    Some(match format {
        FileFormat::C => OutlineLanguage::C,
        FileFormat::Cpp => OutlineLanguage::Cpp,
        FileFormat::CSharp => OutlineLanguage::CSharp,
        FileFormat::Go => OutlineLanguage::Go,
        FileFormat::Java => OutlineLanguage::Java,
        FileFormat::JavaScript => OutlineLanguage::JavaScript,
        FileFormat::Python => OutlineLanguage::Python,
        FileFormat::Rust => OutlineLanguage::Rust,
        FileFormat::TypeScript => OutlineLanguage::TypeScript,
        _ => return None,
    })
}

fn outline_header(source: &str) -> String {
    let mut header = Vec::new();
    for line in source.lines().take(24) {
        header.push(line);
        if line.contains('{') {
            break;
        }
    }
    clip(header.join("\n").trim(), 1_200)
}

fn find_declaration<'a>(
    declarations: &'a [Declaration],
    source: &str,
    name: Option<&str>,
) -> Option<usize> {
    let name = name?;
    declarations
        .iter()
        .position(|declaration| declaration.name.text(source).map(str::trim) == Some(name))
}

fn collect_members(
    source: &str,
    format: FileFormat,
    declarations: &[Declaration],
    target: usize,
) -> Vec<String> {
    let mut members = Vec::new();
    for declaration in declarations {
        if members.len() >= MAX_MEMBERS {
            break;
        }
        if declaration.parent_scope.map(code_outline::ScopeId::index) != Some(target as u32) {
            continue;
        }
        let name = declaration.name.text(source).unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        let kind = kind_name(declaration.kind);
        let Some(signature) = adapter::member_signature(source, format, declaration) else {
            members.push(format!("{kind} {name}"));
            continue;
        };
        let signature = clip(&one_line(&signature), MAX_LINE_CHARS);
        let member = if signature.is_empty() {
            format!("{kind} {name}")
        } else if !signature.contains(name) {
            format!("{kind} {name}: {signature}")
        } else {
            format!("{kind} {signature}")
        };
        members.push(member);
    }
    members
}

fn kind_name(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Module => "module",
        SymbolKind::Class => "class",
        SymbolKind::Interface => "interface",
        SymbolKind::Enum => "enum",
        SymbolKind::Function => "function",
        SymbolKind::Value => "value",
        SymbolKind::Alias => "alias",
    }
}

fn collect_calls(source: &str, format: FileFormat, name: Option<&str>) -> Option<Vec<String>> {
    if format == FileFormat::Python {
        let parsed = code_outline::parse_outline(source, OutlineLanguage::Python).ok()?;
        let target = find_declaration(&parsed.declarations, source, name)?;
        let declaration = parsed.declarations.get(target)?;
        let start = declaration.signature.end() as usize;
        let end = declaration.range.end() as usize;
        let region = source.get(start..end)?;
        return Some(scan_calls(region, format));
    }
    if format == FileFormat::Go {
        if !source.trim_start().starts_with("func ") {
            return None;
        }
        let body = find_body_open(source, format)?;
        let region = &source[body + 1..];
        return Some(scan_calls(region, format));
    }
    if source.contains("{") {
        let body = find_body_open(source, format)?;
        let region = &source[body + 1..];
        return Some(scan_calls(region, format));
    }
    if matches!(format, FileFormat::JavaScript | FileFormat::TypeScript) && source.contains("=>") {
        return Some(scan_calls(source, format));
    }
    None
}

fn find_body_open(source: &str, format: FileFormat) -> Option<usize> {
    let mut index = 0usize;
    while index < source.len() {
        let rest = &source[index..];
        let character = rest.chars().next()?;
        if let Some(length) = skip_string_or_comment(rest, source, index, format) {
            index += length;
            continue;
        }
        if character == '{' {
            return Some(index);
        }
        index += character.len_utf8();
    }
    // Fall back to a simple byte scan for sources where a comment/string
    // scanner cannot classify an exotic prefix.
    source.find('{')
}

fn scan_calls(region: &str, format: FileFormat) -> Vec<String> {
    let mut calls = Vec::new();
    let mut index = 0usize;
    let mut previous_word: Option<String> = None;
    while index < region.len() && calls.len() < MAX_CALLS {
        let rest = &region[index..];
        if let Some(length) = skip_string_or_comment(rest, region, index, format) {
            index += length;
            if matches!(rest.chars().next(), Some('/' | '#')) {
                previous_word = None;
            }
            continue;
        }
        let Some(character) = rest.chars().next() else {
            break;
        };
        if is_ident_start(character) {
            let chain_start = index;
            let Some((first_word, chain_end)) = parse_chain(region, index) else {
                index += character.len_utf8();
                continue;
            };
            let after_chain = skip_whitespace_and_comments(region, chain_end, format);
            let target = region.get(chain_start..chain_end).unwrap_or("");
            let target = one_line(target);
            if region[after_chain..].starts_with('(')
                && !is_skipped_call(&target, previous_word.as_deref())
                && !calls.iter().any(|call| call == &target)
            {
                calls.push(target.clone());
            }
            previous_word = Some(first_word);
            index = chain_end;
            continue;
        }
        if !character.is_whitespace() {
            previous_word = None;
            index += character.len_utf8();
        } else {
            index += character.len_utf8();
        }
    }
    calls
}

fn parse_chain(region: &str, start: usize) -> Option<(String, usize)> {
    let (first, mut end) = parse_identifier(region, start)?;
    loop {
        let after_ws = skip_whitespace_and_comments(region, end, FileFormat::Unknown);
        let rest = &region[after_ws..];
        let operator_len =
            if rest.starts_with("->") || rest.starts_with("::") || rest.starts_with("?.") {
                2
            } else if rest.starts_with('.') {
                1
            } else {
                break;
            };
        let next_start =
            skip_whitespace_and_comments(region, after_ws + operator_len, FileFormat::Unknown);
        let Some((_, next_end)) = parse_identifier(region, next_start) else {
            break;
        };
        end = next_end;
    }
    Some((first, end))
}

fn parse_identifier(region: &str, start: usize) -> Option<(String, usize)> {
    let mut iter = region[start..].char_indices();
    let (_, first) = iter.next()?;
    if !is_ident_start(first) {
        return None;
    }
    let mut end = start + first.len_utf8();
    for (offset, character) in iter {
        if is_ident_continue(character) {
            end = start + offset + character.len_utf8();
        } else {
            break;
        }
    }
    Some((region[start..end].to_owned(), end))
}

fn is_ident_start(character: char) -> bool {
    character.is_alphabetic() || matches!(character, '_' | '$')
}

fn is_ident_continue(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '$')
}

fn skip_whitespace_and_comments(input: &str, start: usize, format: FileFormat) -> usize {
    let mut index = start;
    loop {
        while index < input.len() {
            let rest = &input[index..];
            let character = rest.chars().next().unwrap_or('\0');
            if character.is_whitespace() {
                index += character.len_utf8();
            } else {
                break;
            }
        }
        let rest = &input[index..];
        if let Some(length) = skip_comment(rest, format) {
            index += length;
        } else {
            return index;
        }
    }
}

fn skip_comment(rest: &str, format: FileFormat) -> Option<usize> {
    if rest.starts_with("//") {
        return Some(rest.find('\n').unwrap_or(rest.len()));
    }
    if rest.starts_with("/*") {
        return Some(rest.find("*/").map_or(rest.len(), |offset| offset + 2));
    }
    if format == FileFormat::Python && rest.starts_with('#') {
        return Some(rest.find('\n').unwrap_or(rest.len()));
    }
    None
}

fn skip_string_or_comment(
    rest: &str,
    full: &str,
    index: usize,
    format: FileFormat,
) -> Option<usize> {
    if let Some(length) = skip_comment(rest, format) {
        return Some(length);
    }
    let bytes = rest.as_bytes();
    let first = *bytes.first()?;
    if format == FileFormat::Python && (rest.starts_with("\"\"\"") || rest.starts_with("'''")) {
        let triple = &rest[..3];
        return find_unescaped(rest, 3, triple).map(|end| end + 3);
    }
    if matches!(first, b'"' | b'\'') {
        let full_bytes = full.as_bytes();
        let mut end = index + 1;
        while end < full_bytes.len() {
            match full_bytes[end] {
                b'\\' => end += 2,
                byte if byte == first => return Some(end + 1 - index),
                _ => end += 1,
            }
        }
        return Some(full.len() - index);
    }
    if matches!(format, FileFormat::JavaScript | FileFormat::TypeScript) && first == b'`' {
        let full_bytes = full.as_bytes();
        let mut end = index + 1;
        while end < full_bytes.len() {
            match full_bytes[end] {
                b'\\' => end += 2,
                byte if byte == b'`' => return Some(end + 1 - index),
                _ => end += 1,
            }
        }
        return Some(full.len() - index);
    }
    None
}

fn find_unescaped(input: &str, start: usize, needle: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let needle = needle.as_bytes();
    let mut index = start;
    while index + needle.len() <= bytes.len() {
        if bytes[index] == b'\\' {
            index += 2;
            continue;
        }
        if &bytes[index..index + needle.len()] == needle {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn is_skipped_call(target: &str, previous_word: Option<&str>) -> bool {
    if matches!(
        previous_word,
        Some("function" | "def" | "fn" | "func" | "class" | "struct" | "interface" | "enum")
    ) {
        return true;
    }
    matches!(
        target,
        "this"
            | "super"
            | "if"
            | "for"
            | "while"
            | "switch"
            | "catch"
            | "return"
            | "sizeof"
            | "alignof"
            | "typeof"
            | "decltype"
            | "static_assert"
            | "function"
            | "class"
            | "struct"
            | "interface"
            | "enum"
            | "foreach"
            | "using"
            | "match"
            | "loop"
            | "with"
            | "assert"
    )
}

fn one_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_owned();
    }
    format!(
        "{}...",
        value
            .chars()
            .take(max.saturating_sub(3))
            .collect::<String>()
            .trim_end()
    )
}

#[cfg(test)]
mod tests;
