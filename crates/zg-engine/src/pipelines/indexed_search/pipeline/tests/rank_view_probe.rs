//! Ignored, process-isolated probe for the B1 full-hit versus compact-rank path.
//!
//! Run the same test binary with `ZVEC_RANK_VIEW_PROBE_MODE=prepare`, `full`,
//! and `compact`. The full/compact modes reopen one read-only synthetic index
//! and emit a result hash plus the measured load/rank/hydration interval.

use std::{collections::HashMap, fs, hint::black_box, path::PathBuf, time::Instant};

use crate::{
    domain::{
        ByteRange, Content, Entity, EntityFragment, EntityId, FileId, FileIndexStatus, FileRecord,
        FileSnapshot, FragmentId, Range, SourcePath,
        model::{EmbeddingMetric, EmbeddingModelInfo, ModelInfo},
    },
    pipelines::indexed_search::{pipeline, ranking},
    storage::{
        IndexStore,
        types::{StorageSearchHit, WorkspaceIndexStorageOptions},
    },
};

const ENTITY_COUNT: usize = 307;
const CONTENT_BYTES: usize = 1024 * 1024;
const RANK_LIMIT: usize = 10;
const DATASET_VERSION: &str = "b1-rank-view-synthetic-v1";
const FTS_HITS: usize = 200;
const VECTOR_START: usize = 107;

#[derive(serde::Serialize, serde::Deserialize)]
struct ProbeHit {
    document_id: String,
    entity_id: String,
    file_id: u32,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ProbeManifest {
    version: String,
    entity_count: usize,
    content_bytes_each: usize,
    source_file_count: usize,
    fts_hits: usize,
    vector_start: usize,
    rank_limit: usize,
    hits: Vec<ProbeHit>,
}

#[test]
#[ignore = "explicit B1 synthetic RSS/latency probe; see the research receipt"]
fn rank_view_memory_probe() {
    match std::env::var("ZVEC_RANK_VIEW_PROBE_MODE").as_deref() {
        Ok("prepare") => prepare_fixture(),
        Ok("full") => run_probe(false),
        Ok("compact") => run_probe(true),
        other => panic!("set ZVEC_RANK_VIEW_PROBE_MODE to prepare/full/compact, got {other:?}"),
    }
}

fn fixture_root() -> PathBuf {
    PathBuf::from(
        std::env::var_os("ZVEC_RANK_VIEW_FIXTURE")
            .expect("set ZVEC_RANK_VIEW_FIXTURE to a task-specific workspace .tmp path"),
    )
}

fn model() -> EmbeddingModelInfo {
    EmbeddingModelInfo::new(
        ModelInfo::new(
            "fixture",
            "fixture",
            [
                crate::domain::ContentKind::Text,
                crate::domain::ContentKind::Code,
                crate::domain::ContentKind::Image,
            ],
            3,
        )
        .expect("model info"),
        3,
        EmbeddingMetric::Cosine,
        None,
        None,
    )
    .expect("embedding model")
}

fn prepare_fixture() {
    let root = fixture_root();
    fs::create_dir(&root)
        .expect("create new fixture root; refusing to overwrite an existing fixture");
    let store = IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: root.join("index"),
        embeddings: vec![model()],
    })
    .expect("create synthetic index");
    let mut manifest = Vec::with_capacity(ENTITY_COUNT);
    for file_number in 1..=4 {
        let relative_path = format!("src/synthetic/module-{file_number}.rs");
        let relative_path_buf = PathBuf::from(&relative_path);
        let file_id = store
            .resolve_file_ids(std::slice::from_ref(&relative_path_buf))
            .expect("reserve synthetic file ID")[0];
        let entities_in_file = (ENTITY_COUNT + 4 - file_number as usize) / 4;
        let source = FileRecord::new(
            file_id,
            SourcePath::new(&relative_path).expect("source path"),
            FileSnapshot {
                size_bytes: (entities_in_file * CONTENT_BYTES) as u64,
                modified_epoch_ms: Some(u64::from(file_id.get())),
                content_hash: Some(crate::utils::sha256(
                    format!("{DATASET_VERSION}:{relative_path}:{entities_in_file}:{CONTENT_BYTES}")
                        .as_bytes(),
                )),
            },
            FileIndexStatus::Indexed {
                indexed_epoch_ms: u64::from(file_id.get()),
                entity_count: entities_in_file as u64,
            },
        )
        .expect("source file record");
        let mut entities = Vec::new();
        let mut entries = Vec::new();
        for entity_index in (file_number as usize - 1..ENTITY_COUNT).step_by(4) {
            let prefix = format!("entity-{entity_index:04}-");
            let text = format!("{prefix}{}", "x".repeat(CONTENT_BYTES - prefix.len()));
            let content = Content::Text(text);
            let entity_id = EntityId::new(source.id(), &content, Range::Full).expect("entity id");
            let fragment = EntityFragment {
                id: FragmentId::new(&entity_id, 0),
                range: Range::Byte(ByteRange::new(0, 1).expect("fragment range")),
            };
            entities.push(
                Entity::new(
                    entity_id.clone(),
                    source.id(),
                    Range::Full,
                    content,
                    None,
                    vec![fragment.clone()],
                )
                .expect("entity"),
            );
            entries.push(crate::storage::types::IndexedFragment {
                model: "fixture/fixture".to_owned(),
                entity_id: entity_id.clone(),
                fragment_id: fragment.id.clone(),
                input_fingerprint: crate::utils::sha256_hex(fragment.id.as_str().as_bytes()),
                vector: vec![0.0, 1.0, 0.0],
                vector_reused: false,
            });
            manifest.push(ProbeHit {
                document_id: fragment.id.as_str().to_owned(),
                entity_id: entity_id.as_str().to_owned(),
                file_id: source.id().get(),
            });
        }
        store
            .replace_file(&source, &entities, &entries)
            .expect("write synthetic file");
    }
    assert_eq!(manifest.len(), ENTITY_COUNT);
    drop(store);
    let dataset = ProbeManifest {
        version: DATASET_VERSION.to_owned(),
        entity_count: ENTITY_COUNT,
        content_bytes_each: CONTENT_BYTES,
        source_file_count: 4,
        fts_hits: FTS_HITS,
        vector_start: VECTOR_START,
        rank_limit: RANK_LIMIT,
        hits: manifest,
    };
    fs::write(
        root.join("manifest.json"),
        serde_json::to_vec_pretty(&dataset).expect("serialize frozen dataset manifest"),
    )
    .expect("write frozen dataset manifest");
    println!(
        "fixture_entities={ENTITY_COUNT} content_bytes_each={CONTENT_BYTES} \
         entity_payload_bytes~{} index={}",
        ENTITY_COUNT * CONTENT_BYTES,
        root.join("index").display(),
    );
}

fn run_probe(compact: bool) {
    let root = fixture_root();
    let dataset: ProbeManifest = serde_json::from_slice(
        &fs::read(root.join("manifest.json")).expect("read frozen dataset manifest"),
    )
    .expect("parse frozen dataset manifest");
    assert_eq!(dataset.version, DATASET_VERSION);
    assert_eq!(dataset.entity_count, ENTITY_COUNT);
    assert_eq!(dataset.content_bytes_each, CONTENT_BYTES);
    assert_eq!(dataset.source_file_count, 4);
    assert_eq!(dataset.fts_hits, FTS_HITS);
    assert_eq!(dataset.vector_start, VECTOR_START);
    assert_eq!(dataset.rank_limit, RANK_LIMIT);
    let manifest = dataset.hits;
    assert_eq!(manifest.len(), ENTITY_COUNT);
    let store = IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
        storage_path: root.join("index"),
    })
    .expect("open synthetic index read-only");
    let fts_hits = build_hits(&manifest, pipeline::SearchRouteMode::Fts);
    let vector_hits = build_hits(&manifest, pipeline::SearchRouteMode::Vector);
    let fts_route = pipeline::ResolvedSearchRoute {
        id: "synthetic-fts".to_owned(),
        mode: pipeline::SearchRouteMode::Fts,
        query: "synthetic".to_owned(),
    };
    let vector_route = pipeline::ResolvedSearchRoute {
        id: "synthetic-vector".to_owned(),
        mode: pipeline::SearchRouteMode::Vector,
        query: "synthetic".to_owned(),
    };
    let mut candidates = HashMap::new();
    pipeline::add_recall_hits(&mut candidates, &fts_hits[..FTS_HITS], &fts_route)
        .expect("add synthetic FTS candidates");
    pipeline::add_recall_hits(&mut candidates, &vector_hits[VECTOR_START..], &vector_route)
        .expect("add synthetic vector candidates");
    let fused = pipeline::fuse_candidates(candidates);
    assert_eq!(fused.len(), ENTITY_COUNT);
    let routes = [fts_route, vector_route];
    let filter = crate::api::context::options::QueryFilter::default();
    let maximum_rrf = 2.0 / 61.0;

    let started = Instant::now();
    let hits = if compact {
        let loaded = pipeline::load_rank_candidates(fused, RANK_LIMIT, false, &store)
            .expect("load compact rank candidates");
        let ranked =
            ranking::rank_candidates(loaded.views, &routes, &filter, maximum_rrf, RANK_LIMIT);
        pipeline::hydrate_ranked_candidates(ranked, loaded.candidates, RANK_LIMIT, false, &store)
            .expect("hydrate top-K candidates")
    } else {
        let loaded = pipeline::load_candidates(fused, RANK_LIMIT, false, &store)
            .expect("load full candidates");
        ranking::rank(loaded, &routes, &filter, maximum_rrf, RANK_LIMIT)
    };
    let elapsed = started.elapsed();
    black_box(&hits);
    let signature = hits
        .iter()
        .map(|hit| {
            format!(
                "{}:{}:{}:{:?}",
                hit.entity.id().as_str(),
                hit.rank,
                hit.score.to_bits(),
                hit.matched_by,
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    println!("process_memory {}", process_memory_snapshot());
    println!(
        "mode={} fused={} returned={} stage_elapsed_ns={} result_sha256={}",
        if compact { "compact" } else { "full" },
        ENTITY_COUNT,
        hits.len(),
        elapsed.as_nanos(),
        crate::utils::sha256_hex(signature.as_bytes()),
    );
}

fn build_hits(manifest: &[ProbeHit], path: pipeline::SearchRouteMode) -> Vec<StorageSearchHit> {
    let storage_path = match path {
        pipeline::SearchRouteMode::Fts => crate::storage::types::StorageSearchPath::Fts,
        pipeline::SearchRouteMode::Vector => crate::storage::types::StorageSearchPath::Vector,
    };
    manifest
        .iter()
        .enumerate()
        .map(|(index, item)| StorageSearchHit {
            document_id: item.document_id.clone(),
            entity_id: EntityId::from_string(item.entity_id.clone()),
            file_id: FileId::new(item.file_id),
            path: storage_path.clone(),
            score: 1.0 / (index + 1) as f64,
        })
        .collect()
}

fn memory_field<'a>(contents: &'a str, name: &str) -> &'a str {
    contents
        .lines()
        .find_map(|line| line.strip_prefix(name).map(str::trim))
        .unwrap_or("unavailable")
}

fn process_memory_snapshot() -> String {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let rollup = fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    format!(
        "rss_kib={} pss_kib={} swap_kib={}",
        memory_field(&status, "VmRSS:"),
        memory_field(&rollup, "Pss:"),
        memory_field(&status, "VmSwap:"),
    )
}
