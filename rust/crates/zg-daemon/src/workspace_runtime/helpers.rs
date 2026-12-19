//! Shared small helpers for workspace-root resolution, index templates, and error mapping.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use zg_engine::{
    EngineError, ErrorSite,
    api::index::{IndexOptions, options::ScanRulesUpdate},
};
use zg_host_native::{HostError, HostErrorSite};

use super::WorkspaceRuntimeError;

pub(super) fn canonical_root(root: Option<&Path>) -> Result<PathBuf, WorkspaceRuntimeError> {
    let requested = root.unwrap_or_else(|| Path::new("."));
    std::fs::canonicalize(requested).map_err(|error| {
        let message = format!(
            "failed to resolve workspace root {}: {error}",
            requested.display()
        );
        let error = match error.kind() {
            std::io::ErrorKind::NotFound => EngineError::not_found(message),
            std::io::ErrorKind::PermissionDenied => EngineError::permission_denied(message),
            std::io::ErrorKind::WouldBlock => EngineError::resource_busy(message),
            std::io::ErrorKind::TimedOut => EngineError::deadline_exceeded(message),
            _ => EngineError::storage_failure(message),
        };
        WorkspaceRuntimeError::Engine(error)
    })
}

pub(super) fn index_template(options: &IndexOptions) -> IndexOptions {
    let mut template = options.clone();
    // Saved workspace settings are authoritative for subsequent watch jobs.
    // Configuration patches and one-operation controls must never be replayed.
    template.signal = None;
    template.lock_timeout_ms = None;
    template.on_progress = None;
    template.allow_remote = false;
    template.authorized_remote.clear();
    template.runtime_api_key = None;
    template.runtime_device = None;
    template.runtime_model_cache = None;
    template.model_cache = None;
    template.api_key = None;
    template.endpoint = None;
    template.device = None;
    template.embedding_concurrency = None;
    template.rebuild = false;
    template.reset_paths = false;
    template.changes.clear();
    template.trace_id = None;
    template.scan = ScanRulesUpdate::default();
    template.embedding = None;
    template
}

// Watch batches already carry the engine's `WorkspaceChange` type (one

// shared definition in `zg-host-native`), so no per-variant mapping remains.

pub(super) fn map_host_error(error: HostError) -> EngineError {
    match error {
        HostError::InvalidArgument { message, origin } => {
            host_engine_error(EngineError::invalid_argument(message), origin)
        }
        HostError::StorageFailure {
            component,
            message,
            origin,
        } => host_engine_error(
            EngineError::storage_failure(format!("{component} failed: {message}")),
            origin,
        ),
        HostError::Cancelled { message, origin } => {
            host_engine_error(EngineError::cancelled(message), origin)
        }
        HostError::DeadlineExceeded { message, origin } => {
            host_engine_error(EngineError::deadline_exceeded(message), origin)
        }
        HostError::ResourceClosed { message, origin } => {
            host_engine_error(EngineError::resource_closed(message), origin)
        }
        HostError::Internal { message, origin } => {
            host_engine_error(EngineError::internal(message), origin)
        }
    }
}

pub(super) fn host_engine_error(error: EngineError, origin: HostErrorSite) -> EngineError {
    error.with_origin(ErrorSite::new(
        origin.file(),
        origin.line(),
        origin.column(),
    ))
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
