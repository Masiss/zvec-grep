    use super::*;
    use unicode_width::UnicodeWidthChar;
    use zg_engine::api::index::progress::IndexEmbeddingProgress;
    #[derive(Clone, Default)]
    struct Capture(Arc<(Mutex<Vec<Vec<u8>>>, Condvar)>);

    impl Capture {
        fn frames(&self) -> Vec<Vec<u8>> {
            self.0.0.lock().expect("capture").clone()
        }

        fn text(&self) -> String {
            String::from_utf8(self.frames().concat()).expect("UTF-8")
        }

        fn wait_for_frames(&self, count: usize) {
            let (frames, _) = self
                .0
                .1
                .wait_timeout_while(
                    self.0.0.lock().expect("capture"),
                    Duration::from_secs(3),
                    |frames| frames.len() < count,
                )
                .expect("capture wait");
            assert!(
                frames.len() >= count,
                "renderer did not produce {count} frames"
            );
        }
    }

    impl Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.0.lock().expect("capture").push(bytes.to_vec());
            self.0.1.notify_all();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn indexing(indexed: usize, total: usize) -> IndexProgress {
        IndexProgress {
            phase: IndexProgressPhase::Indexing,
            files_total: Some(total),
            files_indexed: Some(indexed),
            files_failed: None,
            detail: None,
            embedding: None,
        }
    }

    // Replay the single-row CSI operations emitted by the progress renderer.
    fn replay_line(frames: &[Vec<u8>], cjk: bool) -> String {
        let mut cells = vec![' '; 100];
        let mut column = 0;
        for frame in frames {
            let text = std::str::from_utf8(frame).expect("UTF-8 frame");
            let mut characters = text.chars();
            while let Some(character) = characters.next() {
                match character {
                    '\r' => column = 0,
                    '\x1b' => {
                        assert_eq!(characters.next(), Some('['));
                        let mut parameters = String::new();
                        let command = loop {
                            let code = characters.next().expect("complete CSI sequence");
                            if ('@'..='~').contains(&code) {
                                break code;
                            }
                            parameters.push(code);
                        };
                        match command {
                            'm' => {}
                            'G' => column = parameters.parse::<usize>().expect("cursor column") - 1,
                            'K' => cells[column..].fill(' '),
                            _ => panic!("unexpected CSI command: {command}"),
                        }
                    }
                    value => {
                        let width = if cjk {
                            value.width_cjk()
                        } else {
                            value.width()
                        }
                        .expect("printable progress character");
                        if width > 0 {
                            cells[column..column + width].fill(' ');
                            cells[column] = value;
                            column += width;
                        }
                    }
                }
            }
        }
        cells.into_iter().collect::<String>().trim_end().to_owned()
    }

    fn queued_display() -> IndexProgressDisplay {
        // Consume no events until the test inspects them, so every report lands
        // in the same frame without depending on renderer thread scheduling.
        IndexProgressDisplay {
            state: ProgressState::Terminal(Arc::new((
                Mutex::new(PendingProgress::default()),
                Condvar::new(),
            ))),
            worker: Mutex::new(None),
        }
    }

    fn latest_pending(display: &IndexProgressDisplay) -> IndexProgress {
        let ProgressState::Terminal(state) = &display.state else {
            panic!("expected terminal progress");
        };
        state
            .0
            .lock()
            .expect("pending progress")
            .latest
            .clone()
            .expect("queued progress")
    }

    #[test]
    fn pending_counts_survive_embedding_and_partial_events() {
        let display = queued_display();
        let reporter = display.reporter();
        reporter.report(IndexProgress {
            files_failed: Some(2),
            detail: Some("reading src/first.rs".into()),
            ..indexing(25, 100)
        });
        let partial = IndexProgress {
            phase: IndexProgressPhase::Indexing,
            files_total: None,
            files_indexed: None,
            files_failed: None,
            detail: None,
            embedding: None,
        };
        reporter.report(IndexProgress {
            embedding: Some(IndexEmbeddingProgress {
                stage: Some(IndexEmbeddingStage::Preparing),
                ..IndexEmbeddingProgress::default()
            }),
            ..partial.clone()
        });
        let model = latest_pending(&display);
        assert_eq!(
            (model.files_total, model.files_indexed, model.files_failed),
            (Some(100), Some(25), Some(2))
        );
        assert!(model.detail.is_none());
        assert!(Stage::of(&model) == Stage::Preparing);

        reporter.report(partial);
        let latest = latest_pending(&display);
        assert_eq!(
            (
                latest.files_total,
                latest.files_indexed,
                latest.files_failed
            ),
            (Some(100), Some(25), Some(2))
        );
        assert!(latest.detail.is_none());
        assert!(latest.embedding.is_none());
        assert!(Stage::of(&latest) == Stage::Indexing);
        let mut line = String::new();
        format_terminal_progress(&mut line, &latest, false, true, 100, Duration::ZERO, 0);
        assert!(line.contains("25/100"), "lost pending counts: {line}");
    }

    #[test]
    fn pending_split_counts_keep_explicit_zero_and_the_latest_stage() {
        let display = queued_display();
        let reporter = display.reporter();
        let partial = IndexProgress {
            phase: IndexProgressPhase::Indexing,
            files_total: None,
            files_indexed: None,
            files_failed: None,
            detail: None,
            embedding: None,
        };
        reporter.report(IndexProgress {
            files_total: Some(100),
            ..partial.clone()
        });
        reporter.report(IndexProgress {
            files_indexed: Some(42),
            ..partial.clone()
        });
        reporter.report(IndexProgress {
            files_failed: Some(3),
            detail: Some(DETAIL_SAVING_INDEX.into()),
            ..partial.clone()
        });
        let saving = latest_pending(&display);
        assert_eq!(
            (
                saving.files_total,
                saving.files_indexed,
                saving.files_failed
            ),
            (Some(100), Some(42), Some(3))
        );
        assert!(Stage::of(&saving) == Stage::Saving);

        reporter.report(IndexProgress {
            files_total: Some(0),
            files_failed: Some(0),
            ..partial.clone()
        });
        let reset = latest_pending(&display);
        assert_eq!(
            (reset.files_total, reset.files_indexed, reset.files_failed),
            (Some(0), Some(42), Some(0))
        );
        assert!(reset.detail.is_none());
        assert!(Stage::of(&reset) == Stage::Indexing);

        reporter.report(IndexProgress {
            phase: IndexProgressPhase::Done,
            files_indexed: Some(0),
            ..partial
        });
        let done = latest_pending(&display);
        assert_eq!(
            (done.files_total, done.files_indexed, done.files_failed),
            (Some(0), Some(0), Some(0))
        );
        assert_eq!(done.phase, IndexProgressPhase::Done);
        assert!(done.detail.is_none());
        assert!(done.embedding.is_none());
        assert!(Stage::of(&done) == Stage::Finishing);
    }

    #[test]
    fn pending_scan_reset_survives_coalescing_after_a_rendered_frame() {
        let display = queued_display();
        let reporter = display.reporter();
        let ProgressState::Terminal(state) = &display.state else {
            panic!("expected terminal progress");
        };
        let capture = Capture::default();
        let now = Instant::now();
        let mut output = TerminalOutput {
            writer: Box::new(capture.clone()),
            color: false,
            unicode: true,
            latest: None,
            stage: None,
            stage_started: now,
            frame: String::new(),
            previous_line: String::new(),
            visible: false,
            columns: 100,
            width_checked: Some(now),
            tick: 0,
        };
        let mut render_pending = || {
            let mut pending = state.0.lock().expect("pending progress");
            let latest = pending.latest.take();
            let transitions = std::mem::take(&mut pending.transitions);
            drop(pending);
            output
                .render(transitions, latest, Vec::new(), now, false)
                .expect("render queued progress");
            output.latest.clone().expect("rendered progress")
        };
        reporter.report(indexing(50, 100));
        render_pending();
        let partial = IndexProgress {
            phase: IndexProgressPhase::Indexing,
            files_total: None,
            files_indexed: None,
            files_failed: Some(4),
            detail: None,
            embedding: None,
        };
        reporter.report(partial.clone());
        let inherited = render_pending();
        assert_eq!(
            (
                inherited.files_total,
                inherited.files_indexed,
                inherited.files_failed
            ),
            (Some(100), Some(50), Some(4))
        );

        reporter.report(IndexProgress {
            phase: IndexProgressPhase::Scanning,
            files_failed: None,
            ..partial.clone()
        });
        reporter.report(IndexProgress {
            files_failed: None,
            ..partial
        });
        let reset = render_pending();
        assert_eq!(
            (reset.files_total, reset.files_indexed, reset.files_failed),
            (None, None, None)
        );
        assert!(Stage::of(&reset) == Stage::Indexing);
        let last = &output.previous_line;
        assert!(!last.contains("50/100"));
        assert!(!last.contains("failed"));
    }

    #[test]
    fn fast_stages_survive_coalescing_and_finish_without_a_transient_animation() {
        let display = queued_display();
        let reporter = display.reporter();
        reporter.report(IndexProgress {
            phase: IndexProgressPhase::Scanning,
            ..indexing(0, 2)
        });
        reporter.report(indexing(0, 2));
        for stage in [
            IndexEmbeddingStage::Preparing,
            IndexEmbeddingStage::Downloading,
            IndexEmbeddingStage::Ready,
        ] {
            reporter.report(IndexProgress {
                embedding: Some(IndexEmbeddingProgress {
                    stage: Some(stage),
                    model: Some("local/test-model".into()),
                    ..IndexEmbeddingProgress::default()
                }),
                ..indexing(0, 2)
            });
        }
        reporter.report(indexing(1, 2));
        reporter.report(indexing(2, 2));
        for detail in [DETAIL_FINALIZING_INDEX, DETAIL_SAVING_INDEX] {
            reporter.report(IndexProgress {
                phase: IndexProgressPhase::Finalizing,
                detail: Some(detail.into()),
                ..indexing(2, 2)
            });
        }
        reporter.report(IndexProgress {
            phase: IndexProgressPhase::Done,
            ..indexing(2, 2)
        });
        let ProgressState::Terminal(state) = &display.state else {
            panic!("expected terminal progress");
        };
        let mut pending = state.0.lock().expect("pending progress");
        let capture = Capture::default();
        let now = Instant::now();
        let mut output = TerminalOutput {
            writer: Box::new(capture.clone()),
            color: false,
            unicode: true,
            latest: None,
            stage: None,
            stage_started: now,
            frame: String::new(),
            previous_line: String::new(),
            visible: false,
            columns: 80,
            width_checked: Some(now),
            tick: 0,
        };
        output
            .render(
                std::mem::take(&mut pending.transitions),
                pending.latest.take(),
                Vec::new(),
                now,
                true,
            )
            .expect("finish fast operation");
        output.finish().expect("cleanup");
        let text = capture.text().replace('\r', "").replace("\x1b[K", "");
        assert_eq!(
            text,
            concat!(
                "◆ Scanning workspace\n",
                "◆ Preparing model     local/test-model\n",
                "◆ Indexing files      2/2 files\n",
            )
        );
        assert_eq!(capture.frames().len(), 1, "one atomic history update");
        assert!(
            !text.contains("Index ready"),
            "only the CLI result can claim readiness"
        );
    }

    #[test]
    fn gradient_matches_reference_colors_and_plain_glyphs() {
        let bar = gradient_bar(3, 5, true, true);
        assert_eq!(
            bar,
            "\x1b[38;2;22;163;74m█\x1b[38;2;78;201;123m█\x1b[38;2;134;239;172m█\x1b[0m\x1b[2m░░\x1b[0m"
        );
        assert_eq!(gradient_bar(3, 5, false, true), "███░░");
        assert_eq!(gradient_bar(3, 5, false, false), "###--");
        assert!(gradient_bar(1, 2, true, true).starts_with("\x1b[38;2;134;239;172m"));
    }

    #[test]
    fn activity_stays_visible_without_claiming_a_percentage() {
        assert_eq!(activity_bar(8, 0, false, true), "████░░░░");
        assert_eq!(activity_bar(8, 4, false, true), "░░░░████");
        assert_eq!(activity_bar(8, 5, false, true), "░░░████░");
        assert_eq!(activity_bar(8, 8, false, true), "████░░░░");
        for width in 1..30 {
            for tick in 0..100 {
                let bar = activity_bar(width, tick, false, true);
                assert_eq!(bar.chars().count(), width);
                assert!(bar.contains('█'), "the moving block must never disappear");
            }
        }
    }

    #[test]
    fn live_output_reserves_the_last_terminal_column() {
        for unicode in [false, true] {
            for columns in 0..160 {
                for progress in [
                    indexing(usize::MAX - 1, usize::MAX),
                    IndexProgress {
                        detail: Some(DETAIL_FINALIZING_INDEX.into()),
                        ..indexing(10, 10)
                    },
                    IndexProgress {
                        phase: IndexProgressPhase::Scanning,
                        ..indexing(0, 0)
                    },
                ] {
                    let mut line = String::new();
                    format_terminal_progress(
                        &mut line,
                        &progress,
                        false,
                        unicode,
                        columns,
                        Duration::from_secs(100_000),
                        5,
                    );
                    assert!(
                        line.chars()
                            .map(|value| value.width_cjk().unwrap_or(0))
                            .sum::<usize>()
                            <= columns.saturating_sub(1),
                        "wrapped {columns}-column terminal: {line:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn file_progress_does_not_round_up_to_complete() {
        let mut line = String::new();
        format_terminal_progress(
            &mut line,
            &indexing(999, 1000),
            false,
            true,
            100,
            Duration::ZERO,
            0,
        );
        assert!(line.contains("99%"));
        assert!(!line.contains("100%"));
        assert!(line.contains('░'));
        line.clear();
        format_terminal_progress(
            &mut line,
            &indexing(1000, 1000),
            false,
            true,
            100,
            Duration::ZERO,
            0,
        );
        assert!(line.contains("Indexing files"));
        assert!(line.contains("1000/1000"));
        assert!(!line.contains("100%"));
        line.clear();
        format_terminal_progress(
            &mut line,
            &indexing(18_647, 36_718),
            false,
            true,
            100,
            Duration::ZERO,
            0,
        );
        assert!(line.contains("51%"));
    }

    #[test]
    fn indexing_updates_preserve_counts_with_both_width_policies() {
        for color in [false, true] {
            for unicode in [false, true] {
                let capture = Capture::default();
                let now = Instant::now();
                let mut output = TerminalOutput {
                    writer: Box::new(capture.clone()),
                    color,
                    unicode,
                    latest: None,
                    stage: None,
                    stage_started: now,
                    frame: String::new(),
                    previous_line: String::new(),
                    visible: false,
                    columns: 100,
                    width_checked: Some(now),
                    tick: 0,
                };
                output
                    .render(
                        Vec::new(),
                        Some(indexing(892, 20_936)),
                        Vec::new(),
                        now,
                        false,
                    )
                    .expect("first progress frame");
                output
                    .render(
                        Vec::new(),
                        Some(indexing(893, 20_936)),
                        Vec::new(),
                        now + FRAME_INTERVAL,
                        false,
                    )
                    .expect("next progress frame");
                let frames = capture.frames();
                assert_eq!(frames.len(), 2);
                let reference = format!("\r{}\x1b[K", output.previous_line).into_bytes();
                for cjk in [false, true] {
                    let actual = replay_line(&frames, cjk);
                    assert!(
                        actual.contains("893/20936"),
                        "color={color}, unicode={unicode}, cjk={cjk}: {actual:?}"
                    );
                    assert_eq!(actual, replay_line(std::slice::from_ref(&reference), cjk));
                }
                let frame = String::from_utf8_lossy(&frames[1]);
                if unicode {
                    assert!(frame.starts_with('\r'), "{frame:?}");
                    assert!(frame.contains("Indexing files"), "{frame:?}");
                } else {
                    assert!(frame.starts_with("\x1b["), "{frame:?}");
                    assert!(frame.ends_with("3/20936\x1b[K"), "{frame:?}");
                    assert!(!frame.contains("Indexing files"), "{frame:?}");
                    assert!(!frame.contains(['#', '-']), "{frame:?}");
                    assert!(!frame.contains('%'), "{frame:?}");
                }
            }
        }
    }

    #[test]
    fn a_blocked_terminal_write_does_not_block_progress_producers() {
        struct BlockedWriter {
            gate: Arc<(Mutex<bool>, Condvar)>,
            entered: std::sync::mpsc::Sender<()>,
        }
        impl Write for BlockedWriter {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                let _ = self.entered.send(());
                let (gate, wake) = &*self.gate;
                let mut released = gate.lock().expect("write gate");
                while !*released {
                    released = wake.wait(released).expect("write wait");
                }
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (entered, started) = std::sync::mpsc::channel();
        let display = IndexProgressDisplay::terminal(
            BlockedWriter {
                gate: Arc::clone(&gate),
                entered,
            },
            ColorMode::Never,
            true,
        );
        let reporter = display.reporter();
        reporter.report(indexing(0, 10));
        started
            .recv_timeout(Duration::from_secs(3))
            .expect("renderer entered writer");
        let (sender, received) = std::sync::mpsc::channel();
        let producer = thread::spawn(move || {
            reporter.report(indexing(1, 10));
            let _ = sender.send(());
        });
        let independent = received.recv_timeout(Duration::from_secs(1)).is_ok();
        *gate.0.lock().expect("release writer") = true;
        gate.1.notify_one();
        producer.join().expect("producer");
        display.finish();
        assert!(independent, "terminal I/O held the producer lock");
    }

    #[test]
    fn plain_bursts_are_throttled_but_each_tail_stage_is_logged() {
        let capture = Capture::default();
        let display = IndexProgressDisplay::new(capture.clone(), false, ColorMode::Never);
        let reporter = display.reporter();
        for indexed in 0..10_000 {
            reporter.report(indexing(indexed, 10_000));
        }
        for detail in [DETAIL_FINALIZING_INDEX, DETAIL_SAVING_INDEX] {
            reporter.report(IndexProgress {
                phase: IndexProgressPhase::Finalizing,
                detail: Some(detail.into()),
                ..indexing(10_000, 10_000)
            });
        }
        reporter.report(IndexProgress {
            phase: IndexProgressPhase::Done,
            ..indexing(10_000, 10_000)
        });
        drop(display);
        assert_eq!(capture.frames().len(), 4);
        assert_eq!(
            capture.text(),
            "Indexing: 0/10000 files\nOptimizing index: 10000/10000 files\nSaving index: 10000/10000 files\nFinishing index: 10000/10000 files\n"
        );
        assert!(!capture.text().contains('\x1b'));
    }

    #[test]
    fn terminal_coalesces_bursts_and_clears_line_on_drop() {
        let capture = Capture::default();
        let display = IndexProgressDisplay::terminal(capture.clone(), ColorMode::Never, true);
        let reporter = display.reporter();
        reporter.report(indexing(0, 10_000));
        capture.wait_for_frames(1);
        let started = Instant::now();
        for indexed in 1..10_000 {
            reporter.report(indexing(indexed, 10_000));
        }
        drop(display);
        let frames = capture.frames();
        let maximum = started.elapsed().as_millis() / FRAME_INTERVAL.as_millis() + 3;
        assert!(
            frames.len() as u128 <= maximum,
            "unthrottled frame count: {}",
            frames.len()
        );
        assert_eq!(frames.last().expect("cleanup"), b"\r\x1b[K");
        let text = capture.text();
        assert!(!text.contains("\x1b[?25l"));
        assert!(!text.contains("\x1b[?25h"));
        assert!(!text.contains("\x1b[2K"));
        assert!(String::from_utf8_lossy(&frames[0]).contains("Indexing files"));
        for frame in &frames[..frames.len() - 1] {
            let frame = String::from_utf8_lossy(frame);
            assert!(frame.ends_with("\x1b[K"));
            assert!(frame.starts_with('\r') || frame.starts_with("\x1b["));
        }
        reporter.report(indexing(10_000, 10_000));
        assert_eq!(
            capture.frames(),
            frames,
            "late events must not recreate the live line"
        );
    }

    #[test]
    fn heartbeat_animates_optimization_without_producer_events() {
        let capture = Capture::default();
        let display = IndexProgressDisplay::terminal(capture.clone(), ColorMode::Never, true);
        display.reporter().report(IndexProgress {
            phase: IndexProgressPhase::Finalizing,
            ..indexing(10, 10)
        });
        capture.wait_for_frames(3);
        display.finish();
        display.finish();
        let frames = capture.frames();
        assert_ne!(frames[1], frames[2]);
        let text = capture.text();
        assert!(text.contains("Finalizing index"));
        assert!(text.contains("elapsed"));
        assert!(!text.contains("100%"));
        assert!(!text.contains("\x1b[?25l"));
        assert!(!text.contains("\x1b[?25h"));
    }

    #[test]
    fn finalizing_phase_identifies_optimization_and_saving() {
        for detail in [
            None,
            Some(DETAIL_FINALIZING_INDEX),
            Some(DETAIL_SAVING_INDEX),
        ] {
            let progress = IndexProgress {
                phase: IndexProgressPhase::Finalizing,
                detail: detail.map(str::to_owned),
                ..indexing(10, 10)
            };
            let expected = if detail == Some(DETAIL_SAVING_INDEX) {
                Stage::Saving
            } else {
                Stage::Optimizing
            };
            assert!(Stage::of(&progress) == expected);
            let mut line = String::new();
            format_terminal_progress(
                &mut line,
                &progress,
                false,
                true,
                100,
                Duration::from_secs(3),
                0,
            );
            assert!(line.contains("Finalizing index"));
            assert!(line.contains("3.0s elapsed"));
            assert!(!line.contains("100%"));
        }
    }

    #[test]
    fn pipeline_done_stays_finishing_until_cli_cleanup_completes() {
        let capture = Capture::default();
        let display = IndexProgressDisplay::terminal(capture.clone(), ColorMode::Never, true);
        display.reporter().report(IndexProgress {
            phase: IndexProgressPhase::Done,
            ..indexing(9, 10)
        });
        capture.wait_for_frames(2);
        display.finish();
        let text = capture.text();
        assert!(text.contains("Finalizing index"));
        assert!(!text.contains("Index ready"));
        assert!(!text.contains("100%"));
    }

    #[test]
    fn warnings_are_durable_complete_and_survive_coalescing() {
        let warning = "Transformers cuda embedding initialization failed (Unable to configure CUDA ONNX embedding model), falling back to CPU.";
        for terminal in [false, true] {
            let capture = Capture::default();
            let display = if terminal {
                IndexProgressDisplay::terminal(capture.clone(), ColorMode::Never, true)
            } else {
                IndexProgressDisplay::new(capture.clone(), false, ColorMode::Never)
            };
            let reporter = display.reporter();
            let progress = IndexProgress {
                phase: IndexProgressPhase::Indexing,
                files_total: None,
                files_indexed: None,
                files_failed: None,
                detail: None,
                embedding: Some(IndexEmbeddingProgress {
                    stage: Some(IndexEmbeddingStage::Warning),
                    model: Some("local/all-minilm-l6-v2".into()),
                    message: Some(warning.into()),
                    ..IndexEmbeddingProgress::default()
                }),
            };
            reporter.report(progress.clone());
            reporter.report(progress);
            reporter.report(indexing(3, 8));
            drop(display);
            assert_eq!(capture.text().matches(warning).count(), 2);
        }
    }

    #[test]
    fn plain_progress_preserves_long_fields_and_sanitizes_controls() {
        let long_text = format!("{}\n\t\r\u{1b}tail", "模".repeat(120));
        let sanitized = format!("{}    tail", "模".repeat(120));
        let mut progress = IndexProgress {
            phase: IndexProgressPhase::Done,
            files_total: None,
            files_indexed: None,
            files_failed: None,
            detail: Some(long_text.clone()),
            embedding: None,
        };
        assert_eq!(
            format_progress(&progress, false).1,
            format!("Finishing index — {sanitized}")
        );
        progress.embedding = Some(IndexEmbeddingProgress {
            stage: Some(IndexEmbeddingStage::Warning),
            model: Some(long_text.clone()),
            message: Some(long_text),
            ..IndexEmbeddingProgress::default()
        });
        assert_eq!(
            format_progress(&progress, false).1,
            format!("Model warning: {sanitized} — {sanitized}")
        );
        let compact = "模".repeat(100);
        assert_eq!(
            format_progress(&progress, true).1,
            format!("Model warning: {compact} — {compact}")
        );
    }

    #[test]
    fn formats_download_bytes_and_index_counts() {
        let mut progress = IndexProgress {
            phase: IndexProgressPhase::Indexing,
            files_total: Some(8),
            files_indexed: Some(3),
            files_failed: Some(1),
            detail: None,
            embedding: None,
        };
        assert_eq!(
            format_progress(&progress, false).1,
            "Indexing: 3/8 files, 1 failed"
        );
        progress.embedding = Some(IndexEmbeddingProgress {
            stage: Some(IndexEmbeddingStage::Downloading),
            model: Some("local/model".into()),
            downloaded_bytes: Some(1024),
            total_bytes: Some(2048),
            ..IndexEmbeddingProgress::default()
        });
        assert_eq!(
            format_progress(&progress, false).1,
            "Downloading model: local/model 50% (1 KiB/2 KiB)"
        );
        progress.embedding.as_mut().expect("embedding").total_bytes = None;
        assert!(format_progress(&progress, false).1.ends_with("1 KiB"));
    }
