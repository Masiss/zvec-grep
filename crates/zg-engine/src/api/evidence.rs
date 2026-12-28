//! Bounded, hash-checked source evidence for externally driven retrieval.
//!
//! This is the R1 internal contract: it reuses [`ContentRange`] coordinates and
//! returns typed items plus explicit gaps. It does not search, generate text or
//! publish a new MCP/CLI response shape.

use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::context::result::ContentRange;

/// Schema version for serialized evidence packs.
pub const EVIDENCE_SCHEMA_VERSION: u32 = 1;
const MAX_EVIDENCE_REQUESTS: usize = 256;
const MAX_EVIDENCE_SOURCE_FILES: usize = 64;
const MAX_EVIDENCE_SOURCE_BYTES: usize = 64 * 1024 * 1024;

/// Per-pack bounds. A pack never exceeds these values; overflow is an explicit gap.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EvidenceBudget {
    pub max_bytes: usize,
    pub max_items: usize,
}

/// One requested source span.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EvidenceRequest {
    pub project: String,
    pub relative_path: PathBuf,
    /// SHA-256 of the whole source file at discovery time.
    pub expected_sha256: String,
    /// Half-open UTF-8 byte offsets into the file.
    pub start_byte: usize,
    pub end_byte: usize,
    /// Optional locator assertions; a mismatch is `StaleCoordinates`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_start_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_end_line: Option<usize>,
}

/// One validated source span.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EvidenceItem {
    pub project: String,
    pub relative_path: PathBuf,
    pub source_sha256: String,
    pub range: ContentRange,
    pub content: String,
}

/// Why a requested span could not be included as evidence.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceGapCode {
    InvalidProject,
    AbsolutePath,
    Traversal,
    OutOfRoot,
    Symlink,
    Missing,
    StaleHash,
    InvalidRange,
    StaleCoordinates,
    NotUtf8,
    SnippetBudgetExceeded,
    ItemBudgetExceeded,
    RequestBudgetExceeded,
    SourceBudgetExceeded,
}

/// A typed gap; never silently replaced by a different source version.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EvidenceGap {
    pub code: EvidenceGapCode,
    pub project: String,
    pub relative_path: PathBuf,
    pub detail: String,
}

/// Pack-level disposition.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceStatus {
    Ok,
    Partial,
    Empty,
    Failed,
}

/// Bounded evidence plus explicit gaps.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EvidencePack {
    pub schema_version: u32,
    pub status: EvidenceStatus,
    pub items: Vec<EvidenceItem>,
    pub gaps: Vec<EvidenceGap>,
    pub deduplicated: usize,
}

/// Invalid pack input (as opposed to a per-item evidence gap).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EvidenceError {
    InvalidRoot(PathBuf),
    InvalidBudget,
}

impl fmt::Display for EvidenceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRoot(path) => write!(
                formatter,
                "evidence root is not a directory: {}",
                path.display()
            ),
            Self::InvalidBudget => formatter.write_str("evidence budget must be non-zero"),
        }
    }
}

impl std::error::Error for EvidenceError {}

/// Request-local accounting for source observations shared by private engine pipelines.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct EvidenceUsage {
    pub requests: usize,
    pub unique_sources: usize,
    pub source_bytes_read: usize,
    pub cached_source_reuses: usize,
}

#[derive(Clone)]
struct SourceReadLimits {
    max_files: usize,
    max_bytes: usize,
    signal: Option<tokio_util::sync::CancellationToken>,
}

/// A bounded reader shared by one private retrieval request.
///
/// Source observations remain scoped to the authorized root and this reader's
/// lifetime. Callers must explicitly invalidate a source before asking for a
/// fresh observation; a cached digest is never a revalidation of current bytes.
pub(crate) struct EvidenceReader {
    root: PathBuf,
    root_canonical: PathBuf,
    cache: HashMap<PathBuf, Result<CachedSource, EvidenceGapCode>>,
    source_paths: HashSet<PathBuf>,
    max_requests: usize,
    max_source_files: usize,
    max_source_bytes: usize,
    usage: EvidenceUsage,
}

impl EvidenceReader {
    pub(crate) fn new(root: &Path) -> Result<Self, EvidenceError> {
        Self::with_limits(
            root,
            MAX_EVIDENCE_REQUESTS,
            MAX_EVIDENCE_SOURCE_FILES,
            MAX_EVIDENCE_SOURCE_BYTES,
        )
    }

    pub(crate) fn with_limits(
        root: &Path,
        max_requests: usize,
        max_source_files: usize,
        max_source_bytes: usize,
    ) -> Result<Self, EvidenceError> {
        if max_requests == 0
            || max_requests > MAX_EVIDENCE_REQUESTS
            || max_source_files == 0
            || max_source_files > MAX_EVIDENCE_SOURCE_FILES
            || max_source_bytes == 0
            || max_source_bytes > MAX_EVIDENCE_SOURCE_BYTES
        {
            return Err(EvidenceError::InvalidBudget);
        }
        if !root.is_dir() {
            return Err(EvidenceError::InvalidRoot(root.to_path_buf()));
        }
        let root_canonical = root
            .canonicalize()
            .map_err(|_| EvidenceError::InvalidRoot(root.to_path_buf()))?;
        Ok(Self {
            root: root.to_path_buf(),
            root_canonical,
            cache: HashMap::new(),
            source_paths: HashSet::new(),
            max_requests,
            max_source_files,
            max_source_bytes,
            usage: EvidenceUsage::default(),
        })
    }

    /// Reads and verifies one source interval, reusing this request's source observation.
    pub(crate) fn read(&mut self, request: &EvidenceRequest) -> Result<EvidenceItem, EvidenceGap> {
        match self.read_inner(request, None) {
            Ok(result) => result,
            Err(_) => Err(request_gap(
                request,
                EvidenceGapCode::OutOfRoot,
                "source verification was interrupted".into(),
            )),
        }
    }

    /// Reads one interval while preserving cancellation as an engine failure.
    pub(crate) fn read_with_cancellation(
        &mut self,
        request: &EvidenceRequest,
        signal: Option<&tokio_util::sync::CancellationToken>,
    ) -> crate::EngineResult<Result<EvidenceItem, EvidenceGap>> {
        self.read_inner(request, signal)
    }

    fn read_inner(
        &mut self,
        request: &EvidenceRequest,
        signal: Option<&tokio_util::sync::CancellationToken>,
    ) -> crate::EngineResult<Result<EvidenceItem, EvidenceGap>> {
        self.usage.requests = self.usage.requests.saturating_add(1);
        if self.usage.requests > self.max_requests {
            return Ok(Err(request_gap(
                request,
                EvidenceGapCode::RequestBudgetExceeded,
                format!("request limit of {} was reached", self.max_requests),
            )));
        }
        check_evidence_cancellation(signal)?;
        if request.project.trim().is_empty() {
            return Ok(Err(request_gap(
                request,
                EvidenceGapCode::InvalidProject,
                "project must not be empty".into(),
            )));
        }
        let path = match resolve_path(&self.root, &self.root_canonical, &request.relative_path) {
            Ok(path) => path,
            Err(code) => {
                return Ok(Err(request_gap(
                    request,
                    code,
                    format!("path rejected: {}", request.relative_path.display()),
                )));
            }
        };
        let source = acquire_source(
            &mut self.cache,
            &mut self.source_paths,
            &self.root_canonical,
            &path,
            &SourceReadLimits {
                max_files: self.max_source_files,
                max_bytes: self.max_source_bytes,
                signal: signal.cloned(),
            },
            &mut self.usage,
        );
        let source = match source {
            Ok(source) => source,
            Err(AcquireSourceError::Cancelled) => {
                return Err(crate::EngineError::cancelled(
                    "retrieval request was cancelled during source verification",
                ));
            }
            Err(AcquireSourceError::Gap(code)) => {
                let detail = if code == EvidenceGapCode::SourceBudgetExceeded {
                    format!("source acquisition limit reached: {}", path.display())
                } else {
                    format!("cannot read: {}", path.display())
                };
                return Ok(Err(request_gap(request, code, detail)));
            }
        };
        check_evidence_cancellation(signal)?;
        if source.sha256 != request.expected_sha256.to_ascii_lowercase() {
            return Ok(Err(request_gap(
                request,
                EvidenceGapCode::StaleHash,
                format!(
                    "expected {}, found {}",
                    request.expected_sha256, source.sha256
                ),
            )));
        }
        let Some(text) = source.text.as_deref() else {
            return Ok(Err(request_gap(
                request,
                EvidenceGapCode::NotUtf8,
                "source is not valid UTF-8".into(),
            )));
        };
        let range = match range_for(text, request) {
            Ok(range) => range,
            Err(code) => {
                return Ok(Err(request_gap(
                    request,
                    code,
                    "requested byte range is invalid".into(),
                )));
            }
        };
        Ok(Ok(EvidenceItem {
            project: request.project.clone(),
            relative_path: request.relative_path.clone(),
            source_sha256: source.sha256.clone(),
            range,
            content: text[request.start_byte..request.end_byte].to_owned(),
        }))
    }

    /// Drops one cached source observation without refunding work or source admission.
    pub(crate) fn invalidate(&mut self, relative_path: &Path) -> Result<(), EvidenceGapCode> {
        let path = resolve_path(&self.root, &self.root_canonical, relative_path)?;
        self.cache.remove(&path);
        Ok(())
    }

    #[must_use]
    pub(crate) fn usage(&self) -> EvidenceUsage {
        EvidenceUsage {
            unique_sources: self.source_paths.len(),
            ..self.usage
        }
    }
}

fn request_gap(request: &EvidenceRequest, code: EvidenceGapCode, detail: String) -> EvidenceGap {
    EvidenceGap {
        code,
        project: request.project.clone(),
        relative_path: request.relative_path.clone(),
        detail,
    }
}

fn check_evidence_cancellation(
    signal: Option<&tokio_util::sync::CancellationToken>,
) -> crate::EngineResult<()> {
    if signal.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(crate::EngineError::cancelled(
            "retrieval request was cancelled during source verification",
        ));
    }
    Ok(())
}

/// Validates and assembles a bounded evidence pack.
///
/// Files are read and hashed once per canonical path, up to fixed acquisition
/// limits of 256 requests, 64 sources and 64 MiB read per pack. Missing,
/// changed, out-of-root, symlinked or over-budget sources produce gaps, never
/// replacement content. Duplicate identical requests are collapsed.
///
/// # Errors
///
/// Returns [`EvidenceError`] when the root is not a directory or the budget is
/// zero. Per-span failures are returned in [`EvidencePack::gaps`].
#[allow(clippy::too_many_lines)]
pub fn assemble(
    root: &Path,
    requests: &[EvidenceRequest],
    budget: EvidenceBudget,
) -> Result<EvidencePack, EvidenceError> {
    if budget.max_bytes == 0 || budget.max_items == 0 {
        return Err(EvidenceError::InvalidBudget);
    }
    let mut reader = EvidenceReader::new(root)?;
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    let mut gaps = Vec::new();
    let mut used_bytes = 0usize;
    let mut deduplicated = 0usize;

    for request in requests.iter().take(MAX_EVIDENCE_REQUESTS) {
        if request.project.trim().is_empty() {
            gaps.push(request_gap(
                request,
                EvidenceGapCode::InvalidProject,
                "project must not be empty".into(),
            ));
            continue;
        }
        let key = (
            request.relative_path.clone(),
            request.start_byte,
            request.end_byte,
            request.expected_sha256.to_ascii_lowercase(),
            request.project.clone(),
        );
        if !seen.insert(key) {
            deduplicated += 1;
            continue;
        }
        if items.len() >= budget.max_items {
            gaps.push(request_gap(
                request,
                EvidenceGapCode::ItemBudgetExceeded,
                "item budget exhausted before source acquisition".into(),
            ));
            continue;
        }
        let item = match reader.read(request) {
            Ok(item) => item,
            Err(gap) => {
                gaps.push(gap);
                continue;
            }
        };
        if item.content.len() > budget.max_bytes.saturating_sub(used_bytes) {
            gaps.push(request_gap(
                request,
                EvidenceGapCode::SnippetBudgetExceeded,
                format!(
                    "{} bytes exceeds remaining snippet budget",
                    item.content.len()
                ),
            ));
            continue;
        }
        used_bytes += item.content.len();
        items.push(item);
    }

    if requests.len() > MAX_EVIDENCE_REQUESTS {
        let omitted = &requests[MAX_EVIDENCE_REQUESTS];
        gaps.push(EvidenceGap {
            code: EvidenceGapCode::RequestBudgetExceeded,
            project: omitted.project.clone(),
            relative_path: omitted.relative_path.clone(),
            detail: format!(
                "{} requests were not processed; the per-pack limit is {MAX_EVIDENCE_REQUESTS}",
                requests.len() - MAX_EVIDENCE_REQUESTS
            ),
        });
    }

    let status = match (items.is_empty(), gaps.is_empty()) {
        (true, true) => EvidenceStatus::Empty,
        (true, false) => EvidenceStatus::Failed,
        (false, true) => EvidenceStatus::Ok,
        (false, false) => EvidenceStatus::Partial,
    };
    Ok(EvidencePack {
        schema_version: EVIDENCE_SCHEMA_VERSION,
        status,
        items,
        gaps,
        deduplicated,
    })
}

enum AcquireSourceError {
    Gap(EvidenceGapCode),
    Cancelled,
}

enum CachedReadError {
    Gap(EvidenceGapCode, usize),
    Cancelled(usize),
}

fn acquire_source<'source>(
    cache: &'source mut HashMap<PathBuf, Result<CachedSource, EvidenceGapCode>>,
    source_paths: &mut HashSet<PathBuf>,
    root_canonical: &Path,
    path: &Path,
    limits: &SourceReadLimits,
    usage: &mut EvidenceUsage,
) -> Result<&'source CachedSource, AcquireSourceError> {
    if cache.contains_key(path) {
        usage.cached_source_reuses = usage.cached_source_reuses.saturating_add(1);
    } else if !source_paths.contains(path) && source_paths.len() >= limits.max_files {
        cache.insert(
            path.to_path_buf(),
            Err(EvidenceGapCode::SourceBudgetExceeded),
        );
    } else {
        source_paths.insert(path.to_path_buf());
        let remaining = limits.max_bytes.saturating_sub(usage.source_bytes_read);
        match CachedSource::read(root_canonical, path, remaining, limits.signal.as_ref()) {
            Ok(source) => {
                usage.source_bytes_read = usage.source_bytes_read.saturating_add(source.bytes_read);
                cache.insert(path.to_path_buf(), Ok(source));
            }
            Err(CachedReadError::Gap(code, bytes_read)) => {
                usage.source_bytes_read = usage.source_bytes_read.saturating_add(bytes_read);
                cache.insert(path.to_path_buf(), Err(code));
            }
            Err(CachedReadError::Cancelled(bytes_read)) => {
                usage.source_bytes_read = usage.source_bytes_read.saturating_add(bytes_read);
                return Err(AcquireSourceError::Cancelled);
            }
        }
    }
    cache
        .get(path)
        .ok_or(AcquireSourceError::Gap(EvidenceGapCode::OutOfRoot))?
        .as_ref()
        .map_err(|code| AcquireSourceError::Gap(*code))
}

/// Revalidates every item against the current source before a final answer.
///
/// Returns gaps for changed hashes, changed coordinates or changed content.
/// An empty result means every citation still matches its source.
///
/// # Errors
///
/// Returns [`EvidenceError::InvalidRoot`] when the root is not a directory.
pub fn revalidate(root: &Path, pack: &EvidencePack) -> Result<Vec<EvidenceGap>, EvidenceError> {
    let mut reader = EvidenceReader::new(root)?;
    let mut gaps = Vec::new();
    for item in pack.items.iter().take(MAX_EVIDENCE_REQUESTS) {
        if item.project.trim().is_empty() {
            gaps.push(item_gap(
                EvidenceGapCode::InvalidProject,
                item,
                "project must not be empty during revalidation",
            ));
            continue;
        }
        let Some((start_byte, end_byte)) = range_offsets(&item.range) else {
            gaps.push(item_gap(
                EvidenceGapCode::InvalidRange,
                item,
                "citation range is not byte-addressable",
            ));
            continue;
        };
        let (expected_start_line, expected_end_line) = match &item.range {
            ContentRange::Text {
                start_line,
                end_line,
                ..
            } => (Some(*start_line), Some(*end_line)),
            ContentRange::File | ContentRange::Byte { .. } => (None, None),
        };
        let request = EvidenceRequest {
            project: item.project.clone(),
            relative_path: item.relative_path.clone(),
            expected_sha256: item.source_sha256.clone(),
            start_byte,
            end_byte,
            expected_start_line,
            expected_end_line,
        };
        match reader.read(&request) {
            Err(gap) => {
                let detail = match gap.code {
                    EvidenceGapCode::AbsolutePath
                    | EvidenceGapCode::Traversal
                    | EvidenceGapCode::OutOfRoot
                    | EvidenceGapCode::Symlink
                    | EvidenceGapCode::Missing => "path rejected during revalidation",
                    EvidenceGapCode::StaleHash => "source hash changed after assembly",
                    EvidenceGapCode::NotUtf8 => "source is no longer valid UTF-8",
                    EvidenceGapCode::InvalidRange => "citation range is not byte-addressable",
                    EvidenceGapCode::StaleCoordinates => {
                        "citation coordinates are invalid for the current source"
                    }
                    EvidenceGapCode::SourceBudgetExceeded => {
                        "source acquisition limit reached during revalidation"
                    }
                    EvidenceGapCode::InvalidProject => {
                        "project must not be empty during revalidation"
                    }
                    EvidenceGapCode::SnippetBudgetExceeded
                    | EvidenceGapCode::ItemBudgetExceeded
                    | EvidenceGapCode::RequestBudgetExceeded => {
                        "revalidation request limit exceeded"
                    }
                };
                gaps.push(item_gap(gap.code, item, detail));
            }
            Ok(verified) if verified.range != item.range || verified.content != item.content => {
                gaps.push(item_gap(
                    EvidenceGapCode::StaleCoordinates,
                    item,
                    "citation coordinates or content do not match the current source",
                ));
            }
            Ok(_) => {}
        }
    }
    if pack.items.len() > MAX_EVIDENCE_REQUESTS {
        let omitted = &pack.items[MAX_EVIDENCE_REQUESTS];
        gaps.push(item_gap(
            EvidenceGapCode::RequestBudgetExceeded,
            omitted,
            "revalidation request limit exceeded; remaining items were not read",
        ));
    }
    Ok(gaps)
}

fn item_gap(code: EvidenceGapCode, item: &EvidenceItem, detail: &str) -> EvidenceGap {
    EvidenceGap {
        code,
        project: item.project.clone(),
        relative_path: item.relative_path.clone(),
        detail: detail.into(),
    }
}

struct CachedSource {
    sha256: String,
    text: Option<String>,
    bytes_read: usize,
}

impl CachedSource {
    fn read(
        root: &Path,
        path: &Path,
        max_bytes: usize,
        signal: Option<&tokio_util::sync::CancellationToken>,
    ) -> Result<Self, CachedReadError> {
        let file = open_evidence_file(root, path).map_err(|code| CachedReadError::Gap(code, 0))?;
        let read_limit = max_bytes.saturating_add(1);
        let mut file = file.take(u64::try_from(read_limit).unwrap_or(u64::MAX));
        let bytes = read_source_bytes(&mut file, max_bytes, signal)?;
        if bytes.len() > max_bytes {
            let bytes_read = bytes.len();
            return Err(CachedReadError::Gap(
                EvidenceGapCode::SourceBudgetExceeded,
                bytes_read,
            ));
        }
        let bytes_read = bytes.len();
        let sha256 = hex::encode(Sha256::digest(&bytes));
        let text = String::from_utf8(bytes).ok();
        Ok(Self {
            sha256,
            text,
            bytes_read,
        })
    }
}

fn read_source_bytes(
    reader: &mut impl Read,
    max_bytes: usize,
    signal: Option<&tokio_util::sync::CancellationToken>,
) -> Result<Vec<u8>, CachedReadError> {
    const CHUNK_BYTES: usize = 64 * 1024;
    let read_limit = max_bytes.saturating_add(1);
    let mut bytes = Vec::new();
    let mut chunk = vec![0_u8; CHUNK_BYTES];
    loop {
        if signal.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
            return Err(CachedReadError::Cancelled(bytes.len()));
        }
        let remaining = read_limit.saturating_sub(bytes.len());
        if remaining == 0 {
            break;
        }
        let read = match reader.read(&mut chunk[..remaining.min(CHUNK_BYTES)]) {
            Ok(read) => read,
            Err(_) if signal.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) => {
                return Err(CachedReadError::Cancelled(bytes.len()));
            }
            Err(_) => {
                return Err(CachedReadError::Gap(
                    EvidenceGapCode::OutOfRoot,
                    bytes.len(),
                ));
            }
        };
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    if signal.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(CachedReadError::Cancelled(bytes.len()));
    }
    Ok(bytes)
}

/// Opens a resolved source path without following a replaced ancestor on Unix.
fn open_evidence_file(root: &Path, path: &Path) -> Result<std::fs::File, EvidenceGapCode> {
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;

        let relative = path
            .strip_prefix(root)
            .map_err(|_| EvidenceGapCode::OutOfRoot)?;
        let components = relative.components().collect::<Vec<_>>();
        if components.is_empty() {
            return Err(EvidenceGapCode::OutOfRoot);
        }
        let directory_flags = rustix::fs::OFlags::RDONLY
            | rustix::fs::OFlags::DIRECTORY
            | rustix::fs::OFlags::CLOEXEC
            | rustix::fs::OFlags::NOFOLLOW;
        let mut directory = rustix::fs::open(root, directory_flags, rustix::fs::Mode::empty())
            .map_err(open_errno_gap)?;
        for component in &components[..components.len() - 1] {
            let std::path::Component::Normal(name) = component else {
                return Err(EvidenceGapCode::OutOfRoot);
            };
            directory = rustix::fs::openat(
                &directory,
                *name,
                directory_flags,
                rustix::fs::Mode::empty(),
            )
            .map_err(open_errno_gap)?;
        }
        let std::path::Component::Normal(name) = &components[components.len() - 1] else {
            return Err(EvidenceGapCode::OutOfRoot);
        };
        let file_flags = rustix::fs::OFlags::RDONLY
            | rustix::fs::OFlags::NONBLOCK
            | rustix::fs::OFlags::CLOEXEC
            | rustix::fs::OFlags::NOFOLLOW;
        let descriptor = rustix::fs::openat(
            directory.as_fd(),
            *name,
            file_flags,
            rustix::fs::Mode::empty(),
        )
        .map_err(open_errno_gap)?;
        let file = std::fs::File::from(descriptor);
        if !file
            .metadata()
            .map_err(|_| EvidenceGapCode::OutOfRoot)?
            .is_file()
        {
            return Err(EvidenceGapCode::OutOfRoot);
        }
        Ok(file)
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        crate::utils::open_regular_file(path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                EvidenceGapCode::Missing
            } else {
                EvidenceGapCode::OutOfRoot
            }
        })
    }
}

#[cfg(unix)]
fn open_errno_gap(error: rustix::io::Errno) -> EvidenceGapCode {
    if error == rustix::io::Errno::LOOP {
        EvidenceGapCode::Symlink
    } else if error == rustix::io::Errno::NOENT {
        EvidenceGapCode::Missing
    } else {
        EvidenceGapCode::OutOfRoot
    }
}

fn resolve_path(
    root: &Path,
    root_canonical: &Path,
    relative: &Path,
) -> Result<PathBuf, EvidenceGapCode> {
    if relative.is_absolute() {
        return Err(EvidenceGapCode::AbsolutePath);
    }
    for component in relative.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir => return Err(EvidenceGapCode::Traversal),
            Component::RootDir | Component::Prefix(_) => {
                return Err(EvidenceGapCode::AbsolutePath);
            }
        }
    }
    let mut current = root.to_path_buf();
    for component in relative.components() {
        if let Component::Normal(part) = component {
            current.push(part);
            let metadata = std::fs::symlink_metadata(&current).map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    EvidenceGapCode::Missing
                } else {
                    EvidenceGapCode::OutOfRoot
                }
            })?;
            if metadata.file_type().is_symlink() {
                return Err(EvidenceGapCode::Symlink);
            }
        }
    }
    let canonical = current
        .canonicalize()
        .map_err(|_| EvidenceGapCode::Missing)?;
    if !canonical.starts_with(root_canonical) {
        return Err(EvidenceGapCode::OutOfRoot);
    }
    let metadata = std::fs::metadata(&canonical).map_err(|_| EvidenceGapCode::Missing)?;
    if !metadata.is_file() {
        return Err(EvidenceGapCode::OutOfRoot);
    }
    Ok(canonical)
}

fn range_for(text: &str, request: &EvidenceRequest) -> Result<ContentRange, EvidenceGapCode> {
    let range = range_for_offsets(text, request.start_byte, request.end_byte)?;
    let ContentRange::Text {
        start_line,
        end_line,
        ..
    } = &range
    else {
        return Err(EvidenceGapCode::InvalidRange);
    };
    let (start_line, end_line) = (*start_line, *end_line);
    if request
        .expected_start_line
        .is_some_and(|line| line != start_line)
        || request
            .expected_end_line
            .is_some_and(|line| line != end_line)
    {
        return Err(EvidenceGapCode::StaleCoordinates);
    }
    Ok(range)
}

fn range_for_offsets(
    text: &str,
    start_byte: usize,
    end_byte: usize,
) -> Result<ContentRange, EvidenceGapCode> {
    if start_byte > end_byte
        || end_byte > text.len()
        || !text.is_char_boundary(start_byte)
        || !text.is_char_boundary(end_byte)
    {
        return Err(EvidenceGapCode::InvalidRange);
    }
    let starts = line_starts(text.as_bytes());
    let (start_line, start_column) = position(&starts, start_byte);
    let (end_line, end_column) = position(&starts, end_byte);
    Ok(ContentRange::Text {
        start_line,
        end_line,
        start_byte_offset: start_byte,
        end_byte_offset: end_byte,
        start_byte_column: start_column,
        end_byte_column: end_column,
    })
}

fn line_starts(bytes: &[u8]) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

fn position(starts: &[usize], offset: usize) -> (usize, usize) {
    let index = starts.partition_point(|&start| start <= offset);
    let line = index.max(1);
    let line_start = starts[line - 1];
    (line, offset - line_start)
}

fn range_offsets(range: &ContentRange) -> Option<(usize, usize)> {
    match range {
        ContentRange::Text {
            start_byte_offset,
            end_byte_offset,
            ..
        } => Some((*start_byte_offset, *end_byte_offset)),
        ContentRange::File | ContentRange::Byte { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn digest(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    fn request(
        project: &str,
        relative: &str,
        sha: &str,
        start: usize,
        end: usize,
    ) -> EvidenceRequest {
        EvidenceRequest {
            project: project.into(),
            relative_path: relative.into(),
            expected_sha256: sha.into(),
            start_byte: start,
            end_byte: end,
            expected_start_line: None,
            expected_end_line: None,
        }
    }

    fn budget() -> EvidenceBudget {
        EvidenceBudget {
            max_bytes: 4096,
            max_items: 16,
        }
    }

    #[test]
    fn unicode_ranges_reject_split_codepoints_and_keep_exact_bytes() {
        let dir = tempdir().expect("valid evidence test fixture");
        let text = "a😀b\n中\n";
        fs::write(dir.path().join("unicode.cs"), text).expect("valid evidence test fixture");
        let sha = digest(text.as_bytes());
        let valid = request("p", "unicode.cs", &sha, 1, 5);
        let pack = assemble(dir.path(), &[valid], budget()).expect("valid evidence test fixture");
        assert_eq!(pack.items[0].content, "😀");
        assert_eq!(pack.items[0].range.start_line(), Some(1));
        assert!(matches!(
            pack.items[0].range,
            ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 1,
                end_byte_offset: 5,
                start_byte_column: 1,
                end_byte_column: 5,
            }
        ));

        let split = request("p", "unicode.cs", &sha, 2, 5);
        let pack = assemble(dir.path(), &[split], budget()).expect("valid evidence test fixture");
        assert_eq!(pack.gaps[0].code, EvidenceGapCode::InvalidRange);
    }

    #[test]
    fn crlf_and_eof_coordinates_are_deterministic() {
        let dir = tempdir().expect("valid evidence test fixture");
        let text = "one\r\ntwo\r\nthree";
        fs::write(dir.path().join("crlf.cs"), text).expect("valid evidence test fixture");
        let sha = digest(text.as_bytes());
        let mut req = request("p", "crlf.cs", &sha, 5, 8);
        req.expected_start_line = Some(2);
        req.expected_end_line = Some(2);
        let pack = assemble(dir.path(), &[req], budget()).expect("valid evidence test fixture");
        assert_eq!(pack.items[0].content, "two");
        assert!(matches!(
            pack.items[0].range,
            ContentRange::Text {
                start_line: 2,
                end_line: 2,
                start_byte_column: 0,
                end_byte_column: 3,
                ..
            }
        ));

        let eof = request("p", "crlf.cs", &sha, text.len(), text.len());
        let pack = assemble(dir.path(), &[eof], budget()).expect("valid evidence test fixture");
        assert_eq!(pack.items[0].content, "");
        assert_eq!(pack.items[0].range.start_line(), Some(3));

        let mut stale = request("p", "crlf.cs", &sha, 5, 8);
        stale.expected_start_line = Some(1);
        let pack = assemble(dir.path(), &[stale], budget()).expect("valid evidence test fixture");
        assert_eq!(pack.gaps[0].code, EvidenceGapCode::StaleCoordinates);
    }

    #[test]
    fn exclusive_endpoint_line_is_asserted_not_last_covered_line() {
        let dir = tempdir().expect("valid evidence test fixture");
        let text = "alpha\nbravo\ncharlie";
        fs::write(dir.path().join("endpoint.cs"), text).expect("valid evidence test fixture");
        let sha = digest(text.as_bytes());
        let mut valid = request("p", "endpoint.cs", &sha, 0, 6);
        valid.expected_start_line = Some(1);
        valid.expected_end_line = Some(2);
        let pack = assemble(dir.path(), &[valid], budget()).expect("valid evidence fixture");
        assert_eq!(pack.items[0].content, "alpha\n");
        assert_eq!(pack.items[0].range.last_line(), Some(1));
        assert_eq!(pack.items[0].range.end_line(), Some(2));

        let mut stale = request("p", "endpoint.cs", &sha, 0, 6);
        stale.expected_end_line = Some(1);
        let pack = assemble(dir.path(), &[stale], budget()).expect("valid evidence fixture");
        assert_eq!(pack.gaps[0].code, EvidenceGapCode::StaleCoordinates);
    }

    #[cfg(unix)]
    #[test]
    fn traversal_symlink_and_out_of_root_are_rejected() {
        let dir = tempdir().expect("valid evidence test fixture");
        let outside = tempdir().expect("valid evidence test fixture");
        fs::write(outside.path().join("secret.txt"), "secret")
            .expect("valid evidence test fixture");
        fs::write(dir.path().join("inside.txt"), "inside").expect("valid evidence test fixture");
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            dir.path().join("link.txt"),
        )
        .expect("valid evidence test fixture");
        let sha = digest(b"inside");

        let traversal = request("p", "../secret.txt", &sha, 0, 1);
        let absolute = request("p", "/etc/passwd", &sha, 0, 1);
        let symlink = request("p", "link.txt", &sha, 0, 1);
        let pack = assemble(dir.path(), &[traversal, absolute, symlink], budget())
            .expect("valid evidence test fixture");
        assert_eq!(pack.status, EvidenceStatus::Failed);
        let codes: Vec<_> = pack.gaps.iter().map(|gap| gap.code).collect();
        assert!(codes.contains(&EvidenceGapCode::Traversal));
        assert!(codes.contains(&EvidenceGapCode::AbsolutePath));
        assert!(codes.contains(&EvidenceGapCode::Symlink));
    }

    #[cfg(unix)]
    #[test]
    fn safe_open_rejects_parent_symlink_replacement_after_path_resolution() {
        let root = tempdir().expect("valid evidence test fixture");
        let outside = tempdir().expect("valid evidence test fixture");
        fs::create_dir(root.path().join("nested")).expect("create nested source directory");
        fs::write(root.path().join("nested/source.cs"), "inside").expect("write inside source");
        fs::write(outside.path().join("source.cs"), "secret").expect("write outside source");
        let canonical_root = root.path().canonicalize().expect("canonical root");
        let resolved = resolve_path(root.path(), &canonical_root, Path::new("nested/source.cs"))
            .expect("resolve checked source");
        fs::rename(
            root.path().join("nested"),
            root.path().join("nested-original"),
        )
        .expect("move original parent");
        std::os::unix::fs::symlink(outside.path(), root.path().join("nested"))
            .expect("replace parent with symlink");

        let (code, bytes) = match CachedSource::read(&canonical_root, &resolved, 1024, None) {
            Err(CachedReadError::Gap(code, bytes)) => (code, bytes),
            Err(CachedReadError::Cancelled(_)) => {
                panic!("un-cancelled test source read was cancelled")
            }
            Ok(_) => panic!("anchored open must reject the replaced parent"),
        };
        assert!(matches!(
            code,
            EvidenceGapCode::Symlink | EvidenceGapCode::OutOfRoot
        ));
        assert_eq!(bytes, 0);
    }

    #[test]
    fn stale_missing_and_renamed_sources_are_gaps() {
        let dir = tempdir().expect("valid evidence test fixture");
        let file = dir.path().join("old.cs");
        fs::write(&file, "old").expect("valid evidence test fixture");
        let old_sha = digest(b"old");
        fs::rename(&file, dir.path().join("renamed.cs")).expect("valid evidence test fixture");
        let req = request("p", "old.cs", &old_sha, 0, 3);
        let pack = assemble(dir.path(), &[req], budget()).expect("valid evidence test fixture");
        assert_eq!(pack.gaps[0].code, EvidenceGapCode::Missing);

        fs::write(dir.path().join("changed.cs"), "new").expect("valid evidence test fixture");
        let req = request("p", "changed.cs", &digest(b"old"), 0, 3);
        let pack = assemble(dir.path(), &[req], budget()).expect("valid evidence test fixture");
        assert_eq!(pack.gaps[0].code, EvidenceGapCode::StaleHash);
    }

    #[test]
    fn same_relative_name_in_two_projects_stays_separate() {
        let first = tempdir().expect("valid evidence test fixture");
        let second = tempdir().expect("valid evidence test fixture");
        fs::write(first.path().join("Same.cs"), "first").expect("valid evidence test fixture");
        fs::write(second.path().join("Same.cs"), "second").expect("valid evidence test fixture");
        let a = request("project-a", "Same.cs", &digest(b"first"), 0, 5);
        let b = request("project-b", "Same.cs", &digest(b"second"), 0, 6);
        let pack_a = assemble(first.path(), &[a], budget()).expect("valid evidence test fixture");
        let pack_b = assemble(second.path(), &[b], budget()).expect("valid evidence test fixture");
        assert_eq!(pack_a.items[0].project, "project-a");
        assert_eq!(pack_a.items[0].content, "first");
        assert_eq!(pack_b.items[0].project, "project-b");
        assert_eq!(pack_b.items[0].content, "second");
    }

    #[test]
    fn budget_is_fail_closed_and_duplicates_are_deduplicated() {
        let dir = tempdir().expect("valid evidence test fixture");
        let text = "0123456789";
        fs::write(dir.path().join("budget.cs"), text).expect("valid evidence test fixture");
        let sha = digest(text.as_bytes());
        let tight = EvidenceBudget {
            max_bytes: 4,
            max_items: 4,
        };
        let pack = assemble(dir.path(), &[request("p", "budget.cs", &sha, 0, 10)], tight)
            .expect("valid evidence test fixture");
        assert!(pack.items.is_empty());
        assert_eq!(pack.gaps[0].code, EvidenceGapCode::SnippetBudgetExceeded);

        let req = request("p", "budget.cs", &sha, 0, 4);
        let pack = assemble(
            dir.path(),
            &[req.clone(), req],
            EvidenceBudget {
                max_bytes: 4,
                max_items: 1,
            },
        )
        .expect("valid evidence test fixture");
        assert_eq!(pack.items.len(), 1);
        assert_eq!(pack.deduplicated, 1);
    }

    #[test]
    fn empty_query_is_empty_but_invalid_budget_is_an_error() {
        let dir = tempdir().expect("valid evidence test fixture");
        let empty = assemble(dir.path(), &[], budget()).expect("valid evidence test fixture");
        assert_eq!(empty.status, EvidenceStatus::Empty);
        assert!(empty.items.is_empty() && empty.gaps.is_empty());

        let error = assemble(
            dir.path(),
            &[],
            EvidenceBudget {
                max_bytes: 1,
                max_items: 0,
            },
        )
        .expect_err("invalid evidence budget is rejected");
        assert_eq!(error, EvidenceError::InvalidBudget);
    }

    #[test]
    fn revalidation_detects_changed_source_and_content() {
        let dir = tempdir().expect("valid evidence test fixture");
        let path = dir.path().join("live.cs");
        fs::write(&path, "before").expect("valid evidence test fixture");
        let sha = digest(b"before");
        let pack = assemble(dir.path(), &[request("p", "live.cs", &sha, 0, 6)], budget())
            .expect("valid evidence test fixture");
        assert!(
            revalidate(dir.path(), &pack)
                .expect("unchanged evidence is valid")
                .is_empty()
        );

        fs::write(&path, "after").expect("valid evidence test fixture");
        let gaps = revalidate(dir.path(), &pack).expect("valid evidence test fixture");
        assert_eq!(gaps[0].code, EvidenceGapCode::StaleHash);
    }

    #[test]
    fn revalidation_rejects_forged_line_and_column_coordinates() {
        let dir = tempdir().expect("valid evidence test fixture");
        let text = "first\r\nsecond\n";
        fs::write(dir.path().join("coords.cs"), text).expect("valid evidence test fixture");
        let pack = assemble(
            dir.path(),
            &[request("p", "coords.cs", &digest(text.as_bytes()), 7, 10)],
            budget(),
        )
        .expect("valid evidence test fixture");
        assert!(
            revalidate(dir.path(), &pack)
                .expect("original citation coordinates are valid")
                .is_empty()
        );

        for field in ["start_line", "end_line", "start_column", "end_column"] {
            let mut forged = pack.clone();
            match (&mut forged.items[0].range, field) {
                (ContentRange::Text { start_line, .. }, "start_line") => *start_line += 1,
                (ContentRange::Text { end_line, .. }, "end_line") => *end_line += 1,
                (
                    ContentRange::Text {
                        start_byte_column, ..
                    },
                    "start_column",
                ) => *start_byte_column += 1,
                (
                    ContentRange::Text {
                        end_byte_column, ..
                    },
                    "end_column",
                ) => *end_byte_column += 1,
                _ => unreachable!("test uses text ranges and known coordinate fields"),
            }
            let gaps = revalidate(dir.path(), &forged).expect("valid evidence test fixture");
            assert_eq!(gaps.len(), 1, "forged {field} must yield one gap");
            assert_eq!(
                gaps[0].code,
                EvidenceGapCode::StaleCoordinates,
                "forged {field} must be stale"
            );
        }
    }

    #[test]
    fn revalidation_rejects_empty_or_whitespace_project() {
        let dir = tempdir().expect("valid evidence test fixture");
        fs::write(dir.path().join("project.cs"), "source").expect("valid evidence test fixture");
        let mut pack = assemble(
            dir.path(),
            &[request("p", "project.cs", &digest(b"source"), 0, 6)],
            budget(),
        )
        .expect("valid evidence test fixture");
        pack.items[0].project = " \t ".into();
        let gaps = revalidate(dir.path(), &pack).expect("valid evidence test fixture");
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].code, EvidenceGapCode::InvalidProject);
    }

    #[test]
    fn output_item_budget_stops_before_reading_later_sources() {
        let dir = tempdir().expect("valid evidence test fixture");
        fs::write(dir.path().join("first.cs"), "source").expect("valid evidence test fixture");
        let requests = [
            request("p", "first.cs", &digest(b"source"), 0, 6),
            request("p", "missing.cs", "not-read", 0, 1),
        ];
        let pack = assemble(
            dir.path(),
            &requests,
            EvidenceBudget {
                max_bytes: 32,
                max_items: 1,
            },
        )
        .expect("valid evidence test fixture");

        assert_eq!(pack.items.len(), 1);
        assert_eq!(pack.gaps.len(), 1);
        assert_eq!(pack.gaps[0].code, EvidenceGapCode::ItemBudgetExceeded);
        assert!(pack.gaps[0].detail.contains("before source acquisition"));
    }

    #[test]
    fn request_count_limit_reports_the_unprocessed_tail() {
        let dir = tempdir().expect("valid evidence test fixture");
        let requests = (0..=MAX_EVIDENCE_REQUESTS)
            .map(|_| request("", "unused.cs", "", 0, 0))
            .collect::<Vec<_>>();

        let pack = assemble(dir.path(), &requests, budget()).expect("bounded request list");

        assert_eq!(pack.gaps.len(), MAX_EVIDENCE_REQUESTS + 1);
        assert_eq!(
            pack.gaps.last().expect("request budget gap").code,
            EvidenceGapCode::RequestBudgetExceeded
        );
    }

    #[test]
    fn unique_source_count_limit_is_reported() {
        let dir = tempdir().expect("valid evidence test fixture");
        let sha = digest(b"x");
        let requests = (0..=MAX_EVIDENCE_SOURCE_FILES)
            .map(|index| {
                let name = format!("source-{index}.cs");
                fs::write(dir.path().join(&name), "x").expect("valid evidence test fixture");
                request("p", &name, &sha, 0, 1)
            })
            .collect::<Vec<_>>();

        let pack = assemble(
            dir.path(),
            &requests,
            EvidenceBudget {
                max_bytes: 1024,
                max_items: MAX_EVIDENCE_SOURCE_FILES + 1,
            },
        )
        .expect("bounded source list");

        assert_eq!(pack.items.len(), MAX_EVIDENCE_SOURCE_FILES);
        assert_eq!(pack.gaps.len(), 1);
        assert_eq!(pack.gaps[0].code, EvidenceGapCode::SourceBudgetExceeded);
    }

    #[test]
    fn request_local_reader_reuses_source_observations_and_reports_cost() {
        let dir = tempdir().expect("valid evidence test fixture");
        let text = "first second";
        fs::write(dir.path().join("shared.cs"), text).expect("valid evidence test fixture");
        let sha = digest(text.as_bytes());
        let mut reader = EvidenceReader::new(dir.path()).expect("valid reader root");

        let first = reader
            .read(&request("p", "shared.cs", &sha, 0, 5))
            .expect("first verified span");
        let second = reader
            .read(&request("p", "shared.cs", &sha, 6, 12))
            .expect("second verified span");

        assert_eq!(first.content, "first");
        assert_eq!(second.content, "second");
        assert_eq!(
            reader.usage(),
            EvidenceUsage {
                requests: 2,
                unique_sources: 1,
                source_bytes_read: text.len(),
                cached_source_reuses: 1,
            }
        );
    }

    #[test]
    fn request_local_reader_invalidation_rereads_and_keeps_cumulative_cost() {
        let dir = tempdir().expect("valid evidence test fixture");
        let path = dir.path().join("mutable.cs");
        fs::write(&path, "before").expect("valid evidence test fixture");
        let mut reader = EvidenceReader::new(dir.path()).expect("valid reader root");
        let before = request("p", "mutable.cs", &digest(b"before"), 0, 6);
        reader.read(&before).expect("initial checked source");

        fs::write(&path, "after!").expect("replace source contents");
        reader
            .invalidate(Path::new("mutable.cs"))
            .expect("invalidate source");
        let stale = reader
            .read(&before)
            .expect_err("old revision must not reuse the old observation");
        assert_eq!(stale.code, EvidenceGapCode::StaleHash);
        let current = reader
            .read(&request("p", "mutable.cs", &digest(b"after!"), 0, 6))
            .expect("new revision is observed");
        assert_eq!(current.content, "after!");
        assert_eq!(reader.usage().unique_sources, 1);
        assert_eq!(
            reader.usage().source_bytes_read,
            b"before".len() + b"after!".len()
        );
        assert_eq!(reader.usage().cached_source_reuses, 1);
    }

    #[test]
    fn request_local_reader_applies_request_limit_across_batches() {
        let dir = tempdir().expect("valid evidence test fixture");
        fs::write(dir.path().join("single.cs"), "x").expect("valid evidence test fixture");
        let request = request("p", "single.cs", &digest(b"x"), 0, 1);
        let mut reader = EvidenceReader::new(dir.path()).expect("valid reader root");

        for _ in 0..MAX_EVIDENCE_REQUESTS {
            reader
                .read(&request)
                .expect("request remains within allowance");
        }
        assert_eq!(
            reader
                .read(&request)
                .expect_err("later batches share the same request allowance")
                .code,
            EvidenceGapCode::RequestBudgetExceeded
        );
        assert_eq!(reader.usage().requests, MAX_EVIDENCE_REQUESTS + 1);
        assert_eq!(reader.usage().source_bytes_read, 1);
    }

    #[test]
    fn source_reader_stops_at_its_byte_limit() {
        let dir = tempdir().expect("valid evidence test fixture");
        let path = dir.path().join("large.cs");
        fs::write(&path, "123456").expect("valid evidence test fixture");

        let error = match CachedSource::read(dir.path(), &path, 3, None) {
            Err(CachedReadError::Gap(code, bytes)) => (code, bytes),
            Err(CachedReadError::Cancelled(_)) => {
                panic!("un-cancelled test source read was cancelled")
            }
            Ok(_) => panic!("source exceeds byte cap"),
        };

        assert_eq!(error.0, EvidenceGapCode::SourceBudgetExceeded);
        assert_eq!(error.1, 4, "reader checks one byte beyond the cap");
    }

    #[test]
    fn cancellable_source_read_stops_between_chunks() {
        struct CancelAfterRead {
            inner: std::io::Cursor<Vec<u8>>,
            signal: tokio_util::sync::CancellationToken,
        }

        impl Read for CancelAfterRead {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                let read = self.inner.read(buffer)?;
                if read > 0 {
                    self.signal.cancel();
                }
                Ok(read)
            }
        }

        let signal = tokio_util::sync::CancellationToken::new();
        let mut reader = CancelAfterRead {
            inner: std::io::Cursor::new(vec![b'x'; 2 * 64 * 1024]),
            signal: signal.clone(),
        };
        let error = read_source_bytes(&mut reader, 2 * 64 * 1024, Some(&signal))
            .expect_err("second chunk should observe cancellation");
        assert!(matches!(
            error,
            CachedReadError::Cancelled(bytes) if bytes == 64 * 1024
        ));
    }
}
