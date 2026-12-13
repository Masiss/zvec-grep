//! Session loading and execution-provider configuration (extracted from model.rs).

use super::*;

pub(super) fn resolve_execution_provider(device: Option<Device>) -> TransformersExecutionProvider {
    match device.or_else(crate::config::default_runtime_device) {
        None | Some(Device::Cpu) => TransformersExecutionProvider::Cpu,
        Some(Device::Metal | Device::Auto) if cfg!(target_os = "macos") => {
            TransformersExecutionProvider::Cpu
        }
        Some(Device::Metal) => TransformersExecutionProvider::CoreMl,
        Some(Device::Cuda) => TransformersExecutionProvider::Cuda,
        // ORT's CPU/MLAS path is both faster and substantially smaller than
        // CoreML for the catalog's quantized ONNX model on Apple Silicon.
        Some(Device::Auto) if cfg!(all(target_os = "windows", feature = "cuda")) => {
            // The official CUDA 12 runtime contains CPU and CUDA, not DirectML.
            TransformersExecutionProvider::Cuda
        }
        Some(Device::Auto) if cfg!(target_os = "windows") => {
            TransformersExecutionProvider::DirectMl
        }
        Some(Device::Auto) if cfg!(all(target_os = "linux", target_arch = "x86_64")) => {
            TransformersExecutionProvider::Cuda
        }
        Some(Device::Vulkan | Device::Auto) => TransformersExecutionProvider::WebGpu,
    }
}

pub(super) fn load_session(
    path: &Path,
    provider: TransformersExecutionProvider,
    prepacked_weights: &PrepackedWeights,
) -> Result<Session, ModelError> {
    let builder = Session::builder(&super::super::native_runtime::initialize()?)
        .map_err(|error| {
            ModelError::internal("Unable to configure ONNX embedding model").with_cause(error)
        })?
        .with_prepacked_weights(prepacked_weights)
        .map_err(|error| {
            ModelError::internal("Unable to share ONNX prepacked weights").with_cause(error)
        })?;
    let builder = configure_execution_provider(builder, provider)?;
    let mut builder = builder
        .with_optimization_level(GraphOptimizationLevel::All)
        .map_err(|error| {
            ModelError::internal("Unable to configure ONNX embedding model").with_cause(error)
        })?;
    builder.commit_from_file(path).map_err(|error| {
        ModelError::storage_failure(format!(
            "Unable to load {} ONNX embedding model",
            provider.name()
        ))
        .with_cause(error)
    })
}

pub(super) fn configure_execution_provider(
    builder: ort::session::builder::SessionBuilder,
    provider: TransformersExecutionProvider,
) -> Result<ort::session::builder::SessionBuilder, ModelError> {
    match provider {
        TransformersExecutionProvider::Cpu => Ok(builder),
        TransformersExecutionProvider::CoreMl => configure_coreml(builder),
        TransformersExecutionProvider::WebGpu => configure_webgpu(builder),
        TransformersExecutionProvider::Cuda => configure_cuda(builder),
        TransformersExecutionProvider::DirectMl => configure_directml(builder),
    }
}

#[cfg(target_os = "macos")]
pub(super) fn configure_coreml(
    builder: ort::session::builder::SessionBuilder,
) -> Result<ort::session::builder::SessionBuilder, ModelError> {
    builder
        .with_execution_providers([ort::ep::CoreML::default().build().error_on_failure()])
        .map_err(|error| {
            ModelError::internal("Unable to configure CoreML ONNX embedding model")
                .with_cause(error)
        })
}

#[cfg(not(target_os = "macos"))]
pub(super) fn configure_coreml(
    _builder: ort::session::builder::SessionBuilder,
) -> Result<ort::session::builder::SessionBuilder, ModelError> {
    Err(ModelError::unsupported(
        "CoreML ONNX accelerator is unavailable in this build",
    ))
}

#[cfg(feature = "vulkan")]
pub(super) fn configure_webgpu(
    builder: ort::session::builder::SessionBuilder,
) -> Result<ort::session::builder::SessionBuilder, ModelError> {
    builder
        .with_execution_providers([ort::ep::WebGPU::default().build().error_on_failure()])
        .map_err(|error| {
            ModelError::internal("Unable to configure WebGPU ONNX embedding model")
                .with_cause(error)
        })
}

#[cfg(not(feature = "vulkan"))]
pub(super) fn configure_webgpu(
    _builder: ort::session::builder::SessionBuilder,
) -> Result<ort::session::builder::SessionBuilder, ModelError> {
    Err(ModelError::unsupported(
        "WebGPU ONNX accelerator is unavailable in this build",
    ))
}

#[cfg(feature = "cuda")]
pub(super) fn configure_cuda(
    builder: ort::session::builder::SessionBuilder,
) -> Result<ort::session::builder::SessionBuilder, ModelError> {
    builder
        .with_execution_providers([ort::ep::CUDA::default().build().error_on_failure()])
        .map_err(|error| {
            ModelError::internal("Unable to configure CUDA ONNX embedding model").with_cause(error)
        })
}

#[cfg(not(feature = "cuda"))]
pub(super) fn configure_cuda(
    _builder: ort::session::builder::SessionBuilder,
) -> Result<ort::session::builder::SessionBuilder, ModelError> {
    Err(ModelError::unsupported(
        "CUDA ONNX accelerator is unavailable in this build",
    ))
}

#[cfg(target_os = "windows")]
pub(super) fn configure_directml(
    builder: ort::session::builder::SessionBuilder,
) -> Result<ort::session::builder::SessionBuilder, ModelError> {
    builder
        .with_execution_providers([ort::ep::DirectML::default().build().error_on_failure()])
        .map_err(|error| {
            ModelError::internal("Unable to configure DirectML ONNX embedding model")
                .with_cause(error)
        })
}

#[cfg(not(target_os = "windows"))]
pub(super) fn configure_directml(
    _builder: ort::session::builder::SessionBuilder,
) -> Result<ort::session::builder::SessionBuilder, ModelError> {
    Err(ModelError::unsupported(
        "DirectML ONNX accelerator is unavailable in this build",
    ))
}

pub(super) fn embed_batch(
    loaded: &LoadedTransformersModel,
    texts: &[String],
    entry: TransformersConfig,
    execution_concurrency: usize,
    signal: Option<&CancellationToken>,
    on_progress: Option<&Arc<dyn Fn(ModelProgress) + Send + Sync>>,
) -> Result<EmbeddingResult, ModelError> {
    check_cancelled(signal)?;
    let prepared = prepare_batch(&loaded.tokenizers, texts, entry)?;
    check_cancelled(signal)?;
    let provider = loaded.sessions.provider();
    let first = if provider == TransformersExecutionProvider::CoreMl {
        loaded
            .sessions
            .run_coreml_batched(prepared.clone(), entry, execution_concurrency, signal)
    } else {
        loaded.sessions.run(execution_concurrency, |session| {
            run_session(session, &prepared, entry, signal)
        })
    };
    match first {
        Ok(result) => Ok(result),
        Err(error) if provider != TransformersExecutionProvider::Cpu => {
            let warning = format!(
                "Transformers {} embedding inference failed ({}), falling back to CPU.",
                provider.name(),
                error
            );
            if let Some(on_progress) = on_progress {
                on_progress(ModelProgress::Warning {
                    model_ref: entry.reference.to_owned(),
                    message: warning,
                });
            } else {
                tracing::warn!("{warning}");
            }
            loaded.sessions.fallback_to_cpu()?;
            loaded.sessions.run(execution_concurrency, |session| {
                run_session(session, &prepared, entry, signal)
            })
        }
        Err(error) => Err(error),
    }
}

pub(super) fn merge_prepared_batches(batches: &[&PreparedBatch]) -> Result<PreparedBatch, ModelError> {
    let sequence_length = batches
        .iter()
        .map(|batch| batch.sequence_length)
        .max()
        .unwrap_or_default();
    let batch_size = batches.iter().map(|batch| batch.batch_size).sum::<usize>();
    if sequence_length == 0 || batch_size == 0 {
        return Err(ModelError::internal(
            "Unable to merge an empty CoreML embedding batch",
        ));
    }

    let capacity = batch_size.saturating_mul(sequence_length);
    let mut input_ids = Vec::with_capacity(capacity);
    let mut attention_mask = Vec::with_capacity(capacity);
    let mut token_type_ids = Vec::with_capacity(capacity);
    let mut position_ids = Vec::with_capacity(capacity);
    let mut truncated = Vec::new();
    let mut batch_offset = 0_usize;
    for batch in batches {
        for row in 0..batch.batch_size {
            append_padded_row(
                &mut input_ids,
                &batch.input_ids,
                row,
                batch.sequence_length,
                sequence_length,
                batch.padding_input_id,
            );
            append_padded_row(
                &mut attention_mask,
                &batch.attention_mask,
                row,
                batch.sequence_length,
                sequence_length,
                0,
            );
            append_padded_row(
                &mut token_type_ids,
                &batch.token_type_ids,
                row,
                batch.sequence_length,
                sequence_length,
                0,
            );
            append_padded_row(
                &mut position_ids,
                &batch.position_ids,
                row,
                batch.sequence_length,
                sequence_length,
                0,
            );
        }
        truncated.extend(batch.truncated.iter().map(|index| batch_offset + index));
        batch_offset += batch.batch_size;
    }

    Ok(PreparedBatch {
        input_ids,
        attention_mask,
        token_type_ids,
        position_ids,
        padding_input_id: batches[0].padding_input_id,
        batch_size,
        sequence_length,
        truncated,
    })
}

pub(super) fn append_padded_row(
    destination: &mut Vec<i64>,
    source: &[i64],
    row: usize,
    source_width: usize,
    destination_width: usize,
    padding: i64,
) {
    let start = row.saturating_mul(source_width);
    let end = start.saturating_add(source_width);
    destination.extend_from_slice(&source[start..end]);
    destination.resize(
        destination.len() + destination_width - source_width,
        padding,
    );
}

pub(super) fn complete_coreml_batch(
    requests: &[Arc<CoreMlBatchRequest>],
    active: &[Arc<CoreMlBatchRequest>],
    result: &EmbeddingResult,
) {
    let expected = active
        .iter()
        .map(|request| request.prepared.batch_size)
        .sum::<usize>();
    if result.vectors.len() != expected {
        let error = format!(
            "CoreML merged batch returned {} vectors for {expected} inputs",
            result.vectors.len()
        );
        for request in requests {
            complete_coreml_request(request, Err(error.clone()));
        }
        return;
    }

    let mut offset = 0_usize;
    for request in requests {
        let was_active = active
            .iter()
            .any(|active_request| Arc::ptr_eq(active_request, request));
        if !was_active {
            complete_coreml_request(
                request,
                Err("Transformers embedding was cancelled".to_owned()),
            );
            continue;
        }
        let end = offset + request.prepared.batch_size;
        let request_result = if request
            .signal
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            Err("Transformers embedding was cancelled".to_owned())
        } else {
            Ok(EmbeddingResult {
                vectors: result.vectors[offset..end].to_vec(),
                truncated: request.prepared.truncated.clone(),
            })
        };
        complete_coreml_request(request, request_result);
        offset = end;
    }
}

pub(super) fn complete_coreml_request(request: &CoreMlBatchRequest, result: Result<EmbeddingResult, String>) {
    *lock_std_mutex(&request.result) = Some(result);
    request.changed.notify_one();
}

pub(super) fn run_session(
    session: &mut Session,
    prepared: &PreparedBatch,
    entry: TransformersConfig,
    signal: Option<&CancellationToken>,
) -> Result<EmbeddingResult, ModelError> {
    check_cancelled(signal)?;
    let mut inputs = HashMap::<String, DynTensor>::new();
    for input in session.inputs() {
        let data = match input.name() {
            "input_ids" => prepared.input_ids.clone(),
            "attention_mask" => prepared.attention_mask.clone(),
            "token_type_ids" => prepared.token_type_ids.clone(),
            "position_ids" => prepared.position_ids.clone(),
            name => {
                return Err(ModelError::internal(format!(
                    "Unsupported ONNX embedding input: {name}"
                )));
            }
        };
        let tensor = Tensor::from_array(([prepared.batch_size, prepared.sequence_length], data))
            .map_err(|error| {
                ModelError::internal("Unable to create ONNX input tensor").with_cause(error)
            })?;
        inputs.insert(input.name().to_owned(), tensor.upcast());
    }
    let outputs = session.run(inputs).map_err(|error| {
        ModelError::internal("ONNX embedding inference failed").with_cause(error)
    })?;
    let named_output = outputs
        .get("last_hidden_state")
        .or_else(|| outputs.get("token_embeddings"))
        .or_else(|| outputs.get("sentence_embedding"));
    let output = if let Some(output) = named_output {
        output
    } else if outputs.len() > 0 {
        &outputs[0]
    } else {
        return Err(ModelError::internal(
            "ONNX embedding model returned no tensor",
        ));
    };
    let (shape, data) = output.try_extract_tensor::<f32>().map_err(|error| {
        ModelError::new(
            crate::EngineError::INTERNAL,
            "Transformers returned an unexpected tensor",
            None,
        )
        .with_cause(error)
    })?;
    let shape = shape.iter().copied().collect::<Vec<_>>();
    let data = data.to_vec();
    drop(outputs);
    check_cancelled(signal)?;
    let vectors = pool_output(
        &shape,
        &data,
        &prepared.attention_mask,
        prepared.batch_size,
        prepared.sequence_length,
        entry,
    )?;
    Ok(EmbeddingResult {
        vectors,
        truncated: prepared.truncated.clone(),
    })
}

pub(super) fn prepare_tokenizers(
    mut tokenizer: Tokenizer,
    entry: TransformersConfig,
) -> Result<PreparedTokenizers, ModelError> {
    // WordPiece cloning copies its vocabulary. Configure both immutable variants
    // once per loaded model so requests can share them without cloning or locks.
    tokenizer.with_padding(None);
    tokenizer
        .with_truncation(Some(TruncationParams {
            max_length: entry.max_input_tokens + 1,
            direction: TruncationDirection::Right,
            ..TruncationParams::default()
        }))
        .map_err(|error| tokenization_error(entry, error))?;
    let probe = tokenizer.clone();
    tokenizer
        .with_truncation(Some(TruncationParams {
            max_length: entry.max_input_tokens,
            direction: TruncationDirection::Right,
            ..TruncationParams::default()
        }))
        .map_err(|error| tokenization_error(entry, error))?;
    tokenizer.with_padding(Some(PaddingParams {
        strategy: PaddingStrategy::BatchLongest,
        direction: PaddingDirection::Right,
        ..PaddingParams::default()
    }));
    Ok(PreparedTokenizers {
        probe,
        inputs: tokenizer,
    })
}

pub(super) fn prepare_batch(
    tokenizers: &PreparedTokenizers,
    texts: &[String],
    entry: TransformersConfig,
) -> Result<PreparedBatch, ModelError> {
    let probe = tokenizers
        .probe
        .encode_batch(texts.to_vec(), true)
        .map_err(|error| tokenization_error(entry, error))?;
    let truncated = probe
        .iter()
        .enumerate()
        .filter_map(|(index, encoding)| {
            (encoding
                .get_attention_mask()
                .iter()
                .filter(|&&value| value != 0)
                .count()
                > entry.max_input_tokens)
                .then_some(index)
        })
        .collect::<Vec<_>>();

    let padding_input_id = i64::from(PaddingParams::default().pad_id);
    let encodings = tokenizers
        .inputs
        .encode_batch(texts.to_vec(), true)
        .map_err(|error| tokenization_error(entry, error))?;
    let sequence_length = encodings
        .first()
        .map(tokenizers::Encoding::len)
        .unwrap_or_default();
    if sequence_length == 0
        || encodings
            .iter()
            .any(|encoding| encoding.len() != sequence_length)
    {
        return Err(tokenization_error(
            entry,
            "tokenizer returned an unexpected batch shape",
        ));
    }
    let batch_size = encodings.len();
    let mut input_ids = Vec::with_capacity(batch_size * sequence_length);
    let mut attention_mask = Vec::with_capacity(batch_size * sequence_length);
    let mut token_type_ids = Vec::with_capacity(batch_size * sequence_length);
    let mut position_ids = Vec::with_capacity(batch_size * sequence_length);
    for encoding in &encodings {
        input_ids.extend(encoding.get_ids().iter().map(|&value| i64::from(value)));
        attention_mask.extend(
            encoding
                .get_attention_mask()
                .iter()
                .map(|&value| i64::from(value)),
        );
        token_type_ids.extend(
            encoding
                .get_type_ids()
                .iter()
                .map(|&value| i64::from(value)),
        );
        position_ids
            .extend((0..sequence_length).map(|value| i64::try_from(value).unwrap_or(i64::MAX)));
    }
    Ok(PreparedBatch {
        input_ids,
        attention_mask,
        token_type_ids,
        position_ids,
        padding_input_id,
        batch_size,
        sequence_length,
        truncated,
    })
}

pub(super) fn pool_output(
    shape: &[i64],
    data: &[f32],
    attention_mask: &[i64],
    batch_size: usize,
    sequence_length: usize,
    entry: TransformersConfig,
) -> Result<Vec<Vec<f32>>, ModelError> {
    let expected_batch = i64::try_from(batch_size).unwrap_or(i64::MAX);
    let expected_sequence = i64::try_from(sequence_length).unwrap_or(i64::MAX);
    let expected_dimension = i64::try_from(entry.dimension).unwrap_or(i64::MAX);
    let mut vectors = if shape == [expected_batch, expected_dimension] {
        if data.len() != batch_size * entry.dimension {
            return Err(invalid_tensor(entry, shape));
        }
        data.chunks_exact(entry.dimension)
            .map(<[f32]>::to_vec)
            .collect()
    } else if shape == [expected_batch, expected_sequence, expected_dimension] {
        if data.len() != batch_size * sequence_length * entry.dimension {
            return Err(invalid_tensor(entry, shape));
        }
        let mut vectors = Vec::with_capacity(batch_size);
        for batch_index in 0..batch_size {
            let mut vector = vec![0.0_f64; entry.dimension];
            if entry.pooling == "cls" {
                let offset = batch_index * sequence_length * entry.dimension;
                for (target, &value) in vector
                    .iter_mut()
                    .zip(&data[offset..offset + entry.dimension])
                {
                    *target = f64::from(value);
                }
            } else {
                let mut count = 0_u32;
                for token_index in 0..sequence_length {
                    if attention_mask[batch_index * sequence_length + token_index] == 0 {
                        continue;
                    }
                    count = count.saturating_add(1);
                    let offset = (batch_index * sequence_length + token_index) * entry.dimension;
                    for (target, &value) in vector
                        .iter_mut()
                        .zip(&data[offset..offset + entry.dimension])
                    {
                        *target += f64::from(value);
                    }
                }
                let divisor = f64::from(count.max(1));
                for value in &mut vector {
                    *value /= divisor;
                }
            }
            vectors.push(vector.into_iter().map(narrow_float).collect());
        }
        vectors
    } else {
        return Err(invalid_tensor(entry, shape));
    };
    if entry.normalize {
        for vector in &mut vectors {
            normalize(vector);
        }
    }
    if let Some((vector_index, value_index)) = vectors.iter().enumerate().find_map(|(i, vector)| {
        vector
            .iter()
            .position(|value| !value.is_finite())
            .map(|j| (i, j))
    }) {
        return Err(ModelError::new(
            crate::EngineError::INTERNAL,
            "Transformers returned a non-finite tensor value",
            Some(format!("index={vector_index} offset={value_index}")),
        ));
    }
    Ok(vectors)
}

pub(super) fn normalize(vector: &mut [f32]) {
    let squared_norm = vector
        .iter()
        .map(|&value| f64::from(value) * f64::from(value))
        .sum::<f64>();
    if squared_norm > 0.0 {
        let inverse = squared_norm.sqrt().recip();
        for value in vector {
            *value = narrow_float(f64::from(*value) * inverse);
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
pub(super) fn narrow_float(value: f64) -> f32 {
    value as f32
}

pub(super) fn invalid_tensor(entry: TransformersConfig, shape: &[i64]) -> ModelError {
    ModelError::new(
        crate::EngineError::INTERNAL,
        "Transformers returned an unexpected tensor",
        Some(format!(
            "expected=batchx{} actual={}",
            entry.dimension,
            shape
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join("x")
        )),
    )
}

pub(super) fn tokenization_error(entry: TransformersConfig, cause: impl std::fmt::Display) -> ModelError {
    ModelError::new(
        crate::EngineError::INTERNAL,
        "Transformers tokenization failed",
        Some(format!("model={} repo={}", entry.reference, entry.repo)),
    )
    .with_cause(cause)
}

pub(super) fn check_cancelled(signal: Option<&CancellationToken>) -> Result<(), ModelError> {
    if signal.is_some_and(CancellationToken::is_cancelled) {
        return Err(ModelError::cancelled(
            "Transformers embedding was cancelled",
        ));
    }
    Ok(())
}

pub(super) fn lock_session(session: &StdMutex<Session>) -> StdMutexGuard<'_, Session> {
    lock_std_mutex(session)
}

pub(super) fn lock_std_mutex<T>(mutex: &StdMutex<T>) -> StdMutexGuard<'_, T> {
    crate::utils::lock_mutex(&mutex)
}

pub(super) fn onnx_artifact(dtype: &str) -> Result<&'static str, ModelError> {
    match dtype {
        "fp32" => Ok("onnx/model.onnx"),
        "q8" => Ok("onnx/model_quantized.onnx"),
        "q4" => Ok("onnx/model_q4.onnx"),
        value => Err(ModelError::internal(format!(
            "Unsupported Transformers dtype: {value}"
        ))),
    }
}

