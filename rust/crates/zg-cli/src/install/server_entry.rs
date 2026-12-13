//! Server entry construction (extracted from install.rs).

use super::*;

pub(super) fn server_entry(
    options: &AgentOptions,
    shape: ServerShape,
    retained: Map<String, Value>,
) -> Result<Map<String, Value>, InstallError> {
    let mut server = retained;
    if let Some(description) = shape.description {
        server.insert("description".to_owned(), json!(description));
    }
    match options.transport {
        McpInstallTransport::Stdio => {
            if let Some(kind) = shape.stdio_type {
                server.insert("type".to_owned(), json!(kind));
            }
            let command = if shape.current_exe {
                env::current_exe()?.to_string_lossy().into_owned()
            } else {
                "zg".to_owned()
            };
            server.insert("command".to_owned(), json!(command));
            server.insert("args".to_owned(), json!(stdio_args(options.toolset)));
        }
        McpInstallTransport::Http => {
            if let Some(kind) = shape.remote_type {
                server.insert("type".to_owned(), json!(kind));
            }
            server.insert(shape.url_key.to_owned(), json!(resolve_server_url()?));
        }
    }
    if shape.timeout {
        server.insert(
            "timeout".to_owned(),
            json!(options.timeout_seconds.saturating_mul(1000)),
        );
    }
    if shape.all_tools {
        server.insert("tools".to_owned(), json!(["*"]));
    }
    if shape.always_load {
        server.insert("alwaysLoadTools".to_owned(), json!(true));
        server.insert("trust".to_owned(), json!(true));
    }
    if options.transport == McpInstallTransport::Http
        && let (Some(token), Some(template)) = (&options.token_env, shape.token_template)
    {
        server.insert(
            "headers".to_owned(),
            json!({"Authorization": format!("Bearer {}", template.replace("{}", token))}),
        );
    }
    Ok(server)
}


