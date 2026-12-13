use std::{
    collections::{BTreeSet, HashSet},
    env, fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};
use thiserror::Error;
use uuid::Uuid;

use crate::{
    ColorMode, InstallArgs, McpInstallTransport, McpToolset, MessageKind, UninstallArgs,
    theme::{StatusTheme, clean, display_path},
    write_message,
};

mod io_helpers;
mod json_server;
mod selection;
mod upgrade;

use io_helpers::{
    update_claude_permission, read_json_object, parse_json_object, write_json_object,
    read_if_exists, atomic_write, resolve_atomic_target, absolute_path,
    write_marked_file, remove_marked_file, remove_marked_toml_block, replace_marked_block,
    codex_conflict, remove_codex_conflict, home_dir, env_path,
    env_path_non_empty, non_empty_env, qoder_ide_path, resolve_qwen_home,
    expand_home, context_warning, validate_qoder_permissions, qoder_allow_rules,
    update_qoder_cli, remove_qoder_cli, qoder_owned_permissions, qoder_description,
};

use json_server::{
    ensure_newline, has_jsonc_comments, install_strict_json_server, is_managed_json_server,
    is_managed_qoder_ide, is_managed_qwen, jsonc_remove_path, jsonc_set_path, object_field_mut,
    parse_jsonc_object, parse_jsonc_object_options, preflight_jsonc_container,
    preflight_jsonc_server, preflight_strict_json_server, reject_unmanaged,
    remove_jsonc_container, remove_jsonc_server, remove_strict_json_server,
    update_jsonc_container, update_jsonc_server,
};

use selection::prompt_agent_selection;
pub use upgrade::{
    IntegrationUpgradeEntryKind, IntegrationUpgradeSummary, execute_upgrade_installed,
    write_integration_upgrade_entry, write_integration_upgrade_summary,
};

const CONFIG_START: &str = "# ZVEC_GREP_START";
const CONFIG_END: &str = "# ZVEC_GREP_END";
const GROK_PERMISSION_START: &str = "# ZVEC_GREP_PERMISSION_START";
const GROK_PERMISSION_END: &str = "# ZVEC_GREP_PERMISSION_END";
const GUIDANCE_START: &str = "<!-- ZVEC_GREP_START -->";
const GUIDANCE_END: &str = "<!-- ZVEC_GREP_END -->";
const CLAUDE_PERMISSION: &str = "mcp__zvec_grep__*";
const SEARCH_PERMISSION: &str = "mcp__zvec_grep__zvec_grep_search";
const RG_PERMISSION: &str = "mcp__zvec_grep__zvec_grep_rg";
// Persisted ownership markers stay stable across CLI grammar migrations.
const QODER_DESCRIPTION: &str = "Managed by zg install";
const QODER_OWNERSHIP_PREFIX: &str = "Managed by zg install; managed permissions=";
const VSCODE_INSTRUCTIONS_FILE: &str = "zvec-grep.instructions.md";
const VSCODE_FRONTMATTER: &str = "---\napplyTo: '**'\n---\n";
const PI_DESCRIPTION: &str =
    "Workspace semantic search and exact text lookup. Managed by zg install.";
const PI_CONTEXT_FILES: [&str; 5] = [
    "AGENTS.override.md",
    "AGENTS.md",
    "AGENTS.MD",
    "CLAUDE.md",
    "CLAUDE.MD",
];

#[derive(Debug, Error)]
pub enum InstallError {
    #[error("{0}")]
    Message(String),
    #[error(transparent)]
    Config(#[from] zg_engine::EngineError),
    #[error("installer I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("installer JSON failed: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Clone, Debug)]
pub struct InstallOutcome {
    pub agent_labels: Vec<&'static str>,
    pub transport: McpInstallTransport,
    pub mcp_toolset: Option<McpToolset>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Agent {
    Claude,
    Codex,
    OpenCode,
    Cursor,
    Qwen,
    Qoder,
    Copilot,
    VsCode,
    Grok,
    Pi,
}

impl Agent {
    const ALL: [Self; 10] = [
        Self::Claude,
        Self::Codex,
        Self::OpenCode,
        Self::Cursor,
        Self::Qwen,
        Self::Qoder,
        Self::Copilot,
        Self::VsCode,
        Self::Grok,
        Self::Pi,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Cursor => "Cursor",
            Self::Qwen => "Qwen Code",
            Self::Qoder => "Qoder",
            Self::Copilot => "GitHub Copilot",
            Self::VsCode => "VS Code",
            Self::Grok => "Grok Build",
            Self::Pi => "Pi",
        }
    }

    const fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Cursor => "cursor",
            Self::Qwen => "qwen",
            Self::Qoder => "qoder",
            Self::Copilot => "copilot",
            Self::VsCode => "vscode",
            Self::Grok => "grok",
            Self::Pi => "pi",
        }
    }
}

#[derive(Clone, Debug)]
struct AgentOptions {
    force: bool,
    transport: McpInstallTransport,
    toolset: Option<McpToolset>,
    timeout_seconds: u64,
    token_env: Option<String>,
}

/// Installs the selected agent integrations and returns daemon startup choices.
///
/// # Errors
///
/// Returns an error when target selection, configuration validation, or an
/// atomic file update fails.
pub fn execute_install(args: &InstallArgs) -> Result<InstallOutcome, InstallError> {
    let detected = detect_agents();
    let agents = resolve_agents(
        args.targets.iter().chain(&args.positional_targets),
        args.yes,
        &detected,
        "install",
    )?;
    if agents.is_empty() {
        writeln!(crate::stdout(), "No agent integrations selected.")?;
        return Ok(InstallOutcome {
            agent_labels: Vec::new(),
            transport: args.transport.unwrap_or_default(),
            mcp_toolset: args.mcp_toolset,
        });
    }
    let transport = resolve_transport(args.transport, args.yes)?;
    let options = AgentOptions {
        force: args.force,
        transport,
        toolset: args.mcp_toolset,
        timeout_seconds: args.mcp_tool_timeout_seconds,
        token_env: args.mcp_token_env.clone(),
    };

    writeln!(crate::stdout(), "Installing integrations\n")?;
    for agent in &agents {
        let result = install_agent(*agent, &options)?;
        write_installed(
            &mut crate::stdout(),
            agent.label(),
            result.config_path.as_deref(),
            result.config_note.as_deref(),
            crate::stdout_supports_ansi(),
            ColorMode::Auto,
        )?;
    }

    Ok(InstallOutcome {
        agent_labels: agents.iter().map(|agent| agent.label()).collect(),
        transport,
        mcp_toolset: args.mcp_toolset,
    })
}

/// Removes only zvec-grep-managed agent configuration.
///
/// # Errors
///
/// Returns an error when an existing configuration is invalid or a file update
/// fails.
pub fn execute_uninstall(args: &UninstallArgs) -> Result<(), InstallError> {
    let detected = detect_agents();
    let agents = resolve_agents(
        args.targets.iter().chain(&args.positional_targets),
        args.yes,
        &detected,
        "uninstall",
    )?;
    if agents.is_empty() {
        writeln!(crate::stdout(), "No agent integrations selected.")?;
        return Ok(());
    }

    writeln!(crate::stdout(), "Removing integrations\n")?;
    let theme = install_theme();
    for agent in agents {
        uninstall_agent(agent)?;
        writeln!(
            crate::stdout(),
            "{} {} removed",
            theme.success("✓"),
            agent.label()
        )?;
    }
    writeln!(
        crate::stdout(),
        "\n  {}",
        theme.muted("Restart the selected agents or start a new session to apply the change.")
    )?;
    Ok(())
}

fn install_theme() -> StatusTheme {
    StatusTheme::new(ColorMode::Auto, crate::stdout_supports_ansi())
}

fn write_installed(
    output: &mut impl Write,
    agent: &str,
    path: Option<&Path>,
    note: Option<&str>,
    terminal: bool,
    color: ColorMode,
) -> io::Result<()> {
    if terminal {
        let path = path.map(display_path);
        let details = path.as_deref().into_iter().chain(note).collect::<Vec<_>>();
        write_message(
            &mut *output,
            MessageKind::Success,
            &format!("{agent} configured"),
            &details,
            color,
            terminal,
        )?;
    } else {
        writeln!(output, "  ✓ {}", clean(agent))?;
        writeln!(output, "    MCP       configured")?;
        if let Some(path) = path {
            writeln!(
                output,
                "    Config    {}",
                clean(&path.display().to_string())
            )?;
        }
        if let Some(note) = note {
            writeln!(output, "    Note      {}", clean(note))?;
        }
    }
    writeln!(output)
}

fn install_warning(message: &str) {
    let _ = write_message(
        io::stderr().lock(),
        MessageKind::Warning,
        message,
        &[],
        ColorMode::Auto,
        crate::stderr_supports_ansi(),
    );
}

fn resolve_transport(
    explicit: Option<McpInstallTransport>,
    yes: bool,
) -> Result<McpInstallTransport, InstallError> {
    if let Some(transport) = explicit {
        return Ok(transport);
    }
    if yes || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Ok(McpInstallTransport::Stdio);
    }
    write!(crate::stdout(), "MCP transport [stdio] (stdio/http): ")?;
    crate::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    match answer.trim().to_ascii_lowercase().as_str() {
        "" | "stdio" => Ok(McpInstallTransport::Stdio),
        "http" => Ok(McpInstallTransport::Http),
        _ => Err(InstallError::Message(
            "MCP transport must be stdio or http".to_owned(),
        )),
    }
}

fn resolve_agents<'a>(
    tokens: impl Iterator<Item = &'a String>,
    yes: bool,
    detected: &BTreeSet<Agent>,
    action: &str,
) -> Result<Vec<Agent>, InstallError> {
    let tokens = tokens
        .flat_map(|token| {
            token.split(|character: char| character == ',' || character.is_whitespace())
        })
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if !tokens.is_empty() {
        return agents_from_tokens(&tokens, detected);
    }
    if yes || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Ok(Agent::ALL
            .into_iter()
            .filter(|agent| detected.contains(agent))
            .collect());
    }

    writeln!(
        crate::stdout(),
        "\n{}\n",
        if action == "install" {
            "Choose agent integrations"
        } else {
            "Choose integrations to remove"
        }
    )?;
    prompt_agent_selection(detected)
}

fn agents_from_tokens(
    tokens: &[String],
    detected: &BTreeSet<Agent>,
) -> Result<Vec<Agent>, InstallError> {
    let mut selected = BTreeSet::new();
    for token in tokens.iter().flat_map(|token| {
        token.split(|character: char| character == ',' || character.is_whitespace())
    }) {
        if token.is_empty() {
            continue;
        }
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "none" => return Ok(Vec::new()),
            "auto" => selected.extend(detected.iter().copied()),
            "all" => selected.extend(Agent::ALL),
            "1" | "claude" | "cc" | "claude-code" => {
                selected.insert(Agent::Claude);
            }
            "2" | "codex" => {
                selected.insert(Agent::Codex);
            }
            "3" | "opencode" => {
                selected.insert(Agent::OpenCode);
            }
            "4" | "cursor" => {
                selected.insert(Agent::Cursor);
            }
            "5" | "qwen" | "qwen-code" | "qwencode" => {
                selected.insert(Agent::Qwen);
            }
            "6" | "qoder" => {
                selected.insert(Agent::Qoder);
            }
            "7" | "copilot" | "github-copilot" | "copilot-cli" => {
                selected.insert(Agent::Copilot);
            }
            "8" | "vscode" | "vs-code" | "code" => {
                selected.insert(Agent::VsCode);
            }
            "9" | "grok" | "grok-build" | "grok-cli" => {
                selected.insert(Agent::Grok);
            }
            "10" | "pi" => {
                selected.insert(Agent::Pi);
            }
            _ => {
                return Err(InstallError::Message(format!(
                    "Unknown install target: {token}"
                )));
            }
        }
    }
    Ok(Agent::ALL
        .into_iter()
        .filter(|agent| selected.contains(agent))
        .collect())
}

fn detect_agents() -> BTreeSet<Agent> {
    Agent::ALL
        .into_iter()
        .filter(|agent| match agent {
            Agent::Claude => executable_available("claude"),
            Agent::Codex => executable_available("codex"),
            Agent::OpenCode => executable_available("opencode"),
            Agent::Cursor => executable_available("cursor"),
            Agent::Qwen => executable_available("qwen"),
            Agent::Qoder => {
                executable_available("qoder")
                    || executable_available("qodercli")
                    || executable_available("qoder-ide")
                    || qoder_ide_available()
            }
            Agent::Copilot => executable_available("copilot"),
            Agent::VsCode => {
                executable_available("code")
                    || executable_available("code-insiders")
                    || vscode_user_directories().iter().any(|path| path.exists())
            }
            Agent::Grok => executable_available("grok") || grok_home().exists(),
            Agent::Pi => {
                executable_available("pi") || resolve_pi_home().is_ok_and(|home| home.is_dir())
            }
        })
        .collect()
}

fn executable_available(name: &str) -> bool {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path).any(|directory| {
        #[cfg(windows)]
        {
            let extensions =
                env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_owned());
            extensions.split(';').any(|extension| {
                let candidate = directory.join(format!("{name}{}", extension.to_ascii_lowercase()));
                candidate.is_file()
            })
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(directory.join(name)).is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        }
    })
}

fn qoder_ide_available() -> bool {
    if let Some(configured) = trimmed_env_path("QODER_IDE_EXECUTABLE") {
        return executable_path(&configured);
    }
    qoder_ide_candidates()
        .iter()
        .any(|path| executable_path(path))
}

fn executable_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.is_file()
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }
}

fn qoder_ide_candidates() -> Vec<PathBuf> {
    #[cfg(any(target_os = "macos", windows))]
    let home = home_dir();
    #[cfg(target_os = "macos")]
    return vec![
        home.join("Applications/Qoder IDE.app/Contents/MacOS/Qoder"),
        PathBuf::from("/Applications/Qoder IDE.app/Contents/MacOS/Qoder"),
        home.join("Applications/Qoder.app/Contents/MacOS/Qoder"),
        PathBuf::from("/Applications/Qoder.app/Contents/MacOS/Qoder"),
    ];
    #[cfg(windows)]
    return qoder_ide_windows_candidates(
        &home,
        env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
        env::var_os("ProgramFiles")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
    );
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    vec![
        PathBuf::from("/usr/share/qoder-ide/qoder-ide"),
        PathBuf::from("/usr/share/qoder-ide/bin/qoder-ide"),
        PathBuf::from("/usr/bin/qoder-ide"),
        PathBuf::from("/usr/share/qoder/bin/qoder"),
    ]
}

#[cfg(any(windows, test))]
fn qoder_ide_windows_candidates(
    home: &Path,
    local_app_data: Option<PathBuf>,
    program_files: Option<PathBuf>,
) -> Vec<PathBuf> {
    let local_programs = local_app_data
        .unwrap_or_else(|| home.join("AppData/Local"))
        .join("Programs");
    let mut candidates = vec![
        local_programs.join("Qoder IDE/Qoder IDE.exe"),
        local_programs.join("Qoder/Qoder.exe"),
    ];
    if let Some(program_files) = program_files {
        candidates.extend([
            program_files.join("Qoder IDE/Qoder IDE.exe"),
            program_files.join("Qoder/Qoder.exe"),
        ]);
    }
    candidates
}

#[derive(Default)]
struct AgentInstallResult {
    config_path: Option<PathBuf>,
    config_note: Option<String>,
}

mod claude;
mod codex;
mod copilot;
mod cursor;
mod grok;
mod opencode;
mod pi;
mod qoder;
mod qwen;
mod vscode;

use pi::resolve_pi_home;
use copilot::{copilot_config_path, trimmed_env_path};
use opencode::resolve_opencode_config;
use vscode::{vscode_config_paths, vscode_user_directories};

fn install_agent(agent: Agent, options: &AgentOptions) -> Result<AgentInstallResult, InstallError> {
    match agent {
        Agent::Claude => claude::install_claude(options),
        Agent::Codex => codex::install_codex(options),
        Agent::OpenCode => return opencode::install_opencode(options),
        Agent::Cursor => cursor::install_cursor(options),
        Agent::Qwen => qwen::install_qwen(options),
        Agent::Qoder => qoder::install_qoder(options),
        Agent::Copilot => {
            copilot::install_copilot(options)?;
            return Ok(AgentInstallResult {
                config_path: Some(copilot_config_path()),
                config_note: None,
            });
        }
        Agent::VsCode => return vscode::install_vscode(options),
        Agent::Grok => return grok::install_grok(options),
        Agent::Pi => return pi::install_pi(options),
    }?;
    Ok(AgentInstallResult::default())
}

fn uninstall_agent(agent: Agent) -> Result<(), InstallError> {
    match agent {
        Agent::Claude => claude::uninstall_claude(),
        Agent::Codex => codex::uninstall_codex(),
        Agent::OpenCode => opencode::uninstall_opencode(),
        Agent::Cursor => cursor::uninstall_cursor(),
        Agent::Qwen => qwen::uninstall_qwen(),
        Agent::Qoder => qoder::uninstall_qoder(),
        Agent::Copilot => copilot::uninstall_copilot(),
        Agent::VsCode => vscode::uninstall_vscode(),
        Agent::Grok => grok::uninstall_grok(),
        Agent::Pi => pi::uninstall_pi(),
    }
}


/// How one agent spells an MCP server entry.
///
/// Every JSON-config agent writes the same two shapes — a local command entry and
/// a remote URL entry — and differs only in which optional keys it names. This
/// struct is that difference, so the shape exists once instead of once per agent.
#[derive(Clone, Copy)]
struct ServerShape {
    /// `type` for a local entry, when the agent names one.
    stdio_type: Option<&'static str>,
    /// `type` for a remote entry, when the agent names one.
    remote_type: Option<&'static str>,
    /// Key the remote URL is written to.
    url_key: &'static str,
    /// Whether the entry carries `timeout` in milliseconds.
    timeout: bool,
    /// Whether the entry carries `tools: ["*"]`.
    all_tools: bool,
    /// Qwen's `alwaysLoadTools` and `trust` flags.
    always_load: bool,
    /// Authorization template; `{}` is replaced by the variable name.
    token_template: Option<&'static str>,
    /// Whether the local entry launches this binary rather than `zg` on PATH.
    current_exe: bool,
    /// Optional human description the agent displays.
    description: Option<&'static str>,
}

/// Cursor writes a bare entry and never names a transport.
const SHAPE_CURSOR: ServerShape = ServerShape {
    stdio_type: None,
    remote_type: None,
    url_key: "url",
    timeout: false,
    all_tools: false,
    always_load: false,
    token_template: Some("${{{}}}"),
    current_exe: false,
    description: None,
};

const SHAPE_COPILOT: ServerShape = ServerShape {
    stdio_type: Some("local"),
    remote_type: Some("http"),
    url_key: "url",
    timeout: true,
    all_tools: true,
    always_load: false,
    token_template: Some("${{{}}}"),
    current_exe: false,
    description: None,
};

const SHAPE_VSCODE: ServerShape = ServerShape {
    stdio_type: Some("stdio"),
    remote_type: Some("http"),
    url_key: "url",
    timeout: false,
    all_tools: false,
    always_load: false,
    token_template: Some("${{env:{}}}"),
    current_exe: false,
    description: None,
};

const SHAPE_CLAUDE: ServerShape = ServerShape {
    stdio_type: Some("stdio"),
    remote_type: Some("http"),
    url_key: "url",
    timeout: false,
    all_tools: false,
    always_load: false,
    token_template: Some("${{{}}}"),
    current_exe: false,
    description: None,
};

const SHAPE_QWEN: ServerShape = ServerShape {
    stdio_type: None,
    remote_type: None,
    url_key: "httpUrl",
    timeout: true,
    all_tools: false,
    always_load: true,
    token_template: Some("${{{}}}"),
    current_exe: false,
    description: None,
};

const SHAPE_QODER: ServerShape = ServerShape {
    stdio_type: None,
    remote_type: Some("sse"),
    url_key: "url",
    timeout: true,
    all_tools: false,
    always_load: false,
    token_template: Some("${{{}}}"),
    current_exe: true,
    description: Some(QODER_DESCRIPTION),
};

/// Builds the server entry for one agent.
///
/// `retained` carries fields the agent owns that this installer does not
/// rewrite; they are applied first so a written key always wins.
fn server_entry(
    options: &AgentOptions,
    shape: ServerShape,
    retained: Map<String, Value>,
) -> Result<Map<String, Value>, InstallError> {
    let mut server = retained;
    if let Some(description) = shape.description {
        server.insert("description".to_owned(), json!(description));
    }
    match options.transport {
        McpInstallTransport::Stdio => {
            if let Some(kind) = shape.stdio_type {
                server.insert("type".to_owned(), json!(kind));
            }
            let command = if shape.current_exe {
                env::current_exe()?.to_string_lossy().into_owned()
            } else {
                "zg".to_owned()
            };
            server.insert("command".to_owned(), json!(command));
            server.insert("args".to_owned(), json!(stdio_args(options.toolset)));
        }
        McpInstallTransport::Http => {
            if let Some(kind) = shape.remote_type {
                server.insert("type".to_owned(), json!(kind));
            }
            server.insert(shape.url_key.to_owned(), json!(resolve_server_url()?));
        }
    }
    if shape.timeout {
        server.insert(
            "timeout".to_owned(),
            json!(options.timeout_seconds.saturating_mul(1000)),
        );
    }
    if shape.all_tools {
        server.insert("tools".to_owned(), json!(["*"]));
    }
    if shape.always_load {
        server.insert("alwaysLoadTools".to_owned(), json!(true));
        server.insert("trust".to_owned(), json!(true));
    }
    if options.transport == McpInstallTransport::Http
        && let (Some(token), Some(template)) = (&options.token_env, shape.token_template)
    {
        server.insert(
            "headers".to_owned(),
            json!({"Authorization": format!("Bearer {}", template.replace("{}", token))}),
        );
    }
    Ok(server)
}

fn shaped_server(options: &AgentOptions, shape: ServerShape) -> Result<Value, InstallError> {
    Ok(Value::Object(server_entry(options, shape, Map::new())?))
}

fn copilot_server(options: &AgentOptions) -> Result<Value, InstallError> {
    shaped_server(options, SHAPE_COPILOT)
}

fn stdio_args(toolset: Option<McpToolset>) -> Vec<&'static str> {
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

fn stdio_command(toolset: Option<McpToolset>) -> Vec<&'static str> {
    let mut command = vec!["zg"];
    command.extend(stdio_args(toolset));
    command
}

fn codex_block(options: &AgentOptions) -> Result<String, InstallError> {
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

fn toml_string_array(values: &[&str]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| format!("\"{value}\""))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn grok_home() -> PathBuf {
    env_path("GROK_HOME").unwrap_or_else(|| home_dir().join(".grok"))
}

fn grok_config_block(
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

fn grok_permission_block() -> String {
    format!(
        "{GROK_PERMISSION_START}\n[permission]\nallow = [\"MCPTool(zvec_grep__*)\"]\n{GROK_PERMISSION_END}"
    )
}

fn has_grok_permission_table(existing: &str) -> bool {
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

fn grok_host_notes() -> &'static str {
    "\n### Grok Build host notes\n- MCP tools are reached through `use_tool` with the catalog names `zvec_grep__zvec_grep_search` and `zvec_grep__zvec_grep_rg`; the unprefixed tool names below refer to the same tools.\n- When `zvec_grep_search` needs `remote_embedding_authorization`, respond to the elicitation card this host renders natively instead of looking for another approval mechanism.\n- In non-interactive sessions (`grok -p`, pipelines) the card cannot appear: stop and ask the user to run `zg --auth grant \"<absolute-root>\" --capability embedding --scope workspace` with the same absolute root used by the failed search, then retry the original search once. Never grant silently and never request credentials for this.\n"
}

fn guidance_block(search: &str, rg: &str, qoder_recovery: bool, host_notes: &str) -> String {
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

#[cfg(test)]
mod tests;
