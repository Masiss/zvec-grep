use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use zg_engine::api::{
    context::{
        ContextOptions,
        options::{FileCategory, FileFormat, RgGlob, SymbolType},
    },
    index::options::{Device, GlobRule, ScanRulesUpdate},
};

use super::plan::{CliError, OutputOptions};
use super::values::{
    parse_byte_size, parse_environment_variable, parse_modified_time, parse_non_negative_usize,
    parse_positive_u64, parse_positive_usize,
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

fn parse_categories(values: &[String]) -> Result<Vec<FileCategory>, CliError> {
    values
        .iter()
        .map(|value| {
            FileCategory::parse(value).ok_or_else(|| CliError::InvalidFileCategory(value.clone()))
        })
        .collect()
}

pub(super) fn ordered_glob_rules(matches: &clap::ArgMatches) -> Vec<GlobRule> {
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
