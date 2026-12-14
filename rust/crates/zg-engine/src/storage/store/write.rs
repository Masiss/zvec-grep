//! IndexStore write entry points: replace, bulk ingest, and per-file updates.

use super::*;

impl IndexStore {
    #[cfg(test)]
    pub(crate) fn replace_file(
        &self,
        file: &FileRecord,
        entities: &[Entity],
        entries: &[IndexedFragment],
    ) -> EngineResult<()> {
        self.replace_file_with_graph(file, entities, entries, &FileGraphResult::default())
    }

    pub(crate) fn load_reusable_vectors_for_file(
        &self,
        file_id: FileId,
        model: &str,
    ) -> EngineResult<HashMap<String, crate::storage::types::ReusableVector>> {
        self.read(|state| {
            let file = state.files.fetch(&[file_id])?.remove(&file_id);
            if !file
                .is_some_and(|file| matches!(file.index_status(), FileIndexStatus::Indexed { .. }))
            {
                return Ok(HashMap::new());
            }
            state.fragments.load_vectors_for_file(model, file_id.get())
        })
    }

    /// Replace canonical content and relationships under the same store lock.
    pub(crate) fn replace_file_with_graph(
        &self,
        file: &FileRecord,
        entities: &[Entity],
        entries: &[IndexedFragment],
        graph: &FileGraphResult,
    ) -> EngineResult<()> {
        let shared = self.shared()?;
        validate_batch(file, entities, entries, &shared.schema)?;
        #[cfg(feature = "graph")]
        SqliteGraphStorage::validate_snapshot(file.id().get(), graph).map_err(graph_error)?;
        let ids: HashSet<_> = entities.iter().map(|entity| entity.id().as_str()).collect();
        if graph
            .nodes
            .iter()
            .any(|node| !ids.contains(node.id.as_str()))
        {
            return Err(EngineError::invalid_argument(
                "graph entity is absent from canonical file entities",
            ));
        }
        let mut file = file.clone();
        file.set_index_status(FileIndexStatus::Indexed {
            indexed_epoch_ms: now_epoch_ms()?,
            entity_count: u64::try_from(entities.len())
                .map_err(|_| EngineError::invalid_argument("entity count exceeds u64"))?,
        })?;
        self.write(|state| replace_file(state, &file, entities, entries, graph))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "batch validation, projection preparation, and ordered writes share one store lock"
    )]
    pub(crate) fn bulk_ingest_files(
        &self,
        files: &[BulkIngestFile<'_>],
    ) -> EngineResult<Vec<Result<(), EngineError>>> {
        if !self.bulk_ingestion {
            return Err(EngineError::invalid_argument(
                "bulk ingestion requires a fresh staged index",
            ));
        }
        if self.read_only {
            return Err(EngineError::invalid_argument(
                "cannot bulk-ingest into read-only index storage",
            ));
        }
        let shared = self.shared()?;
        let schema = shared.schema.clone();

        // Phase 1 (state lock, short): validate the batch against current
        // state and resolve directories. Directory creation persists its own
        // rows under the lock, exactly as before.
        struct PreparedBulk {
            directories: Vec<DirectoryId>,
            completed_file: FileRecord,
            #[cfg_attr(not(feature = "graph"), allow(dead_code))]
            graph: FileGraphResult,
        }
        let (results, prepared): (Vec<Option<Result<(), EngineError>>>, Vec<(usize, PreparedBulk)>) =
            self.write(|state| {
                let mut results: Vec<Option<Result<(), EngineError>>> =
                    (0..files.len()).map(|_| None).collect();
                let mut file_ids = HashSet::new();
                let mut entity_ids = HashSet::new();
                let mut fragment_ids = HashSet::new();
                let mut valid: Vec<(usize, &BulkIngestFile<'_>)> = Vec::new();

                for (position, input) in files.iter().enumerate() {
                    let validation = (|| {
                        state.files.validate(input.file)?;
                        #[cfg(feature = "graph")]
                        if state.graph.is_none()
                            && (!input.graph.nodes.is_empty()
                                || !input.graph.edges.is_empty()
                                || !input.graph.pending_refs.is_empty())
                        {
                            return Err(graph_disabled());
                        }
                        #[cfg(not(feature = "graph"))]
                        if !input.graph.nodes.is_empty()
                            || !input.graph.edges.is_empty()
                            || !input.graph.pending_refs.is_empty()
                        {
                            return Err(graph_disabled());
                        }
                        validate_batch(input.file, input.entities, input.entries, &schema)?;
                        #[cfg(feature = "graph")]
                        SqliteGraphStorage::validate_snapshot(input.file.id().get(), input.graph)
                            .map_err(graph_error)?;

                        if !file_ids.insert(input.file.id()) {
                            return Err(EngineError::invalid_argument(
                                "duplicate file in fresh-build ingestion batch",
                            ));
                        }
                        let current_entities: HashSet<_> = input
                            .entities
                            .iter()
                            .map(|entity| entity.id().as_str())
                            .collect();
                        let current_fragments: HashSet<_> = input
                            .entries
                            .iter()
                            .map(|entry| entry.fragment_id.as_str())
                            .collect();
                        if current_entities.len() != input.entities.len()
                            || current_fragments.len() != input.entries.len()
                            || current_entities.iter().any(|id| entity_ids.contains(*id))
                            || current_fragments
                                .iter()
                                .any(|id| fragment_ids.contains(*id))
                        {
                            return Err(EngineError::invalid_argument(
                                "duplicate entity or fragment identity across fresh-build files",
                            ));
                        }
                        entity_ids.extend(current_entities);
                        fragment_ids.extend(current_fragments);
                        Ok(())
                    })();
                    match validation {
                        Ok(()) => valid.push((position, input)),
                        Err(error) if error.code() == EngineError::INVALID_ARGUMENT => {
                            results[position] = Some(Err(error));
                        }
                        Err(error) => return Err(error),
                    }
                }

                if valid.is_empty() {
                    return Ok((results, Vec::new()));
                }

                state.maintenance.needs_optimize = true;
                state.maintenance.dirty |= DIRTY_DIRECTORIES;
                let mut prepared = Vec::with_capacity(valid.len());
                for (position, input) in valid {
                    let directories = state.directories.ensure(input.file.relative_path())?;
                    let mut completed_file = input.file.clone();
                    if matches!(completed_file.index_status(), FileIndexStatus::NotIndexed) {
                        completed_file.set_index_status(FileIndexStatus::Indexed {
                            indexed_epoch_ms: now_epoch_ms()?,
                            entity_count: u64::try_from(input.entities.len()).map_err(|_| {
                                EngineError::invalid_argument("entity count exceeds u64")
                            })?,
                        })?;
                    }
                    prepared.push((
                        position,
                        PreparedBulk {
                            directories,
                            graph: input.graph.clone(),
                            completed_file,
                        },
                    ));
                }
                Ok((results, prepared))
            })?;

        if prepared.is_empty() {
            return Ok(results
                .into_iter()
                .map(|result| result.unwrap_or(Ok(())))
                .collect());
        }

        // Phase 2 (NO state lock): encode and write native rows through the
        // collection handles cloned out of phase 1's lock. The handles are
        // Arc-backed and their lazy open is OnceLock/atomic, so concurrent
        // readers are safe. Two commit slots may overlap their Rust encode
        // phases; the store lock guards only setup/validation and
        // publication, while same-collection native mutations serialize
        // inside the collection write lock.
        let profiling = resource_profile::enabled();
        let phase2_start_ns = profiling.then(resource_profile::monotonic_ns).flatten();
        let mut entity_encode = resource_profile::WriteTiming::new();
        let mut entity_write = resource_profile::WriteTiming::new();
        let mut fragment_owners = resource_profile::WriteTiming::new();
        let mut fragment_prepare = resource_profile::WriteTiming::new();
        let mut fragment_write = resource_profile::WriteTiming::new();
        let (entities_handle, fragment_handles) = self.write(|state| {
            assert_usable(state)?;
            Ok((
                state.entities.collection_handle()?,
                state.fragments.collection_handles()?,
            ))
        })?;
        // P1: coalesce rows across files into native write windows bounded
        // by row count and estimated encoded bytes. Files are usually far
        // smaller than one native batch, so writing per file paid a native
        // call (and its write-lock round trip) per file. Order is preserved
        // per collection, and any encode/write failure still aborts before
        // phase 3 publishes file rows, exactly as the per-file loop did.
        let mut entity_window: Vec<&Entity> = Vec::new();
        let mut entity_window_bytes = 0usize;
        let mut fragment_windows: std::collections::BTreeMap<String, Vec<zvec_rust::Doc>> =
            Default::default();
        let mut fragment_window_bytes: std::collections::BTreeMap<String, usize> =
            Default::default();
        for (position, prep) in &prepared {
            let input = &files[*position];
            for entity in input.entities {
                let bytes = estimated_entity_bytes(entity);
                if !entity_window.is_empty()
                    && (entity_window.len() >= BULK_INGEST_NATIVE_ROW_LIMIT
                        || entity_window_bytes.saturating_add(bytes)
                            > BULK_INGEST_NATIVE_BYTE_LIMIT)
                {
                    flush_entity_window(
                        &entities_handle,
                        profiling,
                        &mut entity_encode,
                        &mut entity_write,
                        &mut entity_window,
                    )?;
                    entity_window_bytes = 0;
                }
                entity_window.push(entity);
                entity_window_bytes = entity_window_bytes.saturating_add(bytes);
                if entity_window.len() >= BULK_INGEST_NATIVE_ROW_LIMIT {
                    flush_entity_window(
                        &entities_handle,
                        profiling,
                        &mut entity_encode,
                        &mut entity_write,
                        &mut entity_window,
                    )?;
                    entity_window_bytes = 0;
                }
            }
            let owners =
                fragment_owners.measure(profiling, || Fragments::encode_owners(&input.entities))?;
            let fragment_index = Fragments::fragment_index(&input.entities);
            for entries in input.entries.chunks(BULK_INGEST_NATIVE_ROW_LIMIT) {
                // Per-model byte estimates aligned with the order
                // `prepare_with_owners` emits documents per model.
                let mut estimates: std::collections::BTreeMap<&str, Vec<usize>> =
                    Default::default();
                for entry in entries {
                    let owner = owners.get(&entry.entity_id).ok_or_else(|| {
                        EngineError::invalid_argument(
                            "search projection references a missing entity",
                        )
                    })?.0;
                    let fragment = fragment_index.get(&entry.fragment_id).ok_or_else(|| {
                        EngineError::invalid_argument(
                            "search projection references a missing fragment",
                        )
                    })?;
                    estimates
                        .entry(entry.model.as_str())
                        .or_default()
                        .push(estimated_fragment_bytes(entry, owner, fragment)?);
                }
                let projections = fragment_prepare.measure(profiling, || {
                    Fragments::prepare_with_owners(
                        input.file,
                        entries,
                        &prep.directories,
                        &owners,
                        &fragment_index,
                    )
                })?;
                for (model, docs) in projections {
                    let collection = fragment_handles.get(&model).ok_or_else(|| {
                        EngineError::invalid_argument(format!(
                            "unknown embedding model {model:?}"
                        ))
                    })?;
                    let model_estimates = estimates
                        .get(model.as_str())
                        .expect("estimates aligned with projections");
                    let window = fragment_windows.entry(model.clone()).or_default();
                    let window_bytes = fragment_window_bytes.entry(model.clone()).or_default();
                    for (doc, estimate) in docs.into_iter().zip(model_estimates.iter().copied()) {
                        if !window.is_empty()
                            && (window.len() >= BULK_INGEST_NATIVE_ROW_LIMIT
                                || window_bytes.saturating_add(estimate)
                                    > BULK_INGEST_NATIVE_BYTE_LIMIT)
                        {
                            flush_fragment_window(
                                collection,
                                profiling,
                                &mut fragment_write,
                                window,
                            )?;
                            *window_bytes = 0;
                        }
                        window.push(doc);
                        *window_bytes = window_bytes.saturating_add(estimate);
                        if window.len() >= BULK_INGEST_NATIVE_ROW_LIMIT {
                            flush_fragment_window(
                                collection,
                                profiling,
                                &mut fragment_write,
                                window,
                            )?;
                            *window_bytes = 0;
                        }
                    }
                }
            }
        }
        flush_entity_window(
            &entities_handle,
            profiling,
            &mut entity_encode,
            &mut entity_write,
            &mut entity_window,
        )?;
        for (model, window) in &mut fragment_windows {
            let collection = fragment_handles.get(model).ok_or_else(|| {
                EngineError::invalid_argument(format!("unknown embedding model {model:?}"))
            })?;
            flush_fragment_window(collection, profiling, &mut fragment_write, window)?;
        }
        if profiling {
            let phase2_end_ns = resource_profile::monotonic_ns();
            resource_profile::checkpoint(
                "bulk_store_encode_write",
                json!({
                    "start_monotonic_ns": phase2_start_ns,
                    "end_monotonic_ns": phase2_end_ns,
                    "files": prepared.len(),
                    "entity_encode": entity_encode.details(),
                    "entity_write": entity_write.details(),
                    "fragment_owners": fragment_owners.details(),
                    "fragment_prepare": fragment_prepare.details(),
                    "fragment_write": fragment_write.details(),
                }),
            );
        }

        // Phase 3 (state lock, short): graph snapshots, file rows, counters.
        // File rows go last, as before, so a failure above never publishes a
        // file record for rows that were not written.
        self.write(|state| {
            assert_usable(state)?;
            #[cfg(feature = "graph")]
            {
                let mut graph = state.graph.as_mut();
                if graph.is_some() {
                    for (position, prep) in &prepared {
                        graph
                            .as_mut()
                            .expect("graph present checked above")
                            .write_file_graph(
                                files[*position].file.id().get(),
                                &prep.graph,
                                &[],
                            )
                            .map_err(graph_error)?;
                    }
                }
            }
            let file_rows = prepared
                .iter()
                .map(|(_, prep)| {
                    (
                        &prep.completed_file,
                        prep.directories.as_slice(),
                    )
                })
                .collect::<Vec<_>>();
            state.files.write_batch(&file_rows)?;
            state.write_generation = state
                .write_generation
                .wrapping_add(u64::try_from(prepared.len()).unwrap_or(u64::MAX));
            state.writes = state
                .writes
                .saturating_add(u64::try_from(prepared.len()).unwrap_or(u64::MAX));
            state.maintenance.needs_optimize = true;
            state.maintenance.dirty |= DIRTY_FILES | DIRTY_ENTITIES | DIRTY_FRAGMENTS | DIRTY_DIRECTORIES;
            Ok(())
        })?;

        let mut results = results;
        for (position, _) in &prepared {
            results[*position] = Some(Ok(()));
        }
        Ok(results
            .into_iter()
            .map(|result| result.unwrap_or(Ok(())))
            .collect())
    }

    pub(crate) fn mark_file_failed(&self, file: &FileRecord, error: &str) -> EngineResult<()> {
        if self.bulk_ingestion {
            let mut failed = file.clone();
            failed.set_index_status(FileIndexStatus::Failed {
                error: error.to_owned(),
            })?;
            let batch = [BulkIngestFile {
                file: &failed,
                entities: &[],
                entries: &[],
                graph: &FileGraphResult::default(),
            }];
            return self
                .bulk_ingest_files(&batch)?
                .into_iter()
                .next()
                .unwrap_or(Ok(()));
        }
        let mut file = file.clone();
        file.set_index_status(FileIndexStatus::Failed {
            error: error.to_owned(),
        })?;
        self.write(|state| replace_file(state, &file, &[], &[], &FileGraphResult::default()))
    }

    /// Persist why a path carries no indexable text, keeping its snapshot so a
    /// later pass sees it unchanged instead of re-reading and re-reporting it.
    pub(crate) fn mark_file_skipped(&self, file: &FileRecord, reason: &str) -> EngineResult<()> {
        if self.bulk_ingestion {
            let mut skipped = file.clone();
            skipped.set_index_status(FileIndexStatus::Skipped {
                reason: reason.to_owned(),
            })?;
            let batch = [BulkIngestFile {
                file: &skipped,
                entities: &[],
                entries: &[],
                graph: &FileGraphResult::default(),
            }];
            return self
                .bulk_ingest_files(&batch)?
                .into_iter()
                .next()
                .unwrap_or(Ok(()));
        }
        let mut file = file.clone();
        file.set_index_status(FileIndexStatus::Skipped {
            reason: reason.to_owned(),
        })?;
        self.write(|state| replace_file(state, &file, &[], &[], &FileGraphResult::default()))
    }

    pub(crate) fn update_file_snapshot(&self, file: &FileRecord) -> EngineResult<()> {
        self.write(|state| {
            let existing = state.files.fetch(&[file.id()])?.remove(&file.id());
            let valid = existing.as_ref().is_some_and(|existing| {
                existing.index_status().is_indexed()
                    && existing.index_status() == file.index_status()
                    && existing.relative_path() == file.relative_path()
                    && existing.snapshot().size_bytes == file.snapshot().size_bytes
                    && existing.snapshot().content_hash == file.snapshot().content_hash
            });
            if !valid {
                return Err(EngineError::invalid_argument(
                    "snapshot refresh requires the same indexed file, content hash and size",
                ));
            }
            let directories = state.directories.ensure(file.relative_path())?;
            state.write_generation = state.write_generation.wrapping_add(1);
            state.writes = state.writes.saturating_add(1);
            state.maintenance.dirty |= DIRTY_FILES;
            state.files.put(file, &directories)
        })
    }

    pub(crate) fn delete_file(&self, file_id: FileId) -> EngineResult<()> {
        self.write(|state| {
            state.write_generation = state.write_generation.wrapping_add(1);
            state.writes = state.writes.saturating_add(1);
            state.maintenance.needs_optimize = true;
            state.maintenance.dirty = DIRTY_FILES | DIRTY_ENTITIES | DIRTY_FRAGMENTS;
            let old_ids = invalidation_entity_ids(state, file_id)?;
            state.files.mark_deleting(file_id)?;
            #[cfg(feature = "graph")]
            if let Some(graph) = state.graph.as_mut() {
                graph
                    .delete_file_graph(file_id.get(), &old_ids)
                    .map_err(graph_error)?;
            }
            #[cfg(not(feature = "graph"))]
            let _ = &old_ids;
            state.fragments.delete_file(file_id)?;
            state.entities.delete_file(file_id)?;
            state.files.delete(file_id)
        })?;
        Ok(())
    }

}


fn flush_entity_window(
    handle: &zvec_rust::Collection,
    profiling: bool,
    encode: &mut resource_profile::WriteTiming,
    write: &mut resource_profile::WriteTiming,
    window: &mut Vec<&Entity>,
) -> EngineResult<()> {
    if window.is_empty() {
        return Ok(());
    }
    let taken: Vec<&Entity> = std::mem::take(window);
    let docs = encode.measure(profiling, || Entities::prepare_iter(taken.iter().copied()))?;
    write.measure(profiling, || {
        write_docs(handle, docs, "write entities and canonical fragments")
    })?;
    Ok(())
}

fn flush_fragment_window(
    collection: &zvec_rust::Collection,
    profiling: bool,
    write: &mut resource_profile::WriteTiming,
    window: &mut Vec<zvec_rust::Doc>,
) -> EngineResult<()> {
    if window.is_empty() {
        return Ok(());
    }
    let docs = std::mem::take(window);
    write.measure(profiling, || {
        write_docs(collection, docs, "write model fragments")
    })?;
    Ok(())
}
