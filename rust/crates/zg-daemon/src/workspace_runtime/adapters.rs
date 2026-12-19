//! Engine-backed index executor and watcher factory adapters.

use std::{path::PathBuf, sync::Arc};

use zg_engine::{
    EngineError, ZvecGrep,
    api::{
        index::{IndexOptions, IndexResult},
        info::InfoOptions,
    },
};
use zg_host_native::{
    HostError, TaskControl, WatchRequest, WorkspaceWatchSessionPort, WorkspaceWatcherFactoryPort,
};

use crate::job_scheduler::IndexExecutor;

pub(super) struct ZvecGrepIndexExecutor {
    pub(super) engine: Arc<ZvecGrep>,
}

#[async_trait::async_trait]
impl IndexExecutor for ZvecGrepIndexExecutor {
    async fn index(&self, options: IndexOptions) -> Result<IndexResult, EngineError> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
        let signal = options.signal.clone().unwrap_or_default();
        loop {
            let result = self.engine.index(options.clone()).await;
            if !result
                .as_ref()
                .is_err_and(|error| error.code() == EngineError::RESOURCE_BUSY)
                || tokio::time::Instant::now() >= deadline
            {
                return result;
            }
            // Resident reads may briefly own the lock. Retry only lock contention,
            // retaining cancellation and the original one-operation request.
            tokio::select! {
                () = signal.cancelled() => return Err(EngineError::cancelled("index request was cancelled")),
                () = tokio::time::sleep_until((tokio::time::Instant::now()
                    + std::time::Duration::from_millis(50)).min(deadline)) => {}
            }
        }
    }

    async fn drop_index(&self, options: InfoOptions) -> Result<bool, EngineError> {
        self.engine.drop_index(options).await
    }

    async fn maintain(&self, root: PathBuf) -> Result<(), EngineError> {
        self.engine.maintain(root).await
    }
}

pub(super) struct EngineWatcherFactory {
    pub(super) engine: Arc<ZvecGrep>,
}

#[async_trait::async_trait]
impl WorkspaceWatcherFactoryPort for EngineWatcherFactory {
    async fn watch(
        &self,
        request: &WatchRequest,
        control: &TaskControl,
    ) -> Result<Arc<dyn WorkspaceWatchSessionPort>, HostError> {
        self.engine
            .watch_workspace(&request.root.path, control)
            .await
            .map_err(|error| HostError::storage_failure("engine-file-selection", error.to_string()))
    }
}
