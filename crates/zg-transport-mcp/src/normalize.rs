//! Validation and normalization of tool inputs into engine requests.

use std::path::{Component, Path, PathBuf};

use crate::inputs::*;

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use zg_engine::api::context::rg_args::{ParsedRgArgs, parse_rg_args};
use zg_engine::api::paths::output_path;
use zg_engine::api::{
    context::{
        ContextOptions,
        options::{
            ContextRoute, ContextRouteMode, FileCategory, FileFormat, QueryFilter, RefreshPolicy,
        },
    },
    index::{
        IndexOptions,
        options::{Device, EmbeddingModelSpec, GlobRule, ScanRulesUpdate},
    },
    info::InfoOptions,
};

pub(crate) fn normalize_index_globs(
    input: Option<GlobListInput>,
    insensitive: Option<PathListInput>,
) -> Result<ScanRulesUpdate, String> {
    let complete_globs = matches!(&input, Some(GlobListInput::Rules(_)));
    let (globs, sensitive_globs, insensitive_globs) = if complete_globs {
        (normalize_globs(input, insensitive)?, None, None)
    } else {
        (
            None,
            normalize_globs(input, None)?,
            normalize_globs(None, insensitive)?,
        )
    };
    if globs.as_ref().map_or(0, Vec::len)
        + sensitive_globs.as_ref().map_or(0, Vec::len)
        + insensitive_globs.as_ref().map_or(0, Vec::len)
        > MAX_PATH_FILTERS
    {
        return Err(format!("globs accepts at most {MAX_PATH_FILTERS} values"));
    }
    Ok(ScanRulesUpdate {
        globs,
        sensitive_globs,
        insensitive_globs,
        ..Default::default()
    })
}

pub(crate) fn normalize_globs(
    input: Option<GlobListInput>,
    insensitive: Option<PathListInput>,
) -> Result<Option<Vec<GlobRule>>, String> {
    let input = input
        .map(|input| {
            Ok::<_, String>(match input {
                GlobListInput::One(pattern) => {
                    normalize_path_list(Some(PathListInput::One(pattern)), "globs")?
                        .into_iter()
                        .map(|pattern| GlobInput {
                            pattern,
                            case_insensitive: false,
                        })
                        .collect()
                }
                GlobListInput::Strings(patterns) => {
                    normalize_path_list(Some(PathListInput::Many(patterns)), "globs")?
                        .into_iter()
                        .map(|pattern| GlobInput {
                            pattern,
                            case_insensitive: false,
                        })
                        .collect()
                }
                GlobListInput::Rules(rules) => rules,
            })
        })
        .transpose()?;
    let input = if let Some(insensitive) = insensitive {
        let mut rules = input.unwrap_or_default();
        rules.extend(
            normalize_path_list(Some(insensitive), "insensitiveGlobs")?
                .into_iter()
                .map(|pattern| GlobInput {
                    pattern,
                    case_insensitive: true,
                }),
        );
        Some(rules)
    } else {
        input
    };
    input
        .map(|rules| {
            if rules.len() > MAX_PATH_FILTERS {
                return Err(format!("globs accepts at most {MAX_PATH_FILTERS} values"));
            }
            for rule in &rules {
                validate_text("glob pattern", &rule.pattern, 1, MAX_PATH_CHARS)?;
            }
            Ok(rules.into_iter().map(Into::into).collect())
        })
        .transpose()
}

pub(crate) fn normalize_types(
    input: Option<PathListInput>,
    field: &str,
) -> Result<Vec<String>, String> {
    let mut builder = ignore::types::TypesBuilder::new();
    builder.add_defaults();
    let definitions = builder.definitions();
    let values: Vec<_> = normalize_path_list(input, field)?
        .into_iter()
        .map(|value| {
            let name = value.to_lowercase();
            if definitions
                .iter()
                .any(|definition| definition.name() == name)
            {
                return name;
            }
            match name.trim_start_matches('.') {
                "bash" | "zsh" => "sh",
                "cjs" | "jsx" | "mjs" => "js",
                "cp" | "cc" | "cxx" => "cpp",
                "hpp" | "hxx" | "hh" => "h",
                "markdown" | "mdx" => "md",
                "pyi" => "py",
                "rb" => "ruby",
                "rs" => "rust",
                "tsx" => "ts",
                "yml" => "yaml",
                "cpp" | "h" | "js" | "py" | "ts" => name.trim_start_matches('.'),
                _ => &name,
            }
            .to_owned()
        })
        .collect();
    for value in &values {
        builder.select(value);
    }
    builder.build().map_err(|error| error.to_string())?;
    Ok(values)
}

pub(crate) fn normalize_formats(
    input: Option<PathListInput>,
    field: &str,
) -> Result<Option<Vec<FileFormat>>, String> {
    normalize_filter_names(input, field, FileFormat::parse)
}

pub(crate) fn normalize_categories(
    input: Option<PathListInput>,
    field: &str,
) -> Result<Option<Vec<FileCategory>>, String> {
    normalize_filter_names(input, field, FileCategory::parse)
}

pub(crate) fn normalize_filter_names<T>(
    input: Option<PathListInput>,
    field: &str,
    parse: fn(&str) -> Option<T>,
) -> Result<Option<Vec<T>>, String> {
    input
        .map(|input| {
            let values = match input {
                PathListInput::One(value) => vec![value],
                PathListInput::Many(values) => values,
            };
            if values.len() > MAX_PATH_FILTERS {
                return Err(format!("{field} accepts at most {MAX_PATH_FILTERS} values"));
            }
            values
                .into_iter()
                .map(|value| {
                    validate_text(field, &value, 1, MAX_PATH_CHARS)?;
                    parse(&value).ok_or_else(|| format!("unknown {field} value {value:?}"))
                })
                .collect()
        })
        .transpose()
}

impl SearchInput {
    pub(crate) fn into_request(self) -> Result<ContextOptions, String> {
        let root = absolute_root(&self.root)?;
        if self
            .limit
            .is_some_and(|limit| limit == 0 || limit > MAX_SEARCH_LIMIT)
        {
            return Err(format!("limit must be between 1 and {MAX_SEARCH_LIMIT}"));
        }
        if self.embedding_concurrency == Some(0) {
            return Err("embeddingConcurrency must be greater than zero".to_owned());
        }
        if self.symbol_types.len() > 7 {
            return Err("symbolTypes accepts at most 7 values".to_owned());
        }

        let mut queries = normalize_optional_one(self.query, "query")?;
        queries.extend(normalize_query_list(self.queries, "queries")?);
        let fts = normalize_query_list(self.fts, "fts")?;
        let vector = normalize_query_list(self.vector, "vector")?;
        if queries.is_empty() && fts.is_empty() && vector.is_empty() {
            return Err("zvec_grep_search requires query, queries, fts, or vector".to_owned());
        }

        let routes = fts
            .into_iter()
            .map(|query| ContextRoute {
                mode: ContextRouteMode::Fts,
                query,
            })
            .chain(vector.into_iter().map(|query| ContextRoute {
                mode: ContextRouteMode::Vector,
                query,
            }))
            .collect();
        let auto_update =
            self.auto_update || matches!(self.freshness, FreshnessInput::WaitForFresh);

        let request = ContextOptions {
            query: None,
            root: Some(root.clone()),
            queries,
            routes,
            fuse: self.fuse.unwrap_or(false),
            limit: self.limit,
            auto_update,
            refresh: Some(if matches!(self.freshness, FreshnessInput::WaitForFresh) {
                RefreshPolicy::Wait
            } else if self.auto_update {
                RefreshPolicy::Background
            } else {
                RefreshPolicy::Off
            }),
            trace: self.trace.unwrap_or(false),
            prefer_symbol: self.prefer_symbol.unwrap_or(false),
            filter: QueryFilter {
                file_types: normalize_types(self.file_types, "fileTypes")?,
                excluded_file_types: normalize_types(
                    self.excluded_file_types,
                    "excludedFileTypes",
                )?,
                globs: normalize_globs(self.globs, self.insensitive_globs)?.unwrap_or_default(),
                included_formats: normalize_formats(self.included_formats, "includedFormats")?
                    .unwrap_or_default(),
                excluded_formats: normalize_formats(self.excluded_formats, "excludedFormats")?
                    .unwrap_or_default(),
                categories: normalize_categories(self.categories, "categories")?
                    .unwrap_or_default(),
                excluded_categories: normalize_categories(
                    self.excluded_categories,
                    "excludedCategories",
                )?
                .unwrap_or_default(),
                modified_after_epoch_ms: parse_optional_time(self.modified_after, "modifiedAfter")?,
                modified_before_epoch_ms: parse_optional_time(
                    self.modified_before,
                    "modifiedBefore",
                )?,
                symbol_types: self.symbol_types.into_iter().map(Into::into).collect(),
            },
            embedding_concurrency: self.embedding_concurrency,
            ..ContextOptions::default()
        };
        if request
            .filter
            .modified_after_epoch_ms
            .zip(request.filter.modified_before_epoch_ms)
            .is_some_and(|(after, before)| after > before)
        {
            return Err("modifiedAfter must not be later than modifiedBefore".to_owned());
        }
        Ok(request)
    }
}

impl From<DeviceInput> for Device {
    fn from(value: DeviceInput) -> Self {
        match value {
            DeviceInput::Auto => Self::Auto,
            DeviceInput::Cpu => Self::Cpu,
            DeviceInput::Metal => Self::Metal,
            DeviceInput::Vulkan => Self::Vulkan,
            DeviceInput::Cuda => Self::Cuda,
        }
    }
}

impl IndexInput {
    pub(crate) fn into_request(self) -> Result<IndexToolRequest, String> {
        let root = absolute_root(&self.root)?;
        if self.drop.unwrap_or(false) {
            if self.has_index_options() {
                return Err(
                    "drop: true cannot be combined with indexing, model, filter, wait, or debug options"
                        .to_owned(),
                );
            }
            return Ok(IndexToolRequest::Drop(InfoOptions {
                root: Some(root),
                include_status: false,
            }));
        }
        if let Some(api_key) = &self.api_key {
            validate_text("apiKey", api_key, 1, 8_192)?;
        }
        if self.embedding_concurrency == Some(0) {
            return Err("embeddingConcurrency must be greater than zero".to_owned());
        }
        if let Some(endpoint) = &self.endpoint {
            validate_text("endpoint", endpoint, 1, 2_048)?;
            let valid = endpoint.parse::<http::Uri>().is_ok_and(|uri| {
                matches!(uri.scheme_str(), Some("http" | "https")) && uri.authority().is_some()
            });
            if !valid {
                return Err("endpoint must be an absolute HTTP(S) URL".to_owned());
            }
        }

        let glob_update = normalize_index_globs(self.globs, self.insensitive_globs)?;
        let scan = ScanRulesUpdate {
            included_formats: normalize_formats(self.included_formats, "includedFormats")?,
            excluded_formats: normalize_formats(self.excluded_formats, "excludedFormats")?,
            include_hidden: self.include_hidden,
            use_default_ignores: self.use_default_ignores,
            nested_git: self.nested_git,
            ignore_files: self
                .ignore_files
                .map(|paths| {
                    normalize_path_list(Some(paths), "ignoreFiles")
                        .map(|paths| paths.into_iter().map(PathBuf::from).collect())
                })
                .transpose()?,
            max_depth: self.max_depth,
            max_file_size_bytes: self.max_file_size_bytes,
            follow_symlinks: self.follow_symlinks,
            ..glob_update
        };
        if let Some(paths) = &scan.ignore_files {
            validate_scoped_paths(&root, paths, "ignore file")?;
        }
        let embedding = if let Some(reference) = self.embedding {
            let reference = reference.trim().to_owned();
            validate_text("embedding", &reference, 1, 256)?;
            Some(EmbeddingModelSpec {
                reference,
                revision: None,
                cache_dir: None,
                endpoint: self.endpoint.clone(),
                device: self.device.map_or(Device::Auto, Into::into),
            })
        } else {
            None
        };
        Ok(IndexToolRequest::Index {
            options: Box::new(IndexOptions {
                root: Some(root),
                rebuild: self.rebuild.unwrap_or(false),
                reset_paths: self.reset_paths.unwrap_or(false),
                scan,
                embedding,
                endpoint: self.endpoint,
                device: self.device.map(Into::into),
                api_key: self.api_key,
                embedding_concurrency: self.embedding_concurrency,
                ..IndexOptions::default()
            }),
            wait: self.wait.unwrap_or(false),
            debug: self.debug.unwrap_or(false),
        })
    }

    pub(crate) fn has_index_options(&self) -> bool {
        self.api_key.is_some()
            || self.device.is_some()
            || self.endpoint.is_some()
            || self.embedding.is_some()
            || self.rebuild.is_some()
            || self.reset_paths.is_some()
            || self.included_formats.is_some()
            || self.excluded_formats.is_some()
            || self.globs.is_some()
            || self.insensitive_globs.is_some()
            || self.include_hidden.is_some()
            || self.use_default_ignores.is_some()
            || self.nested_git.is_some()
            || self.ignore_files.is_some()
            || self.max_depth.is_some()
            || self.max_file_size_bytes.is_some()
            || self.follow_symlinks.is_some()
            || self.embedding_concurrency.is_some()
            || self.debug.is_some()
            || self.wait.is_some()
    }
}

impl RgInput {
    pub(crate) fn into_request(self) -> Result<ParsedRgArgs, String> {
        let root = absolute_root(&self.root)?;
        validate_text("command", &self.command, 1, MAX_QUERY_CHARS)?;
        let (args, limit) = parse_rg_command(&self.command)?;
        let mut parsed = parse_rg_args(&args, true).map_err(|error| error.to_string())?;
        let request = &mut parsed.request;
        if request.follow {
            return Err(
                "rg command option \"--follow\" (-L) is not supported by the MCP tool".to_owned(),
            );
        }
        request.limit = limit;
        validate_scoped_paths(&root, &request.rg_paths, "search path")?;
        if !parsed.files {
            validate_scoped_paths(&root, &request.rg_options.pattern_files, "pattern file")?;
        }
        validate_scoped_paths(&root, &request.ignore_files, "ignore file")?;
        request.root = Some(root);
        Ok(parsed)
    }
}

mod commands;
pub(crate) use commands::*;
