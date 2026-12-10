use std::{
    error::Error,
    io::{self, Write},
};

#[cfg(target_os = "macos")]
use std::{ffi::OsString, os::unix::process::CommandExt, process::Command};

use tracing_subscriber::EnvFilter;
use zg_engine::EngineError;

pub(crate) static DAEMON_LOGGING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
pub(crate) static OUTPUT_OPTIONS: std::sync::OnceLock<zg_cli::OutputOptions> =
    std::sync::OnceLock::new();

pub(crate) fn output_options() -> zg_cli::OutputOptions {
    OUTPUT_OPTIONS.get().copied().unwrap_or_default()
}

pub(crate) fn report_error(error: &(dyn Error + 'static)) {
    let options = output_options();
    let terminal = zg_cli::stderr_supports_ansi();
    let report = if let Some(error) = error.downcast_ref::<EngineError>() {
        Some((error.report(), None))
    } else {
        match error.downcast_ref::<zg_daemon::DaemonError>() {
            Some(zg_daemon::DaemonError::Remote { report, retryable }) => {
                Some(((**report).clone(), Some(*retryable)))
            }
            Some(zg_daemon::DaemonError::Engine(error)) => Some((error.report(), None)),
            _ => None,
        }
    };
    if let Some((report, retryable)) = report {
        let _ =
            zg_cli::write_error_report(io::stderr().lock(), &report, retryable, options, terminal);
    } else {
        let _ =
            zg_cli::write_error_message(io::stderr().lock(), &error.to_string(), options, terminal);
    }
}

pub(crate) fn report_warning(message: &str) {
    let _ = zg_cli::write_message(
        io::stderr().lock(),
        zg_cli::MessageKind::Warning,
        message
            .trim_start_matches("Warning: ")
            .trim_start_matches("warning: "),
        &[],
        output_options().color,
        zg_cli::stderr_supports_ansi(),
    );
}

pub(crate) fn animated_progress(options: zg_cli::OutputOptions) -> bool {
    zg_cli::stderr_supports_ansi() && !options.debug && std::env::var_os("RUST_LOG").is_none()
}

pub(crate) fn init_tracing(debug: bool) {
    let options = output_options();
    let color = options.color == zg_cli::ColorMode::Always
        || (options.color == zg_cli::ColorMode::Auto
            && zg_cli::stderr_supports_ansi()
            && std::env::var_os("NO_COLOR").is_none());
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(if debug {
            "zg=debug,zg_engine=debug,zg_daemon=debug"
        } else {
            "warn"
        })
    });
    if animated_progress(options) {
        let _ = tracing_subscriber::fmt()
            .with_writer(|| TerminalLogWriter(b"\r\x1b[K".to_vec()))
            .with_ansi(color)
            .with_env_filter(filter)
            .try_init();
    } else {
        let _ = tracing_subscriber::fmt()
            .with_writer(io::stderr)
            .with_ansi(color)
            .with_env_filter(filter)
            .try_init();
    }
}

// tracing constructs one writer per event. Buffer the event until it is complete,
// then replace the live line and print the log under one stderr lock. The next
// progress tick starts on the following line, keeping warnings in scrollback.

struct TerminalLogWriter(Vec<u8>);

impl Write for TerminalLogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for TerminalLogWriter {
    fn drop(&mut self) {
        if self.0.len() > 4 {
            let mut output = io::stderr().lock();
            let _ = output.write_all(&self.0);
            let _ = output.flush();
        }
    }
}

pub(crate) fn init_daemon_tracing(log: zg_daemon::rolling_log::RollingLog, debug: bool) {
    let filter = EnvFilter::new(if debug {
        "zg=debug,zg_engine=debug,zg_daemon=debug,zg_transport_mcp=debug"
    } else {
        "zg=info,zg_engine=info,zg_daemon=info,zg_transport_mcp=info"
    });
    let _ = tracing_subscriber::fmt()
        .json()
        .with_ansi(false)
        .with_writer(move || log.writer())
        .with_env_filter(filter)
        .try_init();
}

pub(crate) fn is_engine_error(error: &(dyn Error + 'static), code: &str) -> bool {
    if let Some(error) = error.downcast_ref::<EngineError>() {
        return error.code() == code;
    }
    match error.downcast_ref::<zg_daemon::DaemonError>() {
        Some(zg_daemon::DaemonError::Remote { report, .. }) => report.code == code,
        Some(zg_daemon::DaemonError::Engine(error)) => error.code() == code,
        _ => false,
    }
}

pub(crate) fn engine_error_report(error: &(dyn Error + 'static)) -> Option<zg_engine::ErrorReport> {
    if let Some(error) = error.downcast_ref::<EngineError>() {
        return Some(error.report());
    }
    match error.downcast_ref::<zg_daemon::DaemonError>() {
        Some(zg_daemon::DaemonError::Remote { report, .. }) => Some((**report).clone()),
        Some(zg_daemon::DaemonError::Engine(error)) => Some(error.report()),
        _ => None,
    }
}
