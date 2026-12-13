//! Validation and normalization of tool inputs into engine requests.

use std::path::{Component, Path, PathBuf};

use crate::{inputs::*, toolset::*};

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use zg_cli::{ParsedRgArgs, output_path, parse_rg_args};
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

pub(crate) fn absolute_root(value: &str) -> Result<PathBuf, String> {
    validate_text("root", value, 1, MAX_PATH_CHARS)?;
    let root = PathBuf::from(value.trim());
    if !root.is_absolute() {
        return Err("root must be an absolute path".to_owned());
    }
    if root
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err("root must not contain parent-directory components".to_owned());
    }
    Ok(root)
}

pub(crate) fn validate_scoped_paths(
    root: &Path,
    paths: &[PathBuf],
    kind: &str,
) -> Result<(), String> {
    for path in paths {
        if path
            .components()
            .any(|component| component == Component::ParentDir)
        {
            return Err(format!(
                "{kind} {} escapes the workspace root",
                output_path(path).display()
            ));
        }
        if path.is_absolute() && !path.starts_with(root) {
            return Err(format!(
                "{kind} {} is outside the workspace root",
                output_path(path).display()
            ));
        }
    }
    Ok(())
}

pub(crate) fn parse_rg_command(command: &str) -> Result<(Vec<String>, Option<usize>), String> {
    let mut tokens = scan_rg_command(command)?;
    let mut limit = None;
    if let Some(pipe) = tokens.iter().rposition(|token| token == "|") {
        limit = Some(parse_head_limit(&tokens[pipe + 1..])?);
        tokens.truncate(pipe);
    }
    if tokens.ends_with(&["2".to_owned(), ">".to_owned(), "/dev/null".to_owned()]) {
        tokens.truncate(tokens.len() - 3);
    }
    if let Some(operator) = tokens
        .iter()
        .find(|token| matches!(token.as_str(), "|" | ">"))
    {
        return Err(format!(
            "rg command does not support shell operator {operator:?}"
        ));
    }
    if tokens.first().map(String::as_str) != Some("rg") {
        return Err("rg command must start with \"rg\"".to_owned());
    }
    if tokens.len() == 1 {
        return Err("rg command requires a pattern".to_owned());
    }
    Ok((tokens.split_off(1), limit))
}

pub(crate) fn scan_rg_command(command: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut token_started = false;
    let mut quote = None;
    let mut escaping = false;
    let mut characters = command.chars().peekable();

    while let Some(character) = characters.next() {
        if character == '\0' {
            return Err("rg command cannot contain NUL characters".to_owned());
        }
        if matches!(character, '\n' | '\r') {
            return Err("rg command must be a single command on one line".to_owned());
        }
        if escaping {
            token.push(character);
            token_started = true;
            escaping = false;
            continue;
        }
        if quote == Some('\'') {
            if character == '\'' {
                quote = None;
            } else {
                token.push(character);
            }
            token_started = true;
            continue;
        }
        if quote == Some('"') {
            if character == '"' {
                quote = None;
            } else if character == '\\' {
                let Some(next) = characters.peek().copied() else {
                    return Err("rg command ends with an incomplete escape".to_owned());
                };
                if matches!(next, '"' | '\\' | '$' | '`') {
                    token.push(next);
                    characters.next();
                } else {
                    token.push(character);
                }
            } else if character == '`'
                || (character == '$' && matches!(characters.peek(), Some('(' | '{')))
            {
                return Err("rg command does not support shell expansion".to_owned());
            } else {
                token.push(character);
            }
            token_started = true;
            continue;
        }
        if character.is_whitespace() {
            finish_token(&mut tokens, &mut token, &mut token_started);
            continue;
        }
        if matches!(character, '\'' | '"') {
            quote = Some(character);
            token_started = true;
            continue;
        }
        if character == '\\' {
            if cfg!(windows) {
                token.push(character);
            } else {
                escaping = true;
            }
            token_started = true;
            continue;
        }
        if matches!(character, '|' | '>') {
            finish_token(&mut tokens, &mut token, &mut token_started);
            tokens.push(character.to_string());
            continue;
        }
        if matches!(character, '&' | ';' | '<' | '(' | ')') {
            return Err(format!(
                "rg command does not support shell operator {character:?}"
            ));
        }
        if character == '`' || (character == '$' && matches!(characters.peek(), Some('(' | '{'))) {
            return Err("rg command does not support shell expansion".to_owned());
        }
        token.push(character);
        token_started = true;
    }
    if escaping {
        return Err("rg command ends with an incomplete escape".to_owned());
    }
    if let Some(quote) = quote {
        return Err(format!("rg command has an unclosed {quote} quote"));
    }
    finish_token(&mut tokens, &mut token, &mut token_started);
    Ok(tokens)
}

pub(crate) fn finish_token(tokens: &mut Vec<String>, token: &mut String, started: &mut bool) {
    if *started {
        tokens.push(std::mem::take(token));
        *started = false;
    }
}

pub(crate) fn parse_head_limit(tokens: &[String]) -> Result<usize, String> {
    if tokens.first().map(String::as_str) != Some("head") {
        return Err("rg command only supports a trailing | head output bound".to_owned());
    }
    let raw = match tokens {
        [_] => "10",
        [_, value] if value.starts_with('-') => &value[1..],
        [_, option, value] if option == "-n" => value,
        _ => return Err("rg command only supports a trailing | head output bound".to_owned()),
    };
    let limit = raw
        .parse::<usize>()
        .map_err(|_| "rg command head limit must be a positive integer".to_owned())?;
    if limit == 0 {
        return Err("rg command head limit must be a positive integer".to_owned());
    }
    Ok(limit)
}

pub(crate) fn normalize_optional_one(
    value: Option<String>,
    name: &str,
) -> Result<Vec<String>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    validate_text(name, &value, 0, MAX_QUERY_CHARS)?;
    let value = value.trim();
    Ok((!value.is_empty())
        .then(|| value.to_owned())
        .into_iter()
        .collect())
}

pub(crate) fn normalize_query_list(
    value: Option<QueryListInput>,
    name: &str,
) -> Result<Vec<String>, String> {
    let values = value.map_or_else(|| Ok(Vec::new()), |value| value.normalized(name))?;
    for value in &values {
        validate_text(name, value, 0, MAX_QUERY_CHARS)?;
    }
    Ok(values)
}

pub(crate) fn normalize_path_list(
    value: Option<PathListInput>,
    name: &str,
) -> Result<Vec<String>, String> {
    let values = value.map_or_else(|| Ok(Vec::new()), |value| value.normalized(name))?;
    for value in &values {
        validate_text(name, value, 0, MAX_PATH_CHARS)?;
    }
    Ok(values)
}

pub(crate) fn validate_text(name: &str, value: &str, min: usize, max: usize) -> Result<(), String> {
    let length = value.encode_utf16().count();
    if length < min || length > max {
        return Err(format!(
            "{name} must contain between {min} and {max} characters"
        ));
    }
    Ok(())
}

pub(crate) fn parse_optional_time(
    value: Option<TimeInput>,
    name: &str,
) -> Result<Option<u64>, String> {
    value.map(|value| parse_time(value, name)).transpose()
}

pub(crate) fn parse_time(value: TimeInput, name: &str) -> Result<u64, String> {
    if let TimeInput::EpochMillis(value) = value {
        return Ok(value);
    }
    let TimeInput::Text(value) = value else {
        unreachable!();
    };
    validate_text(name, &value, 0, 128)?;
    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        return value
            .parse()
            .map_err(|_| format!("{name} requires a valid epoch millisecond value"));
    }
    if let Ok(value) = DateTime::parse_from_rfc3339(&value) {
        return epoch_millis(value.timestamp_millis(), name);
    }
    if let Ok(value) = DateTime::parse_from_rfc2822(&value) {
        return epoch_millis(value.timestamp_millis(), name);
    }
    if let Ok(date) = NaiveDate::parse_from_str(&value, "%Y-%m-%d") {
        let local = date
            .and_hms_opt(0, 0, 0)
            .and_then(|date_time| {
                Local
                    .from_local_datetime(&date_time)
                    .single()
                    .or_else(|| Local.from_local_datetime(&date_time).earliest())
            })
            .ok_or_else(|| format!("{name} is not a valid local date"))?;
        return epoch_millis(local.timestamp_millis(), name);
    }
    Err(format!(
        "{name} requires an epoch millisecond value or an RFC 3339/RFC 2822/date value"
    ))
}

pub(crate) fn epoch_millis(value: i64, name: &str) -> Result<u64, String> {
    u64::try_from(value).map_err(|_| format!("{name} must not be before the Unix epoch"))
}
