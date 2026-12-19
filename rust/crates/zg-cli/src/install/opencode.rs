use std::path::{Path, PathBuf};

use serde_json::json;

use crate::McpInstallTransport;

use super::{
    AgentInstallResult, AgentOptions, GUIDANCE_END, GUIDANCE_START, InstallError, absolute_path,
    guidance_block, home_dir, is_managed_json_server, non_empty_env, remove_jsonc_container,
    remove_marked_file, resolve_server_url, stdio_command, update_jsonc_container,
    write_marked_file,
};

pub(super) struct OpenCodeConfig {
    pub(super) path: PathBuf,
    pub(super) cleanup_paths: Vec<PathBuf>,
    pub(super) note: Option<String>,
}

pub(super) fn resolve_opencode_config() -> OpenCodeConfig {
    let trimmed_path = |name| non_empty_env(name).map(|value| absolute_path(value.trim()));
    if let Some(path) = trimmed_path("OPENCODE_CONFIG") {
        return OpenCodeConfig {
            cleanup_paths: vec![path.clone()],
            path,
            note: None,
        };
    }
    let directory = trimmed_path("XDG_CONFIG_HOME")
        .unwrap_or_else(|| absolute_path(home_dir().join(".config")))
        .join("opencode");
    let jsonc = directory.join("opencode.jsonc");
    let json = directory.join("opencode.json");
    let has_jsonc = jsonc.exists();
    OpenCodeConfig {
        path: if has_jsonc {
            jsonc.clone()
        } else {
            json.clone()
        },
        note: (has_jsonc && json.exists()).then(|| {
            "both opencode.jsonc and opencode.json exist; selected opencode.jsonc".to_owned()
        }),
        cleanup_paths: vec![jsonc, json],
    }
}

pub(super) fn install_opencode(options: &AgentOptions) -> Result<AgentInstallResult, InstallError> {
    let config = resolve_opencode_config();
    let path = config.path;
    let server = match options.transport {
        McpInstallTransport::Stdio => json!({
            "type": "local", "command": stdio_command(options.toolset), "enabled": true,
            "timeout": options.timeout_seconds.saturating_mul(1000)
        }),
        McpInstallTransport::Http => {
            let mut server = json!({
                "type": "remote", "url": resolve_server_url()?, "enabled": true,
                "timeout": options.timeout_seconds.saturating_mul(1000), "oauth": false
            });
            if let Some(token) = &options.token_env {
                server["headers"] = json!({"Authorization": format!("Bearer {{env:{token}}}")});
            }
            server
        }
    };
    update_jsonc_container(
        &path,
        &server,
        options.force,
        "OpenCode",
        is_managed_json_server,
        "mcp",
        true,
    )?;
    write_marked_file(
        &path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("AGENTS.md"),
        GUIDANCE_START,
        GUIDANCE_END,
        &guidance_block(
            "zvec_grep_zvec_grep_search",
            "zvec_grep_zvec_grep_rg",
            false,
            "",
        ),
        true,
        None,
        None,
    )?;
    Ok(AgentInstallResult {
        config_path: Some(path),
        config_note: config.note,
    })
}

pub(super) fn uninstall_opencode() -> Result<(), InstallError> {
    let config = resolve_opencode_config();
    let path = config.path;
    // Clean legacy managed entries from both global files; explicit overrides stay scoped.
    for cleanup_path in config.cleanup_paths {
        remove_jsonc_container(
            &cleanup_path,
            "OpenCode",
            is_managed_json_server,
            "mcp",
            true,
        )?;
    }
    remove_marked_file(
        &path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("AGENTS.md"),
        GUIDANCE_START,
        GUIDANCE_END,
    )
}
