//! Session loading and execution-provider configuration (extracted from model.rs).

use super::*;

pub(super) fn resolve_execution_provider(device: Option<Device>) -> TransformersExecutionProvider {
    match device.or_else(crate::models::default_runtime_device) {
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

mod embed;
pub(super) use embed::*;
