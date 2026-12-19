//! Tool output types serialized back to MCP clients.

use std::path::Path;

use crate::inputs::{GlobInput, IndexJobState};

use schemars::JsonSchema;
use serde::Serialize;
use zg_engine::api::info::result::IndexCompatibility;
use zg_engine::api::paths::output_path;

#[derive(Clone, Copy, Debug, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IndexActionOutput {
    Index,
    Drop,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexOutput {
    pub(crate) root: String,
    pub(crate) job_id: String,
    pub(crate) state: IndexJobState,
    pub(crate) reused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) action: Option<IndexActionOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) dropped: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<IndexJobErrorOutput>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) failed_files: Vec<FailedFileOutput>,
    /// Completed indexing statistics, timings and skipped files when debug is requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) debug: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) scan_diagnostics: Option<ScanDiagnosticsOutput>,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_field_names)] // Public field names follow the Node MCP contract.
pub(crate) struct ScanDiagnosticsOutput {
    pub(crate) skipped_files: usize,
    pub(crate) skipped_by_reason: std::collections::BTreeMap<String, usize>,
    pub(crate) skipped_samples: Vec<SkippedSampleOutput>,
}
#[derive(Clone, Debug, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SkippedSampleOutput {
    pub(crate) absolute_path: String,
    pub(crate) relative_path: String,
    pub(crate) reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) limit_bytes: Option<u64>,
}
pub(crate) fn scan_diagnostics(
    root: &Path,
    skipped: &[zg_engine::api::index::result::SkippedFile],
    totals: &std::collections::BTreeMap<String, usize>,
) -> ScanDiagnosticsOutput {
    let mut counts: std::collections::BTreeMap<_, _> =
        ["empty", "too_large", "unsupported", "binary"]
            .into_iter()
            .map(|reason| (reason.to_owned(), 0))
            .collect();
    let samples = skipped
        .iter()
        .enumerate()
        .filter_map(|(index, file)| {
            let reason = serde_json::to_value(file.reason)
                .expect("skip reason")
                .as_str()
                .expect("reason name")
                .to_owned();
            *counts.entry(reason.clone()).or_default() += 1;
            (index < 100).then(|| SkippedSampleOutput {
                absolute_path: output_path(&root.join(&file.path)).display().to_string(),
                relative_path: output_path(file.path.strip_prefix(root).unwrap_or(&file.path))
                    .display()
                    .to_string(),
                reason,
                size_bytes: file.size_bytes,
                limit_bytes: file.limit_bytes,
            })
        })
        .collect();
    if !totals.is_empty() {
        counts.extend(totals.clone());
    }
    ScanDiagnosticsOutput {
        skipped_files: counts.values().sum(),
        skipped_by_reason: counts,
        skipped_samples: samples,
    }
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexJobErrorOutput {
    pub(crate) code: String,
    pub(crate) message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) help: Option<String>,
    pub(crate) origin: ErrorSiteOutput,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reported_at: Option<ErrorSiteOutput>,
    pub(crate) retryable: bool,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct ErrorSiteOutput {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) column: u32,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexDropOutput {
    pub(crate) root: String,
    pub(crate) removed: bool,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexStatusOutput {
    pub(crate) status: String,
    pub(crate) compatibility: IndexCompatibility,
    pub(crate) root: String,
    pub(crate) indexed: bool,
    pub(crate) index_policy: String,
    pub(crate) source: String,
    pub(crate) persistent: PersistentIndexStatusOutput,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) runtime: Option<IndexRuntimeStatusOutput>,
}

// `compatibility` uses the engine's `IndexCompatibility` directly: it has
// carried the same serde and schema shape all along, so the transport no
// longer mirrors it field by field.

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexRuntimeStatusOutput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) index_status: Option<IndexStatusSnapshotOutput>,
    pub(crate) watcher_active: bool,
    pub(crate) dirty_revision: u64,
    pub(crate) indexed_revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) active_job_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) job_state: Option<IndexJobState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) progress: Option<IndexJobProgressOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) completion: Option<IndexCompletionOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<IndexJobErrorOutput>,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexCompletionOutput {
    pub(crate) completed: usize,
    pub(crate) total: usize,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexStatusSnapshotOutput {
    pub(crate) status: String,
    pub(crate) checked_epoch_ms: u64,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexJobProgressOutput {
    pub(crate) phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) files_total: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) files_indexed: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) files_failed: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) detail: Option<String>,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct PersistentIndexStatusOutput {
    pub(crate) home: String,
    pub(crate) index_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) workspace_index: Option<WorkspaceIndexOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) files: Option<IndexFilesOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) storage_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) suggestion: Option<String>,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct WorkspaceIndexOutput {
    pub(crate) root: String,
    pub(crate) path: String,
    pub(crate) root_paths: Vec<RootSpecOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) embedding: Option<IndexedEmbeddingOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fts: Option<IndexedFtsOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) index_version: Option<u32>,
    pub(crate) created_time: u64,
    pub(crate) updated_time: u64,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct RootSpecOutput {
    pub(crate) absolute_path: String,
    pub(crate) recursive: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) included_formats: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) excluded_formats: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) globs: Vec<String>,
    pub(crate) insensitive_globs: Vec<String>,
    pub(crate) glob_rules: Vec<GlobInput>,
    #[serde(skip_serializing_if = "is_false")]
    pub(crate) include_hidden: bool,
    pub(crate) use_default_ignores: bool,
    pub(crate) nested_git: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) ignore_files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) max_depth: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) max_file_size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "is_false")]
    pub(crate) follow: bool,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexedEmbeddingOutput {
    pub(crate) provider: String,
    pub(crate) model: String,
    pub(crate) dimension: usize,
    pub(crate) metric: String,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexedFtsOutput {
    pub(crate) tokenizer: String,
    pub(crate) filters: Vec<String>,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct FailedFileOutput {
    pub(crate) path: String,
    pub(crate) reason: String,
}

impl From<&zg_engine::api::info::result::FailedFile> for FailedFileOutput {
    fn from(file: &zg_engine::api::info::result::FailedFile) -> Self {
        Self {
            path: output_path(&file.path).display().to_string(),
            reason: file.reason.clone(),
        }
    }
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct IndexFilesOutput {
    pub(crate) stored: usize,
    pub(crate) scanned: usize,
    pub(crate) indexed: usize,
    pub(crate) pending: usize,
    pub(crate) failed: usize,
    pub(crate) failed_files: Vec<FailedFileOutput>,
    pub(crate) added: usize,
    pub(crate) modified: usize,
    pub(crate) deleted: usize,
    pub(crate) unchanged: usize,
    pub(crate) entities: u64,
    /// Total source snapshot bytes for successfully indexed files, excluding index storage.
    pub(crate) indexed_size_bytes: u64,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct ServerStatusOutput {
    pub(crate) version: String,
    pub(crate) uptime_ms: u64,
    pub(crate) shutting_down: bool,
    pub(crate) active_runtimes: usize,
    pub(crate) queued_jobs: usize,
    pub(crate) running_jobs: usize,
    pub(crate) models: ModelStatusOutput,
}

#[derive(Clone, Debug, JsonSchema, Serialize)]
pub(crate) struct ModelStatusOutput {
    pub(crate) loaded: usize,
    pub(crate) active_leases: usize,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
pub(crate) const fn is_false(value: &bool) -> bool {
    !*value
}
