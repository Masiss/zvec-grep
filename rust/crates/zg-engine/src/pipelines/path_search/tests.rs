    use std::{fs, path::PathBuf};

    use super::*;
    use crate::{
        ZvecGrep,
        api::context::options::{FileCategory, FileFormat, GlobRule, QueryFilter},
        api::index::options::ScanRulesUpdate,
        domain::{IndexState, ScanRules, Workspace, WorkspaceLayout},
        workspace::manifest::write_workspace_manifest,
    };

    fn fixture(files: &[&str]) -> tempfile::TempDir {
        let root = tempfile::tempdir().expect("workspace");
        save_scan(root.path(), ScanRules::default());
        for file in files {
            let path = root.path().join(file);
            fs::create_dir_all(path.parent().expect("parent")).expect("directories");
            fs::write(path, b"").expect("empty fixture file");
        }
        root
    }

    fn options(root: &Path, query: &str) -> PathsOptions {
        PathsOptions {
            query: query.to_owned(),
            root: Some(root.to_path_buf()),
            ..PathsOptions::default()
        }
    }

    fn assert_no_index(root: &Path) {
        let layout = WorkspaceLayout::new(root.join(".zvec-grep")).expect("fixture layout");
        assert!(layout.has_manifest().expect("fixture manifest"));
        assert!(!layout.index_dir().exists());
    }

    fn save_scan(root: &Path, scan: ScanRules) {
        let root = fs::canonicalize(root).expect("canonical root");
        let layout = WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout");
        let manifest = Workspace::new(
            &root,
            layout,
            scan,
            None,
            None,
            0,
            0,
            IndexState::Uninitialized,
        )
        .expect("manifest");
        write_workspace_manifest(manifest.layout().manifest_path(), &manifest)
            .expect("save scan rules");
    }

    #[tokio::test]
    async fn exact_paths_precede_suffixes_and_never_match_partial_names_or_contents() {
        let root = fixture(&[
            "src/auth.ts",
            "a/src/auth.ts",
            "auth.ts",
            "otherauth.ts",
            "text.ts",
        ]);
        fs::write(root.path().join("text.ts"), "src/auth.ts").expect("content decoy");
        let engine = ZvecGrep::new();
        let result = engine
            .paths(options(root.path(), "auth.ts"))
            .await
            .expect("paths");
        assert_eq!(
            result.paths,
            ["auth.ts", "a/src/auth.ts", "src/auth.ts"].map(PathBuf::from)
        );
        assert!(!result.truncated);
        for query in ["src/auth.ts", "./src/auth.ts", ".\\src\\auth.ts"] {
            let result = engine
                .paths(options(root.path(), query))
                .await
                .expect("paths");
            assert_eq!(
                result.paths,
                ["src/auth.ts", "a/src/auth.ts"].map(PathBuf::from)
            );
        }
        let absolute = root.path().join("src/auth.ts");
        let result = engine
            .paths(options(root.path(), &absolute.to_string_lossy()))
            .await
            .expect("absolute lookup");
        assert_eq!(result.paths, [PathBuf::from("src/auth.ts")]);
        assert_eq!(engine.runtime_snapshot().loaded_models, 0);
        assert_no_index(root.path());
        engine.close();
    }

    #[tokio::test]
    async fn uses_current_ignore_rules_and_always_excludes_internal_directories() {
        let root = fixture(&[
            "src/auth.ts",
            "ignored/auth.ts",
            "node_modules/auth.ts",
            ".hidden/auth.ts",
            ".git/auth.ts",
            ".zvec-grep/auth.ts",
        ]);
        fs::write(root.path().join(".gitignore"), "ignored/\n").expect("ignore rules");
        let result = search(options(root.path(), "auth.ts"))
            .await
            .expect("paths");
        assert_eq!(
            result.paths,
            ["node_modules/auth.ts", "src/auth.ts"].map(PathBuf::from)
        );
        fs::create_dir(root.path().join("new")).expect("new directory");
        fs::write(root.path().join("new/auth.ts"), b"").expect("new file");
        fs::remove_file(root.path().join("src/auth.ts")).expect("delete file");
        let result = search(options(root.path(), "auth.ts"))
            .await
            .expect("current paths");
        assert_eq!(
            result.paths,
            ["new/auth.ts", "node_modules/auth.ts"].map(PathBuf::from)
        );
    }

    #[tokio::test]
    async fn file_names_include_artifacts_without_reading_or_embedding_them() {
        let root = fixture(&[
            "Cargo.lock",
            "picture.png",
            "dist/auth.ts",
            "vendor/auth.ts",
        ]);
        for file in [
            "Cargo.lock",
            "picture.png",
            "dist/auth.ts",
            "vendor/auth.ts",
        ] {
            fs::write(root.path().join(file), b"\xff\x00").expect("binary fixture");
        }
        let engine = ZvecGrep::new();
        for (query, expected) in [
            ("Cargo.lock", vec!["Cargo.lock"]),
            ("picture.png", vec!["picture.png"]),
            ("auth.ts", vec!["dist/auth.ts", "vendor/auth.ts"]),
        ] {
            let PathLookupResult::Files(result) = engine
                .lookup_path(options(root.path(), query))
                .await
                .expect("file lookup")
            else {
                panic!("matching names must not fall back to content search");
            };
            assert_eq!(
                result.paths,
                expected.into_iter().map(PathBuf::from).collect::<Vec<_>>()
            );
        }
        assert_eq!(engine.runtime_snapshot().loaded_models, 0);
        assert_no_index(root.path());
        engine.close();
    }

    #[tokio::test]
    async fn saved_scan_and_query_filters_intersect_before_limiting() {
        let root = fixture(&[
            "excluded/auth.ts",
            "src/a/auth.ts",
            "src/z/auth.ts",
            "src/z/noauth.ts",
            "src/z/notes.md",
            "src/z/tsconfig.json",
        ]);
        save_scan(
            root.path(),
            ScanRulesUpdate {
                globs: Some(vec![GlobRule::from("src/**")]),
                included_formats: Some(vec![FileFormat::TypeScript]),
                excluded_formats: Some(vec![FileFormat::Json]),
                ..ScanRulesUpdate::default()
            }
            .apply(&ScanRules::default())
            .expect("scan rules"),
        );
        for query in ["notes.md", "tsconfig.json"] {
            assert!(
                search(options(root.path(), query))
                    .await
                    .expect("saved format restriction")
                    .paths
                    .is_empty()
            );
        }
        let mut request = options(&root.path().join("src"), "auth.ts");
        request.limit = Some(1);
        request.filter = QueryFilter {
            globs: vec![GlobRule::from("src/z/**")],
            file_types: vec!["ts".to_owned()],
            included_formats: vec![FileFormat::TypeScript],
            categories: vec![FileCategory::Code],
            modified_after_epoch_ms: Some(0),
            ..QueryFilter::default()
        };
        let result = search(request.clone()).await.expect("filtered lookup");
        assert_eq!(
            result.root,
            fs::canonicalize(root.path()).expect("workspace root")
        );
        assert_eq!(result.paths, [PathBuf::from("src/z/auth.ts")]);
        assert!(!result.truncated);
        request.filter.excluded_file_types.push("ts".to_owned());
        assert!(
            search(request.clone())
                .await
                .expect("type exclusion")
                .paths
                .is_empty()
        );
        request.filter.excluded_file_types.clear();
        request.filter.excluded_formats.push(FileFormat::TypeScript);
        assert!(
            search(request.clone())
                .await
                .expect("format exclusion")
                .paths
                .is_empty()
        );
        request.filter.excluded_formats.clear();
        request.filter.modified_before_epoch_ms = Some(0);
        assert!(
            search(request)
                .await
                .expect("time exclusion")
                .paths
                .is_empty()
        );
    }

    #[tokio::test]
    async fn reports_limits_without_confusing_empty_selection_with_no_matches() {
        let root = fixture(&["src/auth.ts", "auth.ts"]);
        for limit in [0, 1, 2] {
            let mut request = options(root.path(), "auth.ts");
            request.limit = Some(limit);
            let result = search(request).await.expect("limited paths");
            assert_eq!(
                result.paths,
                ["auth.ts", "src/auth.ts"].map(PathBuf::from)[..limit]
            );
            assert_eq!(result.truncated, limit < 2);
        }
        assert!(
            search(options(root.path(), "missing.ts"))
                .await
                .expect("no matches")
                .paths
                .is_empty()
        );
    }

    #[tokio::test]
    async fn literal_fallback_intersects_saved_and_caller_filters_without_a_model() {
        let root = fixture(&[
            "src/notes.md",
            "src/decoy.md",
            "src/notes.txt",
            "src/tsconfig.json",
            "excluded/notes.md",
        ]);
        fs::write(
            root.path().join("src/notes.md"),
            "Import src/auth.ts here.\n",
        )
        .expect("reference");
        fs::write(
            root.path().join("src/decoy.md"),
            "Import src/authXts here.\n",
        )
        .expect("decoy");
        fs::write(
            root.path().join("excluded/notes.md"),
            "Import src/auth.ts here.\n",
        )
        .expect("excluded reference");
        fs::write(
            root.path().join("src/notes.txt"),
            "Import src/auth.ts here.\n",
        )
        .expect("excluded text format");
        fs::write(
            root.path().join("src/tsconfig.json"),
            "{\"reference\":\"src/auth.ts\"}\n",
        )
        .expect("excluded overlapping format");
        save_scan(
            root.path(),
            ScanRulesUpdate {
                globs: Some(vec![GlobRule::from("src/**")]),
                included_formats: Some(vec![FileFormat::Markdown, FileFormat::TypeScript]),
                excluded_formats: Some(vec![FileFormat::Json]),
                ..ScanRulesUpdate::default()
            }
            .apply(&ScanRules::default())
            .expect("scan rules"),
        );
        let engine = ZvecGrep::new();
        let mut request = options(root.path(), "src/auth.ts");
        request.filter.included_formats = vec![
            FileFormat::Markdown,
            FileFormat::TypeScript,
            FileFormat::Text,
        ];
        request.filter.categories = vec![FileCategory::Document, FileCategory::Code];
        request.limit = Some(1);
        let PathLookupResult::Text(result) = engine
            .lookup_path(request.clone())
            .await
            .expect("text fallback")
        else {
            panic!("no file has the queried name");
        };
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].relative_path, PathBuf::from("src/notes.md"));
        assert!(result.items[0].content.contains("src/auth.ts"));
        assert_eq!(result.coverage, ContextCoverage::RgExhaustive);
        request.filter.globs = vec![GlobRule::from("excluded/**")];
        let PathLookupResult::Text(result) = engine
            .lookup_path(request)
            .await
            .expect("empty intersection")
        else {
            panic!("no file has the queried name");
        };
        assert!(result.items.is_empty());
        assert_eq!(
            result.coverage,
            crate::api::context::result::ContextCoverage::RgExhaustive
        );
        let PathLookupResult::Files(result) = engine
            .lookup_path(options(root.path(), "notes.md"))
            .await
            .expect("file lookup")
        else {
            panic!("file names take precedence over source contents");
        };
        assert_eq!(result.paths, [PathBuf::from("src/notes.md")]);
        assert_eq!(engine.runtime_snapshot().loaded_models, 0);
        engine.close();
    }

    #[tokio::test]
    async fn literal_fallback_limits_unique_containers_after_more_than_200_matches() {
        let root = fixture(&["refs.md"]);
        let source = format!(
            "# Repeated\n\n{}\n# Second\n\na.h\n\n# Third\n\na.h\n",
            "a.h\n".repeat(210)
        );
        fs::write(root.path().join("refs.md"), source).expect("repeated references");
        let engine = ZvecGrep::new();
        for limit in [3, 2, 0] {
            let mut request = options(root.path(), "a.h");
            request.limit = Some(limit);
            let PathLookupResult::Text(result) =
                engine.lookup_path(request).await.expect("literal fallback")
            else {
                panic!("no file has the queried name");
            };
            assert_eq!(result.items.len(), limit);
            assert_eq!(
                result.coverage,
                if limit < 3 {
                    ContextCoverage::RgTruncated
                } else {
                    ContextCoverage::RgExhaustive
                }
            );
            assert_eq!(
                result
                    .diagnostics
                    .rg
                    .as_ref()
                    .expect("rg diagnostics")
                    .truncated,
                limit < 3
            );
            assert_eq!(
                result
                    .diagnostics
                    .rg
                    .as_ref()
                    .expect("rg diagnostics")
                    .limit,
                Some(limit)
            );
            for (index, item) in result.items.iter().enumerate() {
                assert_eq!(item.rank, index + 1);
            }
        }
        engine.close();
    }

    #[tokio::test]
    async fn literal_fallback_deduplicates_entities_after_more_than_100_files() {
        for (extension, source) in [
            (
                "ts",
                "function load() {\n  // auth.ts\n  // before\n  // middle\n  // after\n",
            ),
            ("md", "# Reference\n\nauth.ts\n\npadding\n\n"),
        ] {
            let root = tempfile::tempdir().expect("workspace");
            save_scan(root.path(), ScanRules::default());
            for index in 0..101 {
                let repeated = if index == 100 { "auth.ts\n" } else { "" };
                let content = if extension == "ts" {
                    format!("{source}  // {repeated}\n}}\n")
                } else {
                    format!("{source}\n{repeated}")
                };
                fs::write(root.path().join(format!("{index:03}.{extension}")), content)
                    .expect("source references");
            }
            let engine = ZvecGrep::new();
            let direct = engine
                .context(ContextOptions {
                    root: Some(root.path().to_path_buf()),
                    query: Some("auth.ts".to_owned()),
                    rg: true,
                    rg_options: RgOptions {
                        fixed_strings: true,
                        ..RgOptions::default()
                    },
                    ..ContextOptions::default()
                })
                .await
                .expect("ordinary rg returns plain matches");
            assert_eq!(direct.items.len(), 102);
            assert!(direct.diagnostics.structure.is_none());
            assert!(direct.items.iter().all(|item| item.container.is_none()));

            for limit in [101, 100, 102, 0, 1, usize::MAX] {
                let mut request = options(root.path(), "auth.ts");
                request.limit = Some(limit);
                let PathLookupResult::Text(result) = engine
                    .lookup_path(request)
                    .await
                    .expect("lookup with structural grouping beyond 100 files")
                else {
                    panic!("no file has the queried name");
                };
                assert_eq!(result.items.len(), limit.min(101), "{extension}, {limit}");
                assert_eq!(
                    result.coverage,
                    if limit < 101 {
                        ContextCoverage::RgTruncated
                    } else {
                        ContextCoverage::RgExhaustive
                    },
                    "{extension}, {limit}: repeated matches must not imply more entities"
                );
                assert_eq!(
                    result
                        .diagnostics
                        .rg
                        .as_ref()
                        .expect("rg diagnostics")
                        .truncated,
                    limit < 101
                );
                assert!(result.items.iter().all(|item| item.container.is_some()));
                if limit >= 101 {
                    let structure = result
                        .diagnostics
                        .structure
                        .as_ref()
                        .expect("structure diagnostics");
                    assert_eq!(structure.enriched_files, 101);
                    assert!(!structure.truncated);
                }
            }
            engine.close();
        }
    }

    #[tokio::test]
    async fn literal_fallback_counts_fragmented_functions_and_sections_once() {
        for (file, source) in [
            (
                "refs.ts",
                format!(
                    "function load() {{\n  // src/auth.ts\n{}  // src/auth.ts\n}}\nfunction other() {{\n  // src/auth.ts\n}}\n",
                    "  // padding keeps the matches in separate retrieval fragments\n".repeat(100)
                ),
            ),
            (
                "refs.md",
                format!(
                    "# Repeated\n\nsrc/auth.ts\n\n{}\nsrc/auth.ts\n\n# Repeated\n\nsrc/auth.ts\n",
                    "Padding keeps the matches in separate retrieval fragments.\n".repeat(100)
                ),
            ),
        ] {
            let root = fixture(&[file]);
            fs::write(root.path().join(file), &source).expect("fragmented source");
            let last_match = source.rfind("src/auth.ts").expect("final reference");
            let last_line = source[..last_match]
                .bytes()
                .filter(|byte| *byte == b'\n')
                .count()
                + 1;
            let engine = ZvecGrep::new();
            let direct = engine
                .context(ContextOptions {
                    root: Some(root.path().to_path_buf()),
                    query: Some("src/auth.ts".to_owned()),
                    rg: true,
                    rg_options: RgOptions {
                        fixed_strings: true,
                        ..RgOptions::default()
                    },
                    ..ContextOptions::default()
                })
                .await
                .expect("ordinary rg keeps individual matches");
            assert_eq!(direct.items.len(), 3, "{file}");
            assert_ne!(
                direct.items[0].range, direct.items[1].range,
                "{file}: ordinary rg keeps distinct source matches"
            );
            assert!(direct.items.iter().all(|item| item.container.is_none()));
            let mut request = options(root.path(), "src/auth.ts");
            request.limit = Some(2);
            let PathLookupResult::Text(result) =
                engine.lookup_path(request).await.expect("literal fallback")
            else {
                panic!("no file has the queried name");
            };
            assert_eq!(result.items.len(), 2, "{file}");
            assert_eq!(
                result.items[1]
                    .excerpt_range
                    .as_ref()
                    .expect("matched source")
                    .start_line(),
                Some(last_line),
                "{file}: later entities must not be displaced by another fragment"
            );
            assert_eq!(result.coverage, ContextCoverage::RgExhaustive, "{file}");
            engine.close();
        }
    }

    #[tokio::test]
    async fn literal_fallback_preserves_original_path_spelling_and_smart_case() {
        let root = fixture(&["normalized.txt", "literal.txt", "uppercase.txt"]);
        for (file, content) in [
            ("normalized.txt", "src/auth.ts"),
            ("literal.txt", r".\src\auth.ts"),
            ("uppercase.txt", r".\SRC\Auth.ts"),
        ] {
            fs::write(root.path().join(file), content).expect("literal reference");
        }
        let engine = ZvecGrep::new();
        for (query, expected) in [
            (r" .\src\auth.ts ", vec!["literal.txt", "uppercase.txt"]),
            (r" .\SRC\Auth.ts ", vec!["uppercase.txt"]),
        ] {
            let PathLookupResult::Text(result) = engine
                .lookup_path(options(root.path(), query))
                .await
                .expect("literal fallback")
            else {
                panic!("no file has the queried name");
            };
            assert_eq!(result.query, query.trim());
            assert_eq!(
                result
                    .items
                    .iter()
                    .map(|item| item.relative_path.clone())
                    .collect::<Vec<_>>(),
                expected.into_iter().map(PathBuf::from).collect::<Vec<_>>()
            );
            assert_eq!(result.coverage, ContextCoverage::RgExhaustive);
        }
        engine.close();
    }

    #[tokio::test]
    async fn invalid_ignore_rules_do_not_report_a_complete_lookup() {
        let root = fixture(&["auth.ts", "notes.md"]);
        fs::write(root.path().join(".ignore"), "{invalid\n").expect("invalid ignore rule");
        fs::write(root.path().join("notes.md"), "missing.ts").expect("literal reference");
        let engine = ZvecGrep::new();
        for query in ["auth.ts", "missing.ts"] {
            assert!(
                engine
                    .lookup_path(options(root.path(), query))
                    .await
                    .is_err()
            );
        }
        assert_eq!(engine.runtime_snapshot().loaded_models, 0);
        assert_no_index(root.path());
        engine.close();
    }

    #[tokio::test]
    async fn cancellation_and_closed_engine_reject_lookup() {
        let root = fixture(&["auth.ts"]);
        let mut request = options(root.path(), "auth.ts");
        let signal = tokio_util::sync::CancellationToken::new();
        signal.cancel();
        request.signal = Some(signal);
        assert_eq!(
            search(request).await.expect_err("cancelled").code(),
            EngineError::CANCELLED
        );
        let engine = ZvecGrep::new();
        engine.close();
        assert!(engine.paths(options(root.path(), "auth.ts")).await.is_err());
    }
