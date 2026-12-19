//! Model artifact download, validation, locking, and publication.

mod cache_lock;
mod cache_paths;
mod downloader;
mod error;
mod identity;
mod inspection;
mod manifest;
mod progress;
mod publish;
mod source;

#[cfg(test)]
pub(super) use crate::models::catalog::types::ArtifactDownloadConfig;
pub(super) use crate::models::catalog::types::{
    ArtifactConfig, ArtifactSourceConfig, ArtifactSourceKind,
};
pub(super) use cache_paths::{LocalModelBackend, default_model_cache};
pub(super) use downloader::{ResolveArtifacts, resolve_model_artifacts};
pub(crate) use inspection::model_is_cached;
#[cfg(test)]
pub(super) use progress::ArtifactDownloadProgress;
pub(super) use progress::ModelDownloadProgressReporter;
pub(super) use source::ArtifactSource;
