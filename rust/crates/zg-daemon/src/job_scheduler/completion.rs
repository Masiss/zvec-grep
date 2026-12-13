use super::*;

#[track_caller]
pub(super) fn finish_cancelled(job: &ScheduledJob, message: &str) {
    let mut view = lock(&job.view);
    view.snapshot.state = JobState::Cancelled;
    view.snapshot.error = Some(job_error(EngineError::cancelled(message)));
}

pub(super) fn job_error(error: EngineError) -> JobError {
    let retryable = error.is_retryable();
    let mut report = error.into_report();
    report.message = redact_job_error_text(&report.message);
    report.help = report.help.map(|help| redact_job_error_text(&help));
    JobError { report, retryable }
}

pub(super) fn redact_job_error_text(message: &str) -> String {
    let redacted = zg_observability::redact_sensitive_text(message);
    let mut characters = redacted.chars();
    let mut truncated = characters
        .by_ref()
        .take(MAX_PERSISTED_ERROR_CHARS)
        .collect::<String>();
    if characters.next().is_some() {
        truncated.push('\u{2026}');
    }
    truncated
}

pub(super) async fn wait_for_job(
    job: &ScheduledJob,
    reporter: Option<zg_engine::api::index::progress::IndexProgressReporter>,
) -> IndexJobCompletion {
    let mut previous = None;
    loop {
        let notified = job.completed.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        // Observe completion before copying the snapshot so a terminal result can
        // never be returned with an earlier queued/running snapshot.
        let finished = job.finished.load(Ordering::Acquire);
        // Both halves come from one lock, and the guard is released before the
        // wait below: a terminal state is only ever observed with the value it
        // promises.
        let (snapshot, completion) = {
            let view = lock(&job.view);
            (
                view.snapshot.clone(),
                finished.then(|| view.result.clone()).flatten(),
            )
        };
        if let Some(reporter) = &reporter
            && snapshot.progress != previous
        {
            if let Some(progress) = &snapshot.progress {
                reporter.report(progress.clone());
            }
            previous.clone_from(&snapshot.progress);
        }
        if finished {
            return IndexJobCompletion {
                job: snapshot,
                result: completion,
            };
        }
        tokio::select! {
            () = notified => {},
            () = tokio::time::sleep(std::time::Duration::from_millis(100)), if reporter.is_some() => {},
        }
    }
}

pub(super) fn record_job_submit(root: &Path, reason: JobReason, id: Uuid, trace_id: Option<&str>) {
    if !zg_observability::enabled() {
        return;
    }
    let fields = serde_json::json!({
        "trace_id": trace_id.map(str::to_owned),
        "job_id": id.to_string(),
        "root_id": zg_observability::source_identity(root),
        "reason": match reason { JobReason::Manual => "manual", JobReason::Watch => "watch" },
        "state": "queued",
    });
    std::thread::spawn(move || zg_observability::emit("runtime", "runtime.job_submit", fields));
}

pub(super) fn record_job_attach(root: &Path, job_id: Uuid, trace_id: Option<&str>) {
    if !zg_observability::enabled() || trace_id.is_none() {
        return;
    }
    let fields = serde_json::json!({
        "trace_id": trace_id.map(str::to_owned),
        "job_id": job_id.to_string(),
        "root_id": zg_observability::source_identity(root),
        "event": "attached",
    });
    std::thread::spawn(move || zg_observability::emit("runtime", "runtime.job_attached", fields));
}

pub(super) fn record_job_state(
    event: &str,
    job: &ScheduledJob,
    snapshot: &IndexJobSnapshot,
    blocker: Option<Uuid>,
) {
    if !zg_observability::enabled() {
        return;
    }
    let waited = lock(&job.started_at)
        .unwrap_or(job.submitted_at)
        .saturating_duration_since(job.submitted_at)
        .as_millis();
    let fields = serde_json::json!({
        "trace_id": lock(&job.trace_id).clone(),
        "job_id": snapshot.id.to_string(),
        "root_id": zg_observability::source_identity(&snapshot.canonical_root),
        "reason": match snapshot.reason { JobReason::Manual => "manual", JobReason::Watch => "watch" },
        "state": match snapshot.state {
            JobState::Queued => "queued",
            JobState::Running => "running",
            JobState::Succeeded => "succeeded",
            JobState::Failed => "failed",
            JobState::Cancelled => "cancelled",
        },
        "phase": snapshot.progress.as_ref().map(|progress| format!("{:?}", progress.phase)),
        "waited_ms": waited,
        "blocking_job_id": blocker.map(|id| id.to_string()),
        "error_code": snapshot.error.as_ref().map(|error| error.report.code.clone()),
        "progress": snapshot.progress.as_ref().map(|progress| serde_json::json!({
            "files_indexed": progress.files_indexed,
            "files_total": progress.files_total,
            "files_failed": progress.files_failed,
            "detail": progress.detail,
        })),
    });
    let event = event.to_owned();
    std::thread::spawn(move || {
        let mut fields = fields;
        fields["resource"] = serde_json::to_value(zg_observability::resource_sample())
            .unwrap_or(serde_json::Value::Null);
        zg_observability::emit("runtime", &event, fields);
    });
}

pub(super) fn mark_finished(
    inner: &SchedulerInner,
    state: &mut SchedulerState,
    job: &ScheduledJob,
    blocker: Option<Uuid>,
) {
    let finished_snapshot = {
        let view = lock(&job.view);
        // Completion is only published for a terminal state, and a terminal
        // state that promises a result carries it, because both live in one cell.
        debug_assert!(view.snapshot.state.is_terminal());
        debug_assert!(view.publication_is_consistent());
        view.snapshot.clone()
    };
    record_job_state("runtime.job_finish", job, &finished_snapshot, blocker);
    // Queued cancellations never pass their options to the executor. Release
    // credentials and caller callbacks instead of pinning them in job history.
    lock(&job.options).take();
    state.finished_job_ids.push_back(job.id);
    while state.finished_job_ids.len() > MAX_RETAINED_FINISHED_JOBS {
        if let Some(oldest) = state.finished_job_ids.pop_front() {
            state.remove_finished_job(oldest);
        }
    }
    job.finished.store(true, Ordering::Release);
    job.completed.notify_waiters();
    if inner.outstanding.fetch_sub(1, Ordering::AcqRel) == 1 {
        inner.drained.notify_waiters();
    }
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

