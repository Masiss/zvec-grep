use super::storage::SearchStorage;

use std::{
    collections::HashSet,
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use crate::{
    EngineError,
    api::context::{
        ContextOptions, ContextResult,
        options::{ContextBudget, ContextRoute, ContextRouteMode},
        result::{
            ContentRange, ContextContentRole, ContextCoverage, ContextDiagnostics, ContextGap,
            ContextGapCode, ContextGroupResult, ContextItem, ContextItemKind, ContextItemStatus,
            ContextQueryGroupMatch, ContextQueryGroupRole, ContextSelectionReason, ContextSource,
            ContextStatus, ContextWorkspaceIndex, DeliveryVerification, EmptyReason,
            IndexDiagnostics, IndexQueryGroupDiagnostics, IndexRouteDiagnostics, MatchedBy,
            SelectionDiagnostics,
        },
    },
    api::evidence::{EvidenceBudget, EvidenceRequest, assemble as assemble_evidence},
    domain::{Content, FileRecord, Range, TextRange, Workspace},
    utils::sha256_hex,
};

use super::pipeline::{
    SearchEmbeddingRuntime, SearchHit, SearchPlan, SearchPlanResult, search_workspace_index,
};
use super::selection::{SelectionMode, SelectionPolicy};
use super::stage_trace::{ClipReport, StageTrace};

const DEFAULT_CONTEXT_LIMIT: usize = 10;
const DEFAULT_CONTEXT_TOTAL_LIMIT: usize = 30;
const DEFAULT_CONTEXT_PRIORITY_LIMIT: usize = 6;
const CONTEXT_GROUP_RRF_K: f64 = 60.0;

#[derive(Clone, Debug)]
pub(crate) struct NormalizedContextRequest {
    pub display_query: String,
    pub routes: Vec<ContextRoute>,
    pub groups: Vec<NormalizedContextGroup>,
    pub budget: Option<ContextBudget>,
    /// Raw `ContextOptions.limit`; the per-group depth is derived where the groups are known.
    pub recall_limit: Option<usize>,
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
    if let Some(budget) = options.budget
        && (budget.max_bytes == 0 || budget.max_items == 0)
    {
        return Err(EngineError::invalid_argument(
            "context budget requires non-zero max_bytes and max_items",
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
        budget: options.budget,
        recall_limit: options.limit,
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

    let direct_file_paths = if super::direct_file::enabled() {
        storage
            .list_file_paths()
            .ok()
            .map(|paths| paths.into_iter().map(|(_, path)| path).collect::<Vec<_>>())
    } else {
        None
    };
    build_context_result(
        root,
        workspace,
        request,
        options.trace,
        direct_file_paths.as_deref(),
        &groups,
        searches,
    )
}

fn build_context_result(
    root: &Path,
    workspace: &Workspace,
    request: &NormalizedContextRequest,
    trace_requested: bool,
    direct_file_paths: Option<&[PathBuf]>,
    groups: &[NormalizedContextGroup],
    searches: Vec<SearchPlanResult>,
) -> Result<ContextResult, EngineError> {
    let mut group_items = searches
        .iter()
        .zip(groups)
        .map(|(search, group)| search_plan_to_context_items(search, workspace.source_root(), group))
        .collect::<Result<Vec<_>, _>>()?;
    super::pipeline::dump_stage_lazy("context_group_items", || {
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
            .collect()
    });
    let coverage_groups = groups
        .iter()
        .filter(|group| group.role == ContextQueryGroupRole::Primary)
        .map(|group| group.id.clone())
        .collect::<Vec<_>>();
    let flat_items = || group_items.iter().flatten().cloned().collect::<Vec<_>>();
    // One resolved policy per request: the selector family, its layers and its caps are decided
    // here instead of by an if/else ladder reading process state at several depths.
    let policy = SelectionPolicy::from_env();
    policy.log_warnings();
    let mut stage_trace = StageTrace::new();
    let candidates_offered = group_items.iter().map(Vec::len).sum::<usize>();
    let mut items = match policy.mode {
        SelectionMode::Coverage => coverage_budget_select(
            flat_items(),
            &request.display_query,
            policy.item_budget,
            policy.coverage_byte_cap(),
        ),
        SelectionMode::Fragment => fragment_budget_select(
            flat_items(),
            &request.display_query,
            &policy,
            &mut stage_trace,
        ),
        SelectionMode::BudgetSelect => rag_budget_select(flat_items(), &policy),
        SelectionMode::Legacy => select_and_rank_context_items(
            group_items.iter().flatten().cloned().collect(),
            &coverage_groups,
        ),
    };
    stage_trace.selector_summary(
        &items,
        candidates_offered,
        policy.mode == SelectionMode::Fragment,
    );
    let mut direct_changed = false;
    let mut direct_deduplicated = 0usize;
    if super::direct_file::enabled()
        && let Some(paths) = direct_file_paths
    {
        let direct_group = groups
            .iter()
            .find(|group| group.role == ContextQueryGroupRole::Primary)
            .map(|group| ContextQueryGroupMatch {
                id: group.id.clone(),
                query: group.query.clone(),
                role: group.role,
                rank: 1,
                matched_by: MatchedBy::Lexical,
            });
        let (transformed, changed, deduplicated) = super::direct_file::apply_direct_file_items(
            root,
            &request.display_query,
            paths,
            &items,
            direct_group.as_ref(),
            &mut stage_trace,
        );
        items = transformed;
        direct_changed = changed;
        direct_deduplicated = deduplicated;
    }
    // One budget owner for the delivered surface: the request-scoped bound is
    // applied after every selector/overlay has contributed, so no transport can
    // receive more than it asked for. `None` keeps the legacy behavior.
    // The selector's own count is recorded before this: only a caller that passes a
    // budget can make `selected` and `delivered_items` differ.
    let selected_count = items.len();
    let budget_truncated = apply_request_budget(&mut items, &mut group_items, request.budget);
    let delivered = delivered_surface(&items, &policy, request.budget);
    // P0-2: a delivered range is compared with the bytes on disk before it is reported as fresh.
    let delivery = verify_delivered_ranges(workspace.source_root(), &mut items);
    stage_trace.extra_lazy(|| {
        serde_json::json!({
            "row": "delivery",
            "v": 1,
            "delivered_items": items.len(),
            "delivered_bytes": items.iter().map(|item| item.content.len()).sum::<usize>(),
            "budget_truncated": budget_truncated,
            "verified": delivery.verified,
            "stale": delivery.stale,
            "index_only": delivery.index_only,
        })
    });
    if delivery.stale > 0 {
        // The same status the section below derives from; set here so `context_status` sees it.
    }
    let mut pack_gap = None;
    if let Ok(requested_pack) = env::var("ZVEC_RAG_EVIDENCE_PACK_FILE") {
        // Resolve relative paths against the workspace so the same setting always names the same
        // file, whether the caller is the CLI, the daemon or MCP.
        let pack_label = resolve_pack_path(root, &requested_pack)
            .display()
            .to_string();
        match write_verified_pack(
            workspace.source_root(),
            &items,
            &pack_label,
            &policy,
            direct_changed,
            direct_deduplicated,
            &mut stage_trace,
        ) {
            Ok(written) if written < items.len() => {
                pack_gap = Some(ContextGap {
                    code: ContextGapCode::EvidencePackIncomplete,
                    detail: format!(
                        "evidence pack {pack_label} holds {written} of {} delivered items",
                        items.len()
                    ),
                })
            }
            Ok(_) => {}
            Err(error) => {
                pack_gap = Some(ContextGap {
                    code: ContextGapCode::EvidencePackWriteFailed,
                    detail: format!("evidence pack {pack_label}: {error}"),
                });
            }
        }
    }
    if !trace_requested {
        for item in items.iter_mut().chain(group_items.iter_mut().flatten()) {
            item.trace = None;
        }
    }
    super::pipeline::dump_stage_lazy("context_selected", || {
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
            .collect()
    });
    stage_trace.flush();
    let timings = searches
        .iter()
        .flat_map(|search| search.timings.iter().cloned())
        .collect();
    let hits_returned = items.len();

    let (status, gaps) = context_status(&items, budget_truncated, pack_gap.as_ref());
    let recall_depth = context_group_limit(request.recall_limit, groups.len());
    let depth_capacity = recall_depth.saturating_mul(
        searches
            .iter()
            .map(|search| search.routes.len().max(1))
            .sum::<usize>()
            .max(1),
    );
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
            selection: Some(selection_diagnostics(
                &policy,
                candidates_offered,
                selected_count,
                recall_depth,
                depth_capacity,
                delivered,
            )),
            delivery: Some(delivery),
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
        status,
        gaps,
    })
}

/// A bounded delivery cursor over the rendered surface.
///
/// Items are taken in rank order. An item that does not fit the byte cap is skipped, not treated as
/// the end of the list, so one oversized item cannot drop the smaller items ranked behind it; this
/// matches the selectors that build the surface in the first place. Only the item cap ends the walk,
/// because it can never free up again.
struct BudgetCursor {
    items: usize,
    bytes: usize,
    budget: ContextBudget,
    truncated: bool,
}

impl BudgetCursor {
    const fn new(budget: ContextBudget) -> Self {
        Self {
            items: 0,
            bytes: 0,
            budget,
            truncated: false,
        }
    }

    fn take(&mut self, items: Vec<ContextItem>) -> Vec<ContextItem> {
        let mut kept = Vec::new();
        for item in items {
            let bytes = item.content.len();
            if self.items + 1 > self.budget.max_items {
                self.truncated = true;
                break;
            }
            if self.bytes.saturating_add(bytes) > self.budget.max_bytes {
                self.truncated = true;
                continue;
            }
            self.items += 1;
            self.bytes += bytes;
            kept.push(item);
        }
        kept
    }
}

/// Applies the request budget to the surface a transport will render.
///
/// Mirrors the CLI/MCP presentation rule: ordinary indexed search renders the
/// per-group lists, while fragment/direct recovery renders `items`. Only the
/// rendered surface consumes the budget, so the delivered bytes are bounded,
/// and `items` stays available for callers that read it.
///
/// This is an **opt-in caller contract**, not the owner of delivery size: the
/// CLI and MCP transports construct their request without a budget, so on the
/// recorded path [`SelectionPolicy`] decides the delivered set and this function
/// returns early. A caller that passes a budget only tightens that set.
fn apply_request_budget(
    items: &mut Vec<ContextItem>,
    group_items: &mut [Vec<ContextItem>],
    budget: Option<ContextBudget>,
) -> bool {
    let Some(budget) = budget else {
        return false;
    };
    let grouped = !group_items.is_empty()
        && !items
            .iter()
            .any(|item| item.fragment_id.is_some() || item.coverage_group.is_some());
    let mut cursor = BudgetCursor::new(budget);
    if grouped {
        for group in group_items.iter_mut() {
            *group = cursor.take(std::mem::take(group));
        }
    }
    *items = cursor.take(std::mem::take(items));
    cursor.truncated
}

fn context_status(
    items: &[ContextItem],
    truncated: bool,
    pack_gap: Option<&ContextGap>,
) -> (ContextStatus, Vec<ContextGap>) {
    let mut gaps = Vec::new();
    if truncated {
        gaps.push(ContextGap {
            code: ContextGapCode::BudgetTruncated,
            detail: "the request budget dropped evidence".to_owned(),
        });
    }
    if let Some(gap) = pack_gap {
        gaps.push(gap.clone());
    }
    if items
        .iter()
        .any(|item| item.status == ContextItemStatus::PossiblyStale)
    {
        gaps.push(ContextGap {
            code: ContextGapCode::StaleSource,
            detail: "at least one delivered item may not match its source file".to_owned(),
        });
    }
    let status = if gaps.is_empty() {
        ContextStatus::Ok
    } else {
        ContextStatus::Partial
    };
    (status, gaps)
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
                file_sha256: hit.file.snapshot().content_hash.clone(),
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

pub(super) fn same_source(left: &ContextItem, right: &ContextItem) -> bool {
    left.relative_path == right.relative_path && left.file_sha256 == right.file_sha256
}

pub(super) fn source_overlap_ratio(item: &ContextItem, other: &ContextItem) -> f64 {
    if !same_source(item, other) {
        return 0.0;
    }
    range_overlap_ratio(&item.content_range, &other.content_range)
}

pub(super) fn context_byte_offsets(range: &ContentRange) -> Option<(usize, usize)> {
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
pub(super) fn clip_fragment_overlap(
    item: ContextItem,
    selected: &[ContextItem],
) -> Vec<ContextItem> {
    clip_fragment_overlap_with_report(item, selected).0
}

/// Same clipping, plus the trace-only report of the fail-closed reason and the
/// absolute source ranges removed. Selection behavior is unchanged.
pub(super) fn clip_fragment_overlap_with_report(
    item: ContextItem,
    selected: &[ContextItem],
) -> (Vec<ContextItem>, ClipReport) {
    let Some((start, end)) = context_byte_offsets(&item.content_range) else {
        return (vec![item], ClipReport::fail("no_byte_offsets"));
    };
    let len = item.content.len();
    let fail_closed = if !matches!(item.content_range, ContentRange::Text { .. }) {
        Some("non_text_range")
    } else if end < start {
        Some("invalid_range")
    } else if end.saturating_sub(start) != len {
        Some("length_mismatch")
    } else {
        None
    };
    if let Some(reason) = fail_closed {
        return (vec![item], ClipReport::fail(reason));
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
            return (vec![item], ClipReport::fail("char_boundary"));
        }
        blocked.push((from, to));
    }
    if blocked.is_empty() {
        return (vec![item], ClipReport::default());
    }
    blocked.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (from, to) in blocked {
        if let Some(last) = merged.last_mut() {
            if from <= last.1 {
                last.1 = last.1.max(to);
                continue;
            }
        }
        merged.push((from, to));
    }
    let mut remainders = Vec::new();
    let mut cursor = 0usize;
    for &(from, to) in &merged {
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
        piece.content = slice.to_owned();
        piece.content_range = range.clone();
        piece.excerpt_range = Some(range);
        clipped.push(piece);
    }
    (
        clipped,
        ClipReport {
            fail_closed: None,
            blocked: true,
            removed: merged
                .iter()
                .map(|(from, to)| (start + from, start + to))
                .collect(),
        },
    )
}

#[cfg(test)]
fn fragment_budgets() -> (usize, usize) {
    let policy = SelectionPolicy::from_env();
    (policy.item_budget, policy.byte_budget)
}

fn fragment_budget_select(
    items: Vec<ContextItem>,
    query: &str,
    policy: &SelectionPolicy,
    trace: &mut StageTrace,
) -> Vec<ContextItem> {
    let Some(recovery) = policy.recovery() else {
        return items;
    };
    super::fragment_recovery::select_traced(
        items,
        query,
        policy.item_budget,
        policy.byte_budget,
        policy.rank_only,
        policy.fragment_flow,
        recovery,
        trace,
    )
}

/// What a transport will render, measured against the caps that could have bound it.
#[derive(Clone, Copy)]
struct DeliveredSurface {
    items: usize,
    bytes: usize,
    files: usize,
    item_cap: usize,
    byte_cap: usize,
}

/// Measures the delivered surface against its effective caps.
///
/// The effective cap is the policy's own bound, tightened by an opt-in request budget. Reporting
/// `items_cap_bound` per request is what makes the HR04 class (item cap reached while the byte cap
/// still had room) observable without rescoring packs offline.
fn delivered_surface(
    items: &[ContextItem],
    policy: &SelectionPolicy,
    budget: Option<ContextBudget>,
) -> DeliveredSurface {
    let item_cap = budget.map_or(policy.item_budget, |bound| {
        bound.max_items.min(policy.item_budget)
    });
    let byte_cap = budget.map_or(policy.byte_budget, |bound| {
        bound.max_bytes.min(policy.byte_budget)
    });
    DeliveredSurface {
        items: items.len(),
        bytes: items.iter().map(|item| item.content.len()).sum(),
        files: items
            .iter()
            .map(|item| item.relative_path.as_path())
            .collect::<HashSet<_>>()
            .len(),
        item_cap,
        byte_cap,
    }
}

/// Describes the selector that ran, how much it was offered and whether the recall depth clipped the pool.
fn selection_diagnostics(
    policy: &SelectionPolicy,
    candidates: usize,
    selected: usize,
    recall_depth: usize,
    depth_capacity: usize,
    delivered: DeliveredSurface,
) -> SelectionDiagnostics {
    let mode = match policy.mode {
        SelectionMode::Legacy => "legacy",
        SelectionMode::BudgetSelect => "budget_select",
        SelectionMode::Coverage => "coverage",
        SelectionMode::Fragment => "fragment",
    };
    let mut layers = Vec::new();
    for (enabled, name) in [
        (policy.fragment_flow, "fragment_flow"),
        (policy.rank_only, "rank_only"),
        (policy.entity_continuation, "entity_continuation"),
        (policy.path_facet_reserve, "path_facet_reserve"),
        (policy.facet_source_completion, "facet_source_completion"),
        (policy.targeted_evidence, "targeted_evidence"),
        (policy.answerability_reserve, "answerability_reserve"),
    ] {
        if enabled {
            layers.push(name.to_owned());
        }
    }
    SelectionDiagnostics {
        mode: mode.to_owned(),
        item_budget: policy.item_budget,
        byte_budget: policy.byte_budget,
        candidates,
        selected,
        recall_depth,
        depth_truncated: depth_capacity > 0 && candidates >= depth_capacity,
        delivered_items: delivered.items,
        delivered_bytes: delivered.bytes,
        distinct_files: delivered.files,
        items_cap_bound: delivered.item_cap > 0
            && delivered.items == delivered.item_cap
            && delivered.bytes < delivered.byte_cap,
        layers,
        warnings: policy.warnings.iter().map(|w| (*w).to_owned()).collect(),
    }
}

/// Select full fragments by query-term coverage, with rank as a tie-break.
/// This is an env-gated candidate: it never changes normal or baseline flows.
fn coverage_budget_select(
    items: Vec<ContextItem>,
    query: &str,
    item_budget: usize,
    byte_budget: usize,
) -> Vec<ContextItem> {
    let fragment_flow = super::selection::flag("ZVEC_RAG_FRAGMENT_FLOW");
    let terms = super::text::query_terms(query);
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        if !seen.insert(context_item_dedupe_key(&item, fragment_flow)) {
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
    candidates.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.rank.cmp(&right.0.rank))
            .then_with(|| {
                context_item_dedupe_key(&left.0, fragment_flow)
                    .cmp(&context_item_dedupe_key(&right.0, fragment_flow))
            })
    });
    let mut selected: Vec<ContextItem> = Vec::new();
    let mut used = 0usize;
    for (mut item, _) in candidates {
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

fn rag_budget_select(items: Vec<ContextItem>, policy: &SelectionPolicy) -> Vec<ContextItem> {
    let item_budget = policy.item_budget;
    let byte_budget = policy.byte_budget;
    let fragment_flow = policy.fragment_flow;
    let mut ranked = items;
    ranked.sort_by(|left, right| compare_global_rank(left, right, fragment_flow));
    let mut selected: Vec<ContextItem> = Vec::new();
    let mut used = 0usize;
    for mut item in ranked {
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

/// Re-reads exactly the delivered byte range of each item and compares it with the item content.
///
/// Only the delivered ranges are read (seek + read), never whole files, so the cost is bounded by the
/// response size. A mismatch (or an unreadable source) marks the item `PossiblyStale`, which is the
/// signal the transport already renders.
fn verify_delivered_ranges(root: &Path, items: &mut [ContextItem]) -> DeliveryVerification {
    let mut counts = DeliveryVerification::default();
    for item in items.iter_mut() {
        let range = match item.content_range {
            ContentRange::Text {
                start_byte_offset,
                end_byte_offset,
                ..
            } => Some((start_byte_offset, end_byte_offset)),
            ContentRange::Byte {
                start_offset,
                end_offset,
            } => usize::try_from(start_offset)
                .ok()
                .zip(usize::try_from(end_offset).ok()),
            ContentRange::File => None,
        };
        let Some((start, end)) = range.filter(|(start, end)| end >= start) else {
            counts.index_only += 1;
            continue;
        };
        match read_source_range(root, &item.relative_path, start, end) {
            Some(bytes) if bytes == item.content.as_bytes() => counts.verified += 1,
            _ => {
                counts.stale += 1;
                item.status = ContextItemStatus::PossiblyStale;
            }
        }
    }
    counts
}

fn read_source_range(root: &Path, relative: &Path, start: usize, end: usize) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(root.join(relative)).ok()?;
    file.seek(SeekFrom::Start(u64::try_from(start).ok()?))
        .ok()?;
    let mut bytes = vec![0u8; end.saturating_sub(start)];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// Absolute stays absolute; a relative pack path is workspace-relative, never process-CWD-relative.
fn resolve_pack_path(root: &Path, requested: &str) -> PathBuf {
    let requested = Path::new(requested);
    if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        root.join(requested)
    }
}

/// Verifies and writes the delivered items as an evidence pack.
///
/// The writer does not size the delivery: `SelectionPolicy` already bounded the set, so the pack
/// writes what was delivered (`no_prune`) and only re-verifies every byte range. The bounds below
/// exist for the legacy selector, which does not apply a policy cap itself.
fn write_verified_pack(
    root: &Path,
    items: &[ContextItem],
    path: &str,
    policy: &SelectionPolicy,
    direct_changed: bool,
    direct_deduplicated: usize,
    trace: &mut StageTrace,
) -> Result<usize, String> {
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
    let budget = pack_verification_budget(policy, items.len(), direct_changed);
    let mut pack = match assemble_evidence(root, &requests, budget) {
        Ok(pack) => pack,
        Err(error) => {
            trace.extra_lazy(|| {
                serde_json::json!({
                    "row": "writer",
                    "v": 1,
                    "requests": requests.len(),
                    "assemble_error": error.to_string(),
                    "direct_changed": direct_changed,
                })
            });
            return Err(error.to_string());
        }
    };
    let assemble_deduplicated = pack.deduplicated;
    if direct_changed {
        pack.deduplicated = direct_deduplicated;
    }
    let final_field = pack.deduplicated;
    let packed_items = pack.items.len();
    let mut text = serde_json::to_string_pretty(&pack)
        .map_err(|error| format!("cannot serialize evidence pack: {error}"))?;
    if direct_changed {
        text.push('\n');
    }
    if let Err(error) = fs::write(path, text.as_bytes()) {
        let message = format!("cannot write evidence pack: {error}");
        trace.extra_lazy(|| {
            serde_json::json!({
                "row": "writer_failure",
                "v": 1,
                "requests": requests.len(),
                "direct_changed": direct_changed,
                "error": message,
            })
        });
        return Err(message);
    }
    trace.extra_lazy(|| {
        let pack_bytes = pack
            .items
            .iter()
            .map(|item| item.content.len())
            .sum::<usize>();
        let gap_count = pack.gaps.len();
        let gap_codes = pack
            .gaps
            .iter()
            .map(|gap| format!("{:?}", gap.code))
            .collect::<Vec<_>>();
        let fragment_items = items
            .iter()
            .filter(|item| item.fragment_id.is_some())
            .count();
        let direct_items = items.len() - fragment_items;
        let fragment_bytes = items
            .iter()
            .filter(|item| item.fragment_id.is_some())
            .map(|item| item.content.len())
            .sum::<usize>();
        let direct_bytes = items
            .iter()
            .filter(|item| item.fragment_id.is_none())
            .map(|item| item.content.len())
            .sum::<usize>();
        let pack_sha256 = sha256_hex(text.as_bytes());
        serde_json::json!({
            "row": "writer",
            "v": 1,
            "requests": requests.len(),
            "packed_items": packed_items,
            "pack_bytes": pack_bytes,
            "gaps": gap_count,
            "gap_codes": gap_codes,
            "assemble_deduplicated": assemble_deduplicated,
            "written_deduplicated": direct_deduplicated,
            "final_field": final_field,
            "direct_changed": direct_changed,
            "pack_sha256": pack_sha256,
            "fragment_items": fragment_items,
            "direct_items": direct_items,
            "fragment_bytes": fragment_bytes,
            "direct_bytes": direct_bytes,
            "written": packed_items,
        })
    });
    Ok(pack.items.len())
}

/// The bound the pack writer verifies against.
///
/// Exactly one owner decides delivery size: the resolved [`SelectionPolicy`]. Writing the whole
/// delivered set is the `no_prune` case, which is also every recorded path (fragment recovery) and
/// every direct-file overlay, because those rewrite the set after selection. Only the legacy
/// selector leaves items outside the policy bounds, so the policy caps apply there.
fn pack_verification_budget(
    policy: &SelectionPolicy,
    delivered: usize,
    direct_changed: bool,
) -> EvidenceBudget {
    if direct_changed || policy.fragment_relevance {
        EvidenceBudget {
            max_bytes: usize::MAX,
            max_items: delivered.max(1),
        }
    } else {
        EvidenceBudget {
            max_bytes: policy.byte_budget,
            max_items: policy.item_budget,
        }
    }
}

fn select_and_rank_context_items(
    items: Vec<ContextItem>,
    coverage_group_ids: &[String],
) -> Vec<ContextItem> {
    let fragment_flow = super::selection::flag("ZVEC_RAG_FRAGMENT_FLOW");
    let mut deduped: Vec<ContextItem> = Vec::new();
    for item in items {
        let key = context_item_dedupe_key(&item, fragment_flow);
        if let Some(existing) = deduped
            .iter_mut()
            .find(|candidate| context_item_dedupe_key(candidate, fragment_flow) == key)
        {
            merge_query_group_matches(&mut existing.query_groups, &item.query_groups);
            existing.matched_by = merged_matched_by(&existing.query_groups);
        } else {
            deduped.push(item);
        }
    }
    let mut globally_ranked = deduped.clone();
    globally_ranked.sort_by(|left, right| compare_global_rank(left, right, fragment_flow));
    let mut selected = HashSet::<String>::new();
    let mut prioritized = Vec::new();

    for group_id in coverage_group_ids {
        if prioritized.len() >= DEFAULT_CONTEXT_PRIORITY_LIMIT {
            break;
        }
        let mut candidates = deduped
            .iter()
            .filter(|item| !selected.contains(&context_item_dedupe_key(item, fragment_flow)))
            .filter(|item| query_group_match(item, group_id).is_some())
            .cloned()
            .collect::<Vec<_>>();
        candidates.sort_by(|left, right| compare_group_rank(left, right, group_id, fragment_flow));
        if let Some(mut candidate) = candidates.into_iter().next() {
            selected.insert(context_item_dedupe_key(&candidate, fragment_flow));
            candidate.selection_reason = Some(ContextSelectionReason::Coverage);
            candidate.coverage_group = Some(group_id.clone());
            prioritized.push(candidate);
        }
    }
    for mut candidate in globally_ranked.iter().cloned() {
        if prioritized.len() >= DEFAULT_CONTEXT_PRIORITY_LIMIT {
            break;
        }
        let key = context_item_dedupe_key(&candidate, fragment_flow);
        if selected.insert(key) {
            candidate.selection_reason = Some(ContextSelectionReason::GlobalFill);
            candidate.coverage_group = None;
            prioritized.push(candidate);
        }
    }
    prioritized.extend(
        globally_ranked
            .into_iter()
            .filter(|item| !selected.contains(&context_item_dedupe_key(item, fragment_flow))),
    );
    for (index, item) in prioritized.iter_mut().enumerate() {
        item.rank = index + 1;
    }
    prioritized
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

fn compare_global_rank(
    left: &ContextItem,
    right: &ContextItem,
    fragment_flow: bool,
) -> std::cmp::Ordering {
    global_rrf_score(right)
        .total_cmp(&global_rrf_score(left))
        .then_with(|| best_group_rank(left).cmp(&best_group_rank(right)))
        .then_with(|| first_group_number(left).cmp(&first_group_number(right)))
        .then_with(|| {
            context_item_dedupe_key(left, fragment_flow)
                .cmp(&context_item_dedupe_key(right, fragment_flow))
        })
}

fn global_rrf_score(item: &ContextItem) -> f64 {
    item.query_groups
        .iter()
        .map(|group| 1.0 / (CONTEXT_GROUP_RRF_K + rank_as_f64(group.rank)))
        .sum()
}

fn compare_group_rank(
    left: &ContextItem,
    right: &ContextItem,
    group_id: &str,
    fragment_flow: bool,
) -> std::cmp::Ordering {
    let left_rank = query_group_match(left, group_id).map_or(usize::MAX, |group| group.rank);
    let right_rank = query_group_match(right, group_id).map_or(usize::MAX, |group| group.rank);
    left_rank
        .cmp(&right_rank)
        .then_with(|| compare_global_rank(left, right, fragment_flow))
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

pub(super) fn context_item_dedupe_key(item: &ContextItem, fragment_flow: bool) -> String {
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


/// `ZVEC_RAG_MEMBER_COMPLETE` (off by default): extend a delivered fragment slice outward inside
/// its own entity by at most [`MEMBER_COMPLETE_MAX_EXTRA_BYTES`] bytes, so the answer is not cut
/// off by a window that ends mid-member. This is a *bounded neighbourhood* rule, not "deliver the
/// whole entity": the cap keeps a 34 KB class from displacing the rest of the pack.
///
/// Motivation (measured, 240-case set, 2026-12-01): of the 14 447 B that reach a loaded entity and
/// then stop, 99,96 % sit in regions of that entity that no window covers, and 63 % are within
/// 2 KB of the nearest window; 70 % of the band is in two 34-41 KB C# classes.
const MEMBER_COMPLETE_SWITCH: &str = "ZVEC_RAG_MEMBER_COMPLETE";
/// Largest number of extra bytes one item may gain from the extension.
const MEMBER_COMPLETE_MAX_EXTRA_BYTES: usize = 2048;

fn member_complete_mode() -> bool {
    matches!(
        super::selection::parse_flag(env::var(MEMBER_COMPLETE_SWITCH).ok().as_deref()),
        Some(true)
    )
}

/// Expands `[start, end)` outward inside `text`, forward first, for at most `max_extra` bytes.
/// Stays inside the buffer, snaps to UTF-8 boundaries, and never shrinks the input span.
fn extend_span(
    text: &str,
    start: usize,
    end: usize,
    max_extra: usize,
    enabled: bool,
) -> (usize, usize) {
    if !enabled || max_extra == 0 || end <= start || end > text.len() {
        return (start, end);
    }
    let mut new_end = (end + max_extra).min(text.len());
    while new_end > end && !text.is_char_boundary(new_end) {
        new_end -= 1;
    }
    let remaining = max_extra.saturating_sub(new_end - end);
    let mut new_start = start.saturating_sub(remaining);
    while new_start < start && !text.is_char_boundary(new_start) {
        new_start += 1;
    }
    (new_start, new_end)
}

/// `ZVEC_RAG_MEMBER_COMPLETE_BYTES` overrides the per-item cap for dose-response runs; anything
/// unparsable or above [`MEMBER_COMPLETE_MAX_EXTRA_BYTES`] falls back to the constant.
fn member_complete_budget() -> usize {
    env::var("ZVEC_RAG_MEMBER_COMPLETE_BYTES")
        .ok()
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .filter(|value| *value > 0 && *value <= MEMBER_COMPLETE_MAX_EXTRA_BYTES)
        .unwrap_or(MEMBER_COMPLETE_MAX_EXTRA_BYTES)
}

/// `ZVEC_RAG_MEMBER_COMPLETE_MIN_ENTITY` (default 0): only widen when the enclosing entity is at
/// least this large. Set to `8192` to keep the widening away from small entities, where it can only
/// displace gold; 70 % of the slice band lives in two 34-41 KB classes.
fn member_complete_min_entity() -> usize {
    env::var("ZVEC_RAG_MEMBER_COMPLETE_MIN_ENTITY")
        .ok()
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

fn member_complete_span(text: &str, start: usize, end: usize, enabled: bool) -> (usize, usize) {
    if !enabled || text.len() < member_complete_min_entity() {
        return (start, end);
    }
    extend_span(text, start, end, member_complete_budget(), true)
}

#[cfg(test)]
mod member_complete_tests {
    use super::{extend_span, MEMBER_COMPLETE_MAX_EXTRA_BYTES};

    #[test]
    fn disabled_is_a_no_op() {
        assert_eq!(extend_span("abcdefghij", 2, 5, 4, false), (2, 5));
    }

    #[test]
    fn extends_forward_first_then_backward() {
        // 10 bytes, span [2,5): four extra bytes go forward to 9, so nothing is left for the start.
        assert_eq!(extend_span("abcdefghij", 2, 5, 4, true), (2, 9));
        // Near the end of the buffer the remainder comes off the front instead.
        assert_eq!(extend_span("abcdefghij", 2, 9, 4, true), (0, 10));
    }

    #[test]
    fn clamps_to_the_buffer() {
        assert_eq!(extend_span("abcdef", 4, 6, 100, true), (0, 6));
    }

    #[test]
    fn respects_utf8_boundaries() {
        let text = "aé👋z"; // 1 + 2 + 4 + 1 bytes
        let (start, end) = extend_span(text, 1, 3, 2, true);
        assert!(text.is_char_boundary(start) && text.is_char_boundary(end));
        assert!(end <= text.len());
    }

    #[test]
    fn cap_is_two_kibibytes() {
        assert_eq!(MEMBER_COMPLETE_MAX_EXTRA_BYTES, 2048);
        let text = "x".repeat(8192);
        assert_eq!(extend_span(&text, 100, 200, MEMBER_COMPLETE_MAX_EXTRA_BYTES, true), (100, 2248));
    }
}
/// `ZVEC_RAG_DECLARATION_UNIT` (off by default): deliver the enclosing declaration of a matched
/// fragment when it fits [`DECLARATION_UNIT_MAX_BYTES`], instead of only the fragment slice.
/// `placebo` runs the same gate with the same budget but delivers a shifted window instead.
const DECLARATION_UNIT_SWITCH: &str = "ZVEC_RAG_DECLARATION_UNIT";
/// Largest enclosing declaration the gate delivers whole.
const DECLARATION_UNIT_MAX_BYTES: usize = 8 * 1024;

/// Three-way gate mode. `Placebo` is the control arm: identical budget and delivery shape, but the
/// range is wrong - see [`placebo_window`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DeclarationUnit {
    Off,
    On,
    Placebo,
}

fn declaration_unit_mode() -> DeclarationUnit {
    declaration_unit_switch(env::var(DECLARATION_UNIT_SWITCH).ok().as_deref())
}

/// Resolves the gate in one place. `placebo` (case-insensitive, surrounding whitespace ignored)
/// selects the wrong-range arm; the strict `selection::parse_flag` parser selects
/// [`DeclarationUnit::On`] for `1`/`true`/`yes`/`on`; unset, `0`/`false`/`no`/`off`/empty and any
/// unrecognised value are [`DeclarationUnit::Off`]. Takes an injected value so the three-way
/// resolution is unit-testable without mutating the process environment.
fn declaration_unit_switch(raw: Option<&str>) -> DeclarationUnit {
    if raw.is_some_and(|value| value.trim().eq_ignore_ascii_case("placebo")) {
        return DeclarationUnit::Placebo;
    }
    match super::selection::parse_flag(raw) {
        Some(true) => DeclarationUnit::On,
        Some(false) | None => DeclarationUnit::Off,
    }
}

/// Byte length covered by an entity source range, or `None` when it is unbounded.
fn range_byte_len(range: &Range) -> Option<usize> {
    match range {
        Range::Text(range) => range
            .end_byte_offset()
            .checked_sub(range.start_byte_offset()),
        Range::Byte(range) => {
            usize::try_from(range.end_offset().checked_sub(range.start_offset())?).ok()
        }
        Range::Full => None,
    }
}

/// The whole range of a loaded entity that fits the declaration cap, or `None` when the entity is
/// larger or unbounded (a `Range::Full` entity has no delivery bound to check).
fn declaration_unit_range(entity_source: &Range) -> Option<ContentRange> {
    (range_byte_len(entity_source)? <= DECLARATION_UNIT_MAX_BYTES)
        .then_some((*entity_source).into())
}

/// Files above this size are not read for the placebo window; the gate keeps the `on` delivery.
const PLACEBO_MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Placebo deliveries that fell back to `on` (file not larger than the declaration, size guard,
/// unreadable/non-UTF-8 source, or no boundary-safe window). The debug log is the production
/// signal; the counter lets the fallback tests assert the path was taken.
static PLACEBO_DEGENERATE_FALLBACKS: AtomicU64 = AtomicU64::new(0);

fn placebo_degenerate(reason: &'static str, file_len: u64, declaration_len: usize) {
    PLACEBO_DEGENERATE_FALLBACKS.fetch_add(1, Ordering::Relaxed);
    tracing::debug!(
        mode = "placebo",
        fallback = reason,
        file_bytes = file_len,
        declaration_bytes = declaration_len,
        "declaration-unit placebo degrades to on"
    );
}

/// Absolute on-disk byte offsets of the declaration (entity source range) as `[start, end)`.
fn declaration_file_offsets(range: &Range) -> Option<(usize, usize)> {
    match range {
        Range::Text(range) => Some((range.start_byte_offset(), range.end_byte_offset())),
        Range::Byte(range) => Some((
            usize::try_from(range.start_offset()).ok()?,
            usize::try_from(range.end_offset()).ok()?,
        )),
        Range::Full => None,
    }
}

/// Deterministic placebo window in on-disk file byte coordinates.
///
/// `declaration` is `[decl_start, decl_end)`, `L` is its length and `file_len > L` is required.
/// The nominal start is `(decl_end + L) mod (file_len - L)`, which keeps `start + L <= file_len`;
/// when the window still overlaps the declaration it is advanced once by `L` modulo
/// `(file_len - L)`. The result is then snapped to UTF-8 boundaries by the caller (inward).
/// For `file_len >= 3 * L` the window is disjoint from the declaration; `2 * L <= file_len < 3 * L`
/// can still leave it overlapping, which the gate accepts as the spec's single-advance rule.
fn placebo_start(declaration: (usize, usize), declaration_len: usize, file_len: usize) -> usize {
    let modulus = file_len - declaration_len;
    let mut start = declaration.1.saturating_add(declaration_len) % modulus;
    if start < declaration.1 && start.saturating_add(declaration_len) > declaration.0 {
        start = start.saturating_add(declaration_len) % modulus;
    }
    start
}

/// Reads the source file and cuts the placebo window `[start, start + L)` out of it, in on-disk
/// coordinates. Returns `None` (and records a degenerate fallback) when there is no usable window,
/// in which case the gate keeps the `on` delivery. `Image` content has no on-disk text to slice.
fn placebo_target(
    hit: &SearchHit,
    workspace_root: &Path,
    entity_source: &Range,
    excerpt_range: Option<ContentRange>,
    declaration_len: usize,
) -> Option<ContextItemTarget> {
    if matches!(hit.entity.content(), Content::Image(_)) {
        placebo_degenerate("image_content", 0, declaration_len);
        return None;
    }
    let path = workspace_root.join(hit.file.relative_path().as_ref());
    let metadata = fs::metadata(&path).ok()?;
    if metadata.len() > PLACEBO_MAX_FILE_BYTES {
        placebo_degenerate("file_over_size_guard", metadata.len(), declaration_len);
        return None;
    }
    let bytes = fs::read(&path).ok()?;
    let file_len = bytes.len();
    if file_len <= declaration_len {
        placebo_degenerate(
            "file_not_larger_than_declaration",
            file_len as u64,
            declaration_len,
        );
        return None;
    }
    let text = std::str::from_utf8(&bytes).ok()?;
    let declaration = declaration_file_offsets(entity_source)?;
    let start = placebo_start(declaration, declaration_len, file_len);
    // Keep the window inside the file, then snap inward so no character is split.
    let mut start = start.min(file_len - declaration_len);
    let mut end = (start + declaration_len).min(file_len);
    while start < end && !text.is_char_boundary(start) {
        start += 1;
    }
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    if end <= start {
        placebo_degenerate("no_boundary_safe_window", file_len as u64, declaration_len);
        return None;
    }
    let lines = crate::utils::line_byte_offsets(text);
    let range = crate::utils::text_range_from_offsets(text, &lines, start, end).ok()?;
    Some(ContextItemTarget {
        content: text.get(start..end)?.to_owned(),
        content_range: Range::Text(range).into(),
        content_role: ContextContentRole::Source,
        excerpt_range,
    })
}

fn context_item_target(
    hit: &SearchHit,
    workspace_root: &Path,
) -> Result<ContextItemTarget, EngineError> {
    context_item_target_with(hit, workspace_root, declaration_unit_mode())
}

fn context_item_target_with(
    hit: &SearchHit,
    workspace_root: &Path,
    declaration_unit: DeclarationUnit,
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
    let mut extended_range: Option<ContentRange> = None;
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
            let (matched_start, matched_end) = (start, end);
            let (start, end) = member_complete_span(text, start, end, member_complete_mode());
            let widened = start != matched_start || end != matched_end;
            let content = crate::utils::slice_text(text, start, end).map_err(invalid_fragment)?;
            let lines = crate::utils::line_byte_offsets(text);
            let map_source = |range| -> Result<TextRange, EngineError> {
                match entity_source {
                    Range::Full => Ok(range),
                    Range::Text(origin) => {
                        crate::utils::map_text_range(range, origin).map_err(invalid_fragment)
                    }
                    Range::Byte(_) => Err(invalid_fragment(EngineError::invalid_argument(
                        "fragment content coordinates cannot be mapped to this entity source",
                    ))),
                }
            };
            let delivered = map_source(
                crate::utils::text_range_from_offsets(text, &lines, start, end)
                    .map_err(invalid_fragment)?,
            )?;
            // The excerpt stays the matched fragment so downstream coverage/answerability logic
            // still sees which bytes the query actually hit; only the delivered range widens.
            let excerpt = if widened {
                map_source(
                    crate::utils::text_range_from_offsets(text, &lines, matched_start, matched_end)
                        .map_err(invalid_fragment)?,
                )?
            } else {
                delivered
            };
            if widened {
                extended_range = Some(Range::Text(delivered).into());
            }
            (content.to_owned(), Some(Range::Text(excerpt).into()))
        }
        _ => {
            return Err(invalid_fragment(EngineError::invalid_argument(
                "fragments use Full or entity-relative byte ranges for text and code; images require Full",
            )));
        }
    };
    // Gated delivery unit: a bounded enclosing declaration is delivered whole, with the matched
    // fragment kept as the excerpt. Everything else (selection, budgets, overlay, writer) is
    // untouched; the fragment slice below stays byte-for-byte the default behaviour.
    if declaration_unit != DeclarationUnit::Off
        && let Some(declaration_range) = declaration_unit_range(&entity_source)
    {
        if declaration_unit == DeclarationUnit::Placebo
            && let Some(declaration_len) = range_byte_len(&entity_source)
            && let Some(target) = placebo_target(
                hit,
                workspace_root,
                &entity_source,
                excerpt_range.clone(),
                declaration_len,
            )
        {
            return Ok(target);
        }
        return Ok(ContextItemTarget {
            content: content_to_text(hit.entity.content()),
            content_range: declaration_range,
            content_role: ContextContentRole::Source,
            excerpt_range,
        });
    }
    Ok(ContextItemTarget {
        content,
        content_range: extended_range.unwrap_or_else(|| {
            excerpt_range
                .clone()
                .unwrap_or_else(|| entity_source.into())
        }),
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
        return if sha256_hex(&bytes) == *expected {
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
mod tests {
    use std::{
        env, fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    use crate::api::context::{
        ContextOptions,
        options::{ContextBudget, ContextRoute, ContextRouteMode},
        result::{
            ContentRange, ContextContentRole, ContextGapCode, ContextItem, ContextItemKind,
            ContextItemStatus, ContextQueryGroupMatch, ContextQueryGroupRole,
            ContextSelectionReason, ContextStatus, MatchedBy,
        },
    };

    use super::SelectionPolicy;
    use super::{
        apply_request_budget, clip_fragment_overlap, clip_fragment_overlap_with_report,
        context_status, coverage_budget_select, delivered_surface, fragment_budget_select,
        fragment_budgets, normalize_context_request, pack_verification_budget, rag_budget_select,
        resolve_pack_path, select_and_rank_context_items, selection_diagnostics,
        verify_delivered_ranges, write_verified_pack,
    };
    use crate::pipelines::indexed_search::pipeline::SearchHit;
    use crate::pipelines::indexed_search::selection::{DEFAULT_BYTE_BUDGET, DEFAULT_ITEM_BUDGET};
    use crate::pipelines::indexed_search::stage_trace::StageTrace;

    /// Policy used by the selector-level tests: fragment recovery enabled, everything else off.
    fn fragment_policy() -> SelectionPolicy {
        SelectionPolicy::from_lookup(|name| {
            (name == "ZVEC_RAG_FRAGMENT_RELEVANCE").then(|| "1".to_owned())
        })
    }

    #[test]
    fn best_fragment_preserves_original_content_and_source_range() {
        use crate::{
            domain::{
                ByteRange, Content, Entity, EntityFragment, EntityId, FileId, FileIndexStatus,
                FileRecord, FileSnapshot, FragmentId, Range, TextRange,
            },
            pipelines::indexed_search::pipeline::{SearchEvidence, SearchHit, SearchPlanResult},
        };
        let file_id = FileId::new(1);
        let source = "A中😀\r\nβeta\n尾";
        let source_range = Range::Text(
            TextRange::from_coordinates(9, 9 + source.len(), 2, 4, 2, 3).expect("range"),
        );
        let fragment_range = Range::Byte(ByteRange::new(1, 12).expect("ordered byte offsets"));
        let fragment_source_range = Range::Text(
            TextRange::from_coordinates(10, 21, 2, 3, 3, 2).expect("fragment source range"),
        );
        let content = Content::Text(source.into());
        let entity_id = EntityId::new(file_id, &content, source_range).expect("entity id");
        let fragment = EntityFragment {
            id: FragmentId::new(&entity_id, 0),
            range: fragment_range,
        };
        let full = EntityFragment {
            id: FragmentId::new(&entity_id, 1),
            range: Range::Full,
        };
        let mut hit = SearchHit {
            entity: Entity::new(
                entity_id,
                file_id,
                source_range,
                content,
                None,
                vec![fragment.clone(), full.clone()],
            )
            .expect("entity"),
            file: FileRecord::new(
                file_id,
                crate::domain::SourcePath::new("file.txt").expect("source path"),
                FileSnapshot {
                    size_bytes: (9 + source.len()) as u64,
                    modified_epoch_ms: None,
                    content_hash: None,
                },
                FileIndexStatus::NotIndexed,
            )
            .expect("file"),
            evidence: vec![
                SearchEvidence { fragment },
                SearchEvidence { fragment: full },
            ],
            rank: 1,
            score: 1.0,
            matched_by: MatchedBy::Fts,
            signals: None,
            trace: None,
        };
        let target =
            super::context_item_target(&hit, std::path::Path::new(".")).expect("fragment content");
        assert_eq!(target.content_role, ContextContentRole::Source);
        assert_eq!(target.content, "中😀\r\nβ");
        assert_eq!(target.excerpt_range, Some(fragment_source_range.into()));
        assert_eq!(target.content_range, fragment_source_range.into());
        assert_eq!(hit.entity.content(), &Content::Text(source.into()));
        let search = SearchPlanResult {
            routes: Vec::new(),
            hits: vec![hit.clone()],
            timings: Vec::new(),
        };
        let request = normalize_context_request(&ContextOptions {
            query: Some("source".into()),
            ..ContextOptions::default()
        })
        .expect("request");
        let items = super::search_plan_to_context_items(
            &search,
            std::path::Path::new("."),
            &request.groups[0],
        )
        .expect("context items");
        assert_eq!(items[0].range, source_range.into());
        assert_eq!(items[0].excerpt_range, Some(fragment_source_range.into()));
        assert_eq!(items[0].content_range, fragment_source_range.into());
        assert_eq!(items[0].content, "中😀\r\nβ");
        hit.evidence.reverse();
        let target =
            super::context_item_target(&hit, std::path::Path::new(".")).expect("full content");
        assert_eq!(target.content, source);
        assert_eq!(target.content_range, source_range.into());
        assert_eq!(
            target.excerpt_range, None,
            "full fragments do not create an excerpt range"
        );
        hit.evidence[0].fragment.range =
            Range::Byte(ByteRange::new(0, 999).expect("ordered byte offsets"));
        let error = super::context_item_target(&hit, std::path::Path::new("."))
            .err()
            .expect("invalid fragment must fail");
        assert_eq!(error.code(), crate::EngineError::STORAGE_FAILURE);
    }

    /// One entity spanning all of `source`, with a single byte-range fragment over `needle`.
    fn declaration_hit(source: &str, needle: std::ops::Range<usize>) -> SearchHit {
        use crate::domain::Range;

        let lines = crate::utils::line_byte_offsets(source);
        let source_range = Range::Text(
            crate::utils::text_range_from_offsets(source, &lines, 0, source.len())
                .expect("entity range"),
        );
        declaration_entity_hit(source, source_range, needle)
    }

    /// One entity whose content is all of `source` but whose source range is `entity_range`,
    /// with a single byte-range fragment over `needle` (offsets into the content).
    fn declaration_entity_hit(
        source: &str,
        entity_range: crate::domain::Range,
        needle: std::ops::Range<usize>,
    ) -> SearchHit {
        use crate::{
            domain::{
                ByteRange, Content, Entity, EntityFragment, EntityId, FileId, FileIndexStatus,
                FileRecord, FileSnapshot, FragmentId, Range, SourcePath,
            },
            pipelines::indexed_search::pipeline::SearchEvidence,
        };
        let file_id = FileId::new(1);
        let content = Content::Text(source.to_owned());
        let entity_id = EntityId::new(file_id, &content, entity_range).expect("entity id");
        let fragment = EntityFragment {
            id: FragmentId::new(&entity_id, 0),
            range: Range::Byte(
                ByteRange::new(needle.start as u64, needle.end as u64).expect("fragment range"),
            ),
        };
        SearchHit {
            entity: Entity::new(
                entity_id,
                file_id,
                entity_range,
                content,
                None,
                vec![fragment.clone()],
            )
            .expect("entity"),
            file: FileRecord::new(
                file_id,
                SourcePath::new("sample.cs").expect("source path"),
                FileSnapshot {
                    size_bytes: source.len() as u64,
                    modified_epoch_ms: None,
                    content_hash: None,
                },
                FileIndexStatus::NotIndexed,
            )
            .expect("file"),
            evidence: vec![SearchEvidence { fragment }],
            rank: 1,
            score: 1.0,
            matched_by: MatchedBy::Fts,
            signals: None,
            trace: None,
        }
    }

    const DECLARATION_SOURCE: &str = "class A\n{\n    int needle = 1;\n}\n";

    /// Scratch workspace holding `sample.cs` so the file-based placebo arm has a real source.
    struct TempWorkspace {
        path: PathBuf,
    }

    impl TempWorkspace {
        fn new(label: &str, file: &[u8]) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "zg-declaration-unit-{}-{}-{label}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("temp workspace");
            fs::write(path.join("sample.cs"), file).expect("temp source file");
            Self { path }
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn declaration_unit_off_delivers_the_fragment_slice() {
        let hit = declaration_hit(DECLARATION_SOURCE, 18..24);
        let target = super::context_item_target_with(
            &hit,
            std::path::Path::new("."),
            super::DeclarationUnit::Off,
        )
        .expect("fragment target");
        assert_eq!(target.content, "needle");
        assert!(matches!(
            &target.content_range,
            ContentRange::Text {
                start_line: 3,
                end_line: 3,
                start_byte_offset: 18,
                end_byte_offset: 24,
                start_byte_column: 8,
                end_byte_column: 14,
            }
        ));
        assert_eq!(target.excerpt_range, Some(target.content_range.clone()));
    }

    #[test]
    fn declaration_unit_on_delivers_the_whole_small_declaration() {
        let hit = declaration_hit(DECLARATION_SOURCE, 18..24);
        let target = super::context_item_target_with(
            &hit,
            std::path::Path::new("."),
            super::DeclarationUnit::On,
        )
        .expect("declaration target");
        assert_eq!(target.content, DECLARATION_SOURCE);
        assert!(matches!(
            &target.content_range,
            ContentRange::Text {
                start_line: 1,
                end_line: 5,
                start_byte_offset: 0,
                end_byte_offset,
                ..
            } if *end_byte_offset == DECLARATION_SOURCE.len()
        ));
        assert!(matches!(
            &target.excerpt_range,
            Some(ContentRange::Text {
                start_line: 3,
                end_line: 3,
                start_byte_offset: 18,
                end_byte_offset: 24,
                ..
            })
        ));
    }

    #[test]
    fn declaration_unit_over_the_cap_keeps_the_fragment_slice() {
        use crate::domain::{Range, TextRange};

        let padding = "    // filler line\n".repeat(600);
        let source = format!("class A\n{{\n    int needle = 1;\n}}\n{padding}");
        assert!(source.len() > super::DECLARATION_UNIT_MAX_BYTES);
        let start = source.find("needle").expect("needle");
        let hit = declaration_hit(&source, start..start + 6);
        let target = super::context_item_target_with(
            &hit,
            std::path::Path::new("."),
            super::DeclarationUnit::On,
        )
        .expect("fragment target");
        assert_eq!(target.content, "needle");
        assert!(matches!(
            &target.content_range,
            ContentRange::Text {
                start_byte_offset,
                end_byte_offset,
                ..
            } if *start_byte_offset == start && *end_byte_offset == start + 6
        ));
        assert_eq!(target.excerpt_range, Some(target.content_range.clone()));

        let at_cap = Range::Text(
            TextRange::from_coordinates(
                0,
                super::DECLARATION_UNIT_MAX_BYTES,
                1,
                2,
                0,
                super::DECLARATION_UNIT_MAX_BYTES - 2,
            )
            .expect("at-cap range"),
        );
        assert!(super::declaration_unit_range(&at_cap).is_some());
        let over_cap = Range::Text(
            TextRange::from_coordinates(
                0,
                super::DECLARATION_UNIT_MAX_BYTES + 1,
                1,
                2,
                0,
                super::DECLARATION_UNIT_MAX_BYTES - 1,
            )
            .expect("over-cap range"),
        );
        assert!(super::declaration_unit_range(&over_cap).is_none());
    }

    #[test]
    fn declaration_unit_switch_is_off_for_unset_and_falsy_values() {
        assert_eq!(
            super::declaration_unit_switch(None),
            super::DeclarationUnit::Off
        );
        for raw in ["0", "false", "no", "off", "", "maybe"] {
            assert_eq!(
                super::declaration_unit_switch(Some(raw)),
                super::DeclarationUnit::Off,
                "{raw:?}"
            );
        }
    }

    #[test]
    fn declaration_unit_switch_resolves_on_and_placebo() {
        for raw in ["1", "true", "yes", "on"] {
            assert_eq!(
                super::declaration_unit_switch(Some(raw)),
                super::DeclarationUnit::On,
                "{raw:?}"
            );
        }
        for raw in ["placebo", "PLACEBO", " placebo "] {
            assert_eq!(
                super::declaration_unit_switch(Some(raw)),
                super::DeclarationUnit::Placebo,
                "{raw:?}"
            );
        }
    }

    #[test]
    fn declaration_unit_placebo_delivers_a_file_window_not_the_declaration() {
        let declaration_len = DECLARATION_SOURCE.len();
        let file = DECLARATION_SOURCE.repeat(4);
        assert!(file.len() >= 2 * declaration_len);
        let workspace = TempWorkspace::new("file-window", file.as_bytes());
        // Real shape: the entity content is exactly its source range; only the file is larger.
        let hit = declaration_hit(DECLARATION_SOURCE, 18..24);

        let on = super::context_item_target_with(&hit, &workspace.path, super::DeclarationUnit::On)
            .expect("on target");
        let placebo =
            super::context_item_target_with(&hit, &workspace.path, super::DeclarationUnit::Placebo)
                .expect("placebo target");

        let (
            ContentRange::Text {
                start_byte_offset: on_start,
                end_byte_offset: on_end,
                ..
            },
            ContentRange::Text {
                start_byte_offset: placebo_start,
                end_byte_offset: placebo_end,
                ..
            },
        ) = (&on.content_range, &placebo.content_range)
        else {
            panic!("both arms must deliver text ranges");
        };
        assert_eq!(
            (*on_start, *on_end),
            (0, declaration_len),
            "on delivers exactly the entity range"
        );
        assert_eq!(
            placebo_end - placebo_start,
            declaration_len,
            "placebo length equals on length"
        );
        assert_ne!(
            (placebo_start, placebo_end),
            (on_start, on_end),
            "placebo must not reuse the declaration range"
        );
        assert!(
            *placebo_start >= *on_end || *placebo_end <= *on_start,
            "placebo range {placebo_start}..{placebo_end} must not overlap on range {on_start}..{on_end}"
        );
        assert_eq!(placebo.content, DECLARATION_SOURCE);
        assert_eq!(placebo.excerpt_range, on.excerpt_range);
    }

    #[test]
    fn declaration_unit_placebo_falls_back_when_the_file_is_not_larger() {
        let workspace = TempWorkspace::new("tiny-file", DECLARATION_SOURCE.as_bytes());
        let hit = declaration_hit(DECLARATION_SOURCE, 18..24);
        let before = super::PLACEBO_DEGENERATE_FALLBACKS.load(Ordering::Relaxed);
        let target =
            super::context_item_target_with(&hit, &workspace.path, super::DeclarationUnit::Placebo)
                .expect("placebo target");
        let after = super::PLACEBO_DEGENERATE_FALLBACKS.load(Ordering::Relaxed);
        // file_len == declaration_len: degenerate to the `on` delivery and record the fallback.
        assert_eq!(target.content, DECLARATION_SOURCE);
        assert!(matches!(
            &target.content_range,
            ContentRange::Text {
                start_byte_offset: 0,
                end_byte_offset,
                ..
            } if *end_byte_offset == DECLARATION_SOURCE.len()
        ));
        assert!(after > before, "degenerate fallback must be recorded");
    }

    #[test]
    fn declaration_unit_placebo_snaps_a_mid_character_window() {
        let declaration = "class A\n"; // 8 bytes
        let declaration_len = declaration.len();
        let file = format!("{declaration}{}", "€".repeat(5));
        // Nominal start (8+8) % 15 = 1 overlaps, advance gives 9, which is inside the first €
        // (bytes 8..11). The delivered window must move inward to 11..17.
        assert_eq!(
            super::placebo_start((0, declaration_len), declaration_len, file.len()),
            9
        );
        assert!(!file.is_char_boundary(9));
        let workspace = TempWorkspace::new("mid-char", file.as_bytes());
        let hit = declaration_hit(declaration, 0..5);
        let target =
            super::context_item_target_with(&hit, &workspace.path, super::DeclarationUnit::Placebo)
                .expect("placebo target");
        let ContentRange::Text {
            start_byte_offset: start,
            end_byte_offset: end,
            ..
        } = &target.content_range
        else {
            panic!("placebo must deliver a text range");
        };
        assert!(
            file.is_char_boundary(*start) && file.is_char_boundary(*end),
            "window {start}..{end} splits a character"
        );
        assert!(*start < *end && *end <= file.len());
        assert_eq!(&file[*start..*end], target.content);
        assert_ne!((*start, *end), (0, declaration_len));
    }

    #[test]
    fn declaration_unit_placebo_over_the_cap_keeps_the_fragment_slice() {
        let padding = "    // filler line\n".repeat(600);
        let source = format!("class A\n{{\n    int needle = 1;\n}}\n{padding}");
        assert!(source.len() > super::DECLARATION_UNIT_MAX_BYTES);
        let start = source.find("needle").expect("needle");
        let hit = declaration_hit(&source, start..start + 6);
        let target = super::context_item_target_with(
            &hit,
            std::path::Path::new("."),
            super::DeclarationUnit::Placebo,
        )
        .expect("fragment target");
        assert_eq!(target.content, "needle");
        assert!(matches!(
            &target.content_range,
            ContentRange::Text {
                start_byte_offset,
                end_byte_offset,
                ..
            } if *start_byte_offset == start && *end_byte_offset == start + 6
        ));
        assert_eq!(target.excerpt_range, Some(target.content_range.clone()));
    }

    #[test]
    fn markdown_eof_fragments_keep_their_own_source_coordinates() {
        use crate::{
            domain::{
                Content, Entity, EntityFragment, EntityId, FileFormat, FileId, FileIndexStatus,
                FileRecord, FileSnapshot, FragmentId, Range, SourcePath,
            },
            extraction::{ChunkOptions, TextSource, extract_for_indexing},
            pipelines::indexed_search::pipeline::{SearchEvidence, SearchHit},
        };
        for newline in ["", "\n", "\r\n"] {
            let source = format!("# Heading\nprefix {} needle{newline}", "x".repeat(5_000));
            let input = TextSource {
                relative_path: SourcePath::new("sample.md").expect("source path"),
                formats: vec![FileFormat::Markdown],
                text: source.clone(),
            };
            let extracted = extract_for_indexing(&input, ChunkOptions::default())
                .expect("default Markdown extraction")
                .fragments
                .remove(0);
            let file_id = FileId::new(1);
            let id = EntityId::new(file_id, &extracted.content, extracted.source_range)
                .expect("entity ID");
            let fragment = EntityFragment {
                id: FragmentId::new(&id, 0),
                range: extracted.fragments.last().expect("EOF fragment").range,
            };
            let Range::Byte(bytes) = fragment.range else {
                panic!("chunked source")
            };
            let hit = SearchHit {
                entity: Entity::new(
                    id,
                    file_id,
                    extracted.source_range,
                    extracted.content,
                    extracted.metadata,
                    vec![fragment.clone()],
                )
                .expect("entity"),
                file: FileRecord::new(
                    file_id,
                    input.relative_path,
                    FileSnapshot {
                        size_bytes: source.len() as u64,
                        modified_epoch_ms: None,
                        content_hash: None,
                    },
                    FileIndexStatus::NotIndexed,
                )
                .expect("file"),
                evidence: vec![SearchEvidence { fragment }],
                rank: 1,
                score: 1.0,
                matched_by: MatchedBy::Fts,
                signals: None,
                trace: None,
            };
            let target = super::context_item_target(&hit, std::path::Path::new("."))
                .expect("source fragment");
            let start = usize::try_from(bytes.start_offset()).expect("start");
            let end = usize::try_from(bytes.end_offset()).expect("end");
            assert!(start > "# Heading\nprefix ".len());
            assert_eq!(target.content, source[start..end]);
            assert_eq!(target.content_range.start_line(), Some(2));
            assert_eq!(target.content_range.last_line(), Some(2));
            assert_eq!(target.excerpt_range, Some(target.content_range));
            assert_eq!(target.content.ends_with('\n'), !newline.is_empty());
            assert!(matches!(hit.entity.content(), Content::Text(_)));
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The complete fixture keeps relocation, subdirectory lookup, and freshness checks in one scenario"
    )]
    fn resolves_context_paths_and_freshness_after_workspace_relocation() {
        use crate::{
            domain::{
                Content, Entity, EntityFragment, EntityId, FileId, FileIndexStatus, FileRecord,
                FileSnapshot, FragmentId, IndexDescriptor, IndexState, Range, TextRange, Workspace,
                WorkspaceLayout,
                model::{EmbeddingMetric, EmbeddingModelInfo},
            },
            pipelines::indexed_search::pipeline::{SearchHit, SearchPlanResult},
            utils::sha256_hex,
        };

        let directory = tempfile::tempdir().expect("temporary directory");
        let base = directory.path().canonicalize().expect("source parent");
        let original_root = base.join("original");
        let moved_root = base.join("moved");
        std::fs::create_dir_all(original_root.join("src")).expect("source directory");
        let content = "source contents";
        std::fs::write(original_root.join("src/file.txt"), content).expect("source file");
        let source = FileRecord::new(
            FileId::new(1),
            crate::domain::SourcePath::new("src/file.txt").expect("source path"),
            FileSnapshot {
                size_bytes: content.len() as u64,
                modified_epoch_ms: None,
                content_hash: Some(sha256_hex(content.as_bytes())),
            },
            FileIndexStatus::NotIndexed,
        )
        .expect("file");
        let mut file = source.clone();
        file.set_index_status(FileIndexStatus::Indexed {
            indexed_epoch_ms: 0,
            entity_count: 1,
        })
        .expect("indexed file");
        let source_range = Range::Text(
            TextRange::from_coordinates(0, content.len(), 1, 1, 0, content.len()).expect("range"),
        );
        let content = Content::Text(content.to_owned());
        let id = EntityId::new(source.id(), &content, source_range).expect("entity id");
        let fragment = EntityFragment {
            id: FragmentId::new(&id, 0),
            range: Range::Full,
        };
        let search = SearchPlanResult {
            routes: Vec::new(),
            hits: vec![SearchHit {
                entity: Entity::new(id, source.id(), source_range, content, None, vec![fragment])
                    .expect("entity"),
                file: file.clone(),
                evidence: Vec::new(),
                rank: 1,
                score: 1.0,
                matched_by: MatchedBy::Fts,
                signals: None,
                trace: None,
            }],
            timings: Vec::new(),
        };
        let request = normalize_context_request(&ContextOptions {
            query: Some("source".to_owned()),
            ..ContextOptions::default()
        })
        .expect("request");
        let index = IndexState::Enabled(Box::new(
            IndexDescriptor::new(
                EmbeddingModelInfo::new(
                    crate::domain::model::ModelInfo::new(
                        "local".to_owned(),
                        "fixture".to_owned(),
                        [
                            crate::domain::ContentKind::Text,
                            crate::domain::ContentKind::Code,
                            crate::domain::ContentKind::Image,
                        ],
                        32,
                    )
                    .expect("valid model metadata"),
                    2,
                    EmbeddingMetric::Cosine,
                    None,
                    None,
                )
                .expect("valid embedding metadata"),
                std::collections::BTreeMap::new(),
                std::collections::BTreeMap::new(),
                crate::domain::FTS_CONFIG,
            )
            .expect("index descriptor"),
        ));

        let generation = uuid::Uuid::new_v4().to_string();
        for root in [&original_root, &moved_root] {
            if root == &moved_root {
                std::fs::rename(&original_root, &moved_root).expect("move workspace");
            }
            let workspace = Workspace::new(
                root,
                WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout"),
                crate::domain::ScanRules::default(),
                Some(crate::workspace::CURRENT_INDEX_VERSION),
                Some(generation.clone()),
                0,
                0,
                index.clone(),
            )
            .expect("workspace");
            // The request may start in a subdirectory; source paths retain the workspace base.
            let requested_root = root.join("src");
            let result = super::build_context_result(
                &requested_root,
                &workspace,
                &request,
                false,
                None,
                &request.groups,
                vec![search.clone()],
            )
            .expect("context result");
            assert_eq!(result.root, requested_root);
            let workspace_index = result.workspace_index.as_ref().expect("workspace index");
            assert_eq!(workspace_index.root, *root);
            assert_eq!(workspace_index.path, root.join(".zvec-grep"));
            assert_eq!(result.items[0].absolute_path, root.join("src/file.txt"));
            assert_eq!(result.items[0].relative_path, PathBuf::from("src/file.txt"));
            assert_eq!(result.items[0].status, ContextItemStatus::Fresh);
        }
        assert_eq!(
            super::file_freshness_status(&original_root, &file),
            ContextItemStatus::PossiblyStale
        );
        std::fs::write(moved_root.join("src/file.txt"), "changed contents")
            .expect("change moved source");
        assert_eq!(
            super::file_freshness_status(&moved_root, &file),
            ContextItemStatus::PossiblyStale
        );
        let mut future_indexed = file;
        future_indexed
            .set_index_status(FileIndexStatus::Indexed {
                indexed_epoch_ms: u64::MAX,
                entity_count: 1,
            })
            .expect("future indexed file");
        assert_eq!(
            super::file_freshness_status(&moved_root, &future_indexed),
            ContextItemStatus::PossiblyStale,
            "an index clock ahead of file mtime does not prove the source is unchanged"
        );
    }

    #[test]
    fn source_freshness_requires_a_snapshot_mismatch_or_missing_file() {
        use crate::domain::{FileId, FileIndexStatus, FileRecord, FileSnapshot, SourcePath};

        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("source.txt");
        std::fs::write(&path, "source contents").expect("source");
        let mut file = FileRecord::new(
            FileId::new(1),
            SourcePath::new("source.txt").expect("source path"),
            FileSnapshot {
                size_bytes: 15,
                modified_epoch_ms: None,
                content_hash: None,
            },
            FileIndexStatus::NotIndexed,
        )
        .expect("file");
        assert_eq!(
            super::file_freshness_status(directory.path(), &file),
            ContextItemStatus::Fresh,
            "missing index/mtime/hash proof is not evidence of an updated file"
        );
        file.set_snapshot(FileSnapshot {
            content_hash: Some(crate::utils::sha256_hex(b"source contents")),
            ..file.snapshot().clone()
        })
        .expect("file snapshot");
        assert_eq!(
            super::file_freshness_status(directory.path(), &file),
            ContextItemStatus::Fresh
        );
        std::fs::write(&path, "edited contents").expect("same-size update");
        assert_eq!(
            super::file_freshness_status(directory.path(), &file),
            ContextItemStatus::PossiblyStale
        );
        std::fs::remove_file(&path).expect("remove source");
        assert_eq!(
            super::file_freshness_status(directory.path(), &file),
            ContextItemStatus::PossiblyStale
        );
    }

    #[test]
    fn normalizes_primary_and_supplemental_query_groups_like_main() {
        let request = normalize_context_request(&ContextOptions {
            query: Some(" alpha ".to_owned()),
            queries: vec![" beta ".to_owned()],
            routes: vec![ContextRoute {
                mode: ContextRouteMode::Fts,
                query: " gamma ".to_owned(),
            }],
            ..ContextOptions::default()
        })
        .expect("normalized context request");

        assert_eq!(request.display_query, "alpha | beta");
        assert_eq!(request.groups.len(), 3);
        assert_eq!(request.groups[0].id, "Q1");
        assert_eq!(request.groups[0].role, ContextQueryGroupRole::Primary);
        assert_eq!(request.groups[0].routes.len(), 2);
        assert_eq!(request.groups[2].id, "Q3");
        assert_eq!(request.groups[2].role, ContextQueryGroupRole::Supplemental);
        assert_eq!(request.routes.len(), 5);
    }

    #[test]
    fn explicit_fts_route_without_query_does_not_add_a_vector_route() {
        let request = normalize_context_request(&ContextOptions {
            routes: vec![ContextRoute {
                mode: ContextRouteMode::Fts,
                query: "alpha".to_owned(),
            }],
            ..ContextOptions::default()
        })
        .expect("normalized context request");

        assert_eq!(request.groups.len(), 1);
        assert_eq!(request.groups[0].role, ContextQueryGroupRole::Supplemental);
        assert_eq!(request.groups[0].routes.len(), 1);
        assert_eq!(request.groups[0].routes[0].mode, ContextRouteMode::Fts);
        assert!(
            !request
                .routes
                .iter()
                .any(|route| route.mode == ContextRouteMode::Vector),
            "explicit FTS-only routes must not gain an implicit vector route"
        );
    }

    #[test]
    fn deduplicates_cross_group_hits_and_preserves_primary_coverage() {
        let items = vec![
            item("shared", group("Q1", 1, MatchedBy::Fts)),
            item("q1-only", group("Q1", 2, MatchedBy::Fts)),
            item("shared", group("Q2", 1, MatchedBy::Vector)),
            item("q2-only", group("Q2", 2, MatchedBy::Vector)),
        ];

        let selected = select_and_rank_context_items(items, &["Q1".to_owned(), "Q2".to_owned()]);

        assert_eq!(selected.len(), 3);
        assert_eq!(selected[0].entity_id.as_deref(), Some("shared"));
        assert_eq!(selected[0].query_groups.len(), 2);
        assert_eq!(selected[0].matched_by, MatchedBy::FtsAndVector);
        assert_eq!(
            selected[0].selection_reason,
            Some(ContextSelectionReason::Coverage)
        );
        assert_eq!(selected[0].coverage_group.as_deref(), Some("Q1"));
        assert_eq!(selected[1].entity_id.as_deref(), Some("q2-only"));
        assert_eq!(selected[1].coverage_group.as_deref(), Some("Q2"));
        assert_eq!(
            selected.iter().map(|item| item.rank).collect::<Vec<_>>(),
            [1, 2, 3]
        );
    }

    fn group(id: &str, rank: usize, matched_by: MatchedBy) -> ContextQueryGroupMatch {
        ContextQueryGroupMatch {
            id: id.to_owned(),
            query: id.to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank,
            matched_by,
        }
    }

    fn item(id: &str, query_group: ContextQueryGroupMatch) -> ContextItem {
        ContextItem {
            kind: ContextItemKind::IndexedEntity,
            rank: query_group.rank,
            absolute_path: PathBuf::from("/workspace/source.rs"),
            relative_path: PathBuf::from("source.rs"),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: 1,
                start_byte_column: 0,
                end_byte_column: 1,
            },
            content_range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: 1,
                start_byte_column: 0,
                end_byte_column: 1,
            },
            excerpt_range: None,
            match_ranges: Vec::new(),
            content: id.to_owned(),
            outline: None,
            content_role: Some(ContextContentRole::Source),
            status: ContextItemStatus::Fresh,
            score: Some(1.0),
            matched_by: query_group.matched_by,
            metadata: None,
            entity_id: Some(id.to_owned()),
            fragment_id: None,
            file_sha256: None,
            container: None,
            trace: None,
            query_groups: vec![query_group],
            selection_reason: None,
            coverage_group: None,
        }
    }
    #[test]
    fn fragment_selection_clips_only_duplicate_source_lines() {
        use crate::api::context::result::ContextQueryGroupRole;
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Fts,
        };
        let mut first = item("A", group.clone());
        first.relative_path = PathBuf::from("same.rs");
        first.file_sha256 = Some("same-sha".to_owned());
        first.content = "alpha\nbravo\n".to_owned();
        first.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 3,
            start_byte_offset: 0,
            end_byte_offset: first.content.len(),
            start_byte_column: 0,
            end_byte_column: 0,
        };
        first.score = Some(2.0);
        let mut second = item("B", group);
        second.relative_path = PathBuf::from("same.rs");
        second.file_sha256 = Some("same-sha".to_owned());
        second.fragment_id = Some("frag-b".to_owned());
        second.content = "bravo\ncharlie\n".to_owned();
        second.content_range = ContentRange::Text {
            start_line: 2,
            end_line: 4,
            start_byte_offset: 6,
            end_byte_offset: 6 + second.content.len(),
            start_byte_column: 0,
            end_byte_column: 0,
        };
        second.score = Some(0.9);
        let selected = fragment_budget_select(
            vec![first, second],
            "bravo charlie",
            &fragment_policy(),
            &mut StageTrace::disabled(),
        );
        assert_eq!(selected.len(), 2);
        let kept = selected
            .iter()
            .find(|item| item.fragment_id.as_deref() == Some("frag-b"))
            .expect("clipped fragment");
        assert!(kept.content.contains("charlie"));
        assert!(!kept.content.contains("bravo"));
        assert_eq!(kept.content_range.start_line(), Some(3));
    }

    #[test]
    fn fragment_selection_respects_source_identity() {
        use crate::api::context::result::ContextQueryGroupRole;
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Fts,
        };
        let mut first = item("A", group.clone());
        first.relative_path = PathBuf::from("same.rs");
        first.file_sha256 = Some("sha-a".to_owned());
        first.content = "alpha\n".to_owned();
        first.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 2,
            start_byte_offset: 0,
            end_byte_offset: first.content.len(),
            start_byte_column: 0,
            end_byte_column: 0,
        };
        let mut second = item("B", group);
        second.relative_path = PathBuf::from("same.rs");
        second.file_sha256 = Some("sha-b".to_owned());
        second.fragment_id = Some("frag-b".to_owned());
        second.content = "alpha\n".to_owned();
        second.content_range = first.content_range.clone();
        let selected = fragment_budget_select(
            vec![first, second],
            "alpha",
            &fragment_policy(),
            &mut StageTrace::disabled(),
        );
        assert_eq!(selected.len(), 2);
        assert!(
            selected
                .iter()
                .any(|item| item.fragment_id.as_deref() == Some("frag-b")
                    && item.content == "alpha\n")
        );
    }

    #[test]
    fn utf8_bom_source_offsets_are_shifted_into_evidence_coordinates() {
        use crate::{
            domain::{
                ByteRange, Content, Entity, EntityFragment, EntityId, FileId, FileIndexStatus,
                FileRecord, FileSnapshot, FragmentId, Range, TextRange,
            },
            pipelines::indexed_search::pipeline::{SearchEvidence, SearchHit},
        };
        let dir = tempfile::tempdir().expect("temporary workspace");
        let text = "alpha\nbravo";
        let mut bytes = vec![0xef, 0xbb, 0xbf];
        bytes.extend_from_slice(text.as_bytes());
        std::fs::write(dir.path().join("bom.cs"), bytes).expect("BOM source");

        let file_id = FileId::new(1);
        let source_range = Range::Text(
            TextRange::from_coordinates(0, text.len(), 1, 2, 0, 5).expect("decoded range"),
        );
        let content = Content::Text(text.to_owned());
        let entity_id = EntityId::new(file_id, &content, source_range).expect("entity id");
        let fragment = EntityFragment {
            id: FragmentId::new(&entity_id, 0),
            range: Range::Byte(ByteRange::new(6, 11).expect("ordered byte offsets")),
        };
        let hit = SearchHit {
            entity: Entity::new(
                entity_id,
                file_id,
                source_range,
                content,
                None,
                vec![fragment.clone()],
            )
            .expect("entity"),
            file: FileRecord::new(
                file_id,
                crate::domain::SourcePath::new("bom.cs").expect("source path"),
                FileSnapshot {
                    size_bytes: 14,
                    modified_epoch_ms: None,
                    content_hash: None,
                },
                FileIndexStatus::NotIndexed,
            )
            .expect("file"),
            evidence: vec![SearchEvidence { fragment }],
            rank: 1,
            score: 1.0,
            matched_by: MatchedBy::Fts,
            signals: None,
            trace: None,
        };
        let target = super::context_item_target(&hit, dir.path()).expect("BOM-adjusted target");
        assert_eq!(target.content, "bravo");
        assert!(matches!(
            target.content_range,
            ContentRange::Text {
                start_line: 2,
                end_line: 2,
                start_byte_offset: 9,
                end_byte_offset: 14,
                start_byte_column: 0,
                end_byte_column: 5,
            }
        ));
    }

    #[test]
    fn fragment_clipping_keeps_both_non_overlapping_remainders() {
        use crate::api::context::result::ContextQueryGroupRole;
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Fts,
        };
        let mut first = item("A", group.clone());
        first.relative_path = PathBuf::from("same.rs");
        first.file_sha256 = Some("same-sha".to_owned());
        first.content = "line4\nline5\n".to_owned();
        first.content_range = ContentRange::Text {
            start_line: 4,
            end_line: 6,
            start_byte_offset: 18,
            end_byte_offset: 30,
            start_byte_column: 0,
            end_byte_column: 0,
        };
        let mut second = item("B", group);
        second.relative_path = PathBuf::from("same.rs");
        second.file_sha256 = Some("same-sha".to_owned());
        second.fragment_id = Some("frag-b".to_owned());
        second.content = "line1\nline2\nline3\nline4\nline5\nline6\n".to_owned();
        second.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 7,
            start_byte_offset: 0,
            end_byte_offset: second.content.len(),
            start_byte_column: 0,
            end_byte_column: 0,
        };
        let pieces = clip_fragment_overlap(second, &[first]);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].content, "line1\nline2\nline3\n");
        assert_eq!(pieces[0].content_range.start_line(), Some(1));
        assert_eq!(pieces[0].content_range.end_line(), Some(4));
        assert_eq!(pieces[1].content, "line6\n");
        assert_eq!(pieces[1].content_range.start_line(), Some(6));
        assert_eq!(pieces[1].content_range.end_line(), Some(7));
    }

    #[test]
    fn clipping_preserves_mid_line_endpoint_and_eof_without_newline() {
        use crate::api::context::result::ContextQueryGroupRole;
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Fts,
        };
        let mut first = item("A", group.clone());
        first.relative_path = PathBuf::from("same.rs");
        first.file_sha256 = Some("same-sha".to_owned());
        first.content = "alpha".to_owned();
        first.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 0,
            end_byte_offset: 5,
            start_byte_column: 0,
            end_byte_column: 5,
        };
        let mut second = item("B", group);
        second.relative_path = PathBuf::from("same.rs");
        second.file_sha256 = Some("same-sha".to_owned());
        second.fragment_id = Some("frag-b".to_owned());
        second.content = "alpha bravo".to_owned();
        second.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 0,
            end_byte_offset: second.content.len(),
            start_byte_column: 0,
            end_byte_column: second.content.len(),
        };
        let pieces = clip_fragment_overlap(second, &[first]);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].content, " bravo");
        assert_eq!(pieces[0].content_range.start_line(), Some(1));
        assert_eq!(pieces[0].content_range.end_line(), Some(1));
        assert!(matches!(
            pieces[0].content_range,
            ContentRange::Text {
                start_byte_offset: 5,
                end_byte_offset: 11,
                start_byte_column: 5,
                end_byte_column: 11,
                ..
            }
        ));
    }

    #[test]
    fn clipping_subtracts_byte_slices_on_the_same_line() {
        use crate::api::context::result::ContextQueryGroupRole;
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Fts,
        };
        let mut first = item("A", group.clone());
        first.relative_path = PathBuf::from("same.rs");
        first.file_sha256 = Some("same-sha".to_owned());
        first.content = " bravo ".to_owned();
        first.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 5,
            end_byte_offset: 12,
            start_byte_column: 5,
            end_byte_column: 12,
        };
        let mut second = item("B", group);
        second.relative_path = PathBuf::from("same.rs");
        second.file_sha256 = Some("same-sha".to_owned());
        second.fragment_id = Some("frag-b".to_owned());
        second.content = "alpha bravo charlie".to_owned();
        second.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 0,
            end_byte_offset: second.content.len(),
            start_byte_column: 0,
            end_byte_column: second.content.len(),
        };
        let pieces = clip_fragment_overlap(second, &[first]);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].content, "alpha");
        assert_eq!(pieces[1].content, "charlie");
        assert_eq!(pieces[0].content_range.end_line(), Some(1));
        assert_eq!(pieces[1].content_range.start_line(), Some(1));
    }

    #[test]
    fn clipping_respects_utf8_character_boundaries() {
        use crate::api::context::result::ContextQueryGroupRole;
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Fts,
        };
        let text = "tiếng Việt";
        let split = text.find("Việt").expect("UTF-8 boundary");
        let mut first = item("A", group.clone());
        first.relative_path = PathBuf::from("same.rs");
        first.file_sha256 = Some("same-sha".to_owned());
        first.content = text[..split].to_owned();
        first.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 0,
            end_byte_offset: split,
            start_byte_column: 0,
            end_byte_column: split,
        };
        let mut second = item("B", group);
        second.relative_path = PathBuf::from("same.rs");
        second.file_sha256 = Some("same-sha".to_owned());
        second.fragment_id = Some("frag-b".to_owned());
        second.content = text.to_owned();
        second.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 0,
            end_byte_offset: text.len(),
            start_byte_column: 0,
            end_byte_column: text.len(),
        };
        let pieces = clip_fragment_overlap(second, &[first]);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].content, "Việt");
        assert_eq!(pieces[0].content_range.start_line(), Some(1));
    }

    #[test]
    fn coverage_selection_prefers_query_terms_and_keeps_whole_fragments() {
        use crate::api::context::result::ContextQueryGroupRole;
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Fts,
        };
        let mut low = item("A", group.clone());
        low.rank = 1;
        low.file_sha256 = Some("sha-a".to_owned());
        low.content = "unrelated\n".to_owned();
        let mut high = item("B", group);
        high.rank = 9;
        high.file_sha256 = Some("sha-b".to_owned());
        high.content = "matcher value\n".to_owned();
        let selected = coverage_budget_select(vec![low, high], "matcher value", 64, 24 * 1024);
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[0].content, "matcher value\n");
        assert_eq!(selected[0].rank, 1);
    }

    #[test]
    fn fragment_budget_defaults_to_byte_primary_safeguard() {
        if env::var_os("ZVEC_RAG_ITEM_BUDGET").is_some()
            || env::var_os("ZVEC_RAG_BYTE_BUDGET").is_some()
        {
            return;
        }
        let (items, bytes) = fragment_budgets();
        assert!(
            items >= 64,
            "item count must be a safeguard, not a delivery cutoff"
        );
        assert_eq!(bytes, 24 * 1024);
    }

    fn budget_item(rank: usize, content: &str) -> ContextItem {
        use crate::api::context::result::ContextQueryGroupRole;
        let mut item = item(
            content,
            ContextQueryGroupMatch {
                id: "Q1".to_owned(),
                query: "q".to_owned(),
                role: ContextQueryGroupRole::Primary,
                rank,
                matched_by: MatchedBy::Fts,
            },
        );
        item.rank = rank;
        item.content = content.to_owned();
        item.fragment_id = Some(format!("f{rank}"));
        item
    }

    #[test]
    fn absent_budget_keeps_every_delivered_item() {
        let mut items = vec![budget_item(1, "alpha"), budget_item(2, "beta")];
        let mut groups: Vec<Vec<ContextItem>> = Vec::new();
        assert!(!apply_request_budget(&mut items, &mut groups, None));
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn budget_truncates_the_tail_and_reports_a_gap() {
        let mut items = vec![
            budget_item(1, "aaaa"),
            budget_item(2, "bbbb"),
            budget_item(3, "cccc"),
        ];
        let mut groups: Vec<Vec<ContextItem>> = Vec::new();
        let truncated = apply_request_budget(
            &mut items,
            &mut groups,
            Some(ContextBudget {
                max_bytes: 8,
                max_items: 64,
            }),
        );
        assert!(truncated);
        assert_eq!(items.len(), 2);
        let (status, gaps) = context_status(&items, truncated, None);
        assert_eq!(status, ContextStatus::Partial);
        assert_eq!(gaps[0].code, ContextGapCode::BudgetTruncated);
    }

    #[test]
    fn budget_caps_item_count_and_keeps_status_ok_without_truncation() {
        let mut items = vec![
            budget_item(1, "a"),
            budget_item(2, "b"),
            budget_item(3, "c"),
        ];
        let mut groups: Vec<Vec<ContextItem>> = Vec::new();
        let truncated = apply_request_budget(
            &mut items,
            &mut groups,
            Some(ContextBudget {
                max_bytes: 1024,
                max_items: 2,
            }),
        );
        assert!(truncated);
        assert_eq!(items.len(), 2);

        let mut kept = vec![budget_item(1, "a")];
        let not_truncated = apply_request_budget(
            &mut kept,
            &mut groups,
            Some(ContextBudget {
                max_bytes: 1024,
                max_items: 2,
            }),
        );
        assert!(!not_truncated);
        let (status, gaps) = context_status(&kept, not_truncated, None);
        assert_eq!(status, ContextStatus::Ok);
        assert!(gaps.is_empty());
    }

    #[test]
    fn grouped_surface_consumes_the_same_budget() {
        // Ordinary indexed search renders group lists, so they are the surface a
        // request budget must bound; `items` must not be silently unbounded either.
        let mut items = vec![budget_item(1, "item")];
        items[0].fragment_id = None;
        let mut group_first = budget_item(1, "gggg");
        group_first.fragment_id = None;
        let mut group_second = budget_item(2, "hhhh");
        group_second.fragment_id = None;
        let mut groups = vec![vec![group_first, group_second]];
        let truncated = apply_request_budget(
            &mut items,
            &mut groups,
            Some(ContextBudget {
                max_bytes: 4,
                max_items: 64,
            }),
        );
        assert!(truncated);
        assert_eq!(groups[0].len(), 1);
        assert!(items.is_empty(), "items share the same budget cursor");
    }

    #[test]
    fn stale_item_makes_the_result_partial() {
        let mut items = vec![budget_item(1, "alpha")];
        items[0].status = ContextItemStatus::PossiblyStale;
        let (status, gaps) = context_status(&items, false, None);
        assert_eq!(status, ContextStatus::Partial);
        assert_eq!(gaps[0].code, ContextGapCode::StaleSource);
    }

    #[test]
    fn selection_diagnostics_describe_the_policy_and_the_pool() {
        let policy = SelectionPolicy::from_lookup(|name| match name {
            "ZVEC_RAG_FRAGMENT_RELEVANCE" => Some("1".to_owned()),
            "ZVEC_RAG_TARGETED_EVIDENCE" => Some("1".to_owned()),
            "ZVEC_RAG_ITEM_BUDGET" => Some("12".to_owned()),
            "ZVEC_RAG_ANSWERABILITY_RESERVE" => Some("1".to_owned()),
            _ => None,
        });
        let items = vec![budget_item(1, "alpha"), budget_item(2, "beta")];
        let delivered = delivered_surface(&items, &policy, None);
        let diagnostics = selection_diagnostics(&policy, 50, 35, 50, 50, delivered);
        assert_eq!(diagnostics.mode, "fragment");
        assert_eq!(diagnostics.item_budget, 12);
        assert_eq!(diagnostics.byte_budget, 24 * 1024);
        assert_eq!(diagnostics.candidates, 50);
        assert_eq!(diagnostics.selected, 35);
        assert!(diagnostics.depth_truncated);
        assert_eq!(diagnostics.delivered_items, 2);
        assert_eq!(diagnostics.delivered_bytes, 9);
        assert_eq!(diagnostics.distinct_files, 1);
        assert!(!diagnostics.items_cap_bound);
        assert_eq!(
            diagnostics.layers,
            vec![
                "targeted_evidence".to_owned(),
                "answerability_reserve".to_owned()
            ]
        );
        assert!(diagnostics.warnings.is_empty());

        let shallow = selection_diagnostics(&policy, 7, 7, 50, 100, delivered);
        assert!(!shallow.depth_truncated);
    }

    #[test]
    fn item_cap_binding_before_the_byte_cap_is_reported_per_request() {
        let policy = SelectionPolicy::from_lookup(|name| {
            (name == "ZVEC_RAG_ITEM_BUDGET").then(|| "2".to_owned())
        });
        let items = vec![budget_item(1, "alpha"), budget_item(2, "beta")];
        let capped = delivered_surface(&items, &policy, None);
        assert_eq!(capped.items, 2);
        assert_eq!(capped.item_cap, 2);
        assert!(capped.bytes < capped.byte_cap);
        let diagnostics = selection_diagnostics(&policy, 40, 2, 50, 50, capped);
        assert!(diagnostics.items_cap_bound);

        // Same delivered set, no item cap: the byte cap is the only bound, so nothing is cut short.
        let roomy = SelectionPolicy::from_lookup(|name| {
            (name == "ZVEC_RAG_BYTE_BUDGET").then(|| "1024".to_owned())
        });
        let open = delivered_surface(&items, &roomy, None);
        assert!(!selection_diagnostics(&roomy, 40, 2, 50, 50, open).items_cap_bound);
    }

    #[test]
    fn delivered_surface_tightens_the_policy_caps_with_the_request_budget() {
        let policy = SelectionPolicy::from_lookup(|_| None);
        let items = vec![budget_item(1, "alpha")];
        let tightened = delivered_surface(
            &items,
            &policy,
            Some(ContextBudget {
                max_bytes: 128,
                max_items: 3,
            }),
        );
        assert_eq!(tightened.item_cap, 3);
        assert_eq!(tightened.byte_cap, 128);
        let policy_only = delivered_surface(&items, &policy, None);
        assert_eq!(policy_only.item_cap, DEFAULT_ITEM_BUDGET);
        assert_eq!(policy_only.byte_cap, DEFAULT_BYTE_BUDGET);
    }

    #[test]
    fn budget_skips_an_oversized_item_and_keeps_the_smaller_tail() {
        // The cursor must match the selectors: one item that cannot fit is skipped, so the items
        // ranked behind it are still delivered. Breaking here would silently drop the tail.
        let mut items = vec![
            budget_item(1, "aaaa"),
            budget_item(2, "bbbbbbbbbb"),
            budget_item(3, "cccc"),
        ];
        let mut groups: Vec<Vec<ContextItem>> = Vec::new();
        let truncated = apply_request_budget(
            &mut items,
            &mut groups,
            Some(ContextBudget {
                max_bytes: 8,
                max_items: 64,
            }),
        );
        assert!(truncated);
        assert_eq!(
            items
                .iter()
                .map(|item| item.content.as_str())
                .collect::<Vec<_>>(),
            vec!["aaaa", "cccc"]
        );
    }

    #[test]
    fn budget_stops_when_the_item_cap_is_reached_even_with_byte_room() {
        let mut items = vec![
            budget_item(1, "a"),
            budget_item(2, "b"),
            budget_item(3, "c"),
        ];
        let mut groups: Vec<Vec<ContextItem>> = Vec::new();
        let truncated = apply_request_budget(
            &mut items,
            &mut groups,
            Some(ContextBudget {
                max_bytes: 1024,
                max_items: 2,
            }),
        );
        assert!(truncated);
        assert_eq!(items.len(), 2, "the item cap cannot free up later");
    }

    #[test]
    fn resolved_policy_reaches_the_pack_writer_without_reading_the_environment() {
        // `from_lookup` never touches the process environment, so these values can only reach the
        // writer through the resolved policy. A writer that re-read `ZVEC_RAG_*` would report the
        // default 64 items / 24,576 B (or the old 10 items) instead.
        let policy = SelectionPolicy::from_lookup(|name| match name {
            "ZVEC_RAG_ITEM_BUDGET" => Some("7".to_owned()),
            "ZVEC_RAG_BYTE_BUDGET" => Some("1000".to_owned()),
            _ => None,
        });
        let budget = pack_verification_budget(&policy, 12, false);
        assert_eq!(budget.max_items, 7);
        assert_eq!(budget.max_bytes, 1000);
    }

    #[test]
    fn fragment_recovery_and_direct_file_overlays_write_the_delivered_set_unpruned() {
        let fragment = fragment_policy();
        let unpruned = pack_verification_budget(&fragment, 12, false);
        assert_eq!(unpruned.max_items, 12);
        assert_eq!(unpruned.max_bytes, usize::MAX);

        let legacy = SelectionPolicy::from_lookup(|_| None);
        let direct = pack_verification_budget(&legacy, 5, true);
        assert_eq!(direct.max_items, 5);
        assert_eq!(direct.max_bytes, usize::MAX);
    }

    #[test]
    fn failed_pack_write_emits_failure_without_success_claim() {
        let dir = tempfile::tempdir().expect("fixture");
        let target = dir.path().join("existing-directory");
        std::fs::create_dir(&target).expect("directory fixture");
        let policy = SelectionPolicy::from_lookup(|_| None);
        let mut trace = super::super::stage_trace::StageTrace::test_trace(10);
        let error = write_verified_pack(
            dir.path(),
            &[],
            target.to_str().expect("path"),
            &policy,
            true,
            0,
            &mut trace,
        )
        .expect_err("writing to a directory must fail");
        assert!(error.starts_with("cannot write evidence pack:"));
        let (rows, _) = trace.render_rows();
        let failure = rows
            .iter()
            .find(|row| row["row"] == "writer_failure")
            .expect("failure row");
        assert_eq!(failure["requests"], 0);
        assert_eq!(failure["direct_changed"], true);
        assert!(failure["error"].as_str().is_some());
        assert!(!rows.iter().any(|row| row["row"] == "writer"));
        assert!(failure.get("pack_sha256").is_none());
        assert!(failure.get("written").is_none());
    }

    #[test]
    fn the_legacy_pack_writer_uses_the_unified_item_cap() {
        // Intentional change: the writer used to fall back to 10 items while the selector's cap was
        // 64. The recorded path is `no_prune`, so this only affects the legacy selector.
        let policy = SelectionPolicy::from_lookup(|_| None);
        let budget = pack_verification_budget(&policy, 200, false);
        assert_eq!(budget.max_items, DEFAULT_ITEM_BUDGET);
        assert_eq!(budget.max_bytes, DEFAULT_BYTE_BUDGET);
        assert_ne!(budget.max_items, 10);
    }

    #[test]
    fn the_budget_selector_uses_the_resolved_policy_caps() {
        let policy = SelectionPolicy::from_lookup(|name| match name {
            "ZVEC_RAG_ITEM_BUDGET" => Some("2".to_owned()),
            "ZVEC_RAG_BYTE_BUDGET" => Some("1024".to_owned()),
            _ => None,
        });
        // Distinct line ranges so the overlap guard does not reject the tail.
        let items = (1..=4usize)
            .map(|rank| {
                let mut candidate = budget_item(rank, "abcd");
                let range = ContentRange::Text {
                    start_line: rank,
                    end_line: rank,
                    start_byte_offset: 0,
                    end_byte_offset: 4,
                    start_byte_column: 0,
                    end_byte_column: 4,
                };
                candidate.range = range.clone();
                candidate.content_range = range;
                candidate
            })
            .collect::<Vec<_>>();
        let selected = rag_budget_select(items, &policy);
        assert_eq!(selected.len(), 2);
        assert_eq!(
            selected.iter().map(|item| item.rank).collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    #[test]
    fn relative_pack_paths_resolve_against_the_workspace_not_the_process_cwd() {
        let root = std::path::Path::new("/work/space");
        assert_eq!(
            resolve_pack_path(root, "out/pack.json"),
            std::path::PathBuf::from("/work/space/out/pack.json")
        );
        assert_eq!(
            resolve_pack_path(root, "/tmp/pack.json"),
            std::path::PathBuf::from("/tmp/pack.json")
        );
    }

    #[test]
    fn delivered_ranges_are_verified_against_the_source_bytes() {
        let dir = tempfile::tempdir().expect("fixture");
        let body = "class A {\n  void Run() {}\n}\n";
        std::fs::write(dir.path().join("A.cs"), body).expect("fixture");
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Lexical,
        };
        let ranged = |content: &str| {
            let mut candidate = item(content, group.clone());
            candidate.relative_path = PathBuf::from("A.cs");
            candidate.content = content.to_owned();
            candidate.content_range = ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: content.len(),
                start_byte_column: 0,
                end_byte_column: 0,
            };
            candidate
        };
        let mut items = vec![
            ranged("class A {"), // matches the source
            ranged("class B {"), // drifted content
            ranged("class A {"), // source missing below
        ];
        items[2].relative_path = PathBuf::from("missing.cs");
        items[2].status = ContextItemStatus::Fresh;

        let counts = verify_delivered_ranges(dir.path(), &mut items);
        assert_eq!(counts.verified, 1);
        assert_eq!(counts.stale, 2);
        assert_eq!(counts.index_only, 0);
        assert_eq!(items[0].status, ContextItemStatus::Fresh);
        assert_eq!(items[1].status, ContextItemStatus::PossiblyStale);
        assert_eq!(items[2].status, ContextItemStatus::PossiblyStale);
    }

    #[test]
    fn items_without_a_byte_range_are_index_only() {
        let dir = tempfile::tempdir().expect("fixture");
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Lexical,
        };
        let mut items = vec![item("x", group)];
        items[0].content_range = ContentRange::File;
        let counts = verify_delivered_ranges(dir.path(), &mut items);
        assert_eq!(counts.index_only, 1);
        assert_eq!(counts.stale, 0);
        assert_eq!(items[0].status, ContextItemStatus::Fresh);
    }

    #[test]
    fn clip_report_preserves_each_fail_closed_reason_and_removed_ranges() {
        use crate::api::context::result::ContextQueryGroupRole;
        let group = ContextQueryGroupMatch {
            id: "Q1".to_owned(),
            query: "Q1".to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank: 1,
            matched_by: MatchedBy::Lexical,
        };
        let mut candidate = item("abcdef", group.clone());
        if let ContentRange::Text {
            end_byte_offset, ..
        } = &mut candidate.content_range
        {
            *end_byte_offset = 6;
        }

        candidate.content_range = ContentRange::File;
        let (_, report) = clip_fragment_overlap_with_report(candidate.clone(), &[]);
        assert_eq!(report.fail_closed, Some("no_byte_offsets"));

        candidate.content_range = ContentRange::Byte {
            start_offset: 0,
            end_offset: 1,
        };
        let (_, report) = clip_fragment_overlap_with_report(candidate.clone(), &[]);
        assert_eq!(report.fail_closed, Some("non_text_range"));

        candidate.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 0,
            end_byte_offset: 2,
            start_byte_column: 0,
            end_byte_column: 2,
        };
        let (_, report) = clip_fragment_overlap_with_report(candidate.clone(), &[]);
        assert_eq!(report.fail_closed, Some("length_mismatch"));

        candidate.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 0,
            end_byte_offset: 6,
            start_byte_column: 0,
            end_byte_column: 6,
        };
        let mut covered = item("cd", group);
        covered.content = "cd".to_owned();
        covered.content_range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 2,
            end_byte_offset: 4,
            start_byte_column: 2,
            end_byte_column: 4,
        };
        let (pieces, report) = clip_fragment_overlap_with_report(candidate, &[covered]);
        assert_eq!(report.fail_closed, None);
        assert!(report.blocked);
        assert_eq!(report.removed, vec![(2, 4)]);
        assert_eq!(pieces.len(), 2);
        assert_eq!(
            pieces
                .iter()
                .map(|piece| piece.content.as_str())
                .collect::<Vec<_>>(),
            ["ab", "ef"]
        );
    }
}
