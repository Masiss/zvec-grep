use crate::domain::Content;
use std::{
    collections::{HashMap, VecDeque},
    env,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex as StdMutex, MutexGuard as StdMutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use async_trait::async_trait;
use ort::{
    session::{
        Session,
        builder::{GraphOptimizationLevel, PrepackedWeights},
    },
    value::{DynTensor, Tensor},
};
use tokenizers::{
    PaddingParams, PaddingStrategy, Tokenizer, TruncationParams,
    utils::{padding::PaddingDirection, truncation::TruncationDirection},
};
use tokio::{fs, sync::Mutex};
use tokio_util::sync::CancellationToken;

use crate::domain::model::{
    Device, EmbeddingModelInfo, EmbeddingPurpose, EmbeddingResult, ModelConfig, ModelInfo,
    ModelProgress,
};
use crate::models::{
    artifacts::{
        ArtifactSource, LocalModelBackend, ModelDownloadProgressReporter, ResolveArtifacts,
        default_model_cache, resolve_model_artifacts,
    },
    catalog::TransformersConfig,
    runtime::ModelComputeRuntime,
    spi::{
        EmbeddingModel, EmbeddingOptions, EmbeddingPrepareOptions, ModelError, input_text,
        validate_inputs, validate_result,
    },
};

pub(crate) struct TransformersEmbeddingModel {
    entry: TransformersConfig,
    info: EmbeddingModelInfo,
    model_cache_dir: PathBuf,
    device: Option<Device>,
    compute_runtime: ModelComputeRuntime,
    client: reqwest::Client,
    state: Mutex<Option<Arc<LoadedTransformersModel>>>,
}

struct LoadedTransformersModel {
    tokenizers: PreparedTokenizers,
    sessions: SessionPool,
}

struct PreparedTokenizers {
    probe: Tokenizer,
    inputs: Tokenizer,
}

struct SessionPool {
    model_path: PathBuf,
    prepacked_weights: PrepackedWeights,
    state: StdMutex<SessionPoolState>,
    changed: Condvar,
    fallback: StdMutex<()>,
    coreml_batcher: CoreMlBatcher,
}

struct SessionPoolState {
    provider: TransformersExecutionProvider,
    generation: u64,
    creating: usize,
    sessions: Vec<Arc<SessionSlot>>,
}

struct SessionSlot {
    busy: AtomicBool,
    session: StdMutex<Session>,
}

#[derive(Default)]
struct CoreMlBatcher {
    state: StdMutex<CoreMlBatcherState>,
}

#[derive(Default)]
struct CoreMlBatcherState {
    running: bool,
    pending: VecDeque<Arc<CoreMlBatchRequest>>,
}

struct CoreMlBatchRequest {
    prepared: PreparedBatch,
    signal: Option<CancellationToken>,
    result: StdMutex<Option<Result<EmbeddingResult, String>>>,
    changed: Condvar,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TransformersExecutionProvider {
    Cpu,
    CoreMl,
    WebGpu,
    Cuda,
    DirectMl,
}

#[derive(Clone)]
struct PreparedBatch {
    input_ids: Vec<i64>,
    attention_mask: Vec<i64>,
    token_type_ids: Vec<i64>,
    position_ids: Vec<i64>,
    padding_input_id: i64,
    batch_size: usize,
    sequence_length: usize,
    truncated: Vec<usize>,
}

impl TransformersEmbeddingModel {
    pub(crate) fn new(
        entry: TransformersConfig,
        options: ModelConfig,
        compute_runtime: ModelComputeRuntime,
    ) -> Self {
        let model_cache_dir = options
            .cache_dir
            .or_else(|| env::var_os("ZVEC_GREP_MODEL_CACHE").map(PathBuf::from))
            .unwrap_or_else(|| default_model_cache(LocalModelBackend::Transformers));
        Self {
            entry,
            info: EmbeddingModelInfo::new(
                ModelInfo::new(
                    entry.provider.to_owned(),
                    entry.model.to_owned(),
                    [
                        crate::domain::ContentKind::Text,
                        crate::domain::ContentKind::Code,
                    ],
                    entry.max_batch_size,
                )
                .expect("valid model metadata"),
                entry.dimension,
                entry.metric,
                Some(entry.max_input_tokens),
                None,
            )
            .expect("valid embedding metadata"),
            model_cache_dir,
            device: options.device,
            compute_runtime,
            client: reqwest::Client::new(),
            state: Mutex::new(None),
        }
    }

    async fn ensure_loaded(
        &self,
        on_progress: Option<Arc<dyn Fn(ModelProgress) + Send + Sync>>,
        signal: Option<&CancellationToken>,
    ) -> Result<Arc<LoadedTransformersModel>, ModelError> {
        let mut state = self.state.lock().await;
        if let Some(loaded) = &*state {
            return Ok(Arc::clone(loaded));
        }
        let loaded = Arc::new(self.load(on_progress, signal).await?);
        *state = Some(Arc::clone(&loaded));
        Ok(loaded)
    }

    async fn load(
        &self,
        on_progress: Option<Arc<dyn Fn(ModelProgress) + Send + Sync>>,
        signal: Option<&CancellationToken>,
    ) -> Result<LoadedTransformersModel, ModelError> {
        let model_artifact = onnx_artifact(self.entry.dtype)?;
        let reporter = ModelDownloadProgressReporter::new(
            self.entry.reference,
            on_progress,
            self.entry
                .download
                .artifacts
                .iter()
                .map(|artifact| artifact.path.to_owned()),
        );
        reporter.start();
        let hugging_face = self
            .model_cache_dir
            .join(self.entry.download.hugging_face.repo)
            .join(self.entry.download.hugging_face.revision);
        let model_scope = self
            .model_cache_dir
            .join("modelscope")
            // Keep main's cache namespace so Node and Rust reuse the same
            // verified fallback snapshot; the Rust backend itself is ORT.
            .join("transformers-js")
            .join(self.entry.download.model_scope.repo.replace('/', "--"))
            .join(self.entry.download.model_scope.revision);
        let resolved = resolve_model_artifacts(
            &self.client,
            ResolveArtifacts {
                model: self.entry.reference,
                sources: [
                    ArtifactSource::hugging_face(self.entry.download.hugging_face, hugging_face),
                    ArtifactSource::model_scope(self.entry.download.model_scope, model_scope),
                ],
                artifacts: self.entry.download.artifacts,
                reporter: &reporter,
                signal,
            },
        )
        .await?;
        let model_path = resolved.paths.get(model_artifact).cloned().ok_or_else(|| {
            ModelError::storage_failure("Resolved Transformers model artifact is missing")
        })?;
        let tokenizer_path = resolved
            .paths
            .get("tokenizer.json")
            .cloned()
            .ok_or_else(|| {
                ModelError::storage_failure("Resolved Transformers tokenizer artifact is missing")
            })?;

        let tokenizer = fs::read(&tokenizer_path).await.map_err(|error| {
            ModelError::storage_failure("Unable to read Transformers tokenizer").with_cause(error)
        })?;
        let tokenizer = Tokenizer::from_bytes(&tokenizer).map_err(|error| {
            ModelError::new(
                crate::EngineError::STORAGE_FAILURE,
                "Transformers tokenization failed",
                Some(format!(
                    "model={} repo={}",
                    self.entry.reference, self.entry.repo
                )),
            )
            .with_cause(error)
        })?;
        let tokenizers = prepare_tokenizers(tokenizer, self.entry)?;
        let device = self.device;
        let reporter_for_session = reporter.clone();
        let sessions = self
            .compute_runtime
            .run(move || SessionPool::load(model_path, device, &reporter_for_session))
            .await??;
        reporter.finish();
        Ok(LoadedTransformersModel {
            tokenizers,
            sessions,
        })
    }
}

#[async_trait]
impl EmbeddingModel for TransformersEmbeddingModel {
    fn info(&self) -> &EmbeddingModelInfo {
        &self.info
    }

    async fn prepare(&self, options: EmbeddingPrepareOptions) -> Result<(), ModelError> {
        self.ensure_loaded(options.on_progress, options.signal.as_ref())
            .await
            .map(|_| ())
            .map_err(|error| {
                error
                    .wrap(
                        "Transformers model preparation failed",
                        Some(format!(
                            "model={} repo={}",
                            self.entry.reference, self.entry.repo
                        )),
                    )
                    .shared()
            })
    }

    async fn embed(
        &self,
        inputs: &[Vec<Content>],
        options: EmbeddingOptions,
    ) -> Result<EmbeddingResult, ModelError> {
        validate_inputs(&self.info, inputs)?;
        let loaded = self
            .ensure_loaded(options.on_progress.clone(), options.signal.as_ref())
            .await
            .map_err(|error| {
                error.wrap(
                    "Transformers embedding failed",
                    Some(format!(
                        "model={} repo={}",
                        self.entry.reference, self.entry.repo
                    )),
                )
            })?;
        let purpose = options.purpose;
        let prefix = match purpose {
            EmbeddingPurpose::Document => self.entry.document_prefix,
            EmbeddingPurpose::Query => self.entry.query_prefix,
        };
        let texts = inputs
            .iter()
            .map(|input| {
                let text = input_text(input)?;
                Ok(match prefix {
                    Some(prefix) => format!("{prefix}{text}"),
                    None => text.into_owned(),
                })
            })
            .collect::<Result<Vec<_>, ModelError>>()?;
        let entry = self.entry;
        let signal = options.signal;
        let on_progress = options.on_progress;
        let execution_concurrency = options.execution_concurrency.max(1);
        let result = self
            .compute_runtime
            .run(move || {
                embed_batch(
                    &loaded,
                    &texts,
                    entry,
                    execution_concurrency,
                    signal.as_ref(),
                    on_progress.as_ref(),
                )
            })
            .await??;
        validate_result(&self.info, inputs.len(), &result)?;
        Ok(result)
    }
}

const fn physical_session_limit(
    provider: TransformersExecutionProvider,
    requested: usize,
) -> usize {
    match provider {
        TransformersExecutionProvider::CoreMl => 1,
        TransformersExecutionProvider::Cpu
        | TransformersExecutionProvider::WebGpu
        | TransformersExecutionProvider::Cuda
        | TransformersExecutionProvider::DirectMl => requested,
    }
}

impl TransformersExecutionProvider {
    const fn name(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::CoreMl => "coreml",
            Self::WebGpu => "webgpu",
            Self::Cuda => "cuda",
            Self::DirectMl => "dml",
        }
    }
}

mod session;
use session::*;

mod pool;

#[cfg(test)]
mod tests;
