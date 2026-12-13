//! Collection query operations (extracted from collection.rs).

use super::*;

impl Collection {
    /// Performs a vector similarity search.
    pub fn query(&self, query: &SearchQuery) -> Result<Vec<Doc>> {
        let mut results: *mut *mut zvec_rust_sys::zvec_doc_t = ptr::null_mut();
        let mut result_count: usize = 0;

        check_error(unsafe {
            zvec_rust_sys::zvec_collection_query(
                self.handle,
                query.handle,
                &mut results,
                &mut result_count,
            )
        })?;

        let docs = unsafe { collect_docs(results, result_count) };
        Ok(docs)
    }

    /// Performs a vector similarity search grouped by a scalar field.
    ///
    /// The results come back as one [`SearchGroup`] per distinct value of the
    /// grouping field, each holding at most `group_topk` documents ordered by
    /// similarity. At most `group_count` groups are returned, starting with the
    /// group containing the best match.
    ///
    /// A query that matches nothing returns an empty vector rather than an
    /// error. The groups stay valid after the query — and after the collection
    /// — is dropped.
    ///
    /// ```no_run
    /// # use zvec_rust::*;
    /// # fn f(collection: &Collection) -> Result<()> {
    /// let query = GroupBySearchQuery::new("embedding", "category", &[0.1, 0.2], 3, 5)?;
    /// for group in collection.group_by_query(&query)? {
    ///     println!("{} matched {} doc(s)", group.group_by_value, group.docs.len());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn group_by_query(&self, query: &GroupBySearchQuery) -> Result<Vec<SearchGroup>> {
        let mut results: *mut zvec_rust_sys::zvec_group_result_t = ptr::null_mut();
        let mut result_count: usize = 0;

        check_error(unsafe {
            zvec_rust_sys::zvec_collection_group_by_query(
                self.handle,
                query.handle,
                &mut results,
                &mut result_count,
            )
        })?;

        let groups = unsafe { collect_group_results(results, result_count) };
        Ok(groups)
    }

    /// Performs a multi-query that combines several sub-queries with a rerank
    /// strategy (RRF or weighted).
    pub fn multi_query(&self, query: &MultiQuery) -> Result<Vec<Doc>> {
        let mut results: *mut *mut zvec_rust_sys::zvec_doc_t = ptr::null_mut();
        let mut result_count: usize = 0;

        check_error(unsafe {
            zvec_rust_sys::zvec_collection_multi_query(
                self.handle,
                query.handle,
                &mut results,
                &mut result_count,
            )
        })?;

        let docs = unsafe { collect_docs(results, result_count) };
        Ok(docs)
    }

    /// Fetches documents by primary keys, returning all fields including vectors.
    pub fn fetch(&self, pks: &[&str]) -> Result<Vec<Doc>> {
        self.fetch_with_options(pks, None, true)
    }

    /// Fetches documents by primary keys with control over which fields to return.
    ///
    /// # Projections are destructive when written back
    ///
    /// A projected fetch (`output_fields` set, or `include_vector == false`)
    /// returns a document shaped like the full schema in which the columns you did
    /// not ask for are empty rather than absent. Passing such a document to
    /// [`Collection::upsert`] or [`Collection::update`] therefore overwrites those
    /// columns: nullable ones are silently set to null, while a missing
    /// non-nullable one is rejected with [`ErrorCode::InvalidArgument`].
    ///
    /// A read-modify-write cycle must fetch the complete document:
    ///
    /// ```no_run
    /// use zvec_rust::*;
    ///
    /// # fn f(collection: &Collection) -> Result<()> {
    /// let mut docs = collection.fetch_with_options(&["doc1"], None, true)?;
    /// docs[0].add_string("payload", "tombstone")?;
    /// let refs: Vec<&Doc> = docs.iter().collect();
    /// collection.upsert(&refs)?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Keep projections for read-only paths.
    ///
    /// # Row order is not guaranteed
    ///
    /// The returned documents are not guaranteed to come back in the order the
    /// primary keys were requested in, and the order can differ between
    /// platforms and between the in-memory writing segment and the persisted
    /// forward store. Match rows by primary key (or by a projected field)
    /// instead of by position.
    pub fn fetch_with_options(
        &self,
        pks: &[&str],
        output_fields: Option<&[&str]>,
        include_vector: bool,
    ) -> Result<Vec<Doc>> {
        let c_pks: Vec<_> = pks
            .iter()
            .map(|pk| to_cstring(pk))
            .collect::<Result<Vec<_>>>()?;
        let c_pk_ptrs: Vec<_> = c_pks.iter().map(|pk| pk.as_ptr()).collect();

        let c_fields = output_fields
            .map(|fields| {
                fields
                    .iter()
                    .map(|f| to_cstring(f))
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?;
        let c_field_ptrs: Option<Vec<_>> = c_fields
            .as_ref()
            .map(|f| f.iter().map(|s| s.as_ptr()).collect());
        let (fields_ptr, fields_count) = match &c_field_ptrs {
            Some(ptrs) => (ptrs.as_ptr(), ptrs.len()),
            None => (ptr::null(), 0),
        };

        let mut documents: *mut *mut zvec_rust_sys::zvec_doc_t = ptr::null_mut();
        let mut found_count: usize = 0;

        check_error(unsafe {
            zvec_rust_sys::zvec_collection_fetch(
                self.handle,
                c_pk_ptrs.as_ptr(),
                c_pk_ptrs.len(),
                fields_ptr,
                fields_count,
                include_vector,
                &mut documents,
                &mut found_count,
            )
        })?;

        let docs = unsafe { collect_docs(documents, found_count) };
        Ok(docs)
    }

    // =========================================================================
    // Document Iteration
    // =========================================================================

    /// Creates an iterator over all documents in the collection using default
    /// options (all scalar fields, vectors included).
    ///
    /// The iterator traverses an isolated snapshot taken at creation time;
    /// documents written afterwards are not visible.
    pub fn iter(&self) -> Result<DocIterator<'_>> {
        self.iter_with_options(None, true)
    }

    /// Creates an iterator over all documents with control over which fields
    /// to return.
    ///
    /// - `output_fields`: scalar fields to return; `None` returns all fields.
    ///   An empty slice returns no scalar fields (primary key only).
    /// - `include_vector`: whether to include vector fields.
    ///
    /// The iterator traverses an isolated snapshot taken at creation time;
    /// documents written afterwards are not visible. While the iterator is
    /// open, schema changes (create/drop index, add/alter/drop column) and
    /// destroy are rejected by the C library.
    pub fn iter_with_options(
        &self,
        output_fields: Option<&[&str]>,
        include_vector: bool,
    ) -> Result<DocIterator<'_>> {
        let options = unsafe { zvec_rust_sys::zvec_iterator_options_create() };
        if options.is_null() {
            return Err(Error {
                code: ErrorCode::InternalError,
                message: "failed to create iterator options".into(),
            });
        }

        // Build C string fields before the first FFI call that must be cleaned
        // up on failure; `options` is destroyed on every early return.
        let result = (|| -> Result<()> {
            let c_fields = output_fields
                .map(|fields| {
                    fields
                        .iter()
                        .map(|f| to_cstring(f))
                        .collect::<Result<Vec<_>>>()
                })
                .transpose()?;
            let c_field_ptrs: Option<Vec<_>> = c_fields
                .as_ref()
                .map(|f| f.iter().map(|s| s.as_ptr()).collect());
            let (fields_ptr, fields_count) = match &c_field_ptrs {
                Some(ptrs) => (ptrs.as_ptr(), ptrs.len()),
                None => (ptr::null(), 0),
            };

            check_error(unsafe {
                zvec_rust_sys::zvec_iterator_options_set_output_fields(
                    options,
                    fields_ptr,
                    fields_count,
                )
            })?;
            check_error(unsafe {
                zvec_rust_sys::zvec_iterator_options_set_include_vector(options, include_vector)
            })?;
            Ok(())
        })();
        if let Err(e) = result {
            unsafe { zvec_rust_sys::zvec_iterator_options_destroy(options) };
            return Err(e);
        }

        let mut iter: *mut zvec_rust_sys::zvec_doc_iterator_t = ptr::null_mut();
        let rc = check_error(unsafe {
            zvec_rust_sys::zvec_collection_create_iterator(self.handle, options, &mut iter)
        });
        unsafe { zvec_rust_sys::zvec_iterator_options_destroy(options) };
        rc?;

        Ok(DocIterator {
            handle: iter,
            _collection: PhantomData,
        })
    }

    // =========================================================================
    // Index Management
    // =========================================================================
}

