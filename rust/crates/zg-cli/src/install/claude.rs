use std::env;

use serde_json::{Map, Value};

use super::{
    AgentOptions, GUIDANCE_END, GUIDANCE_START, InstallError, SHAPE_CLAUDE, env_path,
    guidance_block, home_dir, object_field_mut, read_json_object, reject_unmanaged,
    remove_marked_file, remove_strict_json_server, server_entry, update_claude_permission,
    write_json_object, write_marked_file,
};

pub(super) fn install_claude(options: &AgentOptions) -> Result<(), InstallError> {
    let directory = env_path("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home_dir().join(".claude"));
    let mcp_path = if env::var_os("CLAUDE_CONFIG_DIR").is_some() {
        directory.join(".claude.json")
    } else {
        home_dir().join(".claude.json")
    };
    let mut root = read_json_object(&mcp_path)?;
    let servers = object_field_mut(&mut root, "mcpServers", options.force, &mcp_path)?;
    reject_unmanaged(
        servers.get("zvec_grep"),
        options.force,
        &mcp_path,
        "Claude Code",
    )?;
    let retained = servers
        .get("zvec_grep")
        .and_then(Value::as_object)
        .map(|server| {
            server
                .iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "type" | "url" | "command" | "args" | "headers"
                    )
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect::<Map<_, _>>()
        })
        .unwrap_or_default();
    let server = server_entry(options, SHAPE_CLAUDE, retained)?;
    servers.insert("zvec_grep".to_owned(), Value::Object(server));
    write_json_object(&mcp_path, &root)?;

    let settings_path = directory.join("settings.json");
    update_claude_permission(&settings_path, true)?;
    write_marked_file(
        &directory.join("CLAUDE.md"),
        GUIDANCE_START,
        GUIDANCE_END,
        &guidance_block("zvec_grep_search", "zvec_grep_rg", false, ""),
        true,
        None,
        None,
    )
}

pub(super) fn uninstall_claude() -> Result<(), InstallError> {
    let directory = env_path("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home_dir().join(".claude"));
    let mcp_path = if env::var_os("CLAUDE_CONFIG_DIR").is_some() {
        directory.join(".claude.json")
    } else {
        home_dir().join(".claude.json")
    };
    remove_strict_json_server(&mcp_path, "mcpServers")?;
    update_claude_permission(&directory.join("settings.json"), false)?;
    remove_marked_file(&directory.join("CLAUDE.md"), GUIDANCE_START, GUIDANCE_END)
}
