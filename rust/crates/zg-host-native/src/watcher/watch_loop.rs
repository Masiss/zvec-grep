//! Watch event loop (extracted from watcher.rs).

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use notify::{
    Event, EventKind,
    event::{ModifyKind, RenameMode},
};
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use tracing::warn;

use crate::{
    HostError,
    api::{RootSpec, WorkspaceChangeBatch},
    change_set::ChangeSet,
};

use super::planning::{
    NativeWatcher, NormalizedEvent, create_watcher, flush_changes, normalize_event,
    record_watcher_event, retry_delay, schedule_flush, sleep_until_option, watcher_error,
};
use super::{FlushRequest, NativeWatcherConfig, WatcherObserver};

pub(super) struct WatchLoop {
    pub(super) flush_receiver: mpsc::Receiver<FlushRequest>,
    pub(super) root: RootSpec,
    pub(super) root_is_file: bool,
    pub(super) config: NativeWatcherConfig,
    pub(super) watcher: Option<NativeWatcher>,
    pub(super) registration_error: Option<String>,
    pub(super) raw_sender: mpsc::Sender<notify::Result<Event>>,
    pub(super) raw_receiver: mpsc::Receiver<notify::Result<Event>>,
    pub(super) overflowed: Arc<AtomicBool>,
    pub(super) overflow_notify: Arc<Notify>,
    pub(super) batch_sender: mpsc::Sender<WorkspaceChangeBatch>,
    pub(super) observer: Option<Arc<dyn WatcherObserver>>,
    pub(super) close: CancellationToken,
}

#[allow(clippy::too_many_lines)]
pub(super) async fn watch_loop(mut state: WatchLoop) {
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
                record_watcher_event(state.observer.as_ref(), "watcher.flush");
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
                record_watcher_event(state.observer.as_ref(), "watcher.reconcile");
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
                                    record_watcher_event(state.observer.as_ref(), "watcher.coalesce");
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

pub(super) async fn refresh_watcher(state: &mut WatchLoop) -> Result<(), HostError> {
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
