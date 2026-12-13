use crate::{ColorMode, terminal::terminal_character_width};
use std::fmt::Write as _;
use std::{
    io::{self, Write},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use zg_engine::api::index::progress::{
    DETAIL_FINALIZING_INDEX, DETAIL_INDEXING_COMPLETE, DETAIL_SAVING_INDEX, IndexEmbeddingStage,
    IndexProgress, IndexProgressPhase, IndexProgressReporter,
};

/// Retains major index stages and finishes the active line on success or failure.
pub struct IndexProgressDisplay {
    state: ProgressState,
    worker: Mutex<Option<JoinHandle<()>>>,
}

const FRAME_INTERVAL: Duration = Duration::from_millis(125);
const MAX_PENDING_STAGES: usize = 16;

#[derive(Clone)]
enum ProgressState {
    Terminal(Arc<(Mutex<PendingProgress>, Condvar)>),
    Plain(Arc<Mutex<PlainOutput>>),
}

#[derive(Default)]
struct PendingProgress {
    latest: Option<IndexProgress>,
    transitions: Vec<IndexProgress>,
    files_total: Option<usize>,
    files_indexed: Option<usize>,
    files_failed: Option<usize>,
    warnings: Vec<IndexProgress>,
    started: bool,
    finished: bool,
}

impl PendingProgress {
    fn update_latest(&mut self, mut progress: IndexProgress) {
        // Keep counts across both coalesced events and consumed frames. Scanning
        // resets them, even when that event is replaced before the next frame.
        // Stage, detail, and embedding always belong to the newest event.
        if progress.phase != IndexProgressPhase::Scanning {
            progress.files_total = progress.files_total.or(self.files_total);
            progress.files_indexed = progress.files_indexed.or(self.files_indexed);
            progress.files_failed = progress.files_failed.or(self.files_failed);
        }
        self.files_total = progress.files_total;
        self.files_indexed = progress.files_indexed;
        self.files_failed = progress.files_failed;
        // Coalesce counts within a phase, but keep the last snapshot of phases
        // that finish between frames. Small workspaces must not lose their
        // entire history just because they finish before the next 8 Hz tick.
        if self
            .latest
            .as_ref()
            .is_some_and(|previous| TerminalStage::of(previous) != TerminalStage::of(&progress))
            && let Some(previous) = self.latest.take()
        {
            // Keep the UI queue bounded even if its writer is stalled while
            // an external reporter repeatedly changes phases.
            if self.transitions.len() == MAX_PENDING_STAGES {
                self.transitions.remove(0);
            }
            self.transitions.push(previous);
        }
        self.latest = Some(progress);
    }
}

struct PlainOutput {
    writer: Box<dyn Write + Send>,
    last: Option<(Stage, Instant, String)>,
    finished: bool,
}

impl IndexProgressDisplay {
    #[must_use]
    pub fn new(writer: impl Write + Send + 'static, terminal: bool, color: ColorMode) -> Self {
        let term = std::env::var("TERM").unwrap_or_default();
        if !terminal || term == "dumb" {
            return Self {
                state: ProgressState::Plain(Arc::new(Mutex::new(PlainOutput {
                    writer: Box::new(writer),
                    last: None,
                    finished: false,
                }))),
                worker: Mutex::new(None),
            };
        }
        Self::terminal(writer, color, !cfg!(windows) && term != "linux")
    }

    fn terminal(writer: impl Write + Send + 'static, color: ColorMode, unicode: bool) -> Self {
        let pending = Arc::new((Mutex::new(PendingProgress::default()), Condvar::new()));
        let state = Arc::clone(&pending);
        let worker = thread::spawn(move || {
            let mut output = TerminalOutput {
                writer: Box::new(writer),
                color: color == ColorMode::Always
                    || (color == ColorMode::Auto && std::env::var_os("NO_COLOR").is_none()),
                unicode,
                latest: None,
                stage: None,
                stage_started: Instant::now(),
                frame: String::with_capacity(512),
                previous_line: String::new(),
                visible: false,
                columns: 80,
                width_checked: None,
                tick: 0,
            };
            render_loop(&state, &mut output);
        });
        Self {
            state: ProgressState::Terminal(pending),
            worker: Mutex::new(Some(worker)),
        }
    }

    #[must_use]
    pub fn reporter(&self) -> IndexProgressReporter {
        let state = self.state.clone();
        IndexProgressReporter::new(move |progress| {
            match &state {
                ProgressState::Terminal(state) => {
                    let (pending, wake) = &**state;
                    let mut pending = pending
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if pending.finished {
                        return;
                    }
                    // The producer merges scalar counts and moves owned events.
                    // Formatting, terminal size queries, and I/O happen on the
                    // renderer, outside this short lock.
                    if Stage::of(&progress) == Stage::Warning {
                        pending.warnings.push(progress);
                    } else {
                        pending.update_latest(progress);
                    }
                    if !pending.started {
                        pending.started = true;
                        wake.notify_one();
                    }
                }
                ProgressState::Plain(output) => {
                    if let Ok(mut output) = output.lock() {
                        // Progress output is best-effort and must not abort index work.
                        let _ = output.report(&progress);
                    }
                }
            }
        })
    }

    pub fn finish(&self) {
        match &self.state {
            ProgressState::Terminal(state) => {
                let (pending, wake) = &**state;
                pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .finished = true;
                wake.notify_one();
                // Joining ensures the live line is cleared before a summary or an
                // error is printed. The condition variable makes this immediate.
                if let Some(worker) = self
                    .worker
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take()
                {
                    let _ = worker.join();
                }
            }
            ProgressState::Plain(output) => {
                if let Ok(mut output) = output.lock() {
                    output.finished = true;
                }
            }
        }
    }
}

impl Drop for IndexProgressDisplay {
    fn drop(&mut self) {
        self.finish();
    }
}

impl PlainOutput {
    fn report(&mut self, progress: &IndexProgress) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        let stage = Stage::of(progress);
        let now = Instant::now();
        if let Some((previous_stage, time, _)) = &self.last
            && *previous_stage == stage
            && stage != Stage::Warning
            && now.duration_since(*time) < Duration::from_secs(15)
        {
            return Ok(());
        }
        let (_, line) = format_progress(progress, false);
        if stage != Stage::Warning
            && self
                .last
                .as_ref()
                .is_some_and(|(previous_stage, _, previous_line)| {
                    *previous_stage == stage && previous_line == &line
                })
        {
            return Ok(());
        }
        self.writer.write_all(format!("{line}\n").as_bytes())?;
        self.writer.flush()?;
        self.last = Some((stage, now, line));
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Scanning,
    Indexing,
    FilesProcessed,
    Optimizing,
    Saving,
    Finishing,
    Preparing,
    Downloading,
    ModelReady,
    Warning,
}

impl Stage {
    fn of(progress: &IndexProgress) -> Self {
        if progress.phase == IndexProgressPhase::Done {
            return Self::Finishing;
        }
        if progress.phase == IndexProgressPhase::Finalizing {
            return if progress.detail.as_deref() == Some(DETAIL_SAVING_INDEX) {
                Self::Saving
            } else {
                Self::Optimizing
            };
        }
        if let Some(stage) = progress
            .embedding
            .as_ref()
            .and_then(|embedding| embedding.stage)
        {
            return match stage {
                IndexEmbeddingStage::Preparing => Self::Preparing,
                IndexEmbeddingStage::Downloading => Self::Downloading,
                IndexEmbeddingStage::Ready => Self::ModelReady,
                IndexEmbeddingStage::Warning => Self::Warning,
            };
        }
        match (progress.phase, progress.detail.as_deref()) {
            (_, Some(DETAIL_FINALIZING_INDEX)) => Self::Optimizing,
            (_, Some(DETAIL_SAVING_INDEX)) => Self::Saving,
            (IndexProgressPhase::Scanning, _) => Self::Scanning,
            (IndexProgressPhase::Indexing, _)
                if progress.files_total.is_some_and(|total| {
                    total > 0 && progress.files_indexed.unwrap_or(0) >= total
                }) =>
            {
                Self::FilesProcessed
            }
            _ => Self::Indexing,
        }
    }
}

/// User-facing milestones. Model substeps and the optimize/save/cleanup tail
/// stay on one stable heading instead of rapidly replacing each other's labels.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TerminalStage {
    Scanning,
    Model,
    Indexing,
    Finalizing,
}

impl TerminalStage {
    fn of(progress: &IndexProgress) -> Self {
        match Stage::of(progress) {
            Stage::Scanning => Self::Scanning,
            Stage::Preparing | Stage::Downloading | Stage::ModelReady | Stage::Warning => {
                Self::Model
            }
            Stage::Indexing | Stage::FilesProcessed => Self::Indexing,
            Stage::Optimizing | Stage::Saving | Stage::Finishing => Self::Finalizing,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Scanning => "Scanning workspace",
            Self::Model => "Preparing model",
            Self::Indexing => "Indexing files",
            Self::Finalizing => "Finalizing index",
        }
    }
}

struct TerminalOutput {
    writer: Box<dyn Write + Send>,
    color: bool,
    unicode: bool,
    latest: Option<IndexProgress>,
    stage: Option<TerminalStage>,
    stage_started: Instant,
    frame: String,
    previous_line: String,
    visible: bool,
    columns: usize,
    width_checked: Option<Instant>,
    tick: usize,
}

fn render_loop(state: &(Mutex<PendingProgress>, Condvar), output: &mut TerminalOutput) {
    let (pending, wake) = state;
    let mut pending = pending
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    while !pending.started && !pending.finished {
        pending = wake
            .wait(pending)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    loop {
        let latest = pending.latest.take();
        let transitions = std::mem::take(&mut pending.transitions);
        let warnings = std::mem::take(&mut pending.warnings);
        let finished = pending.finished;
        drop(pending);
        let started = Instant::now();
        // In particular, no producer lock is held across a blocked terminal write.
        if output
            .render(transitions, latest, warnings, started, finished)
            .is_err()
            || finished
        {
            state
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .finished = true;
            let _ = output.finish();
            return;
        }
        pending = state
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let remaining = FRAME_INTERVAL.saturating_sub(started.elapsed());
        (pending, _) = wake
            .wait_timeout_while(pending, remaining, |pending| !pending.finished)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}

impl TerminalOutput {
    fn render(
        &mut self,
        transitions: Vec<IndexProgress>,
        latest: Option<IndexProgress>,
        warnings: Vec<IndexProgress>,
        now: Instant,
        finished: bool,
    ) -> io::Result<()> {
        self.frame.clear();
        for progress in transitions.into_iter().chain(latest) {
            let stage = TerminalStage::of(&progress);
            if self.stage != Some(stage) {
                if let Some(previous) = &self.latest
                    // The pipeline announces indexing before preparing its
                    // model. Do not retain that zero-work placeholder.
                    && !(stage == TerminalStage::Model
                        && self.stage == Some(TerminalStage::Indexing)
                        && previous.files_indexed.unwrap_or(0) == 0)
                {
                    // Replace the active row with a durable, non-animated
                    // record. No cursor-up movement or full-screen clearing:
                    // history can wrap and resize like ordinary terminal text.
                    self.frame.push('\r');
                    self.frame
                        .push_str(&stage_record(previous, self.color, self.unicode));
                    self.frame.push_str("\x1b[K\r\n");
                    self.visible = false;
                    self.previous_line.clear();
                }
                self.stage_started = now;
                self.tick = 0;
                self.stage = Some(stage);
            }
            self.latest = Some(progress);
        }
        if !warnings.is_empty() && self.visible {
            self.frame.push_str("\r\x1b[K");
        }
        let warned = !warnings.is_empty();
        for warning in warnings {
            // Warnings are durable output, never a replaceable animation frame.
            // Keep their complete diagnostic text even on narrow terminals.
            self.frame.push_str(if self.color {
                "\x1b[33m!\x1b[0m "
            } else {
                "! "
            });
            self.frame.push_str(&format_progress(&warning, false).1);
            self.frame.push_str("\r\n");
        }
        if !finished && let Some(progress) = &self.latest {
            if self
                .width_checked
                .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(1))
            {
                let columns = crossterm::terminal::size()
                    .ok()
                    .map(|(width, _)| usize::from(width))
                    .filter(|width| *width > 0)
                    .or_else(|| {
                        std::env::var("COLUMNS")
                            .ok()
                            .and_then(|value| value.parse().ok())
                    })
                    .unwrap_or(80);
                if self.columns != columns {
                    self.previous_line.clear();
                }
                self.columns = columns;
                self.width_checked = Some(now);
            }
            // Signals can terminate explicit indexing without running Drop.
            // Preserve cursor visibility; interactive sessions own that state.
            self.visible = true;
            let mut line = String::new();
            format_terminal_progress(
                &mut line,
                progress,
                self.color,
                self.unicode,
                self.columns,
                now.duration_since(self.stage_started),
                self.tick,
            );
            // Overwrite the changed text before clearing the old tail, and
            // submit one complete frame without a standalone clear-line write.
            if warned || self.previous_line.is_empty() {
                self.frame.push('\r');
                self.frame.push_str(&line);
                self.frame.push_str("\x1b[K");
            } else if line != self.previous_line {
                if let Some((byte, column)) = terminal_change_start(&self.previous_line, &line) {
                    let _ = write!(self.frame, "\x1b[{}G{}\x1b[K", column + 1, &line[byte..]);
                } else {
                    self.frame.push('\r');
                    self.frame.push_str(&line);
                    self.frame.push_str("\x1b[K");
                }
            }
            self.previous_line = line;
            self.tick = self.tick.wrapping_add(1);
        }
        if !self.frame.is_empty() {
            self.writer.write_all(self.frame.as_bytes())?;
            self.writer.flush()?;
        }
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        if self.visible {
            self.visible = false;
            self.writer.write_all(b"\r\x1b[K")?;
            self.writer.flush()?;
        }
        Ok(())
    }
}

impl Drop for TerminalOutput {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

fn terminal_change_start(previous: &str, next: &str) -> Option<(usize, usize)> {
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

fn terminal_visible_width(value: &str) -> Option<usize> {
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

fn green(value: &str, color: bool) -> String {
    crate::theme::StatusTheme { color }.index_accent(value)
}

fn stage_record(progress: &IndexProgress, color: bool, unicode: bool) -> String {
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

fn format_terminal_progress(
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

fn activity_bar(width: usize, tick: usize, color: bool, unicode: bool) -> String {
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

fn format_progress(progress: &IndexProgress, terminal: bool) -> (String, String) {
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

fn bytes(value: u64) -> String {
    if value >= 1024 * 1024 {
        format!("{} MiB", value / (1024 * 1024))
    } else if value >= 1024 {
        format!("{} KiB", value / 1024)
    } else {
        format!("{value} B")
    }
}

fn clean(value: &str, terminal: bool) -> String {
    // Keep live terminal output compact, but retain complete diagnostics in logs.
    value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(if terminal { 100 } else { usize::MAX })
        .collect()
}

#[cfg(test)]
mod tests;
