//! Workspace discovery, extraction, embedding, and storage orchestration.

mod admission;
mod clean_scan;
mod input_budget;
mod model_progress;

/// Test-only bridge: `input_budget` is private to this module and the
/// `extraction::metadata_share` instrument must use the exact chunk options
/// the indexing pipeline applies. Never compiled into a production build.
#[cfg(test)]
pub(crate) fn test_index_chunk_options(
    max_input_tokens: Option<usize>,
    text: Option<&str>,
) -> crate::extraction::ChunkOptions {
    input_budget::index_chunk_options(max_input_tokens, text)
}
pub(crate) mod pipeline;
pub(crate) mod service;
pub(crate) mod setup;
pub(crate) mod storage;
