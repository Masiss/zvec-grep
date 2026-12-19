//! Workspace-local consent shared by direct, daemon, and MCP operations.
//!
//! Consent preflight and grant-file management are the explicit exception to
//! the `ZvecGrep` operation boundary described in `rust/CONTRIBUTING.md`.
//! They operate before engine work and never load models or send remote data.

use crate::{
    EngineError,
    domain::{Workspace, WorkspaceLayout},
    models::{EmbeddingCatalogEntry, get_embedding_model_catalog_entry},
    utils::{
        atomic_write, current_username, ensure_directory, file_exists, reject_symlink,
        resolve_directory, sync_directory,
    },
    workspace::{
        find_nearest_workspace,
        manifest::{inspect_workspace_manifest, read_workspace_manifest},
    },
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// Resolved workspace and destination disclosed before an index operation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct IndexAuthorization {
    pub root: PathBuf,
    pub workspace_roots: Vec<PathBuf>,
    pub model: String,
    pub endpoint: String,
    pub endpoint_host: String,
}

/// Workspace consent matching the current environment, without terminal presentation details.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorizationStatus {
    pub root: PathBuf,
    pub path: PathBuf,
    pub grants: Vec<AuthorizationGrantStatus>,
}

/// A remote destination approved for a workspace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorizationGrantStatus {
    pub model: String,
    pub endpoint: String,
    pub endpoint_host: String,
}

/// Resolves required consent without loading models, writing state, or sending data.
///
/// # Errors
/// Returns errors for invalid workspace state, models, endpoints, or authorization records.
pub fn index_authorization(
    options: &crate::api::index::IndexOptions,
) -> Result<Option<IndexAuthorization>, EngineError> {
    Ok(index_authorizations(options)?.into_iter().next())
}

/// Resolve the remote destination used by the workspace embedding model.
/// # Errors
/// Returns invalid configuration, workspace or authorization errors.
pub fn index_authorizations(
    options: &crate::api::index::IndexOptions,
) -> Result<Vec<IndexAuthorization>, EngineError> {
    let requested_root = resolve_directory(options.root.as_deref())?;
    let layout = WorkspaceLayout::new(requested_root.join(".zvec-grep"))?;
    let existing =
        inspect_workspace_manifest(&requested_root, &layout)?.into_workspace(options.rebuild)?;
    authorizations_for_manifest(options, &requested_root, existing.as_ref())
}

fn authorizations_for_manifest(
    options: &crate::api::index::IndexOptions,
    root: &Path,
    existing: Option<&Workspace>,
) -> Result<Vec<IndexAuthorization>, EngineError> {
    Ok(authorization_for_manifest(options, root, existing)?
        .into_iter()
        .collect())
}

fn authorization_for_manifest(
    options: &crate::api::index::IndexOptions,
    workspace_root: &Path,
    existing: Option<&Workspace>,
) -> Result<Option<IndexAuthorization>, EngineError> {
    let model = crate::pipelines::indexing::service::embedding_reference(
        existing,
        options.embedding.as_ref(),
    )?;
    if options.allow_remote || model.starts_with("local/") {
        return Ok(None);
    }
    let endpoint = remote_endpoint(
        &model,
        options
            .endpoint
            .as_deref()
            .or_else(|| {
                options
                    .embedding
                    .as_ref()
                    .and_then(|e| e.endpoint.as_deref())
            })
            .or_else(|| {
                existing
                    .and_then(|m| m.index().descriptor())
                    .and_then(|index| index.embedding_configs().get(&model))
                    .and_then(|runtime| runtime.endpoint.as_deref())
            }),
    )?;
    let root = fs::canonicalize(workspace_root).map_err(io)?;
    if approved_destination(&root, &model, &endpoint, &options.authorized_remote)
        || read_grants(&root)?
            .iter()
            .any(|g| g.model == model && g.endpoint == endpoint)
    {
        return Ok(None);
    }
    let url = reqwest::Url::parse(&endpoint)
        .map_err(|_| EngineError::invalid_argument("Invalid embedding endpoint"))?;
    let endpoint_host = format_endpoint_host(&url);
    let workspace_roots = vec![root.clone()];
    Ok(Some(IndexAuthorization {
        root,
        workspace_roots,
        model,
        endpoint,
        endpoint_host,
    }))
}

fn format_endpoint_host(url: &reqwest::Url) -> String {
    match url.port() {
        Some(port) => format!("{}:{port}", url.host_str().unwrap_or_default()),
        None => url.host_str().unwrap_or_default().to_owned(),
    }
}

/// Destination and data categories requiring consent for an indexed query.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct QueryAuthorization {
    pub target: IndexAuthorization,
    pub query_text: bool,
    pub workspace_content: bool,
}

/// Resolves query consent without embedding text or updating the index.
/// # Errors
/// Returns invalid request, workspace, endpoint, or authorization record errors.
pub fn query_authorization(
    options: &crate::api::context::ContextOptions,
) -> Result<Option<QueryAuthorization>, EngineError> {
    Ok(query_authorizations(options)?.into_iter().next())
}

/// Resolve the query and optional refresh destination before sending data.
/// # Errors
/// Returns invalid request, workspace or consent errors.
pub fn query_authorizations(
    options: &crate::api::context::ContextOptions,
) -> Result<Vec<QueryAuthorization>, EngineError> {
    use crate::api::context::options::{ContextRouteMode, RefreshPolicy};
    if options.rg {
        return Ok(Vec::new());
    }
    let request = crate::pipelines::indexed_search::context::normalize_context_request(options)?;
    let query_text = request
        .routes
        .iter()
        .any(|route| route.mode == ContextRouteMode::Vector);
    let workspace_content = options
        .refresh
        .map_or(options.auto_update, |refresh| refresh != RefreshPolicy::Off);
    let root = resolve_directory(options.root.as_deref())?;
    let Some((root, layout)) = find_nearest_workspace(&root)? else {
        return Ok(Vec::new());
    };
    let Some(manifest) = read_workspace_manifest(&root, &layout)? else {
        return Ok(Vec::new());
    };
    if manifest.index().descriptor().is_none() {
        return Ok(Vec::new());
    }
    if options.allow_remote || (!query_text && !workspace_content) {
        return Ok(Vec::new());
    }
    let mut authorizations: Vec<QueryAuthorization> = Vec::new();
    for (enabled, endpoint, sends_query) in [
        (query_text, options.endpoint.clone(), true),
        (workspace_content, None, false),
    ] {
        if !enabled {
            continue;
        }
        let targets = authorizations_for_manifest(
            &crate::api::index::IndexOptions {
                root: Some(root.clone()),
                endpoint,
                authorized_remote: options.authorized_remote.clone(),
                ..crate::api::index::IndexOptions::default()
            },
            &root,
            Some(&manifest),
        )?;
        for target in targets {
            if let Some(previous) = authorizations.iter_mut().find(|item| item.target == target) {
                previous.query_text |= sends_query;
                previous.workspace_content |= !sends_query;
            } else {
                authorizations.push(QueryAuthorization {
                    target,
                    query_text: sends_query,
                    workspace_content: !sends_query,
                });
            }
        }
    }
    Ok(authorizations)
}

/// Persists a destination explicitly approved by the terminal user.
///
/// # Errors
/// Returns errors for invalid destinations, an unknown username, or inaccessible consent.
pub fn grant_index(target: &IndexAuthorization) -> Result<(), EngineError> {
    let root = fs::canonicalize(&target.root).map_err(io)?;
    let endpoint = remote_endpoint(&target.model, Some(&target.endpoint))?;
    persist_grant(Grant {
        version: 1,
        root,
        username: authorization_username()?,
        capability: "embedding".into(),
        scope: "workspace".into(),
        model: target.model.clone(),
        endpoint,
    })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    version: u32,
    root: PathBuf,
    /// Username at explicit authorization; independent of manifest updates.
    username: String,
    capability: String,
    scope: String,
    model: String,
    endpoint: String,
}

fn authorization_username() -> Result<String, EngineError> {
    current_username().ok_or_else(|| {
        EngineError::invalid_argument(
            "Cannot determine the current username for persistent authorization; pass --allow-remote for this command only",
        )
    })
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "used directly by Result::map_err"
)]
fn io(error: std::io::Error) -> EngineError {
    EngineError::from_io("workspace authorization", &error)
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "used directly by Result::map_err"
)]
fn json(error: serde_json::Error) -> EngineError {
    EngineError::invalid_argument(format!("Invalid workspace authorization: {error}"))
}

fn root_path(root: &Path) -> Result<PathBuf, EngineError> {
    let requested = resolve_directory(Some(root))?;
    let mut root = requested.clone();
    loop {
        let layout = WorkspaceLayout::new(root.join(".zvec-grep"))?;
        let has_grants = file_exists(layout.authorization_path())?;
        let has_lock = file_exists(layout.authorization_lock_path())?;
        if has_grants
            || has_lock
            || layout.has_manifest()?
            || layout.has_build_record()?
            || layout.has_index_data()?
        {
            return Ok(root);
        }
        if !root.pop() {
            return Ok(requested);
        }
    }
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

/// Persists explicit workspace consent without loading a model or contacting a provider.
///
/// # Errors
/// Returns an error for invalid models, roots, an unknown username, or inaccessible consent.
pub fn grant(
    root: &Path,
    model: Option<&str>,
    endpoint: Option<&str>,
) -> Result<String, EngineError> {
    let root = root_path(root)?;
    let layout = WorkspaceLayout::new(root.join(".zvec-grep"))?;
    let manifest = inspect_workspace_manifest(&root, &layout)?.into_workspace(true)?;
    let config = crate::config::GlobalConfig::load()?;
    let model = model
        .map(str::to_owned)
        .or_else(|| {
            manifest
                .as_ref()
                .and_then(|m| m.index().descriptor())
                .map(crate::domain::IndexDescriptor::default_embedding_model)
                .map(|e| e.model().reference())
        })
        .or_else(|| {
            env::var("ZVEC_GREP_EMBEDDING")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| config.default_embedding().map(str::to_owned))
        .ok_or_else(|| {
            EngineError::invalid_argument(
                "Choose a remote model with --embedding or ZVEC_GREP_EMBEDDING",
            )
        })?;
    let endpoint = remote_endpoint(
        &model,
        endpoint.or_else(|| {
            manifest
                .as_ref()
                .and_then(|m| m.index().descriptor())
                .and_then(|index| index.embedding_configs().get(&model))
                .and_then(|runtime| runtime.endpoint.as_deref())
        }),
    )?;
    let grant = Grant {
        version: 1,
        root: root.clone(),
        username: authorization_username()?,
        capability: "embedding".into(),
        scope: "workspace".into(),
        model,
        endpoint,
    };
    persist_grant(grant)?;
    status(&root)
}

fn persist_grant(grant: Grant) -> Result<(), EngineError> {
    let layout = WorkspaceLayout::new(grant.root.join(".zvec-grep"))?;
    ensure_directory(layout.storage_dir())?;
    let _lock = crate::workspace::lock::try_acquire_file_lock(
        layout.authorization_lock_path(),
        crate::workspace::lock::LockMode::Exclusive,
        "authorization.grant",
    )?;
    let mut grants = read_grants(&grant.root)?;
    grants.retain(|previous| previous.model != grant.model || previous.endpoint != grant.endpoint);
    grants.push(grant);
    let bytes = serde_json::to_vec_pretty(&grants).map_err(json)?;
    atomic_write(layout.authorization_path(), &bytes)?;
    sync_directory(layout.storage_dir())
}

fn read_grants(root: &Path) -> Result<Vec<Grant>, EngineError> {
    let layout = WorkspaceLayout::new(root.join(".zvec-grep"))?;
    let path = layout.authorization_path();
    reject_symlink(path)?;
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(e)),
    };
    let records: Vec<Grant> = serde_json::from_slice(&bytes).map_err(|error| {
        EngineError::invalid_argument(format!(
            "Invalid workspace authorization format: {error}; run `zg --auth revoke \"{}\"`, then authorize again with `zg --auth grant`",
            root.display()
        ))
    })?;
    let Some(username) = current_username() else {
        return Ok(Vec::new());
    };
    records
        .into_iter()
        .filter(|grant| grant.root == root && grant.username == username)
        .map(|grant| {
            if grant.version != 1
                || grant.capability != "embedding"
                || grant.scope != "workspace"
            {
                return Err(EngineError::permission_denied(format!(
                    "Invalid workspace authorization version, capability, or scope; run `zg --auth revoke \"{}\"`, then authorize again with `zg --auth grant`",
                    root.display()
                )));
            }
            Ok(grant)
        })
        .collect()
}

/// Reports consent matching the current environment without creating any state.
///
/// # Errors
/// Returns an error if existing consent cannot be read or validated.
pub fn status_snapshot(root: &Path) -> Result<AuthorizationStatus, EngineError> {
    let root = root_path(root)?;
    let grants = read_grants(&root)?
        .into_iter()
        .map(|grant| {
            let endpoint_host = reqwest::Url::parse(&grant.endpoint)
                .map_or_else(|_| grant.endpoint.clone(), |url| format_endpoint_host(&url));
            AuthorizationGrantStatus {
                model: grant.model,
                endpoint: grant.endpoint,
                endpoint_host,
            }
        })
        .collect();
    Ok(AuthorizationStatus {
        path: WorkspaceLayout::new(root.join(".zvec-grep"))?
            .authorization_path()
            .to_path_buf(),
        root,
        grants,
    })
}

/// Reports consent matching the current environment without creating any state.
///
/// # Errors
/// Returns an error if existing consent cannot be read or validated.
pub fn status(root: &Path) -> Result<String, EngineError> {
    let status = status_snapshot(root)?;
    if status.grants.is_empty() {
        return Ok(format!(
            "Remote Embedding: not authorized\nRoot: {}",
            status.root.display()
        ));
    }
    let destinations = status
        .grants
        .iter()
        .map(|grant| format!("Model: {}\nEndpoint: {}", grant.model, grant.endpoint))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(format!(
        "Remote Embedding: authorized\nRoot: {}\nScope: workspace\n{destinations}",
        status.root.display()
    ))
}

/// Removes workspace consent. Repeated revocations are harmless.
///
/// # Errors
/// Returns an error when the authorization file cannot be removed or its deletion synced.
pub fn revoke(root: &Path) -> Result<String, EngineError> {
    let root = root_path(root)?;
    revoke_all(&root)?;
    Ok(format!(
        "Remote Embedding: not authorized\nRoot: {}",
        root.display()
    ))
}

/// Removes all workspace grants and reports how many records were removed.
/// Invalid consent can still be removed without a matching environment.
/// Returns `None` when removed consent could not be read or parsed to count records.
///
/// # Errors
/// Returns an error when authorization state cannot be removed or synced.
pub fn revoke_all(root: &Path) -> Result<Option<usize>, EngineError> {
    let root = root_path(root)?;
    let layout = WorkspaceLayout::new(root.join(".zvec-grep"))?;
    let path = layout.authorization_path();
    if !file_exists(path)? {
        return Ok(Some(0));
    }
    let _lock = crate::workspace::lock::try_acquire_file_lock(
        layout.authorization_lock_path(),
        crate::workspace::lock::LockMode::Exclusive,
        "authorization.revoke",
    )?;
    let count = match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<Vec<Grant>>(&bytes) {
            Ok(records) => Some(records.len()),
            // Explicit revocation remains the recovery path for malformed consent.
            Err(_) => None,
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Some(0)),
        // Revocation must also work when existing consent cannot be read.
        Err(_) => None,
    };
    match fs::remove_file(path) {
        Ok(()) => sync_directory(layout.storage_dir())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Some(0)),
        Err(e) => return Err(io(e)),
    }
    Ok(count)
}

fn approved_destination(
    root: &Path,
    model: &str,
    endpoint: &str,
    targets: &[IndexAuthorization],
) -> bool {
    targets
        .iter()
        .any(|target| target.root == root && target.model == model && target.endpoint == endpoint)
}

pub(crate) fn require_with_targets(
    root: &Path,
    model: &str,
    endpoint: &str,
    once: bool,
    targets: &[IndexAuthorization],
) -> Result<(), EngineError> {
    let root = fs::canonicalize(root).map_err(io)?;
    require(
        &root,
        model,
        endpoint,
        once || approved_destination(&root, model, endpoint, targets),
    )
}

pub(crate) fn require(
    root: &Path,
    model: &str,
    endpoint: &str,
    once: bool,
) -> Result<(), EngineError> {
    if once {
        return Ok(());
    }
    let root = fs::canonicalize(root).map_err(io)?;
    if read_grants(&root)?
        .iter()
        .any(|g| g.model == model && g.endpoint == endpoint)
    {
        return Ok(());
    }
    Err(EngineError::permission_denied(format!(
        "Remote embedding authorization required for {model} at {endpoint}. Run zg --auth grant \"{}\" --capability embedding --scope workspace --embedding {model} --endpoint \"{endpoint}\", or pass --allow-remote for this command only.",
        root.display()
    )))
}

#[cfg(test)]
mod tests;
