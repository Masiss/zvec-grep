use crate::{EngineError, EngineResult};

pub(crate) fn utf16_len(value: &str) -> usize {
    // ASCII is one UTF-16 unit per byte; `is_ascii` is a single optimized
    // std pass, while encoding+counting walks every char in our code.
    // Chunking calls this for every entity.
    if value.is_ascii() {
        value.len()
    } else {
        value.encode_utf16().count()
    }
}

/// Takes at most `count` UTF-16 units without splitting a character.
pub(crate) fn take_utf16(value: &str, count: usize) -> &str {
    &value[..byte_offset_at_utf16_floor(value, count)]
}

/// Rounds down to a character boundary; offsets past the end are clamped.
pub(crate) fn byte_offset_at_utf16_floor(value: &str, utf16_offset: usize) -> usize {
    let mut units = 0;
    for (index, character) in value.char_indices() {
        let next = units + character.len_utf16();
        if next > utf16_offset {
            return index;
        }
        units = next;
    }
    value.len()
}

/// Rounds up to a character boundary; offsets past the end are clamped.
pub(crate) fn byte_offset_at_utf16_ceil(value: &str, utf16_offset: usize) -> usize {
    let mut units = 0;
    for (index, character) in value.char_indices() {
        if units >= utf16_offset {
            return index;
        }
        units += character.len_utf16();
        if units > utf16_offset {
            return index + character.len_utf8();
        }
    }
    value.len()
}

/// Returns UTF-8 byte line starts, including the empty line after a final `\n`.
pub(crate) fn line_byte_offsets(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(offset, _)| offset + 1))
        .collect()
}

pub(crate) fn collapse_whitespace(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for word in value.split_whitespace() {
        if !output.is_empty() {
            output.push(' ');
        }
        output.push_str(word);
    }
    output
}

/// Reads a UTF-8 span without copying the source text.
pub(crate) fn slice_text(text: &str, start: usize, end: usize) -> EngineResult<&str> {
    text.get(start..end).ok_or_else(|| {
        EngineError::invalid_argument(format!(
            "cannot read text range {start}..{end}: offsets must be ordered, within the decoded source ({} bytes), and on UTF-8 character boundaries",
            text.len()
        ))
    })
}
