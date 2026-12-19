use super::{
    AgentOptions, GUIDANCE_END, GUIDANCE_START, InstallError, copilot_cli_guidance_path,
    copilot_config_path, copilot_server, file_has_managed_block, guidance_block,
    install_strict_json_server, remove_marked_file, remove_strict_json_server,
    vscode_guidance_path, write_marked_file,
};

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
