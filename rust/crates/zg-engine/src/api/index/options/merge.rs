//! IndexOptions merge helpers (extracted from options.rs).

use super::*;

pub(super) fn has_selection_update(options: &IndexOptions) -> bool {
    options.reset_paths || options.scan != ScanRulesUpdate::default()
}

pub(super) fn change_path(change: &WorkspaceChange) -> Option<&Path> {
    match change {
        WorkspaceChange::Upsert(path)
        | WorkspaceChange::Delete(path)
        | WorkspaceChange::RescanDirectory(path)
        | WorkspaceChange::DeletePrefix(path) => Some(path),
        WorkspaceChange::Rescan => None,
    }
}

pub(super) fn merge_runtime_options(current: &mut IndexOptions, incoming: &mut IndexOptions) {
    let destination_changed = incoming
        .embedding
        .as_ref()
        .is_some_and(|model| current.embedding.as_ref() != Some(model))
        || incoming
            .endpoint
            .as_ref()
            .is_some_and(|endpoint| current.endpoint.as_ref() != Some(endpoint));
    if destination_changed {
        current.allow_remote = incoming.allow_remote;
        current.authorized_remote.clear();
        current.api_key = None;
        current.runtime_api_key = None;
        current.endpoint = None;
    }
    // A later saved setting replaces an earlier operation's temporary override.
    // Incoming temporary values are merged below and still win within that request.
    if incoming.api_key.is_some() {
        current.runtime_api_key = None;
    }
    if incoming.device.is_some()
        || (current.device.is_none()
            && incoming
                .embedding
                .as_ref()
                .is_some_and(|model| model.device != Device::Auto))
    {
        current.runtime_device = None;
    }
    if incoming.model_cache.is_some()
        || (current.model_cache.is_none()
            && incoming
                .embedding
                .as_ref()
                .is_some_and(|model| model.cache_dir.is_some()))
    {
        current.runtime_model_cache = None;
    }
    // Runtime/model settings are explicit updates too. A filter-only request
    // must not erase the model or credentials of an already queued manual job.
    merge_update(&mut current.root, incoming.root.take());
    merge_update(&mut current.embedding, incoming.embedding.take());
    merge_update(&mut current.api_key, incoming.api_key.take());
    merge_update(
        &mut current.runtime_api_key,
        incoming.runtime_api_key.take(),
    );
    merge_update(&mut current.endpoint, incoming.endpoint.take());
    merge_update(&mut current.device, incoming.device.take());
    merge_update(&mut current.runtime_device, incoming.runtime_device.take());
    merge_update(&mut current.model_cache, incoming.model_cache.take());
    merge_update(
        &mut current.runtime_model_cache,
        incoming.runtime_model_cache.take(),
    );
    merge_update(
        &mut current.lock_timeout_ms,
        incoming.lock_timeout_ms.take(),
    );
    merge_update(
        &mut current.embedding_concurrency,
        incoming.embedding_concurrency.take(),
    );
    merge_update(&mut current.signal, incoming.signal.take());
    merge_update(&mut current.on_progress, incoming.on_progress.take());
    // Consent is scoped to this coalesced job. Runtime watch templates clear it.
    current.allow_remote |= incoming.allow_remote;
    for target in incoming.authorized_remote.drain(..) {
        if !current.authorized_remote.contains(&target) {
            current.authorized_remote.push(target);
        }
    }
}

pub(super) fn merge_update<T>(current: &mut Option<T>, incoming: Option<T>) {
    if incoming.is_some() {
        *current = incoming;
    }
}

    pub use crate::domain::{ContentKind, FileFormat, GlobRule, ScanRules};

    /// Changes to filesystem scanning. `null` clears an optional limit.
    #[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct ScanRulesUpdate {
        /// Replaces included filename formats; empty means no inclusion restriction.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub included_formats: Option<Vec<FileFormat>>,
        /// Replaces excluded filename formats, which take precedence over inclusions.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub excluded_formats: Option<Vec<FileFormat>>,
        /// Replaces the complete ordered list, including both case categories.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub globs: Option<Vec<GlobRule>>,
        /// Replaces only case-sensitive rules when supplied separately.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sensitive_globs: Option<Vec<GlobRule>>,
        /// Replaces only case-insensitive rules when supplied separately.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub insensitive_globs: Option<Vec<GlobRule>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub include_hidden: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub use_default_ignores: Option<bool>,
        /// Whether indexing may descend into nested Git repositories and submodules.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub nested_git: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub ignore_files: Option<Vec<PathBuf>>,
        #[serde(
            skip_serializing_if = "Option::is_none",
            deserialize_with = "deserialize_optional_update"
        )]
        pub max_depth: Option<Option<usize>>,
        #[serde(
            skip_serializing_if = "Option::is_none",
            deserialize_with = "deserialize_optional_update"
        )]
        pub max_file_size_bytes: Option<Option<u64>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub follow_symlinks: Option<bool>,
    }

    impl ScanRulesUpdate {
        /// Prepare requested ignore paths against the already resolved source root.
        /// Saved paths are inherited separately to preserve internal and external entries.
        pub(crate) fn normalize_ignore_paths(&mut self, root: &Path) -> crate::EngineResult<()> {
            let Some(paths) = &mut self.ignore_files else {
                return Ok(());
            };
            *paths = paths
                .iter()
                .map(|path| {
                    let path = root.join(path);
                    if let Ok(relative) = path.strip_prefix(root)
                        && crate::domain::SourcePath::new(relative).is_ok()
                    {
                        return Ok(relative.to_path_buf());
                    }
                    let file_name = path.file_name().ok_or_else(|| {
                        crate::EngineError::invalid_argument(format!(
                            "ignore file path must name a file: {}",
                            path.display(),
                        ))
                    })?;
                    // Keep the file alias so changing its symlink remains observable.
                    let absolute =
                        match fs::canonicalize(path.parent().expect("absolute ignore file parent"))
                        {
                            Ok(parent) => parent.join(file_name),
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => path,
                            Err(error) => {
                                return Err(crate::EngineError::from_io(
                                    "resolve ignore file path",
                                    &error,
                                ));
                            }
                        };
                    Ok(absolute
                        .strip_prefix(root)
                        .map_or_else(|_| absolute.clone(), Path::to_path_buf))
                })
                .collect::<crate::EngineResult<_>>()?;
            Ok(())
        }

        /// Returns new rules with only the supplied fields changed.
        ///
        /// # Errors
        /// Returns an error if an ignore path is not a normalized relative path
        /// or a Unicode absolute path.
        pub fn apply(&self, current: &ScanRules) -> crate::EngineResult<ScanRules> {
            let mut globs = self
                .globs
                .clone()
                .unwrap_or_else(|| current.globs().to_vec());
            if self.sensitive_globs.is_some() || self.insensitive_globs.is_some() {
                let mut rules = self.sensitive_globs.clone().unwrap_or_else(|| {
                    globs
                        .iter()
                        .filter(|rule| !rule.case_insensitive)
                        .cloned()
                        .collect()
                });
                rules.extend(self.insensitive_globs.clone().unwrap_or_else(|| {
                    globs
                        .iter()
                        .filter(|rule| rule.case_insensitive)
                        .cloned()
                        .collect()
                }));
                globs = rules;
            }
            let mut scan = ScanRules::new(
                globs,
                self.included_formats
                    .clone()
                    .unwrap_or_else(|| current.included_formats().to_vec()),
                self.excluded_formats
                    .clone()
                    .unwrap_or_else(|| current.excluded_formats().to_vec()),
                self.include_hidden
                    .unwrap_or_else(|| current.include_hidden()),
                self.follow_symlinks
                    .unwrap_or_else(|| current.follow_symlinks()),
                self.max_depth.unwrap_or_else(|| current.max_depth()),
                self.max_file_size_bytes
                    .unwrap_or_else(|| current.max_file_size_bytes()),
                self.use_default_ignores
                    .unwrap_or_else(|| current.use_default_ignores()),
                self.ignore_files.clone().unwrap_or_default(),
                self.nested_git.unwrap_or_else(|| current.nested_git()),
            )?;
            if self.ignore_files.is_none() {
                scan.inherit_ignore_files(current);
            }
            Ok(scan)
        }
    }

    /// Distinguishes an omitted update from an explicit JSON null.
    ///
    /// # Errors
    ///
    /// Returns the deserializer error for a value of the wrong type.
    pub fn deserialize_optional_update<'de, D, T>(
        deserializer: D,
    ) -> Result<Option<Option<T>>, D::Error>
    where
        D: serde::Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Option::<T>::deserialize(deserializer).map(Some)
    }

    /// A normalized filesystem change relative to the workspace root. One
    /// definition, owned by `zg-host-native` (which already carries the
    /// serde shape), re-exported here instead of a mirrored copy.
    pub use zg_host_native::WorkspaceChange;

    pub use crate::domain::model::Device;

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct EmbeddingModelSpec {
        pub reference: String,
        pub revision: Option<String>,
        pub cache_dir: Option<PathBuf>,
        pub endpoint: Option<String>,
        pub device: Device,
    }

    #[cfg(test)]
    mod selection_update_tests {
        use super::*;

        #[test]
        fn unrelated_updates_preserve_ignore_paths() {
            let directory = tempfile::tempdir().expect("workspace");
            let root = directory.path().canonicalize().expect("source root");
            let external = root.join("external.ignore");
            let foreign = if cfg!(windows) {
                "/other/rules.ignore"
            } else {
                r"C:\other\rules.ignore"
            };
            let paths = serde_json::json!([
                {"location": "workspace", "path": {"components": ["local.ignore"]}},
                {"location": "external", "path": foreign},
                {"location": "external", "path": external},
                {"location": "workspace", "path": {"components": ["last.ignore"]}}
            ]);
            let scan: ScanRules =
                serde_json::from_value(serde_json::json!({"ignore_files": paths}))
                    .expect("read saved paths");
            let expected = vec![
                root.join("local.ignore"),
                external,
                root.join("last.ignore"),
            ];
            assert_eq!(scan.resolve_ignore_files(&root), expected);
            assert_eq!(
                serde_json::to_value(&scan).expect("saved rules")["ignore_files"],
                paths
            );
            let updated = ScanRulesUpdate {
                include_hidden: Some(true),
                ..Default::default()
            }
            .apply(&scan)
            .expect("update hidden files");
            assert_eq!(updated.resolve_ignore_files(&root), expected);
            assert_eq!(
                serde_json::to_value(&updated).expect("updated rules")["ignore_files"],
                paths
            );
        }

        #[cfg(unix)]
        #[test]
        fn internal_ignore_paths_preserve_file_aliases() {
            use std::os::unix::fs::symlink;

            let directory = tempfile::tempdir().expect("source");
            let root = fs::canonicalize(directory.path()).expect("root");
            let first = root.join("first.ignore");
            let second = root.join("second.ignore");
            fs::write(&first, "first\n").expect("first rules");
            fs::write(&second, "second\n").expect("second rules");
            let alias = root.join("rules.ignore");
            symlink(&first, &alias).expect("file alias");
            let mut update = ScanRulesUpdate {
                ignore_files: Some(vec![alias.clone()]),
                ..Default::default()
            };
            update.normalize_ignore_paths(&root).expect("relative path");
            let scan = update.apply(&ScanRules::default()).expect("scan rules");
            let saved = serde_json::to_string(&scan).expect("save path");
            let restored: ScanRules = serde_json::from_str(&saved).expect("read path");
            fs::remove_file(&alias).expect("remove alias");
            symlink(&second, &alias).expect("replace alias");
            let paths = restored.resolve_ignore_files(&root);
            assert_eq!(
                fs::read_to_string(&paths[0]).expect("read selected alias"),
                "second\n"
            );
        }

        #[cfg(unix)]
        #[test]
        fn internal_ignore_paths_preserve_non_unicode_names() {
            use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

            let directory = tempfile::tempdir().expect("source");
            let root = fs::canonicalize(directory.path()).expect("root");
            let relative = Path::new("config").join(OsStr::from_bytes(b"rules-\xff.ignore"));
            let mut update = ScanRulesUpdate {
                ignore_files: Some(vec![root.join(&relative)]),
                ..Default::default()
            };
            update.normalize_ignore_paths(&root).expect("relative path");
            let scan = update.apply(&ScanRules::default()).expect("scan rules");
            assert_eq!(scan.ignore_files().next(), Some(relative.as_path()));
            let saved = serde_json::to_string(&scan).expect("save native path");
            let restored: ScanRules = serde_json::from_str(&saved).expect("read native path");
            assert_eq!(restored, scan);
        }

        #[test]
        fn complete_glob_updates_replace_old_rules_and_preserve_order() {
            let scan = ScanRulesUpdate {
                globs: Some(vec![GlobRule {
                    pattern: "!secret/**".to_owned(),
                    case_insensitive: true,
                }]),
                ..Default::default()
            }
            .apply(&ScanRules::default())
            .expect("initial rules");
            let replacement = vec![GlobRule::from("secret/**")];
            let scan = ScanRulesUpdate {
                globs: Some(replacement.clone()),
                ..Default::default()
            }
            .apply(&scan)
            .expect("replacement rules");
            assert_eq!(scan.globs(), replacement);
            let scan = ScanRulesUpdate {
                globs: Some(Vec::new()),
                ..Default::default()
            }
            .apply(&scan)
            .expect("clear rules");
            assert!(scan.globs().is_empty());
        }

        #[test]
        fn updates_preserve_omission_and_apply_false_empty_zero_and_null() {
            let defaults: ScanRules = serde_json::from_str("{}").expect("default rules");
            assert_eq!(defaults, ScanRules::default());
            let initial = ScanRulesUpdate {
                globs: Some(vec!["*.rs".into()]),
                include_hidden: Some(true),
                max_depth: Some(Some(3)),
                ..Default::default()
            }
            .apply(&defaults)
            .expect("initial rules");
            let update: ScanRulesUpdate = serde_json::from_str(
                r#"{"include_hidden":false,"nested_git":false,"use_default_ignores":false,"max_depth":null}"#,
            ).expect("valid test fixture");
            assert_eq!(update.max_depth, Some(None));
            assert_eq!(update.follow_symlinks, None);
            let scan = update.apply(&initial).expect("updated rules");
            assert!(!scan.include_hidden());
            assert!(!scan.nested_git());
            assert!(!scan.use_default_ignores());
            assert_eq!(scan.max_depth(), None);
            assert!(initial.include_hidden());
            assert!(initial.use_default_ignores());
            assert_eq!(initial.max_depth(), Some(3));
            let unchanged = ScanRulesUpdate::default()
                .apply(&scan)
                .expect("unchanged rules");
            assert_eq!(unchanged, scan, "omission preserves configured values");
            assert_eq!(scan.globs(), [GlobRule::from("*.rs")]);
            assert_eq!(
                serde_json::to_value(&update).expect("valid test fixture")["max_depth"],
                serde_json::Value::Null
            );
            assert!(
                serde_json::to_value(ScanRulesUpdate::default())
                    .expect("valid test fixture")
                    .get("max_depth")
                    .is_none()
            );
            let zero_limit = ScanRulesUpdate {
                globs: Some(Vec::new()),
                max_file_size_bytes: Some(Some(0)),
                ..Default::default()
            }
            .apply(&scan)
            .expect("zero size limit");
            assert_eq!(zero_limit.max_file_size_bytes(), Some(0));
            let saved = serde_json::to_value(&zero_limit).expect("serialize zero limit");
            assert_eq!(
                serde_json::from_value::<ScanRules>(saved).expect("read zero limit"),
                zero_limit
            );
            let update: ScanRulesUpdate =
                serde_json::from_str(r#"{"globs":[]}"#).expect("valid test fixture");
            let scan = update.apply(&scan).expect("clear rules");
            assert!(scan.globs().is_empty());
        }

        #[test]
        fn format_updates_preserve_replace_and_clear_saved_rules() {
            let update: ScanRulesUpdate = serde_json::from_str(
                r#"{"included_formats":["cpp","rust"],"excluded_formats":["c"]}"#,
            )
            .expect("format update");
            let initial = update.apply(&ScanRules::default()).expect("format rules");
            let saved = serde_json::to_value(&initial).expect("saved rules");
            assert_eq!(
                saved["included_formats"],
                serde_json::json!(["cpp", "rust"])
            );
            assert_eq!(saved["excluded_formats"], serde_json::json!(["c"]));
            let restored: ScanRules = serde_json::from_value(saved).expect("restored rules");
            assert_eq!(restored, initial);
            assert_eq!(
                ScanRulesUpdate::default()
                    .apply(&restored)
                    .expect("no update"),
                initial
            );
            let replaced = ScanRulesUpdate {
                included_formats: Some(vec![FileFormat::Python]),
                ..Default::default()
            }
            .apply(&restored)
            .expect("replacement");
            assert_eq!(replaced.included_formats(), [FileFormat::Python]);
            assert_eq!(replaced.excluded_formats(), [FileFormat::C]);
            let cleared = ScanRulesUpdate {
                included_formats: Some(Vec::new()),
                excluded_formats: Some(Vec::new()),
                ..Default::default()
            }
            .apply(&replaced)
            .expect("clear restrictions");
            assert_eq!(cleared, ScanRules::default());
            for field in ["included_formats", "excluded_formats"] {
                let mut invalid = serde_json::json!({});
                invalid[field] = serde_json::json!(["unsupported-format"]);
                assert!(serde_json::from_value::<ScanRulesUpdate>(invalid.clone()).is_err());
                assert!(serde_json::from_value::<ScanRules>(invalid).is_err());
            }
        }

        #[test]
        fn query_constraints_are_not_accepted_as_scan_updates() {
            for field in [
                "file_types",
                "excluded_file_types",
                "categories",
                "excluded_categories",
                "modified_after_epoch_ms",
                "modified_before_epoch_ms",
            ] {
                let mut value = serde_json::json!({});
                value[field] = serde_json::json!([]);
                assert!(serde_json::from_value::<ScanRulesUpdate>(value).is_err());
            }
        }
    }

