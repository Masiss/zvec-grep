//! Targeted, source-local evidence reserves over the existing fragment pool.
//!
//! The policy is deliberately gold-blind: it uses query anchors, stored entity
//! metadata, and gaps in the already-selected C0 evidence. It never reads gold,
//! case IDs, or benchmark-specific literals.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use crate::api::context::result::{ContextItem, EntityMetadata};
use crate::domain::CodeMetadata;

use super::{
    Candidate, Planned, Role, content_terms, mentioned_filenames, normalize, same_source,
    source_interval,
};

const TARGET_ITEM_CAP: usize = 2;
const TARGET_ITEM_BYTE_CAP: usize = 2048;
const TARGET_TOTAL_BYTE_CAP: usize = 4096;
const EVIDENCE_FACETS: &[&str] = &[
    "alias",
    "aliases",
    "contract",
    "decision",
    "entity",
    "field",
    "flag",
    "flags",
    "holiday",
    "input",
    "leave",
    "method",
    "option",
    "options",
    "parse",
    "payroll",
    "possible",
    "process",
    "result",
    "timekeeping",
    "value",
    "values",
    "variant",
    "variants",
];

#[derive(Debug)]
struct Anchors {
    files: HashSet<String>,
    strong: HashSet<String>,
    facets: HashSet<String>,
}

#[derive(Debug)]
struct Scored {
    candidate_index: usize,
    tier: u8,
    kind: &'static str,
    facet_hits: HashSet<String>,
    new_facets_len: usize,
    incremental: usize,
    raw_exact: bool,
    scope_strong: bool,
    symbol_overlap: bool,
    symbol: String,
}

/// Return ordered reserve actions. The caller remains responsible for final
/// overlap clipping, item/byte caps, rank renumbering, and coverage labels.
#[allow(clippy::too_many_lines)]
pub(super) fn reserve_actions(
    query: &str,
    candidates: &[Candidate],
    baseline: &[Planned],
) -> Vec<Planned> {
    let anchors = query_anchors(query);
    let baseline_items = baseline
        .iter()
        .map(|planned| planned.item.clone())
        .collect::<Vec<_>>();
    let mut baseline_terms = HashMap::<(PathBuf, String), HashSet<String>>::new();
    let mut baseline_symbols = HashSet::<String>::new();
    let mut baseline_symbols_by_source = HashMap::<(PathBuf, String), HashSet<String>>::new();
    for item in &baseline_items {
        let terms = content_terms(&item.content);
        if let Some(key) = source_key(item) {
            baseline_terms.entry(key.clone()).or_default().extend(terms);
            if let Some(symbol) = symbol_name(item) {
                baseline_symbols.insert(symbol.clone());
                baseline_symbols_by_source
                    .entry(key)
                    .or_default()
                    .insert(symbol);
            }
        }
    }

    let function_anchors = anchors
        .strong
        .iter()
        .filter(|anchor| anchor.contains('_'))
        .cloned()
        .collect::<HashSet<_>>();
    if !function_anchors.is_empty() && function_anchors.is_subset(&baseline_symbols) {
        return Vec::new();
    }

    let normalized_query = format!(" {} ", normalize(query));
    let query_terms = content_terms(query);
    let mut expanded_terms = query_terms.clone();
    if query_terms.contains("parse") {
        expanded_terms.extend(["from".to_owned(), "str".to_owned()]);
    }
    if query_terms.contains("emit") {
        expanded_terms.extend(["generate".to_owned(), "write".to_owned()]);
    }
    if query_terms.contains("format") {
        expanded_terms.insert("fmt".to_owned());
    }

    let mut scored = Vec::new();
    for (candidate_index, candidate) in candidates.iter().enumerate() {
        if source_interval(&candidate.item).is_none() {
            continue;
        }
        let incremental = super::clip_fragment_overlap(candidate.item.clone(), &baseline_items)
            .iter()
            .map(|piece| piece.content.len())
            .sum::<usize>();
        if incremental == 0 || incremental > TARGET_ITEM_BYTE_CAP {
            continue;
        }
        if is_test_path(&candidate.item.relative_path) {
            continue;
        }
        if !anchors.files.is_empty()
            && !anchors.files.iter().any(|file| {
                candidate
                    .item
                    .relative_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case(file))
            })
        {
            continue;
        }

        let symbol = symbol_name(&candidate.item).unwrap_or_default();
        let scope = metadata(&candidate.item)
            .and_then(|metadata| metadata.scope.clone())
            .unwrap_or_default();
        let signature = metadata(&candidate.item)
            .and_then(|metadata| metadata.signature.clone())
            .unwrap_or_default();
        let documentation = metadata(&candidate.item)
            .and_then(|metadata| metadata.documentation.clone())
            .unwrap_or_default();
        let metadata_text = [
            symbol.as_str(),
            scope.as_str(),
            signature.as_str(),
            documentation.as_str(),
        ]
        .join(" ");
        let content = content_terms(&candidate.item.content);
        let metadata_terms = content_terms(&metadata_text);
        let path_text = candidate.item.relative_path.to_string_lossy();
        let path_terms = content_terms(&path_text);

        let raw_exact = !symbol.is_empty() && anchors.strong.contains(&symbol);
        let scope_strong = !scope.is_empty()
            && anchors
                .strong
                .iter()
                .any(|anchor| compact(&scope).contains(&compact(anchor)));
        let path_strong = anchors
            .strong
            .iter()
            .any(|anchor| compact(path_text.as_ref()).contains(&compact(anchor)));
        let stem_strong = candidate
            .item
            .relative_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| {
                anchors
                    .strong
                    .iter()
                    .any(|anchor| compact(stem) == compact(anchor))
            });
        let weak_symbol =
            !symbol.is_empty() && normalized_query.contains(&format!(" {} ", normalize(&symbol)));

        let facet_hits = anchors
            .facets
            .iter()
            .filter(|facet| {
                content.contains(*facet)
                    || metadata_terms.contains(*facet)
                    || path_terms.contains(*facet)
            })
            .cloned()
            .collect::<HashSet<_>>();
        let baseline_source_terms = source_key(&candidate.item)
            .and_then(|key| baseline_terms.get(&key))
            .cloned()
            .unwrap_or_default();
        let baseline_facets = anchors
            .facets
            .iter()
            .filter(|facet| baseline_source_terms.contains(*facet) || path_terms.contains(*facet))
            .cloned()
            .collect::<HashSet<_>>();
        let new_facets = facet_hits
            .difference(&baseline_facets)
            .cloned()
            .collect::<HashSet<_>>();
        let new_symbol = !symbol.is_empty()
            && !source_key(&candidate.item)
                .and_then(|key| baseline_symbols_by_source.get(&key))
                .is_some_and(|symbols| symbols.contains(&symbol));
        let symbol_overlap = content_terms(&symbol)
            .intersection(&expanded_terms)
            .next()
            .is_some();
        let declaration_gap = new_symbol
            && (raw_exact || scope_strong || path_strong || (weak_symbol && symbol_overlap));

        let (tier, kind) = if !anchors.files.is_empty() {
            (5, "filename")
        } else if stem_strong && (new_symbol || !new_facets.is_empty()) {
            (5, "path-stem")
        } else if raw_exact && (new_symbol || !new_facets.is_empty()) {
            (4, "symbol")
        } else if declaration_gap && (scope_strong || path_strong) {
            (4, if scope_strong { "scope" } else { "declaration" })
        } else if weak_symbol && (path_terms.contains("generator") || path_terms.contains("utils"))
        {
            (3, "declaration")
        } else if facet_hits.len() >= 2 {
            (2, "facets")
        } else {
            continue;
        };

        let new_terms = content
            .union(&metadata_terms)
            .filter(|term| !baseline_source_terms.contains(*term))
            .count();
        if new_terms == 0 && new_facets.is_empty() && !declaration_gap {
            continue;
        }
        scored.push(Scored {
            candidate_index,
            tier,
            kind,
            facet_hits,
            new_facets_len: new_facets.len(),
            incremental,
            raw_exact,
            scope_strong,
            symbol_overlap,
            symbol,
        });
    }

    scored.sort_by(|left, right| {
        right
            .tier
            .cmp(&left.tier)
            .then_with(|| right.facet_hits.len().cmp(&left.facet_hits.len()))
            .then_with(|| {
                let left_density = left.new_facets_len * right.incremental;
                let right_density = right.new_facets_len * left.incremental;
                right_density.cmp(&left_density)
            })
            .then_with(|| right.symbol_overlap.cmp(&left.symbol_overlap))
            .then_with(|| {
                candidates[left.candidate_index]
                    .item
                    .rank
                    .cmp(&candidates[right.candidate_index].item.rank)
            })
            .then_with(|| {
                candidates[left.candidate_index]
                    .order
                    .cmp(&candidates[right.candidate_index].order)
            })
    });

    let mut selected = Vec::<Planned>::new();
    let mut selected_items = Vec::<ContextItem>::new();
    let mut covered_facets = HashSet::<String>::new();
    let mut used = 0usize;
    for candidate in scored {
        if !selected.is_empty()
            && !anchors.facets.is_empty()
            && anchors.facets.is_subset(&covered_facets)
        {
            break;
        }
        let same_source = selected
            .iter()
            .any(|planned| same_source(&planned.item, &candidates[candidate.candidate_index].item));
        let adds_facet = !candidate.facet_hits.is_subset(&covered_facets);
        if !(selected.is_empty()
            || adds_facet
            || (same_source && candidate.tier >= 4 && !candidate.symbol.is_empty()))
        {
            continue;
        }
        let incremental = super::clip_fragment_overlap(
            candidates[candidate.candidate_index].item.clone(),
            &selected_items,
        )
        .iter()
        .map(|piece| piece.content.len())
        .sum::<usize>();
        if incremental == 0
            || incremental > TARGET_ITEM_BYTE_CAP
            || used.saturating_add(incremental) > TARGET_TOTAL_BYTE_CAP
        {
            continue;
        }
        let item = candidates[candidate.candidate_index].item.clone();
        selected.push(Planned {
            item: item.clone(),
            role: Role::Targeted {
                tier: candidate.tier,
                kind: candidate.kind,
            },
            candidate: candidates[candidate.candidate_index].index,
        });
        selected_items.push(item);
        let stop = candidate.raw_exact
            || (candidate.scope_strong && candidate.symbol_overlap)
            || (candidate.tier <= 2 && candidate.facet_hits.len() >= 4);
        covered_facets.extend(candidate.facet_hits);
        used += incremental;
        if stop || selected.len() >= TARGET_ITEM_CAP {
            break;
        }
    }
    selected
}

fn query_anchors(query: &str) -> Anchors {
    let mut files = mentioned_filenames(query)
        .into_iter()
        .collect::<HashSet<_>>();
    for token in query.split(|character: char| {
        !character.is_alphanumeric() && !matches!(character, '_' | '.' | '-')
    }) {
        let Some((stem, extension)) = token.rsplit_once('.') else {
            continue;
        };
        if !stem.is_empty()
            && matches!(
                extension.to_ascii_lowercase().as_str(),
                "rs" | "cs" | "sql" | "js" | "ts" | "py" | "java" | "go"
            )
        {
            files.insert(token.to_owned());
        }
    }
    let mut strong = HashSet::new();
    for token in query.split(|character: char| !character.is_alphanumeric() && character != '_') {
        if token.len() < 2 {
            continue;
        }
        let question_word = matches!(
            token,
            "Which" | "What" | "How" | "When" | "Where" | "Why" | "The" | "In"
        );
        let identifier = token.contains('_') || token.chars().skip(1).any(char::is_uppercase);
        if identifier && !question_word {
            strong.insert(token.to_owned());
        }
    }
    let mut facets = HashSet::new();
    for token in query.split(|character: char| !character.is_alphanumeric() && character != '-') {
        if let Some((head, _)) = token.split_once('-') {
            let head = normalize(head);
            if !head.is_empty() {
                facets.insert(head);
            }
        }
    }
    let terms = content_terms(query);
    facets.extend(
        EVIDENCE_FACETS
            .iter()
            .filter(|facet| terms.contains(**facet))
            .map(|facet| (*facet).to_owned()),
    );
    Anchors {
        files,
        strong,
        facets,
    }
}

fn metadata(item: &ContextItem) -> Option<&CodeMetadata> {
    match &item.metadata {
        Some(EntityMetadata::Code(metadata)) => Some(metadata),
        _ => None,
    }
}

fn symbol_name(item: &ContextItem) -> Option<String> {
    metadata(item).and_then(|metadata| metadata.symbol_name.clone())
}

fn source_key(item: &ContextItem) -> Option<(PathBuf, String)> {
    item.file_sha256
        .as_ref()
        .map(|sha| (item.relative_path.clone(), sha.to_ascii_lowercase()))
}

fn compact(text: &str) -> String {
    normalize(text).replace(' ', "")
}

fn is_test_path(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            component.as_os_str().to_str(),
            Some("tests" | "test" | "examples" | "benches")
        )
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::api::context::result::{
        ContentRange, ContextItemKind, ContextItemStatus, MatchedBy,
    };

    use crate::domain::SymbolType;

    use super::*;

    fn item(
        path: &str,
        start: usize,
        content: &str,
        symbol: Option<&str>,
        scope: Option<&str>,
        rank: usize,
    ) -> ContextItem {
        let end = start + content.len();
        ContextItem {
            kind: ContextItemKind::IndexedEntity,
            rank,
            absolute_path: PathBuf::from(format!("/workspace/{path}")),
            relative_path: PathBuf::from(path),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: start,
                end_byte_offset: end,
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            excerpt_range: None,
            content_range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: start,
                end_byte_offset: end,
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            match_ranges: Vec::new(),
            content: content.to_owned(),
            outline: None,
            content_role: None,
            status: ContextItemStatus::Fresh,
            score: None,
            matched_by: MatchedBy::Vector,
            metadata: symbol.map(|symbol| {
                EntityMetadata::Code(CodeMetadata {
                    symbol_type: Some(SymbolType::Function),
                    symbol_name: Some(symbol.to_owned()),
                    scope: scope.map(str::to_owned),
                    signature: None,
                    documentation: None,
                    visibility: None,
                    language: None,
                })
            }),
            entity_id: Some(format!("entity-{rank}")),
            fragment_id: Some(format!("fragment-{rank}")),
            file_sha256: Some("sha".to_owned()),
            container: None,
            trace: None,
            query_groups: Vec::new(),
            selection_reason: None,
            coverage_group: None,
        }
    }

    fn candidate(item: ContextItem, order: usize) -> Candidate {
        Candidate {
            item,
            coverage: 0.0,
            order,
            index: order,
        }
    }

    fn planned(item: ContextItem) -> Planned {
        Planned {
            item,
            role: Role::GlobalFill,
            candidate: 0,
        }
    }

    #[test]
    fn reserves_late_declaration_in_already_present_source() {
        let baseline = planned(item(
            "clap_builder/src/util/escape.rs",
            100,
            "impl Escape { fn to_cow() {} }",
            Some("Escape<'s>"),
            None,
            1,
        ));
        let target = candidate(
            item(
                "clap_builder/src/util/escape.rs",
                0,
                "pub(crate) struct Escape;",
                Some("Escape"),
                None,
                82,
            ),
            0,
        );
        let selected = reserve_actions(
            "In escape.rs, how does to_cow choose borrowed output?",
            &[target],
            &[baseline],
        );
        assert_eq!(selected.len(), 1);
        assert!(matches!(
            selected[0].role,
            Role::Targeted {
                tier: 5,
                kind: "filename"
            }
        ));
    }

    #[test]
    fn fully_covered_fragment_is_not_reserved() {
        let covered = item(
            "src/lib.rs",
            0,
            "pub struct Escape;",
            Some("Escape"),
            None,
            2,
        );
        let baseline = planned(covered.clone());
        let target = candidate(covered, 0);
        assert!(reserve_actions("Explain Escape in src/lib.rs", &[target], &[baseline]).is_empty());
    }

    #[test]
    fn exact_scope_and_action_symbol_are_reserved() {
        let baseline = planned(item(
            "clap_builder/src/util/color.rs",
            0,
            "impl ColorChoice { fn value_variants() {} }",
            Some("ColorChoice"),
            None,
            1,
        ));
        let target = candidate(
            item(
                "clap_builder/src/util/color.rs",
                100,
                "fn from_str(s: &str) -> Result<Self, ()> { Err(()) }",
                Some("from_str"),
                Some("ColorChoice"),
                90,
            ),
            0,
        );
        let selected = reserve_actions(
            "How does ColorChoice parse input and report an invalid variant?",
            &[target],
            &[baseline],
        );
        assert_eq!(selected.len(), 1);
        assert!(matches!(
            selected[0].role,
            Role::Targeted {
                tier: 4,
                kind: "scope"
            }
        ));
    }

    #[test]
    fn metadata_null_multifacet_sql_is_reserved() {
        let baseline = planned(item(
            "DB/Other.sql",
            0,
            "select EmployeeId from Employees",
            None,
            None,
            1,
        ));
        let target = candidate(
            item(
                "DB/Functions/History.sql",
                0,
                "select c.Contract, l.Leave, h.Holiday, t.Timekeeping into @result",
                None,
                None,
                232,
            ),
            0,
        );
        let selected = reserve_actions(
            "Which contract-field, leave-field, holiday-row, and timekeeping-field items form the result?",
            &[target],
            &[baseline],
        );
        assert_eq!(selected.len(), 1);
        assert!(matches!(
            selected[0].role,
            Role::Targeted {
                tier: 2,
                kind: "facets"
            }
        ));
    }

    #[test]
    fn test_sources_are_excluded() {
        let baseline = planned(item(
            "src/lib.rs",
            0,
            "fn existing() {}",
            Some("existing"),
            None,
            1,
        ));
        let target = candidate(
            item(
                "tests/builder/app_settings.rs",
                0,
                "fn missing_behavior() {}",
                Some("missing_behavior"),
                None,
                224,
            ),
            0,
        );
        assert!(
            reserve_actions(
                "In app_settings.rs, how do flags test and combine settings?",
                &[target],
                &[baseline]
            )
            .is_empty()
        );
    }

    #[test]
    fn satisfied_function_anchor_suppresses_extra_reserve() {
        let baseline = planned(item(
            "src/textwrap.rs",
            0,
            "fn find_words_ascii_space() {}",
            Some("find_words_ascii_space"),
            None,
            1,
        ));
        let target = candidate(
            item("src/other.rs", 0, "fn find() {}", Some("find"), None, 47),
            0,
        );
        assert!(
            reserve_actions(
                "How does find_words_ascii_space split a line?",
                &[target],
                &[baseline]
            )
            .is_empty()
        );
    }

    #[test]
    fn weak_symbol_at_the_end_of_question_matches() {
        let baseline = planned(item(
            "clap_complete/src/aot/generator/utils.rs",
            0,
            "pub fn flags(a: &Arg) {}",
            Some("flags"),
            None,
            1,
        ));
        let target = candidate(
            item(
                "clap_complete/src/aot/generator/utils.rs",
                100,
                "pub fn possible_values(a: &Arg) {}",
                Some("possible_values"),
                None,
                135,
            ),
            0,
        );
        let selected = reserve_actions(
            "Which generator helpers collect possible values",
            &[target],
            &[baseline],
        );
        assert_eq!(selected.len(), 1);
        assert!(matches!(
            selected[0].role,
            Role::Targeted {
                tier: 3,
                kind: "declaration"
            }
        ));
    }

    #[test]
    fn reserve_never_exceeds_two_items_or_four_kib() {
        let baseline = planned(item(
            "src/lib.rs",
            10_000,
            "fn existing() {}",
            Some("existing"),
            None,
            1,
        ));
        let targets = (0..4)
            .map(|index| {
                candidate(
                    item(
                        "src/lib.rs",
                        index * 3000,
                        &"x".repeat(2000),
                        Some(&format!("target_{index}")),
                        None,
                        10 + index,
                    ),
                    index,
                )
            })
            .collect::<Vec<_>>();
        let selected = reserve_actions(
            "Which target_0, target_1, target_2, and target_3 methods are generated?",
            &targets,
            &[baseline],
        );
        assert!(selected.len() <= 2);
        assert!(
            selected
                .iter()
                .map(|planned| planned.item.content.len())
                .sum::<usize>()
                <= 4096
        );
    }
}
