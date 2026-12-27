//! Deterministic rule ranking over the complete recalled entity pool.
mod paths;
mod query;
mod support;

use std::collections::HashMap;

#[cfg(test)]
use super::types::SearchHit;
use super::types::{RankCandidate, ResolvedSearchRoute};
use crate::{
    api::context::{options::QueryFilter, result::SearchRankingTrace},
    domain::{EntityMetadata, FileId},
};
use paths::Roles;
use query::QueryFeatures;

const FILE_DECAY: f64 = 0.50;

/// Internal policy values also provide a fixed-pool ablation seam for tests.
#[derive(Clone, Copy)]
struct Policy {
    name: &'static str,
    path_weight: f64,
    weak_names: bool,
    definition_intent: bool,
    support_weight: f64,
    bonus_cap: f64,
}

impl Policy {
    const CURRENT: Self = Self {
        name: "code-rules",
        path_weight: 0.35,
        weak_names: true,
        definition_intent: true,
        support_weight: 0.15,
        bonus_cap: 1.25,
    };

    #[cfg(test)]
    const BASELINE: Self = Self {
        name: "code-rules-baseline",
        path_weight: 0.0,
        weak_names: false,
        definition_intent: false,
        support_weight: 0.0,
        bonus_cap: 0.50,
    };
}

struct Scored {
    hit: RankCandidate,
    base: f64,
    static_score: f64,
    symbol_match: &'static str,
    symbol_bonus: f64,
    definition_bonus: f64,
    path_bonus: f64,
    support_bonus: f64,
    support_count: u32,
    roles: Roles,
    overrides: Roles,
}

/// Full-hit adapter used by ranking regression tests.
#[cfg(test)]
pub(super) fn rank(
    hits: Vec<SearchHit>,
    routes: &[ResolvedSearchRoute],
    filter: &QueryFilter,
    maximum_rrf: f64,
    limit: usize,
) -> Vec<SearchHit> {
    rank_with_policy(hits, routes, filter, maximum_rrf, limit, Policy::CURRENT)
}

#[cfg(test)]
fn rank_with_policy(
    hits: Vec<SearchHit>,
    routes: &[ResolvedSearchRoute],
    filter: &QueryFilter,
    maximum_rrf: f64,
    limit: usize,
    policy: Policy,
) -> Vec<SearchHit> {
    if hits.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut full_hits = hits.into_iter().map(Some).collect::<Vec<_>>();
    let views = full_hits
        .iter()
        .enumerate()
        .filter_map(|(source_index, hit)| {
            hit.as_ref()
                .map(|hit| rank_candidate_from_hit(source_index, hit))
        })
        .collect();
    rank_candidates_with_policy(views, routes, filter, maximum_rrf, limit, policy)
        .into_iter()
        .filter_map(|view| {
            let mut hit = full_hits.get_mut(view.source_index)?.take()?;
            hit.score = view.score;
            hit.rank = view.rank;
            hit.trace = view.trace;
            Some(hit)
        })
        .collect()
}

pub(super) fn rank_candidates(
    hits: Vec<RankCandidate>,
    routes: &[ResolvedSearchRoute],
    filter: &QueryFilter,
    maximum_rrf: f64,
    limit: usize,
) -> Vec<RankCandidate> {
    rank_candidates_with_policy(hits, routes, filter, maximum_rrf, limit, Policy::CURRENT)
}

#[cfg(test)]
fn rank_candidate_from_hit(source_index: usize, hit: &SearchHit) -> RankCandidate {
    RankCandidate {
        source_index,
        entity_id: hit.entity.id().clone(),
        file_id: hit.file.id(),
        relative_path: hit.file.relative_path().to_path_buf(),
        metadata: hit.entity.metadata().cloned(),
        source_range: hit.entity.source_range(),
        rank: hit.rank,
        score: hit.score,
        trace: hit.trace.clone(),
    }
}

fn rank_candidates_with_policy(
    hits: Vec<RankCandidate>,
    routes: &[ResolvedSearchRoute],
    filter: &QueryFilter,
    maximum_rrf: f64,
    limit: usize,
    policy: Policy,
) -> Vec<RankCandidate> {
    if hits.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut queries = routes.iter().map(|r| r.query.as_str()).collect::<Vec<_>>();
    queries.sort_unstable();
    queries.dedup();
    let query = QueryFeatures::new(&queries.join("\n"));
    let mut overrides = Roles::overrides(&query, filter);
    let roles = hits
        .iter()
        .map(|hit| Roles::from_path(&hit.relative_path.display().to_string()))
        .collect::<Vec<_>>();
    // A common dependency prior carries no information within this search scope.
    overrides.dependency |= roles.iter().all(|r| r.dependency);
    let mut scored = hits
        .into_iter()
        .zip(roles)
        .map(|(hit, roles)| {
            let (symbol_match, symbol_bonus, definition_bonus) = match hit.metadata.as_ref() {
                Some(EntityMetadata::Code(code)) => query.symbol_bonus_with(code, policy),
                _ => ("none", 0.0, 0.0),
            };
            let base = hit.score / maximum_rrf;
            let mut path_bonus =
                policy.path_weight * query.path_affinity(&hit.relative_path.display().to_string());
            // Weak lexical coverage is one signal even when repeated in the path.
            if symbol_match == "tokens" {
                path_bonus = (path_bonus - symbol_bonus).max(0.0);
            }
            let static_score = (base
                + (symbol_bonus + definition_bonus + path_bonus).min(policy.bonus_cap))
                * roles.factor(overrides);
            Scored {
                hit,
                base,
                static_score,
                symbol_match,
                symbol_bonus,
                definition_bonus,
                path_bonus,
                support_bonus: 0.0,
                support_count: 0,
                roles,
                overrides,
            }
        })
        .collect::<Vec<_>>();
    if policy.support_weight > 0.0 {
        support::apply(&mut scored, policy.support_weight);
    }
    select(scored, &query, limit, policy)
}

fn select(
    mut scored: Vec<Scored>,
    query: &QueryFeatures,
    limit: usize,
    policy: Policy,
) -> Vec<RankCandidate> {
    let file_decay = FILE_DECAY;
    let single_file = scored
        .iter()
        .all(|s| s.hit.file_id == scored[0].hit.file_id);
    let mut selected_per_file = HashMap::<FileId, u32>::new();
    let mut output = Vec::with_capacity(limit.min(scored.len()));
    while output.len() < limit && !scored.is_empty() {
        let effective = |item: &Scored| {
            let count = if single_file {
                0
            } else {
                selected_per_file
                    .get(&item.hit.file_id)
                    .copied()
                    .unwrap_or(0)
            };
            item.static_score / (1.0 + file_decay * f64::from(count))
        };
        let best = scored
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                effective(b)
                    .total_cmp(&effective(a))
                    .then_with(|| a.hit.rank.cmp(&b.hit.rank))
                    .then_with(|| a.hit.entity_id.as_str().cmp(b.hit.entity_id.as_str()))
            })
            .map_or(0, |(index, _)| index);
        let mut item = scored.swap_remove(best);
        let count = selected_per_file.entry(item.hit.file_id).or_default();
        let factor = if single_file {
            1.0
        } else {
            1.0 / (1.0 + file_decay * f64::from(*count))
        };
        item.hit.score = item.static_score * factor;
        item.hit.rank = output.len() + 1;
        if let Some(trace) = item.hit.trace.as_mut() {
            trace.ranking = Some(SearchRankingTrace {
                policy: policy.name.to_owned(),
                query_features: query.describe(),
                normalized_base: item.base,
                symbol_match: item.symbol_match.to_owned(),
                symbol_bonus: item.symbol_bonus,
                definition_bonus: item.definition_bonus,
                path_bonus: item.path_bonus,
                file_support_bonus: item.support_bonus,
                file_support_count: item.support_count,
                path_roles: item.roles.names(),
                path_overrides: item.overrides.names(),
                path_factor: item.roles.factor(item.overrides),
                static_score: item.static_score,
                file_count_at_selection: *count,
                diversity_factor: factor,
                score: item.hit.score,
                rank: item.hit.rank,
            });
            trace.final_selection.returned_by_limit = true;
            trace.final_selection.cutoff_rank = limit;
        }
        *count = count.saturating_add(1);
        output.push(item.hit);
    }
    output
}

#[cfg(test)]
mod replay;
#[cfg(test)]
mod tests;
