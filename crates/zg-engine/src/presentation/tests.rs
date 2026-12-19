use super::compact::write_item_preview;
use super::highlight::QueryHighlighter;
use super::{OutputOptions, PreviewMode, StatusTheme};
use crate::api::context::result::{
    CodeMetadata, ContentRange, ContextContentRole, ContextItem, ContextItemKind,
    ContextItemStatus, EntityMetadata, MatchedBy,
};

pub(super) fn indexed_item() -> ContextItem {
    ContextItem {
        kind: ContextItemKind::IndexedEntity,
        rank: 1,
        absolute_path: std::env::temp_dir().join("sample.rs"),
        relative_path: "sample.rs".into(),
        range: ContentRange::Text {
            start_line: 1,
            end_line: 20,
            start_byte_offset: 0,
            end_byte_offset: 130,
            start_byte_column: 0,
            end_byte_column: 6,
        },
        content_range: ContentRange::Text {
            start_line: 1,
            end_line: 20,
            start_byte_offset: 0,
            end_byte_offset: 130,
            start_byte_column: 0,
            end_byte_column: 6,
        },
        excerpt_range: None,
        match_ranges: Vec::new(),
        outline: None,
        content: (1..=20)
            .map(|n| format!("line{n}"))
            .collect::<Vec<_>>()
            .join("\n"),
        content_role: Some(ContextContentRole::Source),
        status: ContextItemStatus::Fresh,
        score: Some(0.75),
        matched_by: MatchedBy::Fts,
        metadata: None,
        entity_id: None,
        fragment_id: None,
        file_sha256: None,
        container: None,
        trace: None,
        query_groups: vec![],
        selection_reason: None,
        coverage_group: None,
    }
}

#[test]
pub(super) fn preview_numbers_follow_content_range_instead_of_match_or_entity_range() {
    for trailing_newline in [false, true] {
        for whole_entity in [false, true] {
            let mut item = indexed_item();
            let source = format!(
                "# Heading\nprefix needle{}",
                if trailing_newline { "\n" } else { "" }
            );
            item.range = ContentRange::Text {
                start_line: 1,
                end_line: if trailing_newline { 3 } else { 2 },
                start_byte_offset: 0,
                end_byte_offset: source.len(),
                start_byte_column: 0,
                end_byte_column: if trailing_newline { 0 } else { 13 },
            };
            let mut excerpt = item.range.clone();
            if let ContentRange::Text {
                start_line,
                start_byte_offset,
                start_byte_column,
                ..
            } = &mut excerpt
            {
                *start_line = 2;
                *start_byte_offset = 17;
                *start_byte_column = 7;
            }
            item.excerpt_range = Some(excerpt.clone());
            item.content_range = if whole_entity {
                item.range.clone()
            } else {
                excerpt
            };
            item.content = if whole_entity {
                source
            } else {
                source[17..].to_owned()
            };
            for preview in [PreviewMode::Short, PreviewMode::Full] {
                let mut output = Vec::new();
                write_item_preview(
                    &mut output,
                    &item,
                    OutputOptions {
                        preview,
                        ..OutputOptions::default()
                    },
                    &QueryHighlighter::default(),
                    StatusTheme::new(false),
                )
                .expect("source preview");
                let expected = if whole_entity {
                    "  1: # Heading\n  2: prefix needle\n"
                } else {
                    "  2: needle\n"
                };
                assert_eq!(String::from_utf8(output).expect("UTF-8"), expected);
            }
        }
    }
}

#[test]
pub(super) fn symbol_preview_preserves_names_with_optional_classification() {
    let mut item = indexed_item();
    for (symbol_type, expected) in [
        (None, "symbol: User scope: app"),
        (
            Some(crate::api::context::options::SymbolType::Enum),
            "symbol: [enum] User scope: app",
        ),
    ] {
        item.metadata = Some(EntityMetadata::Code(CodeMetadata {
            symbol_type,
            symbol_name: Some("User".into()),
            scope: Some("app".into()),
            signature: None,
            visibility: None,
            language: None,
            documentation: None,
        }));
        let mut buffer = Vec::new();
        write_item_preview(
            &mut buffer,
            &item,
            OutputOptions::default(),
            &QueryHighlighter::default(),
            StatusTheme::new(false),
        )
        .expect("render symbol metadata");
        let rendered = String::from_utf8(buffer).expect("UTF-8");
        assert_eq!(rendered.lines().next(), Some(expected));
    }
}
