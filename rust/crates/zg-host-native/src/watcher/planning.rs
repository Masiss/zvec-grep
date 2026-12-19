//! Watcher backend creation and directory planning (extracted from watcher.rs).

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use notify::{
    Config as NotifyConfig, Event, EventKind, PollWatcher, RecommendedWatcher, RecursiveMode,
    Watcher,
    event::{ModifyKind, RenameMode},
};
use tokio::sync::{Notify, mpsc};

use crate::{HostError, api::RootSpec};

use super::{NativeWatcherConfig, WatcherEvent, WatcherObserver};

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
mod directories;
pub(super) use directories::*;
