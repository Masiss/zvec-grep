//! Root scanning (extracted from scanner.rs).

use super::*;

pub(super) fn scan_root_file(
    root: &RootSpec,
    scope: &ScanScope,
    files: &mut Vec<DiscoveredFile>,
    diagnostics: &mut ScanDiagnostics,
    control: &TaskControl,
) -> Result<(), HostError> {
    if !scope.includes_file(&root.path) {
        return Ok(());
    }
    let Some(name) = root.path.file_name() else {
        return Ok(());
    };
    let relative_path = PathBuf::from(name);
    if !root.policy.includes_file(&root.path)? {
        return Ok(());
    }
    if let Some(file) = read_file_info(root, &root.path, &relative_path, diagnostics, control)? {
        files.push(file);
    }
    Ok(())
}

pub(super) fn scan_root_directory(
    domain: &ScanDomain,
    scope: &ScanScope,
    files: &mut Vec<DiscoveredFile>,
    diagnostics: &mut ScanDiagnostics,
    control: &TaskControl,
) -> Result<(), HostError> {
    if !scope.intersects_directory(&domain.root.path) {
        return Ok(());
    }
    if !domain.root.policy.can_descend(&domain.root.path)? {
        return Ok(());
    }
    let mut visited = HashSet::from([domain.canonical_path.clone()]);
    walk(
        &domain.root,
        scope,
        &domain.root.path,
        0,
        &mut visited,
        files,
        diagnostics,
        control,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn walk(
    root: &RootSpec,
    scope: &ScanScope,
    current_path: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    files: &mut Vec<DiscoveredFile>,
    diagnostics: &mut ScanDiagnostics,
    control: &TaskControl,
) -> Result<(), HostError> {
    control_check(control)?;
    let read_directory = fs::read_dir(current_path)
        .map_err(|error| scan_error("read directory", current_path, error))?;
    let mut entries = read_directory
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| scan_error("read directory entry", current_path, error))?;
    entries.sort_by_key(fs::DirEntry::file_name);

    for entry in entries {
        control_check(control)?;
        let absolute_path = entry.path();
        if !scope.intersects_directory(&absolute_path) {
            continue;
        }
        let relative_path = absolute_path.strip_prefix(&root.path).map_err(|error| {
            HostError::internal(format!("scanner produced an out-of-root path: {error}"))
        })?;
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(scan_error("inspect directory entry", &absolute_path, error)),
        };
        let (is_directory, is_file) = if file_type.is_symlink() {
            if !root.follow {
                continue;
            }
            if !root.policy.includes_file(&absolute_path)?
                && !root.policy.can_descend(&absolute_path)?
            {
                continue;
            }
            match fs::metadata(&absolute_path) {
                Ok(metadata) => (metadata.is_dir(), metadata.is_file()),
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(scan_error("inspect link target", &absolute_path, error)),
            }
        } else {
            (file_type.is_dir(), file_type.is_file())
        };

        if is_directory {
            if !scope.intersects_directory(&absolute_path) {
                continue;
            }
            if !root.recursive
                || root.max_depth.is_some_and(|maximum| depth + 1 >= maximum)
                || !root.policy.can_descend(&absolute_path)?
            {
                continue;
            }
            let canonical = match fs::canonicalize(&absolute_path) {
                Ok(canonical) => canonical,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(scan_error("resolve directory", &absolute_path, error)),
            };
            if !visited.insert(canonical) {
                continue;
            }
            walk(
                root,
                scope,
                &absolute_path,
                depth + 1,
                visited,
                files,
                diagnostics,
                control,
            )?;
            continue;
        }
        if !scope.includes_file(&absolute_path) {
            continue;
        }
        if !is_file
            || root.max_depth.is_some_and(|maximum| depth + 1 > maximum)
            || !root.policy.includes_file(&absolute_path)?
        {
            continue;
        }
        if let Some(file) =
            read_file_info(root, &absolute_path, relative_path, diagnostics, control)?
        {
            files.push(file);
        }
    }
    Ok(())
}

pub(super) fn read_file_info(
    root: &RootSpec,
    absolute_path: &Path,
    relative_path: &Path,
    diagnostics: &mut ScanDiagnostics,
    control: &TaskControl,
) -> Result<Option<DiscoveredFile>, HostError> {
    control_check(control)?;
    let metadata = match fs::metadata(absolute_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(scan_error("inspect source", absolute_path, error)),
    };
    if !metadata.is_file() {
        return Ok(None);
    }
    if metadata.len() == 0 {
        record_skipped(
            diagnostics,
            absolute_path,
            SkippedFileReason::Empty,
            Some(0),
            None,
        );
        return Ok(None);
    }
    if let Some(maximum) = root.max_file_size_bytes
        && metadata.len() > maximum
    {
        record_skipped(
            diagnostics,
            absolute_path,
            SkippedFileReason::TooLarge,
            Some(metadata.len()),
            Some(maximum),
        );
        return Ok(None);
    }
    let modified_epoch_ms = modified_epoch_ms(&metadata);
    let source_fingerprint = source_fingerprint(metadata.len(), modified_epoch_ms);
    Ok(Some(DiscoveredFile {
        root: root.path.clone(),
        relative_path: relative_path.to_path_buf(),
        size_bytes: metadata.len(),
        modified_epoch_ms,
        source_fingerprint,
    }))
}

pub(super) fn read_batch_sync(
    request: &ReadBatchRequest,
    control: &TaskControl,
) -> Result<Vec<SourceFile>, HostError> {
    let mut sources = Vec::with_capacity(request.files.len());
    for file in &request.files {
        control_check(control)?;
        validate_relative_path(&file.relative_path)?;
        let root_metadata = fs::metadata(&file.root)
            .map_err(|error| scan_error("inspect workspace root", &file.root, error))?;
        let absolute_path = if root_metadata.is_file() {
            file.root.clone()
        } else {
            file.root.join(&file.relative_path)
        };
        let handle = File::open(&absolute_path).map_err(|error| {
            HostError::storage_failure(
                "native-scanner",
                format!("could not open source {}: {error}", absolute_path.display()),
            )
        })?;
        let (bytes, source_fingerprint) = read_source_snapshot(&absolute_path, handle)?;
        control_check(control)?;
        sources.push(SourceFile {
            root: file.root.clone(),
            relative_path: file.relative_path.clone(),
            bytes,
            source_fingerprint,
        });
    }
    Ok(sources)
}

pub(super) fn scan_error(action: &str, path: &Path, error: impl std::fmt::Display) -> HostError {
    HostError::storage_failure(
        "native-scanner",
        format!("could not {action} {}: {error}", path.display()),
    )
}

pub(super) fn read_source_snapshot(path: &Path, mut file: File) -> Result<(Vec<u8>, String), HostError> {
    let inspect = |file: &File| {
        file.metadata().map_err(|error| {
            HostError::storage_failure(
                "native-scanner",
                format!("could not inspect source {}: {error}", path.display()),
            )
        })
    };
    let before = inspect(&file)?;
    if !before.is_file() {
        return Err(HostError::invalid_argument(format!(
            "source must be a regular file: {}",
            path.display()
        )));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|error| {
        HostError::storage_failure(
            "native-scanner",
            format!("could not read source {}: {error}", path.display()),
        )
    })?;
    let after = inspect(&file)?;
    let actual_size = u64::try_from(bytes.len())
        .map_err(|_| HostError::internal("source byte length exceeds u64"))?;
    validate_source_snapshot(path, &before, &after, actual_size)?;

    let same_file = Handle::from_file(file)
        .and_then(|opened| Handle::from_path(path).map(|current| opened == current))
        .map_err(|error| {
            HostError::storage_failure(
                "native-scanner",
                format!(
                    "could not verify source identity {}: {error}",
                    path.display()
                ),
            )
        })?;
    if !same_file {
        return Err(HostError::storage_failure(
            "native-scanner",
            format!("source was replaced while reading: {}", path.display()),
        ));
    }
    Ok((
        bytes,
        source_fingerprint(after.len(), modified_epoch_ms(&after)),
    ))
}

pub(super) fn validate_source_snapshot(
    path: &Path,
    before: &Metadata,
    after: &Metadata,
    actual_size: u64,
) -> Result<(), HostError> {
    // Compare the full timestamp; the public fingerprint intentionally uses milliseconds.
    if before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
        || actual_size != after.len()
    {
        return Err(HostError::storage_failure(
            "native-scanner",
            format!("source changed while reading: {}", path.display()),
        ));
    }
    Ok(())
}

pub(super) fn validate_relative_path(path: &Path) -> Result<(), HostError> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(HostError::invalid_argument(format!(
            "source path must be a non-empty relative path: {}",
            path.display()
        )));
    }
    Ok(())
}

pub(super) fn modified_epoch_ms(metadata: &Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
}

pub(super) fn source_fingerprint(size_bytes: u64, modified_epoch_ms: Option<u64>) -> String {
    modified_epoch_ms.map_or_else(
        || format!("metadata-v1:{size_bytes}:unknown"),
        |modified| format!("metadata-v1:{size_bytes}:{modified}"),
    )
}

pub(super) fn record_skipped(
    diagnostics: &mut ScanDiagnostics,
    path: &Path,
    reason: SkippedFileReason,
    size_bytes: Option<u64>,
    limit_bytes: Option<u64>,
) {
    diagnostics.skipped_files += 1;
    match reason {
        SkippedFileReason::Empty => diagnostics.skipped_by_reason.empty += 1,
        SkippedFileReason::TooLarge => diagnostics.skipped_by_reason.too_large += 1,
        SkippedFileReason::Unsupported => diagnostics.skipped_by_reason.unsupported += 1,
        SkippedFileReason::Binary => diagnostics.skipped_by_reason.binary += 1,
    }
    if diagnostics.skipped_samples.len() < MAX_SKIPPED_FILE_SAMPLES {
        diagnostics.skipped_samples.push(SkippedFile {
            path: path.to_path_buf(),
            reason,
            size_bytes,
            limit_bytes,
        });
    }
}

