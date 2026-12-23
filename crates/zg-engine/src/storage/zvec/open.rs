//! Native collection opening (extracted from zvec.rs).

use super::*;

/// Opens an existing collection without constructing a schema. Reopening must
/// not depend on currently discoverable native prerequisites: the FTS
/// dictionary location is persisted in the stored schema.
#[cfg(test)]
pub(in crate::storage) fn open_fragment_collection(
    path: &Path,
    read_only: bool,
) -> EngineResult<Collection> {
    open_fragment_collection_with_wal(path, read_only, true)
}

pub(in crate::storage) fn open_fragment_collection_with_wal(
    path: &Path,
    read_only: bool,
    enable_wal: bool,
) -> EngineResult<Collection> {
    open_fragment_collection_with_mode(path, read_only, enable_wal, None)
}

pub(in crate::storage) fn open_fragment_collection_with_staging(
    path: &Path,
    staging_root: &Path,
) -> EngineResult<Collection> {
    open_fragment_collection_with_mode(path, false, false, Some(staging_root))
}

fn open_fragment_collection_with_mode(
    path: &Path,
    read_only: bool,
    enable_wal: bool,
    staging_root: Option<&Path>,
) -> EngineResult<Collection> {
    match persisted_jieba_dict_dir(path) {
        Some(dictionary) if !is_jieba_dict_dir(&dictionary) => {
            return Err(EngineError::storage_failure(format!(
                "the persisted FTS dictionary is missing: {}",
                dictionary.display()
            ))
            .with_help(
                "restore the dictionary directory, or rebuild the index with `zg --index --rebuild`",
            ));
        }
        None => {
            // zvec 0.8 uses its embedded defaults. Older indexes can still opt
            // into an external dictionary through the environment.
            if let Some(directory) = std::env::var_os("ZVEC_JIEBA_DICT_DIR")
                && !is_jieba_dict_dir(std::path::Path::new(&directory))
            {
                return Err(EngineError::invalid_argument(format!(
                    "ZVEC_JIEBA_DICT_DIR does not contain jieba.dict.utf8 and hmm_model.utf8: {}",
                    directory.to_string_lossy()
                )));
            }
        }
        Some(_) => {}
    }
    let mut options = native(CollectionOptions::new(), "configure collection")?;
    native(
        options.set_read_only(read_only),
        "set collection access mode",
    )?;
    native(options.set_enable_wal(enable_wal), "set segment WAL mode")?;
    if let Some(root) = staging_root {
        native(
            options.set_fresh_staging(native_path(root)?),
            "set fresh staging mode",
        )?;
    }
    open_native_collection(path, &options, read_only)
}

pub(in crate::storage) fn open_existing_collection_with_wal(
    path: &Path,
    read_only: bool,
    enable_wal: bool,
) -> EngineResult<Collection> {
    open_existing_collection_with_mode(path, read_only, enable_wal, None)
}

fn open_existing_collection_with_mode(
    path: &Path,
    read_only: bool,
    enable_wal: bool,
    staging_root: Option<&Path>,
) -> EngineResult<Collection> {
    let mut options = native(CollectionOptions::new(), "configure collection")?;
    native(
        options.set_read_only(read_only),
        "set collection access mode",
    )?;
    native(options.set_enable_wal(enable_wal), "set segment WAL mode")?;
    if let Some(root) = staging_root {
        native(
            options.set_fresh_staging(native_path(root)?),
            "set fresh staging mode",
        )?;
    }
    open_native_collection(path, &options, read_only)
}

pub(in crate::storage) fn open_native_collection(
    path: &Path,
    options: &CollectionOptions,
    read_only: bool,
) -> EngineResult<Collection> {
    let result = Collection::open(native_path(path)?, Some(options));
    if let Err(error) = &result
        && read_only
        && error.code == zvec_rust::ErrorCode::FailedPrecondition
        && error
            .message
            .starts_with("Collection requires WAL recovery;")
    {
        return Err(EngineError::new(
            WAL_RECOVERY_REQUIRED,
            format!("zvec open collection {}: {error}", path.display()),
        ));
    }
    native(result, &format!("open collection {}", path.display())).map_err(actionable_storage_error)
}

/// Replays an existing collection's WAL while the caller holds the exclusive
/// storage lock and all readers for the collection have been dropped.
pub(in crate::storage) fn segment_cap_docs(collection: &Collection) -> EngineResult<u64> {
    let schema = native(collection.schema(), "read collection schema")?;
    let cap = schema.max_doc_count_per_segment();
    if cap == 0 {
        return Err(corrupt("native collection schema has a zero segment cap"));
    }
    Ok(cap)
}

pub(in crate::storage) fn recover_collection(path: &Path) -> EngineResult<()> {
    if !directory_exists(path)? {
        return Err(corrupt(format!(
            "index collection {} is missing",
            path.display()
        )));
    }
    let collection = native(
        Collection::open(native_path(path)?, None),
        &format!("recover collection {}", path.display()),
    )?;
    let flushed = native(collection.flush(), "flush recovered collection");
    let closed = native(collection.try_close(), "close recovered collection");
    flushed.and(closed)
}

/// Opens an existing collection or creates it from `schema` when absent.
#[cfg(test)]
pub(in crate::storage) fn open_collection(
    path: &Path,
    schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
) -> EngineResult<Collection> {
    open_collection_with_wal(path, schema, read_only, segment_max_docs, true)
}

pub(in crate::storage) fn open_collection_with_wal(
    path: &Path,
    schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
) -> EngineResult<Collection> {
    open_collection_with_mode(path, schema, read_only, segment_max_docs, enable_wal, None)
}

pub(in crate::storage) fn open_collection_with_staging(
    path: &Path,
    schema: CollectionSchema,
    segment_max_docs: u64,
    staging_root: &Path,
) -> EngineResult<Collection> {
    open_collection_with_mode(
        path,
        schema,
        false,
        segment_max_docs,
        false,
        Some(staging_root),
    )
}

fn open_collection_with_mode(
    path: &Path,
    schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
    staging_root: Option<&Path>,
) -> EngineResult<Collection> {
    if directory_exists(path)? {
        if let Some(root) = staging_root {
            open_existing_collection_with_mode(path, read_only, enable_wal, Some(root))
        } else {
            open_existing_collection_with_wal(path, read_only, enable_wal)
        }
    } else {
        create_collection_with_mode(
            path,
            schema,
            read_only,
            segment_max_docs,
            enable_wal,
            staging_root,
        )
    }
}

#[cfg(test)]
pub(in crate::storage) fn create_collection(
    path: &Path,
    schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
) -> EngineResult<Collection> {
    create_collection_with_wal(path, schema, read_only, segment_max_docs, true)
}

pub(in crate::storage) fn create_collection_with_wal(
    path: &Path,
    schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
) -> EngineResult<Collection> {
    create_collection_with_mode(path, schema, read_only, segment_max_docs, enable_wal, None)
}

fn create_collection_with_mode(
    path: &Path,
    mut schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
    staging_root: Option<&Path>,
) -> EngineResult<Collection> {
    if read_only {
        return Err(EngineError::not_found(format!(
            "index collection does not exist: {}",
            path.display()
        )));
    }
    let text = native_path(path)?;
    let mut options = native(CollectionOptions::new(), "configure collection")?;
    native(
        options.set_read_only(read_only),
        "set collection access mode",
    )?;
    native(options.set_enable_wal(enable_wal), "set segment WAL mode")?;
    if let Some(root) = staging_root {
        native(
            options.set_fresh_staging(native_path(root)?),
            "set fresh staging mode",
        )?;
    }
    native(
        schema.set_max_doc_count_per_segment(segment_max_docs),
        "set segment size cap",
    )?;
    native(
        Collection::create_and_open(text, &schema, Some(&options)),
        &format!("create collection {}", path.display()),
    )
    .map_err(actionable_storage_error)
}

pub(in crate::storage) fn native_path(path: &Path) -> EngineResult<&str> {
    // zvec rejects the `?` in Windows verbatim prefixes. Simplify only when
    // the regular path identifies the same location; retain internal paths.
    #[cfg(windows)]
    let path = dunce::simplified(path);
    path.to_str().ok_or_else(|| {
        EngineError::invalid_argument(format!(
            "zvec storage path must be UTF-8: {}",
            path.display()
        ))
    })
}

pub(in crate::storage) fn scalar(
    schema: &mut CollectionSchema,
    name: &str,
    data_type: DataType,
    nullable: bool,
    indexed: bool,
) -> EngineResult<()> {
    let mut field = native(
        FieldSchema::new(name, data_type, nullable, 0),
        "define scalar field",
    )?;
    if indexed {
        native(
            field.set_index_params(&native(
                IndexParams::invert(true, false),
                "define scalar index",
            )?),
            "attach scalar index",
        )?;
    }
    native(schema.add_field(&field), "add scalar field")
}

pub(in crate::storage) fn wildcard_string(
    schema: &mut CollectionSchema,
    name: &str,
    nullable: bool,
) -> EngineResult<()> {
    let mut field = native(
        FieldSchema::new(name, DataType::String, nullable, 0),
        "define indexed path string",
    )?;
    native(
        field.set_index_params(&native(
            IndexParams::invert(false, true),
            "define path string index",
        )?),
        "attach path string index",
    )?;
    native(schema.add_field(&field), "add indexed path string")
}

pub(in crate::storage) fn fetch_map(
    collection: &Collection,
    keys: &[String],
) -> EngineResult<HashMap<String, Doc>> {
    let mut result = HashMap::with_capacity(keys.len());
    for batch in keys.chunks(WRITE_BATCH) {
        let refs = batch.iter().map(String::as_str).collect::<Vec<_>>();
        for doc in native(
            collection.fetch_with_options(&refs, None, false),
            "fetch stored records",
        )? {
            result.insert(doc_key(&doc)?.to_owned(), doc);
        }
    }
    Ok(result)
}

pub(in crate::storage) fn delete_keys(
    collection: &Collection,
    keys: &[String],
    operation: &str,
) -> EngineResult<()> {
    for batch in keys.chunks(WRITE_BATCH) {
        let refs = batch.iter().map(String::as_str).collect::<Vec<_>>();
        let result = native(collection.delete(&refs), operation)?;
        if result.results.len() != batch.len()
            || result.error_count != 0
            || result.success_count != u64::try_from(batch.len()).unwrap_or(u64::MAX)
            || result.results.iter().any(|status| !status.success)
        {
            let detail = result
                .results
                .iter()
                .find(|status| !status.success)
                .map_or_else(
                    || "incomplete delete result".to_owned(),
                    |status| format!("{}: {}", status.code, status.message),
                );
            return Err(EngineError::storage_failure(format!(
                "{operation}: {detail}"
            )));
        }
    }
    Ok(())
}

pub(in crate::storage) fn write_docs(
    collection: &Collection,
    docs: Vec<Doc>,
    operation: &str,
) -> EngineResult<()> {
    // Docs are consumed by the owned upsert path (moved, not deep-copied);
    // callers build them solely for this write.
    let mut iter = docs.into_iter();
    loop {
        let batch: Vec<Doc> = iter.by_ref().take(WRITE_BATCH).collect();
        if batch.is_empty() {
            break;
        }
        let batch_len = batch.len();
        let result = native(collection.upsert_owned(batch), operation)?;
        if result.results.len() != batch_len
            || result.error_count != 0
            || result.success_count != u64::try_from(batch_len).unwrap_or(u64::MAX)
            || result.results.iter().any(|status| !status.success)
        {
            let detail = result
                .results
                .iter()
                .find(|status| !status.success)
                .map_or_else(
                    || "incomplete write result".to_owned(),
                    |status| format!("{}: {}", status.code, status.message),
                );
            return Err(EngineError::storage_failure(format!(
                "{operation}: {detail}"
            )));
        }
    }
    Ok(())
}

pub(in crate::storage) fn u32_field(doc: &Doc, name: &str) -> EngineResult<u32> {
    native(doc.get_u32(name), "read numeric field")?.ok_or_else(|| corrupt("missing numeric field"))
}

pub(in crate::storage) fn doc_key(doc: &Doc) -> EngineResult<&str> {
    doc.get_pk()
        .ok_or_else(|| corrupt("stored record has no primary key"))
}

pub(in crate::storage) fn string_field(doc: &Doc, field: &str) -> EngineResult<String> {
    string_field_ref(doc, field).map(str::to_owned)
}

/// Borrows a stored UTF-8 string field for the lifetime of the document.
pub(in crate::storage) fn string_field_ref<'a>(doc: &'a Doc, field: &str) -> EngineResult<&'a str> {
    let bytes = native(
        zg_zvec_fp16::string_field_bytes(doc, field),
        "read stored field",
    )?
    .ok_or_else(|| corrupt(format!("stored field {field} is missing")))?;
    std::str::from_utf8(bytes)
        .map_err(|error| corrupt(format!("stored field {field} is not UTF-8: {error}")))
}

pub(in crate::storage) fn corrupt(message: impl std::fmt::Display) -> EngineError {
    EngineError::storage_failure(message.to_string())
}
#[track_caller]
pub(in crate::storage) fn native<T>(
    result: zvec_rust::Result<T>,
    operation: &str,
) -> EngineResult<T> {
    result.map_err(|error| classify_native(error, operation))
}

/// Maps one native failure onto the engine's typed contract.
///
/// The native library reports concurrent-iterator exclusion as a message rather
/// than a status code, so this is the single place that recognises it. Callers
/// retry a busy storage operation by looking at the error code, never at the
/// text.
pub(in crate::storage) fn classify_native(error: zvec_rust::Error, operation: &str) -> EngineError {
    // Same text as `format!("zvec {operation}: {error}")` (Display for
    // `zvec_rust::Error` is "zvec error {code}: {message}"), built from the
    // fields so the message is stringified once, not twice.
    let message = format!(
        "zvec {operation}: zvec error {}: {}",
        error.code, error.message
    );
    if error
        .message
        .to_ascii_lowercase()
        .contains(ITERATOR_EXCLUSION)
    {
        return EngineError::resource_busy(message);
    }
    EngineError::storage_failure(message)
}

pub(in crate::storage) const ITERATOR_EXCLUSION: &str = "iterators are open";

/// Whether `error` is the retryable native iterator exclusion classified by
/// [`classify_native`] as `RESOURCE_BUSY`. This is the only store-visible
/// classification: callers retry or defer on this predicate, never on the
/// native message text.
pub(in crate::storage) fn is_iterator_exclusion(error: &EngineError) -> bool {
    error.code() == EngineError::RESOURCE_BUSY
}

/// Read every distinct entity ID matching a scalar filter without a result cap.
pub(in crate::storage) fn collect_entity_ids(
    collection: &Collection,
    filter: &str,
    validate: impl Fn(&Doc) -> EngineResult<()>,
) -> EngineResult<Vec<String>> {
    collect_string_ids(collection, filter, "entity_id", validate)
}

/// Read every distinct indexed string ID matching a scalar filter without a
/// result cap. Full batches split into open ranges so a retrieval limit cannot
/// silently omit records needed by replacement or deletion.
pub(in crate::storage) fn collect_string_ids(
    collection: &Collection,
    filter: &str,
    id_field: &str,
    validate: impl Fn(&Doc) -> EngineResult<()>,
) -> EngineResult<Vec<String>> {
    const BATCH_SIZE: usize = 1024;
    let mut ids = BTreeSet::new();
    let mut ranges: Vec<(Option<String>, Option<String>)> = vec![(None, None)];
    while let Some((lower, upper)) = ranges.pop() {
        let mut filter = filter.to_owned();
        if let Some(lower) = &lower {
            let _ = write!(filter, " AND {id_field} > {}", quote(lower));
        }
        if let Some(upper) = &upper {
            let _ = write!(filter, " AND {id_field} < {}", quote(upper));
        }
        let mut query = native(
            SearchQuery::scalar(i32::try_from(BATCH_SIZE).expect("batch size fits i32")),
            "create record ID query",
        )?;
        native(query.set_filter(&filter), "filter record IDs")?;
        native(
            query.set_output_fields(&["file_id", id_field]),
            "project record IDs",
        )?;
        native(query.set_include_vector(false), "omit record vectors")?;
        let docs = native(collection.query(&query), "query entity IDs")?;
        let full = docs.len() == BATCH_SIZE;
        let mut batch = BTreeSet::new();
        for doc in docs {
            validate(&doc)?;
            let id = string_field(&doc, id_field)?;
            if lower.as_ref().is_some_and(|bound| id <= *bound)
                || upper.as_ref().is_some_and(|bound| id >= *bound)
            {
                return Err(corrupt(
                    "record query returned an ID outside its requested range",
                ));
            }
            batch.insert(id);
        }
        if full {
            let pivot = batch
                .iter()
                .nth(batch.len() / 2)
                .expect("full batch")
                .clone();
            ranges.push((Some(pivot.clone()), upper));
            ranges.push((lower, Some(pivot)));
        }
        ids.extend(batch);
    }
    Ok(ids.into_iter().collect())
}

pub(in crate::storage) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "\\'"))
}
