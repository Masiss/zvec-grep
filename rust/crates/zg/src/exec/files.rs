use crate::exec::report::{output_options, report_error};
use std::{
    io::{self},
    process::ExitCode,
};

#[cfg(target_os = "macos")]
use std::{ffi::OsString, os::unix::process::CommandExt, process::Command};

use zg_engine::ZvecGrep;

pub(crate) async fn execute_files(
    options: zg_engine::api::files::FilesOptions,
    null: bool,
) -> ExitCode {
    let engine = ZvecGrep::new();
    let result = engine.files(options).await;
    engine.close();
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            report_error(&error);
            return ExitCode::from(2);
        }
    };
    for error in &result.errors {
        let _ = zg_cli::write_error_message(
            io::stderr().lock(),
            error,
            output_options(),
            zg_cli::stderr_supports_ansi(),
        );
    }
    if let Err(error) = zg_cli::write_file_paths(io::stdout().lock(), &result.paths, null)
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        report_error(&error);
        return ExitCode::from(2);
    }
    if !result.errors.is_empty() {
        ExitCode::from(2)
    } else if result.paths.is_empty() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
