mod compact;
mod context;

#[cfg(test)]
use crate::highlight::QueryHighlighter;
#[cfg(test)]
use compact::write_item_preview;
#[cfg(test)]
use zg_engine::api::context::result::{
    CodeMetadata, ContextItemStatus, EntityMetadata, MarkdownMetadata,
};

use std::{
    io::{self, Write},
    path::Path,
};

use thiserror::Error;
use zg_engine::api::context::{
    ContextResult,
    result::{ContentRange, ContextItem},
};

use crate::{highlight::highlight_ranges, output_path, theme::StatusTheme};

/// Writes a warning with a trailing blank line, highlighting its label and commands.
/// # Errors
/// Returns the underlying writer error.
pub fn write_warning(
    mut writer: impl Write,
    warning: &str,
    color: crate::ColorMode,
    terminal: bool,
) -> io::Result<()> {
    let theme = crate::theme::StatusTheme::new(color, terminal);
    let message = if let Some(message) = warning.strip_prefix("Warning:") {
        write!(writer, "{}", theme.warning("Warning:"))?;
        message
    } else {
        warning
    };
    for (index, part) in message.split('`').enumerate() {
        if index % 2 == 1 {
            write!(writer, "{}", theme.path(&format!("`{part}`")))?;
        } else {
            write!(writer, "{part}")?;
        }
    }
    writeln!(writer, "\n")
}

/// Presents an incompatible index without exposing internal diagnostics by default.
/// # Errors
/// Returns the underlying writer error.
pub fn write_index_incompatible_error(
    mut writer: impl Write,
    report: &zg_engine::ErrorReport,
    options: crate::OutputOptions,
    terminal: bool,
) -> io::Result<()> {
    let theme = crate::theme::StatusTheme::new(options.color, terminal);
    writeln!(
        writer,
        "{}",
        theme.danger(&format!("Error: {}", report.message))
    )?;
    let command = if let Some(root) = report.workspace_root.as_deref() {
        let shell = if cfg!(windows) { " (PowerShell)" } else { "" };
        writeln!(
            writer,
            "\nRebuild the index for {} to continue{shell}:",
            theme.path(&crate::theme::display_path(root))
        )?;
        format!("zg --index --rebuild {}", quote_rebuild_root(root))
    } else {
        writeln!(
            writer,
            "\nRun the rebuild command with the index directory to continue:"
        )?;
        "zg --index --rebuild <index-directory>".to_owned()
    };
    writeln!(writer, "  {}", theme.path(&command))?;
    if options.debug {
        writeln!(
            writer,
            "\nDiagnostics:\n{}",
            crate::format_error_report(report)
        )?;
    }
    Ok(())
}

fn quote_rebuild_root(root: &Path) -> String {
    // Keep the actual absolute path: quoting a display-only `~` would prevent expansion.
    let path = output_path(root).display().to_string();
    if cfg!(windows) {
        format!("'{}'", path.replace('\'', "''"))
    } else if !path.is_empty()
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/_-.".contains(&byte))
    {
        path
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

/// Writes only native file paths, separated by newlines or NUL bytes.
///
/// # Errors
/// Returns the underlying writer error.
pub fn write_file_paths(
    mut writer: impl Write,
    paths: &[std::path::PathBuf],
    null: bool,
) -> io::Result<()> {
    for path in paths {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            writer.write_all(path.as_os_str().as_bytes())?;
        }
        #[cfg(not(unix))]
        writer.write_all(path.to_string_lossy().as_bytes())?;
        writer.write_all(if null { b"\0" } else { b"\n" })?;
    }
    writer.flush()
}

/// Writes a context reply in the stable CLI text layout.
///
/// # Errors
///
/// Returns the underlying writer error.
pub fn write_context_result(writer: impl Write, result: &ContextResult) -> io::Result<()> {
    write_rg_context_result(writer, result, false, |value| value)
}

fn write_rg_context_result(
    mut writer: impl Write,
    result: &ContextResult,
    color: bool,
    heading: impl Fn(String) -> String,
) -> io::Result<()> {
    if result.items.is_empty() {
        writeln!(writer, "{}", heading("No matches.".into()))?;
        return Ok(());
    }
    let mut previous_path: Option<&Path> = None;
    for item in &result.items {
        if previous_path != Some(item.relative_path.as_path()) {
            if previous_path.is_some() {
                writeln!(writer)?;
            }
            writeln!(
                writer,
                "{}",
                heading(output_path(&item.relative_path).display().to_string())
            )?;
            previous_path = Some(item.relative_path.as_path());
        }
        let content = item.content.trim_end();
        let content = if color {
            highlight_ranges(content, lexical_content_ranges(item))
        } else {
            content.into()
        };
        if let Some(first) = item.content_range.start_line() {
            writeln!(writer, "  {first}: {content}")?;
        } else {
            writeln!(writer, "  {content}")?;
        }
    }
    Ok(())
}

fn lexical_content_ranges(item: &ContextItem) -> impl Iterator<Item = (usize, usize)> + '_ {
    item.match_ranges.iter().filter_map(|range| {
        let ContentRange::Text {
            start_byte_offset: content_start,
            ..
        } = item.content_range
        else {
            return None;
        };
        let ContentRange::Text {
            start_byte_offset,
            end_byte_offset,
            ..
        } = range
        else {
            return None;
        };
        Some((
            start_byte_offset.checked_sub(content_start)?,
            end_byte_offset.checked_sub(content_start)?,
        ))
    })
}

/// Writes Node-compatible indexed-search status to the caller's diagnostic stream.
/// # Errors
/// Returns the underlying writer error.
pub fn write_context_status(mut writer: impl Write, result: &ContextResult) -> io::Result<()> {
    use zg_engine::api::context::result::ContextSource;
    if result.source != ContextSource::Index {
        return Ok(());
    }
    let has_drift =
        result.freshness.as_deref() == Some("possibly_stale") || result.has_stale_items();
    if !has_drift && result.indexing.is_none() {
        return Ok(());
    }
    writeln!(writer, "status: possibly_stale")?;
    let Some(state) = result
        .indexing
        .as_ref()
        .map(|indexing| indexing.state.as_str())
        .or(result.background_refresh.as_deref())
    else {
        return Ok(());
    };
    writeln!(writer, "results: served_from_current_index")?;
    write!(
        writer,
        "background_refresh: {}",
        if state == "off" { "idle" } else { state }
    )?;
    if let Some((completed, total)) = result
        .indexing
        .as_ref()
        .and_then(|indexing| indexing.completed.zip(indexing.total))
    {
        write!(writer, " ({completed}/{total})")?;
    }
    writeln!(writer)?;
    Ok(())
}

/// Writes concise terminal freshness diagnostics, preserving redirected output.
///
/// # Errors
/// Returns the underlying writer error.
pub fn write_context_status_with_options(
    mut writer: impl Write,
    result: &ContextResult,
    options: crate::OutputOptions,
    terminal: bool,
) -> io::Result<()> {
    use zg_engine::api::context::result::ContextSource;
    if !terminal {
        return write_context_status(writer, result);
    }
    if result.source != ContextSource::Index {
        return Ok(());
    }
    let has_drift =
        result.freshness.as_deref() == Some("possibly_stale") || result.has_stale_items();
    if !has_drift && result.indexing.is_none() {
        return Ok(());
    }
    let theme = StatusTheme::new(options.color, terminal);
    writeln!(
        writer,
        "{} Index may be out of date",
        theme.warning("Warning:")
    )?;
    writeln!(writer, "  Results use the current index")?;
    if let Some(state) = result
        .indexing
        .as_ref()
        .map(|indexing| indexing.state.as_str())
        .or(result.background_refresh.as_deref())
    {
        let state = if state == "off" { "idle" } else { state };
        write!(writer, "  Refresh: {state}")?;
        if let Some((completed, total)) = result
            .indexing
            .as_ref()
            .and_then(|indexing| indexing.completed.zip(indexing.total))
        {
            write!(writer, " · {completed}/{total} files")?;
        }
        writeln!(writer)?;
    }
    Ok(())
}

/// Writes context using the selected preview presentation.
/// # Errors
/// Returns the underlying writer error.
pub fn write_context_with_options(
    mut writer: impl Write,
    result: &ContextResult,
    options: crate::OutputOptions,
    terminal: bool,
) -> io::Result<()> {
    use zg_engine::api::context::result::ContextSource;
    let theme = StatusTheme::new(options.color, terminal);
    if result.source == ContextSource::Rg {
        return write_rg_context_result(writer, result, theme.color, |value| value);
    }
    context::write(&mut writer, result, options, terminal)
}


mod help;
pub use help::{HelpTopicError, help_text, print_help};

#[cfg(test)]
mod output_tests {
    use super::*;
    use crate::{OutputOptions, PreviewMode};
    use zg_engine::api::context::result::{
        ContextContentRole, ContextCoverage, ContextDiagnostics, ContextItemKind, ContextSource,
        MatchedBy,
    };

    #[test]
    pub(super) fn incompatible_index_without_a_root_requires_an_explicit_directory() {
        let report = zg_engine::EngineError::index_incompatible("missing root").report();
        let mut output = Vec::new();
        write_index_incompatible_error(&mut output, &report, OutputOptions::default(), false)
            .expect("render recovery guidance");
        let output = String::from_utf8(output).expect("UTF-8 output");
        assert!(output.contains("zg --index --rebuild <index-directory>"));
        assert!(
            !output
                .lines()
                .any(|line| line.trim() == "zg --index --rebuild")
        );
    }

    #[cfg(unix)]
    #[test]
    pub(super) fn file_output_preserves_non_utf8_path_bytes() {
        use std::os::unix::ffi::OsStringExt;
        let path = std::path::PathBuf::from(std::ffi::OsString::from_vec(b"file-\xff.ts".to_vec()));
        let mut output = Vec::new();
        write_file_paths(&mut output, &[path], true).expect("file output");
        assert_eq!(output, b"file-\xff.ts\0");
    }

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

    pub(super) fn indexed_result() -> ContextResult {
        ContextResult {
            query: "needle".into(),
            freshness: None,
            background_refresh: None,
            indexing: None,
            root: std::env::temp_dir(),
            source: ContextSource::Index,
            coverage: ContextCoverage::RankedSample,
            workspace_index: None,
            group_results: vec![],
            diagnostics: ContextDiagnostics::default(),
            items: vec![indexed_item()],
        }
    }

    #[test]
    pub(super) fn context_output_highlights_query_terms_in_source() {
        let mut result = indexed_result();
        result.query = "find ImportantSymbol".into();
        result.items[0].relative_path = "ImportantSymbol.rs".into();
        result.items[0].content = "İ 中文 ImportantSymbol here".into();
        result.items[0].metadata = Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(zg_engine::api::context::options::SymbolType::Function),
            symbol_name: Some("MetadataSymbol".into()),
            scope: Some("namespace".into()),
            signature: None,
            visibility: None,
            language: None,
            documentation: None,
        }));
        for source in [ContextSource::Index, ContextSource::Rg] {
            result.source = source;
            result.items[0].match_ranges = if source == ContextSource::Rg {
                let start = "İ 中文 ".len();
                let end = start + "ImportantSymbol".len();
                vec![ContentRange::Text {
                    start_line: 1,
                    end_line: 1,
                    start_byte_offset: start,
                    end_byte_offset: end,
                    start_byte_column: start,
                    end_byte_column: end,
                }]
            } else {
                Vec::new()
            };
            let original = result.clone();
            for preview in [
                PreviewMode::None,
                PreviewMode::Short,
                PreviewMode::Full,
                PreviewMode::Detail,
            ] {
                for (color, terminal, styled) in [
                    (crate::ColorMode::Always, false, true),
                    (crate::ColorMode::Never, true, false),
                    (crate::ColorMode::Auto, false, false),
                    (
                        crate::ColorMode::Auto,
                        true,
                        std::env::var_os("NO_COLOR").is_none(),
                    ),
                ] {
                    let mut output = Vec::new();
                    write_context_with_options(
                        &mut output,
                        &result,
                        OutputOptions {
                            preview,
                            color,
                            ..OutputOptions::default()
                        },
                        terminal,
                    )
                    .expect("context output");
                    let output = String::from_utf8(output).expect("UTF-8");
                    let expected = if styled {
                        "İ 中文 \x1b[1;33mImportantSymbol\x1b[0m here"
                    } else {
                        "İ 中文 ImportantSymbol here"
                    };
                    assert!(
                        output.contains(expected),
                        "{source:?} {color:?}: {output:?}"
                    );
                    assert_eq!(output.contains('\x1b'), styled);
                    assert!(output.contains("ImportantSymbol.rs"));
                    assert!(!output.contains("find ImportantSymbol"));
                    if source == ContextSource::Index {
                        let (label, value, scope) = if preview == PreviewMode::Detail {
                            ("Symbol:", "MetadataSymbol", "Scope:")
                        } else {
                            ("symbol:", "[function] MetadataSymbol", "scope:")
                        };
                        let expected = if styled {
                            format!("\x1b[35m{label}\x1b[0m {value}")
                        } else {
                            format!("{label} {value}")
                        };
                        assert!(output.contains(&expected), "{preview:?}: {output:?}");
                        let expected_scope = if styled {
                            format!("\x1b[35m{scope}\x1b[0m namespace")
                        } else {
                            format!("{scope} namespace")
                        };
                        assert!(output.contains(&expected_scope), "{output:?}");
                        assert!(!output.contains("\x1b[1;35m"), "{output:?}");
                    }
                    assert_eq!(result, original);
                }
            }
        }
    }

    #[test]
    pub(super) fn context_highlighting_follows_visible_preview_without_coloring_metadata_values() {
        let mut result = indexed_result();
        result.query = "needle".into();
        result.items[0].content = format!("{}needle\nneedle", "x".repeat(160));
        result.items[0].metadata = Some(EntityMetadata::Markdown(MarkdownMetadata {
            heading: Some("needle".into()),
            level: Some(1),
            scope: None,
        }));
        for (preview, expected_matches) in [
            (PreviewMode::None, 0),
            (PreviewMode::Short, 1),
            (PreviewMode::Full, 2),
        ] {
            let mut output = Vec::new();
            write_context_with_options(
                &mut output,
                &result,
                OutputOptions {
                    preview,
                    color: crate::ColorMode::Always,
                    ..OutputOptions::default()
                },
                false,
            )
            .expect("context preview output");
            let output = String::from_utf8(output).expect("UTF-8");
            assert_eq!(
                output.matches("\x1b[1;33mneedle\x1b[0m").count(),
                expected_matches
            );
            assert!(output.contains("\x1b[35mheading:\x1b[0m needle\n"));
        }
    }

    #[test]
    pub(super) fn context_formats_paths_without_rewriting_source_content() {
        let path = r"\\?\D:\workspace\sample.rs";
        let expected = if cfg!(windows) {
            r"D:\workspace\sample.rs"
        } else {
            path
        };
        let mut result = indexed_result();
        result.items[0].relative_path = path.into();
        result.items[0].content = path.into();
        let original = result.clone();
        for source in [ContextSource::Index, ContextSource::Rg] {
            result.source = source;
            let mut bytes = Vec::new();
            write_context_with_options(
                &mut bytes,
                &result,
                OutputOptions {
                    preview: PreviewMode::Full,
                    ..OutputOptions::default()
                },
                false,
            )
            .expect("context output");
            let text = String::from_utf8(bytes).expect("UTF-8");
            assert!(text.contains(expected));
            assert!(text.contains(&format!("1: {path}")));
        }
        result.source = original.source;
        assert_eq!(result, original);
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
                        crate::theme::StatusTheme::new(crate::ColorMode::Never, false),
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
    pub(super) fn context_status_is_independent_of_results_and_reports_index_progress() {
        use zg_engine::api::context::result::ContextIndexingStatus;
        let mut result = indexed_result();
        result.freshness = Some("fresh".into());
        result.background_refresh = Some("idle".into());
        result.items.clear();
        let render = |result: &ContextResult| {
            let mut output = Vec::new();
            super::write_context_status(&mut output, result).expect("status");
            String::from_utf8(output).expect("UTF-8")
        };
        assert_eq!(render(&result), "");
        result.indexing = Some(ContextIndexingStatus {
            state: "idle".into(),
            completed: Some(2),
            total: Some(3),
        });
        assert_eq!(
            render(&result),
            "status: possibly_stale\nresults: served_from_current_index\nbackground_refresh: idle (2/3)\n"
        );
        for state in ["queued", "running", "failed", "cancelled", "succeeded"] {
            result.indexing = Some(ContextIndexingStatus {
                state: state.into(),
                completed: None,
                total: Some(3),
            });
            assert_eq!(
                render(&result),
                format!(
                    "status: possibly_stale\nresults: served_from_current_index\nbackground_refresh: {state}\n"
                )
            );
        }
        result.indexing = None;
        result.freshness = Some("served_from_current_index".into());
        assert_eq!(render(&result), "");
        result.freshness = Some("possibly_stale".into());
        result.background_refresh = None;
        assert_eq!(render(&result), "status: possibly_stale\n");
        result.source = ContextSource::Rg;
        assert_eq!(render(&result), "");
    }

    #[test]
    pub(super) fn terminal_freshness_keeps_refresh_counts_and_redirected_contract() {
        use zg_engine::api::context::result::ContextIndexingStatus;
        let mut result = indexed_result();
        result.freshness = Some("possibly_stale".into());
        result.indexing = Some(ContextIndexingStatus {
            state: "running".into(),
            completed: Some(2),
            total: Some(3),
        });
        let options = OutputOptions {
            color: crate::ColorMode::Never,
            ..OutputOptions::default()
        };
        let mut terminal = Vec::new();
        super::write_context_status_with_options(&mut terminal, &result, options, true)
            .expect("terminal status");
        assert_eq!(
            String::from_utf8(terminal).expect("UTF-8"),
            "Warning: Index may be out of date\n  Results use the current index\n  Refresh: running · 2/3 files\n"
        );
        let mut redirected = Vec::new();
        let mut original = Vec::new();
        super::write_context_status_with_options(&mut redirected, &result, options, false)
            .expect("redirected status");
        super::write_context_status(&mut original, &result).expect("original status");
        assert_eq!(redirected, original);
    }

    #[test]
    pub(super) fn preview_modes_and_trace_preserve_indexed_result_information() {
        let mut result = indexed_result();
        let render = |preview, trace| {
            let mut buffer = Vec::new();
            write_context_with_options(
                &mut buffer,
                &result,
                OutputOptions {
                    trace,
                    preview,
                    ..OutputOptions::default()
                },
                false,
            )
            .expect("render");
            String::from_utf8(buffer).expect("UTF-8")
        };
        let minimal = render(PreviewMode::None, false);
        assert!(minimal.contains("#1 sample.rs:1-20"));
        assert!(minimal.contains("1\tline1"));
        assert!(!minimal.contains("2\tline2"));
        let short = render(PreviewMode::Short, false);
        assert!(short.contains("10: line10"));
        assert!(!short.contains("11: line11"));
        let full = render(PreviewMode::Full, true);
        assert!(full.contains("20: line20"));
        assert!(full.contains("score: 0.7500"));

        result.items[0].range = ContentRange::Text {
            start_line: 1,
            end_line: 21,
            start_byte_offset: 0,
            end_byte_offset: 131,
            start_byte_column: 0,
            end_byte_column: 0,
        };
        result.items[0].content.push('\n');
        result.items[0].content_range = result.items[0].range.clone();
        let mut buffer = Vec::new();
        write_context_with_options(&mut buffer, &result, OutputOptions::default(), false)
            .expect("render trailing newline");
        let rendered = String::from_utf8(buffer).expect("UTF-8");
        assert!(rendered.contains("sample.rs:1-20"));
        assert!(!rendered.contains("sample.rs:1-21"));
    }

    #[test]
    pub(super) fn symbol_preview_preserves_names_with_optional_classification() {
        let mut item = indexed_item();
        for (symbol_type, expected) in [
            (None, "symbol: User scope: app"),
            (
                Some(zg_engine::api::context::options::SymbolType::Enum),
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
                crate::theme::StatusTheme::new(crate::ColorMode::Never, false),
            )
            .expect("render symbol metadata");
            let rendered = String::from_utf8(buffer).expect("UTF-8");
            assert_eq!(rendered.lines().next(), Some(expected));
        }
    }
}

