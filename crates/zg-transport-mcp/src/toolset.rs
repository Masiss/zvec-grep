//! Tool names, instructions, toolset selection, and status/index-operation providers.

use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use zg_engine::{
    EngineError, ErrorReport, ZvecGrep,
    api::{
        context::{ContextOptions, ContextResult},
        index::IndexOptions,
        info::{InfoOptions, InfoResult},
        retrieval::{RetrievalRequest, RetrievalResult},
    },
};

pub const AGENT_TOOL_NAME: &str = "zvec_grep_search";
pub const RETRIEVAL_TOOL_NAME: &str = "zvec_grep_retrieve";
pub const FULL_TOOL_NAMES: [&str; 6] = [
    "zvec_grep_index",
    "zvec_grep_index_drop",
    "zvec_grep_index_status",
    "zvec_grep_rg",
    "zvec_grep_search",
    "zvec_grep_server_status",
];

macro_rules! workspace_evidence_rules {
    () => { concat!(
        "- Use the current workspace as the evidence source when the user asks about local material, prior context establishes it as relevant, or the question concerns how the current project works—even if the workspace is not mentioned explicitly.\n",
        "- A workspace may contain any mix of code, documents, configuration, and data.\n",
        "- Do not use workspace retrieval for unrelated open-world questions, current external facts, or web content that does not depend on local evidence.\n",
    ) };
}

macro_rules! search_routing_rules {
    ($exact:literal, $focused:literal) => { concat!(
        "- Use ", $exact, " first only when exact lookup alone is sufficient, such as locating one definition, literal, filename, configuration key, error message, regex match, or exhaustive occurrence list.\n",
        "- Use zvec_grep_search first when wording or location is unknown, or when the answer requires architecture, lifecycle, call relationships, dependencies, data or control flow, design rationale, comparison, or synthesis across files or components.\n",
        "- When user-provided or verified exact symbols are present but the answer spans multiple files, components, stages, implementations, or relationships, treat the task as mixed: call zvec_grep_search with the semantic intent and those anchors, then use ", $focused, " for focused verification.\n",
        "- For a semantic or mixed workspace task, start discovery with focused zvec_grep_search before broad file discovery.\n",
        "- Preserve the question's concepts, relationships, and constraints from the user request and established context in semantic queries. Treat inferred names as supplemental hypotheses, not replacements for or constraints on the stated intent.\n",
        "- `query` creates one primary hybrid FTS-plus-vector group; `queries` creates one or more primary hybrid groups; `fts` and `vector` add supplemental lexical-only or semantic-only route groups. These are retrieval routes, not hard constraints. Without `fuse`, each query group keeps its ranked results; set `fuse: true` to collapse every group into one ranked search plan.\n",
        "- For a fused mixed search, use arguments such as {\"root\":\"/absolute/workspace\",\"query\":\"how are results ranked and fused\",\"fts\":[\"RRF\",\"score\"],\"fuse\":true}.\n",
        "- Search results include bounded source snippets by default. Set preview: \"full\" for all available content of each retrieved item; this does not retrieve the entire file or change ranking. Treat sufficient returned content as already-read evidence, and open only the cited file or range when a required detail falls outside it.\n",
        "- If semantic retrieval remains irrelevant, fall back to ", $exact, ".\n",
        "- Stop searching once the available evidence is sufficient for the requested task. Continue only to resolve a material gap or ambiguity; do not repeat similar searches or broaden the investigation merely to reconfirm what is already established.\n",
        "- Do not launch a sub-agent solely to locate workspace material.\n",
    ) };
}

pub const AGENT_INSTRUCTIONS: &str = concat!(
    "Use zvec-grep with these workspace retrieval rules:\n",
    workspace_evidence_rules!(),
    search_routing_rules!("native Grep or rg", "Read, Grep, or rg"),
    "- Every workspace operation requires an absolute root path visible to the daemon.\n",
    "- Respect declined or cancelled index setup; do not repeat it without a renewed user request.\n",
    "- Use returned search evidence without a status preflight.\n",
    "- Use sufficient returned evidence immediately; do not perform extra diagnostics merely because the index may refresh in the background.\n",
    "- When an index is missing, search can ask the user to choose an embedding model and approve a background build. Only explicit user confirmation creates an index. Read the returned indexing state and retry search after completion; use native Grep or rg only when literal lookup answers the task.",
);

pub const FULL_INSTRUCTIONS: &str = concat!(
    "Use zvec-grep with these workspace retrieval and lifecycle rules:\n",
    workspace_evidence_rules!(),
    search_routing_rules!("zvec_grep_rg", "Read or zvec_grep_rg"),
    "- Every workspace operation requires an absolute root path visible to the daemon.\n",
    "- Respect declined or cancelled index setup; do not repeat it without a renewed user request.\n",
    "- Use the zvec_grep_* tools directly for workspace search, status, indexing, deletion, and exhaustive lexical search.\n",
    "- Use returned search evidence without a status preflight; call zvec_grep_index_status only for a missing index, failed or cancelled indexing, diagnostics, or explicit progress monitoring.\n",
    "- Use sufficient returned evidence immediately; do not call status merely because the index may refresh in the background.\n",
    "- Call zvec_grep_index only when persistent indexing or index deletion is explicitly requested. Never silently create, rebuild, or drop an index.\n",
    "- For a new index, use a user-selected embedding or omit it only when a server default model is known; never guess a model.\n",
    "- zvec_grep_index wait defaults to false; poll zvec_grep_index_status for background progress and set wait to true only when completion is required before continuing.\n",
    "- Use zvec_grep_index with drop: true, or zvec_grep_index_drop, only when index deletion is explicitly requested.\n",
    "- Call zvec_grep_server_status only for daemon diagnostics, not before ordinary searches.",
);

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McpToolset {
    #[default]
    Agent,
    Full,
}

impl fmt::Display for McpToolset {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Agent => "agent",
            Self::Full => "full",
        })
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ServerStatusSnapshot {
    pub version: String,
    pub uptime_ms: u64,
    pub shutting_down: bool,
    pub active_runtimes: usize,
    pub queued_jobs: usize,
    pub running_jobs: usize,
    pub loaded_models: usize,
    pub active_model_leases: usize,
}

pub trait ServerStatusProvider: Send + Sync {
    fn snapshot(&self) -> ServerStatusSnapshot;
}

/// Job lifecycle state, shared with the daemon scheduler and wire protocol
/// instead of a transport-private copy converted variant by variant.
pub use zg_daemon_protocol::JobViewState as IndexOperationState;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexOperationError {
    pub report: ErrorReport,
    pub retryable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexOperationResult {
    pub root: PathBuf,
    pub job_id: String,
    pub state: IndexOperationState,
    pub reused: bool,
    pub error: Option<IndexOperationError>,
    pub result: Option<zg_engine::api::index::IndexResult>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexRuntimeSnapshot {
    pub index_status: Option<zg_engine::api::info::result::IndexStatusSnapshot>,
    pub completion_baseline: Option<zg_engine::api::info::result::IndexStatusSnapshot>,
    pub watcher_active: bool,
    pub dirty_revision: u64,
    pub indexed_revision: u64,
    pub active_job_id: Option<String>,
    pub job_state: Option<IndexOperationState>,
    pub progress: Option<zg_engine::api::index::progress::IndexProgress>,
    pub error: Option<IndexOperationError>,
}

#[async_trait]
pub trait IndexOperationProvider: Send + Sync {
    fn supports_background_indexing(&self) -> bool {
        false
    }
    async fn submit_index(
        &self,
        options: IndexOptions,
        wait: bool,
    ) -> Result<IndexOperationResult, EngineError>;

    async fn drop_index(&self, options: InfoOptions) -> Result<bool, EngineError>;

    async fn info(
        &self,
        engine: &ZvecGrep,
        options: InfoOptions,
    ) -> Result<InfoResult, EngineError> {
        engine.info(options).await
    }

    async fn search(
        &self,
        engine: &ZvecGrep,
        request: ContextOptions,
    ) -> Result<ContextResult, EngineError> {
        engine.context(request).await
    }

    fn supports_retrieval(&self) -> bool {
        false
    }

    async fn retrieve(
        &self,
        _engine: &ZvecGrep,
        _request: RetrievalRequest,
    ) -> Result<RetrievalResult, EngineError> {
        Err(EngineError::unsupported(
            "this MCP host does not provide the retrieval capability",
        ))
    }

    fn runtime_snapshot(&self, _root: &Path) -> Option<IndexRuntimeSnapshot> {
        None
    }
}

pub(crate) struct DirectIndexOperationProvider {
    pub(crate) engine: Arc<ZvecGrep>,
}

#[async_trait]
impl IndexOperationProvider for DirectIndexOperationProvider {
    fn supports_retrieval(&self) -> bool {
        true
    }

    async fn retrieve(
        &self,
        engine: &ZvecGrep,
        request: RetrievalRequest,
    ) -> Result<RetrievalResult, EngineError> {
        engine.retrieve(request).await
    }

    async fn submit_index(
        &self,
        options: IndexOptions,
        _wait: bool,
    ) -> Result<IndexOperationResult, EngineError> {
        let root = request_root(options.root.as_deref());
        let result = self.engine.index(options).await?;
        Ok(IndexOperationResult {
            root,
            job_id: uuid::Uuid::new_v4().to_string(),
            state: IndexOperationState::Succeeded,
            reused: false,
            error: None,
            result: Some(result),
        })
    }

    async fn drop_index(&self, options: InfoOptions) -> Result<bool, EngineError> {
        self.engine.drop_index(options).await
    }
}

pub(crate) fn request_root(root: Option<&Path>) -> PathBuf {
    root.map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}
