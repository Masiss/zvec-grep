//! Deterministic witness, contribution, and context selection.

use std::collections::HashSet;

use crate::api::retrieval::{
    NeedRole, RetrievalGap, RetrievalGapReason, RetrievalGroup, RetrievalLimits, RetrievalLink,
    RetrievalLinkDisposition, RetrievalLinkKind, RetrievalPassage, RetrievalReference,
    RetrievalRequest, RetrievalResult, RetrievalStatus, RetrievalStopReason,
};

use super::{Candidate, CandidateKey, acquisition::NeedEntry};

const MAX_RESULT_LINKS: usize = 64;

// Selection, omission accounting, and status are intentionally finalized together.
#[allow(clippy::too_many_lines)]
pub(super) fn build_result(
    request: &RetrievalRequest,
    root: &std::path::Path,
    entries: &[NeedEntry],
    state: super::RequestState,
) -> RetrievalResult {
    build_result_with_selector(request, root, entries, state, select_candidates_with_held).result
}

struct BuiltResult {
    result: RetrievalResult,
    candidates: Vec<Candidate>,
    selected_ids: Vec<(usize, String)>,
}

fn build_result_with_selector(
    request: &RetrievalRequest,
    root: &std::path::Path,
    entries: &[NeedEntry],
    state: super::RequestState,
    select: impl Fn(&[Candidate], &[NeedEntry], RetrievalLimits, &HashSet<usize>) -> Vec<usize>,
) -> BuiltResult {
    let super::RequestState {
        candidates,
        observations,
        mut gaps,
        mut usage,
        stop,
        verifications,
        ..
    } = state;
    #[cfg(test)]
    let capture_candidate_pool = std::env::var_os("ZG_RAG_CAPTURE_CANDIDATES").is_some();
    #[cfg(test)]
    let acquired_candidates = capture_candidate_pool.then(|| candidates.clone());
    #[cfg(test)]
    let available_intermediate_bytes = request
        .limits
        .intermediate_bytes
        .saturating_sub(usage.intermediate_bytes);
    let selected_parent_keys = select(&candidates, entries, request.limits, &HashSet::new())
        .into_iter()
        .filter_map(|index| candidates[index].key())
        .collect::<HashSet<_>>();
    let (candidates, added_origin_bytes) = origin_witness_forms(
        candidates,
        request
            .limits
            .intermediate_bytes
            .saturating_sub(usage.intermediate_bytes),
        &selected_parent_keys,
    );
    usage.intermediate_bytes = usage.intermediate_bytes.saturating_add(added_origin_bytes);
    let candidates = merge_contained_candidates(candidates);
    #[cfg(test)]
    if let Some(acquired) = acquired_candidates {
        store_candidate_pool_snapshot(CandidatePoolSnapshot {
            acquired,
            deliverable: candidates.clone(),
            available_intermediate_bytes,
        });
    }
    let caller_held = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            candidate_is_caller_held(request, root, candidate).then_some(index)
        })
        .collect::<HashSet<_>>();
    let selected = select(&candidates, entries, request.limits, &caller_held);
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
                entry.role != NeedRole::Focal
                    && candidate_witnesses_entry(candidate, entry, &candidates)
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
            candidate_witnesses_entry(&candidates[*candidate_index], entry, &candidates)
        });
        if !witnessed {
            let delivered_condition = entry.role == NeedRole::Qualification
                && selected_ids.iter().any(|(candidate_index, _)| {
                    let candidate = &candidates[*candidate_index];
                    candidate.subject == entry.subject
                        && super::qualification_cue_is_local_to_entry(
                            &candidate.evidence.content,
                            entry,
                        )
                });
            let acquired_condition = entry.role == NeedRole::Qualification
                && candidates.iter().any(|candidate| {
                    candidate.subject == entry.subject
                        && super::qualification_cue_is_local_to_entry(
                            &candidate.evidence.content,
                            entry,
                        )
                });
            gaps.push(RetrievalGap {
                subject: request.action.need_text().map(str::to_owned),
                reason: if delivered_condition {
                    RetrievalGapReason::AmbiguousTarget
                } else {
                    RetrievalGapReason::OmittedSupport
                },
                detail: if delivered_condition {
                    "checked condition text is available, but source-text locality does not establish its applicability to the focal evidence".into()
                } else if acquired_condition {
                    "checked condition text was acquired but omitted from caller-visible context; its applicability remains unresolved".into()
                } else {
                    format!(
                        "no checked passage was selected for the requested {:?} contribution",
                        entry.role
                    )
                },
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
    BuiltResult {
        result,
        candidates,
        selected_ids,
    }
}

#[cfg(test)]
pub(super) fn build_result_role_only_for_test(
    request: &RetrievalRequest,
    root: &std::path::Path,
    entries: &[NeedEntry],
    state: super::RequestState,
) -> RetrievalResult {
    build_result_with_selector(
        request,
        root,
        entries,
        state,
        |candidates, entries, limits, _caller_held| {
            select_candidates_role_only_for_test(candidates, entries, limits)
        },
    )
    .result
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

pub(super) fn candidate_matches_entry(candidate: &Candidate, entry: &NeedEntry) -> bool {
    candidate.subject == entry.subject
        && candidate.roles.contains(&entry.role)
        && candidate_matches_target(candidate, entry)
}

pub(super) fn candidate_matches_target(candidate: &Candidate, entry: &NeedEntry) -> bool {
    if candidate.subject != entry.subject {
        return false;
    }
    if let Some(origin) = &entry.target_origin {
        return entry.target.as_ref().is_some_and(|target| {
            candidate.origins.iter().any(|candidate_origin| {
                candidate_origin.key == *origin && candidate_origin.cue.as_ref() == Some(target)
            })
        });
    }
    let Some(target) = entry.target.as_deref().or(entry.anchor.as_deref()) else {
        return true;
    };
    if entry.target.is_none() {
        return anchor_is_checked_in_candidate(target, candidate);
    }
    super::direct_target_relevant(
        target,
        &candidate.evidence.content,
        candidate.symbol_type,
        true,
    )
}

fn candidate_witnesses_entry(
    candidate: &Candidate,
    entry: &NeedEntry,
    candidates: &[Candidate],
) -> bool {
    if candidate.subject != entry.subject || !candidate.roles.contains(&entry.role) {
        return false;
    }
    let Some(target) = entry.target.as_deref().or(entry.anchor.as_deref()) else {
        return true;
    };
    if entry.target_origin.is_some() {
        return candidate_matches_entry(candidate, entry);
    }
    if entry.target.is_none() {
        return anchor_is_checked_in_candidate(target, candidate);
    }
    let Some((purpose_terms, object_terms)) = super::acquisition::target_aspects(target) else {
        return candidate_matches_entry(candidate, entry);
    };
    let content_terms = super::retrieval_terms(&candidate.evidence.content);
    let has_object = !object_terms.is_disjoint(&content_terms);
    if candidate.direct {
        return candidate.evidence.content.lines().any(|line| {
            let line_terms = super::retrieval_terms(line);
            !purpose_terms.is_disjoint(&line_terms) && !object_terms.is_disjoint(&line_terms)
        });
    }
    let mut purpose_context = HashSet::new();
    for origin in &candidate.origins {
        if let Some(cue) = origin.cue.as_deref() {
            purpose_context.extend(super::retrieval_terms(cue));
        }
        let Some(parent_key) = &origin.parent_key else {
            continue;
        };
        let Some(parent) = candidates
            .iter()
            .find(|parent| parent.key().as_ref() == Some(parent_key))
        else {
            continue;
        };
        purpose_context.extend(super::retrieval_terms(&parent.evidence.content));
    }
    has_object && !purpose_terms.is_disjoint(&purpose_context)
}

fn anchor_is_checked_in_candidate(anchor: &str, candidate: &Candidate) -> bool {
    let anchor_terms = super::retrieval_terms(anchor);
    !anchor_terms.is_empty()
        && anchor_terms.is_subset(&super::retrieval_terms(&candidate.evidence.content))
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

pub(super) fn select_candidates(
    candidates: &[Candidate],
    entries: &[NeedEntry],
    limits: RetrievalLimits,
) -> Vec<usize> {
    select_candidates_with_held(candidates, entries, limits, &HashSet::new())
}

#[derive(Default)]
pub(super) struct AcquisitionContextState {
    pub(super) closed_entries: HashSet<usize>,
    pub(super) selected_frontier: HashSet<CandidateKey>,
}

#[cfg(test)]
#[derive(Clone)]
pub(super) struct AcquisitionContextSnapshot {
    pub(super) closed_entries: Vec<usize>,
    pub(super) frontier: Vec<(CandidateKey, Vec<String>)>,
    pub(super) seen_queries: Vec<String>,
}

#[cfg(test)]
static LAST_ACQUISITION_CONTEXT: std::sync::OnceLock<
    std::sync::Mutex<Option<AcquisitionContextSnapshot>>,
> = std::sync::OnceLock::new();

#[cfg(test)]
fn store_acquisition_context_snapshot(snapshot: AcquisitionContextSnapshot) {
    let lock = LAST_ACQUISITION_CONTEXT.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut slot) = lock.lock() {
        *slot = Some(snapshot);
    }
}

#[cfg(test)]
pub(super) fn take_acquisition_context_snapshot() -> Option<AcquisitionContextSnapshot> {
    let lock = LAST_ACQUISITION_CONTEXT.get_or_init(|| std::sync::Mutex::new(None));
    lock.lock().ok()?.take()
}

/// Derive live target completion and the next expansion frontier from forms
/// that survive selection and the actual caller-visible result envelope.
pub(super) fn acquisition_context_state(
    request: &RetrievalRequest,
    root: &std::path::Path,
    entries: &[NeedEntry],
    state: &super::RequestState,
) -> AcquisitionContextState {
    if state.candidates.is_empty() {
        return AcquisitionContextState::default();
    }

    let built = build_result_with_selector(
        request,
        root,
        entries,
        state.clone(),
        select_candidates_with_held,
    );
    let result = &built.result;
    let candidates = &built.candidates;
    let mut selected_frontier = built
        .selected_ids
        .iter()
        .filter_map(|(candidate_index, _)| candidates.get(*candidate_index))
        .filter(|candidate| !candidate.origin_only)
        .filter(|candidate| {
            result
                .passages
                .iter()
                .any(|passage| passage_matches_candidate(passage, candidate))
        })
        .filter_map(Candidate::key)
        .collect::<HashSet<_>>();
    let alternative_count = result
        .groups
        .iter()
        .map(|group| group.alternatives.len())
        .sum::<usize>();

    let mut closed_entries = HashSet::new();
    let mut delivered_entries = entries
        .iter()
        .enumerate()
        .filter_map(|(entry_index, entry)| {
            if entry.role == NeedRole::Focal {
                return None;
            }
            let group_id = format!("G{}", entry.subject + 1);
            let group = result.groups.iter().find(|group| group.id == group_id)?;
            let delivered_candidate = candidates.iter().find(|candidate| {
                candidate_witnesses_entry(candidate, entry, &candidates)
                    && result
                        .passages
                        .iter()
                        .any(|passage| passage_matches_candidate(passage, candidate))
            })?;

            let has_required_connection = if entry.role == NeedRole::Alternative {
                alternative_count >= 2 && !group.alternatives.is_empty()
            } else if entry.role == NeedRole::Qualification
                && delivered_candidate.direct
                && delivered_candidate.roles.contains(&NeedRole::Focal)
            {
                true
            } else {
                !delivered_candidate.origins.is_empty()
                    && result.links.iter().any(|link| {
                        link.disposition == RetrievalLinkDisposition::Included
                            && result.passages.iter().any(|passage| {
                                passage_matches_candidate(passage, delivered_candidate)
                                    && link.to.as_deref() == Some(passage.id.as_str())
                            })
                    })
            };
            let has_focal_for_qualification =
                entry.role != NeedRole::Qualification || !group.focal.is_empty();

            (has_required_connection && has_focal_for_qualification).then_some(entry_index)
        })
        .collect::<HashSet<_>>();

    for (entry_index, entry) in entries.iter().enumerate() {
        if entry.role == NeedRole::Focal || entry.target_origin.is_some() {
            continue;
        }
        let target_entries_remain_open =
            entries.iter().enumerate().any(|(target_index, target)| {
                target.subject == entry.subject
                    && target.role == entry.role
                    && target.target_origin.is_some()
                    && !delivered_entries.contains(&target_index)
            });
        if !target_entries_remain_open && delivered_entries.contains(&entry_index) {
            closed_entries.insert(entry_index);
        }
    }
    closed_entries.extend(
        delivered_entries
            .drain()
            .filter(|entry_index| entries[*entry_index].target_origin.is_some()),
    );

    // A checked local condition closes this acquisition branch because no further
    // lexical expansion is justified. It does not satisfy applicability; the
    // result builder keeps that uncertainty visible as an AmbiguousTarget gap.
    for (entry_index, entry) in entries.iter().enumerate() {
        if entry.role == NeedRole::Qualification
            && result.passages.iter().any(|passage| {
                candidates.iter().any(|candidate| {
                    candidate.subject == entry.subject
                        && passage_matches_candidate(passage, candidate)
                        && super::qualification_cue_is_local_to_entry(
                            &candidate.evidence.content,
                            entry,
                        )
                })
            })
        {
            closed_entries.insert(entry_index);
        }
    }

    let requires_source_symbol = entries.iter().any(|entry| {
        entry.role != NeedRole::Focal
            && entry.target.as_deref().is_some_and(|target| {
                let terms = super::retrieval_terms(target);
                terms.contains("source") || terms.contains("check")
            })
    });
    for candidate in state.candidates.iter().filter(|candidate| candidate.direct) {
        let has_open_target = entries.iter().enumerate().any(|(entry_index, entry)| {
            entry.subject == candidate.subject
                && entry.role != NeedRole::Focal
                && entry.target.as_ref().or(entry.anchor.as_ref()).is_some()
                && !closed_entries.contains(&entry_index)
                && super::direct_target_overlap(
                    entry
                        .target
                        .as_deref()
                        .or(entry.anchor.as_deref())
                        .unwrap_or_default(),
                    &candidate.evidence.content,
                ) > 0
                && (!requires_source_symbol || candidate.symbol_type.is_some())
        });
        if has_open_target && let Some(key) = candidate.key() {
            selected_frontier.insert(key);
        }
    }
    for candidate in state.candidates.iter().filter(|candidate| {
        !candidate.direct && !candidate.origin_only && !candidate.cues.is_empty()
    }) {
        let has_matching_target = entries.iter().any(|entry| {
            entry.role != NeedRole::Focal
                && entry.subject == candidate.subject
                && candidate_matches_entry(candidate, entry)
        });
        let has_live_cue = candidate.cues.iter().any(|cue| {
            super::source_cue_relevance(request.action.need_text().unwrap_or_default(), cue) > 0
                && !state.seen_queries.contains(cue)
        });
        if has_matching_target
            && (has_live_cue
                || entries.iter().enumerate().any(|(entry_index, entry)| {
                    entry.role != NeedRole::Focal
                        && entry.subject == candidate.subject
                        && !closed_entries.contains(&entry_index)
                        && candidate_matches_entry(candidate, entry)
                }))
            && let Some(key) = candidate.key()
        {
            selected_frontier.insert(key);
        }
    }

    #[cfg(test)]
    if std::env::var_os("ZG_RAG_CAPTURE_CANDIDATES").is_some() {
        let mut closed = closed_entries.iter().copied().collect::<Vec<_>>();
        closed.sort_unstable();
        let frontier = state
            .candidates
            .iter()
            .filter_map(|candidate| {
                let key = candidate.key()?;
                selected_frontier
                    .contains(&key)
                    .then(|| (key, candidate.cues.clone()))
            })
            .collect();
        let mut seen_queries = state.seen_queries.iter().cloned().collect::<Vec<_>>();
        seen_queries.sort();
        store_acquisition_context_snapshot(AcquisitionContextSnapshot {
            closed_entries: closed,
            frontier,
            seen_queries,
        });
    }

    AcquisitionContextState {
        closed_entries,
        selected_frontier,
    }
}

pub(super) fn closed_need_entries(
    request: &RetrievalRequest,
    root: &std::path::Path,
    entries: &[NeedEntry],
    state: &super::RequestState,
) -> HashSet<usize> {
    acquisition_context_state(request, root, entries, state).closed_entries
}

pub(super) fn has_delivered_focal_subject(
    request: &RetrievalRequest,
    root: &std::path::Path,
    entries: &[NeedEntry],
    state: &super::RequestState,
    subject: usize,
) -> bool {
    let result = build_result(request, root, entries, state.clone());
    let group_id = format!("G{}", subject + 1);
    result
        .groups
        .iter()
        .any(|group| group.id == group_id && !group.focal.is_empty())
}

fn passage_matches_candidate(passage: &RetrievalPassage, candidate: &Candidate) -> bool {
    passage.reference.relative_path == candidate.evidence.relative_path
        && passage.reference.source_sha256 == candidate.evidence.source_sha256
        && offsets(&candidate.evidence.range)
            == Some((passage.reference.start_byte, passage.reference.end_byte))
}

#[cfg(test)]
#[derive(Clone)]
pub(super) struct CandidatePoolSnapshot {
    pub(super) acquired: Vec<Candidate>,
    pub(super) deliverable: Vec<Candidate>,
    pub(super) available_intermediate_bytes: usize,
}

#[cfg(test)]
static LAST_CANDIDATE_POOL: std::sync::OnceLock<std::sync::Mutex<Option<CandidatePoolSnapshot>>> =
    std::sync::OnceLock::new();

#[cfg(test)]
fn store_candidate_pool_snapshot(snapshot: CandidatePoolSnapshot) {
    let lock = LAST_CANDIDATE_POOL.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut slot) = lock.lock() {
        *slot = Some(snapshot);
    }
}

#[cfg(test)]
pub(super) fn take_candidate_pool_snapshot() -> Option<CandidatePoolSnapshot> {
    let lock = LAST_CANDIDATE_POOL.get_or_init(|| std::sync::Mutex::new(None));
    lock.lock().ok()?.take()
}

#[cfg(test)]
pub(super) fn select_candidates_role_only_for_test(
    candidates: &[Candidate],
    entries: &[NeedEntry],
    limits: RetrievalLimits,
) -> Vec<usize> {
    let mut selected = Vec::new();
    let mut selected_roles = HashSet::new();
    let mut passages = 0usize;
    let mut used_bytes = 0usize;
    let subject_count = entries
        .iter()
        .filter(|entry| entry.role == NeedRole::Focal)
        .map(|entry| entry.subject)
        .collect::<HashSet<_>>()
        .len();
    for subject in 0..subject_count {
        if let Some((index, candidate)) = candidates
            .iter()
            .enumerate()
            .find(|(_, candidate)| candidate.subject == subject && candidate.direct)
        {
            let bytes = candidate.evidence.content.len();
            if passages < limits.passages
                && bytes <= limits.retained_bytes.saturating_sub(used_bytes)
            {
                selected.push(index);
                passages += 1;
                used_bytes = used_bytes.saturating_add(bytes);
                selected_roles.extend(candidate.roles.iter().map(|role| (subject, *role)));
            }
        }
    }
    loop {
        let choice = (0..candidates.len())
            .filter(|index| !selected.contains(index))
            .filter_map(|index| {
                let candidate = &candidates[index];
                if !acquisition_dependency_met(candidate, &selected, candidates) {
                    return None;
                }
                let shared = selected
                    .iter()
                    .any(|selected_index| same_evidence(candidate, &candidates[*selected_index]));
                if !shared && passages >= limits.passages {
                    return None;
                }
                let bytes = if shared {
                    0
                } else {
                    candidate.evidence.content.len()
                };
                if bytes > limits.retained_bytes.saturating_sub(used_bytes) {
                    return None;
                }
                let gain = candidate
                    .roles
                    .iter()
                    .filter(|role| {
                        entries.iter().any(|entry| {
                            entry.subject == candidate.subject
                                && entry.role == **role
                                && !selected_roles.contains(&(candidate.subject, **role))
                        })
                    })
                    .map(|role| role_value(*role))
                    .sum::<usize>();
                (gain > 0).then_some((index, gain, bytes))
            })
            .max_by_key(|(index, gain, bytes)| {
                (
                    (*gain).saturating_mul(1024) / (*bytes).max(1),
                    *gain,
                    std::cmp::Reverse(*bytes),
                    std::cmp::Reverse(candidates[*index].order),
                )
            });
        let Some((index, _, bytes)) = choice else {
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
            passages += 1;
        }
        selected.push(index);
    }
    selected
}

fn select_candidates_with_held(
    candidates: &[Candidate],
    entries: &[NeedEntry],
    limits: RetrievalLimits,
    caller_held: &HashSet<usize>,
) -> Vec<usize> {
    let mut selected = Vec::new();
    let mut selected_entries = HashSet::<usize>::new();
    let mut selected_witnesses = HashSet::<(NeedRole, CandidateKey)>::new();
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
                record_selected_witnesses(
                    candidate,
                    entries,
                    candidates,
                    &mut selected_entries,
                    &mut selected_witnesses,
                );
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
                let gain = marginal_gain(
                    candidate,
                    &selected_entries,
                    &selected_witnesses,
                    entries,
                    candidates,
                );
                (gain > 0).then_some((position, *index, gain, bytes))
            })
            .max_by_key(|(_, index, gain, bytes)| {
                (
                    *gain,
                    (*gain).saturating_mul(1024) / (*bytes).max(1),
                    std::cmp::Reverse(*bytes),
                    std::cmp::Reverse(candidates[*index].order),
                )
            });
        let Some((position, index, _, bytes)) = choice else {
            break;
        };
        let candidate = &candidates[index];
        record_selected_witnesses(
            candidate,
            entries,
            candidates,
            &mut selected_entries,
            &mut selected_witnesses,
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
    selected_entries: &HashSet<usize>,
    selected_witnesses: &HashSet<(NeedRole, CandidateKey)>,
    entries: &[NeedEntry],
    candidates: &[Candidate],
) -> usize {
    let base = base_marginal_gain(
        candidate,
        selected_entries,
        selected_witnesses,
        entries,
        candidates,
    );
    if !candidate.origin_only {
        return base;
    }
    let Some(key) = candidate.key() else {
        return base;
    };
    base.saturating_add(
        candidates
            .iter()
            .filter(|child| {
                !child.origin_only && child.origins.iter().any(|origin| origin.key == key)
            })
            .map(|child| {
                base_marginal_gain(
                    child,
                    selected_entries,
                    selected_witnesses,
                    entries,
                    candidates,
                )
            })
            .sum::<usize>(),
    )
}

fn base_marginal_gain(
    candidate: &Candidate,
    selected_entries: &HashSet<usize>,
    selected_witnesses: &HashSet<(NeedRole, CandidateKey)>,
    entries: &[NeedEntry],
    candidates: &[Candidate],
) -> usize {
    let Some(key) = candidate.key() else {
        return 0;
    };
    candidate
        .roles
        .iter()
        .filter(|role| {
            entries.iter().any(|entry| {
                entry.role == **role && candidate_witnesses_entry(candidate, entry, candidates)
            })
        })
        .filter_map(|role| {
            if selected_witnesses.contains(&(*role, key.clone())) {
                return None;
            }
            let new_entries = entries
                .iter()
                .enumerate()
                .filter(|(entry_index, entry)| {
                    entry.role == *role
                        && !selected_entries.contains(entry_index)
                        && candidate_witnesses_entry(candidate, entry, candidates)
                })
                .count();
            let selected_count = selected_witnesses
                .iter()
                .filter(|(selected_role, selected_key)| {
                    *selected_role == *role && selected_key.subject == candidate.subject
                })
                .count();
            let base_gain = if new_entries > 0 {
                role_value(*role).saturating_mul(new_entries)
            } else if *role == NeedRole::Focal || candidate.direct || candidate.origins.is_empty() {
                return None;
            } else {
                role_value(*role) / selected_count.saturating_add(1)
            };
            Some(base_gain.saturating_mul(structural_strength(
                *role,
                candidate.symbol_type,
                candidate.outline_member_count,
            )))
        })
        .sum()
}

fn structural_strength(
    role: NeedRole,
    symbol_type: Option<crate::domain::SymbolType>,
    outline_member_count: usize,
) -> usize {
    match (role, symbol_type) {
        (
            NeedRole::RelatedSupport | NeedRole::Effect | NeedRole::Qualification,
            Some(crate::domain::SymbolType::Function),
        ) => 2,
        (
            NeedRole::RelatedSupport | NeedRole::Effect | NeedRole::Qualification,
            Some(crate::domain::SymbolType::Class | crate::domain::SymbolType::Interface),
        ) if outline_member_count > 0 => 1 + outline_member_count.min(4),
        (
            NeedRole::Definition,
            Some(
                crate::domain::SymbolType::Alias
                | crate::domain::SymbolType::Class
                | crate::domain::SymbolType::Enum
                | crate::domain::SymbolType::Interface
                | crate::domain::SymbolType::Module,
            ),
        ) => 2,
        _ => 1,
    }
}

fn record_selected_witnesses(
    candidate: &Candidate,
    entries: &[NeedEntry],
    candidates: &[Candidate],
    selected_entries: &mut HashSet<usize>,
    selected_witnesses: &mut HashSet<(NeedRole, CandidateKey)>,
) {
    let Some(key) = candidate.key() else {
        return;
    };
    for (entry_index, entry) in entries.iter().enumerate() {
        if candidate_witnesses_entry(candidate, entry, candidates) {
            selected_entries.insert(entry_index);
            selected_witnesses.insert((entry.role, key.clone()));
        }
    }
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
                && !item.origin_only
                && !candidate.origin_only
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
            item.symbol_type = item.symbol_type.or(candidate.symbol_type);
            item.direct |= candidate.direct;
            item.outline_member_count = item
                .outline_member_count
                .max(candidate.outline_member_count);
            item.order = item.order.min(candidate.order);
            continue;
        }
        let contained = merged.iter().position(|item| {
            item.subject == candidate.subject
                && item.evidence.relative_path == candidate.evidence.relative_path
                && item.evidence.source_sha256 == candidate.evidence.source_sha256
                && !item.origin_only
                && !candidate.origin_only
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
            expanded.symbol_type = expanded.symbol_type.or(old.symbol_type);
            expanded.direct |= old.direct;
            expanded.outline_member_count =
                expanded.outline_member_count.max(old.outline_member_count);
            expanded.order = expanded.order.min(old.order);
            merged[index] = expanded;
        } else {
            merged.push(candidate);
        }
    }
    merged
}

fn origin_witness_forms(
    mut candidates: Vec<Candidate>,
    remaining_bytes: usize,
    selected_parent_keys: &HashSet<CandidateKey>,
) -> (Vec<Candidate>, usize) {
    let mut forms = Vec::new();
    let mut seen = HashSet::new();
    let mut added_bytes = 0usize;
    for child in &candidates {
        for origin in &child.origins {
            let (Some(parent_key), Some(cue)) = (&origin.parent_key, &origin.cue) else {
                continue;
            };
            if origin.key == *parent_key || !seen.insert((parent_key.clone(), origin.key.clone())) {
                continue;
            }
            if selected_parent_keys.contains(parent_key) {
                continue;
            }
            let Some(parent) = candidates
                .iter()
                .find(|candidate| candidate.key().as_ref() == Some(parent_key))
                .filter(|candidate| !candidate.origin_only)
            else {
                continue;
            };
            let Some(evidence) = evidence_for_key(parent, &origin.key) else {
                continue;
            };
            if !evidence.content.contains(cue) {
                continue;
            }
            let bytes = evidence.content.len();
            if bytes > remaining_bytes.saturating_sub(added_bytes) {
                continue;
            }
            added_bytes = added_bytes.saturating_add(bytes);
            forms.push(Candidate {
                subject: parent.subject,
                roles: vec![NeedRole::RelatedSupport],
                symbol_type: None,
                outline_member_count: 0,
                evidence,
                direct: false,
                form: crate::api::retrieval::RetrievalForm::Compact,
                order: parent.order,
                unit_range: None,
                cues: Vec::new(),
                origins: Vec::new(),
                origin_only: true,
                origin_parent: Some(parent_key.clone()),
            });
        }
    }
    candidates.extend(forms);
    (candidates, added_bytes)
}

fn evidence_for_key(
    parent: &Candidate,
    key: &super::CandidateKey,
) -> Option<crate::api::evidence::EvidenceItem> {
    if key.subject != parent.subject
        || key.relative_path != parent.evidence.relative_path
        || key.source_sha256 != parent.evidence.source_sha256
    {
        return None;
    }
    let (base_start, base_end) = offsets(&parent.evidence.range)?;
    if key.start_byte < base_start || key.end_byte > base_end || key.start_byte >= key.end_byte {
        return None;
    }
    let start = key.start_byte.checked_sub(base_start)?;
    let end = key.end_byte.checked_sub(base_start)?;
    let content = parent.evidence.content.get(start..end)?.to_owned();
    let (base_line, base_column) = match &parent.evidence.range {
        crate::api::context::result::ContentRange::Text {
            start_line,
            start_byte_column,
            ..
        } => (*start_line, *start_byte_column),
        crate::api::context::result::ContentRange::Byte { .. }
        | crate::api::context::result::ContentRange::File => return None,
    };
    let prefix = parent.evidence.content.get(..start)?;
    let line_breaks = prefix.bytes().filter(|byte| *byte == b'\n').count();
    let start_line = base_line.checked_add(line_breaks)?;
    let start_byte_column = prefix.rsplit('\n').next().map_or(base_column, |line| {
        if line_breaks == 0 {
            base_column.saturating_add(line.len())
        } else {
            line.len()
        }
    });
    Some(crate::api::evidence::EvidenceItem {
        project: parent.evidence.project.clone(),
        relative_path: parent.evidence.relative_path.clone(),
        source_sha256: parent.evidence.source_sha256.clone(),
        range: crate::api::context::result::ContentRange::Text {
            start_line,
            end_line: start_line,
            start_byte_offset: key.start_byte,
            end_byte_offset: key.end_byte,
            start_byte_column,
            end_byte_column: start_byte_column.saturating_add(content.len()),
        },
        content,
    })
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
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 1,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
                target: None,
                target_origin: None,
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
            target: None,
            target_origin: None,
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
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::Qualification,
                anchor: None,
                priority: 60,
                target: None,
                target_origin: None,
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
    fn distinct_checked_witnesses_contribute_after_a_role_is_covered() {
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 60,
                target: None,
                target_origin: None,
            },
        ];
        let limits = RetrievalLimits {
            passages: 3,
            retained_bytes: 512,
            output_bytes: 1024,
            ..RetrievalLimits::default()
        };
        let focal = test_candidate(0, NeedRole::Focal, "requested source", true, 0);
        let origin = super::super::CandidateOrigin {
            key: focal.key().expect("test focal has byte coordinates"),
            parent_key: None,
            cue: None,
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        };
        let mut first_support =
            test_candidate(0, NeedRole::RelatedSupport, "declaration", false, 1);
        first_support.symbol_type = Some(crate::domain::SymbolType::Class);
        first_support.origins.push(origin.clone());
        let duplicate = first_support.clone();
        let mut second_support = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "implementation checks a source digest",
            false,
            3,
        );
        second_support.symbol_type = Some(crate::domain::SymbolType::Function);
        second_support.origins.push(origin);
        let candidates = vec![
            focal,
            first_support.clone(),
            duplicate,
            second_support.clone(),
        ];

        let selected = select_candidates(&candidates, &entries, limits);

        assert_eq!(selected.len(), 3, "distinct same-role evidence is useful");
        assert!(selected.contains(&0));
        assert!(selected.contains(&3));
        assert_ne!(selected.contains(&1), selected.contains(&2));
        assert_ne!(
            first_support.evidence.relative_path,
            second_support.evidence.relative_path
        );
    }

    #[test]
    fn shared_object_terms_do_not_complete_a_behavioral_target_without_purpose_evidence() {
        let entry = NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: None,
            priority: 60,
            target: Some(
                "Which source checks reauthorize an addressable evidence reference on reuse?"
                    .into(),
            ),
            target_origin: None,
        };
        let mut type_parent = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "fn validate_reference_extent(reference: &RetrievalReference) { reference.start_byte; }",
            false,
            0,
        );
        type_parent.symbol_type = Some(crate::domain::SymbolType::Function);
        let type_origin = super::super::cue_line_key(&type_parent, "RetrievalReference")
            .expect("type mention is checked source evidence");
        let mut object_only = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "fn reference_request(root: &Path, reference: &RetrievalReference) -> EvidenceRequest { EvidenceRequest { source_sha256: reference.source_sha256.clone() } }",
            false,
            1,
        );
        object_only.symbol_type = Some(crate::domain::SymbolType::Function);
        object_only.origins.push(super::super::CandidateOrigin {
            key: type_origin,
            parent_key: type_parent.key(),
            cue: Some("RetrievalReference".into()),
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        });

        let mut call_parent = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "fn verify_references(reference) {\n    checked_reference(reference);\n}\n",
            false,
            2,
        );
        call_parent.symbol_type = Some(crate::domain::SymbolType::Function);
        let call_origin = super::super::cue_line_key(&call_parent, "checked_reference")
            .expect("call site is checked source evidence");
        let mut behavior = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "async fn checked_reference(reference: &RetrievalReference) { if !path_in_scope(&reference.relative_path) { return Err(scope_denied()); } }",
            false,
            3,
        );
        behavior.symbol_type = Some(crate::domain::SymbolType::Function);
        behavior.origins.push(super::super::CandidateOrigin {
            key: call_origin,
            parent_key: call_parent.key(),
            cue: Some("checked_reference".into()),
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        });

        let candidates = vec![
            type_parent,
            object_only.clone(),
            call_parent,
            behavior.clone(),
        ];
        assert!(candidate_matches_entry(&object_only, &entry));
        assert!(
            !candidate_witnesses_entry(&object_only, &entry, &candidates),
            "shared object nouns alone do not establish the requested behavior"
        );
        assert!(candidate_witnesses_entry(&behavior, &entry, &candidates));

        let mut separated = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "fn reauthorize() {}\nfn inspect(reference: &RetrievalReference) {}\n",
            true,
            4,
        );
        separated.symbol_type = Some(crate::domain::SymbolType::Function);
        let candidates = vec![separated.clone()];
        assert!(candidate_matches_entry(&separated, &entry));
        assert!(
            !candidate_witnesses_entry(&separated, &entry, &candidates),
            "purpose and object terms on unrelated source lines do not make a witness"
        );
    }

    #[test]
    fn related_support_prefers_core_function_metadata_over_a_smaller_type() {
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 60,
                target: None,
                target_origin: None,
            },
        ];
        let limits = RetrievalLimits {
            passages: 2,
            retained_bytes: 512,
            output_bytes: 1024,
            ..RetrievalLimits::default()
        };
        let focal = test_candidate(0, NeedRole::Focal, "focal source", true, 0);
        let origin = super::super::CandidateOrigin {
            key: focal.key().expect("test focal has byte coordinates"),
            parent_key: None,
            cue: None,
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        };
        let mut small_type = test_candidate(0, NeedRole::RelatedSupport, "type fields", false, 1);
        small_type.symbol_type = Some(crate::domain::SymbolType::Class);
        small_type.origins.push(origin.clone());
        let mut implementation = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "implementation checks a source digest",
            false,
            2,
        );
        implementation.symbol_type = Some(crate::domain::SymbolType::Function);
        implementation.origins.push(origin);

        let selected = select_candidates(&[focal, small_type, implementation], &entries, limits);

        assert_eq!(selected, [0, 2]);
    }

    #[test]
    fn compact_checked_origin_line_unlocks_its_target_without_full_parent() {
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 60,
                target: None,
                target_origin: None,
            },
        ];
        let limits = RetrievalLimits {
            passages: 3,
            retained_bytes: 128,
            output_bytes: 1024,
            ..RetrievalLimits::default()
        };
        let focal = test_candidate(0, NeedRole::Focal, "focal", true, 0);
        let mut parent = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "fn dispatch() {\n    checked_reference(service, request);\n}\n",
            false,
            1,
        );
        parent.symbol_type = Some(crate::domain::SymbolType::Function);
        let parent_key = parent.key().expect("parent has byte coordinates");
        let cue_key = super::super::cue_line_key(&parent, "checked_reference")
            .expect("the source cue is on a checked line");
        let mut target = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "checked_reference validates the active scope",
            false,
            2,
        );
        target.symbol_type = Some(crate::domain::SymbolType::Function);
        target.origins.push(super::super::CandidateOrigin {
            key: cue_key.clone(),
            parent_key: Some(parent_key),
            cue: Some("checked_reference".into()),
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        });

        let (candidates, added_bytes) =
            origin_witness_forms(vec![focal, parent, target], 128, &HashSet::new());
        let candidates = merge_contained_candidates(candidates);
        let compact_index = candidates
            .iter()
            .position(|candidate| candidate.origin_only)
            .expect("a compact origin witness was derived from the checked source line");
        let child_index = candidates
            .iter()
            .position(|candidate| !candidate.origins.is_empty())
            .expect("the dependent target remains in the pool");

        let selected = select_candidates(&candidates, &entries, limits);

        assert!(added_bytes > 0);
        assert_eq!(
            candidates[compact_index].evidence.content.trim(),
            "checked_reference(service, request);"
        );
        assert!(selected.contains(&compact_index));
        assert!(selected.contains(&child_index));
        assert_eq!(selected.len(), 3);
        assert!(
            !selected.iter().any(|index| {
                !candidates[*index].origin_only
                    && candidates[*index].evidence.relative_path
                        == candidates[compact_index].evidence.relative_path
                    && candidates[*index].evidence.content.len()
                        > candidates[compact_index].evidence.content.len()
            }),
            "the expanded parent is not needed when its checked mention closes the dependency"
        );
    }

    #[test]
    fn marginal_selector_covers_more_roles_than_equal_budget_rank_order() {
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::Qualification,
                anchor: None,
                priority: 60,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::Effect,
                anchor: None,
                priority: 60,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 50,
                target: None,
                target_origin: None,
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
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 50,
                target: None,
                target_origin: None,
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
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::Alternative,
                anchor: Some("current".into()),
                priority: 60,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 1,
                role: NeedRole::Focal,
                anchor: Some("legacy".into()),
                priority: 100,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 1,
                role: NeedRole::Alternative,
                anchor: Some("legacy".into()),
                priority: 60,
                target: None,
                target_origin: None,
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
            parent_key: None,
            cue: None,
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        });
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 60,
                target: None,
                target_origin: None,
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
            parent_key: None,
            cue: None,
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        });
        let entries = vec![
            NeedEntry {
                subject: 0,
                role: NeedRole::Focal,
                anchor: None,
                priority: 100,
                target: None,
                target_origin: None,
            },
            NeedEntry {
                subject: 0,
                role: NeedRole::RelatedSupport,
                anchor: None,
                priority: 60,
                target: None,
                target_origin: None,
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

    #[test]
    fn explicit_anchor_targets_do_not_close_on_unrelated_same_role_candidates() {
        let entry = NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: Some("checked_reference".into()),
            target: None,
            target_origin: None,
            priority: 60,
        };
        let unrelated = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "fn cached_source() {}",
            false,
            1,
        );
        let matching = test_candidate(
            0,
            NeedRole::RelatedSupport,
            "async fn checked_reference() {}",
            false,
            2,
        );

        assert!(!candidate_matches_entry(&unrelated, &entry));
        assert!(!candidate_witnesses_entry(
            &unrelated,
            &entry,
            &[unrelated.clone()]
        ));
        assert!(candidate_matches_entry(&matching, &entry));
        assert!(candidate_witnesses_entry(
            &matching,
            &entry,
            &[matching.clone()]
        ));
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
            symbol_type: None,
            outline_member_count: 0,
            cues: Vec::new(),
            origins: Vec::new(),
            origin_only: false,
            origin_parent: None,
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
