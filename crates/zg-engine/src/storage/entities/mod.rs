//! Canonical entities, content, metadata, and fragment selectors.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use zvec_rust::{Collection, CollectionSchema, DataType, Doc};

use crate::{
    EngineError, EngineResult,
    domain::{CodeMetadata, Entity, EntityId, EntityMetadata, FileId},
};

use super::zvec::{
    WRITE_BATCH, collect_entity_ids, corrupt, delete_keys, doc_key, fetch_map, native,
    open_collection_with_staging, open_collection_with_wal, scalar, string_field_ref, u32_field,
    write_docs,
};
use crate::utils::directory_exists;

mod codec;

/// Minimal entity fields needed to rank candidates and later hydrate top-K hits.
#[derive(Debug)]
pub(in crate::storage) struct RankEntityRow {
    pub(in crate::storage) file_id: FileId,
    pub(in crate::storage) source_range: crate::domain::Range,
    pub(in crate::storage) metadata: Option<EntityMetadata>,
    pub(in crate::storage) fragment_ids: Vec<String>,
    pub(in crate::storage) payload_bytes: u64,
}

pub(super) struct Entities {
    path: PathBuf,
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
    staging_root: Option<PathBuf>,
    /// Opened on first use so a pass with no entity work never pays for the
    /// native collection (the E1/no-op audit measured ~8 ms here, and the same
    /// pattern removes the much larger vector-collection cost).
    collection: OnceLock<Arc<Collection>>,
}

impl Entities {
    #[cfg(test)]
    pub(super) fn collection(&self) -> &Collection {
        self.ensure_collection().expect("entities collection")
    }

    /// Clone a stable native handle for handle-lifetime regression tests.
    #[cfg(test)]
    pub(super) fn handle(&self) -> Arc<Collection> {
        self.ensure_collection().expect("entities collection");
        Arc::clone(self.collection.get().expect("entities collection"))
    }

    #[cfg(test)]
    pub(super) fn open(path: &Path, read_only: bool) -> EngineResult<Self> {
        Self::open_with_segment_cap(
            path,
            read_only,
            crate::domain::MaintenanceConfig::default_for_new_index().segment_max_docs(),
            true,
            None,
        )
    }

    pub(super) fn open_with_segment_cap(
        path: &Path,
        read_only: bool,
        segment_max_docs: u64,
        enable_wal: bool,
        staging_root: Option<&Path>,
    ) -> EngineResult<Self> {
        let entities = Self {
            path: path.to_path_buf(),
            read_only,
            segment_max_docs,
            enable_wal,
            staging_root: staging_root.map(Path::to_path_buf),
            collection: OnceLock::new(),
        };
        // New storage must publish a complete layout immediately; existing
        // collections are opened only when a pass actually needs them.
        let collection_path = entities.path.join("entities");
        if !directory_exists(&collection_path)? {
            if read_only {
                return Err(EngineError::not_found(format!(
                    "index collection does not exist: {}",
                    collection_path.display()
                )));
            }
            entities.ensure_collection()?;
        }
        Ok(entities)
    }

    pub(super) fn maintenance_plan(&self) -> EngineResult<(zg_zvec_fp16::MaintenancePlan, u64)> {
        let collection = self.ensure_collection()?;
        let plan = native(
            zg_zvec_fp16::maintenance_plan(collection),
            "read entities maintenance plan",
        )?;
        Ok((plan, super::zvec::segment_cap_docs(collection)?))
    }

    pub(super) fn build_indexes(&self) -> EngineResult<()> {
        let collection = self.ensure_collection()?;
        native(
            zg_zvec_fp16::build_indexes(collection),
            "build entities segment indexes",
        )
    }

    pub(super) fn seal(&self) -> EngineResult<()> {
        let collection = self.ensure_collection()?;
        native(zg_zvec_fp16::seal(collection), "seal entities")
    }

    pub(super) fn finish_staging(&self) -> EngineResult<()> {
        let collection = self.ensure_collection()?;
        native(collection.finish_staging(), "finish entities staging")
    }

    pub(super) fn optimize_segments(&self, ids: &[u64], target: u64) -> EngineResult<()> {
        let collection = self.ensure_collection()?;
        native(
            zg_zvec_fp16::optimize_segments(collection, ids, target),
            "compact entities",
        )
    }

    fn ensure_collection(&self) -> EngineResult<&Collection> {
        if let Some(collection) = self.collection.get() {
            return Ok(collection);
        }
        let path = self.path.join("entities");
        let opened = Arc::new(if let Some(staging_root) = &self.staging_root {
            open_collection_with_staging(&path, schema()?, self.segment_max_docs, staging_root)?
        } else {
            open_collection_with_wal(
                &path,
                schema()?,
                self.read_only,
                self.segment_max_docs,
                self.enable_wal,
            )?
        });
        let _ = self.collection.set(opened);
        Ok(self.collection.get().expect("initialized"))
    }

    #[cfg(test)]
    pub(super) fn is_open(&self) -> bool {
        self.collection.get().is_some()
    }

    /// Encode the full replacement before any existing records are removed.
    /// The storage write entry point validates ownership.
    pub(super) fn prepare(entities: &[Entity]) -> EngineResult<Vec<Doc>> {
        Self::prepare_iter(entities.iter())
    }

    /// Encode entities from any source iterator (bulk ingest coalesces
    /// entities across files into one write window without cloning them).
    pub(super) fn prepare_iter<'a>(
        entities: impl IntoIterator<Item = &'a Entity>,
    ) -> EngineResult<Vec<Doc>> {
        let names = EntityFieldNames::new()?;
        entities
            .into_iter()
            .map(|entity| encode_doc_with_names(entity, &names))
            .collect()
    }

    pub(super) fn write(&self, docs: Vec<Doc>) -> EngineResult<()> {
        write_docs(
            self.ensure_collection()?,
            docs,
            "write entities and canonical fragments",
        )
    }

    /// Clones the opened collection handle for a write that runs outside the
    /// store state lock (bulk ingest phase 2). The collection is `Arc` +
    /// `OnceLock`, so the handle is safe to use concurrently with readers.
    pub(super) fn collection_handle(&self) -> EngineResult<Arc<Collection>> {
        let _ = self.ensure_collection()?;
        Ok(Arc::clone(
            self.collection
                .get()
                .expect("initialized by ensure_collection"),
        ))
    }

    pub(super) fn fetch(&self, ids: &[EntityId]) -> EngineResult<HashMap<EntityId, Entity>> {
        let keys = ids
            .iter()
            .map(|id| id.as_str().to_owned())
            .collect::<Vec<_>>();
        fetch_map(self.ensure_collection()?, &keys)?
            .into_values()
            .map(|doc| decode_doc(&doc).map(|entity| (entity.id().clone(), entity)))
            .collect()
    }

    /// Fetch candidate-ranking fields and fragment ownership without retaining
    /// canonical content bytes. Content/fragment invariants are still validated.
    pub(in crate::storage) fn fetch_rank_rows(
        &self,
        ids: &[EntityId],
    ) -> EngineResult<HashMap<EntityId, RankEntityRow>> {
        let mut rows = HashMap::with_capacity(ids.len());
        for batch in ids.chunks(WRITE_BATCH) {
            let keys: Vec<_> = batch.iter().map(EntityId::as_str).collect();
            for doc in native(
                self.ensure_collection()?.fetch_with_options(
                    &keys,
                    Some(&["entity_id", "file_id", "payload", "metadata"]),
                    false,
                ),
                "fetch entity rank rows",
            )? {
                let metadata = decode_metadata(&doc)?;
                let payload = string_field_ref(&doc, "payload")?;
                let payload_bytes = u64::try_from(payload.len()).unwrap_or(u64::MAX);
                let row = codec::decode_rank_entity(payload)?;
                if doc_key(&doc)? != row.id.as_str()
                    || u32_field(&doc, "file_id")? != row.file_id.get()
                    || string_field_ref(&doc, "entity_id")? != row.id.as_str()
                {
                    return Err(corrupt("entity identity differs from its index fields"));
                }
                rows.insert(
                    row.id.clone(),
                    RankEntityRow {
                        file_id: row.file_id,
                        source_range: row.source_range,
                        metadata,
                        fragment_ids: row.fragment_ids,
                        payload_bytes,
                    },
                );
            }
        }
        Ok(rows)
    }

    /// Fetch endpoint identity and ownership without loading content or metadata.
    #[cfg_attr(not(feature = "graph"), allow(dead_code))]
    pub(super) fn fetch_file_ids(
        &self,
        ids: &[EntityId],
    ) -> EngineResult<HashMap<EntityId, FileId>> {
        let mut owners = HashMap::with_capacity(ids.len());
        for batch in ids.chunks(WRITE_BATCH) {
            let keys: Vec<_> = batch.iter().map(EntityId::as_str).collect();
            for doc in native(
                self.ensure_collection()?.fetch_with_options(
                    &keys,
                    Some(&["entity_id", "file_id"]),
                    false,
                ),
                "fetch entity ownership",
            )? {
                let id = string_field_ref(&doc, "entity_id")?;
                if doc_key(&doc)? != id {
                    return Err(corrupt("entity identity differs from its index fields"));
                }
                owners.insert(
                    EntityId::from_string(id.to_owned()),
                    FileId::new(u32_field(&doc, "file_id")?),
                );
            }
        }
        Ok(owners)
    }

    /// Read code metadata and ownership without loading canonical bodies.
    pub(super) fn fetch_code_metadata(
        &self,
        ids: &[EntityId],
    ) -> EngineResult<HashMap<EntityId, (FileId, CodeMetadata)>> {
        let mut owners = HashMap::new();
        for batch in ids.chunks(WRITE_BATCH) {
            let keys: Vec<_> = batch.iter().map(EntityId::as_str).collect();
            for doc in native(
                self.ensure_collection()?.fetch_with_options(
                    &keys,
                    Some(&["entity_id", "file_id", "metadata"]),
                    false,
                ),
                "fetch symbol metadata",
            )? {
                let id = string_field_ref(&doc, "entity_id")?;
                if doc_key(&doc)? != id {
                    return Err(corrupt("entity identity differs from its index fields"));
                }
                if let Some(EntityMetadata::Code(metadata)) = decode_metadata(&doc)? {
                    owners.insert(
                        EntityId::from_string(id.to_owned()),
                        (FileId::new(u32_field(&doc, "file_id")?), metadata),
                    );
                }
            }
        }
        Ok(owners)
    }

    /// Read only the canonical source range for each requested entity.
    /// Callers bound the ID list; payload bytes are not retained.
    pub(super) fn fetch_source_ranges(
        &self,
        ids: &[EntityId],
    ) -> EngineResult<HashMap<EntityId, crate::domain::Range>> {
        let mut ranges = HashMap::with_capacity(ids.len());
        for batch in ids.chunks(WRITE_BATCH) {
            let keys: Vec<_> = batch.iter().map(EntityId::as_str).collect();
            for doc in native(
                self.ensure_collection()?.fetch_with_options(
                    &keys,
                    Some(&["entity_id", "payload"]),
                    false,
                ),
                "fetch entity source ranges",
            )? {
                let id = string_field_ref(&doc, "entity_id")?;
                if doc_key(&doc)? != id {
                    return Err(corrupt("entity identity differs from its index fields"));
                }
                let range = codec::decode_source_range(string_field_ref(&doc, "payload")?)?;
                ranges.insert(EntityId::from_string(id.to_owned()), range);
            }
        }
        Ok(ranges)
    }

    /// Read every canonical ID before replacing or deleting a file's entities.
    /// The caller must hold the store lock throughout this read and the update.
    /// Full query batches are split into disjoint indexed ranges so a retrieval
    /// limit cannot silently omit IDs needed to invalidate incoming graph edges.
    pub(super) fn list_ids_for_file(&self, file_id: FileId) -> EngineResult<Vec<String>> {
        collect_entity_ids(
            self.ensure_collection()?,
            &format!("file_id = {}", file_id.get()),
            |doc| {
                if u32_field(doc, "file_id")? != file_id.get() {
                    return Err(corrupt("entity query returned another file's record"));
                }
                if doc_key(doc)? != string_field_ref(doc, "entity_id")? {
                    return Err(corrupt("entity identity differs from its index fields"));
                }
                Ok(())
            },
        )
    }

    pub(super) fn validate_ownership(
        &self,
        entities: &[Entity],
        file_id: FileId,
    ) -> EngineResult<()> {
        let keys = entities
            .iter()
            .map(|entity| entity.id().as_str().to_owned())
            .collect::<Vec<_>>();
        for doc in fetch_map(self.ensure_collection()?, &keys)?.into_values() {
            if u32_field(&doc, "file_id")? != file_id.get() {
                return Err(EngineError::invalid_argument(
                    "entity or fragment ID is already owned by another file",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn delete_ids(&self, ids: &[String]) -> EngineResult<()> {
        delete_keys(self.ensure_collection()?, ids, "delete stale entities")
    }

    pub(super) fn delete_file(&self, file_id: FileId) -> EngineResult<()> {
        native(
            self.ensure_collection()?
                .delete_by_filter(&format!("file_id = {}", file_id.get())),
            "delete source entities",
        )
    }

    /// Flushes only when the collection was opened, so a pass that touched no
    /// entity leaves the native index untouched.
    pub(super) fn flush(&self) -> EngineResult<()> {
        match self.collection.get() {
            Some(collection) => native(collection.flush(), "flush entities"),
            None => Ok(()),
        }
    }

    /// Whole-collection optimize used only by the legacy maintenance tests.
    #[cfg(test)]
    pub(super) fn optimize(&self) -> EngineResult<()> {
        match self.collection.get() {
            Some(collection) => native(collection.optimize(), "optimize entities"),
            None => Ok(()),
        }
    }
}

fn schema() -> EngineResult<CollectionSchema> {
    let mut schema = native(CollectionSchema::new("entities"), "create entities schema")?;
    scalar(&mut schema, "file_id", DataType::Uint32, false, true)?;
    scalar(&mut schema, "entity_id", DataType::String, false, true)?;
    scalar(&mut schema, "payload", DataType::String, false, false)?;
    scalar(&mut schema, "metadata", DataType::String, true, false)?;
    Ok(schema)
}

/// Field-name CStrings created once per encode batch instead of per row.
struct EntityFieldNames {
    entity_id: std::ffi::CString,
    payload: std::ffi::CString,
    metadata: std::ffi::CString,
}

impl EntityFieldNames {
    fn new() -> EngineResult<Self> {
        Ok(Self {
            entity_id: std::ffi::CString::new("entity_id")
                .map_err(|_| corrupt("field name contains null byte"))?,
            payload: std::ffi::CString::new("payload")
                .map_err(|_| corrupt("field name contains null byte"))?,
            metadata: std::ffi::CString::new("metadata")
                .map_err(|_| corrupt("field name contains null byte"))?,
        })
    }
}

#[cfg(test)]
fn encode_doc(entity: &Entity) -> EngineResult<Doc> {
    encode_doc_with_names(entity, &EntityFieldNames::new()?)
}

fn encode_doc_with_names(entity: &Entity, names: &EntityFieldNames) -> EngineResult<Doc> {
    let mut doc = native(Doc::new(), "create canonical entity record")?;
    doc.set_pk(entity.id().as_str());
    native(
        doc.add_u32("file_id", entity.file_id().get()),
        "encode entity file",
    )?;
    // Borrowed values: the C API copies bytes during the call, so the
    // payload/metadata strings need no intermediate CString copy on top of
    // the serialization allocation itself.
    native(
        doc.add_string_borrowed(&names.entity_id, entity.id().as_str()),
        "encode entity identity",
    )?;
    let payload = codec::encode_entity(entity)?;
    native(
        doc.add_string_borrowed(&names.payload, &payload),
        "encode canonical entity",
    )?;
    if let Some(metadata) = entity.metadata() {
        // Direct serialization (one pass) instead of value-then-string.
        let json = serde_json::to_string(metadata)
            .map_err(|error| corrupt(format!("encode entity metadata: {error}")))?;
        native(
            doc.add_string_borrowed(&names.metadata, &json),
            "encode entity metadata",
        )?;
    }
    Ok(doc)
}

fn decode_doc(doc: &Doc) -> EngineResult<Entity> {
    let metadata = decode_metadata(doc)?;
    let entity = codec::decode_entity(string_field_ref(doc, "payload")?, metadata.as_ref())?;
    if doc_key(doc)? != entity.id().as_str()
        || u32_field(doc, "file_id")? != entity.file_id().get()
        || string_field_ref(doc, "entity_id")? != entity.id().as_str()
    {
        return Err(corrupt("entity identity differs from its index fields"));
    }
    Ok(entity)
}

fn decode_metadata(doc: &Doc) -> EngineResult<Option<EntityMetadata>> {
    if !doc.has_field("metadata") || doc.is_field_null("metadata") {
        return Ok(None);
    }
    let json = string_field_ref(doc, "metadata")?;
    serde_json::from_str(json)
        .map(Some)
        .map_err(|error| corrupt(format!("invalid entity metadata: {error}")))
}

#[cfg(test)]
mod tests;
