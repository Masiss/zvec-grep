use std::{
    env,
    path::Path,
    sync::{
        Arc, Barrier, Mutex as StdMutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use async_trait::async_trait;
use tempfile::TempDir;

use crate::domain::{Content, model::EmbeddingMetric};
use crate::{
    domain::model::{EmbeddingPurpose, ModelConfig, ModelProgress},
    models::{
        artifacts::ArtifactDownloadProgress,
        catalog::Model2VecConfig,
        spi::{EmbeddingModel, EmbeddingOptions, EmbeddingPrepareOptions},
    },
};

use super::{
    Model2VecDependencies, Model2VecEmbeddingModel, Model2VecResolvedArtifacts,
    ModelDownloadProgressReporter, StaticEmbeddingTable, TokenizerRuntime,
};

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn matches_typescript_model2vec_oracle_and_reuses_loaded_assets() {
    let root = TempDir::new().expect("temporary directory should be created");
    let dependencies = Arc::new(FixtureDependencies::new(FixtureTokenizerMode::Oracle));
    let model = Model2VecEmbeddingModel::with_dependencies(
        fixture_entry(),
        ModelConfig {
            cache_dir: Some(root.path().to_path_buf()),
            ..ModelConfig::default()
        },
        dependencies.clone(),
        crate::models::runtime::ModelComputeRuntime::shared(),
    );
    assert_eq!(model.concurrency_defaults().initial, 2);

    let progress = Arc::new(StdMutex::new(Vec::new()));
    let captured = Arc::clone(&progress);
    model
        .prepare(EmbeddingPrepareOptions {
            on_progress: Some(Arc::new(move |event| {
                captured
                    .lock()
                    .expect("progress lock should not be poisoned")
                    .push(event);
            })),
            ..EmbeddingPrepareOptions::default()
        })
        .await
        .expect("fixture model should prepare");
    let result = model
        .embed(
            &[
                vec![Content::Text("both tokens".to_owned())],
                vec![Content::Text("unknown-only".to_owned())],
                vec![Content::Code("third token".to_owned())],
            ],
            EmbeddingOptions {
                purpose: EmbeddingPurpose::Query,
                ..EmbeddingOptions::default()
            },
        )
        .await
        .expect("fixture inputs should embed");

    assert!(result.truncated.is_empty());
    assert!((result.vectors[0][0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-7);
    assert!((result.vectors[0][1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-7);
    assert!(result.vectors[0][2].abs() <= f32::EPSILON);
    assert_eq!(result.vectors[1], [0.0, 0.0, 0.0]);
    assert_eq!(result.vectors[2], [0.0, 0.0, 1.0]);
    assert_eq!(
        dependencies
            .tokenizer
            .texts
            .lock()
            .expect("tokenizer lock should not be poisoned")
            .as_slice(),
        [
            "query: both tokens",
            "query: unknown-only",
            "query: third token",
        ]
    );
    assert_eq!(
        *progress
            .lock()
            .expect("progress lock should not be poisoned"),
        [
            ModelProgress::Preparing {
                model_ref: "local/test-potion".to_owned(),
            },
            ModelProgress::Downloading {
                model_ref: "local/test-potion".to_owned(),
                downloaded_bytes: Some(4),
                total_bytes: Some(16),
            },
            ModelProgress::Downloading {
                model_ref: "local/test-potion".to_owned(),
                downloaded_bytes: Some(8),
                total_bytes: Some(16),
            },
            ModelProgress::Ready {
                model_ref: "local/test-potion".to_owned(),
            },
        ]
    );
    assert_eq!(dependencies.downloads.load(Ordering::Relaxed), 2);
    assert_eq!(dependencies.tokenizer_loads.load(Ordering::Relaxed), 1);
    assert_eq!(dependencies.table_loads.load(Ordering::Relaxed), 1);

    model
        .embed(
            &[vec![Content::Text("cached".to_owned())]],
            EmbeddingOptions::default(),
        )
        .await
        .expect("loaded model should be reused");
    assert_eq!(dependencies.downloads.load(Ordering::Relaxed), 2);
    assert_eq!(dependencies.tokenizer_loads.load(Ordering::Relaxed), 1);
    assert_eq!(dependencies.table_loads.load(Ordering::Relaxed), 1);

    let loaded = {
        let state = model.state.lock().await;
        Arc::downgrade(state.loaded.as_ref().expect("loaded model"))
    };
    drop(model);
    assert!(
        loaded.upgrade().is_none(),
        "dropping the model releases its loaded resources"
    );
}

#[tokio::test]
async fn concurrent_embeddings_share_one_lazy_loaded_runtime() {
    let root = TempDir::new().expect("temporary directory should be created");
    let dependencies = Arc::new(FixtureDependencies::new_concurrent());
    let model = Model2VecEmbeddingModel::with_dependencies(
        fixture_entry(),
        ModelConfig {
            cache_dir: Some(root.path().to_path_buf()),
            ..ModelConfig::default()
        },
        dependencies.clone(),
        crate::models::runtime::ModelComputeRuntime::shared(),
    );
    let first = [vec![Content::Text("first".to_owned())]];
    let second = [vec![Content::Text("second".to_owned())]];

    let (first_result, second_result) = tokio::join!(
        model.embed(&first, EmbeddingOptions::default()),
        model.embed(&second, EmbeddingOptions::default()),
    );

    assert_eq!(
        first_result
            .expect("first concurrent embedding should complete")
            .vectors
            .len(),
        1
    );
    assert_eq!(
        second_result
            .expect("second concurrent embedding should complete")
            .vectors
            .len(),
        1
    );
    assert_eq!(dependencies.downloads.load(Ordering::Relaxed), 2);
    assert_eq!(dependencies.tokenizer_loads.load(Ordering::Relaxed), 1);
    assert_eq!(dependencies.table_loads.load(Ordering::Relaxed), 1);
    assert_eq!(
        dependencies
            .tokenizer
            .maximum_active
            .load(Ordering::Acquire),
        2
    );
}

#[tokio::test]
async fn embeddings_in_one_batch_run_concurrently_and_keep_input_order() {
    let root = TempDir::new().expect("temporary directory should be created");
    let dependencies = Arc::new(FixtureDependencies::new(
        FixtureTokenizerMode::ConcurrentBatch,
    ));
    let model = Model2VecEmbeddingModel::with_dependencies(
        fixture_entry(),
        ModelConfig {
            cache_dir: Some(root.path().to_path_buf()),
            ..ModelConfig::default()
        },
        dependencies.clone(),
        crate::models::runtime::ModelComputeRuntime::shared(),
    );
    let result = model
        .embed(
            &[
                vec![Content::Text("both tokens".to_owned())],
                vec![Content::Text("third token".to_owned())],
            ],
            EmbeddingOptions::default(),
        )
        .await
        .expect("both inputs should embed");

    assert!(result.truncated.is_empty());
    assert!((result.vectors[0][0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-7);
    assert!((result.vectors[0][1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-7);
    assert_eq!(result.vectors[1], [0.0, 0.0, 1.0]);

    let available = thread::available_parallelism().map_or(1, |count| count.get());
    let configured = env::var("ZVEC_GREP_MODEL_COMPUTE_THREADS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|&count| count > 0)
        .unwrap_or_else(|| available.min(8));
    if configured > 1 {
        assert!(
            dependencies
                .tokenizer
                .maximum_active
                .load(Ordering::Acquire)
                > 1,
            "inputs in one batch should use multiple workers when the compute pool has capacity"
        );
    }
}

#[tokio::test]
async fn reports_truncation_and_validates_inputs_like_typescript() {
    let root = TempDir::new().expect("temporary directory should be created");
    let dependencies = Arc::new(FixtureDependencies::new(FixtureTokenizerMode::Truncated));
    let mut entry = fixture_entry();
    entry.max_input_tokens = 2;
    let model = Model2VecEmbeddingModel::with_dependencies(
        entry,
        ModelConfig {
            cache_dir: Some(root.path().to_path_buf()),
            ..ModelConfig::default()
        },
        dependencies,
        crate::models::runtime::ModelComputeRuntime::shared(),
    );
    let result = model
        .embed(
            &[vec![Content::Text("too many tokens".to_owned())]],
            EmbeddingOptions::default(),
        )
        .await
        .expect("long fixture should be truncated");
    assert_eq!(result.truncated, [0]);
    assert!((result.vectors[0][0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-7);
    assert!((result.vectors[0][1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-7);
    assert!(result.vectors[0][2].abs() <= f32::EPSILON);

    let empty = model
        .embed(&[], EmbeddingOptions::default())
        .await
        .expect_err("empty batch must fail");
    assert_eq!(empty.code(), crate::EngineError::INVALID_ARGUMENT);
    let blank = model
        .embed(
            &[vec![Content::Text("  ".to_owned())]],
            EmbeddingOptions::default(),
        )
        .await
        .expect_err("blank text must fail");
    assert_eq!(blank.code(), crate::EngineError::INVALID_ARGUMENT);
}

#[tokio::test]
async fn excludes_cached_artifacts_from_download_progress_like_typescript() {
    let root = TempDir::new().expect("temporary directory should be created");
    let tokenizer_path = root
        .path()
        .join("model2vec")
        .join("test--potion")
        .join("0123456789abcdef")
        .join("tokenizer")
        .join("tokenizer.json");
    tokio::fs::create_dir_all(
        tokenizer_path
            .parent()
            .expect("tokenizer path should have a parent"),
    )
    .await
    .expect("tokenizer cache directory should be created");
    tokio::fs::write(&tokenizer_path, b"{}")
        .await
        .expect("cached tokenizer should be written");

    let dependencies = Arc::new(FixtureDependencies::new(FixtureTokenizerMode::Oracle));
    let model = Model2VecEmbeddingModel::with_dependencies(
        fixture_entry(),
        ModelConfig {
            cache_dir: Some(root.path().to_path_buf()),
            ..ModelConfig::default()
        },
        dependencies.clone(),
        crate::models::runtime::ModelComputeRuntime::shared(),
    );
    let progress = Arc::new(StdMutex::new(Vec::new()));
    let captured = Arc::clone(&progress);

    model
        .embed(
            &[vec![Content::Text("cached tokenizer".to_owned())]],
            EmbeddingOptions {
                on_progress: Some(Arc::new(move |event| {
                    captured
                        .lock()
                        .expect("progress lock should not be poisoned")
                        .push(event);
                })),
                ..EmbeddingOptions::default()
            },
        )
        .await
        .expect("cached tokenizer fixture should embed");

    assert_eq!(dependencies.downloads.load(Ordering::Relaxed), 1);
    assert_eq!(
        *progress
            .lock()
            .expect("progress lock should not be poisoned"),
        [
            ModelProgress::Preparing {
                model_ref: "local/test-potion".to_owned(),
            },
            ModelProgress::Downloading {
                model_ref: "local/test-potion".to_owned(),
                downloaded_bytes: Some(4),
                total_bytes: Some(8),
            },
            ModelProgress::Ready {
                model_ref: "local/test-potion".to_owned(),
            },
        ]
    );
}

#[tokio::test]
async fn rejects_out_of_range_token_ids_like_typescript() {
    let root = TempDir::new().expect("temporary directory should be created");
    let dependencies = Arc::new(FixtureDependencies::new(FixtureTokenizerMode::OutOfRange));
    let model = Model2VecEmbeddingModel::with_dependencies(
        fixture_entry(),
        ModelConfig {
            cache_dir: Some(root.path().to_path_buf()),
            ..ModelConfig::default()
        },
        dependencies,
        crate::models::runtime::ModelComputeRuntime::shared(),
    );

    let error = model
        .embed(
            &[vec![Content::Text("invalid token".to_owned())]],
            EmbeddingOptions::default(),
        )
        .await
        .expect_err("out-of-range token id should fail");

    assert_eq!(error.code(), crate::EngineError::INTERNAL);
    assert!(
        error
            .cause()
            .is_some_and(|cause| cause.contains("out-of-range token id"))
    );
}

#[tokio::test]
async fn rejects_cancelled_embeddings_without_corrupting_the_loaded_runtime() {
    let root = TempDir::new().expect("temporary directory should be created");
    let dependencies = Arc::new(FixtureDependencies::new(FixtureTokenizerMode::Oracle));
    let model = Model2VecEmbeddingModel::with_dependencies(
        fixture_entry(),
        ModelConfig {
            cache_dir: Some(root.path().to_path_buf()),
            ..ModelConfig::default()
        },
        dependencies.clone(),
        crate::models::runtime::ModelComputeRuntime::shared(),
    );
    let signal = tokio_util::sync::CancellationToken::new();
    signal.cancel();

    let error = model
        .embed(
            &[vec![Content::Code("cancelled".to_owned())]],
            EmbeddingOptions {
                signal: Some(signal),
                ..EmbeddingOptions::default()
            },
        )
        .await
        .expect_err("cancelled embedding should fail");

    assert_eq!(error.code(), crate::EngineError::CANCELLED);
    assert!(
        error.to_string().contains("cancelled")
            || error
                .cause()
                .is_some_and(|cause| cause.contains("cancelled"))
    );
    model
        .embed(
            &[vec![Content::Code("after cancellation".to_owned())]],
            EmbeddingOptions::default(),
        )
        .await
        .expect("cancellation should not poison the shared runtime");
    assert_eq!(dependencies.downloads.load(Ordering::Relaxed), 2);
    assert_eq!(dependencies.tokenizer_loads.load(Ordering::Relaxed), 1);
    assert_eq!(dependencies.table_loads.load(Ordering::Relaxed), 1);
}

fn fixture_entry() -> Model2VecConfig {
    let download =
        crate::models::catalog::get_embedding_model_catalog_entry("local/potion-code-16m-v2")
            .and_then(crate::models::catalog::EmbeddingCatalogEntry::model2vec_config)
            .expect("fixture download metadata")
            .download;
    Model2VecConfig {
        reference: "local/test-potion",
        provider: "local",
        model: "test-potion",
        repo: "test/potion",
        revision: "0123456789abcdef",
        download,
        model_file: "model.safetensors",
        embedding_tensor: "embeddings",
        tokenizer_file: "tokenizer.json",
        dimension: 3,
        metric: EmbeddingMetric::Cosine,
        normalize: true,
        max_input_tokens: 512,
        max_batch_size: 32,
        default_concurrency: 2,
        query_prefix: Some("query: "),
        document_prefix: Some("passage: "),
    }
}

#[derive(Clone, Copy)]
enum FixtureTokenizerMode {
    Oracle,
    OutOfRange,
    Truncated,
    ConcurrentBatch,
}

struct FixtureTokenizer {
    mode: FixtureTokenizerMode,
    texts: StdMutex<Vec<String>>,
    barrier: Option<Barrier>,
    active: AtomicUsize,
    maximum_active: AtomicUsize,
}

impl TokenizerRuntime for FixtureTokenizer {
    fn encode(&self, text: &str) -> Result<Vec<u32>, crate::models::spi::ModelError> {
        self.texts
            .lock()
            .expect("tokenizer lock should not be poisoned")
            .push(text.to_owned());
        let active = self.active.fetch_add(1, Ordering::AcqRel) + 1;
        self.maximum_active.fetch_max(active, Ordering::AcqRel);
        if let Some(barrier) = &self.barrier {
            barrier.wait();
        }
        if matches!(self.mode, FixtureTokenizerMode::ConcurrentBatch) {
            thread::sleep(Duration::from_millis(20));
        }
        self.active.fetch_sub(1, Ordering::AcqRel);
        Ok(match self.mode {
            FixtureTokenizerMode::Truncated => vec![0, 1, 2],
            FixtureTokenizerMode::OutOfRange => vec![3],
            FixtureTokenizerMode::ConcurrentBatch if text.contains("both") => vec![0, 1],
            FixtureTokenizerMode::ConcurrentBatch => vec![2],
            FixtureTokenizerMode::Oracle if text.contains("unknown-only") => vec![99],
            FixtureTokenizerMode::Oracle if text.contains("both") => vec![0, 1],
            FixtureTokenizerMode::Oracle => vec![2],
        })
    }

    fn unknown_token_id(&self) -> Option<u32> {
        Some(99)
    }
}

struct FixtureDependencies {
    tokenizer: Arc<FixtureTokenizer>,
    downloads: AtomicUsize,
    tokenizer_loads: AtomicUsize,
    table_loads: AtomicUsize,
}

impl FixtureDependencies {
    fn new(mode: FixtureTokenizerMode) -> Self {
        Self {
            tokenizer: Arc::new(FixtureTokenizer {
                mode,
                texts: StdMutex::new(Vec::new()),
                barrier: None,
                active: AtomicUsize::new(0),
                maximum_active: AtomicUsize::new(0),
            }),
            downloads: AtomicUsize::new(0),
            tokenizer_loads: AtomicUsize::new(0),
            table_loads: AtomicUsize::new(0),
        }
    }

    fn new_concurrent() -> Self {
        Self {
            tokenizer: Arc::new(FixtureTokenizer {
                mode: FixtureTokenizerMode::Oracle,
                texts: StdMutex::new(Vec::new()),
                barrier: Some(Barrier::new(2)),
                active: AtomicUsize::new(0),
                maximum_active: AtomicUsize::new(0),
            }),
            downloads: AtomicUsize::new(0),
            tokenizer_loads: AtomicUsize::new(0),
            table_loads: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl Model2VecDependencies for FixtureDependencies {
    async fn resolve_artifacts(
        &self,
        entry: Model2VecConfig,
        model_cache_dir: &Path,
        reporter: &ModelDownloadProgressReporter,
        signal: Option<&tokio_util::sync::CancellationToken>,
    ) -> Result<Model2VecResolvedArtifacts, crate::models::spi::ModelError> {
        if signal.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
            return Err(crate::models::spi::ModelError::cancelled(
                "fixture download cancelled",
            ));
        }
        let directory = model_cache_dir
            .join("model2vec")
            .join(entry.repo.replace('/', "--"))
            .join(entry.revision);
        let model_path = directory.join(entry.model_file);
        let tokenizer_path = directory.join("tokenizer/tokenizer.json");
        let missing = [
            (!super::is_usable_model_file(&model_path).await)
                .then_some((entry.model_file.to_owned(), 8)),
            (!super::is_usable_model_file(&tokenizer_path).await)
                .then_some((entry.tokenizer_file.to_owned(), 8)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        reporter.set_download_plan(missing.clone());
        for (artifact, total) in missing {
            self.downloads.fetch_add(1, Ordering::Relaxed);
            reporter.report(
                &artifact,
                ArtifactDownloadProgress {
                    downloaded_bytes: 4,
                    total_bytes: Some(total),
                },
            );
            let destination = if artifact == entry.model_file {
                &model_path
            } else {
                &tokenizer_path
            };
            tokio::fs::create_dir_all(destination.parent().expect("fixture parent"))
                .await
                .map_err(|error| crate::models::spi::ModelError::internal(error.to_string()))?;
            tokio::fs::write(destination, b"asset")
                .await
                .map_err(|error| crate::models::spi::ModelError::internal(error.to_string()))?;
        }
        Ok(Model2VecResolvedArtifacts {
            model_path,
            tokenizer_path,
        })
    }

    async fn load_tokenizer(
        &self,
        _source: &Path,
    ) -> Result<Arc<dyn TokenizerRuntime>, crate::models::spi::ModelError> {
        self.tokenizer_loads.fetch_add(1, Ordering::Relaxed);
        Ok(self.tokenizer.clone())
    }

    async fn load_safetensors(
        &self,
        _path: &Path,
        _tensor_name: &str,
        _dimension: usize,
    ) -> Result<StaticEmbeddingTable, crate::models::spi::ModelError> {
        self.table_loads.fetch_add(1, Ordering::Relaxed);
        Ok(StaticEmbeddingTable {
            values: vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0],
            dimension: 3,
            rows: 3,
        })
    }
}

// ---------------------------------------------------------------------------
// Embedding microbenchmark (ignored): separates tokenize vs pooling cost,
// compares pooling variants bit-for-bit, and measures thread scaling.
// Needs the real model cache; sample texts come from a real workspace.
//
//   ZG_EMBED_BENCH_CACHE=/path/to/model-cache \
//   ZG_EMBED_BENCH_ROOT=/home/masis/itc/HIS_EMR \
//   ZG_EMBED_BENCH_TEXTS=12000 \
//   cargo test --release -p zg-engine embed_microbench -- --ignored --nocapture
// ---------------------------------------------------------------------------

use std::path::PathBuf;

fn bench_find_file(root: &Path, name: &str) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|n| n == name) {
                return Some(path);
            }
        }
    }
    None
}

fn bench_sample_texts(root: &Path, want: usize) -> Vec<String> {
    const EXTS: &[&str] = &[
        "cs", "ts", "tsx", "js", "jsx", "py", "rs", "java", "cpp", "cc", "h", "hpp", "md", "json",
        "txt", "xml", "sql", "go", "php", "css", "html",
    ];
    let mut texts = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if texts.len() >= want {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !matches!(name, "node_modules" | ".git" | "bin" | "obj" | ".zvec-grep") {
                    stack.push(path);
                }
                continue;
            }
            let is_text = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| EXTS.contains(&e));
            if !is_text {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if bytes.len() > 2_000_000 || bytes.is_empty() {
                continue;
            }
            let content = String::from_utf8_lossy(&bytes);
            let chars: Vec<char> = content.chars().collect();
            for chunk in chars.chunks(900) {
                if texts.len() >= want {
                    break;
                }
                let text: String = chunk.iter().collect();
                if text.trim().len() > 40 {
                    texts.push(text);
                }
            }
        }
    }
    texts
}

fn bench_pool_variant(ids: &[u32], table: &StaticEmbeddingTable, variant: u8) -> Vec<f32> {
    let dim = table.dimension;
    let mut vector = vec![0.0_f64; dim];
    match variant {
        0 => {
            for &token_id in ids {
                let start = token_id as usize * dim;
                for (column, value) in vector.iter_mut().enumerate() {
                    *value += f64::from(table.values[start + column]);
                }
            }
        }
        1 => {
            for &token_id in ids {
                let start = token_id as usize * dim;
                for (dst, src) in vector.iter_mut().zip(&table.values[start..start + dim]) {
                    *dst += f64::from(*src);
                }
            }
        }
        2 => {
            for &token_id in ids {
                let start = token_id as usize * dim;
                let row = &table.values[start..start + dim];
                for (dst_chunk, src_chunk) in vector.chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                    for (d, s) in dst_chunk.iter_mut().zip(src_chunk.iter()) {
                        *d += f64::from(*s);
                    }
                }
            }
        }
        _ => {
            for &token_id in ids {
                let start = token_id as usize * dim;
                let row = &table.values[start..start + dim];
                for (dst_chunk, src_chunk) in vector.chunks_exact_mut(8).zip(row.chunks_exact(8)) {
                    for (d, s) in dst_chunk.iter_mut().zip(src_chunk.iter()) {
                        *d += f64::from(*s);
                    }
                }
            }
        }
    }
    if ids.is_empty() {
        return vec![0.0; dim];
    }
    let divisor = f64::from(ids.len() as u32);
    let mut squared_norm = 0.0_f64;
    for value in &mut vector {
        *value /= divisor;
        squared_norm += *value * *value;
    }
    if squared_norm > 0.0 {
        let inverse_norm = squared_norm.sqrt().recip();
        for value in &mut vector {
            *value *= inverse_norm;
        }
    }
    vector.into_iter().map(|v| v as f32).collect()
}

fn bench_median<F: FnMut() -> usize>(reps: usize, mut run: F) -> std::time::Duration {
    run(); // warmup
    let mut samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let start = std::time::Instant::now();
        let checksum = run();
        std::hint::black_box(checksum);
        samples.push(start.elapsed());
    }
    samples.sort();
    samples[samples.len() / 2]
}

#[tokio::test]
#[ignore = "microbench: needs model cache and a source workspace"]
async fn embed_microbench_separates_tokenize_and_pool() {
    use rayon::prelude::*;

    let cache = env::var_os("ZG_EMBED_BENCH_CACHE").map_or_else(
        || PathBuf::from("/home/masis/.cache/zvec-grep/rag-cli-smoke-20261203/model-cache"),
        PathBuf::from,
    );
    let root = env::var_os("ZG_EMBED_BENCH_ROOT")
        .map_or_else(|| PathBuf::from("/home/masis/itc/HIS_EMR"), PathBuf::from);
    let want: usize = env::var("ZG_EMBED_BENCH_TEXTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12_000);

    let model_path = bench_find_file(&cache, "model.safetensors")
        .expect("model.safetensors not found under bench cache");
    let tokenizer_dir = bench_find_file(&cache, "tokenizer.json")
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .expect("tokenizer.json not found under bench cache");
    let deps = super::DefaultModel2VecDependencies::new();
    let tokenizer = deps
        .load_tokenizer(&tokenizer_dir)
        .await
        .expect("load tokenizer");
    let table = deps
        .load_safetensors(&model_path, "embeddings", 256)
        .await
        .expect("load table");
    let unknown = tokenizer.unknown_token_id();

    let texts = bench_sample_texts(&root, want);
    assert!(!texts.is_empty(), "no sample texts from {root:?}");
    println!(
        "EMBEDBENCH texts={} rows={} dim={} unknown={unknown:?}",
        texts.len(),
        table.rows,
        table.dimension,
    );

    // Token-length distribution + clean id preparation (production filters:
    // take(max_input_tokens=1024), drop unknown).
    let encoded: Vec<Vec<u32>> = texts
        .iter()
        .map(|t| tokenizer.encode(t).expect("encode"))
        .collect();
    let mut lens: Vec<usize> = encoded.iter().map(Vec::len).collect();
    lens.sort_unstable();
    let total_tokens: usize = lens.iter().sum();
    println!(
        "EMBEDBENCH tokens/text mean={:.1} p50={} p99={} max={} total={}",
        total_tokens as f64 / lens.len() as f64,
        lens[lens.len() / 2],
        lens[(lens.len() as f64 * 0.99) as usize],
        lens[lens.len() - 1],
        total_tokens,
    );
    let clean_ids: Vec<Vec<u32>> = encoded
        .iter()
        .map(|ids| {
            ids.iter()
                .take(1024)
                .copied()
                .filter(|id| Some(*id) != unknown)
                .collect()
        })
        .collect();

    // Round-2 probes: ascii fast-path activation, eligibility share, and
    // encode cost on pure-ASCII vs unicode synthetics.
    {
        let tokenizer_json =
            std::fs::read(&tokenizer_dir.join("tokenizer.json")).expect("read tokenizer.json");
        let mut raw = tokenizers::Tokenizer::from_bytes(&tokenizer_json).expect("raw tokenizer");
        raw.with_padding(None);
        let config: serde_json::Value =
            serde_json::from_slice(&tokenizer_json).expect("config json");
        let ascii = super::fast_wordpiece::FastWordPiece::for_tokenizer(&raw, &config);
        println!("EMBEDBENCH ascii_fast_path_active={}", ascii.is_some());
        let eligible_count = texts.iter().filter(|t| t.is_ascii()).count();
        println!(
            "EMBEDBENCH ascii_eligible_texts={}/{} ({:.1}%)",
            eligible_count,
            texts.len(),
            eligible_count as f64 / texts.len() as f64 * 100.0,
        );
        let pool8 = rayon::ThreadPoolBuilder::new()
            .num_threads(8)
            .build()
            .expect("pool");
        let bench_encode = |label: &str, corpus: &Vec<String>| {
            let elapsed = bench_median(3, || {
                pool8.install(|| {
                    corpus
                        .par_iter()
                        .map(|t| tokenizer.encode(t).map_or(0, |v| v.len()))
                        .sum::<usize>()
                })
            });
            println!(
                "EMBEDBENCH encode[{label}] pool=8 median={:.1}us/text",
                elapsed.as_secs_f64() * 1e6 / corpus.len() as f64,
            );
        };
        bench_encode("bench-texts", &texts);
        let ascii_synth: Vec<String> = (0..texts.len())
            .map(|_| {
                "public async Task<IActionResult> GetCustomer(int id) { \
                 var customer = await repository.FindAsync(id); \
                 if (customer == null) return NotFound(); \
                 return Ok(customer); }"
                    .repeat(4)
            })
            .collect();
        bench_encode("ascii-synth", &ascii_synth);
        let unicode_synth: Vec<String> = (0..texts.len())
            .map(|_| {
                "Bệnh nhân Nguyễn Văn An đến khám lúc 8 giờ sáng, \
                 bác sĩ kê đơn thuốc kháng sinh và hẹn tái khám sau một tuần điều trị."
                    .repeat(3)
            })
            .collect();
        bench_encode("unicode-synth", &unicode_synth);
    }

    let pool_sizes = [1_usize, 2, 4, 8, 12, 16, 20];
    let reps = 3;

    // Phase timing at fixed pool 8: tokenize-only.
    {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(8)
            .build()
            .expect("pool");
        let elapsed = bench_median(reps, || {
            pool.install(|| {
                texts
                    .par_iter()
                    .map(|t| tokenizer.encode(t).map_or(0, |v| v.len()))
                    .sum::<usize>()
            })
        });
        println!(
            "EMBEDBENCH tokenize-only pool=8 median={:.1}us/text ({:.0} texts/s)",
            elapsed.as_secs_f64() * 1e6 / texts.len() as f64,
            texts.len() as f64 / elapsed.as_secs_f64(),
        );
    }

    // Bit-exactness: production pool_token_ids (on unfiltered ids) vs variants.
    let sample_idx: Vec<usize> = (0..texts.len()).step_by(37).collect();
    for variant in 0..4_u8 {
        for &i in &sample_idx {
            let reference =
                super::pool_token_ids(encoded[i].iter().take(1024), unknown, &table, true)
                    .expect("reference pool");
            let got = bench_pool_variant(&clean_ids[i], &table, variant);
            assert_eq!(
                reference.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                got.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                "variant {variant} not bit-identical at text {i}",
            );
        }
    }
    println!("EMBEDBENCH bit-exactness: all 4 variants identical to production pooling");

    // Pool-only scaling per variant.
    for variant in 0..4_u8 {
        for &threads in &pool_sizes {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .expect("pool");
            let elapsed = bench_median(reps, || {
                pool.install(|| {
                    clean_ids
                        .par_iter()
                        .map(|ids| {
                            let v = bench_pool_variant(ids, &table, variant);
                            v.iter().map(|x| x.to_bits() as usize).sum::<usize>()
                        })
                        .sum::<usize>()
                })
            });
            println!(
                "EMBEDBENCH pool-only variant={variant} threads={threads} median={:.1}us/text ({:.0} texts/s)",
                elapsed.as_secs_f64() * 1e6 / texts.len() as f64,
                texts.len() as f64 / elapsed.as_secs_f64(),
            );
        }
    }

    // Fused production path at selected pool sizes.
    for &threads in &[8_usize, 12, 16, 20] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("pool");
        let elapsed = bench_median(2, || {
            pool.install(|| {
                let result = super::embed_model2vec_texts(
                    &texts,
                    tokenizer.as_ref(),
                    &table,
                    1024,
                    true,
                    None,
                )
                .expect("fused embed");
                result
                    .vectors
                    .iter()
                    .map(|v| v.iter().map(|x| x.to_bits() as usize).sum::<usize>())
                    .sum::<usize>()
            })
        });
        println!(
            "EMBEDBENCH fused-production threads={threads} median={:.1}us/text ({:.0} texts/s)",
            elapsed.as_secs_f64() * 1e6 / texts.len() as f64,
            texts.len() as f64 / elapsed.as_secs_f64(),
        );
    }
}
