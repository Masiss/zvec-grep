use super::{Cli, CliPlan, ClientMode, IndexOperation, ServerPlan};
use crate::{
    args::CliError,
    args::ScanArgs,
    values::{parse_byte_size, parse_modified_time},
};
use std::{ffi::OsString, path::PathBuf};
use zg_engine::api::context::options::{FileFormat, QueryFilter};

fn plan(arguments: &[&str]) -> CliPlan {
    Cli::try_parse_from(arguments.iter().copied())
        .expect("parse")
        .into_plan(std::env::temp_dir())
        .expect("plan")
}

#[test]
fn retrieve_cli_accepts_a_bounded_typed_request() {
    let json = r#"{"root":"/tmp/workspace","action":{"action":"discover","need":{"original":"find the checked witness"}}}"#;
    let cli = Cli::try_parse_from(["zg", "--retrieve-json", json]).expect("retrieve syntax");
    let CliPlan::Retrieve(request) = cli.into_plan(std::env::temp_dir()).expect("retrieve plan")
    else {
        panic!("typed retrieval plan");
    };
    assert_eq!(request.root, PathBuf::from("/tmp/workspace"));

    let oversized = " ".repeat(32 * 1024 + 1);
    let error = Cli::try_parse_from(["zg", "--retrieve-json", &oversized])
        .expect("argument syntax")
        .into_plan(std::env::temp_dir())
        .expect_err("oversized retrieval request is rejected before JSON parsing");
    assert!(matches!(error, CliError::RetrievalRequestTooLarge));
    assert!(matches!(plan(&["zg", "retrieve"]), CliPlan::Query { .. }));
}

#[test]
fn managed_files_plan_uses_all_positionals_as_inputs_and_preserves_filters() {
    for arguments in [
        vec!["zg", "--rg", "--files"],
        vec!["zg", "--files", "--rg"],
        vec!["zg", "--rg", "--files", "--null"],
    ] {
        let CliPlan::Files { request, null } = plan(&arguments) else {
            panic!("file discovery plan")
        };
        assert!(request.paths.is_empty());
        assert_eq!(null, arguments.contains(&"--null"));
    }
    let CliPlan::Files { request, null } = plan(&[
        "zg",
        "--iglob",
        "*.TS",
        "--rg",
        "--files",
        "src",
        "docs",
        "-g",
        "!*.test.ts",
        "-t",
        "ts",
        "--hidden",
        "-0",
        "--max-depth",
        "2",
    ]) else {
        panic!("file discovery plan")
    };
    assert!(null);
    assert_eq!(request.paths, [PathBuf::from("src"), PathBuf::from("docs")]);
    assert_eq!(request.file_types, ["ts"]);
    assert!(request.hidden);
    assert_eq!(request.max_depth, Some(2));
    assert_eq!(request.globs.len(), 2);
    assert_eq!(request.globs[0].pattern, "*.TS");
    assert!(request.globs[0].case_insensitive);
    assert_eq!(request.globs[1].pattern, "!*.test.ts");
    assert!(!request.globs[1].case_insensitive);
}

#[test]
fn managed_files_rejects_search_limits_and_requires_explicit_rg_mode() {
    for arguments in [
        vec!["zg", "--files"],
        vec!["zg", "--rg", "--files", "--limit", "1"],
        vec!["zg", "--rg", "--null", "needle"],
        vec!["zg", "--rg", "--files", "--hybrid", "query"],
        vec!["zg", "--rg", "--files", "--refresh", "wait"],
        vec!["zg", "--rg", "--files", "--json"],
        vec!["zg", "--rg", "--files=true"],
    ] {
        assert!(
            Cli::try_parse_from(arguments.clone())
                .expect("query syntax")
                .into_plan(std::env::temp_dir())
                .is_err(),
            "{arguments:?}"
        );
    }
}

#[test]
fn only_ordinary_single_path_queries_enable_file_lookup() {
    for query in [
        "auth.ts",
        "config.timeout",
        "v1.2",
        "src/auth.ts",
        ".\\src\\auth.ts",
        ".gitignore",
        "src/auth",
    ] {
        let CliPlan::Query { path_lookup, .. } = plan(&["zg", query]) else {
            panic!("query plan");
        };
        assert!(path_lookup, "{query}");
    }
    for args in [
        vec!["zg", "authentication"],
        vec!["zg", "find auth.ts"],
        vec!["zg", "auth.ts", "login"],
        vec!["zg", "https://example.com/auth.ts"],
        vec!["zg", "*.ts"],
        vec!["zg", "auth.ts", "--hybrid", "login"],
        vec!["zg", "--hybrid", "auth.ts"],
        vec!["zg", "--fts", "auth.ts"],
        vec!["zg", "--vector", "auth.ts"],
        vec!["zg", "auth.ts", "--fuse"],
        vec!["zg", "auth.ts", "--prefer-symbol"],
        vec!["zg", "auth.ts", "--trace"],
        vec!["zg", "auth.ts", "--refresh", "wait"],
        vec!["zg", "auth.ts", "--symbol-type", "function"],
        vec!["zg", "--rg", "auth.ts"],
    ] {
        let CliPlan::Query { path_lookup, .. } = plan(&args) else {
            panic!("query plan");
        };
        assert!(!path_lookup, "{args:?}");
    }
}

#[test]
fn search_is_default_and_old_command_words_remain_queries() {
    for word in [
        "needle",
        "query",
        "search",
        "index",
        "status",
        "server",
        "config",
        "auth",
        "install",
        "uninstall",
        "help",
        "version",
        "build-info",
    ] {
        let CliPlan::Query { request, .. } = plan(&["zg", word, "second", "--limit", "3"]) else {
            panic!("{word} must not run an action")
        };
        assert_eq!(request.queries, [format!("{word} second")]);
        assert_eq!(request.limit, Some(3));
    }
}

#[test]
fn long_actions_are_exclusive_and_can_follow_options_or_roots() {
    assert!(matches!(plan(&["zg", "--index"]), CliPlan::Index { .. }));
    assert!(matches!(plan(&["zg", "--status"]), CliPlan::Status { .. }));
    assert!(matches!(
        plan(&["zg", "--install", "--yes"]),
        CliPlan::Install(_)
    ));
    assert!(matches!(
        plan(&["zg", "--uninstall", "--yes"]),
        CliPlan::Uninstall(_)
    ));
    assert!(matches!(
        plan(&["zg", "--auth", "status"]),
        CliPlan::Auth(_)
    ));
    assert!(matches!(
        plan(&[
            "zg",
            "--config",
            "model",
            "set",
            "local/potion-code-16m-v2",
            "--default"
        ]),
        CliPlan::Config(_)
    ));
    assert!(matches!(
        plan(&["zg", "--server", "status"]),
        CliPlan::Server(_)
    ));
    assert!(matches!(
        plan(&["zg", "--mode", "direct", "--index", "repo"]),
        CliPlan::Index { .. }
    ));
    assert!(matches!(
        plan(&["zg", "repo", "--status"]),
        CliPlan::Status { .. }
    ));
    for arguments in [["zg", "--index", "--status"], ["zg", "--index", "--index"]] {
        assert!(Cli::try_parse_from(arguments).is_err());
    }
}

#[test]
fn index_job_controls_require_explicit_daemon_and_are_build_only() {
    let CliPlan::Index {
        mode,
        no_wait,
        wait_timeout_ms,
        ..
    } = plan(&["zg", "--daemon", "--index", "--no-wait"])
    else {
        panic!("no-wait index plan")
    };
    assert_eq!(mode, ClientMode::Server);
    assert!(no_wait);
    assert_eq!(wait_timeout_ms, None);

    let CliPlan::Index {
        wait_timeout_ms, ..
    } = plan(&[
        "zg",
        "--mode",
        "server",
        "--index",
        "--wait-timeout-ms",
        "25",
    ])
    else {
        panic!("timed index plan")
    };
    assert_eq!(wait_timeout_ms, Some(25));
    let invalid_plan = |arguments: &[&str]| {
        Cli::try_parse_from(arguments.iter().copied()).map_or(true, |parsed| {
            parsed.into_plan(std::env::temp_dir()).is_err()
        })
    };
    assert!(invalid_plan(&[
        "zg",
        "--mode",
        "direct",
        "--index",
        "--no-wait"
    ]));
    assert!(invalid_plan(&[
        "zg",
        "--daemon",
        "--index",
        "--drop",
        "--no-wait"
    ]));
    assert!(invalid_plan(&[
        "zg",
        "--daemon",
        "--index",
        "--no-wait",
        "--wait-timeout-ms",
        "1"
    ]));
}

#[test]
fn server_jobs_and_cancel_have_explicit_plans() {
    assert!(matches!(
        plan(&["zg", "--server", "jobs", "--all", "--json"]),
        CliPlan::Server(ServerPlan::Jobs(_))
    ));
    assert!(matches!(
        plan(&[
            "zg",
            "--server",
            "cancel",
            "00000000-0000-0000-0000-000000000001"
        ]),
        CliPlan::Server(ServerPlan::Cancel(_))
    ));
    assert!(Cli::try_parse_from(["zg", "--server", "cancel"]).is_err());
}

#[test]
fn separator_preserves_literal_flags_and_command_words() {
    let CliPlan::Query { request, .. } = plan(&[
        "zg", "--", "query", "--index", "--status", "--help", "--human", "--json", "-v",
    ]) else {
        panic!("literal search")
    };
    assert_eq!(
        request.queries,
        ["query --index --status --help --human --json -v"]
    );
    let CliPlan::Query { request, .. } = plan(&["zg", "--rg", "--", "--index"]) else {
        panic!("literal rg")
    };
    assert!(request.rg);
    assert_eq!(request.query.as_deref(), Some("--index"));
}

#[test]
fn parse_errors_show_the_public_grammar() {
    let error = Cli::try_parse_from(["zg", "--index", "--unknown"])
        .expect_err("unknown option")
        .to_string();
    assert!(error.contains("Usage: zg --index"), "{error}");
    let error = Cli::try_parse_from(["zg", "--mode", "invalid", "needle"])
        .expect_err("invalid mode")
        .to_string();
    assert!(!error.contains("zg query"), "{error}");
}

#[test]
fn removed_no_color_flag_is_rejected_but_literal_search_is_preserved() {
    for arguments in [
        vec!["zg", "--no-color", "needle"],
        vec!["zg", "needle", "--no-color"],
        vec!["zg", "needle", "--no-color=true"],
        vec!["zg", "--rg", "needle", "--no-color"],
        vec!["zg", "--index", "--no-color"],
        vec!["zg", "--status", "--no-color"],
        vec!["zg", "--auth", "status", "--no-color"],
    ] {
        let error = Cli::try_parse_from(arguments.clone()).expect_err("removed color alias");
        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::UnknownArgument,
            "{arguments:?}"
        );
        assert!(error.to_string().contains("--no-color"), "{error}");
    }
    for arguments in [
        vec!["zg", "--", "--no-color"],
        vec!["zg", "--rg", "--", "--no-color"],
        vec!["zg", "--rg", "-e", "--no-color"],
    ] {
        let CliPlan::Query { request, .. } = plan(&arguments) else {
            panic!("literal color alias query");
        };
        if let Some(query) = &request.query {
            assert_eq!(query, "--no-color", "{arguments:?}");
        } else {
            assert_eq!(request.queries, ["--no-color"], "{arguments:?}");
        }
    }
}

#[test]
fn color_modes_apply_to_search_and_management_commands() {
    for (value, expected) in [
        ("auto", super::ColorMode::Auto),
        ("always", super::ColorMode::Always),
        ("never", super::ColorMode::Never),
    ] {
        for mut arguments in [
            vec!["zg", "needle"],
            vec!["zg", "--index"],
            vec!["zg", "--status"],
            vec!["zg", "--auth", "status"],
        ] {
            arguments.extend(["--color", value]);
            let cli = Cli::try_parse_from(arguments.clone()).expect("explicit color mode");
            assert_eq!(cli.output_options().color, expected, "{arguments:?}");
        }
    }
}

#[test]
fn rg_option_values_are_not_management_or_presentation_flags() {
    for option in ["-e", "-Fe", "--regexp"] {
        for pattern in [
            "--index",
            "--status",
            "--server",
            "--help",
            "--human",
            "--compact",
            "--no-color",
        ] {
            let CliPlan::Query {
                request, output, ..
            } = plan(&["zg", "--rg", option, pattern])
            else {
                panic!("regexp values must remain search input")
            };
            assert_eq!(request.queries, [pattern]);
            assert_eq!(output.preview, super::PreviewMode::Short);
        }
    }
}

#[test]
fn rg_separator_pattern_does_not_hide_following_options_or_literal_paths() {
    for option in ["-e", "-Fe", "--regexp"] {
        for literal_path in [false, true] {
            let mut arguments = vec!["zg", "--rg", option, "--", "--limit", "3"];
            if literal_path {
                arguments.extend(["--", "--human"]);
            }
            let CliPlan::Query {
                request, output, ..
            } = plan(&arguments)
            else {
                panic!("separator pattern must remain search input")
            };
            assert_eq!(request.queries, ["--"]);
            assert_eq!(request.limit, Some(3));
            assert_eq!(output.preview, super::PreviewMode::Short);
            assert_eq!(
                request.rg_paths,
                if literal_path {
                    vec![PathBuf::from("--human")]
                } else {
                    vec![]
                }
            );
        }
    }
}

#[test]
fn migration_warnings_do_not_reinterpret_or_drop_search_words() {
    for word in [
        "query",
        "search",
        "index",
        "status",
        "server",
        "config",
        "auth",
        "install",
        "uninstall",
        "help",
        "version",
    ] {
        let arguments = [word.into(), "second".into()];
        let warning = super::compatibility_warning_for_args(&arguments).expect("migration warning");
        assert!(warning.contains(&format!("`{word}` is not a subcommand;")));
        assert!(warning.contains(&format!("search text is \"{word} second\".")));
        if !matches!(word, "query" | "search") {
            assert!(warning.contains(&format!("`zg --{word}`")));
        }
    }
    for word in ["--", "needle", "--rg", "--index", "--help", "--version"] {
        assert!(super::compatibility_warning_for_args(&[word.into(), "query".into()]).is_none());
    }
}

#[test]
fn query_and_search_warnings_show_the_full_search_text_and_optional_hint() {
    for word in ["query", "search"] {
        for suffix in [
            vec![],
            vec![""],
            vec!["--limit", "3"],
            vec!["--rg", "source.txt"],
        ] {
            let arguments = std::iter::once(word)
                .chain(suffix)
                .map(OsString::from)
                .collect::<Vec<_>>();
            assert_eq!(
                super::compatibility_warning_for_args(&arguments).expect("migration warning"),
                format!("Warning: `{word}` is not a subcommand; the search text is \"{word}\".")
            );
        }
        for (suffix, remaining) in [
            (vec!["server"], "server"),
            (vec!["--limit", "3", "server"], "server"),
            (vec!["server", "--color=never", "--limit", "3"], "server"),
            (vec!["", " server ", ""], "server"),
            (vec!["connection", "pool"], "connection pool"),
            (
                vec!["connection pool", "timeout"],
                "connection pool timeout",
            ),
            (
                vec!["as", "--", "--index", "--drop", "--yes"],
                "as --index --drop --yes",
            ),
        ] {
            let arguments = std::iter::once(word)
                .chain(suffix)
                .map(OsString::from)
                .collect::<Vec<_>>();
            assert_eq!(
                super::compatibility_warning_for_args(&arguments).expect("migration warning"),
                format!(
                    "Warning: `{word}` is not a subcommand; the full search text is \"{word} {remaining}\".\n         To search for \"{remaining}\" only, use `zg -- {remaining}`."
                )
            );
        }
    }
}

#[test]
fn suggested_search_commands_preserve_literal_management_flags() {
    for word in ["query", "search"] {
        let arguments = [word, "as", "--", "--index", "--drop", "--yes"].map(OsString::from);
        let warning = super::compatibility_warning_for_args(&arguments).expect("migration warning");
        let command = warning.rsplit('`').nth(1).expect("suggested command");
        let arguments = command.split_whitespace().collect::<Vec<_>>();
        let CliPlan::Query { request, .. } = plan(&arguments) else {
            panic!("the suggested command must search, not run a management action")
        };
        assert_eq!(request.queries, ["as --index --drop --yes"]);
        let arguments = arguments[1..]
            .iter()
            .map(OsString::from)
            .collect::<Vec<_>>();
        assert!(super::compatibility_warning_for_args(&arguments).is_none());
    }
}

#[test]
fn index_warning_explains_how_to_build_the_index() {
    for suffix in [vec![], vec!["--limit", "3"], vec!["--drop", "--yes"]] {
        let arguments = std::iter::once("index")
            .chain(suffix)
            .map(OsString::from)
            .collect::<Vec<_>>();
        assert_eq!(
            super::compatibility_warning_for_args(&arguments).expect("migration warning"),
            "Warning: `index` is not a subcommand; the search text is \"index\".\n         To build the index, use `zg --index`."
        );
    }
}

#[test]
fn management_warnings_show_the_search_text_and_specific_action() {
    for (word, purpose) in [
        ("status", "To show workspace and index status"),
        ("install", "To install agent integrations"),
        ("uninstall", "To remove agent integrations"),
        ("config", "To manage configuration"),
        ("auth", "To manage workspace authorization"),
        ("server", "To manage the server"),
        ("help", "To display help"),
        ("version", "To display the CLI version"),
        ("build-info", "To display build provenance"),
    ] {
        for (suffix, tail) in [
            (vec![], ""),
            (vec!["--limit", "3"], ""),
            (vec!["second", "--limit", "3"], " second"),
            (vec!["--rg", "source.txt"], ""),
        ] {
            let arguments = std::iter::once(word)
                .chain(suffix)
                .map(OsString::from)
                .collect::<Vec<_>>();
            assert_eq!(
                super::compatibility_warning_for_args(&arguments).expect("migration warning"),
                format!(
                    "Warning: `{word}` is not a subcommand; the search text is \"{word}{tail}\".\n         {purpose}, use `zg --{word}`."
                )
            );
        }
    }
}

#[test]
fn action_and_help_flags_do_not_warn_about_search_text() {
    for word in [
        "query",
        "search",
        "index",
        "status",
        "install",
        "uninstall",
        "config",
        "auth",
        "server",
        "help",
        "version",
    ] {
        for flag in ["--help", "--status", "--index"] {
            let arguments = [word.into(), flag.into()];
            assert!(
                super::compatibility_warning_for_args(&arguments).is_none(),
                "{arguments:?}"
            );
        }
    }
}

#[test]
fn preview_defaults_to_short_and_accepts_all_modes() {
    let CliPlan::Query { output, .. } = plan(&["zg", "needle"]) else {
        panic!("query")
    };
    assert_eq!(output.preview, super::PreviewMode::Short);
    for (name, preview) in [
        ("none", super::PreviewMode::None),
        ("short", super::PreviewMode::Short),
        ("full", super::PreviewMode::Full),
        ("detail", super::PreviewMode::Detail),
    ] {
        let CliPlan::Query { output, .. } = plan(&["zg", "needle", "--preview", name]) else {
            panic!("query")
        };
        assert_eq!(output.preview, preview);
    }
    for arguments in [["zg", "needle", "--compact"], ["zg", "--rg", "--compact"]] {
        assert!(matches!(
            Cli::try_parse_from(arguments)
                .expect("parse")
                .into_plan(std::env::temp_dir()),
            Err(CliError::RemovedCompact)
        ));
    }
    for arguments in [
        vec!["zg", "needle", "--human"],
        vec!["zg", "--rg", "--human", "needle"],
    ] {
        assert!(matches!(
            Cli::try_parse_from(arguments)
                .expect("parse")
                .into_plan(std::env::temp_dir()),
            Err(CliError::RemovedHuman)
        ));
    }
}

#[test]
fn help_and_version_require_flags_and_respect_separator() {
    assert!(matches!(plan(&["zg"]), CliPlan::Help(None)));
    assert!(matches!(plan(&["zg", "--help"]), CliPlan::Help(None)));
    for arguments in [
        vec!["zg", "--help", "search"],
        vec!["zg", "--help=search"],
        vec!["zg", "needle", "--help"],
    ] {
        assert!(matches!(plan(&arguments), CliPlan::Help(Some(topic)) if topic == "search"));
    }
    assert!(
        matches!(plan(&["zg", "--index", "--help"]), CliPlan::Help(Some(topic)) if topic == "index")
    );
    for flag in ["--version", "-v"] {
        assert!(matches!(plan(&["zg", flag]), CliPlan::Version));
        assert!(Cli::try_parse_from(["zg", flag, "extra"]).is_err());
    }
    assert!(matches!(plan(&["zg", "--build-info"]), CliPlan::BuildInfo));
    assert!(Cli::try_parse_from(["zg", "--build-info", "extra"]).is_err());
    for arguments in [
        vec!["zg", "--help="],
        vec!["zg", "--help", "search", "extra"],
        vec!["zg", "--help=search", "extra"],
    ] {
        assert!(Cli::try_parse_from(arguments).is_err());
    }
}

#[test]
fn a_single_known_positional_selects_its_help_topic() {
    for topic in [
        "search",
        "index",
        "status",
        "config",
        "auth",
        "server",
        "install",
        "uninstall",
        "help",
        "models",
        "file-types",
        "environment",
        "env",
        "version",
    ] {
        for flag in ["--help", "-h"] {
            for arguments in [
                vec!["zg", topic, flag],
                vec!["zg", "--mode", "direct", topic, flag],
                vec!["zg", topic, "--mode", "server", flag],
                vec!["zg", "--limit", "3", topic, flag],
            ] {
                assert!(
                    matches!(plan(&arguments), CliPlan::Help(Some(actual)) if actual == topic),
                    "{arguments:?}"
                );
            }
        }
    }
}

#[test]
fn other_positional_help_requests_keep_the_search_context() {
    for arguments in [
        vec!["zg", "asdf", "afsd", "asd", "asdf", "--help"],
        vec!["zg", "server", "timeout", "--help"],
        vec!["zg", "server timeout", "--help"],
        vec!["zg", "query", "--help"],
        vec!["zg", "--mode", "server", "--help"],
        vec!["zg", "--mode=server", "--help"],
        vec!["zg", "--rg", "-e", "server", "--help"],
        vec!["zg", "--glob", "server", "--help"],
        vec!["zg", "server", "--help", "--", "timeout"],
        vec!["zg", "server", "timeout", "-h"],
    ] {
        assert!(
            matches!(plan(&arguments), CliPlan::Help(Some(topic)) if topic == "search"),
            "{arguments:?}"
        );
    }
    assert!(
        matches!(plan(&["zg", "models", "--status", "--help"]), CliPlan::Help(Some(topic)) if topic == "status")
    );
}

fn server_option_expected(case: &zg_testkit::ServerOptionCase) -> Option<PathBuf> {
    match case.expected_rust.as_ref().unwrap_or(&case.node_result) {
        zg_testkit::ServerOptionResult::Selected { value } => Some(value.into()),
        zg_testkit::ServerOptionResult::Unset => None,
        zg_testkit::ServerOptionResult::ParseError { message } => {
            panic!("case {} needs a difference entry: {message}", case.id)
        }
    }
}

fn server_option_actual(case: &zg_testkit::ServerOptionCase) -> Result<Option<PathBuf>, String> {
    Cli::try_parse_from(&case.argv)
        .map_err(|error| error.to_string())
        .and_then(|cli| {
            cli.into_plan(std::env::temp_dir())
                .map_err(|error| error.to_string())
        })
        .and_then(|plan| match plan {
            CliPlan::Server(super::ServerPlan::On(args) | super::ServerPlan::Run(args)) => {
                Ok(if case.option == "--home" {
                    args.home
                } else {
                    args.token_file
                })
            }
            CliPlan::Server(super::ServerPlan::Off(args)) => Ok(if case.option == "--home" {
                args.home
            } else {
                args.token_file
            }),
            CliPlan::Server(super::ServerPlan::Status(args)) => Ok(args.home),
            _ => Err("unexpected plan".to_owned()),
        })
}

fn check_server_option_child(
    output: &std::process::Output,
    cases: &[&zg_testkit::ServerOptionCase],
) -> Vec<String> {
    let mut failures = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((_, json)) = line.split_once("SERVER_OPTION_CASE ") else {
            continue;
        };
        let Ok(record) = serde_json::from_str::<serde_json::Value>(json) else {
            failures.push("invalid case record".to_owned());
            continue;
        };
        let Some(id) = record["case"].as_str() else {
            failures.push("missing case ID".to_owned());
            continue;
        };
        let Some(case) = cases.iter().find(|case| case.id == id) else {
            failures.push(format!("unexpected case: {id}"));
            continue;
        };
        if !seen.insert(id.to_owned()) {
            failures.push(format!("duplicate case: {id}"));
        }
        let expected = server_option_expected(case);
        if record["expected"] != serde_json::json!(expected)
            || record["actual"] != serde_json::json!({"Ok": expected})
            || record["passed"] != true
        {
            failures.push(format!("case failed: {id}"));
        }
    }
    for case in cases {
        if !seen.contains(&case.id) {
            failures.push(format!("missing case: {}", case.id));
        }
    }
    if !output.status.success() {
        failures.push(format!("child status: {}", output.status));
    }
    failures
}

fn run_server_option_children(child: &str, fixture: &zg_testkit::ServerOptionCases) {
    let executable = std::env::current_exe().expect("test executable");
    let mut failures = Vec::new();
    for condition in ["both", "home", "absent"] {
        let cases: Vec<_> = fixture
            .cases
            .iter()
            .filter(|case| case.condition == condition)
            .collect();
        assert!(!cases.is_empty(), "empty child condition: {condition}");
        assert!(cases.iter().all(|case| case.env == cases[0].env));
        let output = std::process::Command::new(&executable)
            .args([
                "--exact",
                "tests::server_option_precedence_is_independent_of_environment",
                "--nocapture",
            ])
            .env(child, condition)
            .env_remove("ZVEC_GREP_HOME")
            .env_remove("ZVEC_GREP_SERVER_TOKEN_FILE")
            .envs(&cases[0].env)
            .output();
        match output {
            Ok(output) => {
                print!("{}", String::from_utf8_lossy(&output.stdout));
                eprint!("{}", String::from_utf8_lossy(&output.stderr));
                failures.extend(check_server_option_child(&output, &cases));
            }
            Err(error) => failures.push(format!("{condition}: {error}")),
        }
    }
    assert!(failures.is_empty(), "child failures: {failures:?}");
}

#[test]
fn server_option_precedence_is_independent_of_environment() {
    const CHILD: &str = "ZG_TEST_SERVER_OPTION_PRECEDENCE_CHILD";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../compat/cli/server-option-precedence.json");
    let fixture = zg_testkit::load_server_option_cases(&path).expect("server option fixture");
    assert_eq!(fixture.cases.len(), 56);
    let ids: std::collections::BTreeSet<_> = fixture.cases.iter().map(|case| &case.id).collect();
    assert_eq!(ids.len(), fixture.cases.len());
    let Ok(condition) = std::env::var(CHILD) else {
        run_server_option_children(CHILD, &fixture);
        return;
    };
    assert!(matches!(condition.as_str(), "both" | "home" | "absent"));
    let mut failures = Vec::new();
    for case in fixture
        .cases
        .iter()
        .filter(|case| case.condition == condition)
    {
        let expected = server_option_expected(case);
        let actual = server_option_actual(case);
        let passed = actual.as_ref() == Ok(&expected);
        println!(
            "SERVER_OPTION_CASE {}",
            serde_json::json!({
                "case": case.id, "expected": expected, "actual": actual, "passed": passed,
            })
        );
        if !passed {
            failures.push(&case.id);
        }
    }
    assert!(failures.is_empty(), "case failures: {failures:?}");
}

#[test]
fn server_options_before_the_action_reach_execution() {
    let plan = Cli::try_parse_from([
        "zg",
        "--server",
        "--home",
        "state",
        "--listen",
        "127.0.0.1:8123",
        "--mcp-toolset",
        "full",
        "--mcp-retrieval",
        "--token-file",
        "token",
        "run",
    ])
    .expect("parse")
    .into_plan(std::env::temp_dir())
    .expect("plan");
    let CliPlan::Server(super::ServerPlan::Run(args)) = plan else {
        panic!("server run")
    };
    assert_eq!(args.listen.as_deref(), Some("127.0.0.1:8123"));
    assert_eq!(args.home, Some("state".into()));
    assert_eq!(args.token_file, Some("token".into()));
    assert_eq!(args.mcp_toolset, Some(super::McpToolset::Full));
    assert!(args.mcp_retrieval);
}

#[test]
fn server_retrieval_capability_defaults_off() {
    let plan = Cli::try_parse_from(["zg", "--server", "run"])
        .expect("parse")
        .into_plan(std::env::temp_dir())
        .expect("plan");
    let CliPlan::Server(super::ServerPlan::Run(args)) = plan else {
        panic!("server run")
    };
    assert!(!args.mcp_retrieval);
}

#[test]
fn automatic_direct_fallback_uses_explicit_direct_refresh_semantics() {
    for refresh in [None, Some("background"), Some("wait"), Some("off")] {
        let make = |mode| {
            let mut args = vec!["zg", "--mode", mode, "needle"];
            if let Some(refresh) = refresh {
                args.extend(["--refresh", refresh]);
            }
            let plan = Cli::try_parse_from(args)
                .expect("parse")
                .into_plan(std::env::temp_dir())
                .expect("plan");
            let CliPlan::Query { mut request, .. } = plan else {
                panic!("query")
            };
            super::finalize_refresh(&mut request, false);
            request
        };
        let direct = make("direct");
        let automatic = make("auto");
        assert_eq!(direct.refresh, automatic.refresh);
        assert_eq!(direct.auto_update, automatic.auto_update);
    }
}

#[test]
fn runtime_overrides_survive_planning_and_wire_serialization() {
    let cwd = std::env::temp_dir().join("cli-runtime");
    for command in [None, Some("--index")] {
        let mut args = vec!["zg"];
        args.extend(command);
        args.extend([
            "--api-key",
            "test-key",
            "--device",
            "cpu",
            "--model-cache",
            "cache",
            "--allow-remote",
        ]);
        if command.is_none() {
            args.extend(["--preview=full", "needle"]);
        }
        let plan = Cli::try_parse_from(args)
            .expect("parse")
            .into_plan(cwd.clone())
            .expect("plan");
        let value = match plan {
            CliPlan::Query {
                request, output, ..
            } => {
                assert_eq!(output.preview, super::PreviewMode::Full);
                serde_json::to_value(request).expect("serialize query")
            }
            CliPlan::Index {
                operation: IndexOperation::Build(request),
                ..
            } => {
                assert!(request.embedding.is_none());
                serde_json::to_value(request).expect("serialize index")
            }
            _ => panic!("expected executable request"),
        };
        assert_eq!(value["api_key"], "test-key");
        assert_eq!(value["device"], "cpu");
        assert_eq!(value["allow_remote"], true);
        assert_eq!(value["model_cache"], serde_json::json!(cwd.join("cache")));
    }
}

#[test]
fn refresh_plans_preserve_server_wait_and_background() {
    use zg_engine::api::context::options::RefreshPolicy;
    for (flag, expected) in [
        ("wait", RefreshPolicy::Wait),
        ("background", RefreshPolicy::Background),
        ("off", RefreshPolicy::Off),
    ] {
        let plan = Cli::try_parse_from(["zg", "--mode", "server", "--refresh", flag, "needle"])
            .expect("parse")
            .into_plan(std::env::temp_dir())
            .expect("plan");
        let CliPlan::Query { request, .. } = plan else {
            panic!("query")
        };
        assert_eq!(request.refresh, Some(expected));
    }
}

#[test]
fn indexed_filters_keep_mixed_glob_order_and_parse_engine_formats() {
    let CliPlan::Query { request, .. } = Cli::try_parse_from([
        "zg",
        "needle",
        "--iglob",
        "*.RS",
        "-g",
        "!test.rs",
        "-g",
        " notes/** ",
        "--type",
        "rust",
        "--category",
        "code",
    ])
    .expect("valid test fixture")
    .into_plan(PathBuf::from("/workspace"))
    .expect("valid test fixture") else {
        panic!("query");
    };
    assert_eq!(
        request
            .filter
            .globs
            .iter()
            .map(|rule| (rule.pattern.as_str(), rule.case_insensitive))
            .collect::<Vec<_>>(),
        [("*.RS", true), ("!test.rs", false), (" notes/** ", false)]
    );
    assert_eq!(request.filter.included_formats[0].as_str(), "rust");
    assert_eq!(request.filter.categories[0].as_str(), "code");
    assert!(request.globs.is_empty() && request.file_types.is_empty());
}

#[test]
fn index_rejects_query_category_options() {
    for (option, value) in [("--category", "code"), ("--category-not", "code")] {
        assert!(
            Cli::try_parse_from(["zg", "--index", option, value]).is_err(),
            "index must reject query option {option}"
        );
    }
}

#[test]
fn index_type_filters_use_query_formats_in_direct_and_server_requests() {
    for (mode, expected_mode) in [
        ("direct", super::ClientMode::Direct),
        ("server", super::ClientMode::Server),
    ] {
        let CliPlan::Index {
            mode: actual_mode,
            operation: IndexOperation::Build(request),
            ..
        } = Cli::try_parse_from([
            "zg",
            "--index",
            "--mode",
            mode,
            "-t",
            "rust",
            "--type=typescript",
            "-T",
            "json",
            "--type-not=markdown",
            "-g",
            "src/**",
        ])
        .expect("index type arguments")
        .into_plan(std::env::temp_dir())
        .expect("index plan")
        else {
            panic!("index build");
        };
        assert_eq!(actual_mode, expected_mode);
        assert_eq!(
            request.scan.included_formats,
            Some(vec![FileFormat::Rust, FileFormat::TypeScript])
        );
        assert_eq!(
            request.scan.excluded_formats,
            Some(vec![FileFormat::Json, FileFormat::Markdown])
        );
        assert_eq!(request.scan.globs, Some(vec!["src/**".into()]));
        let wire = serde_json::to_value(&request).expect("serialize index request");
        assert_eq!(
            wire["scan"]["included_formats"],
            serde_json::json!(["rust", "typescript"])
        );
        assert_eq!(
            wire["scan"]["excluded_formats"],
            serde_json::json!(["json", "markdown"])
        );
        let restored: zg_engine::api::index::IndexOptions =
            serde_json::from_value(wire).expect("deserialize index request");
        assert_eq!(restored.scan, request.scan);
    }
}

#[test]
fn index_type_filters_preserve_omission_and_reject_unknown_formats_and_drop() {
    let CliPlan::Index {
        operation: IndexOperation::Build(request),
        ..
    } = Cli::try_parse_from(["zg", "--index"])
        .expect("index arguments")
        .into_plan(std::env::temp_dir())
        .expect("index plan")
    else {
        panic!("index build");
    };
    assert_eq!(request.scan.included_formats, None);
    assert_eq!(request.scan.excluded_formats, None);
    let wire = serde_json::to_value(request).expect("serialize index request");
    assert!(wire["scan"].get("included_formats").is_none());
    assert!(wire["scan"].get("excluded_formats").is_none());

    for option in ["-t", "--type", "-T", "--type-not"] {
        assert!(matches!(
            Cli::try_parse_from(["zg", "--index", option, "not-a-format"])
                .expect("index type syntax")
                .into_plan(std::env::temp_dir()),
            Err(CliError::InvalidFileFormat(_))
        ));
        assert!(matches!(
            Cli::try_parse_from(["zg", "--index", "--drop", option, "rust"])
                .expect("index drop syntax")
                .into_plan(std::env::temp_dir()),
            Err(CliError::DropWithIndexOptions)
        ));
    }
}

#[test]
fn modification_bounds_belong_to_the_selected_query_mode() {
    for rg in [false, true] {
        let mut args = vec![
            "zg",
            "--modified-after",
            "1000",
            "--modified-before",
            "2000",
        ];
        if rg {
            args.push("--rg");
        }
        args.push("needle");
        let CliPlan::Query { request, .. } = Cli::try_parse_from(args)
            .expect("query syntax")
            .into_plan(PathBuf::from("/workspace"))
            .expect("query plan")
        else {
            panic!("query");
        };
        if rg {
            assert_eq!(request.filter, QueryFilter::default());
            assert_eq!(request.rg_options.modified_after_epoch_ms, Some(1000));
            assert_eq!(request.rg_options.modified_before_epoch_ms, Some(2000));
        } else {
            assert_eq!(request.filter.modified_after_epoch_ms, Some(1000));
            assert_eq!(request.filter.modified_before_epoch_ms, Some(2000));
            assert_eq!(request.rg_options.modified_after_epoch_ms, None);
            assert_eq!(request.rg_options.modified_before_epoch_ms, None);
        }
    }
}

#[test]
fn nested_git_is_an_index_only_option_with_explicit_false_and_omission() {
    let cases: &[(&[&str], Option<bool>)] = &[
        (&[], None),
        (&["--nested-git"], Some(true)),
        (&["--nested-git=false"], Some(false)),
    ];
    for (flags, expected) in cases {
        let args = ["zg", "--index"].into_iter().chain(flags.iter().copied());
        let CliPlan::Index {
            operation: IndexOperation::Build(request),
            ..
        } = Cli::try_parse_from(args)
            .expect("index arguments")
            .into_plan(PathBuf::from("/workspace"))
            .expect("index plan")
        else {
            panic!("index");
        };
        assert_eq!(request.scan.nested_git, *expected);
    }
    for args in [
        vec!["zg", "needle", "--nested-git"],
        vec!["zg", "--rg", "needle", "--nested-git=false"],
    ] {
        assert!(matches!(
            Cli::try_parse_from(args)
                .expect("query syntax")
                .into_plan(PathBuf::from("/workspace")),
            Err(CliError::NestedGitRequiresIndex)
        ));
    }
}

#[test]
fn index_scan_flags_distinguish_false_from_omission() {
    for (ignore_args, expected) in [
        (vec![], None),
        (vec!["--no-ignore"], Some(false)),
        (vec!["--no-ignore=false"], Some(true)),
    ] {
        let mut args = vec!["zg", "--index", "--hidden=false", "--follow=false"];
        args.extend(ignore_args);
        let CliPlan::Index {
            operation: IndexOperation::Build(request),
            ..
        } = Cli::try_parse_from(args)
            .expect("valid test fixture")
            .into_plan(PathBuf::from("/workspace"))
            .expect("valid test fixture")
        else {
            panic!("index");
        };
        assert_eq!(request.scan.include_hidden, Some(false));
        assert_eq!(request.scan.follow_symlinks, Some(false));
        assert_eq!(request.scan.use_default_ignores, expected);
        assert_eq!(request.scan.globs, None);
        assert_eq!(request.scan.ignore_files, None);
        assert_eq!(request.scan.max_depth, None);
    }
}

#[test]
fn indexed_query_rejects_scan_options_and_unknown_formats() {
    for options in [["--hidden", "needle"], ["--type", "not-a-format"]] {
        assert!(
            Cli::try_parse_from(["zg", "needle", options[0], options[1]])
                .expect("valid test fixture")
                .into_plan(PathBuf::from("/workspace"))
                .is_err()
        );
    }
}

#[test]
fn config_builds_an_executable_plan() {
    let plan = Cli::try_parse_from([
        "zg",
        "--config",
        "model",
        "set",
        "local/potion-code-16m-v2",
        "--default",
    ])
    .expect("parse")
    .into_plan(std::env::temp_dir());
    assert!(
        plan.is_ok(),
        "config must have an executable handler: {plan:?}"
    );
}

#[test]
fn refresh_policy_preserves_mode_defaults_and_explicit_wait() {
    use zg_engine::api::context::options::RefreshPolicy;
    let current_dir = std::env::current_dir().expect("current directory should resolve");
    for (mode, flag, expected) in [
        ("server", None, RefreshPolicy::Background),
        ("auto", None, RefreshPolicy::Background),
        ("direct", None, RefreshPolicy::Off),
        ("direct", Some("background"), RefreshPolicy::Off),
        ("direct", Some("wait"), RefreshPolicy::Wait),
        ("server", Some("wait"), RefreshPolicy::Wait),
        ("server", Some("off"), RefreshPolicy::Off),
    ] {
        let mut args = vec!["zg", "example", "--mode", mode];
        if let Some(flag) = flag {
            args.extend(["--refresh", flag]);
        }
        let CliPlan::Query { request, .. } = Cli::try_parse_from(args)
            .expect("parse")
            .into_plan(current_dir.clone())
            .expect("plan")
        else {
            panic!("query")
        };
        assert_eq!(request.refresh, Some(expected));
    }
}

#[test]
fn index_accepts_one_model_and_rejects_model_routes() {
    for args in [
        vec!["zg", "--index", "--embedding", "one", "--embedding", "two"],
        vec!["zg", "--index", "--embedding-route", "text=one"],
        vec!["zg", "--config", "model", "set", "one", "--content", "text"],
    ] {
        assert!(Cli::try_parse_from(args).is_err());
    }
    let CliPlan::Index {
        operation: IndexOperation::Build(request),
        ..
    } = Cli::try_parse_from([
        "zg",
        "--index",
        "--embedding",
        "local/potion-code-16m-v2",
        "--device",
        "cpu",
    ])
    .expect("parse one model")
    .into_plan(PathBuf::from("/workspace"))
    .expect("single model plan")
    else {
        panic!("index");
    };
    let model = request.embedding.expect("selected model");
    assert_eq!(model.reference, "local/potion-code-16m-v2");
    assert_eq!(model.device, super::Device::Cpu);
}

#[test]
fn cli_glob_list_replaces_saved_insensitive_rules() {
    let rules = vec![
        super::GlobRule::from("secret/**"),
        super::GlobRule {
            pattern: "*.MD".to_owned(),
            case_insensitive: true,
        },
    ];
    let args = ScanArgs {
        glob_rules: rules.clone(),
        ..Default::default()
    };
    let scan = zg_engine::api::index::options::ScanRulesUpdate {
        globs: Some(vec![super::GlobRule {
            pattern: "!secret/**".to_owned(),
            case_insensitive: true,
        }]),
        ..Default::default()
    }
    .apply(&zg_engine::api::index::options::ScanRules::default())
    .expect("saved scan rules");
    let scan = args.update().apply(&scan).expect("updated scan rules");
    assert_eq!(scan.globs(), rules);
}

#[test]
fn embedding_concurrency_is_forwarded_in_all_index_modes() {
    for mode in ["direct", "server", "auto"] {
        for options in [
            vec!["--index", "--embedding-concurrency", "4"],
            vec!["--embedding-concurrency", "4", "--index"],
            vec!["--index", "--embedding-concurrency=4"],
            vec!["--embedding-concurrency=4", "--index"],
        ] {
            let cli = Cli::try_parse_from(["zg", "--mode", mode].into_iter().chain(options))
                .expect("index override");
            let current_dir = std::env::current_dir().expect("working directory");
            let CliPlan::Index {
                operation: IndexOperation::Build(request),
                ..
            } = cli.into_plan(current_dir).expect("index plan")
            else {
                panic!("index")
            };
            assert_eq!(request.embedding_concurrency, Some(4));
        }
    }
}

#[test]
fn embedding_concurrency_reports_index_scope_before_parsing_its_value() {
    for command in [
        vec![],
        vec!["query"],
        vec!["--query"],
        vec!["--vector", "needle"],
        vec!["--refresh", "wait", "needle"],
        vec!["--rg", "needle"],
        vec!["--status"],
        vec!["--server", "on"],
        vec!["--config", "model", "set"],
        vec!["--auth", "status"],
        vec!["--install"],
        vec!["--uninstall"],
    ] {
        for option in [
            vec!["--embedding-concurrency", "4"],
            vec!["--embedding-concurrency=4"],
            vec!["--embedding-concurrency"],
            vec!["--embedding-concurrency", "invalid"],
        ] {
            let args = [vec!["zg"], command.clone(), option].concat();
            let error = Cli::try_parse_from(args.clone()).expect_err("index-only option");
            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::ArgumentConflict,
                "{args:?}"
            );
            assert!(
                error
                    .to_string()
                    .contains("--embedding-concurrency can only be used with zg --index"),
                "{args:?}: {error}"
            );
        }
    }
}

#[test]
fn embedding_concurrency_rejects_invalid_index_values() {
    for value in ["0", "-1", "1.5", "invalid", "999999999999999999999999999"] {
        for option in [
            vec!["--embedding-concurrency".to_owned(), value.to_owned()],
            vec![format!("--embedding-concurrency={value}")],
        ] {
            assert!(
                Cli::try_parse_from(
                    ["zg".to_owned(), "--index".to_owned()]
                        .into_iter()
                        .chain(option)
                )
                .is_err(),
                "{value}"
            );
        }
    }
    assert!(Cli::try_parse_from(["zg", "--index", "--embedding-concurrency"]).is_err());
}

#[test]
fn old_index_concurrency_spelling_is_an_unknown_option() {
    for command in ["--index", "--status"] {
        for option in [
            "--index-embedding-concurrency",
            "--index-embedding-concurrency=4",
        ] {
            let error = Cli::try_parse_from(["zg", command, option]).expect_err("unknown option");
            assert_eq!(error.kind(), clap::error::ErrorKind::UnknownArgument);
        }
    }
    for command in [vec!["query"], vec!["--rg", "query"]] {
        for option in [
            "--index-embedding-concurrency",
            "--index-embedding-concurrency=4",
        ] {
            let args = [vec!["zg"], command.clone(), vec![option]].concat();
            let error = Cli::try_parse_from(args)
                .expect("query arguments")
                .into_plan(PathBuf::from("/workspace"))
                .expect_err("unknown query option");
            let message = error.to_string();
            assert!(message.contains(option), "{message}");
            assert!(
                message.starts_with("unknown option:")
                    || message.starts_with("unsupported --rg option:"),
                "{message}"
            );
        }
    }
}

#[test]
fn embedding_concurrency_spelling_is_allowed_as_literal_search_text() {
    for option in ["--embedding-concurrency", "--index-embedding-concurrency"] {
        assert!(Cli::try_parse_from(["zg", "--", option]).is_ok());
        assert!(Cli::try_parse_from(["zg", "--rg", "-e", option]).is_ok());
    }
}

#[test]
fn parses_index_options_into_engine_request() {
    let cli = Cli::try_parse_from([
        "zg",
        "--index",
        "repo",
        "--mode",
        "server",
        "--embedding",
        "local/potion-code-16m-v2",
        "--device",
        "CPU",
        "--model-cache",
        "/models",
        "--embedding-concurrency",
        "4",
        "-g",
        "src/**",
        "--max-filesize",
        "2M",
    ])
    .expect("CLI should parse");
    let CliPlan::Index {
        operation: IndexOperation::Build(request),
        ..
    } = cli.into_plan(PathBuf::from("/workspace")).expect("plan")
    else {
        panic!("index build")
    };
    assert_eq!(request.root, Some(PathBuf::from("/workspace/repo")));
    assert_eq!(request.embedding_concurrency, Some(4));
    assert_eq!(
        request.scan.globs.as_ref().expect("valid test fixture")[0].pattern,
        "src/**"
    );
    assert_eq!(
        request.scan.max_file_size_bytes,
        Some(Some(2 * 1024 * 1024))
    );
}

#[test]
fn index_is_addressed_by_root_and_rejects_obsolete_names() {
    let CliPlan::Index {
        operation: IndexOperation::Build(request),
        ..
    } = Cli::try_parse_from(["zg", "--index", "repo"])
        .expect("CLI should parse")
        .into_plan(PathBuf::from("/workspace"))
        .expect("index plan")
    else {
        panic!("index build");
    };
    assert_eq!(request.root, Some(PathBuf::from("/workspace/repo")));
    assert!(Cli::try_parse_from(["zg", "--index", "repo", "--name", "docs"]).is_err());
}

#[test]
fn parses_indexed_query_routes_and_filters() {
    let cli = Cli::try_parse_from([
        "zg",
        "--trace",
        "--limit",
        "7",
        "--hybrid",
        "zero",
        "--fts",
        "one",
        "--vector",
        "two",
        "--symbol-type",
        "class",
        "query text",
    ])
    .expect("CLI should parse");
    let CliPlan::Query {
        request, output, ..
    } = cli
        .into_plan(PathBuf::from("/workspace"))
        .expect("query plan")
    else {
        panic!("query")
    };
    assert_eq!(request.queries, ["query text", "zero"]);
    assert_eq!(request.routes.len(), 2);
    assert_eq!(request.limit, Some(7));
    assert_eq!(output.preview, super::PreviewMode::Short);
    assert!(output.trace);
}

#[test]
fn parses_all_symbol_type_filters() {
    let types = [
        "alias",
        "class",
        "enum",
        "function",
        "interface",
        "module",
        "value",
    ];
    let mut args = vec!["zg", "needle"];
    for symbol_type in types {
        args.extend(["--symbol-type", symbol_type]);
    }
    let CliPlan::Query { request, .. } = Cli::try_parse_from(args)
        .expect("all symbol types should parse")
        .into_plan(PathBuf::from("/workspace"))
        .expect("query plan")
    else {
        panic!("query")
    };
    assert_eq!(
        serde_json::json!(request.filter.symbol_types),
        serde_json::json!(types)
    );
}

#[test]
fn positional_words_form_one_query_in_every_client_mode() {
    for mode in ["direct", "server", "auto"] {
        for (words, expected, warns) in [
            (
                vec!["connection", "pool", "timeout"],
                "connection pool timeout",
                false,
            ),
            (
                vec!["connection pool timeout"],
                "connection pool timeout",
                false,
            ),
            (
                vec!["connection pool", "timeout"],
                "connection pool timeout",
                true,
            ),
            (
                vec!["connection pool", "socket timeout"],
                "connection pool socket timeout",
                true,
            ),
            (
                vec!["connection", "pool timeout"],
                "connection pool timeout",
                true,
            ),
            (
                vec!["", " connection ", " ", "pool", "timeout "],
                "connection pool timeout",
                false,
            ),
            (
                vec![" connection  pool ", " timeout "],
                "connection  pool timeout",
                true,
            ),
            (vec!["连接\t池", "超时"], "连接\t池 超时", true),
            (vec!["连接\u{3000}池", "超时"], "连接\u{3000}池 超时", true),
            (vec!["", "connection pool", " "], "connection pool", false),
        ] {
            let mut arguments = vec!["zg", "--mode", mode];
            arguments.extend(words);
            let cli = Cli::try_parse_from(arguments).expect("query syntax");
            let warning = cli.positional_query_warning();
            assert_eq!(warning.is_some(), warns, "{expected}");
            if let Some(warning) = warning {
                assert!(warning.contains(&format!("{expected:?}")), "{warning}");
                assert!(
                    warning.contains("zg --hybrid \"connection pool\" --hybrid \"socket timeout\""),
                    "{warning}"
                );
            }
            let CliPlan::Query { request, .. } =
                cli.into_plan(std::env::temp_dir()).expect("query plan")
            else {
                panic!("query")
            };
            assert_eq!(request.queries, [expected]);
        }
    }
}

#[test]
fn positional_merge_preserves_explicit_routes_options_and_literal_separator() {
    let CliPlan::Query { request, .. } = plan(&[
        "zg",
        "connection",
        "--hybrid",
        "first query",
        "pool",
        "--limit=3",
        "--hybrid=second query",
        "--fts",
        "exact phrase",
        "--fts=another phrase",
        "--vector",
        "semantic intent",
        "--vector=another intent",
        "--fuse",
        "--",
        "--timeout",
        "literal words",
    ]) else {
        panic!("query")
    };
    assert_eq!(
        request.queries,
        [
            "connection pool --timeout literal words",
            "first query",
            "second query"
        ]
    );
    assert_eq!(request.limit, Some(3));
    assert!(request.fuse);
    assert_eq!(
        request
            .routes
            .iter()
            .map(|route| (route.mode, route.query.as_str()))
            .collect::<Vec<_>>(),
        [
            (super::ContextRouteMode::Fts, "exact phrase"),
            (super::ContextRouteMode::Fts, "another phrase"),
            (super::ContextRouteMode::Vector, "semantic intent"),
            (super::ContextRouteMode::Vector, "another intent"),
        ]
    );
}

#[test]
fn explicit_queries_and_non_query_arguments_do_not_trigger_merge_warning() {
    for arguments in [
        vec![
            "zg",
            "--hybrid",
            "connection pool",
            "--hybrid",
            "socket timeout",
        ],
        vec![
            "zg",
            "--fts",
            "connection pool",
            "--vector",
            "socket timeout",
        ],
        vec!["zg", "connection", "--hybrid", "socket timeout"],
        vec!["zg", "connection", "pool", "--glob", "path with spaces/**"],
        vec!["zg", "--rg", "connection pool", "path with spaces"],
        vec!["zg", "--help", "search"],
        vec!["zg", "--index", "path with spaces"],
    ] {
        let cli = Cli::try_parse_from(arguments).expect("syntax");
        assert!(cli.positional_query_warning().is_none());
    }
    let CliPlan::Query { request, .. } = plan(&[
        "zg",
        "",
        " ",
        "--hybrid",
        "connection pool",
        "--hybrid",
        "socket timeout",
    ]) else {
        panic!("query")
    };
    assert_eq!(request.queries, ["connection pool", "socket timeout"]);
    let error = Cli::try_parse_from(["zg", "--mode", "direct", "", " "])
        .expect("empty query syntax")
        .into_plan(std::env::temp_dir())
        .expect_err("empty query rejected");
    assert!(matches!(error, CliError::MissingQuery));
}

#[test]
fn query_options_can_follow_positionals_like_typescript() {
    let cli = Cli::try_parse_from(["zg", "query text", "--limit", "3", "--fts=exact"])
        .expect("option-anywhere syntax should parse");
    let CliPlan::Query { request, .. } = cli
        .into_plan(PathBuf::from("/workspace"))
        .expect("query plan")
    else {
        panic!("query")
    };
    assert_eq!(request.queries, ["query text"]);
    assert_eq!(request.limit, Some(3));
    assert_eq!(request.routes.len(), 1);

    let removed = Cli::try_parse_from(["zg", "--json", "query"])
        .expect("shape validation follows syntax parsing")
        .into_plan(PathBuf::from("/workspace"));
    assert!(removed.is_err());
}

#[test]
fn parses_managed_rg_short_groups() {
    let cli = Cli::try_parse_from([
        "zg",
        "--rg",
        "-nHFiwSsuvxUL",
        "-einline",
        "-g*.js",
        "-tts",
        "-T",
        "json",
        "-A2",
        "-B",
        "3",
        "-C4",
        "needle",
    ])
    .expect("CLI should collect rg args");
    let CliPlan::Query { request, .. } =
        cli.into_plan(PathBuf::from("/workspace")).expect("rg plan")
    else {
        panic!("query")
    };
    assert!(request.rg);
    assert_eq!(request.queries, ["inline"]);
    assert_eq!(request.rg_options.before_context, 4);
    assert_eq!(request.rg_options.after_context, 4);
    assert!(request.follow);
}

#[test]
fn typescript_size_and_time_forms() {
    assert_eq!(parse_byte_size("0").expect("size"), 0);
    assert_eq!(parse_byte_size("2M").expect("size"), 2 * 1024 * 1024);
    assert_eq!(
        parse_modified_time("1700000000000").expect("epoch"),
        1_700_000_000_000
    );
    assert!(parse_modified_time("2026-13-40").is_err());
}
