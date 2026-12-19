use crate::types::Span;
use serde::Serialize;

/// Sorted byte offsets of line starts; line/column lookup is O(log lines).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LineIndex {
    starts: Vec<u32>,
}

impl LineIndex {
    #[must_use]
    pub fn new(source: &str) -> Self {
        let mut starts = vec![0_u32];
        for (idx, byte) in source.bytes().enumerate() {
            if byte == b'\n'
                && let Ok(next) = u32::try_from(idx + 1)
            {
                starts.push(next);
            }
        }
        Self { starts }
    }

    #[must_use]
    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// 1-based line and 1-based UTF-8 byte column for a byte offset.
    #[must_use]
    pub fn line_col(&self, offset: u32) -> (u32, u32) {
        let line_idx = match self.starts.binary_search(&offset) {
            Ok(idx) => idx,
            Err(idx) => idx.saturating_sub(1),
        };
        let line_start = self.starts.get(line_idx).copied().unwrap_or(0);
        let line = u32::try_from(line_idx + 1).unwrap_or(u32::MAX);
        let column = offset.saturating_sub(line_start).saturating_add(1);
        (line, column)
    }

    #[must_use]
    pub fn starts(&self) -> &[u32] {
        &self.starts
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Evidence {
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub column: u32,
    pub text: String,
}

/// Hydrate a source-grounded evidence snippet on demand. Facts never store
/// snippets; callers supply the source and line index when needed.
#[must_use]
pub fn hydrate_evidence(source: &str, lines: &LineIndex, span: Span, limit: usize) -> Evidence {
    let safe_start = (span.start as usize).min(source.len());
    let safe_end = (span.end as usize).clamp(safe_start, source.len());
    let (line, column) = lines.line_col(span.start);
    let raw = source.get(safe_start..safe_end).unwrap_or("");
    let normalized = raw.replace(['\n', '\r'], " ");
    let text = if limit > 0 && normalized.chars().count() > limit {
        let mut out: String = normalized.chars().take(limit.saturating_sub(1)).collect();
        out.push('…');
        out
    } else {
        normalized
    };
    Evidence {
        start: span.start,
        end: span.end,
        line,
        column,
        text,
    }
}
