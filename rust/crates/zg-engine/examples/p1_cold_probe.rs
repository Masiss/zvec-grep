//! Temporary paired incremental-index harness for the frozen Ricons edit set.
use std::{env, fs, path::PathBuf, time::Instant};

use serde_json::json;
use zg_engine::{
    ZvecGrep,
    api::index::{
        IndexOptions,
        options::{Device, EmbeddingModelSpec},
        progress::{IndexProgressPhase, IndexProgressReporter},
    },
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let root = PathBuf::from(
        args.next()
            .ok_or("usage: profile_ricons_incremental ROOT OUT CONCURRENCY")?,
    );
    let out = PathBuf::from(
        args.next()
            .ok_or("usage: profile_ricons_incremental ROOT OUT CONCURRENCY")?,
    );
    let concurrency: usize = args
        .next()
        .ok_or("usage: profile_ricons_incremental ROOT OUT CONCURRENCY")?
        .parse()?;
    let reuse_disabled = env::var("ZVEC_GREP_DISABLE_EMBEDDING_REUSE").as_deref() == Ok("1");
    let started = Instant::now();
    let engine = ZvecGrep::new();
    let progress = IndexProgressReporter::new(|event| {
        let indexed = event.files_indexed.unwrap_or_default();
        if indexed % 100 == 0 || event.phase != IndexProgressPhase::Indexing {
            eprintln!(
                "progress phase={:?} indexed={}/{} failed={} detail={:?}",
                event.phase,
                indexed,
                event.files_total.unwrap_or_default(),
                event.files_failed.unwrap_or_default(),
                event.detail,
            );
        }
    });
    let result = engine
        .index(IndexOptions {
            root: Some(root.clone()),
            rebuild: true,
            embedding_concurrency: Some(concurrency),
            on_progress: Some(progress),
            embedding: Some(EmbeddingModelSpec {
                reference: "local/potion-code-16m-v2".into(),
                revision: None,
                cache_dir: Some(PathBuf::from(
                    "/home/masis/.cache/zvec-grep/rag-cli-smoke-20261203/model-cache",
                )),
                endpoint: None,
                device: Device::Cpu,
            }),
            ..IndexOptions::default()
        })
        .await?;
    let evidence = json!({
        "schema": "ricons-incremental-profile-v1",
        "root": root,
        "wall_ms": started.elapsed().as_millis(),
        "embedding_concurrency": concurrency,
        "rebuild": true,
        "reuse_disabled": reuse_disabled,
        "result": result,
        "proc_status_at_end": fs::read_to_string("/proc/self/status").ok(),
    });
    fs::write(&out, serde_json::to_vec_pretty(&evidence)?)?;
    println!("{}", serde_json::to_string_pretty(&evidence)?);
    engine.close();
    Ok(())
}
