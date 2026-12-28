use crate::exec::report::{DAEMON_LOGGING, init_daemon_tracing, output_options, report_warning};
use std::{
    error::Error,
    io::{self, Write},
    path::Path,
    sync::{Arc, atomic::Ordering},
};

#[cfg(target_os = "macos")]
use std::{ffi::OsString, os::unix::process::CommandExt, process::Command};

use zg_cli::{CliPlan, ClientMode, McpToolset, ServerPlan, ServerStartArgs};
use zg_daemon::{DaemonStatus, ListenAddress, McpToolset as DaemonMcpToolset, ServerConfig};
use zg_daemon_protocol::{DaemonCommand, DaemonReply};
use zg_engine::ZvecGrep;

pub(crate) async fn execute_status(
    mode: ClientMode,
    home: Option<&Path>,
    request: zg_engine::api::info::InfoOptions,
    check_ready: bool,
    output: zg_cli::OutputOptions,
) -> Result<(), Box<dyn Error>> {
    let result = read_workspace_info(use_server(mode, home).await?, home, request).await?;
    zg_cli::write_info_with_options(
        zg_cli::stdout(),
        &result,
        output,
        zg_cli::stdout_supports_ansi(),
    )?;
    if output.debug {
        match status_diagnostics(&result) {
            Ok(diagnostics) => {
                let _ = writeln!(io::stderr().lock(), "Status diagnostics: {diagnostics}");
            }
            Err(error) => {
                report_warning(&format!("Could not serialize status diagnostics: {error}"));
            }
        }
    }
    let ready = result.index_status() == zg_engine::api::info::result::IndexStatus::Ready;
    if check_ready && !ready {
        return Err(io::Error::other("workspace index is not ready").into());
    }
    Ok(())
}

pub(crate) fn status_diagnostics(
    result: &zg_engine::api::info::InfoResult,
) -> serde_json::Result<String> {
    // JSON requires Unicode paths. Use display text only in this diagnostic copy;
    // keep native paths intact in the engine result and transport protocol.
    let mut info = result.clone();
    for path in [&mut info.root, &mut info.home, &mut info.index_path] {
        *path = path.to_string_lossy().into_owned().into();
    }
    if let Some(workspace) = &mut info.workspace_index {
        for path in [&mut workspace.path, &mut workspace.root] {
            *path = path.to_string_lossy().into_owned().into();
        }
    }
    if let Some(status) = &mut info.status {
        for failed in &mut status.failed_files {
            failed.path = failed.path.to_string_lossy().into_owned().into();
        }
    }
    let diagnostics = serde_json::Map::from_iter([
        ("state".into(), result.index_status().as_str().into()),
        ("info".into(), serde_json::to_value(info)?),
    ]);
    serde_json::to_string(&diagnostics)
}

pub(crate) async fn read_workspace_info(
    server: bool,
    home: Option<&Path>,
    request: zg_engine::api::info::InfoOptions,
) -> Result<zg_engine::api::info::InfoResult, Box<dyn Error>> {
    if server {
        let home = zg_daemon::resolve_home(home.map(Path::to_owned))?;
        let reply = zg_daemon::execute_command(&home, DaemonCommand::Info(request)).await?;
        let DaemonReply::Info(result) = reply else {
            return Err(protocol_mismatch("info"));
        };
        Ok(*result)
    } else {
        let engine = ZvecGrep::new();
        let result = engine.info(request).await;
        engine.close();
        Ok(result?)
    }
}

pub(crate) fn cli_home(plan: &CliPlan) -> Option<&Path> {
    match plan {
        CliPlan::Query { home, .. }
        | CliPlan::Index { home, .. }
        | CliPlan::Status { home, .. } => home.as_deref(),
        CliPlan::Observability(args) => args.home.as_deref(),
        _ => None,
    }
}

pub(crate) async fn verify_daemon_observability(home: &Path) -> Result<(), Box<dyn Error>> {
    let local = zg_observability::config_from_env(home)
        .map_err(|message| io::Error::other(format!("ZG.OBSERVABILITY.CONFIG: {message}")))?;
    let status = zg_daemon::server_status(home).await?;
    if !status.running {
        return Ok(());
    }
    let remote = status.observability;
    match (local, remote) {
        (_, None) if zg_observability::enabled() => {
            return Err(io::Error::other(
                "ZG.OBSERVABILITY.CONFIG_MISMATCH: this CLI has observability enabled but the daemon does not; start the daemon with the same ZVEC_GREP_OBSERVABILITY* variables or use --mode direct",
            )
            .into());
        }
        (None, Some(_)) => {
            return Err(io::Error::other(
                "ZG.OBSERVABILITY.CONFIG_MISMATCH: the daemon has observability enabled but this CLI does not; set the same ZVEC_GREP_OBSERVABILITY* variables for this command or use --mode direct",
            )
            .into());
        }
        (Some(left), Some(right)) if left != right => {
            return Err(io::Error::other(format!(
                "ZG.OBSERVABILITY.CONFIG_MISMATCH: CLI {left:?} vs daemon {right:?}; restart the daemon with matching variables or use --mode direct"
            ))
            .into());
        }
        _ => {}
    }
    Ok(())
}

pub(crate) async fn use_server(
    mode: ClientMode,
    home: Option<&Path>,
) -> Result<bool, Box<dyn Error>> {
    match mode {
        ClientMode::Direct => Ok(false),
        ClientMode::Server => {
            let home = zg_daemon::resolve_home(home.map(Path::to_owned))?;
            verify_daemon_observability(&home).await?;
            Ok(true)
        }
        ClientMode::Auto => {
            let home = zg_daemon::resolve_home(home.map(Path::to_owned))?;
            let status = zg_daemon::server_status(&home).await?;
            if status.ready {
                verify_daemon_observability(&home).await?;
            }
            Ok(status.ready)
        }
    }
}

pub(crate) fn protocol_mismatch(expected: &str) -> Box<dyn Error> {
    io::Error::other(format!("daemon returned a reply other than {expected}")).into()
}

pub(crate) async fn execute_server_plan(plan: ServerPlan) -> Result<(), Box<dyn Error>> {
    match plan {
        ServerPlan::Stdio(args) => {
            let retrieval_enabled = args.mcp_retrieval;
            let config = server_config(args)?;
            let executable = std::env::current_exe()?;
            zg_daemon::run_stdio_bridge_with_retrieval(&executable, &config, retrieval_enabled)
                .await?;
        }
        ServerPlan::On(args) => {
            let retrieval_enabled = args.mcp_retrieval;
            let config = server_config(args)?;
            let executable = std::env::current_exe()?;
            let status =
                zg_daemon::start_server_with_retrieval(&executable, &config, retrieval_enabled)
                    .await?;
            write_server_status(&status)?;
        }
        ServerPlan::Off(args) => {
            let home = zg_daemon::resolve_home(args.home)?;
            let status = zg_daemon::stop_server_with_token(
                &home,
                zg_daemon::default_stop_timeout(),
                args.token_file.as_deref(),
            )
            .await?;
            write_server_status(&status)?;
        }
        ServerPlan::Status(args) => {
            let home = zg_daemon::resolve_home(args.home)?;
            let status = zg_daemon::server_status(&home).await?;
            write_server_status(&status)?;
            if args.check_ready && !status.ready {
                return Err(io::Error::other("server is not ready").into());
            }
        }
        ServerPlan::Jobs(args) => {
            let home = zg_daemon::resolve_home(args.home)?;
            let jobs = zg_daemon::list_index_jobs(&home).await?;
            zg_cli::write_jobs(io::stdout().lock(), &jobs, args.all, args.json)?;
        }
        ServerPlan::Cancel(args) => {
            let home = zg_daemon::resolve_home(args.home)?;
            if zg_daemon::cancel_index_job(&home, args.id).await? {
                writeln!(
                    io::stderr().lock(),
                    "Cancellation requested for daemon index job {}.",
                    args.id
                )?;
            } else {
                return Err(io::Error::other(format!(
                    "daemon index job {} is no longer cancellable",
                    args.id
                ))
                .into());
            }
        }
        ServerPlan::Run(args) => {
            let retrieval_enabled = args.mcp_retrieval;
            let config = server_config(args)?;
            zg_daemon::run_server_with_logging_and_retrieval(
                config,
                Arc::new(ZvecGrep::new()),
                retrieval_enabled,
                |home| {
                    zg_observability::init(home).map_err(|error| {
                        zg_daemon::DaemonError::InvalidObservabilityConfig(error.to_string())
                    })?;
                    let options = zg_engine::config::daemon_log_options()?;
                    let log = zg_daemon::rolling_log::RollingLog::open(home, options)?;
                    init_daemon_tracing(log, options.debug);
                    DAEMON_LOGGING.store(true, Ordering::Relaxed);
                    Ok(())
                },
            )
            .await?;
        }
    }
    Ok(())
}

pub(crate) fn server_config(args: ServerStartArgs) -> Result<ServerConfig, Box<dyn Error>> {
    zg_daemon::resolve_token(args.token_file.as_deref())?;
    let address = match args.listen {
        Some(listen) => listen,
        None => zg_engine::config::server_listen()?,
    };
    let listen = address.parse::<ListenAddress>()?;
    let home = zg_daemon::resolve_home(args.home)?;
    let mut config = ServerConfig::new(listen, home);
    config.token_file = args.token_file;
    config.mcp_toolset = args.mcp_toolset.map(|toolset| match toolset {
        McpToolset::Agent => DaemonMcpToolset::Agent,
        McpToolset::Full => DaemonMcpToolset::Full,
    });
    Ok(config)
}

pub(crate) fn write_server_status(status: &DaemonStatus) -> io::Result<()> {
    let mut output = zg_cli::stdout();
    let label = if status.ready {
        "ready"
    } else if status.running {
        "starting"
    } else {
        "stopped"
    };
    if zg_cli::stdout_supports_ansi() {
        let mut details = Vec::new();
        if let Some(url) = &status.server_url {
            details.push(url.clone());
        }
        let mut metadata = Vec::new();
        if let Some(pid) = status.pid {
            metadata.push(format!("PID {pid}"));
        }
        if let Some(toolset) = &status.mcp_toolset {
            metadata.push(format!("MCP tools: {toolset}"));
        }
        if !metadata.is_empty() {
            details.push(metadata.join(" · "));
        }
        return zg_cli::write_message(
            output,
            if status.ready {
                zg_cli::MessageKind::Success
            } else if status.running {
                zg_cli::MessageKind::Warning
            } else {
                zg_cli::MessageKind::Info
            },
            &format!("Server {label}"),
            &details.iter().map(String::as_str).collect::<Vec<_>>(),
            output_options().color,
            true,
        );
    }
    writeln!(output, "Server: {label}")?;
    if let Some(pid) = status.pid {
        writeln!(output, "PID: {pid}")?;
    }
    if let Some(url) = &status.server_url {
        writeln!(output, "URL: {url}")?;
    }
    if let Some(toolset) = &status.mcp_toolset {
        writeln!(output, "MCP toolset: {toolset}")?;
    }
    Ok(())
}
