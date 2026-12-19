//! Lexical match sink and path helpers (extracted from lexical mod).
use super::*;

pub(super) struct MatchSink<'a> {
    pub(super) signal: Option<&'a tokio_util::sync::CancellationToken>,
    pub(super) matcher: &'a RegexMatcher,
    pub(super) results: &'a mut LexicalMatchBuilder,
    pub(super) options: &'a crate::api::context::options::RgOptions,
    pub(super) count: usize,
    pub(super) count_truncated: &'a AtomicBool,
}

impl Sink for MatchSink<'_> {
    type Error = io::Error;

    fn matched(
        &mut self,
        searcher: &grep::searcher::Searcher,
        matched: &SinkMatch<'_>,
    ) -> Result<bool, Self::Error> {
        if self
            .signal
            .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
        {
            return Ok(false);
        }
        let bytes = matched.bytes();
        let line_number = matched
            .line_number()
            .and_then(|line| usize::try_from(line).ok())
            .ok_or_else(|| io::Error::other("search match has no representable line number"))?;
        let line_offset =
            usize::try_from(matched.absolute_byte_offset()).map_err(io::Error::other)?;
        if self.options.invert_match {
            let mut offset = 0;
            for (line, bytes) in bytes.split_inclusive(|byte| *byte == b'\n').enumerate() {
                let selection = grep::matcher::Match::new(0, trim_line_terminator(bytes).len());
                let text = std::str::from_utf8(bytes).ok();
                let line_starts = text.map(line_byte_offsets).unwrap_or_default();
                if !self.record(
                    text.map(|text| (text, line_starts.as_slice())),
                    line_number + line,
                    line_offset + offset,
                    selection,
                )? {
                    return Ok(false);
                }
                offset += bytes.len();
            }
            return Ok(true);
        }
        let mut selections: Vec<grep::matcher::Match> = Vec::new();
        let multiline = searcher.multi_line_with_matcher(self.matcher);
        self.matcher
            .find_iter(bytes, |found| {
                // Multiline matching may report several matches on the same line.
                // Keep one source span per overlapping group of matching lines,
                // so max-count has the same line-based meaning as ripgrep.
                if let Some(previous) = selections.last_mut() {
                    let previous_end = previous.end().saturating_sub(usize::from(
                        previous.end() > previous.start() && bytes[previous.end() - 1] == b'\n',
                    ));
                    if found.start() <= previous_end
                        || !bytes[previous_end..found.start()].contains(&b'\n')
                    {
                        *previous = grep::matcher::Match::new(previous.start(), found.end());
                        return true;
                    }
                }
                selections.push(found);
                multiline
                    && self.options.max_count.is_none_or(|maximum| {
                        selections.len() <= maximum.saturating_sub(self.count)
                    })
            })
            .map_err(io::Error::other)?;
        let text = std::str::from_utf8(bytes).ok();
        let line_starts = text.map(line_byte_offsets).unwrap_or_default();
        for selection in selections {
            if !self.record(
                text.map(|text| (text, line_starts.as_slice())),
                line_number,
                line_offset,
                selection,
            )? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl MatchSink<'_> {
    fn record(
        &mut self,
        text: Option<(&str, &[usize])>,
        line_number: usize,
        line_offset: usize,
        first: grep::matcher::Match,
    ) -> io::Result<bool> {
        if self
            .options
            .max_count
            .is_some_and(|maximum| self.count >= maximum)
        {
            self.count_truncated.store(true, Ordering::Relaxed);
            return Ok(false);
        }
        let Some((text, line_starts)) = text else {
            return Ok(true);
        };
        let Ok(local) =
            crate::domain::text_range_from_offsets(text, line_starts, first.start(), first.end())
        else {
            return Ok(true);
        };
        let map_range = |local: TextRange| {
            let end_byte_offset = line_offset
                .checked_add(local.end_byte_offset())
                .ok_or_else(|| io::Error::other("search match byte offset exceeds usize"))?;
            let end_line = line_number
                .checked_add(local.end_line() - 1)
                .ok_or_else(|| io::Error::other("search match line number exceeds usize"))?;
            TextRange::from_coordinates(
                line_offset + local.start_byte_offset(),
                end_byte_offset,
                line_number + (local.start_line() - 1),
                end_line,
                local.start_byte_column(),
                local.end_byte_column(),
            )
            .map_err(io::Error::other)
        };
        let range = map_range(local)?;
        let bytes = text.as_bytes();
        let content_start = line_starts[local.start_line() - 1];
        let content_end = if first.end() > first.start() && bytes[first.end() - 1] == b'\n' {
            first.end()
        } else {
            line_starts
                .get(local.end_line())
                .copied()
                .unwrap_or(bytes.len())
        };
        let content_end =
            content_start + trim_line_terminator(&bytes[content_start..content_end]).len();
        let content_range = map_range(
            crate::domain::text_range_from_offsets(text, line_starts, content_start, content_end)
                .map_err(io::Error::other)?,
        )?;
        let match_ranges = self
            .match_ranges(text, line_starts, content_start, content_end)?
            .into_iter()
            .map(map_range)
            .collect::<io::Result<Vec<_>>>()?;
        self.count += 1;
        self.results.push(
            range,
            content_range,
            match_ranges,
            &text[content_start..content_end],
        );
        Ok(true)
    }

    fn match_ranges(
        &self,
        text: &str,
        line_starts: &[usize],
        start: usize,
        end: usize,
    ) -> io::Result<Vec<TextRange>> {
        if self.options.invert_match {
            return Ok(Vec::new());
        }
        let mut matches = Vec::new();
        // Keep the original haystack so anchors and word boundaries retain their search meaning.
        self.matcher
            .find_iter_at(text.as_bytes(), start, |found| {
                if found.start() >= end {
                    return false;
                }
                if found.start() < found.end()
                    && text.is_char_boundary(found.start())
                    && text.is_char_boundary(found.end())
                {
                    matches.push(found);
                }
                found.end() <= end
            })
            .map_err(io::Error::other)?;
        matches
            .into_iter()
            .map(|found| {
                crate::domain::text_range_from_offsets(
                    text,
                    line_starts,
                    found.start(),
                    found.end(),
                )
                .map_err(io::Error::other)
            })
            .collect()
    }
}

pub(super) fn trim_line_terminator(bytes: &[u8]) -> &[u8] {
    if let Some(stripped) = bytes.strip_suffix(b"\n") {
        stripped.strip_suffix(b"\r").unwrap_or(stripped)
    } else {
        bytes
    }
}

pub(super) fn check_paths(root: &Path, paths: &[PathBuf]) -> CheckedPaths {
    let (existing, missing) = paths
        .iter()
        .cloned()
        .partition(|path| resolve_path(root, path).exists());
    CheckedPaths { existing, missing }
}

pub(super) fn resolve_path(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

/// Resolves a search path whose descendants are matched against globs and ignore files.
///
/// The `ignore` crate strips the workspace root from candidates as a byte
/// prefix, so `<root>/./src/a.rs` would be matched as `./src/a.rs` and miss
/// `src/**`. Absolute paths are kept as given, as ripgrep keeps them. A
/// trailing `/` or `/.` is kept, so a file named as a directory still fails
/// to walk.
pub(super) fn resolve_match_path(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    // Only the relative input is normalized: the root must keep its exact
    // spelling (for example a `//` prefix) to match the override root.
    let relative: PathBuf = path
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect();
    // `.`, `./` and `./.` name the root itself, which needs no trailing marker.
    if relative.as_os_str().is_empty() {
        return root.to_path_buf();
    }
    let mut resolved = root.join(relative);
    if !path
        .components()
        .any(|component| matches!(component, Component::Normal(_)))
    {
        return resolved;
    }
    let bytes = path.as_os_str().as_encoded_bytes();
    let separator_at = |index: usize| {
        bytes
            .get(index)
            .is_some_and(|&byte| std::path::is_separator(byte.into()))
    };
    let last = bytes.len() - 1;
    let marker = if separator_at(last) {
        std::path::MAIN_SEPARATOR_STR
    } else if bytes[last] == b'.' && last > 0 && separator_at(last - 1) {
        if cfg!(windows) { "\\." } else { "/." }
    } else {
        ""
    };
    resolved.as_mut_os_string().push(marker);
    resolved
}

pub(super) fn is_hard_ignored_path(path: &Path) -> bool {
    path.components().any(|component| {
        let Component::Normal(name) = component else {
            return false;
        };
        HARD_IGNORED_DIRECTORIES
            .iter()
            .any(|directory| name == *directory)
    })
}

pub(super) fn empty_reply(
    root: &Path,
    request: &LexicalSearchRequest,
    checked_paths: &CheckedPaths,
) -> LexicalSearchReply {
    LexicalSearchReply {
        root: root.to_path_buf(),
        coverage: LexicalCoverage::Exhaustive,
        matches: Vec::new(),
        diagnostics: diagnostics(request, checked_paths, false),
    }
}

pub(super) fn diagnostics(
    request: &LexicalSearchRequest,
    checked_paths: &CheckedPaths,
    truncated: bool,
) -> LexicalDiagnostics {
    LexicalDiagnostics {
        backend: EMBEDDED_BACKEND.to_owned(),
        command: PathBuf::from(EMBEDDED_COMMAND),
        args: diagnostic_args(request),
        ignored_directories: HARD_IGNORED_DIRECTORIES
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        missing_paths: checked_paths.missing.clone(),
        searched_paths: checked_paths.existing.clone(),
        limit: request.limit,
        truncated,
    }
}

pub(super) fn matching_diagnostic_args(
    options: &crate::api::context::options::RgOptions,
) -> Vec<String> {
    let mut args = Vec::new();
    for (enabled, name) in [
        (options.smart_case, "--smart-case"),
        (options.line_regexp, "--line-regexp"),
        (options.invert_match, "--invert-match"),
        (options.multiline, "--multiline"),
        (options.multiline_dotall, "--multiline-dotall"),
        (options.crlf, "--crlf"),
        (options.text, "--text"),
        (options.no_unicode, "--no-unicode"),
        (options.stop_on_nonmatch, "--stop-on-nonmatch"),
        (options.no_ignore_dot, "--no-ignore-dot"),
        (options.no_ignore_files, "--no-ignore-files"),
        (options.no_ignore_global, "--no-ignore-global"),
        (options.no_ignore_parent, "--no-ignore-parent"),
        (options.no_ignore_vcs, "--no-ignore-vcs"),
        (options.one_file_system, "--one-file-system"),
        (options.glob_case_insensitive, "--glob-case-insensitive"),
    ] {
        push_diagnostic_switch(&mut args, enabled, name);
    }
    for (value, name) in [
        (options.max_count, "--max-count"),
        (options.threads, "--threads"),
        (options.regex_size_limit, "--regex-size-limit"),
        (options.dfa_size_limit, "--dfa-size-limit"),
    ] {
        push_diagnostic_value(&mut args, name, value.map(|value| value.to_string()));
    }
    args
}

pub(super) fn diagnostic_args(request: &LexicalSearchRequest) -> Vec<String> {
    let options = &request.options.matching;
    let mut args = matching_diagnostic_args(options);
    push_diagnostic_switch(
        &mut args,
        request.options.matching.fixed_strings,
        "--fixed-strings",
    );
    push_diagnostic_switch(
        &mut args,
        request.options.matching.ignore_case,
        "--ignore-case",
    );
    push_diagnostic_switch(
        &mut args,
        request.options.matching.word_regexp,
        "--word-regexp",
    );
    push_diagnostic_switch(&mut args, request.options.hidden, "--hidden");
    push_diagnostic_switch(&mut args, request.options.no_ignore, "--no-ignore");
    push_diagnostic_switch(&mut args, request.options.follow, "--follow");
    push_diagnostic_value(
        &mut args,
        "--max-depth",
        request.options.max_depth.map(|value| value.to_string()),
    );
    push_diagnostic_value(
        &mut args,
        "--max-filesize",
        request
            .options
            .max_file_size_bytes
            .map(|value| value.to_string()),
    );
    for glob in &request.options.globs {
        args.extend(["--glob".to_owned(), glob.clone()]);
    }
    for glob in &request.options.insensitive_globs {
        args.extend(["--iglob".to_owned(), glob.clone()]);
    }
    for rule in &options.glob_rules {
        args.extend([
            if rule.case_insensitive {
                "--iglob"
            } else {
                "--glob"
            }
            .to_owned(),
            rule.pattern.clone(),
        ]);
    }
    for file_type in &request.options.file_types {
        args.extend(["--type".to_owned(), file_type.clone()]);
    }
    for file_type in &request.options.excluded_file_types {
        args.extend(["--type-not".to_owned(), file_type.clone()]);
    }
    for pattern in &request.patterns {
        args.extend(["--regexp".to_owned(), pattern.clone()]);
    }
    for pattern_file in &request.pattern_files {
        args.extend([
            "--file".to_owned(),
            pattern_file.to_string_lossy().into_owned(),
        ]);
    }
    args
}

pub(super) fn push_diagnostic_switch(args: &mut Vec<String>, enabled: bool, name: &str) {
    if enabled {
        args.push(name.to_owned());
    }
}

pub(super) fn push_diagnostic_value(args: &mut Vec<String>, name: &str, value: Option<String>) {
    if let Some(value) = value {
        args.extend([name.to_owned(), value]);
    }
}

pub(super) fn matches_modified_time(path: &Path, request: &LexicalSearchRequest) -> bool {
    let Some(after) = request.options.modified_after_epoch_ms else {
        return request
            .options
            .modified_before_epoch_ms
            .is_none_or(|before| modified_epoch_ms(path).is_some_and(|value| value <= before));
    };
    let Some(modified) = modified_epoch_ms(path) else {
        return false;
    };
    modified >= after
        && request
            .options
            .modified_before_epoch_ms
            .is_none_or(|before| modified <= before)
}

pub(super) struct ContextSource {
    pub(super) text: Arc<String>,
    pub(super) line_starts: Vec<usize>,
}

impl ContextSource {
    fn read(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let text = decode_text(&bytes, true)?.into_owned();
        let line_starts = line_byte_offsets(&text);
        Some(Self {
            text: Arc::new(text),
            line_starts,
        })
    }

    fn line_end(&self, line: usize) -> usize {
        self.line_starts
            .get(line)
            .copied()
            .unwrap_or(self.text.len())
    }
}

pub(super) fn expand_context(matches: &mut [LexicalMatch], request: &LexicalSearchRequest) {
    let before = request.options.matching.before_context;
    let after = request.options.matching.after_context;
    if before == 0 && after == 0 {
        return;
    }

    let mut cache: HashMap<PathBuf, Option<ContextSource>> = HashMap::new();
    for item in matches {
        if !cache.contains_key(item.absolute_path()) {
            cache.insert(
                item.absolute_path().to_path_buf(),
                ContextSource::read(item.absolute_path()),
            );
        }
        let source = &cache[item.absolute_path()];
        let Some(source) = source else {
            continue;
        };
        let excerpt = item.range;
        if crate::domain::text_range_from_offsets(
            &source.text,
            &source.line_starts,
            excerpt.start_byte_offset(),
            excerpt.end_byte_offset(),
        )
        .ok()
            != Some(excerpt)
        {
            continue;
        }
        let last_matched_line = if excerpt.end_byte_column() == 0
            && excerpt.end_byte_offset() > excerpt.start_byte_offset()
        {
            excerpt.end_line() - 1
        } else {
            excerpt.end_line()
        };
        let matched_start = source.line_starts[excerpt.start_line() - 1];
        let matched_end = source.line_end(last_matched_line);
        let matched_lines = &source.text[matched_start..matched_end];
        if trim_line_terminator(matched_lines.as_bytes()) != item.content().as_bytes() {
            continue;
        }

        let start_line = excerpt.start_line().saturating_sub(before).max(1);
        let line_count = source.line_starts.len() - usize::from(source.text.ends_with('\n'));
        let end_line = last_matched_line
            .saturating_add(after)
            .min(line_count.max(last_matched_line));
        let last_start = source.line_starts[end_line - 1];
        let last_line = &source.text[last_start..source.line_end(end_line)];
        let start_byte_offset = source.line_starts[start_line - 1];
        let end_byte_offset = (last_start + trim_line_terminator(last_line.as_bytes()).len())
            .max(excerpt.end_byte_offset());
        let Ok(range) = crate::domain::text_range_from_offsets(
            &source.text,
            &source.line_starts,
            start_byte_offset,
            end_byte_offset,
        ) else {
            continue;
        };
        item.excerpt_range = Some(excerpt);
        item.range = range;
        item.content_range = range;
        item.set_content(Arc::clone(&source.text), start_byte_offset..end_byte_offset);
    }
}

pub(super) fn modified_epoch_ms(path: &Path) -> Option<u64> {
    std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
}
