//! E9b: trade two signal-free windows inside one entity for a single declaration-bearing one.
//!
//! `ZVEC_RAG_ENTITY_EXCHANGE=1` rewrites the selected surface after every selector and overlay has
//! contributed and before the request budget choke point. For one delivered entity it replaces the
//! entity's two lowest-density delivered windows with one caller-chosen `density == 2` window that the
//! entity does not deliver yet, provided `len(in) <= len(out1) + len(out2)`. The item count therefore
//! drops by exactly one per exchange and the delivered bytes never grow, so the budget and the range
//! verification stay the sole owners of delivery size.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::api::context::result::{ContentRange, ContextItem};

use super::context::{read_source_range, source_bom_shift};

/// Bytes read from the entity head when locating its first non-blank line.
const HEAD_PROBE_BYTES: usize = 8 * 1024;

/// At most this many exchanges may land in one request's delivered surface.
const MAX_EXCHANGES_PER_REQUEST: usize = 2;

type EntityKey = (PathBuf, String);

/// What one request's exchange did; emitted by the opt-in dose sink and asserted by the tests.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct EntityExchangeStats {
    /// Delivered entities with a readable text span that were examined.
    pub entities_considered: usize,
    /// Entities with fewer than two delivered windows, so there is no out-pair to trade.
    pub skipped_no_pair: usize,
    /// Entities that already deliver a `density == 2` window.
    pub skipped_already_dense: usize,
    /// Entities with a `density == 2` not-yet-delivered pool candidate.
    pub in_found: usize,
    /// Exchanges accepted.
    pub accepted: usize,
    /// In-windows refused because they are larger than the out-pair they would replace.
    pub refused_by_size: usize,
    /// Entities whose span or head could not be read back.
    pub unreadable: usize,
    pub items_before: usize,
    pub items_after: usize,
    pub bytes_before: usize,
    pub bytes_after: usize,
}

/// One accepted exchange, kept for the dose sink.
#[derive(Clone, Debug)]
pub(super) struct EntityExchange {
    pub relative_path: PathBuf,
    pub entity_id: String,
    pub out_ranges: [(usize, usize); 2],
    pub out_densities: [u8; 2],
    pub in_range: (usize, usize),
    pub in_density: u8,
    pub out_bytes: usize,
    pub in_bytes: usize,
}

/// Exchanges at most [`MAX_EXCHANGES_PER_REQUEST`] out-pairs for in-windows, in place.
///
/// Entities are visited in the order of their earliest delivered member's rank. An accepted exchange
/// lands in the slot of the earlier of the two out-windows and keeps that slot's rank; the later slot is
/// removed, so the item count drops by one and no other entity's delivery moves.
pub(super) fn exchange_within_entities(
    items: &mut Vec<ContextItem>,
    pool: &[ContextItem],
    root: &Path,
) -> (EntityExchangeStats, Vec<EntityExchange>) {
    let mut stats = EntityExchangeStats {
        items_before: items.len(),
        bytes_before: items.iter().map(|item| item.content.len()).sum(),
        ..EntityExchangeStats::default()
    };
    let mut exchanges = Vec::new();
    let mut groups: Vec<(EntityKey, Vec<usize>)> = Vec::new();
    let mut group_of: HashMap<EntityKey, usize> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        let Some(key) = entity_key(item) else {
            continue;
        };
        if let Some(&group) = group_of.get(&key) {
            groups[group].1.push(index);
        } else {
            group_of.insert(key.clone(), groups.len());
            groups.push((key, vec![index]));
        }
    }
    let pool_index = pool_windows(pool, &group_of);
    let mut order = (0..groups.len()).collect::<Vec<_>>();
    order.sort_by(|&left, &right| group_order(&items, &groups[left], &groups[right]));
    let mut replacements: HashMap<usize, ContextItem> = HashMap::new();
    let mut removed: HashSet<usize> = HashSet::new();
    for group in order {
        if stats.accepted >= MAX_EXCHANGES_PER_REQUEST {
            break;
        }
        let (key, members) = &groups[group];
        let Some(span) = entity_span(&items[members[0]], root) else {
            stats.unreadable += 1;
            continue;
        };
        let Some(head) = head_line(root, &key.0, span) else {
            stats.unreadable += 1;
            continue;
        };
        // A group with a member outside its own span is left alone: the span is not a valid frame.
        if members.iter().any(|&index| {
            window(&items[index]).is_none_or(|range| range.0 < span.0 || range.1 > span.1)
        }) {
            continue;
        }
        stats.entities_considered += 1;
        if members.len() < 2 {
            stats.skipped_no_pair += 1;
            continue;
        }
        let densities: Vec<u8> = members
            .iter()
            .map(|&index| window(&items[index]).map_or(0, |range| density(range, span, head)))
            .collect();
        let (first, second) = lowest_density_pair(&items, members, &densities);
        if densities.contains(&2) {
            stats.skipped_already_dense += 1;
            continue;
        }
        let delivered: HashSet<(usize, usize)> = members
            .iter()
            .filter_map(|&index| window(&items[index]))
            .collect();
        let mut candidate: Option<(usize, (usize, usize), usize)> = None;
        for &(candidate_index, range) in pool_index.get(key).into_iter().flatten() {
            let inside = range.0 >= span.0 && range.1 <= span.1 && range.1 > range.0;
            if !inside || delivered.contains(&range) || density(range, span, head) != 2 {
                continue;
            }
            let item = &pool[candidate_index];
            // Densest (all two here), then lowest rank, then lowest byte start.
            let better = candidate.is_none_or(|(_, _, best_rank)| item.rank < best_rank);
            if better {
                candidate = Some((candidate_index, range, item.rank));
            }
        }
        let Some((candidate_index, in_range, _)) = candidate else {
            continue;
        };
        stats.in_found += 1;
        let out_bytes = items[members[first]].content.len() + items[members[second]].content.len();
        let in_bytes = pool[candidate_index].content.len();
        if in_bytes > out_bytes {
            stats.refused_by_size += 1;
            continue;
        }
        let (earlier, later) = (
            members[first].min(members[second]),
            members[first].max(members[second]),
        );
        let mut replacement = pool[candidate_index].clone();
        replacement.rank = items[earlier].rank;
        replacements.insert(earlier, replacement);
        removed.insert(later);
        stats.accepted += 1;
        exchanges.push(EntityExchange {
            relative_path: key.0.clone(),
            entity_id: key.1.clone(),
            out_ranges: [
                window(&items[members[first]]).unwrap_or((0, 0)),
                window(&items[members[second]]).unwrap_or((0, 0)),
            ],
            out_densities: [densities[first], densities[second]],
            in_range,
            in_density: 2,
            out_bytes,
            in_bytes,
        });
    }
    if !removed.is_empty() {
        let mut rebuilt = Vec::with_capacity(items.len() - removed.len());
        for (index, item) in std::mem::take(items).into_iter().enumerate() {
            if removed.contains(&index) {
                continue;
            }
            rebuilt.push(replacements.remove(&index).unwrap_or(item));
        }
        *items = rebuilt;
    }
    stats.items_after = items.len();
    stats.bytes_after = items.iter().map(|item| item.content.len()).sum();
    debug_assert_eq!(stats.items_before - stats.accepted, stats.items_after);
    debug_assert!(stats.bytes_after <= stats.bytes_before);
    (stats, exchanges)
}

/// Writes one JSON line per request when the dose sink is configured. Observational only.
pub(super) fn record(stats: &EntityExchangeStats, exchanges: &[EntityExchange], query: &str) {
    let Ok(path) = std::env::var("ZVEC_RAG_ENTITY_EXCHANGE_DIAG_FILE") else {
        return;
    };
    let row = serde_json::json!({
        "query": query,
        "pack": std::env::var("ZVEC_RAG_EVIDENCE_PACK_FILE").ok(),
        "stats": {
            "entities_considered": stats.entities_considered,
            "skipped_no_pair": stats.skipped_no_pair,
            "skipped_already_dense": stats.skipped_already_dense,
            "in_found": stats.in_found,
            "accepted": stats.accepted,
            "refused_by_size": stats.refused_by_size,
            "unreadable": stats.unreadable,
            "items_before": stats.items_before,
            "items_after": stats.items_after,
            "bytes_before": stats.bytes_before,
            "bytes_after": stats.bytes_after,
        },
        "exchanges": exchanges.iter().map(|exchange| serde_json::json!({
            "entity_id": exchange.entity_id,
            "path": exchange.relative_path,
            "out": [
                [exchange.out_ranges[0].0, exchange.out_ranges[0].1],
                [exchange.out_ranges[1].0, exchange.out_ranges[1].1],
            ],
            "out_densities": exchange.out_densities,
            "in": [exchange.in_range.0, exchange.in_range.1],
            "in_density": exchange.in_density,
            "out_bytes": exchange.out_bytes,
            "in_bytes": exchange.in_bytes,
        })).collect::<Vec<_>>(),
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

fn entity_key(item: &ContextItem) -> Option<EntityKey> {
    let entity_id = item.entity_id.clone()?;
    item.file_sha256.as_ref()?;
    Some((item.relative_path.clone(), entity_id))
}

/// Earliest delivered member's rank, then path and entity id, for a deterministic visit order.
fn group_order(
    items: &[ContextItem],
    left: &(EntityKey, Vec<usize>),
    right: &(EntityKey, Vec<usize>),
) -> std::cmp::Ordering {
    let earliest = |group: &(EntityKey, Vec<usize>)| {
        group
            .1
            .iter()
            .map(|&index| items[index].rank)
            .min()
            .unwrap_or(usize::MAX)
    };
    earliest(left)
        .cmp(&earliest(right))
        .then_with(|| left.0.cmp(&right.0))
}

/// The entity's own source span in original-source byte offsets.
///
/// `ContextItem::range` is the stored entity `source_range` in decoded-text coordinates while a
/// delivered `content_range` uses original source bytes; for a UTF-8 BOM file the two differ by three
/// bytes, so the span is shifted with the selector's rule.
fn entity_span(item: &ContextItem, root: &Path) -> Option<(usize, usize)> {
    let ContentRange::Text {
        start_byte_offset,
        end_byte_offset,
        ..
    } = item.range
    else {
        return None;
    };
    (end_byte_offset > start_byte_offset).then(|| {
        let shift = source_bom_shift(root, &item.relative_path);
        (start_byte_offset + shift, end_byte_offset + shift)
    })
}

/// First non-blank line of the entity span: `(start, end)` in original-source bytes.
fn head_line(root: &Path, relative: &Path, span: (usize, usize)) -> Option<(usize, usize)> {
    let read_end = span.0 + (span.1 - span.0).min(HEAD_PROBE_BYTES);
    let bytes = read_source_range(root, relative, span.0, read_end)?;
    let head_start = bytes.iter().position(|byte| !byte.is_ascii_whitespace())?;
    let head_end = bytes[head_start..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(bytes.len(), |offset| head_start + offset + 1);
    Some((span.0 + head_start, span.0 + head_end))
}

/// Frozen E11 density: 2 intersects the declaration head line, 1 starts inside the first quarter, else 0.
fn density(window: (usize, usize), span: (usize, usize), head: (usize, usize)) -> u8 {
    if window.0 < head.1 && window.1 > head.0 {
        return 2;
    }
    if window.0 >= span.0 && window.0 - span.0 <= (span.1 - span.0) / 4 {
        return 1;
    }
    0
}

/// `ContentRange::Text` window offsets; `Byte`/`File` ranges have no text coordinates to rewrite.
fn window(item: &ContextItem) -> Option<(usize, usize)> {
    let ContentRange::Text {
        start_byte_offset,
        end_byte_offset,
        ..
    } = item.content_range
    else {
        return None;
    };
    (end_byte_offset >= start_byte_offset).then_some((start_byte_offset, end_byte_offset))
}

/// The entity's two lowest-density delivered members: lowest density first, ties to the highest rank.
fn lowest_density_pair(
    items: &[ContextItem],
    members: &[usize],
    densities: &[u8],
) -> (usize, usize) {
    let mut slots = (0..members.len()).collect::<Vec<_>>();
    slots.sort_by_key(|&slot| {
        let (start, _) = window(&items[members[slot]]).unwrap_or((0, 0));
        (
            densities[slot],
            usize::MAX - items[members[slot]].rank,
            usize::MAX - start,
            slot,
        )
    });
    (slots[0], slots[1])
}

/// Text windows of the candidate pool, indexed by the delivered entity they belong to.
fn pool_windows(
    pool: &[ContextItem],
    group_of: &HashMap<EntityKey, usize>,
) -> HashMap<EntityKey, Vec<(usize, (usize, usize))>> {
    let mut windows: HashMap<EntityKey, Vec<(usize, (usize, usize))>> = HashMap::new();
    for (index, candidate) in pool.iter().enumerate() {
        let Some(key) = entity_key(candidate) else {
            continue;
        };
        if !group_of.contains_key(&key) {
            continue;
        }
        let Some(range) = window(candidate) else {
            continue;
        };
        windows.entry(key).or_default().push((index, range));
    }
    windows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::context::result::{
        ContextContentRole, ContextItemKind, ContextItemStatus, MatchedBy,
    };

    // `fn target() {` is bytes 2..15, so the head line is 2..16 and the first quarter ends at 13.
    const SOURCE: &str = "\n\nfn target() {\n    body();\n}\n// tail\ntail();\n";

    struct Fixture {
        directory: tempfile::TempDir,
        text: String,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().expect("temporary directory");
            std::fs::create_dir_all(directory.path().join("src")).expect("src directory");
            std::fs::write(directory.path().join("src/lib.rs"), SOURCE).expect("source file");
            Self {
                directory,
                text: SOURCE.to_owned(),
            }
        }

        fn item(
            &self,
            entity: (usize, usize),
            window: (usize, usize),
            rank: usize,
            entity_id: Option<&str>,
        ) -> ContextItem {
            ContextItem {
                kind: ContextItemKind::IndexedEntity,
                rank,
                absolute_path: self.directory.path().join("src/lib.rs"),
                relative_path: PathBuf::from("src/lib.rs"),
                range: text_range(entity),
                excerpt_range: None,
                content_range: text_range(window),
                match_ranges: Vec::new(),
                content: self.text[window.0..window.1].to_owned(),
                outline: None,
                content_role: Some(ContextContentRole::Source),
                status: ContextItemStatus::Fresh,
                score: Some(1.0),
                matched_by: MatchedBy::Fts,
                metadata: None,
                entity_id: entity_id.map(str::to_owned),
                fragment_id: Some(format!("frag-{rank}")),
                file_sha256: Some("sha-a".to_owned()),
                container: None,
                trace: None,
                query_groups: Vec::new(),
                selection_reason: None,
                coverage_group: None,
            }
        }
    }

    fn text_range(offsets: (usize, usize)) -> ContentRange {
        ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: offsets.0,
            end_byte_offset: offsets.1,
            start_byte_column: 0,
            end_byte_column: 0,
        }
    }

    #[test]
    fn two_signal_free_windows_are_exchanged_for_the_head_window() {
        let fixture = Fixture::new();
        let entity = (0, SOURCE.len());
        let head = (2, 15);
        let mut items = vec![
            fixture.item(entity, (29, 36), 5, Some("entity-a")),
            fixture.item(entity, (37, 44), 7, Some("entity-a")),
        ];
        let pool = vec![fixture.item(entity, head, 20, Some("entity-a"))];
        let (stats, exchanges) =
            exchange_within_entities(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.entities_considered, 1);
        assert_eq!(stats.skipped_no_pair, 0);
        assert_eq!(stats.skipped_already_dense, 0);
        assert_eq!(stats.in_found, 1);
        assert_eq!(stats.accepted, 1);
        assert_eq!(stats.refused_by_size, 0);
        assert_eq!(items.len(), 1);
        assert_eq!(stats.items_before, 2);
        assert_eq!(stats.items_after, 1);
        // Lands in the earlier slot and keeps that slot's rank.
        assert_eq!(items[0].content, SOURCE[head.0..head.1]);
        assert_eq!(items[0].rank, 5);
        assert!(stats.bytes_after <= stats.bytes_before);
        assert_eq!(exchanges.len(), 1);
        assert_eq!(exchanges[0].out_densities, [0, 0]);
        assert_eq!(exchanges[0].in_density, 2);
    }

    #[test]
    fn an_entity_that_already_delivers_a_head_window_is_skipped() {
        let fixture = Fixture::new();
        let entity = (0, SOURCE.len());
        let mut items = vec![
            fixture.item(entity, (2, 15), 5, Some("entity-a")),
            fixture.item(entity, (37, 44), 7, Some("entity-a")),
        ];
        let pool = vec![fixture.item(entity, (3, 14), 20, Some("entity-a"))];
        let (stats, exchanges) =
            exchange_within_entities(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.entities_considered, 1);
        assert_eq!(stats.skipped_already_dense, 1);
        assert_eq!(stats.in_found, 0);
        assert_eq!(stats.accepted, 0);
        assert!(exchanges.is_empty());
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].content, SOURCE[2..15]);
    }

    #[test]
    fn an_in_window_larger_than_the_out_pair_is_refused() {
        let fixture = Fixture::new();
        let entity = (0, SOURCE.len());
        let mut items = vec![
            fixture.item(entity, (29, 34), 5, Some("entity-a")),
            fixture.item(entity, (37, 41), 7, Some("entity-a")),
        ];
        let pool = vec![fixture.item(entity, (2, 16), 20, Some("entity-a"))];
        let (stats, exchanges) =
            exchange_within_entities(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.in_found, 1);
        assert_eq!(stats.refused_by_size, 1);
        assert_eq!(stats.accepted, 0);
        assert!(exchanges.is_empty());
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].content, SOURCE[29..34]);
        assert!(stats.bytes_after <= stats.bytes_before);
    }

    #[test]
    fn a_single_member_entity_has_no_out_pair() {
        let fixture = Fixture::new();
        let entity = (0, SOURCE.len());
        let mut items = vec![fixture.item(entity, (37, 44), 7, Some("entity-a"))];
        let pool = vec![fixture.item(entity, (2, 15), 20, Some("entity-a"))];
        let (stats, _) = exchange_within_entities(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.entities_considered, 1);
        assert_eq!(stats.skipped_no_pair, 1);
        assert_eq!(stats.accepted, 0);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].content, SOURCE[37..44]);
    }

    #[test]
    fn items_without_an_entity_are_left_untouched() {
        let fixture = Fixture::new();
        let mut items = vec![
            fixture.item((0, SOURCE.len()), (29, 36), 1, None),
            fixture.item((0, SOURCE.len()), (37, 44), 2, None),
        ];
        let pool = vec![fixture.item((0, SOURCE.len()), (2, 15), 3, None)];
        let (stats, exchanges) =
            exchange_within_entities(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.entities_considered, 0);
        assert_eq!(stats.accepted, 0);
        assert!(exchanges.is_empty());
        assert_eq!(items.len(), 2);
    }
}
