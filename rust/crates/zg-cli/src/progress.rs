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

mod terminal;
pub(crate) use terminal::gradient_bar;
use terminal::*;

#[cfg(test)]
mod tests;
