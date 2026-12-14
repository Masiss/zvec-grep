//! Fragment schema/doc/filter helpers (extracted from fragments mod).

use super::*;

pub(in crate::storage) fn primary_key(namespace: &str, value: &str) -> String {
    sha256_hex_parts([namespace.as_bytes(), b"\0", value.as_bytes()])
}

pub(in crate::storage) fn fragment_collection_name(embedding: &EmbeddingModelInfo) -> String {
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

pub(in crate::storage) fn identity_schema(name: &str) -> EngineResult<CollectionSchema> {
    let mut schema = native(CollectionSchema::new(name), "create collection schema")?;
    scalar(&mut schema, "file_id", DataType::Uint32, false, true)?;
    scalar(&mut schema, "entity_id", DataType::String, false, true)?;
    scalar(&mut schema, "document_id", DataType::String, false, false)?;
    Ok(schema)
}

pub(in crate::storage) fn retrieval_schema(name: &str) -> EngineResult<CollectionSchema> {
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

pub(in crate::storage) fn fragments_schema(dimension: u32, metric: MetricType) -> EngineResult<CollectionSchema> {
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

/// Field-name CStrings created once per encode batch instead of per row,
/// mirroring the entity path's `EntityFieldNames`. The borrowed add API is
/// length-delimited and the C API copies the value bytes during the call,
/// so stored bytes are identical to the former `add_string(&str, &str)`;
/// only the per-call name/value `CString` copies are gone.
pub(in crate::storage) struct FragmentFieldNames {
    pub(in crate::storage) entity_id: std::ffi::CString,
    pub(in crate::storage) document_id: std::ffi::CString,
    pub(in crate::storage) text: std::ffi::CString,
    metadata: Vec<(IndexField, std::ffi::CString)>,
}

impl FragmentFieldNames {
    pub(in crate::storage) fn new() -> EngineResult<Self> {
        fn name(value: &str) -> EngineResult<std::ffi::CString> {
            std::ffi::CString::new(value)
                .map_err(|_| corrupt("field name contains null byte"))
        }
        Ok(Self {
            entity_id: name("entity_id")?,
            document_id: name("document_id")?,
            text: name("text")?,
            metadata: EntityMetadata::index_schema()
                .map(|field| Ok((field, name(field.name())?)))
                .collect::<EngineResult<Vec<_>>>()?,
        })
    }

    fn metadata_name(&self, field: IndexField) -> EngineResult<&std::ffi::CStr> {
        self.metadata
            .iter()
            .find(|(known, _)| *known == field)
            .map(|(_, name)| name.as_c_str())
            .ok_or_else(|| {
                EngineError::invalid_argument(format!(
                    "metadata index field {:?} has no cached field name",
                    field.name()
                ))
            })
    }
}

pub(in crate::storage) fn identity_doc(
    entity: &Entity,
    fragment: &EntityFragment,
    names: &FragmentFieldNames,
) -> EngineResult<Doc> {
    let mut doc = native(Doc::new(), "create fragment record")?;
    doc.set_pk(fragment.id.as_str());
    native(
        doc.add_u32("file_id", entity.file_id().get()),
        "encode source identity",
    )?;
    native(
        doc.add_string_borrowed(&names.entity_id, entity.id().as_str()),
        "encode entity identity",
    )?;
    native(
        doc.add_string_borrowed(&names.document_id, fragment.id.as_str()),
        "encode document identity",
    )?;
    Ok(doc)
}

pub(in crate::storage) fn fragment_doc(
    entity: &Entity,
    fragment: &EntityFragment,
    file: &FileRecord,
    directories: &[DirectoryId],
    fields: &[(IndexField, String)],
    names: &FragmentFieldNames,
) -> EngineResult<Doc> {
    let mut doc = identity_doc(entity, fragment, names)?;
    file_membership_doc(&mut doc, file, directories)?;
    for (field, value) in fields {
        native(
            doc.add_string_borrowed(names.metadata_name(*field)?, value),
            "encode metadata index field",
        )?;
    }
    Ok(doc)
}

pub(in crate::storage) fn same_non_vector_projection(expected: &Doc, stored: &Doc) -> EngineResult<bool> {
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

pub(in crate::storage) fn decode_search_hit(doc: &Doc, path: StorageSearchPath) -> EngineResult<StorageSearchHit> {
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

pub(in crate::storage) fn configure_query(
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
pub(in crate::storage) fn fts_query_expression(query: &str) -> Option<String> {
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

pub(in crate::storage) fn build_filter(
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

pub(in crate::storage) fn encode_metadata_fields(metadata: &serde_json::Value) -> EngineResult<Vec<(IndexField, String)>> {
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

pub(in crate::storage) fn encode_metadata_value(field: IndexField, value: &str) -> Cow<'_, str> {
    if field == CodeMetadata::SYMBOL_NAME {
        Cow::Owned(primary_key("symbol", value))
    } else {
        Cow::Borrowed(value)
    }
}

pub(in crate::storage) fn metadata_in_filter<'a>(field: IndexField, values: impl Iterator<Item = &'a str>) -> String {
    in_filter(
        field.name(),
        values.map(|value| encode_metadata_value(field, value)),
    )
}

pub(in crate::storage) fn in_filter(field: &str, values: impl Iterator<Item = impl AsRef<str>>) -> String {
    format!(
        "{field} IN ({})",
        values
            .map(|value| quote(value.as_ref()))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Push negation to field operators; execution support and errors belong to zvec.
pub(in crate::storage) fn path_filter(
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

pub(in crate::storage) fn file_id_filter(ids: &[FileId]) -> String {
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

pub(in crate::storage) fn constant_filter(value: bool) -> String {
    // Every stored document has a file ID, including ID zero.
    format!("file_id IS {}NULL", if value { "NOT " } else { "" })
}

pub(in crate::storage) fn boolean_filter(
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

pub(in crate::storage) fn like_literal(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

pub(in crate::storage) fn empty_filter(filter: Option<&StorageSearchFilter>) -> bool {
    filter.is_some_and(|filter| {
        filter.file_ids.as_ref().is_some_and(Vec::is_empty)
            || filter.entity_ids.as_ref().is_some_and(Vec::is_empty)
            || filter.symbol_names.as_ref().is_some_and(Vec::is_empty)
            || filter.symbol_types.as_ref().is_some_and(Vec::is_empty)
    })
}

pub(in crate::storage) fn top_k(limit: usize) -> EngineResult<i32> {
    if limit > MAX_TOP_K {
        return Err(EngineError::invalid_argument(format!(
            "storage query limit must not exceed {MAX_TOP_K}"
        )));
    }
    i32::try_from(limit)
        .map_err(|_| EngineError::invalid_argument("storage query limit is too large"))
}

// C strings cannot contain NUL; indexed projections preserve token boundaries.
pub(in crate::storage) fn index_text(text: &str) -> Cow<'_, str> {
    if text.contains('\0') {
        Cow::Owned(text.replace('\0', " "))
    } else {
        Cow::Borrowed(text)
    }
}

/// Lexical (FTS) text for one fragment, resolved at commit-prepare time
/// from the owning entity: the fragment's content slice (via its range)
/// plus the entity metadata prefix. Byte-identical to the text the
/// pipeline used to materialize into `IndexedFragment::fts_text`
/// (`crate::extraction::lexical_text` is the single shared implementation).
pub(in crate::storage) fn fragment_lexical_text(
    owner: &Entity,
    fragment: &EntityFragment,
) -> EngineResult<String> {
    let content = crate::extraction::slice_fragment_content(owner, fragment)?;
    Ok(crate::extraction::lexical_text(&content, owner.metadata()))
}

pub(in crate::storage) fn reject_foreign_ids(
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
pub(in crate::storage) fn validate_projections(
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

