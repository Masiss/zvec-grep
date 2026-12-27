use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::{
    api::context::{
        options::ContextRouteMode as SearchRouteMode,
        result::{MatchedBy, SearchHitTrace, SearchRecallTrace},
    },
    domain::{EntityId, FileId},
    storage::types::StorageSearchHit,
};

use super::RRF_K;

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

pub(super) struct InternalEvidence {
    pub(super) hit: StorageSearchHit,
    pub(super) path: SearchRouteMode,
    pub(super) route_id: Rc<str>,
    pub(super) rank: usize,
}

/// Sorts by score descending, ties broken by id ascending, then assigns
/// 1-based ranks for fused entity candidates.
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

pub(super) fn derive_matched_by(sources: &HashSet<SearchRouteMode>) -> MatchedBy {
    match (
        sources.contains(&SearchRouteMode::Fts),
        sources.contains(&SearchRouteMode::Vector),
    ) {
        (true, true) => MatchedBy::FtsAndVector,
        (false, true) => MatchedBy::Vector,
        (true | false, false) => MatchedBy::Fts,
    }
}

fn rank_as_f64(rank: usize) -> f64 {
    f64::from(u32::try_from(rank).unwrap_or(u32::MAX))
}
