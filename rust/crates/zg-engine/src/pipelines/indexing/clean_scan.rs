//! Conservative clean-scan cache. Every accepted hit re-hashes all source and
//! selected storage bytes; uncertain files or hints simply disable the hit.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use tokio_util::sync::CancellationToken;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    EngineError, EngineResult,
    api::index::IndexOptions,
    domain::Workspace,
    utils::{atomic_write, open_regular_file, sync_directory},
};

const FILE_NAME: &str = "clean-scan.json";
const VERSION: u32 = 1;
const MAX_HINT_BYTES: u64 = 4096;
const MAX_TREE_ENTRIES: usize = 20_000;
const MAX_TREE_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TREE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy)]
struct SealLimits {
    entries: usize,
    file_bytes: u64,
    total_bytes: u64,
}

const DEFAULT_SEAL_LIMITS: SealLimits = SealLimits {
    entries: MAX_TREE_ENTRIES,
    file_bytes: MAX_TREE_FILE_BYTES,
    total_bytes: MAX_TREE_BYTES,
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    source: String,
    storage: String,
    settings: String,
}

fn path(home: &Path) -> PathBuf {
    home.join(FILE_NAME)
}

fn digest(bytes: &[u8]) -> String {
    let mut hash = Sha256::new();
    hash.update(bytes);
    hex::encode(hash.finalize())
}

fn settings_fingerprint(options: &IndexOptions, workspace: &Workspace) -> EngineResult<String> {
    let env_value = |name| std::env::var_os(name).map(|value| value.to_string_lossy().into_owned());
    let mut normalized_options = options.clone();
    // The service resolves an omitted concurrency value before indexing; it is
    // represented by the environment variables below in both pre/post seals.
    normalized_options.embedding_concurrency = None;
    let settings = serde_json::to_vec(&(
        normalized_options,
        workspace.scan(),
        workspace.index_version(),
        workspace.storage_generation(),
        workspace.index(),
        env_value("ZVEC_GREP_EMBEDDING_CONCURRENCY"),
        env_value("ZVEC_GREP_LLAMA_CPP_EMBEDDING_CONCURRENCY"),
        env_value("ZVEC_GREP_MODEL_COMPUTE_THREADS"),
        env_value("ZVEC_GREP_EMBEDDING"),
        env_value("ZVEC_GREP_MODEL_CACHE_CAPACITY"),
        env_value("ZVEC_GREP_MODEL_IDLE_TIMEOUT_SECONDS"),
        std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .ok(),
    ))
    .map_err(|error| {
        EngineError::internal(format!("cannot fingerprint clean-scan settings: {error}"))
    })?;
    Ok(digest(&settings))
}

fn feed_path(hash: &mut Sha256, root: &Path, entry: &Path) -> EngineResult<()> {
    let relative = entry
        .strip_prefix(root)
        .map_err(|error| EngineError::internal(format!("clean-scan path escaped root: {error}")))?;
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        relative.as_os_str().as_bytes()
    };
    #[cfg(not(unix))]
    let bytes = relative.to_string_lossy().into_owned();
    #[cfg(not(unix))]
    let bytes = bytes.as_bytes();
    hash.update(u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_le_bytes());
    hash.update(bytes);
    Ok(())
}

fn check_cancelled(signal: Option<&CancellationToken>) -> EngineResult<()> {
    if signal.is_some_and(CancellationToken::is_cancelled) {
        return Err(EngineError::cancelled(
            "clean-scan verification was cancelled",
        ));
    }
    Ok(())
}

fn budget_exceeded() -> EngineError {
    EngineError::storage_failure("clean-scan seal exceeds its bounded cache budget")
}

fn tree_entries(
    root: &Path,
    excluded: Option<&Path>,
    exclude_health_record: bool,
    limits: SealLimits,
    signal: Option<&CancellationToken>,
) -> EngineResult<Vec<(PathBuf, fs::Metadata)>> {
    let mut entries = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    let mut total_bytes = 0_u64;
    while let Some(directory) = pending.pop() {
        check_cancelled(signal)?;
        let read_dir = fs::read_dir(&directory).map_err(|error| {
            EngineError::from_io(
                format!(
                    "cannot scan clean-scan directory {}: {error}",
                    directory.display()
                ),
                &error,
            )
        })?;
        let mut children = Vec::new();
        for child in read_dir {
            check_cancelled(signal)?;
            let entry = child
                .map_err(|error| {
                    EngineError::from_io("cannot enumerate clean-scan directory", &error)
                })?
                .path();
            let is_health_record = exclude_health_record
                && entry
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name == crate::storage::health::FILE_NAME
                            || name == crate::storage::health::TEMP_FILE_NAME
                    });
            if excluded.is_some_and(|excluded| entry == excluded) || is_health_record {
                // This receipt describes the native index tree, but is metadata
                // about that tree rather than an index mutation itself.
                continue;
            }
            if entries.len().saturating_add(children.len()) >= limits.entries {
                return Err(budget_exceeded());
            }
            let metadata = fs::symlink_metadata(&entry).map_err(|error| {
                EngineError::from_io(
                    format!(
                        "cannot inspect clean-scan entry {}: {error}",
                        entry.display()
                    ),
                    &error,
                )
            })?;
            if metadata.is_file() {
                if metadata.len() > limits.file_bytes {
                    return Err(budget_exceeded());
                }
                total_bytes = total_bytes
                    .checked_add(metadata.len())
                    .filter(|total| *total <= limits.total_bytes)
                    .ok_or_else(budget_exceeded)?;
            }
            children.push((entry, metadata));
        }
        children.sort_by(|left, right| left.0.cmp(&right.0));
        for (entry, metadata) in children {
            if metadata.is_dir() {
                pending.push(entry.clone());
            }
            entries.push((entry, metadata));
        }
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(entries)
}

fn same_file(left: &fs::Metadata, right: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        left.dev() == right.dev()
            && left.ino() == right.ino()
            && left.len() == right.len()
            && left.mtime() == right.mtime()
            && left.mtime_nsec() == right.mtime_nsec()
            && left.ctime() == right.ctime()
            && left.ctime_nsec() == right.ctime_nsec()
    }
    #[cfg(not(unix))]
    {
        left.len() == right.len() && left.modified().ok() == right.modified().ok()
    }
}

fn hash_metadata(hash: &mut Sha256, metadata: &fs::Metadata) -> EngineResult<()> {
    use std::time::UNIX_EPOCH;

    hash.update(metadata.len().to_le_bytes());
    let modified = metadata.modified().map_err(|error| {
        EngineError::from_io("cannot read clean-scan modification time", &error)
    })?;
    let modified = modified.duration_since(UNIX_EPOCH).map_err(|error| {
        EngineError::internal(format!(
            "clean-scan modification time predates epoch: {error}"
        ))
    })?;
    hash.update(modified.as_secs().to_le_bytes());
    hash.update(modified.subsec_nanos().to_le_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        hash.update(metadata.dev().to_le_bytes());
        hash.update(metadata.ino().to_le_bytes());
        hash.update(metadata.ctime().to_le_bytes());
        hash.update(metadata.ctime_nsec().to_le_bytes());
    }
    Ok(())
}

#[cfg(test)]
fn hash_tree(root: &Path, excluded: Option<&Path>, allow_symlinks: bool) -> EngineResult<String> {
    hash_tree_with_limits(root, excluded, allow_symlinks, DEFAULT_SEAL_LIMITS, None)
}

fn hash_regular_file(
    hash: &mut Sha256,
    entry: &Path,
    metadata: &fs::Metadata,
    limits: SealLimits,
    bytes_read: &mut u64,
    signal: Option<&CancellationToken>,
) -> EngineResult<()> {
    let file = open_regular_file(entry)
        .map_err(|error| EngineError::from_io("cannot open clean-scan file", &error))?;
    let before = file
        .metadata()
        .map_err(|error| EngineError::from_io("cannot stat clean-scan file", &error))?;
    if !same_file(&before, metadata) {
        return Err(EngineError::storage_failure(
            "clean-scan file identity changed while opening",
        ));
    }
    let mut limited = (&file).take(metadata.len());
    let mut file_bytes = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024].into_boxed_slice();
    loop {
        check_cancelled(signal)?;
        let remaining_file = metadata.len().saturating_sub(file_bytes);
        let remaining_total = limits.total_bytes.saturating_sub(*bytes_read);
        let request_bytes = remaining_file.min(remaining_total);
        if request_bytes == 0 {
            break;
        }
        let buffer_len = u64::try_from(buffer.len()).unwrap_or(u64::MAX);
        let request = usize::try_from(request_bytes.min(buffer_len)).unwrap_or(buffer.len());
        let count = limited
            .read(&mut buffer[..request])
            .map_err(|error| EngineError::from_io("cannot hash clean-scan file", &error))?;
        if count == 0 {
            break;
        }
        let count_u64 = u64::try_from(count).unwrap_or(u64::MAX);
        file_bytes = file_bytes.saturating_add(count_u64);
        *bytes_read = bytes_read.saturating_add(count_u64);
        hash.update(&buffer[..count]);
    }
    if file_bytes != metadata.len() {
        return Err(budget_exceeded());
    }
    let after = file
        .metadata()
        .map_err(|error| EngineError::from_io("cannot restat clean-scan file", &error))?;
    if !same_file(&before, &after) {
        return Err(EngineError::storage_failure(
            "clean-scan file changed while hashing",
        ));
    }
    Ok(())
}

fn hash_tree_with_limits(
    root: &Path,
    excluded: Option<&Path>,
    allow_symlinks: bool,
    limits: SealLimits,
    signal: Option<&CancellationToken>,
) -> EngineResult<String> {
    check_cancelled(signal)?;
    let root_meta = fs::symlink_metadata(root).map_err(|error| {
        EngineError::from_io(
            format!("cannot inspect clean-scan root {}: {error}", root.display()),
            &error,
        )
    })?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(EngineError::storage_failure(
            "clean-scan root is not a regular directory",
        ));
    }
    let entries = tree_entries(root, excluded, !allow_symlinks, limits, signal)?;
    let mut hash = Sha256::new();
    hash.update(b"tree-root");
    if allow_symlinks {
        hash_metadata(&mut hash, &root_meta)?;
    } else {
        // For native storage, direct children are enumerated and fingerprinted
        // below. Root directory timestamps change when the out-of-band health
        // receipt is created, so they are not part of the storage-content seal.
        hash.update(b"native-storage-root");
    }
    let mut bytes_read = 0_u64;
    for (entry, metadata) in entries {
        check_cancelled(signal)?;
        let kind = metadata.file_type();
        feed_path(&mut hash, root, &entry)?;
        hash_metadata(&mut hash, &metadata)?;
        if kind.is_symlink() {
            if !allow_symlinks {
                return Err(EngineError::storage_failure(
                    "symlink in selected storage prevents a clean-scan seal",
                ));
            }
            hash.update(b"symlink");
            let target = fs::read_link(&entry)
                .map_err(|error| EngineError::from_io("cannot read clean-scan symlink", &error))?;
            #[cfg(unix)]
            let target_bytes = {
                use std::os::unix::ffi::OsStrExt;
                target.as_os_str().as_bytes()
            };
            #[cfg(not(unix))]
            let target_bytes = target.to_string_lossy().into_owned();
            #[cfg(not(unix))]
            let target_bytes = target_bytes.as_bytes();
            hash.update(
                u64::try_from(target_bytes.len())
                    .unwrap_or(u64::MAX)
                    .to_le_bytes(),
            );
            hash.update(target_bytes);
        } else if kind.is_dir() {
            hash.update(b"directory");
        } else if kind.is_file() {
            hash.update(b"file");
            hash_regular_file(
                &mut hash,
                &entry,
                &metadata,
                limits,
                &mut bytes_read,
                signal,
            )?;
        } else {
            return Err(EngineError::storage_failure(
                "unsupported special file in clean-scan tree",
            ));
        }
    }
    Ok(hex::encode(hash.finalize()))
}

fn read(home: &Path) -> Option<Snapshot> {
    let target = path(home);
    let metadata = fs::symlink_metadata(&target).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > MAX_HINT_BYTES {
        return None;
    }
    let file = open_regular_file(&target).ok()?;
    let opened_metadata = file.metadata().ok()?;
    if opened_metadata.len() > MAX_HINT_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_HINT_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > usize::try_from(MAX_HINT_BYTES).ok()? {
        return None;
    }
    let snapshot: Snapshot = serde_json::from_slice(&bytes).ok()?;
    (snapshot.version == VERSION).then_some(snapshot)
}

/// Why the clean-scan fast path is not applicable to a run. One variant per
/// disqualifying condition in [`eligible`], in the order they are checked:
/// the first failing condition is the reported reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CleanScanIneligibility {
    /// The platform cannot run the clean-scan comparison.
    UnsupportedPlatform,
    /// The run rebuilds from empty storage.
    RebuildRequested,
    /// The run resets saved scan rules.
    ResetPathsRequested,
    /// The run carries explicit watcher changes.
    ExplicitChanges,
    /// The run changes the scan rules.
    CustomScanRules,
    /// The run selects an embedding model.
    EmbeddingConfigured,
    /// The run overrides embedding concurrency.
    EmbeddingConcurrencyConfigured,
    /// The run allows remote embedding.
    RemoteAllowed,
    /// The run authorizes remote destinations.
    AuthorizedRemoteDestinations,
    /// The run saves a remote API key.
    SavedApiKey,
    /// The run supplies a runtime-only API key.
    RuntimeApiKey,
    /// The run selects a remote endpoint.
    EndpointConfigured,
    /// The run updates the saved device preference.
    DeviceConfigured,
    /// The run supplies a runtime-only device override.
    RuntimeDeviceConfigured,
    /// The run updates the saved model cache directory.
    ModelCacheConfigured,
    /// The run supplies a runtime-only model cache override.
    RuntimeModelCacheConfigured,
}

/// Whether the clean-scan fast path may be trusted for a run, and if not, why.
/// `reason` is `None` exactly when `eligible` is `true`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CleanScanEligibility {
    pub(crate) eligible: bool,
    pub(crate) reason: Option<CleanScanIneligibility>,
}

impl CleanScanEligibility {
    const fn ineligible(reason: CleanScanIneligibility) -> Self {
        Self {
            eligible: false,
            reason: Some(reason),
        }
    }
}

/// The fast path is applicable only to a plain refresh: no per-run option set.
/// Conditions are checked in the order the previous boolean conjunction
/// evaluated them, and the first failure names the reason, so the decision
/// itself is unchanged.
pub(crate) fn eligible(options: &IndexOptions) -> CleanScanEligibility {
    use CleanScanIneligibility::*;
    if !cfg!(all(
        unix,
        not(any(target_os = "espidf", target_os = "horizon"))
    )) {
        return CleanScanEligibility::ineligible(UnsupportedPlatform);
    }
    if options.rebuild {
        return CleanScanEligibility::ineligible(RebuildRequested);
    }
    if options.reset_paths {
        return CleanScanEligibility::ineligible(ResetPathsRequested);
    }
    if !options.changes.is_empty() {
        return CleanScanEligibility::ineligible(ExplicitChanges);
    }
    if options.scan != crate::api::index::options::ScanRulesUpdate::default() {
        return CleanScanEligibility::ineligible(CustomScanRules);
    }
    if options.embedding.is_some() {
        return CleanScanEligibility::ineligible(EmbeddingConfigured);
    }
    if options.embedding_concurrency.is_some() {
        return CleanScanEligibility::ineligible(EmbeddingConcurrencyConfigured);
    }
    if options.allow_remote {
        return CleanScanEligibility::ineligible(RemoteAllowed);
    }
    if !options.authorized_remote.is_empty() {
        return CleanScanEligibility::ineligible(AuthorizedRemoteDestinations);
    }
    if options.api_key.is_some() {
        return CleanScanEligibility::ineligible(SavedApiKey);
    }
    if options.runtime_api_key.is_some() {
        return CleanScanEligibility::ineligible(RuntimeApiKey);
    }
    if options.endpoint.is_some() {
        return CleanScanEligibility::ineligible(EndpointConfigured);
    }
    if options.device.is_some() {
        return CleanScanEligibility::ineligible(DeviceConfigured);
    }
    if options.runtime_device.is_some() {
        return CleanScanEligibility::ineligible(RuntimeDeviceConfigured);
    }
    if options.model_cache.is_some() {
        return CleanScanEligibility::ineligible(ModelCacheConfigured);
    }
    if options.runtime_model_cache.is_some() {
        return CleanScanEligibility::ineligible(RuntimeModelCacheConfigured);
    }
    CleanScanEligibility {
        eligible: true,
        reason: None,
    }
}

fn optional_tree_hash(
    root: &Path,
    excluded: Option<&Path>,
    allow_symlinks: bool,
    signal: Option<&CancellationToken>,
) -> EngineResult<Option<String>> {
    optional_tree_hash_with_limits(root, excluded, allow_symlinks, DEFAULT_SEAL_LIMITS, signal)
}

fn optional_tree_hash_with_limits(
    root: &Path,
    excluded: Option<&Path>,
    allow_symlinks: bool,
    limits: SealLimits,
    signal: Option<&CancellationToken>,
) -> EngineResult<Option<String>> {
    match hash_tree_with_limits(root, excluded, allow_symlinks, limits, signal) {
        Ok(hash) => {
            check_cancelled(signal)?;
            Ok(Some(hash))
        }
        Err(error) if error.code() == EngineError::CANCELLED => Err(error),
        Err(_) => Ok(None),
    }
}

pub(crate) enum CheckResult {
    MissBeforeSource,
    MissAfterSource(Option<String>),
    Hit,
}

pub(crate) fn check(
    home: &Path,
    source_root: &Path,
    storage_root: &Path,
    workspace: &Workspace,
    options: &IndexOptions,
    signal: Option<&CancellationToken>,
) -> EngineResult<CheckResult> {
    check_cancelled(signal)?;
    let Some(snapshot) = read(home) else {
        check_cancelled(signal)?;
        return Ok(CheckResult::MissBeforeSource);
    };
    let Ok(settings) = settings_fingerprint(options, workspace) else {
        check_cancelled(signal)?;
        return Ok(CheckResult::MissBeforeSource);
    };
    check_cancelled(signal)?;
    if snapshot.settings != settings {
        return Ok(CheckResult::MissBeforeSource);
    }
    let Some(source) = optional_tree_hash(source_root, Some(home), true, signal)? else {
        return Ok(CheckResult::MissAfterSource(None));
    };
    if snapshot.source != source {
        return Ok(CheckResult::MissAfterSource(Some(source)));
    }
    let Some(storage) = optional_tree_hash(storage_root, None, false, signal)? else {
        return Ok(CheckResult::MissAfterSource(Some(source)));
    };
    check_cancelled(signal)?;
    if snapshot.storage == storage {
        Ok(CheckResult::Hit)
    } else {
        Ok(CheckResult::MissAfterSource(Some(source)))
    }
}

pub(crate) fn source_fingerprint(
    source_root: &Path,
    home: &Path,
    signal: Option<&CancellationToken>,
) -> EngineResult<Option<String>> {
    optional_tree_hash(source_root, Some(home), true, signal)
}

pub(crate) fn invalidate(home: &Path) {
    let target = path(home);
    if fs::remove_file(&target).is_ok() {
        let _ = sync_directory(home);
    }
}

pub(crate) fn publish(
    home: &Path,
    source_root: &Path,
    storage_root: &Path,
    workspace: &Workspace,
    options: &IndexOptions,
    source_before_index: Option<&str>,
    signal: Option<&CancellationToken>,
) {
    let Some(source_before_index) = source_before_index else {
        return;
    };
    let Ok(Some(source)) = optional_tree_hash(source_root, Some(home), true, signal) else {
        return;
    };
    if source != source_before_index {
        return;
    }
    let Ok(Some(storage)) = optional_tree_hash(storage_root, None, false, signal) else {
        return;
    };
    let Ok(settings) = settings_fingerprint(options, workspace) else {
        return;
    };
    if check_cancelled(signal).is_err() {
        return;
    }
    let snapshot = Snapshot {
        version: VERSION,
        source,
        storage,
        settings,
    };
    let Ok(bytes) = serde_json::to_vec(&snapshot) else {
        return;
    };
    if atomic_write(&path(home), &bytes).is_ok() {
        let _ = sync_directory(home);
    }
}

#[cfg(test)]
mod tests;
