use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    EngineError,
    domain::{IndexState, MaintenanceConfig, ScanRules, SourceRoot, Workspace, WorkspaceLayout},
    utils::{atomic_write, directory_exists, ensure_directory, reject_symlink, sync_directory},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ManifestFields {
    source_root: SourceRoot,
    scan: ScanRules,
    index_version: Option<u32>,
    storage_generation: Option<String>,
    created_time: u64,
    updated_time: u64,
    index: IndexState,
    #[serde(default)]
    maintenance_config: Option<MaintenanceConfig>,
    /// Present only once a GC-capable writer has published this manifest;
    /// accepted for schema compatibility even though reads use the layout version.
    #[serde(rename = "gcLayout")]
    _gc_layout: Option<u32>,
}

impl ManifestFields {
    fn into_workspace(
        mut self,
        source_root: &Path,
        layout: &WorkspaceLayout,
    ) -> Result<Workspace, EngineError> {
        self.source_root.set_current_path(source_root)?;
        Workspace::from_manifest(
            self.source_root,
            layout.clone(),
            self.scan,
            self.index_version,
            self.storage_generation,
            self.created_time,
            self.updated_time,
            self.index,
            self.maintenance_config,
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestHeader {
    source_root: Option<serde_json::Value>,
    index_version: Option<serde_json::Value>,
    storage_generation: Option<serde_json::Value>,
    index: Option<serde_json::Value>,
    gc_layout: Option<serde_json::Value>,
}

impl ManifestHeader {
    fn validate_source_root(
        &self,
        source_root: &Path,
        layout: &WorkspaceLayout,
    ) -> Result<(), EngineError> {
        let mut source: SourceRoot =
            serde_json::from_value(self.source_root.clone().unwrap_or(serde_json::Value::Null))
                .map_err(|error| {
                    rebuild_required(format!(
                        "invalid workspace manifest '{}': {error}",
                        layout.manifest_path().display(),
                    ))
                    .with_workspace_root(source_root)
                })?;
        source.set_current_path(source_root)
    }

    fn version(&self) -> Option<u32> {
        self.index_version
            .as_ref()
            .and_then(serde_json::Value::as_u64)
            .and_then(|version| u32::try_from(version).ok())
    }

    fn gc_layout(&self) -> Option<u32> {
        self.gc_layout
            .as_ref()
            .and_then(serde_json::Value::as_u64)
            .and_then(|layout| u32::try_from(layout).ok())
    }

    fn compatibility_error(&self) -> Option<String> {
        if let Some(layout) = self.gc_layout() {
            if layout > super::GC_LAYOUT_VERSION {
                return Some(gc_layout_mismatch(layout));
            }
        }
        let unbuilt = self.index_version.is_none()
            && self.storage_generation.is_none()
            && matches!(
                self.index
                    .as_ref()
                    .and_then(|index| index["state"].as_str()),
                Some("disabled" | "uninitialized")
            );
        (!unbuilt && self.version() != Some(super::CURRENT_INDEX_VERSION))
            .then(|| version_mismatch(self.version()))
    }
}

#[derive(Debug)]
pub(crate) enum ManifestState {
    Missing,
    Current(Box<Workspace>),
    RebuildRequired {
        source_root: PathBuf,
        actual_version: Option<u32>,
        reason: String,
    },
}

impl ManifestState {
    /// Explicit rebuild uses readable settings without migrating incompatible data.
    pub(crate) fn into_workspace(self, rebuild: bool) -> Result<Option<Workspace>, EngineError> {
        match self {
            Self::Missing => Ok(None),
            Self::Current(manifest) => Ok(Some(*manifest)),
            Self::RebuildRequired { .. } if rebuild => Ok(None),
            Self::RebuildRequired {
                source_root,
                reason,
                ..
            } => Err(rebuild_required(reason).with_workspace_root(&source_root)),
        }
    }
}

pub(crate) fn require_current_index_version(version: Option<u32>) -> Result<(), EngineError> {
    if version != Some(super::CURRENT_INDEX_VERSION) {
        return Err(rebuild_required(version_mismatch(version)));
    }
    Ok(())
}

fn gc_layout_mismatch(layout: u32) -> String {
    format!(
        "index GC layout v{layout} is newer than this binary supports (v{}); upgrade zvec-grep",
        super::GC_LAYOUT_VERSION,
    )
}

fn version_mismatch(version: Option<u32>) -> String {
    let actual = version.map_or_else(|| "missing".to_owned(), |value| value.to_string());
    format!(
        "unsupported index version {actual}; expected {}",
        super::CURRENT_INDEX_VERSION,
    )
}

fn rebuild_required(reason: impl std::fmt::Display) -> EngineError {
    EngineError::index_incompatible(reason.to_string())
}

pub(crate) fn inspect_workspace_manifest(
    source_root: &Path,
    layout: &WorkspaceLayout,
) -> Result<ManifestState, EngineError> {
    let Some(bytes) = read_manifest_bytes(layout)? else {
        if directory_exists(layout.index_dir())? && !layout.has_build_record()? {
            return Ok(ManifestState::RebuildRequired {
                source_root: source_root.to_path_buf(),
                actual_version: None,
                reason: format!(
                    "workspace index '{}' has no manifest",
                    layout.index_dir().display(),
                ),
            });
        }
        return Ok(ManifestState::Missing);
    };
    inspect_workspace_manifest_bytes(source_root, layout, &bytes)
}

fn inspect_workspace_manifest_bytes(
    source_root: &Path,
    layout: &WorkspaceLayout,
    bytes: &[u8],
) -> Result<ManifestState, EngineError> {
    let header: ManifestHeader = match serde_json::from_slice(bytes) {
        Ok(header) => header,
        Err(error) => {
            return Ok(ManifestState::RebuildRequired {
                source_root: source_root.to_path_buf(),
                actual_version: None,
                reason: format!(
                    "invalid workspace manifest '{}': {error}",
                    layout.manifest_path().display()
                ),
            });
        }
    };
    let version = header.version();
    if let Some(reason) = header.compatibility_error() {
        return Ok(ManifestState::RebuildRequired {
            source_root: source_root.to_path_buf(),
            actual_version: version,
            reason: format!(
                "workspace manifest '{}': {reason}",
                layout.manifest_path().display()
            ),
        });
    }
    let fields: ManifestFields = match serde_json::from_slice(bytes) {
        Ok(fields) => fields,
        Err(error) => {
            return Ok(ManifestState::RebuildRequired {
                source_root: source_root.to_path_buf(),
                actual_version: version,
                reason: format!(
                    "invalid workspace manifest '{}': {error}",
                    layout.manifest_path().display()
                ),
            });
        }
    };
    let workspace = match fields.into_workspace(source_root, layout) {
        Ok(workspace) => workspace,
        Err(error) if error.code() != EngineError::INVALID_ARGUMENT => return Err(error),
        Err(error) => {
            return Ok(ManifestState::RebuildRequired {
                source_root: source_root.to_path_buf(),
                actual_version: version,
                reason: format!(
                    "invalid workspace manifest '{}': {error}",
                    layout.manifest_path().display()
                ),
            });
        }
    };
    Ok(ManifestState::Current(Box::new(workspace)))
}

/// Whether these exact manifest bytes describe a currently readable indexed
/// generation. Used when a rebuild considers admitting readers to its old
/// published generation; corrupt or incompatible metadata fails closed.
pub(crate) fn is_readable_published_index_manifest(
    source_root: &Path,
    layout: &WorkspaceLayout,
    bytes: &[u8],
) -> bool {
    matches!(
        inspect_workspace_manifest_bytes(source_root, layout, bytes),
        Ok(ManifestState::Current(workspace)) if workspace.index_enabled()
    )
}

pub(super) fn require_compatible_manifest(
    source_root: &Path,
    layout: &WorkspaceLayout,
) -> Result<(), EngineError> {
    if let Some(bytes) = read_manifest_bytes(layout)? {
        let header: ManifestHeader = match serde_json::from_slice(&bytes) {
            Ok(header) => header,
            Err(error) => {
                return Err(rebuild_required(format!(
                    "invalid workspace manifest '{}': {error}",
                    layout.manifest_path().display()
                ))
                .with_workspace_root(source_root));
            }
        };
        if let Some(reason) = header.compatibility_error() {
            return Err(rebuild_required(format!(
                "workspace manifest '{}': {reason}",
                layout.manifest_path().display()
            ))
            .with_workspace_root(source_root));
        }
        header.validate_source_root(source_root, layout)?;
    }
    Ok(())
}

fn read_manifest_bytes(layout: &WorkspaceLayout) -> Result<Option<Vec<u8>>, EngineError> {
    let path = layout.manifest_path();
    reject_symlink(path)?;
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(manifest_io("read", path, &error)),
    }
}

pub(crate) fn read_workspace_manifest(
    source_root: &Path,
    layout: &WorkspaceLayout,
) -> Result<Option<Workspace>, EngineError> {
    inspect_workspace_manifest(source_root, layout)?.into_workspace(false)
}

/// Envelope that advertises the mandatory GC layout, so older binaries fail
/// closed instead of silently opening a workspace with different maintenance semantics.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ManifestWriter<'a> {
    #[serde(flatten)]
    manifest: &'a Workspace,
    #[serde(skip_serializing_if = "Option::is_none")]
    gc_layout: Option<u32>,
}

pub(crate) fn write_workspace_manifest(
    path: &Path,
    manifest: &Workspace,
) -> Result<(), EngineError> {
    // GC is mandatory for indexed workspaces. Publish the layout marker on all
    // current writes and never let a rewrite downgrade a workspace for old binaries.
    let requested = manifest.index_enabled().then_some(super::GC_LAYOUT_VERSION);
    let existing = existing_gc_layout(path);
    let gc_layout = match (existing, requested) {
        (Some(existing), Some(requested)) => Some(existing.max(requested)),
        (Some(existing), None) => Some(existing),
        (None, Some(requested)) => Some(requested),
        (None, None) => None,
    };
    write_workspace_manifest_with_gc_layout(path, manifest, gc_layout)
}

fn existing_gc_layout(path: &Path) -> Option<u32> {
    let bytes = fs::read(path).ok()?;
    let header: ManifestHeader = serde_json::from_slice(&bytes).ok()?;
    header.gc_layout()
}

fn write_workspace_manifest_with_gc_layout(
    path: &Path,
    manifest: &Workspace,
    gc_layout: Option<u32>,
) -> Result<(), EngineError> {
    if manifest.index_enabled() {
        require_current_index_version(manifest.index_version())
            .map_err(|error| error.with_workspace_root(manifest.source_root()))?;
    }
    let parent_dir = manifest_home(path)?;
    ensure_directory(parent_dir)?;
    let mut bytes = serde_json::to_vec_pretty(&ManifestWriter {
        manifest,
        gc_layout,
    })
    .map_err(|error| {
        EngineError::internal(format!("failed to encode workspace manifest: {error}"))
    })?;
    bytes.push(b'\n');
    atomic_write(path, &bytes)?;
    if parent_dir.file_name().is_some() {
        sync_directory(parent_dir.parent().unwrap_or(parent_dir))?;
    }
    Ok(())
}

pub(crate) fn delete_workspace_manifest(layout: &WorkspaceLayout) -> Result<(), EngineError> {
    let path = layout.manifest_path();
    reject_symlink(path)?;
    match fs::remove_file(path) {
        Ok(()) => sync_directory(layout.storage_dir()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(manifest_io("delete", path, &error)),
    }
}

fn manifest_home(path: &Path) -> Result<&Path, EngineError> {
    path.parent()
        .ok_or_else(|| invalid_manifest("manifest path must have a parent directory"))
}

#[track_caller]
fn invalid_manifest(message: impl Into<String>) -> EngineError {
    EngineError::storage_failure(format!("invalid workspace manifest: {}", message.into()))
}

#[track_caller]
fn manifest_io(operation: &str, path: &Path, error: &std::io::Error) -> EngineError {
    EngineError::from_io(
        format!(
            "failed to {operation} workspace manifest {}",
            path.display()
        ),
        error,
    )
}

#[cfg(test)]
mod tests;
