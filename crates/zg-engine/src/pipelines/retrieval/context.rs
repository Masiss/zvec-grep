//! Deterministic witness, contribution, and context selection.

use std::collections::HashSet;

use crate::api::retrieval::{
    NeedRole, RetrievalGap, RetrievalGapReason, RetrievalGroup, RetrievalLimits, RetrievalLink,
    RetrievalLinkDisposition, RetrievalLinkKind, RetrievalPassage, RetrievalReference,
    RetrievalRequest, RetrievalResult, RetrievalStatus, RetrievalStopReason,
};

use super::{Candidate, acquisition::NeedEntry};

const MAX_RESULT_LINKS: usize = 64;

// Selection, omission accounting, and status are intentionally finalized together.
#[allow(clippy::too_many_lines)]
pub(super) fn build_result(
    request: &RetrievalRequest,
    root: &std::path::Path,
    entries: &[NeedEntry],
    state: super::RequestState,
) -> RetrievalResult {
    let super::RequestState {
        candidates,
        observations,
        mut gaps,
        mut usage,
        stop,
        verifications,
        ..
    } = state;
    let candidates = merge_contained_candidates(candidates);
    let caller_held = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            candidate_is_caller_held(request, root, candidate).then_some(index)
        })
        .collect::<HashSet<_>>();
    let selected = select_candidates_with_held(&candidates, entries, request.limits, &caller_held);
    let mut passages = Vec::new();
    let mut selected_ids: Vec<(usize, String)> = Vec::new();
    let mut used_bytes = 0usize;

    for candidate_index in selected {
        let candidate = &candidates[candidate_index];
        let held = caller_held.contains(&candidate_index);
        let bytes = if held {
            0
        } else {
            candidate.evidence.content.len()
        };
        if passages.len() >= request.limits.passages
            || bytes > request.limits.retained_bytes.saturating_sub(used_bytes)
        {
            continue;
        }
        if let Some(id) = selected_ids.iter().find_map(|(existing_index, id)| {
            same_evidence(candidate, &candidates[*existing_index]).then(|| id.clone())
        }) {
            selected_ids.push((candidate_index, id));
            continue;
        }
        let id = format!("P{}", passages.len() + 1);
        if !held {
            used_bytes = used_bytes.saturating_add(bytes);
        }
        let Some((start_byte, end_byte)) = offsets(&candidate.evidence.range) else {
            gaps.push(RetrievalGap {
                subject: None,
                reason: RetrievalGapReason::UnsupportedCoordinates,
                detail: "checked source extent is not byte-addressable".into(),
            });
            continue;
        };
        selected_ids.push((candidate_index, id.clone()));
        let mut evidence = candidate.evidence.clone();
        if held {
            evidence.content.clear();
        }
        passages.push(RetrievalPassage {
            id,
            role: primary_role(candidate),
            form: candidate.form,
            held,
            evidence,
            reference: RetrievalReference {
                version: 1,
                workspace: root.to_path_buf(),
                scope: request.scope.clone(),
                relative_path: candidate.evidence.relative_path.clone(),
                source_sha256: candidate.evidence.source_sha256.clone(),
                start_byte,
                end_byte,
            },
        });
    }

    let mut groups = Vec::new();
    for subject in 0..entries
        .iter()
        .map(|entry| entry.subject)
        .max()
        .map_or(0, |maximum| maximum + 1)
    {
        let mut group = RetrievalGroup {
            id: format!("G{}", subject + 1),
            focal: Vec::new(),
            supporting: Vec::new(),
            required: Vec::new(),
            alternatives: Vec::new(),
        };
        for (candidate_index, id) in &selected_ids {
            let candidate = &candidates[*candidate_index];
            if candidate.subject != subject {
                continue;
            }
            if candidate.roles.contains(&NeedRole::Focal) {
                group.focal.push(id.clone());
            }
            if candidate.roles.iter().any(|role| *role != NeedRole::Focal) {
                group.supporting.push(id.clone());
            }
            if entries.iter().any(|entry| {
                entry.subject == subject
                    && entry.role != NeedRole::Focal
                    && candidate.roles.contains(&entry.role)
            }) {
                group.required.push(id.clone());
            }
            if candidate.roles.contains(&NeedRole::Alternative) {
                group.alternatives.push(id.clone());
            }
        }
        if !group.focal.is_empty() || !group.supporting.is_empty() {
            groups.push(group);
        }
    }

    for entry in entries {
        if entry.role == NeedRole::Focal {
            continue;
        }
        let witnessed = selected_ids.iter().any(|(candidate_index, _)| {
            candidates[*candidate_index].subject == entry.subject
                && candidates[*candidate_index].roles.contains(&entry.role)
        });
        if !witnessed {
            gaps.push(RetrievalGap {
                subject: request.action.need_text().map(str::to_owned),
                reason: RetrievalGapReason::OmittedSupport,
                detail: format!(
                    "no checked passage was selected for the requested {:?} contribution",
                    entry.role
                ),
            });
        }
    }

    let (links, links_truncated) = build_links(root, &request.scope, &candidates, &selected_ids);
    if links_truncated {
        gaps.push(RetrievalGap {
            subject: request.action.need_text().map(str::to_owned),
            reason: RetrievalGapReason::OmittedSupport,
            detail: "relationship records exceeded the bounded link allowance".into(),
        });
    }

    let alternative_subjects = entries
        .iter()
        .filter(|entry| entry.role == NeedRole::Alternative)
        .map(|entry| entry.subject)
        .collect::<HashSet<_>>();
    if !alternative_subjects.is_empty() {
        let alternative_candidates = selected_ids
            .iter()
            .filter(|(candidate_index, _)| {
                candidates[*candidate_index]
                    .roles
                    .contains(&NeedRole::Alternative)
            })
            .collect::<Vec<_>>();
        let each_subject_has_a_side = alternative_subjects.iter().all(|subject| {
            alternative_candidates
                .iter()
                .any(|(candidate_index, _)| candidates[*candidate_index].subject == *subject)
        });
        if alternative_candidates.len() < 2 || !each_subject_has_a_side {
            gaps.push(RetrievalGap {
                subject: request.action.need_text().map(str::to_owned),
                reason: RetrievalGapReason::OmittedSupport,
                detail: "comparison requires at least two checked alternatives, one for each requested subject".into(),
            });
        }
    }

    gaps = deduplicate_gaps(gaps);
    let empty_search = !observations.is_empty() && usage.queries > 0 && usage.candidates == 0;
    if passages.is_empty() && gaps.is_empty() && !empty_search {
        gaps.push(RetrievalGap {
            subject: request.action.need_text().map(str::to_owned),
            reason: RetrievalGapReason::MissingEvidence,
            detail: "no source-backed passage was acquired within scope".into(),
        });
    }
    usage.retained_bytes = passages
        .iter()
        .map(|passage| passage.evidence.content.len())
        .sum();
    let status = if passages.is_empty() {
        if gaps.is_empty() {
            RetrievalStatus::Empty
        } else {
            RetrievalStatus::Failed
        }
    } else if gaps.is_empty() {
        RetrievalStatus::Complete
    } else {
        RetrievalStatus::Partial
    };
    let mut result = RetrievalResult {
        workspace_root: root.to_path_buf(),
        scope: request.scope.clone(),
        refresh: crate::api::retrieval::RetrievalRefreshDisposition::from_policy(request.refresh),
        status,
        stop: stop.unwrap_or(RetrievalStopReason::NoUsefulAction),
        observations,
        groups,
        links,
        passages,
        verifications,
        gaps,
        usage,
    };
    enforce_output_budget(&mut result, request.limits.output_bytes);
    result
}

fn deduplicate_gaps(gaps: Vec<RetrievalGap>) -> Vec<RetrievalGap> {
    let mut seen = HashSet::with_capacity(gaps.len());
    gaps.into_iter()
        .filter(|gap| seen.insert((gap.subject.clone(), gap.reason as u8, gap.detail.clone())))
        .collect()
}

fn same_evidence(left: &Candidate, right: &Candidate) -> bool {
    left.evidence.relative_path == right.evidence.relative_path
        && left.evidence.source_sha256 == right.evidence.source_sha256
        && offsets(&left.evidence.range) == offsets(&right.evidence.range)
        && left.evidence.content == right.evidence.content
}

fn build_links(
    root: &std::path::Path,
    scope: &crate::api::retrieval::RetrievalScope,
    candidates: &[Candidate],
    selected_ids: &[(usize, String)],
) -> (Vec<RetrievalLink>, bool) {
    let mut links = Vec::new();
    let mut truncated = false;
    for (target_index, target_candidate) in candidates.iter().enumerate() {
        if target_candidate.origins.is_empty() {
            continue;
        }
        let Some(target) = reference_for(root, scope, &target_candidate.evidence) else {
            continue;
        };
        let target_id = selected_ids
            .iter()
            .find(|(candidate_index, _)| *candidate_index == target_index)
            .map(|(_, id)| id.clone());
        for origin in &target_candidate.origins {
            let Some(from) = selected_ids.iter().find_map(|(candidate_index, id)| {
                candidate_covers_origin(&candidates[*candidate_index], &origin.key)
                    .then(|| id.clone())
            }) else {
                continue;
            };
            if target_id.as_ref() == Some(&from) {
                continue;
            }
            if links.len() >= MAX_RESULT_LINKS {
                truncated = true;
                continue;
            }
            links.push(RetrievalLink {
                from,
                to: target_id.clone(),
                target: target.clone(),
                kind: link_kind(origin.role),
                authority: origin.authority,
                scope: scope.clone(),
                disposition: if target_id.is_some() {
                    RetrievalLinkDisposition::Included
                } else {
                    RetrievalLinkDisposition::Omitted
                },
            });
        }
    }
    (links, truncated)
}

fn candidate_covers_origin(candidate: &Candidate, origin: &super::CandidateKey) -> bool {
    if candidate.subject != origin.subject
        || candidate.evidence.relative_path != origin.relative_path
        || candidate.evidence.source_sha256 != origin.source_sha256
    {
        return false;
    }
    offsets(&candidate.evidence.range)
        .is_some_and(|(start, end)| start <= origin.start_byte && end >= origin.end_byte)
}

fn acquisition_dependency_met(
    candidate: &Candidate,
    selected: &[usize],
    candidates: &[Candidate],
) -> bool {
    candidate.origins.is_empty()
        || candidate.origins.iter().any(|origin| {
            selected
                .iter()
                .any(|index| candidate_covers_origin(&candidates[*index], &origin.key))
        })
}

fn reference_for(
    root: &std::path::Path,
    scope: &crate::api::retrieval::RetrievalScope,
    evidence: &crate::api::evidence::EvidenceItem,
) -> Option<RetrievalReference> {
    let (start_byte, end_byte) = offsets(&evidence.range)?;
    Some(RetrievalReference {
        version: 1,
        workspace: root.to_path_buf(),
        scope: scope.clone(),
        relative_path: evidence.relative_path.clone(),
        source_sha256: evidence.source_sha256.clone(),
        start_byte,
        end_byte,
    })
}

fn candidate_is_caller_held(
    request: &RetrievalRequest,
    root: &std::path::Path,
    candidate: &Candidate,
) -> bool {
    let Some((start_byte, end_byte)) = offsets(&candidate.evidence.range) else {
        return false;
    };
    request.caller_held.iter().any(|reference| {
        reference.version == 1
            && reference.workspace == root
            && reference.scope == request.scope
            && reference.relative_path == candidate.evidence.relative_path
            && reference.source_sha256 == candidate.evidence.source_sha256
            && reference.start_byte == start_byte
            && reference.end_byte == end_byte
    })
}

fn link_kind(role: NeedRole) -> RetrievalLinkKind {
    match role {
        NeedRole::Focal | NeedRole::RelatedSupport => RetrievalLinkKind::RelatedSupportCandidate,
        NeedRole::Definition => RetrievalLinkKind::DefinitionCandidate,
        NeedRole::Qualification => RetrievalLinkKind::QualificationContext,
        NeedRole::Effect => RetrievalLinkKind::PotentialEffect,
        NeedRole::Alternative => RetrievalLinkKind::AlternativeCandidate,
    }
}

pub(super) fn enforce_output_budget(result: &mut RetrievalResult, max_bytes: usize) {
    loop {
        result.usage.retained_bytes = result
            .passages
            .iter()
            .map(|passage| passage.evidence.content.len())
            .sum();
        let final_size = canonical_output_size(result);
        if final_size <= max_bytes {
            return;
        }

        if result.links.pop().is_some() {
            if !result.gaps.iter().any(|gap| {
                gap.reason == RetrievalGapReason::OmittedSupport
                    && gap.detail == "a relationship record did not fit the result envelope"
            }) {
                result.gaps.push(RetrievalGap {
                    subject: None,
                    reason: RetrievalGapReason::OmittedSupport,
                    detail: "a relationship record did not fit the result envelope".into(),
                });
            }
            continue;
        }

        if let Some(removed) = result.passages.pop() {
            let id = removed.id;
            let required = result
                .groups
                .iter()
                .any(|group| group.required.contains(&id) || group.focal.contains(&id));
            for group in &mut result.groups {
                group.focal.retain(|passage| passage != &id);
                group.supporting.retain(|passage| passage != &id);
                group.required.retain(|passage| passage != &id);
                group.alternatives.retain(|passage| passage != &id);
            }
            let mut removed_origin_link = false;
            result.links.retain_mut(|link| {
                if link.from == id {
                    removed_origin_link = true;
                    false
                } else {
                    if link.to.as_deref() == Some(&id) {
                        link.to = None;
                        link.disposition = RetrievalLinkDisposition::Omitted;
                    }
                    true
                }
            });
            if removed_origin_link
                && !result.gaps.iter().any(|gap| {
                    gap.reason == RetrievalGapReason::OmittedSupport
                        && gap.detail
                            == "a relationship lost its visible origin at the result boundary"
                })
            {
                result.gaps.push(RetrievalGap {
                    subject: None,
                    reason: RetrievalGapReason::OmittedSupport,
                    detail: "a relationship lost its visible origin at the result boundary".into(),
                });
            }
            if required
                && !result
                    .gaps
                    .iter()
                    .any(|gap| gap.reason == RetrievalGapReason::OmittedSupport)
            {
                result.gaps.push(RetrievalGap {
                    subject: None,
                    reason: RetrievalGapReason::OmittedSupport,
                    detail: "required evidence did not fit the result envelope".into(),
                });
            }
            result.groups.retain(|group| {
                !group.focal.is_empty()
                    || !group.supporting.is_empty()
                    || !group.alternatives.is_empty()
            });
            result.status = if result.passages.is_empty() {
                RetrievalStatus::Failed
            } else {
                RetrievalStatus::Partial
            };
            continue;
        }

        result.groups.clear();
        result.links.clear();
        result.observations.clear();
        result.verifications.clear();
        result.gaps = vec![RetrievalGap {
            subject: None,
            reason: RetrievalGapReason::ResourceLimit,
            detail: "mandatory retrieval status exceeded the result envelope".into(),
        }];
        result.status = RetrievalStatus::Failed;
        result.stop = RetrievalStopReason::EvidenceLimit;
        canonical_output_size(result);
        return;
    }
}

fn canonical_output_size(result: &mut RetrievalResult) -> usize {
    let mut measured = 0;
    loop {
        result.usage.output_bytes = measured;
        let next = crate::presentation::retrieval::render(result).len();
        if next == measured {
            return measured;
        }
        measured = next;
    }
}

fn select_candidates(
    candidates: &[Candidate],
    entries: &[NeedEntry],
    limits: RetrievalLimits,
) -> Vec<usize> {
    select_candidates_with_held(candidates, entries, limits, &HashSet::new())
}

fn select_candidates_with_held(
    candidates: &[Candidate],
    entries: &[NeedEntry],
    limits: RetrievalLimits,
    caller_held: &HashSet<usize>,
) -> Vec<usize> {
    let mut selected = Vec::new();
    let mut selected_roles = HashSet::new();
    let mut selected_passages = 0usize;
    let mut used_bytes = 0usize;

    // Preserve at least one directly requested focal witness for each subject before complements.
    let subject_count = entries
        .iter()
        .filter(|entry| entry.role == NeedRole::Focal)
        .map(|entry| entry.subject)
        .collect::<HashSet<_>>()
        .len();
    for subject in 0..subject_count {
        let candidate = candidates
            .iter()
            .enumerate()
            .find(|(_, candidate)| candidate.subject == subject && candidate.direct);
        if let Some((index, candidate)) = candidate {
            let shared = selected
                .iter()
                .any(|selected_index| same_evidence(candidate, &candidates[*selected_index]));
            let bytes = if caller_held.contains(&index) || shared {
                0
            } else {
                candidate.evidence.content.len()
            };
            if (shared || selected_passages < limits.passages)
                && bytes <= limits.retained_bytes.saturating_sub(used_bytes)
            {
                used_bytes += bytes;
                selected.push(index);
                if !shared {
                    selected_passages += 1;
                }
                selected_roles.extend(candidate.roles.iter().map(|role| (subject, *role)));
            }
        }
    }

    let mut remaining = (0..candidates.len())
        .filter(|index| !selected.contains(index))
        .collect::<Vec<_>>();
    while !remaining.is_empty() {
        let choice = remaining
            .iter()
            .enumerate()
            .filter_map(|(position, index)| {
                let candidate = &candidates[*index];
                if !acquisition_dependency_met(candidate, &selected, candidates) {
                    return None;
                }
                let shared = selected
                    .iter()
                    .any(|selected_index| same_evidence(candidate, &candidates[*selected_index]));
                if !shared && selected_passages >= limits.passages {
                    return None;
                }
                let bytes = if caller_held.contains(index) || shared {
                    0
                } else {
                    candidate.evidence.content.len()
                };
                if bytes > limits.retained_bytes.saturating_sub(used_bytes) {
                    return None;
                }
                let gain = marginal_gain(candidate, &selected_roles, entries);
                (gain > 0).then_some((position, *index, gain, bytes))
            })
            .max_by_key(|(_, index, gain, bytes)| {
                (
                    (*gain).saturating_mul(1024) / (*bytes).max(1),
                    *gain,
                    std::cmp::Reverse(*bytes),
                    std::cmp::Reverse(candidates[*index].order),
                )
            });
        let Some((position, index, _, bytes)) = choice else {
            break;
        };
        let candidate = &candidates[index];
        selected_roles.extend(
            candidate
                .roles
                .iter()
                .map(|role| (candidate.subject, *role)),
        );
        used_bytes = used_bytes.saturating_add(bytes);
        if !selected
            .iter()
            .any(|selected_index| same_evidence(candidate, &candidates[*selected_index]))
        {
            selected_passages += 1;
        }
        selected.push(index);
        remaining.remove(position);
    }
    selected
}

fn marginal_gain(
    candidate: &Candidate,
    selected: &HashSet<(usize, NeedRole)>,
    entries: &[NeedEntry],
) -> usize {
    candidate
        .roles
        .iter()
        .filter(|role| {
            entries.iter().any(|entry| {
                entry.subject == candidate.subject
                    && entry.role == **role
                    && !selected.contains(&(candidate.subject, **role))
            })
        })
        .map(|role| role_value(*role))
        .sum()
}

fn role_value(role: NeedRole) -> usize {
    match role {
        NeedRole::Focal => 100,
        NeedRole::Qualification => 90,
        NeedRole::Definition => 75,
        NeedRole::Effect => 70,
        NeedRole::RelatedSupport => 60,
        NeedRole::Alternative => 55,
    }
}

fn primary_role(candidate: &Candidate) -> NeedRole {
    if candidate.direct && candidate.roles.contains(&NeedRole::Focal) {
        return NeedRole::Focal;
    }
    candidate
        .roles
        .iter()
        .copied()
        .max_by_key(|role| role_value(*role))
        .unwrap_or(NeedRole::Focal)
}

fn merge_contained_candidates(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let mut merged: Vec<Candidate> = Vec::new();
    for candidate in candidates {
        let Some((start, end)) = offsets(&candidate.evidence.range) else {
            merged.push(candidate);
            continue;
        };
        let existing = merged.iter().position(|item| {
            item.subject == candidate.subject
                && item.evidence.relative_path == candidate.evidence.relative_path
                && item.evidence.source_sha256 == candidate.evidence.source_sha256
                && offsets(&item.evidence.range).is_some_and(|(left, right)| {
                    (left == start && right == end) || (left <= start && right >= end)
                })
        });
        if let Some(index) = existing {
            let item = &mut merged[index];
            for role in candidate.roles {
                if !item.roles.contains(&role) {
                    item.roles.push(role);
                }
            }
            for origin in candidate.origins {
                if !item.origins.contains(&origin) {
                    item.origins.push(origin);
                }
            }
            item.direct |= candidate.direct;
            item.order = item.order.min(candidate.order);
            continue;
        }
        let contained = merged.iter().position(|item| {
            item.subject == candidate.subject
                && item.evidence.relative_path == candidate.evidence.relative_path
                && item.evidence.source_sha256 == candidate.evidence.source_sha256
                && offsets(&item.evidence.range)
                    .is_some_and(|(left, right)| left >= start && right <= end)
        });
        if let Some(index) = contained {
            let mut expanded = candidate;
            let old = &merged[index];
            for role in &old.roles {
                if !expanded.roles.contains(role) {
                    expanded.roles.push(*role);
                }
            }
            for origin in &old.origins {
                if !expanded.origins.contains(origin) {
                    expanded.origins.push(origin.clone());
                }
            }
            expanded.direct |= old.direct;
            expanded.order = expanded.order.min(old.order);
            merged[index] = expanded;
        } else {
            merged.push(candidate);
        }
    }
    merged
}

fn offsets(range: &crate::api::context::result::ContentRange) -> Option<(usize, usize)> {
    match range {
        crate::api::context::result::ContentRange::Text {
            start_byte_offset,
            end_byte_offset,
            ..
        } => Some((*start_byte_offset, *end_byte_offset)),
        crate::api::context::result::ContentRange::Byte {
            start_offset,
            end_offset,
        } => Some((
            usize::try_from(*start_offset).ok()?,
            usize::try_from(*end_offset).ok()?,
        )),
        crate::api::context::result::ContentRange::File => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::retrieval::RetrievalForm;

    #[test]
    fn identical_gaps_are_reported_once_per_subject_and_reason() {
        let gaps = vec![
            RetrievalGap {
                subject: Some("need A".into()),
                reason: RetrievalGapReason::ResourceLimit,
                detail: "source allowance exhausted".into(),
            },
            RetrievalGap {
                subject: Some("need A".into()),
                reason: RetrievalGapReason::ResourceLimit,
                detail: "source allowance exhausted".into(),
            },
            RetrievalGap {
                subject: Some("need B".into()),
                reason: RetrievalGapReason::ResourceLimit,
                detail: "source allowance exhausted".into(),
            },
        ];

        let unique = deduplicate_gaps(gaps);
        assert_eq!(unique.len(), 2);
        assert_eq!(unique[0].subject.as_deref(), Some("need A"));
        assert_eq!(unique[1].subject.as_deref(), Some("need B"));
    }

    #[test]
    fn identical_verified_evidence_is_rendered_once_and_shared_by_subject_groups() {
        let first = test_candidate(0, NeedRole::Focal, "shared source witness", true, 0);
        let mut second = first.clone();
        second.subject = 1;
        second.order = 1;
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
            },
            NeedEntry {
                subject: 1,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
            },
        ];
        let request = RetrievalRequest {
            root: "/workspace".into(),
            scope: crate::api::retrieval::RetrievalScope::default(),
            action: crate::api::retrieval::RetrievalAction::Discover {
                need: crate::api::retrieval::RetrievalNeed {
                    original: "compare both requested subjects".into(),
                    anchors: Vec::new(),
                    emphasis: Vec::new(),
                },
            },
            limits: RetrievalLimits::default(),
            routes: vec![crate::api::context::options::ContextRouteMode::Fts],
            refresh: None,
            caller_held: Vec::new(),
            allow_remote: false,
            authorized_remote: Vec::new(),
            authorization_model: None,
            signal: None,
        };
        let result = build_result(
            &request,
            &request.root,
            &entries,
            super::super::RequestState {
                candidates: vec![first, second],
                ..super::super::RequestState::default()
            },
        );

        assert_eq!(result.passages.len(), 1);
        assert_eq!(result.groups.len(), 2);
        assert_eq!(result.groups[0].focal, ["P1"]);
        assert_eq!(result.groups[1].focal, ["P1"]);
        assert_eq!(result.usage.retained_bytes, "shared source witness".len());
        assert_eq!(
            result
                .render_text()
                .matches("shared source witness")
                .count(),
            1
        );
    }

    #[test]
    fn zero_hit_search_is_empty_while_unchecked_empty_state_is_failed() {
        let request = RetrievalRequest {
            root: "/workspace".into(),
            scope: crate::api::retrieval::RetrievalScope::default(),
            action: crate::api::retrieval::RetrievalAction::Discover {
                need: crate::api::retrieval::RetrievalNeed {
                    original: "find this behavior".into(),
                    anchors: Vec::new(),
                    emphasis: Vec::new(),
                },
            },
            limits: RetrievalLimits::default(),
            routes: vec![crate::api::context::options::ContextRouteMode::Fts],
            refresh: None,
            caller_held: Vec::new(),
            allow_remote: false,
            authorized_remote: Vec::new(),
            authorization_model: None,
            signal: None,
        };
        let entries = vec![NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
        }];
        let empty_observation = crate::api::retrieval::RetrievalObservationSummary {
            query: "find this behavior".into(),
            routes: vec![crate::api::context::options::ContextRouteMode::Fts],
            freshness: Some("current".into()),
            read_view: Some(crate::api::context::result::ContextReadView::Published),
            generation: None,
            refresh_disposition: None,
        };
        let empty = build_result(
            &request,
            std::path::Path::new("/workspace"),
            &entries,
            super::super::RequestState {
                observations: vec![empty_observation],
                usage: crate::api::retrieval::RetrievalUsage {
                    queries: 1,
                    ..crate::api::retrieval::RetrievalUsage::default()
                },
                ..super::super::RequestState::default()
            },
        );
        assert_eq!(empty.status, RetrievalStatus::Empty);
        assert!(empty.gaps.is_empty());

        let failed = build_result(
            &request,
            std::path::Path::new("/workspace"),
            &entries,
            super::super::RequestState::default(),
        );
        assert_eq!(failed.status, RetrievalStatus::Failed);
        assert_eq!(failed.gaps.len(), 1);
        assert_eq!(failed.gaps[0].reason, RetrievalGapReason::MissingEvidence);
    }

    #[test]
    fn context_prioritizes_focal_and_closes_required_witnesses_before_extra_support() {
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::Qualification,
                anchor: None,
                priority: 60,
            },
        ];
        let limits = RetrievalLimits {
            actions: 4,
            hits_per_action: 4,
            evidence_requests: 4,
            source_files: 4,
            source_bytes: 1024,
            intermediate_bytes: 512,
            passages: 2,
            retained_bytes: 512,
            output_bytes: 1024,
        };
        let selected = vec![0, 1];
        let candidates = vec![
            test_candidate(0, NeedRole::Focal, "focal", true, 0),
            test_candidate(0, NeedRole::Qualification, "guard", false, 1),
            test_candidate(0, NeedRole::RelatedSupport, "unneeded", false, 2),
        ];
        assert_eq!(select_candidates(&candidates, &entries, limits), selected);
    }

    #[test]
    fn marginal_selector_covers_more_roles_than_equal_budget_rank_order() {
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::Qualification,
                anchor: None,
                priority: 60,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::Effect,
                anchor: None,
                priority: 60,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 50,
            },
        ];
        let limits = RetrievalLimits {
            passages: 3,
            retained_bytes: 20,
            output_bytes: 1024,
            ..RetrievalLimits::default()
        };
        let candidates = vec![
            test_candidate(0, NeedRole::Focal, "focal!", true, 0),
            test_candidate(0, NeedRole::Focal, "duplicate", true, 1),
            test_candidate(0, NeedRole::Qualification, "guard", false, 2),
            test_candidate(0, NeedRole::Effect, "effect", false, 3),
            test_candidate(0, NeedRole::RelatedSupport, "support", false, 4),
        ];
        let policy = select_candidates(&candidates, &entries, limits);
        let rank_order = (0..candidates.len())
            .take(limits.passages)
            .scan(0usize, |used, index| {
                let bytes = candidates[index].evidence.content.len();
                if bytes > limits.retained_bytes.saturating_sub(*used) {
                    return None;
                }
                *used = used.saturating_add(bytes);
                Some(index)
            })
            .collect::<Vec<_>>();
        let role_coverage = |selection: &[usize]| {
            entries
                .iter()
                .filter(|entry| {
                    selection.iter().any(|index| {
                        candidates[*index].subject == entry.subject
                            && candidates[*index].roles.contains(&entry.role)
                    })
                })
                .count()
        };
        let retained_bytes = |selection: &[usize]| {
            selection
                .iter()
                .map(|index| candidates[*index].evidence.content.len())
                .sum::<usize>()
        };
        assert!(retained_bytes(&policy) <= limits.retained_bytes);
        assert!(retained_bytes(&rank_order) <= limits.retained_bytes);
        assert_eq!(role_coverage(&policy), 3);
        assert_eq!(role_coverage(&rank_order), 2);
    }

    #[test]
    fn context_selection_uses_retained_source_budget_separately_from_render_budget() {
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 50,
            },
        ];
        let limits = RetrievalLimits {
            passages: 3,
            retained_bytes: 10,
            output_bytes: 1024,
            ..RetrievalLimits::default()
        };
        let candidates = vec![
            test_candidate(0, NeedRole::Focal, "focal", true, 0),
            test_candidate(0, NeedRole::RelatedSupport, "guard", false, 1),
            test_candidate(0, NeedRole::RelatedSupport, "extra", false, 2),
        ];
        assert_eq!(select_candidates(&candidates, &entries, limits), vec![0, 1]);
    }

    #[test]
    fn comparison_with_one_checked_side_is_explicitly_partial() {
        let need = crate::api::retrieval::RetrievalNeed {
            original: "Compare the current and legacy rule".into(),
            anchors: vec!["current".into(), "legacy".into()],
            emphasis: Vec::new(),
        };
        let request = RetrievalRequest {
            root: "/workspace".into(),
            scope: crate::api::retrieval::RetrievalScope::default(),
            action: crate::api::retrieval::RetrievalAction::Discover { need },
            limits: RetrievalLimits::default(),
            routes: vec![crate::api::context::options::ContextRouteMode::Fts],
            refresh: None,
            caller_held: Vec::new(),
            allow_remote: false,
            authorized_remote: Vec::new(),
            authorization_model: None,
            signal: None,
        };
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: Some("current".into()),
                priority: 100,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::Alternative,
                anchor: Some("current".into()),
                priority: 60,
            },
            NeedEntry {
                subject: 1,
                role: NeedRole::Focal,
                anchor: Some("legacy".into()),
                priority: 100,
            },
            NeedEntry {
                subject: 1,
                role: NeedRole::Alternative,
                anchor: Some("legacy".into()),
                priority: 60,
            },
        ];
        let mut current = test_candidate(0, NeedRole::Focal, "current rule", true, 0);
        current.roles.push(NeedRole::Alternative);
        let state = super::super::RequestState {
            candidates: vec![current],
            ..super::super::RequestState::default()
        };
        let result = build_result(&request, &request.root, &entries, state);
        assert_eq!(result.status, RetrievalStatus::Partial);
        assert!(
            result
                .gaps
                .iter()
                .any(|gap| gap.detail.contains("at least two checked alternatives"))
        );
    }

    #[test]
    fn derived_support_is_not_selected_without_its_origin() {
        let mut target = test_candidate(0, NeedRole::RelatedSupport, "target", false, 1);
        target.origins.push(super::super::CandidateOrigin {
            key: super::super::CandidateKey {
                subject: 0,
                relative_path: "origin.cs".into(),
                source_sha256: "a".repeat(64),
                start_byte: 0,
                end_byte: 6,
            },
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        });
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 60,
            },
        ];
        assert!(select_candidates(&[target], &entries, RetrievalLimits::default()).is_empty());
    }

    #[test]
    fn omitted_derived_support_keeps_a_directional_link_and_target_reference() {
        let source = test_candidate(0, NeedRole::Focal, "f", true, 0);
        let source_key = source.key().expect("source byte identity");
        let mut target = test_candidate(0, NeedRole::RelatedSupport, "target details", false, 1);
        target.origins.push(super::super::CandidateOrigin {
            key: source_key,
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        });
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 60,
            },
        ];
        let request = RetrievalRequest {
            root: "/workspace".into(),
            scope: crate::api::retrieval::RetrievalScope::default(),
            action: crate::api::retrieval::RetrievalAction::Discover {
                need: crate::api::retrieval::RetrievalNeed {
                    original: "how does the source connect?".into(),
                    anchors: Vec::new(),
                    emphasis: Vec::new(),
                },
            },
            limits: RetrievalLimits {
                passages: 2,
                retained_bytes: 1,
                output_bytes: 2048,
                ..RetrievalLimits::default()
            },
            routes: vec![crate::api::context::options::ContextRouteMode::Fts],
            refresh: None,
            caller_held: Vec::new(),
            allow_remote: false,
            authorized_remote: Vec::new(),
            authorization_model: None,
            signal: None,
        };
        let state = super::super::RequestState {
            candidates: vec![source, target],
            ..super::super::RequestState::default()
        };
        let result = build_result(&request, &request.root, &entries, state);
        assert_eq!(result.links.len(), 1);
        assert_eq!(result.links[0].from, "P1");
        assert!(result.links[0].to.is_none());
        assert_eq!(
            result.links[0].disposition,
            crate::api::retrieval::RetrievalLinkDisposition::Omitted
        );
        assert_eq!(
            result.links[0].target.relative_path,
            std::path::Path::new("1.cs")
        );
    }

    #[test]
    fn context_merges_contained_focal_evidence_into_expanded_source_without_duplicate_text() {
        let mut owner = test_candidate(0, NeedRole::Qualification, "whole owner", false, 1);
        owner.form = RetrievalForm::Expanded;
        owner.evidence.range = crate::api::context::result::ContentRange::Text {
            start_line: 1,
            end_line: 2,
            start_byte_offset: 0,
            end_byte_offset: 11,
            start_byte_column: 0,
            end_byte_column: 5,
        };
        let mut focal = test_candidate(0, NeedRole::Focal, "owner", true, 0);
        owner.evidence.relative_path = focal.evidence.relative_path.clone();
        owner.evidence.source_sha256 = focal.evidence.source_sha256.clone();
        focal.evidence.range = crate::api::context::result::ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 1,
            end_byte_offset: 6,
            start_byte_column: 1,
            end_byte_column: 6,
        };
        let merged = merge_contained_candidates(vec![focal, owner]);
        assert_eq!(merged.len(), 1);
        assert!(merged[0].direct);
        assert!(merged[0].roles.contains(&NeedRole::Focal));
        assert!(merged[0].roles.contains(&NeedRole::Qualification));
        assert_eq!(merged[0].evidence.content, "whole owner");
    }

    fn test_candidate(
        subject: usize,
        role: NeedRole,
        content: &str,
        direct: bool,
        order: usize,
    ) -> Candidate {
        use crate::api::evidence::EvidenceItem;
        Candidate {
            subject,
            roles: vec![role],
            cues: Vec::new(),
            origins: Vec::new(),
            evidence: EvidenceItem {
                project: "workspace".into(),
                relative_path: format!("{order}.cs").into(),
                source_sha256: format!("{order:064x}"),
                range: crate::api::context::result::ContentRange::Text {
                    start_line: 1,
                    end_line: 1,
                    start_byte_offset: 0,
                    end_byte_offset: content.len(),
                    start_byte_column: 0,
                    end_byte_column: content.len(),
                },
                content: content.into(),
            },
            direct,
            form: RetrievalForm::Compact,
            order,
            unit_range: None,
        }
    }
}
