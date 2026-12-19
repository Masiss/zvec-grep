//! Terminal progress rendering loop (extracted from terminal.rs).

use super::*;

impl Drop for TerminalOutput {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

pub(super) fn terminal_change_start(previous: &str, next: &str) -> Option<(usize, usize)> {
    let mut common = 0;
    for (left, right) in previous.chars().zip(next.chars()) {
        if left != right {
            break;
        }
        common += left.len_utf8();
    }
    // A completed reset needs no replay because each previous frame ends in the default style.
    let start = next[..common]
        .rfind("\x1b[")
        .filter(|&escape| !next[escape..common].starts_with("\x1b[0m"))
        .unwrap_or(common);
    let column = terminal_visible_width(&next[..start])?;
    (column > 0).then_some((start, column))
}

pub(super) fn terminal_visible_width(value: &str) -> Option<usize> {
    let mut characters = value.chars().peekable();
    let mut width = 0;
    while let Some(character) = characters.next() {
        if character == '\x1b' && characters.peek() == Some(&'[') {
            characters.next();
            let mut complete = false;
            for code in characters.by_ref() {
                if ('@'..='~').contains(&code) {
                    complete = true;
                    break;
                }
            }
            if !complete {
                return None;
            }
        } else {
            width += terminal_character_width(character)?;
        }
    }
    Some(width)
}

pub(super) fn green(value: &str, color: bool) -> String {
    crate::theme::StatusTheme { color }.index_accent(value)
}

pub(super) fn stage_record(progress: &IndexProgress, color: bool, unicode: bool) -> String {
    let stage = TerminalStage::of(progress);
    let detail = match stage {
        // This counter is pending candidates (the original batch on retry),
        // not files scanned. Do not label it as a scan size.
        TerminalStage::Scanning | TerminalStage::Finalizing => None,
        TerminalStage::Model => progress
            .embedding
            .as_ref()
            .and_then(|embedding| embedding.model.as_deref())
            .map(|model| clean(model, false)),
        TerminalStage::Indexing => progress.files_total.map(|total| {
            let indexed = progress.files_indexed.unwrap_or(0).min(total);
            let failures = progress
                .files_failed
                .filter(|count| *count > 0)
                .map_or_else(String::new, |count| format!(" · {count} failed"));
            format!("{indexed}/{total} files{failures}")
        }),
    };
    let glyph = green(if unicode { "◆" } else { "*" }, color);
    match detail {
        Some(detail) => format!("{glyph} {:<18}  {detail}", stage.label()),
        None => format!("{glyph} {}", stage.label()),
    }
}

pub(crate) fn gradient_bar(filled: usize, width: usize, color: bool, unicode: bool) -> String {
    let filled = filled.min(width);
    let (solid, empty) = if unicode { ("█", "░") } else { ("#", "-") };
    if !color {
        return solid.repeat(filled) + &empty.repeat(width - filled);
    }
    let mut bar = String::new();
    for index in 0..filled {
        // Match the reference's rounded interpolation across the filled portion.
        let interpolate = |start: usize, end: usize| {
            if filled <= 1 {
                end
            } else {
                start + ((end - start) * index + (filled - 1) / 2) / (filled - 1)
            }
        };
        let _ = write!(
            bar,
            "\x1b[38;2;{};{};{}m{solid}",
            interpolate(22, 134),
            interpolate(163, 239),
            interpolate(74, 172)
        );
    }
    let _ = write!(bar, "\x1b[0m\x1b[2m{}\x1b[0m", empty.repeat(width - filled));
    bar
}

pub(in crate::progress) fn format_terminal_progress(
    line: &mut String,
    progress: &IndexProgress,
    color: bool,
    unicode: bool,
    columns: usize,
    elapsed: Duration,
    tick: usize,
) {
    // Keep arbitrary diagnostics in durable output. Budget ambiguous Unicode
    // diamonds/blocks as two cells so CJK width preferences cannot wrap a live
    // row and leave stale fragments behind.
    let available = columns.saturating_sub(1);
    if available == 0 {
        return;
    }
    let stage = Stage::of(progress);
    let mut percent = None;
    let mut suffix = match stage {
        Stage::Indexing if progress.files_total.is_some_and(|total| total > 0) => {
            let total = progress.files_total.unwrap_or(0);
            let indexed = progress.files_indexed.unwrap_or(0).min(total);
            // Round ordinary percentages, but never claim 100% while files are
            // still pending. The bar itself rounds down to a whole cell.
            let value =
                usize::try_from((indexed as u128 * 100 + total as u128 / 2) / total as u128)
                    .unwrap_or(100)
                    .min(if indexed < total { 99 } else { 100 });
            percent = Some(value);
            format!("{value:>3}%  {indexed}/{total}")
        }
        Stage::FilesProcessed => {
            let total = progress.files_total.unwrap_or(0);
            format!("{total}/{total}")
        }
        Stage::Downloading => {
            let embedding = progress.embedding.as_ref();
            let downloaded = embedding
                .and_then(|embedding| embedding.downloaded_bytes)
                .unwrap_or(0);
            if let Some(total) = embedding
                .and_then(|embedding| embedding.total_bytes)
                .filter(|total| *total > 0)
            {
                let value =
                    usize::try_from(u128::from(downloaded.min(total)) * 100 / u128::from(total))
                        .unwrap_or(100);
                percent = Some(value);
                format!("{value:>3}%  {}/{}", bytes(downloaded), bytes(total))
            } else {
                format!("{} received", bytes(downloaded))
            }
        }
        _ => format!("{:.1}s elapsed", elapsed.as_secs_f64()),
    };
    if let Some(failed) = progress.files_failed.filter(|count| *count > 0) {
        let _ = write!(suffix, "  {failed} failed");
    }
    let label = TerminalStage::of(progress).label();
    let glyph = if unicode { "◆" } else { "*" };
    let glyph_width = if unicode { 2 } else { 1 };
    let prefix_width = glyph_width + 1 + 18 + 2;
    let bar_width =
        (available.saturating_sub(prefix_width + suffix.len() + 2) / glyph_width).min(20);
    if bar_width >= 4 {
        let _ = write!(line, "{} {label:<18}  ", green(glyph, color));
        if let Some(percent) = percent {
            line.push_str(&gradient_bar(
                bar_width * percent / 100,
                bar_width,
                color,
                unicode,
            ));
        } else {
            line.push_str(&activity_bar(bar_width, tick, color, unicode));
        }
        let _ = write!(line, "  {suffix}");
    } else {
        // Narrow terminals progressively drop the bar and counts. Reserve the
        // final column so terminals never wrap a repeatedly overwritten line.
        let compact = if let Some(percent) = percent {
            format!("{label} {percent}%")
        } else {
            format!("{label} {:.1}s", elapsed.as_secs_f64())
        };
        if available > compact.len() + glyph_width {
            let _ = write!(line, "{} {compact}", green(glyph, color));
        } else if available >= compact.len() {
            line.push_str(&compact);
        } else {
            line.push_str(&label[..label.len().min(available)]);
        }
    }
}

pub(in crate::progress) fn activity_bar(
    width: usize,
    tick: usize,
    color: bool,
    unicode: bool,
) -> String {
    let block = width.min(4);
    let travel = width - block;
    let position = if travel == 0 {
        0
    } else {
        let step = tick % (travel * 2);
        if step <= travel {
            step
        } else {
            travel * 2 - step
        }
    };
    let empty = if unicode { "░" } else { "-" };
    let lead = empty.repeat(position);
    let body = gradient_bar(block, width - position, color, unicode);
    if color {
        format!("\x1b[2m{lead}\x1b[0m{body}")
    } else {
        lead + &body
    }
}

pub(in crate::progress) fn format_progress(
    progress: &IndexProgress,
    terminal: bool,
) -> (String, String) {
    if let Some(embedding) = &progress.embedding
        && let Some(stage) = embedding.stage
    {
        let model = clean(
            embedding.model.as_deref().unwrap_or("embedding model"),
            terminal,
        );
        let label = match stage {
            IndexEmbeddingStage::Preparing => "Preparing model",
            IndexEmbeddingStage::Downloading => "Downloading model",
            IndexEmbeddingStage::Ready => "Model ready",
            IndexEmbeddingStage::Warning => "Model warning",
        };
        let mut line = format!("{label}: {model}");
        if let Some(downloaded) = embedding.downloaded_bytes {
            if let Some(total) = embedding.total_bytes.filter(|total| *total > 0) {
                let percent = downloaded
                    .saturating_mul(100)
                    .checked_div(total)
                    .unwrap_or(0)
                    .min(100);
                let _ = write!(line, " {percent}% ({}/{})", bytes(downloaded), bytes(total));
            } else {
                let _ = write!(line, " {}", bytes(downloaded));
            }
        }
        if let Some(message) = &embedding.message {
            let _ = write!(line, " — {}", clean(message, terminal));
        }
        return (label.into(), line);
    }
    let label = match Stage::of(progress) {
        Stage::Scanning => "Scanning",
        Stage::FilesProcessed => "Files processed",
        Stage::Optimizing => "Optimizing index",
        Stage::Saving => "Saving index",
        Stage::Finishing => "Finishing index",
        _ => "Indexing",
    };
    let mut line = label.to_owned();
    if let Some(total) = progress.files_total {
        if let Some(indexed) = progress.files_indexed {
            let _ = write!(line, ": {indexed}/{total} files");
        } else {
            let _ = write!(line, ": {total} files");
        }
    }
    if let Some(failed) = progress.files_failed.filter(|failed| *failed > 0) {
        let _ = write!(line, ", {failed} failed");
    }
    if let Some(detail) = &progress.detail
        && detail != DETAIL_FINALIZING_INDEX
        && detail != DETAIL_SAVING_INDEX
        && detail != DETAIL_INDEXING_COMPLETE
    {
        let _ = write!(line, " — {}", clean(detail, terminal));
    }
    (label.into(), line)
}

pub(super) fn bytes(value: u64) -> String {
    if value >= 1024 * 1024 {
        format!("{} MiB", value / (1024 * 1024))
    } else if value >= 1024 {
        format!("{} KiB", value / 1024)
    } else {
        format!("{value} B")
    }
}

pub(super) fn clean(value: &str, terminal: bool) -> String {
    // Keep live terminal output compact, but retain complete diagnostics in logs.
    value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(if terminal { 100 } else { usize::MAX })
        .collect()
}
