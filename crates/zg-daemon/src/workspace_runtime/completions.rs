//! Detached index-completion accounting retained by job id.

use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::Notify;

pub(super) const MAX_RETAINED_DETACHED_COMPLETIONS: usize = 256;

pub(super) struct DetachedCompletion {
    pub(super) pending: AtomicUsize,
    changed: Notify,
}

impl DetachedCompletion {
    pub(super) fn new() -> Self {
        Self {
            pending: AtomicUsize::new(0),
            changed: Notify::new(),
        }
    }

    pub(super) fn begin(&self) {
        self.pending.fetch_add(1, Ordering::AcqRel);
    }

    pub(super) fn finish(&self) {
        self.pending.fetch_sub(1, Ordering::AcqRel);
        self.changed.notify_waiters();
    }

    pub(super) async fn wait(&self) {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.pending.load(Ordering::Acquire) == 0 {
                return;
            }
            notified.await;
        }
    }
}

