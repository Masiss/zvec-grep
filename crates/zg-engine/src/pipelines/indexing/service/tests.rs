use std::path::{Path, PathBuf};

use tempfile::tempdir;
use tokio_util::sync::CancellationToken;

use crate::{
    api::{
        index::{
            IndexOptions, IndexResult,
            options::{EmbeddingModelSpec, ScanRulesUpdate},
            progress::{IndexProgressPhase, IndexProgressReporter},
        },
        info::InfoOptions,
    },
    domain::{IndexState, Workspace, WorkspaceLayout, model::Device},
};

use super::{ModelRuntimeManager, WorkspaceIndexService, inspect_storage_freshness};

#[test]
fn bulk_freshness_requires_a_missing_or_empty_storage_directory() {
    let temporary = tempdir().expect("temporary root");
    let missing = temporary.path().join("missing");
    assert_eq!(
        inspect_storage_freshness(&missing).expect("missing"),
        (true, true)
    );

    let storage = temporary.path().join("storage");
    std::fs::create_dir(&storage).expect("empty storage");
    assert_eq!(
        inspect_storage_freshness(&storage).expect("empty"),
        (true, true)
    );

    std::fs::write(storage.join("schema.json"), "{}").expect("existing data");
    assert_eq!(
        inspect_storage_freshness(&storage).expect("non-empty"),
        (true, false)
    );

    std::fs::write(storage.join("fragments_fixture"), "collection").expect("fragment table");
    assert_eq!(
        inspect_storage_freshness(&storage).expect("fragment table"),
        (false, false)
    );
}

#[test]
fn normalizes_selected_model_cache_paths() {
    let mut options = IndexOptions {
        runtime_model_cache: Some("temporary-models".into()),
        embedding: Some(EmbeddingModelSpec {
            reference: "local/potion-code-16m-v2".into(),
            revision: None,
            cache_dir: Some("embedding-models".into()),
            endpoint: None,
            device: Device::Auto,
        }),
        ..IndexOptions::default()
    };
    super::normalize_model_paths(&mut options).expect("normalize cache paths");
    for (actual, relative) in [
        (options.runtime_model_cache.as_deref(), "temporary-models"),
        (
            options
                .embedding
                .as_ref()
                .and_then(|model| model.cache_dir.as_deref()),
            "embedding-models",
        ),
    ] {
        assert_eq!(
            actual,
            Some(
                std::path::absolute(relative)
                    .expect("absolute path")
                    .as_path()
            )
        );
    }

    options.model_cache = Some("saved-models".into());
    options.embedding.as_mut().expect("embedding").cache_dir = Some(PathBuf::new());
    super::normalize_model_paths(&mut options).expect("ignore overridden empty cache path");
    assert_eq!(
        options.model_cache,
        Some(std::path::absolute("saved-models").expect("absolute cache path"))
    );
    assert_eq!(
        options.embedding.expect("embedding").cache_dir,
        Some(PathBuf::new())
    );
}

#[cfg(unix)]
#[test]
fn rejects_non_unicode_saved_cache_paths_but_allows_temporary_overrides() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let cache_dir = std::path::PathBuf::from(OsString::from_vec(b"models-\xff".to_vec()));
    let embedding = EmbeddingModelSpec {
        reference: "local/potion-code-16m-v2".into(),
        revision: None,
        cache_dir: Some(cache_dir.clone()),
        endpoint: None,
        device: Device::Auto,
    };
    for mut options in [
        IndexOptions {
            model_cache: Some(cache_dir.clone()),
            ..Default::default()
        },
        IndexOptions {
            embedding: Some(embedding.clone()),
            ..Default::default()
        },
    ] {
        let error = super::normalize_model_paths(&mut options).expect_err("saved cache path");
        assert!(
            error
                .message()
                .contains("cannot save model cache directory")
        );
        assert!(error.message().contains("not valid Unicode"));
    }

    let mut temporary = IndexOptions {
        runtime_model_cache: Some(cache_dir.clone()),
        ..Default::default()
    };
    super::normalize_model_paths(&mut temporary).expect("temporary native path");
    assert_eq!(
        temporary.runtime_model_cache,
        Some(std::path::absolute(&cache_dir).expect("absolute native path"))
    );

    let mut overridden = IndexOptions {
        model_cache: Some("saved-models".into()),
        embedding: Some(embedding),
        ..Default::default()
    };
    super::normalize_model_paths(&mut overridden).expect("explicit cache takes precedence");
}

fn build_target(active: &Workspace) -> Workspace {
    Workspace::new(
        active.source_root(),
        active.layout().clone(),
        active.scan().clone(),
        active.index_version(),
        Some(uuid::Uuid::new_v4().to_string()),
        active.created_epoch_ms(),
        active.updated_epoch_ms(),
        active.index().clone(),
    )
    .expect("build target")
}

fn write_previous_index_version(home: &std::path::Path, manifest: &crate::domain::Workspace) {
    let mut previous = manifest.clone();
    previous = crate::domain::Workspace::new(
        previous.source_root(),
        previous.layout().clone(),
        previous.scan().clone(),
        Some(super::CURRENT_INDEX_VERSION - 1),
        previous.storage_generation().map(str::to_owned),
        previous.created_epoch_ms(),
        previous.updated_epoch_ms(),
        previous.index().clone(),
    )
    .expect("workspace");
    std::fs::write(
        home.join("manifest.json"),
        serde_json::to_vec(&previous).expect("previous manifest JSON"),
    )
    .expect("previous index metadata");
}

#[test]
fn saved_credentials_are_decrypted_only_when_selected_for_execution() {
    let directory = tempdir().expect("workspace");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    std::fs::create_dir(layout.storage_dir()).expect("storage directory");
    let models = ModelRuntimeManager::new();
    let options = IndexOptions {
        root: Some(directory.path().to_path_buf()),
        embedding: Some(EmbeddingModelSpec {
            reference: "qwen/text-embedding-v4".into(),
            revision: None,
            device: Device::Auto,
            cache_dir: None,
            endpoint: None,
        }),
        api_key: Some("saved-private-token".into()),
        endpoint: Some("https://example.test/embeddings".into()),
        allow_remote: true,
        ..IndexOptions::default()
    };
    let acquired = super::acquire_index_models(&models, None, &options).expect("model metadata");
    let workspace = super::index_workspace_state(
        directory.path(),
        &layout,
        None,
        &options,
        &acquired.runtimes,
        &acquired.descriptor,
        crate::domain::ScanRules::default(),
        true,
    )
    .expect("workspace");
    super::write_workspace_manifest(layout.manifest_path(), &workspace).expect("save");
    let bytes = std::fs::read_to_string(layout.manifest_path()).expect("manifest");
    assert!(!bytes.contains("saved-private-token"));
    std::fs::remove_file(layout.credentials_key_path()).expect("remove key");
    let loaded = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("metadata does not decrypt")
    .expect("workspace");
    assert_eq!(loaded, workspace);
    let mut request = IndexOptions {
        root: options.root.clone(),
        allow_remote: true,
        ..IndexOptions::default()
    };
    let error = super::acquire_model(&models, Some(&loaded), &request)
        .err()
        .expect("selected saved key must decrypt");
    assert!(error.message().contains("credentials.key"));
    request.runtime_api_key = Some("override-private-token".into());
    let model = super::acquire_model(&models, Some(&loaded), &request)
        .expect("runtime key bypasses missing saved key");
    let stored = super::saved_embedding_config(&layout, Some(&loaded), &request, &model)
        .expect("runtime key preserves saved settings");
    assert_eq!(
        Some(&stored),
        loaded
            .index()
            .descriptor()
            .expect("descriptor")
            .embedding_configs()
            .get("qwen/text-embedding-v4")
    );
    assert_eq!(
        std::fs::read_to_string(layout.manifest_path()).expect("unchanged manifest"),
        bytes
    );
    assert!(!layout.credentials_key_path().exists());
    models.close();
}

#[test]
fn rejects_incompatible_index_versions() {
    crate::workspace::manifest::require_current_index_version(Some(super::CURRENT_INDEX_VERSION))
        .expect("current index");
    for version in [None, Some(0), Some(1), Some(2), Some(4), Some(u32::MAX)] {
        let error = crate::workspace::manifest::require_current_index_version(version)
            .expect_err("incompatible index format");
        assert_eq!(error.code(), crate::EngineError::INDEX_INCOMPATIBLE);
        assert!(
            error
                .help()
                .expect("rebuild guidance")
                .contains("zg --index --rebuild")
        );
    }
}

#[test]
fn selection_updates_preserve_omitted_settings_and_clear_explicit_values() {
    let directory = tempdir().expect("workspace");
    let manifest = Workspace::new(
        directory.path(),
        WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout"),
        ScanRulesUpdate {
            globs: Some(vec!["*.rs".into()]),
            include_hidden: Some(true),
            max_depth: Some(Some(3)),
            ..ScanRulesUpdate::default()
        }
        .apply(&crate::domain::ScanRules::default())
        .expect("scan rules"),
        None,
        None,
        0,
        0,
        IndexState::Uninitialized,
    )
    .expect("manifest");
    let mut options = IndexOptions::default();
    assert_eq!(
        super::resolve_scan(Some(manifest.scan()), &options).expect("scan rules"),
        manifest.scan().clone()
    );
    options.scan.globs = Some(Vec::new());
    options.scan.include_hidden = Some(false);
    options.scan.max_depth = Some(None);
    let scan = super::resolve_scan(Some(manifest.scan()), &options).expect("scan rules");
    assert!(scan.globs().is_empty());
    assert!(!scan.include_hidden());
    assert_eq!(scan.max_depth(), None);
    options = IndexOptions {
        reset_paths: true,
        ..IndexOptions::default()
    };
    assert_eq!(
        super::resolve_scan(Some(manifest.scan()), &options).expect("scan rules"),
        crate::domain::ScanRules::default()
    );
}

#[tokio::test]
async fn pre_cancelled_index_stops_before_model_preparation() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let signal = CancellationToken::new();
    signal.cancel();
    let error = service
        .index(
            &models,
            IndexOptions {
                root: Some(directory.path().to_path_buf()),
                signal: Some(signal),
                ..IndexOptions::default()
            },
        )
        .await
        .expect_err("pre-cancelled indexing");
    assert_eq!(error.code(), crate::EngineError::CANCELLED);
    assert_eq!(models.snapshot().cached_runtimes, 0);
    models.close();
}

#[tokio::test]
async fn a_file_cannot_be_a_workspace_root() {
    let directory = tempdir().expect("workspace");
    let file = directory.path().join("file.txt");
    std::fs::write(&file, "text").expect("source file");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let error = service
        .index(
            &models,
            IndexOptions {
                root: Some(file),
                ..IndexOptions::default()
            },
        )
        .await
        .expect_err("workspace requires a directory");
    assert!(error.message().contains("path must be a directory"));
    assert_eq!(models.snapshot().cached_runtimes, 0);
}

#[tokio::test]
async fn completion_progress_is_sent_only_after_successful_publication() {
    use crate::api::index::progress::{DETAIL_FINALIZING_INDEX, DETAIL_SAVING_INDEX};
    for fail in [false, true] {
        let directory = tempdir().expect("workspace");
        let mut service = WorkspaceIndexService::new();
        service.fail_index_completion = fail;
        let models = ModelRuntimeManager::new();
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        std::fs::create_dir_all(layout.storage_dir()).expect("workspace home");
        std::fs::write(layout.storage_dir().join("clean-scan.json"), b"stale hint")
            .expect("seed stale clean-scan hint");
        let progress_layout = layout.clone();
        let observed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = observed.clone();
        let finalizing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let captured_finalizing = finalizing.clone();
        let result = service
            .index(
                &models,
                IndexOptions {
                    root: Some(directory.path().to_path_buf()),
                    embedding: Some(EmbeddingModelSpec {
                        reference: "local/potion-code-16m-v2".into(),
                        revision: None,
                        cache_dir: None,
                        endpoint: None,
                        device: Device::Cpu,
                    }),
                    on_progress: Some(IndexProgressReporter::new(move |progress| {
                        if progress.detail.as_deref() == Some(DETAIL_SAVING_INDEX) {
                            assert_eq!(progress.phase, IndexProgressPhase::Finalizing);
                            assert!(!progress_layout.manifest_path().exists());
                        }
                        if progress.phase == IndexProgressPhase::Finalizing {
                            captured_finalizing.store(true, std::sync::atomic::Ordering::Release);
                        }
                        if progress.phase == IndexProgressPhase::Done {
                            assert!(captured_finalizing.load(std::sync::atomic::Ordering::Acquire));
                            assert!(
                                super::read_workspace_manifest(
                                    progress_layout.storage_dir().parent().expect("source root"),
                                    &progress_layout
                                )
                                .expect("published metadata")
                                .is_some()
                            );
                        }
                        if matches!(
                            progress.detail.as_deref(),
                            Some(DETAIL_FINALIZING_INDEX | DETAIL_SAVING_INDEX)
                        ) || progress.phase == IndexProgressPhase::Done
                        {
                            captured.lock().expect("observed progress").push(
                                serde_json::to_value(&progress).expect("progress wire value")
                                    ["detail"]
                                    .clone(),
                            );
                        }
                    })),
                    ..Default::default()
                },
            )
            .await;
        assert_eq!(result.is_err(), fail);
        assert!(!layout.storage_dir().join("clean-scan.json").exists());
        assert!(finalizing.load(std::sync::atomic::Ordering::Acquire));
        assert_eq!(
            *observed.lock().expect("observed progress"),
            if fail {
                vec![serde_json::json!("finalizing index")]
            } else {
                vec![
                    serde_json::json!("finalizing index"),
                    serde_json::json!("saving index"),
                    serde_json::json!("indexing complete"),
                ]
            }
        );
        models.close();
    }
}

async fn update_moved_workspace_index(
    service: &mut WorkspaceIndexService,
    models: &ModelRuntimeManager,
    moved: &Path,
    before: &Workspace,
) -> (Workspace, bool) {
    let clean_scan_supported = super::clean_scan::eligible(&IndexOptions::default()).eligible
        && !before.scan().follow_symlinks();
    service
        .index(
            models,
            IndexOptions {
                root: Some(moved.to_path_buf()),
                ..IndexOptions::default()
            },
        )
        .await
        .expect("update moved workspace");
    let clean_hint = moved.join(".zvec-grep/clean-scan.json");
    let before_noop = super::read_workspace_manifest(
        moved,
        &WorkspaceLayout::new(moved.join(".zvec-grep")).expect("layout"),
    )
    .expect("manifest before verification")
    .expect("workspace before verification");
    if clean_scan_supported {
        assert!(clean_hint.is_file());
        // If the fast path falls through, injected finalization failure proves
        // the request didn't mistake an empty ordinary scan for a no-op.
        service.fail_index_completion = true;
        assert_eq!(
            service
                .index(
                    models,
                    IndexOptions {
                        root: Some(moved.to_path_buf()),
                        ..IndexOptions::default()
                    },
                )
                .await
                .expect("clean-scan no-op"),
            IndexResult::default()
        );
    } else {
        assert!(!clean_hint.exists());
        let completed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let captured = std::sync::Arc::clone(&completed);
        service
            .index(
                models,
                IndexOptions {
                    root: Some(moved.to_path_buf()),
                    on_progress: Some(IndexProgressReporter::new(move |progress| {
                        if progress.phase == IndexProgressPhase::Done {
                            captured.store(true, std::sync::atomic::Ordering::Release);
                        }
                    })),
                    ..IndexOptions::default()
                },
            )
            .await
            .expect("ordinary indexing when clean-scan is unsupported");
        assert!(completed.load(std::sync::atomic::Ordering::Acquire));
    }
    let after = super::read_workspace_manifest(
        moved,
        &WorkspaceLayout::new(moved.join(".zvec-grep")).expect("layout"),
    )
    .expect("manifest read")
    .expect("manifest");
    assert_eq!(after.scan(), before.scan());
    assert_eq!(
        after.source_root(),
        moved.canonicalize().expect("moved root")
    );
    if clean_scan_supported {
        assert_eq!(after.updated_epoch_ms(), before_noop.updated_epoch_ms());
    }
    (after, clean_scan_supported)
}

async fn verify_pending_build_recovery(
    service: &mut WorkspaceIndexService,
    models: &ModelRuntimeManager,
    moved: &Path,
    workspace: &Workspace,
) {
    let layout = WorkspaceLayout::new(moved.join(".zvec-grep")).expect("layout");
    assert!(
        matches!(
            super::clean_scan::check(
                layout.storage_dir(),
                moved,
                layout.index_dir(),
                workspace,
                &IndexOptions {
                    root: Some(moved.to_path_buf()),
                    ..IndexOptions::default()
                },
                None,
            ),
            Ok(super::clean_scan::CheckResult::Hit)
        ),
        "the clean cache would hit before a build journal is installed"
    );
    super::prepare_build(workspace).expect("create pending build journal");
    assert!(layout.has_build_record().expect("pending build record"));

    let completed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let captured = std::sync::Arc::clone(&completed);
    service.fail_index_completion = false;
    service
        .index(
            models,
            IndexOptions {
                root: Some(moved.to_path_buf()),
                on_progress: Some(IndexProgressReporter::new(move |progress| {
                    if progress.phase == IndexProgressPhase::Done {
                        captured.store(true, std::sync::atomic::Ordering::Release);
                    }
                })),
                ..IndexOptions::default()
            },
        )
        .await
        .expect("recover pending build before ordinary indexing");
    assert!(!layout.has_build_record().expect("recovered build record"));
    assert!(completed.load(std::sync::atomic::Ordering::Acquire));
}

#[tokio::test]
async fn reopening_a_moved_workspace_uses_its_current_root() {
    let directory = tempdir().expect("temporary directory");
    let original = directory.path().join("original");
    let moved = directory.path().join("moved");
    std::fs::create_dir(&original).expect("workspace root");
    let mut service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(
            &models,
            IndexOptions {
                root: Some(original.clone()),
                scan: ScanRulesUpdate {
                    globs: Some(vec!["*.rs".into()]),
                    ..ScanRulesUpdate::default()
                },
                embedding: Some(EmbeddingModelSpec {
                    reference: "local/potion-code-16m-v2".into(),
                    revision: None,
                    cache_dir: None,
                    endpoint: None,
                    device: Device::Cpu,
                }),
                ..IndexOptions::default()
            },
        )
        .await
        .expect("empty workspace index");
    let before = super::read_workspace_manifest(
        &original,
        &WorkspaceLayout::new(original.join(".zvec-grep")).expect("layout"),
    )
    .expect("manifest read")
    .expect("manifest");
    std::fs::rename(&original, &moved).expect("move workspace");
    let info = service
        .info(InfoOptions {
            root: Some(moved.clone()),
            include_status: true,
        })
        .await
        .expect("moved workspace info");
    let workspace = info.workspace_index.expect("workspace index");
    assert_eq!(
        workspace.root,
        std::fs::canonicalize(&moved).expect("moved root")
    );
    assert_eq!(workspace.path, workspace.root.join(".zvec-grep"));
    assert_eq!(
        workspace.scan.globs(),
        vec![crate::domain::GlobRule::from("*.rs")]
    );
    assert_eq!(info.status.expect("status").files_scanned, 0);
    let (after, clean_scan_supported) =
        update_moved_workspace_index(&mut service, &models, &moved, &before).await;
    if clean_scan_supported {
        verify_pending_build_recovery(&mut service, &models, &moved, &after).await;
    }
    models.close();
}

#[tokio::test]
async fn dropping_a_missing_index_is_an_idempotent_no_op() {
    let directory = tempdir().expect("temporary directory");

    assert!(
        !WorkspaceIndexService::new()
            .drop_index(&InfoOptions {
                root: Some(directory.path().to_path_buf()),
                include_status: false,
            })
            .await
            .expect("missing index should be an idempotent no-op")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn drop_rejects_symlinked_storage_without_removing_external_data() {
    use std::{fs, os::unix::fs::symlink};

    for name in ["credentials.key", "temp"] {
        let directory = tempdir().expect("workspace");
        let external = tempdir().expect("external data");
        let home = directory.path().join(".zvec-grep");
        fs::create_dir_all(home.join("index")).expect("index directory");
        fs::write(home.join("manifest.json"), b"saved manifest").expect("manifest");
        fs::write(home.join("index/keep"), b"saved index").expect("index data");
        fs::write(external.path().join("keep"), b"external data").expect("external data");
        symlink(external.path(), home.join(name)).expect("cleanup target alias");

        let error = WorkspaceIndexService::new()
            .drop_index(&InfoOptions {
                root: Some(directory.path().to_path_buf()),
                include_status: false,
            })
            .await
            .expect_err("reject storage alias");

        assert!(error.message().contains("symbolic link"), "{name}");
        assert_eq!(
            fs::read(external.path().join("keep")).expect("external data"),
            b"external data"
        );
    }
}

#[tokio::test]
async fn dropping_orphaned_index_storage_does_not_require_a_manifest() {
    let directory = tempdir().expect("workspace");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let home = layout.storage_dir().to_path_buf();
    let storage = home.join("index");
    std::fs::create_dir_all(&storage).expect("orphaned index");
    let service = WorkspaceIndexService::new();
    let options = InfoOptions {
        root: Some(directory.path().to_path_buf()),
        include_status: false,
    };
    assert!(!home.join("manifest.json").exists());
    assert!(!layout.has_build_record().expect("build record"));
    assert!(
        service
            .drop_index(&options)
            .await
            .expect("drop orphaned storage")
    );
    assert!(!storage.exists());
    assert!(
        !service
            .drop_index(&options)
            .await
            .expect("empty container is not an index")
    );
}

#[tokio::test]
async fn cancellation_discards_stage_and_normal_index_keeps_active_storage() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let options = empty_index_options(directory.path());
    service
        .index(&models, options.clone())
        .await
        .expect("initial index");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let active = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("manifest")
    .expect("active");
    let signal = tokio_util::sync::CancellationToken::new();
    signal.cancel();
    service
        .index(
            &models,
            IndexOptions {
                rebuild: true,
                signal: Some(signal),
                ..options.clone()
            },
        )
        .await
        .expect_err("cancelled rebuild");
    assert_eq!(
        super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout
        )
        .expect("manifest"),
        Some(active.clone())
    );
    assert!(active.layout().index_dir().exists());
    assert!(!layout.has_build_record().expect("build record"));
    let refresh = crate::pipelines::indexed_search::service::refresh_options(
        &crate::api::context::ContextOptions::default(),
        directory.path().to_path_buf(),
    );
    service
        .index(&models, refresh)
        .await
        .expect("ordinary refresh updates active index");
    let updated = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("manifest")
    .expect("active");
    assert_eq!(updated.storage_generation(), active.storage_generation());
    assert!(active.layout().index_dir().exists());
    service
        .index(
            &models,
            IndexOptions {
                rebuild: true,
                ..options
            },
        )
        .await
        .expect("fresh rebuild");
    let rebuilt = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("manifest")
    .expect("active");
    assert_ne!(rebuilt.storage_generation(), active.storage_generation());
    assert_eq!(rebuilt.layout().index_dir(), active.layout().index_dir());
    assert!(rebuilt.layout().index_dir().exists());
    models.close();
}

#[tokio::test]
async fn model_preferences_save_index_changes_but_not_query_overrides() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(&models, empty_index_options(directory.path()))
        .await
        .expect("initial index");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let manifest = super::read_workspace_manifest(directory.path(), &layout)
        .expect("read")
        .expect("manifest");
    let request = crate::api::context::ContextOptions {
        device: Some(Device::Auto),
        model_cache: Some(directory.path().join("temporary-models")),
        ..Default::default()
    };
    let options = crate::pipelines::indexed_search::service::refresh_options(
        &request,
        directory.path().to_path_buf(),
    );
    service.index(&models, options).await.expect("refresh");
    let refreshed = super::read_workspace_manifest(directory.path(), &layout)
        .expect("read")
        .expect("manifest");
    assert_eq!(
        refreshed
            .index()
            .descriptor()
            .expect("indexed workspace")
            .embedding_configs(),
        manifest
            .index()
            .descriptor()
            .expect("indexed workspace")
            .embedding_configs()
    );
    service
        .index(
            &models,
            IndexOptions {
                root: Some(directory.path().to_path_buf()),
                device: Some(Device::Auto),
                model_cache: Some(directory.path().join("saved-models")),
                ..Default::default()
            },
        )
        .await
        .expect("explicit configuration update");
    let configured = super::read_workspace_manifest(directory.path(), &layout)
        .expect("read")
        .expect("manifest");
    assert_eq!(
        configured.storage_generation(),
        manifest.storage_generation()
    );
    let saved = serde_json::to_value(&configured).expect("manifest serialization");
    for runtime in saved["index"]["descriptor"]["embeddingConfigs"]
        .as_object()
        .expect("runtimes")
        .values()
    {
        assert_eq!(runtime["device"], "cpu");
        assert_eq!(
            runtime["cacheDir"],
            serde_json::json!(directory.path().join("saved-models"))
        );
    }
    let replacement = directory.path().join("replacement-models");
    service
        .index(
            &models,
            IndexOptions {
                root: Some(directory.path().to_path_buf()),
                model_cache: Some(replacement.clone()),
                ..Default::default()
            },
        )
        .await
        .expect("replace saved cache preference");
    let replaced = super::read_workspace_manifest(directory.path(), &layout)
        .expect("read")
        .expect("manifest");
    assert_eq!(
        replaced.storage_generation(),
        configured.storage_generation()
    );
    for config in replaced
        .index()
        .descriptor()
        .expect("index")
        .embedding_configs()
        .values()
    {
        assert_eq!(config.cache_dir.as_ref(), Some(&replacement));
    }
    models.close();
}

#[tokio::test]
async fn abandoned_rebuild_does_not_change_normal_index_settings_or_storage() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let options = empty_index_options(directory.path());
    service
        .index(&models, options.clone())
        .await
        .expect("initial index");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let active = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("read")
    .expect("active");
    let mut target = build_target(&active);
    let mut globs = target.scan().globs().to_vec();
    globs.push("*.rs".into());
    target = crate::domain::Workspace::new(
        target.source_root(),
        target.layout().clone(),
        ScanRulesUpdate {
            globs: Some(globs),
            ..ScanRulesUpdate::default()
        }
        .apply(target.scan())
        .expect("scan rules"),
        target.index_version(),
        target.storage_generation().map(str::to_owned),
        target.created_epoch_ms(),
        target.updated_epoch_ms(),
        target.index().clone(),
    )
    .expect("workspace");
    target = {
        let index = target.index().descriptor().expect("index");
        let mut configs = index.embedding_configs().clone();
        configs.values_mut().next().expect("runtime").endpoint =
            Some("https://abandoned.test/embeddings".into());
        let index = crate::domain::IndexDescriptor::new(
            index.default_embedding_model().clone(),
            index.embedding_routes().clone(),
            configs,
            index.fts(),
        )
        .expect("descriptor");
        crate::domain::Workspace::new(
            target.source_root(),
            target.layout().clone(),
            target.scan().clone(),
            target.index_version(),
            target.storage_generation().map(str::to_owned),
            target.created_epoch_ms(),
            target.updated_epoch_ms(),
            crate::domain::IndexState::Enabled(Box::new(index)),
        )
        .expect("workspace")
    };
    let abandoned = target;
    super::prepare_build(&abandoned).expect("crashed build");
    std::fs::write(
        abandoned
            .layout()
            .staged_index_dir()
            .join("unfinished-data"),
        "discard me",
    )
    .expect("unfinished build data");
    service
        .index(&models, options.clone())
        .await
        .expect("ordinary index uses active settings");
    let updated = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("read")
    .expect("active");
    assert_eq!(updated.storage_generation(), active.storage_generation());
    assert_eq!(updated.scan(), active.scan());
    assert_eq!(
        updated
            .index()
            .descriptor()
            .expect("indexed workspace")
            .embedding_configs(),
        active
            .index()
            .descriptor()
            .expect("indexed workspace")
            .embedding_configs()
    );
    assert!(!abandoned.layout().staged_index_dir().exists());
    assert!(!layout.has_build_record().expect("build record"));
    models.close();
}

#[tokio::test]
async fn explicit_rebuild_starts_over_after_a_completed_publication() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let options = empty_index_options(directory.path());
    service
        .index(&models, options.clone())
        .await
        .expect("initial index");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let active = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("read")
    .expect("active");
    let published = build_target(&active);
    super::prepare_build(&published).expect("build");
    super::publish_build(published.clone(), super::epoch_millis())
        .expect("publish completed build");
    service
        .index(
            &models,
            IndexOptions {
                rebuild: true,
                ..options
            },
        )
        .await
        .expect("fresh explicit rebuild");
    let rebuilt = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("read")
    .expect("active");
    assert_ne!(rebuilt.storage_generation(), published.storage_generation());
    assert_eq!(active.layout().index_dir(), rebuilt.layout().index_dir());
    assert!(!published.layout().staged_index_dir().exists());
    assert!(rebuilt.layout().index_dir().exists());
    assert!(!layout.has_build_record().expect("build record"));
    models.close();
}

#[tokio::test]
async fn failed_finalization_does_not_publish_an_incomplete_rebuild() {
    let directory = tempdir().expect("workspace");
    let mut service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let options = empty_index_options(directory.path());
    service
        .index(&models, options.clone())
        .await
        .expect("initial index");
    let layout = WorkspaceLayout::new(
        super::resolve_directory(Some(directory.path()))
            .expect("root")
            .join(".zvec-grep"),
    )
    .expect("layout");
    let active = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("manifest")
    .expect("active");
    service.fail_index_completion = true;
    let error = service
        .index(
            &models,
            IndexOptions {
                rebuild: true,
                ..options
            },
        )
        .await
        .expect_err("finalization fails");
    assert!(error.message().contains("finalization"));
    assert_eq!(
        super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout
        )
        .expect("manifest"),
        Some(active.clone())
    );
    assert!(active.layout().index_dir().exists());
    assert!(!layout.has_build_record().expect("build record"));
    // The unchanged active index does not need a query-driven refresh.
    assert!(
        !service
            .workspace_needs_refresh(
                directory.path(),
                &layout,
                &super::LockWait::new(None, None).expect("wait"),
                None,
            )
            .await
            .expect("refresh decision")
    );
    assert!(
        service
            .drop_index(&InfoOptions {
                root: Some(directory.path().to_path_buf()),
                include_status: false
            })
            .await
            .expect("drop incomplete build")
    );
    assert!(!layout.has_build_record().expect("build record"));
    assert!(!active.layout().index_dir().exists());
    models.close();
}

#[tokio::test]
async fn cancelled_refresh_scan_releases_its_read_lock() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(&models, empty_index_options(directory.path()))
        .await
        .expect("initial index");
    let layout = WorkspaceLayout::new(
        super::resolve_directory(Some(directory.path()))
            .expect("root")
            .join(".zvec-grep"),
    )
    .expect("layout");
    let signal = super::CancellationToken::new();
    signal.cancel();
    // Admission stays uncancelled so this exercises the scanner's token.
    let wait = super::LockWait::new(None, None).expect("wait");
    let error = service
        .workspace_needs_refresh(directory.path(), &layout, &wait, Some(signal))
        .await
        .expect_err("cancelled scan");
    assert_eq!(error.code(), crate::EngineError::CANCELLED);
    let _writer = super::LockWait::new(None, Some(0))
        .expect("immediate acquisition")
        .acquire(
            directory.path(),
            &layout,
            super::LockMode::Exclusive,
            "after cancelled scan",
        )
        .await
        .expect("scan releases its storage and read lock");
    models.close();
}

#[tokio::test]
async fn changed_sidecar_tree_is_classified_from_the_probe_snapshot() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(&models, empty_index_options(directory.path()))
        .await
        .expect("initial index");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    assert!(layout.storage_dir().join("freshness.json").is_file());
    std::fs::write(directory.path().join("new-file.md"), "new source").expect("source file");
    let workspace = super::read_workspace_manifest(directory.path(), &layout)
        .expect("manifest")
        .expect("active workspace");
    let snapshot =
        match super::super::freshness_probe::probe(&service.scanner, &workspace, &layout, None)
            .await
        {
            super::super::freshness_probe::ProbeResult::Changed(snapshot) => snapshot,
            super::super::freshness_probe::ProbeResult::Unchanged => {
                panic!("new source file must change the sidecar digest")
            }
            super::super::freshness_probe::ProbeResult::Unavailable => {
                panic!("valid sidecar should produce a probe snapshot")
            }
        };

    let storage = crate::storage::IndexStore::open(
        crate::storage::types::WorkspaceIndexStorageOptions::ReadOnly {
            storage_path: workspace.layout().index_dir().to_path_buf(),
        },
    )
    .expect("read-only storage");
    let reused = super::super::entry::get_workspace_index_status_from_snapshot(
        &workspace, &storage, snapshot, None,
    )
    .await
    .expect("status from probe snapshot");
    let rescanned = super::super::entry::get_workspace_index_status(
        &workspace,
        &storage,
        &service.scanner,
        None,
        false,
    )
    .await
    .expect("reference status scan");
    assert_eq!(reused.files_added, rescanned.files_added);
    assert_eq!(reused.files_modified, rescanned.files_modified);
    assert_eq!(reused.files_deleted, rescanned.files_deleted);
    assert_eq!(reused.files_pending, rescanned.files_pending);
    assert_eq!(reused.files_failed, rescanned.files_failed);
    assert!(reused.files_added > 0);
    storage.close().expect("close storage");

    let wait = super::LockWait::new(None, None).expect("wait");
    assert!(
        service
            .workspace_needs_refresh(directory.path(), &layout, &wait, None)
            .await
            .expect("changed sidecar tree requires refresh")
    );
    models.close();
}

fn empty_index_options(root: &Path) -> IndexOptions {
    IndexOptions {
        root: Some(root.to_path_buf()),
        embedding: Some(EmbeddingModelSpec {
            reference: "local/potion-code-16m-v2".into(),
            revision: None,
            cache_dir: None,
            endpoint: None,
            device: Device::Cpu,
        }),
        ..IndexOptions::default()
    }
}

#[tokio::test]
async fn automatic_refresh_does_not_create_a_missing_index() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let refresh = crate::pipelines::indexed_search::service::refresh_options(
        &crate::api::context::ContextOptions::default(),
        directory.path().to_path_buf(),
    );
    let error = service
        .index(&models, refresh)
        .await
        .expect_err("refresh needs an existing index");
    assert_eq!(error.code(), crate::EngineError::NOT_FOUND);
    assert!(!directory.path().join(".zvec-grep").exists());
    models.close();
}

#[tokio::test]
async fn automatic_refresh_rechecks_index_after_waiting_for_a_writer() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(&models, empty_index_options(directory.path()))
        .await
        .expect("initial index");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let writer = super::LockWait::new(None, None)
        .expect("lock wait")
        .acquire(
            directory.path(),
            &layout,
            super::LockMode::Exclusive,
            "fixture writer",
        )
        .await
        .expect("hold writer admission");
    let options = crate::pipelines::indexed_search::service::refresh_options(
        &crate::api::context::ContextOptions::default(),
        directory.path().to_path_buf(),
    );
    let refresh = service.index(&models, options);
    tokio::pin!(refresh);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(30), refresh.as_mut())
            .await
            .is_err(),
        "refresh must wait for the writer"
    );
    std::fs::remove_dir_all(layout.storage_dir()).expect("delete queued refresh's index");
    drop(writer);

    let error = refresh.await.expect_err("index disappeared while queued");
    assert_eq!(error.code(), crate::EngineError::NOT_FOUND);
    assert!(!layout.manifest_path().exists());
    models.close();
}

#[tokio::test]
async fn unrelated_workspaces_can_share_a_directory_name() {
    let directory = tempdir().expect("workspaces");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    for parent in ["first", "second"] {
        let root = directory.path().join(parent).join("docs");
        std::fs::create_dir_all(&root).expect("workspace directory");
        service
            .index(&models, empty_index_options(&root))
            .await
            .expect("unrelated docs workspace is addressed by its root");
        let info = service
            .info(InfoOptions {
                root: Some(root.clone()),
                include_status: false,
            })
            .await
            .expect("workspace info");
        let workspace = info.workspace_index.expect("workspace index");
        assert_eq!(workspace.root, root.canonicalize().expect("canonical root"));
    }
    models.close();
}

async fn assert_nested_index_keeps_parent(model: &str, rebuild: bool) {
    let directory = tempdir().expect("nested workspaces");
    let root = std::fs::canonicalize(directory.path()).expect("parent root");
    let child = root.join("sub");
    std::fs::create_dir(root.join("docs")).expect("parent sources");
    std::fs::create_dir_all(child.join("src")).expect("child sources");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let mut parent_options = empty_index_options(&root);
    parent_options.embedding.as_mut().expect("model").reference =
        "local/potion-retrieval-32m".into();
    parent_options.scan.globs = Some(vec!["docs/**".into()]);
    service
        .index(&models, parent_options)
        .await
        .expect("parent index");
    let parent_layout = WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout");
    let parent_home = parent_layout.storage_dir().to_path_buf();
    let parent_bytes = std::fs::read(parent_home.join("manifest.json")).expect("parent manifest");
    let parent = super::read_workspace_manifest(
        parent_layout.storage_dir().parent().expect("source root"),
        &parent_layout,
    )
    .expect("manifest read")
    .expect("parent manifest");
    assert_eq!(
        service
            .info(InfoOptions {
                root: Some(child.clone()),
                include_status: false
            })
            .await
            .expect("ancestor info")
            .root,
        root
    );

    let mut options = empty_index_options(&child);
    options.embedding.as_mut().expect("model").reference = model.into();
    options.scan.globs = Some(vec!["src/**".into()]);
    options.rebuild = rebuild;
    service
        .index(&models, options)
        .await
        .expect("independent child index");
    let child_layout = WorkspaceLayout::new(child.join(".zvec-grep")).expect("layout");
    let indexed = super::read_workspace_manifest(
        child_layout.storage_dir().parent().expect("source root"),
        &child_layout,
    )
    .expect("child manifest read")
    .expect("child owns its manifest");
    assert_eq!(
        indexed.source_root(),
        child.canonicalize().expect("child root")
    );
    assert_eq!(
        indexed
            .index()
            .descriptor()
            .map(crate::domain::IndexDescriptor::default_embedding_model)
            .expect("child model")
            .model()
            .reference(),
        model
    );
    assert_eq!(
        indexed.scan().globs(),
        vec![crate::domain::GlobRule::from("src/**")]
    );
    assert_eq!(
        std::fs::read(parent_home.join("manifest.json")).expect("parent manifest"),
        parent_bytes
    );
    assert!(super::directory_exists(parent.layout().index_dir()).expect("parent storage remains"));
    assert_eq!(
        service
            .info(InfoOptions {
                root: Some(child.clone()),
                include_status: true
            })
            .await
            .expect("child info")
            .root,
        child
    );

    let mut incompatible = empty_index_options(&child);
    incompatible.embedding.as_mut().expect("model").reference =
        if model == "local/potion-retrieval-32m" {
            "local/potion-code-16m-v2".into()
        } else {
            "local/potion-retrieval-32m".into()
        };
    service
        .index(&models, incompatible)
        .await
        .expect_err("existing child model still requires rebuild");
    models.close();
}

#[tokio::test]
async fn nested_index_with_same_model_keeps_parent() {
    assert_nested_index_keeps_parent("local/potion-retrieval-32m", false).await;
}

#[tokio::test]
async fn nested_index_with_different_model_does_not_require_rebuild() {
    assert_nested_index_keeps_parent("local/potion-code-16m-v2", false).await;
}

#[tokio::test]
async fn nested_index_rebuild_keeps_parent() {
    assert_nested_index_keeps_parent("local/potion-code-16m-v2", true).await;
}

#[tokio::test]
async fn dropping_a_deleted_source_directory_reports_missing_without_recreating_it() {
    let directory = tempdir().expect("workspace roots");
    let deleted = directory.path().join("deleted");
    let replacement = directory.path().join("replacement");
    std::fs::create_dir(&deleted).expect("original root");
    std::fs::create_dir(&replacement).expect("replacement root");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(&models, empty_index_options(&deleted))
        .await
        .expect("original workspace index");
    std::fs::remove_dir_all(&deleted).expect("source directory deleted externally");
    let options = InfoOptions {
        root: Some(deleted.clone()),
        include_status: false,
    };
    for _ in 0..2 {
        let error = service
            .drop_index(&options)
            .await
            .expect_err("source directory is missing");
        assert_eq!(error.code(), crate::EngineError::NOT_FOUND);
        assert!(!deleted.exists());
    }
    service
        .index(&models, empty_index_options(&replacement))
        .await
        .expect("replacement workspace has its own index");
    models.close();
}

#[tokio::test]
async fn dropping_a_moved_workspace_removes_its_local_index() {
    let directory = tempdir().expect("workspace roots");
    let original = directory.path().join("original");
    let moved = directory.path().join("moved");
    let replacement = directory.path().join("replacement");
    std::fs::create_dir(&original).expect("original root");
    std::fs::create_dir(&replacement).expect("replacement root");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(&models, empty_index_options(&original))
        .await
        .expect("original workspace index");
    std::fs::rename(&original, &moved).expect("move without reopening index");
    assert!(
        service
            .drop_index(&InfoOptions {
                root: Some(moved.clone()),
                include_status: false,
            })
            .await
            .expect("drop moved workspace")
    );
    assert!(!moved.join(".zvec-grep/manifest.json").exists());

    service
        .index(&models, empty_index_options(&replacement))
        .await
        .expect("another root can be indexed");
    models.close();
}

#[tokio::test]
async fn copied_pending_first_build_uses_its_root_without_changing_the_original() {
    let directory = tempdir().expect("workspace roots");
    let original = directory.path().join("original");
    let copy = directory.path().join("copy");
    std::fs::create_dir(&original).expect("original root");
    std::fs::create_dir_all(copy.join(".zvec-grep/temp")).expect("copy home");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(&models, empty_index_options(&original))
        .await
        .expect("create workspace fixture");
    let layout = WorkspaceLayout::new(original.join(".zvec-grep")).expect("layout");
    let home = layout.storage_dir().to_path_buf();
    let manifest = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("read")
    .expect("manifest");
    super::prepare_build(&build_target(&manifest)).expect("simulate crashed first build");
    std::fs::remove_file(home.join("manifest.json")).expect("unpublished fixture");
    let original_build = original.join(".zvec-grep/temp/build.json");
    let original_bytes = std::fs::read(&original_build).expect("original pending build");
    assert!(!original.join(".zvec-grep/manifest.json").exists());
    std::fs::copy(&original_build, copy.join(".zvec-grep/temp/build.json"))
        .expect("copy pending metadata");
    service
        .index(&models, empty_index_options(&copy))
        .await
        .expect("a copy is addressed by its own root");
    let copied = super::read_workspace_manifest(
        &copy,
        &WorkspaceLayout::new(copy.join(".zvec-grep")).expect("layout"),
    )
    .expect("copied manifest")
    .expect("published copy");
    assert_eq!(
        copied.source_root(),
        copy.canonicalize().expect("copy root")
    );
    assert_eq!(
        std::fs::read(original_build).expect("original build unchanged"),
        original_bytes
    );
    models.close();
}

#[tokio::test]
async fn index_normalizes_requested_ignore_paths_before_saving() {
    let directory = tempdir().expect("workspace");
    let root = directory.path().join("source");
    std::fs::create_dir_all(root.join("config")).expect("source directory");
    let root = root.canonicalize().expect("source root");
    let external = root.parent().expect("parent").join("external.ignore");
    std::fs::write(&external, "").expect("external rules");
    std::fs::write(root.join("config/rules.ignore"), "*\n").expect("internal rules");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(
            &models,
            IndexOptions {
                scan: ScanRulesUpdate {
                    ignore_files: Some(vec![
                        "../external.ignore".into(),
                        root.join("config/rules.ignore"),
                        "missing.ignore".into(),
                        "../missing.ignore".into(),
                    ]),
                    ..ScanRulesUpdate::default()
                },
                ..empty_index_options(&root)
            },
        )
        .await
        .expect("index with normalized ignore paths");
    let layout = WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout");
    let manifest = super::read_workspace_manifest(&root, &layout)
        .expect("read manifest")
        .expect("published workspace");
    let missing_external = external.with_file_name("missing.ignore");
    assert_eq!(
        manifest.scan().ignore_files().collect::<Vec<_>>(),
        [
            external.as_path(),
            Path::new("config/rules.ignore"),
            Path::new("missing.ignore"),
            missing_external.as_path(),
        ]
    );
    models.close();
}

#[tokio::test]
async fn zero_size_limit_persists_and_indexes_no_files() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("source.txt"), "source text").expect("source file");
    std::fs::write(directory.path().join("empty.txt"), "").expect("empty file");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let result = service
        .index(
            &models,
            IndexOptions {
                scan: ScanRulesUpdate {
                    max_file_size_bytes: Some(Some(0)),
                    ..ScanRulesUpdate::default()
                },
                ..empty_index_options(directory.path())
            },
        )
        .await
        .expect("index with zero size limit");
    assert_eq!(result.files_added, 0);
    assert_eq!(result.files_failed, 0);
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let manifest = super::read_workspace_manifest(directory.path(), &layout)
        .expect("read manifest")
        .expect("published workspace");
    assert_eq!(manifest.scan().max_file_size_bytes(), Some(0));
    let result = service
        .index(&models, empty_index_options(directory.path()))
        .await
        .expect("reuse saved zero limit");
    assert_eq!(result.files_added, 0);
    assert_eq!(result.files_failed, 0);
    models.close();
}

#[tokio::test]
async fn invalid_scan_rules_do_not_create_index_or_acquire_models() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("invalid.ignore"), "[z-a]\n")
        .expect("invalid ignore rules");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    for scan in [
        ScanRulesUpdate {
            globs: Some(vec!["[".into()]),
            ..ScanRulesUpdate::default()
        },
        ScanRulesUpdate {
            ignore_files: Some(vec!["invalid.ignore".into()]),
            ..ScanRulesUpdate::default()
        },
    ] {
        let error = service
            .index(
                &models,
                IndexOptions {
                    scan,
                    ..empty_index_options(directory.path())
                },
            )
            .await
            .expect_err("invalid scan rules");
        assert_eq!(error.code(), crate::EngineError::INVALID_ARGUMENT);
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let home = layout.storage_dir().to_path_buf();
        assert!(!home.join("manifest.json").exists());
        assert!(!layout.has_build_record().expect("build record"));
        assert!(!layout.has_index_data().expect("no index data"));
        assert_eq!(models.snapshot().cached_runtimes, 0);
    }
}

#[tokio::test]
async fn invalid_scan_update_preserves_manifest_and_pending_rebuild() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    service
        .index(&models, empty_index_options(directory.path()))
        .await
        .expect("initial index");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let active = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("read")
    .expect("active index");
    let pending = build_target(&active);
    super::prepare_build(&pending).expect("pending rebuild");
    std::fs::write(directory.path().join("invalid.ignore"), "[z-a]\n")
        .expect("invalid ignore rules");
    let error = service
        .index(
            &models,
            IndexOptions {
                scan: ScanRulesUpdate {
                    ignore_files: Some(vec!["invalid.ignore".into()]),
                    ..ScanRulesUpdate::default()
                },
                ..empty_index_options(directory.path())
            },
        )
        .await
        .expect_err("invalid explicit ignore rules");
    assert_eq!(error.code(), crate::EngineError::INVALID_ARGUMENT);
    assert_eq!(
        super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout
        )
        .expect("unchanged manifest"),
        Some(active.clone())
    );
    assert!(layout.has_build_record().expect("build record"));
    assert!(pending.layout().staged_index_dir().exists());
    models.close();
}

#[tokio::test]
async fn initial_model_failure_leaves_no_workspace_metadata() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let mut options = empty_index_options(directory.path());
    options.embedding.as_mut().expect("model spec").revision = Some("unsupported".into());
    let error = service
        .index(&models, options)
        .await
        .expect_err("model acquisition fails");
    assert_eq!(error.code(), crate::EngineError::UNSUPPORTED);
    assert_eq!(models.snapshot().cached_runtimes, 0);
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let home = layout.storage_dir().to_path_buf();
    assert!(!home.join("manifest.json").exists());
    assert!(!layout.has_build_record().expect("build record"));
    assert!(
        !service
            .drop_index(&InfoOptions {
                root: Some(directory.path().to_path_buf()),
                include_status: false,
            })
            .await
            .expect("no index to drop")
    );
    service
        .index(&models, empty_index_options(directory.path()))
        .await
        .expect("retry");
    let manifest = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("manifest")
    .expect("index");
    assert_eq!(
        manifest.source_root(),
        directory.path().canonicalize().expect("root")
    );
    models.close();
}

#[tokio::test]
async fn initial_build_cancellation_leaves_no_published_or_pending_index() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let signal = tokio_util::sync::CancellationToken::new();
    signal.cancel();
    service
        .index(
            &models,
            IndexOptions {
                signal: Some(signal),
                ..empty_index_options(directory.path())
            },
        )
        .await
        .expect_err("initial build cancelled");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let home = layout.storage_dir().to_path_buf();
    assert!(!home.join("manifest.json").exists());
    assert!(!layout.has_build_record().expect("build record"));
    assert!(!layout.has_index_data().expect("no abandoned index data"));
    service
        .index(&models, empty_index_options(directory.path()))
        .await
        .expect("fresh initial build");
    assert!(
        super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout
        )
        .expect("manifest")
        .is_some()
    );
    models.close();
}

#[tokio::test]
async fn index_concurrency_is_ephemeral_and_queries_ignore_refresh_overrides() {
    let directory = tempdir().expect("workspace");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let mut options = empty_index_options(directory.path());
    options.embedding.as_mut().expect("model").reference = "local/all-minilm-l6-v2".into();
    options.embedding.as_mut().expect("model").cache_dir =
        Some(directory.path().join("model-cache"));
    options.embedding_concurrency = Some(8);
    service
        .index(&models, options)
        .await
        .expect("empty index with override");
    let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
    let manifest = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("manifest")
    .expect("index");
    let serialized = serde_json::to_string(&manifest).expect("manifest serialization");
    assert!(!serialized.contains("embedding_concurrency"));
    assert!(!serialized.contains("embeddingConcurrency"));
    let default = crate::api::context::ContextOptions {
        model_cache: Some(directory.path().join("model-cache")),
        ..Default::default()
    };
    let first = crate::pipelines::indexed_search::service::acquire_search_model(
        &models, &manifest, &default,
    )
    .expect("query default");
    let second = crate::pipelines::indexed_search::service::acquire_search_model(
        &models,
        &manifest,
        &crate::api::context::ContextOptions {
            embedding_concurrency: Some(24),
            ..default
        },
    )
    .expect("query with refresh override");
    assert_eq!(
        models.snapshot().cached_runtimes,
        1,
        "queries share their default budget"
    );
    assert_eq!(models.snapshot().active_leases, 2);
    assert!(
        !directory.path().join("model-cache").exists(),
        "empty work does not load a model"
    );
    drop(first);
    drop(second);
    models.close();
}

#[tokio::test]
async fn composes_workspace_lifecycle_around_the_indexing_pipeline() {
    let directory = tempdir().expect("temporary directory");
    let sources = directory.path().join("sources");
    std::fs::create_dir(&sources).expect("source directory");
    std::fs::create_dir(directory.path().join("model-cache")).expect("saved model cache");
    let service = WorkspaceIndexService::new();
    let models = ModelRuntimeManager::new();
    let mut options = empty_index_options(directory.path());
    options.scan.globs = Some(vec!["sources/**".into()]);
    options.embedding.as_mut().expect("local model").cache_dir =
        Some(directory.path().join("model-cache"));
    let result = service
        .index(&models, options.clone())
        .await
        .expect("empty workspace should index");
    assert_eq!(result.files_scanned, 0);

    let info_options = InfoOptions {
        root: Some(directory.path().to_path_buf()),
        include_status: true,
    };
    let info = service
        .info(info_options.clone())
        .await
        .expect("workspace info");
    assert!(info.indexed);
    assert_eq!(info.status.expect("index status").files_stored, 0);
    assert!(info.workspace_index.is_some());
    let layout = WorkspaceLayout::new(info.root.join(".zvec-grep")).expect("layout");
    let manifest = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("manifest read")
    .expect("manifest");
    let serialized = serde_json::to_value(&manifest).expect("manifest serialization");
    assert_eq!(
        serialized["index"]["descriptor"]["embeddingConfigs"]["local/potion-code-16m-v2"]["cacheDir"],
        serde_json::json!(directory.path().join("model-cache"))
    );
    let lease = crate::pipelines::indexed_search::service::acquire_search_model(
        &models,
        &manifest,
        &crate::api::context::ContextOptions::default(),
    )
    .expect("search model");
    assert_eq!(
        models.snapshot().cached_runtimes,
        1,
        "search reuses the configured model cache"
    );
    drop(lease);

    // An incompatible physical index requires an explicit rebuild.
    write_previous_index_version(&info.home, &manifest);
    let error = service
        .index(
            &models,
            IndexOptions {
                root: Some(directory.path().to_path_buf()),
                ..IndexOptions::default()
            },
        )
        .await
        .expect_err("previous index needs rebuild");
    assert_eq!(error.code(), crate::EngineError::INDEX_INCOMPATIBLE);
    assert!(
        error
            .help()
            .expect("rebuild guidance")
            .contains("zg --index --rebuild")
    );

    service
        .index(
            &models,
            IndexOptions {
                rebuild: true,
                ..options
            },
        )
        .await
        .expect("rebuild uses explicitly supplied configuration");
    let rebuilt = super::read_workspace_manifest(
        layout.storage_dir().parent().expect("source root"),
        &layout,
    )
    .expect("manifest read")
    .expect("manifest");
    assert_eq!(rebuilt.index_version(), Some(super::CURRENT_INDEX_VERSION));
    assert_eq!(rebuilt.source_root(), manifest.source_root());
    assert_eq!(rebuilt.scan(), manifest.scan());
    assert_eq!(
        rebuilt
            .index()
            .descriptor()
            .expect("indexed workspace")
            .embedding_configs(),
        manifest
            .index()
            .descriptor()
            .expect("indexed workspace")
            .embedding_configs()
    );
    assert!(rebuilt.created_epoch_ms() >= manifest.created_epoch_ms());
    assert_ne!(rebuilt.storage_generation(), manifest.storage_generation());

    assert!(service.drop_index(&info_options).await.expect("drop index"));
    assert!(!super::directory_exists(rebuilt.layout().index_dir()).expect("storage was deleted"));
    models.close();
}

#[cfg(test)]
mod e8_device_guard_tests {
    use super::super::*;

    #[test]
    fn legacy_auto_and_accelerator_incremental_writes_fail_closed() {
        for rebuilding in [false, true] {
            assert!(
                WorkspaceIndexService::ensure_device_write_is_safe(Some(Device::Auto), rebuilding)
                    .is_err()
            );
        }
        for device in [Device::Vulkan, Device::Cuda, Device::Metal] {
            assert!(
                WorkspaceIndexService::ensure_device_write_is_safe(Some(device), false).is_err()
            );
            assert!(WorkspaceIndexService::ensure_device_write_is_safe(Some(device), true).is_ok());
        }
        for rebuilding in [false, true] {
            assert!(
                WorkspaceIndexService::ensure_device_write_is_safe(Some(Device::Cpu), rebuilding)
                    .is_ok()
            );
            assert!(WorkspaceIndexService::ensure_device_write_is_safe(None, rebuilding).is_ok());
        }
    }

    #[test]
    fn device_change_requires_rebuild_guard() {
        assert!(!device_change_requires_rebuild(
            Some(Device::Cpu),
            Some(Device::Cpu),
            false
        ));
        assert!(device_change_requires_rebuild(
            Some(Device::Cpu),
            Some(Device::Vulkan),
            false
        ));
        assert!(!device_change_requires_rebuild(
            Some(Device::Cpu),
            Some(Device::Vulkan),
            true
        ));
        assert!(!device_change_requires_rebuild(
            None,
            Some(Device::Vulkan),
            false
        ));
        assert!(!device_change_requires_rebuild(
            Some(Device::Cpu),
            Some(Device::Auto),
            false
        ));
    }
}
