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
    pub(super) role: NeedRole,
    pub(super) work: AcquisitionWork,
    pub(super) origin: Option<CandidateOrigin>,
    pub(super) explicit: bool,
    pub(super) expected_gain: u8,
    pub(super) estimated_cost: u8,
    pub(super) order: usize,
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

/// Selects a worthwhile proposal while rotating across subjects with live work.
pub(super) fn choose_next(
    proposals: &mut Vec<AcquisitionProposal>,
    last_subject: Option<usize>,
) -> Option<AcquisitionProposal> {
    let viable = proposals
        .iter()
        .enumerate()
        .filter(|(_, proposal)| proposal.expected_gain > proposal.estimated_cost)
        .collect::<Vec<_>>();
    if viable.is_empty() {
        return None;
    }
    let mut subjects = viable
        .iter()
        .map(|(_, proposal)| proposal.subject)
        .collect::<Vec<_>>();
    subjects.sort_unstable();
    subjects.dedup();
    let subject = last_subject
        .and_then(|last| subjects.iter().copied().find(|candidate| *candidate > last))
        .or_else(|| subjects.first().copied())?;
    let selected = viable
        .into_iter()
        .filter(|(_, proposal)| proposal.subject == subject)
        .max_by_key(|(_, proposal)| {
            (
                proposal
                    .expected_gain
                    .saturating_sub(proposal.estimated_cost),
                proposal.explicit,
                std::cmp::Reverse(proposal.estimated_cost),
                std::cmp::Reverse(proposal.order),
            )
        })
        .map(|(index, _)| index)?;
    Some(proposals.remove(selected))
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn scheduler_rotates_subjects_and_stops_when_marginal_gain_loses_to_cost() {
        let proposal = |subject, role, gain, cost, order| AcquisitionProposal {
            subject,
            role,
            work: AcquisitionWork::Search {
                query: format!("subject-{subject}"),
            },
            origin: None,
            explicit: false,
            expected_gain: gain,
            estimated_cost: cost,
            order,
        };
        let mut proposals = vec![
            proposal(0, NeedRole::Qualification, 80, 10, 0),
            proposal(0, NeedRole::Definition, 70, 10, 1),
            proposal(1, NeedRole::Effect, 70, 10, 2),
        ];
        let first = choose_next(&mut proposals, None).expect("first worthwhile proposal");
        let second = choose_next(&mut proposals, Some(first.subject)).expect("fair next subject");
        assert_eq!((first.subject, second.subject), (0, 1));

        let mut unworthy = vec![proposal(0, NeedRole::RelatedSupport, 4, 5, 3)];
        assert!(choose_next(&mut unworthy, None).is_none());
    }
}
