//! Current-file lookup and literal-source fallback shared by all CLI modes.

use std::{
    collections::BinaryHeap,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    EngineError, EngineResult,
    api::{
        context::{
            ContextOptions, ContextResult,
            options::RgOptions,
            result::{ContextCoverage, ContextItem},
        },
        files::FilesOptions,
        paths::{PathLookupResult, PathsOptions, PathsResult},
    },
    domain::ScanRules,
    file_selection::{GlobMatcher, ScanPolicy},
    utils::resolve_directory,
    workspace::{find_nearest_workspace, manifest::read_workspace_manifest},
};

use super::indexed_search::format_filter::{compile_format_filter, matches_file_name};

pub(crate) async fn lookup(
    direct: &super::direct_search::DirectSearchService,
    options: PathsOptions,
) -> EngineResult<PathLookupResult> {
    check_cancelled(&options)?;
    let query = normalize_query(&options)?;
    // Select file names before reading content so saved and caller filters remain an intersection.
    let files = selected_files(&options).await?;
    let paths = matching_paths(&options, &files, &query)?;
    if !paths.paths.is_empty() || paths.truncated {
        return Ok(PathLookupResult::Files(paths));
    }
    let result = literal_fallback(direct, options, files).await?;
    Ok(PathLookupResult::Text(Box::new(result)))
}

pub(crate) async fn search(options: PathsOptions) -> EngineResult<PathsResult> {
    check_cancelled(&options)?;
    let query = normalize_query(&options)?;
    let files = selected_files(&options).await?;
    matching_paths(&options, &files, &query)
}

async fn literal_fallback(
    direct: &super::direct_search::DirectSearchService,
    options: PathsOptions,
    files: PathsResult,
) -> EngineResult<ContextResult> {
    // Preserve the original spelling for literal source matches, including path separators.
    let query = options.query.trim().to_owned();
    let ignore_case = query == query.to_lowercase();
    let limit = options.limit.unwrap_or(10);
    let mut result = direct
        .context_selected_files(
            ContextOptions {
                query: Some(query),
                root: Some(files.root),
                rg: true,
                auto_update: false,
                // Apply the result limit only after structural deduplication.
                limit: None,
                hidden: true,
                no_ignore: true,
                follow: true,
                rg_options: RgOptions {
                    fixed_strings: true,
                    ignore_case,
                    before_context: 2,
                    after_context: 2,
                    ..RgOptions::default()
                },
                signal: options.signal,
                ..ContextOptions::default()
            },
            files.paths,
            // Each matched file contributes at least one result. Enrich enough files
            // for the requested results plus one extra result to detect truncation.
            limit.saturating_add(1),
        )
        .await?;
    deduplicate_and_limit(&mut result, limit);
    Ok(result)
}

fn deduplicate_and_limit(result: &mut ContextResult, limit: usize) {
    let mut selected: Vec<ContextItem> = Vec::new();
    for item in std::mem::take(&mut result.items) {
        let target = item
            .container
            .as_ref()
            .map_or(&item.range, |value| &value.range);
        if selected.iter().any(|existing| {
            existing.relative_path == item.relative_path
                && existing
                    .container
                    .as_ref()
                    .map_or(&existing.range, |value| &value.range)
                    == target
        }) {
            continue;
        }
        selected.push(item);
        if selected.len() > limit {
            break;
        }
    }
    if selected.len() > limit {
        result.coverage = ContextCoverage::RgTruncated;
    }
    selected.truncate(limit);
    for (index, item) in selected.iter_mut().enumerate() {
        item.rank = index + 1;
    }
    result.items = selected;
    if let Some(rg) = &mut result.diagnostics.rg {
        rg.limit = Some(limit);
        rg.truncated = result.coverage == ContextCoverage::RgTruncated;
    }
}

async fn selected_files(options: &PathsOptions) -> EngineResult<PathsResult> {
    let (root, scan) = workspace_scan(options.root.as_deref())?;
    let policy = Arc::new(ScanPolicy::for_current_source(&root, &scan)?);
    let matcher = GlobMatcher::new(&root, &options.filter.globs)?;
    let format = compile_format_filter(&options.filter);
    let files = crate::lexical::files::list_with_policy(
        FilesOptions {
            root: Some(root.clone()),
            // Workspace policy owns ignore and hidden selection for automatic lookup.
            hidden: true,
            no_ignore: true,
            follow: scan.follow_symlinks(),
            max_depth: scan.max_depth(),
            max_file_size_bytes: scan.max_file_size_bytes(),
            file_types: options.filter.file_types.clone(),
            excluded_file_types: options.filter.excluded_file_types.clone(),
            modified_after_epoch_ms: options.filter.modified_after_epoch_ms,
            modified_before_epoch_ms: options.filter.modified_before_epoch_ms,
            signal: options.signal.clone(),
            ..FilesOptions::default()
        },
        policy,
    )
    .await?;
    if !files.errors.is_empty() {
        return Err(EngineError::storage_failure(files.errors.join("\n")));
    }
    check_cancelled(options)?;
    let paths = files
        .paths
        .into_iter()
        .filter(|relative| {
            matcher.matches_path(relative)
                && format.as_ref().is_none_or(|predicate| {
                    relative
                        .file_name()
                        .is_some_and(|name| matches_file_name(predicate, name))
                })
        })
        .collect();
    Ok(PathsResult {
        root,
        paths,
        truncated: false,
    })
}

fn matching_paths(
    options: &PathsOptions,
    files: &PathsResult,
    query: &str,
) -> EngineResult<PathsResult> {
    let limit = options.limit.unwrap_or(10);
    let mut paths = BinaryHeap::new();
    let mut truncated = false;
    for relative in &files.paths {
        check_cancelled(options)?;
        if let Some(priority) = path_priority(query, relative, &files.root.join(relative)) {
            paths.push((priority, relative.clone()));
            if paths.len() > limit {
                paths.pop();
                truncated = true;
            }
        }
    }
    Ok(PathsResult {
        root: files.root.clone(),
        paths: paths
            .into_sorted_vec()
            .into_iter()
            .map(|(_, path)| path)
            .collect(),
        truncated,
    })
}

fn workspace_scan(root: Option<&Path>) -> EngineResult<(PathBuf, ScanRules)> {
    let requested = resolve_directory(root)?;
    let Some((root, layout)) = find_nearest_workspace(&requested)? else {
        return Ok((requested, ScanRules::default()));
    };
    let manifest = read_workspace_manifest(&root, &layout)?;
    let scan = manifest.map_or_else(ScanRules::default, |manifest| manifest.scan().clone());
    Ok((root, scan))
}

fn normalize_query(options: &PathsOptions) -> EngineResult<String> {
    let query = normalize_path(options.query.trim());
    if query.is_empty() || !options.filter.symbol_types.is_empty() {
        return Err(EngineError::invalid_argument(
            "path lookup requires a non-empty path and does not support symbol filters",
        ));
    }
    let path = Path::new(&query);
    // Resolve directory aliases while preserving the queried file's own name.
    if path.is_absolute()
        && let Some(name) = path.file_name()
        && let Some(parent) = path
            .parent()
            .and_then(|parent| std::fs::canonicalize(parent).ok())
        && let Some(path) = parent.join(name).to_str()
    {
        return Ok(normalize_path(path));
    }
    Ok(query)
}

fn normalize_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    if let Some(tail) = path.strip_prefix("//?/UNC/") {
        return format!("//{tail}");
    }
    path.trim_start_matches("//?/")
        .trim_start_matches("./")
        .to_owned()
}

fn path_priority(query: &str, relative: &Path, absolute: &Path) -> Option<u8> {
    let relative = normalize_path(relative.to_str()?);
    if relative == query
        || absolute
            .to_str()
            .is_some_and(|path| normalize_path(path) == query)
    {
        Some(0)
    } else {
        relative
            .strip_suffix(query)
            .filter(|prefix| prefix.ends_with('/'))
            .map(|_| 1)
    }
}

fn check_cancelled(options: &PathsOptions) -> EngineResult<()> {
    if options
        .signal
        .as_ref()
        .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
    {
        return Err(EngineError::cancelled("path search was cancelled"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
