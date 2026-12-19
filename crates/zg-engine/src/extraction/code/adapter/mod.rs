mod docs;
mod signature;

use std::collections::HashMap;

use code_outline::parse_outline;
use code_outline::{Declaration, Language as OutlineLanguage, ParseResult, SymbolKind};

use crate::domain::{FileFormat, Language, SymbolType};

pub(super) struct CodeRecord {
    pub kind: Option<SymbolType>,
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub signature: Option<String>,
    pub documentation: Option<String>,
    pub scope: Option<String>,
    pub language: Language,
    /// Byte range covered by this entity when computing C# source gaps.
    /// Namespaces use only their declaration header.
    pub coverage: Option<(usize, usize)>,
}

pub(super) fn member_signature(
    source: &str,
    format: FileFormat,
    declaration: &Declaration,
) -> Option<String> {
    let name = declaration.name.text(source)?.trim();
    signature::normalize(source, format, declaration, name)
}

pub(super) fn outline_language(format: FileFormat) -> Option<OutlineLanguage> {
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

pub(super) fn code_language(format: FileFormat) -> Option<Language> {
    Some(match format {
        FileFormat::C => Language::C,
        FileFormat::Cpp => Language::Cpp,
        FileFormat::CSharp => Language::CSharp,
        FileFormat::Go => Language::Go,
        FileFormat::Java => Language::Java,
        FileFormat::JavaScript => Language::JavaScript,
        FileFormat::Python => Language::Python,
        FileFormat::Rust => Language::Rust,
        FileFormat::TypeScript => Language::TypeScript,
        _ => return None,
    })
}

pub(super) fn parse(
    source: &str,
    format: FileFormat,
) -> Result<Option<ParseResult>, code_outline::ParseError> {
    let Some(language) = outline_language(format) else {
        return Ok(None);
    };
    parse_outline(source, language).map(Some)
}

pub(super) fn records(
    source: &str,
    format: FileFormat,
    parsed: &ParseResult,
    language: Language,
) -> Vec<CodeRecord> {
    let names = parsed
        .declarations
        .iter()
        .map(|declaration| normalized_name(source, declaration))
        .collect::<Vec<_>>();
    let first_top_level = parsed
        .declarations
        .iter()
        .position(|declaration| declaration.parent_scope.is_none());
    let mut range_counts: HashMap<(usize, usize), usize> = HashMap::new();
    let mut normalized_range_counts: HashMap<(usize, usize), usize> = HashMap::new();
    let mut alias_counts: HashMap<(usize, usize), usize> = HashMap::new();
    // JavaScript/TypeScript declarations can include a leading export prefix;
    // identity is based on the normalized source range, so count collisions after
    // that normalization as well. Bindings in destructuring patterns and several
    // declarators in one statement share the outline's full declaration range.
    if matches!(format, FileFormat::JavaScript | FileFormat::TypeScript) {
        for (declaration, name) in parsed.declarations.iter().zip(&names) {
            if name.is_empty() {
                continue;
            }
            let start = declaration.range.start() as usize;
            let end = declaration.range.end() as usize;
            let start = trim_export_prefix(source, start, end);
            *normalized_range_counts.entry((start, end)).or_default() += 1;
        }
    }
    for declaration in &parsed.declarations {
        if format == FileFormat::Cpp && declaration.kind == SymbolKind::Module {
            continue;
        }
        let range = (
            declaration.range.start() as usize,
            declaration.range.end() as usize,
        );
        *range_counts.entry(range).or_default() += 1;
        if declaration.kind == SymbolKind::Alias {
            *alias_counts.entry(range).or_default() += 1;
        }
    }
    let mut records = Vec::with_capacity(parsed.declarations.len());
    for (index, declaration) in parsed.declarations.iter().enumerate() {
        if format == FileFormat::Cpp && declaration.kind == SymbolKind::Module {
            continue;
        }
        let name = names[index].clone();
        if name.is_empty() {
            continue;
        }
        let scope = scope_path(source, parsed, &names, declaration.parent_scope);
        let kind = map_kind(format, declaration, source, &name);
        let raw_range = (
            declaration.range.start() as usize,
            declaration.range.end() as usize,
        );
        let duplicate_range = range_counts.get(&raw_range).copied().unwrap_or(0) > 1;
        if format == FileFormat::C
            && duplicate_range
            && (kind.is_none()
                || (alias_counts.get(&raw_range).copied().unwrap_or(0) > 0
                    && matches!(declaration.kind, SymbolKind::Class | SymbolKind::Enum)))
        {
            continue;
        }
        let signature = signature::normalize(source, format, declaration, &name);
        let documentation = docs::normalize(
            source,
            format,
            parsed,
            declaration,
            index,
            Some(index) == first_top_level,
        );
        let (start, end, coverage) = if format == FileFormat::CSharp
            && declaration.kind == SymbolKind::Module
        {
            (
                declaration.name.start() as usize,
                declaration.name.end() as usize,
                csharp_namespace_coverage(source, declaration),
            )
        } else {
            let mut start = declaration.range.start() as usize;
            let mut end = declaration.range.end() as usize;
            start = if matches!(format, FileFormat::JavaScript | FileFormat::TypeScript) {
                trim_export_prefix(source, start, end)
            } else {
                start
            };
            // Multiple variables/bindings in one declaration share the
            // outline's full declaration range. Narrow each name's range so
            // every entity has a unique identity and useful content.
            let range_count = if matches!(format, FileFormat::JavaScript | FileFormat::TypeScript) {
                normalized_range_counts
                    .get(&(start, end))
                    .copied()
                    .unwrap_or(0)
            } else {
                range_counts.get(&(start, end)).copied().unwrap_or(0)
            };
            if range_count > 1
                && matches!(
                    format,
                    FileFormat::C
                        | FileFormat::CSharp
                        | FileFormat::Go
                        | FileFormat::Java
                        | FileFormat::JavaScript
                        | FileFormat::TypeScript
                )
            {
                (start, end) = narrow_declarator_range(source, format, declaration, start, end);
            }
            (start, end, None)
        };
        records.push(CodeRecord {
            kind,
            name,
            start,
            end,
            signature,
            documentation,
            scope,
            language,
            coverage,
        });
    }
    records
}

fn normalized_name(source: &str, declaration: &Declaration) -> String {
    let raw = declaration.name.text(source).unwrap_or("").trim();
    if declaration.kind == SymbolKind::Function && raw.starts_with("operator ") {
        let rest = raw["operator ".len()..].trim();
        if rest
            .chars()
            .all(|character| !character.is_ascii_alphanumeric() && character != '_')
        {
            return format!("operator{rest}");
        }
    }
    raw.to_owned()
}

fn scope_path(
    source: &str,
    parsed: &ParseResult,
    names: &[String],
    parent: Option<code_outline::ScopeId>,
) -> Option<String> {
    let mut parts = Vec::new();
    let mut current = parent;
    let mut guard = 0usize;
    while let Some(scope) = current {
        guard += 1;
        if guard > parsed.declarations.len() + 1 {
            break;
        }
        let index = scope.index() as usize;
        let name = names.get(index)?;
        if !name.is_empty() {
            parts.push(name.clone());
        }
        current = parsed.declarations.get(index)?.parent_scope;
        let _ = source;
    }
    parts.reverse();
    (!parts.is_empty()).then(|| parts.join("::"))
}

fn map_kind(
    format: FileFormat,
    declaration: &Declaration,
    source: &str,
    name: &str,
) -> Option<SymbolType> {
    let kind = match declaration.kind {
        SymbolKind::Module => SymbolType::Module,
        SymbolKind::Class => SymbolType::Class,
        SymbolKind::Interface => SymbolType::Interface,
        SymbolKind::Enum => SymbolType::Enum,
        SymbolKind::Function => SymbolType::Function,
        SymbolKind::Value => SymbolType::Value,
        SymbolKind::Alias => SymbolType::Alias,
    };
    match format {
        FileFormat::C => {
            let signature = declaration.signature.text(source).unwrap_or("");
            let normalized = signature.split_whitespace().collect::<Vec<_>>().join(" ");
            if declaration.kind == SymbolKind::Class
                && (normalized.starts_with("union ") || normalized.starts_with("typedef union "))
            {
                None
            } else {
                Some(kind)
            }
        }
        FileFormat::Rust => {
            if declaration.kind == SymbolKind::Class {
                let signature = declaration.signature.text(source).unwrap_or("");
                let trimmed = signature.trim_start();
                let trimmed = trimmed.strip_prefix("pub ").unwrap_or(trimmed);
                if trimmed.trim_start().starts_with("union ") {
                    return None;
                }
            }
            Some(kind)
        }
        FileFormat::Go => {
            if declaration.kind == SymbolKind::Alias {
                let signature = declaration.signature.text(source).unwrap_or("");
                if !signature.contains(" = ") {
                    return None;
                }
            }
            Some(kind)
        }
        FileFormat::CSharp if declaration.kind == SymbolKind::Module => {
            let _ = name;
            Some(SymbolType::Module)
        }
        _ => Some(kind),
    }
}

fn narrow_declarator_range(
    source: &str,
    format: FileFormat,
    declaration: &Declaration,
    fallback_start: usize,
    fallback_end: usize,
) -> (usize, usize) {
    let name_start = declaration.name.start() as usize;
    let name_end = declaration.name.end() as usize;
    if name_start < fallback_start || name_start >= fallback_end || name_end <= name_start {
        return (fallback_start, fallback_end);
    }
    let declarator_end = find_declarator_end(source, name_end, fallback_end, format)
        .max(name_end)
        .min(fallback_end);
    (name_start, declarator_end)
}

fn find_declarator_end(source: &str, start: usize, limit: usize, format: FileFormat) -> usize {
    let bytes = source.as_bytes();
    let limit = limit.min(bytes.len());
    let mut index = start;
    let mut depth = 0i32;
    while index < limit {
        let byte = bytes[index];
        if byte == b'/' && index + 1 < limit {
            match bytes[index + 1] {
                b'/' => {
                    index = source[index..limit]
                        .find('\n')
                        .map_or(limit, |offset| index + offset);
                    continue;
                }
                b'*' => {
                    index = source[index + 2..limit]
                        .find("*/")
                        .map_or(limit, |offset| index + 2 + offset + 2);
                    continue;
                }
                _ => {}
            }
        }
        if byte == b'"' || byte == b'\'' || (format == FileFormat::Go && byte == b'`') {
            let quote = byte;
            index += 1;
            while index < limit {
                let current = bytes[index];
                if current == b'\\' {
                    index += 2;
                    continue;
                }
                index += 1;
                if current == quote {
                    if format == FileFormat::CSharp
                        && quote == b'"'
                        && index < limit
                        && bytes[index] == b'"'
                    {
                        index += 1;
                        continue;
                    }
                    break;
                }
            }
            continue;
        }
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth > 0 => depth -= 1,
            b',' if depth == 0 => return trim_end_bytes(source, index).max(start),
            b';' if depth == 0 => return trim_end_bytes(source, index).max(start),
            _ => {}
        }
        index += 1;
    }
    trim_end_bytes(source, limit).max(start)
}

fn trim_end_bytes(source: &str, mut end: usize) -> usize {
    while end > 0 && source.as_bytes()[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    end
}

fn trim_export_prefix(source: &str, start: usize, end: usize) -> usize {
    let Some(slice) = source.get(start..end) else {
        return start;
    };
    for prefix in ["export default ", "export "] {
        if slice.starts_with(prefix) {
            return start + prefix.len();
        }
    }
    start
}

fn csharp_namespace_coverage(source: &str, declaration: &Declaration) -> Option<(usize, usize)> {
    let full = declaration.range.text(source)?;
    let start = declaration.range.start() as usize;
    let end = declaration.range.end() as usize;
    let brace = full.find('{');
    let semicolon = full.find(';');
    match (brace, semicolon) {
        (Some(open), Some(semi)) if semi < open => Some((start, start + semi + 1)),
        (Some(open), _) => Some((start, start + open)),
        (None, Some(semi)) => Some((start, start + semi + 1)),
        _ => Some((start, end)),
    }
}
