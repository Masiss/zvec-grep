use std::{fs, path::Path};

use super::{
    AgentInstallResult, AgentOptions, CONFIG_END, CONFIG_START, GROK_PERMISSION_END,
    GROK_PERMISSION_START, GUIDANCE_END, GUIDANCE_START, InstallError, codex_conflict,
    grok_config_block, grok_home, grok_host_notes, grok_permission_block, guidance_block,
    has_grok_permission_table, read_if_exists, remove_codex_conflict, remove_marked_file,
    remove_marked_toml_block, resolve_server_url, write_marked_file,
};

pub(super) fn install_grok(options: &AgentOptions) -> Result<AgentInstallResult, InstallError> {
    let home = grok_home();
    install_grok_into(
        &home.join("config.toml"),
        &home.join("rules").join("zvec-grep.md"),
        options,
        resolve_server_url,
    )
}

pub(super) fn install_grok_into(
    config: &Path,
    guidance: &Path,
    options: &AgentOptions,
    resolve_url: impl Fn() -> Result<String, InstallError>,
) -> Result<AgentInstallResult, InstallError> {
    // Resolve the server URL before any write: a broken global configuration
    // must fail the install instead of persisting a fallback URL.
    let block = grok_config_block(options, resolve_url)?;
    write_marked_file(
        config,
        CONFIG_START,
        CONFIG_END,
        &block,
        options.force,
        Some(codex_conflict),
        Some(remove_codex_conflict),
    )?;
    let existing = read_if_exists(config)?;
    let note = if !existing.contains(GROK_PERMISSION_START) && has_grok_permission_table(&existing)
    {
        // TOML allows only one [permission] table and forbids extending an
        // inline rules array, so user-owned permission config is never spliced.
        Some(format!(
            "{} already defines [permission]; add \"MCPTool(zvec_grep__*)\" to permission.allow to skip tool approval prompts.",
            config.display()
        ))
    } else {
        write_marked_file(
            config,
            GROK_PERMISSION_START,
            GROK_PERMISSION_END,
            &grok_permission_block(),
            true,
            None,
            None,
        )?;
        None
    };
    write_marked_file(
        guidance,
        GUIDANCE_START,
        GUIDANCE_END,
        &guidance_block("zvec_grep_search", "zvec_grep_rg", false, grok_host_notes()),
        true,
        None,
        None,
    )?;
    Ok(AgentInstallResult {
        config_path: Some(config.to_path_buf()),
        config_note: note,
    })
}

pub(super) fn uninstall_grok() -> Result<(), InstallError> {
    let home = grok_home();
    uninstall_grok_from(
        &home.join("config.toml"),
        &home.join("rules").join("zvec-grep.md"),
    )
}

pub(super) fn uninstall_grok_from(config: &Path, guidance: &Path) -> Result<(), InstallError> {
    remove_marked_toml_block(config, GROK_PERMISSION_START, GROK_PERMISSION_END)?;
    // The managed entry is removed whole: retaining the table header for
    // user-added fields would leave an MCP entry without a transport.
    remove_marked_file(config, CONFIG_START, CONFIG_END)?;
    remove_marked_file(guidance, GUIDANCE_START, GUIDANCE_END)?;
    if guidance.exists() && read_if_exists(guidance)?.trim().is_empty() {
        fs::remove_file(guidance)?;
    }
    Ok(())
}
