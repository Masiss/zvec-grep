//! Lexical search execution (extracted from lexical mod).

use super::*;

pub(super) fn search_paths_parallel(
    root: &Path,
    request: &LexicalSearchRequest,
    matcher: &RegexMatcher,
    walker: &WalkBuilder,
    count_truncated: &AtomicBool,
) -> Result<Vec<LexicalMatch>, EngineError> {
    let lexical_matches = Mutex::new(Vec::new());
    let first_error = Mutex::new(None);
    let stopped = AtomicBool::new(false);
    walker.build_parallel().run(|| {
        let lexical_matches = &lexical_matches;
        let first_error = &first_error;
        let stopped = &stopped;
        let mut searcher = build_searcher(request);
        Box::new(move |result| {
            if stopped.load(Ordering::Acquire)
                || request
                    .signal
                    .as_ref()
                    .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
            {
                return WalkState::Quit;
            }
            let entry = match result {
                Ok(entry) => entry,
                Err(error) => {
                    return stop_parallel_search(
                        first_error,
                        stopped,
                        EngineError::storage_failure(format!(
                            "failed to traverse workspace: {error}"
                        )),
                    );
                }
            };
            if !entry
                .file_type()
                .is_some_and(|file_type| file_type.is_file())
            {
                return WalkState::Continue;
            }
            let path = entry.into_path();
            if !matches_modified_time(&path, request) {
                return WalkState::Continue;
            }

            let mut file_matches = Vec::new();
            if let Err(error) = search_file(
                root,
                &path,
                matcher,
                &mut searcher,
                request,
                &mut file_matches,
                count_truncated,
            ) {
                return stop_parallel_search(first_error, stopped, error);
            }
            if file_matches.is_empty() {
                return WalkState::Continue;
            }
            let Ok(mut all_matches) = lexical_matches.lock() else {
                return stop_parallel_search(
                    first_error,
                    stopped,
                    EngineError::internal("embedded grep result collector was poisoned"),
                );
            };
            all_matches.extend(file_matches);
            WalkState::Continue
        })
    });

    let first_error = first_error
        .into_inner()
        .map_err(|_| EngineError::internal("embedded grep error collector was poisoned"))?;
    if let Some(error) = first_error {
        return Err(error);
    }
    lexical_matches
        .into_inner()
        .map_err(|_| EngineError::internal("embedded grep result collector was poisoned"))
}

pub(super) fn build_searcher(request: &LexicalSearchRequest) -> grep::searcher::Searcher {
    let options = &request.options.matching;
    SearcherBuilder::new()
        .multi_line(options.multiline)
        .invert_match(options.invert_match)
        .stop_on_nonmatch(options.stop_on_nonmatch)
        .line_terminator(if options.crlf {
            grep::matcher::LineTerminator::crlf()
        } else {
            grep::matcher::LineTerminator::byte(b'\n')
        })
        .binary_detection(if options.text {
            BinaryDetection::none()
        } else {
            BinaryDetection::quit(b'\0')
        })
        .bom_sniffing(false)
        .line_number(true)
        .build()
}

pub(super) fn stop_parallel_search(
    first_error: &Mutex<Option<EngineError>>,
    stopped: &AtomicBool,
    error: EngineError,
) -> WalkState {
    if let Ok(mut first_error) = first_error.lock()
        && first_error.is_none()
    {
        *first_error = Some(error);
    }
    stopped.store(true, Ordering::Release);
    WalkState::Quit
}

pub(super) fn load_patterns(
    root: &Path,
    request: &LexicalSearchRequest,
) -> Result<Vec<String>, EngineError> {
    let mut patterns = request.patterns.clone();
    for pattern_file in &request.pattern_files {
        let path = resolve_path(root, pattern_file);
        let file_patterns = grep::cli::patterns_from_path(&path).map_err(|error| {
            EngineError::storage_failure(format!(
                "pattern file {} could not be read: {error}",
                pattern_file.display()
            ))
        })?;
        patterns.extend(file_patterns);
    }
    let mut seen = HashSet::new();
    patterns.retain(|pattern| seen.insert(pattern.clone()));
    Ok(patterns)
}

pub(super) fn build_matcher(
    patterns: &[String],
    request: &LexicalSearchRequest,
) -> Result<RegexMatcher, EngineError> {
    let mut builder = RegexMatcherBuilder::new();
    builder
        .multi_line(true)
        .line_terminator((!request.options.matching.multiline).then_some(b'\n'))
        .case_insensitive(request.options.matching.ignore_case)
        .fixed_strings(request.options.matching.fixed_strings)
        .word(request.options.matching.word_regexp)
        .case_smart(request.options.matching.smart_case)
        .whole_line(request.options.matching.line_regexp)
        .crlf(request.options.matching.crlf)
        .unicode(!request.options.matching.no_unicode)
        .dot_matches_new_line(
            request.options.matching.multiline && request.options.matching.multiline_dotall,
        );
    if let Some(bytes) = request.options.matching.regex_size_limit {
        builder.size_limit(bytes);
    }
    if let Some(bytes) = request.options.matching.dfa_size_limit {
        builder.dfa_size_limit(bytes);
    }
    builder.build_many(patterns).map_err(|error| {
        EngineError::invalid_argument(format!("invalid lexical search pattern: {error}"))
    })
}

pub(super) fn build_walker(
    root: &Path,
    request: &LexicalSearchRequest,
    checked_paths: &CheckedPaths,
    worker_threads: usize,
) -> Result<WalkBuilder, EngineError> {
    let paths = if request.paths.is_empty() {
        vec![root.to_path_buf()]
    } else {
        checked_paths
            .existing
            .iter()
            .map(|path| resolve_match_path(root, path))
            .collect()
    };
    let mut walker = WalkBuilder::from_iter(paths);
    walker
        .current_dir(root)
        .hidden(!request.options.hidden)
        .follow_links(request.options.follow)
        .threads(worker_threads)
        .max_depth(request.options.max_depth)
        .max_filesize(request.options.max_file_size_bytes)
        .same_file_system(request.options.matching.one_file_system);

    let filter_root = root.to_path_buf();
    walker.filter_entry(move |entry| {
        let path = entry
            .path()
            .strip_prefix(&filter_root)
            .unwrap_or_else(|_| entry.path());
        !is_hard_ignored_path(path)
    });

    let options = &request.options.matching;
    if request.options.no_ignore {
        walker
            .parents(false)
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false);
    } else {
        walker
            .parents(!options.no_ignore_parent)
            .ignore(!options.no_ignore_dot)
            .git_ignore(!options.no_ignore_vcs)
            .git_global(!options.no_ignore_global && !options.no_ignore_vcs)
            .git_exclude(!options.no_ignore_vcs);
        if !options.no_ignore_dot {
            walker.add_custom_ignore_filename(".rgignore");
        }
    }

    for ignore_file in request
        .options
        .ignore_files
        .iter()
        .filter(|_| !options.no_ignore_files)
    {
        let path = resolve_path(root, ignore_file);
        if let Some(error) = walker.add_ignore(&path) {
            return Err(EngineError::storage_failure(format!(
                "ignore file {} could not be loaded: {error}",
                ignore_file.display()
            )));
        }
    }

    if !request.options.globs.is_empty()
        || !request.options.insensitive_globs.is_empty()
        || !options.glob_rules.is_empty()
    {
        let mut overrides = OverrideBuilder::new(root);
        let rules = request
            .options
            .globs
            .iter()
            .map(|glob| (glob, false))
            .chain(
                request
                    .options
                    .insensitive_globs
                    .iter()
                    .map(|glob| (glob, true)),
            )
            .chain(
                options
                    .glob_rules
                    .iter()
                    .map(|rule| (&rule.pattern, rule.case_insensitive)),
            );
        for (glob, insensitive) in rules {
            overrides
                .case_insensitive(insensitive || options.glob_case_insensitive)
                .map_err(|error| {
                    EngineError::invalid_argument(format!("invalid glob case setting: {error}"))
                })?;
            overrides.add(glob).map_err(|error| {
                EngineError::invalid_argument(format!("invalid glob {glob:?}: {error}"))
            })?;
        }
        walker.overrides(overrides.build().map_err(|error| {
            EngineError::invalid_argument(format!("invalid glob override: {error}"))
        })?);
    }

    if !request.options.file_types.is_empty() || !request.options.excluded_file_types.is_empty() {
        walker.types(build_file_types(request)?);
    }
    Ok(walker)
}

pub(super) fn build_file_types(
    request: &LexicalSearchRequest,
) -> Result<ignore::types::Types, EngineError> {
    let mut builder = TypesBuilder::new();
    builder.add_defaults();
    for name in &request.options.file_types {
        builder.select(name);
    }
    for name in &request.options.excluded_file_types {
        builder.negate(name);
    }
    builder.build().map_err(|error| {
        EngineError::invalid_argument(format!("invalid ripgrep file type selection: {error}"))
    })
}

pub(super) struct CancellableReader<'a, R> {
    pub(super) reader: R,
    pub(super) signal: Option<&'a tokio_util::sync::CancellationToken>,
}

impl<R: io::Read> io::Read for CancellableReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self
            .signal
            .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
        {
            return Err(io::Error::other("lexical search was cancelled"));
        }
        self.reader.read(buffer)
    }
}

pub(super) fn search_file(
    root: &Path,
    path: &Path,
    matcher: &RegexMatcher,
    searcher: &mut grep::searcher::Searcher,
    request: &LexicalSearchRequest,
    results: &mut Vec<LexicalMatch>,
    count_truncated: &AtomicBool,
) -> Result<(), EngineError> {
    if request.options.max_file_size_bytes == Some(0) {
        return Ok(());
    }
    let absolute_path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let relative_path = absolute_path
        .strip_prefix(root)
        .map_or_else(|_| absolute_path.clone(), Path::to_path_buf);
    let mut collected = LexicalMatchBuilder::default();
    let search_result = (|| {
        let mut reader = io::BufReader::new(CancellableReader {
            reader: std::fs::File::open(&absolute_path)?,
            signal: request.signal.as_ref(),
        });
        let header = reader.fill_buf()?;
        let encoded_unicode = header.starts_with(b"\xff\xfe")
            || header.starts_with(b"\xfe\xff")
            || header.starts_with(b"\x00\x00\xfe\xff");
        let mut decoded = None;
        if encoded_unicode {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes)?;
            let Some(text) = decode_text(&bytes, true) else {
                return Ok(());
            };
            decoded = Some(text.into_owned());
        } else if header.starts_with(b"\xef\xbb\xbf") {
            reader.consume(3);
        }
        let sink = MatchSink {
            matcher,
            signal: request.signal.as_ref(),
            results: &mut collected,
            options: &request.options.matching,
            count: 0,
            count_truncated,
        };
        match decoded {
            Some(text) => searcher.search_slice(matcher, text.as_bytes(), sink),
            None => searcher.search_reader(matcher, reader, sink),
        }
    })();
    check_cancelled(request)?;
    if let Err(error) = search_result {
        return Err(EngineError::from_io(
            format!("failed to search {}", absolute_path.display()),
            &error,
        ));
    }
    collected.append_to(absolute_path, relative_path, results);
    Ok(())
}
