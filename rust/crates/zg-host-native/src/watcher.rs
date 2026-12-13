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

struct WatchLoop {
    flush_receiver: mpsc::Receiver<FlushRequest>,
    root: RootSpec,
    root_is_file: bool,
    config: NativeWatcherConfig,
    watcher: Option<NativeWatcher>,
    registration_error: Option<String>,
    raw_sender: mpsc::Sender<notify::Result<Event>>,
    raw_receiver: mpsc::Receiver<notify::Result<Event>>,
    overflowed: Arc<AtomicBool>,
    overflow_notify: Arc<Notify>,
    batch_sender: mpsc::Sender<WorkspaceChangeBatch>,
    observer: Option<Arc<dyn WatcherObserver>>,
    close: CancellationToken,
}

#[allow(clippy::too_many_lines)]
async fn watch_loop(mut state: WatchLoop) {
    let mut changes = ChangeSet::new(state.config.max_changed_paths);
    let mut debounce_deadline = None;
    let mut max_wait_deadline = None;
    let mut reconcile_deadline = state
        .config
        .reconcile_interval
        .map(|interval| Instant::now() + interval);
    let mut resume_deadline = state
        .config
        .resume_check_interval
        .map(|interval| Instant::now() + interval);
    let mut last_resume_check = Instant::now();
    let mut alias_deadline = state
        .config
        .poll_interval
        .map(|interval| Instant::now() + interval);
    let initialization_failed = state.watcher.is_none();
    let mut retry_deadline = initialization_failed.then(|| Instant::now() + retry_delay(1));
    let mut stable_deadline =
        (!initialization_failed).then(|| Instant::now() + Duration::from_secs(1));
    let mut consecutive_errors = u32::from(initialization_failed);
    let mut recovery_reconcile_pending = initialization_failed;
    let mut pending_flush: Option<oneshot::Sender<Result<(), HostError>>> = None;
    if initialization_failed {
        changes.require_full_rescan();
        schedule_flush(
            &state.config,
            &mut debounce_deadline,
            &mut max_wait_deadline,
        );
    }

    loop {
        // Drain delivered raw events before acknowledging a reader's barrier.
        // Events not delivered by the OS are covered by recovery/periodic rescans.
        if pending_flush.is_some() && state.raw_receiver.is_empty() {
            if state.overflowed.swap(false, Ordering::AcqRel)
                || state.watcher.is_none()
                || retry_deadline.is_some()
            {
                changes.require_full_rescan();
                match refresh_watcher(&mut state).await {
                    Ok(()) if state.watcher.is_some() && consecutive_errors > 0 => {
                        retry_deadline = None;
                        stable_deadline = Some(Instant::now() + Duration::from_secs(1));
                    }
                    Ok(()) => {}
                    Err(error) => {
                        warn!(%error, "could not refresh watcher registrations at reader barrier");
                        state.registration_error = Some(error.to_string());
                        consecutive_errors = consecutive_errors.saturating_add(1);
                        stable_deadline = None;
                        retry_deadline = Some(Instant::now() + retry_delay(consecutive_errors));
                        recovery_reconcile_pending = true;
                    }
                }
            }
            if !flush_changes(&mut changes, &state.batch_sender, &state.close).await {
                break;
            }
            debounce_deadline = None;
            max_wait_deadline = None;
            if let Some(acknowledge) = pending_flush.take() {
                let result = state
                    .registration_error
                    .as_ref()
                    .map_or(Ok(()), |error| Err(watcher_error(error)));
                let _ = acknowledge.send(result);
            }
        }
        let mut refresh_registration = false;
        tokio::select! {
            () = state.close.cancelled() => break,
            () = sleep_until_option(alias_deadline) => {
                alias_deadline = state.config.poll_interval.map(|interval| Instant::now() + interval);
                if retry_deadline.is_none()
                    && let Some(watcher) = &state.watcher {
                    let aliases = watcher.aliases.clone();
                    let paths = tokio::task::spawn_blocking(move || aliases.changed_paths()).await;
                    if let Ok(paths) = paths
                        && !paths.is_empty() {
                        // notify polls symlink mtimes at second precision. Resolve admitted
                        // aliases explicitly so retargeting cannot leave their old watches live.
                        // Route changes through normal policy/control-file handling.
                        let mut event = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::To)));
                        event.paths = paths;
                        if state.raw_sender.try_send(Ok(event)).is_err() {
                            state.overflowed.store(true, Ordering::Release);
                            state.overflow_notify.notify_one();
                        }
                        changes.require_full_rescan();
                        schedule_flush(&state.config, &mut debounce_deadline, &mut max_wait_deadline);
                    }
                }
            }
            Some(request) = state.flush_receiver.recv(), if pending_flush.is_none() => {
                pending_flush = Some(request.acknowledge);
                record_watcher_event(&state.observer, "watcher.flush");
                if !request.reconcile {
                    continue;
                }
                // Reconciliation covers native events still pending delivery or normalization.
                refresh_registration = true;
                changes.require_full_rescan();
            }
            () = sleep_until_option(debounce_deadline) => {
                if !flush_changes(&mut changes, &state.batch_sender, &state.close).await {
                    break;
                }
                debounce_deadline = None;
                max_wait_deadline = None;
            }
            () = sleep_until_option(max_wait_deadline) => {
                if !flush_changes(&mut changes, &state.batch_sender, &state.close).await {
                    break;
                }
                debounce_deadline = None;
                max_wait_deadline = None;
            }
            () = sleep_until_option(reconcile_deadline) => {
                record_watcher_event(&state.observer, "watcher.reconcile");
                refresh_registration = true;
                changes.require_full_rescan();
                schedule_flush(&state.config, &mut debounce_deadline, &mut max_wait_deadline);
                reconcile_deadline = state.config.reconcile_interval.map(|interval| Instant::now() + interval);
            }
            () = sleep_until_option(resume_deadline) => {
                let now = Instant::now();
                if now.duration_since(last_resume_check) > state.config.resume_threshold {
                    refresh_registration = true;
                    changes.require_full_rescan();
                    schedule_flush(&state.config, &mut debounce_deadline, &mut max_wait_deadline);
                }
                last_resume_check = now;
                resume_deadline = state.config.resume_check_interval.map(|interval| now + interval);
            }
            () = sleep_until_option(stable_deadline) => {
                consecutive_errors = 0;
                recovery_reconcile_pending = false;
                stable_deadline = None;
            }
            () = sleep_until_option(retry_deadline) => {
                let root = state.root.clone();
                let root_is_file = state.root_is_file;
                let sender = state.raw_sender.clone();
                let overflowed = Arc::clone(&state.overflowed);
                let notify = Arc::clone(&state.overflow_notify);
                let interval = state.config.poll_interval;
                let recovered = tokio::task::spawn_blocking(move || create_watcher(
                    &root, root_is_file, &sender, &overflowed, &notify, interval,
                )).await.map_err(watcher_error).and_then(|result| result);
                match recovered {
                    Ok(watcher) => {
                        state.watcher = Some(watcher);
                        state.registration_error = None;
                        retry_deadline = None;
                        stable_deadline = Some(Instant::now() + Duration::from_secs(1));
                        // Reconcile changes missed between backend failure and recovery.
                        changes.require_full_rescan();
                        schedule_flush(&state.config, &mut debounce_deadline, &mut max_wait_deadline);
                    }
                    Err(error) => {
                        warn!(%error, "failed to recover native watcher");
                        state.registration_error = Some(error.to_string());
                        consecutive_errors = consecutive_errors.saturating_add(1);
                        retry_deadline = Some(Instant::now() + retry_delay(consecutive_errors));
                    }
                }
            }
            () = state.overflow_notify.notified() => {
                if state.overflowed.swap(false, Ordering::AcqRel) {
                    refresh_registration = true;
                    changes.require_full_rescan();
                    schedule_flush(&state.config, &mut debounce_deadline, &mut max_wait_deadline);
                }
            }
            raw = state.raw_receiver.recv() => {
                let Some(raw) = raw else { break; };
                match raw {
                    Ok(event) => {
                        let root = state.root.clone();
                        let root_is_file = state.root_is_file;
                        let watcher = state.watcher.take();
                        let result = tokio::task::spawn_blocking(move || {
                            let mut watcher = watcher;
                            let events = watcher.as_ref().map_or_else(|| vec![event.clone()], |watcher| watcher.aliases.translated_events(&event));
                            let result = events.iter().try_fold(NormalizedEvent { changes: Vec::new(), refresh_registration: false }, |mut combined, translated| {
                                let normalized = normalize_event(&root, root_is_file, translated)?;
                                combined.changes.extend(normalized.changes);
                                combined.refresh_registration |= normalized.refresh_registration;
                                Ok::<_, HostError>(combined)
                            });
                            let result = result.and_then(|normalized| {
                                if let Some(watcher) = &mut watcher
                                    && (normalized.refresh_registration || watcher.registered_path_changed(&event)) {
                                    root.policy.invalidate()?;
                                    watcher.refresh(&root, root_is_file)?;
                                }
                                Ok(normalized.changes)
                            });
                            (watcher, result)
                        }).await;
                        match result {
                            Ok((watcher, Ok(event_changes))) => {
                                if !event_changes.is_empty() {
                                    record_watcher_event(&state.observer, "watcher.coalesce");
                                }
                                state.watcher = watcher;
                                for change in event_changes {
                                    changes.add(change);
                                }
                            }
                            Ok((watcher, Err(error))) => {
                                warn!(%error, "native watcher event policy failed");
                                state.registration_error = Some(error.to_string());
                                state.watcher = watcher;
                                consecutive_errors = consecutive_errors.saturating_add(1);
                                stable_deadline = None;
                                retry_deadline = Some(Instant::now() + retry_delay(consecutive_errors));
                                if !recovery_reconcile_pending {
                                    recovery_reconcile_pending = true;
                                    changes.require_full_rescan();
                                }
                            }
                            Err(error) => {
                                warn!(%error, "native watcher event worker failed");
                                state.registration_error = Some(error.to_string());
                                state.watcher.take();
                                consecutive_errors = consecutive_errors.saturating_add(1);
                                stable_deadline = None;
                                retry_deadline = Some(Instant::now() + retry_delay(consecutive_errors));
                                if !recovery_reconcile_pending {
                                    recovery_reconcile_pending = true;
                                    changes.require_full_rescan();
                                }
                            }
                        }
                        if !changes.is_empty() {
                            schedule_flush(&state.config, &mut debounce_deadline, &mut max_wait_deadline);
                        }
                    }
                    Err(error) => {
                        warn!(%error, "native watcher backend failed");
                        state.registration_error = Some(error.to_string());
                        state.watcher.take();
                        consecutive_errors = consecutive_errors.saturating_add(1);
                        stable_deadline = None;
                        retry_deadline = Some(Instant::now() + retry_delay(consecutive_errors));
                        if !recovery_reconcile_pending {
                            recovery_reconcile_pending = true;
                            changes.require_full_rescan();
                            schedule_flush(&state.config, &mut debounce_deadline, &mut max_wait_deadline);
                        }
                    }
                }
            }
        }
        if refresh_registration {
            match refresh_watcher(&mut state).await {
                Ok(()) if state.watcher.is_some() && consecutive_errors > 0 => {
                    retry_deadline = None;
                    stable_deadline = Some(Instant::now() + Duration::from_secs(1));
                }
                Ok(()) => {}
                Err(error) => {
                    warn!(%error, "could not reconcile watcher registrations");
                    state.registration_error = Some(error.to_string());
                    consecutive_errors = consecutive_errors.saturating_add(1);
                    stable_deadline = None;
                    retry_deadline = Some(Instant::now() + retry_delay(consecutive_errors));
                    if !recovery_reconcile_pending {
                        recovery_reconcile_pending = true;
                        changes.require_full_rescan();
                        schedule_flush(
                            &state.config,
                            &mut debounce_deadline,
                            &mut max_wait_deadline,
                        );
                    }
                }
            }
        }
    }
    state.watcher.take();
}

async fn refresh_watcher(state: &mut WatchLoop) -> Result<(), HostError> {
    let Some(mut watcher) = state.watcher.take() else {
        return Ok(());
    };
    let root = state.root.clone();
    let root_is_file = state.root_is_file;
    let (watcher, result) = tokio::task::spawn_blocking(move || {
        let result = root
            .policy
            .invalidate()
            .and_then(|()| watcher.refresh(&root, root_is_file));
        (watcher, result)
    })
    .await
    .map_err(watcher_error)?;
    state.watcher = Some(watcher);
    if result.is_ok() {
        state.registration_error = None;
    }
    result
}

mod planning;
use planning::*;

#[cfg(test)]
mod tests;

