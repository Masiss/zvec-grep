//! Watch directory planning (extracted from planning.rs).

use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex as StdMutex},
    time::Duration,
};

use notify::{
    Event, EventKind,
    event::{ModifyKind, RemoveKind, RenameMode},
};
use tokio::sync::mpsc;
use tokio::{task::JoinHandle, time::Instant};
use tokio_util::sync::CancellationToken;

use crate::{
    HostError,
    api::{RootSpec, TaskControl, WorkspaceChange, WorkspaceChangeBatch},
    change_set::ChangeSet,
};

use super::{
    NativeWatcherConfig, WatchAliases, WatchPlan, WatcherEvent, WatcherObserver, watcher_error,
};

pub(in crate::watcher) fn watch_directories(
    root: &RootSpec,
    root_is_file: bool,
    register: &mut impl FnMut(&Path) -> Result<(), HostError>,
) -> Result<WatchPlan, HostError> {
    let mut plan = WatchPlan::default();
    // Watching the parent preserves root replacement and recreation detection.
    add_existing_parent(&root.path, &mut plan.directories)?;
    for control_path in root.policy.control_paths() {
        plan.directories
            .extend(control_watch_directories(&control_path, &mut plan.aliases)?);
    }
    for path in &plan.directories {
        register(path)?;
    }
    if root_is_file {
        if watch_path_result(&root.path, "inspect root", fs::symlink_metadata(&root.path))?
            .is_some_and(|metadata| metadata.is_symlink())
        {
            add_file_link(root, &root.path, &mut plan, register)?;
        }
    } else {
        let mut visited = BTreeSet::new();
        collect_watch_directories(root, &root.path, 0, &mut visited, &mut plan, register)?;
    }
    // Traversal may discover additional rule files (including symlink targets).
    for control in root.policy.control_paths() {
        for parent in control_watch_directories(&control, &mut plan.aliases)? {
            if plan.directories.insert(parent.clone()) {
                register(&parent)?;
            }
        }
    }
    Ok(plan)
}

pub(super) fn control_watch_directories(
    control: &Path,
    aliases: &mut WatchAliases,
) -> Result<BTreeSet<PathBuf>, HostError> {
    let mut directories = BTreeSet::new();
    add_existing_parent(control, &mut directories)?;
    // Some controls (such as .git markers) only require observing the link's
    // existence. Their policy decides whether an unreadable target is an error.
    if let Some(target) = resolve_watch_alias(control).ok().flatten()
        && target != control
    {
        add_existing_parent(&target, &mut directories)?;
        aliases.insert_file(target, control);
    }
    Ok(directories)
}

pub(super) fn add_existing_parent(
    path: &Path,
    directories: &mut BTreeSet<PathBuf>,
) -> Result<(), HostError> {
    let mut parent = path.parent();
    while let Some(path) = parent {
        if watch_path_result(path, "inspect parent directory", fs::metadata(path))?
            .is_some_and(|metadata| metadata.is_dir())
        {
            directories.insert(path.to_path_buf());
            break;
        }
        parent = path.parent();
    }
    Ok(())
}

pub(super) fn collect_watch_directories(
    root: &RootSpec,
    path: &Path,
    depth: usize,
    visited: &mut BTreeSet<PathBuf>,
    plan: &mut WatchPlan,
    register: &mut impl FnMut(&Path) -> Result<(), HostError>,
) -> Result<(), HostError> {
    if !root.policy.can_descend(path)? {
        return Ok(());
    }
    if !watch_path_result(path, "inspect directory", fs::metadata(path))?
        .is_some_and(|metadata| metadata.is_dir())
    {
        return Ok(());
    }
    let Some(canonical) = watch_path_result(path, "resolve directory", fs::canonicalize(path))?
    else {
        return Ok(());
    };
    if !visited.insert(canonical.clone()) {
        return Ok(());
    }
    if canonical != path {
        plan.aliases.insert_directory(canonical, path.to_path_buf());
    }
    // Register before enumerating children so concurrent directory creation is queued.
    if plan.directories.insert(path.to_path_buf()) {
        register(path)?;
    }
    if root.max_depth.is_some_and(|maximum| depth + 1 > maximum) {
        return Ok(());
    }
    let descend = root.recursive && root.max_depth.is_none_or(|maximum| depth + 1 < maximum);
    let Some(entries) = watch_path_result(path, "read directory", fs::read_dir(path))? else {
        return Ok(());
    };
    let mut entries = entries.collect::<Result<Vec<_>, _>>().map_err(|error| {
        watcher_error(format!(
            "could not read directory entry {}: {error}",
            path.display()
        ))
    })?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let Some(file_type) =
            watch_path_result(&entry.path(), "inspect directory entry", entry.file_type())?
        else {
            continue;
        };
        if file_type.is_dir() && descend {
            collect_watch_directories(root, &entry.path(), depth + 1, visited, plan, register)?;
        } else if root.follow && file_type.is_symlink() {
            if !root.policy.includes_file(&entry.path())?
                && !root.policy.can_descend(&entry.path())?
            {
                continue;
            }
            if watch_path_result(
                &entry.path(),
                "inspect link target",
                fs::metadata(entry.path()),
            )?
            .is_some_and(|metadata| metadata.is_dir())
            {
                if descend {
                    collect_watch_directories(
                        root,
                        &entry.path(),
                        depth + 1,
                        visited,
                        plan,
                        register,
                    )?;
                }
            } else {
                add_file_link(root, &entry.path(), plan, register)?;
            }
        }
    }
    Ok(())
}

pub(super) fn add_file_link(
    root: &RootSpec,
    alias: &Path,
    plan: &mut WatchPlan,
    register: &mut impl FnMut(&Path) -> Result<(), HostError>,
) -> Result<(), HostError> {
    if !root.policy.includes_file(alias)? && !root.policy.can_descend(alias)? {
        return Ok(());
    }
    // Resolve as much as exists, preserving missing target components for recreation.
    let Some(target) = resolve_watch_alias(alias)? else {
        return Ok(());
    };
    plan.aliases.insert_file(target.clone(), alias);
    let mut parents = BTreeSet::new();
    add_existing_parent(&target, &mut parents)?;
    for parent in parents {
        if plan.directories.insert(parent.clone()) {
            register(&parent)?;
        }
    }
    Ok(())
}

pub(super) fn resolve_watch_alias(alias: &Path) -> Result<Option<PathBuf>, HostError> {
    if watch_path_result(alias, "inspect alias", fs::symlink_metadata(alias))?
        .is_some_and(|metadata| metadata.is_symlink())
    {
        let Some(link) = watch_path_result(alias, "read link", fs::read_link(alias))? else {
            return Ok(None);
        };
        return resolve_missing_path(&alias.parent().unwrap_or(Path::new("")).join(link));
    }
    resolve_missing_path(alias)
}

pub(super) fn resolve_missing_path(path: &Path) -> Result<Option<PathBuf>, HostError> {
    for ancestor in path.ancestors() {
        if let Some(canonical) =
            watch_path_result(ancestor, "resolve link target", fs::canonicalize(ancestor))?
        {
            return Ok(Some(
                canonical.join(path.strip_prefix(ancestor).expect("path ancestor")),
            ));
        }
    }
    Ok(None)
}

pub(super) fn watch_path_result<T>(
    path: &Path,
    action: &str,
    result: std::io::Result<T>,
) -> Result<Option<T>, HostError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(watcher_error(format!(
            "could not {action} {}: {error}",
            path.display()
        ))),
    }
}

pub(super) fn is_topology_event(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    )
}

#[derive(Default)]
pub(in crate::watcher) struct NormalizedEvent {
    pub(in crate::watcher) changes: Vec<WorkspaceChange>,
    pub(in crate::watcher) refresh_registration: bool,
}

pub(in crate::watcher) fn normalize_event(
    root: &RootSpec,
    root_is_file: bool,
    event: &Event,
) -> Result<NormalizedEvent, HostError> {
    let mut normalized = NormalizedEvent::default();
    if event.need_rescan() || matches!(event.kind, EventKind::Any | EventKind::Other) {
        root.policy.invalidate()?;
        normalized.changes.push(WorkspaceChange::Rescan);
        normalized.refresh_registration = true;
        return Ok(normalized);
    }
    if matches!(event.kind, EventKind::Access(_)) {
        return Ok(normalized);
    }
    let topology_event = is_topology_event(event.kind);
    let control_paths = root.policy.control_paths();
    for (index, path) in event.paths.iter().enumerate() {
        if let Some(change) = normalize_policy_change(root, path, topology_event, &control_paths)? {
            normalized.changes.push(change);
            normalized.refresh_registration = true;
            continue;
        }
        if path == &root.path && !root_is_file {
            normalized.changes.push(WorkspaceChange::Rescan);
            normalized.refresh_registration |= topology_event;
            continue;
        }
        let Some(relative) = relative_change_path(root, root_is_file, path) else {
            continue;
        };
        // Rename sources and deletions must clear formerly indexed entries even if
        // current rules reject the path, or it cannot be inspected any more.
        if is_removed_path(event.kind, index) {
            normalized.changes.push(
                if matches!(event.kind, EventKind::Remove(RemoveKind::File)) {
                    WorkspaceChange::Delete(relative)
                } else {
                    WorkspaceChange::DeletePrefix(relative)
                },
            );
            continue;
        }
        let metadata = watch_path_result(path, "inspect changed path", fs::symlink_metadata(path))?;
        let Some(metadata) = metadata else {
            normalized
                .changes
                .push(WorkspaceChange::DeletePrefix(relative));
            continue;
        };
        let metadata = if metadata.is_symlink() {
            normalized.refresh_registration |= topology_event;
            if !root.follow {
                continue;
            }
            if !root.policy.includes_file(path)? && !root.policy.can_descend(path)? {
                continue;
            }
            normalized.refresh_registration = true;
            let Some(metadata) =
                watch_path_result(path, "inspect changed link target", fs::metadata(path))?
            else {
                normalized
                    .changes
                    .push(WorkspaceChange::DeletePrefix(relative));
                continue;
            };
            metadata
        } else {
            metadata
        };
        let depth = relative.components().count();
        if metadata.is_dir() {
            normalized.refresh_registration |= topology_event;
            if root.recursive
                && root.max_depth.is_none_or(|maximum| depth < maximum)
                && root.policy.can_descend(path)?
            {
                normalized
                    .changes
                    .push(WorkspaceChange::RescanDirectory(relative));
            }
        } else if metadata.is_file()
            && (root.recursive || depth <= 1)
            && root.max_depth.is_none_or(|maximum| depth <= maximum)
            && root.policy.includes_file(path)?
        {
            // Do not suppress empty/oversized files: rescanning removes their
            // previous indexed contents when they stop satisfying size limits.
            normalized.changes.push(WorkspaceChange::Upsert(relative));
        }
    }
    Ok(normalized)
}

pub(super) fn normalize_policy_change(
    root: &RootSpec,
    path: &Path,
    topology_event: bool,
    control_paths: &[PathBuf],
) -> Result<Option<WorkspaceChange>, HostError> {
    if topology_event
        && watch_path_result(path, "inspect policy path", fs::symlink_metadata(path))?
            .is_some_and(|metadata| metadata.is_dir() || metadata.is_symlink())
    {
        // Replaced directories and links must not inherit cached rules. Inspect
        // the entry itself so excluded or unfollowed links need no target access.
        root.policy.invalidate()?;
    }
    if topology_event
        && ((root.path.starts_with(path) && path != root.path)
            || control_paths
                .iter()
                .any(|control| control != path && control.starts_with(path)))
    {
        root.policy.invalidate()?;
        return Ok(Some(WorkspaceChange::Rescan));
    }
    // Rule changes precede ordinary hidden/ignored-file checks.
    Ok(root
        .policy
        .control_file_changed(path)?
        .map(WorkspaceChange::RescanDirectory))
}

pub(super) fn is_removed_path(kind: EventKind, index: usize) -> bool {
    matches!(
        kind,
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From))
    ) || (matches!(kind, EventKind::Modify(ModifyKind::Name(RenameMode::Both))) && index == 0)
}

pub(super) fn relative_change_path(
    root: &RootSpec,
    root_is_file: bool,
    path: &Path,
) -> Option<PathBuf> {
    if root_is_file && path == root.path {
        return root.path.file_name().map(PathBuf::from);
    }
    path.strip_prefix(&root.path)
        .ok()
        .filter(|relative| !relative.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

pub(in crate::watcher) fn schedule_flush(
    config: &NativeWatcherConfig,
    debounce_deadline: &mut Option<Instant>,
    max_wait_deadline: &mut Option<Instant>,
) {
    let now = Instant::now();
    *debounce_deadline = Some(now + config.debounce);
    max_wait_deadline.get_or_insert(now + config.max_wait);
}

pub(in crate::watcher) fn record_watcher_event(
    observer: Option<&Arc<dyn WatcherObserver>>,
    stage: &'static str,
) {
    if let Some(observer) = observer {
        let _ = observer.try_record(WatcherEvent {
            stage,
            duration_ns: None,
            counter: None,
        });
    }
}

pub(in crate::watcher) async fn flush_changes(
    changes: &mut ChangeSet,
    sender: &mpsc::Sender<WorkspaceChangeBatch>,
    close: &CancellationToken,
) -> bool {
    if changes.is_empty() {
        return true;
    }
    let batch = changes.take_batch();
    tokio::select! {
        () = close.cancelled() => false,
        result = sender.send(batch) => result.is_ok(),
    }
}

pub(in crate::watcher) async fn sleep_until_option(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    } else {
        std::future::pending::<()>().await;
    }
}

pub(in crate::watcher) async fn deadline_wait(deadline: Option<std::time::Instant>) {
    sleep_until_option(deadline.map(Instant::from_std)).await;
}

pub(in crate::watcher) fn retry_delay(consecutive_errors: u32) -> Duration {
    let exponent = consecutive_errors.saturating_sub(1).min(6);
    Duration::from_millis((100 * 2_u64.pow(exponent)).min(5_000))
}

pub(in crate::watcher) fn normalize_config(mut config: NativeWatcherConfig) -> NativeWatcherConfig {
    config.raw_event_capacity = config.raw_event_capacity.max(1);
    config.batch_capacity = config.batch_capacity.max(1);
    config
}

pub(in crate::watcher) fn check_control(control: &TaskControl) -> Result<(), HostError> {
    if control.cancellation.is_cancelled() {
        return Err(HostError::cancelled(
            "native watcher operation was cancelled",
        ));
    }
    if control
        .deadline
        .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    {
        return Err(HostError::deadline_exceeded(
            "native watcher operation exceeded its deadline",
        ));
    }
    Ok(())
}

pub(in crate::watcher) fn lock_task(
    mutex: &StdMutex<Option<JoinHandle<()>>>,
) -> std::sync::MutexGuard<'_, Option<JoinHandle<()>>> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
