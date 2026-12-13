//! Scan rules (extracted from workspace.rs).

use super::*;
use serde::{Deserialize, Serialize};

/// Persistent rules for discovering and admitting workspace files to the index.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
#[allow(clippy::struct_excessive_bools)]
pub struct ScanRules {
    globs: Vec<GlobRule>,
    included_formats: Vec<FileFormat>,
    excluded_formats: Vec<FileFormat>,
    include_hidden: bool,
    follow_symlinks: bool,
    max_depth: Option<usize>,
    max_file_size_bytes: Option<u64>,
    use_default_ignores: bool,
    ignore_files: Vec<IgnorePath>,
    /// Traverse child Git repositories, including submodules and worktrees.
    nested_git: bool,
}

impl ScanRules {
    /// # Errors
    /// Returns an error if the rules are invalid.
    #[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
    pub fn new(
        globs: Vec<GlobRule>,
        included_formats: Vec<FileFormat>,
        excluded_formats: Vec<FileFormat>,
        include_hidden: bool,
        follow_symlinks: bool,
        max_depth: Option<usize>,
        max_file_size_bytes: Option<u64>,
        use_default_ignores: bool,
        ignore_files: Vec<PathBuf>,
        nested_git: bool,
    ) -> EngineResult<Self> {
        let ignore_files = ignore_files
            .into_iter()
            .map(IgnorePath::from_path)
            .collect::<EngineResult<_>>()?;
        Ok(Self {
            globs,
            included_formats,
            excluded_formats,
            include_hidden,
            follow_symlinks,
            max_depth,
            max_file_size_bytes,
            use_default_ignores,
            ignore_files,
            nested_git,
        })
    }

    #[must_use]
    pub fn globs(&self) -> &[GlobRule] {
        &self.globs
    }

    #[must_use]
    pub fn included_formats(&self) -> &[FileFormat] {
        &self.included_formats
    }

    #[must_use]
    pub fn excluded_formats(&self) -> &[FileFormat] {
        &self.excluded_formats
    }

    #[must_use]
    pub fn include_hidden(&self) -> bool {
        self.include_hidden
    }

    #[must_use]
    pub fn follow_symlinks(&self) -> bool {
        self.follow_symlinks
    }

    #[must_use]
    pub fn max_depth(&self) -> Option<usize> {
        self.max_depth
    }

    #[must_use]
    pub fn max_file_size_bytes(&self) -> Option<u64> {
        self.max_file_size_bytes
    }

    /// Whether built-in exclusions and automatically discovered ignore files apply.
    #[must_use]
    pub fn use_default_ignores(&self) -> bool {
        self.use_default_ignores
    }

    pub fn ignore_files(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.ignore_files.iter().map(IgnorePath::as_path)
    }

    #[must_use]
    pub fn nested_git(&self) -> bool {
        self.nested_git
    }

    pub(crate) fn inherit_ignore_files(&mut self, current: &Self) {
        self.ignore_files.clone_from(&current.ignore_files);
    }

    pub(crate) fn resolve_ignore_files(&self, root: &Path) -> Vec<PathBuf> {
        self.ignore_files
            .iter()
            .filter_map(|file| match file {
                IgnorePath::Workspace { path } => Some(root.join(path.as_path())),
                IgnorePath::External { path } => path.is_absolute().then(|| path.clone()),
            })
            .collect()
    }
}

impl Default for ScanRules {
    fn default() -> Self {
        Self {
            globs: Vec::new(),
            included_formats: Vec::new(),
            excluded_formats: Vec::new(),
            include_hidden: false,
            follow_symlinks: false,
            max_depth: None,
            max_file_size_bytes: None,
            use_default_ignores: true,
            ignore_files: Vec::new(),
            nested_git: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "location", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum IgnorePath {
    Workspace { path: SourcePath },
    External { path: PathBuf },
}

impl IgnorePath {
    pub(super) fn from_path(path: PathBuf) -> EngineResult<Self> {
        if !path.is_absolute() {
            return Ok(Self::Workspace {
                path: SourcePath::new(path)?,
            });
        }
        if path.to_str().is_none() {
            return Err(EngineError::invalid_argument(
                "external ignore file path must be Unicode to serialize it",
            ));
        }
        Ok(Self::External { path })
    }

    pub(super) fn as_path(&self) -> &Path {
        match self {
            Self::Workspace { path } => path.as_path(),
            Self::External { path } => path,
        }
    }
}

