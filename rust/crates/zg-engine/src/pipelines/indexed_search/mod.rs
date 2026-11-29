//! Search over an existing workspace index using FTS and vectors.

pub(crate) mod context;
mod direct_file;
mod entity_exchange;
mod facet_recovery;
pub(super) mod format_filter;
mod fragment_recovery;
mod path_filter;
mod pipeline;
mod ranking;
pub(crate) mod selection;
pub(crate) mod service;
pub(crate) mod storage;
mod text;

pub(crate) mod writer;
