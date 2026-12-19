use super::completion::lock;
use super::*;

pub(super) fn has_selection_update(options: &IndexOptions) -> bool {
    options.reset_paths || options.scan != ScanRulesUpdate::default()
}

pub(super) fn needs_followup(
    reason: JobReason,
    active: &IndexJobSnapshot,
    options: &IndexOptions,
) -> bool {
    reason == JobReason::Watch
        || active.reason == JobReason::Watch
        || options.rebuild
        || has_selection_update(options)
}

pub(super) fn supersede_watch(
    reason: JobReason,
    active: &IndexJobSnapshot,
    active_job: &Arc<ScheduledJob>,
    options: &mut IndexOptions,
) {
    if reason != JobReason::Manual
        || active.reason != JobReason::Watch
        || active.state != JobState::Running
    {
        return;
    }
    if !options.changes.is_empty() && !options.rebuild {
        merge_changes(
            &mut options.changes,
            lock(&active_job.pending_changes).iter().cloned(),
        );
    }
    active_job.cancellation.cancel();
}

pub(super) fn merge_changes(
    current: &mut Vec<WorkspaceChange>,
    incoming: impl IntoIterator<Item = WorkspaceChange>,
) {
    let incoming = incoming.into_iter().collect::<Vec<_>>();
    if incoming.is_empty() {
        current.clear();
        return;
    }
    if current.is_empty() {
        return;
    }
    if incoming
        .iter()
        .any(|change| matches!(change, WorkspaceChange::Rescan))
    {
        *current = vec![WorkspaceChange::Rescan];
        return;
    }
    if current
        .iter()
        .any(|change| matches!(change, WorkspaceChange::Rescan))
    {
        return;
    }
    for change in incoming {
        if let Some(path) = change_path(&change) {
            current.retain(|existing| change_path(existing) != Some(path));
        }
        current.push(change);
    }
}

pub(super) fn merge_job_options(job: &ScheduledJob, incoming: IndexOptions) {
    let incoming_changes = incoming.changes.clone();
    let full_scan = incoming.changes.is_empty();
    if let Some(current) = lock(&job.options).as_mut() {
        current.merge_from(incoming);
    }
    let mut pending = lock(&job.pending_changes);
    if full_scan {
        pending.clear();
    } else {
        merge_changes(&mut pending, incoming_changes);
    }
}

pub(super) fn change_path(
    change: &zg_engine::api::index::options::WorkspaceChange,
) -> Option<&std::path::Path> {
    use zg_engine::api::index::options::WorkspaceChange;
    match change {
        WorkspaceChange::Upsert(path)
        | WorkspaceChange::Delete(path)
        | WorkspaceChange::RescanDirectory(path)
        | WorkspaceChange::DeletePrefix(path) => Some(path),
        WorkspaceChange::Rescan => None,
    }
}
