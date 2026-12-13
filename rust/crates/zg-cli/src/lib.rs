//! Command-line parsing, validation, request construction, and terminal rendering.

mod args;
mod authorization;
mod diagnostics;
mod highlight;
mod install;
mod jobs;
mod jsonc;
mod managed_rg;
mod management;
mod messages;
mod normalize;
mod path_lookup;
mod paths;
mod plan;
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
mod values;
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

pub use args::{
    AuthAction, AuthArgs, Cli, ClientMode, ColorMode, CommandLine, ConfigAction, ConfigArgs,
    DeviceArg, HelpArgs, IndexArgs, InstallArgs, McpInstallTransport, McpToolset, ModelAction,
    ObservabilityArgs, PreviewMode, ProviderAction, QueryArgs, QueryFileArgs, RefreshMode,
    ScanArgs, ServerAction, ServerArgs, ServerCancelArgs, ServerJobsArgs, ServerStartArgs,
    ServerStatusArgs, ServerStopArgs, StatusArgs, SymbolTypeArg, UninstallArgs,
};
pub use normalize::compatibility_warning_for_args;
pub(crate) use normalize::{management_option_with_value, query_option_with_value};
pub use plan::{CliError, CliPlan, IndexOperation, OutputOptions, ServerPlan};
pub use values::{parse_byte_size, parse_modified_time};
#[cfg(test)]
pub(crate) use zg_engine::api::{
    context::options::{ContextRouteMode, FileFormat, QueryFilter},
    index::options::{Device, GlobRule},
};

use std::{ffi::OsString, path::PathBuf};

use clap::{CommandFactory, FromArgMatches};
use zg_engine::api::info::InfoOptions;

use args::ordered_glob_rules;
use normalize::{normalize_command, normalize_query_argument_order};
use plan::{index_plan, query_plan, resolve_client_mode, resolve_from, server_plan};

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

#[cfg(test)]
mod tests;
