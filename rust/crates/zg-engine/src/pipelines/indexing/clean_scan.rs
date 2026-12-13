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

mod tree;
pub(crate) use tree::{invalidate, publish};
pub(super) use tree::{CheckResult, check, eligible, source_fingerprint};
#[cfg(test)]
use tree::*;

#[cfg(test)]
mod tests;
