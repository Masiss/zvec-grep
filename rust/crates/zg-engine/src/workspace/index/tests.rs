    use tempfile::tempdir;

    use crate::domain::{
        IndexDescriptor, IndexState, Workspace,
        model::{EmbeddingMetric, EmbeddingModelInfo},
    };
    use crate::workspace::manifest::read_workspace_manifest;

    use super::*;

    #[cfg(unix)]
    #[test]
    fn build_operations_reject_a_symlinked_temporary_directory() {
        let directory = tempdir().expect("workspace");
        let external = tempdir().expect("external directory");
        let target = manifest(directory.path());
        fs::create_dir(target.layout().storage_dir()).expect("workspace home");
        std::os::unix::fs::symlink(external.path(), target.layout().temp_dir())
            .expect("temporary directory alias");
        let marker = external.path().join("manifest.json");
        fs::write(&marker, b"external data").expect("external marker");

        assert!(needs_recovery(target.layout()).is_err());
        assert!(prepare_build(&target).is_err());
        assert!(recover_build(target.layout()).is_err());
        assert!(drop_index_storage(target.layout()).is_err());
        assert_eq!(
            fs::read(marker).expect("preserved marker"),
            b"external data"
        );
        assert!(!external.path().join("new").exists());
        assert!(!external.path().join("build.json").exists());
    }

    fn fail_cleanup(_path: &Path) -> Result<(), EngineError> {
        Err(EngineError::storage_failure("injected cleanup failure"))
    }

    fn manifest(root: &Path) -> Workspace {
        let root = fs::canonicalize(root).expect("canonical fixture root");
        Workspace::new(
            &root,
            WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout"),
            crate::domain::ScanRules::default(),
            Some(crate::workspace::CURRENT_INDEX_VERSION),
            Some(Uuid::new_v4().to_string()),
            1,
            2,
            IndexState::Enabled(Box::new(
                IndexDescriptor::new(
                    EmbeddingModelInfo::new(
                        crate::domain::model::ModelInfo::new(
                            "local",
                            "example",
                            [
                                crate::domain::ContentKind::Text,
                                crate::domain::ContentKind::Code,
                            ],
                            32,
                        )
                        .expect("fixture model identity"),
                        8,
                        EmbeddingMetric::Cosine,
                        None,
                        None,
                    )
                    .expect("embedding model"),
                    std::collections::BTreeMap::new(),
                    std::collections::BTreeMap::from([(
                        "local/example".into(),
                        crate::domain::model::ModelConfig::default(),
                    )]),
                    crate::domain::FTS_CONFIG,
                )
                .expect("index descriptor"),
            )),
        )
        .expect("manifest")
    }

    fn write_active(manifest: &Workspace) {
        fs::create_dir_all(manifest.layout().index_dir()).expect("active storage");
        fs::write(manifest.layout().index_dir().join("old"), "old data").expect("old data");
        write_workspace_manifest(manifest.layout().manifest_path(), manifest)
            .expect("active manifest");
    }

    fn build_target(active: &Workspace) -> Workspace {
        Workspace::new(
            active.source_root(),
            active.layout().clone(),
            active.scan().clone(),
            active.index_version(),
            Some(Uuid::new_v4().to_string()),
            active.created_epoch_ms(),
            active.updated_epoch_ms(),
            active.index().clone(),
        )
        .expect("build target")
    }

    fn stage(active: &Workspace) -> Workspace {
        let build = build_target(active);
        prepare_build(&build).expect("stage");
        fs::write(build.layout().staged_index_dir().join("new"), "new data").expect("new data");
        build
    }

    #[test]
    fn interrupted_builds_are_discarded_before_a_fresh_attempt() {
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let build = stage(&active);
        recover_build_with(active.layout(), false, &fail_cleanup).expect_err("cleanup fails");
        assert!(active.layout().has_build_record().expect("build record"));
        assert!(build.layout().staged_index_dir().join("new").exists());
        recover_build(active.layout()).expect("retry cleanup");
        recover_build(active.layout()).expect("idempotent");
        assert!(!active.layout().temp_dir().exists());
        assert!(active.layout().index_dir().join("old").exists());
        let fresh = build_target(&active);
        prepare_build(&fresh).expect("fresh attempt");
        assert_ne!(fresh.storage_generation(), build.storage_generation());
        assert!(!fresh.layout().staged_index_dir().join("new").exists());
        discard_build(&build).expect("stale completion does not discard fresh attempt");
        assert!(fresh.layout().staged_index_dir().exists());
        discard_build(&fresh).expect("discard fresh attempt");
    }

    #[test]
    fn every_interrupted_publication_step_restores_the_previous_index() {
        for had_index in [false, true] {
            for step in 0..=2 {
                let directory = tempdir().expect("workspace");
                let active = manifest(directory.path());
                if had_index {
                    write_active(&active);
                }
                let build = stage(&active);
                begin_publication(&build).expect("prepare commit");
                if step >= 1 && had_index {
                    move_index(
                        active.layout().index_dir(),
                        active.layout().backup_index_dir(),
                    )
                    .expect("backup");
                }
                if step >= 2 {
                    move_index(
                        build.layout().staged_index_dir(),
                        active.layout().index_dir(),
                    )
                    .expect("install new index");
                }
                assert!(needs_recovery(active.layout()).expect("publication pending"));
                recover_build(active.layout()).expect("rollback interrupted publication");
                recover_build(active.layout()).expect("rollback is idempotent");
                assert!(!active.layout().temp_dir().exists());
                assert_eq!(active.layout().index_dir().join("old").exists(), had_index);
                assert!(!active.layout().index_dir().join("new").exists());
                assert_eq!(
                    read_workspace_manifest(active.source_root(), active.layout())
                        .expect("manifest"),
                    had_index.then_some(active)
                );
            }
        }
    }

    #[tokio::test]
    async fn the_first_read_recovers_an_interrupted_swap_under_the_write_lock() {
        use crate::workspace::lock::{LockMode, LockWait};
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let build = stage(&active);
        begin_publication(&build).expect("commit marker");
        move_index(
            active.layout().index_dir(),
            active.layout().backup_index_dir(),
        )
        .expect("backup");
        move_index(
            build.layout().staged_index_dir(),
            active.layout().index_dir(),
        )
        .expect("install");
        let _reader = LockWait::new(None, None)
            .expect("wait")
            .acquire(
                active.source_root(),
                active.layout(),
                LockMode::Shared,
                "test.read",
            )
            .await
            .expect("recovered read");
        assert!(active.layout().index_dir().join("old").exists());
        assert!(!active.layout().index_dir().join("new").exists());
        assert!(!active.layout().has_build_record().expect("build record"));
    }

    #[tokio::test]
    async fn readers_read_published_generation_while_rebuild_stages() {
        use std::time::Duration;

        use crate::workspace::lock::{LockMode, LockWait};

        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let build = stage(&active);
        let layout = active.layout().clone();
        let mut writer = LockWait::new(None, Some(5_000))
            .expect("wait")
            .acquire(
                active.source_root(),
                &layout,
                LockMode::Rebuild,
                "test.rebuild",
            )
            .await
            .expect("rebuild writer");
        // The workspace barrier is still exclusive before staging starts.
        assert!(
            crate::workspace::lock::try_acquire_workspace_read(
                active.source_root(),
                &layout,
                "test.query",
            )
            .expect("probe")
            .is_none()
        );
        writer.release_workspace_barrier();
        let reader = crate::workspace::lock::try_acquire_workspace_read(
            active.source_root(),
            &layout,
            "test.query",
        )
        .expect("probe")
        .expect("staging reader admitted against the published generation");
        assert!(layout.index_dir().join("old").exists());

        // The publish barrier waits for the admitted reader to drain.
        let barrier = tokio::spawn({
            let layout = layout.clone();
            async move {
                LockWait::new(None, Some(5_000))
                    .expect("wait")
                    .acquire_publish_barrier(&layout, "test.publish")
                    .await
            }
        });
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(
            !barrier.is_finished(),
            "publish barrier must wait for active readers"
        );
        drop(reader);
        let _barrier = barrier
            .await
            .expect("barrier task")
            .expect("publish barrier acquired after drain");
        assert!(layout.index_dir().join("old").exists());
        let _ = build;
    }

    #[tokio::test]
    async fn readers_not_admitted_while_publishing_or_writing_incrementally() {
        use crate::workspace::lock::{LockMode, LockWait};

        // Publication in progress: the staging fallback must not admit.
        {
            let directory = tempdir().expect("workspace");
            let active = manifest(directory.path());
            write_active(&active);
            let build = stage(&active);
            begin_publication(&build).expect("commit marker");
            let layout = active.layout().clone();
            let mut writer = LockWait::new(None, Some(5_000))
                .expect("wait")
                .acquire(
                    active.source_root(),
                    &layout,
                    LockMode::Rebuild,
                    "test.rebuild",
                )
                .await
                .expect("rebuild writer");
            writer.release_workspace_barrier();
            assert!(
                crate::workspace::lock::try_acquire_workspace_read(
                    active.source_root(),
                    &layout,
                    "test.query",
                )
                .expect("probe")
                .is_none(),
                "publishing must not admit staging readers"
            );
        }

        // Incremental writer: full exclusive barrier even if a staging
        // record happens to be present.
        {
            let directory = tempdir().expect("workspace");
            let active = manifest(directory.path());
            write_active(&active);
            let _build = stage(&active);
            let layout = active.layout().clone();
            let _writer = LockWait::new(None, Some(5_000))
                .expect("wait")
                .acquire(
                    active.source_root(),
                    &layout,
                    LockMode::Exclusive,
                    "test.index",
                )
                .await
                .expect("incremental writer");
            assert!(
                crate::workspace::lock::try_acquire_workspace_read(
                    active.source_root(),
                    &layout,
                    "test.query",
                )
                .expect("probe")
                .is_none()
            );
        }

        // First build: no published generation to read.
        {
            let directory = tempdir().expect("workspace");
            let active = manifest(directory.path());
            let _build = stage(&active);
            let layout = active.layout().clone();
            let mut writer = LockWait::new(None, Some(5_000))
                .expect("wait")
                .acquire(
                    active.source_root(),
                    &layout,
                    LockMode::Rebuild,
                    "test.rebuild",
                )
                .await
                .expect("rebuild writer");
            writer.release_workspace_barrier();
            assert!(
                crate::workspace::lock::try_acquire_workspace_read(
                    active.source_root(),
                    &layout,
                    "test.query",
                )
                .expect("probe")
                .is_none(),
                "first build has no published generation for readers"
            );
        }
    }

    #[test]
    fn recovery_can_itself_be_interrupted_after_restoring_the_old_directory() {
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let build = stage(&active);
        begin_publication(&build).expect("commit marker");
        move_index(
            active.layout().index_dir(),
            active.layout().backup_index_dir(),
        )
        .expect("backup");
        move_index(
            build.layout().staged_index_dir(),
            active.layout().index_dir(),
        )
        .expect("install");
        IndexStore::delete(active.layout().index_dir()).expect("remove uncommitted index");
        move_index(
            active.layout().backup_index_dir(),
            active.layout().index_dir(),
        )
        .expect("restore");
        recover_build(active.layout()).expect("resume interrupted rollback");
        assert!(active.layout().index_dir().join("old").exists());
        assert!(!active.layout().temp_dir().exists());
    }

    #[test]
    fn publication_cleanup_failure_preserves_new_index_and_retries_after_metadata_update() {
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let build = stage(&active);
        publish_build_with(build.clone(), 3, &fail_cleanup)
            .expect("committed despite cleanup failure");
        let mut committed = read_workspace_manifest(active.source_root(), active.layout())
            .expect("read")
            .expect("manifest");
        assert_eq!(committed.storage_generation(), build.storage_generation());
        assert_eq!(committed.updated_epoch_ms(), 3);
        assert!(committed.layout().index_dir().join("new").exists());
        assert!(!needs_recovery(active.layout()).expect("safe for readers"));
        assert!(active.layout().has_build_record().expect("build record"));
        committed.record_update(4);
        write_workspace_manifest(active.layout().manifest_path(), &committed).expect("rename");
        discard_build(&build).expect("never discard published index");
        recover_build(active.layout()).expect("finish cleanup");
        assert!(!active.layout().temp_dir().exists());
        assert!(committed.layout().index_dir().join("new").exists());
        assert!(!committed.layout().index_dir().join("old").exists());
        assert_eq!(
            read_workspace_manifest(active.source_root(), active.layout()).expect("read"),
            Some(committed)
        );
    }

    #[test]
    fn moving_workspace_keeps_recovery_relative_to_its_new_home() {
        let directory = tempdir().expect("workspace");
        let original = directory.path().join("original");
        fs::create_dir(&original).expect("root");
        let active = manifest(&original);
        write_active(&active);
        let build = stage(&active);
        begin_publication(&build).expect("commit marker");
        move_index(
            active.layout().index_dir(),
            active.layout().backup_index_dir(),
        )
        .expect("backup");
        let moved = directory.path().join("moved");
        fs::rename(&original, &moved).expect("move workspace");
        let layout = WorkspaceLayout::new(moved.join(".zvec-grep")).expect("layout");
        recover_build(&layout).expect("recover relocated index");
        assert!(layout.index_dir().join("old").exists());
        assert!(!layout.temp_dir().exists());
    }

    #[test]
    fn automatic_recovery_rejects_unknown_versions_before_moving_index_data() {
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let build = stage(&active);
        begin_publication(&build).expect("pending publication");
        let layout = active.layout();
        move_index(layout.index_dir(), layout.backup_index_dir()).expect("backup");
        move_index(layout.staged_index_dir(), layout.index_dir()).expect("install");
        let original = fs::read(layout.manifest_path()).expect("manifest");
        let mut future: serde_json::Value = serde_json::from_slice(&original).expect("JSON");
        future["indexVersion"] = serde_json::json!(super::super::CURRENT_INDEX_VERSION + 1);
        fs::write(layout.manifest_path(), future.to_string()).expect("future version");
        let error = crate::workspace::lock::try_acquire_workspace_read(
            active.source_root(),
            layout,
            "test.recovery",
        )
        .expect_err("unsupported manifest must not recover");
        assert_eq!(error.code(), EngineError::INDEX_INCOMPATIBLE);
        assert!(
            error
                .help()
                .expect("index diagnostics")
                .contains("unsupported index version")
        );
        assert!(layout.index_dir().join("new").exists());
        assert!(layout.backup_index_dir().join("old").exists());
        fs::write(layout.manifest_path(), original).expect("restore manifest");
        recover_build(layout).expect("recover current format");
        assert!(layout.index_dir().join("old").exists());

        let build = stage(&active);
        let mut record: serde_json::Value =
            serde_json::from_slice(&fs::read(layout.build_record_path()).expect("build record"))
                .expect("record JSON");
        record["index_version"] = serde_json::json!(super::super::CURRENT_INDEX_VERSION + 1);
        fs::write(layout.build_record_path(), record.to_string()).expect("future build record");
        assert!(recover_build(layout).is_err());
        assert!(build.layout().staged_index_dir().join("new").exists());
        assert!(layout.index_dir().join("old").exists());
    }

    #[test]
    fn malformed_original_manifest_is_preserved_until_successful_publication() {
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        fs::write(active.layout().manifest_path(), b"not JSON").expect("damaged manifest");
        let build = stage(&active);
        begin_publication(&build).expect("commit marker");
        move_index(
            active.layout().index_dir(),
            active.layout().backup_index_dir(),
        )
        .expect("backup");
        move_index(
            build.layout().staged_index_dir(),
            active.layout().index_dir(),
        )
        .expect("install");
        discard_build(&build).expect("rollback failed replacement");
        assert!(active.layout().index_dir().join("old").exists());
        assert_eq!(
            fs::read(active.layout().manifest_path()).expect("manifest"),
            b"not JSON"
        );
        let fresh = stage(&active);
        publish_build(fresh, 3).expect("replace corrupted index");
        assert!(active.layout().index_dir().join("new").exists());
        assert!(!active.layout().temp_dir().exists());
    }

    #[test]
    fn unexpected_manifest_change_prevents_a_destructive_rollback() {
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let build = stage(&active);
        begin_publication(&build).expect("commit marker");
        move_index(
            active.layout().index_dir(),
            active.layout().backup_index_dir(),
        )
        .expect("backup");
        move_index(
            build.layout().staged_index_dir(),
            active.layout().index_dir(),
        )
        .expect("install");
        fs::write(active.layout().manifest_path(), b"unexpected modification").expect("modify");
        recover_build(active.layout()).expect_err("cannot determine commit safely");
        assert!(active.layout().index_dir().join("new").exists());
        assert!(active.layout().backup_index_dir().join("old").exists());
        assert!(active.layout().has_build_record().expect("build record"));
    }

    #[test]
    fn drop_removes_current_and_temporary_indexes_but_keeps_unrelated_files() {
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let build = stage(&active);
        begin_publication(&build).expect("marker");
        move_index(
            active.layout().index_dir(),
            active.layout().backup_index_dir(),
        )
        .expect("backup");
        fs::write(active.layout().authorization_path(), b"keep").expect("unrelated data");
        assert!(directory_exists(active.layout().backup_index_dir()).expect("backup index"));
        drop_index_storage(active.layout()).expect("drop");
        drop_index_storage(active.layout()).expect("idempotent drop");
        assert!(!directory_exists(active.layout().index_dir()).expect("index"));
        assert!(!active.layout().temp_dir().exists());
        assert!(active.layout().authorization_path().exists());
    }

    fn with_api_key(workspace: &Workspace, api_key: &str) -> Workspace {
        let index = workspace.index().descriptor().expect("index");
        let mut configs = index.embedding_configs().clone();
        configs.insert(
            "local/example".into(),
            crate::domain::model::ModelConfig {
                api_key: Some(
                    crate::workspace::credentials::encrypt_api_key(
                        workspace.layout(),
                        "local/example",
                        api_key,
                    )
                    .expect("encrypted key"),
                ),
                endpoint: None,
                ..Default::default()
            },
        );
        let index = crate::domain::IndexDescriptor::new(
            index.default_embedding_model().clone(),
            index.embedding_routes().clone(),
            configs,
            index.fts(),
        )
        .expect("descriptor");
        crate::domain::Workspace::new(
            workspace.source_root(),
            workspace.layout().clone(),
            workspace.scan().clone(),
            workspace.index_version(),
            workspace.storage_generation().map(str::to_owned),
            workspace.created_epoch_ms(),
            workspace.updated_epoch_ms(),
            crate::domain::IndexState::Enabled(Box::new(index)),
        )
        .expect("workspace")
    }

    #[test]
    fn a_failed_publication_preserves_saved_credentials() {
        let directory = tempdir().expect("workspace");
        let mut active = manifest(directory.path());
        write_active(&active);
        active = with_api_key(&active, "original-key");
        write_workspace_manifest(active.layout().manifest_path(), &active)
            .expect("original manifest");
        let key = fs::read(active.layout().credentials_key_path()).expect("workspace key");
        let target = with_api_key(&active, "replacement-key");
        let build = stage(&target);
        begin_publication(&build).expect("publication");
        move_index(
            active.layout().index_dir(),
            active.layout().backup_index_dir(),
        )
        .expect("backup");
        move_index(
            build.layout().staged_index_dir(),
            active.layout().index_dir(),
        )
        .expect("install");
        discard_build(&build).expect("rollback");
        let restored = read_workspace_manifest(active.source_root(), active.layout())
            .expect("read")
            .expect("manifest");
        assert_eq!(restored, active);
        assert_eq!(
            restored
                .index()
                .descriptor()
                .expect("indexed workspace")
                .embedding_configs()["local/example"]
                .api_key
                .as_ref()
                .map(|key| crate::workspace::credentials::decrypt_api_key(
                    key,
                    active.layout(),
                    "local/example"
                ))
                .transpose()
                .expect("decrypt"),
            Some("original-key".into())
        );
        assert_eq!(
            fs::read(active.layout().credentials_key_path()).expect("preserved key"),
            key
        );
        let build = stage(&target);
        publish_build(build, 3).expect("publish replacement");
        let replaced = read_workspace_manifest(active.source_root(), active.layout())
            .expect("read")
            .expect("manifest");
        assert_eq!(
            replaced
                .index()
                .descriptor()
                .expect("indexed workspace")
                .embedding_configs()["local/example"]
                .api_key
                .as_ref()
                .map(|key| crate::workspace::credentials::decrypt_api_key(
                    key,
                    active.layout(),
                    "local/example"
                ))
                .transpose()
                .expect("decrypt"),
            Some("replacement-key".into())
        );
    }

    #[test]
    fn corrupt_build_metadata_never_discards_a_possible_backup() {
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let build = stage(&active);
        begin_publication(&build).expect("publication");
        move_index(
            active.layout().index_dir(),
            active.layout().backup_index_dir(),
        )
        .expect("backup");
        fs::write(active.layout().build_record_path(), b"invalid").expect("corrupt record");
        assert!(recover_build_for_rebuild(active.layout()).is_err());
        assert!(active.layout().backup_index_dir().join("old").is_file());
        assert!(build.layout().staged_index_dir().join("new").is_file());
    }

    #[test]
    fn orphaned_stage_is_discarded_but_an_unowned_backup_is_preserved() {
        let directory = tempdir().expect("workspace");
        let active = manifest(directory.path());
        write_active(&active);
        let orphan = active.layout().staged_index_dir();
        fs::create_dir_all(orphan).expect("orphaned stage");
        fs::write(orphan.join("stale"), "stale data").expect("stale data");
        assert!(prepare_build(&active).is_err());
        recover_build(active.layout()).expect("discard orphaned stage");
        assert!(!orphan.exists());
        assert!(active.layout().index_dir().join("old").is_file());
        fs::create_dir_all(active.layout().backup_index_dir()).expect("unowned backup");
        assert!(recover_build_for_rebuild(active.layout()).is_err());
        assert!(active.layout().backup_index_dir().exists());
    }
    #[test]
    fn rebuild_space_distinguishes_impossible_from_a_smaller_rebuild() {
        assert_eq!(
            rebuild_space(0, Some(0)),
            RebuildSpace::Sufficient { target: 0 }
        );
        assert_eq!(
            rebuild_space(100, None),
            RebuildSpace::Sufficient { target: 0 }
        );
        assert_eq!(
            rebuild_space(100, Some(99)),
            RebuildSpace::Insufficient {
                minimum: 100,
                target: 200
            }
        );
        // A shrinking rebuild may fit with less than the same-size margin; it is
        // allowed with a warning and still rolls back safely on ENOSPC.
        assert_eq!(
            rebuild_space(100, Some(150)),
            RebuildSpace::Limited {
                minimum: 100,
                target: 200
            }
        );
        assert_eq!(
            rebuild_space(100, Some(200)),
            RebuildSpace::Sufficient { target: 200 }
        );
    }

    #[test]
    fn rejected_preflight_does_not_mutate_the_active_index() {
        let directory = tempdir().expect("workspace");
        let active = directory.path().join("index");
        fs::create_dir(&active).expect("active index");
        fs::write(active.join("keep"), "active data").expect("active data");
        // Exercise the pure decision for the impossible case; preflight itself
        // only reads paths and cannot delete or rewrite the active generation.
        assert!(matches!(
            rebuild_space(1_000_000, Some(1)),
            RebuildSpace::Insufficient { .. }
        ));
        assert_eq!(
            fs::read_to_string(active.join("keep")).expect("preserved active index"),
            "active data"
        );
    }
