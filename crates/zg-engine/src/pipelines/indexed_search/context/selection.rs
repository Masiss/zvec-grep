use std::{collections::HashSet, env, fs, path::Path};

use crate::{
    api::context::result::{
        ContentRange, ContextItem, ContextQueryGroupMatch, ContextSelectionReason, MatchedBy,
    },
    api::evidence::{EvidenceBudget, EvidenceRequest, assemble as assemble_evidence},
};

use super::items::{clip_fragment_overlap, source_overlap_ratio};

const DEFAULT_CONTEXT_PRIORITY_LIMIT: usize = 6;
const CONTEXT_GROUP_RRF_K: f64 = 60.0;

/// RAG experiment switches and budgets, resolved once from the environment.
///
/// Env names and defaults are unchanged; the raw budget values stay optional
/// because each consumer applies its own default (64 items for the fragment
/// selectors, 10 for the plain budget select and the evidence pack).
pub(super) struct SearchTuning {
    pub(super) coverage_select: bool,
    pub(super) fragment_select: bool,
    pub(super) budget_select: bool,
    pub(super) fragment_flow: bool,
    pub(super) fragment_rank_only: bool,
    pub(super) item_budget: Option<usize>,
    pub(super) byte_budget: Option<usize>,
    pub(super) select_byte_cap: Option<usize>,
}

impl SearchTuning {
    pub(super) fn from_env() -> Self {
        fn budget(name: &str) -> Option<usize> {
            env::var(name).ok().and_then(|value| value.parse().ok())
        }
        Self {
            coverage_select: env::var_os("ZVEC_RAG_QUERY_COVERAGE_SELECT").is_some(),
            fragment_select: env::var_os("ZVEC_RAG_FRAGMENT_RELEVANCE").is_some()
                || env::var_os("ZVEC_RAG_FRAGMENT_SELECT_V2").is_some(),
            budget_select: env::var_os("ZVEC_RAG_BUDGET_SELECT").is_some(),
            fragment_flow: env::var_os("ZVEC_RAG_FRAGMENT_FLOW").is_some(),
            fragment_rank_only: env::var_os("ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY").is_some(),
            item_budget: budget("ZVEC_RAG_ITEM_BUDGET"),
            byte_budget: budget("ZVEC_RAG_BYTE_BUDGET"),
            select_byte_cap: budget("ZVEC_RAG_SELECT_BYTE_CAP"),
        }
    }

    pub(super) fn item_budget_or(&self, default: usize) -> usize {
        self.item_budget.unwrap_or(default)
    }

    pub(super) fn byte_budget_or(&self, default: usize) -> usize {
        self.byte_budget.unwrap_or(default)
    }

    pub(super) fn select_byte_cap(&self) -> Option<usize> {
        self.select_byte_cap
    }
}

pub(super) fn fragment_budget_select(items: Vec<ContextItem>, query: &str) -> Vec<ContextItem> {
    let tuning = SearchTuning::from_env();
    let (item_budget, byte_budget) = (tuning.item_budget_or(64), tuning.byte_budget_or(24 * 1024));
    let terms = {
        let mut terms = query
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|word| word.len() >= 3)
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        terms.sort_unstable();
        terms.dedup();
        terms.truncate(24);
        terms
    };
    let rank_only = tuning.fragment_rank_only;
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        if !seen.insert(dedupe_key_with(&item, tuning.fragment_flow)) {
            continue;
        }
        if rank_only {
            candidates.push((item, 0.0));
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
    let mut selected: Vec<ContextItem> = Vec::new();
    let mut used = 0usize;
    while selected.len() < item_budget && !candidates.is_empty() {
        let utility = |index: usize| -> f64 {
            let (item, coverage) = &candidates[index];
            if rank_only {
                return -(item.rank as f64);
            }
            let overlap = selected
                .iter()
                .map(|other| source_overlap_ratio(item, other))
                .fold(0.0_f64, f64::max);
            item.score.unwrap_or(0.0).max(0.0) + 0.25 * coverage
                - 0.35 * overlap
                - 0.05 * (item.content.len() as f64 / byte_budget.max(1) as f64)
        };
        let best = (0..candidates.len())
            .max_by(|&a, &b| {
                utility(a)
                    .total_cmp(&utility(b))
                    .then_with(|| candidates[a].0.rank.cmp(&candidates[b].0.rank))
            })
            .unwrap_or(0);
        let (item, _) = candidates.swap_remove(best);
        for mut item in clip_fragment_overlap(item, &selected) {
            let cost = item.content.len();
            if used.saturating_add(cost) > byte_budget {
                continue;
            }
            used += cost;
            item.rank = selected.len() + 1;
            item.selection_reason = Some(ContextSelectionReason::GlobalFill);
            selected.push(item);
        }
    }
    selected
}

/// Select full fragments by query-term coverage, with rank as a tie-break.
/// This is an env-gated candidate: it never changes normal or baseline flows.
pub(super) fn coverage_budget_select(
    items: Vec<ContextItem>,
    query: &str,
    item_budget: usize,
    byte_budget: usize,
) -> Vec<ContextItem> {
    let terms = {
        let mut terms = query
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|word| word.len() >= 3)
            .map(|word| word.to_lowercase())
            .collect::<Vec<_>>();
        terms.sort_unstable();
        terms.dedup();
        terms.truncate(24);
        terms
    };
    let fragment_flow = SearchTuning::from_env().fragment_flow;
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let key = dedupe_key_with(&item, fragment_flow);
        if !seen.insert(key.clone()) {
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
        candidates.push((item, coverage, key));
    }
    candidates.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.rank.cmp(&right.0.rank))
            .then_with(|| left.2.cmp(&right.2))
    });
    let mut selected: Vec<ContextItem> = Vec::new();
    let mut used = 0usize;
    for (mut item, _, _) in candidates {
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

pub(super) fn rag_budget_select(items: Vec<ContextItem>) -> Vec<ContextItem> {
    let tuning = SearchTuning::from_env();
    let item_budget = tuning.item_budget_or(10);
    let byte_budget = tuning.byte_budget_or(24 * 1024);
    // Sort indices with every comparator field precomputed once, instead of
    // rebuilding dedupe keys and RRF scores inside the sort comparator.
    let order = global_rank_order(&items, tuning.fragment_flow);
    let mut selected: Vec<ContextItem> = Vec::new();
    let mut used = 0usize;
    for index in order {
        let mut item = items[index].clone();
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

pub(super) fn range_overlap_ratio(left: &ContentRange, right: &ContentRange) -> f64 {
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

pub(super) fn write_verified_pack(
    root: &Path,
    items: &[ContextItem],
    path: &str,
    tuning: &SearchTuning,
) {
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
    let no_prune = tuning.fragment_select;
    let budget = EvidenceBudget {
        max_bytes: if no_prune {
            usize::MAX
        } else {
            tuning.byte_budget_or(24 * 1024)
        },
        max_items: if no_prune {
            items.len().max(1)
        } else {
            tuning.item_budget_or(10)
        },
    };
    if let Ok(pack) = assemble_evidence(root, &requests, budget) {
        if let Ok(text) = serde_json::to_string_pretty(&pack) {
            let _ = fs::write(path, text);
        }
    }
}

pub(super) fn select_and_rank_context_items(
    items: Vec<ContextItem>,
    coverage_group_ids: &[String],
) -> Vec<ContextItem> {
    let fragment_flow = SearchTuning::from_env().fragment_flow;
    // Dedupe by hash map; `keys[i]` is the dedupe key of `deduped[i]`, kept
    // parallel so later stages never rebuild it (the old linear scan rebuilt
    // the key for every candidate on every comparison).
    let mut deduped: Vec<ContextItem> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    let mut index_by_key: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for item in items {
        let key = dedupe_key_with(&item, fragment_flow);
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

fn global_rank_order(items: &[ContextItem], fragment_flow: bool) -> Vec<usize> {
    let keys: Vec<String> = items
        .iter()
        .map(|item| dedupe_key_with(item, fragment_flow))
        .collect();
    global_rank_order_for(items, &keys)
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

fn dedupe_key_with(item: &ContextItem, fragment_flow: bool) -> String {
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

fn rank_as_f64(rank: usize) -> f64 {
    f64::from(u32::try_from(rank).unwrap_or(u32::MAX))
}
