    use super::*;

    fn setup() -> IndexSetup {
        IndexSetup {
            default_model: Some("remote/ready".into()),
            models: vec![
                EmbeddingChoice {
                    reference: "local/one".into(),
                    local: true,
                    downloaded: true,
                    configured: false,
                    credential_available: true,
                    download_bytes: None,
                },
                EmbeddingChoice {
                    reference: "local/two".into(),
                    local: true,
                    downloaded: false,
                    configured: false,
                    credential_available: true,
                    download_bytes: None,
                },
                EmbeddingChoice {
                    reference: "remote/missing".into(),
                    local: false,
                    downloaded: false,
                    configured: false,
                    credential_available: false,
                    download_bytes: None,
                },
                EmbeddingChoice {
                    reference: "remote/ready".into(),
                    local: false,
                    downloaded: false,
                    configured: true,
                    credential_available: true,
                    download_bytes: None,
                },
            ],
        }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn tab_positions_survive_switches_and_missing_credentials_can_confirm() {
        let setup = setup();
        let mut picker = ModelSelection::new(&setup);
        assert_eq!(picker.tab, 1);
        assert_eq!(picker.positions, [0, 1]);
        picker.key(key(KeyCode::Tab));
        picker.key(key(KeyCode::Down));
        picker.key(key(KeyCode::Right));
        assert_eq!(picker.positions, [1, 1]);
        picker.key(key(KeyCode::Up));
        let Some(SelectionResult::Selected(missing)) = picker.key(key(KeyCode::Enter)) else {
            panic!("select model to configure credentials");
        };
        assert_eq!(missing.reference, "remote/missing");
        assert!(!missing.credential_available);
        picker.set_provider_credential_available("remote");
        assert_eq!(picker.positions, [1, 0]);
        let lines = picker.lines(Path::new("/workspace"), 80, 24).join("\n");
        assert!(!lines.contains("Missing API credential"));
        assert!(lines.contains("Credential available"));
        picker.key(key(KeyCode::Left));
        let Some(SelectionResult::Selected(chosen)) = picker.key(key(KeyCode::Enter)) else {
            panic!("selected model");
        };
        assert_eq!(chosen.reference, "local/two");
        assert_eq!(
            picker.key(key(KeyCode::Esc)),
            Some(SelectionResult::Cancelled)
        );
    }

    #[test]
    fn invalid_default_opens_local_and_scrolling_keeps_selection_visible() {
        let mut setup = setup();
        setup.default_model = Some("remote/missing".into());
        let mut picker = ModelSelection::new(&setup);
        assert_eq!(picker.tab, 0);
        picker.key(key(KeyCode::Down));
        let lines = picker.lines(Path::new("/workspace"), 80, 11).join("\n");
        assert!(lines.contains("› local/two"));
        assert!(lines.contains("The directory /workspace has not been indexed yet."));
        assert!(lines.contains("Choose a model to build the index and continue this search."));
        assert!(!lines.contains("local/one"));
        assert!(lines.contains("Esc Cancel"));
    }

    #[test]
    fn redraw_does_not_blank_the_prompt_before_painting() {
        let mut picker = ModelSelection::new(&setup());
        let mut screen = Screen::default();
        screen
            .draw_to(
                &mut Vec::new(),
                &picker.lines(Path::new("/workspace"), 80, 24),
                79,
                24,
                ColorMode::Never,
                true,
            )
            .expect("draw prompt");
        picker.key(key(KeyCode::Down));
        let mut output = Vec::new();
        screen
            .draw_to(
                &mut output,
                &picker.lines(Path::new("/workspace"), 80, 24),
                79,
                24,
                ColorMode::Never,
                true,
            )
            .expect("redraw prompt");
        let mut erased = Vec::new();
        queue!(erased, Clear(ClearType::FromCursorDown)).expect("erase sequence");
        assert!(
            !output.windows(erased.len()).any(|window| window == erased),
            "redraw clears the whole prompt before repainting it"
        );
        assert!(!output.is_empty(), "selection change must be rendered");
        let mut unchanged = Vec::new();
        screen
            .draw_to(
                &mut unchanged,
                &picker.lines(Path::new("/workspace"), 80, 24),
                79,
                24,
                ColorMode::Never,
                true,
            )
            .expect("redraw unchanged prompt");
        assert!(unchanged.is_empty(), "unchanged prompt must not repaint");
    }

    #[test]
    fn shrinking_terminal_repaints_visible_model_from_a_new_origin() {
        let mut setup = setup();
        let model = setup
            .models
            .iter()
            .find(|model| model.local)
            .expect("local model")
            .clone();
        setup.models = (0..11)
            .map(|index| EmbeddingChoice {
                reference: format!("local/{index:02}"),
                ..model.clone()
            })
            .collect();
        setup.default_model = Some("local/00".into());
        let picker = ModelSelection::new(&setup);
        let mut screen = Screen::default();
        screen
            .draw_to(
                &mut Vec::new(),
                &picker.lines(Path::new("/workspace"), 80, 30),
                79,
                30,
                ColorMode::Never,
                true,
            )
            .expect("draw tall prompt");
        let mut resized = Vec::new();
        screen
            .draw_to(
                &mut resized,
                &picker.lines(Path::new("/workspace"), 80, 12),
                79,
                12,
                ColorMode::Never,
                true,
            )
            .expect("draw short prompt");
        let frame = String::from_utf8(resized).expect("UTF-8 redraw");
        assert!(
            frame.contains("The directory"),
            "prompt header was not repainted: {frame:?}"
        );
        assert!(
            frame.contains("› local/00"),
            "selected model was not repainted: {frame:?}"
        );
    }

    #[test]
    fn resizing_a_short_prompt_preserves_output_above_it() {
        let mut screen = Screen::default();
        let lines = ["Select an embedding model".into(), "  ✓ local/one".into()];
        screen
            .draw_to(&mut Vec::new(), &lines, 79, 30, ColorMode::Never, false)
            .expect("draw prompt");
        let mut resized = Vec::new();
        screen
            .draw_to(&mut resized, &lines, 79, 20, ColorMode::Never, false)
            .expect("redraw prompt");
        let mut expected_prefix = Vec::new();
        queue!(
            expected_prefix,
            MoveToColumn(0),
            MoveUp(2),
            Clear(ClearType::FromCursorDown)
        )
        .expect("prompt-only clear");
        assert!(
            resized.starts_with(&expected_prefix),
            "resize cleared output above the prompt: {resized:?}"
        );
    }

    #[test]
    fn shrinking_width_rewinds_wrapped_picker_rows() {
        let mut screen = Screen::default();
        let lines = ["H".repeat(70), format!("  ✓ {}", "M".repeat(66))];
        screen
            .draw_to(&mut Vec::new(), &lines, 79, 30, ColorMode::Always, false)
            .expect("draw wide prompt");
        let mut expected_prefix = Vec::new();
        queue!(
            expected_prefix,
            MoveToColumn(0),
            MoveUp(4),
            Clear(ClearType::FromCursorDown)
        )
        .expect("wrapped prompt clear");
        let mut cleared = Vec::new();
        screen
            .rewind(&mut cleared, 40, 30)
            .expect("clear after width shrink");
        assert_eq!(cleared, expected_prefix, "exit left wrapped rows behind");
        let mut resized = Vec::new();
        screen
            .draw_to(&mut resized, &lines, 39, 30, ColorMode::Always, false)
            .expect("redraw narrow prompt");
        assert!(
            resized.starts_with(&expected_prefix),
            "width shrink left old wrapped picker rows behind: {resized:?}"
        );
    }

    #[test]
    fn shrinking_width_rewinds_cjk_paths_at_odd_columns() {
        let lines = [
            "Set up workspace index".into(),
            format!("  /中/{}", "文".repeat(36)),
        ];
        for color in [ColorMode::Never, ColorMode::Always] {
            let mut screen = Screen::default();
            screen
                .draw_to(&mut Vec::new(), &lines, 79, 80, color, false)
                .expect("draw Chinese workspace path");
            let mut expected = Vec::new();
            queue!(
                expected,
                MoveToColumn(0),
                MoveUp(4),
                Clear(ClearType::FromCursorDown)
            )
            .expect("clear all wrapped rows");
            let mut cleared = Vec::new();
            screen
                .rewind(&mut cleared, 39, 80)
                .expect("exit after width shrink");
            assert_eq!(cleared, expected, "exit left the old title behind");
            let mut resized = Vec::new();
            screen
                .draw_to(&mut resized, &lines, 38, 80, color, false)
                .expect("redraw Chinese workspace path");
            assert!(
                resized.starts_with(&expected),
                "redraw left the old title behind"
            );
            assert!(
                String::from_utf8(resized)
                    .expect("UTF-8 redraw")
                    .contains("Set up workspace index")
            );
            let mut exit = Vec::new();
            screen.rewind(&mut exit, 39, 80).expect("exit after redraw");
            let mut expected_exit = Vec::new();
            queue!(
                expected_exit,
                MoveToColumn(0),
                MoveUp(2),
                Clear(ClearType::FromCursorDown)
            )
            .expect("clear the redrawn prompt");
            assert_eq!(exit, expected_exit);
        }
    }

    #[test]
    fn compact_picker_keeps_the_selected_model_in_short_terminals() {
        let mut setup = setup();
        setup.default_model = Some("local/one".into());
        let picker = ModelSelection::new(&setup);
        for height in [3, 8, 10, 11] {
            let lines = picker.lines(Path::new("/workspace"), 80, height);
            assert!(lines.len() < usize::from(height), "{height}: {lines:?}");
            assert!(
                lines.iter().any(|line| line.contains("› local/one")),
                "{height}: {lines:?}"
            );
        }
    }

    #[test]
    fn wrapped_model_title_rows_are_cached_for_redraw_and_cleanup() {
        for color in [ColorMode::Never, ColorMode::Always] {
            let mut lines = vec![
                directory_title(Path::new("/workspace/中文目录/多层目录")),
                LOCAL_MODEL_TABS.to_owned(),
                "  › local/one  Downloaded".into(),
            ];
            let mut screen = Screen::default();
            let mut initial = Vec::new();
            screen
                .draw_to(&mut initial, &lines, 23, 80, color, true)
                .expect("draw wrapped model title");
            let rendered_rows = String::from_utf8(initial)
                .expect("UTF-8 screen")
                .lines()
                .count();
            assert!(rendered_rows > lines.len());
            assert_eq!(screen.lines.len(), rendered_rows);
            lines[2] = "  › local/two  Downloaded".into();
            let mut changed = Vec::new();
            screen
                .draw_to(&mut changed, &lines, 23, 80, color, true)
                .expect("redraw selected model");
            let mut clear = Vec::new();
            queue!(clear, Clear(ClearType::FromCursorDown)).expect("clear sequence");
            assert!(!changed.windows(clear.len()).any(|window| window == clear));
            let mut exit = Vec::new();
            screen
                .rewind(&mut exit, 24, 80)
                .expect("clear wrapped model title");
            let mut expected = Vec::new();
            queue!(
                expected,
                MoveToColumn(0),
                MoveUp(u16::try_from(rendered_rows).expect("visible rows")),
                Clear(ClearType::FromCursorDown)
            )
            .expect("clear every rendered row");
            assert_eq!(exit, expected);
        }
    }

    #[test]
    fn setup_screen_colors_only_markers_and_secondary_text() {
        let lines = vec![
            "  ✓ local/model".into(),
            "  ! API charges may apply.".into(),
            "  × Enter an API Key.".into(),
            "  ↑/↓ Select · Enter Confirm · Esc Cancel".into(),
            "  /workspace\x1b[2J\npath".into(),
        ];
        let plain = String::from_utf8(render_screen(
            &lines,
            80,
            StatusTheme::new(ColorMode::Never, true),
            false,
        ))
        .expect("UTF-8 screen");
        assert!(!plain.contains('\x1b'));
        assert!(!plain.contains("\npath"));
        assert!(plain.contains("✓ local/model\r\n"));
        let colored = String::from_utf8(render_screen(
            &lines,
            80,
            StatusTheme::new(ColorMode::Always, true),
            false,
        ))
        .expect("UTF-8 screen");
        assert!(colored.contains("✓\x1b[0m local/model"));
        assert!(colored.contains("\x1b[2m  ↑/↓"));
        assert!(!colored.contains("\x1b[2J"));
    }

    #[test]
    fn setup_screen_clips_wide_workspace_names_to_terminal_columns() {
        let body = render_screen(
            &["  /工作目录/project".into()],
            8,
            StatusTheme::new(ColorMode::Never, true),
            false,
        );
        let text = String::from_utf8(body).expect("UTF-8 screen");
        assert!(unicode_width::UnicodeWidthStr::width(text.trim_end()) <= 8);
        assert!(!text.contains("project"));
    }

    #[test]
    fn model_screen_preserves_wrapped_paths_and_colors_tabs_and_selection() {
        let title = directory_title(Path::new("/工作目录/project/long-directory"));
        let rows = color_directory_title(&title, 24, StatusTheme::new(ColorMode::Never, true));
        assert_eq!(rows.concat(), title);
        assert!(
            rows.iter()
                .all(|row| unicode_width::UnicodeWidthStr::width(row.as_str()) <= 24)
        );

        let lines = vec![
            title,
            LOCAL_MODEL_TABS.to_owned(),
            "  › local/potion-code-16m-v2  Downloaded".to_owned(),
        ];
        let colored = String::from_utf8(render_screen(
            &lines,
            100,
            StatusTheme::new(ColorMode::Always, true),
            true,
        ))
        .expect("UTF-8 screen");
        assert!(colored.contains("\x1b[1;36m[ Local models ]\x1b[0m"));
        assert!(colored.contains("\x1b[32m  › local/potion-code-16m-v2 "));
        let plain = render_screen(&lines, 100, StatusTheme::new(ColorMode::Never, true), true);
        assert!(!plain.contains(&b'\x1b'));
    }

    #[test]
    fn long_model_directory_leaves_room_for_selection_and_controls() {
        let mut setup = setup();
        setup.default_model = Some("local/one".into());
        let picker = ModelSelection::new(&setup);
        let root = format!("/workspace/{}", "long-directory/".repeat(20));
        let lines = picker.lines(Path::new(&root), 40, 12);
        let screen = String::from_utf8(render_screen(
            &lines,
            39,
            StatusTheme::new(ColorMode::Never, true),
            true,
        ))
        .expect("UTF-8 screen");
        assert!(screen.lines().count() < 12);
        assert!(screen.contains("› local/one"));
        assert!(screen.contains("↑/↓ Select"));
        assert!(screen.starts_with("Not indexed: "));
    }
