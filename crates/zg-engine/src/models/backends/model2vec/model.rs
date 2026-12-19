use crate::domain::Content;
use std::{
    env,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use async_trait::async_trait;
use rayon::prelude::*;
use serde_json::Value;
use tokenizers::Tokenizer;
#[cfg(test)]
use tokenizers::utils::parallelism::MaybeParallelIterator;
use tokio::{fs, sync::Mutex};
use tokio_util::sync::CancellationToken;

use crate::utils::atomic_write;
use crate::{
    domain::model::{
        EmbeddingModelInfo, EmbeddingPurpose, EmbeddingResult, ModelConfig, ModelInfo,
        ModelProgress,
    },
    models::{
        artifacts::{
            ArtifactSource, LocalModelBackend, ModelDownloadProgressReporter, ResolveArtifacts,
            default_model_cache, resolve_model_artifacts,
        },
        catalog::Model2VecConfig,
        runtime::ModelComputeRuntime,
        spi::{
            EmbeddingConcurrencyDefaults, EmbeddingModel, EmbeddingOptions,
            EmbeddingPrepareOptions, ModelError, input_text, validate_inputs, validate_result,
        },
    },
};

use super::safetensors::{StaticEmbeddingTable, load_static_embedding_table};
use fast_wordpiece::FastWordPiece;

mod fast_wordpiece;

pub(crate) struct Model2VecEmbeddingModel {
    entry: Model2VecConfig,
    info: EmbeddingModelInfo,
    model_cache_dir: PathBuf,
    compute_runtime: ModelComputeRuntime,
    dependencies: Arc<dyn Model2VecDependencies>,
    state: Mutex<ModelState>,
    profiler: OnceLock<Option<crate::profiling::Profiler>>,
}

#[derive(Default)]
struct ModelState {
    loaded: Option<Arc<LoadedModel>>,
}

struct LoadedModel {
    tokenizer: Arc<dyn TokenizerRuntime>,
    table: StaticEmbeddingTable,
}

impl Model2VecEmbeddingModel {
    pub(crate) fn new(
        entry: Model2VecConfig,
        options: ModelConfig,
        compute_runtime: ModelComputeRuntime,
    ) -> Self {
        Self::with_dependencies(
            entry,
            options,
            Arc::new(DefaultModel2VecDependencies::new()),
            compute_runtime,
        )
    }

    fn with_dependencies(
        entry: Model2VecConfig,
        options: ModelConfig,
        dependencies: Arc<dyn Model2VecDependencies>,
        compute_runtime: ModelComputeRuntime,
    ) -> Self {
        let model_cache_dir = options
            .cache_dir
            .or_else(|| env::var_os("ZVEC_GREP_MODEL_CACHE").map(PathBuf::from))
            .unwrap_or_else(|| default_model_cache(LocalModelBackend::Model2Vec));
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
            compute_runtime,
            dependencies,
            state: Mutex::new(ModelState::default()),
            profiler: OnceLock::new(),
        }
    }

    async fn ensure_loaded(
        &self,
        on_progress: Option<Arc<dyn Fn(ModelProgress) + Send + Sync>>,
        signal: Option<&CancellationToken>,
    ) -> Result<Arc<LoadedModel>, ModelError> {
        let mut state = self.state.lock().await;
        if let Some(loaded) = &state.loaded {
            return Ok(Arc::clone(loaded));
        }
        let loaded = Arc::new(self.load_model(on_progress, signal).await?);
        state.loaded = Some(Arc::clone(&loaded));
        Ok(loaded)
    }

    async fn load_model(
        &self,
        on_progress: Option<Arc<dyn Fn(ModelProgress) + Send + Sync>>,
        signal: Option<&CancellationToken>,
    ) -> Result<LoadedModel, ModelError> {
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
        let resolved = self
            .dependencies
            .resolve_artifacts(self.entry, &self.model_cache_dir, &reporter, signal)
            .await?;
        let model_path = resolved.model_path;
        let tokenizer_source = resolved
            .tokenizer_path
            .parent()
            .ok_or_else(|| ModelError::storage_failure("Tokenizer path has no parent"))?
            .to_path_buf();
        let config_path = tokenizer_source.join("tokenizer_config.json");
        if !is_usable_model_file(&config_path).await {
            tokio::task::spawn_blocking(move || {
                atomic_write(
                    &config_path,
                    b"{\"tokenizer_class\":\"PreTrainedTokenizer\"}\n",
                )
            })
            .await
            .map_err(|error| {
                ModelError::storage_failure("Unable to complete tokenizer config write")
                    .with_cause(error)
            })?
            .map_err(|error| {
                ModelError::storage_failure("Unable to write tokenizer config").with_cause(error)
            })?;
        }
        let table = self
            .dependencies
            .load_safetensors(
                &model_path,
                self.entry.embedding_tensor,
                self.entry.dimension,
            )
            .await?;
        let tokenizer = self.dependencies.load_tokenizer(&tokenizer_source).await?;
        reporter.finish();
        Ok(LoadedModel { tokenizer, table })
    }
}

#[async_trait]
impl EmbeddingModel for Model2VecEmbeddingModel {
    fn info(&self) -> &EmbeddingModelInfo {
        &self.info
    }

    fn embedding_identity(&self) -> Option<String> {
        let mut artifacts = self
            .entry
            .download
            .artifacts
            .iter()
            .map(|artifact| format!("{}:{}:{}", artifact.path, artifact.size, artifact.sha256))
            .collect::<Vec<_>>();
        artifacts.sort();
        Some(format!(
            "model2vec-embedding-v2|backend_build={}|repo={}@{}|model_file={}|tokenizer={}|tensor={}|normalize={}|query_prefix={:?}|document_prefix={:?}|artifacts={}",
            env!("ZG_EMBEDDING_BACKEND_BUILD"),
            self.entry.repo,
            self.entry.revision,
            self.entry.model_file,
            self.entry.tokenizer_file,
            self.entry.embedding_tensor,
            self.entry.normalize,
            self.entry.query_prefix,
            self.entry.document_prefix,
            artifacts.join(","),
        ))
    }

    fn concurrency_defaults(&self) -> EmbeddingConcurrencyDefaults {
        EmbeddingConcurrencyDefaults {
            initial: self.entry.default_concurrency.max(1),
            maximum: self.entry.default_concurrency.max(1),
        }
    }

    async fn prepare(&self, options: EmbeddingPrepareOptions) -> Result<(), ModelError> {
        self.ensure_loaded(options.on_progress, options.signal.as_ref())
            .await
            .map(|_| ())
            .map_err(ModelError::shared)
    }

    async fn embed(
        &self,
        inputs: &[Vec<Content>],
        options: EmbeddingOptions,
    ) -> Result<EmbeddingResult, ModelError> {
        validate_inputs(&self.info, inputs)?;
        // One profiler per model instance, created lazily on first use: the
        // alternative (one receipt file and writer thread per embed batch)
        // produced thousands of tiny receipts during a single index pass.
        let profiler = self.profiler.get_or_init(|| {
            crate::profiling::Profiler::from_env(
                "model2vec_embed",
                serde_json::json!({
                    "operation": "model2vec_embed",
                    "model": self.entry.model,
                    "repo": self.entry.repo,
                    "dimension": self.entry.dimension,
                    "normalize": self.entry.normalize,
                    "max_input_tokens": self.entry.max_input_tokens,
                    "max_batch_size": self.entry.max_batch_size
                }),
            )
        });
        let _profile_span = profiler.as_ref().map(|p| p.start("model2vec_embed", None));
        if let Some(profiler) = profiler {
            profiler.counter(
                "model2vec_input_count",
                u64::try_from(inputs.len()).unwrap_or(u64::MAX),
            );
        }
        let loaded = self
            .ensure_loaded(options.on_progress, options.signal.as_ref())
            .await?;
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
        let signal = options.signal;
        let entry = self.entry;
        let computation = self
            .compute_runtime
            .run(move || {
                embed_model2vec_texts(
                    &texts,
                    loaded.tokenizer.as_ref(),
                    &loaded.table,
                    entry.max_input_tokens,
                    entry.normalize,
                    signal.as_ref(),
                )
            })
            .await?;
        let result = computation.map_err(|cause| {
            cause.wrap(
                "Model2Vec embedding failed",
                Some(format!(
                    "model={} repo={}",
                    self.entry.reference, self.entry.repo
                )),
            )
        })?;
        validate_result(&self.info, inputs.len(), &result)?;
        Ok(result)
    }
}

#[async_trait]
trait Model2VecDependencies: Send + Sync {
    async fn resolve_artifacts(
        &self,
        entry: Model2VecConfig,
        model_cache_dir: &Path,
        reporter: &ModelDownloadProgressReporter,
        signal: Option<&CancellationToken>,
    ) -> Result<Model2VecResolvedArtifacts, ModelError>;

    async fn load_tokenizer(&self, source: &Path) -> Result<Arc<dyn TokenizerRuntime>, ModelError>;

    async fn load_safetensors(
        &self,
        path: &Path,
        tensor_name: &str,
        dimension: usize,
    ) -> Result<StaticEmbeddingTable, ModelError>;
}

struct Model2VecResolvedArtifacts {
    model_path: PathBuf,
    tokenizer_path: PathBuf,
}

trait TokenizerRuntime: Send + Sync {
    fn encode(&self, text: &str) -> Result<Vec<u32>, ModelError>;
    // Kept for the tokenizer parity tests; production tokenizes per text
    // inside the fused pooling pass.
    #[cfg(test)]
    fn encode_batch(&self, texts: &[String]) -> Result<Vec<Vec<u32>>, ModelError> {
        texts.par_iter().map(|text| self.encode(text)).collect()
    }
    fn unknown_token_id(&self) -> Option<u32>;
}

struct DefaultModel2VecDependencies {
    client: reqwest::Client,
}

impl DefaultModel2VecDependencies {
    fn new() -> Self {
        Self {
            client: reqwest::Client::new(),
        }
    }
}

#[async_trait]
impl Model2VecDependencies for DefaultModel2VecDependencies {
    async fn resolve_artifacts(
        &self,
        entry: Model2VecConfig,
        model_cache_dir: &Path,
        reporter: &ModelDownloadProgressReporter,
        signal: Option<&CancellationToken>,
    ) -> Result<Model2VecResolvedArtifacts, ModelError> {
        let local_model = file_name(entry.model_file)?;
        let hugging_face = model_cache_dir
            .join("model2vec")
            .join(entry.download.hugging_face.repo.replace('/', "--"))
            .join(entry.download.hugging_face.revision);
        let model_scope = model_cache_dir
            .join("modelscope")
            .join("model2vec")
            .join(entry.download.model_scope.repo.replace('/', "--"))
            .join(entry.download.model_scope.revision);
        let sources = [
            ArtifactSource::hugging_face(entry.download.hugging_face, hugging_face)
                .with_local_path(entry.model_file, local_model)
                .with_local_path(entry.tokenizer_file, "tokenizer/tokenizer.json"),
            ArtifactSource::model_scope(entry.download.model_scope, model_scope)
                .with_local_path(entry.model_file, local_model)
                .with_local_path(entry.tokenizer_file, "tokenizer/tokenizer.json"),
        ];
        let resolved = resolve_model_artifacts(
            &self.client,
            ResolveArtifacts {
                model: entry.reference,
                sources,
                artifacts: entry.download.artifacts,
                reporter,
                signal,
            },
        )
        .await?;
        Ok(Model2VecResolvedArtifacts {
            model_path: resolved
                .paths
                .get(entry.model_file)
                .cloned()
                .ok_or_else(|| {
                    ModelError::storage_failure("Resolved Model2Vec model artifact is missing")
                })?,
            tokenizer_path: resolved
                .paths
                .get(entry.tokenizer_file)
                .cloned()
                .ok_or_else(|| {
                    ModelError::storage_failure("Resolved Model2Vec tokenizer artifact is missing")
                })?,
        })
    }

    async fn load_tokenizer(&self, source: &Path) -> Result<Arc<dyn TokenizerRuntime>, ModelError> {
        let tokenizer_path = source.join("tokenizer.json");
        let tokenizer_json = fs::read(&tokenizer_path).await.map_err(|error| {
            ModelError::storage_failure(format!("Unable to read Model2Vec tokenizer: {error}"))
        })?;
        let mut tokenizer = Tokenizer::from_bytes(&tokenizer_json).map_err(|error| {
            ModelError::storage_failure("Unable to load Model2Vec tokenizer").with_cause(error)
        })?;
        // Indexing pools vectors independently, so BatchLongest padding is
        // unused. Disabling it avoids allocating padded IDs in encode_batch.
        tokenizer.with_padding(None);
        let config = serde_json::from_slice(&tokenizer_json).ok();
        let unknown_token_id = config
            .as_ref()
            .and_then(|config| resolve_unknown_token_id(&tokenizer, config));
        let ascii = config
            .as_ref()
            .and_then(|config| FastWordPiece::for_tokenizer(&tokenizer, config));
        Ok(Arc::new(HuggingFaceTokenizer {
            tokenizer,
            unknown_token_id,
            ascii,
        }))
    }

    async fn load_safetensors(
        &self,
        path: &Path,
        tensor_name: &str,
        dimension: usize,
    ) -> Result<StaticEmbeddingTable, ModelError> {
        load_static_embedding_table(path, tensor_name, dimension).await
    }
}

mod tokenizer;
use tokenizer::*;

#[cfg(test)]
mod tests;
