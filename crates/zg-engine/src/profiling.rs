//! Opt-in profiling receipts. Span durations are inclusive wall-clock elapsed time;
//! exclusive time is intentionally not reported because overlapping child spans
//! cannot be subtracted correctly without complete parent/child accounting.
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufWriter, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread,
    time::Instant,
};
const DEFAULT_CAPACITY: usize = 1024;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileMode {
    Off,
    Summary,
    Detailed,
}
#[derive(Clone, Debug, Serialize)]
pub struct ReceiptMetadata {
    pub build: serde_json::Value,
    pub workload: serde_json::Value,
    pub environment: serde_json::Value,
}
#[derive(Debug, Serialize)]
#[serde(tag = "record", rename_all = "snake_case")]
enum Record {
    Header {
        schema_version: u32,
        metadata: ReceiptMetadata,
    },
    Event {
        operation_id: String,
        span_id: u64,
        parent_span_id: Option<u64>,
        name: String,
        start_ns: u128,
        end_ns: u128,
        duration_ns: u128,
        inclusive_wall_ns: Option<u128>,
        semantics: &'static str,
        count: u64,
    },
    Counter {
        operation_id: String,
        name: String,
        value: u64,
    },
    ResourceSample {
        operation_id: String,
        phase: &'static str,
        rss_bytes: Option<u64>,
        user_cpu_ticks: Option<u64>,
        system_cpu_ticks: Option<u64>,
        minor_faults: Option<u64>,
        major_faults: Option<u64>,
        syscr: Option<u64>,
        syscw: Option<u64>,
        read_bytes: Option<u64>,
        write_bytes: Option<u64>,
        cancelled_write_bytes: Option<u64>,
    },
    Summary {
        operation_id: String,
        name: String,
        count: u64,
        total_duration_ns: u128,
        min_duration_ns: u128,
        max_duration_ns: u128,
        mean_duration_ns: u128,
        inclusive_wall_ns: Option<u128>,
        p50_duration_ns: Option<u128>,
        p95_duration_ns: Option<u128>,
        semantics: &'static str,
    },
}
const HISTOGRAM_BUCKETS: usize = 129;
struct Distribution {
    count: u64,
    total: u128,
    min: u128,
    max: u128,
    // Fixed logarithmic histogram: bucket 0 is zero; buckets 1..=128 cover
    // powers of two, with the reported percentile equal to the bucket's upper bound.
    buckets: [u64; HISTOGRAM_BUCKETS],
    // Union of wall-clock intervals for this name: the honest inclusive
    // wall time is max(end) - min(start), not the sum of durations, which
    // double-counts nested or overlapping spans.
    window_start: Option<u128>,
    window_end: u128,
}
impl Default for Distribution {
    fn default() -> Self {
        Self {
            count: 0,
            total: 0,
            min: 0,
            max: 0,
            buckets: [0; HISTOGRAM_BUCKETS],
            window_start: None,
            window_end: 0,
        }
    }
}
impl Distribution {
    fn add(&mut self, v: u128) {
        self.count += 1;
        self.total += v;
        self.min = if self.count == 1 { v } else { self.min.min(v) };
        self.max = self.max.max(v);
        let bucket = if v == 0 {
            0
        } else {
            (128 - v.leading_zeros() as usize).min(HISTOGRAM_BUCKETS - 1)
        };
        self.buckets[bucket] += 1;
    }

    fn add_wall(&mut self, start_ns: u128, end_ns: u128, duration_ns: u128) {
        self.add(duration_ns);
        self.window_start = Some(
            self.window_start
                .map_or(start_ns, |existing| existing.min(start_ns)),
        );
        self.window_end = self.window_end.max(end_ns);
    }

    fn add_accumulated(&mut self, total: u128, count: u64) {
        if count == 0 {
            return;
        }
        self.count += count;
        self.total += total;
        self.min = if self.count == count {
            total
        } else {
            self.min.min(total)
        };
        self.max = self.max.max(total);
    }

    fn percentile(&self, numerator: u64, denominator: u64) -> Option<u128> {
        let rank = (self.count * numerator).div_ceil(denominator).max(1);
        let mut cumulative = 0;
        for (bucket, count) in self.buckets.iter().enumerate() {
            cumulative += count;
            if cumulative >= rank {
                return Some(match bucket {
                    0 => 0,
                    128 => u128::MAX,
                    _ => (1u128 << bucket) - 1,
                });
            }
        }
        Some(self.max)
    }
}
fn write_record(out: &mut BufWriter<File>, r: &Record) {
    if serde_json::to_writer(&mut *out, r).is_ok() {
        let _ = out.write_all(b"\n");
    }
}
fn metadata(workload: serde_json::Value) -> ReceiptMetadata {
    ReceiptMetadata {
        build: serde_json::json!({
            "package": env!("CARGO_PKG_NAME"),
            "version": env!("CARGO_PKG_VERSION"),
            "commit": option_env!("ZG_GIT_COMMIT"),
            "dirty": option_env!("ZG_GIT_DIRTY")
        }),
        workload,
        environment: serde_json::json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "process_id": std::process::id(),
            "run_id": std::env::var("ZG_PROFILE_RUN_ID").ok()
        }),
    }
}
/// Bounded nonblocking producer; serialization and disk I/O happen on its writer thread.
pub struct Profiler {
    mode: ProfileMode,
    operation_id: String,
    receipt_path: Option<PathBuf>,
    tx: Option<SyncSender<Record>>,
    writer: Option<thread::JoinHandle<()>>,
    next: AtomicU64,
    resource_sampled: AtomicBool,
    dropped: std::sync::Arc<AtomicU64>,
    origin: Instant,
}
fn receipt_path(prefix: &std::path::Path, operation_id: &str) -> PathBuf {
    let filename = prefix.file_name().unwrap_or_default().to_string_lossy();
    prefix.with_file_name(format!("{filename}.{operation_id}.jsonl"))
}
fn next_operation_id(operation_name: &str) -> String {
    static NEXT_OPERATION_ID: AtomicU64 = AtomicU64::new(1);
    format!(
        "{}-{}",
        operation_name,
        NEXT_OPERATION_ID.fetch_add(1, Ordering::Relaxed)
    )
}
impl Drop for Profiler {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}
impl Profiler {
    /// `ZG_PROFILE_PATH` is a filename prefix; each operation writes a sibling
    /// `<prefix>.<operation_id>.jsonl` receipt.
    pub fn from_env(operation_name: &str, workload: serde_json::Value) -> Option<Self> {
        let mode = match std::env::var("ZG_PROFILE_MODE").ok().as_deref() {
            Some("summary") => ProfileMode::Summary,
            Some("detailed") => ProfileMode::Detailed,
            _ => ProfileMode::Off,
        };
        let path = std::env::var_os("ZG_PROFILE_PATH").map(PathBuf::from);
        match (mode, path) {
            (ProfileMode::Off, _) | (_, None) => None,
            (m, Some(p)) => {
                let operation_id = next_operation_id(operation_name);
                Self::open(
                    m,
                    operation_id.clone(),
                    receipt_path(&p, &operation_id),
                    metadata(workload),
                    DEFAULT_CAPACITY,
                )
                .ok()
            }
        }
    }
    pub fn open(
        mode: ProfileMode,
        operation_id: impl Into<String>,
        path: PathBuf,
        metadata: ReceiptMetadata,
        capacity: usize,
    ) -> std::io::Result<Self> {
        let operation_id = operation_id.into();
        let origin = Instant::now();
        if mode == ProfileMode::Off {
            return Ok(Self {
                mode,
                operation_id,
                receipt_path: None,
                tx: None,
                writer: None,
                next: AtomicU64::new(1),
                resource_sampled: AtomicBool::new(false),
                dropped: std::sync::Arc::new(AtomicU64::new(0)),
                origin,
            });
        }
        let file = File::create(&path)?;
        let (tx, rx) = mpsc::sync_channel(capacity.max(1));
        let dropped = std::sync::Arc::new(AtomicU64::new(0));
        let writer_dropped = dropped.clone();
        let counter_operation_id = operation_id.clone();
        let writer = thread::Builder::new()
            .name("zg-profile-writer".into())
            .spawn(move || {
                let mut out = BufWriter::new(file);
                write_record(
                    &mut out,
                    &Record::Header {
                        schema_version: 1,
                        metadata,
                    },
                );
                let mut agg: BTreeMap<(String, String), Distribution> = BTreeMap::new();
                for r in rx {
                    match &r {
                        Record::Event {
                            operation_id,
                            name,
                            start_ns,
                            end_ns,
                            duration_ns,
                            semantics,
                            count,
                            ..
                        } => {
                            if mode == ProfileMode::Summary {
                                // A zero-count accumulated import (an engine
                                // timing that never accumulated) must not create
                                // an empty distribution: its summary would
                                // divide by zero and kill this writer thread.
                                if *semantics != "accumulated" || *count > 0 {
                                    let distribution = agg
                                        .entry((
                                            operation_id.clone(),
                                            format!("{}|{}", name, semantics),
                                        ))
                                        .or_default();
                                    if *semantics == "accumulated" {
                                        distribution.add_accumulated(*duration_ns, *count);
                                    } else {
                                        distribution.add_wall(*start_ns, *end_ns, *duration_ns);
                                    }
                                }
                            } else {
                                write_record(&mut out, &r)
                            }
                        }
                        _ => write_record(&mut out, &r),
                    }
                }
                write_record(
                    &mut out,
                    &Record::Counter {
                        operation_id: counter_operation_id,
                        name: "profiler.dropped_events".into(),
                        value: writer_dropped.load(Ordering::Relaxed),
                    },
                );
                for ((operation_id, key), d) in agg {
                    if d.count == 0 {
                        continue;
                    }
                    let (name, semantics) = key.split_once('|').unwrap_or((&key, "wall"));
                    let semantics = if semantics == "accumulated" {
                        "accumulated"
                    } else {
                        "wall"
                    };
                    // Accumulated imports carry only (total, count): there is
                    // no per-sample distribution, so min/max would just echo
                    // the running total. Report the mean in their place.
                    let mean_duration_ns = d.total / d.count as u128;
                    let (min_duration_ns, max_duration_ns) = if semantics == "accumulated" {
                        (mean_duration_ns, mean_duration_ns)
                    } else {
                        (d.min, d.max)
                    };
                    write_record(
                        &mut out,
                        &Record::Summary {
                            operation_id,
                            name: name.to_owned(),
                            count: d.count,
                            total_duration_ns: d.total,
                            min_duration_ns,
                            max_duration_ns,
                            mean_duration_ns,
                            inclusive_wall_ns: if semantics == "wall" {
                                d.window_start.map(|start| d.window_end - start)
                            } else {
                                None
                            },
                            p50_duration_ns: if semantics == "wall" {
                                d.percentile(50, 100)
                            } else {
                                None
                            },
                            p95_duration_ns: if semantics == "wall" {
                                d.percentile(95, 100)
                            } else {
                                None
                            },
                            semantics,
                        },
                    )
                }
                let _ = out.flush();
            })?;
        Ok(Self {
            mode,
            operation_id,
            receipt_path: Some(path),
            tx: Some(tx),
            writer: Some(writer),
            next: AtomicU64::new(1),
            resource_sampled: AtomicBool::new(false),
            dropped,
            origin,
        })
    }
    /// Path of this profiler's receipt, or `None` when profiling is off.
    pub fn receipt_path(&self) -> Option<&std::path::Path> {
        self.receipt_path.as_deref()
    }
    pub fn start(&self, name: impl Into<String>, parent_span_id: Option<u64>) -> Span<'_> {
        let start_ns = if self.mode == ProfileMode::Off {
            0
        } else {
            self.origin.elapsed().as_nanos()
        };
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let sample_resources = self.mode != ProfileMode::Off
            && self
                .resource_sampled
                .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok();
        if sample_resources {
            self.resource_sample("start");
        }
        Span {
            profiler: self,
            id,
            parent: parent_span_id,
            name: name.into(),
            start_ns,
            started: (self.mode != ProfileMode::Off).then(Instant::now),
            sample_resources,
        }
    }
    pub fn counter(&self, name: impl Into<String>, value: u64) {
        self.send(Record::Counter {
            operation_id: self.operation_id.clone(),
            name: name.into(),
            value,
        })
    }
    /// Import an already accumulated timing without fabricating a wall-clock span.
    pub fn record_accumulated(
        &self,
        name: impl Into<String>,
        duration: std::time::Duration,
        count: u64,
    ) {
        self.send(Record::Event {
            operation_id: self.operation_id.clone(),
            span_id: self.next.fetch_add(1, Ordering::Relaxed),
            parent_span_id: None,
            name: name.into(),
            start_ns: 0,
            end_ns: duration.as_nanos(),
            duration_ns: duration.as_nanos(),
            inclusive_wall_ns: None,
            semantics: "accumulated",
            count,
        });
    }
    pub fn dropped_events(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
    /// Record a lightweight process-resource snapshot at a named phase boundary.
    /// This is a no-op when profiling is disabled.
    pub fn sample_resources(&self, phase: &'static str) {
        if self.mode != ProfileMode::Off {
            self.resource_sample(phase);
        }
    }
    fn resource_sample(&self, phase: &'static str) {
        let (
            rss_bytes,
            user_cpu_ticks,
            system_cpu_ticks,
            minor_faults,
            major_faults,
            syscr,
            syscw,
            read_bytes,
            write_bytes,
            cancelled_write_bytes,
        ) = process_resources();
        self.send(Record::ResourceSample {
            operation_id: self.operation_id.clone(),
            phase,
            rss_bytes,
            user_cpu_ticks,
            system_cpu_ticks,
            minor_faults,
            major_faults,
            syscr,
            syscw,
            read_bytes,
            write_bytes,
            cancelled_write_bytes,
        });
    }
    fn send(&self, r: Record) {
        if let Some(tx) = &self.tx {
            if matches!(
                tx.try_send(r),
                Err(TrySendError::Full(_) | TrySendError::Disconnected(_))
            ) {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}
#[cfg(target_os = "linux")]
fn process_resources() -> (
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
) {
    let rss_bytes = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|line| {
                let value = line
                    .strip_prefix("VmRSS:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()?;
                Some(value.saturating_mul(1024))
            })
        });
    let (user, system, minor_faults, major_faults) = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|s| {
            // comm is parenthesized and may contain spaces or ')' characters; fields after
            // its final ')' begin at proc stat field 3 (state).
            let fields: Vec<_> = s.rsplit_once(')')?.1.split_whitespace().collect();
            Some((
                fields.get(11)?.parse().ok()?,
                fields.get(12)?.parse().ok()?,
                fields.get(7)?.parse().ok()?,
                fields.get(9)?.parse().ok()?,
            ))
        })
        .map_or((None, None, None, None), |(u, s, min, maj)| {
            (Some(u), Some(s), Some(min), Some(maj))
        });
    let io = std::fs::read_to_string("/proc/self/io").ok();
    let io_value = |key: &str| {
        io.as_deref().and_then(|contents| {
            contents.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                if name == key {
                    value.trim().parse::<u64>().ok()
                } else {
                    None
                }
            })
        })
    };
    (
        rss_bytes,
        user,
        system,
        minor_faults,
        major_faults,
        io_value("syscr"),
        io_value("syscw"),
        io_value("read_bytes"),
        io_value("write_bytes"),
        io_value("cancelled_write_bytes"),
    )
}
#[cfg(not(target_os = "linux"))]
fn process_resources() -> (
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
) {
    (None, None, None, None, None, None, None, None, None, None)
}
pub struct Span<'a> {
    profiler: &'a Profiler,
    id: u64,
    parent: Option<u64>,
    name: String,
    start_ns: u128,
    started: Option<Instant>,
    sample_resources: bool,
}
impl Span<'_> {
    pub fn id(&self) -> u64 {
        self.id
    }
}
impl Drop for Span<'_> {
    fn drop(&mut self) {
        if let Some(started) = self.started {
            if self.sample_resources {
                self.profiler.resource_sample("end");
            }
            let duration = started.elapsed().as_nanos();
            self.profiler.send(Record::Event {
                operation_id: self.profiler.operation_id.clone(),
                span_id: self.id,
                parent_span_id: self.parent,
                name: self.name.clone(),
                start_ns: self.start_ns,
                end_ns: self.start_ns + duration,
                duration_ns: duration,
                inclusive_wall_ns: Some(duration),
                semantics: "wall",
                count: 1,
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn meta() -> ReceiptMetadata {
        metadata(serde_json::json!({"case":"probe"}))
    }
    fn read_receipt_until(path: &std::path::Path, predicate: impl Fn(&str) -> bool) -> String {
        for _ in 0..100 {
            if let Ok(contents) = fs::read_to_string(path) {
                if predicate(&contents) {
                    return contents;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!(
            "profiling writer did not finish receipt: {}",
            path.display()
        );
    }
    #[test]
    fn generated_operation_ids_are_distinct_and_keep_name() {
        let first = next_operation_id("search");
        let second = next_operation_id("search");
        assert_ne!(first, second);
        assert!(first.starts_with("search-"));
        assert!(second.starts_with("search-"));
    }

    #[test]
    fn operation_ids_write_distinct_receipt_files() {
        let d = tempfile::tempdir().expect("profiling test");
        let prefix = d.path().join("profile");
        let paths = ["search-1", "search-2"].map(|id| receipt_path(&prefix, id));
        assert_ne!(paths[0], paths[1]);
        for (id, path) in ["search-1", "search-2"].into_iter().zip(&paths) {
            let profiler = Profiler::open(ProfileMode::Detailed, id, path.clone(), meta(), 8)
                .expect("profiling test");
            profiler.counter("persisted", 1);
            drop(profiler);
        }
        for (id, path) in ["search-1", "search-2"].into_iter().zip(paths) {
            let contents = read_receipt_until(&path, |s| s.contains("persisted"));
            assert!(contents.contains(&format!("\"operation_id\":\"{id}\"")));
        }
    }

    #[test]
    fn detailed_and_summary_receipts() {
        for mode in [ProfileMode::Detailed, ProfileMode::Summary] {
            let d = tempfile::tempdir().expect("profiling test");
            let path = d.path().join("receipt.jsonl");
            let p = Profiler::open(mode, "op", path.clone(), meta(), 64).expect("profiling test");
            let parent = p.start("parent", None);
            let id = parent.id();
            p.sample_resources("after_recall");
            drop(p.start("child", Some(id)));
            // Pipeline probes may omit parent IDs. They must not each trigger
            // another pair of process-wide /proc resource reads.
            drop(p.start("unparented-stage-a", None));
            drop(p.start("unparented-stage-b", None));
            drop(parent);
            drop(p);
            let contents = read_receipt_until(&path, |s| s.contains("resource_sample"));
            let rows: Vec<serde_json::Value> = contents
                .lines()
                .map(|s| serde_json::from_str(s).expect("profiling test"))
                .collect();
            assert_eq!(rows[0]["schema_version"], 1);
            let samples: Vec<_> = rows
                .iter()
                .filter(|r| r["record"] == "resource_sample")
                .collect();
            assert_eq!(samples.len(), 3);
            assert_eq!(samples[0]["phase"], "start");
            assert_eq!(samples[1]["phase"], "after_recall");
            assert_eq!(samples[2]["phase"], "end");
            for sample in samples {
                assert!(sample["rss_bytes"].is_number() || sample["rss_bytes"].is_null());
                assert!(sample["user_cpu_ticks"].is_number() || sample["user_cpu_ticks"].is_null());
                assert!(
                    sample["system_cpu_ticks"].is_number() || sample["system_cpu_ticks"].is_null()
                );
                for field in [
                    "minor_faults",
                    "major_faults",
                    "syscr",
                    "syscw",
                    "read_bytes",
                    "write_bytes",
                    "cancelled_write_bytes",
                ] {
                    assert!(sample.get(field).is_some());
                    assert!(sample[field].is_number() || sample[field].is_null());
                }
            }
            if mode == ProfileMode::Detailed {
                let e = rows
                    .iter()
                    .find(|r| r["record"] == "event")
                    .expect("profiling test");
                assert!(
                    e["end_ns"].as_u64().expect("profiling test")
                        >= e["start_ns"].as_u64().expect("profiling test")
                );
                assert_eq!(e["parent_span_id"], id);
            } else {
                let summaries: Vec<_> = rows.iter().filter(|r| r["record"] == "summary").collect();
                assert_eq!(
                    summaries
                        .iter()
                        .map(|s| s["count"].as_u64().expect("profiling test"))
                        .sum::<u64>(),
                    4
                );
                assert!(
                    summaries
                        .iter()
                        .any(|s| s["max_duration_ns"].as_u64().expect("profiling test") > 0)
                );
            }
        }
    }
    #[test]
    fn completed_spans_are_flushed_when_operation_returns_error() {
        let d = tempfile::tempdir().expect("profiling test");
        let path = d.path().join("failed-operation.jsonl");
        let profiler = Profiler::open(ProfileMode::Detailed, "failed", path.clone(), meta(), 64)
            .expect("profiling test");
        let result: Result<(), &'static str> = (|| {
            let _span = profiler.start("index_prepare_parse_extract", None);
            Err("simulated indexing failure")
        })();
        assert_eq!(result, Err("simulated indexing failure"));
        drop(profiler);
        let contents = read_receipt_until(&path, |s| s.contains("index_prepare_parse_extract"));
        let rows: Vec<serde_json::Value> = contents
            .lines()
            .map(|line| serde_json::from_str(line).expect("profiling test"))
            .collect();
        assert!(rows.iter().any(|row| {
            row["record"] == "event" && row["name"] == "index_prepare_parse_extract"
        }));
        assert!(
            rows.iter().any(|row| {
                row["record"] == "counter" && row["name"] == "profiler.dropped_events"
            })
        );
    }

    #[test]
    fn imported_accumulated_timing_preserves_exact_values_and_semantics() {
        for mode in [ProfileMode::Detailed, ProfileMode::Summary] {
            let d = tempfile::tempdir().expect("profiling test");
            let path = d.path().join("timing.jsonl");
            let p = Profiler::open(mode, "op", path.clone(), meta(), 8).expect("profiling test");
            p.record_accumulated("index", std::time::Duration::from_nanos(1234), 7);
            drop(p);
            let contents = fs::read_to_string(&path).expect("profiling test");
            let rows: Vec<serde_json::Value> = contents
                .lines()
                .map(|s| serde_json::from_str(s).expect("profiling test"))
                .collect();
            let row = rows
                .iter()
                .find(|r| {
                    r["record"]
                        == if mode == ProfileMode::Detailed {
                            "event"
                        } else {
                            "summary"
                        }
                })
                .expect("profiling test");
            assert_eq!(row["semantics"], "accumulated");
            assert_eq!(row["count"], 7);
            if mode == ProfileMode::Detailed {
                assert_eq!(row["duration_ns"], 1234);
                assert!(row["inclusive_wall_ns"].is_null());
                assert_eq!(row["end_ns"], 1234);
            } else {
                assert_eq!(row["total_duration_ns"], 1234);
                assert!(row["inclusive_wall_ns"].is_null());
                assert_eq!(row["count"], 7);
                assert_eq!(row["mean_duration_ns"], 176);
                assert_eq!(row["min_duration_ns"], 176);
                assert_eq!(row["max_duration_ns"], 176);
                assert!(row["p50_duration_ns"].is_null());
                assert!(row["p95_duration_ns"].is_null());
            }
        }
    }

    #[test]
    fn summary_fixture_matches_machine_readable_schema() {
        let rows: Vec<serde_json::Value> =
            include_str!("../tests/fixtures/profiling-summary.jsonl")
                .lines()
                .map(|line| serde_json::from_str(line).expect("profiling test"))
                .collect();
        assert_eq!(rows[0]["record"], "header");
        let summary = rows
            .iter()
            .find(|r| r["record"] == "summary")
            .expect("profiling test");
        for field in [
            "total_duration_ns",
            "min_duration_ns",
            "max_duration_ns",
            "mean_duration_ns",
            "inclusive_wall_ns",
            "p50_duration_ns",
            "p95_duration_ns",
            "semantics",
        ] {
            assert!(summary.get(field).is_some());
        }
        let resources: Vec<_> = rows
            .iter()
            .filter(|r| r["record"] == "resource_sample")
            .collect();
        assert_eq!(resources.len(), 2);
        for resource in resources {
            assert!(resource.get("rss_bytes").is_some());
            assert!(resource.get("user_cpu_ticks").is_some());
            assert!(resource.get("system_cpu_ticks").is_some());
            for field in [
                "minor_faults",
                "major_faults",
                "syscr",
                "syscw",
                "read_bytes",
                "write_bytes",
                "cancelled_write_bytes",
            ] {
                assert!(resource.get(field).is_some());
            }
        }
    }

    #[test]
    fn histogram_percentiles_are_bounded_logarithmic_nanosecond_upper_bounds() {
        let mut d = Distribution::default();
        for value in 1..=100 {
            d.add(value);
        }
        assert_eq!(d.percentile(50, 100), Some(63));
        assert_eq!(d.percentile(95, 100), Some(127));
        assert_eq!(d.count, 100);
    }

    #[test]
    fn drop_flushes_dropped_counter_and_summary() {
        let d = tempfile::tempdir().expect("profiling test");
        let path = d.path().join("drop.jsonl");
        let p = Profiler::open(ProfileMode::Summary, "op", path.clone(), meta(), 1)
            .expect("profiling test");
        for _ in 0..100_000 {
            p.record_accumulated("work", std::time::Duration::from_nanos(1), 1);
        }
        let dropped = p.dropped_events();
        assert!(dropped > 0, "capacity-1 queue should saturate");
        drop(p);
        let contents = fs::read_to_string(path).expect("profiling test");
        let rows: Vec<serde_json::Value> = contents
            .lines()
            .map(|line| serde_json::from_str(line).expect("profiling test"))
            .collect();
        assert!(rows.iter().any(|row| row["record"] == "summary"));
        assert!(
            rows.iter()
                .any(|row| row["name"] == "profiler.dropped_events" && row["value"] == dropped)
        );
    }

    #[test]
    fn wall_summary_inclusive_time_is_the_union_not_the_sum() {
        let d = tempfile::tempdir().expect("profiling test");
        let path = d.path().join("union.jsonl");
        let p = Profiler::open(ProfileMode::Summary, "op", path.clone(), meta(), 64)
            .expect("profiling test");
        drop(p.start("stage", None));
        std::thread::sleep(std::time::Duration::from_millis(5));
        drop(p.start("stage", None));
        drop(p);
        let contents = fs::read_to_string(&path).expect("profiling test");
        let rows: Vec<serde_json::Value> = contents
            .lines()
            .map(|line| serde_json::from_str(line).expect("profiling test"))
            .collect();
        let summary = rows
            .iter()
            .find(|r| r["record"] == "summary" && r["name"] == "stage")
            .expect("profiling test");
        assert_eq!(summary["count"], 2);
        assert!(
            summary["inclusive_wall_ns"]
                .as_u64()
                .expect("profiling test")
                > summary["total_duration_ns"]
                    .as_u64()
                    .expect("profiling test"),
            "union must exceed the sum of durations by the idle gap: {summary}"
        );
    }

    #[test]
    fn zero_count_accumulated_import_does_not_poison_the_summary_writer() {
        let d = tempfile::tempdir().expect("profiling test");
        let path = d.path().join("zero.jsonl");
        let p = Profiler::open(ProfileMode::Summary, "op", path.clone(), meta(), 64)
            .expect("profiling test");
        // Alphabetical order guarantees the empty distribution is visited
        // first if one is ever created for it again.
        p.record_accumulated("aaa_zero", std::time::Duration::ZERO, 0);
        p.record_accumulated("zzz_real", std::time::Duration::from_micros(5), 3);
        drop(p);
        let contents = fs::read_to_string(&path).expect("profiling test");
        let rows: Vec<serde_json::Value> = contents
            .lines()
            .map(|line| serde_json::from_str(line).expect("profiling test"))
            .collect();
        let summary = rows
            .iter()
            .find(|r| r["record"] == "summary" && r["name"] == "zzz_real")
            .expect("profiling test");
        assert_eq!(summary["count"], 3);
        assert_eq!(summary["total_duration_ns"], 5000);
    }

    #[test]
    fn off_emits_nothing() {
        let d = tempfile::tempdir().expect("profiling test");
        let path = d.path().join("r");
        let p = Profiler::open(ProfileMode::Off, "op", path.clone(), meta(), 4)
            .expect("profiling test");
        drop(p.start("x", None));
        drop(p);
        assert!(!path.exists());
    }
}
