use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use rmcp::ServerHandler;
use rmcp::model::ContentBlock;
use zg_engine::{EngineError, ZvecGrep};

use super::{
    IndexToolRequest, ServerStatusProvider, ServerStatusSnapshot, ZvecGrepMcpServer, error_result,
};
use crate::{
    inputs::{
        FreshnessInput, GlobInput, GlobListInput, IndexInput, QueryListInput, RgInput, SearchInput,
        SymbolTypeInput,
    },
    search_format::SearchPreview,
    toolset::{AGENT_TOOL_NAME, FULL_TOOL_NAMES, RETRIEVAL_TOOL_NAME},
};

struct FixedStatus;

impl ServerStatusProvider for FixedStatus {
    fn snapshot(&self) -> ServerStatusSnapshot {
        ServerStatusSnapshot {
            version: "test".to_owned(),
            ..ServerStatusSnapshot::default()
        }
    }
}

fn test_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("workspace")
}

fn input() -> SearchInput {
    SearchInput {
        root: test_root().display().to_string(),
        query: Some("call chain".to_owned()),
        queries: None,
        fts: Some(QueryListInput::One("run".to_owned())),
        vector: None,
        limit: Some(8),
        preview: SearchPreview::Short,
        globs: Some(GlobListInput::Rules(vec![GlobInput {
            pattern: "*.rs".to_owned(),
            case_insensitive: false,
        }])),
        insensitive_globs: None,
        file_types: None,
        excluded_file_types: None,
        included_formats: None,
        excluded_formats: None,
        categories: None,
        excluded_categories: None,

        embedding_concurrency: Some(2),
        fuse: Some(true),
        prefer_symbol: Some(true),
        symbol_types: Vec::new(),
        modified_after: None,
        modified_before: None,
        trace: Some(true),
        freshness: FreshnessInput::Eventual,
        auto_update: true,
    }
}

#[test]
fn public_globs_types_and_follow_map_without_format_aliases() {
    for globs in [
        serde_json::json!(" *.h "),
        serde_json::json!(["*.h", "!private/**"]),
    ] {
        let search: SearchInput = serde_json::from_value(serde_json::json!({"root":test_root(), "query":"needle", "globs":globs, "insensitiveGlobs":"src/**", "fileTypes":["H"], "excludedFileTypes":"cpp"})).expect("public search");
        let request = search.into_request().expect("mapping");
        assert_eq!(request.filter.globs[0].pattern, "*.h");
        assert!(request.filter.globs.last().expect("iglob").case_insensitive);
        assert_eq!(request.filter.file_types, ["h"]);
        assert_eq!(request.filter.excluded_file_types, ["cpp"]);
        assert!(request.filter.included_formats.is_empty());
    }
    let index: IndexInput = serde_json::from_value(
        serde_json::json!({"root":test_root(), "globs":"*.h", "follow":true}),
    )
    .expect("index");
    let IndexToolRequest::Index { options, wait, .. } = index.into_request().expect("mapping")
    else {
        panic!("index");
    };
    assert!(!wait);
    assert_eq!(options.scan.follow_symlinks, Some(true));
    for arguments in [
        serde_json::json!({"fileTypes":"not-a-real-type"}),
        serde_json::json!({"queries":[" ".repeat(4001)]}),
        serde_json::json!({"globs":vec!["*.rs"; 129]}),
    ] {
        let mut value = serde_json::json!({"root":test_root(), "query":"needle"});
        value
            .as_object_mut()
            .expect("object")
            .extend(arguments.as_object().expect("object").clone());
        assert!(
            serde_json::from_value::<SearchInput>(value)
                .expect("typed input")
                .into_request()
                .is_err()
        );
    }
}

#[test]
fn search_accepts_short_and_full_preview() {
    for preview in ["short", "full"] {
        serde_json::from_value::<SearchInput>(serde_json::json!({
            "root": test_root(), "query": "call chain", "preview": preview
        }))
        .expect("public search accepts the Node.js preview modes");
    }
}

#[test]
fn engine_error_retryability_matches_the_shared_contract() {
    let busy = error_result(&EngineError::resource_busy("workspace is locked"));
    let storage = error_result(&EngineError::storage_failure("manifest is corrupt"));

    let ContentBlock::Text(busy) = &busy.content[0] else {
        panic!("error output must be text");
    };
    let ContentBlock::Text(storage) = &storage.content[0] else {
        panic!("error output must be text");
    };
    assert!(busy.text.contains("retryable: true"));
    assert!(storage.text.contains("retryable: false"));
}

#[test]
fn index_status_exposes_rebuild_compatibility_without_workspace_metadata() {
    for actual_version in [None, Some(1)] {
        let root = test_root();
        let reply = super::InfoResult {
            home: root.join(".zvec-grep"),
            index_path: root.join(".zvec-grep/index"),
            root,
            indexed: false,
            compatibility: super::IndexCompatibility::RebuildRequired {
                actual_version,
                expected_version: 2,
                reason: "unsupported persisted index".into(),
            },
            index_policy: super::WorkspaceIndexPolicy::Enabled,
            source: super::InfoSource::Unindexed,
            workspace_index: None,
            status: None,
            storage_error: None,
            suggestion: Some("zg --index --rebuild".into()),
        };
        let output = super::info_result_to_tool_result(reply, None)
            .structured_content
            .expect("status output");
        assert_eq!(output["status"], "rebuild_required");
        assert_eq!(
            output["compatibility"],
            serde_json::json!({
                "status": "rebuild_required",
                "actual_version": actual_version,
                "expected_version": 2,
                "reason": "unsupported persisted index",
            })
        );
        assert!(output["persistent"].get("files").is_none());
        assert!(output["persistent"].get("workspace_index").is_none());
    }
    let schema = serde_json::to_value(schemars::schema_for!(super::IndexStatusOutput))
        .expect("status schema");
    assert!(schema["properties"].get("compatibility").is_some());
}

#[test]
fn index_status_exposes_exact_source_bytes_without_truncation_statistics() {
    use zg_engine::api::info::result::{IndexStats, WorkspaceIndexInfo};

    let count = u64::from(u32::MAX) + 1;
    let root = test_root();
    let reply = super::InfoResult {
        home: root.join(".zvec-grep"),
        index_path: root.join(".zvec-grep/index"),
        root: root.clone(),
        indexed: true,
        compatibility: super::IndexCompatibility::Compatible { version: 2 },
        index_policy: super::WorkspaceIndexPolicy::Enabled,
        source: super::InfoSource::Index,
        workspace_index: Some(WorkspaceIndexInfo {
            path: root.join(".zvec-grep"),
            root,
            scan: super::ScanRules::default(),
            policy: super::WorkspaceIndexPolicy::Enabled,
            embedding: None,
            fts: Some(zg_engine::api::info::result::WorkspaceIndexFts {
                tokenizer: "jieba".into(),
                filters: vec!["lowercase".into()],
            }),
            index_version: Some(2),
            created_epoch_ms: 1,
            updated_epoch_ms: 2,
        }),
        status: Some(IndexStats {
            entities_indexed: count,
            indexed_size_bytes: count + 3,
            ..IndexStats::default()
        }),
        storage_error: None,
        suggestion: None,
    };
    let output = super::info_result_to_tool_result(reply, None)
        .structured_content
        .expect("status output");
    let files = &output["persistent"]["files"];
    assert_eq!(
        output["compatibility"],
        serde_json::json!({"status": "compatible", "version": 2})
    );
    let workspace = &output["persistent"]["workspace_index"];
    assert!(workspace.get("name").is_none());
    assert_eq!(workspace["root"], test_root().display().to_string());
    assert_eq!(workspace["fts"]["tokenizer"], "jieba");
    assert_eq!(
        workspace["fts"]["filters"],
        serde_json::json!(["lowercase"])
    );
    assert!(workspace.get("id").is_none());
    assert!(workspace.get("embeddings").is_none());
    assert!(workspace.get("embedding_routes").is_none());
    assert_eq!(files["entities"], count);
    assert_eq!(files["indexed_size_bytes"], count + 3);
    assert!(files.get("truncated_fragments").is_none());

    let schema = serde_json::to_value(schemars::schema_for!(super::IndexFilesOutput))
        .expect("status schema");
    assert!(schema["properties"].get("truncated_fragments").is_none());
    assert_eq!(
        schema["properties"]["indexed_size_bytes"]["type"],
        "integer"
    );
    let workspace_schema = serde_json::to_value(schemars::schema_for!(super::WorkspaceIndexOutput))
        .expect("workspace schema");
    assert_eq!(workspace_schema["properties"]["root"]["type"], "string");
}

#[test]
fn wait_for_fresh_survives_request_mapping() {
    let mut search = input();
    search.freshness = FreshnessInput::WaitForFresh;
    search.auto_update = false;
    let request = search.into_request().expect("search input should map");
    let value = serde_json::to_value(request).expect("request should serialize");
    assert_eq!(value["refresh"], "wait");
}

#[test]
fn maps_agent_search_to_context_options() {
    let request = input().into_request().expect("search input should map");
    assert_eq!(request.root, Some(test_root()));
    assert_eq!(request.queries, ["call chain"]);
    assert_eq!(request.routes.len(), 1);
    assert!(request.auto_update);
    assert_eq!(request.filter.globs[0].pattern, "*.rs");
    assert!(request.fuse);
    assert!(request.prefer_symbol);
    assert!(request.trace);
}

#[test]
fn public_search_rejects_runtime_overrides() {
    let schema = serde_json::to_value(schemars::schema_for!(SearchInput)).expect("search schema");
    assert!(schema["properties"].get("apiKey").is_none());
    assert!(schema["properties"].get("device").is_none());

    for (field, value) in [("apiKey", "secret"), ("device", "cpu")] {
        assert!(
            serde_json::from_value::<SearchInput>(serde_json::json!({
                "root": test_root(), "query": "needle", (field): value
            }))
            .is_err()
        );
    }
}

#[test]
fn index_accepts_all_supported_devices() {
    for device in ["auto", "cpu", "metal", "vulkan", "cuda"] {
        let mut index = index_input();
        index.device = Some(serde_json::from_value(serde_json::json!(device)).expect("device"));
        let IndexToolRequest::Index { options, .. } =
            index.into_request().expect("device should map")
        else {
            panic!("index options should create an index request");
        };
        assert_eq!(serde_json::json!(options.device), device);
    }
}

#[test]
fn search_accepts_all_symbol_types() {
    let types = serde_json::json!([
        "alias",
        "class",
        "enum",
        "function",
        "interface",
        "module",
        "value"
    ]);
    let mut search = input();
    search.symbol_types = serde_json::from_value(types.clone()).expect("symbol types");
    let request = search.into_request().expect("all seven types should map");
    assert_eq!(serde_json::json!(request.filter.symbol_types), types);

    let schema = serde_json::to_value(schemars::schema_for!(SearchInput)).expect("search schema");
    assert_eq!(schema["properties"]["symbolTypes"]["maxItems"], 7);

    let mut search = input();
    search.symbol_types = vec![SymbolTypeInput::Enum; 8];
    assert_eq!(
        search.into_request().expect_err("too many symbol types"),
        "symbolTypes accepts at most 7 values"
    );
}

#[test]
fn index_debug_is_opt_in_and_requires_completed_statistics() {
    let mut reply = super::IndexOperationResult {
        root: test_root(),
        job_id: "test".into(),
        state: super::IndexOperationState::Succeeded,
        reused: false,
        error: None,
        result: Some(zg_engine::api::index::IndexResult {
            files_scanned: 3,
            ..Default::default()
        }),
    };
    let output = |reply: &super::IndexOperationResult, debug| {
        super::index_operation_to_result(reply, debug)
            .structured_content
            .expect("output")
    };
    assert!(output(&reply, false).get("debug").is_none());
    assert_eq!(output(&reply, true)["debug"]["files_scanned"], 3);
    assert!(output(&reply, true)["debug"]["timings"].is_array());
    reply.result = None;
    reply.state = super::IndexOperationState::Queued;
    assert!(output(&reply, true).get("debug").is_none());
}

#[test]
fn index_paths_match_in_text_and_structured_outputs() {
    use zg_engine::api::info::result::WorkspaceIndexInfo;

    for (input, expected) in [
        (r"\\?\C:\workspace", r"C:\workspace"),
        (r"\\?\C:\workspace.", r"\\?\C:\workspace."),
    ] {
        let expected = if cfg!(windows) { expected } else { input };
        let root = PathBuf::from(input);
        let home = root.join(".zvec-grep");
        let expected_home = PathBuf::from(expected).join(".zvec-grep");
        let index = super::index_operation_to_result(
            &super::IndexOperationResult {
                root: root.clone(),
                job_id: "test".into(),
                state: super::IndexOperationState::Queued,
                reused: false,
                error: None,
                result: None,
            },
            false,
        );
        let status = super::info_result_to_tool_result(
            super::InfoResult {
                root: root.clone(),
                index_path: home.join("index"),
                home: home.clone(),
                indexed: true,
                compatibility: super::IndexCompatibility::Compatible { version: 2 },
                index_policy: super::WorkspaceIndexPolicy::Enabled,
                source: super::InfoSource::Index,
                workspace_index: Some(WorkspaceIndexInfo {
                    root,
                    path: home,
                    scan: super::ScanRules::default(),
                    policy: super::WorkspaceIndexPolicy::Enabled,
                    embedding: None,
                    fts: None,
                    index_version: Some(2),
                    created_epoch_ms: 1,
                    updated_epoch_ms: 2,
                }),
                status: None,
                storage_error: None,
                suggestion: None,
            },
            None,
        );
        let dropped = super::drop_result_to_result(Path::new(input), true);
        let index_dropped = super::drop_result_to_index_result(Path::new(input), true);
        for result in [&index, &status, &dropped, &index_dropped] {
            let structured = result
                .structured_content
                .as_ref()
                .expect("structured output");
            let ContentBlock::Text(text) = &result.content[0] else {
                panic!("text output");
            };
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&text.text).expect("JSON text"),
                *structured,
            );
            assert_eq!(structured["root"], expected);
        }
        let status = status.structured_content.expect("status output");
        assert_eq!(
            status["persistent"]["home"],
            expected_home.display().to_string()
        );
        assert_eq!(
            status["persistent"]["index_path"],
            expected_home.join("index").display().to_string(),
        );
        let workspace = &status["persistent"]["workspace_index"];
        assert_eq!(workspace["root"], expected);
        assert_eq!(workspace["path"], expected_home.display().to_string());
        assert_eq!(workspace["root_paths"][0]["absolute_path"], expected);
        assert!(workspace.get("id").is_none());
        assert!(workspace.get("name").is_none());
    }
}

#[test]
fn scan_diagnostics_counts_are_independent_of_bounded_samples() {
    let totals = std::collections::BTreeMap::from([("empty".to_owned(), 123)]);
    let diagnostics = super::scan_diagnostics(&test_root(), &[], &totals);
    assert_eq!(diagnostics.skipped_files, 123);
    assert_eq!(diagnostics.skipped_by_reason["empty"], 123);
    assert_eq!(diagnostics.skipped_by_reason["binary"], 0);
    assert!(diagnostics.skipped_samples.is_empty());
}

#[test]
fn toolset_metadata_describes_cli_output_and_interactive_setup() {
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../../../compat/mcp/toolsets.json"))
            .expect("MCP toolset metadata");
    for (profile, server) in [
        (
            "agent",
            ZvecGrepMcpServer::agent_direct(Arc::new(ZvecGrep::new())),
        ),
        (
            "full",
            ZvecGrepMcpServer::full_direct(Arc::new(ZvecGrep::new()), Arc::new(FixedStatus)),
        ),
    ] {
        let instructions = server.get_info().instructions.expect("instructions");
        assert!(instructions.contains("Respect declined or cancelled index setup"));
        assert_eq!(
            Some(instructions.as_str()),
            expected[profile]["instructions"].as_str()
        );
        let search = server
            .listed_tools()
            .into_iter()
            .find(|tool| tool.name == AGENT_TOOL_NAME)
            .expect("search tool");
        let description = search.description.expect("search description");
        assert!(description.contains("accepted setup starts a background build"));
        assert_eq!(
            Some(description.as_ref()),
            expected[profile]["search_description"].as_str()
        );
    }
}

#[test]
fn agent_server_exposes_only_search() {
    let server = ZvecGrepMcpServer::agent_direct(Arc::new(ZvecGrep::new()));
    let tools = server.listed_tools();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, AGENT_TOOL_NAME);
    assert!(server.get_info().instructions.is_some());
}

#[test]
fn full_server_exposes_all_six_tools() {
    let server = ZvecGrepMcpServer::full_direct(Arc::new(ZvecGrep::new()), Arc::new(FixedStatus));
    let names = server
        .listed_tools()
        .into_iter()
        .map(|tool| tool.name.into_owned())
        .collect::<Vec<_>>();
    assert_eq!(names, FULL_TOOL_NAMES);
    assert!(
        server
            .get_info()
            .instructions
            .is_some_and(|instructions| instructions.contains("zvec_grep_index"))
    );
}

#[test]
fn retrieval_tool_is_default_off_and_only_exposed_by_explicit_opt_in() {
    let agent = ZvecGrepMcpServer::agent_direct(Arc::new(ZvecGrep::new()));
    assert_eq!(agent.listed_tools().len(), 1);
    assert!(
        agent
            .listed_tools()
            .iter()
            .all(|tool| tool.name != RETRIEVAL_TOOL_NAME)
    );

    let full = ZvecGrepMcpServer::full_direct(Arc::new(ZvecGrep::new()), Arc::new(FixedStatus));
    let full_names = full
        .listed_tools()
        .into_iter()
        .map(|tool| tool.name.into_owned())
        .collect::<Vec<_>>();
    assert_eq!(full_names, FULL_TOOL_NAMES);

    let retrieval_agent = ZvecGrepMcpServer::agent_direct_with_retrieval(Arc::new(ZvecGrep::new()));
    let retrieval_agent_tools = retrieval_agent.listed_tools();
    assert_eq!(retrieval_agent_tools.len(), 2);
    let retrieval_tool = retrieval_agent_tools
        .iter()
        .find(|tool| tool.name == RETRIEVAL_TOOL_NAME)
        .expect("opt-in retrieval tool");
    let schema = serde_json::to_value(&retrieval_tool.input_schema).expect("retrieval schema");
    assert!(schema["properties"].get("action").is_some());
    assert!(schema["properties"].get("scope").is_some());
    assert!(schema["properties"].get("allowRemote").is_none());
    assert!(schema["properties"].get("signal").is_none());

    let retrieval_full = ZvecGrepMcpServer::full_direct_with_retrieval(
        Arc::new(ZvecGrep::new()),
        Arc::new(FixedStatus),
    );
    assert_eq!(
        retrieval_full.listed_tools().len(),
        FULL_TOOL_NAMES.len() + 1
    );
    assert!(
        retrieval_full
            .listed_tools()
            .iter()
            .any(|tool| tool.name == RETRIEVAL_TOOL_NAME)
    );
}

#[test]
fn listed_optional_scalars_use_provider_compatible_types() {
    for server in [
        ZvecGrepMcpServer::agent_direct(Arc::new(ZvecGrep::new())),
        ZvecGrepMcpServer::full_direct(Arc::new(ZvecGrep::new()), Arc::new(FixedStatus)),
    ] {
        for tool in server.listed_tools() {
            let fields: &[(&str, &str)] = match tool.name.as_ref() {
                AGENT_TOOL_NAME => &[
                    ("limit", "integer"),
                    ("embeddingConcurrency", "integer"),
                    ("fuse", "boolean"),
                    ("preferSymbol", "boolean"),
                    ("trace", "boolean"),
                ],
                "zvec_grep_index" => &[
                    ("drop", "boolean"),
                    ("rebuild", "boolean"),
                    ("resetPaths", "boolean"),
                    ("includeHidden", "boolean"),
                    ("useDefaultIgnores", "boolean"),
                    ("nestedGit", "boolean"),
                    ("follow", "boolean"),
                    ("embeddingConcurrency", "integer"),
                    ("debug", "boolean"),
                    ("wait", "boolean"),
                ],
                _ => continue,
            };
            let schema = serde_json::to_value(&tool.input_schema).expect("input schema");
            let required = schema["required"].as_array().expect("required root");
            assert!(required.contains(&serde_json::json!("root")));
            assert_eq!(schema["additionalProperties"], false);
            for (field, scalar) in fields {
                let property = &schema["properties"][field];
                assert_eq!(property["type"], *scalar, "{}.{field}", tool.name);
                assert!(!required.contains(&serde_json::json!(field)));
                assert!(property.get("anyOf").is_none());
                assert!(property.get("oneOf").is_none());
            }
            assert_eq!(schema["properties"]["embeddingConcurrency"]["minimum"], 1);
            if tool.name == AGENT_TOOL_NAME {
                assert_eq!(schema["properties"]["limit"]["minimum"], 1);
                assert_eq!(schema["properties"]["limit"]["maximum"], 50);
            } else {
                let key_description = schema["properties"]["apiKey"]["description"]
                    .as_str()
                    .expect("API key persistence description");
                assert!(key_description.contains("for subsequent operations"));
                assert!(key_description.contains("decryption key is stored in the same workspace"));
                // Explicit null clears these settings, unlike ordinary Option<T>.
                for field in ["maxDepth", "maxFileSizeBytes"] {
                    let types = schema["properties"][field]["type"]
                        .as_array()
                        .expect("nullable reset input");
                    assert!(types.contains(&serde_json::json!("integer")));
                    assert!(types.contains(&serde_json::json!("null")));
                    assert!(!required.contains(&serde_json::json!(field)));
                }
                assert_eq!(schema["properties"]["maxFileSizeBytes"]["minimum"], 0);
            }
        }
    }
}

#[test]
fn search_optional_scalars_keep_strict_runtime_types() {
    let base = serde_json::json!({"root": test_root(), "query": "needle"});
    let omitted: SearchInput = serde_json::from_value(base.clone()).expect("optional scalars");
    assert!(omitted.limit.is_none());
    assert!(omitted.fuse.is_none());
    for (field, typed) in [
        ("limit", serde_json::json!(15)),
        ("embeddingConcurrency", serde_json::json!(2)),
        ("fuse", serde_json::json!(true)),
        ("preferSymbol", serde_json::json!(false)),
        ("trace", serde_json::json!(true)),
    ] {
        for value in [typed.clone(), serde_json::Value::Null] {
            let mut arguments = base.clone();
            arguments[field] = value;
            serde_json::from_value::<SearchInput>(arguments)
                .expect("typed or legacy null input")
                .into_request()
                .expect("valid search request");
        }
        let mut arguments = base.clone();
        arguments[field] = serde_json::json!(typed.to_string());
        assert!(
            serde_json::from_value::<SearchInput>(arguments).is_err(),
            "{field}"
        );
    }
    let mut arguments = base;
    arguments["limit"] = serde_json::json!(15);
    arguments["fuse"] = serde_json::json!(true);
    let typed: SearchInput = serde_json::from_value(arguments).expect("typed arguments");
    assert_eq!(typed.limit, Some(15));
    assert_eq!(typed.fuse, Some(true));
}

#[test]
fn index_optional_scalars_keep_strict_runtime_types() {
    let base = serde_json::json!({"root": test_root()});
    let omitted: IndexInput = serde_json::from_value(base.clone()).expect("optional scalars");
    assert!(omitted.embedding_concurrency.is_none());
    assert!(omitted.wait.is_none());
    for field in [
        "drop",
        "rebuild",
        "resetPaths",
        "includeHidden",
        "useDefaultIgnores",
        "nestedGit",
        "follow",
        "embeddingConcurrency",
        "debug",
        "wait",
    ] {
        let typed = if field == "embeddingConcurrency" {
            serde_json::json!(2)
        } else {
            serde_json::json!(false)
        };
        for value in [typed.clone(), serde_json::Value::Null] {
            let mut arguments = base.clone();
            arguments[field] = value;
            serde_json::from_value::<IndexInput>(arguments)
                .expect("typed or legacy null input")
                .into_request()
                .expect("valid index request");
        }
        let mut arguments = base.clone();
        arguments[field] = serde_json::json!(typed.to_string());
        assert!(
            serde_json::from_value::<IndexInput>(arguments).is_err(),
            "{field}"
        );
    }
}

#[test]
fn index_input_accepts_one_model_and_rejects_model_routes() {
    let parsed: IndexInput = serde_json::from_value(serde_json::json!({
        "root": test_root(),
        "embedding": "local/potion-code-16m-v2",
        "device": "cpu"
    }))
    .expect("single model input");
    let IndexToolRequest::Index { options, .. } =
        parsed.into_request().expect("single model request")
    else {
        panic!("index");
    };
    let model = options.embedding.expect("selected model");
    assert_eq!(model.reference, "local/potion-code-16m-v2");
    assert_eq!(model.device, super::Device::Cpu);

    for patch in [
        serde_json::json!({"embeddingRoutes": {"text":"one"}}),
        serde_json::json!({"embeddingRoutes": {}}),
        serde_json::json!({"embedding":"one", "embeddingRoutes":{"text":"two"}}),
        serde_json::json!({"embedding":["one", "two"]}),
    ] {
        let mut value = patch;
        value["root"] = serde_json::json!(test_root());
        assert!(serde_json::from_value::<IndexInput>(value).is_err());
    }
    let schema =
        serde_json::to_value(schemars::schema_for!(IndexInput)).expect("index input schema");
    assert!(schema["properties"].get("embedding").is_some());
    assert!(schema["properties"].get("embeddingRoutes").is_none());
    assert!(schema["properties"].get("includeHidden").is_some());
    assert!(schema["properties"].get("hidden").is_none());
    assert!(schema["properties"].get("useDefaultIgnores").is_some());
    assert!(schema["properties"].get("noIgnore").is_none());
    assert_eq!(schema["additionalProperties"], false);
}

#[test]
fn index_updates_preserve_explicit_values() {
    let parsed: IndexInput = serde_json::from_value(serde_json::json!({
        "root": test_root(), "globs": [], "includedFormats": [], "excludedFormats": [],
        "includeHidden": false, "followSymlinks": false, "nestedGit": false, "ignoreFiles": [],
        "maxDepth": null, "maxFileSizeBytes": null
    }))
    .expect("valid test fixture");
    let IndexToolRequest::Index { options, .. } =
        parsed.into_request().expect("valid test fixture")
    else {
        panic!("index");
    };
    assert_eq!(options.scan.sensitive_globs, Some(Vec::new()));
    assert_eq!(options.scan.included_formats, Some(Vec::new()));
    assert_eq!(options.scan.excluded_formats, Some(Vec::new()));
    assert_eq!(options.scan.include_hidden, Some(false));
    assert_eq!(options.scan.follow_symlinks, Some(false));
    assert_eq!(options.scan.nested_git, Some(false));
    assert_eq!(options.scan.use_default_ignores, None);
    assert_eq!(options.scan.ignore_files, Some(Vec::new()));
    assert_eq!(options.scan.max_depth, Some(None));
    assert_eq!(options.scan.max_file_size_bytes, Some(None));

    let parsed: IndexInput = serde_json::from_value(serde_json::json!({
        "root": test_root(), "maxFileSizeBytes": 0
    }))
    .expect("zero file size");
    let IndexToolRequest::Index { options, .. } = parsed.into_request().expect("index request")
    else {
        panic!("index");
    };
    assert_eq!(options.scan.max_file_size_bytes, Some(Some(0)));
}

#[test]
fn index_formats_use_the_query_catalog_and_preserve_saved_rules() {
    let input: IndexInput = serde_json::from_value(serde_json::json!({
        "root": test_root(),
        "includedFormats": ["rust", "typescript"],
        "excludedFormats": "json"
    }))
    .expect("index formats");
    let IndexToolRequest::Index { options, .. } = input.into_request().expect("index request")
    else {
        panic!("index request expected");
    };
    let query: SearchInput = serde_json::from_value(serde_json::json!({
        "root": test_root(), "query": "needle",
        "includedFormats": ["rust", "typescript"], "excludedFormats": "json"
    }))
    .expect("query formats");
    let query = query.into_request().expect("query request");
    assert_eq!(
        options.scan.included_formats,
        Some(query.filter.included_formats)
    );
    assert_eq!(
        options.scan.excluded_formats,
        Some(query.filter.excluded_formats)
    );
    let saved = options
        .scan
        .apply(&super::ScanRules::default())
        .expect("saved scan rules");
    let output = serde_json::to_value(super::RootSpecOutput::new(&test_root(), &saved))
        .expect("scan status");
    assert_eq!(
        output["included_formats"],
        serde_json::json!(["rust", "typescript"])
    );
    assert_eq!(output["excluded_formats"], serde_json::json!(["json"]));

    let IndexToolRequest::Index { options, .. } =
        index_input().into_request().expect("omitted formats")
    else {
        panic!("index request expected");
    };
    assert_eq!(options.scan.included_formats, None);
    assert_eq!(options.scan.excluded_formats, None);
    let unchanged = options.scan.apply(&saved).expect("unchanged formats");
    assert_eq!(unchanged.included_formats(), saved.included_formats());
    assert_eq!(unchanged.excluded_formats(), saved.excluded_formats());
}

#[test]
fn index_rejects_unknown_formats_and_formats_combined_with_drop() {
    for field in ["includedFormats", "excludedFormats"] {
        for (value, drop) in [
            (serde_json::json!(["not-a-format"]), false),
            (serde_json::json!(["rust"]), true),
            (serde_json::json!([]), true),
        ] {
            let mut input = serde_json::json!({"root": test_root(), "drop": drop});
            input[field] = value;
            let input: IndexInput = serde_json::from_value(input).expect("index input");
            assert!(input.into_request().is_err(), "{field}, drop={drop}");
        }
    }
}

#[test]
fn typed_index_globs_replace_the_complete_saved_list() {
    let parsed: IndexInput = serde_json::from_value(serde_json::json!({
        "root": test_root(),
        "globs": [{"pattern": "*.MD", "caseInsensitive": true}, {"pattern": "secret/**"}],
        "insensitiveGlobs": ["notes/**"]
    }))
    .expect("typed globs");
    let IndexToolRequest::Index { options, .. } = parsed.into_request().expect("request") else {
        panic!("index request expected");
    };
    let scan = super::ScanRulesUpdate {
        globs: Some(vec![super::GlobRule {
            pattern: "!secret/**".to_owned(),
            case_insensitive: true,
        }]),
        ..Default::default()
    }
    .apply(&super::ScanRules::default())
    .expect("saved scan rules");
    let scan = options.scan.apply(&scan).expect("updated scan rules");
    assert_eq!(
        scan.globs(),
        vec![
            super::GlobRule {
                pattern: "*.MD".to_owned(),
                case_insensitive: true
            },
            super::GlobRule::from("secret/**"),
            super::GlobRule {
                pattern: "notes/**".to_owned(),
                case_insensitive: true
            },
        ]
    );
}

#[test]
fn index_glob_updates_preserve_the_omitted_case_category() {
    let sensitive = super::GlobRule::from("*.rs");
    let insensitive = super::GlobRule {
        pattern: "*.MD".to_owned(),
        case_insensitive: true,
    };
    for (patch, expected) in [
        (
            serde_json::json!({"insensitiveGlobs": ["*.TXT"]}),
            vec![
                sensitive.clone(),
                super::GlobRule {
                    pattern: "*.TXT".to_owned(),
                    case_insensitive: true,
                },
            ],
        ),
        (
            serde_json::json!({"globs": ["*.go"]}),
            vec![super::GlobRule::from("*.go"), insensitive.clone()],
        ),
        (
            serde_json::json!({"insensitiveGlobs": []}),
            vec![sensitive.clone()],
        ),
        (serde_json::json!({"globs": []}), vec![insensitive.clone()]),
    ] {
        let mut input = patch;
        input["root"] = serde_json::json!(test_root());
        let parsed: IndexInput = serde_json::from_value(input).expect("index input");
        let IndexToolRequest::Index { options, .. } = parsed.into_request().expect("index request")
        else {
            panic!("index request expected");
        };
        let saved = super::ScanRulesUpdate {
            globs: Some(vec![sensitive.clone(), insensitive.clone()]),
            ..Default::default()
        }
        .apply(&super::ScanRules::default())
        .expect("saved scan rules");
        let updated = options.scan.apply(&saved).expect("updated scan rules");
        assert_eq!(updated.globs(), expected);
    }
}

#[test]
fn running_index_completion_includes_the_unchanged_baseline() {
    use zg_engine::api::{
        index::progress::{IndexProgress, IndexProgressPhase},
        info::result::{IndexStats, IndexStatus, IndexStatusSnapshot},
    };
    let runtime = super::IndexRuntimeSnapshot {
        index_status: Some(IndexStatusSnapshot {
            status: IndexStatus::Stale,
            stats: Some(IndexStats {
                files_scanned: 1001,
                files_unchanged: 1000,
                ..Default::default()
            }),
            checked_epoch_ms: 0,
        }),
        completion_baseline: None,
        watcher_active: false,
        dirty_revision: 0,
        indexed_revision: 0,
        active_job_id: None,
        job_state: Some(super::IndexOperationState::Running),
        progress: Some(IndexProgress {
            phase: IndexProgressPhase::Indexing,
            files_total: Some(1),
            files_indexed: Some(1),
            files_failed: Some(0),
            detail: None,
            embedding: None,
        }),
        error: None,
    };
    let output = super::IndexRuntimeStatusOutput::from(runtime.clone());
    let completion = output.completion.expect("running completion");
    assert_eq!((completion.completed, completion.total), (1001, 1001));

    let mut detached = runtime;
    detached.completion_baseline = detached.index_status.take();
    let output = super::IndexRuntimeStatusOutput::from(detached);
    assert!(output.index_status.is_none());
    let completion = output.completion.expect("retained completion baseline");
    assert_eq!((completion.completed, completion.total), (1001, 1001));
}

#[test]
fn index_contract_rejects_native_types_and_query_only_categories() {
    let schema =
        serde_json::to_value(schemars::schema_for!(IndexInput)).expect("index input schema");
    let output_schema = serde_json::to_value(schemars::schema_for!(super::RootSpecOutput))
        .expect("scan status schema");
    for (input_field, output_field) in [
        ("fileTypes", "file_types"),
        ("excludedFileTypes", "excluded_file_types"),
        ("categories", "categories"),
        ("excludedCategories", "excluded_categories"),
    ] {
        let mut value = serde_json::json!({ "root": test_root() });
        value[input_field] = serde_json::json!([]);
        assert!(serde_json::from_value::<IndexInput>(value).is_err());
        assert!(schema["properties"].get(input_field).is_none());
        assert!(output_schema["properties"].get(output_field).is_none());
    }
    for (input_field, output_field) in [
        ("includedFormats", "included_formats"),
        ("excludedFormats", "excluded_formats"),
    ] {
        assert!(schema["properties"].get(input_field).is_some());
        assert!(output_schema["properties"].get(output_field).is_some());
    }
}

#[test]
fn scan_switches_are_index_only_and_status_preserves_both_boolean_values() {
    for value in [true, false] {
        let input: IndexInput = serde_json::from_value(serde_json::json!({
            "root": test_root(), "includeHidden": value,
            "nestedGit": value, "useDefaultIgnores": value
        }))
        .expect("index input");
        let IndexToolRequest::Index { options, .. } = input.into_request().expect("index request")
        else {
            panic!("index");
        };
        assert_eq!(options.scan.nested_git, Some(value));
        assert_eq!(options.scan.include_hidden, Some(value));
        assert_eq!(options.scan.use_default_ignores, Some(value));
        for field in ["includeHidden", "nestedGit", "useDefaultIgnores"] {
            let mut input = serde_json::json!({"root": test_root(), "query": "needle"});
            input[field] = serde_json::json!(value);
            assert!(serde_json::from_value::<SearchInput>(input).is_err());
        }
        let output = super::RootSpecOutput::new(
            &test_root(),
            &super::ScanRulesUpdate {
                include_hidden: Some(value),
                nested_git: Some(value),
                use_default_ignores: Some(value),
                ..Default::default()
            }
            .apply(&super::ScanRules::default())
            .expect("saved scan rules"),
        );
        let output = serde_json::to_value(output).expect("status output");
        assert_eq!(
            output
                .get("include_hidden")
                .and_then(serde_json::Value::as_bool),
            value.then_some(true)
        );
        assert!(output.get("hidden").is_none());
        assert_eq!(output["nested_git"], value);
        assert_eq!(output["use_default_ignores"], value);
    }
    assert!(index_input().into_request().is_ok());
    let IndexToolRequest::Index { options, .. } =
        index_input().into_request().expect("omitted option")
    else {
        panic!("index");
    };
    assert_eq!(options.scan.nested_git, None);
    assert_eq!(options.scan.include_hidden, None);
    assert_eq!(options.scan.use_default_ignores, None);
}

#[test]
fn search_accepts_ordered_globs_and_engine_formats_and_rejects_scan_options() {
    let parsed: SearchInput = serde_json::from_value(serde_json::json!({
        "root": test_root(), "query": "needle",
        "globs": [{"pattern": "*.RS", "caseInsensitive": true}, {"pattern": "!test.rs"}, {"pattern": " notes/** "}],
        "includedFormats": ["rust"], "categories": ["code"],
        "modifiedAfter": 0, "modifiedBefore": 20, "symbolTypes": ["function"]
    }))
    .expect("valid test fixture");
    let request = parsed.into_request().expect("valid test fixture");
    assert_eq!(request.filter.globs[0].pattern, "*.RS");
    assert!(request.filter.globs[0].case_insensitive);
    assert!(!request.filter.globs[1].case_insensitive);
    assert_eq!(request.filter.globs[2].pattern, " notes/** ");
    assert_eq!(request.filter.included_formats[0].as_str(), "rust");
    assert_eq!(request.filter.categories[0].as_str(), "code");
    assert_eq!(request.filter.modified_after_epoch_ms, Some(0));
    assert_eq!(request.filter.modified_before_epoch_ms, Some(20));
    assert_eq!(
        request.filter.symbol_types,
        vec![super::SymbolType::Function]
    );
    assert_eq!(request.rg_options.modified_after_epoch_ms, None);
    assert!(request.globs.is_empty() && request.file_types.is_empty());
    assert!(
        serde_json::from_value::<SearchInput>(serde_json::json!({
            "root": test_root(), "query": "needle", "includeHidden": true
        }))
        .is_err()
    );
}

#[test]
fn maps_full_index_to_index_request() {
    let request = index_input()
        .into_request()
        .expect("index input should map");
    let IndexToolRequest::Index {
        options: request,
        wait,
        debug,
    } = request
    else {
        panic!("index tool must create an index request");
    };
    assert!(wait);
    assert!(debug);
    assert_eq!(request.root, Some(test_root()));
    assert_eq!(
        request.scan.globs.as_ref().expect("valid test fixture")[0].pattern,
        "*.rs"
    );
    assert_eq!(
        request
            .embedding
            .as_ref()
            .map(|model| model.reference.as_str()),
        Some("potion-base-8M")
    );
}

#[test]
fn index_is_addressed_by_root_and_rejects_obsolete_names() {
    let input: IndexInput =
        serde_json::from_value(serde_json::json!({"root": test_root()})).expect("root input");
    let IndexToolRequest::Index { options, .. } = input.into_request().expect("index input") else {
        panic!("index request");
    };
    assert_eq!(options.root, Some(test_root()));
    assert!(
        serde_json::from_value::<IndexInput>(serde_json::json!({
            "root": test_root(), "name": "docs"
        }))
        .is_err()
    );
    let schema = serde_json::to_value(schemars::schema_for!(IndexInput)).expect("index schema");
    assert!(schema["properties"].get("name").is_none());
}

#[cfg(windows)]
#[test]
fn rg_command_preserves_unquoted_windows_path_separators() {
    assert_eq!(
        super::scan_rg_command(r"rg needle src\cli").expect("managed rg command"),
        ["rg", "needle", r"src\cli"]
    );
}

#[cfg(not(windows))]
#[test]
fn rg_command_preserves_unquoted_shell_escapes() {
    assert_eq!(
        super::scan_rg_command(r"rg needle src\ cli").expect("managed rg command"),
        ["rg", "needle", "src cli"]
    );
}

#[test]
fn maps_full_rg_without_using_a_shell_and_enforces_root_scope() {
    let request = RgInput {
        root: test_root().display().to_string(),
        command: "rg -n -F 'resident manager' src | head -5".to_owned(),
    }
    .into_request()
    .expect("managed rg should map");
    assert!(!request.files);
    let request = request.request;
    assert_eq!(request.root, Some(test_root()));
    assert_eq!(request.query.as_deref(), Some("resident manager"));
    assert_eq!(request.rg_paths, [PathBuf::from("src")]);
    assert_eq!(request.limit, Some(5));
    assert!(request.rg_options.fixed_strings);

    assert!(
        RgInput {
            root: test_root().display().to_string(),
            command: "rg needle ../secret".to_owned(),
        }
        .into_request()
        .is_err()
    );
    assert!(
        RgInput {
            root: test_root().display().to_string(),
            command: "rg $(whoami)".to_owned(),
        }
        .into_request()
        .is_err()
    );
}

#[test]
fn rg_file_listing_maps_paths_without_a_pattern_and_enforces_root_scope() {
    for command in [
        "rg --files",
        "rg --files src -g '*.rs' --null | head -2",
        "rg -0 --files src -e '[' -f ../unused-patterns",
    ] {
        let parsed = RgInput {
            root: test_root().display().to_string(),
            command: command.to_owned(),
        }
        .into_request()
        .expect("file discovery request");
        assert!(parsed.files);
        assert_eq!(parsed.request.root, Some(test_root()));
        assert!(parsed.request.query.is_none());
        if command.contains("src") {
            assert_eq!(parsed.request.rg_paths, [PathBuf::from("src")]);
            assert!(parsed.null);
        }
        if command.contains("head") {
            assert_eq!(parsed.request.limit, Some(2));
            assert_eq!(parsed.request.rg_options.glob_rules[0].pattern, "*.rs");
        }
    }
    let outside = std::env::temp_dir().join("outside-workspace");
    for command in [
        "rg --files ../secret".to_owned(),
        "rg --files --ignore-file ../secret".to_owned(),
        format!("rg --files '{}'", outside.display()),
        "rg --files --json".to_owned(),
        "rg --files=true".to_owned(),
        "rg --null needle".to_owned(),
        "rg --files | head -0".to_owned(),
        "rg --files | sort".to_owned(),
        "rg --files $(whoami)".to_owned(),
    ] {
        assert!(
            RgInput {
                root: test_root().display().to_string(),
                command: command.clone(),
            }
            .into_request()
            .is_err(),
            "{command}"
        );
    }
}

#[test]
fn rg_rejects_symlink_following_for_content_search_and_file_listing() {
    for command in [
        "rg -L needle .",
        "rg --follow needle .",
        "rg -nL needle .",
        "rg --files -L",
        "rg --files --follow",
    ] {
        let error = RgInput {
            root: test_root().display().to_string(),
            command: command.to_owned(),
        }
        .into_request()
        .err()
        .expect("MCP rg rejects symlink following");
        assert!(error.contains("--follow"), "{command}: {error}");
    }
    for command in [
        "rg -e --follow .",
        "rg -e -L .",
        "rg --files -- --follow",
        "rg --files -- -L",
        "rg --no-follow needle .",
    ] {
        let parsed = RgInput {
            root: test_root().display().to_string(),
            command: command.to_owned(),
        }
        .into_request()
        .expect("literal patterns and paths do not enable symlink following");
        assert!(!parsed.request.follow, "{command}");
    }
}

#[test]
fn rejects_relative_roots_and_empty_queries() {
    let mut relative = input();
    relative.root = PathBuf::from("workspace").display().to_string();
    assert!(relative.into_request().is_err());

    let mut empty = input();
    empty.query = Some("  ".to_owned());
    empty.fts = None;
    assert!(empty.into_request().is_err());
}

fn index_input() -> IndexInput {
    IndexInput {
        root: test_root().display().to_string(),
        api_key: None,
        device: None,
        endpoint: None,
        drop: None,
        embedding: Some("potion-base-8M".to_owned()),
        rebuild: Some(false),
        reset_paths: None,
        included_formats: None,
        excluded_formats: None,
        globs: Some(GlobListInput::Rules(vec![GlobInput {
            pattern: "*.rs".to_owned(),
            case_insensitive: false,
        }])),
        insensitive_globs: None,
        include_hidden: None,
        use_default_ignores: None,
        nested_git: None,
        ignore_files: None,
        max_depth: None,
        max_file_size_bytes: None,
        follow_symlinks: None,
        embedding_concurrency: Some(2),
        debug: Some(true),
        wait: Some(true),
    }
}

fn digest_hex(digest: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        encoded.push(char::from(HEX[usize::from(byte >> 4)]));
        encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    encoded
}

struct LocalEmbeddingServer {
    address: SocketAddr,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl LocalEmbeddingServer {
    fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let stopping = Arc::new(AtomicBool::new(false));
        let worker = thread::spawn({
            let stopping = Arc::clone(&stopping);
            move || {
                while !stopping.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => serve_local_embeddings(stream).expect("mock response"),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(error) => panic!("mock listener: {error}"),
                    }
                }
            }
        });
        Ok(Self {
            address,
            stopping,
            worker: Some(worker),
        })
    }
}

impl Drop for LocalEmbeddingServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let joined = worker.join();
            if !thread::panicking() {
                assert!(joined.is_ok(), "mock embedding worker must exit cleanly");
            }
        }
    }
}

fn serve_local_embeddings(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut request = Vec::new();
    let mut buffer = [0; 4096];
    let (body_start, body_len) = loop {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        request.extend_from_slice(&buffer[..count]);
        if let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            let header = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
            let length = header
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .ok_or(std::io::ErrorKind::InvalidData)?
                .trim()
                .parse::<usize>()
                .map_err(|_| std::io::ErrorKind::InvalidData)?;
            break (end + 4, length);
        }
    };
    while request.len() < body_start + body_len {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        request.extend_from_slice(&buffer[..count]);
    }
    let body: serde_json::Value =
        serde_json::from_slice(&request[body_start..body_start + body_len])?;
    let dimension = usize::try_from(body["dimensions"].as_u64().unwrap_or(1024))
        .map_err(|_| std::io::ErrorKind::InvalidData)?
        .max(1);
    let inputs = body["input"]
        .as_array()
        .ok_or(std::io::ErrorKind::InvalidData)?;
    let data = inputs
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let mut embedding = vec![0.0_f32; dimension];
            embedding[index % dimension] = 1.0;
            serde_json::json!({"index": index, "embedding": embedding})
        })
        .collect::<Vec<_>>();
    let response = serde_json::to_vec(&serde_json::json!({"data": data}))?;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response.len()
    )?;
    stream.write_all(&response)
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // Keep the host-wire payload and reference round-trip evidence together.
async fn opt_in_retrieval_delivers_source_context_through_the_mcp_host_wire() {
    use rmcp::{ServiceExt, model::CallToolRequestParams};
    use sha2::{Digest, Sha256};
    use zg_engine::api::retrieval::{
        RetrievalAction, RetrievalExtent, RetrievalNeed, RetrievalReference, RetrievalRequest,
        RetrievalScope,
    };

    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let temporary = tempfile::tempdir().expect("workspace");
        let root = std::fs::canonicalize(temporary.path()).expect("canonical workspace");
        let metadata = root.join(".zvec-grep");
        std::fs::create_dir_all(&metadata).expect("workspace metadata");
        let manifest = serde_json::json!({
            "sourceRoot": {
                "recordedPath": root.to_string_lossy(),
                "recordedUsername": null
            },
            "scan": {},
            "indexVersion": null,
            "storageGeneration": null,
            "createdTime": 0,
            "updatedTime": 0,
            "index": { "state": "uninitialized" }
        });
        std::fs::write(
            metadata.join("manifest.json"),
            serde_json::to_vec(&manifest).expect("manifest JSON"),
        )
        .expect("isolated manifest");

        let content = "The MCP host receives this checked witness.\n";
        std::fs::write(root.join("notes.md"), content).expect("source witness");
        let engine = Arc::new(ZvecGrep::new());
        let server = ZvecGrepMcpServer::agent_direct_with_retrieval(Arc::clone(&engine));
        let (server_io, client_io) = tokio::io::duplex(8192);
        let task = tokio::spawn(async move {
            server
                .serve(server_io)
                .await
                .expect("MCP server")
                .waiting()
                .await
        });
        let client = ().serve(client_io).await.expect("MCP client");
        let reference = RetrievalReference {
            version: 1,
            workspace: root.clone(),
            scope: RetrievalScope::default(),
            relative_path: "notes.md".into(),
            source_sha256: digest_hex(&Sha256::digest(content.as_bytes())),
            start_byte: 0,
            end_byte: content.len(),
        };
        let input = RetrievalRequest::new(
            &root,
            RetrievalAction::Inspect {
                reference,
                extent: RetrievalExtent::Exact,
            },
        );
        let mut request = CallToolRequestParams::new(RETRIEVAL_TOOL_NAME);
        request.arguments = serde_json::to_value(input)
            .expect("typed retrieval request")
            .as_object()
            .cloned();
        let reply = client.call_tool(request).await.expect("host tool call");
        assert!(!reply.is_error.unwrap_or(false), "host response: {reply:?}");
        assert_eq!(reply.content.len(), 1, "one canonical host text block");
        let ContentBlock::Text(text) = &reply.content[0] else {
            panic!("retrieval context is delivered as text");
        };
        assert!(
            text.text.contains(content.trim_end()),
            "the caller-visible protocol body contains the checked source witness: {}",
            text.text
        );
        let structured = reply
            .structured_content
            .clone()
            .expect("retrieval response carries compact reference data");
        assert_eq!(structured["schemaVersion"], 1);
        let passage = structured["passages"]
            .as_array()
            .and_then(|passages| passages.first())
            .expect("Inspect returns the referenced source passage");
        assert!(passage.get("evidence").is_none());
        assert!(passage.get("content").is_none());
        assert!(
            !structured.to_string().contains(content.trim_end()),
            "structured content must not repeat source passage text"
        );
        let delivered_reference: RetrievalReference = serde_json::from_value(
            passage["reference"].clone(),
        )
        .expect("compact payload reference decodes to the typed request reference");
        assert_eq!(delivered_reference.workspace, root);
        assert_eq!(delivered_reference.scope, RetrievalScope::default());
        assert_eq!(delivered_reference.relative_path, Path::new("notes.md"));
        assert_eq!(
            delivered_reference.source_sha256,
            digest_hex(&Sha256::digest(content.as_bytes()))
        );
        assert_eq!(delivered_reference.start_byte, 0);
        assert_eq!(delivered_reference.end_byte, content.len());

        let follow_input = RetrievalRequest::new(
            &root,
            RetrievalAction::Follow {
                reference: delivered_reference.clone(),
                need: None,
            },
        );
        let mut follow_request = CallToolRequestParams::new(RETRIEVAL_TOOL_NAME);
        follow_request.arguments = serde_json::to_value(follow_input)
            .expect("round-trip typed Follow request")
            .as_object()
            .cloned();
        let follow_reply = client
            .call_tool(follow_request)
            .await
            .expect("host follows a reference from the preceding payload alone");
        assert!(
            !follow_reply.is_error.unwrap_or(false),
            "caller-visible reference round-trips through Follow: {follow_reply:?}"
        );
        let ContentBlock::Text(follow_text) = &follow_reply.content[0] else {
            panic!("Follow returns canonical rendered context");
        };
        assert!(follow_text.text.contains(content.trim_end()));
        let followed = follow_reply
            .structured_content
            .clone()
            .expect("Follow returns compact reference data");
        assert_eq!(followed["schemaVersion"], 1);
        let followed_reference: RetrievalReference = serde_json::from_value(
            followed["passages"][0]["reference"].clone(),
        )
        .expect("Follow payload reference decodes to the typed request reference");
        assert_eq!(followed_reference, delivered_reference);
        let invalid = RetrievalRequest::new(
            &root,
            RetrievalAction::Discover {
                need: RetrievalNeed {
                    original: " ".into(),
                    anchors: Vec::new(),
                    emphasis: Vec::new(),
                },
            },
        );
        let mut invalid_request = CallToolRequestParams::new(RETRIEVAL_TOOL_NAME);
        invalid_request.arguments = serde_json::to_value(invalid)
            .expect("serialize invalid typed request")
            .as_object()
            .cloned();
        let invalid_reply = client
            .call_tool(invalid_request)
            .await
            .expect("invalid request receives a structured tool error");
        assert!(invalid_reply.is_error.unwrap_or(false));
        let ContentBlock::Text(invalid_text) = &invalid_reply.content[0] else {
            panic!("invalid retrieval error is rendered as text");
        };
        assert!(invalid_text.text.contains("retrieval need must contain"));
        assert!(!invalid_text.text.contains("context requires a non-empty query or route"));
        let delivered_text_bytes = text.text.len();
        let serialized_response_bytes =
            serde_json::to_vec(&reply).expect("serialize host response").len();
        assert!(delivered_text_bytes <= 32 * 1024);
        assert!(serialized_response_bytes <= 1024 * 1024);
        println!(
            "MCP_RAG_DELIVERY text_bytes={delivered_text_bytes} serialized_bytes={serialized_response_bytes}"
        );

        client.cancel().await.expect("close MCP client");
        task.await
            .expect("MCP server task")
            .expect("server shutdown");
        engine.close();
    })
    .await
    .expect("host-delivery protocol test terminates");
}

#[cfg(unix)]
#[tokio::test]
#[allow(clippy::too_many_lines)] // Keep the isolated index and actual host-wire receipt together.
async fn adaptive_discovery_delivers_checked_rust_witnesses_through_the_mcp_host_wire() {
    use rmcp::{ServiceExt, model::CallToolRequestParams};
    use zg_engine::api::{
        context::options::ContextRouteMode,
        index::{
            IndexOptions,
            options::{Device, EmbeddingModelSpec},
        },
        retrieval::{NeedRole, RetrievalAction, RetrievalNeed, RetrievalRequest},
    };

    tokio::time::timeout(std::time::Duration::from_secs(30), Box::pin(async {
        const SOURCES: &[&str] = &[
            "crates/zg-transport-mcp/src/server.rs",
            "crates/zg-transport-mcp/src/toolset.rs",
            "crates/zg-transport-mcp/src/consent.rs",
            "crates/zg-transport-mcp/src/consent/continuation.rs",
            "crates/zg-transport-mcp/src/request.rs",
            "crates/zg-engine/src/api/retrieval.rs",
            "crates/zg-engine/src/api/evidence.rs",
            "crates/zg-engine/src/pipelines/retrieval.rs",
            "crates/zg-daemon/src/workspace_runtime/operations.rs",
            "docs/rag/RAG-TECHNICAL-SPEC.md",
        ];
        let temporary = tempfile::tempdir().expect("isolated Rust/Markdown workspace");
        let root = fs::canonicalize(temporary.path()).expect("canonical workspace");
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for relative in SOURCES {
            let source = repository.join(relative);
            let destination = root.join(relative);
            fs::create_dir_all(destination.parent().expect("source parent"))
                .expect("create source parent");
            fs::copy(source, destination).expect("copy local dogfood source");
        }

        // The isolated endpoint only builds a disposable index; measured RAG
        // discovery below is FTS-only and no source text leaves this process.
        let embedding = LocalEmbeddingServer::start().expect("loopback embedding fixture");
        let engine = Arc::new(ZvecGrep::new());
        let indexed = engine
            .index(IndexOptions {
                root: Some(root.clone()),
                rebuild: true,
                embedding: Some(EmbeddingModelSpec {
                    reference: "qwen/text-embedding-v4".into(),
                    revision: None,
                    cache_dir: None,
                    endpoint: None,
                    device: Device::Cpu,
                }),
                endpoint: Some(format!("http://{}/embeddings", embedding.address)),
                embedding_concurrency: Some(2),
                allow_remote: true,
                api_key: Some("local-test-only".into()),
                ..IndexOptions::default()
            })
            .await
            .expect("build isolated disposable index");
        assert_eq!(indexed.files_failed, 0, "all source files indexed");

        let server = ZvecGrepMcpServer::agent_direct_with_retrieval(Arc::clone(&engine));
        let (server_io, client_io) = tokio::io::duplex(8192);
        let task = tokio::spawn(async move {
            server
                .serve(server_io)
                .await
                .expect("MCP server")
                .waiting()
                .await
        });
        let client = ().serve(client_io).await.expect("MCP client");
        let mut wall_micros = Vec::new();
        let mut delivered_text_bytes = Vec::new();
        let mut serialized_response_bytes = Vec::new();
        for _ in 0..3 {
            let mut input = RetrievalRequest::new(
                &root,
                RetrievalAction::Discover {
                    need: RetrievalNeed {
                        original: "How does the MCP retrieval handler propagate cancellation and when does it request remote query consent?".into(),
                        anchors: vec![
                            "zvec_grep_retrieve".into(),
                            "request::run".into(),
                            "CancellationToken".into(),
                        ],
                        emphasis: vec![NeedRole::Qualification, NeedRole::RelatedSupport],
                    },
                },
            );
            input.routes = vec![ContextRouteMode::Fts];
            input.allow_remote = false;
            input.refresh = Some(zg_engine::api::context::options::RefreshPolicy::Off);
            let mut request = CallToolRequestParams::new(RETRIEVAL_TOOL_NAME);
            request.arguments = serde_json::to_value(input)
                .expect("typed retrieval request")
                .as_object()
                .cloned();
            let started = std::time::Instant::now();
            let reply = client.call_tool(request).await.expect("host tool call");
            wall_micros.push(started.elapsed().as_micros());
            assert!(!reply.is_error.unwrap_or(false), "host response: {reply:?}");
            assert_eq!(reply.content.len(), 1, "one canonical host text block");
            let ContentBlock::Text(text) = &reply.content[0] else {
                panic!("adaptive retrieval context is delivered as text");
            };
            let delivered_passage = |path: &str, markers: &[&str]| {
                text.text.split("--- P").skip(1).any(|passage| {
                    passage.contains(path) && markers.iter().all(|marker| passage.contains(marker))
                })
            };
            let request_witness = delivered_passage(
                "crates/zg-transport-mcp/src/request.rs",
                &["child_token", "signal"],
            );
            let consent_witness = delivered_passage(
                "crates/zg-transport-mcp/src/server.rs",
                &["RetrievalAction::Discover", "consent::search"],
            );
            assert!(
                request_witness,
                "MCP host body omitted request cancellation witness: {}",
                text.text
            );
            assert!(
                consent_witness,
                "MCP host body omitted server consent witness: {}",
                text.text
            );
            delivered_text_bytes.push(text.text.len());
            serialized_response_bytes.push(
                serde_json::to_vec(&reply)
                    .expect("serialize host response")
                    .len(),
            );
            assert!(text.text.len() <= 32 * 1024);
            assert!(serialized_response_bytes.last().copied().unwrap_or_default() <= 1024 * 1024);
        }
        let mut sorted_wall_micros = wall_micros.clone();
        sorted_wall_micros.sort_unstable();
        println!(
            "MCP_RAG_ADAPTIVE_DELIVERY warm_wall_micros={wall_micros:?} p50_wall_micros={} text_bytes={delivered_text_bytes:?} serialized_bytes={serialized_response_bytes:?} witnesses=2/2_each",
            sorted_wall_micros[1]
        );

        client.cancel().await.expect("close MCP client");
        task.await
            .expect("MCP server task")
            .expect("server shutdown");
        engine.close();
    }))
    .await
    .expect("adaptive host-delivery test terminates");
}
