//! Index run execution (extracted from service.rs).

use super::*;

impl WorkspaceIndexService {
    #[expect(
        clippy::too_many_lines,
        reason = "index locking, staged storage selection, pipeline execution, close, and publication order are coupled"
    )]
    pub(super) async fn run_index(
        &self,
        workspace: &Workspace,
        rebuilding: bool,
        models: Vec<ModelRuntimeLease>,
        options: &IndexOptions,
        home_lock: Arc<LockGuard>,
        mut precomputed_plan: Option<PlannedPass>,
    ) -> Result<
        (
            (IndexResult, Option<freshness_probe::TreeDigest>),
            Option<IndexProgress>,
        ),
        EngineError,
    > {
        let run_index_started = std::time::Instant::now();
        // No-op passes return before this point. Any call here is a real write,
        // so the conservative accelerator/legacy-auto contract applies.
        Self::ensure_incremental_write_is_safe(workspace, rebuilding)?;
        let storage_path = if rebuilding {
            workspace.layout().staged_index_dir()
        } else {
            workspace.layout().index_dir()
        };
        // A config-only workspace is not always marked as rebuilding, but its
        // first write still creates the index a query will use. Inspect before
        // opening storage: opening creates the native collections.
        let (fresh_storage, storage_is_empty) = inspect_storage_freshness(storage_path)?;
        // Enable the no-old-rows writer only for an explicitly staged rebuild
        // or a storage directory that is truly empty before opening collections.
        let fresh_generation = rebuilding || storage_is_empty;
        let storage_options = WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: storage_path.to_path_buf(),
            embeddings: models.iter().map(|model| model.info().clone()).collect(),
        };
        // A fresh generation streams through the micro-batch writer; an existing
        // one replaces files individually. This is the only place the mode is
        // chosen for a run.
        let mode = if fresh_generation {
            StoreMode::BulkIngestion
        } else {
            StoreMode::Incremental
        };
        let storage = IndexStore::open_with(
            storage_options,
            mode,
            workspace.maintenance_config().cloned(),
        )?;
        if rebuilding || fresh_storage {
            storage.force_maintenance()?;
        }
        if let Some(planned) = precomputed_plan.as_mut() {
            planned.resolve_candidate_ids(&storage)?;
        }
        resource_profile::snapshot(
            "storage_opened",
            json!({
                "elapsed_us": run_index_started.elapsed().as_micros(),
                "fresh_generation": fresh_generation,
                "storage_is_empty": storage_is_empty,
            }),
        );
        let writer = self.writers.register(
            crate::workspace::writer::WriterSession::new(
                storage,
                models,
                workspace.clone(),
                home_lock,
            ),
            !rebuilding,
        );
        // Shared owners for spawned embedding tasks: the session keeps its
        // own counted leases in `models`; these Arc leases share the same
        // runtime entries without acquiring additional counted leases, so
        // lease accounting (and idle retirement) is unchanged.
        let embedding_models: Arc<[Arc<dyn IndexEmbeddingRuntime>]> = writer
            .session
            .models
            .iter()
            .map(|model| Arc::clone(&model.shared_ref()) as Arc<dyn IndexEmbeddingRuntime>)
            .collect::<Vec<_>>()
            .into();
        let completion = Arc::new(Mutex::new(None));
        let pipeline_progress = options.on_progress.as_ref().map(|reporter| {
            let reporter = reporter.clone();
            let completion = Arc::clone(&completion);
            crate::api::index::progress::IndexProgressReporter::new(move |progress| {
                if progress.phase == crate::api::index::progress::IndexProgressPhase::Done {
                    *crate::utils::lock_mutex(&completion) = Some(progress);
                } else {
                    reporter.report(progress);
                }
            })
        });
        let result = index_workspace_with_digest(
            &IndexingContext {
                workspace,
                storage: &*writer.session.storage,
                commit_storage: Some(Arc::clone(&writer.session.storage)
                    as Arc<dyn super::super::storage::IndexStorage>),
                scanner: &self.scanner,
                embedding_models: Arc::clone(&embedding_models),
                embedding_concurrency: options.embedding_concurrency,
                on_progress: pipeline_progress,
                signal: options.signal.clone(),
                changes: &options.changes,
            },
            precomputed_plan,
        )
        .await;
        #[cfg(test)]
        let result = result.and_then(|(indexed, tree_digest)| {
            // Exercise service cleanup when the indexing pipeline fails to finalize storage.
            if self.fail_index_completion {
                Err(EngineError::storage_failure(
                    "injected finalization failure",
                ))
            } else {
                Ok((indexed, tree_digest))
            }
        });
        let completed = crate::utils::lock_mutex(&completion).take();
        if result.is_ok()
            && let (Some(reporter), Some(progress)) = (&options.on_progress, &completed)
        {
            // Optimization has finished, but closing storage and publishing the
            // manifest still take time. Keep that work visible without reporting
            // Done before the active generation is durable.
            reporter.report(IndexProgress {
                phase: crate::api::index::progress::IndexProgressPhase::Finalizing,
                detail: Some(DETAIL_SAVING_INDEX.to_owned()),
                ..progress.clone()
            });
        }
        // Flush writes and close storage before the active manifest can select
        // the completed generation.
        resource_profile::snapshot("storage_close_start", json!({}));
        writer.retire().await;
        let close_result = writer.session.storage.close();
        resource_profile::snapshot(
            "storage_close_end",
            json!({"success": close_result.is_ok()}),
        );
        // The pass is over and storage is closed, so nothing it freed can be
        // needed again. glibc does not walk secondary arenas on `free`, which
        // leaves gigabytes resident in a process that stays alive.
        let released = zg_zvec_fp16::trim_heap();
        resource_profile::snapshot("heap_trim_end", json!({"released": released}));
        let (indexed, tree_digest) = result?;
        close_result?;
        if options
            .signal
            .as_ref()
            .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
        {
            return Err(EngineError::cancelled(
                "indexing was cancelled before publication",
            ));
        }
        Ok(((indexed, tree_digest), completed))
    }
}
