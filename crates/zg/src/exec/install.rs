use crate::exec::server::write_server_status;
use std::{
    error::Error,
    io::{self, Write},
};

#[cfg(target_os = "macos")]
use std::{ffi::OsString, os::unix::process::CommandExt, process::Command};

use zg_cli::{InstallOutcome, McpInstallTransport, McpToolset};
use zg_daemon::{DaemonStatus, ListenAddress, McpToolset as DaemonMcpToolset, ServerConfig};

pub(crate) async fn execute_install_plan(args: &zg_cli::InstallArgs) -> Result<(), Box<dyn Error>> {
    let outcome = zg_cli::execute_install(args)?;
    if outcome.agent_labels.is_empty() {
        return Ok(());
    }

    let status = if std::env::var("ZVEC_GREP_INSTALL_SKIP_SERVER").as_deref() == Ok("1") {
        None
    } else {
        Some(start_installed_server(&outcome).await?)
    };
    if zg_cli::stdout_supports_ansi() {
        if let Some(status) = &status {
            write_server_status(status)?;
        } else {
            zg_cli::write_message(
                zg_cli::stdout(),
                zg_cli::MessageKind::Info,
                "Server stopped",
                &["Run: zg --server on"],
                zg_cli::ColorMode::Auto,
                true,
            )?;
        }
        let agents = format!("Agents: {}", outcome.agent_labels.join(", "));
        let mut details = vec![agents.as_str()];
        if outcome.transport == McpInstallTransport::Stdio {
            details.push("stdio · reconnecting starts the server automatically");
        }
        details.push("Remote data access requires authorization on first use");
        details.push("Restart the selected agents or start a new session to load the integration");
        zg_cli::write_message(
            zg_cli::stdout(),
            zg_cli::MessageKind::Success,
            "Integration installed",
            &details,
            zg_cli::ColorMode::Auto,
            true,
        )?;
        return Ok(());
    }
    if let Some(status) = &status {
        if status.ready {
            writeln!(zg_cli::stdout(), "  ✓ Server")?;
            writeln!(
                zg_cli::stdout(),
                "    ready at {}",
                status
                    .server_url
                    .as_deref()
                    .unwrap_or("http://127.0.0.1:7999/mcp")
            )?;
        } else {
            writeln!(zg_cli::stdout(), "  ○ Server")?;
            writeln!(zg_cli::stdout(), "    not started; run `zg --server on`")?;
        }
    } else {
        writeln!(zg_cli::stdout(), "  ○ Server")?;
        writeln!(zg_cli::stdout(), "    not started; run `zg --server on`")?;
    }
    if outcome.transport == McpInstallTransport::Stdio {
        writeln!(zg_cli::stdout(), "  ✓ Connection")?;
        writeln!(
            zg_cli::stdout(),
            "    stdio; reconnects start the server automatically"
        )?;
    }
    writeln!(zg_cli::stdout(), "\nzvec-grep is ready\n")?;
    writeln!(
        zg_cli::stdout(),
        "  Agents       {}",
        outcome.agent_labels.join(", ")
    )?;
    writeln!(
        zg_cli::stdout(),
        "  Remote data  Authorization requested on first remote use"
    )?;
    writeln!(
        zg_cli::stdout(),
        "\nRestart the selected agents or start a new session to load the integration."
    )?;
    Ok(())
}

pub(crate) async fn start_installed_server(
    outcome: &InstallOutcome,
) -> Result<DaemonStatus, Box<dyn Error>> {
    let listen = zg_cli::resolve_server_listen()?.parse::<ListenAddress>()?;
    let home = zg_daemon::resolve_home(None)?;
    let mut config = ServerConfig::new(listen, home);
    config.mcp_toolset = match outcome.mcp_toolset {
        Some(McpToolset::Agent) => Some(DaemonMcpToolset::Agent),
        Some(McpToolset::Full) => Some(DaemonMcpToolset::Full),
        None => std::env::var_os("ZVEC_GREP_MCP_TOOLSET")
            .map(|environment| match environment.to_string_lossy().as_ref() {
                "agent" => Ok(DaemonMcpToolset::Agent),
                "full" => Ok(DaemonMcpToolset::Full),
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "ZVEC_GREP_MCP_TOOLSET must be agent or full",
                )),
            })
            .transpose()?,
    };
    let executable = std::env::current_exe()?;
    Ok(zg_daemon::start_server(&executable, &config).await?)
}
