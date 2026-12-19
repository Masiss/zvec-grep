//! Test-only extraction fixtures and research harnesses.
//!
//! Nothing here is reachable from the shipped library: the whole subtree is
//! behind `#[cfg(test)]`. The RAG candidate expander and its C#/SQL fact
//! parsers were production modules with no production caller, so they live
//! here until a consumer lands.

// A few harness helpers are only reachable from `#[ignore]`d pilots, so the
// tree keeps one scoped allow instead of a blanket one per production file.
#[allow(dead_code)]
mod rag_candidate;
