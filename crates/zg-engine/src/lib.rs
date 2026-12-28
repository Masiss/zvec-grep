//! High-level Rust API for zvec-grep.
//!
//! Create one [`ZvecGrep`] for a process and call its typed methods. Command
//! dispatch, transport envelopes and adapter composition are not part of this
//! public API.

pub mod api;
pub mod authorization;
pub mod config;
mod domain;
mod error;
mod extraction;
mod file_selection;
mod lexical;
mod models;
mod pipelines;
pub mod presentation;
pub mod profiling;
mod service;
mod storage;
mod utils;
mod workspace;

use api::{
    context::{ContextOptions, ContextResult},
    files::{FilesOptions, FilesResult},
    index::{IndexOptions, IndexResult},
    info::{InfoOptions, InfoResult},
    paths::{PathLookupResult, PathsOptions, PathsResult},
    symbols::{SymbolsOptions, SymbolsResult},
};

pub use error::{EngineError, EngineResult, ErrorReport, ErrorSite};

/// Compatibility version of the workspace index contents.
pub const INDEX_FORMAT_VERSION: u32 = workspace::CURRENT_INDEX_VERSION;

/// Process-level resource counts used by resident daemon diagnostics.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EngineRuntimeSnapshot {
    pub loaded_models: usize,
    pub active_model_leases: usize,
}

/// Forwards watcher stage events into a profiling receipt. Stage-only events
/// become counters; events carrying a duration are imported as accumulated
/// timings so the receipt semantics stay honest about what was measured.
struct WatcherProfileObserver(std::sync::Arc<profiling::Profiler>);

impl zg_host_native::WatcherObserver for WatcherProfileObserver {
    fn try_record(&self, event: zg_host_native::WatcherEvent) -> bool {
        if let Some(duration_ns) = event.duration_ns {
            let count = event.counter.map_or(1, |(_, value)| value);
            self.0.record_accumulated(
                event.stage,
                std::time::Duration::from_nanos(duration_ns),
                count,
            );
        } else if let Some((name, value)) = event.counter {
            self.0.counter(name, value);
        } else {
            self.0.counter(event.stage, 1);
        }
        true
    }
}

/// Reusable zvec-grep engine. One instance may serve multiple workspaces.
#[derive(Clone, Debug)]
pub struct ZvecGrep {
    service: service::EngineService,
}

#[allow(clippy::missing_errors_doc)]
impl ZvecGrep {
    #[must_use]
    pub fn new() -> Self {
        Self {
            service: service::EngineService::new(),
        }
    }

    pub async fn context(&self, options: ContextOptions) -> EngineResult<ContextResult> {
        self.service
            .context(options)
            .await
            .map_err(|error| error.report_here())
    }

    /// Acquires and organizes checked evidence for an information need, or
    /// continues from one or more untrusted evidence references.
    ///
    /// References are reauthorized against the requested workspace and their
    /// source bytes are revalidated on every use. Dropping this future cancels
    /// direct callers; resident hosts may also provide a request-scoped signal.
    ///
    /// # Errors
    ///
    /// Returns an engine error for invalid requests, unavailable required
    /// routes, cancellation, deadline exhaustion, or incompatible workspaces.
    pub async fn retrieve(
        &self,
        request: api::retrieval::RetrievalRequest,
    ) -> EngineResult<api::retrieval::RetrievalResult> {
        if !cfg!(unix) {
            return Err(EngineError::unsupported(
                "source-grounded retrieval requires qualified no-follow file access",
            ));
        }
        Box::pin(self.service.retrieve(request))
            .await
            .map_err(|error| error.report_here())
    }

    /// Enumerates current files without reading source contents or opening an index.
    pub async fn files(&self, options: FilesOptions) -> EngineResult<FilesResult> {
        lexical::files::list(options)
            .await
            .map_err(|error| error.report_here())
    }

    /// Looks up current file paths without reading their contents or opening an index.
    pub async fn paths(&self, options: PathsOptions) -> EngineResult<PathsResult> {
        self.service
            .paths(options)
            .await
            .map_err(|error| error.report_here())
    }

    /// Resolves path-shaped queries against current file names, then literal source text.
    pub async fn lookup_path(&self, options: PathsOptions) -> EngineResult<PathLookupResult> {
        self.service
            .lookup_path(options)
            .await
            .map_err(|error| error.report_here())
    }

    /// Queries an index after a resident coordinator has completed its refresh.
    /// The caller must drain delivered watcher events and wait for indexing
    /// before each call. OS notifications still in flight are outside that
    /// guarantee. No disk freshness scan is repeated here; the request's
    /// refresh policy still controls whether an active writer may be borrowed.
    pub async fn context_after_refresh(
        &self,
        options: ContextOptions,
    ) -> EngineResult<ContextResult> {
        self.service
            .context_after_refresh(options)
            .await
            .map_err(|error| error.report_here())
    }

    /// Enumerates exact-name declarations from indexed metadata without reading
    /// source files or running a ranked full-text/vector query.
    pub async fn symbols(&self, options: SymbolsOptions) -> EngineResult<SymbolsResult> {
        self.service
            .symbols(options)
            .await
            .map_err(|error| error.report_here())
    }

    pub async fn index(&self, options: IndexOptions) -> EngineResult<IndexResult> {
        // One span for the whole operation; stage timings are imported once
        // from the finished result as accumulated values. No spans inside the
        // indexing driver: per-file spans there would distort the very
        // timings they measure and duplicate the engine's own accounting.
        let profiler = profiling::Profiler::from_env(
            "index",
            serde_json::json!({
                "operation": "index",
                "rebuild": options.rebuild,
                "root": options.root.as_deref().map(|p| p.display().to_string()),
            }),
        );
        let _operation = profiler.as_ref().map(|p| p.start("index", None));
        let result = self
            .service
            .index(options)
            .await
            .map_err(|error| error.report_here())?;
        if let Some(profiler) = &profiler {
            profiler.counter("index.files_scanned", result.files_scanned as u64);
            profiler.counter("index.entities_created", result.entities_created as u64);
            profiler.counter("index.files_failed", result.files_failed as u64);
            for entry in &result.timings {
                profiler.record_accumulated(
                    &entry.name,
                    std::time::Duration::from_micros(entry.duration_micros),
                    entry.count.unwrap_or(1),
                );
            }
        }
        Ok(result)
    }

    /// Settles deferred maintenance for an idle workspace without scanning.
    pub async fn maintain(&self, root: std::path::PathBuf) -> EngineResult<()> {
        self.service
            .maintain(root)
            .await
            .map_err(|error| error.report_here())
    }

    pub async fn info(&self, options: InfoOptions) -> EngineResult<InfoResult> {
        self.service
            .info(options)
            .await
            .map_err(|error| error.report_here())
    }

    /// Lists index model choices without loading models, downloading or writing state.
    pub async fn index_setup(
        &self,
        options: api::index::setup::IndexSetupOptions,
    ) -> EngineResult<api::index::setup::IndexSetup> {
        self.service
            .index_setup(options)
            .await
            .map_err(|error| error.report_here())
    }

    /// Watches a workspace using its saved, resolved file selection.
    /// The caller owns the returned session and schedules incremental indexing.
    pub async fn watch_workspace(
        &self,
        root: &std::path::Path,
        control: &zg_host_native::TaskControl,
    ) -> EngineResult<std::sync::Arc<dyn zg_host_native::WorkspaceWatchSessionPort>> {
        use zg_host_native::WorkspaceWatcherFactoryPort;

        let info = self
            .info(InfoOptions {
                root: Some(root.to_path_buf()),
                include_status: false,
            })
            .await?;
        info.compatibility
            .ensure_compatible()
            .map_err(|error| error.with_workspace_root(&info.root))?;
        if !info.indexed {
            return Err(EngineError::invalid_argument(
                "workspace must have an index before it can be watched",
            ));
        }
        let workspace = info
            .workspace_index
            .ok_or_else(|| EngineError::invalid_argument("workspace configuration is missing"))?;
        let root = file_selection::ScanPolicy::root_spec(&workspace.root, &workspace.scan)?;
        let factory = zg_host_native::NativeWatcherFactory::default();
        let factory = match profiling::Profiler::from_env(
            "watcher",
            serde_json::json!({"operation": "watch_workspace"}),
        ) {
            Some(profiler) => factory.with_observer(std::sync::Arc::new(WatcherProfileObserver(
                std::sync::Arc::new(profiler),
            ))),
            None => factory,
        };
        factory
            .watch(&zg_host_native::WatchRequest { root }, control)
            .await
            .map_err(pipelines::indexing::scan::map_host_error)
    }

    pub async fn drop_index(&self, options: InfoOptions) -> EngineResult<bool> {
        self.service
            .drop_index(options)
            .await
            .map_err(|error| error.report_here())
    }

    pub fn close(&self) {
        self.service.close();
    }

    /// Reuses index read handles between requests, closing them after 60 idle seconds.
    /// Workspace writes retire cached handles before opening writable storage.
    /// Repeated calls are idempotent; ordinary engine instances remain uncached.
    ///
    /// # Errors
    ///
    /// Returns an error if the engine is closed or cache maintenance cannot start.
    pub fn enable_read_session_cache(&self) -> EngineResult<()> {
        self.service
            .enable_read_session_cache()
            .map_err(|error| error.report_here())
    }

    #[must_use]
    pub fn runtime_snapshot(&self) -> EngineRuntimeSnapshot {
        self.service.runtime_snapshot()
    }
}

impl Default for ZvecGrep {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{EngineRuntimeSnapshot, ZvecGrep};

    #[test]
    fn fresh_engine_reports_an_empty_process_runtime() {
        assert_eq!(
            ZvecGrep::new().runtime_snapshot(),
            EngineRuntimeSnapshot {
                loaded_models: 0,
                active_model_leases: 0,
            }
        );
    }
}
