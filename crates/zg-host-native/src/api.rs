use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::HostError;

/// Selection decisions supplied by the engine, shared by scanning and watching.
pub trait PathPolicy: Send + Sync + fmt::Debug {
    /// Whether a candidate file belongs in discovery.
    ///
    /// # Errors
    /// Returns an error when selection rules cannot be evaluated.
    fn includes_file(&self, absolute_path: &Path) -> Result<bool, HostError>;

    /// Whether a direct child file of an already-selected scan directory
    /// belongs in discovery. The default preserves callers that only implement
    /// `includes_file`; directory policies may reuse the parent decision.
    ///
    /// # Errors
    /// Returns an error when selection rules cannot be evaluated.
    fn includes_file_in_directory(
        &self,
        _directory: &Path,
        absolute_path: &Path,
    ) -> Result<bool, HostError> {
        self.includes_file(absolute_path)
    }

    /// Whether traversal or watch registration may enter a directory.
    ///
    /// # Errors
    /// Returns an error when selection rules cannot be evaluated.
    fn can_descend(&self, absolute_path: &Path) -> Result<bool, HostError>;

    /// Whether a directory can be descended into during a scan that observes
    /// its entries immediately afterwards. Implementations may defer ignore-file
    /// control discovery until `note_directory_entries`.
    fn can_descend_for_scan(&self, absolute_path: &Path) -> Result<bool, HostError> {
        self.can_descend(absolute_path)
    }

    /// Record directory entries already read by a scan so policies can avoid
    /// probing for ignore files that do not exist.
    fn note_directory_entries(
        &self,
        _directory: &Path,
        _entries: &[std::fs::DirEntry],
    ) -> Result<(), HostError> {
        Ok(())
    }

    /// Invalidate changed selection rules and return a root-relative rescan scope.
    ///
    /// # Errors
    /// Returns an error when changed rules cannot be reloaded.
    fn control_file_changed(&self, _absolute_path: &Path) -> Result<Option<PathBuf>, HostError> {
        Ok(None)
    }

    /// Rule files that must remain observable, including files outside the root.
    fn control_paths(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Discard cached rules when event loss or reconciliation requires a fresh view.
    ///
    /// # Errors
    /// Returns an error when the policy cannot invalidate its cached state.
    fn invalidate(&self) -> Result<(), HostError> {
        Ok(())
    }
}

/// A policy for callers that do not need path filtering.
#[derive(Clone, Copy, Debug, Default)]
pub struct AllowAllPaths;

impl PathPolicy for AllowAllPaths {
    fn includes_file(&self, _absolute_path: &Path) -> Result<bool, HostError> {
        Ok(true)
    }

    fn can_descend(&self, _absolute_path: &Path) -> Result<bool, HostError> {
        Ok(true)
    }
}

#[derive(Clone, Debug)]
pub struct RootSpec {
    pub path: PathBuf,
    pub recursive: bool,
    pub follow: bool,
    pub max_depth: Option<usize>,
    pub max_file_size_bytes: Option<u64>,
    pub policy: Arc<dyn PathPolicy>,
}

impl RootSpec {
    #[must_use]
    pub fn new(path: PathBuf, policy: Arc<dyn PathPolicy>) -> Self {
        Self {
            path,
            recursive: true,
            follow: false,
            max_depth: None,
            max_file_size_bytes: None,
            policy,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SkippedFile {
    pub path: PathBuf,
    pub reason: SkippedFileReason,
    pub size_bytes: Option<u64>,
    pub limit_bytes: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkippedFileReason {
    Empty,
    TooLarge,
    Unsupported,
    Binary,
}

/// Cancellation and deadline state for scanner and watcher operations.
#[derive(Clone)]
pub struct TaskControl {
    pub cancellation: CancellationToken,
    pub deadline: Option<Instant>,
}

impl TaskControl {
    #[must_use]
    pub fn new(cancellation: CancellationToken) -> Self {
        Self {
            cancellation,
            deadline: None,
        }
    }
}

impl Default for TaskControl {
    fn default() -> Self {
        Self::new(CancellationToken::new())
    }
}

impl fmt::Debug for TaskControl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskControl")
            .field("cancelled", &self.cancellation.is_cancelled())
            .field("deadline", &self.deadline)
            .finish()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScanRequest {
    pub roots: Vec<RootSpec>,
    /// Absolute file or directory paths that bound discovery within `roots`.
    /// An empty list scans every configured root.
    pub scope_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredFile {
    pub root: PathBuf,
    pub relative_path: PathBuf,
    pub size_bytes: u64,
    pub modified_epoch_ms: Option<u64>,
    pub source_fingerprint: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SkippedByReason {
    pub empty: usize,
    pub too_large: usize,
    pub unsupported: usize,
    pub binary: usize,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScanDiagnostics {
    pub skipped_files: usize,
    pub skipped_by_reason: SkippedByReason,
    /// Bounded diagnostic samples; production scanners retain at most 20.
    pub skipped_samples: Vec<SkippedFile>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScanSnapshot {
    pub files: Vec<DiscoveredFile>,
    pub diagnostics: ScanDiagnostics,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReadBatchRequest {
    pub files: Vec<DiscoveredFile>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceFile {
    pub root: PathBuf,
    pub relative_path: PathBuf,
    pub bytes: Vec<u8>,
    pub source_fingerprint: String,
}

/// Borrowed view of one source read while a batch visitor is running.
///
/// The byte buffer is reused by the scanner after the visitor returns, so a
/// visitor must finish all source-dependent work synchronously and retain only
/// owned results.
pub struct SourceReadView<'source> {
    pub root: &'source Path,
    pub relative_path: &'source Path,
    pub bytes: &'source mut Vec<u8>,
    pub source_fingerprint: &'source str,
    /// Time spent reading and validating this file, excluding scanner-slot
    /// wait and downstream visitor work.
    pub read_elapsed: Duration,
}

impl SourceReadView<'_> {
    /// Clear source contents and release unusually large buffers before a
    /// visitor waits on downstream backpressure. Typical small-file buffers
    /// remain reusable; retained scratch is bounded to 1 MiB.
    pub fn clear_reusable_buffer(&mut self) {
        self.bytes.clear();
        if self.bytes.capacity() > REUSABLE_SOURCE_BUFFER_LIMIT_BYTES {
            *self.bytes = Vec::new();
        }
    }
}

pub const REUSABLE_SOURCE_BUFFER_LIMIT_BYTES: usize = 1024 * 1024;

/// Synchronous per-file consumer invoked on a blocking worker by
/// [`WorkspaceScannerPort::visit_batch`].
pub trait SourceBatchVisitor: Send + 'static {
    /// Consume a source before the scanner reuses its byte buffer.
    ///
    /// # Errors
    ///
    /// Returns the first host error from consuming or persisting the source.
    fn visit_source(
        &mut self,
        requested: &DiscoveredFile,
        source: SourceReadView<'_>,
    ) -> Result<(), HostError>;

    /// Report a read failure for one file and continue the batch if possible.
    ///
    /// # Errors
    ///
    /// Returns the first host error from recording the failure.
    fn visit_error(
        &mut self,
        requested: &DiscoveredFile,
        error: HostError,
        read_elapsed: Duration,
    ) -> Result<(), HostError>;

    /// Called after every requested file produced one source or error event.
    ///
    /// # Errors
    ///
    /// Returns the first host error from finalizing the batch.
    fn finish(&mut self) -> Result<(), HostError> {
        Ok(())
    }
}

enum SourceVisitItem {
    Source(DiscoveredFile, SourceFile),
    Error(DiscoveredFile, HostError),
}

fn ordered_source_items(
    requested: &[DiscoveredFile],
    sources: Vec<SourceFile>,
) -> Result<Vec<SourceVisitItem>, HostError> {
    let mut by_key = std::collections::HashMap::with_capacity(sources.len());
    for source in sources {
        by_key.insert((source.root.clone(), source.relative_path.clone()), source);
    }
    let mut items = Vec::with_capacity(requested.len());
    for file in requested {
        match by_key.remove(&(file.root.clone(), file.relative_path.clone())) {
            Some(source) => items.push(SourceVisitItem::Source(file.clone(), source)),
            None => items.push(SourceVisitItem::Error(
                file.clone(),
                HostError::internal(format!(
                    "scanner returned no source for {}",
                    file.relative_path.display()
                )),
            )),
        }
    }
    if !by_key.is_empty() {
        return Err(HostError::internal(
            "scanner returned sources outside the requested batch",
        ));
    }
    Ok(items)
}

fn is_control_termination(error: &HostError) -> bool {
    matches!(
        error,
        HostError::Cancelled { .. } | HostError::DeadlineExceeded { .. }
    )
}

/// Metadata-first workspace discovery and bounded source reads.
///
/// Discovery must not read complete file contents. Callers compare the source
/// fingerprints with indexed file state, then request bytes only for files
/// that need extraction.
#[async_trait]
pub trait WorkspaceScannerPort: Send + Sync {
    async fn discover(
        &self,
        request: &ScanRequest,
        control: &TaskControl,
    ) -> Result<ScanSnapshot, HostError>;

    /// Discover the same paths, sizes, modification times and diagnostics while
    /// allowing implementations to skip per-file source fingerprints. When skipped,
    /// `DiscoveredFile::source_fingerprint` is empty and callers must not use it.
    /// The compatibility default keeps existing implementations unchanged.
    async fn discover_without_fingerprints(
        &self,
        request: &ScanRequest,
        control: &TaskControl,
    ) -> Result<ScanSnapshot, HostError> {
        self.discover(request, control).await
    }

    async fn read_batch(
        &self,
        request: &ReadBatchRequest,
        control: &TaskControl,
    ) -> Result<Vec<SourceFile>, HostError>;

    /// Read and visit each source on a blocking worker, never on a Tokio
    /// runtime worker. Production scanners should override this to stream
    /// files and reuse one source buffer. The default compatibility adapter
    /// materializes `read_batch` results before invoking the visitor.
    async fn visit_batch(
        &self,
        request: &ReadBatchRequest,
        control: &TaskControl,
        mut visitor: Box<dyn SourceBatchVisitor>,
    ) -> Result<(), HostError> {
        let requested = request.files.clone();
        let items = match self.read_batch(request, control).await {
            Ok(sources) => ordered_source_items(&requested, sources)?,
            Err(error) if is_control_termination(&error) => return Err(error),
            Err(_) => {
                // Preserve the old all-or-nothing batch fallback: isolate read
                // failures per file before invoking the synchronous consumer.
                let mut items = Vec::with_capacity(requested.len());
                for file in &requested {
                    let one = ReadBatchRequest {
                        files: vec![file.clone()],
                    };
                    match self.read_batch(&one, control).await {
                        Ok(mut sources) if sources.len() == 1 => {
                            items.push(SourceVisitItem::Source(file.clone(), sources.remove(0)));
                        }
                        Ok(_) => items.push(SourceVisitItem::Error(
                            file.clone(),
                            HostError::internal(format!(
                                "scanner returned an invalid source count for {}",
                                file.relative_path.display()
                            )),
                        )),
                        Err(error) if is_control_termination(&error) => return Err(error),
                        Err(error) => items.push(SourceVisitItem::Error(file.clone(), error)),
                    }
                }
                items
            }
        };
        tokio::task::spawn_blocking(move || {
            for item in items {
                match item {
                    SourceVisitItem::Source(requested, mut source) => visitor.visit_source(
                        &requested,
                        SourceReadView {
                            root: &source.root,
                            relative_path: &source.relative_path,
                            bytes: &mut source.bytes,
                            source_fingerprint: &source.source_fingerprint,
                            read_elapsed: Duration::ZERO,
                        },
                    )?,
                    SourceVisitItem::Error(requested, error) => {
                        visitor.visit_error(&requested, error, Duration::ZERO)?;
                    }
                }
            }
            visitor.finish()
        })
        .await
        .map_err(|error| HostError::internal(format!("source visitor worker failed: {error}")))?
    }
}

#[derive(Clone, Debug)]
pub struct WatchRequest {
    pub root: RootSpec,
}

/// Normalized changes relative to the watched root.
///
/// Carries the serde shape the engine's API also uses (`kind`/`path`
/// adjacently tagged), so this is the single definition both sides share.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "path")]
pub enum WorkspaceChange {
    Upsert(PathBuf),
    Delete(PathBuf),
    RescanDirectory(PathBuf),
    DeletePrefix(PathBuf),
    Rescan,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorkspaceChangeBatch {
    pub changes: Vec<WorkspaceChange>,
}

/// Creates one resident watch session for a workspace root.
#[async_trait]
pub trait WorkspaceWatcherFactoryPort: Send + Sync {
    async fn watch(
        &self,
        request: &WatchRequest,
        control: &TaskControl,
    ) -> Result<Arc<dyn WorkspaceWatchSessionPort>, HostError>;
}

/// A daemon-owned watch session.
///
/// Native file rename events are normalized into Delete plus Upsert. Directory
/// changes retain their scope through `RescanDirectory` or `DeletePrefix`.
/// Native queue overflow and watcher recovery are normalized into one Rescan.
#[async_trait]
pub trait WorkspaceWatchSessionPort: Send + Sync {
    /// Publishes pending changes before returning. Backends may request a full rescan.
    async fn flush(&self) -> Result<(), HostError> {
        Ok(())
    }

    /// Publishes events already delivered by the backend without requesting a scan
    /// merely because a reader is waiting. Conservative backends may use `flush`.
    async fn flush_pending(&self) -> Result<(), HostError> {
        self.flush().await
    }

    async fn next_changes(&self, control: &TaskControl) -> Result<WorkspaceChangeBatch, HostError>;

    async fn close(&self) -> Result<(), HostError>;
}
