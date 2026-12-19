use std::path::Path;

use crate::{
    EngineError,
    api::context::result::{ContentRange, ContextItem, ContextItemKind, ContextQueryGroupMatch},
};

use super::super::types::SearchPlanResult;
use super::NormalizedContextGroup;
use super::target::{context_item_target, file_freshness_status};

pub(super) fn search_plan_to_context_items(
    result: &SearchPlanResult,
    workspace_root: &Path,
    group: &NormalizedContextGroup,
) -> Result<Vec<ContextItem>, EngineError> {
    result
        .hits
        .iter()
        .map(|hit| {
            let target = context_item_target(hit, workspace_root)?;
            Ok(ContextItem {
                kind: ContextItemKind::IndexedEntity,
                rank: hit.rank,
                absolute_path: workspace_root.join(hit.file.relative_path()),
                relative_path: hit.file.relative_path().to_path_buf(),
                range: hit.entity.source_range().into(),
                excerpt_range: target.excerpt_range,
                content_range: target.content_range,
                match_ranges: Vec::new(),
                content: target.content,
                outline: crate::extraction::code_outline(
                    hit.file.relative_path().as_ref(),
                    hit.entity.content(),
                    hit.entity.metadata(),
                ),
                content_role: Some(target.content_role),
                status: file_freshness_status(workspace_root, &hit.file),
                score: Some(hit.score),
                matched_by: hit.matched_by,
                metadata: hit.entity.metadata().cloned(),
                entity_id: Some(hit.entity.id().as_str().to_owned()),
                fragment_id: hit
                    .evidence
                    .first()
                    .map(|evidence| evidence.fragment.id.as_str().to_owned()),
                file_sha256: hit
                    .file
                    .snapshot()
                    .content_hash
                    .map(|hash| crate::utils::bytes_to_hex(&hash)),
                container: None,
                trace: hit.trace.clone(),
                query_groups: vec![ContextQueryGroupMatch {
                    id: group.id.clone(),
                    query: group.query.clone(),
                    role: group.role,
                    rank: hit.rank,
                    matched_by: hit.matched_by,
                }],
                selection_reason: None,
                coverage_group: None,
            })
        })
        .collect()
}

fn same_source(left: &ContextItem, right: &ContextItem) -> bool {
    left.relative_path == right.relative_path && left.file_sha256 == right.file_sha256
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

pub(super) fn source_overlap_ratio(item: &ContextItem, other: &ContextItem) -> f64 {
    if !same_source(item, other) {
        return 0.0;
    }
    range_overlap_ratio(&item.content_range, &other.content_range)
}

fn context_byte_offsets(range: &ContentRange) -> Option<(usize, usize)> {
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

fn text_range_for_slice(
    range: &ContentRange,
    content: &str,
    local_start: usize,
    local_end: usize,
) -> Option<ContentRange> {
    let ContentRange::Text {
        start_line,
        start_byte_column,
        start_byte_offset,
        ..
    } = range
    else {
        return None;
    };
    #[allow(clippy::naive_bytecount)]
    let position = |local: usize| -> (usize, usize) {
        let prefix = &content[..local];
        let newlines = prefix
            .as_bytes()
            .iter()
            .filter(|&&byte| byte == b'\n')
            .count();
        let column = match prefix.rfind('\n') {
            Some(index) => local.saturating_sub(index + 1),
            None => start_byte_column.saturating_add(local),
        };
        (start_line.saturating_add(newlines), column)
    };
    let (start_line, start_byte_column) = position(local_start);
    let (end_line, end_byte_column) = position(local_end);
    Some(ContentRange::Text {
        start_line,
        end_line,
        start_byte_offset: start_byte_offset.saturating_add(local_start),
        end_byte_offset: start_byte_offset.saturating_add(local_end),
        start_byte_column,
        end_byte_column,
    })
}

/// Subtracts byte ranges already delivered by `selected` from one fragment.
/// Each remainder keeps its own verified half-open source coordinates, and
/// fully duplicated fragments produce no item. Non-text or inconsistent
/// coordinates are returned unchanged so the verifier can fail closed.
pub(super) fn clip_fragment_overlap(
    item: ContextItem,
    selected: &[ContextItem],
) -> Vec<ContextItem> {
    let Some((start, end)) = context_byte_offsets(&item.content_range) else {
        return vec![item];
    };
    let len = item.content.len();
    if end < start
        || end.saturating_sub(start) != len
        || !matches!(item.content_range, ContentRange::Text { .. })
    {
        return vec![item];
    }
    let mut blocked = Vec::new();
    for other in selected.iter().filter(|other| same_source(&item, other)) {
        let Some((other_start, other_end)) = context_byte_offsets(&other.content_range) else {
            continue;
        };
        if other_end <= other_start {
            continue;
        }
        let from = other_start.max(start).saturating_sub(start);
        let to = other_end.min(end).saturating_sub(start);
        if from >= to || from > len || to > len {
            continue;
        }
        if !item.content.is_char_boundary(from) || !item.content.is_char_boundary(to) {
            return vec![item];
        }
        blocked.push((from, to));
    }
    if blocked.is_empty() {
        return vec![item];
    }
    blocked.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (from, to) in blocked {
        if let Some(last) = merged.last_mut()
            && from <= last.1
        {
            last.1 = last.1.max(to);
            continue;
        }
        merged.push((from, to));
    }
    let mut remainders = Vec::new();
    let mut cursor = 0usize;
    for (from, to) in merged {
        if from > cursor {
            remainders.push((cursor, from));
        }
        cursor = cursor.max(to);
    }
    if cursor < len {
        remainders.push((cursor, len));
    }
    let mut clipped = Vec::new();
    for (from, to) in remainders {
        let Some(slice) = item.content.get(from..to) else {
            continue;
        };
        if slice.is_empty() {
            continue;
        }
        let Some(range) = text_range_for_slice(&item.content_range, &item.content, from, to) else {
            continue;
        };
        let mut piece = item.clone();
        piece.content.clear();
        piece.content.push_str(slice);
        piece.content_range = range.clone();
        piece.excerpt_range = Some(range);
        clipped.push(piece);
    }
    clipped
}
