//! Indexing pass classification/scan helpers (extracted from pipeline.rs).

use super::*;

pub(crate) fn host_root(workspace: &Workspace) -> Result<RootSpec, EngineError> {
    ScanPolicy::root_spec(workspace.source_root(), workspace.scan())
}

#[cfg(test)]
pub(crate) async fn classify_files(
    workspace: &Workspace,
    files: Vec<DiscoveredFile>,
    stored: &[FileRecord],
    control: &TaskControl,
) -> Result<(Vec<ScannedFile>, Vec<SkippedFile>), EngineError> {
    classify_files_shared(workspace, files, Arc::new(stored.to_vec()), control).await
}

/// F10: production callers hand ownership of the freshly listed stored-file
/// table to the blocking task via `Arc` (cloning the handle for their own
/// later diff/pending scans) instead of copying the whole table a second
/// time purely to satisfy `spawn_blocking`'s `'static` bound.
pub(crate) async fn classify_files_shared(
    workspace: &Workspace,
    files: Vec<DiscoveredFile>,
    stored: Arc<Vec<FileRecord>>,
    control: &TaskControl,
) -> Result<(Vec<ScannedFile>, Vec<SkippedFile>), EngineError> {
    let workspace = workspace.clone();
    let signal = control.cancellation.clone();
    tokio::task::spawn_blocking(move || {
        let mut skipped = Vec::new();
        let files = scanned_files(&workspace, files, &stored, &mut skipped, &signal)?;
        Ok((files, skipped))
    })
    .await
    .map_err(|error| EngineError::internal(format!("file classification worker failed: {error}")))?
}

pub(crate) fn scanned_files(
    workspace: &Workspace,
    files: Vec<DiscoveredFile>,
    stored: &[FileRecord],
    skipped: &mut Vec<SkippedFile>,
    signal: &CancellationToken,
) -> Result<Vec<ScannedFile>, EngineError> {
    let existing = stored
        .iter()
        .map(|file| (file.relative_path(), file))
        .collect::<HashMap<_, _>>();
    let mut scanned = Vec::with_capacity(files.len());
    throw_if_cancelled(Some(signal))?;
    for discovered in files {
        throw_if_cancelled(Some(signal))?;
        if discovered.root.as_path() != workspace.source_root() {
            return Err(EngineError::invalid_argument(
                "discovered file must belong to the workspace root",
            ));
        }
        let relative_path = SourcePath::new(discovered.relative_path.clone())?;
        let id = existing.get(&relative_path).map(|file| file.id());
        let absolute_path = workspace.source_path(&relative_path);
        // A saved successful index proves support, but larger files still need
        // classification when their limit depends on the format. This also
        // handles returning from an explicit size limit to the default limits.
        let known_limit = workspace
            .scan()
            .max_file_size_bytes()
            .unwrap_or(MIN_DEFAULT_FILE_SIZE_BYTES);
        if discovered.size_bytes <= known_limit
            && existing
                .get(&relative_path)
                .is_some_and(|file| file_is_unchanged(file, &discovered))
        {
            scanned.push(ScannedFile {
                id,
                relative_path,
                formats: None,
                discovered,
                detection_error: None,
            });
            continue;
        }
        let formats = match FileFormat::from_path(&absolute_path) {
            Ok(formats) => formats,
            Err(error) => {
                scanned.push(ScannedFile {
                    id,
                    relative_path,
                    formats: None,
                    discovered,
                    detection_error: Some(error),
                });
                continue;
            }
        };
        let explicit_maximum = workspace.scan().max_file_size_bytes();
        let maximum = explicit_maximum.unwrap_or_else(|| default_file_size_limit(&formats));
        let reason = match source_kind(&formats) {
            None | Some(SourceKind::Image(_)) => Some(
                if formats
                    .iter()
                    .any(|format| format.categories().contains(&FileCategory::Binary))
                {
                    SkippedFileReason::Binary
                } else {
                    SkippedFileReason::Unsupported
                },
            ),
            Some(_) if discovered.size_bytes > maximum => Some(SkippedFileReason::TooLarge),
            Some(_) => None,
        };
        if let Some(reason) = reason {
            if skipped.len() < MAX_SKIPPED_FILE_SAMPLES {
                skipped.push(SkippedFile {
                    path: absolute_path,
                    reason,
                    size_bytes: Some(discovered.size_bytes),
                    limit_bytes: (reason == SkippedFileReason::TooLarge).then_some(maximum),
                });
            }
            continue;
        }
        scanned.push(ScannedFile {
            id,
            relative_path,
            formats: Some(formats),
            discovered,
            detection_error: None,
        });
    }
    Ok(scanned)
}

pub(crate) fn default_file_size_limit(formats: &[FileFormat]) -> u64 {
    let has_category = |category| {
        formats
            .iter()
            .any(|format| format.categories().contains(&category))
    };
    if has_category(FileCategory::Image) {
        10 * 1024 * 1024
    } else if has_category(FileCategory::Data) {
        16 * 1024 * 1024
    } else if has_category(FileCategory::Code) {
        MIN_DEFAULT_FILE_SIZE_BYTES
    } else {
        256 * 1024 * 1024
    }
}

pub(crate) async fn read_source(
    scanner: &dyn WorkspaceScannerPort,
    control: &TaskControl,
    file: &DiscoveredFile,
) -> Result<HostSource, EngineError> {
    let mut sources = scanner
        .read_batch(
            &ReadBatchRequest {
                files: vec![file.clone()],
            },
            control,
        )
        .await
        .map_err(map_host_error)?;
    if sources.len() != 1 {
        return Err(EngineError::internal(format!(
            "native scanner returned {} sources for one requested file",
            sources.len()
        )));
    }
    let source = sources.remove(0);
    validate_source_for(file, &source)?;
    Ok(source)
}

/// Identity + fingerprint + size validation of one read source against the
/// discovered file it was requested for (the checks `read_source` has always
/// applied to its single-file read).
pub(crate) fn validate_source_for(
    file: &DiscoveredFile,
    source: &HostSource,
) -> Result<(), EngineError> {
    validate_source_parts(
        file,
        &source.root,
        &source.relative_path,
        &source.source_fingerprint,
        source.bytes.len(),
    )
}

pub(crate) fn validate_source_parts(
    file: &DiscoveredFile,
    source_root: &Path,
    source_relative_path: &Path,
    source_fingerprint: &str,
    source_bytes: usize,
) -> Result<(), EngineError> {
    if source_root != file.root || source_relative_path != file.relative_path {
        return Err(EngineError::internal(
            "native scanner returned bytes for a different source file",
        ));
    }
    if source_fingerprint != file.source_fingerprint
        || u64::try_from(source_bytes).ok() != Some(file.size_bytes)
    {
        return Err(EngineError::resource_busy(format!(
            "source changed while being read: {}",
            file.relative_path.display()
        )));
    }
    Ok(())
}

pub(crate) fn count_skips(
    native: &zg_host_native::SkippedByReason,
    classified: &[SkippedFile],
) -> std::collections::BTreeMap<String, usize> {
    let mut counts = std::collections::BTreeMap::from([
        ("empty".to_owned(), native.empty),
        ("too_large".to_owned(), native.too_large),
        ("unsupported".to_owned(), native.unsupported),
        ("binary".to_owned(), native.binary),
    ]);
    for file in classified {
        let reason = match file.reason {
            SkippedFileReason::Empty => "empty",
            SkippedFileReason::TooLarge => "too_large",
            SkippedFileReason::Unsupported => "unsupported",
            SkippedFileReason::Binary => "binary",
        };
        *counts.entry(reason.to_owned()).or_default() += 1;
    }
    counts
}

pub(crate) fn collect_skips(
    diagnostics: &zg_host_native::ScanDiagnostics,
    classified: Vec<SkippedFile>,
) -> (Vec<SkippedFile>, std::collections::BTreeMap<String, usize>) {
    let counts = count_skips(&diagnostics.skipped_by_reason, &classified);
    let mut skipped = skipped_files(diagnostics);
    skipped.extend(classified);
    skipped.truncate(MAX_SKIPPED_FILE_SAMPLES);
    (skipped, counts)
}

pub(crate) fn skipped_files(diagnostics: &zg_host_native::ScanDiagnostics) -> Vec<SkippedFile> {
    diagnostics
        .skipped_samples
        .iter()
        .map(|skipped| SkippedFile {
            path: skipped.path.clone(),
            reason: match skipped.reason {
                zg_host_native::SkippedFileReason::Empty => SkippedFileReason::Empty,
                zg_host_native::SkippedFileReason::TooLarge => SkippedFileReason::TooLarge,
                zg_host_native::SkippedFileReason::Unsupported => SkippedFileReason::Unsupported,
                zg_host_native::SkippedFileReason::Binary => SkippedFileReason::Binary,
            },
            size_bytes: skipped.size_bytes,
            limit_bytes: skipped.limit_bytes,
        })
        .collect()
}

#[derive(Debug)]
pub(crate) enum ChangeScope {
    All,
    Paths(Vec<PathBuf>),
}

impl ChangeScope {
    pub(crate) fn from_changes(
        workspace_root: &Path,
        changes: &[WorkspaceChange],
    ) -> Result<Self, EngineError> {
        if changes.is_empty()
            || changes
                .iter()
                .any(|change| matches!(change, WorkspaceChange::Rescan))
        {
            return Ok(Self::All);
        }
        let mut paths = Vec::new();
        for change in changes {
            let path = match change {
                WorkspaceChange::Upsert(path)
                | WorkspaceChange::Delete(path)
                | WorkspaceChange::RescanDirectory(path)
                | WorkspaceChange::DeletePrefix(path) => path,
                WorkspaceChange::Rescan => continue,
            };
            let relative = if path.is_absolute() {
                path.strip_prefix(workspace_root).map_err(|_| {
                    EngineError::invalid_argument(
                        "changed path must stay within the workspace root",
                    )
                })?
            } else {
                path.as_path()
            };
            if relative
                .components()
                .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
            {
                return Err(EngineError::invalid_argument(
                    "changed path must stay within the workspace root",
                ));
            }
            paths.push(workspace_root.join(relative));
        }
        paths.sort();
        paths.dedup();
        Ok(Self::Paths(paths))
    }

    /// A scoped update also repairs interrupted writes from previous runs.
    /// `unfinished` holds their relative paths, read without loading every
    /// stored record.
    pub(crate) fn include_unfinished(&mut self, root: &Path, unfinished: &[PathBuf]) {
        if let Self::Paths(paths) = self {
            paths.extend(unfinished.iter().map(|relative| root.join(relative)));
            paths.sort();
            paths.dedup();
        }
    }

    pub(crate) fn contains(&self, path: &Path) -> bool {
        match self {
            Self::All => true,
            Self::Paths(paths) => paths
                .iter()
                .any(|scope| path == scope || path.starts_with(scope)),
        }
    }

    pub(crate) fn scan_paths(&self) -> Vec<PathBuf> {
        match self {
            Self::All => Vec::new(),
            Self::Paths(paths) => paths.clone(),
        }
    }

    pub(crate) fn filter_scanned(
        &self,
        workspace_root: &Path,
        files: Vec<ScannedFile>,
    ) -> Vec<ScannedFile> {
        files
            .into_iter()
            .filter(|file| self.contains(&workspace_root.join(&file.relative_path)))
            .collect()
    }
}

pub(crate) fn task_control(signal: Option<CancellationToken>) -> TaskControl {
    TaskControl::new(signal.unwrap_or_default())
}

pub(crate) fn throw_if_cancelled(signal: Option<&CancellationToken>) -> Result<(), EngineError> {
    if signal.is_some_and(CancellationToken::is_cancelled) {
        Err(EngineError::cancelled("indexing was cancelled"))
    } else {
        Ok(())
    }
}

pub(crate) fn map_host_error(error: HostError) -> EngineError {
    match error {
        HostError::InvalidArgument { message, origin } => {
            host_engine_error(EngineError::INVALID_ARGUMENT, message, origin)
        }
        HostError::StorageFailure {
            component,
            message,
            origin,
        } => host_engine_error(
            EngineError::STORAGE_FAILURE,
            format!("{component} failed: {message}"),
            origin,
        ),
        HostError::Cancelled { message, origin } => {
            host_engine_error(EngineError::CANCELLED, message, origin)
        }
        HostError::DeadlineExceeded { message, origin } => {
            host_engine_error(EngineError::DEADLINE_EXCEEDED, message, origin)
        }
        HostError::ResourceClosed { message, origin } => {
            host_engine_error(EngineError::RESOURCE_CLOSED, message, origin)
        }
        HostError::Internal { message, origin } => {
            host_engine_error(EngineError::INTERNAL, message, origin)
        }
    }
}

pub(crate) fn host_engine_error(
    code: &'static str,
    message: String,
    origin: HostErrorSite,
) -> EngineError {
    EngineError::new_at(
        code,
        message,
        ErrorSite::new(origin.file(), origin.line(), origin.column()),
    )
}

/// Timing, last-observed value, and explicit high-water metric channels.
///
/// `timings` are durations (microseconds) with an optional event count and are
/// summed across passes. `counters` retain last-observed values; `peak_counters`
/// retain maxima for metrics whose names explicitly say `peak`. Keeping these
/// semantics separate avoids per-name aggregation conventions.
#[derive(Default)]
pub(crate) struct Metrics {
    pub(crate) timings: Vec<TimingEntry>,
    pub(crate) counters: Vec<CounterEntry>,
    pub(crate) peak_counters: Vec<CounterEntry>,
}

impl Metrics {
    pub(crate) fn record(&mut self, name: &str, duration: Duration, count: usize) {
        let duration_micros = duration.as_micros().try_into().unwrap_or(u64::MAX);
        if let Some(entry) = self.timings.iter_mut().find(|entry| entry.name == name) {
            entry.duration_micros = entry.duration_micros.saturating_add(duration_micros);
            entry.count = Some(entry.count.unwrap_or(0).saturating_add(count as u64));
        } else {
            self.timings.push(TimingEntry {
                name: name.to_owned(),
                duration_micros,
                count: Some(count.try_into().unwrap_or(u64::MAX)),
            });
        }
    }

    /// Merges another accumulator (e.g. a prepare worker's scratch metrics)
    /// into this one: timing totals/counts add, counters take the latest.
    pub(crate) fn merge(&mut self, other: Metrics) {
        for entry in other.timings {
            if let Some(current) = self.timings.iter_mut().find(|item| item.name == entry.name) {
                current.duration_micros = current
                    .duration_micros
                    .saturating_add(entry.duration_micros);
                current.count = Some(
                    current
                        .count
                        .unwrap_or(0)
                        .saturating_add(entry.count.unwrap_or(0)),
                );
            } else {
                self.timings.push(entry);
            }
        }
        for counter in other.counters {
            if let Some(current) = self
                .counters
                .iter_mut()
                .find(|item| item.name == counter.name)
            {
                current.value = counter.value;
            } else {
                self.counters.push(counter);
            }
        }
        for counter in other.peak_counters {
            if let Some(current) = self
                .peak_counters
                .iter_mut()
                .find(|item| item.name == counter.name)
            {
                current.value = current.value.max(counter.value);
            } else {
                self.peak_counters.push(counter);
            }
        }
    }

    /// Records a high-water value across this accumulator and any later merges.
    pub(crate) fn measure_peak(&mut self, name: &str, value: u64) {
        if let Some(entry) = self
            .peak_counters
            .iter_mut()
            .find(|entry| entry.name == name)
        {
            entry.value = entry.value.max(value);
        } else {
            self.peak_counters.push(CounterEntry {
                name: name.to_owned(),
                value,
            });
        }
    }

    pub(crate) fn into_profile(self) -> (Vec<TimingEntry>, Vec<CounterEntry>) {
        let mut counters = self.counters;
        counters.extend(self.peak_counters);
        (self.timings, counters)
    }

    /// Records a value, not a duration. Later reports for the same name replace
    /// the earlier one so the result carries the last observed value.
    pub(crate) fn measure(&mut self, name: &str, value: u64) {
        if let Some(entry) = self.counters.iter_mut().find(|entry| entry.name == name) {
            entry.value = value;
        } else {
            self.counters.push(CounterEntry {
                name: name.to_owned(),
                value,
            });
        }
    }
}

#[cfg(test)]
mod metrics_tests {
    use super::Metrics;

    #[test]
    fn peak_counters_keep_the_maximum_across_merges() {
        let mut first = Metrics::default();
        first.measure("last_value", 10);
        first.measure_peak("peak_value", 100);

        let mut second = Metrics::default();
        second.measure("last_value", 20);
        second.measure_peak("peak_value", 40);
        second.measure_peak("other_peak", 60);
        first.merge(second);

        let (_, counters) = first.into_profile();
        let value = |name: &str| {
            counters
                .iter()
                .find(|counter| counter.name == name)
                .map(|counter| counter.value)
        };
        assert_eq!(value("last_value"), Some(20));
        assert_eq!(value("peak_value"), Some(100));
        assert_eq!(value("other_peak"), Some(60));
    }
}
