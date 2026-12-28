//! Daemon protocol validation helpers (extracted from controller.rs).

use super::*;

pub(super) fn validate_daemon_protocol(pid: u32, actual: Option<u32>) -> Result<(), DaemonError> {
    match actual {
        Some(DAEMON_PROTOCOL_VERSION) => Ok(()),
        Some(actual) => Err(DaemonError::ProtocolMismatch {
            pid,
            actual,
            expected: DAEMON_PROTOCOL_VERSION,
        }),
        None => Err(DaemonError::LegacyDaemon { pid }),
    }
}

/// Returns current daemon status for a home directory.
///
/// # Errors
///
/// Returns an I/O error when the instance record or health endpoint cannot be
/// inspected safely, or when a running daemon uses an incompatible protocol.
pub async fn server_status(home: &Path) -> Result<DaemonStatus, DaemonError> {
    let Some(record) = read_running_instance(home).await? else {
        return Ok(DaemonStatus::default());
    };
    validate_daemon_protocol(record.pid, record.daemon_protocol_version)?;
    let address = record_address(&record, home).await?;
    let healthy = http_request(&address, "GET", "/healthz", Duration::from_secs(1), None)
        .await
        .is_ok_and(|status| status == 200);
    Ok(DaemonStatus {
        running: true,
        ready: healthy && record.ready,
        pid: Some(record.pid),
        server_url: Some(record.server_url),
        mcp_toolset: Some(if record.mcp_retrieval {
            format!("{}+retrieval", record.mcp_toolset)
        } else {
            record.mcp_toolset
        }),
        observability: record.observability,
    })
}

pub(super) async fn read_running_instance(
    home: &Path,
) -> Result<Option<DaemonInstanceRecord>, DaemonError> {
    Ok(read_instance_record(home)
        .await?
        .filter(|record| record.hostname == hostname() && process_is_alive(record.pid)))
}

pub(super) async fn read_instance_record(
    home: &Path,
) -> Result<Option<DaemonInstanceRecord>, DaemonError> {
    read_instance_record_path(&instance_path(home)).await
}

pub(super) async fn read_instance_record_path(
    path: &Path,
) -> Result<Option<DaemonInstanceRecord>, DaemonError> {
    read_json_record(path, MissingRecordPolicy::Absent).await
}

pub(super) async fn read_startup_record(path: &Path) -> Result<StartupRecord, DaemonError> {
    // The retry policy never yields `None` (a still-missing file after the
    // retries is an I/O error), so the fallback here is unreachable.
    read_json_record(path, MissingRecordPolicy::RetryThenError)
        .await?
        .ok_or_else(|| DaemonError::InvalidRecord(path.to_owned()))
}

/// How [`read_json_record`] treats a missing file. The two former copies of
/// this loop disagreed here: the instance record is simply absent when no
/// daemon runs, while the startup record may still be being written by the
/// bootstrap client and is worth a few retries.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MissingRecordPolicy {
    Absent,
    RetryThenError,
}

/// Reads and JSON-decodes one daemon record file, retrying torn writes a
/// couple of times before declaring the record invalid.
pub(super) async fn read_json_record<T: DeserializeOwned>(
    path: &Path,
    on_missing: MissingRecordPolicy,
) -> Result<Option<T>, DaemonError> {
    for attempt in 0..3 {
        let bytes = match tokio::fs::read(path).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => match on_missing {
                MissingRecordPolicy::Absent => return Ok(None),
                MissingRecordPolicy::RetryThenError if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                }
                MissingRecordPolicy::RetryThenError => return Err(error.into()),
            },
            Err(error) => return Err(error.into()),
        };
        if let Ok(record) = serde_json::from_slice(&bytes) {
            return Ok(Some(record));
        }
        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    Err(DaemonError::InvalidRecord(path.to_owned()))
}

pub(super) async fn remove_startup_record_if_same(
    path: &Path,
    expected: &StartupRecord,
) -> Result<(), DaemonError> {
    let bytes = match tokio::fs::read(path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if serde_json::from_slice::<StartupRecord>(&bytes)
        .ok()
        .as_ref()
        == Some(expected)
    {
        remove_file_if_exists(path).await?;
    }
    Ok(())
}

pub(super) async fn wait_until_ready(
    home: &Path,
    mut child: Option<(DaemonChild, PathBuf)>,
) -> Result<DaemonStatus, DaemonError> {
    let deadline = tokio::time::Instant::now() + START_TIMEOUT;
    loop {
        let status = server_status(home).await?;
        if status.ready {
            return Ok(status);
        }
        if let Some((process, log_path)) = &mut child
            && process.try_wait()?.is_some()
        {
            return Err(DaemonError::ChildExited {
                log_path: log_path.clone(),
            });
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(DaemonError::Timeout { action: "start" });
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(super) async fn assert_address_available(address: &ListenAddress) -> Result<(), DaemonError> {
    match tokio::net::TcpListener::bind(address.socket_addr()).await {
        Ok(listener) => {
            drop(listener);
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            Err(DaemonError::AddressInUse(address.to_string()))
        }
        Err(error) => Err(error.into()),
    }
}

pub(super) async fn http_request(
    address: &ListenAddress,
    method: &str,
    path: &str,
    timeout: Duration,
    token: Option<&str>,
) -> Result<u16, DaemonError> {
    tokio::time::timeout(timeout, async {
        let mut stream = TcpStream::connect(address.socket_addr()).await?;
        let authorization = token.map_or_else(String::new, |token| format!("Authorization: Bearer {token}\r\n"));
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n{authorization}Content-Length: 0\r\n\r\n",
            address.socket_addr()
        );
        stream.write_all(request.as_bytes()).await?;
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await?;
        let status_line = response
            .split(|byte| *byte == b'\n')
            .next()
            .and_then(|line| std::str::from_utf8(line).ok())
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "missing HTTP status"))?;
        status_line
            .split_ascii_whitespace()
            .nth(1)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "missing HTTP status code"))?
            .parse::<u16>()
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    })
    .await
    .map_err(|_| DaemonError::Timeout { action: "contact" })?
    .map_err(Into::into)
}

pub(super) async fn wait_for_exit(process: &DaemonProcess, timeout: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if !process.is_alive() {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(super) fn with_process<T>(pid: u32, action: impl FnOnce(&sysinfo::Process) -> T) -> Option<T> {
    let mut system = System::new();
    let pid = Pid::from_u32(pid);
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    system.process(pid).map(action)
}

pub(crate) fn process_is_alive(pid: u32) -> bool {
    with_process(pid, |_| ()).is_some()
}

/// Tokens of the startup and instance locks this process currently holds.
pub(super) static HELD_TOKENS: Mutex<BTreeSet<Uuid>> = Mutex::new(BTreeSet::new());

pub(super) fn held_tokens() -> MutexGuard<'static, BTreeSet<Uuid>> {
    HELD_TOKENS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps a lock token registered in [`HELD_TOKENS`] until dropped.
pub(super) struct HeldToken(Uuid);

impl HeldToken {
    pub(super) fn new(token: Uuid) -> Self {
        held_tokens().insert(token);
        Self(token)
    }
}

impl Drop for HeldToken {
    fn drop(&mut self) {
        held_tokens().remove(&self.0);
    }
}

/// Reports whether a lock record still belongs to a live owner. A record
/// naming the current PID is only live if this process holds that token:
/// containers restart the daemon as PID 1 with the same hostname, so a
/// crashed daemon's record can name the new process without being its lock.
pub(super) fn record_owner_alive(host: &str, pid: u32, token: Uuid) -> bool {
    if host != hostname() {
        return false;
    }
    if pid == std::process::id() {
        return held_tokens().contains(&token);
    }
    process_is_alive(pid)
}

pub(super) async fn assert_same_instance(
    home: &Path,
    expected: &DaemonInstanceRecord,
    allow_missing: bool,
) -> Result<(), DaemonError> {
    let current = read_instance_record(home).await?;
    if current.is_none() && allow_missing {
        return Ok(());
    }
    if !same_instance(current.as_ref(), expected) {
        return Err(DaemonError::InstanceChanged { pid: expected.pid });
    }
    Ok(())
}

pub(super) async fn remove_record_if_same(
    home: &Path,
    expected: &DaemonInstanceRecord,
) -> Result<(), DaemonError> {
    let path = instance_path(home);
    if same_instance(read_instance_record_path(&path).await?.as_ref(), expected) {
        remove_file_if_exists(&path).await?;
    }
    Ok(())
}

pub(super) fn same_instance(
    current: Option<&DaemonInstanceRecord>,
    expected: &DaemonInstanceRecord,
) -> bool {
    current.is_some_and(|current| {
        current.pid == expected.pid && current.instance_token == expected.instance_token
    })
}

pub(super) async fn record_address(
    record: &DaemonInstanceRecord,
    home: &Path,
) -> Result<ListenAddress, DaemonError> {
    let value = if record.listen.is_empty() {
        record
            .server_url
            .strip_prefix("http://")
            .and_then(|value| value.strip_suffix("/mcp"))
            .unwrap_or_default()
    } else {
        &record.listen
    };
    let address = value
        .parse::<ListenAddress>()
        .map_err(|_| DaemonError::InvalidRecord(instance_path(home)))?;
    if !value
        .split_once(':')
        .is_some_and(|(host, _)| host.eq_ignore_ascii_case("localhost"))
    {
        return Ok(address);
    }

    // Node.js records the requested hostname, which may resolve to IPv6 even
    // though Rust's listen configuration defaults localhost to IPv4. Probe both
    // loopback families without credentials or side effects. Never send shutdown
    // to an arbitrary first responder when both endpoints appear healthy.
    let ipv6 = format!("[::1]:{}", address.socket_addr().port()).parse::<ListenAddress>()?;
    let healthy = async |candidate: &ListenAddress| {
        http_request(candidate, "GET", "/healthz", HTTP_TIMEOUT, None)
            .await
            .is_ok_and(|status| status == 200)
    };
    let (ipv4_healthy, ipv6_healthy) = tokio::join!(healthy(&address), healthy(&ipv6));
    match (ipv4_healthy, ipv6_healthy) {
        (true, false) => Ok(address),
        (false, true) => Ok(ipv6),
        _ => Err(DaemonError::UnverifiedEndpoint {
            address: value.to_owned(),
        }),
    }
}

pub(super) fn legacy_full_toolset() -> String {
    "full".to_owned()
}

pub(super) fn daemon_dir(home: &Path) -> PathBuf {
    home.join("daemon")
}

pub(super) fn instance_path(home: &Path) -> PathBuf {
    daemon_dir(home).join(INSTANCE_FILE)
}

pub(super) fn hostname() -> String {
    System::host_name().unwrap_or_else(|| "unknown-host".to_owned())
}

pub(super) fn epoch_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().try_into().unwrap_or(u64::MAX)
        })
}

pub(super) fn create_private_dir(path: &Path) -> Result<(), std::io::Error> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub(super) fn set_private_file(file: &std::fs::File) -> Result<(), std::io::Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub(super) async fn remove_file_if_exists(path: &Path) -> Result<(), std::io::Error> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
