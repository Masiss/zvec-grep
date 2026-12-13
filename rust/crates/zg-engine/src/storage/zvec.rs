//! Shared zvec initialization and collection operations.
use std::{
    collections::{BTreeSet, HashMap},
    fmt::Write,
    path::Path,
    sync::OnceLock,
};
use zvec_rust::{
    Collection, CollectionOptions, CollectionSchema, DataType, Doc, FieldSchema, IndexParams,
    SearchQuery,
};

use crate::{EngineError, EngineResult, utils::directory_exists};

pub(super) const WRITE_BATCH: usize = 1024;
pub(super) const WAL_RECOVERY_REQUIRED: &str = "ZG.ENGINE.WAL_RECOVERY_REQUIRED";
static INITIALIZED: OnceLock<Result<(), String>> = OnceLock::new();

pub(super) fn initialize() -> EngineResult<()> {
    match INITIALIZED.get_or_init(|| zvec_rust::initialize(None).map_err(|error| error.to_string()))
    {
        Ok(()) => Ok(()),
        Err(message) => Err(EngineError::storage_failure(format!(
            "cannot initialize zvec: {message}"
        ))),
    }
}

/// Files every `jieba` dictionary directory must contain.
const JIEBA_DICT_FILES: [&str; 2] = ["jieba.dict.utf8", "hmm_model.utf8"];

fn is_jieba_dict_dir(path: &Path) -> bool {
    JIEBA_DICT_FILES
        .iter()
        .all(|name| path.join(name).is_file())
}

/// Resolves the `jieba` dictionary used by the FTS tokenizer.
///
/// zvec 0.8 embeds the default Jieba dictionary and HMM model. An external
/// directory is an optional compatibility override for indexes created by older
/// native libraries; resolve it from stable process-level roots rather than the
/// current working directory.
fn resolve_jieba_dict_dir(
    env_dir: Option<&Path>,
    home: Option<&Path>,
    executable: Option<&Path>,
) -> Option<std::path::PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = env_dir {
        candidates.push(dir.to_path_buf());
    }
    if let Some(home) = home {
        candidates.push(home.join("jieba_dict"));
    }
    if let Some(dir) = executable.and_then(Path::parent) {
        for relative in ["data/jieba_dict", "jieba_dict", "../lib/data/jieba_dict"] {
            candidates.push(dir.join(relative));
        }
    }
    candidates.into_iter().find(|dir| is_jieba_dict_dir(dir))
}

pub(crate) fn jieba_dict_dir() -> EngineResult<Option<std::path::PathBuf>> {
    let env_dir = std::env::var_os("ZVEC_JIEBA_DICT_DIR").map(std::path::PathBuf::from);
    let home = std::env::var_os("ZVEC_GREP_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".zvec-grep"))
        });
    let executable = std::env::current_exe().ok();
    if let Some(dir) = env_dir.as_deref()
        && !is_jieba_dict_dir(dir)
    {
        return Err(EngineError::invalid_argument(format!(
            "ZVEC_JIEBA_DICT_DIR does not contain jieba.dict.utf8 and hmm_model.utf8: {}",
            dir.display()
        )));
    }
    Ok(resolve_jieba_dict_dir(
        env_dir.as_deref(),
        home.as_deref(),
        executable.as_deref(),
    ))
}

/// Whether a storage error means the index can no longer be opened.
///
/// `failed to open scalar indexer` is what a native collection reports after a
/// crash during maintenance; it carries no "corrupt"/"checksum" wording, so it
/// has to be matched explicitly or the workspace fails every later pass.
pub(crate) fn is_corruption(message: &str) -> bool {
    is_corruption_lowered(&message.to_ascii_lowercase())
}

/// Corruption check on an already-lowercased message; classify once at the
/// native boundary instead of re-lowering per helper. The native library has
/// no corruption status code (every shape arrives as `InternalError`), so the
/// wording match cannot be replaced by `ErrorCode` alone — it stays, but in
/// exactly one place.
fn is_corruption_lowered(message: &str) -> bool {
    message.contains("checksum")
        || message.contains("corrupt")
        || message.contains("failed to open scalar indexer")
}

/// Whether a storage error means the index can no longer be opened at all.
///
/// Native collections report several shapes for an unusable store — `failed to
/// open scalar indexer`, `recovery idmap failed`, `RocksDB` corruption — and only
/// the last one spells "corrupt". Environmental failures (permissions, missing
/// dictionary, missing path) are explicitly excluded so they do not trigger a
/// rebuild.
pub(crate) fn is_unusable_index(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    if is_corruption_lowered(&message) {
        return true;
    }
    if message.contains("permission denied")
        || message.contains("jieba")
        || message.contains("no such file")
        || message.contains("does not exist")
    {
        return false;
    }
    (message.contains("open collection")
        || message.contains("recovery")
        || message.contains("failed to open"))
        && message.contains("zvec error")
}

fn actionable_storage_error(error: EngineError) -> EngineError {
    let message = error.to_string();
    let lowered = message.to_ascii_lowercase();
    if is_corruption_lowered(&lowered) {
        return error.with_help(
            "the workspace index is corrupt or unreadable; rebuild it with `zg --index --rebuild`",
        );
    }
    if lowered.contains("jieba_dict_dir") || lowered.contains("dictionary") {
        return error.with_help(
            "the FTS dictionary is missing; set ZVEC_JIEBA_DICT_DIR or install it at <ZVEC_GREP_HOME>/jieba_dict and rebuild if the stored path is gone",
        );
    }
    error
}

/// Reads the dictionary path persisted in the native collection manifest.
///
/// The native library aborts the process when the persisted dictionary is gone,
/// so the location must be validated before the collection is opened. This is a
/// defensive read of one stable text field, not a general native-format parser.
fn persisted_jieba_dict_dir(collection: &Path) -> Option<std::path::PathBuf> {
    let entries = std::fs::read_dir(collection).ok()?;
    let mut manifests = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let version = name
                .to_str()?
                .strip_prefix("manifest.")?
                .parse::<u32>()
                .ok()?;
            Some((version, entry.path()))
        })
        .collect::<Vec<_>>();
    manifests.sort_by_key(|(version, _)| *version);
    let marker = b"\"jieba_dict_dir\":";
    for (_, path) in manifests.into_iter().rev() {
        let bytes = std::fs::read(path).ok()?;
        let Some(position) = bytes
            .windows(marker.len())
            .position(|window| window == marker)
        else {
            continue;
        };
        let start = position + marker.len();
        let mut decoder = serde_json::Deserializer::from_slice(&bytes[start..]);
        if let Ok(value) = <String as serde::Deserialize>::deserialize(&mut decoder) {
            return Some(std::path::PathBuf::from(value));
        }
    }
    None
}

/// Opens an existing collection without constructing a schema. Reopening must
/// not depend on currently discoverable native prerequisites: the FTS
/// dictionary location is persisted in the stored schema.
#[cfg(test)]
pub(super) fn open_fragment_collection(path: &Path, read_only: bool) -> EngineResult<Collection> {
    open_fragment_collection_with_wal(path, read_only, true)
}

pub(super) fn open_fragment_collection_with_wal(
    path: &Path,
    read_only: bool,
    enable_wal: bool,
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
    open_native_collection(path, &options, read_only)
}

pub(super) fn open_existing_collection_with_wal(
    path: &Path,
    read_only: bool,
    enable_wal: bool,
) -> EngineResult<Collection> {
    let mut options = native(CollectionOptions::new(), "configure collection")?;
    native(
        options.set_read_only(read_only),
        "set collection access mode",
    )?;
    native(options.set_enable_wal(enable_wal), "set segment WAL mode")?;
    open_native_collection(path, &options, read_only)
}

fn open_native_collection(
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
pub(super) fn segment_cap_docs(collection: &Collection) -> EngineResult<u64> {
    let schema = native(collection.schema(), "read collection schema")?;
    let cap = schema.max_doc_count_per_segment();
    if cap == 0 {
        return Err(corrupt("native collection schema has a zero segment cap"));
    }
    Ok(cap)
}

pub(super) fn recover_collection(path: &Path) -> EngineResult<()> {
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
pub(super) fn open_collection(
    path: &Path,
    schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
) -> EngineResult<Collection> {
    open_collection_with_wal(path, schema, read_only, segment_max_docs, true)
}

pub(super) fn open_collection_with_wal(
    path: &Path,
    schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
) -> EngineResult<Collection> {
    if directory_exists(path)? {
        open_existing_collection_with_wal(path, read_only, enable_wal)
    } else {
        create_collection_with_wal(path, schema, read_only, segment_max_docs, enable_wal)
    }
}

#[cfg(test)]
pub(super) fn create_collection(
    path: &Path,
    schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
) -> EngineResult<Collection> {
    create_collection_with_wal(path, schema, read_only, segment_max_docs, true)
}

pub(super) fn create_collection_with_wal(
    path: &Path,
    mut schema: CollectionSchema,
    read_only: bool,
    segment_max_docs: u64,
    enable_wal: bool,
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

fn native_path(path: &Path) -> EngineResult<&str> {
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

pub(super) fn scalar(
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

pub(super) fn wildcard_string(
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

pub(super) fn fetch_map(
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

pub(super) fn delete_keys(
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

pub(super) fn write_docs(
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

pub(super) fn u32_field(doc: &Doc, name: &str) -> EngineResult<u32> {
    native(doc.get_u32(name), "read numeric field")?.ok_or_else(|| corrupt("missing numeric field"))
}

pub(super) fn doc_key(doc: &Doc) -> EngineResult<&str> {
    doc.get_pk()
        .ok_or_else(|| corrupt("stored record has no primary key"))
}

pub(super) fn string_field(doc: &Doc, field: &str) -> EngineResult<String> {
    native(doc.get_string(field), "read stored field")?
        .ok_or_else(|| corrupt(format!("stored field {field} is missing")))
}

pub(super) fn corrupt(message: impl std::fmt::Display) -> EngineError {
    EngineError::storage_failure(message.to_string())
}
#[track_caller]
pub(super) fn native<T>(result: zvec_rust::Result<T>, operation: &str) -> EngineResult<T> {
    result.map_err(|error| classify_native(error, operation))
}

/// Maps one native failure onto the engine's typed contract.
///
/// The native library reports concurrent-iterator exclusion as a message rather
/// than a status code, so this is the single place that recognises it. Callers
/// retry a busy storage operation by looking at the error code, never at the
/// text.
fn classify_native(error: zvec_rust::Error, operation: &str) -> EngineError {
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

const ITERATOR_EXCLUSION: &str = "iterators are open";

/// Whether `error` is the retryable native iterator exclusion classified by
/// [`classify_native`] as `RESOURCE_BUSY`. This is the only store-visible
/// classification: callers retry or defer on this predicate, never on the
/// native message text.
pub(super) fn is_iterator_exclusion(error: &EngineError) -> bool {
    error.code() == EngineError::RESOURCE_BUSY
}

/// Read every distinct entity ID matching a scalar filter without a result cap.
pub(super) fn collect_entity_ids(
    collection: &Collection,
    filter: &str,
    validate: impl Fn(&Doc) -> EngineResult<()>,
) -> EngineResult<Vec<String>> {
    collect_string_ids(collection, filter, "entity_id", validate)
}

/// Read every distinct indexed string ID matching a scalar filter without a
/// result cap. Full batches split into open ranges so a retrieval limit cannot
/// silently omit records needed by replacement or deletion.
pub(super) fn collect_string_ids(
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

pub(super) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "\\'"))
}

#[cfg(test)]
mod tests {
    use super::{actionable_storage_error, is_jieba_dict_dir};

    #[test]
    fn checksum_failure_carries_a_rebuild_instruction() {
        let error = crate::EngineError::storage_failure("zvec open collection: Invalid checksum");
        let error = actionable_storage_error(error);
        let rendered = error.to_string();
        assert!(rendered.contains("Invalid checksum"));
        assert!(
            format!("{error:?}").contains("rebuild") || rendered.contains("rebuild"),
            "corrupt storage must explain the rebuild path: {error:?}"
        );
    }

    #[test]
    fn unrelated_storage_failure_is_unchanged() {
        let error = crate::EngineError::storage_failure("permission denied");
        let error = actionable_storage_error(error);
        assert!(!format!("{error:?}").contains("rebuild"));
    }

    #[test]
    fn dictionary_resolution_prefers_environment_then_home_then_executable() {
        let env_dir = tempfile::tempdir().expect("env dir");
        let home = tempfile::tempdir().expect("home dir");
        let exe = tempfile::tempdir().expect("exe dir");
        for dir in [env_dir.path(), home.path(), exe.path()] {
            std::fs::write(dir.join("jieba.dict.utf8"), b"dict").expect("write");
            std::fs::write(dir.join("hmm_model.utf8"), b"model").expect("write");
        }
        std::fs::create_dir_all(home.path().join("jieba_dict")).expect("home dict");
        for name in ["jieba.dict.utf8", "hmm_model.utf8"] {
            std::fs::copy(
                home.path().join(name),
                home.path().join("jieba_dict").join(name),
            )
            .expect("copy");
        }
        std::fs::create_dir_all(exe.path().join("data/jieba_dict")).expect("exe dict");
        for name in ["jieba.dict.utf8", "hmm_model.utf8"] {
            std::fs::copy(
                home.path().join("jieba_dict").join(name),
                exe.path().join("data/jieba_dict").join(name),
            )
            .expect("copy");
        }
        let resolved = super::resolve_jieba_dict_dir(
            Some(env_dir.path()),
            Some(home.path()),
            Some(&exe.path().join("zg")),
        );
        assert_eq!(resolved.as_deref(), Some(env_dir.path()));
        let resolved =
            super::resolve_jieba_dict_dir(None, Some(home.path()), Some(&exe.path().join("zg")));
        assert_eq!(resolved, Some(home.path().join("jieba_dict")));
        let resolved = super::resolve_jieba_dict_dir(None, None, Some(&exe.path().join("zg")));
        assert_eq!(resolved, Some(exe.path().join("data/jieba_dict")));
    }

    #[test]
    fn missing_optional_dictionary_uses_embedded_native_defaults() {
        assert_eq!(super::resolve_jieba_dict_dir(None, None, None), None);
    }

    #[test]
    fn persisted_dictionary_path_is_read_and_validated() {
        let collection = tempfile::tempdir().expect("collection");
        std::fs::write(
            collection.path().join("manifest.3"),
            b"text\x00\"jieba_dict_dir\":\"/tmp/dict\"\x00",
        )
        .expect("manifest");
        assert_eq!(
            super::persisted_jieba_dict_dir(collection.path()),
            Some(std::path::PathBuf::from("/tmp/dict"))
        );
        assert_eq!(
            super::persisted_jieba_dict_dir(&collection.path().join("missing")),
            None
        );
    }

    #[test]
    fn persisted_dictionary_uses_highest_manifest_and_json_escapes() {
        let collection = tempfile::tempdir().expect("collection");
        std::fs::write(
            collection.path().join("manifest.1"),
            b"text\x00\"jieba_dict_dir\":\"/old\"\x00",
        )
        .expect("old manifest");
        let path = std::path::PathBuf::from("/tmp/dict with \"quote\"");
        let encoded = serde_json::json!({ "jieba_dict_dir": path }).to_string();
        std::fs::write(
            collection.path().join("manifest.3"),
            format!("text\x00{encoded}\x00"),
        )
        .expect("new manifest");
        assert_eq!(
            super::persisted_jieba_dict_dir(collection.path()),
            Some(path)
        );
    }

    #[test]
    fn corruption_classification_is_specific() {
        assert!(super::is_corruption(
            "Index segments meta checksum is invalid"
        ));
        assert!(super::is_corruption("open collection: corrupt record"));
        assert!(!super::is_corruption("permission denied"));
        assert!(super::is_corruption(
            "open collection /w/.zvec-grep/index/fragments_bf8b: zvec error InternalError: Failed to open scalar indexer"
        ));
    }

    #[test]
    fn unusable_index_recognises_every_native_open_failure_shape() {
        assert!(super::is_unusable_index(
            "open collection /w/.zvec-grep/index/fragments_bf8b: zvec error InternalError: recovery idmap failed, path: /w/idmap.0"
        ));
        assert!(super::is_unusable_index(
            "open collection /w/.zvec-grep/index/fragments_bf8b: zvec error InternalError: Failed to open scalar indexer"
        ));
        assert!(super::is_unusable_index("open collection: corrupt record"));
        assert!(!super::is_unusable_index(
            "open collection /w: io error: permission denied"
        ));
        assert!(!super::is_unusable_index(
            "jieba_dict_dir does not contain jieba.dict.utf8"
        ));
        assert!(!super::is_corruption("jieba_dict_dir not configured"));
    }

    #[test]
    fn dictionary_directory_requires_both_files() {
        let directory = tempfile::tempdir().expect("temp dir");
        assert!(!is_jieba_dict_dir(directory.path()));
        std::fs::write(directory.path().join("jieba.dict.utf8"), b"dict").expect("write");
        assert!(!is_jieba_dict_dir(directory.path()));
        std::fs::write(directory.path().join("hmm_model.utf8"), b"model").expect("write");
        assert!(is_jieba_dict_dir(directory.path()));
    }
}
