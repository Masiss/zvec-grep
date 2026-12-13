    use std::{fs, path::Path};

    use tempfile::tempdir;

    use crate::domain::{CodeMetadata, EntityMetadata, MarkdownMetadata, Range, TextRange};
    use crate::lexical::types::LexicalMatch;

    use super::{
        EnrichedLexicalMatch, StructureEnrichmentSource, enrich_lexical_matches_with_structure,
    };

    const STRUCTURE_FILE_LIMIT: usize = 100;

    #[test]
    fn deduplication_preserves_first_hit_and_complete_coordinate_identity() {
        let directory = tempdir().expect("workspace");
        for relative in ["first.txt", "second.txt"] {
            fs::write(directory.path().join(relative), "preamble!\nneedle!\n").expect("fixture");
        }
        let first = lexical_item(directory.path(), "first.txt", 2, "needle!");
        let second = lexical_item(directory.path(), "second.txt", 2, "needle!");
        let mut other_coordinates = first.clone();
        other_coordinates.range =
            TextRange::from_coordinates(10, 17, 3, 3, 0, 7).expect("different coordinates");
        let mut shorter = first.clone();
        shorter.range = TextRange::from_coordinates(10, 16, 2, 2, 0, 6).expect("different end");
        let mut duplicate = first.clone();
        duplicate.excerpt_range = Some(shorter.range);
        let expected = [
            first.clone(),
            second.clone(),
            other_coordinates.clone(),
            shorter.clone(),
        ];
        let actual = super::unique_lexical_matches(vec![
            first,
            second.clone(),
            other_coordinates,
            duplicate,
            shorter,
            second,
        ])
        .collect::<Vec<_>>();
        assert_eq!(actual.len(), expected.len());
        for (index, (actual, mut expected)) in actual.into_iter().zip(expected).enumerate() {
            expected.rank = index + 1;
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn enriches_only_code_and_markdown_structures() {
        let directory = tempdir().expect("temporary directory");
        let fixtures = [
            ("unsupported.rb", "puts \"hello\"\n"),
            ("plain.ts", "// no declarations\n"),
            ("plain.md", "markdown without headings\n"),
            (
                "structured.ts",
                "export function greet() {\n  return \"hello\";\n}\n",
            ),
        ];
        for (relative, content) in fixtures {
            fs::write(directory.path().join(relative), content).expect("fixture file");
        }

        let result = enrich_lexical_matches_with_structure(
            directory.path(),
            vec![
                lexical_item(directory.path(), "unsupported.rb", 1, "puts \"hello\""),
                lexical_item(directory.path(), "plain.ts", 1, "// no declarations"),
                lexical_item(directory.path(), "plain.md", 1, "markdown without headings"),
                lexical_item(directory.path(), "structured.ts", 2, "  return \"hello\";"),
            ],
            None,
            STRUCTURE_FILE_LIMIT,
        );

        let unsupported = item_by_relative_path(&result.items, "unsupported.rb");
        let plain_code = item_by_relative_path(&result.items, "plain.ts");
        let plain_markdown = item_by_relative_path(&result.items, "plain.md");
        let structured = item_by_relative_path(&result.items, "structured.ts");
        assert!(unsupported.container.is_none());
        assert!(plain_code.container.is_none());
        assert!(plain_markdown.container.is_none());
        assert!(matches!(
            structured
                .container
                .as_ref()
                .and_then(|container| container.metadata.as_ref()),
            Some(EntityMetadata::Code(CodeMetadata { symbol_name, .. })) if symbol_name.as_deref() == Some("greet")
        ));
        assert_eq!(
            result.diagnostics.source,
            StructureEnrichmentSource::StructuralExtraction
        );
        assert_eq!(result.diagnostics.matched_files, 4);
        assert_eq!(result.diagnostics.parsed_files, 1);
        assert_eq!(result.diagnostics.enriched_files, 1);
        assert_eq!(result.diagnostics.enriched_items, 1);
        assert_eq!(result.diagnostics.skipped_files, 3);
        assert!(!result.diagnostics.truncated);

        for root in [
            directory.path().join("structured.ts"),
            directory.path().join("elsewhere"),
        ] {
            let result = enrich_lexical_matches_with_structure(
                &root,
                vec![lexical_item(
                    directory.path(),
                    "structured.ts",
                    2,
                    "  return \"hello\";",
                )],
                None,
                STRUCTURE_FILE_LIMIT,
            );
            assert_eq!(result.diagnostics.enriched_items, 1, "{}", root.display());
            assert_eq!(result.diagnostics.parsed_files, 1, "{}", root.display());
            assert_eq!(
                result.items[0]
                    .container
                    .as_ref()
                    .map(|container| (container.range, &container.metadata)),
                structured
                    .container
                    .as_ref()
                    .map(|container| (container.range, &container.metadata)),
            );
        }
    }

    #[test]
    fn distinguishes_identical_relative_paths_in_different_source_roots() {
        let first = tempdir().expect("first source root");
        let second = tempdir().expect("second source root");
        let items = [(first.path(), "First"), (second.path(), "Second")].map(|(root, heading)| {
            fs::write(root.join("section.md"), format!("# {heading}\n\nneedle\n"))
                .expect("markdown fixture");
            lexical_item(root, "section.md", 3, "needle")
        });
        let result = enrich_lexical_matches_with_structure(
            first.path(),
            items.into(),
            None,
            STRUCTURE_FILE_LIMIT,
        );
        assert_eq!(result.items.len(), 2);
        assert_eq!(result.diagnostics.enriched_files, 2);
        for (item, (root, heading)) in result
            .items
            .iter()
            .zip([(first.path(), "First"), (second.path(), "Second")])
        {
            assert_eq!(item.matched.absolute_path(), root.join("section.md"));
            assert!(matches!(
                item.container.as_ref().and_then(|container| container.metadata.as_ref()),
                Some(EntityMetadata::Markdown(MarkdownMetadata { heading: Some(actual), .. }))
                    if actual == heading
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn keeps_non_unicode_source_paths_distinct_during_enrichment() {
        use std::os::unix::ffi::OsStrExt;
        let directory = tempdir().expect("workspace");
        let text = "# Section\n\nneedle\n";
        fs::write(directory.path().join("template.md"), text).expect("template");
        let template = lexical_item(directory.path(), "template.md", 3, "needle");
        let paths = [b"section-\xff.md".as_slice(), b"section-\xfe.md".as_slice()]
            .map(|bytes| Path::new(std::ffi::OsStr::from_bytes(bytes)));
        let items = paths
            .iter()
            .map(|path| {
                LexicalMatch::new(
                    directory.path().join(path),
                    path.to_path_buf(),
                    template.range,
                    template.content_range,
                    template.content().to_owned(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            items[0].absolute_path().to_string_lossy(),
            items[1].absolute_path().to_string_lossy()
        );
        let result = enrich_lexical_matches_with_structure(
            directory.path(),
            items,
            None,
            STRUCTURE_FILE_LIMIT,
        );
        assert_eq!(result.items.len(), 2);
        assert_eq!(result.diagnostics.matched_files, 2);
        // Preserve native paths even when the host cannot create these filenames.
        for (item, path) in result.items.iter().zip(paths) {
            assert_eq!(item.matched.absolute_path(), directory.path().join(path));
            assert_eq!(item.matched.relative_path(), path);
        }
    }

    #[test]
    fn enriches_window_matches_with_their_owners_metadata() {
        let directory = tempdir().expect("workspace");
        let line = "A long section contains the needle, 中文 😀, and text for several windows.";
        let text = format!(
            "# Earlier\r\n\r\nA preamble 😀.\r\n\r\n# Shared heading\r\n\r\n{}",
            format!("{line}\r\n").repeat(200)
        );
        fs::write(directory.path().join("section.md"), &text).expect("markdown fixture");
        let result = enrich_lexical_matches_with_structure(
            directory.path(),
            vec![lexical_item(directory.path(), "section.md", 150, line)],
            None,
            STRUCTURE_FILE_LIMIT,
        );
        let container = result.items[0]
            .container
            .as_ref()
            .expect("window container");
        assert!(matches!(
            &container.metadata,
            Some(EntityMetadata::Markdown(MarkdownMetadata { heading: Some(heading), .. }))
                if heading == "Shared heading"
        ));
        let crate::domain::Range::Text(range) = container.range else {
            panic!("text window expected");
        };
        assert!(range.start_line() > 6);
        assert!(
            Range::Text(range)
                .contains(&Range::Text(result.items[0].matched.range))
                .expect("same range kind")
        );
    }

    #[test]
    fn honors_the_explicit_structure_file_size_limit() {
        let directory = tempdir().expect("temporary directory");
        let path = directory.path().join("section.md");
        fs::write(&path, "# Large section\n\nneedle\n").expect("markdown fixture");
        let items = vec![lexical_item(directory.path(), "section.md", 3, "needle")];

        let enriched = enrich_lexical_matches_with_structure(
            directory.path(),
            items.clone(),
            None,
            STRUCTURE_FILE_LIMIT,
        );
        assert_eq!(enriched.diagnostics.parsed_files, 1);
        assert!(matches!(
            enriched.items[0]
                .container
                .as_ref()
                .and_then(|container| container.metadata.as_ref()),
            Some(EntityMetadata::Markdown(MarkdownMetadata { heading, .. })) if heading.as_deref() == Some("Large section")
        ));

        let skipped = enrich_lexical_matches_with_structure(
            directory.path(),
            items,
            Some(8),
            STRUCTURE_FILE_LIMIT,
        );
        assert_eq!(skipped.diagnostics.parsed_files, 0);
        assert!(skipped.items[0].container.is_none());
    }

    #[test]
    fn distinguishes_structures_on_the_same_line_after_unicode() {
        let directory = tempdir().expect("temporary directory");
        let text = "const prefix = \"😀\"; function alpha() { return \"one\"; } function beta() { return \"two\"; }\n";
        fs::write(directory.path().join("same-line.ts"), text).expect("code fixture");
        let items = ["one", "two"].map(|needle| {
            let mut item = lexical_item(directory.path(), "same-line.ts", 1, text.trim_end());
            let start = text.find(needle).expect("matched text");
            let end = start + needle.len();
            item.range =
                TextRange::from_coordinates(start, end, 1, 1, start, end).expect("matched range");
            item
        });
        let result = enrich_lexical_matches_with_structure(
            directory.path(),
            items.into(),
            None,
            STRUCTURE_FILE_LIMIT,
        );
        assert_eq!(result.diagnostics.enriched_items, 2);
        for (item, expected) in result.items.iter().zip(["alpha", "beta"]) {
            assert!(matches!(
                item.container.as_ref().and_then(|container| container.metadata.as_ref()),
                Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(name), .. })) if name == expected
            ));
        }
    }

    #[test]
    fn enriches_the_match_inside_expanded_context_and_keeps_source_ranges() {
        let directory = tempdir().expect("temporary directory");
        let text = "function alpha() { return \"one\"; } function beta() { return \"two\"; }\n";
        fs::write(directory.path().join("context.ts"), text).expect("code fixture");
        let mut item = lexical_item(directory.path(), "context.ts", 1, text.trim_end());
        let start = text.find("two").expect("matched text");
        let excerpt = TextRange::from_coordinates(start, start + 3, 1, 1, start, start + 3)
            .expect("matched range");
        item.excerpt_range = Some(excerpt);
        let visible_range = item.range;

        let result = enrich_lexical_matches_with_structure(
            directory.path(),
            vec![item.clone(), item],
            None,
            STRUCTURE_FILE_LIMIT,
        );

        assert_eq!(result.items.len(), 1);
        let enriched = &result.items[0];
        assert_eq!(enriched.matched.rank, 1);
        assert_eq!(enriched.matched.range, visible_range);
        assert_eq!(enriched.matched.excerpt_range, Some(excerpt));
        assert_eq!(enriched.matched.content(), text.trim_end());
        let container = enriched.container.as_ref().expect("matched function");
        assert!(matches!(
            container.metadata.as_ref(),
            Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(name), .. })) if name == "beta"
        ));
        let crate::domain::Range::Text(range) = container.range else {
            panic!("text container range");
        };
        assert!(
            Range::Text(range)
                .contains(&Range::Text(excerpt))
                .expect("same range kind")
        );
        assert!(
            !Range::Text(range)
                .contains(&Range::Text(visible_range))
                .expect("same range kind")
        );
        assert_eq!(result.diagnostics.enriched_items, 1);
    }

    fn lexical_item(root: &Path, relative: &str, line: usize, content: &str) -> LexicalMatch {
        let text = fs::read_to_string(root.join(relative)).expect("fixture source");
        let start = text
            .split_inclusive('\n')
            .take(line - 1)
            .map(str::len)
            .sum();
        let range =
            TextRange::from_coordinates(start, start + content.len(), line, line, 0, content.len())
                .expect("fixture range");
        LexicalMatch::new(
            root.join(relative),
            relative.into(),
            range,
            range,
            content.to_owned(),
        )
    }

    fn item_by_relative_path<'item>(
        items: &'item [EnrichedLexicalMatch],
        path: &str,
    ) -> &'item EnrichedLexicalMatch {
        items
            .iter()
            .find(|item| item.matched.relative_path() == Path::new(path))
            .expect("lexical item")
    }
