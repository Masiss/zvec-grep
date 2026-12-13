use super::storage::SearchStorage;

use std::{
    collections::{HashMap, HashSet},
    fs::OpenOptions,
    io::Write,
    path::Path,
    rc::Rc,
    time::Instant,
};

use async_trait::async_trait;

use crate::{
    EngineError,
    api::context::{
        options::{ContextRoute as SearchRoute, ContextRouteMode as SearchRouteMode, QueryFilter},
        result::{
            MatchedBy, SearchFinalTrace, SearchFusionTrace, SearchHitTrace, SearchRecallTrace,
            TimingEntry,
        },
    },
    domain::{
        Content, Entity, EntityFragment, EntityId, FileId, FileRecord,
        model::{EmbeddingModelInfo, EmbeddingPurpose},
    },
    file_selection::GlobMatcher,
    models::{EmbeddingOptions, ModelError, ModelRuntimeLease},
    storage::types::{
        StoragePathFilter, StorageSearchFilter, StorageSearchHit, StorageSearchPath,
        StoredSearchData,
    },
};

use super::{
    format_filter::{compile_format_filter, matches_file_name},
    path_filter::{all, compile_path_filter},
};

const DEFAULT_LIMIT: usize = 7;
const RRF_K: f64 = 60.0;
const RECALL_INITIAL_DEPTH: usize = 200;
const RECALL_MAX_DEPTH: usize = 2_000;
const RECALL_GROWTH_FACTOR: usize = 2;
const RECALL_TARGET_FACTOR: usize = 5;
const RECALL_MIN_TARGET_CANDIDATES: usize = 50;

#[derive(Clone, Debug)]
pub(crate) struct SearchPlan {
    pub routes: Vec<SearchRoute>,
    pub limit: Option<usize>,
    pub trace: bool,
    pub prefer_symbol: bool,
    pub filter: QueryFilter,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ResolvedSearchRoute {
    pub id: String,
    pub mode: SearchRouteMode,
    pub query: String,
}

#[derive(Clone, Debug)]
pub(crate) struct SearchEvidence {
    pub fragment: EntityFragment,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FragmentSignals {
    pub fts: f64,
    pub vector: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct SearchHit {
    pub entity: Entity,
    pub file: FileRecord,
    pub evidence: Vec<SearchEvidence>,
    pub rank: usize,
    pub score: f64,
    pub matched_by: MatchedBy,
    /// Runtime route signals for fragment ranking; independent of observability.
    pub signals: Option<FragmentSignals>,
    pub trace: Option<SearchHitTrace>,
}

#[derive(Clone, Debug)]
pub(crate) struct SearchPlanResult {
    pub routes: Vec<ResolvedSearchRoute>,
    pub hits: Vec<SearchHit>,
    pub timings: Vec<TimingEntry>,
}

#[async_trait]
pub(crate) trait SearchEmbeddingRuntime: Send + Sync {
    fn info(&self) -> &EmbeddingModelInfo;

    async fn embed_queries(&self, queries: &[String]) -> Result<Vec<Vec<f32>>, ModelError>;
}

#[async_trait]
impl SearchEmbeddingRuntime for ModelRuntimeLease {
    fn info(&self) -> &EmbeddingModelInfo {
        self.info()
    }

    async fn embed_queries(&self, queries: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        self.embed(
            &queries
                .iter()
                .cloned()
                .map(|text| vec![Content::Text(text)])
                .collect::<Vec<_>>(),
            EmbeddingOptions {
                purpose: EmbeddingPurpose::Query,
                ..EmbeddingOptions::default()
            },
            None,
        )
        .await
        .map(|result| result.vectors)
    }
}

pub(crate) struct RequestEmbeddingRuntime<'a> {
    pub model: &'a ModelRuntimeLease,
    pub signal: Option<tokio_util::sync::CancellationToken>,
}

#[async_trait]
impl SearchEmbeddingRuntime for RequestEmbeddingRuntime<'_> {
    fn info(&self) -> &EmbeddingModelInfo {
        self.model.info()
    }

    async fn embed_queries(&self, queries: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        self.model
            .embed(
                &queries
                    .iter()
                    .cloned()
                    .map(|text| vec![Content::Text(text)])
                    .collect::<Vec<_>>(),
                EmbeddingOptions {
                    purpose: EmbeddingPurpose::Query,
                    signal: self.signal.clone(),
                    ..EmbeddingOptions::default()
                },
                None,
            )
            .await
            .map(|result| result.vectors)
    }
}

#[derive(Clone)]
struct RecallRoute {
    route: ResolvedSearchRoute,
    filter: Option<StorageSearchFilter>,
    vector_route_id: Option<String>,
}

/// Env-gated stage dumper for isolated research. No output unless explicitly enabled.
pub(crate) fn dump_stage(stage: &str, rows: Vec<serde_json::Value>) {
    let Ok(path) = std::env::var("ZVEC_DISCOVERY_TRACE_FILE") else {
        return;
    };
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    for row in rows {
        let mut value = serde_json::json!({"stage": stage});
        if let (Some(object), Some(fields)) = (value.as_object_mut(), row.as_object()) {
            for (key, item) in fields {
                object.insert(key.clone(), item.clone());
            }
        }
        let _ = writeln!(file, "{value}");
    }
}

/// Internal recall record: route strings are shared `Rc`s cloned once per
/// route instead of per hit, and the public `SearchRecallTrace` is only
/// materialized at the load boundary when the caller asked for a trace.
#[derive(Clone, Debug)]
struct RecallEntry {
    path: SearchRouteMode,
    route_id: Rc<str>,
    query: Rc<str>,
    rank: usize,
    score: f64,
}

fn recall_traces(entries: &[RecallEntry]) -> Vec<SearchRecallTrace> {
    entries
        .iter()
        .map(|entry| SearchRecallTrace {
            path: entry.path,
            route_id: entry.route_id.to_string(),
            query: entry.query.to_string(),
            found: true,
            rank: Some(entry.rank),
            score: Some(entry.score),
            forced: false,
            reason: None,
        })
        .collect()
}

struct Candidate {
    id: EntityId,
    file_id: FileId,
    sources: HashSet<SearchRouteMode>,
    recall: Vec<RecallEntry>,
    evidence: Vec<InternalEvidence>,
    score: f64,
    rank: usize,
}

#[derive(Clone, Debug)]
struct FragmentCandidate {
    document_id: String,
    entity_id: EntityId,
    file_id: FileId,
    sources: HashSet<SearchRouteMode>,
    recall: Vec<RecallEntry>,
    signals: FragmentSignals,
    score: f64,
    rank: usize,
}

struct InternalEvidence {
    hit: StorageSearchHit,
    path: SearchRouteMode,
    route_id: Rc<str>,
    rank: usize,
}

pub(crate) async fn search_workspace_index(
    workspace_root: &Path,
    plan: SearchPlan,
    storage: &dyn SearchStorage,
    embedding_models: &[&dyn SearchEmbeddingRuntime],
) -> Result<SearchPlanResult, EngineError> {
    if embedding_models.len() > 1 {
        return Err(EngineError::unsupported(
            "this version supports only one embedding model per workspace",
        ));
    }
    let total_started = Instant::now();
    let profiler = crate::profiling::Profiler::from_env(
        "indexed_search",
        serde_json::json!({"kind": "workspace_index"}),
    );
    let _operation = profiler.as_ref().map(|p| p.start("indexed_search", None));
    let plan_started = Instant::now();
    let routes = resolve_routes(&plan.routes)?;
    validate_modified_range(&plan)?;
    let limit = plan.limit.unwrap_or(DEFAULT_LIMIT);
    let rank_limit = std::env::var("ZVEC_RAG_RANK_LIMIT")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(limit);
    let plan_duration = plan_started.elapsed();

    let filter_started = Instant::now();
    let filter = search_plan_to_storage_filter(workspace_root, &plan, storage)?;
    let filter_duration = filter_started.elapsed();
    let has_searchable_files = !filter_matches_no_files(filter.as_ref());

    let embedding_started = Instant::now();
    let vectors = if has_searchable_files
        && routes
            .iter()
            .any(|route| route.mode == SearchRouteMode::Vector)
    {
        let model = embedding_models.first().ok_or_else(|| {
            EngineError::unsupported("vector search requires a configured embedding model")
        })?;
        embed_vector_routes(&routes, *model).await?
    } else {
        HashMap::new()
    };
    let embedding_duration = embedding_started.elapsed();

    let recall_started = Instant::now();
    let mut candidates = HashMap::new();
    if has_searchable_files && limit > 0 {
        collect_adaptive_recall(
            &routes,
            filter.as_ref(),
            plan.prefer_symbol,
            &vectors,
            limit,
            storage,
            &mut candidates,
        )?;
    }
    let recall_duration = recall_started.elapsed();
    dump_stage(
        "raw",
        candidates
            .values()
            .flat_map(|candidate| {
                candidate
                    .evidence
                    .iter()
                    .map(|evidence| {
                        serde_json::json!({
                            "fragment_id": evidence.hit.document_id,
                            "entity_id": candidate.id.as_str(),
                            "file_id": candidate.file_id.get(),
                            "route": evidence.route_id.as_ref(),
                            "mode": format!("{:?}", evidence.path),
                            "rank": evidence.rank,
                            "score": evidence.hit.score,
                            "raw_score": candidate.score,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .collect(),
    );

    let fusion_started = Instant::now();
    let fragment_flow = std::env::var_os("ZVEC_RAG_FRAGMENT_FLOW").is_some();
    let (hits, fusion_duration, load_duration) = if fragment_flow {
        let fused_fragments = fuse_fragment_candidates(&candidates);
        dump_stage(
            "fragment_fused",
            fused_fragments
                .iter()
                .map(|candidate| {
                    serde_json::json!({
                        "fragment_id": candidate.document_id,
                        "entity_id": candidate.entity_id.as_str(),
                        "file_id": candidate.file_id.get(),
                        "score": candidate.score,
                        "rank": candidate.rank,
                        "recall": recall_traces(&candidate.recall),
                    })
                })
                .collect(),
        );
        let fusion_duration = fusion_started.elapsed();
        let load_started = Instant::now();
        let loaded = load_fragment_candidates(fused_fragments, rank_limit, plan.trace, storage)?;
        dump_stage("loaded", loaded.iter().map(|hit| serde_json::json!({
            "entity_id": hit.entity.id().as_str(),
            "fragment_id": hit.evidence.first().map(|e| e.fragment.id.as_str()),
            "path": hit.file.relative_path().as_ref(),
            "entity_range": format!("{:?}", hit.entity.source_range()),
            "fragment_range": hit.evidence.first().map(|e| format!("{:?}", e.fragment.range)),
            "range": format!("{:?}", hit.evidence.first().map(|e| e.fragment.range).unwrap_or_else(|| hit.entity.source_range())),
            "rank": hit.rank,
            "score": hit.score,
            "trace": hit.trace,
        })).collect());
        (loaded, fusion_duration, load_started.elapsed())
    } else {
        let fused = fuse_candidates(candidates);
        dump_stage("fused", fused.iter().map(|candidate| serde_json::json!({
            "entity_id": candidate.id.as_str(),
            "file_id": candidate.file_id.get(),
            "score": candidate.score,
            "rank": candidate.rank,
            "sources": candidate.sources.iter().map(|src| format!("{src:?}")).collect::<Vec<_>>(),
        })).collect());
        let fusion_duration = fusion_started.elapsed();
        let load_started = Instant::now();
        // Every recalled entity must be eligible for structural boosts before cutoff.
        let loaded = load_candidates(fused, rank_limit, plan.trace, storage)?;
        dump_stage(
            "loaded",
            loaded
                .iter()
                .map(|hit| {
                    serde_json::json!({
                        "entity_id": hit.entity.id().as_str(),
                        "path": hit.file.relative_path().as_ref(),
                        "range": format!("{:?}", hit.entity.source_range()),
                        "rank": hit.rank,
                        "score": hit.score,
                        "trace": hit.trace,
                    })
                })
                .collect(),
        );
        (loaded, fusion_duration, load_started.elapsed())
    };
    let ranking_started = Instant::now();
    let maximum_rrf = build_recall_routes(&routes, filter.as_ref(), plan.prefer_symbol)
        .iter()
        .map(|_| 1.0 / (RRF_K + 1.0))
        .sum();
    let hits = if fragment_flow {
        super::ranking::rank_fragments(hits, &routes, maximum_rrf)
    } else {
        super::ranking::rank(hits, &routes, &plan.filter, maximum_rrf, rank_limit)
    };
    dump_stage(
        "ranked",
        hits.iter()
            .map(|hit| {
                serde_json::json!({
                    "entity_id": hit.entity.id().as_str(),
                    "fragment_id": hit.evidence.first().map(|evidence| evidence.fragment.id.as_str()),
                    "path": hit.file.relative_path().as_ref(),
                    "entity_range": format!("{:?}", hit.entity.source_range()),
                    "fragment_range": hit.evidence.first().map(|evidence| format!("{:?}", evidence.fragment.range)),
                    "range": format!("{:?}", hit.entity.source_range()),
                    "rank": hit.rank,
                    "score": hit.score,
                    "trace": hit.trace,
                })
            })
            .collect(),
    );
    let ranking_duration = ranking_started.elapsed();

    let timings = vec![
        timing("search_plan", plan_duration),
        timing("search_filter", filter_duration),
        timing("query_embedding", embedding_duration),
        timing("recall", recall_duration),
        timing("fusion", fusion_duration),
        timing("load_results", load_duration),
        timing("ranking", ranking_duration),
        timing("search_total", total_started.elapsed()),
    ];
    if let Some(profiler) = &profiler {
        for entry in &timings {
            profiler.record_accumulated(
                &entry.name,
                std::time::Duration::from_micros(entry.duration_micros),
                entry.count.unwrap_or(1),
            );
        }
    }
    Ok(SearchPlanResult {
        routes,
        hits,
        timings,
    })
}

fn resolve_routes(routes: &[SearchRoute]) -> Result<Vec<ResolvedSearchRoute>, EngineError> {
    if routes.is_empty() {
        return Err(EngineError::invalid_argument(
            "search plan requires at least one route",
        ));
    }
    let mut counts = HashMap::<SearchRouteMode, usize>::new();
    routes
        .iter()
        .enumerate()
        .map(|(index, route)| {
            let query = route.query.trim();
            if query.is_empty() {
                return Err(EngineError::invalid_argument(format!(
                    "search route {index} requires a non-empty query"
                )));
            }
            let count = counts.entry(route.mode).or_default();
            *count += 1;
            let base = match route.mode {
                SearchRouteMode::Fts => "fts",
                SearchRouteMode::Vector => "vector",
            };
            Ok(ResolvedSearchRoute {
                id: if *count == 1 {
                    base.to_owned()
                } else {
                    format!("{base}-{count}")
                },
                mode: route.mode,
                query: query.to_owned(),
            })
        })
        .collect()
}

fn validate_modified_range(plan: &SearchPlan) -> Result<(), EngineError> {
    if plan.filter.modified_after_epoch_ms.is_some_and(|after| {
        plan.filter
            .modified_before_epoch_ms
            .is_some_and(|before| after > before)
    }) {
        Err(EngineError::invalid_argument(
            "modified-after must not be later than modified-before",
        ))
    } else {
        Ok(())
    }
}

struct ModelQueryVector {
    model: String,
    values: Vec<f32>,
}

async fn embed_vector_routes(
    routes: &[ResolvedSearchRoute],
    model: &dyn SearchEmbeddingRuntime,
) -> Result<HashMap<String, ModelQueryVector>, EngineError> {
    let vector_routes = routes
        .iter()
        .filter(|route| route.mode == SearchRouteMode::Vector)
        .collect::<Vec<_>>();
    let maximum = model.info().model().max_batch_size();
    let mut vectors = HashMap::new();
    for batch in vector_routes.chunks(maximum) {
        let queries = batch
            .iter()
            .map(|route| route.query.clone())
            .collect::<Vec<_>>();
        let embedded = model
            .embed_queries(&queries)
            .await
            .map_err(ModelError::into_engine_error)?;
        if embedded.len() != batch.len() {
            return Err(EngineError::internal(
                "embedding model returned the wrong number of query vectors",
            ));
        }
        for (route, vector) in batch.iter().zip(embedded) {
            vectors.insert(
                route.id.clone(),
                ModelQueryVector {
                    model: model.info().model().reference(),
                    values: vector,
                },
            );
        }
    }
    Ok(vectors)
}

#[allow(clippy::too_many_arguments)]
fn collect_adaptive_recall(
    routes: &[ResolvedSearchRoute],
    filter: Option<&StorageSearchFilter>,
    prefer_symbol: bool,
    vectors: &HashMap<String, ModelQueryVector>,
    limit: usize,
    storage: &dyn SearchStorage,
    candidates: &mut HashMap<EntityId, Candidate>,
) -> Result<(), EngineError> {
    let recall_routes = build_recall_routes(routes, filter, prefer_symbol);
    let target = (limit * RECALL_TARGET_FACTOR).max(RECALL_MIN_TARGET_CANDIDATES);
    let mut depth = RECALL_INITIAL_DEPTH;
    loop {
        let mut saturated = false;
        for route in &recall_routes {
            let hits = match route.route.mode {
                SearchRouteMode::Fts => {
                    storage.search_fts(&route.route.query, depth, route.filter.as_ref())?
                }
                SearchRouteMode::Vector => vectors
                    .get(route.vector_route_id.as_deref().unwrap_or(&route.route.id))
                    .map_or_else(
                        || Ok(Vec::new()),
                        |vector| {
                            storage.search_vector(
                                &vector.model,
                                &vector.values,
                                depth,
                                route.filter.as_ref(),
                            )
                        },
                    )?,
            };
            saturated |= hits.len() >= depth;
            add_recall_hits(candidates, &hits, &route.route)?;
        }
        if candidates.len() >= target || !saturated || depth >= RECALL_MAX_DEPTH {
            return Ok(());
        }
        depth = (depth * RECALL_GROWTH_FACTOR).min(RECALL_MAX_DEPTH);
    }
}

fn build_recall_routes(
    routes: &[ResolvedSearchRoute],
    filter: Option<&StorageSearchFilter>,
    prefer_symbol: bool,
) -> Vec<RecallRoute> {
    let mut output = routes
        .iter()
        .cloned()
        .map(|route| RecallRoute {
            vector_route_id: (route.mode == SearchRouteMode::Vector).then(|| route.id.clone()),
            route,
            filter: filter.cloned(),
        })
        .collect::<Vec<_>>();
    if prefer_symbol {
        let mut symbol_routes = HashSet::new();
        for route in routes {
            // Model expansion creates independent vector searches, while symbol
            // recall still searches all FTS partitions for the original route.
            let logical_id = route
                .id
                .split_once('@')
                .map_or(route.id.as_str(), |(id, _)| id);
            if !symbol_routes.insert(logical_id) {
                continue;
            }
            let symbol_names = extract_symbol_names(&route.query);
            if symbol_names.is_empty() {
                continue;
            }
            let mut symbol_filter = filter.cloned().unwrap_or_default();
            symbol_filter.symbol_names = Some(symbol_names);
            output.push(RecallRoute {
                route: ResolvedSearchRoute {
                    id: format!("{logical_id}.prefer-symbol"),
                    mode: SearchRouteMode::Fts,
                    query: route.query.clone(),
                },
                filter: Some(symbol_filter),
                vector_route_id: None,
            });
        }
    }
    output
}

fn add_recall_hits(
    candidates: &mut HashMap<EntityId, Candidate>,
    hits: &[StorageSearchHit],
    route: &ResolvedSearchRoute,
) -> Result<(), EngineError> {
    // Route strings are interned once per route call; hits only clone the Rc.
    let route_id: Rc<str> = Rc::from(route.id.as_str());
    let route_query: Rc<str> = Rc::from(route.query.as_str());
    // Increasing top-k can change its prefix, including which fragments appear there.
    for (index, hit) in hits.iter().enumerate() {
        let rank = index + 1;
        let candidate = candidates
            .entry(hit.entity_id.clone())
            .or_insert_with(|| Candidate {
                id: hit.entity_id.clone(),
                file_id: hit.file_id,
                sources: HashSet::new(),
                recall: Vec::new(),
                evidence: Vec::new(),
                score: 0.0,
                rank: usize::MAX,
            });
        if candidate.file_id != hit.file_id {
            return Err(EngineError::storage_failure(
                "search hits disagree on entity file ownership",
            ));
        }
        candidate.sources.insert(route.mode);
        if let Some(existing) = candidate.evidence.iter_mut().find(|evidence| {
            evidence.path == route.mode
                && evidence.route_id == route_id
                && evidence.hit.document_id == hit.document_id
        }) {
            if rank < existing.rank {
                existing.hit = hit.clone();
                existing.rank = rank;
            }
        } else {
            candidate.evidence.push(InternalEvidence {
                hit: hit.clone(),
                path: route.mode,
                route_id: route_id.clone(),
                rank,
            });
        }
        add_or_update_recall(
            &mut candidate.recall,
            RecallEntry {
                path: route.mode,
                route_id: route_id.clone(),
                query: route_query.clone(),
                rank,
                score: hit.score,
            },
        );
    }
    Ok(())
}

fn add_or_update_recall(recall: &mut Vec<RecallEntry>, next: RecallEntry) {
    if let Some(existing) = recall
        .iter_mut()
        .find(|item| item.path == next.path && item.route_id == next.route_id)
    {
        if next.rank < existing.rank {
            *existing = next;
        }
    } else {
        recall.push(next);
    }
}

fn fuse_fragment_candidates(candidates: &HashMap<EntityId, Candidate>) -> Vec<FragmentCandidate> {
    let mut fragments: HashMap<String, FragmentCandidate> = HashMap::new();
    for candidate in candidates.values() {
        for evidence in &candidate.evidence {
            let id = evidence.hit.document_id.clone();
            let route_query: Rc<str> = candidate
                .recall
                .iter()
                .find(|entry| entry.path == evidence.path && entry.route_id == evidence.route_id)
                .map_or_else(|| Rc::from(""), |entry| entry.query.clone());
            let entry = fragments
                .entry(id.clone())
                .or_insert_with(|| FragmentCandidate {
                    document_id: id,
                    entity_id: candidate.id.clone(),
                    file_id: candidate.file_id,
                    sources: HashSet::new(),
                    recall: Vec::new(),
                    signals: FragmentSignals::default(),
                    score: 0.0,
                    rank: 0,
                });
            entry.sources.insert(evidence.path);
            entry.score += 1.0 / (RRF_K + rank_as_f64(evidence.rank));
            match evidence.path {
                SearchRouteMode::Fts => {
                    entry.signals.fts = entry.signals.fts.max(evidence.hit.score)
                }
                SearchRouteMode::Vector => {
                    entry.signals.vector = entry.signals.vector.max(evidence.hit.score)
                }
            }
            entry.recall.push(RecallEntry {
                path: evidence.path,
                route_id: evidence.route_id.clone(),
                query: route_query,
                rank: evidence.rank,
                score: evidence.hit.score,
            });
        }
    }
    sort_and_rank(
        fragments.into_values().collect::<Vec<_>>(),
        |candidate| candidate.score,
        |candidate| candidate.document_id.as_str(),
        |candidate, rank| candidate.rank = rank,
    )
}

/// Sorts by score descending, ties broken by id ascending, then assigns
/// 1-based ranks. Shared by both fuse paths, which differ only in their
/// candidate type and how the score was accumulated.
fn sort_and_rank<T>(
    mut items: Vec<T>,
    score: impl Fn(&T) -> f64,
    tie_id: impl Fn(&T) -> &str,
    mut set_rank: impl FnMut(&mut T, usize),
) -> Vec<T> {
    items.sort_by(|left, right| {
        score(right)
            .total_cmp(&score(left))
            .then_with(|| tie_id(left).cmp(tie_id(right)))
    });
    for (index, item) in items.iter_mut().enumerate() {
        set_rank(item, index + 1);
    }
    items
}

fn load_fragment_candidates(
    candidates: Vec<FragmentCandidate>,
    limit: usize,
    trace: bool,
    storage: &dyn SearchStorage,
) -> Result<Vec<SearchHit>, EngineError> {
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let hits = candidates
        .iter()
        .map(|candidate| StorageSearchHit {
            document_id: candidate.document_id.clone(),
            entity_id: candidate.entity_id.clone(),
            file_id: candidate.file_id,
            path: if candidate.sources.contains(&SearchRouteMode::Fts) {
                StorageSearchPath::Fts
            } else {
                StorageSearchPath::Vector
            },
            score: candidate.score,
        })
        .collect::<Vec<_>>();
    let data = storage.load_search_hits(&hits)?;
    let mut loaded = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let Some(stored) = data.entities.get(&candidate.entity_id) else {
            continue;
        };
        if stored.entity.id() != &candidate.entity_id
            || stored.entity.file_id() != candidate.file_id
            || stored.file.id() != candidate.file_id
        {
            return Err(EngineError::storage_failure(
                "loaded search entity has inconsistent ownership",
            ));
        }
        let Some(fragment) = data.fragment(&candidate.document_id) else {
            continue;
        };
        if fragment.id.as_str() != candidate.document_id
            || !stored
                .entity
                .fragments()
                .iter()
                .any(|owned| owned == fragment)
        {
            return Err(EngineError::storage_failure(
                "loaded search fragment has inconsistent ownership",
            ));
        }
        loaded.push(SearchHit {
            entity: stored.entity.clone(),
            file: (*stored.file).clone(),
            evidence: vec![SearchEvidence {
                fragment: fragment.clone(),
            }],
            rank: candidate.rank,
            score: candidate.score,
            matched_by: derive_matched_by(&candidate.sources),
            signals: Some(candidate.signals),
            trace: trace.then_some(SearchHitTrace {
                recall: recall_traces(&candidate.recall),
                ranking: None,
                fusion: SearchFusionTrace {
                    rank: candidate.rank,
                    score: candidate.score,
                    forced: false,
                },
                final_selection: SearchFinalTrace {
                    returned_by_limit: candidate.rank <= limit,
                    cutoff_rank: limit,
                },
            }),
        });
    }
    Ok(loaded)
}

fn fuse_candidates(candidates: HashMap<EntityId, Candidate>) -> Vec<Candidate> {
    let fused = candidates
        .into_values()
        .map(|mut candidate| {
            candidate.score = candidate
                .recall
                .iter()
                .map(|entry| 1.0 / (RRF_K + rank_as_f64(entry.rank)))
                .sum();
            candidate
        })
        .collect::<Vec<_>>();
    sort_and_rank(
        fused,
        |candidate| candidate.score,
        |candidate| candidate.id.as_str(),
        |candidate, rank| candidate.rank = rank,
    )
}

fn load_candidates(
    candidates: Vec<Candidate>,
    limit: usize,
    trace: bool,
    storage: &dyn SearchStorage,
) -> Result<Vec<SearchHit>, EngineError> {
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let mut seen = HashSet::new();
    let hits = candidates
        .iter()
        .flat_map(|candidate| &candidate.evidence)
        .filter(|evidence| seen.insert(evidence.hit.document_id.clone()))
        .map(|evidence| evidence.hit.clone())
        .collect::<Vec<_>>();
    let mut data = storage.load_search_hits(&hits)?;
    let mut loaded = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if let Some(hit) = candidate_to_hit(candidate, limit, trace, &mut data)? {
            loaded.push(hit);
        }
    }
    Ok(loaded)
}

fn candidate_to_hit(
    candidate: Candidate,
    limit: usize,
    trace: bool,
    data: &mut StoredSearchData,
) -> Result<Option<SearchHit>, EngineError> {
    let matched_by = derive_matched_by(&candidate.sources);
    let mut evidence = candidate.evidence;
    evidence.sort_by(|left, right| {
        left.rank
            .cmp(&right.rank)
            .then_with(|| route_mode_order(left.path).cmp(&route_mode_order(right.path)))
            .then_with(|| left.route_id.cmp(&right.route_id))
            .then_with(|| left.hit.document_id.cmp(&right.hit.document_id))
    });
    // Resolve fragments before the entity is removed from the map below:
    // the index-based accessor resolves through `entities`, so after the
    // remove it can no longer find this candidate's fragments. Cloning per
    // materialized evidence (not per loaded fragment) keeps the old
    // ownership-check semantics exactly.
    let resolved: Vec<Option<EntityFragment>> = evidence
        .iter()
        .map(|evidence| data.fragment(&evidence.hit.document_id).cloned())
        .collect();
    let Some(stored) = data.entities.remove(&candidate.id) else {
        // A file replacement may remove owners after recall has completed.
        return Ok(None);
    };
    if stored.entity.id() != &candidate.id
        || stored.entity.file_id() != candidate.file_id
        || stored.file.id() != candidate.file_id
    {
        return Err(EngineError::storage_failure(
            "loaded search entity has inconsistent ownership",
        ));
    }
    let mut loaded_evidence = Vec::with_capacity(evidence.len());
    for (evidence, resolved_fragment) in evidence.into_iter().zip(resolved) {
        let Some(fragment) = resolved_fragment.as_ref() else {
            continue;
        };
        if fragment.id.as_str() != evidence.hit.document_id
            || !stored
                .entity
                .fragments()
                .iter()
                .any(|owned| owned == fragment)
        {
            return Err(EngineError::storage_failure(
                "loaded search fragment has inconsistent ownership",
            ));
        }
        loaded_evidence.push(SearchEvidence {
            fragment: fragment.clone(),
        });
    }
    if loaded_evidence.is_empty() {
        return Ok(None);
    }
    Ok(Some(SearchHit {
        entity: stored.entity,
        file: (*stored.file).clone(),
        evidence: loaded_evidence,
        rank: candidate.rank,
        score: candidate.score,
        matched_by,
        signals: None,
        trace: trace.then_some(SearchHitTrace {
            recall: recall_traces(&candidate.recall),
            ranking: None,
            fusion: SearchFusionTrace {
                rank: candidate.rank,
                score: candidate.score,
                forced: false,
            },
            final_selection: SearchFinalTrace {
                returned_by_limit: candidate.rank <= limit,
                cutoff_rank: limit,
            },
        }),
    }))
}

fn derive_matched_by(sources: &HashSet<SearchRouteMode>) -> MatchedBy {
    match (
        sources.contains(&SearchRouteMode::Fts),
        sources.contains(&SearchRouteMode::Vector),
    ) {
        (true, true) => MatchedBy::FtsAndVector,
        (false, true) => MatchedBy::Vector,
        (true | false, false) => MatchedBy::Fts,
    }
}

fn route_mode_order(mode: SearchRouteMode) -> u8 {
    match mode {
        SearchRouteMode::Fts => 0,
        SearchRouteMode::Vector => 1,
    }
}

fn extract_symbol_names(query: &str) -> Vec<String> {
    const KEYWORDS: &[&str] = &[
        "class",
        "struct",
        "enum",
        "interface",
        "function",
        "method",
        "type",
        "const",
        "let",
        "var",
        "namespace",
        "where",
        "find",
        "explain",
    ];
    let mut names = HashSet::new();
    for token in query.split(|character: char| {
        !(character.is_ascii_alphanumeric() || matches!(character, '_' | ':' | '~'))
    }) {
        let token = token.trim_matches(':');
        if token.is_empty()
            || KEYWORDS.contains(&token.to_ascii_lowercase().as_str())
            || !token.chars().next().is_some_and(|character| {
                character.is_ascii_alphabetic() || matches!(character, '_' | '~')
            })
        {
            continue;
        }
        let parts = token
            .split("::")
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        let Some(name) = parts.last() else {
            continue;
        };
        let resolved = if parts.len() >= 2
            && parts[parts.len() - 2]
                .chars()
                .next()
                .is_some_and(|character| {
                    character.is_ascii_uppercase() || matches!(character, '_' | '~')
                }) {
            format!("{}::{name}", parts[parts.len() - 2])
        } else {
            (*name).to_owned()
        };
        names.insert(resolved);
    }
    let mut names = names.into_iter().collect::<Vec<_>>();
    names.sort();
    names
}

fn search_plan_to_storage_filter(
    workspace_root: &Path,
    plan: &SearchPlan,
    storage: &dyn SearchStorage,
) -> Result<Option<StorageSearchFilter>, EngineError> {
    // Compile even when pushdown is available so invalid rules have one error path.
    let matcher = GlobMatcher::new(workspace_root, &plan.filter.globs)?;
    let types = crate::file_selection::file_types(
        &plan.filter.file_types,
        &plan.filter.excluded_file_types,
    )?;
    let has_types =
        !plan.filter.file_types.is_empty() || !plan.filter.excluded_file_types.is_empty();
    let has_globs = !plan.filter.globs.is_empty();
    let glob_path = if has_globs {
        compile_path_filter(&plan.filter.globs, storage)?
    } else {
        None
    };
    let format_path = compile_format_filter(&plan.filter);
    let push_formats = format_path.is_some() && !storage.has_non_unicode_file_names()?;
    let residual_format = (!push_formats).then_some(format_path.as_ref()).flatten();
    let needs_attributes = plan.filter.modified_after_epoch_ms.is_some()
        || plan.filter.modified_before_epoch_ms.is_some();
    let file_ids = if needs_attributes {
        let attributes = storage.list_file_attributes()?;
        Some(resolve_filtered_paths(
            plan,
            &matcher,
            &types,
            residual_format,
            attributes.iter().map(|file| {
                (
                    file.id,
                    file.relative_path.as_path(),
                    file.modified_epoch_ms,
                )
            }),
        ))
    } else if has_types || residual_format.is_some() || (has_globs && glob_path.is_none()) {
        let paths = storage.list_file_paths()?;
        Some(resolve_filtered_paths(
            plan,
            &matcher,
            &types,
            residual_format,
            paths.iter().map(|(id, path)| (*id, path.as_path(), None)),
        ))
    } else {
        None
    };
    let path = match (glob_path, format_path.filter(|_| push_formats)) {
        (Some(glob), Some(formats)) => Some(all(vec![glob, formats])),
        (glob, formats) => glob.or(formats),
    };
    let symbol_types =
        (!plan.filter.symbol_types.is_empty()).then(|| plan.filter.symbol_types.clone());
    if file_ids.is_none() && symbol_types.is_none() && path.is_none() {
        Ok(None)
    } else {
        Ok(Some(StorageSearchFilter {
            path,
            file_ids,
            symbol_types,
            ..StorageSearchFilter::default()
        }))
    }
}

fn resolve_filtered_paths<'a>(
    plan: &SearchPlan,
    matcher: &GlobMatcher,
    types: &ignore::types::Types,
    format: Option<&StoragePathFilter>,
    files: impl IntoIterator<Item = (FileId, &'a Path, Option<u64>)>,
) -> Vec<FileId> {
    files
        .into_iter()
        .filter(|(_, relative, modified)| {
            matcher.matches_path(relative)
                && !types.matched(relative, false).is_ignore()
                && plan
                    .filter
                    .modified_after_epoch_ms
                    .is_none_or(|after| modified.is_some_and(|modified| modified >= after))
                && plan
                    .filter
                    .modified_before_epoch_ms
                    .is_none_or(|before| modified.is_some_and(|modified| modified <= before))
                && format.is_none_or(|predicate| {
                    relative
                        .file_name()
                        .is_some_and(|name| matches_file_name(predicate, name))
                })
        })
        .map(|(id, _, _)| id)
        .collect()
}

#[cfg(test)]
fn resolve_filtered_file_ids(
    workspace_root: &Path,
    plan: &SearchPlan,
    files: &[FileRecord],
) -> Result<Vec<FileId>, EngineError> {
    let matcher = GlobMatcher::new(workspace_root, &plan.filter.globs)?;
    let format = compile_format_filter(&plan.filter);
    Ok(resolve_filtered_paths(
        plan,
        &matcher,
        &crate::file_selection::file_types(
            &plan.filter.file_types,
            &plan.filter.excluded_file_types,
        )?,
        format.as_ref(),
        files.iter().map(|file| {
            (
                file.id(),
                file.relative_path().as_path(),
                file.snapshot().modified_epoch_ms,
            )
        }),
    ))
}

fn filter_matches_no_files(filter: Option<&StorageSearchFilter>) -> bool {
    filter.is_some_and(|filter| {
        filter.file_ids.as_ref().is_some_and(Vec::is_empty)
            || filter.path == Some(StoragePathFilter::None)
    })
}

fn rank_as_f64(rank: usize) -> f64 {
    f64::from(u32::try_from(rank).unwrap_or(u32::MAX))
}

fn timing(name: &str, duration: std::time::Duration) -> TimingEntry {
    TimingEntry {
        name: name.to_owned(),
        duration_micros: duration.as_micros().try_into().unwrap_or(u64::MAX),
        count: None,
    }
}

#[cfg(test)]
mod tests;

