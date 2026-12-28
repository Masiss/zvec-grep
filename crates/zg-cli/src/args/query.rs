//! Query argument helpers (extracted from args.rs).

use super::*;

pub(super) fn parse_categories(values: &[String]) -> Result<Vec<FileCategory>, CliError> {
    values
        .iter()
        .map(|value| {
            FileCategory::parse(value).ok_or_else(|| CliError::InvalidFileCategory(value.clone()))
        })
        .collect()
}

pub(crate) fn ordered_glob_rules(matches: &clap::ArgMatches) -> Vec<GlobRule> {
    let mut rules = Vec::new();
    for (name, case_insensitive) in [("globs", false), ("insensitive_globs", true)] {
        if let (Some(indices), Some(patterns)) =
            (matches.indices_of(name), matches.get_many::<String>(name))
        {
            rules.extend(indices.zip(patterns).map(|(index, pattern)| {
                (
                    index,
                    GlobRule {
                        pattern: pattern.clone(),
                        case_insensitive,
                    },
                )
            }));
        }
    }
    rules.sort_by_key(|(index, _)| *index);
    rules.into_iter().map(|(_, rule)| rule).collect()
}

#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools)]
pub struct QueryArgs {
    #[arg(long)]
    pub mode: Option<ClientMode>,
    #[arg(long = "force-direct")]
    pub force_direct: bool,
    #[arg(long)]
    pub rg: bool,
    #[arg(long)]
    pub debug: bool,
    #[arg(long)]
    pub trace: bool,
    #[arg(long, value_enum)]
    pub preview: Option<PreviewMode>,
    #[arg(long, value_enum)]
    pub color: Option<ColorMode>,
    #[arg(long, value_parser = parse_positive_usize)]
    pub limit: Option<usize>,
    #[arg(long = "hybrid", value_name = "QUERY")]
    pub hybrid_queries: Vec<String>,
    #[arg(long, value_name = "QUERY")]
    pub fts: Vec<String>,
    #[arg(long, value_name = "QUERY")]
    pub vector: Vec<String>,
    #[arg(long)]
    pub fuse: bool,
    #[arg(long, value_enum)]
    pub refresh: Option<RefreshMode>,
    #[arg(long = "prefer-symbol")]
    pub prefer_symbol: bool,
    #[arg(long = "symbol-type", value_enum)]
    pub symbol_types: Vec<SymbolTypeArg>,
    #[arg(long = "modified-after", value_parser = parse_modified_time)]
    pub modified_after: Option<u64>,
    #[arg(long = "modified-before", value_parser = parse_modified_time)]
    pub modified_before: Option<u64>,
    #[arg(long, env = "ZVEC_GREP_HOME")]
    pub home: Option<PathBuf>,
    #[arg(long = "api-key")]
    pub api_key: Option<String>,
    #[arg(long = "model-cache")]
    pub model_cache: Option<PathBuf>,
    #[arg(long, value_enum, ignore_case = true)]
    pub device: Option<DeviceArg>,
    #[arg(long = "allow-remote")]
    pub allow_remote: bool,
    #[command(flatten)]
    pub files: QueryFileArgs,
    #[arg(value_name = "QUERY", allow_hyphen_values = true)]
    pub values: Vec<String>,
    #[arg(skip)]
    pub literal_value_count: usize,
}

impl QueryArgs {
    pub(crate) fn positional_query_parts(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
    }

    pub(crate) fn output_options(&self) -> OutputOptions {
        OutputOptions {
            debug: self.debug,
            trace: self.trace,
            preview: self.preview.unwrap_or_default(),
            color: self.color.unwrap_or_default(),
        }
    }
}

#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools)]
pub struct IndexArgs {
    pub root: Option<PathBuf>,
    #[arg(long, conflicts_with = "mode")]
    pub daemon: bool,
    #[arg(long)]
    pub mode: Option<ClientMode>,
    #[arg(long = "no-wait", conflicts_with = "wait_timeout_ms")]
    pub no_wait: bool,
    #[arg(long = "wait-timeout-ms", value_parser = parse_positive_u64, conflicts_with = "no_wait")]
    pub wait_timeout_ms: Option<u64>,
    #[arg(long)]
    pub rebuild: bool,
    #[arg(long)]
    pub drop: bool,
    #[arg(long = "reset-paths")]
    pub reset_paths: bool,
    #[arg(long)]
    pub debug: bool,
    #[arg(long, value_enum)]
    pub color: Option<ColorMode>,
    #[arg(long, env = "ZVEC_GREP_HOME")]
    pub home: Option<PathBuf>,
    /// Single embedding model for this workspace; this version indexes text only.
    #[arg(long)]
    pub embedding: Option<String>,
    #[arg(long = "model-cache")]
    pub model_cache: Option<PathBuf>,
    #[arg(long, value_enum, ignore_case = true)]
    pub device: Option<DeviceArg>,
    #[arg(long = "api-key")]
    pub api_key: Option<String>,
    #[arg(long)]
    pub endpoint: Option<String>,
    #[arg(long = "embedding-concurrency", value_parser = parse_positive_usize)]
    pub embedding_concurrency: Option<usize>,
    #[arg(long = "allow-remote")]
    pub allow_remote: bool,
    #[command(flatten)]
    pub files: ScanArgs,
    /// Include formats inferred from file names, using the same catalog as indexed queries.
    #[arg(short = 't', long = "type", value_name = "FORMAT")]
    pub file_types: Vec<String>,
    /// Exclude formats inferred from file names, taking precedence over included formats.
    #[arg(short = 'T', long = "type-not", value_name = "FORMAT")]
    pub excluded_file_types: Vec<String>,
}

#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools)]
pub struct StatusArgs {
    pub root: Option<PathBuf>,
    #[arg(long)]
    pub mode: Option<ClientMode>,
    #[arg(long = "check-ready")]
    pub check_ready: bool,
    #[arg(long)]
    pub debug: bool,
    #[arg(long, value_enum)]
    pub color: Option<ColorMode>,
    #[arg(long, env = "ZVEC_GREP_HOME")]
    pub home: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct ServerArgs {
    #[arg(long)]
    pub stdio: bool,
    #[arg(long, value_name = "ADDRESS")]
    pub listen: Option<String>,
    #[arg(long, env = "ZVEC_GREP_HOME")]
    pub home: Option<PathBuf>,
    #[arg(long, value_enum)]
    pub mcp_toolset: Option<McpToolset>,
    /// Explicitly expose the opt-in grounded retrieval MCP tool.
    #[arg(long = "mcp-retrieval")]
    pub mcp_retrieval: bool,
    #[arg(long = "token-file", env = "ZVEC_GREP_SERVER_TOKEN_FILE")]
    pub token_file: Option<PathBuf>,
    #[command(subcommand)]
    pub action: Option<ServerAction>,
}

#[derive(Debug, Subcommand)]
pub enum ServerAction {
    On(ServerStartArgs),
    Off(ServerStopArgs),
    Status(ServerStatusArgs),
    Jobs(ServerJobsArgs),
    Cancel(ServerCancelArgs),
    #[command(hide = true)]
    Run(ServerStartArgs),
}

#[derive(Clone, Debug, Args)]
pub struct ServerStartArgs {
    #[arg(long)]
    pub listen: Option<String>,
    #[arg(long)]
    pub home: Option<PathBuf>,
    #[arg(long, env = "ZVEC_GREP_MCP_TOOLSET", value_enum)]
    pub mcp_toolset: Option<McpToolset>,
    /// Explicitly expose the opt-in grounded retrieval MCP tool.
    #[arg(long = "mcp-retrieval")]
    pub mcp_retrieval: bool,
    #[arg(long = "token-file")]
    pub token_file: Option<PathBuf>,
}

#[derive(Clone, Debug, Args)]
pub struct ServerStopArgs {
    #[arg(long)]
    pub home: Option<PathBuf>,
    #[arg(long = "token-file")]
    pub token_file: Option<PathBuf>,
}

#[derive(Clone, Debug, Args)]
pub struct ServerStatusArgs {
    #[arg(long)]
    pub home: Option<PathBuf>,
    #[arg(long = "check-ready")]
    pub check_ready: bool,
}

#[derive(Clone, Debug, Args)]
pub struct ServerJobsArgs {
    #[arg(long)]
    pub home: Option<PathBuf>,
    #[arg(long)]
    pub all: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Clone, Debug, Args)]
pub struct ServerCancelArgs {
    pub id: uuid::Uuid,
    #[arg(long)]
    pub home: Option<PathBuf>,
}
