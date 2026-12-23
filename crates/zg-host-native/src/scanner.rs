use std::{
    fs::{self, Metadata},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use async_trait::async_trait;
use same_file::{Handle, is_same_file};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

use crate::{
    HostError,
    api::{
        ReadBatchRequest, RootSpec, ScanDiagnostics, ScanRequest, ScanSnapshot, SourceBatchVisitor,
        SourceFile, TaskControl, WorkspaceScannerPort,
    },
};

const MAX_SKIPPED_FILE_SAMPLES: usize = 20;

#[derive(Clone, Debug)]
pub struct NativeScanner {
    scan_slots: Arc<Semaphore>,
}

impl NativeScanner {
    #[must_use]
    pub fn new() -> Self {
        Self {
            scan_slots: Arc::new(Semaphore::new(1)),
        }
    }

    async fn discover_mode(
        &self,
        request: &ScanRequest,
        control: &TaskControl,
        include_source_fingerprint: bool,
    ) -> Result<ScanSnapshot, HostError> {
        let _permit = acquire_slot(&self.scan_slots, control).await?;
        let request = request.clone();
        run_blocking(control, move |blocking_control| {
            discover_sync(&request, &blocking_control, include_source_fingerprint)
        })
        .await
    }
}

impl Default for NativeScanner {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl WorkspaceScannerPort for NativeScanner {
    async fn discover(
        &self,
        request: &ScanRequest,
        control: &TaskControl,
    ) -> Result<ScanSnapshot, HostError> {
        self.discover_mode(request, control, true).await
    }

    async fn discover_without_fingerprints(
        &self,
        request: &ScanRequest,
        control: &TaskControl,
    ) -> Result<ScanSnapshot, HostError> {
        self.discover_mode(request, control, false).await
    }

    async fn read_batch(
        &self,
        request: &ReadBatchRequest,
        control: &TaskControl,
    ) -> Result<Vec<SourceFile>, HostError> {
        let _permit = acquire_slot(&self.scan_slots, control).await?;
        let request = request.clone();
        run_blocking(control, move |blocking_control| {
            read_batch_sync(&request, &blocking_control)
        })
        .await
    }

    async fn visit_batch(
        &self,
        request: &ReadBatchRequest,
        control: &TaskControl,
        visitor: Box<dyn SourceBatchVisitor>,
    ) -> Result<(), HostError> {
        control_check(control)?;
        let request = request.clone();
        let blocking_control = control.clone();
        let slots = Arc::clone(&self.scan_slots);
        let (slot_request_tx, mut slot_request_rx) = mpsc::channel::<()>(1);
        let (permit_tx, mut permit_rx) = mpsc::channel::<OwnedSemaphorePermit>(1);
        let worker = tokio::task::spawn_blocking(move || {
            roots::visit_batch_sync(&request, &blocking_control, visitor, move || {
                slot_request_tx.blocking_send(()).map_err(|_| {
                    HostError::cancelled(
                        "scanner visit was cancelled while waiting for a read slot",
                    )
                })?;
                permit_rx.blocking_recv().ok_or_else(|| {
                    HostError::cancelled("scanner visit was cancelled before reading a source")
                })
            })
        });
        tokio::pin!(worker);
        loop {
            tokio::select! {
                result = &mut worker => {
                    return result.map_err(|error| {
                        HostError::internal(format!("native scanner visitor worker failed: {error}"))
                    })?;
                }
                requested = slot_request_rx.recv() => {
                    if requested.is_none() {
                        return worker.await.map_err(|error| {
                            HostError::internal(format!("native scanner visitor worker failed: {error}"))
                        })?;
                    }
                    let permit = acquire_owned_slot(&slots, control).await?;
                    permit_tx.send(permit).await.map_err(|_| {
                        HostError::cancelled("scanner visit ended before a read slot was delivered")
                    })?;
                }
                () = control.cancellation.cancelled() => {
                    return Err(HostError::cancelled("native scanner operation was cancelled"));
                }
                () = deadline_wait(control.deadline) => {
                    return Err(HostError::deadline_exceeded(
                        "native scanner operation exceeded its deadline",
                    ));
                }
            }
        }
    }
}

async fn acquire_owned_slot(
    slots: &Arc<Semaphore>,
    control: &TaskControl,
) -> Result<OwnedSemaphorePermit, HostError> {
    control_check(control)?;
    tokio::select! {
        () = control.cancellation.cancelled() => {
            Err(HostError::cancelled("native scanner operation was cancelled"))
        },
        () = deadline_wait(control.deadline) => Err(HostError::deadline_exceeded(
            "native scanner operation exceeded its deadline",
        )),
        permit = Arc::clone(slots).acquire_owned() => permit.map_err(|_| {
            HostError::internal("native scanner concurrency limiter closed unexpectedly")
        }),
    }
}

async fn acquire_slot<'a>(
    slots: &'a Semaphore,
    control: &TaskControl,
) -> Result<tokio::sync::SemaphorePermit<'a>, HostError> {
    control_check(control)?;
    tokio::select! {
        () = control.cancellation.cancelled() => {
            Err(HostError::cancelled("native scanner operation was cancelled"))
        },
        () = deadline_wait(control.deadline) => Err(HostError::deadline_exceeded(
            "native scanner operation exceeded its deadline",
        )),
        permit = slots.acquire() => permit.map_err(|_| {
            HostError::internal("native scanner concurrency limiter closed unexpectedly")
        }),
    }
}

async fn run_blocking<T, F>(control: &TaskControl, function: F) -> Result<T, HostError>
where
    T: Send + 'static,
    F: FnOnce(TaskControl) -> Result<T, HostError> + Send + 'static,
{
    control_check(control)?;
    let blocking_control = control.clone();
    let task = tokio::task::spawn_blocking(move || function(blocking_control));
    tokio::select! {
        () = control.cancellation.cancelled() => {
            Err(HostError::cancelled("native scanner operation was cancelled"))
        },
        () = deadline_wait(control.deadline) => Err(HostError::deadline_exceeded(
            "native scanner operation exceeded its deadline",
        )),
        result = task => result
            .map_err(|error| HostError::internal(format!("native scanner worker failed: {error}")))?,
    }
}

async fn deadline_wait(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
    } else {
        std::future::pending::<()>().await;
    }
}

fn control_check(control: &TaskControl) -> Result<(), HostError> {
    if control.cancellation.is_cancelled() {
        return Err(HostError::cancelled(
            "native scanner operation was cancelled",
        ));
    }
    if control
        .deadline
        .is_some_and(|deadline| Instant::now() >= deadline)
    {
        return Err(HostError::deadline_exceeded(
            "native scanner operation exceeded its deadline",
        ));
    }
    Ok(())
}

#[derive(Debug)]
struct ScanDomain {
    root: RootSpec,
    canonical_path: PathBuf,
    metadata: Metadata,
    identity: Handle,
}

fn discover_sync(
    request: &ScanRequest,
    control: &TaskControl,
    include_source_fingerprint: bool,
) -> Result<ScanSnapshot, HostError> {
    control_check(control)?;
    let domains = validate_domains(&request.roots)?;
    let scope = ScanScope::new(&request.scope_paths)?;
    let mut files = Vec::new();
    let mut diagnostics = ScanDiagnostics::default();

    for domain in domains {
        control_check(control)?;
        if domain.metadata.is_file() {
            scan_root_file(
                &domain.root,
                &scope,
                &mut files,
                &mut diagnostics,
                control,
                include_source_fingerprint,
            )?;
        } else if domain.metadata.is_dir() {
            scan_root_directory(
                &domain,
                &scope,
                &mut files,
                &mut diagnostics,
                control,
                include_source_fingerprint,
            )?;
        }
        let current = Handle::from_path(&domain.root.path)
            .map_err(|error| scan_error("verify workspace root", &domain.root.path, error))?;
        if current != domain.identity {
            return Err(HostError::storage_failure(
                "native-scanner",
                format!(
                    "workspace root was replaced while scanning: {}",
                    domain.root.path.display()
                ),
            ));
        }
    }
    files.sort_by(|left, right| {
        left.root
            .cmp(&right.root)
            .then(left.relative_path.cmp(&right.relative_path))
    });
    files.dedup_by(|left, right| {
        left.root == right.root && left.relative_path == right.relative_path
    });
    Ok(ScanSnapshot { files, diagnostics })
}

#[derive(Debug)]
struct ScanScope {
    paths: Vec<PathBuf>,
}

impl ScanScope {
    fn new(paths: &[PathBuf]) -> Result<Self, HostError> {
        let mut normalized = paths
            .iter()
            .map(|path| {
                if !path.is_absolute() {
                    return Err(HostError::invalid_argument(format!(
                        "scan scope must be an absolute path: {}",
                        path.display()
                    )));
                }
                Ok(path.clone())
            })
            .collect::<Result<Vec<_>, _>>()?;
        normalized.sort();
        let mut compacted: Vec<PathBuf> = Vec::with_capacity(normalized.len());
        for path in normalized {
            if compacted.iter().any(|parent| path.starts_with(parent)) {
                continue;
            }
            compacted.push(path);
        }
        Ok(Self { paths: compacted })
    }

    fn includes_file(&self, path: &Path) -> bool {
        self.paths.is_empty() || self.paths.iter().any(|scope| path.starts_with(scope))
    }

    fn intersects_directory(&self, path: &Path) -> bool {
        self.paths.is_empty()
            || self
                .paths
                .iter()
                .any(|scope| scope.starts_with(path) || path.starts_with(scope))
    }
}

fn validate_domains(roots: &[RootSpec]) -> Result<Vec<ScanDomain>, HostError> {
    let mut domains = Vec::with_capacity(roots.len());
    for root in roots {
        if !root.path.is_absolute() {
            return Err(HostError::invalid_argument(format!(
                "workspace root must be absolute: {}",
                root.path.display()
            )));
        }
        let metadata = fs::metadata(&root.path).map_err(|error| {
            HostError::invalid_argument(format!(
                "workspace root {} could not be inspected: {error}",
                root.path.display()
            ))
        })?;
        if !metadata.is_file() && !metadata.is_dir() {
            return Err(HostError::invalid_argument(format!(
                "workspace root {} must be a file or directory",
                root.path.display()
            )));
        }
        let canonical_path = fs::canonicalize(&root.path).map_err(|error| {
            HostError::invalid_argument(format!(
                "workspace root {} could not be resolved: {error}",
                root.path.display()
            ))
        })?;
        domains.push(ScanDomain {
            root: root.clone(),
            canonical_path,
            metadata,
            identity: Handle::from_path(&root.path)
                .map_err(|error| scan_error("inspect workspace root", &root.path, error))?,
        });
    }
    for left_index in 0..domains.len() {
        for right_index in (left_index + 1)..domains.len() {
            if domains_overlap(&domains[left_index], &domains[right_index])? {
                return Err(HostError::invalid_argument(format!(
                    "workspace roots overlap: left={} right={}",
                    domains[left_index].root.path.display(),
                    domains[right_index].root.path.display()
                )));
            }
        }
    }
    Ok(domains)
}

fn domains_overlap(left: &ScanDomain, right: &ScanDomain) -> Result<bool, HostError> {
    if is_same_file(&left.root.path, &right.root.path).map_err(|error| {
        HostError::storage_failure(
            "native-scanner",
            format!("root identity check failed: {error}"),
        )
    })? {
        return Ok(true);
    }
    let left_file = left.metadata.is_file();
    let right_file = right.metadata.is_file();
    if left_file && right_file {
        return Ok(false);
    }
    if !left_file && !right_file {
        return Ok(
            directory_covers_directory(left, right) || directory_covers_directory(right, left)
        );
    }
    let (directory, file) = if left_file {
        (right, left)
    } else {
        (left, right)
    };
    Ok(directory_covers_file(directory, &file.canonical_path))
}

fn directory_covers_directory(directory: &ScanDomain, child: &ScanDomain) -> bool {
    directory.root.recursive && child.canonical_path.starts_with(&directory.canonical_path)
}

fn directory_covers_file(directory: &ScanDomain, file: &Path) -> bool {
    file.starts_with(&directory.canonical_path)
        && (directory.root.recursive || file.parent() == Some(&directory.canonical_path))
}

mod roots;
use roots::{read_batch_sync, scan_error, scan_root_directory, scan_root_file};

#[cfg(test)]
#[path = "scanner/tests.rs"]
mod tests;
