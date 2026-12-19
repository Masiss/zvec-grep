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

pub(super) fn load_cpu_model(
    backend: &LlamaBackend,
    path: &Path,
) -> Result<LoadedLlamaModel, ModelError> {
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

mod pool;
pub(super) use pool::*;
