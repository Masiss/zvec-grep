//! Config update/write API (extracted from config.rs).

use super::*;
use crate::{
    api::index::options::EmbeddingModelSpec,
    domain::{IndexDescriptor, Workspace},
    models::{
        EmbeddingCatalogEntry, ModelError, ResolveEmbeddingReferenceOptions,
        get_embedding_model_catalog_entry, resolve_embedding_reference,
    },
};
use std::env;

pub(super) fn json_integer_in_range(value: &Value, minimum: u64, maximum: u64) -> Option<u64> {
    let number = if let Some(number) = value.as_u64() {
        number
    } else {
        let float = value.as_f64()?;
        if !float.is_finite() || float.fract() != 0.0 {
            return None;
        }
        if float == 0.0 {
            0
        } else {
            format!("{float:.0}").parse().ok()?
        }
    };
    (minimum..=maximum).contains(&number).then_some(number)
}

pub(super) fn check_known_fields(
    fields: &Map<String, Value>,
    allowed: &[&str],
    path: &str,
) -> Result<(), EngineError> {
    for name in fields.keys() {
        if !allowed.contains(&name.as_str()) {
            return Err(invalid_field(&format!("{path}.{name}")));
        }
    }
    Ok(())
}

pub(super) fn non_empty_string(
    fields: &Map<String, Value>,
    name: &str,
    path: &str,
) -> Result<Option<String>, EngineError> {
    let Some(value) = fields.get(name) else {
        return Ok(None);
    };
    value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| Some(value.to_owned()))
        .ok_or_else(|| invalid_field(path))
}

pub(super) fn valid_provider_name(value: &str) -> bool {
    let mut characters = value.bytes();
    characters
        .next()
        .is_some_and(|value| value.is_ascii_lowercase())
        && characters.all(|value| {
            value.is_ascii_lowercase() || value.is_ascii_digit() || matches!(value, b'_' | b'-')
        })
}

pub(super) fn valid_model_reference(value: &str) -> bool {
    let Some((provider, model)) = value.split_once('/') else {
        return false;
    };
    valid_provider_name(provider)
        && !model.is_empty()
        && model
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, b'.' | b'_' | b'-'))
}

pub(super) fn non_empty_object(fields: Map<String, Value>) -> Option<Value> {
    (!fields.is_empty()).then_some(Value::Object(fields))
}

pub(super) fn invalid_field(path: &str) -> EngineError {
    EngineError::invalid_argument(format!("Invalid global config field: {path}"))
}

/// Typed view of the validated, normalized global configuration.
///
/// The hand-written `parse_*` validators above remain the validation layer:
/// they own the exact `Invalid global config field: ...` errors, trimming,
/// range checks and section dropping. This struct is deserialized from their
/// normalized output, so consumers read typed fields instead of walking a
/// `serde_json::Value` tree by string path. The write path (`update_at`)
/// still merges into the `Value` tree and re-validates through `parse_*`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct GlobalConfig {
    #[serde(rename = "version")]
    _version: u32,
    defaults: Option<DefaultsConfig>,
    providers: BTreeMap<String, ProviderConfig>,
    models: BTreeMap<String, ModelEntryConfig>,
    client: Option<ClientConfig>,
    server: Option<ServerConfig>,
    daemon: Option<DaemonSectionConfig>,
    log: Option<LogConfig>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct DefaultsConfig {
    embedding: Option<String>,
    #[serde(rename = "modelCacheDir")]
    model_cache_dir: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ProviderConfig {
    #[serde(rename = "apiKey")]
    api_key: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ModelEntryConfig {
    endpoint: Option<String>,
    device: Option<Device>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ClientConfig {
    mode: Option<String>,
    #[serde(rename = "serverUrl")]
    server_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ServerConfig {
    host: Option<String>,
    port: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct DaemonSectionConfig {
    scheduler: Option<SchedulerLimitsConfig>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct SchedulerLimitsConfig {
    manual_concurrency: Option<u64>,
    watch_concurrency: Option<u64>,
    queue_capacity: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct LogConfig {
    #[serde(rename = "maxBytes")]
    max_bytes: Option<u64>,
    keep: Option<u64>,
    level: Option<String>,
}

impl GlobalConfig {
    /// Loads and validates the per-user global configuration.
    ///
    /// # Errors
    /// Returns configuration I/O and validation errors.
    pub(crate) fn load() -> Result<Self, EngineError> {
        Self::from_normalized(read()?)
    }

    pub(super) fn from_normalized(value: Value) -> Result<Self, EngineError> {
        // The input has passed `parse_global_config`, which guarantees this
        // shape; a mismatch here is an internal consistency bug, not user
        // input to report field-by-field.
        serde_json::from_value(value).map_err(|error| EngineError::internal(error.to_string()))
    }

    pub(crate) fn client_mode(&self) -> Option<&str> {
        self.client
            .as_ref()
            .and_then(|client| client.mode.as_deref())
    }

    pub(crate) fn client_server_url(&self) -> Option<&str> {
        self.client
            .as_ref()
            .and_then(|client| client.server_url.as_deref())
    }

    pub(crate) fn default_embedding(&self) -> Option<&str> {
        self.defaults
            .as_ref()
            .and_then(|defaults| defaults.embedding.as_deref())
    }

    pub(crate) fn model_cache_dir(&self) -> Option<&str> {
        self.defaults
            .as_ref()
            .and_then(|defaults| defaults.model_cache_dir.as_deref())
    }

    pub(crate) fn provider_api_key(&self, provider: &str) -> Option<&str> {
        self.providers
            .get(provider)
            .and_then(|entry| entry.api_key.as_deref())
    }

    pub(crate) fn model_endpoint(&self, reference: &str) -> Option<&str> {
        self.models
            .get(reference)
            .and_then(|entry| entry.endpoint.as_deref())
    }

    pub(crate) fn has_model(&self, reference: &str) -> bool {
        self.models.contains_key(reference)
    }

    pub(crate) fn model_device(&self, reference: &str) -> Option<Device> {
        self.models.get(reference).and_then(|entry| entry.device)
    }

    pub(super) fn server_url(&self) -> Result<String, EngineError> {
        if let Some(url) = self.client_server_url() {
            return Ok(url.to_owned());
        }
        Ok(format!("http://{}/mcp", self.listen_address()?))
    }

    pub(super) fn listen_address(&self) -> Result<String, EngineError> {
        let host = self
            .server
            .as_ref()
            .and_then(|server| server.host.as_deref())
            .unwrap_or("127.0.0.1");
        let unbracketed = host
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
            .unwrap_or(host);
        let normalized = unbracketed.to_ascii_lowercase();
        if !matches!(normalized.as_str(), "127.0.0.1" | "::1" | "localhost") {
            return Err(EngineError::invalid_argument(
                "Server listen host must be loopback",
            ));
        }
        let host = if normalized == "localhost" {
            &normalized
        } else {
            unbracketed
        };
        let port = self
            .server
            .as_ref()
            .and_then(|server| server.port)
            .unwrap_or(7999);
        if host.contains(':') {
            Ok(format!("[{host}]:{port}"))
        } else {
            Ok(format!("{host}:{port}"))
        }
    }
}

/// Daemon scheduler limits for manual and watcher index lanes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DaemonSchedulerOptions {
    pub manual_concurrency: usize,
    pub watch_concurrency: usize,
    pub queue_capacity: usize,
}

impl Default for DaemonSchedulerOptions {
    fn default() -> Self {
        Self {
            manual_concurrency: 1,
            watch_concurrency: 1,
            queue_capacity: 64,
        }
    }
}

/// Reads bounded daemon scheduler limits from the per-user global configuration.
/// # Errors
/// Returns configuration I/O and validation errors.
pub fn daemon_scheduler_options() -> Result<DaemonSchedulerOptions, EngineError> {
    let config = GlobalConfig::load()?;
    let defaults = DaemonSchedulerOptions::default();
    let scheduler = config.daemon.and_then(|daemon| daemon.scheduler);
    let limit = |value: Option<u64>, name: &str, default: usize| {
        value.map_or(Ok(default), |value| {
            usize::try_from(value).map_err(|_| invalid_field(&format!("daemon.scheduler.{name}")))
        })
    };
    Ok(DaemonSchedulerOptions {
        manual_concurrency: limit(
            scheduler.as_ref().and_then(|s| s.manual_concurrency),
            "manual_concurrency",
            defaults.manual_concurrency,
        )?,
        watch_concurrency: limit(
            scheduler.as_ref().and_then(|s| s.watch_concurrency),
            "watch_concurrency",
            defaults.watch_concurrency,
        )?,
        queue_capacity: limit(
            scheduler.and_then(|s| s.queue_capacity),
            "queue_capacity",
            defaults.queue_capacity,
        )?,
    })
}

/// Size-based daemon log limits shared with the TypeScript server.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DaemonLogOptions {
    pub max_bytes: u64,
    pub keep: u64,
    pub debug: bool,
}

/// Reads the daemon logging settings from the per-user global configuration.
/// # Errors
/// Returns configuration I/O and validation errors.
pub fn daemon_log_options() -> Result<DaemonLogOptions, EngineError> {
    let config = GlobalConfig::load()?;
    let log = config.log;
    Ok(DaemonLogOptions {
        max_bytes: log
            .as_ref()
            .and_then(|log| log.max_bytes)
            .unwrap_or(10 * 1024 * 1024),
        keep: log.as_ref().and_then(|log| log.keep).unwrap_or(5),
        debug: log.and_then(|log| log.level).as_deref() == Some("debug"),
    })
}

pub(crate) fn runtime_device(
    config: &GlobalConfig,
    reference: &str,
    explicit: Option<Device>,
    workspace: Option<Device>,
) -> Result<Option<Device>, EngineError> {
    if let Some(device) = explicit {
        return Ok(Some(device));
    }
    let Some(value) = std::env::var("ZVEC_GREP_DEVICE")
        .ok()
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(workspace
            .or_else(|| config.model_device(reference))
            .or_else(crate::models::default_runtime_device));
    };
    serde_json::from_value(json!(value.trim().to_lowercase()))
        .map(Some)
        .map_err(|_| EngineError::invalid_argument("Invalid ZVEC_GREP_DEVICE"))
}

pub(crate) fn remote_endpoint(
    reference: &str,
    endpoint: Option<&str>,
) -> Result<String, EngineError> {
    let Some(EmbeddingCatalogEntry::Qwen(entry)) = get_embedding_model_catalog_entry(reference)
    else {
        return Err(EngineError::invalid_argument(
            "Authorization requires a supported remote embedding model",
        ));
    };
    let config = crate::config::GlobalConfig::load()?;
    let endpoint = endpoint
        .map(str::to_owned)
        .or_else(|| config.model_endpoint(reference).map(str::to_owned))
        .or_else(|| env::var("ZVEC_GREP_ENDPOINT").ok())
        .unwrap_or_else(|| entry.default_endpoint.to_string());
    let mut url = reqwest::Url::parse(endpoint.trim())
        .map_err(|_| EngineError::invalid_argument("Invalid remote embedding endpoint"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(EngineError::invalid_argument(
            "Embedding endpoint must be an HTTP(S) URL without credentials or fragment",
        ));
    }
    // SDK examples provide an API base URL. Resolve it before consent is
    // checked so the approved destination and the actual request URL agree.
    let path = url.path().trim_end_matches('/');
    if entry.kind == "text" && path.ends_with("/v1") {
        url.set_path(&format!("{path}/embeddings"));
    }
    Ok(url.to_string())
}

const DEFAULT_LOCAL_EMBEDDING: &str = "local/potion-code-16m-v2";

pub(crate) fn embedding_reference(
    existing: Option<&Workspace>,
    requested: Option<&EmbeddingModelSpec>,
) -> Result<String, EngineError> {
    let config = crate::config::GlobalConfig::load()?;
    resolve_embedding_reference(ResolveEmbeddingReferenceOptions {
        explicit: requested.map(|embedding| embedding.reference.clone()),
        existing: existing
            .and_then(|workspace| {
                workspace
                    .index()
                    .descriptor()
                    .map(IndexDescriptor::default_embedding_model)
            })
            .map(|embedding| embedding.model().reference()),
        global_default: config.default_embedding().map(str::to_owned),
        fallback: Some(DEFAULT_LOCAL_EMBEDDING.to_owned()),
        ..ResolveEmbeddingReferenceOptions::default()
    })
    .map_err(ModelError::into_engine_error)?
    .ok_or_else(|| EngineError::internal("default embedding model is not configured"))
}

pub(crate) fn model_cache(
    config: &GlobalConfig,
    explicit: Option<PathBuf>,
    workspace: Option<PathBuf>,
) -> Option<PathBuf> {
    explicit
        .or_else(|| std::env::var_os("ZVEC_GREP_MODEL_CACHE").map(PathBuf::from))
        .or_else(|| workspace.filter(|path| path.is_absolute() && path.is_dir()))
        .or_else(|| config.model_cache_dir().map(PathBuf::from))
}

/// Saves provider credentials without displaying their value.
/// # Errors
/// Returns validation and configuration I/O errors.
pub fn set_provider(reference: &str, api_key: &str) -> Result<PathBuf, EngineError> {
    if reference != "qwen" {
        return Err(EngineError::invalid_argument(
            "Unsupported remote embedding provider",
        ));
    }
    update(json!({"providers": {reference: {"apiKey": api_key}}}))
}

/// Saves validated model defaults shared with the TypeScript implementation.
/// # Errors
/// Returns validation and configuration I/O errors.
pub fn set_model(
    reference: &str,
    endpoint: Option<&str>,
    device: Option<Device>,
    default_model: bool,
) -> Result<PathBuf, EngineError> {
    if crate::models::get_embedding_model_catalog_entry(reference).is_none() {
        return Err(EngineError::invalid_argument(
            "Unsupported embedding model; run zg --help models",
        ));
    }
    if endpoint.is_none() && device.is_none() && !default_model {
        return Err(EngineError::invalid_argument(
            "zg --config model set requires --endpoint, --device, or --default",
        ));
    }
    let local = reference.starts_with("local/");
    if local && endpoint.is_some() {
        return Err(EngineError::invalid_argument(
            "--endpoint is only supported for remote embedding models",
        ));
    }
    if !local && device.is_some() {
        return Err(EngineError::invalid_argument(
            "--device is only supported for local embedding models",
        ));
    }
    let mut patch = json!({});
    if let Some(endpoint) = endpoint {
        remote_endpoint(reference, Some(endpoint))?;
        patch["models"][reference]["endpoint"] = json!(endpoint);
    }
    if let Some(device) = device {
        patch["models"][reference]["device"] = json!(device);
    }
    if default_model {
        patch["defaults"]["embedding"] = json!(reference);
    }
    update(patch)
}

pub(super) fn update(changes: Value) -> Result<PathBuf, EngineError> {
    let path = global_config_path()?;
    update_at(&path, changes)?;
    Ok(path)
}

pub(super) fn update_at(path: &Path, changes: Value) -> Result<(), EngineError> {
    let parent = path
        .parent()
        .ok_or_else(|| EngineError::invalid_argument("Invalid config path"))?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let mut builder = fs::DirBuilder::new();
    builder.recursive(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if let Err(error) = builder.create(parent)
        && !(error.kind() == std::io::ErrorKind::AlreadyExists && parent.is_dir())
    {
        return Err(EngineError::from_io(
            format!(
                "create config directory '{}' (parent must already exist)",
                parent.display()
            ),
            &error,
        ));
    }
    let _lock = crate::workspace::lock::try_acquire_file_lock(
        &parent.join("locks/config"),
        crate::workspace::lock::LockMode::Exclusive,
        "global-config.update",
    )?;
    let mut value = read_at(path)?;
    merge(&mut value, changes);
    let value = parse_global_config(&value)?;
    let bytes = serde_json::to_vec_pretty(&value)
        .map_err(|error| EngineError::internal(error.to_string()))?;
    atomic_write(path, &bytes)?;
    // Retry this sync even when a previous attempt left the directory in place.
    if parent.file_name().is_some() {
        sync_directory(parent.parent().unwrap_or(parent))?;
    }
    Ok(())
}

pub(super) fn merge(target: &mut Value, patch: Value) {
    if let Value::Object(fields) = patch {
        if !target.is_object() {
            *target = json!({});
        }
        for (key, value) in fields {
            merge(&mut target[&key], value);
        }
    } else {
        *target = patch;
    }
}
