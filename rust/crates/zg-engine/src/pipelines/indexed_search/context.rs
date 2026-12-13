use super::storage::SearchStorage;

use std::{collections::HashSet, env, fs, io::Read, path::Path};

use crate::{
    EngineError,
    api::context::{
        ContextOptions, ContextResult,
        options::{ContextRoute, ContextRouteMode},
        result::{
            ContentRange, ContextContentRole, ContextCoverage, ContextDiagnostics,
            ContextGroupResult, ContextItem, ContextItemKind, ContextItemStatus,
            ContextQueryGroupMatch, ContextQueryGroupRole, ContextSelectionReason, ContextSource,
            ContextWorkspaceIndex, EmptyReason, IndexDiagnostics, IndexQueryGroupDiagnostics,
            IndexRouteDiagnostics, MatchedBy,
        },
    },
    api::evidence::{EvidenceBudget, EvidenceRequest, assemble as assemble_evidence},
    domain::{Content, FileRecord, Range, TextRange, Workspace},
};

use super::pipeline::{
    SearchEmbeddingRuntime, SearchHit, SearchPlan, SearchPlanResult, search_workspace_index,
};

const DEFAULT_CONTEXT_LIMIT: usize = 10;
const DEFAULT_CONTEXT_TOTAL_LIMIT: usize = 30;
const DEFAULT_CONTEXT_PRIORITY_LIMIT: usize = 6;
const CONTEXT_GROUP_RRF_K: f64 = 60.0;

#[derive(Clone, Debug)]
pub(crate) struct NormalizedContextRequest {
    pub display_query: String,
    pub routes: Vec<ContextRoute>,
    pub groups: Vec<NormalizedContextGroup>,
}

#[derive(Clone, Debug)]
pub(crate) struct NormalizedContextGroup {
    pub id: String,
    pub query: String,
    pub role: ContextQueryGroupRole,
    pub routes: Vec<ContextRoute>,
}

pub(crate) fn normalize_context_request(
    options: &ContextOptions,
) -> Result<NormalizedContextRequest, EngineError> {
    let primary_queries = options
        .query
        .iter()
        .chain(&options.queries)
        .filter_map(|query| {
            let query = query.trim();
            (!query.is_empty()).then(|| query.to_owned())
        })
        .collect::<Vec<_>>();
    let routes = options
        .routes
        .iter()
        .enumerate()
        .map(|(index, route)| {
            let query = route.query.trim();
            if query.is_empty() {
                return Err(EngineError::invalid_argument(format!(
                    "context route {index} requires a non-empty query"
                )));
            }
            Ok(ContextRoute {
                mode: route.mode,
                query: query.to_owned(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    if primary_queries.is_empty() && routes.is_empty() {
        return Err(EngineError::invalid_argument(
            "context requires a non-empty query or route",
        ));
    }

    let mut groups = primary_queries
        .iter()
        .enumerate()
        .map(|(index, query)| NormalizedContextGroup {
            id: format!("Q{}", index + 1),
            query: query.clone(),
            role: ContextQueryGroupRole::Primary,
            routes: vec![
                ContextRoute {
                    mode: ContextRouteMode::Fts,
                    query: query.clone(),
                },
                ContextRoute {
                    mode: ContextRouteMode::Vector,
                    query: query.clone(),
                },
            ],
        })
        .collect::<Vec<_>>();
    groups.extend(
        routes
            .iter()
            .enumerate()
            .map(|(index, route)| NormalizedContextGroup {
                id: format!("Q{}", primary_queries.len() + index + 1),
                query: route.query.clone(),
                role: ContextQueryGroupRole::Supplemental,
                routes: vec![route.clone()],
            }),
    );
    let all_routes = groups
        .iter()
        .flat_map(|group| group.routes.iter().cloned())
        .collect::<Vec<_>>();
    let display_query = if primary_queries.is_empty() {
        routes
            .iter()
            .map(|route| route.query.as_str())
            .collect::<Vec<_>>()
            .join(" | ")
    } else {
        primary_queries.join(" | ")
    };

    Ok(NormalizedContextRequest {
        display_query,
        routes: all_routes,
        groups,
    })
}

pub(crate) async fn context_from_index(
    root: &Path,
    workspace: &Workspace,
    storage: &dyn SearchStorage,
    embedding_models: &[&dyn SearchEmbeddingRuntime],
    options: &ContextOptions,
    request: &NormalizedContextRequest,
) -> Result<ContextResult, EngineError> {
    let groups = if options.fuse {
        vec![NormalizedContextGroup {
            id: "Q1".to_owned(),
            query: request.display_query.clone(),
            role: if request
                .groups
                .iter()
                .any(|group| group.role == ContextQueryGroupRole::Primary)
            {
                ContextQueryGroupRole::Primary
            } else {
                ContextQueryGroupRole::Supplemental
            },
            routes: request.routes.clone(),
        }]
    } else {
        request.groups.clone()
    };
    let limit = context_group_limit(options.limit, groups.len());
    let mut searches = Vec::with_capacity(groups.len());
    for group in &groups {
        searches.push(
            search_workspace_index(
                workspace.source_root(),
                SearchPlan {
                    routes: group.routes.clone(),
                    limit: Some(limit),
                    trace: options.trace,
                    prefer_symbol: options.prefer_symbol,
                    filter: options.filter.clone(),
                },
                storage,
                embedding_models,
            )
            .await?,
        );
    }

    build_context_result(root, workspace, request, &groups, searches)
}

#[allow(clippy::too_many_lines)]
fn build_context_result(
    root: &Path,
    workspace: &Workspace,
    request: &NormalizedContextRequest,
    groups: &[NormalizedContextGroup],
    searches: Vec<SearchPlanResult>,
) -> Result<ContextResult, EngineError> {
    let group_items = searches
        .iter()
        .zip(groups)
        .map(|(search, group)| search_plan_to_context_items(search, workspace.source_root(), group))
        .collect::<Result<Vec<_>, _>>()?;
    super::pipeline::dump_stage(
        "context_group_items",
        group_items
            .iter()
            .flatten()
            .map(|item| {
                serde_json::json!({
                    "entity_id": item.entity_id,
                    "fragment_id": item.fragment_id,
                    "path": item.relative_path,
                    "file_sha256": item.file_sha256,
                    "range": format!("{:?}", item.range),
                    "content_range": format!("{:?}", item.content_range),
                    "rank": item.rank,
                    "score": item.score,
                    "query_groups": item.query_groups,
                })
            })
            .collect(),
    );
    let coverage_groups = groups
        .iter()
        .filter(|group| group.role == ContextQueryGroupRole::Primary)
        .map(|group| group.id.clone())
        .collect::<Vec<_>>();
    let flat_items = || group_items.iter().flatten().cloned().collect::<Vec<_>>();
    // Every experiment switch and budget is resolved once here; the select
    // helpers below receive the parsed values instead of re-reading the
    // environment on each call (and, formerly, inside comparators).
    let tuning = SearchTuning::from_env();
    let items = if tuning.coverage_select {
        let item_budget = tuning.item_budget_or(64);
        let byte_budget = tuning.byte_budget_or(24 * 1024);
        let byte_cap = tuning
            .select_byte_cap()
            .unwrap_or(byte_budget)
            .min(byte_budget);
        coverage_budget_select(flat_items(), &request.display_query, item_budget, byte_cap)
    } else if tuning.fragment_select {
        fragment_budget_select(flat_items(), &request.display_query)
    } else if tuning.budget_select {
        rag_budget_select(group_items.iter().flatten().cloned().collect())
    } else {
        select_and_rank_context_items(
            group_items.iter().flatten().cloned().collect(),
            &coverage_groups,
        )
    };
    if let Ok(pack_path) = env::var("ZVEC_RAG_EVIDENCE_PACK_FILE") {
        write_verified_pack(root, &items, &pack_path, &tuning);
    }
    super::pipeline::dump_stage(
        "context_selected",
        items
            .iter()
            .map(|item| {
                serde_json::json!({
                    "entity_id": item.entity_id,
                    "fragment_id": item.fragment_id,
                    "path": item.relative_path,
                    "file_sha256": item.file_sha256,
                    "range": format!("{:?}", item.range),
                    "content_range": format!("{:?}", item.content_range),
                    "rank": item.rank,
                    "score": item.score,
                    "selection_reason": item.selection_reason,
                    "coverage_group": item.coverage_group,
                    "query_groups": item.query_groups,
                    "trace": item.trace,
                })
            })
            .collect(),
    );
    let timings = searches
        .iter()
        .flat_map(|search| search.timings.iter().cloned())
        .collect();
    let hits_returned = items.len();

    Ok(ContextResult {
        freshness: None,
        background_refresh: None,
        indexing: None,
        query: request.display_query.clone(),
        root: root.to_path_buf(),
        source: ContextSource::Index,
        coverage: ContextCoverage::RankedSample,
        workspace_index: Some(ContextWorkspaceIndex {
            root: workspace.source_root().to_path_buf(),
            path: workspace.layout().storage_dir().to_path_buf(),
        }),
        items,
        group_results: groups
            .iter()
            .zip(group_items)
            .map(|(group, items)| ContextGroupResult {
                id: group.id.clone(),
                query: group.query.clone(),
                role: group.role,
                items,
            })
            .collect(),
        diagnostics: ContextDiagnostics {
            empty_reason: (hits_returned == 0).then_some(EmptyReason::NoMatches),
            index: Some(IndexDiagnostics {
                hits_returned,
                query_groups: groups
                    .iter()
                    .map(|group| IndexQueryGroupDiagnostics {
                        id: group.id.clone(),
                        query: group.query.clone(),
                        role: group.role,
                    })
                    .collect(),
                routes: searches
                    .into_iter()
                    .flat_map(|search| search.routes)
                    .map(|route| IndexRouteDiagnostics {
                        id: route.id,
                        mode: route.mode,
                        query: route.query,
                    })
                    .collect(),
            }),
            rg: None,
            structure: None,
            timings,
        },
    })
}

fn context_group_limit(limit: Option<usize>, group_count: usize) -> usize {
    limit.unwrap_or_else(|| {
        let group_count = group_count.max(1);
        if group_count <= 3 {
            DEFAULT_CONTEXT_LIMIT
        } else {
            DEFAULT_CONTEXT_TOTAL_LIMIT.div_ceil(group_count).max(1)
        }
    })
}

fn search_plan_to_context_items(
    result: &SearchPlanResult,
    workspace_root: &Path,
    group: &NormalizedContextGroup,
) -> Result<Vec<ContextItem>, EngineError> {
    result
        .hits
        .iter()
        .map(|hit| {
            let target = context_item_target(hit, workspace_root)?;
            Ok(ContextItem {
                kind: ContextItemKind::IndexedEntity,
                rank: hit.rank,
                absolute_path: workspace_root.join(hit.file.relative_path()),
                relative_path: hit.file.relative_path().to_path_buf(),
                range: hit.entity.source_range().into(),
                excerpt_range: target.excerpt_range,
                content_range: target.content_range,
                match_ranges: Vec::new(),
                content: target.content,
                outline: crate::extraction::code_outline(
                    hit.file.relative_path().as_ref(),
                    hit.entity.content(),
                    hit.entity.metadata(),
                ),
                content_role: Some(target.content_role),
                status: file_freshness_status(workspace_root, &hit.file),
                score: Some(hit.score),
                matched_by: hit.matched_by,
                metadata: hit.entity.metadata().cloned(),
                entity_id: Some(hit.entity.id().as_str().to_owned()),
                fragment_id: hit
                    .evidence
                    .first()
                    .map(|evidence| evidence.fragment.id.as_str().to_owned()),
                file_sha256: hit
                    .file
                    .snapshot()
                    .content_hash
                    .map(|hash| crate::utils::bytes_to_hex(&hash)),
                container: None,
                trace: hit.trace.clone(),
                query_groups: vec![ContextQueryGroupMatch {
                    id: group.id.clone(),
                    query: group.query.clone(),
                    role: group.role,
                    rank: hit.rank,
                    matched_by: hit.matched_by,
                }],
                selection_reason: None,
                coverage_group: None,
            })
        })
        .collect()
}

fn same_source(left: &ContextItem, right: &ContextItem) -> bool {
    left.relative_path == right.relative_path && left.file_sha256 == right.file_sha256
}

fn source_overlap_ratio(item: &ContextItem, other: &ContextItem) -> f64 {
    if !same_source(item, other) {
        return 0.0;
    }
    range_overlap_ratio(&item.content_range, &other.content_range)
}

fn context_byte_offsets(range: &ContentRange) -> Option<(usize, usize)> {
    match range {
        ContentRange::Text {
            start_byte_offset,
            end_byte_offset,
            ..
        } => Some((*start_byte_offset, *end_byte_offset)),
        ContentRange::Byte {
            start_offset,
            end_offset,
        } => Some((
            usize::try_from(*start_offset).ok()?,
            usize::try_from(*end_offset).ok()?,
        )),
        ContentRange::File => None,
    }
}

fn text_range_for_slice(
    range: &ContentRange,
    content: &str,
    local_start: usize,
    local_end: usize,
) -> Option<ContentRange> {
    let ContentRange::Text {
        start_line,
        start_byte_column,
        start_byte_offset,
        ..
    } = range
    else {
        return None;
    };
    #[allow(clippy::naive_bytecount)]
    let position = |local: usize| -> (usize, usize) {
        let prefix = &content[..local];
        let newlines = prefix
            .as_bytes()
            .iter()
            .filter(|&&byte| byte == b'\n')
            .count();
        let column = match prefix.rfind('\n') {
            Some(index) => local.saturating_sub(index + 1),
            None => start_byte_column.saturating_add(local),
        };
        (start_line.saturating_add(newlines), column)
    };
    let (start_line, start_byte_column) = position(local_start);
    let (end_line, end_byte_column) = position(local_end);
    Some(ContentRange::Text {
        start_line,
        end_line,
        start_byte_offset: start_byte_offset.saturating_add(local_start),
        end_byte_offset: start_byte_offset.saturating_add(local_end),
        start_byte_column,
        end_byte_column,
    })
}

/// Subtracts byte ranges already delivered by `selected` from one fragment.
/// Each remainder keeps its own verified half-open source coordinates, and
/// fully duplicated fragments produce no item. Non-text or inconsistent
/// coordinates are returned unchanged so the verifier can fail closed.
fn clip_fragment_overlap(item: ContextItem, selected: &[ContextItem]) -> Vec<ContextItem> {
    let Some((start, end)) = context_byte_offsets(&item.content_range) else {
        return vec![item];
    };
    let len = item.content.len();
    if end < start
        || end.saturating_sub(start) != len
        || !matches!(item.content_range, ContentRange::Text { .. })
    {
        return vec![item];
    }
    let mut blocked = Vec::new();
    for other in selected.iter().filter(|other| same_source(&item, other)) {
        let Some((other_start, other_end)) = context_byte_offsets(&other.content_range) else {
            continue;
        };
        if other_end <= other_start {
            continue;
        }
        let from = other_start.max(start).saturating_sub(start);
        let to = other_end.min(end).saturating_sub(start);
        if from >= to || from > len || to > len {
            continue;
        }
        if !item.content.is_char_boundary(from) || !item.content.is_char_boundary(to) {
            return vec![item];
        }
        blocked.push((from, to));
    }
    if blocked.is_empty() {
        return vec![item];
    }
    blocked.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (from, to) in blocked {
        if let Some(last) = merged.last_mut()
            && from <= last.1
        {
            last.1 = last.1.max(to);
            continue;
        }
        merged.push((from, to));
    }
    let mut remainders = Vec::new();
    let mut cursor = 0usize;
    for (from, to) in merged {
        if from > cursor {
            remainders.push((cursor, from));
        }
        cursor = cursor.max(to);
    }
    if cursor < len {
        remainders.push((cursor, len));
    }
    let mut clipped = Vec::new();
    for (from, to) in remainders {
        let Some(slice) = item.content.get(from..to) else {
            continue;
        };
        if slice.is_empty() {
            continue;
        }
        let Some(range) = text_range_for_slice(&item.content_range, &item.content, from, to) else {
            continue;
        };
        let mut piece = item.clone();
        piece.content.clear();
        piece.content.push_str(slice);
        piece.content_range = range.clone();
        piece.excerpt_range = Some(range);
        clipped.push(piece);
    }
    clipped
}

/// RAG experiment switches and budgets, resolved once from the environment.
///
/// Env names and defaults are unchanged; the raw budget values stay optional
/// because each consumer applies its own default (64 items for the fragment
/// selectors, 10 for the plain budget select and the evidence pack).
struct SearchTuning {
    coverage_select: bool,
    fragment_select: bool,
    budget_select: bool,
    fragment_flow: bool,
    fragment_rank_only: bool,
    item_budget: Option<usize>,
    byte_budget: Option<usize>,
    select_byte_cap: Option<usize>,
}

impl SearchTuning {
    fn from_env() -> Self {
        fn budget(name: &str) -> Option<usize> {
            env::var(name).ok().and_then(|value| value.parse().ok())
        }
        Self {
            coverage_select: env::var_os("ZVEC_RAG_QUERY_COVERAGE_SELECT").is_some(),
            fragment_select: env::var_os("ZVEC_RAG_FRAGMENT_RELEVANCE").is_some()
                || env::var_os("ZVEC_RAG_FRAGMENT_SELECT_V2").is_some(),
            budget_select: env::var_os("ZVEC_RAG_BUDGET_SELECT").is_some(),
            fragment_flow: env::var_os("ZVEC_RAG_FRAGMENT_FLOW").is_some(),
            fragment_rank_only: env::var_os("ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY").is_some(),
            item_budget: budget("ZVEC_RAG_ITEM_BUDGET"),
            byte_budget: budget("ZVEC_RAG_BYTE_BUDGET"),
            select_byte_cap: budget("ZVEC_RAG_SELECT_BYTE_CAP"),
        }
    }

    fn item_budget_or(&self, default: usize) -> usize {
        self.item_budget.unwrap_or(default)
    }

    fn byte_budget_or(&self, default: usize) -> usize {
        self.byte_budget.unwrap_or(default)
    }

    fn select_byte_cap(&self) -> Option<usize> {
        self.select_byte_cap
    }
}

fn fragment_budget_select(items: Vec<ContextItem>, query: &str) -> Vec<ContextItem> {
    let tuning = SearchTuning::from_env();
    let (item_budget, byte_budget) = (tuning.item_budget_or(64), tuning.byte_budget_or(24 * 1024));
    let terms = {
        let mut terms = query
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|word| word.len() >= 3)
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        terms.sort_unstable();
        terms.dedup();
        terms.truncate(24);
        terms
    };
    let rank_only = tuning.fragment_rank_only;
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        if !seen.insert(dedupe_key_with(&item, tuning.fragment_flow)) {
            continue;
        }
        if rank_only {
            candidates.push((item, 0.0));
            continue;
        }
        let lower = item.content.to_lowercase();
        let coverage = if terms.is_empty() {
            0.0
        } else {
            terms
                .iter()
                .filter(|term| lower.contains(term.as_str()))
                .count() as f64
                / terms.len() as f64
        };
        candidates.push((item, coverage));
    }
    let mut selected: Vec<ContextItem> = Vec::new();
    let mut used = 0usize;
    while selected.len() < item_budget && !candidates.is_empty() {
        let utility = |index: usize| -> f64 {
            let (item, coverage) = &candidates[index];
            if rank_only {
                return -(item.rank as f64);
            }
            let overlap = selected
                .iter()
                .map(|other| source_overlap_ratio(item, other))
                .fold(0.0_f64, f64::max);
            item.score.unwrap_or(0.0).max(0.0) + 0.25 * coverage
                - 0.35 * overlap
                - 0.05 * (item.content.len() as f64 / byte_budget.max(1) as f64)
        };
        let best = (0..candidates.len())
            .max_by(|&a, &b| {
                utility(a)
                    .total_cmp(&utility(b))
                    .then_with(|| candidates[a].0.rank.cmp(&candidates[b].0.rank))
            })
            .unwrap_or(0);
        let (item, _) = candidates.swap_remove(best);
        for mut item in clip_fragment_overlap(item, &selected) {
            let cost = item.content.len();
            if used.saturating_add(cost) > byte_budget {
                continue;
            }
            used += cost;
            item.rank = selected.len() + 1;
            item.selection_reason = Some(ContextSelectionReason::GlobalFill);
            selected.push(item);
        }
    }
    selected
}

/// Select full fragments by query-term coverage, with rank as a tie-break.
/// This is an env-gated candidate: it never changes normal or baseline flows.
fn coverage_budget_select(
    items: Vec<ContextItem>,
    query: &str,
    item_budget: usize,
    byte_budget: usize,
) -> Vec<ContextItem> {
    let terms = {
        let mut terms = query
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|word| word.len() >= 3)
            .map(|word| word.to_lowercase())
            .collect::<Vec<_>>();
        terms.sort_unstable();
        terms.dedup();
        terms.truncate(24);
        terms
    };
    let fragment_flow = SearchTuning::from_env().fragment_flow;
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let key = dedupe_key_with(&item, fragment_flow);
        if !seen.insert(key.clone()) {
            continue;
        }
        let lower = item.content.to_lowercase();
        let coverage = if terms.is_empty() {
            0.0
        } else {
            terms
                .iter()
                .filter(|term| lower.contains(term.as_str()))
                .count() as f64
                / terms.len() as f64
        };
        candidates.push((item, coverage, key));
    }
    candidates.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.rank.cmp(&right.0.rank))
            .then_with(|| left.2.cmp(&right.2))
    });
    let mut selected: Vec<ContextItem> = Vec::new();
    let mut used = 0usize;
    for (mut item, _, _) in candidates {
        if selected.len() >= item_budget {
            break;
        }
        if selected
            .iter()
            .any(|other| source_overlap_ratio(&item, other) >= 0.9)
        {
            continue;
        }
        let cost = item.content.len();
        if used.saturating_add(cost) > byte_budget {
            continue;
        }
        used += cost;
        item.rank = selected.len() + 1;
        item.selection_reason = Some(ContextSelectionReason::GlobalFill);
        selected.push(item);
    }
    selected
}

fn rag_budget_select(items: Vec<ContextItem>) -> Vec<ContextItem> {
    let tuning = SearchTuning::from_env();
    let item_budget = tuning.item_budget_or(10);
    let byte_budget = tuning.byte_budget_or(24 * 1024);
    // Sort indices with every comparator field precomputed once, instead of
    // rebuilding dedupe keys and RRF scores inside the sort comparator.
    let order = global_rank_order(&items, tuning.fragment_flow);
    let mut selected: Vec<ContextItem> = Vec::new();
    let mut used = 0usize;
    for index in order {
        let mut item = items[index].clone();
        if selected.len() >= item_budget {
            break;
        }
        let cost = item.content.len();
        if used.saturating_add(cost) > byte_budget {
            continue;
        }
        let overlap = selected
            .iter()
            .map(|other| range_overlap_ratio(&item.range, &other.range))
            .fold(0.0_f64, f64::max);
        if overlap > 0.5 {
            continue;
        }
        used += cost;
        item.rank = selected.len() + 1;
        item.selection_reason = Some(ContextSelectionReason::GlobalFill);
        selected.push(item);
    }
    selected
}

fn range_overlap_ratio(left: &ContentRange, right: &ContentRange) -> f64 {
    let (Some(ls), Some(le), Some(rs), Some(re)) = (
        left.start_line(),
        left.last_line(),
        right.start_line(),
        right.last_line(),
    ) else {
        return 0.0;
    };
    if ls > re || rs > le {
        return 0.0;
    }
    let overlap = le.min(re).saturating_sub(ls.max(rs)) + 1;
    let union = le.saturating_sub(ls.min(rs)) + 1;
    if union == 0 {
        0.0
    } else {
        overlap as f64 / union as f64
    }
}

fn write_verified_pack(root: &Path, items: &[ContextItem], path: &str, tuning: &SearchTuning) {
    let requests = items
        .iter()
        .filter_map(|item| {
            let (start, end) = match item.content_range {
                ContentRange::Text {
                    start_byte_offset,
                    end_byte_offset,
                    ..
                } => (start_byte_offset, end_byte_offset),
                ContentRange::Byte {
                    start_offset,
                    end_offset,
                } => (
                    usize::try_from(start_offset).ok()?,
                    usize::try_from(end_offset).ok()?,
                ),
                ContentRange::File => return None,
            };
            Some(EvidenceRequest {
                project: "rag".to_owned(),
                relative_path: item.relative_path.clone(),
                expected_sha256: item.file_sha256.clone().unwrap_or_default(),
                start_byte: start,
                end_byte: end,
                expected_start_line: item.content_range.start_line(),
                expected_end_line: item.content_range.end_line(),
            })
        })
        .collect::<Vec<_>>();
    let no_prune = tuning.fragment_select;
    let budget = EvidenceBudget {
        max_bytes: if no_prune {
            usize::MAX
        } else {
            tuning.byte_budget_or(24 * 1024)
        },
        max_items: if no_prune {
            items.len().max(1)
        } else {
            tuning.item_budget_or(10)
        },
    };
    if let Ok(pack) = assemble_evidence(root, &requests, budget) {
        if let Ok(text) = serde_json::to_string_pretty(&pack) {
            let _ = fs::write(path, text);
        }
    }
}

fn select_and_rank_context_items(
    items: Vec<ContextItem>,
    coverage_group_ids: &[String],
) -> Vec<ContextItem> {
    let fragment_flow = SearchTuning::from_env().fragment_flow;
    // Dedupe by hash map; `keys[i]` is the dedupe key of `deduped[i]`, kept
    // parallel so later stages never rebuild it (the old linear scan rebuilt
    // the key for every candidate on every comparison).
    let mut deduped: Vec<ContextItem> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    let mut index_by_key: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for item in items {
        let key = dedupe_key_with(&item, fragment_flow);
        if let Some(&index) = index_by_key.get(&key) {
            let existing = &mut deduped[index];
            merge_query_group_matches(&mut existing.query_groups, &item.query_groups);
            existing.matched_by = merged_matched_by(&existing.query_groups);
        } else {
            index_by_key.insert(key.clone(), deduped.len());
            keys.push(key);
            deduped.push(item);
        }
    }
    // Global rank order over indices; only selected items are cloned.
    let globally_ranked = global_rank_order_for(&deduped, &keys);
    let global_position: std::collections::HashMap<usize, usize> = globally_ranked
        .iter()
        .enumerate()
        .map(|(position, &index)| (index, position))
        .collect();
    let mut selected: HashSet<usize> = HashSet::new();
    let mut prioritized = Vec::new();

    for group_id in coverage_group_ids {
        if prioritized.len() >= DEFAULT_CONTEXT_PRIORITY_LIMIT {
            break;
        }
        let mut candidates: Vec<usize> = deduped
            .iter()
            .enumerate()
            .filter(|(index, item)| {
                !selected.contains(index) && query_group_match(item, group_id).is_some()
            })
            .map(|(index, _)| index)
            .collect();
        candidates.sort_by(|&left, &right| {
            let left_rank =
                query_group_match(&deduped[left], group_id).map_or(usize::MAX, |group| group.rank);
            let right_rank =
                query_group_match(&deduped[right], group_id).map_or(usize::MAX, |group| group.rank);
            left_rank
                .cmp(&right_rank)
                .then_with(|| global_position[&left].cmp(&global_position[&right]))
        });
        if let Some(index) = candidates.into_iter().next() {
            selected.insert(index);
            let mut candidate = deduped[index].clone();
            candidate.selection_reason = Some(ContextSelectionReason::Coverage);
            candidate.coverage_group = Some(group_id.clone());
            prioritized.push(candidate);
        }
    }
    for &index in &globally_ranked {
        if prioritized.len() >= DEFAULT_CONTEXT_PRIORITY_LIMIT {
            break;
        }
        if selected.insert(index) {
            let mut candidate = deduped[index].clone();
            candidate.selection_reason = Some(ContextSelectionReason::GlobalFill);
            candidate.coverage_group = None;
            prioritized.push(candidate);
        }
    }
    prioritized.extend(
        globally_ranked
            .into_iter()
            .filter(|index| !selected.contains(index))
            .map(|index| deduped[index].clone()),
    );
    for (index, item) in prioritized.iter_mut().enumerate() {
        item.rank = index + 1;
    }
    prioritized
}

/// Indices into `items`/`keys` in global rank order (RRF score desc, best
/// group rank, first group number, dedupe key), with every comparator field
/// precomputed once instead of rebuilt per comparison.
fn global_rrf_score(item: &ContextItem) -> f64 {
    item.query_groups
        .iter()
        .map(|group| 1.0 / (CONTEXT_GROUP_RRF_K + rank_as_f64(group.rank)))
        .sum()
}

fn global_rank_order_for(items: &[ContextItem], keys: &[String]) -> Vec<usize> {
    let scores: Vec<f64> = items.iter().map(global_rrf_score).collect();
    let best_ranks: Vec<usize> = items.iter().map(best_group_rank).collect();
    let first_groups: Vec<usize> = items.iter().map(first_group_number).collect();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&left, &right| {
        scores[right]
            .total_cmp(&scores[left])
            .then_with(|| best_ranks[left].cmp(&best_ranks[right]))
            .then_with(|| first_groups[left].cmp(&first_groups[right]))
            .then_with(|| keys[left].cmp(&keys[right]))
    });
    order
}

fn global_rank_order(items: &[ContextItem], fragment_flow: bool) -> Vec<usize> {
    let keys: Vec<String> = items
        .iter()
        .map(|item| dedupe_key_with(item, fragment_flow))
        .collect();
    global_rank_order_for(items, &keys)
}

fn merge_query_group_matches(
    target: &mut Vec<ContextQueryGroupMatch>,
    additional: &[ContextQueryGroupMatch],
) {
    for item in additional {
        if let Some(existing) = target.iter_mut().find(|candidate| candidate.id == item.id) {
            if item.rank < existing.rank {
                *existing = item.clone();
            }
        } else {
            target.push(item.clone());
        }
    }
    target.sort_by_key(|item| context_group_number(&item.id));
}

fn merged_matched_by(matches: &[ContextQueryGroupMatch]) -> MatchedBy {
    let has_fts = matches
        .iter()
        .any(|item| matches!(item.matched_by, MatchedBy::Fts | MatchedBy::FtsAndVector));
    let has_vector = matches
        .iter()
        .any(|item| matches!(item.matched_by, MatchedBy::Vector | MatchedBy::FtsAndVector));
    match (has_fts, has_vector) {
        (true, true) => MatchedBy::FtsAndVector,
        (false, true) => MatchedBy::Vector,
        (true | false, false) => MatchedBy::Fts,
    }
}

fn query_group_match<'item>(
    item: &'item ContextItem,
    group_id: &str,
) -> Option<&'item ContextQueryGroupMatch> {
    item.query_groups.iter().find(|group| group.id == group_id)
}

fn best_group_rank(item: &ContextItem) -> usize {
    item.query_groups
        .iter()
        .map(|group| group.rank)
        .min()
        .unwrap_or(usize::MAX)
}

fn first_group_number(item: &ContextItem) -> usize {
    item.query_groups
        .iter()
        .map(|group| context_group_number(&group.id))
        .min()
        .unwrap_or(usize::MAX)
}

fn context_group_number(id: &str) -> usize {
    id.strip_prefix('Q')
        .and_then(|value| value.parse().ok())
        .unwrap_or(usize::MAX)
}

fn dedupe_key_with(item: &ContextItem, fragment_flow: bool) -> String {
    if fragment_flow {
        if let Some(fragment_id) = &item.fragment_id {
            return format!("fragment:{fragment_id}");
        }
    }
    item.entity_id.as_ref().map_or_else(
        || format!("range:{}:{:?}", item.absolute_path.display(), item.range),
        |id| format!("entity:{id}"),
    )
}

struct ContextItemTarget {
    content: String,
    content_range: ContentRange,
    content_role: ContextContentRole,
    excerpt_range: Option<ContentRange>,
}

/// Stored entity byte offsets are relative to decoded text, while evidence
/// requests use offsets into the original source bytes. For UTF-8 BOM files
/// the two coordinate spaces differ by exactly three bytes. Other BOMs cannot
/// be translated by a constant offset and are left unchanged so verification
/// fails closed.
fn source_bom_shift(workspace_root: &Path, relative_path: &Path) -> usize {
    let Ok(mut file) = fs::File::open(workspace_root.join(relative_path)) else {
        return 0;
    };
    let mut head = [0u8; 4];
    let Ok(count) = file.read(&mut head) else {
        return 0;
    };
    if count >= 3 && head.starts_with(&[0xef, 0xbb, 0xbf]) {
        3
    } else {
        0
    }
}

fn shifted_text_range(range: TextRange, shift: usize) -> Result<TextRange, EngineError> {
    if shift == 0 {
        return Ok(range);
    }
    let start = range
        .start_byte_offset()
        .checked_add(shift)
        .ok_or_else(|| EngineError::storage_failure("BOM-adjusted offset overflow"))?;
    let end = range
        .end_byte_offset()
        .checked_add(shift)
        .ok_or_else(|| EngineError::storage_failure("BOM-adjusted offset overflow"))?;
    let start_column = if range.start_line() == 1 {
        range.start_byte_column().saturating_add(shift)
    } else {
        range.start_byte_column()
    };
    let end_column = if range.end_line() == 1 {
        range.end_byte_column().saturating_add(shift)
    } else {
        range.end_byte_column()
    };
    TextRange::from_coordinates(
        start,
        end,
        range.start_line(),
        range.end_line(),
        start_column,
        end_column,
    )
    .map_err(|error| EngineError::storage_failure(format!("invalid BOM-adjusted range: {error}")))
}

fn context_item_target(
    hit: &SearchHit,
    workspace_root: &Path,
) -> Result<ContextItemTarget, EngineError> {
    let shift = source_bom_shift(workspace_root, hit.file.relative_path().as_ref());
    let entity_source = match hit.entity.source_range() {
        Range::Text(range) => Range::Text(shifted_text_range(range, shift)?),
        other => other,
    };
    let Some(evidence) = hit.evidence.first() else {
        return Ok(ContextItemTarget {
            content: content_to_text(hit.entity.content()),
            content_range: entity_source.into(),
            content_role: ContextContentRole::Source,
            excerpt_range: None,
        });
    };
    let fragment = &evidence.fragment;
    let invalid_fragment = |error| {
        EngineError::storage_failure(format!(
            "invalid search fragment {}: {error}",
            fragment.id.as_str()
        ))
    };
    let (content, excerpt_range) = match (fragment.range, hit.entity.content()) {
        (Range::Full, content) => (content_to_text(content), None),
        (Range::Byte(range), Content::Text(text) | Content::Code(text)) => {
            let start = usize::try_from(range.start_offset()).map_err(|_| {
                invalid_fragment(EngineError::invalid_argument(
                    "fragment start offset exceeds platform limits",
                ))
            })?;
            let end = usize::try_from(range.end_offset()).map_err(|_| {
                invalid_fragment(EngineError::invalid_argument(
                    "fragment end offset exceeds platform limits",
                ))
            })?;
            let content = crate::utils::slice_text(text, start, end).map_err(invalid_fragment)?;
            let lines = crate::utils::line_byte_offsets(text);
            let local = crate::utils::text_range_from_offsets(text, &lines, start, end)
                .map_err(invalid_fragment)?;
            let source = match entity_source {
                Range::Full => local,
                Range::Text(origin) => {
                    crate::utils::map_text_range(local, origin).map_err(invalid_fragment)?
                }
                Range::Byte(_) => {
                    return Err(invalid_fragment(EngineError::invalid_argument(
                        "fragment content coordinates cannot be mapped to this entity source",
                    )));
                }
            };
            (content.to_owned(), Some(Range::Text(source).into()))
        }
        _ => {
            return Err(invalid_fragment(EngineError::invalid_argument(
                "fragments use Full or entity-relative byte ranges for text and code; images require Full",
            )));
        }
    };
    Ok(ContextItemTarget {
        content,
        content_range: excerpt_range
            .clone()
            .unwrap_or_else(|| entity_source.into()),
        content_role: ContextContentRole::Source,
        excerpt_range,
    })
}

pub(in crate::pipelines) fn file_freshness_status(
    workspace_root: &Path,
    file: &FileRecord,
) -> ContextItemStatus {
    let absolute_path = workspace_root.join(file.relative_path());
    let metadata = match fs::metadata(&absolute_path) {
        Ok(metadata) => metadata,
        Err(error) => {
            // Missing sources prove drift; inaccessible metadata alone does not.
            return if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) {
                ContextItemStatus::PossiblyStale
            } else {
                ContextItemStatus::Fresh
            };
        }
    };
    if !metadata.is_file() {
        return ContextItemStatus::PossiblyStale;
    }
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|duration| duration.as_millis().try_into().ok());
    if metadata.len() == file.snapshot().size_bytes
        && modified.is_some()
        && modified == file.snapshot().modified_epoch_ms
    {
        return ContextItemStatus::Fresh;
    }
    if let Some(expected) = &file.snapshot().content_hash
        && let Ok(bytes) = fs::read(&absolute_path)
    {
        return if crate::utils::sha256(&bytes) == *expected {
            ContextItemStatus::Fresh
        } else {
            ContextItemStatus::PossiblyStale
        };
    }
    let metadata_changed = metadata.len() != file.snapshot().size_bytes
        || modified
            .zip(file.snapshot().modified_epoch_ms)
            .is_some_and(|(current, indexed)| current != indexed);
    if metadata_changed {
        ContextItemStatus::PossiblyStale
    } else {
        // Missing index, timestamp or hash information is not proof of an update.
        ContextItemStatus::Fresh
    }
}

fn rank_as_f64(rank: usize) -> f64 {
    f64::from(u32::try_from(rank).unwrap_or(u32::MAX))
}

fn content_to_text(content: &Content) -> String {
    match content {
        Content::Text(text) | Content::Code(text) => text.clone(),
        Content::Image(image) => format!(
            "[image:{} bytes={}]",
            image.format().as_str(),
            image.data().len()
        ),
    }
}

#[cfg(test)]
mod tests;

