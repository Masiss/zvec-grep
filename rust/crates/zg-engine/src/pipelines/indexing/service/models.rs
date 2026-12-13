use std::env;

use crate::{
    EngineError,
    api::index::{IndexOptions, options::EmbeddingModelSpec},
    domain::{
        IndexDescriptor, Workspace,
        model::{Device, EncryptedApiKey, ModelConfig},
    },
    models::{
        ModelError, ModelRuntimeLease, ModelRuntimeManager, ModelRuntimeRequest,
        ResolveEmbeddingReferenceOptions, resolve_embedding_reference,
    },
    utils::resolve_directory,
    workspace::credentials::decrypt_api_key,
};

use super::device_change_requires_rebuild;

const DEFAULT_LOCAL_EMBEDDING: &str = "local/potion-code-16m-v2";

pub(super) fn normalize_model_paths(options: &mut IndexOptions) -> Result<(), EngineError> {
    for cache_dir in options
        .model_cache
        .as_mut()
        .or_else(|| {
            options
                .embedding
                .as_mut()
                .and_then(|spec| spec.cache_dir.as_mut())
        })
        .into_iter()
        .chain(options.runtime_model_cache.iter_mut())
    {
        *cache_dir = std::path::absolute(&*cache_dir).map_err(|error| {
            EngineError::from_io("failed to resolve model cache directory", &error)
        })?;
    }
    let saved_cache_dir = options.model_cache.as_ref().or_else(|| {
        options
            .embedding
            .as_ref()
            .and_then(|embedding| embedding.cache_dir.as_ref())
    });
    if let Some(cache_dir) = saved_cache_dir
        && cache_dir.to_str().is_none()
    {
        return Err(EngineError::invalid_argument(format!(
            "cannot save model cache directory '{}': path is not valid Unicode",
            cache_dir.display(),
        )));
    }
    Ok(())
}

pub(super) struct IndexModels {
    pub(super) runtimes: Vec<ModelRuntimeLease>,
    pub(super) descriptor: IndexDescriptor,
}

pub(super) fn acquire_index_models(
    models: &ModelRuntimeManager,
    existing: Option<&Workspace>,
    options: &IndexOptions,
) -> Result<IndexModels, EngineError> {
    let model = acquire_model(models, existing, options)?;
    let descriptor = IndexDescriptor::new(
        model.info().clone(),
        std::collections::BTreeMap::new(),
        std::collections::BTreeMap::new(),
        crate::domain::FTS_CONFIG,
    )?;
    if !descriptor
        .content_indexes()
        .iter()
        .any(|index| index.kind == crate::domain::ContentKind::Text)
    {
        return Err(EngineError::unsupported(
            "text indexing requires a model that supports text content",
        ));
    }
    Ok(IndexModels {
        runtimes: vec![model],
        descriptor,
    })
}

pub(super) fn validate_model_options(
    reference: &str,
    options: &IndexOptions,
) -> Result<(), EngineError> {
    if let Some(embedding) = &options.embedding
        && embedding.revision.is_some()
    {
        return Err(EngineError::unsupported(
            "embedding revision overrides are not supported by the catalog-backed runtime",
        ));
    }
    let local = reference.split('/').next() == Some("local");
    if (!local && options.device.is_some()) || (local && options.endpoint.is_some()) {
        return Err(EngineError::invalid_argument(
            "device requires a local model; endpoint requires a remote model",
        ));
    }
    Ok(())
}

pub(super) fn resolve_connection(
    reference: &str,
    provider: &str,
    local: bool,
    existing: Option<&Workspace>,
    existing_runtime: Option<&ModelConfig<EncryptedApiKey>>,
    options: &IndexOptions,
    config: &crate::config::GlobalConfig,
) -> Result<(Option<String>, Option<String>), EngineError> {
    let requested_key = options
        .runtime_api_key
        .as_ref()
        .or(options.api_key.as_ref());
    let saved_key = if local || requested_key.is_some() {
        None
    } else if let (Some(workspace), Some(runtime)) = (existing, existing_runtime) {
        runtime
            .api_key
            .as_ref()
            .map(|key| decrypt_api_key(key, workspace.layout(), reference))
            .transpose()?
    } else {
        None
    };
    let api_key = if local {
        None
    } else {
        requested_key
            .cloned()
            .or(saved_key)
            .or_else(|| config.provider_api_key(provider).map(str::to_owned))
            .or_else(environment_api_key)
    };
    let endpoint = options.endpoint.clone().or_else(|| {
        options
            .embedding
            .as_ref()
            .and_then(|embedding| embedding.endpoint.clone())
            .or_else(|| existing_runtime.and_then(|runtime| runtime.endpoint.clone()))
    });
    let endpoint = if local {
        endpoint
    } else {
        let endpoint = crate::authorization::remote_endpoint(reference, endpoint.as_deref())?;
        let root = resolve_directory(options.root.as_deref())?;
        crate::authorization::require_with_targets(
            &root,
            reference,
            &endpoint,
            options.allow_remote,
            &options.authorized_remote,
        )?;
        Some(endpoint)
    };
    Ok((api_key, endpoint))
}

pub(super) fn acquire_model(
    models: &ModelRuntimeManager,
    existing: Option<&Workspace>,
    options: &IndexOptions,
) -> Result<ModelRuntimeLease, EngineError> {
    let reference = embedding_reference(existing, options.embedding.as_ref())?;
    validate_model_options(&reference, options)?;
    let config = crate::config::GlobalConfig::load()?;
    let provider = reference.split('/').next().unwrap_or_default();
    let local = provider == "local";
    let existing_index = existing.and_then(|workspace| workspace.index().descriptor());
    let existing_runtime =
        existing_index.and_then(|index| index.embedding_configs().get(&reference));
    let (api_key, endpoint) = resolve_connection(
        &reference,
        provider,
        local,
        existing,
        existing_runtime,
        options,
        &config,
    )?;
    let mut device = if local {
        crate::config::runtime_device(
            &config,
            &reference,
            options
                .runtime_device
                .or(options.device)
                .or_else(|| options.embedding.as_ref().map(|e| e.device)),
            existing_runtime.and_then(|runtime| runtime.device),
        )?
    } else {
        None
    };
    if device == Some(Device::Auto) {
        // Auto is only safe for a refresh of an already-device-bound index: it
        // resolves to that index's concrete saved device and cannot relabel a
        // new or unknown-device index. A first build must select explicitly.
        let saved = existing_runtime.and_then(|runtime| runtime.device);
        if let Some(existing_device) = saved.filter(|saved| *saved != Device::Auto) {
            device = Some(existing_device);
        } else if options.device.is_none() && options.runtime_device.is_none() {
            // No device was selected. Auto is the catalog's placeholder, not an
            // explicit accelerator request; bind a new index to portable CPU.
            device = Some(Device::Cpu);
        } else {
            return Err(EngineError::invalid_argument(
                "Auto device cannot create or relabel an index without a saved execution device",
            )
            .with_help("Use an explicit --device cpu, vulkan, cuda, or metal."));
        }
    }
    if device_change_requires_rebuild(
        existing_runtime.and_then(|runtime| runtime.device),
        device,
        options.rebuild,
    ) {
        return Err(EngineError::invalid_argument(
            "existing index was built with a different embedding device",
        )
        .with_help("Rebuild the index with `zg --index --rebuild` or use the same --device."));
    }
    models
        .acquire(ModelRuntimeRequest::new(
            reference.clone(),
            ModelConfig {
                api_key,
                endpoint,
                cache_dir: crate::config::model_cache(
                    &config,
                    options
                        .runtime_model_cache
                        .clone()
                        .or_else(|| options.model_cache.clone())
                        .or_else(|| options.embedding.as_ref().and_then(|e| e.cache_dir.clone())),
                    existing_runtime.and_then(|runtime| runtime.cache_dir.clone()),
                ),
                device,
            },
            options.embedding_concurrency,
        ))
        .map_err(ModelError::into_engine_error)
}

pub(crate) fn embedding_reference(
    existing: Option<&Workspace>,
    requested: Option<&EmbeddingModelSpec>,
) -> Result<String, EngineError> {
    let config = crate::config::GlobalConfig::load()?;
    resolve_embedding_reference(ResolveEmbeddingReferenceOptions {
        explicit: requested.map(|embedding| embedding.reference.clone()),
        existing: existing
            .and_then(|workspace| {
                workspace
                    .index()
                    .descriptor()
                    .map(IndexDescriptor::default_embedding_model)
            })
            .map(|embedding| embedding.model().reference()),
        global_default: config.default_embedding().map(str::to_owned),
        fallback: Some(DEFAULT_LOCAL_EMBEDDING.to_owned()),
        ..ResolveEmbeddingReferenceOptions::default()
    })
    .map_err(ModelError::into_engine_error)?
    .ok_or_else(|| EngineError::internal("default embedding model is not configured"))
}

pub(in crate::pipelines) fn environment_api_key() -> Option<String> {
    ["ZVEC_GREP_API_KEY", "DASHSCOPE_API_KEY", "QWEN_API_KEY"]
        .into_iter()
        .find_map(|name| {
            env::var(name)
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        })
}

pub(in crate::pipelines) fn assert_embedding_compatible(
    existing: Option<&IndexDescriptor>,
    model: &crate::domain::EmbeddingModelInfo,
) -> Result<(), EngineError> {
    let Some(existing) = existing else {
        return Ok(());
    };
    let schema = existing
        .embeddings()
        .into_iter()
        .find(|schema| schema.model().reference() == model.model().reference())
        .ok_or_else(|| {
            EngineError::invalid_argument(
                "model is not part of the workspace index; rebuild the index",
            )
        })?;
    schema
        .ensure_index_compatible(model)
        .map_err(|error| error.with_help("Rebuild the index with `zg --index --rebuild`."))
}
