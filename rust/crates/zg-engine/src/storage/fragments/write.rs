use super::{
    Arc, BTreeMap, Collection, DirectoryId, Doc, EngineError, EngineResult, Entity, EntityFragment,
    EntityId, EntityMetadata, FileId, FileRecord, FragmentFieldNames, FragmentId, Fragments,
    HashMap, HashSet, IndexField, IndexedFragment, WRITE_BATCH, collect_string_ids, corrupt,
    delete_keys, doc_key, encode_metadata_fields, fragment_doc, native, reject_foreign_ids,
    same_non_vector_projection, string_field, u32_field, write_docs,
};

type EncodedOwner<'a> = (&'a Entity, Vec<(IndexField, String)>);
type EncodedOwners<'a> = HashMap<EntityId, EncodedOwner<'a>>;

impl Fragments {
    /// Encode the entire replacement before any stored rows are changed.
    pub(in crate::storage) fn prepare(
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
    pub(in crate::storage) fn encode_owners(
        entities: &[Entity],
    ) -> EngineResult<EncodedOwners<'_>> {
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
    pub(in crate::storage) fn fragment_index(
        entities: &[Entity],
    ) -> HashMap<&FragmentId, &EntityFragment> {
        entities
            .iter()
            .flat_map(Entity::fragments)
            .map(|fragment| (&fragment.id, fragment))
            .collect()
    }

    pub(in crate::storage) fn prepare_with_owners(
        file: &FileRecord,
        entries: &[IndexedFragment],
        directories: &[DirectoryId],
        owners: &EncodedOwners<'_>,
        fragments: &HashMap<&FragmentId, &EntityFragment>,
    ) -> EngineResult<BTreeMap<String, Vec<Doc>>> {
        let mut projections: BTreeMap<String, Vec<Doc>> = BTreeMap::new();
        // Hoisted out of the per-entry loop: the field name and FP16 encode
        // buffer are reused for every row instead of allocating per entry.
        let embedding_name = std::ffi::CString::new("embedding")
            .map_err(|_| EngineError::internal("field name contains null byte"))?;
        let field_names = FragmentFieldNames::new()?;
        let mut embedding_scratch = zg_zvec_fp16::EmbeddingScratch::new();
        for entry in entries {
            let (owner, fields) = owners.get(&entry.entity_id).ok_or_else(|| {
                EngineError::invalid_argument("search projection references a missing entity")
            })?;
            let fragment = fragments.get(&entry.fragment_id).ok_or_else(|| {
                EngineError::invalid_argument("search projection references a missing fragment")
            })?;
            let mut doc = fragment_doc(owner, fragment, file, directories, fields, &field_names)?;
            let lexical_parts = crate::extraction::lexical_fragment_text_parts(owner, fragment)?;
            let parts = lexical_parts.as_slice();
            native(
                doc.add_string_parts_borrowed(&field_names.text, parts),
                "encode searchable text",
            )?;
            // Reuse the embedding duplicate-planning identity. Pass a stack
            // C string through the existing C API so this hot path avoids a
            // heap CString per document; native FTS still checks exact text.
            if !entry.input_fingerprint.is_empty() {
                if entry.input_fingerprint.len() != 64 {
                    return Err(EngineError::invalid_argument(
                        "input fingerprint must be a 32-byte SHA-256 digest",
                    ));
                }
                native(
                    doc.set_fts_group_key(&field_names.text, &entry.input_fingerprint),
                    "record FTS duplicate group key",
                )?;
            }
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
                hex::decode_to_slice(&entry.input_fingerprint, &mut input_fingerprint).map_err(
                    |error| {
                        EngineError::invalid_argument(format!("invalid input fingerprint: {error}"))
                    },
                )?;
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
    pub(in crate::storage) fn retain_unchanged(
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

    pub(in crate::storage) fn write(
        &self,
        projections: BTreeMap<String, Vec<Doc>>,
    ) -> EngineResult<()> {
        for (model, docs) in projections {
            write_docs(self.index(&model)?, docs, "write model fragments")?;
        }
        Ok(())
    }

    /// Clones the opened collection handles for writes that run outside the
    /// store state lock (bulk ingest phase 2).
    pub(in crate::storage) fn collection_handles(
        &self,
    ) -> EngineResult<BTreeMap<String, Arc<Collection>>> {
        Ok(self
            .ensure_indexes()?
            .iter()
            .map(|(model, collection)| (model.clone(), Arc::clone(collection)))
            .collect())
    }

    pub(in crate::storage) fn list_ids_for_file(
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

    pub(in crate::storage) fn delete_ids(
        &self,
        stale: &BTreeMap<String, Vec<String>>,
    ) -> EngineResult<()> {
        for (model, ids) in stale {
            delete_keys(self.index(model)?, ids, "delete stale fragments")?;
        }
        Ok(())
    }

    pub(in crate::storage) fn validate_ownership(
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

    pub(in crate::storage) fn delete_file(&self, file_id: FileId) -> EngineResult<()> {
        let filter = format!("file_id = {}", file_id.get());
        for index in self.ensure_indexes()?.values() {
            native(index.delete_by_filter(&filter), "delete source fragments")?;
        }
        Ok(())
    }
}
