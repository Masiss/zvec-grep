use serde_json::Value;

use super::{
    AgentOptions, GUIDANCE_END, GUIDANCE_START, InstallError, RG_PERMISSION, SEARCH_PERMISSION,
    SHAPE_QODER, context_warning, env_path_non_empty, guidance_block, home_dir, install_warning,
    is_managed_json_server, is_managed_qoder_ide, preflight_jsonc_server, qoder_ide_path,
    remove_jsonc_server, remove_marked_file, remove_qoder_cli, shaped_server, update_jsonc_server,
    update_qoder_cli, validate_qoder_permissions, write_marked_file,
};

pub(super) fn install_qoder(options: &AgentOptions) -> Result<(), InstallError> {
    let home = env_path_non_empty("QODER_CONFIG_DIR").unwrap_or_else(|| home_dir().join(".qoder"));
    let settings = home.join("settings.json");
    let ide = qoder_ide_path();
    preflight_jsonc_server(
        &settings,
        options.force,
        "Qoder CLI",
        is_managed_json_server,
    )?;
    validate_qoder_permissions(&settings)?;
    preflight_jsonc_server(&ide, options.force, "Qoder IDE", is_managed_qoder_ide)?;

    update_qoder_cli(&settings, options)?;
    update_jsonc_server(
        &ide,
        &qoder_ide_server(options)?,
        options.force,
        "Qoder IDE",
        is_managed_qoder_ide,
    )?;
    if let Some(warning) = context_warning(&settings, "AGENTS.md")? {
        install_warning(&warning);
    }
    write_marked_file(
        &home.join("AGENTS.md"),
        GUIDANCE_START,
        GUIDANCE_END,
        &guidance_block(SEARCH_PERMISSION, RG_PERMISSION, true, ""),
        true,
        None,
        None,
    )
}

pub(super) fn uninstall_qoder() -> Result<(), InstallError> {
    let home = env_path_non_empty("QODER_CONFIG_DIR").unwrap_or_else(|| home_dir().join(".qoder"));
    remove_qoder_cli(&home.join("settings.json"))?;
    remove_jsonc_server(&qoder_ide_path(), "Qoder IDE", is_managed_qoder_ide)?;
    remove_marked_file(&home.join("AGENTS.md"), GUIDANCE_START, GUIDANCE_END)
}

fn qoder_ide_server(options: &AgentOptions) -> Result<Value, InstallError> {
    shaped_server(options, SHAPE_QODER)
}
