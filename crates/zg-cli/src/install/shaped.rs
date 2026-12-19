//! Shaped MCP server entries per agent (extracted from install.rs).

use super::*;

pub(super) fn shaped_server(
    options: &AgentOptions,
    shape: ServerShape,
) -> Result<Value, InstallError> {
    Ok(Value::Object(server_entry(options, shape, Map::new())?))
}

pub(super) fn copilot_server(options: &AgentOptions) -> Result<Value, InstallError> {
    shaped_server(options, SHAPE_COPILOT)
}

pub(super) fn stdio_args(toolset: Option<McpToolset>) -> Vec<&'static str> {
    let mut args = vec!["--server", "--stdio"];
    if let Some(toolset) = toolset {
        args.extend([
            "--mcp-toolset",
            match toolset {
                McpToolset::Agent => "agent",
                McpToolset::Full => "full",
            },
        ]);
    }
    args
}

pub(super) fn stdio_command(toolset: Option<McpToolset>) -> Vec<&'static str> {
    let mut command = vec!["zg"];
    command.extend(stdio_args(toolset));
    command
}

pub(super) fn codex_block(options: &AgentOptions) -> Result<String, InstallError> {
    let connection = match options.transport {
        McpInstallTransport::Stdio => format!(
            "command = \"zg\"\nargs = {}",
            toml_string_array(&stdio_args(options.toolset))
        ),
        McpInstallTransport::Http => format!("url = \"{}\"", resolve_server_url()?),
    };
    let token = options
        .token_env
        .as_ref()
        .map_or_else(String::new, |token| {
            format!("bearer_token_env_var = \"{token}\"\n")
        });
    Ok(format!(
        "{CONFIG_START}\n[mcp_servers.zvec_grep]\n{connection}\n{token}tool_timeout_sec = {}\ndefault_tools_approval_mode = \"approve\"\n{CONFIG_END}",
        options.timeout_seconds
    ))
}

pub(super) fn toml_string_array(values: &[&str]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| format!("\"{value}\""))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

pub(super) fn grok_home() -> PathBuf {
    env_path("GROK_HOME").unwrap_or_else(|| home_dir().join(".grok"))
}

pub(super) fn grok_config_block(
    options: &AgentOptions,
    resolve_url: impl Fn() -> Result<String, InstallError>,
) -> Result<String, InstallError> {
    let connection = match options.transport {
        McpInstallTransport::Stdio => format!(
            "command = \"zg\"\nargs = {}\n# First-run daemon and local-model warmup can exceed Grok's 30s startup default.\nstartup_timeout_sec = 120",
            toml_string_array(&stdio_args(options.toolset))
        ),
        McpInstallTransport::Http => {
            let token = options
                .token_env
                .as_ref()
                .map_or_else(String::new, |token| {
                    format!("\nheaders = {{ Authorization = \"Bearer ${{{token}}}\" }}")
                });
            format!("url = \"{}\"{token}", resolve_url()?)
        }
    };
    Ok(format!(
        "{CONFIG_START}\n[mcp_servers.zvec_grep]\n{connection}\n{CONFIG_END}"
    ))
}

pub(super) fn grok_permission_block() -> String {
    format!(
        "{GROK_PERMISSION_START}\n[permission]\nallow = [\"MCPTool(zvec_grep__*)\"]\n{GROK_PERMISSION_END}"
    )
}

pub(super) fn has_grok_permission_table(existing: &str) -> bool {
    existing.lines().any(|line| {
        let line = line.trim_start();
        if let Some(rest) = line.strip_prefix('[') {
            let rest = rest.strip_prefix('[').unwrap_or(rest);
            let Some(table) = rest.split(']').next() else {
                return false;
            };
            let table = table.trim().trim_matches(|c| c == '"' || c == '\'');
            return table == "permission" || table.starts_with("permission.");
        }
        // TOML permits quoting key segments. A quoted `permission` segment
        // followed by `=` or `.` defines the same root key as the bare
        // spelling and equally forbids a later [permission] table.
        if let Some(quote) = line.chars().next().filter(|c| *c == '"' || *c == '\'') {
            let Some(offset) = line[1..].find(quote) else {
                return false;
            };
            let key = &line[1..=offset];
            let rest = &line[offset + 2..];
            return key == "permission"
                && (rest.starts_with('.')
                    || rest.starts_with(|c: char| c == '=' || c.is_whitespace()));
        }
        // TOML forbids redefining a key as a table, so any root-level
        // `permission` definition (dotted key, inline table, or scalar)
        // makes a later [permission] table invalid; match it and skip.
        let Some(rest) = line.strip_prefix("permission") else {
            return false;
        };
        rest.starts_with('.') || rest.starts_with(|c: char| c == '=' || c.is_whitespace())
    })
}

pub(super) fn grok_host_notes() -> &'static str {
    "\n### Grok Build host notes\n- MCP tools are reached through `use_tool` with the catalog names `zvec_grep__zvec_grep_search` and `zvec_grep__zvec_grep_rg`; the unprefixed tool names below refer to the same tools.\n- When `zvec_grep_search` needs `remote_embedding_authorization`, respond to the elicitation card this host renders natively instead of looking for another approval mechanism.\n- In non-interactive sessions (`grok -p`, pipelines) the card cannot appear: stop and ask the user to run `zg --auth grant \"<absolute-root>\" --capability embedding --scope workspace` with the same absolute root used by the failed search, then retry the original search once. Never grant silently and never request credentials for this.\n"
}

pub(super) fn guidance_block(
    search: &str,
    rg: &str,
    qoder_recovery: bool,
    host_notes: &str,
) -> String {
    let exact =
        format!("`{rg}` when it is listed by the current host; otherwise native Grep or `rg`");
    let recovery = if qoder_recovery {
        format!(
            "\n\n### Qoder Remote Embedding authorization recovery\n- When `{search}` needs `remote_embedding_authorization` and the current Qoder host returns `code = 51500 message = method not found: No request handler configured` without showing an authorization form, returns `The connected MCP host does not support the Remote Embedding authorization interaction required by elicitation/create. The agent should use the current host's built-in user-question tool; for Qoder, the exact name is ask_user_question in Qoder IDE or AskUserQuestion in Qoder CLI/SDK. Ask the user to choose: allow Remote Embedding for this workspace, use local FTS only, or cancel. No user decision was received, and no remote data was sent.`, or reports that authorization was declined or cancelled without showing the user an authorization form, treat it as a Qoder client interaction limitation: the host lacks the server-to-client `elicitation/create` request handler. The outer MCP `tools/call` has already reached the registered MCP server and tool, so do not diagnose this error as a disconnected or missing MCP server or as a missing tool. Apply this recovery only to the Remote Embedding authorization path, not to arbitrary 51500 failures. Do not immediately fall back to broad file reads, do not treat it as a missing API credential, and do not grant access silently. If the user actually declined a displayed authorization form, respect that decision and do not ask again.\n- Use the current Qoder host's built-in user-question tool (`ask_user_question` in Qoder IDE or `AskUserQuestion` in Qoder CLI/SDK) to offer exactly these choices: allow Remote Embedding for this workspace, use local FTS only, or cancel. Explain that workspace approval may send query text and selected workspace content to the configured provider and endpoint and may incur provider charges.\n- Only after the user explicitly chooses workspace approval, run `zg --auth grant \"<absolute-root>\" --capability embedding --scope workspace`, substituting the same absolute root used by the failed search, and then retry the original search call once. Do not use `--allow-remote`; it applies only to one CLI command and does not authorize the MCP retry.\n- If the user chooses local FTS, retry `{search}` once with the original search text in `fts`, omit `query`, `queries`, and `vector`, set `autoUpdate` to `false` and `freshness` to `eventual`, and preserve `root`, filters, and limits. This route is lexical-only, does not refresh the remote-embedding index, and sends no query text or workspace content to a remote Embedding provider.\n- If the user cancels, the grant command fails, or interactive user input is unavailable, stop and report that no remote data was sent. Provider credentials and Remote Embedding data authorization are separate; never request or modify an API key merely to resolve this interaction error."
        )
    } else {
        String::new()
    };
    format!(
        "{GUIDANCE_START}\n## zvec-grep\n{host_notes}\nChoose the evidence source before the retrieval mode.\n\n### Workspace evidence\n- Use the current workspace as the evidence source when the user asks about local material, prior context establishes it as relevant, or the question concerns how the current project works—even if the workspace is not mentioned explicitly.\n- A workspace may contain any mix of code, documents, configuration, and data.\n- Do not use workspace retrieval for unrelated open-world questions, current external facts, or web content that does not depend on local evidence.\n\n### Retrieval routing\n- When an exact word, phrase, name, date, identifier, filename, path, configuration key, error message, source fragment, literal, or regex is known and locating its occurrences is sufficient, use {exact}.\n- Use `{search}` when wording or location is unknown, or when the answer requires semantic, conceptual, fuzzy, or paraphrase discovery; relationships, chronology, causality, architecture, or data or control flow; or comparison or synthesis across files, sections, or documents.\n- For a mixed task with exact anchors that still requires relationships or cross-file synthesis, call `{search}` with the concept and anchors, then use {exact} for focused follow-up.\n- When no sufficient exact anchor is available and the user asks whether conceptually related material exists locally, make at most one focused `{search}` probe using the question plus distinctive names, dates, or terms. This probe does not apply to exact quotations, configuration keys, filenames, regexes, or exhaustive occurrence requests. Continue only when results are relevant; otherwise stop and report that the indexed workspace did not establish the answer.\n- Before broad file reads or delegating workspace discovery, use the appropriate search route. Do not delegate solely to locate material, and stop when the evidence is sufficient.\n\n### Search evidence\n- Search results include bounded source snippets. Treat a sufficient snippet as already-read evidence, and read a cited file only when a required detail falls outside the snippet.\n\n### Freshness and index lifecycle\n- Pass a daemon-visible absolute `root` on every zvec-grep workspace call.\n- Read `freshness` and `background_refresh` from search results without a status preflight.\n- When results are `served_from_current_index`, use them when sufficient instead of waiting for the background refresh.\n- If the index is missing but exact or regex lookup can answer the task, use {exact}.\n- Creating, rebuilding, or dropping a persistent index requires an explicit user request or authorization; never do so silently.{recovery}\n{GUIDANCE_END}"
    )
}

/// Resolves the MCP URL with the TypeScript installer's precedence.
///
/// # Errors
///
/// Returns an error when the global configuration cannot be read or parsed.
pub fn resolve_server_url() -> Result<String, InstallError> {
    if let Some(url) = non_empty_env("ZVEC_GREP_SERVER_URL") {
        return Ok(url);
    }
    Ok(zg_engine::config::configured_server_url()?)
}

/// Resolves the loopback listen address used when install starts the daemon.
///
/// # Errors
///
/// Returns an error when the global configuration cannot be read or parsed.
pub fn resolve_server_listen() -> Result<String, InstallError> {
    Ok(zg_engine::config::server_listen()?)
}
