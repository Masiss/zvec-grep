//! File scanning and matching backed by ripgrep's embedded `grep` crates.

pub(crate) mod files;
mod matches;
mod sink;
use sink::*;
pub(crate) mod types;

use std::{
    collections::{HashMap, HashSet},
    io::{self, BufRead, Read},
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::UNIX_EPOCH,
};

use crate::{
    EngineError,
    domain::{Range, TextRange},
    utils::{decode_text, line_byte_offsets},
};
use grep::{
    matcher::Matcher,
    regex::{RegexMatcher, RegexMatcherBuilder},
    searcher::{BinaryDetection, SearcherBuilder, Sink, SinkMatch},
};
use ignore::{WalkBuilder, WalkState, overrides::OverrideBuilder, types::TypesBuilder};
use tokio::sync::Semaphore;
use tracing::debug;

use self::matches::LexicalMatchBuilder;
use self::types::{
    LexicalCoverage, LexicalDiagnostics, LexicalMatch, LexicalSearchReply, LexicalSearchRequest,
};

const EMBEDDED_BACKEND: &str = "grep";
const EMBEDDED_COMMAND: &str = "[embedded-grep]";
const HARD_IGNORED_DIRECTORIES: [&str; 2] = [".git", ".zvec-grep"];
const DEFAULT_MAX_SEARCH_THREADS: usize = 12;

#[derive(Clone, Debug)]
pub(crate) struct LexicalSearchService {
    search_slots: Arc<Semaphore>,
    worker_threads: usize,
}

impl LexicalSearchService {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            search_slots: Arc::new(Semaphore::new(1)),
            worker_threads: default_worker_threads(),
        }
    }

    #[must_use]
    pub(crate) fn with_max_searches(mut self, maximum: usize) -> Self {
        self.search_slots = Arc::new(Semaphore::new(maximum.max(1)));
        self
    }

    #[must_use]
    #[cfg(test)]
    fn with_worker_threads(mut self, worker_threads: usize) -> Self {
        self.worker_threads = worker_threads.max(1);
        self
    }
}

impl Default for LexicalSearchService {
    fn default() -> Self {
        Self::new()
    }
}

impl LexicalSearchService {
    pub(crate) async fn search(
        &self,
        root: &Path,
        request: &LexicalSearchRequest,
    ) -> Result<LexicalSearchReply, EngineError> {
        if request.patterns.is_empty() && request.pattern_files.is_empty() {
            return Err(EngineError::invalid_argument(
                "lexical search requires a pattern or pattern file",
            ));
        }

        let signal = request.signal.as_ref().map_or_else(
            tokio_util::sync::CancellationToken::new,
            tokio_util::sync::CancellationToken::child_token,
        );
        let _cancel_on_drop = signal.clone().drop_guard();
        if signal.is_cancelled() {
            return Err(EngineError::cancelled("lexical search was cancelled"));
        }
        let search_slot = tokio::select! {
            biased;
            () = signal.cancelled() => return Err(EngineError::cancelled("lexical search was cancelled")),
            permit = Arc::clone(&self.search_slots).acquire_owned() => permit.map_err(|_| EngineError::internal("lexical search concurrency limiter closed unexpectedly"))?,
        };
        let checked_paths = check_paths(root, &request.paths);
        if (request.paths_selected || !request.paths.is_empty())
            && checked_paths.existing.is_empty()
        {
            return Ok(empty_reply(root, request, &checked_paths));
        }

        let worker_threads = worker_threads_for_search(root, request, self.worker_threads);
        let root = root.to_path_buf();
        let mut request = request.clone();
        request.signal = Some(signal);
        run_blocking(move || {
            // A cancelled caller must not release admission while its worker is still running.
            let _search_slot = search_slot;
            search_sync(&root, &request, &checked_paths, worker_threads)
        })
        .await
    }
}

fn default_worker_threads() -> usize {
    // Match ripgrep's automatic search-thread heuristic.
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(DEFAULT_MAX_SEARCH_THREADS)
}

fn worker_threads_for_search(
    root: &Path,
    request: &LexicalSearchRequest,
    configured: usize,
) -> usize {
    if is_single_file_search(root, &request.paths) {
        1
    } else {
        request
            .options
            .matching
            .threads
            .filter(|threads| *threads > 0)
            .unwrap_or(configured)
            .max(1)
    }
}

fn is_single_file_search(root: &Path, paths: &[PathBuf]) -> bool {
    match paths {
        [] => !root.is_dir(),
        [path] => !resolve_path(root, path).is_dir(),
        _ => false,
    }
}

#[derive(Clone, Debug)]
struct CheckedPaths {
    existing: Vec<PathBuf>,
    missing: Vec<PathBuf>,
}

async fn run_blocking<T, F>(function: F) -> Result<T, EngineError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, EngineError> + Send + 'static,
{
    tokio::task::spawn_blocking(function)
        .await
        .map_err(|error| EngineError::internal(format!("embedded grep worker failed: {error}")))?
}

fn check_cancelled(request: &LexicalSearchRequest) -> Result<(), EngineError> {
    if request
        .signal
        .as_ref()
        .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
    {
        Err(EngineError::cancelled("lexical search was cancelled"))
    } else {
        Ok(())
    }
}

fn search_sync(
    root: &Path,
    request: &LexicalSearchRequest,
    checked_paths: &CheckedPaths,
    worker_threads: usize,
) -> Result<LexicalSearchReply, EngineError> {
    check_cancelled(request)?;
    let patterns = load_patterns(root, request)?;
    if patterns.is_empty() {
        return Ok(empty_reply(root, request, checked_paths));
    }
    let matcher = build_matcher(&patterns, request)?;
    let walker = build_walker(root, request, checked_paths, worker_threads)?;
    debug!(
        patterns = patterns.len(),
        paths = checked_paths.existing.len(),
        worker_threads,
        "running embedded grep"
    );
    let count_truncated = AtomicBool::new(false);
    let mut lexical_matches = if worker_threads == 1 {
        search_paths_serial(root, request, &matcher, &walker, &count_truncated)?
    } else {
        search_paths_parallel(root, request, &matcher, &walker, &count_truncated)?
    };

    check_cancelled(request)?;
    expand_context(&mut lexical_matches, request);
    debug_assert!(lexical_matches.iter().all(|item| {
        Range::Text(item.range)
            .contains(&Range::Text(item.excerpt_range.unwrap_or(item.range)))
            .expect("text ranges have the same kind")
    }));
    lexical_matches.sort_by(|left, right| {
        left.relative_path().cmp(right.relative_path()).then(
            left.range
                .start_byte_offset()
                .cmp(&right.range.start_byte_offset()),
        )
    });

    let truncated = count_truncated.load(Ordering::Relaxed)
        || (request.options.matching.stop_on_nonmatch && !lexical_matches.is_empty())
        || request
            .limit
            .is_some_and(|limit| lexical_matches.len() > limit);
    if let Some(limit) = request.limit {
        lexical_matches.truncate(limit);
    }
    for (index, item) in lexical_matches.iter_mut().enumerate() {
        item.rank = index + 1;
    }

    Ok(LexicalSearchReply {
        root: root.to_path_buf(),
        coverage: if truncated {
            LexicalCoverage::Truncated
        } else {
            LexicalCoverage::Exhaustive
        },
        matches: lexical_matches,
        diagnostics: diagnostics(request, checked_paths, truncated),
    })
}

fn search_paths_serial(
    root: &Path,
    request: &LexicalSearchRequest,
    matcher: &RegexMatcher,
    walker: &WalkBuilder,
    count_truncated: &AtomicBool,
) -> Result<Vec<LexicalMatch>, EngineError> {
    let mut lexical_matches = Vec::new();
    let mut searcher = build_searcher(request);
    for result in walker.build() {
        check_cancelled(request)?;
        let entry = result.map_err(|error| {
            EngineError::storage_failure(format!("failed to traverse workspace: {error}"))
        })?;
        if !entry
            .file_type()
            .is_some_and(|file_type| file_type.is_file())
        {
            continue;
        }
        let path = entry.into_path();
        if !matches_modified_time(&path, request) {
            continue;
        }
        search_file(
            root,
            &path,
            matcher,
            &mut searcher,
            request,
            &mut lexical_matches,
            count_truncated,
        )?;
    }
    Ok(lexical_matches)
}

mod search;
use search::*;

#[cfg(test)]
mod tests;


#[cfg(test)]
mod cancellation_tests {
    use super::*;

    #[test]
    fn cancelled_reader_stops_before_reading_more_source() {
        let signal = tokio_util::sync::CancellationToken::new();
        let mut reader = CancellableReader {
            reader: io::Cursor::new(b"source"),
            signal: Some(&signal),
        };
        let mut buffer = [0; 2];
        assert_eq!(reader.read(&mut buffer).expect("initial read"), 2);
        signal.cancel();
        assert!(reader.read(&mut buffer).is_err());
        assert_eq!(reader.reader.position(), 2);
    }

    #[tokio::test]
    async fn cancelled_search_does_not_wait_for_admission() {
        let service = LexicalSearchService::new().with_max_searches(1);
        let _slot = service.search_slots.acquire().await.expect("occupied slot");
        let signal = tokio_util::sync::CancellationToken::new();
        let request = LexicalSearchRequest {
            patterns: vec!["needle".into()],
            signal: Some(signal.clone()),
            ..LexicalSearchRequest::default()
        };
        let search = service.search(Path::new("."), &request);
        let cancel = async {
            tokio::task::yield_now().await;
            signal.cancel();
        };
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(search, cancel)
        })
        .await
        .expect("cancel releases waiter");
        assert_eq!(
            result.expect_err("cancelled").code(),
            EngineError::CANCELLED
        );
    }
}
