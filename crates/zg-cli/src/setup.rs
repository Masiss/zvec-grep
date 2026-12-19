//! Terminal index setup, with independent selection positions for both model tabs.

mod credential;
pub use credential::prompt_setup_credential;

use std::{
    io::{self, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use crossterm::{
    cursor::{Hide, MoveDown, MoveToColumn, MoveUp, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    queue,
    terminal::{self, Clear, ClearType},
};
use tokio_util::sync::CancellationToken;
use zg_engine::{
    api::index::setup::{EmbeddingChoice, IndexSetup},
    authorization::IndexAuthorization,
};

use crate::{
    ColorMode,
    theme::{StatusTheme, clean, display_path},
};

const NO_INDEX_PREFIX: &str = "The directory ";
const NO_INDEX_SUFFIX: &str = " has not been indexed yet.";
const COMPACT_NO_INDEX_PREFIX: &str = "Not indexed: ";
const LOCAL_MODEL_TABS: &str = "  [ Local models ]    Remote models";
const REMOTE_MODEL_TABS: &str = "    Local models    [ Remote models ]";

struct TerminalSession {
    was_raw: bool,
}

impl TerminalSession {
    fn new() -> io::Result<Self> {
        let was_raw = terminal::is_raw_mode_enabled()?;
        terminal::enable_raw_mode()?;
        let session = Self { was_raw };
        crossterm::execute!(io::stderr(), Hide)?;
        Ok(session)
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = crossterm::execute!(io::stderr(), Show);
        if !self.was_raw {
            let _ = terminal::disable_raw_mode();
        }
    }
}

fn cancelled(key: KeyEvent) -> bool {
    key.code == KeyCode::Esc
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

struct RenderedLine {
    text: String,
    widths: Vec<usize>,
}

impl RenderedLine {
    fn wrapped_rows(&self, columns: usize) -> usize {
        let mut rows = 1;
        let mut occupied = 0;
        for &width in &self.widths {
            let width = width.min(columns);
            // A wide character wraps early when only the final column remains.
            if occupied + width > columns {
                rows += 1;
                occupied = 0;
            }
            occupied += width;
        }
        rows
    }
}

fn color_model_tabs(line: &str, theme: StatusTheme) -> String {
    let Some(start) = line.find('[') else {
        return theme.muted(line);
    };
    let end = line[start..]
        .find(']')
        .map_or(line.len(), |offset| start + offset + 1);
    format!(
        "{}{}{}",
        theme.muted(&line[..start]),
        theme.selected_tab(&line[start..end]),
        theme.muted(&line[end..])
    )
}

fn color_model_row(line: &str, theme: StatusTheme) -> String {
    if line.trim_start().starts_with('›') {
        theme.success(line)
    } else {
        line.to_owned()
    }
}

fn directory_title(root: &Path) -> String {
    format!(
        "{NO_INDEX_PREFIX}{}{NO_INDEX_SUFFIX}",
        clean(&display_path(root))
    )
}

fn character_columns(character: char) -> usize {
    unicode_width::UnicodeWidthChar::width(character).unwrap_or(0)
}

fn title_ranges(title: &str, columns: u16) -> Vec<std::ops::Range<usize>> {
    let width = usize::from(columns).max(1);
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < title.len() {
        let mut used_columns = 0;
        let mut end = start;
        for character in title[start..].chars() {
            let next_columns = used_columns + character_columns(character);
            if end > start && next_columns > width {
                break;
            }
            used_columns = next_columns;
            end += character.len_utf8();
        }
        if end < title.len()
            && let Some(space) = title[start..end].rfind(' ')
            && title[start..start + space]
                .chars()
                .map(character_columns)
                .sum::<usize>()
                >= width / 2
        {
            end = start + space + 1;
        }
        ranges.push(start..end);
        start = end;
    }
    ranges
}

fn color_directory_title(title: &str, columns: u16, theme: StatusTheme) -> Vec<String> {
    let (path_start, path_end) = if title.starts_with(NO_INDEX_PREFIX) {
        (NO_INDEX_PREFIX.len(), title.len() - NO_INDEX_SUFFIX.len())
    } else {
        (COMPACT_NO_INDEX_PREFIX.len().min(title.len()), title.len())
    };
    title_ranges(title, columns)
        .into_iter()
        .map(|row| {
            let start = path_start.clamp(row.start, row.end);
            let end = path_end.clamp(row.start, row.end);
            format!(
                "{}{}{}",
                theme.warning(&title[row.start..start]),
                theme.path(&title[start..end]),
                theme.warning(&title[end..row.end])
            )
        })
        .collect()
}

#[derive(Default)]
struct Screen {
    lines: Vec<RenderedLine>,
    size: Option<(u16, u16)>,
}

impl Screen {
    fn rewind(&self, output: &mut impl Write, columns: u16, rows: u16) -> io::Result<()> {
        let columns = usize::from(columns).max(1);
        let reflowed = self
            .size
            .is_some_and(|(previous, _)| usize::from(previous.saturating_add(1)) != columns);
        // A width change can reflow printed rows before redraw or exit.
        let previous_rows = if reflowed {
            self.lines
                .iter()
                .map(|line| line.wrapped_rows(columns))
                .sum()
        } else {
            self.lines.len()
        };
        let visible_previous = previous_rows.min(usize::from(rows.saturating_sub(1)));
        queue!(output, MoveToColumn(0))?;
        if visible_previous > 0 {
            queue!(
                output,
                MoveUp(u16::try_from(visible_previous).unwrap_or(u16::MAX))
            )?;
        }
        queue!(output, Clear(ClearType::FromCursorDown))
    }

    fn clear(&mut self) -> io::Result<()> {
        let (columns, rows) = terminal::size().unwrap_or_else(|_| {
            self.size.map_or((80, 24), |(columns, rows)| {
                (columns.saturating_add(1), rows)
            })
        });
        let mut frame = Vec::new();
        self.rewind(&mut frame, columns, rows)?;
        let mut output = io::stderr().lock();
        output.write_all(&frame)?;
        output.flush()?;
        self.lines.clear();
        Ok(())
    }

    fn draw(&mut self, lines: &[String], color: ColorMode) -> io::Result<()> {
        self.draw_with_model_styles(lines, color, false)
    }

    fn draw_with_model_styles(
        &mut self,
        lines: &[String],
        color: ColorMode,
        model_selection: bool,
    ) -> io::Result<()> {
        let (columns, rows) = terminal::size().unwrap_or((80, 24));
        let mut output = io::stderr().lock();
        self.draw_to(
            &mut output,
            lines,
            columns.saturating_sub(1),
            rows,
            color,
            model_selection,
        )
    }

    fn draw_to(
        &mut self,
        output: &mut impl Write,
        lines: &[String],
        columns: u16,
        rows: u16,
        color: ColorMode,
        model_selection: bool,
    ) -> io::Result<()> {
        let theme = crate::theme::status_theme(color, crate::stderr_supports_ansi());
        let rendered = render_lines(lines, usize::from(columns), theme, model_selection);
        let resized = self.size.is_some_and(|size| size != (columns, rows));
        let previous_len = if resized { 0 } else { self.lines.len() };
        let mut frame = Vec::new();
        if resized {
            self.rewind(&mut frame, columns.saturating_add(1), rows)?;
        }
        // Repaint only changed rows so navigation never blanks the whole prompt.
        for (index, line) in rendered.iter().enumerate().take(previous_len) {
            if self.lines[index].text == line.text {
                continue;
            }
            let distance = u16::try_from(previous_len - index).unwrap_or(u16::MAX);
            queue!(frame, MoveToColumn(0), MoveUp(distance))?;
            write!(frame, "{}", line.text)?;
            queue!(
                frame,
                Clear(ClearType::UntilNewLine),
                MoveToColumn(0),
                MoveDown(distance)
            )?;
        }
        for line in rendered.iter().skip(previous_len) {
            write!(frame, "{}\r\n", line.text)?;
        }
        if previous_len > rendered.len() {
            queue!(
                frame,
                MoveToColumn(0),
                MoveUp(u16::try_from(previous_len - rendered.len()).unwrap_or(u16::MAX)),
                Clear(ClearType::FromCursorDown)
            )?;
        }
        if !frame.is_empty() {
            output.write_all(&frame)?;
            output.flush()?;
        }
        self.lines = rendered;
        self.size = Some((columns, rows));
        Ok(())
    }
}

#[cfg(test)]
fn render_screen(
    lines: &[String],
    columns: usize,
    theme: StatusTheme,
    model_selection: bool,
) -> Vec<u8> {
    let mut body = String::new();
    for line in render_lines(lines, columns, theme, model_selection) {
        body.push_str(&line.text);
        body.push_str("\r\n");
    }
    body.into_bytes()
}

fn render_lines(
    lines: &[String],
    columns: usize,
    theme: StatusTheme,
    model_selection: bool,
) -> Vec<RenderedLine> {
    let mut rendered = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if model_selection
            && index == 0
            && (line.starts_with(NO_INDEX_PREFIX) || line.starts_with(COMPACT_NO_INDEX_PREFIX))
        {
            let columns = u16::try_from(columns).unwrap_or(u16::MAX);
            let styled = color_directory_title(line, columns, theme);
            for (row, text) in title_ranges(line, columns).into_iter().zip(styled) {
                rendered.push(RenderedLine {
                    text,
                    widths: line[row].chars().map(character_columns).collect(),
                });
            }
        } else {
            rendered.push(render_line(line, columns, theme, model_selection));
        }
    }
    rendered
}

fn render_line(
    value: &str,
    columns: usize,
    theme: StatusTheme,
    model_selection: bool,
) -> RenderedLine {
    let model_tabs = model_selection && matches!(value, LOCAL_MODEL_TABS | REMOTE_MODEL_TABS);
    let line = crate::theme::truncate(value, columns);
    let widths = line.chars().map(character_columns).collect();
    let styled = if model_tabs {
        color_model_tabs(&line, theme)
    } else if model_selection && (line.starts_with("  › ") || line.starts_with("    ")) {
        color_model_row(&line, theme)
    } else if let Some(selected) = line.strip_prefix("  ✓ ") {
        format!("  {} {selected}", theme.success("✓"))
    } else if let Some(error) = line.strip_prefix("  × ") {
        format!("  {} {error}", theme.danger("×"))
    } else if let Some(warning) = line.strip_prefix("  ! ") {
        format!("  {} {warning}", theme.warning("!"))
    } else if line.starts_with("  ↑/↓")
        || line.starts_with("  Enter ")
        || line.starts_with("  Workspace  ")
        || line.starts_with("  Endpoint   ")
        || line.starts_with("  ~/")
        || line.starts_with("  /")
        || line.starts_with("  Type or paste ")
    {
        theme.muted(&line)
    } else {
        line
    };
    RenderedLine {
        text: styled,
        widths,
    }
}

pub struct ModelSelection {
    setup: IndexSetup,
    tab: usize,
    positions: [usize; 2],
}

#[derive(Debug, Eq, PartialEq)]
enum SelectionResult {
    Selected(EmbeddingChoice),
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupAuthorizationDecision {
    Once,
    Workspace,
    Back,
    Cancel,
}

/// Requests consent before indexing sends any workspace content.
/// # Errors
/// Returns terminal setup or input/output failures.
pub fn prompt_setup_authorization(
    target: &IndexAuthorization,
    query_after: bool,
    color: ColorMode,
) -> io::Result<SetupAuthorizationDecision> {
    let _terminal = TerminalSession::new()?;
    let mut screen = Screen::default();
    let mut active = 0;
    loop {
        let mut lines = vec![
            "Remote embedding authorization".into(),
            String::new(),
            format!("  Workspace  {}", crate::theme::display_path(&target.root)),
            format!("  Model      {}", target.model),
            format!("  Endpoint   {}", target.endpoint),
            format!(
                "  Sends      {}",
                if query_after {
                    "selected workspace files and query text"
                } else {
                    "selected workspace files"
                }
            ),
            "  ! API charges may apply.".into(),
            String::new(),
            format!(
                "  Allow once covers {}.",
                if query_after {
                    "this build and the following query"
                } else {
                    "this background build only"
                }
            ),
            String::new(),
        ];
        for (index, choice) in [
            "Allow once",
            "Allow for this workspace",
            "Back to model selection",
        ]
        .iter()
        .enumerate()
        {
            lines.push(format!(
                "  {} {choice}",
                if index == active { "✓" } else { " " }
            ));
        }
        lines.extend([
            String::new(),
            "  ↑/↓ Select · Enter Confirm · Esc Cancel".into(),
        ]);
        screen.draw(&lines, color)?;
        if let Event::Key(key) = event::read()? {
            if key.kind == KeyEventKind::Release {
                continue;
            }
            if cancelled(key) {
                screen.clear()?;
                return Ok(SetupAuthorizationDecision::Cancel);
            }
            match key.code {
                KeyCode::Up => active = (active + 2) % 3,
                KeyCode::Down => active = (active + 1) % 3,
                KeyCode::Enter => {
                    screen.clear()?;
                    return Ok([
                        SetupAuthorizationDecision::Once,
                        SetupAuthorizationDecision::Workspace,
                        SetupAuthorizationDecision::Back,
                    ][active]);
                }
                _ => {}
            }
        }
    }
}

/// Owns the terminal event reader while an index is built in the foreground.
pub struct IndexCancellation {
    signal: CancellationToken,
    stopped: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
    _terminal: TerminalSession,
}

impl IndexCancellation {
    /// # Errors
    /// Returns a terminal setup error before any worker is started.
    pub fn new() -> io::Result<Self> {
        let terminal = TerminalSession::new()?;
        let signal = CancellationToken::new();
        let stopped = Arc::new(AtomicBool::new(false));
        let reader_signal = signal.clone();
        let reader_stopped = Arc::clone(&stopped);
        let reader = thread::spawn(move || {
            while !reader_stopped.load(Ordering::Acquire) {
                let Ok(ready) = event::poll(Duration::from_millis(100)) else {
                    reader_signal.cancel();
                    break;
                };
                if ready {
                    match event::read() {
                        Ok(Event::Key(key))
                            if key.kind != KeyEventKind::Release && cancelled(key) =>
                        {
                            reader_signal.cancel();
                            break;
                        }
                        Err(_) => {
                            reader_signal.cancel();
                            break;
                        }
                        _ => {}
                    }
                }
            }
        });
        Ok(Self {
            signal,
            stopped,
            reader: Some(reader),
            _terminal: terminal,
        })
    }

    #[must_use]
    pub fn signal(&self) -> CancellationToken {
        self.signal.clone()
    }
}

impl Drop for IndexCancellation {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

mod selection;

#[cfg(test)]
mod tests;
