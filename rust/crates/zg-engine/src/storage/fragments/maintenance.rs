use super::*;

impl Fragments {
    /// Flushes only opened collections; an untouched pass writes nothing.
    pub(in crate::storage) fn flush(&self) -> EngineResult<()> {
        if let Some(indexes) = self.indexes.get() {
            for index in indexes.values() {
                native(index.flush(), "flush fragment collection")?;
            }
        }
        Ok(())
    }

    /// Reports pending native maintenance. An unopened collection has no known
    /// debt; the durable `optimize.pending` marker is the authority for that
    /// case, so this must not force an open just to probe completeness.
    // Only the test-only `finalize_writes_with` probe calls this.
    #[cfg(test)]
    pub(in crate::storage) fn needs_optimize(&self) -> EngineResult<bool> {
        let Some(indexes) = self.indexes.get() else {
            return Ok(false);
        };
        for index in indexes.values() {
            let stats = native(index.stats(), "inspect fragment indexes")?;
            if stats.indexes.iter().any(|stat| stat.completeness < 1.0) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Read-only maintenance plan for one opened fragment collection. Never
    /// seals or merges; returns `None` when the collection is not open yet.
    pub(in crate::storage) fn maintenance_plan(
        &self,
        name: &str,
    ) -> EngineResult<Option<(zg_zvec_fp16::MaintenancePlan, u64)>> {
        let Some(indexes) = self.indexes.get() else {
            return Ok(None);
        };
        let Some(collection) = indexes.get(name) else {
            return Ok(None);
        };
        let plan = zg_zvec_fp16::maintenance_plan(collection).map_err(|error| {
            crate::EngineError::storage_failure(format!("native maintenance plan failed: {error}"))
        })?;
        Ok(Some((plan, segment_cap_docs(collection)?)))
    }

    /// Plans for every opened fragment collection (one per embedding model).
    pub(in crate::storage) fn plans(
        &self,
    ) -> EngineResult<Vec<(String, zg_zvec_fp16::MaintenancePlan, u64)>> {
        let indexes = self.ensure_indexes()?;
        let mut plans = Vec::with_capacity(indexes.len());
        for name in indexes.keys() {
            if let Some(plan) = self.maintenance_plan(name)? {
                plans.push((name.clone(), plan.0, plan.1));
            }
        }
        Ok(plans)
    }

    /// Seals every opened embedding collection. Used by the SEAL action: the
    /// fragments table is one logical collection with one native collection per
    /// model, and a recovery seal must finish all of them.
    pub(in crate::storage) fn seal_all(&self) -> EngineResult<()> {
        self.run_optimize_hook()?;
        for index in self.ensure_indexes()?.values() {
            native(zg_zvec_fp16::seal(index), "seal fragment collection")?;
        }
        Ok(())
    }

    pub(in crate::storage) fn build_indexes(&self) -> EngineResult<()> {
        self.run_optimize_hook()?;
        for index in self.ensure_indexes()?.values() {
            native(
                zg_zvec_fp16::build_indexes(index),
                "build fragment segment indexes",
            )?;
        }
        Ok(())
    }

    #[allow(dead_code)] // legacy path; retained for the non-Linux fallback
    pub(in crate::storage) fn seal(&self, name: &str) -> EngineResult<()> {
        self.run_optimize_hook()?;
        let indexes = self.ensure_indexes()?;
        let Some(index) = indexes.get(name) else {
            return Err(crate::EngineError::storage_failure(format!(
                "fragment collection {name} is not open"
            )));
        };
        native(zg_zvec_fp16::seal(index), "seal fragment collection")
    }

    pub(in crate::storage) fn optimize_segments(
        &self,
        name: &str,
        ids: &[u64],
        target: u64,
    ) -> EngineResult<()> {
        self.run_optimize_hook()?;
        let indexes = self.ensure_indexes()?;
        let Some(index) = indexes.get(name) else {
            return Err(crate::EngineError::storage_failure(format!(
                "fragment collection {name} is not open"
            )));
        };
        native(
            zg_zvec_fp16::optimize_segments(index, ids, target),
            "compact fragment segments",
        )
    }

    fn run_optimize_hook(&self) -> EngineResult<()> {
        self.optimize_hook.run("injected fragment optimize failure")
    }

    #[allow(dead_code)] // legacy path; retained for the non-Linux fallback
    pub(in crate::storage) fn optimize(&self) -> EngineResult<()> {
        self.run_optimize_hook()?;
        for index in self.ensure_indexes()?.values() {
            native(index.optimize(), "optimize fragment collection")?;
        }
        Ok(())
    }

    pub(in crate::storage) fn search_fts(
        &self,
        query: &str,
        limit: usize,
        filter: Option<&str>,
    ) -> EngineResult<Vec<StorageSearchHit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some(expression) = fts_query_expression(&index_text(query)) else {
            return Ok(Vec::new());
        };
        let mut fts = native(Fts::new(), "create full-text request")?;
        native(fts.set_query_string(&expression), "set full-text query")?;
        let mut request = native(
            SearchQuery::fts("text", &fts, top_k(limit)?),
            "create full-text query",
        )?;
        configure_query(
            &mut request,
            filter,
            &["document_id", "entity_id", "file_id"],
        )?;
        let indexes = self.ensure_indexes()?;
        let mut hits = Vec::new();
        for index in indexes.values() {
            for (rank, doc) in native(index.query(&request), "search full-text index")?
                .into_iter()
                .enumerate()
            {
                let mut hit = decode_search_hit(&doc, StorageSearchPath::Fts)?;
                // BM25 is computed against each table's corpus; merge independent rankings.
                if indexes.len() > 1 {
                    let rank = u32::try_from(rank + 1)
                        .map_err(|_| corrupt("FTS rank exceeds query limit"))?;
                    hit.score = 1.0 / (60.0 + f64::from(rank));
                }
                hits.push(hit);
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.document_id.cmp(&b.document_id))
        });
        hits.truncate(limit);
        Ok(hits)
    }

    /// Collect all matching entities across model tables, independent of fragment count.
    /// The existing hashed symbol-name projection preserves exact case and literals.
    pub(in crate::storage) fn find_symbol_entity_ids(
        &self,
        name: &str,
        path_filter: Option<&str>,
    ) -> EngineResult<Vec<EntityId>> {
        let mut filter = metadata_in_filter(CodeMetadata::SYMBOL_NAME, std::iter::once(name));
        if let Some(path_filter) = path_filter {
            filter.push_str(" AND (");
            filter.push_str(path_filter);
            filter.push(')');
        }
        let mut ids = BTreeSet::new();
        for index in self.ensure_indexes()?.values() {
            ids.extend(collect_entity_ids(index, &filter, |_| Ok(()))?);
        }
        Ok(ids.into_iter().map(EntityId::from_string).collect())
    }

    pub(in crate::storage) fn search_vector(
        &self,
        model: &str,
        vector: &[f32],
        limit: usize,
        filter: Option<&str>,
    ) -> EngineResult<Vec<StorageSearchHit>> {
        let index = self.index(model)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut request = native(
            zg_zvec_fp16::embedding_query("embedding", vector, top_k(limit)?),
            "create vector query",
        )?;
        configure_query(
            &mut request,
            filter,
            &["document_id", "entity_id", "file_id"],
        )?;
        native(index.query(&request), "search vector index")?
            .into_iter()
            .map(|doc| decode_search_hit(&doc, StorageSearchPath::Vector))
            .collect()
    }

    pub(super) fn index(&self, model: &str) -> EngineResult<&Collection> {
        Ok(self
            .ensure_indexes()?
            .get(model)
            .ok_or_else(|| {
                EngineError::invalid_argument(format!("unknown embedding model {model:?}"))
            })?
            .as_ref())
    }

    #[cfg(test)]
    pub(in crate::storage) fn collection(&self, model: &str) -> EngineResult<&Collection> {
        self.index(model)
    }
}
