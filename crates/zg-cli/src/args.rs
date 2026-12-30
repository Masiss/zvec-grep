use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use thiserror::Error;
use zg_engine::api::{
    context::{
        ContextOptions,
        options::{FileCategory, FileFormat, RgGlob, SymbolType},
    },
    index::options::{Device, GlobRule, ScanRulesUpdate},
};

use super::values::{
    parse_byte_size, parse_environment_variable, parse_modified_time, parse_non_negative_usize,
    parse_positive_u64, parse_positive_usize,
};
use zg_engine::api::context::rg_args::ManagedRgArgumentError;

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
    /// Run one bounded, typed retrieval request and emit its structured result.
    #[command(hide = true)]
    Retrieve(RetrieveArgs),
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

#[derive(Debug, Args)]
pub struct RetrieveArgs {
    /// Complete `RetrievalRequest` JSON. The engine applies normal validation and limits.
    #[arg(value_name = "JSON", required = true)]
    pub request_json: String,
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

#[derive(Clone, Copy, Debug, Default)]
pub struct OutputOptions {
    pub debug: bool,
    pub trace: bool,
    pub preview: PreviewMode,
    pub color: ColorMode,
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
    #[error("retrieval request JSON exceeds the 32 KiB CLI envelope")]
    RetrievalRequestTooLarge,
    #[error("invalid retrieval request JSON: {0}")]
    InvalidRetrievalRequest(String),
    #[error("--mcp-token-env requires --mcp-transport http")]
    InstallTokenRequiresHttp,
    #[error(transparent)]
    ManagedRg(#[from] ManagedRgArgumentError),
    #[error(transparent)]
    Config(#[from] zg_engine::EngineError),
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
    pub(crate) fn update(&self) -> ScanRulesUpdate {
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

    pub(crate) fn is_empty(&self) -> bool {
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
    pub(crate) fn apply_context(&self, request: &mut ContextOptions) -> Result<(), CliError> {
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

pub(crate) fn parse_formats(values: &[String]) -> Result<Vec<FileFormat>, CliError> {
    values
        .iter()
        .map(|value| {
            FileFormat::parse(value).ok_or_else(|| CliError::InvalidFileFormat(value.clone()))
        })
        .collect()
}

mod query;
pub(crate) use query::ordered_glob_rules;
use query::*;
pub use query::{
    IndexArgs, QueryArgs, ServerAction, ServerArgs, ServerCancelArgs, ServerJobsArgs,
    ServerStartArgs, ServerStatusArgs, ServerStopArgs, StatusArgs,
};
