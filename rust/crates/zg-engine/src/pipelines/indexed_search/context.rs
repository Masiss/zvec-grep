use super::storage::SearchStorage;

use std::{env, path::Path};

use crate::{
    EngineError,
    api::context::{
        ContextOptions, ContextResult,
        options::{ContextRoute, ContextRouteMode},
        result::{
            ContextCoverage, ContextDiagnostics, ContextGroupResult, ContextQueryGroupRole,
            ContextSource, ContextWorkspaceIndex, EmptyReason, IndexDiagnostics,
            IndexQueryGroupDiagnostics, IndexRouteDiagnostics,
        },
    },
    domain::Workspace,
};

use super::pipeline::{
    SearchEmbeddingRuntime, SearchPlan, SearchPlanResult, search_workspace_index,
};

const DEFAULT_CONTEXT_LIMIT: usize = 10;
const DEFAULT_CONTEXT_TOTAL_LIMIT: usize = 30;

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

mod items;
mod selection;
mod target;

use items::search_plan_to_context_items;
use selection::{
    SearchTuning, coverage_budget_select, fragment_budget_select, rag_budget_select,
    select_and_rank_context_items, write_verified_pack,
};

#[cfg(test)]
use items::clip_fragment_overlap;
#[cfg(test)]
use target::context_item_target;

pub(in crate::pipelines) use target::file_freshness_status;

#[cfg(test)]
mod tests;
