use super::*;

#[test]
fn compact_rank_views_match_full_hit_ranking_and_hydrate_only_rank_limit() {
    let mut files = Vec::new();
    let mut entities = HashMap::new();
    let mut fts_hits = Vec::new();
    for id in 1..=5 {
        let source = file(id, &format!("src/module-{id}/harvest.rs"), id as u64);
        let stored = entity(&source, &format!("harvest item_{id} orchard"));
        files.push(source);
        fts_hits.push(hit(&stored, 0, StorageSearchPath::Fts, 1.0 / f64::from(id)));
        entities.insert(stored.entity.id().as_str().to_owned(), stored);
    }
    let raw_hits = fts_hits
        .iter()
        .map(|found| found.hit.clone())
        .collect::<Vec<_>>();
    let storage = FixtureStorage {
        paths_only: false,
        forbid_enumeration: false,
        files,
        entities,
        fts: HashMap::from([("harvest".to_owned(), fts_hits)]),
        vector: Vec::new(),
        reorder_deeper_vector_results: false,
        filters: Arc::new(Mutex::new(Vec::new())),
        search_limits: Mutex::default(),
        load_batches: Mutex::default(),
    };
    let route = super::super::ResolvedSearchRoute {
        id: "fts".to_owned(),
        mode: SearchRouteMode::Fts,
        query: "harvest".to_owned(),
    };
    let fused = || {
        let mut candidates = HashMap::new();
        super::super::add_recall_hits(&mut candidates, &raw_hits, &route)
            .expect("recall candidates");
        super::super::fuse_candidates(candidates)
    };
    let filter = QueryFilter::default();
    let routes = [route.clone()];
    let maximum_rrf = 1.0 / 61.0;
    let full =
        super::super::load_candidates(fused(), 2, true, &storage).expect("load full candidates");
    let full = super::super::super::ranking::rank(full, &routes, &filter, maximum_rrf, 2);
    let loaded = super::super::load_rank_candidates(fused(), 2, true, &storage)
        .expect("load compact rank candidates");
    assert_eq!(loaded.views.len(), 5);
    let ranked = super::super::super::ranking::rank_candidates(
        loaded.views,
        &routes,
        &filter,
        maximum_rrf,
        2,
    );
    let compact =
        super::super::hydrate_ranked_candidates(ranked, loaded.candidates, 2, true, &storage)
            .expect("hydrate top-K candidates");

    assert_eq!(compact.len(), full.len());
    for (expected, actual) in full.iter().zip(&compact) {
        assert_eq!(actual.entity, expected.entity);
        assert_eq!(actual.file, expected.file);
        assert_eq!(
            actual
                .evidence
                .iter()
                .map(|e| &e.fragment)
                .collect::<Vec<_>>(),
            expected
                .evidence
                .iter()
                .map(|e| &e.fragment)
                .collect::<Vec<_>>()
        );
        assert_eq!(actual.rank, expected.rank);
        assert_eq!(actual.score.to_bits(), expected.score.to_bits());
        assert_eq!(actual.matched_by, expected.matched_by);
        assert_eq!(
            serde_json::to_value(&actual.trace).expect("compact trace"),
            serde_json::to_value(&expected.trace).expect("full trace")
        );
    }
    let batches = storage.load_batches.lock().expect("load batches");
    assert_eq!(batches.len(), 3);
    assert_eq!(batches[0].len(), 5, "legacy full materialization");
    assert_eq!(batches[1].len(), 5, "all rank inputs are validated");
    assert_eq!(batches[2].len(), 2, "only ranked top-K is hydrated");
}
