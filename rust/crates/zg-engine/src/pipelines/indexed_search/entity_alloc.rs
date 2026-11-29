//! E11: one 1:1 window replacement per delivered entity, chosen by local density.
//!
//! `ZVEC_RAG_ENTITY_ALLOC=1` rewrites the selected surface after every selector and overlay has
//! contributed and before the request budget choke point. For one delivered entity it replaces the
//! entity's lowest-density window with the entity's best not-yet-delivered pool candidate when the
//! candidate is denser and no larger. The rewrite never changes the item count, never removes another
//! entity's item, and never adds bytes, so the budget and range verification stay the sole owners of
//! delivery size.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::api::context::result::{ContentRange, ContextItem};

use super::context::{read_source_range, source_bom_shift};

/// Bytes read from the entity head when locating its first non-blank line.
const HEAD_PROBE_BYTES: usize = 8 * 1024;

type EntityKey = (PathBuf, String);

/// What one request's rewrite did; emitted by the opt-in dose sink and asserted by the tests.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct EntityAllocStats {
    /// Delivered entities considered (a `(path, entity_id)` group with a readable text span).
    pub entities: usize,
    /// Entities with at least one not-yet-delivered same-entity pool candidate.
    pub with_candidate: usize,
    /// Entities whose best candidate is denser than the entity's lowest-density member.
    pub density_eligible: usize,
    /// Replacements accepted.
    pub swaps: usize,
    /// Density-eligible candidates refused because they are larger than the member they would replace.
    pub refused_by_size: usize,
    /// Entities whose span could not be read back, so no local choice was possible.
    pub unreadable: usize,
    pub items: usize,
    pub bytes_before: usize,
    pub bytes_after: usize,
}

/// One accepted replacement, kept for the dose sink and the control-case read-out.
#[derive(Clone, Debug)]
pub(super) struct EntityAllocSwap {
    pub relative_path: PathBuf,
    pub entity_id: String,
    pub out_range: (usize, usize),
    pub out_density: u8,
    pub in_range: (usize, usize),
    pub in_density: u8,
    pub out_bytes: usize,
    pub in_bytes: usize,
}

/// Replaces at most one window per entity, in place.
///
/// The item count and the position of every item are preserved: the replacement lands in the slot of
/// the member it replaces and keeps that member's rank, so no other entity's delivery moves.
pub(super) fn replace_one_per_entity(
    items: &mut [ContextItem],
    pool: &[ContextItem],
    root: &Path,
) -> (EntityAllocStats, Vec<EntityAllocSwap>) {
    let mut stats = EntityAllocStats {
        items: items.len(),
        bytes_before: items.iter().map(|item| item.content.len()).sum(),
        ..EntityAllocStats::default()
    };
    let mut swaps = Vec::new();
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
    for (key, members) in groups {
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
        stats.entities += 1;
        let densities: Vec<u8> = members
            .iter()
            .map(|&index| window(&items[index]).map_or(0, |range| density(range, span, head)))
            .collect();
        let Some(out_slot) = lowest_density_slot(&items, &members, &densities) else {
            continue;
        };
        let out_density = densities[out_slot];
        let delivered: HashSet<(usize, usize)> = members
            .iter()
            .filter_map(|&index| window(&items[index]))
            .collect();
        let mut candidates: Vec<(u8, usize, usize, (usize, usize), usize)> = pool_index
            .get(&key)
            .into_iter()
            .flatten()
            .filter_map(|&(candidate_index, range)| {
                let inside = range.0 >= span.0 && range.1 <= span.1 && range.1 > range.0;
                if !inside || delivered.contains(&range) {
                    return None;
                }
                let density = density(range, span, head);
                let item = &pool[candidate_index];
                Some((
                    density,
                    item.rank,
                    candidate_index,
                    range,
                    item.content.len(),
                ))
            })
            .collect();
        if candidates.is_empty() {
            continue;
        }
        stats.with_candidate += 1;
        // Best candidate: highest density, then lowest rank, then lowest byte start.
        candidates.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
                .then_with(|| left.3.0.cmp(&right.3.0))
        });
        let (in_density, _, candidate_index, in_range, in_bytes) = candidates[0];
        if in_density <= out_density {
            continue;
        }
        stats.density_eligible += 1;
        let out_item = &items[members[out_slot]];
        let out_range = window(out_item).unwrap_or((0, 0));
        let out_bytes = out_item.content.len();
        if in_bytes > out_bytes {
            stats.refused_by_size += 1;
            continue;
        }
        let old_rank = items[members[out_slot]].rank;
        let mut replacement = pool[candidate_index].clone();
        replacement.rank = old_rank;
        items[members[out_slot]] = replacement;
        stats.swaps += 1;
        swaps.push(EntityAllocSwap {
            relative_path: key.0,
            entity_id: key.1,
            out_range,
            out_density,
            in_range,
            in_density,
            out_bytes,
            in_bytes,
        });
    }
    stats.bytes_after = items.iter().map(|item| item.content.len()).sum();
    debug_assert_eq!(stats.items, items.len());
    debug_assert!(stats.bytes_after <= stats.bytes_before);
    (stats, swaps)
}

/// Writes one JSON line per request when the dose sink is configured. Observational only.
pub(super) fn record(stats: &EntityAllocStats, swaps: &[EntityAllocSwap], query: &str) {
    let Ok(path) = std::env::var("ZVEC_RAG_ENTITY_ALLOC_DIAG_FILE") else {
        return;
    };
    let row = serde_json::json!({
        "query": query,
        "pack": std::env::var("ZVEC_RAG_EVIDENCE_PACK_FILE").ok(),
        "stats": {
            "entities": stats.entities,
            "with_candidate": stats.with_candidate,
            "density_eligible": stats.density_eligible,
            "swaps": stats.swaps,
            "refused_by_size": stats.refused_by_size,
            "unreadable": stats.unreadable,
            "items": stats.items,
            "bytes_before": stats.bytes_before,
            "bytes_after": stats.bytes_after,
        },
        "swaps": swaps.iter().map(|swap| serde_json::json!({
            "entity_id": swap.entity_id,
            "path": swap.relative_path,
            "out": [swap.out_range.0, swap.out_range.1],
            "out_density": swap.out_density,
            "in": [swap.in_range.0, swap.in_range.1],
            "in_density": swap.in_density,
            "out_bytes": swap.out_bytes,
            "in_bytes": swap.in_bytes,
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

/// v1 density: 2 intersects the declaration head line, 1 starts inside the first quarter, else 0.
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

/// Lowest density wins; ties go to the highest rank, then the latest window for determinism.
fn lowest_density_slot(
    items: &[ContextItem],
    members: &[usize],
    densities: &[u8],
) -> Option<usize> {
    let mut best: Option<(u8, usize, usize, usize)> = None;
    for (slot, &index) in members.iter().enumerate() {
        let (start, _) = window(&items[index]).unwrap_or((0, 0));
        let key = (
            densities[slot],
            usize::MAX - items[index].rank,
            usize::MAX - start,
            slot,
        );
        if best.is_none_or(|current| key < current) {
            best = Some(key);
        }
    }
    best.map(|key| key.3)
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
    fn a_dense_head_candidate_replaces_the_low_density_tail() {
        let fixture = Fixture::new();
        let entity = (0, SOURCE.len());
        let tail = (16, SOURCE.len());
        let head = (2, 16);
        let mut items = vec![fixture.item(entity, tail, 1, Some("entity-a"))];
        let pool = vec![fixture.item(entity, head, 9, Some("entity-a"))];
        let (stats, swaps) = replace_one_per_entity(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.entities, 1);
        assert_eq!(stats.with_candidate, 1);
        assert_eq!(stats.density_eligible, 1);
        assert_eq!(stats.swaps, 1);
        assert_eq!(stats.refused_by_size, 0);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].content, SOURCE[head.0..head.1]);
        assert_eq!(items[0].rank, 1);
        assert!(stats.bytes_after <= stats.bytes_before);
        assert_eq!(swaps[0].out_density, 0);
        assert_eq!(swaps[0].in_density, 2);
    }

    #[test]
    fn a_larger_candidate_is_refused_and_the_member_stays() {
        let fixture = Fixture::new();
        let entity = (0, SOURCE.len());
        let tail = (36, SOURCE.len());
        let head = (2, 16);
        let mut items = vec![fixture.item(entity, tail, 1, Some("entity-a"))];
        let pool = vec![fixture.item(entity, head, 9, Some("entity-a"))];
        let (stats, swaps) = replace_one_per_entity(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.density_eligible, 1);
        assert_eq!(stats.refused_by_size, 1);
        assert_eq!(stats.swaps, 0);
        assert!(swaps.is_empty());
        assert_eq!(items[0].content, SOURCE[tail.0..tail.1]);
        assert!(stats.bytes_after <= stats.bytes_before);
    }

    #[test]
    fn only_one_replacement_happens_per_entity() {
        let fixture = Fixture::new();
        let entity = (0, SOURCE.len());
        let tail_one = (16, 26);
        let tail_two = (28, 36);
        let head = (2, 8);
        let mut items = vec![
            fixture.item(entity, tail_one, 5, Some("entity-a")),
            fixture.item(entity, tail_two, 1, Some("entity-a")),
        ];
        let pool = vec![
            fixture.item(entity, head, 9, Some("entity-a")),
            fixture.item(entity, (9, 15), 4, Some("entity-a")),
        ];
        let (stats, _) = replace_one_per_entity(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.swaps, 1);
        assert_eq!(items.len(), 2);
        let replaced = items
            .iter()
            .position(|item| item.rank == 5)
            .expect("kept rank");
        // Both head windows are dense; the lower pool rank wins the single slot.
        assert_eq!(items[replaced].content, SOURCE[9..15]);
        assert_ne!(items[replaced].content, SOURCE[head.0..head.1]);
        let untouched = items
            .iter()
            .find(|item| item.rank == 1)
            .expect("other member");
        assert_eq!(untouched.content, SOURCE[tail_two.0..tail_two.1]);
    }

    #[test]
    fn items_without_an_entity_are_left_untouched() {
        let fixture = Fixture::new();
        let mut items = vec![fixture.item((0, SOURCE.len()), (36, 44), 1, None)];
        let pool = vec![fixture.item((0, SOURCE.len()), (2, 16), 2, None)];
        let before = items[0].content.clone();
        let (stats, swaps) = replace_one_per_entity(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.entities, 0);
        assert_eq!(stats.swaps, 0);
        assert!(swaps.is_empty());
        assert_eq!(items[0].content, before);
    }

    #[test]
    fn an_unreadable_span_is_left_untouched() {
        let fixture = Fixture::new();
        let mut items = vec![fixture.item((0, SOURCE.len()), (16, 44), 1, Some("entity-a"))];
        items[0].relative_path = PathBuf::from("src/missing.rs");
        let mut candidate = fixture.item((0, SOURCE.len()), (2, 16), 2, Some("entity-a"));
        candidate.relative_path = PathBuf::from("src/missing.rs");
        let before = items[0].content.clone();
        let (stats, _) = replace_one_per_entity(&mut items, &[candidate], fixture.directory.path());
        assert_eq!(stats.unreadable, 1);
        assert_eq!(stats.swaps, 0);
        assert_eq!(items[0].content, before);
    }

    #[test]
    fn a_candidate_outside_the_entity_span_is_not_eligible() {
        let fixture = Fixture::new();
        let entity = (2, 28);
        let mut items = vec![fixture.item(entity, (16, 26), 1, Some("entity-a"))];
        let pool = vec![fixture.item(entity, (36, 44), 3, Some("entity-a"))];
        let (stats, _) = replace_one_per_entity(&mut items, &pool, fixture.directory.path());
        assert_eq!(stats.with_candidate, 0);
        assert_eq!(stats.swaps, 0);
    }
}
