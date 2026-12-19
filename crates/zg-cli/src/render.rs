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
    fmt::Write as _,
    io::{self, Write},
    path::Path,
};

use thiserror::Error;
use zg_engine::api::context::{
    ContextResult,
    result::{ContentRange, ContextItem},
};

use crate::{highlight::highlight_ranges, output_path, theme::StatusTheme};

/// Formats engine diagnostics for the CLI without changing the engine error contract.
#[must_use]
pub fn format_error_report(report: &zg_engine::ErrorReport) -> String {
    let mut output = format!("Error[{}]: {}", report.code, report.message);
    if let Some(help) = &report.help {
        let _ = write!(output, "\nHelp: {help}");
    }
    let _ = write!(output, "\nError location: {}", report.origin);
    if let Some(reported_at) = &report.reported_at {
        let _ = write!(output, "\nReporting location: {reported_at}");
    }
    output
}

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
        writeln!(writer, "\nDiagnostics:\n{}", format_error_report(report))?;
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
pub use help::{help_text, print_help};

#[cfg(test)]
mod output_tests;
