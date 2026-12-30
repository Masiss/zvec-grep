use std::ffi::{OsStr, OsString};

use super::args::{Cli, CommandLine};
use super::plan::{resolve_query_mode, validate_query};
use super::render::help_text;
use zg_engine::api::context::rg_args as managed_rg;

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
        "--retrieve-json" => Some("retrieve"),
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

pub(crate) fn management_option_with_value(text: &str) -> bool {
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
            | "--retrieve-json"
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
pub(crate) fn normalize_command(
    mut arguments: Vec<OsString>,
) -> Result<Vec<OsString>, clap::Error> {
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

pub(crate) fn normalize_query_argument_order(arguments: Vec<OsString>) -> (Vec<OsString>, usize) {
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

pub(crate) fn query_option_with_value(value: &str) -> bool {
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
