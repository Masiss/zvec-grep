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
/// native boundary instead of re-lowering per helper. Legacy collection-open
/// failures still arrive as generic `InternalError` text. Lazy forward-store
/// integrity failures use `FailedPrecondition`, which the iterator wrapper
/// exposes only as C API error code 5; generic iterator error code 8 stays an
/// environmental or operational failure.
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
    if is_corruption_lowered(&message)
        || message.contains("document iterator failed with error code 5")
    {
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

mod open;
pub(super) use open::*;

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
        assert!(super::is_unusable_index(
            "zvec error FailedPrecondition: document iterator failed with error code 5"
        ));
        assert!(!super::is_unusable_index(
            "zvec error InternalError: document iterator failed with error code 8"
        ));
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
