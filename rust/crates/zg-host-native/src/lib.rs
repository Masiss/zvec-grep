//! Native filesystem scanner and watcher adapters.

mod api;
mod change_set;
mod error;
mod scanner;
mod watcher;

pub use api::{
    AllowAllPaths, DiscoveredFile, PathPolicy, REUSABLE_SOURCE_BUFFER_LIMIT_BYTES,
    ReadBatchRequest, RootSpec, ScanDiagnostics, ScanRequest, ScanSnapshot, SkippedByReason,
    SkippedFile, SkippedFileReason, SourceBatchVisitor, SourceFile, SourceReadView, TaskControl,
    WatchRequest, WorkspaceChange, WorkspaceChangeBatch, WorkspaceScannerPort,
    WorkspaceWatchSessionPort, WorkspaceWatcherFactoryPort,
};
pub use error::{HostError, HostErrorSite};
pub use scanner::NativeScanner;
pub use watcher::{NativeWatcherConfig, NativeWatcherFactory, WatcherEvent, WatcherObserver};
