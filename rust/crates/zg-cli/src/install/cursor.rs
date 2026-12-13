



use super::{
    AgentOptions, InstallError, SHAPE_CURSOR, env_path, home_dir, is_managed_json_server, remove_jsonc_server, shaped_server, update_jsonc_server,
};

pub(super) fn install_cursor(options: &AgentOptions) -> Result<(), InstallError> {
    let path = env_path("CURSOR_CONFIG_DIR")
        .unwrap_or_else(|| home_dir().join(".cursor"))
        .join("mcp.json");
    let server = shaped_server(options, SHAPE_CURSOR)?;
    update_jsonc_server(
        &path,
        &server,
        options.force,
        "Cursor",
        is_managed_json_server,
    )
}

pub(super) fn uninstall_cursor() -> Result<(), InstallError> {
    let path = env_path("CURSOR_CONFIG_DIR")
        .unwrap_or_else(|| home_dir().join(".cursor"))
        .join("mcp.json");
    remove_jsonc_server(&path, "Cursor", is_managed_json_server)
}
