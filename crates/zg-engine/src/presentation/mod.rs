//! Canonical plain-text presentation for context/search results.
//!
//! CLI and MCP surfaces share result formatting primitives and option
//! semantics. Interface parsing, wiring and terminal lifecycle stay in their
//! adapters. Color is an explicit resolved boolean for the output stream.

mod compact;
mod context;
mod highlight;
mod preview;
mod theme;

#[cfg(test)]
mod tests;

use std::{
    io::{self, Write},
    path::Path,
};

use crate::api::context::result::{ContentRange, ContextItem, ContextResult};

pub use theme::StatusTheme;

/// Context result preview depth.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PreviewMode {
    None,
    #[default]
    Short,
    Full,
    Detail,
}

/// Formatting options shared by context/search presenting surfaces.
#[derive(Clone, Copy, Debug, Default)]
pub struct OutputOptions {
    pub debug: bool,
    pub trace: bool,
    pub preview: PreviewMode,
    pub color: bool,
}

/// Writes context using the selected preview presentation.
///
/// # Errors
/// Returns the underlying writer error.
pub fn write_context_with_options(
    writer: impl Write,
    result: &ContextResult,
    options: OutputOptions,
) -> io::Result<()> {
    use crate::api::context::result::ContextSource;
    let theme = StatusTheme::new(options.color);
    if result.source == ContextSource::Rg {
        return write_rg_context_result(writer, result, theme.color, |value| value);
    }
    let mut writer = writer;
    context::write(&mut writer, result, options)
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
                heading(
                    crate::api::paths::output_path(&item.relative_path)
                        .display()
                        .to_string()
                )
            )?;
            previous_path = Some(item.relative_path.as_path());
        }
        let content = item.content.trim_end();
        let content = if color {
            highlight::highlight_ranges(content, lexical_content_ranges(item))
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
    use crate::api::context::result::ContextSource;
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

pub(crate) mod retrieval;
