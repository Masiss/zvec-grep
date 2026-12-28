//! Need interpretation and request-local acquisition scheduling.

use std::collections::HashSet;

use super::CandidateOrigin;
use crate::api::{
    evidence::EvidenceRequest,
    retrieval::{NeedRole, RetrievalNeed},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct NeedEntry {
    pub(super) subject: usize,
    pub(super) role: NeedRole,
    pub(super) anchor: Option<String>,
    pub(super) priority: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum AcquisitionWork {
    Search { query: String },
    Read(EvidenceRequest),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct AcquisitionProposal {
    pub(super) subject: usize,
    /// Stable index in the interpreted need-entry list for this request.
    pub(super) entry: Option<usize>,
    /// Every live entry served by the same shared acquisition action.
    pub(super) served_entries: Vec<usize>,
    pub(super) role: NeedRole,
    pub(super) work: AcquisitionWork,
    pub(super) origin: Option<CandidateOrigin>,
    pub(super) priority: u8,
    pub(super) order: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct ScheduleCapacity {
    pub(super) actions: usize,
    pub(super) evidence_requests: usize,
    pub(super) intermediate_bytes: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct AcquisitionReservation {
    pub(super) actions: usize,
    pub(super) evidence_requests: usize,
    pub(super) intermediate_bytes: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ScheduleChoice {
    pub(super) proposal: AcquisitionProposal,
    pub(super) protected_direct: Option<AcquisitionReservation>,
}

pub(super) fn interpret_need(need: &RetrievalNeed) -> Vec<NeedEntry> {
    let anchors = if need.anchors.is_empty() {
        vec![None]
    } else {
        need.anchors.iter().cloned().map(Some).collect()
    };
    let mut entries = anchors
        .into_iter()
        .enumerate()
        .map(|(subject, anchor)| NeedEntry {
            subject,
            role: NeedRole::Focal,
            anchor,
            priority: 100,
        })
        .collect::<Vec<_>>();
    let subject_count = entries.len();

    if !need.emphasis.is_empty() {
        for role in &need.emphasis {
            if *role != NeedRole::Focal {
                for subject in 0..subject_count {
                    entries.push(NeedEntry {
                        subject,
                        role: *role,
                        anchor: need.anchors.get(subject).cloned(),
                        priority: 90,
                    });
                }
            }
        }
        return deduplicate_entries(entries);
    }

    let searchable = without_quoted_literals(&need.original).to_ascii_lowercase();
    let cues = [
        ("which implementation", NeedRole::Alternative),
        ("depends on", NeedRole::RelatedSupport),
        ("calculated", NeedRole::RelatedSupport),
        ("exception", NeedRole::Qualification),
        ("prevents", NeedRole::Qualification),
        ("unless", NeedRole::Qualification),
        ("compare", NeedRole::Alternative),
        ("versus", NeedRole::Alternative),
        ("defined", NeedRole::Definition),
        ("definition", NeedRole::Definition),
        ("meaning", NeedRole::Definition),
        ("affected", NeedRole::Effect),
        ("impact", NeedRole::Effect),
        ("change", NeedRole::Effect),
        ("changes", NeedRole::Effect),
        ("write", NeedRole::Effect),
        ("writes", NeedRole::Effect),
        ("when", NeedRole::Qualification),
        ("skip", NeedRole::Qualification),
        ("how", NeedRole::RelatedSupport),
    ];
    for (cue, role) in cues {
        if contains_phrase(&searchable, cue) {
            for subject in 0..subject_count {
                entries.push(NeedEntry {
                    subject,
                    role,
                    anchor: need.anchors.get(subject).cloned(),
                    priority: 60,
                });
            }
        }
    }
    deduplicate_entries(entries)
}

fn deduplicate_entries(entries: Vec<NeedEntry>) -> Vec<NeedEntry> {
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter(|entry| seen.insert((entry.subject, entry.role, entry.anchor.clone())))
        .collect()
}

fn without_quoted_literals(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut quote = None;
    let mut escaped = false;
    for character in input.chars() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active {
                quote = None;
            }
            output.push(' ');
        } else if matches!(character, '"' | '\'' | '`') {
            quote = Some(character);
            output.push(' ');
        } else {
            output.push(character);
        }
    }
    output
}

pub(super) fn contains_phrase(input: &str, phrase: &str) -> bool {
    input.match_indices(phrase).any(|(start, _)| {
        let end = start + phrase.len();
        let before = input[..start].chars().next_back();
        let after = input[end..].chars().next();
        before.is_none_or(|character| !character.is_alphanumeric() && character != '_')
            && after.is_none_or(|character| !character.is_alphanumeric() && character != '_')
    })
}

/// Schedules live proposals by need class, subject/entry turns and bounded cost.
pub(super) fn choose_next(
    proposals: &mut Vec<AcquisitionProposal>,
    subject_turns: &std::collections::HashMap<usize, usize>,
    entry_turns: &std::collections::HashMap<usize, usize>,
    capacity: ScheduleCapacity,
) -> Option<ScheduleChoice> {
    let selected = proposals
        .iter()
        .enumerate()
        .filter(|(_, proposal)| reservation(proposal).fits(capacity))
        .min_by(|(_, left), (_, right)| {
            compare_proposals(left, right, subject_turns, entry_turns, capacity)
        })
        .map(|(index, _)| index)?;

    if matches!(proposals[selected].work, AcquisitionWork::Read(_)) {
        return Some(ScheduleChoice {
            proposal: proposals.remove(selected),
            protected_direct: None,
        });
    }

    let probe = &proposals[selected];
    let protected = proposals
        .iter()
        .enumerate()
        .filter(|(index, direct)| {
            *index != selected
                && matches!(direct.work, AcquisitionWork::Read(_))
                && direct.priority >= probe.priority
                && entry_key(direct) != entry_key(probe)
                && reservation(direct).fits(capacity)
        })
        .min_by(|(_, left), (_, right)| {
            compare_pressure(reservation(left), reservation(right), capacity)
                .then_with(|| left.order.cmp(&right.order))
        })
        .map(|(index, _)| index);

    if let Some(direct_index) = protected {
        let probe_reservation = reservation(probe);
        let direct_reservation = reservation(&proposals[direct_index]);
        if !probe_reservation
            .saturating_add(direct_reservation)
            .fits(capacity)
        {
            return Some(ScheduleChoice {
                proposal: proposals.remove(direct_index),
                protected_direct: None,
            });
        }
        let choice = ScheduleChoice {
            proposal: proposals.remove(selected),
            protected_direct: Some(direct_reservation),
        };
        return Some(choice);
    }

    Some(ScheduleChoice {
        proposal: proposals.remove(selected),
        protected_direct: None,
    })
}

impl AcquisitionReservation {
    pub(super) fn fits(self, capacity: ScheduleCapacity) -> bool {
        self.actions <= capacity.actions
            && self.evidence_requests <= capacity.evidence_requests
            && self.intermediate_bytes <= capacity.intermediate_bytes
    }

    fn saturating_add(self, other: Self) -> Self {
        Self {
            actions: self.actions.saturating_add(other.actions),
            evidence_requests: self
                .evidence_requests
                .saturating_add(other.evidence_requests),
            intermediate_bytes: self
                .intermediate_bytes
                .saturating_add(other.intermediate_bytes),
        }
    }
}

fn reservation(proposal: &AcquisitionProposal) -> AcquisitionReservation {
    match &proposal.work {
        AcquisitionWork::Read(request) => AcquisitionReservation {
            actions: 1,
            evidence_requests: 1,
            intermediate_bytes: request.end_byte.saturating_sub(request.start_byte),
        },
        // Reserve the probe, one checked result and its smallest nonempty UTF-8
        // presentation. Unknown source length remains bounded by EvidenceReader.
        AcquisitionWork::Search { .. } => AcquisitionReservation {
            actions: 2,
            evidence_requests: 1,
            intermediate_bytes: 4,
        },
    }
}

fn entry_key(proposal: &AcquisitionProposal) -> (usize, Option<usize>) {
    (proposal.subject, proposal.entry)
}

fn compare_proposals(
    left: &AcquisitionProposal,
    right: &AcquisitionProposal,
    subject_turns: &std::collections::HashMap<usize, usize>,
    entry_turns: &std::collections::HashMap<usize, usize>,
    capacity: ScheduleCapacity,
) -> std::cmp::Ordering {
    right
        .priority
        .cmp(&left.priority)
        .then_with(|| {
            subject_turns
                .get(&left.subject)
                .copied()
                .unwrap_or_default()
                .cmp(
                    &subject_turns
                        .get(&right.subject)
                        .copied()
                        .unwrap_or_default(),
                )
        })
        .then_with(|| {
            left.entry
                .and_then(|entry| entry_turns.get(&entry).copied())
                .unwrap_or_default()
                .cmp(
                    &right
                        .entry
                        .and_then(|entry| entry_turns.get(&entry).copied())
                        .unwrap_or_default(),
                )
        })
        .then_with(|| work_class(&left.work).cmp(&work_class(&right.work)))
        .then_with(|| compare_pressure(reservation(left), reservation(right), capacity))
        .then_with(|| left.order.cmp(&right.order))
}

fn work_class(work: &AcquisitionWork) -> u8 {
    match work {
        AcquisitionWork::Read(_) => 0,
        AcquisitionWork::Search { .. } => 1,
    }
}

fn compare_pressure(
    left: AcquisitionReservation,
    right: AcquisitionReservation,
    capacity: ScheduleCapacity,
) -> std::cmp::Ordering {
    let left = largest_share(left, capacity);
    let right = largest_share(right, capacity);
    (left.0 * right.1).cmp(&(right.0 * left.1))
}

fn largest_share(demand: AcquisitionReservation, capacity: ScheduleCapacity) -> (u128, u128) {
    let mut largest = (0_u128, 1_u128);
    for (need, available) in [
        (demand.actions, capacity.actions),
        (demand.evidence_requests, capacity.evidence_requests),
        (demand.intermediate_bytes, capacity.intermediate_bytes),
    ] {
        if need == 0 || available == 0 {
            continue;
        }
        let candidate = (need as u128, available as u128);
        if candidate.0 * largest.1 > largest.0 * candidate.1 {
            largest = candidate;
        }
    }
    largest
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn need(original: &str, anchors: &[&str]) -> RetrievalNeed {
        RetrievalNeed {
            original: original.to_owned(),
            anchors: anchors.iter().map(|anchor| (*anchor).to_owned()).collect(),
            emphasis: Vec::new(),
        }
    }

    #[test]
    fn cue_interpretation_keeps_original_subjects_and_ignores_quoted_cues() {
        let entries = interpret_need(&need(
            "When does \"exception\" get logged for Order versus Invoice?",
            &["Order", "Invoice"],
        ));
        assert_eq!(entries[0].anchor.as_deref(), Some("Order"));
        assert_eq!(entries[1].anchor.as_deref(), Some("Invoice"));
        assert!(
            entries
                .iter()
                .any(|entry| { entry.subject == 0 && entry.role == NeedRole::Qualification })
        );
        assert!(
            entries
                .iter()
                .any(|entry| { entry.subject == 1 && entry.role == NeedRole::Alternative })
        );
        assert!(
            entries
                .iter()
                .any(|entry| { entry.subject == 1 && entry.role == NeedRole::Qualification })
        );
        assert!(
            entries
                .iter()
                .any(|entry| { entry.subject == 0 && entry.role == NeedRole::Alternative })
        );
        assert_eq!(entries.len(), 6, "each cue applies only to caller subjects");
        assert!(entries.iter().all(|entry| entry.subject < 2));
    }

    #[test]
    fn unrecognized_need_keeps_only_focal_subject_and_explicit_emphasis_wins() {
        let entries = interpret_need(&need("Tell me about Order", &["Order"]));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].role, NeedRole::Focal);

        let mut explicit = need("Tell me about Order", &["Order"]);
        explicit.emphasis.push(NeedRole::Definition);
        let entries = interpret_need(&explicit);
        assert!(
            entries
                .iter()
                .any(|entry| entry.role == NeedRole::Definition)
        );
        assert!(
            !entries
                .iter()
                .any(|entry| entry.role == NeedRole::RelatedSupport)
        );

        explicit.emphasis.push(NeedRole::Qualification);
        explicit.anchors.push("Invoice".into());
        let entries = interpret_need(&explicit);
        assert_eq!(entries.len(), 6);
        assert!(entries.iter().all(|entry| entry.subject < 2));
    }

    #[test]
    fn effect_and_definition_cues_open_only_their_requested_contributions() {
        let effects = interpret_need(&need("Which records are affected by the change?", &[]));
        assert_eq!(
            effects
                .iter()
                .filter(|entry| entry.role == NeedRole::Effect)
                .count(),
            1
        );
        assert!(effects.iter().all(|entry| entry.subject == 0));

        let definitions = interpret_need(&need("What is the definition of an invoice?", &[]));
        assert_eq!(
            definitions
                .iter()
                .filter(|entry| entry.role == NeedRole::Definition)
                .count(),
            1
        );
        assert!(definitions.iter().all(|entry| entry.subject == 0));

        let writes = interpret_need(&need("What does a service write?", &[]));
        assert!(writes.iter().any(|entry| entry.role == NeedRole::Effect));
    }

    fn search(subject: usize, role: NeedRole, priority: u8, order: usize) -> AcquisitionProposal {
        AcquisitionProposal {
            subject,
            entry: Some(order),
            served_entries: vec![order],
            role,
            work: AcquisitionWork::Search {
                query: format!("subject-{subject}"),
            },
            origin: None,
            priority,
            order,
        }
    }

    fn read(
        subject: usize,
        role: NeedRole,
        priority: u8,
        bytes: usize,
        order: usize,
    ) -> AcquisitionProposal {
        AcquisitionProposal {
            subject,
            entry: Some(order),
            served_entries: vec![order],
            role,
            work: AcquisitionWork::Read(EvidenceRequest {
                project: "/workspace".into(),
                relative_path: format!("src/{subject}-{order}.rs").into(),
                expected_sha256: "a".repeat(64),
                start_byte: 0,
                end_byte: bytes,
                expected_start_line: None,
                expected_end_line: None,
            }),
            origin: None,
            priority,
            order,
        }
    }

    #[test]
    fn scheduler_serves_the_least_served_subject_then_entry() {
        let mut proposals = vec![
            search(0, NeedRole::Qualification, 60, 0),
            search(0, NeedRole::Definition, 60, 1),
            search(1, NeedRole::Effect, 60, 2),
        ];
        let subject_turns = HashMap::from([(0, 3), (1, 1)]);
        let entry_turns = HashMap::from([(0, 0), (1, 0), (2, 2)]);
        let choice = choose_next(
            &mut proposals,
            &subject_turns,
            &entry_turns,
            ScheduleCapacity {
                actions: 4,
                evidence_requests: 2,
                intermediate_bytes: 64,
            },
        )
        .expect("a bounded proposal fits");
        assert_eq!(
            choice.proposal.subject, 1,
            "least-served subject goes first"
        );
        assert_eq!(choice.proposal.role, NeedRole::Effect);

        let mut entries = vec![
            search(0, NeedRole::Qualification, 60, 0),
            search(0, NeedRole::Definition, 60, 1),
        ];
        let entry_turns = HashMap::from([(0, 4), (1, 1)]);
        let choice = choose_next(
            &mut entries,
            &HashMap::from([(0, 2)]),
            &entry_turns,
            ScheduleCapacity {
                actions: 3,
                evidence_requests: 1,
                intermediate_bytes: 16,
            },
        )
        .expect("least-served entry fits");
        assert_eq!(choice.proposal.role, NeedRole::Definition);
    }

    #[test]
    fn scheduler_fairness_distinguishes_entries_with_the_same_subject_and_role() {
        let mut proposals = vec![
            search(0, NeedRole::RelatedSupport, 60, 0),
            search(0, NeedRole::RelatedSupport, 60, 1),
        ];
        let choice = choose_next(
            &mut proposals,
            &HashMap::from([(0, 3)]),
            &HashMap::from([(0, 4), (1, 1)]),
            ScheduleCapacity {
                actions: 2,
                evidence_requests: 1,
                intermediate_bytes: 16,
            },
        )
        .expect("both target entries are affordable");
        assert_eq!(choice.proposal.entry, Some(1));
    }

    #[test]
    fn direct_check_vetoes_a_probe_that_cannot_preserve_its_minimum_follow_on() {
        let mut proposals = vec![
            search(0, NeedRole::RelatedSupport, 60, 0),
            read(1, NeedRole::Qualification, 60, 8, 1),
        ];
        let choice = choose_next(
            &mut proposals,
            &HashMap::from([(0, 0), (1, 1)]),
            &HashMap::new(),
            ScheduleCapacity {
                actions: 2,
                evidence_requests: 1,
                intermediate_bytes: 32,
            },
        )
        .expect("the direct witness fits");
        assert_eq!(choice.proposal.subject, 1);
        assert!(matches!(choice.proposal.work, AcquisitionWork::Read(_)));
        assert!(choice.protected_direct.is_none());

        let mut same_subject = vec![
            search(0, NeedRole::RelatedSupport, 60, 0),
            read(0, NeedRole::Qualification, 60, 8, 1),
        ];
        let choice = choose_next(
            &mut same_subject,
            &HashMap::new(),
            &HashMap::new(),
            ScheduleCapacity {
                actions: 2,
                evidence_requests: 1,
                intermediate_bytes: 32,
            },
        )
        .expect("a distinct purpose in the same subject is protected");
        assert_eq!(choice.proposal.role, NeedRole::Qualification);

        let mut same_role_targets = vec![
            search(0, NeedRole::RelatedSupport, 60, 0),
            read(0, NeedRole::RelatedSupport, 60, 8, 1),
        ];
        let choice = choose_next(
            &mut same_role_targets,
            &HashMap::new(),
            &HashMap::from([(0, 0), (1, 1)]),
            ScheduleCapacity {
                actions: 2,
                evidence_requests: 1,
                intermediate_bytes: 32,
            },
        )
        .expect("a direct witness for a different same-role entry is protected");
        assert_eq!(choice.proposal.entry, Some(1));
        assert!(matches!(choice.proposal.work, AcquisitionWork::Read(_)));
    }

    #[test]
    fn affordable_probe_leaves_a_reserved_direct_check_and_pressure_breaks_direct_ties() {
        let mut proposals = vec![
            search(0, NeedRole::RelatedSupport, 60, 0),
            read(1, NeedRole::Qualification, 60, 8, 1),
        ];
        let choice = choose_next(
            &mut proposals,
            &HashMap::from([(0, 0), (1, 1)]),
            &HashMap::new(),
            ScheduleCapacity {
                actions: 3,
                evidence_requests: 2,
                intermediate_bytes: 16,
            },
        )
        .expect("probe and protected check both fit");
        assert!(matches!(
            choice.proposal.work,
            AcquisitionWork::Search { .. }
        ));
        assert_eq!(
            choice.protected_direct,
            Some(AcquisitionReservation {
                actions: 1,
                evidence_requests: 1,
                intermediate_bytes: 8,
            })
        );

        let mut direct = vec![
            read(0, NeedRole::Qualification, 60, 8, 0),
            read(0, NeedRole::Definition, 60, 4, 1),
        ];
        let choice = choose_next(
            &mut direct,
            &HashMap::new(),
            &HashMap::new(),
            ScheduleCapacity {
                actions: 4,
                evidence_requests: 4,
                intermediate_bytes: 10,
            },
        )
        .expect("both direct checks fit individually");
        assert_eq!(choice.proposal.role, NeedRole::Definition);
    }
}
