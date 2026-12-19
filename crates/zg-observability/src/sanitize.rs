//! Observability payload sanitization (extracted from lib.rs).

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::Path,
};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::{Capture, WRITE_LOCK, prune, resource};

pub(super) fn sanitize(value: Value, capture: Capture, parent_key: Option<&str>) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, value) in map {
                // Raw route/prompt queries must never be stored, even in full
                // capture; research lineage keeps only their digest.
                if key.eq_ignore_ascii_case("thinking") {
                    continue;
                }
                if ["query", "query_text", "raw_query"]
                    .iter()
                    .any(|candidate| key.eq_ignore_ascii_case(candidate))
                {
                    let digest = match &value {
                        Value::String(text) => format!("sha256:{}", short_hash(text)),
                        _ => "sha256:unavailable".to_owned(),
                    };
                    out.insert(key, Value::String(digest));
                    continue;
                }
                if is_secret_key(&key) && capture != Capture::Full {
                    continue;
                }
                if capture == Capture::Metadata
                    && is_free_text_key(&key)
                    && matches!(value, Value::String(_))
                {
                    continue;
                }
                out.insert(key.clone(), sanitize(value, capture, Some(&key)));
            }
            Value::Object(out)
        }
        Value::Array(values) => Value::Array(
            values
                .into_iter()
                .map(|value| sanitize(value, capture, parent_key))
                .collect(),
        ),
        Value::String(text) => {
            // Redacted mode keeps shape and length but replaces free text with a
            // digest; short enum-like fields remain readable for diagnosis.
            if capture == Capture::Redacted
                && !parent_key.is_some_and(|key| is_enum_like_key(key) || is_opaque_key(key))
                && !text.is_empty()
            {
                return Value::String(format!("sha256:{}", short_hash(&text)));
            }
            if text.len() > 512 {
                let digest = hash(&text);
                let mut end = 512;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                Value::String(format!("{}…sha256:{}", &text[..end], &digest[..16]))
            } else {
                Value::String(text)
            }
        }
        other => other,
    }
}

pub(super) fn is_opaque_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.ends_with("_id")
        || lower.ends_with("_sha256")
        || lower.ends_with("_hash")
        || lower.ends_with("_generation")
        || lower == "error_code"
        || lower == "evidence_ids"
}

pub(super) fn is_free_text_key(key: &str) -> bool {
    [
        "detail",
        "progress_detail",
        "message",
        "hint",
        "output",
        "args",
        "text",
    ]
    .contains(&key.to_ascii_lowercase().as_str())
}

pub(super) fn is_enum_like_key(key: &str) -> bool {
    [
        "mode",
        "capture",
        "event",
        "state",
        "reason",
        "source",
        "coverage",
        "freshness",
        "refresh",
        "refresh_policy",
        "matched_by",
        "selection_reason",
        "phase",
        "outcome",
        "sample_kind",
        "comm",
        "join_kind",
        "verdict",
    ]
    .contains(&key.to_ascii_lowercase().as_str())
}

pub(super) fn is_secret_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    let broad = [
        "token",
        "api_key",
        "apikey",
        "authorization",
        "password",
        "secret",
    ];
    let exact = [
        "query",
        "query_text",
        "raw_query",
        "prompt",
        "thinking",
        "answer_text",
    ];
    broad.iter().any(|needle| lower.contains(needle)) || exact.contains(&lower.as_str())
}

pub(super) fn insert_opt(map: &mut Map<String, Value>, key: &str, value: Option<&str>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), Value::String(value.to_owned()));
    }
}

/// Stable pseudonymous hash for local correlation without storing raw text.
#[must_use]
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[must_use]
pub fn hash(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    let hex = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in hasher.finalize() {
        out.push(hex[(byte >> 4) as usize] as char);
        out.push(hex[(byte & 0x0f) as usize] as char);
    }
    out
}

#[must_use]
pub fn short_hash(value: &str) -> String {
    hash(value)[..16].to_owned()
}

#[must_use]
pub fn source_identity(root: &Path) -> String {
    short_hash(&root.to_string_lossy())
}

#[must_use]
pub fn evidence_id(
    root_id: &str,
    relative_path: &str,
    range: &str,
    content: &str,
    generation: &str,
) -> String {
    short_hash(&format!(
        "{root_id}\0{relative_path}\0{range}\0{}\0{generation}",
        hash(content)
    ))
}

/// Prefer the manifest storage generation; fall back to a stable path hash.
pub fn index_generation(root: &Path) -> String {
    let manifest = root.join(".zvec-grep").join("manifest.json");
    if let Ok(content) = fs::read_to_string(manifest)
        && let Ok(value) = serde_json::from_str::<Value>(&content)
        && let Some(generation) = value.get("storageGeneration").and_then(Value::as_str)
    {
        return generation.to_owned();
    }
    short_hash(&root.join(".zvec-grep").join("index").to_string_lossy())
}

/// Prune all local streams; called by `zg --observability`.
///
/// # Errors
/// Returns directory read or removal errors.
pub fn maintain(home: &Path) -> Result<(), Box<dyn Error>> {
    let _guard = WRITE_LOCK
        .lock()
        .map_err(|_| "observability lock poisoned")?;
    for stream in ["runtime", "retrieval", "investigation", "research"] {
        let dir = home.join(stream);
        if dir.is_dir() {
            prune(&dir)?;
        }
    }
    Ok(())
}

/// Cheap resource snapshot at phase boundaries; never sampled per file/token.
#[must_use]
pub fn resource_sample() -> Option<Value> {
    resource::sample()
}

/// Summarize local event files without loading them into memory twice.
///
/// # Errors
/// Returns filesystem errors from reading local event streams.
pub fn summary(home: &Path) -> Result<Value, Box<dyn Error>> {
    let mut streams = Map::new();
    for stream in ["runtime", "retrieval", "investigation", "research"] {
        let dir = home.join(stream);
        let mut events = BTreeMap::new();
        let mut total = 0usize;
        let mut files = 0usize;
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() || !path.to_string_lossy().contains(".jsonl") {
                    continue;
                }
                files += 1;
                let content = fs::read_to_string(&path).unwrap_or_default();
                for line in content.lines() {
                    let Ok(value) = serde_json::from_str::<Value>(line) else {
                        continue;
                    };
                    let Some(name) = value.get("event").and_then(Value::as_str) else {
                        continue;
                    };
                    *events.entry(name.to_owned()).or_insert(0usize) += 1;
                    total += 1;
                }
            }
        }
        streams.insert(
            stream.to_owned(),
            json!({"files": files, "events": total, "by_event": events}),
        );
    }
    Ok(Value::Object(streams))
}

