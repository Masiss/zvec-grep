use super::storage::SearchStorage;

use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

use async_trait::async_trait;

use crate::{
    EngineError,
    api::context::{
        options::{ContextRoute as SearchRoute, ContextRouteMode as SearchRouteMode, QueryFilter},
        result::TimingEntry,
    },
    domain::{
        Content,
        model::{EmbeddingModelInfo, EmbeddingPurpose},
    },
    models::{EmbeddingOptions, ModelError, ModelRuntimeLease},
};

#[cfg(test)]
use super::format_filter::compile_format_filter;
#[cfg(test)]
use super::path_filter::compile_path_filter;
#[cfg(test)]
use crate::file_selection::GlobMatcher;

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

pub(crate) use super::types::{ResolvedSearchRoute, SearchPlanResult};
#[cfg(test)]
pub(crate) use super::types::{SearchEvidence, SearchHit};

mod fusion;
mod rank_view;
mod recall;
mod routing;
mod storage_filter;

use fusion::fuse_candidates;
#[cfg(test)]
use rank_view::{candidate_to_hit, load_candidates};
use rank_view::{hydrate_ranked_candidates, load_rank_candidates};
use recall::{collect_adaptive_recall, embed_vector_routes};

#[cfg(test)]
use fusion::{Candidate, InternalEvidence};
use routing::{resolve_routes, validate_modified_range};
use storage_filter::{filter_matches_no_files, search_plan_to_storage_filter};

#[cfg(test)]
use recall::add_recall_hits;
#[cfg(test)]
use storage_filter::resolve_filtered_file_ids;

/// Writes optional isolated research rows only after a trace sink is available.
pub(crate) fn dump_stage(
    path: Option<&Path>,
    stage: &str,
    rows: impl FnOnce() -> Vec<serde_json::Value>,
) {
    let Some(path) = path else {
        return;
    };
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    for row in rows() {
        let mut value = serde_json::json!({"stage": stage});
        if let (Some(object), Some(fields)) = (value.as_object_mut(), row.as_object()) {
            for (key, item) in fields {
                object.insert(key.clone(), item.clone());
            }
        }
        let _ = writeln!(file, "{value}");
    }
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
    let discovery_trace_path = std::env::var_os("ZVEC_DISCOVERY_TRACE_FILE").map(PathBuf::from);
    let profiler = crate::profiling::Profiler::from_env(
        "indexed_search",
        serde_json::json!({"kind": "workspace_index"}),
    );
    let _operation = profiler.as_ref().map(|p| p.start("indexed_search", None));
    let plan_started = Instant::now();
    let routes = resolve_routes(&plan.routes)?;
    validate_modified_range(&plan)?;
    let limit = plan.limit.unwrap_or(DEFAULT_LIMIT);
    let plan_duration = plan_started.elapsed();

    let filter_started = Instant::now();
    let filter = search_plan_to_storage_filter(workspace_root, &plan, storage)?;
    let filter_duration = filter_started.elapsed();
    let has_searchable_files = !filter_matches_no_files(filter.as_ref());

    if let Some(profiler) = &profiler {
        profiler.sample_resources("before_embedding");
    }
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
    if let Some(profiler) = &profiler {
        profiler.sample_resources("after_embedding");
        profiler.sample_resources("before_recall");
    }

    let recall_started = Instant::now();
    let mut candidates = HashMap::new();
    let maximum_rrf = if has_searchable_files && limit > 0 {
        collect_adaptive_recall(
            &routes,
            filter.as_ref(),
            plan.prefer_symbol,
            &vectors,
            limit,
            storage,
            &mut candidates,
        )?
    } else {
        0.0
    };
    let recall_duration = recall_started.elapsed();
    if let Some(profiler) = &profiler {
        profiler.sample_resources("after_recall");
    }
    dump_stage(discovery_trace_path.as_deref(), "raw", || {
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
            .collect()
    });

    let fusion_started = Instant::now();
    let fused = fuse_candidates(candidates);
    dump_stage(discovery_trace_path.as_deref(), "fused", || {
        fused
            .iter()
            .map(|candidate| {
                serde_json::json!({
                    "entity_id": candidate.id.as_str(),
                    "file_id": candidate.file_id.get(),
                    "score": candidate.score,
                    "rank": candidate.rank,
                    "sources": candidate.sources.iter().map(|src| format!("{src:?}")).collect::<Vec<_>>(),
                })
            })
            .collect()
    });
    let fusion_duration = fusion_started.elapsed();
    if let Some(profiler) = &profiler {
        profiler.sample_resources("before_rank_load");
    }
    let load_started = Instant::now();
    // Every recalled entity must be eligible for structural boosts before cutoff.
    let loaded = load_rank_candidates(fused, limit, plan.trace, storage)?;
    if let Some(profiler) = &profiler {
        profiler.sample_resources("after_rank_load");
        profiler.counter("rank_payload_bytes_returned", loaded.rank_payload_bytes);
        profiler.counter(
            "rank_entities_loaded",
            u64::try_from(loaded.views.len()).unwrap_or(u64::MAX),
        );
    }
    dump_stage(discovery_trace_path.as_deref(), "loaded", || {
        loaded
            .views
            .iter()
            .map(|hit| {
                serde_json::json!({
                    "entity_id": hit.entity_id.as_str(),
                    "path": hit.relative_path.as_path(),
                    "range": format!("{:?}", hit.source_range),
                    "rank": hit.rank,
                    "score": hit.score,
                    "trace": hit.trace,
                })
            })
            .collect()
    });
    let mut load_duration = load_started.elapsed();
    let ranking_started = Instant::now();
    let ranked =
        super::ranking::rank_candidates(loaded.views, &routes, &plan.filter, maximum_rrf, limit);
    let rank_core_duration = ranking_started.elapsed();
    if let Some(profiler) = &profiler {
        profiler.sample_resources("before_top_k_hydration");
    }
    let hydration_started = Instant::now();
    let hits = hydrate_ranked_candidates(ranked, loaded.candidates, limit, plan.trace, storage)?;
    if let Some(profiler) = &profiler {
        profiler.sample_resources("after_top_k_hydration");
        profiler.counter(
            "top_k_entities_hydrated",
            u64::try_from(hits.len()).unwrap_or(u64::MAX),
        );
        let content_bytes = hits.iter().fold(0_u64, |total, hit| {
            let bytes = match hit.entity.content() {
                crate::domain::Content::Text(text) | crate::domain::Content::Code(text) => {
                    text.len()
                }
                crate::domain::Content::Image(image) => image.data().len(),
            };
            total.saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX))
        });
        profiler.counter("top_k_content_bytes_returned", content_bytes);
    }
    load_duration += hydration_started.elapsed();
    let ranked_dump_started = Instant::now();
    dump_stage(discovery_trace_path.as_deref(), "ranked", || {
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
            .collect()
    });
    let ranking_duration = rank_core_duration + ranked_dump_started.elapsed();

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

fn timing(name: &str, duration: std::time::Duration) -> TimingEntry {
    TimingEntry {
        name: name.to_owned(),
        duration_micros: duration.as_micros().try_into().unwrap_or(u64::MAX),
        count: None,
    }
}

#[cfg(test)]
mod tests;
