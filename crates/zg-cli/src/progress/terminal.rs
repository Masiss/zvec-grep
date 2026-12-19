//! Terminal progress rendering (extracted from progress.rs).

use super::*;

impl PlainOutput {
    pub(super) fn report(&mut self, progress: &IndexProgress) -> io::Result<()> {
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
pub(super) enum Stage {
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
    pub(super) fn of(progress: &IndexProgress) -> Self {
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
pub(super) enum TerminalStage {
    Scanning,
    Model,
    Indexing,
    Finalizing,
}

impl TerminalStage {
    pub(super) fn of(progress: &IndexProgress) -> Self {
        match Stage::of(progress) {
            Stage::Scanning => Self::Scanning,
            Stage::Preparing | Stage::Downloading | Stage::ModelReady | Stage::Warning => {
                Self::Model
            }
            Stage::Indexing | Stage::FilesProcessed => Self::Indexing,
            Stage::Optimizing | Stage::Saving | Stage::Finishing => Self::Finalizing,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Scanning => "Scanning workspace",
            Self::Model => "Preparing model",
            Self::Indexing => "Indexing files",
            Self::Finalizing => "Finalizing index",
        }
    }
}

pub(super) struct TerminalOutput {
    pub(super) writer: Box<dyn Write + Send>,
    pub(super) color: bool,
    pub(super) unicode: bool,
    pub(super) latest: Option<IndexProgress>,
    pub(super) stage: Option<TerminalStage>,
    pub(super) stage_started: Instant,
    pub(super) frame: String,
    pub(super) previous_line: String,
    pub(super) visible: bool,
    pub(super) columns: usize,
    pub(super) width_checked: Option<Instant>,
    pub(super) tick: usize,
}

pub(super) fn render_loop(state: &(Mutex<PendingProgress>, Condvar), output: &mut TerminalOutput) {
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
    pub(super) fn render(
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

    pub(super) fn finish(&mut self) -> io::Result<()> {
        if self.visible {
            self.visible = false;
            self.writer.write_all(b"\r\x1b[K")?;
            self.writer.flush()?;
        }
        Ok(())
    }
}

mod render;
use render::*;
#[cfg(test)]
pub(in crate::progress) use render::{activity_bar, format_progress, format_terminal_progress};
pub(crate) use render::gradient_bar;
