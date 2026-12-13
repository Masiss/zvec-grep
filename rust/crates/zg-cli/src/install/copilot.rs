use std::{
    path::{PathBuf},
};




use super::vscode::file_has_managed_block;
use super::{
    AgentOptions, GUIDANCE_END, GUIDANCE_START, InstallError, VSCODE_INSTRUCTIONS_FILE, absolute_path, copilot_server, env_path_non_empty, guidance_block, home_dir, install_strict_json_server, non_empty_env, remove_marked_file, remove_strict_json_server, write_marked_file,
};

fn copilot_home() -> PathBuf {
    env_path_non_empty("COPILOT_HOME").unwrap_or_else(|| home_dir().join(".copilot"))
}

pub(super) fn trimmed_env_path(name: &str) -> Option<PathBuf> {
    non_empty_env(name).map(|value| absolute_path(value.trim()))
}

pub(super) fn copilot_config_path() -> PathBuf {
    copilot_home().join("mcp-config.json")
}

pub(super) fn copilot_cli_guidance_path() -> PathBuf {
    copilot_home().join("copilot-instructions.md")
}

pub(super) fn vscode_guidance_path() -> PathBuf {
    copilot_home()
        .join("instructions")
        .join(VSCODE_INSTRUCTIONS_FILE)
}

pub(super) fn install_copilot(options: &AgentOptions) -> Result<(), InstallError> {
    install_strict_json_server(
        &copilot_config_path(),
        "mcpServers",
        copilot_server(options)?,
        options.force,
        "GitHub Copilot",
    )?;
    write_marked_file(
        &copilot_cli_guidance_path(),
        GUIDANCE_START,
        GUIDANCE_END,
        &guidance_block("zvec_grep_search", "zvec_grep_rg", false, ""),
        true,
        None,
        None,
    )
}

pub(super) fn uninstall_copilot() -> Result<(), InstallError> {
    remove_marked_file(&copilot_cli_guidance_path(), GUIDANCE_START, GUIDANCE_END)?;
    if !file_has_managed_block(&vscode_guidance_path())? {
        remove_strict_json_server(&copilot_config_path(), "mcpServers")?;
    }
    Ok(())
}
