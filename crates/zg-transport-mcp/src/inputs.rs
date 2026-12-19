//! Tool request input types accepted from MCP clients.

use crate::search_format::SearchPreview;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use zg_engine::api::{
    context::options::SymbolType,
    index::{
        IndexOptions,
        options::{GlobRule, deserialize_optional_update},
    },
    info::InfoOptions,
};

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GlobInput {
    #[schemars(length(min = 1, max = 1024))]
    pub pattern: String,
    #[serde(default)]
    pub case_insensitive: bool,
}

impl From<GlobInput> for GlobRule {
    fn from(value: GlobInput) -> Self {
        Self {
            pattern: value.pattern,
            case_insensitive: value.case_insensitive,
        }
    }
}

impl From<GlobRule> for GlobInput {
    fn from(value: GlobRule) -> Self {
        Self {
            pattern: value.pattern,
            case_insensitive: value.case_insensitive,
        }
    }
}

/// Public string/list globs plus the existing typed-rule extension.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum GlobListInput {
    One(String),
    Strings(Vec<String>),
    Rules(Vec<GlobInput>),
}

// Advertise optional numeric/boolean inputs as scalar types, with optionality
// expressed by the object's required list. Qwen-compatible tool parsers can
// return strings for schemars' nullable type arrays. These schema-only overrides
// preserve strict serde types and acceptance of null as absence. Do not apply
// them to fields where null clears a saved setting (Option<Option<T>>).
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchInput {
    /// Absolute workspace root visible to the daemon.
    #[schemars(length(min = 1, max = 1024))]
    pub root: String,
    /// One primary hybrid-search group.
    #[schemars(length(max = 4000))]
    pub query: Option<String>,
    /// One or more primary hybrid-search groups.
    pub queries: Option<QueryListInput>,
    /// Supplemental lexical-route groups.
    pub fts: Option<QueryListInput>,
    /// Supplemental semantic/vector-route groups.
    pub vector: Option<QueryListInput>,
    /// Maximum returned items per query group or fused plan.
    #[schemars(range(min = 1, max = 50), extend("type" = "integer"))]
    pub limit: Option<usize>,
    /// CLI source display: short bounds snippets; full preserves all available retrieved source content without changing retrieval or ranking. Freshness precedes results.
    #[serde(default)]
    pub preview: SearchPreview,
    /// Ordered path glob rules; later matching rules take precedence.
    #[schemars(length(max = 128))]
    pub globs: Option<GlobListInput>,
    /// Ordered case-insensitive rg glob rules, applied after globs.
    pub insensitive_globs: Option<PathListInput>,
    /// Ripgrep type names, such as ts, py, h or cpp.
    pub file_types: Option<PathListInput>,
    pub excluded_file_types: Option<PathListInput>,
    /// Formats inferred from indexed file names, such as rust or markdown; source contents are not inspected.
    pub included_formats: Option<PathListInput>,
    /// Exclude matching file-name formats, taking precedence over included formats.
    pub excluded_formats: Option<PathListInput>,
    /// Categories inferred from indexed file names, such as code or document.
    pub categories: Option<PathListInput>,
    /// Exclude matching file-name categories, taking precedence over categories.
    pub excluded_categories: Option<PathListInput>,
    /// Index-only refresh budget; query-vector inference keeps its own defaults.
    /// Controls llama.cpp contexts or concurrent batches/requests for other backends.
    #[schemars(range(min = 1), extend("type" = "integer"))]
    pub embedding_concurrency: Option<usize>,
    /// Collapse all query groups into one ranked plan.
    #[schemars(extend("type" = "boolean"))]
    pub fuse: Option<bool>,
    /// Prefer exact indexed symbols.
    #[schemars(extend("type" = "boolean"))]
    pub prefer_symbol: Option<bool>,
    /// Restrict indexed results to symbol types.
    #[serde(default)]
    #[schemars(length(max = 7))]
    pub symbol_types: Vec<SymbolTypeInput>,
    /// Only query files modified after this time.
    pub modified_after: Option<TimeInput>,
    /// Only query files modified before this time.
    pub modified_before: Option<TimeInput>,
    /// Include per-hit search trace.
    #[schemars(extend("type" = "boolean"))]
    pub trace: Option<bool>,
    /// Search now or wait for delivered workspace changes to be indexed.
    /// Resident servers cover watcher notifications received before the refresh
    /// barrier; OS notifications delivered later require a subsequent refresh.
    #[serde(default)]
    pub freshness: FreshnessInput,
    /// Allow eventual search to schedule a background index update.
    #[serde(default = "default_auto_update")]
    pub auto_update: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IndexInput {
    /// Absolute workspace root visible to the daemon.
    #[schemars(length(min = 1, max = 1024))]
    pub root: String,
    /// Saves the embedding provider API key encrypted in this workspace for subsequent operations.
    /// The decryption key is stored in the same workspace; copying it preserves access to the credential.
    #[schemars(length(min = 1, max = 8192))]
    pub api_key: Option<String>,
    /// Saves the local embedding device preference for this workspace.
    pub device: Option<DeviceInput>,
    /// Remote embedding endpoint override.
    #[schemars(length(max = 2048))]
    pub endpoint: Option<String>,
    /// Permanently remove the workspace index.
    #[schemars(extend("type" = "boolean"))]
    pub drop: Option<bool>,
    /// Single embedding model for this workspace; this version indexes text only.
    #[schemars(length(min = 1, max = 256))]
    pub embedding: Option<String>,
    /// Explicitly rebuild the existing index.
    #[schemars(extend("type" = "boolean"))]
    pub rebuild: Option<bool>,
    /// Clear saved scanning settings before applying this request.
    #[schemars(extend("type" = "boolean"))]
    pub reset_paths: Option<bool>,
    /// Persist file-name formats to include, such as rust or markdown; omitted keeps the saved list.
    pub included_formats: Option<PathListInput>,
    /// Persist file-name formats to exclude; an empty list clears this restriction.
    pub excluded_formats: Option<PathListInput>,
    #[schemars(length(max = 128))]
    pub globs: Option<GlobListInput>,
    /// Ordered case-insensitive rg glob rules, applied after globs.
    pub insensitive_globs: Option<PathListInput>,
    #[schemars(extend("type" = "boolean"))]
    pub include_hidden: Option<bool>,
    /// Apply built-in exclusions and discovered ignore files; explicit ignore files stay active.
    #[schemars(extend("type" = "boolean"))]
    pub use_default_ignores: Option<bool>,
    /// Whether indexing scans nested Git repositories and submodules.
    #[schemars(extend("type" = "boolean"))]
    pub nested_git: Option<bool>,
    pub ignore_files: Option<PathListInput>,
    #[serde(default, deserialize_with = "deserialize_optional_update")]
    pub max_depth: Option<Option<usize>>,
    /// Maximum file size in bytes; zero excludes all files, null clears the saved limit.
    #[serde(default, deserialize_with = "deserialize_optional_update")]
    pub max_file_size_bytes: Option<Option<u64>>,
    #[serde(rename = "follow", alias = "followSymlinks")]
    #[schemars(extend("type" = "boolean"))]
    pub follow_symlinks: Option<bool>,
    /// Index-only execution budget: llama.cpp contexts, local batches, or remote requests.
    /// llama.cpp and Transformers limits are capped at eight.
    #[schemars(range(min = 1), extend("type" = "integer"))]
    pub embedding_concurrency: Option<usize>,
    /// Include bounded skipped-file diagnostics after completion.
    #[schemars(extend("type" = "boolean"))]
    pub debug: Option<bool>,
    /// Wait for the submitted index job to finish.
    #[schemars(extend("type" = "boolean"))]
    pub wait: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct RootInput {
    /// Absolute workspace root visible to the daemon.
    #[schemars(length(min = 1, max = 1024))]
    pub root: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct RgInput {
    /// Absolute workspace root visible to the daemon.
    #[schemars(length(min = 1, max = 1024))]
    pub root: String,
    /// A command beginning with `rg`; parsed without a shell.
    #[schemars(length(min = 1, max = 4000))]
    pub command: String,
}

pub(crate) enum IndexToolRequest {
    Index {
        options: Box<IndexOptions>,
        wait: bool,
        debug: bool,
    },
    Drop(InfoOptions),
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct EmptyInput {}

/// Output state type: the shared job state itself (its serde and
/// `JsonSchema` derives produce the same wire shape this enum used to).
pub(crate) type IndexJobState = zg_daemon_protocol::JobViewState;

pub(crate) const MAX_QUERY_GROUPS: usize = 32;
pub(crate) const MAX_QUERY_CHARS: usize = 4_000;
pub(crate) const MAX_PATH_FILTERS: usize = 128;
pub(crate) const MAX_PATH_CHARS: usize = 1_024;
pub(crate) const MAX_SEARCH_LIMIT: usize = 50;

pub(crate) fn validate_text(name: &str, value: &str, min: usize, max: usize) -> Result<(), String> {
    let length = value.encode_utf16().count();
    if length < min || length > max {
        return Err(format!(
            "{name} must contain between {min} and {max} characters"
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum QueryListInput {
    One(#[schemars(length(max = 4000))] String),
    Many(#[schemars(length(max = 32), inner(length(max = 4000)))] Vec<String>),
}

impl QueryListInput {
    pub(crate) fn normalized(self, name: &str) -> Result<Vec<String>, String> {
        let values = match self {
            Self::One(value) => vec![value],
            Self::Many(values) => values,
        };
        if values.len() > MAX_QUERY_GROUPS {
            return Err(format!("{name} accepts at most {MAX_QUERY_GROUPS} values"));
        }
        for value in &values {
            validate_text(
                name,
                value,
                0,
                if name == "queries" || name == "fts" || name == "vector" {
                    MAX_QUERY_CHARS
                } else {
                    MAX_PATH_CHARS
                },
            )?;
        }
        Ok(values
            .into_iter()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .collect())
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum PathListInput {
    One(#[schemars(length(max = 1024))] String),
    Many(#[schemars(length(max = 128), inner(length(max = 1024)))] Vec<String>),
}

impl PathListInput {
    pub(crate) fn normalized(self, name: &str) -> Result<Vec<String>, String> {
        let values = match self {
            Self::One(value) => vec![value],
            Self::Many(values) => values,
        };
        if values.len() > MAX_PATH_FILTERS {
            return Err(format!("{name} accepts at most {MAX_PATH_FILTERS} values"));
        }
        for value in &values {
            validate_text(
                name,
                value,
                0,
                if name == "queries" || name == "fts" || name == "vector" {
                    MAX_QUERY_CHARS
                } else {
                    MAX_PATH_CHARS
                },
            )?;
        }
        Ok(values
            .into_iter()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .collect())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceInput {
    Auto,
    Cpu,
    Metal,
    Vulkan,
    Cuda,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SymbolTypeInput {
    Alias,
    Class,
    Enum,
    Function,
    Interface,
    Module,
    Value,
}

impl From<SymbolTypeInput> for SymbolType {
    fn from(value: SymbolTypeInput) -> Self {
        match value {
            SymbolTypeInput::Alias => Self::Alias,
            SymbolTypeInput::Class => Self::Class,
            SymbolTypeInput::Enum => Self::Enum,
            SymbolTypeInput::Function => Self::Function,
            SymbolTypeInput::Interface => Self::Interface,
            SymbolTypeInput::Module => Self::Module,
            SymbolTypeInput::Value => Self::Value,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FreshnessInput {
    #[default]
    Eventual,
    WaitForFresh,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TimeInput {
    EpochMillis(u64),
    Text(#[schemars(length(max = 128))] String),
}

const fn default_auto_update() -> bool {
    true
}
