//! Store validation helpers (extracted from store mod).

use super::*;

const SEARCH_RANK_BATCH_SIZE: usize = 32;

pub(super) fn validate_models(embeddings: &[EmbeddingModelInfo]) -> EngineResult<()> {
    if embeddings.is_empty() {
        return Err(EngineError::invalid_argument(
            "at least one embedding model is required",
        ));
    }
    let mut models = std::collections::HashSet::new();
    let mut collections = HashSet::new();
    for embedding in embeddings {
        if !(1..=20_000).contains(&embedding.dimension()) {
            return Err(EngineError::invalid_argument(
                "embedding dimension must be in 1..=20,000",
            ));
        }
        if !models.insert(embedding.model().reference()) {
            return Err(EngineError::invalid_argument(
                "embedding model references must be unique",
            ));
        }
        let collection = fragments::fragment_collection_name(embedding);
        if !collections.insert(collection.clone()) {
            return Err(EngineError::invalid_argument(format!(
                "embedding models share index collection {collection}; use different models"
            )));
        }
    }
    Ok(())
}

/// How a write session drives the native store.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StoreMode {
    /// Replace one file at a time through the incremental writer.
    Incremental,
    /// A fresh build, where rows stream through the micro-batch writer.
    BulkIngestion,
}

// Cross-table writes stay under the store's single writer lock.
pub(super) fn replace_file(
    state: &mut StoreState,
    file: &FileRecord,
    entities: &[Entity],
    entries: &[IndexedFragment],
    graph: &FileGraphResult,
) -> EngineResult<()> {
    #[cfg(feature = "graph")]
    if state.graph.is_none()
        && (!graph.nodes.is_empty() || !graph.edges.is_empty() || !graph.pending_refs.is_empty())
    {
        return Err(graph_disabled());
    }
    #[cfg(not(feature = "graph"))]
    if !graph.nodes.is_empty() || !graph.edges.is_empty() || !graph.pending_refs.is_empty() {
        return Err(graph_disabled());
    }
    state.write_generation = state.write_generation.wrapping_add(1);
    state.writes = state.writes.saturating_add(1);
    state.files.validate(file)?;
    state.entities.validate_ownership(entities, file.id())?;
    state.fragments.validate_ownership(entries, file.id())?;
    let existing = state.files.fetch(&[file.id()])?.remove(&file.id());
    let path_changed = existing
        .as_ref()
        .is_none_or(|old| old.relative_path() != file.relative_path());
    state.maintenance.needs_optimize = true;
    state.maintenance.dirty = DIRTY_FILES | DIRTY_ENTITIES | DIRTY_FRAGMENTS;
    if existing.is_none() || path_changed {
        state.maintenance.dirty |= DIRTY_DIRECTORIES;
    }
    let directories = state.directories.ensure(file.relative_path())?;
    // Encode all replacements before changing any previous rows. Stable IDs let
    // us retain unchanged canonical entities and model projections while
    // deleting only records no longer present in the new file snapshot.
    let mut fragment_docs = Fragments::prepare(file, entities, entries, &directories)?;
    // A new file cannot own prior rows; skip the two per-file ownership scans.
    let old_entity_ids = if existing.is_some() {
        state.entities.list_ids_for_file(file.id())?
    } else {
        Vec::new()
    };
    let old_entity_set: HashSet<_> = old_entity_ids.iter().cloned().collect();
    let new_entity_set: HashSet<_> = entities
        .iter()
        .map(|entity| entity.id().as_str().to_owned())
        .collect();
    let common_entity_ids = entities
        .iter()
        .filter(|entity| old_entity_set.contains(entity.id().as_str()))
        .map(|entity| entity.id().clone())
        .collect::<Vec<_>>();
    let old_entities = state.entities.fetch(&common_entity_ids)?;
    let unchanged_entities: HashSet<_> = entities
        .iter()
        .filter(|entity| old_entities.get(entity.id()) == Some(*entity))
        .map(|entity| entity.id().as_str().to_owned())
        .collect();
    let changed_entities = entities
        .iter()
        .filter(|entity| !unchanged_entities.contains(entity.id().as_str()))
        .cloned()
        .collect::<Vec<_>>();
    let entity_docs = Entities::prepare(&changed_entities)?;
    let stale_entity_ids = old_entity_ids
        .iter()
        .filter(|id| !new_entity_set.contains(*id))
        .cloned()
        .collect::<Vec<_>>();

    let old_fragment_ids = if existing.is_some() {
        state.fragments.list_ids_for_file(file.id())?
    } else {
        BTreeMap::new()
    };
    let current_fragment_ids: BTreeMap<String, HashSet<String>> =
        entries.iter().fold(BTreeMap::new(), |mut by_model, entry| {
            by_model
                .entry(entry.model.clone())
                .or_default()
                .insert(entry.fragment_id.as_str().to_owned());
            by_model
        });
    let reusable_ids = if path_changed {
        BTreeMap::new()
    } else {
        entries.iter().filter(|entry| entry.vector_reused).fold(
            BTreeMap::<String, HashSet<String>>::new(),
            |mut by_model, entry| {
                by_model
                    .entry(entry.model.clone())
                    .or_default()
                    .insert(entry.fragment_id.as_str().to_owned());
                by_model
            },
        )
    };
    state
        .fragments
        .retain_unchanged(&mut fragment_docs, &reusable_ids)?;
    let stale_fragment_ids: BTreeMap<String, Vec<String>> = old_fragment_ids
        .into_iter()
        .map(|(model, old_ids)| {
            let new_ids = current_fragment_ids.get(&model);
            let stale = old_ids
                .into_iter()
                .filter(|id| !new_ids.is_some_and(|ids| ids.contains(id)))
                .collect();
            (model, stale)
        })
        .collect();
    let _old_ids = old_entity_ids;
    let mut unfinished = file.clone();
    unfinished.set_index_status(FileIndexStatus::NotIndexed)?;
    state.files.put(&unfinished, &directories)?;
    // zvec writes are durable on success: record retry intent before advancing SQLite.
    #[cfg(feature = "graph")]
    if let Some(storage) = state.graph.as_mut() {
        storage
            .write_file_graph(file.id().get(), graph, &_old_ids)
            .map_err(graph_error)?;
    }
    state.entities.delete_ids(&stale_entity_ids)?;
    state.entities.write(entity_docs)?;
    state.fragments.write(fragment_docs)?;
    state.fragments.delete_ids(&stale_fragment_ids)?;
    // Indexed is the publication marker: all content must already be durable.
    state.files.put(file, &directories)
}

pub(super) fn invalidation_entity_ids(
    state: &StoreState,
    file_id: FileId,
) -> EngineResult<Vec<String>> {
    #[cfg(feature = "graph")]
    {
        let Some(graph) = state.graph.as_ref() else {
            return Ok(Vec::new());
        };
        // An empty graph has no incoming relationships to invalidate. Avoid a
        // canonical entity scan on every file while extractors produce no graph.
        if graph.is_empty().map_err(graph_error)? {
            return Ok(Vec::new());
        }
        state.entities.list_ids_for_file(file_id)
    }
    #[cfg(not(feature = "graph"))]
    {
        let _ = (state, file_id);
        Ok(Vec::new())
    }
}

pub(super) fn graph_disabled() -> EngineError {
    EngineError::unsupported("graph indexing is disabled")
}

#[cfg(feature = "graph")]
pub(super) fn graph_error(error: graph::Error) -> EngineError {
    match error {
        graph::Error::InvalidInput(message) => EngineError::invalid_argument(message),
        error => EngineError::storage_failure(format!("workspace graph operation failed: {error}")),
    }
}

pub(super) fn load_search_rank_data(
    state: &StoreState,
    hits: &[StorageSearchHit],
) -> EngineResult<StoredSearchRankData> {
    let mut seen_entities = HashSet::new();
    let mut entity_ids = Vec::new();
    for hit in hits {
        if seen_entities.insert(&hit.entity_id) {
            entity_ids.push(hit.entity_id.clone());
        }
    }
    let mut seen_files = HashSet::new();
    let mut file_ids = Vec::new();
    for hit in hits {
        if seen_files.insert(hit.file_id) {
            file_ids.push(hit.file_id);
        }
    }
    let mut pending = Vec::with_capacity(entity_ids.len());
    let mut rank_payload_bytes = 0_u64;
    for batch in entity_ids.chunks(SEARCH_RANK_BATCH_SIZE) {
        for (entity_id, row) in state.entities.fetch_rank_rows(batch)? {
            rank_payload_bytes = rank_payload_bytes.saturating_add(row.payload_bytes);
            pending.push((
                entity_id,
                row.file_id,
                row.source_range,
                row.metadata,
                row.fragment_ids,
            ));
        }
    }
    // Keep legacy error ordering and missing-file behavior: all entity batches
    // decode first, and fragments from owners with no canonical file are ignored.
    let files = state
        .files
        .fetch(&file_ids)?
        .into_iter()
        .map(|(id, file)| (id, Arc::new(file)))
        .collect::<HashMap<_, _>>();
    let mut entities = HashMap::with_capacity(pending.len());
    let mut fragment_owners = HashMap::new();
    for (entity_id, file_id, source_range, metadata, fragment_ids) in pending {
        let Some(file) = files.get(&file_id) else {
            continue;
        };
        for fragment_id in fragment_ids {
            if fragment_owners
                .insert(fragment_id, entity_id.clone())
                .is_some()
            {
                return Err(corrupt("duplicate canonical fragment identity"));
            }
        }
        entities.insert(
            entity_id,
            StoredSearchRankEntity {
                file: Arc::clone(file),
                source_range,
                metadata,
            },
        );
    }
    for hit in hits {
        if let Some(owner) = entities.get(&hit.entity_id)
            && owner.file.id() != hit.file_id
        {
            return Err(corrupt("search identities differ from their stored entity"));
        }
    }
    Ok(StoredSearchRankData {
        entities,
        fragment_owners,
        rank_payload_bytes,
    })
}

pub(super) fn load_search_hits(
    state: &StoreState,
    hits: &[StorageSearchHit],
) -> EngineResult<StoredSearchData> {
    // Dedup by borrowed identity first so a repeated hit entity costs no
    // `EntityId` clone; only first sightings are owned for the fetch.
    let mut seen_entities = HashSet::new();
    let mut entity_ids = Vec::new();
    for hit in hits {
        if seen_entities.insert(&hit.entity_id) {
            entity_ids.push(hit.entity_id.clone());
        }
    }
    let mut seen_files = HashSet::new();
    let mut file_ids = Vec::new();
    for hit in hits {
        if seen_files.insert(hit.file_id) {
            file_ids.push(hit.file_id);
        }
    }
    let stored_entities = state.entities.fetch(&entity_ids)?;
    // One shared `Arc<FileRecord>` per distinct file (F11), instead of a
    // full clone for every entity that references the file.
    let files = state
        .files
        .fetch(&file_ids)?
        .into_iter()
        .map(|(id, file)| (id, Arc::new(file)))
        .collect::<HashMap<_, _>>();
    let mut entities = HashMap::new();
    let mut fragment_index = HashMap::new();
    for entity in stored_entities.into_values() {
        // A replacement or deletion can stop between collection writes.
        let Some(file) = files.get(&entity.file_id()) else {
            continue;
        };
        let entity_id = entity.id().clone();
        for (index, fragment) in entity.fragments().iter().enumerate() {
            if fragment_index
                .insert(fragment.id.as_str().to_owned(), (entity_id.clone(), index))
                .is_some()
            {
                return Err(corrupt("duplicate canonical fragment identity"));
            }
        }
        entities.insert(
            entity_id,
            StoredEntity {
                entity,
                file: Arc::clone(file),
            },
        );
    }
    for hit in hits {
        if let Some(owner) = entities.get(&hit.entity_id)
            && owner.file.id() != hit.file_id
        {
            return Err(corrupt("search identities differ from their stored entity"));
        }
    }
    Ok(StoredSearchData {
        entities,
        fragment_index,
    })
}

pub(super) fn flush(state: &StoreState) -> EngineResult<()> {
    state.directories.flush()?;
    state.entities.flush()?;
    state.fragments.flush()?;
    state.files.flush()
}

pub(super) fn assert_usable(state: &StoreState) -> EngineResult<()> {
    if state.closed {
        return Err(EngineError::resource_closed("workspace storage is closed"));
    }
    Ok(())
}

pub(super) fn validate_batch(
    file: &FileRecord,
    entities: &[Entity],
    entries: &[IndexedFragment],
    schema: &[EmbeddingModelInfo],
) -> EngineResult<()> {
    let mut entity_ids = HashSet::new();
    let mut fragment_ids = HashSet::new();
    for entity in entities {
        if entity.file_id() != file.id() {
            return Err(EngineError::invalid_argument(
                "entity belongs to a different file",
            ));
        }
        if !entity_ids.insert(entity.id()) {
            return Err(EngineError::invalid_argument("duplicate entity id"));
        }
        for fragment in entity.fragments() {
            if !fragment_ids.insert(&fragment.id) {
                return Err(EngineError::invalid_argument("duplicate fragment id"));
            }
        }
    }
    fragments::validate_projections(entities, entries)?;
    for entry in entries {
        validate_vector(&entry.vector, model_schema(schema, &entry.model)?)?;
    }
    Ok(())
}

pub(super) fn model_schema<'a>(
    schemas: &'a [EmbeddingModelInfo],
    model: &str,
) -> EngineResult<&'a EmbeddingModelInfo> {
    schemas
        .iter()
        .find(|schema| schema.model().reference() == model)
        .ok_or_else(|| EngineError::invalid_argument(format!("unknown embedding model {model:?}")))
}

pub(super) fn validate_vector(vector: &[f32], schema: &EmbeddingModelInfo) -> EngineResult<()> {
    if vector.len() != schema.dimension() || vector.iter().any(|value| !value.is_finite()) {
        return Err(EngineError::invalid_argument(format!(
            "expected a finite {}-dimensional vector, got {} values",
            schema.dimension(),
            vector.len()
        )));
    }
    Ok(())
}

pub(super) fn collection_names(schema: &[EmbeddingModelInfo]) -> impl Iterator<Item = String> + '_ {
    [
        "files".to_owned(),
        "directories".to_owned(),
        "entities".to_owned(),
    ]
    .into_iter()
    .chain(schema.iter().map(fragments::fragment_collection_name))
}

pub(crate) fn load_schema(
    path: &Path,
    options: WorkspaceIndexStorageOptions,
) -> EngineResult<Vec<EmbeddingModelInfo>> {
    let descriptor = path.join("schema.json");
    if file_exists(&descriptor)? {
        let schema = read_json::<SchemaRecord>(&descriptor)
            .map_err(|error| {
                EngineError::storage_failure(format!(
                    "unsupported or invalid storage schema: {error}; rebuild the index"
                ))
            })?
            .embeddings()?;
        if let WorkspaceIndexStorageOptions::ReadWrite { embeddings, .. } = &options {
            if schema.len() != embeddings.len() {
                return Err(EngineError::invalid_argument(
                    "embedding model set changed; rebuild the index",
                ));
            }
            for stored in &schema {
                let current =
                    model_schema(embeddings, &stored.model().reference()).map_err(|_| {
                        EngineError::invalid_argument(
                            "embedding model set changed; rebuild the index",
                        )
                    })?;
                stored.ensure_index_compatible(current).map_err(|error| {
                    error.with_help("Rebuild the index with `zg --index --rebuild`.")
                })?;
            }
        }
        for collection in collection_names(&schema) {
            let collection_path = path.join(&collection);
            if !directory_exists(&collection_path)? {
                return Err(EngineError::storage_failure(format!(
                    "index collection {collection} is missing; rebuild the index"
                )));
            }
        }
        return Ok(schema);
    }
    if fs::read_dir(path)
        .map_err(|error| io_error("inspect storage directory", path, &error))?
        .find(|entry| {
            entry
                .as_ref()
                .map_or(true, |entry| entry.file_name() != "storage.lock")
        })
        .transpose()
        .map_err(|error| io_error("inspect storage entry", path, &error))?
        .is_some()
    {
        return Err(EngineError::storage_failure(
            "existing workspace storage is missing its schema; rebuild the index",
        ));
    }
    let WorkspaceIndexStorageOptions::ReadWrite { embeddings, .. } = options else {
        return Err(EngineError::not_found(
            "workspace storage schema does not exist",
        ));
    };
    validate_models(&embeddings)?;
    write_record(
        &descriptor,
        &serde_json::to_vec(&SchemaRecord::new(&embeddings)).map_err(|error| json_error(&error))?,
    )?;
    Ok(embeddings)
}

pub(super) fn registry() -> EngineResult<MutexGuard<'static, HashMap<PathBuf, Weak<SharedStore>>>> {
    let mut stores = STORES
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| EngineError::internal("storage registry lock was poisoned"))?;
    stores.retain(|_, store| store.strong_count() != 0);
    Ok(stores)
}

pub(super) fn lock_state_read(
    shared: &SharedStore,
) -> EngineResult<RwLockReadGuard<'_, StoreState>> {
    shared
        .state
        .read()
        .map_err(|_| EngineError::internal("workspace storage lock was poisoned"))
}

pub(super) fn lock_state_write(
    shared: &SharedStore,
) -> EngineResult<RwLockWriteGuard<'_, StoreState>> {
    shared
        .state
        .write()
        .map_err(|_| EngineError::internal("workspace storage lock was poisoned"))
}

pub(super) fn prepare_storage(
    path: &Path,
    options: WorkspaceIndexStorageOptions,
) -> EngineResult<(File, Vec<EmbeddingModelInfo>)> {
    let lock = acquire_storage_lock(path, options.is_read_only())?;
    Ok((lock, load_schema(path, options)?))
}

pub(super) fn acquire_storage_lock(home: &Path, shared: bool) -> EngineResult<File> {
    let path = home.join("storage.lock");
    reject_symlink(&path)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|error| io_error("open storage lock", &path, &error))?;
    let result = if shared {
        file.try_lock_shared()
    } else {
        file.try_lock()
    };
    result.map_err(|error| storage_lock_error(home, error))?;
    Ok(file)
}

pub(super) fn storage_lock_error(home: &Path, error: std::fs::TryLockError) -> EngineError {
    match error {
        std::fs::TryLockError::WouldBlock => EngineError::resource_busy(format!(
            "workspace storage is locked by another reader or writer: {}",
            home.display()
        )),
        std::fs::TryLockError::Error(error) => io_error("lock workspace storage", home, &error),
    }
}

pub(super) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> EngineResult<T> {
    let bytes = fs::read(path).map_err(|error| io_error("read storage record", path, &error))?;
    serde_json::from_slice(&bytes).map_err(|error| {
        EngineError::storage_failure(format!(
            "invalid storage record {}: {error}",
            path.display()
        ))
    })
}

pub(super) fn io_error(action: &str, path: &Path, error: &std::io::Error) -> EngineError {
    EngineError::from_io(
        format!("cannot {action} {}: {error}", path.display()),
        error,
    )
}

pub(super) fn json_error(error: &serde_json::Error) -> EngineError {
    EngineError::storage_failure(format!("cannot encode storage record: {error}"))
}

pub(super) fn now_epoch_ms() -> EngineResult<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|value| u64::try_from(value.as_millis()).ok())
        .ok_or_else(|| EngineError::internal("system clock cannot represent the index timestamp"))
}
