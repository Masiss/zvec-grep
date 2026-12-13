use crate::domain::Content;
use std::{
    env,
    num::{NonZeroU32, NonZeroUsize},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex as StdMutex, MutexGuard as StdMutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use async_trait::async_trait;
#[cfg(feature = "cuda")]
use llama_cpp_2::llama_backend::BACKENDS_DIR;
use llama_cpp_2::{
    LlamaBackendDevice, LlamaBackendDeviceType,
    context::{LlamaContext, params::LlamaContextParams},
    list_llama_ggml_backend_devices,
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{AddBos, LlamaModel, params::LlamaModelParams},
    token::LlamaToken,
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
    catalog::LlamaCppConfig,
    runtime::ModelComputeRuntime,
    spi::{
        EmbeddingModel, EmbeddingOptions, EmbeddingPrepareOptions, ModelError, input_text,
        validate_inputs, validate_result,
    },
};

static LLAMA_BACKEND: super::backend_loading::BackendInitialization<InitializedBackend> =
    super::backend_loading::BackendInitialization::new();
// ggml's global registry is not synchronized against native readers. Serialize
// optional plugin registration with model/context creation, not inference.
#[cfg(not(feature = "cuda"))]
static LLAMA_BACKEND_ACCESS: StdMutex<()> = StdMutex::new(());

#[cfg(feature = "cuda")]
type BackendRegistryGuard = zg_llama_native::RegistryGuard;
#[cfg(not(feature = "cuda"))]
type BackendRegistryGuard = StdMutexGuard<'static, ()>;

fn lock_backend_registry() -> BackendRegistryGuard {
    #[cfg(feature = "cuda")]
    {
        zg_llama_native::lock_registry()
    }
    #[cfg(not(feature = "cuda"))]
    {
        crate::utils::lock_mutex(&LLAMA_BACKEND_ACCESS)
    }
}

struct InitializedBackend {
    backend: LlamaBackend,
    #[cfg(feature = "cuda")]
    directory: PathBuf,
}

pub(crate) struct LlamaCppEmbeddingModel {
    entry: LlamaCppConfig,
    info: EmbeddingModelInfo,
    model_cache_dir: PathBuf,
    device: Option<Device>,
    compute_runtime: ModelComputeRuntime,
    client: reqwest::Client,
    state: Mutex<Option<Arc<LoadedLlamaModel>>>,
}

struct LoadedLlamaModel {
    contexts: LlamaContextPool,
    model: Arc<LlamaModel>,
    model_path: PathBuf,
    gpu: bool,
    /// Explicit accelerators must never silently produce CPU vectors under an
    /// accelerator identity. Auto remains allowed to fall back for legacy
    /// compatibility; explicit Vulkan/CUDA/Metal do not.
    fail_closed: bool,
}

struct LlamaContextPool {
    model: Arc<LlamaModel>,
    state: StdMutex<LlamaContextPoolState>,
    changed: Condvar,
}

#[derive(Default)]
struct LlamaContextPoolState {
    workers: Vec<Arc<LlamaContextWorker>>,
    next_worker_id: usize,
}

struct LlamaContextWorker {
    busy: AtomicBool,
    sender: mpsc::Sender<LlamaWorkerMessage>,
    join: StdMutex<Option<JoinHandle<()>>>,
}

enum LlamaWorkerMessage {
    Embed(LlamaWorkerJob),
    Shutdown,
}

type IndexedEmbedding = (usize, Vec<f32>);
type LlamaWorkerResponse = Result<Vec<IndexedEmbedding>, String>;

struct LlamaWorkerJob {
    inputs: Vec<PreparedLlamaInput>,
    context_size: u32,
    batch_capacity: u32,
    threads: i32,
    signal: Option<CancellationToken>,
    response: mpsc::SyncSender<LlamaWorkerResponse>,
}

#[derive(Clone, Debug)]
struct PreparedLlamaInput {
    index: usize,
    tokens: Vec<LlamaToken>,
}

struct PreparedLlamaBatch {
    inputs: Vec<PreparedLlamaInput>,
    truncated: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LlamaContextProfile {
    context_size: u32,
    batch_capacity: u32,
    threads: i32,
}

struct LlamaWorkerLease<'a> {
    pool: &'a LlamaContextPool,
    worker: Arc<LlamaContextWorker>,
}

impl LlamaCppEmbeddingModel {
    pub(crate) fn new(
        entry: LlamaCppConfig,
        options: ModelConfig,
        compute_runtime: ModelComputeRuntime,
    ) -> Self {
        let model_cache_dir = options
            .cache_dir
            .or_else(|| env::var_os("ZVEC_GREP_MODEL_CACHE").map(PathBuf::from))
            .unwrap_or_else(|| default_model_cache(LocalModelBackend::LlamaCpp));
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
                Some(entry.context_size),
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
    ) -> Result<Arc<LoadedLlamaModel>, ModelError> {
        let mut state = self.state.lock().await;
        if let Some(model) = &*state {
            return Ok(Arc::clone(model));
        }
        let model = Arc::new(self.load_model(on_progress, signal).await?);
        *state = Some(Arc::clone(&model));
        Ok(model)
    }

    async fn load_model(
        &self,
        on_progress: Option<Arc<dyn Fn(ModelProgress) + Send + Sync>>,
        signal: Option<&CancellationToken>,
    ) -> Result<LoadedLlamaModel, ModelError> {
        let artifact = self
            .entry
            .download
            .artifacts
            .first()
            .ok_or_else(|| ModelError::internal("llama.cpp artifact metadata is missing"))?;
        let reporter = ModelDownloadProgressReporter::new(
            self.entry.reference,
            on_progress,
            [artifact.path.to_owned()],
        );
        reporter.start();
        let model_scope = self
            .model_cache_dir
            .join("modelscope")
            .join("llama-cpp")
            .join(self.entry.download.model_scope.repo.replace('/', "--"))
            .join(self.entry.download.model_scope.revision);
        let resolved = resolve_model_artifacts(
            &self.client,
            ResolveArtifacts {
                model: self.entry.reference,
                sources: [
                    ArtifactSource::hugging_face(
                        self.entry.download.hugging_face,
                        self.model_cache_dir.clone(),
                    )
                    .with_local_path(artifact.path, self.entry.cache_file),
                    ArtifactSource::model_scope(self.entry.download.model_scope, model_scope),
                ],
                artifacts: self.entry.download.artifacts,
                reporter: &reporter,
                signal,
            },
        )
        .await?;
        let path = resolved.paths.get(artifact.path).cloned().ok_or_else(|| {
            ModelError::storage_failure("Resolved llama.cpp model artifact is missing")
        })?;
        validate_gguf_file(&path, self.entry.uri).await?;
        let device = self.device;
        let reporter_for_load = reporter.clone();
        let model = self
            .compute_runtime
            .run(move || load_model_with_fallback(&path, device, &reporter_for_load))
            .await??;
        reporter.finish();
        Ok(model)
    }

    async fn fallback_to_cpu(
        &self,
        failed: Arc<LoadedLlamaModel>,
        on_progress: Option<Arc<dyn Fn(ModelProgress) + Send + Sync>>,
        cause: &ModelError,
    ) -> Result<Arc<LoadedLlamaModel>, ModelError> {
        let mut state = self.state.lock().await;
        if let Some(current) = &*state
            && !Arc::ptr_eq(current, &failed)
        {
            return Ok(Arc::clone(current));
        }
        let warning =
            format!("llama.cpp GPU embedding context failed ({cause}), falling back to CPU.");
        report_warning(self.entry.reference, on_progress.as_ref(), warning);
        let path = failed.model_path.clone();
        let previous = state.take();
        drop(previous);
        drop(failed);
        let loaded = Arc::new(
            self.compute_runtime
                .run(move || {
                    let registry = lock_backend_registry();
                    let backend = initialize_llama_backend(false, &registry)?;
                    load_cpu_model(backend, &path)
                })
                .await??,
        );
        *state = Some(Arc::clone(&loaded));
        Ok(loaded)
    }
}

#[async_trait]
impl EmbeddingModel for LlamaCppEmbeddingModel {
    fn info(&self) -> &EmbeddingModelInfo {
        &self.info
    }

    fn embedding_identity(&self) -> Option<String> {
        // `ZG_EMBEDDING_BACKEND_BUILD` is produced by build.rs from Cargo.lock
        // and the backend wrapper/native sources, so a backend upgrade or
        // implementation edit cannot silently reuse vectors from the old
        // embedding function.
        const BACKEND_BUILD: &str = env!("ZG_EMBEDDING_BACKEND_BUILD");
        // The catalog URI pins the artifact revision; include every declared
        // artifact digest plus the template/format and context limit because
        // each can change the vector for identical text.
        let mut artifacts = self
            .entry
            .download
            .artifacts
            .iter()
            .map(|artifact| format!("{}:{}:{}", artifact.path, artifact.size, artifact.sha256))
            .collect::<Vec<_>>();
        artifacts.sort();
        // CPU and accelerator executions do not produce bit-identical vectors
        // (FP16 shader arithmetic and kernel reduction order differ). Keep the
        // historical CPU identity unchanged, but bind an explicitly requested
        // accelerator to its own cross-pass reuse domain so a CPU sidecar cannot
        // be silently mixed into a GPU index (and vice versa).
        let device = match self.device {
            None | Some(Device::Cpu) => String::new(),
            Some(Device::Auto) => "|device=auto".to_owned(),
            Some(Device::Vulkan) => "|device=vulkan".to_owned(),
            Some(Device::Cuda) => "|device=cuda".to_owned(),
            Some(Device::Metal) => "|device=metal".to_owned(),
        };
        Some(format!(
            "llama-cpp-embedding-v3|backend_build={}|format={}|context={}|uri={}|artifacts={}{}",
            BACKEND_BUILD,
            self.entry.format,
            self.entry.context_size,
            self.entry.uri,
            artifacts.join(","),
            device,
        ))
    }

    async fn prepare(&self, options: EmbeddingPrepareOptions) -> Result<(), ModelError> {
        self.ensure_loaded(options.on_progress, options.signal.as_ref())
            .await
            .map(|_| ())
            .map_err(|error| embed_error(self.entry, error).shared())
    }

    async fn embed(
        &self,
        inputs: &[Vec<Content>],
        options: EmbeddingOptions,
    ) -> Result<EmbeddingResult, ModelError> {
        validate_inputs(&self.info, inputs)?;
        let on_progress = options.on_progress.clone();
        let model = self
            .ensure_loaded(options.on_progress, options.signal.as_ref())
            .await
            .map_err(|error| embed_error(self.entry, error))?;
        let purpose = options.purpose;
        let texts = inputs
            .iter()
            .map(|input| Ok(format_text(&input_text(input)?, purpose, self.entry.format)))
            .collect::<Result<Vec<_>, ModelError>>()?;
        let entry = self.entry;
        let signal = options.signal;
        let execution_concurrency = options.execution_concurrency.max(1);
        let loaded = Arc::clone(&model);
        let texts_for_first_attempt = texts.clone();
        let signal_for_first_attempt = signal.clone();
        let first = self
            .compute_runtime
            .run(move || {
                embed_texts(
                    &loaded,
                    &texts_for_first_attempt,
                    entry,
                    execution_concurrency,
                    signal_for_first_attempt.as_ref(),
                )
            })
            .await?;
        let result = match first {
            Ok(result) => result,
            Err(error) if model.gpu && !model.fail_closed => {
                let cpu = self
                    .fallback_to_cpu(model, on_progress, &error)
                    .await
                    .map_err(|fallback| embed_error(entry, fallback))?;
                self.compute_runtime
                    .run(move || {
                        embed_texts(&cpu, &texts, entry, execution_concurrency, signal.as_ref())
                    })
                    .await?
                    .map_err(|error| embed_error(entry, error))?
            }
            Err(error) => return Err(embed_error(entry, error)),
        };
        validate_result(&self.info, inputs.len(), &result)?;
        Ok(result)
    }
}

mod session;
use session::*;

#[cfg(test)]
mod tests;
