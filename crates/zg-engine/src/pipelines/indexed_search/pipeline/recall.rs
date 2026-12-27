use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::{
    EngineError,
    api::context::options::ContextRouteMode as SearchRouteMode,
    domain::EntityId,
    models::ModelError,
    storage::types::{StorageSearchFilter, StorageSearchHit},
};

use super::super::storage::SearchStorage;
use super::fusion::{Candidate, InternalEvidence, RecallEntry};
use super::{
    RECALL_GROWTH_FACTOR, RECALL_INITIAL_DEPTH, RECALL_MAX_DEPTH, RECALL_MIN_TARGET_CANDIDATES,
    RECALL_TARGET_FACTOR, RRF_K, ResolvedSearchRoute, SearchEmbeddingRuntime,
};

#[derive(Clone)]
pub(super) struct RecallRoute {
    pub(super) route: ResolvedSearchRoute,
    pub(super) filter: Option<StorageSearchFilter>,
    pub(super) vector_route_id: Option<String>,
}

pub(super) struct ModelQueryVector {
    pub(super) model: String,
    pub(super) values: Vec<f32>,
}

pub(super) async fn embed_vector_routes(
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
pub(super) fn collect_adaptive_recall(
    routes: &[ResolvedSearchRoute],
    filter: Option<&StorageSearchFilter>,
    prefer_symbol: bool,
    vectors: &HashMap<String, ModelQueryVector>,
    limit: usize,
    storage: &dyn SearchStorage,
    candidates: &mut HashMap<EntityId, Candidate>,
) -> Result<f64, EngineError> {
    let recall_routes = build_recall_routes(routes, filter, prefer_symbol);
    let maximum_rrf = recall_routes.iter().map(|_| 1.0 / (RRF_K + 1.0)).sum();
    let target = limit
        .saturating_mul(RECALL_TARGET_FACTOR)
        .max(RECALL_MIN_TARGET_CANDIDATES);
    let mut depth = RECALL_INITIAL_DEPTH;
    loop {
        let mut saturated = false;
        let results: Vec<Result<Vec<StorageSearchHit>, EngineError>> = if recall_routes.len() > 1 {
            std::thread::scope(|scope| {
                let handles = recall_routes
                    .iter()
                    .map(|route| {
                        scope.spawn(move || search_recall_route(storage, route, vectors, depth))
                    })
                    .collect::<Vec<_>>();
                handles
                    .into_iter()
                    .map(|handle| {
                        handle
                            .join()
                            .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
                    })
                    .collect()
            })
        } else {
            recall_routes
                .iter()
                .map(|route| search_recall_route(storage, route, vectors, depth))
                .collect()
        };
        for (route, result) in recall_routes.iter().zip(results) {
            let hits = result?;
            saturated |= hits.len() >= depth;
            add_recall_hits(candidates, &hits, &route.route)?;
        }
        if candidates.len() >= target || !saturated || depth >= RECALL_MAX_DEPTH {
            return Ok(maximum_rrf);
        }
        depth = (depth * RECALL_GROWTH_FACTOR).min(RECALL_MAX_DEPTH);
    }
}

fn search_recall_route(
    storage: &dyn SearchStorage,
    route: &RecallRoute,
    vectors: &HashMap<String, ModelQueryVector>,
    depth: usize,
) -> Result<Vec<StorageSearchHit>, EngineError> {
    match route.route.mode {
        SearchRouteMode::Fts => {
            storage.search_fts(&route.route.query, depth, route.filter.as_ref())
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
            ),
    }
}

pub(super) fn build_recall_routes(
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

pub(super) fn add_recall_hits(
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
