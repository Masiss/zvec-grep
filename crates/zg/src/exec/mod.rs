//! CLI execution: one module per command family.
//!
//! `main` only parses and routes; everything that talks to the engine, the daemon
//! or the terminal lives here.

pub(crate) mod config;
pub(crate) mod context;
pub(crate) mod files;
pub(crate) mod index;
pub(crate) mod install;
pub(crate) mod report;
pub(crate) mod server;

pub(crate) use config::execute_config;
pub(crate) use context::{execute_agent_retrieval, execute_request};
pub(crate) use files::execute_files;
pub(crate) use index::execute_index;
pub(crate) use install::execute_install_plan;
pub(crate) use report::{
    DAEMON_LOGGING, OUTPUT_OPTIONS, engine_error_report, init_tracing, is_engine_error,
    output_options, report_error, report_warning,
};
pub(crate) use server::execute_status;
