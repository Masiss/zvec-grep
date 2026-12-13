//! Single-flight status inspection and cached index-status snapshots.

use std::sync::Mutex;

use tokio::sync::Notify;
use zg_engine::api::info::{InfoResult, result::IndexStatusSnapshot};

use super::lock;
use crate::job_scheduler::JobState;

/// Single-flight for status inspections: concurrent `info` calls on one
/// workspace share the leader's observation instead of queueing behind the
/// inspection mutex and each re-reading disk serially (the status-burst
/// latency in ENGINE-PERF-20261202 §4). This is not a TTL cache: the leader
/// still runs the full epoch/job-validated inspection, followers only join
/// an inspection that is already in flight, and a failed inspection is
/// never shared (followers contend to become the next leader).
pub(super) struct StatusFlight {
    inner: Mutex<StatusFlightInner>,
    changed: Notify,
}

#[derive(Default)]
struct StatusFlightInner {
    running: bool,
    result: Option<InfoResult>,
}

pub(super) struct StatusFlightGuard<'a> {
    flight: &'a StatusFlight,
}

impl Drop for StatusFlightGuard<'_> {
    fn drop(&mut self) {
        // Also runs when the leader future is cancelled mid-inspection, so
        // followers can never wait on a flight whose leader is gone.
        lock(&self.flight.inner).running = false;
        self.flight.changed.notify_waiters();
    }
}

impl StatusFlight {
    pub(super) fn new() -> Self {
        Self {
            inner: Mutex::new(StatusFlightInner::default()),
            changed: Notify::new(),
        }
    }

    /// Claims leadership, or returns `None` when a flight is already running.
    pub(super) fn claim(&self) -> Option<StatusFlightGuard<'_>> {
        let mut inner = lock(&self.inner);
        if inner.running {
            return None;
        }
        inner.running = true;
        inner.result = None;
        drop(inner);
        Some(StatusFlightGuard { flight: self })
    }

    pub(super) fn finish(&self, result: Option<&InfoResult>) {
        lock(&self.inner).result = result.cloned();
        self.changed.notify_waiters();
    }

    /// Waits for the running flight; `Some` is the shared observation,
    /// `None` means the leader failed or vanished and the caller should
    /// contend for leadership itself.
    pub(super) async fn join(&self) -> Option<InfoResult> {
        // Only an observation whose flight was already running when this
        // caller arrived may be shared; a result left over from a finished
        // flight is stale and must trigger a fresh inspection instead.
        let mut saw_running = false;
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let inner = lock(&self.inner);
                if inner.running {
                    saw_running = true;
                } else if saw_running {
                    return inner.result.clone();
                } else {
                    return None;
                }
            }
            notified.await;
        }
    }
}

/// The epoch prevents a scan started before a mutation from restoring an invalidated snapshot.
#[derive(Default)]
pub(super) struct CachedIndexStatus {
    pub(super) epoch: u64,
    pub(super) snapshot: Option<IndexStatusSnapshot>,
    /// Full refreshes may use these counts until a mutation or completion makes them obsolete.
    pub(super) completion_baseline: Option<IndexStatusSnapshot>,
    /// Invalidating a snapshot does not repair the unfinished files it observed.
    pub(super) needs_repair: bool,
    pub(super) job: Option<(uuid::Uuid, JobState)>,
}

impl CachedIndexStatus {
    pub(super) fn invalidate(&mut self) -> u64 {
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(snapshot) = self.snapshot.take() {
            self.completion_baseline = Some(snapshot);
        }
        self.epoch
    }

    pub(super) fn record(
        &mut self,
        epoch: u64,
        info: &InfoResult,
        job: Option<(uuid::Uuid, JobState)>,
    ) -> bool {
        if self.epoch != epoch {
            return false;
        }
        self.job = job;
        let snapshot = IndexStatusSnapshot {
            status: info.index_status(),
            stats: info.status.clone(),
            checked_epoch_ms: u64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis(),
            )
            .unwrap_or(u64::MAX),
        };
        self.needs_repair = matches!(
            snapshot.status,
            zg_engine::api::info::result::IndexStatus::Stale
                | zg_engine::api::info::result::IndexStatus::Failed
        );
        self.completion_baseline = Some(snapshot.clone());
        self.snapshot = Some(snapshot);
        true
    }
}
