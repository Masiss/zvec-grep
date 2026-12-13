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
    Action, FreshnessEvidence, ManifestEvidence, PendingWork, Request, SourceEvidence,
    StorageEvidence,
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
        let freshness = FreshnessEvidence {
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
        let action = FreshnessEvidence {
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
                    *crate::utils::lock_mutex(&completion) = Some(progress);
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
        let completed = crate::utils::lock_mutex(&completion)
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
    let eligibility = clean_scan::eligible(options);
    if !eligibility.eligible {
        tracing::debug!(
            reason = ?eligibility.reason,
            "clean-scan fast path not eligible for this run"
        );
    }
    let eligible = eligibility.eligible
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

pub(super) fn device_change_requires_rebuild(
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
    config: &crate::config::GlobalConfig,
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
            .or_else(|| config.provider_api_key(provider).map(str::to_owned))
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
    let config = crate::config::GlobalConfig::load()?;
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
    let config = crate::config::GlobalConfig::load()?;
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
        global_default: config.default_embedding().map(str::to_owned),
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
mod tests;
