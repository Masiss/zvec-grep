use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use notify::{
    Config as NotifyConfig, Event, EventKind, PollWatcher, RecommendedWatcher, RecursiveMode,
    Watcher,
    event::{ModifyKind, RemoveKind, RenameMode},
};
use tokio::{
    sync::{Mutex, Notify, mpsc, oneshot},
    task::JoinHandle,
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use tracing::warn;

use crate::{
    HostError,
    api::{
        RootSpec, TaskControl, WatchRequest, WorkspaceChange, WorkspaceChangeBatch,
        WorkspaceWatchSessionPort, WorkspaceWatcherFactoryPort,
    },
    change_set::ChangeSet,
};

/// Low-cardinality watcher measurement; deliberately excludes filesystem identifiers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WatcherEvent {
    pub stage: &'static str,
    pub duration_ns: Option<u64>,
    pub counter: Option<(&'static str, u64)>,
}

/// Implementations must be nonblocking. Return false when an event cannot be accepted.
pub trait WatcherObserver: Send + Sync {
    fn try_record(&self, event: WatcherEvent) -> bool;
}

const DEFAULT_RAW_EVENT_CAPACITY: usize = 4_096;
const DEFAULT_BATCH_CAPACITY: usize = 16;

#[derive(Clone, Debug)]
pub struct NativeWatcherConfig {
    pub debounce: Duration,
    pub max_wait: Duration,
    pub reconcile_interval: Option<Duration>,
    pub resume_check_interval: Option<Duration>,
    pub resume_threshold: Duration,
    pub max_changed_paths: usize,
    pub raw_event_capacity: usize,
    pub batch_capacity: usize,
    /// Uses notify's polling backend when set; `None` selects the native backend.
    pub poll_interval: Option<Duration>,
}

impl Default for NativeWatcherConfig {
    fn default() -> Self {
        Self {
            debounce: Duration::from_millis(750),
            max_wait: Duration::from_secs(5),
            reconcile_interval: Some(Duration::from_hours(1)),
            resume_check_interval: Some(Duration::from_secs(30)),
            resume_threshold: Duration::from_secs(90),
            max_changed_paths: 1_000,
            raw_event_capacity: DEFAULT_RAW_EVENT_CAPACITY,
            batch_capacity: DEFAULT_BATCH_CAPACITY,
            poll_interval: None,
        }
    }
}

#[derive(Clone)]
pub struct NativeWatcherFactory {
    config: NativeWatcherConfig,
    observer: Option<Arc<dyn WatcherObserver>>,
}

impl NativeWatcherFactory {
    #[must_use]
    pub fn new() -> Self {
        Self {
            config: NativeWatcherConfig::default(),
            observer: None,
        }
    }

    #[must_use]
    pub fn with_config(mut self, config: NativeWatcherConfig) -> Self {
        self.config = config;
        self
    }

    #[must_use]
    pub fn with_observer(mut self, observer: Arc<dyn WatcherObserver>) -> Self {
        self.observer = Some(observer);
        self
    }
}

impl Default for NativeWatcherFactory {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl WorkspaceWatcherFactoryPort for NativeWatcherFactory {
    async fn watch(
        &self,
        request: &WatchRequest,
        control: &TaskControl,
    ) -> Result<Arc<dyn WorkspaceWatchSessionPort>, HostError> {
        check_control(control)?;
        let root = request.root.clone();
        if !root.path.is_absolute() {
            return Err(HostError::invalid_argument(format!(
                "watch root must be absolute: {}",
                root.path.display()
            )));
        }
        let metadata = fs::metadata(&root.path).map_err(|error| {
            HostError::invalid_argument(format!(
                "watch root {} could not be inspected: {error}",
                root.path.display()
            ))
        })?;
        if !metadata.is_file() && !metadata.is_dir() {
            return Err(HostError::invalid_argument(format!(
                "watch root {} must be a file or directory",
                root.path.display()
            )));
        }

        let config = normalize_config(self.config.clone());
        let (raw_sender, raw_receiver) = mpsc::channel(config.raw_event_capacity);
        let overflowed = Arc::new(AtomicBool::new(false));
        let overflow_notify = Arc::new(Notify::new());
        let watcher_root = root.clone();
        let watcher_sender = raw_sender.clone();
        let watcher_overflow = Arc::clone(&overflowed);
        let watcher_notify = Arc::clone(&overflow_notify);
        let root_is_file = metadata.is_file();
        let poll_interval = config.poll_interval;
        let initialization = tokio::task::spawn_blocking(move || {
            create_watcher(
                &watcher_root,
                root_is_file,
                &watcher_sender,
                &watcher_overflow,
                &watcher_notify,
                poll_interval,
            )
        });
        let (watcher, registration_error) = tokio::select! {
            () = control.cancellation.cancelled() => return Err(HostError::cancelled("watcher initialization was cancelled")),
            () = deadline_wait(control.deadline) => return Err(HostError::deadline_exceeded("watcher initialization exceeded its deadline")),
            result = initialization => match result.map_err(watcher_error)? {
                Ok(watcher) => (Some(watcher), None),
                Err(error) => {
                    warn!(%error, "native watcher initialization failed; retrying in background");
                    (None, Some(error.to_string()))
                }
            },
        };
        let (batch_sender, batch_receiver) = mpsc::channel(config.batch_capacity);
        let close = CancellationToken::new();
        let (flush_sender, flush_receiver) = mpsc::channel(1);
        let task = tokio::spawn(watch_loop(WatchLoop {
            flush_receiver,
            root,
            root_is_file: metadata.is_file(),
            config,
            watcher,
            registration_error,
            raw_sender,
            raw_receiver,
            overflowed,
            overflow_notify,
            batch_sender,
            observer: self.observer.clone(),
            close: close.clone(),
        }));
        Ok(Arc::new(NativeWatchSession {
            receiver: Mutex::new(batch_receiver),
            flush_sender,
            close,
            task: StdMutex::new(Some(task)),
        }))
    }
}

#[derive(Debug)]
struct NativeWatchSession {
    flush_sender: mpsc::Sender<FlushRequest>,
    receiver: Mutex<mpsc::Receiver<WorkspaceChangeBatch>>,
    close: CancellationToken,
    task: StdMutex<Option<JoinHandle<()>>>,
}

#[derive(Debug)]
struct FlushRequest {
    reconcile: bool,
    acknowledge: oneshot::Sender<Result<(), HostError>>,
}

impl Drop for NativeWatchSession {
    fn drop(&mut self) {
        self.close.cancel();
        if let Ok(mut task) = self.task.lock()
            && let Some(task) = task.take()
        {
            task.abort();
        }
    }
}

impl NativeWatchSession {
    async fn flush_changes(&self, reconcile: bool) -> Result<(), HostError> {
        let (sender, receiver) = oneshot::channel();
        self.flush_sender
            .send(FlushRequest {
                reconcile,
                acknowledge: sender,
            })
            .await
            .map_err(|_| HostError::resource_closed("workspace watcher has stopped"))?;
        receiver
            .await
            .map_err(|_| HostError::resource_closed("workspace watcher flush was interrupted"))?
    }
}

#[async_trait]
impl WorkspaceWatchSessionPort for NativeWatchSession {
    async fn flush(&self) -> Result<(), HostError> {
        self.flush_changes(true).await
    }

    async fn flush_pending(&self) -> Result<(), HostError> {
        self.flush_changes(false).await
    }

    async fn next_changes(&self, control: &TaskControl) -> Result<WorkspaceChangeBatch, HostError> {
        check_control(control)?;
        if self.close.is_cancelled() {
            return Err(HostError::resource_closed(
                "workspace watch session has been closed",
            ));
        }
        let mut receiver = self.receiver.lock().await;
        tokio::select! {
            () = self.close.cancelled() => Err(HostError::resource_closed(
                "workspace watch session has been closed",
            )),
            () = control.cancellation.cancelled() => Err(HostError::cancelled(
                "waiting for workspace changes was cancelled",
            )),
            () = deadline_wait(control.deadline) => Err(HostError::deadline_exceeded(
                "waiting for workspace changes exceeded its deadline",
            )),
            batch = receiver.recv() => batch.ok_or_else(|| HostError::resource_closed(
                "workspace watch session is no longer available",
            )),
        }
    }

    async fn close(&self) -> Result<(), HostError> {
        self.close.cancel();
        let task = lock_task(&self.task).take();
        if let Some(task) = task {
            task.await.map_err(|error| {
                HostError::internal(format!("native watcher task failed: {error}"))
            })?;
        }
        Ok(())
    }
}

mod planning;
use planning::*;
mod watch_loop;
use watch_loop::*;

#[cfg(test)]
mod tests;

