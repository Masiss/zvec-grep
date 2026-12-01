//! Opt-in, versioned stage trace for the fragment-selection → direct-file → writer path.
//!
//! Enabled only when `ZVEC_RAG_STAGE_TRACE` is a recognised true value **and**
//! `ZVEC_DISCOVERY_TRACE_FILE` is set. The rows are appended under a new stage
//! tag, so every existing discovery stage keeps its name, order and meaning.
//! Selecting is not instrumented inside the utility closure; this module only
//! records the decisions the selector already made.

use std::env;

use serde_json::{Value, json};

use crate::api::context::result::ContextItem;

use super::context::context_byte_offsets;

/// New, versioned stage tag. Existing stages are untouched.
pub(super) const STAGE: &str = "rag_stage_trace_v1";
/// Hard bound from C6: at most one row per candidate/decision per case.
pub(super) const ROW_CAP: usize = 1000;

/// Why `clip_fragment_overlap` returned an item unchanged, or what it removed.
#[derive(Clone, Debug, Default)]
pub(super) struct ClipReport {
    /// Set when the item could not be clipped and was returned unchanged.
    pub fail_closed: Option<&'static str>,
    /// True when at least one selected item overlapped this candidate.
    pub blocked: bool,
    /// Absolute source ranges removed by clipping, in source coordinates.
    pub removed: Vec<(usize, usize)>,
}

impl ClipReport {
    pub(super) const fn fail(reason: &'static str) -> Self {
        Self {
            fail_closed: Some(reason),
            blocked: false,
            removed: Vec::new(),
        }
    }

    fn label(&self) -> &'static str {
        self.fail_closed
            .unwrap_or(if self.blocked { "blocked" } else { "none" })
    }
}

/// Which acceptance pass offered the candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AcceptPass {
    Baseline,
    /// Targeted-evidence reserve actions plus the baseline actions.
    A0,
    /// Answerability reserve actions plus the accepted A0 pack.
    Final,
    /// Speculative answerability trial pack; never recorded in the stage trace.
    Trial,
}

impl AcceptPass {
    const fn label(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::A0 => "a0",
            Self::Final => "final",
            Self::Trial => "trial",
        }
    }
}

struct KeptPiece {
    start: usize,
    end: usize,
    bytes: usize,
    role: String,
}

struct DroppedPiece {
    start: usize,
    end: usize,
    bytes: usize,
    reason: &'static str,
}

struct EventTrace {
    pass: &'static str,
    outcome: &'static str,
    requested_range: Option<(usize, usize)>,
    requested_bytes: usize,
    kept: Vec<KeptPiece>,
    dropped: Vec<DroppedPiece>,
    clip: &'static str,
    removed: Vec<(usize, usize)>,
}

struct CandidateTrace {
    index: usize,
    fragment_id: Option<String>,
    entity_id: Option<String>,
    path: String,
    file_sha256: Option<String>,
    source_range: Option<(usize, usize)>,
    content_range: String,
    rank: usize,
    content_bytes: usize,
    merged_duplicates: usize,
    visits: usize,
    events: Vec<EventTrace>,
}

pub(super) struct StageTrace {
    enabled: bool,
    cap: usize,
    candidates: Vec<CandidateTrace>,
    extra: Vec<Value>,
    overflow: bool,
}

impl StageTrace {
    pub(super) fn new() -> Self {
        let enabled = super::selection::flag("ZVEC_RAG_STAGE_TRACE")
            && env::var_os("ZVEC_DISCOVERY_TRACE_FILE").is_some();
        Self::with_capacity(enabled, ROW_CAP)
    }

    pub(super) fn disabled() -> Self {
        Self::with_capacity(false, ROW_CAP)
    }

    fn with_capacity(enabled: bool, cap: usize) -> Self {
        Self {
            enabled,
            cap,
            candidates: Vec::new(),
            extra: Vec::new(),
            overflow: false,
        }
    }

    #[cfg(test)]
    pub(super) fn test_trace(cap: usize) -> Self {
        Self::with_capacity(true, cap)
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn mark_overflow(&mut self) {
        self.overflow = true;
    }

    fn data_row_limit(&self) -> usize {
        self.cap.saturating_sub(1)
    }

    fn has_data_row_capacity(&self) -> bool {
        let limit = self.data_row_limit();
        self.candidates.len() < limit
            && self.extra.len() < limit.saturating_sub(self.candidates.len())
    }

    fn can_push_extra(&mut self) -> bool {
        if self.has_data_row_capacity() {
            return true;
        }
        self.overflow = true;
        false
    }

    /// Records one canonical candidate before any selection decision.
    pub(super) fn candidate(&mut self, index: usize, item: &ContextItem) {
        if !self.enabled {
            return;
        }
        if !self.has_data_row_capacity() {
            self.overflow = true;
            return;
        }
        self.candidates.push(CandidateTrace {
            index,
            fragment_id: item.fragment_id.clone(),
            entity_id: item.entity_id.clone(),
            path: item.relative_path.display().to_string(),
            file_sha256: item.file_sha256.clone(),
            source_range: context_byte_offsets(&item.content_range),
            content_range: format!("{:?}", item.content_range),
            rank: item.rank,
            content_bytes: item.content.len(),
            merged_duplicates: 0,
            visits: 0,
            events: Vec::new(),
        });
    }

    /// Records a duplicate identity merged into an earlier canonical candidate.
    pub(super) fn merge_duplicate(&mut self, index: usize) {
        if !self.enabled {
            return;
        }
        if let Some(candidate) = self.candidates.get_mut(index) {
            candidate.merged_duplicates += 1;
        }
    }

    /// Records one acceptance pass for one candidate.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn visit(
        &mut self,
        index: usize,
        pass: AcceptPass,
        requested_range: Option<(usize, usize)>,
        requested_bytes: usize,
        clip: &ClipReport,
        kept: &[(usize, usize, usize, String)],
        dropped: &[(usize, usize, usize, &'static str)],
    ) {
        if pass == AcceptPass::Trial || !self.enabled {
            return;
        }
        let Some(candidate) = self.candidates.get_mut(index) else {
            self.overflow = true;
            return;
        };
        candidate.visits += 1;
        let outcome = if kept.is_empty() {
            "rejected"
        } else if dropped.is_empty() {
            "accepted"
        } else {
            "partially_accepted"
        };
        candidate.events.push(EventTrace {
            pass: pass.label(),
            outcome,
            requested_range,
            requested_bytes,
            kept: kept
                .iter()
                .map(|(start, end, bytes, role)| KeptPiece {
                    start: *start,
                    end: *end,
                    bytes: *bytes,
                    role: role.clone(),
                })
                .collect(),
            dropped: dropped
                .iter()
                .map(|(start, end, bytes, reason)| DroppedPiece {
                    start: *start,
                    end: *end,
                    bytes: *bytes,
                    reason,
                })
                .collect(),
            clip: clip.label(),
            removed: clip.removed.clone(),
        });
    }

    /// Appends a non-candidate row without constructing it when tracing is off or full.
    pub(super) fn extra_lazy(&mut self, row: impl FnOnce() -> Value) {
        if !self.enabled || !self.can_push_extra() {
            return;
        }
        self.extra.push(row());
    }

    /// Summary of the selected base set, emitted before the direct-file overlay.
    pub(super) fn selector_summary(
        &mut self,
        items: &[ContextItem],
        offered: usize,
        selection_instrumented: bool,
    ) {
        if !self.enabled {
            return;
        }
        let mut without_offsets = Vec::new();
        for item in items {
            if context_byte_offsets(&item.content_range).is_none() {
                without_offsets.push(json!({
                    "path": item.relative_path.display().to_string(),
                    "content_range": format!("{:?}", item.content_range),
                    "bytes": item.content.len(),
                }));
            }
        }
        let (candidates, accepted, rejected, never_visited) = if selection_instrumented {
            let mut fates = (0usize, 0usize, 0usize);
            for candidate in &self.candidates {
                match Self::fate(candidate) {
                    "accepted" => fates.0 += 1,
                    "rejected" => fates.1 += 1,
                    "never_visited" => fates.2 += 1,
                    _ => self.overflow = true,
                }
            }
            (
                Some(self.candidates.len()),
                Some(fates.0),
                Some(fates.1),
                Some(fates.2),
            )
        } else {
            (None, None, None, None)
        };
        self.extra_lazy(|| {
            json!({
                "row": "selector_summary",
                "v": 1,
                "offered": offered,
                "selection_instrumented": selection_instrumented,
                "items": items.len(),
                "bytes": items.iter().map(|item| item.content.len()).sum::<usize>(),
                "items_without_offsets": without_offsets,
                "fragment_items": items.iter().filter(|item| item.fragment_id.is_some()).count(),
                "direct_items": items.iter().filter(|item| item.fragment_id.is_none()).count(),
                "candidates": candidates,
                "accepted": accepted,
                "rejected": rejected,
                "never_visited": never_visited,
            })
        });
    }

    /// Later acceptance passes own the terminal decision. A candidate can be
    /// offered more than once in the same pass when one action split into
    /// several pieces, so every event of the latest pass is terminal.
    fn pass_priority(pass: &str) -> u8 {
        match pass {
            "final" => 3,
            "a0" => 2,
            "baseline" => 1,
            _ => 0,
        }
    }

    fn terminal_pass(candidate: &CandidateTrace) -> Option<&'static str> {
        candidate
            .events
            .iter()
            .max_by_key(|event| Self::pass_priority(event.pass))
            .map(|event| event.pass)
    }

    fn terminal_events<'a>(candidate: &'a CandidateTrace) -> Vec<&'a EventTrace> {
        let Some(pass) = Self::terminal_pass(candidate) else {
            return Vec::new();
        };
        candidate
            .events
            .iter()
            .filter(|event| event.pass == pass)
            .collect()
    }

    fn fate(candidate: &CandidateTrace) -> &'static str {
        if candidate.visits == 0 {
            return "never_visited";
        }
        if Self::terminal_events(candidate)
            .iter()
            .any(|event| !event.kept.is_empty())
        {
            "accepted"
        } else {
            "rejected"
        }
    }

    fn reason(candidate: &CandidateTrace) -> Option<String> {
        if candidate.visits == 0 {
            return Some("pool_not_reached".to_owned());
        }
        if Self::fate(candidate) == "accepted" {
            return None;
        }
        let terminal = Self::terminal_events(candidate);
        if let Some(dropped) = terminal.iter().find_map(|event| event.dropped.first()) {
            return Some(dropped.reason.to_owned());
        }
        terminal.iter().find_map(|event| match event.clip {
            "none" => None,
            other => Some(other.to_owned()),
        })
    }

    fn candidate_row(candidate: &CandidateTrace) -> Value {
        let events = candidate
            .events
            .iter()
            .map(|event| {
                json!({
                    "pass": event.pass,
                    "outcome": event.outcome,
                    "requested_range": event.requested_range.map(|(start, end)| [start, end]),
                    "requested_bytes": event.requested_bytes,
                    "kept": event.kept.iter().map(|piece| json!({
                        "range": [piece.start, piece.end],
                        "bytes": piece.bytes,
                        "role": piece.role,
                    })).collect::<Vec<_>>(),
                    "dropped": event.dropped.iter().map(|piece| json!({
                        "range": [piece.start, piece.end],
                        "bytes": piece.bytes,
                        "reason": piece.reason,
                    })).collect::<Vec<_>>(),
                    "clip": event.clip,
                    "removed": event.removed.iter().map(|(start, end)| [*start, *end]).collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>();
        let fate = Self::fate(candidate);
        let terminal = Self::terminal_events(candidate);
        let terminal_pass = Self::terminal_pass(candidate);
        let terminal_kept = terminal
            .iter()
            .flat_map(|event| event.kept.iter())
            .collect::<Vec<_>>();
        let terminal_dropped = terminal
            .iter()
            .flat_map(|event| event.dropped.iter())
            .collect::<Vec<_>>();
        let terminal_outcome = if candidate.visits == 0 {
            "never_visited"
        } else if terminal_kept.is_empty() {
            "rejected"
        } else if terminal_dropped.is_empty() {
            "accepted"
        } else {
            "partially_accepted"
        };
        let role = terminal_kept.first().map(|piece| piece.role.clone());
        json!({
            "row": "candidate",
            "v": 1,
            "candidate": candidate.index,
            "fragment_id": candidate.fragment_id,
            "entity_id": candidate.entity_id,
            "path": candidate.path,
            "file_sha256": candidate.file_sha256,
            "source_range": candidate.source_range.map(|(start, end)| [start, end]),
            "content_range": candidate.content_range,
            "rank": candidate.rank,
            "content_bytes": candidate.content_bytes,
            "merged_duplicates": candidate.merged_duplicates,
            "visits": candidate.visits,
            "fate": fate,
            "reason": Self::reason(candidate),
            "role": role,
            "terminal_pass": terminal_pass,
            "terminal_outcome": terminal_outcome,
            "terminal_kept": terminal_kept.iter().map(|piece| json!({
                "range": [piece.start, piece.end],
                "bytes": piece.bytes,
                "role": piece.role,
            })).collect::<Vec<_>>(),
            "terminal_dropped": terminal_dropped.iter().map(|piece| json!({
                "range": [piece.start, piece.end],
                "bytes": piece.bytes,
                "reason": piece.reason,
            })).collect::<Vec<_>>(),
            "events": events,
        })
    }

    /// Renders all rows without writing. The caller may flush them to the trace file.
    pub(super) fn render_rows(&self) -> (Vec<Value>, bool) {
        let mut rows = self
            .candidates
            .iter()
            .map(Self::candidate_row)
            .collect::<Vec<_>>();
        rows.extend(self.extra.iter().cloned());
        let limit = self.data_row_limit();
        let overflow = self.overflow || rows.len() > limit;
        rows.truncate(limit);
        let emitted = rows.len();
        rows.push(json!({
            "row": "summary",
            "v": 1,
            "candidates": self.candidates.len(),
            "rows_emitted": emitted,
            "overflow": overflow,
            "cap": self.cap,
        }));
        (rows, overflow)
    }

    /// Writes the versioned stage rows after every other stage has been emitted.
    pub(super) fn flush(&mut self) {
        if !self.enabled {
            return;
        }
        let (rows, _) = self.render_rows();
        super::pipeline::dump_stage(STAGE, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_overflow_is_bounded_and_marked() {
        let mut trace = StageTrace::test_trace(3);
        for _ in 0..4 {
            trace.extra_lazy(|| json!({"row": "probe"}));
        }
        let (rows, overflow) = trace.render_rows();
        assert!(overflow, "overflow must be explicit");
        assert!(rows.len() <= 3, "rows must stay within the cap");
        let summary = rows.last().expect("summary row");
        assert_eq!(summary["row"], "summary");
        assert_eq!(summary["overflow"], true);
        assert!(summary["rows_emitted"].as_u64().unwrap_or(9) <= 2);
    }

    #[test]
    fn selector_summary_reports_measured_fragment_fates() {
        let mut trace = StageTrace::test_trace(10);
        trace.selector_summary(&[], 0, true);
        let row = trace.extra.last().expect("selector summary");
        assert_eq!(row["selection_instrumented"], true);
        assert_eq!(row["candidates"], 0);
        assert_eq!(row["accepted"], 0);
        assert_eq!(row["rejected"], 0);
        assert_eq!(row["never_visited"], 0);
    }

    #[test]
    fn selector_summary_marks_unsupported_fates_unknown() {
        let mut trace = StageTrace::test_trace(10);
        trace.selector_summary(&[], 0, false);
        let row = trace.extra.last().expect("selector summary");
        assert_eq!(row["selection_instrumented"], false);
        assert!(row["candidates"].is_null());
        assert!(row["accepted"].is_null());
        assert!(row["rejected"].is_null());
        assert!(row["never_visited"].is_null());
    }

    #[test]
    fn trial_visit_is_ignored_even_when_enabled() {
        let mut trace = StageTrace::test_trace(10);
        trace.candidates.push(CandidateTrace {
            index: 0,
            fragment_id: None,
            entity_id: None,
            path: "x".to_owned(),
            file_sha256: None,
            source_range: None,
            content_range: "0..1".to_owned(),
            rank: 1,
            content_bytes: 1,
            merged_duplicates: 0,
            visits: 0,
            events: Vec::new(),
        });
        trace.visit(
            0,
            AcceptPass::Trial,
            None,
            0,
            &ClipReport::default(),
            &[],
            &[],
        );
        assert_eq!(trace.candidates[0].visits, 0);
        assert!(trace.candidates[0].events.is_empty());
        assert!(!trace.overflow);
    }

    #[test]
    fn terminal_fields_include_all_events_from_highest_priority_pass() {
        let mut trace = StageTrace::test_trace(10);
        trace.candidates.push(CandidateTrace {
            index: 0,
            fragment_id: Some("f".to_owned()),
            entity_id: None,
            path: "x".to_owned(),
            file_sha256: None,
            source_range: None,
            content_range: "0..4".to_owned(),
            rank: 1,
            content_bytes: 4,
            merged_duplicates: 0,
            visits: 0,
            events: Vec::new(),
        });
        trace.visit(
            0,
            AcceptPass::Baseline,
            None,
            4,
            &ClipReport::default(),
            &[],
            &[(0, 4, 4, "byte_cap")],
        );
        trace.visit(
            0,
            AcceptPass::Final,
            None,
            4,
            &ClipReport::default(),
            &[(0, 2, 2, "Definition".into())],
            &[],
        );
        trace.visit(
            0,
            AcceptPass::Final,
            None,
            2,
            &ClipReport::default(),
            &[(2, 4, 2, "Body".into())],
            &[(4, 4, 0, "byte_cap")],
        );
        let row = StageTrace::candidate_row(&trace.candidates[0]);
        assert_eq!(row["terminal_pass"], "final");
        assert_eq!(row["fate"], "accepted");
        assert_eq!(
            row["terminal_kept"]
                .as_array()
                .expect("terminal_kept array")
                .len(),
            2
        );
        assert_eq!(
            row["terminal_dropped"]
                .as_array()
                .expect("terminal_dropped array")
                .len(),
            1
        );
        assert_eq!(row["terminal_outcome"], "partially_accepted");
    }

    #[test]
    fn partial_accept_has_accepted_fate_and_null_reason() {
        let mut trace = StageTrace::test_trace(10);
        trace.candidates.push(CandidateTrace {
            index: 0,
            fragment_id: None,
            entity_id: None,
            path: "x".to_owned(),
            file_sha256: None,
            source_range: None,
            content_range: "0..4".to_owned(),
            rank: 1,
            content_bytes: 4,
            merged_duplicates: 0,
            visits: 0,
            events: Vec::new(),
        });
        trace.visit(
            0,
            AcceptPass::Final,
            None,
            4,
            &ClipReport::default(),
            &[(0, 2, 2, "Definition".to_owned())],
            &[(2, 4, 2, "byte_cap")],
        );
        let row = StageTrace::candidate_row(&trace.candidates[0]);
        assert_eq!(row["fate"], "accepted");
        assert_eq!(row["terminal_outcome"], "partially_accepted");
        assert!(row["reason"].is_null());
    }

    #[test]
    fn disabled_trace_does_not_invoke_extra_closure() {
        let mut trace = StageTrace::disabled();
        let mut invoked = false;
        trace.extra_lazy(|| {
            invoked = true;
            json!({"row": "probe"})
        });
        assert!(!invoked);
    }

    #[test]
    fn trace_with_room_does_not_overflow() {
        let mut trace = StageTrace::test_trace(5);
        trace.extra_lazy(|| json!({"row": "probe"}));
        let (rows, overflow) = trace.render_rows();
        assert!(!overflow);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["row"], "summary");
    }
}
