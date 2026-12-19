//! Shared per-user global configuration for CLI and resident execution.

use crate::{
    EngineError,
    domain::model::Device,
    utils::{atomic_write, sync_directory},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Returns the per-user configuration path, independently of the daemon home.
/// # Errors
/// Returns an error when the user home cannot be resolved.
pub fn global_config_path() -> Result<PathBuf, EngineError> {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    home.map(|home| PathBuf::from(home).join(".zvec-grep/config.json"))
        .ok_or_else(|| EngineError::invalid_argument("Cannot determine user home directory"))
}

pub(crate) fn read() -> Result<Value, EngineError> {
    read_at(&global_config_path()?)
}

/// Reads the configured client mode after validating the global configuration.
/// # Errors
/// Returns configuration I/O and validation errors.
pub fn client_mode() -> Result<Option<String>, EngineError> {
    Ok(GlobalConfig::load()?.client_mode().map(str::to_owned))
}

/// Resolves the configured loopback listen address with server defaults.
/// # Errors
/// Returns configuration I/O, validation, or non-loopback host errors.
pub fn server_listen() -> Result<String, EngineError> {
    GlobalConfig::load()?.listen_address()
}

/// Resolves the configured MCP URL, preferring the explicit client URL.
/// # Errors
/// Returns configuration I/O, validation, or non-loopback host errors.
pub fn configured_server_url() -> Result<String, EngineError> {
    GlobalConfig::load()?.server_url()
}

fn read_at(path: &Path) -> Result<Value, EngineError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({"version": 1}));
        }
        Err(error) => return Err(EngineError::internal(error.to_string())),
    };
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| EngineError::invalid_argument("Invalid global config JSON"))?;
    parse_global_config(&value)
}

fn parse_global_config(value: &Value) -> Result<Value, EngineError> {
    let Some(fields) = value.as_object() else {
        return Err(EngineError::invalid_argument(
            "Unsupported global config version",
        ));
    };
    if fields.get("version").and_then(Value::as_f64) != Some(1.0) {
        return Err(EngineError::invalid_argument(
            "Unsupported global config version",
        ));
    }
    check_known_fields(
        fields,
        &[
            "version",
            "defaults",
            "providers",
            "models",
            "client",
            "server",
            "daemon",
            "log",
        ],
        "config",
    )?;

    let mut parsed = Map::new();
    parsed.insert("version".to_owned(), json!(1));
    for (name, parser) in [
        (
            "defaults",
            parse_defaults as fn(&Map<String, Value>) -> Result<Option<Value>, EngineError>,
        ),
        ("providers", parse_providers),
        ("models", parse_models),
        ("client", parse_client),
        ("server", parse_server),
        ("daemon", parse_daemon),
        ("log", parse_log),
    ] {
        if let Some(section) = fields.get(name) {
            let section = section.as_object().ok_or_else(|| invalid_field(name))?;
            if let Some(section) = parser(section)? {
                parsed.insert(name.to_owned(), section);
            }
        }
    }
    Ok(Value::Object(parsed))
}

mod parse;
mod update;
use parse::*;
use update::*;
pub use update::{
    DaemonLogOptions, DaemonSchedulerOptions, daemon_log_options, daemon_scheduler_options,
    set_model, set_provider,
};
pub(crate) use update::{
    GlobalConfig, embedding_reference, model_cache, remote_endpoint, runtime_device,
};

#[cfg(test)]
mod tests;
