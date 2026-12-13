//! Command-line parsing, validation, request construction, and terminal rendering.

mod authorization;
mod diagnostics;
mod highlight;
mod install;
mod jobs;
mod jsonc;
mod managed_rg;
mod management;
mod messages;
mod path_lookup;
mod paths;
pub mod preview;
pub use refresh::finalize_refresh;
mod progress;
mod refresh;
mod render;
mod setup;
mod status;
mod stdio;
mod terminal;
mod theme;
pub use diagnostics::{diagnostic_color_for_args, exit_parse_error, format_error_report};
pub use jobs::write_jobs;
pub use management::{
    write_authorization_revoke_result, write_authorization_revoke_with_options,
    write_authorization_status, write_config_result, write_index_drop_result,
    write_index_drop_with_options, write_index_result, write_index_with_options,
};
pub use messages::{MessageKind, write_error_message, write_error_report, write_message};
pub use paths::output_path;
pub use progress::IndexProgressDisplay;
pub use setup::{
    IndexCancellation, ModelSelection, SetupAuthorizationDecision, prompt_setup_authorization,
    prompt_setup_credential,
};
pub use status::{write_info_result, write_info_with_options};
pub use stdio::stdout;
pub use terminal::{stderr_supports_ansi, stdout_supports_ansi};

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    str::FromStr,
};

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use thiserror::Error;
use zg_engine::api::{
    context::{
        ContextOptions,
        options::{
            ContextRoute, ContextRouteMode, FileCategory, FileFormat, QueryFilter, RgGlob,
            SymbolType,
        },
    },
    files::FilesOptions,
    index::{
        IndexOptions,
        options::{Device, EmbeddingModelSpec, GlobRule, ScanRulesUpdate},
    },
    info::InfoOptions,
};

pub use authorization::{
    AuthorizationDecision, QueryAuthorizationDecision, prompt_index_authorization,
    prompt_query_authorization, use_fts_only,
};

pub use install::{
    InstallError, InstallOutcome, IntegrationUpgradeEntryKind, IntegrationUpgradeSummary,
    execute_install, execute_uninstall, execute_upgrade_installed, resolve_server_listen,
    resolve_server_url, write_integration_upgrade_entry, write_integration_upgrade_summary,
};
pub use managed_rg::{
    ManagedRgArgumentError, ParsedRgArgs, files_options, parse_managed_rg_args, parse_rg_args,
};
pub use path_lookup::{write_path_lookup_result, write_path_lookup_with_terminals};
pub use render::{
    HelpTopicError, help_text, print_help, write_context_result, write_context_status,
    write_context_status_with_options, write_context_with_options, write_file_paths,
    write_index_incompatible_error, write_warning,
};

#[derive(Debug, Parser)]
#[command(
    name = "zg",
    about = "Agent-friendly workspace search",
    disable_help_flag = true,
    disable_help_subcommand = true,
    disable_version_flag = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<CommandLine>,
}

#[derive(Debug, Subcommand)]
pub enum CommandLine {
    /// Search indexed context or run managed ripgrep.
    Query(QueryArgs),
    /// Build, rebuild, or drop the workspace index.
    Index(IndexArgs),
    /// Show workspace and index status.
    Status(StatusArgs),
    /// Manage the resident MCP daemon.
    Server(ServerArgs),
    /// Configure provider credentials and model defaults.
    Config(ConfigArgs),
    /// Manage workspace Remote Embedding authorization.
    Auth(AuthArgs),
    /// Install agent integrations.
    Install(InstallArgs),
    /// Remove agent integrations.
    Uninstall(UninstallArgs),
    /// Show help for a command or topic.
    Help(HelpArgs),
    /// Print the installed version.
    Version,
    /// Print embedded build provenance as JSON.
    BuildInfo,
    /// Summarize local observability events.
    Observability(ObservabilityArgs),
}

#[derive(Clone, Debug, Args)]
pub struct ObservabilityArgs {
    #[arg(long, env = "ZVEC_GREP_OBSERVABILITY_HOME")]
    pub home: Option<PathBuf>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct AuthArgs {
    #[command(subcommand)]
    pub action: AuthAction,
    #[arg(global = true)]
    pub root: Option<PathBuf>,
    #[arg(long, global = true)]
    pub embedding: Option<String>,
    #[arg(long, global = true)]
    pub endpoint: Option<String>,
    #[arg(long, global = true, value_enum)]
    pub color: Option<ColorMode>,
}

#[derive(Debug, Subcommand)]
pub enum AuthAction {
    Grant {
        #[arg(long, value_parser = ["embedding"], required = true)]
        capability: String,
        #[arg(long, value_parser = ["workspace"], required = true)]
        scope: String,
    },
    Status,
    Revoke,
}

#[derive(Debug, Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub action: ConfigAction,
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    Provider {
        #[command(subcommand)]
        action: ProviderAction,
    },
    Model {
        #[command(subcommand)]
        action: ModelAction,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProviderAction {
    Set {
        reference: String,
        #[arg(long)]
        api_key: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ModelAction {
    Set {
        reference: String,
        #[arg(long)]
        endpoint: Option<String>,
        #[arg(long, value_enum, ignore_case = true)]
        device: Option<DeviceArg>,
        #[arg(long = "default")]
        default_model: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum McpInstallTransport {
    #[default]
    Stdio,
    Http,
}

#[derive(Clone, Debug, Args)]
#[allow(clippy::struct_excessive_bools)] // CLI switches are constrained by clap conflicts and dependencies.
pub struct InstallArgs {
    #[arg(long, conflicts_with_all = ["targets", "positional_targets", "yes", "force", "transport", "mcp_toolset", "mcp_tool_timeout_seconds", "mcp_token_env"])]
    pub upgrade_installed: bool,
    #[arg(long, requires = "upgrade_installed")]
    pub dry_run: bool,
    #[arg(long = "target", value_name = "AGENT", action = clap::ArgAction::Append)]
    pub targets: Vec<String>,
    #[arg(long = "mcp-transport", value_enum)]
    pub transport: Option<McpInstallTransport>,
    #[arg(long = "mcp-toolset", value_enum)]
    pub mcp_toolset: Option<McpToolset>,
    #[arg(
        long = "mcp-tool-timeout",
        value_name = "SECONDS",
        default_value_t = 600,
        value_parser = parse_positive_u64
    )]
    pub mcp_tool_timeout_seconds: u64,
    #[arg(long = "mcp-token-env", value_name = "NAME", value_parser = parse_environment_variable)]
    pub mcp_token_env: Option<String>,
    #[arg(long)]
    pub yes: bool,
    #[arg(long)]
    pub force: bool,
    #[arg(value_name = "AGENT")]
    pub positional_targets: Vec<String>,
}

#[derive(Clone, Debug, Args)]
pub struct UninstallArgs {
    #[arg(long = "target", value_name = "AGENT", action = clap::ArgAction::Append)]
    pub targets: Vec<String>,
    #[arg(long)]
    pub yes: bool,
    #[arg(value_name = "AGENT")]
    pub positional_targets: Vec<String>,
}

#[derive(Debug, Args)]
pub struct HelpArgs {
    pub topic: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum ClientMode {
    Direct,
    Server,
    Auto,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum McpToolset {
    #[default]
    Agent,
    Full,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum ColorMode {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum PreviewMode {
    None,
    #[default]
    Short,
    Full,
    Detail,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum RefreshMode {
    Background,
    Wait,
    #[default]
    Off,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum DeviceArg {
    Auto,
    Cpu,
    Metal,
    Vulkan,
    Cuda,
}

impl From<DeviceArg> for Device {
    fn from(value: DeviceArg) -> Self {
        match value {
            DeviceArg::Auto => Self::Auto,
            DeviceArg::Cpu => Self::Cpu,
            DeviceArg::Metal => Self::Metal,
            DeviceArg::Vulkan => Self::Vulkan,
            DeviceArg::Cuda => Self::Cuda,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum SymbolTypeArg {
    Alias,
    Class,
    Enum,
    Function,
    Interface,
    Module,
    Value,
}

impl From<SymbolTypeArg> for SymbolType {
    fn from(value: SymbolTypeArg) -> Self {
        match value {
            SymbolTypeArg::Alias => Self::Alias,
            SymbolTypeArg::Class => Self::Class,
            SymbolTypeArg::Enum => Self::Enum,
            SymbolTypeArg::Function => Self::Function,
            SymbolTypeArg::Interface => Self::Interface,
            SymbolTypeArg::Module => Self::Module,
            SymbolTypeArg::Value => Self::Value,
        }
    }
}

#[derive(Clone, Debug, Default, Args)]
pub struct ScanArgs {
    #[arg(short = 'g', long = "glob", value_name = "GLOB")]
    pub globs: Vec<String>,
    #[arg(long = "iglob", value_name = "GLOB")]
    pub insensitive_globs: Vec<String>,
    #[arg(skip)]
    pub glob_rules: Vec<GlobRule>,
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub hidden: Option<bool>,
    #[arg(long = "no-ignore", num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub no_ignore: Option<bool>,
    #[arg(long = "nested-git", num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub nested_git: Option<bool>,
    #[arg(long = "ignore-file", value_name = "PATH")]
    pub ignore_files: Vec<PathBuf>,
    #[arg(long = "max-depth", value_parser = parse_non_negative_usize)]
    pub max_depth: Option<usize>,
    #[arg(long = "max-filesize", value_parser = parse_byte_size)]
    pub max_file_size_bytes: Option<u64>,
    #[arg(short = 'L', long = "follow", num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub follow_symlinks: Option<bool>,
}

impl ScanArgs {
    fn update(&self) -> ScanRulesUpdate {
        ScanRulesUpdate {
            globs: (!self.glob_rules.is_empty()).then(|| self.glob_rules.clone()),
            include_hidden: self.hidden,
            use_default_ignores: self.no_ignore.map(|value| !value),
            nested_git: self.nested_git,
            ignore_files: (!self.ignore_files.is_empty()).then(|| self.ignore_files.clone()),
            max_depth: self.max_depth.map(Some),
            max_file_size_bytes: self.max_file_size_bytes.map(Some),
            follow_symlinks: self.follow_symlinks,
            ..ScanRulesUpdate::default()
        }
    }

    fn has_scan_options(&self) -> bool {
        self.hidden.is_some()
            || self.no_ignore.is_some()
            || self.nested_git.is_some()
            || self.follow_symlinks.is_some()
            || !self.ignore_files.is_empty()
            || self.max_depth.is_some()
            || self.max_file_size_bytes.is_some()
    }

    fn is_empty(&self) -> bool {
        self.globs.is_empty() && self.insensitive_globs.is_empty() && !self.has_scan_options()
    }
}

#[derive(Clone, Debug, Default, Args)]
pub struct QueryFileArgs {
    #[command(flatten)]
    pub scan: ScanArgs,
    /// Include formats inferred from file names; rg mode uses its native type definitions.
    #[arg(short = 't', long = "type", value_name = "FORMAT")]
    pub file_types: Vec<String>,
    /// Exclude formats inferred from file names; rg mode uses its native type definitions.
    #[arg(short = 'T', long = "type-not", value_name = "FORMAT")]
    pub excluded_file_types: Vec<String>,
    /// Include categories inferred from indexed file names.
    #[arg(long = "category", value_name = "CATEGORY")]
    pub categories: Vec<String>,
    /// Exclude categories inferred from indexed file names.
    #[arg(long = "category-not", value_name = "CATEGORY")]
    pub excluded_categories: Vec<String>,
}

impl QueryFileArgs {
    fn apply_context(&self, request: &mut ContextOptions) -> Result<(), CliError> {
        let scan = &self.scan;
        if scan.nested_git.is_some() {
            return Err(CliError::NestedGitRequiresIndex);
        }
        if request.rg {
            if !self.categories.is_empty() || !self.excluded_categories.is_empty() {
                return Err(CliError::RgWithIndexedOptions);
            }
            // Keep the CLI's mixed -g/--iglob order before native parser rules.
            let mut rules = scan
                .glob_rules
                .iter()
                .map(|rule| RgGlob {
                    pattern: rule.pattern.clone(),
                    case_insensitive: rule.case_insensitive,
                })
                .collect::<Vec<_>>();
            rules.append(&mut request.rg_options.glob_rules);
            request.rg_options.glob_rules = rules;
            request.file_types.extend(self.file_types.iter().cloned());
            request
                .excluded_file_types
                .extend(self.excluded_file_types.iter().cloned());
            if let Some(value) = scan.hidden {
                request.hidden = value;
            }
            if let Some(value) = scan.no_ignore {
                request.no_ignore = value;
            }
            if let Some(value) = scan.follow_symlinks {
                request.follow = value;
            }
            request
                .ignore_files
                .extend(scan.ignore_files.iter().cloned());
            request.max_depth = scan.max_depth.or(request.max_depth);
            request.max_file_size_bytes = scan.max_file_size_bytes.or(request.max_file_size_bytes);
        } else {
            if scan.has_scan_options() {
                return Err(CliError::IndexedScanOptions);
            }
            request.filter.globs.clone_from(&scan.glob_rules);
            request.filter.included_formats = parse_formats(&self.file_types)?;
            request.filter.excluded_formats = parse_formats(&self.excluded_file_types)?;
            request.filter.categories = parse_categories(&self.categories)?;
            request.filter.excluded_categories = parse_categories(&self.excluded_categories)?;
        }
        Ok(())
    }
}

fn parse_formats(values: &[String]) -> Result<Vec<FileFormat>, CliError> {
    values
        .iter()
        .map(|value| {
            FileFormat::parse(value).ok_or_else(|| CliError::InvalidFileFormat(value.clone()))
        })
        .collect()
}

fn parse_categories(values: &[String]) -> Result<Vec<FileCategory>, CliError> {
    values
        .iter()
        .map(|value| {
            FileCategory::parse(value).ok_or_else(|| CliError::InvalidFileCategory(value.clone()))
        })
        .collect()
}

fn ordered_glob_rules(matches: &clap::ArgMatches) -> Vec<GlobRule> {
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
    fn positional_query_parts(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
    }

    fn output_options(&self) -> OutputOptions {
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

#[derive(Debug)]
pub enum CliPlan {
    Files {
        request: Box<FilesOptions>,
        null: bool,
    },
    Query {
        mode: ClientMode,
        home: Option<PathBuf>,
        request: Box<ContextOptions>,
        path_lookup: bool,
        output: OutputOptions,
    },
    Index {
        mode: ClientMode,
        home: Option<PathBuf>,
        operation: IndexOperation,
        no_wait: bool,
        wait_timeout_ms: Option<u64>,
        output: OutputOptions,
    },
    Status {
        mode: ClientMode,
        home: Option<PathBuf>,
        request: InfoOptions,
        check_ready: bool,
        output: OutputOptions,
    },
    Auth(AuthArgs),
    Config(ConfigArgs),
    Server(ServerPlan),
    Install(InstallArgs),
    Uninstall(UninstallArgs),
    Help(Option<String>),
    Version,
    BuildInfo,
    Observability(ObservabilityArgs),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OutputOptions {
    pub debug: bool,
    pub trace: bool,
    pub preview: PreviewMode,
    pub color: ColorMode,
}

#[derive(Debug)]
pub enum IndexOperation {
    Build(Box<IndexOptions>),
    Drop(InfoOptions),
}

#[derive(Debug)]
pub enum ServerPlan {
    Stdio(ServerStartArgs),
    On(ServerStartArgs),
    Off(ServerStopArgs),
    Status(ServerStatusArgs),
    Jobs(ServerJobsArgs),
    Cancel(ServerCancelArgs),
    Run(ServerStartArgs),
}

#[derive(Debug, Error)]
pub enum CliError {
    #[error(
        "--limit cannot be combined with --rg --files; use glob or type filters to narrow the file list"
    )]
    FilesWithLimit,
    #[error(
        "zg requires text or --hybrid/--fts/--vector routes; use zg --help search for examples"
    )]
    MissingQuery,
    #[error("--rg cannot be combined with --hybrid, --fts, --vector, or --fuse")]
    RgWithIndexedRoutes,
    #[error("--rg cannot be combined with indexed preview, trace, refresh, or symbol options")]
    RgWithIndexedOptions,
    #[error(
        "filesystem scanning options apply to --index or --rg; use --index to change saved scanning settings"
    )]
    IndexedScanOptions,
    #[error("--nested-git can only be used with zg --index")]
    NestedGitRequiresIndex,
    #[error("unknown indexed file format: {0}")]
    InvalidFileFormat(String),
    #[error("unknown indexed file category: {0}")]
    InvalidFileCategory(String),
    #[error("--force-direct requires --mode direct")]
    ForceDirectMode,
    #[error("--json is not supported; use --preview none, short, full, or detail for text output")]
    RemovedJson,
    #[error("--human has been removed; use --preview detail for detailed output")]
    RemovedHuman,
    #[error("--compact has been removed; use --preview none, short, or full")]
    RemovedCompact,
    #[error("unknown option: {0}")]
    UnknownQueryOption(String),
    #[error("--modified-after must not be later than --modified-before")]
    InvalidModifiedRange,
    #[error("zg --index --drop cannot be combined with indexing options")]
    DropWithIndexOptions,
    #[error("use `zg --server --stdio` or choose one of: on, off, status, run")]
    MissingServerAction,
    #[error("--stdio cannot be combined with a server action")]
    StdioWithServerAction,
    #[error("--no-wait and --wait-timeout-ms require --daemon or --mode server")]
    IndexWaitRequiresServer,
    #[error("--no-wait and --wait-timeout-ms are only supported for index builds")]
    IndexWaitForBuildOnly,
    #[error("ZVEC_GREP_MCP_TOOLSET must be agent or full")]
    InvalidToolsetEnvironment,
    #[error("ZVEC_GREP_MODE must be direct, server, or auto")]
    InvalidModeEnvironment,
    #[error("--mcp-token-env requires --mcp-transport http")]
    InstallTokenRequiresHttp,
    #[error(transparent)]
    ManagedRg(#[from] ManagedRgArgumentError),
    #[error(transparent)]
    Config(#[from] zg_engine::EngineError),
}

impl Cli {
    /// Presentation options are available before plan validation, including on errors.
    #[must_use]
    pub fn output_options(&self) -> OutputOptions {
        let (debug, color) = match self.command.as_ref() {
            Some(CommandLine::Query(args)) => (args.debug, args.color),
            Some(CommandLine::Index(args)) => (args.debug, args.color),
            Some(CommandLine::Status(args)) => (args.debug, args.color),
            Some(CommandLine::Auth(args)) => (false, args.color),
            _ => (false, None),
        };
        OutputOptions {
            debug,
            color: color.unwrap_or_default(),
            ..Default::default()
        }
    }
    /// Parses process arguments after normalizing the TS CLI's option-anywhere
    /// query syntax for clap.
    #[must_use]
    pub fn parse() -> Self {
        let arguments = std::env::args_os().collect::<Vec<_>>();
        let color = diagnostic_color_for_args(&arguments[1..]);
        match Self::try_parse_from(arguments) {
            Ok(cli) => cli,
            Err(error) => exit_parse_error(&error, color),
        }
    }

    /// Parses an explicit argument iterator with TS-compatible query ordering.
    ///
    /// # Errors
    ///
    /// Returns clap's structured parse error for invalid command syntax.
    pub fn try_parse_from<I, T>(arguments: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let arguments = arguments.into_iter().map(Into::into).collect::<Vec<_>>();
        let arguments = normalize_command(arguments)?;
        let (arguments, literal_value_count) = normalize_query_argument_order(arguments);
        let command = arguments
            .get(1)
            .and_then(|value| value.to_str())
            .unwrap_or("help")
            .to_owned();
        let matches = Self::command()
            .bin_name("zg")
            .try_get_matches_from(arguments)
            .map_err(|mut error| {
                use clap::error::{ContextKind, ContextValue};
                if let Some(ContextValue::StyledStr(usage)) = error.get(ContextKind::Usage) {
                    let public_name = if command == "query" {
                        "zg".to_owned()
                    } else {
                        format!("zg --{command}")
                    };
                    let usage =
                        usage
                            .to_string()
                            .replacen(&format!("zg {command}"), &public_name, 1);
                    error.insert(ContextKind::Usage, ContextValue::StyledStr(usage.into()));
                }
                error
            })?;
        let mut cli = Self::from_arg_matches(&matches)?;
        match (&mut cli.command, matches.subcommand()) {
            (Some(CommandLine::Index(args)), Some((_, submatches))) => {
                args.files.glob_rules = ordered_glob_rules(submatches);
            }
            (Some(CommandLine::Query(args)), Some((_, submatches))) => {
                args.files.scan.glob_rules = ordered_glob_rules(submatches);
                args.literal_value_count = literal_value_count;
            }
            _ => {}
        }
        Ok(cli)
    }

    /// Warns when multiple positional arguments include a phrase that may have
    /// been intended as a separate query. Shell quote characters are unavailable.
    #[must_use]
    pub fn positional_query_warning(&self) -> Option<String> {
        let Some(CommandLine::Query(args)) = &self.command else {
            return None;
        };
        if args.rg {
            return None;
        }
        let parts = args.positional_query_parts().collect::<Vec<_>>();
        if parts.len() < 2 || !parts.iter().any(|part| part.contains(char::is_whitespace)) {
            return None;
        }
        Some(format!(
            "Warning: positional query arguments are merged into one query: {:?}. For separate queries, use repeated --hybrid flags, e.g. zg --hybrid \"connection pool\" --hybrid \"socket timeout\".",
            parts.join(" ")
        ))
    }

    /// Converts terminal arguments into a transport-independent execution plan.
    ///
    /// # Errors
    ///
    /// Returns [`CliError`] when options are incompatible.
    pub fn into_plan(self, current_dir: PathBuf) -> Result<CliPlan, CliError> {
        let Some(command) = self.command else {
            return Ok(CliPlan::Help(None));
        };
        match command {
            CommandLine::Query(args) => query_plan(args, current_dir),
            CommandLine::Index(args) => index_plan(args, &current_dir),
            CommandLine::Status(args) => Ok(CliPlan::Status {
                mode: resolve_client_mode(args.mode)?,
                home: args.home,
                request: InfoOptions {
                    root: Some(resolve_from(&current_dir, args.root.as_deref())),
                    include_status: true,
                },
                check_ready: args.check_ready,
                output: OutputOptions {
                    debug: args.debug,
                    color: args.color.unwrap_or_default(),
                    ..OutputOptions::default()
                },
            }),
            CommandLine::Server(args) => server_plan(args).map(CliPlan::Server),
            CommandLine::Help(args) => Ok(CliPlan::Help(args.topic)),
            CommandLine::Version => Ok(CliPlan::Version),
            CommandLine::BuildInfo => Ok(CliPlan::BuildInfo),
            CommandLine::Observability(args) => Ok(CliPlan::Observability(args)),
            CommandLine::Config(args) => Ok(CliPlan::Config(args)),
            CommandLine::Auth(mut args) => {
                args.root = Some(resolve_from(&current_dir, args.root.as_deref()));
                Ok(CliPlan::Auth(args))
            }
            CommandLine::Install(args) => {
                if args.mcp_token_env.is_some() && args.transport != Some(McpInstallTransport::Http)
                {
                    return Err(CliError::InstallTokenRequiresHttp);
                }
                Ok(CliPlan::Install(args))
            }
            CommandLine::Uninstall(args) => Ok(CliPlan::Uninstall(args)),
        }
    }
}

fn action_for_flag(value: &OsStr) -> Option<&'static str> {
    match value.to_str()? {
        "--index" => Some("index"),
        "--status" => Some("status"),
        "--install" => Some("install"),
        "--uninstall" => Some("uninstall"),
        "--config" => Some("config"),
        "--auth" => Some("auth"),
        "--server" => Some("server"),
        "--observability" => Some("observability"),
        _ => None,
    }
}

#[must_use]
pub fn compatibility_warning_for_args(arguments: &[OsString]) -> Option<String> {
    let first = arguments.first()?.to_str()?;
    let purpose = match first {
        "query" | "search" => None,
        "index" => Some("To build the index"),
        "status" => Some("To show workspace and index status"),
        "install" => Some("To install agent integrations"),
        "uninstall" => Some("To remove agent integrations"),
        "config" => Some("To manage configuration"),
        "auth" => Some("To manage workspace authorization"),
        "server" => Some("To manage the server"),
        "observability" => Some("To summarize local observability events"),
        "help" => Some("To display help"),
        "version" => Some("To display the CLI version"),
        "build-info" => Some("To display build provenance"),
        _ => return None,
    };
    let parsed =
        Cli::try_parse_from(std::iter::once(OsString::from("zg")).chain(arguments.iter().cloned()));
    if let Ok(cli) = &parsed
        && !matches!(&cli.command, Some(CommandLine::Query(_)))
    {
        return None;
    }
    let parts = parsed
        .ok()
        .and_then(|cli| {
            let Some(CommandLine::Query(args)) = cli.command else {
                return None;
            };
            validate_query(&args, resolve_query_mode(&args).ok()?).ok()?;
            // Managed-rg positional arguments include paths, not additional search words.
            (!args.rg).then(|| {
                args.positional_query_parts()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
        })
        .unwrap_or_else(|| vec![first.to_owned()]);
    let text = parts.join(" ");
    let remaining = parts[1..].join(" ");
    let full = if purpose.is_none() && !remaining.is_empty() {
        "full "
    } else {
        ""
    };
    let warning =
        format!("Warning: `{first}` is not a subcommand; the {full}search text is {text:?}.");
    Some(if let Some(purpose) = purpose {
        format!("{warning}\n         {purpose}, use `zg --{first}`.")
    } else if !remaining.is_empty() {
        format!("{warning}\n         To search for {remaining:?} only, use `zg -- {remaining}`.")
    } else {
        warning
    })
}

fn index_concurrency_flag(text: &str) -> bool {
    text == "--embedding-concurrency" || text.starts_with("--embedding-concurrency=")
}

fn validate_index_concurrency_scope(
    requested: bool,
    action: Option<(usize, &str)>,
) -> Result<(), clap::Error> {
    if requested && !matches!(action, Some((_, "index"))) {
        return Err(clap::Error::raw(
            clap::error::ErrorKind::ArgumentConflict,
            "--embedding-concurrency can only be used with zg --index",
        ));
    }
    Ok(())
}

fn management_option_with_value(text: &str) -> bool {
    matches!(
        text,
        "--embedding"
            | "--endpoint"
            | "--embedding-concurrency"
            | "--listen"
            | "--token-file"
            | "--mcp-toolset"
            | "--target"
            | "--mcp-transport"
            | "--mcp-tool-timeout"
            | "--mcp-token-env"
            | "--capability"
            | "--scope"
    )
}

fn normalize_build_info(
    arguments: &mut [std::ffi::OsString],
) -> Result<Vec<std::ffi::OsString>, clap::Error> {
    if arguments.len() != 2 {
        return Err(clap::Error::raw(
            clap::error::ErrorKind::TooManyValues,
            "--build-info does not accept arguments",
        ));
    }
    arguments[1] = "build-info".into();
    Ok(arguments.to_vec())
}

#[allow(clippy::too_many_lines)]
fn normalize_command(mut arguments: Vec<OsString>) -> Result<Vec<OsString>, clap::Error> {
    let Some(first) = arguments.get(1).cloned() else {
        return Ok(arguments);
    };
    match first.to_str() {
        Some("-h" | "--help") => {
            if arguments.len() > 3 {
                return Err(clap::Error::raw(
                    clap::error::ErrorKind::TooManyValues,
                    format!("{} accepts at most one topic", first.to_string_lossy()),
                ));
            }
            arguments[1] = "help".into();
            return Ok(arguments);
        }
        Some(value) if value.starts_with("--help=") => {
            let topic = &value[7..];
            if arguments.len() > 2 || topic.is_empty() {
                return Err(clap::Error::raw(
                    clap::error::ErrorKind::InvalidValue,
                    "--help=<topic> requires one non-empty topic and no extra arguments",
                ));
            }
            arguments[1] = "help".into();
            arguments.push(topic.into());
            return Ok(arguments);
        }
        Some("--build-info") => return normalize_build_info(&mut arguments),
        Some("--observability") => {
            arguments[1] = "observability".into();
            return Ok(arguments);
        }
        Some("-v" | "--version") => {
            if arguments.len() != 2 {
                return Err(clap::Error::raw(
                    clap::error::ErrorKind::TooManyValues,
                    format!("{} does not accept arguments", first.to_string_lossy()),
                ));
            }
            arguments[1] = "version".into();
            return Ok(arguments);
        }
        _ => {}
    }
    let mut action = None;
    let mut help_requested = false;
    let mut positional_indices = Vec::new();
    let mut index_concurrency_requested = false;
    let mut index = 1;
    while let Some(argument) = arguments.get(index) {
        if argument == OsStr::new("--") {
            positional_indices.extend(index + 1..arguments.len());
            break;
        }
        if let Some(command) = action_for_flag(argument)
            && action.replace((index, command)).is_some()
        {
            return Err(clap::Error::raw(
                clap::error::ErrorKind::ArgumentConflict,
                "Only one management action can be used at a time",
            ));
        }
        help_requested |= matches!(argument.to_str(), Some("-h" | "--help"));
        let text = argument.to_string_lossy();
        if text == "--no-color" || text.starts_with("--no-color=") {
            return Err(clap::Error::raw(
                clap::error::ErrorKind::UnknownArgument,
                "--no-color is no longer supported; use --color never instead",
            ));
        }
        index_concurrency_requested |= index_concurrency_flag(&text);
        if !text.starts_with('-') || text == "-" {
            positional_indices.push(index);
        }
        index += if query_option_with_value(&text)
            || managed_rg::takes_separate_value(&text)
            || management_option_with_value(&text)
        {
            2
        } else {
            1
        };
    }
    validate_index_concurrency_scope(index_concurrency_requested, action)?;
    if help_requested {
        let topic = if let Some((_, command)) = action {
            command
        } else {
            positional_help_topic(&arguments, &positional_indices).unwrap_or("search")
        }
        .to_owned();
        arguments.truncate(1);
        arguments.push("help".into());
        arguments.push(topic.into());
    } else {
        let command = if let Some((index, command)) = action {
            arguments.remove(index);
            command
        } else {
            "query"
        };
        arguments.insert(1, command.into());
    }
    Ok(arguments)
}

fn positional_help_topic<'a>(
    arguments: &'a [OsString],
    positional_indices: &[usize],
) -> Option<&'a str> {
    let [index] = positional_indices else {
        return None;
    };
    arguments[*index]
        .to_str()
        .filter(|topic| help_text(Some(topic)).is_ok())
}

fn normalize_query_argument_order(arguments: Vec<OsString>) -> (Vec<OsString>, usize) {
    if arguments.get(1).and_then(|value| value.to_str()) != Some("query") {
        return (arguments, 0);
    }
    let mut prefix = arguments[..2].to_vec();
    let mut options = Vec::new();
    let mut values = Vec::new();
    let mut literal = Vec::new();
    let mut index = 2;
    let mut after_separator = false;
    while index < arguments.len() {
        let argument = &arguments[index];
        if after_separator {
            literal.push(argument.clone());
            index += 1;
            continue;
        }
        if argument == OsStr::new("--") {
            after_separator = true;
            index += 1;
            continue;
        }
        let text = argument.to_string_lossy();
        if let Some(text) = argument
            .to_str()
            .filter(|text| query_attached_option(text) && !text.starts_with("--"))
        {
            options.push(text[..2].into());
            options.push(text[2..].into());
        } else if query_option_without_value(&text) || query_attached_option(&text) {
            options.push(argument.clone());
        } else if query_option_with_value(&text) {
            options.push(argument.clone());
            if let Some(value) = arguments.get(index + 1) {
                options.push(value.clone());
                index += 1;
            }
        } else {
            values.push(argument.clone());
            if managed_rg::takes_separate_value(&text)
                && let Some(value) = arguments.get(index + 1)
            {
                values.push(value.clone());
                index += 1;
            }
        }
        index += 1;
    }
    prefix.extend(options);
    if !values.is_empty() || after_separator {
        // Keep clap from consuming a literal `--` inside a managed-rg option value.
        prefix.push("--".into());
    }
    prefix.extend(values);
    let literal_value_count = literal.len();
    prefix.extend(literal);
    (prefix, literal_value_count)
}

fn query_option_without_value(value: &str) -> bool {
    matches!(
        value,
        "--force-direct"
            | "--rg"
            | "--debug"
            | "--trace"
            | "--fuse"
            | "--prefer-symbol"
            | "--allow-remote"
            | "--hidden"
            | "--no-ignore"
            | "--nested-git"
            | "--follow"
            | "-L"
    )
}

fn query_option_with_value(value: &str) -> bool {
    matches!(
        value,
        "--mode"
            | "--preview"
            | "--color"
            | "--limit"
            | "--hybrid"
            | "--fts"
            | "--vector"
            | "--refresh"
            | "--symbol-type"
            | "--modified-after"
            | "--modified-before"
            | "--home"
            | "--api-key"
            | "--model-cache"
            | "--device"
            | "--glob"
            | "-g"
            | "--iglob"
            | "--type"
            | "-t"
            | "--type-not"
            | "--category"
            | "--category-not"
            | "-T"
            | "--ignore-file"
            | "--max-depth"
            | "--max-filesize"
    )
}

fn query_attached_option(value: &str) -> bool {
    value.starts_with("--mode=")
        || value.starts_with("--preview=")
        || value.starts_with("--color=")
        || value.starts_with("--limit=")
        || value.starts_with("--hybrid=")
        || value.starts_with("--fts=")
        || value.starts_with("--vector=")
        || value.starts_with("--refresh=")
        || value.starts_with("--symbol-type=")
        || value.starts_with("--modified-after=")
        || value.starts_with("--modified-before=")
        || value.starts_with("--home=")
        || value.starts_with("--api-key=")
        || value.starts_with("--model-cache=")
        || value.starts_with("--device=")
        || value.starts_with("--glob=")
        || value.starts_with("--iglob=")
        || value.starts_with("--type=")
        || value.starts_with("--type-not=")
        || value.starts_with("--category=")
        || value.starts_with("--category-not=")
        || value.starts_with("--hidden=")
        || value.starts_with("--no-ignore=")
        || value.starts_with("--nested-git=")
        || value.starts_with("--follow=")
        || value.starts_with("--ignore-file=")
        || value.starts_with("--max-depth=")
        || value.starts_with("--max-filesize=")
        || (value.starts_with("-g") && value.len() > 2)
        || (value.starts_with("-t") && value.len() > 2)
        || (value.starts_with("-T") && value.len() > 2)
}

fn resolve_client_mode(explicit: Option<ClientMode>) -> Result<ClientMode, CliError> {
    if let Some(mode) = explicit {
        return Ok(mode);
    }
    if let Some(value) = std::env::var_os("ZVEC_GREP_MODE").filter(|value| !value.is_empty()) {
        return match value.to_str() {
            Some("direct") => Ok(ClientMode::Direct),
            Some("server") => Ok(ClientMode::Server),
            Some("auto") => Ok(ClientMode::Auto),
            _ => Err(CliError::InvalidModeEnvironment),
        };
    }
    match zg_engine::config::client_mode()?.as_deref() {
        Some("direct") => Ok(ClientMode::Direct),
        Some("server") => Ok(ClientMode::Server),
        Some("auto") | None => Ok(ClientMode::Auto),
        _ => unreachable!("global client mode is validated when read"),
    }
}

fn resolve_query_mode(args: &QueryArgs) -> Result<ClientMode, CliError> {
    if args.rg {
        Ok(ClientMode::Direct)
    } else {
        resolve_client_mode(args.mode)
    }
}

fn validate_query(args: &QueryArgs, mode: ClientMode) -> Result<(), CliError> {
    if args.force_direct && mode != ClientMode::Direct {
        return Err(CliError::ForceDirectMode);
    }
    if args.rg
        && (!args.hybrid_queries.is_empty()
            || !args.fts.is_empty()
            || !args.vector.is_empty()
            || args.fuse)
    {
        return Err(CliError::RgWithIndexedRoutes);
    }
    if args.rg
        && (args.preview.is_some()
            || args.trace
            || args.refresh.is_some()
            || args.prefer_symbol
            || !args.symbol_types.is_empty())
    {
        return Err(CliError::RgWithIndexedOptions);
    }
    let values = &args.values[..args.values.len() - args.literal_value_count];
    let mut index = 0;
    while let Some(value) = values.get(index) {
        if value == "--human" {
            return Err(CliError::RemovedHuman);
        }
        if value == "--compact" {
            return Err(CliError::RemovedCompact);
        }
        index += if args.rg && managed_rg::takes_separate_value(value) {
            2
        } else {
            1
        };
    }
    if !args.rg {
        if values.iter().any(|value| value == "--json") {
            return Err(CliError::RemovedJson);
        }
        if let Some(option) = values
            .iter()
            .find(|value| value.starts_with('-') && *value != "-")
        {
            return Err(CliError::UnknownQueryOption(option.clone()));
        }
    }
    Ok(())
}

fn query_plan(mut args: QueryArgs, current_dir: PathBuf) -> Result<CliPlan, CliError> {
    let mode = resolve_query_mode(&args)?;
    validate_query(&args, mode)?;
    let path_lookup = uses_path_lookup(&args);
    let home = args.home.clone();
    let output = args.output_options();
    let mut files = false;
    let mut null = false;
    let mut request = if args.rg {
        if args.literal_value_count > 0 {
            args.values
                .insert(args.values.len() - args.literal_value_count, "--".into());
        }
        let parsed = managed_rg::parse_rg_args(&args.values, true)?;
        files = parsed.files;
        null = parsed.null;
        parsed.request
    } else {
        let positional_query = args.positional_query_parts().collect::<Vec<_>>().join(" ");
        let queries = std::iter::once(positional_query)
            .chain(args.hybrid_queries)
            .map(|query| query.trim().to_owned())
            .filter(|query| !query.is_empty())
            .collect::<Vec<_>>();
        let routes = args
            .fts
            .into_iter()
            .map(|query| ContextRoute {
                mode: ContextRouteMode::Fts,
                query,
            })
            .chain(args.vector.into_iter().map(|query| ContextRoute {
                mode: ContextRouteMode::Vector,
                query,
            }))
            .collect::<Vec<_>>();
        if queries.is_empty() && routes.is_empty() {
            return Err(CliError::MissingQuery);
        }
        ContextOptions {
            queries,
            routes,
            fuse: args.fuse,
            limit: args.limit,
            refresh: Some(refresh::context_refresh_policy(mode, args.refresh)),
            auto_update: !matches!(args.refresh, Some(RefreshMode::Off))
                && (mode != ClientMode::Direct || matches!(args.refresh, Some(RefreshMode::Wait))),
            trace: args.trace,
            prefer_symbol: args.prefer_symbol,
            filter: QueryFilter {
                symbol_types: args.symbol_types.into_iter().map(Into::into).collect(),
                modified_after_epoch_ms: args.modified_after,
                modified_before_epoch_ms: args.modified_before,
                ..QueryFilter::default()
            },
            ..ContextOptions::default()
        }
    };
    request.allow_remote = args.allow_remote;
    request.api_key = args.api_key;
    request.device = args.device.map(Into::into);
    request.model_cache = args
        .model_cache
        .map(|path| resolve_from(&current_dir, Some(&path)));
    request.limit = args.limit;
    if request.rg {
        request.rg_options.modified_after_epoch_ms = args.modified_after;
        request.rg_options.modified_before_epoch_ms = args.modified_before;
    }
    if args
        .modified_after
        .zip(args.modified_before)
        .is_some_and(|(after, before)| after > before)
    {
        return Err(CliError::InvalidModifiedRange);
    }
    request.root = Some(current_dir);
    args.files.apply_context(&mut request)?;
    request.ignore_files = request
        .ignore_files
        .into_iter()
        .map(|path| resolve_from(request.root.as_deref().expect("query root"), Some(&path)))
        .collect();
    if files {
        if args.limit.is_some() {
            return Err(CliError::FilesWithLimit);
        }
        return Ok(CliPlan::Files {
            request: Box::new(managed_rg::files_options(request)),
            null,
        });
    }
    Ok(CliPlan::Query {
        mode,
        home,
        request: Box::new(request),
        path_lookup,
        output,
    })
}

fn uses_path_lookup(args: &QueryArgs) -> bool {
    !args.rg
        && args.hybrid_queries.is_empty()
        && args.fts.is_empty()
        && args.vector.is_empty()
        && !args.fuse
        && !args.prefer_symbol
        && !args.trace
        && args.refresh.is_none()
        && args.symbol_types.is_empty()
        && args.values.len() == 1
        && is_path_query(&args.values[0])
}

fn is_path_query(query: &str) -> bool {
    let query = query.trim();
    !query.is_empty()
        && !query.chars().any(char::is_whitespace)
        && !query.contains("://")
        && !query.contains(['?', '*', '<', '>', '|'])
        && (query.contains(['/', '\\'])
            || query.rsplit_once('.').is_some_and(|(_, extension)| {
                (1..=12).contains(&extension.len())
                    && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
            }))
}

fn index_plan(mut args: IndexArgs, current_dir: &Path) -> Result<CliPlan, CliError> {
    args.model_cache = args
        .model_cache
        .map(|path| resolve_from(current_dir, Some(&path)));
    let root = resolve_from(current_dir, args.root.as_deref());
    let mode = if args.daemon {
        ClientMode::Server
    } else {
        resolve_client_mode(args.mode)?
    };
    let home = args.home.clone();
    if (args.no_wait || args.wait_timeout_ms.is_some()) && mode != ClientMode::Server {
        return Err(CliError::IndexWaitRequiresServer);
    }
    if (args.no_wait || args.wait_timeout_ms.is_some()) && args.drop {
        return Err(CliError::IndexWaitForBuildOnly);
    }
    let output = OutputOptions {
        debug: args.debug,
        color: args.color.unwrap_or_default(),
        ..OutputOptions::default()
    };
    if args.drop {
        if args.rebuild
            || args.reset_paths
            || args.embedding.is_some()
            || args.model_cache.is_some()
            || args.device.is_some()
            || args.api_key.is_some()
            || args.endpoint.is_some()
            || args.embedding_concurrency.is_some()
            || args.allow_remote
            || args.debug
            || !args.files.is_empty()
            || !args.file_types.is_empty()
            || !args.excluded_file_types.is_empty()
        {
            return Err(CliError::DropWithIndexOptions);
        }
        return Ok(CliPlan::Index {
            mode,
            home,
            operation: IndexOperation::Drop(InfoOptions {
                root: Some(root),
                include_status: false,
            }),
            no_wait: false,
            wait_timeout_ms: None,
            output,
        });
    }
    let mut scan = args.files.update();
    if !args.file_types.is_empty() {
        scan.included_formats = Some(parse_formats(&args.file_types)?);
    }
    if !args.excluded_file_types.is_empty() {
        scan.excluded_formats = Some(parse_formats(&args.excluded_file_types)?);
    }
    scan.ignore_files = scan.ignore_files.map(|paths| {
        paths
            .into_iter()
            .map(|path| resolve_from(current_dir, Some(&path)))
            .collect()
    });
    let embedding = args.embedding.map(|reference| EmbeddingModelSpec {
        reference,
        revision: None,
        cache_dir: args.model_cache.clone(),
        endpoint: args.endpoint.clone(),
        device: args.device.unwrap_or(DeviceArg::Auto).into(),
    });
    Ok(CliPlan::Index {
        mode,
        home,
        operation: IndexOperation::Build(Box::new(IndexOptions {
            root: Some(root),
            rebuild: args.rebuild,
            reset_paths: args.reset_paths,
            scan,
            embedding,
            allow_remote: args.allow_remote,
            api_key: args.api_key,
            endpoint: args.endpoint.clone(),
            device: args.device.map(Into::into),
            model_cache: args.model_cache,
            embedding_concurrency: args.embedding_concurrency,
            ..IndexOptions::default()
        })),
        no_wait: args.no_wait,
        wait_timeout_ms: args.wait_timeout_ms,
        output,
    })
}

fn server_plan(args: ServerArgs) -> Result<ServerPlan, CliError> {
    if args.stdio {
        if args.action.is_some() {
            return Err(CliError::StdioWithServerAction);
        }
        return Ok(ServerPlan::Stdio(ServerStartArgs {
            listen: args.listen,
            home: args.home,
            mcp_toolset: match args.mcp_toolset {
                Some(toolset) => Some(toolset),
                None => std::env::var("ZVEC_GREP_MCP_TOOLSET")
                    .ok()
                    .map(|value| {
                        <McpToolset as ValueEnum>::from_str(&value, false)
                            .map_err(|_| CliError::InvalidToolsetEnvironment)
                    })
                    .transpose()?,
            },
            token_file: args.token_file,
        }));
    }
    let action = args.action.ok_or(CliError::MissingServerAction)?;
    let run = matches!(action, ServerAction::Run(_));
    match action {
        ServerAction::On(mut child) | ServerAction::Run(mut child) => {
            child.home = child.home.or(args.home);
            child.token_file = child.token_file.or(args.token_file);
            if let Some(listen) = args.listen {
                child.listen = Some(listen);
            }
            if let Some(toolset) = args.mcp_toolset {
                child.mcp_toolset = Some(toolset);
            }
            Ok(if run {
                ServerPlan::Run(child)
            } else {
                ServerPlan::On(child)
            })
        }
        ServerAction::Off(mut child) => {
            if args.listen.is_some() || args.mcp_toolset.is_some() {
                return Err(CliError::MissingServerAction);
            }
            child.home = child.home.or(args.home);
            child.token_file = child.token_file.or(args.token_file);
            Ok(ServerPlan::Off(child))
        }
        ServerAction::Status(mut child) => {
            if args.listen.is_some() || args.mcp_toolset.is_some() || args.token_file.is_some() {
                return Err(CliError::MissingServerAction);
            }
            child.home = child.home.or(args.home);
            Ok(ServerPlan::Status(child))
        }
        ServerAction::Jobs(mut child) => {
            if args.listen.is_some() || args.mcp_toolset.is_some() || args.token_file.is_some() {
                return Err(CliError::MissingServerAction);
            }
            child.home = child.home.or(args.home);
            Ok(ServerPlan::Jobs(child))
        }
        ServerAction::Cancel(mut child) => {
            if args.listen.is_some() || args.mcp_toolset.is_some() || args.token_file.is_some() {
                return Err(CliError::MissingServerAction);
            }
            child.home = child.home.or(args.home);
            Ok(ServerPlan::Cancel(child))
        }
    }
}

fn resolve_from(current_dir: &Path, value: Option<&Path>) -> PathBuf {
    let path = value.unwrap_or(current_dir);
    if path.is_absolute() {
        path.to_owned()
    } else {
        current_dir.join(path)
    }
}

fn parse_positive_usize(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| "requires a positive integer".to_owned())
}

fn parse_positive_u64(value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| "requires a positive integer".to_owned())
}

fn parse_environment_variable(value: &str) -> Result<String, String> {
    let mut characters = value.chars();
    let valid_first = characters
        .next()
        .is_some_and(|character| character == '_' || character.is_ascii_alphabetic());
    if valid_first
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
    {
        Ok(value.to_owned())
    } else {
        Err("requires an environment variable name".to_owned())
    }
}

fn parse_non_negative_usize(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .map_err(|_| "requires a non-negative integer".to_owned())
}

/// Parses the TS CLI's integer byte sizes and binary K/M/G/T suffixes.
///
/// # Errors
///
/// Returns an error for malformed or overflowing values.
pub fn parse_byte_size(value: &str) -> Result<u64, String> {
    let normalized = value.trim();
    let split = normalized
        .char_indices()
        .find(|(_, character)| !character.is_ascii_digit())
        .map_or(normalized.len(), |(index, _)| index);
    let (amount, suffix) = normalized.split_at(split);
    let amount = u64::from_str(amount)
        .map_err(|_| "requires bytes or an integer K/M/G/T size".to_owned())?;
    let multiplier = match suffix.to_ascii_uppercase().as_str() {
        "" => 1,
        "K" => 1024,
        "M" => 1024_u64.pow(2),
        "G" => 1024_u64.pow(3),
        "T" => 1024_u64.pow(4),
        _ => return Err("requires bytes or an integer K/M/G/T size".to_owned()),
    };
    amount
        .checked_mul(multiplier)
        .ok_or_else(|| "size is too large".to_owned())
}

/// Parses epoch milliseconds, local `YYYY-MM-DD`, or RFC 3339 timestamps.
///
/// # Errors
///
/// Returns an error when the value is not a supported time representation.
pub fn parse_modified_time(value: &str) -> Result<u64, String> {
    if value.chars().all(|character| character.is_ascii_digit()) {
        return value
            .parse()
            .map_err(|_| "requires epoch milliseconds or a parseable date".to_owned());
    }
    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        let local = date
            .and_hms_opt(0, 0, 0)
            .and_then(|time| Local.from_local_datetime(&time).single())
            .ok_or_else(|| "requires epoch milliseconds or a parseable date".to_owned())?;
        return u64::try_from(local.timestamp_millis())
            .map_err(|_| "requires epoch milliseconds or a parseable date".to_owned());
    }
    let parsed = DateTime::parse_from_rfc3339(value)
        .map_err(|_| "requires epoch milliseconds or a parseable date".to_owned())?;
    u64::try_from(parsed.timestamp_millis())
        .map_err(|_| "requires epoch milliseconds or a parseable date".to_owned())
}

#[cfg(test)]
mod tests;

