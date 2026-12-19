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
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
    write_record("zg-index-resource-v1", event, details, process_snapshot);
}

pub(crate) fn enabled() -> bool {
    PROFILE_FILE.get_or_init(open_profile_file).is_some()
}

/// Record only event metadata. Sample process resources outside the hot path.
pub(crate) fn checkpoint(event: &str, details: Value) {
    write_record("zg-index-resource-v2", event, details, Map::new);
}

fn write_record(
    schema: &str,
    event: &str,
    details: Value,
    process: impl FnOnce() -> Map<String, Value>,
) {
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

    let record = json!({
        "schema": schema,
        "event": event,
        "pid": std::process::id(),
        "elapsed_us": elapsed_us,
        "timestamp_unix_ms": timestamp_unix_ms,
        "details": details,
        "process": Value::Object(process()),
    });
    let mut file = crate::utils::lock_mutex(&file);
    if serde_json::to_writer(&mut *file, &record).is_ok() && file.write_all(b"\n").is_ok() {
        let _ = file.flush();
    }
    // Diagnostics must never turn a successful or recoverable index into a
    // failure. The run wrapper can detect a missing/incomplete profile.
}

fn process_cpu_ticks() -> Value {
    let Ok(stat) = std::fs::read_to_string("/proc/self/stat") else {
        return Value::Null;
    };
    let Some((_, fields)) = stat.rsplit_once(')') else {
        return Value::Null;
    };
    let mut fields = fields.split_whitespace();
    // After the parenthesized command name, field 3 is first; utime/stime
    // are fields 14/15. The group stat accounts for all threads in this process.
    let user_ticks = fields.nth(11).and_then(|value| value.parse::<u64>().ok());
    let system_ticks = fields.next().and_then(|value| value.parse::<u64>().ok());
    json!({"user_ticks": user_ticks, "system_ticks": system_ticks})
}

fn process_snapshot() -> Map<String, Value> {
    let mut process = Map::new();
    process.insert(
        "status".to_owned(),
        read_proc_fields("/proc/self/status", STATUS_FIELDS),
    );
    process.insert(
        "io".to_owned(),
        read_proc_fields("/proc/self/io", IO_FIELDS),
    );
    process.insert("cpu_ticks".to_owned(), process_cpu_ticks());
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
    process.insert(
        "smaps_rollup".to_owned(),
        read_proc_fields("/proc/self/smaps_rollup", SMAPS_FIELDS),
    );
    process.insert("mappings".to_owned(), mapping_categories());
    process
}

/// The same clock as the Linux native spans, for matching their intervals.
pub(crate) fn monotonic_ns() -> Option<u128> {
    #[cfg(target_os = "linux")]
    {
        clock_duration(rustix::time::ClockId::Monotonic).map(|time| time.as_nanos())
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

pub(crate) fn thread_cpu_time() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    {
        clock_duration(rustix::time::ClockId::ThreadCPUTime)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
fn clock_duration(id: rustix::time::ClockId) -> Option<Duration> {
    let time = rustix::time::clock_gettime(id);
    Some(Duration::new(
        u64::try_from(time.tv_sec).ok()?,
        u32::try_from(time.tv_nsec).ok()?,
    ))
}

pub(crate) struct WriteTiming {
    wall: Duration,
    cpu: Option<Duration>,
    calls: usize,
}

impl WriteTiming {
    pub(crate) fn new() -> Self {
        Self {
            wall: Duration::ZERO,
            cpu: cfg!(target_os = "linux").then_some(Duration::ZERO),
            calls: 0,
        }
    }

    pub(crate) fn measure<T>(&mut self, enabled: bool, write: impl FnOnce() -> T) -> T {
        if !enabled {
            return write();
        }
        let started = Instant::now();
        let cpu_started = thread_cpu_time();
        let result = write();
        let cpu = thread_cpu_time()
            .zip(cpu_started)
            .and_then(|(end, start)| end.checked_sub(start));
        self.wall += started.elapsed();
        self.cpu = self.cpu.zip(cpu).map(|(total, elapsed)| total + elapsed);
        self.calls += 1;
        result
    }

    pub(crate) fn details(&self) -> Value {
        json!({
            "wall_us": self.wall.as_micros(),
            "thread_cpu_us": self.cpu.map(|cpu| cpu.as_micros()),
            "calls": self.calls,
        })
    }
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

/// Resident bytes per mapping category, from `/proc/self/smaps`.
///
/// `smaps_rollup` answers "how much is resident"; this answers "resident where",
/// which is the question a native store's own residency cannot be asked any
/// other way: the C library exposes rows and physical sizes, not pages.
fn mapping_categories() -> Value {
    let Ok(contents) = std::fs::read_to_string("/proc/self/smaps") else {
        return Value::Null;
    };
    let mut totals: std::collections::BTreeMap<&'static str, u64> =
        std::collections::BTreeMap::new();
    let mut category: Option<&'static str> = None;
    for line in contents.lines() {
        if !line.starts_with(|c: char| c.is_ascii_hexdigit()) || !line.contains('-') {
            // Inside a VMA block: take its Rss, then stop caring about the rest.
            if let Some(value) = line.strip_prefix("Rss:")
                && let Some(rest) = category
                && let Some(kib) = value
                    .split_whitespace()
                    .next()
                    .and_then(|raw| raw.parse::<u64>().ok())
            {
                *totals.entry(rest).or_default() += kib;
            }
            continue;
        }
        category = Some(classify_mapping(line));
    }
    let mut out = Map::new();
    for (name, kib) in totals {
        out.insert(name.to_owned(), Value::from(kib * 1024));
    }
    Value::Object(out)
}

/// Names the owner of one `/proc/self/maps` header line.
fn classify_mapping(line: &str) -> &'static str {
    let path = line.split_whitespace().nth(5).unwrap_or_default();
    if path.starts_with('[') {
        return if path.starts_with("[heap]") || path.starts_with("[stack]") {
            "anonymous"
        } else {
            "kernel"
        };
    }
    if path.is_empty() {
        return "anonymous";
    }
    if path.contains("/.zvec-grep/") || path.starts_with(".zvec-grep/") {
        return "native_index";
    }
    if path.contains("/model-cache/") || path.ends_with(".gguf") || path.ends_with(".safetensors") {
        return "model";
    }
    if path.ends_with(".so")
        || path.contains(".so.")
        || path.contains("/deps/")
        || path.contains("/release/")
        || path.contains("/debug/")
    {
        return "code";
    }
    "file"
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

#[cfg(test)]
mod mapping_tests {
    use super::{classify_mapping, mapping_categories};

    #[test]
    fn a_native_segment_mapping_belongs_to_the_store() {
        assert_eq!(
            classify_mapping(
                "7f00-7f01 rw-s 00000000 08:01 1234 /home/masis/itc/Ricons/.zvec-grep/index/seg-1"
            ),
            "native_index"
        );
    }

    #[test]
    fn model_weights_are_not_counted_as_store_or_code() {
        assert_eq!(
            classify_mapping(
                "7f00-7f01 r--p 00000000 08:01 99 /home/masis/.cache/zvec-grep/x/model-cache/model2vec/m.gguf"
            ),
            "model"
        );
    }

    #[test]
    fn anonymous_and_kernel_mappings_are_kept_apart() {
        assert_eq!(
            classify_mapping("7f00-7f01 rw-p 00000000 00:00 0 [heap]"),
            "anonymous"
        );
        assert_eq!(
            classify_mapping("7f00-7f01 rw-p 00000000 00:00 0 "),
            "anonymous"
        );
        assert_eq!(
            classify_mapping("7f00-7f01 r--p 00000000 00:00 0 [vvar]"),
            "kernel"
        );
    }

    #[test]
    fn the_live_process_reports_some_residency() {
        let categories = mapping_categories();
        let total: u64 = categories
            .as_object()
            .map(|map| map.values().filter_map(serde_json::Value::as_u64).sum())
            .unwrap_or_default();
        assert!(total > 0, "a running process maps something: {categories}");
    }
}
