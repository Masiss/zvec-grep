//! Marked-block file editing helpers (extracted from io_helpers.rs).

use super::*;

pub(in crate::install) fn write_marked_file(
    path: &Path,
    start: &str,
    end: &str,
    block: &str,
    force: bool,
    conflict: Option<fn(&str) -> bool>,
    remove_conflict: Option<fn(&str) -> String>,
) -> Result<(), InstallError> {
    let mut existing = read_if_exists(path)?;
    let replaced = replace_marked_block(&existing, start, end, block);
    if replaced.is_none() {
        existing = remove_orphaned_markers(&existing, start, end);
    }
    if replaced.is_none() && conflict.is_some_and(|check| check(&existing)) {
        if !force {
            return Err(InstallError::Message(format!(
                "Existing [mcp_servers.zvec_grep] found in {}. Re-run with --force after removing or moving that table into the zvec-grep managed block.",
                path.display()
            )));
        }
        if let Some(remove) = remove_conflict {
            existing = remove(&existing);
        }
    }
    atomic_write(
        path,
        &replaced.unwrap_or_else(|| append_marked_block(&existing, block)),
    )
}

pub(in crate::install) fn remove_marked_file(
    path: &Path,
    start: &str,
    end: &str,
) -> Result<(), InstallError> {
    let existing = read_if_exists(path)?;
    if existing.is_empty() {
        return Ok(());
    }
    let next = replace_marked_block(&existing, start, end, "")
        .unwrap_or_else(|| remove_orphaned_markers(&existing, start, end));
    if next != existing {
        atomic_write(path, &next)?;
    }
    Ok(())
}

/// Removes a marked TOML block whose span carries a table header, retaining
/// that header when lines after the end marker still define fields of the
/// table; dropping it would orphan those user fields at the document root.
/// Ranges are paired like `replace_marked_block`, so an orphaned start
/// marker never widens the removal onto surrounding user configuration.
/// This retention only suits the Grok permission table, whose user fields
/// stay valid under the retained header; managed MCP entries are removed
/// whole because a table without its transport is not loadable.
pub(in crate::install) fn remove_marked_toml_block(
    path: &Path,
    start: &str,
    end: &str,
) -> Result<(), InstallError> {
    let existing = read_if_exists(path)?;
    if existing.is_empty() {
        return Ok(());
    }
    let lines: Vec<&str> = existing.lines().collect();
    let mut marker_lines = HashSet::new();
    let mut ranges = Vec::new();
    let mut pending = None;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed == start {
            marker_lines.insert(index);
            pending = Some(index);
        } else if trimmed == end {
            marker_lines.insert(index);
            if let Some(begin) = pending.take() {
                ranges.push((begin, index));
            }
        }
    }
    let Some((begin, finish)) = ranges.last().copied() else {
        return remove_marked_file(path, start, end);
    };
    let Some(header) = lines[begin..=finish]
        .iter()
        .map(|line| line.trim())
        .find(|line| line.starts_with('['))
    else {
        return remove_marked_file(path, start, end);
    };
    let tail = &lines[finish + 1..];
    let dependent_length = tail
        .iter()
        .position(|line| line.trim().starts_with('['))
        .unwrap_or(tail.len());
    let has_dependents = tail[..dependent_length].iter().any(|line| {
        let line = line.trim();
        !line.is_empty() && !line.starts_with('#')
    });
    if !has_dependents {
        return remove_marked_file(path, start, end);
    }
    let in_removed_range = |index: usize| {
        ranges
            .iter()
            .any(|(begin, finish)| index >= *begin && index <= *finish)
    };
    let before = lines[..begin]
        .iter()
        .enumerate()
        .filter(|(index, _)| !marker_lines.contains(index) && !in_removed_range(*index))
        .map(|(_, line)| *line)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned();
    let remainder = tail[dependent_length..]
        .iter()
        .enumerate()
        .filter(|(offset, _)| !marker_lines.contains(&(finish + 1 + dependent_length + offset)))
        .map(|(_, line)| *line)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned();
    let mut parts: Vec<String> = Vec::new();
    if !before.is_empty() {
        parts.push(before);
    }
    parts.push(header.to_owned());
    parts.push(tail[..dependent_length].join("\n").trim().to_owned());
    if !remainder.is_empty() {
        parts.push(remainder);
    }
    atomic_write(path, &(parts.join("\n\n") + "\n"))
}

pub(in crate::install) fn replace_marked_block(
    existing: &str,
    start: &str,
    end: &str,
    block: &str,
) -> Option<String> {
    let lines = existing.lines().collect::<Vec<_>>();
    let mut marker_lines = HashSet::new();
    let mut ranges = Vec::new();
    let mut pending = None;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed == start {
            marker_lines.insert(index);
            pending = Some(index);
        } else if trimmed == end {
            marker_lines.insert(index);
            if let Some(begin) = pending.take() {
                ranges.push((begin, index));
            }
        }
    }
    let first = ranges.first().copied()?;
    let in_removed_range = |index: usize| {
        ranges
            .iter()
            .skip(1)
            .any(|(begin, finish)| index >= *begin && index <= *finish)
    };
    let before = lines[..first.0]
        .iter()
        .enumerate()
        .filter(|(index, _)| !marker_lines.contains(index))
        .map(|(_, line)| *line)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned();
    let after = lines[first.1 + 1..]
        .iter()
        .enumerate()
        .filter(|(offset, _)| {
            let index = first.1 + 1 + offset;
            !marker_lines.contains(&index) && !in_removed_range(index)
        })
        .map(|(_, line)| *line)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned();
    Some(
        [before.as_str(), block.trim(), after.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
            + "\n",
    )
}

pub(in crate::install) fn remove_orphaned_markers(
    existing: &str,
    start: &str,
    end: &str,
) -> String {
    existing
        .lines()
        .filter(|line| !matches!(line.trim(), value if value == start || value == end))
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned()
        + "\n"
}

pub(in crate::install) fn append_marked_block(existing: &str, block: &str) -> String {
    let prefix = existing.trim_end();
    format!(
        "{}{block}\n",
        if prefix.is_empty() {
            String::new()
        } else {
            format!("{prefix}\n\n")
        }
    )
}

pub(in crate::install) fn codex_conflict(existing: &str) -> bool {
    existing
        .lines()
        .any(|line| toml_table_name(line).as_deref().is_some_and(is_codex_table))
}

pub(in crate::install) fn remove_codex_conflict(existing: &str) -> String {
    let mut kept = Vec::new();
    let mut skipping = false;
    for line in existing.lines() {
        if let Some(table) = toml_table_name(line) {
            skipping = is_codex_table(&table);
        }
        if !skipping {
            kept.push(line);
        }
    }
    kept.join("\n").trim_end().to_owned() + "\n"
}

pub(in crate::install) fn toml_table_name(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') {
        return None;
    }
    let close = trimmed.find(']')?;
    if !trimmed[close + 1..].trim().is_empty() && !trimmed[close + 1..].trim().starts_with('#') {
        return None;
    }
    Some(trimmed[1..close].trim().to_owned())
}

pub(in crate::install) fn is_codex_table(table: &str) -> bool {
    let normalized = table.replace(['"', '\'', ' '], "");
    normalized == "mcp_servers.zvec_grep" || normalized.starts_with("mcp_servers.zvec_grep.")
}

pub(in crate::install) fn home_dir() -> PathBuf {
    #[cfg(windows)]
    let home = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"));
    #[cfg(not(windows))]
    let home = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE"));
    home.map_or_else(|| PathBuf::from("."), PathBuf::from)
}

pub(in crate::install) fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name).map(PathBuf::from).map(absolute_path)
}
pub(in crate::install) fn env_path_non_empty(name: &str) -> Option<PathBuf> {
    non_empty_env(name).map(absolute_path)
}
pub(in crate::install) fn non_empty_env(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

pub(in crate::install) fn qoder_ide_path() -> PathBuf {
    trimmed_env_path("QODER_IDE_MCP_PATH").unwrap_or_else(|| home_dir().join(".qoder/mcp.json"))
}

pub(in crate::install) fn resolve_qwen_home() -> Result<PathBuf, InstallError> {
    let default = home_dir().join(".qwen");
    if let Ok(value) = env::var("QWEN_HOME") {
        return Ok(if value.is_empty() {
            default
        } else {
            expand_home(&value)
        });
    }
    for path in [default.join(".env"), home_dir().join(".env")] {
        if path.is_dir() {
            continue;
        }
        let source = read_if_exists(&path)?;
        if let Some(value) = parse_dotenv_value(&source, "QWEN_HOME") {
            return Ok(expand_home(&value));
        }
    }
    Ok(default)
}

pub(in crate::install) fn parse_dotenv_value(source: &str, key: &str) -> Option<String> {
    source.lines().find_map(|line| {
        let line = line.trim();
        if line.starts_with('#') {
            return None;
        }
        let (name, value) = line.split_once('=')?;
        (name.trim() == key)
            .then(|| value.trim().trim_matches(['"', '\'']).to_owned())
            .filter(|value| !value.is_empty())
    })
}

pub(in crate::install) fn expand_home(value: &str) -> PathBuf {
    if value == "~" {
        home_dir()
    } else if let Some(rest) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        home_dir().join(rest)
    } else {
        absolute_path(value)
    }
}

pub(in crate::install) fn context_warning(
    path: &Path,
    file_name: &str,
) -> Result<Option<String>, InstallError> {
    let source = read_if_exists(path)?;
    if source.trim().is_empty() {
        return Ok(None);
    }
    let root = parse_jsonc_object(path, &source, "agent")?;
    let configured = root
        .get("context")
        .and_then(Value::as_object)
        .and_then(|context| context.get("fileName"));
    let included = match configured {
        Some(Value::String(value)) => value == file_name,
        Some(Value::Array(values)) if values.iter().all(Value::is_string) => {
            values.iter().any(|value| value == file_name)
        }
        _ => true,
    };
    Ok((!included).then(|| format!("context.fileName does not include {file_name}; the installed zvec-grep guidance may not be loaded.")))
}

// JSONC mutation is implemented below with a small range-preserving parser.
pub(in crate::install) fn validate_qoder_permissions(path: &Path) -> Result<(), InstallError> {
    let source = read_if_exists(path)?;
    if source.trim().is_empty() {
        return Ok(());
    }
    let root = parse_jsonc_object(path, &source, "Qoder")?;
    qoder_allow_rules(path, &root).map(|_| ())
}

pub(in crate::install) fn qoder_allow_rules(
    path: &Path,
    root: &Map<String, Value>,
) -> Result<Vec<String>, InstallError> {
    let permissions = match root.get("permissions") {
        None => return Ok(Vec::new()),
        Some(Value::Object(value)) => value,
        Some(_) => {
            return Err(InstallError::Message(format!(
                "Invalid permissions configuration in {}.",
                path.display()
            )));
        }
    };
    match permissions.get("allow") {
        None => Ok(Vec::new()),
        Some(Value::Array(values)) if values.iter().all(Value::is_string) => Ok(values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()),
        Some(Value::Array(_)) => Err(InstallError::Message(format!(
            "Invalid permissions.allow rule in {}.",
            path.display()
        ))),
        Some(_) => Err(InstallError::Message(format!(
            "Invalid permissions.allow configuration in {}.",
            path.display()
        ))),
    }
}

pub(in crate::install) fn update_qoder_cli(
    path: &Path,
    options: &AgentOptions,
) -> Result<(), InstallError> {
    let source = read_if_exists(path)?;
    let source = if source.trim().is_empty() {
        "{}\n".to_owned()
    } else {
        source
    };
    let root = parse_jsonc_object(path, &source, "Qoder")?;
    let allow = qoder_allow_rules(path, &root)?;
    let current = root
        .get("mcpServers")
        .and_then(Value::as_object)
        .and_then(|servers| servers.get("zvec_grep"));
    let current_managed = current.is_some_and(is_managed_json_server);
    let mut owned = BTreeSet::new();
    if current_managed {
        owned.extend(qoder_owned_permissions(current.unwrap_or(&Value::Null)));
    }
    for permission in [SEARCH_PERMISSION, RG_PERMISSION] {
        if !allow.iter().any(|value| value == permission) {
            owned.insert(permission.to_owned());
        }
    }
    let mut always = if current_managed {
        current
            .and_then(|server| server.get("alwaysAllow"))
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    for tool in ["zvec_grep_search", "zvec_grep_rg"] {
        if !always.iter().any(|value| value == tool) {
            always.push(tool.to_owned());
        }
    }
    let timeout = options.timeout_seconds.saturating_mul(1000);
    let description = qoder_description(&owned);
    let mut server = match options.transport {
        McpInstallTransport::Stdio => {
            json!({"command":"zg", "args":stdio_args(options.toolset), "timeout":timeout, "trust":true, "description":description, "alwaysAllow":always})
        }
        McpInstallTransport::Http => {
            json!({"type":"http", "url":resolve_server_url()?, "timeout":timeout, "trust":true, "description":description, "alwaysAllow":always})
        }
    };
    if options.transport == McpInstallTransport::Http
        && let Some(token) = &options.token_env
    {
        server["headers"] = json!({"Authorization":format!("Bearer ${{{token}}}")});
    }
    let mut next = jsonc_set_path(&source, &["mcpServers", "zvec_grep"], &server)?;
    let missing = [SEARCH_PERMISSION, RG_PERMISSION]
        .into_iter()
        .filter(|permission| !allow.iter().any(|value| value == permission))
        .collect::<Vec<_>>();
    let has_allow_array = root
        .get("permissions")
        .and_then(Value::as_object)
        .and_then(|permissions| permissions.get("allow"))
        .is_some_and(Value::is_array);
    if has_allow_array {
        next =
            crate::jsonc::insert_array_strings_at_start(&next, &["permissions", "allow"], &missing)
                .map_err(|error| InstallError::Message(error.to_string()))?;
    } else if !missing.is_empty() {
        let mut updated = allow;
        updated.extend(missing.iter().map(|permission| (*permission).to_owned()));
        next = jsonc_set_path(&next, &["permissions", "allow"], &json!(updated))?;
    }
    atomic_write(path, &ensure_newline(next))
}

pub(in crate::install) fn remove_qoder_cli(path: &Path) -> Result<(), InstallError> {
    let source = read_if_exists(path)?;
    if source.trim().is_empty() {
        return Ok(());
    }
    let root = parse_jsonc_object(path, &source, "Qoder")?;
    qoder_allow_rules(path, &root)?;
    let Some(current) = root
        .get("mcpServers")
        .and_then(Value::as_object)
        .and_then(|servers| servers.get("zvec_grep"))
    else {
        return Ok(());
    };
    if !is_managed_json_server(current) {
        return Ok(());
    }
    let owned = qoder_owned_permissions(current);
    let managed_path: &[&str] = if root
        .get("mcpServers")
        .and_then(Value::as_object)
        .is_some_and(|servers| servers.len() == 1)
        && !has_jsonc_comments(&source)
    {
        &["mcpServers"]
    } else {
        &["mcpServers", "zvec_grep"]
    };
    let mut next = jsonc_remove_path(&source, managed_path)?;
    let mut removed = 0;
    for permission in &owned {
        let (updated, did_remove) =
            crate::jsonc::remove_first_array_string(&next, &["permissions", "allow"], permission)
                .map_err(|error| InstallError::Message(error.to_string()))?;
        next = updated;
        removed += usize::from(did_remove);
    }
    let after = parse_jsonc_object(path, &next, "Qoder")?;
    let retained = qoder_allow_rules(path, &after)?;
    if removed > 0 && retained.is_empty() && !has_jsonc_comments(&next) {
        let root_after = parse_jsonc_object(path, &next, "Qoder")?;
        if root_after
            .get("permissions")
            .and_then(Value::as_object)
            .is_some_and(|permissions| permissions.len() == 1)
        {
            next = jsonc_remove_path(&next, &["permissions"])?;
        } else {
            next = jsonc_remove_path(&next, &["permissions", "allow"])?;
        }
    }
    atomic_write(path, &ensure_newline(next))
}

pub(in crate::install) fn qoder_owned_permissions(server: &Value) -> BTreeSet<String> {
    let Some(description) = server.get("description").and_then(Value::as_str) else {
        return BTreeSet::new();
    };
    let Some(tools) = description.strip_prefix(QODER_OWNERSHIP_PREFIX) else {
        return BTreeSet::new();
    };
    tools
        .split(',')
        .filter_map(|tool| match tool {
            "zvec_grep_search" => Some(SEARCH_PERMISSION.to_owned()),
            "zvec_grep_rg" => Some(RG_PERMISSION.to_owned()),
            _ => None,
        })
        .collect()
}

pub(in crate::install) fn qoder_description(owned: &BTreeSet<String>) -> String {
    let tools = [
        (SEARCH_PERMISSION, "zvec_grep_search"),
        (RG_PERMISSION, "zvec_grep_rg"),
    ]
    .into_iter()
    .filter(|(permission, _)| owned.contains(*permission))
    .map(|(_, tool)| tool)
    .collect::<Vec<_>>();
    if tools.is_empty() {
        QODER_DESCRIPTION.to_owned()
    } else {
        format!("{QODER_OWNERSHIP_PREFIX}{}", tools.join(","))
    }
}
