//! Workspace discovery, extraction, embedding, and storage orchestration.

mod budget;
mod clean_scan;
mod commit_sink;
mod embedding_control;
mod entry;
mod execution;
mod freshness;
mod freshness_probe;
mod input_budget;
mod model_progress;
pub(crate) mod pipeline;
mod planning;
mod prepare;
pub(crate) mod resource_profile;
pub(crate) mod scan;
pub(crate) mod service;
pub(crate) mod setup;
pub(crate) mod storage;
