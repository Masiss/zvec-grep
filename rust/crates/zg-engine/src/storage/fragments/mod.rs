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

mod helpers;
pub(super) use helpers::*;

#[cfg(test)]
mod tests;
