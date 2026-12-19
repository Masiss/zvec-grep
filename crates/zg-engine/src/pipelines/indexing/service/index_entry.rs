use std::{collections::BTreeMap, path::Path};

use tokio_util::sync::CancellationToken;

use crate::{
    EngineError,
    api::index::{IndexOptions, progress::IndexProgress},
    domain::{IndexDescriptor, IndexState, MaintenanceConfig, Workspace, WorkspaceLayout},
    models::{ModelError, ModelRuntimeLease, ModelRuntimeManager, resolve_index_concurrency},
    pipelines::indexing::clean_scan,
    storage::{IndexStore, types::WorkspaceIndexStorageOptions},
    workspace::{
        CURRENT_INDEX_VERSION,
        credentials::decrypt_api_key,
        index::publish_build,
        manifest::{inspect_workspace_manifest, write_workspace_manifest},
    },
};

use super::models::{IndexModels, acquire_index_models, embedding_reference};
use super::options::{epoch_millis, saved_embedding_config};

pub(super) fn acquire_compatible_index_models(
    models: &ModelRuntimeManager,
    existing: Option<&Workspace>,
    options: &IndexOptions,
    rebuilding: bool,
) -> Result<IndexModels, EngineError> {
    let acquired = acquire_index_models(models, existing, options)?;
    if !rebuilding
        && let Some(previous) = existing.and_then(|workspace| workspace.index().descriptor())
    {
        previous
            .ensure_index_compatible(&acquired.descriptor)
            .map_err(|error| error.with_help("Rebuild the index with `zg --index --rebuild`."))?;
    }
    Ok(acquired)
}

pub(super) fn prepare_index_options(
    options: &mut IndexOptions,
    existing: Option<&Workspace>,
) -> Result<(), EngineError> {
    if options.reset_paths || options.scan != crate::api::index::options::ScanRulesUpdate::default()
    {
        // A changed selection can admit files outside a watcher's narrow change scope.
        options.changes.clear();
    }
    // Resolve at the shared index boundary; query runtimes never read these overrides.
    options.embedding_concurrency = resolve_index_concurrency(
        &embedding_reference(existing, options.embedding.as_ref())?,
        options.embedding_concurrency,
    )
    .map_err(ModelError::into_engine_error)?;
    Ok(())
}

pub(super) fn publish_index_state(
    mut workspace: Workspace,
    rebuilding: bool,
    now: u64,
    source_root: &Path,
    clean_scan_eligible: bool,
    options: &IndexOptions,
    source_before_pipeline: Option<&str>,
) -> Result<(), EngineError> {
    if rebuilding {
        publish_build(workspace, now)?;
    } else {
        workspace.record_update(now);
        write_workspace_manifest(workspace.layout().manifest_path(), &workspace)?;
        if clean_scan_eligible {
            clean_scan::publish(
                workspace.layout().storage_dir(),
                source_root,
                workspace.layout().index_dir(),
                &workspace,
                options,
                source_before_pipeline,
                options.signal.as_ref(),
            );
        }
    }
    Ok(())
}

/// Compares the workspace that this pass would publish with the active manifest,
/// ignoring the timestamps that only record when a publication happened.
/// Compares what this pass would publish with the active manifest.
///
/// Credentials are re-encrypted with a fresh nonce on every pass, so the stored
/// ciphertext never compares equal; the plaintext is compared instead. Any
/// difference (including a rotated key) keeps the full publication path.
pub(super) fn manifest_state_matches(
    workspace: &Workspace,
    existing: Option<&Workspace>,
    layout: &WorkspaceLayout,
) -> bool {
    let Some(existing) = existing else {
        return false;
    };
    workspace.index_version() == existing.index_version()
        && workspace.storage_generation() == existing.storage_generation()
        && workspace.scan() == existing.scan()
        && workspace.source_root() == existing.source_root()
        && match (workspace.index(), existing.index()) {
            (crate::domain::IndexState::Disabled, crate::domain::IndexState::Disabled) => true,
            (
                crate::domain::IndexState::Enabled(current),
                crate::domain::IndexState::Enabled(active),
            ) => {
                current.default_embedding_model() == active.default_embedding_model()
                    && current.embedding_routes() == active.embedding_routes()
                    && current.fts() == active.fts()
                    && model_configs_match(
                        current.embedding_configs(),
                        active.embedding_configs(),
                        layout,
                    )
            }
            _ => false,
        }
}

pub(super) fn model_configs_match(
    current: &std::collections::BTreeMap<
        String,
        crate::domain::model::ModelConfig<crate::domain::model::EncryptedApiKey>,
    >,
    active: &std::collections::BTreeMap<
        String,
        crate::domain::model::ModelConfig<crate::domain::model::EncryptedApiKey>,
    >,
    layout: &WorkspaceLayout,
) -> bool {
    if current.len() != active.len() {
        return false;
    }
    current.iter().all(|(reference, left)| {
        let Some(right) = active.get(reference) else {
            return false;
        };
        left.endpoint == right.endpoint
            && left.device == right.device
            && left.cache_dir == right.cache_dir
            && match (&left.api_key, &right.api_key) {
                (None, None) => true,
                (Some(left), Some(right)) => {
                    let (Ok(left), Ok(right)) = (
                        decrypt_api_key(left, layout, reference),
                        decrypt_api_key(right, layout, reference),
                    ) else {
                        return false;
                    };
                    left == right
                }
                _ => false,
            }
    })
}

pub(super) fn report_index_completion(options: &IndexOptions, completed: Option<IndexProgress>) {
    if let (Some(reporter), Some(progress)) = (&options.on_progress, completed) {
        reporter.report(progress);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StoredIndexProbe {
    Verified,
    Unusable,
    Indeterminate,
}

/// Read-only check of a stored index. Only a fully successful verify+close
/// produces a trust record; recognized corruption requests a rebuild, while
/// unrelated I/O/lease failures preserve the previous fallback behavior but
/// remain untrusted so the probe is retried next time.
pub(super) fn stored_index_probe(layout: &WorkspaceLayout) -> StoredIndexProbe {
    let index_dir = layout.index_dir();
    if !index_dir.is_dir() {
        return StoredIndexProbe::Indeterminate;
    }
    let storage = match IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
        storage_path: index_dir.to_path_buf(),
    }) {
        Ok(storage) => storage,
        Err(error) => {
            return if crate::storage::zvec::is_unusable_index(&error.to_string()) {
                StoredIndexProbe::Unusable
            } else {
                StoredIndexProbe::Indeterminate
            };
        }
    };
    let verification = storage.verify_storage();
    let close = storage.close();
    match verification {
        Err(error) if crate::storage::zvec::is_unusable_index(&error.to_string()) => {
            StoredIndexProbe::Unusable
        }
        Err(_) => StoredIndexProbe::Indeterminate,
        Ok(()) => match close {
            Ok(()) => StoredIndexProbe::Verified,
            Err(error) if crate::storage::zvec::is_unusable_index(&error.to_string()) => {
                StoredIndexProbe::Unusable
            }
            Err(_) => StoredIndexProbe::Indeterminate,
        },
    }
}

pub(super) fn load_index_workspace(
    root: &Path,
    layout: &WorkspaceLayout,
    options: &IndexOptions,
) -> Result<Option<Workspace>, EngineError> {
    let existing = inspect_workspace_manifest(root, layout)?.into_workspace(options.rebuild)?;
    // Recheck after admission: a queued refresh must not become a first build.
    if options.require_existing_index && !existing.as_ref().is_some_and(Workspace::index_enabled) {
        return Err(missing_refresh_index(root));
    }
    Ok(existing)
}

pub(super) fn missing_refresh_index(root: &Path) -> EngineError {
    EngineError::not_found(format!(
        "No index found in {}. Run `zg --index --embedding <model>` to build it before refreshing.",
        root.display()
    ))
}

pub(super) fn prepare_workspace_index(
    models: &ModelRuntimeManager,
    source_root: &Path,
    layout: &WorkspaceLayout,
    existing: Option<&Workspace>,
    options: &mut IndexOptions,
    scan: crate::domain::ScanRules,
    rebuilding: bool,
) -> Result<(Workspace, Vec<ModelRuntimeLease>), EngineError> {
    prepare_index_options(options, existing)?;
    if options
        .signal
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        clean_scan::invalidate(layout.storage_dir());
        return Err(EngineError::cancelled(
            "indexing was cancelled before model preparation",
        ));
    }
    let IndexModels {
        runtimes: acquired,
        descriptor,
    } = acquire_compatible_index_models(models, existing, options, rebuilding)?;
    let workspace = index_workspace_state(
        source_root,
        layout,
        existing,
        options,
        &acquired,
        &descriptor,
        scan,
        rebuilding,
    )?;
    Ok((workspace, acquired))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn index_workspace_state(
    source_root: &Path,
    layout: &WorkspaceLayout,
    active: Option<&Workspace>,
    options: &IndexOptions,
    models: &[ModelRuntimeLease],
    descriptor: &IndexDescriptor,
    scan: crate::domain::ScanRules,
    rebuilding: bool,
) -> Result<Workspace, EngineError> {
    let generation = if rebuilding {
        uuid::Uuid::new_v4().to_string()
    } else {
        active
            .and_then(Workspace::storage_generation)
            .expect("existing index generation")
            .to_owned()
    };
    let now = epoch_millis();
    let configs = models
        .iter()
        .map(|model| {
            Ok((
                model.info().model().reference(),
                saved_embedding_config(layout, active, options, model)?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>, EngineError>>()?;
    let descriptor = IndexDescriptor::new(
        descriptor.default_embedding_model().clone(),
        descriptor.embedding_routes().clone(),
        configs,
        descriptor.fts(),
    )?;
    let maintenance_config = if rebuilding || active.is_none() {
        Some(MaintenanceConfig::for_new_index()?)
    } else {
        active.and_then(|workspace| workspace.maintenance_config().cloned())
    };
    Workspace::new(
        source_root,
        layout.clone(),
        scan,
        Some(CURRENT_INDEX_VERSION),
        Some(generation),
        active.map_or(now, Workspace::created_epoch_ms),
        now,
        IndexState::Enabled(Box::new(descriptor)),
    )?
    .with_maintenance_config(maintenance_config)
}
