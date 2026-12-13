//! Interactive model selection (extracted from setup.rs).

use super::*;

impl ModelSelection {
    #[must_use]
    pub fn new(setup: &IndexSetup) -> Self {
        let mut selection = Self {
            setup: setup.clone(),
            tab: 0,
            positions: [0, 0],
        };
        if let Some(default) = setup.models.iter().find(|model| {
            Some(&model.reference) == setup.default_model.as_ref() && model.available()
        }) {
            selection.tab = usize::from(!default.local);
            selection.positions[selection.tab] = selection
                .choices()
                .iter()
                .position(|model| model.reference == default.reference)
                .unwrap_or(0);
        }
        selection
    }

    /// Refreshes a provider's credential status without resetting either tab.
    pub fn set_provider_credential_available(&mut self, provider: &str) {
        for model in &mut self.setup.models {
            if !model.local && model.reference.split('/').next() == Some(provider) {
                model.credential_available = true;
            }
        }
    }

    pub(super) fn choices(&self) -> Vec<&EmbeddingChoice> {
        self.setup
            .models
            .iter()
            .filter(|model| model.local == (self.tab == 0))
            .collect()
    }

    pub(super) fn key(&mut self, key: KeyEvent) -> Option<SelectionResult> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        if cancelled(key) {
            return Some(SelectionResult::Cancelled);
        }
        let count = self.choices().len();
        match key.code {
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                self.tab = 1 - self.tab;
            }
            KeyCode::Up if count > 0 => {
                self.positions[self.tab] = (self.positions[self.tab] + count - 1) % count;
            }
            KeyCode::Down if count > 0 => {
                self.positions[self.tab] = (self.positions[self.tab] + 1) % count;
            }
            KeyCode::Enter => {
                if let Some(model) = self.choices().get(self.positions[self.tab]) {
                    return Some(SelectionResult::Selected((*model).clone()));
                }
            }
            _ => {}
        }
        None
    }

    pub(super) fn lines(&self, root: &Path, columns: u16, height: u16) -> Vec<String> {
        let mut title = directory_title(root);
        let title_budget = usize::from(height.saturating_sub(10).max(1));
        if title_ranges(&title, columns.saturating_sub(1)).len() > title_budget {
            // Preserve space for the active model and controls on a short terminal.
            let width = usize::from(columns.saturating_sub(1));
            let compact = format!("{COMPACT_NO_INDEX_PREFIX}{}", clean(&display_path(root)));
            title = format!(
                "{}{}",
                crate::theme::truncate(&compact, width.saturating_sub(3)),
                ".".repeat(width.min(3))
            );
        }
        let title_rows = u16::try_from(title_ranges(&title, columns.saturating_sub(1)).len())
            .unwrap_or(u16::MAX);
        let choices = self.choices();
        let active = self.positions[self.tab];
        if height <= 10 {
            let selected = choices.get(active).map_or_else(
                || "  No supported models".to_owned(),
                |model| format!("  › {}", model.reference),
            );
            let mut lines = vec![selected];
            if height >= 3 {
                lines.insert(0, title);
            }
            if height >= 4 {
                lines.push(format!(
                    "  ↑/↓ Select · ←/→ or Tab Switch · Enter {} · Esc Cancel",
                    if self.tab == 0 {
                        "Build & search"
                    } else {
                        "Continue"
                    }
                ));
            }
            return lines;
        }
        let mut lines = vec![
            title,
            String::new(),
            "Choose a model to build the index and continue this search.".into(),
            String::new(),
            if self.tab == 0 {
                LOCAL_MODEL_TABS
            } else {
                REMOTE_MODEL_TABS
            }
            .into(),
            String::new(),
        ];
        let visible =
            usize::from(height.saturating_sub(10_u16.saturating_add(title_rows))).clamp(1, 12);
        let start = active.saturating_sub(visible - 1);
        let width = choices
            .iter()
            .map(|model| model.reference.chars().count())
            .max()
            .unwrap_or(0);
        for (index, model) in choices.iter().enumerate().skip(start).take(visible) {
            let status = if model.local {
                if model.downloaded {
                    "Downloaded".to_owned()
                } else {
                    model.download_bytes.map_or_else(
                        || "Download needed".to_owned(),
                        |bytes| format!("Download {} MiB", bytes.div_ceil(1024 * 1024)),
                    )
                }
            } else {
                if model.credential_available {
                    "Credential available"
                } else {
                    "Missing API credential"
                }
                .to_owned()
            };
            lines.push(format!(
                "  {} {:width$}  {status}",
                if index == active { "›" } else { " " },
                model.reference
            ));
        }
        if choices.is_empty() {
            lines.push("    No supported models".into());
        }
        if choices.len() > visible {
            lines.push(format!("  {}/{} models", active + 1, choices.len()));
        }
        lines.push(String::new());
        lines.push(format!(
            "  ↑/↓ Select · ←/→ or Tab Switch · Enter {} · Esc Cancel",
            if self.tab == 0 {
                "Build & search"
            } else {
                "Continue"
            }
        ));
        if choices.get(active).is_some_and(|model| !model.available()) {
            lines.push("  ! An API Key is required before building.".into());
        }
        lines
    }

    /// Preserves each tab's selection across switches and later prompts.
    /// # Errors
    /// Returns terminal setup or input/output failures.
    pub fn select(&mut self, root: &Path, color: ColorMode) -> io::Result<Option<EmbeddingChoice>> {
        let _terminal = TerminalSession::new()?;
        let mut screen = Screen::default();
        loop {
            let (columns, height) = terminal::size().unwrap_or((80, 24));
            screen.draw_with_model_styles(&self.lines(root, columns, height), color, true)?;
            if let Event::Key(key) = event::read()?
                && let Some(result) = self.key(key)
            {
                screen.clear()?;
                return Ok(match result {
                    SelectionResult::Selected(model) => Some(model),
                    SelectionResult::Cancelled => None,
                });
            }
        }
    }
}


