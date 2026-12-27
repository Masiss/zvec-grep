use std::collections::HashSet;

use crate::api::context::result::{
    ContextItem, ContextQueryGroupMatch, ContextSelectionReason, MatchedBy,
};

const DEFAULT_CONTEXT_PRIORITY_LIMIT: usize = 6;
const CONTEXT_GROUP_RRF_K: f64 = 60.0;

pub(super) fn select_and_rank_context_items(
    items: Vec<ContextItem>,
    coverage_group_ids: &[String],
) -> Vec<ContextItem> {
    // Dedupe by hash map; `keys[i]` is the dedupe key of `deduped[i]`, kept
    // parallel so later stages never rebuild it (the old linear scan rebuilt
    // the key for every candidate on every comparison).
    let mut deduped: Vec<ContextItem> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    let mut index_by_key: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for item in items {
        let key = dedupe_key(&item);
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

fn dedupe_key(item: &ContextItem) -> String {
    item.entity_id.as_ref().map_or_else(
        || format!("range:{}:{:?}", item.absolute_path.display(), item.range),
        |id| format!("entity:{id}"),
    )
}

fn rank_as_f64(rank: usize) -> f64 {
    f64::from(u32::try_from(rank).unwrap_or(u32::MAX))
}
