use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::{
    EngineError,
    api::context::{
        options::ContextRouteMode as SearchRouteMode,
        result::{
            MatchedBy, SearchFinalTrace, SearchFusionTrace, SearchHitTrace, SearchRecallTrace,
        },
    },
    domain::{EntityFragment, EntityId, FileId},
    storage::types::{StorageSearchHit, StorageSearchPath, StoredSearchData},
};

use super::super::storage::SearchStorage;
use super::{FragmentSignals, RRF_K, SearchEvidence, SearchHit};

/// Internal recall record: route strings are shared `Rc`s cloned once per
/// route instead of per hit, and the public `SearchRecallTrace` is only
/// materialized at the load boundary when the caller asked for a trace.
#[derive(Clone, Debug)]
pub(super) struct RecallEntry {
    pub(super) path: SearchRouteMode,
    pub(super) route_id: Rc<str>,
    pub(super) query: Rc<str>,
    pub(super) rank: usize,
    pub(super) score: f64,
}

pub(super) fn recall_traces(entries: &[RecallEntry]) -> Vec<SearchRecallTrace> {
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

pub(super) struct Candidate {
    pub(super) id: EntityId,
    pub(super) file_id: FileId,
    pub(super) sources: HashSet<SearchRouteMode>,
    pub(super) recall: Vec<RecallEntry>,
    pub(super) evidence: Vec<InternalEvidence>,
    pub(super) score: f64,
    pub(super) rank: usize,
}

#[derive(Clone, Debug)]
pub(super) struct FragmentCandidate {
    pub(super) document_id: String,
    pub(super) entity_id: EntityId,
    pub(super) file_id: FileId,
    pub(super) sources: HashSet<SearchRouteMode>,
    pub(super) recall: Vec<RecallEntry>,
    pub(super) signals: FragmentSignals,
    pub(super) score: f64,
    pub(super) rank: usize,
}

pub(super) struct InternalEvidence {
    pub(super) hit: StorageSearchHit,
    pub(super) path: SearchRouteMode,
    pub(super) route_id: Rc<str>,
    pub(super) rank: usize,
}

pub(super) fn fuse_fragment_candidates(
    candidates: &HashMap<EntityId, Candidate>,
) -> Vec<FragmentCandidate> {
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

pub(super) fn load_fragment_candidates(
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

pub(super) fn fuse_candidates(candidates: HashMap<EntityId, Candidate>) -> Vec<Candidate> {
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

pub(super) fn load_candidates(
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

pub(super) fn candidate_to_hit(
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

fn rank_as_f64(rank: usize) -> f64 {
    f64::from(u32::try_from(rank).unwrap_or(u32::MAX))
}
