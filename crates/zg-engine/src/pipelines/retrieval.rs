//! Private intelligent retrieval orchestration over existing Core capabilities.

mod acquisition;
mod context;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::api::context::{
    ContextOptions,
    options::{ContextRoute, ContextRouteMode, GlobRule},
    result::{ContentRange, ContextItem},
};
use crate::api::evidence::{EvidenceItem, EvidenceReader, EvidenceRequest};
use crate::api::retrieval::{
    NeedRole, RetrievalAction, RetrievalExtent, RetrievalForm, RetrievalGap, RetrievalGapReason,
    RetrievalGroup, RetrievalLinkAuthority, RetrievalNeed, RetrievalObservationSummary,
    RetrievalRequest, RetrievalResult, RetrievalStatus, RetrievalStopReason, RetrievalUsage,
    RetrievalVerification, RetrievalVerificationStatus,
};
use crate::service::EngineService;

use self::acquisition::{
    AcquisitionProposal, AcquisitionReservation, AcquisitionWork, NeedEntry, ScheduleCapacity,
    choose_next, contains_phrase, interpret_need,
};

const MAX_PENDING_PROPOSALS: usize = 64;
const MAX_DERIVED_CUE_BYTES: usize = 256;

#[derive(Clone, Debug)]
pub(super) struct Candidate {
    pub(super) subject: usize,
    pub(super) roles: Vec<NeedRole>,
    pub(super) symbol_type: Option<crate::domain::SymbolType>,
    pub(super) outline_member_count: usize,
    pub(super) evidence: EvidenceItem,
    pub(super) direct: bool,
    pub(super) form: RetrievalForm,
    pub(super) order: usize,
    pub(super) unit_range: Option<ContentRange>,
    pub(super) cues: Vec<String>,
    pub(super) origins: Vec<CandidateOrigin>,
    /// A compact, checked source mention retained only to close a cue dependency.
    pub(super) origin_only: bool,
    /// The expanded candidate whose cue line this compact form preserves.
    pub(super) origin_parent: Option<CandidateKey>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct CandidateKey {
    pub(super) subject: usize,
    pub(super) relative_path: PathBuf,
    pub(super) source_sha256: String,
    pub(super) start_byte: usize,
    pub(super) end_byte: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct CandidateOrigin {
    /// Request-local need entry that admitted this acquisition edge.
    pub(super) entry: Option<usize>,
    /// Exact source interval of the cue mention that opened the target.
    pub(super) key: CandidateKey,
    /// Expanded candidate that originally contained the observed cue.
    pub(super) parent_key: Option<CandidateKey>,
    pub(super) cue: Option<String>,
    pub(super) role: NeedRole,
    pub(super) authority: RetrievalLinkAuthority,
}

impl Candidate {
    fn key(&self) -> Option<CandidateKey> {
        let (start_byte, end_byte) = offsets(&self.evidence.range)?;
        Some(CandidateKey {
            subject: self.subject,
            relative_path: self.evidence.relative_path.clone(),
            source_sha256: self.evidence.source_sha256.clone(),
            start_byte,
            end_byte,
        })
    }
}

#[derive(Clone, Default)]
struct RequestState {
    candidates: Vec<Candidate>,
    observations: Vec<RetrievalObservationSummary>,
    gaps: Vec<RetrievalGap>,
    seen_queries: HashSet<String>,
    seen_evidence: HashSet<(PathBuf, String, usize, usize)>,
    usage: RetrievalUsage,
    next_order: usize,
    subject_turns: HashMap<usize, usize>,
    entry_turns: HashMap<usize, usize>,
    closed_entries: HashSet<usize>,
    selected_frontier: Option<HashSet<CandidateKey>>,
    // Checked descendants may drive follow-up acquisition without delivery credit.
    acquisition_leads: HashSet<CandidateKey>,
    reserved_intermediate_bytes: usize,
    // Reused only while entries, candidates, and the seen-work ledgers are unchanged.
    context_state_cache: Option<(Vec<NeedEntry>, bool)>,
    #[cfg(test)]
    context_refresh_count: usize,
    #[cfg(test)]
    context_refresh_cache_hits: usize,
    #[cfg(test)]
    context_refresh_micros: u128,
    #[cfg(test)]
    context_state_cache_disabled: bool,
    stop: Option<RetrievalStopReason>,
    verifications: Vec<RetrievalVerification>,
    #[cfg(test)]
    query_dispatches: Vec<QueryDispatchReceipt>,
    #[cfg(test)]
    profile_stage_timing: bool,
}

#[cfg(test)]
#[derive(Clone)]
pub(super) struct QueryDispatchReceipt {
    pub(super) id: usize,
    pub(super) query: String,
    pub(super) direct: bool,
    pub(super) subject: usize,
    pub(super) entry: Option<usize>,
    pub(super) role: NeedRole,
    pub(super) hits_returned: usize,
    /// Hits passing path and coordinate gates before freshness verification.
    pub(super) verification_eligible_hit_keys: Vec<CandidateKey>,
    pub(super) candidate_keys_added: Vec<CandidateKey>,
    /// Existing keys whose roles, direct flag, or provenance changed.
    pub(super) candidate_keys_changed: Vec<CandidateKey>,
    pub(super) origins_added: Vec<(CandidateKey, CandidateOrigin)>,
    pub(super) evidence_requests: usize,
    pub(super) source_bytes_read: usize,
    pub(super) cached_source_reuses: usize,
    pub(super) elapsed_micros: u128,
    pub(super) core_route_request_micros: u128,
    pub(super) evidence_read_verify_micros: u128,
}

fn check_cancelled(request: &RetrievalRequest) -> crate::EngineResult<()> {
    if request
        .signal
        .as_ref()
        .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
    {
        return Err(crate::EngineError::cancelled(
            "retrieval request was cancelled",
        ));
    }
    Ok(())
}

// Candidate, seen-query, and seen-evidence mutation paths all call this helper.
fn invalidate_context_state(state: &mut RequestState) {
    state.context_state_cache = None;
}

fn refresh_context_state(
    request: &RetrievalRequest,
    root: &Path,
    entries: &[NeedEntry],
    state: &mut RequestState,
) -> bool {
    #[cfg(test)]
    let cache_enabled = !state.context_state_cache_disabled;
    #[cfg(not(test))]
    let cache_enabled = true;
    if cache_enabled
        && let Some((cached_entries, should_stop)) = state.context_state_cache.as_ref()
        && cached_entries == entries
    {
        #[cfg(test)]
        {
            state.context_refresh_cache_hits = state.context_refresh_cache_hits.saturating_add(1);
        }
        return *should_stop;
    }
    #[cfg(test)]
    let refresh_started = state.profile_stage_timing.then(std::time::Instant::now);
    #[cfg(test)]
    if state.profile_stage_timing {
        state.context_refresh_count = state.context_refresh_count.saturating_add(1);
    }
    let context_state = context::acquisition_context_state(request, root, entries, state);
    state.closed_entries = context_state.closed_entries;
    state.acquisition_leads = context_state.acquisition_leads;
    let has_nonfocal_entry = entries.iter().any(|entry| entry.role != NeedRole::Focal);
    state.selected_frontier = has_nonfocal_entry.then_some(context_state.selected_frontier);
    let all_requested_entries_closed = has_nonfocal_entry
        && entries.iter().enumerate().all(|(index, entry)| {
            entry.role == NeedRole::Focal || state.closed_entries.contains(&index)
        });
    let should_stop = all_requested_entries_closed && !has_pending_structural_read(state);
    state.context_state_cache = Some((entries.to_vec(), should_stop));
    #[cfg(test)]
    if let Some(started) = refresh_started {
        state.context_refresh_micros = state
            .context_refresh_micros
            .saturating_add(started.elapsed().as_micros());
    }
    should_stop
}

fn has_pending_structural_read(state: &RequestState) -> bool {
    let Some(frontier) = state.selected_frontier.as_ref() else {
        return false;
    };
    let mut first_focal = HashSet::new();
    state.candidates.iter().any(|candidate| {
        if candidate.key().is_none_or(|key| !frontier.contains(&key)) {
            return false;
        }
        let direct_focal_seed = candidate.direct && candidate.roles.contains(&NeedRole::Focal);
        let has_specific_direct_child =
            direct_focal_seed && has_more_specific_direct_candidate(candidate, &state.candidates);
        if should_skip_duplicate_focal_unit(
            candidate,
            direct_focal_seed,
            has_specific_direct_child,
            &mut first_focal,
        ) {
            return false;
        }
        let Some(unit_range) = candidate.unit_range.as_ref() else {
            return false;
        };
        if offsets(unit_range) == offsets(&candidate.evidence.range) {
            return false;
        }
        let Some(read) = evidence_request_for_range(
            &candidate.evidence,
            unit_range,
            &candidate.evidence.project,
        ) else {
            return false;
        };
        !state.seen_evidence.contains(&evidence_key(&read))
    })
}

fn should_skip_duplicate_focal_unit(
    candidate: &Candidate,
    direct_focal_seed: bool,
    has_specific_direct_child: bool,
    first_focal: &mut HashSet<usize>,
) -> bool {
    direct_focal_seed && !has_specific_direct_child && !first_focal.insert(candidate.subject)
}

// This is the orchestration boundary for one request and keeps its phases in order.
#[allow(clippy::too_many_lines)]
pub(crate) async fn run(
    service: &EngineService,
    request: RetrievalRequest,
) -> crate::EngineResult<RetrievalResult> {
    let started = std::time::Instant::now();
    request.validate()?;
    check_cancelled(&request)?;
    let root = request
        .root
        .canonicalize()
        .map_err(|error| crate::EngineError::from_io("resolve retrieval workspace root", &error))?;
    if !root.is_dir() {
        return Err(crate::EngineError::invalid_argument(
            "retrieval workspace root is not a directory",
        ));
    }
    let mut reader = EvidenceReader::with_limits(
        &root,
        request.limits.evidence_requests,
        request.limits.source_files,
        request.limits.source_bytes,
    )
    .map_err(|error| crate::EngineError::invalid_argument(error.to_string()))?;
    let mut state = RequestState::default();

    check_cancelled(&request)?;
    match &request.action {
        RetrievalAction::Discover { need } => {
            Box::pin(run_discovery(
                service,
                &request,
                &root,
                need,
                &mut reader,
                &mut state,
            ))
            .await?;
        }
        RetrievalAction::Follow { reference, need } => {
            check_cancelled(&request)?;
            let reference =
                checked_reference(service, &request, &root, reference, &mut state.usage).await?;
            state.usage.actions = 1;
            let usable = match reader.read_with_cancellation(
                &reference_request(&root, &reference),
                request.signal.as_ref(),
            )? {
                Ok(evidence) => {
                    let order = state.next_order;
                    retain_candidate(
                        &request,
                        &mut state,
                        Candidate {
                            subject: 0,
                            roles: vec![NeedRole::Focal],
                            symbol_type: None,
                            outline_member_count: 0,
                            cues: expansion_cues(&evidence.relative_path, &evidence.content),
                            origins: Vec::new(),
                            origin_only: false,
                            origin_parent: None,
                            evidence,
                            direct: true,
                            form: RetrievalForm::Compact,
                            order,
                            unit_range: None,
                        },
                    )
                }
                Err(gap) => {
                    state.gaps.push(map_evidence_gap(None, gap.code));
                    state.stop = Some(if is_evidence_limit(gap.code) {
                        RetrievalStopReason::EvidenceLimit
                    } else {
                        RetrievalStopReason::NoUsefulAction
                    });
                    false
                }
            };
            check_cancelled(&request)?;
            if usable && let Some(need) = need {
                Box::pin(run_discovery(
                    service,
                    &request,
                    &root,
                    need,
                    &mut reader,
                    &mut state,
                ))
                .await?;
            }
        }
        RetrievalAction::Inspect { reference, extent } => {
            let reference =
                checked_reference(service, &request, &root, reference, &mut state.usage).await?;
            Box::pin(inspect_reference(
                service,
                &request,
                &root,
                &reference,
                *extent,
                &mut reader,
                &mut state,
            ))
            .await?;
        }
        RetrievalAction::Verify {
            references,
            asserted_material,
        } => {
            let mut result = verify_references(
                service,
                &request,
                &root,
                references,
                asserted_material,
                &mut reader,
                state,
            )
            .await?;
            result.usage.elapsed_micros =
                u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            return ensure_output_budget(result, request.limits.output_bytes);
        }
    }

    state.usage.evidence = reader.usage();
    check_cancelled(&request)?;
    let entries = match &request.action {
        RetrievalAction::Discover { need }
        | RetrievalAction::Follow {
            need: Some(need), ..
        } => interpret_need(need),
        RetrievalAction::Inspect { .. }
        | RetrievalAction::Verify { .. }
        | RetrievalAction::Follow { need: None, .. } => vec![NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            target: None,
            target_origin: None,
            priority: 100,
        }],
    };
    let mut result = context::build_result(&request, &root, &entries, state);
    result.usage.elapsed_micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    ensure_output_budget(result, request.limits.output_bytes)
}

fn ensure_output_budget(
    result: RetrievalResult,
    max_bytes: usize,
) -> crate::EngineResult<RetrievalResult> {
    if result.usage.output_bytes > max_bytes {
        return Err(crate::EngineError::resource_busy(
            "the mandatory retrieval result does not fit the requested output budget",
        ));
    }
    Ok(result)
}

// Keep the request-wide fairness, dispatch, and budget loop linear in one place.
#[allow(clippy::too_many_lines)]
async fn run_discovery(
    service: &EngineService,
    request: &RetrievalRequest,
    root: &Path,
    need: &RetrievalNeed,
    reader: &mut EvidenceReader,
    state: &mut RequestState,
) -> crate::EngineResult<()> {
    check_cancelled(request)?;
    let entries = interpret_need(need);
    #[cfg(test)]
    {
        state.profile_stage_timing = std::env::var_os("ZG_RAG_PROFILE_STAGES").is_some();
        state.context_state_cache_disabled =
            std::env::var_os("ZG_RAG_DISABLE_CONTEXT_STATE_CACHE").is_some();
    }
    let focal_entries = entries
        .iter()
        .filter(|entry| entry.role == NeedRole::Focal)
        .cloned()
        .collect::<Vec<_>>();
    for (position, entry) in focal_entries.iter().enumerate() {
        check_cancelled(request)?;
        if state.usage.actions >= request.limits.actions {
            state.stop = Some(RetrievalStopReason::ActionLimit);
            break;
        }
        let query = query_for(need, entry.anchor.as_deref().or(entry.target.as_deref()));
        if state.seen_queries.insert(query.clone()) {
            invalidate_context_state(state);
            *state.subject_turns.entry(entry.subject).or_default() += 1;
            for (served_entry, need_entry) in entries.iter().enumerate() {
                if need_entry.subject == entry.subject {
                    *state.entry_turns.entry(served_entry).or_default() += 1;
                }
            }
            let remaining_primary = focal_entries.len().saturating_sub(position + 1);
            let protected = (remaining_primary > 0).then_some(AcquisitionReservation {
                actions: 0,
                evidence_requests: remaining_primary,
                intermediate_bytes: remaining_primary.saturating_mul(4),
            });
            state.reserved_intermediate_bytes =
                protected.map_or(0, |reservation| reservation.intermediate_bytes);
            Box::pin(search_and_acquire(
                service,
                request,
                root,
                &entries,
                &query,
                entry.subject,
                NeedRole::Focal,
                None,
                None,
                true,
                reader,
                state,
                protected,
            ))
            .await?;
            state.reserved_intermediate_bytes = 0;
            let has_direct_focal = state.candidates.iter().any(|candidate| {
                candidate.subject == entry.subject
                    && candidate.direct
                    && candidate.roles.contains(&NeedRole::Focal)
            });
            if let Some(anchor_query) =
                focal_anchor_fallback_query(&query, entry.anchor.as_deref(), has_direct_focal)
            {
                if state.usage.actions >= request.limits.actions {
                    state.stop = Some(RetrievalStopReason::ActionLimit);
                } else if state.seen_queries.insert(anchor_query.to_owned()) {
                    invalidate_context_state(state);
                    *state.subject_turns.entry(entry.subject).or_default() += 1;
                    for (served_entry, need_entry) in entries.iter().enumerate() {
                        if need_entry.subject == entry.subject {
                            *state.entry_turns.entry(served_entry).or_default() += 1;
                        }
                    }
                    state.reserved_intermediate_bytes =
                        protected.map_or(0, |reservation| reservation.intermediate_bytes);
                    Box::pin(search_and_acquire(
                        service,
                        request,
                        root,
                        &entries,
                        anchor_query,
                        entry.subject,
                        NeedRole::Focal,
                        None,
                        None,
                        true,
                        reader,
                        state,
                        protected,
                    ))
                    .await?;
                    state.reserved_intermediate_bytes = 0;
                }
            }
        }
    }

    loop {
        check_cancelled(request)?;
        if state.stop.is_some() {
            break;
        }
        if state.usage.actions >= request.limits.actions {
            state.stop = Some(RetrievalStopReason::ActionLimit);
            break;
        }
        if refresh_context_state(request, root, &entries, state) {
            state.stop = Some(RetrievalStopReason::NoUsefulAction);
            break;
        }
        let mut proposals =
            proposals_for(need, &entries, &state.candidates, &state.entry_turns, state);
        let evidence_usage = reader.usage();
        let capacity = ScheduleCapacity {
            actions: request.limits.actions.saturating_sub(state.usage.actions),
            evidence_requests: request
                .limits
                .evidence_requests
                .saturating_sub(evidence_usage.requests),
            intermediate_bytes: request
                .limits
                .intermediate_bytes
                .saturating_sub(state.usage.intermediate_bytes)
                .saturating_sub(state.reserved_intermediate_bytes),
        };
        let Some(choice) = choose_next(
            &mut proposals,
            &state.subject_turns,
            &state.entry_turns,
            capacity,
        ) else {
            if proposals.is_empty() {
                state.stop = Some(RetrievalStopReason::NoUsefulAction);
                break;
            }
            state.stop = Some(if capacity.actions == 0 {
                RetrievalStopReason::ActionLimit
            } else {
                RetrievalStopReason::EvidenceLimit
            });
            state.gaps.push(RetrievalGap {
                subject: Some(need.original.clone()),
                reason: RetrievalGapReason::ResourceLimit,
                detail: "remaining work cannot reserve its direct check and minimum honest context"
                    .into(),
            });
            break;
        };
        check_cancelled(request)?;
        let proposal = choice.proposal;
        *state.subject_turns.entry(proposal.subject).or_default() += 1;
        for entry_index in &proposal.served_entries {
            *state.entry_turns.entry(*entry_index).or_default() += 1;
        }
        let entry_index = proposal.entry;
        let origin = proposal.origin;
        match proposal.work {
            AcquisitionWork::Read(evidence_request) => {
                state.usage.actions = state.usage.actions.saturating_add(1);
                let key = evidence_key(&evidence_request);
                if state.seen_evidence.insert(key) {
                    invalidate_context_state(state);
                }
                match reader.read_with_cancellation(&evidence_request, request.signal.as_ref())? {
                    Ok(evidence) => {
                        let roles = roles_for_checked_evidence(
                            &entries,
                            proposal.subject,
                            proposal.role,
                            &evidence.content,
                            origin.as_ref(),
                            &state.candidates,
                        );
                        let roles =
                            roles_distinct_from_focal(proposal.subject, &evidence, roles, state);
                        if roles.is_empty() {
                            continue;
                        }
                        if !retain_candidate(
                            request,
                            state,
                            Candidate {
                                subject: proposal.subject,
                                roles: roles.clone(),
                                symbol_type: None,
                                outline_member_count: 0,
                                cues: expansion_cues(&evidence.relative_path, &evidence.content),
                                origins: adjusted_origins(origin.clone(), &roles),
                                origin_only: false,
                                origin_parent: None,
                                evidence,
                                direct: false,
                                form: RetrievalForm::Expanded,
                                order: state.next_order,
                                unit_range: None,
                            },
                        ) {
                            break;
                        }
                    }
                    Err(gap) => {
                        state
                            .gaps
                            .push(map_evidence_gap(Some(&need.original), gap.code));
                        if gap.code == crate::api::evidence::EvidenceGapCode::RequestBudgetExceeded
                            || gap.code
                                == crate::api::evidence::EvidenceGapCode::SourceBudgetExceeded
                        {
                            state.stop = Some(RetrievalStopReason::EvidenceLimit);
                            break;
                        }
                    }
                }
            }
            AcquisitionWork::Search { query } => {
                if state.seen_queries.insert(query.clone()) {
                    invalidate_context_state(state);
                }
                state.reserved_intermediate_bytes = choice
                    .protected_direct
                    .map_or(0, |reservation| reservation.intermediate_bytes);
                Box::pin(search_and_acquire(
                    service,
                    request,
                    root,
                    &entries,
                    &query,
                    proposal.subject,
                    proposal.role,
                    entry_index,
                    origin,
                    false,
                    reader,
                    state,
                    choice.protected_direct,
                ))
                .await?;
                state.reserved_intermediate_bytes = 0;
            }
        }
    }
    Ok(())
}

// Structural and source-derived proposals share one deterministic bounded queue.
#[allow(clippy::too_many_lines)]
fn proposals_for(
    need: &RetrievalNeed,
    entries: &[NeedEntry],
    candidates: &[Candidate],
    entry_turns: &HashMap<usize, usize>,
    state: &RequestState,
) -> Vec<AcquisitionProposal> {
    let mut proposals = Vec::new();
    let mut order = state.usage.actions;
    let mut first_focal = HashSet::new();
    let mut proposed_queries = HashSet::new();
    let mut proposed_evidence = HashSet::new();
    let mut projected_turns = entry_turns.clone();
    let original = need.original.to_ascii_lowercase();
    let mut cue_relevance = HashMap::new();
    let mut cue_owners = HashMap::<String, HashSet<CandidateKey>>::new();
    for candidate in candidates {
        let Some(key) = candidate.key() else {
            continue;
        };
        for cue in candidate.cues.iter().collect::<HashSet<_>>() {
            cue_relevance
                .entry(cue.clone())
                .or_insert_with(|| source_cue_relevance(&original, cue));
            cue_owners
                .entry(cue.clone())
                .or_default()
                .insert(key.clone());
        }
    }
    let cue_frequency = cue_owners
        .into_iter()
        .map(|(cue, owners)| (cue, owners.len()))
        .collect::<HashMap<_, _>>();
    for candidate in candidates {
        if state.selected_frontier.as_ref().is_some_and(|frontier| {
            candidate.key().is_none_or(|key| {
                !frontier.contains(&key) && !state.acquisition_leads.contains(&key)
            })
        }) {
            continue;
        }
        let direct_focal_seed = candidate.direct && candidate.roles.contains(&NeedRole::Focal);
        let has_specific_direct_child =
            direct_focal_seed && has_more_specific_direct_candidate(candidate, candidates);
        let skip_duplicate_focal_unit = should_skip_duplicate_focal_unit(
            candidate,
            direct_focal_seed,
            has_specific_direct_child,
            &mut first_focal,
        );
        let open_entries = entries
            .iter()
            .enumerate()
            .filter(|(index, entry)| {
                entry.subject == candidate.subject
                    && entry.role != NeedRole::Focal
                    && !state.closed_entries.contains(index)
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let matching_entries = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                entry.subject == candidate.subject && entry.role != NeedRole::Focal
            })
            .map(|(index, _)| index)
            .filter(|index| {
                if direct_focal_seed {
                    context::candidate_matches_target(candidate, &entries[*index])
                } else {
                    context::candidate_matches_entry(candidate, &entries[*index])
                        || candidate_has_entry_lineage(
                            candidate,
                            *index,
                            &entries[*index],
                            &state.candidates,
                        )
                }
            })
            .collect::<Vec<_>>();
        let eligible_entries = matching_entries
            .iter()
            .copied()
            .filter(|index| !state.closed_entries.contains(index))
            .collect::<Vec<_>>();
        let eligible_search_entries = eligible_entries
            .iter()
            .copied()
            .filter(|index| {
                entries[*index].role != NeedRole::Qualification || entries[*index].target.is_some()
            })
            .collect::<Vec<_>>();
        let reopenable_search_entries = matching_entries
            .iter()
            .copied()
            .filter(|index| state.closed_entries.contains(index))
            .filter(|index| {
                entries[*index].role != NeedRole::Qualification || entries[*index].target.is_some()
            })
            .filter(|_| {
                candidate
                    .cues
                    .iter()
                    .any(|cue| cue_relevance.get(cue).copied().unwrap_or_default() > 0)
            })
            .collect::<Vec<_>>();
        let mut cue_entries = if direct_focal_seed {
            eligible_entries.clone()
        } else {
            eligible_search_entries.clone()
        };
        cue_entries.extend(reopenable_search_entries);
        let has_requested_complement = !eligible_entries.is_empty();
        let has_search_complement = !cue_entries.is_empty();
        let needs_structural_expansion = candidate
            .unit_range
            .as_ref()
            .is_some_and(|unit_range| offsets(unit_range) != offsets(&candidate.evidence.range));
        if !has_requested_complement && !needs_structural_expansion && !has_search_complement {
            continue;
        }
        if !skip_duplicate_focal_unit
            && let Some(unit_range) = &candidate.unit_range
            && let Some(request) = evidence_request_for_range(
                &candidate.evidence,
                unit_range,
                &candidate.evidence.project,
            )
        {
            let key = evidence_key(&request);
            if !state.seen_evidence.contains(&key) && proposed_evidence.insert(key) {
                let entry_index =
                    least_served_eligible_entry(entries, &open_entries, &projected_turns);
                let (role, priority) = entry_index.map_or((NeedRole::RelatedSupport, 0), |index| {
                    *projected_turns.entry(index).or_default() += 1;
                    (entries[index].role, entries[index].priority)
                });
                let served_entries = entry_index.into_iter().collect();
                proposals.push(AcquisitionProposal {
                    subject: candidate.subject,
                    role,
                    entry: entry_index,
                    served_entries,
                    work: AcquisitionWork::Read(request),
                    origin: candidate.key().map(|key| CandidateOrigin {
                        entry: entry_index,
                        key,
                        parent_key: None,
                        cue: None,
                        role,
                        authority: RetrievalLinkAuthority::SameRevisionContext,
                    }),
                    priority,
                    cue_relevance: 0,
                    cue_frequency: 0,
                    order,
                });
                order += 1;
                if proposals.len() >= MAX_PENDING_PROPOSALS {
                    return proposals;
                }
            }
        }
        if has_specific_direct_child || !has_search_complement {
            continue;
        }
        let mut candidate_cues = candidate.cues.iter().enumerate().collect::<Vec<_>>();
        candidate_cues.sort_by(|(left_order, left), (right_order, right)| {
            let left_relevance = cue_relevance.get(*left).copied().unwrap_or_default();
            let right_relevance = cue_relevance.get(*right).copied().unwrap_or_default();
            right_relevance
                .cmp(&left_relevance)
                .then_with(|| {
                    if left_relevance > 0 {
                        cue_frequency
                            .get(*left)
                            .copied()
                            .unwrap_or_default()
                            .cmp(&cue_frequency.get(*right).copied().unwrap_or_default())
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then_with(|| left_order.cmp(right_order))
        });
        let mut eligible_cues = Vec::new();
        for (_, identifier) in candidate_cues {
            let cue_relevance = cue_relevance.get(identifier).copied().unwrap_or_default();
            let normalized = identifier.to_ascii_lowercase();
            if (skip_duplicate_focal_unit && cue_relevance == 0)
                || need.anchors.iter().any(|anchor| anchor == identifier)
                || contains_phrase(&original, &normalized)
                || state
                    .seen_queries
                    .iter()
                    .chain(&proposed_queries)
                    .any(|query| contains_phrase(&query.to_ascii_lowercase(), &normalized))
            {
                continue;
            }
            let mut ordered_entries = cue_entries
                .iter()
                .copied()
                .filter(|index| !state.closed_entries.contains(index) || cue_relevance > 0)
                .filter(|index| {
                    entries[*index].anchor.is_some()
                        || entries[*index].target.is_some()
                        || cue_relevance > 0
                })
                .collect::<Vec<_>>();
            ordered_entries.sort_by_key(|index| {
                (
                    projected_turns.get(index).copied().unwrap_or_default(),
                    *index,
                )
            });
            let Some((entry_index, query)) = ordered_entries.into_iter().find_map(|index| {
                let query = identifier.clone();
                (!state.seen_queries.contains(&query) && !proposed_queries.contains(&query))
                    .then_some((index, query))
            }) else {
                continue;
            };
            if eligible_cues.len() >= 2 {
                break;
            }
            proposed_queries.insert(query.clone());
            *projected_turns.entry(entry_index).or_default() += 1;
            eligible_cues.push((identifier, cue_relevance, entry_index, query));
        }
        for (identifier, cue_relevance, entry_index, query) in eligible_cues {
            if proposals.len() >= MAX_PENDING_PROPOSALS {
                return proposals;
            }
            let role = entries[entry_index].role;
            let priority = entries[entry_index].priority;
            let served_entries = vec![entry_index];
            proposals.push(AcquisitionProposal {
                subject: candidate.subject,
                role,
                entry: Some(entry_index),
                served_entries,
                work: AcquisitionWork::Search { query },
                origin: candidate.key().map(|parent_key| {
                    let key =
                        cue_line_key(candidate, identifier).unwrap_or_else(|| parent_key.clone());
                    CandidateOrigin {
                        entry: Some(entry_index),
                        key,
                        parent_key: Some(parent_key),
                        cue: Some(identifier.clone()),
                        role,
                        authority: RetrievalLinkAuthority::CheckedSourceCue,
                    }
                }),
                priority,
                cue_relevance,
                cue_frequency: cue_frequency.get(identifier).copied().unwrap_or_default(),
                order,
            });
            order += 1;
        }
    }
    proposals
}

fn has_more_specific_direct_candidate(candidate: &Candidate, candidates: &[Candidate]) -> bool {
    let candidate_extent = candidate
        .unit_range
        .as_ref()
        .and_then(offsets)
        .or_else(|| offsets(&candidate.evidence.range));
    let Some((start, end)) = candidate_extent else {
        return false;
    };
    candidates.iter().any(|other| {
        if !other.direct
            || other.subject != candidate.subject
            || other.evidence.relative_path != candidate.evidence.relative_path
            || other.evidence.source_sha256 != candidate.evidence.source_sha256
            || other.key() == candidate.key()
        {
            return false;
        }
        offsets(&other.evidence.range).is_some_and(|(other_start, other_end)| {
            start <= other_start && other_end <= end && (start, end) != (other_start, other_end)
        })
    })
}

fn candidate_has_entry_lineage(
    candidate: &Candidate,
    entry_index: usize,
    entry: &NeedEntry,
    candidates: &[Candidate],
) -> bool {
    candidate.subject == entry.subject
        && candidate.roles.contains(&entry.role)
        && candidate.origins.iter().any(|origin| {
            origin.entry == Some(entry_index)
                && origin.role == entry.role
                && origin.authority == RetrievalLinkAuthority::CheckedSourceCue
                && origin.parent_key.as_ref().is_some_and(|parent_key| {
                    candidates
                        .iter()
                        .any(|parent| parent.key().as_ref() == Some(parent_key))
                })
        })
}

fn source_cue_relevance(original: &str, cue: &str) -> u8 {
    let mut parts = HashSet::new();
    let mut part = String::new();
    let mut previous_lower_or_digit = false;
    for character in cue.chars() {
        if !character.is_ascii_alphanumeric() {
            if !part.is_empty() {
                parts.insert(std::mem::take(&mut part));
            }
            previous_lower_or_digit = false;
            continue;
        }
        if character.is_ascii_uppercase() && previous_lower_or_digit && !part.is_empty() {
            parts.insert(std::mem::take(&mut part));
        }
        part.push(character.to_ascii_lowercase());
        previous_lower_or_digit = character.is_ascii_lowercase() || character.is_ascii_digit();
    }
    if !part.is_empty() {
        parts.insert(part);
    }
    let informative = parts
        .into_iter()
        .filter(|part| part.len() >= 3)
        .collect::<Vec<_>>();
    if informative.is_empty() {
        return 0;
    }
    let matched = informative
        .iter()
        .filter(|part| contains_phrase(original, part))
        .count();
    u8::try_from(matched.saturating_mul(100) / informative.len()).unwrap_or(u8::MAX)
}

fn direct_target_relevant(
    target: &str,
    content: &str,
    symbol_type: Option<crate::domain::SymbolType>,
    requires_symbol: bool,
) -> bool {
    direct_target_overlap(target, content) >= 2 && (!requires_symbol || symbol_type.is_some())
}

fn direct_target_seed_relevant(
    targets: &[&str],
    content: &str,
    symbol_type: Option<crate::domain::SymbolType>,
    requires_symbol: bool,
) -> bool {
    targets.iter().any(|target| {
        direct_target_overlap(target, content) > 0 && (!requires_symbol || symbol_type.is_some())
    })
}

fn direct_target_overlap(target: &str, content: &str) -> usize {
    let target_terms = retrieval_terms(target);
    let content_terms = retrieval_terms(content);
    target_terms.intersection(&content_terms).count()
}

fn retrieval_terms(input: &str) -> HashSet<String> {
    const STOP_WORDS: &[&str] = &[
        "a", "an", "and", "are", "as", "be", "can", "could", "did", "do", "does", "for", "from",
        "had", "has", "have", "how", "in", "into", "is", "it", "may", "might", "must", "of", "on",
        "or", "should", "the", "this", "that", "to", "was", "were", "what", "when", "which", "who",
        "will", "with", "would",
    ];
    let mut terms = HashSet::new();
    let mut part = String::new();
    let mut previous_lower_or_digit = false;
    for character in input.chars() {
        if !character.is_ascii_alphanumeric() {
            if !part.is_empty() {
                insert_retrieval_term(&mut terms, std::mem::take(&mut part), STOP_WORDS);
            }
            previous_lower_or_digit = false;
            continue;
        }
        if character.is_ascii_uppercase() && previous_lower_or_digit && !part.is_empty() {
            insert_retrieval_term(&mut terms, std::mem::take(&mut part), STOP_WORDS);
        }
        part.push(character.to_ascii_lowercase());
        previous_lower_or_digit = character.is_ascii_lowercase() || character.is_ascii_digit();
    }
    if !part.is_empty() {
        insert_retrieval_term(&mut terms, part, STOP_WORDS);
    }
    terms
}

fn insert_retrieval_term(terms: &mut HashSet<String>, mut term: String, stop_words: &[&str]) {
    if term.ends_with("ies") && term.len() > 4 {
        term.truncate(term.len() - 3);
        term.push('y');
    } else if term.ends_with("ed") && term.len() > 4 {
        term.truncate(term.len() - 2);
    } else if term.ends_with('s') && term.len() > 4 {
        term.pop();
    }
    if term.len() >= 3 && !stop_words.contains(&term.as_str()) {
        terms.insert(term);
    }
}

fn least_served_eligible_entry(
    entries: &[NeedEntry],
    eligible_entries: &[usize],
    turns: &HashMap<usize, usize>,
) -> Option<usize> {
    eligible_entries
        .iter()
        .copied()
        .filter_map(|index| entries.get(index).map(|entry| (index, entry)))
        .min_by(|(left_index, left), (right_index, right)| {
            right
                .priority
                .cmp(&left.priority)
                .then_with(|| {
                    turns
                        .get(left_index)
                        .copied()
                        .unwrap_or_default()
                        .cmp(&turns.get(right_index).copied().unwrap_or_default())
                })
                .then_with(|| left_index.cmp(right_index))
        })
        .map(|(index, _)| index)
}

async fn source_derived_context(
    service: &EngineService,
    mut options: ContextOptions,
) -> crate::EngineResult<Option<(crate::api::context::ContextResult, Vec<ContextRouteMode>)>> {
    let required = crate::authorization::query_authorizations(&options)?;
    let requires_remote_query_consent = required.iter().any(|target| target.query_text);
    if !requires_remote_query_consent {
        let observed_routes = if options.query.is_some() {
            vec![ContextRouteMode::Fts, ContextRouteMode::Vector]
        } else {
            options.routes.iter().map(|route| route.mode).collect()
        };
        return Ok(Some((service.context(options).await?, observed_routes)));
    }
    if required.iter().any(|target| target.workspace_content) {
        return Ok(None);
    }
    let fts_query = options.query.clone().or_else(|| {
        options
            .routes
            .iter()
            .find(|route| route.mode == ContextRouteMode::Fts)
            .map(|route| route.query.clone())
    });
    let Some(fts_query) = fts_query else {
        return Ok(None);
    };
    options.query = None;
    options.queries.clear();
    options.routes = vec![ContextRoute {
        mode: ContextRouteMode::Fts,
        query: fts_query,
    }];
    options.fuse = false;
    options.allow_remote = false;
    options.authorized_remote.clear();
    options.authorization_model = None;
    Ok(Some((
        service.context(options).await?,
        vec![ContextRouteMode::Fts],
    )))
}

// This function verifies and records each candidate before advancing the shared ledger.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn search_and_acquire(
    service: &EngineService,
    request: &RetrievalRequest,
    root: &Path,
    entries: &[NeedEntry],
    query: &str,
    subject: usize,
    role: NeedRole,
    _entry: Option<usize>,
    origin: Option<CandidateOrigin>,
    direct: bool,
    reader: &mut EvidenceReader,
    state: &mut RequestState,
    protected: Option<AcquisitionReservation>,
) -> crate::EngineResult<()> {
    check_cancelled(request)?;
    #[cfg(test)]
    let dispatch_started = state.profile_stage_timing.then(std::time::Instant::now);
    #[cfg(test)]
    let before_candidate_state = state
        .candidates
        .iter()
        .filter_map(|candidate| {
            Some((
                candidate.key()?,
                (
                    candidate.roles.clone(),
                    candidate.direct,
                    candidate.origins.clone(),
                ),
            ))
        })
        .collect::<HashMap<_, _>>();
    #[cfg(test)]
    let before_usage = reader.usage();
    #[cfg(test)]
    let before_candidates = state.usage.candidates;
    #[cfg(test)]
    let mut verification_eligible_hit_keys = Vec::<CandidateKey>::new();
    let allow_remote = source_query_remote_allowed(request, !direct);
    let authorized_remote = if direct {
        request.authorized_remote.as_slice()
    } else {
        &[]
    };
    let authorization_model = if direct {
        request.authorization_model.as_deref()
    } else {
        None
    };
    let hit_limit = if direct {
        request.limits.hits_per_action
    } else {
        let available = request
            .limits
            .evidence_requests
            .saturating_sub(reader.usage().requests)
            .saturating_sub(protected.map_or(0, |reservation| reservation.evidence_requests));
        request
            .limits
            .hits_per_action
            .min(available.saturating_add(1) / 2)
    };
    let options = context_options(
        root,
        query,
        &request.scope,
        hit_limit,
        &request.routes,
        request.refresh,
        allow_remote,
        authorized_remote,
        authorization_model,
    );
    let mut options = options;
    options.signal = request.signal.clone();
    #[cfg(test)]
    let core_route_started = state.profile_stage_timing.then(std::time::Instant::now);
    let (result, observed_routes) = if direct {
        (
            Box::pin(service.context(options)).await?,
            request.routes.clone(),
        )
    } else {
        let Some((result, observed_routes)) = source_derived_context(service, options).await?
        else {
            state.stop = Some(RetrievalStopReason::CapabilityUnavailable);
            state.gaps.push(RetrievalGap {
                subject: Some(query.to_owned()),
                reason: RetrievalGapReason::UnavailableRoute,
                detail:
                    "the source-derived probe has no local route and lacks separate remote consent"
                        .into(),
            });
            return Ok(());
        };
        if observed_routes != request.routes {
            state.gaps.push(RetrievalGap {
                subject: Some(query.to_owned()),
                reason: RetrievalGapReason::UnavailableRoute,
                detail: "remote vector consent does not extend to source-derived query text; continued with FTS".into(),
            });
        }
        (result, observed_routes)
    };
    #[cfg(test)]
    let core_route_request_micros =
        core_route_started.map_or(0, |started| started.elapsed().as_micros());
    check_cancelled(request)?;
    state.usage.actions = state.usage.actions.saturating_add(1);
    state.usage.queries = state.usage.queries.saturating_add(1);
    state
        .observations
        .push(observation_summary(&result, query, &observed_routes));
    let items = if result.group_results.is_empty() {
        result.items.clone()
    } else {
        result
            .group_results
            .iter()
            .flat_map(|group| group.items.iter().cloned())
            .collect()
    };
    state.usage.candidates = state.usage.candidates.saturating_add(items.len());
    #[cfg(test)]
    let mut evidence_read_verify_micros = 0_u128;
    let target_slots = entries
        .iter()
        .filter(|entry| entry.subject == subject && entry.role != NeedRole::Focal)
        .filter_map(|entry| entry.target.as_deref())
        .collect::<Vec<_>>();
    let coordinated_code_targets = target_slots.iter().any(|target| {
        let terms = retrieval_terms(target);
        terms.contains("source") || terms.contains("check")
    });
    let mut focal_delivered = false;
    for item in items {
        if direct
            && entries
                .iter()
                .find(|entry| entry.subject == subject && entry.role == NeedRole::Focal)
                .and_then(|entry| entry.anchor.as_deref())
                .is_some_and(|anchor| !context_item_matches_anchor(&item, anchor))
        {
            continue;
        }
        if direct
            && role == NeedRole::Focal
            && focal_delivered
            && !target_slots.is_empty()
            && !direct_target_seed_relevant(
                &target_slots,
                &item.content,
                context_item_symbol_type(&item),
                coordinated_code_targets,
            )
        {
            continue;
        }
        if !path_in_scope(&item.relative_path, &request.scope) {
            state.gaps.push(RetrievalGap {
                subject: Some(query.to_owned()),
                reason: RetrievalGapReason::OutOfScope,
                detail: "a discovery candidate was outside the effective path scope".into(),
            });
            continue;
        }
        let Some(evidence_request) = context_item_request(root, &item) else {
            state.gaps.push(RetrievalGap {
                subject: Some(query.to_owned()),
                reason: RetrievalGapReason::UnsupportedCoordinates,
                detail: "a discovery candidate lacked a verifiable source interval".into(),
            });
            continue;
        };
        let candidate_subject = subject;
        let key = evidence_key(&evidence_request);
        #[cfg(test)]
        {
            let observed_key = CandidateKey {
                subject: candidate_subject,
                relative_path: key.0.clone(),
                source_sha256: key.1.clone(),
                start_byte: key.2,
                end_byte: key.3,
            };
            if !verification_eligible_hit_keys.contains(&observed_key) {
                verification_eligible_hit_keys.push(observed_key);
            }
        }
        if state.seen_evidence.insert(key.clone()) {
            invalidate_context_state(state);
            let reserved = protected.map_or(0, |value| value.evidence_requests);
            if reader.usage().requests >= request.limits.evidence_requests.saturating_sub(reserved)
            {
                if reserved == 0 {
                    state.stop = Some(RetrievalStopReason::EvidenceLimit);
                }
                state.gaps.push(RetrievalGap {
                    subject: Some(query.to_owned()),
                    reason: RetrievalGapReason::ResourceLimit,
                    detail: if reserved == 0 {
                        "request-local source verification allowance is exhausted".into()
                    } else {
                        "candidate checks stopped to preserve a scheduled direct evidence check"
                            .into()
                    },
                });
                break;
            }
            #[cfg(test)]
            let evidence_read_started = state.profile_stage_timing.then(std::time::Instant::now);
            let evidence_read =
                reader.read_with_cancellation(&evidence_request, request.signal.as_ref())?;
            #[cfg(test)]
            {
                evidence_read_verify_micros = evidence_read_verify_micros.saturating_add(
                    evidence_read_started.map_or(0, |started| started.elapsed().as_micros()),
                );
            }
            match evidence_read {
                Ok(evidence) if evidence.content == item.content => {
                    let roles = roles_for_checked_evidence(
                        entries,
                        candidate_subject,
                        role,
                        &evidence.content,
                        origin.as_ref(),
                        &state.candidates,
                    );
                    let roles =
                        roles_distinct_from_focal(candidate_subject, &evidence, roles, state);
                    if roles.is_empty() {
                        continue;
                    }
                    let has_nonfocal_role = roles.iter().any(|role| *role != NeedRole::Focal);
                    let origins = adjusted_origins(origin.clone(), &roles);
                    let retained = retain_candidate(
                        request,
                        state,
                        Candidate {
                            subject: candidate_subject,
                            roles,
                            symbol_type: context_item_symbol_type(&item),
                            outline_member_count: context_item_outline_member_count(&item),
                            cues: expansion_cues(&evidence.relative_path, &evidence.content),
                            origins,
                            origin_only: false,
                            origin_parent: None,
                            evidence,
                            direct,
                            form: if offsets(&item.range) == offsets(&item.content_range) {
                                RetrievalForm::Expanded
                            } else {
                                RetrievalForm::Compact
                            },
                            order: state.next_order,
                            unit_range: Some(item.range.clone()),
                        },
                    );
                    if !retained {
                        break;
                    }
                    if has_nonfocal_role && refresh_context_state(request, root, entries, state) {
                        state.stop = Some(RetrievalStopReason::NoUsefulAction);
                        break;
                    }
                    if direct
                        && role == NeedRole::Focal
                        && context::has_delivered_focal_subject(
                            request, root, entries, state, subject,
                        )
                    {
                        // Keep checking the already bounded Core hit set. One focal
                        // witness does not make competing or complementary hits redundant.
                        focal_delivered = true;
                    }
                }
                Ok(_) => state.gaps.push(RetrievalGap {
                    subject: Some(query.to_owned()),
                    reason: RetrievalGapReason::StaleSource,
                    detail: "indexed content did not match the verified source interval".into(),
                }),
                Err(gap) => {
                    state.gaps.push(map_evidence_gap(Some(query), gap.code));
                    if is_evidence_limit(gap.code) {
                        state.stop = Some(RetrievalStopReason::EvidenceLimit);
                        break;
                    }
                }
            }
        } else if let Some(existing) = state.candidates.iter().find(|candidate| {
            candidate.evidence.relative_path == evidence_request.relative_path
                && candidate.evidence.source_sha256
                    == evidence_request.expected_sha256.to_ascii_lowercase()
                && offsets(&candidate.evidence.range)
                    == Some((evidence_request.start_byte, evidence_request.end_byte))
        }) {
            let evidence = existing.evidence.clone();
            let cues = existing.cues.clone();
            let roles = roles_for_checked_evidence(
                entries,
                candidate_subject,
                role,
                &evidence.content,
                origin.as_ref(),
                &state.candidates,
            );
            let roles = roles_distinct_from_focal(candidate_subject, &evidence, roles, state);
            if roles.is_empty() {
                continue;
            }
            let has_nonfocal_role = roles.iter().any(|role| *role != NeedRole::Focal);
            let origins = adjusted_origins(origin.clone(), &roles);
            let retained = retain_candidate(
                request,
                state,
                Candidate {
                    subject: candidate_subject,
                    roles,
                    symbol_type: existing.symbol_type,
                    outline_member_count: existing.outline_member_count,
                    cues,
                    origins,
                    origin_only: false,
                    origin_parent: None,
                    evidence,
                    direct,
                    form: if offsets(&item.range) == offsets(&item.content_range) {
                        RetrievalForm::Expanded
                    } else {
                        RetrievalForm::Compact
                    },
                    order: state.next_order,
                    unit_range: Some(item.range.clone()),
                },
            );
            if !retained {
                break;
            }
            if has_nonfocal_role && refresh_context_state(request, root, entries, state) {
                state.stop = Some(RetrievalStopReason::NoUsefulAction);
                break;
            }
            if direct
                && role == NeedRole::Focal
                && context::has_delivered_focal_subject(request, root, entries, state, subject)
            {
                focal_delivered = true;
                if target_slots.is_empty() {
                    break;
                }
            }
        }
    }
    #[cfg(test)]
    {
        let after_usage = reader.usage();
        let mut candidate_keys_added = Vec::new();
        let mut candidate_keys_changed = Vec::new();
        let mut origins_added = Vec::new();
        for candidate in &state.candidates {
            let Some(key) = candidate.key() else {
                continue;
            };
            let current_state = (
                candidate.roles.clone(),
                candidate.direct,
                candidate.origins.clone(),
            );
            match before_candidate_state.get(&key) {
                None if !candidate_keys_added.contains(&key) => {
                    candidate_keys_added.push(key.clone());
                }
                Some(before_state) if before_state != &current_state => {
                    if !candidate_keys_changed.contains(&key) {
                        candidate_keys_changed.push(key.clone());
                    }
                }
                _ => {}
            }
            for origin in &candidate.origins {
                let origin_key = (key.clone(), origin.clone());
                if !before_candidate_state
                    .get(&key)
                    .is_some_and(|before_state| before_state.2.contains(origin))
                    && !origins_added.contains(&origin_key)
                {
                    origins_added.push(origin_key);
                }
            }
        }
        state.query_dispatches.push(QueryDispatchReceipt {
            id: state.usage.queries,
            query: query.to_owned(),
            direct,
            subject,
            entry: _entry,
            role,
            hits_returned: state.usage.candidates.saturating_sub(before_candidates),
            verification_eligible_hit_keys,
            candidate_keys_added,
            candidate_keys_changed,
            origins_added,
            evidence_requests: after_usage.requests.saturating_sub(before_usage.requests),
            source_bytes_read: after_usage
                .source_bytes_read
                .saturating_sub(before_usage.source_bytes_read),
            cached_source_reuses: after_usage
                .cached_source_reuses
                .saturating_sub(before_usage.cached_source_reuses),
            elapsed_micros: dispatch_started.map_or(0, |started| started.elapsed().as_micros()),
            core_route_request_micros,
            evidence_read_verify_micros,
        });
    }
    Ok(())
}

fn roles_for_checked_evidence(
    entries: &[NeedEntry],
    subject: usize,
    proposed_role: NeedRole,
    _content: &str,
    _origin: Option<&CandidateOrigin>,
    _candidates: &[Candidate],
) -> Vec<NeedRole> {
    let primary = if proposed_role == NeedRole::Qualification {
        NeedRole::RelatedSupport
    } else {
        proposed_role
    };
    let mut roles = vec![primary];
    let alternative_subjects = entries
        .iter()
        .filter(|entry| entry.role == NeedRole::Alternative)
        .map(|entry| entry.subject)
        .collect::<HashSet<_>>();
    if proposed_role == NeedRole::Focal
        && alternative_subjects.len() >= 2
        && alternative_subjects.contains(&subject)
    {
        roles.push(NeedRole::Alternative);
    }
    roles
}

pub(in crate::pipelines::retrieval) fn qualification_cue_is_local_to_entry(
    content: &str,
    entry: &NeedEntry,
) -> bool {
    let lines = qualification_text_lines(content);
    let Some((purpose_terms, object_terms)) = entry
        .target
        .as_deref()
        .and_then(acquisition::target_aspects)
    else {
        let terms = entry
            .target
            .as_deref()
            .or(entry.anchor.as_deref())
            .map_or_else(HashSet::new, retrieval_terms);
        return lines.iter().any(|line| {
            ["if", "unless", "except", "when", "provided that"]
                .iter()
                .any(|cue| contains_phrase(&line.to_ascii_lowercase(), cue))
                && !terms.is_disjoint(&retrieval_terms(line))
        });
    };

    lines.iter().enumerate().any(|(index, line)| {
        if !["if", "unless", "except", "when", "provided that"]
            .iter()
            .any(|cue| contains_phrase(&line.to_ascii_lowercase(), cue))
        {
            return false;
        }
        let line_terms = retrieval_terms(line);
        if object_terms.is_disjoint(&line_terms) {
            return false;
        }
        let start = index.saturating_sub(1);
        let end = index.saturating_add(2).min(lines.len());
        let nearby_terms = retrieval_terms(&lines[start..end].join(" "));
        !purpose_terms.is_disjoint(&nearby_terms) && !object_terms.is_disjoint(&nearby_terms)
    })
}

fn qualification_text_lines(content: &str) -> Vec<String> {
    let mut block_comment = false;
    let mut html_comment = false;
    let mut raw_string_close = None::<String>;
    content
        .lines()
        .map(|line| {
            if line.trim_start().starts_with('#') {
                return String::new();
            }
            let chars = line.chars().collect::<Vec<_>>();
            let mut visible = String::new();
            let mut index = 0;
            while index < chars.len() {
                if let Some(close) = raw_string_close.as_ref() {
                    if let Some(close_index) = find_char_sequence(&chars, index, close) {
                        index = close_index + close.chars().count();
                        raw_string_close = None;
                    } else {
                        break;
                    }
                    continue;
                }
                if block_comment {
                    if chars.get(index..index + 2) == Some(&['*', '/']) {
                        block_comment = false;
                        index += 2;
                    } else {
                        index += 1;
                    }
                    continue;
                }
                if html_comment {
                    if chars.get(index..index + 3) == Some(&['-', '-', '>']) {
                        html_comment = false;
                        index += 3;
                    } else {
                        index += 1;
                    }
                    continue;
                }
                if chars.get(index..index + 2) == Some(&['/', '/']) {
                    break;
                }
                if chars.get(index..index + 2) == Some(&['/', '*']) {
                    block_comment = true;
                    index += 2;
                    continue;
                }
                if chars.get(index..index + 4) == Some(&['<', '!', '-', '-']) {
                    html_comment = true;
                    index += 4;
                    continue;
                }
                if let Some((after_open, close)) = raw_string_open(&chars, index) {
                    raw_string_close = Some(close);
                    index = after_open;
                    continue;
                }
                if chars[index] == '#' {
                    break;
                }
                let quote = chars[index];
                let quoted = quote == '"'
                    || quote == '`'
                    || (quote == '\'' && chars[index + 1..].contains(&'\''));
                if quoted {
                    index += 1;
                    while index < chars.len() {
                        if chars[index] == '\\' {
                            index = (index + 2).min(chars.len());
                        } else if chars[index] == quote {
                            index += 1;
                            break;
                        } else {
                            index += 1;
                        }
                    }
                    continue;
                }
                visible.push(chars[index]);
                index += 1;
            }
            visible
        })
        .collect()
}

fn raw_string_open(chars: &[char], index: usize) -> Option<(usize, String)> {
    let raw_index = if chars.get(index) == Some(&'r') {
        index
    } else if chars.get(index..index + 2) == Some(&['b', 'r']) {
        index + 1
    } else {
        return None;
    };
    let mut quote_index = raw_index + 1;
    while chars.get(quote_index) == Some(&'#') {
        quote_index += 1;
    }
    if chars.get(quote_index) != Some(&'"') {
        return None;
    }
    let hashes = "#".repeat(quote_index - raw_index - 1);
    Some((quote_index + 1, format!("\"{hashes}")))
}

fn find_char_sequence(chars: &[char], start: usize, needle: &str) -> Option<usize> {
    let needle = needle.chars().collect::<Vec<_>>();
    chars
        .get(start..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| start + offset)
}

fn adjusted_origins(origin: Option<CandidateOrigin>, roles: &[NeedRole]) -> Vec<CandidateOrigin> {
    origin
        .map(|mut origin| {
            if !roles.contains(&origin.role)
                && let Some(role) = roles.iter().copied().find(|role| *role != NeedRole::Focal)
            {
                origin.role = role;
            }
            origin
        })
        .into_iter()
        .collect()
}

fn roles_distinct_from_focal(
    subject: usize,
    evidence: &EvidenceItem,
    mut roles: Vec<NeedRole>,
    state: &RequestState,
) -> Vec<NeedRole> {
    if roles.iter().any(|role| {
        matches!(
            role,
            NeedRole::RelatedSupport | NeedRole::Definition | NeedRole::Effect
        )
    }) && state.candidates.iter().any(|candidate| {
        candidate.direct
            && candidate.subject == subject
            && candidate.roles.contains(&NeedRole::Focal)
            && candidate.evidence.relative_path == evidence.relative_path
            && candidate.evidence.source_sha256 == evidence.source_sha256
            && match (offsets(&candidate.evidence.range), offsets(&evidence.range)) {
                (Some((left_start, left_end)), Some((right_start, right_end))) => {
                    left_start < right_end && right_start < left_end
                }
                _ => false,
            }
    }) {
        roles.retain(|role| {
            !matches!(
                role,
                NeedRole::RelatedSupport | NeedRole::Definition | NeedRole::Effect
            )
        });
    }
    roles
}

#[allow(clippy::too_many_arguments)]
fn context_options(
    root: &Path,
    query: &str,
    scope: &crate::api::retrieval::RetrievalScope,
    limit: usize,
    routes: &[ContextRouteMode],
    refresh: Option<crate::api::context::options::RefreshPolicy>,
    allow_remote: bool,
    authorized_remote: &[crate::authorization::IndexAuthorization],
    authorization_model: Option<&str>,
) -> ContextOptions {
    let mut filter = scope.filter.clone();
    if !scope.paths.is_empty() {
        filter.globs = scope_globs(&scope.paths);
    }
    let hybrid = routes.len() == 2
        && routes.contains(&ContextRouteMode::Fts)
        && routes.contains(&ContextRouteMode::Vector);
    let core_routes = if hybrid {
        Vec::new()
    } else {
        routes
            .iter()
            .map(|mode| ContextRoute {
                mode: *mode,
                query: query.to_owned(),
            })
            .collect()
    };
    ContextOptions {
        query: hybrid.then(|| query.to_owned()),
        root: Some(root.to_path_buf()),
        routes: core_routes,
        limit: Some(limit),
        auto_update: false,
        refresh,
        filter,
        allow_remote,
        authorized_remote: authorized_remote.to_vec(),
        authorization_model: authorization_model.map(str::to_owned),
        ..ContextOptions::default()
    }
}

fn source_query_remote_allowed(request: &RetrievalRequest, source_derived: bool) -> bool {
    request.allow_remote && !source_derived
}

fn context_item_matches_anchor(item: &ContextItem, anchor: &str) -> bool {
    let anchor = anchor.to_ascii_lowercase();
    let matches = |value: &str| contains_phrase(&value.to_ascii_lowercase(), &anchor);
    if matches(&item.content) {
        return true;
    }
    match item.metadata.as_ref() {
        Some(crate::domain::EntityMetadata::Code(metadata)) => [
            metadata.symbol_name.as_deref(),
            metadata.scope.as_deref(),
            metadata.signature.as_deref(),
            metadata.documentation.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(matches),
        Some(crate::domain::EntityMetadata::Markdown(metadata)) => {
            [metadata.heading.as_deref(), metadata.scope.as_deref()]
                .into_iter()
                .flatten()
                .any(matches)
        }
        None => false,
    }
}

fn scope_globs(paths: &[PathBuf]) -> Vec<GlobRule> {
    let mut rules = Vec::new();
    for path in paths {
        let path = path.to_string_lossy().replace('\\', "/");
        if path.is_empty() || path == "." {
            continue;
        }
        let path = escape_glob_literal(&path);
        rules.push(GlobRule::from(path.clone()));
        rules.push(GlobRule::from(format!("{path}/**")));
    }
    rules
}

fn escape_glob_literal(path: &str) -> String {
    let mut escaped = String::with_capacity(path.len());
    for character in path.chars() {
        if matches!(character, '*' | '?' | '[' | ']' | '{' | '}' | '!' | '\\') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn observation_summary(
    result: &crate::api::context::ContextResult,
    query: &str,
    routes: &[ContextRouteMode],
) -> RetrievalObservationSummary {
    let observation = result
        .workspace_index
        .as_ref()
        .and_then(|index| index.observation.as_ref());
    RetrievalObservationSummary {
        query: query.to_owned(),
        routes: routes.to_vec(),
        freshness: result.freshness.clone(),
        read_view: observation.map(|value| value.read_view),
        generation: observation.and_then(|value| value.storage_generation.clone()),
        refresh_disposition: result.background_refresh.clone(),
    }
}

fn context_item_request(root: &Path, item: &ContextItem) -> Option<EvidenceRequest> {
    let file_sha256 = item.file_sha256.as_deref()?;
    let (start_byte, end_byte) = offsets(&item.content_range)?;
    let (expected_start_line, expected_end_line) = match &item.content_range {
        ContentRange::Text {
            start_line,
            end_line,
            ..
        } => (Some(*start_line), Some(*end_line)),
        ContentRange::File | ContentRange::Byte { .. } => (None, None),
    };
    Some(EvidenceRequest {
        project: root.to_string_lossy().into_owned(),
        relative_path: item.relative_path.clone(),
        expected_sha256: file_sha256.to_owned(),
        start_byte,
        end_byte,
        expected_start_line,
        expected_end_line,
    })
}

fn context_item_symbol_type(item: &ContextItem) -> Option<crate::domain::SymbolType> {
    item.metadata.as_ref().and_then(|metadata| match metadata {
        crate::domain::EntityMetadata::Code(code) => code.symbol_type,
        crate::domain::EntityMetadata::Markdown(_) => None,
    })
}

fn context_item_outline_member_count(item: &ContextItem) -> usize {
    item.outline.as_ref().map_or(0, |outline| {
        outline
            .lines()
            .filter(|line| line.trim_start().starts_with("- function "))
            .count()
    })
}

fn cue_line_key(candidate: &Candidate, cue: &str) -> Option<CandidateKey> {
    let parent_key = candidate.key()?;
    let occurrence = candidate.evidence.content.find(cue)?;
    let line_start = candidate.evidence.content[..occurrence]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    let line_end = candidate.evidence.content[occurrence..]
        .find('\n')
        .map_or(candidate.evidence.content.len(), |newline| {
            occurrence + newline
        });
    Some(CandidateKey {
        subject: parent_key.subject,
        relative_path: parent_key.relative_path,
        source_sha256: parent_key.source_sha256,
        start_byte: parent_key.start_byte.saturating_add(line_start),
        end_byte: parent_key.start_byte.saturating_add(line_end),
    })
}

fn evidence_request_for_range(
    evidence: &EvidenceItem,
    range: &ContentRange,
    project: &str,
) -> Option<EvidenceRequest> {
    let (start_byte, end_byte) = offsets(range)?;
    let (expected_start_line, expected_end_line) = match range {
        ContentRange::Text {
            start_line,
            end_line,
            ..
        } => (Some(*start_line), Some(*end_line)),
        ContentRange::File | ContentRange::Byte { .. } => (None, None),
    };
    Some(EvidenceRequest {
        project: project.to_owned(),
        relative_path: evidence.relative_path.clone(),
        expected_sha256: evidence.source_sha256.clone(),
        start_byte,
        end_byte,
        expected_start_line,
        expected_end_line,
    })
}

fn reference_request(
    root: &Path,
    reference: &crate::api::retrieval::RetrievalReference,
) -> EvidenceRequest {
    EvidenceRequest {
        project: root.to_string_lossy().into_owned(),
        relative_path: reference.relative_path.clone(),
        expected_sha256: reference.source_sha256.clone(),
        start_byte: reference.start_byte,
        end_byte: reference.end_byte,
        expected_start_line: None,
        expected_end_line: None,
    }
}

async fn checked_reference(
    service: &EngineService,
    request: &RetrievalRequest,
    root: &Path,
    reference: &crate::api::retrieval::RetrievalReference,
    usage: &mut RetrievalUsage,
) -> crate::EngineResult<crate::api::retrieval::RetrievalReference> {
    usage.reference_checks = usage.reference_checks.saturating_add(1);
    if !path_in_scope(&reference.relative_path, &request.scope)
        || !path_in_scope(&reference.relative_path, &reference.scope)
    {
        return Err(crate::EngineError::invalid_argument(
            "retrieval reference is outside the current workspace scope",
        ));
    }
    let reference_root = reference.workspace.canonicalize().map_err(|_| {
        crate::EngineError::invalid_argument("retrieval reference workspace is unavailable")
    })?;
    if reference_root != root {
        return Err(crate::EngineError::invalid_argument(
            "retrieval reference is bound to another workspace",
        ));
    }
    let relative_path = reference.relative_path.to_str().ok_or_else(|| {
        crate::EngineError::unsupported(
            "retrieval reference paths with non-UTF-8 names cannot be reauthorized",
        )
    })?;
    let mut filter = request.scope.filter.clone();
    if !request.scope.paths.is_empty() {
        filter.globs = scope_globs(&request.scope.paths);
    }
    let eligible = service
        .paths(crate::api::paths::PathsOptions {
            query: relative_path.to_owned(),
            root: Some(root.to_path_buf()),
            limit: Some(2),
            filter,
            signal: request.signal.clone(),
        })
        .await?;
    if !eligible
        .paths
        .iter()
        .any(|path| path == &reference.relative_path)
    {
        return Err(crate::EngineError::permission_denied(
            "retrieval reference is not eligible under the current workspace scan rules",
        ));
    }
    Ok(reference.clone())
}

fn path_in_scope(path: &Path, scope: &crate::api::retrieval::RetrievalScope) -> bool {
    let prefix_matches = scope.paths.is_empty()
        || scope
            .paths
            .iter()
            .any(|prefix| path == prefix || path.starts_with(prefix));
    if !prefix_matches {
        return false;
    }
    if scope.filter.globs.is_empty() {
        return true;
    }
    let path_text = path.to_string_lossy().replace('\\', "/");
    let has_positive = scope
        .filter
        .globs
        .iter()
        .any(|rule| !rule.pattern.starts_with('!'));
    let mut included = !has_positive;
    for rule in &scope.filter.globs {
        let (exclude, pattern) = rule
            .pattern
            .strip_prefix('!')
            .map_or((false, rule.pattern.as_str()), |pattern| (true, pattern));
        let matches = globset::GlobBuilder::new(pattern)
            .case_insensitive(rule.case_insensitive)
            .build()
            .is_ok_and(|glob| glob.compile_matcher().is_match(&*path_text));
        if matches {
            included = !exclude;
        }
    }
    included
}

fn evidence_key(request: &EvidenceRequest) -> (PathBuf, String, usize, usize) {
    (
        request.relative_path.clone(),
        request.expected_sha256.to_ascii_lowercase(),
        request.start_byte,
        request.end_byte,
    )
}

fn map_reference_check_error(
    reference: &crate::api::retrieval::RetrievalReference,
    error: crate::EngineError,
) -> crate::EngineResult<RetrievalVerification> {
    let (status, failure) = match error.code() {
        crate::EngineError::INVALID_ARGUMENT | crate::EngineError::PERMISSION_DENIED => (
            RetrievalVerificationStatus::OutOfScope,
            RetrievalGapReason::OutOfScope,
        ),
        crate::EngineError::UNSUPPORTED => (
            RetrievalVerificationStatus::Invalid,
            RetrievalGapReason::UnsupportedCoordinates,
        ),
        _ => return Err(error),
    };
    Ok(RetrievalVerification {
        reference: reference.clone(),
        status,
        failure: Some(failure),
    })
}

fn retain_candidate(
    request: &RetrievalRequest,
    state: &mut RequestState,
    candidate: Candidate,
) -> bool {
    let bytes = candidate.evidence.content.len();
    if bytes
        > request
            .limits
            .intermediate_bytes
            .saturating_sub(state.usage.intermediate_bytes)
            .saturating_sub(state.reserved_intermediate_bytes)
    {
        state.gaps.push(RetrievalGap {
            subject: request.action.need_text().map(str::to_owned),
            reason: RetrievalGapReason::ResourceLimit,
            detail: "cumulative intermediate evidence bytes are exhausted".into(),
        });
        state.stop = Some(RetrievalStopReason::EvidenceLimit);
        return false;
    }
    state.usage.intermediate_bytes = state.usage.intermediate_bytes.saturating_add(bytes);
    add_candidate(state, candidate);
    true
}

fn add_candidate(state: &mut RequestState, candidate: Candidate) {
    invalidate_context_state(state);
    let range = offsets(&candidate.evidence.range);
    if let Some(existing) = state.candidates.iter_mut().find(|existing| {
        existing.subject == candidate.subject
            && existing.evidence.relative_path == candidate.evidence.relative_path
            && existing.evidence.source_sha256 == candidate.evidence.source_sha256
            && offsets(&existing.evidence.range) == range
    }) {
        for role in candidate.roles {
            if !existing.roles.contains(&role) {
                existing.roles.push(role);
            }
        }
        for origin in candidate.origins {
            if !existing.origins.contains(&origin) {
                existing.origins.push(origin);
            }
        }
        existing.outline_member_count = existing
            .outline_member_count
            .max(candidate.outline_member_count);
        existing.symbol_type = existing.symbol_type.or(candidate.symbol_type);
        existing.direct |= candidate.direct;
        if existing.unit_range.is_none() {
            existing.unit_range = candidate.unit_range;
        }
        return;
    }
    state.next_order = state.next_order.saturating_add(1);
    state.candidates.push(candidate);
}

fn identifier_cues(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "public",
        "private",
        "protected",
        "internal",
        "static",
        "async",
        "await",
        "return",
        "throw",
        "if",
        "else",
        "new",
        "this",
        "null",
        "true",
        "false",
        "string",
        "int",
        "void",
        "bool",
        "class",
        "method",
        "value",
        "when",
        "then",
        "than",
        "with",
        "from",
    ];
    let bytes = text.as_bytes();
    let mut cues = Vec::new();
    let mut cursor = 0;
    while cursor < bytes.len() {
        if !(bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_') {
            cursor += 1;
            continue;
        }
        let start = cursor;
        cursor += 1;
        while cursor < bytes.len()
            && (bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_')
        {
            cursor += 1;
        }
        let Some(word) = text.get(start..cursor) else {
            continue;
        };
        let mut cue = word.to_owned();
        let mut cue_end = cursor;
        while text
            .get(cue_end..)
            .is_some_and(|remaining| remaining.starts_with("::"))
        {
            let segment_start = cue_end + 2;
            let mut segment_end = segment_start;
            while segment_end < bytes.len()
                && (bytes[segment_end].is_ascii_alphanumeric() || bytes[segment_end] == b'_')
            {
                segment_end += 1;
            }
            if segment_end == segment_start {
                break;
            }
            let Some(segment) = text.get(segment_start..segment_end) else {
                break;
            };
            cue.push_str("::");
            cue.push_str(segment);
            cue_end = segment_end;
        }
        let leaf = cue.rsplit("::").next().unwrap_or(word);
        let qualified = cue != word;
        let suffix = text[cue_end..].trim_start();
        let call_shaped = suffix.starts_with('(');
        if qualified
            && STOP.iter().any(|stop| leaf.eq_ignore_ascii_case(stop))
            && word.chars().next().is_some_and(char::is_uppercase)
        {
            cues.push((!call_shaped, false, start, word.to_owned()));
            cursor = cue_end;
            continue;
        }
        if cue.len() < 3
            || cue.len() > MAX_DERIVED_CUE_BYTES
            || STOP.iter().any(|stop| leaf.eq_ignore_ascii_case(stop))
            || (!qualified && !word.chars().any(char::is_uppercase) && !word.contains('_'))
        {
            cursor = cue_end;
            continue;
        }
        cues.push((!call_shaped, !qualified, start, cue));
        cursor = cue_end;
    }
    cues.sort_by_key(|(call_rank, qualified_rank, order, _)| (*call_rank, *qualified_rank, *order));
    let mut seen = HashSet::new();
    cues.into_iter()
        .filter(|(_, _, _, word)| seen.insert(word.clone()))
        .take(12)
        .map(|(_, _, _, word)| word)
        .collect()
}

pub(super) fn source_cue_call_shaped(content: &str, identifier: &str) -> bool {
    content.match_indices(identifier).any(|(start, matched)| {
        let tail = content[start + matched.len()..].trim_start();
        if tail.starts_with('(') {
            return true;
        }
        let Some(qualified_tail) = tail.strip_prefix("::") else {
            return false;
        };
        let method_end = qualified_tail
            .find(|character: char| !character.is_ascii_alphanumeric() && character != '_')
            .unwrap_or(qualified_tail.len());
        method_end > 0 && qualified_tail[method_end..].trim_start().starts_with('(')
    })
}

fn expansion_cues(path: &Path, content: &str) -> Vec<String> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some(
            "cs" | "rs" | "py" | "js" | "jsx" | "ts" | "tsx" | "go" | "java" | "c" | "h" | "cpp"
            | "cc" | "cxx",
        ) => identifier_cues(content)
            .into_iter()
            .filter(|identifier| {
                source_cue_call_shaped(content, identifier) || is_type_cue(identifier)
            })
            .collect(),
        Some("md" | "mdx" | "markdown") => markdown_reference_cues(content),
        _ => Vec::new(),
    }
}

fn is_type_cue(identifier: &str) -> bool {
    let leaf = identifier.rsplit("::").next().unwrap_or(identifier);
    let mut characters = leaf.chars();
    characters
        .next()
        .is_some_and(|character| character.is_ascii_uppercase())
        && characters.any(|character| character.is_ascii_lowercase())
        && !leaf.contains('_')
        // A root namespace is not a useful source target: following `System`
        // fans out to unrelated framework types such as Action and Console.
        && !leaf.eq_ignore_ascii_case("System")
}

fn markdown_reference_cues(text: &str) -> Vec<String> {
    let mut cues = Vec::new();
    for line in text.lines() {
        let normalized = line.to_ascii_lowercase();
        for marker in ["appendix ", "section ", "§"] {
            let Some(start) = normalized.find(marker) else {
                continue;
            };
            let Some(reference) = line.get(start..) else {
                continue;
            };
            let cue = reference
                .split([',', ';', '.', ':', ')', ']'])
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .take(4)
                .collect::<Vec<_>>()
                .join(" ");
            if cue.len() > marker.trim().len()
                && cue.len() <= MAX_DERIVED_CUE_BYTES
                && !cues.contains(&cue)
            {
                cues.push(cue);
                if cues.len() == 2 {
                    return cues;
                }
            }
        }
    }
    cues
}

fn query_for(need: &RetrievalNeed, anchor: Option<&str>) -> String {
    anchor.map_or_else(
        || need.original.clone(),
        |anchor| format!("{} {anchor}", need.original),
    )
}

fn focal_anchor_fallback_query<'a>(
    full_query: &str,
    anchor: Option<&'a str>,
    has_direct_focal: bool,
) -> Option<&'a str> {
    let anchor = anchor?.trim();
    (!has_direct_focal && !anchor.is_empty() && full_query != anchor).then_some(anchor)
}

fn offsets(range: &ContentRange) -> Option<(usize, usize)> {
    match range {
        ContentRange::Text {
            start_byte_offset,
            end_byte_offset,
            ..
        } => Some((*start_byte_offset, *end_byte_offset)),
        ContentRange::Byte {
            start_offset,
            end_offset,
        } => Some((
            usize::try_from(*start_offset).ok()?,
            usize::try_from(*end_offset).ok()?,
        )),
        ContentRange::File => None,
    }
}

fn is_evidence_limit(code: crate::api::evidence::EvidenceGapCode) -> bool {
    matches!(
        code,
        crate::api::evidence::EvidenceGapCode::SnippetBudgetExceeded
            | crate::api::evidence::EvidenceGapCode::ItemBudgetExceeded
            | crate::api::evidence::EvidenceGapCode::RequestBudgetExceeded
            | crate::api::evidence::EvidenceGapCode::SourceBudgetExceeded
    )
}

fn map_evidence_gap(
    subject: Option<&str>,
    code: crate::api::evidence::EvidenceGapCode,
) -> RetrievalGap {
    use crate::api::evidence::EvidenceGapCode;
    let (reason, detail) = match code {
        EvidenceGapCode::InvalidProject
        | EvidenceGapCode::AbsolutePath
        | EvidenceGapCode::Traversal
        | EvidenceGapCode::OutOfRoot
        | EvidenceGapCode::Symlink => (
            RetrievalGapReason::OutOfScope,
            "source access did not satisfy the authorized workspace boundary",
        ),
        EvidenceGapCode::Missing => (
            RetrievalGapReason::MissingEvidence,
            "the addressed source is no longer available",
        ),
        EvidenceGapCode::StaleHash | EvidenceGapCode::StaleCoordinates => (
            RetrievalGapReason::StaleSource,
            "the source revision or interval no longer matches the reference",
        ),
        EvidenceGapCode::InvalidRange | EvidenceGapCode::NotUtf8 => (
            RetrievalGapReason::UnsupportedCoordinates,
            "the source cannot be represented as the requested UTF-8 interval",
        ),
        EvidenceGapCode::SnippetBudgetExceeded
        | EvidenceGapCode::ItemBudgetExceeded
        | EvidenceGapCode::RequestBudgetExceeded
        | EvidenceGapCode::SourceBudgetExceeded => (
            RetrievalGapReason::ResourceLimit,
            "the cumulative source verification allowance was reached",
        ),
    };
    RetrievalGap {
        subject: subject.map(str::to_owned),
        reason,
        detail: detail.into(),
    }
}

// Preserve the ordered verify-then-expand interaction as one readable flow.
#[allow(clippy::too_many_lines)]
async fn inspect_reference(
    service: &EngineService,
    request: &RetrievalRequest,
    root: &Path,
    reference: &crate::api::retrieval::RetrievalReference,
    extent: RetrievalExtent,
    reader: &mut EvidenceReader,
    state: &mut RequestState,
) -> crate::EngineResult<()> {
    check_cancelled(request)?;
    state.usage.actions = 1;
    let exact = match reader
        .read_with_cancellation(&reference_request(root, reference), request.signal.as_ref())?
    {
        Ok(evidence) => evidence,
        Err(gap) => {
            state.gaps.push(map_evidence_gap(None, gap.code));
            state.stop = Some(if is_evidence_limit(gap.code) {
                RetrievalStopReason::EvidenceLimit
            } else {
                RetrievalStopReason::NoUsefulAction
            });
            return Ok(());
        }
    };
    let exact_key = offsets(&exact.range).map(|(start_byte, end_byte)| CandidateKey {
        subject: 0,
        relative_path: exact.relative_path.clone(),
        source_sha256: exact.source_sha256.clone(),
        start_byte,
        end_byte,
    });
    if !retain_candidate(
        request,
        state,
        Candidate {
            subject: 0,
            roles: vec![NeedRole::Focal],
            symbol_type: None,
            outline_member_count: 0,
            cues: expansion_cues(&exact.relative_path, &exact.content),
            origins: Vec::new(),
            origin_only: false,
            origin_parent: None,
            evidence: exact.clone(),
            direct: true,
            form: RetrievalForm::Compact,
            order: 0,
            unit_range: None,
        },
    ) {
        return Ok(());
    }
    if extent == RetrievalExtent::Exact {
        state.stop = Some(RetrievalStopReason::NoUsefulAction);
        return Ok(());
    }
    if state.usage.actions >= request.limits.actions {
        state.stop = Some(RetrievalStopReason::ActionLimit);
        state.gaps.push(RetrievalGap {
            subject: None,
            reason: RetrievalGapReason::ResourceLimit,
            detail: "action allowance is exhausted before requested reference expansion".into(),
        });
        return Ok(());
    }
    let query = exact.content.chars().take(128).collect::<String>();
    if query.trim().is_empty() {
        state.gaps.push(RetrievalGap {
            subject: None,
            reason: RetrievalGapReason::UnsupportedCoordinates,
            detail: "the referenced interval has no searchable text for structural expansion"
                .into(),
        });
        return Ok(());
    }
    check_cancelled(request)?;
    let options = context_options(
        root,
        &query,
        &request.scope,
        request.limits.hits_per_action,
        &request.routes,
        request.refresh,
        source_query_remote_allowed(request, true),
        &[],
        None,
    );
    let mut options = options;
    options.signal = request.signal.clone();
    let Some((result, observed_routes)) = source_derived_context(service, options).await? else {
        state.stop = Some(RetrievalStopReason::CapabilityUnavailable);
        state.gaps.push(RetrievalGap {
            subject: request.action.need_text().map(str::to_owned),
            reason: RetrievalGapReason::UnavailableRoute,
            detail: "inspect expansion has no local route and lacks separate remote consent".into(),
        });
        return Ok(());
    };
    if observed_routes != request.routes {
        state.gaps.push(RetrievalGap {
            subject: request.action.need_text().map(str::to_owned),
            reason: RetrievalGapReason::UnavailableRoute,
            detail: "remote vector consent does not extend to source-derived inspect text; continued with FTS".into(),
        });
    }
    check_cancelled(request)?;
    state.usage.actions = state.usage.actions.saturating_add(1);
    state.usage.queries = state.usage.queries.saturating_add(1);
    state
        .observations
        .push(observation_summary(&result, &query, &observed_routes));
    for item in result.items {
        check_cancelled(request)?;
        if item.relative_path != reference.relative_path {
            continue;
        }
        let Some(evidence_request) = context_item_request(root, &item) else {
            continue;
        };
        if !extent_matches(&item.range, &exact.range, extent) {
            continue;
        }
        match reader.read_with_cancellation(&evidence_request, request.signal.as_ref())? {
            Ok(evidence) if evidence.content == item.content => {
                let _ = retain_candidate(
                    request,
                    state,
                    Candidate {
                        subject: 0,
                        roles: vec![NeedRole::RelatedSupport],
                        symbol_type: context_item_symbol_type(&item),
                        outline_member_count: context_item_outline_member_count(&item),
                        cues: expansion_cues(&evidence.relative_path, &evidence.content),
                        origins: exact_key
                            .clone()
                            .map(|key| CandidateOrigin {
                                entry: None,
                                key,
                                parent_key: None,
                                cue: None,
                                role: NeedRole::RelatedSupport,
                                authority: RetrievalLinkAuthority::SameRevisionContext,
                            })
                            .into_iter()
                            .collect(),
                        origin_only: false,
                        origin_parent: None,
                        evidence,
                        direct: false,
                        form: RetrievalForm::Expanded,
                        order: state.next_order,
                        unit_range: Some(item.range),
                    },
                );
                return Ok(());
            }
            Ok(_) => {}
            Err(gap) => state.gaps.push(map_evidence_gap(None, gap.code)),
        }
    }
    state.gaps.push(RetrievalGap {
        subject: None,
        reason: RetrievalGapReason::UnsupportedCoordinates,
        detail: "Core did not provide a checked enclosing unit for this reference".into(),
    });
    Ok(())
}

fn extent_matches(candidate: &ContentRange, exact: &ContentRange, extent: RetrievalExtent) -> bool {
    let Some((candidate_start, candidate_end)) = offsets(candidate) else {
        return false;
    };
    let Some((exact_start, exact_end)) = offsets(exact) else {
        return false;
    };
    match extent {
        RetrievalExtent::Exact => candidate_start == exact_start && candidate_end == exact_end,
        RetrievalExtent::EnclosingUnit => {
            candidate_start <= exact_start && candidate_end >= exact_end
        }
        RetrievalExtent::NeighboringSource => match (candidate, exact) {
            (
                ContentRange::Text {
                    start_line: candidate_start,
                    end_line: candidate_end,
                    ..
                },
                ContentRange::Text {
                    start_line: exact_start,
                    end_line: exact_end,
                    ..
                },
            ) => {
                let distance = if candidate_end < exact_start {
                    exact_start.saturating_sub(*candidate_end)
                } else if exact_end < candidate_start {
                    candidate_start.saturating_sub(*exact_end)
                } else {
                    0
                };
                distance <= 5
            }
            _ => false,
        },
    }
}

async fn verify_references(
    service: &EngineService,
    request: &RetrievalRequest,
    root: &Path,
    references: &[crate::api::retrieval::RetrievalReference],
    asserted_material: &[String],
    reader: &mut EvidenceReader,
    mut state: RequestState,
) -> crate::EngineResult<RetrievalResult> {
    let mut refreshed_paths = HashSet::new();
    for (index, reference) in references.iter().enumerate() {
        check_cancelled(request)?;
        if state.usage.actions >= request.limits.actions {
            state.stop = Some(RetrievalStopReason::ActionLimit);
            state.gaps.push(RetrievalGap {
                subject: None,
                reason: RetrievalGapReason::ResourceLimit,
                detail: "action allowance is exhausted; remaining references were not checked"
                    .into(),
            });
            state
                .verifications
                .extend(references[index..].iter().cloned().map(|reference| {
                    RetrievalVerification {
                        reference,
                        status: RetrievalVerificationStatus::Unavailable,
                        failure: Some(RetrievalGapReason::ResourceLimit),
                    }
                }));
            break;
        }
        state.usage.actions = state.usage.actions.saturating_add(1);
        let checked = checked_reference(service, request, root, reference, &mut state.usage).await;
        let verification = match checked {
            Err(error) => map_reference_check_error(reference, error)?,
            Ok(reference) => {
                if refreshed_paths.insert(reference.relative_path.clone()) {
                    let _ = reader.invalidate(&reference.relative_path);
                }
                match reader.read_with_cancellation(
                    &reference_request(root, &reference),
                    request.signal.as_ref(),
                )? {
                    Ok(item)
                        if asserted_material
                            .get(index)
                            .is_none_or(|asserted| asserted == &item.content) =>
                    {
                        RetrievalVerification {
                            reference,
                            status: RetrievalVerificationStatus::Verified,
                            failure: None,
                        }
                    }
                    Ok(_) => RetrievalVerification {
                        reference,
                        status: RetrievalVerificationStatus::Invalid,
                        failure: Some(RetrievalGapReason::StaleSource),
                    },
                    Err(gap) => {
                        let mapped = map_evidence_gap(None, gap.code);
                        RetrievalVerification {
                            reference,
                            status: match mapped.reason {
                                RetrievalGapReason::StaleSource => {
                                    RetrievalVerificationStatus::Stale
                                }
                                RetrievalGapReason::OutOfScope => {
                                    RetrievalVerificationStatus::OutOfScope
                                }
                                _ => RetrievalVerificationStatus::Unavailable,
                            },
                            failure: Some(mapped.reason),
                        }
                    }
                }
            }
        };
        if let Some(failure) = verification.failure {
            state.gaps.push(RetrievalGap {
                subject: None,
                reason: failure,
                detail: "a referenced source interval could not be verified".into(),
            });
        }
        state.verifications.push(verification);
    }
    state.usage.evidence = reader.usage();
    let all_verified = state
        .verifications
        .iter()
        .all(|verification| verification.status == RetrievalVerificationStatus::Verified);
    let mut result = RetrievalResult {
        workspace_root: root.to_path_buf(),
        scope: request.scope.clone(),
        refresh: crate::api::retrieval::RetrievalRefreshDisposition::from_policy(request.refresh),
        status: if all_verified {
            RetrievalStatus::Complete
        } else {
            RetrievalStatus::Partial
        },
        stop: state.stop.unwrap_or(RetrievalStopReason::NoUsefulAction),
        observations: Vec::new(),
        groups: Vec::<RetrievalGroup>::new(),
        links: Vec::new(),
        passages: Vec::new(),
        verifications: state.verifications,
        gaps: state.gaps,
        usage: state.usage,
    };
    context::enforce_output_budget(&mut result, request.limits.output_bytes);
    Ok(result)
}

#[cfg(test)]
mod tests;
