use code_outline::Declaration;

use crate::domain::FileFormat;

/// Produce the legacy index signature for one declaration: raw header text
/// with comments, language-specific attributes/annotations, implementation
/// bodies, initializers, and trailing semicolons removed.
pub(super) fn normalize(
    source: &str,
    format: FileFormat,
    declaration: &Declaration,
    name: &str,
) -> Option<String> {
    if format == FileFormat::CSharp && declaration.kind == code_outline::SymbolKind::Module {
        return Some(format!("namespace {}", name.trim()));
    }
    let raw = declaration.signature.text(source)?;
    let mut cleaned = clean_signature(raw, format);
    cleaned = match format {
        FileFormat::Rust => {
            let without_attrs = remove_hash_attributes(&cleaned);
            strip_top_level_initializer(&without_attrs, true)
                .trim_end_matches(';')
                .trim()
                .to_owned()
        }
        FileFormat::Cpp => {
            let without_attrs = remove_cpp_attributes(&cleaned);
            strip_top_level_initializer(&without_attrs, true)
        }
        FileFormat::C => {
            let without_attrs = remove_c_attributes(&cleaned);
            strip_top_level_initializer(&without_attrs, true)
        }
        FileFormat::Java => {
            let without_attrs = remove_at_annotations(&cleaned);
            strip_top_level_initializer(&without_attrs, false)
        }
        FileFormat::TypeScript => remove_at_annotations(&cleaned),
        _ => cleaned,
    };
    if matches!(format, FileFormat::C | FileFormat::Cpp) && is_typedef_aggregate(&cleaned) {
        if let Some(rebuilt) = rebuild_c_typedef_aggregate(source, format, declaration) {
            cleaned = rebuilt;
        }
    }
    if format == FileFormat::CSharp {
        if let Some(rebuilt) = rebuild_csharp_value(name, &cleaned) {
            cleaned = rebuilt;
        } else {
            cleaned = strip_top_level_initializer(&cleaned, false);
        }
    }
    if matches!(format, FileFormat::JavaScript | FileFormat::TypeScript) {
        if let Some(rebuilt) = rebuild_js_variable(source, format, declaration, name) {
            cleaned = rebuilt;
        }
    }
    if format != FileFormat::Rust {
        cleaned = cleaned.trim_end_matches(';').trim().to_owned();
    }
    let cleaned = cleaned.trim().to_owned();
    (!cleaned.is_empty()).then_some(cleaned)
}

pub(super) fn clean_signature(raw: &str, format: FileFormat) -> String {
    let stripped = strip_comments_and_collapse(raw, format);
    collapse_spaces_outside_strings(&stripped)
}

fn strip_comments_and_collapse(input: &str, format: FileFormat) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut pending_space = false;
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = comment_prefix(rest, format) {
            index = skip_comment(input, index, length, format);
            pending_space = true;
            continue;
        }
        if let Some(length) = string_prefix(rest, format, input, index) {
            if pending_space && !output.is_empty() {
                output.push(' ');
            }
            pending_space = false;
            output.push_str(&input[index..index + length]);
            index += length;
            continue;
        }
        let character = rest.chars().next().unwrap_or('\0');
        if character.is_whitespace() {
            pending_space = true;
            index += character.len_utf8();
            continue;
        }
        if pending_space && !output.is_empty() {
            output.push(' ');
        }
        pending_space = false;
        output.push(character);
        index += character.len_utf8();
    }
    output.trim().to_owned()
}

fn comment_prefix(rest: &str, format: FileFormat) -> Option<usize> {
    if format == FileFormat::Python {
        rest.starts_with('#').then_some(1)
    } else if rest.starts_with("//") {
        Some(2)
    } else if rest.starts_with("/*") {
        Some(2)
    } else {
        None
    }
}

fn skip_comment(input: &str, start: usize, marker: usize, format: FileFormat) -> usize {
    let bytes = input.as_bytes();
    if marker == 1 || bytes.get(start + 1) == Some(&b'/') {
        return input[start..]
            .find('\n')
            .map_or(input.len(), |offset| start + offset);
    }
    let body_start = start + 2;
    if format == FileFormat::Rust {
        let mut depth = 1usize;
        let mut index = body_start;
        while index + 1 < bytes.len() {
            if &bytes[index..index + 2] == b"/*" {
                depth += 1;
                index += 2;
            } else if &bytes[index..index + 2] == b"*/" {
                depth -= 1;
                index += 2;
                if depth == 0 {
                    return index;
                }
            } else {
                index += 1;
            }
        }
        return input.len();
    }
    input[body_start..]
        .find("*/")
        .map_or(input.len(), |offset| body_start + offset + 2)
}

fn string_prefix(rest: &str, format: FileFormat, full: &str, index: usize) -> Option<usize> {
    let bytes = rest.as_bytes();
    let first = *bytes.first()?;
    if rest.starts_with("\"\"\"") || rest.starts_with("'''") {
        let triple = &rest[..3];
        return find_unescaped(rest, 3, triple).map(|end| end + 3);
    }
    if first == b'"' || first == b'\'' || first == b'`' {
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
    if format == FileFormat::Rust && matches!(first, b'r' | b'b') {
        let prefix_len = if first == b'b' && bytes.get(1) == Some(&b'r') {
            2
        } else {
            1
        };
        let mut hashes = 0usize;
        while bytes.get(prefix_len + hashes) == Some(&b'#') {
            hashes += 1;
        }
        if bytes.get(prefix_len + hashes) == Some(&b'"') {
            let opening = prefix_len + hashes + 1;
            let closing = format!("\"{}", "#".repeat(hashes));
            let end = rest[opening..]
                .find(&closing)
                .map_or(rest.len(), |offset| opening + offset + closing.len());
            return Some(end);
        }
    }
    None
}

fn next_char_len(input: &str, index: usize) -> usize {
    input[index..].chars().next().map_or(1, char::len_utf8)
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

pub(super) fn collapse_spaces_outside_strings(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut index = 0usize;
    let mut pending_space = false;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Unknown, input, index) {
            if pending_space && !output.is_empty() {
                output.push(' ');
            }
            pending_space = false;
            output.push_str(&input[index..index + length]);
            index += length;
            continue;
        }
        let character = rest.chars().next().unwrap_or('\0');
        if character.is_whitespace() {
            pending_space = true;
            index += character.len_utf8();
            continue;
        }
        if pending_space && !output.is_empty() {
            output.push(' ');
        }
        pending_space = false;
        output.push(character);
        index += character.len_utf8();
    }
    output.trim().to_owned()
}

fn remove_hash_attributes(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Rust, input, index) {
            output.push_str(&input[index..index + length]);
            index += length;
            continue;
        }
        if rest.starts_with("#[") {
            if let Some(end) = skip_balanced_brackets(input, index + 1) {
                output.push(' ');
                index = end;
                continue;
            }
        }
        let character = rest.chars().next().unwrap_or('\0');
        output.push(character);
        index += character.len_utf8();
    }
    collapse_spaces_outside_strings(&output)
}

fn remove_cpp_attributes(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Cpp, input, index) {
            output.push_str(&input[index..index + length]);
            index += length;
            continue;
        }
        if rest.starts_with("[[") {
            if let Some(end) = skip_balanced_brackets(input, index) {
                output.push(' ');
                index = end;
                continue;
            }
        }
        let character = rest.chars().next().unwrap_or('\0');
        output.push(character);
        index += character.len_utf8();
    }
    collapse_spaces_outside_strings(&output)
}

fn skip_balanced_brackets(input: &str, open: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    if bytes.get(open) != Some(&b'[') {
        return None;
    }
    let mut depth = 0usize;
    let mut index = open;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Unknown, input, index) {
            index += length;
            continue;
        }
        match bytes[index] {
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
        index += next_char_len(input, index);
    }
    None
}

fn remove_c_attributes(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::C, input, index) {
            output.push_str(&input[index..index + length]);
            index += length;
            continue;
        }
        let marker = ["__attribute__", "__declspec"]
            .into_iter()
            .find(|marker| rest.starts_with(marker));
        if let Some(marker) = marker {
            let mut cursor = index + marker.len();
            while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
                cursor += 1;
            }
            if bytes.get(cursor) == Some(&b'(') {
                cursor = skip_balanced_parens(input, cursor);
                output.push(' ');
                index = cursor;
                continue;
            }
        }
        let character = rest.chars().next().unwrap_or('\0');
        output.push(character);
        index += character.len_utf8();
    }
    collapse_spaces_outside_strings(&output)
}

fn remove_at_annotations(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Unknown, input, index) {
            output.push_str(&input[index..index + length]);
            index += length;
            continue;
        }
        if bytes[index] == b'@' {
            let mut cursor = index + 1;
            while cursor < bytes.len()
                && (bytes[cursor].is_ascii_alphanumeric()
                    || matches!(bytes[cursor], b'_' | b'.' | b'$'))
            {
                cursor += 1;
            }
            if cursor > index + 1 {
                while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
                    cursor += 1;
                }
                if bytes.get(cursor) == Some(&b'(') {
                    cursor = skip_balanced_parens(input, cursor);
                }
                output.push(' ');
                index = cursor;
                continue;
            }
        }
        let character = rest.chars().next().unwrap_or('\0');
        output.push(character);
        index += character.len_utf8();
    }
    collapse_spaces_outside_strings(&output)
}

fn skip_balanced_parens(input: &str, open: usize) -> usize {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut index = open;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Unknown, input, index) {
            index += length;
            continue;
        }
        match bytes[index] {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return index + 1;
                }
            }
            _ => {}
        }
        index += next_char_len(input, index);
    }
    input.len()
}

fn strip_top_level_initializer(input: &str, track_angles: bool) -> String {
    let bytes = input.as_bytes();
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut braces = 0usize;
    let mut angles = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Unknown, input, index) {
            index += length;
            continue;
        }
        match bytes[index] {
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b'[' => brackets += 1,
            b']' => brackets = brackets.saturating_sub(1),
            b'{' => braces += 1,
            b'}' => braces = braces.saturating_sub(1),
            b'<' if track_angles => angles += 1,
            b'>' if track_angles => angles = angles.saturating_sub(1),
            b'=' if parens == 0 && brackets == 0 && braces == 0 && angles == 0 => {
                let prefix = &input[..index];
                let token_start = prefix
                    .char_indices()
                    .rev()
                    .find(|(_, character)| {
                        character.is_whitespace() || matches!(character, '(' | ')' | ',')
                    })
                    .map_or(0, |(offset, character)| offset + character.len_utf8());
                if prefix[token_start..].starts_with("operator")
                    || input[index + 1..].starts_with('>')
                    || prefix.ends_with('=')
                {
                    index += 1;
                    continue;
                }
                return prefix.trim_end().to_owned();
            }
            _ => {}
        }
        index += next_char_len(input, index);
    }
    input.trim().to_owned()
}

fn is_typedef_aggregate(signature: &str) -> bool {
    let trimmed = signature.trim_start();
    trimmed.starts_with("typedef ")
        && (trimmed.contains("struct") || trimmed.contains("union") || trimmed.contains("enum"))
}

fn rebuild_c_typedef_aggregate(
    source: &str,
    format: FileFormat,
    declaration: &Declaration,
) -> Option<String> {
    let full = declaration.range.text(source)?;
    let open = full.find('{')?;
    let bytes = full.as_bytes();
    let mut depth = 0usize;
    let mut close = None;
    let mut index = open;
    while index < bytes.len() {
        match bytes[index] {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = Some(index);
                    break;
                }
            }
            _ => {}
        }
        index += 1;
    }
    let close = close?;
    let prefix = clean_signature(&full[..open], format);
    let suffix = clean_signature(&full[close + 1..], format);
    let suffix = suffix.trim_end_matches(';').trim();
    if suffix.is_empty() {
        Some(format!("{prefix} {{}}"))
    } else {
        Some(format!("{prefix} {{}} {suffix}"))
    }
}

fn rebuild_csharp_value(name: &str, cleaned: &str) -> Option<String> {
    let separator = first_top_level_marker(cleaned, &[',', '='])?;
    let head = cleaned[..separator].trim_end();
    let identifier_start = head
        .char_indices()
        .rev()
        .find(|(_, character)| character.is_whitespace())
        .map_or(0, |(offset, character)| offset + character.len_utf8());
    let prefix = head[..identifier_start].trim_end();
    if prefix.is_empty() {
        return None;
    }
    Some(format!("{prefix} {}", name.trim()))
}

fn first_top_level_marker(input: &str, markers: &[char]) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut braces = 0usize;
    let mut angles = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Unknown, input, index) {
            index += length;
            continue;
        }
        let character = rest.chars().next().unwrap_or('\0');
        if parens == 0
            && brackets == 0
            && braces == 0
            && angles == 0
            && markers.contains(&character)
        {
            return Some(index);
        }
        match bytes[index] {
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b'[' => brackets += 1,
            b']' => brackets = brackets.saturating_sub(1),
            b'{' => braces += 1,
            b'}' => braces = braces.saturating_sub(1),
            b'<' => angles += 1,
            b'>' => angles = angles.saturating_sub(1),
            _ => {}
        }
        index += character.len_utf8();
    }
    None
}

fn rebuild_js_variable(
    source: &str,
    format: FileFormat,
    declaration: &Declaration,
    name: &str,
) -> Option<String> {
    let full = declaration.range.text(source)?;
    let name_rel_start = declaration
        .name
        .start()
        .checked_sub(declaration.range.start())? as usize;
    let name_rel_end = declaration
        .name
        .end()
        .checked_sub(declaration.range.start())? as usize;
    if name_rel_end > full.len() {
        return None;
    }
    let keyword = find_variable_keyword(&full[..name_rel_start])?;
    let keyword_end = keyword
        + ["const", "let", "var"]
            .into_iter()
            .find(|word| full[keyword..].starts_with(word))?
            .len();
    let prefix = clean_signature(&full[..keyword_end], format);
    let after_name = &full[name_rel_end..];
    let assignment = find_assignment(after_name)?;
    let between = clean_signature(&after_name[..assignment], format);
    let initializer = clean_signature(&after_name[assignment + 1..], format);
    let initializer = js_initializer_signature(&initializer);
    let mut output = format!("{prefix} {}", name.trim());
    let between = between.trim();
    if !between.is_empty() {
        output.push(' ');
        output.push_str(between);
    }
    if !initializer.is_empty() {
        output.push_str(" = ");
        output.push_str(&initializer);
    }
    Some(output)
}

fn find_variable_keyword(full: &str) -> Option<usize> {
    for keyword in ["const", "let", "var"] {
        let mut offset = 0usize;
        while let Some(found) = full[offset..].find(keyword) {
            let absolute = offset + found;
            let before = full[..absolute].chars().next_back();
            let after = full[absolute + keyword.len()..].chars().next();
            if before.is_none_or(|character| {
                !character.is_alphanumeric() && character != '_' && character != '$'
            }) && after.is_none_or(|character| {
                !character.is_alphanumeric() && character != '_' && character != '$'
            }) {
                return Some(absolute);
            }
            offset = absolute + keyword.len();
        }
    }
    None
}

fn find_assignment(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut braces = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &value[index..];
        if let Some(length) = string_prefix(rest, FileFormat::TypeScript, value, index) {
            index += length;
            continue;
        }
        match bytes[index] {
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b'[' => brackets += 1,
            b']' => brackets = brackets.saturating_sub(1),
            b'{' => braces += 1,
            b'}' => braces = braces.saturating_sub(1),
            b'=' if parens == 0 && brackets == 0 && braces == 0 => {
                if value[index + 1..].starts_with('>') {
                    index += 2;
                    continue;
                }
                return Some(index);
            }
            _ => {}
        }
        index += next_char_len(value, index);
    }
    None
}

fn js_initializer_signature(initializer: &str) -> String {
    let trimmed = initializer.trim().trim_end_matches(';').trim();
    if let Some(arrow) = find_top_level_arrow(trimmed) {
        return trimmed[..arrow + 2].trim().to_owned();
    }
    collapse_brace_blocks(trimmed)
}

fn find_top_level_arrow(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut braces = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Unknown, input, index) {
            index += length;
            continue;
        }
        if parens == 0 && brackets == 0 && braces == 0 && bytes[index..].starts_with(b"=>") {
            return Some(index);
        }
        match bytes[index] {
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b'[' => brackets += 1,
            b']' => brackets = brackets.saturating_sub(1),
            b'{' => braces += 1,
            b'}' => braces = braces.saturating_sub(1),
            _ => {}
        }
        index += next_char_len(input, index);
    }
    None
}

fn collapse_brace_blocks(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut index = 0usize;
    while index < bytes.len() {
        let rest = &input[index..];
        if let Some(length) = string_prefix(rest, FileFormat::Unknown, input, index) {
            output.push_str(&input[index..index + length]);
            index += length;
            continue;
        }
        if bytes[index] == b'{' {
            let mut depth = 0usize;
            let mut cursor = index;
            while cursor < bytes.len() {
                let slice = &input[cursor..];
                if let Some(length) = string_prefix(slice, FileFormat::Unknown, input, cursor) {
                    cursor += length;
                    continue;
                }
                match bytes[cursor] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            cursor += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                cursor += next_char_len(input, cursor);
            }
            output.push_str("{}");
            index = cursor;
            continue;
        }
        let character = rest.chars().next().unwrap_or('\0');
        output.push(character);
        index += character.len_utf8();
    }
    collapse_spaces_outside_strings(&output)
}
