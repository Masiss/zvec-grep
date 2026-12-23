use std::{
    collections::HashMap,
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use ignore::{Match, gitignore::GitignoreBuilder};
use zg_host_native::{HostError, PathPolicy, RootSpec};

use super::{GlobMatcher, IgnoreMatcher, IgnorePrefilter};
use crate::{
    EngineError, EngineResult,
    domain::{FileFormat, ScanRules},
};

const MAX_IGNORE_BYTES: u64 = 1_048_576;
const MAX_IGNORE_RULES: usize = 16_384;
const MAX_CACHED_IGNORE_FILES: usize = 4_096;
const MAX_CACHED_IGNORE_BYTES: usize = 4 * 1_048_576;
const MAX_CACHED_DIRECTORIES: usize = 4_096;
const MAX_CACHED_SELECTED_DIRECTORIES: usize = 65_536;
const MAX_CACHED_IGNORE_CHAINS: usize = 65_536;
const IGNORE_NAMES: [&str; 3] = [".gitignore", ".ignore", ".rgignore"];

/// Workspace policy used while walking and registering filesystem watches.
#[derive(Debug)]
pub(crate) struct ScanPolicy {
    root: PathBuf,
    index_path: PathBuf,
    options: ScanRules,
    ignore_files: Vec<PathBuf>,
    matcher: GlobMatcher,
    defaults: IgnoreMatcher,
    control_paths: Mutex<Vec<PathBuf>>,
    cache: Mutex<IgnoreCache>,
    selected_directories: Mutex<HashMap<PathBuf, bool>>,
    ignore_chains: Mutex<HashMap<PathBuf, Arc<Vec<Arc<IgnoreMatcher>>>>>,
    observed_ignore_files: Mutex<HashMap<PathBuf, u8>>,
    repositories: Mutex<HashMap<PathBuf, bool>>,
}

#[derive(Debug, Default)]
struct IgnoreCache {
    entries: HashMap<PathBuf, Arc<IgnoreMatcher>>,
    source_bytes: usize,
}

impl ScanPolicy {
    pub(crate) fn new(root: &Path, options: &ScanRules) -> EngineResult<Self> {
        Self::with_default_exclusions(root, options, true)
    }

    /// Current-source discovery follows saved rules without index-only default exclusions.
    pub(crate) fn for_current_source(root: &Path, options: &ScanRules) -> EngineResult<Self> {
        Self::with_default_exclusions(root, options, false)
    }

    fn with_default_exclusions(
        root: &Path,
        options: &ScanRules,
        exclude_defaults: bool,
    ) -> EngineResult<Self> {
        let matcher = GlobMatcher::new(root, options.globs())?;
        let ignore_files = options
            .resolve_ignore_files(root)
            .iter()
            .map(|path| control_alias(path))
            .collect::<Vec<_>>();
        let mut defaults = GitignoreBuilder::new(root);
        let mut default_prefilter = IgnorePrefilter::default();
        if exclude_defaults {
            for name in DEFAULT_IGNORED_DIRECTORY_NAMES {
                let line = format!("{name}/");
                defaults
                    .add_line(None, &line)
                    .map_err(|error| ignore_error(&error))?;
                default_prefilter.add_line(&line);
            }
            for pattern in DEFAULT_IGNORED_FILE_PATTERNS {
                defaults
                    .add_line(None, pattern)
                    .map_err(|error| ignore_error(&error))?;
                default_prefilter.add_line(pattern);
            }
        }
        let control_paths = control_paths(root, options.use_default_ignores(), &ignore_files);
        let policy = Self {
            root: root.to_path_buf(),
            index_path: std::fs::canonicalize(root.join(".zvec-grep"))
                .unwrap_or_else(|_| root.join(".zvec-grep")),
            options: options.clone(),
            ignore_files,
            matcher,
            defaults: IgnoreMatcher::new(
                defaults.build().map_err(|error| ignore_error(&error))?,
                default_prefilter,
            ),
            control_paths: Mutex::new(control_paths),
            cache: Mutex::new(IgnoreCache::default()),
            selected_directories: Mutex::new(HashMap::new()),
            ignore_chains: Mutex::new(HashMap::new()),
            observed_ignore_files: Mutex::new(HashMap::new()),
            repositories: Mutex::new(HashMap::new()),
        };
        policy
            .load_explicit_rules()
            .map_err(|error| EngineError::invalid_argument(error.to_string()))?;
        Ok(policy)
    }

    pub(crate) fn root_spec(root: &Path, options: &ScanRules) -> EngineResult<RootSpec> {
        let policy = Arc::new(Self::new(root, options)?);
        let mut spec = RootSpec::new(root.to_path_buf(), policy);
        spec.follow = options.follow_symlinks();
        spec.max_depth = options.max_depth();
        spec.max_file_size_bytes = options.max_file_size_bytes();
        Ok(spec)
    }

    fn selected(&self, path: &Path, directory: bool) -> Result<bool, HostError> {
        if path.starts_with(&self.index_path)
            || (self.options.follow_symlinks()
                && std::fs::canonicalize(path).is_ok_and(|path| path.starts_with(&self.index_path)))
        {
            return Ok(false);
        }
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return Ok(false);
        };
        if relative.as_os_str().is_empty() {
            return Ok(true);
        }
        if relative
            .components()
            .any(|part| matches!(part.as_os_str().to_str(), Some(".git" | ".zvec-grep")))
        {
            return Ok(false);
        }
        // Direct incremental scans obey the same ancestor boundaries as full walks.
        if directory {
            return self.directory_selected(path);
        }
        if let Some(parent) = relative.parent()
            && !parent.as_os_str().is_empty()
            && !self.directory_selected(&self.root.join(parent))?
        {
            return Ok(false);
        }
        self.selected_entry(path, false)
    }

    fn directory_selected(&self, absolute: &Path) -> Result<bool, HostError> {
        if let Some(selected) = crate::utils::lock_mutex(&self.selected_directories)
            .get(absolute)
            .copied()
        {
            return Ok(selected);
        }
        let parent_allowed = match absolute.parent() {
            Some(parent) if parent != self.root && parent.starts_with(&self.root) => {
                self.directory_selected(parent)?
            }
            _ => true,
        };
        let selected = parent_allowed && self.selected_entry(absolute, true)?;
        let mut cache = crate::utils::lock_mutex(&self.selected_directories);
        if cache.len() >= MAX_CACHED_SELECTED_DIRECTORIES {
            cache.clear();
        }
        cache.insert(absolute.to_path_buf(), selected);
        Ok(selected)
    }

    fn selected_entry(&self, absolute: &Path, directory: bool) -> Result<bool, HostError> {
        if !self.matches_rules(absolute, directory)? {
            return Ok(false);
        }
        // Ordinary exclusions need no marker checks or extra control watches.
        Ok(!directory || self.options.nested_git() || !self.is_nested_repository(absolute)?)
    }

    fn matches_rules(&self, absolute: &Path, directory: bool) -> Result<bool, HostError> {
        let relative = absolute.strip_prefix(&self.root).unwrap_or(absolute);
        if !directory
            && (!self.options.included_formats().is_empty()
                || !self.options.excluded_formats().is_empty())
        {
            let formats = FileFormat::from_file_name(relative.file_name().unwrap_or_default());
            if formats
                .iter()
                .any(|format| self.options.excluded_formats().contains(format))
                || (!self.options.included_formats().is_empty()
                    && !formats
                        .iter()
                        .any(|format| self.options.included_formats().contains(format)))
            {
                return Ok(false);
            }
        }
        match self.matcher.path_match(relative, directory) {
            Match::Ignore(()) => return Ok(false),
            Match::Whitelist(()) => return Ok(true),
            Match::None => {}
        }
        for file in self.ignore_files.iter().rev() {
            let rules = self.rules(file, true)?;
            if rules.is_empty() {
                continue;
            }
            match rules.matched(absolute, directory) {
                Match::Ignore(()) => return Ok(false),
                Match::Whitelist(()) => return Ok(true),
                Match::None => {}
            }
        }
        if self.options.use_default_ignores() {
            let parent = absolute.parent().unwrap_or(&self.root);
            for rules in self.ignore_chain(parent)?.iter() {
                match rules.matched(absolute, directory) {
                    Match::Ignore(()) => return Ok(false),
                    Match::Whitelist(()) => return Ok(true),
                    Match::None => {}
                }
            }
            if self.defaults.matched(absolute, directory).is_ignore() {
                return Ok(false);
            }
        }
        Ok(self.options.include_hidden()
            || !absolute
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b".")))
    }

    fn ignore_file_may_exist(&self, directory: &Path, name: &str) -> bool {
        let Some(index) = IGNORE_NAMES.iter().position(|candidate| *candidate == name) else {
            return true;
        };
        let Some(mask) = crate::utils::lock_mutex(&self.observed_ignore_files)
            .get(directory)
            .copied()
        else {
            return true;
        };
        mask & (1 << index) != 0
    }

    fn ignore_chain(&self, parent: &Path) -> Result<Arc<Vec<Arc<IgnoreMatcher>>>, HostError> {
        if let Some(chain) = crate::utils::lock_mutex(&self.ignore_chains)
            .get(parent)
            .cloned()
        {
            return Ok(chain);
        }
        let mut chain = Vec::new();
        for ancestor in parent
            .ancestors()
            .take_while(|ancestor| ancestor.starts_with(&self.root))
        {
            for name in IGNORE_NAMES.into_iter().rev() {
                if !self.ignore_file_may_exist(ancestor, name) {
                    continue;
                }
                let rules = self.rules(&ancestor.join(name), false)?;
                if !rules.is_empty() {
                    chain.push(rules);
                }
            }
        }
        let chain = Arc::new(chain);
        let mut cache = crate::utils::lock_mutex(&self.ignore_chains);
        if cache.len() >= MAX_CACHED_IGNORE_CHAINS {
            cache.clear();
        }
        cache.insert(parent.to_path_buf(), Arc::clone(&chain));
        Ok(chain)
    }

    fn is_nested_repository(&self, directory: &Path) -> Result<bool, HostError> {
        if let Some(nested) = crate::utils::lock_mutex(&self.repositories).get(directory) {
            return Ok(*nested);
        }
        let marker = directory.join(".git");
        let nested = match std::fs::symlink_metadata(&marker) {
            Ok(_) => true,
            // Link selection may test the directory policy before knowing the target type.
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                false
            }
            Err(error) => {
                return Err(HostError::storage_failure(
                    "file-selection",
                    format!(
                        "could not inspect repository marker {}: {error}",
                        marker.display()
                    ),
                ));
            }
        };
        if nested {
            // Keep one nonrecursive watch on the rejected root to detect removal of .git.
            let mut controls = crate::utils::lock_mutex(&self.control_paths);
            if !controls.contains(&marker) {
                if controls.len() >= MAX_CACHED_IGNORE_FILES * 2 {
                    return Err(HostError::invalid_argument(
                        "too many file-selection control paths",
                    ));
                }
                controls.push(marker);
            }
        }
        let mut repositories = crate::utils::lock_mutex(&self.repositories);
        if repositories.len() >= MAX_CACHED_DIRECTORIES {
            repositories.clear();
        }
        repositories.insert(directory.to_path_buf(), nested);
        Ok(nested)
    }

    fn load_explicit_rules(&self) -> Result<(), HostError> {
        for file in &self.ignore_files {
            self.rules(file, true)?;
        }
        Ok(())
    }

    fn rules(&self, path: &Path, explicit: bool) -> Result<Arc<IgnoreMatcher>, HostError> {
        if let Some(value) = crate::utils::lock_mutex(&self.cache)
            .entries
            .get(path)
            .cloned()
        {
            return Ok(value);
        }
        let base = if explicit {
            self.root.as_path()
        } else {
            path.parent().unwrap_or(&self.root)
        };
        let mut builder = GitignoreBuilder::new(base);
        let mut prefilter = IgnorePrefilter::default();
        let mut source_bytes = 0;
        let mut exists = false;
        match File::open(path) {
            Ok(file) => {
                exists = true;
                let mut contents = String::new();
                file.take(MAX_IGNORE_BYTES + 1)
                    .read_to_string(&mut contents)
                    .map_err(|error| {
                        HostError::storage_failure(
                            "file-selection",
                            format!("could not read ignore file {}: {error}", path.display()),
                        )
                    })?;
                if contents.len() as u64 > MAX_IGNORE_BYTES
                    || contents.lines().count() > MAX_IGNORE_RULES
                {
                    return Err(HostError::invalid_argument(format!(
                        "ignore file {} exceeds the rule or size limit",
                        path.display()
                    )));
                }
                source_bytes = contents.len();
                for line in contents.lines() {
                    builder
                        .add_line(Some(path.to_path_buf()), line)
                        .map_err(|error| {
                            HostError::invalid_argument(format!(
                                "invalid ignore rule in {}: {error}",
                                path.display()
                            ))
                        })?;
                    prefilter.add_line(line);
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if explicit {
                    validate_ignore_parent(path)?;
                }
            }
            Err(error) if !explicit && error.kind() == ErrorKind::NotADirectory => {}
            Err(error) => {
                return Err(HostError::storage_failure(
                    "file-selection",
                    format!("could not open ignore file {}: {error}", path.display()),
                ));
            }
        }
        let value = Arc::new(IgnoreMatcher::new(
            builder.build().map_err(|error| {
                HostError::invalid_argument(format!(
                    "invalid ignore file {}: {error}",
                    path.display()
                ))
            })?,
            prefilter,
        ));
        if exists && std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink()) {
            let mut controls = crate::utils::lock_mutex(&self.control_paths);
            for path in std::iter::once(control_alias(path)).chain(std::fs::canonicalize(path).ok())
            {
                if !controls.contains(&path) {
                    if controls.len() >= MAX_CACHED_IGNORE_FILES * 2 {
                        return Err(HostError::invalid_argument(
                            "too many ignore-file control paths",
                        ));
                    }
                    controls.push(path);
                }
            }
        }
        let mut cache = crate::utils::lock_mutex(&self.cache);
        if cache.entries.len() >= MAX_CACHED_IGNORE_FILES
            || cache.source_bytes + source_bytes > MAX_CACHED_IGNORE_BYTES
        {
            *cache = IgnoreCache::default();
        }
        if cache
            .entries
            .insert(path.to_path_buf(), Arc::clone(&value))
            .is_none()
        {
            cache.source_bytes += source_bytes;
        }
        Ok(value)
    }
}

impl PathPolicy for ScanPolicy {
    fn includes_file(&self, absolute_path: &Path) -> Result<bool, HostError> {
        self.selected(absolute_path, false)
    }

    fn includes_file_in_directory(
        &self,
        directory: &Path,
        absolute_path: &Path,
    ) -> Result<bool, HostError> {
        // The scanner has already entered `directory` through
        // `can_descend_for_scan`, so ancestor selection and the directory cache
        // lookup can be skipped for ordinary direct children. Keep the full
        // check for links and non-child callers.
        if self.options.follow_symlinks()
            || absolute_path.parent() != Some(directory)
            || !directory.starts_with(&self.root)
        {
            return self.includes_file(absolute_path);
        }
        if absolute_path.starts_with(&self.index_path)
            || absolute_path.file_name().is_some_and(|name| {
                name.to_str()
                    .is_some_and(|name| matches!(name, ".git" | ".zvec-grep"))
            })
        {
            return Ok(false);
        }
        self.selected_entry(absolute_path, false)
    }

    fn can_descend(&self, absolute_path: &Path) -> Result<bool, HostError> {
        if !self.selected(absolute_path, true)? {
            return Ok(false);
        }
        // Discover ignore-file symlinks even when scanning does not follow links.
        if self.options.use_default_ignores() {
            for name in IGNORE_NAMES {
                if self.ignore_file_may_exist(absolute_path, name) {
                    self.rules(&absolute_path.join(name), false)?;
                }
            }
        }
        Ok(true)
    }

    fn can_descend_for_scan(&self, absolute_path: &Path) -> Result<bool, HostError> {
        // The scanner records directory entries immediately after entering a
        // directory, so control discovery can wait for the entry list instead
        // of probing every ignore name with an openat.
        self.selected(absolute_path, true)
    }

    fn note_directory_entries(
        &self,
        directory: &Path,
        entries: &[std::fs::DirEntry],
    ) -> Result<(), HostError> {
        if !self.options.use_default_ignores() {
            return Ok(());
        }
        let mut mask = 0u8;
        for entry in entries {
            let name = entry.file_name();
            if let Some(index) = IGNORE_NAMES
                .iter()
                .position(|candidate| name == std::ffi::OsStr::new(candidate))
            {
                mask |= 1 << index;
            }
        }
        let mut observed = crate::utils::lock_mutex(&self.observed_ignore_files);
        if observed.len() >= MAX_CACHED_DIRECTORIES {
            observed.clear();
        }
        observed.insert(directory.to_path_buf(), mask);
        drop(observed);
        for (index, name) in IGNORE_NAMES.iter().enumerate() {
            if mask & (1 << index) != 0 {
                self.rules(&directory.join(name), false)?;
            }
        }
        Ok(())
    }

    fn control_file_changed(&self, absolute_path: &Path) -> Result<Option<PathBuf>, HostError> {
        if !self.options.nested_git()
            && absolute_path.file_name().is_some_and(|name| name == ".git")
            && let Some(parent) = absolute_path.parent()
            && parent != self.root
            && let Ok(relative) = parent.strip_prefix(&self.root)
        {
            // Both creating and removing a repository boundary change index membership.
            self.invalidate()?;
            return Ok(Some(relative.to_path_buf()));
        }
        let controls = self.control_paths();
        let explicit = controls.iter().any(|file| file == absolute_path)
            || (controls
                .iter()
                .any(|file| file.file_name() == absolute_path.file_name())
                && controls.contains(&control_alias(absolute_path)));
        let scoped = absolute_path.strip_prefix(&self.root).ok();
        let local = self.options.use_default_ignores()
            && scoped.is_some()
            && absolute_path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| IGNORE_NAMES.contains(&name));
        if !explicit && !local {
            return Ok(None);
        }
        self.invalidate()?;
        if explicit {
            return Ok(Some(PathBuf::new()));
        }
        let parent = absolute_path.parent().unwrap_or(&self.root);
        if !self.can_descend(parent)? {
            return Ok(None);
        }
        Ok(Some(
            parent
                .strip_prefix(&self.root)
                .unwrap_or(Path::new(""))
                .to_path_buf(),
        ))
    }

    fn control_paths(&self) -> Vec<PathBuf> {
        crate::utils::lock_mutex(&self.control_paths).clone()
    }

    fn invalidate(&self) -> Result<(), HostError> {
        crate::utils::lock_mutex(&self.repositories).clear();
        crate::utils::lock_mutex(&self.selected_directories).clear();
        crate::utils::lock_mutex(&self.ignore_chains).clear();
        crate::utils::lock_mutex(&self.observed_ignore_files).clear();
        *crate::utils::lock_mutex(&self.cache) = IgnoreCache::default();
        *crate::utils::lock_mutex(&self.control_paths) = control_paths(
            &self.root,
            self.options.use_default_ignores(),
            &self.ignore_files,
        );
        self.load_explicit_rules()
    }
}

// Windows can report NotFound when a parent is a regular file. Only a genuinely
// missing path may be skipped; follow directory symlinks as File::open does.
fn validate_ignore_parent(path: &Path) -> Result<(), HostError> {
    for parent in path.ancestors().skip(1) {
        let error = match std::fs::metadata(parent) {
            Ok(metadata) if metadata.is_dir() => return Ok(()),
            Ok(_) => std::io::Error::from(ErrorKind::NotADirectory),
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => error,
        };
        return Err(HostError::storage_failure(
            "file-selection",
            format!(
                "could not open ignore file {}: parent {}: {error}",
                path.display(),
                parent.display()
            ),
        ));
    }
    Ok(())
}

// Preserve the final component so replacing an ignore-file symlink stays observable.
fn control_alias(path: &Path) -> PathBuf {
    for parent in path.parent().into_iter().flat_map(Path::ancestors) {
        if let Ok(mut resolved) = std::fs::canonicalize(parent) {
            for part in path
                .strip_prefix(parent)
                .expect("ancestor prefix")
                .components()
            {
                match part {
                    std::path::Component::ParentDir => {
                        resolved.pop();
                    }
                    std::path::Component::Normal(name) => resolved.push(name),
                    _ => {}
                }
            }
            return resolved;
        }
    }
    path.to_path_buf()
}

fn control_paths(root: &Path, use_default_ignores: bool, ignore_files: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = ignore_files.to_vec();
    if use_default_ignores {
        paths.extend(IGNORE_NAMES.map(|name| root.join(name)));
    }
    let targets: Vec<_> = paths
        .iter()
        .filter_map(|path| std::fs::canonicalize(path).ok())
        .collect();
    paths.extend(targets);
    paths.sort();
    paths.dedup();
    paths
}

fn ignore_error(error: &ignore::Error) -> EngineError {
    EngineError::invalid_argument(format!("invalid default ignore pattern: {error}"))
}
pub(super) const DEFAULT_IGNORED_DIRECTORY_NAMES: [&str; 37] = [
    "node_modules",
    "vendor",
    "thirdparty",
    "third_party",
    "external",
    "deps",
    "dist",
    "build",
    "out",
    "target",
    "coverage",
    "generated",
    "__pycache__",
    "venv",
    ".venv",
    "env",
    ".tox",
    ".eggs",
    "Pods",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".vite",
    ".parcel-cache",
    ".cache",
    ".gradle",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    "tmp",
    "temp",
    "logs",
    "locale",
    "locales",
    "translations",
    "results",
];

pub(super) const DEFAULT_IGNORED_FILE_PATTERNS: [&str; 23] = [
    "*.lock",
    "*.lockb",
    "*-lock.json",
    "*-lock.yaml",
    "npm-shrinkwrap.json",
    "go.sum",
    "*.resolved",
    "*.po",
    "*.pot",
    "*.map",
    "*.min.*",
    "*.bundle.*",
    "*.generated.*",
    "*.gen.*",
    "*.designer.*",
    "*.pb.*",
    "*_pb2.*",
    "*.g.*",
    "*.gif",
    "*.jpeg",
    "*.jpg",
    "*.png",
    "*.webp",
];
