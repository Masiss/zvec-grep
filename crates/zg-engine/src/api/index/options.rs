//! Index API options (extracted from api/index.rs inline module).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::progress::IndexProgressReporter;
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
#[allow(clippy::struct_excessive_bools)]
pub struct IndexOptions {
    /// Workspace whose index is being updated. `None` uses the working directory.
    pub root: Option<PathBuf>,
    /// Build from empty storage and replace the active index only after success.
    pub rebuild: bool,
    /// Automatic refreshes require an existing enabled index instead of creating one.
    /// This admission policy is runtime-only and never accepted from transport requests.
    #[serde(skip)]
    pub require_existing_index: bool,
    /// Resets saved scan rules before applying this request's updates.
    pub reset_paths: bool,
    /// Normalized watcher changes for a narrow incremental index operation.
    /// An empty list means normal discovery rather than "no work".
    pub changes: Vec<WorkspaceChange>,
    #[serde(default)]
    pub scan: ScanRulesUpdate,
    /// The single model used to embed text content in this workspace.
    pub embedding: Option<EmbeddingModelSpec>,
    /// Index-only embedding concurrency: llama.cpp contexts, local inference
    /// batches, or remote requests. Local native limits are capped at eight.
    /// Omitted values use `ZVEC_GREP_EMBEDDING_CONCURRENCY`, the legacy
    /// llama.cpp index override, then the backend default; never persisted.
    pub embedding_concurrency: Option<usize>,
    /// Maximum time to wait for workspace admission, in milliseconds (default: 30 seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_timeout_ms: Option<u64>,
    /// Opt-in correlation id for observability; runtime-only and never persisted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<String>,
    /// Allows remote embedding for this operation without persisting a grant.
    #[serde(default)]
    pub allow_remote: bool,
    /// Exact destinations approved by interactive consent for this operation.
    /// Separate from the explicit blanket `allow_remote` option.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authorized_remote: Vec<crate::domain::IndexAuthorization>,
    /// Encrypts and saves a remote API key in the workspace for subsequent operations.
    #[serde(default)]
    pub api_key: Option<String>,
    /// API key override for this operation only; never saved. Takes precedence over `api_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_api_key: Option<String>,
    #[serde(default)]
    pub endpoint: Option<String>,
    /// Updates the workspace's saved device preference when supplied.
    #[serde(default)]
    pub device: Option<crate::api::index::options::Device>,
    /// Device override for this operation only; never written to workspace settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_device: Option<crate::api::index::options::Device>,
    /// Updates the workspace's saved model cache directory when supplied.
    #[serde(default)]
    pub model_cache: Option<PathBuf>,
    /// Model cache override for this operation only; never saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_model_cache: Option<PathBuf>,
    /// Receives in-process indexing and model download progress.
    ///
    /// Reporters are runtime-only and are deliberately omitted from serialized
    /// daemon and transport requests.
    #[serde(skip)]
    pub on_progress: Option<IndexProgressReporter>,
    /// Cancels this in-process indexing operation.
    ///
    /// Like progress reporters, cancellation is runtime-only and is never
    /// serialized across the daemon protocol.
    #[serde(skip)]
    pub signal: Option<CancellationToken>,
}

pub(super) fn has_selection_update(options: &IndexOptions) -> bool {
    options.reset_paths || options.scan != ScanRulesUpdate::default()
}

pub(super) fn change_path(change: &WorkspaceChange) -> Option<&Path> {
    match change {
        WorkspaceChange::Upsert(path)
        | WorkspaceChange::Delete(path)
        | WorkspaceChange::RescanDirectory(path)
        | WorkspaceChange::DeletePrefix(path) => Some(path),
        WorkspaceChange::Rescan => None,
    }
}

pub(super) fn merge_runtime_options(current: &mut IndexOptions, incoming: &mut IndexOptions) {
    let destination_changed = incoming
        .embedding
        .as_ref()
        .is_some_and(|model| current.embedding.as_ref() != Some(model))
        || incoming
            .endpoint
            .as_ref()
            .is_some_and(|endpoint| current.endpoint.as_ref() != Some(endpoint));
    if destination_changed {
        current.allow_remote = incoming.allow_remote;
        current.authorized_remote.clear();
        current.api_key = None;
        current.runtime_api_key = None;
        current.endpoint = None;
    }
    // A later saved setting replaces an earlier operation's temporary override.
    // Incoming temporary values are merged below and still win within that request.
    if incoming.api_key.is_some() {
        current.runtime_api_key = None;
    }
    if incoming.device.is_some()
        || (current.device.is_none()
            && incoming
                .embedding
                .as_ref()
                .is_some_and(|model| model.device != Device::Auto))
    {
        current.runtime_device = None;
    }
    if incoming.model_cache.is_some()
        || (current.model_cache.is_none()
            && incoming
                .embedding
                .as_ref()
                .is_some_and(|model| model.cache_dir.is_some()))
    {
        current.runtime_model_cache = None;
    }
    // Runtime/model settings are explicit updates too. A filter-only request
    // must not erase the model or credentials of an already queued manual job.
    merge_update(&mut current.root, incoming.root.take());
    merge_update(&mut current.embedding, incoming.embedding.take());
    merge_update(&mut current.api_key, incoming.api_key.take());
    merge_update(
        &mut current.runtime_api_key,
        incoming.runtime_api_key.take(),
    );
    merge_update(&mut current.endpoint, incoming.endpoint.take());
    merge_update(&mut current.device, incoming.device.take());
    merge_update(&mut current.runtime_device, incoming.runtime_device.take());
    merge_update(&mut current.model_cache, incoming.model_cache.take());
    merge_update(
        &mut current.runtime_model_cache,
        incoming.runtime_model_cache.take(),
    );
    merge_update(
        &mut current.lock_timeout_ms,
        incoming.lock_timeout_ms.take(),
    );
    merge_update(
        &mut current.embedding_concurrency,
        incoming.embedding_concurrency.take(),
    );
    merge_update(&mut current.signal, incoming.signal.take());
    merge_update(&mut current.on_progress, incoming.on_progress.take());
    // Consent is scoped to this coalesced job. Runtime watch templates clear it.
    current.allow_remote |= incoming.allow_remote;
    for target in incoming.authorized_remote.drain(..) {
        if !current.authorized_remote.contains(&target) {
            current.authorized_remote.push(target);
        }
    }
}

pub(super) fn merge_update<T>(current: &mut Option<T>, incoming: Option<T>) {
    if incoming.is_some() {
        *current = incoming;
    }
}

impl IndexOptions {
    /// Merge a later coalesced submission into these queued options.
    ///
    /// Explicitly supplied fields win, including `false`, empty lists and
    /// null limits; a selection update or an empty `changes` list makes the
    /// merged job a full scan. Saved-vs-runtime override pairs
    /// (`device`/`runtime_device`, `model_cache`/`runtime_model_cache`,
    /// `api_key`/`runtime_api_key`, `allow_remote`/`authorized_remote`) follow
    /// the per-field rules in `merge_runtime_options`, so adding an option
    /// cannot silently miss a merge rule.
    pub fn merge_from(&mut self, mut incoming: IndexOptions) {
        let full_scan = self.changes.is_empty()
            || incoming.changes.is_empty()
            || has_selection_update(self)
            || has_selection_update(&incoming);
        // A later reset discards earlier pending selection changes. Otherwise every
        // explicitly supplied field wins, including false, empty lists and null limits.
        if incoming.reset_paths {
            self.scan = ScanRulesUpdate::default();
        }
        self.reset_paths |= incoming.reset_paths;
        self.rebuild |= incoming.rebuild;
        merge_update(
            &mut self.scan.included_formats,
            incoming.scan.included_formats.take(),
        );
        merge_update(
            &mut self.scan.excluded_formats,
            incoming.scan.excluded_formats.take(),
        );
        if incoming.scan.globs.is_some() {
            self.scan.sensitive_globs = None;
            self.scan.insensitive_globs = None;
        }
        merge_update(&mut self.scan.globs, incoming.scan.globs.take());
        merge_update(
            &mut self.scan.sensitive_globs,
            incoming.scan.sensitive_globs.take(),
        );
        merge_update(
            &mut self.scan.insensitive_globs,
            incoming.scan.insensitive_globs.take(),
        );
        merge_update(
            &mut self.scan.include_hidden,
            incoming.scan.include_hidden.take(),
        );
        merge_update(
            &mut self.scan.use_default_ignores,
            incoming.scan.use_default_ignores.take(),
        );
        merge_update(
            &mut self.scan.follow_symlinks,
            incoming.scan.follow_symlinks.take(),
        );
        merge_update(&mut self.scan.nested_git, incoming.scan.nested_git.take());
        merge_update(
            &mut self.scan.ignore_files,
            incoming.scan.ignore_files.take(),
        );
        merge_update(&mut self.scan.max_depth, incoming.scan.max_depth.take());
        merge_update(
            &mut self.scan.max_file_size_bytes,
            incoming.scan.max_file_size_bytes.take(),
        );
        merge_runtime_options(self, &mut incoming);
        if full_scan {
            self.changes.clear();
            return;
        }
        if incoming
            .changes
            .iter()
            .any(|change| matches!(change, WorkspaceChange::Rescan))
        {
            self.changes = vec![WorkspaceChange::Rescan];
            return;
        }
        if self
            .changes
            .iter()
            .any(|change| matches!(change, WorkspaceChange::Rescan))
        {
            return;
        }
        for change in incoming.changes.drain(..) {
            if let Some(path) = change_path(&change) {
                self.changes
                    .retain(|existing| change_path(existing) != Some(path));
            }
            self.changes.push(change);
        }
    }
}

mod merge;
pub use merge::{
    ContentKind, Device, EmbeddingModelSpec, FileFormat, GlobRule, ScanRules, ScanRulesUpdate,
    WorkspaceChange, deserialize_optional_update,
};
