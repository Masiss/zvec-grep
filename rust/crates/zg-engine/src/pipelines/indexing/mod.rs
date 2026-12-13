//! Workspace discovery, extraction, embedding, and storage orchestration.

mod budget;
mod clean_scan;
mod commit_sink;
mod embedding_control;
mod entry;
mod freshness;
mod freshness_probe;
mod input_budget;
mod model_progress;
mod planning;
mod prepare;
pub(crate) mod pipeline;
pub(crate) mod resource_profile;
pub(crate) mod service;
pub(crate) mod setup;
pub(crate) mod storage;
