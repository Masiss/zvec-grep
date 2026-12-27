//! Options and results for the public [`crate::ZvecGrep`] operations.

pub mod context;
pub mod evidence;
pub mod files;
pub mod index;
pub mod info;
pub mod paths;
/// Internal RAG contract awaiting public interface review.
#[allow(dead_code)]
pub(crate) mod retrieval;
pub mod symbols;
