use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};

use super::{
    AgentInstallResult, AgentOptions, GUIDANCE_END, GUIDANCE_START, InstallError, PI_CONTEXT_FILES,
    PI_DESCRIPTION, RG_PERMISSION, SEARCH_PERMISSION, absolute_path, expand_home, guidance_block,
    home_dir, install_warning, object_field_mut, parse_json_object, read_if_exists,
    read_json_object, remove_marked_file, resolve_atomic_target, resolve_server_url, stdio_args,
    write_json_object, write_marked_file,
};
use crate::McpInstallTransport;

pub(super) fn resolve_pi_home() -> Result<PathBuf, InstallError> {
    let Some(value) = env::var_os("PI_CODING_AGENT_DIR").filter(|value| !value.is_empty()) else {
        return Ok(home_dir().join(".pi").join("agent"));
    };
    let Some(value) = value.to_str() else {
        return Ok(absolute_path(PathBuf::from(value)));
    };
    if value.to_ascii_lowercase().starts_with("file://") {
        return Err(InstallError::Message(
            "PI_CODING_AGENT_DIR must use a native filesystem path, not a file:// URI".to_owned(),
        ));
    }
    #[cfg(windows)]
    if is_windows_shell_path(value) {
        return Err(InstallError::Message(
            "PI_CODING_AGENT_DIR must use a native Windows path, not a shell drive path".to_owned(),
        ));
    }
    Ok(expand_home(value))
}

#[cfg(any(windows, test))]
pub(super) fn is_windows_shell_path(value: &str) -> bool {
    let drive = value
        .strip_prefix("/mnt/")
        .or_else(|| value.strip_prefix("/cygdrive/"))
        .or_else(|| value.strip_prefix('/'));
    drive.is_some_and(|drive| {
        let bytes = drive.as_bytes();
        bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && (bytes.len() == 1 || bytes.get(1) == Some(&b'/'))
    })
}

fn read_pi_file(path: &Path) -> Result<String, InstallError> {
    read_if_exists(path)
        .map_err(|error| InstallError::Message(format!("Cannot read {}: {error}", path.display())))
}

fn pi_context_file(home: &Path) -> Result<PathBuf, InstallError> {
    for name in PI_CONTEXT_FILES {
        let path = home.join(name);
        if !path.is_file() {
            continue;
        }
        match fs::read_to_string(&path) {
            Ok(_) => return Ok(path),
            // Refuse to rewrite an active file that cannot be decoded losslessly.
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                return Err(InstallError::Message(format!(
                    "Cannot read {}: {error}",
                    path.display()
                )));
            }
            Err(_) => {}
        }
    }
    Ok(home.join("AGENTS.md"))
}

fn remove_pi_context_file(path: &Path) -> Result<(), InstallError> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(InstallError::Message(format!(
                "Cannot inspect {}: {error}",
                path.display()
            )));
        }
    }
    let source = read_pi_file(path)?;
    if source
        .lines()
        .any(|line| matches!(line.trim(), GUIDANCE_START | GUIDANCE_END))
    {
        remove_marked_file(path, GUIDANCE_START, GUIDANCE_END)?;
    }
    Ok(())
}

fn is_managed_pi_server(server: &Value) -> bool {
    server.is_object() && server.get("description").and_then(Value::as_str) == Some(PI_DESCRIPTION)
}

fn pi_server(
    existing: Option<&Value>,
    options: &AgentOptions,
    path: &Path,
) -> Result<Value, InstallError> {
    let existing = existing
        .filter(|server| is_managed_pi_server(server))
        .and_then(Value::as_object);
    let mut server = existing.cloned().unwrap_or_default();
    match options.transport {
        McpInstallTransport::Stdio => {
            for key in ["url", "headers", "oauth", "auth"] {
                server.shift_remove(key);
            }
            server.insert("type".to_owned(), json!("stdio"));
            server.insert("command".to_owned(), json!("zg"));
            server.insert("args".to_owned(), json!(stdio_args(options.toolset)));
        }
        McpInstallTransport::Http => {
            let url = resolve_server_url()?;
            for key in ["command", "args", "env", "cwd"] {
                server.shift_remove(key);
            }
            server.insert("type".to_owned(), json!("http"));
            server.insert("url".to_owned(), json!(url));
            if let Some(token) = &options.token_env {
                let headers = object_field_mut(&mut server, "headers", false, path)?;
                headers.retain(|key, _| !key.eq_ignore_ascii_case("Authorization"));
                headers.insert(
                    "Authorization".to_owned(),
                    json!(format!("Bearer ${{{token}}}")),
                );
                // Explicit bearer authentication takes precedence over saved login providers.
                server.shift_remove("oauth");
                server.shift_remove("auth");
            }
        }
    }
    server.insert("timeout".to_owned(), json!(options.timeout_seconds));
    // A missing exposure field on an existing entry selects the host's default mode.
    if existing.is_none() {
        server.insert("exposure".to_owned(), json!("direct"));
    }
    server.insert("description".to_owned(), json!(PI_DESCRIPTION));
    Ok(Value::Object(server))
}

pub(super) fn install_pi(options: &AgentOptions) -> Result<AgentInstallResult, InstallError> {
    let home = resolve_pi_home()?;
    let config = home.join("mcp.json");
    let mut root = read_json_object(&config).map_err(|error| {
        InstallError::Message(format!("Cannot read {}: {error}", config.display()))
    })?;
    let servers = object_field_mut(&mut root, "mcpServers", false, &config)?;
    if servers.contains_key("zvec-grep") {
        return Err(InstallError::Message(format!(
            "Conflicting zvec-grep MCP server found in {}; remove or rename it before installing zvec_grep for Pi",
            config.display()
        )));
    }
    let existing = servers.get("zvec_grep");
    if existing.is_some_and(|server| !is_managed_pi_server(server)) && !options.force {
        return Err(InstallError::Message(format!(
            "Existing unmanaged zvec_grep MCP server found in {}. Re-run with --force to replace it for Pi.",
            config.display()
        )));
    }
    let server = pi_server(existing, options, &config)?;
    let guidance = pi_context_file(&home)?;
    // Validate the default destination too when no readable context file exists.
    read_pi_file(&guidance)?;
    resolve_atomic_target(&config, &mut HashSet::new())?;
    resolve_atomic_target(&guidance, &mut HashSet::new())?;
    servers.insert("zvec_grep".to_owned(), server);
    write_json_object(&config, &root)?;
    write_marked_file(
        &guidance,
        GUIDANCE_START,
        GUIDANCE_END,
        &guidance_block(SEARCH_PERMISSION, RG_PERMISSION, false, pi_host_notes()),
        true,
        None,
        None,
    )?;
    Ok(AgentInstallResult {
        config_path: Some(config),
        config_note: Some(format!(
            "Guidance: {}. Use built-in MCP and /reload or a new session. Remote Embedding may require manual `zg --auth grant` authorization.",
            guidance.display()
        )),
    })
}

pub(super) fn uninstall_pi() -> Result<(), InstallError> {
    let home = resolve_pi_home()?;
    let config = home.join("mcp.json");
    let source = read_pi_file(&config)?;
    let mut root = if source.trim().is_empty() {
        Map::new()
    } else {
        parse_json_object(&config, &source)?
    };
    if root
        .get("mcpServers")
        .is_some_and(|value| !value.is_object())
    {
        return Err(InstallError::Message(format!(
            "Expected mcpServers in {} to be a JSON object",
            config.display()
        )));
    }
    if let Some(servers) = root.get_mut("mcpServers").and_then(Value::as_object_mut)
        && servers.get("zvec_grep").is_some_and(is_managed_pi_server)
    {
        servers.shift_remove("zvec_grep");
        if servers.is_empty() {
            root.shift_remove("mcpServers");
        }
        write_json_object(&config, &root)?;
    }
    for name in PI_CONTEXT_FILES {
        let path = home.join(name);
        if let Err(error) = remove_pi_context_file(&path) {
            install_warning(&format!(
                "Could not clean guidance {}: {error}",
                path.display()
            ));
        }
    }
    Ok(())
}

fn pi_host_notes() -> &'static str {
    "\n### Pi host notes\n- MCP tools use their complete `mcp__zvec_grep__*` names. With direct exposure, call them directly; with codemode or deferred exposure, discover them using the host's available codemode or tool-search tools.\n- The default agent toolset offers search only. When the managed rg tool is unavailable, use the host's available shell tool for exact lookup.\n- Built-in MCP currently lacks form elicitation and the newer authorization continuation protocol. If remote embedding reports that form elicitation is unsupported, explain the workspace, provider/endpoint and transmitted data, and ask the user to run `zg --auth grant \"<absolute-root>\" --capability embedding --scope workspace` in their terminal. Use the same root as the failed call; retry the original call once after the user confirms the grant. Do not grant silently, do not substitute `--allow-remote`, and do not request credentials to resolve a data-authorization error.\n- If the user explicitly chooses local FTS, retry search once with the original text in `fts`, omit `query`, `queries`, and `vector`, set `autoUpdate` to `false` and `freshness` to `eventual`, and preserve root, filters and limits. If the user cancels or a decision is unavailable, stop without granting access.\n"
}
