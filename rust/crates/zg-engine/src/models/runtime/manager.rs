//! Process-level ownership and reuse of embedding model runtimes.

use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    fmt,
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use super::compute::ModelComputeRuntime;
use super::concurrency::{batch_concurrency, local_runtime_limit};
use crate::domain::{
    Content,
    model::{Device, EmbeddingModelInfo, EmbeddingResult, ModelConfig},
};
use crate::models::{
    backends::create_embedding_model,
    spi::{
        EmbeddingConcurrencyDefaults, EmbeddingModel, EmbeddingOptions, EmbeddingPrepareOptions,
        ModelError, ModelProgressReporter,
    },
};

type ModelFactory = dyn Fn(&str, ModelConfig, ModelComputeRuntime) -> Result<Arc<dyn EmbeddingModel>, ModelError>
    + Send
    + Sync;

/// Shared owner for model runtimes used by one `ZvecGrep` process instance.
#[derive(Clone)]
pub(crate) struct ModelRuntimeManager {
    inner: Arc<ManagerInner>,
}

struct ManagerInner {
    factory: Arc<ModelFactory>,
    compute_runtime: ModelComputeRuntime,
    state: Mutex<ManagerState>,
    policy: CachePolicy,
}

#[derive(Default)]
struct ManagerState {
    closed: bool,
    entries: HashMap<ModelRuntimeKey, CachedRuntime>,
    maintenance: Option<SyncSender<()>>,
}

#[derive(Clone, Copy)]
struct CachePolicy {
    idle_timeout: Duration,
    capacity: usize,
}

impl CachePolicy {
    /// Resident daemons can trade model warm-start latency for a smaller idle
    /// anonymous-RSS footprint. Invalid or out-of-range values keep defaults.
    fn from_overrides(idle_seconds: Option<&str>, capacity: Option<&str>) -> Self {
        let idle_seconds = idle_seconds
            .and_then(|value| value.trim().parse::<u64>().ok())
            .filter(|seconds| *seconds <= 86_400)
            .unwrap_or(15 * 60);
        let capacity = capacity
            .and_then(|value| value.trim().parse::<usize>().ok())
            .filter(|capacity| *capacity <= 16)
            .unwrap_or(1);
        Self {
            idle_timeout: Duration::from_secs(idle_seconds),
            capacity,
        }
    }
}

impl Default for CachePolicy {
    fn default() -> Self {
        let timeout = std::env::var("ZVEC_GREP_MODEL_IDLE_TIMEOUT_SECONDS").ok();
        let capacity = std::env::var("ZVEC_GREP_MODEL_CACHE_CAPACITY").ok();
        Self::from_overrides(timeout.as_deref(), capacity.as_deref())
    }
}

struct CachedRuntime {
    entry: Arc<ModelRuntimeEntry>,
    // Protected by the manager lock, together with lease acquisition and release.
    idle_since: Option<Instant>,
}

struct ModelRuntimeEntry {
    runtime: Arc<ModelRuntime>,
    leases: AtomicUsize,
}

struct ModelRuntime {
    model: Arc<dyn EmbeddingModel>,
    active_embeddings: AtomicUsize,
    // Native callers with the same budget share admission across all leases.
    batch_permits: Option<Arc<Semaphore>>,
}

/// Configuration that determines whether two callers may share one model.
pub(crate) struct ModelRuntimeRequest {
    reference: String,
    options: ModelConfig,
    embedding_concurrency: Option<usize>,
}

impl ModelRuntimeRequest {
    pub(crate) fn new(
        reference: impl Into<String>,
        options: ModelConfig,
        embedding_concurrency: Option<usize>,
    ) -> Self {
        Self {
            reference: reference.into(),
            options,
            embedding_concurrency,
        }
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct ModelRuntimeKey {
    reference: String,
    api_key_fingerprint: Option<u64>,
    endpoint: Option<String>,
    model_cache_dir: Option<PathBuf>,
    device: Option<Device>,
    local_limit: Option<usize>,
}

/// A counted handle to a shared model runtime.
pub(crate) struct ModelRuntimeLease {
    key: ModelRuntimeKey,
    entry: Arc<ModelRuntimeEntry>,
    manager: Weak<ManagerInner>,
    operation: Arc<OperationConcurrency>,
}

struct OperationConcurrency {
    limit: usize,
    permits: Arc<Semaphore>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ModelRuntimeSnapshot {
    pub(crate) cached_runtimes: usize,
    pub(crate) active_leases: usize,
    pub(crate) active_embeddings: usize,
}

mod operations;

#[cfg(test)]
mod tests;
