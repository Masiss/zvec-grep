//! Conversion of engine replies into MCP tool results.

use std::path::Path;

use crate::{inputs::IndexJobState, outputs::*, rg_format, toolset::*};

use rmcp::model::{CallToolResult, ContentBlock};
use serde::Serialize;
use zg_engine::api::paths::output_path;
use zg_engine::{
    EngineError, ErrorSite,
    api::{
        context::{ContextOptions, ContextResult},
        index::options::ScanRules,
        info::{
            InfoResult,
            result::{InfoSource, WorkspaceIndexPolicy},
        },
    },
};

pub(crate) fn error_result(error: &EngineError) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(format!(
        "{}\nretryable: {}",
        error.report(),
        error.is_retryable()
    ))])
}

pub(crate) fn structured_result(value: impl Serialize) -> CallToolResult {
    match serde_json::to_value(value) {
        Ok(value) => {
            let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
            let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
            result.structured_content = Some(value);
            result
        }
        Err(error) => CallToolResult::error(vec![ContentBlock::text(format!(
            "error_code: {}\nerror_message: failed to serialize tool result: {error}",
            EngineError::INTERNAL
        ))]),
    }
}

pub(crate) fn index_operation_to_result(
    reply: &IndexOperationResult,
    debug: bool,
) -> CallToolResult {
    structured_result(IndexOutput {
        root: output_path(&reply.root).display().to_string(),
        job_id: reply.job_id.clone(),
        state: reply.state,
        reused: reply.reused,
        action: Some(IndexActionOutput::Index),
        dropped: None,
        error: reply.error.as_ref().map(index_job_error_output),
        failed_files: reply.result.as_ref().map_or_else(Vec::new, |result| {
            result
                .failed_files
                .iter()
                .map(FailedFileOutput::from)
                .collect()
        }),
        scan_diagnostics: reply
            .result
            .as_ref()
            .filter(|_| debug)
            .map(|result| scan_diagnostics(&reply.root, &result.skipped, &result.skipped_counts)),
        debug: reply.result.as_ref().filter(|_| debug).map(|result| {
            let mut diagnostics = result.clone();
            diagnostics.skipped.truncate(100);
            for file in &mut diagnostics.skipped {
                file.path = output_path(&file.path).to_path_buf();
            }
            for file in &mut diagnostics.failed_files {
                file.path = output_path(&file.path).to_path_buf();
            }
            serde_json::json!(diagnostics)
        }),
    })
}

pub(crate) fn drop_result_to_index_result(root: &Path, removed: bool) -> CallToolResult {
    structured_result(IndexOutput {
        root: output_path(root).display().to_string(),
        job_id: "drop".to_owned(),
        state: IndexJobState::Succeeded,
        reused: false,
        action: Some(IndexActionOutput::Drop),
        dropped: Some(removed),
        error: None,
        failed_files: Vec::new(),
        debug: None,
        scan_diagnostics: None,
    })
}

pub(crate) fn drop_result_to_result(root: &Path, removed: bool) -> CallToolResult {
    structured_result(IndexDropOutput {
        root: output_path(root).display().to_string(),
        removed,
    })
}

pub(crate) fn info_result_to_tool_result(
    reply: InfoResult,
    runtime: Option<IndexRuntimeSnapshot>,
) -> CallToolResult {
    let mut output = IndexStatusOutput::from(reply);
    output.runtime = runtime.map(IndexRuntimeStatusOutput::from);
    structured_result(output)
}

impl From<InfoResult> for IndexStatusOutput {
    fn from(reply: InfoResult) -> Self {
        let status = reply.index_status().as_str().to_owned();
        let workspace_index = reply.workspace_index.map(|info| WorkspaceIndexOutput {
            root: output_path(&info.root).display().to_string(),
            path: output_path(&info.path).display().to_string(),
            root_paths: vec![RootSpecOutput::new(&info.root, &info.scan)],
            embedding: info.embedding.map(|embedding| IndexedEmbeddingOutput {
                provider: embedding.provider,
                model: embedding.model,
                dimension: embedding.dimension,
                metric: embedding.metric,
            }),
            fts: info.fts.map(|fts| IndexedFtsOutput {
                tokenizer: fts.tokenizer,
                filters: fts.filters,
            }),
            index_version: info.index_version,
            created_time: info.created_epoch_ms,
            updated_time: info.updated_epoch_ms,
        });
        let files = reply.status.map(|status| IndexFilesOutput {
            stored: status.files_stored,
            scanned: status.files_scanned,
            indexed: status.files_indexed,
            pending: status.files_pending,
            failed: status.files_failed,
            failed_files: status
                .failed_files
                .iter()
                .map(FailedFileOutput::from)
                .collect(),
            added: status.files_added,
            modified: status.files_modified,
            deleted: status.files_deleted,
            unchanged: status.files_unchanged,
            entities: status.entities_indexed,
            indexed_size_bytes: status.indexed_size_bytes,
        });
        Self {
            root: output_path(&reply.root).display().to_string(),
            indexed: reply.indexed,
            compatibility: reply.compatibility,
            status,
            index_policy: index_policy_label(reply.index_policy).to_owned(),
            source: match reply.source {
                InfoSource::Index => "index",
                InfoSource::Unindexed => "unindexed",
            }
            .to_owned(),
            persistent: PersistentIndexStatusOutput {
                home: output_path(&reply.home).display().to_string(),
                index_path: output_path(&reply.index_path).display().to_string(),
                workspace_index,
                files,
                storage_error: reply.storage_error,
                suggestion: reply.suggestion,
            },
            runtime: None,
        }
    }
}

impl From<IndexRuntimeSnapshot> for IndexRuntimeStatusOutput {
    fn from(runtime: IndexRuntimeSnapshot) -> Self {
        let baseline = runtime
            .index_status
            .as_ref()
            .or(runtime.completion_baseline.as_ref())
            .and_then(|snapshot| snapshot.stats.as_ref())
            .map(|stats| IndexCompletionOutput {
                completed: stats.files_unchanged,
                total: stats.files_scanned,
            });
        let completion = if runtime.job_state == Some(IndexOperationState::Running) {
            let succeeded = runtime.progress.as_ref().and_then(|progress| {
                progress
                    .files_indexed
                    .map(|indexed| indexed.saturating_sub(progress.files_failed.unwrap_or(0)))
            });
            match baseline {
                Some(baseline) => Some(IndexCompletionOutput {
                    completed: baseline
                        .completed
                        .saturating_add(succeeded.unwrap_or(0))
                        .min(baseline.total),
                    total: baseline.total,
                }),
                None => runtime.progress.as_ref().and_then(|progress| {
                    Some(IndexCompletionOutput {
                        completed: succeeded?,
                        total: progress.files_total?,
                    })
                }),
            }
        } else {
            baseline
        };
        Self {
            completion,
            index_status: runtime
                .index_status
                .map(|snapshot| IndexStatusSnapshotOutput {
                    status: snapshot.status.as_str().to_owned(),
                    checked_epoch_ms: snapshot.checked_epoch_ms,
                }),
            watcher_active: runtime.watcher_active,
            dirty_revision: runtime.dirty_revision,
            indexed_revision: runtime.indexed_revision,
            active_job_id: runtime.active_job_id,
            job_state: runtime.job_state,
            progress: runtime.progress.map(|progress| IndexJobProgressOutput {
                phase: match progress.phase {
                    zg_engine::api::index::progress::IndexProgressPhase::Scanning => "scanning",
                    zg_engine::api::index::progress::IndexProgressPhase::Indexing => "indexing",
                    zg_engine::api::index::progress::IndexProgressPhase::Finalizing => "finalizing",
                    zg_engine::api::index::progress::IndexProgressPhase::Done => "done",
                }
                .to_owned(),
                files_total: progress.files_total,
                files_indexed: progress.files_indexed,
                files_failed: progress.files_failed,
                detail: progress.detail,
            }),
            error: runtime.error.as_ref().map(index_job_error_output),
        }
    }
}

pub(crate) fn index_job_error_output(error: &IndexOperationError) -> IndexJobErrorOutput {
    IndexJobErrorOutput {
        code: error.report.code.clone(),
        message: error.report.message.clone(),
        help: error.report.help.clone(),
        origin: error_site_output(&error.report.origin),
        reported_at: error.report.reported_at.as_ref().map(error_site_output),
        retryable: error.retryable,
    }
}

pub(crate) fn error_site_output(site: &ErrorSite) -> ErrorSiteOutput {
    ErrorSiteOutput {
        file: output_path(Path::new(&site.file)).display().to_string(),
        line: site.line,
        column: site.column,
    }
}

impl RootSpecOutput {
    pub(crate) fn new(root: &Path, scan: &ScanRules) -> Self {
        Self {
            absolute_path: output_path(root).display().to_string(),
            recursive: true,
            included_formats: scan
                .included_formats()
                .iter()
                .map(|format| format.as_str().to_owned())
                .collect(),
            excluded_formats: scan
                .excluded_formats()
                .iter()
                .map(|format| format.as_str().to_owned())
                .collect(),
            globs: scan
                .globs()
                .iter()
                .filter(|rule| !rule.case_insensitive)
                .map(|rule| rule.pattern.clone())
                .collect(),
            insensitive_globs: scan
                .globs()
                .iter()
                .filter(|rule| rule.case_insensitive)
                .map(|rule| rule.pattern.clone())
                .collect(),
            glob_rules: scan.globs().iter().cloned().map(Into::into).collect(),
            include_hidden: scan.include_hidden(),
            use_default_ignores: scan.use_default_ignores(),
            nested_git: scan.nested_git(),
            ignore_files: scan
                .ignore_files()
                .map(|path| output_path(path).display().to_string())
                .collect(),
            max_depth: scan.max_depth(),
            max_file_size_bytes: scan.max_file_size_bytes(),
            follow: scan.follow_symlinks(),
        }
    }
}

impl From<ServerStatusSnapshot> for ServerStatusOutput {
    fn from(status: ServerStatusSnapshot) -> Self {
        Self {
            version: status.version,
            uptime_ms: status.uptime_ms,
            shutting_down: status.shutting_down,
            active_runtimes: status.active_runtimes,
            queued_jobs: status.queued_jobs,
            running_jobs: status.running_jobs,
            models: ModelStatusOutput {
                loaded: status.loaded_models,
                active_leases: status.active_model_leases,
            },
        }
    }
}

pub(crate) fn index_policy_label(policy: WorkspaceIndexPolicy) -> &'static str {
    match policy {
        WorkspaceIndexPolicy::Enabled => "enabled",
        WorkspaceIndexPolicy::Disabled => "disabled",
        WorkspaceIndexPolicy::Uninitialized => "uninitialized",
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
        .map(|(kind, value)| serde_json::json!({"kind": kind, "sha256": zg_observability::hash(value)}))
        .collect();
    (zg_observability::hash(&combined), len, hashes)
}

pub(crate) fn record_mcp_retrieval(reply: &ContextResult, request: &ContextOptions) {
    if !zg_observability::enabled() {
        return;
    }
    let ids = zg_observability::current_ids();
    let root_id = zg_observability::source_identity(&reply.root);
    let observation = reply
        .workspace_index
        .as_ref()
        .and_then(|workspace| workspace.observation.as_ref());
    let generation = observation
        .and_then(|observation| observation.storage_generation.as_deref())
        .unwrap_or_default();
    let (query_sha256, query_len, query_hashes) = query_identity(request);
    let ranking = reply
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
                "root_id": root_id,
                "span_id": zg_observability::short_hash(&range),
                "evidence_id": zg_observability::evidence_id(&root_id, &item.relative_path.to_string_lossy(), &range, &item.content, &generation),
                "lineage": serde_json::to_value(&item.trace).unwrap_or(serde_json::Value::Null),
            })
        })
        .collect::<Vec<_>>();
    let group_results = reply
        .group_results
        .iter()
        .map(|group| {
            serde_json::json!({
                "id": group.id,
                "role": group.role,
                "items": group.items.iter().map(|item| serde_json::json!({
                    "rank": item.rank,
                    "score": item.score,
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
                })).collect::<Vec<_>>(),
            })
        })
        .collect::<Vec<_>>();
    zg_observability::emit(
        "retrieval",
        "retrieval.delivery",
        serde_json::json!({
            "trace_id": ids.trace_id.unwrap_or_else(zg_observability::new_id),
            "request_id": ids.request_id.unwrap_or_else(zg_observability::new_id),
            "transport": "mcp",
            "query_sha256": query_sha256,
            "query_len": query_len,
            "query_hashes": query_hashes,
            "root_id": root_id,
            "index_generation": generation,
            "read_view": observation.map(|observation| observation.read_view),
            "source": reply.source,
            "coverage": reply.coverage,
            "freshness": reply.freshness,
            "groups": reply.diagnostics.index.as_ref().map(|index| index.query_groups.iter().map(|group| serde_json::json!({"id": group.id, "role": group.role})).collect::<Vec<_>>()).unwrap_or_default(),
            "routes": reply.diagnostics.index.as_ref().map(|index| index.routes.iter().map(|route| serde_json::json!({"id": route.id, "mode": route.mode})).collect::<Vec<_>>()).unwrap_or_default(),
            "acquisition": {"hits_returned": reply.diagnostics.index.as_ref().map_or(reply.items.len(), |index| index.hits_returned), "empty_reason": reply.diagnostics.empty_reason},
            "fusion": {"group_count": reply.group_results.len()},
            "group_results": group_results,
            "ranking": ranking,
            "selection": {"delivered": reply.items.len(), "group_results": reply.group_results.len()},
            "timings": serde_json::to_value(&reply.diagnostics.timings).unwrap_or(serde_json::Value::Null),
            "resource": zg_observability::resource_sample(),
        }),
    );
}

pub(crate) fn context_result_to_tool_result(reply: &ContextResult) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(rg_format::format(reply))])
}
