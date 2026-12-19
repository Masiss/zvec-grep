//! TOML upgrade handling (extracted from files.rs).

use super::*;

pub(super) fn upgrade_toml(
    source: &str,
    path: &Path,
    report: &mut Report,
) -> Result<(String, usize), InstallError> {
    let root: TomlConfig = toml::from_str(source)
        .map_err(|_| InstallError::Message("Invalid TOML configuration".to_owned()))?;
    let mut edits = Vec::new();
    let mut changes = 0;
    for (name, server) in root.mcp_servers {
        let mut value = Map::new();
        if let Some(command) = &server.command {
            value.insert("command".to_owned(), json!(command.get_ref()));
        }
        if let Some(args) = &server.args {
            value.insert(
                "args".to_owned(),
                json!(args.iter().map(toml::Spanned::get_ref).collect::<Vec<_>>()),
            );
        }
        if let Some(url) = &server.url {
            value.insert("url".to_owned(), json!(url));
        }
        if let Some(description) = &server.description {
            value.insert("description".to_owned(), json!(description));
        }
        let launch = launch(&name, &Value::Object(value));
        note_launch(path, &name, &launch, report)?;
        if let Launch::Update {
            action_index,
            script,
            replace_executable,
            ..
        } = launch
        {
            changes += 1;
            let args = server.args.as_ref().expect("validated launch arguments");
            edits.push((args[action_index].span(), "\"--server\"".to_owned()));
            if script.is_some() {
                let first = args[0].span();
                let between = first.end..args[1].span().start;
                let mut comment = false;
                let comma = source[between.clone()]
                    .char_indices()
                    .find_map(|(offset, character)| {
                        match character {
                            '\n' => comment = false,
                            '#' => comment = true,
                            ',' if !comment => return Some(between.start + offset),
                            _ => {}
                        }
                        None
                    })
                    .expect("validated array separator");
                edits.push((first, String::new()));
                edits.push((comma..comma + 1, String::new()));
            }
            if replace_executable {
                edits.push((
                    server
                        .command
                        .as_ref()
                        .expect("validated launch command")
                        .span(),
                    toml::Value::String(env::current_exe()?.to_string_lossy().into_owned())
                        .to_string(),
                ));
            }
        }
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut next = source.to_owned();
    for (span, replacement) in edits {
        next.replace_range(span, &replacement);
    }
    Ok((next, changes))
}

#[cfg(test)]
mod presentation_tests {
    use super::*;

    #[test]
    pub(super) fn public_entry_renderer_preserves_plain_labels_and_sanitizes_details() {
        for (kind, label) in [
            (IntegrationUpgradeEntryKind::Upgraded, "upgraded"),
            (IntegrationUpgradeEntryKind::Preview, "would upgrade"),
            (IntegrationUpgradeEntryKind::Compatible, "compatible"),
            (IntegrationUpgradeEntryKind::Manual, "manual"),
            (IntegrationUpgradeEntryKind::Failed, "failed"),
            (IntegrationUpgradeEntryKind::Backup, "backup"),
        ] {
            let mut output = Vec::new();
            write_integration_upgrade_entry(
                &mut output,
                kind,
                "fixture\x1b[2J\npath",
                ColorMode::Always,
                false,
            )
            .expect("plain entry");
            assert_eq!(
                String::from_utf8(output).expect("UTF-8 entry"),
                format!("  {label}: fixture [2J path\n")
            );
        }
    }

    #[test]
    pub(super) fn public_upgrade_renderers_respect_explicit_color_policy() {
        for color in [ColorMode::Never, ColorMode::Always] {
            let mut output = Vec::new();
            write_integration_upgrade_entry(
                &mut output,
                IntegrationUpgradeEntryKind::Upgraded,
                "fixture",
                color,
                true,
            )
            .expect("terminal entry");
            write_integration_upgrade_entry(
                &mut output,
                IntegrationUpgradeEntryKind::Failed,
                "fixture",
                color,
                true,
            )
            .expect("terminal failure");
            write_integration_upgrade_summary(
                &mut output,
                &IntegrationUpgradeSummary {
                    updated: 1,
                    ..Default::default()
                },
                false,
                color,
                true,
            )
            .expect("terminal summary");
            let output = String::from_utf8(output).expect("UTF-8 report");
            assert_eq!(output.contains("\x1b["), color == ColorMode::Always);
            let theme = crate::theme::status_theme(color, true);
            let unicode = crate::theme::unicode_supported();
            let marker = theme.success(if unicode { "✓" } else { "+" });
            assert!(output.starts_with(&format!("{marker} Integration upgraded\n")));
            assert!(output.contains(&format!("\n{marker} Integrations up to date\n")));
            assert!(output.contains(&format!(
                "\n{} Integration upgrade failed\n",
                theme.danger("Error:")
            )));
        }
    }

    #[test]
    pub(super) fn upgrade_preview_and_partial_failure_never_report_success() {
        let mut preview = Vec::new();
        write_report(
            &mut preview,
            &Report {
                updated: 2,
                ..Report::default()
            },
            true,
            true,
        )
        .expect("preview");
        let preview = String::from_utf8(preview).expect("UTF-8 preview");
        assert!(preview.contains("Integration upgrade preview"));
        assert!(preview.contains("2 would upgrade"));
        let theme = crate::theme::status_theme(ColorMode::Auto, true);
        let marker = theme.muted(if crate::theme::unicode_supported() {
            "·"
        } else {
            "-"
        });
        assert!(preview.starts_with(&format!("{marker} Integration upgrade preview\n")));

        let mut partial = Vec::new();
        write_report(
            &mut partial,
            &Report {
                updated: 2,
                failed: 1,
                manual: 1,
                ..Report::default()
            },
            false,
            true,
        )
        .expect("partial failure");
        let partial = String::from_utf8(partial).expect("UTF-8 partial failure");
        assert!(partial.contains("Integration upgrade needs attention"));
        assert!(partial.contains("2 upgraded · 1 manual · 1 failed"));
        assert!(partial.starts_with(&format!(
            "{} Integration upgrade needs attention\n",
            theme.warning("Warning:")
        )));
    }

    #[test]
    pub(super) fn plain_upgrade_report_retains_all_counts() {
        let mut output = Vec::new();
        write_report(
            &mut output,
            &Report {
                updated: 1,
                ..Report::default()
            },
            false,
            false,
        )
        .expect("plain report");
        assert_eq!(
            String::from_utf8(output).expect("UTF-8 report"),
            "Upgraded: 1, compatible: 0, manual: 0, failed: 0\n"
        );
    }
}
