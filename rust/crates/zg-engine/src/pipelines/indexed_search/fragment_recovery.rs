//! Opt-in A1/C1 recovery policies over the existing fragment budget selector.
//!
//! Both policies are gold-blind. A1 changes only the baseline action order by
//! attaching one adjacent same-entity companion. C1 reserves one absent-file
//! path-facet candidate before replaying the baseline actions.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use crate::api::context::result::{
    ContentRange, ContextItem, ContextQueryGroupMatch, ContextSelectionReason, MatchedBy,
};

use super::context::{
    clip_fragment_overlap, clip_fragment_overlap_with_report, context_byte_offsets,
    context_item_dedupe_key, same_source, source_overlap_ratio,
};
use super::stage_trace::{AcceptPass, StageTrace};

mod answerability;
mod targeted;

const FACET_ROUTE_PREFIX: &str = "facet-";
const FACET_SOURCE_ITEM_CAP: usize = 8;
const FACET_SOURCE_BYTE_CAP: usize = 8 * 1024;

const COMPANION_CAP: usize = 1024;
const RESERVE_CAP: usize = 2048;
const STOPWORDS: &[&str] = &[
    "a",
    "an",
    "and",
    "are",
    "as",
    "at",
    "be",
    "by",
    "do",
    "does",
    "for",
    "from",
    "how",
    "in",
    "is",
    "it",
    "of",
    "on",
    "or",
    "the",
    "their",
    "to",
    "which",
    "when",
    "what",
    "with",
    "row",
    "records",
    "selected",
    "build",
    "synchronized",
    "history",
    "requested",
    "employee",
    "date",
    "fields",
    "form",
    "happens",
    "initialized",
    "its",
];
const IGNORE_PATH: &[&str] = &[
    "services",
    "hris",
    "service",
    "core",
    "executes",
    "general",
    "db",
    "migrations",
    "webs",
    "hrm",
    "controllers",
    "src",
    "steps",
    "administration",
    "views",
    "models",
    "repositories",
    "entities",
    "context",
    "contexts",
];
const GENERIC_COMPONENT: &[&str] = &[
    "employee",
    "organization",
    "holiday",
    "company",
    "setting",
    "view",
    "token",
    "user",
    "app",
    "dashboard",
    "warehouse",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub(super) struct RecoveryOptions {
    pub entity_continuation: bool,
    pub path_facet_reserve: bool,
    pub facet_source_completion: bool,
    pub targeted_evidence: bool,
    pub answerability_reserve: bool,
}

#[derive(Clone)]
struct Candidate {
    item: ContextItem,
    coverage: f64,
    order: usize,
    index: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Role {
    GlobalFill,
    EntityContinuation,
    PathFacetReserve { tier: u8, kind: &'static str },
    FacetSource,
    Targeted { tier: u8, kind: &'static str },
    Answerability { tier: u8, kind: &'static str },
}

impl Role {
    /// The single spelling used by both `coverage_group` and the stage trace.
    fn label(self) -> String {
        match self {
            Self::GlobalFill => "global_fill".to_owned(),
            Self::EntityContinuation => "entity-continuation".to_owned(),
            Self::PathFacetReserve { tier, kind } => format!("path-facet:tier{tier}:{kind}"),
            Self::FacetSource => "facet-source".to_owned(),
            Self::Targeted { tier, kind } => format!("targeted:tier{tier}:{kind}"),
            Self::Answerability { tier, kind } => {
                format!("answerability:tier{tier}:{kind}")
            }
        }
    }
}

struct Planned {
    item: ContextItem,
    role: Role,
    /// Canonical candidate index; carried so the trace can join every accepted piece.
    candidate: usize,
}

struct ReserveChoice {
    candidate_index: usize,
    tier: u8,
    kind: &'static str,
}

#[cfg(test)]
pub(super) fn select(
    items: Vec<ContextItem>,
    query: &str,
    item_budget: usize,
    byte_budget: usize,
    rank_only: bool,
    fragment_flow: bool,
    options: RecoveryOptions,
) -> Vec<ContextItem> {
    let mut trace = StageTrace::disabled();
    select_traced(
        items,
        query,
        item_budget,
        byte_budget,
        rank_only,
        fragment_flow,
        options,
        &mut trace,
    )
}

pub(super) fn select_traced(
    items: Vec<ContextItem>,
    query: &str,
    item_budget: usize,
    byte_budget: usize,
    rank_only: bool,
    fragment_flow: bool,
    options: RecoveryOptions,
    trace: &mut StageTrace,
) -> Vec<ContextItem> {
    let facet_enabled = options.facet_source_completion && fragment_flow;
    let recovery_enabled = options.entity_continuation
        || options.path_facet_reserve
        || facet_enabled
        || options.targeted_evidence
        || options.answerability_reserve;
    let candidates = candidates(
        items,
        query,
        rank_only,
        fragment_flow,
        recovery_enabled,
        trace,
    );
    let baseline = baseline_select(
        &candidates,
        item_budget,
        byte_budget,
        rank_only,
        recovery_enabled,
        trace,
    );
    if !recovery_enabled {
        return finish(baseline);
    }
    // TES and the answerability reserve are opt-in research policies. TES stays
    // exclusive with A1/C1/facet; the answerability reserve rides on top of the
    // pack TES (or the rank-only baseline) actually delivers, so the measured
    // surface stays single-policy and deterministic.
    if options.targeted_evidence || options.answerability_reserve {
        let mut a0_actions = if options.targeted_evidence {
            targeted::reserve_actions(query, &candidates, &baseline)
        } else {
            Vec::new()
        };
        a0_actions.extend(baseline);
        let a0 = accept_actions(a0_actions, item_budget, byte_budget, AcceptPass::A0, trace);
        if !options.answerability_reserve {
            return finish(a0);
        }
        // The reserve is measured against the pack that the baseline actually
        // delivers, then offered ahead of it; both stages share the caps.
        let mut actions =
            answerability::reserve_actions(query, &candidates, &a0, item_budget, byte_budget);
        actions.extend(a0);
        return finish(accept_actions(
            actions,
            item_budget,
            byte_budget,
            AcceptPass::Final,
            trace,
        ));
    }
    if facet_enabled {
        return select_with_facet_source(
            &candidates,
            query,
            item_budget,
            byte_budget,
            rank_only,
            options,
            trace,
        );
    }

    let reserve = options
        .path_facet_reserve
        .then(|| choose_reserve(query, &candidates, &baseline, &HashSet::new()))
        .flatten();
    let reserve_item = reserve
        .as_ref()
        .and_then(|choice| candidates.get(choice.candidate_index))
        .map(|candidate| (candidate.item.clone(), candidate.index));
    let mut remaining = candidates;
    if let Some(choice) = &reserve {
        remaining.remove(choice.candidate_index);
    }

    let baseline = if options.entity_continuation {
        select_with_companions(remaining, item_budget, byte_budget, rank_only, trace)
    } else {
        baseline
    };
    let Some(choice) = reserve else {
        return finish(baseline);
    };
    let Some((reserve_item, reserve_index)) = reserve_item else {
        return finish(baseline);
    };

    // The reserve was absent from canonical C0 and is removed from A1's
    // candidate pool, so it is always the first action and never an A1 parent.
    let mut actions = vec![Planned {
        item: reserve_item,
        role: Role::PathFacetReserve {
            tier: choice.tier,
            kind: choice.kind,
        },
        candidate: reserve_index,
    }];
    actions.extend(baseline);
    finish(accept_actions(
        actions,
        item_budget,
        byte_budget,
        AcceptPass::Final,
        trace,
    ))
}

fn select_with_facet_source(
    candidates: &[Candidate],
    query: &str,
    item_budget: usize,
    byte_budget: usize,
    rank_only: bool,
    options: RecoveryOptions,
    trace: &mut StageTrace,
) -> Vec<ContextItem> {
    let mut supported_sources = HashMap::<(PathBuf, String), HashSet<String>>::new();
    let facet_routes = candidates
        .iter()
        .map(|candidate| {
            candidate
                .item
                .trace
                .as_ref()
                .into_iter()
                .flat_map(|trace| &trace.recall)
                .filter(|recall| recall.route_id.starts_with(FACET_ROUTE_PREFIX))
                .map(|recall| recall.route_id.clone())
                .collect::<HashSet<_>>()
        })
        .collect::<Vec<_>>();
    for (candidate, routes) in candidates.iter().zip(&facet_routes) {
        let Some(source) = source_key(&candidate.item) else {
            continue;
        };
        if !routes.is_empty() {
            supported_sources
                .entry(source)
                .or_default()
                .extend(routes.iter().cloned());
        }
    }
    supported_sources.retain(|_, routes| routes.len() >= 2);
    let mut facet_indices = candidates
        .iter()
        .enumerate()
        .filter(|(index, candidate)| {
            !facet_routes[*index].is_empty()
                && source_key(&candidate.item)
                    .is_some_and(|source| supported_sources.contains_key(&source))
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    facet_indices.sort_by_key(|&index| {
        candidates[index]
            .item
            .fragment_id
            .as_deref()
            .map(str::to_owned)
            .unwrap_or_default()
    });
    facet_indices.sort_by_key(|&index| {
        context_byte_offsets(&candidates[index].item.content_range)
            .map_or(usize::MAX, |(start, _)| start)
    });
    let mut facet_actions = Vec::new();
    let mut facet_bytes = 0usize;
    let mut accepted_facet_indices = Vec::new();
    'facet_cap: for &index in &facet_indices {
        for piece in clip_fragment_overlap(
            candidates[index].item.clone(),
            &selected_items(&facet_actions),
        ) {
            let cost = piece.content.len();
            if facet_actions.len() >= FACET_SOURCE_ITEM_CAP
                || facet_bytes.saturating_add(cost) > FACET_SOURCE_BYTE_CAP
            {
                facet_actions.clear();
                accepted_facet_indices.clear();
                break 'facet_cap;
            }
            facet_bytes += cost;
            facet_actions.push(Planned {
                item: piece,
                role: Role::FacetSource,
                candidate: candidates[index].index,
            });
            accepted_facet_indices.push(index);
        }
    }
    let facet_present = accepted_facet_indices
        .iter()
        .filter_map(|&index| source_key(&candidates[index].item))
        .collect::<HashSet<_>>();
    let mut remaining = candidates
        .iter()
        .enumerate()
        .filter(|(index, _)| !accepted_facet_indices.contains(index))
        .map(|(_, candidate)| candidate.clone())
        .collect::<Vec<_>>();
    let baseline = baseline_select(&remaining, item_budget, byte_budget, rank_only, true, trace);
    let reserve = options
        .path_facet_reserve
        .then(|| choose_reserve(query, &remaining, &baseline, &facet_present))
        .flatten();
    let reserve_action = reserve
        .as_ref()
        .map(|choice| {
            remaining
                .get(choice.candidate_index)
                .map(|candidate| Planned {
                    item: candidate.item.clone(),
                    role: Role::PathFacetReserve {
                        tier: choice.tier,
                        kind: choice.kind,
                    },
                    candidate: candidate.index,
                })
        })
        .flatten();
    if let Some(choice) = reserve.as_ref() {
        remaining.remove(choice.candidate_index);
    }
    let baseline = if options.entity_continuation {
        select_with_companions(remaining, item_budget, byte_budget, rank_only, trace)
    } else {
        baseline
    };
    let mut actions = facet_actions;
    actions.extend(reserve_action);
    actions.extend(baseline);
    finish(accept_actions(
        actions,
        item_budget,
        byte_budget,
        AcceptPass::Final,
        trace,
    ))
}

fn candidates(
    items: Vec<ContextItem>,
    query: &str,
    rank_only: bool,
    fragment_flow: bool,
    merge_provenance: bool,
    trace: &mut StageTrace,
) -> Vec<Candidate> {
    let terms = query_terms(query);
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for item in items {
        let key = context_item_dedupe_key(&item, fragment_flow);
        if let Some(&index) = seen.get(&key) {
            if merge_provenance {
                merge_candidate_provenance(&mut candidates[index], item);
            }
            trace.merge_duplicate(candidates[index].index);
            continue;
        }
        seen.insert(key, candidates.len());
        let coverage = if rank_only || terms.is_empty() {
            0.0
        } else {
            let lower = item.content.to_lowercase();
            terms
                .iter()
                .filter(|term| lower.contains(term.as_str()))
                .count() as f64
                / terms.len() as f64
        };
        let index = candidates.len();
        trace.candidate(index, &item);
        candidates.push(Candidate {
            item,
            coverage,
            order: index,
            index,
        });
    }
    candidates
}

fn merge_candidate_provenance(candidate: &mut Candidate, item: ContextItem) {
    candidate.item.rank = candidate.item.rank.min(item.rank);
    candidate.item.score = match (candidate.item.score, item.score) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (None, right @ Some(_)) => right,
        (left @ Some(_), None) => left,
        (None, None) => None,
    };
    let mut matched_by = merge_matched_by(candidate.item.matched_by, item.matched_by);
    for group in candidate.item.query_groups.iter().chain(&item.query_groups) {
        matched_by = merge_matched_by(matched_by, group.matched_by);
    }
    merge_query_group_matches(&mut candidate.item.query_groups, &item.query_groups);
    candidate.item.matched_by = matched_by;
}

fn merge_query_group_matches(
    target: &mut Vec<ContextQueryGroupMatch>,
    additional: &[ContextQueryGroupMatch],
) {
    for item in additional {
        if let Some(existing) = target.iter_mut().find(|candidate| candidate.id == item.id) {
            let matched_by = merge_matched_by(existing.matched_by, item.matched_by);
            if item.rank < existing.rank {
                *existing = item.clone();
            }
            existing.matched_by = matched_by;
        } else {
            target.push(item.clone());
        }
    }
    target.sort_by_key(|item| query_group_number(&item.id));
}

fn merge_matched_by(left: MatchedBy, right: MatchedBy) -> MatchedBy {
    match (left, right) {
        (MatchedBy::Lexical, _) | (_, MatchedBy::Lexical) => MatchedBy::Lexical,
        (MatchedBy::FtsAndVector, _) | (_, MatchedBy::FtsAndVector) => MatchedBy::FtsAndVector,
        (MatchedBy::Fts, MatchedBy::Vector) | (MatchedBy::Vector, MatchedBy::Fts) => {
            MatchedBy::FtsAndVector
        }
        (MatchedBy::Fts, MatchedBy::Fts) => MatchedBy::Fts,
        (MatchedBy::Vector, MatchedBy::Vector) => MatchedBy::Vector,
    }
}

fn query_group_number(id: &str) -> usize {
    id.strip_prefix('Q')
        .and_then(|value| value.parse().ok())
        .unwrap_or(usize::MAX)
}

fn query_terms(query: &str) -> Vec<String> {
    super::text::query_terms(query)
}

fn baseline_select(
    candidates: &[Candidate],
    item_budget: usize,
    byte_budget: usize,
    rank_only: bool,
    recovery_enabled: bool,
    trace: &mut StageTrace,
) -> Vec<Planned> {
    let mut candidates = candidates.to_vec();
    let mut selected = Vec::new();
    let mut used = 0usize;
    while selected.len() < item_budget && !candidates.is_empty() {
        let utility = |index: usize| -> f64 {
            let candidate = &candidates[index];
            if rank_only {
                return -(candidate.item.rank as f64);
            }
            let overlap = selected
                .iter()
                .map(|selected: &Planned| source_overlap_ratio(&candidate.item, &selected.item))
                .fold(0.0_f64, f64::max);
            candidate.item.score.unwrap_or(0.0).max(0.0) + 0.25 * candidate.coverage
                - 0.35 * overlap
                - 0.05 * (candidate.item.content.len() as f64 / byte_budget.max(1) as f64)
        };
        let best = (0..candidates.len())
            .max_by(|&left, &right| {
                utility(left).total_cmp(&utility(right)).then_with(|| {
                    if recovery_enabled {
                        candidates[right]
                            .item
                            .rank
                            .cmp(&candidates[left].item.rank)
                            .then_with(|| candidates[right].order.cmp(&candidates[left].order))
                    } else {
                        candidates[left].item.rank.cmp(&candidates[right].item.rank)
                    }
                })
            })
            .unwrap_or(0);
        let candidate = candidates.swap_remove(best);
        // Legacy flag-off selection checks capacity around the whole candidate.
        // Recovery actions instead cap every overlap-clipped piece individually.
        accept_with_caps(
            candidate.item,
            candidate.index,
            Role::GlobalFill,
            &mut selected,
            &mut used,
            if recovery_enabled {
                item_budget
            } else {
                usize::MAX
            },
            byte_budget,
            AcceptPass::Baseline,
            trace,
        );
    }
    selected
}

fn selected_items(selected: &[Planned]) -> Vec<ContextItem> {
    selected
        .iter()
        .map(|planned| planned.item.clone())
        .collect()
}

fn accept_actions(
    actions: Vec<Planned>,
    item_budget: usize,
    byte_budget: usize,
    pass: AcceptPass,
    trace: &mut StageTrace,
) -> Vec<Planned> {
    let mut selected = Vec::new();
    let mut used = 0usize;
    for action in actions {
        accept_with_caps(
            action.item,
            action.candidate,
            action.role,
            &mut selected,
            &mut used,
            item_budget,
            byte_budget,
            pass,
            trace,
        );
    }
    selected
}

fn select_with_companions(
    candidates: Vec<Candidate>,
    item_budget: usize,
    byte_budget: usize,
    rank_only: bool,
    trace: &mut StageTrace,
) -> Vec<Planned> {
    let mut candidates = candidates;
    let mut selected: Vec<Planned> = Vec::new();
    let mut used = 0usize;
    while selected.len() < item_budget && !candidates.is_empty() {
        let utility = |index: usize| -> f64 {
            let candidate = &candidates[index];
            if rank_only {
                return -(candidate.item.rank as f64);
            }
            let overlap = selected
                .iter()
                .map(|planned| source_overlap_ratio(&candidate.item, &planned.item))
                .fold(0.0_f64, f64::max);
            candidate.item.score.unwrap_or(0.0).max(0.0) + 0.25 * candidate.coverage
                - 0.35 * overlap
                - 0.05 * (candidate.item.content.len() as f64 / byte_budget.max(1) as f64)
        };
        let best = (0..candidates.len())
            .max_by(|&left, &right| {
                utility(left).total_cmp(&utility(right)).then_with(|| {
                    candidates[right]
                        .item
                        .rank
                        .cmp(&candidates[left].item.rank)
                        .then_with(|| candidates[right].order.cmp(&candidates[left].order))
                })
            })
            .unwrap_or(0);
        let parent = candidates.swap_remove(best);
        let accepted_parent = accept_with_caps(
            parent.item.clone(),
            parent.index,
            Role::GlobalFill,
            &mut selected,
            &mut used,
            item_budget,
            byte_budget,
            AcceptPass::Baseline,
            trace,
        );
        if accepted_parent == 0 {
            continue;
        }

        let Some((parent_start, parent_end)) = source_interval(&parent.item) else {
            continue;
        };
        let mut eligible = Vec::new();
        for (index, companion) in candidates.iter().enumerate() {
            if !same_entity_source(&parent.item, &companion.item) {
                continue;
            }
            let Some((start, end)) = source_interval(&companion.item) else {
                continue;
            };
            if start > parent_end || end < parent_start {
                continue;
            }
            let pieces = clip_fragment_overlap(companion.item.clone(), &selected_items(&selected));
            let incremental = pieces
                .iter()
                .map(|piece| piece.content.len())
                .sum::<usize>();
            if (1..=COMPANION_CAP).contains(&incremental) {
                eligible.push((index, companion.item.rank, companion.order, incremental));
            }
        }
        let Some((index, _, _, incremental)) = eligible
            .into_iter()
            .min_by_key(|(_, rank, order, _)| (*rank, *order))
        else {
            continue;
        };
        let companion = candidates.remove(index);
        let before = selected.len();
        accept_with_caps(
            companion.item.clone(),
            companion.index,
            Role::EntityContinuation,
            &mut selected,
            &mut used,
            item_budget,
            byte_budget,
            AcceptPass::Baseline,
            trace,
        );
        let accepted_bytes = selected[before..]
            .iter()
            .map(|planned| planned.item.content.len())
            .sum::<usize>();
        if accepted_bytes < incremental {
            tracing::debug!(
                fragment_id = companion.item.fragment_id.as_deref().unwrap_or("<none>"),
                reason = "budget_or_item_cap",
                "companion piece skipped"
            );
        }
    }
    selected
}

fn accept_with_caps(
    item: ContextItem,
    candidate: usize,
    role: Role,
    selected: &mut Vec<Planned>,
    used: &mut usize,
    item_budget: usize,
    byte_budget: usize,
    pass: AcceptPass,
    trace: &mut StageTrace,
) -> usize {
    let before = selected.len();
    let requested_range = context_byte_offsets(&item.content_range);
    let requested_bytes = item.content.len();
    let selected_items = selected_items(selected);
    let (pieces, clip) = clip_fragment_overlap_with_report(item, &selected_items);
    let mut kept = Vec::new();
    let mut dropped = Vec::new();
    for piece in pieces {
        let cost = piece.content.len();
        let range = context_byte_offsets(&piece.content_range).unwrap_or((0, 0));
        if selected.len() >= item_budget {
            dropped.push((range.0, range.1, cost, "item_cap"));
            continue;
        }
        if used.saturating_add(cost) > byte_budget {
            dropped.push((range.0, range.1, cost, "byte_cap"));
            continue;
        }
        *used += cost;
        kept.push((range.0, range.1, cost, role.label()));
        selected.push(Planned {
            item: piece,
            role,
            candidate,
        });
    }
    trace.visit(
        candidate,
        pass,
        requested_range,
        requested_bytes,
        &clip,
        &kept,
        &dropped,
    );
    selected.len() - before
}

fn finish(selected: Vec<Planned>) -> Vec<ContextItem> {
    selected
        .into_iter()
        .enumerate()
        .map(|(index, planned)| {
            let mut item = planned.item;
            item.rank = index + 1;
            item.selection_reason = Some(ContextSelectionReason::GlobalFill);
            if planned.role != Role::GlobalFill {
                item.coverage_group = Some(planned.role.label());
            }
            item
        })
        .collect()
}

fn same_entity_source(left: &ContextItem, right: &ContextItem) -> bool {
    left.entity_id.is_some()
        && left.entity_id == right.entity_id
        && same_source(left, right)
        && left
            .file_sha256
            .as_deref()
            .zip(right.file_sha256.as_deref())
            .is_some_and(|(left, right)| left.eq_ignore_ascii_case(right))
}

fn source_interval(item: &ContextItem) -> Option<(usize, usize)> {
    if !matches!(item.content_range, ContentRange::Text { .. }) {
        return None;
    }
    let (start, end) = context_byte_offsets(&item.content_range)?;
    (start <= end && end - start == item.content.len()).then_some((start, end))
}

fn choose_reserve(
    question: &str,
    candidates: &[Candidate],
    baseline: &[Planned],
    facet_present: &HashSet<(PathBuf, String)>,
) -> Option<ReserveChoice> {
    let mut present = baseline
        .iter()
        .filter_map(|planned| source_key(&planned.item))
        .collect::<HashSet<_>>();
    present.extend(facet_present.iter().cloned());
    let question_terms = content_terms(question);
    let mut eligible = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let Some(source) = source_key(&candidate.item) else {
            continue;
        };
        if present.contains(&source) {
            continue;
        }
        let (tier, kind) = path_tier(&candidate.item.relative_path, question);
        if tier == 0 {
            continue;
        }
        let Some(kind) = kind else {
            continue;
        };
        let Some((start, end)) = source_interval(&candidate.item) else {
            continue;
        };
        if end - start > RESERVE_CAP {
            continue;
        }
        let shared = question_terms
            .intersection(&content_terms(&candidate.item.content))
            .count();
        if shared == 0 {
            continue;
        }
        let Some(fragment_id) = candidate.item.fragment_id.as_deref() else {
            continue;
        };
        eligible.push((index, tier, kind, shared, candidate.item.rank, fragment_id));
    }
    let Some(best_tier) = eligible.iter().map(|(_, tier, _, _, _, _)| *tier).max() else {
        return None;
    };
    let mut ranked = eligible
        .into_iter()
        .filter(|(_, tier, _, _, _, _)| *tier == best_tier)
        .collect::<Vec<_>>();
    ranked.sort_by(|left, right| {
        right
            .3
            .cmp(&left.3)
            .then_with(|| left.4.cmp(&right.4))
            .then_with(|| left.5.cmp(&right.5))
    });
    ranked
        .into_iter()
        .next()
        .map(|(candidate_index, tier, kind, _, _, _)| ReserveChoice {
            candidate_index,
            tier,
            kind,
        })
}

fn source_key(item: &ContextItem) -> Option<(PathBuf, String)> {
    item.file_sha256
        .as_ref()
        .map(|sha| (item.relative_path.clone(), sha.to_ascii_lowercase()))
}

pub(super) fn normalize(text: &str) -> String {
    let without_ampersands = remove_word_ampersands(text);
    let split = split_camel_case(&without_ampersands);
    let mut tokens = String::new();
    for character in split.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_alphanumeric() {
            tokens.push(character);
        } else {
            tokens.push(' ');
        }
    }
    tokens
        .split_whitespace()
        .map(singularize)
        .collect::<Vec<_>>()
        .join(" ")
}

fn remove_word_ampersands(text: &str) -> String {
    let chars = text.chars().collect::<Vec<_>>();
    let mut output = String::new();
    for (index, current) in chars.iter().copied().enumerate() {
        let between_words = current == '&'
            && index
                .checked_sub(1)
                .and_then(|previous| chars.get(previous))
                .is_some_and(|previous| is_word(*previous))
            && chars.get(index + 1).is_some_and(|next| is_word(*next));
        if !between_words {
            output.push(current);
        }
    }
    output
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn split_camel_case(text: &str) -> String {
    let mut output = String::new();
    let mut previous = None;
    for current in text.chars() {
        if previous.is_some_and(|previous: char| {
            (previous.is_ascii_lowercase() || previous.is_ascii_digit())
                && current.is_ascii_uppercase()
        }) {
            output.push(' ');
        }
        output.push(current);
        previous = Some(current);
    }
    output
}

fn singularize(token: &str) -> String {
    if token.ends_with("ies") && token.len() > 4 {
        format!("{}y", &token[..token.len() - 3])
    } else if token.ends_with('s') && token.len() > 3 && !token.ends_with("ss") {
        token[..token.len() - 1].to_owned()
    } else {
        token.to_owned()
    }
}

pub(super) fn content_terms(text: &str) -> HashSet<String> {
    normalize(text)
        .split_whitespace()
        .filter(|token| token.len() > 1 && !STOPWORDS.contains(token))
        .map(str::to_owned)
        .collect()
}

pub(super) fn path_tier(path: &Path, question: &str) -> (u8, Option<&'static str>) {
    let mentioned = mentioned_filenames(question);
    if !mentioned.is_empty() {
        let basename = path.file_name().and_then(|name| name.to_str());
        return if basename.is_some_and(|name| {
            mentioned
                .iter()
                .any(|mentioned| mentioned.eq_ignore_ascii_case(name))
        }) {
            (3, Some("filename"))
        } else {
            (0, None)
        };
    }

    let normalized_question = format!(" {} ", normalize(question));
    if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
        let stem = normalize(stem);
        if stem.split_whitespace().count() >= 3
            && normalized_question.contains(&format!(" {stem} "))
        {
            return (2, Some("stem"));
        }
    }
    if let Some(parent) = path.parent() {
        for component in parent.components() {
            let Some(raw) = component.as_os_str().to_str() else {
                continue;
            };
            let component = normalize(raw);
            let tokens = component.split_whitespace().collect::<HashSet<_>>();
            if tokens.len() >= 2
                && !tokens.iter().all(|token| IGNORE_PATH.contains(token))
                && !tokens.iter().all(|token| GENERIC_COMPONENT.contains(token))
                && normalized_question.contains(&format!(" {component} "))
            {
                return (1, Some("component"));
            }
        }
    }
    (0, None)
}

fn mentioned_filenames(question: &str) -> Vec<String> {
    let bytes = question.as_bytes();
    let mut found = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if !is_filename_char(bytes[index]) {
            index += question[index..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let start = index;
        while index < bytes.len() && is_filename_char(bytes[index]) {
            index += 1;
        }
        let run = &question[start..index];
        let mut best_end = None;
        for (offset, _) in run.match_indices('.') {
            if offset == 0 {
                continue;
            }
            let extension = run[offset..].to_ascii_lowercase();
            let length = if extension.starts_with(".cs") {
                3
            } else if extension.starts_with(".sql") {
                4
            } else {
                continue;
            };
            let end = offset + length;
            let boundary = run[end..]
                .chars()
                .next()
                .is_none_or(|next| !next.is_alphanumeric() && next != '_');
            if boundary {
                best_end = Some(best_end.map_or(end, |current: usize| current.max(end)));
            }
        }
        if let Some(end) = best_end {
            found.push(run[..end].to_owned());
        }
    }
    found
}

fn is_filename_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-')
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::api::context::result::{
        ContextContentRole, ContextItemKind, ContextItemStatus, ContextQueryGroupMatch,
        ContextQueryGroupRole, MatchedBy, SearchFinalTrace, SearchFusionTrace, SearchHitTrace,
        SearchRecallTrace,
    };
    use crate::pipelines::indexed_search::stage_trace::StageTrace;

    fn item(
        fragment_id: &str,
        path: &str,
        rank: usize,
        score: f64,
        entity_id: &str,
        start: usize,
        content: &str,
    ) -> ContextItem {
        ContextItem {
            kind: ContextItemKind::IndexedEntity,
            rank,
            absolute_path: PathBuf::from(format!("/workspace/{path}")),
            relative_path: PathBuf::from(path),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: start,
                end_byte_offset: start + content.len(),
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            excerpt_range: None,
            content_range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: start,
                end_byte_offset: start + content.len(),
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            match_ranges: Vec::new(),
            content: content.to_owned(),
            outline: None,
            content_role: Some(ContextContentRole::Source),
            status: ContextItemStatus::Fresh,
            score: Some(score),
            matched_by: MatchedBy::Fts,
            metadata: None,
            entity_id: Some(entity_id.to_owned()),
            fragment_id: Some(fragment_id.to_owned()),
            file_sha256: Some("sha-a".to_owned()),
            container: None,
            trace: None,
            query_groups: Vec::new(),
            selection_reason: None,
            coverage_group: None,
        }
    }

    fn query_group(id: &str, rank: usize, matched_by: MatchedBy) -> ContextQueryGroupMatch {
        ContextQueryGroupMatch {
            id: id.to_owned(),
            query: id.to_owned(),
            role: ContextQueryGroupRole::Primary,
            rank,
            matched_by,
        }
    }

    fn with_facet_routes(mut value: ContextItem, routes: &[&str]) -> ContextItem {
        value.trace = Some(SearchHitTrace {
            recall: routes
                .iter()
                .enumerate()
                .map(|(index, route)| SearchRecallTrace {
                    path: crate::api::context::options::ContextRouteMode::Vector,
                    route_id: (*route).to_owned(),
                    query: (*route).to_owned(),
                    found: true,
                    rank: Some(index + 1),
                    score: Some(0.5),
                    forced: false,
                    reason: None,
                })
                .collect(),
            ranking: None,
            fusion: SearchFusionTrace {
                rank: value.rank,
                score: value.score.unwrap_or(0.0),
                forced: false,
            },
            final_selection: SearchFinalTrace {
                returned_by_limit: false,
                cutoff_rank: usize::MAX,
            },
        });
        value
    }

    fn select(
        items: Vec<ContextItem>,
        query: &str,
        bytes: usize,
        options: RecoveryOptions,
    ) -> Vec<ContextItem> {
        super::select(items, query, 64, bytes, true, true, options)
    }

    fn ids(items: &[ContextItem]) -> Vec<&str> {
        items
            .iter()
            .map(|item| item.fragment_id.as_deref().expect("synthetic fragment ID"))
            .collect()
    }

    fn legacy_baseline_select(
        items: Vec<ContextItem>,
        query: &str,
        item_budget: usize,
        byte_budget: usize,
        rank_only: bool,
    ) -> Vec<ContextItem> {
        let terms = query_terms(query);
        let mut candidates = Vec::new();
        let mut seen = HashSet::new();
        for item in items {
            if !seen.insert(format!(
                "fragment:{}",
                item.fragment_id.as_deref().expect("synthetic fragment ID")
            )) {
                continue;
            }
            let coverage = if rank_only || terms.is_empty() {
                0.0
            } else {
                let lower = item.content.to_lowercase();
                terms
                    .iter()
                    .filter(|term| lower.contains(term.as_str()))
                    .count() as f64
                    / terms.len() as f64
            };
            candidates.push((item, coverage));
        }
        let mut selected = Vec::new();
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
                .max_by(|&left, &right| {
                    utility(left)
                        .total_cmp(&utility(right))
                        .then_with(|| candidates[left].0.rank.cmp(&candidates[right].0.rank))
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

    const A1: RecoveryOptions = RecoveryOptions {
        entity_continuation: true,
        path_facet_reserve: false,
        facet_source_completion: false,
        targeted_evidence: false,
        answerability_reserve: false,
    };
    const C1: RecoveryOptions = RecoveryOptions {
        entity_continuation: false,
        path_facet_reserve: true,
        facet_source_completion: false,
        targeted_evidence: false,
        answerability_reserve: false,
    };
    const FACET: RecoveryOptions = RecoveryOptions {
        entity_continuation: false,
        path_facet_reserve: false,
        facet_source_completion: true,
        targeted_evidence: false,
        answerability_reserve: false,
    };
    const FACET_C1: RecoveryOptions = RecoveryOptions {
        entity_continuation: false,
        path_facet_reserve: true,
        facet_source_completion: true,
        targeted_evidence: false,
        answerability_reserve: false,
    };
    const FACET_A1: RecoveryOptions = RecoveryOptions {
        entity_continuation: true,
        path_facet_reserve: false,
        facet_source_completion: true,
        targeted_evidence: false,
        answerability_reserve: false,
    };

    #[test]
    fn facet_source_precedes_c1_and_baseline() {
        let facet = with_facet_routes(
            item(
                "facet",
                "src/History.sql",
                100,
                0.1,
                "facet-entity",
                0,
                "holiday",
            ),
            &["facet-01", "facet-02"],
        );
        let c1 = item(
            "c1",
            "src/PayrollAudit/File.cs",
            50,
            1.0,
            "c1-entity",
            0,
            "payroll",
        );
        let baseline = item(
            "baseline",
            "src/Other.cs",
            1,
            1.0,
            "base-entity",
            0,
            "other",
        );
        let filler = item(
            "filler",
            "src/Filler.cs",
            2,
            1.0,
            "fill-entity",
            0,
            "filler",
        );
        let filler_two = item(
            "filler-two",
            "src/FillerTwo.cs",
            3,
            1.0,
            "fill-two-entity",
            0,
            "filler",
        );
        let selected = super::select(
            vec![baseline, filler, filler_two, c1, facet],
            "payroll audit",
            3,
            24576,
            true,
            true,
            FACET_C1,
        );
        assert_eq!(ids(&selected), ["facet", "c1", "baseline"]);
        assert_eq!(selected[0].coverage_group.as_deref(), Some("facet-source"));
        assert_eq!(
            selected[1].coverage_group.as_deref(),
            Some("path-facet:tier1:component")
        );
    }

    #[test]
    fn facet_source_excludes_main_only_fragments_and_blocks_same_source_c1() {
        let facet = with_facet_routes(
            item(
                "facet",
                "src/PayrollAudit/File.cs",
                100,
                0.1,
                "facet-entity",
                0,
                "payroll",
            ),
            &["facet-01", "facet-02"],
        );
        let main_only = item(
            "main-only",
            "src/PayrollAudit/File.cs",
            1,
            1.0,
            "main-entity",
            20,
            "audit",
        );
        let other = item(
            "other",
            "src/PayrollAudit/Other.cs",
            50,
            1.0,
            "other-entity",
            0,
            "payroll",
        );
        let filler = item(
            "filler",
            "src/Filler.cs",
            2,
            1.0,
            "fill-entity",
            0,
            "filler",
        );
        let filler_two = item(
            "filler-two",
            "src/FillerTwo.cs",
            3,
            1.0,
            "fill-two-entity",
            0,
            "filler",
        );
        let selected = super::select(
            vec![main_only, filler, filler_two, other, facet],
            "payroll audit",
            3,
            24576,
            true,
            true,
            FACET_C1,
        );
        assert_eq!(ids(&selected), ["facet", "other", "main-only"]);
        assert_eq!(selected[0].coverage_group.as_deref(), Some("facet-source"));
        assert_eq!(
            selected[1].coverage_group.as_deref(),
            Some("path-facet:tier1:component")
        );
        assert_eq!(selected[2].coverage_group, None);
    }

    #[test]
    fn facet_source_cannot_be_reused_as_an_a1_companion() {
        let facet = with_facet_routes(
            item(
                "facet",
                "src/History.sql",
                100,
                0.1,
                "shared-entity",
                0,
                "abcde",
            ),
            &["facet-01", "facet-02"],
        );
        let companion = item(
            "companion",
            "src/History.sql",
            1,
            1.0,
            "shared-entity",
            5,
            "fghij",
        );
        let selected = select(vec![companion, facet], "history", 24576, FACET_A1);
        assert_eq!(ids(&selected), ["facet", "companion"]);
        assert_eq!(selected[0].coverage_group.as_deref(), Some("facet-source"));
        assert_eq!(selected[1].coverage_group, None);
    }

    #[test]
    fn facet_source_selector_noops_when_union_exceeds_either_cap() {
        let nine = (0..9)
            .map(|index| {
                with_facet_routes(
                    item(
                        &format!("f{index}"),
                        "src/History.sql",
                        index + 1,
                        1.0,
                        "entity",
                        index * 2,
                        "xx",
                    ),
                    &["facet-01", "facet-02"],
                )
            })
            .collect::<Vec<_>>();
        let selected = select(nine, "history", 24576, FACET);
        assert_eq!(selected.len(), 9);
        assert!(selected.iter().all(|item| item.coverage_group.is_none()));

        let oversized = vec![
            with_facet_routes(
                item(
                    "large-a",
                    "src/History.sql",
                    1,
                    1.0,
                    "entity-a",
                    0,
                    &"x".repeat(5000),
                ),
                &["facet-01", "facet-02"],
            ),
            with_facet_routes(
                item(
                    "large-b",
                    "src/History.sql",
                    2,
                    1.0,
                    "entity-b",
                    5000,
                    &"x".repeat(5000),
                ),
                &["facet-01", "facet-02"],
            ),
        ];
        let selected = select(oversized, "history", 24576, FACET);
        assert_eq!(ids(&selected), ["large-a", "large-b"]);
        assert!(selected.iter().all(|item| item.coverage_group.is_none()));
    }

    #[test]
    fn recovery_candidates_merge_duplicate_provenance_without_replacing_content() {
        let mut first = item("shared", "src/Shared.cs", 7, 2.0, "entity", 0, "first");
        first.query_groups = vec![
            query_group("Q2", 5, MatchedBy::Fts),
            query_group("Q1", 8, MatchedBy::Vector),
        ];
        let mut second = item("shared", "src/Shared.cs", 3, 9.0, "entity", 0, "second");
        second.matched_by = MatchedBy::Vector;
        second.query_groups = vec![
            query_group("Q3", 4, MatchedBy::Vector),
            query_group("Q2", 2, MatchedBy::FtsAndVector),
        ];
        let mut third = item("shared", "src/Shared.cs", 5, 0.0, "entity", 0, "third");
        third.score = None;
        third.query_groups = vec![query_group("Q4", 1, MatchedBy::Fts)];
        let items = vec![first, second, third];

        for fragment_flow in [false, true] {
            let candidates = super::candidates(
                items.clone(),
                "first",
                true,
                fragment_flow,
                true,
                &mut StageTrace::disabled(),
            );
            assert_eq!(candidates.len(), 1);
            let candidate = &candidates[0];
            assert_eq!(candidate.item.content, "first");
            assert_eq!(candidate.item.rank, 3);
            assert_eq!(candidate.item.score, Some(9.0));
            assert_eq!(candidate.item.matched_by, MatchedBy::FtsAndVector);
            assert_eq!(
                candidate
                    .item
                    .query_groups
                    .iter()
                    .map(|group| group.id.as_str())
                    .collect::<Vec<_>>(),
                ["Q1", "Q2", "Q3", "Q4"]
            );
            assert_eq!(candidate.item.query_groups[1].rank, 2);
            assert_eq!(
                candidate.item.query_groups[1].matched_by,
                MatchedBy::FtsAndVector
            );

            let legacy = super::candidates(
                items.clone(),
                "first",
                true,
                fragment_flow,
                false,
                &mut StageTrace::disabled(),
            );
            assert_eq!(legacy.len(), 1);
            assert_eq!(legacy[0].item.content, "first");
            assert_eq!(legacy[0].item.rank, 7);
            assert_eq!(legacy[0].item.score, Some(2.0));
            assert_eq!(legacy[0].item.matched_by, MatchedBy::Fts);
            assert_eq!(legacy[0].item.query_groups.len(), 2);
        }
    }

    #[test]
    fn c1_baseline_caps_each_overlap_clipped_piece() {
        let parent = item("parent", "same.rs", 1, 10.0, "parent", 2, "bb");
        let split = item("split", "same.rs", 2, 9.0, "split", 0, "aabbcc");
        let selected = super::select(
            vec![parent.clone(), split.clone()],
            "alpha",
            2,
            6,
            true,
            true,
            C1,
        );
        assert_eq!(ids(&selected), ["parent", "split"]);
        assert_eq!(selected[1].content, "aa");
        assert_eq!(selected[1].content.len(), 2);

        let legacy = super::select(
            vec![parent, split],
            "alpha",
            2,
            6,
            true,
            true,
            RecoveryOptions {
                entity_continuation: false,
                path_facet_reserve: false,
                facet_source_completion: false,
                targeted_evidence: false,
                answerability_reserve: false,
            },
        );
        assert_eq!(ids(&legacy), ["parent", "split", "split"]);
        assert_eq!(legacy[1].content, "aa");
        assert_eq!(legacy[2].content, "cc");
    }

    #[test]
    fn recovery_utility_ties_prefer_lower_rank_then_input_order() {
        let higher = item("higher", "src/Higher.cs", 2, 10.0, "higher", 0, "alpha");
        let lower = item("lower", "src/Lower.cs", 1, 10.0, "lower", 0, "alpha");
        let first = item("first", "src/First.cs", 1, 10.0, "first", 0, "alpha");
        let second = item("second", "src/Second.cs", 1, 10.0, "second", 0, "alpha");
        for options in [A1, C1] {
            for rank_only in [false, true] {
                let selected = super::select(
                    vec![higher.clone(), lower.clone()],
                    "alpha",
                    1,
                    1024,
                    rank_only,
                    true,
                    options,
                );
                assert_eq!(ids(&selected), ["lower"], "options={options:?}");

                let selected = super::select(
                    vec![first.clone(), second.clone()],
                    "alpha",
                    1,
                    1024,
                    rank_only,
                    true,
                    options,
                );
                assert_eq!(ids(&selected), ["first"], "options={options:?}");
            }
        }

        for rank_only in [false, true] {
            let selected = super::select(
                vec![higher.clone(), lower.clone()],
                "alpha",
                1,
                1024,
                rank_only,
                true,
                RecoveryOptions {
                    entity_continuation: false,
                    path_facet_reserve: false,
                    facet_source_completion: false,
                    targeted_evidence: false,
                    answerability_reserve: false,
                },
            );
            assert_eq!(
                ids(&selected),
                if rank_only { ["lower"] } else { ["higher"] }
            );
            let selected = super::select(
                vec![first.clone(), second.clone()],
                "alpha",
                1,
                1024,
                rank_only,
                true,
                RecoveryOptions {
                    entity_continuation: false,
                    path_facet_reserve: false,
                    facet_source_completion: false,
                    targeted_evidence: false,
                    answerability_reserve: false,
                },
            );
            assert_eq!(ids(&selected), ["second"]);
        }
    }

    #[test]
    fn c1_chooses_best_tier_only_after_all_eligibility_checks() {
        let baseline = item("baseline", "src/Main.cs", 1, 10.0, "base", 0, "main");
        let lower_tier = item(
            "lower-tier",
            "src/PayrollAudit/File.cs",
            3,
            0.0,
            "lower",
            0,
            "payroll audit",
        );
        for ineligible_reason in ["coverage", "cap", "interval", "fragment-id"] {
            let mut higher_tier = item(
                "higher-tier",
                "src/Audit/Payroll/EmployeePayrollService.cs",
                2,
                0.0,
                "higher",
                0,
                "unrelated",
            );
            match ineligible_reason {
                "cap" => {
                    higher_tier = item(
                        "higher-tier",
                        "src/Audit/Payroll/EmployeePayrollService.cs",
                        2,
                        0.0,
                        "higher",
                        0,
                        &format!("payroll {}", "x".repeat(RESERVE_CAP)),
                    );
                }
                "interval" => higher_tier.content_range = ContentRange::File,
                "fragment-id" => higher_tier.fragment_id = None,
                "coverage" => {}
                _ => unreachable!(),
            }
            let selected = super::select(
                vec![baseline.clone(), higher_tier, lower_tier.clone()],
                "employee payroll service payroll audit",
                1,
                4096,
                true,
                true,
                C1,
            );
            assert_eq!(
                ids(&selected),
                ["lower-tier"],
                "ineligible_reason={ineligible_reason}"
            );
            assert_eq!(
                selected[0].coverage_group.as_deref(),
                Some("path-facet:tier1:component")
            );
        }

        let higher_tier = item(
            "higher-tier",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            2,
            0.0,
            "higher",
            0,
            "payroll service",
        );
        let selected = super::select(
            vec![baseline, higher_tier, lower_tier],
            "employee payroll service payroll audit",
            1,
            4096,
            true,
            true,
            C1,
        );
        assert_eq!(ids(&selected), ["higher-tier"]);
        assert_eq!(
            selected[0].coverage_group.as_deref(),
            Some("path-facet:tier2:stem")
        );
    }

    #[test]
    fn normalization_matches_frozen_policy() {
        assert_eq!(
            normalize("C&B EmployeeParties XMLParser class"),
            "cb employee party xmlparser class"
        );
        assert_eq!(normalize("ties bus status"), "tie bus statu");
        assert_eq!(normalize("İK"), "i k");
        assert_eq!(mentioned_filenames("foo.cs.sql"), vec!["foo.cs.sql"]);
        assert_eq!(
            content_terms("the employee a x records"),
            HashSet::from(["record".to_owned()])
        );
        assert_eq!(
            content_terms("the employee xx records"),
            HashSet::from(["xx".to_owned(), "record".to_owned()])
        );
    }

    #[test]
    fn path_tiers_require_full_phrases_and_filename_mode_never_falls_back() {
        assert_eq!(
            path_tier(
                Path::new("src/Services/Audit/EmployeePayrollService.cs"),
                "employee payroll service"
            ),
            (2, Some("stem"))
        );
        assert_eq!(
            path_tier(Path::new("src/PayrollAudit/File.cs"), "payroll audit"),
            (1, Some("component"))
        );
        assert_eq!(
            path_tier(Path::new("src/Services/Core/File.cs"), "services core"),
            (0, None)
        );
        assert_eq!(
            path_tier(
                Path::new("src/Employee/Organization/File.cs"),
                "employee organization"
            ),
            (0, None)
        );
        assert_eq!(
            path_tier(
                Path::new("src/Services/Core/EmployeePayrollService.cs"),
                "employee payroll service"
            ),
            (2, Some("stem"))
        );
        assert_eq!(
            path_tier(
                Path::new("src/Payroll/Audit/Other.cs"),
                "Missing.cs payroll audit"
            ),
            (0, None)
        );
        assert_eq!(
            path_tier(Path::new("src/Other.cs"), "Other.cs"),
            (3, Some("filename"))
        );
    }

    #[test]
    fn a1_attaches_lowest_rank_adjacent_same_entity_companion_immediately() {
        let parent = item("parent", "same.rs", 1, 10.0, "entity", 0, "alpha");
        let later = item("later", "later.rs", 3, 8.0, "other", 0, "later");
        let companion = item("companion", "same.rs", 2, 0.0, "entity", 5, "beta");
        let selected = super::select(
            vec![parent, later, companion],
            "alpha",
            64,
            1024,
            true,
            true,
            A1,
        );
        assert_eq!(ids(&selected), ["parent", "companion", "later"]);
        assert_eq!(
            selected[1].selection_reason,
            Some(ContextSelectionReason::GlobalFill)
        );
        assert_eq!(
            selected[1].coverage_group.as_deref(),
            Some("entity-continuation")
        );
    }

    #[test]
    fn a1_companion_ties_use_original_order_and_accept_exactly_1024_incremental_bytes() {
        let parent = item("parent", "same.rs", 1, 10.0, "entity", 0, "a");
        let first = item("first", "same.rs", 2, 0.0, "entity", 1, "b");
        let second = item("second", "same.rs", 2, 0.0, "entity", 2, "c");
        let selected = select(vec![parent, first, second], "alpha", 1024, A1);
        assert_eq!(ids(&selected), ["parent", "first", "second"]);
        assert_eq!(
            selected[1].selection_reason,
            Some(ContextSelectionReason::GlobalFill)
        );
        assert_eq!(
            selected[2].selection_reason,
            Some(ContextSelectionReason::GlobalFill)
        );

        let parent = item("parent", "same.rs", 1, 10.0, "entity", 0, "a");
        let companion = item(
            "companion",
            "same.rs",
            2,
            0.0,
            "entity",
            0,
            &format!("a{}", "b".repeat(1024)),
        );
        let selected = select(vec![parent, companion], "alpha", 2048, A1);
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[1].content.len(), 1024);
        assert_eq!(
            selected[1].selection_reason,
            Some(ContextSelectionReason::GlobalFill)
        );
    }

    #[test]
    fn a1_rejects_identity_and_interval_mismatches() {
        let parent = item("parent", "same.rs", 1, 10.0, "entity", 0, "alpha");
        let wrong_entity = item("entity", "same.rs", 2, 9.0, "other", 5, "bravo");
        let wrong_path = item("path", "other.rs", 3, 9.0, "entity", 5, "bravo");
        let mut wrong_sha = item("sha", "same.rs", 4, 9.0, "entity", 5, "bravo");
        wrong_sha.file_sha256 = Some("sha-b".to_owned());
        let non_adjacent = item("gap", "same.rs", 5, 9.0, "entity", 6, "bravo");
        let selected = select(
            vec![parent, wrong_entity, wrong_path, wrong_sha, non_adjacent],
            "alpha",
            1024,
            A1,
        );
        assert_eq!(ids(&selected), ["parent", "entity", "path", "sha", "gap"]);
    }

    #[test]
    fn a1_clips_overlap_and_enforces_incremental_companion_cap() {
        let parent = item("parent", "same.rs", 1, 10.0, "entity", 0, "abcdefghij");
        let companion = item(
            "companion",
            "same.rs",
            2,
            0.0,
            "entity",
            4,
            "efghijklmnopqrst",
        );
        let selected = select(vec![parent, companion], "alpha", 1024, A1);
        assert_eq!(ids(&selected), ["parent", "companion"]);
        assert_eq!(selected[1].content, "klmnopqrst");
        assert_eq!(selected[1].content.len(), 10);

        let parent = item("parent", "same.rs", 1, 10.0, "entity", 0, "a");
        let too_large = item("large", "same.rs", 2, 0.0, "entity", 1, &"b".repeat(1025));
        let selected = select(vec![parent, too_large], "alpha", 4096, A1);
        assert_eq!(ids(&selected), ["parent", "large"]);
        assert_eq!(
            selected[1].selection_reason,
            Some(ContextSelectionReason::GlobalFill)
        );
    }

    #[test]
    fn a1_does_not_recursively_attach_to_a_companion() {
        let parent = item("parent", "same.rs", 1, 10.0, "entity", 0, "a");
        let companion = item("companion", "same.rs", 2, 0.0, "entity", 1, "b");
        let chained = item("chained", "same.rs", 3, 0.0, "entity", 2, "c");
        let utility_winner = item("winner", "other.rs", 4, 8.0, "other", 0, "d");
        let selected = super::select(
            vec![parent, companion, chained, utility_winner],
            "alpha",
            64,
            1024,
            false,
            true,
            RecoveryOptions {
                entity_continuation: true,
                path_facet_reserve: false,
                facet_source_completion: false,
                targeted_evidence: false,
                answerability_reserve: false,
            },
        );
        assert_eq!(ids(&selected), ["parent", "companion", "winner", "chained"]);
    }

    #[test]
    fn a1_skips_a_selected_companion_that_cannot_fit() {
        let parent = item("parent", "parent.rs", 1, 10.0, "entity", 0, &"p".repeat(24));
        let companion = item("companion", "parent.rs", 2, 0.0, "entity", 24, "ccc");
        let selected = select(vec![parent, companion], "alpha", 24, A1);
        assert_eq!(ids(&selected), ["parent"]);
    }

    #[test]
    fn a1_accounts_for_utf8_bytes_when_clipping() {
        let parent = item("parent", "same.rs", 1, 10.0, "entity", 0, "😀");
        let companion = item("companion", "same.rs", 2, 0.0, "entity", 0, "😀beta");
        let selected = select(vec![parent, companion], "alpha", 32, A1);
        assert_eq!(selected[1].content, "beta");
        assert_eq!(
            selected[1].content_range,
            ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 4,
                end_byte_offset: 8,
                start_byte_column: 4,
                end_byte_column: 8,
            }
        );
    }

    #[test]
    fn c1_reserve_is_first_and_consumes_real_budget() {
        let first = item("first", "src/First.cs", 1, 10.0, "first", 0, "first");
        let late = item("late", "src/Late.cs", 2, 9.0, "late", 0, "late");
        let reserve = item(
            "reserve",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            3,
            0.0,
            "reserve",
            0,
            "payroll evidence!",
        );
        let selected = select(
            vec![first, late, reserve],
            "employee payroll service",
            24,
            C1,
        );
        assert_eq!(ids(&selected), ["reserve", "first"]);
        assert_eq!(
            selected[0].selection_reason,
            Some(ContextSelectionReason::GlobalFill)
        );
        assert_eq!(
            selected[0].coverage_group.as_deref(),
            Some("path-facet:tier2:stem")
        );
    }

    #[test]
    fn c1_excludes_files_present_in_would_be_c0() {
        let selected_file = item(
            "selected",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            1,
            10.0,
            "selected",
            0,
            "payroll",
        );
        let same_file = item(
            "same-file",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            2,
            9.0,
            "same",
            7,
            "evidence",
        );
        let other_file = item("other", "src/Other.cs", 3, 8.0, "other", 0, "other");
        let selected = select(
            vec![selected_file, same_file, other_file],
            "employee payroll service",
            1024,
            C1,
        );
        assert!(!selected.iter().any(|item| {
            item.coverage_group
                .as_deref()
                .is_some_and(|group| group.starts_with("path-facet:"))
        }));
        assert!(
            selected
                .iter()
                .all(|item| { item.selection_reason == Some(ContextSelectionReason::GlobalFill) })
        );
    }

    #[test]
    fn c1_requires_coverage_and_enforces_cost_cap() {
        let baseline = item("baseline", "src/Main.cs", 1, 10.0, "base", 0, "main");
        let no_coverage = item(
            "no-coverage",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            2,
            0.0,
            "a",
            0,
            "unrelated",
        );
        let too_large = item(
            "too-large",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            3,
            0.0,
            "b",
            0,
            &format!("payroll {}", "p".repeat(2041)),
        );
        let eligible = item(
            "eligible",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            4,
            0.0,
            "c",
            0,
            &format!("payroll {}", "p".repeat(2040)),
        );
        let selected = super::select(
            vec![baseline, no_coverage, too_large, eligible],
            "employee payroll service",
            1,
            4096,
            true,
            true,
            RecoveryOptions {
                entity_continuation: false,
                path_facet_reserve: true,
                facet_source_completion: false,
                targeted_evidence: false,
                answerability_reserve: false,
            },
        );
        assert_eq!(ids(&selected), ["eligible"]);
        assert_eq!(selected[0].fragment_id.as_deref(), Some("eligible"));
    }

    #[test]
    fn c1_tie_break_uses_coverage_then_rank_then_fragment_id() {
        let distractor = item("distractor", "src/Main.cs", 1, 10.0, "main", 0, "main");
        let lower_rank = item(
            "z",
            "src/PayrollAudit/File.cs",
            2,
            10.0,
            "a",
            0,
            "payroll audit",
        );
        let higher_rank = item(
            "a",
            "src/PayrollAudit/File.cs",
            3,
            10.0,
            "b",
            0,
            "payroll audit",
        );
        let selected = super::select(
            vec![distractor, higher_rank, lower_rank],
            "payroll audit",
            1,
            1024,
            true,
            true,
            C1,
        );
        assert_eq!(selected[0].fragment_id.as_deref(), Some("z"));

        let distractor = item("distractor", "src/Main.cs", 1, 10.0, "main", 0, "main");
        let first = item(
            "z",
            "src/PayrollAudit/File.cs",
            2,
            10.0,
            "a",
            0,
            "payroll audit",
        );
        let second = item(
            "a",
            "src/PayrollAudit/File.cs",
            2,
            10.0,
            "b",
            0,
            "payroll audit",
        );
        let selected = super::select(
            vec![distractor, first, second],
            "payroll audit",
            1,
            1024,
            true,
            true,
            C1,
        );
        assert_eq!(selected[0].fragment_id.as_deref(), Some("a"));
    }

    #[test]
    fn c1_filename_no_match_has_no_fallback_and_highest_tier_wins() {
        let filename = item(
            "filename",
            "src/Special.cs",
            3,
            0.0,
            "a",
            0,
            "payroll audit",
        );
        let stem = item(
            "stem",
            "src/EmployeePayrollService.cs",
            2,
            0.0,
            "b",
            0,
            "payroll audit",
        );
        let selected = super::select(
            vec![stem, filename],
            "employee payroll service Special.cs",
            1,
            1024,
            true,
            true,
            C1,
        );
        assert_eq!(selected[0].fragment_id.as_deref(), Some("filename"));
        assert_eq!(
            selected[0].coverage_group.as_deref(),
            Some("path-facet:tier3:filename")
        );

        let filename = item(
            "filename",
            "src/Special.cs",
            3,
            0.0,
            "a",
            0,
            "payroll audit",
        );
        let stem = item(
            "stem",
            "src/EmployeePayrollService.cs",
            2,
            0.0,
            "b",
            0,
            "payroll audit",
        );
        let selected = super::select(
            vec![stem, filename],
            "employee payroll service Missing.cs",
            1,
            1024,
            true,
            true,
            C1,
        );
        assert!(!selected.iter().any(|item| {
            item.coverage_group
                .as_deref()
                .is_some_and(|group| group.starts_with("path-facet:"))
        }));
    }

    #[test]
    fn c1_normalizes_utf8_content_and_deduplicates_fragment_ids() {
        let first = item(
            "duplicate",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            1,
            10.0,
            "a",
            0,
            "payroll 😀",
        );
        let duplicate = item(
            "duplicate",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            2,
            9.0,
            "b",
            10,
            "audit",
        );
        let selected = select(vec![first, duplicate], "employee payroll service", 1024, C1);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].fragment_id.as_deref(), Some("duplicate"));
    }

    #[test]
    fn c1_reserve_normalizes_utf8_content_without_altering_it() {
        let baseline = item("baseline", "src/Main.cs", 1, 10.0, "base", 0, "main");
        let reserve = item(
            "reserve",
            "src/PayrollAudit/File.cs",
            2,
            0.0,
            "reserve",
            0,
            "payroll 😀 audit",
        );
        let selected = super::select(
            vec![baseline, reserve],
            "payroll audit",
            1,
            1024,
            true,
            true,
            C1,
        );
        assert_eq!(ids(&selected), ["reserve"]);
        assert_eq!(selected[0].content, "payroll 😀 audit");
        assert_eq!(
            selected[0].selection_reason,
            Some(ContextSelectionReason::GlobalFill)
        );
    }

    #[test]
    fn role_labels_are_stable() {
        assert_eq!(Role::GlobalFill.label(), "global_fill");
        assert_eq!(Role::EntityContinuation.label(), "entity-continuation");
        assert_eq!(
            Role::PathFacetReserve {
                tier: 2,
                kind: "definition"
            }
            .label(),
            "path-facet:tier2:definition"
        );
        assert_eq!(Role::FacetSource.label(), "facet-source");
        assert_eq!(
            Role::Targeted {
                tier: 3,
                kind: "declaration"
            }
            .label(),
            "targeted:tier3:declaration"
        );
        assert_eq!(
            Role::Answerability {
                tier: 1,
                kind: "body"
            }
            .label(),
            "answerability:tier1:body"
        );
    }

    #[test]
    fn flags_off_preserve_baseline_order_clipping_and_metadata() {
        let first = item("first", "same.rs", 1, 10.0, "a", 0, "alpha");
        let overlap = item("overlap", "same.rs", 2, 9.0, "b", 2, "pha beta");
        let last = item("last", "last.rs", 3, 8.0, "c", 0, "last");
        let selected = select(
            vec![first, overlap, last],
            "alpha",
            1024,
            RecoveryOptions {
                entity_continuation: false,
                path_facet_reserve: false,
                facet_source_completion: false,
                targeted_evidence: false,
                answerability_reserve: false,
            },
        );
        assert_eq!(ids(&selected), ["first", "overlap", "last"]);
        assert_eq!(selected[1].content, " beta");
        assert!(
            selected
                .iter()
                .all(|item| item.selection_reason == Some(ContextSelectionReason::GlobalFill))
        );
        assert_eq!(
            selected.iter().map(|item| item.rank).collect::<Vec<_>>(),
            [1, 2, 3]
        );
    }

    #[test]
    fn flags_off_match_legacy_selector_across_budgets_and_rank_modes() {
        let items = vec![
            item("a", "same.rs", 3, 4.0, "a", 0, "alpha bravo"),
            item("b", "same.rs", 1, 2.0, "b", 6, "bravo charlie"),
            item("c", "other.rs", 2, 3.0, "c", 0, "charlie"),
            item("d", "same.rs", 2, 1.0, "d", 0, "alpha"),
            item("e", "other.rs", 4, 0.0, "e", 7, "delta"),
            item("a", "duplicate.rs", 5, 100.0, "duplicate", 0, "duplicate"),
        ];
        for rank_only in [false, true] {
            for item_budget in [0, 1, 2, 5, 64] {
                for byte_budget in [0, 1, 4, 8, 24, 1024] {
                    for query in ["", "alpha", "bravo charlie"] {
                        let expected = legacy_baseline_select(
                            items.clone(),
                            query,
                            item_budget,
                            byte_budget,
                            rank_only,
                        );
                        let actual = super::select(
                            items.clone(),
                            query,
                            item_budget,
                            byte_budget,
                            rank_only,
                            true,
                            RecoveryOptions {
                                entity_continuation: false,
                                path_facet_reserve: false,
                                facet_source_completion: false,
                                targeted_evidence: false,
                                answerability_reserve: false,
                            },
                        );
                        assert_eq!(
                            actual, expected,
                            "rank_only={rank_only} items={item_budget} bytes={byte_budget} query={query:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn both_flags_keep_reserve_out_of_a1_parent_and_companion_roles() {
        let baseline = item("baseline", "src/Main.cs", 1, 10.0, "base", 0, "main");
        let companion = item("companion", "src/Main.cs", 2, 0.0, "base", 4, "more");
        let filler = item(
            "filler",
            "src/Filler.cs",
            3,
            0.0,
            "filler",
            0,
            &"f".repeat(20),
        );
        let reserve = item(
            "reserve",
            "src/Audit/Payroll/EmployeePayrollService.cs",
            4,
            0.0,
            "reserve",
            0,
            "payroll",
        );
        let reserve_companion = item(
            "reserve-companion",
            "src/ReserveOther.cs",
            5,
            0.0,
            "reserve",
            0,
            "xyz",
        );
        let selected = select(
            vec![baseline, companion, filler, reserve, reserve_companion],
            "employee payroll service",
            32,
            RecoveryOptions {
                entity_continuation: true,
                path_facet_reserve: true,
                facet_source_completion: false,
                targeted_evidence: false,
                answerability_reserve: false,
            },
        );
        assert_eq!(
            ids(&selected),
            ["reserve", "baseline", "companion", "reserve-companion"]
        );
        assert_eq!(
            selected[0].selection_reason,
            Some(ContextSelectionReason::GlobalFill)
        );
        assert_eq!(
            selected[2].coverage_group.as_deref(),
            Some("entity-continuation")
        );
        assert_eq!(
            selected[3].selection_reason,
            Some(ContextSelectionReason::GlobalFill)
        );
    }

    fn candidate_row<'a>(rows: &'a [serde_json::Value], index: usize) -> &'a serde_json::Value {
        rows.iter()
            .find(|row| row["row"] == "candidate" && row["candidate"] == index)
            .expect("candidate trace row")
    }

    #[test]
    fn trace_records_item_and_byte_cap_rejections() {
        for (budget_items, budget_bytes, reason) in
            [(0usize, 1024usize, "item_cap"), (64, 2, "byte_cap")]
        {
            let mut trace = StageTrace::test_trace(20);
            let candidate = item("f1", "a.rs", 1, 1.0, "entity", 0, "abcdef");
            trace.candidate(0, &candidate);
            let mut selected = Vec::new();
            let mut used = 0usize;
            let accepted = super::accept_with_caps(
                candidate,
                0,
                Role::GlobalFill,
                &mut selected,
                &mut used,
                budget_items,
                budget_bytes,
                AcceptPass::Baseline,
                &mut trace,
            );
            assert_eq!(accepted, 0);
            let (rows, overflow) = trace.render_rows();
            assert!(!overflow);
            let row = candidate_row(&rows, 0);
            assert_eq!(row["fate"], "rejected");
            assert_eq!(row["reason"], reason);
            assert_eq!(row["events"][0]["dropped"][0]["reason"], reason);
        }
    }

    #[test]
    fn trace_records_fully_covered_and_fail_closed_classes() {
        let covering = item("f1", "a.rs", 1, 1.0, "entity", 0, "abcdef");
        let duplicate = item("f2", "a.rs", 2, 1.0, "entity", 0, "abcdef");
        let mut trace = StageTrace::test_trace(20);
        trace.candidate(0, &duplicate);
        let mut selected = vec![Planned {
            item: covering,
            role: Role::GlobalFill,
            candidate: 0,
        }];
        let mut used = duplicate.content.len();
        let accepted = super::accept_with_caps(
            duplicate,
            0,
            Role::GlobalFill,
            &mut selected,
            &mut used,
            64,
            1024,
            AcceptPass::Baseline,
            &mut trace,
        );
        assert_eq!(accepted, 0);
        let (rows, _) = trace.render_rows();
        assert_eq!(candidate_row(&rows, 0)["events"][0]["clip"], "blocked");

        let mut broken = item("f3", "b.rs", 3, 1.0, "entity", 0, "abcdef");
        if let ContentRange::Text {
            end_byte_offset, ..
        } = &mut broken.content_range
        {
            *end_byte_offset += 1;
        }
        let mut trace = StageTrace::test_trace(20);
        trace.candidate(0, &broken);
        let mut selected = Vec::new();
        let mut used = 0usize;
        let accepted = super::accept_with_caps(
            broken,
            0,
            Role::GlobalFill,
            &mut selected,
            &mut used,
            64,
            1024,
            AcceptPass::Baseline,
            &mut trace,
        );
        assert_eq!(accepted, 1);
        let (rows, _) = trace.render_rows();
        assert_eq!(
            candidate_row(&rows, 0)["events"][0]["clip"],
            "length_mismatch"
        );
    }

    #[test]
    fn select_traced_merges_duplicate_candidate_identity() {
        let duplicate = item("same", "a.rs", 1, 1.0, "entity", 0, "alpha");
        let mut trace = StageTrace::test_trace(20);
        let selected = super::select_traced(
            vec![duplicate.clone(), duplicate],
            "alpha",
            4,
            1024,
            true,
            true,
            RecoveryOptions {
                entity_continuation: false,
                path_facet_reserve: false,
                facet_source_completion: false,
                targeted_evidence: false,
                answerability_reserve: false,
            },
            &mut trace,
        );
        assert_eq!(ids(&selected), ["same"]);
        let (rows, _) = trace.render_rows();
        let candidates = rows
            .iter()
            .filter(|row| row["row"] == "candidate")
            .collect::<Vec<_>>();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0]["merged_duplicates"], 1);
    }

    #[test]
    fn traced_entity_companion_uses_its_original_candidate_index() {
        let mut trace = StageTrace::test_trace(20);
        let selected = super::select_traced(
            vec![
                item("parent", "same.rs", 1, 10.0, "entity", 0, "alpha"),
                item("later", "later.rs", 3, 8.0, "other", 0, "later"),
                item("companion", "same.rs", 2, 0.0, "entity", 5, "beta"),
            ],
            "alpha",
            64,
            1024,
            true,
            true,
            A1,
            &mut trace,
        );
        assert_eq!(ids(&selected), ["parent", "companion", "later"]);
        let (rows, _) = trace.render_rows();
        assert_eq!(candidate_row(&rows, 2)["fragment_id"], "companion");
        let kept = candidate_row(&rows, 2)["events"]
            .as_array()
            .expect("events array")
            .iter()
            .flat_map(|e| e["kept"].as_array().expect("kept array"))
            .collect::<Vec<_>>();
        assert!(
            kept.iter()
                .any(|piece| { piece["role"].as_str() == selected[1].coverage_group.as_deref() })
        );
    }

    #[test]
    fn traced_facet_source_uses_its_original_candidate_index() {
        let mut trace = StageTrace::test_trace(20);
        let selected = super::select_traced(
            vec![
                item(
                    "c1",
                    "src/PayrollAudit/File.cs",
                    50,
                    1.0,
                    "c1",
                    0,
                    "payroll",
                ),
                with_facet_routes(
                    item("facet", "src/History.sql", 100, 0.1, "facet", 0, "holiday"),
                    &["facet-01", "facet-02"],
                ),
            ],
            "payroll audit",
            3,
            24576,
            true,
            true,
            FACET_C1,
            &mut trace,
        );
        assert_eq!(ids(&selected)[0], "facet");
        let (rows, _) = trace.render_rows();
        assert_eq!(candidate_row(&rows, 1)["fragment_id"], "facet");
        assert!(
            candidate_row(&rows, 1)["events"]
                .as_array()
                .expect("events array")
                .iter()
                .flat_map(|event| event["kept"].as_array().expect("kept array"))
                .any(|piece| { piece["role"].as_str() == selected[0].coverage_group.as_deref() })
        );
    }

    #[test]
    fn trace_candidate_storage_is_capped_to_canonical_prefix() {
        let mut trace = StageTrace::test_trace(4);
        for index in 0..10 {
            let candidate = item(
                &format!("f{index}"),
                "a.rs",
                index,
                1.0,
                &format!("e{index}"),
                0,
                "x",
            );
            trace.candidate(index, &candidate);
        }
        let (rows, overflow) = trace.render_rows();
        assert!(overflow);
        assert!(rows.len() <= 4);
        assert_eq!(rows[0]["candidate"], 0);
        assert_eq!(rows[1]["candidate"], 1);
        assert_eq!(rows[2]["candidate"], 2);
        assert_eq!(rows.last().expect("summary row")["row"], "summary");
        assert!(
            rows.last().expect("summary row")["overflow"]
                .as_bool()
                .expect("overflow bool")
        );
        assert_eq!(rows.last().expect("summary row")["candidates"], 3);
    }

    #[test]
    fn trace_records_never_visited_candidates() {
        let first = item("f1", "a.rs", 1, 1.0, "e1", 0, "alpha");
        let second = item("f2", "b.rs", 2, 0.5, "e2", 0, "beta");
        let mut trace = StageTrace::test_trace(20);
        let selected = super::select_traced(
            vec![first, second],
            "alpha",
            1,
            1024,
            true,
            true,
            RecoveryOptions {
                entity_continuation: false,
                path_facet_reserve: false,
                facet_source_completion: false,
                targeted_evidence: false,
                answerability_reserve: false,
            },
            &mut trace,
        );
        assert_eq!(ids(&selected), ["f1"]);
        let (rows, overflow) = trace.render_rows();
        assert!(!overflow);
        assert_eq!(rows[0]["fate"], "accepted");
        assert_eq!(rows[1]["fate"], "never_visited");
        assert_eq!(rows[1]["reason"], "pool_not_reached");
    }
}
