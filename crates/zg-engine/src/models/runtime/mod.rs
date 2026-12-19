//! Process-level model ownership, caching, and compute resources.

use crate::domain::model::Device;

mod compute;
mod concurrency;
mod manager;

pub(super) use compute::ModelComputeRuntime;
pub(super) use concurrency::LOCAL_CONCURRENCY_CAP;
pub(crate) use concurrency::{batch_concurrency, resolve_index_concurrency};
pub(crate) use manager::{ModelRuntimeLease, ModelRuntimeManager, ModelRuntimeRequest};

/// Device policy used when no explicit request, workspace, or config device applies.
pub(crate) const fn default_runtime_device() -> Option<Device> {
    if cfg!(all(
        feature = "cuda",
        any(target_os = "linux", target_os = "windows"),
        target_arch = "x86_64"
    )) {
        Some(Device::Auto)
    } else {
        None
    }
}
