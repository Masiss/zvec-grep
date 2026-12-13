//! Context API options (extracted from api/context.rs inline module).

    pub use crate::domain::{FileCategory, FileFormat, GlobRule, SymbolType};

    use std::path::PathBuf;

    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct ContextRoute {
        pub mode: ContextRouteMode,
        pub query: String,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ContextRouteMode {
        Fts,
        Vector,
    }

    /// Temporary restrictions on indexed files and entities for one query.
    #[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct QueryFilter {
        /// Ripgrep type names, independently of extractor formats.
        pub file_types: Vec<String>,
        pub excluded_file_types: Vec<String>,
        /// Ordered path rules relative to the workspace root.
        pub globs: Vec<GlobRule>,
        /// Included formats matched by the catalog's case-sensitive filename rules;
        /// empty means no inclusion restriction.
        pub included_formats: Vec<FileFormat>,
        /// Excluded filename formats; exclusions take precedence.
        pub excluded_formats: Vec<FileFormat>,
        /// Categories selected through the catalog's filename rules.
        pub categories: Vec<FileCategory>,
        /// Excluded file-name categories; any match takes precedence over included categories.
        pub excluded_categories: Vec<FileCategory>,
        /// Inclusive bounds on the modification time recorded in the index.
        pub modified_after_epoch_ms: Option<u64>,
        pub modified_before_epoch_ms: Option<u64>,
        pub symbol_types: Vec<SymbolType>,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(deny_unknown_fields)]
    #[allow(clippy::struct_excessive_bools)]
    pub struct ContextOptions {
        /// Primary query. Each primary query searches both FTS and vector;
        /// omit it (and `queries`) to run only the explicit `routes`.
        pub query: Option<String>,
        /// Additional primary queries with the same FTS+vector semantics.
        pub queries: Vec<String>,
        pub rg: bool,
        pub rg_options: RgOptions,
        pub rg_paths: Vec<PathBuf>,
        /// Supplemental routes searched exactly as given, in addition to any
        /// primary `query`/`queries` groups.
        pub routes: Vec<ContextRoute>,
        pub fuse: bool,
        /// Workspace root. `None` uses the process working directory.
        pub root: Option<PathBuf>,
        pub limit: Option<usize>,
        pub auto_update: bool,
        /// Explicit refresh policy; absent preserves the legacy auto-update behavior.
        #[serde(default)]
        pub refresh: Option<RefreshPolicy>,
        pub trace: bool,
        pub prefer_symbol: bool,
        /// Temporary filter over indexed files; does not alter workspace selection.
        #[serde(default)]
        pub filter: QueryFilter,
        /// Filesystem glob options for the independent rg backend only.
        pub globs: Vec<String>,
        pub insensitive_globs: Vec<String>,
        pub file_types: Vec<String>,
        pub excluded_file_types: Vec<String>,
        pub hidden: bool,
        pub no_ignore: bool,
        pub ignore_files: Vec<PathBuf>,
        pub max_depth: Option<usize>,
        pub max_file_size_bytes: Option<u64>,
        pub follow: bool,
        /// Index-only override for refreshes; query-vector inference uses its own defaults.
        pub embedding_concurrency: Option<usize>,
        /// Maximum time to wait for workspace admission, in milliseconds (default: 30 seconds).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub lock_timeout_ms: Option<u64>,
        /// Allows remote embedding for this operation without persisting a grant.
        #[serde(default)]
        pub allow_remote: bool,
        /// Exact destinations approved by interactive consent for this operation.
        /// Separate from the explicit blanket `allow_remote` option.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub authorized_remote: Vec<crate::authorization::IndexAuthorization>,
        #[serde(default)]
        pub api_key: Option<String>,
        #[serde(default)]
        pub endpoint: Option<String>,
        /// Model disclosed by an interactive caller; reject a changed index model.
        #[serde(default)]
        pub authorization_model: Option<String>,
        #[serde(default)]
        pub device: Option<crate::api::index::options::Device>,
        #[serde(default)]
        pub model_cache: Option<PathBuf>,
        /// Runtime-only progress for synchronous refreshes.
        #[serde(skip)]
        pub on_progress: Option<crate::api::index::progress::IndexProgressReporter>,
        /// Runtime-only cooperative cancellation for this request.
        #[serde(skip)]
        pub signal: Option<tokio_util::sync::CancellationToken>,
    }

    impl ContextOptions {
        pub(crate) fn validate_file_selection(&self) -> crate::EngineResult<()> {
            if self.rg {
                if self.filter != QueryFilter::default() {
                    return Err(crate::EngineError::invalid_argument(
                        "indexed file filters cannot be combined with rg; use rg glob and type options",
                    ));
                }
            } else if !self.globs.is_empty()
                || !self.insensitive_globs.is_empty()
                || !self.file_types.is_empty()
                || !self.excluded_file_types.is_empty()
                || self.hidden
                || self.no_ignore
                || self.follow
                || !self.ignore_files.is_empty()
                || self.max_depth.is_some()
                || self.max_file_size_bytes.is_some()
                || !self.rg_paths.is_empty()
                || self.rg_options != RgOptions::default()
            {
                return Err(crate::EngineError::invalid_argument(
                    "rg filesystem options require rg mode; use filter for indexed queries and index to change scanning settings",
                ));
            }
            Ok(())
        }
    }

    impl Default for ContextOptions {
        fn default() -> Self {
            Self {
                query: None,
                queries: Vec::new(),
                rg: false,
                rg_options: RgOptions::default(),
                rg_paths: Vec::new(),
                routes: Vec::new(),
                fuse: false,
                root: None,
                limit: None,
                auto_update: true,
                refresh: None,
                trace: false,
                prefer_symbol: false,
                filter: QueryFilter::default(),
                globs: Vec::new(),
                insensitive_globs: Vec::new(),
                file_types: Vec::new(),
                excluded_file_types: Vec::new(),
                hidden: false,
                no_ignore: false,
                ignore_files: Vec::new(),
                max_depth: None,
                max_file_size_bytes: None,
                follow: false,
                embedding_concurrency: None,
                lock_timeout_ms: None,
                allow_remote: false,
                authorized_remote: Vec::new(),
                api_key: None,
                endpoint: None,
                authorization_model: None,
                device: None,
                model_cache: None,
                on_progress: None,
                signal: None,
            }
        }
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RefreshPolicy {
        Background,
        /// Direct queries check disk freshness. Resident queries wait for indexing
        /// of delivered watcher events; later OS notifications need another refresh.
        Wait,
        Off,
    }

    #[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(default)]
    #[allow(clippy::struct_excessive_bools)]
    pub struct RgOptions {
        pub extra_args: Vec<String>,
        pub pattern_files: Vec<PathBuf>,
        /// Inclusive bounds on the file modification time read during direct search.
        pub modified_after_epoch_ms: Option<u64>,
        pub modified_before_epoch_ms: Option<u64>,
        pub fixed_strings: bool,
        pub ignore_case: bool,
        pub word_regexp: bool,
        pub before_context: usize,
        pub after_context: usize,
        pub smart_case: bool,
        pub line_regexp: bool,
        pub invert_match: bool,
        pub multiline: bool,
        pub multiline_dotall: bool,
        pub crlf: bool,
        pub text: bool,
        pub no_unicode: bool,
        pub stop_on_nonmatch: bool,
        pub max_count: Option<usize>,
        pub threads: Option<usize>,
        pub regex_size_limit: Option<usize>,
        pub dfa_size_limit: Option<usize>,
        pub no_ignore_dot: bool,
        pub no_ignore_files: bool,
        pub no_ignore_global: bool,
        pub no_ignore_parent: bool,
        pub no_ignore_vcs: bool,
        pub one_file_system: bool,
        pub glob_case_insensitive: bool,
        /// CLI glob rules retain their order across -g and --iglob.
        pub glob_rules: Vec<RgGlob>,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct RgGlob {
        pub pattern: String,
        pub case_insensitive: bool,
    }

    #[cfg(test)]
    mod selection_tests {
        use super::*;

        #[test]
        fn query_modes_reject_each_others_selection_contract() {
            let indexed = ContextOptions {
                hidden: true,
                ..Default::default()
            };
            assert!(indexed.validate_file_selection().is_err());
            let rg = ContextOptions {
                rg: true,
                filter: QueryFilter {
                    globs: vec!["*.rs".into()],
                    ..Default::default()
                },
                ..Default::default()
            };
            assert!(rg.validate_file_selection().is_err());
            let indexed = ContextOptions {
                filter: rg.filter,
                ..Default::default()
            };
            assert!(indexed.validate_file_selection().is_ok());

            let rg_time_filter = RgOptions {
                modified_after_epoch_ms: Some(0),
                ..Default::default()
            };
            let indexed = ContextOptions {
                rg_options: rg_time_filter.clone(),
                ..Default::default()
            };
            assert!(indexed.validate_file_selection().is_err());
            let rg = ContextOptions {
                rg: true,
                rg_options: rg_time_filter,
                ..Default::default()
            };
            assert!(rg.validate_file_selection().is_ok());
        }

        #[test]
        fn query_filter_accepts_partial_fields_and_rejects_nested_or_scan_fields() {
            let filter: QueryFilter = serde_json::from_str(
                r#"{"included_formats":["rust"],"modified_after_epoch_ms":0}"#,
            )
            .expect("partial query filter");
            assert_eq!(filter.included_formats, vec![FileFormat::Rust]);
            assert_eq!(filter.modified_after_epoch_ms, Some(0));
            assert!(filter.globs.is_empty());
            for value in [r#"{"files":{}}"#, r#"{"hidden":true}"#] {
                assert!(serde_json::from_str::<QueryFilter>(value).is_err());
            }
        }
    }
