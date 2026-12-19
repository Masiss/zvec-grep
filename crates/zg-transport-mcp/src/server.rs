//! MCP server struct, tool handlers, and `ServerHandler` implementation.

use std::sync::Arc;

use crate::{
    consent, inputs::*, normalize::*, outputs::*, request, results::*, rg_format, search_format,
    setup, toolset::*,
};

use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, tool::ToolCallContext, wrapper::Parameters},
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerInfo,
    },
    service::RequestContext,
    tool, tool_router,
};
use zg_engine::api::context::rg_args::files_options;
use zg_engine::{EngineError, ZvecGrep, api::info::InfoOptions};

#[derive(Clone)]
pub struct ZvecGrepMcpServer {
    pub(crate) engine: Arc<ZvecGrep>,
    pub(crate) index_operations: Arc<dyn IndexOperationProvider>,
    pub(crate) status: Option<Arc<dyn ServerStatusProvider>>,
    pub(crate) toolset: McpToolset,
    pub(crate) router: ToolRouter<Self>,
    pub(crate) consent_state: Arc<consent::ContinuationState>,
    pub(crate) setup_state: Arc<setup::SetupState>,
}

impl ZvecGrepMcpServer {
    #[must_use]
    /// Direct engine adapter without daemon watchers or background scheduling.
    pub fn agent_direct(engine: Arc<ZvecGrep>) -> Self {
        Self::build(engine, McpToolset::Agent, None)
    }

    #[must_use]
    pub fn agent_with_index_operations(
        engine: Arc<ZvecGrep>,
        index_operations: Arc<dyn IndexOperationProvider>,
    ) -> Self {
        Self::build_with_index_operations(engine, McpToolset::Agent, None, index_operations)
    }

    #[must_use]
    /// Direct engine adapter without daemon watchers or background scheduling.
    pub fn full_direct(engine: Arc<ZvecGrep>, status: Arc<dyn ServerStatusProvider>) -> Self {
        Self::build(engine, McpToolset::Full, Some(status))
    }

    #[must_use]
    pub fn full_with_index_operations(
        engine: Arc<ZvecGrep>,
        status: Arc<dyn ServerStatusProvider>,
        index_operations: Arc<dyn IndexOperationProvider>,
    ) -> Self {
        Self::build_with_index_operations(engine, McpToolset::Full, Some(status), index_operations)
    }

    pub(crate) fn build(
        engine: Arc<ZvecGrep>,
        toolset: McpToolset,
        status: Option<Arc<dyn ServerStatusProvider>>,
    ) -> Self {
        let index_operations: Arc<dyn IndexOperationProvider> =
            Arc::new(DirectIndexOperationProvider {
                engine: Arc::clone(&engine),
            });
        Self::build_with_index_operations(engine, toolset, status, index_operations)
    }

    pub(crate) fn build_with_index_operations(
        engine: Arc<ZvecGrep>,
        toolset: McpToolset,
        status: Option<Arc<dyn ServerStatusProvider>>,
        index_operations: Arc<dyn IndexOperationProvider>,
    ) -> Self {
        let mut router = Self::tool_router();
        if toolset == McpToolset::Full {
            let search = router.map.get_mut(AGENT_TOOL_NAME).expect("search route");
            search.attr.description = search.attr.description.as_ref().map(|description| {
                description
                    .replace("Use native Grep or rg instead", "Use zvec_grep_rg instead")
                    .into()
            });
        }
        if toolset == McpToolset::Agent {
            for name in FULL_TOOL_NAMES {
                if name != AGENT_TOOL_NAME {
                    router.disable_route(name);
                }
            }
        }
        Self {
            engine,
            index_operations,
            status,
            toolset,
            router,
            consent_state: Arc::new(consent::ContinuationState::default()),
            setup_state: Arc::new(setup::SetupState::default()),
        }
    }

    #[must_use]
    pub fn listed_tools(&self) -> Vec<rmcp::model::Tool> {
        self.router.list_all()
    }
}

#[tool_router]
impl ZvecGrepMcpServer {
    #[tool(
        name = "zvec_grep_search",
        description = "Search a workspace index for semantic, relational, cross-file, or multi-hop evidence such as architecture, call chains, dependencies, lifecycle, data or control flow, design rationale, and comparisons. Use it when exact lookup alone cannot answer a workspace-grounded question. Results start with freshness and any global index diagnostics, followed by CLI-formatted bounded source snippets; set preview: \"full\" to return all available source content of each retrieved item without changing retrieval or ranking. Treat sufficient returned content as already-read evidence without a status preflight. Use native Grep or rg instead when exact lookup alone is sufficient. A missing index can request user model selection and authorization; accepted setup starts a background build and returns indexing status. Retry after completion.",
        annotations(
            title = "Search with zvec-grep",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn zvec_grep_search(
        &self,
        Parameters(input): Parameters<SearchInput>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let preview = input.preview;
        let mut request = input
            .into_request()
            .map_err(|message| ErrorData::invalid_params(message, None))?;
        if setup::SetupState::is_continuation(&context) {
            return self
                .setup_state
                .resume(
                    &self.engine,
                    self.index_operations.as_ref(),
                    request,
                    &context,
                )
                .await;
        }
        if let Some(reply) = self
            .setup_state
            .running(request.root.as_deref(), self.index_operations.as_ref())
        {
            return Ok(reply.into());
        }
        if let Err(error) = consent::search(&mut request, &context).await {
            return Ok(error_result(&error).into());
        }
        let original = request.clone();
        let result = request::run(&context, |progress, signal| {
            request.on_progress = progress;
            request.signal = Some(signal);
            self.index_operations.search(&self.engine, request)
        })
        .await;

        Ok(match result {
            Ok(reply) => {
                record_mcp_retrieval(&reply, &original);
                let mut result = CallToolResult::success(vec![ContentBlock::text(
                    search_format::format_search_result(&reply, preview),
                )]);
                if let Some(config) = zg_observability::config() {
                    let mut meta = serde_json::Map::new();
                    meta.insert(
                        "zvecGrepObservability".to_owned(),
                        serde_json::to_value(config).unwrap_or(serde_json::Value::Null),
                    );
                    result.meta = Some(rmcp::model::MetaObject(meta));
                }
                result.into()
            }
            Err(error) if error.code() == EngineError::NOT_FOUND => {
                return self
                    .setup_state
                    .start(
                        &self.engine,
                        self.index_operations.as_ref(),
                        original,
                        &context,
                        error,
                    )
                    .await;
            }
            Err(error) => error_result(&error).into(),
        })
    }

    #[tool(
        name = "zvec_grep_index",
        description = "Activate an absolute workspace root to create, incrementally update, rebuild, or explicitly drop its index. Do not call this tool to create, rebuild, or drop an index unless the user requested persistent indexing or index deletion.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<IndexOutput>(),
        annotations(
            title = "Ensure or drop zvec-grep index",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn zvec_grep_index(
        &self,
        Parameters(input): Parameters<IndexInput>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let request = input
            .into_request()
            .map_err(|message| ErrorData::invalid_params(message, None))?;
        Ok(match request {
            IndexToolRequest::Index {
                mut options,
                wait,
                debug,
            } => {
                if let Err(error) = consent::index(&mut options, &context).await {
                    return Ok(error_result(&error));
                }
                match request::run(&context, |progress, signal| {
                    options.on_progress = progress;
                    options.signal = Some(signal);
                    self.index_operations.submit_index(*options, wait)
                })
                .await
                {
                    Ok(reply) => index_operation_to_result(&reply, debug),
                    Err(error) => error_result(&error),
                }
            }
            IndexToolRequest::Drop(request) => {
                let root = request_root(request.root.as_deref());
                match self.index_operations.drop_index(request).await {
                    Ok(removed) => drop_result_to_index_result(&root, removed),
                    Err(error) => error_result(&error),
                }
            }
        })
    }

    #[tool(
        name = "zvec_grep_index_drop",
        description = "Delete the persisted index for an absolute workspace root and release its daemon runtime.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<IndexDropOutput>(),
        annotations(
            title = "Drop zvec-grep workspace index",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn zvec_grep_index_drop(
        &self,
        Parameters(input): Parameters<RootInput>,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let root = absolute_root(&input.root)
            .map_err(|message| ErrorData::invalid_params(message, None))?;
        let request = InfoOptions {
            root: Some(root.clone()),
            include_status: false,
        };
        Ok(match self.index_operations.drop_index(request).await {
            Ok(removed) => drop_result_to_result(&root, removed),
            Err(error) => error_result(&error),
        })
    }

    #[tool(
        name = "zvec_grep_rg",
        description = "Run exhaustive ripgrep across workspace material without an index. Pass a command starting with `rg`; it is parsed as arguments and never executed by a shell. Results are exhaustive unless a trailing `| head -N` explicitly bounds them.",
        annotations(
            title = "Search with managed ripgrep",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn zvec_grep_rg(
        &self,
        Parameters(input): Parameters<RgInput>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let parsed = input
            .into_request()
            .map_err(|message| ErrorData::invalid_params(message, None))?;
        let mut request = parsed.request;
        if parsed.files {
            let limit = request.limit;
            let mut options = files_options(request);
            return Ok(
                match request::run(&context, |_, signal| {
                    options.signal = Some(signal);
                    self.engine.files(options)
                })
                .await
                {
                    Ok(reply) => rg_format::files(&reply, limit, parsed.null),
                    Err(error) => error_result(&error),
                },
            );
        }
        Ok(
            match request::run(&context, |progress, signal| {
                request.on_progress = progress;
                request.signal = Some(signal);
                self.engine.context(request)
            })
            .await
            {
                Ok(reply) => context_result_to_tool_result(&reply),
                Err(error) => error_result(&error),
            },
        )
    }

    #[tool(
        name = "zvec_grep_index_status",
        description = "Read persisted index status for an absolute root. Use only after a missing-index response, indexing failure or cancellation, explicit progress monitoring, or daemon diagnostics.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<IndexStatusOutput>(),
        annotations(
            title = "Inspect zvec-grep index status",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn zvec_grep_index_status(
        &self,
        Parameters(input): Parameters<RootInput>,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let root = absolute_root(&input.root)
            .map_err(|message| ErrorData::invalid_params(message, None))?;
        let request = InfoOptions {
            root: Some(root),
            include_status: true,
        };
        Ok(
            match self.index_operations.info(&self.engine, request).await {
                Ok(reply) => {
                    let runtime = self.index_operations.runtime_snapshot(&reply.root);
                    info_result_to_tool_result(reply, runtime)
                }
                Err(error) => error_result(&error),
            },
        )
    }

    #[tool(
        name = "zvec_grep_server_status",
        description = "Read daemon version, queue, runtime and model-pool summary without exposing repository paths.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<ServerStatusOutput>(),
        annotations(
            title = "Inspect zvec-grep server status",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn zvec_grep_server_status(
        &self,
        Parameters(_input): Parameters<EmptyInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let status = self.status.as_ref().ok_or_else(|| {
            ErrorData::internal_error("server status provider is unavailable", None)
        })?;
        Ok(structured_result(ServerStatusOutput::from(
            status.snapshot(),
        )))
    }
}

impl ServerHandler for ZvecGrepMcpServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(rmcp::model::Implementation::new(
                "zvec-grep",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                match self.toolset {
                    McpToolset::Agent => AGENT_INSTRUCTIONS,
                    McpToolset::Full => FULL_INSTRUCTIONS,
                }
                .to_owned(),
            )
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        mut context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if let Some(arguments) = &request.arguments {
            for (field, value) in arguments {
                if value.is_null()
                    && !(request.name == "zvec_grep_index"
                        && matches!(field.as_str(), "maxDepth" | "maxFileSizeBytes"))
                {
                    return Err(ErrorData::invalid_params(
                        format!("{field} cannot be null; omit the field to use its default"),
                        None,
                    ));
                }
                if request.name == "zvec_grep_search"
                    && matches!(
                        field.as_str(),
                        "includeHidden"
                            | "useDefaultIgnores"
                            | "ignoreFiles"
                            | "maxDepth"
                            | "maxFileSizeBytes"
                            | "follow"
                    )
                {
                    return Err(ErrorData::invalid_params(
                        format!(
                            "{field} configures scanning; use zvec_grep_index to change the indexed scope"
                        ),
                        None,
                    ));
                }
            }
        }
        if self
            .router
            .list_all()
            .iter()
            .any(|tool| tool.name == request.name)
        {
            if setup::is_setup_state(&request) && request.name != AGENT_TOOL_NAME {
                return Err(ErrorData::invalid_params(
                    "Index setup state belongs to its original search",
                    None,
                ));
            }
            context.extensions.insert(setup::SetupCall(request.clone()));
            if !setup::is_setup_state(&request) {
                match self.consent_state.prepare(&request, &mut context) {
                    Ok(Some(result)) => return Ok(result),
                    Ok(None) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        self.router
            .call(ToolCallContext::new(self, request, context))
            .await
    }

    fn discover(
        &self,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<rmcp::model::DiscoverResult, ErrorData>> + Send {
        std::future::ready(Ok(rmcp::model::DiscoverResult::from_server_info(
            self.supported_protocol_versions().into_owned(),
            self.get_info(),
        )
        .with_ttl_ms(3_600_000)
        .with_cache_scope(rmcp::model::CacheScope::Private)))
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + Send {
        std::future::ready(Ok(ListToolsResult {
            tools: self.router.list_all(),
            ttl_ms: Some(3_600_000),
            cache_scope: Some(rmcp::model::CacheScope::Private),
            ..ListToolsResult::default()
        }))
    }
}
