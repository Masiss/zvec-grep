use std::{
    collections::BTreeMap,
    env, fmt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio_util::sync::CancellationToken;
use zg_host_native::NativeScanner;

use super::freshness::{
    Action, Freshness, ManifestEvidence, PendingWork, Request, SourceEvidence, StorageEvidence,
};
use super::freshness_probe;
use super::resource_profile;

use crate::{
    EngineError,
    api::{
        index::{
            IndexOptions, IndexResult,
            options::EmbeddingModelSpec,
            progress::{DETAIL_SAVING_INDEX, IndexProgress},
        },
        info::{
            InfoOptions, InfoResult,
            result::{IndexCompatibility, InfoSource, WorkspaceIndexInfo, WorkspaceIndexPolicy},
        },
    },
    domain::{
        IndexDescriptor, IndexState, MaintenanceConfig, Workspace, WorkspaceLayout,
        model::{Device, EncryptedApiKey, ModelConfig},
    },
    models::{
        ModelError, ModelRuntimeLease, ModelRuntimeManager, ModelRuntimeRequest,
        ResolveEmbeddingReferenceOptions, resolve_embedding_reference, resolve_index_concurrency,
    },
    storage::{IndexStore, StoreMode, types::WorkspaceIndexStorageOptions},
    utils::{directory_exists, resolve_directory},
    workspace::{
        CURRENT_INDEX_VERSION,
        credentials::{decrypt_api_key, delete_credentials_key, encrypt_api_key},
        find_nearest_workspace,
        index::{
            discard_build, drop_index_storage, preflight_rebuild, prepare_build, publish_build,
            recover_build, recover_build_for_rebuild,
        },
        lock::{LockGuard, LockMode, LockWait},
        manifest::{
            ManifestState, delete_workspace_manifest, inspect_workspace_manifest,
            read_workspace_manifest, write_workspace_manifest,
        },
    },
};

use super::clean_scan;
use super::pipeline::{
    IndexEmbeddingRuntime, IndexingContext, get_workspace_index_status,
    index_workspace_with_digest,
};

const DEFAULT_LOCAL_EMBEDDING: &str = "local/potion-code-16m-v2";

fn inspect_storage_freshness(storage_path: &Path) -> Result<(bool, bool), EngineError> {
    let entries = match std::fs::read_dir(storage_path) {
        Ok(entries) => entries.collect::<Result<Vec<_>, _>>().map_err(|error| {
            EngineError::storage_failure(format!(
                "inspect index storage {}: {error}",
                storage_path.display()
            ))
        })?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((true, true));
        }
        Err(error) => {
            return Err(EngineError::storage_failure(format!(
                "inspect index storage {}: {error}",
                storage_path.display()
            )));
        }
    };
    let fresh_storage = !entries.iter().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .starts_with("fragments_")
    });
    Ok((fresh_storage, entries.is_empty()))
}

#[derive(Clone)]
pub(crate) struct WorkspaceIndexService {
    pub(crate) writers: crate::pipelines::indexed_search::writer::WriterContexts,
    scanner: NativeScanner,
    #[cfg(test)]
    fail_index_completion: bool,
}

impl WorkspaceIndexService {
    pub(crate) fn new() -> Self {
        Self {
            writers: crate::pipelines::indexed_search::writer::WriterContexts::default(),
            scanner: NativeScanner::default(),
            #[cfg(test)]
            fail_index_completion: false,
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "lock, validation, recovery, fast-path preflight and publication form one ordered protocol"
    )]
    pub(crate) async fn index(
        &self,
        models: &ModelRuntimeManager,
        mut options: IndexOptions,
    ) -> Result<IndexResult, EngineError> {
        resource_profile::snapshot("service_index_start", json!({}));
        let service_started = std::time::Instant::now();
        normalize_model_paths(&mut options)?;
        let requested_root = resolve_directory(options.root.as_deref())?;
        let layout = WorkspaceLayout::new(requested_root.join(".zvec-grep"))?;
        options.root = Some(requested_root.clone());
        if options.require_existing_index && !layout.has_manifest()? {
            return Err(missing_refresh_index(&requested_root));
        }
        let home_lock = Arc::new(
            LockWait::new(options.signal.as_ref(), options.lock_timeout_ms)?
                .acquire(
                    &requested_root,
                    &layout,
                    LockMode::Exclusive,
                    if options.rebuild {
                        "index.rebuild"
                    } else {
                        "index"
                    },
                )
                .await?,
        );
        // Check the on-disk version before any recovery or storage mutation.
        let existing = load_index_workspace(&requested_root, &layout, &options)?;
        // Validate selection before recovery, storage, or model mutations.
        options.scan.normalize_ignore_paths(&requested_root)?;
        let scan = resolve_scan(existing.as_ref().map(Workspace::scan), &options)?;
        crate::file_selection::ScanPolicy::new(&requested_root, &scan)?;
        // A stored index whose collections cannot be opened is not usable: neither the
        // clean-scan cache nor an incremental pass may answer for it. The probe opens
        // every native collection, so a record of a recent successful verify lets a
        // no-op pass skip it; anything doubtful falls back to the probe.
        let stored_index =
            !options.rebuild && existing.as_ref().is_some_and(Workspace::index_enabled);
        let trusted = stored_index && crate::storage::health::trusted(layout.index_dir());
        let probe = if stored_index && !trusted {
            stored_index_probe(&layout)
        } else {
            StoredIndexProbe::Indeterminate
        };
        let stored_unusable = probe == StoredIndexProbe::Unusable;
        if stored_unusable {
            let _ = crate::storage::health::remove(layout.index_dir());
            tracing::warn!(
                root = %requested_root.display(),
                "stored index storage is unreadable; rebuilding it instead of failing"
            );
            clean_scan::invalidate(layout.storage_dir());
        } else if probe == StoredIndexProbe::Verified {
            // The probe above verified this exact state; remember it so the next
            // no-op does not open every collection again.
            if let Err(error) = crate::storage::health::write(layout.index_dir()) {
                tracing::debug!(%error, "could not record verified storage state");
            }
        }
        let clean_scan_state = if stored_unusable {
            Some(CleanScanPlan::unusable_storage())
        } else {
            verify_clean_scan_before_index(&requested_root, &layout, existing.as_ref(), &options)?
        };
        let Some(plan) = clean_scan_state else {
            return Ok(IndexResult::default());
        };
        let CleanScanPlan {
            eligible: clean_scan_eligible,
            source_before_index,
            source_checked,
            hit: _,
        } = plan.clone();

        let manifest = if existing.as_ref().is_some_and(Workspace::index_enabled) {
            ManifestEvidence::Current
        } else {
            ManifestEvidence::Missing
        };
        let storage = if stored_unusable {
            StorageEvidence::Unusable("stored index storage is unreadable".to_owned())
        } else if probe == StoredIndexProbe::Verified {
            StorageEvidence::Verified
        } else {
            StorageEvidence::Even
        };
        // `pending` needs recovery to have run, and recovery is chosen below, so
        // the first decision leaves it unsettled. That cannot change the outcomes
        // it is used for: `Skip` and `RebuildThenPass` never read `pending`.
        let freshness = Freshness {
            manifest,
            source: plan.source_evidence(),
            storage,
            pending: PendingWork::Owed,
        };
        let early = freshness.next_action(Request {
            rebuild: options.rebuild,
        });
        if early == Action::Skip {
            return Ok(IndexResult::default());
        }
        if options.rebuild {
            recover_build_for_rebuild(&layout)?;
        } else {
            recover_build(&layout)?;
        }
        if options
            .signal
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            clean_scan::invalidate(layout.storage_dir());
            return Err(EngineError::cancelled(
                "indexing was cancelled before model preparation",
            ));
        }
        let rebuilding = early == Action::RebuildThenPass
            || !existing.as_ref().is_some_and(Workspace::index_enabled);
        let (workspace, acquired) = prepare_workspace_index(
            models,
            &requested_root,
            &layout,
            existing.as_ref(),
            &mut options,
            scan,
            rebuilding,
        )?;
        let source_before_pipeline = clean_scan_source_before_pipeline(
            &requested_root,
            &layout,
            clean_scan_eligible,
            rebuilding,
            source_checked,
            source_before_index.as_deref(),
            &options,
        )?;
        resource_profile::snapshot(
            "service_clean_scan_ready",
            json!({
                "elapsed_us": service_started.elapsed().as_micros(),
                "eligible": clean_scan_eligible,
                "rebuilding": rebuilding,
            }),
        );
        // Read-only no-op preflight: when the workspace configuration matches the
        // active manifest and nothing durable is owed, a pass that would change
        // no file state must not open native storage read-write, flush, optimize
        // or republish. The scan/diff below uses the same helper as the real pass.
        let debt = workspace
            .layout()
            .index_dir()
            .join("optimize.pending")
            .exists();
        let pending = if debt || crate::workspace::index::needs_recovery(&layout)? {
            PendingWork::Owed
        } else {
            PendingWork::Settled
        };
        let action = Freshness {
            pending,
            ..freshness
        }
        .next_action(Request {
            rebuild: options.rebuild,
        });
        if action == Action::TryNoopPass
            && manifest_state_matches(&workspace, existing.as_ref(), &layout)
            && let Some(result) = self
                .read_only_noop_pass(
                    &workspace,
                    &options,
                    Arc::clone(&home_lock),
                    existing.as_ref().map(Workspace::updated_epoch_ms),
                )
                .await?
        {
            // A no-op pass proves the tree against stored snapshots but must
            // not leave a stale or missing clean-scan seal behind: without
            // this, a workspace whose seal was lost (or whose settings
            // changed, e.g. after being moved) would take the no-op path on
            // every refresh and never re-arm the fast path. Publishing the
            // seal is bounded by the seal limits and simply does nothing
            // when the tree is too large to seal.
            if clean_scan_eligible && source_before_pipeline.is_some() {
                clean_scan::publish(
                    workspace.layout().storage_dir(),
                    &requested_root,
                    workspace.layout().index_dir(),
                    &workspace,
                    &options,
                    source_before_pipeline.as_deref(),
                    options.signal.as_ref(),
                );
            }
            resource_profile::snapshot(
                "service_noop_done",
                json!({"elapsed_us": service_started.elapsed().as_micros()}),
            );
            report_index_completion(&options, None);
            return Ok(result);
        }
        if rebuilding {
            options.changes.clear();
            if let Some(active) = existing.as_ref() {
                preflight_rebuild(layout.storage_dir(), active.layout().index_dir())?;
            }
            prepare_build(&workspace)?;
        }
        // Freshness sidecar: bracket the pass with metadata captures. The
        // sidecar is only renewed when the tree is identical on both sides,
        // which is what makes a later hit mean the stored snapshots answer.
        // A whole-tree pass already discovers the tree in its plan, so its
        // digest doubles as the pre-pass capture and no separate walk is
        // taken; scoped passes (explicit changes) still capture first.
        let freshness_before = if options.changes.is_empty() {
            None
        } else {
            freshness_probe::capture(&self.scanner, &workspace, options.signal.clone()).await
        };
        resource_profile::snapshot(
            "service_run_index_start",
            json!({
                "elapsed_us": service_started.elapsed().as_micros(),
                "rebuilding": rebuilding,
            }),
        );
        let result = self
            .run_index(
                &workspace,
                rebuilding,
                acquired,
                &options,
                Arc::clone(&home_lock),
            )
            .await;
        resource_profile::snapshot(
            "service_run_index_end",
            json!({
                "elapsed_us": service_started.elapsed().as_micros(),
                "success": result.is_ok(),
                "rebuilding": rebuilding,
            }),
        );
        if result.is_err() && rebuilding {
            let _ = discard_build(&workspace);
        }
        let ((indexed, plan_digest), completed) = result?;
        // Every non-fast-path pass publishes, exactly as before. Skipping the
        // manifest rewrite is reserved for the read-only preflight, which has
        // proven that storage and manifest already agree.
        resource_profile::snapshot(
            "workspace_publish_start",
            json!({
                "elapsed_us": service_started.elapsed().as_micros(),
                "rebuilding": rebuilding,
            }),
        );
        let published_at = epoch_millis();
        // The post-pass walk only feeds the settled-sidecar write below;
        // skip its full-tree discovery entirely when that write cannot
        // happen (no pre-pass digest, or failed/pending files).
        let failed_or_pending = indexed.files_failed > 0 || indexed.files_pending > 0;
        let freshness_after = if (plan_digest.is_some() || freshness_before.is_some())
            && !failed_or_pending
        {
            freshness_probe::capture(&self.scanner, &workspace, options.signal.clone()).await
        } else {
            None
        };
        freshness_probe::write_if_settled(
            workspace.layout(),
            &workspace,
            published_at,
            plan_digest.as_ref().or(freshness_before.as_ref()),
            freshness_after.as_ref(),
            failed_or_pending,
        );
        publish_index_state(
            workspace,
            rebuilding,
            published_at,
            &requested_root,
            clean_scan_eligible,
            &options,
            source_before_pipeline.as_deref(),
        )?;
        resource_profile::snapshot(
            "workspace_publish_end",
            json!({
                "elapsed_us": service_started.elapsed().as_micros(),
                "rebuilding": rebuilding,
            }),
        );
        report_index_completion(&options, completed);
        Ok(indexed)
    }

    /// Settles deferred maintenance for an idle workspace: opens the index
    /// read-write, flushes dirty collections and runs at most one global
    /// maintenance action. No scan, model load or embedding is performed.
    pub(crate) async fn maintain(&self, root: std::path::PathBuf) -> Result<(), EngineError> {
        let requested_root = resolve_directory(Some(&root))?;
        let layout = WorkspaceLayout::new(requested_root.join(".zvec-grep"))?;
        let _lock = LockWait::new(None, Some(2_000))?
            .acquire(&requested_root, &layout, LockMode::Exclusive, "maintain")
            .await?;
        let storage_path = layout.index_dir().to_path_buf();
        let embeddings = crate::storage::load_schema(
            &storage_path,
            WorkspaceIndexStorageOptions::ReadOnly {
                storage_path: storage_path.clone(),
            },
        )?;
        let maintenance_config = read_workspace_manifest(&requested_root, &layout)?
            .and_then(|workspace| workspace.maintenance_config().cloned());
        let storage = IndexStore::open_with(
            WorkspaceIndexStorageOptions::ReadWrite {
                storage_path,
                embeddings,
            },
            StoreMode::Incremental,
            maintenance_config,
        )?;
        let result = storage.finalize_writes();
        let close = storage.close();
        result?;
        close
    }

    /// Returns `Some` only when the read-only plan proves the pass would change
    /// nothing. Any error falls through to the full path.
    async fn read_only_noop_pass(
        &self,
        workspace: &Workspace,
        options: &IndexOptions,
        _home_lock: Arc<LockGuard>,
        published_ms: Option<u64>,
    ) -> Result<Option<IndexResult>, EngineError> {
        let started = std::time::Instant::now();
        let storage = match IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
            storage_path: workspace.layout().index_dir().to_path_buf(),
        }) {
            Ok(storage) => storage,
            Err(error) => {
                tracing::debug!(%error, "no-op preflight skipped: storage cannot be opened read-only");
                return Ok(None);
            }
        };
        let planned = crate::pipelines::indexing::pipeline::plan_pass(
            workspace,
            &storage,
            &self.scanner,
            &options.changes,
            options.signal.clone(),
            crate::pipelines::indexing::pipeline::PlanOptions {
                retry_paths: None,
                resolve_ids: false,
                published_ms,
            },
        )
        .await;
        let close = storage.close();
        let planned = match planned {
            Ok(planned) => planned,
            Err(error) => {
                tracing::debug!(%error, "no-op preflight skipped: planning failed");
                return Ok(None);
            }
        };
        close?;
        if planned.has_work() || !planned.published_state_current {
            // Either there is work, or a previous pass committed rows without
            // publishing: fall through so the pass publishes the manifest.
            return Ok(None);
        }
        if let Some(reporter) = &options.on_progress {
            reporter.report(
                crate::api::index::progress::IndexProgress::phase(
                    crate::api::index::progress::IndexProgressPhase::Done,
                )
                .files(planned.scanned_len, 0, 0)
                .detail("index is already up to date"),
            );
        }
        Ok(Some(IndexResult {
            files_scanned: planned.scanned_len,
            files_unchanged: planned.unchanged(),
            duration_micros: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
            skipped: planned.skipped,
            skipped_counts: planned.skipped_counts,
            ..IndexResult::default()
        }))
    }

    fn ensure_incremental_write_is_safe(
        workspace: &Workspace,
        rebuilding: bool,
    ) -> Result<(), EngineError> {
        let Some(descriptor) = workspace.index().descriptor() else {
            return Ok(());
        };
        for config in descriptor.embedding_configs().values() {
            Self::ensure_device_write_is_safe(config.device, rebuilding)?;
        }
        Ok(())
    }

    fn ensure_device_write_is_safe(
        device: Option<Device>,
        rebuilding: bool,
    ) -> Result<(), EngineError> {
        match device {
            Some(Device::Auto) => Err(EngineError::unsupported(
                "legacy auto-device indexes do not have a concrete execution identity",
            )
            .with_help(if rebuilding {
                "Rebuild with an explicit --device cpu, vulkan, cuda, or metal; do not infer the legacy backend."
            } else {
                "This index is read-only for queries. Rebuild with an explicit --device before any incremental write."
            })),
            Some(Device::Vulkan | Device::Cuda | Device::Metal) if !rebuilding => {
                Err(EngineError::unsupported(
                    "incremental writes to accelerator-backed indexes are not supported",
                )
                .with_help(
                    "Use --rebuild=true to regenerate the index with one explicit execution identity; query-only access remains available.",
                ))
            }
            _ => Ok(()),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "index locking, staged storage selection, pipeline execution, close, and publication order are coupled"
    )]
    async fn run_index(
        &self,
        workspace: &Workspace,
        rebuilding: bool,
        models: Vec<ModelRuntimeLease>,
        options: &IndexOptions,
        home_lock: Arc<LockGuard>,
    ) -> Result<((IndexResult, Option<freshness_probe::TreeDigest>), Option<IndexProgress>), EngineError> {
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
        resource_profile::snapshot(
            "storage_opened",
            json!({
                "elapsed_us": run_index_started.elapsed().as_micros(),
                "fresh_generation": fresh_generation,
                "storage_is_empty": storage_is_empty,
            }),
        );
        let writer = self.writers.register(
            crate::pipelines::indexed_search::writer::WriterSession::new(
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
            .map(|model| {
                Arc::clone(&model.shared_ref()) as Arc<dyn IndexEmbeddingRuntime>
            })
            .collect::<Vec<_>>()
            .into();
        let completion = Arc::new(Mutex::new(None));
        let pipeline_progress = options.on_progress.as_ref().map(|reporter| {
            let reporter = reporter.clone();
            let completion = Arc::clone(&completion);
            crate::api::index::progress::IndexProgressReporter::new(move |progress| {
                if progress.phase == crate::api::index::progress::IndexProgressPhase::Done {
                    *completion
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(progress);
                } else {
                    reporter.report(progress);
                }
            })
        });
        let result = index_workspace_with_digest(&IndexingContext {
            workspace,
            storage: &*writer.session.storage,
            commit_storage: Some(
                Arc::clone(&writer.session.storage) as Arc<dyn super::storage::IndexStorage>,
            ),
            scanner: &self.scanner,
            embedding_models: Arc::clone(&embedding_models),
            embedding_concurrency: options.embedding_concurrency,
            on_progress: pipeline_progress,
            signal: options.signal.clone(),
            changes: &options.changes,
        })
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
        let completed = completion
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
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

    pub(in crate::pipelines) async fn workspace_needs_refresh(
        &self,
        source_root: &Path,
        layout: &WorkspaceLayout,
        wait: &LockWait<'_>,
        signal: Option<CancellationToken>,
    ) -> Result<bool, EngineError> {
        let _lock = wait
            .acquire(source_root, layout, LockMode::Shared, "context.refresh")
            .await?;
        let Some(workspace) = read_workspace_manifest(source_root, layout)? else {
            return Ok(false);
        };
        if !workspace.index_enabled() {
            return Ok(false);
        }
        // Metadata proof first: a sidecar from the publishing pass can answer
        // without opening storage or loading every stored file record. Any
        // doubt falls through to the full status check below.
        if freshness_probe::proves_unchanged(&self.scanner, &workspace, layout, signal.clone())
            .await
        {
            return Ok(false);
        }
        let storage = IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
            storage_path: workspace.layout().index_dir().to_path_buf(),
        })?;
        let status =
            get_workspace_index_status(&workspace, &storage, &self.scanner, signal, false).await;
        let close = storage.close();
        let status = status?;
        close?;
        Ok(status.files_added > 0
            || status.files_modified > 0
            || status.files_deleted > 0
            || status.files_pending > 0
            || status.files_failed > 0)
    }

    pub(crate) async fn info(&self, options: InfoOptions) -> Result<InfoResult, EngineError> {
        let requested_root = resolve_directory(options.root.as_deref())?;
        let Some((source_root, layout)) = find_nearest_workspace(&requested_root)? else {
            return Ok(unindexed_info(
                &requested_root,
                &WorkspaceLayout::new(requested_root.join(".zvec-grep"))?,
                WorkspaceIndexPolicy::Uninitialized,
            ));
        };
        let _lock = LockWait::new(None, None)?
            .acquire(&source_root, &layout, LockMode::Shared, "info")
            .await?;
        let workspace = match inspect_workspace_manifest(&source_root, &layout)? {
            ManifestState::Current(workspace) => workspace,
            ManifestState::Missing => {
                return Ok(unindexed_info(
                    &source_root,
                    &layout,
                    WorkspaceIndexPolicy::Uninitialized,
                ));
            }
            ManifestState::RebuildRequired {
                actual_version,
                reason,
                ..
            } => {
                let mut info = unindexed_info(&source_root, &layout, WorkspaceIndexPolicy::Enabled);
                info.compatibility = IndexCompatibility::RebuildRequired {
                    actual_version,
                    expected_version: CURRENT_INDEX_VERSION,
                    reason,
                };
                info.suggestion = Some("rebuild the index with `zg --index --rebuild`".to_owned());
                return Ok(info);
            }
        };
        let metadata_indexed = workspace.index_enabled();
        let storage_exists = directory_exists(workspace.layout().index_dir())?;
        let indexed = metadata_indexed && storage_exists;
        let mut storage_error = None;
        let status = if options.include_status && indexed {
            let storage = IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
                storage_path: workspace.layout().index_dir().to_path_buf(),
            })?;
            let status =
                get_workspace_index_status(&workspace, &storage, &self.scanner, None, true).await;
            if let Err(error) = storage.verify_storage() {
                storage_error = Some(error.to_string());
            }
            let close = storage.close();
            let status = status?;
            close?;
            Some(status)
        } else {
            None
        };

        Ok(InfoResult {
            compatibility: if metadata_indexed {
                IndexCompatibility::Compatible {
                    version: CURRENT_INDEX_VERSION,
                }
            } else {
                IndexCompatibility::Unbuilt
            },
            root: source_root,
            indexed,
            index_policy: workspace.index().into(),
            home: layout.storage_dir().to_path_buf(),
            index_path: workspace.layout().index_dir().to_path_buf(),
            source: if indexed {
                InfoSource::Index
            } else {
                InfoSource::Unindexed
            },
            workspace_index: Some(WorkspaceIndexInfo::from_workspace(&workspace)),
            status,
            storage_error,
            suggestion: workspace_suggestion(&workspace, indexed),
        })
    }

    pub(crate) async fn drop_index(&self, options: &InfoOptions) -> Result<bool, EngineError> {
        let root = resolve_directory(options.root.as_deref())?;
        let layout = WorkspaceLayout::new(root.join(".zvec-grep"))?;
        if !layout.has_index_data()? {
            return Ok(false);
        }
        let _lock = LockWait::new(None, None)?
            .acquire(&root, &layout, LockMode::Exclusive, "index.drop")
            .await?;
        // Corrupt metadata must not prevent explicit cleanup.
        let has_data = layout.has_index_data()?;
        if has_data {
            clean_scan::invalidate(layout.storage_dir());
            drop_index_storage(&layout)?;
            delete_workspace_manifest(&layout)?;
            delete_credentials_key(&layout)?;
        }
        Ok(has_data)
    }
}

fn acquire_compatible_index_models(
    models: &ModelRuntimeManager,
    existing: Option<&Workspace>,
    options: &IndexOptions,
    rebuilding: bool,
) -> Result<IndexModels, EngineError> {
    let acquired = acquire_index_models(models, existing, options)?;
    if !rebuilding
        && let Some(previous) = existing.and_then(|workspace| workspace.index().descriptor())
    {
        previous
            .ensure_index_compatible(&acquired.descriptor)
            .map_err(|error| error.with_help("Rebuild the index with `zg --index --rebuild`."))?;
    }
    Ok(acquired)
}

fn prepare_index_options(
    options: &mut IndexOptions,
    existing: Option<&Workspace>,
) -> Result<(), EngineError> {
    if options.reset_paths || options.scan != crate::api::index::options::ScanRulesUpdate::default()
    {
        // A changed selection can admit files outside a watcher's narrow change scope.
        options.changes.clear();
    }
    // Resolve at the shared index boundary; query runtimes never read these overrides.
    options.embedding_concurrency = resolve_index_concurrency(
        &embedding_reference(existing, options.embedding.as_ref())?,
        options.embedding_concurrency,
    )
    .map_err(ModelError::into_engine_error)?;
    Ok(())
}

fn publish_index_state(
    mut workspace: Workspace,
    rebuilding: bool,
    now: u64,
    source_root: &Path,
    clean_scan_eligible: bool,
    options: &IndexOptions,
    source_before_pipeline: Option<&str>,
) -> Result<(), EngineError> {
    if rebuilding {
        publish_build(workspace, now)?;
    } else {
        workspace.record_update(now);
        write_workspace_manifest(workspace.layout().manifest_path(), &workspace)?;
        if clean_scan_eligible {
            clean_scan::publish(
                workspace.layout().storage_dir(),
                source_root,
                workspace.layout().index_dir(),
                &workspace,
                options,
                source_before_pipeline,
                options.signal.as_ref(),
            );
        }
    }
    Ok(())
}

/// Compares the workspace that this pass would publish with the active manifest,
/// ignoring the timestamps that only record when a publication happened.
/// Compares what this pass would publish with the active manifest.
///
/// Credentials are re-encrypted with a fresh nonce on every pass, so the stored
/// ciphertext never compares equal; the plaintext is compared instead. Any
/// difference (including a rotated key) keeps the full publication path.
fn manifest_state_matches(
    workspace: &Workspace,
    existing: Option<&Workspace>,
    layout: &WorkspaceLayout,
) -> bool {
    let Some(existing) = existing else {
        return false;
    };
    workspace.index_version() == existing.index_version()
        && workspace.storage_generation() == existing.storage_generation()
        && workspace.scan() == existing.scan()
        && workspace.source_root() == existing.source_root()
        && match (workspace.index(), existing.index()) {
            (crate::domain::IndexState::Disabled, crate::domain::IndexState::Disabled) => true,
            (
                crate::domain::IndexState::Enabled(current),
                crate::domain::IndexState::Enabled(active),
            ) => {
                current.default_embedding_model() == active.default_embedding_model()
                    && current.embedding_routes() == active.embedding_routes()
                    && current.fts() == active.fts()
                    && model_configs_match(
                        current.embedding_configs(),
                        active.embedding_configs(),
                        layout,
                    )
            }
            _ => false,
        }
}

fn model_configs_match(
    current: &std::collections::BTreeMap<
        String,
        crate::domain::model::ModelConfig<crate::domain::model::EncryptedApiKey>,
    >,
    active: &std::collections::BTreeMap<
        String,
        crate::domain::model::ModelConfig<crate::domain::model::EncryptedApiKey>,
    >,
    layout: &WorkspaceLayout,
) -> bool {
    if current.len() != active.len() {
        return false;
    }
    current.iter().all(|(reference, left)| {
        let Some(right) = active.get(reference) else {
            return false;
        };
        left.endpoint == right.endpoint
            && left.device == right.device
            && left.cache_dir == right.cache_dir
            && match (&left.api_key, &right.api_key) {
                (None, None) => true,
                (Some(left), Some(right)) => {
                    let (Ok(left), Ok(right)) = (
                        decrypt_api_key(left, layout, reference),
                        decrypt_api_key(right, layout, reference),
                    ) else {
                        return false;
                    };
                    left == right
                }
                _ => false,
            }
    })
}

fn report_index_completion(options: &IndexOptions, completed: Option<IndexProgress>) {
    if let (Some(reporter), Some(progress)) = (&options.on_progress, completed) {
        reporter.report(progress);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StoredIndexProbe {
    Verified,
    Unusable,
    Indeterminate,
}

/// Read-only check of a stored index. Only a fully successful verify+close
/// produces a trust record; recognized corruption requests a rebuild, while
/// unrelated I/O/lease failures preserve the previous fallback behavior but
/// remain untrusted so the probe is retried next time.
fn stored_index_probe(layout: &WorkspaceLayout) -> StoredIndexProbe {
    let index_dir = layout.index_dir();
    if !index_dir.is_dir() {
        return StoredIndexProbe::Indeterminate;
    }
    let storage = match IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
        storage_path: index_dir.to_path_buf(),
    }) {
        Ok(storage) => storage,
        Err(error) => {
            return if crate::storage::zvec::is_unusable_index(&error.to_string()) {
                StoredIndexProbe::Unusable
            } else {
                StoredIndexProbe::Indeterminate
            };
        }
    };
    let verification = storage.verify_storage();
    let close = storage.close();
    match verification {
        Err(error) if crate::storage::zvec::is_unusable_index(&error.to_string()) => {
            StoredIndexProbe::Unusable
        }
        Err(_) => StoredIndexProbe::Indeterminate,
        Ok(()) => match close {
            Ok(()) => StoredIndexProbe::Verified,
            Err(error) if crate::storage::zvec::is_unusable_index(&error.to_string()) => {
                StoredIndexProbe::Unusable
            }
            Err(_) => StoredIndexProbe::Indeterminate,
        },
    }
}

/// What the clean-scan check contributes to one indexing run.
///
/// The three values were an anonymous tuple before, which made the call sites
/// read as `let Some((a, b, c)) = ...` with no way to tell which flag was which.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct CleanScanPlan {
    /// Whether the clean-scan fast path may be trusted for this run.
    eligible: bool,
    /// Source fingerprint taken before the pass, when one could be taken.
    source_before_index: Option<String>,
    /// Whether a pre-pass fingerprint was attempted at all.
    source_checked: bool,
    /// The check proved the tree and storage are unchanged.
    hit: bool,
}

impl CleanScanPlan {
    /// The state used when stored storage was unusable: no clean-scan trust.
    const fn unusable_storage() -> Self {
        Self {
            eligible: false,
            source_before_index: None,
            source_checked: false,
            hit: false,
        }
    }

    /// The observation this plan contributes to the freshness decision.
    fn source_evidence(&self) -> SourceEvidence {
        if self.hit {
            SourceEvidence::Unchanged
        } else if !self.eligible || !self.source_checked {
            // No snapshot was compared: either the fast path is not armed, or
            // no seal exists to compare against. Trees larger than the seal
            // limits can never produce a snapshot, so treating them as
            // "armed but uncompared" would permanently disable the read-only
            // no-op pass and force a full read-write pass on every refresh of
            // an unchanged tree. The no-op plan pass proves the same statement
            // from stored snapshots instead.
            SourceEvidence::NotArmed
        } else {
            SourceEvidence::Changed
        }
    }
}

fn verify_clean_scan_before_index(
    source_root: &Path,
    layout: &WorkspaceLayout,
    existing: Option<&Workspace>,
    options: &IndexOptions,
) -> Result<Option<CleanScanPlan>, EngineError> {
    let result = begin_clean_scan(source_root, layout, existing, options)?;
    let Some(result) = result else {
        if options
            .signal
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(EngineError::cancelled(
                "indexing was cancelled during clean-scan verification",
            ));
        }
        return Ok(None);
    };
    if options
        .signal
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        clean_scan::invalidate(layout.storage_dir());
        return Err(EngineError::cancelled(
            "indexing was cancelled during clean-scan verification",
        ));
    }
    Ok(Some(result))
}

fn clean_scan_source_before_pipeline(
    source_root: &Path,
    layout: &WorkspaceLayout,
    eligible: bool,
    rebuilding: bool,
    source_checked: bool,
    source_before_index: Option<&str>,
    options: &IndexOptions,
) -> Result<Option<String>, EngineError> {
    if !eligible || rebuilding || source_checked && source_before_index.is_none() {
        return Ok(None);
    }
    match clean_scan::source_fingerprint(
        source_root,
        layout.storage_dir(),
        options.signal.as_ref(),
    )? {
        Some(current) if source_before_index.is_none_or(|before| before == current) => {
            Ok(Some(current))
        }
        _ => Ok(None),
    }
}

fn begin_clean_scan(
    source_root: &Path,
    layout: &WorkspaceLayout,
    existing: Option<&Workspace>,
    options: &IndexOptions,
) -> Result<Option<CleanScanPlan>, EngineError> {
    let home = layout.storage_dir();
    if options
        .signal
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        clean_scan::invalidate(home);
        return Err(EngineError::cancelled(
            "indexing was cancelled before clean-scan verification",
        ));
    }
    let eligible = clean_scan::eligible(options)
        && existing.is_none_or(|workspace| !workspace.scan().follow_symlinks());
    let mut source_before = None;
    let mut source_checked = false;
    // A previous writer can leave a build journal without invalidating this optional hint.
    if eligible
        && let Some(workspace) = existing.filter(|workspace| workspace.index_enabled())
        && matches!(layout.has_build_record(), Ok(false))
    {
        match clean_scan::check(
            home,
            source_root,
            workspace.layout().index_dir(),
            workspace,
            options,
            options.signal.as_ref(),
        ) {
            Ok(clean_scan::CheckResult::Hit) => {
                // A hit leaves the cache in place: the caller skips the pass, and
                // the next run must be able to hit again.
                return Ok(Some(CleanScanPlan {
                    eligible,
                    source_before_index: None,
                    source_checked: false,
                    hit: true,
                }));
            }
            Ok(clean_scan::CheckResult::MissBeforeSource) => {}
            Ok(clean_scan::CheckResult::MissAfterSource(source)) => {
                source_checked = true;
                source_before = source;
            }
            Err(error) => {
                clean_scan::invalidate(home);
                return Err(error);
            }
        }
    }
    // Invalidate before recovery or any possible in-place write.
    clean_scan::invalidate(home);
    Ok(Some(CleanScanPlan {
        eligible,
        source_before_index: source_before,
        source_checked,
        hit: false,
    }))
}

fn load_index_workspace(
    root: &Path,
    layout: &WorkspaceLayout,
    options: &IndexOptions,
) -> Result<Option<Workspace>, EngineError> {
    let existing = inspect_workspace_manifest(root, layout)?.into_workspace(options.rebuild)?;
    // Recheck after admission: a queued refresh must not become a first build.
    if options.require_existing_index && !existing.as_ref().is_some_and(Workspace::index_enabled) {
        return Err(missing_refresh_index(root));
    }
    Ok(existing)
}

fn missing_refresh_index(root: &Path) -> EngineError {
    EngineError::not_found(format!(
        "No index found in {}. Run `zg --index --embedding <model>` to build it before refreshing.",
        root.display()
    ))
}

fn prepare_workspace_index(
    models: &ModelRuntimeManager,
    source_root: &Path,
    layout: &WorkspaceLayout,
    existing: Option<&Workspace>,
    options: &mut IndexOptions,
    scan: crate::domain::ScanRules,
    rebuilding: bool,
) -> Result<(Workspace, Vec<ModelRuntimeLease>), EngineError> {
    prepare_index_options(options, existing)?;
    if options
        .signal
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        clean_scan::invalidate(layout.storage_dir());
        return Err(EngineError::cancelled(
            "indexing was cancelled before model preparation",
        ));
    }
    let IndexModels {
        runtimes: acquired,
        descriptor,
    } = acquire_compatible_index_models(models, existing, options, rebuilding)?;
    let workspace = index_workspace_state(
        source_root,
        layout,
        existing,
        options,
        &acquired,
        &descriptor,
        scan,
        rebuilding,
    )?;
    Ok((workspace, acquired))
}

#[allow(clippy::too_many_arguments)]
fn index_workspace_state(
    source_root: &Path,
    layout: &WorkspaceLayout,
    active: Option<&Workspace>,
    options: &IndexOptions,
    models: &[ModelRuntimeLease],
    descriptor: &IndexDescriptor,
    scan: crate::domain::ScanRules,
    rebuilding: bool,
) -> Result<Workspace, EngineError> {
    let generation = if rebuilding {
        uuid::Uuid::new_v4().to_string()
    } else {
        active
            .and_then(Workspace::storage_generation)
            .expect("existing index generation")
            .to_owned()
    };
    let now = epoch_millis();
    let configs = models
        .iter()
        .map(|model| {
            Ok((
                model.info().model().reference(),
                saved_embedding_config(layout, active, options, model)?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>, EngineError>>()?;
    let descriptor = IndexDescriptor::new(
        descriptor.default_embedding_model().clone(),
        descriptor.embedding_routes().clone(),
        configs,
        descriptor.fts(),
    )?;
    let maintenance_config = if rebuilding || active.is_none() {
        Some(MaintenanceConfig::for_new_index()?)
    } else {
        active.and_then(|workspace| workspace.maintenance_config().cloned())
    };
    Workspace::new(
        source_root,
        layout.clone(),
        scan,
        Some(CURRENT_INDEX_VERSION),
        Some(generation),
        active.map_or(now, Workspace::created_epoch_ms),
        now,
        IndexState::Enabled(Box::new(descriptor)),
    )?
    .with_maintenance_config(maintenance_config)
}

impl Default for WorkspaceIndexService {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for WorkspaceIndexService {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkspaceIndexService")
            .field("scanner", &self.scanner)
            .finish_non_exhaustive()
    }
}

fn normalize_model_paths(options: &mut IndexOptions) -> Result<(), EngineError> {
    for cache_dir in options
        .model_cache
        .as_mut()
        .or_else(|| {
            options
                .embedding
                .as_mut()
                .and_then(|spec| spec.cache_dir.as_mut())
        })
        .into_iter()
        .chain(options.runtime_model_cache.iter_mut())
    {
        *cache_dir = std::path::absolute(&*cache_dir).map_err(|error| {
            EngineError::from_io("failed to resolve model cache directory", &error)
        })?;
    }
    let saved_cache_dir = options.model_cache.as_ref().or_else(|| {
        options
            .embedding
            .as_ref()
            .and_then(|embedding| embedding.cache_dir.as_ref())
    });
    if let Some(cache_dir) = saved_cache_dir
        && cache_dir.to_str().is_none()
    {
        return Err(EngineError::invalid_argument(format!(
            "cannot save model cache directory '{}': path is not valid Unicode",
            cache_dir.display(),
        )));
    }
    Ok(())
}

struct IndexModels {
    runtimes: Vec<ModelRuntimeLease>,
    descriptor: IndexDescriptor,
}

fn acquire_index_models(
    models: &ModelRuntimeManager,
    existing: Option<&Workspace>,
    options: &IndexOptions,
) -> Result<IndexModels, EngineError> {
    let model = acquire_model(models, existing, options)?;
    let descriptor = IndexDescriptor::new(
        model.info().clone(),
        std::collections::BTreeMap::new(),
        std::collections::BTreeMap::new(),
        crate::domain::FTS_CONFIG,
    )?;
    if !descriptor
        .content_indexes()
        .iter()
        .any(|index| index.kind == crate::domain::ContentKind::Text)
    {
        return Err(EngineError::unsupported(
            "text indexing requires a model that supports text content",
        ));
    }
    Ok(IndexModels {
        runtimes: vec![model],
        descriptor,
    })
}

fn device_change_requires_rebuild(
    existing: Option<Device>,
    requested: Option<Device>,
    rebuild: bool,
) -> bool {
    if rebuild {
        return false;
    }
    let (Some(existing), Some(requested)) = (existing, requested) else {
        return false;
    };
    requested != Device::Auto && requested != existing
}

fn validate_model_options(reference: &str, options: &IndexOptions) -> Result<(), EngineError> {
    if let Some(embedding) = &options.embedding
        && embedding.revision.is_some()
    {
        return Err(EngineError::unsupported(
            "embedding revision overrides are not supported by the catalog-backed runtime",
        ));
    }
    let local = reference.split('/').next() == Some("local");
    if (!local && options.device.is_some()) || (local && options.endpoint.is_some()) {
        return Err(EngineError::invalid_argument(
            "device requires a local model; endpoint requires a remote model",
        ));
    }
    Ok(())
}

fn resolve_connection(
    reference: &str,
    provider: &str,
    local: bool,
    existing: Option<&Workspace>,
    existing_runtime: Option<&ModelConfig<EncryptedApiKey>>,
    options: &IndexOptions,
    config: &serde_json::Value,
) -> Result<(Option<String>, Option<String>), EngineError> {
    let requested_key = options
        .runtime_api_key
        .as_ref()
        .or(options.api_key.as_ref());
    let saved_key = if local || requested_key.is_some() {
        None
    } else if let (Some(workspace), Some(runtime)) = (existing, existing_runtime) {
        runtime
            .api_key
            .as_ref()
            .map(|key| decrypt_api_key(key, workspace.layout(), reference))
            .transpose()?
    } else {
        None
    };
    let api_key = if local {
        None
    } else {
        requested_key
            .cloned()
            .or(saved_key)
            .or_else(|| crate::config::string(config, &["providers", provider, "apiKey"]))
            .or_else(environment_api_key)
    };
    let endpoint = options.endpoint.clone().or_else(|| {
        options
            .embedding
            .as_ref()
            .and_then(|embedding| embedding.endpoint.clone())
            .or_else(|| existing_runtime.and_then(|runtime| runtime.endpoint.clone()))
    });
    let endpoint = if local {
        endpoint
    } else {
        let endpoint = crate::authorization::remote_endpoint(reference, endpoint.as_deref())?;
        let root = resolve_directory(options.root.as_deref())?;
        crate::authorization::require_with_targets(
            &root,
            reference,
            &endpoint,
            options.allow_remote,
            &options.authorized_remote,
        )?;
        Some(endpoint)
    };
    Ok((api_key, endpoint))
}

fn acquire_model(
    models: &ModelRuntimeManager,
    existing: Option<&Workspace>,
    options: &IndexOptions,
) -> Result<ModelRuntimeLease, EngineError> {
    let reference = embedding_reference(existing, options.embedding.as_ref())?;
    validate_model_options(&reference, options)?;
    let config = crate::config::read()?;
    let provider = reference.split('/').next().unwrap_or_default();
    let local = provider == "local";
    let existing_index = existing.and_then(|workspace| workspace.index().descriptor());
    let existing_runtime =
        existing_index.and_then(|index| index.embedding_configs().get(&reference));
    let (api_key, endpoint) = resolve_connection(
        &reference,
        provider,
        local,
        existing,
        existing_runtime,
        options,
        &config,
    )?;
    let mut device = if local {
        crate::config::runtime_device(
            &config,
            &reference,
            options
                .runtime_device
                .or(options.device)
                .or_else(|| options.embedding.as_ref().map(|e| e.device)),
            existing_runtime.and_then(|runtime| runtime.device),
        )?
    } else {
        None
    };
    if device == Some(Device::Auto) {
        // Auto is only safe for a refresh of an already-device-bound index: it
        // resolves to that index's concrete saved device and cannot relabel a
        // new or unknown-device index. A first build must select explicitly.
        let saved = existing_runtime.and_then(|runtime| runtime.device);
        if let Some(existing_device) = saved.filter(|saved| *saved != Device::Auto) {
            device = Some(existing_device);
        } else if options.device.is_none() && options.runtime_device.is_none() {
            // No device was selected. Auto is the catalog's placeholder, not an
            // explicit accelerator request; bind a new index to portable CPU.
            device = Some(Device::Cpu);
        } else {
            return Err(EngineError::invalid_argument(
                "Auto device cannot create or relabel an index without a saved execution device",
            )
            .with_help("Use an explicit --device cpu, vulkan, cuda, or metal."));
        }
    }
    if device_change_requires_rebuild(
        existing_runtime.and_then(|runtime| runtime.device),
        device,
        options.rebuild,
    ) {
        return Err(EngineError::invalid_argument(
            "existing index was built with a different embedding device",
        )
        .with_help("Rebuild the index with `zg --index --rebuild` or use the same --device."));
    }
    models
        .acquire(ModelRuntimeRequest::new(
            reference.clone(),
            ModelConfig {
                api_key,
                endpoint,
                cache_dir: crate::config::model_cache(
                    &config,
                    options
                        .runtime_model_cache
                        .clone()
                        .or_else(|| options.model_cache.clone())
                        .or_else(|| options.embedding.as_ref().and_then(|e| e.cache_dir.clone())),
                    existing_runtime.and_then(|runtime| runtime.cache_dir.clone()),
                ),
                device,
            },
            options.embedding_concurrency,
        ))
        .map_err(ModelError::into_engine_error)
}

pub(crate) fn embedding_reference(
    existing: Option<&Workspace>,
    requested: Option<&EmbeddingModelSpec>,
) -> Result<String, EngineError> {
    let config = crate::config::read()?;
    resolve_embedding_reference(ResolveEmbeddingReferenceOptions {
        explicit: requested.map(|embedding| embedding.reference.clone()),
        existing: existing
            .and_then(|workspace| {
                workspace
                    .index()
                    .descriptor()
                    .map(IndexDescriptor::default_embedding_model)
            })
            .map(|embedding| embedding.model().reference()),
        global_default: crate::config::string(&config, &["defaults", "embedding"]),
        fallback: Some(DEFAULT_LOCAL_EMBEDDING.to_owned()),
        ..ResolveEmbeddingReferenceOptions::default()
    })
    .map_err(ModelError::into_engine_error)?
    .ok_or_else(|| EngineError::internal("default embedding model is not configured"))
}

pub(in crate::pipelines) fn environment_api_key() -> Option<String> {
    ["ZVEC_GREP_API_KEY", "DASHSCOPE_API_KEY", "QWEN_API_KEY"]
        .into_iter()
        .find_map(|name| {
            env::var(name)
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        })
}

pub(in crate::pipelines) fn assert_embedding_compatible(
    existing: Option<&IndexDescriptor>,
    model: &crate::domain::EmbeddingModelInfo,
) -> Result<(), EngineError> {
    let Some(existing) = existing else {
        return Ok(());
    };
    let schema = existing
        .embeddings()
        .into_iter()
        .find(|schema| schema.model().reference() == model.model().reference())
        .ok_or_else(|| {
            EngineError::invalid_argument(
                "model is not part of the workspace index; rebuild the index",
            )
        })?;
    schema
        .ensure_index_compatible(model)
        .map_err(|error| error.with_help("Rebuild the index with `zg --index --rebuild`."))
}

fn resolve_scan(
    existing: Option<&crate::domain::ScanRules>,
    options: &IndexOptions,
) -> Result<crate::domain::ScanRules, EngineError> {
    let scan = if options.reset_paths {
        crate::domain::ScanRules::default()
    } else {
        existing.cloned().unwrap_or_default()
    };
    options.scan.apply(&scan)
}

fn saved_embedding_config(
    layout: &WorkspaceLayout,
    existing: Option<&Workspace>,
    options: &IndexOptions,
    model: &ModelRuntimeLease,
) -> Result<ModelConfig<EncryptedApiKey>, EngineError> {
    let reference = model.info().model().reference();
    let mut stored = existing
        .and_then(|workspace| {
            workspace
                .index()
                .descriptor()
                .and_then(|index| index.embedding_configs().get(&reference))
                .cloned()
        })
        .unwrap_or_default();
    if model.info().model().provider() == "local" {
        // Persist the device that actually acquired the runtime, not the raw
        // Auto refresh request, so an index remains device-bound.
        stored.device = model
            .device()
            .or(options.device)
            .or_else(|| options.embedding.as_ref().map(|embedding| embedding.device))
            .or(stored.device);
        stored.cache_dir = options
            .model_cache
            .clone()
            .or_else(|| {
                options
                    .embedding
                    .as_ref()
                    .and_then(|embedding| embedding.cache_dir.clone())
            })
            .or(stored.cache_dir);
        return Ok(stored);
    }
    stored.endpoint = model
        .configured_endpoint()
        .map(str::to_owned)
        .or(stored.endpoint);
    if let Some(key) = options.api_key.as_deref() {
        stored.api_key = Some(encrypt_api_key(layout, &reference, key)?);
    }
    Ok(stored)
}

fn unindexed_info(
    source_root: &Path,
    layout: &WorkspaceLayout,
    policy: WorkspaceIndexPolicy,
) -> InfoResult {
    InfoResult {
        compatibility: IndexCompatibility::Unbuilt,
        root: source_root.to_path_buf(),
        indexed: false,
        index_policy: policy,
        home: layout.storage_dir().to_path_buf(),
        index_path: layout.index_dir().to_path_buf(),
        source: InfoSource::Unindexed,
        workspace_index: None,
        status: None,
        storage_error: None,
        suggestion: Some("run zg --index to create a workspace index".to_owned()),
    }
}

fn workspace_suggestion(workspace: &Workspace, indexed: bool) -> Option<String> {
    if workspace.index() == &IndexState::Disabled {
        Some("indexing is disabled for this workspace".to_owned())
    } else if !indexed {
        Some("workspace manifest exists but index storage is missing".to_owned())
    } else {
        None
    }
}

fn epoch_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().try_into().unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use tempfile::tempdir;
    use tokio_util::sync::CancellationToken;

    use crate::{
        api::{
            index::{
                IndexOptions, IndexResult,
                options::{EmbeddingModelSpec, ScanRulesUpdate},
                progress::{IndexProgressPhase, IndexProgressReporter},
            },
            info::InfoOptions,
        },
        domain::{IndexState, Workspace, WorkspaceLayout, model::Device},
    };

    use super::{ModelRuntimeManager, WorkspaceIndexService, inspect_storage_freshness};

    #[test]
    fn bulk_freshness_requires_a_missing_or_empty_storage_directory() {
        let temporary = tempdir().expect("temporary root");
        let missing = temporary.path().join("missing");
        assert_eq!(
            inspect_storage_freshness(&missing).expect("missing"),
            (true, true)
        );

        let storage = temporary.path().join("storage");
        std::fs::create_dir(&storage).expect("empty storage");
        assert_eq!(
            inspect_storage_freshness(&storage).expect("empty"),
            (true, true)
        );

        std::fs::write(storage.join("schema.json"), "{}").expect("existing data");
        assert_eq!(
            inspect_storage_freshness(&storage).expect("non-empty"),
            (true, false)
        );

        std::fs::write(storage.join("fragments_fixture"), "collection").expect("fragment table");
        assert_eq!(
            inspect_storage_freshness(&storage).expect("fragment table"),
            (false, false)
        );
    }

    #[test]
    fn normalizes_selected_model_cache_paths() {
        let mut options = IndexOptions {
            runtime_model_cache: Some("temporary-models".into()),
            embedding: Some(EmbeddingModelSpec {
                reference: "local/potion-code-16m-v2".into(),
                revision: None,
                cache_dir: Some("embedding-models".into()),
                endpoint: None,
                device: Device::Auto,
            }),
            ..IndexOptions::default()
        };
        super::normalize_model_paths(&mut options).expect("normalize cache paths");
        for (actual, relative) in [
            (options.runtime_model_cache.as_deref(), "temporary-models"),
            (
                options
                    .embedding
                    .as_ref()
                    .and_then(|model| model.cache_dir.as_deref()),
                "embedding-models",
            ),
        ] {
            assert_eq!(
                actual,
                Some(
                    std::path::absolute(relative)
                        .expect("absolute path")
                        .as_path()
                )
            );
        }

        options.model_cache = Some("saved-models".into());
        options.embedding.as_mut().expect("embedding").cache_dir = Some(PathBuf::new());
        super::normalize_model_paths(&mut options).expect("ignore overridden empty cache path");
        assert_eq!(
            options.model_cache,
            Some(std::path::absolute("saved-models").expect("absolute cache path"))
        );
        assert_eq!(
            options.embedding.expect("embedding").cache_dir,
            Some(PathBuf::new())
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_unicode_saved_cache_paths_but_allows_temporary_overrides() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};

        let cache_dir = std::path::PathBuf::from(OsString::from_vec(b"models-\xff".to_vec()));
        let embedding = EmbeddingModelSpec {
            reference: "local/potion-code-16m-v2".into(),
            revision: None,
            cache_dir: Some(cache_dir.clone()),
            endpoint: None,
            device: Device::Auto,
        };
        for mut options in [
            IndexOptions {
                model_cache: Some(cache_dir.clone()),
                ..Default::default()
            },
            IndexOptions {
                embedding: Some(embedding.clone()),
                ..Default::default()
            },
        ] {
            let error = super::normalize_model_paths(&mut options).expect_err("saved cache path");
            assert!(
                error
                    .message()
                    .contains("cannot save model cache directory")
            );
            assert!(error.message().contains("not valid Unicode"));
        }

        let mut temporary = IndexOptions {
            runtime_model_cache: Some(cache_dir.clone()),
            ..Default::default()
        };
        super::normalize_model_paths(&mut temporary).expect("temporary native path");
        assert_eq!(
            temporary.runtime_model_cache,
            Some(std::path::absolute(&cache_dir).expect("absolute native path"))
        );

        let mut overridden = IndexOptions {
            model_cache: Some("saved-models".into()),
            embedding: Some(embedding),
            ..Default::default()
        };
        super::normalize_model_paths(&mut overridden).expect("explicit cache takes precedence");
    }

    fn build_target(active: &Workspace) -> Workspace {
        Workspace::new(
            active.source_root(),
            active.layout().clone(),
            active.scan().clone(),
            active.index_version(),
            Some(uuid::Uuid::new_v4().to_string()),
            active.created_epoch_ms(),
            active.updated_epoch_ms(),
            active.index().clone(),
        )
        .expect("build target")
    }

    fn write_previous_index_version(home: &std::path::Path, manifest: &crate::domain::Workspace) {
        let mut previous = manifest.clone();
        previous = crate::domain::Workspace::new(
            previous.source_root(),
            previous.layout().clone(),
            previous.scan().clone(),
            Some(super::CURRENT_INDEX_VERSION - 1),
            previous.storage_generation().map(str::to_owned),
            previous.created_epoch_ms(),
            previous.updated_epoch_ms(),
            previous.index().clone(),
        )
        .expect("workspace");
        std::fs::write(
            home.join("manifest.json"),
            serde_json::to_vec(&previous).expect("previous manifest JSON"),
        )
        .expect("previous index metadata");
    }

    #[test]
    fn saved_credentials_are_decrypted_only_when_selected_for_execution() {
        let directory = tempdir().expect("workspace");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        std::fs::create_dir(layout.storage_dir()).expect("storage directory");
        let models = ModelRuntimeManager::new();
        let options = IndexOptions {
            root: Some(directory.path().to_path_buf()),
            embedding: Some(EmbeddingModelSpec {
                reference: "qwen/text-embedding-v4".into(),
                revision: None,
                device: Device::Auto,
                cache_dir: None,
                endpoint: None,
            }),
            api_key: Some("saved-private-token".into()),
            endpoint: Some("https://example.test/embeddings".into()),
            allow_remote: true,
            ..IndexOptions::default()
        };
        let acquired =
            super::acquire_index_models(&models, None, &options).expect("model metadata");
        let workspace = super::index_workspace_state(
            directory.path(),
            &layout,
            None,
            &options,
            &acquired.runtimes,
            &acquired.descriptor,
            crate::domain::ScanRules::default(),
            true,
        )
        .expect("workspace");
        super::write_workspace_manifest(layout.manifest_path(), &workspace).expect("save");
        let bytes = std::fs::read_to_string(layout.manifest_path()).expect("manifest");
        assert!(!bytes.contains("saved-private-token"));
        std::fs::remove_file(layout.credentials_key_path()).expect("remove key");
        let loaded = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("metadata does not decrypt")
        .expect("workspace");
        assert_eq!(loaded, workspace);
        let mut request = IndexOptions {
            root: options.root.clone(),
            allow_remote: true,
            ..IndexOptions::default()
        };
        let error = super::acquire_model(&models, Some(&loaded), &request)
            .err()
            .expect("selected saved key must decrypt");
        assert!(error.message().contains("credentials.key"));
        request.runtime_api_key = Some("override-private-token".into());
        let model = super::acquire_model(&models, Some(&loaded), &request)
            .expect("runtime key bypasses missing saved key");
        let stored = super::saved_embedding_config(&layout, Some(&loaded), &request, &model)
            .expect("runtime key preserves saved settings");
        assert_eq!(
            Some(&stored),
            loaded
                .index()
                .descriptor()
                .expect("descriptor")
                .embedding_configs()
                .get("qwen/text-embedding-v4")
        );
        assert_eq!(
            std::fs::read_to_string(layout.manifest_path()).expect("unchanged manifest"),
            bytes
        );
        assert!(!layout.credentials_key_path().exists());
        models.close();
    }

    #[test]
    fn rejects_incompatible_index_versions() {
        crate::workspace::manifest::require_current_index_version(Some(
            super::CURRENT_INDEX_VERSION,
        ))
        .expect("current index");
        for version in [None, Some(0), Some(1), Some(2), Some(4), Some(u32::MAX)] {
            let error = crate::workspace::manifest::require_current_index_version(version)
                .expect_err("incompatible index format");
            assert_eq!(error.code(), crate::EngineError::INDEX_INCOMPATIBLE);
            assert!(
                error
                    .help()
                    .expect("rebuild guidance")
                    .contains("zg --index --rebuild")
            );
        }
    }

    #[test]
    fn selection_updates_preserve_omitted_settings_and_clear_explicit_values() {
        let directory = tempdir().expect("workspace");
        let manifest = Workspace::new(
            directory.path(),
            WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout"),
            ScanRulesUpdate {
                globs: Some(vec!["*.rs".into()]),
                include_hidden: Some(true),
                max_depth: Some(Some(3)),
                ..ScanRulesUpdate::default()
            }
            .apply(&crate::domain::ScanRules::default())
            .expect("scan rules"),
            None,
            None,
            0,
            0,
            IndexState::Uninitialized,
        )
        .expect("manifest");
        let mut options = IndexOptions::default();
        assert_eq!(
            super::resolve_scan(Some(manifest.scan()), &options).expect("scan rules"),
            manifest.scan().clone()
        );
        options.scan.globs = Some(Vec::new());
        options.scan.include_hidden = Some(false);
        options.scan.max_depth = Some(None);
        let scan = super::resolve_scan(Some(manifest.scan()), &options).expect("scan rules");
        assert!(scan.globs().is_empty());
        assert!(!scan.include_hidden());
        assert_eq!(scan.max_depth(), None);
        options = IndexOptions {
            reset_paths: true,
            ..IndexOptions::default()
        };
        assert_eq!(
            super::resolve_scan(Some(manifest.scan()), &options).expect("scan rules"),
            crate::domain::ScanRules::default()
        );
    }

    #[tokio::test]
    async fn pre_cancelled_index_stops_before_model_preparation() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let signal = CancellationToken::new();
        signal.cancel();
        let error = service
            .index(
                &models,
                IndexOptions {
                    root: Some(directory.path().to_path_buf()),
                    signal: Some(signal),
                    ..IndexOptions::default()
                },
            )
            .await
            .expect_err("pre-cancelled indexing");
        assert_eq!(error.code(), crate::EngineError::CANCELLED);
        assert_eq!(models.snapshot().cached_runtimes, 0);
        models.close();
    }

    #[tokio::test]
    async fn a_file_cannot_be_a_workspace_root() {
        let directory = tempdir().expect("workspace");
        let file = directory.path().join("file.txt");
        std::fs::write(&file, "text").expect("source file");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let error = service
            .index(
                &models,
                IndexOptions {
                    root: Some(file),
                    ..IndexOptions::default()
                },
            )
            .await
            .expect_err("workspace requires a directory");
        assert!(error.message().contains("path must be a directory"));
        assert_eq!(models.snapshot().cached_runtimes, 0);
    }

    #[tokio::test]
    async fn completion_progress_is_sent_only_after_successful_publication() {
        use crate::api::index::progress::{DETAIL_FINALIZING_INDEX, DETAIL_SAVING_INDEX};
        for fail in [false, true] {
            let directory = tempdir().expect("workspace");
            let mut service = WorkspaceIndexService::new();
            service.fail_index_completion = fail;
            let models = ModelRuntimeManager::new();
            let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
            std::fs::create_dir_all(layout.storage_dir()).expect("workspace home");
            std::fs::write(layout.storage_dir().join("clean-scan.json"), b"stale hint")
                .expect("seed stale clean-scan hint");
            let progress_layout = layout.clone();
            let observed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let captured = observed.clone();
            let finalizing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let captured_finalizing = finalizing.clone();
            let result = service
                .index(
                    &models,
                    IndexOptions {
                        root: Some(directory.path().to_path_buf()),
                        embedding: Some(EmbeddingModelSpec {
                            reference: "local/potion-code-16m-v2".into(),
                            revision: None,
                            cache_dir: None,
                            endpoint: None,
                            device: Device::Cpu,
                        }),
                        on_progress: Some(IndexProgressReporter::new(move |progress| {
                            if progress.detail.as_deref() == Some(DETAIL_SAVING_INDEX) {
                                assert_eq!(progress.phase, IndexProgressPhase::Finalizing);
                                assert!(!progress_layout.manifest_path().exists());
                            }
                            if progress.phase == IndexProgressPhase::Finalizing {
                                captured_finalizing
                                    .store(true, std::sync::atomic::Ordering::Release);
                            }
                            if progress.phase == IndexProgressPhase::Done {
                                assert!(
                                    captured_finalizing.load(std::sync::atomic::Ordering::Acquire)
                                );
                                assert!(
                                    super::read_workspace_manifest(
                                        progress_layout
                                            .storage_dir()
                                            .parent()
                                            .expect("source root"),
                                        &progress_layout
                                    )
                                    .expect("published metadata")
                                    .is_some()
                                );
                            }
                            if matches!(
                                progress.detail.as_deref(),
                                Some(DETAIL_FINALIZING_INDEX | DETAIL_SAVING_INDEX)
                            ) || progress.phase == IndexProgressPhase::Done
                            {
                                captured.lock().expect("observed progress").push(
                                    serde_json::to_value(&progress).expect("progress wire value")
                                        ["detail"]
                                        .clone(),
                                );
                            }
                        })),
                        ..Default::default()
                    },
                )
                .await;
            assert_eq!(result.is_err(), fail);
            assert!(!layout.storage_dir().join("clean-scan.json").exists());
            assert!(finalizing.load(std::sync::atomic::Ordering::Acquire));
            assert_eq!(
                *observed.lock().expect("observed progress"),
                if fail {
                    vec![serde_json::json!("finalizing index")]
                } else {
                    vec![
                        serde_json::json!("finalizing index"),
                        serde_json::json!("saving index"),
                        serde_json::json!("indexing complete"),
                    ]
                }
            );
            models.close();
        }
    }

    async fn update_moved_workspace_index(
        service: &mut WorkspaceIndexService,
        models: &ModelRuntimeManager,
        moved: &Path,
        before: &Workspace,
    ) -> (Workspace, bool) {
        let clean_scan_supported = super::clean_scan::eligible(&IndexOptions::default())
            && !before.scan().follow_symlinks();
        service
            .index(
                models,
                IndexOptions {
                    root: Some(moved.to_path_buf()),
                    ..IndexOptions::default()
                },
            )
            .await
            .expect("update moved workspace");
        let clean_hint = moved.join(".zvec-grep/clean-scan.json");
        let before_noop = super::read_workspace_manifest(
            moved,
            &WorkspaceLayout::new(moved.join(".zvec-grep")).expect("layout"),
        )
        .expect("manifest before verification")
        .expect("workspace before verification");
        if clean_scan_supported {
            assert!(clean_hint.is_file());
            // If the fast path falls through, injected finalization failure proves
            // the request didn't mistake an empty ordinary scan for a no-op.
            service.fail_index_completion = true;
            assert_eq!(
                service
                    .index(
                        models,
                        IndexOptions {
                            root: Some(moved.to_path_buf()),
                            ..IndexOptions::default()
                        },
                    )
                    .await
                    .expect("clean-scan no-op"),
                IndexResult::default()
            );
        } else {
            assert!(!clean_hint.exists());
            let completed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let captured = std::sync::Arc::clone(&completed);
            service
                .index(
                    models,
                    IndexOptions {
                        root: Some(moved.to_path_buf()),
                        on_progress: Some(IndexProgressReporter::new(move |progress| {
                            if progress.phase == IndexProgressPhase::Done {
                                captured.store(true, std::sync::atomic::Ordering::Release);
                            }
                        })),
                        ..IndexOptions::default()
                    },
                )
                .await
                .expect("ordinary indexing when clean-scan is unsupported");
            assert!(completed.load(std::sync::atomic::Ordering::Acquire));
        }
        let after = super::read_workspace_manifest(
            moved,
            &WorkspaceLayout::new(moved.join(".zvec-grep")).expect("layout"),
        )
        .expect("manifest read")
        .expect("manifest");
        assert_eq!(after.scan(), before.scan());
        assert_eq!(
            after.source_root(),
            moved.canonicalize().expect("moved root")
        );
        if clean_scan_supported {
            assert_eq!(after.updated_epoch_ms(), before_noop.updated_epoch_ms());
        }
        (after, clean_scan_supported)
    }

    async fn verify_pending_build_recovery(
        service: &mut WorkspaceIndexService,
        models: &ModelRuntimeManager,
        moved: &Path,
        workspace: &Workspace,
    ) {
        let layout = WorkspaceLayout::new(moved.join(".zvec-grep")).expect("layout");
        assert!(
            matches!(
                super::clean_scan::check(
                    layout.storage_dir(),
                    moved,
                    layout.index_dir(),
                    workspace,
                    &IndexOptions {
                        root: Some(moved.to_path_buf()),
                        ..IndexOptions::default()
                    },
                    None,
                ),
                Ok(super::clean_scan::CheckResult::Hit)
            ),
            "the clean cache would hit before a build journal is installed"
        );
        super::prepare_build(workspace).expect("create pending build journal");
        assert!(layout.has_build_record().expect("pending build record"));

        let completed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let captured = std::sync::Arc::clone(&completed);
        service.fail_index_completion = false;
        service
            .index(
                models,
                IndexOptions {
                    root: Some(moved.to_path_buf()),
                    on_progress: Some(IndexProgressReporter::new(move |progress| {
                        if progress.phase == IndexProgressPhase::Done {
                            captured.store(true, std::sync::atomic::Ordering::Release);
                        }
                    })),
                    ..IndexOptions::default()
                },
            )
            .await
            .expect("recover pending build before ordinary indexing");
        assert!(!layout.has_build_record().expect("recovered build record"));
        assert!(completed.load(std::sync::atomic::Ordering::Acquire));
    }

    #[tokio::test]
    async fn reopening_a_moved_workspace_uses_its_current_root() {
        let directory = tempdir().expect("temporary directory");
        let original = directory.path().join("original");
        let moved = directory.path().join("moved");
        std::fs::create_dir(&original).expect("workspace root");
        let mut service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        service
            .index(
                &models,
                IndexOptions {
                    root: Some(original.clone()),
                    scan: ScanRulesUpdate {
                        globs: Some(vec!["*.rs".into()]),
                        ..ScanRulesUpdate::default()
                    },
                    embedding: Some(EmbeddingModelSpec {
                        reference: "local/potion-code-16m-v2".into(),
                        revision: None,
                        cache_dir: None,
                        endpoint: None,
                        device: Device::Cpu,
                    }),
                    ..IndexOptions::default()
                },
            )
            .await
            .expect("empty workspace index");
        let before = super::read_workspace_manifest(
            &original,
            &WorkspaceLayout::new(original.join(".zvec-grep")).expect("layout"),
        )
        .expect("manifest read")
        .expect("manifest");
        std::fs::rename(&original, &moved).expect("move workspace");
        let info = service
            .info(InfoOptions {
                root: Some(moved.clone()),
                include_status: true,
            })
            .await
            .expect("moved workspace info");
        let workspace = info.workspace_index.expect("workspace index");
        assert_eq!(
            workspace.root,
            std::fs::canonicalize(&moved).expect("moved root")
        );
        assert_eq!(workspace.path, workspace.root.join(".zvec-grep"));
        assert_eq!(
            workspace.scan.globs(),
            vec![crate::domain::GlobRule::from("*.rs")]
        );
        assert_eq!(info.status.expect("status").files_scanned, 0);
        let (after, clean_scan_supported) =
            update_moved_workspace_index(&mut service, &models, &moved, &before).await;
        if clean_scan_supported {
            verify_pending_build_recovery(&mut service, &models, &moved, &after).await;
        }
        models.close();
    }

    #[tokio::test]
    async fn dropping_a_missing_index_is_an_idempotent_no_op() {
        let directory = tempdir().expect("temporary directory");

        assert!(
            !WorkspaceIndexService::new()
                .drop_index(&InfoOptions {
                    root: Some(directory.path().to_path_buf()),
                    include_status: false,
                })
                .await
                .expect("missing index should be an idempotent no-op")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn drop_rejects_symlinked_storage_without_removing_external_data() {
        use std::{fs, os::unix::fs::symlink};

        for name in ["credentials.key", "temp"] {
            let directory = tempdir().expect("workspace");
            let external = tempdir().expect("external data");
            let home = directory.path().join(".zvec-grep");
            fs::create_dir_all(home.join("index")).expect("index directory");
            fs::write(home.join("manifest.json"), b"saved manifest").expect("manifest");
            fs::write(home.join("index/keep"), b"saved index").expect("index data");
            fs::write(external.path().join("keep"), b"external data").expect("external data");
            symlink(external.path(), home.join(name)).expect("cleanup target alias");

            let error = WorkspaceIndexService::new()
                .drop_index(&InfoOptions {
                    root: Some(directory.path().to_path_buf()),
                    include_status: false,
                })
                .await
                .expect_err("reject storage alias");

            assert!(error.message().contains("symbolic link"), "{name}");
            assert_eq!(
                fs::read(external.path().join("keep")).expect("external data"),
                b"external data"
            );
        }
    }

    #[tokio::test]
    async fn dropping_orphaned_index_storage_does_not_require_a_manifest() {
        let directory = tempdir().expect("workspace");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let home = layout.storage_dir().to_path_buf();
        let storage = home.join("index");
        std::fs::create_dir_all(&storage).expect("orphaned index");
        let service = WorkspaceIndexService::new();
        let options = InfoOptions {
            root: Some(directory.path().to_path_buf()),
            include_status: false,
        };
        assert!(!home.join("manifest.json").exists());
        assert!(!layout.has_build_record().expect("build record"));
        assert!(
            service
                .drop_index(&options)
                .await
                .expect("drop orphaned storage")
        );
        assert!(!storage.exists());
        assert!(
            !service
                .drop_index(&options)
                .await
                .expect("empty container is not an index")
        );
    }

    #[tokio::test]
    async fn cancellation_discards_stage_and_normal_index_keeps_active_storage() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let options = empty_index_options(directory.path());
        service
            .index(&models, options.clone())
            .await
            .expect("initial index");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let active = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("manifest")
        .expect("active");
        let signal = tokio_util::sync::CancellationToken::new();
        signal.cancel();
        service
            .index(
                &models,
                IndexOptions {
                    rebuild: true,
                    signal: Some(signal),
                    ..options.clone()
                },
            )
            .await
            .expect_err("cancelled rebuild");
        assert_eq!(
            super::read_workspace_manifest(
                layout.storage_dir().parent().expect("source root"),
                &layout
            )
            .expect("manifest"),
            Some(active.clone())
        );
        assert!(active.layout().index_dir().exists());
        assert!(!layout.has_build_record().expect("build record"));
        let refresh = crate::pipelines::indexed_search::service::refresh_options(
            &crate::api::context::ContextOptions::default(),
            directory.path().to_path_buf(),
        );
        service
            .index(&models, refresh)
            .await
            .expect("ordinary refresh updates active index");
        let updated = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("manifest")
        .expect("active");
        assert_eq!(updated.storage_generation(), active.storage_generation());
        assert!(active.layout().index_dir().exists());
        service
            .index(
                &models,
                IndexOptions {
                    rebuild: true,
                    ..options
                },
            )
            .await
            .expect("fresh rebuild");
        let rebuilt = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("manifest")
        .expect("active");
        assert_ne!(rebuilt.storage_generation(), active.storage_generation());
        assert_eq!(rebuilt.layout().index_dir(), active.layout().index_dir());
        assert!(rebuilt.layout().index_dir().exists());
        models.close();
    }

    #[tokio::test]
    async fn model_preferences_save_index_changes_but_not_query_overrides() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        service
            .index(&models, empty_index_options(directory.path()))
            .await
            .expect("initial index");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let manifest = super::read_workspace_manifest(directory.path(), &layout)
            .expect("read")
            .expect("manifest");
        let request = crate::api::context::ContextOptions {
            device: Some(Device::Auto),
            model_cache: Some(directory.path().join("temporary-models")),
            ..Default::default()
        };
        let options = crate::pipelines::indexed_search::service::refresh_options(
            &request,
            directory.path().to_path_buf(),
        );
        service.index(&models, options).await.expect("refresh");
        let refreshed = super::read_workspace_manifest(directory.path(), &layout)
            .expect("read")
            .expect("manifest");
        assert_eq!(
            refreshed
                .index()
                .descriptor()
                .expect("indexed workspace")
                .embedding_configs(),
            manifest
                .index()
                .descriptor()
                .expect("indexed workspace")
                .embedding_configs()
        );
        service
            .index(
                &models,
                IndexOptions {
                    root: Some(directory.path().to_path_buf()),
                    device: Some(Device::Auto),
                    model_cache: Some(directory.path().join("saved-models")),
                    ..Default::default()
                },
            )
            .await
            .expect("explicit configuration update");
        let configured = super::read_workspace_manifest(directory.path(), &layout)
            .expect("read")
            .expect("manifest");
        assert_eq!(
            configured.storage_generation(),
            manifest.storage_generation()
        );
        let saved = serde_json::to_value(&configured).expect("manifest serialization");
        for runtime in saved["index"]["descriptor"]["embeddingConfigs"]
            .as_object()
            .expect("runtimes")
            .values()
        {
            assert_eq!(runtime["device"], "cpu");
            assert_eq!(
                runtime["cacheDir"],
                serde_json::json!(directory.path().join("saved-models"))
            );
        }
        let replacement = directory.path().join("replacement-models");
        service
            .index(
                &models,
                IndexOptions {
                    root: Some(directory.path().to_path_buf()),
                    model_cache: Some(replacement.clone()),
                    ..Default::default()
                },
            )
            .await
            .expect("replace saved cache preference");
        let replaced = super::read_workspace_manifest(directory.path(), &layout)
            .expect("read")
            .expect("manifest");
        assert_eq!(
            replaced.storage_generation(),
            configured.storage_generation()
        );
        for config in replaced
            .index()
            .descriptor()
            .expect("index")
            .embedding_configs()
            .values()
        {
            assert_eq!(config.cache_dir.as_ref(), Some(&replacement));
        }
        models.close();
    }

    #[tokio::test]
    async fn abandoned_rebuild_does_not_change_normal_index_settings_or_storage() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let options = empty_index_options(directory.path());
        service
            .index(&models, options.clone())
            .await
            .expect("initial index");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let active = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("read")
        .expect("active");
        let mut target = build_target(&active);
        let mut globs = target.scan().globs().to_vec();
        globs.push("*.rs".into());
        target = crate::domain::Workspace::new(
            target.source_root(),
            target.layout().clone(),
            ScanRulesUpdate {
                globs: Some(globs),
                ..ScanRulesUpdate::default()
            }
            .apply(target.scan())
            .expect("scan rules"),
            target.index_version(),
            target.storage_generation().map(str::to_owned),
            target.created_epoch_ms(),
            target.updated_epoch_ms(),
            target.index().clone(),
        )
        .expect("workspace");
        target = {
            let index = target.index().descriptor().expect("index");
            let mut configs = index.embedding_configs().clone();
            configs.values_mut().next().expect("runtime").endpoint =
                Some("https://abandoned.test/embeddings".into());
            let index = crate::domain::IndexDescriptor::new(
                index.default_embedding_model().clone(),
                index.embedding_routes().clone(),
                configs,
                index.fts(),
            )
            .expect("descriptor");
            crate::domain::Workspace::new(
                target.source_root(),
                target.layout().clone(),
                target.scan().clone(),
                target.index_version(),
                target.storage_generation().map(str::to_owned),
                target.created_epoch_ms(),
                target.updated_epoch_ms(),
                crate::domain::IndexState::Enabled(Box::new(index)),
            )
            .expect("workspace")
        };
        let abandoned = target;
        super::prepare_build(&abandoned).expect("crashed build");
        std::fs::write(
            abandoned
                .layout()
                .staged_index_dir()
                .join("unfinished-data"),
            "discard me",
        )
        .expect("unfinished build data");
        service
            .index(&models, options.clone())
            .await
            .expect("ordinary index uses active settings");
        let updated = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("read")
        .expect("active");
        assert_eq!(updated.storage_generation(), active.storage_generation());
        assert_eq!(updated.scan(), active.scan());
        assert_eq!(
            updated
                .index()
                .descriptor()
                .expect("indexed workspace")
                .embedding_configs(),
            active
                .index()
                .descriptor()
                .expect("indexed workspace")
                .embedding_configs()
        );
        assert!(!abandoned.layout().staged_index_dir().exists());
        assert!(!layout.has_build_record().expect("build record"));
        models.close();
    }

    #[tokio::test]
    async fn explicit_rebuild_starts_over_after_a_completed_publication() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let options = empty_index_options(directory.path());
        service
            .index(&models, options.clone())
            .await
            .expect("initial index");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let active = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("read")
        .expect("active");
        let published = build_target(&active);
        super::prepare_build(&published).expect("build");
        super::publish_build(published.clone(), super::epoch_millis())
            .expect("publish completed build");
        service
            .index(
                &models,
                IndexOptions {
                    rebuild: true,
                    ..options
                },
            )
            .await
            .expect("fresh explicit rebuild");
        let rebuilt = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("read")
        .expect("active");
        assert_ne!(rebuilt.storage_generation(), published.storage_generation());
        assert_eq!(active.layout().index_dir(), rebuilt.layout().index_dir());
        assert!(!published.layout().staged_index_dir().exists());
        assert!(rebuilt.layout().index_dir().exists());
        assert!(!layout.has_build_record().expect("build record"));
        models.close();
    }

    #[tokio::test]
    async fn failed_finalization_does_not_publish_an_incomplete_rebuild() {
        let directory = tempdir().expect("workspace");
        let mut service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let options = empty_index_options(directory.path());
        service
            .index(&models, options.clone())
            .await
            .expect("initial index");
        let layout = WorkspaceLayout::new(
            super::resolve_directory(Some(directory.path()))
                .expect("root")
                .join(".zvec-grep"),
        )
        .expect("layout");
        let active = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("manifest")
        .expect("active");
        service.fail_index_completion = true;
        let error = service
            .index(
                &models,
                IndexOptions {
                    rebuild: true,
                    ..options
                },
            )
            .await
            .expect_err("finalization fails");
        assert!(error.message().contains("finalization"));
        assert_eq!(
            super::read_workspace_manifest(
                layout.storage_dir().parent().expect("source root"),
                &layout
            )
            .expect("manifest"),
            Some(active.clone())
        );
        assert!(active.layout().index_dir().exists());
        assert!(!layout.has_build_record().expect("build record"));
        // The unchanged active index does not need a query-driven refresh.
        assert!(
            !service
                .workspace_needs_refresh(
                    directory.path(),
                    &layout,
                    &super::LockWait::new(None, None).expect("wait"),
                    None,
                )
                .await
                .expect("refresh decision")
        );
        assert!(
            service
                .drop_index(&InfoOptions {
                    root: Some(directory.path().to_path_buf()),
                    include_status: false
                })
                .await
                .expect("drop incomplete build")
        );
        assert!(!layout.has_build_record().expect("build record"));
        assert!(!active.layout().index_dir().exists());
        models.close();
    }

    #[tokio::test]
    async fn cancelled_refresh_scan_releases_its_read_lock() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        service
            .index(&models, empty_index_options(directory.path()))
            .await
            .expect("initial index");
        let layout = WorkspaceLayout::new(
            super::resolve_directory(Some(directory.path()))
                .expect("root")
                .join(".zvec-grep"),
        )
        .expect("layout");
        let signal = super::CancellationToken::new();
        signal.cancel();
        // Admission stays uncancelled so this exercises the scanner's token.
        let wait = super::LockWait::new(None, None).expect("wait");
        let error = service
            .workspace_needs_refresh(directory.path(), &layout, &wait, Some(signal))
            .await
            .expect_err("cancelled scan");
        assert_eq!(error.code(), crate::EngineError::CANCELLED);
        let _writer = super::LockWait::new(None, Some(0))
            .expect("immediate acquisition")
            .acquire(
                directory.path(),
                &layout,
                super::LockMode::Exclusive,
                "after cancelled scan",
            )
            .await
            .expect("scan releases its storage and read lock");
        models.close();
    }

    fn empty_index_options(root: &Path) -> IndexOptions {
        IndexOptions {
            root: Some(root.to_path_buf()),
            embedding: Some(EmbeddingModelSpec {
                reference: "local/potion-code-16m-v2".into(),
                revision: None,
                cache_dir: None,
                endpoint: None,
                device: Device::Cpu,
            }),
            ..IndexOptions::default()
        }
    }

    #[tokio::test]
    async fn automatic_refresh_does_not_create_a_missing_index() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let refresh = crate::pipelines::indexed_search::service::refresh_options(
            &crate::api::context::ContextOptions::default(),
            directory.path().to_path_buf(),
        );
        let error = service
            .index(&models, refresh)
            .await
            .expect_err("refresh needs an existing index");
        assert_eq!(error.code(), crate::EngineError::NOT_FOUND);
        assert!(!directory.path().join(".zvec-grep").exists());
        models.close();
    }

    #[tokio::test]
    async fn automatic_refresh_rechecks_index_after_waiting_for_a_writer() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        service
            .index(&models, empty_index_options(directory.path()))
            .await
            .expect("initial index");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let writer = super::LockWait::new(None, None)
            .expect("lock wait")
            .acquire(
                directory.path(),
                &layout,
                super::LockMode::Exclusive,
                "fixture writer",
            )
            .await
            .expect("hold writer admission");
        let options = crate::pipelines::indexed_search::service::refresh_options(
            &crate::api::context::ContextOptions::default(),
            directory.path().to_path_buf(),
        );
        let refresh = service.index(&models, options);
        tokio::pin!(refresh);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(30), refresh.as_mut())
                .await
                .is_err(),
            "refresh must wait for the writer"
        );
        std::fs::remove_dir_all(layout.storage_dir()).expect("delete queued refresh's index");
        drop(writer);

        let error = refresh.await.expect_err("index disappeared while queued");
        assert_eq!(error.code(), crate::EngineError::NOT_FOUND);
        assert!(!layout.manifest_path().exists());
        models.close();
    }

    #[tokio::test]
    async fn unrelated_workspaces_can_share_a_directory_name() {
        let directory = tempdir().expect("workspaces");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        for parent in ["first", "second"] {
            let root = directory.path().join(parent).join("docs");
            std::fs::create_dir_all(&root).expect("workspace directory");
            service
                .index(&models, empty_index_options(&root))
                .await
                .expect("unrelated docs workspace is addressed by its root");
            let info = service
                .info(InfoOptions {
                    root: Some(root.clone()),
                    include_status: false,
                })
                .await
                .expect("workspace info");
            let workspace = info.workspace_index.expect("workspace index");
            assert_eq!(workspace.root, root.canonicalize().expect("canonical root"));
        }
        models.close();
    }

    async fn assert_nested_index_keeps_parent(model: &str, rebuild: bool) {
        let directory = tempdir().expect("nested workspaces");
        let root = std::fs::canonicalize(directory.path()).expect("parent root");
        let child = root.join("sub");
        std::fs::create_dir(root.join("docs")).expect("parent sources");
        std::fs::create_dir_all(child.join("src")).expect("child sources");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let mut parent_options = empty_index_options(&root);
        parent_options.embedding.as_mut().expect("model").reference =
            "local/potion-retrieval-32m".into();
        parent_options.scan.globs = Some(vec!["docs/**".into()]);
        service
            .index(&models, parent_options)
            .await
            .expect("parent index");
        let parent_layout = WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout");
        let parent_home = parent_layout.storage_dir().to_path_buf();
        let parent_bytes =
            std::fs::read(parent_home.join("manifest.json")).expect("parent manifest");
        let parent = super::read_workspace_manifest(
            parent_layout.storage_dir().parent().expect("source root"),
            &parent_layout,
        )
        .expect("manifest read")
        .expect("parent manifest");
        assert_eq!(
            service
                .info(InfoOptions {
                    root: Some(child.clone()),
                    include_status: false
                })
                .await
                .expect("ancestor info")
                .root,
            root
        );

        let mut options = empty_index_options(&child);
        options.embedding.as_mut().expect("model").reference = model.into();
        options.scan.globs = Some(vec!["src/**".into()]);
        options.rebuild = rebuild;
        service
            .index(&models, options)
            .await
            .expect("independent child index");
        let child_layout = WorkspaceLayout::new(child.join(".zvec-grep")).expect("layout");
        let indexed = super::read_workspace_manifest(
            child_layout.storage_dir().parent().expect("source root"),
            &child_layout,
        )
        .expect("child manifest read")
        .expect("child owns its manifest");
        assert_eq!(
            indexed.source_root(),
            child.canonicalize().expect("child root")
        );
        assert_eq!(
            indexed
                .index()
                .descriptor()
                .map(crate::domain::IndexDescriptor::default_embedding_model)
                .expect("child model")
                .model()
                .reference(),
            model
        );
        assert_eq!(
            indexed.scan().globs(),
            vec![crate::domain::GlobRule::from("src/**")]
        );
        assert_eq!(
            std::fs::read(parent_home.join("manifest.json")).expect("parent manifest"),
            parent_bytes
        );
        assert!(
            super::directory_exists(parent.layout().index_dir()).expect("parent storage remains")
        );
        assert_eq!(
            service
                .info(InfoOptions {
                    root: Some(child.clone()),
                    include_status: true
                })
                .await
                .expect("child info")
                .root,
            child
        );

        let mut incompatible = empty_index_options(&child);
        incompatible.embedding.as_mut().expect("model").reference =
            if model == "local/potion-retrieval-32m" {
                "local/potion-code-16m-v2".into()
            } else {
                "local/potion-retrieval-32m".into()
            };
        service
            .index(&models, incompatible)
            .await
            .expect_err("existing child model still requires rebuild");
        models.close();
    }

    #[tokio::test]
    async fn nested_index_with_same_model_keeps_parent() {
        assert_nested_index_keeps_parent("local/potion-retrieval-32m", false).await;
    }

    #[tokio::test]
    async fn nested_index_with_different_model_does_not_require_rebuild() {
        assert_nested_index_keeps_parent("local/potion-code-16m-v2", false).await;
    }

    #[tokio::test]
    async fn nested_index_rebuild_keeps_parent() {
        assert_nested_index_keeps_parent("local/potion-code-16m-v2", true).await;
    }

    #[tokio::test]
    async fn dropping_a_deleted_source_directory_reports_missing_without_recreating_it() {
        let directory = tempdir().expect("workspace roots");
        let deleted = directory.path().join("deleted");
        let replacement = directory.path().join("replacement");
        std::fs::create_dir(&deleted).expect("original root");
        std::fs::create_dir(&replacement).expect("replacement root");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        service
            .index(&models, empty_index_options(&deleted))
            .await
            .expect("original workspace index");
        std::fs::remove_dir_all(&deleted).expect("source directory deleted externally");
        let options = InfoOptions {
            root: Some(deleted.clone()),
            include_status: false,
        };
        for _ in 0..2 {
            let error = service
                .drop_index(&options)
                .await
                .expect_err("source directory is missing");
            assert_eq!(error.code(), crate::EngineError::NOT_FOUND);
            assert!(!deleted.exists());
        }
        service
            .index(&models, empty_index_options(&replacement))
            .await
            .expect("replacement workspace has its own index");
        models.close();
    }

    #[tokio::test]
    async fn dropping_a_moved_workspace_removes_its_local_index() {
        let directory = tempdir().expect("workspace roots");
        let original = directory.path().join("original");
        let moved = directory.path().join("moved");
        let replacement = directory.path().join("replacement");
        std::fs::create_dir(&original).expect("original root");
        std::fs::create_dir(&replacement).expect("replacement root");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        service
            .index(&models, empty_index_options(&original))
            .await
            .expect("original workspace index");
        std::fs::rename(&original, &moved).expect("move without reopening index");
        assert!(
            service
                .drop_index(&InfoOptions {
                    root: Some(moved.clone()),
                    include_status: false,
                })
                .await
                .expect("drop moved workspace")
        );
        assert!(!moved.join(".zvec-grep/manifest.json").exists());

        service
            .index(&models, empty_index_options(&replacement))
            .await
            .expect("another root can be indexed");
        models.close();
    }

    #[tokio::test]
    async fn copied_pending_first_build_uses_its_root_without_changing_the_original() {
        let directory = tempdir().expect("workspace roots");
        let original = directory.path().join("original");
        let copy = directory.path().join("copy");
        std::fs::create_dir(&original).expect("original root");
        std::fs::create_dir_all(copy.join(".zvec-grep/temp")).expect("copy home");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        service
            .index(&models, empty_index_options(&original))
            .await
            .expect("create workspace fixture");
        let layout = WorkspaceLayout::new(original.join(".zvec-grep")).expect("layout");
        let home = layout.storage_dir().to_path_buf();
        let manifest = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("read")
        .expect("manifest");
        super::prepare_build(&build_target(&manifest)).expect("simulate crashed first build");
        std::fs::remove_file(home.join("manifest.json")).expect("unpublished fixture");
        let original_build = original.join(".zvec-grep/temp/build.json");
        let original_bytes = std::fs::read(&original_build).expect("original pending build");
        assert!(!original.join(".zvec-grep/manifest.json").exists());
        std::fs::copy(&original_build, copy.join(".zvec-grep/temp/build.json"))
            .expect("copy pending metadata");
        service
            .index(&models, empty_index_options(&copy))
            .await
            .expect("a copy is addressed by its own root");
        let copied = super::read_workspace_manifest(
            &copy,
            &WorkspaceLayout::new(copy.join(".zvec-grep")).expect("layout"),
        )
        .expect("copied manifest")
        .expect("published copy");
        assert_eq!(
            copied.source_root(),
            copy.canonicalize().expect("copy root")
        );
        assert_eq!(
            std::fs::read(original_build).expect("original build unchanged"),
            original_bytes
        );
        models.close();
    }

    #[tokio::test]
    async fn index_normalizes_requested_ignore_paths_before_saving() {
        let directory = tempdir().expect("workspace");
        let root = directory.path().join("source");
        std::fs::create_dir_all(root.join("config")).expect("source directory");
        let root = root.canonicalize().expect("source root");
        let external = root.parent().expect("parent").join("external.ignore");
        std::fs::write(&external, "").expect("external rules");
        std::fs::write(root.join("config/rules.ignore"), "*\n").expect("internal rules");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        service
            .index(
                &models,
                IndexOptions {
                    scan: ScanRulesUpdate {
                        ignore_files: Some(vec![
                            "../external.ignore".into(),
                            root.join("config/rules.ignore"),
                            "missing.ignore".into(),
                            "../missing.ignore".into(),
                        ]),
                        ..ScanRulesUpdate::default()
                    },
                    ..empty_index_options(&root)
                },
            )
            .await
            .expect("index with normalized ignore paths");
        let layout = WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout");
        let manifest = super::read_workspace_manifest(&root, &layout)
            .expect("read manifest")
            .expect("published workspace");
        let missing_external = external.with_file_name("missing.ignore");
        assert_eq!(
            manifest.scan().ignore_files().collect::<Vec<_>>(),
            [
                external.as_path(),
                Path::new("config/rules.ignore"),
                Path::new("missing.ignore"),
                missing_external.as_path(),
            ]
        );
        models.close();
    }

    #[tokio::test]
    async fn zero_size_limit_persists_and_indexes_no_files() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("source.txt"), "source text").expect("source file");
        std::fs::write(directory.path().join("empty.txt"), "").expect("empty file");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let result = service
            .index(
                &models,
                IndexOptions {
                    scan: ScanRulesUpdate {
                        max_file_size_bytes: Some(Some(0)),
                        ..ScanRulesUpdate::default()
                    },
                    ..empty_index_options(directory.path())
                },
            )
            .await
            .expect("index with zero size limit");
        assert_eq!(result.files_added, 0);
        assert_eq!(result.files_failed, 0);
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let manifest = super::read_workspace_manifest(directory.path(), &layout)
            .expect("read manifest")
            .expect("published workspace");
        assert_eq!(manifest.scan().max_file_size_bytes(), Some(0));
        let result = service
            .index(&models, empty_index_options(directory.path()))
            .await
            .expect("reuse saved zero limit");
        assert_eq!(result.files_added, 0);
        assert_eq!(result.files_failed, 0);
        models.close();
    }

    #[tokio::test]
    async fn invalid_scan_rules_do_not_create_index_or_acquire_models() {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("invalid.ignore"), "[z-a]\n")
            .expect("invalid ignore rules");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        for scan in [
            ScanRulesUpdate {
                globs: Some(vec!["[".into()]),
                ..ScanRulesUpdate::default()
            },
            ScanRulesUpdate {
                ignore_files: Some(vec!["invalid.ignore".into()]),
                ..ScanRulesUpdate::default()
            },
        ] {
            let error = service
                .index(
                    &models,
                    IndexOptions {
                        scan,
                        ..empty_index_options(directory.path())
                    },
                )
                .await
                .expect_err("invalid scan rules");
            assert_eq!(error.code(), crate::EngineError::INVALID_ARGUMENT);
            let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
            let home = layout.storage_dir().to_path_buf();
            assert!(!home.join("manifest.json").exists());
            assert!(!layout.has_build_record().expect("build record"));
            assert!(!layout.has_index_data().expect("no index data"));
            assert_eq!(models.snapshot().cached_runtimes, 0);
        }
    }

    #[tokio::test]
    async fn invalid_scan_update_preserves_manifest_and_pending_rebuild() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        service
            .index(&models, empty_index_options(directory.path()))
            .await
            .expect("initial index");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let active = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("read")
        .expect("active index");
        let pending = build_target(&active);
        super::prepare_build(&pending).expect("pending rebuild");
        std::fs::write(directory.path().join("invalid.ignore"), "[z-a]\n")
            .expect("invalid ignore rules");
        let error = service
            .index(
                &models,
                IndexOptions {
                    scan: ScanRulesUpdate {
                        ignore_files: Some(vec!["invalid.ignore".into()]),
                        ..ScanRulesUpdate::default()
                    },
                    ..empty_index_options(directory.path())
                },
            )
            .await
            .expect_err("invalid explicit ignore rules");
        assert_eq!(error.code(), crate::EngineError::INVALID_ARGUMENT);
        assert_eq!(
            super::read_workspace_manifest(
                layout.storage_dir().parent().expect("source root"),
                &layout
            )
            .expect("unchanged manifest"),
            Some(active.clone())
        );
        assert!(layout.has_build_record().expect("build record"));
        assert!(pending.layout().staged_index_dir().exists());
        models.close();
    }

    #[tokio::test]
    async fn initial_model_failure_leaves_no_workspace_metadata() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let mut options = empty_index_options(directory.path());
        options.embedding.as_mut().expect("model spec").revision = Some("unsupported".into());
        let error = service
            .index(&models, options)
            .await
            .expect_err("model acquisition fails");
        assert_eq!(error.code(), crate::EngineError::UNSUPPORTED);
        assert_eq!(models.snapshot().cached_runtimes, 0);
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let home = layout.storage_dir().to_path_buf();
        assert!(!home.join("manifest.json").exists());
        assert!(!layout.has_build_record().expect("build record"));
        assert!(
            !service
                .drop_index(&InfoOptions {
                    root: Some(directory.path().to_path_buf()),
                    include_status: false,
                })
                .await
                .expect("no index to drop")
        );
        service
            .index(&models, empty_index_options(directory.path()))
            .await
            .expect("retry");
        let manifest = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("manifest")
        .expect("index");
        assert_eq!(
            manifest.source_root(),
            directory.path().canonicalize().expect("root")
        );
        models.close();
    }

    #[tokio::test]
    async fn initial_build_cancellation_leaves_no_published_or_pending_index() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let signal = tokio_util::sync::CancellationToken::new();
        signal.cancel();
        service
            .index(
                &models,
                IndexOptions {
                    signal: Some(signal),
                    ..empty_index_options(directory.path())
                },
            )
            .await
            .expect_err("initial build cancelled");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let home = layout.storage_dir().to_path_buf();
        assert!(!home.join("manifest.json").exists());
        assert!(!layout.has_build_record().expect("build record"));
        assert!(!layout.has_index_data().expect("no abandoned index data"));
        service
            .index(&models, empty_index_options(directory.path()))
            .await
            .expect("fresh initial build");
        assert!(
            super::read_workspace_manifest(
                layout.storage_dir().parent().expect("source root"),
                &layout
            )
            .expect("manifest")
            .is_some()
        );
        models.close();
    }

    #[tokio::test]
    async fn index_concurrency_is_ephemeral_and_queries_ignore_refresh_overrides() {
        let directory = tempdir().expect("workspace");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let mut options = empty_index_options(directory.path());
        options.embedding.as_mut().expect("model").reference = "local/all-minilm-l6-v2".into();
        options.embedding.as_mut().expect("model").cache_dir =
            Some(directory.path().join("model-cache"));
        options.embedding_concurrency = Some(8);
        service
            .index(&models, options)
            .await
            .expect("empty index with override");
        let layout = WorkspaceLayout::new(directory.path().join(".zvec-grep")).expect("layout");
        let manifest = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("manifest")
        .expect("index");
        let serialized = serde_json::to_string(&manifest).expect("manifest serialization");
        assert!(!serialized.contains("embedding_concurrency"));
        assert!(!serialized.contains("embeddingConcurrency"));
        let default = crate::api::context::ContextOptions {
            model_cache: Some(directory.path().join("model-cache")),
            ..Default::default()
        };
        let first = crate::pipelines::indexed_search::service::acquire_search_model(
            &models, &manifest, &default,
        )
        .expect("query default");
        let second = crate::pipelines::indexed_search::service::acquire_search_model(
            &models,
            &manifest,
            &crate::api::context::ContextOptions {
                embedding_concurrency: Some(24),
                ..default
            },
        )
        .expect("query with refresh override");
        assert_eq!(
            models.snapshot().cached_runtimes,
            1,
            "queries share their default budget"
        );
        assert_eq!(models.snapshot().active_leases, 2);
        assert!(
            !directory.path().join("model-cache").exists(),
            "empty work does not load a model"
        );
        drop(first);
        drop(second);
        models.close();
    }

    #[tokio::test]
    async fn composes_workspace_lifecycle_around_the_indexing_pipeline() {
        let directory = tempdir().expect("temporary directory");
        let sources = directory.path().join("sources");
        std::fs::create_dir(&sources).expect("source directory");
        std::fs::create_dir(directory.path().join("model-cache")).expect("saved model cache");
        let service = WorkspaceIndexService::new();
        let models = ModelRuntimeManager::new();
        let mut options = empty_index_options(directory.path());
        options.scan.globs = Some(vec!["sources/**".into()]);
        options.embedding.as_mut().expect("local model").cache_dir =
            Some(directory.path().join("model-cache"));
        let result = service
            .index(&models, options.clone())
            .await
            .expect("empty workspace should index");
        assert_eq!(result.files_scanned, 0);

        let info_options = InfoOptions {
            root: Some(directory.path().to_path_buf()),
            include_status: true,
        };
        let info = service
            .info(info_options.clone())
            .await
            .expect("workspace info");
        assert!(info.indexed);
        assert_eq!(info.status.expect("index status").files_stored, 0);
        assert!(info.workspace_index.is_some());
        let layout = WorkspaceLayout::new(info.root.join(".zvec-grep")).expect("layout");
        let manifest = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("manifest read")
        .expect("manifest");
        let serialized = serde_json::to_value(&manifest).expect("manifest serialization");
        assert_eq!(
            serialized["index"]["descriptor"]["embeddingConfigs"]["local/potion-code-16m-v2"]["cacheDir"],
            serde_json::json!(directory.path().join("model-cache"))
        );
        let lease = crate::pipelines::indexed_search::service::acquire_search_model(
            &models,
            &manifest,
            &crate::api::context::ContextOptions::default(),
        )
        .expect("search model");
        assert_eq!(
            models.snapshot().cached_runtimes,
            1,
            "search reuses the configured model cache"
        );
        drop(lease);

        // An incompatible physical index requires an explicit rebuild.
        write_previous_index_version(&info.home, &manifest);
        let error = service
            .index(
                &models,
                IndexOptions {
                    root: Some(directory.path().to_path_buf()),
                    ..IndexOptions::default()
                },
            )
            .await
            .expect_err("previous index needs rebuild");
        assert_eq!(error.code(), crate::EngineError::INDEX_INCOMPATIBLE);
        assert!(
            error
                .help()
                .expect("rebuild guidance")
                .contains("zg --index --rebuild")
        );

        service
            .index(
                &models,
                IndexOptions {
                    rebuild: true,
                    ..options
                },
            )
            .await
            .expect("rebuild uses explicitly supplied configuration");
        let rebuilt = super::read_workspace_manifest(
            layout.storage_dir().parent().expect("source root"),
            &layout,
        )
        .expect("manifest read")
        .expect("manifest");
        assert_eq!(rebuilt.index_version(), Some(super::CURRENT_INDEX_VERSION));
        assert_eq!(rebuilt.source_root(), manifest.source_root());
        assert_eq!(rebuilt.scan(), manifest.scan());
        assert_eq!(
            rebuilt
                .index()
                .descriptor()
                .expect("indexed workspace")
                .embedding_configs(),
            manifest
                .index()
                .descriptor()
                .expect("indexed workspace")
                .embedding_configs()
        );
        assert!(rebuilt.created_epoch_ms() >= manifest.created_epoch_ms());
        assert_ne!(rebuilt.storage_generation(), manifest.storage_generation());

        assert!(service.drop_index(&info_options).await.expect("drop index"));
        assert!(
            !super::directory_exists(rebuilt.layout().index_dir()).expect("storage was deleted")
        );
        models.close();
    }
}

#[cfg(test)]
mod e8_device_guard_tests {
    use super::*;

    #[test]
    fn legacy_auto_and_accelerator_incremental_writes_fail_closed() {
        for rebuilding in [false, true] {
            assert!(
                WorkspaceIndexService::ensure_device_write_is_safe(Some(Device::Auto), rebuilding)
                    .is_err()
            );
        }
        for device in [Device::Vulkan, Device::Cuda, Device::Metal] {
            assert!(
                WorkspaceIndexService::ensure_device_write_is_safe(Some(device), false).is_err()
            );
            assert!(WorkspaceIndexService::ensure_device_write_is_safe(Some(device), true).is_ok());
        }
        for rebuilding in [false, true] {
            assert!(
                WorkspaceIndexService::ensure_device_write_is_safe(Some(Device::Cpu), rebuilding)
                    .is_ok()
            );
            assert!(WorkspaceIndexService::ensure_device_write_is_safe(None, rebuilding).is_ok());
        }
    }

    #[test]
    fn device_change_requires_rebuild_guard() {
        assert!(!device_change_requires_rebuild(
            Some(Device::Cpu),
            Some(Device::Cpu),
            false
        ));
        assert!(device_change_requires_rebuild(
            Some(Device::Cpu),
            Some(Device::Vulkan),
            false
        ));
        assert!(!device_change_requires_rebuild(
            Some(Device::Cpu),
            Some(Device::Vulkan),
            true
        ));
        assert!(!device_change_requires_rebuild(
            None,
            Some(Device::Vulkan),
            false
        ));
        assert!(!device_change_requires_rebuild(
            Some(Device::Cpu),
            Some(Device::Auto),
            false
        ));
    }
}
