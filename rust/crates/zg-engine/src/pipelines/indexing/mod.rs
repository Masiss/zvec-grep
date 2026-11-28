//! Workspace discovery, extraction, embedding, and storage orchestration.

mod admission;
mod clean_scan;
mod input_budget;
mod model_progress;
pub(crate) mod pipeline;
pub(crate) mod service;
pub(crate) mod setup;
pub(crate) mod storage;
