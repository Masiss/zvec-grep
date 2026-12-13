//! Watcher backend creation and directory planning (extracted from watcher.rs).
use super::*;

pub(super) fn create_watcher(
    root: &RootSpec,
    root_is_file: bool,
    raw_sender: &mpsc::Sender<notify::Result<Event>>,
    overflowed: &Arc<AtomicBool>,
    overflow_notify: &Arc<Notify>,
    poll_interval: Option<Duration>,
) -> Result<NativeWatcher, HostError> {
    root.policy.invalidate()?;
    let sender = raw_sender.clone();
    let overflowed = Arc::clone(overflowed);
    let overflow_notify = Arc::clone(overflow_notify);
    let handler = move |event| {
        enqueue_event(event, &sender, &overflowed, &overflow_notify);
    };
    let backend = if let Some(interval) = poll_interval {
        WatchBackend::Poll(
            PollWatcher::new(
                handler,
                NotifyConfig::default()
                    .with_poll_interval(interval)
                    .with_compare_contents(true)
                    // Selection and alias traversal belong to our watch plan. The
                    // polling backend otherwise follows even excluded child links.
                    .with_follow_symlinks(false),
            )
            .map_err(watcher_error)?,
        )
    } else {
        WatchBackend::Recommended(
            RecommendedWatcher::new(handler, NotifyConfig::default().with_follow_symlinks(false))
                .map_err(watcher_error)?,
        )
    };
    let mut watcher = NativeWatcher {
        backend,
        registrations: BTreeMap::new(),
        aliases: WatchAliases::default(),
    };
    watcher.refresh(root, root_is_file)?;
    Ok(watcher)
}

pub(super) fn enqueue_event(
    event: notify::Result<Event>,
    sender: &mpsc::Sender<notify::Result<Event>>,
    overflowed: &AtomicBool,
    overflow_notify: &Notify,
) {
    // Directory enumeration itself produces access events on Linux. Drop them
    // before they can overflow the queue and trigger another enumeration.
    if matches!(&event, Ok(event) if matches!(event.kind, EventKind::Access(_)) && !event.need_rescan())
    {
        return;
    }
    if sender.try_send(event).is_err() {
        overflowed.store(true, Ordering::Release);
        overflow_notify.notify_one();
    }
}

pub(super) fn watcher_error(error: impl std::fmt::Display) -> HostError {
    HostError::storage_failure("native-watcher", error.to_string())
}

pub(super) struct NativeWatcher {
    pub(super) backend: WatchBackend,
    pub(super) registrations: BTreeMap<PathBuf, DirectoryIdentity>,
    pub(super) aliases: WatchAliases,
}

#[derive(Clone, Default)]
pub(super) struct WatchAliases {
    pub(super) directories: BTreeMap<PathBuf, PathBuf>,
    pub(super) files: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// Every alias value in `directories` / `files`, for O(log n) exact
    /// alias lookups instead of scanning all values per event.
    pub(super) directory_values: BTreeSet<PathBuf>,
    pub(super) file_values: BTreeSet<PathBuf>,
}

impl WatchAliases {
    pub(super) fn insert_directory(&mut self, target: PathBuf, alias: PathBuf) {
        self.directory_values.insert(alias.clone());
        self.directories.insert(target, alias);
    }

    pub(super) fn insert_file(&mut self, target: PathBuf, alias: &Path) {
        self.file_values.insert(alias.to_path_buf());
        self.files
            .entry(target)
            .or_default()
            .insert(alias.to_path_buf());
    }

    /// Whether any registered target equals or sits under `path`. Targets
    /// are map keys sorted component-wise, so the first key at or after
    /// `path` decides: keys under `path` form one contiguous range.
    pub(super) fn has_directory_event(&self, path: &Path) -> bool {
        self.directory_values.contains(path)
            || self
                .directories
                .range(path.to_path_buf()..)
                .next()
                .is_some_and(|(target, _)| target.starts_with(path))
    }

    pub(super) fn has_file_event(&self, path: &Path) -> bool {
        self.file_values.contains(path)
            || self
                .files
                .range(path.to_path_buf()..)
                .next()
                .is_some_and(|(target, _)| target.starts_with(path))
    }
}

impl WatchAliases {
    pub(super) fn changed_paths(&self) -> Vec<PathBuf> {
        self.directories
            .iter()
            .chain(
                self.files
                    .iter()
                    .flat_map(|(target, aliases)| aliases.iter().map(move |alias| (target, alias))),
            )
            .filter(|(target, alias)| {
                resolve_watch_alias(alias).ok().flatten().as_ref() != Some(*target)
            })
            .map(|(_, alias)| alias.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(super) fn translated_events(&self, event: &Event) -> Vec<Event> {
        if event.paths.is_empty() {
            return vec![event.clone()];
        }
        event
            .paths
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let mut translated = event.clone();
                if matches!(
                    event.kind,
                    EventKind::Modify(ModifyKind::Name(RenameMode::Both))
                ) {
                    translated.kind = EventKind::Modify(ModifyKind::Name(if index == 0 {
                        RenameMode::From
                    } else {
                        RenameMode::To
                    }));
                }
                let mut paths = BTreeSet::new();
                let directory_alias = self
                    .directories
                    .iter()
                    .filter(|(target, _)| path.starts_with(target))
                    .max_by_key(|(target, _)| target.components().count());
                if let Some((target, alias)) = directory_alias {
                    paths.insert(
                        alias.join(path.strip_prefix(target).expect("matched directory prefix")),
                    );
                } else {
                    paths.insert(path.clone());
                }
                if let Some(aliases) = self.files.get(path) {
                    paths.extend(aliases.iter().cloned());
                }
                if is_topology_event(event.kind) {
                    // A missing target's ancestors are watched until its parent reappears.
                    // Targets under `path` are one contiguous key range.
                    for aliases in self
                        .files
                        .range(path.clone()..)
                        .take_while(|(target, _)| target.starts_with(path))
                        .map(|(_, aliases)| aliases)
                    {
                        paths.extend(aliases.iter().cloned());
                    }
                    for alias in self
                        .directories
                        .range(path.clone()..)
                        .take_while(|(target, _)| target.starts_with(path))
                        .map(|(_, alias)| alias)
                    {
                        paths.insert(alias.clone());
                    }
                }
                translated.paths = paths.into_iter().collect();
                translated
            })
            .collect()
    }
}

#[derive(Default)]
pub(super) struct WatchPlan {
    pub(super) directories: BTreeSet<PathBuf>,
    pub(super) aliases: WatchAliases,
}

/// Stable directory identity without retaining an extra OS file handle per watch.
#[derive(Eq, PartialEq)]
pub(super) struct DirectoryIdentity {
    #[cfg(unix)]
    pub(super) device: u64,
    #[cfg(unix)]
    pub(super) inode: u64,
    #[cfg(not(unix))]
    pub(super) created: Option<std::time::SystemTime>,
}

impl DirectoryIdentity {
    pub(super) fn from_metadata(metadata: &fs::Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
                device: metadata.dev(),
                inode: metadata.ino(),
            }
        }
        #[cfg(not(unix))]
        {
            Self {
                created: metadata.created().ok(),
            }
        }
    }
}

pub(super) enum WatchBackend {
    Recommended(RecommendedWatcher),
    Poll(PollWatcher),
}

impl NativeWatcher {
    pub(super) fn registered_path_changed(&self, event: &Event) -> bool {
        is_topology_event(event.kind)
            && event.paths.iter().any(|path| {
                self.registrations.contains_key(path)
                    || self.aliases.has_directory_event(path)
                    || self.aliases.has_file_event(path)
            })
    }

    pub(super) fn refresh(&mut self, root: &RootSpec, root_is_file: bool) -> Result<(), HostError> {
        let desired = watch_directories(root, root_is_file, &mut |path| self.register(path))?;
        let stale: Vec<_> = self
            .registrations
            .keys()
            .filter(|path| !desired.directories.contains(*path))
            .cloned()
            .collect();
        for path in stale {
            self.unregister(&path);
        }
        self.aliases = desired.aliases;
        Ok(())
    }

    pub(super) fn unregister(&mut self, path: &Path) {
        // Removed directories can have already been dropped by the backend.
        let _ = match &mut self.backend {
            WatchBackend::Recommended(watcher) => watcher.unwatch(path),
            WatchBackend::Poll(watcher) => watcher.unwatch(path),
        };
        self.registrations.remove(path);
    }

    pub(super) fn register(&mut self, path: &Path) -> Result<(), HostError> {
        let Some(metadata) = watch_path_result(path, "inspect directory", fs::metadata(path))?
        else {
            return Ok(());
        };
        let identity = DirectoryIdentity::from_metadata(&metadata);
        if self.registrations.get(path) == Some(&identity) {
            return Ok(());
        }
        if self.registrations.contains_key(path) {
            self.unregister(path);
        }
        let result = match &mut self.backend {
            WatchBackend::Recommended(watcher) => watcher.watch(path, RecursiveMode::NonRecursive),
            WatchBackend::Poll(watcher) => watcher.watch(path, RecursiveMode::NonRecursive),
        };
        match result {
            Ok(()) => {
                self.registrations.insert(path.to_path_buf(), identity);
                Ok(())
            }
            Err(_)
                if fs::metadata(path).is_err_and(|error| error.kind() == ErrorKind::NotFound) =>
            {
                Ok(())
            }
            Err(error) => Err(watcher_error(format!(
                "could not watch {}: {error}",
                path.display()
            ))),
        }
    }
}

/// Discover only traversable directories before asking the OS to allocate watches.
pub(super) fn watch_directories(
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

pub(super) fn add_existing_parent(path: &Path, directories: &mut BTreeSet<PathBuf>) -> Result<(), HostError> {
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
pub(super) struct NormalizedEvent {
    pub(super) changes: Vec<WorkspaceChange>,
    pub(super) refresh_registration: bool,
}

pub(super) fn normalize_event(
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

pub(super) fn relative_change_path(root: &RootSpec, root_is_file: bool, path: &Path) -> Option<PathBuf> {
    if root_is_file && path == root.path {
        return root.path.file_name().map(PathBuf::from);
    }
    path.strip_prefix(&root.path)
        .ok()
        .filter(|relative| !relative.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

pub(super) fn schedule_flush(
    config: &NativeWatcherConfig,
    debounce_deadline: &mut Option<Instant>,
    max_wait_deadline: &mut Option<Instant>,
) {
    let now = Instant::now();
    *debounce_deadline = Some(now + config.debounce);
    max_wait_deadline.get_or_insert(now + config.max_wait);
}

pub(super) fn record_watcher_event(observer: &Option<Arc<dyn WatcherObserver>>, stage: &'static str) {
    if let Some(observer) = observer {
        let _ = observer.try_record(WatcherEvent {
            stage,
            duration_ns: None,
            counter: None,
        });
    }
}

pub(super) async fn flush_changes(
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

pub(super) async fn sleep_until_option(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    } else {
        std::future::pending::<()>().await;
    }
}

pub(super) async fn deadline_wait(deadline: Option<std::time::Instant>) {
    sleep_until_option(deadline.map(Instant::from_std)).await;
}

pub(super) fn retry_delay(consecutive_errors: u32) -> Duration {
    let exponent = consecutive_errors.saturating_sub(1).min(6);
    Duration::from_millis((100 * 2_u64.pow(exponent)).min(5_000))
}

pub(super) fn normalize_config(mut config: NativeWatcherConfig) -> NativeWatcherConfig {
    config.raw_event_capacity = config.raw_event_capacity.max(1);
    config.batch_capacity = config.batch_capacity.max(1);
    config
}

pub(super) fn check_control(control: &TaskControl) -> Result<(), HostError> {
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

pub(super) fn lock_task(
    mutex: &StdMutex<Option<JoinHandle<()>>>,
) -> std::sync::MutexGuard<'_, Option<JoinHandle<()>>> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

