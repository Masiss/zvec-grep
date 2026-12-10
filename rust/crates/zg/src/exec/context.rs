use crate::exec::index::index_authorization_targets;
use crate::exec::report::{animated_progress, is_engine_error, report_warning};
use crate::exec::server::{protocol_mismatch, read_workspace_info, use_server};
use std::{
    error::Error,
    io::{self, IsTerminal, Write},
    path::Path,
};

#[cfg(target_os = "macos")]
use std::{ffi::OsString, os::unix::process::CommandExt, process::Command};

use tracing::debug;
use zg_cli::ClientMode;
use zg_daemon_protocol::{DaemonCommand, DaemonReply};
use zg_engine::{EngineError, ZvecGrep, api::context::ContextOptions};

pub(crate) async fn execute_request(
    mode: ClientMode,
    home: Option<&Path>,
    mut request: ContextOptions,
    path_lookup: bool,
    output: zg_cli::OutputOptions,
) -> Result<(), Box<dyn Error>> {
    if path_lookup {
        // Current-file lookup is local in every client mode, before index or model admission.
        report_warning(
            "Warning: automatically performing path lookup; use --hybrid to force hybrid search.",
        );
        let engine = ZvecGrep::new();
        let result = engine
            .lookup_path(zg_engine::api::paths::PathsOptions {
                query: request.queries[0].clone(),
                root: request.root.clone(),
                limit: request.limit,
                filter: request.filter.clone(),
                signal: request.signal.clone(),
            })
            .await;
        engine.close();
        zg_cli::write_path_lookup_with_terminals(
            zg_cli::stdout(),
            io::stderr().lock(),
            &result?,
            output,
            zg_cli::stdout_supports_ansi(),
            zg_cli::stderr_supports_ansi(),
        )?;
        return Ok(());
    }
    if request.rg {
        if mode == ClientMode::Server {
            debug!("managed --rg remains local in server mode");
        }
        return execute_direct_context(request, output).await;
    }
    let server = use_server(mode, home).await?;
    zg_cli::finalize_refresh(&mut request, server);
    authorize_query(&mut request, server, home).await?;
    match execute_context(request.clone(), server, home, output).await {
        Err(error) if is_engine_error(error.as_ref(), EngineError::NOT_FOUND) => {
            // Probing first would block searches that can borrow an active writer.
            if !ensure_query_index(&mut request, server, home, output).await? {
                return Err(error);
            }
            authorize_query(&mut request, server, home).await?;
            execute_context(request, server, home, output).await
        }
        result => result,
    }
}

pub(crate) fn query_identity(request: &ContextOptions) -> (String, usize, Vec<serde_json::Value>) {
    let mut entries = Vec::new();
    if let Some(query) = &request.query {
        entries.push(("query", query.as_str()));
    }
    for query in &request.queries {
        entries.push(("queries", query.as_str()));
    }
    for route in &request.routes {
        if !route.query.is_empty() {
            entries.push(("route", route.query.as_str()));
        }
    }
    let combined = entries
        .iter()
        .map(|(_, value)| *value)
        .collect::<Vec<_>>()
        .join("\0");
    let len = entries.iter().map(|(_, value)| value.len()).sum();
    let hashes = entries
        .iter()
        .map(|(kind, value)| {
            serde_json::json!({"kind": kind, "sha256": zg_observability::hash(value)})
        })
        .collect();
    (zg_observability::hash(&combined), len, hashes)
}

#[allow(clippy::too_many_lines)]
pub(crate) fn record_retrieval_event(
    request: &ContextOptions,
    result: &zg_engine::api::context::ContextResult,
) {
    if !zg_observability::enabled() {
        return;
    }
    let ids = zg_observability::current_ids();
    let root_id = zg_observability::source_identity(&result.root);
    let generation = zg_observability::index_generation(&result.root);
    let (query_sha256, query_len, query_hashes) = query_identity(request);
    let groups = result
        .diagnostics
        .index
        .as_ref()
        .map(|index| {
            index
                .query_groups
                .iter()
                .map(|group| serde_json::json!({"id": group.id, "role": group.role}))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let routes = result
        .diagnostics
        .index
        .as_ref()
        .map(|index| {
            index
                .routes
                .iter()
                .map(|route| serde_json::json!({"id": route.id, "mode": route.mode}))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let ranking = result
        .items
        .iter()
        .map(|item| {
            let range = match (item.range.start_line(), item.range.last_line()) {
                (Some(start), Some(end)) => format!("{}:{start}-{end}", item.relative_path.display()),
                _ => item.relative_path.to_string_lossy().into_owned(),
            };
            serde_json::json!({
                "rank": item.rank,
                "score": item.score,
                "matched_by": item.matched_by,
                "selection_reason": item.selection_reason,
                "evidence_id": zg_observability::evidence_id(&root_id, &item.relative_path.to_string_lossy(), &range, &item.content, &generation),
                "span_id": zg_observability::short_hash(&range),
                "lineage": serde_json::to_value(&item.trace).unwrap_or(serde_json::Value::Null),
            })
        })
        .collect::<Vec<_>>();
    let group_results = result
        .group_results
        .iter()
        .map(|group| {
            serde_json::json!({
                "id": group.id,
                "role": group.role,
                "items": group.items.iter().map(|item| {
                    serde_json::json!({
                        "rank": item.rank,
                        "score": item.score,
                        "matched_by": item.matched_by,
                        "selection_reason": item.selection_reason,
                        "span_id": zg_observability::short_hash(&match (item.range.start_line(), item.range.last_line()) {
                            (Some(start), Some(end)) => format!("{}:{start}-{end}", item.relative_path.display()),
                            _ => item.relative_path.to_string_lossy().into_owned(),
                        }),
                        "evidence_id": zg_observability::evidence_id(
                            &root_id,
                            &item.relative_path.to_string_lossy(),
                            &match (item.range.start_line(), item.range.last_line()) {
                                (Some(start), Some(end)) => format!("{}:{start}-{end}", item.relative_path.display()),
                                _ => item.relative_path.to_string_lossy().into_owned(),
                            },
                            &item.content,
                            &generation,
                        ),
                    })
                }).collect::<Vec<_>>(),
            })
        })
        .collect::<Vec<_>>();
    let timings =
        serde_json::to_value(&result.diagnostics.timings).unwrap_or(serde_json::Value::Null);
    let fields = serde_json::json!({
        "request_id": ids.request_id.unwrap_or_else(zg_observability::new_id),
        "query_sha256": query_sha256,
        "query_len": query_len,
        "query_hashes": query_hashes,
        "root_id": root_id,
        "index_generation": generation,
        "source": result.source,
        "coverage": result.coverage,
        "freshness": result.freshness,
        "background_refresh": result.background_refresh,
        "refresh_policy": request.refresh,
        "fuse": request.fuse,
        "limit": request.limit,
        "acquisition": {
            "hits_returned": result.diagnostics.index.as_ref().map_or(result.items.len(), |index| index.hits_returned),
            "empty_reason": result.diagnostics.empty_reason,
        },
        "groups": groups,
        "routes": routes,
        "fusion": {"enabled": request.fuse, "group_count": result.group_results.len()},
        "group_results": group_results,
        "ranking": ranking,
        "selection": {"delivered": result.items.len(), "group_results": result.group_results.len()},
        "timings": timings,
        "resource": zg_observability::resource_sample(),
    });
    zg_observability::emit("retrieval", "retrieval.delivery", fields);
}

pub(crate) async fn execute_context(
    request: ContextOptions,
    server: bool,
    home: Option<&Path>,
    output: zg_cli::OutputOptions,
) -> Result<(), Box<dyn Error>> {
    if server {
        let home = zg_daemon::resolve_home(home.map(Path::to_owned))?;
        let reply =
            zg_daemon::execute_command(&home, DaemonCommand::Context(request.clone())).await?;
        let DaemonReply::Context(result) = reply else {
            return Err(protocol_mismatch("context"));
        };
        record_retrieval_event(&request, &result);
        zg_cli::write_context_with_options(
            zg_cli::stdout(),
            &result,
            output,
            zg_cli::stdout_supports_ansi(),
        )?;
        zg_cli::write_context_status_with_options(
            io::stderr().lock(),
            &result,
            output,
            zg_cli::stderr_supports_ansi(),
        )?;
        if output.debug {
            eprintln!(
                "Diagnostics: {}",
                serde_json::to_string(&result.diagnostics)?
            );
        }
        return Ok(());
    }
    execute_direct_context(request, output).await
}

pub(crate) async fn ensure_query_index(
    request: &mut ContextOptions,
    server: bool,
    home: Option<&Path>,
    output: zg_cli::OutputOptions,
) -> Result<bool, Box<dyn Error>> {
    use zg_engine::api::info::{InfoOptions, result::WorkspaceIndexPolicy};

    let server_home = if server {
        Some(zg_daemon::resolve_home(home.map(Path::to_owned))?)
    } else {
        None
    };
    let info_request = InfoOptions {
        root: request.root.clone(),
        ..InfoOptions::default()
    };
    let info = read_workspace_info(server, home, info_request).await?;
    if info.indexed || info.index_policy == WorkspaceIndexPolicy::Disabled {
        return Ok(false);
    }
    info.compatibility
        .ensure_compatible()
        .map_err(|error| error.with_workspace_root(&info.root))?;
    if matches!(
        info.compatibility,
        zg_engine::api::info::result::IndexCompatibility::Compatible { .. }
    ) {
        return Err(EngineError::storage_failure(
            "Index storage is missing; rebuild it with `zg --index --rebuild`",
        )
        .into());
    }
    if !io::stdin().is_terminal() || !zg_cli::stderr_supports_ansi() {
        return Err(EngineError::not_found(format!(
            "No index found in {}. Run `zg --index --embedding <model>` to build it, then retry the query. Run `zg --help models` to list supported models.",
            zg_cli::output_path(&info.root).display()
        )).into());
    }
    let options = zg_engine::api::index::setup::IndexSetupOptions {
        model_cache: request.model_cache.clone(),
        preferred_model: std::env::var("ZVEC_GREP_EMBEDDING")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        credential_available: request
            .api_key
            .as_ref()
            .is_some_and(|key| !key.trim().is_empty()),
    };
    let engine = ZvecGrep::new();
    let setup = if let Some(home) = &server_home {
        let DaemonReply::IndexSetup(setup) =
            zg_daemon::execute_command(home, DaemonCommand::IndexSetup(options)).await?
        else {
            return Err(protocol_mismatch("index_setup"));
        };
        setup
    } else {
        engine.index_setup(options).await?
    };
    let mut index_request = select_query_index(
        request,
        &info.root,
        &setup,
        server_home.as_deref(),
        output.color,
    )
    .await?;
    zg_cli::write_message(
        io::stderr().lock(),
        zg_cli::MessageKind::Info,
        "Building index",
        &[
            &zg_cli::output_path(&info.root).display().to_string(),
            index_request
                .embedding
                .as_ref()
                .map_or("", |model| model.reference.as_str()),
            "Esc Cancel · Ctrl+C Cancel",
        ],
        output.color,
        zg_cli::stderr_supports_ansi(),
    )?;
    let cancellation = zg_cli::IndexCancellation::new()?;
    index_request.signal = Some(cancellation.signal());
    let ansi = zg_cli::stderr_supports_ansi();
    let progress =
        zg_cli::IndexProgressDisplay::new(io::stderr(), animated_progress(output), output.color);
    let reporter = progress.reporter();
    let result: Result<_, Box<dyn Error>> = if let Some(home) = &server_home {
        zg_daemon::index_with_progress(home, index_request, &reporter)
            .await
            .map_err(Into::into)
    } else {
        index_request.on_progress = Some(reporter.prioritize_model_progress());
        engine.index(index_request).await.map_err(Into::into)
    };
    engine.close();
    progress.finish();
    drop(cancellation);
    let result = result?;
    zg_cli::write_index_with_options(io::stderr().lock(), &info.root, &result, None, output, ansi)?;
    Ok(true)
}

pub(crate) async fn select_query_index(
    request: &mut ContextOptions,
    root: &Path,
    setup: &zg_engine::api::index::setup::IndexSetup,
    server_home: Option<&Path>,
    color: zg_cli::ColorMode,
) -> Result<zg_engine::api::index::IndexOptions, Box<dyn Error>> {
    use zg_engine::api::index::{IndexOptions, options::EmbeddingModelSpec};
    let mut selection = zg_cli::ModelSelection::new(setup);
    loop {
        let Some(model) = selection.select(root, color)? else {
            return Err(EngineError::cancelled("Index creation cancelled").into());
        };
        if !model.available()
            && request
                .api_key
                .as_ref()
                .is_none_or(|key| key.trim().is_empty())
        {
            let Some(api_key) = zg_cli::prompt_setup_credential(&model.reference, color)? else {
                return Err(EngineError::cancelled(
                    "Index creation cancelled; no API Key was saved",
                )
                .into());
            };
            let provider = model.reference.split('/').next().unwrap_or_default();
            zg_engine::config::set_provider(provider, &api_key)?;
            selection.set_provider_credential_available(provider);
            request.api_key = Some(api_key);
        }
        // An implicit first build has no saved device to resolve Auto against.
        // Use the portable CPU backend unless the caller explicitly selected a
        // device; accelerator selection remains an explicit user decision.
        let implicit_device = if model.local {
            request
                .device
                .unwrap_or(zg_engine::api::index::options::Device::Cpu)
        } else {
            zg_engine::api::index::options::Device::Auto
        };
        let mut index_request = IndexOptions {
            root: Some(root.to_path_buf()),
            embedding: Some(EmbeddingModelSpec {
                reference: model.reference,
                revision: None,
                cache_dir: None,
                endpoint: None,
                device: implicit_device,
            }),
            // Query credentials remain temporary during the implicit build.
            runtime_api_key: if model.local {
                None
            } else {
                request.api_key.clone()
            },
            allow_remote: request.allow_remote,
            runtime_device: if model.local {
                Some(implicit_device)
            } else {
                None
            },
            runtime_model_cache: request.model_cache.clone(),
            embedding_concurrency: request.embedding_concurrency,
            lock_timeout_ms: request.lock_timeout_ms,
            ..IndexOptions::default()
        };
        let targets = index_authorization_targets(&index_request, server_home).await?;
        let mut back = false;
        for target in &targets {
            match zg_cli::prompt_setup_authorization(target, true, color)? {
                zg_cli::SetupAuthorizationDecision::Back => {
                    back = true;
                    break;
                }
                zg_cli::SetupAuthorizationDecision::Cancel => {
                    return Err(EngineError::cancelled(
                        "Index creation cancelled; no remote data was sent",
                    )
                    .into());
                }
                zg_cli::SetupAuthorizationDecision::Once => {
                    index_request.authorized_remote.push(target.clone());
                }
                zg_cli::SetupAuthorizationDecision::Workspace => {
                    grant_authorization(target, server_home).await?;
                }
            }
        }
        if back {
            continue;
        }
        // Revalidate the disclosed destination before any remote operation.
        if !index_authorization_targets(&index_request, server_home)
            .await?
            .is_empty()
        {
            return Err(EngineError::permission_denied(
                "Remote destination changed while awaiting consent; retry index setup",
            )
            .into());
        }
        request.device = index_request.runtime_device;
        request
            .authorized_remote
            .extend(index_request.authorized_remote.clone());
        return Ok(index_request);
    }
}

pub(crate) async fn authorize_query(
    request: &mut ContextOptions,
    server: bool,
    home: Option<&Path>,
) -> Result<(), Box<dyn Error>> {
    // Redirected input must never block waiting for interactive consent.
    if request.allow_remote || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Ok(());
    }
    authorize_query_with_io(
        request,
        server,
        home,
        io::stdin().lock(),
        io::stderr().lock(),
    )
    .await
}

pub(crate) async fn authorize_query_with_io(
    request: &mut ContextOptions,
    server: bool,
    home: Option<&Path>,
    mut input: impl io::BufRead,
    mut output: impl io::Write,
) -> Result<(), Box<dyn Error>> {
    use zg_cli::QueryAuthorizationDecision;
    let server_home = if server {
        Some(zg_daemon::resolve_home(home.map(Path::to_owned))?)
    } else {
        None
    };
    let targets = query_authorization_targets(request, server_home.as_deref()).await?;
    if targets.is_empty() {
        return Ok(());
    }
    let mut decisions = Vec::new();
    for authorization in &targets {
        let decision = zg_cli::prompt_query_authorization(
            &authorization.target,
            authorization.query_text,
            authorization.workspace_content,
            &mut input,
            &mut output,
        )?;
        match decision {
            QueryAuthorizationDecision::Cancel => {
                return Err(io::Error::other(
                    "Remote Embedding authorization was declined. No remote data was sent.",
                )
                .into());
            }
            QueryAuthorizationDecision::FtsOnly => {
                zg_cli::use_fts_only(request);
                return Ok(());
            }
            QueryAuthorizationDecision::Once | QueryAuthorizationDecision::Workspace => {
                decisions.push(decision);
            }
        }
    }
    if query_authorization_targets(request, server_home.as_deref()).await? != targets {
        return Err(io::Error::other("Workspace authorization scope changed while awaiting consent; retry to review all destinations").into());
    }
    for (authorization, decision) in targets.iter().zip(decisions) {
        match decision {
            QueryAuthorizationDecision::Once => {
                request.authorized_remote.push(authorization.target.clone());
            }
            QueryAuthorizationDecision::Workspace => {
                grant_authorization(&authorization.target, server_home.as_deref()).await?;
            }
            QueryAuthorizationDecision::Cancel | QueryAuthorizationDecision::FtsOnly => {
                unreachable!()
            }
        }
    }
    // A single remote query destination can retain the legacy binding. Multiple
    // models keep their individual saved endpoints instead of a global override.
    if targets.len() == 1 {
        request.authorization_model = Some(targets[0].target.model.clone());
    }
    Ok(())
}

pub(crate) async fn query_authorization_targets(
    request: &ContextOptions,
    server_home: Option<&Path>,
) -> Result<Vec<zg_engine::authorization::QueryAuthorization>, Box<dyn Error>> {
    if let Some(home) = server_home {
        let reply =
            zg_daemon::execute_command(home, DaemonCommand::QueryAuthorization(request.clone()))
                .await?;
        let DaemonReply::QueryAuthorization(targets) = reply else {
            return Err(protocol_mismatch("query_authorization"));
        };
        Ok(targets)
    } else {
        Ok(zg_engine::authorization::query_authorizations(request)?)
    }
}

pub(crate) async fn grant_authorization(
    target: &zg_engine::authorization::IndexAuthorization,
    server_home: Option<&Path>,
) -> Result<(), Box<dyn Error>> {
    if let Some(home) = server_home {
        let reply = zg_daemon::execute_command(
            home,
            DaemonCommand::GrantIndexAuthorization(target.clone()),
        )
        .await?;
        if !matches!(reply, DaemonReply::GrantIndexAuthorization) {
            return Err(protocol_mismatch("grant_index_authorization"));
        }
    } else {
        zg_engine::authorization::grant_index(target)?;
    }
    Ok(())
}

pub(crate) async fn execute_direct_context(
    mut request: ContextOptions,
    output: zg_cli::OutputOptions,
) -> Result<(), Box<dyn Error>> {
    // A short-lived direct process cannot retain a background refresh job.
    zg_cli::finalize_refresh(&mut request, false);
    let engine = ZvecGrep::new();
    let inspect_status = !request.rg
        && request.refresh == Some(zg_engine::api::context::options::RefreshPolicy::Off);
    let mut result = engine.context(request.clone()).await?;
    record_retrieval_event(&request, &result);
    if inspect_status {
        let info = engine
            .info(zg_engine::api::info::InfoOptions {
                root: Some(result.root.clone()),
                include_status: true,
            })
            .await?;
        result.indexing = info
            .status
            .as_ref()
            .and_then(zg_engine::api::context::result::ContextIndexingStatus::from_stats);
    }
    engine.close();
    let mut stdout = io::BufWriter::new(zg_cli::stdout());
    zg_cli::write_context_with_options(
        &mut stdout,
        &result,
        output,
        zg_cli::stdout_supports_ansi(),
    )?;
    stdout.flush()?;
    zg_cli::write_context_status_with_options(
        io::stderr().lock(),
        &result,
        output,
        zg_cli::stderr_supports_ansi(),
    )?;
    if output.debug {
        eprintln!(
            "Diagnostics: {}",
            serde_json::to_string(&result.diagnostics)?
        );
    }
    Ok(())
}
