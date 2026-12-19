use std::{
    collections::{BTreeSet, HashSet},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{
    AgentOptions, CLAUDE_PERMISSION, GUIDANCE_END, GUIDANCE_START, InstallError, QODER_DESCRIPTION,
    QODER_OWNERSHIP_PREFIX, RG_PERMISSION, SEARCH_PERMISSION, VSCODE_INSTRUCTIONS_FILE,
    ensure_newline, has_jsonc_comments, is_managed_json_server, jsonc_remove_path, jsonc_set_path,
    parse_jsonc_object, resolve_server_url, stdio_args,
};
use crate::McpInstallTransport;

pub(super) fn update_claude_permission(path: &Path, grant: bool) -> Result<(), InstallError> {
    let source = read_if_exists(path)?;
    if source.trim().is_empty() && !grant {
        return Ok(());
    }
    let mut root = if source.trim().is_empty() {
        Map::new()
    } else {
        parse_json_object(path, &source)?
    };
    let permissions = object_field_mut(&mut root, "permissions", false, path)?;
    let allow = permissions
        .entry("allow".to_owned())
        .or_insert_with(|| json!([]));
    let Some(allow) = allow.as_array_mut() else {
        return Err(InstallError::Message(format!(
            "Invalid permissions.allow configuration in {}.",
            path.display()
        )));
    };
    if allow.iter().any(|rule| !rule.is_string()) {
        return Err(InstallError::Message(format!(
            "Invalid permissions.allow rule in {}.",
            path.display()
        )));
    }
    if grant {
        if !allow.iter().any(|rule| rule == CLAUDE_PERMISSION) {
            allow.push(json!(CLAUDE_PERMISSION));
        }
    } else {
        allow.retain(|rule| rule != CLAUDE_PERMISSION);
        if allow.is_empty() {
            permissions.shift_remove("allow");
        }
        if permissions.is_empty() {
            root.shift_remove("permissions");
        }
    }
    write_json_object(path, &root)
}

pub(super) fn read_json_object(path: &Path) -> Result<Map<String, Value>, InstallError> {
    let source = read_if_exists(path)?;
    if source.trim().is_empty() {
        Ok(Map::new())
    } else {
        parse_json_object(path, &source)
    }
}

pub(super) fn parse_json_object(
    path: &Path,
    source: &str,
) -> Result<Map<String, Value>, InstallError> {
    let value: Value = serde_json::from_str(source).map_err(|error| {
        InstallError::Message(format!("Invalid JSON in {}: {error}", path.display()))
    })?;
    crate::jsonc::validate_unique_keys(source).map_err(|_| {
        InstallError::Message(format!(
            "Ambiguous duplicate properties in {}; original file left unchanged.",
            path.display()
        ))
    })?;
    value.as_object().cloned().ok_or_else(|| {
        InstallError::Message(format!("Expected a JSON object in {}.", path.display()))
    })
}

pub(super) fn write_json_object(
    path: &Path,
    value: &Map<String, Value>,
) -> Result<(), InstallError> {
    let mut content = serde_json::to_string_pretty(value)?;
    content.push('\n');
    atomic_write(path, &content)
}

pub(super) fn read_if_exists(path: &Path) -> Result<String, io::Error> {
    match fs::read_to_string(path) {
        Ok(source) => Ok(source),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

pub(super) fn atomic_write(path: &Path, content: &str) -> Result<(), InstallError> {
    let target = resolve_atomic_target(path, &mut HashSet::new())?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = target.with_file_name(format!(
        "{}.{}.{}.tmp",
        target.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id(),
        Uuid::new_v4()
    ));
    let result = (|| -> Result<(), io::Error> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = options.open(&temporary)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        if let Ok(metadata) = fs::metadata(&target) {
            fs::set_permissions(&temporary, metadata.permissions())?;
        }
        fs::rename(&temporary, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(InstallError::Io)
}

pub(super) fn resolve_atomic_target(
    path: &Path,
    visited: &mut HashSet<PathBuf>,
) -> Result<PathBuf, InstallError> {
    let absolute = absolute_path(path);
    if !visited.insert(absolute.clone()) {
        return Err(InstallError::Message(format!(
            "Cannot atomically write through circular symbolic link: {}",
            path.display()
        )));
    }
    match fs::symlink_metadata(&absolute) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            let link = fs::read_link(&absolute)?;
            let next = if link.is_absolute() {
                link
            } else {
                absolute
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(link)
            };
            resolve_atomic_target(&next, visited)
        }
        Ok(_) => Ok(absolute),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(absolute),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn absolute_path(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    if path.is_absolute() {
        path.to_owned()
    } else {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    }
}

mod marked;
pub(super) use marked::*;

fn copilot_home() -> PathBuf {
    env_path_non_empty("COPILOT_HOME").unwrap_or_else(|| home_dir().join(".copilot"))
}

pub(in crate::install) fn trimmed_env_path(name: &str) -> Option<PathBuf> {
    non_empty_env(name).map(|value| absolute_path(value.trim()))
}

pub(in crate::install) fn copilot_config_path() -> PathBuf {
    copilot_home().join("mcp-config.json")
}

pub(in crate::install) fn copilot_cli_guidance_path() -> PathBuf {
    copilot_home().join("copilot-instructions.md")
}

pub(in crate::install) fn vscode_guidance_path() -> PathBuf {
    copilot_home()
        .join("instructions")
        .join(VSCODE_INSTRUCTIONS_FILE)
}

pub(in crate::install) fn file_has_managed_block(path: &Path) -> Result<bool, InstallError> {
    Ok(replace_marked_block(&read_if_exists(path)?, GUIDANCE_START, GUIDANCE_END, "").is_some())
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
