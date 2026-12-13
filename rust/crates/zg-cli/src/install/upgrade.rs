use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{
    InstallError, atomic_write, copilot_config_path, env_path, env_path_non_empty, grok_home,
    home_dir, install_theme, jsonc_set_path, parse_json_object, parse_jsonc_object_options,
    qoder_ide_path, resolve_atomic_target, resolve_opencode_config, resolve_pi_home,
    resolve_qwen_home, vscode_config_paths,
};
use crate::{
    ColorMode, InstallArgs, MessageKind,
    theme::{StatusTheme, clean},
    write_message,
};

struct ConfigFile {
    path: PathBuf,
    container: &'static str,
    format: Format,
}

#[derive(Clone, Copy)]
enum Format {
    Json,
    Jsonc,
    JsoncTrailing,
    Toml,
}

/// Counts displayed after inspecting or upgrading installed integrations.
#[derive(Clone, Copy, Debug, Default)]
pub struct IntegrationUpgradeSummary {
    pub updated: usize,
    pub compatible: usize,
    pub manual: usize,
    pub failed: usize,
}

type Report = IntegrationUpgradeSummary;

/// The presentation category of one inspected integration or its backup.
#[derive(Clone, Copy, Debug)]
pub enum IntegrationUpgradeEntryKind {
    Upgraded,
    Preview,
    Compatible,
    Manual,
    Failed,
    Backup,
}

impl IntegrationUpgradeEntryKind {
    fn label(self) -> &'static str {
        match self {
            Self::Upgraded => "upgraded",
            Self::Preview => "would upgrade",
            Self::Compatible => "compatible",
            Self::Manual => "manual",
            Self::Failed => "failed",
            Self::Backup => "backup",
        }
    }
}

enum Launch {
    Ignore,
    Compatible,
    Manual,
    Update {
        array: &'static str,
        action_index: usize,
        script: Option<String>,
        replace_executable: bool,
    },
}

/// Migrates existing launch configurations without installing integrations or starting a server.
///
/// # Errors
///
/// Reports unreadable, invalid or unsupported configurations after processing
/// all independent files. Each changed file is backed up before replacement.
pub fn execute_upgrade_installed(args: &InstallArgs) -> Result<(), InstallError> {
    writeln!(
        crate::stdout(),
        "Upgrading existing integrations{}",
        if args.dry_run { " (dry run)" } else { "" }
    )?;
    let mut report = Report::default();
    let mut visited = HashSet::new();
    for candidate in configuration_files() {
        let result = candidate.and_then(|file| {
            (|| {
                let target = resolve_atomic_target(&file.path, &mut HashSet::new())?;
                if !visited.insert((target.clone(), file.container)) {
                    return Ok(());
                }
                upgrade_file(&file, &target, args.dry_run, &mut report)
            })()
            .map_err(|error: InstallError| {
                InstallError::Message(format!("{}: {error}", file.path.display()))
            })
        });
        if let Err(error) = result {
            report.failed += 1;
            write_entry(IntegrationUpgradeEntryKind::Failed, &error.to_string())?;
        }
    }
    write_report(
        &mut crate::stdout(),
        &report,
        args.dry_run,
        crate::stdout_supports_ansi(),
    )?;
    if report.updated + report.compatible + report.manual + report.failed == 0
        && !crate::stdout_supports_ansi()
    {
        writeln!(crate::stdout(), "No existing integrations found.")?;
    }
    if report.updated > 0 && !args.dry_run {
        writeln!(
            crate::stdout(),
            "  {}",
            install_theme()
                .muted("Reconnect agents to use the updated configuration. No server was started.")
        )?;
    }
    if report.failed > 0 || report.manual > 0 {
        return Err(InstallError::Message("Some configurations need attention; review the paths above and rerun zg --install --upgrade-installed.".to_owned()));
    }
    Ok(())
}

fn write_report(
    output: &mut impl Write,
    report: &Report,
    dry_run: bool,
    terminal: bool,
) -> io::Result<()> {
    write_integration_upgrade_summary(output, report, dry_run, ColorMode::Auto, terminal)
}

/// Renders upgrade counts without inspecting or modifying configuration files.
///
/// # Errors
/// Returns output writer errors.
pub fn write_integration_upgrade_summary(
    mut output: impl Write,
    report: &IntegrationUpgradeSummary,
    dry_run: bool,
    color: ColorMode,
    terminal: bool,
) -> io::Result<()> {
    if !terminal {
        return writeln!(
            output,
            "{}: {}, compatible: {}, manual: {}, failed: {}",
            if dry_run { "Would upgrade" } else { "Upgraded" },
            report.updated,
            report.compatible,
            report.manual,
            report.failed
        );
    }
    let (kind, title) = if report.updated + report.compatible + report.manual + report.failed == 0 {
        (MessageKind::Info, "No existing integrations found")
    } else if report.failed > 0 || report.manual > 0 {
        (MessageKind::Warning, "Integration upgrade needs attention")
    } else if dry_run {
        (MessageKind::Info, "Integration upgrade preview")
    } else {
        (MessageKind::Success, "Integrations up to date")
    };
    write_message(&mut output, kind, title, &[], color, terminal)?;
    let counts = [
        (
            report.updated,
            if dry_run { "would upgrade" } else { "upgraded" },
        ),
        (report.compatible, "compatible"),
        (report.manual, "manual"),
        (report.failed, "failed"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, label)| format!("{count} {label}"))
    .collect::<Vec<_>>();
    if !counts.is_empty() {
        writeln!(output, "  {}", counts.join(" · "))?;
    }
    Ok(())
}

fn write_entry(kind: IntegrationUpgradeEntryKind, detail: &str) -> io::Result<()> {
    write_integration_upgrade_entry(
        crate::stdout(),
        kind,
        detail,
        ColorMode::Auto,
        crate::stdout_supports_ansi(),
    )
}

/// Renders one integration outcome without performing an installation or upgrade.
///
/// # Errors
/// Returns output writer errors.
pub fn write_integration_upgrade_entry(
    mut output: impl Write,
    kind: IntegrationUpgradeEntryKind,
    detail: &str,
    color: ColorMode,
    terminal: bool,
) -> io::Result<()> {
    let status = kind.label();
    if !terminal {
        return writeln!(output, "  {status}: {}", clean(detail));
    }
    let (kind, title) = match kind {
        IntegrationUpgradeEntryKind::Upgraded => (MessageKind::Success, "Integration upgraded"),
        IntegrationUpgradeEntryKind::Preview => (MessageKind::Info, "Would upgrade integration"),
        IntegrationUpgradeEntryKind::Compatible => (MessageKind::Success, "Integration compatible"),
        IntegrationUpgradeEntryKind::Manual => (MessageKind::Warning, "Manual update required"),
        IntegrationUpgradeEntryKind::Failed => (MessageKind::Error, "Integration upgrade failed"),
        IntegrationUpgradeEntryKind::Backup => {
            let theme = StatusTheme::new(color, terminal);
            return writeln!(
                output,
                "  {}",
                theme.muted(&format!("{status}: {}", clean(detail)))
            );
        }
    };
    write_message(output, kind, title, &[detail], color, terminal)
}

mod files;
use files::*;
