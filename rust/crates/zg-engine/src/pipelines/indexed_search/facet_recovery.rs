//! SQL-only source completion from an enumerated facet list.

use std::collections::{HashMap, HashSet};

#[cfg(test)]
use async_trait::async_trait;

use crate::{
    EngineError, EngineResult,
    api::context::{
        options::ContextRouteMode as SearchRouteMode,
        result::{
            MatchedBy, SearchFinalTrace, SearchFusionTrace, SearchHitTrace, SearchRecallTrace,
        },
    },
    domain::{Content, Entity, EntityFragment, FileFormat, FileId, FileRecord, Range},
    models::ModelError,
    storage::types::{StorageSearchFilter, StorageSearchHit, StoredEntity, StoredSearchData},
};

use super::pipeline::{
    FragmentSignals, ResolvedSearchRoute, SearchEmbeddingRuntime, SearchEvidence, SearchHit,
};
use super::storage::SearchStorage;

const ROUTE_PREFIX: &str = "facet-";
const FACET_LIMIT: usize = 5;
const SOURCE_ITEM_CAP: usize = 8;
const SOURCE_BYTE_CAP: usize = 8 * 1024;
const RRF_K: f64 = 60.0;
const NOUNS: &[&str] = &["records", "rows", "items", "fields", "data"];

#[derive(Clone, Debug)]
pub(super) struct FacetFragment {
    pub entity: Entity,
    pub fragment: EntityFragment,
}

#[derive(Clone, Debug)]
pub(super) struct FacetSource {
    pub file: FileRecord,
    pub fragments: Vec<FacetFragment>,
}

#[derive(Clone, Debug)]
pub(super) struct FacetRoute {
    id: String,
    query: String,
    hits: Vec<StorageSearchHit>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct FacetCompletion {
    pub source: Option<FacetSource>,
    routes: Vec<FacetRoute>,
}

#[derive(Debug)]
struct SourceSupport {
    file_id: FileId,
    path: String,
    routes: HashSet<String>,
    best_rank: usize,
}

struct ModelQueryVector {
    values: Vec<f32>,
}

pub(super) fn enabled() -> bool {
    std::env::var("ZVEC_RAG_FACET_SOURCE_COMPLETION").is_ok_and(|value| value == "1")
}

pub(super) fn parse_facets(query: &str) -> Vec<String> {
    let words = words_with_offsets(query);
    for (which_index, (which, _, _)) in words.iter().enumerate() {
        if !which.eq_ignore_ascii_case("which") {
            continue;
        }
        let Some(noun_index) = words[which_index + 1..]
            .iter()
            .position(|(word, _, _)| NOUNS.contains(&word.to_ascii_lowercase().as_str()))
            .map(|offset| which_index + 1 + offset)
        else {
            continue;
        };
        let list = &query[words[which_index].2..words[noun_index].1];
        if !list.contains(',') {
            continue;
        }
        let facets = split_facet_list(list);
        if (3..=6).contains(&facets.len()) {
            return facets;
        }
    }
    Vec::new()
}

fn split_facet_list(list: &str) -> Vec<String> {
    list.split(',')
        .flat_map(|part| {
            let trimmed = part.trim();
            let conjunction = words_with_offsets(trimmed)
                .into_iter()
                .rev()
                .find(|(word, _, _)| word.eq_ignore_ascii_case("and"));
            match conjunction {
                Some((_, start, end)) if start == 0 => vec![trimmed[end..].trim()],
                Some((_, start, end)) => {
                    vec![trimmed[..start].trim(), trimmed[end..].trim()]
                }
                None => vec![trimmed],
            }
        })
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn words_with_offsets(text: &str) -> Vec<(&str, usize, usize)> {
    let mut words = Vec::new();
    let mut start = None;
    for (index, character) in text.char_indices() {
        if character.is_alphanumeric() || character == '_' || character == '-' {
            start.get_or_insert(index);
        } else if let Some(begin) = start.take() {
            words.push((&text[begin..index], begin, index));
        }
    }
    if let Some(begin) = start {
        words.push((&text[begin..], begin, text.len()));
    }
    words
}

pub(super) async fn recover_source(
    facets: &[String],
    model: &dyn SearchEmbeddingRuntime,
    storage: &dyn SearchStorage,
    filter: Option<&StorageSearchFilter>,
) -> Result<FacetCompletion, EngineError> {
    if facets.is_empty() {
        return Ok(FacetCompletion::default());
    }
    let sql_files = storage
        .list_file_paths()?
        .into_iter()
        .filter(|(_, path)| {
            path.file_name()
                .is_some_and(|name| FileFormat::from_file_name(name).contains(&FileFormat::Sql))
        })
        .map(|(id, _)| id)
        .collect::<HashSet<_>>();
    if sql_files.is_empty() {
        return Ok(FacetCompletion::default());
    }
    let mut sql_filter = filter.cloned().unwrap_or_default();
    if let Some(existing) = sql_filter.file_ids.as_ref() {
        sql_filter.file_ids = Some(
            existing
                .iter()
                .copied()
                .filter(|id| sql_files.contains(id))
                .collect(),
        );
    } else {
        sql_filter.file_ids = Some(sql_files.into_iter().collect());
    }
    if sql_filter.file_ids.as_ref().is_some_and(Vec::is_empty) {
        return Ok(FacetCompletion::default());
    }

    let routes = facets
        .iter()
        .enumerate()
        .map(|(index, facet)| ResolvedSearchRoute {
            id: format!("{ROUTE_PREFIX}{:02}", index + 1),
            mode: SearchRouteMode::Vector,
            query: facet.clone(),
        })
        .collect::<Vec<_>>();
    let embedded = embed_routes(&routes, model).await?;
    let model_name = model.info().model().reference();
    let mut lookup = Vec::new();
    for route in &routes {
        let vector = embedded.get(&route.id).ok_or_else(|| {
            EngineError::internal("facet embedding model returned no query vector")
        })?;
        let mut hits =
            storage.search_vector(&model_name, &vector.values, FACET_LIMIT, Some(&sql_filter))?;
        hits.truncate(FACET_LIMIT);
        lookup.push(FacetRoute {
            id: route.id.clone(),
            query: route.query.clone(),
            hits,
        });
    }

    let rank_one = lookup
        .iter()
        .filter_map(|route| route.hits.first())
        .cloned()
        .collect::<Vec<_>>();
    let rank_one_data = storage.load_search_hits(&rank_one)?;
    let mut supports = HashMap::<FileId, SourceSupport>::new();
    for route in &lookup {
        let Some(hit) = route.hits.first() else {
            continue;
        };
        let Some(stored) = rank_one_data.entities.get(&hit.entity_id) else {
            continue;
        };
        if !valid_owner(stored, hit) {
            return Err(EngineError::storage_failure(
                "facet rank-1 hit has inconsistent ownership",
            ));
        }
        let support = supports
            .entry(hit.file_id)
            .or_insert_with(|| SourceSupport {
                file_id: hit.file_id,
                path: stored
                    .file
                    .relative_path()
                    .as_ref()
                    .to_string_lossy()
                    .into_owned(),
                routes: HashSet::new(),
                best_rank: 1,
            });
        support.routes.insert(route.id.clone());
    }
    let Some(source) = choose_source(supports.into_values().collect()) else {
        return Ok(FacetCompletion {
            source: None,
            routes: lookup,
        });
    };
    let selected_hits = lookup
        .iter()
        .flat_map(|route| {
            route
                .hits
                .iter()
                .filter(|hit| hit.file_id == source.file_id)
        })
        .cloned()
        .collect::<Vec<_>>();
    let data = storage.load_search_hits(&selected_hits)?;
    let fragments = accepted_fragments(&selected_hits, &data)?;
    let file = data
        .entities
        .values()
        .find(|stored| stored.file.id() == source.file_id)
        .map(|stored| stored.file.clone());
    Ok(FacetCompletion {
        source: file
            .zip((!fragments.is_empty()).then_some(fragments))
            .map(|(file, fragments)| FacetSource { file, fragments }),
        routes: lookup,
    })
}

async fn embed_routes(
    routes: &[ResolvedSearchRoute],
    model: &dyn SearchEmbeddingRuntime,
) -> Result<HashMap<String, ModelQueryVector>, EngineError> {
    let maximum = model.info().model().max_batch_size();
    let mut output = HashMap::new();
    for batch in routes.chunks(maximum) {
        let queries = batch
            .iter()
            .map(|route| route.query.clone())
            .collect::<Vec<_>>();
        let vectors = model
            .embed_queries(&queries)
            .await
            .map_err(ModelError::into_engine_error)?;
        if vectors.len() != batch.len() {
            return Err(EngineError::internal(
                "embedding model returned the wrong number of facet query vectors",
            ));
        }
        for (route, values) in batch.iter().zip(vectors) {
            output.insert(route.id.clone(), ModelQueryVector { values });
        }
    }
    Ok(output)
}

fn valid_owner(stored: &StoredEntity, hit: &StorageSearchHit) -> bool {
    stored.entity.id() == &hit.entity_id
        && stored.entity.file_id() == hit.file_id
        && stored.file.id() == hit.file_id
}

fn choose_source(mut supports: Vec<SourceSupport>) -> Option<SourceSupport> {
    supports.retain(|support| support.routes.len() >= 2);
    supports.sort_by(|left, right| {
        right
            .routes
            .len()
            .cmp(&left.routes.len())
            .then_with(|| left.best_rank.cmp(&right.best_rank))
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.file_id.cmp(&right.file_id))
    });
    supports.into_iter().next()
}

fn accepted_fragments(
    hits: &[StorageSearchHit],
    data: &StoredSearchData,
) -> Result<Vec<FacetFragment>, EngineError> {
    let mut accepted = Vec::<FacetFragment>::new();
    let mut seen = HashSet::new();
    let mut bytes = 0usize;
    for hit in hits.iter().take(FACET_LIMIT * 6) {
        let Some(stored) = data.entities.get(&hit.entity_id) else {
            continue;
        };
        if !valid_owner(stored, hit) {
            return Err(EngineError::storage_failure(
                "facet source hit has inconsistent ownership",
            ));
        }
        let Some(fragment) = data.fragments.get(&hit.document_id) else {
            continue;
        };
        if fragment.id.as_str() != hit.document_id
            || !stored
                .entity
                .fragments()
                .iter()
                .any(|owned| owned == fragment)
        {
            return Err(EngineError::storage_failure(
                "facet source fragment has inconsistent ownership",
            ));
        }
        if !seen.insert(hit.document_id.clone()) {
            continue;
        }
        let content = match stored.entity.content() {
            Content::Text(content) | Content::Code(content) => content,
            _ => {
                return Err(EngineError::storage_failure(
                    "facet source fragment has non-text content",
                ));
            }
        };
        let length = fragment_content_len(content, fragment.range)?;
        if bytes.saturating_add(length) > SOURCE_BYTE_CAP || accepted.len() >= SOURCE_ITEM_CAP {
            return Ok(Vec::new());
        }
        bytes += length;
        accepted.push(FacetFragment {
            entity: stored.entity.clone(),
            fragment: fragment.clone(),
        });
    }
    accepted.sort_by_key(|fragment| {
        (
            source_start(&fragment.entity, fragment.fragment.range),
            source_end(&fragment.entity, fragment.fragment.range),
            fragment.fragment.id.as_str().to_owned(),
        )
    });
    Ok(accepted)
}

fn source_start(entity: &Entity, range: Range) -> u64 {
    range_start(entity.source_range()).saturating_add(range_start(range))
}

fn source_end(entity: &Entity, range: Range) -> u64 {
    let full_length = match entity.content() {
        Content::Text(content) | Content::Code(content) => content.len() as u64,
        _ => 0,
    };
    range_start(entity.source_range()).saturating_add(match range {
        Range::Full => full_length,
        _ => range_end(range),
    })
}

fn range_start(range: Range) -> u64 {
    match range {
        Range::Full => 0,
        Range::Byte(range) => range.start_offset(),
        Range::Text(range) => range.start_byte_offset() as u64,
    }
}

fn range_end(range: Range) -> u64 {
    match range {
        Range::Full => 0,
        Range::Byte(range) => range.end_offset(),
        Range::Text(range) => range.end_byte_offset() as u64,
    }
}

fn fragment_content_len(content: &str, range: Range) -> EngineResult<usize> {
    match range {
        Range::Full => Ok(content.len()),
        Range::Byte(range) => content
            .get(
                usize::try_from(range.start_offset()).map_err(|_| {
                    EngineError::storage_failure("facet byte start exceeds platform limits")
                })?..usize::try_from(range.end_offset()).map_err(|_| {
                    EngineError::storage_failure("facet byte end exceeds platform limits")
                })?,
            )
            .map(str::len)
            .ok_or_else(|| EngineError::storage_failure("invalid facet fragment byte range")),
        Range::Text(range) => content
            .get(
                usize::try_from(range.start_byte_offset() as u64).map_err(|_| {
                    EngineError::storage_failure("facet text start exceeds platform limits")
                })?
                    ..usize::try_from(range.end_byte_offset() as u64).map_err(|_| {
                        EngineError::storage_failure("facet text end exceeds platform limits")
                    })?,
            )
            .map(str::len)
            .ok_or_else(|| EngineError::storage_failure("invalid facet fragment text range")),
    }
}

pub(super) fn merge_source(hits: &mut Vec<SearchHit>, completion: &FacetCompletion, trace: bool) {
    let Some(source) = &completion.source else {
        return;
    };
    for fragment in &source.fragments {
        let id = fragment.fragment.id.as_str();
        let recall = completion
            .routes
            .iter()
            .flat_map(|route| {
                route
                    .hits
                    .iter()
                    .filter(move |hit| hit.document_id == id)
                    .map(|hit| SearchRecallTrace {
                        path: SearchRouteMode::Vector,
                        route_id: route.id.clone(),
                        query: route.query.clone(),
                        found: true,
                        rank: Some(
                            route
                                .hits
                                .iter()
                                .position(|item| item.document_id == id)
                                .unwrap_or(0)
                                + 1,
                        ),
                        score: Some(hit.score),
                        forced: false,
                        reason: None,
                    })
            })
            .collect::<Vec<_>>();
        if let Some(existing) = hits.iter_mut().find(|hit| {
            hit.evidence
                .first()
                .is_some_and(|item| item.fragment.id.as_str() == id)
        }) {
            if let Some(existing_trace) = existing.trace.as_mut() {
                for item in recall {
                    merge_recall(&mut existing_trace.recall, item);
                }
            }
            continue;
        }
        let score = recall
            .iter()
            .filter_map(|item| item.rank)
            .map(|rank| 1.0 / (RRF_K + rank as f64))
            .sum();
        let vector_score = recall
            .iter()
            .filter_map(|item| item.score)
            .fold(0.0, f64::max);
        let rank = hits.len() + 1;
        hits.push(SearchHit {
            entity: fragment.entity.clone(),
            file: source.file.clone(),
            evidence: vec![SearchEvidence {
                fragment: fragment.fragment.clone(),
            }],
            rank,
            score,
            matched_by: MatchedBy::Vector,
            signals: Some(FragmentSignals {
                fts: 0.0,
                vector: vector_score,
            }),
            trace: trace.then_some(SearchHitTrace {
                recall,
                ranking: None,
                fusion: SearchFusionTrace {
                    rank,
                    score,
                    forced: false,
                },
                final_selection: SearchFinalTrace {
                    returned_by_limit: false,
                    cutoff_rank: usize::MAX,
                },
            }),
        });
    }
}

fn merge_recall(target: &mut Vec<SearchRecallTrace>, next: SearchRecallTrace) {
    if let Some(existing) = target
        .iter_mut()
        .find(|item| item.route_id == next.route_id && item.path == next.path)
    {
        if next
            .rank
            .is_some_and(|rank| existing.rank.is_none_or(|old| rank < old))
        {
            *existing = next;
        }
    } else {
        target.push(next);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    use super::*;
    use crate::{
        domain::{
            ByteRange, Content, EntityFragment, EntityId, FileIndexStatus, FileSnapshot,
            FragmentId, SourcePath, TextRange,
            model::{EmbeddingMetric, EmbeddingModelInfo},
        },
        storage::types::{StorageSearchPath, StoredFileAttributes},
    };

    fn file(id: u32, path: &str) -> FileRecord {
        FileRecord::new(
            FileId::new(id),
            SourcePath::new(path).unwrap(),
            FileSnapshot {
                size_bytes: 10,
                modified_epoch_ms: Some(1),
                content_hash: Some(format!("sha-{id}")),
            },
            FileIndexStatus::Indexed {
                indexed_epoch_ms: 1,
                entity_count: 1,
            },
        )
        .unwrap()
    }

    fn hit(entity: &Entity, fragment: &EntityFragment) -> StorageSearchHit {
        StorageSearchHit {
            document_id: fragment.id.as_str().to_owned(),
            entity_id: entity.id().clone(),
            file_id: entity.file_id(),
            path: StorageSearchPath::Vector,
            score: 0.5,
        }
    }

    fn stored(file: &FileRecord, content: &str, fragments: Vec<EntityFragment>) -> StoredEntity {
        let source_range = Range::Text(
            TextRange::from_coordinates(0, content.len(), 1, 1, 0, content.len()).unwrap(),
        );
        let content_value = Content::Text(content.to_owned());
        let id = EntityId::new(file.id(), &content_value, source_range).unwrap();
        StoredEntity {
            entity: Entity::new(id, file.id(), source_range, content_value, None, fragments)
                .unwrap(),
            file: file.clone(),
        }
    }

    #[test]
    fn parses_hc04_enumerated_facet_list() {
        assert_eq!(
            parse_facets(
                "For a requested employee and date, which work-process, contract, leave, timekeeping, and holiday records are selected to build a synchronized history row?"
            ),
            [
                "work-process",
                "contract",
                "leave",
                "timekeeping",
                "holiday"
            ]
        );
        assert_eq!(
            parse_facets("Which contracts, leave and timekeeping rows matter?"),
            ["contracts", "leave", "timekeeping"]
        );
        assert_eq!(
            parse_facets("WHICH CONTRACTS, LEAVE, AND TIMEKEEPING ROWS matter?"),
            ["CONTRACTS", "LEAVE", "TIMEKEEPING"]
        );
    }

    #[test]
    fn rejects_non_enumerated_wrong_noun_and_out_of_range_lists() {
        for query in [
            "Which employee records are selected?",
            "Which records, rows, and items are selected?",
            "Which alpha, beta, and gamma files matter?",
            "Explain alpha, beta, and gamma records.",
            "Which alpha and beta records matter?",
            "Which alpha, beta, gamma, delta, epsilon, zeta, and eta records matter?",
        ] {
            assert!(parse_facets(query).is_empty(), "unexpected parse: {query}");
        }
    }

    #[test]
    fn source_support_requires_two_distinct_routes_and_ties_by_rank_then_path() {
        let support = |file_id, path: &str, routes: &[&str], rank| SourceSupport {
            file_id: FileId::new(file_id),
            path: path.to_owned(),
            routes: routes.iter().map(|route| (*route).to_owned()).collect(),
            best_rank: rank,
        };
        assert!(choose_source(vec![support(1, "a.sql", &["facet-01"], 1)]).is_none());
        let selected = choose_source(vec![
            support(1, "a.sql", &["facet-01", "facet-01"], 1),
            support(2, "a.sql", &["facet-01", "facet-02"], 2),
            support(3, "b.sql", &["facet-01", "facet-03"], 2),
        ])
        .unwrap();
        assert_eq!(selected.file_id, FileId::new(2));
        let selected = choose_source(vec![
            support(3, "a.sql", &["facet-01", "facet-03"], 2),
            support(2, "b.sql", &["facet-01", "facet-02"], 2),
        ])
        .unwrap();
        assert_eq!(selected.file_id, FileId::new(3));
    }

    #[test]
    fn accepted_union_deduplicates_sorts_and_enforces_both_caps() {
        let file = file(1, "src/one.sql");
        let content = "abcdefghijklmnopqrst";
        let fragments: [EntityFragment; 3] = [2, 0, 1].map(|ordinal| EntityFragment {
            id: FragmentId::new(&EntityId::from_string("entity".to_owned()), ordinal),
            range: Range::Byte(ByteRange::new(ordinal as u64 * 6, ordinal as u64 * 6 + 3).unwrap()),
        });
        let mut value = stored(&file, content, fragments.to_vec());
        value.entity = Entity::new(
            EntityId::from_string("entity".to_owned()),
            file.id(),
            Range::Full,
            Content::Text(content.to_owned()),
            None,
            fragments.to_vec(),
        )
        .unwrap();
        let data = StoredSearchData {
            entities: HashMap::from([(value.entity.id().clone(), value)]),
            fragments: fragments
                .iter()
                .cloned()
                .map(|fragment| (fragment.id.as_str().to_owned(), fragment))
                .collect(),
        };
        let hits = vec![
            hit(
                &data.entities.values().next().unwrap().entity,
                &fragments[2],
            ),
            hit(
                &data.entities.values().next().unwrap().entity,
                &fragments[0],
            ),
            hit(
                &data.entities.values().next().unwrap().entity,
                &fragments[2],
            ),
        ];
        let accepted = accepted_fragments(&hits, &data).unwrap();
        assert_eq!(
            accepted
                .iter()
                .map(|item| item.fragment.id.as_str())
                .collect::<Vec<_>>(),
            [fragments[2].id.as_str(), fragments[0].id.as_str()]
        );

        let nine = (0..9)
            .map(|ordinal| EntityFragment {
                id: FragmentId::new(data.entities.values().next().unwrap().entity.id(), ordinal),
                range: Range::Full,
            })
            .collect::<Vec<_>>();
        let original = data.entities.values().next().unwrap().entity.clone();
        let capped_entity = Entity::new(
            original.id().clone(),
            original.file_id(),
            original.source_range(),
            Content::Text("x".to_owned()),
            None,
            nine.clone(),
        )
        .unwrap();
        let capped_data = StoredSearchData {
            entities: HashMap::from([(
                capped_entity.id().clone(),
                StoredEntity {
                    entity: capped_entity.clone(),
                    file: file.clone(),
                },
            )]),
            fragments: nine
                .iter()
                .cloned()
                .map(|fragment| (fragment.id.as_str().to_owned(), fragment))
                .collect(),
        };
        let capped_hits = nine
            .iter()
            .map(|fragment| hit(&capped_entity, fragment))
            .collect::<Vec<_>>();
        assert!(
            accepted_fragments(&capped_hits, &capped_data)
                .unwrap()
                .is_empty()
        );

        let oversized = stored(
            &self::file(2, "src/two.sql"),
            &"x".repeat(SOURCE_BYTE_CAP + 1),
            vec![EntityFragment {
                id: FragmentId::new(&EntityId::from_string("large".to_owned()), 0),
                range: Range::Full,
            }],
        );
        let oversized_fragment = oversized.entity.fragments()[0].clone();
        let large_data = StoredSearchData {
            entities: HashMap::from([(oversized.entity.id().clone(), oversized)]),
            fragments: HashMap::from([(
                oversized_fragment.id.as_str().to_owned(),
                oversized_fragment,
            )]),
        };
        let entity = large_data.entities.values().next().unwrap().entity.clone();
        assert!(
            accepted_fragments(&[hit(&entity, &entity.fragments()[0])], &large_data)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn merge_preserves_all_facet_routes_for_existing_and_missing_fragments() {
        let file = file(1, "src/one.sql");
        let first = EntityFragment {
            id: FragmentId::new(&EntityId::from_string("entity".to_owned()), 0),
            range: Range::Full,
        };
        let second = EntityFragment {
            id: FragmentId::new(&EntityId::from_string("entity".to_owned()), 1),
            range: Range::Full,
        };
        let mut value = stored(&file, "abcdefghij", vec![first.clone(), second.clone()]);
        value.entity = Entity::new(
            EntityId::from_string("entity".to_owned()),
            file.id(),
            Range::Full,
            Content::Text("abcdefghij".to_owned()),
            None,
            vec![first.clone(), second.clone()],
        )
        .unwrap();
        let source = FacetSource {
            file: file.clone(),
            fragments: vec![
                FacetFragment {
                    entity: value.entity.clone(),
                    fragment: first.clone(),
                },
                FacetFragment {
                    entity: value.entity.clone(),
                    fragment: second.clone(),
                },
            ],
        };
        let existing = SearchHit {
            entity: value.entity.clone(),
            file: file.clone(),
            evidence: vec![SearchEvidence { fragment: first }],
            rank: 1,
            score: 0.1,
            matched_by: MatchedBy::Vector,
            signals: None,
            trace: Some(SearchHitTrace {
                recall: vec![SearchRecallTrace {
                    path: SearchRouteMode::Vector,
                    route_id: "Q1".to_owned(),
                    query: "main".to_owned(),
                    found: true,
                    rank: Some(1),
                    score: Some(0.9),
                    forced: false,
                    reason: None,
                }],
                ranking: None,
                fusion: SearchFusionTrace {
                    rank: 1,
                    score: 0.1,
                    forced: false,
                },
                final_selection: SearchFinalTrace {
                    returned_by_limit: false,
                    cutoff_rank: usize::MAX,
                },
            }),
        };
        let completion = FacetCompletion {
            source: Some(source),
            routes: vec![
                FacetRoute {
                    id: "facet-01".to_owned(),
                    query: "contract".to_owned(),
                    hits: vec![
                        hit(&value.entity, &value.entity.fragments()[0]),
                        hit(&value.entity, &value.entity.fragments()[1]),
                    ],
                },
                FacetRoute {
                    id: "facet-02".to_owned(),
                    query: "leave".to_owned(),
                    hits: vec![hit(&value.entity, &value.entity.fragments()[1])],
                },
            ],
        };
        let mut hits = vec![existing];
        merge_source(&mut hits, &completion, true);
        assert_eq!(hits.len(), 2);
        assert_eq!(
            hits[0]
                .trace
                .as_ref()
                .unwrap()
                .recall
                .iter()
                .map(|item| item.route_id.as_str())
                .collect::<Vec<_>>(),
            ["Q1", "facet-01"]
        );
        assert_eq!(
            hits[1]
                .trace
                .as_ref()
                .unwrap()
                .recall
                .iter()
                .map(|item| item.route_id.as_str())
                .collect::<Vec<_>>(),
            ["facet-01", "facet-02"]
        );
        assert_eq!(hits[1].trace.as_ref().unwrap().recall[0].query, "contract");
    }

    struct FixtureModel {
        info: EmbeddingModelInfo,
        calls: Arc<Mutex<Vec<Vec<String>>>>,
    }

    impl FixtureModel {
        fn new() -> Self {
            Self {
                info: EmbeddingModelInfo::new(
                    crate::domain::model::ModelInfo::new(
                        "local".to_owned(),
                        "fixture".to_owned(),
                        [
                            crate::domain::ContentKind::Text,
                            crate::domain::ContentKind::Code,
                        ],
                        8,
                    )
                    .unwrap(),
                    2,
                    EmbeddingMetric::Cosine,
                    None,
                    None,
                )
                .unwrap(),
                calls: Arc::new(Mutex::new(Vec::new())),
            }
        }
    }

    #[async_trait]
    impl SearchEmbeddingRuntime for FixtureModel {
        fn info(&self) -> &EmbeddingModelInfo {
            &self.info
        }
        async fn embed_queries(&self, queries: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
            self.calls.lock().unwrap().push(queries.to_vec());
            Ok(queries.iter().map(|_| vec![0.25, 0.75]).collect())
        }
    }

    struct FixtureStorage {
        files: Vec<FileRecord>,
        entities: HashMap<String, StoredEntity>,
        hits: HashMap<String, Vec<StorageSearchHit>>,
        calls: Arc<Mutex<Vec<(String, usize, Option<StorageSearchFilter>)>>>,
    }

    impl SearchStorage for FixtureStorage {
        fn list_file_paths(&self) -> EngineResult<Vec<(FileId, PathBuf)>> {
            Ok(self
                .files
                .iter()
                .map(|file| (file.id(), file.relative_path().to_path_buf()))
                .collect())
        }
        fn list_file_attributes(&self) -> EngineResult<Vec<StoredFileAttributes>> {
            Ok(self.files.iter().map(StoredFileAttributes::from).collect())
        }
        fn has_non_unicode_file_names(&self) -> EngineResult<bool> {
            Ok(false)
        }
        fn load_search_hits(&self, hits: &[StorageSearchHit]) -> EngineResult<StoredSearchData> {
            let mut data = StoredSearchData::default();
            for hit in hits {
                if let Some(stored) = self.entities.get(hit.entity_id.as_str()) {
                    data.entities.insert(hit.entity_id.clone(), stored.clone());
                    for fragment in stored.entity.fragments() {
                        if fragment.id.as_str() == hit.document_id {
                            data.fragments
                                .insert(hit.document_id.clone(), fragment.clone());
                        }
                    }
                }
            }
            Ok(data)
        }
        fn search_fts(
            &self,
            _: &str,
            _: usize,
            _: Option<&StorageSearchFilter>,
        ) -> EngineResult<Vec<StorageSearchHit>> {
            Ok(Vec::new())
        }
        fn search_vector(
            &self,
            model: &str,
            _: &[f32],
            limit: usize,
            filter: Option<&StorageSearchFilter>,
        ) -> EngineResult<Vec<StorageSearchHit>> {
            self.calls
                .lock()
                .unwrap()
                .push((model.to_owned(), limit, filter.cloned()));
            Ok(self
                .hits
                .get(model)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|hit| {
                    filter
                        .and_then(|filter| filter.file_ids.as_ref())
                        .is_none_or(|ids| ids.contains(&hit.file_id))
                })
                .take(limit)
                .collect())
        }
    }

    #[tokio::test]
    async fn sql_lookup_is_limited_per_facet_and_returns_source_sorted_union() {
        let sql = file(1, "src/history.sql");
        let csharp = file(2, "src/history.cs");
        let fragments: [EntityFragment; 3] = [2, 0, 1].map(|ordinal| EntityFragment {
            id: FragmentId::new(&EntityId::from_string("sql-entity".to_owned()), ordinal),
            range: Range::Byte(ByteRange::new(ordinal as u64 * 3, ordinal as u64 * 3 + 3).unwrap()),
        });
        let mut sql_value = stored(&sql, "abcdefghij", fragments.to_vec());
        sql_value.entity = Entity::new(
            EntityId::from_string("sql-entity".to_owned()),
            sql.id(),
            Range::Full,
            Content::Text("abcdefghij".to_owned()),
            None,
            fragments.to_vec(),
        )
        .unwrap();
        let cs_value = stored(
            &csharp,
            "csharp",
            vec![EntityFragment {
                id: FragmentId::new(&EntityId::from_string("cs-entity".to_owned()), 0),
                range: Range::Full,
            }],
        );
        let sql_hits = fragments
            .iter()
            .map(|fragment| hit(&sql_value.entity, fragment))
            .collect::<Vec<_>>();
        let mut route_hits = vec![hit(&cs_value.entity, &cs_value.entity.fragments()[0])];
        route_hits.extend(sql_hits.iter().cloned());
        route_hits.extend((0..4).map(|ordinal| StorageSearchHit {
            document_id: format!("missing-{ordinal}"),
            entity_id: EntityId::from_string(format!("missing-{ordinal}")),
            file_id: sql.id(),
            path: StorageSearchPath::Vector,
            score: 0.1,
        }));
        let storage = FixtureStorage {
            files: vec![sql, csharp],
            entities: HashMap::from([
                (sql_value.entity.id().as_str().to_owned(), sql_value),
                (cs_value.entity.id().as_str().to_owned(), cs_value),
            ]),
            hits: HashMap::from([("local/fixture".to_owned(), route_hits)]),
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let completion = recover_source(
            &[
                "contract".to_owned(),
                "leave".to_owned(),
                "timekeeping".to_owned(),
            ],
            &FixtureModel::new(),
            &storage,
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            completion
                .source
                .as_ref()
                .unwrap()
                .fragments
                .iter()
                .map(|item| item.fragment.id.as_str())
                .collect::<Vec<_>>(),
            [
                fragments[1].id.as_str(),
                fragments[2].id.as_str(),
                fragments[0].id.as_str()
            ]
        );
        let calls = storage.calls.lock().unwrap();
        assert_eq!(calls.len(), 3);
        assert!(calls.iter().all(|(_, limit, filter)| *limit == 5
            && filter.as_ref().unwrap().file_ids.as_ref().unwrap() == &vec![FileId::new(1)]));
    }
}
