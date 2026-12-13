//! Search projections: one zvec collection per embedding model, with FTS and FP16 vectors.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Injected optimize-stage hook shared by the store and fragment tables.
/// Production instances are inert (no delay, no failure); tests install a
/// configured instance at construction and observe `active` through their
/// own `Arc` clone.
pub(crate) struct OptimizeHook {
    delay_ms: AtomicU64,
    fail: AtomicBool,
    active: AtomicBool,
}

impl Default for OptimizeHook {
    fn default() -> Self {
        Self::new(0, false)
    }
}

impl OptimizeHook {
    pub(crate) fn new(delay_ms: u64, fail: bool) -> Self {
        Self {
            delay_ms: AtomicU64::new(delay_ms),
            fail: AtomicBool::new(fail),
            active: AtomicBool::new(false),
        }
    }

    #[cfg(test)]
    pub(crate) fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn set_failure(&self, fail: bool) {
        self.fail.store(fail, Ordering::Release);
    }

    /// Applies the configured delay/failure once. A triggered failure clears
    /// both the delay and the failure flag, matching the former test hooks.
    pub(crate) fn run(&self, failure_message: &str) -> EngineResult<()> {
        let delay_ms = self.delay_ms.load(Ordering::Acquire);
        if delay_ms > 0 {
            self.active.store(true, Ordering::Release);
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            self.active.store(false, Ordering::Release);
        }
        if self.fail.swap(false, Ordering::AcqRel) {
            self.delay_ms.store(0, Ordering::Release);
            return Err(crate::EngineError::storage_failure(failure_message));
        }
        Ok(())
    }
}

use zvec_rust::{
    Collection, CollectionSchema, DataType, Doc, FieldSchema, Fts, IndexParams, MetricType,
    SearchQuery,
};

use super::{
    path::{file_membership_doc, file_membership_schema},
    types::{
        IndexedFragment, StoragePathFilter, StorageSearchFilter, StorageSearchHit,
        StorageSearchPath,
    },
    zvec::{
        WRITE_BATCH, collect_entity_ids, collect_string_ids, corrupt, create_collection_with_wal,
        delete_keys, doc_key, fetch_map, jieba_dict_dir, native, open_fragment_collection_with_wal,
        quote, scalar, segment_cap_docs, string_field, u32_field, write_docs,
    },
};
use crate::{
    EngineError, EngineResult,
    domain::{
        CodeMetadata, DirectoryId, Entity, EntityFragment, EntityId, EntityMetadata, FTS_CONFIG,
        FileId, FileRecord, FragmentId, IndexField, SourcePath,
        model::{EmbeddingMetric, EmbeddingModelInfo},
    },
    utils::sha256_hex_parts,
};

const MAX_TOP_K: usize = 100_000;

pub(super) struct Fragments {
    root: PathBuf,
    embeddings: Vec<EmbeddingModelInfo>,
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
    optimize_hook: Arc<OptimizeHook>,
    /// Native collections are opened on first use. A no-op indexing pass must
    /// not pay the vector/FTS index initialization cost (measured at ~330 ms
    /// cold on a 54 MB index, size-independent).
    indexes: OnceLock<BTreeMap<String, Arc<Collection>>>,
}

impl Fragments {
    /// Validates the schema inputs and remembers them; no native collection is
    /// opened here.
    #[cfg(test)]
    pub(super) fn open(
        root: &Path,
        embeddings: &[EmbeddingModelInfo],
        read_only: bool,
    ) -> EngineResult<Self> {
        Self::open_with_segment_cap(
            root,
            embeddings,
            read_only,
            crate::domain::MaintenanceConfig::default_for_new_index().segment_max_docs(),
            true,
            Arc::new(OptimizeHook::default()),
        )
    }

    pub(super) fn open_with_segment_cap(
        root: &Path,
        embeddings: &[EmbeddingModelInfo],
        read_only: bool,
        segment_max_docs: u64,
        enable_wal: bool,
        optimize_hook: Arc<OptimizeHook>,
    ) -> EngineResult<Self> {
        let mut names = BTreeSet::new();
        for embedding in embeddings {
            u32::try_from(embedding.dimension())
                .ok()
                .filter(|value| (1..=20_000).contains(value))
                .ok_or_else(|| {
                    EngineError::invalid_argument(
                        "storage embedding dimension must be between 1 and 20,000",
                    )
                })?;
            if !names.insert(embedding.model().reference()) {
                return Err(EngineError::invalid_argument("duplicate embedding model"));
            }
        }
        let fragments = Self {
            root: root.to_path_buf(),
            embeddings: embeddings.to_vec(),
            read_only,
            segment_max_docs,
            enable_wal,
            optimize_hook,
            indexes: OnceLock::new(),
        };
        // New storage must publish a complete layout immediately; existing
        // collections are opened only when a pass actually needs them.
        for embedding in &fragments.embeddings {
            let collection_path = fragments.root.join(fragment_collection_name(embedding));
            if !crate::utils::directory_exists(&collection_path)? {
                if read_only {
                    return Err(EngineError::not_found(format!(
                        "index collection does not exist: {}",
                        collection_path.display()
                    )));
                }
                fragments.ensure_indexes()?;
                break;
            }
        }
        Ok(fragments)
    }

    #[cfg(test)]
    pub(super) fn is_open(&self) -> bool {
        self.indexes.get().is_some()
    }

    /// Test-only access to the opened native collections.
    #[cfg(test)]
    pub(super) fn indexes(&self) -> &BTreeMap<String, Arc<Collection>> {
        self.ensure_indexes().expect("fragment collections")
    }

    /// Opens every fragment collection once, forcing native FTS/vector index
    /// checksums to be validated. Used by diagnostics; never by a query path.
    pub(super) fn verify_storage(&self) -> EngineResult<()> {
        self.ensure_indexes().map(|_| ())
    }

    fn ensure_indexes(&self) -> EngineResult<&BTreeMap<String, Arc<Collection>>> {
        if let Some(indexes) = self.indexes.get() {
            return Ok(indexes);
        }
        let mut indexes = BTreeMap::new();
        for embedding in &self.embeddings {
            let dimension = u32::try_from(embedding.dimension())
                .ok()
                .filter(|value| (1..=20_000).contains(value))
                .ok_or_else(|| {
                    EngineError::invalid_argument(
                        "storage embedding dimension must be between 1 and 20,000",
                    )
                })?;
            let metric = match embedding.metric() {
                EmbeddingMetric::Cosine => MetricType::Cosine,
                EmbeddingMetric::DotProduct => MetricType::Ip,
                EmbeddingMetric::Euclidean => MetricType::L2,
            };
            let name = fragment_collection_name(embedding);
            let path = self.root.join(&name);
            let collection = if crate::utils::directory_exists(&path)? {
                open_fragment_collection_with_wal(&path, self.read_only, self.enable_wal)?
            } else {
                create_collection_with_wal(
                    &path,
                    fragments_schema(dimension, metric)?,
                    self.read_only,
                    self.segment_max_docs,
                    self.enable_wal,
                )?
            };
            indexes.insert(embedding.model().reference(), Arc::new(collection));
        }
        let _ = self.indexes.set(indexes);
        Ok(self.indexes.get().expect("initialized"))
    }

    /// Encode the entire replacement before any stored rows are changed.
    pub(super) fn prepare(
        file: &FileRecord,
        entities: &[Entity],
        entries: &[IndexedFragment],
        directories: &[DirectoryId],
    ) -> EngineResult<BTreeMap<String, Vec<Doc>>> {
        let owners = Self::encode_owners(entities)?;
        let fragments = Self::fragment_index(entities);
        Self::prepare_with_owners(file, entries, directories, &owners, &fragments)
    }

    /// Encoded metadata fields per entity, computed once per file. Bulk
    /// ingest chunks entries into 1024-row slices; encoding owners inside
    /// `prepare` re-ran `to_value` + field projection per chunk (O(chunks x
    /// entities)) for work whose result never changes within a file.
    pub(super) fn encode_owners(
        entities: &[Entity],
    ) -> EngineResult<HashMap<EntityId, (&Entity, Vec<(IndexField, String)>)>> {
        entities
            .iter()
            .map(|entity| {
                let fields = entity
                    .metadata()
                    .map(|metadata| {
                        let value = serde_json::to_value(metadata)
                            .map_err(|error| corrupt(format!("encode entity metadata: {error}")))?;
                        encode_metadata_fields(&value)
                    })
                    .transpose()?
                    .unwrap_or_default();
                Ok((entity.id().clone(), (entity, fields)))
            })
            .collect::<EngineResult<HashMap<_, _>>>()
    }

    /// Fragment lookup by id, built once per file. Bulk ingest chunks
    /// entries into 1024-row slices; rebuilding this map inside the
    /// per-chunk prepare made large files pay O(chunks x fragments).
    pub(super) fn fragment_index<'a>(
        entities: &'a [Entity],
    ) -> HashMap<&'a FragmentId, &'a EntityFragment> {
        entities
            .iter()
            .flat_map(Entity::fragments)
            .map(|fragment| (&fragment.id, fragment))
            .collect()
    }

    pub(super) fn prepare_with_owners(
        file: &FileRecord,
        entries: &[IndexedFragment],
        directories: &[DirectoryId],
        owners: &HashMap<EntityId, (&Entity, Vec<(IndexField, String)>)>,
        fragments: &HashMap<&FragmentId, &EntityFragment>,
    ) -> EngineResult<BTreeMap<String, Vec<Doc>>> {
        let mut projections: BTreeMap<String, Vec<Doc>> = BTreeMap::new();
        // Hoisted out of the per-entry loop: the field name and FP16 encode
        // buffer are reused for every row instead of allocating per entry.
        let embedding_name = std::ffi::CString::new("embedding")
            .map_err(|_| EngineError::internal("field name contains null byte"))?;
        let mut embedding_scratch = zg_zvec_fp16::EmbeddingScratch::new();
        for entry in entries {
            let (owner, fields) = owners.get(&entry.entity_id).ok_or_else(|| {
                EngineError::invalid_argument("search projection references a missing entity")
            })?;
            let fragment = fragments.get(&entry.fragment_id).ok_or_else(|| {
                EngineError::invalid_argument("search projection references a missing fragment")
            })?;
            let mut doc = fragment_doc(owner, fragment, file, directories, fields)?;
            native(
                zg_zvec_fp16::add_string_bytes(
                    &mut doc,
                    "text",
                    index_text(&entry.fts_text).as_bytes(),
                ),
                "encode searchable text",
            )?;
            native(
                zg_zvec_fp16::add_embedding_with_scratch(
                    &mut doc,
                    &embedding_name,
                    &entry.vector,
                    &mut embedding_scratch,
                ),
                "encode embedding vector",
            )?;
            let mut input_fingerprint = [0u8; 32];
            if !entry.input_fingerprint.is_empty() {
                if entry.input_fingerprint.len() != 64 {
                    return Err(EngineError::invalid_argument(
                        "input fingerprint must be a 32-byte SHA-256 digest",
                    ));
                }
                hex::decode_to_slice(&entry.input_fingerprint, &mut input_fingerprint)
                    .map_err(|error| {
                        EngineError::invalid_argument(format!(
                            "invalid input fingerprint: {error}"
                        ))
                    })?;
            }
            native(
                doc.add_binary("input_vector_fingerprint", &input_fingerprint),
                "encode input vector fingerprint",
            )?;
            match projections.get_mut(entry.model.as_str()) {
                Some(docs) => docs.push(doc),
                None => {
                    projections.insert(entry.model.clone(), vec![doc]);
                }
            }
        }
        Ok(projections)
    }

    /// Remove rows from the write set only when the exact same identity/model
    /// vector was verified by M2 reuse and every non-vector projection field is
    /// unchanged. Content-addressed reuse under a new fragment ID remains a write.
    pub(super) fn retain_unchanged(
        &self,
        projections: &mut BTreeMap<String, Vec<Doc>>,
        reusable_ids: &BTreeMap<String, HashSet<String>>,
    ) -> EngineResult<()> {
        let mut fields = vec![
            "file_id",
            "entity_id",
            "document_id",
            "file_name",
            "text",
            "input_vector_fingerprint",
        ];
        fields.extend(EntityMetadata::index_schema().map(IndexField::name));
        fields.sort_unstable();
        fields.dedup();

        for (model, docs) in projections.iter_mut() {
            let Some(reusable) = reusable_ids.get(model) else {
                continue;
            };
            let mut keys = Vec::new();
            for doc in docs.iter() {
                let key = doc_key(doc)?;
                if reusable.contains(key) {
                    keys.push(key.to_owned());
                }
            }
            if keys.is_empty() {
                continue;
            }
            let collection = self.index(model)?;
            let mut stored = HashMap::with_capacity(keys.len());
            for batch in keys.chunks(WRITE_BATCH) {
                let refs = batch.iter().map(String::as_str).collect::<Vec<_>>();
                for doc in native(
                    collection.fetch_with_options(&refs, Some(&fields), false),
                    "fetch fragment projection for delta",
                )? {
                    stored.insert(doc_key(&doc)?.to_owned(), doc);
                }
            }
            let mut changed = Vec::with_capacity(docs.len());
            for doc in std::mem::take(docs) {
                let key = doc_key(&doc)?.to_owned();
                let unchanged = reusable.contains(&key)
                    && match stored.get(&key) {
                        Some(old) => same_non_vector_projection(&doc, old)?,
                        None => false,
                    };
                if !unchanged {
                    changed.push(doc);
                }
            }
            *docs = changed;
        }
        Ok(())
    }

    pub(super) fn write(&self, projections: BTreeMap<String, Vec<Doc>>) -> EngineResult<()> {
        for (model, docs) in projections {
            write_docs(self.index(&model)?, docs, "write model fragments")?;
        }
        Ok(())
    }

    /// Clones the opened collection handles for writes that run outside the
    /// store state lock (bulk ingest phase 2).
    pub(super) fn collection_handles(&self) -> EngineResult<BTreeMap<String, Arc<Collection>>> {
        Ok(self
            .ensure_indexes()?
            .iter()
            .map(|(model, collection)| (model.clone(), Arc::clone(collection)))
            .collect())
    }

    pub(super) fn list_ids_for_file(
        &self,
        file_id: FileId,
    ) -> EngineResult<BTreeMap<String, Vec<String>>> {
        self.ensure_indexes()?
            .iter()
            .map(|(model, collection)| {
                let ids = collect_string_ids(
                    collection,
                    &format!("file_id = {}", file_id.get()),
                    "document_id",
                    |doc| {
                        if u32_field(doc, "file_id")? != file_id.get() {
                            return Err(corrupt("fragment query returned another file's record"));
                        }
                        if doc_key(doc)? != string_field(doc, "document_id")? {
                            return Err(corrupt("fragment identity differs from its index fields"));
                        }
                        Ok(())
                    },
                )?;
                Ok((model.clone(), ids))
            })
            .collect()
    }

    pub(super) fn delete_ids(&self, stale: &BTreeMap<String, Vec<String>>) -> EngineResult<()> {
        for (model, ids) in stale {
            delete_keys(self.index(model)?, ids, "delete stale fragments")?;
        }
        Ok(())
    }

    pub(super) fn validate_ownership(
        &self,
        entries: &[IndexedFragment],
        file_id: FileId,
    ) -> EngineResult<()> {
        let keys = entries
            .iter()
            .map(|entry| entry.fragment_id.as_str().to_owned())
            .collect::<Vec<_>>();
        for index in self.ensure_indexes()?.values() {
            reject_foreign_ids(index, &keys, file_id)?;
        }
        Ok(())
    }

    pub(super) fn delete_file(&self, file_id: FileId) -> EngineResult<()> {
        let filter = format!("file_id = {}", file_id.get());
        for index in self.ensure_indexes()?.values() {
            native(index.delete_by_filter(&filter), "delete source fragments")?;
        }
        Ok(())
    }

    /// Fetch stored vectors for fragment keys in one model collection. Callers
    /// must only reuse a vector when the fragment identity and model match; the
    /// vector is then the same deterministic projection of the same input.
    pub(super) fn load_vectors(
        &self,
        model: &str,
        keys: &[String],
        expected_file_id: Option<u32>,
    ) -> EngineResult<HashMap<String, crate::storage::types::ReusableVector>> {
        let index = self.index(model)?;
        let mut vectors = HashMap::with_capacity(keys.len());
        for batch in keys.chunks(super::zvec::WRITE_BATCH) {
            let refs = batch.iter().map(String::as_str).collect::<Vec<_>>();
            for doc in native(index.fetch(&refs), "fetch reusable embeddings")? {
                let key = doc_key(&doc)?.to_owned();
                if let Some(expected) = expected_file_id {
                    let actual = crate::storage::zvec::u32_field(&doc, "file_id")?;
                    if actual != expected {
                        // Row metadata is scoped to one file; a mismatched
                        // owner must never authorize this file's reuse.
                        continue;
                    }
                }
                let Some(input_fingerprint) = native(
                    doc.get_binary("input_vector_fingerprint"),
                    "read input vector fingerprint",
                )?
                else {
                    continue;
                };
                let Some(canonical_fingerprint) = native(
                    doc.get_binary("canonical_vector_fingerprint"),
                    "read canonical vector fingerprint",
                )?
                else {
                    continue;
                };
                let Some(fingerprint_version) = native(
                    doc.get_u32("fingerprint_version"),
                    "read vector fingerprint version",
                )?
                else {
                    continue;
                };
                if input_fingerprint.len() != 32
                    || canonical_fingerprint.len() != 32
                    || fingerprint_version != 1
                {
                    continue;
                }
                let Some(vector) = zg_zvec_fp16::decode_embedding(&doc, "embedding")
                    .map_err(|error| corrupt(format!("decode reusable embedding: {error}")))?
                else {
                    continue;
                };
                vectors.insert(
                    key,
                    crate::storage::types::ReusableVector {
                        vector,
                        input_fingerprint,
                        canonical_fingerprint,
                        fingerprint_version,
                    },
                );
            }
        }
        Ok(vectors)
    }

    /// Fetch all reusable rows owned by one file. The store first checks the
    /// file's Indexed completion marker before calling this method.
    pub(super) fn load_vectors_for_file(
        &self,
        model: &str,
        file_id: u32,
    ) -> EngineResult<HashMap<String, crate::storage::types::ReusableVector>> {
        let index = self.index(model)?;
        let keys = crate::storage::zvec::collect_string_ids(
            index,
            &format!("file_id = {file_id}"),
            "document_id",
            |doc| {
                if crate::storage::zvec::u32_field(doc, "file_id")? != file_id {
                    return Err(corrupt(
                        "file row query returned a row with the wrong owner",
                    ));
                }
                Ok(())
            },
        )?;
        self.load_vectors(model, &keys, Some(file_id))
    }

    /// Flushes only opened collections; an untouched pass writes nothing.
    pub(super) fn flush(&self) -> EngineResult<()> {
        if let Some(indexes) = self.indexes.get() {
            for index in indexes.values() {
                native(index.flush(), "flush fragment collection")?;
            }
        }
        Ok(())
    }

    /// Reports pending native maintenance. An unopened collection has no known
    /// debt; the durable `optimize.pending` marker is the authority for that
    /// case, so this must not force an open just to probe completeness.
    // Only the test-only `finalize_writes_with` probe calls this.
    #[cfg(test)]
    pub(super) fn needs_optimize(&self) -> EngineResult<bool> {
        let Some(indexes) = self.indexes.get() else {
            return Ok(false);
        };
        for index in indexes.values() {
            let stats = native(index.stats(), "inspect fragment indexes")?;
            if stats.indexes.iter().any(|stat| stat.completeness < 1.0) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Read-only maintenance plan for one opened fragment collection. Never
    /// seals or merges; returns `None` when the collection is not open yet.
    pub(super) fn maintenance_plan(
        &self,
        name: &str,
    ) -> EngineResult<Option<(zg_zvec_fp16::MaintenancePlan, u64)>> {
        let Some(indexes) = self.indexes.get() else {
            return Ok(None);
        };
        let Some(collection) = indexes.get(name) else {
            return Ok(None);
        };
        let plan = zg_zvec_fp16::maintenance_plan(collection).map_err(|error| {
            crate::EngineError::storage_failure(format!("native maintenance plan failed: {error}"))
        })?;
        Ok(Some((plan, segment_cap_docs(collection)?)))
    }

    /// Plans for every opened fragment collection (one per embedding model).
    pub(super) fn plans(&self) -> EngineResult<Vec<(String, zg_zvec_fp16::MaintenancePlan, u64)>> {
        let indexes = self.ensure_indexes()?;
        let mut plans = Vec::with_capacity(indexes.len());
        for name in indexes.keys() {
            if let Some(plan) = self.maintenance_plan(name)? {
                plans.push((name.clone(), plan.0, plan.1));
            }
        }
        Ok(plans)
    }

    /// Seals every opened embedding collection. Used by the SEAL action: the
    /// fragments table is one logical collection with one native collection per
    /// model, and a recovery seal must finish all of them.
    pub(super) fn seal_all(&self) -> EngineResult<()> {
        self.run_optimize_hook()?;
        for index in self.ensure_indexes()?.values() {
            native(zg_zvec_fp16::seal(index), "seal fragment collection")?;
        }
        Ok(())
    }

    pub(super) fn build_indexes(&self) -> EngineResult<()> {
        self.run_optimize_hook()?;
        for index in self.ensure_indexes()?.values() {
            native(
                zg_zvec_fp16::build_indexes(index),
                "build fragment segment indexes",
            )?;
        }
        Ok(())
    }

    #[allow(dead_code)] // legacy path; retained for the non-Linux fallback
    pub(super) fn seal(&self, name: &str) -> EngineResult<()> {
        self.run_optimize_hook()?;
        let indexes = self.ensure_indexes()?;
        let Some(index) = indexes.get(name) else {
            return Err(crate::EngineError::storage_failure(format!(
                "fragment collection {name} is not open"
            )));
        };
        native(zg_zvec_fp16::seal(index), "seal fragment collection")
    }

    pub(super) fn optimize_segments(
        &self,
        name: &str,
        ids: &[u64],
        target: u64,
    ) -> EngineResult<()> {
        self.run_optimize_hook()?;
        let indexes = self.ensure_indexes()?;
        let Some(index) = indexes.get(name) else {
            return Err(crate::EngineError::storage_failure(format!(
                "fragment collection {name} is not open"
            )));
        };
        native(
            zg_zvec_fp16::optimize_segments(index, ids, target),
            "compact fragment segments",
        )
    }

    fn run_optimize_hook(&self) -> EngineResult<()> {
        self.optimize_hook.run("injected fragment optimize failure")
    }

    #[allow(dead_code)] // legacy path; retained for the non-Linux fallback
    pub(super) fn optimize(&self) -> EngineResult<()> {
        self.run_optimize_hook()?;
        for index in self.ensure_indexes()?.values() {
            native(index.optimize(), "optimize fragment collection")?;
        }
        Ok(())
    }

    pub(super) fn search_fts(
        &self,
        query: &str,
        limit: usize,
        filter: Option<&str>,
    ) -> EngineResult<Vec<StorageSearchHit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some(expression) = fts_query_expression(&index_text(query)) else {
            return Ok(Vec::new());
        };
        let mut fts = native(Fts::new(), "create full-text request")?;
        native(fts.set_query_string(&expression), "set full-text query")?;
        let mut request = native(
            SearchQuery::fts("text", &fts, top_k(limit)?),
            "create full-text query",
        )?;
        configure_query(
            &mut request,
            filter,
            &["document_id", "entity_id", "file_id"],
        )?;
        let indexes = self.ensure_indexes()?;
        let mut hits = Vec::new();
        for index in indexes.values() {
            for (rank, doc) in native(index.query(&request), "search full-text index")?
                .into_iter()
                .enumerate()
            {
                let mut hit = decode_search_hit(&doc, StorageSearchPath::Fts)?;
                // BM25 is computed against each table's corpus; merge independent rankings.
                if indexes.len() > 1 {
                    let rank = u32::try_from(rank + 1)
                        .map_err(|_| corrupt("FTS rank exceeds query limit"))?;
                    hit.score = 1.0 / (60.0 + f64::from(rank));
                }
                hits.push(hit);
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.document_id.cmp(&b.document_id))
        });
        hits.truncate(limit);
        Ok(hits)
    }

    /// Collect all matching entities across model tables, independent of fragment count.
    /// The existing hashed symbol-name projection preserves exact case and literals.
    pub(super) fn find_symbol_entity_ids(
        &self,
        name: &str,
        path_filter: Option<&str>,
    ) -> EngineResult<Vec<EntityId>> {
        let mut filter = metadata_in_filter(CodeMetadata::SYMBOL_NAME, std::iter::once(name));
        if let Some(path_filter) = path_filter {
            filter.push_str(" AND (");
            filter.push_str(path_filter);
            filter.push(')');
        }
        let mut ids = BTreeSet::new();
        for index in self.ensure_indexes()?.values() {
            ids.extend(collect_entity_ids(index, &filter, |_| Ok(()))?);
        }
        Ok(ids.into_iter().map(EntityId::from_string).collect())
    }

    pub(super) fn search_vector(
        &self,
        model: &str,
        vector: &[f32],
        limit: usize,
        filter: Option<&str>,
    ) -> EngineResult<Vec<StorageSearchHit>> {
        let index = self.index(model)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut request = native(
            zg_zvec_fp16::embedding_query("embedding", vector, top_k(limit)?),
            "create vector query",
        )?;
        configure_query(
            &mut request,
            filter,
            &["document_id", "entity_id", "file_id"],
        )?;
        native(index.query(&request), "search vector index")?
            .into_iter()
            .map(|doc| decode_search_hit(&doc, StorageSearchPath::Vector))
            .collect()
    }

    fn index(&self, model: &str) -> EngineResult<&Collection> {
        Ok(self
            .ensure_indexes()?
            .get(model)
            .ok_or_else(|| {
                EngineError::invalid_argument(format!("unknown embedding model {model:?}"))
            })?
            .as_ref())
    }

    #[cfg(test)]
    pub(super) fn collection(&self, model: &str) -> EngineResult<&Collection> {
        self.index(model)
    }
}

fn primary_key(namespace: &str, value: &str) -> String {
    sha256_hex_parts([namespace.as_bytes(), b"\0", value.as_bytes()])
}

pub(super) fn fragment_collection_name(embedding: &EmbeddingModelInfo) -> String {
    format!(
        "fragments_{:.4}",
        primary_key(
            "space",
            &format!(
                "{}\0{}\0{}\0{:?}",
                embedding.model().provider(),
                embedding.model().name(),
                embedding.dimension(),
                embedding.metric()
            )
        )
    )
}

fn identity_schema(name: &str) -> EngineResult<CollectionSchema> {
    let mut schema = native(CollectionSchema::new(name), "create collection schema")?;
    scalar(&mut schema, "file_id", DataType::Uint32, false, true)?;
    scalar(&mut schema, "entity_id", DataType::String, false, true)?;
    scalar(&mut schema, "document_id", DataType::String, false, false)?;
    Ok(schema)
}

fn retrieval_schema(name: &str) -> EngineResult<CollectionSchema> {
    let mut schema = identity_schema(name)?;
    file_membership_schema(&mut schema)?;
    for field in EntityMetadata::index_schema() {
        match field {
            IndexField::String(name) => {
                scalar(&mut schema, name, DataType::String, true, true)?;
            }
        }
    }
    Ok(schema)
}

fn fragments_schema(dimension: u32, metric: MetricType) -> EngineResult<CollectionSchema> {
    let mut schema = retrieval_schema("fragments")?;
    let mut text = native(
        FieldSchema::new("text", DataType::String, false, 0),
        "define full-text field",
    )?;
    let extra_params = jieba_dict_dir()?.map(|dictionary| {
        let dictionary = std::path::absolute(&dictionary).unwrap_or(dictionary);
        serde_json::json!({ "jieba_dict_dir": dictionary }).to_string()
    });
    native(
        text.set_index_params(&native(
            IndexParams::fts(
                Some(FTS_CONFIG.tokenizer),
                Some(FTS_CONFIG.filters),
                extra_params.as_deref(),
            ),
            "define full-text index",
        )?),
        "attach full-text index",
    )?;
    native(schema.add_field(&text), "add full-text field")?;

    let mut vector = native(
        FieldSchema::new("embedding", DataType::VectorFp16, false, dimension),
        "define vector field",
    )?;
    native(
        vector.set_index_params(&native(
            IndexParams::hnsw(metric, 50, 500),
            "define vector index",
        )?),
        "attach vector index",
    )?;
    native(schema.add_field(&vector), "add vector field")?;

    for (name, data_type, nullable) in [
        ("input_vector_fingerprint", DataType::Binary, false),
        ("canonical_vector_fingerprint", DataType::Binary, true),
        ("fingerprint_version", DataType::Uint32, true),
    ] {
        let field = native(
            FieldSchema::new(name, data_type, nullable, 0),
            "define vector fingerprint metadata",
        )?;
        native(schema.add_field(&field), "add vector fingerprint metadata")?;
    }
    Ok(schema)
}

fn identity_doc(entity: &Entity, fragment: &EntityFragment) -> EngineResult<Doc> {
    let mut doc = native(Doc::new(), "create fragment record")?;
    doc.set_pk(fragment.id.as_str());
    native(
        doc.add_u32("file_id", entity.file_id().get()),
        "encode source identity",
    )?;
    native(
        doc.add_string("entity_id", entity.id().as_str()),
        "encode entity identity",
    )?;
    native(
        doc.add_string("document_id", fragment.id.as_str()),
        "encode document identity",
    )?;
    Ok(doc)
}

fn fragment_doc(
    entity: &Entity,
    fragment: &EntityFragment,
    file: &FileRecord,
    directories: &[DirectoryId],
    fields: &[(IndexField, String)],
) -> EngineResult<Doc> {
    let mut doc = identity_doc(entity, fragment)?;
    file_membership_doc(&mut doc, file, directories)?;
    for (field, value) in fields {
        native(
            doc.add_string(field.name(), value),
            "encode metadata index field",
        )?;
    }
    Ok(doc)
}

fn same_non_vector_projection(expected: &Doc, stored: &Doc) -> EngineResult<bool> {
    if doc_key(expected)? != doc_key(stored)? {
        return Ok(false);
    }
    let expected_file = native(expected.get_u32("file_id"), "compare fragment file ID")?;
    let stored_file = native(stored.get_u32("file_id"), "compare stored fragment file ID")?;
    if expected_file.is_none() || expected_file != stored_file {
        return Ok(false);
    }
    for field in ["entity_id", "document_id", "file_name", "text"] {
        let expected_value = native(expected.get_string(field), "compare fragment projection")?;
        let stored_value = native(
            stored.get_string(field),
            "compare stored fragment projection",
        )?;
        if expected_value.is_none() || expected_value != stored_value {
            return Ok(false);
        }
    }
    let expected_fingerprint = native(
        expected.get_binary("input_vector_fingerprint"),
        "compare fragment input fingerprint",
    )?;
    let stored_fingerprint = native(
        stored.get_binary("input_vector_fingerprint"),
        "compare stored fragment input fingerprint",
    )?;
    if expected_fingerprint != stored_fingerprint {
        return Ok(false);
    }
    for field in EntityMetadata::index_schema().map(IndexField::name) {
        let expected_value = native(expected.get_string(field), "compare fragment metadata")?;
        let stored_value = native(stored.get_string(field), "compare stored fragment metadata")?;
        if expected_value != stored_value {
            return Ok(false);
        }
    }
    Ok(true)
}

fn decode_search_hit(doc: &Doc, path: StorageSearchPath) -> EngineResult<StorageSearchHit> {
    let document_id = FragmentId::from_string(string_field(doc, "document_id")?);
    let entity_id = EntityId::from_string(string_field(doc, "entity_id")?);
    if doc_key(doc)? != document_id.as_str() {
        return Err(corrupt(
            "search document identity differs from its primary key",
        ));
    }
    Ok(StorageSearchHit {
        document_id: document_id.as_str().to_owned(),
        entity_id,
        file_id: FileId::new(u32_field(doc, "file_id")?),
        path,
        score: f64::from(doc.get_score()),
    })
}

fn configure_query(
    query: &mut SearchQuery,
    filter: Option<&str>,
    fields: &[&str],
) -> EngineResult<()> {
    native(
        query.set_include_vector(false),
        "omit vectors from search output",
    )?;
    native(
        query.set_output_fields(fields),
        "select search output fields",
    )?;
    if let Some(filter) = filter {
        native(query.set_filter(filter), "set search filter")?;
    }
    Ok(())
}

/// Builds an explicit OR expression because zvec's `match_string` returns
/// documents even when a multi-term query has no matches.
fn fts_query_expression(query: &str) -> Option<String> {
    let terms = query
        .split(|character: char| {
            !(character.is_alphanumeric() || matches!(character, '_' | '#' | '+'))
        })
        .filter(|term| {
            term.chars().any(char::is_alphanumeric)
                && !matches!(term.to_ascii_lowercase().as_str(), "and" | "or" | "not")
        })
        .take(64)
        .map(|term| format!("\"{}\"", term.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect::<Vec<_>>();
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

pub(super) fn build_filter(
    filter: Option<&StorageSearchFilter>,
    resolve_directory: &impl Fn(&SourcePath) -> EngineResult<Option<DirectoryId>>,
) -> EngineResult<Option<String>> {
    let Some(filter) = filter else {
        return Ok(None);
    };
    if empty_filter(Some(filter)) {
        return Ok(Some(constant_filter(false)));
    }
    let mut clauses = Vec::new();
    if let Some(path) = &filter.path
        && !matches!(path, StoragePathFilter::All)
    {
        clauses.push(path_filter(resolve_directory, path, false)?);
    }
    if let Some(ids) = &filter.file_ids {
        clauses.push(file_id_filter(ids));
    }
    if let Some(ids) = &filter.entity_ids {
        clauses.push(in_filter("entity_id", ids.iter().map(EntityId::as_str)));
    }
    if let Some(names) = &filter.symbol_names {
        clauses.push(metadata_in_filter(
            CodeMetadata::SYMBOL_NAME,
            names.iter().map(String::as_str),
        ));
    }
    if let Some(types) = &filter.symbol_types {
        clauses.push(metadata_in_filter(
            CodeMetadata::SYMBOL_TYPE,
            types.iter().map(|kind| kind.as_str()),
        ));
    }
    Ok((!clauses.is_empty()).then(|| clauses.join(" AND ")))
}

fn encode_metadata_fields(metadata: &serde_json::Value) -> EngineResult<Vec<(IndexField, String)>> {
    let mut fields = Vec::new();
    for field in EntityMetadata::index_schema() {
        let Some(value) = metadata.get(field.name()).filter(|value| !value.is_null()) else {
            continue;
        };
        match field {
            IndexField::String(name) => {
                let value = value.as_str().ok_or_else(|| {
                    corrupt(format!("metadata index field {name:?} must be a string"))
                })?;
                fields.push((field, encode_metadata_value(field, value).into_owned()));
            }
        }
    }
    Ok(fields)
}

fn encode_metadata_value(field: IndexField, value: &str) -> Cow<'_, str> {
    if field == CodeMetadata::SYMBOL_NAME {
        Cow::Owned(primary_key("symbol", value))
    } else {
        Cow::Borrowed(value)
    }
}

fn metadata_in_filter<'a>(field: IndexField, values: impl Iterator<Item = &'a str>) -> String {
    in_filter(
        field.name(),
        values.map(|value| encode_metadata_value(field, value)),
    )
}

fn in_filter(field: &str, values: impl Iterator<Item = impl AsRef<str>>) -> String {
    format!(
        "{field} IN ({})",
        values
            .map(|value| quote(value.as_ref()))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Push negation to field operators; execution support and errors belong to zvec.
fn path_filter(
    resolve_directory: &impl Fn(&SourcePath) -> EngineResult<Option<DirectoryId>>,
    filter: &StoragePathFilter,
    negated: bool,
) -> EngineResult<String> {
    Ok(match filter {
        StoragePathFilter::All => constant_filter(!negated),
        StoragePathFilter::None => constant_filter(negated),
        StoragePathFilter::Directory(path) => {
            let Some(id) = resolve_directory(path)? else {
                return Ok(constant_filter(negated));
            };
            format!(
                "ancestor_directory_ids {}CONTAIN_ANY ({id})",
                if negated { "NOT " } else { "" }
            )
        }
        StoragePathFilter::FileNameExact(name) => {
            if name.contains(['\\', '\0']) {
                return Err(EngineError::invalid_argument(
                    "this file name requires path matching",
                ));
            }
            format!(
                "file_name {} {}",
                if negated { "!=" } else { "=" },
                quote(name)
            )
        }
        StoragePathFilter::FileNamePrefix(prefix) => format!(
            "file_name {}LIKE {}",
            if negated { "NOT " } else { "" },
            quote(&format!("{}%", like_literal(prefix)))
        ),
        StoragePathFilter::FileNameSuffix(suffix) => format!(
            "file_name {}LIKE {}",
            if negated { "NOT " } else { "" },
            quote(&format!("%{}", like_literal(suffix)))
        ),
        StoragePathFilter::And(filters) => {
            boolean_filter(resolve_directory, filters, !negated, negated)?
        }
        StoragePathFilter::Or(filters) => {
            boolean_filter(resolve_directory, filters, negated, negated)?
        }
        StoragePathFilter::Not(filter) => path_filter(resolve_directory, filter, !negated)?,
    })
}

fn file_id_filter(ids: &[FileId]) -> String {
    if ids.is_empty() {
        return constant_filter(false);
    }
    format!(
        "file_id IN ({})",
        ids.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn constant_filter(value: bool) -> String {
    // Every stored document has a file ID, including ID zero.
    format!("file_id IS {}NULL", if value { "NOT " } else { "" })
}

fn boolean_filter(
    resolve_directory: &impl Fn(&SourcePath) -> EngineResult<Option<DirectoryId>>,
    filters: &[StoragePathFilter],
    conjunction: bool,
    negated: bool,
) -> EngineResult<String> {
    if filters.is_empty() {
        return Ok(constant_filter(conjunction));
    }
    let operator = if conjunction { " AND " } else { " OR " };
    Ok(format!(
        "({})",
        filters
            .iter()
            .map(|filter| path_filter(resolve_directory, filter, negated))
            .collect::<EngineResult<Vec<_>>>()?
            .join(operator)
    ))
}

fn like_literal(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

pub(super) fn empty_filter(filter: Option<&StorageSearchFilter>) -> bool {
    filter.is_some_and(|filter| {
        filter.file_ids.as_ref().is_some_and(Vec::is_empty)
            || filter.entity_ids.as_ref().is_some_and(Vec::is_empty)
            || filter.symbol_names.as_ref().is_some_and(Vec::is_empty)
            || filter.symbol_types.as_ref().is_some_and(Vec::is_empty)
    })
}

fn top_k(limit: usize) -> EngineResult<i32> {
    if limit > MAX_TOP_K {
        return Err(EngineError::invalid_argument(format!(
            "storage query limit must not exceed {MAX_TOP_K}"
        )));
    }
    i32::try_from(limit)
        .map_err(|_| EngineError::invalid_argument("storage query limit is too large"))
}

// C strings cannot contain NUL; indexed projections preserve token boundaries.
fn index_text(text: &str) -> Cow<'_, str> {
    if text.contains('\0') {
        Cow::Owned(text.replace('\0', " "))
    } else {
        Cow::Borrowed(text)
    }
}

fn reject_foreign_ids(
    collection: &Collection,
    keys: &[String],
    file_id: FileId,
) -> EngineResult<()> {
    for doc in fetch_map(collection, keys)?.into_values() {
        if u32_field(&doc, "file_id")? != file_id.get() {
            return Err(EngineError::invalid_argument(
                "entity or fragment ID is already owned by another file",
            ));
        }
    }
    Ok(())
}

/// Every canonical fragment has exactly one projection, and its entity has one model.
pub(super) fn validate_projections(
    entities: &[Entity],
    entries: &[IndexedFragment],
) -> EngineResult<()> {
    let expected = entities
        .iter()
        .flat_map(|entity| {
            entity
                .fragments()
                .iter()
                .map(move |fragment| (&fragment.id, entity.id()))
        })
        .collect::<HashMap<_, _>>();
    let mut seen = HashSet::new();
    let mut models = HashMap::new();
    for entry in entries {
        if expected.get(&entry.fragment_id).copied() != Some(&entry.entity_id) {
            return Err(EngineError::invalid_argument(
                "search projection does not reference its canonical entity fragment",
            ));
        }
        if !seen.insert(&entry.fragment_id) {
            return Err(EngineError::invalid_argument(
                "canonical fragment has more than one search projection",
            ));
        }
        if models
            .insert(&entry.entity_id, &entry.model)
            .is_some_and(|previous| previous != &entry.model)
        {
            return Err(EngineError::invalid_argument(
                "all fragments of an entity must use one embedding model",
            ));
        }
    }
    if expected.len() != seen.len() {
        return Err(EngineError::invalid_argument(
            "every canonical fragment requires a search projection",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
