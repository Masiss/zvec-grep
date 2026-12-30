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

pub(crate) use retrieval::execute_agent_retrieval;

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
mod retrieval;
#[cfg(test)]
pub(crate) use retrieval::authorize_query_with_io;
pub(crate) use retrieval::grant_authorization;
use retrieval::*;
