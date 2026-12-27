//! Types used by [`crate::ZvecGrep::context`].

pub use options::ContextOptions;
pub use result::{ContextReadView, ContextResult};

/// Options accepted by [`crate::ZvecGrep::context`].
pub mod options;
pub(crate) mod request;
pub mod rg_args;

/// Values returned by [`crate::ZvecGrep::context`].
pub mod result;

/// Converts every route to FTS and prevents any refresh from sending file data.
pub fn use_fts_only(request: &mut ContextOptions) {
    use options::{ContextRoute, ContextRouteMode, RefreshPolicy};
    let queries = request
        .query
        .take()
        .into_iter()
        .chain(std::mem::take(&mut request.queries));
    request.routes.extend(queries.map(|query| ContextRoute {
        mode: ContextRouteMode::Fts,
        query,
    }));
    for route in &mut request.routes {
        route.mode = ContextRouteMode::Fts;
    }
    request.refresh = Some(RefreshPolicy::Off);
    request.auto_update = false;
    request.allow_remote = false;
}

impl From<crate::domain::Range> for result::ContentRange {
    fn from(range: crate::domain::Range) -> Self {
        use crate::domain::Range;
        match range {
            Range::Full => Self::File,
            Range::Text(range) => Self::Text {
                start_line: range.start_line(),
                end_line: range.end_line(),
                start_byte_offset: range.start_byte_offset(),
                end_byte_offset: range.end_byte_offset(),
                start_byte_column: range.start_byte_column(),
                end_byte_column: range.end_byte_column(),
            },
            Range::Byte(range) => Self::Byte {
                start_offset: range.start_offset(),
                end_offset: range.end_offset(),
            },
        }
    }
}

impl From<&crate::domain::Range> for result::ContentRange {
    fn from(range: &crate::domain::Range) -> Self {
        (*range).into()
    }
}

impl From<crate::domain::TextRange> for result::ContentRange {
    fn from(range: crate::domain::TextRange) -> Self {
        crate::domain::Range::Text(range).into()
    }
}

impl From<&crate::domain::TextRange> for result::ContentRange {
    fn from(range: &crate::domain::TextRange) -> Self {
        (*range).into()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::domain::{ByteRange, Range, TextRange};

    use super::result;

    #[test]
    fn search_traces_allow_omitted_ranking() {
        let value = json!({
            "recall": [],
            "fusion": {"rank": 1, "score": 0.01, "forced": false},
            "final_selection": {"returned_by_limit": true, "cutoff_rank": 10}
        });
        let trace: result::SearchHitTrace =
            serde_json::from_value(value.clone()).expect("trace without ranking");
        assert!(trace.ranking.is_none());
        assert_eq!(serde_json::to_value(trace).expect("trace"), value);
    }

    #[test]
    fn source_line_bounds_respect_half_open_and_empty_ranges() {
        for (coordinates, expected) in [
            ((6, 13, 2, 3, 0, 0), (2, 2, 1)),
            ((6, 14, 2, 3, 0, 1), (2, 3, 2)),
            ((13, 13, 3, 3, 0, 0), (3, 3, 1)),
            ((9, 12, 2, 2, 3, 6), (2, 2, 1)),
        ] {
            let (start, end, first, last, start_column, end_column) = coordinates;
            let range: result::ContentRange =
                TextRange::from_coordinates(start, end, first, last, start_column, end_column)
                    .expect("source coordinates")
                    .into();
            assert_eq!(range.start_line(), Some(expected.0));
            assert_eq!(range.last_line(), Some(expected.1));
            assert_eq!(range.line_count(), Some(expected.2));
        }
        for range in [
            result::ContentRange::File,
            result::ContentRange::Byte {
                start_offset: 3,
                end_offset: 8,
            },
        ] {
            assert_eq!(range.start_line(), None);
            assert_eq!(range.last_line(), None);
            assert_eq!(range.line_count(), None);
        }
    }

    #[test]
    fn domain_ranges_preserve_public_wire_coordinates() {
        let file: result::ContentRange = Range::Full.into();
        assert_eq!(
            serde_json::to_value(file).expect("file range"),
            json!({ "kind": "file" })
        );
        let bytes: result::ContentRange =
            Range::Byte(ByteRange::new(12, 24).expect("ordered byte offsets")).into();
        assert_eq!(
            serde_json::to_value(bytes).expect("byte range"),
            json!({ "kind": "byte", "start_offset": 12, "end_offset": 24 })
        );
        let indexed: result::ContentRange = TextRange::from_coordinates(6, 13, 2, 3, 0, 0)
            .expect("indexed range")
            .into();
        assert_eq!(
            serde_json::to_value(indexed).expect("indexed range"),
            json!({
                "kind": "text", "start_line": 2, "end_line": 3,
                "start_byte_offset": 6, "end_byte_offset": 13,
                "start_byte_column": 0, "end_byte_column": 0,
            })
        );
        let lexical: result::ContentRange = TextRange::from_coordinates(9, 12, 2, 2, 3, 6)
            .expect("lexical range")
            .into();
        assert_eq!(
            serde_json::to_value(lexical).expect("lexical range"),
            json!({
                "kind": "text", "start_line": 2, "end_line": 2,
                "start_byte_offset": 9, "end_byte_offset": 12,
                "start_byte_column": 3, "end_byte_column": 6,
            })
        );
    }
}
