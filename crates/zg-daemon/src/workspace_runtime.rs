//! Resident workspace runtimes and native watcher orchestration.

use std::{
    collections::HashMap,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use thiserror::Error;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use zg_engine::{
    EngineError, ZvecGrep,
    api::{
        index::{IndexOptions, IndexResult},
        info::{InfoOptions, InfoResult},
    },
};
use zg_host_native::{HostError, WorkspaceWatcherFactoryPort};

use crate::job_scheduler::{
    IndexExecutor, IndexJobScheduler, IndexJobSnapshot, SchedulerConfig, SchedulerError,
    SchedulerLaneLimits, SchedulerSnapshot,
};

mod adapters;
mod completions;
mod freshness;
mod helpers;
mod indexing;
mod inspection;
mod lifecycle;
mod observability;
mod operations;
mod search;
mod status;
mod watcher;

#[cfg(test)]
use crate::job_scheduler::JobState;
use adapters::{EngineWatcherFactory, ZvecGrepIndexExecutor};
use completions::DetachedCompletion;
use freshness::{Freshness, SearchFreshness};
use helpers::{canonical_root, index_template, lock, map_host_error};
#[cfg(test)]
use search::{set_search_freshness, wait_for_search_refresh};
use status::{CachedIndexStatus, StatusFlight};
use watcher::WatcherHandle;
use zg_engine::api::index::options::{ScanRulesUpdate, WorkspaceChange as IndexChange};

#[derive(Clone)]
pub(crate) struct WorkspaceRuntimeManager {
    inner: Arc<RuntimeManagerInner>,
}

struct RuntimeManagerInner {
    executor: Arc<dyn IndexExecutor>,
    scheduler: IndexJobScheduler,
    watcher_factory: Arc<dyn WorkspaceWatcherFactoryPort>,
    runtimes: Mutex<HashMap<PathBuf, Arc<WorkspaceRuntime>>>,
    shutdown: CancellationToken,
    closed: AtomicBool,
    idle_ttl: Option<std::time::Duration>,
    maintenance: Mutex<Option<JoinHandle<()>>>,
    detached_completions: Mutex<HashMap<uuid::Uuid, Arc<DetachedCompletion>>>,
}

struct WorkspaceRuntime {
    lifecycle: Mutex<RuntimeLifecycle>,
    canonical_root: PathBuf,
    index_template: Mutex<IndexOptions>,
    pending_watcher_configuration: Mutex<Option<(uuid::Uuid, IndexOptions)>>,
    index_status: Mutex<CachedIndexStatus>,
    status_flight: StatusFlight,
    watcher: tokio::sync::Mutex<Option<WatcherHandle>>,
    watcher_active: AtomicBool,
    dirty_revision: AtomicU64,
    indexed_revision: AtomicU64,
    freshness: Mutex<Freshness>,
    refresh: tokio::sync::Mutex<()>,
}

impl WorkspaceRuntime {
    fn invalidate_status(&self) {
        lock(&self.index_status).invalidate();
    }
}

pub(in crate::workspace_runtime) struct RuntimeLifecycle {
    last_used: Instant,
    active: usize,
    retired: bool,
}

impl Default for RuntimeLifecycle {
    fn default() -> Self {
        Self {
            last_used: Instant::now(),
            active: 0,
            retired: false,
        }
    }
}

/// An admitted operation protects its runtime until completion or cancellation.
pub(in crate::workspace_runtime) struct RuntimeActivity {
    runtime: Arc<WorkspaceRuntime>,
    foreground: bool,
}

impl RuntimeActivity {
    pub(in crate::workspace_runtime) fn continuation(&self) -> Self {
        lock(&self.runtime.lifecycle).active += 1;
        Self {
            runtime: Arc::clone(&self.runtime),
            foreground: false,
        }
    }

    pub(in crate::workspace_runtime) fn begin(
        runtime: &Arc<WorkspaceRuntime>,
        foreground: bool,
    ) -> Option<Self> {
        let mut state = lock(&runtime.lifecycle);
        if state.retired {
            return None;
        }
        state.active += 1;
        if foreground {
            state.last_used = Instant::now();
        }
        Some(Self {
            runtime: Arc::clone(runtime),
            foreground,
        })
    }
}

impl Deref for RuntimeActivity {
    type Target = Arc<WorkspaceRuntime>;

    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}

impl Drop for RuntimeActivity {
    fn drop(&mut self) {
        let mut state = lock(&self.runtime.lifecycle);
        state.active -= 1;
        if self.foreground {
            state.last_used = Instant::now();
        }
    }
}

impl WorkspaceRuntime {
    pub(in crate::workspace_runtime) fn retire(&self) {
        lock(&self.lifecycle).retired = true;
    }

    pub(in crate::workspace_runtime) fn is_retired(&self) -> bool {
        lock(&self.lifecycle).retired
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RuntimeIndexSubmission {
    pub job: IndexJobSnapshot,
    pub reused: bool,
    pub result: Option<IndexResult>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct RuntimeManagerSnapshot {
    pub active_runtimes: usize,
    pub jobs: SchedulerSnapshot,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct WorkspaceRuntimeSnapshot {
    pub watcher_active: bool,
    pub dirty_revision: u64,
    pub indexed_revision: u64,
}

#[derive(Debug, Error)]
pub(crate) enum WorkspaceRuntimeError {
    #[error(transparent)]
    Scheduler(#[from] SchedulerError),
    #[error("workspace watcher failed: {0}")]
    Watcher(#[from] HostError),
    #[error(transparent)]
    Engine(#[from] EngineError),
}

impl WorkspaceRuntimeError {
    pub(crate) fn into_engine_error(self) -> EngineError {
        match self {
            Self::Scheduler(SchedulerError::Closed) => {
                EngineError::resource_closed("daemon index scheduler has been closed")
            }
            Self::Scheduler(SchedulerError::QueueFull) => {
                EngineError::resource_busy("daemon index queue is full")
            }
            Self::Scheduler(SchedulerError::UnknownJob(id)) => {
                EngineError::internal(format!("daemon index job {id} disappeared"))
            }
            Self::Watcher(error) => map_host_error(error),
            Self::Engine(error) => error,
        }
    }
}

impl WorkspaceRuntimeManager {
    #[cfg(test)]
    pub(crate) fn native(engine: Arc<ZvecGrep>) -> Self {
        Self::new_with_idle_ttl(
            Arc::new(ZvecGrepIndexExecutor {
                engine: Arc::clone(&engine),
            }),
            Arc::new(EngineWatcherFactory { engine }),
            SchedulerConfig::default(),
            Some(Self::DEFAULT_IDLE_TTL),
        )
    }

    pub(crate) fn native_with_idle_ttl(
        engine: Arc<ZvecGrep>,
        idle_ttl: Option<std::time::Duration>,
        options: zg_engine::config::DaemonSchedulerOptions,
    ) -> Self {
        let scheduler = SchedulerConfig {
            concurrency: options
                .manual_concurrency
                .saturating_add(options.watch_concurrency),
            queue_capacity: options.queue_capacity,
        };
        Self::new_with_idle_ttl_and_lanes(
            Arc::new(ZvecGrepIndexExecutor {
                engine: Arc::clone(&engine),
            }),
            Arc::new(EngineWatcherFactory { engine }),
            scheduler,
            SchedulerLaneLimits {
                manual_concurrency: options.manual_concurrency,
                watch_concurrency: options.watch_concurrency,
            },
            idle_ttl,
        )
    }

    #[cfg(test)]
    pub(crate) fn new(
        executor: Arc<dyn IndexExecutor>,
        watcher_factory: Arc<dyn WorkspaceWatcherFactoryPort>,
        scheduler_config: SchedulerConfig,
    ) -> Self {
        Self::new_with_idle_ttl(
            executor,
            watcher_factory,
            scheduler_config,
            Some(Self::DEFAULT_IDLE_TTL),
        )
    }

    #[cfg(test)]
    pub(crate) fn new_with_idle_ttl(
        executor: Arc<dyn IndexExecutor>,
        watcher_factory: Arc<dyn WorkspaceWatcherFactoryPort>,
        scheduler_config: SchedulerConfig,
        idle_ttl: Option<std::time::Duration>,
    ) -> Self {
        Self::new_with_idle_ttl_and_lanes(
            executor,
            watcher_factory,
            scheduler_config,
            SchedulerLaneLimits::default(),
            idle_ttl,
        )
    }

    fn new_with_idle_ttl_and_lanes(
        executor: Arc<dyn IndexExecutor>,
        watcher_factory: Arc<dyn WorkspaceWatcherFactoryPort>,
        scheduler_config: SchedulerConfig,
        lanes: SchedulerLaneLimits,
        idle_ttl: Option<std::time::Duration>,
    ) -> Self {
        Self {
            inner: Arc::new(RuntimeManagerInner {
                scheduler: IndexJobScheduler::new_with_lanes(
                    Arc::clone(&executor),
                    scheduler_config,
                    lanes,
                ),
                executor,
                watcher_factory,
                runtimes: Mutex::new(HashMap::new()),
                shutdown: CancellationToken::new(),
                closed: AtomicBool::new(false),
                idle_ttl,
                maintenance: Mutex::new(None),
                detached_completions: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub(crate) async fn drop_index(
        &self,
        mut options: InfoOptions,
    ) -> Result<bool, WorkspaceRuntimeError> {
        let canonical_root = canonical_root(options.root.as_deref())?;
        options.root = Some(canonical_root.clone());
        let _activity = self.existing_activity(Some(&canonical_root))?;
        self.invalidate_status(&canonical_root);
        self.stop_watching(&canonical_root).await?;
        self.inner.scheduler.cancel_root(&canonical_root);
        self.inner
            .scheduler
            .wait_for_root_idle(&canonical_root)
            .await;
        let removed = self.inner.executor.drop_index(options).await?;
        let retired = {
            let mut runtimes = lock(&self.inner.runtimes);
            let runtime = runtimes.remove(&canonical_root);
            if let Some(runtime) = &runtime {
                runtime.retire();
            }
            self.inner.scheduler.forget_root(&canonical_root);
            runtime
        };
        if let Some(runtime) = retired {
            Self::close_watcher(&runtime).await?;
        }
        Ok(removed)
    }

    pub(crate) async fn shutdown_all(&self) -> Result<(), WorkspaceRuntimeError> {
        self.inner.closed.store(true, Ordering::Release);
        self.inner.shutdown.cancel();
        let maintenance = lock(&self.inner.maintenance).take();
        if let Some(maintenance) = maintenance {
            let _ = maintenance.await;
        }
        let roots = lock(&self.inner.runtimes)
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let mut first_error = None;
        for root in roots {
            if let Err(error) = self.stop_watching(&root).await
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        self.inner.scheduler.shutdown().await;
        lock(&self.inner.runtimes).clear();
        if let Some(error) = first_error {
            Err(error)
        } else {
            Ok(())
        }
    }

    fn runtime(
        &self,
        canonical_root: PathBuf,
        options: &IndexOptions,
    ) -> Result<RuntimeActivity, EngineError> {
        let mut runtimes = lock(&self.inner.runtimes);
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(EngineError::resource_closed(
                "workspace runtimes have been closed",
            ));
        }
        let runtime = runtimes.entry(canonical_root.clone()).or_insert_with(|| {
            let template = index_template(options);
            Arc::new(WorkspaceRuntime {
                lifecycle: Mutex::new(RuntimeLifecycle::default()),
                canonical_root,
                index_template: Mutex::new(template),
                pending_watcher_configuration: Mutex::new(None),
                index_status: Mutex::new(CachedIndexStatus::default()),
                status_flight: StatusFlight::new(),
                watcher: tokio::sync::Mutex::new(None),
                watcher_active: AtomicBool::new(false),
                dirty_revision: AtomicU64::new(1),
                indexed_revision: AtomicU64::new(0),
                freshness: Mutex::new(Freshness::default()),
                refresh: tokio::sync::Mutex::new(()),
            })
        });
        let activity = RuntimeActivity::begin(runtime, true)
            .ok_or_else(|| EngineError::resource_busy("workspace runtime is retiring"))?;
        drop(runtimes);
        self.start_maintenance();
        Ok(activity)
    }

    fn existing_activity(
        &self,
        root: Option<&Path>,
    ) -> Result<Option<RuntimeActivity>, EngineError> {
        let root = canonical_root(root).map_err(WorkspaceRuntimeError::into_engine_error)?;
        let runtimes = lock(&self.inner.runtimes);
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(EngineError::resource_closed(
                "workspace runtimes have been closed",
            ));
        }
        // Queries may name a subdirectory or a symlink to an active workspace.
        Ok(runtimes
            .iter()
            .filter(|(candidate, _)| root.starts_with(candidate))
            .max_by_key(|(candidate, _)| candidate.components().count())
            .and_then(|(_, runtime)| RuntimeActivity::begin(runtime, true)))
    }
}

impl Drop for RuntimeManagerInner {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

#[cfg(test)]
mod tests;
