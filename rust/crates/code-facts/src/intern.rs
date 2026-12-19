use crate::types::Span;
use std::collections::HashMap;

/// Zero-copy experiment helper: interns identifier text slices to sequential
/// numeric IDs. The engine itself stores spans and numeric fact IDs, so this
/// table is optional and never retained in `Facts`.
#[derive(Debug)]
pub struct NameInterner<'a> {
    ids: HashMap<&'a str, u32>,
    spans: Vec<Span>,
    total: u64,
}

impl Default for NameInterner<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> NameInterner<'a> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            ids: HashMap::new(),
            spans: Vec::new(),
            total: 0,
        }
    }

    pub fn intern(&mut self, source: &'a str, span: Span) -> Option<u32> {
        let text = source.get(span.start as usize..span.end as usize)?;
        self.total = self.total.saturating_add(1);
        if let Some(id) = self.ids.get(text) {
            return Some(*id);
        }
        let id = u32::try_from(self.spans.len()).ok()?;
        self.ids.insert(text, id);
        self.spans.push(span);
        Some(id)
    }

    #[must_use]
    pub fn unique(&self) -> usize {
        self.spans.len()
    }

    #[must_use]
    pub fn total(&self) -> u64 {
        self.total
    }

    #[must_use]
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// Approximate retained bytes for the intern table (map buckets, spans,
    /// borrowed slices; no owned strings are copied).
    #[must_use]
    pub fn retained_bytes(&self) -> usize {
        self.spans.capacity() * std::mem::size_of::<Span>()
            + self.ids.capacity() * (std::mem::size_of::<(&str, u32)>() + 1)
    }
}
