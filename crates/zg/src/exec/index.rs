use crate::exec::context::grant_authorization;
use crate::exec::report::animated_progress;
use crate::exec::server::{protocol_mismatch, read_workspace_info, use_server};
use std::{
    error::Error,
    future::Future,
    io::{self, IsTerminal, Write},
    path::Path,
    process::ExitCode,
};

#[cfg(target_os = "macos")]
use std::{ffi::OsString, os::unix::process::CommandExt, process::Command};

use zg_cli::{ClientMode, IndexOperation};
use zg_daemon_protocol::{DaemonCommand, DaemonReply};
use zg_engine::ZvecGrep;

pub(crate) async fn execute_index(
    mode: ClientMode,
    home: Option<&Path>,
    operation: IndexOperation,
    no_wait: bool,
    wait_timeout_ms: Option<u64>,
    output: zg_cli::OutputOptions,
) -> Result<ExitCode, Box<dyn Error>> {
    let root = match &operation {
        IndexOperation::Build(request) => request.root.clone(),
        IndexOperation::Drop(request) => request.root.clone(),
    }
    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "index root is required"))?;
    let server = use_server(mode, home).await?;
    match operation {
        IndexOperation::Build(mut request) => {
            authorize_index(&mut request, server, home).await?;
            if let Some(trace_id) = zg_observability::current_ids().trace_id {
                request.trace_id = Some(trace_id);
            }
            if no_wait || wait_timeout_ms.is_some() {
                if !server {
                    return Err(io::Error::other(
                        "--no-wait and --wait-timeout-ms require a ready daemon; use --daemon",
                    )
                    .into());
                }
                let home = zg_daemon::resolve_home(home.map(Path::to_owned))?;
                let job = zg_daemon::submit_index_job(&home, *request).await?;
                if no_wait {
                    writeln!(
                        io::stdout().lock(),
                        "Submitted daemon index job {} ({:?}) for {}",
                        job.id,
                        job.state,
                        job.root.display()
                    )?;
                    return Ok(ExitCode::SUCCESS);
                }
                let timeout =
                    std::time::Duration::from_millis(wait_timeout_ms.expect("timeout option"));
                match tokio::time::timeout(timeout, zg_daemon::wait_index_job(&home, job.id)).await
                {
                    Ok(result) => {
                        return write_completed_index(
                            result?,
                            server,
                            Some(home.as_path()),
                            &root,
                            output,
                        )
                        .await;
                    }
                    Err(_) => {
                        return Err(io::Error::other(format!(
                            "timed out waiting for daemon index job {}; it continues. Inspect it with `zg --server jobs` or cancel it with `zg --server cancel {}",
                            job.id,
                            job.id
                        )).into());
                    }
                }
            }
            let progress = zg_cli::IndexProgressDisplay::new(
                io::stderr(),
                animated_progress(output),
                output.color,
            );
            let reporter = progress.reporter();
            let server_request = (*request).clone();
            let direct_request = *request;
            let server_home = home.map(Path::to_owned);
            let server_reporter = reporter.clone();
            let server_operation = async move {
                let home = zg_daemon::resolve_home(server_home)?;
                Ok::<_, Box<dyn Error>>(
                    zg_daemon::index_with_progress(&home, server_request, &server_reporter).await?,
                )
            };
            let direct_operation = Box::pin(async move {
                let engine = ZvecGrep::new();
                let mut request = direct_request;
                request.on_progress = Some(reporter.prioritize_model_progress());
                let result = engine.index(request).await;
                engine.close();
                Ok::<_, Box<dyn Error>>(result?)
            });
            let result =
                run_selected_index_route(server, server_operation, direct_operation).await?;
            progress.finish();
            return write_completed_index(result, server, home, &root, output).await;
        }
        IndexOperation::Drop(request) => {
            execute_index_drop(request, server, home, &root, output).await?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) async fn execute_index_drop(
    request: zg_engine::api::info::InfoOptions,
    server: bool,
    home: Option<&Path>,
    root: &Path,
    output: zg_cli::OutputOptions,
) -> Result<(), Box<dyn Error>> {
    let removed = if server {
        let home = zg_daemon::resolve_home(home.map(Path::to_owned))?;
        let reply = zg_daemon::execute_command(&home, DaemonCommand::DropIndex(request)).await?;
        let DaemonReply::DropIndex(removed) = reply else {
            return Err(protocol_mismatch("drop_index"));
        };
        removed
    } else {
        let engine = ZvecGrep::new();
        let removed = engine.drop_index(request).await?;
        engine.close();
        removed
    };
    zg_cli::write_index_drop_with_options(
        zg_cli::stdout(),
        root,
        removed,
        output.color,
        zg_cli::stdout_supports_ansi(),
    )?;
    Ok(())
}

pub(crate) async fn run_selected_index_route<T, E, Server, Direct>(
    use_daemon: bool,
    server: Server,
    direct: Direct,
) -> Result<T, E>
where
    Server: Future<Output = Result<T, E>>,
    Direct: Future<Output = Result<T, E>>,
{
    if use_daemon {
        server.await
    } else {
        direct.await
    }
}

pub(crate) fn record_index_event(result: &zg_engine::api::index::IndexResult, root: &Path) {
    if !zg_observability::enabled() {
        return;
    }
    let fields = serde_json::json!({
        "trace_id": zg_observability::current_ids().trace_id,
        "root_id": zg_observability::source_identity(root),
        "files_scanned": result.files_scanned,
        "files_indexed": result.files_added,
        "files_failed": result.files_failed,
        "files_added": result.files_added,
        "files_modified": result.files_modified,
        "files_deleted": result.files_deleted,
        "entities": result.entities_created,
        "duration_micros": result.duration_micros,
        "resource": zg_observability::resource_sample(),
    });
    zg_observability::emit("runtime", "runtime.index_request", fields);
}

pub(crate) async fn write_completed_index(
    result: zg_engine::api::index::IndexResult,
    server: bool,
    home: Option<&Path>,
    root: &Path,
    output: zg_cli::OutputOptions,
) -> Result<ExitCode, Box<dyn Error>> {
    record_index_event(&result, root);
    let info = read_workspace_info(
        server,
        home,
        zg_engine::api::info::InfoOptions {
            root: Some(root.to_owned()),
            include_status: false,
        },
    )
    .await?;
    zg_cli::write_index_with_options(
        zg_cli::stdout(),
        &info.root,
        &result,
        info.workspace_index.as_ref().map(|index| &index.scan),
        output,
        zg_cli::stdout_supports_ansi(),
    )?;
    if output.debug {
        eprintln!("Index diagnostics: {}", serde_json::to_string(&result)?);
    }
    if result.files_failed > 0 {
        if zg_cli::stdout_supports_ansi() && !output.debug {
            return Ok(ExitCode::FAILURE);
        }
        return Err(io::Error::other(format!(
            "indexing completed with {} failed {}; workspace index is not ready",
            result.files_failed,
            if result.files_failed == 1 {
                "file"
            } else {
                "files"
            }
        ))
        .into());
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) async fn authorize_index(
    request: &mut zg_engine::api::index::IndexOptions,
    server: bool,
    home: Option<&Path>,
) -> Result<(), Box<dyn Error>> {
    if request.allow_remote || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Ok(());
    }
    let server_home = if server {
        Some(zg_daemon::resolve_home(home.map(Path::to_owned))?)
    } else {
        None
    };
    let targets = index_authorization_targets(request, server_home.as_deref()).await?;
    if targets.is_empty() {
        return Ok(());
    }
    let mut decisions = Vec::new();
    for target in &targets {
        let decision =
            zg_cli::prompt_index_authorization(target, io::stdin().lock(), io::stderr().lock())?;
        if decision == zg_cli::AuthorizationDecision::Cancel {
            return Err(io::Error::other(
                "Remote Embedding authorization was declined. No remote data was sent.",
            )
            .into());
        }
        decisions.push(decision);
    }
    if index_authorization_targets(request, server_home.as_deref()).await? != targets {
        return Err(io::Error::other("Workspace authorization scope changed while awaiting consent; retry to review all destinations").into());
    }
    for (target, decision) in targets.iter().zip(decisions) {
        match decision {
            zg_cli::AuthorizationDecision::Once => request.authorized_remote.push(target.clone()),
            zg_cli::AuthorizationDecision::Workspace => {
                grant_authorization(target, server_home.as_deref()).await?;
            }
            zg_cli::AuthorizationDecision::Cancel => unreachable!(),
        }
    }
    request.root = Some(targets[0].root.clone());
    Ok(())
}

pub(crate) async fn index_authorization_targets(
    request: &zg_engine::api::index::IndexOptions,
    server_home: Option<&Path>,
) -> Result<Vec<zg_engine::authorization::IndexAuthorization>, Box<dyn Error>> {
    if let Some(home) = server_home {
        let reply =
            zg_daemon::execute_command(home, DaemonCommand::IndexAuthorization(request.clone()))
                .await?;
        let DaemonReply::IndexAuthorization(targets) = reply else {
            return Err(protocol_mismatch("index_authorization"));
        };
        Ok(targets)
    } else {
        Ok(zg_engine::authorization::index_authorizations(request)?)
    }
}
