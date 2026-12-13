    use super::*;

    #[test]
    fn model_cache_skips_unusable_workspace_preferences() {
        const CHILD: &str = "ZG_TEST_MODEL_CACHE_RESOLUTION";
        if std::env::var_os(CHILD).is_none() {
            for environment in [None, Some("environment-models")] {
                let mut command =
                    std::process::Command::new(std::env::current_exe().expect("test executable"));
                command
                    .args([
                        "--exact",
                        "config::tests::model_cache_skips_unusable_workspace_preferences",
                    ])
                    .env(CHILD, "1")
                    .env_remove("ZVEC_GREP_MODEL_CACHE");
                if let Some(environment) = environment {
                    command.env("ZVEC_GREP_MODEL_CACHE", environment);
                }
                let output = command.output().expect("isolated cache resolution test");
                assert!(
                    output.status.success(),
                    "{}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr),
                );
                assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            }
            return;
        }

        let directory = tempfile::tempdir().expect("cache preferences");
        let existing = directory.path().join("existing");
        fs::create_dir(&existing).expect("empty saved cache");
        let file = directory.path().join("file");
        fs::write(&file, b"not a directory").expect("invalid saved cache");
        let missing = directory.path().join("missing");
        let global = directory.path().join("global");
        let explicit = directory.path().join("explicit");
        let config = json!({"defaults": {"modelCacheDir": global}});
        let environment = std::env::var_os("ZVEC_GREP_MODEL_CACHE").map(PathBuf::from);

        assert_eq!(
            model_cache(&GlobalConfig::from_normalized(config.clone()).expect("typed config"), Some(explicit.clone()), Some(existing.clone())),
            Some(explicit.clone())
        );
        assert_eq!(
            model_cache(&GlobalConfig::from_normalized(config.clone()).expect("typed config"), None, Some(existing.clone())),
            environment.clone().or(Some(existing.clone()))
        );
        for saved in [
            missing.clone(),
            file.clone(),
            PathBuf::from("relative-models"),
        ] {
            assert_eq!(
                model_cache(&GlobalConfig::from_normalized(config.clone()).expect("typed config"), None, Some(saved.clone())),
                environment.clone().or(Some(global.clone()))
            );
            assert_eq!(model_cache(&GlobalConfig::default(), None, Some(saved)), environment);
        }
        assert!(!explicit.exists());
        assert!(!global.exists());
        assert!(!missing.exists());
        assert_eq!(fs::read(&file).expect("saved file"), b"not a directory");
        assert_eq!(fs::read_dir(existing).expect("saved cache").count(), 0);
    }

    #[test]
    fn cuda_release_defaults_to_automatic_device_selection() {
        let expected = if cfg!(all(
            feature = "cuda",
            any(target_os = "linux", target_os = "windows"),
            target_arch = "x86_64"
        )) {
            Some(Device::Auto)
        } else {
            None
        };
        assert_eq!(default_runtime_device(), expected);
    }

    #[test]
    fn defaults_accept_only_current_single_model_settings() {
        let directory = tempfile::tempdir().expect("config directory");
        let path = directory.path().join("config.json");
        for defaults in [
            json!({"unknownDefault": "value"}),
            json!({"embeddingRoutes": {"text": "one", "image": "two"}}),
            json!({"embedding": ["one", "two"]}),
        ] {
            fs::write(
                &path,
                serde_json::to_vec(&json!({"version":1,"defaults":defaults})).expect("json"),
            )
            .expect("configuration");
            assert!(read_at(&path).is_err());
        }
        fs::write(
            &path,
            serde_json::to_vec(&json!({
                "version":1,"defaults":{"embedding":"local/test", "modelCacheDir":"cache"}
            }))
            .expect("json"),
        )
        .expect("configuration");
        read_at(&path).expect("single model defaults");
    }

    #[test]
    fn daemon_scheduler_config_is_bounded_and_defaults_each_lane() {
        let parsed = parse_global_config(&json!({
            "version": 1,
            "daemon": {"scheduler": {"manual_concurrency": 2, "watch_concurrency": 3, "queue_capacity": 128}}
        })).expect("scheduler config");
        assert_eq!(parsed["daemon"]["scheduler"]["manual_concurrency"], 2);
        assert_eq!(parsed["daemon"]["scheduler"]["watch_concurrency"], 3);
        assert_eq!(parsed["daemon"]["scheduler"]["queue_capacity"], 128);
        for invalid in [
            json!({"version":1,"daemon":{"scheduler":{"manual_concurrency":0}}}),
            json!({"version":1,"daemon":{"scheduler":{"watch_concurrency":65}}}),
            json!({"version":1,"daemon":{"scheduler":{"queue_capacity":0}}}),
            json!({"version":1,"daemon":{"scheduler":{"unknown":1}}}),
        ] {
            assert!(parse_global_config(&invalid).is_err(), "{invalid}");
        }
        assert_eq!(
            DaemonSchedulerOptions::default(),
            DaemonSchedulerOptions {
                manual_concurrency: 1,
                watch_concurrency: 1,
                queue_capacity: 64
            }
        );
    }

    #[test]
    fn global_config_rejects_invalid_nested_fields() {
        let invalid = [
            (json!({"version": 1, "unknown": true}), "config.unknown"),
            (
                json!({"version": 1, "defaults": {"embedding": null}}),
                "defaults.embedding",
            ),
            (
                json!({"version": 1, "defaults": {"modelCacheDir": "  "}}),
                "defaults.modelCacheDir",
            ),
            (json!({"version": 1, "providers": []}), "providers"),
            (
                json!({"version": 1, "providers": {"Qwen": {}}}),
                "providers.Qwen",
            ),
            (
                json!({"version": 1, "providers": {"qwen": null}}),
                "providers.qwen",
            ),
            (
                json!({"version": 1, "providers": {"qwen": {"apiKey": "  "}}}),
                "providers.qwen.apiKey",
            ),
            (
                json!({"version": 1, "providers": {"qwen": {"apiKey": 12345}}}),
                "providers.qwen.apiKey",
            ),
            (
                json!({"version": 1, "providers": {"qwen": {"secret": true}}}),
                "providers.qwen.secret",
            ),
        ];
        assert_invalid_configs(&invalid);
    }

    #[test]
    fn global_config_rejects_invalid_models() {
        let invalid = [
            (json!({"version": 1, "models": []}), "models"),
            (
                json!({"version": 1, "models": {"bad/reference/extra": {}}}),
                "models.bad/reference/extra",
            ),
            (
                json!({"version": 1, "models": {"qwen/model": null}}),
                "models.qwen/model",
            ),
            (
                json!({"version": 1, "models": {"qwen/model": {"unknown": true}}}),
                "models.qwen/model.unknown",
            ),
            (
                json!({"version": 1, "models": {"qwen/model": {"endpoint": "  "}}}),
                "models.qwen/model.endpoint",
            ),
            (
                json!({"version": 1, "models": {"qwen/model": {"endpoint": "ftp://example.test"}}}),
                "models.qwen/model.endpoint",
            ),
            (
                json!({"version": 1, "models": {"qwen/model": {"device": "cpu"}}}),
                "models.qwen/model.device",
            ),
            (
                json!({"version": 1, "models": {"local/model": {"endpoint": "https://example.test"}}}),
                "models.local/model.endpoint",
            ),
            (
                json!({"version": 1, "models": {"local/model": {"device": "gpu"}}}),
                "models.local/model.device",
            ),
        ];
        assert_invalid_configs(&invalid);
    }

    #[test]
    fn global_config_rejects_invalid_client_fields() {
        let invalid = [
            (json!({"version": 1, "client": []}), "client"),
            (
                json!({"version": 1, "client": {"mode": "invalid"}}),
                "client.mode",
            ),
            (
                json!({"version": 1, "client": {"serverUrl": null}}),
                "client.serverUrl",
            ),
            (
                json!({"version": 1, "client": {"serverUrl": "  "}}),
                "client.serverUrl",
            ),
            (
                json!({"version": 1, "client": {"unknown": true}}),
                "client.unknown",
            ),
        ];
        assert_invalid_configs(&invalid);
    }

    #[test]
    fn global_config_rejects_invalid_server_fields() {
        let invalid = [
            (json!({"version": 1, "server": []}), "server"),
            (
                json!({"version": 1, "server": {"host": "  "}}),
                "server.host",
            ),
            (json!({"version": 1, "server": {"port": 0}}), "server.port"),
            (json!({"version": 1, "server": {"port": -1}}), "server.port"),
            (
                json!({"version": 1, "server": {"port": 1.5}}),
                "server.port",
            ),
            (
                json!({"version": 1, "server": {"port": 65_536}}),
                "server.port",
            ),
            (
                json!({"version": 1, "server": {"port": "8123"}}),
                "server.port",
            ),
            (
                json!({"version": 1, "server": {"port": null}}),
                "server.port",
            ),
            (
                json!({"version": 1, "server": {"unknown": true}}),
                "server.unknown",
            ),
        ];
        assert_invalid_configs(&invalid);
    }

    fn assert_invalid_configs(invalid: &[(Value, &str)]) {
        for (value, field) in invalid {
            let error = parse_global_config(value).expect_err(field);
            assert!(
                error.message().contains(field),
                "{field}: {}",
                error.message()
            );
            assert!(!error.message().contains("12345"));
        }
    }

    #[test]
    fn global_config_normalizes_strings_and_omits_empty_sections() {
        let value = parse_global_config(&json!({
            "version": 1.0,
            "defaults": {"embedding": " local/model ", "modelCacheDir": " cache "},
            "providers": {"qwen": {"apiKey": " secret "}, "unused": {}},
            "models": {
                "qwen/model": {"endpoint": " https://example.test/embeddings "},
                "local/model": {"device": "cpu"},
                "local/empty": {}
            },
            "client": {"mode": "server", "serverUrl": " custom-url "},
            "server": {"host": " ::1 ", "port": 8123.0},
            "log": {}
        }))
        .expect("valid global config");
        assert_eq!(
            value,
            json!({
                "version": 1,
                "defaults": {"embedding": "local/model", "modelCacheDir": "cache"},
                "providers": {"qwen": {"apiKey": "secret"}},
                "models": {
                    "qwen/model": {"endpoint": "https://example.test/embeddings"},
                    "local/model": {"device": "cpu"}
                },
                "client": {"mode": "server", "serverUrl": "custom-url"},
                "server": {"host": "::1", "port": 8123}
            })
        );
        assert_eq!(GlobalConfig::from_normalized(value.clone()).expect("typed config").listen_address().expect("listen"), "[::1]:8123");
        assert_eq!(GlobalConfig::from_normalized(value.clone()).expect("typed config").server_url().expect("url"), "custom-url");
    }

    #[test]
    fn configured_server_url_uses_listen_when_client_url_is_absent() {
        let defaults = parse_global_config(&json!({"version": 1})).expect("default config");
        assert_eq!(
            GlobalConfig::from_normalized(defaults.clone()).expect("typed config").listen_address().expect("listen"),
            "127.0.0.1:7999"
        );
        assert_eq!(
            GlobalConfig::from_normalized(defaults.clone()).expect("typed config").server_url().expect("url"),
            "http://127.0.0.1:7999/mcp"
        );

        let ipv6 =
            parse_global_config(&json!({"version": 1, "server": {"host": "::1", "port": 8123}}))
                .expect("IPv6 config");
        assert_eq!(
            GlobalConfig::from_normalized(ipv6.clone()).expect("typed config").server_url().expect("url"),
            "http://[::1]:8123/mcp"
        );

        let bracketed =
            parse_global_config(&json!({"version": 1, "server": {"host": "[::1]", "port": 8123}}))
                .expect("bracketed IPv6 config");
        assert_eq!(
            GlobalConfig::from_normalized(bracketed.clone()).expect("typed config").listen_address().expect("bracketed listen"),
            "[::1]:8123"
        );
        assert_eq!(
            GlobalConfig::from_normalized(bracketed.clone()).expect("typed config").server_url().expect("bracketed URL"),
            "http://[::1]:8123/mcp"
        );

        let localhost = parse_global_config(
            &json!({"version": 1, "server": {"host": "LOCALHOST", "port": 8124}}),
        )
        .expect("localhost config");
        assert_eq!(
            GlobalConfig::from_normalized(localhost.clone()).expect("typed config").listen_address().expect("listen"),
            "localhost:8124"
        );

        let invalid = parse_global_config(&json!({"version": 1, "server": {"host": "0.0.0.0"}}))
            .expect("host passes schema validation");
        assert!(GlobalConfig::from_normalized(invalid.clone()).expect("typed config").listen_address().is_err());
        let explicit_url = parse_global_config(&json!({"version": 1, "client": {"serverUrl": "http://server.test/mcp"}, "server": {"host": "0.0.0.0"}}))
            .expect("client URL config");
        assert_eq!(
            GlobalConfig::from_normalized(explicit_url.clone()).expect("typed config").server_url().expect("client URL"),
            "http://server.test/mcp"
        );
    }

    #[test]
    fn daemon_log_settings_match_the_global_config_contract() {
        let directory = tempfile::tempdir().expect("config directory");
        let path = directory.path().join("config.json");
        for log in [
            json!({"maxBytes": 0}),
            json!({"keep": -1}),
            json!({"keep": 9_007_199_254_740_992_u64}),
            json!({"level": "trace"}),
            json!({"unknown": true}),
        ] {
            fs::write(
                &path,
                serde_json::to_vec(&json!({"version": 1, "log": log})).expect("json"),
            )
            .expect("configuration");
            assert!(read_at(&path).is_err());
        }
        fs::write(
            &path,
            br#"{"version":1,"log":{"maxBytes":1024,"keep":0,"level":"debug"}}"#,
        )
        .expect("configuration");
        assert!(read_at(&path).is_ok());
        fs::write(&path, br#"{"version":1,"log":{"maxBytes":1.0,"keep":0e0}}"#)
            .expect("configuration");
        assert_eq!(
            read_at(&path).expect("integral numbers")["log"]["maxBytes"],
            1
        );
    }

    #[test]
    fn config_directory_requires_an_existing_outer_directory() {
        let root = tempfile::tempdir().expect("temporary directory");
        let outer = root.path().join("missing");
        let directory = outer.join("settings");
        let path = directory.join("config.json");
        let error = update_at(&path, json!({"client":{"mode":"direct"}}))
            .expect_err("outer directory must already exist");
        assert_eq!(error.code(), EngineError::NOT_FOUND);
        assert!(error.message().contains("config directory"));
        assert!(!outer.exists());

        fs::create_dir(&outer).expect("user prepares outer directory");
        fs::write(&directory, b"existing file").expect("conflicting file");
        assert!(update_at(&path, json!({})).is_err());
        assert_eq!(
            fs::read(&directory).expect("unchanged file"),
            b"existing file"
        );

        fs::remove_file(&directory).expect("remove conflict");
        update_at(&path, json!({"client":{"mode":"direct"}})).expect("retry config update");
        assert_eq!(read_at(&path).expect("config")["client"]["mode"], "direct");
    }

    #[test]
    fn updates_preserve_other_settings_and_do_not_erase_model_fields() {
        let root = tempfile::tempdir().expect("temporary directory");
        let path = root.path().join("config.json");
        update_at(
            &path,
            json!({"client":{"mode":"direct"},"models":{"local/test":{"device":"cpu"}}}),
        )
        .expect("first update");
        update_at(&path, json!({"defaults":{"embedding":"local/test"}})).expect("second update");
        let value = read_at(&path).expect("read");
        assert_eq!(value["client"]["mode"], "direct");
        assert_eq!(value["models"]["local/test"]["device"], "cpu");
        assert_eq!(value["defaults"]["embedding"], "local/test");
    }

    #[cfg(unix)]
    #[test]
    fn config_permissions_are_private_on_creation_and_preserved_on_update() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().expect("temporary directory");
        let directory = root.path().join("settings");
        let path = directory.join("config.json");
        update_at(&path, json!({"client":{"mode":"direct"}})).expect("initial config");
        assert_eq!(
            fs::metadata(&directory)
                .expect("directory metadata")
                .permissions()
                .mode()
                & 0o077,
            0
        );
        assert_eq!(
            fs::metadata(&path)
                .expect("config metadata")
                .permissions()
                .mode()
                & 0o077,
            0
        );

        fs::set_permissions(&directory, fs::Permissions::from_mode(0o750))
            .expect("custom directory permissions");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640))
            .expect("custom config permissions");
        update_at(&path, json!({"defaults":{"embedding":"local/test"}}))
            .expect("update existing config");

        assert_eq!(
            fs::metadata(&directory)
                .expect("directory metadata")
                .permissions()
                .mode()
                & 0o777,
            0o750
        );
        assert_eq!(
            fs::metadata(&path)
                .expect("config metadata")
                .permissions()
                .mode()
                & 0o777,
            0o640
        );
        let value = read_at(&path).expect("updated config");
        assert_eq!(value["client"]["mode"], "direct");
        assert_eq!(value["defaults"]["embedding"], "local/test");
    }
