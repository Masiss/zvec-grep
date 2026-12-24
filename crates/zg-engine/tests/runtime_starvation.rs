//! Does blocking work inside an indexing pass starve the rest of the runtime?
//!
//! F17 of the refactor audit states the hypothesis: preparation (decode,
//! tree-sitter extraction, hashing) and every native store call run inline on
//! tokio worker threads, so co-resident work in the same process waits. This
//! measures it directly instead of inferring it from a pass's wall clock: a
//! sampler keeps asking the runtime to wake it after 2 ms and records how late
//! the wake-up was, while an indexing pass runs in the same runtime.
//!
//! Late wake-ups *are* the starvation. The number is reported for the runtime
//! shape the daemon ships (one worker per core) and for a single worker, which
//! bounds the effect from above.

#[allow(dead_code)]
mod support;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use support::{EmbeddingServer, configure_remote_model, index_options};
use tempfile::tempdir;
use zg_engine::ZvecGrep;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Files generated so preparation has real work to block a worker with.
const FILES: usize = 240;
/// The sampler's own deadline; lateness is measured against this.
const SAMPLE_INTERVAL: Duration = Duration::from_millis(2);

fn write_workspace(root: &Path) -> TestResult {
    for index in 0..FILES {
        let directory = root.join(format!("Module{}", index % 12));
        fs::create_dir_all(&directory)?;
        let mut source = String::new();
        for member in 0..40 {
            source.push_str(&format!(
                "namespace Demo.Module{};\n\npublic sealed class Widget{member}\n{{\n    public string Name {{ get; set; }} = \"w{member}\";\n    public int Count(int a, int b) => a + b + {member};\n}}\n\n",
                index % 12
            ));
        }
        fs::write(directory.join(format!("Widget{index}.cs")), source)?;
    }
    Ok(())
}

#[derive(Debug, Default)]
#[allow(dead_code)] // Report fields: printed together rather than asserted one by one.
struct Wake {
    samples: usize,
    p50_us: u64,
    p99_us: u64,
    max_us: u64,
}

fn summarise(mut lateness: Vec<u64>, interval: Duration) -> Wake {
    lateness.sort_unstable();
    let pick = |fraction: f64| -> u64 {
        if lateness.is_empty() {
            return 0;
        }
        let index = ((lateness.len() as f64 - 1.0) * fraction).round() as usize;
        lateness[index].saturating_sub(interval.as_micros() as u64)
    };
    Wake {
        samples: lateness.len(),
        p50_us: pick(0.50),
        p99_us: pick(0.99),
        max_us: pick(1.0),
    }
}

/// Runs one indexing pass in a runtime of `workers` threads and reports how late
/// the runtime woke a 2 ms timer while the pass was running.
async fn measure(workers: usize) -> Result<Wake, Box<dyn std::error::Error>> {
    let server = EmbeddingServer::start()?;
    let workspace = tempdir()?;
    let root: PathBuf = workspace.path().to_path_buf();
    write_workspace(&root)?;
    configure_remote_model(&root, server.address)?;

    let engine = ZvecGrep::new();
    let stop = Arc::new(AtomicBool::new(false));
    let sampler = tokio::spawn({
        let stop = Arc::clone(&stop);
        async move {
            let mut lateness = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                let started = Instant::now();
                tokio::time::sleep(SAMPLE_INTERVAL).await;
                lateness.push(started.elapsed().as_micros() as u64);
            }
            lateness
        }
    });

    let index_root = root.clone();
    let index_engine = engine.clone();
    let pass = tokio::spawn(async move { index_engine.index(index_options(&index_root)).await });
    let result = pass.await??;
    stop.store(true, Ordering::Relaxed);
    let lateness = sampler.await?;
    assert_eq!(result.files_added, FILES, "the pass indexed the tree");
    let _ = workers;
    Ok(summarise(lateness, SAMPLE_INTERVAL))
}

#[test]
fn an_indexing_pass_does_not_starve_a_shipped_shape_runtime() -> TestResult {
    // One worker per core is what `zg`'s composition root builds.
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let wake = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .enable_all()
        .build()?
        .block_on(measure(workers))?;
    eprintln!("workers={workers} {wake:?}");
    // The pipeline blocks a worker for milliseconds at a time, not seconds: with
    // free workers the sampler still meets its deadline. A p99 above this means
    // co-resident latency has actually degraded.
    assert!(
        wake.p99_us < 250_000,
        "p99 wake-up lateness {}us at {workers} workers indicates starvation: {wake:?}",
        wake.p99_us
    );
    Ok(())
}

#[test]
fn one_worker_shows_how_much_a_blocked_worker_costs() -> TestResult {
    // The upper bound: a single worker cannot run the sampler while the pass is
    // inside a blocking section, so lateness is that section's duration.
    let wake = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?
        .block_on(measure(1))?;
    eprintln!("workers=1 {wake:?}");
    Ok(())
}

/// The same measurement on real workspaces: index one, query another, both in
/// one runtime, and report what each side saw.
///
/// Gated because it needs two real trees; the synthetic cases above are the
/// regression, this is the evidence for a decision.
///
/// ```
/// ZG_MEASURE_INDEX_ROOT=/home/masis/itc/HIS_EMR \
/// ZG_MEASURE_QUERY_ROOT=/home/masis/itc/Ricons \
/// ZG_MEASURE_QUERY='pdf export controller' \
/// ZG_MEASURE_MODEL_CACHE=/home/masis/.cache/zvec-grep/rag-cli-smoke-20261203/model-cache \
/// ZG_MEASURE_OUT=/tmp/co-resident.jsonl \
///   cargo test -p zg-engine --test runtime_starvation real_workspaces -- --ignored --nocapture
/// ```
#[test]
#[ignore = "needs two real indexed workspaces; see the doc comment"]
fn real_workspaces_co_resident() -> TestResult {
    use std::io::Write as _;

    let index_root = PathBuf::from(std::env::var("ZG_MEASURE_INDEX_ROOT")?);
    let query_root = PathBuf::from(std::env::var("ZG_MEASURE_QUERY_ROOT")?);
    let query = std::env::var("ZG_MEASURE_QUERY")?;
    // Optional single-route controls isolate fragment FTS/vector work for the
    // cold-query diagnostics. With no override, preserve the normal combined
    // query path.
    let route_mode = match std::env::var("ZG_MEASURE_ROUTE_MODE") {
        Ok(value) => match value.as_str() {
            "fts" => Some(zg_engine::api::context::options::ContextRouteMode::Fts),
            "vector" => Some(zg_engine::api::context::options::ContextRouteMode::Vector),
            other => return Err(format!("unknown ZG_MEASURE_ROUTE_MODE: {other}").into()),
        },
        Err(std::env::VarError::NotPresent) => None,
        Err(error) => return Err(Box::new(error)),
    };
    // Index-only or query-only runs exist so each side can be measured without
    // the other, which is what turns "co-resident" into a factor.
    let skip_index = std::env::var("ZG_MEASURE_SKIP_INDEX").is_ok();
    let skip_query = std::env::var("ZG_MEASURE_SKIP_QUERY").is_ok();
    let query_once = std::env::var("ZG_MEASURE_QUERY_ONCE").is_ok();
    let seconds: u64 = std::env::var("ZG_MEASURE_SECONDS")
        .ok()
        .and_then(|raw| raw.parse().ok())
        .unwrap_or(120);
    let model_cache = std::env::var("ZG_MEASURE_MODEL_CACHE")
        .ok()
        .map(PathBuf::from);
    let out = std::env::var("ZG_MEASURE_OUT").ok().map(PathBuf::from);
    let first_result_out = std::env::var("ZG_MEASURE_FIRST_RESULT_OUT")
        .ok()
        .map(PathBuf::from);

    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .enable_all()
        .build()?;
    let wake = runtime.block_on(async move {
        let engine = ZvecGrep::new();
        // The daemon turns this on; a CLI or a plain API user does not, so the
        // harness can measure both.
        if std::env::var("ZG_MEASURE_READ_CACHE").is_ok() {
            engine.enable_read_session_cache()?;
        }
        let stop = Arc::new(AtomicBool::new(false));

        let sampler = tokio::spawn({
            let stop = Arc::clone(&stop);
            async move {
                let mut lateness = Vec::new();
                while !stop.load(Ordering::Relaxed) {
                    let started = Instant::now();
                    tokio::time::sleep(SAMPLE_INTERVAL).await;
                    lateness.push(started.elapsed().as_micros() as u64);
                }
                lateness
            }
        });

        // A second workspace answers real queries throughout, which is the
        // co-resident work the audit worried about.
        let querier = tokio::spawn({
            let engine = engine.clone();
            let stop = Arc::clone(&stop);
            let query = query.clone();
            async move {
                let mut latencies = Vec::new();
                let mut first_result_error: Option<std::io::Error> = None;
                if skip_query {
                    return (latencies, first_result_error);
                }
                while !stop.load(Ordering::Relaxed) {
                    let options = zg_engine::api::context::ContextOptions {
                        query: route_mode.is_none().then(|| query.clone()),
                        routes: route_mode
                            .map(|mode| {
                                vec![zg_engine::api::context::options::ContextRoute {
                                    mode,
                                    query: query.clone(),
                                }]
                            })
                            .unwrap_or_default(),
                        root: Some(query_root.clone()),
                        // The default asks the query path to check disk
                        // freshness; `ZG_MEASURE_NO_REFRESH` measures the same
                        // query without that obligation.
                        refresh: std::env::var("ZG_MEASURE_NO_REFRESH")
                            .ok()
                            .map(|_| zg_engine::api::context::options::RefreshPolicy::Off),
                        auto_update: std::env::var("ZG_MEASURE_NO_REFRESH").is_err(),
                        ..Default::default()
                    };
                    let started = Instant::now();
                    let outcome = engine.context(options).await;
                    let elapsed = started.elapsed().as_micros() as u64;
                    if latencies.is_empty()
                        && let Ok(result) = &outcome
                    {
                        if let Some(path) = first_result_out.as_ref() {
                            let write_result = serde_json::to_vec(&result.items)
                                .map_err(std::io::Error::other)
                                .and_then(|json| fs::write(path, json));
                            if let Err(error) = write_result {
                                first_result_error = Some(error);
                            }
                        }
                        let mut timings: Vec<String> = result
                            .diagnostics
                            .timings
                            .iter()
                            .map(|entry| {
                                format!(
                                    "{}={:.0}ms",
                                    entry.name,
                                    entry.duration_micros as f64 / 1e3
                                )
                            })
                            .collect();
                        timings.sort();
                        eprintln!(
                            "first query {:.2}s timings {}",
                            elapsed as f64 / 1e6,
                            timings.join(" ")
                        );
                    }
                    latencies.push((elapsed, outcome.map(|r| r.items.len()).unwrap_or(0)));
                    if query_once {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                (latencies, first_result_error)
            }
        });

        let mut result = zg_engine::api::index::result::IndexResult::default();
        let pass_wall;
        if skip_index {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            pass_wall = Duration::from_secs(seconds);
        } else {
            let mut options = index_options(&index_root);
            options.rebuild = true;
            if let Some(path) = std::env::var_os("ZG_MEASURE_IGNORE_FILE") {
                options.scan.ignore_files = Some(vec![PathBuf::from(path)]);
            }
            options.model_cache = model_cache.clone();
            options.runtime_model_cache = model_cache;
            let started = Instant::now();
            result = engine.index(options).await?;
            pass_wall = started.elapsed();
        }
        stop.store(true, Ordering::Relaxed);

        let lateness = sampler.await?;
        let (queries, first_result_error) = querier.await?;
        if let Some(error) = first_result_error {
            return Err(error.into());
        }
        let wake = summarise(lateness, SAMPLE_INTERVAL);
        let mut query_us: Vec<u64> = queries.iter().map(|(us, _)| *us).collect();
        query_us.sort_unstable();
        let pick = |fraction: f64| -> u64 {
            if query_us.is_empty() {
                return 0;
            }
            let index = ((query_us.len() as f64 - 1.0) * fraction).round() as usize;
            query_us[index]
        };
        let empty = queries.iter().filter(|(_, hits)| *hits == 0).count();
        let mut timings = result.timings.clone();
        timings.sort_by_key(|entry| std::cmp::Reverse(entry.duration_micros));
        let top: Vec<String> = timings
            .iter()
            .take(12)
            .map(|entry| {
                format!(
                    "{}={:.1}s/{}",
                    entry.name,
                    entry.duration_micros as f64 / 1e6,
                    entry.count.unwrap_or(0)
                )
            })
            .collect();
        eprintln!("timings {}", top.join(" "));
        eprintln!(
            "workers={workers} pass={:?} files={} entities={} \
             queries={} p50={}us p99={}us max={}us empty={empty} wake={wake:?}",
            pass_wall,
            result.files_added + result.files_modified,
            result.entities_created,
            query_us.len(),
            pick(0.50),
            pick(0.99),
            pick(1.0),
        );
        if let Some(path) = out {
            let mut file = fs::File::create(path)?;
            for (us, hits) in &queries {
                writeln!(file, "{{\"query_us\":{us},\"hits\":{hits}}}")?;
            }
        }
        if let Some(path) = std::env::var_os("ZG_MEASURE_PROFILE_OUT") {
            fs::write(path, serde_json::to_vec_pretty(&result)?)?;
        }
        Ok::<Wake, Box<dyn std::error::Error>>(wake)
    })?;
    assert!(
        wake.p99_us < 250_000,
        "p99 lateness {}us: {wake:?}",
        wake.p99_us
    );
    Ok(())
}
