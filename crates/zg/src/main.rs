use std::{
    error::Error,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::Ordering,
};

#[cfg(target_os = "macos")]
use std::{ffi::OsString, os::unix::process::CommandExt, process::Command};

use tokio::runtime::Builder;
use zg_cli::{Cli, CliPlan, ServerPlan};
use zg_engine::EngineError;

use crate::exec::server::{cli_home, execute_server_plan};
use crate::exec::{DAEMON_LOGGING, OUTPUT_OPTIONS};
use crate::exec::{
    engine_error_report, execute_agent_retrieval, execute_config, execute_files, execute_index,
    execute_install_plan, execute_request, execute_status, init_tracing, is_engine_error,
    output_options, report_error, report_warning,
};

mod exec;

mod build_info {
    include!(concat!(env!("OUT_DIR"), "/build_info.rs"));
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) if is_engine_error(error.as_ref(), EngineError::CANCELLED) => {
            if zg_cli::stderr_supports_ansi() {
                let _ = zg_cli::write_message(
                    io::stderr().lock(),
                    zg_cli::MessageKind::Info,
                    "Cancelled",
                    &[],
                    output_options().color,
                    true,
                );
            }
            ExitCode::from(130)
        }
        Err(error) => {
            report_error(error.as_ref());
            if DAEMON_LOGGING.load(Ordering::Relaxed) {
                tracing::error!(%error, "daemon failed");
            }
            ExitCode::FAILURE
        }
    }
}

fn parse_cli() -> (Cli, Option<String>) {
    let arguments = std::env::args_os().collect::<Vec<_>>();
    let warning = zg_cli::compatibility_warning_for_args(&arguments[1..]);
    let diagnostic_color = zg_cli::diagnostic_color_for_args(&arguments[1..]);
    let cli = Cli::try_parse_from(arguments).unwrap_or_else(|error| {
        if let Some(warning) = &warning {
            let _ = zg_cli::write_warning(
                io::stderr().lock(),
                warning,
                diagnostic_color,
                zg_cli::stderr_supports_ansi(),
            );
        }
        zg_cli::exit_parse_error(&error, diagnostic_color);
    });
    (cli, warning)
}

#[allow(clippy::too_many_lines)]
fn run() -> Result<ExitCode, Box<dyn Error>> {
    let (cli, warning) = parse_cli();
    let _ = OUTPUT_OPTIONS.set(cli.output_options());
    // Validate configuration even for help/build-info paths: an invalid or
    // partial observability environment must never be silently ignored.
    let default_runtime_home = zg_daemon::resolve_home(None).unwrap_or_else(|_| PathBuf::from("."));
    let _ = zg_observability::config_from_env(&default_runtime_home)
        .map_err(|message| io::Error::other(format!("ZG.OBSERVABILITY.CONFIG: {message}")))?;
    let warn = || {
        if let Some(warning) = &warning {
            let _ = zg_cli::write_warning(
                io::stderr().lock(),
                warning,
                output_options().color,
                zg_cli::stderr_supports_ansi(),
            );
        }
    };
    let positional_warning = cli.positional_query_warning();
    let plan = cli
        .into_plan(std::env::current_dir()?)
        .inspect_err(|_| warn())?;
    let runtime_home = zg_daemon::resolve_home(cli_home(&plan).map(Path::to_owned))
        .unwrap_or_else(|_| PathBuf::from("."));
    zg_observability::init(&runtime_home)
        .map_err(|error| io::Error::other(format!("ZG.OBSERVABILITY.CONFIG: {error}")))?;
    match &plan {
        CliPlan::Help(topic) => {
            warn();
            zg_cli::print_help(topic.as_deref())?;
            return Ok(ExitCode::SUCCESS);
        }
        CliPlan::Version => {
            warn();
            writeln!(zg_cli::stdout(), "{}", env!("CARGO_PKG_VERSION"))?;
            return Ok(ExitCode::SUCCESS);
        }
        CliPlan::BuildInfo => {
            warn();
            writeln!(zg_cli::stdout(), "{}", build_info::BUILD_INFO)?;
            return Ok(ExitCode::SUCCESS);
        }
        CliPlan::Install(args) if args.upgrade_installed => {
            zg_cli::execute_upgrade_installed(args)?;
            return Ok(ExitCode::SUCCESS);
        }
        _ => {}
    }
    let lexical_only = matches!(&plan, CliPlan::Files { .. })
        || matches!(&plan, CliPlan::Query { request, .. } if request.rg);
    if !lexical_only {
        install_darwin_metal_residency_mitigation()?;
    }
    // Emit after a possible re-exec so macOS prints each warning only once.
    warn();
    if let Some(warning) = positional_warning {
        report_warning(&warning);
    }
    let error_presentation = match &plan {
        CliPlan::Query { output, .. }
        | CliPlan::Status { output, .. }
        | CliPlan::Index { output, .. } => Some(*output),
        _ => None,
    };
    if !matches!(plan, CliPlan::Server(ServerPlan::Run(_))) {
        init_tracing(
            error_presentation
                .as_ref()
                .is_some_and(|output| output.debug),
        );
    }

    // The grep walker owns its search threads; a Tokio worker pool would duplicate them.
    let runtime = if lexical_only {
        Builder::new_current_thread().enable_all().build()?
    } else {
        Builder::new_multi_thread().enable_all().build()?
    };

    let result = runtime.block_on(Box::pin(execute_plan(plan)));
    if let Err(error) = &result
        && let Some(output) = error_presentation
        && let Some(report) = engine_error_report(error.as_ref())
        && report.code == EngineError::INDEX_INCOMPATIBLE
    {
        zg_cli::write_index_incompatible_error(
            io::stderr().lock(),
            &report,
            output,
            zg_cli::stderr_supports_ansi(),
        )?;
        return Ok(ExitCode::FAILURE);
    }
    result
}

#[cfg(target_os = "macos")]
fn install_darwin_metal_residency_mitigation() -> io::Result<()> {
    if std::env::var_os("GGML_METAL_NO_RESIDENCY").is_some()
        || std::env::var_os("ZVEC_GREP_METAL_KEEP_RESIDENCY").as_deref()
            == Some(std::ffi::OsStr::new("1"))
    {
        return Ok(());
    }

    // Changing the process environment after Tokio starts is not thread-safe. Re-exec
    // before building the runtime so llama.cpp observes the same Metal default as main.
    let executable = std::env::current_exe()?;
    let arguments = std::env::args_os().skip(1).collect::<Vec<OsString>>();
    let error = Command::new(executable)
        .args(arguments)
        .env("GGML_METAL_NO_RESIDENCY", "1")
        .exec();
    Err(error)
}

#[cfg(not(target_os = "macos"))]
#[allow(clippy::unnecessary_wraps)]
fn install_darwin_metal_residency_mitigation() -> io::Result<()> {
    Ok(())
}

#[allow(clippy::too_many_lines)]
async fn execute_plan(plan: CliPlan) -> Result<ExitCode, Box<dyn Error>> {
    match plan {
        CliPlan::Files { request, null } => return Ok(execute_files(*request, null).await),
        CliPlan::Query {
            mode,
            home,
            request,
            path_lookup,
            output,
        } => {
            Box::pin(execute_request(
                mode,
                home.as_deref(),
                *request,
                path_lookup,
                output,
            ))
            .await
        }
        CliPlan::Index {
            mode,
            home,
            operation,
            no_wait,
            wait_timeout_ms,
            output,
        } => {
            return execute_index(
                mode,
                home.as_deref(),
                operation,
                no_wait,
                wait_timeout_ms,
                output,
            )
            .await;
        }
        CliPlan::Status {
            mode,
            home,
            request,
            check_ready,
            output,
        } => execute_status(mode, home.as_deref(), request, check_ready, output).await,
        CliPlan::Retrieve(request) => execute_agent_retrieval(*request).await,
        CliPlan::Observability(args) => {
            let home = args
                .home
                .or_else(|| std::env::var_os("ZVEC_GREP_OBSERVABILITY_HOME").map(PathBuf::from))
                .or_else(|| zg_daemon::resolve_home(None).ok())
                .ok_or_else(|| io::Error::other("cannot resolve observability home"))?;
            let home = if ["runtime", "retrieval", "investigation", "research"]
                .iter()
                .any(|stream| home.join(stream).is_dir())
            {
                home
            } else {
                home.join("observability")
            };
            zg_observability::maintain(&home)?;
            let summary = zg_observability::summary(&home)?;
            if args.json {
                writeln!(
                    zg_cli::stdout(),
                    "{}",
                    serde_json::to_string_pretty(&summary)?
                )?;
            } else {
                for (stream, value) in summary
                    .as_object()
                    .ok_or_else(|| io::Error::other("bad summary"))?
                {
                    writeln!(
                        zg_cli::stdout(),
                        "{stream}: {} events in {} files",
                        value
                            .get("events")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0),
                        value
                            .get("files")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0),
                    )?;
                }
            }
            Ok(())
        }
        CliPlan::Config(args) => execute_config(args),
        CliPlan::Auth(args) => {
            let root = args
                .root
                .as_deref()
                .ok_or_else(|| io::Error::other("auth root is required"))?;
            if matches!(args.action, zg_cli::AuthAction::Revoke) {
                let count = zg_engine::authorization::revoke_all(root)?;
                zg_cli::write_authorization_revoke_with_options(
                    zg_cli::stdout(),
                    count,
                    output_options().color,
                    zg_cli::stdout_supports_ansi(),
                )?;
                return Ok(ExitCode::SUCCESS);
            }
            if matches!(args.action, zg_cli::AuthAction::Grant { .. }) {
                zg_engine::authorization::grant(
                    root,
                    args.embedding.as_deref(),
                    args.endpoint.as_deref(),
                )?;
            }
            let status = zg_engine::authorization::status_snapshot(root)?;
            zg_cli::write_authorization_status(
                zg_cli::stdout(),
                &status,
                args.color.unwrap_or_default(),
                zg_cli::stdout_supports_ansi(),
            )?;
            Ok(())
        }
        CliPlan::Server(plan) => execute_server_plan(plan).await,
        CliPlan::Install(args) => execute_install_plan(&args).await,
        CliPlan::Uninstall(args) => zg_cli::execute_uninstall(&args).map_err(Into::into),
        CliPlan::Help(_) | CliPlan::Version | CliPlan::BuildInfo => Ok(()),
    }?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod index_routing_tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use crate::exec::index::run_selected_index_route;

    #[tokio::test]
    async fn daemon_submission_race_fails_closed_without_direct_retry() {
        let direct_called = Arc::new(AtomicBool::new(false));
        let direct_flag = Arc::clone(&direct_called);
        let result = run_selected_index_route(
            true,
            async { Err::<(), _>(std::io::Error::other("daemon disappeared after readiness")) },
            async move {
                direct_flag.store(true, Ordering::Release);
                Ok::<(), std::io::Error>(())
            },
        )
        .await;
        assert!(result.is_err());
        assert!(!direct_called.load(Ordering::Acquire));
    }
}

#[cfg(test)]
mod status_diagnostics_tests {
    use crate::exec::server::status_diagnostics;
    use zg_engine::api::info::result::{
        IndexCompatibility, IndexStats, InfoResult, InfoSource, WorkspaceIndexEmbedding,
        WorkspaceIndexInfo, WorkspaceIndexPolicy,
    };

    fn info() -> InfoResult {
        InfoResult {
            root: "/workspace".into(),
            indexed: true,
            compatibility: IndexCompatibility::Compatible { version: 1 },
            index_policy: WorkspaceIndexPolicy::Enabled,
            home: "/home".into(),
            index_path: "/workspace/.zvec-grep/index".into(),
            source: InfoSource::Index,
            workspace_index: Some(WorkspaceIndexInfo {
                path: "/workspace/.zvec-grep".into(),
                root: "/workspace".into(),
                scan: zg_engine::api::index::options::ScanRules::default(),
                policy: WorkspaceIndexPolicy::Enabled,
                embedding: Some(WorkspaceIndexEmbedding {
                    provider: "local".into(),
                    model: "potion-code-16m-v2".into(),
                    dimension: 128,
                    metric: "cosine".into(),
                }),
                fts: None,
                index_version: Some(1),
                created_epoch_ms: 1,
                updated_epoch_ms: 2,
            }),
            status: Some(IndexStats::default()),
            storage_error: None,
            suggestion: None,
        }
    }

    #[test]
    fn unicode_paths_preserve_the_diagnostic_schema() {
        let info = info();
        let actual: serde_json::Value =
            serde_json::from_str(&status_diagnostics(&info).expect("diagnostics")).expect("JSON");
        assert_eq!(
            actual,
            serde_json::json!({ "state": "ready", "info": &info })
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_paths_are_lossy_only_in_diagnostics() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};
        use zg_engine::api::info::result::FailedFile;

        let native = PathBuf::from(OsString::from_vec(b"/workspace-\xff".to_vec()));
        let mut info = info();
        info.root = native.clone();
        info.home = native.join("home");
        info.index_path = native.join("index");
        let workspace = info.workspace_index.as_mut().expect("workspace");
        workspace.path = native.join(".zvec-grep");
        workspace.root = native.clone();
        let status = info.status.as_mut().expect("status");
        status.files_failed = 1;
        status.failed_files.push(FailedFile {
            path: native.join("failed.rs"),
            reason: "test failure".into(),
        });
        let original = info.clone();
        let actual: serde_json::Value =
            serde_json::from_str(&status_diagnostics(&info).expect("diagnostics")).expect("JSON");
        assert_eq!(info, original, "diagnostics must not mutate native paths");
        assert_eq!(actual["state"], "failed");
        for (pointer, suffix) in [
            ("/info/root", ""),
            ("/info/home", "/home"),
            ("/info/index_path", "/index"),
            ("/info/workspace_index/path", "/.zvec-grep"),
            ("/info/workspace_index/root", ""),
            ("/info/status/failed_files/0/path", "/failed.rs"),
        ] {
            assert_eq!(
                actual.pointer(pointer).and_then(serde_json::Value::as_str),
                Some(format!("/workspace-\u{fffd}{suffix}").as_str()),
                "{pointer}"
            );
        }
    }
}

#[cfg(test)]
mod error_tests {
    use super::*;

    #[test]
    fn cancellation_is_recognized_in_direct_and_daemon_errors() {
        let error = EngineError::cancelled("Index creation cancelled");
        let report = error.report();
        let errors: [Box<dyn Error>; 3] = [
            Box::new(error),
            Box::new(zg_daemon::DaemonError::Engine(EngineError::from_report(
                report.clone(),
            ))),
            Box::new(zg_daemon::DaemonError::Remote {
                report: Box::new(report),
                retryable: false,
            }),
        ];
        for error in errors {
            assert!(is_engine_error(error.as_ref(), EngineError::CANCELLED));
            assert!(!is_engine_error(error.as_ref(), EngineError::NOT_FOUND));
        }
    }

    #[test]
    fn failures_are_not_treated_as_cancellation() {
        let error = EngineError::not_found("No index found");
        let report = error.report();
        let errors: [Box<dyn Error>; 4] = [
            Box::new(error),
            Box::new(zg_daemon::DaemonError::Engine(EngineError::from_report(
                report.clone(),
            ))),
            Box::new(zg_daemon::DaemonError::Remote {
                report: Box::new(report),
                retryable: false,
            }),
            Box::new(io::Error::other("Index creation failed")),
        ];
        for (index, error) in errors.iter().enumerate() {
            assert!(!is_engine_error(error.as_ref(), EngineError::CANCELLED));
            assert_eq!(
                is_engine_error(error.as_ref(), EngineError::NOT_FOUND),
                index < 3
            );
        }
    }
}

#[cfg(test)]
mod query_authorization_tests {
    use crate::exec::context::authorize_query_with_io;
    use zg_engine::{ZvecGrep, api::context::ContextOptions};

    #[tokio::test]
    async fn query_choices_apply_to_execution_and_workspace_consent_is_reused() {
        const FIXTURE_ENV: &str = "ZG_QUERY_AUTHORIZATION_TEST_ROOT";
        let Some(root) = std::env::var_os(FIXTURE_ENV) else {
            // Isolate global configuration without mutating process environment.
            let workspace = tempfile::tempdir().expect("workspace");
            let state = tempfile::tempdir().expect("state");
            let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
                .args(["--exact", "query_authorization_tests::query_choices_apply_to_execution_and_workspace_consent_is_reused", "--nocapture"])
                .env(FIXTURE_ENV, workspace.path())
                .env("HOME", state.path()).env("USERPROFILE", state.path())
                .env_remove("ZVEC_GREP_API_KEY").env_remove("ZVEC_GREP_ENDPOINT")
                .env_remove("ZVEC_GREP_EMBEDDING").env_remove("DASHSCOPE_API_KEY").env_remove("QWEN_API_KEY")
                .output().expect("isolated test");
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let root = std::path::PathBuf::from(root);
        let engine = ZvecGrep::new();
        engine
            .index(zg_engine::api::index::IndexOptions {
                root: Some(root.clone()),
                allow_remote: true,
                api_key: Some("test-key".into()),
                embedding: Some(zg_engine::api::index::options::EmbeddingModelSpec {
                    reference: "qwen/text-embedding-v4".into(),
                    revision: None,
                    cache_dir: None,
                    endpoint: None,
                    device: zg_engine::api::index::options::Device::Auto,
                }),
                endpoint: Some("https://query.test/embeddings".into()),
                ..zg_engine::api::index::IndexOptions::default()
            })
            .await
            .expect("empty remote index without network");
        let make = || ContextOptions {
            root: Some(root.clone()),
            query: Some("bookstore".into()),
            refresh: Some(zg_engine::api::context::options::RefreshPolicy::Off),
            ..ContextOptions::default()
        };
        let mut once = make();
        let mut prompt = Vec::new();
        authorize_query_with_io(&mut once, false, None, "1\n".as_bytes(), &mut prompt)
            .await
            .expect("once");
        assert!(
            !once.allow_remote,
            "interactive consent must be destination scoped"
        );
        assert_eq!(once.authorized_remote.len(), 1);
        assert_eq!(once.authorized_remote[0].model, "qwen/text-embedding-v4");
        assert_eq!(
            once.authorization_model.as_deref(),
            Some("qwen/text-embedding-v4")
        );
        assert!(!root.join(".zvec-grep/authorization.json").exists());
        assert!(
            String::from_utf8(prompt)
                .expect("prompt")
                .contains("Send query text?")
        );
        let mut cancelled = make();
        assert!(
            authorize_query_with_io(&mut cancelled, false, None, "4\n".as_bytes(), Vec::new())
                .await
                .is_err()
        );
        assert!(!cancelled.allow_remote);
        assert!(cancelled.authorized_remote.is_empty());
        let mut fts = make();
        authorize_query_with_io(&mut fts, false, None, "3\n".as_bytes(), Vec::new())
            .await
            .expect("FTS");
        engine
            .context(fts)
            .await
            .expect("FTS executes without remote credentials");
        assert!(!root.join(".zvec-grep/authorization.json").exists());
        let mut workspace = make();
        authorize_query_with_io(&mut workspace, false, None, "2\n".as_bytes(), Vec::new())
            .await
            .expect("workspace");
        assert!(!workspace.allow_remote);
        assert!(root.join(".zvec-grep/authorization.json").exists());
        let mut repeated = make();
        let mut prompt = Vec::new();
        authorize_query_with_io(&mut repeated, false, None, "".as_bytes(), &mut prompt)
            .await
            .expect("existing grant");
        assert!(prompt.is_empty());
        engine.close();
    }
}
