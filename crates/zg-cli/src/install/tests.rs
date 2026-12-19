use super::codex::uninstall_codex_from;
use super::grok::{install_grok_into, uninstall_grok_from};
use super::pi::is_windows_shell_path;

#[test]
fn grok_aliases_and_numeric_target_resolve() {
    let agents =
        agents_from_tokens(&["grok-build".to_owned()], &BTreeSet::new()).expect("targets");
    assert_eq!(agents, vec![Agent::Grok]);
    let agents =
        agents_from_tokens(&["9,grok-cli".to_owned()], &BTreeSet::new()).expect("targets");
    assert_eq!(agents, vec![Agent::Grok]);
}

#[test]
fn grok_config_block_varies_by_transport() {
    let resolve = || Ok("http://127.0.0.1:7999/mcp".to_owned());
    let stdio = grok_config_block(
        &AgentOptions {
            force: false,
            transport: McpInstallTransport::Stdio,
            toolset: None,
            timeout_seconds: 600,
            token_env: None,
        },
        resolve,
    )
    .expect("stdio block");
    assert!(stdio.contains("[mcp_servers.zvec_grep]"));
    assert!(stdio.contains("args = [\"--server\", \"--stdio\"]"));
    assert!(stdio.contains("startup_timeout_sec = 120"));
    assert!(!stdio.contains("tool_timeout_sec"));
    let http = grok_config_block(
        &AgentOptions {
            force: false,
            transport: McpInstallTransport::Http,
            toolset: None,
            timeout_seconds: 600,
            token_env: Some("ZVEC_GREP_SERVER_TOKEN".to_owned()),
        },
        resolve,
    )
    .expect("http block");
    assert!(http.starts_with("# ZVEC_GREP_START\n[mcp_servers.zvec_grep]\nurl = \""));
    assert!(
        http.contains("headers = { Authorization = \"Bearer ${ZVEC_GREP_SERVER_TOKEN}\" }")
    );
    assert!(!http.contains("startup_timeout_sec"));
}

#[test]
fn grok_config_block_propagates_url_resolution_errors() {
    let result = grok_config_block(
        &AgentOptions {
            force: false,
            transport: McpInstallTransport::Http,
            toolset: None,
            timeout_seconds: 600,
            token_env: None,
        },
        || Err(InstallError::Message("broken config".to_owned())),
    );
    assert!(result.is_err());
}

#[test]
fn grok_install_failure_leaves_existing_files_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("config.toml");
    let guidance = dir.path().join("rules").join("zvec-grep.md");
    std::fs::create_dir_all(guidance.parent().expect("parent")).expect("rules dir");
    std::fs::write(&config, "user_key = 1\n").expect("write config");
    std::fs::write(&guidance, "user note\n").expect("write guidance");
    let options = AgentOptions {
        force: false,
        transport: McpInstallTransport::Http,
        toolset: None,
        timeout_seconds: 600,
        token_env: None,
    };
    let result = install_grok_into(&config, &guidance, &options, || {
        Err(InstallError::Message("broken config".to_owned()))
    });
    assert!(result.is_err());
    assert_eq!(
        std::fs::read_to_string(&config).expect("config"),
        "user_key = 1\n"
    );
    assert_eq!(
        std::fs::read_to_string(&guidance).expect("guidance"),
        "user note\n"
    );
}

#[test]
fn grok_permission_table_detection_matches_owned_and_user_tables() {
    assert!(has_grok_permission_table("[permission]\nallow = []"));
    assert!(has_grok_permission_table(
        "x = 1\n\n[[permission.rules]]\naction = \"allow\"\n"
    ));
    assert!(has_grok_permission_table("[permission.allow]"));
    assert!(has_grok_permission_table("[\"permission\"]"));
    assert!(has_grok_permission_table("['permission']"));
    assert!(!has_grok_permission_table(
        "[mcp_servers.zvec_grep]\ncommand = \"zg\""
    ));
    assert!(!has_grok_permission_table("[permissions]\nallow = []"));
    // TOML forbids redefining a key as a table: a root-level
    // `permission` definition makes a later [permission] table
    // invalid, so every root-level spelling must match.
    assert!(has_grok_permission_table(
        "permission.allow = [\"Bash(git *)\"]"
    ));
    assert!(has_grok_permission_table(
        "permission = { allow = [\"Bash(git *)\"] }"
    ));
    assert!(has_grok_permission_table("permission = true"));
    assert!(!has_grok_permission_table("permissionx = true"));
    // Quoted root-key spellings name the same TOML key as the bare ones.
    assert!(has_grok_permission_table(
        "'permission' = { allow = [\"Bash(git *)\"] }"
    ));
    assert!(has_grok_permission_table(
        "\"permission\".allow = [\"Bash(git *)\"]"
    ));
    assert!(has_grok_permission_table("'permission' = true"));
    // The closing quote bounds the key: longer quoted names are
    // unrelated keys and must keep matching the bare prefix guard.
    assert!(!has_grok_permission_table("\"permission level\" = 3"));
    assert!(!has_grok_permission_table("'permissionx' = true"));
}

#[test]
fn grok_install_skips_permission_block_for_quoted_root_keys() {
    for existing in [
        "'permission' = { allow = [\"Bash(git *)\"] }\n",
        "\"permission\".allow = [\"Bash(git *)\"]\n",
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("config.toml");
        let guidance = dir.path().join("rules").join("zvec-grep.md");
        std::fs::create_dir_all(guidance.parent().expect("parent")).expect("rules dir");
        std::fs::write(&config, existing).expect("write config");
        let options = AgentOptions {
            force: false,
            transport: McpInstallTransport::Stdio,
            toolset: None,
            timeout_seconds: 600,
            token_env: None,
        };
        let result = install_grok_into(&config, &guidance, &options, || {
            Ok("http://127.0.0.1:7999/mcp".to_owned())
        })
        .expect("install");
        let note = result.config_note.expect("skip note");
        assert!(note.contains("already defines [permission]"));
        let after = std::fs::read_to_string(&config).expect("read config");
        assert!(!after.contains(GROK_PERMISSION_START));
        assert_eq!(after.matches("[permission]").count(), 0);
        assert!(after.contains("[mcp_servers.zvec_grep]"));
    }
}

#[test]
fn grok_uninstall_removes_managed_mcp_table_despite_trailing_fields() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("config.toml");
    let guidance = dir.path().join("rules").join("zvec-grep.md");
    std::fs::create_dir_all(guidance.parent().expect("parent")).expect("rules dir");
    let options = AgentOptions {
        force: false,
        transport: McpInstallTransport::Stdio,
        toolset: None,
        timeout_seconds: 600,
        token_env: None,
    };
    install_grok_into(&config, &guidance, &options, || {
        Ok("http://127.0.0.1:7999/mcp".to_owned())
    })
    .expect("install");
    let text = std::fs::read_to_string(&config).expect("read installed config");
    let edited = text.replacen(
        CONFIG_END,
        &format!("{CONFIG_END}\nenv = {{ FOO = \"bar\" }}"),
        1,
    );
    assert_ne!(edited, text, "config end marker must be present");
    std::fs::write(&config, edited).expect("append user env field");
    let root: toml::Value =
        toml::from_str(&std::fs::read_to_string(&config).expect("read")).expect("valid toml");
    assert_eq!(
        root.get("mcp_servers")
            .and_then(|value| value.get("zvec_grep"))
            .and_then(|value| value.get("env"))
            .and_then(|value| value.get("FOO")),
        Some(&toml::Value::String("bar".to_owned()))
    );
    uninstall_grok_from(&config, &guidance).expect("uninstall");
    let text = std::fs::read_to_string(&config).expect("read after uninstall");
    let root: toml::Value = toml::from_str(&text).expect("valid toml after uninstall");
    assert!(root.get("mcp_servers").is_none());
    assert!(root.get("permission").is_none());
    assert_eq!(
        root.get("env").and_then(|value| value.get("FOO")),
        Some(&toml::Value::String("bar".to_owned()))
    );
    install_grok_into(&config, &guidance, &options, || {
        Ok("http://127.0.0.1:7999/mcp".to_owned())
    })
    .expect("reinstall without --force");
    let text = std::fs::read_to_string(&config).expect("read after reinstall");
    assert!(text.contains(CONFIG_START));
    assert!(text.contains("command = \"zg\""));
    assert!(text.contains("env = { FOO = \"bar\" }"));
}

#[test]
fn codex_uninstall_preserves_user_config_after_orphaned_start() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("config.toml");
    let guidance = dir.path().join("AGENTS.md");
    std::fs::write(
        &config,
        "# ZVEC_GREP_START\n[mcp_servers.other]\ncommand = \"other\"\n\n# ZVEC_GREP_START\n[mcp_servers.zvec_grep]\ncommand = \"zg\"\n# ZVEC_GREP_END\n",
    )
    .expect("write config");
    std::fs::write(
        &guidance,
        "prefix\n\n<!-- ZVEC_GREP_START -->\nguidance\n<!-- ZVEC_GREP_END -->\n",
    )
    .expect("write guidance");
    uninstall_codex_from(&config, &guidance).expect("uninstall");
    let text = std::fs::read_to_string(&config).expect("read");
    let root: toml::Value = toml::from_str(&text).expect("valid toml after uninstall");
    assert_eq!(
        root.get("mcp_servers")
            .and_then(|value| value.get("other"))
            .and_then(|value| value.get("command")),
        Some(&toml::Value::String("other".to_owned()))
    );
    assert!(
        root.get("mcp_servers")
            .and_then(|value| value.get("zvec_grep"))
            .is_none()
    );
    assert!(!text.contains("ZVEC_GREP"));
    assert!(
        !std::fs::read_to_string(&guidance)
            .expect("read guidance")
            .contains("ZVEC_GREP")
    );
}

#[test]
fn remove_marked_toml_block_drops_header_without_trailing_fields() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "# ZVEC_GREP_PERMISSION_START\n[permission]\nallow = [\"MCPTool(zvec_grep__*)\"]\n# ZVEC_GREP_PERMISSION_END\n\n# only comments follow\n",
    )
    .expect("write config");
    remove_marked_toml_block(&path, GROK_PERMISSION_START, GROK_PERMISSION_END)
        .expect("remove");
    let text = std::fs::read_to_string(&path).expect("read");
    let root: toml::Value = toml::from_str(&text).expect("valid toml after removal");
    assert!(root.get("permission").is_none());
    assert!(text.contains("# only comments follow"));
}

#[test]
fn remove_marked_toml_block_skips_orphaned_start_before_managed_block() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "# ZVEC_GREP_PERMISSION_START\n[other]\nkey = 1\n\n# ZVEC_GREP_PERMISSION_START\n[permission]\nallow = [\"MCPTool(zvec_grep__*)\"]\n# ZVEC_GREP_PERMISSION_END\ndeny = [\"Bash(rm *)\"]\n",
    )
    .expect("write config");
    remove_marked_toml_block(&path, GROK_PERMISSION_START, GROK_PERMISSION_END)
        .expect("remove");
    let text = std::fs::read_to_string(&path).expect("read");
    let root: toml::Value = toml::from_str(&text).expect("valid toml after removal");
    assert_eq!(
        root.get("other").and_then(|value| value.get("key")),
        Some(&toml::Value::Integer(1))
    );
    let permission = root.get("permission").expect("permission table retained");
    assert_eq!(
        permission.get("deny"),
        Some(&toml::Value::Array(vec![toml::Value::String(
            "Bash(rm *)".to_owned()
        )]))
    );
    assert!(permission.get("allow").is_none());
    assert!(!text.contains("ZVEC_GREP_PERMISSION"));
}

#[test]
fn remove_marked_toml_block_ignores_orphaned_end_before_managed_block() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "# ZVEC_GREP_PERMISSION_END\n[other]\nkey = 1\n\n# ZVEC_GREP_PERMISSION_START\n[permission]\nallow = [\"MCPTool(zvec_grep__*)\"]\n# ZVEC_GREP_PERMISSION_END\ndeny = [\"Bash(rm *)\"]\n",
    )
    .expect("write config");
    remove_marked_toml_block(&path, GROK_PERMISSION_START, GROK_PERMISSION_END)
        .expect("remove");
    let text = std::fs::read_to_string(&path).expect("read");
    let root: toml::Value = toml::from_str(&text).expect("valid toml after removal");
    assert_eq!(
        root.get("other").and_then(|value| value.get("key")),
        Some(&toml::Value::Integer(1))
    );
    let permission = root.get("permission").expect("permission table retained");
    assert_eq!(
        permission.get("deny"),
        Some(&toml::Value::Array(vec![toml::Value::String(
            "Bash(rm *)".to_owned()
        )]))
    );
    assert!(permission.get("allow").is_none());
    assert!(!text.contains("ZVEC_GREP_PERMISSION"));
}

#[test]
fn grok_uninstall_keeps_user_permission_fields_defined_after_markers() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("config.toml");
    let guidance = dir.path().join("rules").join("zvec-grep.md");
    std::fs::create_dir_all(guidance.parent().expect("parent")).expect("rules dir");
    let options = AgentOptions {
        force: false,
        transport: McpInstallTransport::Stdio,
        toolset: None,
        timeout_seconds: 600,
        token_env: None,
    };
    install_grok_into(&config, &guidance, &options, || {
        Ok("http://127.0.0.1:7999/mcp".to_owned())
    })
    .expect("install");
    let text = std::fs::read_to_string(&config).expect("read installed config");
    let edited = text.replacen(
        GROK_PERMISSION_END,
        &format!("{GROK_PERMISSION_END}\ndeny = [\"Bash(rm *)\"]"),
        1,
    );
    assert_ne!(edited, text, "permission end marker must be present");
    std::fs::write(&config, edited).expect("append user deny rule");
    uninstall_grok_from(&config, &guidance).expect("uninstall");
    let root: toml::Value = toml::from_str(&std::fs::read_to_string(&config).expect("read"))
        .expect("valid toml after uninstall");
    let permission = root.get("permission").expect("permission table retained");
    assert_eq!(
        permission.get("deny"),
        Some(&toml::Value::Array(vec![toml::Value::String(
            "Bash(rm *)".to_owned()
        )]))
    );
    assert!(permission.get("allow").is_none());
    assert!(root.get("mcp_servers").is_none());
}

#[test]
fn grok_guidance_includes_host_notes_preamble() {
    let block = guidance_block("zvec_grep_search", "zvec_grep_rg", false, grok_host_notes());
    assert!(block.contains("### Grok Build host notes"));
    assert!(block.contains("zvec_grep__zvec_grep_search"));
    assert!(block.contains("zg --auth grant"));
    assert!(block.contains("Choose the evidence source before the retrieval mode."));
    let plain = guidance_block("zvec_grep_search", "zvec_grep_rg", false, "");
    assert!(!plain.contains("Grok Build host notes"));
    assert!(
        plain.starts_with(
            "<!-- ZVEC_GREP_START -->\n## zvec-grep\n\nChoose the evidence source"
        )
    );
}

#[test]
fn trailing_commas_are_enabled_for_opencode_and_vscode() {
    let path = std::path::Path::new("settings.json");
    let source = "{\"mcpServers\": {},}";
    assert!(super::parse_jsonc_object(path, source, "Qwen Code").is_err());
    assert!(super::parse_jsonc_object(path, source, "Qoder").is_err());
    assert!(super::parse_jsonc_object_options(path, source, "OpenCode", true).is_ok());
    assert!(super::parse_jsonc_object_options(path, source, "VS Code", true).is_ok());
}

use super::*;

#[test]
fn install_result_is_compact_on_terminal_and_preserves_plain_fields() {
    let path = Path::new("/config/agent.json");
    let mut terminal = Vec::new();
    write_installed(
        &mut terminal,
        "Agent",
        Some(path),
        Some("note\x1b[2J\nfake"),
        true,
        ColorMode::Never,
    )
    .expect("terminal result");
    let terminal = String::from_utf8(terminal).expect("UTF-8 result");
    let marker = if crate::theme::unicode_supported() {
        "✓"
    } else {
        "+"
    };
    assert!(terminal.starts_with(&format!("{marker} Agent configured\n  ")));
    assert!(!terminal.contains('\x1b'));
    assert!(!terminal.contains("\nfake"));
    assert!(!terminal.contains("MCP"));
    let mut plain = Vec::new();
    write_installed(
        &mut plain,
        "Agent",
        Some(path),
        None,
        false,
        ColorMode::Always,
    )
    .expect("plain result");
    let plain = String::from_utf8(plain).expect("UTF-8 result");
    assert!(plain.starts_with("  ✓ Agent\n"));
    assert!(!plain.contains('\x1b'));
    assert!(plain.contains("MCP       configured"));
    assert!(plain.contains(&format!("Config    {}", path.display())));
}

#[test]
fn target_aliases_match_typescript_order() {
    let agents = agents_from_tokens(&["cc,5,2".to_owned()], &BTreeSet::new()).expect("targets");
    assert_eq!(agents, vec![Agent::Claude, Agent::Codex, Agent::Qwen]);
    assert!(agents_from_tokens(&["qoder-ide".to_owned()], &BTreeSet::new()).is_err());
    assert_eq!(
        agents_from_tokens(&["copilot-cli,vs-code".to_owned()], &BTreeSet::new())
            .expect("targets"),
        vec![Agent::Copilot, Agent::VsCode]
    );
}

#[test]
fn pi_targets_preserve_existing_numbers_and_participate_in_selection() {
    let detected = BTreeSet::from([Agent::Pi]);
    assert_eq!(
        agents_from_tokens(&["PI,10,9,1".to_owned()], &detected).expect("targets"),
        vec![Agent::Claude, Agent::Grok, Agent::Pi]
    );
    assert_eq!(
        agents_from_tokens(&["auto".to_owned()], &detected).expect("auto"),
        vec![Agent::Pi]
    );
    assert_eq!(
        agents_from_tokens(&["all".to_owned()], &detected).expect("all"),
        Agent::ALL
    );
}

#[test]
fn windows_shell_paths_are_distinguished_from_native_paths() {
    for value in ["/c", "/C/project", "/mnt/c/project", "/cygdrive/d/project"] {
        assert!(is_windows_shell_path(value), "{value}");
    }
    for value in [
        "C:\\project",
        "agent directory",
        "/config/agent",
        "/mnt/cache",
    ] {
        assert!(!is_windows_shell_path(value), "{value}");
    }
}

#[test]
fn windows_qoder_candidates_include_program_files_installations() {
    let home = Path::new("home");
    let local_app_data = PathBuf::from("local-app-data");
    let program_files = PathBuf::from("program-files");
    assert_eq!(
        qoder_ide_windows_candidates(
            home,
            Some(local_app_data.clone()),
            Some(program_files.clone())
        ),
        vec![
            local_app_data.join("Programs/Qoder IDE/Qoder IDE.exe"),
            local_app_data.join("Programs/Qoder/Qoder.exe"),
            program_files.join("Qoder IDE/Qoder IDE.exe"),
            program_files.join("Qoder/Qoder.exe"),
        ]
    );
    assert_eq!(
        qoder_ide_windows_candidates(home, None, None),
        vec![
            home.join("AppData/Local/Programs/Qoder IDE/Qoder IDE.exe"),
            home.join("AppData/Local/Programs/Qoder/Qoder.exe"),
        ]
    );
}

#[test]
fn managed_stdio_shapes_are_recognized() {
    assert_eq!(stdio_args(None), ["--server", "--stdio"]);
    assert_eq!(
        stdio_args(Some(McpToolset::Full)),
        ["--server", "--stdio", "--mcp-toolset", "full"]
    );
    for toolset in [None, Some(McpToolset::Agent), Some(McpToolset::Full)] {
        assert!(is_managed_json_server(
            &json!({"command":"zg","args":stdio_args(toolset)})
        ));
        assert!(is_managed_json_server(
            &json!({"type":"local","command":stdio_command(toolset)})
        ));
        assert!(is_managed_qwen(
            &json!({"command":"zg","args":stdio_args(toolset)})
        ));
        assert!(is_managed_qoder_ide(&json!({
            "command": "/path/to/zg",
            "args": stdio_args(toolset),
            "description": QODER_DESCRIPTION
        })));
    }
    // Previously generated configurations must still be upgradeable/removable.
    assert!(is_managed_json_server(
        &json!({"command":"zg","args":["server","--stdio"]})
    ));
    assert!(is_managed_json_server(
        &json!({"type":"local","command":["zg","server","--stdio"]})
    ));
    assert!(!is_managed_json_server(
        &json!({"command":"other","args":["server","--stdio"]})
    ));
    assert!(is_managed_qoder_ide(&json!({
        "command": "/usr/bin/node",
        "args": ["/package/dist/cli/index.js", "server", "--stdio"],
        "description": "Managed by zg install"
    })));
}
