//! E10: per-file cap on delivered windows with refill at constant delivered bytes.
//!
//! `ZVEC_RAG_PER_FILE_CAP=<N>` rewrites the selected surface after every selector and overlay has
//! contributed and before the request budget choke point. Each `relative_path` keeps its first `N`
//! windows by rank; the windows the cap drops are replaced from the flattened candidate pool in
//! global rank order, so the pack is reallocated onto further files instead of shrinking. The
//! request budget stays the only owner of delivery size: refill stops at the remaining bytes/items.
//!
//! Not in this rewrite: density choice (E11), body coalescing (E7), eviction scoring (E9b), and
//! anything that changes ranking or recall depth. Survivors keep their rank and position.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::api::context::options::ContextBudget;
use crate::api::context::result::{ContentRange, ContextItem};

/// What one request's cap did; emitted by the opt-in dose sink and asserted by the tests.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct PerFileCapStats {
    /// The configured cap.
    pub cap: usize,
    /// Distinct files delivered after the rewrite.
    pub files: usize,
    /// Most windows delivered from one file after the rewrite.
    pub max_windows_in_file: usize,
    /// Windows the cap evicted.
    pub dropped: usize,
    /// Bytes the evicted windows carried.
    pub dropped_bytes: usize,
    /// Pool candidates examined during refill.
    pub refill_candidates: usize,
    /// Pool candidates admitted by refill.
    pub admitted: usize,
    pub items_before: usize,
    pub items_after: usize,
    pub bytes_before: usize,
    pub bytes_after: usize,
    /// True when at least one file carried more than `cap` delivered windows.
    pub cap_bound: bool,
}

type WindowKey = (PathBuf, String);

/// Caps each file's delivered windows at `cap` and refills the freed bytes from `pool`.
///
/// `items` is the rendered delivered surface; `pool` is the flattened candidate list. Survivors
/// keep their relative order. Refill never admits a window the cap would immediately evict: a
/// candidate is only taken when its file still has fewer than `cap` delivered windows.
pub(super) fn apply(
    items: &mut Vec<ContextItem>,
    pool: &[ContextItem],
    cap: usize,
    budget: ContextBudget,
) -> PerFileCapStats {
    let mut stats = PerFileCapStats {
        cap,
        items_before: items.len(),
        bytes_before: items.iter().map(|item| item.content.len()).sum(),
        ..PerFileCapStats::default()
    };
    if cap == 0 {
        stats.files = distinct_files(items);
        stats.max_windows_in_file = max_windows_in_file(items);
        stats.items_after = items.len();
        stats.bytes_after = stats.bytes_before;
        return stats;
    }

    // Cap: keep the lowest-ranked `cap` windows per file, in their existing order.
    let mut order = (0..items.len()).collect::<Vec<_>>();
    order.sort_by(|&left, &right| {
        items[left]
            .rank
            .cmp(&items[right].rank)
            .then_with(|| left.cmp(&right))
    });
    let mut seen: HashMap<PathBuf, usize> = HashMap::new();
    let mut kept = vec![false; items.len()];
    for index in order {
        let count = seen.entry(items[index].relative_path.clone()).or_default();
        if *count < cap {
            *count += 1;
            kept[index] = true;
        } else {
            stats.dropped += 1;
            stats.dropped_bytes += items[index].content.len();
            stats.cap_bound = true;
        }
    }
    if stats.dropped > 0 {
        let mut survivors = Vec::with_capacity(items.len() - stats.dropped);
        for (index, item) in std::mem::take(items).into_iter().enumerate() {
            if kept[index] {
                survivors.push(item);
            }
        }
        *items = survivors;
    }

    // Refill: global rank order over the pool, skipping already-delivered windows.
    let mut delivered: HashSet<WindowKey> = items
        .iter()
        .map(|item| (item.relative_path.clone(), range_key(&item.content_range)))
        .collect();
    let mut per_file: HashMap<PathBuf, usize> = HashMap::new();
    for item in items.iter() {
        *per_file.entry(item.relative_path.clone()).or_default() += 1;
    }
    let mut bytes = items.iter().map(|item| item.content.len()).sum::<usize>();
    let mut candidates = (0..pool.len()).collect::<Vec<_>>();
    candidates.sort_by(|&left, &right| {
        let (a, b) = (&pool[left], &pool[right]);
        a.rank
            .cmp(&b.rank)
            .then_with(|| a.relative_path.cmp(&b.relative_path))
            .then_with(|| range_key(&a.content_range).cmp(&range_key(&b.content_range)))
    });
    stats.refill_candidates = candidates.len();
    for index in candidates {
        let candidate = &pool[index];
        let key = (
            candidate.relative_path.clone(),
            range_key(&candidate.content_range),
        );
        if delivered.contains(&key) {
            continue;
        }
        let count = per_file.get(&candidate.relative_path).copied().unwrap_or(0);
        if count >= cap {
            continue;
        }
        let size = candidate.content.len();
        if items.len() + 1 > budget.max_items || bytes.saturating_add(size) > budget.max_bytes {
            if items.len() + 1 > budget.max_items {
                break;
            }
            continue;
        }
        delivered.insert(key);
        per_file.insert(candidate.relative_path.clone(), count + 1);
        bytes += size;
        stats.admitted += 1;
        items.push(candidate.clone());
    }
    items.sort_by_key(|item| item.rank);

    stats.files = distinct_files(items);
    stats.max_windows_in_file = max_windows_in_file(items);
    stats.items_after = items.len();
    stats.bytes_after = items.iter().map(|item| item.content.len()).sum();
    debug_assert!(stats.bytes_after <= budget.max_bytes);
    debug_assert!(stats.items_after <= budget.max_items);
    stats
}

/// Writes one JSON line per request when the dose sink is configured. Observational only.
pub(super) fn record(stats: &PerFileCapStats, query: &str) {
    let Ok(path) = std::env::var("ZVEC_RAG_PER_FILE_CAP_DIAG_FILE") else {
        return;
    };
    let row = serde_json::json!({
        "query": query,
        "pack": std::env::var("ZVEC_RAG_EVIDENCE_PACK_FILE").ok(),
        "stats": {
            "cap": stats.cap,
            "files": stats.files,
            "max_windows_in_file": stats.max_windows_in_file,
            "dropped": stats.dropped,
            "dropped_bytes": stats.dropped_bytes,
            "refill_candidates": stats.refill_candidates,
            "admitted": stats.admitted,
            "items_before": stats.items_before,
            "items_after": stats.items_after,
            "bytes_before": stats.bytes_before,
            "bytes_after": stats.bytes_after,
            "cap_bound": stats.cap_bound,
        },
    });
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    else {
        return;
    };
    use std::io::Write;
    let _ = writeln!(file, "{row}");
}

/// Identity of one delivered window inside one file.
fn range_key(range: &ContentRange) -> String {
    match range {
        ContentRange::File => "file".to_owned(),
        ContentRange::Text {
            start_byte_offset,
            end_byte_offset,
            ..
        } => format!("t:{start_byte_offset}-{end_byte_offset}"),
        ContentRange::Byte {
            start_offset,
            end_offset,
        } => format!("b:{start_offset}-{end_offset}"),
    }
}

fn distinct_files(items: &[ContextItem]) -> usize {
    items
        .iter()
        .map(|item| item.relative_path.as_path())
        .collect::<HashSet<_>>()
        .len()
}

fn max_windows_in_file(items: &[ContextItem]) -> usize {
    let mut per_file: HashMap<&std::path::Path, usize> = HashMap::new();
    for item in items {
        *per_file.entry(item.relative_path.as_path()).or_default() += 1;
    }
    per_file.values().copied().max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::context::result::{
        ContextItemStatus, ContextQueryGroupMatch, ContextQueryGroupRole, MatchedBy,
    };

    fn text_item(path: &str, rank: usize, start: usize, end: usize, bytes: usize) -> ContextItem {
        let range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: start,
            end_byte_offset: end,
            start_byte_column: 0,
            end_byte_column: 0,
        };
        ContextItem {
            kind: crate::api::context::result::ContextItemKind::IndexedEntity,
            rank,
            absolute_path: PathBuf::from(format!("/workspace/{path}")),
            relative_path: PathBuf::from(path),
            range: range.clone(),
            excerpt_range: None,
            content_range: range,
            match_ranges: Vec::new(),
            content: "x".repeat(bytes),
            outline: None,
            content_role: None,
            status: ContextItemStatus::Fresh,
            score: Some(1.0),
            matched_by: MatchedBy::Lexical,
            metadata: None,
            entity_id: None,
            fragment_id: Some(format!("fragment-{path}-{start}")),
            file_sha256: None,
            container: None,
            trace: None,
            query_groups: vec![ContextQueryGroupMatch {
                id: "primary".to_owned(),
                query: "q".to_owned(),
                role: ContextQueryGroupRole::Primary,
                rank,
                matched_by: MatchedBy::Lexical,
            }],
            selection_reason: None,
            coverage_group: None,
        }
    }

    const BUDGET: ContextBudget = ContextBudget {
        max_bytes: 200,
        max_items: 8,
    };

    #[test]
    fn per_file_cap_is_opt_in_and_strict() {
        let policy = |entries: &[(&str, &str)]| {
            crate::pipelines::indexed_search::selection::SelectionPolicy::from_lookup(|name| {
                entries
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            })
        };
        assert_eq!(policy(&[]).per_file_cap, None);
        assert_eq!(
            policy(&[("ZVEC_RAG_PER_FILE_CAP", "2")]).per_file_cap,
            Some(2)
        );
        assert_eq!(
            policy(&[("ZVEC_RAG_PER_FILE_CAP", " 3 ")]).per_file_cap,
            Some(3)
        );
        assert_eq!(policy(&[("ZVEC_RAG_PER_FILE_CAP", "0")]).per_file_cap, None);
        assert_eq!(
            policy(&[("ZVEC_RAG_PER_FILE_CAP", "two")]).per_file_cap,
            None
        );
    }

    #[test]
    fn per_file_cap_off_is_inert() {
        let mut items = vec![
            text_item("a.rs", 1, 0, 10, 20),
            text_item("a.rs", 2, 20, 30, 20),
            text_item("a.rs", 3, 40, 50, 20),
        ];
        let before = items.clone();
        let stats = apply(&mut items, &[], 0, BUDGET);
        assert_eq!(items, before);
        assert_eq!(stats.dropped, 0);
        assert!(!stats.cap_bound);
    }

    #[test]
    fn per_file_cap_binds_and_refill_restores_bytes() {
        let mut items = vec![
            text_item("busy.rs", 1, 0, 10, 20),
            text_item("busy.rs", 2, 10, 20, 20),
            text_item("busy.rs", 3, 20, 30, 20),
            text_item("busy.rs", 4, 30, 40, 20),
        ];
        let pool = vec![
            text_item("busy.rs", 5, 40, 50, 20),
            text_item("other.rs", 6, 0, 10, 20),
            text_item("third.rs", 7, 0, 10, 20),
        ];
        let stats = apply(&mut items, &pool, 2, BUDGET);
        assert!(stats.cap_bound);
        assert_eq!(stats.dropped, 2);
        assert_eq!(stats.dropped_bytes, 40);
        assert_eq!(stats.admitted, 2);
        assert_eq!(stats.bytes_before, 80);
        assert_eq!(stats.bytes_after, 80);
        assert_eq!(
            items
                .iter()
                .map(|item| item.relative_path.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            vec!["busy.rs", "busy.rs", "other.rs", "third.rs"]
        );
        assert_eq!(stats.max_windows_in_file, 2);
    }

    #[test]
    fn per_file_cap_refill_never_exceeds_budget() {
        let mut items = vec![
            text_item("busy.rs", 1, 0, 10, 90),
            text_item("busy.rs", 2, 10, 20, 90),
            text_item("busy.rs", 3, 20, 30, 90),
        ];
        let pool = vec![
            text_item("other.rs", 4, 0, 10, 90),
            text_item("third.rs", 5, 0, 10, 90),
            text_item("fourth.rs", 6, 0, 10, 90),
        ];
        let stats = apply(&mut items, &pool, 2, BUDGET);
        assert!(stats.bytes_after <= BUDGET.max_bytes);
        assert!(stats.items_after <= BUDGET.max_items);
        assert_eq!(stats.admitted, 0);
    }

    #[test]
    fn per_file_cap_skips_already_delivered_windows() {
        let mut items = vec![
            text_item("busy.rs", 1, 0, 10, 20),
            text_item("busy.rs", 2, 10, 20, 20),
            text_item("busy.rs", 3, 20, 30, 20),
        ];
        let pool = vec![text_item("busy.rs", 1, 0, 10, 20)];
        let stats = apply(&mut items, &pool, 2, BUDGET);
        assert_eq!(stats.admitted, 0);
        assert_eq!(stats.refill_candidates, 1);
        assert_eq!(stats.items_after, 2);
    }
}
