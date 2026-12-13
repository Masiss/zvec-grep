//! MCP transport adapter for the public agent and full toolsets.
//!
//! This crate owns MCP schemas, formatting and user-mediated index setup. It translates tool input
//! into typed requests executed by the engine or the resident workspace provider.

mod consent;
mod inputs;
mod normalize;
mod outputs;
mod request;
mod results;
mod rg_format;
mod search_format;
mod server;
mod setup;
mod toolset;

pub use inputs::{
    DeviceInput, EmptyInput, FreshnessInput, GlobInput, GlobListInput, IndexInput, PathListInput,
    QueryListInput, RgInput, RootInput, SearchInput, SymbolTypeInput, TimeInput,
};
pub use search_format::SearchPreview;
pub use server::ZvecGrepMcpServer;
pub use toolset::{
    AGENT_INSTRUCTIONS, AGENT_TOOL_NAME, FULL_INSTRUCTIONS, FULL_TOOL_NAMES, IndexOperationError,
    IndexOperationProvider, IndexOperationResult, IndexOperationState, IndexRuntimeSnapshot,
    McpToolset, ServerStatusProvider, ServerStatusSnapshot,
};

pub(crate) use inputs::IndexToolRequest;
pub(crate) use results::{error_result, index_operation_to_result, structured_result};

#[cfg(test)]
pub(crate) use normalize::scan_rg_command;
#[cfg(test)]
pub(crate) use outputs::{
    IndexFilesOutput, IndexRuntimeStatusOutput, IndexStatusOutput, RootSpecOutput,
    WorkspaceIndexOutput, scan_diagnostics,
};
#[cfg(test)]
pub(crate) use results::{
    drop_result_to_index_result, drop_result_to_result, info_result_to_tool_result,
};

// Names the in-crate tests reach through `super::` (previously root imports).
#[cfg(test)]
use zg_engine::api::{
    context::{ContextResult, options::SymbolType},
    index::options::{Device, GlobRule, ScanRules, ScanRulesUpdate},
    info::{
        InfoResult,
        result::{IndexCompatibility, InfoSource, WorkspaceIndexPolicy},
    },
};

#[cfg(test)]
mod tests;
