//! Process-level execution pool for CPU-bound model work.

use std::{
    num::NonZeroUsize,
    sync::{Arc, OnceLock},
    time::Instant,
};

use rayon::{ThreadPool, ThreadPoolBuilder};
use tokio::sync::oneshot;

use crate::models::spi::ModelError;

#[derive(Clone)]
pub(crate) struct ModelComputeRuntime {
    inner: Arc<ComputeInner>,
}

struct ComputeInner {
    pool: OnceLock<Result<ThreadPool, String>>,
    capacity: usize,
}

impl ModelComputeRuntime {
    pub(crate) fn shared() -> Self {
        static SHARED: OnceLock<ModelComputeRuntime> = OnceLock::new();
        SHARED
            .get_or_init(|| Self::with_capacity(default_capacity()))
            .clone()
    }

    fn with_capacity(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            inner: Arc::new(ComputeInner {
                pool: OnceLock::new(),
                capacity,
            }),
        }
    }

    pub(crate) async fn run<F, T>(&self, task: F) -> Result<T, ModelError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let pool = self.inner.pool()?;
        if std::env::var_os("ZVEC_P1_COMPUTE_ASYNC_TIMING").is_some() {
            let submitted = Instant::now();
            let (sender, receiver) = oneshot::channel();
            pool.spawn(move || {
                let worker_started = Instant::now();
                let result = task();
                let worker_finished = Instant::now();
                let _ = sender.send((result, worker_started, worker_finished));
            });
            let (result, worker_started, worker_finished) = receiver.await.map_err(|error| {
                ModelError::internal("Model compute worker failed").with_cause(error)
            })?;
            let caller_resumed = Instant::now();
            eprintln!(
                "[ZVEC_P1_COMPUTE_ASYNC] queue_us={} worker_us={} finish_to_resume_us={} caller_total_us={}",
                worker_started.duration_since(submitted).as_micros(),
                worker_finished.duration_since(worker_started).as_micros(),
                caller_resumed.duration_since(worker_finished).as_micros(),
                caller_resumed.duration_since(submitted).as_micros(),
            );
            Ok(result)
        } else {
            let (sender, receiver) = oneshot::channel();
            pool.spawn(move || {
                let _result = sender.send(task());
            });
            receiver.await.map_err(|error| {
                ModelError::internal("Model compute worker failed").with_cause(error)
            })
        }
    }
}

impl ComputeInner {
    fn pool(&self) -> Result<&ThreadPool, ModelError> {
        match self.pool.get_or_init(|| {
            ThreadPoolBuilder::new()
                .num_threads(self.capacity)
                .thread_name(|index| format!("zg-model-compute-{index}"))
                .build()
                .map_err(|error| error.to_string())
        }) {
            Ok(pool) => Ok(pool),
            Err(error) => {
                Err(ModelError::internal("Unable to create model compute pool").with_cause(error))
            }
        }
    }
}

impl Default for ModelComputeRuntime {
    fn default() -> Self {
        Self::shared()
    }
}

const DEFAULT_MAX_CAPACITY: usize = 8;

fn resolve_capacity(override_value: Option<&str>, available: usize) -> usize {
    override_value
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|&value| value > 0)
        .unwrap_or_else(|| available.min(DEFAULT_MAX_CAPACITY))
}

fn default_capacity() -> usize {
    resolve_capacity(
        std::env::var("ZVEC_GREP_MODEL_COMPUTE_THREADS")
            .ok()
            .as_deref(),
        std::thread::available_parallelism().map_or(1, NonZeroUsize::get),
    )
}

#[cfg(test)]
mod capacity_tests {
    use super::{DEFAULT_MAX_CAPACITY, resolve_capacity};

    #[test]
    fn unset_capacity_is_bounded_by_the_default_cap() {
        assert_eq!(resolve_capacity(None, 2), 2);
        assert_eq!(
            resolve_capacity(None, DEFAULT_MAX_CAPACITY + 4),
            DEFAULT_MAX_CAPACITY
        );
    }

    #[test]
    fn positive_override_wins_over_the_default_cap() {
        assert_eq!(resolve_capacity(Some("4"), 32), 4);
        assert_eq!(resolve_capacity(Some("16"), 32), 16);
    }

    #[test]
    fn invalid_or_zero_override_falls_back_to_the_default_cap() {
        assert_eq!(resolve_capacity(Some("0"), 32), DEFAULT_MAX_CAPACITY);
        assert_eq!(resolve_capacity(Some("-1"), 32), DEFAULT_MAX_CAPACITY);
        assert_eq!(resolve_capacity(Some("many"), 3), 3);
    }
}
