//! Index construction, indexed search, and direct source search workflows.

pub(crate) mod direct_search;
pub(crate) mod indexed_search;
pub(crate) mod indexing;
pub(crate) mod path_search;
/// Private RAG pipeline; currently exercised by in-crate tests and integrations.
#[allow(dead_code)]
pub(crate) mod retrieval;
pub(crate) mod symbol_lookup;
