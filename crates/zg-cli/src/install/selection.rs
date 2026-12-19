//! Interactive agent selection.
//!
//! This is presentation, not installation: it owns the raw-mode terminal, the key
//! handling and the rendering, and it returns the same `Vec<Agent>` the
//! non-interactive token path returns. Keeping it out of `install.rs` leaves that
//! module as configuration writing.

use std::{
    collections::BTreeSet,
    env,
    io::{self, Write},
};

use crossterm::{
    cursor::{Hide, MoveToColumn, MoveUp, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    queue,
    terminal::{self, Clear, ClearType},
};

use super::{Agent, InstallError, agents_from_tokens, install_theme};
use crate::theme::StatusTheme;

struct SelectionRawMode {
    was_raw: bool,
}

impl SelectionRawMode {
    fn enable() -> io::Result<Self> {
        let was_raw = terminal::is_raw_mode_enabled()?;
        terminal::enable_raw_mode()?;
        let session = Self { was_raw };
        crossterm::execute!(crate::stdout(), Hide)?;
        Ok(session)
    }
}

impl Drop for SelectionRawMode {
    fn drop(&mut self) {
        let _ = crossterm::execute!(crate::stdout(), Show);
        if !self.was_raw {
            let _ = terminal::disable_raw_mode();
        }
    }
}

pub(super) fn prompt_agent_selection(
    detected: &BTreeSet<Agent>,
) -> Result<Vec<Agent>, InstallError> {
    if env::var("TERM").is_ok_and(|term| term == "dumb") {
        return prompt_agent_line_selection(detected);
    }
    let Ok(_raw_mode) = SelectionRawMode::enable() else {
        return prompt_agent_line_selection(detected);
    };
    let mut active_index = Agent::ALL
        .iter()
        .position(|agent| detected.contains(agent))
        .unwrap_or(0);
    let mut output = crate::stdout();
    let theme = install_theme();
    render_agent_selection(&mut output, active_index, detected, false, theme)?;
    loop {
        let input = event::read()?;
        if matches!(input, Event::Resize(_, _)) {
            render_agent_selection(&mut output, active_index, detected, true, theme)?;
            continue;
        }
        let Event::Key(key) = input else {
            continue;
        };
        let previous = active_index;
        if let Some(selected) = select_agent_key(&mut active_index, key) {
            write!(output, "\r\n")?;
            output.flush()?;
            return Ok(selected);
        }
        if previous != active_index {
            render_agent_selection(&mut output, active_index, detected, true, theme)?;
        }
    }
}

fn select_agent_key(active_index: &mut usize, key: KeyEvent) -> Option<Vec<Agent>> {
    if key.kind == KeyEventKind::Release {
        return None;
    }
    match key.code {
        KeyCode::Esc => Some(Vec::new()),
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => Some(Vec::new()),
        KeyCode::Up => {
            *active_index = (*active_index + Agent::ALL.len() - 1) % Agent::ALL.len();
            None
        }
        KeyCode::Down => {
            *active_index = (*active_index + 1) % Agent::ALL.len();
            None
        }
        KeyCode::Enter => Some(vec![Agent::ALL[*active_index]]),
        _ => None,
    }
}

fn render_agent_selection(
    output: &mut impl Write,
    active_index: usize,
    detected: &BTreeSet<Agent>,
    redraw: bool,
    theme: StatusTheme,
) -> io::Result<()> {
    let mut frame = Vec::with_capacity(1024);
    let columns = crate::theme::columns();
    if redraw {
        queue!(
            frame,
            MoveUp(u16::try_from(Agent::ALL.len() + 2).expect("small agent list"))
        )?;
    }
    let label_width = Agent::ALL
        .iter()
        .map(|agent| agent.label().len())
        .max()
        .unwrap_or(0);
    for (index, agent) in Agent::ALL.iter().enumerate() {
        queue!(frame, MoveToColumn(0))?;
        let marker = if index == active_index { "✓" } else { " " };
        let status = if detected.contains(agent) {
            "detected"
        } else {
            "not found"
        };
        let plain = crate::theme::truncate(
            &format!("  {marker} {:label_width$}  {status}", agent.label()),
            columns,
        );
        let mut row = if let Some(remainder) = plain.strip_prefix("  ✓") {
            format!("  {}{remainder}", theme.success("✓"))
        } else {
            plain
        };
        if let Some(prefix) = row.strip_suffix(status) {
            row = format!("{prefix}{}", theme.muted(status));
        }
        write!(frame, "{row}")?;
        queue!(frame, Clear(ClearType::UntilNewLine))?;
        write!(frame, "\r\n")?;
    }
    queue!(frame, MoveToColumn(0), Clear(ClearType::UntilNewLine))?;
    write!(
        frame,
        "\r\n{}",
        theme.muted(&crate::theme::truncate(
            "  ↑/↓ Select · Enter Confirm · Esc Cancel",
            columns
        ))
    )?;
    queue!(frame, Clear(ClearType::UntilNewLine))?;
    write!(frame, "\r\n")?;
    output.write_all(&frame)?;
    output.flush()
}

fn prompt_agent_line_selection(detected: &BTreeSet<Agent>) -> Result<Vec<Agent>, InstallError> {
    for (index, agent) in Agent::ALL.iter().enumerate() {
        writeln!(
            crate::stdout(),
            "  {}. {} ({})",
            index + 1,
            agent.label(),
            if detected.contains(agent) {
                "detected"
            } else {
                "not found"
            }
        )?;
    }
    let defaults = if detected.is_empty() {
        "none".to_owned()
    } else {
        detected
            .iter()
            .map(|agent| agent.id())
            .collect::<Vec<_>>()
            .join(",")
    };
    writeln!(
        crate::stdout(),
        "  Enter agent names or numbers; type none to cancel."
    )?;
    write!(crate::stdout(), "Agents [{defaults}]: ")?;
    crate::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    let answer = if answer.trim().is_empty() {
        defaults
    } else {
        answer.trim().to_owned()
    };
    agents_from_tokens(&[answer], detected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColorMode;

    #[test]
    fn keyboard_selection_wraps_and_confirms_one_agent() {
        let mut active = 0;
        assert_eq!(select_agent_key(&mut active, KeyCode::Up.into()), None);
        assert_eq!(active, Agent::ALL.len() - 1);
        assert_eq!(select_agent_key(&mut active, KeyCode::Down.into()), None);
        assert_eq!(active, 0);
        select_agent_key(&mut active, KeyCode::Down.into());
        assert_eq!(
            select_agent_key(&mut active, KeyCode::Enter.into()),
            Some(vec![Agent::ALL[1]])
        );
    }

    #[test]
    fn keyboard_selection_cancels_and_ignores_unrelated_keys() {
        let mut active = 2;
        for key in [
            KeyCode::Esc.into(),
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ] {
            assert_eq!(select_agent_key(&mut active, key), Some(Vec::new()));
        }
        for key in [
            KeyCode::Char('c').into(),
            KeyCode::Char(' ').into(),
            KeyEvent::new_with_kind(KeyCode::Down, KeyModifiers::NONE, KeyEventKind::Release),
        ] {
            assert_eq!(select_agent_key(&mut active, key), None);
            assert_eq!(active, 2);
        }
    }

    #[test]
    fn keyboard_menu_shows_selection_and_detection_status() {
        let detected = BTreeSet::from([Agent::Qwen]);
        let mut output = Vec::new();
        render_agent_selection(
            &mut output,
            4,
            &detected,
            false,
            crate::theme::status_theme(ColorMode::Never, true),
        )
        .expect("render menu");
        let output = String::from_utf8(output).expect("utf8 menu");
        assert_eq!(output.matches('✓').count(), 1);
        assert!(
            output
                .lines()
                .any(|line| { line.contains("✓ Qwen Code") && line.contains("detected") })
        );
        assert_eq!(output.matches("not found").count(), Agent::ALL.len() - 1);
        assert!(output.contains("↑/↓ Select · Enter Confirm · Esc Cancel"));
    }

    #[test]
    fn keyboard_menu_redraw_is_one_write() {
        #[derive(Default)]
        struct Capture {
            writes: usize,
            flushes: usize,
            bytes: Vec<u8>,
        }
        impl Write for Capture {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.writes += 1;
                self.bytes.extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                self.flushes += 1;
                Ok(())
            }
        }
        let mut output = Capture::default();
        render_agent_selection(
            &mut output,
            0,
            &BTreeSet::new(),
            true,
            crate::theme::status_theme(ColorMode::Never, true),
        )
        .expect("render menu");
        assert_eq!(output.writes, 1);
        assert_eq!(output.flushes, 1);
        assert!(!output.bytes.windows(4).any(|bytes| bytes == b"\x1b[2K"));
    }
}
