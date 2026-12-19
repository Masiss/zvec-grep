#![allow(clippy::wildcard_imports)]
use super::planning::{
    NativeWatcher, WatchAliases, WatchBackend, create_watcher, enqueue_event, normalize_event,
    record_watcher_event, retry_delay, watch_directories,
};
use super::*;
use crate::{
    HostError, PathPolicy,
    api::{RootSpec, WorkspaceChange, WorkspaceChangeBatch},
};
use notify::{
    Config as NotifyConfig, Event, EventKind, PollWatcher,
    event::{ModifyKind, RemoveKind, RenameMode},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

struct TestObserver(AtomicUsize);

impl WatcherObserver for TestObserver {
    fn try_record(&self, _event: WatcherEvent) -> bool {
        self.0.fetch_add(1, Ordering::Relaxed);
        true
    }
}

#[test]
fn watcher_observer_is_default_off_and_receives_events_when_configured() {
    record_watcher_event(None, "watcher.flush");
    let observer = Arc::new(TestObserver(AtomicUsize::new(0)));
    let type_erased: Arc<dyn WatcherObserver> = observer.clone();
    record_watcher_event(Some(&type_erased), "watcher.flush");
    assert_eq!(observer.0.load(Ordering::Relaxed), 1);
}
use notify::event::{AccessKind, AccessMode, CreateKind, Flag};
use std::sync::atomic::AtomicUsize;

#[test]
fn access_events_do_not_displace_changes_or_report_overflow() {
    let (sender, mut receiver) = mpsc::channel(1);
    let overflowed = AtomicBool::new(false);
    let overflow_notify = Notify::new();
    for kind in [
        AccessKind::Read,
        AccessKind::Open(AccessMode::Any),
        AccessKind::Close(AccessMode::Read),
        AccessKind::Close(AccessMode::Write),
    ] {
        for _ in 0..DEFAULT_RAW_EVENT_CAPACITY {
            enqueue_event(
                Ok(Event::new(EventKind::Access(kind))),
                &sender,
                &overflowed,
                &overflow_notify,
            );
        }
    }
    let change =
        Event::new(EventKind::Create(CreateKind::File)).add_path(PathBuf::from("tracked.rs"));
    enqueue_event(Ok(change.clone()), &sender, &overflowed, &overflow_notify);
    assert!(!overflowed.load(Ordering::Acquire));
    assert_eq!(receiver.try_recv().expect("change").expect("event"), change);
    assert!(receiver.try_recv().is_err());
}

#[test]
fn raw_queue_preserves_rescan_flags_and_backend_errors() {
    let (sender, mut receiver) = mpsc::channel(2);
    let overflowed = AtomicBool::new(false);
    let overflow_notify = Notify::new();
    let event =
        Event::new(EventKind::Access(AccessKind::Open(AccessMode::Any))).set_flag(Flag::Rescan);
    enqueue_event(Ok(event.clone()), &sender, &overflowed, &overflow_notify);
    enqueue_event(
        Err(notify::Error::generic("watcher interrupted")),
        &sender,
        &overflowed,
        &overflow_notify,
    );
    assert_eq!(receiver.try_recv().expect("rescan").expect("event"), event);
    assert!(receiver.try_recv().expect("backend error").is_err());
    assert!(!overflowed.load(Ordering::Acquire));

    let temporary = tempfile::tempdir().expect("fixture");
    let root = test_root(temporary.path(), temporary.path().join(".rules"));
    let normalized = normalize_event(&root, false, &event).expect("rescan event");
    assert_eq!(normalized.changes, vec![WorkspaceChange::Rescan]);
    assert!(normalized.refresh_registration);
}

#[test]
fn actionable_events_still_report_raw_queue_overflow() {
    let (sender, _receiver) = mpsc::channel(1);
    let overflowed = AtomicBool::new(false);
    let overflow_notify = Notify::new();
    for _ in 0..2 {
        enqueue_event(
            Ok(Event::new(EventKind::Create(CreateKind::File))),
            &sender,
            &overflowed,
            &overflow_notify,
        );
    }
    assert!(overflowed.load(Ordering::Acquire));
}

#[test]
fn watcher_recovery_uses_node_backoff_schedule() {
    let expected = [100, 200, 400, 800, 1_600, 3_200, 5_000, 5_000];
    assert_eq!(
        (1..=8)
            .map(|attempt| retry_delay(attempt).as_millis())
            .collect::<Vec<_>>(),
        expected
    );
}

#[derive(Debug)]
struct TestPolicy {
    excluded: PathBuf,
    control_file: PathBuf,
    invalidations: AtomicUsize,
}

impl PathPolicy for TestPolicy {
    fn includes_file(&self, path: &Path) -> Result<bool, HostError> {
        Ok(!path.starts_with(&self.excluded) && path != self.control_file)
    }

    fn can_descend(&self, path: &Path) -> Result<bool, HostError> {
        Ok(!path.starts_with(&self.excluded))
    }

    fn control_file_changed(&self, path: &Path) -> Result<Option<PathBuf>, HostError> {
        if path != self.control_file {
            return Ok(None);
        }
        Ok(Some(PathBuf::new()))
    }

    fn control_paths(&self) -> Vec<PathBuf> {
        vec![self.control_file.clone()]
    }

    fn invalidate(&self) -> Result<(), HostError> {
        self.invalidations.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

fn test_root(path: &Path, control_file: PathBuf) -> RootSpec {
    RootSpec::new(
        path.to_path_buf(),
        Arc::new(TestPolicy {
            excluded: path.join("blocked"),
            control_file,
            invalidations: AtomicUsize::new(0),
        }),
    )
}

#[test]
fn watch_registration_prunes_excluded_trees_and_preserves_external_controls() {
    let temporary = tempfile::tempdir().expect("fixture");
    let root = temporary.path().join("workspace");
    fs::create_dir_all(root.join("selected/deeper")).expect("selected directories");
    fs::create_dir_all(root.join("blocked/deep/deeper")).expect("excluded directories");
    fs::create_dir_all(temporary.path().join("config")).expect("external config directory");
    let spec = test_root(&root, temporary.path().join("config/missing/.ignore"));
    let mut registered = Vec::new();
    let plan = watch_directories(&spec, false, &mut |path| {
        registered.push(path.to_path_buf());
        Ok(())
    })
    .expect("watch paths");
    let paths = plan.directories;
    assert!(paths.contains(&root));
    assert!(paths.contains(&root.join("selected/deeper")));
    assert!(paths.contains(&temporary.path().join("config")));
    assert!(
        !paths
            .iter()
            .any(|path| path.starts_with(root.join("blocked")))
    );
    let parent = registered
        .iter()
        .position(|path| path == &root.join("selected"))
        .expect("parent watch");
    let child = registered
        .iter()
        .position(|path| path == &root.join("selected/deeper"))
        .expect("child watch");
    assert!(parent < child, "register before visiting children");
}

#[cfg(unix)]
#[test]
fn excluded_symlink_loops_do_not_block_registration_or_event_normalization() {
    let temporary = tempfile::tempdir().expect("fixture");
    let root = temporary.path().canonicalize().expect("root");
    let excluded = root.join("blocked");
    std::os::unix::fs::symlink("blocked", &excluded).expect("excluded loop");
    let mut spec = test_root(&root, root.join(".rules"));
    spec.follow = true;
    let plan = watch_directories(&spec, false, &mut |_| Ok(())).expect("watch plan");
    assert!(plan.directories.contains(&root));
    assert!(!plan.directories.contains(&excluded));
    for kind in [
        EventKind::Create(CreateKind::Any),
        EventKind::Modify(ModifyKind::Name(RenameMode::To)),
        EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Content)),
    ] {
        let event = Event::new(kind).add_path(excluded.clone());
        assert!(
            normalize_event(&spec, false, &event)
                .expect("excluded link event")
                .changes
                .is_empty()
        );
    }
    let removed = Event::new(EventKind::Remove(RemoveKind::File)).add_path(excluded);
    assert_eq!(
        normalize_event(&spec, false, &removed)
            .expect("removal still clears previously indexed entries")
            .changes,
        vec![WorkspaceChange::Delete("blocked".into())]
    );
}

#[cfg(unix)]
#[test]
fn selected_symlink_loops_fail_only_when_following_is_enabled() {
    let temporary = tempfile::tempdir().expect("fixture");
    let root = temporary.path().canonicalize().expect("root");
    let link = root.join("selected");
    std::os::unix::fs::symlink("selected", &link).expect("selected loop");
    let mut spec = test_root(&root, root.join(".rules"));
    let event = Event::new(EventKind::Create(CreateKind::Any)).add_path(link);
    watch_directories(&spec, false, &mut |_| Ok(())).expect("unfollowed loop");
    assert!(
        normalize_event(&spec, false, &event)
            .expect("unfollowed topology event")
            .changes
            .is_empty()
    );
    spec.follow = true;
    let error = watch_directories(&spec, false, &mut |_| Ok(()))
        .err()
        .expect("selected loop");
    assert!(error.to_string().contains("inspect link target"));
    let error = normalize_event(&spec, false, &event)
        .err()
        .expect("selected link event");
    assert!(error.to_string().contains("inspect changed link target"));
}

#[cfg(unix)]
#[test]
fn symlink_control_events_precede_ordinary_exclusion_rules() {
    let temporary = tempfile::tempdir().expect("fixture");
    let root = temporary.path().canonicalize().expect("root");
    let control = root.join("blocked");
    std::os::unix::fs::symlink("blocked", &control).expect("control loop");
    let mut spec = test_root(&root, control.clone());
    spec.follow = true;
    let event = Event::new(EventKind::Create(CreateKind::Any)).add_path(control);
    let normalized = normalize_event(&spec, false, &event).expect("control event");
    assert!(normalized.refresh_registration);
    assert_eq!(
        normalized.changes,
        vec![WorkspaceChange::RescanDirectory(PathBuf::new())]
    );
}

#[cfg(unix)]
#[test]
fn alias_snapshots_detect_intermediate_retargets_without_timestamp_changes() {
    let temporary = tempfile::tempdir().expect("fixture");
    let parent = temporary.path().canonicalize().expect("parent");
    let root = parent.join("workspace");
    fs::create_dir(&root).expect("workspace");
    let first = parent.join("first.rs");
    let second = parent.join("second.rs");
    fs::write(&first, "first").expect("first target");
    fs::write(&second, "second").expect("second target");
    let intermediate = parent.join("intermediate");
    let alias = root.join("alias.rs");
    std::os::unix::fs::symlink(&first, &intermediate).expect("intermediate link");
    std::os::unix::fs::symlink(&intermediate, &alias).expect("source alias");
    let mut spec = test_root(&root, root.join(".rules"));
    spec.follow = true;
    let plan = watch_directories(&spec, false, &mut |_| Ok(())).expect("watch plan");
    assert!(plan.aliases.changed_paths().is_empty());
    let alias_modified = fs::symlink_metadata(&alias)
        .expect("alias metadata")
        .modified()
        .expect("alias time");
    fs::remove_file(&intermediate).expect("remove old link");
    std::os::unix::fs::symlink(&second, &intermediate).expect("retarget link");
    assert_eq!(
        fs::symlink_metadata(&alias)
            .expect("alias metadata")
            .modified()
            .expect("alias time"),
        alias_modified
    );
    assert_eq!(plan.aliases.changed_paths(), vec![alias.clone()]);
    let event = Event::new(EventKind::Modify(ModifyKind::Metadata(
        notify::event::MetadataKind::WriteTime,
    )))
    .add_path(alias);
    assert!(
        normalize_event(&spec, false, &event)
            .expect("retarget event")
            .refresh_registration
    );
}

#[cfg(unix)]
#[test]
fn watch_registration_rejects_unreadable_subdirectories() {
    use std::os::unix::fs::PermissionsExt;

    let temporary = tempfile::tempdir().expect("fixture");
    let child = temporary.path().join("restricted");
    fs::create_dir(&child).expect("restricted directory");
    let permissions = fs::metadata(&child).expect("metadata").permissions();
    fs::set_permissions(&child, fs::Permissions::from_mode(0o000)).expect("restrict access");
    if fs::read_dir(&child).is_ok() {
        fs::set_permissions(&child, permissions).expect("restore permissions");
        eprintln!(
            "Skipping permission failure injection: this user can read chmod 000 directories."
        );
        return;
    }
    let spec = test_root(temporary.path(), temporary.path().join(".rules"));
    let result = watch_directories(&spec, false, &mut |_| Ok(()));
    fs::set_permissions(&child, permissions).expect("restore permissions");
    let error = result
        .err()
        .expect("unreadable directories must fail watch registration");
    assert!(error.to_string().contains("read directory"));
    assert!(error.to_string().contains("restricted"));
}

#[test]
fn removed_or_renamed_sources_are_not_lost_to_current_selection_rules() {
    let temporary = tempfile::tempdir().expect("fixture");
    let spec = test_root(temporary.path(), temporary.path().join(".rules"));
    let old = temporary.path().join("blocked/old.rs");
    fs::create_dir_all(old.parent().expect("old parent")).expect("blocked directory");
    // A rename source can already have been recreated before delivery.
    fs::write(&old, "replacement").expect("replacement file");
    let destination = temporary.path().join("new.rs");
    fs::write(&destination, "renamed source").expect("destination");
    let event = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
        .add_path(old.clone())
        .add_path(destination);
    assert_eq!(
        normalize_event(&spec, false, &event)
            .expect("rename")
            .changes,
        vec![
            WorkspaceChange::DeletePrefix(PathBuf::from("blocked/old.rs")),
            WorkspaceChange::Upsert(PathBuf::from("new.rs")),
        ]
    );
    let event = Event::new(EventKind::Remove(RemoveKind::File)).add_path(old);
    assert_eq!(
        normalize_event(&spec, false, &event)
            .expect("deletion")
            .changes,
        vec![WorkspaceChange::Delete(PathBuf::from("blocked/old.rs"))]
    );
}

#[test]
fn external_control_changes_invalidate_policy_before_normal_filtering() {
    let temporary = tempfile::tempdir().expect("fixture");
    let root = temporary.path().join("workspace");
    let control = temporary.path().join("external.ignore");
    let spec = test_root(&root, control.clone());
    let event = Event::new(EventKind::Remove(RemoveKind::File)).add_path(control);
    let result = normalize_event(&spec, false, &event).expect("control change");
    assert!(result.refresh_registration);
    assert_eq!(
        result.changes,
        vec![WorkspaceChange::RescanDirectory(PathBuf::new())]
    );
}

#[test]
fn ordinary_file_creation_does_not_reenumerate_all_watch_directories() {
    let temporary = tempfile::tempdir().expect("fixture");
    let path = temporary.path().join("new.rs");
    fs::write(&path, "fn new() {}").expect("new file");
    let spec = test_root(temporary.path(), temporary.path().join(".rules"));
    let event = Event::new(EventKind::Create(CreateKind::File)).add_path(path);
    let result = normalize_event(&spec, false, &event).expect("creation");
    assert!(!result.refresh_registration);
    assert_eq!(
        result.changes,
        vec![WorkspaceChange::Upsert(PathBuf::from("new.rs"))]
    );
}
#[test]
fn unknown_events_discard_cached_rules_before_reconciliation() {
    let temporary = tempfile::tempdir().expect("fixture");
    let policy = Arc::new(TestPolicy {
        excluded: temporary.path().join("blocked"),
        control_file: temporary.path().join(".rules"),
        invalidations: AtomicUsize::new(0),
    });
    let spec = RootSpec::new(temporary.path().to_path_buf(), policy.clone());
    let result = normalize_event(&spec, false, &Event::new(EventKind::Any)).expect("reconcile");
    assert_eq!(policy.invalidations.load(Ordering::Relaxed), 1);
    assert!(result.refresh_registration);
    assert_eq!(result.changes, vec![WorkspaceChange::Rescan]);
}
#[cfg(unix)]
#[test]
fn canonical_directory_events_and_rename_sources_use_the_discovered_alias() {
    let temporary = tempfile::tempdir().expect("fixture");
    let root = temporary.path().canonicalize().expect("root");
    let real = root.join("z-real");
    fs::create_dir(&real).expect("target directory");
    std::os::unix::fs::symlink(&real, root.join("a-alias")).expect("directory alias");
    let mut spec = RootSpec::new(root.clone(), Arc::new(crate::AllowAllPaths));
    spec.follow = true;
    let plan = watch_directories(&spec, false, &mut |_| Ok(())).expect("watch plan");
    assert!(plan.directories.contains(&root.join("a-alias")));
    assert!(!plan.directories.contains(&real));
    let event = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
        .add_path(real.join("old.rs"))
        .add_path(real.join("new.rs"));
    let translated = plan.aliases.translated_events(&event);
    assert_eq!(translated.len(), 2);
    assert_eq!(
        translated[0].kind,
        EventKind::Modify(ModifyKind::Name(RenameMode::From))
    );
    assert_eq!(translated[0].paths, vec![root.join("a-alias/old.rs")]);
    assert_eq!(
        translated[1].kind,
        EventKind::Modify(ModifyKind::Name(RenameMode::To))
    );
    assert_eq!(translated[1].paths, vec![root.join("a-alias/new.rs")]);
}

#[test]
fn replacement_directories_discard_cached_ignore_rules_before_matching() {
    let temporary = tempfile::tempdir().expect("fixture");
    let replacement = temporary.path().join("replacement");
    fs::create_dir(&replacement).expect("replacement directory");
    let policy = Arc::new(TestPolicy {
        excluded: temporary.path().join("blocked"),
        control_file: temporary.path().join(".rules"),
        invalidations: AtomicUsize::new(0),
    });
    let spec = RootSpec::new(temporary.path().to_path_buf(), policy.clone());
    let event = Event::new(EventKind::Create(CreateKind::Folder)).add_path(replacement);
    let result = normalize_event(&spec, false, &event).expect("new directory");
    assert_eq!(policy.invalidations.load(Ordering::Relaxed), 1);
    assert_eq!(
        result.changes,
        vec![WorkspaceChange::RescanDirectory("replacement".into())]
    );
}
#[derive(Debug)]
struct MarkerPolicy {
    directory: PathBuf,
    marker: PathBuf,
    controls: StdMutex<Vec<PathBuf>>,
}

impl PathPolicy for MarkerPolicy {
    fn includes_file(&self, path: &Path) -> Result<bool, HostError> {
        self.can_descend(path)
    }

    fn can_descend(&self, path: &Path) -> Result<bool, HostError> {
        if path.starts_with(&self.directory) && self.marker.exists() {
            *self.controls.lock().expect("controls") = vec![self.marker.clone()];
            return Ok(false);
        }
        Ok(!path.starts_with(&self.marker))
    }

    fn control_paths(&self) -> Vec<PathBuf> {
        self.controls.lock().expect("controls").clone()
    }
}

#[test]
fn a_dynamically_discovered_marker_keeps_only_the_rejected_directory_watch() {
    let temporary = tempfile::tempdir().expect("fixture");
    let directory = temporary.path().join("nested");
    let marker = directory.join(".git");
    fs::create_dir_all(marker.join("objects/deep")).expect("marker subtree");
    fs::create_dir_all(directory.join("src/deep")).expect("source subtree");
    let policy = Arc::new(MarkerPolicy {
        directory: directory.clone(),
        marker: marker.clone(),
        controls: StdMutex::new(Vec::new()),
    });
    let spec = RootSpec::new(temporary.path().to_path_buf(), policy);
    let (sender, _receiver) = mpsc::channel(32);
    let mut watcher = create_watcher(
        &spec,
        false,
        &sender,
        &Arc::new(AtomicBool::new(false)),
        &Arc::new(Notify::new()),
        Some(Duration::from_secs(60)),
    )
    .expect("watcher");
    assert!(
        watcher.registrations.contains_key(&directory),
        "retain marker observation"
    );
    assert!(!watcher.registrations.contains_key(&marker));
    assert!(!watcher.registrations.contains_key(&directory.join("src")));
    fs::remove_dir_all(&marker).expect("remove directory marker");
    watcher.refresh(&spec, false).expect("reopen subtree");
    assert!(
        watcher
            .registrations
            .contains_key(&directory.join("src/deep"))
    );
    fs::write(&marker, "marker file").expect("create file marker");
    watcher.refresh(&spec, false).expect("close subtree again");
    assert!(watcher.registrations.contains_key(&directory));
    assert!(!watcher.registrations.contains_key(&directory.join("src")));
    assert!(
        !watcher
            .registrations
            .contains_key(&directory.join("src/deep"))
    );
}

mod flush;
