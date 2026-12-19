//! Prepare, publish, recover, and remove workspace index storage.

use std::{fs, path::Path};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::manifest::{is_readable_published_index_manifest, write_workspace_manifest};
use crate::{
    EngineError,
    domain::{Workspace, WorkspaceLayout},
    storage::IndexStore,
    utils::{
        atomic_write, directory_exists, ensure_directory, reject_symlink, sha256_hex,
        sync_directory,
    },
};

const REBUILD_FREE_SPACE_MULTIPLIER: u64 = 2;
#[cfg(not(test))]
const REBUILD_HEADROOM_BYTES: u64 = 4 * 1024 * 1024 * 1024;
#[cfg(test)]
const REBUILD_HEADROOM_BYTES: u64 = 0;

/// Space decision for an atomic rebuild.
///
/// The active generation is retained until the staged generation is published,
/// so a same-size rebuild needs roughly twice the active bytes plus native
/// temporary headroom. The hard floor is one active generation: below that even
/// a much smaller rebuild is unlikely to fit, and rejecting early avoids filling
/// the filesystem. Between the floor and the conservative target we proceed with
/// a warning, because the new generation may be smaller (model/selection change)
/// and publication is atomic with rollback. A failed build keeps the active
/// index and reports the ordinary I/O error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RebuildSpace {
    Sufficient { target: u64 },
    Limited { minimum: u64, target: u64 },
    Insufficient { minimum: u64, target: u64 },
}

fn rebuild_space(active_bytes: u64, available_bytes: Option<u64>) -> RebuildSpace {
    if active_bytes == 0 {
        return RebuildSpace::Sufficient { target: 0 };
    }
    let Some(available_bytes) = available_bytes else {
        return RebuildSpace::Sufficient { target: 0 };
    };
    let minimum = active_bytes;
    let target = active_bytes
        .saturating_mul(REBUILD_FREE_SPACE_MULTIPLIER)
        .saturating_add(REBUILD_HEADROOM_BYTES);
    if available_bytes < minimum {
        RebuildSpace::Insufficient { minimum, target }
    } else if available_bytes < target {
        RebuildSpace::Limited { minimum, target }
    } else {
        RebuildSpace::Sufficient { target }
    }
}

pub(crate) fn preflight_rebuild(
    storage_dir: &Path,
    active_index: &Path,
) -> Result<(), EngineError> {
    if !active_index.is_dir() {
        return Ok(());
    }
    let active_bytes = directory_size(active_index)?;
    if active_bytes == 0 {
        return Ok(());
    }
    let available_bytes = available_space(storage_dir)?;
    let Some(available_bytes) = available_bytes else {
        tracing::debug!(path = %storage_dir.display(), "rebuild disk preflight unavailable");
        return Ok(());
    };
    match rebuild_space(active_bytes, Some(available_bytes)) {
        RebuildSpace::Sufficient { target } => {
            tracing::info!(
                active_index_bytes = active_bytes,
                available_bytes,
                required_bytes = target,
                "rebuild disk preflight passed"
            );
            Ok(())
        }
        RebuildSpace::Limited { minimum, target } => {
            tracing::warn!(
                active_index_bytes = active_bytes,
                available_bytes,
                minimum_bytes = minimum,
                target_bytes = target,
                "rebuild disk preflight is below the conservative same-size margin; the new generation may be smaller, and a failed build retains the active index"
            );
            Ok(())
        }
        RebuildSpace::Insufficient { minimum, target } => {
            Err(EngineError::storage_failure(format!(
                "insufficient disk space for atomic rebuild: active index={active_bytes} bytes, available={available_bytes} bytes, required at least {minimum} bytes"
            ))
            .with_help(format!(
                "Free at least {minimum} bytes (one active index copy); the conservative same-size margin is {target} bytes. The active index is retained on failure; remove stale temp/backup data or move the workspace to a larger filesystem before retrying."
            )))
        }
    }
}

fn directory_size(path: &Path) -> Result<u64, EngineError> {
    let mut total = 0_u64;
    for entry in fs::read_dir(path).map_err(build_io)? {
        let entry = entry.map_err(build_io)?;
        let file_type = entry.file_type().map_err(build_io)?;
        if file_type.is_dir() {
            total = total.saturating_add(directory_size(&entry.path())?);
        } else if file_type.is_file() {
            total = total.saturating_add(entry.metadata().map_err(build_io)?.len());
        }
    }
    Ok(total)
}

#[cfg(unix)]
fn available_space(path: &Path) -> Result<Option<u64>, EngineError> {
    let stats = rustix::fs::statvfs(path).map_err(|error| {
        EngineError::storage_failure(format!(
            "inspect free disk space at {}: {error}",
            path.display()
        ))
    })?;
    Ok(Some(stats.f_bavail.saturating_mul(stats.f_frsize.max(1))))
}

#[cfg(not(unix))]
fn available_space(_path: &Path) -> Result<Option<u64>, EngineError> {
    Ok(None)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BuildRecord {
    index_version: u32,
    generation: String,
    previous_manifest: Option<String>,
    had_index: bool,
    publishing: bool,
}

impl BuildRecord {
    fn validate(&self) -> Result<(), EngineError> {
        if self.index_version != super::CURRENT_INDEX_VERSION {
            return Err(EngineError::storage_failure(format!(
                "unsupported workspace build index version {}; expected {}",
                self.index_version,
                super::CURRENT_INDEX_VERSION,
            )));
        }
        if Uuid::parse_str(&self.generation).is_err() {
            return Err(EngineError::storage_failure(
                "invalid workspace build ownership record",
            ));
        }
        Ok(())
    }
}

/// Whether a rebuild is staging a new generation while the previously
/// published generation remains intact and readable (P2). True only with a
/// validated build record that has not entered publication, a previous
/// index directory, and an unchanged compatible manifest. Any doubt (missing
/// or corrupt record, incompatible metadata, filesystem trouble) is false:
/// readers keep polling through the normal admission path or trigger recovery
/// there instead.
pub(crate) fn rebuild_staging_published(source_root: &Path, layout: &WorkspaceLayout) -> bool {
    let Ok(Some(record)) = read_record(layout) else {
        return false;
    };
    if !record.had_index || record.publishing {
        return false;
    }
    let Some(expected_manifest) = record.previous_manifest.as_deref() else {
        return false;
    };
    let Ok(Some(manifest)) = read_optional(layout.manifest_path()) else {
        return false;
    };
    sha256_hex(&manifest) == expected_manifest
        && is_readable_published_index_manifest(source_root, layout, &manifest)
        && crate::utils::directory_exists(layout.index_dir()).is_ok_and(|exists| exists)
}

/// Call while holding the workspace read lock; a pending swap must recover before reads.
pub(crate) fn needs_recovery(layout: &WorkspaceLayout) -> Result<bool, EngineError> {
    let Some(record) = read_record(layout)? else {
        return directory_exists(layout.backup_index_dir());
    };
    Ok(record.publishing && !is_committed(layout, &record)?)
}

pub(crate) fn recover_build(layout: &WorkspaceLayout) -> Result<(), EngineError> {
    recover_build_with(layout, false, &IndexStore::delete)
}

pub(crate) fn recover_build_for_rebuild(layout: &WorkspaceLayout) -> Result<(), EngineError> {
    recover_build_with(layout, true, &IndexStore::delete)
}

fn recover_build_with(
    layout: &WorkspaceLayout,
    discard_invalid: bool,
    delete_storage: &impl Fn(&Path) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    let record = match read_record(layout) {
        Ok(Some(record)) => record,
        Ok(None) => {
            if directory_exists(layout.backup_index_dir())? {
                return Err(EngineError::storage_failure(
                    "workspace backup has no build record; cannot safely recover",
                ));
            }
            return cleanup_stage(layout, delete_storage);
        }
        // Without a backup there is no interrupted directory swap to roll back.
        Err(_) if discard_invalid && !directory_exists(layout.backup_index_dir())? => {
            return cleanup_stage(layout, delete_storage);
        }
        Err(error) => return Err(error),
    };
    if is_committed(layout, &record)? {
        delete_storage(layout.backup_index_dir())?;
    } else if record.publishing {
        let current = read_optional(layout.manifest_path())?;
        if current.as_deref().map(sha256_hex) != record.previous_manifest {
            return Err(EngineError::storage_failure(
                "workspace manifest changed during index publication; cannot safely recover",
            ));
        }
        let previous = layout.backup_index_dir();
        if directory_exists(previous)? {
            delete_storage(layout.index_dir())?;
            move_index(previous, layout.index_dir())?;
        } else if !record.had_index {
            delete_storage(layout.index_dir())?;
        }
    }
    cleanup_stage(layout, delete_storage)
}

/// Start a new attempt only after recovering the previous one.
pub(crate) fn prepare_build(target: &Workspace) -> Result<(), EngineError> {
    let generation = target.storage_generation().ok_or_else(|| {
        EngineError::invalid_argument(format!(
            "workspace {}: preparing an index build requires an enabled index",
            target.source_root().display(),
        ))
    })?;
    ensure_directory(target.layout().storage_dir())?;
    if target.layout().has_build_record()?
        || directory_exists(target.layout().backup_index_dir())?
        || directory_exists(target.layout().staged_index_dir())?
    {
        return Err(EngineError::resource_busy(
            "recover the unfinished workspace build before starting another",
        ));
    }
    let record = BuildRecord {
        index_version: super::CURRENT_INDEX_VERSION,
        generation: generation.to_owned(),
        previous_manifest: read_optional(target.layout().manifest_path())?
            .as_deref()
            .map(sha256_hex),
        had_index: directory_exists(target.layout().index_dir())?,
        publishing: false,
    };
    ensure_directory(target.layout().temp_dir())?;
    write_record(target.layout(), &record)?;
    sync_directory(target.layout().storage_dir())?;
    if let Err(error) = ensure_directory(target.layout().staged_index_dir())
        .and_then(|()| sync_directory(target.layout().temp_dir()))
    {
        let _ = discard_build(target);
        return Err(error);
    }
    Ok(())
}

/// A stale completion must never discard a newer attempt or a published index.
pub(crate) fn discard_build(build: &Workspace) -> Result<(), EngineError> {
    let Some(record) = read_record(build.layout())? else {
        return Ok(());
    };
    if Some(record.generation.as_str()) != build.storage_generation()
        || is_committed(build.layout(), &record)?
    {
        return Ok(());
    }
    recover_build(build.layout())
}

pub(crate) fn publish_build(build: Workspace, updated_time: u64) -> Result<(), EngineError> {
    publish_build_with(build, updated_time, &IndexStore::delete)
}

fn publish_build_with(
    mut build: Workspace,
    updated_time: u64,
    delete_storage: &impl Fn(&Path) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    build.record_update(updated_time);
    let layout = build.layout();
    let result = begin_publication(&build).and_then(|()| {
        if directory_exists(build.layout().index_dir())? {
            move_index(build.layout().index_dir(), layout.backup_index_dir())?;
        }
        move_index(
            build.layout().staged_index_dir(),
            build.layout().index_dir(),
        )?;
        // Only this atomic file replacement commits the new generation.
        let bytes = fs::read(layout.staged_manifest_path()).map_err(build_io)?;
        atomic_write(layout.manifest_path(), &bytes)
    });
    if let Err(error) = result {
        let _ = discard_build(&build);
        return Err(error);
    }
    // Keep the record if cleanup fails, so the next writer can finish it.
    let _ = recover_build_with(layout, false, delete_storage);
    Ok(())
}

fn begin_publication(build: &Workspace) -> Result<(), EngineError> {
    let layout = build.layout();
    let mut record = read_record(layout)?
        .ok_or_else(|| EngineError::storage_failure("workspace build record is missing"))?;
    if Some(record.generation.as_str()) != build.storage_generation() || record.publishing {
        return Err(EngineError::storage_failure(
            "workspace build no longer owns the pending publication",
        ));
    }
    if read_optional(layout.manifest_path())?
        .as_deref()
        .map(sha256_hex)
        != record.previous_manifest
    {
        return Err(EngineError::storage_failure(
            "workspace manifest changed while building the index",
        ));
    }
    write_workspace_manifest(layout.staged_manifest_path(), build)?;
    record.publishing = true;
    write_record(layout, &record)
}

/// Both parents must be durable before the manifest may commit a directory move.
fn move_index(from: &Path, to: &Path) -> Result<(), EngineError> {
    if !directory_exists(from)? {
        return Err(EngineError::storage_failure(format!(
            "index directory is missing: {}",
            from.display(),
        )));
    }
    reject_symlink(to)?;
    fs::rename(from, to).map_err(build_io)?;
    sync_directory(from.parent().expect("index parent"))?;
    sync_directory(to.parent().expect("index parent"))
}

pub(crate) fn drop_index_storage(layout: &WorkspaceLayout) -> Result<(), EngineError> {
    IndexStore::delete(layout.index_dir())?;
    reject_symlink(layout.temp_dir())?;
    IndexStore::delete(layout.backup_index_dir())?;
    cleanup_stage(layout, &IndexStore::delete)
}

fn cleanup_stage(
    layout: &WorkspaceLayout,
    delete_storage: &impl Fn(&Path) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    reject_symlink(layout.temp_dir())?;
    delete_storage(layout.staged_index_dir())?;
    for path in [layout.staged_manifest_path(), layout.build_record_path()] {
        reject_symlink(path)?;
        match fs::remove_file(path) {
            Ok(()) => sync_directory(layout.temp_dir())?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(build_io(error)),
        }
    }
    match fs::remove_dir(layout.temp_dir()) {
        Ok(()) => sync_directory(layout.storage_dir()),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty
            ) =>
        {
            Ok(())
        }
        Err(error) => Err(build_io(error)),
    }
}

fn read_record(layout: &WorkspaceLayout) -> Result<Option<BuildRecord>, EngineError> {
    reject_symlink(layout.temp_dir())?;
    read_optional(layout.build_record_path())?
        .as_deref()
        .map(decode_build)
        .transpose()
}

fn decode_build(bytes: &[u8]) -> Result<BuildRecord, EngineError> {
    let build: BuildRecord = serde_json::from_slice(bytes).map_err(|error| {
        EngineError::storage_failure(format!("invalid workspace build record: {error}"))
    })?;
    build.validate()?;
    Ok(build)
}

fn is_committed(layout: &WorkspaceLayout, build: &BuildRecord) -> Result<bool, EngineError> {
    let bytes = read_optional(layout.manifest_path())?;
    let generation = bytes
        .as_deref()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(bytes).ok())
        .and_then(|value| {
            value
                .get("storageGeneration")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
    Ok(generation.as_deref() == Some(&build.generation))
}

fn write_record(layout: &WorkspaceLayout, record: &BuildRecord) -> Result<(), EngineError> {
    record.validate()?;
    let bytes = serde_json::to_vec_pretty(record)
        .map_err(|error| EngineError::internal(format!("encode workspace build: {error}")))?;
    atomic_write(layout.build_record_path(), &bytes)
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, EngineError> {
    reject_symlink(path)?;
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(build_io(error)),
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "used as a Result::map_err callback"
)]
fn build_io(error: std::io::Error) -> EngineError {
    EngineError::from_io("access workspace build state", &error)
}

#[cfg(test)]
mod tests;
