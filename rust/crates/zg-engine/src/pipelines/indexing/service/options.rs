use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    EngineError,
    api::{
        index::IndexOptions,
        info::{
            InfoResult,
            result::{IndexCompatibility, InfoSource, WorkspaceIndexPolicy},
        },
    },
    domain::{
        IndexState, Workspace, WorkspaceLayout,
        model::{EncryptedApiKey, ModelConfig},
    },
    models::ModelRuntimeLease,
    workspace::credentials::encrypt_api_key,
};

pub(super) fn resolve_scan(
    existing: Option<&crate::domain::ScanRules>,
    options: &IndexOptions,
) -> Result<crate::domain::ScanRules, EngineError> {
    let scan = if options.reset_paths {
        crate::domain::ScanRules::default()
    } else {
        existing.cloned().unwrap_or_default()
    };
    options.scan.apply(&scan)
}

pub(super) fn saved_embedding_config(
    layout: &WorkspaceLayout,
    existing: Option<&Workspace>,
    options: &IndexOptions,
    model: &ModelRuntimeLease,
) -> Result<ModelConfig<EncryptedApiKey>, EngineError> {
    let reference = model.info().model().reference();
    let mut stored = existing
        .and_then(|workspace| {
            workspace
                .index()
                .descriptor()
                .and_then(|index| index.embedding_configs().get(&reference))
                .cloned()
        })
        .unwrap_or_default();
    if model.info().model().provider() == "local" {
        // Persist the device that actually acquired the runtime, not the raw
        // Auto refresh request, so an index remains device-bound.
        stored.device = model
            .device()
            .or(options.device)
            .or_else(|| options.embedding.as_ref().map(|embedding| embedding.device))
            .or(stored.device);
        stored.cache_dir = options
            .model_cache
            .clone()
            .or_else(|| {
                options
                    .embedding
                    .as_ref()
                    .and_then(|embedding| embedding.cache_dir.clone())
            })
            .or(stored.cache_dir);
        return Ok(stored);
    }
    stored.endpoint = model
        .configured_endpoint()
        .map(str::to_owned)
        .or(stored.endpoint);
    if let Some(key) = options.api_key.as_deref() {
        stored.api_key = Some(encrypt_api_key(layout, &reference, key)?);
    }
    Ok(stored)
}

pub(super) fn unindexed_info(
    source_root: &Path,
    layout: &WorkspaceLayout,
    policy: WorkspaceIndexPolicy,
) -> InfoResult {
    InfoResult {
        compatibility: IndexCompatibility::Unbuilt,
        root: source_root.to_path_buf(),
        indexed: false,
        index_policy: policy,
        home: layout.storage_dir().to_path_buf(),
        index_path: layout.index_dir().to_path_buf(),
        source: InfoSource::Unindexed,
        workspace_index: None,
        status: None,
        storage_error: None,
        suggestion: Some("run zg --index to create a workspace index".to_owned()),
    }
}

pub(super) fn workspace_suggestion(workspace: &Workspace, indexed: bool) -> Option<String> {
    if workspace.index() == &IndexState::Disabled {
        Some("indexing is disabled for this workspace".to_owned())
    } else if !indexed {
        Some("workspace manifest exists but index storage is missing".to_owned())
    } else {
        None
    }
}

pub(super) fn epoch_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().try_into().unwrap_or(u64::MAX)
        })
}
