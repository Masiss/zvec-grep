//! Foreground activity and idle retirement for resident workspace resources.

use std::{ops::Deref, sync::Arc, time::Duration};

use tokio::time::Instant;

use super::{WorkspaceRuntime, WorkspaceRuntimeManager, lock};

const DEFAULT_IDLE_TTL: Duration = Duration::from_hours(4);
const MAINTENANCE_INTERVAL: Duration = Duration::from_mins(1);
/// Deferred maintenance waits for a quiet period before settling idle debt.
const MAINTENANCE_QUIET: Duration = Duration::from_mins(10);

pub(super) struct RuntimeLifecycle {
    last_used: Instant,
    active: usize,
    retired: bool,
}

impl Default for RuntimeLifecycle {
    fn default() -> Self {
        Self {
            last_used: Instant::now(),
            active: 0,
            retired: false,
        }
    }
}

/// An admitted operation protects its runtime until completion or cancellation.
pub(super) struct RuntimeActivity {
    runtime: Arc<WorkspaceRuntime>,
    foreground: bool,
}

impl RuntimeActivity {
    pub(super) fn continuation(&self) -> Self {
        lock(&self.runtime.lifecycle).active += 1;
        Self {
            runtime: Arc::clone(&self.runtime),
            foreground: false,
        }
    }

    pub(super) fn begin(runtime: &Arc<WorkspaceRuntime>, foreground: bool) -> Option<Self> {
        let mut state = lock(&runtime.lifecycle);
        if state.retired {
            return None;
        }
        state.active += 1;
        if foreground {
            state.last_used = Instant::now();
        }
        Some(Self {
            runtime: Arc::clone(runtime),
            foreground,
        })
    }
}

impl Deref for RuntimeActivity {
    type Target = Arc<WorkspaceRuntime>;

    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}

impl Drop for RuntimeActivity {
    fn drop(&mut self) {
        let mut state = lock(&self.runtime.lifecycle);
        state.active -= 1;
        if self.foreground {
            state.last_used = Instant::now();
        }
    }
}

impl WorkspaceRuntimeManager {
    pub(crate) const DEFAULT_IDLE_TTL: Duration = DEFAULT_IDLE_TTL;

    pub(super) fn start_maintenance(&self) {
        let Some(idle_ttl) = self.inner.idle_ttl else {
            return;
        };
        let mut task = lock(&self.inner.maintenance);
        if task.is_some() || self.inner.closed.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let weak = Arc::downgrade(&self.inner);
        let shutdown = self.inner.shutdown.clone();
        let interval = idle_ttl.min(MAINTENANCE_INTERVAL);
        *task = Some(tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    () = tokio::time::sleep(interval) => {}
                }
                let Some(inner) = weak.upgrade() else { break };
                let manager = WorkspaceRuntimeManager { inner };
                manager.retire_idle(Instant::now()).await;
                manager.settle_idle_maintenance().await;
            }
        }));
    }

    /// Settles deferred maintenance for resident workspaces whose debt marker
    /// has been quiet for ten minutes and which have no active index job.
    pub(super) async fn settle_idle_maintenance(&self) {
        let roots: Vec<std::path::PathBuf> = lock(&self.inner.runtimes).keys().cloned().collect();
        for root in roots {
            if self.inner.scheduler.has_active_root(&root) {
                continue;
            }
            let marker = root.join(".zvec-grep/index/optimize.pending");
            if !debt_marker_is_quiet(&marker) {
                continue;
            }
            if let Err(error) = self.inner.executor.maintain(root).await {
                tracing::debug!(%error, "idle maintenance deferred");
            }
        }
    }

    pub(super) async fn retire_idle(&self, now: Instant) {
        let Some(idle_ttl) = self.inner.idle_ttl else {
            return;
        };
        let retired = {
            let mut runtimes = lock(&self.inner.runtimes);
            let mut retired = Vec::new();
            runtimes.retain(|root, runtime| {
                let mut state = lock(&runtime.lifecycle);
                if state.active != 0
                    || now.saturating_duration_since(state.last_used) < idle_ttl
                    || self.inner.scheduler.has_active_root(root)
                {
                    return true;
                }
                // Admission and history removal share the map lock. A replacement
                // runtime cannot submit a job that this retirement would cancel.
                state.retired = true;
                self.inner.scheduler.forget_root(root);
                retired.push(Arc::clone(runtime));
                false
            });
            retired
        };
        for runtime in retired {
            if let Err(error) = Self::close_watcher(&runtime).await {
                tracing::warn!(%error, root = %runtime.canonical_root.display(), "idle watcher close failed");
            }
        }
    }
}

impl WorkspaceRuntime {
    pub(super) fn retire(&self) {
        lock(&self.lifecycle).retired = true;
    }

    pub(super) fn is_retired(&self) -> bool {
        lock(&self.lifecycle).retired
    }
}

fn maintenance_quiet_with(get: impl Fn(&str) -> Option<String>) -> Duration {
    get("ZVEC_GREP_DAEMON_MAINTENANCE_QUIET_SECS")
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value >= 1)
        .map(Duration::from_secs)
        .unwrap_or(MAINTENANCE_QUIET)
}

fn maintenance_quiet() -> Duration {
    maintenance_quiet_with(|name| std::env::var(name).ok())
}

fn debt_marker_is_quiet(marker: &std::path::Path) -> bool {
    let Ok(modified) = std::fs::metadata(marker).and_then(|meta| meta.modified()) else {
        return false;
    };
    std::time::SystemTime::now()
        .duration_since(modified)
        .unwrap_or_default()
        >= maintenance_quiet()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debt_marker_quiet_requires_an_old_existing_marker() {
        let dir = tempfile::tempdir().expect("tempdir");
        let marker = dir.path().join("optimize.pending");
        assert!(!debt_marker_is_quiet(&marker));
        std::fs::write(&marker, b"pending:1\n").expect("write marker");
        assert!(!debt_marker_is_quiet(&marker));
        let old = std::time::SystemTime::now() - MAINTENANCE_QUIET - Duration::from_mins(1);
        std::fs::File::options()
            .write(true)
            .open(&marker)
            .expect("open marker")
            .set_modified(old)
            .expect("set mtime");
        assert!(debt_marker_is_quiet(&marker));
    }

    #[test]
    fn quiet_period_is_configurable_and_bounded() {
        assert_eq!(maintenance_quiet_with(|_| None), MAINTENANCE_QUIET);
        assert_eq!(
            maintenance_quiet_with(|_| Some("17".to_owned())),
            Duration::from_secs(17)
        );
        assert_eq!(
            maintenance_quiet_with(|_| Some("0".to_owned())),
            MAINTENANCE_QUIET
        );
    }
}

impl WorkspaceRuntimeManager {
    pub(super) async fn close_watcher(
        runtime: &WorkspaceRuntime,
    ) -> Result<(), super::WorkspaceRuntimeError> {
        let handle = runtime.watcher.lock().await.take();
        let Some(handle) = handle else {
            return Ok(());
        };
        runtime
            .watcher_active
            .store(false, std::sync::atomic::Ordering::Release);
        handle.close().await
    }
}
