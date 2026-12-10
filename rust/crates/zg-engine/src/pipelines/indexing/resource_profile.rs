//! Opt-in Linux process-resource snapshots for indexing diagnostics.
//!
//! Set `ZG_INDEX_RESOURCE_PROFILE` to an absolute JSONL path to record stage
//! snapshots. This is best-effort and does not affect indexing success.

use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value, json};

static PROFILE_FILE: OnceLock<Option<Mutex<File>>> = OnceLock::new();
static PROFILE_START: OnceLock<Instant> = OnceLock::new();
static OPERATION_SEQUENCE: AtomicU64 = AtomicU64::new(1);

const STATUS_FIELDS: &[&str] = &[
    "VmRSS", "VmHWM", "VmSwap", "RssAnon", "RssFile", "RssShmem", "Threads",
];
const SMAPS_FIELDS: &[&str] = &[
    "Rss",
    "Pss",
    "Pss_Anon",
    "Pss_File",
    "Pss_Shmem",
    "Shared_Clean",
    "Shared_Dirty",
    "Private_Clean",
    "Private_Dirty",
    "Anonymous",
    "AnonHugePages",
    "Swap",
    "SwapPss",
];
const IO_FIELDS: &[&str] = &[
    "rchar",
    "wchar",
    "syscr",
    "syscw",
    "read_bytes",
    "write_bytes",
    "cancelled_write_bytes",
];

/// Allocate a process-unique ID for matching start/end diagnostic events.
pub(crate) fn next_operation_id() -> u64 {
    OPERATION_SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

/// Record a full RSS/PSS, mapping-category, swap, and process-I/O snapshot.
pub(crate) fn snapshot(event: &str, details: Value) {
    record(event, details, true);
}

/// Record a lightweight RSS/status and `/proc/self/io` checkpoint.
/// Useful around frequent native batch writes without rescanning all VMAs.
pub(crate) fn io_checkpoint(event: &str, details: Value) {
    record(event, details, false);
}

fn record(event: &str, details: Value, include_smaps: bool) {
    let file = PROFILE_FILE.get_or_init(open_profile_file);
    let Some(file) = file else {
        return;
    };

    let elapsed_us = PROFILE_START
        .get_or_init(Instant::now)
        .elapsed()
        .as_micros();
    let timestamp_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default();

    let mut process = Map::new();
    process.insert(
        "status".to_owned(),
        read_proc_fields("/proc/self/status", STATUS_FIELDS),
    );
    process.insert(
        "io".to_owned(),
        read_proc_fields("/proc/self/io", IO_FIELDS),
    );
    // The allocator's own view: `RssAnon` cannot separate memory the run still
    // needs from memory it freed and the allocator kept.
    if let Some(stats) = zg_zvec_fp16::allocator_stats() {
        process.insert(
            "allocator".to_owned(),
            json!({
                "in_use_bytes": stats.in_use_bytes,
                "free_retained_bytes": stats.free_retained_bytes,
                "mmap_bytes": stats.mmap_bytes,
                "keep_cost_bytes": stats.keep_cost_bytes,
                "arena_bytes": stats.arena_bytes,
            }),
        );
    }
    if include_smaps {
        process.insert(
            "smaps_rollup".to_owned(),
            read_proc_fields("/proc/self/smaps_rollup", SMAPS_FIELDS),
        );
    }

    let record = json!({
        "schema": "zg-index-resource-v1",
        "event": event,
        "pid": std::process::id(),
        "elapsed_us": elapsed_us,
        "timestamp_unix_ms": timestamp_unix_ms,
        "details": details,
        "process": Value::Object(process),
    });
    let mut file = file
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if serde_json::to_writer(&mut *file, &record).is_ok() && file.write_all(b"\n").is_ok() {
        let _ = file.flush();
    }
    // Diagnostics must never turn a successful or recoverable index into a
    // failure. The run wrapper can detect a missing/incomplete profile.
}

fn open_profile_file() -> Option<Mutex<File>> {
    let path = std::env::var_os("ZG_INDEX_RESOURCE_PROFILE")?;
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        eprintln!("ZG_INDEX_RESOURCE_PROFILE must be an absolute path; profiling disabled");
        return None;
    }
    match OpenOptions::new().create(true).append(true).open(&path) {
        Ok(file) => Some(Mutex::new(file)),
        Err(error) => {
            eprintln!(
                "cannot open ZG_INDEX_RESOURCE_PROFILE {}: {error}; profiling disabled",
                path.display()
            );
            None
        }
    }
}

fn read_proc_fields(path: &str, fields: &[&str]) -> Value {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return Value::Null;
    };
    let mut values = Map::new();
    for line in contents.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if !fields.contains(&key) {
            continue;
        }
        let number = value
            .split_whitespace()
            .next()
            .and_then(|raw| raw.parse::<u64>().ok());
        if let Some(number) = number {
            values.insert(key.to_owned(), Value::from(number));
        }
    }
    Value::Object(values)
}

#[cfg(test)]
mod tests {
    use super::read_proc_fields;

    #[test]
    fn parses_selected_proc_fields_and_ignores_unrequested_fields() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("status");
        std::fs::write(
            &path,
            "VmRSS: 1024 kB\nVmSwap: 12 kB\nName: zg\nmalformed\n",
        )
        .expect("write fixture");
        let value = read_proc_fields(path.to_str().expect("UTF-8 path"), &["VmRSS", "VmSwap"]);
        assert_eq!(value["VmRSS"], 1024);
        assert_eq!(value["VmSwap"], 12);
        assert!(value.get("Name").is_none());
    }

    #[test]
    fn missing_proc_file_is_reported_as_null_not_a_failure() {
        let value = read_proc_fields("/no/such/proc-file", &["VmRSS"]);
        assert!(value.is_null());
    }
}
