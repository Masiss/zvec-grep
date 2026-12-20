use std::{fmt, path::Path};

use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio_util::sync::CancellationToken;
use zg_host_native::NativeScanner;

use super::freshness::{
    Action, FreshnessEvidence, ManifestEvidence, PendingWork, Request, StorageEvidence,
};
use super::freshness_probe;
use super::resource_profile;

use crate::{
    EngineError,
    api::index::{
        IndexOptions, IndexResult,
        progress::{DETAIL_SAVING_INDEX, IndexProgress},
    },
    domain::{Workspace, WorkspaceLayout, model::Device},
    models::{ModelRuntimeLease, ModelRuntimeManager},
    storage::{IndexStore, StoreMode, types::WorkspaceIndexStorageOptions},
    utils::resolve_directory,
    workspace::{
        index::{
            discard_build, preflight_rebuild, prepare_build, recover_build,
            recover_build_for_rebuild,
        },
        lock::{LockGuard, LockMode, LockWait},
        manifest::read_workspace_manifest,
    },
};

use super::clean_scan;
use super::entry::index_workspace_with_digest;
use super::execution::{IndexEmbeddingRuntime, IndexingContext};
use super::pipeline::PlannedPass;

#[cfg(test)]
use crate::{
    utils::directory_exists,
    workspace::{CURRENT_INDEX_VERSION, index::publish_build, manifest::write_workspace_manifest},
};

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

enum NoopPreflight {
    Noop(IndexResult),
    Work(PlannedPass),
}

#[derive(Clone)]
pub(crate) struct WorkspaceIndexService {
    writers: crate::workspace::writer::WriterContexts,
    scanner: NativeScanner,
    #[cfg(test)]
    fail_index_completion: bool,
}

impl WorkspaceIndexService {
    pub(crate) fn new() -> Self {
        Self {
            writers: crate::workspace::writer::WriterContexts::default(),
            scanner: NativeScanner::default(),
            #[cfg(test)]
            fail_index_completion: false,
        }
    }

    pub(crate) fn active_writer(
        &self,
        storage_dir: &Path,
    ) -> Option<crate::workspace::writer::WriterLease> {
        self.writers.borrow(storage_dir)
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
        let mut home_lock = Arc::new(
            LockWait::new(options.signal.as_ref(), options.lock_timeout_ms)?
                .acquire(
                    &requested_root,
                    &layout,
                    if options.rebuild {
                        LockMode::Rebuild
                    } else {
                        LockMode::Exclusive
                    },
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
        let mut precomputed_plan = None;
        if action == Action::TryNoopPass
            && manifest_state_matches(&workspace, existing.as_ref(), &layout)
        {
            match self
                .read_only_noop_pass(
                    &workspace,
                    &options,
                    Arc::clone(&home_lock),
                    existing.as_ref().map(Workspace::updated_epoch_ms),
                )
                .await?
            {
                Some(NoopPreflight::Noop(result)) => {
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
                Some(NoopPreflight::Work(planned)) if !rebuilding => {
                    precomputed_plan = Some(planned);
                }
                Some(NoopPreflight::Work(_)) | None => {}
            }
        }
        if rebuilding {
            options.changes.clear();
            if let Some(active) = existing.as_ref() {
                preflight_rebuild(layout.storage_dir(), active.layout().index_dir())?;
            }
            prepare_build(&workspace)?;
            if options.rebuild {
                // Staging is prepared: release the workspace/read-cache
                // barrier so readers can keep reading the previously
                // published generation while the new one builds (P2).
                // Writer intent stays held exclusively (LockMode::Rebuild);
                // the barrier is re-acquired before publication below.
                let guard = Arc::get_mut(&mut home_lock).ok_or_else(|| {
                    EngineError::internal("index home lock is unexpectedly shared before staging")
                })?;
                guard.release_workspace_barrier();
            }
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
                precomputed_plan,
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
        let freshness_after =
            if (plan_digest.is_some() || freshness_before.is_some()) && !failed_or_pending {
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
        // A rebuild released the workspace barrier for staging; re-acquire
        // it before the publication swap so admitted readers drain first
        // and no reader can observe a partially swapped index directory.
        let _publish_barrier = if options.rebuild {
            Some(
                LockWait::new(options.signal.as_ref(), options.lock_timeout_ms)?
                    .acquire_publish_barrier(&layout, "index.publish")
                    .await?,
            )
        } else {
            None
        };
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
    ) -> Result<Option<NoopPreflight>, EngineError> {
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
                allow_read_only: true,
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
            // publishing: hand the already-scanned plan to the writable pass
            // instead of walking and classifying the whole tree again.
            return Ok(Some(NoopPreflight::Work(planned)));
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
        Ok(Some(NoopPreflight::Noop(IndexResult {
            files_scanned: planned.scanned_len,
            files_unchanged: planned.unchanged(),
            duration_micros: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
            skipped: planned.skipped,
            skipped_counts: planned.skipped_counts,
            ..IndexResult::default()
        })))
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

mod clean_scan_verify;
mod index_entry;
mod models;
mod operations;
mod options;

use clean_scan_verify::{
    CleanScanPlan, clean_scan_source_before_pipeline, verify_clean_scan_before_index,
};
use index_entry::{
    StoredIndexProbe, load_index_workspace, manifest_state_matches, missing_refresh_index,
    prepare_workspace_index, publish_index_state, report_index_completion, stored_index_probe,
};
use models::normalize_model_paths;
use options::{epoch_millis, resolve_scan};

pub(in crate::pipelines) use models::{assert_embedding_compatible, environment_api_key};

#[cfg(test)]
use index_entry::index_workspace_state;
#[cfg(test)]
use models::{acquire_index_models, acquire_model};
#[cfg(test)]
use options::saved_embedding_config;

mod run;

#[cfg(test)]
mod tests;
