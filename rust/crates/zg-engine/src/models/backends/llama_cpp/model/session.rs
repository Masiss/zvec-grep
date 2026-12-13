//! Llama model loading and context pool (extracted from model.rs).

use super::*;

pub(super) fn load_model_with_fallback(
    path: &Path,
    device: Option<Device>,
    reporter: &ModelDownloadProgressReporter,
) -> Result<LoadedLlamaModel, ModelError> {
    let device = resolve_device(device);
    let wants_gpu = !matches!(device, None | Some(Device::Cpu));
    let explicit_accelerator =
        matches!(device, Some(Device::Vulkan | Device::Cuda | Device::Metal));
    let registry = lock_backend_registry();
    let backend = initialize_llama_backend(wants_gpu, &registry)?;
    if wants_gpu {
        if let Some(selected) = select_gpu_device(device) {
            match load_gpu_model(backend, path, selected.index, explicit_accelerator) {
                Ok(model) => {
                    tracing::debug!(
                        requested_device = requested_device_name(device),
                        backend = %selected.backend,
                        gpu = %selected.name,
                        "llama.cpp GPU embedding backend selected"
                    );
                    return Ok(model);
                }
                Err(error) if explicit_accelerator => {
                    return Err(ModelError::internal(format!(
                        "explicit {} llama.cpp accelerator failed to initialize; refusing CPU fallback",
                        requested_device_name(device)
                    ))
                    .with_cause(error));
                }
                Err(error) => {
                    let warning =
                        format!("llama.cpp GPU model load failed ({error}), falling back to CPU.");
                    if !reporter.warning(warning.clone()) {
                        tracing::warn!("{warning}");
                    }
                }
            }
        } else if explicit_accelerator {
            return Err(ModelError::unsupported(format!(
                "explicit {} llama.cpp accelerator is unavailable; refusing CPU fallback",
                requested_device_name(device)
            )));
        } else {
            let warning = format!(
                "llama.cpp {} GPU backend is unavailable, falling back to CPU.",
                requested_device_name(device)
            );
            if !reporter.warning(warning.clone()) {
                tracing::warn!("{warning}");
            }
        }
    }

    load_cpu_model(backend, path)
}

pub(super) const fn resolve_device(device: Option<Device>) -> Option<Device> {
    if device.is_none() {
        crate::config::default_runtime_device()
    } else {
        device
    }
}

pub(super) fn load_gpu_model(
    backend: &LlamaBackend,
    path: &Path,
    device_index: usize,
    fail_closed: bool,
) -> Result<LoadedLlamaModel, ModelError> {
    let params = LlamaModelParams::default()
        .with_devices(&[device_index])
        .map_err(|error| {
            ModelError::internal("Unable to select llama.cpp GPU device").with_cause(error)
        })?
        .with_n_gpu_layers(u32::MAX);
    LlamaModel::load_from_file(backend, path, &params)
        .map(|model| loaded_llama_model(model, path, true, fail_closed))
        .map_err(|error| {
            ModelError::storage_failure("Unable to load llama.cpp GPU embedding model")
                .with_cause(error)
        })
}

pub(super) fn load_cpu_model(backend: &LlamaBackend, path: &Path) -> Result<LoadedLlamaModel, ModelError> {
    let params = cpu_model_params()?;
    LlamaModel::load_from_file(backend, path, &params)
        .map(|model| loaded_llama_model(model, path, false, false))
        .map_err(|error| {
            ModelError::storage_failure("Unable to load llama.cpp embedding model")
                .with_cause(error)
        })
}

pub(super) fn cpu_model_params() -> Result<LlamaModelParams, ModelError> {
    LlamaModelParams::default()
        .with_devices(&[])
        .map(|params| params.with_n_gpu_layers(0))
        .map_err(|error| {
            ModelError::internal("Unable to select llama.cpp CPU-only execution").with_cause(error)
        })
}

pub(super) fn loaded_llama_model(
    model: LlamaModel,
    path: &Path,
    gpu: bool,
    fail_closed: bool,
) -> LoadedLlamaModel {
    let model = Arc::new(model);
    LoadedLlamaModel {
        contexts: LlamaContextPool::new(Arc::clone(&model)),
        model,
        model_path: path.to_path_buf(),
        gpu,
        fail_closed,
    }
}

pub(super) fn select_gpu_device(device: Option<Device>) -> Option<LlamaBackendDevice> {
    let devices = list_llama_ggml_backend_devices();
    devices.into_iter().find(|candidate| {
        let backend = candidate.backend.to_ascii_lowercase();
        let name = candidate.name.to_ascii_lowercase();
        match device {
            Some(Device::Metal) => {
                backend == "mtl"
                    || backend.contains("metal")
                    || name.starts_with("mtl")
                    || name.contains("metal")
            }
            Some(Device::Vulkan) => backend.contains("vulkan") || name.contains("vulkan"),
            Some(Device::Cuda) => backend.contains("cuda") || name.contains("cuda"),
            Some(Device::Auto) => {
                matches!(
                    candidate.device_type,
                    LlamaBackendDeviceType::Gpu
                        | LlamaBackendDeviceType::IntegratedGpu
                        | LlamaBackendDeviceType::Accelerator
                ) || (!backend.contains("cpu") && !name.contains("cpu"))
            }
            None | Some(Device::Cpu) => false,
        }
    })
}

pub(super) const fn requested_device_name(device: Option<Device>) -> &'static str {
    match device {
        Some(Device::Auto) => "auto",
        Some(Device::Metal) => "metal",
        Some(Device::Vulkan) => "vulkan",
        Some(Device::Cuda) => "cuda",
        None | Some(Device::Cpu) => "cpu",
    }
}

pub(super) fn report_warning(
    model: &str,
    on_progress: Option<&Arc<dyn Fn(ModelProgress) + Send + Sync>>,
    message: String,
) {
    if let Some(on_progress) = on_progress {
        on_progress(ModelProgress::Warning {
            model_ref: model.to_owned(),
            message,
        });
    } else {
        tracing::warn!("{message}");
    }
}

pub(super) fn threads_per_context(gpu: bool, execution_concurrency: usize) -> i32 {
    if gpu || execution_concurrency <= 1 {
        return 0;
    }
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let threads = (cores / execution_concurrency).max(1);
    i32::try_from(threads).unwrap_or(i32::MAX)
}

pub(super) fn embed_texts(
    loaded: &LoadedLlamaModel,
    texts: &[String],
    entry: LlamaCppConfig,
    execution_concurrency: usize,
    signal: Option<&CancellationToken>,
) -> Result<EmbeddingResult, ModelError> {
    check_cancelled(signal)?;
    let context_size = entry
        .context_size
        .min(loaded.model.n_ctx_train() as usize)
        .max(1);
    let context_size_u32 = u32::try_from(context_size).map_err(|error| {
        ModelError::internal("llama.cpp context size is too large").with_cause(error)
    })?;
    let mut truncated = Vec::new();
    let mut inputs = Vec::with_capacity(texts.len());
    for (index, text) in texts.iter().enumerate() {
        check_cancelled(signal)?;
        let mut tokens = loaded
            .model
            .str_to_token(text, AddBos::Always)
            .map_err(|error| {
                ModelError::internal("Unable to tokenize llama.cpp embedding input")
                    .with_cause(error)
            })?;
        if tokens.len() > context_size {
            let final_token = tokens.last().copied();
            tokens.truncate(context_size.saturating_sub(4).max(1));
            if let Some(final_token) = final_token.filter(|token| {
                loaded.model.is_eog_token(*token) || *token == loaded.model.token_sep()
            }) && tokens.last() != Some(&final_token)
            {
                tokens.push(final_token);
            }
            truncated.push(index);
        }
        inputs.push(PreparedLlamaInput { index, tokens });
    }
    let context_workers = physical_context_worker_limit(loaded.gpu, execution_concurrency);
    let threads = threads_per_context(loaded.gpu, context_workers);
    loaded.contexts.run(
        PreparedLlamaBatch { inputs, truncated },
        context_size_u32,
        context_workers,
        threads,
        signal,
    )
}

pub(super) fn physical_context_worker_limit(_gpu: bool, requested: usize) -> usize {
    requested.clamp(1, crate::models::runtime::LOCAL_CONCURRENCY_CAP)
}

impl LlamaContextPool {
    pub(super) fn new(model: Arc<LlamaModel>) -> Self {
        Self {
            model,
            state: StdMutex::new(LlamaContextPoolState::default()),
            changed: Condvar::new(),
        }
    }

    pub(super) fn run(
        &self,
        prepared: PreparedLlamaBatch,
        context_size: u32,
        max_workers: usize,
        threads: i32,
        signal: Option<&CancellationToken>,
    ) -> Result<EmbeddingResult, ModelError> {
        check_cancelled(signal)?;
        let PreparedLlamaBatch { inputs, truncated } = prepared;
        let input_count = inputs.len();
        let desired_workers = max_workers.max(1).min(input_count.max(1));
        let workers = self.lease_workers(max_workers.max(1), desired_workers, signal)?;
        let worker_count = workers.len();
        let mut chunks = (0..worker_count).map(|_| Vec::new()).collect::<Vec<_>>();
        for (offset, input) in inputs.into_iter().enumerate() {
            chunks[offset % worker_count].push(input);
        }

        let mut pending = Vec::with_capacity(worker_count);
        let mut first_error = None;
        for (worker, chunk) in workers.into_iter().zip(chunks) {
            let batch_capacity = llama_batch_capacity(
                chunk
                    .iter()
                    .map(|input| input.tokens.len())
                    .max()
                    .unwrap_or(1),
                context_size,
            )?;
            let (response, receiver) = mpsc::sync_channel(1);
            let job = LlamaWorkerJob {
                inputs: chunk,
                context_size,
                batch_capacity,
                threads,
                signal: signal.cloned(),
                response,
            };
            if worker
                .worker
                .sender
                .send(LlamaWorkerMessage::Embed(job))
                .is_err()
            {
                first_error.get_or_insert_with(|| {
                    ModelError::internal("llama.cpp context worker stopped unexpectedly")
                });
                continue;
            }
            pending.push((receiver, worker));
        }

        let mut vectors = (0..input_count).map(|_| None).collect::<Vec<_>>();
        for (receiver, worker) in pending {
            let result = receiver.recv().map_err(|error| {
                ModelError::internal("llama.cpp context worker failed").with_cause(error)
            });
            drop(worker);
            match result {
                Ok(Ok(worker_vectors)) => {
                    for (index, vector) in worker_vectors {
                        if let Some(target) = vectors.get_mut(index) {
                            *target = Some(vector);
                        }
                    }
                }
                Ok(Err(error)) => {
                    first_error.get_or_insert_with(|| ModelError::internal(error));
                }
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        let vectors = vectors
            .into_iter()
            .enumerate()
            .map(|(index, vector)| {
                vector.ok_or_else(|| {
                    ModelError::internal(format!(
                        "llama.cpp context worker returned no vector for input {index}"
                    ))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(EmbeddingResult { vectors, truncated })
    }

    pub(super) fn lease_workers(
        &self,
        max_workers: usize,
        desired_workers: usize,
        signal: Option<&CancellationToken>,
    ) -> Result<Vec<LlamaWorkerLease<'_>>, ModelError> {
        loop {
            check_cancelled(signal)?;
            let mut state = lock_llama_mutex(&self.state);
            let mut selected = state
                .workers
                .iter()
                .filter(|worker| {
                    worker
                        .busy
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                })
                .map(Arc::clone)
                .take(desired_workers)
                .collect::<Vec<_>>();

            let mut create_error = None;
            while selected.len() < desired_workers && state.workers.len() < max_workers {
                match self.create_worker(&mut state) {
                    Ok(worker) => {
                        worker.busy.store(true, Ordering::Release);
                        state.workers.push(Arc::clone(&worker));
                        selected.push(worker);
                    }
                    Err(error) => {
                        create_error = Some(error);
                        break;
                    }
                }
            }
            if !selected.is_empty() {
                drop(state);
                return Ok(selected
                    .into_iter()
                    .map(|worker| LlamaWorkerLease { pool: self, worker })
                    .collect());
            }
            if let Some(error) = create_error {
                return Err(error);
            }
            let (guard, _) = self
                .changed
                .wait_timeout(state, Duration::from_millis(10))
                .unwrap_or_else(PoisonError::into_inner);
            drop(guard);
        }
    }

    pub(super) fn create_worker(
        &self,
        state: &mut LlamaContextPoolState,
    ) -> Result<Arc<LlamaContextWorker>, ModelError> {
        let worker_id = state.next_worker_id;
        state.next_worker_id = state.next_worker_id.saturating_add(1);
        let model = Arc::clone(&self.model);
        let (sender, receiver) = mpsc::channel();
        let join = thread::Builder::new()
            .name(format!("zg-llama-context-{worker_id}"))
            .spawn(move || llama_context_worker(&model, &receiver))
            .map_err(|error| {
                ModelError::internal("Unable to create llama.cpp context worker").with_cause(error)
            })?;
        Ok(Arc::new(LlamaContextWorker {
            busy: AtomicBool::new(false),
            sender,
            join: StdMutex::new(Some(join)),
        }))
    }
}

impl Drop for LlamaContextPool {
    fn drop(&mut self) {
        let workers = {
            let state = self.state.get_mut().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut state.workers)
        };
        for worker in &workers {
            let _ = worker.sender.send(LlamaWorkerMessage::Shutdown);
        }
        for worker in workers {
            if let Some(join) = lock_llama_mutex(&worker.join).take() {
                let _ = join.join();
            }
        }
    }
}

impl Drop for LlamaWorkerLease<'_> {
    fn drop(&mut self) {
        self.worker.busy.store(false, Ordering::Release);
        self.pool.changed.notify_one();
    }
}

pub(super) fn llama_context_worker(model: &LlamaModel, receiver: &mpsc::Receiver<LlamaWorkerMessage>) {
    let mut context = None;
    let mut profile = None;
    while let Ok(message) = receiver.recv() {
        let LlamaWorkerMessage::Embed(job) = message else {
            break;
        };
        let desired = LlamaContextProfile {
            context_size: job.context_size,
            batch_capacity: job.batch_capacity,
            threads: job.threads,
        };
        let reusable = profile.is_some_and(|current: LlamaContextProfile| {
            current.context_size == desired.context_size
                && current.threads == desired.threads
                && current.batch_capacity >= desired.batch_capacity
        });
        if !reusable {
            context = None;
            profile = None;
            match create_llama_context(model, desired) {
                Ok(created) => {
                    context = Some(created);
                    profile = Some(desired);
                }
                Err(error) => {
                    let _ = job.response.send(Err(error.to_string()));
                    continue;
                }
            }
        }
        let result = context
            .as_mut()
            .ok_or_else(|| "llama.cpp context worker has no context".to_owned())
            .and_then(|context| {
                run_llama_worker_job(context, &job).map_err(|error| error.to_string())
            });
        let _ = job.response.send(result);
    }
}

pub(super) fn create_llama_context(
    model: &LlamaModel,
    profile: LlamaContextProfile,
) -> Result<LlamaContext<'_>, ModelError> {
    let registry = lock_backend_registry();
    let architecture = model
        .meta_val_str("general.architecture")
        .map_err(|error| {
            ModelError::internal("Unable to read llama.cpp model architecture").with_cause(error)
        })?;
    let params = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(profile.context_size))
        .with_n_batch(profile.batch_capacity)
        .with_n_ubatch(llama_micro_batch_capacity(
            &architecture,
            profile.batch_capacity,
        ))
        .with_n_threads(profile.threads)
        .with_n_threads_batch(profile.threads)
        .with_embeddings(true);
    model
        .new_context(initialize_llama_backend(false, &registry)?, params)
        .map_err(|error| {
            ModelError::internal("Unable to create llama.cpp embedding context").with_cause(error)
        })
}

pub(super) fn llama_micro_batch_capacity(architecture: &str, batch_capacity: u32) -> u32 {
    if encoder_requires_full_ubatch(architecture) {
        // Non-causal encoders must process the whole input in one physical
        // batch. Splitting at 256 tokens triggers a native assertion.
        batch_capacity.max(1)
    } else {
        batch_capacity.clamp(1, 256)
    }
}

// Product builds keep the historical gemma-embedding-only special case. The
// E4 experiment adds the other non-causal encoder architectures it evaluates.
#[cfg(feature = "e4-experiment")]
pub(super) fn encoder_requires_full_ubatch(architecture: &str) -> bool {
    matches!(
        architecture,
        "gemma-embedding"
            | "bert"
            | "nomic-bert"
            | "jina-bert-v2"
            | "jina-bert-v3"
            | "modern-bert"
            | "neo-bert"
            | "eurobert"
            | "t5encoder"
    )
}

#[cfg(not(feature = "e4-experiment"))]
pub(super) fn encoder_requires_full_ubatch(architecture: &str) -> bool {
    matches!(architecture, "gemma-embedding")
}

pub(super) fn run_llama_worker_job(
    context: &mut LlamaContext<'_>,
    job: &LlamaWorkerJob,
) -> Result<Vec<(usize, Vec<f32>)>, ModelError> {
    let mut vectors = Vec::with_capacity(job.inputs.len());
    for input in &job.inputs {
        check_cancelled(job.signal.as_ref())?;
        context.clear_kv_cache();
        let mut batch = LlamaBatch::new(input.tokens.len(), 1);
        batch
            .add_sequence(&input.tokens, 0, false)
            .map_err(|error| {
                ModelError::internal("Unable to prepare llama.cpp embedding batch")
                    .with_cause(error)
            })?;
        context.decode(&mut batch).map_err(|error| {
            ModelError::internal("llama.cpp embedding inference failed").with_cause(error)
        })?;
        let vector = context.embeddings_seq_ith(0).map_err(|error| {
            ModelError::internal("Unable to read llama.cpp embedding output").with_cause(error)
        })?;
        vectors.push((input.index, vector.to_vec()));
    }
    Ok(vectors)
}

pub(super) fn llama_batch_capacity(token_count: usize, context_size: u32) -> Result<u32, ModelError> {
    let required = u32::try_from(token_count.max(1)).map_err(|error| {
        ModelError::internal("llama.cpp embedding batch is too large").with_cause(error)
    })?;
    let rounded = required.checked_next_power_of_two().unwrap_or(context_size);
    Ok(rounded.max(32.min(context_size)).min(context_size))
}

pub(super) fn lock_llama_mutex<T>(mutex: &StdMutex<T>) -> StdMutexGuard<'_, T> {
    crate::utils::lock_mutex(&mutex)
}

pub(super) fn format_text(text: &str, purpose: EmbeddingPurpose, format: &str) -> String {
    match format {
        "qwen3" => match purpose {
            EmbeddingPurpose::Query => {
                format!("Instruct: Retrieve relevant documents for the given query\nQuery: {text}")
            }
            EmbeddingPurpose::Document => text.to_owned(),
        },
        // Models with symmetric embeddings and no instruction prefix.
        "none" => text.to_owned(),
        // CodeRankEmbed requires this instruction on queries only.
        "coderank" => match purpose {
            EmbeddingPurpose::Query => {
                format!("Represent this query for searching relevant code: {text}")
            }
            EmbeddingPurpose::Document => text.to_owned(),
        },
        _ => match purpose {
            EmbeddingPurpose::Query => format!("task: search result | query: {text}"),
            EmbeddingPurpose::Document => format!("title: none | text: {text}"),
        },
    }
}

pub(super) fn embed_error(entry: LlamaCppConfig, cause: ModelError) -> ModelError {
    cause.wrap(
        "llama.cpp embedding failed",
        Some(format!("model={}", entry.reference)),
    )
}

// Called only while the registry guard is held. Explicit CPU ignores
// GGML_BACKEND_PATH: it must not load an arbitrary out-of-tree GPU plugin.
// GPU requests retain the upstream loader's override behavior subject to the
// driver preflight in backend_loading (custom architectures get no SM86 waiver).
pub(super) fn initialize_llama_backend(
    wants_gpu: bool,
    registry: &BackendRegistryGuard,
) -> Result<&'static LlamaBackend, ModelError> {
    #[cfg(not(feature = "cuda"))]
    let _ = registry;
    let result = LLAMA_BACKEND.initialize(
        wants_gpu,
        || {
            #[cfg(feature = "cuda")]
            let directory = load_packaged_cpu_backend(registry)?;
            LlamaBackend::init()
                .map_err(|error| error.to_string())
                .map(|mut backend| {
                    if tracing::enabled!(tracing::Level::DEBUG) {
                        // Preserve native offload evidence for --debug / GPU CI.
                        llama_cpp_2::send_logs_to_tracing(llama_cpp_2::LogOptions::default());
                    } else {
                        backend.void_logs();
                    }
                    InitializedBackend {
                        backend,
                        #[cfg(feature = "cuda")]
                        directory,
                    }
                })
        },
        |core| {
            #[cfg(not(feature = "cuda"))]
            let _ = core;
            #[cfg(feature = "cuda")]
            super::backend_loading::load(&core.directory);
        },
    );
    match result {
        Ok(core) => Ok(&core.backend),
        Err(error) => {
            Err(ModelError::internal("Unable to initialize llama.cpp backend").with_cause(error))
        }
    }
}

#[cfg(feature = "cuda")]
pub(super) fn load_packaged_cpu_backend(registry: &BackendRegistryGuard) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Some(path) = env::var_os("ZVEC_GREP_NATIVE_LIB_DIR") {
        candidates.push(PathBuf::from(path));
    }
    if let Ok(executable) = env::current_exe()
        && let Some(directory) = executable.parent()
    {
        if let Some(root) = directory.parent() {
            let packaged = root.join("lib");
            if packaged.is_dir() {
                candidates.push(packaged);
            }
        }
        candidates.push(directory.to_path_buf());
    }
    if let Some(directory) = BACKENDS_DIR {
        candidates.push(PathBuf::from(directory));
    }

    for directory in candidates {
        if directory.to_str().is_none() || !contains_ggml_backend(&directory) {
            continue;
        }
        registry.load_cpu_backend(&directory)?;
        tracing::debug!(path = %directory.display(), "llama.cpp CPU backend library loaded");
        return Ok(directory);
    }

    Err("Unable to locate packaged llama.cpp backend modules; keep them under ../lib relative to zg or set ZVEC_GREP_NATIVE_LIB_DIR".to_owned())
}

#[cfg(feature = "cuda")]
pub(super) fn contains_ggml_backend(directory: &Path) -> bool {
    std::fs::read_dir(directory).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            (name.starts_with("libggml-cpu") || name.starts_with("ggml-cpu"))
                && (name.contains(".so") || name.ends_with(".dylib") || name.ends_with(".dll"))
        })
    })
}

pub(super) fn check_cancelled(signal: Option<&CancellationToken>) -> Result<(), ModelError> {
    if signal.is_some_and(CancellationToken::is_cancelled) {
        return Err(ModelError::cancelled("llama.cpp embedding was cancelled"));
    }
    Ok(())
}

pub(super) async fn validate_gguf_file(path: &Path, uri: &str) -> Result<(), ModelError> {
    use tokio::io::AsyncReadExt;

    let metadata = fs::metadata(path).await.map_err(|error| {
        ModelError::storage_failure("Unable to inspect llama.cpp model artifact").with_cause(error)
    })?;
    let mut file = fs::File::open(path).await.map_err(|error| {
        ModelError::storage_failure("Unable to open llama.cpp model artifact").with_cause(error)
    })?;
    let mut data = vec![0_u8; 512];
    let read = file.read(&mut data).await.map_err(|error| {
        ModelError::storage_failure("Unable to inspect llama.cpp model header").with_cause(error)
    })?;
    data.truncate(read);
    if data.starts_with(b"GGUF") {
        return Ok(());
    }
    let size_kb = metadata.len() / 1_024;
    let sniff = String::from_utf8_lossy(&data).to_lowercase();
    let is_html = sniff.contains("<!doctype") || sniff.contains("<html");
    let got = String::from_utf8_lossy(&data[..data.len().min(4)]);
    fs::remove_file(path).await.map_err(|error| {
        ModelError::storage_failure("Unable to remove invalid llama.cpp model artifact")
            .with_cause(error)
    })?;
    if is_html {
        return Err(ModelError::new(
            crate::EngineError::STORAGE_FAILURE,
            "Downloaded local embedding model is HTML, not GGUF",
            Some(format!(
                "model={uri} path={} sizeKB={size_kb}",
                path.display()
            )),
        ));
    }
    Err(ModelError::new(
        crate::EngineError::STORAGE_FAILURE,
        "Local embedding model is not a valid GGUF file",
        Some(format!(
            "model={uri} path={} expected=GGUF actual={got} sizeKB={size_kb}",
            path.display()
        )),
    ))
}

