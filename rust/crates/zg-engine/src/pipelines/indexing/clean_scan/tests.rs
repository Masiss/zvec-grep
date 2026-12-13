    use super::*;

    /// Each `IndexOptions` field that disqualifies the fast path, set on its
    /// own, names its reason; a plain refresh is eligible with no reason.
    #[cfg(all(unix, not(any(target_os = "espidf", target_os = "horizon"))))]
    #[test]
    fn eligibility_table_over_index_options() {
        use crate::api::index::options::{Device, EmbeddingModelSpec, WorkspaceChange};
        use crate::authorization::IndexAuthorization;

        let cases: Vec<(&str, IndexOptions, Option<CleanScanIneligibility>)> = {
            let mut cases = vec![("plain refresh", IndexOptions::default(), None)];
            let mut add = |name, reason, mutate: &dyn Fn(&mut IndexOptions)| {
                let mut options = IndexOptions::default();
                mutate(&mut options);
                cases.push((name, options, Some(reason)));
            };
            add("rebuild", CleanScanIneligibility::RebuildRequested, &|o| {
                o.rebuild = true
            });
            add(
                "reset paths",
                CleanScanIneligibility::ResetPathsRequested,
                &|o| o.reset_paths = true,
            );
            add(
                "explicit changes",
                CleanScanIneligibility::ExplicitChanges,
                &|o| o.changes = vec![WorkspaceChange::Rescan],
            );
            add(
                "custom scan rules",
                CleanScanIneligibility::CustomScanRules,
                &|o| o.scan.include_hidden = Some(true),
            );
            add(
                "embedding model",
                CleanScanIneligibility::EmbeddingConfigured,
                &|o| {
                    o.embedding = Some(EmbeddingModelSpec {
                        reference: "model".to_owned(),
                        revision: None,
                        cache_dir: None,
                        endpoint: None,
                        device: Device::Cpu,
                    });
                },
            );
            add(
                "embedding concurrency",
                CleanScanIneligibility::EmbeddingConcurrencyConfigured,
                &|o| o.embedding_concurrency = Some(1),
            );
            add(
                "remote allowed",
                CleanScanIneligibility::RemoteAllowed,
                &|o| o.allow_remote = true,
            );
            add(
                "authorized remote",
                CleanScanIneligibility::AuthorizedRemoteDestinations,
                &|o| {
                    o.authorized_remote = vec![IndexAuthorization {
                        root: PathBuf::from("/workspace"),
                        workspace_roots: Vec::new(),
                        model: String::new(),
                        endpoint: String::new(),
                        endpoint_host: String::new(),
                    }];
                },
            );
            add("saved api key", CleanScanIneligibility::SavedApiKey, &|o| {
                o.api_key = Some("key".to_owned())
            });
            add(
                "runtime api key",
                CleanScanIneligibility::RuntimeApiKey,
                &|o| o.runtime_api_key = Some("key".to_owned()),
            );
            add(
                "endpoint",
                CleanScanIneligibility::EndpointConfigured,
                &|o| o.endpoint = Some("https://example.invalid".to_owned()),
            );
            add("device", CleanScanIneligibility::DeviceConfigured, &|o| {
                o.device = Some(Device::Cpu)
            });
            add(
                "runtime device",
                CleanScanIneligibility::RuntimeDeviceConfigured,
                &|o| o.runtime_device = Some(Device::Cpu),
            );
            add(
                "model cache",
                CleanScanIneligibility::ModelCacheConfigured,
                &|o| o.model_cache = Some(PathBuf::from("/cache")),
            );
            add(
                "runtime model cache",
                CleanScanIneligibility::RuntimeModelCacheConfigured,
                &|o| o.runtime_model_cache = Some(PathBuf::from("/cache")),
            );
            cases
        };

        for (name, options, reason) in cases {
            let eligibility = eligible(&options);
            assert_eq!(eligibility.reason, reason, "{name}");
            assert_eq!(eligibility.eligible, reason.is_none(), "{name}");
        }
    }

    #[test]
    fn storage_health_receipt_does_not_change_the_storage_seal() {
        let directory = tempfile::tempdir().expect("storage root");
        fs::write(directory.path().join("scalar.0.ipc"), b"native-data").expect("native data");
        let before = hash_tree(directory.path(), None, false).expect("before seal");
        fs::write(
            directory.path().join(crate::storage::health::FILE_NAME),
            b"verified",
        )
        .expect("trust receipt");
        fs::write(directory.path().join("health.json.tmp"), b"pending")
            .expect("temporary trust receipt");
        assert_eq!(
            hash_tree(directory.path(), None, false).expect("after seal"),
            before
        );
    }

    #[test]
    fn tiny_seal_budgets_reject_oversized_files_and_entry_sets_during_enumeration() {
        let directory = tempfile::tempdir().expect("source root");
        let oversized = directory.path().join("large.bin");
        let file = fs::File::create(&oversized).expect("sparse file");
        file.set_len(32).expect("size sparse file");
        drop(file);
        let tiny_file_limit = SealLimits {
            entries: 8,
            file_bytes: 8,
            total_bytes: 16,
        };
        assert!(tree_entries(directory.path(), None, false, tiny_file_limit, None).is_err());
        assert!(
            hash_tree_with_limits(directory.path(), None, true, tiny_file_limit, None).is_err()
        );
        assert_eq!(
            optional_tree_hash_with_limits(directory.path(), None, true, tiny_file_limit, None)
                .expect("budget miss is nonfatal"),
            None
        );

        fs::remove_file(&oversized).expect("remove sparse file");
        for name in ["large-a", "large-b"] {
            fs::write(directory.path().join(name), [b'x'; 8]).expect("small file");
        }
        let tiny_total_limit = SealLimits {
            entries: 8,
            file_bytes: 8,
            total_bytes: 12,
        };
        assert!(tree_entries(directory.path(), None, false, tiny_total_limit, None).is_err());
        for name in ["large-a", "large-b"] {
            fs::remove_file(directory.path().join(name)).expect("remove small file");
        }
        for name in ["a", "b", "c"] {
            fs::write(directory.path().join(name), b"x").expect("small file");
        }
        let tiny_entry_limit = SealLimits {
            entries: 2,
            file_bytes: 8,
            total_bytes: 16,
        };
        assert!(tree_entries(directory.path(), None, false, tiny_entry_limit, None).is_err());
    }

    #[test]
    fn cancellation_is_checked_before_enumeration_and_hashing() {
        let directory = tempfile::tempdir().expect("source root");
        fs::write(directory.path().join("file"), b"payload").expect("source file");
        let signal = CancellationToken::new();
        signal.cancel();
        let error = hash_tree_with_limits(
            directory.path(),
            None,
            true,
            DEFAULT_SEAL_LIMITS,
            Some(&signal),
        )
        .expect_err("cancelled clean-scan check");
        assert_eq!(error.code(), EngineError::CANCELLED);
    }

    #[test]
    fn source_tree_seal_excludes_workspace_but_detects_same_size_content_rewrite() {
        let directory = tempfile::tempdir().expect("temp root");
        let home = directory.path().join(".zvec-grep");
        fs::create_dir(&home).expect("workspace home");
        let file = directory.path().join("source.txt");
        fs::write(&file, b"first").expect("write initial");
        fs::write(home.join(FILE_NAME), b"marker changes are excluded").expect("marker");
        let first = hash_tree(directory.path(), Some(&home), true).expect("first hash");
        fs::write(home.join(FILE_NAME), b"new marker data").expect("update marker");
        assert_eq!(
            first,
            hash_tree(directory.path(), Some(&home), true).expect("marker excluded")
        );
        fs::write(&file, b"other").expect("same-size rewrite");
        assert_ne!(
            first,
            hash_tree(directory.path(), Some(&home), true).expect("source rehash")
        );
    }

    #[test]
    fn storage_seal_detects_content_changes_and_refuses_symlinks() {
        let directory = tempfile::tempdir().expect("storage root");
        let file = directory.path().join("native.data");
        fs::write(&file, b"first").expect("initial storage");
        let before = hash_tree(directory.path(), None, false).expect("storage seal");
        fs::write(&file, b"other").expect("same-size storage rewrite");
        assert_ne!(
            before,
            hash_tree(directory.path(), None, false).expect("updated seal")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = tempfile::tempdir().expect("external directory");
            symlink(outside.path(), directory.path().join("external")).expect("storage symlink");
            assert!(hash_tree(directory.path(), None, false).is_err());
        }
    }

    #[test]
    fn invalid_and_oversized_hints_are_nonfatal_misses_and_invalidate_cleanly() {
        let directory = tempfile::tempdir().expect("workspace home");
        fs::write(path(directory.path()), b"broken").expect("corrupt hint");
        assert!(read(directory.path()).is_none());
        fs::write(
            path(directory.path()),
            vec![b'x'; usize::try_from(MAX_HINT_BYTES).expect("hint limit fits usize") + 1],
        )
        .expect("oversized hint");
        assert!(read(directory.path()).is_none());
        invalidate(directory.path());
        assert!(read(directory.path()).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let external = tempfile::tempdir().expect("external marker");
            fs::write(external.path().join("snapshot"), b"not a marker").expect("external file");
            symlink(external.path().join("snapshot"), path(directory.path()))
                .expect("marker symlink");
            assert!(read(directory.path()).is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn tree_hash_detects_same_size_rewrite_with_restored_mtime() {
        use std::process::Command;

        let directory = tempfile::tempdir().expect("temp root");
        let reference = directory.path().join("reference");
        let file = directory.path().join("source.txt");
        fs::write(&reference, b"x").expect("reference file");
        fs::write(&file, b"first").expect("write initial");
        assert!(
            Command::new("touch")
                .args([
                    "-r",
                    reference.to_str().expect("UTF-8 reference path"),
                    file.to_str().expect("UTF-8 source path")
                ])
                .status()
                .expect("touch reference mtime")
                .success()
        );
        let first_mtime = fs::metadata(&file)
            .expect("metadata")
            .modified()
            .expect("mtime");
        let first = hash_tree(directory.path(), None, true).expect("first hash");
        fs::write(&file, b"other").expect("same-size rewrite");
        assert!(
            Command::new("touch")
                .args([
                    "-r",
                    reference.to_str().expect("UTF-8 reference path"),
                    file.to_str().expect("UTF-8 source path")
                ])
                .status()
                .expect("restore mtime")
                .success()
        );
        assert_eq!(
            first_mtime,
            fs::metadata(&file)
                .expect("metadata")
                .modified()
                .expect("restored mtime")
        );
        assert_ne!(
            first,
            hash_tree(directory.path(), None, true).expect("second hash")
        );
    }
