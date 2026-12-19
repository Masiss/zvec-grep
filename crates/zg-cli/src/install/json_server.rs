use std::path::Path;

use serde_json::{Map, Value, json};

use super::{
    InstallError, QODER_DESCRIPTION, atomic_write, parse_json_object, read_if_exists,
    read_json_object, resolve_server_url, write_json_object,
};

pub(super) fn install_strict_json_server(
    path: &Path,
    container_key: &str,
    server: Value,
    force: bool,
    label: &str,
) -> Result<(), InstallError> {
    let mut root = read_json_object(path)?;
    let container = object_field_mut(&mut root, container_key, false, path)?;
    reject_unmanaged(container.get("zvec_grep"), force, path, label)?;
    container.insert("zvec_grep".to_owned(), server);
    write_json_object(path, &root)
}

pub(super) fn preflight_strict_json_server(
    path: &Path,
    container_key: &str,
    force: bool,
    label: &str,
) -> Result<(), InstallError> {
    let root = read_json_object(path)?;
    if root
        .get(container_key)
        .is_some_and(|value| !value.is_object())
    {
        return Err(InstallError::Message(format!(
            "Expected {container_key} in {} to be a JSON object",
            path.display()
        )));
    }
    reject_unmanaged(
        root.get(container_key)
            .and_then(Value::as_object)
            .and_then(|servers| servers.get("zvec_grep")),
        force,
        path,
        label,
    )
}

pub(super) fn remove_strict_json_server(
    path: &Path,
    container_key: &str,
) -> Result<(), InstallError> {
    let source = read_if_exists(path)?;
    if source.trim().is_empty() {
        return Ok(());
    }
    let mut root = parse_json_object(path, &source)?;
    let Some(container) = root.get_mut(container_key).and_then(Value::as_object_mut) else {
        return Ok(());
    };
    if !container
        .get("zvec_grep")
        .is_some_and(is_managed_json_server)
    {
        return Ok(());
    }
    container.shift_remove("zvec_grep");
    if container.is_empty() {
        root.shift_remove(container_key);
    }
    write_json_object(path, &root)
}

pub(super) fn reject_unmanaged(
    current: Option<&Value>,
    force: bool,
    path: &Path,
    label: &str,
) -> Result<(), InstallError> {
    if current.is_some_and(|value| !is_managed_json_server(value)) && !force {
        return Err(InstallError::Message(format!(
            "Existing unmanaged zvec_grep MCP server found in {}. Re-run with --force to replace it for {label}.",
            path.display()
        )));
    }
    Ok(())
}

pub(super) fn object_field_mut<'a>(
    root: &'a mut Map<String, Value>,
    key: &str,
    replace_invalid: bool,
    path: &Path,
) -> Result<&'a mut Map<String, Value>, InstallError> {
    if root.get(key).is_some_and(|value| !value.is_object()) {
        if !replace_invalid {
            return Err(InstallError::Message(format!(
                "Expected {key} in {} to be a JSON object",
                path.display()
            )));
        }
        root.shift_remove(key);
    }
    root.entry(key.to_owned())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            InstallError::Message(format!(
                "Expected {key} in {} to be a JSON object",
                path.display()
            ))
        })
}

pub(super) fn is_managed_json_server(value: &Value) -> bool {
    let Some(server) = value.as_object() else {
        return false;
    };
    if server
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(|url| resolve_server_url().is_ok_and(|managed| url == managed))
    {
        return true;
    }
    if server.get("command").and_then(Value::as_str) == Some("zg")
        && server.get("args").is_some_and(is_stdio_args)
    {
        return true;
    }
    server.get("type").and_then(Value::as_str) == Some("local")
        && server
            .get("command")
            .and_then(Value::as_array)
            .is_some_and(|command| {
                (command.len() == 3 || command.len() == 5)
                    && command.first().and_then(Value::as_str) == Some("zg")
                    && is_stdio_args(&Value::Array(command[1..].to_vec()))
            })
}

pub(super) fn is_managed_qwen(value: &Value) -> bool {
    let Some(server) = value.as_object() else {
        return false;
    };
    server
        .get("httpUrl")
        .and_then(Value::as_str)
        .is_some_and(|url| resolve_server_url().is_ok_and(|managed| url == managed))
        || (server.get("command").and_then(Value::as_str) == Some("zg")
            && server.get("args").is_some_and(is_stdio_args))
}

pub(super) fn is_managed_qoder_ide(value: &Value) -> bool {
    let Some(server) = value.as_object() else {
        return false;
    };
    server.get("description").and_then(Value::as_str) == Some(QODER_DESCRIPTION)
        && ((server.get("command").and_then(Value::as_str).is_some()
            && server.get("args").is_some_and(is_qoder_ide_stdio_args))
            || (server.get("type").and_then(Value::as_str) == Some("sse")
                && server.get("url").and_then(Value::as_str).is_some()))
}

pub(super) fn is_qoder_ide_stdio_args(value: &Value) -> bool {
    if is_stdio_args(value) {
        return true;
    }
    let Some(args) = value.as_array() else {
        return false;
    };
    (args.len() == 3 || args.len() == 5)
        && args.first().and_then(Value::as_str).is_some()
        && matches!(
            args.get(1).and_then(Value::as_str),
            Some("--server" | "server")
        )
        && args.get(2).and_then(Value::as_str) == Some("--stdio")
        && (args.len() == 3
            || (args.get(3).and_then(Value::as_str) == Some("--mcp-toolset")
                && matches!(args.get(4).and_then(Value::as_str), Some("agent" | "full"))))
}

pub(super) fn is_stdio_args(value: &Value) -> bool {
    let Some(args) = value.as_array() else {
        return false;
    };
    (args.len() == 2 || args.len() == 4)
        && matches!(
            args.first().and_then(Value::as_str),
            Some("--server" | "server")
        )
        && args.get(1).and_then(Value::as_str) == Some("--stdio")
        && (args.len() == 2
            || (args.get(2).and_then(Value::as_str) == Some("--mcp-toolset")
                && matches!(args.get(3).and_then(Value::as_str), Some("agent" | "full"))))
}

pub(super) fn update_jsonc_server(
    path: &Path,
    server: &Value,
    force: bool,
    label: &str,
    managed: fn(&Value) -> bool,
) -> Result<(), InstallError> {
    update_jsonc_container(path, server, force, label, managed, "mcpServers", false)
}

pub(super) fn update_jsonc_container(
    path: &Path,
    server: &Value,
    force: bool,
    label: &str,
    managed: fn(&Value) -> bool,
    container: &str,
    allow_trailing_comma: bool,
) -> Result<(), InstallError> {
    let existing = read_if_exists(path)?;
    let source = if existing.trim().is_empty() {
        "{}\n".to_owned()
    } else {
        existing
    };
    let root = parse_jsonc_object_options(path, &source, label, allow_trailing_comma)?;
    if root.get(container).is_some_and(|value| !value.is_object()) {
        return Err(InstallError::Message(format!(
            "Invalid {container} configuration in {}.",
            path.display()
        )));
    }
    let current = root
        .get(container)
        .and_then(Value::as_object)
        .and_then(|servers| servers.get("zvec_grep"));
    if current.is_some_and(|value| !managed(value)) && !force {
        return Err(InstallError::Message(format!(
            "Existing unmanaged zvec_grep MCP server found in {}. Re-run with --force to replace it for {label}.",
            path.display()
        )));
    }
    if current == Some(server) {
        return Ok(());
    }
    let next = jsonc_set_path(&source, &[container, "zvec_grep"], server)?;
    parse_jsonc_object_options(path, &next, label, allow_trailing_comma)?;
    atomic_write(path, &ensure_newline(next))
}

pub(super) fn remove_jsonc_server(
    path: &Path,
    label: &str,
    managed: fn(&Value) -> bool,
) -> Result<(), InstallError> {
    remove_jsonc_container(path, label, managed, "mcpServers", false)
}

pub(super) fn remove_jsonc_container(
    path: &Path,
    label: &str,
    managed: fn(&Value) -> bool,
    container: &str,
    allow_trailing_comma: bool,
) -> Result<(), InstallError> {
    let source = read_if_exists(path)?;
    if source.trim().is_empty() {
        return Ok(());
    }
    let root = parse_jsonc_object_options(path, &source, label, allow_trailing_comma)?;
    if root.get(container).is_some_and(|value| !value.is_object()) {
        return Err(InstallError::Message(format!(
            "Invalid {container} configuration in {}.",
            path.display()
        )));
    }
    let Some(servers) = root.get(container).and_then(Value::as_object) else {
        return Ok(());
    };
    if !servers.get("zvec_grep").is_some_and(managed) {
        return Ok(());
    }
    let path_to_remove: &[&str] = if servers.len() == 1 && !has_jsonc_comments(&source) {
        &[container]
    } else {
        &[container, "zvec_grep"]
    };
    let next = jsonc_remove_path(&source, path_to_remove)?;
    if next != source {
        parse_jsonc_object_options(path, &next, label, allow_trailing_comma)?;
        atomic_write(path, &ensure_newline(next))?;
    }
    Ok(())
}

pub(super) fn preflight_jsonc_server(
    path: &Path,
    force: bool,
    label: &str,
    managed: fn(&Value) -> bool,
) -> Result<(), InstallError> {
    preflight_jsonc_container(path, force, label, managed, "mcpServers", false)
}

pub(super) fn preflight_jsonc_container(
    path: &Path,
    force: bool,
    label: &str,
    managed: fn(&Value) -> bool,
    container: &str,
    allow_trailing_comma: bool,
) -> Result<(), InstallError> {
    let source = read_if_exists(path)?;
    let root = parse_jsonc_object_options(
        path,
        if source.trim().is_empty() {
            "{}\n"
        } else {
            &source
        },
        label,
        allow_trailing_comma,
    )?;
    if root.get(container).is_some_and(|value| !value.is_object()) {
        return Err(InstallError::Message(format!(
            "Invalid {container} configuration in {}.",
            path.display()
        )));
    }
    let current = root
        .get(container)
        .and_then(Value::as_object)
        .and_then(|servers| servers.get("zvec_grep"));
    if current.is_some_and(|value| !managed(value)) && !force {
        return Err(InstallError::Message(format!(
            "Existing unmanaged zvec_grep MCP server found in {}. Re-run with --force to replace it for {label}.",
            path.display()
        )));
    }
    Ok(())
}

pub(super) fn parse_jsonc_object(
    path: &Path,
    source: &str,
    label: &str,
) -> Result<Map<String, Value>, InstallError> {
    parse_jsonc_object_options(path, source, label, false)
}

pub(super) fn parse_jsonc_object_options(
    path: &Path,
    source: &str,
    label: &str,
    allow_trailing_comma: bool,
) -> Result<Map<String, Value>, InstallError> {
    let mut stripped = strip_jsonc_comments(source)?;
    if allow_trailing_comma {
        stripped = crate::jsonc::without_trailing_commas(&stripped).map_err(|_| {
            InstallError::Message(format!(
                "Invalid {label} configuration in {}.",
                path.display()
            ))
        })?;
    }
    let value: Value = serde_json::from_str(&stripped).map_err(|_| {
        InstallError::Message(format!(
            "Invalid {label} configuration in {}.",
            path.display()
        ))
    })?;
    crate::jsonc::validate_unique_keys(source).map_err(|_| {
        InstallError::Message(
            "Ambiguous configuration properties; original file left unchanged.".to_owned(),
        )
    })?;
    value.as_object().cloned().ok_or_else(|| {
        InstallError::Message(format!(
            "Invalid {label} configuration in {}.",
            path.display()
        ))
    })
}

pub(super) fn strip_jsonc_comments(source: &str) -> Result<String, InstallError> {
    let bytes = source.as_bytes();
    let mut output = bytes.to_vec();
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            index += 1;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            output[index] = b' ';
            output[index + 1] = b' ';
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
                output[index] = b' ';
                index += 1;
            }
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            output[index] = b' ';
            output[index + 1] = b' ';
            index += 2;
            let mut closed = false;
            while index < bytes.len() {
                if bytes[index] == b'*' && bytes.get(index + 1) == Some(&b'/') {
                    output[index] = b' ';
                    output[index + 1] = b' ';
                    index += 2;
                    closed = true;
                    break;
                }
                if bytes[index] != b'\n' && bytes[index] != b'\r' {
                    output[index] = b' ';
                }
                index += 1;
            }
            if !closed {
                return Err(InstallError::Message(
                    "Unterminated JSONC block comment".to_owned(),
                ));
            }
            continue;
        }
        index += 1;
    }
    String::from_utf8(output).map_err(|_| InstallError::Message("JSONC must be UTF-8".to_owned()))
}

pub(super) fn has_jsonc_comments(source: &str) -> bool {
    strip_jsonc_comments(source).is_ok_and(|stripped| stripped != source)
}

pub(super) fn ensure_newline(mut source: String) -> String {
    if !source.ends_with('\n') {
        source.push('\n');
    }
    source
}

pub(super) fn jsonc_set_path(
    source: &str,
    path: &[&str],
    value: &Value,
) -> Result<String, InstallError> {
    crate::jsonc::set_path(source, path, value)
        .map_err(|error| InstallError::Message(error.to_string()))
}

pub(super) fn jsonc_remove_path(source: &str, path: &[&str]) -> Result<String, InstallError> {
    crate::jsonc::remove_path(source, path)
        .map_err(|error| InstallError::Message(error.to_string()))
}
