//! Fixed-workload FTS/vector latency probe for the segment-cap sweep.
//!
//! ```text
//! cap_sweep_query --root DIR --queries FILE --model-cache DIR --out FILE
//!   [--warmup N] [--repetitions N]
//! ```

use std::{collections::BTreeMap, fs, path::PathBuf, time::Instant};

use serde::Deserialize;
use serde_json::json;
use zg_engine::{
    ZvecGrep,
    api::context::{
        ContextOptions,
        options::{ContextRoute, ContextRouteMode},
    },
};

#[derive(Deserialize)]
struct QuerySet {
    version: u32,
    limit: usize,
    queries: Vec<Query>,
}

#[derive(Deserialize)]
struct Query {
    id: String,
    text: String,
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p * sorted.len() as f64).ceil().max(1.0) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut root = None;
    let mut queries = None;
    let mut model_cache = None;
    let mut out = None;
    let mut warmup = 5usize;
    let mut repetitions = 20usize;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => root = args.next().map(PathBuf::from),
            "--queries" => queries = args.next().map(PathBuf::from),
            "--model-cache" => model_cache = args.next().map(PathBuf::from),
            "--out" => out = args.next().map(PathBuf::from),
            "--warmup" => warmup = args.next().expect("warmup").parse()?,
            "--repetitions" => repetitions = args.next().expect("repetitions").parse()?,
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    let root = root.ok_or("--root is required")?;
    let queries_path = queries.ok_or("--queries is required")?;
    let model_cache = model_cache.ok_or("--model-cache is required")?;
    let out = out.ok_or("--out is required")?;
    let query_set: QuerySet = serde_json::from_slice(&fs::read(&queries_path)?)?;
    if query_set.queries.is_empty() || repetitions == 0 {
        return Err("query set and repetitions must be non-empty".into());
    }

    let engine = ZvecGrep::new();
    let mut route_results = BTreeMap::new();
    for (route_name, route_mode) in [
        ("fts", ContextRouteMode::Fts),
        ("vector", ContextRouteMode::Vector),
    ] {
        let mut warmup_calls = 0usize;
        for _ in 0..warmup {
            for query in &query_set.queries {
                let _ = search(
                    &engine,
                    &root,
                    &model_cache,
                    query,
                    route_mode,
                    query_set.limit,
                )
                .await?;
                warmup_calls += 1;
            }
        }

        let mut samples_ms = Vec::with_capacity(query_set.queries.len() * repetitions);
        let mut per_query: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        let mut result_counts: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut canonical_results: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
        for repetition in 0..repetitions {
            for query in &query_set.queries {
                let started = Instant::now();
                let result = search(
                    &engine,
                    &root,
                    &model_cache,
                    query,
                    route_mode,
                    query_set.limit,
                )
                .await?;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                samples_ms.push(elapsed_ms);
                per_query
                    .entry(query.id.clone())
                    .or_default()
                    .push(elapsed_ms);
                result_counts
                    .entry(query.id.clone())
                    .or_default()
                    .push(result.items.len());
                if repetition == 0 {
                    canonical_results.insert(
                        query.id.clone(),
                        result
                            .items
                            .iter()
                            .map(|item| {
                                json!({
                                    "path": item.relative_path,
                                    "range": format!("{:?}", item.range),
                                    "kind": format!("{:?}", item.kind),
                                    "matched_by": format!("{:?}", item.matched_by),
                                    "score": item.score,
                                })
                            })
                            .collect(),
                    );
                }
            }
        }
        let mut sorted = samples_ms.clone();
        sorted.sort_by(f64::total_cmp);
        let per_query_summary = per_query
            .into_iter()
            .map(|(id, mut values)| {
                values.sort_by(f64::total_cmp);
                let counts = result_counts.remove(&id).unwrap_or_default();
                let results = canonical_results.remove(&id).unwrap_or_default();
                (
                    id,
                    json!({
                        "n": values.len(),
                        "p50_ms": percentile(&values, 0.50),
                        "p95_ms": percentile(&values, 0.95),
                        "p99_ms": percentile(&values, 0.99),
                        "max_ms": values.last().copied().unwrap_or_default(),
                        "mean_items": if counts.is_empty() { 0.0 } else { counts.iter().sum::<usize>() as f64 / counts.len() as f64 },
                        "first_measured_top_k": results,
                    }),
                )
            })
            .collect::<BTreeMap<_, _>>();
        route_results.insert(
            route_name,
            json!({
                "warmup_calls": warmup_calls,
                "measured_calls": samples_ms.len(),
                "p50_ms": percentile(&sorted, 0.50),
                "p95_ms": percentile(&sorted, 0.95),
                "p99_ms": percentile(&sorted, 0.99),
                "max_ms": sorted.last().copied().unwrap_or_default(),
                "per_query": per_query_summary,
            }),
        );
    }
    engine.close();
    let evidence = json!({
        "query_set_version": query_set.version,
        "query_set_path": queries_path,
        "query_count": query_set.queries.len(),
        "limit": query_set.limit,
        "warmup_repetitions_per_query": warmup,
        "measured_repetitions_per_query": repetitions,
        "root": root,
        "model_cache": model_cache,
        "allow_remote": false,
        "routes": route_results,
    });
    fs::write(&out, serde_json::to_vec_pretty(&evidence)?)?;
    println!("{}", serde_json::to_string_pretty(&evidence)?);
    Ok(())
}

async fn search(
    engine: &ZvecGrep,
    root: &std::path::Path,
    model_cache: &std::path::Path,
    query: &Query,
    mode: ContextRouteMode,
    limit: usize,
) -> Result<zg_engine::api::context::ContextResult, Box<dyn std::error::Error>> {
    Ok(engine
        .context(ContextOptions {
            root: Some(root.to_owned()),
            routes: vec![ContextRoute {
                mode,
                query: query.text.clone(),
            }],
            fuse: false,
            auto_update: false,
            allow_remote: false,
            limit: Some(limit),
            model_cache: Some(model_cache.to_owned()),
            ..ContextOptions::default()
        })
        .await?)
}
