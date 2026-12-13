use std::{env, path::PathBuf};

use crate::api::context::{
    ContextOptions,
    options::{ContextRoute, ContextRouteMode},
    result::{
        ContentRange, ContextContentRole, ContextItem, ContextItemKind, ContextItemStatus,
        ContextQueryGroupMatch, ContextQueryGroupRole, ContextSelectionReason, MatchedBy,
    },
};

use super::{
    SearchTuning, clip_fragment_overlap, coverage_budget_select, fragment_budget_select,
    normalize_context_request, select_and_rank_context_items,
};

#[test]
fn best_fragment_preserves_original_content_and_source_range() {
    use crate::{
        domain::{
            ByteRange, Content, Entity, EntityFragment, EntityId, FileId, FileIndexStatus,
            FileRecord, FileSnapshot, FragmentId, Range, TextRange,
        },
        pipelines::indexed_search::pipeline::{SearchEvidence, SearchHit, SearchPlanResult},
    };
    let file_id = FileId::new(1);
    let source = "A中😀\r\nβeta\n尾";
    let source_range = Range::Text(
        TextRange::from_coordinates(9, 9 + source.len(), 2, 4, 2, 3).expect("range"),
    );
    let fragment_range = Range::Byte(ByteRange::new(1, 12).expect("ordered byte offsets"));
    let fragment_source_range = Range::Text(
        TextRange::from_coordinates(10, 21, 2, 3, 3, 2).expect("fragment source range"),
    );
    let content = Content::Text(source.into());
    let entity_id = EntityId::new(file_id, &content, source_range).expect("entity id");
    let fragment = EntityFragment {
        id: FragmentId::new(&entity_id, 0),
        range: fragment_range,
    };
    let full = EntityFragment {
        id: FragmentId::new(&entity_id, 1),
        range: Range::Full,
    };
    let mut hit = SearchHit {
        entity: Entity::new(
            entity_id,
            file_id,
            source_range,
            content,
            None,
            vec![fragment.clone(), full.clone()],
        )
        .expect("entity"),
        file: FileRecord::new(
            file_id,
            crate::domain::SourcePath::new("file.txt").expect("source path"),
            FileSnapshot {
                size_bytes: (9 + source.len()) as u64,
                modified_epoch_ms: None,
                content_hash: None,
            },
            FileIndexStatus::NotIndexed,
        )
        .expect("file"),
        evidence: vec![
            SearchEvidence { fragment },
            SearchEvidence { fragment: full },
        ],
        rank: 1,
        score: 1.0,
        matched_by: MatchedBy::Fts,
        signals: None,
        trace: None,
    };
    let target =
        super::context_item_target(&hit, std::path::Path::new(".")).expect("fragment content");
    assert_eq!(target.content_role, ContextContentRole::Source);
    assert_eq!(target.content, "中😀\r\nβ");
    assert_eq!(target.excerpt_range, Some(fragment_source_range.into()));
    assert_eq!(target.content_range, fragment_source_range.into());
    assert_eq!(hit.entity.content(), &Content::Text(source.into()));
    let search = SearchPlanResult {
        routes: Vec::new(),
        hits: vec![hit.clone()],
        timings: Vec::new(),
    };
    let request = normalize_context_request(&ContextOptions {
        query: Some("source".into()),
        ..ContextOptions::default()
    })
    .expect("request");
    let items = super::search_plan_to_context_items(
        &search,
        std::path::Path::new("."),
        &request.groups[0],
    )
    .expect("context items");
    assert_eq!(items[0].range, source_range.into());
    assert_eq!(items[0].excerpt_range, Some(fragment_source_range.into()));
    assert_eq!(items[0].content_range, fragment_source_range.into());
    assert_eq!(items[0].content, "中😀\r\nβ");
    hit.evidence.reverse();
    let target =
        super::context_item_target(&hit, std::path::Path::new(".")).expect("full content");
    assert_eq!(target.content, source);
    assert_eq!(target.content_range, source_range.into());
    assert_eq!(
        target.excerpt_range, None,
        "full fragments do not create an excerpt range"
    );
    hit.evidence[0].fragment.range =
        Range::Byte(ByteRange::new(0, 999).expect("ordered byte offsets"));
    let error = super::context_item_target(&hit, std::path::Path::new("."))
        .err()
        .expect("invalid fragment must fail");
    assert_eq!(error.code(), crate::EngineError::STORAGE_FAILURE);
}

#[test]
fn markdown_eof_fragments_keep_their_own_source_coordinates() {
    use crate::{
        domain::{
            Content, Entity, EntityFragment, EntityId, FileFormat, FileId, FileIndexStatus,
            FileRecord, FileSnapshot, FragmentId, Range, SourcePath,
        },
        extraction::{ChunkOptions, TextSource, extract_for_indexing},
        pipelines::indexed_search::pipeline::{SearchEvidence, SearchHit},
    };
    for newline in ["", "\n", "\r\n"] {
        let source = format!("# Heading\nprefix {} needle{newline}", "x".repeat(5_000));
        let input = TextSource {
            relative_path: SourcePath::new("sample.md").expect("source path"),
            formats: vec![FileFormat::Markdown],
            text: std::borrow::Cow::Owned(source.clone()),
        };
        let extracted = extract_for_indexing(
            &input,
            ChunkOptions::default(),
            &mut crate::extraction::ExtractionProfile::default(),
        )
        .expect("default Markdown extraction")
        .fragments
        .remove(0);
        let file_id = FileId::new(1);
        let id = EntityId::new(file_id, &extracted.content, extracted.source_range)
            .expect("entity ID");
        let fragment = EntityFragment {
            id: FragmentId::new(&id, 0),
            range: extracted.fragments.last().expect("EOF fragment").range,
        };
        let Range::Byte(bytes) = fragment.range else {
            panic!("chunked source")
        };
        let hit = SearchHit {
            entity: Entity::new(
                id,
                file_id,
                extracted.source_range,
                extracted.content,
                extracted.metadata,
                vec![fragment.clone()],
            )
            .expect("entity"),
            file: FileRecord::new(
                file_id,
                input.relative_path,
                FileSnapshot {
                    size_bytes: source.len() as u64,
                    modified_epoch_ms: None,
                    content_hash: None,
                },
                FileIndexStatus::NotIndexed,
            )
            .expect("file"),
            evidence: vec![SearchEvidence { fragment }],
            rank: 1,
            score: 1.0,
            matched_by: MatchedBy::Fts,
            signals: None,
            trace: None,
        };
        let target = super::context_item_target(&hit, std::path::Path::new("."))
            .expect("source fragment");
        let start = usize::try_from(bytes.start_offset()).expect("start");
        let end = usize::try_from(bytes.end_offset()).expect("end");
        assert!(start > "# Heading\nprefix ".len());
        assert_eq!(target.content, source[start..end]);
        assert_eq!(target.content_range.start_line(), Some(2));
        assert_eq!(target.content_range.last_line(), Some(2));
        assert_eq!(target.excerpt_range, Some(target.content_range));
        assert_eq!(target.content.ends_with('\n'), !newline.is_empty());
        assert!(matches!(hit.entity.content(), Content::Text(_)));
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The complete fixture keeps relocation, subdirectory lookup, and freshness checks in one scenario"
)]
fn resolves_context_paths_and_freshness_after_workspace_relocation() {
    use crate::{
        domain::{
            Content, Entity, EntityFragment, EntityId, FileId, FileIndexStatus, FileRecord,
            FileSnapshot, FragmentId, IndexDescriptor, IndexState, Range, TextRange, Workspace,
            WorkspaceLayout,
            model::{EmbeddingMetric, EmbeddingModelInfo},
        },
        pipelines::indexed_search::pipeline::{SearchHit, SearchPlanResult},
            };

    let directory = tempfile::tempdir().expect("temporary directory");
    let base = directory.path().canonicalize().expect("source parent");
    let original_root = base.join("original");
    let moved_root = base.join("moved");
    std::fs::create_dir_all(original_root.join("src")).expect("source directory");
    let content = "source contents";
    std::fs::write(original_root.join("src/file.txt"), content).expect("source file");
    let source = FileRecord::new(
        FileId::new(1),
        crate::domain::SourcePath::new("src/file.txt").expect("source path"),
        FileSnapshot {
            size_bytes: content.len() as u64,
            modified_epoch_ms: None,
            content_hash: Some(crate::utils::sha256(content.as_bytes())),
        },
        FileIndexStatus::NotIndexed,
    )
    .expect("file");
    let mut file = source.clone();
    file.set_index_status(FileIndexStatus::Indexed {
        indexed_epoch_ms: 0,
        entity_count: 1,
    })
    .expect("indexed file");
    let source_range = Range::Text(
        TextRange::from_coordinates(0, content.len(), 1, 1, 0, content.len()).expect("range"),
    );
    let content = Content::Text(content.to_owned());
    let id = EntityId::new(source.id(), &content, source_range).expect("entity id");
    let fragment = EntityFragment {
        id: FragmentId::new(&id, 0),
        range: Range::Full,
    };
    let search = SearchPlanResult {
        routes: Vec::new(),
        hits: vec![SearchHit {
            entity: Entity::new(id, source.id(), source_range, content, None, vec![fragment])
                .expect("entity"),
            file: file.clone(),
            evidence: Vec::new(),
            rank: 1,
            score: 1.0,
            matched_by: MatchedBy::Fts,
            signals: None,
            trace: None,
        }],
        timings: Vec::new(),
    };
    let request = normalize_context_request(&ContextOptions {
        query: Some("source".to_owned()),
        ..ContextOptions::default()
    })
    .expect("request");
    let index = IndexState::Enabled(Box::new(
        IndexDescriptor::new(
            EmbeddingModelInfo::new(
                crate::domain::model::ModelInfo::new(
                    "local".to_owned(),
                    "fixture".to_owned(),
                    [
                        crate::domain::ContentKind::Text,
                        crate::domain::ContentKind::Code,
                        crate::domain::ContentKind::Image,
                    ],
                    32,
                )
                .expect("valid model metadata"),
                2,
                EmbeddingMetric::Cosine,
                None,
                None,
            )
            .expect("valid embedding metadata"),
            std::collections::BTreeMap::new(),
            std::collections::BTreeMap::new(),
            crate::domain::FTS_CONFIG,
        )
        .expect("index descriptor"),
    ));

    let generation = uuid::Uuid::new_v4().to_string();
    for root in [&original_root, &moved_root] {
        if root == &moved_root {
            std::fs::rename(&original_root, &moved_root).expect("move workspace");
        }
        let workspace = Workspace::new(
            root,
            WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout"),
            crate::domain::ScanRules::default(),
            Some(crate::workspace::CURRENT_INDEX_VERSION),
            Some(generation.clone()),
            0,
            0,
            index.clone(),
        )
        .expect("workspace");
        // The request may start in a subdirectory; source paths retain the workspace base.
        let requested_root = root.join("src");
        let result = super::build_context_result(
            &requested_root,
            &workspace,
            &request,
            &request.groups,
            vec![search.clone()],
        )
        .expect("context result");
        assert_eq!(result.root, requested_root);
        let workspace_index = result.workspace_index.as_ref().expect("workspace index");
        assert_eq!(workspace_index.root, *root);
        assert_eq!(workspace_index.path, root.join(".zvec-grep"));
        assert_eq!(result.items[0].absolute_path, root.join("src/file.txt"));
        assert_eq!(result.items[0].relative_path, PathBuf::from("src/file.txt"));
        assert_eq!(result.items[0].status, ContextItemStatus::Fresh);
    }
    assert_eq!(
        super::file_freshness_status(&original_root, &file),
        ContextItemStatus::PossiblyStale
    );
    std::fs::write(moved_root.join("src/file.txt"), "changed contents")
        .expect("change moved source");
    assert_eq!(
        super::file_freshness_status(&moved_root, &file),
        ContextItemStatus::PossiblyStale
    );
    let mut future_indexed = file;
    future_indexed
        .set_index_status(FileIndexStatus::Indexed {
            indexed_epoch_ms: u64::MAX,
            entity_count: 1,
        })
        .expect("future indexed file");
    assert_eq!(
        super::file_freshness_status(&moved_root, &future_indexed),
        ContextItemStatus::PossiblyStale,
        "an index clock ahead of file mtime does not prove the source is unchanged"
    );
}

#[test]
fn source_freshness_requires_a_snapshot_mismatch_or_missing_file() {
    use crate::domain::{FileId, FileIndexStatus, FileRecord, FileSnapshot, SourcePath};

    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("source.txt");
    std::fs::write(&path, "source contents").expect("source");
    let mut file = FileRecord::new(
        FileId::new(1),
        SourcePath::new("source.txt").expect("source path"),
        FileSnapshot {
            size_bytes: 15,
            modified_epoch_ms: None,
            content_hash: None,
        },
        FileIndexStatus::NotIndexed,
    )
    .expect("file");
    assert_eq!(
        super::file_freshness_status(directory.path(), &file),
        ContextItemStatus::Fresh,
        "missing index/mtime/hash proof is not evidence of an updated file"
    );
    file.set_snapshot(FileSnapshot {
        content_hash: Some(crate::utils::sha256(b"source contents")),
        ..file.snapshot().clone()
    })
    .expect("file snapshot");
    assert_eq!(
        super::file_freshness_status(directory.path(), &file),
        ContextItemStatus::Fresh
    );
    std::fs::write(&path, "edited contents").expect("same-size update");
    assert_eq!(
        super::file_freshness_status(directory.path(), &file),
        ContextItemStatus::PossiblyStale
    );
    std::fs::remove_file(&path).expect("remove source");
    assert_eq!(
        super::file_freshness_status(directory.path(), &file),
        ContextItemStatus::PossiblyStale
    );
}

#[test]
fn normalizes_primary_and_supplemental_query_groups_like_main() {
    let request = normalize_context_request(&ContextOptions {
        query: Some(" alpha ".to_owned()),
        queries: vec![" beta ".to_owned()],
        routes: vec![ContextRoute {
            mode: ContextRouteMode::Fts,
            query: " gamma ".to_owned(),
        }],
        ..ContextOptions::default()
    })
    .expect("normalized context request");

    assert_eq!(request.display_query, "alpha | beta");
    assert_eq!(request.groups.len(), 3);
    assert_eq!(request.groups[0].id, "Q1");
    assert_eq!(request.groups[0].role, ContextQueryGroupRole::Primary);
    assert_eq!(request.groups[0].routes.len(), 2);
    assert_eq!(request.groups[2].id, "Q3");
    assert_eq!(request.groups[2].role, ContextQueryGroupRole::Supplemental);
    assert_eq!(request.routes.len(), 5);
}

#[test]
fn explicit_fts_route_without_query_does_not_add_a_vector_route() {
    let request = normalize_context_request(&ContextOptions {
        routes: vec![ContextRoute {
            mode: ContextRouteMode::Fts,
            query: "alpha".to_owned(),
        }],
        ..ContextOptions::default()
    })
    .expect("normalized context request");

    assert_eq!(request.groups.len(), 1);
    assert_eq!(request.groups[0].role, ContextQueryGroupRole::Supplemental);
    assert_eq!(request.groups[0].routes.len(), 1);
    assert_eq!(request.groups[0].routes[0].mode, ContextRouteMode::Fts);
    assert!(
        !request
            .routes
            .iter()
            .any(|route| route.mode == ContextRouteMode::Vector),
        "explicit FTS-only routes must not gain an implicit vector route"
    );
}

#[test]
fn deduplicates_cross_group_hits_and_preserves_primary_coverage() {
    let items = vec![
        item("shared", group("Q1", 1, MatchedBy::Fts)),
        item("q1-only", group("Q1", 2, MatchedBy::Fts)),
        item("shared", group("Q2", 1, MatchedBy::Vector)),
        item("q2-only", group("Q2", 2, MatchedBy::Vector)),
    ];

    let selected = select_and_rank_context_items(items, &["Q1".to_owned(), "Q2".to_owned()]);

    assert_eq!(selected.len(), 3);
    assert_eq!(selected[0].entity_id.as_deref(), Some("shared"));
    assert_eq!(selected[0].query_groups.len(), 2);
    assert_eq!(selected[0].matched_by, MatchedBy::FtsAndVector);
    assert_eq!(
        selected[0].selection_reason,
        Some(ContextSelectionReason::Coverage)
    );
    assert_eq!(selected[0].coverage_group.as_deref(), Some("Q1"));
    assert_eq!(selected[1].entity_id.as_deref(), Some("q2-only"));
    assert_eq!(selected[1].coverage_group.as_deref(), Some("Q2"));
    assert_eq!(
        selected.iter().map(|item| item.rank).collect::<Vec<_>>(),
        [1, 2, 3]
    );
}

fn group(id: &str, rank: usize, matched_by: MatchedBy) -> ContextQueryGroupMatch {
    ContextQueryGroupMatch {
        id: id.to_owned(),
        query: id.to_owned(),
        role: ContextQueryGroupRole::Primary,
        rank,
        matched_by,
    }
}

fn item(id: &str, query_group: ContextQueryGroupMatch) -> ContextItem {
    ContextItem {
        kind: ContextItemKind::IndexedEntity,
        rank: query_group.rank,
        absolute_path: PathBuf::from("/workspace/source.rs"),
        relative_path: PathBuf::from("source.rs"),
        range: ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 0,
            end_byte_offset: 1,
            start_byte_column: 0,
            end_byte_column: 1,
        },
        content_range: ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: 0,
            end_byte_offset: 1,
            start_byte_column: 0,
            end_byte_column: 1,
        },
        excerpt_range: None,
        match_ranges: Vec::new(),
        content: id.to_owned(),
        outline: None,
        content_role: Some(ContextContentRole::Source),
        status: ContextItemStatus::Fresh,
        score: Some(1.0),
        matched_by: query_group.matched_by,
        metadata: None,
        entity_id: Some(id.to_owned()),
        fragment_id: None,
        file_sha256: None,
        container: None,
        trace: None,
        query_groups: vec![query_group],
        selection_reason: None,
        coverage_group: None,
    }
}
#[test]
fn fragment_selection_clips_only_duplicate_source_lines() {
    use crate::api::context::result::ContextQueryGroupRole;
    let group = ContextQueryGroupMatch {
        id: "Q1".to_owned(),
        query: "Q1".to_owned(),
        role: ContextQueryGroupRole::Primary,
        rank: 1,
        matched_by: MatchedBy::Fts,
    };
    let mut first = item("A", group.clone());
    first.relative_path = PathBuf::from("same.rs");
    first.file_sha256 = Some("same-sha".to_owned());
    first.content = "alpha\nbravo\n".to_owned();
    first.content_range = ContentRange::Text {
        start_line: 1,
        end_line: 3,
        start_byte_offset: 0,
        end_byte_offset: first.content.len(),
        start_byte_column: 0,
        end_byte_column: 0,
    };
    first.score = Some(2.0);
    let mut second = item("B", group);
    second.relative_path = PathBuf::from("same.rs");
    second.file_sha256 = Some("same-sha".to_owned());
    second.fragment_id = Some("frag-b".to_owned());
    second.content = "bravo\ncharlie\n".to_owned();
    second.content_range = ContentRange::Text {
        start_line: 2,
        end_line: 4,
        start_byte_offset: 6,
        end_byte_offset: 6 + second.content.len(),
        start_byte_column: 0,
        end_byte_column: 0,
    };
    second.score = Some(0.9);
    let selected = fragment_budget_select(vec![first, second], "bravo charlie");
    assert_eq!(selected.len(), 2);
    let kept = selected
        .iter()
        .find(|item| item.fragment_id.as_deref() == Some("frag-b"))
        .expect("clipped fragment");
    assert!(kept.content.contains("charlie"));
    assert!(!kept.content.contains("bravo"));
    assert_eq!(kept.content_range.start_line(), Some(3));
}

#[test]
fn fragment_selection_respects_source_identity() {
    use crate::api::context::result::ContextQueryGroupRole;
    let group = ContextQueryGroupMatch {
        id: "Q1".to_owned(),
        query: "Q1".to_owned(),
        role: ContextQueryGroupRole::Primary,
        rank: 1,
        matched_by: MatchedBy::Fts,
    };
    let mut first = item("A", group.clone());
    first.relative_path = PathBuf::from("same.rs");
    first.file_sha256 = Some("sha-a".to_owned());
    first.content = "alpha\n".to_owned();
    first.content_range = ContentRange::Text {
        start_line: 1,
        end_line: 2,
        start_byte_offset: 0,
        end_byte_offset: first.content.len(),
        start_byte_column: 0,
        end_byte_column: 0,
    };
    let mut second = item("B", group);
    second.relative_path = PathBuf::from("same.rs");
    second.file_sha256 = Some("sha-b".to_owned());
    second.fragment_id = Some("frag-b".to_owned());
    second.content = "alpha\n".to_owned();
    second.content_range = first.content_range.clone();
    let selected = fragment_budget_select(vec![first, second], "alpha");
    assert_eq!(selected.len(), 2);
    assert!(
        selected
            .iter()
            .any(|item| item.fragment_id.as_deref() == Some("frag-b")
                && item.content == "alpha\n")
    );
}

#[test]
fn utf8_bom_source_offsets_are_shifted_into_evidence_coordinates() {
    use crate::{
        domain::{
            ByteRange, Content, Entity, EntityFragment, EntityId, FileId, FileIndexStatus,
            FileRecord, FileSnapshot, FragmentId, Range, TextRange,
        },
        pipelines::indexed_search::pipeline::{SearchEvidence, SearchHit},
    };
    let dir = tempfile::tempdir().expect("temporary workspace");
    let text = "alpha\nbravo";
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend_from_slice(text.as_bytes());
    std::fs::write(dir.path().join("bom.cs"), bytes).expect("BOM source");

    let file_id = FileId::new(1);
    let source_range = Range::Text(
        TextRange::from_coordinates(0, text.len(), 1, 2, 0, 5).expect("decoded range"),
    );
    let content = Content::Text(text.to_owned());
    let entity_id = EntityId::new(file_id, &content, source_range).expect("entity id");
    let fragment = EntityFragment {
        id: FragmentId::new(&entity_id, 0),
        range: Range::Byte(ByteRange::new(6, 11).expect("ordered byte offsets")),
    };
    let hit = SearchHit {
        entity: Entity::new(
            entity_id,
            file_id,
            source_range,
            content,
            None,
            vec![fragment.clone()],
        )
        .expect("entity"),
        file: FileRecord::new(
            file_id,
            crate::domain::SourcePath::new("bom.cs").expect("source path"),
            FileSnapshot {
                size_bytes: 14,
                modified_epoch_ms: None,
                content_hash: None,
            },
            FileIndexStatus::NotIndexed,
        )
        .expect("file"),
        evidence: vec![SearchEvidence { fragment }],
        rank: 1,
        score: 1.0,
        matched_by: MatchedBy::Fts,
        signals: None,
        trace: None,
    };
    let target = super::context_item_target(&hit, dir.path()).expect("BOM-adjusted target");
    assert_eq!(target.content, "bravo");
    assert!(matches!(
        target.content_range,
        ContentRange::Text {
            start_line: 2,
            end_line: 2,
            start_byte_offset: 9,
            end_byte_offset: 14,
            start_byte_column: 0,
            end_byte_column: 5,
        }
    ));
}

#[test]
fn fragment_clipping_keeps_both_non_overlapping_remainders() {
    use crate::api::context::result::ContextQueryGroupRole;
    let group = ContextQueryGroupMatch {
        id: "Q1".to_owned(),
        query: "Q1".to_owned(),
        role: ContextQueryGroupRole::Primary,
        rank: 1,
        matched_by: MatchedBy::Fts,
    };
    let mut first = item("A", group.clone());
    first.relative_path = PathBuf::from("same.rs");
    first.file_sha256 = Some("same-sha".to_owned());
    first.content = "line4\nline5\n".to_owned();
    first.content_range = ContentRange::Text {
        start_line: 4,
        end_line: 6,
        start_byte_offset: 18,
        end_byte_offset: 30,
        start_byte_column: 0,
        end_byte_column: 0,
    };
    let mut second = item("B", group);
    second.relative_path = PathBuf::from("same.rs");
    second.file_sha256 = Some("same-sha".to_owned());
    second.fragment_id = Some("frag-b".to_owned());
    second.content = "line1\nline2\nline3\nline4\nline5\nline6\n".to_owned();
    second.content_range = ContentRange::Text {
        start_line: 1,
        end_line: 7,
        start_byte_offset: 0,
        end_byte_offset: second.content.len(),
        start_byte_column: 0,
        end_byte_column: 0,
    };
    let pieces = clip_fragment_overlap(second, &[first]);
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0].content, "line1\nline2\nline3\n");
    assert_eq!(pieces[0].content_range.start_line(), Some(1));
    assert_eq!(pieces[0].content_range.end_line(), Some(4));
    assert_eq!(pieces[1].content, "line6\n");
    assert_eq!(pieces[1].content_range.start_line(), Some(6));
    assert_eq!(pieces[1].content_range.end_line(), Some(7));
}

#[test]
fn clipping_preserves_mid_line_endpoint_and_eof_without_newline() {
    use crate::api::context::result::ContextQueryGroupRole;
    let group = ContextQueryGroupMatch {
        id: "Q1".to_owned(),
        query: "Q1".to_owned(),
        role: ContextQueryGroupRole::Primary,
        rank: 1,
        matched_by: MatchedBy::Fts,
    };
    let mut first = item("A", group.clone());
    first.relative_path = PathBuf::from("same.rs");
    first.file_sha256 = Some("same-sha".to_owned());
    first.content = "alpha".to_owned();
    first.content_range = ContentRange::Text {
        start_line: 1,
        end_line: 1,
        start_byte_offset: 0,
        end_byte_offset: 5,
        start_byte_column: 0,
        end_byte_column: 5,
    };
    let mut second = item("B", group);
    second.relative_path = PathBuf::from("same.rs");
    second.file_sha256 = Some("same-sha".to_owned());
    second.fragment_id = Some("frag-b".to_owned());
    second.content = "alpha bravo".to_owned();
    second.content_range = ContentRange::Text {
        start_line: 1,
        end_line: 1,
        start_byte_offset: 0,
        end_byte_offset: second.content.len(),
        start_byte_column: 0,
        end_byte_column: second.content.len(),
    };
    let pieces = clip_fragment_overlap(second, &[first]);
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].content, " bravo");
    assert_eq!(pieces[0].content_range.start_line(), Some(1));
    assert_eq!(pieces[0].content_range.end_line(), Some(1));
    assert!(matches!(
        pieces[0].content_range,
        ContentRange::Text {
            start_byte_offset: 5,
            end_byte_offset: 11,
            start_byte_column: 5,
            end_byte_column: 11,
            ..
        }
    ));
}

#[test]
fn clipping_subtracts_byte_slices_on_the_same_line() {
    use crate::api::context::result::ContextQueryGroupRole;
    let group = ContextQueryGroupMatch {
        id: "Q1".to_owned(),
        query: "Q1".to_owned(),
        role: ContextQueryGroupRole::Primary,
        rank: 1,
        matched_by: MatchedBy::Fts,
    };
    let mut first = item("A", group.clone());
    first.relative_path = PathBuf::from("same.rs");
    first.file_sha256 = Some("same-sha".to_owned());
    first.content = " bravo ".to_owned();
    first.content_range = ContentRange::Text {
        start_line: 1,
        end_line: 1,
        start_byte_offset: 5,
        end_byte_offset: 12,
        start_byte_column: 5,
        end_byte_column: 12,
    };
    let mut second = item("B", group);
    second.relative_path = PathBuf::from("same.rs");
    second.file_sha256 = Some("same-sha".to_owned());
    second.fragment_id = Some("frag-b".to_owned());
    second.content = "alpha bravo charlie".to_owned();
    second.content_range = ContentRange::Text {
        start_line: 1,
        end_line: 1,
        start_byte_offset: 0,
        end_byte_offset: second.content.len(),
        start_byte_column: 0,
        end_byte_column: second.content.len(),
    };
    let pieces = clip_fragment_overlap(second, &[first]);
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0].content, "alpha");
    assert_eq!(pieces[1].content, "charlie");
    assert_eq!(pieces[0].content_range.end_line(), Some(1));
    assert_eq!(pieces[1].content_range.start_line(), Some(1));
}

#[test]
fn clipping_respects_utf8_character_boundaries() {
    use crate::api::context::result::ContextQueryGroupRole;
    let group = ContextQueryGroupMatch {
        id: "Q1".to_owned(),
        query: "Q1".to_owned(),
        role: ContextQueryGroupRole::Primary,
        rank: 1,
        matched_by: MatchedBy::Fts,
    };
    let text = "tiếng Việt";
    let split = text.find("Việt").expect("UTF-8 boundary");
    let mut first = item("A", group.clone());
    first.relative_path = PathBuf::from("same.rs");
    first.file_sha256 = Some("same-sha".to_owned());
    first.content = text[..split].to_owned();
    first.content_range = ContentRange::Text {
        start_line: 1,
        end_line: 1,
        start_byte_offset: 0,
        end_byte_offset: split,
        start_byte_column: 0,
        end_byte_column: split,
    };
    let mut second = item("B", group);
    second.relative_path = PathBuf::from("same.rs");
    second.file_sha256 = Some("same-sha".to_owned());
    second.fragment_id = Some("frag-b".to_owned());
    second.content = text.to_owned();
    second.content_range = ContentRange::Text {
        start_line: 1,
        end_line: 1,
        start_byte_offset: 0,
        end_byte_offset: text.len(),
        start_byte_column: 0,
        end_byte_column: text.len(),
    };
    let pieces = clip_fragment_overlap(second, &[first]);
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].content, "Việt");
    assert_eq!(pieces[0].content_range.start_line(), Some(1));
}

#[test]
fn coverage_selection_prefers_query_terms_and_keeps_whole_fragments() {
    use crate::api::context::result::ContextQueryGroupRole;
    let group = ContextQueryGroupMatch {
        id: "Q1".to_owned(),
        query: "Q1".to_owned(),
        role: ContextQueryGroupRole::Primary,
        rank: 1,
        matched_by: MatchedBy::Fts,
    };
    let mut low = item("A", group.clone());
    low.rank = 1;
    low.file_sha256 = Some("sha-a".to_owned());
    low.content = "unrelated\n".to_owned();
    let mut high = item("B", group);
    high.rank = 9;
    high.file_sha256 = Some("sha-b".to_owned());
    high.content = "matcher value\n".to_owned();
    let selected = coverage_budget_select(vec![low, high], "matcher value", 64, 24 * 1024);
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0].content, "matcher value\n");
    assert_eq!(selected[0].rank, 1);
}

#[test]
fn fragment_budget_defaults_to_byte_primary_safeguard() {
    if env::var_os("ZVEC_RAG_ITEM_BUDGET").is_some()
        || env::var_os("ZVEC_RAG_BYTE_BUDGET").is_some()
    {
        return;
    }
    let tuning = SearchTuning::from_env();
    let (items, bytes) = (tuning.item_budget_or(64), tuning.byte_budget_or(24 * 1024));
    assert!(
        items >= 64,
        "item count must be a safeguard, not a delivery cutoff"
    );
    assert_eq!(bytes, 24 * 1024);
}
