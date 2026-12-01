//! Opt-in exact-file/header evidence prefix for the frozen direct-file v1 policy.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use crate::api::context::result::{
    ContentRange, ContextContentRole, ContextItem, ContextItemKind, ContextItemStatus,
    ContextQueryGroupMatch, ContextSelectionReason, MatchedBy,
};
use crate::api::evidence::{
    EvidenceBudget, EvidencePack, EvidenceRequest, assemble, read_source_snapshot,
};
use serde_json::json;

use super::ranking::explicit_identifiers;
use super::stage_trace::StageTrace;

const MAX_FILES: usize = 2;
const MAX_WINDOW_BYTES: usize = 1024;
const MAX_WINDOW_BYTES_LIMIT: usize = 12 * 1024;
const MAX_PACK_BYTES: usize = 24 * 1024;
const MAX_PACK_ITEMS: usize = 64;

fn trace_byte_sum(mut bytes: impl Iterator<Item = usize>, trace: &mut StageTrace) -> Option<usize> {
    bytes.try_fold(0usize, usize::checked_add).or_else(|| {
        trace.mark_overflow();
        None
    })
}

pub(super) fn enabled() -> bool {
    super::selection::flag("ZVEC_RAG_DIRECT_FILE_HEADERS")
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct DirectWindow {
    path: PathBuf,
    identifier: String,
    sha256: String,
    start: usize,
    end: usize,
}

type Intervals = HashMap<(PathBuf, String), Vec<(usize, usize)>>;

struct TransformedPack {
    pack: EvidencePack,
    changed: bool,
    /// Source C0 pack item for each output; direct windows have no source item.
    origins: Vec<Option<usize>>,
}

/// Returns the baseline unchanged when no direct window adds coverage.
#[cfg(test)]
pub(super) fn apply_direct_file_headers(
    root: &Path,
    query: &str,
    file_paths: &[PathBuf],
    base: &EvidencePack,
) -> (EvidencePack, bool) {
    let mut trace = StageTrace::disabled();
    let transformed = apply_direct_file_pack(root, query, file_paths, base, &mut trace, None, None);
    (transformed.pack, transformed.changed)
}

/// Applies the policy to returned context items, independently of pack output.
pub(super) fn apply_direct_file_items(
    root: &Path,
    query: &str,
    file_paths: &[PathBuf],
    items: &[ContextItem],
    direct_group: Option<&ContextQueryGroupMatch>,
    trace: &mut StageTrace,
) -> (Vec<ContextItem>, bool, usize) {
    let mut requests = Vec::new();
    let mut source_indices = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let Some((start, end)) = range_offsets(&item.content_range) else {
            continue;
        };
        requests.push(EvidenceRequest {
            project: "rag".to_owned(),
            relative_path: item.relative_path.clone(),
            expected_sha256: item.file_sha256.clone().unwrap_or_default(),
            start_byte: start,
            end_byte: end,
            expected_start_line: item.content_range.start_line(),
            expected_end_line: item.content_range.end_line(),
        });
        source_indices.push(index);
    }
    let base = match assemble(
        root,
        &requests,
        EvidenceBudget {
            max_bytes: usize::MAX,
            max_items: requests.len().max(1),
        },
    ) {
        Ok(base) => base,
        Err(error) => {
            if trace.is_enabled() {
                let counts = OverlayCounts {
                    base_missing_offsets: Some(
                        items
                            .iter()
                            .filter(|item| range_offsets(&item.content_range).is_none())
                            .count(),
                    ),
                    output_items: Some(items.len()),
                    output_bytes: trace_byte_sum(
                        items.iter().map(|item| item.content.len()),
                        trace,
                    ),
                    ..OverlayCounts::default()
                };
                emit_overlay_summary(
                    trace,
                    "base_assemble_error",
                    false,
                    &counts,
                    Some(error.to_string()),
                );
            }
            trace_output_items(trace, items);
            return (items.to_vec(), false, 0);
        }
    };
    if !base.gaps.is_empty() || base.items.len() != requests.len() {
        if trace.is_enabled() {
            let counts = OverlayCounts {
                base_items: Some(base.items.len()),
                base_item_bytes: trace_byte_sum(
                    base.items.iter().map(|item| item.content.len()),
                    trace,
                ),
                base_missing_offsets: Some(
                    items
                        .iter()
                        .filter(|item| range_offsets(&item.content_range).is_none())
                        .count(),
                ),
                base_assemble_deduplicated: Some(base.deduplicated),
                output_items: Some(items.len()),
                output_bytes: trace_byte_sum(items.iter().map(|item| item.content.len()), trace),
                ..OverlayCounts::default()
            };
            emit_overlay_summary(
                trace,
                "base_gaps_or_item_count_mismatch",
                false,
                &counts,
                Some(format!(
                    "gaps={} base_items={} requests={}",
                    base.gaps.len(),
                    base.items.len(),
                    requests.len()
                )),
            );
        }
        trace_output_items(trace, items);
        return (items.to_vec(), false, 0);
    }
    let transformed = apply_direct_file_pack(
        root,
        query,
        file_paths,
        &base,
        trace,
        Some(source_indices.as_slice()),
        Some(items),
    );
    if !transformed.changed {
        trace_output_items(trace, items);
        return (items.to_vec(), false, 0);
    }
    let deduplicated = transformed.pack.deduplicated;
    let mut output = Vec::with_capacity(transformed.pack.items.len());
    for (evidence, origin) in transformed.pack.items.into_iter().zip(transformed.origins) {
        let item = if let Some(base_index) = origin {
            let mut item = items[source_indices[base_index]].clone();
            item.content = evidence.content;
            item.content_range = evidence.range.clone();
            item.excerpt_range = Some(evidence.range);
            item.match_ranges.clear();
            item.file_sha256 = Some(evidence.source_sha256);
            item.status = ContextItemStatus::Fresh;
            item
        } else {
            direct_context_item(root, evidence, direct_group)
        };
        output.push(item);
    }
    for (index, item) in output.iter_mut().enumerate() {
        item.rank = index + 1;
    }
    trace_output_items(trace, &output);
    (output, true, deduplicated)
}

/// One versioned row per delivered item, with its overlay origin.
fn trace_output_items(trace: &mut StageTrace, items: &[ContextItem]) {
    if !trace.is_enabled() {
        return;
    }
    for (order, item) in items.iter().enumerate() {
        let Some((start, end)) = range_offsets(&item.content_range) else {
            continue;
        };
        trace.extra_lazy(|| {
            json!({
                "row": "overlay_output_item",
                "v": 1,
                "order": order,
                "origin": if item.fragment_id.is_some() { "fragment" } else { "direct" },
                "path": item.relative_path.display().to_string(),
                "range": [start, end],
                "bytes": item.content.len(),
            })
        });
    }
}

#[derive(Default)]
struct OverlayCounts {
    windows_offered: Option<usize>,
    direct_offered_bytes: Option<usize>,
    direct_admitted_bytes: Option<usize>,
    direct_trimmed_bytes: Option<usize>,
    direct_cap_dropped_bytes: Option<usize>,
    base_items: Option<usize>,
    base_item_bytes: Option<usize>,
    base_retained_bytes: Option<usize>,
    base_covered_bytes: Option<usize>,
    base_capacity_dropped_bytes: Option<usize>,
    base_missing_offsets: Option<usize>,
    base_fully_covered: Option<usize>,
    base_partial: Option<usize>,
    base_capacity_dropped_items: Option<usize>,
    base_assemble_deduplicated: Option<usize>,
    skip_increments: Option<usize>,
    pack_deduplicated: Option<usize>,
    output_items: Option<usize>,
    output_bytes: Option<usize>,
}

fn add_count(count: &mut Option<usize>, value: usize, trace: &mut StageTrace) {
    let Some(current) = *count else {
        return;
    };
    match current.checked_add(value) {
        Some(total) => *count = Some(total),
        None => {
            *count = None;
            trace.mark_overflow();
        }
    }
}

/// Folds a trace-only local accumulator into an aggregate counter.
///
/// `None` only ever means the local sum overflowed, so the aggregate is
/// invalidated with it instead of accepting a wrapped partial sum.
fn absorb_count(target: &mut Option<usize>, local: Option<usize>, trace: &mut StageTrace) {
    match local {
        Some(value) => add_count(target, value, trace),
        None => *target = None,
    }
}

#[cfg(test)]
mod accounting_tests {
    use super::*;

    #[test]
    fn counter_overflow_invalidates_trace_and_nulls_counter() {
        let mut trace = StageTrace::test_trace(4);
        let mut counter = Some(usize::MAX);
        add_count(&mut counter, 1, &mut trace);
        assert_eq!(counter, None);
        let (_, overflow) = trace.render_rows();
        assert!(overflow);
    }
}

fn emit_overlay_summary(
    trace: &mut StageTrace,
    reason: &'static str,
    changed: bool,
    counts: &OverlayCounts,
    detail: Option<String>,
) {
    trace.extra_lazy(|| {
        json!({
            "row": "overlay_summary",
            "v": 1,
            "reason": reason,
            "changed": changed,
            "detail": detail,
            "windows_offered": counts.windows_offered,
            "direct_offered_bytes": counts.direct_offered_bytes,
            "direct_admitted_bytes": counts.direct_admitted_bytes,
            "direct_trimmed_bytes": counts.direct_trimmed_bytes,
            "direct_cap_dropped_bytes": counts.direct_cap_dropped_bytes,
            "base_items": counts.base_items,
            "base_item_bytes": counts.base_item_bytes,
            "base_retained_bytes": counts.base_retained_bytes,
            "base_covered_bytes": counts.base_covered_bytes,
            "base_capacity_dropped_bytes": counts.base_capacity_dropped_bytes,
            "base_missing_offsets": counts.base_missing_offsets,
            "base_fully_covered": counts.base_fully_covered,
            "base_partial": counts.base_partial,
            "base_capacity_dropped_items": counts.base_capacity_dropped_items,
            "base_assemble_deduplicated": counts.base_assemble_deduplicated,
            "skip_increments": counts.skip_increments,
            "pack_deduplicated": counts.pack_deduplicated,
            "output_items": counts.output_items,
            "output_bytes": counts.output_bytes,
        })
    });
}

fn direct_context_item(
    root: &Path,
    evidence: crate::api::evidence::EvidenceItem,
    direct_group: Option<&ContextQueryGroupMatch>,
) -> ContextItem {
    ContextItem {
        kind: ContextItemKind::LexicalMatch,
        rank: 0,
        absolute_path: root.join(&evidence.relative_path),
        relative_path: evidence.relative_path,
        range: evidence.range.clone(),
        excerpt_range: Some(evidence.range.clone()),
        content_range: evidence.range,
        match_ranges: Vec::new(),
        content: evidence.content,
        outline: None,
        content_role: Some(ContextContentRole::Source),
        status: ContextItemStatus::Fresh,
        score: None,
        matched_by: MatchedBy::Lexical,
        metadata: None,
        entity_id: None,
        fragment_id: None,
        file_sha256: Some(evidence.source_sha256),
        container: None,
        trace: None,
        query_groups: direct_group.cloned().into_iter().collect(),
        selection_reason: Some(ContextSelectionReason::Coverage),
        coverage_group: direct_group.map(|group| group.id.clone()),
    }
}

fn apply_direct_file_pack(
    root: &Path,
    query: &str,
    file_paths: &[PathBuf],
    base: &EvidencePack,
    trace: &mut StageTrace,
    source_indices: Option<&[usize]>,
    unchanged_items: Option<&[ContextItem]>,
) -> TransformedPack {
    let tracing = trace.is_enabled();
    let Some(windows) = direct_windows(root, query, file_paths) else {
        if trace.is_enabled() {
            let counts = OverlayCounts {
                windows_offered: Some(0),
                direct_offered_bytes: Some(0),
                direct_admitted_bytes: Some(0),
                direct_trimmed_bytes: Some(0),
                direct_cap_dropped_bytes: Some(0),
                base_missing_offsets: Some(unchanged_items.map_or_else(
                    || {
                        base.items
                            .iter()
                            .filter(|item| range_offsets(&item.range).is_none())
                            .count()
                    },
                    |items| {
                        items
                            .iter()
                            .filter(|item| range_offsets(&item.content_range).is_none())
                            .count()
                    },
                )),
                skip_increments: Some(0),
                // Only *transformed* base rows are counted here. This path returns
                // the unchanged pack without emitting any `overlay_base_item` row,
                // and the analysis contract reconstructs the base total as
                // `base_items + unchanged_items`. Reporting the pack total here
                // double-counts the unchanged items and breaks
                // `overlay_summary.base_items == emitted base rows`.
                base_items: Some(0),
                base_item_bytes: Some(0),
                base_retained_bytes: Some(0),
                base_covered_bytes: Some(0),
                base_capacity_dropped_bytes: Some(0),
                base_assemble_deduplicated: Some(base.deduplicated),
                pack_deduplicated: Some(base.deduplicated),
                output_items: unchanged_items
                    .map(|items| items.len())
                    .or(Some(base.items.len())),
                output_bytes: trace_byte_sum(
                    unchanged_items
                        .map_or_else(
                            || {
                                base.items
                                    .iter()
                                    .map(|item| item.content.len())
                                    .collect::<Vec<_>>()
                            },
                            |items| items.iter().map(|item| item.content.len()).collect(),
                        )
                        .into_iter(),
                    trace,
                ),

                ..OverlayCounts::default()
            };
            emit_overlay_summary(trace, "no_direct_windows", false, &counts, None);
        }
        return unchanged_pack(base);
    };
    let mut base_intervals = Intervals::new();
    for item in &base.items {
        if let Some((start, end)) = range_offsets(&item.range) {
            merge_interval(
                &mut base_intervals,
                (
                    PathBuf::from(&item.relative_path),
                    item.source_sha256.clone(),
                ),
                start,
                end,
            );
        }
    }
    if windows.iter().all(|window| {
        covered(
            &base_intervals,
            &(window.path.clone(), window.sha256.clone()),
            window.start,
            window.end,
        )
    }) {
        if trace.is_enabled() {
            let mut counts = OverlayCounts {
                windows_offered: Some(windows.len()),
                direct_offered_bytes: Some(0),
                direct_admitted_bytes: Some(0),
                direct_trimmed_bytes: None,
                direct_cap_dropped_bytes: Some(0),
                base_missing_offsets: Some(unchanged_items.map_or_else(
                    || {
                        base.items
                            .iter()
                            .filter(|item| range_offsets(&item.range).is_none())
                            .count()
                    },
                    |items| {
                        items
                            .iter()
                            .filter(|item| range_offsets(&item.content_range).is_none())
                            .count()
                    },
                )),
                skip_increments: Some(0),
                // Same early-return rule as `no_direct_windows`: no base row is
                // emitted here, so the transformed-base counters stay at zero.
                base_items: Some(0),
                base_item_bytes: Some(0),
                base_retained_bytes: Some(0),
                base_covered_bytes: Some(0),
                base_capacity_dropped_bytes: Some(0),
                base_assemble_deduplicated: Some(base.deduplicated),
                pack_deduplicated: Some(base.deduplicated),
                ..OverlayCounts::default()
            };
            for window in &windows {
                let offered = match window.end.checked_sub(window.start) {
                    Some(value) => value,
                    None => {
                        trace.mark_overflow();
                        0
                    }
                };
                add_count(&mut counts.direct_offered_bytes, offered, trace);
                trace.extra_lazy(|| {
                    json!({
                        "row": "overlay_window",
                        "v": 1,
                        "identifier": window.identifier,
                        "path": window.path.display().to_string(),
                        "source_sha256": window.sha256,
                        "offered_range": [window.start, window.end],
                        "offered_bytes": offered,
                        "outcome": "already_covered_by_base",
                        "admitted": [],
                        "trimmed": [],
                        "cap_dropped": [],
                    })
                });
            }
            counts.output_items =
                Some(unchanged_items.map_or(base.items.len(), <[ContextItem]>::len));
            counts.output_bytes = trace_byte_sum(
                unchanged_items
                    .map_or_else(
                        || {
                            base.items
                                .iter()
                                .map(|item| item.content.len())
                                .collect::<Vec<_>>()
                        },
                        |items| items.iter().map(|item| item.content.len()).collect(),
                    )
                    .into_iter(),
                trace,
            );
            emit_overlay_summary(trace, "all_windows_already_covered", false, &counts, None);
        }
        return unchanged_pack(base);
    }

    let mut accepted = Vec::new();
    let mut origins = Vec::new();
    let mut intervals = Intervals::new();
    let mut used_bytes = 0usize;
    let mut skipped = 0usize;
    let mut counts = OverlayCounts {
        windows_offered: if tracing { Some(windows.len()) } else { None },
        direct_offered_bytes: if tracing { Some(0) } else { None },
        direct_admitted_bytes: if tracing { Some(0) } else { None },
        direct_trimmed_bytes: if tracing { Some(0) } else { None },
        direct_cap_dropped_bytes: if tracing { Some(0) } else { None },
        base_retained_bytes: if tracing { Some(0) } else { None },
        base_covered_bytes: if tracing { Some(0) } else { None },
        base_capacity_dropped_bytes: if tracing { Some(0) } else { None },
        base_missing_offsets: if tracing {
            Some(unchanged_items.map_or_else(
                || {
                    base.items
                        .iter()
                        .filter(|item| range_offsets(&item.range).is_none())
                        .count()
                },
                |items| {
                    items
                        .iter()
                        .filter(|item| range_offsets(&item.content_range).is_none())
                        .count()
                },
            ))
        } else {
            None
        },
        base_fully_covered: if tracing { Some(0) } else { None },
        base_partial: if tracing { Some(0) } else { None },
        base_capacity_dropped_items: if tracing { Some(0) } else { None },
        skip_increments: if tracing { Some(0) } else { None },
        base_items: if tracing {
            Some(base.items.len())
        } else {
            None
        },
        base_item_bytes: if tracing {
            trace_byte_sum(base.items.iter().map(|item| item.content.len()), trace)
        } else {
            None
        },
        base_assemble_deduplicated: if tracing {
            Some(base.deduplicated)
        } else {
            None
        },
        ..OverlayCounts::default()
    };
    for window in &windows {
        let key = (window.path.clone(), window.sha256.clone());
        let offered = match window.end.checked_sub(window.start) {
            Some(value) => value,
            None => {
                trace.mark_overflow();
                0
            }
        };
        let tracing = trace.is_enabled();
        if tracing {
            add_count(&mut counts.direct_offered_bytes, offered, trace);
        }
        let segments = remainders(window.start, window.end, &intervals, &key);
        let remainder_bytes = if tracing {
            segments
                .iter()
                .try_fold(0usize, |total, (start, end)| {
                    end.checked_sub(*start)
                        .and_then(|bytes| total.checked_add(bytes))
                })
                .or_else(|| {
                    trace.mark_overflow();
                    None
                })
        } else {
            Some(0)
        };
        let mut trimmed_ranges = Vec::new();
        if tracing {
            let mut cursor = window.start;
            for (start, end) in &segments {
                if *start > cursor {
                    trimmed_ranges.push((cursor, *start));
                }
                cursor = *end;
            }
            if cursor < window.end {
                trimmed_ranges.push((cursor, window.end));
            }
        }
        let mut admitted = Vec::new();
        let mut cap_dropped = Vec::new();
        let mut admitted_bytes: Option<usize> = Some(0);
        let mut cap_bytes: Option<usize> = Some(0);
        for (start, end) in segments {
            let cost = end - start;
            let reason = if accepted.len() >= MAX_PACK_ITEMS {
                Some("item_cap")
            } else if used_bytes + cost > MAX_PACK_BYTES {
                Some("byte_cap")
            } else {
                None
            };
            if let Some(reason) = reason {
                if tracing {
                    add_count(&mut cap_bytes, cost, trace);
                    cap_dropped.push(json!({
                        "range": [start, end],
                        "bytes": cost,
                        "reason": reason,
                    }));
                }
                continue;
            }
            accepted.push(request(window, start, end));
            origins.push(None);
            used_bytes += cost;
            merge_interval(&mut intervals, key.clone(), start, end);
            if tracing {
                add_count(&mut admitted_bytes, cost, trace);
                admitted.push(json!({"range": [start, end], "bytes": cost}));
            }
        }
        if tracing {
            let trimmed_bytes = remainder_bytes.and_then(|bytes| offered.checked_sub(bytes));
            if trimmed_bytes.is_none() {
                trace.mark_overflow();
            }
            absorb_count(&mut counts.direct_admitted_bytes, admitted_bytes, trace);
            if let Some(trimmed_bytes) = trimmed_bytes {
                add_count(&mut counts.direct_trimmed_bytes, trimmed_bytes, trace);
            } else {
                counts.direct_trimmed_bytes = None;
            }
            absorb_count(&mut counts.direct_cap_dropped_bytes, cap_bytes, trace);
        }
        trace.extra_lazy(|| {
            json!({
                "row": "overlay_window",
                "v": 1,
                "identifier": window.identifier,
                "path": window.path.display().to_string(),
                "source_sha256": window.sha256,
                "offered_range": [window.start, window.end],
                "offered_bytes": offered,
                "outcome": "processed",
                "admitted": admitted,
                "trimmed": trimmed_ranges.iter().map(|(start, end)| json!({
                    "range": [start, end],
                    "bytes": end - start,
                })).collect::<Vec<_>>(),
                "cap_dropped": cap_dropped,
            })
        });
    }
    let tracing = trace.is_enabled();
    for (base_index, item) in base.items.iter().enumerate() {
        let Some((start, end)) = range_offsets(&item.range) else {
            skipped += 1;
            if tracing {
                let source_item_index = source_indices.and_then(|map| map.get(base_index).copied());
                add_count(&mut counts.base_missing_offsets, 1, trace);
                trace.extra_lazy(|| {
                    json!({
                    "row": "overlay_base_item",
                    "v": 1,
                    "base_index": base_index,
                    "source_item_index": source_item_index,
                    "path": item.relative_path.display().to_string(),
                    "source_sha256": item.source_sha256,
                    "range": serde_json::Value::Null,
                    "bytes": 0,
                    "outcome": "missing_offsets",
                    "covered": [],
                    "retained": [],
                    "capacity_dropped": [],
                    "skip_increments": 1,
                    })
                });
            }
            continue;
        };
        let total = if tracing {
            match end.checked_sub(start) {
                Some(bytes) => Some(bytes),
                None => {
                    trace.mark_overflow();
                    Some(0)
                }
            }
        } else {
            None
        };
        let key = (
            PathBuf::from(&item.relative_path),
            item.source_sha256.clone(),
        );
        let segments = remainders(start, end, &intervals, &key);
        if segments.is_empty() {
            skipped += 1;
            if tracing {
                let total = total.unwrap_or(0);
                let source_item_index = source_indices.and_then(|map| map.get(base_index).copied());
                add_count(&mut counts.base_fully_covered, 1, trace);
                add_count(&mut counts.base_covered_bytes, total, trace);
                trace.extra_lazy(|| {
                    json!({
                    "row": "overlay_base_item",
                    "v": 1,
                    "base_index": base_index,
                    "source_item_index": source_item_index,
                    "path": item.relative_path.display().to_string(),
                    "source_sha256": item.source_sha256,
                    "range": [start, end],
                    "bytes": total,
                    "outcome": "fully_covered",
                    "covered": [{"range": [start, end], "bytes": total}],
                    "retained": [],
                    "capacity_dropped": [],
                    "skip_increments": 1,
                    })
                });
            }
            continue;
        }
        let mut covered_ranges = Vec::new();
        let mut covered_bytes: Option<usize> = Some(0);
        if tracing {
            let mut cursor = start;
            for (segment_start, segment_end) in &segments {
                if *segment_start > cursor {
                    covered_ranges.push((cursor, *segment_start));
                    add_count(&mut covered_bytes, *segment_start - cursor, trace);
                }
                cursor = *segment_end;
            }
            if cursor < end {
                covered_ranges.push((cursor, end));
                add_count(&mut covered_bytes, end - cursor, trace);
            }
        }
        if tracing {
            absorb_count(&mut counts.base_covered_bytes, covered_bytes, trace);
        }
        let mut retained = Vec::new();
        let mut capacity_dropped = Vec::new();
        let mut retained_bytes: Option<usize> = Some(0);
        let mut capacity_bytes: Option<usize> = Some(0);
        let mut capacity_dropped_count: Option<usize> = Some(0);
        for (segment_start, segment_end) in segments {
            let cost = segment_end - segment_start;
            let reason = if accepted.len() >= MAX_PACK_ITEMS {
                Some("item_cap")
            } else if used_bytes + cost > MAX_PACK_BYTES {
                Some("byte_cap")
            } else {
                None
            };
            if let Some(reason) = reason {
                skipped += 1;
                if tracing {
                    add_count(&mut capacity_dropped_count, 1, trace);
                    add_count(&mut capacity_bytes, cost, trace);
                }
                if tracing {
                    capacity_dropped.push(json!({
                        "range": [segment_start, segment_end],
                        "bytes": cost,
                        "reason": reason,
                    }));
                }
                continue;
            }
            accepted.push(EvidenceRequest {
                project: item.project.clone(),
                relative_path: item.relative_path.clone(),
                expected_sha256: item.source_sha256.clone(),
                start_byte: segment_start,
                end_byte: segment_end,
                expected_start_line: None,
                expected_end_line: None,
            });
            origins.push(Some(base_index));
            used_bytes += cost;
            merge_interval(&mut intervals, key.clone(), segment_start, segment_end);
            if tracing {
                add_count(&mut retained_bytes, cost, trace);
                retained.push(json!({"range": [segment_start, segment_end], "bytes": cost}));
            }
        }

        if tracing {
            let outcome = if retained_bytes == Some(0) {
                "capacity_dropped"
            } else if capacity_dropped_count == Some(0) {
                "retained"
            } else {
                "partial"
            };
            let skip_increments = capacity_dropped_count;
            absorb_count(&mut counts.base_retained_bytes, retained_bytes, trace);
            absorb_count(
                &mut counts.base_capacity_dropped_bytes,
                capacity_bytes,
                trace,
            );
            if outcome != "retained" {
                add_count(&mut counts.base_partial, 1, trace);
                add_count(&mut counts.base_capacity_dropped_items, 1, trace);
            }
            let source_item_index = source_indices.and_then(|map| map.get(base_index).copied());
            let total = total.unwrap_or(0);
            trace.extra_lazy(|| {
                json!({
                "row": "overlay_base_item",
                "v": 1,
                "base_index": base_index,
                "source_item_index": source_item_index,
                "path": item.relative_path.display().to_string(),
                "source_sha256": item.source_sha256,
                "range": [start, end],
                "bytes": total,
                "outcome": outcome,
                "covered": covered_ranges.iter().map(|(from, to)| json!({
                    "range": [from, to],
                    "bytes": to - from,
                })).collect::<Vec<_>>(),
                "retained": retained,
                "capacity_dropped": capacity_dropped,
                "skip_increments": skip_increments,
                })
            });
        }
    }

    let Ok(pack) = assemble(
        root,
        &accepted,
        EvidenceBudget {
            max_bytes: usize::MAX,
            max_items: accepted.len().max(1),
        },
    ) else {
        if tracing {
            counts.output_items =
                Some(unchanged_items.map_or(base.items.len(), <[ContextItem]>::len));
            counts.output_bytes = trace_byte_sum(
                unchanged_items
                    .map_or_else(
                        || {
                            base.items
                                .iter()
                                .map(|item| item.content.len())
                                .collect::<Vec<_>>()
                        },
                        |items| items.iter().map(|item| item.content.len()).collect(),
                    )
                    .into_iter(),
                trace,
            );
            emit_overlay_summary(trace, "assemble_error", false, &counts, None);
        }
        return unchanged_pack(base);
    };
    if !pack.gaps.is_empty() || pack.items.len() != accepted.len() {
        if tracing {
            counts.base_missing_offsets = Some(unchanged_items.map_or_else(
                || {
                    base.items
                        .iter()
                        .filter(|item| range_offsets(&item.range).is_none())
                        .count()
                },
                |items| {
                    items
                        .iter()
                        .filter(|item| range_offsets(&item.content_range).is_none())
                        .count()
                },
            ));
            counts.output_items =
                Some(unchanged_items.map_or(base.items.len(), <[ContextItem]>::len));
            counts.output_bytes = trace_byte_sum(
                unchanged_items
                    .map_or_else(
                        || {
                            base.items
                                .iter()
                                .map(|item| item.content.len())
                                .collect::<Vec<_>>()
                        },
                        |items| items.iter().map(|item| item.content.len()).collect(),
                    )
                    .into_iter(),
                trace,
            );
            emit_overlay_summary(
                trace,
                "gaps_or_item_count_mismatch",
                false,
                &counts,
                Some(format!(
                    "gaps={} pack_items={} accepted={}",
                    pack.gaps.len(),
                    pack.items.len(),
                    accepted.len()
                )),
            );
        }
        return unchanged_pack(base);
    }
    let mut pack = pack;
    pack.deduplicated += base.deduplicated + skipped;
    if tracing {
        counts.skip_increments = Some(skipped);
        counts.pack_deduplicated = Some(pack.deduplicated);
        counts.output_items = Some(pack.items.len());
        counts.output_bytes =
            trace_byte_sum(pack.items.iter().map(|item| item.content.len()), trace);
        emit_overlay_summary(trace, "changed", true, &counts, None);
    }
    TransformedPack {
        pack,
        changed: true,
        origins,
    }
}

fn unchanged_pack(base: &EvidencePack) -> TransformedPack {
    TransformedPack {
        pack: base.clone(),
        changed: false,
        origins: Vec::new(),
    }
}

fn request(window: &DirectWindow, start: usize, end: usize) -> EvidenceRequest {
    EvidenceRequest {
        project: "rag".to_owned(),
        relative_path: window.path.clone(),
        expected_sha256: window.sha256.clone(),
        start_byte: start,
        end_byte: end,
        expected_start_line: None,
        expected_end_line: None,
    }
}

/// Source extensions accepted when a question names a file (`X.cs`, `dir/X.rs`).
const FILE_ANCHOR_EXTENSIONS: &[&str] = &[
    "rs", "cs", "ts", "tsx", "js", "jsx", "py", "java", "go", "c", "cc", "cpp", "h", "hpp", "kt",
    "rb", "php", "swift", "scala", "sql", "toml", "yaml", "yml", "json", "md",
];

/// Strips a directory prefix and a known source extension so `X.cs` and `X` anchor to the same file.
fn file_anchor_stem(identifier: &str) -> &str {
    let file = identifier.rsplit(['/', '\\']).next().unwrap_or(identifier);
    match file.rsplit_once('.') {
        Some((stem, extension))
            if !stem.is_empty()
                && FILE_ANCHOR_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()) =>
        {
            stem
        }
        _ => file,
    }
}

fn direct_windows(root: &Path, query: &str, file_paths: &[PathBuf]) -> Option<Vec<DirectWindow>> {
    let mut paths = file_paths.to_vec();
    paths.sort();
    // A stem that names more than one file is not an anchor: guessing a directory would replace
    // evidence with an unrelated header (`pipeline.rs` exists in several directories).
    let mut stems: BTreeMap<String, Option<PathBuf>> = BTreeMap::new();
    for path in paths {
        let Some(stem) = path.file_stem()?.to_str().map(str::to_lowercase) else {
            continue;
        };
        match stems.get_mut(&stem) {
            None => {
                stems.insert(stem, Some(path));
            }
            Some(slot) => {
                if slot.as_ref() != Some(&path) {
                    *slot = None;
                }
            }
        }
    }
    let mut windows = Vec::new();
    let mut selected = HashSet::new();
    for identifier in explicit_identifiers(query) {
        let identifier = identifier.to_lowercase();
        // Questions name the file as `name` or `name.ext` (and sometimes with a path). The map is
        // keyed by the bare stem, so normalise before matching; otherwise `X.cs` never anchors.
        let stem = file_anchor_stem(&identifier).to_owned();
        if stem.is_empty() || selected.contains(&stem) {
            continue;
        }
        let Some(Some(path)) = stems.get(&stem) else {
            continue;
        };
        let path = path.clone();
        if let Some(window) = window_for(root, &path, &stem) {
            selected.insert(stem);
            windows.push(window);
            if windows.len() == MAX_FILES {
                return Some(windows);
            }
        }
    }
    if windows.len() < MAX_FILES
        && !windows.is_empty()
        && let Some(window) = referenced_window(root, &stems, &selected, &windows[0])
    {
        windows.push(window);
    }
    (!windows.is_empty()).then_some(windows)
}

fn referenced_window(
    root: &Path,
    stems: &BTreeMap<String, Option<PathBuf>>,
    selected: &HashSet<String>,
    primary: &DirectWindow,
) -> Option<DirectWindow> {
    let (_, text) = read_source_snapshot(root, &primary.path)?;
    let source = &text[primary.start..primary.end];
    let mut references = Vec::new();
    for (position, token) in ascii_identifiers(source) {
        let identifier = token.to_lowercase();
        if selected.contains(&identifier) {
            continue;
        }
        let Some(Some(path)) = stems.get(&identifier) else {
            continue;
        };
        references.push((
            common_prefix(&primary.identifier, &identifier),
            position,
            identifier,
            path.clone(),
        ));
    }
    let (_, _, identifier, path) = references.into_iter().min_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| left.2.cmp(&right.2))
    })?;
    window_for(root, &path, &identifier)
}

fn common_prefix(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(a, b)| a == b)
        .count()
}

/// Window size for one anchored file; the 1 KiB default is unchanged unless the research switch is set.
fn window_bytes() -> usize {
    std::env::var("ZVEC_RAG_DIRECT_WINDOW_BYTES")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(MAX_WINDOW_BYTES)
        .clamp(256, MAX_WINDOW_BYTES_LIMIT)
}

fn window_for(root: &Path, path: &Path, identifier: &str) -> Option<DirectWindow> {
    let (sha256, text) = read_source_snapshot(root, path)?;
    let bytes = text.as_bytes();
    let tokens = ascii_identifiers(&text);
    let declaration = tokens
        .iter()
        .enumerate()
        .find_map(|(index, (offset, token))| {
            (matches!(
                token.to_ascii_lowercase().as_str(),
                "class" | "interface" | "struct" | "enum"
            ) && tokens
                .get(index + 1)
                .is_some_and(|(_, name)| name.eq_ignore_ascii_case(identifier)))
            .then_some((index, *offset))
        });
    let start = match declaration {
        Some((index, offset)) => {
            let mut start = line_start(bytes, offset);
            if let Some((namespace_offset, _)) =
                tokens[..index]
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(index, (offset, token))| {
                        (token.eq_ignore_ascii_case("namespace")
                            && tokens
                                .get(index + 1)
                                .is_some_and(|(_, name)| is_qualified_identifier(name)))
                        .then_some((*offset, *token))
                    })
                && start.saturating_sub(namespace_offset) <= window_bytes()
            {
                start = line_start(bytes, namespace_offset);
            }
            start
        }
        None if bytes.starts_with(b"\xef\xbb\xbf") => 3,
        None => 0,
    };
    let mut end = bytes.len().min(start.saturating_add(window_bytes()));
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    if start == end {
        return None;
    }
    Some(DirectWindow {
        path: path.to_path_buf(),
        identifier: identifier.to_owned(),
        sha256,
        start,
        end,
    })
}

fn ascii_identifiers(text: &str) -> Vec<(usize, &str)> {
    super::text::ascii_identifiers(text)
}

fn is_identifier_start(byte: u8) -> bool {
    super::text::is_identifier_start(byte)
}

fn is_identifier_continue(byte: u8) -> bool {
    super::text::is_identifier_continue(byte)
}

fn is_qualified_identifier(token: &str) -> bool {
    let mut parts = token.split('.');
    let Some(first) = parts.next() else {
        return false;
    };
    !first.is_empty()
        && is_identifier_start(first.as_bytes()[0])
        && first.bytes().all(is_identifier_continue)
        && parts.all(|part| {
            !part.is_empty()
                && is_identifier_start(part.as_bytes()[0])
                && part.bytes().all(is_identifier_continue)
        })
}

fn line_start(bytes: &[u8], offset: usize) -> usize {
    bytes[..offset]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |index| index + 1)
}

fn range_offsets(range: &ContentRange) -> Option<(usize, usize)> {
    match *range {
        ContentRange::Text {
            start_byte_offset,
            end_byte_offset,
            ..
        } => Some((start_byte_offset, end_byte_offset)),
        ContentRange::Byte {
            start_offset,
            end_offset,
        } => Some((
            usize::try_from(start_offset).ok()?,
            usize::try_from(end_offset).ok()?,
        )),
        ContentRange::File => None,
    }
}

fn merge_interval(intervals: &mut Intervals, key: (PathBuf, String), start: usize, end: usize) {
    let mut merged = intervals.remove(&key).unwrap_or_default();
    merged.push((start, end));
    merged.sort_unstable();
    let mut result: Vec<(usize, usize)> = Vec::new();
    for (start, end) in merged {
        if let Some((_, previous_end)) = result.last_mut()
            && start <= *previous_end
        {
            *previous_end = (*previous_end).max(end);
            continue;
        }
        result.push((start, end));
    }
    intervals.insert(key, result);
}

fn covered(intervals: &Intervals, key: &(PathBuf, String), start: usize, end: usize) -> bool {
    intervals
        .get(key)
        .is_some_and(|ranges| ranges.iter().any(|(a, b)| *a <= start && *b >= end))
}

fn remainders(
    start: usize,
    end: usize,
    intervals: &Intervals,
    key: &(PathBuf, String),
) -> Vec<(usize, usize)> {
    let mut current = start;
    let mut result = Vec::new();
    if let Some(ranges) = intervals.get(key) {
        for (range_start, range_end) in ranges {
            if *range_end <= current || *range_start >= end {
                continue;
            }
            if *range_start > current {
                result.push((current, (*range_start).min(end)));
            }
            current = current.max(*range_end);
            if current >= end {
                break;
            }
        }
    }
    if current < end {
        result.push((current, end));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::sha256_hex;
    use std::fs;
    use tempfile::tempdir;

    fn fixture(files: &[(&str, &[u8])]) -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempdir().expect("valid evidence test fixture");
        let mut paths = Vec::new();
        for (name, content) in files {
            let path = dir.path().join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("valid evidence test fixture");
            }
            fs::write(&path, content).expect("valid evidence test fixture");
            paths.push(PathBuf::from(name));
        }
        (dir, paths)
    }

    fn base_pack(root: &Path, requests: &[(PathBuf, usize, usize)]) -> EvidencePack {
        let requests = requests
            .iter()
            .map(|(path, start, end)| {
                let bytes = fs::read(root.join(path)).expect("valid evidence test fixture");
                EvidenceRequest {
                    project: "rag".to_owned(),
                    relative_path: path.clone(),
                    expected_sha256: sha256_hex(&bytes),
                    start_byte: *start,
                    end_byte: *end,
                    expected_start_line: None,
                    expected_end_line: None,
                }
            })
            .collect::<Vec<_>>();
        assemble(
            root,
            &requests,
            EvidenceBudget {
                max_bytes: 1024 * 1024,
                max_items: 1024,
            },
        )
        .expect("valid evidence test fixture")
    }

    #[test]
    fn no_identifier_or_no_exact_file_match_keeps_pack_unchanged() {
        let (dir, paths) = fixture(&[("Other.cs", b"class Other {}")]);
        let base = base_pack(dir.path(), &[(PathBuf::from("Other.cs"), 0, 13)]);
        for query in ["!!!", "class Missing"] {
            let (pack, changed) = apply_direct_file_headers(dir.path(), query, &paths, &base);
            assert!(!changed);
            assert_eq!(pack, base);
        }
    }

    #[test]
    fn bom_and_non_bom_fallback_starts_at_the_correct_byte() {
        let (dir, paths) = fixture(&[
            ("Plain.cs", b"// plain source\n"),
            ("Bom.cs", b"\xef\xbb\xbf// bom source\n"),
        ]);
        let plain = window_for(dir.path(), &paths[0], "plain").expect("plain window");
        let bom = window_for(dir.path(), &paths[1], "bom").expect("BOM window");
        assert_eq!((plain.start, plain.end), (0, 16));
        assert_eq!((bom.start, bom.end), (3, 17));
    }

    #[test]
    fn namespace_and_class_header_boundaries_match_the_frozen_policy() {
        let source = b"using System;\nnamespace Service.Core\n{\n    public partial class CoreService {}\n}\n";
        let (dir, paths) = fixture(&[("CoreService.cs", source)]);
        let window = window_for(dir.path(), &paths[0], "coreservice").expect("header window");
        assert_eq!(
            window.start,
            source
                .windows(9)
                .position(|window| window == b"namespace")
                .expect("namespace fixture")
        );
        assert!(window.end > window.start + 30);
        let padding = "// padding\n".repeat(100);
        let far = format!("namespace Too.Far\n{padding}class CoreService {{}}\n");
        let (dir, paths) = fixture(&[("CoreService.cs", far.as_bytes())]);
        let window = window_for(dir.path(), &paths[0], "coreservice").expect("class window");
        assert_eq!(
            window.start,
            far.find("class CoreService").expect("class fixture")
        );
    }

    #[test]
    fn utf8_window_end_moves_to_a_character_boundary() {
        let source = format!("{}😀tail", "x".repeat(1023));
        let (dir, paths) = fixture(&[("Unicode.cs", source.as_bytes())]);
        let window = window_for(dir.path(), &paths[0], "unicode").expect("UTF-8 window");
        assert_eq!(window.end, 1023);
        assert!(source.is_char_boundary(window.end));
        assert_eq!(&source[window.start..window.end], "x".repeat(1023));
    }

    #[test]
    fn referenced_type_prefers_longest_identifier_prefix() {
        let (dir, paths) = fixture(&[
            ("CoreService.cs", b"namespace Service\n{\n class CoreService : BaseService\n {\n  CoreDBContext Context;\n }\n}\n"),
            ("BaseService.cs", b"class BaseService {}"),
            ("CoreDBContext.cs", b"class CoreDBContext {}"),
        ]);
        let windows = direct_windows(dir.path(), "CoreService", &paths).expect("direct windows");
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[1].path, PathBuf::from("CoreDBContext.cs"));
    }

    #[test]
    fn rust_source_without_csharp_declaration_uses_file_start() {
        let source = b"pub struct Worker;\nfn run() {}\n";
        let (dir, paths) = fixture(&[("worker.rs", source)]);
        let window = window_for(dir.path(), &paths[0], "worker").expect("Rust fallback");
        assert_eq!((window.start, window.end), (0, source.len()));
    }

    #[test]
    fn already_covered_window_keeps_pack_unchanged() {
        let source = b"class Covered {}\n";
        let (dir, paths) = fixture(&[("Covered.cs", source)]);
        let base = base_pack(
            dir.path(),
            &[(PathBuf::from("Covered.cs"), 0, source.len())],
        );
        let (pack, changed) = apply_direct_file_headers(dir.path(), "Covered", &paths, &base);
        assert!(!changed);
        assert_eq!(pack, base);
    }

    #[test]
    fn overlapping_base_item_is_clipped_to_direct_window_remainders() {
        let mut source = b"class Primary {}\n".to_vec();
        source.extend(std::iter::repeat_n(b'x', 1100));
        let (dir, paths) = fixture(&[("Primary.cs", &source)]);
        let base = base_pack(
            dir.path(),
            &[(PathBuf::from("Primary.cs"), 500, source.len())],
        );
        let (pack, changed) = apply_direct_file_headers(dir.path(), "Primary", &paths, &base);
        assert!(changed);
        let offsets = pack
            .items
            .iter()
            .map(|item| match item.range {
                ContentRange::Text {
                    start_byte_offset,
                    end_byte_offset,
                    ..
                } => (start_byte_offset, end_byte_offset),
                _ => unreachable!("text fixture"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            offsets,
            vec![(0, MAX_WINDOW_BYTES), (MAX_WINDOW_BYTES, source.len())]
        );
        assert_eq!(
            pack.items
                .iter()
                .map(|item| item.content.as_str())
                .collect::<String>(),
            std::str::from_utf8(&source).expect("UTF-8 fixture")
        );
        assert!(pack.gaps.is_empty());
    }

    #[test]
    fn explicit_file_matches_are_capped_at_two() {
        let (dir, paths) = fixture(&[
            ("Alpha.cs", b"class Alpha {}"),
            ("Beta.cs", b"class Beta {}"),
            ("Gamma.cs", b"class Gamma {}"),
        ]);
        let windows = direct_windows(dir.path(), "Gamma Alpha Beta", &paths).expect("windows");
        assert_eq!(
            windows
                .iter()
                .map(|window| window.path.as_path())
                .collect::<Vec<_>>(),
            vec![Path::new("Alpha.cs"), Path::new("Beta.cs")]
        );
    }

    #[test]
    fn direct_prefix_clips_base_remainders_and_enforces_item_cap() {
        let (dir, mut paths) = fixture(&[("Primary.cs", b"class Primary {}\n")]);
        let mut requests = Vec::new();
        for index in 0..70 {
            let name = format!("Base{index}.cs");
            fs::write(dir.path().join(&name), b"xxxxxxxxxx").expect("valid fixture");
            paths.push(PathBuf::from(&name));
            requests.push((PathBuf::from(name), 0, 10));
        }
        let base = base_pack(dir.path(), &requests);
        let (pack, changed) = apply_direct_file_headers(dir.path(), "Primary", &paths, &base);
        assert!(changed);
        assert_eq!(pack.items.len(), MAX_PACK_ITEMS);
        assert_eq!(pack.items[0].relative_path, PathBuf::from("Primary.cs"));
        assert!(
            pack.items
                .iter()
                .all(|item| item.content.len() == 10
                    || item.relative_path == Path::new("Primary.cs"))
        );
        assert!(pack.gaps.is_empty());
    }

    #[test]
    fn direct_prefix_enforces_byte_cap_without_integrity_gaps() {
        let (dir, mut paths) = fixture(&[("Primary.cs", b"class Primary {}\n")]);
        let mut requests = Vec::new();
        for index in 0..30 {
            let name = format!("Base{index}.cs");
            fs::write(dir.path().join(&name), vec![b'x'; 1000]).expect("valid fixture");
            paths.push(PathBuf::from(&name));
            requests.push((PathBuf::from(name), 0, 1000));
        }
        let base = base_pack(dir.path(), &requests);
        let (pack, changed) = apply_direct_file_headers(dir.path(), "Primary", &paths, &base);
        assert!(changed);
        assert!(
            pack.items
                .iter()
                .map(|item| item.content.len())
                .sum::<usize>()
                <= MAX_PACK_BYTES
        );
        assert_eq!(pack.items[0].relative_path, PathBuf::from("Primary.cs"));
        assert!(pack.gaps.is_empty());
    }

    #[test]
    fn file_extension_in_the_question_anchors_the_same_file_as_the_bare_stem() {
        let content = b"class Primary {\n  void Run() { Secondary.Helper(); }\n}\n";
        let secondary = b"class Secondary {\n  static void Helper() {}\n}\n";
        let (dir, paths) = fixture(&[("Primary.cs", content), ("Secondary.cs", secondary)]);
        let base = base_pack(
            dir.path(),
            &[(PathBuf::from("Secondary.cs"), 0, secondary.len())],
        );
        for query in ["Primary", "Primary.cs", "src/Primary.cs"] {
            let (pack, changed) = apply_direct_file_headers(dir.path(), query, &paths, &base);
            assert!(changed, "query {query} must anchor the named file");
            assert!(
                pack.items
                    .iter()
                    .any(|item| item.relative_path == PathBuf::from("Primary.cs")),
                "query {query} must add the anchored file"
            );
        }
    }

    #[test]
    fn ambiguous_file_stems_are_not_anchored() {
        let body = b"fn a() {}\n";
        let (dir, paths) = fixture(&[
            ("src/one/pipeline.rs", body),
            ("src/two/pipeline.rs", body),
            ("src/unique.rs", body),
        ]);
        let base = base_pack(dir.path(), &[]);
        let (_, changed) =
            apply_direct_file_headers(dir.path(), "In pipeline.rs, what runs?", &paths, &base);
        assert!(!changed, "an ambiguous stem must not pick a directory");
        let (_, changed) =
            apply_direct_file_headers(dir.path(), "In unique.rs, what runs?", &paths, &base);
        assert!(changed, "a unique stem still anchors");
    }

    #[test]
    fn trace_names_the_unchanged_reason_when_no_window_is_offered() {
        let content = b"class Primary {}\n";
        let (dir, paths) = fixture(&[("Primary.cs", content)]);
        let base = base_pack(
            dir.path(),
            &[(PathBuf::from("Primary.cs"), 0, content.len())],
        );
        let mut trace = StageTrace::test_trace(20);
        let transformed = apply_direct_file_pack(
            dir.path(),
            "no file is named here",
            &paths,
            &base,
            &mut trace,
            None,
            None,
        );
        assert!(!transformed.changed);
        let (rows, overflow) = trace.render_rows();
        assert!(!overflow);
        let summary = rows
            .iter()
            .find(|row| row["row"] == "overlay_summary")
            .expect("overlay summary");
        assert_eq!(summary["reason"], "no_direct_windows");
    }

    #[test]
    fn trace_partitions_a_base_item_fully_covered_by_a_direct_window() {
        let content = b"class Primary {}\n";
        let (dir, paths) = fixture(&[("Primary.cs", content)]);
        let base = base_pack(dir.path(), &[(PathBuf::from("Primary.cs"), 0, 5)]);
        let mut trace = StageTrace::test_trace(20);
        let transformed = apply_direct_file_pack(
            dir.path(),
            "Primary",
            &paths,
            &base,
            &mut trace,
            Some(&[0]),
            None,
        );
        assert!(transformed.changed);
        let (rows, overflow) = trace.render_rows();
        assert!(!overflow);
        let summary = rows
            .iter()
            .find(|row| row["row"] == "overlay_summary")
            .expect("overlay summary");
        assert_eq!(summary["reason"], "changed");
        assert_eq!(summary["skip_increments"], 1);
        let base_row = rows
            .iter()
            .find(|row| row["row"] == "overlay_base_item")
            .expect("base item row");
        assert_eq!(base_row["outcome"], "fully_covered");
        assert_eq!(base_row["skip_increments"], 1);
        assert_eq!(base_row["source_item_index"], 0);
    }

    #[test]
    fn overlay_summary_no_windows_has_complete_row() {
        let content = b"class Primary {}\n";
        let (dir, paths) = fixture(&[("Primary.cs", content)]);
        let base = base_pack(
            dir.path(),
            &[(PathBuf::from("Primary.cs"), 0, content.len())],
        );
        let items = base
            .items
            .iter()
            .cloned()
            .map(|evidence| direct_context_item(dir.path(), evidence, None))
            .collect::<Vec<_>>();
        let mut trace = StageTrace::test_trace(20);
        let (output, changed, _) = apply_direct_file_items(
            dir.path(),
            "unrelated query",
            &paths,
            &items,
            None,
            &mut trace,
        );

        assert!(!changed);
        assert_eq!(output, items);
        let (rows, overflow) = trace.render_rows();
        assert!(!overflow);
        let summary = rows
            .iter()
            .find(|row| row["row"] == "overlay_summary")
            .expect("overlay summary");
        assert_eq!(
            summary,
            &json!({
                "row": "overlay_summary",
                "v": 1,
                "reason": "no_direct_windows",
                "changed": false,
                "detail": null,
                "windows_offered": 0,
                "direct_offered_bytes": 0,
                "direct_admitted_bytes": 0,
                "direct_trimmed_bytes": 0,
                "direct_cap_dropped_bytes": 0,
                "base_items": 0,
                "base_item_bytes": 0,
                "base_retained_bytes": 0,
                "base_covered_bytes": 0,
                "base_capacity_dropped_bytes": 0,
                "base_missing_offsets": 0,
                "base_fully_covered": null,
                "base_partial": null,
                "base_capacity_dropped_items": null,
                "base_assemble_deduplicated": 0,
                "skip_increments": 0,
                "pack_deduplicated": 0,
                "output_items": output.len(),
                "output_bytes": output.iter().map(|item| item.content.len()).sum::<usize>(),
            })
        );
    }

    #[test]
    fn overlay_summary_all_covered_uses_pack_fallback_row() {
        let content = b"class Primary {}\n";
        let (dir, paths) = fixture(&[("Primary.cs", content)]);
        let base = base_pack(
            dir.path(),
            &[(PathBuf::from("Primary.cs"), 0, content.len())],
        );
        let window = window_for(dir.path(), &paths[0], "Primary").expect("Primary window");
        let offered_bytes = window.end - window.start;
        let mut trace = StageTrace::test_trace(20);

        let transformed =
            apply_direct_file_pack(dir.path(), "Primary", &paths, &base, &mut trace, None, None);

        assert!(!transformed.changed);
        assert_eq!(transformed.pack, base);
        let (rows, overflow) = trace.render_rows();
        assert!(!overflow);
        let summary = rows
            .iter()
            .find(|row| row["row"] == "overlay_summary")
            .expect("overlay summary");
        assert_eq!(
            summary,
            &json!({
                "row": "overlay_summary",
                "v": 1,
                "reason": "all_windows_already_covered",
                "changed": false,
                "detail": null,
                "windows_offered": 1,
                "direct_offered_bytes": offered_bytes,
                "direct_admitted_bytes": 0,
                "direct_trimmed_bytes": null,
                "direct_cap_dropped_bytes": 0,
                "base_items": 0,
                "base_item_bytes": 0,
                "base_retained_bytes": 0,
                "base_covered_bytes": 0,
                "base_capacity_dropped_bytes": 0,
                "base_missing_offsets": 0,
                "base_fully_covered": null,
                "base_partial": null,
                "base_capacity_dropped_items": null,
                "base_assemble_deduplicated": base.deduplicated,
                "skip_increments": 0,
                "pack_deduplicated": base.deduplicated,
                "output_items": base.items.len(),
                "output_bytes": base.items.iter().map(|item| item.content.len()).sum::<usize>(),
            })
        );
    }

    #[test]
    fn overlay_summary_base_assemble_error_has_complete_row() {
        let content = b"class Primary {}\n";
        let (dir, paths) = fixture(&[("Primary.cs", content)]);
        let base = base_pack(
            dir.path(),
            &[(PathBuf::from("Primary.cs"), 0, content.len())],
        );
        let items = base
            .items
            .iter()
            .cloned()
            .map(|evidence| direct_context_item(dir.path(), evidence, None))
            .collect::<Vec<_>>();
        let invalid_root = dir.path().join("Primary.cs");
        let mut trace = StageTrace::test_trace(20);

        let (output, changed, _) =
            apply_direct_file_items(&invalid_root, "Primary", &paths, &items, None, &mut trace);

        assert!(!changed);
        assert_eq!(output, items);
        let (rows, overflow) = trace.render_rows();
        assert!(!overflow);
        let summary = rows
            .iter()
            .find(|row| row["row"] == "overlay_summary")
            .expect("overlay summary");
        assert_eq!(
            summary,
            &json!({
                "row": "overlay_summary",
                "v": 1,
                "reason": "base_assemble_error",
                "changed": false,
                "detail": format!("evidence root is not a directory: {}", invalid_root.display()),
                "windows_offered": null,
                "direct_offered_bytes": null,
                "direct_admitted_bytes": null,
                "direct_trimmed_bytes": null,
                "direct_cap_dropped_bytes": null,
                "base_items": null,
                "base_item_bytes": null,
                "base_retained_bytes": null,
                "base_covered_bytes": null,
                "base_capacity_dropped_bytes": null,
                "base_missing_offsets": 0,
                "base_fully_covered": null,
                "base_partial": null,
                "base_capacity_dropped_items": null,
                "base_assemble_deduplicated": null,
                "skip_increments": null,
                "pack_deduplicated": null,
                "output_items": output.len(),
                "output_bytes": output.iter().map(|item| item.content.len()).sum::<usize>(),
            })
        );
    }

    #[test]
    fn overlay_summary_base_gaps_has_complete_row() {
        let content = b"class Primary {}\n";
        let (dir, paths) = fixture(&[("Primary.cs", content)]);
        let base = base_pack(
            dir.path(),
            &[(PathBuf::from("Primary.cs"), 0, content.len())],
        );
        let mut items = base
            .items
            .iter()
            .cloned()
            .map(|evidence| direct_context_item(dir.path(), evidence, None))
            .collect::<Vec<_>>();
        items[0].file_sha256 = Some("incorrect-sha256".to_owned());
        let mut trace = StageTrace::test_trace(20);

        let (output, changed, _) =
            apply_direct_file_items(dir.path(), "Primary", &paths, &items, None, &mut trace);

        assert!(!changed);
        assert_eq!(output, items);
        let (rows, overflow) = trace.render_rows();
        assert!(!overflow);
        let summary = rows
            .iter()
            .find(|row| row["row"] == "overlay_summary")
            .expect("overlay summary");
        assert_eq!(
            summary,
            &json!({
                "row": "overlay_summary",
                "v": 1,
                "reason": "base_gaps_or_item_count_mismatch",
                "changed": false,
                "detail": "gaps=1 base_items=0 requests=1",
                "windows_offered": null,
                "direct_offered_bytes": null,
                "direct_admitted_bytes": null,
                "direct_trimmed_bytes": null,
                "direct_cap_dropped_bytes": null,
                "base_items": 0,
                "base_item_bytes": 0,
                "base_retained_bytes": null,
                "base_covered_bytes": null,
                "base_capacity_dropped_bytes": null,
                "base_missing_offsets": 0,
                "base_fully_covered": null,
                "base_partial": null,
                "base_capacity_dropped_items": null,
                "base_assemble_deduplicated": 0,
                "skip_increments": null,
                "pack_deduplicated": null,
                "output_items": output.len(),
                "output_bytes": output.iter().map(|item| item.content.len()).sum::<usize>(),
            })
        );
    }

    #[test]
    fn overlay_summary_missing_offsets_has_complete_row() {
        let content = b"class Primary {}\n";
        let (dir, paths) = fixture(&[("Primary.cs", content)]);
        let base = base_pack(
            dir.path(),
            &[(PathBuf::from("Primary.cs"), 0, content.len())],
        );
        let mut items = base
            .items
            .iter()
            .cloned()
            .map(|evidence| direct_context_item(dir.path(), evidence, None))
            .collect::<Vec<_>>();
        items[0].content_range = ContentRange::File;
        let mut trace = StageTrace::test_trace(20);

        let (output, changed, _) = apply_direct_file_items(
            dir.path(),
            "unrelated query",
            &paths,
            &items,
            None,
            &mut trace,
        );

        assert!(!changed);
        assert_eq!(output, items);
        let (rows, overflow) = trace.render_rows();
        assert!(!overflow);
        let summary = rows
            .iter()
            .find(|row| row["row"] == "overlay_summary")
            .expect("overlay summary");
        assert_eq!(
            summary,
            &json!({
                "row": "overlay_summary",
                "v": 1,
                "reason": "no_direct_windows",
                "changed": false,
                "detail": null,
                "windows_offered": 0,
                "direct_offered_bytes": 0,
                "direct_admitted_bytes": 0,
                "direct_trimmed_bytes": 0,
                "direct_cap_dropped_bytes": 0,
                "base_items": 0,
                "base_item_bytes": 0,
                "base_retained_bytes": 0,
                "base_covered_bytes": 0,
                "base_capacity_dropped_bytes": 0,
                "base_missing_offsets": 1,
                "base_fully_covered": null,
                "base_partial": null,
                "base_capacity_dropped_items": null,
                "base_assemble_deduplicated": 0,
                "skip_increments": 0,
                "pack_deduplicated": 0,
                "output_items": output.len(),
                "output_bytes": output.iter().map(|item| item.content.len()).sum::<usize>(),
            })
        );
    }
}
