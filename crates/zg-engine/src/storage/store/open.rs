//! IndexStore construction, lookup/lock plumbing, and lifecycle.

use super::*;
use std::io::Write;

impl IndexStore {
    /// Opens the common case: incremental writes, no maintenance configuration.
    pub(crate) fn open(options: WorkspaceIndexStorageOptions) -> EngineResult<Self> {
        Self::open_with(options, StoreMode::Incremental, None)
    }

    /// The only other entry point: the caller states the write mode and, if it
    /// has one, the maintenance configuration.
    pub(crate) fn open_with(
        options: WorkspaceIndexStorageOptions,
        mode: StoreMode,
        maintenance_config: Option<MaintenanceConfig>,
    ) -> EngineResult<Self> {
        // Graph extraction and resolution are not enabled in this release.
        // Re-enabling graph indexing requires rebuilding any unmaintained graph.
        Self::open_with_mode(
            options,
            false,
            maintenance_config,
            mode,
            StoreHooks::production(),
        )
    }

    /// Opens with injected hooks (see [`StoreHooks`]); production callers use
    /// [`Self::open`]/[`Self::open_with`], which resolve production hooks.
    #[cfg(test)]
    pub(crate) fn open_with_hooks(
        options: WorkspaceIndexStorageOptions,
        hooks: StoreHooks,
    ) -> EngineResult<Self> {
        Self::open_with_mode(options, false, None, StoreMode::Incremental, hooks)
    }

    pub(crate) const fn is_bulk_ingestion(&self) -> bool {
        self.bulk_ingestion
    }

    /// Graph storage is not enabled in this release, so this exists only for the
    /// graph tests that assert the schema and write paths stay intact.
    #[cfg(test)]
    pub(super) fn open_with_graph(
        options: WorkspaceIndexStorageOptions,
        graph_enabled: bool,
        maintenance_config: Option<MaintenanceConfig>,
    ) -> EngineResult<Self> {
        Self::open_with_mode(
            options,
            graph_enabled,
            maintenance_config,
            StoreMode::Incremental,
            StoreHooks::production(),
        )
    }

    fn open_with_mode(
        options: WorkspaceIndexStorageOptions,
        graph_enabled: bool,
        maintenance_config: Option<MaintenanceConfig>,
        mode: StoreMode,
        hooks: StoreHooks,
    ) -> EngineResult<Self> {
        let bulk_ingestion = mode == StoreMode::BulkIngestion;
        #[cfg(not(feature = "graph"))]
        let _ = graph_enabled;
        if let WorkspaceIndexStorageOptions::ReadWrite { embeddings, .. } = &options {
            validate_models(embeddings)?;
        }
        initialize()?;
        let home = options.storage_path();
        if !home.is_absolute() {
            return Err(EngineError::invalid_argument(
                "storage path must be absolute",
            ));
        }
        let read_only = options.is_read_only();
        let outer = home
            .file_name()
            .and_then(|_| home.parent())
            .map(Path::to_path_buf);
        if read_only {
            directory_exists(home)?;
        } else {
            ensure_directory(home)?;
        }
        let path = fs::canonicalize(home)
            .map_err(|error| io_error("locate index directory", home, &error))?;
        if bulk_ingestion {
            let mut entries = fs::read_dir(&path)
                .map_err(|error| io_error("inspect fresh staging directory", &path, &error))?;
            if entries
                .next()
                .transpose()
                .map_err(|error| io_error("inspect fresh staging entry", &path, &error))?
                .is_some()
            {
                return Err(EngineError::invalid_argument(
                    "fresh staging requires an empty unpublished generation directory",
                ));
            }
        }
        let mut registry = registry()?;
        if let Some(shared) = registry.get(&path).and_then(Weak::upgrade) {
            // The already-open store's hooks win; `hooks` applies only when
            // this call creates the shared store.
            if read_only && shared.read_only {
                return Ok(Self {
                    shared: Mutex::new(Some(shared)),
                    read_only,
                    bulk_ingestion,
                });
            }
            return Err(EngineError::resource_busy(
                "workspace storage is already open",
            ));
        }
        let (mut lock, mut schema) = prepare_storage(&path, options.clone())?;
        if bulk_ingestion {
            // The workspace schema must be persisted before the marker: an
            // empty generation with no schema is otherwise indistinguishable
            // from an interrupted/foreign store during prepare_storage().
            let marker = path.join(FRESH_STAGING_MARKER);
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&marker)
                .map_err(|error| io_error("create fresh staging marker", &marker, &error))?;
            file.write_all(b"fresh-staging-v1\n")
                .and_then(|()| file.sync_all())
                .map_err(|error| io_error("persist fresh staging marker", &marker, &error))?;
            sync_directory(&path)?;
        }
        let optimize_marker = path.join("optimize.pending");
        let needs_optimize = file_exists(&optimize_marker)?;
        let segment_max_docs = maintenance_config.as_ref().map_or_else(
            || MaintenanceConfig::default_for_new_index().segment_max_docs(),
            MaintenanceConfig::segment_max_docs,
        );
        let staging_root = bulk_ingestion.then_some(path.as_path());
        let tables = open_tables(
            &path,
            &schema,
            read_only,
            segment_max_docs,
            !bulk_ingestion,
            staging_root,
            &hooks,
        );
        let (files, directories, entities, fragments) = match tables {
            Err(error) if read_only && error.code() == WAL_RECOVERY_REQUIRED => {
                // open_tables drops every partial native reader before recovery.
                (lock, schema) = recover_wal(&path, options, lock)?;
                open_tables(&path, &schema, true, segment_max_docs, true, None, &hooks)?
            }
            result => result?,
        };
        // Ordinary readers do not depend on the graph's availability.
        #[cfg(feature = "graph")]
        let graph = if read_only || !graph_enabled {
            None
        } else {
            let graph_path = path.join("graph").join("graph.sqlite");
            // Current extractors produce no graph, so pre-graph indexes can
            // initialize an empty database without rebuilding canonical data.
            let graph =
                SqliteGraphStorage::open(&graph_path, OpenMode::ReadWrite).map_err(graph_error)?;
            sync_directory(&path.join("graph"))?;
            Some(graph)
        };
        if !read_only {
            directories.load()?;
        }
        if !read_only {
            // Repeat the same range after failures that leave directories in place.
            sync_directory(&path)?;
            if let Some(outer) = outer {
                sync_directory(&outer)?;
            }
        }
        let shared = Arc::new(SharedStore {
            path: path.clone(),
            maintenance: RwLock::new(()),
            state: RwLock::new(StoreState {
                files,
                directories,
                entities,
                fragments,
                #[cfg(feature = "graph")]
                graph,
                maintenance: MaintenanceState {
                    marker: optimize_marker,
                    needs_optimize,
                    forced: false,
                    dirty: if needs_optimize { DIRTY_ALL } else { 0 },
                    running: false,
                },
                maintenance_config,
                write_generation: 0,
                writes: 0,
                closed: false,
            }),
            schema,
            read_only,
            hooks,
            _lock: lock,
        });
        registry.insert(path, Arc::downgrade(&shared));
        Ok(Self {
            shared: Mutex::new(Some(shared)),
            read_only,
            bulk_ingestion,
        })
    }

    pub(crate) fn delete(storage_path: &Path) -> EngineResult<()> {
        if !directory_exists(storage_path)? {
            return Ok(());
        }
        let home = fs::canonicalize(storage_path)
            .map_err(|error| io_error("locate storage", storage_path, &error))?;
        let path = home.clone();
        let mut registry = registry()?;
        if registry.get(&path).and_then(Weak::upgrade).is_some() {
            return Err(EngineError::resource_busy(
                "cannot delete open workspace storage",
            ));
        }
        // The caller's workspace write lock prevents new opens while this inner lock is closed.
        drop(acquire_storage_lock(&home, false)?);
        fs::remove_dir_all(&path)
            .map_err(|error| io_error("delete workspace storage", &path, &error))?;
        if let Some(parent) = home.parent() {
            sync_directory(parent)?;
        }
        registry.remove(&path);
        Ok(())
    }

    pub(super) fn shared(&self) -> EngineResult<Arc<SharedStore>> {
        self.shared
            .lock()
            .map_err(|_| EngineError::internal("storage lease lock was poisoned"))?
            .as_ref()
            .cloned()
            .ok_or_else(|| EngineError::resource_closed("workspace storage is closed"))
    }

    pub(super) fn read<T>(
        &self,
        operation: impl FnOnce(&StoreState) -> EngineResult<T>,
    ) -> EngineResult<T> {
        let shared = self.shared()?;
        let lock_started = Instant::now();
        let state = lock_state_read(&shared)?;
        shared
            .hooks
            .state_lock_wait
            .record(u64::try_from(lock_started.elapsed().as_nanos()).unwrap_or(u64::MAX));
        assert_usable(&state)?;
        operation(&state)
    }

    pub(super) fn write<T>(
        &self,
        operation: impl FnOnce(&mut StoreState) -> EngineResult<T>,
    ) -> EngineResult<T> {
        self.write_with(true, operation)
    }

    /// Like [`Self::write`], for an operation that only extends an allocation
    /// sequence and never touches the index data.
    ///
    /// Such an operation cannot make existing rows stale, so it does not drop the
    /// storage trust record: an interrupted reservation leaks IDs, which nothing
    /// references, and the next session still probes recovery on its own terms.
    pub(super) fn write_allocation<T>(
        &self,
        operation: impl FnOnce(&mut StoreState) -> EngineResult<T>,
    ) -> EngineResult<T> {
        self.write_with(false, operation)
    }

    fn write_with<T>(
        &self,
        invalidate_trust: bool,
        operation: impl FnOnce(&mut StoreState) -> EngineResult<T>,
    ) -> EngineResult<T> {
        if self.read_only {
            return Err(EngineError::permission_denied(
                "cannot write read-only workspace storage",
            ));
        }
        let shared = self.shared()?;
        let lock_started = Instant::now();
        let mut state = lock_state_write(&shared)?;
        shared
            .hooks
            .state_lock_wait
            .record(u64::try_from(lock_started.elapsed().as_nanos()).unwrap_or(u64::MAX));
        assert_usable(&state)?;
        if invalidate_trust && state.writes == 0 {
            // Invalidate before entering the operation: a native write can
            // partially mutate storage and then return an error or crash. If we
            // waited for a successful return, the old trust record could
            // survive that partial mutation and suppress the recovery probe.
            let record = shared.path.join(crate::storage::health::FILE_NAME);
            crate::storage::health::remove(&shared.path)
                .map_err(|error| io_error("invalidate storage trust record", &record, &error))?;
        }
        operation(&mut state)
    }

    /// Whether the entity and fragment collections were opened in this session.
    #[cfg(test)]
    pub(crate) fn opened_collections_for_test(&self) -> (bool, bool) {
        self.read(|state| Ok((state.entities.is_open(), state.fragments.is_open())))
            .expect("storage state")
    }

    #[cfg(test)]
    pub(crate) fn wrote_anything_for_test(&self) -> bool {
        self.read(|state| Ok(state.writes > 0))
            .expect("storage state")
    }

    #[cfg(test)]
    pub(crate) fn take_state_lock_wait_telemetry_for_test(&self) -> (u64, u64, u64) {
        self.shared()
            .expect("storage state")
            .hooks
            .state_lock_wait
            .take()
    }

    /// Clone the scalar collection handles for handle-lifetime and native
    /// concurrency regression tests.
    #[cfg(test)]
    pub(crate) fn scalar_handles_for_test(
        &self,
    ) -> EngineResult<(Arc<Collection>, Arc<Collection>, Arc<Collection>)> {
        let shared = self.shared()?;
        let state = lock_state_read(&shared)?;
        Ok((
            state.directories.handle(),
            state.entities.handle(),
            state.files.handle(),
        ))
    }

    /// Forces the native fragment collections (FTS and vector indexes) to
    /// open so their checksums are validated. Diagnostics only; no mutation.
    pub(crate) fn verify_storage(&self) -> EngineResult<()> {
        let shared = self.shared()?;
        let state = lock_state_read(&shared)?;
        // Tables are opened eagerly, but opening a collection reads only native
        // metadata. Read one row set per table so a damaged table surfaces here
        // instead of on first use; entity payloads are only checked when fetched.
        state.files.list()?;
        state.directories.load()?;
        state.fragments.verify_storage()
    }

    pub(crate) fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Test probe: acquire and release the state lock without touching the
    /// maintenance gate or any native iterator.
    #[cfg(test)]
    pub(crate) fn probe_state_lock(&self) -> EngineResult<()> {
        self.read(|_| Ok(()))
    }

    pub(crate) fn close(&self) -> EngineResult<()> {
        if self.read_only {
            let mut lease = self
                .shared
                .lock()
                .map_err(|_| EngineError::internal("storage lease lock was poisoned"))?;
            let _ = lease.take();
            return Ok(());
        }
        // Do not hold the lease lock while waiting: finalize_writes needs the
        // same lock to reacquire the state mutex and clear `optimizing`.
        {
            let shared = {
                let lease = self
                    .shared
                    .lock()
                    .map_err(|_| EngineError::internal("storage lease lock was poisoned"))?;
                lease.as_ref().cloned()
            };
            let Some(shared) = shared else {
                return Ok(());
            };
            let mut state = lock_state_read(&shared)?;
            // Native fragment maintenance may be outside the state lock. Wait for it
            // before flushing or releasing the storage lease.
            while state.maintenance.running {
                drop(state);
                std::thread::yield_now();
                state = lock_state_read(&shared)?;
            }
        }
        // Serialize the final flush through the lease. A concurrent close may
        // have won the race; in that case it owns the flush.
        let mut lease = self
            .shared
            .lock()
            .map_err(|_| EngineError::internal("storage lease lock was poisoned"))?;
        let Some(shared) = lease.take() else {
            return Ok(());
        };
        let mut state = lock_state_write(&shared)?;
        // Reject a write that acquired its Arc before close but is still waiting
        // for this lock. A successful close commits every accepted write.
        state.closed = true;
        // A session that accepted no write and owes no maintenance has nothing
        // to flush; skipping it leaves the native collections byte-identical.
        // A session that closes with pending maintenance must leave the debt
        // durable so a reopened store finishes the indexes instead of leaving
        // an unindexed writing segment forever.
        if state.maintenance.dirty != 0 || state.maintenance.needs_optimize {
            write_record(&state.maintenance.marker, b"")?;
        }
        let flush_result = if state.writes == 0
            && state.maintenance.dirty == 0
            && !state.maintenance.needs_optimize
        {
            Ok(())
        } else {
            flush(&state)
        };
        #[cfg(feature = "graph")]
        let graph_close = state
            .graph
            .take()
            .map_or(Ok(()), |graph| graph.close().map_err(graph_error));
        #[cfg(not(feature = "graph"))]
        let graph_close: EngineResult<()> = Ok(());
        let result = flush_result.and(graph_close);
        // Collections are already open, so this is the cheap half of the
        // probe (row reads plus the native handles the session just used).
        // Only a session that could have changed storage re-records trust.
        // The record must be written after native collections are dropped:
        // their destructors finalize files and can change the fingerprint.
        let health_path = shared.path.clone();
        let record_health = if result.is_ok()
            && !shared.read_only
            && (state.writes > 0 || state.maintenance.dirty != 0)
        {
            let verified = state
                .files
                .list()
                .and_then(|_| state.directories.load())
                .and_then(|_| state.fragments.verify_storage());
            match verified {
                Ok(()) => true,
                Err(error) => {
                    tracing::warn!(%error, "storage did not verify after writing; no trust record");
                    false
                }
            }
        } else {
            false
        };
        drop(state);
        drop(shared);
        if record_health {
            if let Err(error) = crate::storage::health::write(&health_path) {
                tracing::warn!(%error, "could not record verified storage state");
            }
        }
        result
    }
}
