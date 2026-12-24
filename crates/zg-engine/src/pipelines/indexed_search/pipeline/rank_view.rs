use std::collections::HashSet;

use crate::{
    EngineError,
    api::context::{
        options::ContextRouteMode as SearchRouteMode,
        result::{SearchFinalTrace, SearchFusionTrace, SearchHitTrace},
    },
    domain::EntityFragment,
    storage::types::{StorageSearchHit, StoredSearchData, StoredSearchRankData},
};

use super::super::storage::SearchStorage;
use super::super::types::{RankCandidate, SearchEvidence, SearchHit};
use super::fusion::{Candidate, derive_matched_by, recall_traces};

pub(super) struct LoadedRankCandidates {
    pub(super) candidates: Vec<Candidate>,
    pub(super) views: Vec<RankCandidate>,
    pub(super) rank_payload_bytes: u64,
}

#[cfg(test)]
pub(super) fn load_candidates(
    candidates: Vec<Candidate>,
    limit: usize,
    trace: bool,
    storage: &dyn SearchStorage,
) -> Result<Vec<SearchHit>, EngineError> {
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let hits = unique_storage_hits(&candidates);
    let mut data = storage.load_search_hits(&hits)?;
    let mut loaded = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if let Some(hit) = candidate_to_hit(candidate, limit, trace, &mut data)? {
            loaded.push(hit);
        }
    }
    Ok(loaded)
}

pub(super) fn load_rank_candidates(
    candidates: Vec<Candidate>,
    limit: usize,
    trace: bool,
    storage: &dyn SearchStorage,
) -> Result<LoadedRankCandidates, EngineError> {
    if candidates.is_empty() {
        return Ok(LoadedRankCandidates {
            candidates: Vec::new(),
            views: Vec::new(),
            rank_payload_bytes: 0,
        });
    }
    let hits = unique_storage_hits(&candidates);
    let data = storage.load_search_rank_data(&hits)?;
    let rank_payload_bytes = data.rank_payload_bytes;
    let mut retained = Vec::with_capacity(candidates.len());
    let mut views = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let source_index = retained.len();
        if let Some(view) =
            candidate_to_rank_candidate(&candidate, source_index, limit, trace, &data)?
        {
            retained.push(candidate);
            views.push(view);
        }
    }
    Ok(LoadedRankCandidates {
        candidates: retained,
        views,
        rank_payload_bytes,
    })
}

pub(super) fn hydrate_ranked_candidates(
    ranked: Vec<RankCandidate>,
    candidates: Vec<Candidate>,
    limit: usize,
    trace: bool,
    storage: &dyn SearchStorage,
) -> Result<Vec<SearchHit>, EngineError> {
    if ranked.is_empty() {
        return Ok(Vec::new());
    }
    let mut candidates = candidates.into_iter().map(Some).collect::<Vec<_>>();
    let mut selected = Vec::with_capacity(ranked.len());
    for view in ranked {
        let Some(mut candidate) = candidates.get_mut(view.source_index).and_then(Option::take)
        else {
            return Err(EngineError::storage_failure(
                "ranked candidate lost its fused source",
            ));
        };
        candidate.rank = view.rank;
        candidate.score = view.score;
        selected.push((candidate, view.trace));
    }
    let hits = unique_storage_hits(selected.iter().map(|(candidate, _)| candidate));
    let mut data = storage.load_search_hits(&hits)?;
    let mut loaded = Vec::with_capacity(selected.len());
    for (candidate, ranked_trace) in selected {
        if let Some(mut hit) = candidate_to_hit(candidate, limit, trace, &mut data)? {
            hit.trace = ranked_trace;
            loaded.push(hit);
        }
    }
    Ok(loaded)
}

fn unique_storage_hits<'a>(
    candidates: impl IntoIterator<Item = &'a Candidate>,
) -> Vec<StorageSearchHit> {
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .flat_map(|candidate| &candidate.evidence)
        .filter(|evidence| seen.insert(evidence.hit.document_id.clone()))
        .map(|evidence| evidence.hit.clone())
        .collect()
}

pub(super) fn candidate_to_rank_candidate(
    candidate: &Candidate,
    source_index: usize,
    limit: usize,
    trace: bool,
    data: &StoredSearchRankData,
) -> Result<Option<RankCandidate>, EngineError> {
    let Some(stored) = data.entities.get(&candidate.id) else {
        // A file replacement may remove owners after recall has completed.
        return Ok(None);
    };
    if stored.file.id() != candidate.file_id {
        return Err(EngineError::storage_failure(
            "loaded search entity has inconsistent ownership",
        ));
    }
    let mut has_evidence = false;
    for evidence in &candidate.evidence {
        match data.fragment_owners.get(&evidence.hit.document_id) {
            Some(owner) if owner == &candidate.id => has_evidence = true,
            Some(_) => {
                return Err(EngineError::storage_failure(
                    "loaded search fragment has inconsistent ownership",
                ));
            }
            None => {}
        }
    }
    if !has_evidence {
        return Ok(None);
    }
    Ok(Some(RankCandidate {
        source_index,
        entity_id: candidate.id.clone(),
        file_id: stored.file.id(),
        relative_path: stored.file.relative_path().to_path_buf(),
        metadata: stored.metadata.clone(),
        source_range: stored.source_range,
        rank: candidate.rank,
        score: candidate.score,
        trace: candidate_trace(candidate, limit, trace),
    }))
}

pub(super) fn candidate_to_hit(
    candidate: Candidate,
    limit: usize,
    trace: bool,
    data: &mut StoredSearchData,
) -> Result<Option<SearchHit>, EngineError> {
    let matched_by = derive_matched_by(&candidate.sources);
    let hit_trace = candidate_trace(&candidate, limit, trace);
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
        trace: hit_trace,
    }))
}

fn candidate_trace(candidate: &Candidate, limit: usize, enabled: bool) -> Option<SearchHitTrace> {
    enabled.then(|| SearchHitTrace {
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
    })
}

fn route_mode_order(mode: SearchRouteMode) -> u8 {
    match mode {
        SearchRouteMode::Fts => 0,
        SearchRouteMode::Vector => 1,
    }
}
