use std::path::Path;

use tokio_util::sync::CancellationToken;

use crate::{
    EngineError,
    api::info::{
        InfoOptions, InfoResult,
        result::{IndexCompatibility, InfoSource, WorkspaceIndexInfo, WorkspaceIndexPolicy},
    },
    domain::WorkspaceLayout,
    pipelines::indexing::clean_scan,
    storage::{IndexStore, types::WorkspaceIndexStorageOptions},
    utils::{directory_exists, resolve_directory},
    workspace::{
        CURRENT_INDEX_VERSION,
        credentials::delete_credentials_key,
        find_nearest_workspace,
        index::drop_index_storage,
        lock::{LockMode, LockWait},
        manifest::{
            ManifestState, delete_workspace_manifest, inspect_workspace_manifest,
            read_workspace_manifest,
        },
    },
};

use super::super::entry::{get_workspace_index_status, get_workspace_index_status_from_snapshot};
use super::super::freshness_probe;
use super::WorkspaceIndexService;
use super::options::{unindexed_info, workspace_suggestion};

impl WorkspaceIndexService {
    pub(in crate::pipelines) async fn workspace_needs_refresh(
        &self,
        source_root: &Path,
        layout: &WorkspaceLayout,
        wait: &LockWait<'_>,
        signal: Option<CancellationToken>,
    ) -> Result<bool, EngineError> {
        let _lock = wait
            .acquire(source_root, layout, LockMode::Shared, "context.refresh")
            .await?;
        let Some(workspace) = read_workspace_manifest(source_root, layout)? else {
            return Ok(false);
        };
        if !workspace.index_enabled() {
            return Ok(false);
        }
        // A matching sidecar can answer unchanged without opening storage. If
        // the same stat-only walk finds a changed tree, reuse its snapshot for
        // status classification; uncertain probes retain the full fallback.
        let snapshot =
            match freshness_probe::probe(&self.scanner, &workspace, layout, signal.clone()).await {
                freshness_probe::ProbeResult::Unchanged => return Ok(false),
                freshness_probe::ProbeResult::Changed(snapshot) => Some(snapshot),
                freshness_probe::ProbeResult::Unavailable => None,
            };
        let storage = IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
            storage_path: workspace.layout().index_dir().to_path_buf(),
        })?;
        let status = match snapshot {
            Some(snapshot) => {
                get_workspace_index_status_from_snapshot(&workspace, &storage, snapshot, signal)
                    .await
            }
            None => {
                get_workspace_index_status(&workspace, &storage, &self.scanner, signal, false).await
            }
        };
        let close = storage.close();
        let status = status?;
        close?;
        Ok(status.files_added > 0
            || status.files_modified > 0
            || status.files_deleted > 0
            || status.files_pending > 0
            || status.files_failed > 0)
    }

    pub(crate) async fn info(&self, options: InfoOptions) -> Result<InfoResult, EngineError> {
        let requested_root = resolve_directory(options.root.as_deref())?;
        let Some((source_root, layout)) = find_nearest_workspace(&requested_root)? else {
            return Ok(unindexed_info(
                &requested_root,
                &WorkspaceLayout::new(requested_root.join(".zvec-grep"))?,
                WorkspaceIndexPolicy::Uninitialized,
            ));
        };
        let _lock = LockWait::new(None, None)?
            .acquire(&source_root, &layout, LockMode::Shared, "info")
            .await?;
        let workspace = match inspect_workspace_manifest(&source_root, &layout)? {
            ManifestState::Current(workspace) => workspace,
            ManifestState::Missing => {
                return Ok(unindexed_info(
                    &source_root,
                    &layout,
                    WorkspaceIndexPolicy::Uninitialized,
                ));
            }
            ManifestState::RebuildRequired {
                actual_version,
                reason,
                ..
            } => {
                let mut info = unindexed_info(&source_root, &layout, WorkspaceIndexPolicy::Enabled);
                info.compatibility = IndexCompatibility::RebuildRequired {
                    actual_version,
                    expected_version: CURRENT_INDEX_VERSION,
                    reason,
                };
                info.suggestion = Some("rebuild the index with `zg --index --rebuild`".to_owned());
                return Ok(info);
            }
        };
        let metadata_indexed = workspace.index_enabled();
        let storage_exists = directory_exists(workspace.layout().index_dir())?;
        let indexed = metadata_indexed && storage_exists;
        let mut storage_error = None;
        let status = if options.include_status && indexed {
            let storage = IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
                storage_path: workspace.layout().index_dir().to_path_buf(),
            })?;
            let status =
                get_workspace_index_status(&workspace, &storage, &self.scanner, None, true).await;
            if let Err(error) = storage.verify_storage() {
                storage_error = Some(error.to_string());
            }
            let close = storage.close();
            let status = status?;
            close?;
            Some(status)
        } else {
            None
        };

        Ok(InfoResult {
            compatibility: if metadata_indexed {
                IndexCompatibility::Compatible {
                    version: CURRENT_INDEX_VERSION,
                }
            } else {
                IndexCompatibility::Unbuilt
            },
            root: source_root,
            indexed,
            index_policy: workspace.index().into(),
            home: layout.storage_dir().to_path_buf(),
            index_path: workspace.layout().index_dir().to_path_buf(),
            source: if indexed {
                InfoSource::Index
            } else {
                InfoSource::Unindexed
            },
            workspace_index: Some(WorkspaceIndexInfo::from_workspace(&workspace)),
            status,
            storage_error,
            suggestion: workspace_suggestion(&workspace, indexed),
        })
    }

    pub(crate) async fn drop_index(&self, options: &InfoOptions) -> Result<bool, EngineError> {
        let root = resolve_directory(options.root.as_deref())?;
        let layout = WorkspaceLayout::new(root.join(".zvec-grep"))?;
        if !layout.has_index_data()? {
            return Ok(false);
        }
        let _lock = LockWait::new(None, None)?
            .acquire(&root, &layout, LockMode::Exclusive, "index.drop")
            .await?;
        // Corrupt metadata must not prevent explicit cleanup.
        let has_data = layout.has_index_data()?;
        if has_data {
            clean_scan::invalidate(layout.storage_dir());
            drop_index_storage(&layout)?;
            delete_workspace_manifest(&layout)?;
            delete_credentials_key(&layout)?;
        }
        Ok(has_data)
    }
}
