use std::{
    collections::BTreeSet,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(not(windows))]
use std::process::{Child as DaemonChild, Command, Stdio};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sysinfo::{Pid, ProcessesToUpdate, Signal, System};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use uuid::Uuid;
// `std::process::Command` broadly inherits inheritable handles on Windows.
// An explicit handle list prevents the resident daemon from retaining a
// bootstrap client's stdout/stderr pipes and suppressing EOF indefinitely.
#[cfg(windows)]
use windows_spawn::{Child as DaemonChild, Command, Stdio};

use crate::{DaemonError, ListenAddress, ServerConfig};

const INSTANCE_FILE: &str = "instance.lock";
const STARTUP_FILE: &str = "startup.lock";
const START_TIMEOUT: Duration = Duration::from_secs(10);
const HTTP_TIMEOUT: Duration = Duration::from_secs(2);
const SIGNAL_GRACE: Duration = Duration::from_secs(2);
const DAEMON_PROTOCOL_VERSION: u32 = 2;

#[derive(Clone, Copy, Eq, PartialEq)]
enum StopMode {
    Graceful,
    Terminate,
}

struct DaemonProcess {
    pid: u32,
    started_at: u64,
}

impl DaemonProcess {
    fn from_record(record: &DaemonInstanceRecord) -> Result<Option<Self>, DaemonError> {
        let Some(started_at) = with_process(record.pid, sysinfo::Process::start_time) else {
            return Ok(None);
        };
        // The record timestamps lock acquisition, after process creation. A
        // newer OS start time proves PID reuse; zero means identity is unknown.
        // Second-resolution times alone cannot prove ownership, so automatic
        // migration never falls back to process signals, even after this check.
        if started_at == 0 || started_at > record.started_at / 1_000 {
            return Err(DaemonError::ProcessIdentityMismatch { pid: record.pid });
        }
        Ok(Some(Self {
            pid: record.pid,
            started_at,
        }))
    }

    fn is_alive(&self) -> bool {
        with_process(self.pid, sysinfo::Process::start_time) == Some(self.started_at)
    }

    fn signal(&self, signal: Signal) -> Result<(), DaemonError> {
        with_process(self.pid, |process| {
            if process.start_time() != self.started_at {
                return Err(DaemonError::ProcessIdentityMismatch { pid: self.pid });
            }
            process.kill_with(signal).unwrap_or_else(|| process.kill());
            Ok(())
        })
        .unwrap_or(Ok(()))
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct DaemonInstanceRecord {
    pid: u32,
    hostname: String,
    instance_token: Uuid,
    started_at: u64,
    updated_at: u64,
    server_url: String,
    #[serde(default)]
    listen: String,
    ready: bool,
    #[serde(default = "legacy_full_toolset")]
    mcp_toolset: String,
    #[serde(default)]
    mcp_retrieval: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    daemon_protocol_version: Option<u32>,
    #[serde(default)]
    observability: Option<zg_observability::Config>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DaemonStatus {
    pub running: bool,
    pub ready: bool,
    pub pid: Option<u32>,
    pub server_url: Option<String>,
    pub mcp_toolset: Option<String>,
    pub observability: Option<zg_observability::Config>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupRecord {
    pid: u32,
    hostname: String,
    token: Uuid,
}

struct StartupLock {
    path: PathBuf,
    record: StartupRecord,
    _held: HeldToken,
}

impl StartupLock {
    async fn acquire(home: &Path) -> Result<Self, DaemonError> {
        let daemon_dir = daemon_dir(home);
        create_private_dir(&daemon_dir)?;
        let path = daemon_dir.join(STARTUP_FILE);
        // A competing bootstrap may be draining a legacy daemon before spawning.
        let deadline = tokio::time::Instant::now()
            + crate::default_stop_timeout()
            + SIGNAL_GRACE * 2
            + START_TIMEOUT;
        loop {
            let record = StartupRecord {
                pid: std::process::id(),
                hostname: hostname(),
                token: Uuid::new_v4(),
            };
            // Register before publishing so a contender in this process never
            // sees our record without its token.
            let held = HeldToken::new(record.token);
            if try_create_startup_record(&path, &record)? {
                return Ok(Self {
                    path,
                    record,
                    _held: held,
                });
            }
            let existing = match read_startup_record(&path).await {
                Ok(existing) => existing,
                Err(DaemonError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                    continue;
                }
                Err(error) => return Err(error),
            };
            if record_owner_alive(&existing.hostname, existing.pid, existing.token) {
                if tokio::time::Instant::now() >= deadline {
                    return Err(DaemonError::Timeout { action: "start" });
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            } else {
                remove_startup_record_if_same(&path, &existing).await?;
            }
        }
    }

    async fn release(self) -> Result<(), DaemonError> {
        remove_startup_record_if_same(&self.path, &self.record).await?;
        Ok(())
    }
}

fn try_create_startup_record(path: &Path, record: &StartupRecord) -> Result<bool, DaemonError> {
    // Publish a fully-written record with an atomic hard-link operation. A
    // contender can therefore never observe the empty/partial contents that a
    // direct create_new + write sequence would expose.
    let candidate = path.with_file_name(format!(".startup-{}.claim", record.token));
    let write_result = (|| -> Result<(), DaemonError> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)?;
        set_private_file(&file)?;
        serde_json::to_writer(&mut file, record)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&candidate);
        return Err(error);
    }
    let linked = match std::fs::hard_link(&candidate, path) {
        Ok(()) => true,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(error) => {
            let _ = std::fs::remove_file(&candidate);
            return Err(error.into());
        }
    };
    let _ = std::fs::remove_file(candidate);
    Ok(linked)
}

impl Drop for StartupLock {
    fn drop(&mut self) {
        let Ok(bytes) = std::fs::read(&self.path) else {
            return;
        };
        let Ok(current) = serde_json::from_slice::<StartupRecord>(&bytes) else {
            return;
        };
        if current == self.record {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub(crate) struct InstanceLock {
    path: PathBuf,
    record: DaemonInstanceRecord,
    _held: HeldToken,
}

impl InstanceLock {
    pub(crate) async fn acquire(config: &ServerConfig) -> Result<Self, DaemonError> {
        Self::acquire_with_retrieval(config, false).await
    }

    pub(crate) async fn acquire_with_retrieval(
        config: &ServerConfig,
        mcp_retrieval: bool,
    ) -> Result<Self, DaemonError> {
        let daemon_dir = daemon_dir(&config.home);
        create_private_dir(&daemon_dir)?;
        let path = daemon_dir.join(INSTANCE_FILE);
        let now = epoch_millis();
        let record = DaemonInstanceRecord {
            pid: std::process::id(),
            hostname: hostname(),
            instance_token: Uuid::new_v4(),
            started_at: now,
            updated_at: now,
            server_url: config.listen.server_url(),
            listen: config.listen.to_string(),
            ready: false,
            mcp_toolset: config.mcp_toolset.unwrap_or_default().to_string(),
            mcp_retrieval,
            daemon_protocol_version: Some(DAEMON_PROTOCOL_VERSION),
            observability: zg_observability::config_from_env(&config.home)
                .map_err(DaemonError::InvalidObservabilityConfig)?,
        };
        // Register before publishing so a contender in this process never
        // sees our record without its token; dropping the guard on failure
        // or cancellation unregisters it.
        let held = HeldToken::new(record.instance_token);
        let candidate =
            path.with_file_name(format!("{INSTANCE_FILE}.{}.tmp", record.instance_token));
        write_instance_record_file(&candidate, &record)?;
        let result = acquire_instance_record(&path, &candidate).await;
        let _ = remove_file_if_exists(&candidate).await;
        result.map(|()| Self {
            path,
            record,
            _held: held,
        })
    }

    pub(crate) async fn mark_ready(&mut self) -> Result<(), DaemonError> {
        self.record.ready = true;
        self.record.updated_at = epoch_millis();
        let current = read_instance_record_path(&self.path).await?;
        if !same_instance(current.as_ref(), &self.record) {
            return Err(DaemonError::InstanceChanged {
                pid: self.record.pid,
            });
        }
        replace_instance_record(&self.path, &self.record).await?;
        Ok(())
    }

    pub(crate) async fn release(self) -> Result<(), DaemonError> {
        let current = read_instance_record_path(&self.path).await?;
        if same_instance(current.as_ref(), &self.record) {
            remove_file_if_exists(&self.path).await?;
        }
        Ok(())
    }
}

async fn acquire_instance_record(path: &Path, candidate: &Path) -> Result<(), DaemonError> {
    for _ in 0..3 {
        match std::fs::hard_link(candidate, path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                match read_instance_record_path(path).await {
                    Ok(Some(existing))
                        if record_owner_alive(
                            &existing.hostname,
                            existing.pid,
                            existing.instance_token,
                        ) =>
                    {
                        return Err(DaemonError::AlreadyRunning { pid: existing.pid });
                    }
                    Ok(_) | Err(DaemonError::InvalidRecord(_)) => {
                        remove_file_if_exists(path).await?;
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(DaemonError::InvalidRecord(path.to_owned()))
}

fn write_instance_record_file(
    path: &Path,
    record: &DaemonInstanceRecord,
) -> Result<(), DaemonError> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    set_private_file(&file)?;
    serde_json::to_writer(&mut file, record)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

async fn replace_instance_record(
    path: &Path,
    record: &DaemonInstanceRecord,
) -> Result<(), DaemonError> {
    const RETRY_DELAYS: [Duration; 7] = [
        Duration::from_millis(5),
        Duration::from_millis(10),
        Duration::from_millis(20),
        Duration::from_millis(40),
        Duration::from_millis(80),
        Duration::from_millis(160),
        Duration::from_millis(320),
    ];

    let candidate = path.with_file_name(format!("{INSTANCE_FILE}.{}.tmp", Uuid::new_v4()));
    write_instance_record_file(&candidate, record)?;
    for delay in RETRY_DELAYS {
        match std::fs::rename(&candidate, path) {
            Ok(()) => return Ok(()),
            Err(error) if retryable_replace_error(&error) => {
                tokio::time::sleep(delay).await;
            }
            Err(error) => {
                let _ = std::fs::remove_file(candidate);
                return Err(error.into());
            }
        }
    }
    let result = std::fs::rename(&candidate, path).map_err(DaemonError::from);
    if result.is_err() {
        let _ = std::fs::remove_file(candidate);
    }
    result
}

fn retryable_replace_error(error: &std::io::Error) -> bool {
    if matches!(
        error.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::AlreadyExists
    ) {
        return true;
    }
    #[cfg(unix)]
    if error.raw_os_error() == Some(16) {
        return true;
    }
    #[cfg(windows)]
    if matches!(error.raw_os_error(), Some(32 | 33)) {
        return true;
    }
    false
}

/// Starts the configured daemon process or returns the existing ready process.
/// A daemon with an incompatible or absent protocol version is never replaced automatically.
///
/// # Errors
///
/// Returns process, state-record, listen-address, or startup timeout failures.
pub async fn start_server(
    executable: &Path,
    config: &ServerConfig,
) -> Result<DaemonStatus, DaemonError> {
    start_server_with_retrieval(executable, config, false).await
}

/// Starts a daemon with the retrieval MCP tool enabled only when requested.
///
/// # Errors
///
/// Returns startup or state errors from the daemon controller, or an unsupported error when the
/// platform has not qualified safe source access for retrieval.
pub async fn start_server_with_retrieval(
    executable: &Path,
    config: &ServerConfig,
    mcp_retrieval: bool,
) -> Result<DaemonStatus, DaemonError> {
    if mcp_retrieval && !cfg!(unix) {
        return Err(DaemonError::Engine(zg_engine::EngineError::unsupported(
            "the retrieval MCP capability is disabled until no-follow source access is qualified on this platform",
        )));
    }
    match existing_server(config, mcp_retrieval).await {
        Ok(Some(current)) => return Ok(current),
        Ok(None) => {}
        Err(error) => return Err(error),
    }

    // The status check above is intentionally only a fast path. This
    // cross-process claim closes the check/spawn race for concurrent stdio
    // bootstrap processes. The winner alone may spawn; waiters re-check state
    // after the claim is released and reuse the ready daemon.
    let startup = StartupLock::acquire(&config.home).await?;
    let result = start_server_with_lock(executable, config, mcp_retrieval).await;
    let release = startup.release().await;
    match (result, release) {
        (Ok(status), Ok(())) => Ok(status),
        (Err(error), _) | (Ok(_), Err(error)) => Err(error),
    }
}

async fn existing_server(
    config: &ServerConfig,
    mcp_retrieval: bool,
) -> Result<Option<DaemonStatus>, DaemonError> {
    let current = server_status(&config.home).await?;
    if current.running {
        let active = current.mcp_toolset.as_deref().unwrap_or("unknown");
        let (active_toolset, active_retrieval) = active
            .strip_suffix("+retrieval")
            .map_or((active, false), |toolset| (toolset, true));
        let toolset_mismatch = config
            .mcp_toolset
            .is_some_and(|requested| active_toolset != requested.to_string());
        if toolset_mismatch || active_retrieval != mcp_retrieval {
            return Err(DaemonError::ToolsetMismatch {
                active: active.to_owned(),
            });
        }
        if current.ready {
            return Ok(Some(current));
        }
        return wait_until_ready(&config.home, None).await.map(Some);
    }
    Ok(None)
}

async fn start_server_with_lock(
    executable: &Path,
    config: &ServerConfig,
    mcp_retrieval: bool,
) -> Result<DaemonStatus, DaemonError> {
    let _token = crate::resolve_token(config.token_file.as_deref())?;
    if let Some(current) = existing_server(config, mcp_retrieval).await? {
        return Ok(current);
    }

    assert_address_available(&config.listen).await?;
    let daemon_dir = daemon_dir(&config.home);
    create_private_dir(&daemon_dir)?;
    let log_path = daemon_dir.join("bootstrap.log");
    let stdout = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log_path)?;
    set_private_file(&stdout)?;
    let stderr = stdout.try_clone()?;
    let mut command = Command::new(executable);
    command
        .arg("--server")
        .arg("run")
        .arg("--mcp-toolset")
        .arg(config.mcp_toolset.unwrap_or_default().to_string())
        .arg("--listen")
        .arg(config.listen.to_string())
        .arg("--home")
        .arg(&config.home)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    if mcp_retrieval {
        command.arg("--mcp-retrieval");
    }
    if let Some(file) = &config.token_file {
        command.arg("--token-file").arg(file);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let child = command.spawn()?;
    wait_until_ready(&config.home, Some((child, log_path))).await
}

/// Requests graceful shutdown using an explicitly selected token file and falls
/// back to verified process termination. Automatic migration uses graceful
/// shutdown only and never sends process signals.
///
/// # Errors
///
/// Returns credential, state-record, HTTP control, PID identity, signal, or timeout failures.
pub async fn stop_server_with_token(
    home: &Path,
    timeout: Duration,
    token_file: Option<&Path>,
) -> Result<DaemonStatus, DaemonError> {
    let token = crate::resolve_token(token_file)?;
    let Some(record) = read_instance_record(home).await? else {
        return Ok(DaemonStatus::default());
    };
    if record.hostname != hostname() || !process_is_alive(record.pid) {
        remove_record_if_same(home, &record).await?;
        return Ok(DaemonStatus::default());
    }
    stop_recorded_server(
        home,
        &record,
        timeout,
        token.as_deref(),
        StopMode::Terminate,
    )
    .await
}

async fn stop_recorded_server(
    home: &Path,
    record: &DaemonInstanceRecord,
    timeout: Duration,
    token: Option<&str>,
    mode: StopMode,
) -> Result<DaemonStatus, DaemonError> {
    if record.pid == std::process::id() {
        return Err(DaemonError::RefuseCurrentProcess);
    }
    let Some(process) = DaemonProcess::from_record(record)? else {
        remove_record_if_same(home, record).await?;
        return Ok(DaemonStatus::default());
    };

    assert_same_instance(home, record, false).await?;
    let address = record_address(record, home).await?;
    let accepted =
        match http_request(&address, "POST", "/control/shutdown", HTTP_TIMEOUT, token).await {
            Ok(202) => true,
            // An HTTP rejection, including failed authentication, must not be
            // bypassed by falling back to process signals.
            Ok(status) => return Err(DaemonError::ShutdownRejected { status }),
            Err(error) if mode == StopMode::Graceful => return Err(error),
            Err(_) => false,
        };
    if accepted && wait_for_exit(&process, timeout).await {
        remove_record_if_same(home, record).await?;
        return Ok(DaemonStatus::default());
    }
    if mode == StopMode::Graceful {
        return Err(DaemonError::Timeout { action: "stop" });
    }

    assert_same_instance(home, record, accepted).await?;
    process.signal(Signal::Term)?;
    if wait_for_exit(&process, SIGNAL_GRACE.min(timeout)).await {
        remove_record_if_same(home, record).await?;
        return Ok(DaemonStatus::default());
    }
    assert_same_instance(home, record, true).await?;
    process.signal(Signal::Kill)?;
    if !wait_for_exit(&process, SIGNAL_GRACE).await {
        return Err(DaemonError::Timeout { action: "stop" });
    }
    remove_record_if_same(home, record).await?;
    Ok(DaemonStatus::default())
}

mod validate;
pub(crate) use validate::process_is_alive;
pub use validate::server_status;
use validate::*;

#[cfg(test)]
mod tests;
