use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::copilot::{copilot_cli_guidance_path, copilot_config_path, vscode_guidance_path};
use super::{
    AgentInstallResult, AgentOptions, GUIDANCE_END, GUIDANCE_START, InstallError, SHAPE_VSCODE,
    VSCODE_FRONTMATTER, atomic_write, copilot_server, executable_available, guidance_block,
    home_dir, install_strict_json_server, is_managed_json_server, preflight_jsonc_container,
    preflight_strict_json_server, read_if_exists, remove_jsonc_container, remove_marked_file,
    remove_strict_json_server, replace_marked_block, shaped_server, trimmed_env_path,
    update_jsonc_container, write_marked_file,
};

fn vscode_appdata() -> PathBuf {
    if let Some(path) = trimmed_env_path("VSCODE_APPDATA") {
        return path;
    }
    #[cfg(windows)]
    return trimmed_env_path("APPDATA").unwrap_or_else(|| home_dir().join("AppData/Roaming"));
    #[cfg(target_os = "macos")]
    return home_dir().join("Library/Application Support");
    #[cfg(all(not(windows), not(target_os = "macos")))]
    trimmed_env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home_dir().join(".config"))
}

pub(super) fn vscode_user_directories() -> Vec<PathBuf> {
    if let Some(path) = trimmed_env_path("VSCODE_USER_DIR") {
        return vec![path];
    }
    if let Some(path) = trimmed_env_path("VSCODE_PORTABLE") {
        return vec![path.join("user-data/User")];
    }
    let appdata = vscode_appdata();
    let channels = [("code", "Code"), ("code-insiders", "Code - Insiders")];
    let detected = channels
        .iter()
        .filter_map(|(executable, product)| {
            let path = appdata.join(product).join("User");
            (executable_available(executable) || path.exists()).then_some(path)
        })
        .collect::<Vec<_>>();
    if detected.is_empty() {
        vec![appdata.join("Code/User")]
    } else {
        detected
    }
}

pub(super) fn vscode_config_paths() -> Vec<PathBuf> {
    vscode_user_directories()
        .into_iter()
        .map(|path| path.join("mcp.json"))
        .collect()
}

fn vscode_server(options: &AgentOptions) -> Result<Value, InstallError> {
    shaped_server(options, SHAPE_VSCODE)
}

pub(super) fn install_vscode(options: &AgentOptions) -> Result<AgentInstallResult, InstallError> {
    let paths = vscode_config_paths();
    let copilot_path = copilot_config_path();
    let guidance_path = vscode_guidance_path();
    for path in &paths {
        preflight_jsonc_container(
            path,
            options.force,
            "VS Code",
            is_managed_json_server,
            "servers",
            true,
        )?;
    }
    preflight_strict_json_server(&copilot_path, "mcpServers", options.force, "GitHub Copilot")?;
    let existing_guidance = read_if_exists(&guidance_path)?;
    let _ = instructions_with_apply_to_all(&existing_guidance, &guidance_path)?;

    let server = vscode_server(options)?;
    let shared_server = copilot_server(options)?;
    for path in &paths {
        update_jsonc_container(
            path,
            &server,
            options.force,
            "VS Code",
            is_managed_json_server,
            "servers",
            true,
        )?;
    }
    install_strict_json_server(
        &copilot_path,
        "mcpServers",
        shared_server,
        options.force,
        "GitHub Copilot",
    )?;
    let frontmatter = instructions_with_apply_to_all(&existing_guidance, &guidance_path)?;
    if frontmatter != existing_guidance {
        atomic_write(&guidance_path, &frontmatter)?;
    }
    write_marked_file(
        &guidance_path,
        GUIDANCE_START,
        GUIDANCE_END,
        &guidance_block("zvec_grep_search", "zvec_grep_rg", false, ""),
        true,
        None,
        None,
    )?;
    let note = (paths.len() > 1).then(|| {
        format!(
            "every detected VS Code profile: {}",
            paths
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )
    });
    Ok(AgentInstallResult {
        config_path: paths.first().cloned(),
        config_note: note,
    })
}

pub(super) fn uninstall_vscode() -> Result<(), InstallError> {
    for path in vscode_config_paths() {
        remove_jsonc_container(&path, "VS Code", is_managed_json_server, "servers", true)?;
    }
    remove_vscode_guidance(&vscode_guidance_path())?;
    if !file_has_managed_block(&copilot_cli_guidance_path())? {
        remove_strict_json_server(&copilot_config_path(), "mcpServers")?;
    }
    Ok(())
}

fn instructions_with_apply_to_all(source: &str, path: &Path) -> Result<String, InstallError> {
    if source.trim().is_empty() {
        return Ok(VSCODE_FRONTMATTER.to_owned());
    }
    let lines = source.lines().collect::<Vec<_>>();
    if lines.first().is_none_or(|line| line.trim() != "---") {
        return Ok(format!("{VSCODE_FRONTMATTER}\n{source}"));
    }
    let closing = lines
        .iter()
        .skip(1)
        .position(|line| line.trim() == "---")
        .map(|index| index + 1)
        .ok_or_else(|| {
            InstallError::Message(format!(
                "Invalid instructions frontmatter in {}.",
                path.display()
            ))
        })?;
    if let Some(value) = lines.iter().skip(1).take(closing - 1).find_map(|line| {
        let (key, value) = line.trim().split_once(':')?;
        key.trim().eq_ignore_ascii_case("applyTo").then_some(value)
    }) {
        let covers_all = value
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .split(',')
            .map(|entry| entry.trim().trim_matches(['\'', '"']))
            .any(|entry| entry == "**" || entry == "**/*");
        if !covers_all {
            return Err(InstallError::Message(format!(
                "{} scopes its instructions with applyTo:{value}. zvec-grep guidance must apply to every file; add ** to its applyTo globs or remove the file, then re-run.",
                path.display()
            )));
        }
        return Ok(source.to_owned());
    }
    let mut result = Vec::with_capacity(lines.len() + 1);
    result.push(lines[0]);
    result.push("applyTo: '**'");
    result.extend_from_slice(&lines[1..]);
    Ok(result.join("\n") + if source.ends_with('\n') { "\n" } else { "" })
}

fn remove_vscode_guidance(path: &Path) -> Result<(), InstallError> {
    remove_marked_file(path, GUIDANCE_START, GUIDANCE_END)?;
    let remaining = read_if_exists(path)?;
    if remaining.is_empty() {
        return Ok(());
    }
    let next = if let Some(rest) = remaining.strip_prefix(VSCODE_FRONTMATTER) {
        rest.to_owned()
    } else {
        remaining.clone()
    };
    if next.trim().is_empty() {
        fs::remove_file(path)?;
    } else if next != remaining {
        atomic_write(path, &next)?;
    }
    Ok(())
}

pub(super) fn file_has_managed_block(path: &Path) -> Result<bool, InstallError> {
    Ok(replace_marked_block(&read_if_exists(path)?, GUIDANCE_START, GUIDANCE_END, "").is_some())
}
