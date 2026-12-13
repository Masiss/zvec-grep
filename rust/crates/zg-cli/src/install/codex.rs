use std::{
    path::{Path},
};

use super::{
    AgentOptions, CONFIG_END, CONFIG_START, GUIDANCE_END, GUIDANCE_START, InstallError, codex_block, codex_conflict, env_path, guidance_block, home_dir, remove_codex_conflict, remove_marked_file, write_marked_file,
};



pub(super) fn install_codex(options: &AgentOptions) -> Result<(), InstallError> {
    let home = env_path("CODEX_HOME").unwrap_or_else(|| home_dir().join(".codex"));
    let config = home.join("config.toml");
    let guidance = home.join("AGENTS.md");
    write_marked_file(
        &config,
        CONFIG_START,
        CONFIG_END,
        &codex_block(options)?,
        options.force,
        Some(codex_conflict),
        Some(remove_codex_conflict),
    )?;
    write_marked_file(
        &guidance,
        GUIDANCE_START,
        GUIDANCE_END,
        &guidance_block("zvec_grep_search", "zvec_grep_rg", false, ""),
        true,
        None,
        None,
    )
}

pub(super) fn uninstall_codex() -> Result<(), InstallError> {
    let home = env_path("CODEX_HOME").unwrap_or_else(|| home_dir().join(".codex"));
    uninstall_codex_from(&home.join("config.toml"), &home.join("AGENTS.md"))
}

pub(super) fn uninstall_codex_from(config: &Path, guidance: &Path) -> Result<(), InstallError> {
    // The managed entry is removed whole: retaining the table header for
    // user-added fields would leave an MCP entry without a transport.
    remove_marked_file(config, CONFIG_START, CONFIG_END)?;
    remove_marked_file(guidance, GUIDANCE_START, GUIDANCE_END)
}
