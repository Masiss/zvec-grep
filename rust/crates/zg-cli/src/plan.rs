use std::path::{Path, PathBuf};

use clap::ValueEnum;
use thiserror::Error;
use zg_engine::api::{
    context::{
        ContextOptions,
        options::{ContextRoute, ContextRouteMode, QueryFilter},
    },
    files::FilesOptions,
    index::{IndexOptions, options::EmbeddingModelSpec},
    info::InfoOptions,
};

use super::args::{
    AuthArgs, ClientMode, ColorMode, ConfigArgs, DeviceArg, IndexArgs, InstallArgs, McpToolset,
    ObservabilityArgs, PreviewMode, QueryArgs, RefreshMode, ServerAction, ServerArgs,
    ServerCancelArgs, ServerJobsArgs, ServerStartArgs, ServerStatusArgs, ServerStopArgs,
    UninstallArgs, parse_formats,
};
use super::managed_rg::{self, ManagedRgArgumentError};
use super::refresh;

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

pub(crate) fn resolve_client_mode(explicit: Option<ClientMode>) -> Result<ClientMode, CliError> {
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

pub(crate) fn resolve_query_mode(args: &QueryArgs) -> Result<ClientMode, CliError> {
    if args.rg {
        Ok(ClientMode::Direct)
    } else {
        resolve_client_mode(args.mode)
    }
}

pub(crate) fn validate_query(args: &QueryArgs, mode: ClientMode) -> Result<(), CliError> {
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

pub(crate) fn query_plan(mut args: QueryArgs, current_dir: PathBuf) -> Result<CliPlan, CliError> {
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

pub(crate) fn index_plan(mut args: IndexArgs, current_dir: &Path) -> Result<CliPlan, CliError> {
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

pub(crate) fn server_plan(args: ServerArgs) -> Result<ServerPlan, CliError> {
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

pub(crate) fn resolve_from(current_dir: &Path, value: Option<&Path>) -> PathBuf {
    let path = value.unwrap_or(current_dir);
    if path.is_absolute() {
        path.to_owned()
    } else {
        current_dir.join(path)
    }
}
